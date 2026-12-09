use std::time::SystemTime;

use super::super::{RecentFile, still_the_same, update_keys};
use super::*;

fn key(path: &str, modified: i64, len: u64) -> Key {
    Key {
        path: PathBuf::from(path),
        identity: Identity {
            device: 1,
            inode: 2,
            len,
            modified: (modified, 0),
            changed: (3, 4),
        },
    }
}

fn pixels(width: u32, height: u32) -> Made {
    Made::Picture(
        Handle::from_rgba(width, height, vec![0; (width * height * 4) as usize]),
        None,
        0,
    )
}

fn set_modified(path: &Path, when: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

/// A new folder, and its path with links resolved, as prev writes the
/// paths of the files it opens.
fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let resolved = std::fs::canonicalize(dir.path()).unwrap();
    (dir, resolved)
}

fn keys(previews: &[(Key, Cancel)]) -> Vec<Key> {
    previews.iter().map(|(key, _)| key.clone()).collect()
}

#[test]
fn a_change_to_a_file_gives_it_another_key() {
    let (_dir, dir) = folder();
    let path = dir.as_path().join("graded.pdf");
    std::fs::write(&path, "%PDF-1.7 one").unwrap();
    let before = Key::now(&path).unwrap();
    assert_eq!(Key::now(&path), Some(before.clone()));
    // Another size.
    std::fs::write(&path, "%PDF-1.7 one more").unwrap();
    let longer = Key::now(&path).unwrap();
    assert_ne!(longer, before);
    // The same size, written later.
    set_modified(&path, SystemTime::now() + Duration::from_secs(60));
    let later = Key::now(&path).unwrap();
    assert_eq!(later.identity.len, longer.identity.len);
    assert_ne!(later, longer);
    // PDFs and images prev opens are tried, HEIC photos among them, and SVG
    // drawings (Premium pass C, C3); Markdown and other files keep their
    // tiles.
    for (name, tried) in [
        ("photo.heic", true),
        ("photo.avif", true),
        ("anim.gif", true),
        ("scan.tiff", true),
        ("notes.md", false),
        ("drawing.svg", true),
        ("untitled", false),
        ("essay.docx", false),
    ] {
        let other = dir.as_path().join(name);
        std::fs::write(&other, "x").unwrap();
        assert_eq!(Key::now(&other).is_some(), tried, "{name}");
    }
    // A folder is no file.
    assert_eq!(Key::now(dir.as_path()), None);
    let mut previews = Previews::default();
    let _ = previews.want([key("/a.pdf", 1, 10)]);
    let _ = previews.made(key("/a.pdf", 1, 10), None, pixels(1, 1), true);
    assert!(previews.get(&key("/a.pdf", 1, 10)).is_some());
    assert!(previews.get(&key("/a.pdf", 2, 10)).is_none());
    assert!(previews.get(&key("/a.pdf", 1, 11)).is_none());
}

/// Another file moved into a recent file's place, of the same size and
/// time, has another key.
#[test]
fn a_file_put_in_anothers_place_has_another_key() {
    let (_dir, dir) = folder();
    let path = dir.as_path().join("graded.png");
    let other = dir.as_path().join("incoming.png");
    let when = SystemTime::now() - Duration::from_secs(3600);
    std::fs::write(&path, [1; 100]).unwrap();
    std::fs::write(&other, [2; 100]).unwrap();
    set_modified(&path, when);
    set_modified(&other, when);
    let first = Key::now(&path).unwrap();
    std::fs::rename(&other, &path).unwrap();
    let second = Key::now(&path).unwrap();
    assert_eq!(
        (second.identity.len, second.identity.modified),
        (first.identity.len, first.identity.modified)
    );
    assert_ne!(second, first);
    assert!(
        second.identity.device == first.identity.device
            && second.identity.inode != first.identity.inode
    );
}

