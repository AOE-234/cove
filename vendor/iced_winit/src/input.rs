//! One window's queued widget input. Cove's headless tests replay it.

use crate::core::{Clipboard, Event, Renderer, event, mouse, window};
use crate::runtime::user_interface::{State, UserInterface};

/// The events of one window that its widgets have yet to hear of.
#[derive(Debug, Default)]
pub struct Batch {
    events: Vec<Event>,
    // Iced takes one cursor per update, including for the overlay pass. Only
    // allocate a list of slice ends if a later event would move a button or
    // wheel event to a different point. Motion alone stays a single update.
    ends: Vec<(usize, mouse::Cursor)>,
    anchor: Option<mouse::Cursor>,
}

impl Batch {
    /// Shows the pointer the widgets asked for. Headless replays put
    /// recorders in the place of the window's two setters.
    pub fn dispatch_cursor(
        &self,
        previous: &mut mouse::Interaction,
        interaction: mouse::Interaction,
        set_cursor: impl FnOnce(winit::window::CursorIcon),
        set_visible: impl FnOnce(bool),
    ) {
        if interaction != *previous {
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

    pub(crate) fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Takes the events out. The room they had is used again, but never a
    /// previous window's cursor.
    pub fn drain(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.anchor = None;
        self.ends.clear();
        self.events.drain(..)
    }

    /// Adds an event, with where the pointer was at the time.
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

    /// Tells the widgets of all the events, in as few updates as keep each
    /// press, release and turn of the wheel where it was made.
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
            note_button_events(&self.events);
            return interface.update(&self.events, last, renderer, clipboard, messages);
        }

        let mut statuses = Vec::with_capacity(self.events.len());
        let mut start = 0;
        let mut previous = None;
        for (end, at) in self.ends.iter().copied().chain([(self.events.len(), last)]) {
            let slice = &self.events[start..end];
            note_button_events(slice);
            let (mut state, results) = interface.update(slice, at, renderer, clipboard, messages);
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

/// Records which mouse buttons are down before overlays can capture a
/// release, so that nothing waits on a release it won't see. Cove's headless
/// tests call this too.
pub fn note_button_events(events: &[Event]) {
    use winit::platform::buttons::{forget, set_held};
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
            Event::Mouse(mouse::Event::ButtonPressed(button)) => set_held(index(button), true),
            Event::Mouse(mouse::Event::ButtonReleased(button)) => set_held(index(button), false),
            Event::Window(window::Event::Unfocused | window::Event::Closed) => forget(),
            _ => {}
        }
    }
}
