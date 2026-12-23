//! Shared geometry and input for document scrollables. The scrollable moves
//! the page on a Grab. The reader handles its own zoom and selection.
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, Cursor, Interaction, ScrollDelta};
use iced::{Event, Rectangle, window};

pub const ZOOM_STEP: f32 = 1.25;
const LINE_SCROLL_ZOOM: f32 = 1.1;

pub mod pdf {
    pub const MARGIN: f32 = 16.;
    pub const MIN_ZOOM: f32 = 0.02;
    pub const MAX_ZOOM: f32 = 16.;
}

pub mod photo {
    pub const FIT_INSET: f32 = 24.;
    pub const MIN_ZOOM: f32 = 0.01;
    pub const MAX_ZOOM: f32 = 64.;
}

pub mod markdown {
    pub const SIZES: &[u8] = &[10, 12, 13, 14, 15, 16, 18, 20, 24, 28, 32, 40];
    pub const NORMAL_SIZE: u8 = 16;
    pub const TOP: f32 = 28.;
    pub const BOTTOM: f32 = 32.;
    pub fn side(width: f32, split: bool) -> f32 {
        match split {
            true if width < 520. => 20.,
            true => 32.,
            false if width < 600. => 24.,
            false => 40.,
        }
    }
}

pub fn margin_scale(relative_to_fit: f32) -> f32 {
    relative_to_fit.max(1.)
}

pub fn center(space: f32, content: f32) -> f32 {
    (space - content).max(0.) / 2.
}

pub fn pan_command(keys: Modifiers) -> bool {
    keys.command() && !keys.alt()
}

#[derive(Default)]
pub struct Input {
    pub modifiers: Modifiers,
    pub panning: bool,
    dragged: bool,
    pixels: f32,
}

pub enum Gesture {
    Pan(bool),
    Zoom { factor: f32, anchor: (f32, f32) },
    Capture,
    Pass,
}

#[derive(PartialEq)]
pub enum Mode {
    Scale { locked: bool },
    Text,
}

impl Input {
    pub fn new(command: bool, shift: bool, panning: bool) -> Self {
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::COMMAND, command);
        modifiers.set(Modifiers::SHIFT, shift);
        Self {
            modifiers,
            panning,
            ..Self::default()
        }
    }

    pub fn command(&self) -> bool {
        pan_command(self.modifiers)
    }

    pub fn cursor(&self, hand: bool, over: bool) -> Option<Interaction> {
        if self.panning {
            Some(Interaction::Grabbing)
        } else {
            (over && (hand || self.command())).then_some(Interaction::Grab)
        }
    }

    pub fn handle(
        &mut self,
        event: &Event,
        cursor: Cursor,
        viewport: Rectangle,
        hand: bool,
        mode: Mode,
    ) -> Gesture {
        use Gesture::*;
        use mouse::Event::*;
        match event {
            Event::Window(window::Event::Unfocused) | Event::Mouse(CursorLeft) => {
                if matches!(event, Event::Window(_)) {
                    self.modifiers = Modifiers::empty();
                }
                self.panning = false;
                self.pixels = 0.;
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => {
                self.modifiers = *keys;
                if !self.command() && self.panning && !hand {
                    self.panning = false;
                    if mode != Mode::Text {
                        return Pan(false);
                    }
                }
            }
            Event::Mouse(ButtonPressed(mouse::Button::Left))
                if (hand || self.command()) && cursor.is_over(viewport) =>
            {
                self.panning = true;
                self.dragged = false;
                // A Ctrl+click without motion can still open a Markdown link.
                if mode != Mode::Text || hand {
                    return Pan(true);
                }
            }
            Event::Mouse(CursorMoved { .. }) if self.panning => {
                self.dragged = true;
                return Capture;
            }
            Event::Mouse(ButtonReleased(mouse::Button::Left)) if self.panning => {
                self.panning = false;
                if mode != Mode::Text || hand || self.dragged {
                    return Pan(false);
                }
            }
            Event::Mouse(WheelScrolled { delta }) if cursor.is_over(viewport) => {
                if !self.modifiers.command() || (mode == Mode::Text && !self.command()) {
                    if self.panning {
                        return Capture;
                    }
                } else {
                    let steps = match (mode, *delta) {
                        (Mode::Text, ScrollDelta::Pixels { y, .. }) => {
                            self.pixels += y;
                            (self.pixels / 24.).trunc()
                        }
                        _ => wheel_steps(delta),
                    };
                    if steps == 0. {
                        return Capture;
                    }
                    self.pixels = 0.;
                    let factor = LINE_SCROLL_ZOOM.powf(steps);
                    if !factor.is_finite() || factor <= 0. {
                        return Capture;
                    }
                    let point = cursor.position_in(viewport).unwrap();
                    return Zoom {
                        factor,
                        anchor: (point.x, point.y),
                    };
                }
            }
            _ => {}
        }
        Pass
    }
}

