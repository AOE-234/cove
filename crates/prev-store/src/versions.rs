//! Saved versions of documents, for "Revert To". Each document gets a
//! folder in the version history folder the settings name
//! (`versions` in Cove's own folder by default), named by a hash of its
//! path, holding copies of earlier contents and an index.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::atomic::{self, FileIdentity};
use crate::paths;

mod original;

const INDEX: &str = "index.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// File name inside the document's version folder.
    #[serde(deserialize_with = "crate::plain_name")]
    pub file: String,
    /// Seconds since the Unix epoch.
    pub saved_at: u64,
    pub size: u64,
    /// Which file these contents came from: a new number each time another
    /// file is found at the document's path.
    #[serde(default)]
    line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Index {
    path: PathBuf,
    /// The file the newest versions belong to, as Cove last kept or wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holder: Option<String>,
    #[serde(default, rename = "version")]
    versions: Vec<Version>,
}

#[derive(Deserialize, Serialize)]
struct PendingCleanup {
    document: PathBuf,
    previous_paths: Vec<PathBuf>,
    /// Earlier names of the document whose versions have yet to follow it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unmoved_paths: Vec<PathBuf>,
}

impl Index {
    /// Whether the file now at the path is the one the newest versions came
    /// from. Any other program's write makes that unknown, so it is not.
    fn holds(&self, found: &FileIdentity) -> bool {
        match (&self.holder, self.versions.last()) {
            (Some(holder), _) => same_file(holder, &mark(found)),
            // Indexes from before the file was recorded: Cove wrote it in the
            // same moment as it kept its last version.
            (None, Some(last)) => u64::try_from(found.mtime_sec).is_ok_and(|wrote| {
                (last.saved_at..last.saved_at.saturating_add(2)).contains(&wrote)
            }),
            (None, None) => false,
        }
    }
}

/// Text, since some drives number files beyond what TOML's numbers hold.
fn mark(file: &FileIdentity) -> String {
    let FileIdentity {
        len,
        dev,
        ino,
        mtime_sec,
        mtime_nsec,
    } = file;
    format!("{dev}:{ino} {len} {mtime_sec}.{mtime_nsec}")
}

const UNKNOWN: &str = "unknown";

/// macOS can renumber a drive on restart.
fn same_file(kept: &str, found: &str) -> bool {
    let on_drive = |mark: &'_ str| mark.split_once(':').map(|(_, file)| file.to_owned());
    on_drive(kept).is_some_and(|kept| Some(kept) == on_drive(found))
}

pub struct VersionStore {
    root: PathBuf,
}

/// FNV-1a: stable across Rust releases, unlike the standard hasher.
fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The bytes of a path, for naming its version folder.
fn path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

impl VersionStore {
    pub fn new(root: PathBuf) -> Self {
        paths::refuse_real_folder_in_tests(&root);
        Self { root }
    }

    pub fn default_location() -> Option<Self> {
        paths::locations().map(|locations| Self::new(locations.versions))
    }

    // Lock the stable directory, since a rewrite replaces the index inode
    // and a rename can move the entire document folder.
    fn lock(&self) -> io::Result<crate::StoreLock> {
        std::fs::create_dir_all(&self.root)?;
        let root = std::fs::File::open(&self.root)?;
        root.lock()?;
        Ok(crate::StoreLock(root))
    }

    fn folder(&self, document: &Path) -> PathBuf {
        self.root
            .join(format!("{:016x}", stable_hash(&path_bytes(document))))
    }

    fn read_index(folder: &Path) -> Option<Index> {
        std::fs::read_to_string(folder.join(INDEX))
            .ok()
            .and_then(|text| toml::from_str::<Index>(&text).ok())
    }

    fn load_index(&self, document: &Path) -> Index {
        let index = Self::read_index(&self.folder(document)).filter(|index| index.path == document);
        index.unwrap_or_else(|| Index {
            path: document.to_path_buf(),
            ..Index::default()
        })
    }

    /// Whether there is a list beside kept copies that could not be read, or
    /// that names another document. A list that is not there is an empty one.
    fn unread(&self, document: &Path) -> io::Result<bool> {
        let folder = self.folder(document);
        let read = || Self::read_index(&folder).is_some_and(|index| index.path == document);
        // Once more, as trouble with a drive can pass.
        Ok(!read() && folder.join(INDEX).try_exists()? && !read())
    }

