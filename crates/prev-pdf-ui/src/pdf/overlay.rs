//! Draws annotations being made or moved, and the selection handles, on
//! top of the rendered page. The page itself shows saved annotations.

use iced::widget::canvas::{Frame, LineCap, LineDash, LineJoin, Path, Stroke};
use iced::{Color, Size};
use prev_pdf::annotation::{Annotation, Kind, LineEnd, REDACTION_SHADE, Rgb, Style, TextMarkup};
use prev_pdf::geometry::{Point, Rect};

use super::markup::{self, handle_positions};

/// Maps page points to frame coordinates.
pub struct Mapping {
    /// Frame position of the page's top-left corner.
    pub origin: iced::Point,
    /// Logical pixels per point.
    pub scale: f32,
}

impl Mapping {
    pub fn point(&self, point: Point) -> iced::Point {
        iced::Point::new(
            self.origin.x + point.x * self.scale,
            self.origin.y + point.y * self.scale,
        )
    }

    pub(super) fn rect(&self, rect: Rect) -> (iced::Point, Size) {
        (
            self.point(Point::new(rect.x0, rect.y0)),
            Size::new(rect.width() * self.scale, rect.height() * self.scale),
        )
    }
}

pub fn color(rgb: Rgb, alpha: f32) -> Color {
    Color::from_rgba(rgb.red, rgb.green, rgb.blue, alpha)
}

fn markup_color(style: &Style) -> Rgb {
    style.color.unwrap_or(Rgb::new(1.0, 0.86, 0.2))
}

pub(super) fn highlight_tint(style: &Style) -> Color {
    color(markup_color(style), 0.45)
}

/// The live selection and the mark awaiting its page use the same shape.
pub(super) fn axis_aligned(quad: &prev_pdf::geometry::Quad) -> bool {
    ((quad.ul.y - quad.ur.y).abs() < 0.05 && (quad.ul.x - quad.ll.x).abs() < 0.05)
        || ((quad.ul.x - quad.ur.x).abs() < 0.05 && (quad.ul.y - quad.ll.y).abs() < 0.05)
}

fn polyline(points: &[Point], mapping: &Mapping, closed: bool) -> Path {
    Path::new(|builder| {
        let mut points = points.iter();
        if let Some(first) = points.next() {
            builder.move_to(mapping.point(*first));
            for point in points {
                builder.line_to(mapping.point(*point));
            }
            if closed {
                builder.close();
            }
        }
    })
}

fn ellipse_points(rect: Rect) -> Vec<Point> {
    let center = rect.center();
    let (rx, ry) = (rect.width() / 2.0, rect.height() / 2.0);
    (0..48)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / 48.0;
            Point::new(center.x + rx * angle.cos(), center.y + ry * angle.sin())
        })
        .collect()
}

fn rect_points(rect: Rect) -> Vec<Point> {
    vec![
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ]
}

/// The triangle of a closed arrow head at `tip`, pointing away from `from`.
fn arrow_head(from: Point, tip: Point, size: f32) -> Vec<Point> {
    let angle = (tip.y - from.y).atan2(tip.x - from.x);
    let spread = 0.45;
    let back = |offset: f32| {
        Point::new(
            tip.x - size * (angle + offset).cos(),
            tip.y - size * (angle + offset).sin(),
        )
    };
    vec![tip, back(spread), back(-spread)]
}

/// Preview and committed freehand ink share the same color and line caps.
pub(super) fn ink(
    frame: &mut Frame,
    points: &[Point],
    mapping: &Mapping,
    style: Style,
    paper: super::PaperMode,
) {
    let line = super::paper::pen(style.color.unwrap_or(Rgb::BLACK), paper);
    let dash = [6.0 * mapping.scale.max(0.5), 4.0 * mapping.scale.max(0.5)];
    let stroke = Stroke {
        width: (style.line_width * mapping.scale).max(1.0),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        line_dash: if style.dashed {
            LineDash {
                segments: &dash,
                offset: 0,
            }
        } else {
            LineDash::default()
        },
        ..Stroke::default().with_color(color(line, style.opacity.clamp(0.1, 1.0)))
    };
    let at = |p: Point| mapping.point(p);
    if let [point] = points {
        frame.fill(
            &Path::circle(at(*point), stroke.width / 2.),
            color(line, style.opacity.clamp(0.1, 1.)),
        );
    } else {
        frame.stroke(&polyline(points, mapping, false), stroke);
    }
}

