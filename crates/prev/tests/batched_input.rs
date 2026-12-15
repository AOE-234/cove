//! Exercise the same widget dispatch used at idle and for display-paced input.
#![cfg(target_os = "macos")]

use iced::advanced::{clipboard, renderer::Headless};
use iced::event::Status::{Captured, Ignored};
use iced::mouse::{Button, Cursor, Event as Mouse, ScrollDelta};
use iced::widget::{mouse_area, pick_list, row, space};
use iced::{Element, Event, Point, Size};
use iced_runtime::user_interface::{Cache, UserInterface};
use iced_winit::input::Batch;

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        iced::Font::DEFAULT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap()
}

#[test]
fn press_release_and_wheel_keep_their_own_positions_even_after_leaving() {
    let area = |side| {
        mouse_area(space().width(100).height(100))
            .on_right_press((side, "press"))
            .on_right_release((side, "release"))
            .on_scroll(move |_| (side, "wheel"))
    };
    let view: Element<'_, _> = row![area("left"), area("right")].into();
    let mut renderer = renderer();
    let mut ui = UserInterface::build(view, Size::new(200., 100.), Cache::default(), &mut renderer);
    let mut batch = Batch::default();
    let left = Point::new(10., 10.);
    let right = Point::new(110., 10.);
    let wheel = Mouse::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0., y: 4. },
    };
    // The first press has no move in this batch. It uses the previous frame's position.
    for (position, event) in [
        (left, Mouse::ButtonPressed(Button::Right)),
        (right, Mouse::CursorMoved { position: right }),
        (right, Mouse::ButtonReleased(Button::Right)),
        (right, wheel),
        (left, Mouse::CursorMoved { position: left }),
        (left, wheel),
    ] {
        batch.push(Event::Mouse(event), Cursor::Available(position));
    }
    batch.push(Event::Mouse(Mouse::CursorLeft), Cursor::Unavailable);
    batch.push(
        Event::Mouse(Mouse::ButtonPressed(Button::Right)),
        Cursor::Unavailable,
    );
    let mut messages = vec![];
    let (_, statuses) = batch.update(
        &mut ui,
        Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    assert_eq!(
        messages,
        [
            ("left", "press"),
            ("right", "release"),
            ("right", "wheel"),
            ("left", "wheel")
        ]
    );
    assert_eq!(
        statuses,
        [
            Captured, Ignored, Ignored, Captured, Ignored, Captured, Ignored, Ignored
        ]
    );
    // The idle loop reuses this storage for the next window.
    assert_eq!(batch.drain().count(), 8);
    messages.clear();
    batch.push(Event::Mouse(wheel), Cursor::Available(right));
    let (_, statuses) = batch.update(
        &mut ui,
        Cursor::Available(right),
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    assert_eq!(messages, [("right", "wheel")]);
    assert_eq!(statuses, [Captured]);
}

#[test]
fn click_opens_a_menu_then_the_overlay_receives_the_next_click() {
    let view: Element<'_, _> = pick_list(["one", "two"], None::<&str>, |option| option)
        .width(120)
        .text_size(16)
        .padding(5)
        .on_open("open")
        .into();
    let mut renderer = renderer();
    let mut ui = UserInterface::build(view, Size::new(200., 180.), Cache::default(), &mut renderer);
    let mut batch = Batch::default();
    for position in [Point::new(20., 10.), Point::new(20., 74.)] {
        for event in [
            Mouse::CursorMoved { position },
            Mouse::ButtonPressed(Button::Left),
            Mouse::ButtonReleased(Button::Left),
        ] {
            batch.push(Event::Mouse(event), Cursor::Available(position));
        }
    }
    let position = Point::new(180., 150.);
    let cursor = Cursor::Available(position);
    batch.push(Event::Mouse(Mouse::CursorMoved { position }), cursor);
    let mut messages = vec![];
    let (_, statuses) = batch.update(
        &mut ui,
        cursor,
        &mut renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    assert_eq!(messages, ["open", "two"]);
    assert_eq!(statuses[1], Captured);
    assert_eq!(statuses[4], Captured);
}
