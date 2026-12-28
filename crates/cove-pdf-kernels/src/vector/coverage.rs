//! Area coverage of filled polygons.
//!
//! A pixel row is cut into slabs at every vertex and crossing inside it. Within a slab the edges are straight and
//! ordered, so walking them once gives the painted intervals and each boundary adds its exact trapezoid: the
//! result is the true area of the painted region, also for shapes that overlap or cut themselves.
//!
//! When a row holds too many edges for that, it is integrated along evenly spaced lines instead, each measured
//! exactly, or to 1/1024 of a pixel when there are hundreds of thousands of hairlines. Columns are then measured
//! too, as a hairline almost parallel to the lines is hardly seen by them.
//!
//! What lies left of a row counts as being at its start; right of it, not at all. Two neighbours out of order at
//! either end of a slab cross inside it, so it is cut there and looked at again.
//!
//! An exact measure is taken as it is. Of two estimates, each pixel leans to the direction that varies less among
//! its neighbours, which is the one its hairlines cross: second differences along the sampling direction show its
//! noise and ignore smooth shading. The signed area from the graphics processor wraps at 2048 sheets, so near
//! that limit its samples are trusted.

mod rows;

use super::path::{Line, Rule};
use crate::par;
use rows::{Crowd, SORTED, binned_row, sorted_row};
use std::sync::atomic::{AtomicBool, Ordering};

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
}

/// One edge, `y0 < y1`, in pixels from the window's corner.
///
/// - `slope`: dx/dy
#[derive(Clone, Copy, Debug)]
pub(super) struct Edge {
    x0: f64,
    pub(super) y0: f64,
    pub(super) y1: f64,
    slope: f64,
    pub(super) dir: i32,
}

impl Edge {
    fn at(&self, y: f64) -> f64 {
        self.x0 + (y - self.y0) * self.slope
    }
}

#[derive(Clone, Copy)]
struct Limits {
    edges: usize,
    slabs: usize,
}

const EXACT: Limits = Limits {
    edges: 96,
    slabs: 512,
};

const LINES: usize = 16;

const BINS_LOG2: u32 = 10;

/// Edges of `lines` over the rows of `window`; everything to the left or right still counts for the winding. The
/// numbers stay exact to about 1e-16 of the coordinates, so beyond 2^40 pixels there is no answer (`None`).
pub(super) fn edges(lines: &[Line], window: Window, swap: bool) -> Option<Vec<Edge>> {
    let (ox, oy, h) = if swap {
        (window.y, window.x, window.w)
    } else {
        (window.x, window.y, window.h)
    };
    let limit = (1u64 << 40) as f64;
    let mut out = Vec::with_capacity(lines.iter().map(|l| l.points.len()).sum());
    for l in lines.iter().filter(|l| l.points.len() > 1) {
        let mut a = l.points[l.points.len() - 1];
        for &b in &l.points {
            let turn = |p: (f64, f64)| {
                if swap {
                    (p.1 - f64::from(ox), p.0 - f64::from(oy))
                } else {
                    (p.0 - f64::from(ox), p.1 - f64::from(oy))
                }
            };
            let (p, q) = (turn(a), turn(b));
            a = b;
            if !(p.0.abs().max(p.1.abs()).max(q.0.abs()).max(q.1.abs()) < limit) {
                return None;
            }
            let (top, bottom, dir) = if p.1 < q.1 { (p, q, 1) } else { (q, p, -1) };
            if top.1 == bottom.1 || bottom.1 <= 0.0 || top.1 >= h as f64 {
                continue;
            }
            out.push(Edge {
                x0: top.0,
                y0: top.1,
                y1: bottom.1,
                slope: (bottom.0 - top.0) / (bottom.1 - top.1),
                dir,
            });
        }
    }
    Some(out)
}