/// Draws an annotation roughly as MuPDF will render it; a redaction mark
/// is outlined as its selection is, without the handles.
pub fn paint(
    frame: &mut Frame,
    annotation: &Annotation,
    mapping: &Mapping,
    device_scale: f32,
    paper_mode: super::PaperMode,
) {
    let style = &annotation.style;
    let alpha = style.opacity.clamp(0.1, 1.0);
    let width = (style.line_width * mapping.scale).max(1.0);
    let dash = [6.0 * mapping.scale.max(0.5), 4.0 * mapping.scale.max(0.5)];
    let stroke = |rgb: Rgb| Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        line_dash: if style.dashed {
            LineDash {
                segments: &dash,
                offset: 0,
            }
        } else {
            LineDash::default()
        },
        ..Stroke::default().with_color(color(super::paper::pen(rgb, paper_mode), alpha))
    };
    let shape = |frame: &mut Frame, path: Path| {
        if let Some(fill) = style.fill {
            frame.fill(&path, color(fill, alpha));
        }
        if let Some(line) = style.color {
            frame.stroke(&path, stroke(line));
        }
    };
    match &annotation.kind {
        Kind::Square => shape(
            frame,
            polyline(&rect_points(annotation.rect), mapping, true),
        ),
        Kind::Redact => {
            let (origin, size) = mapping.rect(annotation.rect);
            frame.fill_rectangle(
                origin,
                size,
                Color::from_rgba(0.0, 0.0, 0.0, REDACTION_SHADE),
            );
            redaction_outline(frame, annotation, mapping, device_scale);
        }
        Kind::Circle => shape(
            frame,
            polyline(&ellipse_points(annotation.rect), mapping, true),
        ),
        Kind::Polygon(points) => shape(frame, polyline(points, mapping, true)),
        Kind::PolyLine(points) => {
            if let Some(line) = style.color {
                frame.stroke(&polyline(points, mapping, false), stroke(line));
            }
        }
        Kind::Ink(strokes) => {
            for points in strokes {
                ink(frame, points, mapping, *style, paper_mode);
            }
        }
        Kind::Line {
            start,
            end,
            endings,
        } => {
            let line = style.color.unwrap_or(Rgb::BLACK);
            frame.stroke(&polyline(&[*start, *end], mapping, false), stroke(line));
            let head = (style.line_width * 4.0).max(8.0);
            for (tip, from, ending) in [(*end, *start, endings.1), (*start, *end, endings.0)] {
                match ending {
                    LineEnd::ClosedArrow => frame.fill(
                        &polyline(&arrow_head(from, tip, head), mapping, true),
                        color(super::paper::pen(line, paper_mode), alpha),
                    ),
                    LineEnd::OpenArrow => {
                        let points = arrow_head(from, tip, head);
                        frame.stroke(
                            &polyline(&[points[1], points[0], points[2]], mapping, false),
                            stroke(line),
                        );
                    }
                    _ => {}
                }
            }
        }
        Kind::Markup {
            style: markup,
            quads,
        } => {
            for quad in quads {
                let bounds = quad.bounds();
                match markup {
                    TextMarkup::Highlight if axis_aligned(quad) => {
                        let (origin, size) = mapping.rect(bounds);
                        frame.fill_rectangle(origin, size, highlight_tint(style));
                    }
                    TextMarkup::Highlight => {
                        // Use the actual four corners, including skewed scans
                        // and diagonal labels. Their bounding box covers
                        // unrelated words while the new tiles are in flight.
                        frame.fill(
                            &polyline(&[quad.ul, quad.ur, quad.lr, quad.ll], mapping, true),
                            highlight_tint(style),
                        );
                    }
                    _ => {
                        let y = match markup {
                            TextMarkup::StrikeOut => (bounds.y0 + bounds.y1) / 2.0,
                            _ => bounds.y1 - 1.0,
                        };
                        frame.stroke(
                            &polyline(
                                &[Point::new(bounds.x0, y), Point::new(bounds.x1, y)],
                                mapping,
                                false,
                            ),
                            Stroke::default()
                                .with_color(color(
                                    super::paper::pen(markup_color(style), paper_mode),
                                    1.0,
                                ))
                                .with_width((1.5 * mapping.scale).max(1.0)),
                        );
                    }
                }
            }
        }
        Kind::Note => note_pin(frame, annotation, mapping),
        Kind::FreeText | Kind::Stamp | Kind::Other(_) => {
            let (origin, size) = mapping.rect(annotation.rect);
            frame.stroke(
                &Path::rectangle(origin, size),
                Stroke {
                    line_dash: LineDash {
                        segments: &dash,
                        offset: 0,
                    },
                    ..Stroke::default()
                        .with_color(Color::from_rgba(0.3, 0.3, 0.3, 0.8))
                        .with_width(1.0)
                },
            );
        }
    }
}

