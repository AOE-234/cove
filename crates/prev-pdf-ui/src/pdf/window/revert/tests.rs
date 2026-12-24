use super::*;

#[test]
fn a_repaired_version_cannot_replace_the_current_pdf() {
    crate::pdf::window::save_tests::isolate_stores();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.pdf");
    let original = crate::pdf::test_fixtures::form_fixture();
    let mut damaged = original.clone();
    let at = damaged.windows(9).rposition(|s| s == b"startxref").unwrap();
    damaged[at] = b'?';
    assert!(engine().open_bytes(&damaged).unwrap().was_repaired());
    std::fs::write(&path, damaged).unwrap();
    let before = FileIdentity::of_path(&path).unwrap();
    let store = VersionStore::default_location().unwrap();
    let version = store.keep(&path).unwrap();
    std::fs::write(&path, &original).unwrap();
    let current = FileIdentity::of_path(&path).unwrap();
    store.wrote(&path, &before, &current).unwrap();
    assert!(store.offered_contents(&path, &version).is_ok());
    assert!(put_back(&path, &version, current).is_err());
    assert_eq!(std::fs::read(path).unwrap(), original);
}
