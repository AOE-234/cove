//! One piece of a content stream, drawn on its own.
//!
//! What came before it is not known yet, only guessed: every piece notes which parts of its first state it used, and
//! what it leaves behind.

use std::ops::Range;
use std::sync::Arc;

use super::lex::{Lexer, Odd, Token, unescape};
use super::marks::{Area, Layer, Pen, Union};
use super::{Font, State, bits};
use crate::geom::Matrix;
use crate::vector::clip::{self, covers};
use crate::vector::coverage::{self, Window};
use crate::vector::dash::Dash;
use crate::vector::path::{Cap, Join, Line, Point, Rule, Segment, Stroke, flatten, flatten_into, stroke};

/// What a piece paints, in order.
pub enum Event {
    /// Shapes in a colour, which may go on before or after the piece.
    Shapes(Union, [f32; 3]),
    Layer(Layer),
    /// A clip that nothing but the end of a chain takes back.
    Clip(clip::Shape),
    /// Paints all that the clips leave.
    Flood([f32; 3]),
    EndOfChain,
}

/// The part of a long path in one piece. It begins a subpath.
pub enum Head {
    /// It goes on in the next piece too.
    Open(Vec<Segment>),
    /// It ends, and is painted like this.
    Painted(Vec<Segment>, How),
    /// It ends in a way that is not drawn here.
    Other,
}

/// What a long path becomes.
#[derive(Clone, Copy)]
pub struct How {
    pub ctm: Matrix,
    pub colour: [f32; 3],
    pub kind: Kind,
}

#[derive(Clone, Copy)]
pub enum Kind {
    Fill(Rule),
    /// A thin line.
    Stroke(Stroke),
}

/// Where a chain of clips or a path begins, and the state there.
#[derive(Clone)]
pub struct Mark {
    pub at: usize,
    pub state: State,
    pub outer: Vec<State>,
}

pub enum End {
    /// At the place asked for, or for a dry piece the first one behind it.
    There(usize),
    /// Past it: no operator ends there. The last place before it where nothing was begun.
    Past(usize),
    /// Something that is not drawn here: the last place before it where nothing was begun, and the place behind it.
    Unfit(usize, usize),
    /// A `Q` for a state saved before all of this, in the same way. Everything in front of it is drawn.
    Out(usize, usize),
}

pub struct Piece {
    pub end: End,
    pub events: Vec<Event>,
    /// The parts of its first state it used, and of the last state that it set itself.
    pub used: u32,
    pub set: u32,
    pub state: State,
    /// The states below the first one that it took from the stack, and those it put on it, with what they set.
    pub popped: usize,
    pub pushed: Vec<(State, u32)>,
    /// The rest of a path that began before it.
    pub head: Option<Head>,
    /// The beginning of one that goes on behind it.
    pub tail: Option<(Vec<Segment>, Mark)>,
    /// The start of a chain that is still open at the end.
    pub chain: Option<Mark>,
}

/// Longer paths can go on in the next piece.
const LONG: usize = 4096;
/// Coordinates of a long path are not larger, nor is its scale.
const FAR: f64 = 1e5;
/// Strokes thinner than this count by their area only: their two edges are in the same pixel anyway.
const THIN: f64 = 1.0 / 8.0;
/// Letters smaller than this are specks.
const TINY: f64 = 0.3;
/// Work, in pixels, that a piece may do before its first state is certain.
const TRIAL: usize = 1 << 25;

struct Drawing<'a> {
    w: usize,
    h: usize,
    fonts: &'a [Arc<Font>],
    /// The states below the one it began with.
    outer: &'a [State],
    state: State,
    set: u32,
    used: u32,
    stack: Vec<(State, u32)>,
    popped: usize,
    events: Vec<Event>,
    shapes: Union,
    colour: Option<[f32; 3]>,
    layer: Layer,
    pen: Option<(Pen, f64, Matrix)>,
    path: Vec<Segment>,
    rule: Option<Rule>,
    /// What there is of a long path before `path`.
    open: Option<Vec<Segment>>,
    open_at: Option<Mark>,
    head: Option<Head>,
    in_head: bool,
    chain: Option<Mark>,
    work: usize,
    certain: bool,
    /// Text and line matrix, inside a text object.
    text: Option<(Matrix, Matrix)>,
    bytes: Vec<u8>,
    lines: Vec<Line>,
}

/// Where a path or text object begins, or everything is in order.
type Done = Result<(), Odd>;