#[test]
fn previews_are_made_one_at_a_time_in_order_and_kept_while_shown() {
    let all: Vec<Key> = (0..6).map(|i| key(&format!("/{i}.pdf"), 1, 1)).collect();
    let mut previews = Previews::default();
    assert_eq!(keys(&previews.want(all.clone())), all[..1]);
    // Asking again starts nothing more while one runs.
    assert!(previews.want(all.clone()).is_empty());
    let next = previews.made(all[0].clone(), Some(all[0].clone()), Made::Tile, true);
    assert_eq!(keys(&next), all[1..2]);
    let next = previews.made(all[1].clone(), Some(all[1].clone()), Made::Tile, true);
    assert_eq!(keys(&next), all[2..3]);
    // Made ones are not made again.
    assert!(previews.want(all[..2].to_vec()).is_empty());
    // With no start window, what arrives is dropped, and so is the rest.
    assert!(
        previews
            .made(all[2].clone(), None, Made::Tile, false)
            .is_empty()
    );
    assert!(!previews.made.contains_key(&all[2]));
    assert_eq!(keys(&previews.want(all.clone())), all[2..3]);
}

/// Rows no longer shown, after Back, a search or the window closing, lose
/// their place in the queue, and one being made is stopped, its helper
/// with it; a stopped one is neither kept nor held against the file.
#[test]
fn previews_no_longer_wanted_are_stopped() {
    let all: Vec<Key> = (0..4).map(|i| key(&format!("/{i}.pdf"), 1, 1)).collect();
    let mut previews = Previews::default();
    let started = previews.want(all.clone());
    assert_eq!(keys(&started), all[..1]);
    let cancel = Arc::clone(&started[0].1);
    // Still wanted: not stopped.
    assert!(previews.want(all[..2].to_vec()).is_empty());
    assert!(!cancel.load(Ordering::Relaxed));
    // Only the last row is shown now.
    assert!(previews.want([all[3].clone()]).is_empty());
    assert!(cancel.load(Ordering::Relaxed));
    let next = previews.made(all[0].clone(), None, Made::Cancelled, true);
    assert_eq!(keys(&next), all[3..4]);
    assert!(!previews.made.contains_key(&all[0]) && !previews.failed.contains_key(&all[0]));
    // The start window closes: nothing is wanted.
    let running = Arc::clone(&next[0].1);
    assert!(previews.want(std::iter::empty()).is_empty());
    assert!(running.load(Ordering::Relaxed));
    assert!(previews.waiting.is_empty());
    // Shown again, the first is made at once.
    let _ = previews.made(all[3].clone(), None, Made::Cancelled, true);
    assert_eq!(keys(&previews.want(all.clone())), all[..1]);
}

/// A preview that could not be made is tried again only once a while has
/// passed, or at once when the file changes; never in a loop. What holds
/// for the file as it is — no preview — is remembered.
#[test]
fn failures_are_tried_again_after_a_while() {
    let first = key("/a.png", 1, 1);
    let changed = key("/a.png", 2, 1);
    let mut previews = Previews::default();
    let start = Instant::now();
    assert_eq!(
        keys(&previews.want_at([first.clone()], start)),
        std::slice::from_ref(&first)
    );
    // Failing starts nothing again by itself.
    assert!(
        previews
            .made_at(
                first.clone(),
                Some(first.clone()),
                Made::Failed,
                true,
                start
            )
            .is_empty()
    );
    assert!(previews.get(&first).is_none());
    let soon = start + Duration::from_secs(5);
    assert!(previews.want_at([first.clone()], soon).is_empty());
    // The file changed: tried at once.
    assert_eq!(
        keys(&previews.want_at([changed.clone()], soon)),
        std::slice::from_ref(&changed)
    );
    let _ = previews.made_at(
        changed.clone(),
        Some(changed.clone()),
        Made::Tile,
        true,
        soon,
    );
    // Later, the same file as before is tried once more.
    let later = start + RETRY_AFTER;
    assert_eq!(
        keys(&previews.want_at([first.clone()], later)),
        std::slice::from_ref(&first)
    );
    assert!(previews.want_at([first.clone()], later).is_empty());
    let _ = previews.made_at(first.clone(), None, Made::Failed, true, later);
    assert!(previews.want_at([first.clone()], later).is_empty());
    // A file with no preview, as it is, is not tried again.
    assert!(previews.want_at([changed], later + RETRY_AFTER).is_empty());
}

