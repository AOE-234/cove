use std::time::SystemTime;

use super::super::{RecentFile, update_keys};
use super::*;

fn key(path: &str, modified: u64, len: u64) -> Key {
    Key {
        len,
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(modified)),
        ..Key::at(Path::new(path))
    }
}

fn pixels(width: u32, height: u32) -> Option<Picture> {
    Some(Picture {
        handle: Handle::from_rgba(width, height, vec![0; (width * height * 4) as usize]),
        pages: 0,
    })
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
    let dir = crate::app::test_folder();
    let resolved = std::fs::canonicalize(dir.path()).unwrap();
    (dir, resolved)
}

#[test]
fn picture_pressure_keeps_the_visible_row_and_allows_a_released_preview_to_return() {
    use prev::memory_budget::{Budget, Cache, Inventory, total};

    struct OtherWindow;
    impl Cache for OtherWindow {
        fn inventory(&self, pictures: &mut Inventory, _: bool) {
            pictures.protected_bytes(total());
        }
        fn release(&mut self, _: &HashSet<iced::advanced::image::Id>) {}
    }

    let mut previews = Previews::default();
    let old = key("/old.pdf", 1, 10);
    let shown = key("/shown.pdf", 2, 10);
    for entry in [&old, &shown] {
        let (key, job) = previews.want([entry.clone()]).unwrap();
        previews.finish(key, &job, pixels(3, 2));
    }
    assert_eq!(previews.entries.len(), 2);
    Budget::default().fit(&mut [(&mut OtherWindow, true), (&mut previews, true)]);
    assert_eq!(previews.entries.len(), 1);
    assert!(previews.get(&shown).is_some());
    assert!(previews.get(&old).is_none());
    assert_eq!(previews.want([old.clone()]).unwrap().0, old);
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
    assert_eq!(later.len, longer.len);
    assert_ne!(later, longer);
    for (name, tried) in [
        ("photo.heic", true),
        ("photo.avif", true),
        ("anim.gif", true),
        ("scan.tiff", true),
        ("notes.md", true),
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
    previews.insert(key("/a.pdf", 1, 10), pixels(1, 1));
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
    assert_eq!((second.len, second.modified), (first.len, first.modified));
    assert_ne!(second, first);
    assert_ne!(second.revision.1, first.revision.1);
}

#[test]
fn a_few_workers_discard_cancelled_or_duplicate_completions_and_use_current_rows() {
    let mut previews = Previews::default();
    let [a, b, c, d] = ["a.pdf", "b.pdf", "c.pdf", "d.pdf"].map(|name| key(name, 1, 1));
    // One slow file does not hold up the others, in the order of the rows.
    let rows = [a.clone(), b.clone(), c.clone(), d.clone()];
    let first = previews.want(rows.clone());
    let jobs: Vec<_> = (first.into_iter())
        .chain(std::iter::from_fn(|| previews.next()))
        .collect();
    let asked: Vec<_> = jobs.iter().map(|(key, _)| key.clone()).collect();
    assert_eq!(asked, rows[..WORKERS]);
    previews.finish(b.clone(), &jobs[1].1, pixels(1, 1));
    assert!(previews.get(&b).is_some() && previews.get(&a).is_none());
    let (asked, fourth) = previews.next().unwrap();
    assert_eq!(asked, d);
    // Scrolled past: a cancelled worker keeps its place until it returns.
    assert!(previews.want([d.clone(), key("e.pdf", 1, 1)]).is_none());
    assert!(jobs[0].1.load(Ordering::Relaxed) && jobs[2].1.load(Ordering::Relaxed));
    assert!(!fourth.load(Ordering::Relaxed));
    previews.finish(a.clone(), &jobs[0].1, pixels(1, 1));
    assert!(previews.get(&a).is_none());
    // A second answer from the same worker frees nothing.
    previews.finish(a.clone(), &jobs[0].1, pixels(1, 1));
    assert_eq!(previews.running().len(), WORKERS - 1);
    let (_, current) = previews.want([a.clone(), d.clone()]).unwrap();
    previews.finish(a.clone(), &jobs[0].1, pixels(1, 1));
    assert!(previews.get(&a).is_none());
    previews.finish(a.clone(), &current, pixels(1, 1));
    assert!(previews.get(&a).is_some());
    previews.switch_off();
    assert!(fourth.load(Ordering::Relaxed));
    for (key, job) in [(&c, &jobs[2].1), (&d, &fourth)] {
        previews.finish(key.clone(), job, pixels(1, 1));
    }
    assert!(previews.is_empty());
}

#[test]
fn retries_are_bounded_and_do_not_block_a_changed_file() {
    let mut previews = Previews::default();
    let a = key("a.pdf", 1, 1);
    for _ in 0..3 {
        let (_, job) = previews.want([a.clone()]).unwrap();
        previews.finish(a.clone(), &job, None);
        assert!(previews.want([a.clone()]).is_none());
        previews.entries[0].at -= Duration::from_secs(31);
    }
    assert!(previews.want([a]).is_none());
    assert!(previews.want([key("a.pdf", 2, 1)]).is_some());
}

#[test]
fn the_kept_previews_are_bounded_in_count_and_bytes() {
    let mut previews = Previews::default();
    for i in 0..KEPT + 3 {
        previews.insert(
            key(&format!("/{i}.png"), 1, 1),
            pixels(MOST_WIDE, MOST_HIGH),
        );
    }
    assert_eq!(previews.entries.len(), KEPT);
    assert!(previews.get(&key("/0.png", 1, 1)).is_none());
    assert!(previews.get(&key("/3.png", 1, 1)).is_some());
    for (w, h) in [(4000, 1), (1, 4000), (MOST_WIDE + 1, 1)] {
        let wide = key(&format!("/{w}x{h}.png"), 1, 1);
        previews.insert(wide.clone(), pixels(w, h));
        assert!(previews.get(&wide).is_none());
    }
}

/// A file replaced while its row shows its preview: within one look, which
/// a shown start window takes every RECHECK, the row loses the picture and
/// shows its tile, and a click on it as it was shown does not open the
/// new file; a click on the row as it now is does.
#[test]
fn a_replaced_file_loses_its_preview() {
    use iced::futures::executor::block_on;
    assert!(RECHECK <= Duration::from_secs(2));
    let (_dir, dir) = folder();
    let path = dir.as_path().join("student.png");
    std::fs::write(&path, [1; 64]).unwrap();
    let shown = Key::now(&path).unwrap();
    let mut recent = vec![RecentFile {
        preview: Some(shown.clone()),
        ..RecentFile::at(path.clone())
    }];
    let mut previews = Previews::default();
    previews.insert(shown.clone(), pixels(4, 4));
    let picture = |recent: &[RecentFile], previews: &Previews| {
        recent[0]
            .preview
            .as_ref()
            .and_then(|key| previews.get(key))
            .is_some()
    };
    assert!(picture(&recent, &previews));
    // Unchanged: the look changes nothing.
    let looked = block_on(recheck(
        vec![path.clone()],
        Arc::new(AtomicBool::new(false)),
    ));
    assert!(!update_keys(&mut recent, looked));
    // Another student's file put in its place, as a sync would.
    let incoming = dir.as_path().join("incoming.png");
    std::fs::write(&incoming, [2; 64]).unwrap();
    std::fs::rename(&incoming, &path).unwrap();
    let looked = block_on(recheck(
        vec![path.clone()],
        Arc::new(AtomicBool::new(false)),
    ));
    assert!(update_keys(&mut recent, looked));
    assert!(!picture(&recent, &previews));
    let now = recent[0].preview.clone().unwrap();
    assert_ne!(now, shown);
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
fn constructing_a_list_key_never_resolves_the_path_on_the_update_thread() {
    let (_dir, dir) = folder();
    let path = dir.join("graded.pdf");
    std::fs::write(&path, "%PDF").unwrap();
    let listed = std::fs::metadata(&path).unwrap();
    std::fs::rename(&path, dir.join("moved.pdf")).unwrap();
    let key = Key::of(&path, &listed).expect("the UI uses only the supplied listing");
    assert_eq!(key.len, listed.len());
    assert_eq!(key.path, path);
}

#[test]
fn a_large_pdf_is_eligible_even_when_a_raster_image_of_that_size_is_not() {
    assert!(worth_trying(Path::new("scan.pdf"), 200_000_000));
    assert!(!worth_trying(Path::new("photo.jpg"), 200_000_000));
}

fn assert_picture(picture: Picture) {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = picture.handle
    else {
        panic!("expected RGBA")
    };
    assert!(width > 0 && width <= MOST_WIDE && height > 0 && height <= MOST_HIGH);
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    let rgba = pixels.as_chunks::<4>().0;
    assert!(
        rgba.iter()
            .any(|p| p[3] > 0 && p[..3].iter().any(|&v| v < 180))
    );
    assert!(rgba.iter().any(|p| p != &rgba[0]));
}

fn samples(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let pixels = ::image::RgbImage::from_fn(160, 120, |x, _| {
        ::image::Rgb(if x < 80 {
            [211, 40, 51]
        } else {
            [20, 130, 210]
        })
    });
    for name in ["one.png", "one.jpg"] {
        let path = dir.join(name);
        pixels.save(&path).unwrap();
        files.push(path);
    }
    let scan = dir.join("grayscale.png");
    ::image::GrayImage::from_fn(80, 60, |x, _| ::image::Luma([(x * 3) as u8]))
        .save(&scan)
        .unwrap();
    files.push(scan);
    let bitmap = prev_pdf::engine::Bitmap {
        width: 160,
        height: 120,
        pixels: ::image::DynamicImage::ImageRgb8(pixels)
            .into_rgba8()
            .into_raw(),
    };
    let pdf =
        prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(160., 120.)).unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50"><circle cx="25" cy="25" r="20" fill="red"/></svg>"#;
    for (name, bytes) in [
        ("one.pdf", pdf.as_slice()),
        ("one.svg", svg.as_slice()),
        ("one.md", b"# Field & lab <notes>\nFirst week".as_slice()),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        files.push(path);
    }
    files
}

#[test]
fn portable_start_thumbnails_show_content_and_reject_incomplete_input() {
    let (_temp, dir) = folder();
    assert!(thumbnail(&dir).is_none());
    for path in samples(&dir) {
        let picture = thumbnail(&path).unwrap_or_else(|| panic!("no picture for {path:?}"));
        assert_eq!(picture.pages, u32::from(path.ends_with("one.pdf")));
        assert_picture(picture);
        let data = std::fs::read(&path).unwrap();
        if !path.ends_with("one.md") {
            std::fs::write(&path, &data[..data.len() / 2]).unwrap();
            assert!(thumbnail(&path).is_none(), "{path:?}");
        }
        for bad in [b"".as_slice(), b"\xffjunk", b"%PDF-1.7\ntruncated\xff"] {
            std::fs::write(&path, bad).unwrap();
            assert!(thumbnail(&path).is_none(), "{path:?}");
        }
    }
}

#[test]
fn markdown_preview_keeps_long_lines_inside_the_paper() {
    let (_temp, dir) = folder();
    let path = dir.join("notes.md");
    std::fs::write(&path, format!("# {}\n{}", "W".repeat(80), "W".repeat(80))).unwrap();
    let Handle::Rgba { width, pixels, .. } = thumbnail(&path).unwrap().handle else {
        panic!()
    };
    for row in pixels.chunks_exact(width as usize * 4) {
        assert!(row[row.len() - 32..].iter().all(|&byte| byte == 255));
    }
}

#[test]
fn quicklook_returns_real_pixels_for_a_local_photo() {
    let (_temp, dir) = folder();
    let files = samples(&dir);
    let picture = quicklook::request(&files[0], &AtomicBool::new(false)).expect("Quick Look PNG");
    assert_picture(picture);
}
