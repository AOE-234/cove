//! Preserve the Iced state of each document while another tab is displayed.
use std::collections::HashMap;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse, window};

use super::DocId;

pub(super) struct Kept<'a, Message, Theme, Renderer> {
    pub key: DocId,
    pub live: Vec<DocId>,
    pub content: Element<'a, Message, Theme, Renderer>,
}

struct Memory {
    current: DocId,
    /// Window focus state last observed on this window. Starts `true` to match
    /// freshly constructed document widgets (`PageCanvas`, `ReadingScroll`, `text_field`).
    window_focused: bool,
    /// Stashed per-tab widget trees paired with the `window_focused` state each
    /// tree last received before being hidden.
    stash: HashMap<DocId, (Tree, bool)>,
    /// Set when the newly activated tab's last-seen focus disagrees with
    /// `window_focused`; replayed at the start of the next `update`.
    pending_focus_sync: Option<bool>,
}

impl<Message, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer>
    for Kept<'_, Message, Theme, Renderer>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Memory>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Memory {
            current: self.key,
            window_focused: true,
            stash: HashMap::new(),
            pending_focus_sync: None,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let memory = tree.state.downcast_mut::<Memory>();
        if self.key != memory.current {
            let current_tree_focused = memory
                .pending_focus_sync
                .map_or(memory.window_focused, |want| !want);
            let (next, next_focused) = memory
                .stash
                .remove(&self.key)
                .unwrap_or_else(|| (Tree::new(&self.content), true));
            let before = std::mem::replace(&mut tree.children[0], next);
            if self.live.contains(&memory.current) {
                memory
                    .stash
                    .insert(memory.current, (before, current_tree_focused));
            }
            memory.current = self.key;
            memory.pending_focus_sync =
                (next_focused != memory.window_focused).then_some(memory.window_focused);
        }
        memory.stash.retain(|key, _| self.live.contains(key));
        tree.children[0].diff(&self.content);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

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
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let memory = tree.state.downcast_mut::<Memory>();
        match event {
            Event::Window(window::Event::Focused) => {
                memory.window_focused = true;
                memory.pending_focus_sync = None;
            }
            Event::Window(window::Event::Unfocused) => {
                memory.window_focused = false;
                memory.pending_focus_sync = None;
            }
            _ => {
                if let Some(focused) = memory.pending_focus_sync.take() {
                    let sync = Event::Window(if focused {
                        window::Event::Focused
                    } else {
                        window::Event::Unfocused
                    });
                    self.content.as_widget_mut().update(
                        &mut tree.children[0],
                        &sync,
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
