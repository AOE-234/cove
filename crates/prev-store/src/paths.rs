//! Where prev keeps its own files: the XDG base directories, on Windows
//! `%APPDATA%` and `%LOCALAPPDATA%`, and on macOS `~/Library`.

use std::env;
use std::path::{Component, Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// Set when built by `scripts/install.sh`. Every other build is a
/// development build, which keeps its own settings, data and instance
/// socket so it never disturbs the installed copy.
pub const PRODUCTION: bool = option_env!("PREV_PRODUCTION").is_some();

const APP_DIR: &str = if PRODUCTION { "prev" } else { "prev-dev" };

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
/// `$TMPDIR/prev-test-folders-<process>`. The first time it is needed, the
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
        let is_folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink());
        if is_folder && process != std::process::id() && !process_is_running(process) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether process `process` still runs. When that cannot be told, it is
/// taken to be running, so its folder is kept.
#[cfg(unix)]
fn process_is_running(process: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &process.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()
        .is_none_or(|status| status.success())
}

#[cfg(not(unix))]
fn process_is_running(_process: u32) -> bool {
    true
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

#[cfg(not(any(windows, target_os = "macos")))]
fn real_xdg_dir(variable: &str, fallback_under_home: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home().map(|home| home.join(fallback_under_home)))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn xdg_dir(variable: &str, fallback_under_home: &str) -> Option<PathBuf> {
    real_xdg_dir(variable, fallback_under_home).map(for_this_build)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn real_folders_of(app: &str) -> Vec<PathBuf> {
    [
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_STATE_HOME", ".local/state"),
        ("XDG_CACHE_HOME", ".cache"),
    ]
    .into_iter()
    .filter_map(|(variable, fallback)| real_xdg_dir(variable, fallback))
    .flat_map(|dir| [dir.join(app), dir.join(format!("{app}.toml"))])
    .collect()
}

/// Window layouts stay local, even when the settings folder roams.
pub fn session_file() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("session.toml"))
}

/// A folder named by a Windows environment variable, such as `APPDATA`.
#[cfg(windows)]
fn real_known_dir(variable: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn known_dir(variable: &str) -> Option<PathBuf> {
    real_known_dir(variable).map(for_this_build)
}

#[cfg(windows)]
fn real_folders_of(app: &str) -> Vec<PathBuf> {
    ["APPDATA", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(real_known_dir)
        .map(|dir| dir.join(app))
        .collect()
}

/// The home folder: `$HOME`, or `%USERPROFILE%` on Windows.
pub fn home() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(variable).map(PathBuf::from)
}

/// `$XDG_CONFIG_HOME/prev`, where settings were kept before they moved
/// to `config_file`.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn config_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config").map(|dir| dir.join(APP_DIR))
}

