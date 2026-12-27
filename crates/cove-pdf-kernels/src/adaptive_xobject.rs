//! Recursive form XObjects and nested tiling patterns (ISO 32000 §8.10, §8.7.3, §11.4).
//!
//! A page is measured at a fixed set of points per pixel, and every point gets the colour the full recursion gives
//! it. What makes that possible is doing each thing once: a group or a pattern cell that shows up small is drawn a
//! single time, into a picture a little finer than it is needed, and every use reads that picture. The work grows
//! with the number of different objects, not with the number of paths through them. What shows up large is drawn
//! in place, from its own coordinates in double precision, tile by tile and only where it is visible.

use crate::blend::{Blend, Rgba, lum};
use crate::geom::{Matrix, Rect};
use crate::par;
use crate::shading::Shading;
use crate::vector::path::{Line, Rule, Segment, Stroke, flatten_near, stroke};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Everything a page refers to, by number. Forms hold patterns' cells as well.
#[derive(Default)]
pub struct Scene {
    pub forms: Vec<Form>,
    pub patterns: Vec<Pattern>,
}

pub struct Form {
    pub bbox: Rect,
    pub items: Vec<Item>,
    /// A transparency group, or `None` for a plain form, whose objects take the caller's state one by one.
    pub group: Option<Group>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Group {
    pub isolated: bool,
    pub knockout: bool,
}

/// A type 1 pattern. Its cell is a form whose box is the pattern's `/BBox`.
pub struct Pattern {
    pub cell: usize,
    /// To the space of the content the pattern is used in.
    pub matrix: Matrix,
    pub step: (f64, f64),
    /// Uncoloured cells (`/PaintType 2`) are drawn in the colour given with each use.
    pub coloured: bool,
}

/// What an object sets itself; the rest comes from its caller.
#[derive(Clone, Default)]
pub struct State {
    pub fill_alpha: Option<f32>,
    pub stroke_alpha: Option<f32>,
    pub blend: Option<Blend>,
    pub mask: Option<Option<SoftMask>>,
}

#[derive(Clone)]
pub struct SoftMask {
    pub form: usize,
    /// From the mask's space to that of the content that set it.
    pub matrix: Matrix,
    /// Luminosity over black, or else alpha.
    pub luminosity: bool,
}

pub struct Item {
    pub matrix: Matrix,
    /// In the space of the containing form.
    pub clips: Vec<(Vec<Segment>, Rule)>,
    pub state: State,
    pub kind: Kind,
}

pub enum Kind {
    Form(usize),
    Shape { path: Vec<Segment>, rule: Rule, stroke: Option<Stroke>, paint: Paint },
}

pub enum Paint {
    Solid([f32; 3]),
    /// A pattern and, for an uncoloured one, its colour.
    Pattern(usize, [f32; 3]),
    /// With a shading pattern's matrix, to the space of the containing form; `None` for `sh`, which paints in the
    /// object's own. One, three or four components are read as device gray, RGB or CMYK.
    Shading(Arc<Shading>, Option<Matrix>),
}

/// Sample points across and down each pixel. Rows are staggered, so that an upright edge meets `across * down`
/// different positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    pub across: usize,
    pub down: usize,
}

impl Quality {
    /// Enough for `scene`: small pattern cells are all edges, and show every sample that is missing.
    pub fn of(scene: &Scene) -> Self {
        if scene.patterns.is_empty() { Self { across: 4, down: 4 } } else { Self { across: 16, down: 16 } }
    }
}

/// Pixels on a side of the tiles threads work on. With many samples smaller ones stay in the cache.
const TILE: usize = 32;
const FINE_TILE: usize = 16;
/// What is small enough to come from a stored picture, by its longer side in pixels.
#[derive(Clone, Copy)]
struct Stored {
    form: f64,
    cell: f64,
}

const STORED: Stored = Stored { form: 128.0, cell: 12.0 };
/// Samples down a pixel, and texels, from which on they need no blending.
const MANY: usize = 8;
/// Texels per pixel of the page in the stored picture of a form whose objects blend. They blend at this rate, as if the
/// page itself were drawn with 4 x 4 samples. Everything else is stored as finely as it is sampled.
const BLEND_TEXELS: f64 = 4.0;
/// The least side of the stored picture of an object, and of the cell of a pattern.
const MIN_SIDE: usize = 64;
const MIN_CELL: usize = 64;
/// Samples across the picture of one shape.
const SHAPE: usize = 1024;
/// Texels that are not worth a picture of twice the size: sizes that are powers of two come out a little off.
const CLOSE: f64 = 0.01;
/// Objects and cells drawn per tile or stored picture before giving up.
const BUDGET: usize = 1 << 20;
/// Longest chain of nested objects.
const MAX_DEPTH: usize = 128;

/// A stored picture and its halvings, down to the average.
struct Picture {
    /// Side of each level in texels, with its colours.
    levels: Vec<(usize, Vec<Rgba>)>,
}

impl Picture {
    fn new(side: usize, texels: Vec<Rgba>) -> Self {
        let mut levels = vec![(side, texels)];
        while let Some((side, last)) = levels.last().filter(|l| l.0 > 1) {
            let half = side / 2;
            let mut next = Vec::with_capacity(half * half);
            for y in 0..half {
                for x in 0..half {
                    let at = |i: usize, j: usize| last[(2 * y + i) * side + 2 * x + j];
                    let (a, b, c, d) = (at(0, 0), at(0, 1), at(1, 0), at(1, 1));
                    next.push(std::array::from_fn(|k| (a[k] + b[k] + c[k] + d[k]) / 4.0));
                }
            }
            levels.push((half, next));
        }
        Self { levels }
    }

    /// The coarsest level with at least `side` texels.
    fn level(&self, side: f64) -> &(usize, Vec<Rgba>) {
        self.levels.iter().rev().find(|l| l.0 as f64 >= side - CLOSE).unwrap_or(&self.levels[0])
    }
}

/// The sample points of a rectangle of pixels.
#[derive(Clone, Copy)]
struct Grid {
    x0: f64,
    y0: f64,
    /// Samples in a row, and rows.
    cols: usize,
    rows: usize,
    q: Quality,
}

impl Grid {
    fn new(x0: usize, y0: usize, w: usize, h: usize, q: Quality) -> Self {
        Self { x0: x0 as f64, y0: y0 as f64, cols: w * q.across, rows: h * q.down, q }
    }

    /// How far the points of a row are from the start of their cell, as a part of it.
    fn shift(&self, row: usize) -> f64 {
        // Symmetric sample centers keep repeated transparent layers aligned
        // with the four texels per pixel used for their blended colors.
        if self.q.down == 4 && self.q.across == 4 {
            return 0.5;
        }
        // An odd step visits every position when `down` is a power of two.
        let step = [1, 1, 1, 3, 3, 3, 3, 3][self.q.down.ilog2().min(7) as usize];
        ((row * step % self.q.down) as f64 + 0.5) / self.q.down as f64
    }

