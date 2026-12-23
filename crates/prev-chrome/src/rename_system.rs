//! Safe renaming on the document's worker thread: the file is told by its identity rather than its name, passes through a
//! temporary name so nothing unexpected is ever published, and never takes
//! a name another file has.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use prev_pdf::worker::FileStamp;
pub use prev_pdf::worker::RenameMove;
use prev_windows::files::{self, Facts};

static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Moves `old_path` to `new_path`, checking that it is the `expected` file
/// before moving it, and still is afterwards.
pub fn rename_file(old_path: &Path, new_path: &Path, expected: Option<FileStamp>) -> RenameMove {
    rename(old_path, new_path, expected, |_, _| {})
}

fn stamp(facts: &Facts) -> FileStamp {
    FileStamp {
        dev: facts.volume,
        ino: facts.id,
        len: facts.len,
        mtime_sec: facts.modified_sec,
        mtime_nsec: facts.modified_nsec,
    }
}

/// Whether `path` is the file with this identity now.
fn is(path: &Path, expected: FileStamp) -> bool {
    files::known(path).is_ok_and(|(facts, _)| stamp(&facts) == expected)
}

/// The same by a look, for while the file goes by its temporary name: on a
/// stick [`is`] reads it whole, and a stick pulled out meanwhile would leave
/// it called that.
fn seems(path: &Path, expected: FileStamp) -> bool {
    files::at(path).is_ok_and(|(facts, _)| stamp(&facts) == expected)
}

fn rename(
    old_path: &Path,
    new_path: &Path,
    expected: Option<FileStamp>,
    after_move: impl Fn(&Path, &Path),
) -> RenameMove {
    use RenameMove::{Refused, Stopped};
    prev_store::paths::refuse_real_folder_in_tests(old_path);
    prev_store::paths::refuse_real_folder_in_tests(new_path);
    // Opening an online-only file could download it first.
    match std::fs::symlink_metadata(old_path) {
        Ok(metadata) if files::cloud_only(&metadata) => {
            return Refused(crate::fl!("rename-online-only"));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Stopped(crate::fl!("rename-missing"));
        }
        _ => {}
    }
    // Held open so its number cannot pass to another file meanwhile.
    let file = match files::no_follow(std::fs::File::options().read(true)).open(old_path) {
        Ok(file) => file,
        Err(error) => return Refused(refusal(&error)),
    };
    let link = file.metadata().is_ok_and(|metadata| metadata.is_symlink());
    let Ok(identity) = files::facts(&file).map(|facts| stamp(&facts)) else {
        return Refused(crate::fl!("rename-failed"));
    };
    if link || expected != Some(identity) || !is(old_path, identity) {
        return Stopped(crate::fl!("rename-changed"));
    }
    if let Err(result) = move_exclusive(old_path, new_path, identity) {
        return result;
    }
    after_move(old_path, new_path);
    if is(new_path, identity) {
        RenameMove::Moved {
            path: new_path.to_path_buf(),
            identity: Some(identity),
        }
    } else {
        Stopped(crate::fl!("rename-unsafe"))
    }
}

/// Only the temporary name can safely be returned to the source. A
/// replacement arriving at the public destination belongs there.
fn move_exclusive(old: &Path, new: &Path, expected: FileStamp) -> Result<(), RenameMove> {
    use RenameMove::{Refused, Stopped};
    let failed = || Refused(crate::fl!("rename-failed"));
    let parent = old.parent().ok_or_else(failed)?;
    let mut aside = None;
    for _ in 0..64 {
        let turn = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = parent.join(format!(".prev-rename-{}-{turn}.tmp", std::process::id()));
        match files::move_new(old, &name) {
            Ok(()) => {
                aside = Some(name);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(Refused(refusal(&error))),
        }
    }
    let aside = aside.ok_or_else(failed)?;
    #[cfg(test)]
    if let Some(meanwhile) = tests::MEANWHILE.take() {
        meanwhile(old);
    }
    if !seems(&aside, expected) {
        return Err(Stopped(put_back(&aside, old).unwrap_or_else(|kept| kept)));
    }
    // Windows lets a second name of this same file pass for a free one.
    let moved = match files::at(new) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => files::move_new(&aside, new),
    };
    let Err(error) = moved else {
        return Ok(());
    };
    match put_back(&aside, old) {
        Ok(_) if is(old, expected) => Err(Refused(refusal(&error))),
        Ok(unsafe_) => Err(Stopped(unsafe_)),
        Err(kept) => Err(Stopped(kept)),
    }
}

/// Gives the file at `aside` its old name again. When something has taken
/// that by now, the file gets a name its reader will find and is told of.
fn put_back(aside: &Path, old: &Path) -> Result<String, String> {
    if files::move_new(aside, old).is_ok() {
        return Ok(crate::fl!("rename-unsafe"));
    }
    fn part(part: Option<&std::ffi::OsStr>) -> std::borrow::Cow<'_, str> {
        part.unwrap_or_default().to_string_lossy()
    }
    let (stem, kind) = (part(old.file_stem()), part(old.extension()));
    let dot = if kind.is_empty() { "" } else { "." };
    let kept = (1..100)
        .map(|n| {
            let more = if n == 1 {
                String::new()
            } else {
                format!(" {n}")
            };
            old.with_file_name(format!("{stem} (kept by Cove{more}){dot}{kind}"))
        })
        .find(|name| files::move_new(aside, name).is_ok());
    let kept = kept.as_deref().unwrap_or(aside);
    let name = part(kept.file_name());
    Err(crate::fl!("rename-set-aside", file = name.as_ref()))
}

