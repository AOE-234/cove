//! A local, opt-in description of windows after a clean quit. This is not
//! recovery storage. There is deliberately no field for edits or credentials.
//! Consume a layout before using it, so a crash never replays it next time.

use crate::{atomic::FileIdentity, paths, places::Place};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const VERSION: u8 = 1;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WINDOWS: usize = 64;
const MAX_FILES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub frame: Option<Frame>,
    pub active: usize,
    pub tabs: Vec<Tab>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub origin: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub files: Vec<Reference>,
    pub current: usize,
    pub view: View,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "kebab-case", deny_unknown_fields)]
pub enum View {
    Pdf {
        place: Option<Place>,
    },
    Markdown {
        y: f32,
        size: u8,
        full_width: bool,
        outline: bool,
    },
    Photos {
        zoomed: Option<[f32; 3]>,
        /// A surviving member of an explicit group is still a group.
        /// Do not rediscover skipped files by scanning its directory.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        listed_only: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub path: PathBuf,
    #[serde(with = "revision")]
    pub identity: FileIdentity,
}

// Use exactly the file revision that protects an ordinary save. Keep the
// serialization here, so other stores and public file formats are unaffected.
mod revision {
    use super::{Deserialize, FileIdentity, Serialize};
    use serde::{Deserializer, Serializer};

    #[derive(Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Revision {
        len: u64,
        dev: u64,
        ino: u64,
        mtime_sec: i64,
        mtime_nsec: i64,
        /// [`FileIdentity::mark`], in letters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
    }

