//! Shows its content and notes where it was drawn in the window, for
//! placing things dropped on it from outside iced, such as drags.

use std::cell::Cell;

use iced::advanced::layout::Layout;
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget};
use iced::mouse::Cursor;
use iced::{Element, Rectangle, Theme};

pub struct Probe<'a, Message> {
    content: Element<'a, Message>,
    bounds: &'a Cell<Rectangle>,
}

/// `content`, whose bounds in the window are kept in `bounds` each time it
/// is drawn.
pub fn probe<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    bounds: &'a Cell<Rectangle>,
) -> Element<'a, Message> {
    Element::new(Probe {
        content: content.into(),
        bounds,
    })
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Probe<'a, Message> {
    crate::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, update, mouse_interaction, overlay
    );

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.bounds.set(layout.bounds());
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}
