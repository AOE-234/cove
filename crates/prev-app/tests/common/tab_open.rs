use super::*;
pub(crate) use prev_app::app::tab_open::*;
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::save_tests::Driver;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn open_one(driver: &mut Driver, path: &Path) {
        let task = driver.prev.open_paths(vec![path.to_path_buf()]);
        driver.add(task);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
    }

    #[test]
    fn mixed_files_share_the_current_window_in_request_order() {
        let (dir, pdf) = crate::app::save_tests::form_in_folder();
        let photo = dir.path().join("One.jpg");
        image::RgbImage::new(20, 20).save(&photo).unwrap();
        let notes = dir.path().join("Notes.md");
        std::fs::write(&notes, "# Notes").unwrap();
        let svg = dir.path().join("Map.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
        )
        .unwrap();
        for paths in [
            vec![&photo, &pdf],
            vec![&pdf, &photo],
            vec![&pdf, &photo, &notes],
            vec![&photo, &notes, &pdf, &svg],
        ] {
            let mut d = Driver::new();
            if paths.len() == 2 {
                for path in &paths {
                    open_one(&mut d, path);
                }
            } else {
                let task = d.prev.open_paths(paths.iter().copied().cloned().collect());
                d.add(task);
                assert!(d.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
            }
            let tabs: Vec<_> = paths
                .iter()
                .map(|p| d.prev.tab_showing(p).unwrap())
                .collect();
            assert_eq!(d.prev.windows.len(), 1);
            let window = d.prev.locate(tabs[0]).unwrap().0;
            assert_eq!(d.tabs(window), tabs);
            assert_eq!(
                d.prev.doc(window),
                if paths.len() == 2 { tabs[1] } else { tabs[0] }
            );
        }
    }

    #[test]
    fn plus_file_and_more_open_tabs_in_the_chosen_window_across_formats() {
        use prev::ui::reading::open_menu::{OpenRequest, OpenTarget};
        let (dir, exam) = crate::app::save_tests::form_in_folder();
        let (mut d, window) = Driver::new().with_file(&exam);
        d.send(Message::OpenInTabs(false));
        let notes = dir.path().join("Notes.md");
        let second = dir.path().join("Next.pdf");
        let photo = dir.path().join("Lab.png");
        std::fs::write(&notes, "# Notes").unwrap();
        std::fs::copy(&exam, &second).unwrap();
        ImageFixture::rgba(&photo, 48, 30, [255, 0, 0, 255]);
        let original = d.prev.doc(window);
        d.send(Message::Strip(
            window,
            tabs::StripMessage::OpenRecent(original, notes.clone()),
        ));
        assert!(d.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        let md = d.prev.doc(window);
        assert_eq!(d.prev.tab_showing(&notes), Some(md));
        d.send(Message::DialogFinished(
            OpenFrom::NewTab(window),
            md,
            Ok(vec![second.clone()]),
        ));
        assert!(d.run_until(Duration::from_secs(5), |d| {
            d.pdf(window).is_some_and(|p| p.viewer().is_some())
        }));
        let pdf = d.prev.doc(window);
        assert_eq!(d.prev.tab_showing(&second), Some(pdf));
        d.send_pdf(
            pdf,
            pdf_window::Message::OpenFileRequest(OpenRequest::Recent(
                OpenTarget::NewTab,
                photo.clone(),
            )),
        );
        assert!(d.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        assert_eq!(d.prev.tab_showing(&photo), Some(d.prev.doc(window)));
        assert_eq!(d.tabs(window).len(), 4);
        assert_eq!(d.prev.windows.len(), 1);
    }

    #[test]
    fn photo_drop_opens_non_image_files_in_the_same_window() {
        let (dir, pdf) = crate::app::save_tests::form_in_folder();
        let photo = dir.path().join("Exam.png");
        ImageFixture::rgba(&photo, 48, 30, [255; 4]);
        let (mut d, id) = Driver::new().with_file(&photo);
        let task = d.prev.drop_in(
            d.prev.doc(id),
            20.,
            100.,
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![pdf.clone()]),
            true,
        );
        d.add(task);
        assert!(d.run_until(Duration::from_secs(5), |d| {
            d.prev.tab_showing(&pdf).is_some()
        }));
        assert_eq!(d.tabs(id).len(), 2);
        assert_eq!(d.prev.windows.len(), 1);
    }

    #[test]
    fn recents_track_drops_and_opens_without_start_or_disk_rescan() {
        let files = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let [first_svg, second_svg] = ["First.svg", "Second.svg"].map(|name| {
            let p = files.path().join(name);
            std::fs::write(&p, br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="9"/></svg>"#).unwrap();
            p.canonicalize().unwrap()
        });
        let mut driver = Driver::new();
        open_one(&mut driver, &first_svg);
        let doc = driver.prev.tab_showing(&first_svg).unwrap();
        let _ = driver.prev.drop_in(
            doc,
            20.,
            100.,
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![second_svg.clone()]),
            true,
        );
        assert_eq!(
            driver.prev.recent_menu_entries(),
            [
                ("Second.svg".into(), second_svg),
                ("First.svg".into(), first_svg)
            ]
        );

        // Reader recents ignore transient temp files and stale disk scans
        let transient = crate::app::test_folder();
        let write = |p: PathBuf| {
            std::fs::write(&p, b"# Reading\n").unwrap();
            p.canonicalize().unwrap()
        };
        let (first, second, disposable) = (
            write(files.path().join("First.md")),
            write(files.path().join("Second.md")),
            write(transient.path().join("Drag.md")),
        );
        let mut driver = Driver::new();
        let paths = |d: &Driver| -> Vec<_> {
            d.prev
                .recent_menu_entries()
                .into_iter()
                .map(|(_, p)| p)
                .collect()
        };
        let pending = driver.prev.recent_reads;
        driver.prev.recent_slow = true;
        open_one(&mut driver, &first);
        assert!(!driver.prev.start_shown() && paths(&driver) == [first.clone()]);
        open_one(&mut driver, &second);
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        let _ = driver
            .prev
            .update(Message::RecentFilesRead(pending, Some(vec![])));
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        open_one(&mut driver, &first);
        open_one(&mut driver, &disposable);
        assert_eq!(paths(&driver), [first, second]);
    }

    #[test]
    fn folder_image_ordering_and_reopen_selection() {
        // Reopening a picture shows that picture, not its folder neighbour
        let dir = crate::app::test_folder();
        let (photo, drawing) = (
            dir.path().join("Red photo.png"),
            dir.path().join("Blue drawing.svg"),
        );
        ImageFixture::rgb(&photo, 8, 6, [220, 30, 30]);
        std::fs::write(&drawing, r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6"><rect width="8" height="6" fill="#1e50dc"/></svg>"##).unwrap();
        let [photo, drawing] = [photo, drawing].map(|p| std::fs::canonicalize(p).unwrap());
        let mut driver = Driver::new();
        open_one(&mut driver, &photo);
        assert!(driver.run_until(Duration::from_secs(5), |d| {
            d.prev
                .windows
                .keys()
                .next()
                .and_then(|&w| d.images(w))
                .is_some_and(|i| i.folder_browsing() && i.paths().count() == 2)
        }));
        for path in [&drawing, &photo, &drawing, &photo] {
            open_one(&mut driver, path);
            assert_eq!(driver.prev.windows.len(), 1);
            let win = *driver.prev.windows.keys().next().unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert_eq!(
                (
                    driver.prev.title(win),
                    driver.images(win).unwrap().current_path()
                ),
                (name, path.as_path())
            );
        }

        // Shown picture number matches folder sort order ("2 of 2")
        let dir = crate::app::test_folder();
        let (photo, first) = (
            dir.path().join("Red photo.png"),
            dir.path().join("Blue drawing.png"),
        );
        for p in [&photo, &first] {
            ImageFixture::rgb(p, 8, 6, [0, 0, 0]);
        }
        let mut driver = Driver::new();
        let task = driver.prev.open_paths(vec![photo]);
        driver.add(task);
        assert!(driver.run_until(Duration::from_secs(10), |d| {
            d.prev
                .windows
                .keys()
                .next()
                .and_then(|&id| d.images(id))
                .is_some_and(|i| i.folder_browsing() && i.shown_image().is_some())
        }));
        let win = *driver.prev.windows.keys().next().unwrap();
        let images = driver.images(win).unwrap();
        assert!(images.current_path().ends_with("Red photo.png"));
        let shown = images.shown_image().unwrap();
        assert_eq!((shown.index, shown.count), (1, 2));
        assert_eq!(
            images.index_at(shown.index),
            images.index_of(images.current_path())
        );
    }

    static RELEASE_SLOW: AtomicBool = AtomicBool::new(false);

    fn gated(path: &Path) -> std::io::Result<Option<FileKind>> {
        if path.ends_with("slow.pdf") {
            let started = std::time::Instant::now();
            while !RELEASE_SLOW.load(Ordering::Acquire)
                && started.elapsed() < Duration::from_secs(4)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        filetype::detect_path(path)
    }

    #[test]
    fn a_stalled_probe_does_not_stop_fast_files_or_ui_updates_and_tabs_keep_request_order() {
        let dir = crate::app::test_folder();
        let (slow, fast, later, alias) = (
            dir.path().join("slow.pdf"),
            dir.path().join("fast.pdf"),
            dir.path().join("later.pdf"),
            dir.path().join("alias.pdf"),
        );
        let pixel = prev_pdf::engine::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let pdf = prev_pdf::image_page_document(&pixel, prev_pdf::geometry::Size::new(200., 300.))
            .unwrap();
        for f in [&slow, &fast, &later] {
            std::fs::write(f, &pdf).unwrap();
        }
        std::os::unix::fs::symlink(&fast, &alias).unwrap();
        let [slow, fast, later] = [slow, fast, later].map(|p| std::fs::canonicalize(p).unwrap());
        let mut driver = Driver::new();
        let task = driver.prev.open_with_probe(
            vec![slow.clone(), fast.clone(), later.clone(), alias],
            OpenFrom::External,
            gated,
        );
        driver.add(task);
        assert!(driver.prev.windows.is_empty());
        driver.send(Message::OpenInTabs(false));
        assert!(!driver.prev.settings.open_in_tabs);
        assert!(driver.run_until(Duration::from_secs(3), |d| {
            d.prev.tab_showing(&fast).is_some() && d.prev.tab_showing(&later).is_some()
        }));
        assert!(driver.prev.tab_showing(&slow).is_none());
        let (fast_doc, later_doc) = (
            driver.prev.tab_showing(&fast).unwrap(),
            driver.prev.tab_showing(&later).unwrap(),
        );
        let (window, _) = driver.prev.locate(fast_doc).unwrap();
        assert_eq!(driver.prev.active(window), Some(fast_doc));
        RELEASE_SLOW.store(true, Ordering::Release);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        let slow_doc = driver.prev.tab_showing(&slow).unwrap();
        assert_eq!(
            (driver.prev.windows.len(), driver.tabs(window)),
            (1, vec![slow_doc, fast_doc, later_doc])
        );
        assert_eq!(driver.prev.active(window), Some(fast_doc));
    }

    const LIMIT: Duration = Duration::from_secs(30);

    /// Keeps files named "Slow" unread while their folder holds "wait".
    fn waiting(path: &Path) -> std::io::Result<Option<FileKind>> {
        let started = std::time::Instant::now();
        let slow = path.file_name().unwrap().to_string_lossy().contains("Slow");
        while slow && path.with_file_name("wait").exists() && started.elapsed() < LIMIT {
            // waits: a pause between two looks at the folder.
            std::thread::sleep(Duration::from_millis(5));
        }
        filetype::detect_path(path)
    }

    #[test]
    fn a_photo_that_arrives_after_another_went_to_the_trash_joins_the_filmstrip() {
        for trashed in [0, 1] {
            let dir = crate::app::test_folder();
            let photos = ["One.png", "Two.png", "Three Slow.png"].map(|name| {
                let path = dir.path().join(name);
                ImageFixture::rgb(&path, 8, 6, [90, 50, 70]);
                path.canonicalize().unwrap()
            });
            let wait = photos[0].with_file_name("wait");
            std::fs::write(&wait, "").unwrap();
            let mut d = Driver::new();
            let open = d
                .prev
                .open_with_probe(photos.to_vec(), OpenFrom::External, waiting);
            d.add(open);
            let both = |d: &Driver| {
                let id = *d.prev.windows.keys().next()?;
                (d.images(id)?.paths().count() == 2).then_some(id)
            };
            assert!(d.run_until(LIMIT, |d| both(d).is_some()));
            let id = both(&d).unwrap();
            let doc = d.prev.doc(id);
            let gone = &photos[trashed];
            let index = d.images(id).unwrap().index_of(gone).unwrap();
            d.send_image(doc, image_window::Message::Select(index));
            assert!(d.run_until(LIMIT, |d| d.images(id).unwrap().is_current_ready()));
            let started = std::time::Instant::now();
            while gone.exists() {
                assert!(started.elapsed() < LIMIT, "never reached the test Trash");
                // waits: a pause between two tries.
                d.run_for(Duration::from_millis(20));
                d.send_image(doc, image_window::Message::TrashCurrent);
            }

            std::fs::remove_file(&wait).unwrap();
            assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
            let left = [&photos[1 - trashed], &photos[2]];
            assert_eq!(d.images(id).unwrap().paths().collect::<Vec<_>>(), left);
            let index = d.images(id).unwrap().index_of(left[1]).unwrap();
            d.send_image(doc, image_window::Message::Select(index));
            assert!(d.run_until(LIMIT, |d| {
                let images = d.images(id).unwrap();
                images.current_path() == left[1] && images.shown_image().is_some()
            }));
        }
    }

    mod several {
        //! Two or more recent files picked on Start open together.
        use super::*;
        use prev_store::settings::OpenSeveral;

        fn pdfs(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
            let pixel = prev_pdf::engine::Bitmap {
                width: 1,
                height: 1,
                pixels: vec![255; 4],
            };
            let pdf =
                prev_pdf::image_page_document(&pixel, prev_pdf::geometry::Size::new(200., 300.))
                    .unwrap();
            names
                .iter()
                .map(|name| {
                    let path = dir.join(name);
                    std::fs::write(&path, &pdf).unwrap();
                    path.canonicalize().unwrap()
                })
                .collect()
        }

        /// A Start window listing `recent`, with `picked` ⌘-clicked.
        fn start_with(driver: &mut Driver, recent: &[PathBuf], picked: &[&PathBuf]) -> window::Id {
            let id = window::Id::unique();
            let tab = driver.prev.new_tab(Content::Start(start::Start::default()));
            driver
                .prev
                .windows
                .insert(id, Window::new(tab, Size::new(1100.0, 760.0)));
            driver.prev.recent_files = recent
                .iter()
                .map(|path| start::RecentFile::at(path.clone()))
                .collect();
            for path in picked {
                driver.send(Message::StartPick(id, (*path).clone(), start::Pick::Toggle));
            }
            id
        }

        fn settle(driver: &mut Driver) {
            assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
            // And the window commands the last files queued, Start's close.
            driver.run_for(Duration::from_millis(40));
        }

        /// The tabs showing `path`, in every window.
        fn showing(driver: &Driver, path: &Path) -> Vec<(window::Id, DocId)> {
            driver
                .prev
                .windows
                .iter()
                .flat_map(|(id, window)| window.tabs.iter().map(move |tab| (*id, tab)))
                .filter(|(_, tab)| matches!(&tab.content, Content::Document(d) if d.path == path))
                .map(|(id, tab)| (id, tab.id))
                .collect()
        }

        #[test]
        fn start_and_plus_use_the_intended_document_window_across_formats() {
            let (dir, pdf) = crate::app::save_tests::form_in_folder();
            let (mut d, first) = Driver::new().with_file(&pdf);
            let other = dir.path().join("Other.md");
            std::fs::write(&other, "# Other").unwrap();
            let open = d.prev.open_from(vec![other.clone()], OpenFrom::NewWindow);
            d.add(open);
            settle(&mut d);
            let second = showing(&d, &other)[0].0;
            assert_ne!(first, second);
            d.send(Message::WindowFocused(first));
            let photo = dir.path().join("Table.jpg");
            image::RgbImage::new(20, 20).save(&photo).unwrap();
            let start = start_with(&mut d, std::slice::from_ref(&photo), &[]);
            d.send(Message::WindowFocused(start));
            d.send(Message::StartOpen(start, photo.clone()));
            settle(&mut d);
            assert_eq!(showing(&d, &photo)[0].0, first);

            let notes = dir.path().join("Notes.md");
            std::fs::write(&notes, "# Notes").unwrap();
            let next = pdfs(dir.path(), &["Next.pdf"]).remove(0);
            let open = d
                .prev
                .open_from(vec![notes.clone(), next.clone()], OpenFrom::NewTab(second));
            d.add(open);
            settle(&mut d);
            assert_eq!(showing(&d, &notes)[0].0, second);
            assert_eq!(showing(&d, &next)[0].0, second);
            assert_eq!(d.prev.windows.len(), 2);
        }

        #[test]
        fn two_picked_pdfs_open_once_each_in_tabs_split_view_or_separate_windows() {
            let dir = crate::app::test_folder();
            let files = pdfs(dir.path(), &["Quiz A.pdf", "Quiz B.pdf", "Quiz C.pdf"]);
            let (a, b) = (&files[0], &files[1]);
            for how in [
                OpenSeveral::Tabs,
                OpenSeveral::SplitView,
                OpenSeveral::SeparateWindows,
            ] {
                let mut driver = Driver::new();
                let start = start_with(&mut driver, &files, &[a, b]);
                driver.send(Message::StartOpenSeveral(start, Some(how)));
                settle(&mut driver);
                let (shown_a, shown_b) = (showing(&driver, a), showing(&driver, b));
                assert_eq!(
                    (shown_a.len(), shown_b.len()),
                    (1, 1),
                    "{how:?}: each opens once"
                );
                assert!(
                    showing(&driver, &files[2]).is_empty(),
                    "{how:?}: C was not picked"
                );
                assert!(
                    !driver.prev.windows.contains_key(&start),
                    "{how:?}: Start closed"
                );
                let [(window_a, doc_a), (window_b, doc_b)] = [shown_a[0], shown_b[0]];
                match how {
                    OpenSeveral::Tabs | OpenSeveral::SplitView => {
                        assert_eq!(window_a, window_b, "{how:?}: one window");
                        assert_eq!(driver.prev.windows.len(), 1);
                        assert_eq!(driver.tabs(window_a), vec![doc_a, doc_b], "list order");
                        let pair = driver.prev.windows[&window_a].pair();
                        if how == OpenSeveral::SplitView {
                            let pair = pair.expect("side by side");
                            assert_eq!(pair.other(doc_a), Some(doc_b));
                            assert_eq!(driver.prev.active(window_a), Some(doc_a));
                        } else {
                            assert!(pair.is_none(), "tabs are not split");
                        }
                    }
                    OpenSeveral::SeparateWindows => {
                        assert_ne!(window_a, window_b);
                        assert_eq!(driver.prev.windows.len(), 2);
                        assert_eq!(driver.tabs(window_a), vec![doc_a]);
                        assert_eq!(driver.tabs(window_b), vec![doc_b]);
                    }
                }
            }
        }

        #[test]
        fn return_and_the_button_use_the_saved_way_which_starts_as_tabs() {
            assert_eq!(Settings::default().open_several, OpenSeveral::Tabs);
            let dir = crate::app::test_folder();
            let files = pdfs(dir.path(), &["One.pdf", "Two.pdf"]);
            for (saved, enter) in [
                (None, true),
                (Some(OpenSeveral::SeparateWindows), true),
                (Some(OpenSeveral::SplitView), false),
            ] {
                let mut driver = Driver::new();
                if let Some(saved) = saved {
                    driver.send(Message::OpenSeveralDefault(saved));
                    assert_eq!(driver.prev.settings.open_several, saved);
                }
                let start = start_with(&mut driver, &files, &[&files[0], &files[1]]);
                driver.send(if enter {
                    Message::Key(
                        start,
                        Key::Named(keyboard::key::Named::Enter),
                        Modifiers::empty(),
                    )
                } else {
                    Message::StartOpenSeveral(start, None)
                });
                settle(&mut driver);
                let windows: Vec<_> = files.iter().map(|f| showing(&driver, f)).collect();
                assert!(windows.iter().all(|shown| shown.len() == 1), "{saved:?}");
                let (first, second) = (windows[0][0], windows[1][0]);
                match saved.unwrap_or_default() {
                    OpenSeveral::SeparateWindows => assert_ne!(first.0, second.0),
                    OpenSeveral::SplitView => {
                        assert_eq!(first.0, second.0);
                        assert!(driver.prev.windows[&first.0].pair().is_some());
                    }
                    OpenSeveral::Tabs => {
                        assert_eq!(first.0, second.0);
                        assert!(driver.prev.windows[&first.0].pair().is_none());
                    }
                }
            }
        }

        /// Asks a Start page for a slow file; gives the page and the file.
        fn ask(driver: &mut Driver, dir: &Path) -> (window::Id, PathBuf) {
            let slow = pdfs(dir, &["Slow.pdf"]).remove(0);
            std::fs::write(slow.with_file_name("wait"), "").unwrap();
            let start = start_with(driver, std::slice::from_ref(&slow), &[]);
            let from = OpenFrom::Start(start);
            let open = driver
                .prev
                .open_with_probe(vec![slow.clone()], from, waiting);
            driver.add(open);
            (start, slow)
        }

        #[test]
        fn a_tab_dropped_on_start_while_it_opens_a_slow_file_stays_open() {
            use crate::app::tab_move::Destination;
            for others in [0, 1] {
                let dir = crate::app::test_folder();
                let files = pdfs(dir.path(), &["Moved.pdf", "Other.pdf"]);
                let mut driver = Driver::new();
                for file in &files[..=others] {
                    let open = driver
                        .prev
                        .open_from(vec![file.clone()], OpenFrom::NewWindow);
                    driver.add(open);
                    settle(&mut driver);
                }
                let (start, slow) = ask(&mut driver, dir.path());
                let [(from, doc)] = showing(&driver, &files[0])[..] else {
                    panic!("one tab")
                };
                let drop = driver.prev.move_tab(doc, Destination::Window(start, None));
                driver.add(drop);
                assert!(driver.run_until(LIMIT, |d| d.closed.contains(&from)));
                assert_eq!(driver.tabs(start), [doc]);

                std::fs::remove_file(slow.with_file_name("wait")).unwrap();
                settle(&mut driver);
                assert!(!driver.closed.contains(&start), "{others}: closed");
                assert_eq!(showing(&driver, &files[0]), [(start, doc)]);
                assert_eq!(showing(&driver, &slow).len(), 1);
                assert!(!driver.exited);
            }
        }

        #[test]
        fn a_start_page_with_a_combine_list_over_it_stays_when_a_file_opens() {
            use prev_app::app::combine_ui::CombineDialog;
            for combining in [true, false] {
                for external in [true, false] {
                    let dir = crate::app::test_folder();
                    let mut driver = Driver::new();
                    let (start, slow) = ask(&mut driver, dir.path());
                    driver.prev.combine_dialog = combining.then(|| CombineDialog {
                        window: Some(start),
                        ..CombineDialog::default()
                    });
                    if external {
                        let file = pdfs(dir.path(), &["Finder.pdf"]).remove(0);
                        let open = driver.prev.open_paths(vec![file.clone()]);
                        driver.add(open);
                        assert!(driver.run_until(LIMIT, |d| !showing(d, &file).is_empty()));
                        // waits: proves that Start stays under a list, as in `settle`.
                        driver.run_for(Duration::from_millis(40));
                    } else {
                        std::fs::remove_file(slow.with_file_name("wait")).unwrap();
                        settle(&mut driver);
                    }
                    let kept = driver.prev.windows.contains_key(&start);
                    assert_eq!(kept, combining, "external {external}");
                    assert_eq!(driver.prev.combine_dialog.is_some(), combining);
                    let _ = std::fs::remove_file(slow.with_file_name("wait"));
                }
            }
        }

        #[test]
        fn a_missing_file_of_three_is_named_and_skipped_and_nothing_opens_twice() {
            let dir = crate::app::test_folder();
            let files = pdfs(dir.path(), &["Lab 1.pdf", "Lab 2.pdf", "Lab 3.pdf"]);
            for how in [OpenSeveral::Tabs, OpenSeveral::SeparateWindows] {
                let mut driver = Driver::new();
                // Lab 1 is already open: it is brought forward, not opened again.
                let open = driver.prev.open_paths(vec![files[0].clone()]);
                driver.add(open);
                settle(&mut driver);
                let start = start_with(&mut driver, &files, &[&files[0], &files[1], &files[2]]);
                let gone = dir.path().join(format!("gone-{how:?}.pdf"));
                std::fs::rename(&files[1], &gone).unwrap();
                driver.send(Message::StartOpenSeveral(start, Some(how)));
                settle(&mut driver);
                assert_eq!(showing(&driver, &files[0]).len(), 1, "{how:?}: once");
                assert!(showing(&driver, &files[1]).is_empty(), "{how:?}: skipped");
                let shown = showing(&driver, &files[2]);
                assert_eq!(shown.len(), 1, "{how:?}: Lab 3 opened");
                let notices: Vec<_> = driver
                    .prev
                    .windows
                    .values()
                    .flat_map(|window| &window.tabs)
                    .filter_map(|tab| tab.notice.clone())
                    .collect();
                assert_eq!(notices.len(), 1, "{how:?}: {notices:?}");
                assert!(notices[0].contains("Lab 2.pdf"), "{notices:?}");
                assert!(!notices[0].contains("Lab 3.pdf") && !notices[0].contains("Lab 1.pdf"));
                std::fs::rename(&gone, &files[1]).unwrap();
            }
            // With every file gone, Start stays and names them.
            let mut driver = Driver::new();
            let start = start_with(&mut driver, &files, &[&files[0], &files[1]]);
            let moved: Vec<_> = files[..2]
                .iter()
                .map(|file| {
                    let to = file.with_extension("moved");
                    std::fs::rename(file, &to).unwrap();
                    to
                })
                .collect();
            driver.send(Message::StartOpenSeveral(start, None));
            settle(&mut driver);
            let notice = driver.prev.windows[&start]
                .active_tab()
                .notice
                .clone()
                .unwrap();
            assert!(
                notice.contains("Lab 1.pdf") && notice.contains("Lab 2.pdf"),
                "{notice}"
            );
            assert_eq!(driver.prev.windows.len(), 1);
            for (file, to) in files.iter().zip(moved) {
                std::fs::rename(to, file).unwrap();
            }
        }

        #[test]
        fn split_view_takes_exactly_two_files_and_a_third_opens_them_in_tabs() {
            let dir = crate::app::test_folder();
            let files = pdfs(dir.path(), &["P1.pdf", "P2.pdf", "P3.pdf"]);
            let mut driver = Driver::new();
            let start = start_with(&mut driver, &files, &[&files[0], &files[1], &files[2]]);
            driver.send(Message::StartOpenSeveral(
                start,
                Some(OpenSeveral::SplitView),
            ));
            settle(&mut driver);
            assert!(driver.run_until(Duration::from_secs(30), |d| d.prev.windows.len() == 1));
            let window = driver.prev.windows.values().next().unwrap();
            assert_eq!(window.tabs.len(), 3);
            assert!(window.pair().is_none());
        }

        #[test]
        fn a_pdf_and_a_photo_open_side_by_side_as_a_chosen_split_file_does() {
            let dir = crate::app::test_folder();
            let pdf = pdfs(dir.path(), &["Essay.pdf"]).remove(0);
            let photo = dir.path().join("Diagram.png");
            image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 80, 60, 255]))
                .save(&photo)
                .unwrap();
            let photo = photo.canonicalize().unwrap();
            let files = vec![pdf.clone(), photo.clone()];
            let mut driver = Driver::new();
            let start = start_with(&mut driver, &files, &[&files[0], &files[1]]);
            driver.send(Message::StartOpenSeveral(
                start,
                Some(OpenSeveral::SplitView),
            ));
            settle(&mut driver);
            let (shown_pdf, shown_photo) = (showing(&driver, &pdf), showing(&driver, &photo));
            assert_eq!((shown_pdf.len(), shown_photo.len()), (1, 1));
            let window = shown_pdf[0].0;
            assert_eq!(shown_photo[0].0, window, "both in one window");
            let pair = driver.prev.windows[&window].pair().expect("side by side");
            assert_eq!(pair.other(shown_pdf[0].1), Some(shown_photo[0].1));
        }

        #[test]
        fn return_in_the_search_box_opens_every_picked_file() {
            let dir = crate::app::test_folder();
            let files = pdfs(dir.path(), &["R1.pdf", "R2.pdf", "R3.pdf"]);
            let mut driver = Driver::new();
            let start = start_with(&mut driver, &files, &[&files[0], &files[1]]);
            // The search box sends Return with the highlighted file only.
            let target = start::Target::new(&driver.prev.recent_files[0], None);
            driver.send(Message::StartOpenSelected(
                start,
                String::new(),
                prev_app::app::start::Kind::All,
                target,
            ));
            settle(&mut driver);
            for file in &files[..2] {
                assert_eq!(showing(&driver, file).len(), 1, "{file:?} opens once");
            }
            assert!(showing(&driver, &files[2]).is_empty(), "R3 was not picked");
        }

        #[test]
        fn two_photos_sharing_one_tab_never_pair_with_themselves() {
            let dir = crate::app::test_folder();
            let photos: Vec<_> = ["One.png", "Two.png"]
                .iter()
                .map(|name| {
                    let path = dir.path().join(name);
                    image::RgbaImage::from_pixel(4, 4, image::Rgba([90, 120, 200, 255]))
                        .save(&path)
                        .unwrap();
                    path.canonicalize().unwrap()
                })
                .collect();
            let mut driver = Driver::new();
            let start = start_with(&mut driver, &photos, &[&photos[0], &photos[1]]);
            driver.send(Message::StartOpenSeveral(start, Some(OpenSeveral::Tabs)));
            settle(&mut driver);
            let tabs: usize = driver.prev.windows.values().map(|w| w.tabs.len()).sum();
            assert_eq!(tabs, 1, "both photos share one photo tab");
            let again = start_with(&mut driver, &photos, &[&photos[0], &photos[1]]);
            driver.send(Message::StartOpenSeveral(
                again,
                Some(OpenSeveral::SplitView),
            ));
            settle(&mut driver);
            for window in driver.prev.windows.values() {
                if let Some(pair) = window.pair() {
                    for tab in &window.tabs {
                        assert_ne!(pair.other(tab.id), Some(tab.id), "a tab faces itself");
                    }
                }
            }
        }
    }
}
