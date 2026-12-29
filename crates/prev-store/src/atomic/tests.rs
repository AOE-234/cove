use super::*;

thread_local! {
    pub(super) static BEFORE_PUBLISH: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

#[test]
fn copy_keeps_a_different_file_that_arrived_after_the_picker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.md");
    for existed in [false, true] {
        let picked = ExportTarget::capture(path.clone());
        if existed {
            fs::rename(&path, dir.path().join("previous.md")).unwrap();
        }
        fs::write(&path, "other work").unwrap();
        assert_eq!(
            picked.write(b"grade").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "other work");
    }
}

#[test]
fn a_change_of_the_same_length_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade.pdf");
    fs::write(&path, "grade 81").unwrap();
    let opened = FileIdentity::of_path(&path).unwrap();
    let mut file = fs::File::options().write(true).open(&path).unwrap();
    file.write_all(b"grade 99").unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1))
        .unwrap();
    drop(file);
    assert!(write_if_unchanged(&path, b"grade 82", Some(&opened)).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"grade 99");
}

fn export(path: &Path, contents: &[u8]) -> io::Result<()> {
    ExportTarget::capture(path.to_owned()).write(contents)
}

thread_local! { pub(super) static FULL_FLUSH: std::cell::Cell<i32> = const { std::cell::Cell::new(0) }; }

#[test]
fn a_drive_without_the_full_flush_still_saves_and_real_trouble_still_stops() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade.pdf");
    for (answer, saves) in [(22, true), (25, true), (45, true), (102, true), (5, false)] {
        FULL_FLUSH.set(0);
        fs::write(&path, b"original").unwrap();
        let before = FileIdentity::of_path(&path).unwrap();
        let new = dir.path().join(format!("copy-{answer}.pdf"));
        FULL_FLUSH.set(answer);
        let replaced = write_if_unchanged(&path, b"grade", Some(&before));
        let created = write_create_new(&new, b"grade");
        FULL_FLUSH.set(0);
        assert_eq!(
            (replaced.is_ok(), created.is_ok()),
            (saves, saves),
            "{answer}"
        );
        let expected: &[u8] = if saves { b"grade" } else { b"original" };
        assert_eq!(fs::read(&path).unwrap(), expected, "{answer}");
        assert_eq!(fs::remove_file(new).is_ok(), saves);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "{answer}");
    }
}

#[test]
fn checked_export_refuses_a_replacement_while_staging() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade.pdf");
    fs::write(&path, b"original").unwrap();
    BEFORE_PUBLISH.set(Some(|path| {
        fs::rename(path, path.with_file_name("kept.pdf")).unwrap();
        fs::write(path, b"other").unwrap();
    }));
    let result = export(&path, b"edited");
    assert_eq!(fs::read(&path).unwrap(), b"other");
    assert_eq!(fs::read(dir.path().join("kept.pdf")).unwrap(), b"original");
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
}

#[test]
fn saves_on_volumes_without_swap_protect_each_revision() {
    NO_SWAP.set(true);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade.pdf");
    let original = dir.path().join("original");
    let staged = dir.path().join("staged");
    let expected = write_create_new(&path, b"old").unwrap();
    let saved = write_if_unchanged(&path, b"grade", Some(&expected)).unwrap();
    saved.require_at(&path).unwrap();
    let candidate = write_create_new(&staged, b"edits").unwrap();
    fs::rename(&path, &original).unwrap();
    fs::write(&path, b"another document").unwrap();
    let error = exchange_revision(&staged, &path, &saved, &candidate).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&path).unwrap(), b"another document");
    assert_eq!(fs::read(&original).unwrap(), b"grade");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    NO_SWAP.set(false);
}

thread_local! { pub(super) static NO_SWAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

#[test]
fn revision_exchange_detects_a_replacement_after_the_last_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("form.pdf");
    let staged = dir.path().join("staged");
    let other = dir.path().join("other");
    fs::write(&path, b"original").unwrap();
    fs::write(&staged, b"grade").unwrap();
    fs::write(&other, b"another document").unwrap();
    let expected = FileIdentity::of_path(&path).unwrap();
    let candidate = FileIdentity::of_path(&staged).unwrap();
    expected.require_at(&path).unwrap();
    fs::rename(&other, &path).unwrap();
    assert!(exchange_revision(&staged, &path, &expected, &candidate).is_err());
    assert_eq!(fs::read(path).unwrap(), b"another document");
    assert!(!staged.exists());
}

#[test]
fn document_saves_cannot_replace_another_files_revision_or_an_unexpected_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("submission");
    let revision = write_if_unchanged(&path, b"first", None).unwrap();
    let other = dir.path().join("other");
    fs::write(&other, b"other").unwrap();
    fs::rename(other, &path).unwrap();
    let replacement = FileIdentity::of_path(&path).unwrap();
    for expected in [Some(&revision), None] {
        let error = write_if_unchanged(&path, b"grade", expected).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        replacement.require_at(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"other");
    }
}