    /// Keeps such a list beside the new one, which would take its name.
    fn set_unread_aside(&self, document: &Path) -> io::Result<()> {
        if !self.unread(document)? {
            return Ok(());
        }
        let folder = self.folder(document);
        std::fs::rename(folder.join(INDEX), Self::aside_in(&folder))
    }

    fn aside_in(folder: &Path) -> PathBuf {
        let free = (now()..)
            .map(|seconds| folder.join(format!("index-unreadable-{seconds}.toml")))
            .find(|aside| !aside.exists());
        free.expect("a free name")
    }

    fn save_index(&self, document: &Path, index: &Index) -> io::Result<()> {
        let text = toml::to_string(index).map_err(io::Error::other)?;
        atomic::write(&self.folder(document).join(INDEX), text.as_bytes())
    }

    /// Versions of `document`, newest first.
    pub fn list(&self, document: &Path) -> Vec<Version> {
        let mut versions = self.load_index(document).versions;
        versions.reverse();
        versions
    }

    pub fn contents(&self, document: &Path, version: &Version) -> io::Result<Vec<u8>> {
        std::fs::read(self.folder(document).join(&version.file))
    }

    /// The versions that came from the very file now at `document`, newest
    /// first. None while copies a redaction should have deleted remain.
    pub fn offered(&self, document: &Path) -> Vec<Version> {
        let late = self
            .pending(document)
            .is_ok_and(|pending| !pending.unmoved_paths.is_empty());
        if late && let Ok(_lock) = self.lock() {
            let _ = self.move_late(document);
        }
        self.offered_now(document)
    }

    fn offered_now(&self, document: &Path) -> Vec<Version> {
        let cleared = self
            .pending(document)
            .is_ok_and(|pending| pending.previous_paths.is_empty());
        let index = self.load_index(document);
        if !cleared || !FileIdentity::of_path(document).is_ok_and(|found| index.holds(&found)) {
            return Vec::new();
        }
        let line = index.versions.last().map(|version| version.line);
        let mut versions = index.versions;
        versions.retain(|version| Some(version.line) == line);
        versions.reverse();
        versions
    }

