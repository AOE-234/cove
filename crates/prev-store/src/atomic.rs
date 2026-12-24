//! Crash-safe file replacement: write a sibling temp file, fsync, rename.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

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
    /// The identity of a file open to be read, wherever its name points by
    /// now.
    pub fn of_file(file: &fs::File) -> io::Result<Self> {
        prev_windows::files::reading(file).map(Self::from_facts)
    }

    /// Whether both are one file, whatever its revision. A drive that gives
    /// files no number of their own cannot say so.
    pub fn same_file(&self, other: &Self) -> bool {
        self.dev != 0 && (self.dev, self.ino) == (other.dev, other.ino)
    }

    /// What is at `path`, a link itself and not what it leads to, all from
    /// one look, so the two always speak of the same file.
    fn seen(path: &Path) -> io::Result<(fs::Metadata, Self)> {
        Self::looked(path, prev_windows::files::at(path))
    }

    /// Telling a file on a stick by what it holds takes reading it, which a
    /// program that has it all to itself refuses.
    fn looked(
        path: &Path,
        found: io::Result<(prev_windows::files::Facts, fs::Metadata)>,
    ) -> io::Result<(fs::Metadata, Self)> {
        match found {
            Ok((facts, seen)) => Ok((seen, Self::from_facts(facts))),
            Err(error) if prev_windows::files::shut(&error) => Err(in_use(path, error)),
            Err(error) => Err(error),
        }
    }

    pub fn of_path(path: &Path) -> io::Result<Self> {
        Self::seen(path).and_then(Self::unless_link)
    }

    fn unless_link((metadata, identity): (fs::Metadata, Self)) -> io::Result<Self> {
        if metadata.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the file is a symbolic link",
            ));
        }
        Ok(identity)
    }

    /// The identity of the file a folder listing described as `seen`. The
    /// listing does not number files, so the name is asked again, and a file
    /// that changed since gets an identity nothing has.
    pub fn of_listed(path: &Path, seen: &fs::Metadata) -> Self {
        prev_windows::files::at(path)
            .ok()
            .filter(|(_, now)| {
                now.len() == seen.len()
                    && now.modified().ok() == seen.modified().ok()
                    && now.created().ok() == seen.created().ok()
            })
            .map_or(
                Self {
                    len: seen.len(),
                    dev: 0,
                    ino: 0,
                    mtime_sec: 0,
                    mtime_nsec: 0,
                },
                |(facts, _)| Self::from_facts(facts),
            )
    }

    pub(crate) fn from_facts(facts: prev_windows::files::Facts) -> Self {
        Self {
            len: facts.len,
            dev: facts.volume,
            ino: facts.id,
            mtime_sec: facts.modified_sec,
            mtime_nsec: facts.modified_nsec,
        }
    }

    fn facts(&self) -> prev_windows::files::Facts {
        prev_windows::files::Facts {
            len: self.len,
            volume: self.dev,
            id: self.ino,
            modified_sec: self.mtime_sec,
            modified_nsec: self.mtime_nsec,
            links: 1,
        }
    }

    /// For a file on a drive that does not number its files, a mark of all
    /// it held, to keep with its identity when Cove closes.
    pub fn mark(&self) -> Option<u64> {
        (self.dev == 0)
            .then(|| prev_windows::files::mark(&self.facts()))
            .flatten()
    }

    /// Takes back a [`FileIdentity::mark`] kept in an earlier run. A file
    /// Cove had only listed, such as a photo nobody looked at, has none.
    pub fn marked(self, mark: Option<u64>) -> Self {
        if let Some(mark) = mark {
            prev_windows::files::kept(&self.facts(), mark);
        }
        self
    }

    /// Checks the file opened as well as its name. The name alone could
    /// point elsewhere while reading and then be restored.
    pub fn read_current(&self, path: &Path) -> io::Result<Vec<u8>> {
        use std::io::Read;
        self.require(Self::of_path(path)?)?;
        let mut file = fs::File::open(path)?;
        let check = |file: &fs::File| self.require(Self::of_file(file)?);
        check(&file)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        check(&file)?;
        self.require_at(path)?;
        Ok(bytes)
    }

    /// Refuses if the path disappeared or now holds another revision.
    pub fn require_at(&self, path: &Path) -> io::Result<()> {
        let found = Self::looked(path, prev_windows::files::known(path));
        self.require(found.and_then(Self::unless_link)?)
    }

    /// Whether `path` still seems to hold this revision, for showing it. To
    /// know a file on a stick for certain, [`FileIdentity::require_at`] reads
    /// it whole, which is for whoever writes it, moves it or hands it on, and
    /// never for the window's thread.
    pub fn seems_at(&self, path: &Path) -> bool {
        if prev_windows::files::doubtful(&self.facts()) {
            return false;
        }
        Self::of_path(path).is_ok_and(|found| found == *self)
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
    let identity = written(&file)?;
    drop(file);
    identity.require_at(&probe)?;
    fs::remove_file(probe)
}

