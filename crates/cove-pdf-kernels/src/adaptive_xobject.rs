//! Recursive form XObjects and nested tiling patterns (ISO 32000 §8.10, §8.7.3, §11.4).
//!
//! A page is measured at a fixed set of points per pixel, and every point gets the colour the full recursion gives
//! it. What makes that possible is doing each thing once: a group or a pattern cell that shows up small is drawn a
//! single time, into a picture a little finer than it is needed, and every use reads that picture. The work grows
//! with the number of different objects, not with the number of paths through them. What shows up large is drawn
//! in place, from its own coordinates in double precision, tile by tile and only where it is visible.
//!
//! Before drawing, `survey` checks what it relies on: numbers that exist, no object inside itself, no nesting
//! beyond `MAX_DEPTH`, no knockout, and no unisolated group that blends with what is below it. It also tells
//! which forms are pure: those look the same drawn alone and then pasted, as nothing in them mixes with what lies
//! below.

mod artist;
mod coarse;
mod grid;
mod objects;
mod paint;
mod picture;

use crate::blend::{Blend, Rgba, lum};
use crate::geom::{Matrix, Rect};
use crate::par;
use crate::shading::Shading;
use crate::vector::path::{Line, Rule, Segment, Stroke, flatten_near, stroke};
use artist::{Artist, Failed};
use coarse::{CELL, Coarse, colors};
use grid::{Bounds, Clip, Grid, masked};
use objects::Resolved;
use paint::{FAR, fade};
use picture::{Key, MIN_CELL, MIN_SIDE, STORED, Shared, Stored, average, side};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Everything a page refers to, by number. Forms hold patterns' cells as well.
#[derive(Default)]
pub struct Scene {
    pub forms: Vec<Form>,
    pub patterns: Vec<Pattern>,
}

/// - `group`: A transparency group, or `None` for a plain form, whose objects take the caller's state one by one.
pub struct Form {
    pub bbox: Rect,
    pub items: Vec<Item>,
    pub group: Option<Group>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Group {
    pub isolated: bool,
    pub knockout: bool,
}

/// A type 1 pattern. Its cell is a form whose box is the pattern's `/BBox`.
///
/// - `matrix`: To the space of the content the pattern is used in.
/// - `coloured`: Uncoloured cells (`/PaintType 2`) are drawn in the colour given with each use.
pub struct Pattern {
    pub cell: usize,
    pub matrix: Matrix,
    pub step: (f64, f64),
    pub coloured: bool,
}

/// What an object sets itself; the rest comes from its caller.
///
/// - `ink`: The share of its stroke that dashes too small to be seen paint.
#[derive(Clone, Default)]
pub struct State {
    pub fill_alpha: Option<f32>,
    pub stroke_alpha: Option<f32>,
    pub ink: Option<f32>,
    pub blend: Option<Blend>,
    pub mask: Option<Option<SoftMask>>,
}

/// - `matrix`: From the mask's space to that of the content that set it.
/// - `luminosity`: Luminosity over black, or else alpha.
#[derive(Clone)]
pub struct SoftMask {
    pub form: usize,
    pub matrix: Matrix,
    pub luminosity: bool,
}

/// - `clips`: In the space of the containing form.
pub struct Item {
    pub matrix: Matrix,
    pub clips: Vec<(Vec<Segment>, Rule)>,
    pub state: State,
    pub kind: Kind,
}

pub enum Kind {
    Form(usize),
    Shape {
        path: Vec<Segment>,
        rule: Rule,
        stroke: Option<Stroke>,
        paint: Paint,
    },
}

/// - `Pattern`: A pattern and, for an uncoloured one, its colour.
/// - `Shading`: With a shading pattern's matrix, to the space of the containing form; `None` for `sh`, which paints in the object's own. One, three or four components are read as device gray, RGB or CMYK.
pub enum Paint {
    Solid([f32; 3]),
    Pattern(usize, [f32; 3]),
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
        if scene.patterns.is_empty() {
            Self { across: 4, down: 4 }
        } else {
            Self {
                across: 16,
                down: 16,
            }
        }
    }
}