/// A draft note uses the same pin geometry as the saved PDF appearance.
pub fn note_pin(frame: &mut Frame, annotation: &Annotation, mapping: &Mapping) {
    let center = mapping.point(markup::frame(annotation).center());
    paint_pin(
        frame,
        center,
        mapping.scale,
        annotation.style.color.unwrap_or(Rgb::CREAM_CORAL),
    );
}

fn paint_pin(frame: &mut Frame, center: iced::Point, scale: f32, rgb: Rgb) {
    let stroke_rgb = super::window::markup_ui::palette::note_page_stroke(rgb);
    let lines = if rgb.luminance() > 0.45 {
        Color::from_rgb8(0x1c, 0x1e, 0x21)
    } else {
        Color::from_rgb8(255, 253, 250)
    };
    frame.fill(&Path::circle(center, 5.5 * scale), color(rgb, 0.96));
    frame.stroke(
        &Path::circle(center, 6.0 * scale),
        Stroke::default()
            .with_color(color(stroke_rgb, 1.0))
            .with_width(scale.max(1.0)),
    );
    for (half, y) in [(2.25, -0.9), (1.5, 0.9)] {
        let at = |x| iced::Point::new(center.x + x * scale, center.y + y * scale);
        frame.stroke(
            &Path::line(at(-half), at(half)),
            Stroke::default().with_color(lines).with_width(0.9 * scale),
        );
    }
}

pub fn note_glyph<'a, M: 'a>(rgb: Rgb) -> iced::Element<'a, M> {
    iced::widget::canvas(NoteGlyph(rgb))
        .width(18.0)
        .height(18.0)
        .into()
}

struct NoteGlyph(Rgb);

impl<M> iced::widget::canvas::Program<M> for NoteGlyph {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        paint_pin(&mut frame, iced::Point::new(9.0, 9.0), 16.0 / 14.0, self.0);
        vec![frame.into_geometry()]
    }
}

pub fn note_focus(frame: &mut Frame, annotation: &Annotation, mapping: &Mapping, color: Color) {
    let rect = markup::frame(annotation);
    let radius = rect.width().min(rect.height()) * mapping.scale / 2.0;
    frame.stroke(
        &Path::circle(mapping.point(rect.center()), radius),
        Stroke::default().with_color(color).with_width(1.5),
    );
}

pub fn eraser_circle(
    frame: &mut Frame,
    center: iced::Point,
    radius: f32,
    pressed: bool,
    accent: Color,
) {
    if pressed {
        frame.fill(&Path::circle(center, radius), accent.scale_alpha(0.10));
    }
    frame.stroke(
        &Path::circle(center, radius),
        Stroke::default()
            .with_width(1.0)
            .with_color(Color::WHITE.scale_alpha(0.90)),
    );
    frame.stroke(
        &Path::circle(center, (radius - 1.0).max(1.0)),
        Stroke::default()
            .with_width(1.0)
            .with_color(Color::from_rgba8(0x1C, 0x1E, 0x21, 0.75)),
    );
}

