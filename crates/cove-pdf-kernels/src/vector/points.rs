//! Clouds of tiny marks of one colour: zero-length strokes with round caps (ISO 32000-2 §8.5.3.2 paints a disc),
//! short segments and small quadrilaterals.
//!
//! Opaque marks of one colour in a row are one shape, their union, so each only has to set the sample points it
//! covers: 16 x 16 to a pixel. The colour is blended once at the end.
//!
//! Marks are sorted into bands of `BAND` pixel rows when there are enough to share.

use super::path::{Cap, Point, Segment};
use crate::geom::Matrix;
use crate::par;

const SIDE: usize = 16;
type Samples = [u16; SIDE];

/// The image of a round pen under a matrix: an ellipse, stored as what one horizontal line sees of it.
///
/// - `tall`: Half its height.
/// - `lean`: How far its middle shifts sideways for each unit down, and half its width through the middle.
#[derive(Clone, Copy, Debug)]
pub struct Nib {
    tall: f64,
    lean: f64,
    half: f64,
    linear: Matrix,
    radius: f64,
}

impl Nib {
    /// `None` for a width or matrix that gives no area.
    pub fn new(width: f64, ctm: &Matrix) -> Option<Self> {
        let r = width / 2.0;
        let xx = (ctm.a * ctm.a + ctm.c * ctm.c) * r * r;
        let xy = (ctm.a * ctm.b + ctm.c * ctm.d) * r * r;
        let yy = (ctm.b * ctm.b + ctm.d * ctm.d) * r * r;
        let rest = xx - xy * xy / yy;
        let linear = Matrix {
            e: 0.0,
            f: 0.0,
            ..*ctm
        };
        (rest > 0.0 && rest.is_finite() && yy.is_finite()).then(|| Self {
            tall: yy.sqrt(),
            lean: xy / yy,
            half: rest.sqrt(),
            linear,
            radius: r,
        })
    }
}

/// A mark, in user space.
///
/// - `Dash`: A segment with round caps.
/// - `Quad`: A convex quadrilateral.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    Dot(Point),
    Dash(Point, Point),
    Quad([Point; 4]),
}

impl Mark {
    /// The mark a stroked two-point subpath leaves, or `None` if it paints nothing: a zero-length one with butt or
    /// square caps. Segments with those caps belong to the ordinary stroker (`Err`).
    pub fn of_segment(a: Point, b: Point, cap: Cap) -> Result<Option<Self>, ()> {
        match (a == b, cap) {
            (true, Cap::Round) => Ok(Some(Self::Dot(a))),
            (true, _) => Ok(None),
            (false, Cap::Round) => Ok(Some(Self::Dash(a, b))),
            _ => Err(()),
        }
    }

    /// A filled path of four straight sides, if it is convex: then both rules fill the same.
    pub fn of_quad(path: &[Segment]) -> Option<Self> {
        let (sides, close) = path.split_at_checked(4)?;
        let &[
            Segment::Move(a),
            Segment::Line(b),
            Segment::Line(c),
            Segment::Line(d),
        ] = sides
        else {
            return None;
        };
        if !matches!(close, [] | [Segment::Close]) {
            return None;
        }
        let q = [a, b, c, d];
        let turn = |i: usize| {
            let (o, p, r) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
            (p.0 - o.0) * (r.1 - p.1) - (p.1 - o.1) * (r.0 - p.0)
        };
        let turns = [turn(0), turn(1), turn(2), turn(3)];
        (turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0)).then_some(Self::Quad(q))
    }
}

pub struct Cloud {
    w: usize,
    h: usize,
    samples: Vec<Samples>,
}

const BAND: usize = 32;
const SHARED: usize = 8192;

#[inline]
fn set(row: &mut [Samples], line: usize, a: f64, b: f64) {
    let end = (row.len() * SIDE) as f64;
    let from = (a * SIDE as f64 - 0.5).ceil().clamp(0.0, end) as usize;
    let to = (b * SIDE as f64 - 0.5).ceil().clamp(0.0, end) as usize;
    let mut at = from;
    while at < to {
        let px = at / SIDE;
        let stop = to.min((px + 1) * SIDE);
        row[px][line] |= (((1u32 << (stop - at)) - 1) << (at % SIDE)) as u16;
        at = stop;
    }
}

