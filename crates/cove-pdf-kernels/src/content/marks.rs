//! Where marks are gathered: shapes of one colour that count as one, and the layers they are painted on.
//!
//! Both are kept in small tiles made when something first touches them, so that a thread that draws a part of the
//! page only pays for that part.

use crate::blend::Rgba;
use crate::geom::Matrix;
use crate::par;
use crate::vector::path::Point;

/// Pixels along each side of a tile.
pub const TILE: usize = 32;
/// Samples along each side of a pixel, and of a tile.
const SIDE: usize = 16;
const ROWS: usize = TILE * SIDE;
const WORDS: usize = ROWS / 64;

type Samples = [[u64; WORDS]; ROWS];
type Shares = [f32; TILE * TILE];
type Pixels = [Rgba; TILE * TILE];

fn blank<T: Clone>(zero: T) -> Box<[T; ROWS]> {
    vec![zero; ROWS].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!("as long as it says"))
}

fn blank_pixels<T: Clone>(zero: T) -> Box<[T; TILE * TILE]> {
    vec![zero; TILE * TILE].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!("as long as it says"))
}

/// A rectangle of pixels, its far edges not included.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    const NONE: Self = Self { x0: usize::MAX, y0: usize::MAX, x1: 0, y1: 0 };

    /// The pixels of a `w` x `h` page that a shape between these points touches.
    pub fn around(min: Point, max: Point, w: usize, h: usize) -> Option<Self> {
        let hits = max.0 > 0.0 && max.1 > 0.0 && min.0 < w as f64 && min.1 < h as f64;
        let to = |v: f64, end: usize| (v.max(0.0) as usize).min(end);
        hits.then(|| Self { x0: to(min.0, w), y0: to(min.1, h), x1: to(max.0.ceil(), w), y1: to(max.1.ceil(), h) })
            .filter(|a| a.x0 < a.x1 && a.y0 < a.y1)
    }

    fn join(&mut self, o: Self) {
        *self = Self { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) };
    }

    fn meets(&self, o: &Self) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1
    }

    /// The part of it in each tile it touches: the tile's number, and the first and last pixels in it.
    fn tiles(self, across: usize) -> impl Iterator<Item = (usize, Self)> {
        let end = |v: usize| v.div_ceil(TILE);
        (self.y0 / TILE..end(self.y1)).flat_map(move |ty| {
            (self.x0 / TILE..end(self.x1)).map(move |tx| {
                let (x, y) = (tx * TILE, ty * TILE);
                let part = Self {
                    x0: self.x0.max(x) - x,
                    y0: self.y0.max(y) - y,
                    x1: self.x1.min(x + TILE) - x,
                    y1: self.y1.min(y + TILE) - y,
                };
                (ty * across + tx, part)
            })
        })
    }
}

/// What a round pen under a matrix covers, as each line of samples sees it.
#[derive(Clone, Debug)]
pub struct Pen {
    /// Half its height, in samples.
    tall: f64,
    /// For the middle at each sixteenth of a sample: the lines from `rows` above the middle's on, as distances from it
    /// to the left and right end.
    spans: Vec<Vec<(f32, f32)>>,
    rows: usize,
    /// Half its width and height in pixels.
    pub half: Point,
}

const PHASES: usize = 16;

impl Pen {
    /// `None` when it has no area, or is too large to be worth a table.
    pub fn new(width: f64, m: &Matrix) -> Option<Self> {
        let r = width / 2.0;
        let xx = (m.a * m.a + m.c * m.c) * r * r;
        let xy = (m.a * m.b + m.c * m.d) * r * r;
        let yy = (m.b * m.b + m.d * m.d) * r * r;
        let rest = xx - xy * xy / yy;
        if !(rest > 0.0 && rest.is_finite() && yy > 0.0 && xx.max(yy) < 64.0) {
            return None;
        }
        let side = SIDE as f64;
        let (tall, lean, half) = (yy.sqrt() * side, xy / yy, rest.sqrt() * side);
        let rows = tall.ceil() as usize + 1;
        let spans = (0..PHASES)
            .map(|phase| {
                let middle = (phase as f64 + 0.5) / PHASES as f64;
                (0..2 * rows + 1)
                    .map(|i| {
                        let down = i as f64 - rows as f64 + 0.5 - middle;
                        let t = down / tall;
                        if t.abs() >= 1.0 {
                            return (0.0, 0.0);
                        }
                        let (shift, reach) = (lean * down, half * (1.0 - t * t).sqrt());
                        ((shift - reach) as f32, (shift + reach) as f32)
                    })
                    .collect()
            })
            .collect();
        Some(Self { tall, spans, rows, half: (xx.sqrt(), yy.sqrt()) })
    }
}

