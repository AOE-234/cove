//! Autosave, version history, settings and the signature library.

pub mod atomic;
pub mod bookmarks;
pub mod note_folders;
pub mod paths;
pub mod places;
pub mod recents;
pub mod session;
pub mod settings;
pub mod signatures;
pub mod trash;
pub mod versions;

fn catalog_lock(path: Option<&std::path::Path>) -> std::io::Result<Option<StoreLock>> {
    let Some(path) = path else {
        return Ok(None);
    };
    // Before anything is made, even the folder or the lock file.
    paths::refuse_real_folder_in_tests(path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock_path = path.with_extension("lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)?;
    // The window thread can be here before the Close timer even starts.
    // Leave the catalog intact if another process is still updating it.
    try_store_lock(file).map(Some)
}

struct StoreLock(std::fs::File);

impl Drop for StoreLock {
    fn drop(&mut self) {
        // A concurrent spawn can temporarily keep the file open after close.
        let _ = self.0.unlock();
    }
}

fn try_store_lock(file: std::fs::File) -> std::io::Result<StoreLock> {
    file.try_lock().map_err(std::io::Error::from)?;
    Ok(StoreLock(file))
}

#[cfg(test)]
mod real_folder_tests;

#[cfg(test)]
mod lock_tests {
    use super::{places::Places, recents::Recents};
    use std::{fs::File, io, sync::mpsc, time::Duration};

    #[test]
    fn a_background_program_cannot_prolong_a_store_lock() {
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.lock");
        let file = File::create(&path).unwrap();
        // Hold the same open file description across the unlock, just as
        // a concurrent spawn does briefly before closing inherited files.
        let inherited = file.try_clone().unwrap();
        let lock = super::try_store_lock(file).unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(inherited)
            .spawn()
            .unwrap();
        drop(lock);
        let next = super::try_store_lock(File::open(path).unwrap());
        assert!(child.wait().unwrap().success());
        next.unwrap();
    }

    #[test]
    fn a_busy_catalog_cannot_hold_the_ui_thread_during_close_or_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.toml");
        let lock = File::create(path.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        // The other owner won't release the lock until our operation has
        // returned. Break the cycle even on a regressed build.
        let (release, waiting) = mpsc::channel();
        let guard = std::thread::spawn(move || {
            let _ = waiting.recv_timeout(Duration::from_secs(2));
            lock.unlock().unwrap();
        });
        let mut places = Places::new(Some(path.clone()));
        let recents = Recents::new(Some(path.clone()));
        let outcomes = [places.clear(), recents.note(&dir.path().join("paper.pdf"))];
        let _ = release.send(());
        guard.join().unwrap();
        for result in outcomes {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        }
        assert!(!path.exists());
        places.clear().unwrap();
        recents.note(&dir.path().join("paper.pdf")).unwrap();
    }
}
