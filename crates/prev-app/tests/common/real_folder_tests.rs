//! Photo and PDF tests that save kept a version of their
//! temporary files in the person's real versions folder.
//! The app's own tests must never reach that folder, whether or not
//! a test remembered to point the stores elsewhere.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use prev_store::settings::Settings;
use prev_store::versions::VersionStore;

/// The folders of both builds of Cove, as the person has them.
fn real_folders() -> [PathBuf; 2] {
    let local = std::env::var_os("LOCALAPPDATA").expect("a folder for apps' own files");
    ["Cove", "Cove Dev"].map(|app| Path::new(&local).join(app))
}

#[test]
fn the_stores_tests_use_by_default_are_never_the_real_folders() {
    let real = real_folders();
    let own = prev_store::paths::APP_DIR;
    assert!(real.iter().any(|folder| folder.ends_with(own)), "{own}");
    let in_use = prev_store::paths::locations().expect("locations");
    let defaults = Settings::default().locations();
    let kept = [in_use, defaults]
        .map(|at| [at.versions, at.signatures, at.bookmarks, at.note_folders].map(Some));
    let others = [
        prev_store::settings::default_path(),
        prev_store::paths::state_dir(),
        prev_store::paths::cache_dir(),
    ];
    for path in kept.into_iter().flatten().chain(others) {
        let path = path.expect("a folder of its own");
        assert!(
            !real.iter().any(|folder| path.starts_with(folder)),
            "a test would use {}",
            path.display()
        );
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
    let real = real_folders().map(|folder| folder.join("versions"));
    let before: Vec<_> = real.iter().map(|folder| entries(folder)).collect();
    let dir = crate::app::test_folder();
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
