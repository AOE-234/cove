//! Function-based, axial and radial shadings (ISO 32000 §8.7.4.5.2-4), evaluated once per pixel at its centre
//! instead of over a mesh of triangles, so that detail finer than such a mesh survives.

use crate::geom::Matrix;
use crate::par;
use crate::ps4::Calculator;

/// The functions a shading may use.
pub enum Function {
    /// Type 0, one input: `size` samples of each output, linearly interpolated.
    Sampled { domain: (f64, f64), encode: (f64, f64), samples: Vec<Vec<f64>>, range: Vec<(f64, f64)> },
    /// Type 2.
    Exponential { domain: (f64, f64), c0: Vec<f64>, c1: Vec<f64>, n: f64 },
    /// Type 3.
    Stitching { domain: (f64, f64), bounds: Vec<f64>, encode: Vec<(f64, f64)>, parts: Vec<Function> },
    /// Type 4.
    Calculator(Box<Calculator>),
    /// An array of functions with one output each.
    Each(Vec<Function>),
}

impl Function {
    pub fn inputs(&self) -> usize {
        match self {
            Self::Calculator(c) => c.inputs(),
            Self::Each(f) => f.first().map_or(0, Self::inputs),
            _ => 1,
        }
    }

    pub fn outputs(&self) -> usize {
        match self {
            Self::Sampled { samples, .. } => samples.len(),
            Self::Exponential { c0, .. } => c0.len(),
            Self::Stitching { parts, .. } => parts.first().map_or(0, Self::outputs),
            Self::Calculator(c) => c.outputs(),
            Self::Each(f) => f.iter().map(Self::outputs).sum(),
        }
    }

    /// Whether the parts fit together. Checked once, before any pixel.
    pub fn is_valid(&self) -> bool {
        let ordered = |d: &(f64, f64)| d.0.is_finite() && d.1.is_finite() && d.0 <= d.1;
        match self {
            Self::Sampled { domain, encode, samples, range } => {
                ordered(domain) && domain.0 < domain.1 && encode.0.is_finite() && encode.1.is_finite()
                    && !samples.is_empty() && samples.len() == range.len() && !samples[0].is_empty()
                    && samples.iter().all(|s| s.len() == samples[0].len())
            }
            Self::Exponential { domain, c0, c1, n } => {
                let defined = (n.fract() == 0.0 || domain.0 >= 0.0) && (*n >= 0.0 || domain.0 > 0.0 || domain.1 < 0.0);
                ordered(domain) && n.is_finite() && defined && !c0.is_empty() && c0.len() == c1.len()
            }
            Self::Stitching { domain, bounds, encode, parts } => {
                let inside = bounds.windows(2).all(|w| w[0] <= w[1]) && bounds.iter().all(|b| (domain.0..=domain.1).contains(b));
                ordered(domain) && inside && !parts.is_empty() && bounds.len() + 1 == parts.len() && encode.len() == parts.len()
                    && parts.iter().all(|p| p.inputs() == 1 && p.outputs() == parts[0].outputs() && p.is_valid())
            }
            Self::Calculator(_) => true,
            Self::Each(f) => !f.is_empty() && f.iter().all(|p| p.outputs() == 1 && p.inputs() == f[0].inputs() && p.is_valid()),
        }
    }

    /// Evaluates every point; `out` has one vector of the same length per output.
    pub fn run(&self, inputs: &[&[f64]], out: &mut [Vec<f64>]) -> Option<()> {
        match self {
            Self::Calculator(c) => c.evaluator().run(inputs, out),
            Self::Each(f) => f.iter().zip(out).try_for_each(|(f, out)| f.run(inputs, std::slice::from_mut(out))),
            _ => {
                let mut one = vec![0.0; out.len()];
                for (p, &t) in inputs.first()?.iter().enumerate() {
                    self.one(t, &mut one)?;
                    out.iter_mut().zip(&one).for_each(|(out, v)| out[p] = *v);
                }
                Some(())
            }
        }
    }

