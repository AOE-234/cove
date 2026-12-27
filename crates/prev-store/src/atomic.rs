//! Crash-safe file replacement: write a sibling temp file, fsync, rename.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

mod macos_meta;

/// The on-disk file and revision from which an edit was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    pub len: u64,
    pub dev: u64,
    pub ino: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
}

impl FileIdentity {
    pub fn from_metadata(metadata: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            dev: metadata.dev(),
            ino: metadata.ino(),
            mtime_sec: metadata.mtime(),
            mtime_nsec: metadata.mtime_nsec(),
        }
    }

    pub fn of_path(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the file is a symbolic link",
            ));
        }
        Ok(Self::from_metadata(&metadata))
    }

    /// Check the opened descriptor as well as its name. The name alone
    /// could point elsewhere while reading and then be restored.
    pub fn read_current(&self, path: &Path) -> io::Result<Vec<u8>> {
        use std::io::Read;
        self.require_at(path)?;
        let mut file = fs::File::open(path)?;
        let check = |file: &fs::File| self.require(Self::from_metadata(&file.metadata()?));
        check(&file)?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(self.len.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != self.len {
            return Err(io::Error::other(
                "this file changed while it was being read",
            ));
        }
        check(&file)?;
        self.require_at(path)?;
        Ok(bytes)
    }

    /// Refuses if the path disappeared or now holds another revision.
    pub fn require_at(&self, path: &Path) -> io::Result<()> {
        self.require(Self::of_path(path)?)
    }

    fn require(&self, found: Self) -> io::Result<()> {
        if found == *self {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "this file was changed by another program",
            ))
        }
    }
}

static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Probe with an exclusive create. Never truncate or remove a pre-existing name.
pub fn probe_writable_dir(folder: &Path) -> io::Result<()> {
    let probe = temp_sibling(&folder.join("prev-write-test"));
    crate::paths::refuse_real_folder_in_tests(&probe);
    let file = fs::File::create_new(&probe)?;
    let identity = FileIdentity::from_metadata(&file.metadata()?);
    drop(file);
    identity.require_at(&probe)?;
    fs::remove_file(probe)
}

/// Replaces `path` with `contents` so readers see either the old or the new
/// file, never a partial one. An existing file keeps its permissions and,
/// on macOS, its creation time and extended attributes when possible.
pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    if let Some((_, count)) = crate::WRITES
        .lock()
        .unwrap()
        .iter_mut()
        .find(|(p, _)| p == path)
    {
        *count += 1;
    }
    write_with(path, contents, None).map(|_| ())
}

/// As [`write`], but the new file is read back once it is written and
/// synced, beside `path`, and must hold `contents` exactly before it
/// replaces anything; otherwise it is removed and `path` is untouched.
/// For exports, which may go over a file the reader chose to replace.
pub fn write_checked(path: &Path, contents: &[u8]) -> io::Result<()> {
    ExportTarget::capture(path.to_owned()).write(contents)
}

/// The name and revision agreed to at the picker. A lookup error never
/// authorizes overwriting a file that happens to be there later.
#[derive(Debug)]
pub struct ExportTarget {
    path: PathBuf,
    expected: io::Result<Option<FileIdentity>>,
}

impl std::ops::Deref for ExportTarget {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl ExportTarget {
    pub fn capture(path: PathBuf) -> Self {
        let expected = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => Ok(Some(FileIdentity::from_metadata(&meta))),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Choose a regular file for the export.",
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
        Self { path, expected }
    }

    pub fn into_path(self) -> PathBuf {
        self.path
    }

    pub fn expected(&self) -> io::Result<Option<&FileIdentity>> {
        self.expected
            .as_ref()
            .map(Option::as_ref)
            .map_err(|e| io::Error::new(e.kind(), e.to_string()))
    }

