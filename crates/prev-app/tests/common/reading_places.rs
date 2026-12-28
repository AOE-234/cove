use super::*;
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::save_tests::Driver;
    use prev::pdf::layout::Area;
    use prev::pdf::viewer::{PdfMessage, Zoom};
    use prev_pdf::engine::Bitmap;
    use prev_pdf::geometry::{Point, Rect, Size};

    /// Clear Recents could not take `places.lock` (problems 238, 244, 267):
    /// print every process holding it, and whether it is still held now.
    fn report_lock_holders(lock: &Path) {
        let holders = std::process::Command::new("/usr/sbin/lsof")
            .args(["+c0", "-n", "-P"])
            .arg(lock)
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
        let still_held = std::fs::File::open(lock).map(|file| file.try_lock().is_err());
        eprintln!(
            "places.lock busy at Clear Recents; this test process is {}; still held: {still_held:?}; holders:\n{holders:?}",
            std::process::id()
        );
    }

    fn packet(path: &Path) {
        let mut document = prev_pdf::PictureDocument::new();
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        for _ in 0..3 {
            document
                .add(&pixel, Size::new(600., 800.), Rect::new(0., 0., 1., 1.))
                .unwrap();
        }
        std::fs::write(path, document.finish().unwrap()).unwrap();
    }

    fn send(driver: &mut Driver, doc: DocId, message: PdfMessage) {
        driver.send(Message::Pdf(doc, pdf_window::Message::Viewer(message)));
    }

    #[test]
    fn reading_place_debounces_restores_and_untouched_close_preserves_it_and_the_pdf() {
        let dir = crate::app::test_folder();
        let file = dir.path().join("places.toml");
        let pdf = dir.path().join("packet.pdf");
        packet(&pdf);
        let pdf = std::fs::canonicalize(pdf).unwrap();
        let bytes = std::fs::read(&pdf).unwrap();
        let mtime = std::fs::metadata(&pdf).unwrap().modified().unwrap();
        let mut driver = Driver::new();
        driver.prev.places = prev_store::places::Places::new(Some(file.clone()));
        let window = driver.open(&pdf);
        let doc = driver.prev.doc(window);
        send(
            &mut driver,
            doc,
            PdfMessage::GoTo {
                page: 1,
                point: None,
            },
        );
        send(&mut driver, doc, PdfMessage::Zoom(Zoom::To(1.5)));
        send(
            &mut driver,
            doc,
            PdfMessage::ScrollBy {
                dx: 53.5,
                dy: 63.25,
            },
        );
        let before = driver.viewer(window).view;
        assert!(!file.exists(), "scrolling wrote through immediately");
        assert!(driver.run_until(Duration::from_secs(6), |_| file.exists()));
        let stored = std::fs::read(&file).unwrap();
        let expected = driver.prev.places.get(&pdf).unwrap();
        assert_eq!((expected.page, expected.zoom), (1, 1.5));

        driver.send(Message::CloseRequested(window));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&window)));
        driver.prev.places = prev_store::places::Places::new(Some(file.clone()));
        let reopened = driver.open(&pdf);
        let doc = driver.prev.doc(reopened);
        send(
            &mut driver,
            doc,
            PdfMessage::ViewChanged(Area {
                x: 0.,
                y: 0.,
                ..before
            }),
        );
        let viewer = driver.viewer(reopened);
        assert_eq!(
            (viewer.current, viewer.layout.zoom, viewer.view),
            (1, 1.5, before)
        );
        send(
            &mut driver,
            doc,
            PdfMessage::ViewChanged(Area {
                width: 910.,
                ..before
            }),
        );
        assert!(!driver.prev.dirty_places.contains_key(&doc));
        driver.send(Message::CloseRequested(reopened));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&reopened)));
        assert_eq!(std::fs::read(&file).unwrap(), stored);
        assert_eq!(std::fs::read(&pdf).unwrap(), bytes);
        assert_eq!(std::fs::metadata(&pdf).unwrap().modified().unwrap(), mtime);
    }

    /// The place reached in the last moments before a window closes is kept
    /// for every kind of document, not only PDFs.
    #[test]
    fn closing_a_window_at_once_keeps_the_place_in_every_reader() {
        let limit = Duration::from_secs(5);
        for name in ["photo.png", "drawing.svg", "essay.md"] {
            let dir = crate::app::test_folder();
            let root = std::fs::canonicalize(dir.path()).unwrap();
            let path = root.join(name);
            match name {
                "photo.png" => ::image::RgbaImage::new(320, 240).save(&path).unwrap(),
                "drawing.svg" => std::fs::write(
                    &path,
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="240"/>"#,
                )
                .unwrap(),
                _ => std::fs::write(&path, "# Aim\n\n# Method\n").unwrap(),
            }
            let list = root.join("places.toml");
            let mut d = Driver::new();
            d.prev.places = prev_store::places::Places::new(Some(list.clone()));
            let window = if name.ends_with("md") {
                d.open_markdown(&path, limit).0
            } else {
                d.open(&path)
            };
            let doc = d.prev.doc(window);
            // Markdown remembers whether its Contents stood open.
            if name.ends_with("md") {
                d.send_markdown(doc, prev::markdown::Message::Outline);
            } else {
                let zoom = d.prev.shortcut(doc, prev::shortcuts::Action::ZoomIn);
                d.add(zoom);
            }
            assert!(
                d.run_until(limit, |d| d.prev.dirty_places.contains_key(&doc)),
                "{name}"
            );
            let left = d.images(window).map(|i| i.reading_place().unwrap());
            // macOS can close a window without asking Cove first.
            d.send(Message::WindowClosed(window));
            let _ = d.prev.places.drain();
            let mut saved = prev_store::places::Places::new(Some(list));
            let kept = saved.get(&path).unwrap_or_else(|| panic!("{name}"));
            match left {
                Some(left) => assert!(
                    kept.fit == left.fit && (kept.zoom - left.zoom).abs() < 0.001,
                    "{name}: {kept:?}, left at {left:?}"
                ),
                None => assert!(kept.sidebar.is_some(), "{name}: {kept:?}"),
            }
        }
    }

    /// The list of reading places is busy while tabs close, as when the disk
    /// is slow. Closing one must not hold the window; Quit must still wait.
    #[test]
    fn closing_a_tab_does_not_wait_for_the_reading_places_and_quit_does() {
        let limit = Duration::from_secs(5);
        let dir = crate::app::test_folder();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let list = root.join("places.toml");
        let files = ["a.pdf", "b.pdf", "c.pdf"].map(|name| root.join(name));
        files.iter().for_each(|file| packet(file));
        let mut driver = Driver::new();
        driver.prev.places = prev_store::places::Places::new(Some(list.clone()));
        let window = driver.open(&files[0]);
        for file in &files[1..] {
            let open = driver
                .prev
                .open_from(vec![file.clone()], tab_open::OpenFrom::Strip(window));
            driver.add(open);
            assert!(driver.run_until(limit, |d| {
                d.prev.tab_showing(file) == Some(d.prev.doc(window))
                    && d.pdf(window).and_then(PdfWindow::viewer).is_some()
            }));
        }
        let [a, b, c] = files
            .each_ref()
            .map(|file| driver.prev.tab_showing(file).unwrap());
        for doc in [a, b, c] {
            let to = PdfMessage::GoTo {
                page: 2,
                point: None,
            };
            send(&mut driver, doc, to);
        }
        let lock = std::fs::File::create(list.with_extension("lock")).unwrap();
        lock.try_lock().unwrap();
        let started = std::time::Instant::now();
        driver.send(Message::Strip(window, tabs::StripMessage::Close(b)));
        let held = started.elapsed();
        // The list gives up on a busy file after 250 ms.
        assert!(
            held < Duration::from_millis(240),
            "the window froze {held:?}"
        );
        assert!(driver.run_until(limit, |d| d.prev.tab(b).is_none()));
        // Opened again at once, it goes back to its page.
        assert_eq!(driver.prev.places.get(&files[1]).unwrap().page, 2);
        lock.unlock().unwrap();
        driver.send(Message::Strip(window, tabs::StripMessage::Close(c)));
        let _ = driver.prev.places.drain();

        lock.try_lock().unwrap();
        let busy = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            lock.unlock().unwrap();
        });
        driver.quit_and_wait(window, limit);
        let mut disk = prev_store::places::Places::new(Some(list));
        assert_eq!(disk.get(&files[0]).map(|place| place.page), Some(2));
        assert_eq!(disk.get(&files[2]).map(|place| place.page), Some(2));
        busy.join().unwrap();
    }

    #[test]
    fn cleared_markdown_place_stays_gone_after_a_queued_update_and_close() {
        let (dir, path) = prev_test_kit::file_in_folder("essay.md", "# One\n\n# Two");
        let file = dir.path().join("places.toml");
        let mut d = Driver::new();
        d.prev.places = prev_store::places::Places::new(Some(file.clone()));
        let limit = Duration::from_secs(30);
        let (w, id) = d.open_markdown(&path, limit);
        d.send_markdown(id, prev::markdown::Message::Outline);
        d.prev.flush_place(id, &path);
        assert!(
            prev_store::places::Places::new(Some(file.clone()))
                .get(&path)
                .is_some()
        );
        d.send_markdown(id, prev::markdown::Message::Outline);
        let due = d.prev.dirty_places[&id].ticket;
        d.send(Message::External(External::RecentsCleared));
        d.send(Message::ReadingPlaceDue(id, due));
        d.close_and_wait(w, limit);
        let _ = d.prev.places.drain();
        assert!(
            prev_store::places::Places::new(Some(file))
                .get(&path)
                .is_none()
        );
    }

    #[test]
    fn a_place_waiting_when_a_link_is_followed_belongs_to_the_note_left() {
        let (dir, _) = prev_test_kit::file_in_folder("one.md", "# One\n\n[Two](two.md)");
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let [one, two] = ["one.md", "two.md"].map(|name| folder.join(name));
        std::fs::write(&two, "# Two").unwrap();
        let mut d = Driver::new();
        d.prev.places = prev_store::places::Places::new(Some(folder.join("places.toml")));
        let (_, id) = d.open_markdown(&one, Duration::from_secs(30));
        d.send_markdown(id, prev::markdown::Message::Outline);
        assert!(d.prev.dirty_places.contains_key(&id));
        let link = prev::markdown::Message::LinkClicked("two.md".into());
        d.send_markdown(id, link);
        assert!(d.run_until(Duration::from_secs(30), |d| {
            d.prev.tab_showing(&two) == Some(id)
        }));
        assert!(!d.prev.dirty_places.contains_key(&id));
        assert!(d.prev.places.get(&one).is_some_and(|p| p.sidebar.is_some()));
        assert!(d.prev.places.get(&two).is_none());
    }

    #[test]
    fn clear_recents_aborts_every_dirty_tab_and_only_new_input_writes_a_place() {
        let dir = crate::app::test_folder();
        let place_file = dir.path().join("places.toml");
        let a = dir.path().join("a.pdf");
        let b = dir.path().join("b.pdf");
        packet(&a);
        packet(&b);
        let a = std::fs::canonicalize(a).unwrap();
        let b = std::fs::canonicalize(b).unwrap();
        let mut driver = Driver::new();
        driver.prev.places = prev_store::places::Places::new(Some(place_file.clone()));
        let first = driver.open(&a);
        let a_doc = driver.prev.doc(first);
        driver.send(Message::WindowFocused(first));
        driver.send(Message::External(External::OpenPaths(vec![b.clone()])));
        assert!(driver.run_until(Duration::from_secs(5), |d| {
            d.prev.tab_showing(&b).is_some() && d.pdf(first).and_then(PdfWindow::viewer).is_some()
        }));
        let b_doc = driver.prev.tab_showing(&b).unwrap();
        assert_eq!(driver.prev.locate(b_doc).unwrap().0, first);
        for doc in [a_doc, b_doc] {
            send(
                &mut driver,
                doc,
                PdfMessage::GoTo {
                    page: 1,
                    point: Some(Point::new(0., 43.)),
                },
            );
        }
        let a_due = driver.prev.dirty_places[&a_doc].ticket;
        driver.send(Message::ReadingPlaceDue(a_doc, a_due));
        assert!(driver.prev.places.get(&a).is_some());
        send(&mut driver, a_doc, PdfMessage::ScrollBy { dx: 0., dy: 25. });
        let pending: Vec<_> = driver
            .prev
            .dirty_places
            .iter()
            .map(|(&doc, pending)| (doc, pending.ticket))
            .collect();
        assert_eq!(pending.len(), 2);
        driver.send(Message::External(External::RecentsCleared));
        if driver.prev.places.get(&a).is_some() {
            report_lock_holders(&place_file.with_extension("lock"));
        }
        let empty = std::fs::read(&place_file).unwrap();
        assert!(driver.prev.dirty_places.is_empty());
        for (doc, ticket) in pending {
            driver.send(Message::ReadingPlaceDue(doc, ticket));
        }
        driver.send(Message::Strip(first, tabs::StripMessage::Close(a_doc)));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.tab(a_doc).is_none()));
        let mut disk = prev_store::places::Places::new(Some(place_file.clone()));
        assert_eq!((disk.get(&a), disk.get(&b)), (None, None));
        assert_eq!(std::fs::read(&place_file).unwrap(), empty);

        send(&mut driver, b_doc, PdfMessage::ScrollBy { dx: 0., dy: 50. });
        driver.send(Message::CloseRequested(first));
        assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&first)));
        let mut disk = prev_store::places::Places::new(Some(place_file.clone()));
        assert!(disk.get(&b).is_some(), "close did not flush new input");
        assert!(disk.get(&a).is_none());

        // Exercise the Start action after native confirmation, without
        // opening or modifying the system's actual Recent Documents menu.
        driver.send(Message::External(External::OpenPaths(Vec::new())));
        let start = driver.prev.start_windows()[0];
        let _ = driver.prev.clear_start_recents(Some(start));
        assert!(driver.prev.start_mut(start).unwrap().cleared_here);
        assert!(driver.prev.places.get(&b).is_none());
        assert!(
            prev_store::places::Places::new(Some(place_file))
                .get(&b)
                .is_none()
        );
    }
}

