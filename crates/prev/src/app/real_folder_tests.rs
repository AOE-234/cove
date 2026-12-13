//! Problem 51: Photo and PDF tests that save kept a version of their
//! temporary files in the person's real
//! `~/Library/Application Support/prev-dev/versions` (2,990 entries by
//! 8 Dec). The app's own tests must never reach that folder, whether or not
//! a test remembered to point the stores elsewhere.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use prev_store::settings::Settings;
use prev_store::versions::VersionStore;

/// The real Application Support folders of both builds.
fn real_folders() -> Vec<PathBuf> {
    let home = prev_store::paths::home().expect("a home folder");
    ["prev", "prev-dev"]
        .into_iter()
        .flat_map(|app| {
            [
                home.join("Library/Application Support").join(app),
                home.join("Library/Caches").join(app),
            ]
        })
        .collect()
}

fn is_real(path: &Path) -> bool {
    real_folders().iter().any(|folder| path.starts_with(folder))
}

#[test]
fn the_stores_tests_use_by_default_are_never_the_real_folders() {
    let in_use = prev_store::paths::locations().expect("locations");
    let defaults = Settings::default().locations();
    for path in [
        &in_use.versions,
        &in_use.signatures,
        &in_use.bookmarks,
        &defaults.versions,
        &defaults.signatures,
        &defaults.bookmarks,
    ] {
        assert!(!is_real(path), "a test would use {}", path.display());
    }
    for path in [
        prev_store::settings::default_path(),
        prev_store::paths::state_dir(),
        prev_store::paths::cache_dir(),
    ]
    .into_iter()
    .flatten()
    {
        assert!(!is_real(&path), "a test would use {}", path.display());
    }
}

/// The entry folders in a version history folder, by name.
fn entries(folder: &Path) -> BTreeSet<OsString> {
    std::fs::read_dir(folder)
        .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
        .unwrap_or_default()
}

/// What a Photo or PDF save does before it overwrites a file: keep the old
/// contents in the default version store. That copy must not land in the
/// person's real version history. (The real folders are only listed and
/// read here, never opened as a store.)
#[test]
fn keeping_a_version_in_a_test_never_reaches_the_real_versions_folder() {
    let home = prev_store::paths::home().expect("a home folder");
    let real: Vec<PathBuf> = ["prev", "prev-dev"]
        .into_iter()
        .map(|app| {
            home.join("Library/Application Support")
                .join(app)
                .join("versions")
        })
        .collect();
    let before: Vec<_> = real.iter().map(|folder| entries(folder)).collect();
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("leak check.png");
    std::fs::write(&document, b"before the save").unwrap();
    let store = VersionStore::new(Settings::default().locations().versions);
    store.keep(&document).unwrap();
    // A new entry naming this test's file, in either real folder.
    let named = format!("{:?}", document.display().to_string());
    let reached: Vec<PathBuf> = real
        .iter()
        .zip(&before)
        .flat_map(|(folder, before)| {
            entries(folder)
                .into_iter()
                .filter(|name| !before.contains(name))
                .map(|name| folder.join(name))
                .collect::<Vec<_>>()
        })
        .filter(|entry| {
            std::fs::read_to_string(entry.join("index.toml"))
                .is_ok_and(|index| index.contains(&named))
        })
        .collect();
    // Take the copy back out before failing, so a failure leaves nothing.
    store.forget(&document).unwrap();
    assert!(
        reached.is_empty(),
        "a version of a test file was kept in {reached:?}"
    );
}
