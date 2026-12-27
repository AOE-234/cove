//! Bounded, separable inverse imaging. The observation is one low-resolution
//! sample per original pixel, even when the estimate lives on a finer grid.
//! All concentrations below are in 8-bit ink (or opacity) units.
use crate::plane::{Plane, step};

/// Estimate spread from the fraction of a monotonic edge falling in its
/// steepest pixel. A broad defocus distributes the same change over more
/// samples. Ignore reversals (thin rules), paper noise and saturated flats.
fn spread<const N: usize>(src: &[[u8; N]], w: usize) -> f32 {
    if N == 1 || w < 6 || src.len() / w < 6 {
        return 0.60;
    }
    let mut sum = 0.;
    let mut count = 0usize;
    let h = src.len() / w;
    for y in (2..h - 3).step_by((h / 256).max(1)) {
        for x in (2..w - 3).step_by((w / 512).max(1)) {
            for step in [1, w] {
                let i = y * w + x;
                let at = |j: usize| ink(&src[i + j * step - 2 * step]);
                let d = at(3) - at(2);
                if d.abs() < 18.
                    || d.abs() < (at(2) - at(1)).abs()
                    || d.abs() <= (at(4) - at(3)).abs()
                {
                    continue;
                }
                let span = (at(5) - at(0)) * d.signum();
                if span > 45. && span >= d.abs() && (at(4) - at(1)) * d.signum() >= d.abs() {
                    sum += d.abs() / span;
                    count += 1;
                }
            }
        }
    }
    if count < 12 {
        0.71
    } else {
        (0.435 * count as f32 / sum).clamp(0.60, 1.12)
    }
}

#[derive(Clone, Copy)]
struct Tap {
    start: usize,
    len: usize,
    weights: [f32; 16],
}

/// A Gaussian point spread function, then decimation. Rows are normalized
/// even at an image edge. `mass` is Hᵀ1, needed to preserve a constant
/// field when back-projecting into the finer grid.
struct Axis {
    taps: Vec<Tap>,
    mass: Vec<f32>,
}

impl Axis {
    fn new(n: usize, scale: usize, sigma: f32) -> Self {
        let mut mass = vec![0.; n * scale];
        let taps = (0..n)
            .map(|i| {
                let center = (i as f32 + 0.5) * scale as f32;
                let start = (i * scale + scale / 2).saturating_sub(2 * scale);
                let end = (i * scale + scale / 2 + 2 * scale + scale % 2).min(n * scale);
                let mut weights = [0.; 16];
                let mut sum = 0.;
                for j in start..end {
                    let d = (j as f32 + 0.5 - center) / (sigma * scale as f32);
                    let weight = (-0.5 * d * d).exp();
                    weights[j - start] = weight;
                    sum += weight;
                }
                for j in start..end {
                    weights[j - start] /= sum;
                    mass[j] += weights[j - start];
                }
                Tap {
                    start,
                    len: end - start,
                    weights,
                }
            })
            .collect();
        Self { taps, mass }
    }
}

