//! Markup tools: what each tool makes, the shapes' geometry, sketch
//! recognition, and hit testing for selecting, moving and resizing.

use prev_pdf::annotation::{Annotation, Kind, LineEnd, NOTE_ICON, Style, TextMarkup, new_id};
use prev_pdf::geometry::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Rectangle,
    RoundedRectangle,
    Oval,
    Line,
    Arrow,
    Star,
    Polygon,
    SpeechBubble,
    Loupe,
    Mask,
}

impl Shape {
    pub const ALL: [Shape; 10] = [
        Shape::Rectangle,
        Shape::RoundedRectangle,
        Shape::Oval,
        Shape::Line,
        Shape::Arrow,
        Shape::Star,
        Shape::Polygon,
        Shape::SpeechBubble,
        Shape::Loupe,
        Shape::Mask,
    ];

    /// The shape's name in the interface.
    pub fn label(self) -> String {
        match self {
            Shape::Rectangle => crate::fl!("markup-shape-rectangle"),
            Shape::RoundedRectangle => crate::fl!("markup-shape-rounded-rectangle"),
            Shape::Oval => crate::fl!("markup-shape-oval"),
            Shape::Line => crate::fl!("markup-shape-line"),
            Shape::Arrow => crate::fl!("markup-shape-arrow"),
            Shape::Star => crate::fl!("markup-shape-star"),
            Shape::Polygon => crate::fl!("markup-shape-polygon"),
            Shape::SpeechBubble => crate::fl!("markup-shape-speech-bubble"),
            Shape::Loupe => crate::fl!("markup-shape-loupe"),
            Shape::Mask => crate::fl!("markup-shape-mask"),
        }
    }

    /// The subject saved in the file, which stays in English: prev reads
    /// it back to tell loupes and masks from other stamps.
    pub fn subject(self) -> &'static str {
        match self {
            Shape::Rectangle => "Rectangle",
            Shape::RoundedRectangle => "Rounded Rectangle",
            Shape::Oval => "Oval",
            Shape::Line => "Line",
            Shape::Arrow => "Arrow",
            Shape::Star => "Star",
            Shape::Polygon => "Polygon",
            Shape::SpeechBubble => "Speech Bubble",
            Shape::Loupe => "Loupe",
            Shape::Mask => "Mask",
        }
    }

    /// Whether dragging draws from one point to another rather than a box.
    pub fn is_line(self) -> bool {
        matches!(self, Shape::Line | Shape::Arrow)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Selects text, annotations and form fields.
    Select,
    /// Selects an area of a page, to copy as an image.
    Area,
    Sketch,
    Draw,
    Eraser,
    Shape(Shape),
    TextBox,
    Highlight(TextMarkup),
    Note,
    /// Marks areas for redaction.
    Redact,
}

impl Tool {
    pub fn has_markup_colors(self) -> bool {
        !matches!(self, Tool::Eraser | Tool::Redact)
    }

    /// Whether the tool stays on after one use, so repeated grading or
    /// annotation stays fluid until Esc or Select is chosen.
    pub fn is_sticky(self) -> bool {
        !matches!(self, Tool::Select)
    }
}

/// Where on a selected annotation a drag started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    Body,
    /// A corner or edge of the bounding box: -1, 0 or 1 on each axis.
    Edge {
        x: i8,
        y: i8,
    },
    LineStart,
    LineEnd,
}

/// Extra reach around thin annotations and handles, in points.
pub const HIT_SLOP: f32 = 4.0;
/// Handle size on screen is fixed; in points it depends on the zoom.
pub const HANDLE_PIXELS: f32 = 8.0;
/// Size of a shape made by clicking without dragging.
pub const DEFAULT_SHAPE: f32 = 100.0;
pub const NOTE_SIZE: f32 = NOTE_ICON;

/// The box the selection draws and the handles resize: an annotation's
/// own outline, which a thick line straddles, as a drawing app frames a
/// shape; for a note, just its icon.
pub fn frame(annotation: &Annotation) -> Rect {
    let rect = annotation.rect;
    match annotation.kind {
        Kind::Note => Rect::new(
            rect.x0,
            rect.y0,
            rect.x0 + rect.width().min(NOTE_ICON),
            rect.y0 + rect.height().min(NOTE_ICON),
        ),
        _ => annotation.frame(),
    }
}

pub fn normalized(a: Point, b: Point) -> Rect {
    Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
}

pub(super) fn expand(rect: Rect, by: f32) -> Rect {
    Rect::new(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by)
}

fn distance_to_segment(point: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((point.x - a.x) * dx + (point.y - a.y) * dy) / length).clamp(0.0, 1.0)
    };
    let (x, y) = (a.x + t * dx, a.y + t * dy);
    ((point.x - x).powi(2) + (point.y - y).powi(2)).sqrt()
}

