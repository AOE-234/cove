//! Takes down a form or a pattern, operator by operator, as a [`Scene`]. Each different form is taken down once,
//! however often it is used, so a page that nests forms to any depth costs no more than its own bytes.

use crate::adaptive_xobject::{Form, Group, Item, Kind, Paint, Pattern, Quality, Scene, SoftMask, State, render, stands_alone};
use crate::blend::{Blend, Rgba};
use crate::geom::{Matrix, Rect};
use crate::shading::Shading;
use crate::vector::dash::Dash;
use crate::vector::path::{Cap, Join, Point, Rule, Segment, Stroke, flatten};
use std::collections::HashMap;
use std::sync::Arc;

/// The state that a form takes over from whoever uses it.
#[derive(Clone, Debug, PartialEq)]
struct Pen {
    fill: Colour,
    line: Colour,
    stroke: Stroke,
    dash: Option<Dash>,
}

/// Fill, line, line width, and the other settings of a line.
type Parts = [bool; 4];

impl Pen {
    /// Whether `other` has the same of every part in `parts`.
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
    /// A shading, and its matrix to the space of the form it is used in.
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
        Self { fill: black, line: black, stroke: Stroke { width: 1.0, cap: Cap::Butt, join: Join::Miter, miter: 10.0 }, dash: None }
    }
}

#[derive(Clone)]
struct Look {
    m: Matrix,
    clips: Vec<(Vec<Segment>, Rule)>,
    state: State,
    pen: Pen,
    /// What the form set itself.
    own: Parts,
}

/// A form being taken down.
struct Open {
    key: i64,
    form: usize,
    /// An uncoloured pattern's cell, where colours mean nothing.
    uncoloured: bool,
    from: Pen,
    /// What it drew with and had from its user, so that another user may make another picture of it.
    borrowed: Parts,
    look: Look,
    stack: Vec<Look>,
    path: Vec<Segment>,
    /// Where a segment after a closed subpath goes on.
    start: Point,
    clip: Option<Rule>,
}

struct Known {
    form: usize,
    from: Pen,
    borrowed: Parts,
}

#[derive(Default)]
pub struct Recorder {
    scene: Scene,
    shadings: Vec<Arc<Shading>>,
    known: HashMap<i64, Vec<Known>>,
    open: Vec<Open>,
    /// Dashed strokes, by form and item. How they are drawn depends on their size.
    dashed: Vec<(usize, usize, Dash)>,
    items: usize,
}

/// What [`Recorder::begin`] finds.
pub enum Begun {
    /// Taken down before, under this number.
    Known(usize),
    /// Its content is wanted.
    New,
}

/// More objects than this are not a figure of nested forms but a drawing, for the ordinary way.
const MAX_ITEMS: usize = 1 << 17;

/// Every method returns `None` for what a scene cannot hold; the recording is then of no use.
impl Recorder {
    fn top(&mut self) -> Option<&mut Open> {
        self.open.last_mut()
    }

    /// Starts a form, `key` being its number in the file. `cell` is for a pattern's cell, and says whether it is
    /// coloured; a cell takes over nothing.
    pub fn begin(&mut self, key: i64, bbox: Rect, group: Option<Group>, cell: Option<bool>) -> Option<Begun> {
        if self.open.iter().any(|o| o.key == key) || self.open.len() > 200 {
            return None;
        }
        let from = match (self.open.last(), cell) {
            (Some(o), None) => o.look.pen.clone(),
            _ => Pen::default(),
        };
        let known = self.known.get(&key).and_then(|k| k.iter().find(|k| k.from.agrees(&from, k.borrowed)));
        if let Some(&Known { form, borrowed, .. }) = known {
            if let Some(user) = self.open.last_mut().filter(|_| cell.is_none()) {
                user.borrow(borrowed);
            }
            return Some(Begun::Known(form));
        }
        let form = self.scene.forms.len();
        self.scene.forms.push(Form { bbox, items: Vec::new(), group });
        let look = Look { m: Matrix::IDENTITY, clips: Vec::new(), state: State::default(), pen: from.clone(), own: [cell.is_some(); 4] };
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
        // A cell owns all of its state, and borrows nothing.
        if let Some(user) = self.open.last_mut() {
            user.borrow(done.borrowed);
        }
        self.known.entry(done.key).or_default().push(Known { form: done.form, from: done.from, borrowed: done.borrowed });
        Some(done.form)
    }

    pub fn save(&mut self) -> Option<()> {
        let o = self.top()?;
        let look = o.look.clone();
        o.stack.push(look);
        (o.stack.len() < 1000).then_some(())
    }

    pub fn restore(&mut self) -> Option<()> {
        let o = self.top()?;
        // One too many is ignored, as everywhere.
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
        look.pen.dash = if lengths.is_empty() { None } else { Some(Dash::new(lengths, phase)?) };
        Some(())
    }

