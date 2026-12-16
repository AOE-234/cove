//! Per-document page bookmarks, keyed by the document's canonical path,
//! in the file the settings name (`$XDG_DATA_HOME/prev/bookmarks.toml` by
//! default).

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    /// Zero-based page index.
    pub page: usize,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct DocumentBookmarks {
    path: PathBuf,
    bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BookmarkStore {
    #[serde(default, rename = "document")]
    documents: Vec<DocumentBookmarks>,
}

pub fn default_path() -> Option<PathBuf> {
    paths::locations().map(|locations| locations.bookmarks)
}

impl BookmarkStore {
    /// A missing or unreadable file yields an empty store.
    pub fn load_from(path: &Path) -> Self {
        Self::read_for_update(path).unwrap_or_default()
    }

    /// A page edit must never replace an unreadable catalog with an empty one.
    pub fn read_for_update(path: &Path) -> io::Result<Self> {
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

    /// Bookmarks of a document, sorted by page.
    pub fn get(&self, document: &Path) -> &[Bookmark] {
        self.documents
            .iter()
            .find(|entry| entry.path == document)
            .map_or(&[], |entry| entry.bookmarks.as_slice())
    }

    /// Replace just one document's rows after changing page order.
    pub fn replace(&mut self, document: &Path, bookmarks: &[Bookmark]) {
        self.clear(document);
        if !bookmarks.is_empty() {
            self.documents.push(DocumentBookmarks {
                path: document.to_owned(),
                bookmarks: bookmarks.to_vec(),
            });
        }
    }

    /// Drops only this document's bookmarks.
    pub fn clear(&mut self, document: &Path) {
        self.documents.retain(|entry| entry.path != document);
    }

    /// Replaces an existing bookmark's title and reports whether it exists.
    pub fn rename(&mut self, document: &Path, page: usize, title: impl Into<String>) -> bool {
        let Some(bookmark) = self
            .documents
            .iter_mut()
            .find(|entry| entry.path == document)
            .and_then(|entry| {
                entry
                    .bookmarks
                    .iter_mut()
                    .find(|bookmark| bookmark.page == page)
            })
        else {
            return false;
        };
        bookmark.title = title.into();
        true
    }

    /// Adds a bookmark for `page`, or removes it if one exists. Returns
    /// whether the page is bookmarked afterwards.
    pub fn toggle(&mut self, document: &Path, page: usize, title: impl Into<String>) -> bool {
        let index = match self
            .documents
            .iter()
            .position(|entry| entry.path == document)
        {
            Some(index) => index,
            None => {
                self.documents.push(DocumentBookmarks {
                    path: document.to_path_buf(),
                    bookmarks: Vec::new(),
                });
                self.documents.len() - 1
            }
        };
        let bookmarks = &mut self.documents[index].bookmarks;
        let added = match bookmarks.iter().position(|bookmark| bookmark.page == page) {
            Some(existing) => {
                bookmarks.remove(existing);
                false
            }
            None => {
                bookmarks.push(Bookmark {
                    page,
                    title: title.into(),
                });
                bookmarks.sort_by_key(|bookmark| bookmark.page);
                true
            }
        };
        if self.documents[index].bookmarks.is_empty() {
            self.documents.remove(index);
        }
        added
    }

    /// Moves any bookmarks for `old_path` to `new_path`, dropping any stale
    /// entry left behind for `new_path`. Returns whether the store changed.
    pub fn relocate(&mut self, old_path: &Path, new_path: &Path) -> bool {
        if old_path == new_path {
            return false;
        }
        let before = self.documents.len();
        self.documents.retain(|entry| entry.path != new_path);
        let dropped_stale = self.documents.len() != before;
        let mut moved = false;
        if let Some(entry) = self
            .documents
            .iter_mut()
            .find(|entry| entry.path == old_path)
        {
            entry.path = new_path.to_path_buf();
            moved = true;
        }
        dropped_stale || moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_adds_sorts_and_removes() {
        let mut store = BookmarkStore::default();
        let document = Path::new("/docs/spec.pdf");
        assert!(store.toggle(document, 9, "Page 10"));
        assert!(store.toggle(document, 2, "Scope"));
        let pages: Vec<usize> = store
            .get(document)
            .iter()
            .map(|bookmark| bookmark.page)
            .collect();
        assert_eq!(pages, [2, 9]);
        assert!(!store.toggle(document, 9, "ignored"));
        assert!(!store.toggle(document, 2, "ignored"));
        assert!(store.get(document).is_empty());
        assert_eq!(
            store,
            BookmarkStore::default(),
            "empty documents are dropped"
        );
    }

    #[test]
    fn clear_removes_only_the_requested_document() {
        let mut store = BookmarkStore::default();
        let a = Path::new("/docs/a.pdf");
        let b = Path::new("/docs/b.pdf");
        store.toggle(a, 1, "A");
        store.toggle(a, 2, "A second");
        store.toggle(b, 0, "B");
        store.clear(a);
        assert!(store.get(a).is_empty());
        assert_eq!(store.get(b)[0].title, "B");
    }

    #[test]
    fn documents_are_separate() {
        let mut store = BookmarkStore::default();
        store.toggle(Path::new("/a.pdf"), 0, "A");
        store.toggle(Path::new("/b.pdf"), 1, "B");
        assert_eq!(store.get(Path::new("/a.pdf"))[0].title, "A");
        assert_eq!(store.get(Path::new("/b.pdf"))[0].page, 1);
        assert!(store.get(Path::new("/c.pdf")).is_empty());
    }

    #[test]
    fn round_trip_and_tolerates_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.toml");
        assert_eq!(BookmarkStore::load_from(&path), BookmarkStore::default());
        let mut store = BookmarkStore::default();
        store.toggle(Path::new("/docs/with \"quotes\".pdf"), 4, "Five");
        store.save_to(&path).unwrap();
        assert_eq!(BookmarkStore::load_from(&path), store);
        std::fs::write(&path, "not [valid").unwrap();
        assert_eq!(BookmarkStore::load_from(&path), BookmarkStore::default());
    }

    #[test]
    fn relocate_moves_bookmarks_and_drops_stale_target() {
        let mut store = BookmarkStore::default();
        let old = Path::new("/docs/old.pdf");
        let new = Path::new("/docs/new.pdf");
        let other = Path::new("/docs/other.pdf");
        store.toggle(old, 1, "Chapter 2");
        store.toggle(new, 5, "Stale");
        store.toggle(other, 0, "Other");

        assert!(store.relocate(old, new));
        assert!(store.get(old).is_empty());
        assert_eq!(store.get(new).len(), 1);
        assert_eq!(store.get(new)[0].page, 1);
        assert_eq!(store.get(new)[0].title, "Chapter 2");
        assert_eq!(store.get(other).len(), 1);
        assert!(!store.relocate(
            Path::new("/docs/missing.pdf"),
            Path::new("/docs/absent.pdf")
        ));
    }
}

#[cfg(test)]
#[test]
fn rename_persists_blank_and_custom_titles_without_adding_missing_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bookmarks.toml");
    let document = Path::new("/docs/book.pdf");
    let mut store = BookmarkStore::default();
    assert!(!store.rename(document, 4, "missing"));
    store.toggle(document, 4, "");
    assert!(store.rename(document, 4, "Field notes"));
    store.save_to(&path).unwrap();
    let mut reloaded = BookmarkStore::load_from(&path);
    assert_eq!(reloaded.get(document)[0].title, "Field notes");
    assert!(reloaded.rename(document, 4, ""));
    reloaded.save_to(&path).unwrap();
    assert_eq!(BookmarkStore::load_from(&path).get(document)[0].title, "");
}
