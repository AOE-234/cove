//! Durable list of recently opened files, newest first.
//!
//! macOS stores `NSDocumentController` recents inside a shared file list keyed
//! to the app's code-signing identity. Ad-hoc re-signed updates produce a new
//! CDHash, which causes macOS to forget the list after every update. Keeping a
//! small TOML mirror inside Application Support preserves recents across updates
//! while honoring Remove and Clear Recents.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths;

/// Maximum number of recent files persisted on disk, matching `recents_macos::KEPT`.
pub const LIMIT: usize = 50;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Catalog {
    #[serde(default)]
    paths: Vec<PathBuf>,
}

/// Persistent mirror of recently opened file paths.
#[derive(Clone, Default)]
pub struct Recents {
    path: Option<PathBuf>,
    background: bool,
}

impl Recents {
    pub fn default_path() -> Option<PathBuf> {
        paths::state_dir().map(|dir| dir.join("recents.toml"))
    }

    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            background: false,
        }
    }

    fn lock(&self, path: &Path) -> io::Result<crate::StoreLock> {
        if self.background {
            crate::catalog_lock_for(path, std::time::Duration::from_secs(2))
        } else {
            crate::catalog_lock(path)
        }
    }

    fn read_disk(path: &Path) -> io::Result<Catalog> {
        let mut catalog: Catalog = crate::read_toml(path)?;
        let mut deduped = Vec::with_capacity(catalog.paths.len().min(LIMIT));
        for entry in catalog.paths.drain(..) {
            if deduped.len() >= LIMIT {
                break;
            }
            if !entry.as_os_str().is_empty() && !deduped.contains(&entry) {
                deduped.push(entry);
            }
        }
        catalog.paths = deduped;
        Ok(catalog)
    }

    fn write(&self, catalog: &Catalog) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        crate::write_toml(path, catalog)
    }

    /// Reads the stored recent paths, newest first.
    pub fn list(&self) -> Vec<PathBuf> {
        let Some(path) = self.path.as_deref() else {
            return Vec::new();
        };
        Self::read_disk(path)
            .map(|catalog| catalog.paths)
            .unwrap_or_default()
    }

    /// Records `file` at the top of the recent list, deduplicating earlier occurrences.
    pub fn note(&self, file: &Path) -> io::Result<()> {
        self.note_batch(vec![file.to_owned()], None)
    }

    /// In opening order, so the last file becomes the first row. A rename
    /// replaces its `previous` name in the same locked write, because a
    /// different file can occupy that name immediately afterwards.
    fn note_batch(&self, paths: Vec<PathBuf>, previous: Option<&Path>) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let _lock = self.lock(path)?;
        let paths = Self::noted(Self::read_disk(path)?.paths, paths, previous);
        self.write(&Catalog { paths })
    }

    fn noted(old: Vec<PathBuf>, paths: Vec<PathBuf>, previous: Option<&Path>) -> Vec<PathBuf> {
        let old = old.into_iter().filter(|p| Some(p.as_path()) != previous);
        Self::merge_with_live(paths.into_iter().rev(), old).0
    }

    /// Removes `file` from the stored recent list.
    pub fn remove(&self, file: &Path) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let _lock = self.lock(path)?;
        let mut catalog = Self::read_disk(path)?;
        catalog.paths.retain(|entry| entry != file);
        self.write(&catalog)
    }

    /// Empties the stored recent list (called when the user confirms Clear Recents).
    pub fn clear(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let _lock = self.lock(path)?;
        self.write(&Catalog::default())
    }

    /// Merges live platform recents (newest first) with persisted disk recents,
    /// deduplicating by path and capping at `LIMIT`. Returns `(merged, restored)`
    /// where `restored` are disk entries missing from `live` (for example after an
    /// ad-hoc re-signed app update).
    pub fn merge_with_live(
        live: impl IntoIterator<Item = PathBuf>,
        persisted: impl IntoIterator<Item = PathBuf>,
    ) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut merged = Vec::with_capacity(LIMIT);
        for path in live {
            if merged.len() >= LIMIT {
                break;
            }
            if !merged.contains(&path) {
                merged.push(path);
            }
        }
        let mut restored = Vec::new();
        for path in persisted {
            if merged.len() >= LIMIT {
                break;
            }
            if !merged.contains(&path) {
                restored.push(path.clone());
                merged.push(path);
            }
        }
        (merged, restored)
    }
}

/// The immediate Mac-menu view and its ordered disk deltas. Never write the
/// whole cached view over changes made by a second instance.
pub struct Mirror {
    paths: Vec<PathBuf>,
    store: Recents,
    writer: crate::catalog::Writer,
}

impl Mirror {
    pub fn new(store: Recents) -> Self {
        Self {
            paths: store.list(),
            store,
            writer: Default::default(),
        }
    }

    pub fn list(&self) -> &[PathBuf] {
        &self.paths
    }

