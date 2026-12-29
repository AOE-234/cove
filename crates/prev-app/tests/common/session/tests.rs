use super::*;
use crate::app::save_tests::{
    Driver, field_on_disk, fill, form_in_folder, form_pdf, protect_pdf, replace_on_disk,
};
use crate::app::session_tests::{paths, reopen, three_tabs};
use crate::app::tab_open::OpenFrom;
use prev::pdf::viewer::{PdfMessage, Zoom};
use std::fs;
use std::time::Duration;

mod safety;

const LIMIT: Duration = Duration::from_secs(8);

fn enable(d: &mut Driver, dir: &Path) -> PathBuf {
    let path = dir.join("session.toml");
    d.prev.session.store = saved::Store::new(Some(path.clone()));
    assert!(!d.prev.session.enabled());
    d.send(Message::RestoreSession(true));
    assert!(d.prev.session.enabled() && d.prev.session.error.is_none());
    path
}

fn quit(d: &mut Driver, window: window::Id) {
    d.send(Message::Perform(window, Action::Quit));
    assert!(d.run_until(LIMIT, |d| d.exited));
}

fn launch(path: &Path, explicit: Vec<PathBuf>) -> Driver {
    let mut d = Driver::new();
    let open = d.prev.open_at_launch(explicit, Some(path.to_owned()));
    d.add(open);
    d
}

fn loaded(d: &mut Driver) {
    assert!(d.run_until(LIMIT, |d| {
        !d.prev.session.checking()
            && !d.prev.windows.is_empty()
            && d.prev.open_batches.is_empty()
            && d.prev.session.opening.is_empty()
    }));
}

/// The window showing `path`. A restored photo tab shows its file only once
/// the image has opened, which `loaded` does not wait for.
fn owner(d: &mut Driver, path: &Path) -> window::Id {
    let located = |d: &Driver| d.prev.tab_showing(path).and_then(|doc| d.prev.locate(doc));
    assert!(
        d.run_until(LIMIT, |d| located(d).is_some()),
        "no tab shows {path:?}"
    );
    located(d).unwrap().0
}

fn select(d: &mut Driver, path: &Path) {
    let id = owner(d, path);
    let doc = d.prev.tab_showing(path).unwrap();
    d.send(Message::Strip(id, tabs::StripMessage::Select(doc)));
    loaded(d);
    assert_eq!(d.prev.doc(id), doc);
}

#[test]
fn clean_quit_restores_both_groups_order_focus_geometry_and_each_pdf_place_lazily() {
    let (dir, mut d, first, files) = three_tabs();
    let store = enable(&mut d, dir.path());
    let fourth = files[0].with_file_name("other group.pdf");
    fs::write(&fourth, form_pdf()).unwrap();
    let second = d.open(&fourth);
    d.send(Message::WindowFocused(second));
    d.send(Message::WindowFocused(first));
    d.send(Message::Resized(first, Size::new(970., 745.)));
    d.send(Message::Moved(first, Some(iced::Point::new(64., 80.))));
    use prev::pdf::layout::ViewMode;
    let modes = [
        ViewMode::Continuous,
        ViewMode::SinglePage,
        ViewMode::TwoPages,
    ];
    let mut places = Vec::new();
    for (i, path) in files.iter().enumerate() {
        select(&mut d, path);
        let doc = d.prev.doc(first);
        d.send(Message::Pdf(
            doc,
            pdf_window::Message::ModeSelected(pdf_window::ModeChoice(modes[i])),
        ));
        for action in [
            PdfMessage::ViewChanged(prev::pdf::layout::Area {
                width: 640.,
                height: 480.,
                ..Default::default()
            }),
            PdfMessage::Zoom(Zoom::To(1.35 + 0.25 * i as f32)),
            PdfMessage::ScrollBy {
                dx: 11.,
                dy: 53.25 + 25.0 * i as f32,
            },
        ] {
            d.send_viewer(doc, action);
        }
        let pdf = d.pdf(first).unwrap();
        places.push((pdf.session_place().unwrap(), pdf.viewer().unwrap().view));
    }
    select(&mut d, &files[1]);
    d.edit(first, fill(&files[1], "A private grade"));
    assert!(!fs::read_to_string(&store).unwrap().contains("middle.pdf"));
    quit(&mut d, first);
    assert_eq!(field_on_disk(&files[1], "name").value, "A private grade");
    let record = fs::read_to_string(&store).unwrap();
    assert!(record.contains("middle.pdf") && !record.contains("A private grade"));
    let bytes = fs::read(&files[1]).unwrap();
    drop(d);

    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    assert_eq!(d.prev.windows.len(), 2);
    let (first, second) = (owner(&mut d, &files[1]), owner(&mut d, &fourth));
    assert_ne!(first, second);
    assert_eq!(
        (paths(&d, first), paths(&d, second)),
        (files.to_vec(), vec![fourth])
    );
    assert_eq!(d.prev.title(first), "middle.pdf");
    assert!(d.prev.windows[&first].focus_on_open && !d.prev.windows[&second].focus_on_open);
    assert_eq!(d.prev.windows[&first].size, Size::new(970., 745.));
    assert_eq!(d.prev.session.sleeping.len(), 2);
    assert!(!fs::read_to_string(&store).unwrap().contains("middle.pdf"));
    for i in [1, 0, 2] {
        select(&mut d, &files[i]);
        let doc = d.prev.doc(first);
        let (place, before) = places[i];
        assert!(before.x > 0. && before.y > 0., "{before:?}");
        assert_eq!(d.pdf(first).unwrap().session_place(), Some(place));
        d.send_viewer(
            doc,
            PdfMessage::ViewChanged(prev::pdf::layout::Area {
                x: 0.,
                y: 0.,
                ..before
            }),
        );
        let viewer = d.viewer(first);
        assert_eq!(viewer.mode, modes[i]);
        assert_eq!(viewer.layout.zoom, place.zoom);
        assert!(
            (viewer.view.x - before.x).abs() < 0.001 && (viewer.view.y - before.y).abs() < 0.001
        );
        assert_eq!(d.prev.save_state(doc), SaveState::Saved);
    }
    assert!(d.prev.session.sleeping.is_empty() && fs::read(&files[1]).unwrap() == bytes);
}