/// Bounds belong to one page snapshot. Moving the page or sharing a view
/// keeps them together. Even an optimistic in-place drag invalidates them
/// before handing out a mutable reference.
#[derive(Clone, Default, Debug)]
pub struct CachedMarkup {
    page: prev_pdf::worker::PageMarkup,
    frames: std::cell::OnceCell<Vec<Rect>>,
}

impl From<prev_pdf::worker::PageMarkup> for CachedMarkup {
    fn from(page: prev_pdf::worker::PageMarkup) -> Self {
        Self {
            page,
            frames: Default::default(),
        }
    }
}

impl std::ops::Deref for CachedMarkup {
    type Target = prev_pdf::worker::PageMarkup;

    fn deref(&self) -> &Self::Target {
        &self.page
    }
}

impl std::ops::DerefMut for CachedMarkup {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.frames.take();
        &mut self.page
    }
}

impl CachedMarkup {
    fn framed(&self) -> impl DoubleEndedIterator<Item = (&Annotation, Rect)> {
        let frames = self
            .frames
            .get_or_init(|| self.annotations.iter().map(frame).collect());
        self.annotations.iter().zip(frames.iter().copied())
    }

    pub(super) fn hit(&self, point: Point, slop: f32) -> Option<&Annotation> {
        self.framed().rev().find_map(|(note, bounds)| {
            (note.kind.is_editable() && !is_mask(note) && hits_in(note, bounds, point, slop))
                .then_some(note)
        })
    }

    pub(super) fn erased_by(
        &self,
        a: Point,
        b: Point,
        slop: f32,
    ) -> impl DoubleEndedIterator<Item = &Annotation> {
        self.framed().filter_map(move |(note, bounds)| {
            eraser_hits_in(note, bounds, a, b, slop).then_some(note)
        })
    }
}

/// Whether `point` touches the annotation, with `slop` points of reach.
pub fn hits(annotation: &Annotation, point: Point, slop: f32) -> bool {
    hits_in(annotation, frame(annotation), point, slop)
}

fn hits_in(annotation: &Annotation, bounds: Rect, point: Point, slop: f32) -> bool {
    let reach = slop + annotation.style.line_width / 2.0;
    if !expand(bounds, reach).contains(point) {
        return false;
    }
    match &annotation.kind {
        Kind::Ink(strokes) => strokes.iter().any(|stroke| {
            stroke
                .windows(2)
                .any(|pair| distance_to_segment(point, pair[0], pair[1]) <= reach)
                || stroke.len() == 1 && distance_to_segment(point, stroke[0], stroke[0]) <= reach
        }),
        Kind::Line { start, end, .. } => distance_to_segment(point, *start, *end) <= reach,
        Kind::PolyLine(points) => points
            .windows(2)
            .any(|pair| distance_to_segment(point, pair[0], pair[1]) <= reach),
        // Filled or text-like annotations are hit anywhere inside.
        _ => true,
    }
}

/// The part of a pointer segment inside the given rectangle.
pub fn clip_segment(rect: Rect, a: Point, b: Point) -> Option<(Point, Point)> {
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for (start, end, low, high) in [(a.x, b.x, rect.x0, rect.x1), (a.y, b.y, rect.y0, rect.y1)] {
        let delta = end - start;
        if delta == 0.0 {
            if start < low || start > high {
                return None;
            }
            continue;
        }
        let first = (low - start) / delta;
        let last = (high - start) / delta;
        enter = enter.max(first.min(last));
        leave = leave.min(first.max(last));
        if enter > leave {
            return None;
        }
    }
    let at = |t| Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
    Some((at(enter), at(leave)))
}

/// Tests the whole sweep, including strokes the pointer jumped across
/// between events. Thin strokes use their path rather than their box.
pub fn eraser_hits(annotation: &Annotation, a: Point, b: Point, slop: f32) -> bool {
    eraser_hits_in(annotation, frame(annotation), a, b, slop)
}

fn eraser_hits_in(annotation: &Annotation, bounds: Rect, a: Point, b: Point, slop: f32) -> bool {
    let reach = slop + annotation.style.line_width / 2.0;
    if !annotation.kind.is_editable() || clip_segment(expand(bounds, reach), a, b).is_none() {
        return false;
    }
    let near = |u: Point, v: Point| {
        let cross =
            |p: Point, q: Point, r: Point| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
        let crosses =
            cross(a, b, u) * cross(a, b, v) < 0.0 && cross(u, v, a) * cross(u, v, b) < 0.0;
        crosses
            || distance_to_segment(a, u, v) <= reach
            || distance_to_segment(b, u, v) <= reach
            || distance_to_segment(u, a, b) <= reach
            || distance_to_segment(v, a, b) <= reach
    };
    let follows = |points: &[Point]| points.windows(2).any(|pair| near(pair[0], pair[1]));
    match &annotation.kind {
        Kind::Ink(strokes) => strokes.iter().any(|stroke| match stroke.as_slice() {
            [dot] => near(*dot, *dot),
            points => follows(points),
        }),
        Kind::Line { start, end, .. } => near(*start, *end),
        Kind::PolyLine(points) => follows(points),
        Kind::Markup { quads, .. } => quads
            .iter()
            .any(|quad| clip_segment(expand(quad.bounds(), reach), a, b).is_some()),
        _ => true,
    }
}

