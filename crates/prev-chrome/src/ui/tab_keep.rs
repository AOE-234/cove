//! Preserve the Iced state of each document while another is displayed, and
//! get the next one ready out of sight, so that it is all there when it shows.
//!
//! The next one is laid out in the same place but draws nothing. Of the two
//! pages, one takes the keys, the pointer and every operation. The other
//! hears only what keeps it up to date, and only what scrolls can be reached.
use std::collections::HashMap;
use std::hash::Hash;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, renderer};
use iced::{Element, Event, Rectangle, Vector, mouse, window};

/// The longest a page waits out of sight. After that it shows what it has.
pub const LONGEST: std::time::Duration = std::time::Duration::from_millis(700);

/// Shows `content` while `next`, if any, gets ready. `handed_over` says it is
/// `next` that takes the keys and the pointer, as the same page in new hands.
pub struct Kept<'a, Key, Message, Theme, Renderer> {
    pub key: Key,
    pub live: Vec<Key>,
    pub content: Element<'a, Message, Theme, Renderer>,
    pub next: Option<(Key, Element<'a, Message, Theme, Renderer>)>,
    pub handed_over: bool,
}

struct Memory<Key> {
    current: Key,
    /// Window focus state last observed on this window. Starts `true` to match
    /// freshly constructed document widgets (`PageCanvas`, `ReadingScroll`, `text_field`).
    window_focused: bool,
    /// Stashed per-tab widget trees paired with the `window_focused` state each
    /// tree last received before being hidden.
    stash: HashMap<Key, (Tree, bool)>,
    /// Set when the newly activated tab's last-seen focus disagrees with
    /// `window_focused`; replayed at the start of the next `update`.
    pending_focus_sync: Option<bool>,
    next: layout::Node,
}

fn under<'a>(layout: Layout<'_>, next: &'a layout::Node) -> Layout<'a> {
    Layout::with_offset(layout.position() - iced::Point::ORIGIN, next)
}

struct Scrolling<'a>(&'a mut dyn Operation);

impl Operation for Scrolling<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        self.0
            .traverse(&mut |operation| operate(&mut Scrolling(operation)));
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        self.0.scrollable(id, bounds, content, translation, state);
    }
}

impl<Key, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Kept<'_, Key, Message, Theme, Renderer>
where
    Key: Copy + Eq + Hash + 'static,
    Renderer: renderer::Renderer,
{
    crate::delegate_widget!(
        self.content,
        Message, Theme, Renderer => children, size, size_hint, draw, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Memory<Key>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Memory {
            current: self.key,
            window_focused: true,
            stash: HashMap::new(),
            pending_focus_sync: None,
            next: layout::Node::default(),
        })
    }

    fn diff(&self, tree: &mut Tree) {
        let memory = tree.state.downcast_mut::<Memory<Key>>();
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
        if let Some((key, next)) = &self.next
            && let Some((tree, _)) = memory.stash.get_mut(key)
        {
            tree.diff(next);
        }
        tree.children[0].diff(&self.content);
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        if let Some((key, next)) = &mut self.next {
            let memory = tree.state.downcast_mut::<Memory<Key>>();
            let (tree, _) = memory
                .stash
                .entry(*key)
                .or_insert_with(|| (Tree::new(&*next), true));
            memory.next = next.as_widget_mut().layout(tree, renderer, limits);
        }
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let over = self.handed_over && self.next.is_some();
        if let Some((key, next)) = &mut self.next {
            let memory = tree.state.downcast_mut::<Memory<Key>>();
            let tree = &mut memory.stash.get_mut(key).unwrap().0;
            let layout = under(layout, &memory.next);
            let next = next.as_widget_mut();
            if over {
                next.operate(tree, layout, renderer, operation);
            } else {
                next.operate(tree, layout, renderer, &mut Scrolling(operation));
            }
        }
        let (content, tree) = (self.content.as_widget_mut(), &mut tree.children[0]);
        if over {
            content.operate(tree, layout, renderer, &mut Scrolling(operation));
        } else {
            content.operate(tree, layout, renderer, operation);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let memory = tree.state.downcast_ref::<Memory<Key>>();
        let (content, tree, layout) = match &self.next {
            Some((key, next)) if self.handed_over => {
                (next, &memory.stash[key].0, under(layout, &memory.next))
            }
            _ => (&self.content, &tree.children[0], layout),
        };
        content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        let memory = tree.state.downcast_mut::<Memory<Key>>();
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
        let quiet = matches!(
            event,
            Event::Window(
                window::Event::RedrawRequested(_)
                    | window::Event::Rescaled(_)
                    | window::Event::Focused
                    | window::Event::Unfocused
            )
        );
        let over = self.handed_over && self.next.is_some();
        let away = mouse::Cursor::Unavailable;
        if let Some((key, next)) = &mut self.next
            && (quiet || over)
        {
            let (tree, focused) = memory.stash.get_mut(key).unwrap();
            match event {
                Event::Window(window::Event::Focused) => *focused = true,
                Event::Window(window::Event::Unfocused) => *focused = false,
                _ => {}
            }
            next.as_widget_mut().update(
                tree,
                event,
                under(layout, &memory.next),
                if over { cursor } else { away },
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
        if quiet || !over {
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                layout,
                if over { away } else { cursor },
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }
}