    /// One point of a function of one input.
    fn one(&self, t: f64, out: &mut [f64]) -> Option<()> {
        match self {
            Self::Sampled { domain, encode, samples, range } => {
                let last = (samples[0].len() - 1) as f64;
                let t = t.clamp(domain.0, domain.1);
                let e = encode.0 + (t - domain.0) * (encode.1 - encode.0) / (domain.1 - domain.0);
                let e = e.clamp(0.0, last);
                let (i, f) = (e.floor() as usize, e.fract());
                for ((out, s), r) in out.iter_mut().zip(samples).zip(range) {
                    let next = s[(i + 1).min(s.len() - 1)];
                    *out = (s[i] + (next - s[i]) * f).clamp(r.0, r.1);
                }
            }
            Self::Exponential { domain, c0, c1, n } => {
                let t = t.clamp(domain.0, domain.1);
                let p = if *n == 1.0 { t } else { t.powf(*n) };
                for ((out, a), b) in out.iter_mut().zip(c0).zip(c1) {
                    *out = a + p * (b - a);
                }
            }
            Self::Stitching { domain, bounds, encode, parts } => {
                let t = t.clamp(domain.0, domain.1);
                let k = bounds.iter().take_while(|&&b| t >= b).count();
                let lo = if k == 0 { domain.0 } else { bounds[k - 1] };
                let hi = bounds.get(k).copied().unwrap_or(domain.1);
                let (e0, e1) = encode[k];
                let u = if hi > lo { e0 + (t - lo) * (e1 - e0) / (hi - lo) } else { e0 };
                parts[k].one(u, out)?;
            }
            Self::Calculator(_) | Self::Each(_) => {
                let mut buffers = vec![vec![0.0]; out.len()];
                self.run(&[&[t]], &mut buffers)?;
                out.iter_mut().zip(&buffers).for_each(|(out, v)| *out = v[0]);
            }
        }
        Some(())
    }
}

/// Where the shading's function argument comes from.
pub enum Geometry {
    /// Type 1: the point itself, through the shading's own /Matrix, inside its /Domain.
    Plane { domain: [(f64, f64); 2], matrix: Matrix },
    /// Type 2: the projection on the axis from `from` to `to`.
    Axis { from: (f64, f64), to: (f64, f64), domain: (f64, f64), extend: (bool, bool) },
    /// Type 3: circles between `from` and `to`, each `(x, y, radius)`.
    Circles { from: (f64, f64, f64), to: (f64, f64, f64), domain: (f64, f64), extend: (bool, bool) },
}

pub struct Shading {
    pub geometry: Geometry,
    pub function: Function,
}

/// Colour components in the shading's colour space, and which pixels it paints.
pub struct Painted {
    pub width: usize,
    pub height: usize,
    pub outputs: usize,
    pub values: Vec<f32>,
    pub inside: Vec<bool>,
}

impl Geometry {
    fn inputs(&self) -> usize {
        if matches!(self, Self::Plane { .. }) { 2 } else { 1 }
    }

    fn is_valid(&self) -> bool {
        let finite = |v: &[f64]| v.iter().all(|v| v.is_finite());
        match self {
            Self::Plane { domain, matrix } => {
                matrix.invert().is_some() && domain.iter().all(|d| finite(&[d.0, d.1]) && d.0 <= d.1)
            }
            Self::Axis { from, to, domain, .. } => finite(&[from.0, from.1, to.0, to.1, domain.0, domain.1]) && from != to,
            Self::Circles { from, to, domain, .. } => {
                finite(&[from.0, from.1, from.2, to.0, to.1, to.2, domain.0, domain.1]) && from.2 >= 0.0 && to.2 >= 0.0 && from != to
            }
        }
    }

    /// The function's argument at a point of the shading's space, or `None` where it paints nothing.
    pub fn argument(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let on = |s: f64, domain: &(f64, f64), extend: &(bool, bool)| {
            let s = match s {
                s if s < 0.0 => extend.0.then_some(0.0)?,
                s if s > 1.0 => extend.1.then_some(1.0)?,
                s => s,
            };
            Some((domain.0 + s * (domain.1 - domain.0), 0.0))
        };
        match self {
            Self::Plane { domain, .. } => {
                let inside = x >= domain[0].0 && x <= domain[0].1 && y >= domain[1].0 && y <= domain[1].1;
                inside.then_some((x, y))
            }
            Self::Axis { from, to, domain, extend } => {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                on(((x - from.0) * dx + (y - from.1) * dy) / (dx * dx + dy * dy), domain, extend)
            }
            Self::Circles { from, to, domain, extend } => {
                // |p - c(s)| = r(s), with r(s) >= 0; of two circles through the point, the later one is on top.
                let (cx, cy, dr) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
                let (px, py) = (x - from.0, y - from.1);
                let a = cx * cx + cy * cy - dr * dr;
                let b = px * cx + py * cy + from.2 * dr;
                let c = px * px + py * py - from.2 * from.2;
                let roots = if a.abs() <= 1e-12 * (cx * cx + cy * cy + dr * dr) {
                    [if b == 0.0 { f64::NAN } else { c / (2.0 * b) }, f64::NAN]
                } else {
                    let d = (b * b - a * c).sqrt();
                    let (p, q) = ((b + d) / a, (b - d) / a);
                    [p.max(q), p.min(q)]
                };
                roots.into_iter().filter(|s| from.2 + s * dr >= 0.0).find_map(|s| on(s, domain, extend))
            }
        }
    }
}