#[test]
fn mixed_window_restores_tab_order_selection_and_grade() {
    let dir = tempfile::tempdir().unwrap();
    let (notes, exam) = (dir.path().join("Notes.md"), dir.path().join("Exam.pdf"));
    fs::write(&notes, "# Notes\n").unwrap();
    fs::write(&exam, form_pdf()).unwrap();
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    let task = d.prev.open_document(notes.clone());
    d.add(task);
    loaded(&mut d);
    let window = owner(&mut d, &notes);
    let task = d
        .prev
        .open_from(vec![exam.clone()], OpenFrom::Strip(window));
    d.add(task);
    loaded(&mut d);
    assert_eq!(owner(&mut d, &exam), window);
    assert!(d.run_until(LIMIT, |d| {
        d.pdf(window).is_some_and(|pdf| pdf.viewer().is_some())
    }));
    let photo = dir.path().join("Lab.png");
    ImageFixture::rgba(&photo, 48, 30, [255, 0, 0, 255]);
    let task = d
        .prev
        .open_from(vec![photo.clone()], OpenFrom::NewTab(window));
    d.add(task);
    loaded(&mut d);
    assert_eq!(owner(&mut d, &photo), window);
    assert!(d.run_until(
        LIMIT,
        |d| d.images(window).is_some_and(|i| i.shown_image().is_some())
            && d.prev.session.photos.is_empty()
    ));
    select(&mut d, &exam);
    d.edit(window, fill(&exam, "97"));
    quit(&mut d, window);
    assert_eq!(field_on_disk(&exam, "name").value, "97");
    drop(d);

    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    assert_eq!(d.prev.windows.len(), 1);
    let window = owner(&mut d, &exam);
    assert_eq!(
        paths(&d, window),
        [notes.clone(), exam.clone(), photo.clone()]
    );
    assert_eq!(d.prev.title(window), "Exam.pdf");
    select(&mut d, &photo);
    assert!(d.run_until(LIMIT, |d| {
        d.images(window).is_some_and(|i| i.shown_image().is_some())
    }));
    select(&mut d, &notes);
    assert_eq!(d.prev.title(window), "Notes.md");
    assert_eq!(field_on_disk(&exam, "name").value, "97");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "# Notes\n");
}

