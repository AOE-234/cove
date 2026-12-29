//! Where prev keeps its own files, under `~/Library` on macOS.

use crate::atomic::FileIdentity;
use std::env;
use std::io::{Error, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// Read-only input for Start and window sessions. Refuse links, pipes,
/// oversized files and a file replaced between listing and opening.
pub fn read_regular(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let seen = path.symlink_metadata()?;
    if !seen.is_file() {
        return Err(Error::other("Not a regular file"));
    }
    read_revision(path, &FileIdentity::from_metadata(&seen), limit)
}

// O_NONBLOCK | O_NOFOLLOW on macOS.
pub(crate) const REGULAR_FILE_FLAGS: i32 = 0x0004 | 0x0100;

/// Read only the revision whose metadata the caller checked.
pub(crate) fn read_revision(
    path: &Path,
    expected: &FileIdentity,
    limit: u64,
) -> std::io::Result<Vec<u8>> {
    if expected.len > limit {
        return Err(Error::other("File is too large"));
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(REGULAR_FILE_FLAGS)
        .open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || FileIdentity::from_metadata(&opened) != *expected {
        return Err(Error::other("File changed before reading"));
    }
    let mut bytes = Vec::new();
    file.take(expected.len.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != expected.len {
        return Err(Error::other("File changed while reading"));
    }
    Ok(bytes)
}

/// Set by `PREV_PRODUCTION` for public builds. Every other build is a
/// development build, which keeps its own settings, data and instance
/// socket so it never disturbs the installed copy.
pub const PRODUCTION: bool = option_env!("PREV_PRODUCTION").is_some();

const APP_DIR: &str = if PRODUCTION { "prev" } else { "prev-dev" };

/// True in test builds: this crate's own tests, and every other crate's
/// tests through the `isolated-test-folders` feature their dev-dependencies
/// turn on. A test build keeps settings, version history, signatures,
/// bookmarks, recents and caches in a folder of its own under the temporary
/// folder, so no test can read or change the person's real ones, whether or
/// not the test remembered to point the stores elsewhere. A build of the app
/// alone never turns the feature on; `cargo build` with `--tests` or
/// `--all-targets` does.
pub const ISOLATED_FOR_TESTS: bool = cfg!(any(test, feature = "isolated-test-folders"));

const TEST_ROOT_PREFIX: &str = "prev-test-folders-";

/// A test build's stand-in for the home folder:
/// `$TMPDIR/prev-test-folders-<process>`. The first time it is needed, the
/// folders of earlier test processes that have ended are removed, so test
/// runs do not pile up in the temporary folder.
pub(super) fn test_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let temp = env::temp_dir();
        remove_folders_of_ended_processes(&temp, TEST_ROOT_PREFIX);
        temp.join(format!("{TEST_ROOT_PREFIX}{}", std::process::id()))
    })
}

/// Removes the folders in `parent` named `prefix` and the number of a process
/// that has ended. Links and any other name are left alone.
pub fn remove_folders_of_ended_processes(parent: &Path, prefix: &str) {
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if let Some(number) = name.to_str().and_then(|name| name.strip_prefix(prefix))
            && let Ok(process) = number.parse::<u32>()
            && process > 0
            && number == process.to_string()
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !process_is_running(process)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether process `process` still runs. When that cannot be told, it is
/// taken to be running, so its folder is kept.
#[expect(
    unsafe_code,
    reason = "Darwin kill with signal zero only checks existence"
)]
pub fn process_is_running(process: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    let Some(pid) = i32::try_from(process).ok().filter(|&pid| pid > 0) else {
        return false;
    };
    // SAFETY: a positive pid cannot select a group. Only ESRCH means gone.
    unsafe { kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() != Some(3) }
}

/// `path` for this build: unchanged in the app; in a test build, moved from
/// under the home folder to under the test build's own folder, keeping the
/// rest of it (`Library/Application Support/prev-dev`, say).
fn for_this_build(path: PathBuf) -> PathBuf {
    if !ISOLATED_FOR_TESTS {
        return path;
    }
    let below_home = home()
        .and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| {
            path.components()
                .filter(|part| matches!(part, Component::Normal(_)))
                .collect()
        });
    test_root().join(below_home)
}

