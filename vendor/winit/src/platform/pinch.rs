//! prev: whether a trackpad pinch zooms what is under the pointer.
//!
//! On macOS winit sends a pinch on to the application as a Command-scroll
//! as well, which prev zooms with, since iced drops pinch events. Over a
//! list or a slider that scroll would move it, so the application says
//! when the pointer is over something a pinch zooms, and only then is the
//! scroll sent.

use std::sync::atomic::{AtomicBool, Ordering};

static ZOOMS: AtomicBool = AtomicBool::new(false);
static WHEEL_ZOOM_ALLOWED: AtomicBool = AtomicBool::new(true);

/// Sets whether the pointer is over something a pinch zooms.
pub fn set_zooms(zooms: bool) {
    ZOOMS.store(zooms, Ordering::Relaxed);
}

pub(crate) fn zooms() -> bool {
    ZOOMS.load(Ordering::Relaxed)
}

/// Sets whether the scroll wheel event currently being dispatched may trigger
/// Command-scroll zoom. Defaults to `true` for discrete wheels, pinches, and
/// headless tests; macOS sets it to `false` for momentum coasting and for
/// trackpad scroll gestures that began without Command held.
pub fn set_wheel_zoom_allowed(allowed: bool) {
    WHEEL_ZOOM_ALLOWED.store(allowed, Ordering::Relaxed);
}

/// Whether the current scroll wheel event is allowed to trigger Command-scroll
/// zoom.
pub fn wheel_zoom_allowed() -> bool {
    WHEEL_ZOOM_ALLOWED.load(Ordering::Relaxed)
}

/// Tracks a macOS trackpad scroll gesture so pressing `⌘` mid-scroll or during
/// post-lift momentum deceleration never hijacks scrolling into zoom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollZoomGate {
    started_without_command: bool,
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
        const BEGAN: usize = 1;
        const ENDED: usize = 8;
        const CANCELLED: usize = 16;
        const MAY_BEGIN: usize = 32;

        if momentum_phase != 0 {
            if (momentum_phase & (ENDED | CANCELLED)) != 0 {
                self.started_without_command = false;
            }
            return false;
        }
        if touch_phase == 0 {
            self.started_without_command = false;
            return true;
        }
        if (touch_phase & (MAY_BEGIN | BEGAN)) != 0 {
            self.started_without_command = !command_held;
        }
        let allowed = !self.started_without_command;
        if (touch_phase & (ENDED | CANCELLED)) != 0 {
            self.started_without_command = false;
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::ScrollZoomGate;

    #[test]
    fn momentum_after_scroll_never_zooms_when_command_pressed() {
        let mut gate = ScrollZoomGate::default();
        assert!(!gate.allows_command_zoom(1, 0, false)); // touch Began without Cmd
        assert!(!gate.allows_command_zoom(4, 0, false)); // touch Changed without Cmd
        assert!(!gate.allows_command_zoom(4, 0, true));  // Cmd pressed mid-swipe -> still scroll
        assert!(!gate.allows_command_zoom(8, 0, true));  // touch Ended
        assert!(!gate.allows_command_zoom(0, 1, true));  // momentum Began with Cmd -> no zoom
        assert!(!gate.allows_command_zoom(0, 4, true));  // momentum Changed with Cmd -> no zoom
        assert!(!gate.allows_command_zoom(0, 8, true));  // momentum Ended
        // Fresh gesture starting WITH Cmd held zooms immediately.
        assert!(gate.allows_command_zoom(1, 0, true));
        assert!(gate.allows_command_zoom(4, 0, true));
        assert!(gate.allows_command_zoom(8, 0, true));
        // Discrete mouse wheel (both phases 0) with Cmd zooms immediately.
        assert!(gate.allows_command_zoom(0, 0, true));
    }
}