    pub fn serialize<S: Serializer>(file: &FileIdentity, to: S) -> Result<S::Ok, S::Error> {
        Revision {
            len: file.len,
            dev: file.dev,
            ino: file.ino,
            mtime_sec: file.mtime_sec,
            mtime_nsec: file.mtime_nsec,
            mark: file.mark().map(|mark| format!("{mark:x}")),
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<FileIdentity, D::Error> {
        let kept = Revision::deserialize(from)?;
        let mark = kept
            .mark
            .and_then(|mark| u64::from_str_radix(&mark, 16).ok());
        Ok(FileIdentity {
            len: kept.len,
            dev: kept.dev,
            ino: kept.ino,
            mtime_sec: kept.mtime_sec,
            mtime_nsec: kept.mtime_nsec,
        }
        .marked(mark))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    enabled: bool,
    windows: Vec<Window>,
}

impl Record {
    fn read(path: &Path) -> io::Result<Self> {
        let data = paths::read_regular(path, MAX_BYTES)?;
        let text = std::str::from_utf8(&data).map_err(|_| invalid())?;
        let record: Self = toml::from_str(text).map_err(|_| invalid())?;
        record.valid().then_some(record).ok_or_else(invalid)
    }

    fn valid(&self) -> bool {
        self.version == VERSION
            && (self.enabled || self.windows.is_empty())
            && self.windows.len() <= MAX_WINDOWS
            && self.windows.iter().all(Window::valid)
            && self
                .windows
                .iter()
                .flat_map(|w| &w.tabs)
                .map(|t| t.files.len())
                .sum::<usize>()
                <= MAX_FILES
    }
}

impl Frame {
    fn valid(self) -> bool {
        self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && self
                .origin
                .is_none_or(|[x, y]| x.is_finite() && y.is_finite())
    }
}

impl Window {
    fn valid(&self) -> bool {
        self.active < self.tabs.len()
            && self.frame.is_none_or(Frame::valid)
            && self.tabs.iter().all(Tab::valid)
    }
}

impl Tab {
    fn valid(&self) -> bool {
        self.current < self.files.len()
            && self
                .files
                .iter()
                .all(|file| file.path.is_absolute() && file.path.to_str().is_some())
            && match self.view {
                View::Pdf { place } => {
                    self.files.len() == 1
                        && place.is_none_or(|p| {
                            p.x.is_finite()
                                && p.y.is_finite()
                                && p.zoom.is_finite()
                                && p.zoom > 0.0
                                && !p.sidebar_only
                        })
                }
                View::Markdown { y, size, .. } => {
                    self.files.len() == 1 && y.is_finite() && y >= 0.0 && (10..=40).contains(&size)
                }
                View::Photos { zoomed, .. } => zoomed.is_none_or(|[zoom, x, y]| {
                    zoom.is_finite() && zoom > 0.0 && x.is_finite() && y.is_finite()
                }),
            }
    }
}

/// Only the process that last read or wrote this revision may replace it.
/// The lock is held only for the short local transaction, never while a
/// document is opening or saving.
#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    expected: Option<FileIdentity>,
    enabled: bool,
}

impl Store {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    /// Geometry alone can be remembered even when document history is off.
    pub fn last_frame(&self) -> Option<Frame> {
        let path = self.path.as_ref()?.with_file_name("window.toml");
        paths::refuse_real_folder_in_tests(&path);
        let data = paths::read_regular(&path, 1024).ok()?;
        let frame: Frame = toml::from_str(std::str::from_utf8(&data).ok()?).ok()?;
        frame.valid().then_some(frame)
    }

    pub fn remember_frame(&self, frame: Frame) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if !frame.valid() {
            return Err(invalid());
        }
        let path = path.with_file_name("window.toml");
        paths::refuse_real_folder_in_tests(&path);
        fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
        let text = toml::to_string(&frame).map_err(|_| invalid())?;
        crate::atomic::write(&path, text.as_bytes())
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn begin(&mut self) -> io::Result<Vec<Window>> {
        self.enabled = false;
        let Some(path) = &self.path else {
            return Ok(vec![]);
        };
        paths::refuse_real_folder_in_tests(path);
        self.expected = identity(path)?;
        if self.expected.is_none() {
            return Ok(vec![]);
        }
        let record = Record::read(path)?;
        if !record.windows.is_empty() {
            self.set_enabled(true)?;
        }
        self.enabled = record.enabled;
        Ok(record.windows)
    }

    /// Both switch positions forget any previous references.
    pub fn set_enabled(&mut self, enabled: bool) -> io::Result<()> {
        self.write(enabled, vec![])?;
        self.enabled = enabled;
        Ok(())
    }

    pub fn finish(&mut self, windows: Vec<Window>) -> io::Result<()> {
        if self.enabled {
            self.write(true, windows)?;
        }
        Ok(())
    }

    fn write(&mut self, enabled: bool, windows: Vec<Window>) -> io::Result<()> {
        let path = self.path.as_deref().ok_or_else(invalid)?;
        paths::refuse_real_folder_in_tests(path);
        let record = Record {
            version: VERSION,
            enabled,
            windows,
        };
        if !record.valid() {
            return Err(invalid());
        }
        let text = toml::to_string(&record).map_err(|_| invalid())?;
        if text.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        fs::create_dir_all(path.parent().ok_or_else(invalid)?)?;
        let lock_path = path.with_extension("lock");
        identity(&lock_path)?;
        let mut options = own_options();
        let lock = options.create(true).truncate(false).open(&lock_path)?;
        let _lock = crate::try_store_lock(lock)?;
        if identity(path)? != self.expected {
            return Err(io::Error::other("the session changed in another instance"));
        }
        let temp = path.with_extension(format!("{}.pending", std::process::id()));
        let mut file = own_options().create_new(true).open(&temp)?;
        let result = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            let written = crate::atomic::written(&file)?;
            drop(file);
            if identity(path)? != self.expected {
                return Err(invalid());
            }
            crate::atomic::rename_over(&temp, path)?;
            self.expected = Some(written);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

/// For a file of Cove's own, never what a link in its place leads to.
fn own_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    paths::no_follow(options.write(true).read(true));
    options
}

fn identity(path: &Path) -> io::Result<Option<FileIdentity>> {
    match prev_windows::files::at(path) {
        // A second name would let another program see or change it.
        Ok((facts, seen)) if seen.is_file() && facts.links == 1 => {
            Ok(Some(FileIdentity::from_facts(facts)))
        }
        Ok(_) => Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid private session")
}

#[cfg(test)]
mod tests;

#[cfg(feature = "public-updates")]
pub mod restart {
    use super::*;

    pub fn prepare(root: &Path) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(root);
        fs::create_dir_all(root)?;
        if !root.symlink_metadata()?.is_dir() {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn save(path: &Path, windows: Vec<Window>) -> io::Result<()> {
        Store::new(Some(path.to_owned())).write(true, windows)
    }

    pub fn read(path: &Path) -> io::Result<Vec<Window>> {
        Record::read(path).map(|record| record.windows)
    }

    pub fn restored(path: &Path) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(path);
        fs::remove_file(path)
    }
}
