//! Shapes of one colour that count as one. Thin lines and shapes, tiny letters and polygons are known as shares of
//! pixels, without samples. Four sides along the pixels' own are the most common shape, and have the quickest way.
//!
//! The shares of one path add up, as its parts seldom overlap. Those of paths lie over each other, as `MuPDF`
//! paints them: what covers half of a pixel twice leaves a quarter of it.

use super::*;

/// Shapes of one opaque colour, painted one after the other, count as one shape: their union.
///
/// - `shares`: Shares of pixels known without samples.
/// - `path`: Those of the path that is being drawn.
/// - `fresh`: The pixels it touches.
/// - `tracks`: Its lines.
pub struct Union {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) across: usize,
    pub(super) samples: Vec<Option<Box<Samples>>>,
    pub(super) shares: Vec<Option<Box<Shares>>>,
    pub touched: Area,
    path: Vec<Option<Box<Shares>>>,
    fresh: Vec<usize>,
    pub tracks: Tracks,
}

#[inline]
fn set(line: &mut [u64; WORDS], from: i32, to: i32) {
    let (from, to) = (from.max(0), to.min(ROWS as i32));
    if from >= to {
        return;
    }
    let (from, to) = (from as usize, to as usize);
    let (first, last) = (from / 64, (to - 1) / 64);
    let start = !0u64 << (from % 64);
    let end = !0u64 >> (63 - (to - 1) % 64);
    if first == last {
        line[first] |= start & end;
    } else {
        line[first] |= start;
        line[first + 1..last].fill(!0);
        line[last] |= end;
    }
}

impl Union {
    pub fn new(w: usize, h: usize) -> Self {
        let across = w.div_ceil(TILE);
        let count = across * h.div_ceil(TILE);
        Self {
            w,
            h,
            across,
            samples: (0..count).map(|_| None).collect(),
            shares: (0..count).map(|_| None).collect(),
            touched: Area::NONE,
            path: (0..count).map(|_| None).collect(),
            fresh: Vec::new(),
            tracks: Tracks::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.touched == Area::NONE
    }

    /// The round mark a pen leaves at `p`, in pixels.
    pub fn dot(&mut self, p: Point, pen: &Pen) {
        let (min, max) = (
            (p.0 - pen.half.0, p.1 - pen.half.1),
            (p.0 + pen.half.0, p.1 + pen.half.1),
        );
        let Some(area) = Area::around(min, max, self.w, self.h) else {
            return;
        };
        self.touched.join(area);
        let y = p.1 * SIDE as f64;
        let row = y.floor();
        let spans = &pen.spans[((y - row) * PHASES as f64) as usize % PHASES];
        for (tile, part) in area.tiles(self.across) {
            let samples = self.samples[tile].get_or_insert_with(|| blank([0; WORDS]));
            let (tx, ty) = (
                (tile % self.across * ROWS) as f64,
                (tile / self.across * ROWS) as f64,
            );
            let x = (p.0 * SIDE as f64 - tx) as f32 - 0.5;
            let top = row as i64 - ty as i64 - pen.rows as i64;
            let (from, to) = ((part.y0 * SIDE) as i64, (part.y1 * SIDE) as i64);
            let first = (from - top).max(0) as usize;
            for (i, &(a, b)) in spans.iter().enumerate().skip(first) {
                let line = top + i as i64;
                if line >= to {
                    break;
                }
                if a < b {
                    set(
                        &mut samples[line as usize],
                        (x + a).ceil() as i32,
                        (x + b).ceil() as i32,
                    );
                }
            }
        }
        debug_assert!(pen.tall <= pen.rows as f64);
    }

    /// A convex quadrilateral, in pixels.
    pub fn quad(&mut self, q: &[Point; 4]) {
        let min = q.iter().fold((f64::INFINITY, f64::INFINITY), |m, p| {
            (m.0.min(p.0), m.1.min(p.1))
        });
        let max = q
            .iter()
            .fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| {
                (m.0.max(p.0), m.1.max(p.1))
            });
        let Some(area) = Area::around(min, max, self.w, self.h) else {
            return;
        };
        self.touched.join(area);
        let upright = q[0].0 == q[1].0 && q[1].1 == q[2].1 && q[2].0 == q[3].0 && q[3].1 == q[0].1
            || q[0].1 == q[1].1 && q[1].0 == q[2].0 && q[2].1 == q[3].1 && q[3].0 == q[0].0;
        let side = SIDE as f64;
        for (tile, part) in area.tiles(self.across) {
            let samples = self.samples[tile].get_or_insert_with(|| blank([0; WORDS]));
            let (tx, ty) = (
                (tile % self.across * ROWS) as f64,
                (tile / self.across * ROWS) as f64,
            );
            let at = |v: f64, corner: f64| (v * side - corner - 0.5).ceil();
            let first = at(min.1, ty).max((part.y0 * SIDE) as f64) as usize;
            let last = at(max.1, ty).min((part.y1 * SIDE) as f64) as usize;
            if upright {
                let (a, b) = (at(min.0, tx) as i32, at(max.0, tx) as i32);
                for line in &mut samples[first.min(last)..last] {
                    set(line, a, b);
                }
                continue;
            }
            for (i, line) in samples[..last].iter_mut().enumerate().skip(first) {
                let y = (i as f64 + 0.5 + ty) / side;
                let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
                for k in 0..4 {
                    let (p, r) = (q[k], q[(k + 1) % 4]);
                    if (p.1 <= y) != (r.1 <= y) {
                        let x = p.0 + (y - p.1) * (r.0 - p.0) / (r.1 - p.1);
                        (a, b) = (a.min(x), b.max(x));
                    }
                }
                if a < b {
                    set(line, at(a, tx) as i32, at(b, tx) as i32);
                }
            }
        }
    }

