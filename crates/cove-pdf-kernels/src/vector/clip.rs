//! Long chains of clips (`W n`, again and again, with no `q`/`Q`) between fills that cover all that is left.
//!
//! The clip only ever shrinks, so one shape is enough: the open runs of samples of every sample line, cut in place.
//! And an opaque fill over the whole clip leaves a single colour in it, so nothing is painted until a sample leaves
//! the clip, once in its life. The work is what the clips' edges touch, whatever their number and size.

use super::coverage::Window;
use super::path::{Line, Rule};
use crate::par;

pub enum Step {
    /// Intersects the clip with a path.
    Clip(Shape),
    /// Fills everything the clip leaves. Only for an opaque colour in the Normal mode, without a soft mask, over an
    /// area that contains the clip: see [`covers`].
    Paint([f32; 3]),
}

/// Sample lines per pixel row, done together, and samples per pixel along each.
const LINES: usize = 8;
/// Pixel rows a thread takes at once.
const BAND: usize = 16;
/// Edges held back until there is enough work for all threads.
const ENOUGH: usize = 1 << 21;

/// Whether the closed convex quadrilateral `quad` contains `window`, so that filling it paints the whole clip.
pub fn covers(quad: &[(f64, f64); 4], window: Window) -> bool {
    let (x0, y0) = (f64::from(window.x), f64::from(window.y));
    let corners = [(x0, y0), (x0 + window.w as f64, y0), (x0, y0 + window.h as f64), (x0 + window.w as f64, y0 + window.h as f64)];
    let side = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let all = |sign: f64| (0..4).all(|i| corners.iter().all(|&p| side(quad[i], quad[(i + 1) % 4], p) * sign >= 0.0));
    let area = side(quad[0], quad[1], quad[2]) + side(quad[0], quad[2], quad[3]);
    area != 0.0 && all(area.signum())
}

/// One value for each sample line of a row.
type Lanes = [i32; LINES];

/// Behind every sample.
const FAR: i32 = i32::MAX >> 1;
/// A run without samples, which stays one whatever is cut from it.
const NONE: (i32, i32) = (FAR, 0);

/// The part of an edge in one band, from top to bottom.
#[derive(Clone, Copy)]
struct Edge {
    x: f32,
    top: f32,
    bottom: f32,
    slope: f32,
    down: bool,
}

/// A path to clip with, sorted by bands.
pub struct Shape {
    rule: Rule,
    /// Where the edges of each band end.
    ends: Vec<u32>,
    edges: Vec<Edge>,
}

impl Shape {
    /// For a page of `h` rows.
    pub fn new(lines: &[Line], rule: Rule, h: usize) -> Self {
        let mut ends = vec![0u32; h.div_ceil(BAND)];
        let sides = || {
            lines.iter().flat_map(|l| l.points.iter().zip(l.points.iter().cycle().skip(1))).filter_map(|(a, b)| {
                let down = a.1 < b.1;
                let (p, q) = if down { (a, b) } else { (b, a) };
                let edge = Edge { x: p.0 as f32, top: p.1 as f32, bottom: q.1 as f32, slope: ((q.0 - p.0) / (q.1 - p.1)) as f32, down };
                (edge.top < edge.bottom && edge.bottom > 0.0 && edge.top < h as f32).then(|| {
                    let (first, last) = (edge.top.max(0.0) as usize / BAND, (edge.bottom.ceil() as usize).min(h) - 1);
                    (edge, first..last / BAND + 1)
                })
            })
        };
        sides().for_each(|(_, bands)| ends[bands].iter_mut().for_each(|n| *n += 1));
        let mut sum = 0;
        for n in &mut ends {
            (sum, *n) = (sum + *n, sum);
        }
        let blank = Edge { x: 0.0, top: 0.0, bottom: 0.0, slope: 0.0, down: true };
        let mut edges = vec![blank; sum as usize];
        for (edge, bands) in sides() {
            for at in &mut ends[bands] {
                edges[*at as usize] = edge;
                *at += 1;
            }
        }
        Self { rule, ends, edges }
    }

    fn band(&self, i: usize) -> &[Edge] {
        let from = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.edges[from as usize..self.ends[i] as usize]
    }
}

/// Where the edges of a shape cross the sample lines of a row: a place times two, plus one if the edge goes down.
#[derive(Default, Clone)]
struct Crossings {
    places: Vec<Lanes>,
    filled: Vec<u8>,
}

/// Where only some of the lines of a row cross an edge, it shares its place with others nearby in the list.
const NEAR: usize = 8;

