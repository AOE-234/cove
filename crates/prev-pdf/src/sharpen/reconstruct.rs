//! Bounded, separable inverse imaging. The observation is one low-resolution
//! sample per original pixel, even when the estimate lives on a finer grid.
//! All concentrations below are in 8-bit ink (or opacity) units.
use super::Strength;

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

#[path = "printed.rs"]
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
    strength: Strength,
    sigma: f32,
) {
    let strong = strength == Strength::Strong;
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
pub(in crate::sharpen) fn plane<const N: usize>(
    input: &[u8],
    output: &mut [u8],
    w: usize,
    s: usize,
    strength: Strength,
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
            band(src, block, w, s, b * rows, strength, sigma);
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
                        strength,
                        sigma,
                    );
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharpening_a_scan_keeps_paper_grain_and_ink_within_their_original_range() {
        let (w, h) = (48, 16);
        let input: Vec<_> = (0..w * h)
            .map(|i| {
                let v = match i % w {
                    0..=19 => 40,
                    20..=25 => [48, 72, 108, 152, 188, 212][i % w - 20],
                    _ => 220 + ((i + i / w) % 2) as u8 * 5,
                };
                [v; 3]
            })
            .collect();
        for strength in [Strength::Normal, Strength::Strong] {
            let mut output = vec![[0; 3]; w * h];
            plane::<3>(
                input.as_flattened(),
                output.as_flattened_mut(),
                w,
                1,
                strength,
            );
            let row = &output[8 * w..9 * w];
            assert!(row[23][0] - row[22][0] > 44);
            assert!(row.iter().all(|p| (40..=225).contains(&p[0])));
            assert_eq!(&row[30..], &input[8 * w + 30..9 * w]);
        }
    }

    // Measure the middle four fine samples under each original pixel.
    // An off-centre minimum elsewhere in the row cannot pass this test.
    fn check_peak_gaps(rows: &[[u8; 8]], gaps: &[(usize, usize, usize)]) {
        let (w, s) = (32, 4);
        let mut src = vec![[241u8; 3]; w * (rows.len() + 10)];
        for (y, row) in rows.iter().enumerate() {
            for (x, &ink) in row.iter().enumerate() {
                src[(y + 5) * w + x + 12] = [255 - ink; 3];
            }
        }
        for strength in [Strength::Normal, Strength::Strong] {
            let mut dst = vec![0; src.len() * 3 * s * s];
            plane::<3>(src.as_flattened(), &mut dst, w, s, strength);
            for &(y, left, right) in gaps {
                let light = |x: usize| {
                    let j = ((y + 5) * s + 1) * w * s + (12 + x) * s + 1;
                    [j, j + 1, j + w * s, j + w * s + 1]
                        .map(|k| i32::from(dst[k * 3 + 1]))
                        .iter()
                        .sum::<i32>()
                        / 4
                };
                let wall = light(left).max(light(right));
                let hole = (left + 1..right).map(light).min().unwrap();
                assert!(
                    wall < 125 && hole >= wall + 36,
                    "{strength:?} row {y}: dimmer wall contrast at {wall}, gap {hole}"
                );
            }
        }
    }

    #[test]
    fn narrow_parallel_peaks_keep_one_and_two_sample_gaps() {
        for (trace, right) in [
            ([14, 14, 145, 140, 190, 31, 14, 14], 4),
            ([14, 14, 193, 189, 205, 64, 14, 14], 4),
            ([14, 14, 180, 132, 135, 183, 14, 14], 5),
        ] {
            check_peak_gaps(
                &[trace; 24],
                &[(5, 2, right), (12, 2, right), (18, 2, right)],
            );
        }
    }

    #[test]
    fn hollow_singlet_opens_where_the_two_walls_diverge() {
        let mut rows = vec![[14, 14, 30, 205, 24, 14, 14, 14]; 14];
        rows.extend([
            [14, 14, 86, 127, 130, 22, 14, 14],
            [14, 14, 105, 92, 134, 32, 14, 14],
            [14, 14, 118, 68, 126, 60, 14, 14],
            [14, 14, 128, 45, 68, 137, 38, 14],
            [14, 48, 139, 28, 14, 84, 134, 45],
            [108, 140, 82, 14, 14, 14, 85, 138],
        ]);
        check_peak_gaps(&rows, &[(15, 2, 4), (16, 2, 4), (17, 2, 5)]);
    }

    // A subpixel diagonal crossing the sensor grid changes phase every
    // column. A uniform bond must not turn into periodic dots.
    #[test]
    fn fine_grid_recovers_faint_diagonals_without_joining_parallel_strokes() {
        let (w, h, s) = (80, 68, 4);
        let y_at = |x: f32| 8.3 + 0.57 * x;
        let mut mask = vec![0; w * h];
        for (i, pixel) in mask.iter_mut().enumerate() {
            let y = (i / w) as f32 - y_at((i % w) as f32);
            let d = y.abs().min((y - 4.).abs());
            *pixel = (88. * (-2. * d * d).exp()).round() as u8;
        }
        let color: Vec<_> = mask
            .iter()
            .flat_map(|&a| [246 - a, 242 - a, 239 - a])
            .collect();
        for strength in [Strength::Normal, Strength::Strong] {
            let mut alpha = vec![0; mask.len() * s * s];
            let mut rgb = vec![0; alpha.len() * 3];
            plane::<1>(&mask, &mut alpha, w, s, strength);
            plane::<3>(&color, &mut rgb, w, s, strength);
            for opacity in [true, false] {
                let mut peaks = Vec::new();
                for x in 10 * s..(w - 10) * s {
                    let center =
                        ((y_at((x as f32 + 0.5) / s as f32 - 0.5) + 0.5) * s as f32) as usize;
                    let at = |y| {
                        let i = y * w * s + x;
                        if opacity {
                            alpha[i]
                        } else {
                            242u8.saturating_sub(rgb[i * 3 + 1])
                        }
                    };
                    for y in [center, center + 4 * s] {
                        peaks.push((y - s..=y + s).map(at).max().unwrap());
                    }
                    assert!(at(center + 2 * s) < 8, "merged bonds");
                    assert_eq!(
                        &rgb[((center - 3 * s) * w * s + x) * 3..][..3],
                        &[246, 242, 239]
                    );
                }
                let min = peaks.iter().copied().min().unwrap();
                let max = peaks.iter().copied().max().unwrap();
                eprintln!("{strength:?} opacity={opacity} diagonal peaks {min}..{max}");
                assert!(min >= 130 && max - min < 35);
            }
        }
    }

    #[test]
    fn faint_crossbars_survive_between_the_counters_of_crowded_small_type() {
        // Synthetic five-pixel-high eights. There is less ink on the
        // connecting stroke than at the top and bottom of each loop.
        let source = [
            [57, 104, 63, 18],
            [90, 28, 93, 26],
            [40, 52, 49, 22],
            [88, 20, 86, 25],
            [55, 98, 57, 18],
        ];
        let (w, h, s) = (48, 22, 4);
        let paper = [218u8, 237, 232];
        let mut pattern = vec![paper; w * h];
        for (y, row) in source.into_iter().enumerate() {
            for x in 0..36 {
                pattern[(y + 8) * w + x + 5] = paper.map(|c| c - row[x % 4]);
            }
        }
        for strength in [Strength::Normal, Strength::Strong] {
            let mut out = vec![0; w * h * s * s * 3];
            plane::<3>(pattern.as_flattened(), &mut out, w, s, strength);
            for left in (13..33).step_by(4) {
                let dark = |x: usize, y: usize| {
                    let at = ((8 + y) * s + 1) * w * s + (left + x) * s + 1;
                    [at, at + 1, at + w * s, at + w * s + 1]
                        .map(|p| 237 - i32::from(out[3 * p + 1]))
                        .iter()
                        .sum::<i32>()
                        / 4
                };
                let bridge = dark(1, 2);
                let hole = dark(1, 1).max(dark(1, 3));
                assert!(
                    bridge > hole,
                    "{strength:?}: crossbar {bridge}, holes {hole}"
                );
                assert!(dark(1, 0) > 120 && dark(0, 3) > 108);
                assert!(dark(3, 2) < 42, "separate neighboring glyphs");
            }
        }
    }

    #[test]
    fn fine_grid_keeps_flat_color_around_small_print() {
        let (w, h, s) = (48, 28, 4);
        let paper = [208u8, 232, 248];
        let mut src = vec![paper; w * h];
        for y in 6..22 {
            for x in [12, 16, 27, 31] {
                for (dx, a) in [(0, 35u16), (1, 116), (2, 26)] {
                    let foreground = if x < 20 { [8u8, 10, 14] } else { [212, 24, 40] };
                    src[y * w + x + dx] = std::array::from_fn(|i| {
                        ((u16::from(foreground[i]) * a + u16::from(paper[i]) * (255 - a)) / 255)
                            as u8
                    });
                }
            }
        }
        for strength in [Strength::Normal, Strength::Strong] {
            let mut dst = vec![0; src.len() * s * s * 3];
            plane::<3>(src.as_flattened(), &mut dst, w, s, strength);
            for y in 8 * s..20 * s {
                let row = &dst.as_chunks::<3>().0[y * w * s..][..w * s];
                for (x, pixel) in row.iter().enumerate() {
                    if x < 9 * s || x > 36 * s || (21 * s..24 * s).contains(&x) {
                        assert_eq!(pixel, &paper);
                    }
                    assert!(
                        pixel[1] <= paper[1] + 1 && pixel[2] <= paper[2] + 1,
                        "white fringe at {x} {pixel:?}"
                    );
                }
                let darkest =
                    |x: usize| *row[x * s..(x + 3) * s].iter().min_by_key(|p| p[1]).unwrap();
                let black = darkest(12);
                let red = darkest(27);
                assert!(black[1] < 105, "weak gray stroke {black:?}");
                assert!(red[0] > red[1] + 55 && red[2] < 200, "lost color {red:?}");
            }
        }
    }

    #[test]
    fn fine_grid_keeps_constant_color_and_opacity_including_image_edges() {
        for s in 1..=4 {
            let mut out = vec![0; 27 * 13 * 3 * s * s];
            plane::<3>(
                &[181, 213, 242].repeat(27 * 13),
                &mut out,
                27,
                s,
                Strength::Strong,
            );
            assert!(out.as_chunks::<3>().0.iter().all(|&p| p == [181, 213, 242]));
            let mut out = vec![0; 27 * 13 * s * s];
            plane::<1>(&[113; 27 * 13], &mut out, 27, s, Strength::Normal);
            assert!(out.iter().all(|&v| v == 113));
        }
    }

    #[test]
    fn fine_grid_strips_join_exactly_in_a_diagonal_gradient() {
        let (w, h, s) = (31, 112, 3);
        let src: Vec<_> = (0..w * h)
            .map(|i| [((i % w * 3 + i / w * 2) % 11 * 24) as u8])
            .collect();
        let mut full = vec![[0]; src.len() * s * s];
        let mut split = full.clone();
        band(&src, &mut full, w, s, 0, Strength::Strong, 0.6);
        for (i, rows) in split.chunks_mut(w * s * 59).enumerate() {
            band(&src, rows, w, s, i * 59, Strength::Strong, 0.6);
        }
        assert!(split == full);
    }
}