#[test]
fn cli_and_finder_requests_override_startup_and_cancel_late_restore_results() {
    for finder in [false, true] {
        let (dir, mut d, first, files) = three_tabs();
        let path = enable(&mut d, dir.path());
        quit(&mut d, first);
        let explicit = files[0].with_file_name("explicit.pdf");
        fs::write(&explicit, form_pdf()).unwrap();
        let mut d = launch(
            &path,
            if finder {
                vec![]
            } else {
                vec![explicit.clone()]
            },
        );
        if finder {
            assert!(d.prev.session.checking());
            let old = d.prev.session.ticket;
            d.send(Message::External(External::OpenPaths(vec![
                explicit.clone(),
            ])));
            d.send(Message::SessionChecked(old, vec![Some(FileKind::Pdf); 3]));
        }
        assert!(!d.prev.session.checking());
        assert!(d.run_until(LIMIT, |d| {
            d.prev.open_batches.is_empty() && d.prev.tab_showing(&explicit).is_some()
        }));
        assert_eq!((d.prev.windows.len(), d.prev.all_docs().len()), (1, 1));
        let window = owner(&mut d, &explicit);
        assert_eq!(paths(&d, window), [explicit]);
        assert!(!fs::read_to_string(path).unwrap().contains("middle.pdf"));
    }
}

#[test]
fn failure_cancel_and_dock_quit_session_safety() {
    let (dir, mut d, first, files) = three_tabs();
    let path = enable(&mut d, dir.path());
    let before = fs::read(&path).unwrap();
    let doc = d.prev.doc(first);
    d.edit(first, fill(&files[1], "Still unsaved"));
    d.prev.pdf_mut(doc).unwrap().mark_save_failed_for_rename();
    d.send(Message::Perform(first, Action::CloseWindow));
    assert!(d.prev.tab(doc).is_some() && !d.prev.can_reopen_closed());
    d.unsaved_choice(doc, pdf_window::UnsavedChoice::Cancel);
    d.send(Message::External(External::SystemQuitRequested));
    assert_eq!(d.prev.system_quit_replies, [false]);
    assert!(!d.prev.can_reopen_closed() && fs::read(&path).unwrap() == before);
    assert_eq!(field_on_disk(&files[1], "name").value, "");

    let (dir, path) = form_in_folder();
    let (mut d, window) = Driver::new().with_file(&path);
    let store = enable(&mut d, dir.path());
    d.edit(window, fill(&path, "Only in the form"));
    d.send(Message::External(External::SystemQuitRequested));
    assert!(d.run_until(LIMIT, |d| !d.prev.system_quit_replies.is_empty()));
    assert_eq!(d.prev.system_quit_replies, [true]);
    assert_eq!(field_on_disk(&path, "name").value, "Only in the form");
    assert!(
        !fs::read_to_string(&store)
            .unwrap()
            .contains("Only in the form")
    );
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &path);
    assert!(d.pdf(window).unwrap().viewer().is_some());
}

#[test]
fn clear_and_disable_cancel_pending_reopens_and_launch_restores() {
    for clear in [false, true] {
        let (dir, mut d, window, files) = three_tabs();
        let store = enable(&mut d, dir.path());
        d.send(Message::Perform(window, Action::CloseWindow));
        assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&files[1]).is_none()));
        assert!(d.prev.menu_state().enabled_for("reopen-closed-tab"));
        d.send(Message::External(External::Menu(Action::ReopenClosedTab)));
        assert!(!d.prev.menu_state().enabled_for("reopen-closed-tab"));
        let ticket = d.prev.session.ticket;
        d.send(if clear {
            Message::External(External::RecentsCleared)
        } else {
            Message::RestoreSession(false)
        });
        d.send(Message::SessionChecked(ticket, vec![Some(FileKind::Pdf)]));
        assert!(d.prev.tab_showing(&files[1]).is_none() && d.prev.session.enabled() == clear);
        quit(&mut d, window);
        assert!(!fs::read_to_string(&store).unwrap().contains(".pdf"));
        let mut restarted = launch(&store, vec![]);
        loaded(&mut restarted);
        assert_eq!(restarted.prev.start_windows().len(), 1);
        assert!(!restarted.prev.can_reopen_closed());
    }

    let (dir, mut d, window, _) = three_tabs();
    let store = enable(&mut d, dir.path());
    quit(&mut d, window);
    let mut d = launch(&store, vec![]);
    let ticket = d.prev.session.ticket;
    assert!(d.prev.session.checking());
    d.send(Message::External(External::RecentsCleared));
    d.send(Message::SessionChecked(
        ticket,
        vec![Some(FileKind::Pdf); 3],
    ));
    assert!(
        !d.prev.session.checking()
            && d.prev.start_windows().len() == 1
            && d.prev.windows.len() == 1
            && !fs::read_to_string(&store).unwrap().contains(".pdf")
    );
}

