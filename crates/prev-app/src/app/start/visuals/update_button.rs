//! The ↻ beside Start's gear in public builds. It shows the
//! updater's state; the tooltip carries the words.
use std::time::Instant;

use iced::widget::canvas::{Frame, Path, path};
use iced::{Event, Point, Rectangle, Renderer, mouse};

use super::*;
use crate::app::updates::{Event as Update, Look, START_BUTTON};

const BOX: f32 = 30.0;
const GLYPH: f32 = 16.0;

pub(super) fn shown() -> bool {
    START_BUTTON.with_borrow(Option::is_some)
}

pub(super) fn button_view() -> Option<Element<'static, Message>> {
    let (look, tip) = START_BUTTON.with_borrow(Clone::clone)?;
    let glyph: Element<'static, Message> = match look {
        Look::Busy => canvas(Arrow).width(BOX).height(BOX).into(),
        Look::Failed => container(icon::icon(Icon::SyncProblem, GLYPH))
            .center_x(BOX)
            .center_y(BOX)
            .into(),
        Look::Idle | Look::Ready => container(icon::icon(Icon::Refresh, GLYPH))
            .center_x(BOX)
            .center_y(BOX)
            .into(),
    };
    let face: Element<'static, Message> = if look == Look::Ready {
        stack![glyph, canvas(Dot).width(BOX).height(BOX)].into()
    } else {
        glyph
    };
    let control = button(face)
        .padding(0)
        .on_press_maybe((look != Look::Busy).then_some(Message::Updates(Update::Button)))
        .style(|theme, status| chrome_button(theme, status, 8.0, false));
    Some(bar::hover(bar::shade::eased(control), tip))
}

/// The ready badge: a coral dot just past the arrowhead's top right corner,
/// clear of its ink and inside the button's rounded corner.
struct Dot;

impl canvas::Program<Message> for Dot {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill(
            &Path::circle(Point::new(23.5, 7.5), 3.0),
            bar::accent(theme),
        );
        vec![frame.into_geometry()]
    }
}

/// The ↻ glyph's outline, turning once a second while a check runs.
/// Text cannot rotate, so this draws the icon font's own outline. With
/// reduced motion it rests upright.
struct Arrow;

impl canvas::Program<Message> for Arrow {
    type State = Option<Instant>;

    fn update(
        &self,
        first: &mut Option<Instant>,
        event: &Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            first.get_or_insert(*now);
        }
        (!ui::motion::reduced()).then(canvas::Action::request_redraw)
    }

    fn draw(
        &self,
        first: &Option<Instant>,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let turn = match first {
            Some(start) if !ui::motion::reduced() => start.elapsed().as_secs_f32().fract(),
            _ => 0.0,
        };
        let mut frame = Frame::new(renderer, bounds.size());
        frame.translate(Vector::new(bounds.width / 2.0, bounds.height / 2.0));
        frame.rotate(turn * std::f32::consts::TAU);
        let ink = ui::Scheme::of(theme).on_surface_variant;
        OUTLINE.with(|arrow| frame.fill(arrow, ink));
        vec![frame.into_geometry()]
    }
}

thread_local! {
    static OUTLINE: Path = outline();
}

/// Material Symbols draws on a 960-unit em with the ↻ centred at (480,
/// 480), y up; this maps it to a `GLYPH`-point path centred on the origin.
fn outline() -> Path {
    struct Pen(path::Builder);
    const SCALE: f32 = GLYPH / 960.0;
    fn at(x: f32, y: f32) -> Point {
        Point::new((x - 480.0) * SCALE, (480.0 - y) * SCALE)
    }
    impl ttf_parser::OutlineBuilder for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to(at(x, y));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to(at(x, y));
        }
        fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
            self.0.quadratic_curve_to(at(x1, y1), at(x, y));
        }
        fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
            self.0.bezier_curve_to(at(x1, y1), at(x2, y2), at(x, y));
        }
        fn close(&mut self) {
            self.0.close();
        }
    }
    // `FILES[2]` is the outlined icon font that `icon::icon` draws with.
    let face = ttf_parser::Face::parse(ui::font::FILES[2], 0).expect("bundled icon font");
    let mut pen = Pen(path::Builder::new());
    if let Some(glyph) = face.glyph_index(Icon::Refresh.codepoint()) {
        face.outline_glyph(glyph, &mut pen);
    }
    pen.0.build()
}
