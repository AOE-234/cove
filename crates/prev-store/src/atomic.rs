//! Crash-safe file replacement: write a sibling temp file, fsync, rename.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(test)]
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

mod macos_meta;
pub(crate) mod rights;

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

    /// Whether this, saved in an earlier run, names the file `found` now.
    /// macOS can give a drive another number each time the Mac starts.
    pub fn is_but_for_the_drive(&self, found: &Self) -> bool {
        Self {
            dev: found.dev,
            ..self.clone()
        } == *found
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

/// Who may read a new file: everyone on this Mac, or only its owner.
const PUBLIC: u32 = 0o644;
pub(crate) const PRIVATE: u32 = 0o600;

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
/// file, never a partial one. The new file is read back before it takes the
/// name. An existing file keeps its permissions and,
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
    write_with(path, contents, None, PUBLIC).map(drop)
}

/// As [`write`], for a new file nobody else on this Mac may read.
pub(crate) fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_with(path, contents, None, PRIVATE).map(drop)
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
        write_if_unchanged(&self.path, contents, self.expected()?).map(drop)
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
        Some(_) => write_with(path, contents, expected, PUBLIC),
        None => write_validated_new(path, contents, |_| Ok(())),
    }
}

/// Creates a brand-new file at `path` with `contents`, refusing if
/// any file already exists at `path` (including one created concurrently after
/// a Save dialog choice).
pub fn write_create_new(path: &Path, contents: &[u8]) -> io::Result<FileIdentity> {
    create_new(path, contents, None, true, PUBLIC)
}

/// Reopen and validate the synced sibling before exclusively publishing
/// its name. A rejected copy or a destination race cannot replace a file.
pub fn write_validated_new(
    path: &Path,
    contents: &[u8],
    validate: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<FileIdentity> {
    create_new(path, contents, Some(&validate), true, PUBLIC)
}

/// As [`write_validated_new`], for one of several files going into a folder.
/// Call [`sync_parent`] once after the last, even if one failed.
pub fn write_one_of_several(
    path: &Path,
    contents: &[u8],
    validate: impl Fn(&[u8]) -> io::Result<()>,
) -> io::Result<FileIdentity> {
    create_new(path, contents, Some(&validate), false, PUBLIC)
}

/// Removes a file this program just wrote, unless something else is there now.
pub fn take_back(path: &Path, written: &FileIdentity) -> io::Result<()> {
    written.require_at(path)?;
    fs::remove_file(path)
}

/// Has the drive finish what was written. A drive that does not know the full
/// flush, as some on a network, gets the plain one; real trouble stays an error.
pub(crate) fn flush(file: &fs::File) -> io::Result<()> {
    #[cfg(not(test))]
    let full = file.sync_all();
    #[cfg(test)]
    let full = match tests::FULL_FLUSH.get() {
        0 => file.sync_all(),
        refusal => Err(io::Error::from_raw_os_error(refusal)),
    };
    match full {
        Err(error) if matches!(error.raw_os_error(), Some(22 | 25 | 45 | 102)) => plain_flush(file),
        answer => answer,
    }
}

#[expect(unsafe_code, reason = "the standard library has only the full flush")]
fn plain_flush(file: &fs::File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn fsync(file: std::ffi::c_int) -> std::ffi::c_int;
    }
    // SAFETY: the file is open through the call.
    if unsafe { fsync(file.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

type Validator<'a> = &'a dyn Fn(&[u8]) -> io::Result<()>;
fn create_new(
    path: &Path,
    contents: &[u8],
    validate: Option<Validator<'_>>,
    sync: bool,
    mode: u32,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    let temp_path = temp_sibling(path);
    // Only enter cleanup after we acquired this temporary name.
    let mut file = create_temp(&temp_path, mode)?;
    let result = (|| {
        file.write_all(contents)?;
        flush(&file)?;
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
        let published = publish_new(
            path,
            contents,
            identity,
            fs::hard_link(&temp_path, path),
            mode,
        )?;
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

fn create_temp(path: &Path, mode: u32) -> io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
}

fn publish_new(
    path: &Path,
    contents: &[u8],
    staged: FileIdentity,
    link: io::Result<()>,
    mode: u32,
) -> io::Result<FileIdentity> {
    let Err(error) = link else { return Ok(staged) };
    if !unsupported(&error) {
        return Err(error);
    }

    // FAT volumes have no hard links. The new name is visible during the
    // copy, but exclusive creation still protects another destination.
    use std::io::{Read, Seek};
    let mut dest = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)?;
    let result = (|| {
        dest.write_all(contents)?;
        flush(&dest)?;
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
    new: u32,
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

    // It gets the permissions of the file it replaces once it is whole.
    let mode = if existing_mode.is_some() {
        PRIVATE
    } else {
        new
    };
    let mut file = create_temp(&temp_path, mode)?;
    let mut cleanup = true;
    let result = (|| {
        file.write_all(contents)?;
        #[cfg(test)]
        tests::WHILE_STAGED.set(file.metadata()?.mode() & 0o777);
        if let Some(permissions) = existing_mode {
            macos_meta::copy(path, &temp_path);
            file.set_permissions(permissions)?;
        }
        flush(&file)?;
        let identity = FileIdentity::from_metadata(&file.metadata()?);
        drop(file);
        require_read_back(&temp_path, contents)?;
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

/// Refuses the new file at `staged` unless the disk gives back `contents`.
pub(crate) fn require_read_back(staged: &Path, contents: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    if SPOIL.get() {
        fs::write(staged, b"spoiled")?;
    }
    if fs::read(staged)? == contents {
        return Ok(());
    }
    Err(io::Error::other(
        "the new file did not read back as it was written",
    ))
}

#[cfg(test)]
thread_local! {
    pub(crate) static SPOIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
mod tests;

#[cfg(test)]
#[path = "../../test_rng.rs"]
mod random;

#[test]
fn only_the_file_just_written_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page-1.png");
    let written = write_one_of_several(&path, b"page", |_| Ok(())).unwrap();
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