/// Non-circle Stroke Eraser cursor: four diagonal arms with a clear
/// center gap marking the exact hit point, haloed in white so it reads clearly
/// over both light paper and dark scans. Switches to full accent over a stroke.
pub fn eraser_object_cross(
    frame: &mut Frame,
    center: iced::Point,
    hovered_target: bool,
    pressed: bool,
    accent: Color,
) {
    let (inner, outer) = if pressed { (1.0, 4.0) } else { (1.25, 4.5) };
    let arms = Path::new(|path| {
        for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            path.move_to(iced::Point::new(
                center.x + sx * inner,
                center.y + sy * inner,
            ));
            path.line_to(iced::Point::new(
                center.x + sx * outer,
                center.y + sy * outer,
            ));
        }
    });
    frame.stroke(
        &arms,
        Stroke {
            line_cap: LineCap::Round,
            ..Stroke::default()
                .with_width(3.5)
                .with_color(Color::WHITE.scale_alpha(0.92))
        },
    );
    let ink_color = if hovered_target || pressed {
        accent
    } else {
        Color::from_rgba8(0x1C, 0x1E, 0x21, 0.85)
    };
    frame.stroke(
        &arms,
        Stroke {
            line_cap: LineCap::Round,
            ..Stroke::default()
                .with_width(if pressed { 2.0 } else { 1.5 })
                .with_color(ink_color)
        },
    );
}

pub fn circle_ink(
    frame: &mut Frame,
    annotation: &Annotation,
    mapping: &Mapping,
    paper_mode: super::PaperMode,
) {
    let Kind::Ink(strokes) = &annotation.kind else {
        return;
    };
    let style = annotation.style;
    let rgb = super::paper::pen(style.color.unwrap_or(Rgb::BLACK), paper_mode);
    let ink = color(rgb, style.opacity);
    let width = style.line_width * mapping.scale;
    let dash = (style.line_width * 3.0).max(3.0) * mapping.scale;
    let segments = [dash, dash];
    let stroke = Stroke {
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        line_dash: if style.dashed {
            LineDash {
                segments: &segments,
                offset: 0,
            }
        } else {
            LineDash::default()
        },
        ..Stroke::default().with_width(width).with_color(ink)
    };
    for points in strokes {
        if let Some(first) = points.first()
            && points.iter().all(|point| point == first)
        {
            frame.fill(&Path::circle(mapping.point(*first), width / 2.0), ink);
        } else {
            frame.stroke(&polyline(points, mapping, false), stroke);
        }
    }
}

pub fn eraser_outline(
    frame: &mut Frame,
    annotation: &Annotation,
    mapping: &Mapping,
    accent: Color,
) {
    let color = accent.scale_alpha(0.65);
    if annotation.kind == Kind::Note {
        note_focus(frame, annotation, mapping, color);
        return;
    }
    let stroke = Stroke {
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default().with_color(color).with_width(1.5)
    };
    let mut outline =
        |points: &[Point], closed| frame.stroke(&polyline(points, mapping, closed), stroke);
    match &annotation.kind {
        Kind::Ink(strokes) => {
            for points in strokes {
                outline(points, false);
            }
        }
        Kind::Line { start, end, .. } => outline(&[*start, *end], false),
        Kind::PolyLine(points) => outline(points, false),
        Kind::Polygon(points) => outline(points, true),
        Kind::Circle => outline(&ellipse_points(annotation.rect), true),
        Kind::Markup { quads, .. } => {
            for quad in quads {
                outline(&[quad.ul, quad.ur, quad.lr, quad.ll], true);
            }
        }
        _ => outline(&rect_points(markup::frame(annotation)), true),
    }
}