/// The topmost annotation under `point`: the last one drawn. Masks cover
/// the page, so they are found separately with `hit_mask`.
pub fn hit_annotation(annotations: &[Annotation], point: Point, slop: f32) -> Option<&Annotation> {
    annotations
        .iter()
        .rev()
        .filter(|annotation| annotation.kind.is_editable() && !is_mask(annotation))
        .find(|annotation| hits(annotation, point, slop))
}

/// A mask on the page, which clicks on its darkened area select.
pub fn hit_mask(annotations: &[Annotation], point: Point) -> Option<&Annotation> {
    annotations
        .iter()
        .rev()
        .find(|annotation| is_mask(annotation) && annotation.rect.contains(point))
}

pub fn is_mask(annotation: &Annotation) -> bool {
    annotation.kind == Kind::Stamp && annotation.subject.as_deref() == Some("Mask")
}

/// The handle of a selected annotation under `point`. `handle` is the
/// handle size in points at the current zoom.
pub fn hit_handle(annotation: &Annotation, point: Point, handle: f32) -> Option<Handle> {
    let near = |target: Point| {
        (point.x - target.x).abs() <= handle && (point.y - target.y).abs() <= handle
    };
    if let Kind::Line { start, end, .. } = annotation.kind {
        if near(start) {
            return Some(Handle::LineStart);
        }
        if near(end) {
            return Some(Handle::LineEnd);
        }
        return hits(annotation, point, handle / 2.0).then_some(Handle::Body);
    }
    if resizable(annotation)
        && let Some(edge) = hit_edge(frame(annotation), point, handle)
    {
        return Some(edge);
    }
    expand(frame(annotation), handle / 2.0)
        .contains(point)
        .then_some(Handle::Body)
}

/// The corner or edge handle of `rect` under `point`.
pub fn hit_edge(rect: Rect, point: Point, handle: f32) -> Option<Handle> {
    handle_positions()
        .into_iter()
        .find(|&(x, y)| {
            let target = handle_point(rect, x, y);
            (point.x - target.x).abs() <= handle && (point.y - target.y).abs() <= handle
        })
        .map(|(x, y)| Handle::Edge { x, y })
}

/// Notes and text markup keep their size.
pub fn resizable(annotation: &Annotation) -> bool {
    !matches!(annotation.kind, Kind::Note | Kind::Markup { .. }) && !is_mask(annotation)
}

pub fn movable(annotation: &Annotation) -> bool {
    !matches!(annotation.kind, Kind::Markup { .. }) && !is_mask(annotation)
}

/// Corner and edge handle positions, as -1/0/1 offsets.
pub fn handle_positions() -> [(i8, i8); 8] {
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
    ]
}

pub fn handle_point(rect: Rect, x: i8, y: i8) -> Point {
    let pick = |low: f32, high: f32, side: i8| match side {
        -1 => low,
        1 => high,
        _ => (low + high) / 2.0,
    };
    Point::new(pick(rect.x0, rect.x1, x), pick(rect.y0, rect.y1, y))
}

/// The annotation after dragging `handle` from `from` to `to`. `keep_ratio`
/// keeps the aspect ratio when resizing, as Shift does in Preview.
pub fn dragged(
    annotation: &Annotation,
    handle: Handle,
    from: Point,
    to: Point,
    keep_ratio: bool,
) -> Annotation {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    match handle {
        Handle::Body => annotation.translated(dx, dy),
        Handle::LineStart | Handle::LineEnd => {
            let Kind::Line {
                start,
                end,
                endings,
            } = annotation.kind
            else {
                return annotation.clone();
            };
            let (start, end) = if handle == Handle::LineStart {
                (Point::new(start.x + dx, start.y + dy), end)
            } else {
                (start, Point::new(end.x + dx, end.y + dy))
            };
            let mut line = annotation.clone();
            line.kind = Kind::Line {
                start,
                end,
                endings,
            };
            line.rect = normalized(start, end);
            line
        }
        Handle::Edge { x, y } => {
            annotation.reframed(resized(frame(annotation), x, y, dx, dy, keep_ratio))
        }
    }
}

