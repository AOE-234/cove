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

const INDEX: &str = "index.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// File name inside the document's version folder.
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
}

impl Index {
    /// Whether the file now at the path is the one the newest versions came
    /// from. Any other program's write makes that unknown, so it is not.
    fn holds(&self, found: &FileIdentity) -> bool {
        match (&self.holder, self.versions.last()) {
            (Some(holder), _) => *holder == mark(found),
            // Indexes from before the file was recorded: Cove wrote it in the
            // same moment as it kept its last version.
            (None, Some(last)) => u64::try_from(found.mtime_sec)
                .is_ok_and(|wrote| (last.saved_at..last.saved_at + 2).contains(&wrote)),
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
    let whole = file.mark().map(|mark| format!(" {mark:x}"));
    let whole = whole.unwrap_or_default();
    format!("{dev}:{ino} {len} {mtime_sec}.{mtime_nsec}{whole}")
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

/// The name of what is kept for `path`, a folder or a file.
fn name_for(path: &Path) -> String {
    format!("{:016x}", stable_hash(path.as_os_str().as_encoded_bytes()))
}

impl VersionStore {
    pub fn new(root: PathBuf) -> Self {
        paths::refuse_real_folder_in_tests(&root);
        Self { root }
    }

    pub fn default_location() -> Option<Self> {
        paths::locations().map(|locations| Self::new(locations.versions))
    }

    // A file of its own, since a save replaces the index and a rename can
    // move a document's whole folder.
    fn lock(&self) -> io::Result<crate::StoreLock> {
        std::fs::create_dir_all(&self.root)?;
        let root = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(".cove-lock"))?;
        root.lock()?;
        Ok(crate::StoreLock(root))
    }

    fn folder(&self, document: &Path) -> PathBuf {
        self.root.join(name_for(document))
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
        let cleared = self
            .pending_cleanup(document)
            .is_ok_and(|paths| paths.is_empty());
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
        if !self.offered(document).contains(version) {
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

    /// Stores the document's current contents as a new version.
    pub fn keep(&self, document: &Path) -> io::Result<Version> {
        let found = FileIdentity::of_path(document).ok();
        let contents = std::fs::read(document)?;
        let _lock = self.lock()?;
        let folder = self.folder(document);
        std::fs::create_dir_all(&folder)?;
        let mut index = self.load_index(document);
        let saved_at = now();
        let extension = document
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_default();
        let mut sequence = index.versions.len();
        let file = loop {
            let candidate = format!("{saved_at}-{sequence}{extension}");
            if !folder.join(&candidate).exists() {
                break candidate;
            }
            sequence += 1;
        };
        atomic::write(&folder.join(&file), &contents)?;
        let line = index.versions.last().map_or(0, |last| last.line);
        let same = found.as_ref().is_some_and(|found| index.holds(found));
        let version = Version {
            file,
            saved_at,
            size: contents.len() as u64,
            line: line + u32::from(!same),
        };
        index.versions.push(version.clone());
        index.holder = found.as_ref().map(mark);
        self.save_index(document, &index)?;
        Ok(version)
    }

    // State is separate from the version root, which may be read-only or on
    // an unavailable drive while the user renames the actual document.
    fn cleanup_ledger(&self, document: &Path) -> io::Result<PathBuf> {
        let state = paths::state_dir()
            .ok_or_else(|| io::Error::other("the app state folder is unavailable"))?;
        Ok(state
            .join("pending-version-cleanup")
            .join(name_for(&self.root))
            .join(format!("{}.toml", name_for(document))))
    }

    /// Earlier paths whose versions may still exist after a rename.
    pub fn pending_cleanup(&self, document: &Path) -> io::Result<Vec<PathBuf>> {
        let ledger = self.cleanup_ledger(document)?;
        let entry: PendingCleanup = match std::fs::read_to_string(ledger) {
            Ok(text) => toml::from_str(&text).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        if entry.document != document {
            return Err(io::Error::other(
                "the cleanup record names another document",
            ));
        }
        Ok(entry.previous_paths)
    }

    /// Atomically records the unresolved paths, or removes the cleared entry.
    pub fn set_pending_cleanup(
        &self,
        document: &Path,
        previous_paths: &[PathBuf],
    ) -> io::Result<()> {
        let ledger = self.cleanup_ledger(document)?;
        paths::refuse_real_folder_in_tests(&ledger);
        if previous_paths.is_empty() {
            return match std::fs::remove_file(ledger) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        let entry = PendingCleanup {
            document: document.to_path_buf(),
            previous_paths: previous_paths.to_vec(),
        };
        crate::write_toml(&ledger, &entry)
    }

    /// Moves every version of `old_path` to `new_path` after a rename,
    /// leaving nothing under `old_path` and clearing any stale leftover at
    /// `new_path` so unrelated documents never merge.
    pub fn relocate(&self, old_path: &Path, new_path: &Path) -> io::Result<()> {
        if old_path == new_path {
            return Ok(());
        }
        let _lock = self.lock()?;
        let old_folder = self.folder(old_path);
        let new_folder = self.folder(new_path);
        let Some(mut index) = Self::read_index(&old_folder) else {
            if Self::read_index(&new_folder).is_some_and(|index| index.path == new_path) {
                self.forget_locked(new_path, &[])?;
            }
            // Copies whose list is lost or unreadable are still there: only
            // an error keeps their place on record for a redaction to clear.
            return match std::fs::read_dir(&old_folder).map(|mut files| files.next().is_none()) {
                Ok(true) => Ok(()),
                Ok(false) => Err(io::Error::other("the list of kept versions is unreadable")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
            };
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
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, VersionStore, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let store = VersionStore::new(dir.path().join("versions"));
        let document = dir.path().join("photo.jpg");
        std::fs::write(&document, b"first").unwrap();
        (dir, store, document)
    }

    #[test]
    fn concurrent_keeps_remain_individually_recoverable() {
        let (_dir, store, document) = setup();
        let start = std::sync::Barrier::new(8);
        let kept = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        store.keep(&document).unwrap()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        let indexed = store.list(&document);
        assert_eq!(indexed.len(), kept.len());
        for version in kept {
            assert!(indexed.contains(&version));
            assert_eq!(store.contents(&document, &version).unwrap(), b"first");
        }
    }

    #[test]
    fn keeps_and_lists_versions() {
        let (_dir, store, document) = setup();
        let first = store.keep(&document).unwrap();
        std::fs::write(&document, b"second").unwrap();
        store.keep(&document).unwrap();
        std::fs::write(&document, b"third").unwrap();

        let versions = store.list(&document);
        assert_eq!(versions.len(), 2);
        assert_eq!(
            store.contents(&document, &versions[0]).unwrap(),
            b"second",
            "newest first"
        );
        assert!(first.file.ends_with(".jpg"));

        assert_eq!(store.contents(&document, &first).unwrap(), b"first");
        store.keep(&document).unwrap();
        let versions = store.list(&document);
        assert_eq!(
            store.contents(&document, &versions[0]).unwrap(),
            b"third",
            "what a revert replaces is kept too"
        );
    }

    #[test]
    fn forgetting_deletes_every_version() {
        let (dir, store, document) = setup();
        let first = store.keep(&document).unwrap();
        store.keep(&document).unwrap();
        store.forget(&document).unwrap();
        assert!(store.list(&document).is_empty());
        assert!(store.contents(&document, &first).is_err());
        assert!(
            !dir.path()
                .join("versions")
                .join(store.folder(&document))
                .exists()
        );
        // Nothing to forget is fine too.
        store.forget(&document).unwrap();
    }

    #[test]
    fn documents_do_not_mix() {
        let (dir, store, document) = setup();
        let other = dir.path().join("other.jpg");
        std::fs::write(&other, b"other").unwrap();
        store.keep(&document).unwrap();
        assert!(store.list(&other).is_empty());
        store.keep(&other).unwrap();
        assert_eq!(store.list(&document).len(), 1);
    }

    #[test]
    fn prunes_by_size_oldest_first() {
        let (_dir, store, document) = setup();
        for contents in [&b"aaaa"[..], b"bbbb", b"cccc"] {
            std::fs::write(&document, contents).unwrap();
            store.keep(&document).unwrap();
        }
        store.prune(Duration::from_secs(3600), 8).unwrap();
        let versions = store.list(&document);
        assert_eq!(versions.len(), 2);
        assert_eq!(
            store.contents(&document, &versions[1]).unwrap(),
            b"bbbb",
            "oldest removed"
        );
        store.prune(Duration::from_secs(3600), 0).unwrap();
        assert!(store.list(&document).is_empty());
    }

    #[test]
    fn ages() {
        assert_eq!(describe_age(now()), "just now");
        assert_eq!(describe_age(now() - 120), "2 minutes ago");
        assert_eq!(describe_age(now() - 3600), "1 hour ago");
        assert_eq!(describe_age(now() - 3 * 86_400), "3 days ago");
    }

    /// Only the file Cove kept or wrote is offered its versions: not another
    /// put at its path, nor one of the same name elsewhere.
    #[test]
    fn versions_are_offered_only_to_the_file_they_came_from() {
        let (dir, store, document) = setup();
        let before = FileIdentity::of_path(&document).unwrap();
        let first = store.keep(&document).unwrap();
        let after = atomic::write_if_unchanged(&document, b"second", Some(&before)).unwrap();
        assert!(store.offered(&document).is_empty());
        store.wrote(&document, &before, &after).unwrap();
        assert_eq!(store.offered(&document), std::slice::from_ref(&first));

        let renamed = dir.path().join("renamed.jpg");
        std::fs::rename(&document, &renamed).unwrap();
        store.relocate(&document, &renamed).unwrap();
        assert_eq!(store.offered(&renamed), std::slice::from_ref(&first));
        std::fs::create_dir(dir.path().join("other")).unwrap();
        let twin = dir.path().join("other/renamed.jpg");
        std::fs::write(&twin, b"second").unwrap();
        assert!(store.offered(&twin).is_empty());

        // Another program's file, even with the same contents.
        std::fs::remove_file(&renamed).unwrap();
        std::fs::write(&renamed, b"second").unwrap();
        // A stick can tell such a file only by its date, and Cove dates its
        // own writes some seconds on.
        if FileIdentity::of_path(&renamed).unwrap().dev == 0 {
            let file = std::fs::File::options().write(true).open(&renamed).unwrap();
            let later = SystemTime::now() + Duration::from_secs(3600);
            file.set_modified(later).unwrap();
        }
        assert!(store.offered(&renamed).is_empty());
        assert!(store.offered_contents(&renamed, &first).is_err());
        // Cove edits that file: only what it kept from then on is offered.
        let own = store.keep(&renamed).unwrap();
        assert_eq!(store.offered(&renamed), std::slice::from_ref(&own));
        assert_eq!(store.offered_contents(&renamed, &own).unwrap(), b"second");
        assert!(store.offered_contents(&renamed, &first).is_err());
        assert_eq!(store.list(&renamed).len(), 2);
    }

    #[test]
    fn a_drive_with_very_large_file_numbers_still_records_its_file() {
        let (_dir, store, document) = setup();
        store.keep(&document).unwrap();
        let found = FileIdentity::of_path(&document).unwrap();
        let far = FileIdentity {
            ino: u64::MAX,
            ..found.clone()
        };
        store.wrote(&document, &found, &far).unwrap();
        assert!(store.load_index(&document).holds(&far));
    }

    /// Lists kept before Cove recorded the file: offered when Cove wrote the
    /// file in the moment it kept the last version, not when it changed later.
    #[test]
    fn older_lists_are_offered_only_beside_coves_own_save() {
        let (_dir, store, document) = setup();
        let kept = store.keep(&document).unwrap();
        let mut index = store.load_index(&document);
        index.holder = None;
        store.save_index(&document, &index).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(&document)
            .unwrap();
        let at = |seconds| std::time::UNIX_EPOCH + Duration::from_secs(seconds);
        // A stick counts time in steps of two seconds.
        let same = kept.saved_at.next_multiple_of(2);
        file.set_modified(at(same)).unwrap();
        assert_eq!(store.offered(&document), std::slice::from_ref(&kept));
        for other in [same + 2, same - 2] {
            file.set_modified(at(other)).unwrap();
            assert!(store.offered(&document).is_empty());
        }
    }

    #[test]
    fn relocate_moves_versions_clears_stale_target_and_allows_forget() {
        let (dir, store, old) = setup();
        let new = dir.path().join("renamed.jpg");
        std::fs::write(&new, b"stale").unwrap();
        store.keep(&new).unwrap();
        std::fs::remove_file(&new).unwrap();

        let kept = store.keep(&old).unwrap();
        assert_eq!(store.list(&old).len(), 1);
        let old_folder = store.folder(&old);
        assert!(old_folder.exists());

        store.relocate(&old, &new).unwrap();
        assert!(!old_folder.exists(), "old version folder must be gone");
        assert!(store.list(&old).is_empty());
        let moved = store.list(&new);
        assert_eq!(moved, vec![kept.clone()]);
        assert_eq!(store.contents(&new, &kept).unwrap(), b"first");

        // Forgetting after relocate removes every backup file from disk.
        store.forget(&new).unwrap();
        assert!(store.list(&new).is_empty());
        // Windows' lock is an empty file of its own there.
        let left = std::fs::read_dir(&store.root).unwrap().flatten();
        assert_eq!(
            left.filter(|file| file.file_name() != ".cove-lock").count(),
            0
        );
    }

    #[test]
    fn relocate_without_old_versions_clears_stale_target() {
        let (dir, store, old) = setup();
        let new = dir.path().join("renamed.jpg");
        std::fs::write(&new, b"stale").unwrap();
        store.keep(&new).unwrap();
        assert_eq!(store.list(&new).len(), 1);

        store.relocate(&old, &new).unwrap();
        assert!(store.list(&old).is_empty());
        assert!(store.list(&new).is_empty());
    }

    /// A redaction clears the places on record, so a rename may not call
    /// copies moved that it could not account for.
    #[test]
    fn relocate_reports_copies_whose_list_is_lost() {
        let (dir, store, old) = setup();
        let new = dir.path().join("renamed.jpg");
        store.keep(&old).unwrap();
        let list = store.folder(&old).join(INDEX);
        std::fs::write(&list, "not a list").unwrap();
        assert!(store.relocate(&old, &new).is_err());
        std::fs::remove_file(&list).unwrap();
        assert!(store.relocate(&old, &new).is_err());

        store
            .forget_after_rename(&old, std::slice::from_ref(&old))
            .unwrap();
        assert!(!store.folder(&old).exists());
        store.relocate(&old, &new).unwrap();
    }
}