/// The points winit sends for a pinch that makes the page
/// [`LINE_SCROLL_ZOOM`] times larger.
const PINCH_POINTS: f32 = 3.0;

/// How many zoom steps a turn with Ctrl held makes. A wheel turns by whole
/// notches. Only a pinch on a touchpad comes in points with Ctrl held, and
/// is followed as finely as it moves.
fn wheel_steps(delta: &ScrollDelta) -> f32 {
    match *delta {
        ScrollDelta::Lines { y, .. } if y != 0.0 => y.signum() * y.abs().max(1.0),
        ScrollDelta::Lines { .. } => 0.0,
        ScrollDelta::Pixels { y, .. } => y / PINCH_POINTS,
    }
}

/// A pinch straight after a scroll once waited out the end of that scroll.
#[test]
fn a_pinch_zooms_at_once_after_a_scroll() {
    let mut input = Input::default();
    let mut send = |event| {
        input.handle(
            &event,
            Cursor::Available(iced::Point::new(10., 10.)),
            Rectangle::with_size(iced::Size::new(20., 20.)),
            false,
            Mode::Scale { locked: false },
        )
    };
    let wheel = |delta| Event::Mouse(mouse::Event::WheelScrolled { delta });
    let points = |y| wheel(ScrollDelta::Pixels { x: 0., y });
    let hold = |keys| Event::Keyboard(keyboard::Event::ModifiersChanged(keys));
    assert!(matches!(send(points(-40.)), Gesture::Pass));
    send(hold(Modifiers::CTRL));
    assert!(
        matches!(send(points(3.)), Gesture::Zoom { factor, .. } if (factor - 1.1).abs() < 1e-4)
    );
    let notch = wheel(ScrollDelta::Lines { x: 0., y: -1. });
    assert!(matches!(send(notch.clone()), Gesture::Zoom { factor, .. } if factor < 1.));
    send(hold(Modifiers::empty()));
    assert!(matches!(send(notch), Gesture::Pass));
}

/// Every step of a pinch holds Ctrl for itself alone.
#[test]
fn the_small_steps_of_a_pinch_add_up_to_a_larger_letter() {
    let mut input = Input::default();
    let mut send = |event| {
        input.handle(
            &event,
            Cursor::Available(iced::Point::new(10., 10.)),
            Rectangle::with_size(iced::Size::new(20., 20.)),
            false,
            Mode::Text,
        )
    };
    let mut step = || {
        let hold = |keys| Event::Keyboard(keyboard::Event::ModifiersChanged(keys));
        let delta = ScrollDelta::Pixels { x: 0., y: 5. };
        send(hold(Modifiers::CTRL));
        let gesture = send(Event::Mouse(mouse::Event::WheelScrolled { delta }));
        send(hold(Modifiers::empty()));
        gesture
    };
    for _ in 0..4 {
        assert!(matches!(step(), Gesture::Capture));
    }
    assert!(matches!(step(), Gesture::Zoom { factor, .. } if factor > 1.));
}

#[test]
fn invalid_wheels_cannot_break_the_next_zoom() {
    for text in [false, true] {
        let mut input = Input::new(true, false, false);
        let mut scroll = |delta| {
            input.handle(
                &Event::Mouse(mouse::Event::WheelScrolled { delta }),
                Cursor::Available(iced::Point::new(10., 10.)),
                Rectangle::with_size(iced::Size::new(20., 20.)),
                false,
                if text {
                    Mode::Text
                } else {
                    Mode::Scale { locked: false }
                },
            )
        };
        for y in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN,
        ] {
            for delta in [
                ScrollDelta::Lines { x: 0., y },
                ScrollDelta::Pixels { x: 0., y },
            ] {
                assert!(matches!(scroll(delta), Gesture::Capture));
            }
        }
        assert!(
            matches!(scroll(ScrollDelta::Pixels { x: 0., y: 24. }), Gesture::Zoom { factor, .. } if factor > 1. && factor.is_finite())
        );
    }
}