impl Crossings {
    fn add(&mut self, edge: &Edge, row: f32, first: usize, last: usize) {
        let bit = i32::from(edge.down);
        let start = edge.x + (row - edge.top) * edge.slope;
        let mut at = [0; LINES];
        for (i, at) in at.iter_mut().enumerate() {
            let x = start + (i as f32 + 0.5) / LINES as f32 * edge.slope;
            *at = (((x * LINES as f32 - 0.5).ceil() as i32).clamp(0, FAR >> 1) << 1) | bit;
        }
        if (first, last) == (0, LINES) {
            self.places.push(at);
            self.filled.push(0xff);
            return;
        }
        let mask = (0xffu32 << first) as u8 & !(0xffu32 << last) as u8;
        let from = self.places.len().saturating_sub(NEAR);
        let near = self.filled[from..].iter().position(|f| f & mask == 0).map(|i| from + i);
        let to = near.unwrap_or_else(|| {
            self.places.push([FAR << 1; LINES]);
            self.filled.push(0);
            self.places.len() - 1
        });
        self.places[to][first..last].copy_from_slice(&at[first..last]);
        self.filled[to] |= mask;
    }

    /// The runs of samples inside, and nothing left for the next shape.
    fn runs(&mut self, rule: Rule, out: &mut Vec<[Lanes; 2]>) {
        let places = &mut self.places;
        self.filled.clear();
        out.clear();
        if places.len() % 2 == 1 {
            places.push([FAR << 1; LINES]);
        }
        let n = places.len();
        if n <= 8 {
            for end in (1..n).rev() {
                for i in 0..end {
                    let (a, b) = (places[i], places[i + 1]);
                    for k in 0..LINES {
                        places[i][k] = a[k].min(b[k]);
                        places[i + 1][k] = a[k].max(b[k]);
                    }
                }
            }
        } else {
            let mut line = Vec::with_capacity(n);
            for k in 0..LINES {
                line.clear();
                line.extend(places.iter().map(|p| p[k]));
                line.sort_unstable();
                places.iter_mut().zip(&line).for_each(|(p, v)| p[k] = *v);
            }
        }
        // Each second edge ends what the one before it began, as long as they go in opposite directions.
        let plain = rule == Rule::EvenOdd
            || places.chunks_exact(2).all(|p| (0..LINES).all(|k| (p[0][k] ^ p[1][k]) & 1 == 1 || p[0][k] == FAR << 1));
        if plain {
            out.extend(places.chunks_exact(2).map(|p| [p[0].map(|v| v >> 1), p[1].map(|v| v >> 1)]));
        } else {
            for k in 0..LINES {
                let (mut winding, mut from, mut count) = (0, 0, 0);
                for v in places.iter().map(|p| p[k]).take_while(|v| *v != FAR << 1) {
                    let next = winding + if v & 1 == 1 { 1 } else { -1 };
                    if winding == 0 {
                        from = v >> 1;
                    } else if next == 0 {
                        if out.len() == count {
                            out.push([[NONE.0; LINES], [NONE.1; LINES]]);
                        }
                        (out[count][0][k], out[count][1][k]) = (from, v >> 1);
                        count += 1;
                    }
                    winding = next;
                }
            }
        }
        places.clear();
    }
}

#[derive(Clone, Default)]
struct Row {
    open: Vec<[Lanes; 2]>,
}

struct Band {
    rows: Vec<Row>,
    /// Rows with something open.
    alive: usize,
    /// The colour of everything still inside, once something has been painted.
    colour: Option<[f32; 4]>,
    /// What has left the clip, premultiplied. Empty until something does.
    paint: Vec<[f32; 4]>,
    w: usize,
}

/// Memory for one thread.
#[derive(Default)]
struct Spare {
    crossings: Vec<Crossings>,
    inside: Vec<[Lanes; 2]>,
    next: Vec<[Lanes; 2]>,
}

/// Is the entire open part of this band inside the new shape? No edge may pass through
/// the open interval, and an odd number must lie to its left on every sample line.
/// Odd winding is inside under both rules. Anything uncertain takes the usual path.
fn contains_band(edges: &[Edge], top: f32, lines: usize, left: f32, right: f32) -> bool {
    let mut odd = 0u128;
    let mask = |n: usize| u128::MAX >> (128 - n);
    let at = |y: f32| ((y - top) * LINES as f32 - 0.5).ceil().clamp(0.0, lines as f32) as usize;
    for edge in edges {
        let (first, last) = (at(edge.top), at(edge.bottom));
        if first >= last {
            continue;
        }
        // Same operations as Crossings::add, monotone along a straight edge.
        let x = |i: usize| {
            let start = edge.x + (top + (i / LINES) as f32 - edge.top) * edge.slope;
            start + ((i % LINES) as f32 + 0.5) / LINES as f32 * edge.slope
        };
        let (a, b) = (x(first), x(last - 1));
        if a <= left && b <= left {
            odd ^= mask(last) & (u128::MAX << first);
        } else if !(a >= right && b >= right) {
            return false;
        }
    }
    odd == mask(lines)
}

