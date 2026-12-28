//! Takes down a form or a pattern, operator by operator, as a [`Scene`]. Each different form is taken down once,
//! however often it is used, so a page that nests forms to any depth costs no more than its own bytes.
//!
//! A cell owns all of its state and borrows nothing. A `Q` too many is ignored, as everywhere. More objects than
//! `MAX_ITEMS` are not a figure of nested forms but a drawing, for the ordinary way.
//!
//! Dashes become tints where they cannot be seen, and pieces where they can. If a form shows them at one size and
//! not at another, the scene is of no use. Every method returns `None` for what a scene cannot hold; the recording is then of no use.

use crate::adaptive_xobject::{
    Form, Group, Item, Kind, Paint, Pattern, Quality, Scene, SoftMask, State, render, stands_alone,
};
use crate::blend::{Blend, Rgba};
use crate::geom::{Matrix, Rect};
use crate::shading::Shading;
use crate::vector::dash::Dash;
use crate::vector::path::{Cap, Join, Point, Rule, Segment, Stroke, flatten};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
struct Pen {
    fill: Colour,
    line: Colour,
    stroke: Stroke,
    dash: Option<Dash>,
}

type Parts = [bool; 4];

impl Pen {
    fn agrees(&self, other: &Self, parts: Parts) -> bool {
        let rest = |p: &Self| (p.stroke.cap, p.stroke.join, p.stroke.miter);
        let same = [
            self.fill == other.fill,
            self.line == other.line,
            self.stroke.width == other.stroke.width,
            rest(self) == rest(other) && self.dash == other.dash,
        ];
        same.iter().zip(parts).all(|(same, asked)| *same || !asked)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Colour {
    Solid([f32; 3]),
    Pattern(usize, [f32; 3]),
    Shading(usize, Matrix),
}

impl Open {
    fn borrow(&mut self, parts: Parts) {
        for i in 0..4 {
            self.borrowed[i] |= parts[i] && !self.look.own[i];
        }
    }
}

impl Default for Pen {
    fn default() -> Self {
        let black = Colour::Solid([0.0; 3]);
        Self {
            fill: black,
            line: black,
            stroke: Stroke {
                width: 1.0,
                cap: Cap::Butt,
                join: Join::Miter,
                miter: 10.0,
            },
            dash: None,
        }
    }
}

#[derive(Clone)]
struct Look {
    m: Matrix,
    clips: Vec<(Vec<Segment>, Rule)>,
    state: State,
    pen: Pen,
    own: Parts,
}

struct Open {
    key: i64,
    form: usize,
    uncoloured: bool,
    from: Pen,
    borrowed: Parts,
    look: Look,
    stack: Vec<Look>,
    path: Vec<Segment>,
    start: Point,
    clip: Option<Rule>,
}

struct Known {
    form: usize,
    from: Pen,
    borrowed: Parts,
}

/// - `dashed`: Dashed strokes, by form and item. How they are drawn depends on their size.
/// - `clipping`: Segments of clips copied so far.
#[derive(Default)]
pub struct Recorder {
    scene: Scene,
    shadings: Vec<Arc<Shading>>,
    known: HashMap<i64, Vec<Known>>,
    open: Vec<Open>,
    dashed: Vec<(usize, usize, Dash)>,
    items: usize,
    clipping: usize,
}

/// What [`Recorder::begin`] finds.
///
/// - `Known`: Taken down before, under this number.
/// - `New`: Its content is wanted.
pub enum Begun {
    Known(usize),
    New,
}

const MAX_ITEMS: usize = 1 << 17;

/// Every item has a copy of its clips, and every tile that is drawn goes over all of them.
const MAX_CLIPPING: usize = 1 << 18;

/// `MuPDF` goes through fewer groups and patterns than this soon enough.
const SLOW: f64 = 1e4;

impl Recorder {
    fn top(&mut self) -> Option<&mut Open> {
        self.open.last_mut()
    }

    /// Starts a form, `key` being its number in the file. `cell` is for a pattern's cell, and says whether it is
    /// coloured; a cell takes over nothing.
    pub fn begin(
        &mut self,
        key: i64,
        bbox: Rect,
        group: Option<Group>,
        cell: Option<bool>,
    ) -> Option<Begun> {
        if self.open.iter().any(|o| o.key == key) || self.open.len() > 200 {
            return None;
        }
        let from = match (self.open.last(), cell) {
            (Some(o), None) => o.look.pen.clone(),
            _ => Pen::default(),
        };
        let known = self
            .known
            .get(&key)
            .and_then(|k| k.iter().find(|k| k.from.agrees(&from, k.borrowed)));
        if let Some(&Known { form, borrowed, .. }) = known {
            if let Some(user) = self.open.last_mut().filter(|_| cell.is_none()) {
                user.borrow(borrowed);
            }
            return Some(Begun::Known(form));
        }
        let form = self.scene.forms.len();
        self.scene.forms.push(Form {
            bbox,
            items: Vec::new(),
            group,
        });
        let look = Look {
            m: Matrix::IDENTITY,
            clips: Vec::new(),
            state: State::default(),
            pen: from.clone(),
            own: [cell.is_some(); 4],
        };
        self.open.push(Open {
            key,
            form,
            uncoloured: cell == Some(false),
            from,
            borrowed: [false; 4],
            look,
            stack: Vec::new(),
            path: Vec::new(),
            start: (0.0, 0.0),
            clip: None,
        });
        Some(Begun::New)
    }

    /// Ends the form begun last, and gives its number.
    pub fn end(&mut self) -> Option<usize> {
        let done = self.open.pop()?;
        if let Some(user) = self.open.last_mut() {
            user.borrow(done.borrowed);
        }
        self.known.entry(done.key).or_default().push(Known {
            form: done.form,
            from: done.from,
            borrowed: done.borrowed,
        });
        Some(done.form)
    }

    pub fn save(&mut self) -> Option<()> {
        let look = self.copy()?;
        let o = self.top()?;
        o.stack.push(look);
        (o.stack.len() < 1000).then_some(())
    }

    pub fn restore(&mut self) -> Option<()> {
        let o = self.top()?;
        if let Some(look) = o.stack.pop() {
            o.look = look;
        }
        Some(())
    }

    pub fn concat(&mut self, m: &Matrix) -> Option<()> {
        let look = &mut self.top()?.look;
        look.m = m.then(&look.m);
        look.m.is_finite().then_some(())
    }

    pub fn width(&mut self, width: f64) -> Option<()> {
        let look = &mut self.top()?.look;
        look.pen.stroke.width = width;
        look.own[2] = true;
        Some(())
    }

    /// Caps, joins and mitres. Setting one of them leaves the others borrowed.
    pub fn stroke(&mut self, change: impl FnOnce(&mut Stroke)) -> Option<()> {
        change(&mut self.top()?.look.pen.stroke);
        Some(())
    }

    pub fn dash(&mut self, lengths: &[f64], phase: f64) -> Option<()> {
        let look = &mut self.top()?.look;
        look.pen.dash = if lengths.is_empty() {
            None
        } else {
            Some(Dash::new(lengths, phase)?)
        };
        Some(())
    }

    fn colour(&mut self, line: bool, colour: Colour) -> Option<()> {
        let o = self.top()?;
        if !o.uncoloured {
            *(if line {
                &mut o.look.pen.line
            } else {
                &mut o.look.pen.fill
            }) = colour;
            o.look.own[usize::from(line)] = true;
        }
        Some(())
    }

    pub fn solid(&mut self, line: bool, rgb: [f32; 3]) -> Option<()> {
        self.colour(line, Colour::Solid(rgb.map(|v| v.clamp(0.0, 1.0))))
    }

    pub fn tiled(&mut self, line: bool, pattern: usize, rgb: [f32; 3]) -> Option<()> {
        self.colour(line, Colour::Pattern(pattern, rgb))
    }

    pub fn shaded(&mut self, line: bool, shading: usize, m: &Matrix) -> Option<()> {
        self.colour(line, Colour::Shading(shading, *m))
    }

    /// Alpha for strokes (`line`) or everything else.
    pub fn alpha(&mut self, line: bool, alpha: f32) -> Option<()> {
        let state = &mut self.top()?.look.state;
        *(if line {
            &mut state.stroke_alpha
        } else {
            &mut state.fill_alpha
        }) = Some(alpha.clamp(0.0, 1.0));
        Some(())
    }

    pub fn blend(&mut self, blend: Blend) -> Option<()> {
        self.top()?.look.state.blend = Some(blend);
        Some(())
    }

    /// A mask is a form taken down before, with its own matrix. `None` takes the mask away.
    pub fn mask(&mut self, mask: Option<(usize, &Matrix, bool)>) -> Option<()> {
        let look = &mut self.top()?.look;
        look.state.mask = Some(mask.map(|(form, m, luminosity)| SoftMask {
            form,
            matrix: m.then(&look.m),
            luminosity,
        }));
        Some(())
    }

    pub fn segment(&mut self, s: Segment) -> Option<()> {
        let o = self.top()?;
        match s {
            Segment::Move(p) => o.start = p,
            _ if o.path.is_empty() => return None,
            _ => {}
        }
        o.path.push(s);
        (o.path.len() < MAX_ITEMS).then_some(())
    }

    /// The last point of the path, which `v` begins its curve with.
    pub fn here(&self) -> Option<Point> {
        let o = self.open.last()?;
        Some(match *o.path.last()? {
            Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) => p,
            Segment::Close => o.start,
        })
    }

    pub fn clip(&mut self, rule: Rule) -> Option<()> {
        self.top()?.clip = Some(rule);
        Some(())
    }

    /// Paints the path and ends it, with the clip it may leave behind.
    pub fn paint(&mut self, fill: Option<Rule>, line: bool) -> Option<()> {
        let path = std::mem::take(&mut self.top()?.path);
        if !path.is_empty() {
            if let Some(rule) = fill {
                self.shape(path.clone(), rule, false)?;
            }
            if line {
                self.shape(path.clone(), Rule::NonZero, true)?;
            }
        }
        let o = self.top()?;
        if let Some(rule) = o.clip.take() {
            let m = o.look.m;
            o.look.clips.push((through(&path, &m), rule));
        }
        Some(())
    }

    fn shape(&mut self, path: Vec<Segment>, rule: Rule, line: bool) -> Option<()> {
        let o = self.open.last_mut()?;
        o.borrow([!line, line, line, line]);
        let pen = &o.look.pen;
        let paint = match if line { pen.line } else { pen.fill } {
            Colour::Solid(rgb) => Paint::Solid(rgb),
            Colour::Pattern(p, rgb) => Paint::Pattern(p, rgb),
            Colour::Shading(s, m) => Paint::Shading(Arc::clone(self.shadings.get(s)?), Some(m)),
        };
        let stroke = line.then_some(pen.stroke);
        if let Some(dash) = pen.dash.clone().filter(|_| line) {
            self.dashed
                .push((o.form, self.scene.forms[o.form].items.len(), dash));
        }
        self.item(
            Matrix::IDENTITY,
            Kind::Shape {
                path,
                rule,
                stroke,
                paint,
            },
        )
    }

    fn item(&mut self, m: Matrix, kind: Kind) -> Option<()> {
        self.items += 1;
        let look = self.copy()?;
        let form = self.open.last()?.form;
        (self.items < MAX_ITEMS && look.clips.len() < 64).then_some(())?;
        self.scene.forms[form].items.push(Item {
            matrix: m.then(&look.m),
            clips: look.clips,
            state: look.state,
            kind,
        });
        Some(())
    }

    fn copy(&mut self) -> Option<Look> {
        let look = &self.open.last()?.look;
        self.clipping += look.clips.iter().map(|c| c.0.len()).sum::<usize>();
        (self.clipping < MAX_CLIPPING).then(|| look.clone())
    }

    /// `sh`: a shading over everything the clip leaves.
    pub fn shade(&mut self, shading: usize) -> Option<()> {
        let o = self.open.last()?;
        let bbox = self.scene.forms[o.form].bbox;
        let back = o.look.m.invert()?;
        let [a, b, c, d] = bbox.corners().map(|(x, y)| back.apply(x, y));
        let path = vec![
            Segment::Move(a),
            Segment::Line(b),
            Segment::Line(c),
            Segment::Line(d),
            Segment::Close,
        ];
        let paint = Paint::Shading(Arc::clone(self.shadings.get(shading)?), None);
        self.item(
            Matrix::IDENTITY,
            Kind::Shape {
                path,
                rule: Rule::NonZero,
                stroke: None,
                paint,
            },
        )
    }

    /// `Do` with a form taken down before and its /Matrix.
    pub fn place(&mut self, form: usize, m: &Matrix) -> Option<()> {
        self.item(*m, Kind::Form(form))
    }

    pub fn add_pattern(&mut self, pattern: Pattern) -> usize {
        let same = |p: &Pattern| {
            p.cell == pattern.cell
                && p.matrix == pattern.matrix
                && p.step == pattern.step
                && p.coloured == pattern.coloured
        };
        if let Some(i) = self.scene.patterns.iter().position(same) {
            return i;
        }
        self.scene.patterns.push(pattern);
        self.scene.patterns.len() - 1
    }

    pub fn add_shading(&mut self, shading: Shading) -> usize {
        self.shadings.push(Arc::new(shading));
        self.shadings.len() - 1
    }

    /// How many groups and patterns inside patterns drawing `root` object by object would go through.
    pub fn work(&self, root: usize) -> f64 {
        fn visit(scene: &Scene, id: usize, seen: &mut [Option<f64>], cell: bool) -> f64 {
            if let Some(n) = seen[id] {
                return n;
            }
            seen[id] = Some(0.0);
            let mut sum = f64::from(u8::from(scene.forms[id].group.is_some()));
            for item in &scene.forms[id].items {
                if let Some(Some(mask)) = &item.state.mask {
                    sum += visit(scene, mask.form, seen, cell);
                }
                sum += match item.kind {
                    Kind::Form(c) => visit(scene, c, seen, cell),
                    Kind::Shape {
                        paint: Paint::Pattern(p, _),
                        ..
                    } => {
                        (visit(scene, scene.patterns[p].cell, seen, true) + 1.0)
                            * if cell { 100.0 } else { 1.0 }
                    }
                    Kind::Shape { .. } => 0.0,
                };
            }
            seen[id] = Some(sum);
            sum
        }
        if self.scene.forms.len() <= root {
            0.0
        } else {
            visit(
                &self.scene,
                root,
                &mut vec![None; self.scene.forms.len()],
                false,
            )
        }
    }

    /// Draws `root` alone on `w x h` pixels, premultiplied. `alone` says that it may blend with nothing below it.
    pub fn draw(&mut self, root: usize, ctm: &Matrix, w: usize, h: usize) -> Option<Vec<Rgba>> {
        if !self.open.is_empty() || !stands_alone(&self.scene, root)? {
            return None;
        }
        // `MuPDF` rounds the cells of patterns to whole pixels, and dashes beside its own look wrong.
        if !self.dashed.is_empty() && !self.scene.patterns.is_empty() && self.work(root) < SLOW {
            return None;
        }
        let dashed = std::mem::take(&mut self.dashed);
        dash(&mut self.scene, dashed, root, ctm.stretch().0)?;
        render(&self.scene, root, ctm, w, h, Quality::of(&self.scene))
    }
}

fn through(path: &[Segment], m: &Matrix) -> Vec<Segment> {
    let p = |p: Point| m.apply(p.0, p.1);
    path.iter()
        .map(|s| match *s {
            Segment::Move(a) => Segment::Move(p(a)),
            Segment::Line(a) => Segment::Line(p(a)),
            Segment::Curve(a, b, c) => Segment::Curve(p(a), p(b), p(c)),
            Segment::Close => Segment::Close,
        })
        .collect()
}

/// The forms used by `form`, in place, as a mask or as a pattern's cell, and how much each use stretches them.
fn uses(scene: &Scene, form: usize) -> impl Iterator<Item = (usize, f64)> {
    scene.forms[form].items.iter().flat_map(|item| {
        let inside = match &item.kind {
            Kind::Form(child) => Some((*child, &item.matrix)),
            Kind::Shape {
                paint: Paint::Pattern(p, _),
                ..
            } => {
                let pattern = &scene.patterns[*p];
                Some((pattern.cell, &pattern.matrix))
            }
            Kind::Shape { .. } => None,
        };
        let mask = item
            .state
            .mask
            .iter()
            .flatten()
            .map(|m| (m.form, &m.matrix));
        inside
            .into_iter()
            .chain(mask)
            .map(|(form, m)| (form, m.stretch().0))
    })
}

/// The smallest and the largest scale each form is used at when `root` is at `scale`. `None` if it is not used.
fn scales(scene: &Scene, root: usize, scale: f64) -> Vec<Option<(f64, f64)>> {
    fn visit(scene: &Scene, form: usize, seen: &mut [bool], order: &mut Vec<usize>) {
        if !std::mem::replace(&mut seen[form], true) {
            uses(scene, form).for_each(|(child, _)| visit(scene, child, seen, order));
            order.push(form);
        }
    }
    let mut order = Vec::new();
    visit(scene, root, &mut vec![false; scene.forms.len()], &mut order);
    let mut scales = vec![None; scene.forms.len()];
    scales[root] = Some((scale, scale));
    // Backwards, all uses of a form come before it.
    for form in order.into_iter().rev() {
        let Some((least, most)) = scales[form] else {
            continue;
        };
        for (child, by) in uses(scene, form) {
            let (a, b) = (least * by, most * by);
            scales[child] =
                Some(scales[child].map_or((a, b), |s: (f64, f64)| (s.0.min(a), s.1.max(b))));
        }
    }
    scales
}

fn dash(
    scene: &mut Scene,
    dashed: Vec<(usize, usize, Dash)>,
    root: usize,
    scale: f64,
) -> Option<()> {
    if dashed.is_empty() {
        return Some(());
    }
    let scales = scales(scene, root, scale);
    for (form, i, dash) in dashed {
        let item = &mut scene.forms[form].items[i];
        let (
            Some((least, most)),
            Kind::Shape {
                path,
                stroke: Some(pen),
                ..
            },
        ) = (scales[form], &mut item.kind)
        else {
            continue;
        };
        let by = item.matrix.stretch().0;
        if let Some(tint) = dash.tint(pen.width, pen.cap, most * by) {
            item.state.ink = Some(tint as f32);
            continue;
        }
        if dash.tint(pen.width, pen.cap, least * by).is_some() {
            return None;
        }
        let lines =
            flatten(path, &Matrix::IDENTITY, 0.01 / (most * by)).and_then(|l| dash.cut(&l))?;
        *path = lines
            .iter()
            .flat_map(|l| {
                l.points.iter().enumerate().map(|(i, p)| {
                    if i == 0 {
                        Segment::Move(*p)
                    } else {
                        Segment::Line(*p)
                    }
                })
            })
            .collect();
    }
    Some(())
}

#[cfg(test)]
mod tests;