    fn colour(&mut self, line: bool, colour: Colour) -> Option<()> {
        let o = self.top()?;
        if !o.uncoloured {
            *(if line { &mut o.look.pen.line } else { &mut o.look.pen.fill }) = colour;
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
        *(if line { &mut state.stroke_alpha } else { &mut state.fill_alpha }) = Some(alpha.clamp(0.0, 1.0));
        Some(())
    }

    pub fn blend(&mut self, blend: Blend) -> Option<()> {
        self.top()?.look.state.blend = Some(blend);
        Some(())
    }

    /// A mask is a form taken down before, with its own matrix. `None` takes the mask away.
    pub fn mask(&mut self, mask: Option<(usize, &Matrix, bool)>) -> Option<()> {
        let look = &mut self.top()?.look;
        look.state.mask = Some(mask.map(|(form, m, luminosity)| SoftMask { form, matrix: m.then(&look.m), luminosity }));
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
            self.dashed.push((o.form, self.scene.forms[o.form].items.len(), dash));
        }
        self.item(Matrix::IDENTITY, Kind::Shape { path, rule, stroke, paint })
    }

    fn item(&mut self, m: Matrix, kind: Kind) -> Option<()> {
        self.items += 1;
        let o = self.open.last()?;
        let look = &o.look;
        self.scene.forms[o.form].items.push(Item { matrix: m.then(&look.m), clips: look.clips.clone(), state: look.state.clone(), kind });
        (self.items < MAX_ITEMS && look.clips.len() < 64).then_some(())
    }

    /// `sh`: a shading over everything the clip leaves.
    pub fn shade(&mut self, shading: usize) -> Option<()> {
        let o = self.open.last()?;
        let bbox = self.scene.forms[o.form].bbox;
        let back = o.look.m.invert()?;
        let [a, b, c, d] = bbox.corners().map(|(x, y)| back.apply(x, y));
        let path = vec![Segment::Move(a), Segment::Line(b), Segment::Line(c), Segment::Line(d), Segment::Close];
        let paint = Paint::Shading(Arc::clone(self.shadings.get(shading)?), None);
        self.item(Matrix::IDENTITY, Kind::Shape { path, rule: Rule::NonZero, stroke: None, paint })
    }

    /// `Do` with a form taken down before and its /Matrix.
    pub fn place(&mut self, form: usize, m: &Matrix) -> Option<()> {
        self.item(*m, Kind::Form(form))
    }

    pub fn add_pattern(&mut self, pattern: Pattern) -> usize {
        let same = |p: &Pattern| p.cell == pattern.cell && p.matrix == pattern.matrix && p.step == pattern.step && p.coloured == pattern.coloured;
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
                    // A cell of a pattern repeats, at least so often that it is worth storing.
                    Kind::Shape { paint: Paint::Pattern(p, _), .. } => (visit(scene, scene.patterns[p].cell, seen, true) + 1.0) * if cell { 100.0 } else { 1.0 },
                    Kind::Shape { .. } => 0.0,
                };
            }
            seen[id] = Some(sum);
            sum
        }
        if self.scene.forms.len() <= root { 0.0 } else { visit(&self.scene, root, &mut vec![None; self.scene.forms.len()], false) }
    }

    /// Draws `root` alone on `w x h` pixels, premultiplied. `alone` says that it may blend with nothing below it.
    pub fn draw(&mut self, root: usize, ctm: &Matrix, w: usize, h: usize) -> Option<Vec<Rgba>> {
        if !self.open.is_empty() || !stands_alone(&self.scene, root)? {
            return None;
        }
        let mut dashed = std::mem::take(&mut self.dashed);
        let mut seen = vec![false; self.scene.forms.len()];
        dash(&mut self.scene, &mut dashed, root, ctm.stretch().0, &mut seen)?;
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

/// Turns the dashes of `form` and everything in it into tints where they cannot be seen, and into pieces where they
/// can. Each form is taken at the size of its first use.
fn dash(scene: &mut Scene, dashed: &mut Vec<(usize, usize, Dash)>, form: usize, scale: f64, seen: &mut [bool]) -> Option<()> {
    if dashed.is_empty() || std::mem::replace(&mut seen[form], true) {
        return Some(());
    }
    let mut inside = Vec::new();
    for (i, item) in scene.forms[form].items.iter_mut().enumerate() {
        let scale = scale * item.matrix.stretch().0;
        match &mut item.kind {
            Kind::Form(child) => inside.push((*child, scale)),
            Kind::Shape { path, stroke: Some(pen), .. } => {
                let Some(at) = dashed.iter().position(|d| (d.0, d.1) == (form, i)) else { continue };
                let (_, _, dash) = dashed.swap_remove(at);
                if let Some(tint) = dash.tint(pen.width, pen.cap, scale) {
                    item.state.stroke_alpha = Some(item.state.stroke_alpha.unwrap_or(1.0) * tint as f32);
                    continue;
                }
                let lines = flatten(path, &Matrix::IDENTITY, 0.01 / scale).and_then(|l| dash.cut(&l))?;
                *path = lines
                    .iter()
                    .flat_map(|l| l.points.iter().enumerate().map(|(i, p)| if i == 0 { Segment::Move(*p) } else { Segment::Line(*p) }))
                    .collect();
            }
            Kind::Shape { .. } => {}
        }
    }
    inside.into_iter().try_for_each(|(child, scale)| dash(scene, dashed, child, scale, seen))
}