#[inline]
fn lines(top: f64, bottom: f64, y0: usize, rows: usize, mut f: impl FnMut(usize, usize, f64)) {
    let end = (rows * SIDE) as f64;
    let from = ((top - y0 as f64) * SIDE as f64 - 0.5)
        .ceil()
        .clamp(0.0, end) as usize;
    let to = ((bottom - y0 as f64) * SIDE as f64 - 0.5)
        .ceil()
        .clamp(0.0, end) as usize;
    for i in from..to {
        f(
            i / SIDE,
            i % SIDE,
            y0 as f64 + (i as f64 + 0.5) / SIDE as f64,
        );
    }
}

struct Band<'a> {
    w: usize,
    y0: usize,
    samples: &'a mut [Samples],
}

impl Band<'_> {
    fn dot(&mut self, (x, y): Point, nib: &Nib) {
        let (w, rows) = (self.w, self.samples.len() / self.w);
        lines(
            y - nib.tall,
            y + nib.tall,
            self.y0,
            rows,
            |row, line, at| {
                let t = (at - y) / nib.tall;
                let half = nib.half * (1.0 - t * t).max(0.0).sqrt();
                let middle = x + nib.lean * (at - y);
                set(
                    &mut self.samples[row * w..][..w],
                    line,
                    middle - half,
                    middle + half,
                );
            },
        );
    }

    fn quad(&mut self, q: &[Point; 4]) {
        let (w, rows) = (self.w, self.samples.len() / self.w);
        let top = q.iter().fold(f64::INFINITY, |m, p| m.min(p.1));
        let bottom = q.iter().fold(f64::NEG_INFINITY, |m, p| m.max(p.1));
        lines(top, bottom, self.y0, rows, |row, line, y| {
            let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..4 {
                let (p, r) = (q[i], q[(i + 1) % 4]);
                if (p.1 <= y) != (r.1 <= y) {
                    let x = p.0 + (y - p.1) * (r.0 - p.0) / (r.1 - p.1);
                    (a, b) = (a.min(x), b.max(x));
                }
            }
            if a < b {
                set(&mut self.samples[row * w..][..w], line, a, b);
            }
        });
    }

    fn mark(&mut self, m: &Mark, nib: &Nib, ctm: &Matrix) {
        match *m {
            Mark::Dot(p) => self.dot(ctm.apply(p.0, p.1), nib),
            Mark::Quad(q) => self.quad(&q.map(|p| ctm.apply(p.0, p.1))),
            Mark::Dash(a, b) => {
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let (nx, ny) = (
                    -(b.1 - a.1) / len * nib.radius,
                    (b.0 - a.0) / len * nib.radius,
                );
                let (nx, ny) = nib.linear.apply(nx, ny);
                let (p, q) = (ctm.apply(a.0, a.1), ctm.apply(b.0, b.1));
                self.dot(p, nib);
                self.dot(q, nib);
                self.quad(&[
                    (p.0 + nx, p.1 + ny),
                    (p.0 - nx, p.1 - ny),
                    (q.0 - nx, q.1 - ny),
                    (q.0 + nx, q.1 + ny),
                ]);
            }
        }
    }
}

