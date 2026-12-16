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

use crate::{atomic, paths};

/// Maximum number of recent files persisted on disk, matching `recents_macos::KEPT`.
pub const LIMIT: usize = 50;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Catalog {
    #[serde(default)]
    paths: Vec<PathBuf>,
}

/// Persistent mirror of recently opened file paths.
#[derive(Default)]
pub struct Recents {
    path: Option<PathBuf>,
}

impl Recents {
    pub fn default_path() -> Option<PathBuf> {
        paths::state_dir().map(|dir| dir.join("recents.toml"))
    }

    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path }
    }

    fn read_disk(path: &Path) -> Option<Catalog> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut catalog: Catalog = toml::from_str(&text).ok()?;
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
        Some(catalog)
    }

    fn lock_file(&self) -> io::Result<Option<std::fs::File>> {
        let Some(path) = &self.path else {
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
        file.try_lock().map_err(io::Error::from)?;
        Ok(Some(file))
    }

    fn write(&self, catalog: &Catalog) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        paths::refuse_real_folder_in_tests(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string(catalog).map_err(io::Error::other)?;
        atomic::write(path, text.as_bytes())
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
        self.note_replacing(file, None)
    }

    /// A successful rename changes two names in a single locked write.
    /// A different file can occupy the former path immediately afterwards.
    pub fn note_replacing(&self, file: &Path, previous: Option<&Path>) -> io::Result<()> {
        if self.path.is_none() || file.as_os_str().is_empty() {
            return Ok(());
        }
        let _lock = self.lock_file()?;
        let mut merged = Vec::with_capacity(LIMIT);
        merged.push(file.to_path_buf());
        if let Some(existing) = self.path.as_deref().and_then(Self::read_disk) {
            for entry in existing.paths {
                if merged.len() >= LIMIT {
                    break;
                }
                if entry != file && previous != Some(entry.as_path()) {
                    merged.push(entry);
                }
            }
        }
        self.write(&Catalog { paths: merged })
    }

    /// Removes `file` from the stored recent list.
    pub fn remove(&self, file: &Path) -> io::Result<()> {
        if self.path.is_none() {
            return Ok(());
        }
        let _lock = self.lock_file()?;
        let Some(mut catalog) = self.path.as_deref().and_then(Self::read_disk) else {
            return Ok(());
        };
        catalog.paths.retain(|entry| entry != file);
        self.write(&catalog)
    }

    /// Empties the stored recent list (called when the user confirms Clear Recents).
    pub fn clear(&self) -> io::Result<()> {
        if self.path.is_none() {
            return Ok(());
        }
        let _lock = self.lock_file()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renamed_entries_do_not_return_when_the_mac_list_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.toml");
        let store = Recents::new(Some(path.clone()));
        let [old, new, keep, other] =
            ["one/Report.md", "one/Reviewed.md", "two/Report.md", "Later.png"]
                .map(|p| dir.path().join(p));
        for name in [&old, &keep, &new, &other] {
            store.note(name).unwrap();
        }
        store.note_replacing(&new, Some(&old)).unwrap();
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