impl Drawing<'_> {
    fn need(&mut self, bits: u32) {
        self.used |= bits & !self.set;
    }

    /// Where something begins that may not end in this piece.
    fn mark(&self, at: usize) -> Mark {
        let below = self.outer[..self.outer.len() - self.popped].iter();
        let outer = below.chain(self.stack.iter().map(|s| &s.0)).cloned().collect();
        Mark { at, state: self.state.clone(), outer }
    }

    fn close_shapes(&mut self) {
        if let Some(colour) = self.colour
            && !self.shapes.is_empty()
        {
            // The first shapes may belong with those before the piece.
            if self.events.is_empty() && self.layer.is_empty() {
                let shapes = std::mem::replace(&mut self.shapes, Union::new(self.w, self.h));
                self.events.push(Event::Shapes(shapes, colour));
            } else {
                self.layer.paint(&mut self.shapes, colour);
            }
        }
    }

    fn close_layer(&mut self) {
        self.close_shapes();
        if !self.layer.is_empty() {
            let layer = std::mem::replace(&mut self.layer, Layer::new(self.w, self.h));
            self.events.push(Event::Layer(layer));
        }
    }

    /// The shapes in a colour, for one more. Not for chains, which take fills only.
    fn shapes(&mut self, line: bool) -> Result<&mut Union, Odd> {
        self.need(bits::CTM | bits::CLIPS | if line { bits::LINE } else { bits::FILL });
        let colour = if line { self.state.line } else { self.state.fill }.ok_or(Odd)?;
        if self.state.clips > 0 {
            return Err(Odd);
        }
        self.need(bits::FRAME);
        if self.colour != Some(colour) {
            self.close_shapes();
            self.colour = Some(colour);
        }
        Ok(&mut self.shapes)
    }

    /// Whether a shape between these points is all inside of the clip. One that is cut is not simple.
    fn within(&self, min: Point, max: Point) -> Result<bool, Odd> {
        let Some([x0, y0, x1, y1]) = self.state.frame else { return Ok(true) };
        // What touches the edge to the last bit is not cut.
        const SLACK: f64 = 1e-6;
        if min.0 >= x0 - SLACK && min.1 >= y0 - SLACK && max.0 <= x1 + SLACK && max.1 <= y1 + SLACK {
            Ok(true)
        } else if max.0 <= x0 || max.1 <= y0 || min.0 >= x1 || min.1 >= y1 {
            Ok(false)
        } else {
            Err(Odd)
        }
    }

    /// Whether only the end of the piece matters.
    fn is_dry(&self) -> bool {
        self.w == 0
    }

    fn page(&self) -> Window {
        Window { x: 0, y: 0, w: self.w, h: self.h }
    }

    /// Area coverage of any shape.
    fn general(&mut self, lines: &[Line], rule: Rule, line: bool) -> Done {
        let window = coverage::bounds(lines, self.page());
        self.work += window.w * window.h;
        if self.work > TRIAL && !self.certain {
            return Err(Odd);
        }
        self.shapes(line)?;
        let (min, max) = extent(lines.iter().flat_map(|l| &l.points));
        if window.w == 0 || window.h == 0 || !self.within(min, max)? {
            return Ok(());
        }
        let shares = coverage::fill(lines, rule, window).ok_or(Odd)?;
        let (x0, y0) = (window.x as usize, window.y as usize);
        self.patch(Area { x0, y0, x1: x0 + window.w, y1: y0 + window.h }, &shares);
        Ok(())
    }

    /// Shares that must not be added to those of the same shape.
    fn patch(&mut self, area: Area, shares: &[f32]) {
        if !self.shapes.alone(area) {
            self.close_shapes();
            self.shapes.alone(area);
        }
        self.shapes.patch(area, shares.iter().copied());
    }

    fn fill(&mut self, rule: Rule) -> Done {
        self.need(bits::CTM | bits::CLIPS);
        let ctm = self.state.ctm;
        let quad = four_sides(&self.path).map(|q| q.map(|p| ctm.apply(p.0, p.1)));
        if let Some(q) = quad
            && covers(&q, self.page())
        {
            self.need(bits::FILL);
            let colour = self.state.fill.ok_or(Odd)?;
            if self.state.clips > 0 {
                self.events.push(Event::Flood(colour));
                return Ok(());
            }
            self.shapes(false)?;
            if let Some(frame) = self.state.frame {
                self.shapes.quad(&corners(frame));
            } else {
                self.close_shapes();
                self.layer.cover(colour);
            }
            return Ok(());
        }
        if let Some(q) = quad {
            self.shapes(false)?;
            let (min, max) = extent(&q);
            if self.within(min, max)? {
                self.shapes.quad(&q);
            }
            return Ok(());
        }
        if self.is_dry() {
            return self.shapes(false).map(drop);
        }
        let mut lines = std::mem::take(&mut self.lines);
        flatten_into(&mut lines, &self.path, &ctm, 0.02, None).ok_or(Odd)?;
        let small = if let [line] = lines.as_slice() { self.small(line)? } else { false };
        if !small {
            self.general(&lines, rule, false)?;
        }
        self.lines = lines;
        Ok(())
    }

    /// Fills a small polygon that goes around its middle once, which both rules fill the same. `false` if it is none.
    fn small(&mut self, line: &Line) -> Result<bool, Odd> {
        let points = &line.points;
        let (min, max) = extent(points);
        if !around_once(points, ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0)) {
            return Ok(false);
        }
        self.shapes(false)?;
        if !self.within(min, max)? {
            return Ok(true);
        }
        Ok(self.cell(std::slice::from_ref(line), min, max, true))
    }

    /// Adds outlines that do not overlap, if they fit in a small patch on the page.
    fn cell(&mut self, lines: &[Line], min: Point, max: Point, alone: bool) -> bool {
        let (x0, y0) = (min.0.floor(), min.1.floor());
        let (w, h) = (max.0.floor() - x0 + 1.0, max.1.floor() - y0 + 1.0);
        if !(x0 >= 0.0 && y0 >= 0.0 && x0 + w <= self.w as f64 && y0 + h <= self.h as f64 && w <= PATCH as f64 && h <= PATCH as f64) {
            return false;
        }
        let (w, h) = (w as usize, h as usize);
        let mut sums = [0f32; (PATCH + 1) * PATCH];
        let sums = &mut sums[..(w + 1) * h];
        for line in lines {
            accumulate(&line.points, (x0, y0), w + 1, sums);
        }
        for row in sums.chunks_exact_mut(w + 1) {
            let mut sum = 0.0;
            for v in row {
                sum += *v;
                *v = sum.abs().min(1.0);
            }
        }
        let (x0, y0) = (x0 as usize, y0 as usize);
        let area = Area { x0, y0, x1: x0 + w, y1: y0 + h };
        if alone && !self.shapes.alone(area) {
            self.close_shapes();
            self.shapes.alone(area);
        }
        self.shapes.patch(area, sums.chunks_exact(w + 1).flat_map(|row| row[..w].iter().copied()));
        true
    }

    fn pen(&mut self) -> Option<&Pen> {
        let (width, ctm) = (self.state.stroke.width, self.state.ctm);
        let same = |m: &Matrix| (m.a, m.b, m.c, m.d) == (ctm.a, ctm.b, ctm.c, ctm.d);
        if !self.pen.as_ref().is_some_and(|(_, w, m)| *w == width && same(m)) {
            self.pen = Pen::new(width, &ctm).map(|p| (p, width, ctm));
        }
        self.pen.as_ref().map(|p| &p.0)
    }

    /// Whether strokes are too thin to have two edges, without dashes.
    fn thin(&mut self) -> bool {
        self.need(bits::CTM | bits::WIDTH | bits::DASH | bits::CAP);
        let width = self.state.stroke.width;
        width > 0.0 && width * self.state.ctm.stretch().0 < THIN && self.state.dash.is_none()
    }

    fn stroke(&mut self) -> Done {
        self.need(bits::CTM | bits::STROKE);
        let ctm = self.state.ctm;
        let s = self.state.stroke;
        // MuPDF decides what to do with a line that has no width.
        if !(s.width > 0.0) {
            return Err(Odd);
        }
        self.shapes(true)?;
        let stretch = ctm.stretch().0;
        if self.state.dash.as_ref().is_some_and(|dash| dash.tint(s.width, s.cap, stretch).is_some()) {
            return Err(Odd);
        }
        if self.is_dry() {
            return Ok(());
        }
        if self.state.dash.is_none()
            && s.width * stretch >= THIN
            && let &[Segment::Move(a), Segment::Line(b)] = self.path.as_slice()
            && self.segment(a, b)?
        {
            return Ok(());
        }
        if self.thin() && self.state.frame.is_none() {
            hairlines(&mut self.shapes, &ctm, &s, &self.path);
            return Ok(());
        }
        // The pen is round in the path's own space.
        let tolerance = 0.02 / stretch;
        let mut lines = flatten(&self.path, &Matrix::IDENTITY, tolerance).ok_or(Odd)?;
        if let Some(dash) = &self.state.dash {
            lines = dash.cut(&lines).ok_or(Odd)?;
        }
        if s.width * stretch <= 1.0 {
            for line in &lines {
                self.bundle(line)?;
            }
            return Ok(());
        }
        let mut outline = stroke(&lines, &s, tolerance);
        for p in outline.iter_mut().flat_map(|l| &mut l.points) {
            *p = ctm.apply(p.0, p.1);
        }
        self.general(&outline, Rule::NonZero, true)
    }

    /// A single segment, if it is easy to draw.
    fn segment(&mut self, a: Point, b: Point) -> Result<bool, Odd> {
        let (ctm, s) = (self.state.ctm, self.state.stroke);
        let (p, q) = (ctm.apply(a.0, a.1), ctm.apply(b.0, b.1));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        let across = |r: f64| (-dy / len * r * ctm.a + dx / len * r * ctm.c, -dy / len * r * ctm.b + dx / len * r * ctm.d);
        if s.cap == Cap::Round {
            if self.pen().is_none() {
                return Ok(false);
            }
            let Some((pen, ..)) = &self.pen else { return Err(Odd) };
            let half = pen.half;
            let min = (p.0.min(q.0) - half.0, p.1.min(q.1) - half.1);
            let max = (p.0.max(q.0) + half.0, p.1.max(q.1) + half.1);
            if !self.within(min, max)? {
                return Ok(true);
            }
            // A segment that ends where it began, as far as anyone can see.
            if (p.0 - q.0).abs().max((p.1 - q.1).abs()) < 1.0 / 64.0 {
                self.shapes.dot(((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0), pen);
                return Ok(true);
            }
            let (nx, ny) = across(s.width / 2.0);
            self.shapes.dot(p, pen);
            self.shapes.dot(q, pen);
            self.shapes.quad(&[(p.0 + nx, p.1 + ny), (p.0 - nx, p.1 - ny), (q.0 - nx, q.1 - ny), (q.0 + nx, q.1 + ny)]);
            return Ok(true);
        }
        // Other caps paint nothing without a direction.
        if len == 0.0 {
            return Ok(true);
        }
        let long = if s.cap == Cap::Square { len + s.width } else { len };
        if long * ctm.stretch().0 >= THIN {
            return Ok(false);
        }
        // Much shorter than wide, it is a hairline across.
        let middle = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (nx, ny) = across(s.width / 2.0);
        let (from, to) = ((middle.0 - nx, middle.1 - ny), (middle.0 + nx, middle.1 + ny));
        let (min, max) = extent(&[from, to]);
        if self.within(min, max)? {
            self.shapes.hairline(from, to, long * s.width * ctm.det().abs());
        }
        Ok(true)
    }

    /// A stroke up to a pixel wide, as hairlines side by side.
    fn bundle(&mut self, line: &Line) -> Done {
        let (ctm, s) = (self.state.ctm, self.state.stroke);
        let count = (s.width * ctm.stretch().0 / THIN).ceil().max(1.0);
        let mut points = line.points.clone();
        points.dedup();
        if line.closed && points.len() > 1 {
            points.extend(points.first().copied().filter(|p| points.last() != Some(p)));
        }
        if points.len() < 2 {
            let round = s.cap == Cap::Round && (line.closed || line.points.len() > 1);
            return if round && self.pen().is_some() { self.segment(points[0], points[0]).map(drop) } else { Ok(()) };
        }
        let ends = points.len() - 2;
        for (i, w) in points.windows(2).enumerate() {
            let (mut a, mut b) = (w[0], w[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            let (dx, dy) = (dx / len, dy / len);
            // As much longer as the cap has area.
            let cap = match s.cap {
                Cap::Butt => 0.0,
                Cap::Square => s.width / 2.0,
                Cap::Round => s.width * std::f64::consts::FRAC_PI_8,
            };
            if !line.closed && i == 0 {
                a = (a.0 - dx * cap, a.1 - dy * cap);
            }
            if !line.closed && i == ends {
                b = (b.0 + dx * cap, b.1 + dy * cap);
            }
            let half = (-dy * s.width / 2.0, dx * s.width / 2.0);
            let corners = [(a.0 + half.0, a.1 + half.1), (b.0 + half.0, b.1 + half.1), (b.0 - half.0, b.1 - half.1), (a.0 - half.0, a.1 - half.1)];
            if let Some(sides) = upright(corners.map(|p| ctm.apply(p.0, p.1))) {
                if self.within((sides[0], sides[1]), (sides[2], sides[3]))? {
                    self.shapes.upright(sides);
                }
                continue;
            }
            let area = (b.0 - a.0).hypot(b.1 - a.1) * s.width * ctm.det().abs() / count;
            for k in 0..count as usize {
                let off = ((k as f64 + 0.5) / count - 0.5) * s.width;
                let (ox, oy) = (-dy * off, dx * off);
                let (p, q) = (ctm.apply(a.0 + ox, a.1 + oy), ctm.apply(b.0 + ox, b.1 + oy));
                let (min, max) = extent(&[p, q]);
                if self.within(min, max)? {
                    self.shapes.hairline(p, q, area);
                }
            }
        }
        Ok(())
    }

    /// A cubic whose handles both coincide with endpoints traces the segment monotonically.
    /// Keep a point curve as a curve, since the stroke cap may matter.
    fn curve(&mut self, a: Option<Point>, b: Point, end: Point) -> Done {
        let from = match self.path.last().or_else(|| self.open.as_ref()?.last()) {
            Some(Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p)) => Some(*p),
            Some(Segment::Close) | None => None,
        };
        let a = a.or(from).ok_or(Odd)?;
        let straight = from.is_some_and(|p| p != end && (a == p || a == end) && (b == p || b == end));
        self.path.push(if straight { Segment::Line(end) } else { Segment::Curve(a, b, end) });
        Ok(())
    }

    /// Puts a path aside that is, or will be, too long for one piece.
    fn spill(&mut self) -> Done {
        if self.state.clips > 0 || self.state.frame.is_some() {
            return Err(Odd);
        }
        self.need(bits::CLIPS | bits::FRAME);
        let near = |p: &Point| p.0.abs() <= FAR && p.1.abs() <= FAR;
        let placed = self.path.iter().all(|s| match s {
            Segment::Move(p) | Segment::Line(p) => near(p),
            Segment::Curve(a, b, c) => near(a) && near(b) && near(c),
            Segment::Close => true,
        });
        if !placed {
            return Err(Odd);
        }
        self.open.get_or_insert_default().append(&mut self.path);
        Ok(())
    }

    /// How a long path that ends here is painted, if it can be.
    fn long(&mut self, fill: Option<Rule>, line: bool) -> Option<How> {
        self.need(bits::CTM);
        let ctm = self.state.ctm;
        // Then nothing can go wrong with it later.
        let near = ctm.stretch().0 <= FAR && ctm.e.abs().max(ctm.f.abs()) <= FAR;
        match fill {
            _ if !near || self.rule.is_some() || self.state.clips > 0 || self.state.frame.is_some() => None,
            Some(rule) if !line => {
                self.need(bits::FILL);
                self.state.fill.map(|colour| How { ctm, colour, kind: Kind::Fill(rule) })
            }
            None if line && self.thin() => {
                self.need(bits::LINE);
                self.state.line.map(|colour| How { ctm, colour, kind: Kind::Stroke(self.state.stroke) })
            }
            _ => None,
        }
    }

    /// Ends the path, painted or not.
    fn paint(&mut self, fill: Option<Rule>, line: bool) -> Done {
        if self.text.is_some() {
            return Err(Odd);
        }
        if self.open.is_some() {
            let how = self.long(fill, line);
            self.spill()?;
            let path = self.open.take().unwrap_or_default();
            if self.in_head {
                self.head = Some(how.map_or(Head::Other, |how| Head::Painted(path, how)));
                (self.in_head, self.rule) = (false, None);
                return Ok(());
            }
            let Some(How { ctm, kind: Kind::Stroke(stroke), .. }) = how else { return Err(Odd) };
            hairlines(self.shapes(true)?, &ctm, &stroke, &path);
            self.open_at = None;
            return Ok(());
        }
        // A path of one point paints nothing.
        if self.path.len() > 1 {
            if let Some(rule) = fill {
                self.fill(rule)?;
            }
            if line {
                self.stroke()?;
            }
        }
        if let Some(rule) = self.rule.take() {
            self.need(bits::CTM | bits::CLIPS | bits::FRAME);
            let ctm = self.state.ctm;
            if self.state.clips == 0
                && let Some(frame) = four_sides(&self.path).and_then(|q| upright(q.map(|p| ctm.apply(p.0, p.1))))
            {
                let [x0, y0, x1, y1] = self.state.frame.unwrap_or(frame);
                let frame = [x0.max(frame[0]), y0.max(frame[1]), x1.min(frame[2]), y1.min(frame[3])];
                if frame[0] >= frame[2] || frame[1] >= frame[3] {
                    return Err(Odd);
                }
                self.state.frame = Some(frame);
                self.set |= bits::FRAME;
                self.path.clear();
                self.chain = None;
                return Ok(());
            }
            let lines = flatten(&self.path, &ctm, 0.02).ok_or(Odd)?;
            if self.state.clips == 0 {
                self.close_layer();
                if let Some(frame) = self.state.frame {
                    let line = Line { points: corners(frame).to_vec(), closed: true };
                    self.events.push(Event::Clip(clip::Shape::new(&[line], Rule::NonZero, self.h)));
                }
            }
            self.events.push(Event::Clip(clip::Shape::new(&lines, rule, self.h)));
            self.state.clips += 1;
            self.set |= bits::CLIPS;
        }
        self.path.clear();
        Ok(())
    }

    /// Whether there is no state left to go back to. A guess, like everything taken from the states below.
    fn is_outside(&mut self) -> bool {
        let outside = self.stack.is_empty() && self.popped == self.outer.len() && self.state.clips == 0;
        if outside {
            self.used |= bits::STACK | bits::CLIPS;
        }
        outside
    }

    fn restore(&mut self) -> Done {
        self.need(bits::CLIPS);
        let clips = self.state.clips;
        if let Some((state, set)) = self.stack.pop() {
            (self.state, self.set) = (state, set);
        } else {
            let left = self.outer.len().checked_sub(self.popped + 1).ok_or(Odd)?;
            self.popped += 1;
            self.used |= bits::STACK;
            (self.state, self.set) = (self.outer[left].clone(), bits::ALL);
        }
        self.need(bits::CLIPS);
        if self.state.clips != clips {
            if self.state.clips != 0 {
                return Err(Odd);
            }
            self.events.push(Event::EndOfChain);
            self.chain = None;
        }
        Ok(())
    }

    fn show(&mut self, string: &[u8]) -> Done {
        self.need(bits::TEXT);
        let mut bytes = std::mem::take(&mut self.bytes);
        bytes.clear();
        unescape(string, &mut bytes)?;
        self.shapes(false)?;
        // The outlines of letters are not measured here.
        if self.state.frame.is_some() {
            return Err(Odd);
        }
        let t = self.state.text;
        let fonts = self.fonts;
        let font = fonts.get(t.font.ok_or(Odd)?).ok_or(Odd)?;
        let tm = self.text.ok_or(Odd)?.0;
        let wide = t.size * t.scale;
        let mut m = Matrix::new(wide, 0.0, 0.0, t.size, 0.0, t.rise).then(&tm).then(&self.state.ctm);
        let along = tm.then(&self.state.ctm);
        let mut moved = 0.0;
        let tiny = m.stretch().0 < TINY;
        let area = m.det().abs() as f32;
        for &code in &bytes {
            let glyph = font.glyphs.get(usize::from(code)).and_then(Option::as_ref).ok_or(Odd)?;
            if tiny {
                if glyph.area > 0.0 {
                    self.shapes.speck(m.apply(glyph.middle.0, glyph.middle.1), glyph.area * area);
                }
            } else if !glyph.lines.is_empty() {
                let mut lines = std::mem::take(&mut self.lines);
                lines.resize_with(glyph.lines.len(), Line::default);
                for (to, from) in lines.iter_mut().zip(&glyph.lines) {
                    to.points.clear();
                    to.points.extend(from.points.iter().map(|p| m.apply(p.0, p.1)));
                }
                let (min, max) = extent(lines.iter().flat_map(|l| &l.points));
                if !self.cell(&lines, min, max, false) {
                    let window = coverage::bounds(&lines, Window { x: 0, y: 0, w: self.w, h: self.h });
                    if window.w > 0 && window.h > 0 {
                        self.work += window.w * window.h;
                        let shares = coverage::fill(&lines, Rule::NonZero, window).ok_or(Odd)?;
                        let (x0, y0) = (window.x as usize, window.y as usize);
                        self.shapes.patch(Area { x0, y0, x1: x0 + window.w, y1: y0 + window.h }, shares.into_iter());
                    }
                }
                self.lines = lines;
            }
            let space = if code == 32 { t.word } else { 0.0 };
            let step = (glyph.advance * t.size + t.spacing + space) * t.scale;
            moved += step;
            (m.e, m.f) = (m.e + step * along.a, m.f + step * along.b);
        }
        if let Some(text) = &mut self.text {
            text.0 = Matrix::translate(moved, 0.0).then(&tm);
        }
        self.bytes = bytes;
        if self.work > TRIAL && !self.certain { Err(Odd) } else { Ok(()) }
    }

    fn next_line(&mut self, x: f64, y: f64) -> Done {
        let (tm, line) = self.text.as_mut().ok_or(Odd)?;
        *line = Matrix::translate(x, y).then(line);
        *tm = *line;
        Ok(())
    }
}

fn extent<'p>(points: impl IntoIterator<Item = &'p Point>) -> (Point, Point) {
    let none = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    points.into_iter().fold(none, |(min, max), p| ((min.0.min(p.0), min.1.min(p.1)), (max.0.max(p.0), max.1.max(p.1))))
}

