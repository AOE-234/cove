//! App-level smoke tests. The independent review supplies the mutation
//! tests and repeats the tests of what reaches disk.
use super::*;

const LIMIT: Duration = Duration::from_secs(12);

fn two_pdfs() -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    Driver,
    window::Id,
    DocId,
    DocId,
) {
    let (dir, first) = form_in_folder();
    let second = dir.path().join("another.pdf");
    std::fs::copy(&first, &second).unwrap();
    let mut driver = Driver::new();
    let window = driver.open(&first);
    driver.send(Message::WindowFocused(window));
    let a = driver.prev.doc(window);
    driver.send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let b = driver.prev.doc(window);
    assert_ne!(a, b);
    assert!(driver.run_until(LIMIT, |driver| {
        driver.pdf(window).unwrap().viewer().is_some()
    }));
    (dir, first, second, driver, window, a, b)
}

#[test]
fn finder_appends_in_order_and_selects_the_first_new_pdf() {
    let (dir, _, second, mut driver, window, a, b) = two_pdfs();
    assert_eq!(driver.prev.windows.len(), 1);
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    let c = dir.path().join("third.pdf");
    let d = dir.path().join("fourth.pdf");
    std::fs::copy(&second, &c).unwrap();
    std::fs::copy(&second, &d).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![
        c.clone(),
        d.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let c_doc = driver.prev.tab_showing(&c).unwrap();
    let d_doc = driver.prev.tab_showing(&d).unwrap();
    assert_eq!(driver.prev.doc(window), c_doc);
    assert_eq!(
        driver.prev.windows[&window]
            .tabs
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        [a, b, c_doc, d_doc],
    );
}

#[test]
fn viewer_tabs_require_their_own_window_and_a_duplicate_focuses_its_tab() {
    let (dir, first, _, mut driver, reading, a, b) = two_pdfs();
    let photo = dir.path().join("One.png");
    let another_photo = dir.path().join("Two.png");
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    std::fs::copy(&photo, &another_photo).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![
        photo.clone(),
        another_photo.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let photo_doc = driver.prev.tab_showing(&photo).unwrap();
    assert_eq!(driver.prev.tab_showing(&another_photo), Some(photo_doc));
    let (viewer, _) = driver.prev.locate(photo_doc).unwrap();
    assert_ne!(viewer, reading);
    driver.send(Message::WindowFocused(viewer));
    let notes = dir.path().join("Field notes.md");
    std::fs::write(&notes, "# Observations").unwrap();
    driver.send(Message::External(External::OpenPaths(vec![notes])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows[&viewer].tabs.len(), 2);
    assert_eq!(
        driver.prev.windows[&viewer].kind,
        super::super::Kind::Viewer
    );
    assert_eq!(
        driver.prev.windows[&reading].kind,
        super::super::Kind::Reading
    );
    assert_eq!(driver.prev.doc(reading), b);
    let fourth = dir.path().join("Later photo.png");
    std::fs::copy(&photo, &fourth).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![fourth])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows[&viewer].tabs.len(), 3);
    driver.send(Message::External(External::OpenPaths(vec![first])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.doc(reading), a);
    assert!(driver.run_until(LIMIT, |driver| driver.focused.contains(&reading)));
    assert_eq!(driver.prev.windows.len(), 2);
}

#[test]
fn setting_and_explicit_tab_request_route_independently_of_focus() {
    let (dir, _, second, mut driver, window, _, b) = two_pdfs();
    let c = dir.path().join("Third.pdf");
    let d = dir.path().join("Fourth.pdf");
    std::fs::copy(&second, &c).unwrap();
    std::fs::copy(&second, &d).unwrap();
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![c])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows.len(), 2);
    let front = driver
        .prev
        .windows
        .keys()
        .copied()
        .find(|&id| id != window)
        .unwrap();
    driver.send(Message::WindowFocused(front));
    driver.send(Message::DialogFinished(
        OpenFrom::NewTab(window),
        b,
        Ok(vec![d.clone()]),
    ));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows.len(), 2);
    assert_eq!(driver.prev.windows[&window].tabs.len(), 3);
    assert_eq!(driver.prev.tab_showing(&d), driver.prev.active(window));
    let restored: Settings = toml::from_str("").unwrap();
    assert!(restored.open_in_tabs);
    assert!(
        !toml::from_str::<Settings>("open-in-tabs = false")
            .unwrap()
            .open_in_tabs
    );
}

