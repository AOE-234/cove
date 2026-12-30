use super::*;
use crate::places::Layout;

fn sample(dir: &Path) -> Vec<Window> {
    let path = dir.join("packet.pdf");
    fs::write(&path, "private grading content").unwrap();
    vec![Window {
        frame: Some(Frame {
            width: 870.0,
            height: 672.0,
            origin: Some([-45.0, 40.0]),
        }),
        active: 0,
        tabs: vec![Tab {
            current: 0,
            files: vec![Reference {
                identity: FileIdentity::of_path(&path).unwrap(),
                path,
            }],
            view: View::Pdf {
                place: Some(Place {
                    page: 3,
                    x: 18.0,
                    y: 100.0,
                    zoom: 1.5,
                    fit: None,
                    layout: Layout::Continuous,
                    sidebar: None,
                    filmstrip: false,
                    sidebar_only: false,
                }),
            },
        }],
    }]
}

#[test]
fn opt_in_only_private_consumed_once_and_forgotten_even_after_interruption() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let store = || Store::new(Some(path.clone()));
    let mut first = store();
    let windows = sample(dir.path());
    assert!(first.begin().unwrap().is_empty());
    first.finish(windows.clone()).unwrap();
    assert!(!path.exists());
    first.set_enabled(true).unwrap();
    first.finish(windows.clone()).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("packet.pdf"));
    assert!(!text.contains("private grading content"));
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    }
    let mut restarted = store();
    assert_eq!(restarted.begin().unwrap(), windows);
    assert!(restarted.enabled());
    assert!(!fs::read_to_string(&path).unwrap().contains("packet.pdf"));
    drop(restarted);
    let mut interrupted = store();
    assert!(interrupted.begin().unwrap().is_empty());
    interrupted.set_enabled(false).unwrap();
    interrupted.finish(windows).unwrap();
    let mut off = store();
    assert!(off.begin().unwrap().is_empty());
    assert!(!off.enabled());
}

#[test]
fn stale_writers_and_locked_transactions_cannot_undo_forget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let mut old = Store::new(Some(path.clone()));
    old.set_enabled(true).unwrap();
    let mut other = Store::new(Some(path.clone()));
    other.begin().unwrap();
    let lock = private_options().open(path.with_extension("lock")).unwrap();
    lock.lock().unwrap();
    assert!(other.set_enabled(false).is_err());
    assert!(other.enabled());
    drop(lock);
    other.set_enabled(false).unwrap();
    assert!(old.finish(sample(dir.path())).is_err());
    assert!(!fs::read_to_string(&path).unwrap().contains("packet.pdf"));
    assert!(old.begin().unwrap().is_empty());
    assert!(!old.enabled());
}

#[test]
fn bad_version_out_of_bounds_nonfinite_and_torn_records_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let mut store = Store::new(Some(path.clone()));
    store.set_enabled(true).unwrap();
    let mut windows = sample(dir.path());
    windows[0].active = 1;
    assert!(store.finish(windows.clone()).is_err());
    windows[0].active = 0;
    windows[0].frame.as_mut().unwrap().width = f32::NAN;
    assert!(store.finish(windows).is_err());
    for bad in [
        "version = 2\nenabled = true\nwindows = []",
        "enabled = true\nwin",
        "version = 1\nenabled = true\nwindows = []\npassword = 'secret'",
    ] {
        fs::write(&path, bad).unwrap();
        assert!(store.begin().is_err());
        assert!(!store.enabled());
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    }
    store.set_enabled(false).unwrap();
}

#[test]
fn links_and_shared_permissions_cannot_be_opened_or_overwritten() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let target = dir.path().join("another.toml");
    fs::write(&target, "other").unwrap();
    symlink(&target, &path).unwrap();
    let mut store = Store::new(Some(path.clone()));
    assert!(store.begin().is_err());
    assert!(store.set_enabled(true).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "other");
    fs::remove_file(&path).unwrap();
    store.set_enabled(true).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(store.begin().is_err());
    assert!(!store.enabled());
}

#[test]
fn what_an_ended_cove_left_unfinished_never_stops_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    // A number the system gives out again.
    let left = path.with_extension(format!("{}.pending", std::process::id()));
    fs::write(&left, b"half").unwrap();
    let mut store = Store::new(Some(path.clone()));
    store.begin().unwrap();
    store.set_enabled(true).unwrap();
    store.finish(sample(dir.path())).unwrap();
    let mut next = Store::new(Some(path));
    assert_eq!(next.begin().unwrap().len(), 1);
}
