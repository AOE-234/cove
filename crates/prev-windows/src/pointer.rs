//! The mouse and the keys held with it, asked of Windows directly: while
//! another program is in use, or a drag is on, Cove hears of neither.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_RBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GW_HWNDNEXT, GWL_EXSTYLE, GetAncestor, GetCursorPos, GetSystemMetrics, GetTopWindow,
    GetWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindowVisible, SM_SWAPBUTTON,
    WS_EX_TRANSPARENT, WindowFromPoint,
};

/// Where on the desktop a finger or a pen holds the main button in the
/// mouse's place. Windows says what these do only to the window under them.
static STAND_IN: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// Sets where in the content of `window` a finger or a pen holds the main
/// button, in pixels, if one does.
pub fn set_stand_in(window: usize, at: Option<(f64, f64)>) {
    let at = at.map(|(x, y)| {
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: a point to change, which a window that is gone leaves.
        let _ = unsafe { ClientToScreen(HWND(window as *mut _), &mut at) };
        (at.x, at.y)
    });
    *STAND_IN.lock().unwrap_or_else(PoisonError::into_inner) = at;
}

/// Where on the desktop a finger or a pen holds the main button.
pub fn stand_in() -> Option<(i32, i32)> {
    *STAND_IN.lock().unwrap_or_else(PoisonError::into_inner)
}

static GLIDES: AtomicBool = AtomicBool::new(true);

/// Sets whether a page glides on when the finger that moved it lifts.
pub fn set_glides(glides: bool) {
    GLIDES.store(glides, Ordering::Relaxed);
}

/// Whether a page glides on when the finger that moved it lifts.
pub fn glides() -> bool {
    GLIDES.load(Ordering::Relaxed)
}

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: takes a number. The top bit is set while the key is down.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

pub fn control_held() -> bool {
    held(VK_CONTROL)
}

pub fn shift_held() -> bool {
    held(VK_SHIFT)
}

/// Whether the main button is down, for a left hand too.
pub fn button_held() -> bool {
    // SAFETY: reads a setting.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    held(if swapped { VK_RBUTTON } else { VK_LBUTTON }) || stand_in().is_some()
}

/// Where the pointer is on the desktop, in pixels.
pub fn on_screen() -> Option<(i32, i32)> {
    if let Some(at) = stand_in() {
        return Some(at);
    }
    let mut at = POINT::default();
    // SAFETY: writes one point.
    unsafe { GetCursorPos(&mut at) }.ok()?;
    Some((at.x, at.y))
}

/// Where the pointer is in `window`, in its own units from the top left,
/// when nothing covers the window there.
pub fn over(window: usize) -> Option<(f64, f64)> {
    let window = HWND(window as *mut _);
    let (x, y) = on_screen()?;
    let mut at = POINT { x, y };
    // SAFETY: reads which window is where.
    unsafe {
        if GetAncestor(WindowFromPoint(at), GA_ROOT) != window {
            return None;
        }
        let _ = ScreenToClient(window, &mut at);
        let scale = f64::from(GetDpiForWindow(window).max(96)) / 96.;
        Some((f64::from(at.x) / scale, f64::from(at.y) / scale))
    }
}

/// Whether `window` is what the screen shows under the pointer, looking
/// through `skip`, a window being dragged, and through anything that takes
/// no clicks. One that is minimized, on another desktop or covered is not.
pub fn shown_under(window: usize, skip: Option<usize>) -> bool {
    let window = HWND(window as *mut _);
    let Some((x, y)) = on_screen() else {
        return false;
    };
    // SAFETY: walks the windows from the top down, reading what each is.
    unsafe {
        let mut next = GetTopWindow(None).ok();
        while let Some(at) = next {
            next = GetWindow(at, GW_HWNDNEXT).ok();
            let mut area = RECT::default();
            let through = GetWindowLongPtrW(at, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0;
            if Some(at.0 as usize) == skip
                || through
                || !IsWindowVisible(at).as_bool()
                || IsIconic(at).as_bool()
                || GetWindowRect(at, &mut area).is_err()
                || !(area.left..area.right).contains(&x)
                || !(area.top..area.bottom).contains(&y)
                // Last, as it asks another program.
                || crate::window::is_cloaked(at)
            {
                continue;
            }
            return at == window;
        }
    }
    false
}
