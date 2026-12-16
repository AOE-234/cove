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

#[cfg(test)]
mod real_folder_tests;

#[cfg(test)]
mod lock_tests {
    use super::{places::Places, recents::Recents};
    use std::{fs::File, io, sync::mpsc, time::Duration};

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
            drop(lock);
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
