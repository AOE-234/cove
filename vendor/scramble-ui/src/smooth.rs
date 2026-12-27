//! Smooth scrolling for mouse wheels. A wheel notch arrives as a jump of
//! whole lines, which iced's scrollables take in one step; this turns it
//! into a short eased glide of pixel scrolls, as a touchpad sends, so every
//! scrollable under it moves smoothly.

use std::time::Instant;

use iced::advanced::layout::Layout;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::{Element, Event, Point, Rectangle, Theme, Vector, keyboard, window};

use super::motion;

/// Time constant of the glide, in seconds: most of a notch's distance is
/// covered in about three of these.
const TAU: f32 = 0.06;
/// Frames longer than this (a stall) are cut short.
const LONGEST_FRAME: f32 = 0.1;

pub struct Smooth<'a, Message> {
    content: Element<'a, Message>,
    owner: u64,
}

/// `content`, with mouse wheel scrolling inside it made smooth. A glide not
/// finished yet ends when the content changes owners.
pub fn smooth_for<'a, Message: 'a>(
    owner: u64,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Smooth {
        content: content.into(),
        owner,
    })
}

#[derive(Default)]
struct State {
    owner: u64,
    /// Distance still to scroll, in pixels, as a pixel scroll delta.
    remaining: Vector,
    /// Where the wheel was turned; the glide scrolls what is there.
    at: Point,
    last: Option<Instant>,
    modifiers: keyboard::Modifiers,
}

