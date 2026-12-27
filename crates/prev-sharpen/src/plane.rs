//! Whole-picture filters on one channel. Values run from 0 to 1. Each pass
//! reads one plane and writes another, so rows can be shared among cores.

#[derive(Clone)]
pub(crate) struct Plane {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

pub(crate) fn cores() -> usize {
    std::thread::available_parallelism()
        .map_or(4, usize::from)
        .min(12)
}

/// Run `row(y, out)` for every row of `out`, shared among cores.
pub(crate) fn rows<T: Send>(out: &mut [T], w: usize, row: impl Fn(usize, &mut [T]) + Sync) {
    rows_with(out, w, |y, line, _: &mut ()| row(y, line));
}

/// [`rows`], with scratch space that each core keeps from row to row.
pub(crate) fn rows_with<T: Send, S: Default>(
    out: &mut [T],
    w: usize,
    row: impl Fn(usize, &mut [T], &mut S) + Sync,
) {
    let h = out.len() / w.max(1);
    let threads = (out.len() / 60_000).clamp(1, cores());
    if threads == 1 {
        let mut space = S::default();
        for (y, line) in out.chunks_exact_mut(w).enumerate() {
            row(y, line, &mut space);
        }
        return;
    }
    let band = h.div_ceil(threads);
    std::thread::scope(|scope| {
        for (b, part) in out.chunks_mut(band * w).enumerate() {
            let row = &row;
            scope.spawn(move || {
                let mut space = S::default();
                for (y, line) in part.chunks_exact_mut(w).enumerate() {
                    row(b * band + y, line, &mut space);
                }
            });
        }
    });
}

/// 0 below `a`, 1 above `b`, smooth between.
#[inline(always)]
pub(crate) fn step(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Plane {
    pub fn new(w: usize, h: usize, v: Vec<f32>) -> Self {
        debug_assert_eq!(v.len(), w * h);
        Self { w, h, v }
    }

    pub fn from_rows(w: usize, h: usize, row: impl Fn(usize, &mut [f32]) + Sync) -> Self {
        let mut v = vec![0.; w * h];
        rows(&mut v, w, row);
        Self { w, h, v }
    }

    pub fn row(&self, y: usize) -> &[f32] {
        &self.v[y * self.w..][..self.w]
    }

    /// Each pixel from the same pixel of this plane.
    pub fn map(&self, f: impl Fn(f32) -> f32 + Sync) -> Self {
        Self::from_rows(self.w, self.h, |y, out| {
            for (o, &a) in out.iter_mut().zip(self.row(y)) {
                *o = f(a);
            }
        })
    }

    /// Each pixel from the same pixel of two planes.
    pub fn with(&self, other: &Self, f: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        Self::from_rows(self.w, self.h, |y, out| {
            for ((o, &a), &b) in out.iter_mut().zip(self.row(y)).zip(other.row(y)) {
                *o = f(a, b);
            }
        })
    }

    /// Weighted sums of neighbours, across and then down.
    fn convolve(&self, half: &[f32]) -> Self {
        let r = half.len() - 1;
        let across = Self::from_rows(self.w, self.h, |y, out| {
            let mut padded = Vec::with_capacity(self.w + 2 * r);
            extend(&mut padded, self.row(y), r);
            for (o, near) in out.iter_mut().zip(padded.windows(2 * r + 1)) {
                *o = near[r] * half[0];
            }
            for (k, &weight) in half.iter().enumerate().skip(1) {
                let (left, right) = (&padded[r - k..], &padded[r + k..]);
                for ((o, &a), &b) in out.iter_mut().zip(left).zip(right) {
                    *o += weight * (a + b);
                }
            }
        });
        Self::from_rows(self.w, self.h, |y, out| {
            for (o, &a) in out.iter_mut().zip(across.row(y)) {
                *o = a * half[0];
            }
            for (k, &weight) in half.iter().enumerate().skip(1) {
                let above = across.row(y.saturating_sub(k));
                let below = across.row((y + k).min(self.h - 1));
                for ((o, &a), &b) in out.iter_mut().zip(above).zip(below) {
                    *o += weight * (a + b);
                }
            }
        })
    }

    pub fn blur(&self, sigma: f32) -> Self {
        if sigma > 4. {
            // Three running means come close to a wide bell curve.
            let r = ((sigma * sigma * 4. + 1.).sqrt() / 2. - 0.5).round() as usize;
            return self.mean(r).mean(r).mean(r);
        }
        let r = (3. * sigma).ceil() as usize;
        let mut half: Vec<f32> = (0..=r)
            .map(|k| (-0.5 * (k as f32 / sigma).powi(2)).exp())
            .collect();
        let sum = 2. * half.iter().sum::<f32>() - 1.;
        half.iter_mut().for_each(|v| *v /= sum);
        self.convolve(&half)
    }

    /// The mean of the square reaching `r` pixels each way.
    pub fn mean(&self, r: usize) -> Self {
        let scale = 1. / (2 * r + 1) as f32;
        let across = Self::from_rows(self.w, self.h, |y, out| {
            let mut padded = Vec::with_capacity(self.w + 2 * r);
            extend(&mut padded, self.row(y), r);
            let mut sum: f64 = padded[..2 * r].iter().copied().map(f64::from).sum();
            for (x, o) in out.iter_mut().enumerate() {
                sum += f64::from(padded[x + 2 * r]);
                *o = sum as f32 * scale;
                sum -= f64::from(padded[x]);
            }
        });
        let (w, h) = (self.w, self.h);
        let mut v = vec![0.; w * h];
        let threads = (w * h / 60_000).clamp(1, cores());
        let band = h.div_ceil(threads);
        std::thread::scope(|scope| {
            for (b, part) in v.chunks_mut(band * w).enumerate() {
                let across = &across;
                scope.spawn(move || {
                    let line = |y: isize| across.row(y.clamp(0, h as isize - 1) as usize);
                    let top = (b * band) as isize;
                    let mut sums = vec![0f64; w];
                    for y in top - r as isize..top + r as isize {
                        for (s, &a) in sums.iter_mut().zip(line(y)) {
                            *s += f64::from(a);
                        }
                    }
                    for (y, out) in (top..).zip(part.chunks_exact_mut(w)) {
                        let (add, drop) = (line(y + r as isize), line(y - r as isize));
                        for (((o, s), &a), &d) in out.iter_mut().zip(&mut sums).zip(add).zip(drop) {
                            *s += f64::from(a);
                            *o = *s as f32 * scale;
                            *s -= f64::from(d);
                        }
                    }
                });
            }
        });
        Self { w, h, v }
    }

    /// The lightest (or darkest) value reaching `r` pixels each way. Windows
    /// double in length, so a wide reach costs little more than a narrow one.
    fn extreme(&self, r: usize, pick: impl Fn(f32, f32) -> f32 + Sync + Copy) -> Self {
        let length = 2 * r + 1;
        let mut across = Self::from_rows(self.w, self.h, |y, out| {
            let mut near = Vec::with_capacity(self.w + 2 * r);
            extend(&mut near, self.row(y), r);
            let mut reach = 1;
            while reach < length {
                let shift = reach.min(length - reach);
                for i in 0..near.len() - shift {
                    near[i] = pick(near[i], near[i + shift]);
                }
                reach += shift;
            }
            out.copy_from_slice(&near[..self.w]);
        });
        // The same downwards, with the window starting `r` rows above.
        let h = self.h as isize;
        let mut reach = 1;
        let mut first = true;
        if length == 1 {
            return across;
        }
        while reach < length {
            let shift = reach.min(length - reach) as isize;
            let start = if first { r as isize } else { 0 };
            // Rows past the edges repeat the edge; keep `r` spare rows below.
            let total = if first { self.h + 2 * r } else { across.h };
            let from = &across;
            let next = Self::from_rows(self.w, total, |y, out| {
                let line = |y: isize| {
                    let y = y - start;
                    let last = if first { h - 1 } else { from.h as isize - 1 };
                    from.row(y.clamp(0, last) as usize)
                };
                let y = y as isize;
                for ((o, &a), &b) in out.iter_mut().zip(line(y)).zip(line(y + shift)) {
                    *o = pick(a, b);
                }
            });
            across = next;
            first = false;
            reach += shift as usize;
        }
        across.v.truncate(self.w * self.h);
        across.h = self.h;
        across
    }

    pub fn lightest(&self, r: usize) -> Self {
        self.extreme(r, f32::max)
    }

    pub fn darkest(&self, r: usize) -> Self {
        self.extreme(r, f32::min)
    }

    /// `factor` times as large. Straight lines between samples suit masks
    /// and slowly changing planes.
    pub fn enlarged(&self, factor: usize) -> Self {
        self.resampled(factor, |t| [0., 1. - t, t, 0.], false)
    }

    /// `factor` times as large along a curve through the samples, never
    /// lighter or darker than the two samples beside it.
    pub fn enlarged_smooth(&self, factor: usize) -> Self {
        self.resampled(factor, cubic, true)
    }

    fn resampled(
        &self,
        factor: usize,
        weights: impl Fn(f32) -> [f32; 4] + Sync,
        bound: bool,
    ) -> Self {
        if factor == 1 {
            return self.clone();
        }
        let place = |i: usize, n: usize| {
            let p = (i as f32 + 0.5) / factor as f32 - 0.5;
            let a = p.floor();
            let at = |k: f32| (a + k).clamp(0., n as f32 - 1.) as usize;
            ([at(-1.), at(0.), at(1.), at(2.)], weights(p - a))
        };
        let blend = |[a, b, c, d]: [f32; 4], [p, q, r, s]: [f32; 4]| {
            let v = a * p + b * q + c * r + d * s;
            if bound {
                v.clamp(b.min(c), b.max(c))
            } else {
                v
            }
        };
        let columns: Vec<_> = (0..self.w * factor).map(|x| place(x, self.w)).collect();
        let wide = Self::from_rows(self.w * factor, self.h, |y, out| {
            let from = self.row(y);
            for (o, (i, w)) in out.iter_mut().zip(&columns) {
                *o = blend(i.map(|i| from[i]), *w);
            }
        });
        Self::from_rows(self.w * factor, self.h * factor, |y, out| {
            let (i, w) = place(y, self.h);
            let [a, b, c, d] = i.map(|i| wide.row(i));
            for (x, o) in out.iter_mut().enumerate() {
                *o = blend([a[x], b[x], c[x], d[x]], w);
            }
        })
    }
}

fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        -0.5 * t + t2 - 0.5 * t3,
        1. - 2.5 * t2 + 1.5 * t3,
        0.5 * t + 2. * t2 - 1.5 * t3,
        -0.5 * t2 + 0.5 * t3,
    ]
}

