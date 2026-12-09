//! Per-document note folders. Assignments use PDF annotation names (/NM).

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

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

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NoteFolderStore {
    #[serde(default, rename = "document")]
    documents: Vec<DocumentFolders>,
}

pub fn default_path() -> Option<PathBuf> {
    paths::locations().map(|locations| locations.note_folders)
}

impl NoteFolderStore {
    pub fn load_from(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        // Before anything is made, even the folder.
        paths::refuse_real_folder_in_tests(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string(self).map_err(io::Error::other)?;
        atomic::write(path, text.as_bytes())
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
        if old == new {
            return false;
        }
        let before = self.documents.len();
        self.documents.retain(|entry| entry.path != new);
        if let Some(entry) = self.documents.iter_mut().find(|entry| entry.path == old) {
            entry.path = new.to_path_buf();
            true
        } else {
            self.documents.len() != before
        }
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
