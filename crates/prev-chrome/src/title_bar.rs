//! The Windows title bar, which prev's windows draw their own chrome
//! behind: the reading bar is the title bar, with the Menu button at its
//! left end and Windows' own three at its right.

use prev_windows::window;
use raw_window_handle::{RawWindowHandle, WindowHandle};

/// Left portion of a bar kept for the Menu button, in full screen too.
pub const fn buttons_end() -> f32 {
    window::BUTTON_WIDTH
}

/// The right edge of the Menu button's symbol, a little beyond its lines
/// as the bar's own symbols are.
pub const fn buttons_ink() -> f32 {
    34.5
}

/// Right portion kept for Minimize, Maximize and Close, which go when the
/// window fills the screen.
pub const fn buttons_start(fullscreen: bool) -> f32 {
    if fullscreen {
        0.
    } else {
        3. * window::BUTTON_WIDTH
    }
}

pub const PDF_BAR_HEIGHT: f32 = 54.;
/// The strip over a window that has no bar of its own.
const PLAIN_HEIGHT: f32 = 32.;

fn number(handle: WindowHandle<'_>) -> Option<usize> {
    match handle.as_raw() {
        RawWindowHandle::Win32(window) => Some(window.hwnd.get() as usize),
        _ => None,
    }
}

/// The height of the title bar over the window's content: none while it
/// fills the screen, where there are no window buttons.
pub fn height(handle: WindowHandle<'_>) -> f32 {
    match number(handle) {
        Some(window) if !window::fills_screen(window) => PLAIN_HEIGHT,
        _ => 0.,
    }
}

/// Colours the window's edge and pop-up menus to match the theme.
pub fn paint_chrome(handle: WindowHandle<'_>, rgb: [f32; 3], dark: bool) {
    if let Some(window) = number(handle) {
        window::take_over(window);
        window::paint(
            window,
            rgb.map(|c| (c.clamp(0., 1.) * 255.).round() as u8),
            dark,
        );
    }
}

/// Shows the window at `alpha` (a window dragged over another
/// fades so the drop cards there show through it).
pub fn set_alpha(handle: WindowHandle<'_>, alpha: f64) {
    if let Some(window) = number(handle) {
        window::set_opacity(window, alpha);
    }
}

/// Keeps the window still while its toolbar is arranged.
pub fn set_movable(handle: WindowHandle<'_>, movable: bool) {
    if let Some(window) = number(handle) {
        window::set_movable(window, movable);
    }
}
