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
    /// Dispatch the widget result to the window. Headless replays substitute
    /// recorders for winit's two setters.
    pub fn dispatch_cursor(
        &self,
        previous: &mut mouse::Interaction,
        interaction: mouse::Interaction,
        set_cursor: impl FnOnce(winit::window::CursorIcon),
        set_visible: impl FnOnce(bool),
    ) {
        // AppKit can replace the hand between input events. A cached
        // widget interaction alone cannot tell us what is on screen.
        let refresh_hand = !self.is_empty()
            && matches!(interaction, mouse::Interaction::Grab | mouse::Interaction::Grabbing);
        if interaction != *previous || refresh_hand {
            if let Some(icon) = crate::conversion::mouse_interaction(interaction) {
                set_cursor(icon);

                if *previous == mouse::Interaction::Hidden {
                    set_visible(true);
                }
            } else {
                set_visible(false);
            }

            *previous = interaction;
        }
    }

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
        // macOS sends a move with every release. Deliver what came first while
        // the button still counts as down.
        if matches!(event, Event::Mouse(mouse::Event::ButtonReleased(_)))
            && self.ends.last().map_or(0, |end| end.0) < self.events.len()
        {
            self.ends.push((self.events.len(), cursor));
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
        let mut statuses = Vec::new();
        let mut previous = None;
        for (end, at) in self.ends.iter().copied().chain([(self.events.len(), last)]) {
            note_button_events(&self.events[statuses.len()..end]);
            loop {
                let (mut state, results) = interface.update(
                    &self.events[statuses.len()..end],
                    at,
                    renderer,
                    clipboard,
                    messages,
                );
                let heard = !results.is_empty();
                if statuses.is_empty() {
                    statuses = results;
                } else {
                    statuses.extend(results);
                }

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
                // A menu that closes itself ends the update early. What came
                // after goes to the page beneath in an update of its own.
                if statuses.len() >= end {
                    break;
                }
                if !heard {
                    statuses.resize(end, event::Status::Ignored);
                    break;
                }
            }
        }
        (
            previous.expect("the final slice is always present"),
            statuses,
        )
    }
}

/// Records which mouse buttons are down before overlays can capture a
/// release, so a stretched scroller never waits on a release it won't see.
/// Cove's headless test harness calls this too.
pub fn note_button_events(events: &[Event]) {
    note_buttons(events, || {
        winit::platform::scroll_touch::sync_buttons_from_os();
        winit::platform::scroll_touch::button_down()
    });
}

fn note_buttons(events: &[Event], still_down: impl Fn() -> bool) {
    use winit::platform::scroll_touch::{clear_buttons, set_button};
    let index = |button: &mouse::Button| match button {
        mouse::Button::Left => 0,
        mouse::Button::Right => 1,
        mouse::Button::Middle => 2,
        mouse::Button::Back => 3,
        mouse::Button::Forward => 4,
        mouse::Button::Other(n) => 5 + (*n).min(26) as u8,
    };
    for event in events {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => set_button(index(button), true),
            Event::Mouse(mouse::Event::ButtonReleased(button)) => set_button(index(button), false),
            Event::Window(crate::core::window::Event::Unfocused) if !still_down() => clear_buttons(),
            Event::Window(crate::core::window::Event::Closed) => clear_buttons(),
            _ => {}
        }
    }
}

#[test]
fn losing_focus_in_another_window_preserves_a_held_drag() {
    use crate::core::window::Event::{Closed, Unfocused};
    use winit::platform::scroll_touch::button_down;
    let press = || {
        let event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        note_buttons(&[event], || true);
    };
    press();
    note_buttons(&[Event::Window(Unfocused)], || true);
    assert!(button_down());
    note_buttons(&[Event::Window(Unfocused)], || false);
    assert!(!button_down());
    press();
    note_buttons(&[Event::Window(Closed)], || true);
    assert!(!button_down());
}
