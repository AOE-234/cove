//! A page let go of in mid-drag glides on, even past a frame that took long
//! to draw.
use std::time::{Duration, Instant};

use iced::advanced::{clipboard, renderer::Headless};
use iced::mouse::{Button, Cursor, Event as Mouse};
use iced::widget::{scrollable, space};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};

#[test]
fn a_slow_frame_does_not_end_the_hands_glide() {
    let renderer = Renderer::new(Font::DEFAULT, Pixels(16.), Some("tiny-skia"));
    let mut renderer = iced::futures::executor::block_on(renderer).unwrap();
    let mut cache = Cache::default();
    let mut at = 0.;
    let mut send = |event: Event, y: f32| {
        let page: Element<'_, f32, Theme, Renderer> = scrollable(space().width(100).height(9000))
            .height(100)
            .grab_pan()
            .viewport_hand(Some(true))
            .on_scroll(|view| view.absolute_offset().y)
            .into();
        let mut ui = UserInterface::build(
            page,
            Size::new(100., 100.),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        let mut heard = Vec::new();
        let _ = ui.update(
            &[event],
            Cursor::Available(Point::new(50., y)),
            &mut renderer,
            &mut clipboard::Null,
            &mut heard,
        );
        cache = ui.into_cache();
        at = heard.last().copied().unwrap_or(at);
        at
    };
    send(Event::Mouse(Mouse::ButtonPressed(Button::Left)), 90.);
    for y in [80., 60., 40., 20.] {
        // waits: the Hand reads its speed off the real clock.
        std::thread::sleep(Duration::from_millis(8));
        let position = Point::new(50., y);
        send(Event::Mouse(Mouse::CursorMoved { position }), y);
    }
    let let_go = send(Event::Mouse(Mouse::ButtonReleased(Button::Left)), 20.);
    let start = Instant::now();
    let mut frame = |ms| {
        let now = start + Duration::from_millis(ms);
        send(Event::Window(window::Event::RedrawRequested(now)), 20.)
    };
    let steps = [frame(8), frame(208), frame(216), frame(224)];
    assert!(let_go < steps[0], "{let_go} {steps:?}");
    assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
}
