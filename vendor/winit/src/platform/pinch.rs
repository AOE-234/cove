//! Whether a touchpad pinch zooms what is under the pointer.
//!
//! A pinch goes on to the application as a scroll with Ctrl held, which it
//! zooms with. Over a list or a slider that scroll would move it, so the
//! application says when the pointer is over something a pinch zooms, and
//! only then is the scroll sent.

use std::sync::atomic::{AtomicBool, Ordering};

static ZOOMS: AtomicBool = AtomicBool::new(false);

/// Sets whether the pointer is over something a pinch zooms.
pub fn set_zooms(zooms: bool) {
    ZOOMS.store(zooms, Ordering::Relaxed);
}

/// Whether the pointer is over something a pinch zooms.
pub fn zooms() -> bool {
    ZOOMS.load(Ordering::Relaxed)
}