/// Shapes of one opaque colour, painted one after the other, count as one shape: their union.
pub struct Union {
    w: usize,
    h: usize,
    across: usize,
    samples: Vec<Option<Box<Samples>>>,
    /// Shares of pixels known without samples: of thin lines, tiny letters and shapes that touch no other.
    shares: Vec<Option<Box<Shares>>>,
    pub touched: Area,
    /// Where the shapes are whose shares would add up wrongly if they overlapped.
    single: Area,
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
            single: Area::NONE,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.touched == Area::NONE
    }

    /// The round mark a pen leaves at `p`, in pixels.
    pub fn dot(&mut self, p: Point, pen: &Pen) {
        let (min, max) = ((p.0 - pen.half.0, p.1 - pen.half.1), (p.0 + pen.half.0, p.1 + pen.half.1));
        let Some(area) = Area::around(min, max, self.w, self.h) else { return };
        self.touched.join(area);
        let y = p.1 * SIDE as f64;
        let row = y.floor();
        let spans = &pen.spans[((y - row) * PHASES as f64) as usize % PHASES];
        for (tile, part) in area.tiles(self.across) {
            let samples = self.samples[tile].get_or_insert_with(|| blank([0; WORDS]));
            let (tx, ty) = ((tile % self.across * ROWS) as f64, (tile / self.across * ROWS) as f64);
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
                    set(&mut samples[line as usize], (x + a).ceil() as i32, (x + b).ceil() as i32);
                }
            }
        }
        debug_assert!(pen.tall <= pen.rows as f64);
    }

    /// A convex quadrilateral, in pixels.
    pub fn quad(&mut self, q: &[Point; 4]) {
        let min = q.iter().fold((f64::INFINITY, f64::INFINITY), |m, p| (m.0.min(p.0), m.1.min(p.1)));
        let max = q.iter().fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |m, p| (m.0.max(p.0), m.1.max(p.1)));
        let Some(area) = Area::around(min, max, self.w, self.h) else { return };
        self.touched.join(area);
        // Four sides along the pixels' own: the most common shape, and the quickest.
        let upright = q[0].0 == q[1].0 && q[1].1 == q[2].1 && q[2].0 == q[3].0 && q[3].1 == q[0].1
            || q[0].1 == q[1].1 && q[1].0 == q[2].0 && q[2].1 == q[3].1 && q[3].0 == q[0].0;
        let side = SIDE as f64;
        for (tile, part) in area.tiles(self.across) {
            let samples = self.samples[tile].get_or_insert_with(|| blank([0; WORDS]));
            let (tx, ty) = ((tile % self.across * ROWS) as f64, (tile / self.across * ROWS) as f64);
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
        let tile = y / TILE * self.across + x / TILE;
        let shares = self.shares[tile].get_or_insert_with(|| blank_pixels(0.0));
        shares[y % TILE * TILE + x % TILE] += share;
    }

    /// Adds `share` of a pixel to the one at `p`: a mark much smaller than a pixel.
    #[inline]
    pub fn speck(&mut self, p: Point, share: f32) {
        if p.0 >= 0.0 && p.1 >= 0.0 && p.0 < self.w as f64 && p.1 < self.h as f64 {
            let (x, y) = (p.0 as usize, p.1 as usize);
            self.touched.join(Area { x0: x, y0: y, x1: x + 1, y1: y + 1 });
            self.add(x, y, share);
        }
    }

    /// A line far thinner than a pixel, which covers `area` pixels in all, spread evenly over its length.
    pub fn hairline(&mut self, a: Point, b: Point, area: f64) {
        let (min, max) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        if min.0 as i64 == max.0 as i64 && min.1 as i64 == max.1 as i64 && min.0 >= 0.0 && min.1 >= 0.0 {
            self.speck(a, area as f32);
            return;
        }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        // The part of it on the page.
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
            let next = if d > 0.0 { (cell + 1.0 - p) / d } else if d < 0.0 { (cell - p) / d } else { f64::INFINITY };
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
        let Some(area) = Area::around((x0, y0), (x1, y1), self.w, self.h) else { return };
        self.touched.join(area);
        let part = |cell: usize, from: f64, to: f64| (to.min(cell as f64 + 1.0) - from.max(cell as f64)).max(0.0) as f32;
        for (tile, area) in area.tiles(self.across) {
            let shares = self.shares[tile].get_or_insert_with(|| blank_pixels(0.0));
            let (left, top) = (tile % self.across * TILE, tile / self.across * TILE);
            let mut columns = [0.0; TILE];
            (area.x0..area.x1).for_each(|x| columns[x] = part(left + x, x0, x1));
            for y in area.y0..area.y1 {
                let tall = part(top + y, y0, y1);
                shares[y * TILE..][..TILE].iter_mut().zip(&columns).for_each(|(share, wide)| *share += wide * tall);
            }
        }
    }

    /// Whether a shape around these pixels may touch one whose shares are there already. If not, it is noted.
    pub fn alone(&mut self, area: Area) -> bool {
        let alone = !self.single.meets(&area);
        if alone {
            self.single.join(area);
        }
        alone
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

    /// All of these together.
    pub fn of(mut unions: Vec<Self>, w: usize, h: usize) -> Self {
        let mut out = unions.pop().unwrap_or_else(|| Self::new(w, h));
        if unions.is_empty() {
            return out;
        }
        for union in &unions {
            out.touched.join(union.touched);
        }
        let mut tiles: Vec<_> = out.samples.iter_mut().zip(&mut out.shares).map(|(a, b)| (a, b, Vec::new())).collect();
        for union in unions {
            tiles.iter_mut().zip(union.into_tiles()).filter(|(_, s)| !s.is_empty()).for_each(|(tile, shape)| tile.2.push(shape));
        }
        par::chunks_mut(&mut tiles, 4, || (), |(), _, some| {
            for (samples, shares, shapes) in some {
                shapes.drain(..).for_each(|shape| shape.join(samples, shares));
            }
        });
        out
    }

    /// Hands the tiles out, to be joined with those of others.
    pub fn into_tiles(self) -> impl Iterator<Item = Shape> {
        self.samples.into_iter().zip(self.shares).map(|(samples, shares)| Shape { samples, shares })
    }
}

