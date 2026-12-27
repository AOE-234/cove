//! The screen reconstruction has its own raw RGB and mask planes, distinct
//! from both the document's encoded image and MuPDF's decoded-image store.
//! Track one copy per source page even if multiple viewers and the document
//! worker share it. The index has weak links only and cannot keep pages open.
use crate::engine::{PageDisplay, Result};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::Enhancement;
use super::restored::{Packed, key};
use std::hash::Hash;

type Slot = Mutex<Option<Entry>>;
static SLOTS: Mutex<Vec<Weak<Slot>>> = Mutex::new(Vec::new());
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct Entry {
    edits: Vec<Enhancement>,
    display: Arc<dyn PageDisplay>,
    bytes: usize,
}

impl Drop for Entry {
    fn drop(&mut self) {
        BYTES.fetch_sub(self.bytes, Relaxed);
    }
}

#[derive(Default)]
pub(crate) struct Cache(OnceLock<Arc<Slot>>);

impl Cache {
    pub(crate) fn get(
        &self,
        edits: &[Enhancement],
        build: impl FnOnce() -> Result<(Arc<dyn PageDisplay>, usize)>,
    ) -> Result<Arc<dyn PageDisplay>> {
        let slot = self.0.get_or_init(Default::default);
        let mut cached = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = &*cached
            && entry.edits == edits
        {
            return Ok(entry.display.clone());
        }
        let (display, bytes) = build()?;
        let key = Arc::downgrade(slot);
        let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        slots.retain(|other| other.strong_count() > 0 && !other.ptr_eq(&key));
        slots.push(key);
        drop(slots);
        BYTES.fetch_add(bytes, Relaxed);
        *cached = Some(Entry {
            edits: edits.to_vec(),
            display: display.clone(),
            bytes,
        });
        Ok(display)
    }
}

/// Restored pictures, newest last. Every save writes the whole file again,
/// so without these a save would restore every picture once more.
static PACKED: Mutex<Vec<(u128, Arc<Packed>)>> = Mutex::new(Vec::new());
const PACKED_LIMIT: usize = 256 << 20;

pub(super) fn packed(
    request: impl Hash,
    make: impl FnOnce() -> Result<Packed>,
) -> Result<Arc<Packed>> {
    let wanted = key(request);
    let lock = || PACKED.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut kept = lock();
        if let Some(at) = kept.iter().position(|(k, _)| *k == wanted) {
            let entry = kept.remove(at);
            let packed = entry.1.clone();
            kept.push(entry);
            return Ok(packed);
        }
    }
    let packed = Arc::new(make()?);
    let mut kept = lock();
    kept.push((wanted, packed.clone()));
    drop_oldest(&mut kept, PACKED_LIMIT);
    Ok(packed)
}

fn drop_oldest(kept: &mut Vec<(u128, Arc<Packed>)>, limit: usize) {
    let mut total: usize = kept.iter().map(|(_, p)| p.len()).sum();
    kept.retain(|(_, p)| {
        let keep = total <= limit;
        if !keep {
            total -= p.len();
        }
        keep
    });
}

pub fn cached_bytes() -> usize {
    let kept = PACKED.lock().unwrap_or_else(|e| e.into_inner());
    BYTES.load(Relaxed) + kept.iter().map(|(_, p)| p.len()).sum::<usize>()
}

/// Release only idle intermediate reconstructions. Leave current tiles,
/// the document, and the editable instructions on the source page alone.
/// Never wait for a render worker on the UI thread.
pub fn release_idle(mut bytes: usize) {
    let mut slots = SLOTS.lock().unwrap_or_else(|e| e.into_inner());
    slots.retain(|weak| {
        let Some(slot) = weak.upgrade() else {
            return false;
        };
        if bytes > 0
            && let Ok(mut cached) = slot.try_lock()
            && let Some(entry) = cached.as_ref()
            && Arc::strong_count(&entry.display) == 1
        {
            bytes = bytes.saturating_sub(entry.bytes);
            *cached = None;
            return false;
        }
        true
    });
    drop(slots);
    if bytes > 0
        && let Ok(mut kept) = PACKED.try_lock()
    {
        let total: usize = kept.iter().map(|(_, p)| p.len()).sum();
        drop_oldest(&mut kept, total.saturating_sub(bytes));
    }
}
