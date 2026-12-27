//! Undo a known blur. The restored picture must blur back into the one we
//! have, keep its lines clean, and stay between the darkest ink and the
//! lightest paper allowed at each pixel. That last limit is what keeps
//! letters from growing halos: paper cannot become lighter than paper.
//!
//! Tiles overlap and are blended, so no joint shows. A tile holds two parts
//! of the picture at once, one in each half of a complex number.
use crate::blur::Blur;
use crate::fft::{Fft, Field};
use crate::plane::{Plane, cores};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// Pull on the edges and on the limits, against the picture itself.
const PULL: f32 = 1e-3;

pub(crate) struct Solver {
    fft: Fft,
    n: usize,
    scale: usize,
    margin: usize,
    /// The blur in the transform's own order, with the pixel's own width.
    k: Field,
    /// One over the pull at each frequency.
    pull: Vec<f32>,
    /// What the copies of each frequency that share a pixel add up to.
    shared: Vec<f32>,
    cell: Vec<usize>,
}

/// Scratch space, for any solver of one tile size and scale.
pub(crate) struct Work {
    field: Field,
    spare: Field,
    target: Field,
    fold: Field,
    /// For each half: remembered errors and next goals across, down, in value.
    halves: [[Vec<f32>; 6]; 2],
    x: Field,
    line: Line,
}

/// Where one row of the tile reads the picture, and its limits there.
struct Line {
    columns: Vec<usize>,
    low: Vec<f32>,
    high: Vec<f32>,
}

/// Blends this many pixels of neighbouring tiles.
const FEATHER: usize = 8;

impl Solver {
    /// Restores onto a grid `scale` times as fine. `n` is the tile's size there.
    pub fn new(blur: Blur, scale: usize, n: usize) -> Self {
        let fft = Fft::new(n);
        let small = n / scale;
        // Without a finer grid each frequency has a cell of its own.
        let cell: Vec<usize> = if scale == 1 {
            (0..n).collect()
        } else {
            fft.order.iter().map(|f| f % small).collect()
        };
        let signed = |f: usize| {
            (if f >= n / 2 {
                f as f32 - n as f32
            } else {
                f as f32
            }) / n as f32
        };
        // A coarse pixel is the mean of the fine pixels under it.
        let pixel: Vec<(f32, f32)> = (fft.order.iter())
            .map(|&f| {
                (0..scale).fold((0., 0.), |(re, im), k| {
                    let (s, c) = (2. * PI * signed(f) * k as f32).sin_cos();
                    (re + c / scale as f32, im + s / scale as f32)
                })
            })
            .collect();
        let mut k = Field::new(n * n);
        let mut pull = vec![0.; n * n];
        let mut shared = vec![(scale * scale) as f32; small * small];
        for py in 0..n {
            let fx = signed(fft.order[py]);
            for px in 0..n {
                let fy = signed(fft.order[px]);
                let i = py * n + px;
                let g = blur.response(fx * scale as f32, fy * scale as f32);
                let ((ar, ai), (br, bi)) = (pixel[py], pixel[px]);
                k.re[i] = g * (ar * br - ai * bi);
                k.im[i] = g * (ar * bi + ai * br);
                let edges = 4. - 2. * (2. * PI * fx).cos() - 2. * (2. * PI * fy).cos();
                pull[i] = 1. / (PULL * edges + PULL);
                shared[cell[py] * small + cell[px]] +=
                    (k.re[i] * k.re[i] + k.im[i] * k.im[i]) * pull[i];
            }
        }
        shared.iter_mut().for_each(|v| *v = 1. / *v);
        // Keep at least a pixel between tiles.
        let widest = small.saturating_sub(FEATHER + 1) / 2;
        Self {
            margin: ((blur.reach() + 6.).ceil() as usize)
                .clamp(12, 32)
                .min(widest),
            fft,
            n,
            scale,
            k,
            pull,
            shared,
            cell,
        }
    }

