//! Which mouse buttons are held, as the widgets have heard of them.

use std::cell::Cell;

thread_local! {
    static HELD: Cell<u32> = const { Cell::new(0) };
}

/// Whether any mouse button is held.
pub fn any_held() -> bool {
    HELD.get() != 0
}

/// Notes that a button, numbered from 0 to 31, went down or came up.
pub fn set_held(button: u8, held: bool) {
    let bit = 1u32 << (button & 31);
    HELD.set(if held {
        HELD.get() | bit
    } else {
        HELD.get() & !bit
    });
}

/// Forgets every held button, as when the window loses the keys.
pub fn forget() {
    HELD.set(0);
}

/// Forgets every held button once Windows says that none is. The release that
/// ends a drag of a file, or one over a system dialog, never reaches a window
/// of Cove's.
pub fn ask_windows() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
    };
    // SAFETY: takes a number. The top bit says whether the button is down.
    let down = |key: u16| unsafe { GetAsyncKeyState(key.into()) } < 0;
    if any_held()
        && ![VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
            .into_iter()
            .any(down)
    {
        forget();
    }
}