fn merge<T>(to: &mut Option<Box<T>>, from: Option<Box<T>>, both: impl Fn(&mut T, &T)) {
    match (to.as_deref_mut(), from) {
        (Some(to), Some(from)) => both(to, &from),
        (None, from) => *to = from,
        _ => {}
    }
}

/// One tile of a union.
#[derive(Default)]
pub struct Shape {
    samples: Option<Box<Samples>>,
    shares: Option<Box<Shares>>,
}

impl Shape {
    pub fn is_empty(&self) -> bool {
        self.samples.is_none() && self.shares.is_none()
    }

    fn join(self, samples: &mut Option<Box<Samples>>, shares: &mut Option<Box<Shares>>) {
        merge(samples, self.samples, |a, b| {
            for (a, b) in a.as_flattened_mut().iter_mut().zip(b.as_flattened()) {
                *a |= b;
            }
        });
        merge(shares, self.shares, |a, b| {
            for (a, b) in a.iter_mut().zip(b.iter()) {
                *a += b;
            }
        });
    }

    pub fn absorb(&mut self, o: Self) {
        o.join(&mut self.samples, &mut self.shares);
    }
}

/// How much of a pixel the shape covers.
#[inline]
fn cover(samples: Option<&Samples>, shares: Option<&Shares>, x: usize, y: usize) -> f32 {
    let counted = samples.map_or(0.0, |s| {
        let shift = x * SIDE % 64;
        let rows = &s[y * SIDE..(y + 1) * SIDE];
        rows.iter().map(|r| (r[x * SIDE / 64] >> shift & 0xffff).count_ones()).sum::<u32>() as f32 / (SIDE * SIDE) as f32
    });
    let share = shares.map_or(0.0, |s| s[y * TILE + x].min(1.0));
    counted + share * (1.0 - counted)
}

fn over(to: &mut Rgba, [r, g, b]: [f32; 3], share: f32) {
    for (to, from) in to.iter_mut().zip([r, g, b, 1.0]) {
        *to += (from - *to) * share;
    }
}

/// One tile of a layer: what is painted on it, if anything.
#[derive(Default)]
pub struct Tile(Option<Box<Pixels>>);