    pub fn scale(&self) -> usize {
        self.scale
    }

    /// Tiles start this many pixels apart. A picture cut at a multiple of it
    /// is restored exactly as in one piece.
    pub fn stride(&self) -> usize {
        self.n / self.scale - 2 * self.margin - FEATHER
    }

    fn work(&self) -> Work {
        let len = self.n * self.n;
        let small = self.n / self.scale;
        Work {
            field: Field::new(len),
            spare: Field::new(len),
            target: Field::new(len),
            fold: Field::new(small * small),
            halves: std::array::from_fn(|_| std::array::from_fn(|_| vec![0.; len])),
            x: Field::new(len),
            line: Line {
                columns: vec![0; self.n],
                low: vec![0.; self.n],
                high: vec![0.; self.n],
            },
        }
    }

    /// Fill one half of the tile whose first kept pixel is `at`.
    fn load(&self, from: &Plane, (left, top): (isize, isize), out: &mut [f32], every: usize) {
        let small = self.n / self.scale;
        let fade = self.margin / 2;
        // The tile repeats, so bring its opposite edges together.
        let edge = |i: usize| {
            let d = i.min(small - 1 - i);
            if d >= fade {
                1.
            } else {
                0.5 - 0.5 * (PI * (d as f32 + 0.5) / fade as f32).cos()
            }
        };
        let clamp = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
        let row = |y: usize| from.row(clamp(top + y as isize, from.h));
        let column = |x: usize| clamp(left + x as isize, from.w);
        let mut mean = 0.;
        for y in 0..small {
            let line = row(y);
            mean += (0..small).map(|x| line[column(x)]).sum::<f32>();
        }
        mean /= (small * small) as f32;
        for y in 0..small {
            let (line, ey) = (row(y), edge(y));
            for x in 0..small {
                let v = mean + (line[column(x)] - mean) * ey * edge(x);
                out[y * every * self.n + x * every] = v;
            }
        }
    }

