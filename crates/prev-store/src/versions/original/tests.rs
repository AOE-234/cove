use super::super::{VersionStore, path_bytes};
use crate::atomic::{self, FileIdentity};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

thread_local! {
    pub(super) static NO_CLONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WHILE_COPYING: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

pub(super) fn while_copying() {
    if let Some(change) = WHILE_COPYING.take() {
        change();
    }
}

fn work() -> Vec<u8> {
    (0..3_000_000_u32).map(|i| (i % 251) as u8).collect()
}

fn chosen_store(clones: bool) -> (tempfile::TempDir, VersionStore, PathBuf) {
    NO_CLONE.set(!clones);
    let dir = tempfile::tempdir().unwrap();
    let store = VersionStore::new(dir.path().join("versions"));
    let document = dir.path().join("photo.jpg");
    std::fs::write(&document, work()).unwrap();
    let long_ago = UNIX_EPOCH + Duration::from_secs(1_234_567_890);
    let file = std::fs::File::options().write(true).open(&document);
    file.unwrap().set_modified(long_ago).unwrap();
    (dir, store, document)
}

fn files(store: &VersionStore, document: &Path) -> usize {
    std::fs::read_dir(store.folder(document)).unwrap().count()
}

fn run(program: &str, words: &[&str], file: &Path) {
    let done = std::process::Command::new(program)
        .args(words)
        .arg(file)
        .status();
    assert!(done.unwrap().success());
}

#[test]
fn nothing_done_to_the_document_reaches_its_kept_original() {
    use std::os::unix::fs::{FileExt, MetadataExt};
    for clones in [true, false] {
        let (_dir, store, document) = chosen_store(clones);
        let kept = store.keep(&document).unwrap();
        let copy = store.folder(&document).join(&kept.file);
        let time = |path: &Path| std::fs::metadata(path).unwrap().mtime();
        assert_eq!(time(&copy) == time(&document), clones);
        assert_eq!((kept.size, files(&store, &document)), (3_000_000, 2));

        let file = std::fs::File::options()
            .write(true)
            .open(&document)
            .unwrap();
        for at in [0, 4095, 1_500_000, 2_999_990] {
            file.write_all_at(b"grade 95", at).unwrap();
        }
        file.sync_all().unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), work());
        file.set_len(10).unwrap();
        file.set_len(4_000_000).unwrap();
        drop(file);
        assert_eq!(std::fs::read(&copy).unwrap(), work());
        assert!(std::fs::read(&document).unwrap().starts_with(b"grade 95"));

        let edited = std::fs::read(&document).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&copy)
            .unwrap()
            .set_len(0)
            .unwrap();
        assert_eq!(std::fs::read(&document).unwrap(), edited);
    }
}

#[test]
fn a_save_leaves_the_original_whole_and_the_same_name_elsewhere_alone() {
    for clones in [true, false] {
        let (dir, store, document) = chosen_store(clones);
        let folder = dir.path().join("section 2");
        std::fs::create_dir(&folder).unwrap();
        let twin = folder.join("photo.jpg");
        std::fs::write(&twin, b"another student").unwrap();
        store.keep(&twin).unwrap();

        let before = FileIdentity::of_path(&document).unwrap();
        let kept = store.keep(&document).unwrap();
        before.require_at(&document).unwrap();
        let after = atomic::write_if_unchanged(&document, b"graded", Some(&before)).unwrap();
        store.wrote(&document, &before, &after).unwrap();

        assert_eq!(std::fs::read(&document).unwrap(), b"graded");
        assert_eq!(store.offered(&document), std::slice::from_ref(&kept));
        assert_eq!(store.offered_contents(&document, &kept).unwrap(), work());
        assert_eq!(std::fs::read(&twin).unwrap(), b"another student");
        let [other] = &store.offered(&twin)[..] else {
            panic!("the other file lost its version")
        };
        assert_eq!(store.contents(&twin, other).unwrap(), b"another student");
    }
}

#[test]
fn another_programs_change_after_the_copy_still_stops_the_save() {
    for clones in [true, false] {
        let (_dir, store, document) = chosen_store(clones);
        let before = FileIdentity::of_path(&document).unwrap();
        let kept = store.keep(&document).unwrap();
        let mut theirs = work();
        theirs[7] = 0;
        std::fs::write(&document, &theirs).unwrap();
        let refused = atomic::write_if_unchanged(&document, b"graded", Some(&before));
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&document).unwrap(), theirs);
        assert!(store.offered(&document).is_empty());
        assert_eq!(store.contents(&document, &kept).unwrap(), work());
    }
}

