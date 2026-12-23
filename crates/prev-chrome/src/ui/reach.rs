//! A small control that answers a little past its edges.
//!
//! The content keeps its size and its place, so nothing moves or looks
//! different. A pointer in the band around it counts as over it: the
//! content is told the pointer is at the nearest point inside it, so its
//! hover, its press and its click all agree. Keep the band within the
//! control's own room, under half the space to the next control, so a click
//! never reaches two.

use iced::advanced::layout::Layout;
use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Shell, Widget, renderer};
use iced::{Element, Event, Point, Rectangle, mouse};

/// `content`, answering `across` points to either side and over a band
/// `tall` points high, centred on it.
pub struct Reach<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    across: f32,
    tall: f32,
}

pub fn reach<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    across: f32,
    tall: f32,
) -> Reach<'a, Message, Theme, Renderer> {
    Reach {
        content: content.into(),
        across,
        tall,
    }
}

impl<Message, Theme, Renderer> Reach<'_, Message, Theme, Renderer> {
    /// The band the content answers over.
    fn band(&self, bounds: Rectangle) -> Rectangle {
        let height = self.tall.max(bounds.height);
        Rectangle {
            x: bounds.x - self.across,
            y: bounds.center_y() - height / 2.,
            width: bounds.width + 2. * self.across,
            height,
        }
    }

    /// The pointer as the content should see it.
    fn cursor(&self, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Cursor {
        match cursor {
            mouse::Cursor::Available(at)
                if !bounds.contains(at) && self.band(bounds).contains(at) =>
            {
                // Just inside the far edges, which `contains` leaves out.
                let inside = |value: f32, start: f32, length: f32| {
                    value.clamp(start, start + (length - 0.01).max(0.))
                };
                mouse::Cursor::Available(Point::new(
                    inside(at.x, bounds.x, bounds.width),
                    inside(at.y, bounds.y, bounds.height),
                ))
            }
            _ => cursor,
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Reach<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    crate::delegate_widget!(
        self.content,
        Message, Theme, Renderer => children, diff, size, size_hint, layout, operate, overlay
    );

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            self.cursor(layout.bounds(), cursor),
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let cursor = self.cursor(layout.bounds(), cursor);
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            self.cursor(layout.bounds(), cursor),
            viewport,
            renderer,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<Reach<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(reach: Reach<'a, Message, Theme, Renderer>) -> Self {
        Element::new(reach)
    }
}
