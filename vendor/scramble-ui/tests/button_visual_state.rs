use std::cell::Cell;
use std::time::{Duration, Instant};

use iced::advanced::renderer::{Headless, Style};
use iced::advanced::{clipboard, widget::Operation};
use iced::mouse::{self, Button, Cursor};
use iced::widget::{button, responsive, text, tooltip};
use iced::{Element, Event, Pixels, Point, Rectangle, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{State, UserInterface};

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(
        iced::Font::DEFAULT,
        Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap()
}

fn responsive_button() -> Element<'static, ()> {
    responsive(|_| button("A").width(60).height(30).on_press(()).into())
        .width(iced::Shrink)
        .height(iced::Shrink)
        .into()
}

fn check_redraws(element: Element<'_, ()>, y: f32) {
    let mut renderer = renderer();
    let mut view = UserInterface::build(
        element,
        Size::new(200., 120.),
        Default::default(),
        &mut renderer,
    );
    let inside = Point::new(20., y);
    let outside = Point::new(110., y);
    let now = Instant::now();
    let redraw = || Event::Window(window::Event::RedrawRequested(now));
    let mut send = |event, position, wanted, count| {
        let mut messages = Vec::new();
        let (state, _) = view.update(
            &[event],
            Cursor::Available(position),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        let State::Updated { redraw_request, .. } = state else {
            panic!("layout became outdated");
        };
        assert_eq!(redraw_request, wanted);
        assert_eq!(messages.len(), count);
    };
    use window::RedrawRequest::{NextFrame, Wait};
    send(redraw(), outside, Wait, 0);
    send(
        Event::Mouse(mouse::Event::CursorMoved { position: inside }),
        inside,
        NextFrame,
        0,
    );
    send(redraw(), inside, Wait, 0);
    send(
        Event::Mouse(mouse::Event::CursorMoved { position: inside }),
        inside,
        Wait,
        0,
    );
    send(
        Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
        inside,
        NextFrame,
        0,
    );
    send(redraw(), inside, Wait, 0);
    send(
        Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
        inside,
        NextFrame,
        1,
    );
    send(redraw(), inside, Wait, 0);
    send(
        Event::Mouse(mouse::Event::CursorMoved { position: outside }),
        outside,
        NextFrame,
        0,
    );
    send(redraw(), outside, Wait, 0);
}

#[test]
fn button_rebuilt_by_responsive_repaints_on_hover() {
    check_redraws(responsive_button(), 15.);
}

#[test]
fn button_inside_popover_repaints_on_hover() {
    // Its own way in, when motion is on, asks for frames too.
    scramble_ui::motion::set_reduced(true);
    let anchor = iced::widget::space().width(60).height(30);
    check_redraws(
        scramble_ui::popover::popover(anchor, Some(responsive_button()), ()).into(),
        48.,
    );
}

#[test]
fn button_draw_uses_the_live_status() {
    let mut renderer = renderer();
    for enabled in [true, false] {
        let recorded = Cell::new(None);
        let face: button::Button<'_, (), Theme, Renderer> = button("A")
            .on_press_maybe(enabled.then_some(()))
            .style(|_, status| {
                recorded.set(Some(status));
                button::Style::default()
            });
        let mut view = UserInterface::build(
            face,
            Size::new(200., 120.),
            Default::default(),
            &mut renderer,
        );
        view.draw(
            &mut renderer,
            &Theme::Light,
            &Style::default(),
            Cursor::Available(Point::new(5., 5.)),
        );
        let expected = if enabled {
            button::Status::Hovered
        } else {
            button::Status::Disabled
        };
        assert_eq!(recorded.get(), Some(expected));
    }
}

#[test]
fn tooltip_closes_on_press_until_the_pointer_leaves() {
    #[derive(Default)]
    struct Tip(bool);
    impl Operation for Tip {
        fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
            children(self);
        }
        fn text(&mut self, _: Option<&iced::widget::Id>, _: Rectangle, text: &str) {
            self.0 |= text == "Hint";
        }
    }

    let mut renderer = renderer();
    let hint = || -> Element<'static, ()> {
        tooltip(
            button("A").width(60).height(30).on_press(()),
            text("Hint"),
            tooltip::Position::Bottom,
        )
        .delay(Duration::from_millis(450))
        .into()
    };
    let mut view = UserInterface::build(
        hint(),
        Size::new(200., 120.),
        Default::default(),
        &mut renderer,
    );
    let inside = Point::new(15., 15.);
    let outside = Point::new(100., 15.);
    let mut run = |view: &mut UserInterface<'_, (), Theme, Renderer>, event, position| {
        view.update(
            &[event],
            Cursor::Available(position),
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        let mut tip = Tip::default();
        view.operate(&renderer, &mut tip);
        tip.0
    };
    let moved = |position| Event::Mouse(mouse::Event::CursorMoved { position });
    let redraw_after = |ms| {
        Event::Window(window::Event::RedrawRequested(
            Instant::now() + Duration::from_millis(ms),
        ))
    };
    assert!(!run(&mut view, moved(inside), inside));
    assert!(run(&mut view, redraw_after(500), inside));
    assert!(!run(
        &mut view,
        Event::Mouse(mouse::Event::ButtonPressed(Button::Left)),
        inside
    ));
    assert!(!run(
        &mut view,
        Event::Mouse(mouse::Event::ButtonReleased(Button::Left)),
        inside
    ));
    assert!(!run(&mut view, redraw_after(1500), inside));
    assert!(!run(&mut view, moved(outside), outside));
    assert!(!run(&mut view, moved(inside), inside));
    assert!(run(&mut view, redraw_after(2000), inside));
}