#[test]
fn closing_and_reopening_windows_and_tabs_respects_availability_and_duplicates() {
    let (_dir, mut d, first, files) = three_tabs();
    let fourth = files[0].with_file_name("survivor.pdf");
    fs::write(&fourth, form_pdf()).unwrap();
    let second = d.open(&fourth);
    d.send(Message::CloseRequested(first));
    assert!(!d.prev.can_reopen_closed());
    assert!(d.run_until(LIMIT, |d| d.closed.contains(&first)));
    d.send(Message::WindowFocused(second));
    d.send(reopen(second));
    loaded(&mut d);
    let reopened = owner(&mut d, &files[1]);
    assert!(first != reopened && second != reopened);
    assert_eq!(
        (paths(&d, reopened), d.prev.title(reopened)),
        (files.to_vec(), "middle.pdf".into())
    );
    d.send(Message::Perform(reopened, Action::CloseWindow));
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&files[1]).is_none()));
    let elsewhere = d.open(&files[1]);
    d.send(reopen(second));
    loaded(&mut d);
    assert_eq!(
        (
            owner(&mut d, &files[1]),
            d.prev.windows.len(),
            d.prev.all_docs().len()
        ),
        (elsewhere, 3, 4)
    );

    let (_dir, mut d, window, files) = three_tabs();
    for i in [1, 2] {
        select(&mut d, &files[i]);
        d.send(Message::Perform(window, Action::CloseWindow));
        assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&files[i]).is_none()));
    }
    fs::rename(&files[2], files[2].with_file_name("moved.pdf")).unwrap();
    d.send(reopen(window));
    d.send(reopen(window));
    loaded(&mut d);
    assert_eq!(paths(&d, window), [files[0].clone()]);
    assert!(d.prev.windows[&window].active_tab().notice.is_some() && d.prev.can_reopen_closed());
    d.send(reopen(window));
    loaded(&mut d);
    assert_eq!(
        (
            paths(&d, window),
            d.prev.title(window),
            d.prev.can_reopen_closed()
        ),
        (files[..2].to_vec(), "middle.pdf".into(), false)
    );
}

#[test]
fn markdown_and_a_filmstrip_restore_their_individual_views_and_selected_picture() {
    let dir = crate::app::test_folder();
    let root = dir.path().canonicalize().unwrap();
    let (md, png, svg) = (
        root.join("reader.md"),
        root.join("red.png"),
        root.join("blue.svg"),
    );
    fs::write(
        &md,
        format!("# Title\n{}", "Private source.\n\n".repeat(100)),
    )
    .unwrap();
    ImageFixture::rgba(&png, 48, 30, [255, 0, 0, 255]);
    fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="880" height="640"><rect width="880" height="640" fill="blue"/></svg>"#).unwrap();
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    // New Window keeps the pictures together in a filmstrip. Default mixed
    // opens now give each document its own tab.
    let open = d.prev.open_from(
        vec![md.clone(), png.clone(), svg.clone()],
        OpenFrom::NewWindow,
    );
    d.add(open);
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && d.prev.session.photos.is_empty()
        && d.prev.all_docs().len() == 2
        && d.prev.windows.values().flat_map(|w| &w.tabs).all(|t| {
            d.prev.snapshot_tab(t).is_some_and(|s| match s.view {
                View::Markdown { .. } => true,
                View::Photos { .. } => s.files.len() == 2,
                _ => false,
            })
        })));
    assert_eq!(d.prev.windows.len(), 1);
    let window = owner(&mut d, &md);
    let doc = d.prev.tab_showing(&md).unwrap();
    let reader = d.prev.markdown_mut(doc).unwrap();
    reader.set_reading_preferences(21, true);
    reader.restore_outline(true);
    reader.scrolled_to(350.5);
    select(&mut d, &png);
    let photos = d.prev.doc(window);
    d.send(Message::Image(photos, image_window::Message::Select(1)));
    d.send(Message::Image(photos, image_window::Message::ZoomTo(2.)));
    d.send_image(
        photos,
        image_window::Message::Canvas(prev::image::canvas::CanvasEvent::ViewChanged {
            x: 71.,
            y: 93.,
            width: 640.,
            height: 480.,
        }),
    );
    let images = d.images(window).unwrap();
    assert_eq!(
        (images.current_path(), images.zoom(), images.scroll_place()),
        (svg.as_path(), 2., Some((71., 93.)))
    );
    quit(&mut d, window);
    assert!(
        !fs::read_to_string(&store)
            .unwrap()
            .contains("Private source")
    );

    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &svg);
    let images = d.images(window).unwrap();
    assert_eq!(
        images.opened_paths().collect::<Vec<_>>(),
        [png.as_path(), svg.as_path()]
    );
    assert_eq!(
        (images.current_path(), images.zoom(), images.scroll_place()),
        (svg.as_path(), 2., Some((71., 93.)))
    );
    select(&mut d, &md);
    let doc = d.prev.doc(window);
    let markdown::Message::Measured(mut geometry) = markdown::Message::Measured(Default::default())
    else {
        unreachable!()
    };
    geometry.extent = 1200.;
    let anchor = geometry.anchor();
    d.send_markdown(doc, markdown::Message::Restore(geometry, anchor));
    let reader = d.prev.markdown_mut(doc).unwrap();
    assert_eq!(
        (
            reader.reading_preferences(),
            reader.session_file().unwrap().1,
            reader.scroll_place()
        ),
        ((21, true), true, 350.5)
    );

    // After restart, filmstrip sleeps; replace selected SVG and explicitly open the PNG.
    quit(&mut d, window);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let filmstrip = d.prev.tab_showing(&svg).unwrap();
    assert!(d.prev.session.sleeping.contains_key(&filmstrip));
    replace_on_disk(
        &svg,
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle r="5"/></svg>"#,
    );
    d.send(Message::External(External::OpenPaths(vec![png.clone()])));
    loaded(&mut d);
    assert!(d.run_until(LIMIT, |d| d.prev.session.photos.is_empty()));
    let window = owner(&mut d, &png);
    assert_eq!(
        (d.prev.all_docs().len(), d.prev.doc(window)),
        (2, filmstrip)
    );
    let images = d.images(window).unwrap();
    assert_eq!(
        (images.current_path(), images.scroll_place()),
        (png.as_path(), None)
    );
    assert_eq!(
        images.session_files().map(|(p, _)| p).collect::<Vec<_>>(),
        [png.as_path()]
    );
}