    fn add(&mut self, x: usize, y: usize, share: f32) {
        let (tile, i) = (
            y / TILE * self.across + x / TILE,
            y % TILE * TILE + x % TILE,
        );
        let shares = self.path[tile].get_or_insert_with(|| blank_pixels(0.0));
        if shares[i] == 0.0 {
            self.fresh.push(tile * TILE * TILE + i);
        }
        shares[i] += share;
    }

    /// Ends a path. If some of its lines lie on top of each other, what is known of it is wrong and left out, and the
    /// answer is `false`.
    pub fn end_path(&mut self) -> bool {
        let right = self.tracks.are_apart();
        self.tracks.clear();
        for at in self.fresh.drain(..) {
            let (tile, i) = (at / (TILE * TILE), at % (TILE * TILE));
            let share = self.path[tile]
                .as_mut()
                .map_or(0.0, |p| std::mem::take(&mut p[i]));
            if right {
                lay(
                    &mut self.shares[tile].get_or_insert_with(|| blank_pixels(0.0))[i],
                    share.min(1.0),
                );
            }
        }
        right
    }

    /// Adds `share` of a pixel to the one at `p`: a mark much smaller than a pixel.
    #[inline]
    pub fn speck(&mut self, p: Point, share: f32) {
        if p.0 >= 0.0 && p.1 >= 0.0 && p.0 < self.w as f64 && p.1 < self.h as f64 {
            let (x, y) = (p.0 as usize, p.1 as usize);
            self.touched.join(Area {
                x0: x,
                y0: y,
                x1: x + 1,
                y1: y + 1,
            });
            self.add(x, y, share);
        }
    }