/// `rect` with its handle at `x`, `y` moved by `dx`, `dy`, kept at least
/// 4 points across. `keep_ratio` keeps the aspect ratio from a corner.
pub fn resized(rect: Rect, x: i8, y: i8, dx: f32, dy: f32, keep_ratio: bool) -> Rect {
    let mut target = rect;
    match x {
        -1 => target.x0 = (rect.x0 + dx).min(rect.x1 - 4.0),
        1 => target.x1 = (rect.x1 + dx).max(rect.x0 + 4.0),
        _ => {}
    }
    match y {
        -1 => target.y0 = (rect.y0 + dy).min(rect.y1 - 4.0),
        1 => target.y1 = (rect.y1 + dy).max(rect.y0 + 4.0),
        _ => {}
    }
    if keep_ratio && x != 0 && y != 0 && rect.height() > 0.0 {
        let ratio = rect.width() / rect.height();
        let height = target.width() / ratio;
        if y == -1 {
            target.y0 = target.y1 - height;
        } else {
            target.y1 = target.y0 + height;
        }
    }
    target
}

/// Points of a regular star with `points` tips inside `rect`.
pub fn star(rect: Rect, points: usize) -> Vec<Point> {
    let center = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    (0..points * 2)
        .map(|index| {
            let angle =
                std::f32::consts::PI * index as f32 / points as f32 - std::f32::consts::FRAC_PI_2;
            let scale = if index % 2 == 0 { 1.0 } else { 0.4 };
            Point::new(
                center.x + rx * scale * angle.cos(),
                center.y + ry * scale * angle.sin(),
            )
        })
        .collect()
}

/// A regular polygon with `sides` inside `rect`, point up.
pub fn regular_polygon(rect: Rect, sides: usize) -> Vec<Point> {
    let center = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    (0..sides)
        .map(|index| {
            let angle =
                std::f32::consts::TAU * index as f32 / sides as f32 - std::f32::consts::FRAC_PI_2;
            Point::new(center.x + rx * angle.cos(), center.y + ry * angle.sin())
        })
        .collect()
}