impl Shading {
    /// Whether the pieces fit; [`Shading::paint`] and the compositor check it before drawing.
    pub fn is_valid(&self) -> bool {
        self.geometry.is_valid() && self.function.is_valid() && self.function.inputs() == self.geometry.inputs()
    }

    /// Whether the colors follow one number, and what is painted has no holes: then they can be told from a few points.
    pub fn is_plain(&self) -> bool {
        match &self.geometry {
            Geometry::Plane { .. } => false,
            Geometry::Axis { .. } => true,
            Geometry::Circles { from, to, extend, .. } => if from.2 < to.2 { extend.0 || from.2 == 0.0 } else { extend.1 || to.2 == 0.0 },
        }
    }

    /// The space the geometry is written in, seen from the shading's target space.
    pub fn matrix(&self) -> Matrix {
        if let Geometry::Plane { matrix, .. } = &self.geometry { *matrix } else { Matrix::IDENTITY }
    }

    /// Evaluates a set of points given in the shading's own space. A point it does not paint keeps `None`.
    pub fn colours(&self, points: &[(f64, f64)], out: &mut [Vec<f64>], inside: &mut Vec<bool>) -> Option<()> {
        inside.clear();
        let (mut us, mut vs) = (Vec::with_capacity(points.len()), Vec::with_capacity(points.len()));
        let mut last = self.geometry.argument(f64::NAN, f64::NAN).unwrap_or((0.0, 0.0));
        for &(x, y) in points {
            let at = self.geometry.argument(x, y);
            inside.push(at.is_some());
            // A point outside repeats its neighbour: it costs no iterations of its own.
            last = at.unwrap_or(last);
            us.push(last.0);
            vs.push(last.1);
        }
        out.iter_mut().for_each(|o| o.resize(points.len(), 0.0));
        let inputs: [&[f64]; 2] = [&us, &vs];
        self.function.run(&inputs[..self.geometry.inputs()], out)
    }