fn corners([x0, y0, x1, y1]: [f64; 4]) -> [Point; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// The edges of a rectangle with sides along the pixels' own.
fn upright(q: [Point; 4]) -> Option<[f64; 4]> {
    let (min, max) = extent(&q);
    q.iter().all(|p| (p.0 == min.0 || p.0 == max.0) && (p.1 == min.1 || p.1 == max.1)).then_some([min.0, min.1, max.0, max.1])
}

/// The largest patch that [`Drawing::small`] fills, in pixels along each side.
const PATCH: usize = 16;

/// Draws a path as lines that only count by their area.
pub fn hairlines(lines: &mut Union, m: &Matrix, s: &Stroke, path: &[Segment]) {
    let (mut current, mut start) = (Point::default(), Point::default());
    path.iter().for_each(|step| hairline(lines, m, s, step, &mut current, &mut start));
}

/// One step of it.
fn hairline(lines: &mut Union, m: &Matrix, s: &Stroke, step: &Segment, current: &mut Point, start: &mut Point) {
    let mut to = |from: Point, to: Point| {
        let (p, q) = (m.apply(from.0, from.1), m.apply(to.0, to.1));
        let length = (to.0 - from.0).hypot(to.1 - from.1);
        if length > 0.0 {
            lines.hairline(p, q, length * s.width * m.det().abs());
        } else if s.cap == Cap::Round {
            lines.speck(p, (std::f64::consts::FRAC_PI_4 * s.width * s.width * m.det().abs()) as f32);
        }
    };
    match *step {
        Segment::Move(p) => (*current, *start) = (p, p),
        Segment::Line(p) => {
            to(*current, p);
            *current = p;
        }
        Segment::Curve(a, b, c) => {
            let o = *current;
            let bend = |p: Point, q: Point, r: Point| (p.0 - 2.0 * q.0 + r.0).hypot(p.1 - 2.0 * q.1 + r.1);
            let n = (0.75 * bend(o, a, b).max(bend(a, b, c)) * m.stretch().0 / 0.05).sqrt().ceil().clamp(1.0, 256.0);
            let mut from = o;
            for i in 1..=n as usize {
                let t = i as f64 / n;
                let u = 1.0 - t;
                let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                let p = (w0 * o.0 + w1 * a.0 + w2 * b.0 + w3 * c.0, w0 * o.1 + w1 * a.1 + w2 * b.1 + w3 * c.1);
                if p != from {
                    to(from, p);
                }
                from = p;
            }
            *current = c;
        }
        Segment::Close => {
            if current != start {
                to(*current, *start);
            }
            *current = *start;
        }
    }
}

/// A path of four straight sides, if it is convex: then both rules fill the same.
fn four_sides(path: &[Segment]) -> Option<[Point; 4]> {
    let (sides, close) = path.split_at_checked(4)?;
    let &[Segment::Move(a), Segment::Line(b), Segment::Line(c), Segment::Line(d)] = sides else { return None };
    match close {
        [] | [Segment::Close] => {}
        [Segment::Line(e)] | [Segment::Line(e), Segment::Close] if *e == a => {}
        _ => return None,
    }
    let q = [a, b, c, d];
    let turn = |i: usize| {
        let (o, p, r) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        (p.0 - o.0) * (r.1 - p.1) - (p.1 - o.1) * (r.0 - p.0)
    };
    let turns = [turn(0), turn(1), turn(2), turn(3)];
    (turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0)).then_some(q)
}