/// Quarter circle arc points from `start` angle, around `center`.
fn arc(center: Point, radius: f32, start: f32, out: &mut Vec<Point>) {
    const STEPS: usize = 6;
    for step in 0..=STEPS {
        let angle = start + std::f32::consts::FRAC_PI_2 * step as f32 / STEPS as f32;
        out.push(Point::new(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
}

/// A rounded rectangle as a polygon, since PDF squares have no corner
/// radius.
pub fn rounded_rectangle(rect: Rect) -> Vec<Point> {
    let radius = (rect.width().min(rect.height()) * 0.2).min(24.0);
    let mut points = Vec::new();
    use std::f32::consts::{FRAC_PI_2, PI};
    arc(
        Point::new(rect.x1 - radius, rect.y0 + radius),
        radius,
        -FRAC_PI_2,
        &mut points,
    );
    arc(
        Point::new(rect.x1 - radius, rect.y1 - radius),
        radius,
        0.0,
        &mut points,
    );
    arc(
        Point::new(rect.x0 + radius, rect.y1 - radius),
        radius,
        FRAC_PI_2,
        &mut points,
    );
    arc(
        Point::new(rect.x0 + radius, rect.y0 + radius),
        radius,
        PI,
        &mut points,
    );
    points
}

/// A rounded speech bubble with a tail at the bottom left.
pub fn speech_bubble(rect: Rect) -> Vec<Point> {
    let body = Rect::new(rect.x0, rect.y0, rect.x1, rect.y1 - rect.height() * 0.25);
    let mut points = rounded_rectangle(body);
    // The bottom edge runs between the third and fourth arcs; put the tail
    // there, pointing down and left.
    let tail_start = Point::new(body.x0 + body.width() * 0.35, body.y1);
    let tail_tip = Point::new(body.x0 + body.width() * 0.15, rect.y1);
    let tail_end = Point::new(body.x0 + body.width() * 0.2, body.y1);
    let index = points.len() / 2;
    points.splice(index..index, [tail_start, tail_tip, tail_end]);
    points
}

/// A new annotation for `shape` filling `rect`, or from `start` to `end`
/// for lines. Loupes and masks become stamps whose content the viewer
/// adds.
pub fn shape_annotation(shape: Shape, start: Point, end: Point, style: Style) -> Annotation {
    let rect = normalized(start, end);
    let kind = match shape {
        Shape::Rectangle => Kind::Square,
        Shape::Oval => Kind::Circle,
        Shape::RoundedRectangle => Kind::Polygon(rounded_rectangle(rect)),
        Shape::Star => Kind::Polygon(star(rect, 5)),
        Shape::Polygon => Kind::Polygon(regular_polygon(rect, 6)),
        Shape::SpeechBubble => Kind::Polygon(speech_bubble(rect)),
        Shape::Line | Shape::Arrow => Kind::Line {
            start,
            end,
            endings: (
                LineEnd::None,
                if shape == Shape::Arrow {
                    LineEnd::ClosedArrow
                } else {
                    LineEnd::None
                },
            ),
        },
        Shape::Loupe | Shape::Mask => Kind::Stamp,
    };
    let mut annotation = Annotation::new(new_id(), kind, rect);
    annotation.style = style;
    if shape.is_line() && annotation.style.fill.is_none() {
        // Arrow heads are filled with the line color.
        annotation.style.fill = annotation.style.color;
    }
    annotation.subject = Some(shape.subject().to_owned());
    annotation
}

/// Drops points closer than `min_gap` to the previous one, so strokes stay
/// small without changing their look.
pub fn thin(points: &[Point], min_gap: f32) -> Vec<Point> {
    let mut kept: Vec<Point> = Vec::with_capacity(points.len());
    for point in points {
        match kept.last() {
            Some(last) if (point.x - last.x).hypot(point.y - last.y) < min_gap => {}
            _ => kept.push(*point),
        }
    }
    if let (Some(last), Some(end)) = (kept.last().copied(), points.last())
        && last != *end
    {
        kept.push(*end);
    }
    kept
}

pub fn bounds(points: &[Point]) -> Rect {
    points.iter().fold(
        Rect::new(
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ),
        |rect, point| {
            Rect::new(
                rect.x0.min(point.x),
                rect.y0.min(point.y),
                rect.x1.max(point.x),
                rect.y1.max(point.y),
            )
        },
    )
}

/// What a sketched stroke looks like, as Preview's sketch tool recognizes
/// shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sketched {
    Line,
    Rectangle,
    Oval,
    Freehand,
}

pub fn recognize(points: &[Point]) -> Sketched {
    if points.len() < 3 {
        return Sketched::Freehand;
    }
    let first = points[0];
    let last = points[points.len() - 1];
    let path_length: f32 = points
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y))
        .sum();
    let span = (last.x - first.x).hypot(last.y - first.y);
    if path_length < 12.0 {
        return Sketched::Freehand;
    }
    // Nearly straight: the ends are as far apart as the path is long.
    if span / path_length > 0.95 {
        return Sketched::Line;
    }
    let rect = bounds(points);
    let size = rect.width().max(rect.height());
    let closed = span < size * 0.25;
    if !closed || rect.width() < 10.0 || rect.height() < 10.0 {
        return Sketched::Freehand;
    }
    // How far points sit from the box edges, and from the inscribed
    // ellipse, relative to the size.
    let center = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    let mut box_error = 0.0;
    let mut ellipse_error = 0.0;
    for point in points {
        let to_edge = (point.x - rect.x0)
            .abs()
            .min((point.x - rect.x1).abs())
            .min((point.y - rect.y0).abs())
            .min((point.y - rect.y1).abs());
        box_error += to_edge / size;
        let normalized = ((point.x - center.x) / rx).hypot((point.y - center.y) / ry);
        ellipse_error += (normalized - 1.0).abs() * rx.min(ry) / size;
    }
    let count = points.len() as f32;
    let (box_error, ellipse_error) = (box_error / count, ellipse_error / count);
    if box_error < ellipse_error && box_error < 0.06 {
        Sketched::Rectangle
    } else if ellipse_error < 0.08 {
        Sketched::Oval
    } else {
        Sketched::Freehand
    }
}

/// Batch reference for the incremental ink path.
/// A freehand stroke evened out and made dense: pointer positions come
/// rounded and far apart, which drawn as they are gives a jagged line.
/// Each point moves toward its neighbours (weights 1, 2, 1), twice, then
/// quadratic curves through the midpoints are sampled, so the ink is drawn
/// as a smooth curve. The ends stay where they are.
pub fn smooth(points: &[Point]) -> Vec<Point> {
    let mut points = points.to_vec();
    for _ in 0..2 {
        if points.len() < 3 {
            break;
        }
        let mut next = points.clone();
        for index in 1..points.len() - 1 {
            let (a, b, c) = (points[index - 1], points[index], points[index + 1]);
            next[index] = Point::new((a.x + 2.0 * b.x + c.x) / 4.0, (a.y + 2.0 * b.y + c.y) / 4.0);
        }
        points = next;
    }
    if points.len() < 3 {
        return points;
    }
    const STEPS: usize = 4;
    let middle = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let mut dense = vec![points[0]];
    let mut start = points[0];
    for index in 1..points.len() - 1 {
        let control = points[index];
        let end = middle(control, points[index + 1]);
        for step in 1..=STEPS {
            let t = step as f32 / STEPS as f32;
            let u = 1.0 - t;
            dense.push(Point::new(
                u * u * start.x + 2.0 * u * t * control.x + t * t * end.x,
                u * u * start.y + 2.0 * u * t * control.y + t * t * end.y,
            ));
        }
        start = end;
    }
    dense.push(points[points.len() - 1]);
    dense
}

