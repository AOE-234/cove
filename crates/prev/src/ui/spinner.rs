//! A small Mac-style progress spinner: eight short spokes whose strength
//! steps round once a second, drawn in a theme colour. With reduced motion
//! it stands still.

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, LineCap, Path, Stroke};
use iced::{Color, Element, Event, Point, Rectangle, Renderer, Theme, mouse, window};

/// Eight equally spaced steps in a one-second turn.
const SPOKES: usize = 8;
const STEP_NS: u32 = 1_000_000_000 / SPOKES as u32;

struct Spinner {
    color: fn(&Theme) -> Color,
}

#[derive(Default)]
struct Started {
    first: Option<Instant>,
    next: Option<Instant>,
}

impl<M> canvas::Program<M> for Spinner {
    type State = Started;

    fn update(
        &self,
        state: &mut Started,
        event: &Event,
        _: Rectangle,
        _: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let first = *state.first.get_or_insert(*now);
            let elapsed = now.saturating_duration_since(first).subsec_nanos();
            let left = STEP_NS - elapsed % STEP_NS;
            state.next = Some(*now + Duration::from_nanos(u64::from(left)));
        }
        // A later tooltip deadline on a mouse move can replace the window's
        // wakeup. Include the current spoke deadline in that event too.
        if crate::ui::motion::reduced() {
            return None;
        }
        state.next.map(canvas::Action::request_redraw_at)
    }

    fn draw(
        &self,
        state: &Started,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let lead = if crate::ui::motion::reduced() {
            0
        } else {
            state.first.map_or(0, |start| {
                (start.elapsed().subsec_nanos() / STEP_NS) as usize
            })
        };
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = bounds.width.min(bounds.height) / 2.;
        let color = (self.color)(theme);
        for spoke in 0..SPOKES {
            let angle = spoke as f32 / SPOKES as f32 * std::f32::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let at = |r: f32| Point::new(center.x + sin * r, center.y - cos * r);
            // The lead spoke is darkest; those behind it fade out.
            let behind = (lead + SPOKES - spoke) % SPOKES;
            let alpha = 1.0 - behind as f32 * 0.7 / SPOKES as f32;
            frame.stroke(
                &Path::line(at(radius * 0.45), at(radius * 0.95)),
                Stroke {
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                        .with_color(color.scale_alpha(alpha))
                        .with_width((radius * 0.22).max(1.2))
                },
            );
        }
        vec![frame.into_geometry()]
    }
}

/// A spinner `size` points square, drawn in `color`.
pub fn spinner<'a, M: 'a>(size: f32, color: fn(&Theme) -> Color) -> Element<'a, M> {
    canvas::Canvas::new(Spinner { color })
        .width(size)
        .height(size)
        .into()
}

#[test]
fn preparing_photo_sleeps_until_the_next_spoke_even_after_a_late_frame() {
    let spinner = Spinner {
        color: |_| Color::BLACK,
    };
    let mut state = Started::default();
    let start = Instant::now();
    for (now, next) in [
        (0, 125),
        (87, 125),
        (125, 250),
        (507, 625),
        (999, 1000),
        (1001, 1125),
    ] {
        let event = Event::Window(window::Event::RedrawRequested(
            start + Duration::from_millis(now),
        ));
        let action = <Spinner as canvas::Program<()>>::update(
            &spinner,
            &mut state,
            &event,
            Rectangle::default(),
            mouse::Cursor::Unavailable,
        )
        .expect("the spinner is moving");
        assert_eq!(
            action.into_inner().1,
            window::RedrawRequest::At(start + Duration::from_millis(next))
        );
    }
}

#[test]
fn delayed_tip_does_not_replace_the_next_spoke() {
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::widget::{Space, row, tooltip};
    use iced::window::RedrawRequest;
    use iced_runtime::user_interface::{Cache, State, UserInterface};

    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let target = Space::new().width(120.).height(32.);
    let tip =
        tooltip(target, Space::new(), tooltip::Position::Bottom).delay(Duration::from_millis(500));
    let body = row![tip, spinner::<()>(14., |_| Color::BLACK)];
    let mut view = UserInterface::build(
        body,
        iced::Size::new(260., 64.),
        Cache::default(),
        &mut renderer,
    );
    let at = Point::new(20., 12.);
    let mut paint = |event| {
        let (state, _) = view.update(
            &[event],
            mouse::Cursor::Available(at),
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        let State::Updated { redraw_request, .. } = state else {
            panic!("stale view")
        };
        redraw_request
    };
    let start = Instant::now();
    let next = RedrawRequest::At(start + Duration::from_millis(125));
    assert_eq!(
        paint(Event::Window(window::Event::RedrawRequested(start))),
        next
    );
    let request = paint(Event::Mouse(mouse::Event::CursorMoved { position: at }));
    assert_eq!(request, next);
}
