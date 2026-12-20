//! A local, opt-in description of windows after a clean quit. This is not
//! recovery storage. There is deliberately no field for edits or credentials.
//! Consume a layout before using it, so a crash never replays it next time.

use crate::{atomic::FileIdentity, paths, places::Place};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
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
    #[serde(with = "Revision")]
    pub identity: FileIdentity,
}

// Use exactly the file revision that protects an ordinary save. Keep the
// serialization here, so other stores and public file formats are unaffected.
#[derive(Serialize, Deserialize)]
#[serde(remote = "FileIdentity", deny_unknown_fields)]
struct Revision {
    len: u64,
    dev: u64,
    ino: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    enabled: bool,
    windows: Vec<Window>,
}

impl Record {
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
        let Some(expected) = &self.expected else {
            return Ok(vec![]);
        };
        if expected.len > MAX_BYTES {
            return Err(invalid());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(0x0004 | 0x0100); // O_NONBLOCK | O_NOFOLLOW
        }
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || FileIdentity::from_metadata(&metadata) != *expected {
            return Err(invalid());
        }
        let mut text = String::new();
        file.take(MAX_BYTES + 1).read_to_string(&mut text)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        let record: Record = toml::from_str(&text).map_err(|_| invalid())?;
        if !record.valid() {
            return Err(invalid());
        }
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
        let parent = path.parent().ok_or_else(invalid)?;
        fs::create_dir_all(parent)?;
        let lock_path = path.with_extension("lock");
        identity(&lock_path)?;
        let mut options = private_options();
        let lock = options.create(true).truncate(false).open(&lock_path)?;
        let _lock = crate::try_store_lock(lock)?;
        if identity(path)? != self.expected {
            return Err(io::Error::other("the session changed in another instance"));
        }
        // The existing document writer intentionally uses document permissions.
        // Session paths must be private even in the temporary file, from creation.
        let temp = path.with_extension(format!("{}.pending", std::process::id()));
        let mut file = private_options().create_new(true).open(&temp)?;
        let result = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            let written = FileIdentity::from_metadata(&file.metadata()?);
            drop(file);
            if identity(path)? != self.expected {
                return Err(invalid());
            }
            fs::rename(&temp, path)?;
            self.expected = Some(written);
            if let Ok(folder) = File::open(parent) {
                let _ = folder.sync_all();
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).read(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        options.custom_flags(0x0004 | 0x0100);
    }
    options
}

fn identity(path: &Path) -> io::Result<Option<FileIdentity>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() {
        return Err(invalid());
    }
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 || metadata.nlink() != 1 {
            return Err(invalid());
        }
    }
    Ok(Some(FileIdentity::from_metadata(&metadata)))
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid private session")
}

#[cfg(test)]
mod tests;

#[cfg(feature = "public-updates")]
pub mod restart {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    pub fn prepare(root: &Path) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(root);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        let meta = root.symlink_metadata()?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn helper(path: &Path, bytes: &[u8]) -> io::Result<()> {
        crate::atomic::write_create_new(path, bytes)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
    }

    pub fn save(path: &Path, windows: Vec<Window>) -> io::Result<()> {
        Store::new(Some(path.to_owned())).write(true, windows)
    }

    pub fn read(path: &Path) -> io::Result<Vec<Window>> {
        let data = paths::read_regular(path, MAX_BYTES)?;
        let record: Record = toml::from_str(std::str::from_utf8(&data).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
        if !record.valid() {
            return Err(invalid());
        }
        Ok(record.windows)
    }

    pub fn restored(path: &Path) -> io::Result<()> {
        paths::refuse_real_folder_in_tests(path);
        fs::remove_file(path)
    }
}