/// Build a complete mark from sampled points using the same path as the pen.
pub fn stroke_annotation(points: &[Point], sketch: bool, style: Style) -> Option<Annotation> {
    let (&first, rest) = points.split_first()?;
    let mut ink = LiveStroke::new(first);
    for &point in rest {
        ink.push(point);
    }
    Some(ink.finish(sketch, style))
}

/// Sparse samples for sketch recognition and the exact dense curve that
/// will be saved. Only the tip can change as samples arrive.
#[derive(Debug, Clone)]
pub(super) struct LiveStroke {
    pub id: String,
    samples: Vec<Point>,
    provisional: bool,
    pub curve: Vec<Point>,
}

impl LiveStroke {
    pub fn new(point: Point) -> Self {
        Self {
            id: new_id(),
            samples: vec![point],
            provisional: false,
            curve: vec![point],
        }
    }

    pub fn push(&mut self, point: Point) {
        if self.samples.last() == Some(&point) || !point.x.is_finite() || !point.y.is_finite() {
            return;
        }
        // Preserve the exact pointer tip even inside the thinning radius.
        // The next point is measured from the last accepted sample.
        if self.provisional {
            self.samples.pop();
        }
        let anchor = *self.samples.last().unwrap();
        self.provisional = point != anchor && (point.x - anchor.x).hypot(point.y - anchor.y) < 0.75;
        if point != anchor {
            self.samples.push(point);
        }
        let n = self.samples.len();
        if n < 3 {
            self.curve.clone_from(&self.samples);
            return;
        }

        // Two passes of [1,2,1] affect two neighbours. Each quadratic
        // also uses the adjacent midpoints. Rebuild at most four arcs,
        // with three extra samples of context at the start of the window.
        let first = n.saturating_sub(5).max(1);
        let offset = first.saturating_sub(3);
        let mut tip = [Point::default(); 8];
        let tip = &mut tip[..n - offset];
        tip.copy_from_slice(&self.samples[offset..]);
        for _ in 0..2 {
            let mut a = tip[0];
            for i in 1..tip.len() - 1 {
                let (b, c) = (tip[i], tip[i + 1]);
                tip[i] = Point::new((a.x + 2. * b.x + c.x) / 4., (a.y + 2. * b.y + c.y) / 4.);
                a = b;
            }
        }
        const STEPS: usize = 4;
        self.curve.truncate(1 + (first - 1) * STEPS);
        let mut start = *self.curve.last().unwrap();
        for i in first - offset..tip.len() - 1 {
            let (b, c) = (tip[i], tip[i + 1]);
            let end = Point::new((b.x + c.x) * 0.5, (b.y + c.y) * 0.5);
            for step in 1..=STEPS {
                let t = step as f32 / STEPS as f32;
                let u = 1. - t;
                self.curve.push(Point::new(
                    u * u * start.x + 2. * u * t * b.x + t * t * end.x,
                    u * u * start.y + 2. * u * t * b.y + t * t * end.y,
                ));
            }
            start = end;
        }
        self.curve.push(tip[tip.len() - 1]);
    }

    /// A replaced or removed provisional endpoint can change the last
    /// four arcs. Keep the final endpoint and those arcs out of the cache.
    pub fn stable_segments(&self) -> usize {
        self.curve.len().saturating_sub(18)
    }