    /// The contents of a version still offered for `document`, whole.
    pub fn offered_contents(&self, document: &Path, version: &Version) -> io::Result<Vec<u8>> {
        let _lock = self.lock()?;
        if !self.offered_now(document).contains(version) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "this version is no longer kept for this file",
            ));
        }
        let contents = self.contents(document, version)?;
        if contents.len() as u64 != version.size {
            return Err(io::Error::other("the kept version is incomplete"));
        }
        Ok(contents)
    }

    /// Records that Cove itself replaced `before` with `after` at `document`,
    /// so its versions still belong to the file there.
    pub fn wrote(
        &self,
        document: &Path,
        before: &FileIdentity,
        after: &FileIdentity,
    ) -> io::Result<()> {
        if !self.folder(document).exists() {
            return Ok(());
        }
        let _lock = self.lock()?;
        let mut index = self.load_index(document);
        if !index.versions.is_empty() && index.holds(before) {
            index.holder = Some(mark(after));
            self.save_index(document, &index)?;
        }
        Ok(())
    }

    /// Stores the document's contents as a new version.
    pub fn keep(&self, document: &Path) -> io::Result<Version> {
        self.keep_open(document, std::fs::File::open(document)?)
    }

    fn keep_open(&self, document: &Path, file: std::fs::File) -> io::Result<Version> {
        // From the open file, so the record names the very bytes kept.
        let opened = FileIdentity::from_metadata(&file.metadata()?);
        let found = opened.require_at(document).is_ok().then(|| opened.clone());
        let _lock = self.lock()?;
        let _ = self.move_late(document);
        let folder = self.folder(document);
        std::fs::create_dir_all(&folder)?;
        self.set_unread_aside(document)?;
        let mut index = self.load_index(document);
        let saved_at = now();
        let extension = document
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_default();
        let mut sequence = index.versions.len();
        let name = loop {
            let candidate = format!("{saved_at}-{sequence}{extension}");
            if !folder.join(&candidate).exists() {
                break candidate;
            }
            sequence += 1;
        };
        let size = original::copy(file, &folder.join(&name), &opened)?;
        let line = index.versions.last().map_or(0, |last| last.line);
        let same = found.as_ref().is_some_and(|found| index.holds(found));
        let version = Version {
            file: name,
            saved_at,
            size,
            line: line + u32::from(!same),
        };
        index.versions.push(version.clone());
        index.holder = Some(found.as_ref().map_or_else(|| UNKNOWN.to_owned(), mark));
        // A copy no list names could not be offered or found again.
        let kept = folder.join(&version.file);
        let copied = FileIdentity::of_path(&kept);
        if let Err(error) = self.save_index(document, &index) {
            let _ = copied.and_then(|copied| atomic::take_back(&kept, &copied));
            return Err(error);
        }
        Ok(version)
    }

    // State is separate from the version root, which may be read-only or on
    // an unavailable drive while the user renames the actual document.
    fn cleanup_ledger(&self, document: &Path) -> io::Result<PathBuf> {
        let state = paths::state_dir()
            .ok_or_else(|| io::Error::other("the app state folder is unavailable"))?;
        Ok(state
            .join("pending-version-cleanup")
            .join(format!("{:016x}", stable_hash(&path_bytes(&self.root))))
            .join(format!("{:016x}.toml", stable_hash(&path_bytes(document)))))
    }

    /// Held while records are read and changed, always after the store's own.
    fn lock_records(&self, document: &Path) -> io::Result<crate::StoreLock> {
        let ledger = self.cleanup_ledger(document)?;
        paths::refuse_real_folder_in_tests(&ledger);
        let folder = ledger.parent().expect("a record is in a folder");
        std::fs::create_dir_all(folder)?;
        let folder = std::fs::File::open(folder)?;
        folder.lock()?;
        Ok(crate::StoreLock(folder))
    }

    /// Earlier paths whose versions may still exist after a rename.
    pub fn pending_cleanup(&self, document: &Path) -> io::Result<Vec<PathBuf>> {
        let pending = self.pending(document)?;
        Ok([pending.previous_paths, pending.unmoved_paths].concat())
    }

    fn pending(&self, document: &Path) -> io::Result<PendingCleanup> {
        let ledger = self.cleanup_ledger(document)?;
        let entry: PendingCleanup = match std::fs::read_to_string(ledger) {
            Ok(text) => toml::from_str(&text).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => PendingCleanup {
                document: document.to_path_buf(),
                previous_paths: Vec::new(),
                unmoved_paths: Vec::new(),
            },
            Err(error) => return Err(error),
        };
        if entry.document != document {
            return Err(io::Error::other(
                "the cleanup record names another document",
            ));
        }
        Ok(entry)
    }

    /// Atomically records the unresolved paths, or removes the cleared entry.
    pub fn set_pending_cleanup(
        &self,
        document: &Path,
        previous_paths: &[PathBuf],
    ) -> io::Result<()> {
        let _records = self.lock_records(document)?;
        self.set_pending(&PendingCleanup {
            document: document.to_path_buf(),
            previous_paths: previous_paths.to_vec(),
            unmoved_paths: Vec::new(),
        })
    }

    fn set_pending(&self, entry: &PendingCleanup) -> io::Result<()> {
        let ledger = self.cleanup_ledger(&entry.document)?;
        paths::refuse_real_folder_in_tests(&ledger);
        if entry.previous_paths.is_empty() && entry.unmoved_paths.is_empty() {
            return match std::fs::remove_file(ledger) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        crate::write_toml(&ledger, entry)
    }

    /// Moves every version of `old_path` to `new_path` after a rename,
    /// leaving nothing under `old_path` and clearing any stale leftover at
    /// `new_path` so unrelated documents never merge. What cannot move now
    /// is put on record, and follows when the versions are next used. A store
    /// busy with a large copy is no error, only a late move.
    pub fn relocate(&self, old_path: &Path, new_path: &Path) -> io::Result<()> {
        if old_path == new_path {
            return Ok(());
        }
        let held = self.lock_within(Duration::from_millis(250));
        let _records = self.lock_records(new_path)?;
        let pending = self.pending(old_path);
        // Given back its earlier name, which its versions never left.
        let missing = |path| matches!(self.folder(path).try_exists(), Ok(false));
        let back = missing(old_path)
            && pending
                .as_ref()
                .is_ok_and(|pending| pending.unmoved_paths.iter().any(|path| path == new_path));
        let unread = self.unread(new_path).unwrap_or(true);
        let moved = held.and_then(|_lock| {
            if back {
                Ok(())
            } else {
                self.move_locked(old_path, new_path)
            }
        });
        let mut pending = pending?;
        let known = !pending.previous_paths.is_empty() || !pending.unmoved_paths.is_empty();
        pending
            .unmoved_paths
            .retain(|path| path != old_path && !(back && path == new_path));
        if moved.is_err() {
            pending.unmoved_paths.push(old_path.to_path_buf());
        }
        // Copies a redaction could not delete stay on record, whichever file
        // they came from. The other late versions there are another file's.
        let listed = Self::read_index(&self.folder(new_path)).is_some();
        let cleared = moved.is_ok() && !unread && !back && (listed || missing(new_path));
        for path in self.pending(new_path)?.previous_paths {
            if !(cleared && path == new_path) && !pending.previous_paths.contains(&path) {
                pending.previous_paths.push(path);
            }
        }
        pending.document = new_path.to_path_buf();
        self.set_pending(&pending)?;
        if known {
            pending = PendingCleanup {
                document: old_path.to_path_buf(),
                previous_paths: Vec::new(),
                unmoved_paths: Vec::new(),
            };
            self.set_pending(&pending)?;
        }
        match moved {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(()),
            moved => moved,
        }
    }

    fn lock_within(&self, wait: Duration) -> io::Result<crate::StoreLock> {
        std::fs::create_dir_all(&self.root)?;
        crate::lock_file_within(std::fs::File::open(&self.root)?, wait)
    }

    /// Tries again to bring the versions left under earlier names, unless
    /// `document` has kept versions of its own since, which stay instead.
    fn move_late(&self, document: &Path) -> io::Result<()> {
        if self.pending(document)?.unmoved_paths.is_empty() {
            return Ok(());
        }
        let _records = self.lock_records(document)?;
        let mut pending = self.pending(document)?;
        if pending.unmoved_paths.is_empty() || !pending.previous_paths.is_empty() {
            return Ok(());
        }
        // Copies whose list cannot be read now would be deleted by the move.
        if self.unread(document)? {
            return Ok(());
        }
        let own = self.load_index(document);
        if FileIdentity::of_path(document).is_ok_and(|found| own.holds(&found)) {
            return Ok(());
        }
        // The last name first, as the newest versions are there.
        while let Some(old_path) = pending.unmoved_paths.last() {
            self.move_locked(old_path, document)?;
            pending.unmoved_paths.pop();
            self.set_pending(&pending)?;
            if !self.load_index(document).versions.is_empty() {
                break;
            }
        }
        Ok(())
    }

    fn move_locked(&self, old_path: &Path, new_path: &Path) -> io::Result<()> {
        let old_folder = self.folder(old_path);
        let new_folder = self.folder(new_path);
        let Some(mut index) = Self::read_index(&old_folder) else {
            // A failed index write can leave unlisted copies. Only a missing
            // folder lets the caller forget this path at redaction time.
            if old_folder.try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing or unreadable version index",
                ));
            }
            match Self::read_index(&new_folder) {
                Some(index) if index.path == new_path => self.forget_locked(new_path, &[])?,
                // An earlier try moved the folder, but not the name in it.
                Some(mut index) if index.path == old_path => {
                    index.path = new_path.to_path_buf();
                    self.save_index(new_path, &index)?;
                }
                _ => {}
            }
            return Ok(());
        };
        if index.path != old_path {
            return Err(io::Error::other(
                "the version index still names an earlier document path",
            ));
        }
        if index.versions.is_empty() {
            self.forget_locked(old_path, &[])?;
            if Self::read_index(&new_folder).is_some_and(|index| index.path == new_path) {
                self.forget_locked(new_path, &[])?;
            }
            return Ok(());
        }
        index.path = new_path.to_path_buf();
        if old_folder == new_folder {
            return self.save_index(new_path, &index);
        }
        if self.unread(new_path)? {
            // Copies without a list that can be read come along, unlisted. The
            // list goes last: until then another try knows of all the others.
            for entry in std::fs::read_dir(&new_folder)? {
                let entry = entry?;
                let name = entry.file_name();
                if name == INDEX {
                    continue;
                }
                let mut beside = old_folder.join(&name);
                let mut other = 0;
                while beside.try_exists()? {
                    other += 1;
                    beside = old_folder.join(format!("{other}-{}", name.to_string_lossy()));
                }
                std::fs::rename(entry.path(), beside)?;
            }
            std::fs::rename(new_folder.join(INDEX), Self::aside_in(&old_folder))?;
        }
        if new_folder.exists() {
            std::fs::remove_dir_all(&new_folder)?;
        }
        std::fs::create_dir_all(&self.root)?;
        std::fs::rename(&old_folder, &new_folder)?;
        self.save_index(new_path, &index)
    }

    /// Deletes every version of `document`, for content that must not
    /// survive anywhere, such as redacted text.
    pub fn forget(&self, document: &Path) -> io::Result<()> {
        self.forget_after_rename(document, &[])
    }

    /// A failed relocation can move the folder before updating its index.
    /// For cleanup, accept an index that still names a known earlier path.
    pub fn forget_after_rename(
        &self,
        document: &Path,
        previous_paths: &[PathBuf],
    ) -> io::Result<()> {
        let _lock = self.lock()?;
        self.forget_locked(document, previous_paths)
    }

    fn forget_locked(&self, document: &Path, previous_paths: &[PathBuf]) -> io::Result<()> {
        let folder = self.folder(document);
        let index = match std::fs::read_to_string(folder.join(INDEX)) {
            Ok(text) => Some(toml::from_str::<Index>(&text).map_err(io::Error::other)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if index
            .as_ref()
            .is_some_and(|index| index.path != document && !previous_paths.contains(&index.path))
        {
            return Err(io::Error::other("the version index names another document"));
        }
        // Include unindexed backups left by a failed index update as well.
        match std::fs::remove_dir_all(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    /// Deletes versions older than `max_age`, then the oldest ones until all
    /// documents together use at most `max_bytes`.
    pub fn prune(&self, max_age: Duration, max_bytes: u64) -> io::Result<()> {
        let _lock = self.lock()?;
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Ok(());
        };
        let cutoff = now().saturating_sub(max_age.as_secs());
        let mut all: Vec<(PathBuf, Index)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let text = std::fs::read_to_string(entry.path().join(INDEX)).ok()?;
                Some((entry.path(), toml::from_str::<Index>(&text).ok()?))
            })
            .collect();
        let mut remaining: Vec<(u64, usize, usize)> = Vec::new();
        for (folder_index, (folder, index)) in all.iter_mut().enumerate() {
            index.versions.retain(|version| {
                let keep = version.saved_at >= cutoff;
                if !keep {
                    let _ = std::fs::remove_file(folder.join(&version.file));
                }
                keep
            });
            for (version_index, version) in index.versions.iter().enumerate() {
                remaining.push((version.saved_at, folder_index, version_index));
            }
        }
        let mut total: u64 = all
            .iter()
            .flat_map(|(_, index)| &index.versions)
            .map(|version| version.size)
            .sum();
        remaining.sort();
        let mut dropped: Vec<(usize, usize)> = Vec::new();
        for (_, folder_index, version_index) in remaining {
            if total <= max_bytes {
                break;
            }
            let (folder, index) = &all[folder_index];
            let version = &index.versions[version_index];
            let _ = std::fs::remove_file(folder.join(&version.file));
            total = total.saturating_sub(version.size);
            dropped.push((folder_index, version_index));
        }
        dropped.sort_by(|a, b| b.cmp(a));
        for (folder_index, version_index) in dropped {
            all[folder_index].1.versions.remove(version_index);
        }
        for (folder, index) in &all {
            if index.versions.is_empty() {
                let _ = std::fs::remove_dir_all(folder);
            } else {
                let text = toml::to_string(index).map_err(io::Error::other)?;
                atomic::write(&folder.join(INDEX), text.as_bytes())?;
            }
        }
        Ok(())
    }
}

/// "just now", "5 minutes ago", "3 hours ago", "2 days ago".
pub fn describe_age(saved_at: u64) -> String {
    let seconds = now().saturating_sub(saved_at);
    let (count, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests;