#[test]
fn a_key_press_that_moves_focus_or_disables_a_button_lets_go_of_it() {
    use iced::keyboard::{self, Key, Modifiers, key};
    use scramble_ui::button::{Kind, button};

    #[derive(Clone, Copy, PartialEq)]
    enum Then {
        Unfocus,
        Disable,
        UnfocusUnderTheMouse,
        UnfocusAfterFocusedClick,
    }
    struct Focus(bool);
    impl Operation for Focus {
        fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
            children(self);
        }
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            _: Rectangle,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
        ) {
            if self.0 {
                state.focus();
            } else {
                state.unfocus();
            }
        }
    }

    let mut renderer = renderer();
    let inside = Point::new(20., 20.);
    for then in [
        Then::Unfocus,
        Then::Disable,
        Then::UnfocusUnderTheMouse,
        Then::UnfocusAfterFocusedClick,
    ] {
        let mouse = matches!(
            then,
            Then::UnfocusUnderTheMouse | Then::UnfocusAfterFocusedClick
        );
        let size = Size::new(200., 120.);
        let face = |enabled: bool| button(Kind::Filled, "A").on_press_maybe(enabled.then_some(()));
        let mut view = UserInterface::build(face(true), size, Default::default(), &mut renderer);
        if then != Then::UnfocusUnderTheMouse {
            view.operate(&renderer, &mut Focus(true));
        }
        let mut send = |view: &mut UserInterface<'_, (), Theme, Renderer>, event| {
            let mut messages = Vec::new();
            let (_, statuses) = view.update(
                &[event],
                Cursor::Available(inside),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            (statuses[0], messages.len())
        };
        let enter = Key::Named(key::Named::Enter);
        let press = if mouse {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left))
        } else {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: enter.clone(),
                modified_key: enter,
                physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                location: keyboard::Location::Standard,
                modifiers: Modifiers::empty(),
                text: None,
                repeat: false,
            })
        };
        assert_eq!(send(&mut view, press).1, usize::from(!mouse));
        let release = Event::Mouse(mouse::Event::ButtonReleased(Button::Left));
        let released = if then == Then::Disable {
            let cache = view.into_cache();
            let mut view = UserInterface::build(face(false), size, cache, &mut self::renderer());
            send(&mut view, release)
        } else {
            view.operate(&self::renderer(), &mut Focus(false));
            send(&mut view, release)
        };
        // A stuck button would swallow this release, meant for something else.
        // A mouse press still under way is not a stuck one.
        let wanted = if mouse {
            (iced::event::Status::Captured, 1)
        } else {
            (iced::event::Status::Ignored, 0)
        };
        assert_eq!(released, wanted);
    }
}

#[test]
fn a_held_key_presses_a_button_once() {
    use iced::keyboard::{self, Key, Modifiers, key};
    use scramble_ui::button::{Kind, button};

    struct FocusAll;
    impl Operation for FocusAll {
        fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
            children(self);
        }
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            _: Rectangle,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
        ) {
            state.focus();
        }
    }

    let mut renderer = renderer();
    for named in [key::Named::Enter, key::Named::Space] {
        let face = button(Kind::Filled, "A").on_press(());
        let mut view = UserInterface::build(
            face,
            Size::new(200., 120.),
            Default::default(),
            &mut renderer,
        );
        view.operate(&renderer, &mut FocusAll);
        let mut messages = Vec::new();
        for repeat in [false, true, true, true] {
            let key = Key::Named(named);
            let (_, statuses) = view.update(
                &[Event::Keyboard(keyboard::Event::KeyPressed {
                    modified_key: key.clone(),
                    key,
                    physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                    location: keyboard::Location::Standard,
                    modifiers: Modifiers::empty(),
                    text: None,
                    repeat,
                })],
                Cursor::Unavailable,
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            // Nothing behind the button may take the repeats either.
            assert_eq!(statuses, [iced::event::Status::Captured]);
        }
        assert_eq!(messages.len(), 1, "{named:?}");
    }
}

/// Frames a button asks for after the pointer comes onto it, at 120 a second.
#[test]
fn a_hovered_button_rests_once_its_shade_stops_changing() {
    use scramble_ui::button::{Kind, button};

    scramble_ui::motion::set_reduced(false);
    let mut renderer = renderer();
    let face = button(Kind::Filled, "A").on_press(());
    let mut view = UserInterface::<(), Theme, Renderer>::build(
        face,
        Size::new(200., 120.),
        Default::default(),
        &mut renderer,
    );
    let start = Instant::now();
    let mut send = |event, position| {
        let (state, _) = view.update(
            &[event],
            Cursor::Available(position),
            &mut renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
        matches!(
            state,
            State::Updated {
                redraw_request: window::RedrawRequest::NextFrame,
                ..
            }
        )
    };
    let (outside, inside) = (Point::new(190., 110.), Point::new(10., 10.));
    send(
        Event::Window(window::Event::RedrawRequested(start)),
        outside,
    );
    assert!(send(
        Event::Mouse(mouse::Event::CursorMoved { position: inside }),
        inside
    ));
    let mut frames = 1;
    while send(
        Event::Window(window::Event::RedrawRequested(
            start + Duration::from_secs_f32(frames as f32 / 120.),
        )),
        inside,
    ) {
        frames += 1;
    }
    assert!((10..=14).contains(&frames), "{frames} frames");
}
