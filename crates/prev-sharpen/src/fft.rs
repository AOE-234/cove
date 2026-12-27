//! A square Fourier transform for restoring tiles. Forward passes leave the
//! frequencies in digit-reversed, transposed order and inverse passes read
//! them so, which saves the shuffling: a filter transformed the same way
//! lines up with the picture it multiplies.
use std::f32::consts::TAU;

#[derive(Clone, Default)]
pub(crate) struct Field {
    pub re: Vec<f32>,
    pub im: Vec<f32>,
}

impl Field {
    pub fn new(len: usize) -> Self {
        Self {
            re: vec![0.; len],
            im: vec![0.; len],
        }
    }
}

pub(crate) struct Fft {
    n: usize,
    /// Three factors for each butterfly of each radix-4 stage.
    stages: Vec<Vec<[f32; 6]>>,
    /// The frequency stored at each place along either axis.
    pub order: Vec<usize>,
}

impl Fft {
    /// `n` is a power of two.
    pub fn new(n: usize) -> Self {
        debug_assert!(n.is_power_of_two() && n >= 4);
        let mut stages = Vec::new();
        let mut order = vec![0];
        let mut len = n;
        let mut stride = 1;
        while len >= 4 {
            let turn = -TAU / len as f32;
            stages.push(
                (0..len / 4)
                    .map(|j| {
                        let w = |k: usize| ((j * k) as f32 * turn).sin_cos();
                        let ((s1, c1), (s2, c2), (s3, c3)) = (w(1), w(2), w(3));
                        [c1, s1, c2, s2, c3, s3]
                    })
                    .collect(),
            );
            order = (order.iter())
                .flat_map(|&f| (0..4).map(move |k| f + k * stride))
                .collect();
            stride *= 4;
            len /= 4;
        }
        if len == 2 {
            order = order.iter().flat_map(|&f| [f, f + stride]).collect();
        }
        Self { n, stages, order }
    }

    pub fn forward(&self, field: &mut Field, spare: &mut Field) {
        self.down(field);
        transpose(&field.re, &mut spare.re, self.n);
        transpose(&field.im, &mut spare.im, self.n);
        std::mem::swap(field, spare);
        self.down(field);
    }

    /// Unscaled: the caller divides by n².
    pub fn inverse(&self, field: &mut Field, spare: &mut Field) {
        self.up(field);
        transpose(&field.re, &mut spare.re, self.n);
        transpose(&field.im, &mut spare.im, self.n);
        std::mem::swap(field, spare);
        self.up(field);
    }

    /// Transform every column, whole rows at a time.
    fn down(&self, field: &mut Field) {
        let n = self.n;
        let mut len = n;
        for stage in &self.stages {
            for (re, im) in
                (field.re.chunks_exact_mut(len * n)).zip(field.im.chunks_exact_mut(len * n))
            {
                quarters(re, im, n, |j, a, b, c, d| {
                    let [c1, s1, c2, s2, c3, s3] = stage[j];
                    for i in 0..n {
                        let (ar, ai) = (a.0[i] + c.0[i], a.1[i] + c.1[i]);
                        let (br, bi) = (a.0[i] - c.0[i], a.1[i] - c.1[i]);
                        let (cr, ci) = (b.0[i] + d.0[i], b.1[i] + d.1[i]);
                        let (dr, di) = (b.1[i] - d.1[i], d.0[i] - b.0[i]);
                        a.0[i] = ar + cr;
                        a.1[i] = ai + ci;
                        let (r, m) = (br + dr, bi + di);
                        b.0[i] = r * c1 - m * s1;
                        b.1[i] = r * s1 + m * c1;
                        let (r, m) = (ar - cr, ai - ci);
                        c.0[i] = r * c2 - m * s2;
                        c.1[i] = r * s2 + m * c2;
                        let (r, m) = (br - dr, bi - di);
                        d.0[i] = r * c3 - m * s3;
                        d.1[i] = r * s3 + m * c3;
                    }
                });
            }
            len /= 4;
        }
        if len == 2 {
            pairs(&mut field.re, n);
            pairs(&mut field.im, n);
        }
    }