/// Replaces `path` with `contents` so readers see either the old or the new
/// file, never a partial one. An existing file keeps its date created, its
/// download mark and its tags.
pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    crate::WRITES.lock().unwrap().push(path.to_owned());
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
    expected: LazyLock<Agreed, Box<dyn FnOnce() -> Agreed + Send>>,
}

type Agreed = io::Result<Option<FileIdentity>>;

/// The one look at the file an export may replace.
enum Look {
    Seen(io::Result<(fs::Metadata, FileIdentity)>),
    Held(io::Result<fs::File>),
}

impl std::ops::Deref for ExportTarget {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.path
    }
}

impl ExportTarget {
    pub fn capture(path: PathBuf) -> Self {
        // One look decides: what comes to this name after it was never agreed
        // to. A number tells a file from any other. On a stick only all it
        // holds does, so there the look is at the file held open: no other
        // program can change it or put another in its place meanwhile.
        let numbered = path
            .parent()
            .is_some_and(prev_windows::files::folder_numbers_files);
        let look = if numbered {
            Look::Seen(FileIdentity::seen(&path))
        } else {
            Look::Held(prev_windows::files::open_steady(&path))
        };
        #[cfg(test)]
        if let Some(meanwhile) = tests::ONCE_LOOKED.take() {
            meanwhile(&path);
        }
        let agreed: Agreed = match look {
            Look::Seen(Ok((meta, seen))) if meta.is_file() && seen.dev != 0 => Ok(Some(seen)),
            // It stays held until it has been read. Whoever writes waits for
            // that, not the window.
            Look::Held(Ok(file)) if file.metadata().is_ok_and(|meta| meta.is_file()) => {
                let read = std::thread::spawn(move || FileIdentity::of_file(&file).map(Some));
                let expected = Box::new(move || {
                    read.join()
                        .map_err(|_| io::Error::other("The file could not be read."))?
                });
                return Self {
                    path,
                    expected: LazyLock::new(expected),
                };
            }
            Look::Seen(Ok(_)) | Look::Held(Ok(_)) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Choose a regular file for the export.",
            )),
            Look::Seen(Err(error)) | Look::Held(Err(error))
                if error.kind() == io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Look::Seen(Err(error)) => Err(error),
            Look::Held(Err(error)) => Err(in_use(&path, error)),
        };
        Self {
            path,
            expected: LazyLock::new(Box::new(|| agreed)),
        }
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
    let temp_path = temp_sibling(path);
    // Only enter cleanup after we actually acquired this temporary name.
    let mut file = fs::File::create_new(&temp_path)?;
    let result = (|| {
        file.write_all(contents)?;
        file.sync_all()?;
        let identity = written(&file)?;
        drop(file);
        if let Some(validate) = validate {
            let staged = fs::read(&temp_path)?;
            if staged != contents {
                return Err(io::Error::other("The copy did not match the data written."));
            }
            validate(&staged)?;
            identity.require_at(&temp_path)?;
        }
        // Refuses a name that is taken.
        prev_windows::files::move_new(&temp_path, path)?;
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
    expected: Option<&FileIdentity>,
) -> io::Result<FileIdentity> {
    crate::paths::refuse_real_folder_in_tests(path);
    if let Some(expected) = expected {
        expected.require_at(path)?;
    }
    let existing = fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| !metadata.is_symlink());
    let temp_path = temp_sibling(path);
    let mut file = fs::File::create_new(&temp_path)?;
    let mut cleanup = true;
    let result = (|| {
        file.write_all(contents)?;
        if let Some(existing) = existing {
            keep_created(&file, &existing)?;
            prev_windows::files::copy_streams(path, &temp_path)?;
        }
        file.sync_all()?;
        let identity = written(&file)?;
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
            return Ok(identity);
        }
        rename_over(&temp_path, path)?;
        Ok(identity)
    })();
    if result.is_err() && cleanup {
        let _ = fs::remove_file(&temp_path);
    }
    result
}

