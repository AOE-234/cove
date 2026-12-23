//! A test of prev-store on its own (this file,
//! built apart from the library's own unit tests) must not default to the
//! person's real Cove folders either.

use prev_store::paths;

#[test]
fn standalone_store_tests_get_folders_of_their_own() {
    let home = paths::home().expect("a home folder");
    let defaults = paths::Locations::defaults().expect("default locations");
    for path in [
        Some(defaults.versions),
        Some(defaults.signatures),
        Some(defaults.bookmarks),
        Some(defaults.note_folders),
        paths::config_file(),
        paths::data_dir(),
        paths::state_dir(),
        paths::cache_dir(),
    ]
    .into_iter()
    .flatten()
    {
        assert!(
            // The temporary folder is inside the home folder.
            !path.starts_with(&home) || path.starts_with(std::env::temp_dir()),
            "a standalone store test would use {}",
            path.display()
        );
    }
}
