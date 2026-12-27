//! Moving a file to the system Trash: never a permanent delete.
//!
//! macOS's own Trash is used (`NSFileManager trashItemAtURL`), which
//! records where the file came from, so Finder's Put Back restores it.
//! Before moving it, the file is checked against the revision Cove asked
//! about: a file another program replaced or removed since stays where it
//! is.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::atomic::FileIdentity;
use crate::paths;

/// Why a file was not moved to the Trash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Nothing is at the path any more.
    Missing,
    /// Another program replaced or changed the file since it was chosen.
    Replaced,
    /// The system would not move it; its own words.
    Failed(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str("it is no longer there"),
            Self::Replaced => formatter.write_str("another program changed it"),
            Self::Failed(reason) => formatter.write_str(reason),
        }
    }
}

/// The file's identity now, to hand back to [`move_to_trash`] later: what
/// the person was asked about.
pub fn identity(path: &Path) -> Option<FileIdentity> {
    FileIdentity::of_path(path).ok()
}

/// Moves the file at `path` to the Trash, if it is still `expected`.
/// A missing snapshot never authorizes moving a later arrival.
pub fn move_to_trash(
    path: &Path,
    expected: Option<&FileIdentity>,
) -> Result<Option<PathBuf>, Refusal> {
    paths::refuse_real_folder_in_tests(path);
    let Ok(found) = FileIdentity::of_path(path) else {
        return Err(Refusal::Missing);
    };
    if *expected.ok_or(Refusal::Missing)? != found {
        return Err(Refusal::Replaced);
    }
    system_trash(path)
}

// A killed test can leave files only in its own temporary home. The next
// test process reclaims that home along with its settings and versions.
#[cfg(any(test, feature = "isolated-test-folders"))]
pub fn isolated_destination(path: &Path) -> PathBuf {
    let folder = path.parent().and_then(Path::file_name).unwrap_or_default();
    paths::test_root()
        .join(".Trash")
        .join(folder)
        .join(path.file_name().unwrap())
}

#[cfg(any(test, feature = "isolated-test-folders"))]
fn system_trash(path: &Path) -> Result<Option<PathBuf>, Refusal> {
    let landed = isolated_destination(path);
    std::fs::create_dir_all(landed.parent().unwrap())
        .and_then(|()| crate::atomic::move_test_file(path, &landed))
        .map_err(|error| Refusal::Failed(error.to_string()))?;
    Ok(Some(landed))
}

#[cfg(not(any(test, feature = "isolated-test-folders")))]
fn system_trash(path: &Path) -> Result<Option<PathBuf>, Refusal> {
    use objc2::rc::Retained;
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let mut trashed: Option<Retained<NSURL>> = None;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, Some(&mut trashed))
        .map_err(|error| Refusal::Failed(error.localizedDescription().to_string()))?;
    Ok(trashed
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(folder: &Path, name: &str, text: &str) -> PathBuf {
        let path = folder.join(format!("cove-trash-probe-{}-{name}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_trashed_file_is_in_the_trash_and_can_be_put_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = probe(folder.path(), "kept.txt", "grade: A");
        let expected = identity(&path);
        let landed = move_to_trash(&path, expected.as_ref()).expect("moved to the Trash");
        let in_trash = landed.expect("the test Trash names where it went");
        assert!(!path.exists(), "the file left its folder");
        assert!(in_trash.starts_with(paths::test_root().join(".Trash")));
        assert_eq!(std::fs::read_to_string(&in_trash).unwrap(), "grade: A");
        // Put Back is a move from the Trash to where it was: the file is
        // whole and can return.
        std::fs::rename(&in_trash, &path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "grade: A");
    }

    #[test]
    fn a_replaced_file_stays_where_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let path = probe(folder.path(), "replaced.txt", "first");
        let asked = identity(&path).unwrap();
        // Another program writes a new file in its place.
        let other = folder.path().join("other");
        std::fs::write(&other, "second, longer").unwrap();
        std::fs::rename(&other, &path).unwrap();
        assert_eq!(move_to_trash(&path, Some(&asked)), Err(Refusal::Replaced));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second, longer");
    }

    #[test]
    fn a_missing_file_is_refused_without_touching_anything() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("gone.txt");
        let asked = identity(&path);
        assert_eq!(move_to_trash(&path, asked.as_ref()), Err(Refusal::Missing));
        std::fs::write(&path, "another file").unwrap();
        assert_eq!(move_to_trash(&path, asked.as_ref()), Err(Refusal::Missing));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "another file");
    }
}
