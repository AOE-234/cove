//! prev: whether a trackpad pinch zooms what is under the pointer.
//!
//! On macOS winit sends a pinch on to the application as a Command-scroll
//! as well, which prev zooms with, since iced drops pinch events. Over a
//! list or a slider that scroll would move it, so the application says
//! when the pointer is over something a pinch zooms, and only then is the
//! scroll sent.

use std::sync::atomic::{AtomicBool, Ordering};

static ZOOMS: AtomicBool = AtomicBool::new(false);

/// Sets whether the pointer is over something a pinch zooms.
pub fn set_zooms(zooms: bool) {
    ZOOMS.store(zooms, Ordering::Relaxed);
}

pub(crate) fn zooms() -> bool {
    ZOOMS.load(Ordering::Relaxed)
}