/// A file whose preview keeps failing is tried again each time its wait
/// is over, but only a few times in all; stopping a preview no longer
/// wanted is not a try. Only what the file proves about itself is kept as
/// its tile: a decoder's or the engine's failure, running out of time or
/// memory, and a crash may not happen next time.
#[test]
fn a_failing_file_is_tried_a_few_times_at_most() {
    let failing = key("/a.pdf", 1, 1);
    let mut previews = Previews::default();
    let mut now = Instant::now();
    for _ in 0..MOST_TRIES {
        assert_eq!(
            keys(&previews.want_at([failing.clone()], now)),
            std::slice::from_ref(&failing)
        );
        let _ = previews.made_at(
            failing.clone(),
            Some(failing.clone()),
            Made::Failed,
            true,
            now,
        );
        assert!(previews.want_at([failing.clone()], now).is_empty());
        now += RETRY_AFTER;
    }
    assert!(previews.want_at([failing.clone()], now).is_empty());
    assert!(
        previews
            .want_at([failing], now + 10 * RETRY_AFTER)
            .is_empty()
    );

    let scrolled = key("/b.pdf", 1, 1);
    for _ in 0..2 * MOST_TRIES {
        assert_eq!(
            keys(&previews.want_at([scrolled.clone()], now)),
            std::slice::from_ref(&scrolled)
        );
        let _ = previews.made_at(scrolled.clone(), None, Made::Cancelled, true, now);
    }

    for outcome in [Outcome::Failed, Outcome::TooLarge] {
        assert!(matches!(Made::from(outcome, None), Made::Failed));
    }
    for outcome in [Outcome::Unsupported, Outcome::Password, Outcome::Empty] {
        assert!(matches!(Made::from(outcome, None), Made::Tile));
    }
}

/// A preview made from a file that changed between the list's look and
/// the opening is kept for the file it was made from, never for the one
/// asked for, which is tried again after a while rather than at once.
#[test]
fn a_preview_counts_for_the_file_it_was_made_from() {
    let asked = key("/a.pdf", 1, 1);
    let opened = key("/a.pdf", 2, 1);
    let mut previews = Previews::default();
    let start = Instant::now();
    let _ = previews.want_at([asked.clone()], start);
    let _ = previews.made_at(
        asked.clone(),
        Some(opened.clone()),
        pixels(2, 2),
        true,
        start,
    );
    assert!(previews.get(&asked).is_none());
    assert!(previews.get(&opened).is_some());
    assert!(previews.want_at([asked.clone()], start).is_empty());
    // The row, once it has looked again, has the new key and its picture.
    assert!(previews.want_at([opened.clone()], start).is_empty());
}

/// At most KEPT previews are kept, the oldest going first, and no more
/// than KEPT_BYTES of pixels; a picture larger than the slot is never
/// kept.
#[test]
fn the_kept_previews_are_bounded_in_count_and_bytes() {
    const { assert!(KEPT * (MOST_WIDE * MOST_HIGH * 4) as usize <= KEPT_BYTES) };
    let mut previews = Previews::default();
    for i in 0..KEPT + 3 {
        let key = key(&format!("/{i}.png"), 1, 1);
        let _ = previews.want([key.clone()]);
        let _ = previews.made(key, None, pixels(MOST_WIDE, MOST_HIGH), true);
    }
    assert_eq!(previews.made.len(), KEPT);
    assert_eq!(previews.bytes, KEPT * (MOST_WIDE * MOST_HIGH * 4) as usize);
    assert!(previews.get(&key("/0.png", 1, 1)).is_none());
    assert!(
        previews
            .get(&key(&format!("/{}.png", KEPT + 2), 1, 1))
            .is_some()
    );
    for (width, height) in [(4000, 1), (1, 4000), (MOST_WIDE + 1, 1)] {
        let wide = key(&format!("/{width}x{height}.png"), 1, 1);
        let _ = previews.made(wide.clone(), None, pixels(width, height), true);
        assert!(previews.made.contains_key(&wide));
        assert!(previews.get(&wide).is_none(), "{width}x{height}");
    }
    let held: usize = previews
        .made
        .values()
        .flatten()
        .map(|v| pixel_bytes(&v.handle))
        .sum();
    assert_eq!(previews.bytes, held);
    assert!(previews.bytes <= KEPT_BYTES);
}