    /// Restore two tiles. `weight` is the cost of an edge. Returns, for
    /// each, how far the result is from explaining the picture.
    fn tiles(
        &self,
        work: &mut Work,
        source: &Plane,
        [lo, hi]: [&Plane; 2],
        at: [(isize, isize); 2],
        weight: f32,
        (iterations, residual): (usize, bool),
    ) -> [f32; 2] {
        let (n, s) = (self.n, self.scale);
        let len = n * n;
        // The picture as sparse samples on the fine grid, once.
        for half in [&mut work.field.re, &mut work.field.im] {
            half.fill(0.);
        }
        self.load(source, at[0], &mut work.field.re, s);
        self.load(source, at[1], &mut work.field.im, s);
        for (from, to) in [
            (&work.field.re, &mut work.x.re),
            (&work.field.im, &mut work.x.im),
        ] {
            for y in 0..n {
                for x in 0..n {
                    to[y * n + x] = from[y / s * s * n + x / s * s];
                }
            }
        }
        self.fft.forward(&mut work.field, &mut work.spare);
        for i in 0..len {
            let (r, m) = (work.field.re[i], work.field.im[i]);
            work.target.re[i] = self.k.re[i] * r + self.k.im[i] * m;
            work.target.im[i] = self.k.re[i] * m - self.k.im[i] * r;
        }
        for half in &mut work.halves {
            for errors in &mut half[..3] {
                errors.fill(0.);
            }
        }
        let scale = 1. / len as f32;
        for round in 0..iterations {
            for (i, half) in work.halves.iter_mut().enumerate() {
                let (x, out) = if i == 0 {
                    (&work.x.re, &mut work.field.re)
                } else {
                    (&work.x.im, &mut work.field.im)
                };
                self.goals(x, half, [lo, hi], at[i], &mut work.line, weight / PULL);
                let [_, _, _, wx, wy, wz] = half;
                for y in 0..n {
                    let (line, above) = (y * n, (y + n - 1) % n * n);
                    let (wx, up) = (&wx[line..line + n], &wy[above..above + n]);
                    let (wy, wz) = (&wy[line..line + n], &wz[line..line + n]);
                    let out = &mut out[line..line + n];
                    out[0] = PULL * (wx[n - 1] - wx[0] + up[0] - wy[0] + wz[0]);
                    for x in 1..n {
                        out[x] = PULL * (wx[x - 1] - wx[x] + up[x] - wy[x] + wz[x]);
                    }
                }
            }
            self.fft.forward(&mut work.field, &mut work.spare);
            self.balance(work);
            if residual && round + 1 == iterations {
                break;
            }
            self.fft.inverse(&mut work.field, &mut work.spare);
            for (x, v) in [
                (&mut work.x.re, &work.field.re),
                (&mut work.x.im, &work.field.im),
            ] {
                for (x, &v) in x.iter_mut().zip(v) {
                    *x = v * scale;
                }
            }
        }
        if !residual {
            return [0.; 2];
        }
        // Blur the answer again and compare it with the picture.
        for i in 0..len {
            let (r, m) = (work.field.re[i], work.field.im[i]);
            work.field.re[i] = self.k.re[i] * r - self.k.im[i] * m;
            work.field.im[i] = self.k.re[i] * m + self.k.im[i] * r;
        }
        self.fft.inverse(&mut work.field, &mut work.spare);
        let inner = self.margin + 6..n - self.margin - 6;
        std::array::from_fn(|i| {
            let blurred = if i == 0 {
                &work.field.re
            } else {
                &work.field.im
            };
            let mut sum = 0.;
            for y in inner.clone() {
                for x in inner.clone() {
                    let (px, py) = (at[i].0 + x as isize, at[i].1 + y as isize);
                    let px = px.clamp(0, source.w as isize - 1) as usize;
                    let py = py.clamp(0, source.h as isize - 1) as usize;
                    sum += (blurred[y * n + x] * scale - source.row(py)[px]).powi(2);
                }
            }
            sum / (inner.len() * inner.len()) as f32
        })
    }

    /// What the edges and the values should be, given the current answer.
    fn goals(
        &self,
        x: &[f32],
        [ux, uy, uz, wx, wy, wz]: &mut [Vec<f32>; 6],
        [lo, hi]: [&Plane; 2],
        (left, top): (isize, isize),
        Line { columns, low, high }: &mut Line,
        shrink: f32,
    ) {
        let (n, s) = (self.n, self.scale);
        for (x, column) in columns.iter_mut().enumerate() {
            *column = (left + (x / s) as isize).clamp(0, lo.w as isize - 1) as usize;
        }
        for y in 0..n {
            if y % s == 0 {
                let row = (top + (y / s) as isize).clamp(0, lo.h as isize - 1) as usize;
                let (from_lo, from_hi) = (lo.row(row), hi.row(row));
                for ((low, high), &c) in low.iter_mut().zip(&mut *high).zip(&*columns) {
                    (*low, *high) = (from_lo[c], from_hi[c]);
                }
            }
            let line = y * n..(y + 1) * n;
            let below = (y + 1) % n * n;
            let (here, under) = (&x[line.clone()], &x[below..below + n]);
            let (ux, uy) = (&mut ux[line.clone()], &mut uy[line.clone()]);
            let (wx, wy) = (&mut wx[line.clone()], &mut wy[line.clone()]);
            let mut edge = |i: usize, next: f32| {
                let gx = next - here[i] + ux[i];
                let gy = under[i] - here[i] + uy[i];
                let size = (gx * gx + gy * gy).sqrt();
                let keep = (1. - shrink / size.max(1e-9)).max(0.);
                let (vx, vy) = (gx * keep, gy * keep);
                (ux[i], uy[i]) = (gx - vx, gy - vy);
                (wx[i], wy[i]) = (2. * vx - gx, 2. * vy - gy);
            };
            for i in 0..n - 1 {
                edge(i, here[i + 1]);
            }
            edge(n - 1, here[0]);
            let (uz, wz) = (&mut uz[line.clone()], &mut wz[line]);
            for i in 0..n {
                let v = here[i] + uz[i];
                let z = v.max(low[i]).min(high[i]);
                uz[i] = v - z;
                wz[i] = 2. * z - v;
            }
        }
    }

