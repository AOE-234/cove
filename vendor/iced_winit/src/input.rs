//! One window's queued widget input. Exposed for headless replay in Cove.

use crate::core::{Clipboard, Event, Renderer, event, mouse};
use crate::runtime::user_interface::{State, UserInterface};

#[derive(Default)]
pub struct Batch {
    events: Vec<Event>,
    // Iced takes one cursor per update, including for the overlay pass. Only
    // allocate a list of slice ends if a later event would move a button or
    // wheel event to a different point. Motion alone stays a single update.
    ends: Vec<(usize, mouse::Cursor)>,
    anchor: Option<mouse::Cursor>,
}

impl Batch {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            events: Vec::with_capacity(capacity),
            ..Self::default()
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    // Reuse storage across updates, never a previous window's cursor.
    pub fn drain(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.anchor = None;
        self.ends.clear();
        self.events.drain(..)
    }

    #[inline]
    pub fn push(&mut self, event: Event, cursor: mouse::Cursor) {
        if let Some(anchor) = self.anchor
            && cursor != anchor
        {
            self.ends.push((self.events.len(), anchor));
            self.anchor = None;
        }
        if matches!(
            event,
            Event::Mouse(
                mouse::Event::ButtonPressed(_)
                    | mouse::Event::ButtonReleased(_)
                    | mouse::Event::WheelScrolled { .. }
            )
        ) {
            self.anchor = Some(cursor);
        }
        self.events.push(event);
    }

    pub fn update<Message, Theme, R: Renderer>(
        &self,
        interface: &mut UserInterface<'_, Message, Theme, R>,
        cursor: mouse::Cursor,
        renderer: &mut R,
        clipboard: &mut dyn Clipboard,
        messages: &mut Vec<Message>,
    ) -> (State, Vec<event::Status>) {
        let last = self.anchor.unwrap_or(cursor);
        if self.ends.is_empty() {
            return interface.update(&self.events, last, renderer, clipboard, messages);
        }

        let mut statuses = Vec::with_capacity(self.events.len());
        let mut start = 0;
        let mut previous = None;
        for (end, at) in self.ends.iter().copied().chain([(self.events.len(), last)]) {
            let (mut state, results) =
                interface.update(&self.events[start..end], at, renderer, clipboard, messages);
            statuses.extend(results);
            start = end;

            // Keep the last pointer icon, but do not lose an earlier request
            // to repaint, relayout, enable text input or rebuild the tree.
            match (previous, &mut state) {
                (Some(State::Outdated), _) => state = State::Outdated,
                (
                    Some(State::Updated {
                        redraw_request: earlier,
                        has_layout_changed: changed,
                        input_method: mut first,
                        ..
                    }),
                    State::Updated {
                        redraw_request,
                        has_layout_changed,
                        input_method,
                        ..
                    },
                ) => {
                    *redraw_request = earlier.min(*redraw_request);
                    *has_layout_changed |= changed;
                    first.merge(input_method);
                    *input_method = first;
                }
                _ => {}
            }
            previous = Some(state);
        }
        (
            previous.expect("the final slice is always present"),
            statuses,
        )
    }
}
