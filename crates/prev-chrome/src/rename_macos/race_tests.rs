use super::tests::canonical_temp;
use super::*;

#[test]
fn source_replaced_after_check_returns_to_its_original_name() {
    let (_dir, root) = canonical_temp();
    let old = root.join("orig.pdf");
    let saved = root.join("kept.pdf");
    let new = root.join("dest.pdf");
    std::fs::write(&old, b"original").unwrap();
    let before = FileStamp::of_path(&old).unwrap();
    std::fs::rename(&old, &saved).unwrap();
    std::fs::write(&old, b"other").unwrap();
    let result = move_exclusive(
        &old,
        &path_cstring(&old).unwrap(),
        &path_cstring(&new).unwrap(),
        before,
        0,
        || {},
    );
    assert!(matches!(result, Err(RenameMove::Stopped(_))));
    assert_eq!(std::fs::read(old).unwrap(), b"other");
    assert_eq!(std::fs::read(saved).unwrap(), b"original");
    assert!(!new.exists());
}

#[test]
fn replacement_after_move_stays_at_its_own_name_and_stops_writes() {
    let (_dir, root) = canonical_temp();
    let old = root.join("orig.pdf");
    let new = root.join("dest.pdf");
    std::fs::write(&old, b"original").unwrap();
    let before = FileStamp::of_path(&old).unwrap();

    let hook = |_old: &Path, moved_to: &Path| {
        std::fs::rename(moved_to, root.join("kept.pdf")).unwrap();
        let rogue = moved_to.with_file_name("rogue.pdf");
        std::fs::write(&rogue, b"swapped in").unwrap();
        std::fs::rename(&rogue, moved_to).unwrap();
    };
    let result = rename_file_impl(&old, &new, Some(before), COORDINATION_TIMEOUT, Some(&hook));
    assert_eq!(result, RenameMove::Stopped(crate::fl!("rename-unsafe")));
    assert_eq!(std::fs::read(root.join("kept.pdf")).unwrap(), b"original");
    assert_eq!(std::fs::read(new).unwrap(), b"swapped in");
    assert!(!old.exists());
}

#[test]
fn concurrent_racer_cannot_be_overwritten_by_rename_excl() {
    let (_dir, root) = canonical_temp();
    let old = root.join("a.pdf");
    let target = root.join("race.pdf");
    std::fs::write(&old, b"from A").unwrap();
    let before = FileStamp::of_path(&old).unwrap();

    let result = move_exclusive(
        &old,
        &path_cstring(&old).unwrap(),
        &path_cstring(&target).unwrap(),
        before,
        0,
        || {
            std::fs::write(&old, b"new arrival").unwrap();
            std::fs::write(&target, b"from racer").unwrap();
        },
    );
    let Err(RenameMove::Recovery(path)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(std::fs::read(&path).unwrap(), b"from A");
    assert_eq!(FileStamp::of_path(&path).unwrap(), before);
    // Finder shows it, and it opens as what it is.
    let name = path.file_name().unwrap().to_string_lossy();
    assert!(!name.starts_with('.') && name.ends_with(".pdf"), "{name}");
    assert_eq!(std::fs::read(&target).unwrap(), b"from racer");
    assert_eq!(std::fs::read(&old).unwrap(), b"new arrival");
}

#[test]
fn a_file_is_in_sight_under_its_own_ending_between_the_two_moves() {
    let (_dir, root) = canonical_temp();
    let old = root.join("a.pdf");
    let new = root.join("b.pdf");
    std::fs::write(&old, b"from A").unwrap();
    let before = FileStamp::of_path(&old).unwrap();
    let mut seen = Vec::new();
    move_exclusive(
        &old,
        &path_cstring(&old).unwrap(),
        &path_cstring(&new).unwrap(),
        before,
        0,
        || {
            for entry in std::fs::read_dir(&root).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                seen.push((name, std::fs::read(path).unwrap()));
            }
        },
    )
    .unwrap();
    let [(name, bytes)] = seen.as_slice() else {
        panic!("{seen:?}")
    };
    assert!(!name.starts_with('.') && name.ends_with(".pdf"), "{name}");
    assert_eq!(bytes, b"from A");
    assert_eq!(std::fs::read(&new).unwrap(), b"from A");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn a_pipe_cannot_hold_the_rename_worker() {
    let (_dir, root) = canonical_temp();
    let old = root.join("file.pdf");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&old)
            .status()
            .unwrap()
            .success()
    );
    let stamp = FileStamp::of_path(&old).ok();
    let destination = root.join("new.pdf");
    assert!(matches!(
        rename_file(&old, &destination, stamp),
        RenameMove::Stopped(_)
    ));
    assert!(old.exists() && !destination.exists());
}