    fn y(&self, row: usize) -> f64 {
        self.y0 + (row as f64 + 0.5) / self.q.down as f64
    }

    fn x(&self, row: usize, col: usize) -> f64 {
        self.x0 + (col as f64 + self.shift(row)) / self.q.across as f64
    }

    /// The first sample of a row at or right of `x`.
    fn first(&self, row: usize, x: f64) -> usize {
        ((x - self.x0) * self.q.across as f64 - self.shift(row)).ceil().clamp(0.0, self.cols as f64) as usize
    }

    fn row_at(&self, y: f64) -> usize {
        ((y - self.y0) * self.q.down as f64 - 0.5).ceil().clamp(0.0, self.rows as f64) as usize
    }

    fn centre(&self) -> (f64, f64) {
        (self.x0 + (self.cols / self.q.across) as f64 / 2.0, self.y0 + (self.rows / self.q.down) as f64 / 2.0)
    }

    fn rect(&self) -> Rect {
        Rect::new(self.x0, self.y0, self.x0 + (self.cols / self.q.across) as f64, self.y0 + (self.rows / self.q.down) as f64)
    }
}

/// Where drawing may happen: one interval per sample row and, for other than convex clips, a mask.
#[derive(Clone)]
struct Clip {
    top: usize,
    spans: Vec<(u32, u32)>,
    mask: Option<Arc<Vec<bool>>>,
}

impl Clip {
    fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.0 >= s.1)
    }
}

/// The graphics state an object is drawn with.
#[derive(Clone)]
struct Resolved {
    fill: f32,
    stroke: f32,
    blend: Blend,
    mask: Option<Arc<Vec<f32>>>,
}

impl Resolved {
    const PLAIN: Self = Self { fill: 1.0, stroke: 1.0, blend: Blend::Normal, mask: None };

    fn is_plain(&self) -> bool {
        self.fill == 1.0 && self.stroke == 1.0 && self.blend == Blend::Normal && self.mask.is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Form(usize, usize),
    Item(usize, usize, usize),
    /// Tint included: only its colour changes, but few patterns are used with many.
    Cell(usize, [u32; 3], usize),
}

struct Shared<'a> {
    scene: &'a Scene,
    limit: Stored,
    /// Texels per pixel of the page where nothing blends: as many as there are samples to read them.
    texels: f64,
    /// Forms that look the same drawn alone and then pasted: nothing in them mixes with what lies below.
    pure: Vec<bool>,
    stored: Mutex<HashMap<Key, Arc<OnceLock<Option<Picture>>>>>,
    failed: AtomicBool,
}

/// Draws into one grid.
struct Artist<'a> {
    s: &'a Shared<'a>,
    grid: Grid,
    /// Pixels of the page per unit of the grid: one on the page, a texel's share in a stored picture.
    pixel: f64,
    budget: usize,
    crossings: Vec<Vec<(f64, i32)>>,
}

type Failed = Option<()>;

impl<'a> Artist<'a> {
    fn new(s: &'a Shared<'a>, grid: Grid, pixel: f64) -> Self {
        Self { s, grid, pixel, budget: BUDGET, crossings: vec![Vec::new(); grid.rows] }
    }

    /// The longer side of a box, in pixels of the page.
    fn size(&self, r: &Rect, m: &Matrix) -> f64 {
        (r.width() * m.a.hypot(m.b)).max(r.height() * m.c.hypot(m.d)) * self.pixel
    }

    fn whole(&self) -> Clip {
        Clip { top: 0, spans: vec![(0, self.grid.cols as u32); self.grid.rows], mask: None }
    }

    fn spend(&mut self) -> Failed {
        self.budget = self.budget.checked_sub(1)?;
        (!self.s.failed.load(Ordering::Relaxed)).then_some(())
    }

