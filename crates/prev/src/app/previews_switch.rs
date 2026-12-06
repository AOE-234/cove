//! The Settings switch for previews of recent files, kept in a tiny file of
//! its own beside the settings file, so the settings file never has to
//! know about it.
//!
//! A missing `recent-previews` file in an existing settings folder defaults
//! to on. A short regular file saying `on` explicitly enables previews.
//! Explicit `off`, an invalid entry and a read error all disable previews.
//! The reader opens regular files without following links or waiting, and
//! reads only a few bytes.
//!
//! Flipping the switch atomically writes `on\n` or `off\n`.

use std::fs;
#[cfg(target_os = "macos")]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The file's name, in the folder that holds the settings file.
const FILE_NAME: &str = "recent-previews";

/// The longest file read; `on` with a line ending or spaces fits easily.
#[cfg(target_os = "macos")]
const MOST_BYTES: u64 = 16;

/// Where the switch is kept: beside the settings file, in prev's own
/// folder (`~/Library/Application Support/prev-dev` on macOS).
pub fn default_path() -> Option<PathBuf> {
    prev_store::paths::config_dir().map(|dir| dir.join(FILE_NAME))
}

/// Whether the switch at `path` is on. Only macOS has previews of recent
/// files, so elsewhere it is always off and nothing is read.
pub fn is_on(path: &Path) -> bool {
    read(path).is_ok_and(|choice| choice.enabled)
}

#[derive(Default)]
struct Choice {
    enabled: bool,
    explicit: bool,
}

/// A missing choice in a known folder defaults to on. If the entry
/// changes between inspection and open, the read fails closed.
#[cfg(target_os = "macos")]
fn read(path: &Path) -> io::Result<Choice> {
    match fs::symlink_metadata(path) {
        Ok(seen) => look(path, seen),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let enabled = match fs::metadata(parent(path)) {
                Ok(folder) => folder.is_dir(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(error) => return Err(error),
            };
            Ok(Choice {
                enabled,
                explicit: false,
            })
        }
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "macos")]
fn look(path: &Path, seen: fs::Metadata) -> io::Result<Choice> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    // A replaced entry must neither block on a pipe nor follow a link.
    const O_NONBLOCK: i32 = 0x0004;
    const O_NOFOLLOW: i32 = 0x0100;

    if !seen.file_type().is_file() || seen.len() > MOST_BYTES {
        return Ok(Choice::default());
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)?;
    // Still the regular file looked at, not something swapped in since.
    let opened = file.metadata()?;
    if !opened.file_type().is_file() || opened.dev() != seen.dev() || opened.ino() != seen.ino() {
        return Ok(Choice::default());
    }
    let mut bytes = Vec::new();
    file.take(MOST_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Ok(Choice::default());
    }
    Ok(match std::str::from_utf8(&bytes).map(str::trim) {
        Ok("on") => Choice {
            enabled: true,
            explicit: true,
        },
        Ok("off") => Choice {
            enabled: false,
            explicit: true,
        },
        _ => Choice::default(),
    })
}

#[cfg(not(target_os = "macos"))]
fn read(_path: &Path) -> io::Result<Choice> {
    Ok(Choice {
        enabled: false,
        explicit: true,
    })
}

/// Why a flip of the switch did not take.
#[derive(Debug)]
pub struct Failed {
    pub error: io::Error,
    /// What the file says now, and so what the next launch will read,
    /// when that could be found out.
    pub now: Option<bool>,
}

