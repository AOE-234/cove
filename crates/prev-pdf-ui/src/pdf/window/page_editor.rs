//! Let an open form or note keep keyboard focus while page drags reach its canvas.
use iced::advanced::layout::Layout;
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Rectangle, Theme};

struct PageEditor<'a, Message> {
    content: Element<'a, Message>,
    viewer: &'a super::PdfViewer,
}

/// The editor keeps its focus, text and keyboard events while Hand takes left drags.
pub(super) fn hand_aware<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    viewer: &'a super::PdfViewer,
) -> Element<'a, Message> {
    Element::new(PageEditor {
        content: content.into(),
        viewer,
    })
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for PageEditor<'a, Message> {
    crate::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, draw, overlay
    );

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.viewer.hand_active()
            && matches!(
                event,
                Event::Mouse(
                    mouse::Event::ButtonPressed(mouse::Button::Left)
                        | mouse::Event::ButtonReleased(mouse::Button::Left)
                        | mouse::Event::CursorMoved { .. }
                )
            )
        {
            return;
        }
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
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.viewer.hand_active() {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}