/// The person's own prev folders, of both builds, where a test build must
/// never write.
fn real_folders() -> Vec<PathBuf> {
    ["prev", "prev-dev"]
        .into_iter()
        .flat_map(real_folders_of)
        .collect()
}

/// Stops a test the moment it would use one of the person's real prev
/// folders, such as `~/Library/Application Support/prev-dev/versions`. Does
/// nothing in the app.
pub fn refuse_real_folder_in_tests(path: &Path) {
    if !ISOLATED_FOR_TESTS {
        return;
    }
    if let Some(real) = real_folders()
        .into_iter()
        .find(|real| path.starts_with(real))
    {
        panic!(
            "a test tried to use {}, inside the person's real prev folder {}; \
             test builds keep their files under {}",
            path.display(),
            real.display(),
            test_root().display()
        );
    }
}

/// Window layouts stay local, even when the settings folder roams.
pub fn session_file() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("session.toml"))
}

/// The home folder (`$HOME`).
pub fn home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}

/// Where prev keeps the user's data, as chosen in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    pub signatures: PathBuf,
    pub versions: PathBuf,
    pub bookmarks: PathBuf,
    pub note_folders: PathBuf,
}

impl Locations {
    /// Signatures, versions, bookmarks and note folders in Application Support.
    ///
    /// A test build, this example included, gets a folder of its own
    /// instead of the person's:
    ///
    /// ```
    /// let home = prev_store::paths::home().unwrap();
    /// let defaults = prev_store::paths::Locations::defaults().unwrap();
    /// assert!(!defaults.versions.starts_with(&home), "{}", defaults.versions.display());
    /// ```
    pub fn defaults() -> Option<Self> {
        let data = data_dir()?;
        Some(Self {
            signatures: data.join("signatures"),
            versions: data.join("versions"),
            bookmarks: data.join("bookmarks.toml"),
            note_folders: data.join("note-folders.toml"),
        })
    }
}

static LOCATIONS: RwLock<Option<Locations>> = RwLock::new(None);

/// Sets where the stores keep their files, from the settings.
pub fn set_locations(locations: Locations) {
    *LOCATIONS
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(locations);
}

/// The locations in use: those set from the settings, or the defaults.
pub fn locations() -> Option<Locations> {
    let set = LOCATIONS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    set.or_else(Locations::defaults)
}

/// Replaces a leading `~` with the home folder.
pub fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), home()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

/// Writes paths under the home folder with `~`, for a readable file.
pub fn abbreviate_home(path: &Path) -> PathBuf {
    match home() {
        Some(home) if path.starts_with(&home) && home != Path::new("/") => {
            Path::new("~").join(path.strip_prefix(&home).unwrap_or(path))
        }
        _ => path.to_path_buf(),
    }
}