    /// The inside of a convex polygon as part of `clip`.
    fn convex(&self, points: &[(f64, f64)], clip: &Clip) -> Clip {
        let (top, bottom) = points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |r, p| (r.0.min(p.1), r.1.max(p.1)));
        let from = self.grid.row_at(top).max(clip.top);
        let to = self.grid.row_at(bottom).min(clip.top + clip.spans.len()).max(from);
        let mut spans = Vec::with_capacity(to - from);
        for row in from..to {
            let y = self.grid.y(row);
            let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
            for (i, p) in points.iter().enumerate() {
                let q = points[(i + 1) % points.len()];
                if (p.1 <= y) != (q.1 <= y) {
                    let x = p.0 + (y - p.1) * (q.0 - p.0) / (q.1 - p.1);
                    (a, b) = (a.min(x), b.max(x));
                }
            }
            let old = clip.spans[row - clip.top];
            spans.push(if a < b { (old.0.max(self.grid.first(row, a) as u32), old.1.min(self.grid.first(row, b) as u32)) } else { (0, 0) });
        }
        Clip { top: from, spans, mask: clip.mask.clone() }
    }

    fn boxed(&self, r: &Rect, m: &Matrix, clip: &Clip) -> Option<Clip> {
        // Often all of the grid is well inside.
        if let Some(back) = m.invert() {
            let margin = 1e-9 * r.x0.abs().max(r.x1.abs()).max(r.y0.abs()).max(r.y1.abs());
            let holds = |(x, y): (f64, f64)| x > r.x0 + margin && x < r.x1 - margin && y > r.y0 + margin && y < r.y1 - margin;
            if self.grid.rect().corners().into_iter().all(|(x, y)| holds(back.apply(x, y))) {
                return Some(clip.clone());
            }
        }
        let points = r.corners().map(|(x, y)| m.apply(x, y));
        if points.iter().all(|p| p.0.abs() < FAR && p.1.abs() < FAR) {
            return Some(self.convex(&points, clip));
        }
        // Too large to place its sides: only usable if none of them comes near.
        let line = Line { points: r.corners().to_vec(), closed: true };
        let inside = self.settled(std::slice::from_ref(&line), Rule::NonZero, m, 0.0)?;
        Some(if inside { clip.clone() } else { Clip { top: clip.top, spans: Vec::new(), mask: None } })
    }

    /// For a shape whose coordinates are too large to scan: whether all of the grid is inside it, or none. `None` if
    /// a side may pass closer than the error of its position.
    fn settled(&self, lines: &[Line], rule: Rule, m: &Matrix, loose: f64) -> Option<bool> {
        let back = m.invert()?;
        let (cx, cy) = self.grid.centre();
        // Measured from the centre of the grid, found in the shape's own space, so that nearby detail keeps its digits.
        let c = back.apply(cx, cy);
        let place = |p: (f64, f64)| {
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            (dx * m.a + dy * m.c, dx * m.b + dy * m.d)
        };
        let r = self.grid.rect();
        let reach = (r.width().hypot(r.height()) / 2.0).max(1.0);
        let mut winding = 0;
        for l in lines {
            for (i, &p) in l.points.iter().enumerate() {
                let (a, b) = (place(p), place(l.points[(i + 1) % l.points.len()]));
                let size = a.0.abs().max(a.1.abs()).max(b.0.abs()).max(b.1.abs());
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let error = size * 1e-14 + loose;
                // Distance from the centre to the side.
                let t = if len > 0.0 { (-(a.0 * (b.0 - a.0) + a.1 * (b.1 - a.1)) / len / len).clamp(0.0, 1.0) } else { 0.0 };
                if (a.0 + t * (b.0 - a.0)).hypot(a.1 + t * (b.1 - a.1)) <= reach + error {
                    return None;
                }
                if (a.1 <= 0.0) != (b.1 <= 0.0) && a.0 - a.1 * (b.0 - a.0) / (b.1 - a.1) < 0.0 {
                    winding += if a.1 <= 0.0 { 1 } else { -1 };
                }
            }
        }
        Some(rule.holds(winding))
    }

    /// Scans a shape and calls `f(row, from, to)` for its runs of samples inside `clip`. Without lines it is everywhere.
    fn scan(&mut self, lines: Option<&[Line]>, rule: Rule, clip: &Clip, mut f: impl FnMut(usize, usize, usize)) {
        let (from, to) = (clip.top, clip.top + clip.spans.len());
        let Some(lines) = lines else {
            clip.spans.iter().enumerate().filter(|(_, s)| s.0 < s.1).for_each(|(i, s)| f(from + i, s.0 as usize, s.1 as usize));
            return;
        };
        for l in lines {
            for (i, &p) in l.points.iter().enumerate() {
                let q = l.points[(i + 1) % l.points.len()];
                let (a, b, dir) = if p.1 <= q.1 { (p, q, 1) } else { (q, p, -1) };
                let (first, last) = (self.grid.row_at(a.1).max(from), self.grid.row_at(b.1).min(to));
                let slope = (b.0 - a.0) / (b.1 - a.1);
                for row in first..last {
                    self.crossings[row].push((a.0 + (self.grid.y(row) - a.1) * slope, dir));
                }
            }
        }
        for row in from..to {
            let cross = &mut self.crossings[row];
            let (lo, hi) = clip.spans[row - from];
            if lo < hi {
                cross.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let (mut winding, mut begin) = (0, 0);
                for &(x, dir) in cross.iter() {
                    let was = rule.holds(winding);
                    winding += dir;
                    match (was, rule.holds(winding)) {
                        (false, true) => begin = self.grid.first(row, x).max(lo as usize),
                        (true, false) => {
                            let end = self.grid.first(row, x).min(hi as usize);
                            if begin < end {
                                f(row, begin, end);
                            }
                        }
                        _ => {}
                    }
                }
            }
            cross.clear();
        }
    }

    /// Calls `f` for the runs of `clip` itself, the mask taken into account.
    fn runs(clip: &Clip, cols: usize, mut f: impl FnMut(usize, usize, usize)) {
        for (i, &(a, b)) in clip.spans.iter().enumerate().filter(|(_, s)| s.0 < s.1) {
            masked(clip.mask.as_deref(), cols, clip.top + i, a as usize, b as usize, &mut f);
        }
    }

    /// Reads a stored picture for the samples of `clip`; `to` maps the grid to it, 0 to 1 across. Around it, it
    /// repeats (`wrap`) or its border goes on. Samples where there is nothing may be left out.
    fn texture(&self, clip: &Clip, level: &(usize, Vec<Rgba>), to: &Matrix, wrap: bool, mut lay: impl FnMut(Rgba, usize)) {
        let (side, texels) = level;
        let (cols, grid) = (self.grid.cols, self.grid);
        // In parts of 2^32 texels.
        const ONE: f64 = 4294967296.0;
        let scale = *side as f64;
        let (du, dv) = (to.a / grid.q.across as f64 * scale, to.b / grid.q.across as f64 * scale);
        // Where many texels share a pixel, and many samples read them, the nearest one will do.
        let fine = grid.q.down >= MANY && du.hypot(dv) * grid.q.across as f64 >= MANY as f64;
        let (n, last) = (*side, *side as i64 - 1);
        let back = if fine { 0.0 } else { 0.5 };
        let start = |v: f64| (((if wrap { v.rem_euclid(1.0) } else { v.clamp(-1e4, 1e4) }) * scale - back) * ONE) as i64;
        // Everywhere on the picture a step is less than its side, unless hardly anything of it shows.
        let step = |v: f64| if wrap { (v % scale * ONE) as i64 } else { (v.clamp(-1e5, 1e5) * ONE) as i64 };
        let (du, dv) = (step(du), step(dv));
        let put = |i: i64| if wrap { i & last } else { i.clamp(0, last) } as usize;
        Self::runs(clip, cols, |row, a, b| {
            let (u, v) = to.apply(grid.x(row, a), grid.y(row));
            let (mut u, mut v) = (start(u), start(v));
            for p in row * cols + a..row * cols + b {
                let (x, y) = (u >> 32, v >> 32);
                if fine {
                    lay(texels[put(y) * n + put(x)], p);
                } else {
                    // Around its box the border of a picture goes on: the clip cuts exactly there, and fading out before
                    // it would let the page show between neighbours.
                    let (x0, x1, y0, y1) = (put(x), put(x + 1), put(y) * n, put(y + 1) * n);
                    let four = [texels[y0 + x0], texels[y0 + x1], texels[y1 + x0], texels[y1 + x1]];
                    if four.iter().any(|c| c[3] > 0.0) {
                        let part = |v: i64| (v as u32 >> 8) as f32 / 16777216.0;
                        let (fx, fy) = (part(u), part(v));
                        let (wa, wb, wc, wd) = ((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy);
                        lay(std::array::from_fn(|k| four[0][k] * wa + four[1][k] * wb + four[2][k] * wc + four[3][k] * wd), p);
                    }
                }
                u = u.wrapping_add(du);
                v = v.wrapping_add(dv);
            }
        });
    }

    /// The flattened outline of a shape (its strokes included) on the grid, or whether it fills all or nothing.
    fn outline(&mut self, path: &[Segment], pen: Option<&Stroke>, rule: Rule, m: &Matrix) -> Option<Result<(Vec<Line>, Rule), bool>> {
        let (stretch, _) = m.stretch();
        let mut bounds = Bounds::NONE;
        for s in path {
            match s {
                Segment::Move(p) | Segment::Line(p) => bounds.add(*p),
                Segment::Curve(a, b, c) => [a, b, c].into_iter().for_each(|p| bounds.add(*p)),
                Segment::Close => {}
            }
        }
        let reach = bounds.0.iter().fold(0.0f64, |r, v| r.max(v.abs()));
        let extent = reach * stretch;
        let tolerance = 0.05 / self.grid.q.down as f64;
        // Nowhere near the grid: known without looking at the curves.
        let mut near = None;
        if let Some(back) = m.invert() {
            let mut grid = Bounds::NONE;
            self.grid.rect().corners().into_iter().for_each(|(x, y)| grid.add(back.apply(x, y)));
            let margin = pen.map_or(0.0, |p| p.width * p.miter.max(2.0)) + (reach + grid.0.iter().fold(0.0f64, |r, v| r.max(v.abs()))) * 1e-12;
            if grid.apart(&bounds, margin) {
                return Some(Err(false));
            }
            let [x0, y0, x1, y1] = grid.0;
            let margin = margin + 2.0 * tolerance / stretch;
            near = Some(Rect::new(x0 - margin, y0 - margin, x1 + margin, y1 + margin));
        }
        let near = near.as_ref();
        if extent < FAR {
            if let Some(pen) = pen {
                // Stroked in its own space, where the pen is round.
                let lines = flatten_near(path, &Matrix::IDENTITY, tolerance / stretch, near)?;
                let mut out = stroke(&lines, pen, tolerance / stretch);
                for p in out.iter_mut().flat_map(|l| &mut l.points) {
                    *p = m.apply(p.0, p.1);
                }
                return Some(Ok((out, Rule::NonZero)));
            }
            let r = self.grid.rect();
            let lines = flatten_near(path, m, tolerance, Some(&Rect::new(r.x0 - 1.0, r.y0 - 1.0, r.x1 + 1.0, r.y1 + 1.0)))?;
            // A large simple shape often has no side here.
            let simple = extent > 4.0 * r.width() && lines.iter().map(|l| l.points.len()).sum::<usize>() < 64;
            return Some(match simple.then(|| self.settled(&lines, rule, &Matrix::IDENTITY, 2.0 * tolerance)).flatten() {
                Some(all) => Err(all),
                None => Ok((lines, rule)),
            });
        }
        let lines = flatten_near(path, &Matrix::IDENTITY, tolerance / stretch, near)?;
        let (lines, rule) = match pen {
            Some(pen) => (stroke(&lines, pen, tolerance / stretch), Rule::NonZero),
            None => (lines, rule),
        };
        self.settled(&lines, rule, m, 2.0 * tolerance).map(Err)
    }

    fn clipped(&mut self, path: &[Segment], rule: Rule, m: &Matrix, clip: &Clip) -> Option<Clip> {
        let (lines, rule) = match self.outline(path, None, rule, m)? {
            Ok(l) => l,
            Err(true) => return Some(clip.clone()),
            Err(false) => return Some(Clip { top: clip.top, spans: Vec::new(), mask: None }),
        };
        let cols = self.grid.cols;
        let mut mask = vec![false; cols * self.grid.rows];
        let mut spans = vec![(u32::MAX, 0u32); clip.spans.len()];
        let old = clip.mask.clone();
        self.scan(Some(&lines), rule, clip, |row, a, b| {
            masked(old.as_deref(), cols, row, a, b, &mut |row, a, b| {
                mask[row * cols + a..row * cols + b].fill(true);
                let s = &mut spans[row - clip.top];
                *s = (s.0.min(a as u32), s.1.max(b as u32));
            });
        });
        Some(Clip { top: clip.top, spans: spans.into_iter().map(|s| if s.0 < s.1 { s } else { (0, 0) }).collect(), mask: Some(Arc::new(mask)) })
    }

    fn resolve(&mut self, own: &State, from: &Resolved, ctm: &Matrix, clip: &Clip, depth: usize) -> Option<Resolved> {
        let mask = match &own.mask {
            None => from.mask.clone(),
            Some(None) => None,
            Some(Some(m)) => Some(Arc::new(self.soft_mask(m, ctm, clip, depth)?)),
        };
        Some(Resolved {
            fill: own.fill_alpha.unwrap_or(from.fill),
            stroke: own.stroke_alpha.unwrap_or(from.stroke),
            blend: own.blend.unwrap_or(from.blend),
            mask,
        })
    }

    fn soft_mask(&mut self, m: &SoftMask, ctm: &Matrix, clip: &Clip, depth: usize) -> Option<Vec<f32>> {
        let mut layer = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.place(&mut layer, m.form, &m.matrix.then(ctm), &Resolved::PLAIN, clip, depth)?;
        // Over black, a premultiplied colour is the colour itself.
        Some(layer.iter().map(|c| if m.luminosity { lum([c[0], c[1], c[2]]) } else { c[3] }).collect())
    }

    /// Draws the objects of a form on `layer`, each with the state it inherits.
    fn form(&mut self, layer: &mut [Rgba], id: usize, ctm: &Matrix, state: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let scene = self.s.scene;
        let form = &scene.forms[id];
        let clip = self.boxed(&form.bbox, ctm, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        let small = self.size(&form.bbox, ctm) <= self.s.limit.form;
        (0..form.items.len()).try_for_each(|i| self.item(layer, id, i, ctm, state, &clip, small, depth))
    }

    #[allow(clippy::too_many_arguments)]
    fn item(&mut self, layer: &mut [Rgba], form: usize, i: usize, ctm: &Matrix, from: &Resolved, clip: &Clip, small: bool, depth: usize) -> Failed {
        self.spend()?;
        let scene = self.s.scene;
        let item = &scene.forms[form].items[i];
        let state = self.resolve(&item.state, from, ctm, clip, depth)?;
        let m = item.matrix.then(ctm);
        // A detailed shape that is used small, or one lost inside a pixel, comes from its own stored picture.
        if let Kind::Shape { path, stroke, .. } = &item.kind
            && small
            && item.state.mask.is_none()
            && let detailed = path.len() + item.clips.iter().map(|c| c.0.len()).sum::<usize>() >= 32
            && (detailed || !state.is_plain() && self.size(&scene.forms[form].bbox, ctm) <= 1.0)
        {
            let alpha = if stroke.is_some() { state.stroke } else { state.fill };
            return self.paste(layer, Key::Item(form, i, 0), &scene.forms[form].bbox, ctm, alpha, &state, clip, depth);
        }
        let mut own;
        let mut clip = clip;
        for (path, rule) in &item.clips {
            own = self.clipped(path, *rule, ctm, clip)?;
            clip = &own;
        }
        if clip.is_empty() {
            return Some(());
        }
        match &item.kind {
            Kind::Form(child) => self.place(layer, *child, &m, &state, clip, depth),
            Kind::Shape { path, rule, stroke, paint } => {
                let alpha = if stroke.is_some() { state.stroke } else { state.fill };
                let (lines, rule) = match self.outline(path, stroke.as_ref(), *rule, &m)? {
                    Ok((lines, rule)) => (Some(lines), rule),
                    Err(false) => return Some(()),
                    Err(true) => (None, Rule::NonZero),
                };
                self.paint(layer, lines.as_deref(), rule, paint, &m, ctm, alpha, &state, clip, depth)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, layer: &mut [Rgba], lines: Option<&[Line]>, rule: Rule, paint: &Paint, m: &Matrix, ctm: &Matrix, alpha: f32, state: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let cols = self.grid.cols;
        let mask = clip.mask.clone();
        match paint {
            Paint::Solid(c) => {
                let c = [c[0] * alpha, c[1] * alpha, c[2] * alpha, alpha];
                let opaque = alpha == 1.0 && state.blend == Blend::Normal && state.mask.is_none();
                self.scan(lines, rule, clip, |row, a, b| {
                    masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| {
                        let run = row * cols + a..row * cols + b;
                        if opaque {
                            layer[run].fill(c);
                        } else {
                            run.for_each(|p| layer[p] = state.blend.over(layer[p], fade(c, state, p)));
                        }
                    });
                });
                Some(())
            }
            Paint::Shading(shading, matrix) => {
                let back = shading.matrix().then(&matrix.map_or(*m, |p| p.then(ctm))).invert()?;
                let mut points = Vec::new();
                let mut at = Vec::new();
                let grid = self.grid;
                let mut lay = |p: usize, c: [f32; 3]| layer[p] = state.blend.over(layer[p], fade([c[0] * alpha, c[1] * alpha, c[2] * alpha, alpha], state, p));
                let mut coarse = None;
                self.scan(lines, rule, clip, |row, a, b| {
                    masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| {
                        let mut from = a;
                        if let Some(coarse) = coarse.get_or_insert_with(|| Coarse::new(shading, &back, &grid, clip)) {
                            while from < b {
                                let end = b.min((from / CELL + 1) * CELL);
                                if !coarse.row(row, from, end, |col, c| lay(row * cols + col, c)) {
                                    points.extend((from..end).map(|col| back.apply(grid.x(row, col), grid.y(row))));
                                    at.extend(row * cols + from..row * cols + end);
                                }
                                from = end;
                            }
                        } else {
                            points.extend((a..b).map(|col| back.apply(grid.x(row, col), grid.y(row))));
                            at.extend(row * cols + a..row * cols + b);
                        }
                    });
                });
                if points.is_empty() {
                    return Some(());
                }
                let (out, inside) = colors(shading, &points)?;
                at.iter().zip(&out).zip(&inside).filter(|(_, on)| **on).for_each(|((&p, c), _)| lay(p, *c));
                Some(())
            }
            Paint::Pattern(id, tint) => {
                let pattern = &self.s.scene.patterns[*id];
                let to_grid = pattern.matrix.then(ctm);
                let mut inner = Clip { top: clip.top, spans: vec![(0, 0); clip.spans.len()], mask: None };
                // The shape becomes the clip: one interval a row, or a mask if some row has more.
                let mut runs = Vec::new();
                self.scan(lines, rule, clip, |row, a, b| masked(mask.as_deref(), cols, row, a, b, &mut |row, a, b| runs.push((row, a, b))));
                let single = runs.windows(2).all(|w| w[0].0 != w[1].0);
                let mut all = if single { Vec::new() } else { vec![false; cols * self.grid.rows] };
                for &(row, a, b) in &runs {
                    let s = &mut inner.spans[row - clip.top];
                    *s = if s.0 < s.1 { (s.0.min(a as u32), s.1.max(b as u32)) } else { (a as u32, b as u32) };
                    if !single {
                        all[row * cols + a..row * cols + b].fill(true);
                    }
                }
                if !single {
                    inner.mask = Some(Arc::new(all));
                }
                if runs.is_empty() {
                    return Some(());
                }
                let direct = alpha == 1.0 && state.is_plain() && self.s.pure[pattern.cell];
                if direct {
                    return self.cells(layer, *id, *tint, &to_grid, &inner, depth);
                }
                let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
                self.cells(&mut own, *id, *tint, &to_grid, &inner, depth)?;
                Self::runs(&inner, cols, |row, a, b| {
                    for p in row * cols + a..row * cols + b {
                        let c = own[p].map(|v| v * alpha);
                        layer[p] = state.blend.over(layer[p], fade(c, state, p));
                    }
                });
                Some(())
            }
        }
    }

    /// Fills `clip` with a pattern.
    fn cells(&mut self, layer: &mut [Rgba], id: usize, tint: [f32; 3], m: &Matrix, clip: &Clip, depth: usize) -> Failed {
        let pattern = &self.s.scene.patterns[id];
        let cell = &self.s.scene.forms[pattern.cell];
        let step = (pattern.step.0.abs(), pattern.step.1.abs());
        let long = self.size(&Rect::new(0.0, 0.0, step.0, step.1), m);
        let back = m.invert()?;
        let origin = (cell.bbox.x0, cell.bbox.y0);
        if long <= self.s.limit.cell {
            let texels = long * self.s.texels;
            let key = if pattern.coloured { [0; 3] } else { tint.map(f32::to_bits) };
            let stored = self.s.picture(Key::Cell(id, key, side(texels, MIN_CELL)), depth)?;
            let picture = stored.get()?.as_ref()?;
            let level = picture.level(texels);
            let to = back.then(&Matrix::translate(-origin.0, -origin.1)).then(&Matrix::scale(1.0 / step.0, 1.0 / step.1));
            self.texture(clip, level, &to, true, |c, p| layer[p] = if c[3] == 1.0 { c } else { Blend::Normal.over(layer[p], c) });
            return Some(());
        }
        // The cells whose box meets the visible part.
        let mut seen = Rect { x0: f64::INFINITY, y0: f64::INFINITY, x1: f64::NEG_INFINITY, y1: f64::NEG_INFINITY };
        for (i, &(a, b)) in clip.spans.iter().enumerate().filter(|(_, s)| s.0 < s.1) {
            let row = clip.top + i;
            for col in [a as usize, b as usize - 1] {
                let (x, y) = back.apply(self.grid.x(row, col), self.grid.y(row));
                seen = Rect { x0: seen.x0.min(x), y0: seen.y0.min(y), x1: seen.x1.max(x), y1: seen.y1.max(y) };
            }
        }
        let range = |lo: f64, hi: f64, b0: f64, b1: f64, step: f64| (((lo - b1) / step).ceil() as i64, ((hi - b0) / step).floor() as i64);
        let (i0, i1) = range(seen.x0, seen.x1, cell.bbox.x0, cell.bbox.x1, step.0);
        let (j0, j1) = range(seen.y0, seen.y1, cell.bbox.y0, cell.bbox.y1, step.1);
        if (i1 - i0) as f64 * (j1 - j0) as f64 > BUDGET as f64 {
            return None;
        }
        for j in j0..=j1 {
            for i in i0..=i1 {
                self.spend()?;
                let at = if (i, j) == (0, 0) { *m } else { Matrix::translate(i as f64 * step.0, j as f64 * step.1).then(m) };
                self.cell(layer, id, tint, &at, clip, depth)?;
            }
        }
        Some(())
    }

    /// One cell of a pattern in place.
    fn cell(&mut self, layer: &mut [Rgba], id: usize, tint: [f32; 3], at: &Matrix, clip: &Clip, depth: usize) -> Failed {
        let pattern = &self.s.scene.patterns[id];
        let cell = pattern.cell;
        if pattern.coloured {
            return if self.s.pure[cell] { self.form(layer, cell, at, &Resolved::PLAIN, clip, depth + 1) } else { self.group(layer, cell, at, &Resolved::PLAIN, clip, depth) };
        }
        // An uncoloured cell is a stencil: its own colours do not count, only what it covers.
        let clip = self.boxed(&self.s.scene.forms[cell].bbox, at, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.form(&mut own, cell, at, &Resolved::PLAIN, &clip, depth + 1)?;
        Self::runs(&clip, self.grid.cols, |row, a, b| {
            for p in row * self.grid.cols + a..row * self.grid.cols + b {
                let k = own[p][3];
                layer[p] = Blend::Normal.over(layer[p], [tint[0] * k, tint[1] * k, tint[2] * k, k]);
            }
        });
        Some(())
    }

    /// Draws a form used by an object: in place, as a group, or from its stored picture.
    fn place(&mut self, layer: &mut [Rgba], child: usize, m: &Matrix, state: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let scene = self.s.scene;
        let form = &scene.forms[child];
        let alone = state.is_plain() && self.s.pure[child];
        if form.group.is_none() && !alone {
            return self.form(layer, child, m, state, clip, depth + 1);
        }
        let clip = &self.boxed(&form.bbox, m, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        // Blended groups use fewer texels per pixel than fine patterns.
        // Reuse larger groups too when the stored picture stays within 1024².
        let limit = if !self.s.pure[child] { self.s.limit.form * 2.0 } else { self.s.limit.form };
        if self.size(&form.bbox, m) <= limit && !form.bbox.is_empty() {
            return self.paste(layer, Key::Form(child, 0), &form.bbox, m, state.fill, state, clip, depth);
        }
        if alone {
            return self.form(layer, child, m, state, clip, depth + 1);
        }
        self.group(layer, child, m, state, clip, depth)
    }

    /// Draws a form by itself and lays the result over `layer`.
    fn group(&mut self, layer: &mut [Rgba], child: usize, m: &Matrix, state: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.form(&mut own, child, m, &Resolved::PLAIN, clip, depth + 1)?;
        let cols = self.grid.cols;
        Self::runs(clip, cols, |row, a, b| {
            for p in row * cols + a..row * cols + b {
                if own[p][3] > 0.0 {
                    layer[p] = state.blend.over(layer[p], fade(own[p].map(|v| v * state.fill), state, p));
                }
            }
        });
        Some(())
    }

    /// Lays the stored picture of the box `area` over `layer`. The key's size is filled in here.
    #[allow(clippy::too_many_arguments)]
    fn paste(&mut self, layer: &mut [Rgba], key: Key, area: &Rect, m: &Matrix, alpha: f32, state: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let texels = self.size(area, m) * self.s.density(key);
        let key = match key {
            Key::Form(f, _) => Key::Form(f, side(texels, MIN_SIDE)),
            Key::Item(f, i, _) => Key::Item(f, i, side(texels, MIN_SIDE)),
            k => k,
        };
        let stored = self.s.picture(key, depth)?;
        let level = stored.get()?.as_ref()?.level(texels);
        let back = m.invert()?;
        let to = back.then(&Matrix::translate(-area.x0, -area.y0)).then(&Matrix::scale(1.0 / area.width(), 1.0 / area.height()));
        self.texture(clip, level, &to, false, |c, p| {
            if c[3] > 0.0 {
                layer[p] = state.blend.over(layer[p], fade(c.map(|v| v * alpha), state, p));
            }
        });
        Some(())
    }
}

/// The least box around some points: left, top, right, bottom.
struct Bounds([f64; 4]);

impl Bounds {
    const NONE: Self = Self([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY]);

    fn add(&mut self, (x, y): (f64, f64)) {
        let Self([x0, y0, x1, y1]) = self;
        (*x0, *y0, *x1, *y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }

    fn apart(&self, other: &Self, margin: f64) -> bool {
        let (Self([ax, ay, bx, by]), Self([cx, cy, dx, dy])) = (self, other);
        *ax > dx + margin || *ay > dy + margin || *bx < cx - margin || *by < cy - margin
    }
}

/// Colors of a shading as RGB, and which points it paints.
fn colors(shading: &Shading, points: &[(f64, f64)]) -> Option<(Vec<[f32; 3]>, Vec<bool>)> {
    let n = shading.function.outputs();
    let (mut out, mut inside) = (vec![Vec::new(); n], Vec::new());
    shading.colours(points, &mut out, &mut inside)?;
    let rgb = |i: usize| {
        let v = |k: usize| out[k][i].clamp(0.0, 1.0) as f32;
        match n {
            1 => Some([v(0); 3]),
            3 => Some([v(0), v(1), v(2)]),
            4 => Some([0, 1, 2].map(|k| (1.0 - v(k)) * (1.0 - v(3)))),
            _ => None,
        }
    };
    Some(((0..points.len()).map(rgb).collect::<Option<_>>()?, inside))
}

/// Samples across and down the squares of [`Coarse`].
const CELL: usize = 8;

/// A shading that changes slowly: exact in the corners of squares of samples, and in between where the middle shows that
/// nothing happens there.
struct Coarse {
    top: usize,
    across: usize,
    corners: Vec<[f32; 3]>,
    smooth: Vec<bool>,
}

impl Coarse {
    fn new(shading: &Shading, back: &Matrix, grid: &Grid, clip: &Clip) -> Option<Self> {
        if !shading.is_plain() || clip.spans.len() * grid.cols < 16 * CELL * CELL {
            return None;
        }
        let top = clip.top / CELL;
        let (across, down) = (grid.cols.div_ceil(CELL), (clip.top + clip.spans.len()).div_ceil(CELL) - top);
        // Corners lie between samples, so that a square holds those that belong to it.
        let place = |i: f64, j: f64| {
            let (x, y) = (i * CELL as f64 / grid.q.across as f64, (top as f64 + j) * CELL as f64 / grid.q.down as f64);
            back.apply(grid.x0 + x, grid.y0 + y)
        };
        let mut points = Vec::with_capacity((across + 1) * (down + 1) + across * down);
        (0..=down).for_each(|j| points.extend((0..=across).map(|i| place(i as f64, j as f64))));
        let middles = points.len();
        (0..down).for_each(|j| points.extend((0..across).map(|i| place(i as f64 + 0.5, j as f64 + 0.5))));
        let (mut corners, inside) = colors(shading, &points)?;
        let smooth = (0..across * down)
            .map(|c| {
                let i = c / across * (across + 1) + c % across;
                let four = [i, i + 1, i + across + 1, i + across + 2];
                inside[middles + c]
                    && four.iter().all(|&i| inside[i])
                    && (0..3).all(|k| (four.iter().map(|&i| corners[i][k]).sum::<f32>() / 4.0 - corners[middles + c][k]).abs() < 1.0 / 1024.0)
            })
            .collect();
        corners.truncate(middles);
        Some(Self { top, across, corners, smooth })
    }

    /// Calls `f` for some samples of one square. Does nothing if it is not smooth.
    #[inline]
    fn row(&self, row: usize, from: usize, to: usize, mut f: impl FnMut(usize, [f32; 3])) -> bool {
        let (i, j) = (from / CELL, row / CELL - self.top);
        if !self.smooth[j * self.across + i] {
            return false;
        }
        let at = j * (self.across + 1) + i;
        let four = [at, at + 1, at + self.across + 1, at + self.across + 2].map(|i| self.corners[i]);
        let v = ((row % CELL) as f32 + 0.5) / CELL as f32;
        let ends: [[f32; 3]; 2] = [0, 1].map(|i| std::array::from_fn(|k| four[i][k] + (four[i + 2][k] - four[i][k]) * v));
        for col in from..to {
            let u = ((col % CELL) as f32 + 0.5) / CELL as f32;
            f(col, std::array::from_fn(|k| ends[0][k] + (ends[1][k] - ends[0][k]) * u));
        }
        true
    }
}

/// Coordinates up to here are placed to a thousandth of a pixel or better.
const FAR: f64 = 1e10;

/// Splits a run where the mask is off.
fn masked(mask: Option<&Vec<bool>>, cols: usize, row: usize, a: usize, b: usize, f: &mut impl FnMut(usize, usize, usize)) {
    let Some(mask) = mask else { return f(row, a, b) };
    let line = &mask[row * cols..][..cols];
    let mut at = a;
    while at < b {
        if line[at] {
            let end = (at..b).find(|&i| !line[i]).unwrap_or(b);
            f(row, at, end);
            at = end;
        } else {
            at += 1;
        }
    }
}

#[inline]
fn fade(c: Rgba, state: &Resolved, p: usize) -> Rgba {
    state.mask.as_ref().map_or(c, |m| c.map(|v| v * m[p]))
}

/// Texels a side of the picture for an object that shows this many: a power of two.
fn side(texels: f64, least: usize) -> usize {
    ((texels - CLOSE).ceil() as usize).next_power_of_two().max(least)
}

impl Shared<'_> {
    fn density(&self, key: Key) -> f64 {
        match key {
            Key::Form(f, _) if self.pure[f] => self.texels,
            Key::Cell(..) => self.texels,
            _ => BLEND_TEXELS,
        }
    }

    fn picture(&self, key: Key, depth: usize) -> Option<Arc<OnceLock<Option<Picture>>>> {
        if depth > 2 * MAX_DEPTH {
            return None;
        }
        let slot = Arc::clone(self.stored.lock().ok()?.entry(key).or_default());
        // Objects never contain themselves (checked first), so waiting for another thread's picture cannot deadlock.
        slot.get_or_init(|| self.draw(key, depth + 1));
        Some(slot)
    }

    fn draw(&self, key: Key, depth: usize) -> Option<Picture> {
        let scene = self.scene;
        let (area, side) = match key {
            Key::Form(f, side) | Key::Item(f, _, side) => (scene.forms[f].bbox, side),
            Key::Cell(p, _, side) => {
                let (b, s) = (&scene.forms[scene.patterns[p].cell].bbox, scene.patterns[p].step);
                (Rect::new(b.x0, b.y0, b.x0 + s.0.abs(), b.y0 + s.1.abs()), side)
            }
        };
        let least = if matches!(key, Key::Cell(..)) { MIN_CELL } else { MIN_SIDE };
        let q = Quality { across: 2, down: if side > least { 2 } else { 4 } };
        // The colors of a shading may change much faster than its outline.
        let n = SHAPE / side;
        let q = if matches!(key, Key::Item(..)) && n > 2 { Quality { across: n, down: n } } else { q };
        let to = Matrix::translate(-area.x0, -area.y0).then(&Matrix::scale(side as f64 / area.width(), side as f64 / area.height()));
        // Other threads that need this picture wait for it, so it is drawn by as many as there are.
        let bands = par::map(side.div_ceil(TILE), |band| {
            let top = band * TILE;
            let grid = Grid::new(0, top, side, TILE.min(side - top), q);
            let mut a = Artist::new(self, grid, 1.0 / self.density(key));
            let mut layer = vec![[0.0; 4]; grid.cols * grid.rows];
            let whole = a.whole();
            match key {
                Key::Form(f, _) => a.form(&mut layer, f, &to, &Resolved::PLAIN, &whole, depth)?,
                Key::Item(f, i, _) => {
                    let clip = a.boxed(&scene.forms[f].bbox, &to, &whole)?;
                    let plain = Resolved { mask: None, ..Resolved::PLAIN };
                    a.alone(&mut layer, f, i, &to, &plain, &clip, depth)?;
                }
                Key::Cell(p, tint, _) => {
                    // One period, with every neighbour that reaches into it.
                    let pattern = &scene.patterns[p];
                    let (b, s) = (scene.forms[pattern.cell].bbox, (pattern.step.0.abs(), pattern.step.1.abs()));
                    let over = |size: f64, step: f64| (size / step - 1e-9).ceil() as i64 - 1;
                    let (nx, ny) = (over(b.width(), s.0).max(0), over(b.height(), s.1).max(0));
                    if nx.saturating_mul(ny) > 4096 {
                        return None;
                    }
                    for j in -ny..=0 {
                        for i in -nx..=0 {
                            let at = Matrix::translate(i as f64 * s.0, j as f64 * s.1).then(&to);
                            a.cell(&mut layer, p, tint.map(f32::from_bits), &at, &whole, depth)?;
                        }
                    }
                }
            }
            let mut texels = Vec::with_capacity(side * TILE);
            average(&layer, &grid, |c| texels.push(c));
            Some(texels)
        });
        Some(Picture::new(side, bands.into_iter().collect::<Option<Vec<_>>>()?.concat()))
    }
}

impl Artist<'_> {
    /// One shape without the state it is used with.
    #[allow(clippy::too_many_arguments)]
    fn alone(&mut self, layer: &mut [Rgba], form: usize, i: usize, ctm: &Matrix, plain: &Resolved, clip: &Clip, depth: usize) -> Failed {
        let scene = self.s.scene;
        let item = &scene.forms[form].items[i];
        let mut own;
        let mut clip = clip;
        for (path, rule) in &item.clips {
            own = self.clipped(path, *rule, ctm, clip)?;
            clip = &own;
        }
        let Kind::Shape { path, rule, stroke, paint } = &item.kind else { return None };
        let m = item.matrix.then(ctm);
        let (lines, rule) = match self.outline(path, stroke.as_ref(), *rule, &m)? {
            Ok((lines, rule)) => (Some(lines), rule),
            Err(true) => (None, Rule::NonZero),
            Err(false) => return Some(()),
        };
        self.paint(layer, lines.as_deref(), rule, paint, &m, ctm, 1.0, plain, clip, depth)
    }
}

/// Averages the samples of each pixel, in reading order.
fn average(layer: &[Rgba], grid: &Grid, mut f: impl FnMut(Rgba)) {
    let Quality { across, down } = grid.q;
    let k = 1.0 / (across * down) as f32;
    for y in 0..grid.rows / down {
        for x in 0..grid.cols / across {
            // Four sums, so that none has to wait for the one before.
            let mut sums = [[0.0f32; 4]; 4];
            let add = |sum: &mut Rgba, c: &Rgba| *sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2], sum[3] + c[3]];
            for row in 0..down {
                let from = (y * down + row) * grid.cols + x * across;
                let (fours, rest) = layer[from..from + across].as_chunks::<4>();
                for four in fours {
                    sums.iter_mut().zip(four).for_each(|(sum, c)| add(sum, c));
                }
                sums.iter_mut().zip(rest).for_each(|(sum, c)| add(sum, c));
            }
            let [mut sum, others @ ..] = sums;
            others.iter().for_each(|other| add(&mut sum, other));
            f(sum.map(|v| v * k));
        }
    }
}

