//! A remounted document starts where the reader left it. A rebuild
//! during scrolling must leave the live widget in charge.
use iced::advanced::{clipboard, renderer::Headless};
use iced::mouse::{Cursor, Event as Mouse, ScrollDelta};
use iced::widget::{scrollable, space};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("tiny-skia")))
        .unwrap()
}

#[test]
fn a_reused_offscreen_row_reports_its_new_picture_once_when_shown() {
    let mut renderer = renderer();
    let mut cache = Cache::default();
    let mut frame = |key: u32, top: f32| {
        let picture = iced::widget::sensor(space().width(20).height(20))
            .key(key)
            .on_show(move |_| (key, true))
            .on_hide((key, false));
        let content: Element<'_, (u32, bool)> =
            iced::widget::column![space().height(top), picture].into();
        let mut ui = UserInterface::build(
            scrollable(content).height(100),
            Size::new(100., 100.),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            &[Event::Window(window::Event::RedrawRequested(
                std::time::Instant::now(),
            ))],
            Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        messages
    };
    assert!(frame(1, 200.).is_empty());
    assert!(frame(2, 200.).is_empty());
    assert_eq!(frame(2, 10.), [(2, true)]);
    assert!(frame(2, 10.).is_empty());
    assert_eq!(frame(2, 200.), [(2, false)]);
    assert!(frame(2, 200.).is_empty());
    assert_eq!(frame(3, 10.), [(3, true)]);
    assert_eq!(frame(4, 10.), [(4, true)]);
}

#[test]
fn first_report_preserves_fractional_offsets_and_later_frames_respect_input() {
    let mut renderer = renderer();
    let mut cache = Cache::default();
    let mut redraw = |initial: f32, wheel: bool| {
        let content = space().width(600).height(12000);
        let element: Element<'_, scrollable::AbsoluteOffset, Theme, Renderer> = scrollable(content)
            .direction(scrollable::Direction::Both {
                horizontal: Default::default(),
                vertical: Default::default(),
            })
            .initial_offset(scrollable::AbsoluteOffset {
                x: 17.625,
                y: initial,
            })
            .on_scroll(|view| view.absolute_offset())
            .into();
        let mut ui = UserInterface::build(
            element,
            Size::new(410., 680.),
            std::mem::take(&mut cache),
            &mut renderer,
        );
        let mut messages = vec![];
        let mut events = vec![Event::Window(window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))];
        if wheel {
            events.push(Event::Mouse(Mouse::WheelScrolled {
                delta: ScrollDelta::Pixels { x: 0., y: -41. },
            }));
        }
        let _ = ui.update(
            &events,
            Cursor::Available(Point::new(182., 201.)),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        messages
    };
    let first = redraw(9703.375, false);
    assert_eq!(
        first,
        [scrollable::AbsoluteOffset {
            x: 17.625,
            y: 9703.375
        }]
    );
    let moved = redraw(0., true);
    assert_eq!(moved.last().unwrap().y, 9744.375);
    assert!(redraw(0., false).is_empty());
}

#[test]
fn wheel_distance_keeps_mac_axes_and_scales_lines_by_fifteen_points() {
    for speed in [0.65, 1., 1.5] {
        // AppKit already puts a Shift-scroll on the intended axis.
        for shift in [false, true] {
            for (x, y, expected) in [
                (0., -1., iced::Vector::new(0., 15.)),
                (1., 0., iced::Vector::new(-15., 0.)),
            ] {
                let lines = ScrollDelta::Lines { x, y };
                assert_eq!(
                    scrollable::wheel_distance(lines, shift, speed),
                    expected * speed
                );
            }
            let pixels = ScrollDelta::Pixels { x: 2., y: -15. };
            assert_eq!(
                scrollable::wheel_distance(pixels, shift, speed),
                iced::Vector::new(-2., 15.) * speed
            );
        }
    }
}
