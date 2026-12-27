//! A switch's knob glides across like the pill of a segmented control, and
//! is there at once with Reduced Motion.

use std::time::{Duration, Instant};

use iced::advanced::clipboard;
use iced::advanced::renderer::{Headless, Style};
use iced::mouse::Cursor;
use iced::widget::{column, space, toggler};
use iced::{Color, Element, Event, Pixels, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, State, UserInterface};
use scramble_ui::motion::set_reduced;

const SIZE: Size = Size::new(60., 60.);

struct Rig {
    renderer: Renderer,
    cache: Cache,
    start: Instant,
}

impl Rig {
    fn new() -> Self {
        let renderer = Renderer::new(iced::Font::DEFAULT, Pixels(16.), Some("tiny-skia"));
        Self {
            renderer: iced::futures::executor::block_on(renderer).unwrap(),
            cache: Cache::default(),
            start: Instant::now(),
        }
    }

    /// Draws a switch `down` points from the top. Gives the middle of the
    /// knob, and whether another frame is wanted.
    fn frame(&mut self, on: bool, down: u32, ms: u64) -> (f32, bool) {
        let switch: Element<'_, bool> = column![
            space().height(down),
            toggler(on)
                .on_toggle(|on| on)
                .size(20)
                .style(|_: &Theme, _| toggler::Style {
                    background: Color::WHITE.into(),
                    background_border_width: 0.,
                    background_border_color: Color::WHITE,
                    foreground: Color::BLACK.into(),
                    foreground_border_width: 0.,
                    foreground_border_color: Color::WHITE,
                    text_color: None,
                    border_radius: None,
                    padding_ratio: 0.2,
                }),
        ]
        .into();
        let mut ui = UserInterface::build(
            switch,
            SIZE,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let now = self.start + Duration::from_millis(ms);
        let (state, _) = ui.update(
            &[Event::Window(window::Event::RedrawRequested(now))],
            Cursor::Unavailable,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        let more = matches!(
            state,
            State::Updated {
                redraw_request: window::RedrawRequest::NextFrame,
                ..
            }
        );
        let style = Style {
            text_color: Color::BLACK,
        };
        ui.draw(
            &mut self.renderer,
            &Theme::Light,
            &style,
            Cursor::Unavailable,
        );
        self.cache = ui.into_cache();
        let shot = self
            .renderer
            .screenshot(Size::new(60, 60), 1., Color::WHITE);
        let dark: Vec<f32> = shot
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[0] < 128)
            .map(|(at, _)| (at % 60) as f32 + 0.5)
            .collect();
        (dark.iter().sum::<f32>() / dark.len() as f32, more)
    }
}

#[test]
fn the_knob_glides_across_and_then_rests() {
    set_reduced(false);
    let mut rig = Rig::new();
    let off = rig.frame(false, 0, 0);
    assert_eq!(off, (10., false));
    let steps: Vec<_> = [8, 24, 48, 80].map(|ms| rig.frame(true, 0, ms)).into();
    for pair in steps.windows(2) {
        assert!(pair[0].0 < pair[1].0 && pair[1].1, "{steps:?}");
    }
    assert!(steps[0].0 > 10. && steps[3].0 < 30., "{steps:?}");
    assert_eq!(rig.frame(true, 0, 140), (30., false));
    assert_eq!(rig.frame(true, 0, 150), (30., false));
    // Turned back halfway, it leaves from where it is.
    let (there, _) = rig.frame(false, 0, 200);
    let (back, _) = rig.frame(true, 0, 210);
    assert!(there < 30. && back > there, "{there} {back}");
}

#[test]
fn the_knob_is_there_at_once_with_reduced_motion_or_in_another_place() {
    set_reduced(true);
    let mut rig = Rig::new();
    rig.frame(false, 0, 0);
    assert_eq!(rig.frame(true, 0, 8), (30., false));
    set_reduced(false);
    let mut rig = Rig::new();
    rig.frame(false, 0, 0);
    // Another setting's switch, further down a page that took this one's place.
    assert_eq!(rig.frame(true, 30, 8), (30., false));
}
