//! Signing out, restarting and shutting down. Windows asks every program
//! first; Cove answers "not yet" while a window has edits to write, says so
//! on the shutdown screen, and lets Windows go on by closing once they are.

use crate::Wide;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};

/// What the shutdown screen says, and what to call.
type Handler = (String, Box<dyn Fn()>);

#[derive(Clone, Copy, PartialEq)]
enum Now {
    Quiet,
    /// Windows waits while the edits are written.
    Pending,
    /// Every edit is written.
    Done,
}

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    static NOW: Cell<Now> = const { Cell::new(Now::Quiet) };
    /// The window whose name stands on the shutdown screen.
    static NAMED: Cell<Option<isize>> = const { Cell::new(None) };
}

/// Calls `asked` when Windows wants to end the session; `reason` is what
/// its shutdown screen says Cove is doing meanwhile. Call it on the thread
/// that makes the windows.
pub fn set_handler(reason: String, asked: impl Fn() + 'static) {
    HANDLER.set(Some((reason, Box::new(asked))));
}

/// Whether Windows waits for [`reply`].
pub fn is_pending() -> bool {
    NOW.get() == Now::Pending
}

/// Either every edit is written, and the program ends itself, which is what
/// lets Windows go on; or the reader has to decide something first, and
/// Cove stays named on the shutdown screen until they turn back or insist.
pub fn reply(done: bool) {
    NOW.set(if done { Now::Done } else { Now::Quiet });
    if done {
        unname();
    }
}

fn unname() {
    if let Some(window) = NAMED.take() {
        // SAFETY: at worst the window is gone, and the call fails.
        let _ = unsafe { ShutdownBlockReasonDestroy(HWND(window as *mut _)) };
    }
}

/// Windows asks `window` whether the session may end now. Without a
/// handler it may.
pub(crate) fn may_end(window: HWND) -> bool {
    match NOW.get() {
        Now::Done => true,
        Now::Pending => false,
        Now::Quiet => HANDLER.with_borrow(|handler| {
            let Some((reason, asked)) = handler else {
                return true;
            };
            let reason = Wide::new(reason);
            unname();
            // SAFETY: a live window of this thread, and words that live
            // through the call.
            if unsafe { ShutdownBlockReasonCreate(window, reason.as_ptr()) }.is_ok() {
                NAMED.set(Some(window.0 as isize));
            }
            NOW.set(Now::Pending);
            asked();
            false
        }),
    }
}

/// The reader turned back on the shutdown screen.
pub(crate) fn stays() {
    unname();
}
