//! Function-based, axial and radial shadings (ISO 32000 §8.7.4.5.2-4), evaluated once per pixel at its centre
//! instead of over a mesh of triangles, so that detail finer than such a mesh survives.
//!
//! A radial shading paints the point `p` like the circle with `|p - c(s)| = r(s)` and `r(s) >= 0`; of two circles
//! through the point, the later one is on top. Neighbouring rows go to different threads, as slow regions of a
//! page are contiguous.

use crate::geom::Matrix;
use crate::par;
use crate::ps4::Calculator;

/// The functions a shading may use.
///
/// - `Sampled`: Type 0, one input: `size` samples of each output, linearly interpolated.
/// - `Exponential`: Type 2.
/// - `Stitching`: Type 3.
/// - `Calculator`: Type 4.
/// - `Each`: An array of functions with one output each.
pub enum Function {
    Sampled {
        domain: (f64, f64),
        encode: (f64, f64),
        samples: Vec<Vec<f64>>,
        range: Vec<(f64, f64)>,
    },
    Exponential {
        domain: (f64, f64),
        c0: Vec<f64>,
        c1: Vec<f64>,
        n: f64,
    },
    Stitching {
        domain: (f64, f64),
        bounds: Vec<f64>,
        encode: Vec<(f64, f64)>,
        parts: Vec<Function>,
    },
    Calculator(Box<Calculator>),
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
            Self::Sampled {
                domain,
                encode,
                samples,
                range,
            } => {
                ordered(domain)
                    && domain.0 < domain.1
                    && encode.0.is_finite()
                    && encode.1.is_finite()
                    && !samples.is_empty()
                    && samples.len() == range.len()
                    && !samples[0].is_empty()
                    && samples.iter().all(|s| s.len() == samples[0].len())
            }
            Self::Exponential { domain, c0, c1, n } => {
                let defined = (n.fract() == 0.0 || domain.0 >= 0.0)
                    && (*n >= 0.0 || domain.0 > 0.0 || domain.1 < 0.0);
                ordered(domain)
                    && n.is_finite()
                    && defined
                    && !c0.is_empty()
                    && c0.len() == c1.len()
            }
            Self::Stitching {
                domain,
                bounds,
                encode,
                parts,
            } => {
                let inside = bounds.windows(2).all(|w| w[0] <= w[1])
                    && bounds.iter().all(|b| (domain.0..=domain.1).contains(b));
                ordered(domain)
                    && inside
                    && !parts.is_empty()
                    && bounds.len() + 1 == parts.len()
                    && encode.len() == parts.len()
                    && parts.iter().all(|p| {
                        p.inputs() == 1 && p.outputs() == parts[0].outputs() && p.is_valid()
                    })
            }
            Self::Calculator(_) => true,
            Self::Each(f) => {
                !f.is_empty()
                    && f.iter()
                        .all(|p| p.outputs() == 1 && p.inputs() == f[0].inputs() && p.is_valid())
            }
        }
    }

    /// Evaluates every point; `out` has one vector of the same length per output.
    pub fn run(&self, inputs: &[&[f64]], out: &mut [Vec<f64>]) -> Option<()> {
        match self {
            Self::Calculator(c) => c.evaluator().run(inputs, out),
            Self::Each(f) => f
                .iter()
                .zip(out)
                .try_for_each(|(f, out)| f.run(inputs, std::slice::from_mut(out))),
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

    fn one(&self, t: f64, out: &mut [f64]) -> Option<()> {
        match self {
            Self::Sampled {
                domain,
                encode,
                samples,
                range,
            } => {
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
            Self::Stitching {
                domain,
                bounds,
                encode,
                parts,
            } => {
                let t = t.clamp(domain.0, domain.1);
                let k = bounds.iter().take_while(|&&b| t >= b).count();
                let lo = if k == 0 { domain.0 } else { bounds[k - 1] };
                let hi = bounds.get(k).copied().unwrap_or(domain.1);
                let (e0, e1) = encode[k];
                let u = if hi > lo {
                    e0 + (t - lo) * (e1 - e0) / (hi - lo)
                } else {
                    e0
                };
                parts[k].one(u, out)?;
            }
            Self::Calculator(_) | Self::Each(_) => {
                let mut buffers = vec![vec![0.0]; out.len()];
                self.run(&[&[t]], &mut buffers)?;
                out.iter_mut()
                    .zip(&buffers)
                    .for_each(|(out, v)| *out = v[0]);
            }
        }
        Some(())
    }
}

/// Where the shading's function argument comes from.
///
/// - `Plane`: Type 1: the point itself, through the shading's own /Matrix, inside its /Domain.
/// - `Axis`: Type 2: the projection on the axis from `from` to `to`.
/// - `Circles`: Type 3: circles between `from` and `to`, each `(x, y, radius)`.
pub enum Geometry {
    Plane {
        domain: [(f64, f64); 2],
        matrix: Matrix,
    },
    Axis {
        from: (f64, f64),
        to: (f64, f64),
        domain: (f64, f64),
        extend: (bool, bool),
    },
    Circles {
        from: (f64, f64, f64),
        to: (f64, f64, f64),
        domain: (f64, f64),
        extend: (bool, bool),
    },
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
        if matches!(self, Self::Plane { .. }) {
            2
        } else {
            1
        }
    }

    fn is_valid(&self) -> bool {
        let finite = |v: &[f64]| v.iter().all(|v| v.is_finite());
        match self {
            Self::Plane { domain, matrix } => {
                matrix.invert().is_some()
                    && domain.iter().all(|d| finite(&[d.0, d.1]) && d.0 <= d.1)
            }
            Self::Axis {
                from, to, domain, ..
            } => finite(&[from.0, from.1, to.0, to.1, domain.0, domain.1]) && from != to,
            Self::Circles {
                from, to, domain, ..
            } => {
                finite(&[from.0, from.1, from.2, to.0, to.1, to.2, domain.0, domain.1])
                    && from.2 >= 0.0
                    && to.2 >= 0.0
                    && from != to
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
                let inside =
                    x >= domain[0].0 && x <= domain[0].1 && y >= domain[1].0 && y <= domain[1].1;
                inside.then_some((x, y))
            }
            Self::Axis {
                from,
                to,
                domain,
                extend,
            } => {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                on(
                    ((x - from.0) * dx + (y - from.1) * dy) / (dx * dx + dy * dy),
                    domain,
                    extend,
                )
            }
            Self::Circles {
                from,
                to,
                domain,
                extend,
            } => {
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
                roots
                    .into_iter()
                    .filter(|s| from.2 + s * dr >= 0.0)
                    .find_map(|s| on(s, domain, extend))
            }
        }
    }
}

impl Shading {
    /// Whether the pieces fit; [`Shading::paint`] and the compositor check it before drawing.
    pub fn is_valid(&self) -> bool {
        self.geometry.is_valid()
            && self.function.is_valid()
            && self.function.inputs() == self.geometry.inputs()
    }

    /// Whether the colors follow one number, and what is painted has no holes: then they can be told from a few points.
    pub fn is_plain(&self) -> bool {
        match &self.geometry {
            Geometry::Plane { .. } => false,
            Geometry::Axis { .. } => true,
            Geometry::Circles {
                from, to, extend, ..
            } => {
                if from.2 < to.2 {
                    extend.0 || from.2 == 0.0
                } else {
                    extend.1 || to.2 == 0.0
                }
            }
        }
    }

    /// The space the geometry is written in, seen from the shading's target space.
    pub fn matrix(&self) -> Matrix {
        if let Geometry::Plane { matrix, .. } = &self.geometry {
            *matrix
        } else {
            Matrix::IDENTITY
        }
    }

    /// Evaluates a set of points given in the shading's own space. A point it does not paint keeps `None`.
    pub fn colours(
        &self,
        points: &[(f64, f64)],
        out: &mut [Vec<f64>],
        inside: &mut Vec<bool>,
    ) -> Option<()> {
        inside.clear();
        let (mut us, mut vs) = (
            Vec::with_capacity(points.len()),
            Vec::with_capacity(points.len()),
        );
        let mut last = self
            .geometry
            .argument(f64::NAN, f64::NAN)
            .unwrap_or((0.0, 0.0));
        for &(x, y) in points {
            let at = self.geometry.argument(x, y);
            inside.push(at.is_some());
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
        let to_shading = self
            .matrix()
            .then(ctm)
            .invert()
            .filter(|_| self.is_valid())?;
        let n = self.function.outputs();
        let mut rows: Vec<(Vec<f32>, Vec<bool>)> =
            (0..height).map(|_| Default::default()).collect();
        let failed = std::sync::atomic::AtomicBool::new(false);
        par::chunks_mut(
            &mut rows,
            1,
            || vec![Vec::new(); n],
            |out, y, row| {
                let points: Vec<(f64, f64)> = (0..width)
                    .map(|x| to_shading.apply(x as f64 + 0.5, y as f64 + 0.5))
                    .collect();
                let (values, inside) = &mut row[0];
                if self.colours(&points, out, inside).is_none() {
                    failed.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
                values.reserve_exact(width * n);
                for x in 0..width {
                    values.extend(out.iter().map(|o| o[x] as f32));
                }
            },
        );
        if failed.into_inner() {
            return None;
        }
        let mut painted = Painted {
            width,
            height,
            outputs: n,
            values: Vec::with_capacity(width * height * n),
            inside: Vec::with_capacity(width * height),
        };
        for (values, inside) in rows {
            painted.values.extend(values);
            painted.inside.extend(inside);
        }
        Some(painted)
    }

    /// The same for single pixels, as a picture one of them high.
    pub fn paint_at(&self, ctm: &Matrix, pixels: &[(u32, u32)]) -> Option<Painted> {
        const BLOCK: usize = 512;
        let to_shading = self
            .matrix()
            .then(ctm)
            .invert()
            .filter(|_| self.is_valid())?;
        let n = self.function.outputs();
        let mut painted = Painted {
            width: pixels.len(),
            height: 1,
            outputs: n,
            values: vec![0.0; pixels.len() * n],
            inside: vec![false; pixels.len()],
        };
        let failed = std::sync::atomic::AtomicBool::new(false);
        let mut blocks: Vec<_> = pixels
            .chunks(BLOCK)
            .zip(painted.values.chunks_mut(BLOCK * n))
            .zip(painted.inside.chunks_mut(BLOCK))
            .collect();
        par::chunks_mut(
            &mut blocks,
            1,
            || (vec![Vec::new(); n], Vec::new()),
            |(out, on), _, block| {
                let ((pixels, values), inside) = &mut block[0];
                let points: Vec<_> = pixels
                    .iter()
                    .map(|&(x, y)| to_shading.apply(f64::from(x) + 0.5, f64::from(y) + 0.5))
                    .collect();
                if self.colours(&points, out, on).is_none() {
                    failed.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
                inside.copy_from_slice(on);
                for (x, to) in values.chunks_exact_mut(n).enumerate() {
                    to.iter_mut()
                        .zip(out.iter())
                        .for_each(|(to, o)| *to = o[x] as f32);
                }
            },
        );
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
            let (own, above, below) = (
                row(y),
                row(y.saturating_sub(1)),
                row((y + 1).min(height - 1)),
            );
            for x in 0..width {
                let p = &own[x];
                if differ(p, &above[x])
                    || differ(p, &below[x])
                    || differ(p, &own[x.saturating_sub(1)])
                    || differ(p, &own[(x + 1).min(width - 1)])
                {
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
mod tests;
