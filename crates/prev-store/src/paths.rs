//! Where Cove keeps its own files: under `%LOCALAPPDATA%`.

use std::env;
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// Reads a small file of Cove's own. Refuses links, pipes, oversized files
/// and a file replaced between listing and opening.
pub fn read_regular(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use crate::atomic::FileIdentity;
    use std::io::{Error, Read};
    let seen = path.symlink_metadata()?;
    if !seen.is_file() || seen.len() > limit {
        return Err(Error::other("Not a small regular file"));
    }
    let mut options = std::fs::OpenOptions::new();
    no_follow(&mut options);
    let file = options.read(true).open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || FileIdentity::of_file(&file)? != FileIdentity::of_listed(path, &seen) {
        return Err(Error::other("File changed before reading"));
    }
    let mut bytes = Vec::new();
    file.take(seen.len().saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != seen.len() {
        return Err(Error::other("File changed while reading"));
    }
    Ok(bytes)
}

/// Open the name itself, never what a link there leads to.
pub(crate) fn no_follow(options: &mut std::fs::OpenOptions) -> &mut std::fs::OpenOptions {
    prev_windows::files::no_follow(options)
}

/// Set in the Cove people install. Every other build is a development
/// build, which keeps its own settings, data and single-instance pipe so it
/// never disturbs the installed copy.
pub const PRODUCTION: bool = option_env!("PREV_PRODUCTION").is_some();

const APP_DIRS: [&str; 2] = ["Cove", "Cove Dev"];

pub const APP_DIR: &str = APP_DIRS[if PRODUCTION { 0 } else { 1 }];

/// The folder that holds each app's own folder, below the home folder.
pub const SUPPORT: &str = r"AppData\Local";

/// True in test builds: this crate's own tests, and every other crate's
/// tests through the `isolated-test-folders` feature their dev-dependencies
/// turn on. A test build keeps settings, version history, signatures,
/// bookmarks, recents and caches in a folder of its own under the temporary
/// folder, so no test can read or change the person's real ones, whether or
/// not the test remembered to point the stores elsewhere. App builds
/// (`cargo build`) never turn the feature on.
pub const ISOLATED_FOR_TESTS: bool = cfg!(any(test, feature = "isolated-test-folders"));

/// What a test build's own folder is called, before its process number.
const TEST_ROOT_PREFIX: &str = "prev-test-folders-";

/// A test build's stand-in for the home folder:
/// `%TEMP%\prev-test-folders-<process>`. The first time it is needed, the
/// folders of earlier test processes that have ended are removed, so test
/// runs do not pile up in the temporary folder.
fn test_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let temp = env::temp_dir();
        remove_ended_test_roots(&temp);
        temp.join(format!("{TEST_ROOT_PREFIX}{}", std::process::id()))
    })
}

fn remove_ended_test_roots(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(process) = name
            .to_str()
            .and_then(|name| name.strip_prefix(TEST_ROOT_PREFIX))
            .and_then(|number| number.parse::<u32>().ok())
        else {
            continue;
        };
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && process != std::process::id() && !process_is_running(process) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether process `process` still runs. When that cannot be told, it is
/// taken to be running, so its folder is kept.
fn process_is_running(process: u32) -> bool {
    prev_windows::system::is_running(process)
}

/// `path` for this build: unchanged in the app; in a test build, moved from
/// under the home folder to under the test build's own folder, keeping the
/// rest of it (`AppData\Local\Cove Dev`, say).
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

/// Stops a test the moment it would use one of the person's real Cove
/// folders, of either build, such as `%LOCALAPPDATA%\Cove\versions`. Does
/// nothing in the app.
pub fn refuse_real_folder_in_tests(path: &Path) {
    if !ISOLATED_FOR_TESTS {
        return;
    }
    let real = support()
        .into_iter()
        .flat_map(|support| APP_DIRS.map(|app| support.join(app)))
        .find(|real| path.starts_with(real));
    if let Some(real) = real {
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

/// The home folder, `%USERPROFILE%`.
pub fn home() -> Option<PathBuf> {
    env::var_os("USERPROFILE").map(PathBuf::from)
}

/// Where Cove keeps the user's data, as chosen in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    pub signatures: PathBuf,
    pub versions: PathBuf,
    pub bookmarks: PathBuf,
    pub note_folders: PathBuf,
}

impl Locations {
    /// In Cove's own folder: `signatures`, `versions`, `bookmarks.toml` and
    /// `note-folders.toml`.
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
        Some(home) if path.starts_with(&home) => {
            Path::new("~").join(path.strip_prefix(&home).unwrap_or(path))
        }
        _ => path.to_path_buf(),
    }
}

fn support() -> Option<PathBuf> {
    // An administrator can keep this folder on another drive.
    if let Some(local) = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(local);
    }
    home().map(|home| home.join(SUPPORT))
}