/// What Windows' refusal means to the reader.
fn refusal(error: &io::Error) -> String {
    const WRITE_PROTECTED: i32 = 19;
    const IN_USE: i32 = 32;
    const BAD_NAME: i32 = 123;
    const TOO_LONG: i32 = 206;
    match (error.kind(), error.raw_os_error()) {
        (_, Some(WRITE_PROTECTED)) => crate::fl!("rename-disk-readonly"),
        (_, Some(IN_USE)) => crate::fl!("rename-in-use"),
        (_, Some(BAD_NAME)) => crate::fl!("rename-not-allowed"),
        (_, Some(TOO_LONG)) => crate::fl!("rename-too-long"),
        (io::ErrorKind::AlreadyExists, _) => crate::fl!("rename-taken"),
        (io::ErrorKind::NotFound, _) => crate::fl!("rename-missing"),
        (io::ErrorKind::PermissionDenied, _) => crate::fl!("rename-folder-readonly"),
        _ => crate::fl!("rename-failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;

    type Meanwhile = Box<dyn Fn(&Path)>;

    thread_local! {
        /// What another program does while the file is between its names.
        pub static MEANWHILE: std::cell::Cell<Option<Meanwhile>> =
            const { std::cell::Cell::new(None) };
    }

    fn sample(folder: &Path, name: &str, holds: &str) -> (PathBuf, Option<FileStamp>) {
        let path = folder.join(name);
        fs::write(&path, holds).unwrap();
        let known = files::at(&path).ok().map(|(facts, _)| stamp(&facts));
        (path, known)
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_rename_keeps_the_file_and_its_identity() {
        let folder = tempfile::tempdir().unwrap();
        let (old, known) = sample(folder.path(), "Quiz.pdf", "grade: A");
        for name in ["Quiz 3.pdf", "quiz 3.PDF", "Résumé 二.pdf"] {
            let old = folder.path().join(&names(folder.path())[0]);
            let new = folder.path().join(name);
            let moved = rename_file(&old, &new, known);
            assert_eq!(
                moved,
                RenameMove::Moved {
                    path: new.clone(),
                    identity: known
                }
            );
            assert_eq!(names(folder.path()), [name]);
            assert_eq!(fs::read_to_string(&new).unwrap(), "grade: A");
        }
        assert!(!old.exists());
    }

    #[test]
    fn a_taken_name_or_another_file_is_never_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let (old, known) = sample(folder.path(), "a.pdf", "first");
        let (taken, _) = sample(folder.path(), "b.pdf", "second");
        assert_eq!(
            rename_file(&old, &taken, known),
            RenameMove::Refused(crate::fl!("rename-taken"))
        );
        assert_eq!(fs::read_to_string(&old).unwrap(), "first");
        assert_eq!(fs::read_to_string(&taken).unwrap(), "second");
        // Another name of the same file is taken too.
        let link = folder.path().join("link.pdf");
        fs::hard_link(&old, &link).unwrap();
        assert_eq!(
            rename_file(&old, &link, known),
            RenameMove::Refused(crate::fl!("rename-taken"))
        );
        assert_eq!(names(folder.path()), ["a.pdf", "b.pdf", "link.pdf"]);
        fs::remove_file(link).unwrap();
        // Another program puts a new file at the old name.
        fs::remove_file(&old).unwrap();
        fs::write(&old, "third").unwrap();
        let new = folder.path().join("c.pdf");
        assert_eq!(
            rename_file(&old, &new, known),
            RenameMove::Stopped(crate::fl!("rename-changed"))
        );
        assert_eq!(names(folder.path()), ["a.pdf", "b.pdf"]);
        // One that lands at the new name just after the move is told apart.
        let (old, known) = sample(folder.path(), "d.pdf", "fourth");
        let result = rename(&old, &new, known, |_, new| {
            fs::remove_file(new).unwrap();
            fs::write(new, "stranger").unwrap();
        });
        assert_eq!(result, RenameMove::Stopped(crate::fl!("rename-unsafe")));
        assert_eq!(fs::read_to_string(&new).unwrap(), "stranger");
    }

    #[test]
    fn a_file_that_cannot_go_back_is_kept_where_its_reader_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let (old, known) = sample(folder.path(), "Quiz.pdf", "Blue: A");
        let (taken, _) = sample(folder.path(), "Quiz 3.pdf", "taken");
        MEANWHILE.set(Some(Box::new(|old| fs::write(old, "Omar: C").unwrap())));
        assert_eq!(
            rename_file(&old, &taken, known),
            RenameMove::Stopped(crate::fl!(
                "rename-set-aside",
                file = "Quiz (kept by Cove).pdf"
            ))
        );
        let kept = folder.path().join("Quiz (kept by Cove).pdf");
        for (path, holds) in [(&kept, "Blue: A"), (&old, "Omar: C"), (&taken, "taken")] {
            assert_eq!(fs::read_to_string(path).unwrap(), holds);
        }
        assert_eq!(names(folder.path()).len(), 3);
    }

    #[test]
    fn a_file_another_program_holds_stays_put() {
        let folder = tempfile::tempdir().unwrap();
        let (old, known) = sample(folder.path(), "a.pdf", "kept");
        let holder = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(&old)
            .unwrap();
        let new = folder.path().join("b.pdf");
        assert_eq!(
            rename_file(&old, &new, known),
            RenameMove::Refused(crate::fl!("rename-in-use"))
        );
        drop(holder);
        assert_eq!(names(folder.path()), ["a.pdf"]);
        assert!(matches!(
            rename_file(&old, &new, known),
            RenameMove::Moved { .. }
        ));
    }
}