/// Adds the area between a boundary and the right end of the row, over a slab of height `h`, to a row of
/// differences: afterwards `sum(acc[..=x])` is the area inside pixel `x`.
pub(super) fn add_boundary(acc: &mut [f32], xa: f64, xb: f64, h: f64) {
    let w = (acc.len() - 2) as f64;
    let (mut x0, mut x1) = (xa.min(xb), xa.max(xb));
    let mut h = h;
    if x1 > w {
        if x0 >= w {
            return;
        }
        h *= (w - x0) / (x1 - x0);
        x1 = w;
    }
    if x0 < 0.0 {
        if x1 <= 0.0 {
            acc[0] += h as f32;
            return;
        }
        let part = h * -x0 / (x1 - x0);
        acc[0] += part as f32;
        h -= part;
        x0 = 0.0;
    }
    let (first, last) = (
        x0.floor() as usize,
        x1.ceil().max(x0.floor() + 1.0) as usize - 1,
    );
    if first == last {
        let mean = (x0 + x1) / 2.0 - first as f64;
        acc[first] += (h * (1.0 - mean)) as f32;
        acc[first + 1] += (h * mean) as f32;
        return;
    }
    let per = h / (x1 - x0);
    let area = |x: f64| {
        let t = (x - x0).clamp(0.0, x1 - x0);
        per * (t * t / 2.0 + (x - x0 - t).max(0.0) * (x1 - x0))
    };
    let mut before = area(first as f64);
    let mut previous = 0.0;
    for i in first..=last {
        let next = area((i + 1) as f64);
        let covered = next - before;
        acc[i] += (covered - previous) as f32;
        (before, previous) = (next, covered);
    }
    acc[last + 1] += (h - previous) as f32;
}

/// An edge in one slab: its position at the top and bottom, and its direction.
pub(super) type Span = (f64, f64, i32);

#[derive(Default)]
pub(super) struct Exact {
    cuts: Vec<f64>,
    spans: Vec<Span>,
    slabs: Vec<(f64, f64)>,
}

impl Exact {
    /// Hands over one row, slab by slab: the edges in it from left to right, and its height. `false` when it needs too
    /// many; what was handed over is then not all there is.
    pub(super) fn row(
        &mut self,
        y: usize,
        active: &[Edge],
        limit: usize,
        mut each: impl FnMut(&[Span], f64),
    ) -> bool {
        let (top, bottom) = (y as f64, (y + 1) as f64);
        self.cuts.clear();
        self.cuts.extend([top, bottom]);
        self.cuts.extend(
            active
                .iter()
                .flat_map(|e| [e.y0, e.y1])
                .filter(|v| *v > top && *v < bottom),
        );
        self.cuts.sort_unstable_by(f64::total_cmp);
        self.cuts.dedup();
        self.slabs.clear();
        self.slabs
            .extend(self.cuts.windows(2).rev().map(|w| (w[0], w[1])));
        let mut done = 0;
        while let Some((a, b)) = self.slabs.pop() {
            done += 1;
            if done > limit {
                return false;
            }
            self.spans.clear();
            self.spans.extend(
                active
                    .iter()
                    .filter(|e| e.y0 <= a && e.y1 >= b)
                    .map(|e| (e.at(a), e.at(b), e.dir)),
            );
            self.spans
                .sort_unstable_by(|p, q| (p.0 + p.1).total_cmp(&(q.0 + q.1)));
            let mut cut = f64::INFINITY;
            for w in self.spans.windows(2) {
                let (d0, d1) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                if (d0 < 0.0) != (d1 < 0.0) && d0.abs().min(d1.abs()) > 1e-9 {
                    cut = cut.min(a + (b - a) * d0 / (d0 - d1));
                }
            }
            if cut > a + 1e-12 && cut < b - 1e-12 {
                self.slabs.extend([(cut, b), (a, cut)]);
                continue;
            }
            each(&self.spans, b - a);
        }
        true
    }
}

