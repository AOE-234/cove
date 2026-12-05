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
