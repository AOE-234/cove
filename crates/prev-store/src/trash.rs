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

/// Moves the file at `path` to the Trash, if it is still `expected` (when
/// given). Gives where it went in the Trash, when the system says.
pub fn move_to_trash(
    path: &Path,
    expected: Option<&FileIdentity>,
) -> Result<Option<PathBuf>, Refusal> {
    paths::refuse_real_folder_in_tests(path);
    let Ok(found) = FileIdentity::of_path(path) else {
        return Err(Refusal::Missing);
    };
    if expected.is_some_and(|expected| *expected != found) {
        return Err(Refusal::Replaced);
    }
    system_trash(path)
}

#[cfg(target_os = "macos")]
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

#[cfg(not(target_os = "macos"))]
fn system_trash(_path: &Path) -> Result<Option<PathBuf>, Refusal> {
    Err(Refusal::Failed(
        "Move to Trash is not available on this system".into(),
    ))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// A file in the Trash this test put there, removed again at the end
    /// even when the test fails, so the person's Trash is left as it was.
    struct Trashed(Option<PathBuf>);

    impl Drop for Trashed {
        fn drop(&mut self) {
            if let Some(path) = self.0.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }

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
        let landed = Trashed(landed);
        let in_trash = landed.0.clone().expect("the system names where it went");
        assert!(!path.exists(), "the file left its folder");
        assert!(
            in_trash
                .components()
                .any(|part| part.as_os_str() == ".Trash")
                || in_trash.to_string_lossy().contains("/.Trashes/"),
            "it went to the Trash, not elsewhere: {}",
            in_trash.display()
        );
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
        assert_eq!(move_to_trash(&path, None), Err(Refusal::Missing));
    }
}
