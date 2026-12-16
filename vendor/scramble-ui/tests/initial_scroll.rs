//! A remounted document starts where the reader left it. A rebuild
//! during scrolling must leave the live widget in charge.
use iced::advanced::{clipboard, renderer::Headless};
use iced::mouse::{Cursor, Event as Mouse, ScrollDelta};
use iced::widget::{scrollable, space};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};

#[test]
fn first_report_preserves_fractional_offsets_and_later_frames_respect_input() {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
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
fn wheel_distance_scales_platform_lines_and_preserves_point_units() {
    let line = if cfg!(target_os = "macos") { 15. } else { 60. };
    for speed in [0.65, 1., 1.5] {
        let lines = ScrollDelta::Lines { x: 0., y: -1. };
        let pixels = ScrollDelta::Pixels { x: 2., y: -15. };
        let down = iced::Vector::new(0., line * speed);
        assert_eq!(scrollable::wheel_distance(lines, false, speed), down);
        let shifted = if cfg!(target_os = "macos") {
            down
        } else {
            iced::Vector::new(down.y, 0.)
        };
        assert_eq!(scrollable::wheel_distance(lines, true, speed), shifted);
        for shift in [false, true] {
            assert_eq!(
                scrollable::wheel_distance(pixels, shift, speed),
                iced::Vector::new(-2., 15.) * speed
            );
        }
    }
}
