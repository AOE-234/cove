//! Problem 51, second round: a test of prev-store on its own (this file,
//! built apart from the library's own unit tests) must not default to the
//! person's real prev folders either.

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
            !path.starts_with(&home),
            "a standalone store test would use {}",
            path.display()
        );
    }
}