impl Band {
    fn run(&mut self, index: usize, steps: &[Step], spare: &mut Spare) {
        spare.crossings.resize(self.rows.len().max(spare.crossings.len()), Crossings::default());
        let mut bounds = (0.0, self.w as f32);
        let mut cuts = 0;
        for step in steps {
            let shape = match step {
                Step::Paint([r, g, b]) => {
                    self.colour = Some([*r, *g, *b, 1.0]);
                    continue;
                }
                Step::Clip(shape) => shape,
            };
            if self.alive == 0 {
                return;
            }
            let (top, lines) = ((index * BAND) as f32, (self.rows.len() * LINES) as f32);
            // The clip can only shrink, so an older bound is still conservative.
            if cuts == 32 {
                let runs = self.rows.iter().flat_map(|r| &r.open);
                let left = runs.clone().flat_map(|r| r[0]).min().unwrap_or(0);
                let right = runs.flat_map(|r| r[1]).max().unwrap_or(0);
                bounds = (left as f32 / LINES as f32, right as f32 / LINES as f32);
                cuts = 0;
            }
            if contains_band(shape.band(index), top, lines as usize, bounds.0, bounds.1) {
                continue;
            }
            cuts += 1;
            for edge in shape.band(index) {
                let line = |y: f32| ((y - top) * LINES as f32 - 0.5).ceil().clamp(0.0, lines) as usize;
                let (first, last) = (line(edge.top), line(edge.bottom));
                for row in first / LINES..last.div_ceil(LINES) {
                    if !self.rows[row].open.is_empty() {
                        let from = row * LINES;
                        spare.crossings[row].add(edge, top + row as f32, first.max(from) - from, last.min(from + LINES) - from);
                    }
                }
            }
            for row in 0..self.rows.len() {
                if self.rows[row].open.is_empty() {
                    continue;
                }
                spare.crossings[row].runs(shape.rule, &mut spare.inside);
                self.cut(row, &spare.inside, &mut spare.next);
                self.alive -= usize::from(self.rows[row].open.is_empty());
            }
        }
    }

    /// Leaves open what is `inside` too.
    fn cut(&mut self, row: usize, inside: &[[Lanes; 2]], next: &mut Vec<[Lanes; 2]>) {
        let mut open = std::mem::take(&mut self.rows[row].open);
        let mut empty = false;
        if let [[a, b]] = inside {
            for run in &mut open {
                let mut new = *run;
                let mut same = true;
                for k in 0..LINES {
                    new[0][k] = run[0][k].max(a[k]);
                    new[1][k] = run[1][k].min(b[k]);
                    same &= (new[0][k] == run[0][k]) & (new[1][k] == run[1][k]);
                }
                if same {
                    continue;
                }
                let mut some = false;
                for k in 0..LINES {
                    let (l, r) = (run[0][k], run[1][k]);
                    if l >= r {
                        (new[0][k], new[1][k]) = NONE;
                    } else if new[0][k] < new[1][k] {
                        some = true;
                        self.leave(row, l, new[0][k]);
                        self.leave(row, new[1][k], r);
                    } else {
                        self.leave(row, l, r);
                        (new[0][k], new[1][k]) = NONE;
                    }
                }
                *run = new;
                empty |= !some;
            }
            if empty {
                open.retain(|run| (0..LINES).any(|k| run[0][k] < run[1][k]));
            }
        } else {
            next.clear();
            for run in &open {
                let holds = |i: &[Lanes; 2]| (0..LINES).fold(true, |all, k| all & (i[0][k] <= run[0][k]) & (i[1][k] >= run[1][k]));
                if inside.iter().any(holds) {
                    next.push(*run);
                    continue;
                }
                // Where the part not looked at yet begins.
                let mut rest = run[0];
                for i in inside {
                    let mut new = [[NONE.0; LINES], [NONE.1; LINES]];
                    let mut some = false;
                    for k in 0..LINES {
                        let (from, to) = (i[0][k].max(run[0][k]), i[1][k].min(run[1][k]));
                        if from < to {
                            some = true;
                            (new[0][k], new[1][k]) = (from, to);
                            self.leave(row, rest[k], from);
                            rest[k] = to;
                        }
                    }
                    if some {
                        next.push(new);
                    }
                }
                for k in 0..LINES {
                    self.leave(row, rest[k], run[1][k]);
                }
            }
            std::mem::swap(&mut open, next);
        }
        self.rows[row].open = open;
    }