/// A file replaced while its row shows its preview: within one look, which
/// a shown start window takes every RECHECK, the row loses the picture and
/// shows its tile, and a click on it as it was shown does not open the
/// new file; a click on the row as it now is does.
#[test]
fn a_replaced_file_loses_its_preview_and_its_stale_row_does_not_open() {
    use iced::futures::executor::block_on;
    assert!(RECHECK <= Duration::from_secs(2));
    let (_dir, dir) = folder();
    let path = dir.as_path().join("student.png");
    std::fs::write(&path, [1; 64]).unwrap();
    let shown = Key::now(&path).unwrap();
    let mut recent = vec![RecentFile {
        modified: None,
        path: path.clone(),
        preview: Some(shown.clone()),
    }];
    let mut previews = Previews::default();
    let _ = previews.want([shown.clone()]);
    let _ = previews.made(shown.clone(), Some(shown.clone()), pixels(4, 4), true);
    let picture = |recent: &[RecentFile], previews: &Previews| {
        recent[0]
            .preview
            .as_ref()
            .and_then(|key| previews.get(key))
            .is_some()
    };
    assert!(picture(&recent, &previews));
    // Unchanged: the look changes nothing, and a click opens it.
    let looked = block_on(recheck(
        vec![path.clone()],
        Arc::new(AtomicBool::new(false)),
    ));
    assert!(still_the_same(&shown, &looked));
    assert!(!update_keys(&mut recent, looked));
    // Another student's file put in its place, as a sync would.
    let incoming = dir.as_path().join("incoming.png");
    std::fs::write(&incoming, [2; 64]).unwrap();
    std::fs::rename(&incoming, &path).unwrap();
    let looked = block_on(recheck(
        vec![path.clone()],
        Arc::new(AtomicBool::new(false)),
    ));
    // The click on the row as shown does not open it.
    assert!(!still_the_same(&shown, &looked));
    assert!(update_keys(&mut recent, looked.clone()));
    assert!(!picture(&recent, &previews));
    let now = recent[0].preview.clone().unwrap();
    assert_ne!(now, shown);
    // The row as it now is opens.
    assert!(still_the_same(&now, &looked));
    // A file gone has no key, and keeps its row's tile.
    std::fs::remove_file(&path).unwrap();
    let looked = block_on(recheck(
        vec![path.clone()],
        Arc::new(AtomicBool::new(false)),
    ));
    assert!(update_keys(&mut recent, looked));
    assert_eq!(recent[0].preview, None);
}

#[test]
fn rapid_switches_wait_for_the_old_job_and_ignore_its_duplicate_completion() {
    let a = key("/a.pdf", 1, 1);
    let b = key("/b.pdf", 1, 1);
    let mut previews = Previews::default();
    let old = previews.want([a.clone()]).pop().unwrap().1;
    previews.switch_off();
    assert!(previews.want([a.clone(), b.clone()]).is_empty());
    let next = previews.finish(a.clone(), &old, Some(a.clone()), pixels(1, 1), true);
    assert!(previews.get(&a).is_none());
    // b was next in the queue; reconcile wanted order as the UI does.
    assert_eq!(keys(&next), std::slice::from_ref(&b));
    let current = previews.finish(b.clone(), &next[0].1, Some(b), Made::Tile, true);
    assert!(current.is_empty());
    let current = previews.want([a.clone()]).pop().unwrap().1;
    assert!(
        previews
            .finish(a.clone(), &old, Some(a.clone()), pixels(1, 1), true)
            .is_empty()
    );
    assert!(previews.want([a.clone()]).is_empty());
    assert!(previews.get(&a).is_none());
    previews.finish(a.clone(), &current, Some(a.clone()), pixels(1, 1), true);
    assert!(previews.get(&a).is_some());
}

#[test]
fn constructing_a_list_key_never_resolves_the_path_on_the_update_thread() {
    let (_dir, dir) = folder();
    let path = dir.join("graded.pdf");
    std::fs::write(&path, "%PDF").unwrap();
    let listed = std::fs::metadata(&path).unwrap();
    std::fs::rename(&path, dir.join("moved.pdf")).unwrap();
    let key = Key::of(&path, &listed).expect("the UI uses only the supplied listing");
    assert_eq!(key.identity, Identity::of(&listed));
    assert_eq!(key.path, path);
}

#[test]
fn a_large_pdf_is_eligible_even_when_a_raster_image_of_that_size_is_not() {
    assert!(worth_trying(Path::new("scan.pdf"), 200_000_000));
    assert!(!worth_trying(Path::new("photo.jpg"), 200_000_000));
}
