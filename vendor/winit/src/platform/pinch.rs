//! prev: whether a trackpad pinch zooms what is under the pointer.
//!
//! On macOS winit sends a pinch on to the application as a Command-scroll
//! as well, which prev zooms with, since iced drops pinch events. Over a
//! list or a slider that scroll would move it, so the application says
//! when the pointer is over something a pinch zooms, and only then is the
//! scroll sent.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

static ZOOMS: AtomicBool = AtomicBool::new(false);
/// The pointer position `ZOOMS` was last said of, as the bits of its x and y.
static ZOOMS_AT: AtomicU64 = AtomicU64::new(0);
static WHEEL_ZOOM_ALLOWED: AtomicBool = AtomicBool::new(true);
static PINCH_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Cool-down after any plain (non-Command) scroll event during which a
/// continuing stream of scroll events (trackpad inertia or smooth-scroll mouse
/// coasting with `NSEventPhase::None`) will not hijack into Command-scroll zoom.
const PLAIN_SCROLL_COOLDOWN: Duration = Duration::from_millis(380);

/// Says whether the pointer, moved to `at` in its window, is over something a
/// pinch zooms. Two pages side by side each hear the same move: the one the
/// pointer is not over cannot take back what the other just said of it.
pub fn set_zooms_at([x, y]: [f32; 2], zooms: bool) {
    let at = u64::from(x.to_bits()) << 32 | u64::from(y.to_bits());
    let moved = ZOOMS_AT.swap(at, Ordering::Relaxed) != at;
    if zooms || moved {
        ZOOMS.store(zooms, Ordering::Relaxed);
    }
}

/// The pointer left the window, or its last position no longer counts.
pub fn clear_zooms() {
    ZOOMS.store(false, Ordering::Relaxed);
}

pub fn zooms() -> bool {
    ZOOMS.load(Ordering::Relaxed)
}

/// Sets whether the scroll wheel event currently being dispatched may trigger
/// Command-scroll zoom. Defaults to `true` for discrete wheels, pinches, and
/// headless tests; macOS sets it to `false` for momentum coasting and for
/// scroll gestures that began without Command held.
pub fn set_wheel_zoom_allowed(allowed: bool) {
    WHEEL_ZOOM_ALLOWED.store(allowed, Ordering::Relaxed);
}

/// Whether the current scroll wheel event is allowed to trigger Command-scroll
/// zoom.
pub fn wheel_zoom_allowed() -> bool {
    WHEEL_ZOOM_ALLOWED.load(Ordering::Relaxed)
}

/// Marks whether a native macOS trackpad pinch gesture is currently being
/// dispatched as a synthetic Command-scroll (which must always be allowed to
/// zoom even right after scrolling).
pub fn set_pinch_active(active: bool) {
    PINCH_ACTIVE.store(active, Ordering::Relaxed);
}

pub fn pinch_active() -> bool {
    PINCH_ACTIVE.load(Ordering::Relaxed)
}

/// Tracks a macOS trackpad or smooth-scroll mouse stream so pressing `⌘`
/// mid-scroll or during post-lift momentum deceleration never hijacks scrolling
/// into zoom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollZoomGate {
    command_stroke: bool,
    plain_stream_active: bool,
    last_plain_event: Option<Instant>,
}

impl ScrollZoomGate {
    /// Evaluates whether a scroll wheel event with AppKit `NSEventPhase` masks
    /// `touch_phase` and `momentum_phase` may trigger Command-scroll zoom.
    ///
    /// `NSEventPhase` bit values: `None = 0`, `Began = 1`, `Stationary = 2`,
    /// `Changed = 4`, `Ended = 8`, `Cancelled = 16`, `MayBegin = 32`.
    pub fn allows_command_zoom(
        &mut self,
        touch_phase: usize,
        momentum_phase: usize,
        command_held: bool,
    ) -> bool {
        self.allows_command_zoom_at(touch_phase, momentum_phase, command_held, Instant::now())
    }

