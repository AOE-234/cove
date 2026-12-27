//! Area coverage of filled polygons.
//!
//! A pixel row is cut into slabs at every vertex and crossing inside it. Within a slab the edges are straight and
//! ordered, so walking them once gives the painted intervals and each boundary adds its exact trapezoid: the
//! result is the true area of the painted region, also for shapes that overlap or cut themselves.
//!
//! When a row holds too many edges for that, it is integrated along evenly spaced lines instead, each measured
//! exactly, or to 1/1024 of a pixel when there are hundreds of thousands of hairlines. Columns are then measured
//! too, as a hairline almost parallel to the lines is hardly seen by them.

use super::path::{Line, Rule};
use crate::par;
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
#[derive(Clone, Copy, Debug)]
pub(super) struct Edge {
    x0: f64,
    pub(super) y0: f64,
    pub(super) y1: f64,
    /// dx/dy
    slope: f64,
    pub(super) dir: i32,
}

impl Edge {
    fn at(&self, y: f64) -> f64 {
        self.x0 + (y - self.y0) * self.slope
    }
}

/// A row is measured exactly up to this many edges and slabs (vertices and crossings included).
#[derive(Clone, Copy)]
struct Limits {
    edges: usize,
    slabs: usize,
}

const EXACT: Limits = Limits { edges: 96, slabs: 512 };
/// Sample lines per pixel row otherwise, and positions per pixel along each.
const LINES: usize = 16;
const BINS_LOG2: u32 = 10;