/// Turns the switch at `path` on or off. Reports success after writing,
/// syncing and reading back the choice.
pub fn set(path: &Path, on: bool) -> Result<(), Failed> {
    let done = write_choice(path, on);
    let now = read(path);
    match (done, now) {
        (Ok(()), Ok(now)) if now.explicit && now.enabled == on => Ok(()),
        (Ok(()), Ok(now)) => Err(Failed {
            error: io::Error::other(format!(
                "{} did not keep the requested choice",
                path.display()
            )),
            now: Some(now.enabled),
        }),
        // Done, but it cannot be read back: what it says is not known.
        (Ok(()), Err(error)) => Err(Failed { error, now: None }),
        (Err(error), now) => Err(Failed {
            error,
            now: now.ok().map(|choice| choice.enabled),
        }),
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn write_choice(path: &Path, on: bool) -> io::Result<()> {
    let parent = parent(path);
    // Acquire the directory before the change, so an inaccessible directory
    // cannot produce a successful but unconfirmed durable choice.
    let directory = fs::File::open(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(if on { b"on\n" } else { b"off\n" })?;
    if let Ok(metadata) = fs::symlink_metadata(path)
        && metadata.is_file()
    {
        temp.as_file().set_permissions(metadata.permissions())?;
    }
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    directory.sync_all()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn switch() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        (dir, path)
    }

    #[test]
    fn missing_or_a_short_regular_file_saying_on_is_on() {
        let (dir, path) = switch();
        assert!(is_on(&path), "no file");
        for (content, on) in [
            (&b"on"[..], true),
            (b"on\n", true),
            (b"  on \r\n", true),
            (b"\ton\t", true),
            (b"", false),
            (b"On", false),
            (b"ON\n", false),
            (b"true", false),
            (b"1", false),
            (b"on on", false),
            (b"off", false),
            (b"off\n", false),
            (b"  off ", false),
            (b"Off", false),
            (b"OFF", false),
            (b"o\0n", false),
            (b"\xff\xfeon", false),
            (b"on              \n", false),
        ] {
            fs::write(&path, content).unwrap();
            assert_eq!(is_on(&path), on, "{content:?}");
        }
        // Too long, even when it trims to on.
        let mut long = b"on".to_vec();
        long.extend([b' '; MOST_BYTES as usize]);
        fs::write(&path, &long).unwrap();
        assert!(!is_on(&path));

        // A link to a file that says on.
        fs::remove_file(&path).unwrap();
        let target = dir.path().join("elsewhere");
        fs::write(&target, b"on").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(!is_on(&path), "a link");
        fs::remove_file(&path).unwrap();

        // A folder.
        fs::create_dir(&path).unwrap();
        fs::write(path.join("on"), b"on").unwrap();
        assert!(!is_on(&path), "a folder");
    }

    /// A pipe with no writer would make an ordinary open wait for ever;
    /// the look before opening sees it is not a regular file, and the
    /// open itself would not wait either.
    #[test]
    fn a_pipe_is_off_at_once() {
        let (_dir, path) = switch();
        let made = std::process::Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        let started = std::time::Instant::now();
        assert!(!is_on(&path));
        // The flags themselves: opening the pipe does not wait, and the
        // opened file is not a regular one.
        use std::os::unix::fs::OpenOptionsExt;
        let opened = fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0004 | 0x0100)
            .open(&path)
            .unwrap();
        assert!(!opened.metadata().unwrap().file_type().is_file());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn the_no_follow_flag_refuses_a_link() {
        use std::os::unix::fs::OpenOptionsExt;
        let (dir, path) = switch();
        let target = dir.path().join("elsewhere");
        fs::write(&target, b"on").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        let opened = fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0100)
            .open(&path);
        assert!(opened.is_err());
    }

    #[test]
    fn flipping_writes_only_the_switch() {
        let (dir, path) = switch();
        let settings = dir.path().join("prev.toml");
        let text = b"# kept as it is\nrecent-previews = true\ntheme = 'dark'\n";
        fs::write(&settings, text).unwrap();

        set(&path, true).unwrap();
        assert!(is_on(&path));
        assert_eq!(fs::read(&path).unwrap(), b"on\n");
        set(&path, true).unwrap();
        assert!(is_on(&path));
        set(&path, false).unwrap();
        assert!(!is_on(&path));
        assert_eq!(fs::read(&path).unwrap(), b"off\n");
        set(&path, false).unwrap();

        assert_eq!(fs::read(&settings).unwrap(), text);
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["prev.toml", "recent-previews"]);
    }

    /// Turning it on over a link replaces the link with the switch itself,
    /// and leaves the file the link pointed to alone.
    #[test]
    fn turning_on_over_a_link_replaces_the_link() {
        let (dir, path) = switch();
        let target = dir.path().join("elsewhere");
        fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        set(&path, true).unwrap();
        assert!(is_on(&path));
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn a_failed_write_leaves_the_switch_off() {
        // A folder where the file goes cannot be replaced by it.
        let (_dir, path) = switch();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), b"on").unwrap();
        let failed = set(&path, true).unwrap_err();
        assert_eq!(failed.now, Some(false));
        assert!(!is_on(&path));
        // An explicit off choice cannot replace the folder either.
        let failed = set(&path, false).unwrap_err();
        assert_eq!(failed.now, Some(false));

        // An off choice in a folder that cannot be written to.
        let (dir, path) = switch();
        let mut permissions = fs::metadata(dir.path()).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o555);
        fs::set_permissions(dir.path(), permissions.clone()).unwrap();
        let failed = set(&path, false).unwrap_err();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        fs::set_permissions(dir.path(), permissions).unwrap();
        assert_eq!(failed.now, Some(true));
        assert!(is_on(&path));

        // A missing folder.
        let (dir, _) = switch();
        let path = dir.path().join("gone").join(FILE_NAME);
        assert_eq!(set(&path, true).unwrap_err().now, Some(false));
        assert!(!is_on(&path));
    }

    #[test]
    fn a_write_only_directory_cannot_acknowledge_a_durable_change() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, path) = switch();
        set(&path, true).unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
        let result = set(&path, false);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(result.unwrap_err().now, Some(true));
        assert!(is_on(&path));
    }

    /// Turning it off when it cannot be written says so, and the switch
    /// stays on, as the file still says.
    #[test]
    fn a_failed_off_write_leaves_the_switch_on() {
        let (dir, path) = switch();
        set(&path, true).unwrap();
        let mut permissions = fs::metadata(dir.path()).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o555);
        fs::set_permissions(dir.path(), permissions.clone()).unwrap();
        let failed = set(&path, false).unwrap_err();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        fs::set_permissions(dir.path(), permissions).unwrap();
        assert_eq!(failed.now, Some(true));
        assert!(is_on(&path));
    }

    /// The reviewer's case (f579b0a, finding 5): on, then the folder made
    /// unreadable, then off. The write fails and the file cannot be
    /// looked at, so it is not known what the next launch will read: the
    /// failure is said, and nothing claims the switch is off. Once the
    /// folder can be read again, the file still says on.
    #[test]
    fn turning_off_in_an_unreadable_folder_is_a_failure() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _) = switch();
        let folder = dir.path().join("config");
        fs::create_dir(&folder).unwrap();
        let path = folder.join(FILE_NAME);
        set(&path, true).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let result = set(&path, false);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        let failed = result.unwrap_err();
        assert_eq!(failed.now, None, "{failed:?}");
        assert!(is_on(&path));
        // With the folder readable again, turning off works.
        set(&path, false).unwrap();
        assert!(!is_on(&path));
        assert_eq!(fs::read(&path).unwrap(), b"off\n");
    }
}