#[test]
fn a_locked_documents_copy_is_not_locked_and_can_be_forgotten() {
    use std::os::macos::fs::MetadataExt;
    use std::os::unix::fs::PermissionsExt;
    for clones in [true, false] {
        let (_dir, store, document) = chosen_store(clones);
        run("/bin/chmod", &["+a", "everyone deny delete"], &document);
        run("/bin/chmod", &["0400"], &document);
        run("/usr/bin/chflags", &["uchg,hidden"], &document);
        let locked = std::fs::metadata(&document).unwrap().st_flags();
        let kept = store.keep(&document).unwrap();
        let copy = std::fs::metadata(store.folder(&document).join(&kept.file)).unwrap();
        assert_eq!(
            (copy.st_flags(), copy.permissions().mode() & 0o777),
            (0, 0o600)
        );
        assert_eq!(std::fs::metadata(&document).unwrap().st_flags(), locked);
        assert_eq!(store.contents(&document, &kept).unwrap(), work());
        let forgotten = store.forget(&document);
        run("/usr/bin/chflags", &["0"], &document);
        forgotten.unwrap();
        assert!(!store.folder(&document).exists());
    }
}

#[test]
#[expect(unsafe_code, reason = "only the system can mark a file as compressed")]
fn a_file_the_system_compressed_is_kept_whole() {
    use std::ffi::{CString, c_char, c_int, c_void};
    unsafe extern "C" {
        fn setxattr(
            path: *const c_char,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            position: u32,
            options: c_int,
        ) -> c_int;
        fn chflags(path: *const c_char, flags: u32) -> c_int;
    }
    let (_dir, store, document) = chosen_store(true);
    let answer = &work()[..2000];
    std::fs::write(&document, b"").unwrap();
    let mut packed = b"fpmc\x03\0\0\0".to_vec();
    packed.extend((answer.len() as u64).to_le_bytes());
    packed.push(0xff);
    packed.extend(answer);
    let path = CString::new(path_bytes(&document)).unwrap();
    let name = c"com.apple.decmpfs";
    let done = unsafe {
        let set = setxattr(
            path.as_ptr(),
            name.as_ptr(),
            packed.as_ptr().cast(),
            packed.len(),
            0,
            0x20,
        );
        (set, chflags(path.as_ptr(), 0x20))
    };
    assert_eq!(done, (0, 0));
    assert_eq!(std::fs::read(&document).unwrap(), answer);
    let kept = store.keep(&document).unwrap();
    assert_eq!(kept.size, 2000);
    assert_eq!(store.contents(&document, &kept).unwrap(), answer);
}

#[test]
fn an_original_changed_while_it_was_copied_is_not_kept() {
    for clones in [true, false] {
        let (_dir, store, document) = chosen_store(clones);
        let kept = store.keep(&document).unwrap();
        let changing = document.clone();
        WHILE_COPYING.set(Some(Box::new(move || {
            let file = std::fs::File::options().write(true).open(changing);
            std::os::unix::fs::FileExt::write_all_at(&file.unwrap(), b"grade 95", 9).unwrap();
        })));
        assert!(store.keep(&document).is_err(), "{clones}");
        assert_eq!(store.list(&document), [kept]);
        assert_eq!(files(&store, &document), 2);
        assert_eq!(store.keep(&document).unwrap().size, 3_000_000);
    }
}

#[test]
fn a_file_swapped_in_while_its_version_was_made_is_offered_nothing() {
    let (_dir, store, document) = chosen_store(true);
    let first = std::fs::File::open(&document).unwrap();
    std::fs::rename(&document, document.with_extension("old")).unwrap();
    std::fs::write(&document, b"another student's work").unwrap();
    let kept = store.keep_open(&document, first).unwrap();
    let file = std::fs::File::options().write(true).open(&document);
    let moment = UNIX_EPOCH + Duration::from_secs(kept.saved_at);
    file.unwrap().set_modified(moment).unwrap();
    assert!(store.offered(&document).is_empty());
}
