//! The screen reconstruction has its own raw RGB and mask planes, distinct
//! from both the document's encoded image and MuPDF's decoded-image store.
//! Track one copy per source page even if multiple viewers and the document
//! worker share it. The index has weak links only and cannot keep pages open.
use crate::engine::{PageDisplay, Result};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::Enhancement;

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

pub fn cached_bytes() -> usize {
    BYTES.load(Relaxed)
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
}