    /// The exact best answer for the present goals, frequency by frequency.
    fn balance(&self, work: &mut Work) {
        let n = self.n;
        let small = n / self.scale;
        let (field, target) = (&mut work.field, &work.target);
        for i in 0..n * n {
            field.re[i] = (field.re[i] + target.re[i]) * self.pull[i];
            field.im[i] = (field.im[i] + target.im[i]) * self.pull[i];
        }
        let fold = &mut work.fold;
        if self.scale == 1 {
            for i in 0..n * n {
                let (kr, ki) = (self.k.re[i], self.k.im[i]);
                let (r, m) = (field.re[i], field.im[i]);
                fold.re[i] = (kr * r - ki * m) * self.shared[i];
                fold.im[i] = (kr * m + ki * r) * self.shared[i];
            }
            for i in 0..n * n {
                let (kr, ki) = (self.k.re[i] * self.pull[i], self.k.im[i] * self.pull[i]);
                field.re[i] -= kr * fold.re[i] + ki * fold.im[i];
                field.im[i] -= kr * fold.im[i] - ki * fold.re[i];
            }
            return;
        }
        fold.re.fill(0.);
        fold.im.fill(0.);
        for y in 0..n {
            let row = self.cell[y] * small;
            for x in 0..n {
                let (i, to) = (y * n + x, row + self.cell[x]);
                let (kr, ki) = (self.k.re[i], self.k.im[i]);
                fold.re[to] += kr * field.re[i] - ki * field.im[i];
                fold.im[to] += kr * field.im[i] + ki * field.re[i];
            }
        }
        for ((r, m), &share) in fold.re.iter_mut().zip(&mut fold.im).zip(&self.shared) {
            (*r, *m) = (*r * share, *m * share);
        }
        for y in 0..n {
            let row = self.cell[y] * small;
            for x in 0..n {
                let (i, from) = (y * n + x, row + self.cell[x]);
                let (kr, ki) = (self.k.re[i] * self.pull[i], self.k.im[i] * self.pull[i]);
                let (r, m) = (fold.re[from], fold.im[from]);
                field.re[i] -= kr * r + ki * m;
                field.im[i] -= kr * m - ki * r;
            }
        }
    }

