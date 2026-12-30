//! Markup tools: what each tool makes, the shapes' geometry, sketch
//! recognition, and hit testing for selecting, moving and resizing.

use prev_pdf::annotation::{Annotation, Kind, LineEnd, NOTE_ICON, Style, TextMarkup, new_id};
use prev_pdf::geometry::{Point, Rect};

pub use crate::ui::reading::actions::Shape;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickStamp {
    Check,
    Cross,
    Date,
}

impl QuickStamp {
    pub(super) fn text(self) -> String {
        use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};
        match self {
            Self::Check => "✓".into(),
            Self::Cross => "✕".into(),
            Self::Date => NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(
                &NSDate::date(),
                NSDateFormatterStyle::MediumStyle,
                NSDateFormatterStyle::NoStyle,
            )
            .to_string(),
        }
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
    Stamp(QuickStamp),
    TextBox,
    Highlight(TextMarkup),
    Note,
    /// Marks areas for redaction.
    Redact,
}

impl Tool {
    /// Whether the tool stays on after one use, so repeated grading or
    /// annotation stays fluid until Esc or Select is chosen.
    pub fn is_sticky(self) -> bool {
        !matches!(self, Tool::Select | Tool::Stamp(_))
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

/// The frame drawn around a text box, at `per_pixel` points to the pixel.
pub fn text_frame(text: &Annotation, per_pixel: f32) -> Rect {
    let rect = text.snug_text();
    let beside = if text.style.color.is_some() { 8. } else { 9. } * per_pixel;
    let (above, below) = text_room(text, text.style.font_size, per_pixel);
    Rect::new(
        rect.x0 - beside,
        rect.y0 - above,
        rect.x1 + beside,
        rect.y1 + below,
    )
}

/// How far the frame is above and below the rect of `text` with its words at
/// `size`, for as much room over the first line and under the last as beside
/// them. The box keeps some of its own there, which counts towards that.
pub(super) fn text_room(text: &Annotation, size: f32, per_pixel: f32) -> (f32, f32) {
    if text.style.color.is_some() {
        return (8. * per_pixel, 8. * per_pixel);
    }
    let least = 2. * per_pixel;
    let above = 8. * per_pixel + 0.07 * size;
    let below = 6. * per_pixel - 0.05 * size - (0.2 * size).max(4.);
    (above.max(least), below.max(least))
}

/// The box the selection draws and the handles resize: an annotation's
/// own outline, which a thick line straddles, as a drawing app frames a
/// shape; for a note, just its icon; for text, what its words fill.
pub fn frame(annotation: &Annotation) -> Rect {
    let rect = annotation.rect;
    match annotation.kind {
        Kind::Note => Rect::new(
            rect.x0,
            rect.y0,
            rect.x0 + rect.width().min(NOTE_ICON),
            rect.y0 + rect.height().min(NOTE_ICON),
        ),
        Kind::FreeText => annotation.snug_text(),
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
    if !annotation.kind.is_editable()
        || is_mask(annotation)
        || clip_segment(expand(bounds, reach), a, b).is_none()
    {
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
#[cfg(test)]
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

/// How far `point` is from `target`, squared, when it is within `reach` of
/// it on both axes: the square a handle answers in.
fn within_reach(point: Point, target: Point, reach: f32) -> Option<f32> {
    let (dx, dy) = (point.x - target.x, point.y - target.y);
    (dx.abs() <= reach && dy.abs() <= reach).then_some(dx * dx + dy * dy)
}

/// The handle of a selected annotation under `point`, at `per_pixel`
/// points to the pixel. Where the reach of two handles overlaps, on a short
/// line or a small box, the one nearest the pointer wins.
pub fn hit_handle(annotation: &Annotation, point: Point, per_pixel: f32) -> Option<Handle> {
    let handle = HANDLE_PIXELS * per_pixel;
    if let Kind::Line { start, end, .. } = annotation.kind {
        let ends = [(Handle::LineStart, start), (Handle::LineEnd, end)];
        if let Some((nearest, _)) = ends
            .into_iter()
            .filter_map(|(which, at)| Some((which, within_reach(point, at, handle)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            return Some(nearest);
        }
        return hits(annotation, point, handle / 2.0).then_some(Handle::Body);
    }
    let around = match annotation.kind {
        Kind::FreeText => text_frame(annotation, per_pixel),
        _ => frame(annotation),
    };
    let edge = match annotation.kind {
        Kind::FreeText => hit_side(around, point, per_pixel),
        _ => hit_edge(around, point, handle),
    };
    if let Some(edge) = edge.filter(|_| resizable(annotation)) {
        return Some(edge);
    }
    expand(around, handle / 2.0)
        .contains(point)
        .then_some(Handle::Body)
}

/// The corner or edge handle of `rect` under `point`: the nearest one,
/// where a small box brings their reach together.
pub fn hit_edge(rect: Rect, point: Point, handle: f32) -> Option<Handle> {
    nearest_edge(rect, point, handle, handle_positions())
}

/// The corner or side of a text box's frame under `point`, anywhere along
/// its line: 9 pixels out, and as far in at the corners but less along the
/// sides, where the words are.
pub fn hit_side(rect: Rect, point: Point, per_pixel: f32) -> Option<Handle> {
    const REACH: f32 = 9.;
    if !expand(rect, REACH * per_pixel).contains(point) {
        return None;
    }
    let side = |at: f32, low: f32, high: f32, inside: f32| {
        // The nearer one, in a box too small to have both.
        if at - low <= (inside * per_pixel).min((high - low) / 2.) {
            -1
        } else if high - at <= inside * per_pixel {
            1
        } else {
            0
        }
    };
    let on = |inside| {
        (
            side(point.x, rect.x0, rect.x1, inside),
            side(point.y, rect.y0, rect.y1, inside),
        )
    };
    let (x, y) = match on(REACH) {
        corner @ (-1 | 1, -1 | 1) => corner,
        _ => on(4.),
    };
    (x != 0 || y != 0).then_some(Handle::Edge { x, y })
}

/// The corner handle of `rect` under `point`, for a box that resizes from
/// its corners only, such as a crop: the edges' handles never hide one.
pub fn hit_corner(rect: Rect, point: Point, handle: f32) -> Option<Handle> {
    nearest_edge(rect, point, handle, [(-1, -1), (1, -1), (1, 1), (-1, 1)])
}

fn nearest_edge(
    rect: Rect,
    point: Point,
    handle: f32,
    positions: impl IntoIterator<Item = (i8, i8)>,
) -> Option<Handle> {
    positions
        .into_iter()
        .filter_map(|(x, y)| {
            Some((
                (x, y),
                within_reach(point, handle_point(rect, x, y), handle)?,
            ))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|((x, y), _)| Handle::Edge { x, y })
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
    if keep_ratio && x != 0 && y != 0 && rect.width() > 0.0 && rect.height() > 0.0 {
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
    use std::f32::consts::{FRAC_PI_2, PI};
    let r = (rect.width().min(rect.height()) * 0.2).min(24.0);
    let mut points = Vec::new();
    for (cx, cy, start) in [
        (rect.x1 - r, rect.y0 + r, -FRAC_PI_2),
        (rect.x1 - r, rect.y1 - r, 0.0),
        (rect.x0 + r, rect.y1 - r, FRAC_PI_2),
        (rect.x0 + r, rect.y0 + r, PI),
    ] {
        arc(Point::new(cx, cy), r, start, &mut points);
    }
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

/// Rounds of Taubin smoothing. Each round evens the line out, then
/// pushes it back out by about as much, so curves do not shrink, and
/// reaches two more samples on either side.
const ROUNDS: usize = 8;
/// How far back a changed tip moves settled points.
const REACH: usize = 2 * ROUNDS;
/// The longest straight piece of the drawn curve, in page points.
const STEP: f32 = 0.5;

/// Pointer positions arrive rounded to whole points, which drawn as they
/// are gives a bumpy line. Each pass moves every point but the ends part
/// of the way toward the middle of its neighbours (`0.5`), or away (`-0.53`).
fn settle(raw: &[Point]) -> Vec<Point> {
    let mut points = raw.to_vec();
    if points.len() < 3 {
        return points;
    }
    let mut next = points.clone();
    for weight in [0.5, -0.53].repeat(ROUNDS) {
        for i in 1..points.len() - 1 {
            let (a, b, c) = (points[i - 1], points[i], points[i + 1]);
            next[i] = Point::new(
                b.x + weight * ((a.x + c.x) / 2.0 - b.x),
                b.y + weight * ((a.y + c.y) / 2.0 - b.y),
            );
        }
        std::mem::swap(&mut points, &mut next);
    }
    points
}

/// The four points that shape the curve from `points[k]` to `points[k + 1]`.
/// Past either end, the stroke carries straight on.
fn span(points: &[Point], k: usize) -> [Point; 4] {
    let beyond =
        |end: Point, inner: Point| Point::new(2.0 * end.x - inner.x, 2.0 * end.y - inner.y);
    let last = points.len() - 1;
    [
        if k == 0 {
            beyond(points[0], points[1])
        } else {
            points[k - 1]
        },
        points[k],
        points[k + 1],
        if k + 2 <= last {
            points[k + 2]
        } else {
            beyond(points[last], points[last - 1])
        },
    ]
}

/// Appends the centripetal Catmull-Rom curve from `p1` to `p2`, which
/// passes through both without loops or overshoot, in pieces of at most
/// [`STEP`], ending exactly on `p2`.
fn append_span(out: &mut Vec<Point>, [p0, p1, p2, p3]: [Point; 4]) {
    let gap = |a: Point, b: Point| (a.x - b.x).hypot(a.y - b.y);
    let knot = |a: Point, b: Point| gap(a, b).sqrt().max(1e-3);
    let t1 = knot(p0, p1);
    let t2 = t1 + knot(p1, p2);
    let t3 = t2 + knot(p2, p3);
    let steps = (gap(p1, p2) / STEP).ceil().clamp(1.0, 32.0) as usize;
    for step in 1..steps {
        let t = t1 + (t2 - t1) * step as f32 / steps as f32;
        let mix = |a: Point, b: Point, ta: f32, tb: f32| {
            let w = (t - ta) / (tb - ta);
            Point::new(a.x + (b.x - a.x) * w, a.y + (b.y - a.y) * w)
        };
        let (a1, a2, a3) = (
            mix(p0, p1, 0.0, t1),
            mix(p1, p2, t1, t2),
            mix(p2, p3, t2, t3),
        );
        out.push(mix(mix(a1, a2, 0.0, t2), mix(a2, a3, t1, t3), t1, t2));
    }
    out.push(p2);
}

/// Batch reference for the incremental ink path.
/// A freehand stroke evened out and made dense: pointer positions come
/// rounded, which drawn as they are gives a bumpy line, and far apart
/// at speed, which drawn straight gives corners. Points are settled
/// without shrinking loops, then joined by curves through each of them,
/// so the ink stays on the pointer's path.
pub fn smooth(points: &[Point]) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let settled = settle(points);
    let mut dense = vec![settled[0]];
    for k in 0..settled.len() - 1 {
        append_span(&mut dense, span(&settled, k));
    }
    dense
}

/// Sparse samples for sketch recognition and the exact dense curve that
/// will be saved. Only the tip can change as samples arrive.
#[derive(Debug, Clone)]
pub(super) struct LiveStroke {
    pub id: String,
    samples: Vec<Point>,
    provisional: bool,
    settled: Vec<Point>,
    /// Where each settled point falls in `curve`.
    starts: Vec<usize>,
    pub curve: Vec<Point>,
}

impl LiveStroke {
    pub fn new(point: Point) -> Self {
        Self {
            id: new_id(),
            samples: vec![point],
            provisional: false,
            settled: vec![point],
            starts: vec![0],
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
            self.settled.clone_from(&self.samples);
            self.curve.clone_from(&self.samples);
            self.starts = (0..n).collect();
            return;
        }

        // A changed tip moves settled points up to REACH back. Settling
        // from REACH further back reproduces the earlier ones exactly.
        // Each curve span also uses one settled point on either side.
        let dirty = n.saturating_sub(1 + REACH);
        let window = dirty.saturating_sub(REACH);
        self.settled.truncate(dirty);
        self.settled
            .extend_from_slice(&settle(&self.samples[window..])[dirty - window..]);
        let first = dirty.saturating_sub(2);
        self.curve.truncate(self.starts[first] + 1);
        self.starts.truncate(first + 1);
        for k in first..n - 1 {
            append_span(&mut self.curve, span(&self.settled, k));
            self.starts.push(self.curve.len() - 1);
        }
    }

    /// The next sample, or a removed provisional one, can rebuild the
    /// curve from REACH + 4 settled points back. Keep that out of the cache.
    pub fn stable_segments(&self) -> usize {
        self.starts[self.samples.len().saturating_sub(REACH + 4)]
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

    fn pt(x: f32, y: f32) -> Point {
        Point::new(x, y)
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::new(x0, y0, x1, y1)
    }

    /// Drops points closer than `min_gap` to the previous one, so strokes stay
    /// small without changing their look.
    fn thin(points: &[Point], min_gap: f32) -> Vec<Point> {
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

    #[test]
    fn ink_tip_matches_the_entire_smoothed_stroke_at_every_sample() {
        let mut raw = vec![pt(1.0, 4.0)];
        let mut ink = LiveStroke::new(raw[0]);
        for i in 1..560 {
            let t = i as f32 * 0.037;
            let point = match i % 9 {
                0 => *ink.samples.last().unwrap(),
                2 | 4 => {
                    let a = ink.samples.last().unwrap();
                    pt(a.x + 0.4, a.y - 0.12)
                }
                5 => ink.samples[ink.samples.len() - 2],
                _ => pt(11. + 20. * t.sin(), 42. * (1.7 * t).cos()),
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
            .map(|i| pt((i / 2 + i % 2) as f32 * 2.0, (i / 2) as f32 * 2.0))
            .collect();
        let smooth = smooth(&stairs);
        assert_eq!(smooth.first(), stairs.first());
        assert_eq!(smooth.last(), stairs.last());
        assert!(smooth.len() > stairs.len() * 2, "made dense");
        // Away from the ends, the line is close to the diagonal y = x - 1.
        for point in &smooth[20..smooth.len() - 20] {
            assert!((point.y - (point.x - 1.0)).abs() < 1.0, "{point:?}");
        }
    }

    #[test]
    fn recognizes_sketched_shapes() {
        let circle: Vec<_> = (0..=64)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 64.0;
                pt(100.0 + 40.0 * a.cos(), 100.0 + 40.0 * a.sin())
            })
            .collect();
        assert_eq!(recognize(&circle), Sketched::Oval);
        let corners = [
            pt(10.0, 10.0),
            pt(110.0, 10.0),
            pt(110.0, 70.0),
            pt(10.0, 70.0),
            pt(10.0, 10.0),
        ];
        let rectangle: Vec<_> = corners
            .windows(2)
            .flat_map(|p| {
                (0..16).map(move |s| {
                    let t = s as f32 / 16.0;
                    pt(
                        p[0].x + (p[1].x - p[0].x) * t,
                        p[0].y + (p[1].y - p[0].y) * t,
                    )
                })
            })
            .collect();
        assert_eq!(recognize(&rectangle), Sketched::Rectangle);
        let line: Vec<_> = (0..20)
            .map(|i| pt(i as f32 * 5.0, i as f32 * 2.0 + 0.3))
            .collect();
        assert_eq!(recognize(&line), Sketched::Line);
        let zigzag: Vec<_> = (0..20)
            .map(|i| pt(i as f32 * 5.0, if i % 2 == 0 { 0.0 } else { 30.0 }))
            .collect();
        assert_eq!(recognize(&zigzag), Sketched::Freehand);
    }

    #[test]
    fn stars_fit_their_box() {
        let points = star(rect(0.0, 0.0, 100.0, 100.0), 5);
        assert_eq!(points.len(), 10);
        let fitted = bounds(&points);
        assert!((fitted.y0 - 0.0).abs() < 0.01, "top tip touches the top");
        assert!(fitted.x0 >= -0.01 && fitted.x1 <= 100.01);
    }

    #[test]
    fn eraser_sweeps_editable_markup_including_thin_lines_but_skips_other_annotations() {
        use prev_pdf::geometry::Quad;
        let box_rect = rect(20., 20., 40., 40.);
        let (start, end) = (pt(20., 20.), pt(40., 40.));
        let points = vec![start, pt(40., 20.), end];
        let markup = |style| Kind::Markup {
            style,
            quads: vec![Quad::from(box_rect)],
        };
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
            markup(TextMarkup::Highlight),
            markup(TextMarkup::Underline),
            markup(TextMarkup::StrikeOut),
        ];
        for kind in kinds {
            let annotation = Annotation::new("test", kind, box_rect);
            assert!(
                eraser_hits(&annotation, pt(0., 30.), pt(60., 30.), 0.),
                "{:?}",
                annotation.kind
            );
            let hit = match annotation.kind {
                Kind::PolyLine(_) => pt(40., 30.),
                _ => pt(30., 30.),
            };
            assert!(
                eraser_hits(&annotation, hit, hit, 0.),
                "{:?}",
                annotation.kind
            );
        }
        let link = Annotation::new("link", Kind::Other("Link".into()), box_rect);
        assert!(!eraser_hits(&link, start, end, HIT_SLOP));
        let stroke = Annotation::new("stroke", Kind::Ink(vec![vec![start, end]]), box_rect);
        assert!(!eraser_hits(&stroke, pt(37., 21.), pt(40., 25.), HIT_SLOP));
        let two_lines = Annotation::new(
            "two-lines",
            Kind::Markup {
                style: TextMarkup::Highlight,
                quads: vec![
                    Quad::from(rect(20., 20., 40., 25.)),
                    Quad::from(rect(20., 35., 40., 40.)),
                ],
            },
            box_rect,
        );
        assert!(!eraser_hits(&two_lines, pt(0., 30.), pt(60., 30.), 0.));
    }

    #[test]
    fn cached_hits_follow_actual_ink_after_mutation_and_replacement() {
        let point = pt(20., 20.);
        let ink = Annotation::new(
            "outlier",
            Kind::Ink(vec![vec![pt(10., 10.), pt(30., 30.)]]),
            rect(150., 150., 200., 200.),
        );
        let mut page = CachedMarkup::default();
        page.annotations.push(ink.clone());
        for p in [point, pt(11., 28.), pt(155., 155.)] {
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
        assert_eq!(page.erased_by(pt(110., 20.), pt(125., 20.), 1.).count(), 1);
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
            Kind::Ink(vec![vec![pt(0.0, 0.0), pt(100.0, 100.0)]]),
            rect(0.0, 0.0, 100.0, 100.0),
        );
        ink.style.line_width = 2.0;
        assert!(hits(&ink, pt(50.0, 51.0), HIT_SLOP));
        assert!(!hits(&ink, pt(90.0, 10.0), HIT_SLOP));
        let square = Annotation::new("sq", Kind::Square, rect(0.0, 0.0, 50.0, 50.0));
        assert!(hits(&square, pt(25.0, 25.0), HIT_SLOP));
    }

    #[test]
    fn corner_drags_resize_and_keep_ratio() {
        let square = Annotation::new("sq", Kind::Square, rect(0.0, 0.0, 100.0, 50.0));
        let resized = dragged(
            &square,
            Handle::Edge { x: 1, y: 1 },
            pt(100.0, 50.0),
            pt(200.0, 60.0),
            true,
        );
        assert_eq!(resized.rect, rect(0.0, 0.0, 200.0, 100.0));
        let moved = dragged(&square, Handle::Body, pt(10.0, 10.0), pt(20.0, 30.0), false);
        assert_eq!(moved.rect, rect(10.0, 20.0, 110.0, 70.0));
    }

    /// On a box or line small enough that its handles' reach
    /// overlaps, a press on a handle takes that handle, not the first one
    /// listed whose reach it falls in.
    #[test]
    fn the_handle_nearest_the_pointer_wins_where_their_reach_overlaps() {
        // A 12 pt box: the top left corner's 8 pt reach covers the top middle.
        let small = rect(0.0, 0.0, 12.0, 12.0);
        assert_eq!(
            hit_edge(small, pt(6.0, 0.0), HANDLE_PIXELS),
            Some(Handle::Edge { x: 0, y: -1 })
        );
        assert_eq!(
            hit_edge(small, pt(12.5, 6.5), HANDLE_PIXELS),
            Some(Handle::Edge { x: 1, y: 0 })
        );
        assert_eq!(
            hit_edge(small, pt(11.0, 11.0), HANDLE_PIXELS),
            Some(Handle::Edge { x: 1, y: 1 })
        );
        // A 10 pt line: its start's reach covers its end.
        let line = Annotation::new(
            "line",
            Kind::Line {
                start: pt(0.0, 0.0),
                end: pt(10.0, 0.0),
                endings: (LineEnd::None, LineEnd::None),
            },
            rect(0.0, 0.0, 10.0, 0.0),
        );
        assert_eq!(hit_handle(&line, pt(9.0, 1.0), 1.0), Some(Handle::LineEnd));
        assert_eq!(
            hit_handle(&line, pt(1.0, 0.0), 1.0),
            Some(Handle::LineStart)
        );
        // Outside every reach there is still nothing to take.
        assert_eq!(hit_edge(small, pt(30.0, 6.0), HANDLE_PIXELS), None);
    }

    #[test]
    fn a_rects_handles_find_and_move_its_sides() {
        let area = rect(10.0, 10.0, 110.0, 60.0);
        assert_eq!(
            hit_edge(area, pt(61.0, 58.0), 4.0),
            Some(Handle::Edge { x: 0, y: 1 })
        );
        assert_eq!(hit_edge(area, pt(60.0, 35.0), 4.0), None);
        assert_eq!(
            resized(area, -1, 0, -5.0, 20.0, false),
            rect(5.0, 10.0, 110.0, 60.0)
        );
        // An upright stroke has no shape to keep, yet stays on the page.
        assert_eq!(
            resized(rect(10.0, 10.0, 10.0, 60.0), 1, 1, 20.0, 5.0, true),
            rect(10.0, 10.0, 30.0, 65.0)
        );
        // A side dragged past the other stops short of it.
        assert_eq!(
            resized(area, 1, 0, -200.0, 0.0, false),
            rect(10.0, 10.0, 14.0, 60.0)
        );
    }
}