/// Whether a closed polygon goes around `middle` exactly once and always the same way: then it does not cross itself.
fn around_once(points: &[Point], middle: Point) -> bool {
    let quadrant = |p: Point| match (p.0 >= middle.0, p.1 >= middle.1) {
        (true, true) => 0i32,
        (false, true) => 1,
        (false, false) => 2,
        (true, false) => 3,
    };
    let Some(last) = points.last() else { return false };
    let (mut from, mut way, mut quarters) = (*last, 0.0, 0i32);
    for &p in points {
        let cross = (from.0 - middle.0) * (p.1 - middle.1) - (from.1 - middle.1) * (p.0 - middle.0);
        if p != from {
            if cross == 0.0 || cross * way < 0.0 {
                return false;
            }
            way = cross;
            let step = (quadrant(p) - quadrant(from)).rem_euclid(4);
            quarters += match step {
                3 => -1,
                2 if way < 0.0 => -2,
                s => s,
            };
        }
        from = p;
    }
    quarters.abs() == 4
}

/// Signed areas of a closed polygon, as differences along each row. `width` holds one more pixel than the polygon.
fn accumulate(points: &[Point], (x0, y0): Point, width: usize, sums: &mut [f32]) {
    let Some(last) = points.last() else { return };
    let mut from = (last.0 - x0, last.1 - y0);
    for p in points {
        let to = (p.0 - x0, p.1 - y0);
        let (a, b, dir) = if from.1 < to.1 { (from, to, 1.0) } else { (to, from, -1.0) };
        from = to;
        if a.1 == b.1 {
            continue;
        }
        let slope = (b.0 - a.0) / (b.1 - a.1);
        let mut x = a.0;
        let rows = sums.len() / width;
        for row in a.1 as usize..(b.1.ceil() as usize).min(rows) {
            let sums = &mut sums[row * width..][..width];
            let dy = (row as f64 + 1.0).min(b.1) - (row as f64).max(a.1);
            let next = x + slope * dy;
            let d = dy * dir;
            let (l, r) = if x < next { (x, next) } else { (next, x) };
            x = next;
            let (l, r) = (l.max(0.0), r.min((width - 1) as f64));
            let first = l as usize;
            let end = r.ceil() as usize;
            if end <= first + 1 {
                let mean = (l + r) / 2.0 - first as f64;
                sums[first] += (d * (1.0 - mean)) as f32;
                sums[(first + 1).min(width - 1)] += (d * mean) as f32;
            } else {
                // The edge crosses several pixels of the row: each gets the part of the area to the right of it.
                let per = 1.0 / (r - l);
                let mut before = 0.0;
                for cell in first..end {
                    let (from, to) = (l.max(cell as f64), r.min(cell as f64 + 1.0));
                    // The height gained in this pixel, and the share of it that lies to the right within the pixel.
                    let gain = (to - from) * per;
                    let right = cell as f64 + 1.0 - (from + to) / 2.0;
                    sums[cell] += (d * (gain * right + before)) as f32;
                    before = gain * (1.0 - right);
                }
                sums[end.min(width - 1)] += (d * before) as f32;
            }
        }
    }
}