/// `%LOCALAPPDATA%\Cove`, which holds the settings file, data and state.
/// Saved versions are too big for the folder that roams.
fn own_folder() -> Option<PathBuf> {
    support().map(|support| for_this_build(support.join(APP_DIR)))
}

/// The folder the settings file sits in.
pub fn config_dir() -> Option<PathBuf> {
    own_folder()
}

/// `%LOCALAPPDATA%\Cove\Cove.toml`.
pub fn config_file() -> Option<PathBuf> {
    own_folder().map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// The folder version history and signatures are in.
pub fn data_dir() -> Option<PathBuf> {
    own_folder()
}

/// The folder recent files and window state are in.
pub fn state_dir() -> Option<PathBuf> {
    own_folder()
}

/// The folder for what Cove can make again.
pub fn cache_dir() -> Option<PathBuf> {
    own_folder().map(|dir| dir.join("Cache"))
}

/// `path` made absolute with links resolved, as `std::fs::canonicalize`
/// does, or `path` itself when it cannot be resolved. Without the `\\?\` it
/// adds, which people do not know and some programs refuse.
pub fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).map_or_else(
        |_| path.to_path_buf(),
        |whole| prev_windows::files::plain(&whole),
    )
}

/// Test runs once kept saved versions in the person's real folder. Every
/// folder a test build would use by default must be somewhere else.
#[cfg(test)]
mod real_folder_tests {
    use super::*;

    #[test]
    fn test_builds_never_default_to_the_real_prev_folders() {
        let real = support().expect("a folder for what apps keep");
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
                !path.starts_with(&real) || path.starts_with(test_root()),
                "a test build would use the real folder {}",
                path.display()
            );
        }
    }

    #[test]
    fn test_builds_keep_their_files_in_a_folder_of_their_own() {
        let versions = Locations::defaults().unwrap().versions;
        assert!(versions.starts_with(test_root()));
        assert!(versions.ends_with(Path::new(SUPPORT).join(APP_DIR).join("versions")));
        assert!(test_root().starts_with(env::temp_dir()));
    }

    #[test]
    #[should_panic(expected = "inside the person's real prev folder")]
    fn the_real_versions_folder_is_refused_in_tests() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(
            &home
                .join(SUPPORT)
                .join(APP_DIRS[1])
                .join("versions/0123456789abcdef"),
        );
    }

    #[test]
    #[should_panic(expected = "inside the person's real prev folder")]
    fn the_installed_builds_folder_is_refused_in_tests_too() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(&home.join(SUPPORT).join(APP_DIRS[0]).join("settings.toml"));
    }

    #[test]
    fn other_folders_are_not_refused() {
        let home = home().unwrap();
        refuse_real_folder_in_tests(&home.join(SUPPORT).join("prev-devices"));
        refuse_real_folder_in_tests(&home.join("Downloads/graded.pdf"));
        refuse_real_folder_in_tests(test_root());
    }

    #[test]
    fn folders_of_ended_test_processes_are_removed() {
        let temp = tempfile::tempdir().unwrap();
        // No process gets a number this high.
        let ended = temp.path().join(format!("{TEST_ROOT_PREFIX}4000000000"));
        let running = temp
            .path()
            .join(format!("{TEST_ROOT_PREFIX}{}", std::process::id()));
        let unrelated = temp.path().join(format!("{TEST_ROOT_PREFIX}notes"));
        for folder in [&ended, &running, &unrelated] {
            std::fs::create_dir_all(folder.join("AppData")).unwrap();
        }
        remove_ended_test_roots(temp.path());
        assert!(!ended.exists());
        assert!(running.exists());
        assert!(unrelated.exists());
    }
}