fn walk(spans: &[Span], rule: Rule, mut f: impl FnMut(&Span, f64)) {
    let mut winding = 0;
    for s in spans {
        let was = rule.holds(winding);
        winding += s.2;
        match (was, rule.holds(winding)) {
            (false, true) => f(s, 1.0),
            (true, false) => f(s, -1.0),
            _ => {}
        }
    }
}

const BAND: usize = 8;

const SMALL: usize = 1 << 14;

fn rows(
    edges: &[Edge],
    w: usize,
    h: usize,
    rule: Rule,
    exact: Limits,
) -> (Vec<f32>, Vec<AtomicBool>) {
    let band_rows = if w * h > SMALL { BAND } else { h.max(1) };
    let bands = h.div_ceil(band_rows);
    let mut of: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (i, e) in edges.iter().enumerate() {
        let from = e.y0.max(0.0) as usize / band_rows;
        let to = (e.y1.min(h as f64).ceil() as usize)
            .div_ceil(band_rows)
            .min(bands);
        for band in &mut of[from.min(to)..to] {
            band.push(i as u32);
        }
    }
    let crowded: Vec<AtomicBool> = (0..h).map(|_| AtomicBool::new(false)).collect();
    let mut out = vec![0f32; w * h];
    let state = || {
        (
            Vec::new(),
            Exact::default(),
            vec![0f32; w + 2],
            Crowd::default(),
        )
    };
    par::chunks_mut(
        &mut out,
        w * band_rows,
        state,
        |(active, measure, acc, crowd), band, out| {
            for (r, row) in out.chunks_mut(w).enumerate() {
                let y = band * band_rows + r;
                active.clear();
                active.extend(
                    of[band]
                        .iter()
                        .map(|&i| edges[i as usize])
                        .filter(|e| e.y0 < (y + 1) as f64 && e.y1 > y as f64),
                );
                if active.is_empty() {
                    continue;
                }
                if active.len() <= exact.edges {
                    acc.fill(0.0);
                    let add = |spans: &[Span], h: f64| {
                        walk(spans, rule, |s, sign| add_boundary(acc, s.0, s.1, h * sign))
                    };
                    if measure.row(y, active, exact.slabs, add) {
                        let mut sum = 0.0;
                        for (px, d) in row.iter_mut().zip(acc.iter()) {
                            sum += d;
                            *px = sum.clamp(0.0, 1.0);
                        }
                        continue;
                    }
                }
                crowded[y].store(true, Ordering::Relaxed);
                if active.len() <= SORTED * w {
                    sorted_row(y, active, rule, &mut crowd.crossings, row);
                } else {
                    binned_row(y, active, rule, crowd, row);
                }
            }
        },
    );
    (out, crowded)
}

/// The part of `window` that `lines` can touch, so that small shapes cost little.
pub fn bounds(lines: &[Line], window: Window) -> Window {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in lines.iter().flat_map(|l| &l.points) {
        b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
    }
    let cut = |from: i32, size: usize, a: f64, b: f64| {
        let (lo, hi) = (f64::from(from), f64::from(from) + size as f64);
        let (a, b) = (a.floor().clamp(lo, hi), b.ceil().clamp(lo, hi));
        (a as i32, (b - a).max(0.0) as usize)
    };
    let ((x, w), (y, h)) = (
        cut(window.x, window.w, b[0], b[2]),
        cut(window.y, window.h, b[1], b[3]),
    );
    Window { x, y, w, h }
}

/// The share of each pixel of `window` that `lines` (closed, in device pixels) covers under `rule`, row by row.
/// `None` for coordinates too large for double precision to place.
pub fn fill(lines: &[Line], rule: Rule, window: Window) -> Option<Vec<f32>> {
    let (w, h) = (window.w, window.h);
    if w == 0 || h == 0 {
        return Some(Vec::new());
    }
    let own = edges(lines, window, false)?;
    let across = rows(&own, w, h, rule, EXACT);
    if !across
        .1
        .iter()
        .any(|crowded| crowded.load(Ordering::Relaxed))
    {
        return Some(across.0);
    }
    let down = rows(&edges(lines, window, true)?, h, w, rule, EXACT);
    Some(join(&across, &down, w, h))
}

