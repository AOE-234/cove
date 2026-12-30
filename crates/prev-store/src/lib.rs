//! Autosave, version history, settings and the signature library.

pub mod atomic;
pub mod bookmarks;
mod catalog;
mod list;
pub mod note_folders;
pub mod paths;
pub mod places;
pub mod private_log;
pub mod recents;
pub mod session;
pub mod settings;
pub mod signatures;
pub mod trash;
pub mod versions;

use std::io;

/// Reads a catalog. A missing file is an empty one. An unreadable file is an
/// error, so a change never replaces it with an empty catalog.
fn read_toml<T: Default + serde::de::DeserializeOwned>(path: &std::path::Path) -> io::Result<T> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error),
    }
}

/// Only a name: an entry with a way to somewhere else is an odd one.
fn plain_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name: String = serde::Deserialize::deserialize(deserializer)?;
    let alone = std::path::Path::new(&name).file_name() == Some(name.as_ref());
    alone
        .then_some(name)
        .ok_or_else(|| serde::de::Error::custom("not a file name"))
}

/// Keeps a damaged file beside its place before another is written there. An
/// empty one never replaces a copy with something in it.
fn keep_unreadable(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    let copy = path.with_extension("unreadable.toml");
    if bytes.trim_ascii().is_empty() && copy.exists() {
        return Ok(());
    }
    atomic::write(&copy, bytes)
}

/// Writes a catalog whole, in a folder it makes if there is none.
fn write_toml(path: &std::path::Path, catalog: &impl serde::Serialize) -> io::Result<()> {
    // Before anything is made, even the folder.
    paths::refuse_real_folder_in_tests(path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string(catalog).map_err(io::Error::other)?;
    atomic::write(path, text.as_bytes())
}

pub fn catalog_lock(path: &std::path::Path) -> io::Result<StoreLock> {
    catalog_lock_for(path, std::time::Duration::from_millis(250))
}

fn catalog_lock_for(path: &std::path::Path, wait: std::time::Duration) -> io::Result<StoreLock> {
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
    // Other Cove processes hold the lock only across a single merge.
    lock_file_within(file, wait)
}

fn lock_file_within(file: std::fs::File, wait: std::time::Duration) -> io::Result<StoreLock> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(StoreLock(file)),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub struct StoreLock(std::fs::File);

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
static WRITES: std::sync::Mutex<Vec<(std::path::PathBuf, usize)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn count_writes(path: &std::path::Path) {
    WRITES.lock().unwrap().push((path.to_owned(), 0));
}

#[cfg(test)]
fn writes(path: &std::path::Path) -> usize {
    let mut counts = WRITES.lock().unwrap();
    let index = counts.iter().position(|(p, _)| p == path).unwrap();
    counts.swap_remove(index).1
}

#[cfg(test)]
mod real_folder_tests;

#[cfg(test)]
mod read_back_tests;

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