/// The instance and control sockets share macOS's per-user temporary folder.
pub fn runtime_dir() -> Option<PathBuf> {
    env::var_os("TMPDIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|dir| dir.join(APP_DIR))
}

/// `~/Library/Application Support/prev`, which holds the settings file,
/// data and state, as Mac apps keep theirs.
pub fn data_dir() -> Option<PathBuf> {
    home().map(|home| for_this_build(home.join("Library/Application Support").join(APP_DIR)))
}

fn real_folders_of(app: &str) -> Vec<PathBuf> {
    home()
        .map(|home| {
            vec![
                home.join("Library/Application Support").join(app),
                home.join("Library/Caches").join(app),
            ]
        })
        .unwrap_or_default()
}

pub use data_dir as config_dir;
pub use data_dir as state_dir;

#[cfg(any(test, feature = "isolated-test-folders"))]
thread_local! {
    static FOLDER_CHOICES: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Keeps this thread's Folder Bar choices in `dir`, so that tests running side
/// by side do not share them. App builds have no such switch.
#[cfg(any(test, feature = "isolated-test-folders"))]
pub fn keep_folder_choices_in(dir: Option<PathBuf>) {
    FOLDER_CHOICES.set(dir);
}

/// The Folder Bar's choices and checkmarks.
pub fn folder_choices_file() -> Option<PathBuf> {
    #[cfg(any(test, feature = "isolated-test-folders"))]
    let own = FOLDER_CHOICES.with_borrow(Clone::clone);
    #[cfg(not(any(test, feature = "isolated-test-folders")))]
    let own = None;
    Some(own.or_else(state_dir)?.join("folder-grading.json"))
}

/// `~/Library/Application Support/prev/prev.toml`.
pub fn config_file() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// `~/Library/Caches/prev`.
pub fn cache_dir() -> Option<PathBuf> {
    home().map(|home| for_this_build(home.join("Library/Caches").join(APP_DIR)))
}

/// `path` made absolute with links resolved, as `std::fs::canonicalize`
/// does, or `path` itself when it cannot be resolved.
pub fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Test runs kept saved versions in the person's real
/// `~/Library/Application Support/prev-dev/versions`. Every folder a test
/// build would use by default must be somewhere else.
#[cfg(test)]
mod real_folder_tests {
    use super::*;

    #[test]
    fn test_builds_never_default_to_the_real_prev_folders() {
        let home = home().expect("a home folder");
        let real = [
            home.join("Library/Application Support"),
            home.join("Library/Caches"),
        ];
        let defaults = Locations::defaults().expect("default locations");
        for path in [
            config_dir(),
            config_file(),
            data_dir(),
            state_dir(),
            cache_dir(),
            Some(defaults.signatures),
            Some(defaults.versions),
            Some(defaults.bookmarks),
            Some(defaults.note_folders),
        ]
        .into_iter()
        .flatten()
        {
            assert!(
                !real.iter().any(|folder| path.starts_with(folder)),
                "a test build would use the real folder {}",
                path.display()
            );
        }
    }

    #[test]
    fn test_builds_keep_their_files_in_a_folder_of_their_own() {
        let versions = Locations::defaults().unwrap().versions;
        assert!(versions.starts_with(test_root()));
        assert!(versions.ends_with("Library/Application Support/prev-dev/versions"));
        assert!(test_root().starts_with(env::temp_dir()));
    }

    #[test]
    #[should_panic(expected = "inside the person's real prev folder")]
    fn the_real_versions_folder_is_refused_in_tests() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(
            &home.join("Library/Application Support/prev-dev/versions/0123456789abcdef"),
        );
    }

    #[test]
    #[should_panic(expected = "inside the person's real prev folder")]
    fn the_installed_builds_folder_is_refused_in_tests_too() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(&home.join("Library/Application Support/prev/settings.toml"));
    }

    #[test]
    fn other_folders_are_not_refused() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(&home.join("Library/Application Support/prev-devices"));
        refuse_real_folder_in_tests(&home.join("Downloads/graded.pdf"));
        refuse_real_folder_in_tests(test_root());
    }

    #[test]
    fn folders_of_ended_test_processes_are_removed() {
        let temp = tempfile::tempdir().unwrap();
        assert!(process_is_running(std::process::id()));
        assert!(!process_is_running(0));
        assert!(!process_is_running(4_000_000_000));
        // No process has this number: the highest macOS hands out is 99,998.
        let ended = temp.path().join(format!("{TEST_ROOT_PREFIX}4000000000"));
        let running = temp
            .path()
            .join(format!("{TEST_ROOT_PREFIX}{}", std::process::id()));
        let unrelated = temp.path().join(format!("{TEST_ROOT_PREFIX}notes"));
        for folder in [&ended, &running, &unrelated] {
            std::fs::create_dir_all(folder.join("Library")).unwrap();
        }
        remove_folders_of_ended_processes(temp.path(), TEST_ROOT_PREFIX);
        assert!(!ended.exists());
        assert!(running.exists());
        assert!(unrelated.exists());
    }
}