fn join(
    across: &(Vec<f32>, Vec<AtomicBool>),
    down: &(Vec<f32>, Vec<AtomicBool>),
    w: usize,
    h: usize,
) -> Vec<f32> {
    let noise = |get: &dyn Fn(usize, usize) -> f32, x: usize, y: usize, step: (usize, usize)| {
        let mut sum = 1e-6;
        for i in y.saturating_sub(2)..(y + 3).min(h) {
            for j in x.saturating_sub(2)..(x + 3).min(w) {
                let (a, b) = (
                    get(j.saturating_sub(step.0), i.saturating_sub(step.1)),
                    get((j + step.0).min(w - 1), (i + step.1).min(h - 1)),
                );
                sum += (a + b - 2.0 * get(j, i)).powi(2);
            }
        }
        sum
    };
    let mut out = vec![0f32; w * h];
    par::chunks_mut(
        &mut out,
        w,
        || (),
        |(), y, row| {
            let a = |x: usize, y: usize| across.0[y * w + x];
            let d = |x: usize, y: usize| down.0[x * h + y];
            let exact_row = !across.1[y].load(Ordering::Relaxed);
            for (x, px) in row.iter_mut().enumerate() {
                let (p, q) = (a(x, y), d(x, y));
                *px = if exact_row || p == q {
                    p
                } else if !down.1[x].load(Ordering::Relaxed) {
                    q
                } else {
                    let (np, nq) = (noise(&a, x, y, (0, 1)), noise(&d, x, y, (1, 0)));
                    (p * nq + q * np) / (np + nq)
                };
            }
        },
    );
    out
}

/// What some points show of a pixel, and how thick the sheets on it are: the mean of the winding, without its sign.
///
/// - `share`: Of the points, how many are inside.
/// - `bare`: How many lie under a single sheet. By the even-odd rule every sheet counts, and those that take away count less than 0.
/// - `sheets`: How thick they are at the points,
/// - `area`: and all over the pixel.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Seen {
    pub share: f32,
    pub bare: f32,
    pub sheets: f32,
    pub area: f32,
}

/// The share of each pixel that a crowd of hairlines covers, told from some points.
///
/// The hairlines are thinner than the points are apart, so they are met too often or too rarely, and the sheets are to
/// be thicker by what is missing. That is seen where one lies alone; those on top of each other are likely to be missed
/// together. How many do is told from the pixels around.
pub fn settle(seen: &[Seen], rule: Rule, w: usize, h: usize) -> Vec<f32> {
    const NEAR: usize = 2;
    let mut out = vec![0.0; w * h];
    par::chunks_mut(
        &mut out,
        w * BAND,
        || (),
        |(), band, out| {
            for (i, px) in out.iter_mut().enumerate() {
                let (x, y) = (i % w, band * BAND + i / w);
                let own = seen[y * w + x];
                if own.sheets > 2000.0 {
                    *px = own.share;
                    continue;
                }
                let (mut shown, mut sheets) = (0.0, 0.0);
                for row in y.saturating_sub(NEAR)..(y + NEAR + 1).min(h) {
                    for s in
                        &seen[row * w + x.saturating_sub(NEAR)..row * w + (x + NEAR + 1).min(w)]
                    {
                        shown += if rule == Rule::EvenOdd {
                            s.bare
                        } else {
                            (s.bare + s.share) / 2.0
                        };
                        sheets += s.sheets;
                    }
                }
                let shown = if sheets > 0.0 {
                    (shown / sheets).clamp(-1.0, 1.0)
                } else {
                    1.0
                };
                *px = (own.share + (own.area - own.sheets) * shown).clamp(0.0, 1.0);
            }
        },
    );
    out
}

#[cfg(test)]
mod tests;