    /// Paints `width x height` pixels whose space `ctm` maps the shading's target space to. `None` for geometry or a
    /// function outside the specification, or a function that breaks its stack.
    pub fn paint(&self, ctm: &Matrix, width: usize, height: usize) -> Option<Painted> {
        let to_shading = self.matrix().then(ctm).invert().filter(|_| self.is_valid())?;
        let n = self.function.outputs();
        let mut rows: Vec<(Vec<f32>, Vec<bool>)> = (0..height).map(|_| Default::default()).collect();
        let failed = std::sync::atomic::AtomicBool::new(false);
        // Neighbouring rows go to different threads: slow regions of a page are contiguous.
        par::chunks_mut(&mut rows, 1, || vec![Vec::new(); n], |out, y, row| {
            let points: Vec<(f64, f64)> = (0..width).map(|x| to_shading.apply(x as f64 + 0.5, y as f64 + 0.5)).collect();
            let (values, inside) = &mut row[0];
            if self.colours(&points, out, inside).is_none() {
                failed.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            values.reserve_exact(width * n);
            for x in 0..width {
                values.extend(out.iter().map(|o| o[x] as f32));
            }
        });
        if failed.into_inner() {
            return None;
        }
        let mut painted = Painted { width, height, outputs: n, values: Vec::with_capacity(width * height * n), inside: Vec::with_capacity(width * height) };
        for (values, inside) in rows {
            painted.values.extend(values);
            painted.inside.extend(inside);
        }
        Some(painted)
    }

    /// The same for single pixels, as a picture one of them high.
    pub fn paint_at(&self, ctm: &Matrix, pixels: &[(u32, u32)]) -> Option<Painted> {
        const BLOCK: usize = 512;
        let to_shading = self.matrix().then(ctm).invert().filter(|_| self.is_valid())?;
        let n = self.function.outputs();
        let mut painted = Painted { width: pixels.len(), height: 1, outputs: n, values: vec![0.0; pixels.len() * n], inside: vec![false; pixels.len()] };
        let failed = std::sync::atomic::AtomicBool::new(false);
        let mut blocks: Vec<_> = pixels.chunks(BLOCK).zip(painted.values.chunks_mut(BLOCK * n)).zip(painted.inside.chunks_mut(BLOCK)).collect();
        par::chunks_mut(&mut blocks, 1, || (vec![Vec::new(); n], Vec::new()), |(out, on), _, block| {
            let ((pixels, values), inside) = &mut block[0];
            let points: Vec<_> = pixels.iter().map(|&(x, y)| to_shading.apply(f64::from(x) + 0.5, f64::from(y) + 0.5)).collect();
            if self.colours(&points, out, on).is_none() {
                failed.store(true, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            inside.copy_from_slice(on);
            for (x, to) in values.chunks_exact_mut(n).enumerate() {
                to.iter_mut().zip(out.iter()).for_each(|(to, o)| *to = o[x] as f32);
            }
        });
        drop(blocks);
        (!failed.into_inner()).then_some(painted)
    }
}

/// The pixels of a picture that differ from one beside, above or below them by more than `most` in any colour.
/// `None` if there are more than one in four.
pub fn standing_out(rgba: &[[u8; 4]], width: usize, most: u8) -> Option<Vec<(u32, u32)>> {
    let height = rgba.len() / width.max(1);
    let differ = |a: &[u8; 4], b: &[u8; 4]| a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > most);
    let rows = par::map(height.div_ceil(ROWS), |i| {
        let mut found = Vec::new();
        for y in i * ROWS..height.min((i + 1) * ROWS) {
            let row = |y: usize| &rgba[y * width..(y + 1) * width];
            let (own, above, below) = (row(y), row(y.saturating_sub(1)), row((y + 1).min(height - 1)));
            for x in 0..width {
                let p = &own[x];
                if differ(p, &above[x]) || differ(p, &below[x]) || differ(p, &own[x.saturating_sub(1)]) || differ(p, &own[(x + 1).min(width - 1)]) {
                    found.push((x as u32, y as u32));
                }
            }
        }
        found
    });
    let count: usize = rows.iter().map(Vec::len).sum();
    (count <= rgba.len() / 4).then(|| rows.concat())
}

const ROWS: usize = 16;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    fn ramp() -> Function {
        Function::Exponential { domain: (0.0, 1.0), c0: vec![0.0, 1.0], c1: vec![1.0, 0.25], n: 1.0 }
    }

    #[test]
    fn axial_shading_projects_and_extends() {
        let axis = |extend| Shading { geometry: Geometry::Axis { from: (2.0, 0.0), to: (6.0, 0.0), domain: (0.0, 1.0), extend }, function: ramp() };
        let p = axis((true, false)).paint(&Matrix::IDENTITY, 8, 2).unwrap();
        let want = [0.0, 1.0, 0.0, 1.0, 0.125, 0.90625, 0.375, 0.71875, 0.625, 0.53125, 0.875, 0.34375];
        assert_eq!(p.values[..12], want);
        assert_eq!(p.inside[..8], [true, true, true, true, true, true, false, false]);
    }

    #[test]
    fn single_pixels_come_out_as_in_the_whole() {
        let axis = Shading { geometry: Geometry::Axis { from: (2.0, 0.0), to: (600.0, 0.0), domain: (0.0, 1.0), extend: (true, false) }, function: ramp() };
        let ctm = Matrix::new(1.0, 0.25, -0.5, 1.0, 3.0, 0.0);
        let whole = axis.paint(&ctm, 700, 9).unwrap();
        let pixels: Vec<_> = (0..9).flat_map(|y| (0..700).map(move |x| (x, y))).collect();
        let single = axis.paint_at(&ctm, &pixels).unwrap();
        assert_eq!((single.values, single.inside), (whole.values, whole.inside));
    }

    #[test]
    fn only_pixels_unlike_their_neighbours_stand_out() {
        let mut picture = vec![[9, 9, 9, 255]; 40 * 30];
        picture[5 * 40 + 7] = [9, 90, 9, 255];
        picture[29 * 40 + 39] = [12, 9, 9, 255];
        assert_eq!(standing_out(&picture, 40, 16).unwrap(), [(7, 4), (6, 5), (7, 5), (8, 5), (7, 6)]);
        assert_eq!(standing_out(&picture, 40, 2).unwrap().len(), 8);
        picture.iter_mut().step_by(2).for_each(|p| p[0] = 200);
        assert_eq!(standing_out(&picture, 40, 16), None);
    }

    /// The circle found for a point does pass through it, and no later one does.
    #[test]
    fn radial_shading_picks_the_topmost_circle() {
        let mut rng = Rng::new(1);
        for _ in 0..4000 {
            let mut c = || (rng.real(-5.0, 5.0), rng.real(-5.0, 5.0), rng.real(0.0, 4.0));
            let (from, to) = (c(), c());
            let g = Geometry::Circles { from, to, domain: (0.0, 1.0), extend: (false, false) };
            let (x, y) = (rng.real(-8.0, 8.0), rng.real(-8.0, 8.0));
            let miss = |s: f64| {
                let at = |a: f64, b: f64| a + (b - a) * s;
                (x - at(from.0, to.0)).hypot(y - at(from.1, to.1)) - at(from.2, to.2)
            };
            let found = g.argument(x, y).map(|a| a.0);
            if let Some(s) = found {
                assert!(miss(s).abs() < 1e-6, "{from:?} {to:?} {s}");
            }
            // The sign of the distance changes across every circle through the point.
            let start = found.map_or(0.0, |s| s + 1e-3);
            let steps: Vec<f64> = (0..=500).map(|i| start + (1.0 - start) * f64::from(i) / 500.0).filter(|s| *s <= 1.0).map(miss).collect();
            assert!(steps.windows(2).all(|w| (w[0] > 0.0) == (w[1] > 0.0)), "{from:?} {to:?} at {x} {y}: {found:?}");
        }
    }

    #[test]
    fn stitched_and_sampled_functions_interpolate() {
        let sampled = Function::Sampled { domain: (0.0, 1.0), encode: (0.0, 2.0), samples: vec![vec![0.0, 1.0, 0.0]], range: vec![(0.0, 1.0)] };
        let up = Function::Exponential { domain: (0.0, 1.0), c0: vec![0.0], c1: vec![1.0], n: 2.0 };
        let f = Function::Stitching { domain: (0.0, 2.0), bounds: vec![1.0], encode: vec![(0.0, 1.0), (1.0, 0.0)], parts: vec![sampled, up] };
        assert!(f.is_valid());
        let mut out = vec![vec![0.0; 6]];
        f.run(&[&[0.25, 0.5, 0.75, 1.0, 1.5, 9.0]], &mut out).unwrap();
        assert_eq!(out[0], [0.5, 1.0, 0.5, 1.0, 0.25, 0.0]);
    }

    #[test]
    fn plane_shading_matches_the_interpreter_everywhere() {
        let source = b"{ 2 copy mul 0.01 mul sin 1 add 2 div 3 1 roll 0.9 mul sin exch 1.3 mul cos add 2 add 4 div dup 1 exch sub }";
        let domain = [(0.0, 100.0), (0.0, 60.0)];
        let make = || Calculator::new(source, &domain, &[(0.0, 1.0); 3]).unwrap();
        let matrix = Matrix::new(1.5, 0.4, -0.3, 1.2, 10.0, 5.0);
        let s = Shading { geometry: Geometry::Plane { domain, matrix }, function: Function::Calculator(Box::new(make())) };
        let ctm = Matrix::new(1.0, 0.0, 0.0, -1.0, 0.0, 120.0);
        let p = s.paint(&ctm, 170, 120).unwrap();
        let (c, inverse) = (make(), matrix.then(&ctm).invert().unwrap());
        for (i, inside) in p.inside.iter().enumerate() {
            let (x, y) = inverse.apply((i % 170) as f64 + 0.5, (i / 170) as f64 + 0.5);
            assert_eq!(*inside, (0.0..=100.0).contains(&x) && (0.0..=60.0).contains(&y));
            if *inside {
                let want: Vec<f32> = c.eval(&[x, y]).unwrap().iter().map(|v| *v as f32).collect();
                assert_eq!(p.values[i * 3..][..3], want[..]);
            }
        }
        assert!(p.inside.iter().filter(|i| **i).count() > 5000);
    }
}
