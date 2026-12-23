//! Copies of shared files for programs that read them when it suits them:
//! an email still being written, a paste long after Cove has closed. Each is
//! checked as it is made and stays for a day.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use prev_store::atomic::FileIdentity;

const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

fn place() -> PathBuf {
    std::env::temp_dir().join("Cove shared files")
}

/// Copies the file at `path`, which must still be the one `known`.
pub fn make(path: &Path, known: &FileIdentity) -> io::Result<PathBuf> {
    make_in(&place(), path, known)
}

fn make_in(place: &Path, path: &Path, known: &FileIdentity) -> io::Result<PathBuf> {
    let modified = fs::metadata(path)?.modified();
    let bytes = known.read_current(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let copy = crate::drag::temp_file_in(place, &name, &bytes)?;
    // Pasted into a folder, it is as old as the file it stands for.
    if let Ok(modified) = modified {
        let _ = fs::File::options()
            .write(true)
            .open(&copy)
            .and_then(|copy| copy.set_modified(modified));
    }
    Ok(copy)
}

/// Removes the copies made more than a day ago.
pub fn tidy() {
    tidy_in(&place(), KEPT);
}

#[allow(
    clippy::disallowed_methods,
    reason = "Removes only copies Cove made to share"
)]
fn tidy_in(place: &Path, kept: Duration) {
    let now = SystemTime::now();
    for entry in fs::read_dir(place).into_iter().flatten().flatten() {
        let made = entry.metadata().and_then(|folder| folder.modified());
        if made.is_ok_and(|made| now.duration_since(made).is_ok_and(|age| age >= kept)) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    // Refused while anything is left in it.
    let _ = fs::remove_dir(place);
}

/// Removes every copy, as Cove itself is removed.
pub fn clear() {
    tidy_in(&place(), Duration::ZERO);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_holds_the_file_that_was_shared_or_nothing_and_outlives_quitting() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("shared");
        let path = folder.path().join("Quiz.pdf");
        fs::write(&path, "Blue: A").unwrap();
        let known = FileIdentity::of_path(&path).unwrap();
        let copy = make_in(&place, &path, &known).unwrap();
        assert_eq!(copy.file_name(), path.file_name());
        // Another student's quiz comes under the same name before a paste.
        let other = folder.path().join("other");
        fs::write(&other, "Omar: C").unwrap();
        fs::rename(&other, &path).unwrap();
        assert!(make_in(&place, &path, &known).is_err());
        assert!(crate::drag::clean_up());
        tidy_in(&place, KEPT);
        assert_eq!(fs::read_to_string(&copy).unwrap(), "Blue: A");
        tidy_in(&place, Duration::ZERO);
        assert!(!place.exists());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Omar: C");
    }
}
