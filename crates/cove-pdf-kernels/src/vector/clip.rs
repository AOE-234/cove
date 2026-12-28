//! Long chains of clips (`W n`, again and again, with no `q`/`Q`) between fills that cover all that is left.
//!
//! The clip only ever shrinks, so one shape is enough: the open runs of samples of every sample line, cut in place.
//! And an opaque fill over the whole clip leaves a single colour in it, so nothing is painted until a sample leaves
//! the clip, once in its life. The work is what the clips' edges touch, whatever their number and size.
//!
//! A crossing is a place times two, plus one if the edge goes down. If each second edge ends what the one before
//! it began, no windings need to be counted.
//!
//! A shape contains the open part of a band if no edge passes through it and an odd number lies to its left on
//! every sample line, as odd winding is inside under both rules. That test does the same operations as
//! `Crossings::add`, which are monotone along a straight edge, and the clip can only shrink, so an older bound
//! still holds. Anything uncertain takes the usual path.
//!
//! Edges are held back until there is work for all threads. Giving their memory back takes a while too, so that
//! is shared as well.

use super::coverage::Window;
use super::path::{Line, Rule};
use crate::par;

/// - `Clip`: Intersects the clip with a path.
/// - `Paint`: Fills everything the clip leaves. Only for an opaque colour in the Normal mode, without a soft mask, over an area that contains the clip: see [`covers`].
pub enum Step {
    Clip(Shape),
    Paint([f32; 3]),
}

const LINES: usize = 8;

const BAND: usize = 16;

const ENOUGH: usize = 1 << 21;

