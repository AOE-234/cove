//! The screen a window is on.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};

/// The screen that shows most of the window, or the one nearest to it.
pub(crate) fn of(window: HWND) -> HMONITOR {
    // SAFETY: takes numbers.
    unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }
}

/// Where the screen is on the desktop, in pixels. Nothing when it was just
/// unplugged.
pub(crate) fn area(monitor: HMONITOR) -> Option<RECT> {
    // SAFETY: a record of numbers that says its own size.
    unsafe {
        let mut about = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..std::mem::zeroed()
        };
        (GetMonitorInfoW(monitor, &mut about) != 0).then_some(about.rcMonitor)
    }
}