/// The operands in front of an operator.
struct Operands<'a> {
    numbers: [f64; 8],
    count: usize,
    /// A dictionary replaces its tag, but must not hide an optional-content tag.
    optional: bool,
    other: Option<Token<'a>>,
    more: bool,
}

impl<'a> Operands<'a> {
    fn clear(&mut self) {
        (self.count, self.other, self.more, self.optional) = (0, None, false, false);
    }

    fn numbers<const N: usize>(&self) -> Result<[f64; N], Odd> {
        match self.numbers.first_chunk::<N>() {
            Some(n) if self.count == N && self.other.is_none() => Ok(*n),
            _ => Err(Odd),
        }
    }

    fn name(&self) -> Result<&'a [u8], Odd> {
        match self.other {
            Some(Token::Name(name)) if self.count == 0 && !self.more => Ok(name),
            _ => Err(Odd),
        }
    }

    fn string(&self, numbers: usize) -> Result<&'a [u8], Odd> {
        match self.other {
            Some(Token::String(s)) if self.count == numbers && !self.more => Ok(s),
            _ => Err(Odd),
        }
    }

    fn colour(&self, components: usize) -> Result<[f32; 3], Odd> {
        let part = |v: f64| v.clamp(0.0, 1.0) as f32;
        match components {
            1 => self.numbers::<1>().map(|[v]| [part(v); 3]),
            3 => self.numbers::<3>().map(|v| v.map(part)),
            _ => Err(Odd),
        }
    }
}