/// Whether the closed convex quadrilateral `quad` contains `window`, so that filling it paints the whole clip.
pub fn covers(quad: &[(f64, f64); 4], window: Window) -> bool {
    let (x0, y0) = (f64::from(window.x), f64::from(window.y));
    let corners = [
        (x0, y0),
        (x0 + window.w as f64, y0),
        (x0, y0 + window.h as f64),
        (x0 + window.w as f64, y0 + window.h as f64),
    ];
    let side = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| {
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let all = |sign: f64| {
        (0..4).all(|i| {
            corners
                .iter()
                .all(|&p| side(quad[i], quad[(i + 1) % 4], p) * sign >= 0.0)
        })
    };
    let area = side(quad[0], quad[1], quad[2]) + side(quad[0], quad[2], quad[3]);
    area != 0.0 && all(area.signum())
}

type Lanes = [i32; LINES];

const FAR: i32 = i32::MAX >> 1;

const NONE: (i32, i32) = (FAR, 0);

#[derive(Clone, Copy)]
struct Edge {
    x: f32,
    top: f32,
    bottom: f32,
    slope: f32,
    down: bool,
}

/// A path to clip with, sorted by bands.
///
/// - `ends`: Where the edges of each band end.
pub struct Shape {
    rule: Rule,
    ends: Vec<u32>,
    edges: Vec<Edge>,
}

impl Shape {
    /// For a page of `h` rows.
    pub fn new(lines: &[Line], rule: Rule, h: usize) -> Self {
        let mut ends = vec![0u32; h.div_ceil(BAND)];
        let sides = || {
            lines
                .iter()
                .flat_map(|l| l.points.iter().zip(l.points.iter().cycle().skip(1)))
                .filter_map(|(a, b)| {
                    let down = a.1 < b.1;
                    let (p, q) = if down { (a, b) } else { (b, a) };
                    let edge = Edge {
                        x: p.0 as f32,
                        top: p.1 as f32,
                        bottom: q.1 as f32,
                        slope: ((q.0 - p.0) / (q.1 - p.1)) as f32,
                        down,
                    };
                    (h > 0 && edge.top < edge.bottom && edge.bottom > 0.0 && edge.top < h as f32)
                        .then(|| {
                            let (first, last) = (
                                edge.top.max(0.0) as usize / BAND,
                                (edge.bottom.ceil() as usize).min(h) - 1,
                            );
                            (edge, first..last / BAND + 1)
                        })
                })
        };
        sides().for_each(|(_, bands)| ends[bands].iter_mut().for_each(|n| *n += 1));
        let mut sum = 0;
        for n in &mut ends {
            (sum, *n) = (sum + *n, sum);
        }
        let blank = Edge {
            x: 0.0,
            top: 0.0,
            bottom: 0.0,
            slope: 0.0,
            down: true,
        };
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

#[derive(Default, Clone)]
struct Crossings {
    places: Vec<Lanes>,
    filled: Vec<u8>,
}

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
        let near = self.filled[from..]
            .iter()
            .position(|f| f & mask == 0)
            .map(|i| from + i);
        let to = near.unwrap_or_else(|| {
            self.places.push([FAR << 1; LINES]);
            self.filled.push(0);
            self.places.len() - 1
        });
        self.places[to][first..last].copy_from_slice(&at[first..last]);
        self.filled[to] |= mask;
    }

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
        let plain =
            rule == Rule::EvenOdd
                || places.as_chunks::<2>().0.iter().all(|p| {
                    (0..LINES).all(|k| (p[0][k] ^ p[1][k]) & 1 == 1 || p[0][k] == FAR << 1)
                });
        if plain {
            out.extend(
                places
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| [p[0].map(|v| v >> 1), p[1].map(|v| v >> 1)]),
            );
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
    alive: usize,
    colour: Option<[f32; 4]>,
    paint: Vec<[f32; 4]>,
    w: usize,
}

#[derive(Default)]
struct Spare {
    crossings: Vec<Crossings>,
    inside: Vec<[Lanes; 2]>,
    next: Vec<[Lanes; 2]>,
}

fn contains_band(edges: &[Edge], top: f32, lines: usize, left: f32, right: f32) -> bool {
    let mut odd = 0u128;
    let mask = |n: usize| u128::MAX >> (128 - n);
    let at = |y: f32| {
        ((y - top) * LINES as f32 - 0.5)
            .ceil()
            .clamp(0.0, lines as f32) as usize
    };
    for edge in edges {
        let (first, last) = (at(edge.top), at(edge.bottom));
        if first >= last {
            continue;
        }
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
        spare.crossings.resize(
            self.rows.len().max(spare.crossings.len()),
            Crossings::default(),
        );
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
                let line =
                    |y: f32| ((y - top) * LINES as f32 - 0.5).ceil().clamp(0.0, lines) as usize;
                let (first, last) = (line(edge.top), line(edge.bottom));
                for row in first / LINES..last.div_ceil(LINES) {
                    if !self.rows[row].open.is_empty() {
                        let from = row * LINES;
                        spare.crossings[row].add(
                            edge,
                            top + row as f32,
                            first.max(from) - from,
                            last.min(from + LINES) - from,
                        );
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
                let holds = |i: &[Lanes; 2]| {
                    (0..LINES).fold(true, |all, k| {
                        all & (i[0][k] <= run[0][k]) & (i[1][k] >= run[1][k])
                    })
                };
                if inside.iter().any(holds) {
                    next.push(*run);
                    continue;
                }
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
            line[i]
                .iter_mut()
                .zip(colour)
                .for_each(|(p, c)| *p += c * share);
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
///
/// - `edges`: Edges in `steps`.
/// - `bands`: None before the first run.
pub struct Chain {
    w: usize,
    h: usize,
    steps: Vec<Step>,
    edges: usize,
    painted: bool,
    bands: Vec<Band>,
}

impl Chain {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            steps: Vec::new(),
            edges: 0,
            painted: false,
            bands: Vec::new(),
        }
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
            let all = Row {
                open: vec![[[0; LINES], [(w * LINES) as i32; LINES]]],
            };
            let band = |i: usize| {
                let rows = vec![all.clone(); BAND.min(h - i * BAND)];
                Band {
                    alive: rows.len(),
                    rows,
                    colour: None,
                    paint: Vec::new(),
                    w,
                }
            };
            self.bands = (0..h.div_ceil(BAND)).map(band).collect();
        }
        let steps = &self.steps;
        par::chunks_mut(&mut self.bands, 1, Spare::default, |spare, i, band| {
            band[0].run(i, steps, spare)
        });
        par::chunks_mut(
            &mut self.steps,
            512,
            || (),
            |(), _, some| some.fill_with(|| Step::Paint([0.0; 3])),
        );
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
        let mut both: Vec<_> = page
            .chunks_mut((self.w * BAND).max(1))
            .zip(&mut self.bands)
            .collect();
        par::chunks_mut(
            &mut both,
            1,
            || (),
            |(), _, both| {
                let (page, band) = &mut both[0];
                for row in 0..band.rows.len() {
                    for run in std::mem::take(&mut band.rows[row].open) {
                        (0..LINES).for_each(|k| band.leave(row, run[0][k], run[1][k]));
                    }
                }
                if !band.paint.is_empty() {
                    page.copy_from_slice(&band.paint);
                }
            },
        );
        Some(page)
    }
}

#[cfg(test)]
mod tests;