impl Tile {
    fn pixels(&mut self, base: Rgba) -> &mut Pixels {
        self.0.get_or_insert_with(|| blank_pixels(base))
    }

    /// Paints a shape in one colour.
    pub fn paint(&mut self, shape: &Shape, colour: [f32; 3], base: Rgba) {
        if shape.is_empty() {
            return;
        }
        let pixels = self.pixels(base);
        for (i, to) in pixels.iter_mut().enumerate() {
            let share = cover(shape.samples.as_deref(), shape.shares.as_deref(), i % TILE, i / TILE);
            if share > 0.0 {
                over(to, colour, share);
            }
        }
    }

    /// Lays another tile over this one.
    pub fn lay(&mut self, top: Self, base: Rgba) {
        let Some(top) = top.0 else { return };
        if self.0.is_none() && base == [0.0; 4] {
            self.0 = Some(top);
            return;
        }
        for (to, from) in self.pixels(base).iter_mut().zip(top.iter()) {
            for (to, v) in to.iter_mut().zip(from) {
                *to = v + *to * (1.0 - from[3]);
            }
        }
    }

    /// Lays the part of a page over it that is at this tile, the `index`th.
    pub fn lay_page(&mut self, page: &[Rgba], w: usize, index: usize, base: Rgba) {
        let across = w.div_ceil(TILE);
        let (x, y) = (index % across * TILE, index / across * TILE);
        let pixels = self.pixels(base);
        for (to, row) in pixels.chunks_exact_mut(TILE).zip(page.chunks_exact(w).skip(y)) {
            for (to, from) in to.iter_mut().zip(&row[x..]) {
                for (to, v) in to.iter_mut().zip(from) {
                    *to = v + *to * (1.0 - from[3]);
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// Everything painted so far, premultiplied.
pub struct Layer {
    across: usize,
    pub tiles: Vec<Tile>,
    /// What tiles that nothing touched yet hold: a colour painted over the whole page, or nothing.
    pub base: Rgba,
}

impl Layer {
    pub fn new(w: usize, h: usize) -> Self {
        let across = w.div_ceil(TILE);
        Self { across, tiles: (0..across * h.div_ceil(TILE)).map(|_| Tile::default()).collect(), base: [0.0; 4] }
    }

    pub fn is_empty(&self) -> bool {
        self.base == [0.0; 4] && self.tiles.iter().all(|t| t.0.is_none())
    }

    pub fn pixels(&self, w: usize, h: usize) -> Vec<Rgba> {
        let mut out = vec![self.base; w * h];
        for (i, tile) in self.tiles.iter().enumerate() {
            let Some(tile) = &tile.0 else { continue };
            let (x, y) = (i % self.across * TILE, i / self.across * TILE);
            for (to, from) in out.chunks_exact_mut(w).skip(y).zip(tile.chunks_exact(TILE)) {
                to[x..].iter_mut().zip(from).for_each(|(to, from)| *to = *from);
            }
        }
        out
    }

    /// Paints the whole page.
    pub fn cover(&mut self, [r, g, b]: [f32; 3]) {
        self.tiles.fill_with(Tile::default);
        self.base = [r, g, b, 1.0];
    }

    /// Paints what a union holds so far, and empties it.
    pub fn paint(&mut self, union: &mut Union, colour: [f32; 3]) {
        if union.is_empty() {
            return;
        }
        for (tile, part) in union.touched.tiles(self.across) {
            let (samples, shares) = (union.samples[tile].as_deref_mut(), union.shares[tile].as_deref_mut());
            if samples.is_none() && shares.is_none() {
                continue;
            }
            let pixels = self.tiles[tile].pixels(self.base);
            for y in part.y0..part.y1 {
                for x in part.x0..part.x1 {
                    let share = cover(samples.as_deref(), shares.as_deref(), x, y);
                    if share > 0.0 {
                        over(&mut pixels[y * TILE + x], colour, share);
                    }
                }
            }
            if let Some(samples) = samples {
                samples[part.y0 * SIDE..part.y1 * SIDE].fill([0; WORDS]);
            }
            if let Some(shares) = shares {
                for y in part.y0..part.y1 {
                    shares[y * TILE + part.x0..y * TILE + part.x1].fill(0.0);
                }
            }
        }
        (union.touched, union.single) = (Area::NONE, Area::NONE);
    }
}
