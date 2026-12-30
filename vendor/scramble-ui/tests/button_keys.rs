use iced::advanced::renderer::{self, Headless};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, clipboard, layout};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::mouse::{self, Button, Cursor};
use iced::widget::{column, text_input};
use iced::{Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme};
use iced_runtime::user_interface::{Cache, State, UserInterface};
use scramble_ui::button::{Kind, button};

#[derive(Debug, Clone, PartialEq)]
enum Said {
    Pressed,
    Typed(String),
}

struct Window {
    renderer: Renderer,
    cache: Cache,
}

struct FocusFirst(bool);
impl Operation for FocusFirst {
    fn traverse(&mut self, children: &mut dyn FnMut(&mut dyn Operation)) {
        children(self);
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        _: Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        if std::mem::take(&mut self.0) {
            state.focus();
        }
    }
}

fn face(enabled: bool) -> Element<'static, Said> {
    column![
        button(Kind::Filled, "Send")
            .height(40.)
            .on_press_maybe(enabled.then_some(Said::Pressed)),
        text_input("", "ab").on_input(Said::Typed).width(150),
    ]
    .into()
}

impl Window {
    fn new() -> Self {
        Self {
            renderer: iced::futures::executor::block_on(Renderer::new(
                iced::Font::DEFAULT,
                Pixels(16.),
                Some("tiny-skia"),
            ))
            .unwrap(),
            cache: Cache::default(),
        }
    }

    fn with<'a, M: 'a, R>(
        &mut self,
        element: impl Into<Element<'a, M>>,
        act: impl FnOnce(&mut UserInterface<'a, M, Theme, Renderer>, &mut Renderer) -> R,
    ) -> R {
        let size = Size::new(200., 200.);
        let cache = std::mem::take(&mut self.cache);
        let mut view = UserInterface::build(element, size, cache, &mut self.renderer);
        let result = act(&mut view, &mut self.renderer);
        self.cache = view.into_cache();
        result
    }

    fn send<'a, M: 'a>(
        &mut self,
        element: impl Into<Element<'a, M>>,
        event: Event,
        at: Point,
    ) -> Vec<M> {
        self.with(element, |view, renderer| {
            let mut said = Vec::new();
            let _ = view.update(
                &[event],
                Cursor::Available(at),
                renderer,
                &mut clipboard::Null,
                &mut said,
            );
            said
        })
    }

    fn focus_button(&mut self) {
        self.with(face(true), |view, renderer| {
            view.operate(renderer, &mut FocusFirst(true));
        });
    }
}

fn key(named: Named, modifiers: Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(named),
        modified_key: Key::Named(named),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: (named == Named::Space).then(|| " ".into()),
        repeat: false,
    })
}

const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(Button::Left));

#[test]
fn a_space_typed_in_a_clicked_field_does_not_press_the_button_before_it() {
    let field = Point::new(60., 50.);
    for off_between in [false, true] {
        let mut window = Window::new();
        window.focus_button();
        if off_between {
            window.send(face(false), RELEASE, Point::ORIGIN);
        }
        window.send(face(true), PRESS, field);
        window.send(face(true), RELEASE, field);
        let said = window.send(face(true), key(Named::Space, Modifiers::empty()), field);
        assert!(
            matches!(&said[..], [Said::Typed(text)] if text.contains(' ')),
            "off in between {off_between}: {said:?}"
        );
    }
}

#[test]
fn a_button_that_went_off_and_on_again_has_lost_the_keyboard() {
    let mut window = Window::new();
    window.focus_button();
    window.send(face(false), RELEASE, Point::ORIGIN);
    let space = key(Named::Space, Modifiers::empty());
    assert!(window.send(face(true), space, Point::ORIGIN).is_empty());
}

#[test]
fn only_a_plain_space_or_return_presses_the_focused_button() {
    for (named, modifiers, presses) in [
        (Named::Space, Modifiers::empty(), 1),
        (Named::Enter, Modifiers::empty(), 1),
        (Named::Space, Modifiers::SHIFT, 0),
        (Named::Enter, Modifiers::COMMAND, 0),
        (Named::Enter, Modifiers::ALT, 0),
    ] {
        let mut window = Window::new();
        window.focus_button();
        let said = window.send(face(true), key(named, modifiers), Point::ORIGIN);
        assert_eq!(said.len(), presses, "{modifiers:?} {named:?}");
    }
}

/// Room above the button that takes every release.
struct TakesReleases;

impl Widget<(), Theme, Renderer> for TakesReleases {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(60.), Length::Fixed(30.))
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(60., 30.))
    }
    fn draw(
        &self,
        _: &Tree,
        _: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: Cursor,
        _: &Rectangle,
    ) {
    }
    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, ()>,
        _: &Rectangle,
    ) {
        if *event == RELEASE && cursor.is_over(layout.bounds()) {
            shell.capture_event();
        }
    }
}

#[test]
fn a_release_taken_elsewhere_ends_the_press() {
    let plain = || -> Element<'static, ()> {
        iced::widget::button("A")
            .width(60)
            .height(30)
            .on_press(())
            .into()
    };
    let ours = || -> Element<'static, ()> {
        button(Kind::Filled, "A")
            .height(30.)
            .on_press_maybe(Some(()))
            .into()
    };
    let (above, over) = (Point::new(20., 15.), Point::new(20., 45.));
    for face in [&plain as &dyn Fn() -> Element<'static, ()>, &ours] {
        let face = || column![Element::new(TakesReleases), face()];
        let mut window = Window::new();
        assert!(window.send(face(), PRESS, over).is_empty());
        assert_eq!(window.send(face(), RELEASE, over), [()]);
        window.send(face(), PRESS, over);
        assert!(window.send(face(), RELEASE, above).is_empty());
        assert!(window.send(face(), RELEASE, over).is_empty());
    }
}

/// It is drawn as let go of at once, with nothing else happening.
#[test]
fn a_release_taken_elsewhere_draws_the_button_again() {
    let face = || {
        column![
            Element::new(TakesReleases),
            iced::widget::button("A").width(60).height(30).on_press(()),
        ]
    };
    let (above, over) = (Point::new(20., 15.), Point::new(20., 45.));
    let frame = Event::Window(iced::window::Event::RedrawRequested(
        std::time::Instant::now(),
    ));
    let mut window = Window::new();
    window.send(face(), PRESS, over);
    window.send(face(), frame, over);
    let asked = window.with(face(), |view, renderer| {
        let (state, _) = view.update(
            &[RELEASE],
            Cursor::Available(above),
            renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
        match state {
            State::Updated { redraw_request, .. } => redraw_request,
            State::Outdated => panic!("the view is up to date"),
        }
    });
    assert_eq!(asked, iced::window::RedrawRequest::NextFrame);
}