    fn up(&self, field: &mut Field) {
        let n = self.n;
        let mut len = n >> (2 * self.stages.len());
        if len == 2 {
            pairs(&mut field.re, n);
            pairs(&mut field.im, n);
        }
        for stage in self.stages.iter().rev() {
            len *= 4;
            for (re, im) in
                (field.re.chunks_exact_mut(len * n)).zip(field.im.chunks_exact_mut(len * n))
            {
                quarters(re, im, n, |j, a, b, c, d| {
                    let [c1, s1, c2, s2, c3, s3] = stage[j];
                    for i in 0..n {
                        let (br, bi) = (b.0[i] * c1 + b.1[i] * s1, b.1[i] * c1 - b.0[i] * s1);
                        let (cr, ci) = (c.0[i] * c2 + c.1[i] * s2, c.1[i] * c2 - c.0[i] * s2);
                        let (dr, di) = (d.0[i] * c3 + d.1[i] * s3, d.1[i] * c3 - d.0[i] * s3);
                        let (pr, pi) = (a.0[i] + cr, a.1[i] + ci);
                        let (qr, qi) = (a.0[i] - cr, a.1[i] - ci);
                        let (sr, si) = (br + dr, bi + di);
                        let (tr, ti) = (di - bi, br - dr);
                        a.0[i] = pr + sr;
                        a.1[i] = pi + si;
                        b.0[i] = qr + tr;
                        b.1[i] = qi + ti;
                        c.0[i] = pr - sr;
                        c.1[i] = pi - si;
                        d.0[i] = qr - tr;
                        d.1[i] = qi - ti;
                    }
                });
            }
        }
    }
}

type Row<'a> = (&'a mut [f32], &'a mut [f32]);

/// Visit matching rows of the four quarters of one group.
#[inline(always)]
fn quarters(
    re: &mut [f32],
    im: &mut [f32],
    n: usize,
    mut visit: impl FnMut(usize, Row, Row, Row, Row),
) {
    let quarter = re.len() / 4;
    let (ab, cd) = re.split_at_mut(2 * quarter);
    let ((ar, br), (cr, dr)) = (ab.split_at_mut(quarter), cd.split_at_mut(quarter));
    let (ab, cd) = im.split_at_mut(2 * quarter);
    let ((ai, bi), (ci, di)) = (ab.split_at_mut(quarter), cd.split_at_mut(quarter));
    for j in 0..quarter / n {
        let at = j * n..(j + 1) * n;
        visit(
            j,
            (&mut ar[at.clone()], &mut ai[at.clone()]),
            (&mut br[at.clone()], &mut bi[at.clone()]),
            (&mut cr[at.clone()], &mut ci[at.clone()]),
            (&mut dr[at.clone()], &mut di[at]),
        );
    }
}

fn pairs(values: &mut [f32], n: usize) {
    for pair in values.chunks_exact_mut(2 * n) {
        let (a, b) = pair.split_at_mut(n);
        for (a, b) in a.iter_mut().zip(b) {
            (*a, *b) = (*a + *b, *a - *b);
        }
    }
}

fn transpose(from: &[f32], to: &mut [f32], n: usize) {
    const SQUARE: usize = 8;
    for top in (0..n).step_by(SQUARE) {
        for left in (0..n).step_by(SQUARE) {
            for y in top..(top + SQUARE).min(n) {
                for x in left..(left + SQUARE).min(n) {
                    to[x * n + y] = from[y * n + x];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_definition_and_returns_the_picture() {
        for n in [4, 8, 16, 32, 128] {
            let fft = Fft::new(n);
            let picture: Vec<f32> = (0..n * n)
                .map(|i| ((i * 7919 + i * i * 31) % 101) as f32 / 101.)
                .collect();
            let mut field = Field::new(n * n);
            field.re.copy_from_slice(&picture);
            let mut spare = Field::new(n * n);
            fft.forward(&mut field, &mut spare);
            for (py, px) in [(0, 0), (1, 2), (n - 1, n / 2), (n / 2, 3)] {
                // Transposed: rows of the result are the picture's columns.
                let (fx, fy) = (fft.order[py], fft.order[px]);
                let (mut re, mut im) = (0f64, 0f64);
                for (i, &v) in picture.iter().enumerate() {
                    let (s, c) = (-std::f64::consts::TAU
                        * ((i % n * fx % n + i / n * fy % n) as f64 / n as f64))
                        .sin_cos();
                    re += f64::from(v) * c;
                    im += f64::from(v) * s;
                }
                let i = py * n + px;
                assert!((f64::from(field.re[i]) - re).abs() < 0.02, "{n} {py} {px}");
                assert!((f64::from(field.im[i]) - im).abs() < 0.02, "{n} {py} {px}");
            }
            fft.inverse(&mut field, &mut spare);
            for (&v, &back) in picture.iter().zip(&field.re) {
                assert!((back / (n * n) as f32 - v).abs() < 1e-5);
            }
        }
    }
}
