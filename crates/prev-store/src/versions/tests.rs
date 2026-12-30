use super::*;

fn setup() -> (tempfile::TempDir, VersionStore, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let store = VersionStore::new(dir.path().join("versions"));
    let document = dir.path().join("photo.jpg");
    std::fs::write(&document, b"first").unwrap();
    (dir, store, document)
}

#[test]
fn concurrent_keeps_remain_individually_recoverable() {
    let (_dir, store, document) = setup();
    let start = std::sync::Barrier::new(8);
    let kept = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    store.keep(&document).unwrap()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    let indexed = store.list(&document);
    assert_eq!(indexed.len(), kept.len());
    for version in kept {
        assert!(indexed.contains(&version));
        assert_eq!(store.contents(&document, &version).unwrap(), b"first");
    }
}

#[test]
fn keeps_and_lists_versions() {
    let (_dir, store, document) = setup();
    let first = store.keep(&document).unwrap();
    std::fs::write(&document, b"second").unwrap();
    store.keep(&document).unwrap();
    std::fs::write(&document, b"third").unwrap();

    let versions = store.list(&document);
    assert_eq!(versions.len(), 2);
    assert_eq!(
        store.contents(&document, &versions[0]).unwrap(),
        b"second",
        "newest first"
    );
    assert!(first.file.ends_with(".jpg"));

    assert_eq!(store.contents(&document, &first).unwrap(), b"first");
    store.keep(&document).unwrap();
    let versions = store.list(&document);
    assert_eq!(
        store.contents(&document, &versions[0]).unwrap(),
        b"third",
        "what a revert replaces is kept too"
    );
}

#[test]
fn forgetting_deletes_every_version() {
    let (_dir, store, document) = setup();
    let first = store.keep(&document).unwrap();
    store.keep(&document).unwrap();
    store.forget(&document).unwrap();
    assert!(store.list(&document).is_empty());
    assert!(store.contents(&document, &first).is_err());
    assert!(!store.folder(&document).exists());
    store.forget(&document).unwrap();
}

#[test]
fn prunes_by_size_oldest_first() {
    let (_dir, store, document) = setup();
    for contents in [&b"aaaa"[..], b"bbbb", b"cccc"] {
        std::fs::write(&document, contents).unwrap();
        store.keep(&document).unwrap();
    }
    store.prune(Duration::from_secs(3600), 8).unwrap();
    let versions = store.list(&document);
    assert_eq!(versions.len(), 2);
    assert_eq!(
        store.contents(&document, &versions[1]).unwrap(),
        b"bbbb",
        "oldest removed"
    );
    store.prune(Duration::from_secs(3600), 0).unwrap();
    assert!(store.list(&document).is_empty());
}

#[test]
fn ages() {
    assert_eq!(describe_age(now()), "just now");
    assert_eq!(describe_age(now() - 120), "2 minutes ago");
    assert_eq!(describe_age(now() - 3600), "1 hour ago");
    assert_eq!(describe_age(now() - 3 * 86_400), "3 days ago");
}

#[test]
fn versions_are_offered_only_to_the_file_they_came_from() {
    let (dir, store, document) = setup();
    let before = FileIdentity::of_path(&document).unwrap();
    let first = store.keep(&document).unwrap();
    let after = atomic::write_if_unchanged(&document, b"second", Some(&before)).unwrap();
    assert!(store.offered(&document).is_empty());
    store.wrote(&document, &before, &after).unwrap();
    assert_eq!(store.offered(&document), std::slice::from_ref(&first));

    let renamed = dir.path().join("renamed.jpg");
    std::fs::rename(&document, &renamed).unwrap();
    store.relocate(&document, &renamed).unwrap();
    assert_eq!(store.offered(&renamed), std::slice::from_ref(&first));
    std::fs::create_dir(dir.path().join("other")).unwrap();
    let twin = dir.path().join("other/renamed.jpg");
    std::fs::write(&twin, b"second").unwrap();
    assert!(store.offered(&twin).is_empty());

    std::fs::remove_file(&renamed).unwrap();
    std::fs::write(&renamed, b"second").unwrap();
    assert!(store.offered(&renamed).is_empty());
    assert!(store.offered_contents(&renamed, &first).is_err());
    let own = store.keep(&renamed).unwrap();
    assert_eq!(store.offered(&renamed), std::slice::from_ref(&own));
    assert_eq!(store.offered_contents(&renamed, &own).unwrap(), b"second");
    assert!(store.offered_contents(&renamed, &first).is_err());
    assert_eq!(store.list(&renamed).len(), 2);
}