    fn send(&mut self, change: impl FnOnce(Recents) -> io::Result<()> + Send + 'static) {
        let mut store = self.store.clone();
        store.background = true;
        if let Err(error) = self.writer.push(move || change(store)) {
            eprintln!("Cannot save Recents: {error}");
        }
    }

    pub fn note(&mut self, paths: Vec<PathBuf>, previous: Option<PathBuf>) {
        let old = std::mem::take(&mut self.paths);
        self.paths = Recents::noted(old, paths.clone(), previous.as_deref());
        self.send(move |store| store.note_batch(paths, previous.as_deref()));
    }

    pub fn remove(&mut self, path: PathBuf) {
        self.paths.retain(|p| p != &path);
        self.send(move |store| store.remove(&path));
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.drain();
        self.store.clear()?;
        self.paths.clear();
        Ok(())
    }

    /// The writer has already reported any change it could not save.
    pub fn drain(&mut self) {
        let _ = self.writer.drain();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_reports_failure_and_keeps_the_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.toml");
        let store = Recents::new(Some(path.clone()));
        store.note(Path::new("paper.pdf")).unwrap();
        let mut mirror = Mirror::new(store.clone());
        let _busy = crate::catalog_lock(&path).unwrap();
        assert_eq!(
            mirror.clear().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(mirror.list(), [PathBuf::from("paper.pdf")]);
        assert_eq!(store.list(), mirror.list());
    }

    #[test]
    fn only_clear_can_replace_an_unreadable_list() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.toml");
        std::fs::write(&path, "damaged").unwrap();
        let store = Recents::new(Some(path.clone()));
        assert!(store.note(Path::new("a")).is_err());
        assert!(store.remove(Path::new("a")).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "damaged");
        store.clear().unwrap();
        store.note(Path::new("b")).unwrap();
        assert_eq!(store.list(), [PathBuf::from("b")]);
    }

    #[test]
    fn renamed_entries_do_not_return_when_the_mac_list_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.toml");
        let store = Recents::new(Some(path.clone()));
        let [old, new, keep, other] = [
            "one/Report.md",
            "one/Reviewed.md",
            "two/Report.md",
            "Later.png",
        ]
        .map(|p| dir.path().join(p));
        for name in [&old, &keep, &new, &other] {
            store.note(name).unwrap();
        }
        store.note_batch(vec![new.clone()], Some(&old)).unwrap();
        let reopened = Recents::new(Some(path)).list();
        assert_eq!(reopened, vec![new, other, keep]);
    }

    #[test]
    fn notes_dedupes_removes_and_clears_persistently() {
        let dir = tempfile::tempdir().unwrap();
        let store = Recents::new(Some(dir.path().join("recents.toml")));
        let a = dir.path().join("alpha.pdf");
        let b = dir.path().join("beta.md");
        let c = dir.path().join("gamma.png");

        store.note(&a).unwrap();
        store.note(&b).unwrap();
        store.note(&c).unwrap();
        store.note(&a).unwrap();
        assert_eq!(store.list(), vec![a.clone(), c.clone(), b.clone()]);

        store.remove(&c).unwrap();
        assert_eq!(store.list(), vec![a.clone(), b.clone()]);

        // Simulate app update wiping AppKit's live list while disk catalog remains.
        let (merged, restored) = Recents::merge_with_live(Vec::new(), store.list());
        assert_eq!(merged, vec![a.clone(), b.clone()]);
        assert_eq!(restored, vec![a.clone(), b.clone()]);

        store.clear().unwrap();
        assert!(store.list().is_empty());
    }
}

#[test]
fn one_write_per_open_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recents.toml");
    let store = Recents::new(Some(path.clone()));
    let mut mirror = Mirror::new(Recents::new(Some(path.clone())));
    mirror.note(["a", "b", "a", "c"].map(PathBuf::from).into(), None);
    mirror.drain();
    assert_eq!(store.list(), ["c", "a", "b"].map(PathBuf::from));
    assert_eq!(crate::writes(&path), 1);
}

#[test]
fn queued_open_rename_remove_and_clear_never_resurrect_an_old_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recent.toml");
    let store = || Recents::new(Some(path.clone()));
    let mut a = Mirror::new(store());
    let mut b = Mirror::new(store());
    a.note(vec!["old".into(), "keep".into()], None);
    a.note(vec!["new".into()], Some("old".into()));
    a.remove("keep".into());
    assert_eq!(a.list(), [PathBuf::from("new")]);
    b.note(vec!["peer".into()], None);
    a.drain();
    b.drain();
    let mut current = store().list();
    current.sort();
    assert_eq!(current, ["new", "peer"].map(PathBuf::from));
    a.note(vec!["before".into()], None);
    a.clear().unwrap();
    a.note(vec!["after".into()], None);
    a.drain();
    assert_eq!(store().list(), [PathBuf::from("after")]);
}
