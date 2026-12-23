//! Split the speculative PDF tile allowance among active panes. This is
//! a scheduling hint within the reader's shared CPU + GPU picture budget.
//! A per-window minimum would grow without bound as more files open.

use std::sync::atomic::{AtomicUsize, Ordering};

const MIB: usize = 1024 * 1024;
const MIN_TOTAL: usize = 768 * MIB;
const MEMORY_SHARE: usize = 32;
const TOTAL_MAX: usize = 1536 * MIB;

static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Counts windows opened and closed, so a change in each one's share is
/// noticed.
static CHANGES: AtomicUsize = AtomicUsize::new(0);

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
    share(total(), OPEN.load(Ordering::Relaxed))
}

fn share(total: usize, open: usize) -> usize {
    // Leave half for GPU textures, previews, other formats and the store.
    total / 2 / open.max(1)
}

/// The budget shared by all windows.
pub fn total() -> usize {
    static TOTAL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        memory_installed()
            .map_or(MIN_TOTAL, |bytes| bytes / MEMORY_SHARE)
            .clamp(MIN_TOTAL, TOTAL_MAX)
    })
}

fn memory_installed() -> Option<usize> {
    prev_windows::system::memory().map(|bytes| usize::try_from(bytes).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_many_windows_share_the_same_tile_allowance() {
        let budget = 1536 * MIB;
        assert_eq!(share(budget, 0), budget / 2);
        assert_eq!(share(budget, 1), budget / 2);
        assert_eq!(share(budget, 2), budget / 4);
        assert!(share(budget, 100) * 100 <= budget / 2);
        assert!(memory_installed().is_some_and(|bytes| bytes >= 1024 * MIB));
        assert!((MIN_TOTAL..=TOTAL_MAX).contains(&total()));
    }
}