#[test]
fn a_drive_with_very_large_file_numbers_still_records_its_file() {
    let (_dir, store, document) = setup();
    store.keep(&document).unwrap();
    let found = FileIdentity::of_path(&document).unwrap();
    let far = FileIdentity {
        ino: u64::MAX,
        ..found.clone()
    };
    store.wrote(&document, &found, &far).unwrap();
    assert!(store.load_index(&document).holds(&far));
}

#[test]
fn a_drive_numbered_anew_still_offers_the_versions_of_its_file() {
    let (_dir, store, document) = setup();
    let kept = store.keep(&document).unwrap();
    let mut index = store.load_index(&document);
    let holder = index.holder.unwrap();
    let (_, file) = holder.split_once(':').unwrap();
    index.holder = Some(format!("16777230:{file}"));
    store.save_index(&document, &index).unwrap();
    assert_eq!(store.offered(&document), [kept]);
    index.holder = Some(format!("16777230:1{file}"));
    store.save_index(&document, &index).unwrap();
    assert!(store.offered(&document).is_empty());
}

#[test]
fn versions_that_could_not_follow_a_rename_follow_it_later() {
    for busy in [true, false] {
        for saved_first in [true, false] {
            let (dir, store, old) = setup();
            let new = dir.path().join("renamed.jpg");
            let kept = store.keep(&old).unwrap();
            std::fs::rename(&old, &new).unwrap();
            let index = store.folder(&old).join(INDEX);
            let whole = std::fs::read(&index).unwrap();
            if busy {
                let lock = store.lock().unwrap();
                let began = std::time::Instant::now();
                store.relocate(&old, &new).unwrap();
                assert!(began.elapsed() < Duration::from_secs(2));
                drop(lock);
            } else {
                std::fs::write(&index, "broken = [").unwrap();
                assert!(store.relocate(&old, &new).is_err());
                std::fs::write(&index, whole).unwrap();
            }
            assert_eq!(
                store.pending_cleanup(&new).unwrap(),
                std::slice::from_ref(&old)
            );
            let mut wanted = vec![kept];
            if saved_first {
                wanted.insert(0, store.keep(&new).unwrap());
            }
            assert_eq!(store.offered(&new), wanted);
            assert!(store.pending_cleanup(&new).unwrap().is_empty());
            assert!(!store.folder(&old).exists());
        }
    }
}

#[test]
fn a_late_move_never_replaces_versions_kept_since() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    store.keep(&old).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let index = store.folder(&old).join(INDEX);
    let whole = std::fs::read(&index).unwrap();
    std::fs::write(&index, "broken = [").unwrap();
    assert!(store.relocate(&old, &new).is_err());
    let own = store.keep(&new).unwrap();
    assert_eq!(store.offered(&new), std::slice::from_ref(&own));
    std::fs::write(&index, whole).unwrap();
    assert_eq!(store.offered(&new), [own]);
    assert_eq!(store.pending_cleanup(&new).unwrap(), [old]);
    store
        .set_pending_cleanup(&new, std::slice::from_ref(&new))
        .unwrap();
    assert!(store.offered(&new).is_empty());
}

#[test]
fn older_lists_are_offered_only_beside_coves_own_save() {
    let (_dir, store, document) = setup();
    let kept = store.keep(&document).unwrap();
    let mut index = store.load_index(&document);
    index.holder = None;
    store.save_index(&document, &index).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(&document)
        .unwrap();
    let at = |seconds| std::time::UNIX_EPOCH + Duration::from_secs(seconds);
    file.set_modified(at(kept.saved_at + 1)).unwrap();
    assert_eq!(store.offered(&document), std::slice::from_ref(&kept));
    for later in [kept.saved_at + 3, kept.saved_at - 1] {
        file.set_modified(at(later)).unwrap();
        assert!(store.offered(&document).is_empty());
    }
}

#[test]
fn relocate_moves_versions_clears_stale_target_and_allows_forget() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    std::fs::write(&new, b"stale").unwrap();
    store.keep(&new).unwrap();
    std::fs::remove_file(&new).unwrap();

    let kept = store.keep(&old).unwrap();
    assert_eq!(store.list(&old).len(), 1);
    let old_folder = store.folder(&old);
    assert!(old_folder.exists());

    store.relocate(&old, &new).unwrap();
    assert!(!old_folder.exists(), "old version folder must be gone");
    assert!(store.list(&old).is_empty());
    let moved = store.list(&new);
    assert_eq!(moved, vec![kept.clone()]);
    assert_eq!(store.contents(&new, &kept).unwrap(), b"first");

    store.forget(&new).unwrap();
    assert!(store.list(&new).is_empty());
    assert_eq!(std::fs::read_dir(&store.root).unwrap().count(), 0);
}