    /// A line far thinner than a pixel, which covers `area` pixels in all, spread evenly over its length.
    pub fn hairline(&mut self, a: Point, b: Point, area: f64) {
        let (min, max) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        if min.0 as i64 == max.0 as i64
            && min.1 as i64 == max.1 as i64
            && min.0 >= 0.0
            && min.1 >= 0.0
        {
            self.speck(a, area as f32);
            return;
        }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut t, mut end) = (0f64, 1f64);
        for (p, d, limit) in [(a.0, dx, self.w as f64), (a.1, dy, self.h as f64)] {
            if d == 0.0 {
                if p < 0.0 || p >= limit {
                    return;
                }
                continue;
            }
            let (u, v) = (-p / d, (limit - p) / d);
            (t, end) = (t.max(u.min(v)), end.min(u.max(v)));
        }
        if t >= end {
            return;
        }
        let step = |p: f64, d: f64, t: f64| {
            let at = p + d * t;
            let cell = if d < 0.0 { at.ceil() - 1.0 } else { at.floor() };
            let next = if d > 0.0 {
                (cell + 1.0 - p) / d
            } else if d < 0.0 {
                (cell - p) / d
            } else {
                f64::INFINITY
            };
            (cell, next)
        };
        let ((mut x, mut tx), (mut y, mut ty)) = (step(a.0, dx, t), step(a.1, dy, t));
        let (w, h) = (self.w as f64, self.h as f64);
        while t < end {
            let next = tx.min(ty).min(end);
            if next > t && x >= 0.0 && y >= 0.0 && x < w && y < h {
                self.speck((x, y), ((next - t) * area) as f32);
            }
            if tx <= ty {
                x += dx.signum();
                tx += 1.0 / dx.abs();
            } else {
                y += dy.signum();
                ty += 1.0 / dy.abs();
            }
            t = t.max(next);
        }
    }

    /// A rectangle with sides along the pixels' own, for all its area. Only for shapes far thinner than they are long.
    pub fn upright(&mut self, [x0, y0, x1, y1]: [f64; 4]) {
        let Some(area) = Area::around((x0, y0), (x1, y1), self.w, self.h) else {
            return;
        };
        self.touched.join(area);
        let part = |cell: usize, from: f64, to: f64| {
            (to.min(cell as f64 + 1.0) - from.max(cell as f64)).max(0.0) as f32
        };
        for y in area.y0..area.y1 {
            let tall = part(y, y0, y1);
            (area.x0..area.x1).for_each(|x| self.add(x, y, part(x, x0, x1) * tall));
        }
    }

    /// Adds the shares of the pixels of `area`, row by row.
    pub fn patch(&mut self, area: Area, shares: impl Iterator<Item = f32>) {
        self.touched.join(area);
        let mut shares = shares;
        for y in area.y0..area.y1 {
            for x in area.x0..area.x1 {
                let share = shares.next().unwrap_or(0.0);
                if share > 0.0 {
                    self.add(x, y, share);
                }
            }
        }
    }

    /// All of these together, each with whole paths.
    pub fn of(mut unions: Vec<Self>, w: usize, h: usize) -> Self {
        let mut out = unions.pop().unwrap_or_else(|| Self::new(w, h));
        if unions.is_empty() {
            return out;
        }
        for union in &unions {
            out.touched.join(union.touched);
        }
        let mut tiles: Vec<_> = out
            .samples
            .iter_mut()
            .zip(&mut out.shares)
            .map(|(a, b)| (a, b, Vec::new()))
            .collect();
        for union in unions {
            tiles
                .iter_mut()
                .zip(union.into_tiles())
                .filter(|(_, s)| !s.is_empty())
                .for_each(|(tile, shape)| tile.2.push(shape));
        }
        par::chunks_mut(
            &mut tiles,
            4,
            || (),
            |(), _, some| {
                for (samples, shares, shapes) in some {
                    shapes
                        .drain(..)
                        .for_each(|shape| shape.join(samples, shares, lay));
                }
            },
        );
        out
    }

    /// Hands the tiles out, to be joined with those of others.
    pub fn into_tiles(self) -> impl Iterator<Item = Shape> {
        self.samples
            .into_iter()
            .zip(self.shares)
            .map(|(samples, shares)| Shape { samples, shares })
    }
}

pub(super) fn merge<T>(to: &mut Option<Box<T>>, from: Option<Box<T>>, both: impl Fn(&mut T, &T)) {
    match (to.as_deref_mut(), from) {
        (Some(to), Some(from)) => both(to, &from),
        (None, from) => *to = from,
        _ => {}
    }
}