    /// The restored picture, `scale` times as large. Tiles that vary less
    /// than `quiet` are left as they are. `None` if `stop` was raised.
    pub fn restore(
        &self,
        source: &Plane,
        limits: [&Plane; 2],
        weight: f32,
        iterations: usize,
        quiet: f32,
        stop: &AtomicBool,
    ) -> Option<Plane> {
        let (n, s, m) = (self.n, self.scale, self.margin);
        let small = n / s;
        let stride = self.stride();
        let starts = |size: usize| -> Vec<isize> {
            (0..(size + FEATHER).div_ceil(stride).max(1))
                .map(|i| (i * stride) as isize - (m + FEATHER / 2) as isize)
                .collect()
        };
        let (xs, ys) = (starts(source.w), starts(source.h));
        let mut out = source.enlarged_smooth(s);
        let busy: Vec<(isize, isize)> = ys
            .iter()
            .flat_map(|&y| xs.iter().map(move |&x| (x, y)))
            .filter(|&(x, y)| {
                let span = |a: isize, end: usize| {
                    (a + m as isize - 4).max(0) as usize
                        ..((a + (small - m) as isize + 4).max(0) as usize).min(end)
                };
                let (mut low, mut high) = (f32::MAX, f32::MIN);
                for row in span(y, source.h) {
                    let row = source.row(row);
                    for &v in row.get(span(x, source.w)).unwrap_or(&[]) {
                        (low, high) = (low.min(v), high.max(v));
                    }
                }
                high - low > quiet
            })
            .collect();
        let pairs: Vec<_> = busy.chunks(2).collect();
        let kept = small - 2 * m;
        let restored = shared(pairs.len(), |job, work: &mut Option<Work>| {
            if stop.load(Relaxed) {
                return [Vec::new(), Vec::new()];
            }
            let work = work.get_or_insert_with(|| self.work());
            let pair = pairs[job];
            let at = [pair[0], pair[pair.len() - 1]];
            self.tiles(work, source, limits, at, weight, (iterations, false));
            let cut = |x: &[f32]| -> Vec<f32> {
                (m * s..(m + kept) * s)
                    .flat_map(|y| &x[y * n + m * s..][..kept * s])
                    .copied()
                    .collect()
            };
            [cut(&work.x.re), cut(&work.x.im)]
        });
        if stop.load(Relaxed) {
            return None;
        }
        // Add the difference from the plain picture, faded where tiles meet.
        // The fades of neighbours add up to one. Merge in one fixed order:
        // the same picture always gives the same bytes.
        let feather = FEATHER * s;
        let fade: Vec<f32> = (0..kept * s)
            .map(|i| {
                let d = i.min(kept * s - 1 - i);
                ((d as f32 + 0.5) / feather as f32).min(1.)
            })
            .collect();
        let plain = out.clone();
        for (pair, parts) in pairs.iter().zip(&restored) {
            for (&(x0, y0), part) in pair.iter().zip(parts) {
                let (x0, y0) = (
                    (x0 + m as isize) * s as isize,
                    (y0 + m as isize) * s as isize,
                );
                for (dy, row) in part.chunks_exact(kept * s).enumerate() {
                    let y = y0 + dy as isize;
                    if !(0..out.h as isize).contains(&y) {
                        continue;
                    }
                    let (base, line) = (y as usize * out.w, &mut out.v);
                    for (dx, &v) in row.iter().enumerate() {
                        let x = x0 + dx as isize;
                        if (0..plain.w as isize).contains(&x) {
                            let i = base + x as usize;
                            line[i] += (v - plain.v[i]) * fade[dx] * fade[dy];
                        }
                    }
                }
            }
        }
        Some(out)
    }

    /// How well this blur explains the middle of `source`: the mean square
    /// difference left after restoring it and blurring it again.
    pub fn unexplained(
        &self,
        work: &mut Option<Work>,
        source: &Plane,
        limits: [&Plane; 2],
        weight: f32,
        iterations: usize,
    ) -> f32 {
        let at = (
            (source.w as isize - self.n as isize) / 2,
            (source.h as isize - self.n as isize) / 2,
        );
        self.tiles(
            work.get_or_insert_with(|| self.work()),
            source,
            limits,
            [at; 2],
            weight,
            (iterations, true),
        )[0]
    }
}

/// `count` results in order, worked out on several cores. Each keeps its own
/// scratch space between jobs.
pub(crate) fn shared<T: Send, S: Default>(
    count: usize,
    job: impl Fn(usize, &mut S) -> T + Sync,
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut space = S::default();
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Relaxed);
            if i >= count {
                return done;
            }
            done.push((i, job(i, &mut space)));
        }
    };
    let threads = cores().min(count);
    let mut all: Vec<(usize, T)> = if threads <= 1 {
        run()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("a restoring thread"))
                .collect()
        })
    };
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, v)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_always_move_on_however_wide_the_blur() {
        for shake in [None, Some((90., 20.))] {
            for scale in [1, 2, 4] {
                let solver = Solver::new(Blur { sigma: 10., shake }, scale, 128);
                assert!(solver.stride() >= 1, "{scale}");
            }
        }
    }
}
