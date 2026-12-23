//! Moving a file to the Recycle Bin: never a permanent delete.
//!
//! The Recycle Bin records where the file came from, so its Restore puts it
//! back. Before moving it, the file is checked against the revision Cove
//! asked about: a file another program replaced or removed since stays
//! where it is.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use crate::atomic::FileIdentity;
use crate::paths;

/// Why a file was not moved to the Recycle Bin.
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

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::AlreadyExists => Self::Replaced,
            _ => Self::Failed(error.to_string()),
        }
    }
}

/// The file's identity now, to hand back to [`move_to_trash`] later: what
/// the person was asked about. A folder that has taken its name has none.
pub fn identity(path: &Path) -> Option<FileIdentity> {
    FileIdentity::of_path(path).ok().filter(|_| path.is_file())
}

/// Moves the file at `path` to the Recycle Bin, if it is still `expected`. With
/// nothing to know it by it stays. Gives where it went in the Recycle Bin, when
/// the system says.
pub fn move_to_trash(
    path: &Path,
    expected: Option<&FileIdentity>,
) -> Result<Option<PathBuf>, Refusal> {
    paths::refuse_real_folder_in_tests(path);
    FileIdentity::of_path(path)?;
    expected.ok_or(Refusal::Replaced)?.require_at(path)?;
    prev_windows::shell::recycle(path).map_err(|error| Refusal::Failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file in the Recycle Bin this test put there, removed again at the end
    /// even when the test fails, so the person's own is left as it was.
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
    fn a_recycled_file_is_in_the_bin_and_can_be_put_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = probe(folder.path(), "kept.txt", "grade: A");
        let expected = identity(&path);
        let landed = move_to_trash(&path, expected.as_ref()).expect("moved to the Recycle Bin");
        let landed = Trashed(landed);
        let in_trash = landed.0.clone().expect("the system names where it went");
        assert!(!path.exists(), "the file left its folder");
        assert!(
            in_trash
                .components()
                .any(|part| part.as_os_str().eq_ignore_ascii_case("$Recycle.Bin")),
            "it went to the Recycle Bin, not elsewhere: {}",
            in_trash.display()
        );
        assert_eq!(std::fs::read_to_string(&in_trash).unwrap(), "grade: A");
        // Restore is a move from the Recycle Bin to where it was: the file
        // is whole and can return.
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
        // One that has appeared since was never asked about.
        std::fs::write(&path, "somebody else's").unwrap();
        assert_eq!(move_to_trash(&path, None), Err(Refusal::Replaced));
        assert!(path.exists());
    }

    /// Cove cannot tell what a file on a stick holds while another program
    /// keeps it shut. It is still there, and saying otherwise would send
    /// somebody looking for it.
    #[test]
    fn a_file_shut_by_another_program_is_not_called_gone() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = probe(folder.path(), "shut.txt", "grade: A");
        let asked = identity(&path);
        let mut alone = std::fs::OpenOptions::new();
        let held = alone.read(true).share_mode(0).open(&path).unwrap();
        let refused = move_to_trash(&path, asked.as_ref()).unwrap_err();
        assert!(matches!(refused, Refusal::Failed(_)), "{refused:?}");
        drop(held);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "grade: A");
    }
}
