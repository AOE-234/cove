//! prev: where the scroll being handled comes from, so a document can
//! stretch at its ends under the fingers but not under a mouse wheel.
//!
//! macOS sets this before it queues each scroll, on the thread the
//! interface runs on; iced's scroll event has no room for it.

use std::cell::Cell;

/// The source of a scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Touch {
    /// A mouse wheel, or anything else without a gesture phase.
    #[default]
    Wheel,
    /// Fingers on a trackpad or Magic Mouse.
    Fingers,
    /// The glide macOS sends after the fingers lift.
    Coasting,
    /// The last event of a gesture or of its glide.
    Lifted,
}

thread_local! {
    static TOUCH: Cell<Touch> = const { Cell::new(Touch::Wheel) };
    static BUTTONS: Cell<u32> = const { Cell::new(0) };
    static RAISED: Cell<bool> = const { Cell::new(false) };
    static CAME_FORWARD: Cell<Option<f64>> = const { Cell::new(None) };
}

/// The source of the scroll last queued.
pub fn touch() -> Touch {
    TOUCH.get()
}

/// Sets the source of the scroll being queued; tests use it as macOS does.
pub fn set_touch(touch: Touch) {
    TOUCH.set(touch);
}

/// Whether any mouse button is currently held down.
pub fn button_down() -> bool {
    BUTTONS.get() != 0
}

/// Whether the left press last queued was also the click that brought its
/// window forward.
pub fn press_raised_window() -> bool {
    RAISED.get()
}

/// Records when a window became the active one, in seconds since the Mac
/// started, the clock of the presses. Tests use it and [`left_press`] as
/// macOS does.
pub fn window_came_forward(at: f64) {
    CAME_FORWARD.set(Some(at));
}

/// Records a left press made at `at`. macOS makes the window clicked the
/// active one first and only then hands over the click, so by now it looks
/// active; but it became that after the press was made.
pub fn left_press(at: f64, active: bool) {
    let since = CAME_FORWARD.take();
    RAISED.set(!active || since.is_some_and(|since| at > 0. && at <= since));
}

/// Records a mouse button press or release (0..32).
pub fn set_button(button: u8, down: bool) {
    let bit = 1u32 << (button & 31);
    let mask = BUTTONS.get();
    BUTTONS.set(if down { mask | bit } else { mask & !bit });
}

/// Clears all tracked mouse buttons (on focus loss, window close, or OS sync).
pub fn clear_buttons() {
    BUTTONS.set(0);
}

/// Clears tracked mouse buttons when macOS reports none are physically down.
/// Called only by the live macOS event loop when no input events are queued.
#[cfg(target_os = "macos")]
pub fn sync_buttons_from_os() {
    if BUTTONS.get() != 0 && unsafe { objc2_app_kit::NSEvent::pressedMouseButtons() } == 0 {
        BUTTONS.set(0);
    }
}

/// The source an `NSEvent`'s phase and momentum phase bits describe.
pub fn from_phases(phase: usize, momentum: usize) -> Touch {
    const ENDED: usize = 1 << 3;
    const CANCELLED: usize = 1 << 4;
    match (phase, momentum) {
        (0, 0) => Touch::Wheel,
        (_, m) if m & (ENDED | CANCELLED) != 0 => Touch::Lifted,
        (_, m) if m != 0 => Touch::Coasting,
        (p, _) if p & (ENDED | CANCELLED) != 0 => Touch::Lifted,
        _ => Touch::Fingers,
    }
}