/// Checks what the drawing relies on: numbers that exist, no object inside itself, no nesting beyond [`MAX_DEPTH`], no
/// knockout, and no unisolated group that blends with what is below it. Returns which forms are pure.
fn survey(scene: &Scene, root: usize) -> Option<Vec<bool>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        No,
        Open,
        /// Its depth, and whether it is pure.
        Done(usize, bool),
    }
    fn visit(scene: &Scene, id: usize, seen: &mut [Seen], level: usize) -> Option<(usize, bool)> {
        match *seen.get(id)? {
            Seen::Open => return None,
            Seen::Done(d, p) => return Some((d, p)),
            Seen::No => {}
        }
        let form = &scene.forms[id];
        if level > MAX_DEPTH || form.group.is_some_and(|g| g.knockout && form.items.len() > 1) || ![form.bbox.x0, form.bbox.y0, form.bbox.x1, form.bbox.y1].iter().all(|v| v.is_finite()) {
            return None;
        }
        seen[id] = Seen::Open;
        let (mut depth, mut pure) = (0, true);
        let mut inside = |id: usize, seen: &mut [Seen]| {
            let (d, p) = visit(scene, id, seen, level + 1)?;
            depth = depth.max(d + 1);
            Some(p)
        };
        for item in &form.items {
            if !item.matrix.is_finite() {
                return None;
            }
            pure &= item.state.blend.is_none_or(|b| b == Blend::Normal);
            if let Some(Some(m)) = &item.state.mask {
                inside(m.form, seen)?;
            }
            match &item.kind {
                Kind::Form(c) => {
                    let p = inside(*c, seen)?;
                    pure &= p || scene.forms.get(*c)?.group.is_some();
                }
                Kind::Shape { paint: Paint::Pattern(p, _), .. } => {
                    let p = scene.patterns.get(*p)?;
                    if !(p.matrix.invert().is_some() && p.step.0 != 0.0 && p.step.1 != 0.0 && p.step.0.is_finite() && p.step.1.is_finite()) || scene.forms.get(p.cell)?.bbox.is_empty() {
                        return None;
                    }
                    inside(p.cell, seen)?;
                }
                Kind::Shape { paint: Paint::Shading(s, m), .. } => {
                    if !s.is_valid() || !matches!(s.function.outputs(), 1 | 3 | 4) || m.is_some_and(|m| !m.is_finite()) {
                        return None;
                    }
                }
                Kind::Shape { .. } => {}
            }
        }
        if form.group.is_some_and(|g| !g.isolated) && !pure {
            return None;
        }
        seen[id] = Seen::Done(depth, pure);
        (depth <= MAX_DEPTH).then_some((depth, pure))
    }
    let mut seen = vec![Seen::No; scene.forms.len()];
    visit(scene, root, &mut seen, 0)?;
    Some(seen.iter().map(|s| matches!(s, Seen::Done(_, true))).collect())
}

