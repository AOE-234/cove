//! Whether a file may be shared yet, and the places the reader can choose to
//! share it to. The sharing itself is in `share`.

use std::path::{Path, PathBuf};

/// What a window reports about its file, for File > Share.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct ShareStatus {
    /// The window's latest acknowledged edit; text being typed in a PDF's
    /// note or field counts as one more, as the window writes it when asked.
    pub edited: u64,
    /// The latest of those edits written to the file.
    pub saved: u64,
    /// Something shown that the file does not hold and the window cannot
    /// write when asked: a caption not yet applied, or markup over an
    /// image.
    pub draft: bool,
    /// The file on disk no longer matches the open document.
    pub stale: bool,
}

impl ShareStatus {
    pub fn permits(self, file_exists: bool) -> bool {
        file_exists && !self.draft && !self.stale && self.edited == self.saved
    }

    /// Whether the file lacks only edits the window can write when asked,
    /// after which it may be shared.
    pub fn waits_for_save(self, file_exists: bool) -> bool {
        file_exists && !self.draft && !self.stale && self.edited > self.saved
    }
}

type SaveHandler = Box<dyn Fn() + Send>;
pub(crate) static SAVE_HANDLER: std::sync::Mutex<Option<SaveHandler>> = std::sync::Mutex::new(None);

/// Calls `handler` when a service is chosen for a file whose window has
/// edits to write first; the app then writes the front window's edits
/// and calls [`share_pending`] once they are written.
pub fn set_save_handler(handler: impl Fn() + Send + 'static) {
    *SAVE_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
}

#[derive(Debug, Clone)]
pub enum Event {
    Customize,
    Notice { path: PathBuf, text: String },
}

type EventHandler = Box<dyn Fn(Event) + Send>;
static EVENTS: std::sync::Mutex<Option<EventHandler>> = std::sync::Mutex::new(None);

pub fn set_event_handler(handler: impl Fn(Event) + Send + 'static) {
    *EVENTS.lock().unwrap_or_else(|error| error.into_inner()) = Some(Box::new(handler));
}

pub(crate) fn emit(event: Event) {
    if let Some(handler) = &*EVENTS.lock().unwrap_or_else(|error| error.into_inner()) {
        handler(event);
    }
}

/// Whether there was a file at `path` when last looked. Its drive may have
/// gone, and whoever hands the file over looks again.
fn there(path: &Path) -> bool {
    !crate::recents::gone(path)
}

/// The file to share: the reported document's, when it belongs to `key_view`,
/// the window in use, exists, and its window's status permits it.
pub(crate) fn front_file(
    key_view: usize,
    document: Option<&(usize, PathBuf, ShareStatus)>,
) -> Option<&Path> {
    let (surface, path, status) = document?;
    (*surface == key_view && status.permits(there(path))).then_some(path.as_path())
}

/// The file to list services for: the front file, or the reported
/// document's when its window has edits to write before it may be shared.
pub(crate) fn listed_file(
    key_view: usize,
    document: Option<&(usize, PathBuf, ShareStatus)>,
) -> Option<&Path> {
    let (surface, path, status) = document?;
    let exists = there(path);
    (*surface == key_view && (status.permits(exists) || status.waits_for_save(exists)))
        .then_some(path.as_path())
}

/// Stable identifier for a user-added app in `share-order` / `share-hidden`.
pub fn app_id(path: &Path) -> String {
    format!("app:{}", path.display())
}

/// One row shown inside the inline Share Menu Customizer sheet.
#[derive(Debug, Clone)]
pub struct ShareEntry {
    pub id: String,
    pub label: String,
    pub symbol: Option<&'static str>,
    pub app_path: Option<PathBuf>,
    pub kind: Option<AppKind>,
    pub present: bool,
}

pub fn order_entries(entries: &mut [ShareEntry], order: &[String]) {
    if order.is_empty() {
        return;
    }
    entries.sort_by_key(|entry| {
        order
            .iter()
            .position(|id| *id == entry.id)
            .unwrap_or(usize::MAX)
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppKind {
    Web,
    Browser,
    Ordinary,
    Missing,
}