    pub fn write(&self, contents: &[u8]) -> io::Result<()> {
        write_if_unchanged(&self.path, contents, self.expected()?).map(|_| ())
    }
}

/// Read back the synced bytes before exchanging the file. A missing
/// revision permits creating a new file only, never replacing one.
pub fn write_if_unchanged(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    match expected {
        Some(_) => write_with(path, contents, expected),
        None => write_validated_new(path, contents, |_| Ok(())),
    }
}

/// Creates a brand-new file at `path` with `contents`, refusing if
/// any file already exists at `path` (including one created concurrently after
/// a Save dialog choice).
pub fn write_create_new(path: &Path, contents: &[u8]) -> io::Result<FileIdentity> {
    create_new(path, contents, None, true)
}

/// Reopen and validate the synced sibling before exclusively publishing
/// its name. A rejected copy or a destination race cannot replace a file.
pub fn write_validated_new(
    path: &Path,
    contents: &[u8],
    validate: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<FileIdentity> {
    create_new(path, contents, Some(&validate), true)
}

/// As [`write_create_new`], for one of several files going into a folder.
/// Call [`sync_parent`] once after the last, even if one failed.
pub fn write_one_of_several(path: &Path, contents: &[u8]) -> io::Result<FileIdentity> {
    create_new(path, contents, None, false)
}

/// Removes a file this program just wrote, unless something else is there now.
pub fn take_back(path: &Path, written: &FileIdentity) -> io::Result<()> {
    written.require_at(path)?;
    fs::remove_file(path)
}

type Validator<'a> = &'a dyn Fn(&[u8]) -> io::Result<()>;
fn create_new(
    path: &Path,
    contents: &[u8],
    validate: Option<Validator<'_>>,
    sync: bool,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    let temp_path = temp_sibling(path);
    // Only enter cleanup after we actually acquired this temporary name.
    let mut file = create_temp(&temp_path)?;
    let result = (|| {
        file.write_all(contents)?;
        file.sync_all()?;
        let identity = FileIdentity::from_metadata(&file.metadata()?);
        drop(file);
        if let Some(validate) = validate {
            let staged = fs::read(&temp_path)?;
            if staged != contents {
                return Err(io::Error::other("The copy did not match the data written."));
            }
            validate(&staged)?;
            identity.require_at(&temp_path)?;
        }
        let published = publish_new(path, contents, identity, fs::hard_link(&temp_path, path))?;
        let _ = fs::remove_file(&temp_path);
        if sync {
            sync_parent(path);
        }
        Ok(published)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn create_temp(path: &Path) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    options.open(path)
}

fn publish_new(
    path: &Path,
    contents: &[u8],
    staged: FileIdentity,
    link: io::Result<()>,
) -> io::Result<FileIdentity> {
    let Err(error) = link else { return Ok(staged) };
    if !unsupported(&error) {
        return Err(error);
    }

    // FAT volumes have no hard links. The new name is visible during the
    // copy, but exclusive creation still protects a concurrent destination.
    use std::io::{Read, Seek};
    let mut dest = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = (|| {
        dest.write_all(contents)?;
        dest.sync_all()?;
        dest.rewind()?;
        let mut read_back = Vec::new();
        dest.read_to_end(&mut read_back)?;
        if read_back != contents {
            return Err(io::Error::other("The copy did not match the data written."));
        }
        let identity = FileIdentity::from_metadata(&dest.metadata()?);
        identity.require_at(path)?;
        Ok(identity)
    })();
    if result.is_err()
        && let Ok(metadata) = dest.metadata()
        && FileIdentity::from_metadata(&metadata)
            .require_at(path)
            .is_ok()
    {
        let _ = fs::remove_file(path);
    }
    result
}

fn write_with(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    if let Some(expected) = expected {
        expected.require_at(path)?;
    }
    let existing_mode = fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| !metadata.is_symlink())
        .map(|metadata| metadata.permissions());
    let temp_path = temp_sibling(path);

    let mut file = create_temp(&temp_path)?;
    let mut cleanup = true;
    let result = (|| {
        file.write_all(contents)?;
        if let Some(permissions) = existing_mode {
            macos_meta::copy(path, &temp_path);
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        let identity = FileIdentity::from_metadata(&file.metadata()?);
        drop(file);
        if expected.is_some() && fs::read(&temp_path)? != contents {
            return Err(io::Error::other(
                "the new file did not read back as it was written",
            ));
        }
        #[cfg(test)]
        if let Some(replace) = tests::BEFORE_PUBLISH.take() {
            replace(path);
        }
        if let Some(expected) = expected {
            expected.require_at(path)?;
            identity.require_at(&temp_path)?;
            cleanup = false;
            exchange_revision(&temp_path, path, expected, &identity)?;
        } else {
            fs::rename(&temp_path, path)?;
        }
        sync_parent(path);
        Ok(identity)
    })();
    if result.is_err() && cleanup {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn unsupported(error: &io::Error) -> bool {
    // Darwin distinguishes ENOTSUP (45) from EOPNOTSUPP (102).
    error.kind() == io::ErrorKind::Unsupported || matches!(error.raw_os_error(), Some(45 | 102))
}

const RENAME_SWAP: u32 = 2;
const RENAME_EXCL: u32 = 4;

#[cfg(any(test, feature = "isolated-test-folders"))]
pub(super) fn move_test_file(from: &Path, to: &Path) -> io::Result<()> {
    rename_with(from, to, RENAME_EXCL)
}

#[expect(unsafe_code, reason = "macOS exclusive move or atomic exchange")]
fn rename_with(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renamex_np(a: *const std::ffi::c_char, b: *const std::ffi::c_char, flags: u32) -> i32;
    }
    #[cfg(test)]
    if flags == RENAME_SWAP && tests::NO_SWAP.get() {
        return Err(io::Error::from_raw_os_error(45));
    }
    let a = CString::new(from.as_os_str().as_bytes())?;
    let b = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both local C strings live through the call.
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// Without exchange, leave the old revision recoverable beside the file
// until the verified new one owns the name. Never fill an occupied name.
fn replace_exclusively(
    staged: &Path,
    path: &Path,
    expected: &FileIdentity,
    candidate: &FileIdentity,
) -> io::Result<()> {
    let backup = temp_sibling(path);
    rename_with(path, &backup, RENAME_EXCL)?;
    let publish = expected
        .require_at(&backup)
        .and_then(|()| candidate.require_at(staged))
        .and_then(|()| rename_with(staged, path, RENAME_EXCL))
        .and_then(|()| candidate.require_at(path));
    if let Err(error) = publish {
        if rename_with(&backup, path, RENAME_EXCL).is_err() {
            return Err(io::Error::other(format!(
                "Cove couldn’t restore the file. The previous file is at {}.",
                backup.display()
            )));
        }
        return Err(error);
    }
    if expected.require_at(&backup).is_ok() {
        let _ = fs::remove_file(backup);
    }
    Ok(())
}

fn exchange_revision(
    staged: &Path,
    path: &Path,
    expected: &FileIdentity,
    candidate: &FileIdentity,
) -> io::Result<()> {
    let swap = || rename_with(staged, path, RENAME_SWAP);
    if let Err(error) = swap() {
        let result = if unsupported(&error) {
            replace_exclusively(staged, path, expected, candidate)
        } else {
            Err(error)
        };
        if candidate.require_at(staged).is_ok() {
            let _ = fs::remove_file(staged);
        }
        return result;
    }
    if expected.require_at(staged).is_ok() && candidate.require_at(path).is_ok() {
        let _ = fs::remove_file(staged);
        return Ok(());
    }
    // No blind cleanup after a race. A second external change or a failed
    // rollback leaves the displaced file available for recovery.
    if candidate.require_at(path).is_ok() && swap().is_ok() && candidate.require_at(staged).is_ok()
    {
        let _ = fs::remove_file(staged);
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "The file changed during saving. Cove restored the other file.",
        ));
    }
    Err(io::Error::other(format!(
        "The file changed again during saving. Check the preserved file at {}.",
        staged.display()
    )))
}

/// The name has already been committed. A volume that cannot sync a
/// directory must not make us report failure and retain the old identity.
pub fn sync_parent(path: &Path) {
    let _ = fs::File::open(path.with_file_name(".")).and_then(|folder| folder.sync_all());
}

/// A name of its own beside `path`. macOS allows 255 characters, so a long
/// document name is cut short to leave room.
pub(crate) fn temp_sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let name = &name[..name.floor_char_boundary(200)];
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.prev-{}-{unique}.tmp", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        pub(super) static BEFORE_PUBLISH: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    }

    #[test]
    fn copy_keeps_a_different_file_that_arrived_after_the_picker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy.md");
        for existed in [false, true] {
            let picked = ExportTarget::capture(path.clone());
            if existed {
                fs::rename(&path, dir.path().join("previous.md")).unwrap();
            }
            fs::write(&path, "other work").unwrap();
            assert_eq!(
                picked.write(b"grade").unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), "other work");
        }
    }

    #[test]
    fn a_change_of_the_same_length_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade.pdf");
        fs::write(&path, "grade 81").unwrap();
        let opened = FileIdentity::of_path(&path).unwrap();
        // Written in place, so only its time tells the two apart.
        let mut file = fs::File::options().write(true).open(&path).unwrap();
        file.write_all(b"grade 99").unwrap();
        file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        assert!(write_if_unchanged(&path, b"grade 82", Some(&opened)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"grade 99");
    }

    #[test]
    fn checked_export_refuses_a_replacement_while_staging() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade.pdf");
        fs::write(&path, b"original").unwrap();
        BEFORE_PUBLISH.set(Some(|path| {
            fs::rename(path, path.with_file_name("kept.pdf")).unwrap();
            fs::write(path, b"other").unwrap();
        }));
        let result = write_checked(&path, b"edited");
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(fs::read(dir.path().join("kept.pdf")).unwrap(), b"original");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn saves_on_volumes_without_swap_protect_each_revision() {
        NO_SWAP.set(true);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade.pdf");
        let original = dir.path().join("original");
        let staged = dir.path().join("staged");
        let expected = write_create_new(&path, b"old").unwrap();
        let saved = write_if_unchanged(&path, b"grade", Some(&expected)).unwrap();
        saved.require_at(&path).unwrap();
        let candidate = write_create_new(&staged, b"edits").unwrap();
        fs::rename(&path, &original).unwrap();
        fs::write(&path, b"another document").unwrap();
        let error = exchange_revision(&staged, &path, &saved, &candidate).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"another document");
        assert_eq!(fs::read(&original).unwrap(), b"grade");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        NO_SWAP.set(false);
    }

