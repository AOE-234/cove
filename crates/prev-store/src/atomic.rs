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
        fs::metadata(path).map(|metadata| Self::from_metadata(&metadata))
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

/// Replaces `path` with `contents` so readers see either the old or the new
/// file, never a partial one. An existing file keeps its permissions and,
/// on macOS, its creation time and extended attributes when possible.
pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_with(path, contents, false, None).map(|_| ())
}

/// As [`write`], but the new file is read back once it is written and
/// synced, beside `path`, and must hold `contents` exactly before it
/// replaces anything; otherwise it is removed and `path` is untouched.
/// For exports, which may go over a file the reader chose to replace.
pub fn write_checked(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_with(path, contents, true, None).map(|_| ())
}

/// Replaces the file only if it still matches the expected revision, when
/// supplied. Returns the identity of the file this write put in place.
pub fn write_if_unchanged(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    write_with(path, contents, false, expected)
}

/// Like [`write_if_unchanged`], and also reads back the sibling temp file
/// after syncing to verify its exact bytes match `contents` before renaming
/// it into place.
pub fn write_checked_if_unchanged(
    path: &Path,
    contents: &[u8],
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    write_with(path, contents, true, expected)
}

/// Atomically creates a brand-new file at `path` with `contents`, refusing if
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
        // A validated copy must publish the validated file itself, even
        // on platforms where ordinary copies use a separate destination.
        if cfg!(unix) || validate.is_some() {
            fs::hard_link(&temp_path, path)?;
        } else {
            let mut dest = OpenOptions::new().write(true).create_new(true).open(path)?;
            dest.write_all(contents)?;
            dest.sync_all()?;
        }
        let _ = fs::remove_file(&temp_path);
        sync_folder(parent)?;
        Ok(identity)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

fn write_with(
    path: &Path,
    contents: &[u8],
    check: bool,
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    if let Some(expected) = expected {
        expected.require_at(path)?;
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let existing_mode = fs::metadata(path)
        .ok()
        .map(|metadata| metadata.permissions());
    let temp_path = temp_sibling(path);

    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
        let mut file = options.open(&temp_path)?;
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
        replace(&temp_path, path, expected)?;
        sync_folder(parent)?;
        Ok(identity)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result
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

/// Makes the rename itself durable. Windows cannot open a folder as a
/// file, and its renames are written through by NTFS.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    match fs::File::open(folder) {
        Ok(folder) => folder.sync_all(),
        // macOS lets an app opened on a file in a protected folder, such
        // as Documents, replace the file but not open the folder. The
        // rename has happened by then, so the save stands.
        Err(error)
            if cfg!(target_os = "macos") && error.kind() == io::ErrorKind::PermissionDenied =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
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
