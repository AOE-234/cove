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

/// Drives and files have numbers that use every bit.
#[test]
fn a_file_with_the_largest_number_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let mut windows = sample(dir.path());
    let identity = &mut windows[0].tabs[0].files[0].identity;
    (identity.dev, identity.ino) = (u64::MAX - 1, u64::MAX);
    let mut store = Store::new(Some(path.clone()));
    store.set_enabled(true).unwrap();
    store.finish(windows.clone()).unwrap();
    assert_eq!(Store::new(Some(path)).begin().unwrap(), windows);
}

/// A group keeps photos nobody looked at. Cove never read those, and on a
/// stick it knows a file by what it read.
#[test]
fn a_photo_only_listed_can_be_edited_once_its_window_is_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::new(Some(dir.path().join("session.toml")));
    store.set_enabled(true).unwrap();
    store.finish(sample(dir.path())).unwrap();
    let Reference { path, identity } = store.begin().unwrap()[0].tabs[0].files[0].clone();
    identity.require_at(&path).unwrap();
    crate::atomic::write_if_unchanged(&path, b"turned", Some(&identity)).unwrap();
}

#[test]
fn stale_writers_and_locked_transactions_cannot_undo_forget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let mut old = Store::new(Some(path.clone()));
    old.set_enabled(true).unwrap();
    let mut other = Store::new(Some(path.clone()));
    other.begin().unwrap();
    let lock = own_options().open(path.with_extension("lock")).unwrap();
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
fn links_and_second_names_cannot_be_opened_or_overwritten() {
    use std::os::windows::fs::symlink_file as symlink;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.toml");
    let target = dir.path().join("another.toml");
    fs::write(&target, "other").unwrap();
    symlink(&target, &path).expect("links, which this drive may lack");
    let mut store = Store::new(Some(path.clone()));
    assert!(store.begin().is_err());
    assert!(store.set_enabled(true).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "other");
    fs::remove_file(&path).unwrap();
    store.set_enabled(true).unwrap();
    fs::hard_link(&path, dir.path().join("second")).unwrap();
    assert!(store.begin().is_err());
    assert!(!store.enabled());
}