/// Richardson–Lucy iteration: x ← x · Hᵀ(y / Hx) / Hᵀ1. Project down
/// vertically first to keep both temporary buffers at most one axis wide.
/// The small floor bounds corrections in empty or nearly empty pixels.
fn deconvolve(measured: &[f32], estimate: &mut [f32], x: &Axis, y: &Axis, iterations: usize) {
    let w = x.taps.len();
    let width = x.mass.len();
    let mut rows = vec![0.; width * y.taps.len()];
    let mut ratios = vec![0.; w];
    let mut back = vec![0.; estimate.len()];
    for _ in 0..iterations {
        rows.fill(0.);
        for ((row, tap), src) in rows
            .chunks_exact_mut(width)
            .zip(&y.taps)
            .zip(measured.chunks_exact(w))
        {
            for (dy, &weight) in tap.weights[..tap.len].iter().enumerate() {
                let from = (tap.start + dy) * width;
                for (a, b) in row.iter_mut().zip(&estimate[from..from + width]) {
                    *a += weight * b;
                }
            }
            for ((ratio, tap), &sample) in ratios.iter_mut().zip(&x.taps).zip(src) {
                let mut predicted = 0.;
                for (v, weight) in row[tap.start..tap.start + tap.len].iter().zip(&tap.weights) {
                    predicted += v * weight;
                }
                *ratio = (sample + 1.) / (predicted + 1.);
            }
            row.fill(0.);
            for (tap, &ratio) in x.taps.iter().zip(&ratios) {
                for (v, weight) in row[tap.start..tap.start + tap.len]
                    .iter_mut()
                    .zip(&tap.weights)
                {
                    *v += ratio * weight;
                }
            }
        }
        back.fill(0.);
        for (row, tap) in rows.chunks_exact(width).zip(&y.taps) {
            for (dy, &weight) in tap.weights[..tap.len].iter().enumerate() {
                let from = (tap.start + dy) * width;
                for (a, b) in back[from..from + width].iter_mut().zip(row) {
                    *a += weight * b;
                }
            }
        }
        for ((out, correction), &my) in estimate
            .chunks_exact_mut(width)
            .zip(back.chunks_exact(width))
            .zip(&y.mass)
        {
            for ((v, &corr), &mx) in out.iter_mut().zip(correction).zip(&x.mass) {
                *v = ((*v + 1.) * (corr / (mx * my)) - 1.).clamp(0., 255.);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Cubic {
    indices: [usize; 4],
    t: f32,
}

impl Cubic {
    fn new(i: usize, n: usize, scale: usize) -> Self {
        let p = ((i as f32 + 0.5) / scale as f32 - 0.5).max(0.);
        let a = p as usize;
        Self {
            indices: [
                a.saturating_sub(1),
                a,
                (a + 1).min(n - 1),
                (a + 2).min(n - 1),
            ],
            t: p - a as f32,
        }
    }
    /// Catmull–Rom restricted to the two bracketing samples. No negative
    /// lobe can turn clean paper into an outline around a dark stroke.
    fn at(self, [a, b, c, d]: [f32; 4]) -> f32 {
        let t = self.t;
        let v =
            b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)));
        v.clamp(b.min(c), b.max(c))
    }
}

fn ink<const N: usize>(color: &[u8; N]) -> f32 {
    if N == 1 {
        f32::from(color[0])
    } else {
        255. - (77. * f32::from(color[0]) + 150. * f32::from(color[1]) + 29. * f32::from(color[2]))
            / 256.
    }
}

/// Dampen only small oscillations. A faint line next to clear paper and
/// a true flat field should not be blurred together.
fn measure<const N: usize>(pixels: &[[u8; N]], w: usize) -> (Vec<f32>, Vec<[f32; 2]>) {
    let h = pixels.len() / w;
    let raw: Vec<_> = pixels.iter().map(ink).collect();
    let mut bounds = Vec::with_capacity(raw.len());
    let mut measured = Vec::with_capacity(raw.len());
    for (i, &v) in raw.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let (mut lo, mut hi) = (v, v);
        let (mut sum, mut mass) = (0., 2.);
        for r in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for &near in &raw[r * w + x.saturating_sub(1)..=r * w + (x + 1).min(w - 1)] {
                lo = lo.min(near);
                hi = hi.max(near);
                let d = near - v;
                let weight = (1. - d.abs() / 10.).max(0.);
                sum += weight * d;
                mass += weight;
            }
        }
        bounds.push([lo, hi]);
        measured.push(if N == 3 && hi - lo > 2. {
            v + 0.6 * sum / mass
        } else {
            v
        });
    }
    (measured, bounds)
}

mod printed;
use printed::Detail;

/// Approximate the derivatives normal and tangential to a level curve.
/// Tighten across the edge and diffuse along it instead of amplifying the
/// pixel staircase in both directions. The correction vanishes on flats.
fn contour(values: &[f32], w: usize, i: usize, r: usize, strong: bool) -> f32 {
    let c = values[i];
    let (l, right, top, bottom) = (
        values[i - r],
        values[i + r],
        values[i - r * w],
        values[i + r * w],
    );
    let (x, y) = ((right - l) * 0.5, (bottom - top) * 0.5);
    let g2 = x * x + y * y;
    if g2 < 4. {
        return c;
    }
    let xx = l + right - 2. * c;
    let yy = top + bottom - 2. * c;
    let xy = (values[i + r * w + r] - values[i + r * w - r] - values[i - r * w + r]
        + values[i - r * w - r])
        * 0.25;
    let normal = (xx * x * x + yy * y * y + 2. * xy * x * y) / g2;
    let tangent = xx + yy - normal;
    let shock = normal / (normal * normal + 24. * 24.).sqrt() * g2.sqrt();
    c + 0.20 * tangent - if strong { 0.37 } else { 0.27 } * shock
}

