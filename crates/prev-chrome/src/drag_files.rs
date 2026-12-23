//! Temporary files of drags, cleaned up as Cove quits, or by a later Cove
//! after one that crashed.
use std::path::{Path, PathBuf};

use super::sanitize;

/// What the folder of a process' drag files is called, before its number.
const FOLDER: &str = "prev-drag-";

/// Where every process' folder is: in the cache folder, else the temporary
/// folder.
fn drag_folders() -> PathBuf {
    let cache = if cfg!(test) {
        None
    } else {
        prev_store::paths::cache_dir()
    };
    cache.map_or_else(std::env::temp_dir, |cache| cache.join("drag"))
}

/// Where this process writes files for drags.
pub fn drag_folder() -> PathBuf {
    drag_folders().join(format!("{FOLDER}{}", std::process::id()))
}

/// Removes the drag files of Coves that ended without doing so. They hold
/// pages of the documents they came from.
pub(crate) fn clean_up_after_crashes() {
    clean_up_after_crashes_in(&drag_folders(), prev_windows::system::is_running);
}

#[allow(
    clippy::disallowed_methods,
    reason = "Removes only the drag cache of a process that is gone"
)]
fn clean_up_after_crashes_in(folders: &Path, runs: impl Fn(u32) -> bool) {
    for entry in std::fs::read_dir(folders).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let owner = name.to_str().and_then(|name| name.strip_prefix(FOLDER));
        if let Some(owner) = owner.and_then(|id| id.parse().ok())
            && !runs(owner)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Writes `bytes` to a file called `name` in a fresh folder, for drops
/// that want a file. Keep it while File Explorer may still be copying it.
pub fn temp_file(name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    temp_file_in(&drag_folder(), name, bytes)
}

// A PDF worker can still be creating a thumbnail drag as Quit cleans the
// process-wide folder. Never remove a directory from under the writer.
static DRAG_FILES: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[allow(
    clippy::disallowed_methods,
    reason = "Write only the temporary payload owned by this drag"
)]
pub(crate) fn temp_file_in(base: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let _guard = DRAG_FILES.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(base)?;
    let folder = tempfile::tempdir_in(base)?;
    let path = folder.path().join(sanitize(name));
    std::fs::write(&path, bytes)?;
    let _ = folder.keep();
    Ok(path)
}

/// Removes the folder of drag files, for when prev quits.
/// False means the writer still owns it. Retry on the event loop so
/// shutdown deadlines can fire even while a drag is stuck in file I/O.
pub fn clean_up() -> bool {
    clean_up_folder(&drag_folder(), &DRAG_FILES)
}

#[allow(
    clippy::disallowed_methods,
    reason = "Remove only the current process drag cache"
)]
fn clean_up_folder(path: &Path, writers: &std::sync::Mutex<()>) -> bool {
    let _guard = match writers.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::WouldBlock) => return false,
        Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
    };
    let _ = std::fs::remove_dir_all(path);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_cleanup_does_not_wait_on_a_drag_writer_or_remove_its_file() {
        use std::sync::mpsc;
        use std::time::Duration;
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("export");
        let path = temp_file_in(&folder, "Pages.pdf", b"drag").unwrap();
        let writers = std::sync::Mutex::new(());
        let writer = writers.lock().unwrap();
        std::thread::scope(|s| {
            let (returned, wait) = mpsc::channel();
            let cleanup = &folder;
            let writers = &writers;
            s.spawn(move || {
                assert!(!clean_up_folder(cleanup, writers));
                let _ = returned.send(());
            });
            let result = wait.recv_timeout(Duration::from_secs(2));
            let intact = path.exists();
            drop(writer);
            assert!(result.is_ok(), "cleanup blocked on the writer");
            assert!(intact);
        });
        assert!(clean_up_folder(&folder, &writers));
        assert!(!folder.exists());
    }

    #[test]
    fn only_the_drag_files_of_a_cove_that_is_gone_are_removed() {
        let root = tempfile::tempdir().unwrap();
        let file =
            |folder: &str| temp_file_in(&root.path().join(folder), "Quiz.pdf", b"pages").unwrap();
        let (gone, running) = (file("prev-drag-41"), file("prev-drag-42"));
        let other = file("prev-drag-notes");
        clean_up_after_crashes_in(root.path(), |id| id == 42);
        assert!(!gone.exists());
        assert!(running.exists() && other.exists());
    }

    #[test]
    fn another_closing_reader_cannot_interrupt_a_thumbnail_export() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("isolated-drag");
        let together = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                together.wait();
                for _ in 0..256 {
                    clean_up_folder(&base, &DRAG_FILES);
                    std::thread::yield_now();
                }
            });
            together.wait();
            for _ in 0..64 {
                temp_file_in(&base, "Pages.pdf", b"temporary drag bytes")
                    .expect("the requested drag file must finish writing");
            }
        });
    }

    #[test]
    fn drag_files_keep_safe_names_and_do_not_replace_another_drag() {
        struct CleanDrag;
        impl Drop for CleanDrag {
            fn drop(&mut self) {
                clean_up();
            }
        }
        let _cleanup = CleanDrag;
        assert_eq!(sanitize("page/one:two\0\n\t.pdf"), "page-one-two---.pdf");
        assert_eq!(sanitize("What?*.png. "), "What--.png");
        assert_eq!(sanitize("aux.pdf"), "_aux.pdf");
        for invalid in ["", " ", ".", "..", ". ."] {
            assert_eq!(sanitize(invalid), "Untitled");
        }
        let first = temp_file("Grade.pdf", b"first drag").unwrap();
        let second = temp_file("Grade.pdf", b"second drag").unwrap();
        assert_ne!(first, second);
        assert_eq!(first.file_name(), second.file_name());
        assert_eq!(std::fs::read(&first).unwrap(), b"first drag");
        assert_eq!(std::fs::read(&second).unwrap(), b"second drag");
        for path in [first, second] {
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }
}
