//! Where marks are gathered: shapes of one colour that count as one, and the layers they are painted on.
//!
//! Both are kept in small tiles made when something first touches them, so that a thread that draws a part of the
//! page only pays for that part.
//!
//! A pen keeps its outline for the middle at each sixteenth of a sample, as distances to its left and right end.

mod tracks;
mod union;

use crate::blend::Rgba;
use crate::geom::Matrix;
use crate::par;
use crate::vector::path::Point;
pub use tracks::Tracks;
pub use union::Union;
use union::merge;

/// Pixels along each side of a tile.
pub const TILE: usize = 32;

const SIDE: usize = 16;

const ROWS: usize = TILE * SIDE;

const WORDS: usize = ROWS / 64;

type Samples = [[u64; WORDS]; ROWS];

type Shares = [f32; TILE * TILE];

type Pixels = [Rgba; TILE * TILE];

fn blank<T: Clone>(zero: T) -> Box<[T; ROWS]> {
    vec![zero; ROWS]
        .into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!("as long as it says"))
}

fn blank_pixels<T: Clone>(zero: T) -> Box<[T; TILE * TILE]> {
    vec![zero; TILE * TILE]
        .into_boxed_slice()
        .try_into()
        .unwrap_or_else(|_| unreachable!("as long as it says"))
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
    const NONE: Self = Self {
        x0: usize::MAX,
        y0: usize::MAX,
        x1: 0,
        y1: 0,
    };

    /// The pixels of a `w` x `h` page that a shape between these points touches.
    pub fn around(min: Point, max: Point, w: usize, h: usize) -> Option<Self> {
        let hits = max.0 > 0.0 && max.1 > 0.0 && min.0 < w as f64 && min.1 < h as f64;
        let to = |v: f64, end: usize| (v.max(0.0) as usize).min(end);
        hits.then(|| Self {
            x0: to(min.0, w),
            y0: to(min.1, h),
            x1: to(max.0.ceil(), w),
            y1: to(max.1.ceil(), h),
        })
        .filter(|a| a.x0 < a.x1 && a.y0 < a.y1)
    }

    fn join(&mut self, o: Self) {
        *self = Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        };
    }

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
///
/// - `tall`: Half its height, in samples.
/// - `spans`: For the middle at each sixteenth of a sample: the lines from `rows` above the middle's on, as distances from it to the left and right end.
/// - `half`: Half its width and height in pixels.
#[derive(Clone, Debug)]
pub struct Pen {
    tall: f64,
    spans: Vec<Vec<(f32, f32)>>,
    rows: usize,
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
        Some(Self {
            tall,
            spans,
            rows,
            half: (xx.sqrt(), yy.sqrt()),
        })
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

    fn join(
        self,
        samples: &mut Option<Box<Samples>>,
        shares: &mut Option<Box<Shares>>,
        both: fn(&mut f32, f32),
    ) {
        merge(samples, self.samples, |a, b| {
            for (a, b) in a.as_flattened_mut().iter_mut().zip(b.as_flattened()) {
                *a |= b;
            }
        });
        merge(shares, self.shares, |a, b| {
            a.iter_mut().zip(b.iter()).for_each(|(a, b)| both(a, *b));
        });
    }

    /// Takes over other shapes, which were painted before or after it.
    pub fn absorb(&mut self, o: Self) {
        o.join(&mut self.samples, &mut self.shares, lay);
    }

    /// Takes over another part of its only path.
    pub fn extend(&mut self, o: Self) {
        o.join(&mut self.samples, &mut self.shares, |a, b| *a += b);
    }
}

/// Lays a share of a pixel over the one that is there.
fn lay(to: &mut f32, share: f32) {
    *to += share * (1.0 - *to);
}

#[inline]
fn cover(samples: Option<&Samples>, shares: Option<&Shares>, x: usize, y: usize) -> f32 {
    let counted = samples.map_or(0.0, |s| {
        let shift = x * SIDE % 64;
        let rows = &s[y * SIDE..(y + 1) * SIDE];
        rows.iter()
            .map(|r| (r[x * SIDE / 64] >> shift & 0xffff).count_ones())
            .sum::<u32>() as f32
            / (SIDE * SIDE) as f32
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
            let share = cover(
                shape.samples.as_deref(),
                shape.shares.as_deref(),
                i % TILE,
                i / TILE,
            );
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
        for (to, row) in pixels
            .as_chunks_mut::<TILE>()
            .0
            .iter_mut()
            .zip(page.chunks_exact(w).skip(y))
        {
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
///
/// - `base`: What tiles that nothing touched yet hold: a colour painted over the whole page, or nothing.
pub struct Layer {
    across: usize,
    pub tiles: Vec<Tile>,
    pub base: Rgba,
}

impl Layer {
    pub fn new(w: usize, h: usize) -> Self {
        let across = w.div_ceil(TILE);
        Self {
            across,
            tiles: (0..across * h.div_ceil(TILE))
                .map(|_| Tile::default())
                .collect(),
            base: [0.0; 4],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.base == [0.0; 4] && self.tiles.iter().all(|t| t.0.is_none())
    }

    pub fn pixels(&self, w: usize, h: usize) -> Vec<Rgba> {
        let mut out = vec![self.base; w * h];
        for (i, tile) in self.tiles.iter().enumerate() {
            let Some(tile) = &tile.0 else { continue };
            let (x, y) = (i % self.across * TILE, i / self.across * TILE);
            for (to, from) in out
                .chunks_exact_mut(w)
                .skip(y)
                .zip(tile.as_chunks::<TILE>().0)
            {
                to[x..]
                    .iter_mut()
                    .zip(from)
                    .for_each(|(to, from)| *to = *from);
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
            let (samples, shares) = (
                union.samples[tile].as_deref_mut(),
                union.shares[tile].as_deref_mut(),
            );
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
        union.touched = Area::NONE;
    }
}