impl Cloud {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            samples: vec![[0; SIDE]; w * h],
        }
    }

    /// Adds marks drawn with one pen. All marks added until [`Cloud::take`] form one shape, so they must share an
    /// opaque colour in the Normal mode and the same clip.
    pub fn add(&mut self, marks: &[Mark], nib: &Nib, ctm: &Matrix) {
        let (w, h) = (self.w, self.h);
        if w == 0 || h == 0 {
            return;
        }
        if marks.len() < SHARED {
            let mut all = Band {
                w,
                y0: 0,
                samples: &mut self.samples,
            };
            marks.iter().for_each(|m| all.mark(m, nib, ctm));
            return;
        }
        let bands = h.div_ceil(BAND);
        let pieces = marks.len().div_ceil(SHARED);
        let sorted = par::map(pieces, |p| {
            let mut of: Vec<Vec<u32>> = vec![Vec::new(); bands];
            let from = p * SHARED;
            for (i, m) in marks[from..marks.len().min(from + SHARED)]
                .iter()
                .enumerate()
            {
                let y = |p: Point| p.0 * ctm.b + p.1 * ctm.d + ctm.f;
                let (top, bottom) = match *m {
                    Mark::Dot(p) => (y(p) - nib.tall, y(p) + nib.tall),
                    Mark::Dash(a, b) => (y(a).min(y(b)) - nib.tall, y(a).max(y(b)) + nib.tall),
                    Mark::Quad(q) => q.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |r, p| {
                        (r.0.min(y(*p)), r.1.max(y(*p)))
                    }),
                };
                if bottom > 0.0 && top < h as f64 {
                    let last = (bottom as usize / BAND).min(bands - 1);
                    for band in &mut of[top.max(0.0) as usize / BAND..=last] {
                        band.push((from + i) as u32);
                    }
                }
            }
            of
        });
        par::chunks_mut(
            &mut self.samples,
            w * BAND,
            || (),
            |(), b, samples| {
                let mut band = Band {
                    w,
                    y0: b * BAND,
                    samples,
                };
                for i in sorted.iter().flat_map(|of| &of[b]) {
                    band.mark(&marks[*i as usize], nib, ctm);
                }
            },
        );
    }

    /// The share of each pixel covered so far, and starts over.
    pub fn take(&mut self) -> Vec<f32> {
        let mut out = vec![0f32; self.samples.len()];
        let mut both: Vec<_> = out
            .chunks_mut(4096)
            .zip(self.samples.chunks_mut(4096))
            .collect();
        par::chunks_mut(
            &mut both,
            1,
            || (),
            |(), _, both| {
                let (out, samples) = &mut both[0];
                for (out, s) in out.iter_mut().zip(samples.iter_mut()) {
                    *out = std::mem::replace(s, [0; SIDE])
                        .iter()
                        .map(|l| l.count_ones())
                        .sum::<u32>() as f32
                        / (SIDE * SIDE) as f32;
                }
            },
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    #[test]
    fn clouds_match_a_point_by_point_union() {
        let mut rng = Rng::new(31);
        for round in 0..10 {
            let ctm = Matrix::new(
                rng.real(0.5, 2.0),
                rng.real(-1.0, 1.0),
                rng.real(-1.0, 1.0),
                rng.real(-2.0, -0.5),
                3.0,
                30.0,
            );
            let width = [0.3, 0.8, 4.0][round % 3];
            let nib = Nib::new(width, &ctm).unwrap();
            let (w, h) = (30, 26);
            let p = |rng: &mut Rng| (rng.real(-5.0, 30.0), rng.real(-5.0, 30.0));
            let marks: Vec<Mark> = (0..if round == 0 { 9000 } else { 60 })
                .map(|i| {
                    let a = p(&mut rng);
                    let near = (a.0 + rng.real(-1.0, 1.0), a.1 + rng.real(-1.0, 1.0));
                    match i % 3 {
                        0 => Mark::Dot(a),
                        1 => Mark::Dash(a, near),
                        _ => Mark::Quad([
                            a,
                            (a.0 + 0.7, a.1),
                            (a.0 + 0.7, a.1 + 0.4),
                            (a.0, a.1 + 0.4),
                        ]),
                    }
                })
                .collect();
            let mut cloud = Cloud::new(w, h);
            cloud.add(&marks, &nib, &ctm);
            let got = cloud.take();
            let back = ctm.invert().unwrap();
            let inside = |x: f64, y: f64| {
                let near = |a: Point, b: Point| {
                    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                    let l = dx * dx + dy * dy;
                    let t = if l > 0.0 {
                        (((x - a.0) * dx + (y - a.1) * dy) / l).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (x - a.0 - dx * t).hypot(y - a.1 - dy * t) < width / 2.0
                };
                marks.iter().any(|m| match *m {
                    Mark::Dot(a) => near(a, a),
                    Mark::Dash(a, b) => near(a, b),
                    Mark::Quad(q) => x >= q[0].0 && x < q[2].0 && y >= q[0].1 && y < q[2].1,
                })
            };
            for (i, got) in got.iter().enumerate() {
                let count = (0..256)
                    .filter(|s| {
                        let (x, y) = back.apply(
                            (i % w) as f64 + ((s % 16) as f64 + 0.5) / 16.0,
                            (i / w) as f64 + ((s / 16) as f64 + 0.5) / 16.0,
                        );
                        inside(x, y)
                    })
                    .count();
                assert_eq!(*got, count as f32 / 256.0, "round {round} pixel {i}");
            }
            assert!(cloud.take().iter().all(|v| *v == 0.0));
        }
    }

    #[test]
    fn only_round_caps_paint_a_point() {
        let p = (1.0, 2.0);
        assert!(matches!(
            Mark::of_segment(p, p, Cap::Round),
            Ok(Some(Mark::Dot(_)))
        ));
        assert!(matches!(Mark::of_segment(p, p, Cap::Butt), Ok(None)));
        assert!(matches!(Mark::of_segment(p, p, Cap::Square), Ok(None)));
        assert!(Mark::of_segment(p, (3.0, 2.0), Cap::Butt).is_err());
        assert!(Nib::new(0.0, &Matrix::IDENTITY).is_none());
        assert!(Nib::new(1.0, &Matrix::new(1.0, 1.0, 1.0, 1.0, 0.0, 0.0)).is_none());
    }
}
