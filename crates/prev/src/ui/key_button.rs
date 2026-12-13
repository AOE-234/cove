//! Add keyboard behavior to the existing sheet controls without changing
//! pointer hit areas, swatch tooltips, or button measurements.
use super::Scheme;
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Event, Fill, Length, Rectangle, Size, Theme, mouse};

pub(crate) fn button<'a, Message: Clone + 'a>(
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
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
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
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => focus.unfocus(),
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                modifiers,
                repeat,
                ..
            }) if focus.is_focused() && modifiers.is_empty() && !shell.is_event_captured() => {
                // Holding Return must not confirm a second action.
                if !repeat {
                    shell.publish(self.0.clone());
                }
                shell.capture_event();
            }
            _ => {}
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
            let scheme = Scheme::of(theme);
            // Separate the ring from solid buttons. On the dark sheet
            // the Save fill needs a slightly deeper edge for 3:1 contrast.
            if scheme.dark {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: layout.bounds().expand(1.),
                        border: iced::border::rounded(9.)
                            .width(1.)
                            .color(scramble_ui::blend(scheme.menu, scheme.surface, 0.25)),
                        ..Default::default()
                    },
                    iced::Color::TRANSPARENT,
                );
            }
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds().expand(3.),
                    border: iced::border::rounded(11.).width(2.).color(scheme.primary),
                    ..Default::default()
                },
                iced::Color::TRANSPARENT,
            );
        }
    }
}