fn restored_locked_pdf() -> (tempfile::TempDir, Driver, PathBuf, window::Id, &'static str) {
    let (dir, path) = form_in_folder();
    let locked = path.with_file_name("protected.pdf");
    let password = "private-session-password";
    fs::write(&locked, protect_pdf(&form_pdf(), password)).unwrap();
    let mut d = Driver::new();
    let window = d.open_locked(&locked, password);
    let store = enable(&mut d, dir.path());
    quit(&mut d, window);
    let record = fs::read_to_string(&store).unwrap();
    assert!(record.contains("protected.pdf") && !record.contains(password));
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &locked);
    assert!(d.pdf(window).unwrap().viewer().is_none());
    (dir, d, locked, window, password)
}

#[test]
fn protected_pdf_reasks_password_and_refuses_trashing_a_replacement() {
    let (_dir, mut d, _locked, window, password) = restored_locked_pdf();
    let doc = d.prev.doc(window);
    d.send_pdf(doc, pdf_window::Message::PasswordChanged(password.into()));
    d.send(Message::Pdf(doc, pdf_window::Message::SubmitPassword));
    assert!(d.run_until(LIMIT, |d| d.pdf(window).unwrap().viewer().is_some()));

    {
        let (_dir, mut d, locked, window, _) = restored_locked_pdf();
        d.send(Message::WindowFocused(window));
        d.prev.settings.ask_before_trash = true;
        assert!(d.prev.menu_state().trash);
        replace_on_disk(&locked, &form_pdf());
        d.send(Message::External(External::Menu(Action::MoveToTrash)));
        assert!(d.prev.trash_questions.is_empty() && d.prev.trash_batches.is_empty());
        assert_eq!(fs::read(&locked).unwrap(), form_pdf());
    }
}