const TILE: usize = 32;

const FINE_TILE: usize = 16;

const MANY: usize = 8;

const BUDGET: usize = 1 << 20;

const MAX_DEPTH: usize = 128;

fn survey(scene: &Scene, root: usize) -> Option<Vec<bool>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        No,
        Open,
        Done(usize, bool),
    }
    fn visit(scene: &Scene, id: usize, seen: &mut [Seen], level: usize) -> Option<(usize, bool)> {
        match *seen.get(id)? {
            Seen::Open => return None,
            Seen::Done(d, p) => return Some((d, p)),
            Seen::No => {}
        }
        let form = &scene.forms[id];
        if level > MAX_DEPTH
            || form
                .group
                .is_some_and(|g| g.knockout && form.items.len() > 1)
            || ![form.bbox.x0, form.bbox.y0, form.bbox.x1, form.bbox.y1]
                .iter()
                .all(|v| v.is_finite())
        {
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
                Kind::Shape {
                    paint: Paint::Pattern(p, _),
                    ..
                } => {
                    let p = scene.patterns.get(*p)?;
                    if !(p.matrix.invert().is_some()
                        && p.step.0 != 0.0
                        && p.step.1 != 0.0
                        && p.step.0.is_finite()
                        && p.step.1.is_finite())
                        || scene.forms.get(p.cell)?.bbox.is_empty()
                    {
                        return None;
                    }
                    inside(p.cell, seen)?;
                }
                Kind::Shape {
                    paint: Paint::Shading(s, m),
                    ..
                } => {
                    if !s.is_valid()
                        || !matches!(s.function.outputs(), 1 | 3 | 4)
                        || m.is_some_and(|m| !m.is_finite())
                    {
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
    Some(
        seen.iter()
            .map(|s| matches!(s, Seen::Done(_, true)))
            .collect(),
    )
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
pub fn render(
    scene: &Scene,
    root: usize,
    ctm: &Matrix,
    w: usize,
    h: usize,
    q: Quality,
) -> Option<Vec<Rgba>> {
    render_with(scene, root, ctm, w, h, q, STORED)
}

/// The same with nothing stored: every path through the scene is followed. For comparison only.
#[doc(hidden)]
pub fn render_in_place(
    scene: &Scene,
    root: usize,
    ctm: &Matrix,
    w: usize,
    h: usize,
    q: Quality,
) -> Option<Vec<Rgba>> {
    render_with(
        scene,
        root,
        ctm,
        w,
        h,
        q,
        Stored {
            form: 0.0,
            cell: 0.0,
        },
    )
}

fn render_with(
    scene: &Scene,
    root: usize,
    ctm: &Matrix,
    w: usize,
    h: usize,
    q: Quality,
    limit: Stored,
) -> Option<Vec<Rgba>> {
    if !ctm.is_finite()
        || !q.across.is_power_of_two()
        || !q.down.is_power_of_two()
        || w == 0
        || h == 0
    {
        return None;
    }
    let shared = Shared {
        scene,
        limit,
        texels: q.down as f64,
        pure: survey(scene, root)?,
        stored: Mutex::new(HashMap::new()),
        failed: AtomicBool::new(false),
    };
    let tile = if q.across * q.down > 64 {
        FINE_TILE
    } else {
        TILE
    };
    let across = w.div_ceil(tile);
    let tiles = par::map(across * h.div_ceil(tile), |t| {
        let (x, y) = (t % across * tile, t / across * tile);
        let grid = Grid::new(x, y, tile.min(w - x), tile.min(h - y), q);
        let mut a = Artist::new(&shared, grid, 1.0);
        let mut layer = vec![[0.0; 4]; grid.cols * grid.rows];
        let whole = a.whole();
        if a.form(&mut layer, root, ctm, &Resolved::PLAIN, &whole, 0)
            .is_none()
        {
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