    /// What leaves the clip keeps the last colour it was given.
    #[inline]
    fn leave(&mut self, row: usize, from: i32, to: i32) {
        let Some(colour) = self.colour else { return };
        if from >= to {
            return;
        }
        if self.paint.is_empty() {
            self.paint = vec![[0.0; 4]; self.w * self.rows.len()];
        }
        let (from, to) = (from as usize, to as usize);
        let line = &mut self.paint[row * self.w..][..self.w];
        let mut add = |i: usize, count: usize| {
            let share = count as f32 / (LINES * LINES) as f32;
            line[i].iter_mut().zip(colour).for_each(|(p, c)| *p += c * share);
        };
        let (first, last) = (from / LINES, (to - 1) / LINES);
        if first == last {
            add(first, to - from);
        } else {
            add(first, (first + 1) * LINES - from);
            (first + 1..last).for_each(|i| add(i, LINES));
            add(last, to - last * LINES);
        }
    }
}

/// A chain of clips over a page, from an open one.
pub struct Chain {
    w: usize,
    h: usize,
    steps: Vec<Step>,
    /// Edges in `steps`.
    edges: usize,
    painted: bool,
    /// None before the first run.
    bands: Vec<Band>,
}

impl Chain {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, steps: Vec::new(), edges: 0, painted: false, bands: Vec::new() }
    }

    pub fn push(&mut self, step: Step) {
        match &step {
            Step::Clip(shape) => self.edges += shape.edges.len(),
            Step::Paint(_) => self.painted = true,
        }
        self.steps.push(step);
        if self.edges >= ENOUGH {
            self.run();
        }
    }

    fn run(&mut self) {
        let (w, h) = (self.w, self.h);
        if self.bands.is_empty() {
            let all = Row { open: vec![[[0; LINES], [(w * LINES) as i32; LINES]]] };
            let band = |i: usize| {
                let rows = vec![all.clone(); BAND.min(h - i * BAND)];
                Band { alive: rows.len(), rows, colour: None, paint: Vec::new(), w }
            };
            self.bands = (0..h.div_ceil(BAND)).map(band).collect();
        }
        let steps = &self.steps;
        par::chunks_mut(&mut self.bands, 1, Spare::default, |spare, i, band| band[0].run(i, steps, spare));
        // Giving the memory back takes a while too.
        par::chunks_mut(&mut self.steps, 512, || (), |(), _, some| some.fill_with(|| Step::Paint([0.0; 3])));
        self.steps.clear();
        self.edges = 0;
    }

    /// Painted colour, multiplied by the share of the pixel it takes, and that share. `None` when nothing was painted.
    pub fn finish(mut self) -> Option<Vec<[f32; 4]>> {
        if !self.painted {
            return None;
        }
        self.run();
        let mut page = vec![[0.0; 4]; self.w * self.h];
        let mut both: Vec<_> = page.chunks_mut((self.w * BAND).max(1)).zip(&mut self.bands).collect();
        par::chunks_mut(&mut both, 1, || (), |(), _, both| {
            let (page, band) = &mut both[0];
            for row in 0..band.rows.len() {
                for run in std::mem::take(&mut band.rows[row].open) {
                    (0..LINES).for_each(|k| band.leave(row, run[0][k], run[1][k]));
                }
            }
            if !band.paint.is_empty() {
                page.copy_from_slice(&band.paint);
            }
        });
        Some(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Matrix;
    use crate::test_rng::Rng;
    use crate::vector::path::{Segment, flatten};
    use Segment::{Close, Curve, Line, Move};

    const W: usize = 60;
    const H: usize = 50;

    fn star(rng: &mut Rng, x: f64, y: f64, r: f64) -> Vec<Segment> {
        let (n, turn) = (4 + rng.below(6), rng.real(0.0, 6.0));
        let mut out = Vec::new();
        for i in 0..2 * n {
            let a = turn + i as f64 * std::f64::consts::PI / n as f64;
            let k = if i % 2 == 0 { r * 1.25 } else { r };
            let p = (x + k * a.cos(), y + k * a.sin());
            out.push(if i == 0 { Move(p) } else { Line(p) });
        }
        out.push(Close);
        out
    }

    fn circle(x: f64, y: f64, r: f64) -> Vec<Segment> {
        let k = 0.5522847498 * r;
        vec![
            Move((x + r, y)),
            Curve((x + r, y + k), (x + k, y + r), (x, y + r)),
            Curve((x - k, y + r), (x - r, y + k), (x - r, y)),
            Curve((x - r, y - k), (x - k, y - r), (x, y - r)),
            Curve((x + k, y - r), (x + r, y - k), (x + r, y)),
        ]
    }

    /// Many strokes to and fro, one over the other.
    fn scribble(rng: &mut Rng) -> Vec<Segment> {
        let mut point = || (rng.real(-20.0, 80.0), rng.real(-20.0, 70.0));
        (0..24).map(|i| if i % 12 == 0 { Move(point()) } else { Line(point()) }).collect()
    }

    /// The same chain, one sample at a time: each keeps the last colour painted while it was inside.
    #[test]
    fn chains_match_a_simulation_of_every_sample() {
        let mut rng = Rng::new(77);
        for round in 0..12 {
            let mut chain = Chain::new(W, H);
            let mut steps = Vec::new();
            for i in 0..40 + rng.below(60) {
                let r = 30.0 - i as f64 * 0.2 + rng.real(-1.0, 1.0);
                let (x, y) = (30.0 + rng.real(-3.0, 3.0), 25.0 + rng.real(-3.0, 3.0));
                let path = match rng.below(9) {
                    0 if i < 4 => scribble(&mut rng),
                    0..=4 => circle(x, y, r),
                    _ => star(&mut rng, x, y, r * 0.8),
                };
                let rule = [Rule::NonZero, Rule::EvenOdd][rng.below(2)];
                let lines = flatten(&path, &Matrix::IDENTITY, 0.02).unwrap();
                chain.push(Step::Clip(Shape::new(&lines, rule, H)));
                steps.push(Ok((lines, rule)));
                if round % 3 != 0 && i > 2 || i == 20 {
                    let colour = [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, (i % 3) as f32 / 3.0];
                    chain.push(Step::Paint(colour));
                    steps.push(Err(colour));
                }
                if rng.below(20) == 0 {
                    chain.run();
                }
            }
            let got = chain.finish().unwrap();
            let mut want = vec![[0f32; 4]; W * H];
            for i in 0..W * H * 64 {
                let (px, x, y) = (i / 64, i % 8, i / 8 % 8);
                let (x, y) = ((px % W) as f64 + (x as f64 + 0.5) / 8.0, (px / W) as f64 + (y as f64 + 0.5) / 8.0);
                let mut colour = [0f32; 4];
                for step in &steps {
                    match step {
                        Err([r, g, b]) => colour = [*r, *g, *b, 1.0],
                        Ok((lines, rule)) => {
                            let sides = lines.iter().flat_map(|l| l.points.iter().zip(l.points.iter().cycle().skip(1)));
                            let crossed = sides.filter(|(a, b)| (a.1 <= y) != (b.1 <= y) && a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) <= x);
                            if !rule.holds(crossed.map(|(a, _)| if a.1 <= y { 1 } else { -1 }).sum()) {
                                break;
                            }
                        }
                    }
                }
                want[px].iter_mut().zip(colour).for_each(|(p, c)| *p += c / 64.0);
            }
            let mut off = 0;
            for (got, want) in got.iter().zip(&want) {
                let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                // Single precision may put a sample on the other side of an edge that all but touches it.
                assert!(worst < 1.01 / 64.0, "round {round}: {got:?} for {want:?}");
                off += usize::from(worst > 1e-5);
            }
            assert!(off < 5, "round {round}: {off} pixels differ");
        }
    }

    #[test]
    fn a_chain_without_paint_leaves_nothing() {
        let mut chain = Chain::new(W, H);
        chain.push(Step::Clip(Shape::new(&flatten(&circle(20.0, 20.0, 9.0), &Matrix::IDENTITY, 0.02).unwrap(), Rule::NonZero, H)));
        assert!(chain.finish().is_none());
    }

    #[test]
    fn only_a_fill_over_the_whole_window_covers() {
        let window = Window { x: 4, y: -2, w: 60, h: 50 };
        let quad = |m: Matrix| [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| m.apply(x, y));
        assert!(covers(&quad(Matrix::new(60.0, 0.0, 0.0, 50.0, 4.0, -2.0)), window));
        assert!(covers(&quad(Matrix::new(0.0, 200.0, -200.0, 0.0, 100.0, -50.0)), window));
        assert!(!covers(&quad(Matrix::new(59.9, 0.0, 0.0, 50.0, 4.0, -2.0)), window));
        assert!(!covers(&quad(Matrix::new(60.0, 0.0, 60.0, 0.0, 4.0, -2.0)), window));
    }
}