#[test]
fn relocate_reports_a_damaged_index_instead_of_forgetting_the_old_path() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    store.keep(&old).unwrap();
    let index = store.folder(&old).join(INDEX);
    std::fs::write(&index, "broken = [").unwrap();
    assert!(store.relocate(&old, &new).is_err());
    std::fs::remove_file(&index).unwrap();
    std::fs::create_dir(index).unwrap();
    assert!(store.relocate(&old, &new).is_err());
}

#[test]
fn relocate_without_old_versions_clears_stale_target() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    std::fs::write(&new, b"stale").unwrap();
    store.keep(&new).unwrap();
    assert_eq!(store.list(&new).len(), 1);

    store.relocate(&old, &new).unwrap();
    assert!(store.list(&old).is_empty());
    assert!(store.list(&new).is_empty());
}

fn asides(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap();
    let paths = entries.map(|entry| entry.unwrap().path());
    paths
        .filter(|path| path.to_string_lossy().contains("index-unreadable-"))
        .collect()
}

#[test]
fn a_list_that_cannot_be_read_is_kept_beside_the_new_one() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, store, document) = setup();
    let folder = store.folder(&document);
    let index = folder.join(INDEX);
    let elsewhere = dir.path().join("elsewhere.jpg");
    for trouble in ["refused", "damaged", "another"] {
        std::fs::write(&document, b"first").unwrap();
        let first = store.keep(&document).unwrap();
        match trouble {
            "refused" => {
                std::fs::set_permissions(&index, std::fs::Permissions::from_mode(0o0)).unwrap();
            }
            "damaged" => std::fs::write(&index, "not [a list").unwrap(),
            _ => {
                let mut named = store.load_index(&document);
                named.path.clone_from(&elsewhere);
                std::fs::write(&index, toml::to_string(&named).unwrap()).unwrap();
            }
        }
        let was = (trouble != "refused").then(|| std::fs::read(&index).unwrap());
        std::fs::write(&document, b"second").unwrap();
        let second = store.keep(&document).unwrap();
        assert_ne!(first.file, second.file);
        assert_eq!(store.list(&document), [second], "{trouble}");
        let aside = asides(&folder);
        assert_eq!(aside.len(), 1, "{trouble}");
        std::fs::set_permissions(&aside[0], std::fs::Permissions::from_mode(0o600)).unwrap();
        let old = std::fs::read(&aside[0]).unwrap();
        assert!(was.is_none_or(|was| was == old), "{trouble}");
        assert!(trouble == "damaged" || String::from_utf8_lossy(&old).contains(&first.file));
        assert_eq!(std::fs::read(folder.join(&first.file)).unwrap(), b"first");
        store.forget(&document).unwrap();
        assert!(!folder.exists(), "{trouble}");
    }
}

#[test]
fn a_late_move_never_deletes_copies_whose_list_cannot_be_read() {
    let (dir, store, document) = setup();
    let new = dir.path().join("renamed.jpg");
    store.keep(&document).unwrap();
    std::fs::rename(&document, &new).unwrap();
    let mut pending = store.pending(&new).unwrap();
    pending.unmoved_paths.push(document);
    store.set_pending(&pending).unwrap();
    let folder = store.folder(&new);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("7-0.jpg"), b"kept since").unwrap();
    std::fs::write(folder.join(INDEX), "not [a list").unwrap();
    assert!(store.offered(&new).is_empty());
    assert_eq!(
        std::fs::read(folder.join("7-0.jpg")).unwrap(),
        b"kept since"
    );
    store.keep(&new).unwrap();
    assert_eq!(
        std::fs::read(folder.join("7-0.jpg")).unwrap(),
        b"kept since"
    );
    assert_eq!(asides(&folder).len(), 1);
}

#[test]
fn a_rename_keeps_the_record_of_unredacted_copies_under_its_new_name() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    let [first, second] = ["earlier.jpg", "earliest.jpg"].map(|name| dir.path().join(name));
    store.keep(&old).unwrap();
    store
        .set_pending_cleanup(&old, std::slice::from_ref(&first))
        .unwrap();
    store
        .set_pending_cleanup(&new, &[first.clone(), second.clone(), new.clone()])
        .unwrap();
    std::fs::rename(&old, &new).unwrap();
    store.relocate(&old, &new).unwrap();
    // The copies under the new name itself went with the move.
    assert_eq!(store.pending_cleanup(&new).unwrap(), [first, second]);
    assert!(store.pending_cleanup(&old).unwrap().is_empty());
    assert!(store.offered(&new).is_empty());
    assert_eq!(store.list(&new).len(), 1);
}

#[test]
fn a_rename_that_finds_the_store_busy_twice_is_recorded_once() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    let kept = store.keep(&old).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let lock = store.lock().unwrap();
    store.relocate(&old, &new).unwrap();
    store.relocate(&new, &old).unwrap();
    store.relocate(&old, &new).unwrap();
    drop(lock);
    let mut waiting = store.pending_cleanup(&new).unwrap();
    waiting.sort();
    let once = waiting.len();
    waiting.dedup();
    assert_eq!(waiting.len(), once);
    assert_eq!(store.offered(&new), [kept]);
}

