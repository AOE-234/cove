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