    pub fn finish(self, sketch: bool, style: Style) -> Annotation {
        let shape = if sketch {
            recognize(&self.samples)
        } else {
            Sketched::Freehand
        };
        let kind = match shape {
            Sketched::Line => Kind::Line {
                start: self.samples[0],
                end: *self.samples.last().unwrap(),
                endings: (LineEnd::None, LineEnd::None),
            },
            Sketched::Rectangle => Kind::Square,
            Sketched::Oval => Kind::Circle,
            Sketched::Freehand => Kind::Ink(vec![self.curve]),
        };
        let rect = match &kind {
            Kind::Line { start, end, .. } => normalized(*start, *end),
            Kind::Ink(strokes) => bounds(&strokes[0]),
            _ => bounds(&self.samples),
        };
        let mut annotation = Annotation::new(self.id, kind, rect);
        annotation.style = style;
        annotation.style.fill = None;
        annotation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_tip_matches_the_entire_smoothed_stroke_at_every_sample() {
        let mut raw = vec![Point::new(1.0, 4.0)];
        let mut ink = LiveStroke::new(raw[0]);
        for i in 1..560 {
            let t = i as f32 * 0.037;
            let point = match i % 9 {
                0 => *ink.samples.last().unwrap(),
                2 | 4 => {
                    let a = ink.samples.last().unwrap();
                    Point::new(a.x + 0.4, a.y - 0.12)
                }
                5 => ink.samples[ink.samples.len() - 2],
                _ => Point::new(11. + 20. * t.sin(), 42. * (1.7 * t).cos()),
            };
            let stable = ink.curve[..=ink.stable_segments()].to_vec();
            raw.push(point);
            ink.push(point);
            assert!(ink.curve.starts_with(&stable));
            assert_eq!(ink.curve, smooth(&thin(&raw, 0.75)), "sample {i}");
        }
    }

    #[test]
    fn smoothing_evens_out_steps_and_keeps_the_ends() {
        // A staircase, as a pointer reports a diagonal.
        let stairs: Vec<Point> = (0..40)
            .map(|index| {
                Point::new(
                    (index / 2) as f32 * 2.0 + (index % 2) as f32 * 2.0,
                    (index / 2) as f32 * 2.0,
                )
            })
            .collect();
        let smooth = smooth(&stairs);
        assert_eq!(smooth.first(), stairs.first());
        assert_eq!(smooth.last(), stairs.last());
        assert!(smooth.len() > stairs.len() * 3, "made dense");
        // Away from the ends, the line is close to the diagonal y = x - 1.
        for point in &smooth[20..smooth.len() - 20] {
            assert!((point.y - (point.x - 1.0)).abs() < 1.0, "{point:?}");
        }
    }

    fn circle_points(center: Point, radius: f32) -> Vec<Point> {
        (0..=64)
            .map(|index| {
                let angle = std::f32::consts::TAU * index as f32 / 64.0;
                Point::new(
                    center.x + radius * angle.cos(),
                    center.y + radius * angle.sin(),
                )
            })
            .collect()
    }

    fn rectangle_points(rect: Rect) -> Vec<Point> {
        let corners = [
            Point::new(rect.x0, rect.y0),
            Point::new(rect.x1, rect.y0),
            Point::new(rect.x1, rect.y1),
            Point::new(rect.x0, rect.y1),
            Point::new(rect.x0, rect.y0),
        ];
        corners
            .windows(2)
            .flat_map(|pair| {
                (0..16).map(move |step| {
                    let t = step as f32 / 16.0;
                    Point::new(
                        pair[0].x + (pair[1].x - pair[0].x) * t,
                        pair[0].y + (pair[1].y - pair[0].y) * t,
                    )
                })
            })
            .collect()
    }

    #[test]
    fn recognizes_sketched_shapes() {
        assert_eq!(
            recognize(&circle_points(Point::new(100.0, 100.0), 40.0)),
            Sketched::Oval
        );
        assert_eq!(
            recognize(&rectangle_points(Rect::new(10.0, 10.0, 110.0, 70.0))),
            Sketched::Rectangle
        );
        let line: Vec<Point> = (0..20)
            .map(|index| Point::new(index as f32 * 5.0, index as f32 * 2.0 + 0.3))
            .collect();
        assert_eq!(recognize(&line), Sketched::Line);
        let zigzag: Vec<Point> = (0..20)
            .map(|index| Point::new(index as f32 * 5.0, if index % 2 == 0 { 0.0 } else { 30.0 }))
            .collect();
        assert_eq!(recognize(&zigzag), Sketched::Freehand);
    }

    #[test]
    fn stars_fit_their_box() {
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        let points = star(rect, 5);
        assert_eq!(points.len(), 10);
        let fitted = bounds(&points);
        assert!((fitted.y0 - 0.0).abs() < 0.01, "top tip touches the top");
        assert!(fitted.x0 >= -0.01 && fitted.x1 <= 100.01);
    }

    #[test]
    fn eraser_sweeps_editable_markup_including_thin_lines_but_skips_other_annotations() {
        use prev_pdf::geometry::Quad;

        let rect = Rect::new(20., 20., 40., 40.);
        let start = Point::new(20., 20.);
        let end = Point::new(40., 40.);
        let points = vec![start, Point::new(40., 20.), end];
        let kinds = [
            Kind::Ink(vec![vec![start, end]]),
            Kind::Line {
                start,
                end,
                endings: (LineEnd::None, LineEnd::None),
            },
            Kind::PolyLine(points.clone()),
            Kind::Polygon(points),
            Kind::Square,
            Kind::Circle,
            Kind::FreeText,
            Kind::Note,
            Kind::Stamp,
            Kind::Redact,
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: vec![Quad::from(rect)],
            },
            Kind::Markup {
                style: TextMarkup::Underline,
                quads: vec![Quad::from(rect)],
            },
            Kind::Markup {
                style: TextMarkup::StrikeOut,
                quads: vec![Quad::from(rect)],
            },
        ];
        for kind in kinds {
            let annotation = Annotation::new("test", kind, rect);
            assert!(
                eraser_hits(&annotation, Point::new(0., 30.), Point::new(60., 30.), 0.),
                "{:?}",
                annotation.kind
            );
            let hit = match annotation.kind {
                Kind::PolyLine(_) => Point::new(40., 30.),
                _ => Point::new(30., 30.),
            };
            assert!(
                eraser_hits(&annotation, hit, hit, 0.),
                "{:?}",
                annotation.kind
            );
        }
        let link = Annotation::new("link", Kind::Other("Link".into()), rect);
        assert!(!eraser_hits(&link, start, end, HIT_SLOP));
        let stroke = Annotation::new("stroke", Kind::Ink(vec![vec![start, end]]), rect);
        assert!(!eraser_hits(
            &stroke,
            Point::new(37., 21.),
            Point::new(40., 25.),
            HIT_SLOP
        ));
        let two_lines = Annotation::new(
            "two-lines",
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: vec![
                    Quad::from(Rect::new(20., 20., 40., 25.)),
                    Quad::from(Rect::new(20., 35., 40., 40.)),
                ],
            },
            rect,
        );
        assert!(!eraser_hits(
            &two_lines,
            Point::new(0., 30.),
            Point::new(60., 30.),
            0.
        ));
    }

    #[test]
    fn cached_hits_follow_actual_ink_after_mutation_and_replacement() {
        let point = Point::new(20., 20.);
        let ink = Annotation::new(
            "outlier",
            Kind::Ink(vec![vec![Point::new(10., 10.), Point::new(30., 30.)]]),
            Rect::new(150., 150., 200., 200.),
        );
        let mut page = CachedMarkup::default();
        page.annotations.push(ink.clone());
        for p in [point, Point::new(11., 28.), Point::new(155., 155.)] {
            assert_eq!(page.hit(p, 1.), hit_annotation(&page.annotations, p, 1.));
            assert_eq!(
                page.erased_by(p, p, 1.).count(),
                usize::from(eraser_hits(&ink, p, p, 1.))
            );
        }
        assert_eq!(page.hit(point, 1.), Some(&ink));
        assert!(page.frames.get().is_some());
        page.annotations[0] = ink.translated(100., 0.);
        assert!(page.frames.get().is_none());
        assert!(page.hit(point, 1.).is_none());
        assert_eq!(
            page.erased_by(Point::new(110., 20.), Point::new(125., 20.), 1.)
                .count(),
            1
        );
        page = prev_pdf::worker::PageMarkup {
            annotations: vec![ink],
            fields: vec![],
        }
        .into();
        assert_eq!(page.erased_by(point, point, 1.).count(), 1);
    }

    #[test]
    fn hit_testing_follows_strokes() {
        let mut ink = Annotation::new(
            "ink",
            Kind::Ink(vec![vec![Point::new(0.0, 0.0), Point::new(100.0, 100.0)]]),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        );
        ink.style.line_width = 2.0;
        assert!(hits(&ink, Point::new(50.0, 51.0), HIT_SLOP));
        assert!(!hits(&ink, Point::new(90.0, 10.0), HIT_SLOP));
        let square = Annotation::new("sq", Kind::Square, Rect::new(0.0, 0.0, 50.0, 50.0));
        assert!(hits(&square, Point::new(25.0, 25.0), HIT_SLOP));
    }

    #[test]
    fn corner_drags_resize_and_keep_ratio() {
        let square = Annotation::new("sq", Kind::Square, Rect::new(0.0, 0.0, 100.0, 50.0));
        let resized = dragged(
            &square,
            Handle::Edge { x: 1, y: 1 },
            Point::new(100.0, 50.0),
            Point::new(200.0, 60.0),
            true,
        );
        assert_eq!(resized.rect, Rect::new(0.0, 0.0, 200.0, 100.0));
        let moved = dragged(
            &square,
            Handle::Body,
            Point::new(10.0, 10.0),
            Point::new(20.0, 30.0),
            false,
        );
        assert_eq!(moved.rect, Rect::new(10.0, 20.0, 110.0, 70.0));
    }

    #[test]
    fn a_rects_handles_find_and_move_its_sides() {
        let area = Rect::new(10.0, 10.0, 110.0, 60.0);
        assert_eq!(
            hit_edge(area, Point::new(61.0, 58.0), 4.0),
            Some(Handle::Edge { x: 0, y: 1 })
        );
        assert_eq!(hit_edge(area, Point::new(60.0, 35.0), 4.0), None);
        assert_eq!(
            resized(area, -1, 0, -5.0, 20.0, false),
            Rect::new(5.0, 10.0, 110.0, 60.0)
        );
        // A side dragged past the other stops short of it.
        assert_eq!(
            resized(area, 1, 0, -200.0, 0.0, false),
            Rect::new(10.0, 10.0, 14.0, 60.0)
        );
    }
}