    thread_local! { pub(super) static NO_SWAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

    #[test]
    fn revision_exchange_detects_a_replacement_after_the_last_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("form.pdf");
        let staged = dir.path().join("staged");
        let other = dir.path().join("other");
        fs::write(&path, b"original").unwrap();
        fs::write(&staged, b"grade").unwrap();
        fs::write(&other, b"another document").unwrap();
        let expected = FileIdentity::of_path(&path).unwrap();
        let candidate = FileIdentity::of_path(&staged).unwrap();
        expected.require_at(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        assert!(exchange_revision(&staged, &path, &expected, &candidate).is_err());
        assert_eq!(fs::read(path).unwrap(), b"another document");
        assert!(!staged.exists());
    }

    #[test]
    fn document_saves_cannot_replace_another_files_revision_or_an_unexpected_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("submission");
        let revision = write_if_unchanged(&path, b"first", None).unwrap();
        let other = dir.path().join("other");
        fs::write(&other, b"other").unwrap();
        fs::rename(other, &path).unwrap();
        let replacement = FileIdentity::of_path(&path).unwrap();
        for expected in [Some(&revision), None] {
            let error = write_if_unchanged(&path, b"grade", expected).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            replacement.require_at(&path).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"other");
        }
    }

    #[test]
    fn replacing_a_file_with_a_link_to_it_cannot_pass_a_guarded_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade");
        let real = dir.path().join("original");
        let expected = write_create_new(&path, b"initial").unwrap();
        fs::rename(&path, &real).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert!(expected.require_at(&path).is_err());
        assert!(write_if_unchanged(&path, b"changed", Some(&expected)).is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"initial");
        let written = write_if_unchanged(&real, b"saved", Some(&expected)).unwrap();
        written.require_at(&real).unwrap();
    }

    #[test]
    fn a_committed_write_counts_when_the_parent_cannot_be_opened_for_sync() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paper");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let unreadable = fs::File::open(dir.path()).is_err();
        let result = write_create_new(&path, b"first")
            .and_then(|identity| write_if_unchanged(&path, b"second", Some(&identity)));
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(unreadable);
        result.unwrap().require_at(&path).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"second");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn unsupported_links_use_an_exclusive_verified_copy() {
        let dir = tempfile::tempdir().unwrap();
        let staged = write_create_new(&dir.path().join("stage"), b"grade").unwrap();
        let path = dir.path().join("new");
        let unsupported = || Err(io::ErrorKind::Unsupported.into());
        let written = publish_new(&path, b"grade", staged.clone(), unsupported()).unwrap();
        written.require_at(&path).unwrap();
        assert_eq!(
            publish_new(&path, b"other", staged, unsupported())
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&path).unwrap(), b"grade");
        probe_writable_dir(dir.path()).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn validated_new_copy_rejects_bad_bytes_and_a_concurrent_destination() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("Copy.pdf");
        assert!(
            write_validated_new(&target, b"corrupt", |bytes| {
                assert_eq!(bytes, b"corrupt");
                assert!(!target.exists());
                Err(io::Error::other("unreadable PDF"))
            })
            .is_err()
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(
            write_validated_new(&target, b"valid", |_| fs::write(&target, b"other file")).is_err()
        );
        assert_eq!(fs::read(&target).unwrap(), b"other file");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    /// A checked write replaces the file like any other; when it cannot
    /// be made, the file there stays as it was and nothing is left beside.
    #[test]
    fn checked_writes_replace_or_leave_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy.png");
        write_checked(&path, b"first").unwrap();
        write_checked(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
            assert!(write_checked(&path, b"third").is_err());
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"second");
        }
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(left.len(), 1, "no temp files left behind");
    }

    #[test]
    fn the_longest_names_save_and_still_protect_another_files_revision() {
        for name in [
            format!("{}.pdf", "a".repeat(251)),
            format!("{}.pdf", "é".repeat(251)),
            // Its 200th byte falls inside an emoji.
            format!("ab{}.pdf", "😀".repeat(62)),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(name);
            write_checked(&path, b"first").unwrap();
            write(&path, b"second").unwrap();
            let opened = FileIdentity::of_path(&path).unwrap();
            let saved = write_if_unchanged(&path, b"grade", Some(&opened)).unwrap();
            NO_SWAP.set(true);
            let last = write_if_unchanged(&path, b"grades", Some(&saved));
            NO_SWAP.set(false);
            last.unwrap();
            assert!(write_if_unchanged(&path, b"late", Some(&saved)).is_err());
            assert!(write_create_new(&path, b"other").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"grades");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn keeps_existing_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private.pdf");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        write(&path, b"new").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn failure_leaves_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing-dir").join("doc.pdf");
        assert!(write(&path, b"data").is_err());
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        assert!(
            write(&target, b"data").is_err(),
            "cannot replace a directory"
        );
        assert!(write_checked(&target, b"export").is_err());
        assert!(target.is_dir());
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "temp file cleaned up"
        );
    }
}