/// The identity of a file just written and synced, as its name will show it
/// once closed.
pub(crate) fn written(file: &fs::File) -> io::Result<FileIdentity> {
    prev_windows::files::wrote(file).map(FileIdentity::from_facts)
}

fn keep_created(file: &fs::File, existing: &fs::Metadata) -> io::Result<()> {
    use std::os::windows::fs::FileTimesExt;
    if existing.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is marked Read-only",
        ));
    }
    if let Ok(created) = existing.created() {
        let _ = file.set_times(fs::FileTimes::new().set_created(created));
    }
    Ok(())
}

pub(crate) fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    prev_windows::files::move_over(from, to).map_err(|error| in_use(to, error))
}

/// Windows says only "Access is denied" of a file another program has open.
fn in_use(path: &Path, error: io::Error) -> io::Error {
    if !prev_windows::files::refused(&error) {
        return error;
    }
    let name = path.file_name().unwrap_or(path.as_os_str());
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{} is open in another program. Close it there, then try again.",
            Path::new(name).display()
        ),
    )
}

/// Whether a drive cannot replace a file in one step. It says
/// ERROR_INVALID_FUNCTION (1), ERROR_NOT_SUPPORTED (50) or, on some servers,
/// ERROR_UNABLE_TO_REMOVE_REPLACED (1175): nothing has moved.
fn unsupported(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Unsupported
        || matches!(error.raw_os_error(), Some(1 | 50 | 1175))
}

/// Puts `staged` in the place of `path`, and says where the file `path` had
/// is now.
fn swap(staged: &Path, path: &Path) -> io::Result<PathBuf> {
    #[cfg(test)]
    if tests::NO_SWAP.get() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let aside = temp_sibling(path);
    prev_windows::files::exchange(staged, path, &aside).map_err(|error| in_use(path, error))?;
    Ok(aside)
}

