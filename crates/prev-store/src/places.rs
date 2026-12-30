//! Last reading places, ordered from most to least recently saved.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::paths;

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
    pub(crate) fn valid(self) -> bool {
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
    /// Keys only a later Cove knows, which stay in the file.
    #[serde(flatten)]
    keys: toml::Table,
    #[serde(default, rename = "document")]
    documents: Vec<Entry>,
    /// Places only a later Cove can read, which stay too.
    #[serde(skip)]
    odd: Vec<toml::Value>,
}

#[derive(Default)]
pub struct Places {
    path: Option<PathBuf>,
    cached: Option<Entries>,
    unsaved: Arc<Mutex<Vec<(PathBuf, Place)>>>,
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

    /// `None` for a file that is missing or damaged, which may be replaced.
    /// One that could not be read may hold every place, and is an error.
    fn read_disk(path: &Path) -> io::Result<Option<Entries>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(std::str::from_utf8(&bytes).ok().and_then(Self::parse)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn parse(text: &str) -> Option<Entries> {
        let mut catalog: toml::Table = toml::from_str(text).ok()?;
        let Some(value) = catalog.remove("document") else {
            return Some(Entries {
                keys: catalog,
                ..Entries::default()
            });
        };
        let toml::Value::Array(documents) = value else {
            return None;
        };
        let mut odd = Vec::new();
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
                match value.clone().try_into::<Entry>() {
                    Ok(entry) => entry.place.valid().then_some(entry),
                    Err(_) => {
                        odd.push(value);
                        None
                    }
                }
            })
            .collect::<Vec<_>>();
        let mut entries = Entries {
            keys: catalog,
            documents,
            odd,
        };
        entries.documents.truncate(LIMIT);
        entries.odd.truncate(LIMIT);
        Some(entries)
    }

    fn entries(&mut self) -> &mut Entries {
        // Read only once, including failures. A malformed file stays on disk
        // until the reader moves and saves a valid entry or clears Recents.
        self.cached.get_or_insert_with(|| {
            self.path
                .as_deref()
                .and_then(|path| Self::read_disk(path).ok().flatten())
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
        let unsaved = self.unsaved.clone();
        self.writer.push(move || {
            let mut unsaved = unsaved.lock().unwrap_or_else(PoisonError::into_inner);
            unsaved.extend(batch);
            let _lock = crate::catalog_lock(&path)?;
            // An empty file written by Clear is authoritative, even for a
            // second instance still showing older entries.
            let entries = match Self::read_disk(&path)? {
                Some(mut entries) => {
                    entries.merge(&unsaved);
                    entries
                }
                None => {
                    if let Ok(damaged) = std::fs::read(&path) {
                        crate::keep_unreadable(&path, &damaged)?;
                    }
                    fallback
                }
            };
            entries.write(&path)?;
            unsaved.clear();
            Ok(())
        })
    }

    pub fn drain(&mut self) -> io::Result<()> {
        self.writer.drain()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        if let Some(path) = self.path.clone() {
            paths::refuse_real_folder_in_tests(&path);
            let cleared = Arc::new(AtomicBool::new(false));
            let (done, unsaved) = (cleared.clone(), self.unsaved.clone());
            self.writer.push(move || {
                let _lock = crate::catalog_lock(&path)?;
                Entries::default().write(&path)?;
                match std::fs::remove_file(path.with_extension("unreadable.toml")) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
                unsaved
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
                done.store(true, Ordering::Release);
                Ok(())
            })?;
            let written = self.drain();
            if !cleared.load(Ordering::Acquire) {
                return written;
            }
        }
        self.cached = Some(Entries::default());
        Ok(())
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
        self.odd.retain(|odd| {
            let path = odd.get("path").and_then(toml::Value::as_str);
            !batch.iter().any(|(new, _)| new.to_str() == path)
        });
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Row<'a> {
            Known(&'a Entry),
            Odd(&'a toml::Value),
        }
        #[derive(Serialize)]
        struct File<'a> {
            #[serde(flatten)]
            keys: &'a toml::Table,
            document: Vec<Row<'a>>,
        }
        let known = self.documents.iter().map(Row::Known);
        let document = known.chain(self.odd.iter().map(Row::Odd)).collect();
        let keys = &self.keys;
        crate::write_toml(path, &File { keys, document })
    }
}

#[cfg(test)]
mod tests;