#[test]
fn session_lifecycle_corrupt_store_rapid_quit_fullscreen_and_pair_wake() {
    // Closing the last document forgets the file but keeps the frame.
    let (dir, file) = form_in_folder();
    let (mut d, window) = Driver::new().with_file(&file);
    let store = enable(&mut d, dir.path());
    d.send(Message::Resized(window, Size::new(987., 654.)));
    d.send(Message::Perform(window, Action::CloseWindow));
    assert!(d.run_until(LIMIT, |d| d.exited) && d.prev.windows.is_empty());
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    assert!(
        d.prev.start_windows().len() == 1
            && d.prev.session.enabled()
            && d.prev.session.closed.is_empty()
    );

    assert_eq!(
        d.prev.windows.values().next().unwrap().size,
        Size::new(987., 654.)
    );

    // 2. Damaged preference fails closed and failed write cannot claim success.
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    fs::write(&store, "version = 1\nenabled = true\nwindows = [").unwrap();
    let mut restarted = launch(&store, vec![]);
    loaded(&mut restarted);
    assert!(
        !restarted.prev.session.enabled()
            && restarted.prev.session.error.is_some()
            && restarted.prev.start_windows().len() == 1
    );
    restarted.send(Message::RestoreSession(true));
    assert!(restarted.prev.session.enabled() && restarted.prev.session.error.is_none());
    let current = fs::read(&store).unwrap();
    d.send(Message::RestoreSession(false));
    assert!(
        d.prev.session.error.is_some()
            && d.prev.session.enabled()
            && fs::read(&store).unwrap() == current
    );

    // 3. Rapid second quit preserves sleeping tabs; CompareTabs wakes only compared peer.
    let (dir, mut d, window, files) = three_tabs();
    let store = enable(&mut d, dir.path());
    select(&mut d, &files[1]);
    quit(&mut d, window);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &files[1]);
    assert_eq!(d.prev.session.sleeping.len(), 2);
    quit(&mut d, window);
    assert_eq!(d.prev.session.sleeping.len(), 2);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &files[1]);
    let doc = d.prev.doc(window);
    assert_eq!(
        (
            paths(&d, window),
            d.prev.title(window),
            d.prev.session.sleeping.len()
        ),
        (files.to_vec(), "middle.pdf".into(), 2)
    );
    d.send(Message::Perform(window, Action::CompareTabs));
    let peer = d.prev.windows[&window].pair().unwrap().other(doc).unwrap();
    assert!(d.run_until(Duration::from_secs(15), |d| {
        matches!(&d.prev.tab(peer).unwrap().content, Content::Document(file) if file.pdf.as_deref().is_some_and(|p| p.viewer().is_some()))
    }));
    assert_eq!(
        (d.prev.session.sleeping.len(), d.prev.doc(window)),
        (1, doc)
    );
    assert_eq!(
        d.prev.windows[&window].pair().unwrap().other(doc),
        Some(peer)
    );

    // 4. Quitting before filmstrip decode keeps only requested pictures.
    let dir = crate::app::test_folder();
    let root = dir.path().canonicalize().unwrap();
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    let pics = [
        "first.png",
        "second.png",
        "third.png",
        "fourth.png",
        "fifth.png",
    ]
    .map(|n| root.join(n));
    let picture = ::image::RgbaImage::from_pixel(48, 30, ::image::Rgba([2, 5, 7, 255]));
    for p in &pics {
        picture.save(p).unwrap();
    }
    picture.save(root.join("not-requested.png")).unwrap();
    let request = d.prev.open_paths(pics.to_vec());
    let _delayed = tab_open::finish_probes(&mut d.prev, request);
    let window = owner(&mut d, &pics[0]);
    assert_eq!(d.images(window).unwrap().session_files().count(), 0);
    quit(&mut d, window);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let iw = d
        .images(*d.prev.windows.keys().next().unwrap())
        .expect("filmstrip reopens");
    assert_eq!(iw.opened_paths().collect::<Vec<_>>(), pics);

    // 5. Quitting in full screen keeps the last windowed frame.
    for menu in [false, true] {
        let (dir, file) = form_in_folder();
        let (mut d, window) = Driver::new().with_file(&file);
        let store = enable(&mut d, dir.path());
        d.send(Message::Resized(window, Size::new(964., 709.)));
        d.send(Message::Moved(window, Some(iced::Point::new(80., 130.))));
        d.send(Message::ModeKnown(window, window::Mode::Windowed));
        if menu {
            d.send(Message::Perform(window, Action::ToggleFullscreen));
        }
        d.send(Message::Resized(window, Size::new(1500., 960.)));
        d.send(Message::Resized(window, Size::new(1600., 1024.)));
        d.send(Message::Moved(window, Some(iced::Point::ORIGIN)));
        d.send(Message::ModeKnown(window, window::Mode::Fullscreen));
        quit(&mut d, window);
        // Read what Quit wrote. begin() would rewrite the store under its lock.
        let saved: toml::Table = toml::from_str(&fs::read_to_string(&store).unwrap()).unwrap();
        assert_eq!(
            saved["windows"][0]["frame"].clone().try_into().ok(),
            Some(Frame {
                width: 964.,
                height: 709.,
                origin: Some([80., 130.])
            })
        );
    }
}

