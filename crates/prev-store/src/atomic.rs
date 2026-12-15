//! Crash-safe file replacement: write a sibling temp file, fsync, rename.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(target_os = "macos")]
mod macos_meta;

/// The on-disk file and revision from which an edit was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    pub len: u64,
    #[cfg(unix)]
    pub dev: u64,
    #[cfg(unix)]
    pub ino: u64,
    #[cfg(unix)]
    pub mtime_sec: i64,
    #[cfg(unix)]
    pub mtime_nsec: i64,
    #[cfg(not(unix))]
    pub modified: Option<std::time::SystemTime>,
}

impl FileIdentity {
    pub fn from_metadata(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            #[cfg(unix)]
            dev: metadata.dev(),
            #[cfg(unix)]
            ino: metadata.ino(),
            #[cfg(unix)]
            mtime_sec: metadata.mtime(),
            #[cfg(unix)]
            mtime_nsec: metadata.mtime_nsec(),
            #[cfg(not(unix))]
            modified: metadata.modified().ok(),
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

    /// Refuses if the path disappeared or now holds another revision.
    pub fn require_at(&self, path: &Path) -> io::Result<()> {
        if Self::of_path(path)
            .as_ref()
            .is_ok_and(|found| found == self)
        {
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
    write_with(path, contents, false, None, false).map(|_| ())
}

/// As [`write`], but the new file is read back once it is written and
/// synced, beside `path`, and must hold `contents` exactly before it
/// replaces anything; otherwise it is removed and `path` is untouched.
/// For exports, which may go over a file the reader chose to replace.
pub fn write_checked(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_with(path, contents, true, None, false).map(|_| ())
}

/// Replaces the file only if it still matches the expected revision, when
/// supplied. Returns the identity of the file this write put in place.
pub fn write_if_unchanged(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    write_with(path, contents, false, expected, false)
}

/// Like [`write_if_unchanged`], and also reads back the sibling temp file
/// after syncing to verify its exact bytes match `contents` before renaming
/// it into place.
pub fn write_checked_if_unchanged(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    write_with(path, contents, true, expected, false)
}

/// Creates a brand-new file at `path` with `contents`, refusing if
/// any file already exists at `path` (including one created concurrently after
/// a Save dialog choice).
pub fn write_create_new(path: &Path, contents: &[u8]) -> io::Result<FileIdentity> {
    create_new(path, contents, None)
}

/// Reopen and validate the synced sibling before exclusively publishing
/// its name. A rejected copy or a destination race cannot replace a file.
pub fn write_validated_new(
    path: &Path,
    contents: &[u8],
    validate: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<FileIdentity> {
    create_new(path, contents, Some(&validate))
}

type Validator<'a> = &'a dyn Fn(&[u8]) -> io::Result<()>;
fn create_new(
    path: &Path,
    contents: &[u8],
    validate: Option<Validator<'_>>,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp_path = temp_sibling(path);
    // Only enter cleanup after we actually acquired this temporary name.
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    let mut file = options.open(&temp_path)?;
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
        sync_folder(parent);
        Ok(published)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn publish_new(
    path: &Path,
    contents: &[u8],
    staged: FileIdentity,
    link: io::Result<()>,
) -> io::Result<FileIdentity> {
    let Err(error) = link else { return Ok(staged) };
    // Darwin distinguishes ENOTSUP (45) from EOPNOTSUPP (102).
    let unsupported = error.kind() == io::ErrorKind::Unsupported
        || (cfg!(target_os = "macos") && matches!(error.raw_os_error(), Some(45 | 102)))
        || (cfg!(target_os = "linux") && error.raw_os_error() == Some(95));
    if !unsupported {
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

/// A checked PDF edit. Where available, retain the displaced file until
/// its identity is verified as well, even if a rename raced the last check.
pub fn write_pdf_revision(
    path: &Path,
    contents: &[u8],
    expected: &FileIdentity,
) -> io::Result<FileIdentity> {
    write_with(path, contents, true, Some(expected), true)
}

fn write_with(
    path: &Path,
    contents: &[u8],
    check: bool,
    expected: Option<&FileIdentity>,
    _exchange: bool,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    if let Some(expected) = expected {
        expected.require_at(path)?;
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let existing_mode = fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| !metadata.is_symlink())
        .map(|metadata| metadata.permissions());
    let temp_path = temp_sibling(path);

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
    let mut file = options.open(&temp_path)?;
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut cleanup = true;
    let result = (|| {
        file.write_all(contents)?;
        if let Some(permissions) = existing_mode {
            #[cfg(target_os = "macos")]
            macos_meta::copy(path, &temp_path);
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        let identity = FileIdentity::from_metadata(&file.metadata()?);
        drop(file);
        if check && fs::read(&temp_path)? != contents {
            return Err(io::Error::other(
                "the new file did not read back as it was written",
            ));
        }
        #[cfg(target_os = "macos")]
        if _exchange && let Some(expected) = expected {
            expected.require_at(path)?;
            cleanup = false;
            exchange_pdf(&temp_path, path, expected, &identity)?;
            sync_folder(parent);
            return Ok(identity);
        }
        replace(&temp_path, path, expected)?;
        sync_folder(parent);
        Ok(identity)
    })();
    if result.is_err() && cleanup {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "Exchange two verified names atomically with macOS renamex_np")]
fn exchange_pdf(
    staged: &Path,
    path: &Path,
    expected: &FileIdentity,
    candidate: &FileIdentity,
) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renamex_np(a: *const std::ffi::c_char, b: *const std::ffi::c_char, flags: u32) -> i32;
    }
    let swap = || -> io::Result<()> {
        let a = CString::new(staged.as_os_str().as_bytes())?;
        let b = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: both local C strings live through the call. RENAME_SWAP
        // atomically exchanges the two names without unlinking either file.
        if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 2) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    if let Err(error) = swap() {
        if candidate.require_at(staged).is_ok() {
            let _ = fs::remove_file(staged);
        }
        return Err(error);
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
            "The PDF changed during saving. Cove restored the other file.",
        ));
    }
    Err(io::Error::other(format!(
        "The PDF changed again during saving. Check the preserved file at {}.",
        staged.display()
    )))
}

#[cfg(not(windows))]
fn replace(from: &Path, to: &Path, expected: Option<&FileIdentity>) -> io::Result<()> {
    if let Some(expected) = expected {
        expected.require_at(to)?;
    }
    // POSIX rename is atomic, but it does not compare the destination's
    // identity. Another writer can still race the check and this syscall.
    fs::rename(from, to)
}

/// Windows refuses to replace a file another program has open, often
/// only for a moment (a virus scanner, a thumbnailer), so try a few times
/// before saying so.
#[cfg(windows)]
fn replace(from: &Path, to: &Path, expected: Option<&FileIdentity>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        if let Some(expected) = expected {
            expected.require_at(to)?;
        }
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && tries < 10 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{} is open in another program", to.display()),
                ));
            }
            result => return result,
        }
    }
}

