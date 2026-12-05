//! prev: a force click on a trackpad, for Look Up and link previews.
//!
//! iced drops winit's pressure events, so on macOS, when a click presses
//! through to a force click, winit notes where it happened and sends a
//! cursor move there, on which the application takes it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

static STAGE: AtomicI64 = AtomicI64::new(0);
static PENDING: Mutex<Option<(f64, f64)>> = Mutex::new(None);

/// Where the last force click happened, in logical points from the top
/// left of the view, once.
pub fn take() -> Option<(f64, f64)> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Notes the pressure stage; true when it has just reached a force click.
pub(crate) fn stage_changed(stage: i64, at: (f64, f64)) -> bool {
    let before = STAGE.swap(stage, Ordering::Relaxed);
    let forced = stage >= 2 && before < 2;
    if forced {
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
    }
    forced
}