/// A redaction mark's outline: its selection's box, without the handles.
/// Marks are saved without one of their own, so it keeps its width at
/// every zoom.
pub fn redaction_outline(
    frame: &mut Frame,
    mark: &Annotation,
    mapping: &Mapping,
    device_scale: f32,
) {
    let (origin, size) = mapping.rect(markup::frame(mark));
    let pixels = Pixels::new(device_scale);
    selection_box(frame, origin, size, false, REDACTION_LINE, &pixels);
}

/// The rectangular selection, framed as a selected annotation is, over a
/// light tint of the accent: with its handles once chosen, without them
/// while it is being drawn.
pub fn area(
    frame: &mut Frame,
    area: Rect,
    mapping: &Mapping,
    accent: Color,
    handles: bool,
    device_scale: f32,
) {
    let (origin, size) = mapping.rect(area);
    frame.fill_rectangle(origin, size, Color { a: 0.08, ..accent });
    selection_rect(frame, origin, size, handles, device_scale);
}

/// A selection over `origin` and `size`, framed as a selected annotation
/// is, with its eight handles when `handles`.
pub fn selection_rect(
    frame: &mut Frame,
    origin: iced::Point,
    size: Size,
    handles: bool,
    device_scale: f32,
) {
    let pixels = Pixels::new(device_scale);
    selection_box(frame, origin, size, handles, SELECTION_LINE, &pixels);
}

/// The line around a text box, in coral: four short corners, whose ends run
/// on along the sides until they meet as `joined` goes from 0 to 1.
pub fn text_outline(frame: &mut Frame, origin: iced::Point, size: Size, shown: f32, joined: f32) {
    const CURVE: f32 = 7.0;
    const ARM: f32 = 5.0;
    let stroke = Stroke::default()
        .with_width(1.25)
        .with_line_cap(LineCap::Round)
        .with_color(SELECTION.scale_alpha(shown));
    let curve = CURVE.min(size.width / 2.0).min(size.height / 2.0);
    let (right, bottom) = (origin.x + size.width, origin.y + size.height);
    let arm = |side: f32| {
        let half = side / 2.0 - curve;
        let short = ARM.min(half);
        curve + short + (half - short) * joined
    };
    let (along, down) = (arm(size.width), arm(size.height));
    let path = Path::new(|path| {
        if joined == 1.0 {
            path.move_to(iced::Point::new(origin.x + size.width / 2.0, origin.y));
        }
        // Clockwise, so that the corners join into one closed line.
        for (x, y, from, to) in [
            (right, origin.y, (-1.0, 0.0), (0.0, 1.0)),
            (right, bottom, (0.0, -1.0), (-1.0, 0.0)),
            (origin.x, bottom, (1.0, 0.0), (0.0, -1.0)),
            (origin.x, origin.y, (0.0, 1.0), (1.0, 0.0)),
        ] {
            let at = |(dx, dy): (f32, f32), by: f32| iced::Point::new(x + dx * by, y + dy * by);
            let reach = |(dx, _): (f32, f32)| if dx == 0.0 { down } else { along };
            if joined < 1.0 {
                path.move_to(at(from, reach(from)));
            }
            path.line_to(at(from, curve));
            path.quadratic_curve_to(at(from, 0.0), at(to, curve));
            path.line_to(at(to, reach(to)));
        }
        if joined == 1.0 {
            path.close();
        }
    });
    frame.stroke(&path, stroke);
}

/// The selection of `annotation`, the same in every theme: a 1 pixel box
/// in half-transparent coral, red for a redaction mark, with coral handles
/// centred on it: round at the corners, a short bar along each side. The
/// line sits on whole screen pixels, so it is never blurred by
/// anti-aliasing. A line annotation has only its two end handles,
/// and one that cannot be resized only the box. A text box has an outline of
/// its own. `device_scale` is the window's pixels per logical pixel.
pub fn selection(frame: &mut Frame, annotation: &Annotation, mapping: &Mapping, device_scale: f32) {
    let pixels = Pixels::new(device_scale);
    if let Kind::Line { start, end, .. } = annotation.kind {
        for point in [start, end] {
            let point = mapping.point(point);
            pixels.handle(
                frame,
                pixels.snap(point.x),
                pixels.snap(point.y),
                HANDLE,
                HANDLE,
            );
        }
        return;
    }
    let (origin, size) = mapping.rect(markup::frame(annotation));
    let line = if annotation.kind == Kind::Redact {
        REDACTION_LINE
    } else {
        SELECTION_LINE
    };
    selection_box(
        frame,
        origin,
        size,
        markup::resizable(annotation),
        line,
        &pixels,
    );
}