/// `row` with its end values repeated `r` times on each side.
fn extend(out: &mut Vec<f32>, row: &[f32], r: usize) {
    out.clear();
    out.resize(r, row[0]);
    out.extend_from_slice(row);
    out.resize(row.len() + 2 * r, row[row.len() - 1]);
}

/// The value below which `share` of `values` fall; reorders them.
pub(crate) fn percentile(values: &mut [f32], share: f32) -> f32 {
    if values.is_empty() {
        return 0.;
    }
    let i = ((values.len() - 1) as f32 * share).round() as usize;
    *values.select_nth_unstable_by(i, f32::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize) -> Plane {
        Plane::from_rows(w, h, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                *v = ((x * 31 + y * 17 + x * y) % 97) as f32 / 97.;
            }
        })
    }

    #[test]
    fn filters_match_their_definitions_at_every_edge() {
        let p = picture(23, 17);
        let at = |x: isize, y: isize| p.row(y.clamp(0, 16) as usize)[x.clamp(0, 22) as usize];
        for r in [1, 2, 5, 9] {
            let (light, dark, mean) = (p.lightest(r), p.darkest(r), p.mean(r));
            for y in 0..17 {
                for x in 0..23 {
                    let near = || {
                        let r = r as isize;
                        (-r..=r).flat_map(move |dy| {
                            (-r..=r).map(move |dx| at(x as isize + dx, y as isize + dy))
                        })
                    };
                    assert_eq!(light.row(y)[x], near().fold(0., f32::max), "{r} {x} {y}");
                    assert_eq!(dark.row(y)[x], near().fold(1., f32::min), "{r} {x} {y}");
                    let n = (2 * r + 1).pow(2) as f32;
                    assert!((mean.row(y)[x] - near().sum::<f32>() / n).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn enlarging_keeps_flats_exact_and_adds_no_halo() {
        let mut p = Plane::new(12, 8, vec![0.7; 96]);
        for y in 0..8 {
            p.v[y * 12 + 5] = 0.1;
        }
        for factor in [2, 4] {
            let big = p.enlarged_smooth(factor);
            assert_eq!((big.w, big.h), (12 * factor, 8 * factor));
            assert!(big.v.iter().all(|&v| (0.0999..=0.7001).contains(&v)));
            assert!((big.row(3)[0] - 0.7).abs() < 1e-6);
        }
    }
}