/// The name has already been committed. A volume that cannot sync a
/// directory must not make us report failure and retain the old identity.
fn sync_folder(_folder: &Path) {
    #[cfg(unix)]
    let _ = fs::File::open(_folder).and_then(|folder| folder.sync_all());
}

fn temp_sibling(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.prev-{}-{unique}.tmp", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn pdf_exchange_detects_a_replacement_after_the_last_check() {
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
        assert!(exchange_pdf(&staged, &path, &expected, &candidate).is_err());
        assert_eq!(fs::read(path).unwrap(), b"another document");
        assert!(!staged.exists());
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_file_with_a_link_to_it_cannot_pass_a_guarded_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade");
        let real = dir.path().join("original");
        let expected = write_create_new(&path, b"initial").unwrap();
        fs::rename(&path, &real).unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert!(expected.require_at(&path).is_err());
        assert!(write_checked_if_unchanged(&path, b"changed", Some(&expected)).is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"initial");
        let written = write_if_unchanged(&real, b"saved", Some(&expected)).unwrap();
        written.require_at(&real).unwrap();
    }

    #[cfg(unix)]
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
        #[cfg(unix)]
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
    fn creates_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        write(&path, b"first").unwrap();
        write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let leftovers: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no temp files left behind");
    }

    #[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn property_p6_guarded_writes_resist_external_changes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mut rng = random::Rng::new(0xc06e_0006);
    for round in 0..30 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade");
        let other = dir.path().join("other");
        let old = vec![1; 1 + rng.usize(4096)];
        let new = vec![2; 1 + rng.usize(4096)];
        let external = vec![3; old.len() + 1];
        let identity = write_create_new(&path, &old).unwrap();
        assert!(write_create_new(&path, &new).is_err());
        let mode = round % 5;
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
        let result = write_checked_if_unchanged(&path, &new, Some(&identity));
        if mode == 3 {
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(result.is_ok(), mode == 4, "round {round}: {result:?}");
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