/// Everything needed to draw a piece.
pub struct Task<'a> {
    pub data: &'a [u8],
    pub part: Range<usize>,
    /// It begins in the middle of a path.
    pub inside: bool,
    pub state: &'a State,
    pub outer: &'a [State],
    /// Both of these are right, not guesses.
    pub certain: bool,
    pub fonts: &'a [Arc<Font>],
    pub names: &'a [Vec<u8>],
    pub w: usize,
    pub h: usize,
    /// Reads, but draws nothing: only the end matters.
    pub dry: bool,
}

/// Draws a piece of content. A font without a table is [`End::Unfit`] too, and its name comes along.
pub fn draw(task: &Task, missing: &mut Option<Vec<u8>>) -> Piece {
    let size = if task.dry { 0 } else { 1 };
    let (w, h) = (task.w * size, task.h * size);
    let mut d = Drawing {
        w,
        h,
        fonts: task.fonts,
        outer: task.outer,
        state: task.state.clone(),
        set: 0,
        used: 0,
        stack: Vec::new(),
        popped: 0,
        events: Vec::new(),
        shapes: Union::new(w, h),
        colour: None,
        layer: Layer::new(w, h),
        pen: None,
        path: Vec::with_capacity(64),
        rule: None,
        open: task.inside.then(Vec::new),
        open_at: None,
        head: None,
        in_head: task.inside,
        chain: None,
        work: 0,
        certain: task.certain,
        text: None,
        bytes: Vec::new(),
        lines: Vec::new(),
    };
    let mut lexer = Lexer { data: task.data, at: task.part.start };
    let mut args = Operands { numbers: [0.0; 8], count: 0, other: None, more: false, optional: false };
    // The last place where nothing was begun: no path, text or chain.
    let mut clean = task.part.start;
    let mut path_at = task.part.start;
    // The last operator belongs in a path or text object.
    let mut inner = false;
    let end = loop {
        lexer.skip();
        if args.count == 0 && args.other.is_none() {
            let begun = !d.path.is_empty() || d.open.is_some();
            if !begun && d.text.is_none() && d.rule.is_none() {
                clean = lexer.at;
            }
            if lexer.at >= task.part.end {
                if task.dry {
                    break End::There(lexer.at);
                }
                if lexer.at > task.part.end {
                    break End::Past(clean);
                }
                // A long path may go on in the next piece.
                let fine = d.text.is_none() && d.rule.is_none() && (!begun || d.spill().is_ok());
                break if fine { End::There(lexer.at) } else { End::Unfit(clean, lexer.at) };
            }
            if !begun {
                path_at = lexer.at;
            }
        }
        let step = match lexer.here() {
            Ok(Token::Number(v)) => {
                if args.count == args.numbers.len() {
                    Err(Odd)
                } else {
                    args.numbers[args.count] = v;
                    args.count += 1;
                    continue;
                }
            }
            Ok(Token::Word(word)) => {
                if d.chain.is_none() && d.rule.is_none() && matches!(word, b"W" | b"W*") && d.state.clips == 0 {
                    d.chain = Some(d.mark(path_at));
                }
                if word == b"Q" && clean == lexer.at - 1 && d.is_outside() {
                    break End::Out(clean, lexer.at);
                }
                let done = operator(&mut d, word, &args, task, missing);
                args.clear();
                inner = matches!(word, b"l" | b"c" | b"v" | b"y" | b"h" | b"Td" | b"TD" | b"Tm" | b"T*" | b"Tj" | b"TJ" | b"'" | b"\"");
                done
            }
            // Nobody can tell where the next operator ends.
            Ok(Token::End) | Err(Odd) => break End::Unfit(clean, clean),
            Ok(other) => {
                args.optional |= matches!(other, Token::Name(b"OC") | Token::Strange);
                args.more |= args.other.is_some();
                args.other = Some(other);
                continue;
            }
        };
        if step.is_err() {
            break End::Unfit(clean, if task.dry { behind(&mut lexer, inner || d.text.is_some() || !d.path.is_empty()).unwrap_or(clean) } else { lexer.at });
        }
        if d.path.len() >= LONG {
            if d.open.is_none() {
                d.open_at = Some(d.mark(path_at));
            }
            if task.dry {
                d.path.truncate(2);
            } else if d.spill().is_err() {
                // If only a clip is in the way, it can go on from here once the reader has set that.
                let clipped = d.state.clips > 0 || d.state.frame.is_some();
                break End::Unfit(clean, if clipped { path_at } else { lexer.at });
            }
        }
    };
    finish(d, end, path_at)
}