fn band<const N: usize>(
    src: &[[u8; N]],
    dst: &mut [[u8; N]],
    w: usize,
    s: usize,
    first: usize,
    strong: bool,
    sigma: f32,
) {
    let iterations = if strong { 5 } else { 3 };
    let width = w * s;
    let count = dst.len() / width;
    let halo = 4 * iterations + 4;
    let start = (first / s).saturating_sub(halo);
    let end = ((first + count).div_ceil(s) + halo).min(src.len() / w);
    let src = &src[start * w..end * w];
    let h = end - start;
    let (measured, bounds) = measure(src, w);
    let details = (s > 1).then(|| printed::guide(src, &measured, &bounds, w));
    let xs: Vec<_> = (0..width).map(|i| Cubic::new(i, w, s)).collect();
    let mut rows = vec![[0f32; N]; width * h];
    for (src, row) in src.chunks_exact(w).zip(rows.chunks_exact_mut(width)) {
        for (out, x) in row.iter_mut().zip(&xs) {
            *out = std::array::from_fn(|c| x.at(x.indices.map(|j| f32::from(src[j][c]))));
        }
    }
    let offset = first - start * s;
    let mut estimate = vec![0.; width * h * s];
    for (i, row) in estimate.chunks_exact_mut(width).enumerate() {
        let y = Cubic::new(i, h, s);
        for (x, v) in row.iter_mut().enumerate() {
            let color = std::array::from_fn::<_, N, _>(|c| {
                y.at(y.indices.map(|j| rows[j * width + x][c])).round() as u8
            });
            *v = ink(&color);
            if (offset..offset + count).contains(&i) {
                dst[(i - offset) * width + x] = color;
            }
        }
    }
    drop(rows);
    let ax = Axis::new(w, s, sigma);
    let ay = Axis::new(h, s, sigma);
    deconvolve(&measured, &mut estimate, &ax, &ay, iterations);
    let r = (s / 2).max(1);
    for (i, pixel) in dst.iter_mut().enumerate() {
        let (x, y) = (i % width, i / width + offset);
        let j = y * width + x;
        let source = y / s * w + x / s;
        let [lo, hi] = bounds[source];
        // Keep the bounded interpolation on quiet paper. Deconvolution
        // would otherwise turn small variations into speckled ink.
        if hi - lo <= 2. || (N == 3 && hi - lo <= 8.) {
            continue;
        }
        let v = if x >= r && x + r < width && y >= r && y + r < h * s {
            contour(&estimate, width, j, r, strong)
        } else {
            estimate[j]
        };
        let detail = details.as_ref().map_or_else(
            || Detail::plain(lo, hi),
            |map| Detail::sample(map, w, xs[x], Cubic::new(y, h, s)),
        );
        let v = if x >= s && y >= s && x + s < width && y + s < h * s {
            detail.smooth(&estimate, width, j, s, v)
        } else {
            v
        };
        if N == 1 {
            pixel[0] = detail.opacity([lo, hi], ink(pixel), v, strong);
        } else {
            *pixel = detail.color([lo, hi], pixel, v, strong, sigma, s > 1);
        }
    }
}

/// Use only a few strips at a time, even on an oversize scan. Include
/// every neighbouring sample reachable by the finite iteration count.
pub(crate) fn plane<const N: usize>(
    input: &[u8],
    output: &mut [u8],
    w: usize,
    s: usize,
    strong: bool,
) {
    let src = input.as_chunks::<N>().0;
    let dst = output.as_chunks_mut::<N>().0;
    if let Some(first) = src.first()
        && src.iter().all(|p| p == first)
    {
        dst.fill(*first);
        return;
    }
    let sigma = spread(src, w);
    let width = w * s;
    let height = dst.len() / width;
    let threads = (dst.len() / 180_000).clamp(1, (16_384 / width).clamp(1, 4));
    let rows = height.div_ceil(threads).min((640_000 / width).max(8));
    if threads == 1 {
        for (b, block) in dst.chunks_mut(width * rows).enumerate() {
            band(src, block, w, s, b * rows, strong, sigma);
        }
        return;
    }
    std::thread::scope(|scope| {
        for (t, strip) in dst.chunks_mut(width * height.div_ceil(threads)).enumerate() {
            scope.spawn(move || {
                for (b, block) in strip.chunks_mut(width * rows).enumerate() {
                    band(
                        src,
                        block,
                        w,
                        s,
                        t * height.div_ceil(threads) + b * rows,
                        strong,
                        sigma,
                    );
                }
            });
        }
    });
}

/// Redraw print that is sharp but made of few pixels, light on dark as well
/// as dark on light. `side` is 1 on a light background and -1 on a dark one.
pub(crate) fn strokes(p: &Plane, side: &Plane, scale: usize, strong: bool) -> Plane {
    let draw = |dark: bool| {
        let turn = |v: u8| if dark { 255 - v } else { v };
        let input: Vec<u8> = (p.v.iter())
            .flat_map(|&v| [turn((255. * v.clamp(0., 1.) + 0.5) as u8); 3])
            .collect();
        let mut output = vec![0; input.len() * scale * scale];
        plane::<3>(&input, &mut output, p.w, scale, strong);
        let v = (output.iter().step_by(3))
            .map(|&v| f32::from(turn(v)) / 255.)
            .collect();
        Plane::new(p.w * scale, p.h * scale, v)
    };
    let dark = side.v.iter().filter(|&&t| t < 0.).count();
    if dark == 0 || dark == side.v.len() {
        return draw(dark > 0);
    }
    let (light, dark, side) = (draw(false), draw(true), side.enlarged(scale));
    Plane::from_rows(light.w, light.h, |y, out| {
        for (((o, &a), &b), &t) in
            (out.iter_mut().zip(light.row(y)).zip(dark.row(y))).zip(side.row(y))
        {
            *o = b + (a - b) * step(t, -0.3, 0.3);
        }
    })
}

#[cfg(test)]
mod tests;
