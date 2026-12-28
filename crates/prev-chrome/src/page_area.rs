//! Shared geometry and input for document scrollables. The scrollable moves
//! the page on a Grab. The reader handles its own zoom and selection.
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, Cursor, Interaction, ScrollDelta};
use iced::{Event, Rectangle, window};
use winit::platform::scroll_touch::button_down;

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
    keys.command() && !keys.control() && !keys.alt()
}

// How many pages were built so far. A new one may start with keys that are
// up by then, so `tab_keep` tells it what the window last said.
thread_local!(pub static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

struct Built;

impl Default for Built {
    fn default() -> Self {
        BUILT.set(BUILT.get() + 1);
        Self
    }
}

#[derive(Default)]
pub struct Input {
    _built: Built,
    pub modifiers: Modifiers,
    pub panning: bool,
    dragged: bool,
    pixels: f32,
    last_plain_wheel: Option<std::time::Instant>,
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
            // A held page goes on past the window's edge: its pointer and its
            // release still come here.
            Event::Mouse(CursorLeft) if self.panning && button_down() => {}
            Event::Window(window::Event::Unfocused) | Event::Mouse(CursorLeft) => {
                if matches!(event, Event::Window(_)) {
                    self.modifiers = Modifiers::empty();
                }
                self.panning = false;
                self.pixels = 0.;
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(keys)) => {
                self.modifiers = *keys;
                if !self.command() {
                    self.pixels = 0.;
                    if self.panning && !hand {
                        self.panning = false;
                        if mode != Mode::Text {
                            return Pan(false);
                        }
                    }
                }
            }
            Event::Mouse(ButtonPressed(mouse::Button::Left))
                if (hand || self.command()) && cursor.is_over(viewport) =>
            {
                self.panning = true;
                self.dragged = false;
                // A Command-click without motion can still open a Markdown link.
                if mode != Mode::Text || hand {
                    return Pan(true);
                }
            }
            Event::Mouse(CursorMoved { .. }) if self.panning && !button_down() => {
                // The release was lost outside the window.
                self.panning = false;
                return Pan(false);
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
                    self.last_plain_wheel = Some(std::time::Instant::now());
                } else if matches!(mode, Mode::Scale { locked: true })
                    || wheel_zoom_ready(&mut self.last_plain_wheel, delta)
                {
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

/// Logical points per notch for pixel-based mice and trackpads.
const PIXELS_PER_ZOOM_STEP: f32 = 3.0;

/// How many zoom steps a wheel event makes. A mouse wheel moves by whole
/// lines, and a slow notch reported as a fraction of one still counts for
/// a step; trackpads and most mice on a Mac move by pixels.
pub fn wheel_steps(delta: &ScrollDelta) -> f32 {
    match *delta {
        ScrollDelta::Lines { y, .. } if y != 0.0 => y.signum() * y.abs().max(1.0),
        ScrollDelta::Lines { .. } => 0.0,
        ScrollDelta::Pixels { y, .. } => y / PIXELS_PER_ZOOM_STEP,
    }
}

const PLAIN_WHEEL_COOLDOWN: std::time::Duration = std::time::Duration::from_millis(380);

/// Guard against momentum after a plain scroll. Discrete clicks and pinches bypass the delay.
pub fn wheel_zoom_ready(
    last_plain_wheel: &mut Option<std::time::Instant>,
    delta: &mouse::ScrollDelta,
) -> bool {
    if winit::platform::pinch::pinch_active() {
        *last_plain_wheel = None;
        return true;
    }
    if !winit::platform::pinch::wheel_zoom_allowed() {
        return false;
    }
    // AppKit identified a stroke begun with Command. Keep the fallback
    // delay only for pixels without a gesture phase.
    use winit::platform::scroll_touch::{Touch, touch};
    if touch() == Touch::Fingers || matches!(delta, mouse::ScrollDelta::Lines { .. }) {
        *last_plain_wheel = None;
        return true;
    }
    let now = std::time::Instant::now();
    // The wait runs from the last plain scroll. A Command-wheel turn never
    // extends it, or a steadily turned wheel would not zoom at all.
    !last_plain_wheel.is_some_and(|t| now.saturating_duration_since(t) < PLAIN_WHEEL_COOLDOWN)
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
