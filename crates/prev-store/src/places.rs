//! Last reading places, ordered from most to least recently saved.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

const LIMIT: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Continuous,
    SinglePage,
    TwoPages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SavedSidebar {
    Thumbnails,
    Contents,
    Bookmarks,
    Notes,
    Outline,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A measured percentage alone cannot say whether the next pane should refit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SavedFit {
    Width,
    Page,
    Fixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub page: usize,
    /// The viewport's top-left corner, in points relative to that page.
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<SavedFit>,
    #[serde(default)]
    pub layout: Layout,
    /// Remembered sidebar state for this exact file (`None` = closed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<SavedSidebar>,
    /// Older readers ignore new keys but reject unknown sidebar variants.
    #[serde(default, skip_serializing_if = "is_false")]
    pub filmstrip: bool,
    /// File-specific state (Markdown and pictures) never seeds PDF folder zoom.
    /// Keep the existing on-disk name for older catalogs.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sidebar_only: bool,
}

impl Place {
    fn valid(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.zoom.is_finite() && self.zoom > 0.0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    path: PathBuf,
    place: Place,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Entries {
    #[serde(default, rename = "document")]
    documents: Vec<Entry>,
}

#[derive(Default)]
pub struct Places {
    path: Option<PathBuf>,
    cached: Option<Entries>,
    writer: crate::catalog::Writer,
}

impl Places {
    pub fn default_path() -> Option<PathBuf> {
        paths::data_dir().map(|directory| directory.join("places.toml"))
    }

    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    pub fn enabled(&self) -> bool {
        self.path.is_some()
    }

    fn read_disk(path: &Path) -> Option<Entries> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut catalog: toml::Table = toml::from_str(&text).ok()?;
        let Some(value) = catalog.remove("document") else {
            return Some(Entries::default());
        };
        let toml::Value::Array(documents) = value else {
            return None;
        };
        let documents = documents
            .into_iter()
            .filter_map(|mut value| {
                // The first local filmstrip build used a sidebar variant.
                if let Some(place) = value.get_mut("place").and_then(toml::Value::as_table_mut)
                    && place.get("sidebar").and_then(toml::Value::as_str) == Some("filmstrip")
                {
                    place.remove("sidebar");
                    place.insert("filmstrip".into(), true.into());
                }
                value.try_into::<Entry>().ok()
            })
            .filter(|entry| entry.place.valid())
            .take(LIMIT)
            .collect();
        Some(Entries { documents })
    }

    fn entries(&mut self) -> &mut Entries {
        // Read only once, including failures. A malformed file stays on disk
        // until the reader moves and saves a valid entry or clears Recents.
        self.cached.get_or_insert_with(|| {
            self.path
                .as_deref()
                .and_then(Self::read_disk)
                .unwrap_or_default()
        })
    }

    pub fn get(&mut self, path: &Path) -> Option<Place> {
        self.entries()
            .documents
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| entry.place)
    }

    /// Returns the exact saved reading place for `path`, or when `path` has not
    /// been read before, inherits the zoom and layout from the most recently
    /// saved document in the same folder (starting cleanly at page 1, top-left).
    pub fn get_or_folder_zoom(&mut self, path: &Path) -> Option<Place> {
        if let Some(exact) = self.get(path) {
            return Some(exact);
        }
        let folder = path.parent()?;
        if folder.as_os_str().is_empty() {
            return None;
        }
        self.entries()
            .documents
            .iter()
            .find(|entry| {
                entry.path.parent() == Some(folder)
                    && !entry.place.sidebar_only
                    && entry.place.sidebar != Some(SavedSidebar::Outline)
            })
            .map(|entry| Place {
                page: 0,
                x: 0.0,
                y: 0.0,
                zoom: entry.place.zoom,
                fit: entry.place.fit,
                layout: entry.place.layout,
                // Brand-new files inherit folder zoom/layout only — never force the sidebar open.
                sidebar: None,
                filmstrip: false,
                sidebar_only: false,
            })
    }

    pub fn remember(&mut self, path: &Path, place: Place) -> io::Result<()> {
        self.queue(vec![(path.to_owned(), place)])?;
        self.drain()
    }

    pub fn queue(&mut self, mut batch: Vec<(PathBuf, Place)>) -> io::Result<()> {
        batch.retain(|(path, place)| place.valid() && Some(path) != self.path.as_ref());
        if batch.is_empty() {
            return Ok(());
        }
        let path = self.path.clone();
        if let Some(path) = &path {
            paths::refuse_real_folder_in_tests(path);
        }
        let cached = self.entries();
        cached.merge(&batch);
        let Some(path) = path else { return Ok(()) };
        let fallback = cached.clone();
        self.writer.push(move || {
            let _lock = crate::catalog_lock(&path)?;
            // An empty file written by Clear is authoritative, even for a
            // second instance still showing older entries.
            let Some(mut entries) = Self::read_disk(&path) else {
                return fallback.write(&path);
            };
            entries.merge(&batch);
            entries.write(&path)
        })
    }

    pub fn drain(&mut self) -> io::Result<()> {
        self.writer.drain()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        if let Some(path) = self.path.clone() {
            paths::refuse_real_folder_in_tests(&path);
            self.writer.push(move || {
                let _lock = crate::catalog_lock(&path)?;
                Entries::default().write(&path)
            })?;
        }
        self.cached = Some(Entries::default());
        self.drain()
    }
}

impl Entries {
    fn merge(&mut self, batch: &[(PathBuf, Place)]) {
        let mut seen = std::collections::HashSet::new();
        let new = batch.iter().rev().map(|(path, place)| Entry {
            path: path.clone(),
            place: *place,
        });
        self.documents = new
            .chain(self.documents.drain(..))
            .filter(|e| seen.insert(e.path.clone()))
            .take(LIMIT)
            .collect();
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = toml::to_string(self).map_err(io::Error::other)?;
        atomic::write(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_write_per_close_batch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut store = Places::new(Some(path.clone()));
        store
            .queue(vec![
                ("a".into(), place(1)),
                ("b".into(), place(2)),
                ("a".into(), place(3)),
            ])
            .unwrap();
        assert_eq!(store.get(Path::new("a")), Some(place(3)));
        store.drain().unwrap();
        assert_eq!(crate::writes(&path), 1);
        let mut reopened = Places::new(Some(path));
        assert_eq!(reopened.get(Path::new("b")), Some(place(2)));
        assert_eq!(reopened.get(Path::new("a")), Some(place(3)));
    }
    #[test]
    fn busy_places_stay_current_until_the_other_writer_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let lock = std::fs::File::create(path.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        let mut store = Places::new(Some(path.clone()));
        let a = Path::new("a");
        store.queue(vec![(a.into(), place(1))]).unwrap();
        assert_eq!(store.get(a), Some(place(1)));
        assert!(!path.exists());
        lock.unlock().unwrap();
        store.clear().unwrap();
        store.queue(vec![("b".into(), place(2))]).unwrap();
        store.drain().unwrap();
        let mut reopened = Places::new(Some(path));
        assert_eq!(reopened.get(a), None);
        assert_eq!(reopened.get(Path::new("b")), Some(place(2)));
    }
    fn place(page: usize) -> Place {
        Place {
            page,
            x: -1.25,
            y: 123.5,
            zoom: 1.25,
            fit: None,
            layout: Layout::TwoPages,
            sidebar: None,
            filmstrip: false,
            sidebar_only: false,
        }
    }

    #[test]
    fn filmstrip_keeps_the_catalog_readable_by_cove_0_14_26() {
        #[derive(Deserialize, Debug, PartialEq)]
        #[serde(rename_all = "kebab-case")]
        enum OldSidebar {
            Thumbnails,
            Contents,
            Bookmarks,
            Notes,
            Outline,
        }
        #[derive(Deserialize)]
        struct OldPlace {
            page: usize,
            sidebar: Option<OldSidebar>,
        }
        #[derive(Deserialize)]
        struct OldEntry {
            path: PathBuf,
            place: OldPlace,
        }
        #[derive(Deserialize)]
        struct OldCatalog {
            document: Vec<OldEntry>,
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut places = Places::new(Some(path.clone()));
        let pdf = Path::new("grade.pdf");
        let picture = Path::new("diagram.svg");
        let mut grade = place(9);
        grade.sidebar = Some(SavedSidebar::Notes);
        let mut photo = place(0);
        photo.sidebar_only = true;
        photo.filmstrip = true;
        places.remember(pdf, grade).unwrap();
        places.remember(picture, photo).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let old: OldCatalog = toml::from_str(&text).unwrap();
        let [first, second] = &old.document[..] else {
            panic!("lost a place")
        };
        assert_eq!(first.path, picture);
        assert_eq!(first.place.sidebar, None);
        assert_eq!(second.path, pdf);
        assert_eq!(second.place.page, 9);
        assert_eq!(second.place.sidebar, Some(OldSidebar::Notes));
        assert!(text.contains("filmstrip = true"));
        assert!(!text.contains("filmstrip = false"));
        assert_eq!(Places::new(Some(path.clone())).get(picture), Some(photo));

        let preview = text.replace("filmstrip = true", r#"sidebar = "filmstrip""#);
        std::fs::write(&path, preview).unwrap();
        assert_eq!(Places::new(Some(path)).get(picture), Some(photo));
    }

    #[test]
    fn a_future_sidebar_does_not_erase_neighboring_places() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut places = Places::new(Some(path.clone()));
        let mut middle = place(2);
        middle.sidebar = Some(SavedSidebar::Bookmarks);
        places.remember(Path::new("a.pdf"), place(1)).unwrap();
        places.remember(Path::new("b.pdf"), middle).unwrap();
        places.remember(Path::new("c.pdf"), place(3)).unwrap();
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("bookmarks", "future_panel");
        std::fs::write(&path, text).unwrap();

        let mut reopened = Places::new(Some(path.clone()));
        assert_eq!(reopened.get(Path::new("a.pdf")), Some(place(1)));
        assert_eq!(reopened.get(Path::new("c.pdf")), Some(place(3)));
        reopened.remember(Path::new("d.pdf"), place(4)).unwrap();
        let mut saved = Places::new(Some(path));
        assert_eq!(saved.get(Path::new("a.pdf")), Some(place(1)));
        assert_eq!(saved.get(Path::new("c.pdf")), Some(place(3)));
    }

    #[test]
    fn only_the_500_most_recent_places_survive_and_updates_refresh_recency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut places = Places::new(Some(path.clone()));
        for page in 0..501 {
            let name = PathBuf::from(format!("{page}.pdf"));
            let entries = &mut places.entries().documents;
            if page < 499 {
                entries.push(Entry {
                    path: name,
                    place: place(page),
                });
            } else {
                places.remember(&name, place(page)).unwrap();
            }
        }
        let mut reopened = Places::new(Some(path));
        assert_eq!(reopened.entries().documents.len(), 500);
        assert_eq!(reopened.get(Path::new("499.pdf")), Some(place(499)));
        assert_eq!(reopened.get(Path::new("500.pdf")), Some(place(500)));
        assert_eq!(reopened.get(Path::new("498.pdf")), None);
        reopened.remember(Path::new("0.pdf"), place(10)).unwrap();
        assert_eq!(reopened.entries().documents[0].path, Path::new("0.pdf"));
        assert_eq!(reopened.get(Path::new("0.pdf")), Some(place(10)));
        assert_eq!(reopened.entries().documents.len(), 500);
    }

    #[test]
    fn malformed_storage_is_cached_as_empty_until_a_valid_write_or_clear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let pdf = Path::new("reading.pdf");
        let malformed = "[[document]\nthis is not TOML";
        std::fs::write(&path, malformed).unwrap();
        let mut places = Places::new(Some(path.clone()));
        assert_eq!(places.get(pdf), None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);

        let mut other = Places::new(Some(path.clone()));
        other.remember(pdf, place(2)).unwrap();
        for _ in 0..100 {
            assert_eq!(places.get(pdf), None, "a subsequent open re-read the store");
        }
        places.remember(pdf, place(3)).unwrap();
        assert_eq!(Places::new(Some(path.clone())).get(pdf), Some(place(3)));

        std::fs::write(&path, malformed).unwrap();
        let mut places = Places::new(Some(path.clone()));
        places.clear().unwrap();
        assert!(
            toml::from_str::<Entries>(&std::fs::read_to_string(&path).unwrap())
                .unwrap()
                .documents
                .is_empty()
        );
    }

    #[test]
    fn separate_stores_preserve_each_others_unrelated_documents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut seed = Places::new(Some(path.clone()));
        seed.remember(Path::new("seed.pdf"), place(1)).unwrap();

        let mut first = Places::new(Some(path.clone()));
        let mut second = Places::new(Some(path.clone()));
        assert_eq!(first.get(Path::new("seed.pdf")), Some(place(1)));
        assert_eq!(second.get(Path::new("seed.pdf")), Some(place(1)));

        first.remember(Path::new("first.pdf"), place(4)).unwrap();
        second.remember(Path::new("second.pdf"), place(7)).unwrap();

        let mut reopened = Places::new(Some(path));
        assert_eq!(reopened.get(Path::new("first.pdf")), Some(place(4)));
        assert_eq!(reopened.get(Path::new("second.pdf")), Some(place(7)));
        assert_eq!(reopened.get(Path::new("seed.pdf")), Some(place(1)));
    }

    #[test]
    fn stale_writer_does_not_restore_cleared_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.toml");
        let mut first = Places::new(Some(path.clone()));
        let mut second = Places::new(Some(path.clone()));

        first.remember(Path::new("old.pdf"), place(3)).unwrap();
        second.clear().unwrap();
        assert_eq!(
            Places::new(Some(path.clone())).get(Path::new("old.pdf")),
            None
        );

        first.remember(Path::new("new.pdf"), place(6)).unwrap();
        let mut reopened = Places::new(Some(path));
        assert_eq!(reopened.get(Path::new("old.pdf")), None);
        assert_eq!(reopened.get(Path::new("new.pdf")), Some(place(6)));
    }

    #[test]
    fn unread_sibling_in_same_folder_inherits_latest_folder_zoom_and_layout() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("places.toml");
        let mut places = Places::new(Some(store.clone()));

        let reading_a = PathBuf::from("/course/week3/student-a.pdf");
        let reading_b = PathBuf::from("/course/week3/student-b.pdf");
        let other_folder = PathBuf::from("/course/week4/student-c.pdf");

        let saved_a = Place {
            page: 4,
            x: 18.0,
            y: 220.0,
            zoom: 1.45,
            fit: None,
            layout: Layout::Continuous,
            sidebar: Some(SavedSidebar::Contents),
            filmstrip: false,
            sidebar_only: false,
        };
        places.remember(&reading_a, saved_a).unwrap();

        assert_eq!(places.get_or_folder_zoom(&reading_a), Some(saved_a));
        assert_eq!(
            places.get_or_folder_zoom(&reading_b),
            Some(Place {
                page: 0,
                x: 0.0,
                y: 0.0,
                zoom: 1.45,
                fit: None,
                layout: Layout::Continuous,
                sidebar: None,
                filmstrip: false,
                sidebar_only: false,
            })
        );
        assert_eq!(places.get_or_folder_zoom(&other_folder), None);
        assert_eq!(places.get(&reading_b), None);
    }

    #[test]
    fn markdown_outline_in_same_folder_never_overwrites_pdf_folder_zoom() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("places.toml");
        let mut places = Places::new(Some(store.clone()));

        let pdf_a = PathBuf::from("/course/week3/lecture-1.pdf");
        let notes = PathBuf::from("/course/week3/notes.md");
        let pdf_b = PathBuf::from("/course/week3/lecture-2.pdf");

        places
            .remember(
                &pdf_a,
                Place {
                    page: 2,
                    x: 0.0,
                    y: 40.0,
                    zoom: 1.5,
                    fit: None,
                    layout: Layout::TwoPages,
                    sidebar: None,
                    filmstrip: false,
                    sidebar_only: false,
                },
            )
            .unwrap();
        // Opening and later closing a Markdown outline in the same folder saves
        // sidebar-only state and must not reset the folder's 150% PDF zoom.
        places
            .remember(
                &notes,
                Place {
                    page: 0,
                    x: 0.0,
                    y: 0.0,
                    zoom: 1.0,
                    fit: None,
                    layout: Layout::Continuous,
                    sidebar: Some(SavedSidebar::Outline),
                    filmstrip: false,
                    sidebar_only: true,
                },
            )
            .unwrap();
        let mut reloaded = Places::new(Some(store.clone()));
        assert_eq!(
            reloaded.get(&notes).and_then(|p| p.sidebar),
            Some(SavedSidebar::Outline)
        );
        let inherited = reloaded.get_or_folder_zoom(&pdf_b).unwrap();
        assert_eq!(inherited.zoom, 1.5);
        assert_eq!(inherited.layout, Layout::TwoPages);
        assert_eq!(inherited.sidebar, None);

        // Even after closing the Markdown outline (sidebar: None), sidebar_only keeps PDF zoom intact.
        reloaded
            .remember(
                &notes,
                Place {
                    page: 0,
                    x: 0.0,
                    y: 0.0,
                    zoom: 1.0,
                    fit: None,
                    layout: Layout::Continuous,
                    sidebar: None,
                    filmstrip: false,
                    sidebar_only: true,
                },
            )
            .unwrap();
        let mut reloaded2 = Places::new(Some(store));
        assert_eq!(reloaded2.get(&notes).and_then(|p| p.sidebar), None);
        let inherited2 = reloaded2.get_or_folder_zoom(&pdf_b).unwrap();
        assert_eq!(inherited2.zoom, 1.5);
        assert_eq!(inherited2.layout, Layout::TwoPages);
    }
}