/// Whether nothing in `root` blends with what is below it, so that [`render`] shows all there is to it. `None` when
/// the scene cannot be drawn at all.
pub fn stands_alone(scene: &Scene, root: usize) -> Option<bool> {
    let pure = survey(scene, root)?[root];
    Some(pure || scene.forms[root].group.is_some_and(|g| g.isolated))
}

/// Draws form `root` on `w x h` pixels as one isolated group; `ctm` maps its space to them. The result is the
/// average of the samples of each pixel, premultiplied. `None` when the scene breaks one of the conditions of
/// `survey`, needs coordinates finer than double precision, or would draw too many objects in one place.
pub fn render(scene: &Scene, root: usize, ctm: &Matrix, w: usize, h: usize, q: Quality) -> Option<Vec<Rgba>> {
    render_with(scene, root, ctm, w, h, q, STORED)
}

/// The same with nothing stored: every path through the scene is followed. For comparison only.
#[doc(hidden)]
pub fn render_in_place(scene: &Scene, root: usize, ctm: &Matrix, w: usize, h: usize, q: Quality) -> Option<Vec<Rgba>> {
    render_with(scene, root, ctm, w, h, q, Stored { form: 0.0, cell: 0.0 })
}

fn render_with(scene: &Scene, root: usize, ctm: &Matrix, w: usize, h: usize, q: Quality, limit: Stored) -> Option<Vec<Rgba>> {
    if !ctm.is_finite() || !q.across.is_power_of_two() || !q.down.is_power_of_two() || w == 0 || h == 0 {
        return None;
    }
    let shared = Shared { scene, limit, texels: q.down as f64, pure: survey(scene, root)?, stored: Mutex::new(HashMap::new()), failed: AtomicBool::new(false) };
    let tile = if q.across * q.down > 64 { FINE_TILE } else { TILE };
    let across = w.div_ceil(tile);
    let tiles = par::map(across * h.div_ceil(tile), |t| {
        let (x, y) = (t % across * tile, t / across * tile);
        let grid = Grid::new(x, y, tile.min(w - x), tile.min(h - y), q);
        let mut a = Artist::new(&shared, grid, 1.0);
        let mut layer = vec![[0.0; 4]; grid.cols * grid.rows];
        let whole = a.whole();
        if a.form(&mut layer, root, ctm, &Resolved::PLAIN, &whole, 0).is_none() {
            shared.failed.store(true, Ordering::Relaxed);
            return None;
        }
        let mut out = Vec::with_capacity(tile * tile);
        average(&layer, &grid, |c| out.push(c));
        Some((grid.cols / q.across, out))
    });
    let mut out = vec![[0.0; 4]; w * h];
    for (t, colours) in tiles.into_iter().enumerate() {
        let (tw, colours) = colours?;
        let (x, y) = (t % across * tile, t / across * tile);
        for (row, line) in colours.chunks(tw).enumerate() {
            out[(y + row) * w + x..][..tw].copy_from_slice(line);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