/// Edges of `lines` over the rows of `window`; everything to the left or right still counts for the winding. The
/// numbers stay exact to about 1e-16 of the coordinates, so beyond 2^40 pixels there is no answer (`None`).
pub(super) fn edges(lines: &[Line], window: Window, swap: bool) -> Option<Vec<Edge>> {
    let (ox, oy, h) = if swap { (window.y, window.x, window.w) } else { (window.x, window.y, window.h) };
    let limit = (1u64 << 40) as f64;
    let mut out = Vec::with_capacity(lines.iter().map(|l| l.points.len()).sum());
    for l in lines.iter().filter(|l| l.points.len() > 1) {
        let mut a = l.points[l.points.len() - 1];
        for &b in &l.points {
            let turn = |p: (f64, f64)| if swap { (p.1 - f64::from(ox), p.0 - f64::from(oy)) } else { (p.0 - f64::from(ox), p.1 - f64::from(oy)) };
            let (p, q) = (turn(a), turn(b));
            a = b;
            if !(p.0.abs().max(p.1.abs()).max(q.0.abs()).max(q.1.abs()) < limit) {
                return None;
            }
            let (top, bottom, dir) = if p.1 < q.1 { (p, q, 1) } else { (q, p, -1) };
            if top.1 == bottom.1 || bottom.1 <= 0.0 || top.1 >= h as f64 {
                continue;
            }
            out.push(Edge { x0: top.0, y0: top.1, y1: bottom.1, slope: (bottom.0 - top.0) / (bottom.1 - top.1), dir });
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
    // What lies left of the row counts as being at its start; right of it, not at all.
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
    let (first, last) = (x0.floor() as usize, x1.ceil().max(x0.floor() + 1.0) as usize - 1);
    if first == last {
        let mean = (x0 + x1) / 2.0 - first as f64;
        acc[first] += (h * (1.0 - mean)) as f32;
        acc[first + 1] += (h * mean) as f32;
        return;
    }
    // The covered area of pixel i is the integral of the clamped distance; its differences go to the row.
    let per = h / (x1 - x0);
    let area = |x: f64| {
        // Integral over the slab of the length covered left of x.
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
    pub(super) fn row(&mut self, y: usize, active: &[Edge], limit: usize, mut each: impl FnMut(&[Span], f64)) -> bool {
        let (top, bottom) = (y as f64, (y + 1) as f64);
        self.cuts.clear();
        self.cuts.extend([top, bottom]);
        self.cuts.extend(active.iter().flat_map(|e| [e.y0, e.y1]).filter(|v| *v > top && *v < bottom));
        self.cuts.sort_unstable_by(f64::total_cmp);
        self.cuts.dedup();
        self.slabs.clear();
        self.slabs.extend(self.cuts.windows(2).rev().map(|w| (w[0], w[1])));
        let mut done = 0;
        while let Some((a, b)) = self.slabs.pop() {
            done += 1;
            if done > limit {
                return false;
            }
            self.spans.clear();
            self.spans.extend(active.iter().filter(|e| e.y0 <= a && e.y1 >= b).map(|e| (e.at(a), e.at(b), e.dir)));
            self.spans.sort_unstable_by(|p, q| (p.0 + p.1).total_cmp(&(q.0 + q.1)));
            // Two neighbours out of order at either end cross inside the slab: cut it there and look again.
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

/// Calls `f` for the edges where the painted region begins (`1.0`) or ends (`-1.0`).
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

/// Working space for crowded rows.
#[derive(Default)]
struct Crowd {
    crossings: Vec<(f64, i32)>,
    strips: Vec<Strip>,
    bins: Vec<i16>,
}

/// The part of a row a few pixels wide whose bins, for all lines, stay in the nearest caches.
#[derive(Default)]
struct Strip {
    steep: Vec<Crossing>,
    /// Single crossings of flat edges: line, bin, direction.
    single: Vec<(u8, u16, i16)>,
}

/// An edge that crosses lines `first..last` of a row: where it would meet the first line of all, from the left of its
/// strip, and how far it moves with each, in 1/256 of a bin.
#[derive(Clone, Copy)]
struct Crossing {
    x: i32,
    step: i32,
    first: u8,
    last: u8,
    dir: i16,
}

const STRIP: usize = 16;
const STRIP_BINS: usize = STRIP << BINS_LOG2;
const FRACTION: u32 = 8;
/// Up to this many edges per pixel, sorting their crossings beats going through all bins.
const SORTED: usize = 6;

/// The lines of row `y` that an edge crosses: `y0 <= line < y1`.
fn crossed(e: &Edge, y: usize) -> std::ops::Range<usize> {
    let line = |v: f64| ((v - y as f64) * LINES as f64 - 0.5).ceil().clamp(0.0, LINES as f64) as usize;
    line(e.y0)..line(e.y1)
}

fn line_at(y: usize, k: usize) -> f64 {
    y as f64 + (k as f64 + 0.5) / LINES as f64
}

/// A row along `LINES` lines, exact along each.
fn sorted_row(y: usize, active: &[Edge], rule: Rule, crossings: &mut Vec<(f64, i32)>, out: &mut [f32]) {
    let w = out.len() as f64;
    out.fill(0.0);
    for k in 0..LINES {
        crossings.clear();
        crossings.extend(active.iter().filter(|e| crossed(e, y).contains(&k)).map(|e| (e.at(line_at(y, k)).clamp(0.0, w), e.dir)));
        crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let (mut winding, mut from) = (0, 0.0);
        for &(x, dir) in crossings.iter() {
            let was = rule.holds(winding);
            winding += dir;
            match (was, rule.holds(winding)) {
                (false, true) => from = x,
                (true, false) if x > from => {
                    let last = (x.ceil() as usize).min(out.len()) - 1;
                    for (i, px) in out.iter_mut().enumerate().take(last + 1).skip(from as usize) {
                        *px += ((x.min((i + 1) as f64) - from.max(i as f64)) / LINES as f64) as f32;
                    }
                }
                _ => {}
            }
        }
    }
}

/// The same for any number of edges: each crossing changes the winding of one bin, and one pass over the bins measures
/// every pixel.
fn binned_row(y: usize, active: &[Edge], rule: Rule, crowd: &mut Crowd, out: &mut [f32]) {
    let count = out.len().div_ceil(STRIP);
    crowd.strips.resize_with(count, Strip::default);
    crowd.bins.resize(LINES * STRIP_BINS, 0);
    let unit = f64::from(1u32 << (BINS_LOG2 + FRACTION));
    let wide = (STRIP_BINS as i64) << FRACTION;
    let end = count as i64 * wide;
    let round = 1i64 << (FRACTION - 1);
    // The winding at the left end of each line.
    let mut winding = [0i32; LINES];
    for e in active {
        let lines = crossed(e, y);
        if lines.is_empty() {
            continue;
        }
        if e.slope.abs() < 512.0 {
            let far = (1i64 << 40) as f64;
            let (x, step) = ((e.at(line_at(y, 0)) * unit).clamp(-far, far) as i64, (e.slope * unit / LINES as f64) as i64);
            let (a, b) = (x + step * lines.start as i64 + round, x + step * (lines.end - 1) as i64 + round);
            let (a, b) = (a.min(b).div_euclid(wide), a.max(b).div_euclid(wide));
            if b < 0 {
                lines.for_each(|k| winding[k] += e.dir);
                continue;
            }
            if a >= 0 && b - a < 3 {
                for s in a..=b.min(count as i64 - 1) {
                    crowd.strips[s as usize].steep.push(Crossing { x: (x - s * wide) as i32, step: step as i32, first: lines.start as u8, last: lines.end as u8, dir: e.dir as i16 });
                }
                continue;
            }
        }
        for k in lines {
            let x = (e.at(line_at(y, k)) * unit).clamp(-1.0 - unit, end as f64) as i64 + round;
            if x < 0 {
                winding[k] += e.dir;
            } else if x < end {
                crowd.strips[(x / wide) as usize].single.push((k as u8, ((x % wide) >> FRACTION) as u16, e.dir as i16));
            }
        }
    }
    let scale = 1.0 / ((LINES << BINS_LOG2) as f32);
    for (strip, out) in crowd.strips.iter_mut().zip(out.chunks_mut(STRIP)) {
        let edges = strip.steep.len() + strip.single.len();
        if edges == 0 {
            let share = winding.iter().filter(|w| rule.holds(**w)).count() as f32 / LINES as f32;
            out.fill(share);
            continue;
        }
        let bins = &mut crowd.bins[..];
        // More edges than an `i16` can count could overflow a bin; there the winding is kept apart.
        let small = edges + winding.iter().map(|w| w.unsigned_abs() as usize).max().unwrap_or(0) < 1 << 15;
        let mut large = if small { Vec::new() } else { vec![0i32; bins.len()] };
        let mut add = |line: usize, bin: usize, dir: i16| {
            if small { bins[line * STRIP_BINS + bin] += dir } else { large[line * STRIP_BINS + bin] += i32::from(dir) }
        };
        for c in strip.steep.drain(..) {
            let mut x = c.x + c.step * i32::from(c.first) + round as i32;
            for line in usize::from(c.first)..usize::from(c.last) {
                let bin = (x >> FRACTION) as usize;
                if bin < STRIP_BINS {
                    add(line, bin, c.dir);
                }
                x += c.step;
            }
        }
        for (line, bin, dir) in strip.single.drain(..) {
            add(usize::from(line), usize::from(bin), dir);
        }
        out.fill(0.0);
        for (line, winding) in winding.iter_mut().enumerate() {
            let line = line * STRIP_BINS..(line + 1) * STRIP_BINS;
            // The last strip may reach past the row: what is there is still needed to empty the bins.
            for (px, at) in line.step_by(1 << BINS_LOG2).enumerate() {
                let inside = if small {
                    let mut narrow = *winding as i16;
                    let inside = count_inside(&mut bins[at..at + (1 << BINS_LOG2)], &mut narrow, rule);
                    *winding = i32::from(narrow);
                    inside
                } else {
                    large[at..at + (1 << BINS_LOG2)].iter().map(|b| {
                        *winding += b;
                        u32::from(rule.holds(*winding))
                    }).sum()
                };
                if let Some(px) = out.get_mut(px) {
                    *px += inside as f32 * scale;
                }
            }
        }
    }
}

/// How many bins lie inside, and leaves them empty. The caller makes sure that no winding exceeds an `i16`.
fn count_inside(bins: &mut [i16], winding: &mut i16, rule: Rule) -> u32 {
    let mut count = 0u32;
    let care: i16 = if rule == Rule::EvenOdd { 1 } else { -1 };
    let (eights, _) = bins.as_chunks_mut::<8>();
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        // SAFETY: Arm SIMD is always present on aarch64; loads and stores stay within one array of eight.
        unsafe {
            let (zero, care) = (vdupq_n_s16(0), vdupq_n_s16(care));
            let mut last = vdupq_n_s16(*winding);
            for run in eights.chunks_mut(1 << 12) {
                let mut outside = vdupq_n_u16(0);
                for eight in run {
                    let v = vld1q_s16(eight.as_ptr());
                    vst1q_s16(eight.as_mut_ptr(), zero);
                    let v = vaddq_s16(v, vextq_s16::<7>(zero, v));
                    let v = vaddq_s16(v, vextq_s16::<6>(zero, v));
                    let v = vaddq_s16(vaddq_s16(v, vextq_s16::<4>(zero, v)), last);
                    last = vdupq_laneq_s16::<7>(v);
                    // All ones, minus one, where a bin is inside.
                    outside = vsubq_u16(outside, vtstq_s16(v, care));
                }
                count += vaddlvq_u16(outside);
            }
            *winding = vgetq_lane_s16::<0>(last);
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    for bin in eights.as_flattened_mut() {
        *winding = winding.wrapping_add(std::mem::take(bin));
        count += u32::from(*winding & care != 0);
    }
    count
}

/// Rows handed to a thread at once.
const BAND: usize = 8;
/// Pixels that are not worth more than one thread.
const SMALL: usize = 1 << 14;

/// Measures every row, and tells which ones were too crowded for the exact way.
fn rows(edges: &[Edge], w: usize, h: usize, rule: Rule, exact: Limits) -> (Vec<f32>, Vec<AtomicBool>) {
    // A letter is done before another thread has started.
    let band_rows = if w * h > SMALL { BAND } else { h.max(1) };
    let bands = h.div_ceil(band_rows);
    let mut of: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (i, e) in edges.iter().enumerate() {
        let from = e.y0.max(0.0) as usize / band_rows;
        let to = (e.y1.min(h as f64).ceil() as usize).div_ceil(band_rows).min(bands);
        for band in &mut of[from.min(to)..to] {
            band.push(i as u32);
        }
    }
    let crowded: Vec<AtomicBool> = (0..h).map(|_| AtomicBool::new(false)).collect();
    let mut out = vec![0f32; w * h];
    let state = || (Vec::new(), Exact::default(), vec![0f32; w + 2], Crowd::default());
    par::chunks_mut(&mut out, w * band_rows, state, |(active, measure, acc, crowd), band, out| {
        for (r, row) in out.chunks_mut(w).enumerate() {
            let y = band * band_rows + r;
            active.clear();
            active.extend(of[band].iter().map(|&i| edges[i as usize]).filter(|e| e.y0 < (y + 1) as f64 && e.y1 > y as f64));
            if active.is_empty() {
                continue;
            }
            if active.len() <= exact.edges {
                acc.fill(0.0);
                let add = |spans: &[Span], h: f64| walk(spans, rule, |s, sign| add_boundary(acc, s.0, s.1, h * sign));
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
    });
    (out, crowded)
}

/// The part of `window` that `lines` can touch, so that small shapes cost little.
pub fn bounds(lines: &[Line], window: Window) -> Window {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in lines.iter().flat_map(|l| &l.points) {
        b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
    }
    let cut = |from: i32, size: usize, a: f64, b: f64| {
        let (lo, hi) = (f64::from(from), f64::from(from) + size as f64);
        let (a, b) = (a.floor().clamp(lo, hi), b.ceil().clamp(lo, hi));
        (a as i32, (b - a).max(0.0) as usize)
    };
    let ((x, w), (y, h)) = (cut(window.x, window.w, b[0], b[2]), cut(window.y, window.h, b[1], b[3]));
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
    if !across.1.iter().any(|crowded| crowded.load(Ordering::Relaxed)) {
        return Some(across.0);
    }
    let down = rows(&edges(lines, window, true)?, h, w, rule, EXACT);
    Some(join(&across, &down, w, h))
}

/// Joins the measures by rows and by columns. An exact one is taken as it is; of two estimates, each pixel leans to
/// the direction that varies less among neighbours, which is the one its hairlines cross.
fn join(across: &(Vec<f32>, Vec<AtomicBool>), down: &(Vec<f32>, Vec<AtomicBool>), w: usize, h: usize) -> Vec<f32> {
    // Second differences along the sampling direction show the noise of a direction and ignore smooth shading.
    let noise = |get: &dyn Fn(usize, usize) -> f32, x: usize, y: usize, step: (usize, usize)| {
        let mut sum = 1e-6;
        for i in y.saturating_sub(2)..(y + 3).min(h) {
            for j in x.saturating_sub(2)..(x + 3).min(w) {
                let (a, b) = (get(j.saturating_sub(step.0), i.saturating_sub(step.1)), get((j + step.0).min(w - 1), (i + step.1).min(h - 1)));
                sum += (a + b - 2.0 * get(j, i)).powi(2);
            }
        }
        sum
    };
    let mut out = vec![0f32; w * h];
    par::chunks_mut(&mut out, w, || (), |(), y, row| {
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
    });
    out
}

/// What some points show of a pixel, and how thick the sheets on it are: the mean of the winding, without its sign.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Seen {
    /// Of the points, how many are inside.
    pub share: f32,
    /// How many lie under a single sheet. By the even-odd rule every sheet counts, and those that take away count less
    /// than 0.
    pub bare: f32,
    /// How thick they are at the points,
    pub sheets: f32,
    /// and all over the pixel.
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
    par::chunks_mut(&mut out, w * BAND, || (), |(), band, out| {
        for (i, px) in out.iter_mut().enumerate() {
            let (x, y) = (i % w, band * BAND + i / w);
            let own = seen[y * w + x];
            // The signed GPU area wraps at 2048 sheets. Trust the samples near that limit.
            if own.sheets > 2000.0 {
                *px = own.share;
                continue;
            }
            let (mut shown, mut sheets) = (0.0, 0.0);
            for row in y.saturating_sub(NEAR)..(y + NEAR + 1).min(h) {
                for s in &seen[row * w + x.saturating_sub(NEAR)..row * w + (x + NEAR + 1).min(w)] {
                    shown += if rule == Rule::EvenOdd { s.bare } else { (s.bare + s.share) / 2.0 };
                    sheets += s.sheets;
                }
            }
            let shown = if sheets > 0.0 { (shown / sheets).clamp(-1.0, 1.0) } else { 1.0 };
            *px = (own.share + (own.area - own.sheets) * shown).clamp(0.0, 1.0);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    #[test]
    fn wrapped_area_does_not_thin_dense_ink() {
        let ink = Seen { share: 1.0, bare: 0.0, sheets: 10_000.0, area: 1808.0 };
        assert_eq!(settle(&[ink], Rule::NonZero, 1, 1), [1.0]);
    }

    const W: Window = Window { x: -3, y: 2, w: 40, h: 32 };

    /// Plain supersampling with the winding rule, `n x n` points a pixel.
    fn brute(lines: &[Line], rule: Rule, w: Window, n: usize) -> Vec<f32> {
        let mut out = vec![0f32; w.w * w.h];
        for i in 0..w.h * n {
            let y = f64::from(w.y) + (i as f64 + 0.5) / n as f64;
            let mut cross: Vec<(f64, i32)> = Vec::new();
            for l in lines {
                for (a, b) in l.points.iter().zip(l.points.iter().cycle().skip(1)) {
                    if (a.1 <= y) != (b.1 <= y) {
                        cross.push((a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1), if a.1 <= y { 1 } else { -1 }));
                    }
                }
            }
            for j in 0..w.w * n {
                let x = f64::from(w.x) + (j as f64 + 0.5) / n as f64;
                let winding = cross.iter().filter(|c| c.0 <= x).map(|c| c.1).sum();
                out[i / n * w.w + j / n] += f32::from(rule.holds(winding)) / (n * n) as f32;
            }
        }
        out
    }

    fn worst(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    fn polygon(rng: &mut Rng, n: usize, reach: f64) -> Line {
        Line { points: (0..n).map(|_| (rng.real(-reach, 40.0 + reach), rng.real(-reach, 36.0 + reach))).collect(), closed: true }
    }

    #[test]
    fn random_polygons_have_their_exact_area() {
        let mut rng = Rng::new(42);
        for round in 0..60 {
            let lines: Vec<Line> = (0..1 + rng.below(6)).map(|_| { let n = 3 + rng.below(9); polygon(&mut rng, n, 12.0) }).collect();
            for rule in [Rule::NonZero, Rule::EvenOdd] {
                let got = fill(&lines, rule, W).unwrap();
                let error = worst(&got, &brute(&lines, rule, W, 64));
                assert!(error < 0.02, "round {round} {rule:?}: {error}");
            }
        }
    }

    #[test]
    fn whole_and_half_pixels_are_exact() {
        let r = |x0: f64, y0: f64, x1: f64, y1: f64| Line { points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)], closed: true };
        let w = Window { x: 0, y: 0, w: 4, h: 2 };
        // The same box twice, and two that touch: a union, not a sum.
        let got = fill(&[r(0.5, 0.0, 2.0, 1.0), r(0.5, 0.0, 2.0, 1.0), r(2.0, 0.0, 3.25, 1.5)], Rule::NonZero, w).unwrap();
        assert_eq!(got, [0.5, 1.0, 1.0, 0.25, 0.0, 0.0, 0.5, 0.125]);
        assert_eq!(fill(&[r(-9.0, -9.0, 1e9, 99.0)], Rule::NonZero, w).unwrap(), [1.0; 8]);
        assert!(fill(&[r(0.0, 0.0, 1e20, 1.0)], Rule::NonZero, w).is_none());
    }

    /// Bins that count beyond 16 bits: forty thousand times the same square, and as many the other way round.
    #[test]
    fn deep_windings_do_not_overflow() {
        let w = Window { x: 0, y: 0, w: 20, h: 2 };
        let square = |x: f64, side: f64| Line { points: vec![(x, 0.0), (x + side, 0.0), (x + side, 2.0), (x, 2.0)], closed: true };
        let mut lines = vec![square(2.0, 3.0); 40_000];
        assert_eq!(fill(&lines, Rule::NonZero, w).unwrap()[..6], [0.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
        lines.extend(vec![Line { points: vec![(3.0, 2.0), (18.0, 2.0), (18.0, 0.0), (3.0, 0.0)], closed: true }; 40_000]);
        let got = fill(&lines, Rule::NonZero, w).unwrap();
        assert_eq!(got[..20], std::array::from_fn::<f32, 20, _>(|x| f32::from(x == 2 || (5..18).contains(&x))));
    }

    /// Enough hairlines for the line integrals, against the exact measure of the same shape.
    #[test]
    fn crowded_rows_agree_with_the_exact_measure() {
        let mut rng = Rng::new(8);
        let w = Window { x: 0, y: 0, w: 24, h: 10 };
        let mut lines = Vec::new();
        for _ in 0..1400 {
            // Every direction, across the window or partly.
            let (a, b) = ((rng.real(-20.0, 44.0), rng.real(-27.0, 37.0)), (rng.real(-20.0, 44.0), rng.real(-27.0, 37.0)));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let k = 0.004 / dx.hypot(dy);
            lines.push(Line { points: vec![(a.0 - dy * k, a.1 + dx * k), b, (a.0 + dy * k, a.1 - dx * k)], closed: true });
        }
        // The two ways agree on every row, to the width of a bin for each interval.
        for rule in [Rule::NonZero, Rule::EvenOdd] {
            let own = edges(&lines, w, false).unwrap();
            let (mut a, mut b, mut crowd) = (vec![0f32; w.w], vec![0f32; w.w], Crowd::default());
            for y in 0..w.h {
                sorted_row(y, &own, rule, &mut crowd.crossings, &mut a);
                binned_row(y, &own, rule, &mut crowd, &mut b);
                assert!(worst(&a, &b) < 0.02, "row {y}: {}", worst(&a, &b));
            }
        }
        let got = fill(&lines, Rule::NonZero, w).unwrap();
        let everything = Limits { edges: usize::MAX, slabs: usize::MAX };
        let want = rows(&edges(&lines, w, false).unwrap(), w.w, w.h, Rule::NonZero, everything).0;
        let mean = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).sum::<f32>() / got.len() as f32;
        assert!(mean < 0.003 && worst(&got, &want) < 0.03, "mean error {mean}, worst {}", worst(&got, &want));
    }
}
