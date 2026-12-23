//! Add keyboard behavior to the existing sheet controls without changing
//! pointer hit areas, swatch tooltips, or button measurements.
use super::Scheme;
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Event, Rectangle, Theme, mouse};

pub fn button<'a, Message: Clone + 'a>(
    face: impl Into<Element<'a, Message>>,
    event: Message,
) -> Element<'a, Message> {
    iced::widget::stack![face.into(), Element::new(KeyTarget(event))].into()
}

struct KeyTarget<Message>(Message);

#[derive(Default)]
struct Focus(bool);

impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.0
    }
    fn focus(&mut self) {
        self.0 = true;
    }
    fn unfocus(&mut self) {
        self.0 = false;
    }
}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for KeyTarget<Message> {
    crate::delegate_widget!(fill);

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _: &iced::Renderer,
        op: &mut dyn Operation,
    ) {
        op.focusable(None, layout.bounds(), tree.state.downcast_mut::<Focus>());
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let focus = tree.state.downcast_mut::<Focus>();
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            focus.unfocus();
        } else if focus.is_focused() && pressed(event, shell) {
            shell.publish(self.0.clone());
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        if tree.state.downcast_ref::<Focus>().is_focused() {
            ring(renderer, theme, layout.bounds());
        }
    }
}

/// Whether `event` presses the focused control: Return or Space, which it takes.
pub(crate) fn pressed<M>(event: &Event, shell: &mut Shell<'_, M>) -> bool {
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(Named::Enter | Named::Space),
        modifiers,
        repeat,
        ..
    }) = event
    else {
        return false;
    };
    if !modifiers.is_empty() || shell.is_event_captured() {
        return false;
    }
    shell.capture_event();
    // Holding Return must not confirm a second action.
    !repeat
}

/// The keyboard's ring around the focused control at `bounds`.
pub(crate) fn ring(renderer: &mut iced::Renderer, theme: &Theme, bounds: Rectangle) {
    let scheme = Scheme::of(theme);
    let mut line = |grow, radius: f32, width, color| {
        renderer.fill_quad(
            renderer::Quad {
                bounds: bounds.expand(grow),
                border: iced::border::rounded(radius).width(width).color(color),
                ..Default::default()
            },
            iced::Color::TRANSPARENT,
        );
    };
    // Separate the ring from solid buttons. On the dark sheet
    // the Save fill needs a slightly deeper edge for 3:1 contrast.
    if scheme.dark {
        let edge = scramble_ui::blend(scheme.menu, scheme.surface, 0.25);
        line(1., 9., 1., edge);
    }
    line(3., 11., 2., scheme.primary);
}