#[cfg(test)]
#[path = "../../test_rng.rs"]
mod random;

#[test]
fn only_the_file_just_written_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page-1.png");
    let written = write_one_of_several(&path, b"page").unwrap();
    fs::write(&path, b"someone else's page").unwrap();
    assert!(take_back(&path, &written).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"someone else's page");
    let written = FileIdentity::of_path(&path).unwrap();
    take_back(&path, &written).unwrap();
    assert!(!path.exists());
}

#[test]
fn property_p6_guarded_writes_resist_external_changes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mut rng = random::Rng::new(0xc06e_0006);
    for mode in 0..5 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade");
        let other = dir.path().join("other");
        let old = vec![1; 1 + rng.usize(4096)];
        let new = vec![2; 1 + rng.usize(4096)];
        let external = vec![3; old.len() + 1];
        let identity = write_create_new(&path, &old).unwrap();
        assert!(write_create_new(&path, &new).is_err());
        match mode {
            0 => {
                fs::write(&other, &external).unwrap();
                fs::rename(&other, &path).unwrap();
            }
            1 => fs::write(&path, &external).unwrap(),
            2 => {
                fs::rename(&path, &other).unwrap();
                symlink(&other, &path).unwrap();
            }
            3 => fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap(),
            _ => {}
        }
        let result = write_if_unchanged(&path, &new, Some(&identity));
        if mode == 3 {
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(result.is_ok(), mode == 4, "mode {mode}: {result:?}");
        assert_eq!(
            fs::read(&path).unwrap(),
            match mode {
                0 | 1 => external,
                4 => new,
                _ => old,
            }
        );
        assert_eq!(path.is_symlink(), mode == 2);
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1 + usize::from(mode == 2)
        );
    }
}