#[test]
fn a_name_given_back_keeps_the_versions_that_never_left_it() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    let kept = store.keep(&old).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let lock = store.lock().unwrap();
    store.relocate(&old, &new).unwrap();
    drop(lock);
    std::fs::rename(&new, &old).unwrap();
    store.relocate(&new, &old).unwrap();
    assert_eq!(store.offered(&old), std::slice::from_ref(&kept));
    assert_eq!(store.offered_contents(&old, &kept).unwrap(), b"first");
    assert!(store.pending_cleanup(&old).unwrap().is_empty());
}

#[test]
fn a_rename_never_deletes_copies_whose_list_cannot_be_read() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    for list in ["not [a list", "path = \"/another.jpg\""] {
        std::fs::write(&old, b"first").unwrap();
        let folder = store.folder(&new);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("7-0.jpg"), b"unlisted").unwrap();
        std::fs::write(folder.join(INDEX), list).unwrap();
        let kept = store.keep(&old).unwrap();
        std::fs::rename(&old, &new).unwrap();
        store.relocate(&old, &new).unwrap();
        assert_eq!(store.offered(&new), [kept]);
        assert_eq!(std::fs::read(folder.join("7-0.jpg")).unwrap(), b"unlisted");
        assert_eq!(std::fs::read_to_string(&asides(&folder)[0]).unwrap(), list);
        store.forget(&new).unwrap();
        assert!(!folder.exists());
    }
}

/// Not even one with the name of a listed copy, however often it is tried.
#[test]
fn a_copy_without_a_list_and_with_a_taken_name_outlives_a_rename() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    std::fs::write(&old, b"first").unwrap();
    let kept = store.keep(&old).unwrap();
    let folder = store.folder(&new);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(&kept.file), b"unlisted").unwrap();
    std::fs::write(folder.join(INDEX), "not [a list").unwrap();
    std::fs::rename(&old, &new).unwrap();
    let _ = store.relocate(&old, &new);
    let _ = store.keep(&new);
    let holds = |wanted: &[u8]| {
        let files = std::fs::read_dir(&folder).unwrap();
        files
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .any(|found| found == wanted)
    };
    assert!(holds(b"unlisted") && holds(b"not [a list"));
    assert_eq!(store.contents(&new, &kept).unwrap(), b"first");
}

#[test]
fn a_version_never_names_a_file_outside_its_folder() {
    let (dir, store, document) = setup();
    let kept = store.keep(&document).unwrap();
    let outside = dir.path().join("report.pdf");
    std::fs::write(&outside, b"another file").unwrap();
    let index = store.folder(&document).join(INDEX);
    let text = std::fs::read_to_string(&index).unwrap();
    std::fs::write(&index, text.replace(&kept.file, "../../report.pdf")).unwrap();
    for version in store.list(&document) {
        assert!(store.contents(&document, &version).is_err());
    }
    store.prune(Duration::ZERO, 0).unwrap();
    assert_eq!(std::fs::read(&outside).unwrap(), b"another file");
}

#[test]
fn a_date_beyond_all_dates_is_only_not_offered() {
    let (_dir, store, document) = setup();
    let mut index = Index {
        path: document.clone(),
        ..store.load_index(&document)
    };
    index.versions.push(Version {
        file: "7-0.jpg".into(),
        saved_at: u64::MAX,
        size: 5,
        line: 0,
    });
    assert!(!index.holds(&FileIdentity::of_path(&document).unwrap()));
}

#[test]
fn a_rename_while_the_versions_cannot_be_reached_is_put_on_record() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    let kept = store.keep(&old).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let allow = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&store.root, mode).unwrap();
    };
    allow(0o000);
    let moved = store.relocate(&old, &new);
    allow(0o700);
    assert!(moved.is_err());
    assert_eq!(store.pending_cleanup(&new).unwrap(), [old]);
    assert_eq!(store.offered(&new), [kept]);
}

#[test]
fn copies_a_redaction_left_without_a_list_stay_on_record() {
    let (dir, store, old) = setup();
    let new = dir.path().join("renamed.jpg");
    let left = store.folder(&new);
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("7-0.jpg"), b"unredacted").unwrap();
    store
        .set_pending_cleanup(&new, std::slice::from_ref(&new))
        .unwrap();
    std::fs::rename(&old, &new).unwrap();
    store.relocate(&old, &new).unwrap();
    assert!(left.join("7-0.jpg").exists());
    assert_eq!(store.pending_cleanup(&new).unwrap(), [new]);
}