    pub fn allows_command_zoom_at(
        &mut self,
        touch_phase: usize,
        momentum_phase: usize,
        command_held: bool,
        now: Instant,
    ) -> bool {
        const BEGAN: usize = 1;
        const ENDED: usize = 8;
        const CANCELLED: usize = 16;

        // Trackpad momentum deceleration must NEVER zoom. Keep extending the
        // cooldown timestamp so late-arriving coast ticks also stay blocked.
        if momentum_phase != 0 {
            self.last_plain_event = Some(now);
            self.plain_stream_active = true;
            self.command_stroke = false;
            return false;
        }

        // Phase-less scroll events (discrete mouse wheels, smooth-scroll mice,
        // or synthetic inertia from tools like Mac Mouse Fix / Logi Options+).
        if touch_phase == 0 {
            self.command_stroke = false;
            if !command_held {
                self.plain_stream_active = true;
                self.last_plain_event = Some(now);
                return false;
            }
            if self.plain_stream_active
                && self
                    .last_plain_event
                    .is_some_and(|t| now.saturating_duration_since(t) < PLAIN_SCROLL_COOLDOWN)
            {
                // Still coasting from a plain scroll. A wheel turned with
                // Command held never extends the wait, or it would not end.
                return false;
            }
            self.plain_stream_active = false;
            return true;
        }

        // Active trackpad touch gesture.
        if (touch_phase & BEGAN) != 0 {
            self.command_stroke = command_held;
            if command_held {
                // Deliberate new two-finger gesture begun WITH Command held.
                self.plain_stream_active = false;
            }
        }
        if !command_held {
            self.command_stroke = false;
            self.plain_stream_active = true;
            self.last_plain_event = Some(now);
        } else if !self.command_stroke {
            self.last_plain_event = Some(now);
        }
        let allowed = self.command_stroke;
        if (touch_phase & (ENDED | CANCELLED)) != 0 {
            self.command_stroke = false;
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::{PLAIN_SCROLL_COOLDOWN, ScrollZoomGate};
    use std::time::{Duration, Instant};

    #[test]
    fn a_steadily_turned_wheel_zooms_soon_after_a_scroll() {
        let mut gate = ScrollZoomGate::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert!(!gate.allows_command_zoom_at(0, 0, false, at(0)));
        let zooms: Vec<bool> = (1..=10)
            .map(|turn| gate.allows_command_zoom_at(0, 0, true, at(turn * 100)))
            .collect();
        assert_eq!(zooms[..3], [false; 3]);
        assert_eq!(zooms[3..], [true; 7]);
    }

    #[test]
    fn momentum_after_scroll_never_zooms_when_command_pressed() {
        let mut gate = ScrollZoomGate::default();
        let t0 = Instant::now();
        assert!(!gate.allows_command_zoom_at(1, 0, false, t0)); // touch Began without Cmd
        assert!(!gate.allows_command_zoom_at(4, 0, false, t0 + Duration::from_millis(16)));
        assert!(!gate.allows_command_zoom_at(4, 0, true, t0 + Duration::from_millis(32))); // Cmd mid-swipe
        assert!(!gate.allows_command_zoom_at(8, 0, true, t0 + Duration::from_millis(48))); // touch Ended
        assert!(!gate.allows_command_zoom_at(0, 1, true, t0 + Duration::from_millis(64))); // momentum Began
        assert!(!gate.allows_command_zoom_at(0, 4, true, t0 + Duration::from_millis(80))); // momentum Changed
        assert!(!gate.allows_command_zoom_at(0, 8, true, t0 + Duration::from_millis(96))); // momentum Ended
        // Phase-less tail tick immediately after momentum still does not zoom.
        assert!(!gate.allows_command_zoom_at(0, 0, true, t0 + Duration::from_millis(150)));
        // Fresh trackpad gesture starting WITH Cmd held zooms immediately.
        assert!(gate.allows_command_zoom_at(1, 0, true, t0 + Duration::from_millis(200)));
        assert!(gate.allows_command_zoom_at(4, 0, true, t0 + Duration::from_millis(216)));
        assert!(gate.allows_command_zoom_at(8, 0, true, t0 + Duration::from_millis(232)));
        // Smooth-scrolling mouse coasting (phase 0) when Cmd pressed rapidly never zooms.
        let t1 = t0 + Duration::from_secs(2);
        assert!(!gate.allows_command_zoom_at(0, 0, false, t1));
        assert!(!gate.allows_command_zoom_at(0, 0, true, t1 + Duration::from_millis(100)));
        assert!(!gate.allows_command_zoom_at(0, 0, true, t1 + Duration::from_millis(250)));
        // After cooldown elapses, deliberate Cmd + discrete wheel zooms cleanly.
        assert!(gate.allows_command_zoom_at(
            0,
            0,
            true,
            t1 + Duration::from_millis(250) + PLAIN_SCROLL_COOLDOWN + Duration::from_millis(20)
        ));
    }
}
