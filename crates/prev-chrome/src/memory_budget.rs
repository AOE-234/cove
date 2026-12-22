//! One pressure pass across all document windows, background tabs, split
//! panes and the recent-files screen. Only derived pictures are eviction
//! candidates. Visible pixels and the source of an edit always win, even
//! if those alone exceed the target. Never count a handle twice.

use iced::advanced::image::{Handle, Id};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

pub use crate::tile_budget::total;
pub use prev_frame_timing::pictures::texture_bytes;

const MIB: usize = 1024 * 1024;
/// MuPDF's process-wide FZ_STORE_DEFAULT.
pub const STORE_RESERVE: usize = 256 * MIB;
static CLOCK: AtomicU64 = AtomicU64::new(1);
static GROWTH: AtomicUsize = AtomicUsize::new(0);

pub fn touch() -> u64 {
    CLOCK.fetch_add(1, Relaxed)
}

/// Count incoming bytes, not every pointer event. An upward estimate is
/// enough to decide when to inventory the actual owners again. Released
/// handles can cause an early count but never a late one.
pub fn incoming(bytes: usize) {
    GROWTH.fetch_add(bytes, Relaxed);
}

pub fn size(handle: &Handle) -> usize {
    match handle {
        Handle::Rgba { pixels, .. } => pixels.len(),
        _ => 0,
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Priority {
    Overview,
    Background,
    Prefetch,
    Detail,
    Preview,
    Visible,
}

#[derive(Default)]
pub struct Inventory {
    handles: HashMap<Id, (Priority, u64, usize)>,
    other: usize,
}

impl Inventory {
    pub fn add(&mut self, handle: &Handle, priority: Priority, used: u64) {
        let value = (priority, used, size(handle));
        self.handles
            .entry(handle.id())
            .and_modify(|v| *v = (*v).max(value))
            .or_insert(value);
    }

    pub fn keep(&mut self, handle: &Handle) {
        self.add(handle, Priority::Visible, 0);
    }

    /// Editor source frames that are not shared with display handles.
    pub fn protected_bytes(&mut self, bytes: usize) {
        self.other += bytes;
    }

    pub fn cpu(&self) -> usize {
        self.other + self.handles.values().map(|v| v.2).sum::<usize>()
    }

    pub fn victims(self, mut excess: usize) -> HashSet<Id> {
        let mut choices = self
            .handles
            .into_iter()
            .filter(|(_, (priority, _, _))| *priority != Priority::Visible)
            .collect::<Vec<_>>();
        choices.sort_unstable_by_key(|(id, (priority, used, _))| (*priority, *used, *id));
        let mut victims = HashSet::new();
        for (id, (_, _, bytes)) in choices {
            if excess == 0 {
                break;
            }
            victims.insert(id);
            excess = excess.saturating_sub(bytes);
        }
        victims
    }
}

pub trait Cache {
    fn inventory(&self, pictures: &mut Inventory, active: bool);
    fn release(&mut self, victims: &HashSet<Id>);
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Usage {
    pub cpu: usize,
    pub gpu: usize,
}

impl Usage {
    pub fn bytes(self) -> usize {
        self.cpu + self.gpu
    }
}

#[derive(Default)]
pub struct Budget {
    counted_at: usize,
    last: Usage,
    last_reconstructed: usize,
}

impl Budget {
    pub fn due(&self) -> bool {
        let growth = GROWTH.load(Relaxed).wrapping_sub(self.counted_at);
        let current = texture_bytes();
        let growth = growth.saturating_add(
            prev_pdf::sharpen::cached_bytes().saturating_sub(self.last_reconstructed),
        );
        let increased = growth > 0 || current > self.last.gpu;
        increased && self.last.cpu.saturating_add(growth).saturating_add(current) > high_water()
    }

    /// For headless measurements. Observe the same pressure trigger as
    /// the app and count actual ownership even when no trim was due.
    pub fn sample(&mut self, caches: &mut [(&mut dyn Cache, bool)]) -> Usage {
        if self.due() {
            self.fit(caches)
        } else {
            Usage {
                cpu: collect(caches).cpu() + prev_pdf::sharpen::cached_bytes(),
                gpu: texture_bytes(),
            }
        }
    }

    /// Applications call this after a delivery that may cross the high
    /// water mark.
    pub fn fit(&mut self, caches: &mut [(&mut dyn Cache, bool)]) -> Usage {
        self.trim(caches, high_water())
    }

    /// On a system warning, give back every unprotected derived picture.
    pub fn pressure(&mut self, caches: &mut [(&mut dyn Cache, bool)]) {
        self.trim(caches, 0);
    }

    fn trim(&mut self, caches: &mut [(&mut dyn Cache, bool)], limit: usize) -> Usage {
        self.counted_at = GROWTH.load(Relaxed);
        let pictures = collect(caches);
        let mut cpu = pictures.cpu();
        let gpu = texture_bytes();
        let mut reconstructed = prev_pdf::sharpen::cached_bytes();
        if cpu + gpu + reconstructed > limit {
            // Reserve room for uploads and the next completed frame. A
            // renderer may retire a dropped allocation on its next draw.
            let target = limit * 7 / 8;
            if reconstructed > 0 {
                prev_pdf::sharpen::release_idle((cpu + gpu + reconstructed).saturating_sub(target));
                reconstructed = prev_pdf::sharpen::cached_bytes();
            }
            let excess = (cpu + gpu + reconstructed).saturating_sub(target);
            let victims = pictures.victims(excess);
            if !victims.is_empty() {
                for (cache, _) in caches.iter_mut() {
                    cache.release(&victims);
                }
                cpu = collect(caches).cpu();
            }
        }
        self.last_reconstructed = reconstructed;
        self.last = Usage {
            cpu: cpu + reconstructed,
            gpu,
        };
        self.last
    }
}

fn collect(caches: &[(&mut dyn Cache, bool)]) -> Inventory {
    let mut pictures = Inventory::default();
    for (cache, active) in caches {
        cache.inventory(&mut pictures, *active);
    }
    pictures
}

// One process-wide MuPDF store (FZ_STORE_DEFAULT), not one per PDF.
// Leave additional room for a display upload before the next UI update.
fn high_water() -> usize {
    let budget = total();
    budget - STORE_RESERVE - budget / 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_visible_handles_win_and_the_oldest_detail_goes_before_previews() {
        let image = || Handle::from_rgba(1, 1, vec![0; 4]);
        let (shared, old, new, preview) = (image(), image(), image(), image());
        let mut pictures = Inventory::default();
        pictures.keep(&shared);
        pictures.add(&shared, Priority::Background, 0);
        pictures.add(&old, Priority::Detail, 2);
        pictures.add(&new, Priority::Detail, 3);
        pictures.add(&preview, Priority::Preview, 1);
        assert_eq!(pictures.cpu(), 16);
        assert_eq!(pictures.victims(4), HashSet::from([old.id()]));
    }
}

#[test]
fn pressure_releases_only_disposable_pictures_even_below_budget() {
    struct Pictures(Vec<Handle>);
    impl Cache for Pictures {
        fn inventory(&self, p: &mut Inventory, _: bool) {
            p.keep(&self.0[0]);
            for image in &self.0[1..] {
                p.add(image, Priority::Prefetch, 0);
            }
        }
        fn release(&mut self, ids: &HashSet<Id>) {
            self.0.retain(|h| !ids.contains(&h.id()));
        }
    }
    let mut pictures = Pictures(
        (0..3)
            .map(|_| Handle::from_rgba(1, 1, vec![0; 4]))
            .collect(),
    );
    let visible = pictures.0[0].id();
    let mut b = Budget::default();
    b.fit(&mut [(&mut pictures, true)]);
    assert_eq!(pictures.0.len(), 3);
    b.pressure(&mut [(&mut pictures, true)]);
    assert_eq!(pictures.0.len(), 1);
    assert_eq!(pictures.0[0].id(), visible);
}