#[cfg(feature = "public-updates")]
#[test]
fn a_restart_reopens_files_whose_recents_were_cleared_and_an_ordinary_quit_does_not() {
    use prev::app::updates::Event;
    for restart in [true, false] {
        let (dir, mut d, first, files) = three_tabs();
        let store = enable(&mut d, dir.path());
        let other = dir.path().join("second window.pdf");
        fs::write(&other, form_pdf()).unwrap();
        d.open(&other);
        d.send(Message::External(External::RecentsCleared));
        if !restart {
            quit(&mut d, first);
            assert!(!fs::read_to_string(&store).unwrap().contains(".pdf"));
            continue;
        }
        d.prev.updates.fixture(dir.path());
        d.send(Message::Updates(Event::Act));
        assert!(d.run_until(LIMIT, |d| d.exited));
        let plan = fs::read_to_string(d.prev.updates.restart_path().unwrap()).unwrap();
        for file in files.iter().chain([&other]) {
            assert!(
                plan.contains(file.file_name().unwrap().to_str().unwrap()),
                "{file:?} is not in {plan}"
            );
        }
        assert!(!fs::read_to_string(&store).unwrap().contains(".pdf"));
    }
}

#[cfg(feature = "public-updates")]
#[test]
fn update_311_two_windows_one_time_restore_with_history_off_and_finder_open() {
    use prev::app::updates::Event;
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut d, first, files) = three_tabs();
    let other = dir.path().join("other.pdf");
    let finder = dir.path().join("finder.pdf");
    fs::write(&other, form_pdf()).unwrap();
    fs::write(&finder, form_pdf()).unwrap();
    d.open(&other);
    select(&mut d, &files[1]);
    let doc = d.prev.doc(first);
    d.send_viewer(doc, PdfMessage::Zoom(Zoom::To(1.7)));
    let place = d.pdf(first).unwrap().session_place();
    d.prev.updates.fixture(dir.path());
    assert!(!d.prev.session.enabled());
    d.send(Message::Updates(Event::Act));
    assert!(d.run_until(LIMIT, |d| d.exited));
    let file = d.prev.updates.restart_path().unwrap();
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let session = dir.path().join("session.toml");
    let mut second = Driver::new();
    second.prev.updates.restore = Some(file.clone());
    let open = second.prev.open_at_launch(vec![], Some(session.clone()));
    second.add(open);
    second.send(Message::External(External::OpenPaths(vec![finder.clone()])));
    assert!(file.exists());
    loaded(&mut second);
    assert!(!file.exists() && !second.prev.session.enabled());
    assert_ne!(owner(&mut second, &other), owner(&mut second, &files[1]));
    assert!(second.prev.tab_showing(&finder).is_some());
    select(&mut second, &files[1]);
    let w = owner(&mut second, &files[1]);
    assert_eq!(second.pdf(w).unwrap().session_place(), place);
    for path in files {
        select(&mut second, &path);
    }
    quit(&mut second, w);
    let mut third = launch(&session, vec![]);
    loaded(&mut third);
    assert!(third.prev.tab_showing(&other).is_none());
}

