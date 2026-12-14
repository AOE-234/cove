//! How far a document window is from having every edit it shows in its
//! file, for closing, quitting and sharing, which wait for the writes to
//! finish.

use std::path::Path;

/// What a window's file lacks of what the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    /// Nothing, as far as the window can tell.
    Saved,
    /// Edits wait for a save that has not been asked for yet.
    Owed,
    /// A save is under way.
    Saving,
    /// The last save failed: the edits are only in the window.
    Failed,
}

/// Whether `a` and `b` name the same file, however spelt: through a
/// link, another name for a folder, or a second name for the file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        #[cfg(unix)]
        (Ok(a), Ok(b)) => {
            use std::os::unix::fs::MetadataExt;
            (a.dev(), a.ino()) == (b.dev(), b.ino())
        }
        #[cfg(not(unix))]
        (Ok(_), Ok(_)) => std::fs::canonicalize(a)
            .ok()
            .is_some_and(|a| std::fs::canonicalize(b).ok() == Some(a)),
        _ => false,
    }
}

/// Whether `path` is locked in Finder (Get Info > Locked), which no app
/// may write over: a save refused for that says so (wishes 197 and 208).
#[cfg(target_os = "macos")]
pub fn locked_in_finder(path: &Path) -> bool {
    use std::os::darwin::fs::MetadataExt;
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.st_flags() & (libc::UF_IMMUTABLE | libc::SF_IMMUTABLE) != 0)
}

#[cfg(not(target_os = "macos"))]
pub fn locked_in_finder(_path: &Path) -> bool {
    false
}

/// Whether writing `path` failed with `error` because the file is locked
/// in Finder.
pub fn refused_as_locked(path: &Path, error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::PermissionDenied && locked_in_finder(path)
}

/// A file opened in multiple independent readers may have one pending edit
/// session at a time. Keep ownership through asynchronous saves and recovery.
/// Closing the writer drops its ticket. Peers consume a successful save before
/// they can start editing the next revision.
pub(crate) struct SharedFile<T> {
    group: std::rc::Rc<std::cell::RefCell<SharedState<T>>>,
    ticket: std::rc::Rc<()>,
    seen: u64,
}

struct SharedState<T> {
    writer: std::rc::Weak<()>,
    revision: u64,
    saved: Option<T>,
}

impl<T> Default for SharedFile<T> {
    fn default() -> Self {
        Self {
            group: std::rc::Rc::new(std::cell::RefCell::new(SharedState {
                writer: Default::default(),
                revision: 0,
                saved: None,
            })),
            ticket: Default::default(),
            seen: 0,
        }
    }
}

impl<T> SharedFile<T> {
    pub fn shared(&self) -> bool {
        std::rc::Rc::strong_count(&self.group) > 1
    }

    pub fn another_view(&self) -> Self {
        Self {
            group: self.group.clone(),
            ticket: Default::default(),
            seen: self.seen,
        }
    }

    pub fn acquire(&self) -> bool {
        let mut state = self.group.borrow_mut();
        if state.revision != self.seen {
            return false;
        }
        if let Some(writer) = state.writer.upgrade() {
            return std::rc::Rc::ptr_eq(&writer, &self.ticket);
        }
        state.writer = std::rc::Rc::downgrade(&self.ticket);
        true
    }

    pub fn release(&self) {
        let mut state = self.group.borrow_mut();
        if state.writer.ptr_eq(&std::rc::Rc::downgrade(&self.ticket)) {
            state.writer = Default::default();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn another_writer(&self) -> bool {
        let state = self.group.borrow();
        state.revision != self.seen
            || state
                .writer
                .upgrade()
                .is_some_and(|owner| !std::rc::Rc::ptr_eq(&owner, &self.ticket))
    }

    pub fn publish(&mut self, saved: T) {
        let mut state = self.group.borrow_mut();
        state.revision += 1;
        state.saved = Some(saved);
        self.seen = state.revision;
    }

    pub fn update(&mut self) -> Option<T>
    where
        T: Clone,
    {
        let state = self.group.borrow();
        if state.revision == self.seen {
            return None;
        }
        self.seen = state.revision;
        state.saved.clone()
    }
}
