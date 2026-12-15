//! How much memory drawn PDF tiles may keep. On a Mac, one budget sized
//! from the memory installed is shared by the open PDF windows: each may
//! keep an equal share of it, and never less than [`WINDOW_FLOOR`].
//! Elsewhere each window keeps [`DEFAULT_WINDOW`], as before.
//!
//! Only drawn tiles are counted: pixels already on screen or ready to be,
//! which can always be drawn again from the document.

use std::sync::atomic::{AtomicUsize, Ordering};

const MIB: usize = 1024 * 1024;
/// What every window kept before the budget was shared.
pub const DEFAULT_WINDOW: usize = 128 * MIB;
/// The least a window keeps, however many are open: about eight
/// full-screen pages on a Retina display.
#[cfg(target_os = "macos")]
pub const WINDOW_FLOOR: usize = 512 * MIB;
/// The shared budget is this share of the memory installed...
#[cfg(target_os = "macos")]
const MEMORY_SHARE: usize = 16;
/// ...but no more than this.
#[cfg(target_os = "macos")]
const TOTAL_MAX: usize = 4 * 1024 * MIB;

static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Counts windows opened and closed, so a change in each one's share is
/// noticed.
static CHANGES: AtomicUsize = AtomicUsize::new(0);
/// A fixed limit per window, for benchmarks; 0 for none.
static FIXED: AtomicUsize = AtomicUsize::new(0);

/// Counts one open PDF viewer while it lives.
#[derive(Debug)]
pub struct Share(());

impl Share {
    pub fn new() -> Self {
        OPEN.fetch_add(1, Ordering::Relaxed);
        CHANGES.fetch_add(1, Ordering::Relaxed);
        Self(())
    }
}

impl Default for Share {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
        CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Changes with every window opened or closed: when it has, each window's
/// share may have changed, and windows over theirs give memory back.
pub fn changes() -> usize {
    CHANGES.load(Ordering::Relaxed)
}

/// Bytes of tiles one window may keep now.
pub fn per_window() -> usize {
    match FIXED.load(Ordering::Relaxed) {
        0 => share(total(), OPEN.load(Ordering::Relaxed)),
        fixed => fixed,
    }
}

/// Makes every window keep exactly `bytes`, or the usual share again with
/// `None`. For measuring only.
pub fn set_fixed(bytes: Option<usize>) {
    FIXED.store(bytes.unwrap_or(0), Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
fn share(total: usize, open: usize) -> usize {
    (total / open.max(1)).max(WINDOW_FLOOR)
}

#[cfg(not(target_os = "macos"))]
fn share(_total: usize, _open: usize) -> usize {
    DEFAULT_WINDOW
}

/// The budget shared by all windows.
#[cfg(target_os = "macos")]
pub fn total() -> usize {
    static TOTAL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        memory_installed()
            .map_or(WINDOW_FLOOR, |bytes| bytes / MEMORY_SHARE)
            .clamp(WINDOW_FLOOR, TOTAL_MAX)
    })
}

#[cfg(not(target_os = "macos"))]
pub fn total() -> usize {
    DEFAULT_WINDOW
}

/// The memory installed, as `sysctl hw.memsize` reports it.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "Read installed memory from the macOS sysctl interface")]
fn memory_installed() -> Option<usize> {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            old_length: *mut usize,
            new: *mut c_void,
            new_length: usize,
        ) -> c_int;
    }
    let mut bytes: u64 = 0;
    let mut length = std::mem::size_of::<u64>();
    // SAFETY: `hw.memsize` is a 64-bit integer, written into `bytes`, whose
    // size `length` gives; nothing is set.
    let status = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0 && length == std::mem::size_of::<u64>() && bytes > 0)
        .then(|| usize::try_from(bytes).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_budget_is_shared_but_never_below_the_floor() {
        let budget = 3 * 1024 * MIB;
        assert_eq!(share(budget, 0), budget);
        assert_eq!(share(budget, 1), budget);
        assert_eq!(share(budget, 2), budget / 2);
        assert_eq!(share(budget, 100), WINDOW_FLOOR);
        assert!(memory_installed().is_some_and(|bytes| bytes >= 1024 * MIB));
        assert!((WINDOW_FLOOR..=TOTAL_MAX).contains(&total()));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn other_systems_keep_the_old_limit() {
        assert_eq!(share(total(), 3), DEFAULT_WINDOW);
    }
}