/// The selection's box over `origin` and `size`, drawn in `line`, with
/// its eight handles when `handles`.
fn selection_box(
    frame: &mut Frame,
    origin: iced::Point,
    size: Size,
    handles: bool,
    line: Color,
    pixels: &Pixels,
) {
    let one = pixels.one;
    let (left, top) = (pixels.snap(origin.x), pixels.snap(origin.y));
    let (right, bottom) = (
        pixels.snap(origin.x + size.width),
        pixels.snap(origin.y + size.height),
    );
    // Top and bottom run the full width; the sides fill in between, so no
    // pixel of the half-transparent line is painted twice.
    let width = right - left + one;
    let side = (bottom - top - one).max(0.0);
    for (x, y, w, h) in [
        (left, top, width, one),
        (left, bottom, width, one),
        (left, top + one, one, side),
        (right, top + one, one, side),
    ] {
        frame.fill_rectangle(iced::Point::new(x, y), Size::new(w, h), line);
    }
    if handles {
        let middle_x = pixels.snap((left + right) / 2.0);
        let middle_y = pixels.snap((top + bottom) / 2.0);
        for (x, y) in handle_positions() {
            let pick = |side: i8, low: f32, middle: f32, high: f32| match side {
                -1 => low,
                1 => high,
                _ => middle,
            };
            // A round handle at each corner and a bar along each side.
            let long = |edge: f32| (edge / 3.0).clamp(BAR, BAR_LENGTH);
            let (width, height) = match (x, y) {
                (0, _) => (long(right - left), BAR),
                (_, 0) => (BAR, long(bottom - top)),
                _ => (HANDLE, HANDLE),
            };
            pixels.handle(
                frame,
                pick(x, left, middle_x, right),
                pick(y, top, middle_y, bottom),
                width,
                height,
            );
        }
    }
}

/// Across a round handle, and the thickness of a side's bar.
const HANDLE: f32 = 10.0;
const BAR: f32 = 8.0;
const BAR_LENGTH: f32 = 20.0;

/// Whole screen pixels for the selection.
struct Pixels {
    /// Screen pixels per logical pixel.
    scale: f32,
    /// One logical pixel, as a whole number of screen pixels.
    one: f32,
}

impl Pixels {
    fn new(device_scale: f32) -> Self {
        let scale = device_scale.max(0.01);
        Self {
            scale,
            one: scale.round().max(1.0) / scale,
        }
    }

    /// `value` moved down to the edge of a screen pixel.
    fn snap(&self, value: f32) -> f32 {
        (value * self.scale).floor() / self.scale
    }

    /// A handle `width` by `height`, centred on the line at `x`, `y`.
    fn handle(&self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let half = self.one / 2.0;
        for (inset, color) in [(0.0, Color::WHITE), (1.5, SELECTION)] {
            let size = Size::new(width - 2.0 * inset, height - 2.0 * inset);
            let corner =
                iced::Point::new(x + half - size.width / 2.0, y + half - size.height / 2.0);
            let radius = size.width.min(size.height) / 2.0;
            frame.fill(&Path::rounded_rectangle(corner, size, radius.into()), color);
        }
    }
}

/// Cove's coral, for the selection's line and handles.
const SELECTION: Color = Color::from_rgb(184.0 / 255.0, 87.0 / 255.0, 59.0 / 255.0);
const SELECTION_LINE: Color = Color {
    a: 0.55,
    ..SELECTION
};

/// The selection line of a redaction mark: its red at half opacity.
const REDACTION_LINE: Color = Color::from_rgba(0.85, 0.1, 0.1, 0.5);