#[test]
fn undo_quit_and_reopen_windows_keep_saved_work_without_replaying_history() {
    use iced::widget::text_editor::{Action as Input, Edit};
    use markdown::Message as Md;
    let dir = tempfile::tempdir().unwrap();
    let (exam, photo, notes) = (
        dir.path().join("report.pdf"),
        dir.path().join("report.png"),
        dir.path().join("report.md"),
    );
    fs::write(&exam, form_pdf()).unwrap();
    ::image::RgbaImage::new(24, 48).save(&photo).unwrap();
    fs::write(&notes, "notes").unwrap();
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    let (w, doc) = d.open_markdown(&notes, LIMIT);
    d.send(Message::WindowFocused(w));
    d.send_markdown(doc, Md::ToggleEdit);
    d.send_markdown(doc, Md::EditAction(Input::Edit(Edit::Insert('!'))));
    d.send(Message::External(External::Menu(Action::Save)));
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
    let w = d.open(&photo);
    d.send(Message::WindowFocused(w));
    d.edit_image(d.prev.doc(w), image_window::Edit::RotateRight);
    let w = d.open(&exam);
    d.send(Message::WindowFocused(w));
    d.edit(w, fill(&exam, "93"));
    d.edit(w, crate::app::save_tests::note("do not keep"));
    d.send(Message::External(External::Menu(Action::Undo)));
    assert!(d.prev.menu_state().enabled_for("redo"));
    quit(&mut d, w);
    drop(d);
    assert_eq!(field_on_disk(&exam, "name").value, "93");
    assert!(crate::app::save_tests::notes_on_disk(&exam).is_empty());
    assert_eq!(::image::image_dimensions(&photo).unwrap(), (48, 24));
    assert_eq!(fs::read(&notes).unwrap(), b"!notes");
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    for path in [&notes, &photo, &exam] {
        let before = fs::read(path).unwrap();
        select(&mut d, path);
        let w = owner(&mut d, path);
        d.send(Message::WindowFocused(w));
        if path == &notes {
            d.send_markdown(d.prev.doc(w), Md::ToggleEdit);
        }
        for (action, key) in [(Action::Undo, "undo"), (Action::Redo, "redo")] {
            assert!(!d.prev.menu_state().enabled_for(key));
            d.send(Message::External(External::Menu(action)));
        }
        assert_eq!(d.prev.save_state(d.prev.doc(w)), SaveState::Saved);
        assert_eq!(fs::read(path).unwrap(), before);
    }
}

#[test]
fn start_and_explicit_open_keep_the_last_frame_without_document_history() {
    let (dir, file) = form_in_folder();
    let store = dir.path().join("session.toml");
    let mut d = launch(&store, vec![file.clone()]);
    loaded(&mut d);
    let id = owner(&mut d, &file);
    let size = Size::new(952., 711.);
    d.send(Message::Resized(id, size));
    d.send(Message::Moved(id, Some(iced::Point::new(64., 80.))));
    quit(&mut d, id);
    assert!(!store.exists());
    let frame = saved::Store::new(Some(store.clone())).last_frame().unwrap();
    assert_eq!(frame.origin, Some([64., 80.]));
    let area = iced::Rectangle::new(iced::Point::ORIGIN, Size::new(1512., 900.));
    assert_eq!(
        displays::within(frame, &[area]),
        (size, Some(iced::Point::new(64., 80.)))
    );
    for paths in [vec![], vec![file]] {
        let mut d = launch(&store, paths);
        loaded(&mut d);
        let (&id, window) = d.prev.windows.first_key_value().unwrap();
        assert_eq!(window.size, size);
        if matches!(window.active_tab().content, Content::Start(_)) {
            d.send(Message::Resized(id, Size::new(1100., 760.)));
        }
        assert!(!d.prev.session.enabled());
        quit(&mut d, id);
    }
}

mod identity;

#[test]
fn a_start_without_files_does_not_wait_for_any_and_files_still_win() {
    let (dir, mut d, window, files) = three_tabs();
    let store = enable(&mut d, dir.path());
    quit(&mut d, window);
    let session = fs::read(&store).unwrap();
    // One quick start of a few is enough: the Mac may be busy.
    let mut quickest = Duration::MAX;
    for _ in 0..5 {
        fs::write(&store, &session).unwrap();
        let started = std::time::Instant::now();
        let mut d = launch(&store, vec![]);
        d.send(Message::External(External::LaunchedAlone));
        assert!(d.run_until(LIMIT, |d| !d.prev.session.checking()));
        quickest = quickest.min(started.elapsed());
        loaded(&mut d);
        let shown = owner(&mut d, &files[1]);
        assert_eq!(paths(&d, shown).len(), 3);
    }
    // waits: nothing here; it is the time every start took before.
    assert!(quickest < Duration::from_millis(120), "{quickest:?}");

    let chosen = [&files[0], &files[2]].map(PathBuf::clone).to_vec();
    for late in [false, true] {
        fs::write(&store, &session).unwrap();
        let mut d = launch(&store, vec![]);
        if late {
            // waits: a file that comes well within the wait, not at once.
            d.run_for(Duration::from_millis(20));
        }
        d.send(Message::External(External::OpenPaths(chosen.clone())));
        d.send(Message::External(External::LaunchedAlone));
        loaded(&mut d);
        assert!(d.prev.tab_showing(&files[1]).is_none(), "late: {late}");
        let shown = owner(&mut d, &files[0]);
        assert_eq!(paths(&d, shown), chosen);
    }
}
