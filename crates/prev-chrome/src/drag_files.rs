//! Temporary drag files owned by the app, cleaned up on quit.
use std::path::{Path, PathBuf};

use super::{drag_folder, sanitize};

pub(super) const FOLDER_PREFIX: &str = "prev-drag-";

pub(crate) fn clean_up_after_crashes() {
    if let Some(folder) = drag_folder().parent() {
        prev_store::paths::remove_folders_of_ended_processes(folder, FOLDER_PREFIX);
    }
}

/// Writes `bytes` to a file called `name` in a fresh folder, for drops
/// that want a file. Keep it while Finder may still be copying it.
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
fn temp_file_in(base: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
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
    fn startup_removes_only_abandoned_drag_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let live = format!("prev-drag-{}", std::process::id());
        let dead = "prev-drag-2147483647";
        for name in [&live, dead, "other", "prev-drag-0", "prev-drag-12-copy"] {
            temp_file_in(&root.join(name), "page.pdf", b"page").unwrap();
        }
        prev_store::paths::remove_folders_of_ended_processes(root, FOLDER_PREFIX);
        assert!(!root.join(dead).exists());
        assert!(root.join(live).exists());
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 4);
    }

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
        for invalid in ["", " ", ".", ".."] {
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