/// Settings → Reading's Default Paper and PDF Page Layout, and
/// Settings → Storage's Show in Finder.
#[cfg(test)]
mod fresh_defaults {
    use super::*;
    use crate::app::save_tests::Driver;
    use prev::pdf::PaperMode;
    use prev::pdf::layout::ViewMode;
    use prev_store::places::{Layout, Place, Places};
    use prev_store::settings::{DefaultPaper, PdfLayout};

    fn pdf(path: &Path) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut document = prev_pdf::PictureDocument::new();
        let pixel = prev_pdf::engine::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        for _ in 0..4 {
            let page = prev_pdf::geometry::Size::new(600., 800.);
            document
                .add(&pixel, page, prev_pdf::geometry::Rect::new(0., 0., 1., 1.))
                .unwrap();
        }
        std::fs::write(path, document.finish().unwrap()).unwrap();
        std::fs::canonicalize(path).unwrap()
    }

    fn paper_and_mode(driver: &Driver, window: window::Id) -> (PaperMode, ViewMode) {
        let viewer = driver.viewer(window);
        (viewer.paper_mode(), viewer.mode)
    }

    fn markdown_paper(driver: &Driver, window: window::Id) -> PaperMode {
        match &driver.prev.windows[&window].active_tab().content {
            Content::Document(document) => document.markdown.as_ref().unwrap().paper,
            _ => panic!("not a Markdown tab"),
        }
    }

    fn open_markdown(driver: &mut Driver, path: &Path) -> window::Id {
        let before: Vec<window::Id> = driver.prev.windows.keys().copied().collect();
        let opening = driver.prev.open_document(path.to_path_buf());
        driver.add(opening);
        *driver
            .prev
            .windows
            .keys()
            .find(|id| !before.contains(id))
            .unwrap()
    }

    #[test]
    fn defaults_start_fresh_files_only_and_leave_remembered_and_open_ones_alone() {
        let dir = crate::app::test_folder();
        let fresh = pdf(&dir.path().join("New/Fresh.pdf"));
        let remembered = pdf(&dir.path().join("Read/Remembered.pdf"));
        let sibling = pdf(&dir.path().join("Read/Sibling.pdf"));
        let already_open = pdf(&dir.path().join("Open/Already.pdf"));
        let notes = dir.path().join("Notes.md");
        std::fs::write(&notes, "# Notes\n\nA paragraph.\n").unwrap();
        let mut places = Places::new(Some(dir.path().join("places.toml")));
        let place = Place {
            page: 2,
            x: 0.,
            y: 0.,
            zoom: 1.,
            fit: None,
            layout: Layout::Continuous,
            sidebar: None,
            filmstrip: false,
            sidebar_only: false,
        };
        places.remember(&remembered, place).unwrap();

        // Today's defaults: Original paper, One Page.
        let mut driver = Driver::new();
        driver.prev.places = Places::new(Some(dir.path().join("places.toml")));
        let open = driver.open(&already_open);
        assert_eq!(
            paper_and_mode(&driver, open),
            (PaperMode::Original, ViewMode::Continuous)
        );

        driver.send(Message::DefaultPaper(DefaultPaper::Hearth));
        driver.send(Message::PdfLayoutDefault(PdfLayout::TwoPages));
        assert_eq!(
            (
                driver.prev.settings.default_paper,
                driver.prev.settings.pdf_layout
            ),
            (DefaultPaper::Hearth, PdfLayout::TwoPages)
        );
        // A file already open keeps its paper and layout.
        assert_eq!(
            paper_and_mode(&driver, open),
            (PaperMode::Original, ViewMode::Continuous)
        );

        let window = driver.open(&fresh);
        assert_eq!(
            paper_and_mode(&driver, window),
            (PaperMode::Hearth, ViewMode::TwoPages)
        );
        assert_eq!(
            driver.viewer(window).current,
            0,
            "a fresh file starts at its first page"
        );

        // A remembered place, the file's own or its folder's, keeps its layout.
        let window = driver.open(&remembered);
        assert_eq!(
            paper_and_mode(&driver, window),
            (PaperMode::Hearth, ViewMode::Continuous)
        );
        let window = driver.open(&sibling);
        assert_eq!(
            paper_and_mode(&driver, window),
            (PaperMode::Hearth, ViewMode::Continuous)
        );

        let window = open_markdown(&mut driver, &notes);
        assert_eq!(markdown_paper(&driver, window), PaperMode::Hearth);

        // Back to today's defaults: the next fresh file opens as before.
        driver.send(Message::DefaultPaper(DefaultPaper::Original));
        driver.send(Message::PdfLayoutDefault(PdfLayout::OnePage));
        let other = pdf(&dir.path().join("Other/Fresh.pdf"));
        let window = driver.open(&other);
        assert_eq!(
            paper_and_mode(&driver, window),
            (PaperMode::Original, ViewMode::Continuous)
        );
    }
}