/// Behind an operator that does not fit, and behind the path or text object it is in.
fn behind(lexer: &mut Lexer, inside: bool) -> Option<usize> {
    if !inside {
        return Some(lexer.at);
    }
    loop {
        match lexer.next() {
            Ok(Token::Word(word)) if ends(word) || word == b"BI" => return Some(lexer.at),
            Ok(Token::End) | Err(Odd) => return None,
            _ => {}
        }
    }
}

/// Whether nothing is begun behind this operator.
fn ends(word: &[u8]) -> bool {
    matches!(word, b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" | b"Q" | b"ET")
}

fn finish(mut d: Drawing, end: End, path_at: usize) -> Piece {
    let tail = match d.open.take() {
        Some(lines) if d.in_head => {
            d.head = Some(Head::Open(lines));
            None
        }
        Some(lines) => {
            let mark = d.open_at.take().unwrap_or_else(|| d.mark(path_at));
            Some((lines, mark))
        }
        None => None,
    };
    // The last shapes may belong with those after the piece.
    if let Some(colour) = d.colour
        && !d.shapes.is_empty()
    {
        if !d.layer.is_empty() {
            let layer = std::mem::replace(&mut d.layer, Layer::new(d.w, d.h));
            d.events.push(Event::Layer(layer));
        }
        d.events.push(Event::Shapes(d.shapes, colour));
    } else if !d.layer.is_empty() {
        d.events.push(Event::Layer(d.layer));
    }
    Piece {
        end,
        events: d.events,
        used: d.used,
        set: d.set,
        state: d.state,
        popped: d.popped,
        pushed: d.stack,
        head: d.head,
        tail,
        chain: d.chain,
    }
}

/// One operator (ISO 32000, annex A). Those that change nothing on the page are passed over.
fn operator(d: &mut Drawing, word: &[u8], args: &Operands, task: &Task, missing: &mut Option<Vec<u8>>) -> Done {
    let drawing = d.path.last().is_some() || d.open.is_some();
    match word {
        b"m" => {
            let [x, y] = args.numbers()?;
            // Of several in a row only the last counts.
            if let Some(Segment::Move(p)) = d.path.last_mut() {
                *p = (x, y);
            } else {
                d.path.push(Segment::Move((x, y)));
            }
        }
        b"l" if drawing => {
            let [x, y] = args.numbers()?;
            d.path.push(Segment::Line((x, y)));
        }
        b"c" if drawing => {
            let [a, b, c, e, x, y] = args.numbers()?;
            d.curve(Some((a, b)), (c, e), (x, y))?;
        }
        b"v" if drawing => {
            let [c, e, x, y] = args.numbers()?;
            d.curve(None, (c, e), (x, y))?;
        }
        b"y" if drawing => {
            let [a, b, x, y] = args.numbers()?;
            d.curve(Some((a, b)), (x, y), (x, y))?;
        }
        b"h" if drawing => {
            args.numbers::<0>()?;
            d.path.push(Segment::Close);
        }
        b"re" => {
            let [x, y, w, h] = args.numbers()?;
            if matches!(d.path.last(), Some(Segment::Move(_))) {
                d.path.pop();
            }
            let (x1, y1) = (x + w, y + h);
            d.path.extend([Segment::Move((x, y)), Segment::Line((x1, y)), Segment::Line((x1, y1)), Segment::Line((x, y1)), Segment::Close]);
        }
        b"S" => d.paint(None, true)?,
        b"s" => {
            d.path.push(Segment::Close);
            d.paint(None, true)?;
        }
        b"f" | b"F" => d.paint(Some(Rule::NonZero), false)?,
        b"f*" => d.paint(Some(Rule::EvenOdd), false)?,
        b"B" => d.paint(Some(Rule::NonZero), true)?,
        b"B*" => d.paint(Some(Rule::EvenOdd), true)?,
        b"b" | b"b*" => {
            d.path.push(Segment::Close);
            d.paint(Some(if word == b"b" { Rule::NonZero } else { Rule::EvenOdd }), true)?;
        }
        b"n" => d.paint(None, false)?,
        b"W" | b"W*" => {
            args.numbers::<0>()?;
            if d.path.len() < 3 {
                return Err(Odd);
            }
            d.rule = Some(if word == b"W" { Rule::NonZero } else { Rule::EvenOdd });
        }
        // Nothing else belongs in a path.
        _ if drawing => return Err(Odd),
        b"q" => {
            if d.stack.len() > 1000 {
                return Err(Odd);
            }
            d.stack.push((d.state.clone(), d.set));
        }
        b"Q" => {
            if d.text.is_some() {
                return Err(Odd);
            }
            d.restore()?;
        }
        b"cm" => {
            let [a, b, c, e, x, y] = args.numbers()?;
            d.need(bits::CTM);
            d.state.ctm = Matrix::new(a, b, c, e, x, y).then(&d.state.ctm);
            d.set |= bits::CTM;
            if !d.state.ctm.is_finite() || d.state.ctm.det() == 0.0 || d.text.is_some() {
                return Err(Odd);
            }
        }
        b"w" => {
            [d.state.stroke.width] = args.numbers()?;
            d.set |= bits::WIDTH;
        }
        b"J" => {
            d.state.stroke.cap = match args.numbers()? {
                [0.0] => Cap::Butt,
                [1.0] => Cap::Round,
                [2.0] => Cap::Square,
                _ => return Err(Odd),
            };
            d.set |= bits::CAP;
        }
        b"j" => {
            d.state.stroke.join = match args.numbers()? {
                [0.0] => Join::Miter,
                [1.0] => Join::Round,
                [2.0] => Join::Bevel,
                _ => return Err(Odd),
            };
            d.set |= bits::JOIN;
        }
        b"M" => {
            [d.state.stroke.miter] = args.numbers()?;
            d.set |= bits::MITER;
        }
        b"d" => {
            let (Some(Token::Array(array)), 1, false) = (args.other, args.count, args.more) else { return Err(Odd) };
            let mut lengths = Vec::new();
            let mut inside = Lexer { data: &array[1..array.len() - 1], at: 0 };
            loop {
                match inside.next()? {
                    Token::Number(v) => lengths.push(v),
                    Token::End => break,
                    _ => return Err(Odd),
                }
            }
            d.state.dash = if lengths.is_empty() { None } else { Some(Dash::new(&lengths, args.numbers[0]).ok_or(Odd)?) };
            d.set |= bits::DASH;
        }
        b"rg" => set_fill(d, 3, args.colour(3)?),
        b"g" => set_fill(d, 1, args.colour(1)?),
        b"RG" => set_line(d, 3, args.colour(3)?),
        b"G" => set_line(d, 1, args.colour(1)?),
        b"cs" => set_fill(d, components(args.name()?)?, [0.0; 3]),
        b"CS" => set_line(d, components(args.name()?)?, [0.0; 3]),
        b"sc" | b"scn" => {
            d.need(bits::FILL_SPACE);
            set_fill(d, d.state.fill_space, args.colour(d.state.fill_space)?);
        }
        b"SC" | b"SCN" => {
            d.need(bits::LINE_SPACE);
            set_line(d, d.state.line_space, args.colour(d.state.line_space)?);
        }
        b"BT" => {
            args.numbers::<0>()?;
            if d.text.is_some() {
                return Err(Odd);
            }
            d.text = Some((Matrix::IDENTITY, Matrix::IDENTITY));
        }
        b"ET" => {
            args.numbers::<0>()?;
            d.text.take().ok_or(Odd)?;
        }
        b"Tf" => {
            let (Some(Token::Name(name)), 1, false) = (args.other, args.count, args.more) else { return Err(Odd) };
            let font = task.names.iter().position(|n| n == name);
            if font.is_none() {
                *missing = Some(name.to_vec());
                return Err(Odd);
            }
            d.state.text.font = font;
            d.state.text.size = args.numbers[0];
            d.set |= bits::FONT;
        }
        b"Tc" => {
            [d.state.text.spacing] = args.numbers()?;
            d.set |= bits::SPACING;
        }
        b"Tw" => {
            [d.state.text.word] = args.numbers()?;
            d.set |= bits::WORD;
        }
        b"Tz" => {
            let [percent] = args.numbers()?;
            d.state.text.scale = percent / 100.0;
            d.set |= bits::SCALE;
        }
        b"TL" => {
            [d.state.text.leading] = args.numbers()?;
            d.set |= bits::LEADING;
        }
        b"Ts" => {
            [d.state.text.rise] = args.numbers()?;
            d.set |= bits::RISE;
        }
        b"Td" => {
            let [x, y] = args.numbers()?;
            d.next_line(x, y)?;
        }
        b"TD" => {
            let [x, y] = args.numbers()?;
            d.state.text.leading = -y;
            d.set |= bits::LEADING;
            d.next_line(x, y)?;
        }
        b"Tm" => {
            let [a, b, c, e, x, y] = args.numbers()?;
            let m = Matrix::new(a, b, c, e, x, y);
            *d.text.as_mut().ok_or(Odd)? = (m, m);
        }
        b"T*" => {
            args.numbers::<0>()?;
            d.need(bits::LEADING);
            d.next_line(0.0, -d.state.text.leading)?;
        }
        b"Tj" => d.show(args.string(0)?)?,
        b"'" => {
            d.need(bits::LEADING);
            d.next_line(0.0, -d.state.text.leading)?;
            d.show(args.string(0)?)?;
        }
        b"TJ" => {
            let (Some(Token::Array(array)), 0, false) = (args.other, args.count, args.more) else { return Err(Odd) };
            let mut inside = Lexer { data: &array[1..array.len() - 1], at: 0 };
            loop {
                match inside.next()? {
                    Token::String(s) => d.show(s)?,
                    Token::Number(v) => {
                        d.need(bits::FONT | bits::SCALE);
                        let (size, scale) = (d.state.text.size, d.state.text.scale);
                        let (tm, _) = d.text.as_mut().ok_or(Odd)?;
                        *tm = Matrix::translate(-v / 1000.0 * size * scale, 0.0).then(tm);
                    }
                    Token::End => break,
                    _ => return Err(Odd),
                }
            }
        }
        // Marked content paints nothing itself, but a layer can hide what is in it.
        b"BMC" | b"MP" if args.name()? != b"OC" => {}
        b"BDC" | b"DP" if !args.optional => match args.other {
            Some(Token::Dictionary(_)) => {}
            _ => return Err(Odd),
        },
        b"EMC" | b"ri" => {}
        _ => return Err(Odd),
    }
    Ok(())
}

fn components(name: &[u8]) -> Result<usize, Odd> {
    match name {
        b"DeviceGray" => Ok(1),
        b"DeviceRGB" => Ok(3),
        _ => Err(Odd),
    }
}

fn set_fill(d: &mut Drawing, space: usize, colour: [f32; 3]) {
    (d.state.fill, d.state.fill_space) = (Some(colour), space);
    d.set |= bits::FILL | bits::FILL_SPACE;
}

fn set_line(d: &mut Drawing, space: usize, colour: [f32; 3]) {
    (d.state.line, d.state.line_space) = (Some(colour), space);
    d.set |= bits::LINE | bits::LINE_SPACE;
}

/// The places from `from` on where a piece can begin: behind an operator that ends something, and, with `true`, where the
/// next part of a long path may begin. They are only guesses: whoever draws what is before one finds out.
fn starts(data: &[u8], from: usize) -> impl Iterator<Item = (usize, bool)> {
    // Wherever this is, a word ends at the next space.
    let at = data[from..].iter().position(|c| super::lex::is_space(*c)).map_or(data.len(), |n| from + n);
    let mut lexer = Lexer { data, at };
    // The first operator may have lost some of its operands. Behind it there may still be the rest of a string.
    let mut operands = None;
    std::iter::from_fn(move || {
        loop {
            let Token::Word(word) = lexer.next().ok().filter(|t| *t != Token::End)? else { continue };
            lexer.skip();
            let part = operands.replace(lexer.at);
            if ends(word) {
                return Some((lexer.at, false));
            }
            if let Some(part) = part.filter(|_| matches!(word, b"m" | b"re")) {
                return Some((part, true));
            }
        }
    })
}

/// The next one, inside of a path only if that goes on for a long time.
pub fn next_start(data: &[u8], from: usize) -> Option<(usize, bool)> {
    let mut near = starts(&data[..data.len().min(from + (1 << 16))], from);
    let first = near.next()?;
    if first.1 { near.find(|s| !s.1).or(Some(first)) } else { Some(first) }
}

/// The last one, inside of a path only if there is no other.
pub fn last_start(data: &[u8], from: usize) -> Option<(usize, bool)> {
    let (mut whole, mut inside) = (None, None);
    for start in starts(data, from) {
        *(if start.1 { &mut inside } else { &mut whole }) = Some(start);
    }
    whole.or(inside)
}