#[test]
fn shortcuts_wrap_and_leave_zoom_to_fit_on_nine() {
    use iced::keyboard::{Modifiers, key::Named};
    let (_dir, _, _, mut driver, window, a, b) = two_pdfs();
    let character = |text: &str| Key::Character(text.into());
    for n in 1..=8 {
        assert_eq!(
            shortcuts::lookup(&character(&n.to_string()), Modifiers::COMMAND),
            Some(Action::SelectTab(n))
        );
    }
    let key = |key, modifiers| Message::Key(window, key, modifiers);
    driver.send(key(Key::Named(Named::Tab), Modifiers::CTRL));
    assert_eq!(driver.prev.doc(window), a);
    driver.send(key(
        Key::Named(Named::Tab),
        Modifiers::CTRL | Modifiers::SHIFT,
    ));
    assert_eq!(driver.prev.doc(window), b);
    driver.send(key(character("]"), Modifiers::COMMAND | Modifiers::SHIFT));
    assert_eq!(driver.prev.doc(window), a);
    driver.send(key(character("["), Modifiers::COMMAND | Modifiers::SHIFT));
    assert_eq!(driver.prev.doc(window), b);
    driver.send(key(character("8"), Modifiers::COMMAND));
    assert_eq!(driver.prev.doc(window), b);
    driver.send(key(character("1"), Modifiers::COMMAND));
    assert_eq!(driver.prev.doc(window), a);
    assert_eq!(
        shortcuts::lookup(&character("9"), Modifiers::COMMAND),
        Some(Action::ZoomToFit)
    );
}

#[test]
fn close_tab_writes_it_then_close_window_writes_the_survivor() {
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    driver.edit(window, fill(&second, "Visible tab edit"));
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    assert!(driver.run_until(LIMIT, |driver| driver.prev.tab(b).is_none()));
    assert_eq!(driver.prev.doc(window), a);
    assert!(!driver.closed.contains(&window));
    assert_eq!(field_on_disk(&second, "name").value, "Visible tab edit");
    driver.edit(window, fill(&first, "Last tab edit"));
    driver.send(Message::Perform(window, Action::CloseWholeWindow));
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&window)));
    assert_eq!(field_on_disk(&first, "name").value, "Last tab edit");
}

#[test]
fn failed_background_tab_keeps_the_window_open_and_vetoes_dock_quit() {
    let (_dir, first, _, mut driver, window, a, b) = two_pdfs();
    let before = std::fs::read(&first).unwrap();
    driver.send(Message::Pdf(
        a,
        pdf_window::Message::Edit(EditMessage::Agent(Box::new(fill(
            &first,
            "Kept on failure",
        )))),
    ));
    driver
        .prev
        .pdf_mut(a)
        .unwrap()
        .mark_save_failed_for_rename();
    driver.prev.windows.get_mut(&window).unwrap().settings_open = true;
    driver.send(Message::CloseRequested(window));
    assert_eq!(driver.prev.doc(window), a);
    assert!(!driver.prev.windows[&window].settings_open);
    assert!(driver.prev.closing.is_empty());
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    assert!(driver.closed.is_empty());
    driver.send(Message::Pdf(
        a,
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
    ));
    driver.send(Message::Strip(window, tabs::StripMessage::Select(b)));
    driver.send(Message::External(External::SystemQuitRequested));
    assert_eq!(driver.prev.system_quit_replies, [false]);
    assert_eq!(driver.prev.doc(window), a);
    assert!(driver.closed.is_empty());
    assert_eq!(std::fs::read(&first).unwrap(), before);
}

#[test]
fn decoded_drop_and_share_remain_bound_to_their_original_tabs() {
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    let first_before = std::fs::read(&first).unwrap();
    driver.send(Message::Strip(window, tabs::StripMessage::Select(a)));
    // Captured on B when the payload arrived, decoded after the switch to A.
    driver.send(Message::DropDecodedTargeted(
        b,
        200.0,
        300.0,
        prev::drag::Action::Copy,
        prev::drag::Dropped::Pages(std::sync::Arc::new(first_before.clone())),
        true,
        prev::pdf::window::DropTarget::AddToThisPdf,
    ));
    assert!(driver.run_until(LIMIT, |driver| {
        let Some(Content::Document(document)) = driver.prev.tab(b).map(|tab| &tab.content) else {
            return false;
        };
        document
            .pdf
            .as_ref()
            .unwrap()
            .viewer()
            .unwrap()
            .page_count()
            == 2
    }));
    assert_eq!(driver.prev.doc(window), a);
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    driver.edit(window, fill(&first, "The chosen file"));
    driver.send(Message::External(External::SaveForShare));
    let wait = driver.prev.share_wait.as_ref().unwrap();
    assert_eq!((wait.doc, wait.path.as_path()), (a, first.as_path()));
    driver.send(Message::Strip(window, tabs::StripMessage::Select(b)));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.share_wait.is_none()));
    assert_eq!(driver.prev.doc(window), b);
    assert_eq!(prev::share_macos::take_settled(), Some(true));
    assert_eq!(field_on_disk(&first, "name").value, "The chosen file");
    assert_eq!(field_on_disk(&second, "name").value, "");
}