/// `%APPDATA%\prev`, which also holds the settings file.
#[cfg(windows)]
pub fn config_dir() -> Option<PathBuf> {
    known_dir("APPDATA").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_CONFIG_HOME/prev.toml`, the settings file (`prev-dev.toml` for
/// development builds).
#[cfg(not(any(windows, target_os = "macos")))]
pub fn config_file() -> Option<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config").map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// `%APPDATA%\prev\prev.toml` (`prev-dev` for development builds).
#[cfg(windows)]
pub fn config_file() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(format!("{APP_DIR}.toml")))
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
    /// Under `$XDG_DATA_HOME/prev`: `signatures/`, `versions/` and
    /// `bookmarks.toml`.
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

/// `$XDG_DATA_HOME/prev`, for version history and signatures.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_STATE_HOME/prev`, for recent files and window state.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn state_dir() -> Option<PathBuf> {
    xdg_dir("XDG_STATE_HOME", ".local/state").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_CACHE_HOME/prev`, for files made for other apps, such as pages
/// dragged out as a PDF.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn cache_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CACHE_HOME", ".cache").map(|dir| dir.join(APP_DIR))
}

/// `%APPDATA%\prev`, roaming with the user, for version history and
/// signatures.
#[cfg(windows)]
pub fn data_dir() -> Option<PathBuf> {
    config_dir()
}

/// `%LOCALAPPDATA%\prev`, kept on this computer.
#[cfg(windows)]
pub fn state_dir() -> Option<PathBuf> {
    known_dir("LOCALAPPDATA").map(|dir| dir.join(APP_DIR))
}

/// `%LOCALAPPDATA%\prev\cache`.
#[cfg(windows)]
pub fn cache_dir() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("cache"))
}

/// `$XDG_RUNTIME_DIR/prev`, for the single instance socket. macOS has
/// no runtime folder; there it is under `$TMPDIR`, which macOS gives each
/// user.
pub fn runtime_dir() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR")
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| env::var_os("TMPDIR"))
                .flatten()
        })
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|dir| dir.join(APP_DIR))
}

/// `~/Library/Application Support/prev`, which holds the settings file,
/// data and state, as Mac apps keep theirs.
#[cfg(target_os = "macos")]
fn application_support() -> Option<PathBuf> {
    home().map(|home| for_this_build(home.join("Library/Application Support").join(APP_DIR)))
}

#[cfg(target_os = "macos")]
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

/// The folder the settings file sits in; on macOS it never moved.
#[cfg(target_os = "macos")]
pub fn config_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Application Support/prev/prev.toml`.
#[cfg(target_os = "macos")]
pub fn config_file() -> Option<PathBuf> {
    application_support().map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// `~/Library/Application Support/prev`, for version history and
/// signatures.
#[cfg(target_os = "macos")]
pub fn data_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Application Support/prev`, for recent files and window
/// state.
#[cfg(target_os = "macos")]
pub fn state_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Caches/prev`.
#[cfg(target_os = "macos")]
pub fn cache_dir() -> Option<PathBuf> {
    home().map(|home| for_this_build(home.join("Library/Caches").join(APP_DIR)))
}

/// `path` made absolute with links resolved, as `std::fs::canonicalize`
/// does, but in the form people know: on Windows without the `\\?\`
/// prefix it adds. `path` itself when it cannot be resolved.
pub fn canonical(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    simplify(resolved)
}

#[cfg(windows)]
fn simplify(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        path
    }
}

#[cfg(not(windows))]
fn simplify(path: PathBuf) -> PathBuf {
    path
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn canonical_paths_drop_the_verbatim_prefix() {
        assert_eq!(
            simplify(PathBuf::from(r"\\?\UNC\server\share\a.pdf")),
            PathBuf::from(r"\\server\share\a.pdf")
        );
        assert_eq!(
            simplify(PathBuf::from(r"\\?\C:\Users\me\a.pdf")),
            PathBuf::from(r"C:\Users\me\a.pdf")
        );
        assert_eq!(
            simplify(PathBuf::from(r"C:\a.pdf")),
            PathBuf::from(r"C:\a.pdf")
        );
    }
}

/// Problem 51: test runs kept saved versions in the person's real
/// `~/Library/Application Support/prev-dev/versions`. Every folder a test
/// build would use by default must be somewhere else.
#[cfg(all(test, target_os = "macos"))]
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
        // No process has this number: the highest macOS hands out is 99,998.
        let ended = temp.path().join(format!("{TEST_ROOT_PREFIX}4000000000"));
        let running = temp
            .path()
            .join(format!("{TEST_ROOT_PREFIX}{}", std::process::id()));
        let unrelated = temp.path().join(format!("{TEST_ROOT_PREFIX}notes"));
        for folder in [&ended, &running, &unrelated] {
            std::fs::create_dir_all(folder.join("Library")).unwrap();
        }
        remove_ended_test_roots(temp.path());
        assert!(!ended.exists());
        assert!(running.exists());
        assert!(unrelated.exists());
    }
}