#[test]
fn replacing_a_file_with_a_link_to_it_cannot_pass_a_guarded_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grade");
    let real = dir.path().join("original");
    let expected = write_create_new(&path, b"initial").unwrap();
    fs::rename(&path, &real).unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    assert!(expected.require_at(&path).is_err());
    assert!(write_if_unchanged(&path, b"changed", Some(&expected)).is_err());
    assert!(path.is_symlink());
    assert_eq!(fs::read(&real).unwrap(), b"initial");
    let written = write_if_unchanged(&real, b"saved", Some(&expected)).unwrap();
    written.require_at(&real).unwrap();
}

#[test]
fn a_committed_write_counts_when_the_parent_cannot_be_opened_for_sync() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("paper");
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o300)).unwrap();
    let unreadable = fs::File::open(dir.path()).is_err();
    let result = write_create_new(&path, b"first")
        .and_then(|identity| write_if_unchanged(&path, b"second", Some(&identity)));
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(unreadable);
    result.unwrap().require_at(&path).unwrap();
    assert_eq!(fs::read(path).unwrap(), b"second");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn unsupported_links_use_an_exclusive_verified_copy() {
    let dir = tempfile::tempdir().unwrap();
    let staged = write_create_new(&dir.path().join("stage"), b"grade").unwrap();
    let path = dir.path().join("new");
    let unsupported = || Err(io::ErrorKind::Unsupported.into());
    let written = publish_new(&path, b"grade", staged.clone(), unsupported(), PUBLIC).unwrap();
    written.require_at(&path).unwrap();
    assert_eq!(
        publish_new(&path, b"other", staged, unsupported(), PUBLIC)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&path).unwrap(), b"grade");
    probe_writable_dir(dir.path()).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn validated_new_copy_rejects_bad_bytes_and_a_concurrent_destination() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("Copy.pdf");
    assert!(
        write_validated_new(&target, b"corrupt", |bytes| {
            assert_eq!(bytes, b"corrupt");
            assert!(!target.exists());
            Err(io::Error::other("unreadable PDF"))
        })
        .is_err()
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(write_validated_new(&target, b"valid", |_| fs::write(&target, b"other file")).is_err());
    assert_eq!(fs::read(&target).unwrap(), b"other file");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn checked_writes_replace_or_leave_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.png");
    export(&path, b"first").unwrap();
    export(&path, b"second").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second");
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        assert!(export(&path, b"third").is_err());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
    }
    let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "no temp files left behind");
}

#[test]
fn the_longest_names_save_and_still_protect_another_files_revision() {
    for name in [
        format!("{}.pdf", "a".repeat(251)),
        format!("{}.pdf", "é".repeat(251)),
        format!("ab{}.pdf", "😀".repeat(62)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        export(&path, b"first").unwrap();
        write(&path, b"second").unwrap();
        let opened = FileIdentity::of_path(&path).unwrap();
        let saved = write_if_unchanged(&path, b"grade", Some(&opened)).unwrap();
        NO_SWAP.set(true);
        let last = write_if_unchanged(&path, b"grades", Some(&saved));
        NO_SWAP.set(false);
        last.unwrap();
        assert!(write_if_unchanged(&path, b"late", Some(&saved)).is_err());
        assert!(write_create_new(&path, b"other").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"grades");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

thread_local! { pub(super) static WHILE_STAGED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

#[test]
fn a_new_copy_of_a_file_is_private_until_it_has_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grades.pdf");
    let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    write(&path, b"new").unwrap();
    assert_eq!((WHILE_STAGED.get(), mode()), (0o644, 0o644));
    for old in [0o600, 0o640, 0o644] {
        fs::set_permissions(&path, fs::Permissions::from_mode(old)).unwrap();
        let before = FileIdentity::of_path(&path).unwrap();
        write_if_unchanged(&path, b"graded", Some(&before)).unwrap();
        assert_eq!((WHILE_STAGED.get(), mode()), (0o600, old));
    }
}

#[test]
fn keeps_existing_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.pdf");
    fs::write(&path, b"old").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    write(&path, b"new").unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn failure_leaves_original_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing-dir").join("doc.pdf");
    assert!(write(&path, b"data").is_err());
    let target = dir.path().join("target");
    fs::create_dir(&target).unwrap();
    assert!(
        write(&target, b"data").is_err(),
        "cannot replace a directory"
    );
    assert!(export(&target, b"export").is_err());
    assert!(target.is_dir());
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        1,
        "temp file cleaned up"
    );
}