#[test]
fn dock_quit_replies_only_after_both_tabs_are_written() {
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    for (doc, path, value) in [(a, &first, "Background grade"), (b, &second, "Front grade")] {
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(fill(path, value)))),
        ));
    }
    driver.send(Message::External(External::SystemQuitRequested));
    assert!(driver.prev.system_quit_replies.is_empty());
    assert_eq!(driver.prev.doc(window), b);
    assert!(driver.run_until(LIMIT, |driver| driver.prev.system_quit_replies == [true]));
    assert_eq!(field_on_disk(&first, "name").value, "Background grade");
    assert_eq!(field_on_disk(&second, "name").value, "Front grade");
}

#[test]
fn a_strip_miss_refuses_files_and_page_moves_but_the_open_card_accepts_files() {
    let (dir, first, second, mut driver, window, a, b) = two_pdfs();
    let state = driver.prev.windows.get_mut(&window).unwrap();
    let surface = 19;
    state.surface = Some(surface);
    state.strip.bounds.set(Some(iced::Rectangle::new(
        iced::Point::new(0.0, 54.0),
        Size::new(800.0, 32.0),
    )));
    let third = dir.path().join("Strip file.pdf");
    std::fs::copy(&first, &third).unwrap();
    let photo = dir.path().join("Strip photo.png");
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    driver.send(Message::OpenInTabs(false));
    let bytes = format!(
        "file://{}\r\nfile://{}\r\n",
        third.to_string_lossy().replace(' ', "%20"),
        photo.to_string_lossy().replace(' ', "%20")
    );
    driver.send(Message::External(External::Drag(DragEvent::Dropped {
        surface,
        x: 30.0,
        y: 62.0,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: bytes.as_bytes().to_vec(),
        action: prev::drag::Action::Copy,
    })));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    assert_eq!(driver.prev.active(window), Some(b));
    assert_eq!(driver.prev.windows.len(), 1);
    let canvas = iced::Rectangle::new(iced::Point::new(0., 86.), Size::new(800., 510.));
    driver.pdf(window).unwrap().lay_out_canvas(canvas);
    let open = pdf_window::drop_card_bounds(canvas).1.center();
    let (x, y) = (open.x.into(), open.y.into());
    for event in [
        DragEvent::Entered {
            surface,
            x,
            y,
            accepted: true,
        },
        DragEvent::Dropped {
            surface,
            x,
            y,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: bytes.into_bytes(),
            action: prev::drag::Action::Copy,
        },
    ] {
        let task = driver.prev.handle_surface_drag(
            event,
            surface,
            prev::dnd::DragPayloadInfo {
                file_count: 2,
                is_single_image: false,
            },
        );
        driver.add(task);
    }
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows[&window].tabs.len(), 3);
    assert_eq!(driver.prev.active(window), driver.prev.tab_showing(&third));
    // The explicit card still opens a photo in its own matching window.
    let photo_doc = driver
        .prev
        .tab_showing(&photo)
        .expect("dropped photo should open in its own matching window");
    assert_ne!(driver.prev.locate(photo_doc).map(|(w, _)| w), Some(window));
    driver.prev.drag_origin = Some(a);
    driver.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
    let before = std::fs::read(&first).unwrap();
    driver.send(Message::External(External::Drag(DragEvent::Dropped {
        surface,
        x: 30.0,
        y: 62.0,
        mime: prev::paste::PAGES_TYPE.into(),
        data: std::fs::read(&second).unwrap(),
        action: prev::drag::Action::Move,
    })));
    driver.send(Message::External(External::Drag(DragEvent::SourceEnded {
        action: Some(prev::drag::Action::Move),
    })));
    driver.run_for(Duration::from_millis(250));
    assert_eq!(driver.prev.save_state(a), SaveState::Saved);
    assert_eq!(driver.prev.save_state(b), SaveState::Saved);
    assert_eq!(std::fs::read(&first).unwrap(), before);
}
