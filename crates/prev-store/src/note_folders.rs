//! Per-document note folders. Assignments use PDF annotation names (/NM).

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{list, paths};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteFolder {
    pub id: u64,
    pub name: String,
    pub collapsed: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DocumentFolders {
    path: PathBuf,
    #[serde(rename = "folder")]
    folders: Vec<NoteFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoteFolderStore {
    documents: Vec<DocumentFolders>,
    rest: list::Rest,
}

const KEY: &str = "document";
/// Written once the folders of an earlier place are in the file. Taking them
/// again would bring back what was taken away since.
const GATHERED: &str = "gathered";

pub fn default_path() -> Option<PathBuf> {
    paths::locations().map(|locations| locations.note_folders)
}

fn joined(mut folders: Vec<NoteFolder>, there: Vec<NoteFolder>) -> Vec<NoteFolder> {
    for mut folder in there {
        let placed = |note: &String| folders.iter().any(|f| f.notes.contains(note));
        folder.notes.retain(|note| !placed(note));
        if folder.notes.is_empty() {
            continue;
        }
        if let Some(same) = folders.iter_mut().find(|f| f.name == folder.name) {
            same.notes.append(&mut folder.notes);
        } else {
            folder.id = folders.iter().map(|f| f.id).max().unwrap_or(0) + 1;
            folders.push(folder);
        }
    }
    folders
}

impl NoteFolderStore {
    pub fn load_from(path: &Path) -> io::Result<Self> {
        let (documents, rest) = list::read_nested::<_, NoteFolder>(path, KEY, "folder")?;
        Ok(Self { documents, rest })
    }

    /// The bookmarks file moves to another place, and the folders beside it
    /// follow. What is in use now counts, and folders that stood only at `to`
    /// keep the notes that are in none of these; `from` stays as it is.
    pub fn follow(from: &Path, to: &Path) -> io::Result<()> {
        Self::gather(from, to, true)
    }

    /// The same for a file moved before the folders followed it: once, and
    /// only for documents without folders at the new place.
    pub fn catch_up(from: &Path, to: &Path) -> io::Result<()> {
        Self::gather(from, to, false)
    }

    fn gather(from: &Path, to: &Path, in_use: bool) -> io::Result<()> {
        if from == to || !from.is_file() || !to.parent().is_some_and(Path::is_dir) {
            return Ok(());
        }
        let _lock = crate::catalog_lock(to)?;
        let mut store = Self::load_from(to)?;
        if !in_use && store.rest.keys.contains_key(GATHERED) {
            return Ok(());
        }
        for entry in Self::load_from(from)?.documents {
            if in_use {
                let there = store.get(&entry.path).to_vec();
                store.replace(&entry.path, joined(entry.folders, there));
            } else if store.get(&entry.path).is_empty() {
                store.replace(&entry.path, entry.folders);
            }
        }
        store.rest.keys.insert(GATHERED.into(), true.into());
        crate::atomic::rights::narrow_to(from, to)?;
        store.save_to(to)
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        list::write(path, KEY, &self.documents, &self.rest)
    }

    pub fn get(&self, document: &Path) -> &[NoteFolder] {
        self.documents
            .iter()
            .find(|entry| entry.path == document)
            .map_or(&[], |entry| entry.folders.as_slice())
    }

    pub fn replace(&mut self, document: &Path, folders: Vec<NoteFolder>) {
        let current = self
            .documents
            .iter()
            .position(|entry| entry.path == document);
        match current {
            Some(index) if folders.is_empty() => {
                self.documents.remove(index);
            }
            Some(index) => self.documents[index].folders = folders,
            None if !folders.is_empty() => self.documents.push(DocumentFolders {
                path: document.to_path_buf(),
                folders,
            }),
            None => {}
        }
    }

    pub fn relocate(&mut self, old: &Path, new: &Path) -> bool {
        crate::catalog::relocate(&mut self.documents, old, new, |entry| &mut entry.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_survive_a_store_round_trip_and_follow_only_the_renamed_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note-folders.toml");
        let old = Path::new("/test/old.pdf");
        let new = Path::new("/test/new.pdf");
        let other = Path::new("/test/other.pdf");
        let entry = |id, name: &str| NoteFolder {
            id,
            name: name.into(),
            collapsed: true,
            notes: vec![format!("name-{id}")],
        };
        let mut store = NoteFolderStore::load_from(&path).unwrap();
        store.replace(old, vec![entry(1, "Grades")]);
        store.replace(new, vec![entry(2, "Stale")]);
        store.replace(other, vec![entry(3, "Other")]);
        store.save_to(&path).unwrap();
        let mut store = NoteFolderStore::load_from(&path).unwrap();
        assert!(store.relocate(old, new));
        store.save_to(&path).unwrap();
        let store = NoteFolderStore::load_from(&path).unwrap();
        assert!(store.get(old).is_empty());
        assert_eq!(store.get(new), [entry(1, "Grades")]);
        assert_eq!(store.get(other), [entry(3, "Other")]);
    }
}
