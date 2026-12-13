//! Problem 51, second round: when a test build refuses a store call aimed
//! at one of the person's real prev folders, the call must leave nothing
//! behind there, not even a folder or a lock file made before the write
//! that was refused.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use crate::bookmarks::BookmarkStore;
use crate::note_folders::NoteFolderStore;
use crate::paths;
use crate::places::Places;
use crate::recents::Recents;
use crate::settings::Settings;
use crate::signatures::SignatureStore;
use crate::versions::VersionStore;

/// Runs `call` on a folder inside the real prev-dev folder that does not
/// exist yet, and checks the call was refused and created nothing: not that
/// folder, nor prev-dev itself when it was missing.
fn refused_without_a_trace(name: &str, call: impl FnOnce(&Path)) {
    let prev_dev = paths::home()
        .expect("a home folder")
        .join("Library/Application Support/prev-dev");
    let folder = prev_dev.join(format!("real-folder-probe-{}-{name}", std::process::id()));
    assert!(!folder.exists(), "{} is already there", folder.display());
    // The highest folder the call could create.
    let watched = if prev_dev.exists() {
        &folder
    } else {
        &prev_dev
    };
    let refused = catch_unwind(AssertUnwindSafe(|| call(&folder))).is_err();
    let created = watched.exists();
    // Clean up only the probe folder this test named (it carries this
    // process's number). Never prev-dev itself: if it was missing and is
    // there now, Cove may have made it meanwhile and filled it, and those
    // files are not the test's to delete. The test then fails and says so.
    if folder.exists() {
        let _ = std::fs::remove_dir_all(&folder);
    }
    assert!(
        refused,
        "{name}: the call into the real folder was not refused"
    );
    assert!(
        !created,
        "{name}: the refused call still created {}",
        watched.display()
    );
}

#[test]
fn recents_leave_no_lock_in_the_real_folder() {
    refused_without_a_trace("recents", |folder| {
        let _ = Recents::new(Some(folder.join("recents.toml"))).clear();
    });
}

#[test]
fn places_leave_no_lock_in_the_real_folder() {
    refused_without_a_trace("places", |folder| {
        let _ = Places::new(Some(folder.join("places.toml"))).clear();
    });
}

#[test]
fn bookmarks_leave_nothing_in_the_real_folder() {
    refused_without_a_trace("bookmarks", |folder| {
        let _ = BookmarkStore::default().save_to(&folder.join("bookmarks.toml"));
    });
}

#[test]
fn note_folders_leave_nothing_in_the_real_folder() {
    refused_without_a_trace("note-folders", |folder| {
        let _ = NoteFolderStore::default().save_to(&folder.join("note-folders.toml"));
    });
}

#[test]
fn settings_leave_nothing_in_the_real_folder() {
    refused_without_a_trace("settings", |folder| {
        let _ = Settings::default().save_to(&folder.join("prev-dev.toml"));
    });
}

#[test]
fn signatures_leave_nothing_in_the_real_folder() {
    refused_without_a_trace("signatures", |folder| {
        let _ = SignatureStore::new(folder.join("signatures")).add("Grader", b"png");
    });
}

#[test]
fn versions_leave_nothing_in_the_real_folder() {
    let dir = tempfile::tempdir().unwrap();
    let document: PathBuf = dir.path().join("graded.pdf");
    std::fs::write(&document, b"before").unwrap();
    refused_without_a_trace("versions", |folder| {
        let _ = VersionStore::new(folder.join("versions")).keep(&document);
    });
}
