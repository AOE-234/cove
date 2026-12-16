//! The pointing hand over a Markdown document's links, as over a PDF's.
//!
//! iced's rich text asks for `Interaction::Pointer` over a link, which the
//! vendored winit shows as the arrow, since iced's buttons ask for it too.
//! The page canvas asks for `Interaction::Alias` over PDF links, which it
//! shows as the pointing hand; this wrapper asks for the same over the
//! links of the content it holds.

use iced::advanced::layout::Layout;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Point, Rectangle, Theme};

/// `content`, showing the pointing hand where it asks for `Pointer`.
pub fn pointing<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Pointing {
        content: content.into(),
    })
}

/// Wraps the Markdown reading page so Pan mode (or holding ⌘) shows open/closed
/// hand cursors and drags to scroll smoothly (design spec §4.3).
pub fn pan_surface<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    pan_mode: bool,
    command_held: bool,
    on_pan: impl Fn(f32, f32) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(PanSurface {
        content: content.into(),
        pan_mode,
        command_held,
        on_pan: Box::new(on_pan),
    })
}

#[derive(Default)]
struct PanState {
    press_origin: Option<Point>,
    last: Option<Point>,
    dragging: bool,
}

struct PanSurface<'a, Message> {
    content: Element<'a, Message>,
    pan_mode: bool,
    command_held: bool,
    on_pan: Box<dyn Fn(f32, f32) -> Message + 'a>,
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for PanSurface<'a, Message> {
    prev_chrome::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, draw, overlay
    );

    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<PanState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(PanState::default())
    }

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
        let state = tree.state.downcast_mut::<PanState>();
        let active = self.pan_mode || self.command_held;
        if !active && (state.dragging || state.press_origin.is_some()) {
            state.dragging = false;
            state.press_origin = None;
            state.last = None;
        }
        if active {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    if cursor.is_over(layout.bounds()) =>
                {
                    if let Some(pos) = cursor.position() {
                        state.press_origin = Some(pos);
                        state.last = Some(pos);
                        if self.pan_mode {
                            state.dragging = true;
                            shell.capture_event();
                            return;
                        }
                    }
                }
                Event::Mouse(mouse::Event::CursorMoved { position })
                    if state.press_origin.is_some() =>
                {
                    let origin = state.press_origin.unwrap();
                    if !state.dragging && origin.distance(*position) >= 4.0 {
                        state.dragging = true;
                    }
                    if state.dragging {
                        if let Some(prev) = state.last.replace(*position) {
                            let dx = prev.x - position.x;
                            let dy = prev.y - position.y;
                            if dx != 0.0 || dy != 0.0 {
                                shell.publish((self.on_pan)(dx, dy));
                            }
                        }
                        shell.capture_event();
                        return;
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                    if state.press_origin.is_some() =>
                {
                    let was_dragging = state.dragging;
                    state.dragging = false;
                    state.press_origin = None;
                    state.last = None;
                    if was_dragging || self.pan_mode {
                        shell.capture_event();
                        return;
                    }
                }
                Event::Mouse(mouse::Event::CursorLeft)
                | Event::Window(iced::window::Event::Unfocused) => {
                    state.dragging = false;
                    state.press_origin = None;
                    state.last = None;
                }
                _ => {}
            }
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
        let state = tree.state.downcast_ref::<PanState>();
        if state.dragging {
            return mouse::Interaction::Grabbing;
        }
        if (self.pan_mode || self.command_held) && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Grab;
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

struct Pointing<'a, Message> {
    content: Element<'a, Message>,
}

/// The cursor shown for what `content` asked for.
fn shown(interaction: mouse::Interaction) -> mouse::Interaction {
    match interaction {
        mouse::Interaction::Pointer => mouse::Interaction::Alias,
        other => other,
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Pointing<'a, Message> {
    prev_chrome::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, update, draw, overlay
    );

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        shown(self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        ))
    }
}
