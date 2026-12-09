//! A small Mac-style progress spinner: eight short spokes whose strength
//! steps round once a second, drawn in a theme colour. With reduced motion
//! it stands still.

use std::time::Instant;

use iced::widget::canvas::{self, Frame, LineCap, Path, Stroke};
use iced::{Color, Element, Event, Point, Rectangle, Renderer, Theme, mouse, window};

/// Spokes in one turn, and how long one turn takes.
const SPOKES: usize = 8;
const TURN_SECONDS: f32 = 1.0;

struct Spinner {
    color: fn(&Theme) -> Color,
}

/// When this spinner first drew, so its turn starts at its first spoke.
#[derive(Default)]
struct Started(Option<Instant>);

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
            state.0.get_or_insert(*now);
            if !crate::ui::motion::reduced() {
                return Some(canvas::Action::request_redraw());
            }
        }
        None
    }

    fn draw(
        &self,
        state: &Started,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let elapsed = state.0.map_or(0., |start| start.elapsed().as_secs_f32());
        let lead = if crate::ui::motion::reduced() {
            0
        } else {
            ((elapsed / TURN_SECONDS).fract() * SPOKES as f32) as usize % SPOKES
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