/// Adds `add` to a remaining distance on one axis, starting over when the
/// direction changes.
fn gather(remaining: f32, add: f32) -> f32 {
    if add == 0.0 {
        remaining
    } else if remaining * add < 0.0 {
        add
    } else {
        remaining + add
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Smooth<'a, Message> {
    crate::delegate_widget!(
        self.content,
        Message => children, size, size_hint, layout, operate, draw, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            owner: self.owner,
            ..State::default()
        })
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if state.owner != self.owner {
            state.owner = self.owner;
            state.remaining = Vector::ZERO;
            state.last = None;
        }
        tree.diff_children(std::slice::from_ref(&self.content));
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
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            // A press holds the page, so that it acts on what is drawn under it.
            Event::Mouse(mouse::Event::ButtonPressed(_)) => state.remaining = Vector::ZERO,
            // With Command held the wheel zooms, a step per notch.
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: delta @ ScrollDelta::Lines { .. },
            }) if !state.modifiers.command() && !motion::reduced() => {
                if let Some(position) = cursor.position() {
                    // The same distance as unsmoothed lines. The receiver
                    // applies its own speed and locks to each pixel step.
                    let travel = iced::widget::scrollable::wheel_distance(
                        *delta,
                        state.modifiers.shift(),
                        1.0,
                    );
                    state.remaining = Vector::new(
                        gather(state.remaining.x, -travel.x),
                        gather(state.remaining.y, -travel.y),
                    );
                    state.at = position;
                    shell.request_redraw();
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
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

        let state = tree.state.downcast_mut::<State>();
        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };
        if state.remaining == Vector::ZERO {
            state.last = None;
            return;
        }
        let elapsed = match state.last.replace(*now) {
            Some(last) => now
                .saturating_duration_since(last)
                .as_secs_f32()
                .min(LONGEST_FRAME),
            None => motion::FIRST_FRAME,
        };
        let share = 1.0 - (-elapsed / TAU).exp();
        let mut step = state.remaining * share;
        if (state.remaining - step).x.abs() < 0.5 && (state.remaining - step).y.abs() < 0.5 {
            step = state.remaining;
        }
        state.remaining -= step;
        let at = state.at;
        if state.remaining != Vector::ZERO {
            shell.request_redraw();
        }
        let scroll = Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels {
                x: step.x,
                y: step.y,
            },
        });
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            &scroll,
            layout,
            Cursor::Available(at),
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::widget::scrollable::{self, AbsoluteOffset};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use std::time::Duration;

    const PAGE: Size = Size::new(300.0, 200.0);
    /// Longer than any glide: 60 frames at 120 Hz.
    const SETTLED: u32 = 60;

    /// A long page under [`smooth_for`], fed whole frames of events as the
    /// app feeds them, ending each with a redraw.
    struct Page {
        renderer: iced::Renderer,
        cache: Cache,
        now: Instant,
        /// Where the page is.
        at: f32,
    }

    impl Page {
        fn new() -> Self {
            motion::set_reduced(false);
            let renderer = iced::futures::executor::block_on(iced::Renderer::new(
                iced::Font::DEFAULT,
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
            let mut page = Self {
                renderer,
                cache: Cache::default(),
                now: Instant::now(),
                at: 0.0,
            };
            page.frame(&[]);
            page
        }

        fn frame(&mut self, events: &[mouse::Event]) -> f32 {
            self.now += Duration::from_secs_f32(1.0 / 120.0);
            let events: Vec<Event> = events
                .iter()
                .map(|event| Event::Mouse(*event))
                .chain([Event::Window(window::Event::RedrawRequested(self.now))])
                .collect();
            let content = iced::widget::scrollable(iced::widget::space().width(280).height(9000))
                .height(200)
                .on_scroll(|view: scrollable::Viewport| view.absolute_offset());
            let mut ui = UserInterface::build(
                smooth_for(1, content),
                PAGE,
                std::mem::take(&mut self.cache),
                &mut self.renderer,
            );
            let mut heard: Vec<AbsoluteOffset> = Vec::new();
            let _ = ui.update(
                &events,
                Cursor::Available(Point::new(140.0, 100.0)),
                &mut self.renderer,
                &mut clipboard::Null,
                &mut heard,
            );
            self.cache = ui.into_cache();
            if let Some(last) = heard.last() {
                self.at = last.y;
            }
            self.at
        }

        /// Where the page is once `count` more frames have gone by.
        fn after(&mut self, count: u32) -> f32 {
            for _ in 0..count {
                self.frame(&[]);
            }
            self.at
        }
    }

    const NOTCH: mouse::Event = mouse::Event::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -3.0 },
    };

    #[test]
    fn a_notch_glides_all_the_way_without_a_press() {
        let mut page = Page::new();
        let first = page.frame(&[NOTCH]);
        let last = page.after(SETTLED);
        // One frame at 120 Hz, as every later step is.
        let share = 1.0 - (-1.0 / 120.0 / TAU).exp();
        assert!((first - 45.0 * share).abs() < 0.01, "{first} of {last}");
        assert!((last - 45.0).abs() < 0.01, "three lines of 15: {last}");
    }

    /// A press marks the page where it is drawn: none of a turn of the
    /// wheel still to come may move the page under the pressed button.
    #[test]
    fn a_press_stops_the_glide_where_it_is() {
        for button in [
            mouse::Button::Left,
            mouse::Button::Right,
            mouse::Button::Middle,
        ] {
            for frames in [0, 1, 4, 12] {
                let mut page = Page::new();
                page.frame(&[NOTCH]);
                let pressed_at = page.after(frames);
                assert!(pressed_at < 45.0, "still gliding after {frames} frames");
                let held = page.frame(&[mouse::Event::ButtonPressed(button)]);
                assert_eq!(held, pressed_at, "{button:?} after {frames} frames");
                assert_eq!(page.after(SETTLED), pressed_at, "drift while held");
                page.frame(&[mouse::Event::ButtonReleased(button)]);
                assert_eq!(page.after(SETTLED), pressed_at, "drift after the release");
            }
        }
    }

    #[test]
    fn a_press_right_after_the_notch_moves_nothing() {
        let mut page = Page::new();
        // Both arrive before the next frame is drawn.
        let at = page.frame(&[NOTCH, mouse::Event::ButtonPressed(mouse::Button::Left)]);
        assert_eq!((at, page.after(SETTLED)), (0.0, 0.0));
        page.frame(&[mouse::Event::ButtonReleased(mouse::Button::Left)]);
        page.frame(&[NOTCH]);
        let last = page.after(SETTLED);
        assert!((last - 45.0).abs() < 0.01, "the wheel works again: {last}");
    }

    #[test]
    fn fingers_scroll_at_once_before_and_after_a_press() {
        let fingers = mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y: -12.5 },
        };
        let mut page = Page::new();
        assert_eq!(page.frame(&[fingers]), 12.5);
        assert_eq!(page.after(SETTLED), 12.5, "nothing left to glide");
        page.frame(&[mouse::Event::ButtonPressed(mouse::Button::Left)]);
        page.frame(&[mouse::Event::ButtonReleased(mouse::Button::Left)]);
        assert_eq!(page.frame(&[fingers]), 25.0);
        assert_eq!(page.after(SETTLED), 25.0);
    }

    #[test]
    fn switching_owners_stops_only_the_wheel_glide() {
        let content = |owner| smooth_for::<()>(owner, iced::widget::Space::new());
        let mut tree = Tree::new(content(1));
        let state = tree.state.downcast_mut::<State>();
        state.remaining = Vector::new(12., -136.);
        state.last = Some(Instant::now());
        state.modifiers = keyboard::Modifiers::SHIFT;
        tree.diff(content(1));
        assert_eq!(tree.state.downcast_ref::<State>().remaining.y, -136.);
        tree.diff(content(2));
        let state = tree.state.downcast_ref::<State>();
        assert_eq!(state.remaining, Vector::ZERO);
        assert!(state.last.is_none());
        assert!(state.modifiers.shift());
    }

    #[test]
    fn notches_add_up_and_a_turn_back_starts_over() {
        assert_eq!(gather(60.0, 60.0), 120.0);
        assert_eq!(gather(90.0, -60.0), -60.0);
        assert_eq!(gather(-30.0, 0.0), -30.0);
    }
}