// Without exchange, leave the old revision recoverable beside the file
// until the verified new one owns the name. Never fill an occupied name.
fn replace_exclusively(
    staged: &Path,
    path: &Path,
    expected: &FileIdentity,
    candidate: &FileIdentity,
) -> io::Result<()> {
    use prev_windows::files::move_new;
    let backup = temp_sibling(path);
    move_new(path, &backup)?;
    let publish = expected
        .require_at(&backup)
        .and_then(|()| candidate.require_at(staged))
        .and_then(|()| move_new(staged, path))
        .and_then(|()| candidate.require_at(path));
    if let Err(error) = publish {
        if move_new(&backup, path).is_err() {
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
    let mut before = match swap(staged, path) {
        Ok(before) => before,
        Err(error) => {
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
    };
    if expected.require_at(&before).is_ok() && candidate.require_at(path).is_ok() {
        let _ = fs::remove_file(before);
        return Ok(());
    }
    // No blind cleanup after a race. A second external change or a failed
    // rollback leaves the displaced file available for recovery.
    if candidate.require_at(path).is_ok()
        && let Ok(ours) = swap(&before, path)
    {
        if candidate.require_at(&ours).is_ok() {
            let _ = fs::remove_file(ours);
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The file changed during saving. Cove restored the other file.",
            ));
        }
        before = ours;
    }
    Err(io::Error::other(format!(
        "The file changed again during saving. Check the preserved file at {}.",
        before.display()
    )))
}

/// A name of its own beside `path`. A name can have 255 letters, so a long
/// document's is cut short here to leave room for the rest.
fn temp_sibling(path: &Path) -> PathBuf {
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
        /// Runs as soon as Cove has looked at the file agreed to.
        pub(super) static ONCE_LOOKED: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    }

    #[test]
    fn copy_keeps_a_different_file_that_arrived_after_the_picker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy.md");
        for existed in [false, true] {
            let picked = ExportTarget::capture(path.clone());
            if existed {
                // On a stick nobody can move it until Cove has read it.
                picked.expected().unwrap();
                fs::rename(&path, dir.path().join("previous.md")).unwrap();
            }
            // Twice the same would be one file, as far as a USB stick can tell.
            let work = format!("other work, there before: {existed}");
            fs::write(&path, &work).unwrap();
            assert_eq!(
                picked.write(b"grade").unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), work);
        }
    }

    /// A file of the same length and date, put in place of the one agreed to
    /// and different in the middle only. A stick numbers neither.
    #[test]
    fn an_export_leaves_a_file_alike_but_for_its_middle_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quiz.pdf");
        let quiz = |grade: &[u8]| [&[b' '; 9_000], grade, &[b' '; 9_000]].concat();
        fs::write(&path, quiz(b"81")).unwrap();
        let date = fs::metadata(&path).unwrap().modified().unwrap();
        let picked = ExportTarget::capture(path.clone());
        // Nobody gets at it before Cove knows what it held.
        let started = std::time::Instant::now();
        while let Err(error) = fs::remove_file(&path) {
            assert!(prev_windows::files::shut(&error), "{error}");
            assert!(started.elapsed().as_secs() < 20, "never let go");
            std::thread::yield_now();
        }
        fs::write(&path, quiz(b"99")).unwrap();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(date).unwrap();
        drop(file);
        assert!(picked.write(b"export").is_err());
        assert_eq!(fs::read(&path).unwrap(), quiz(b"99"));
        // The file agreed to is replaced, as asked.
        fs::write(&path, b"another quiz").unwrap();
        ExportTarget::capture(path.clone())
            .write(b"export")
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"export");
    }

    /// Held from the look on where the drive does not number files, and told
    /// from the other by its number where it does.
    #[test]
    fn an_export_leaves_a_file_swapped_in_right_after_the_look_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quiz.pdf");
        fs::write(&path, b"quiz 81").unwrap();
        let numbered = prev_windows::files::folder_numbers_files(dir.path());
        ONCE_LOOKED.set(Some(|path| {
            match fs::rename(path, path.with_file_name("kept.pdf")) {
                Ok(()) => fs::write(path, b"quiz 99").unwrap(),
                Err(error) => assert!(prev_windows::files::shut(&error), "{error}"),
            }
        }));
        let export = ExportTarget::capture(path.clone()).write(b"export");
        assert_eq!(dir.path().join("kept.pdf").exists(), numbered);
        let left: &[u8] = if numbered { b"quiz 99" } else { b"export" };
        assert_eq!(fs::read(&path).unwrap(), left);
        assert_eq!(export.is_err(), numbered);
    }

    /// Another program that has the file to itself can put another in its
    /// place as it lets go.
    #[test]
    fn an_export_leaves_a_file_swapped_in_behind_a_lock_alone() {
        use std::os::windows::fs::OpenOptionsExt;
        thread_local! {
            static LOCK: std::cell::Cell<Option<fs::File>> = const { std::cell::Cell::new(None) };
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quiz.pdf");
        fs::write(&path, b"quiz 81").unwrap();
        let alone = fs::File::options().read(true).share_mode(0).open(&path);
        LOCK.set(Some(alone.unwrap()));
        ONCE_LOOKED.set(Some(|path| {
            drop(LOCK.take());
            fs::rename(path, path.with_file_name("kept.pdf")).unwrap();
            fs::write(path, b"quiz 99").unwrap();
        }));
        assert!(
            ExportTarget::capture(path.clone())
                .write(b"export")
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"quiz 99");
    }

    #[test]
    fn an_export_to_a_new_name_leaves_a_file_that_comes_there_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quiz.pdf");
        ONCE_LOOKED.set(Some(|path| fs::write(path, b"other work").unwrap()));
        let export = ExportTarget::capture(path.clone()).write(b"export");
        assert_eq!(export.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"other work");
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
        assert!(!opened.seems_at(&path));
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

    use std::os::windows::fs::symlink_file as symlink;

    #[test]
    fn replacing_a_file_with_a_link_to_it_cannot_pass_a_guarded_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grade");
        let real = dir.path().join("original");
        let expected = write_create_new(&path, b"initial").unwrap();
        fs::rename(&path, &real).unwrap();
        symlink(&real, &path).expect("links, which this drive may lack");
        assert!(expected.require_at(&path).is_err());
        assert!(write_if_unchanged(&path, b"changed", Some(&expected)).is_err());
        assert!(path.is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"initial");
        let written = write_if_unchanged(&real, b"saved", Some(&expected)).unwrap();
        written.require_at(&real).unwrap();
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

    /// Drives round dates, a stick by up to two seconds, and some only once
    /// the file is put away. Cove's own save must never look like another
    /// program's for that.
    #[test]
    fn a_saved_file_is_known_again_later() {
        let dir = tempfile::tempdir().unwrap();
        let mut files: Vec<_> = (0..16)
            .map(|n| {
                let path = dir.path().join(format!("{n}.pdf"));
                let saved = write_if_unchanged(&path, b"0", None).unwrap();
                (path, saved)
            })
            .collect();
        for round in 1..=3 {
            for (n, (path, saved)) in files.iter_mut().enumerate() {
                std::thread::sleep(std::time::Duration::from_millis(n as u64 % 7));
                let contents = format!("{round} {}", "longer".repeat(n * 400));
                *saved = write_if_unchanged(path, contents.as_bytes(), Some(saved)).unwrap();
                assert_eq!(&FileIdentity::of_path(path).unwrap(), saved, "{round} {n}");
            }
            for wait in [30, 1200] {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                for (path, saved) in &files {
                    let now = FileIdentity::of_path(path).unwrap();
                    assert_eq!(&now, saved, "{round}, {wait} ms later");
                }
            }
        }
    }

    /// FAT32 counts time in steps of two seconds.
    #[test]
    fn quick_saves_apart_only_in_the_middle_are_all_known() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Notes.md");
        let text = |grade| format!("{0}{grade}{0}", "a".repeat(10_000));
        let mut saved = write_create_new(&path, text('A').as_bytes()).unwrap();
        for grade in ['B', 'C', 'D'] {
            saved = write_if_unchanged(&path, text(grade).as_bytes(), Some(&saved)).unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), text('D'));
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
        let held = held(&path);
        let error = write_checked(&path, b"third").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            error
                .to_string()
                .contains("copy.png is open in another program")
        );
        drop(held);
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(left.len(), 1, "no temp files left behind");
    }

    /// `path`, open in a program that lets no one else near it.
    pub(super) fn held(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        let mut alone = fs::OpenOptions::new();
        alone.read(true).share_mode(0).open(path).unwrap()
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

    /// The download mark and tags of a file are kept beside its text.
    #[test]
    fn a_guarded_write_keeps_the_download_mark_and_date_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("submission.pdf");
        fs::write(&path, b"old").unwrap();
        let mark = dir.path().join("submission.pdf:Zone.Identifier");
        fs::write(&mark, b"[ZoneTransfer]\r\nZoneId=3").expect("tags, which this drive may lack");
        let created = fs::metadata(&path).unwrap().created().unwrap();
        let opened = FileIdentity::of_path(&path).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let saved = write_if_unchanged(&path, b"graded", Some(&opened)).unwrap();
        saved.require_at(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"graded");
        assert_eq!(fs::read(&mark).unwrap(), b"[ZoneTransfer]\r\nZoneId=3");
        assert_eq!(fs::metadata(&path).unwrap().created().unwrap(), created);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_read_only_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.pdf");
        fs::write(&path, b"old").unwrap();
        let opened = FileIdentity::of_path(&path).unwrap();
        let mut locked = fs::metadata(&path).unwrap().permissions();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked.clone()).unwrap();
        let error = write_if_unchanged(&path, b"new", Some(&opened)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "one attribute, for everyone"
        )]
        locked.set_readonly(false);
        fs::set_permissions(&path, locked).unwrap();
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
fn property_p6_guarded_writes_resist_external_changes() {
    use std::os::windows::fs::symlink_file as symlink;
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
                if let Err(error) = symlink(&other, &path) {
                    assert!(unsupported(&error), "only a stick has no links: {error}");
                    continue;
                }
            }
            _ => {}
        }
        let held = (mode == 3).then(|| tests::held(&path));
        let result = write_if_unchanged(&path, &new, Some(&identity));
        drop(held);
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
