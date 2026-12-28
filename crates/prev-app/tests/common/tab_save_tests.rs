//! App-level tab routing, shortcuts, close/quit, drop/share binding, and strip guards.
use super::*;

const LIMIT: Duration = Duration::from_secs(12);

fn two_pdfs() -> FormTabs {
    form_tabs("another.pdf", LIMIT)
}

#[test]
fn tab_routing_viewer_windows_settings_and_shortcuts() {
    use iced::keyboard::{Modifiers, key::Named};

    // 1. Finder appends in order and selects the first new PDF.
    let (dir, _, second, mut driver, window, a, b) = two_pdfs();
    assert_eq!(
        (
            driver.prev.windows.len(),
            driver.prev.windows[&window].tabs.len()
        ),
        (1, 2)
    );
    let (c, d) = (dir.path().join("third.pdf"), dir.path().join("fourth.pdf"));
    std::fs::copy(&second, &c).unwrap();
    std::fs::copy(&second, &d).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![
        c.clone(),
        d.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    let (c_doc, d_doc) = (
        driver.prev.tab_showing(&c).unwrap(),
        driver.prev.tab_showing(&d).unwrap(),
    );
    assert_eq!(
        (driver.prev.doc(window), driver.tabs(window)),
        (c_doc, vec![a, b, c_doc, d_doc])
    );

    // 2. Viewer tabs join the reading window and duplicates focus their existing tab.
    let (dir, first, _, mut driver, reading, a, b) = two_pdfs();
    let (photo, photo2) = (dir.path().join("One.png"), dir.path().join("Two.png"));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    std::fs::copy(&photo, &photo2).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![
        photo.clone(),
        photo2.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    let photo_doc = driver.prev.tab_showing(&photo).unwrap();
    assert_eq!(driver.prev.tab_showing(&photo2), Some(photo_doc));
    let viewer = driver.prev.locate(photo_doc).unwrap().0;
    assert_eq!(viewer, reading);
    driver.send(Message::WindowFocused(viewer));
    let notes = dir.path().join("Field notes.md");
    std::fs::write(&notes, "# Observations").unwrap();
    driver.send(Message::External(External::OpenPaths(vec![notes])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    assert_eq!(&driver.tabs(viewer)[..3], &[a, b, photo_doc]);
    assert_eq!(driver.tabs(viewer).len(), 4);
    let fourth = dir.path().join("Later photo.png");
    std::fs::copy(&photo, &fourth).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![fourth])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows[&viewer].tabs.len(), 5);
    driver.send(Message::External(External::OpenPaths(vec![first])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    assert_eq!(
        (driver.prev.doc(reading), driver.prev.windows.len()),
        (a, 1)
    );
    assert!(driver.run_until(LIMIT, |dr| dr.focused.contains(&reading)));

    // 3. Open-in-tabs setting and explicit NewTab dialog route independently of focus.
    let (dir, _, second, mut driver, window, _, b) = two_pdfs();
    let (c, d) = (dir.path().join("Third.pdf"), dir.path().join("Fourth.pdf"));
    std::fs::copy(&second, &c).unwrap();
    std::fs::copy(&second, &d).unwrap();
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![c])));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    assert_eq!(driver.prev.windows.len(), 2);
    let front = *driver
        .prev
        .windows
        .keys()
        .find(|&&id| id != window)
        .unwrap();
    driver.send(Message::WindowFocused(front));
    driver.send(Message::DialogFinished(
        OpenFrom::NewTab(window),
        b,
        Ok(vec![d.clone()]),
    ));
    assert!(driver.run_until(LIMIT, |dr| dr.prev.open_batches.is_empty()));
    assert_eq!(
        (
            driver.prev.windows.len(),
            driver.prev.windows[&window].tabs.len(),
            driver.prev.active(window)
        ),
        (2, 3, driver.prev.tab_showing(&d))
    );
    assert!(toml::from_str::<Settings>("").unwrap().open_in_tabs);
    assert!(
        !toml::from_str::<Settings>("open-in-tabs = false")
            .unwrap()
            .open_in_tabs
    );

    // 4. Tab shortcuts wrap and leave Cmd-9 on Zoom to Fit.
    let (_dir, _, _, mut driver, window, a, b) = two_pdfs();
    let ch = |s: &str| Key::Character(s.into());
    for n in 1..=8 {
        assert_eq!(
            shortcuts::lookup(&ch(&n.to_string()), Modifiers::COMMAND),
            Some(Action::SelectTab(n))
        );
    }
    assert_eq!(
        shortcuts::lookup(&ch("9"), Modifiers::COMMAND),
        Some(Action::ZoomToFit)
    );
    for (k, m, exp) in [
        (Key::Named(Named::Tab), Modifiers::CTRL, a),
        (
            Key::Named(Named::Tab),
            Modifiers::CTRL | Modifiers::SHIFT,
            b,
        ),
        (ch("]"), Modifiers::COMMAND | Modifiers::SHIFT, a),
        (ch("["), Modifiers::COMMAND | Modifiers::SHIFT, b),
        (ch("8"), Modifiers::COMMAND, b),
        (ch("1"), Modifiers::COMMAND, a),
    ] {
        driver.send(Message::Key(window, k, m));
        assert_eq!(driver.prev.doc(window), exp);
    }
}

#[test]
fn tab_close_failed_background_and_dock_quit_save_safeguards() {
    // 1. Close tab saves it, then CloseWholeWindow saves survivor.
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    driver.edit(window, fill(&second, "Visible tab edit"));
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    assert!(driver.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
    assert!(driver.prev.doc(window) == a && !driver.closed.contains(&window));
    assert_eq!(field_on_disk(&second, "name").value, "Visible tab edit");
    driver.edit(window, fill(&first, "Last tab edit"));
    driver.send(Message::Perform(window, Action::CloseWholeWindow));
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&window)));
    assert_eq!(field_on_disk(&first, "name").value, "Last tab edit");

    // 2. Failed background tab keeps window open and vetoes Dock quit.
    let (_dir, first, _, mut driver, window, a, b) = two_pdfs();
    let before = std::fs::read(&first).unwrap();
    driver.send_edit(
        a,
        EditMessage::Agent(Box::new(fill(&first, "Kept on failure"))),
    );
    driver
        .prev
        .pdf_mut(a)
        .unwrap()
        .mark_save_failed_for_rename();
    driver.prev.windows.get_mut(&window).unwrap().settings_open = true;
    driver.send(Message::CloseRequested(window));
    assert!(
        driver.prev.doc(window) == a
            && !driver.prev.windows[&window].settings_open
            && driver.prev.closing.is_empty()
            && driver.prev.windows[&window].tabs.len() == 2
            && driver.closed.is_empty()
    );
    driver.unsaved_choice(a, pdf_window::UnsavedChoice::Cancel);
    driver.send(Message::Strip(window, tabs::StripMessage::Select(b)));
    driver.send(Message::External(External::SystemQuitRequested));
    assert!(
        driver.prev.system_quit_replies == [false]
            && driver.prev.doc(window) == a
            && driver.closed.is_empty()
            && std::fs::read(&first).unwrap() == before
    );

    // 3. Dock quit replies only after both tabs finish saving.
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    for (doc, path, value) in [(a, &first, "Background grade"), (b, &second, "Front grade")] {
        driver.send_edit(doc, EditMessage::Agent(Box::new(fill(path, value))));
    }
    driver.send(Message::External(External::SystemQuitRequested));
    assert!(driver.prev.system_quit_replies.is_empty() && driver.prev.doc(window) == b);
    assert!(driver.run_until(LIMIT, |d| d.prev.system_quit_replies == [true]));
    assert_eq!(
        (
            field_on_disk(&first, "name").value.as_str(),
            field_on_disk(&second, "name").value.as_str()
        ),
        ("Background grade", "Front grade")
    );
}

#[test]
fn close_without_saving_a_locked_pdf_never_answers_for_another() {
    use pdf_window::UnsavedChoice::{Cancel, Discard};
    for quit in [false, true] {
        let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
        let before = std::fs::read(&first).unwrap();
        let lock = FinderLock::lock(&first);
        driver.send_edit(a, EditMessage::Agent(Box::new(note("Locked"))));
        driver.send_edit(b, EditMessage::Agent(Box::new(note("Before"))));
        let leave = |driver: &mut Driver| {
            if quit {
                driver.send(Message::External(External::Menu(Action::Quit)));
            } else {
                driver.send(Message::CloseRequested(window));
            }
        };
        let asked = |d: &Driver, doc| {
            d.prev.doc(window) == doc
                && d.prev.save_state(doc) == SaveState::Failed
                && d.pdf(window).unwrap().blocks_title_bar_drag()
        };
        for text in ["Asked", "Cancelled"] {
            leave(&mut driver);
            assert!(driver.run_until(LIMIT, |d| asked(d, a)));
            assert!(!driver.prev.quit_in_progress());
            driver.send_edit(b, EditMessage::Agent(Box::new(note(text))));
            driver.unsaved_choice(a, Cancel);
            driver.send_edit(a, EditMessage::Agent(Box::new(note(text))));
        }
        leave(&mut driver);
        assert!(driver.run_until(LIMIT, |d| asked(d, a)));
        driver.unsaved_choice(a, Discard);
        assert!(driver.run_until(LIMIT, |d| d.prev.tab(a).is_none()));
        assert!(!driver.exited && driver.prev.doc(window) == b);
        assert!(driver.run_until(LIMIT, |d| d.prev.save_state(b) == SaveState::Saved));
        assert_eq!(notes_on_disk(&second), ["Before", "Asked", "Cancelled"]);
        let second_lock = FinderLock::lock(&second);
        driver.send_edit(b, EditMessage::Agent(Box::new(note("After"))));
        leave(&mut driver);
        assert!(driver.run_until(LIMIT, |d| asked(d, b)));
        assert!(!driver.exited && driver.prev.tab(b).is_some());
        driver.unsaved_choice(b, Discard);
        assert!(driver.run_until(LIMIT, |d| d.exited));
        drop((lock, second_lock));
        assert_eq!(std::fs::read(&first).unwrap(), before);
        assert_eq!(notes_on_disk(&second), ["Before", "Asked", "Cancelled"]);
    }
}

#[test]
fn decoded_drop_share_binding_and_strip_miss_guards() {
    // 1. Decoded drop and Share stay bound to their originating tabs.
    let (_dir, first, second, mut driver, window, a, b) = two_pdfs();
    let first_before = std::fs::read(&first).unwrap();
    driver.send(Message::Strip(window, tabs::StripMessage::Select(a)));
    driver.send(Message::DropDecodedTargeted(
        b,
        driver.prev.drop_place(b, 200., 300.),
        prev::drag::Action::Copy,
        prev::drag::Dropped::Pages(std::sync::Arc::new(first_before.clone())),
        true,
        prev::pdf::window::DropTarget::AddToThisPdf,
    ));
    assert!(driver.run_until(LIMIT, |d| {
        matches!(&d.prev.tab(b).unwrap().content, Content::Document(doc) if doc.pdf.as_ref().unwrap().viewer().unwrap().page_count() == 2)
    }));
    assert!(driver.prev.doc(window) == a && std::fs::read(&first).unwrap() == first_before);
    driver.edit(window, fill(&first, "The chosen file"));
    driver.send(Message::External(External::SaveForShare));
    let wait = driver.prev.share_wait.as_ref().unwrap();
    assert_eq!((wait.doc, wait.path.as_path()), (a, first.as_path()));
    driver.send(Message::Strip(window, tabs::StripMessage::Select(b)));
    assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
    assert_eq!(
        (driver.prev.doc(window), prev::share_macos::take_settled()),
        (b, Some(true))
    );
    assert_eq!(
        (
            field_on_disk(&first, "name").value.as_str(),
            field_on_disk(&second, "name").value.as_str()
        ),
        ("The chosen file", "")
    );

    // 2. Refuse unannounced drops and page moves on the strip. A live
    // Finder drop opens both files together, in request order.
    let (dir, first, second, mut driver, window, a, b) = two_pdfs();
    let surface = 19;
    let state = driver.prev.windows.get_mut(&window).unwrap();
    state.surface = Some(surface);
    state.strip.bounds.set(Some(iced::Rectangle::new(
        iced::Point::new(0., 54.),
        Size::new(800., 32.),
    )));
    let (third, photo) = (
        dir.path().join("Strip file.pdf"),
        dir.path().join("Strip photo.png"),
    );
    std::fs::copy(&first, &third).unwrap();
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    driver.send(Message::OpenInTabs(false));
    let bytes = format!(
        "file://{}\r\nfile://{}\r\n",
        third.to_string_lossy().replace(' ', "%20"),
        photo.to_string_lossy().replace(' ', "%20")
    );
    driver.send(Message::External(External::Drag(DragEvent::Dropped {
        surface,
        x: 30.,
        y: 62.,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: bytes.as_bytes().to_vec(),
        action: prev::drag::Action::Copy,
    })));
    assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert_eq!(
        (
            driver.prev.windows[&window].tabs.len(),
            driver.prev.active(window),
            driver.prev.windows.len()
        ),
        (2, Some(b), 1)
    );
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
    assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert_eq!(
        (
            driver.prev.windows[&window].tabs.len(),
            driver.prev.active(window)
        ),
        (4, driver.prev.tab_showing(&third))
    );
    let photo_doc = driver
        .prev
        .tab_showing(&photo)
        .expect("dropped photo opens");
    assert_eq!(driver.prev.locate(photo_doc), Some((window, 3)));
    assert_eq!(driver.prev.windows.len(), 1);
    driver.prev.drag_origin = Some(a);
    driver.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
    let before = std::fs::read(&first).unwrap();
    driver.send(Message::External(External::Drag(DragEvent::Dropped {
        surface,
        x: 30.,
        y: 62.,
        mime: prev::paste::PAGES_TYPE.into(),
        data: std::fs::read(&second).unwrap(),
        action: prev::drag::Action::Move,
    })));
    driver.send(Message::External(External::Drag(DragEvent::SourceEnded {
        action: Some(prev::drag::Action::Move),
    })));
    driver.run_for(Duration::from_millis(250));
    assert_eq!(
        (driver.prev.save_state(a), driver.prev.save_state(b)),
        (SaveState::Saved, SaveState::Saved)
    );
    assert_eq!(std::fs::read(&first).unwrap(), before);
}

#[test]
fn a_page_moved_to_another_pdf_leaves_the_first_once_it_has_arrived() {
    use prev::drag::{Action, Dropped};
    for arrives in [false, true] {
        let (_dir, first, _, mut driver, _, a, b) = two_pdfs();
        let page = std::fs::read(&first).unwrap();
        let task = driver
            .prev
            .shortcut(a, prev::shortcuts::Action::InsertBlankPage);
        driver.add(task);
        let pages = |d: &mut Driver, doc| {
            let pdf = d.prev.pdf_mut(doc).unwrap();
            pdf.viewer().unwrap().page_count()
        };
        let settled = |d: &Driver| {
            [a, b].map(|doc| d.prev.save_state(doc)) == [SaveState::Saved, SaveState::Saved]
        };
        assert!(driver.run_until(LIMIT, settled));
        assert_eq!([pages(&mut driver, a), pages(&mut driver, b)], [2, 1]);

        driver.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
        driver.prev.drag_origin = Some(a);
        let bytes = if arrives { page } else { b"no pages".to_vec() };
        let dropped = driver.prev.update(Message::DropDecodedTargeted(
            b,
            driver.prev.drop_place(b, 200., 300.),
            Action::Move,
            Dropped::Pages(std::sync::Arc::new(bytes)),
            true,
            pdf_window::DropTarget::AddToThisPdf,
        ));
        driver.send(Message::External(External::Drag(DragEvent::SourceEnded {
            action: Some(Action::Move),
        })));
        assert!(
            !driver.run_until(Duration::from_millis(100), |d| d.prev.save_state(a)
                != SaveState::Saving)
        );
        assert_eq!(pages(&mut driver, a), 2);
        assert_eq!(driver.prev.save_state(a), SaveState::Saving);
        driver.add(dropped);
        assert!(driver.run_until(LIMIT, settled));
        let left = [pages(&mut driver, a), pages(&mut driver, b)];
        assert_eq!(left, if arrives { [1, 2] } else { [2, 1] });
        if arrives {
            // Each PDF takes its part of the move back.
            for doc in [a, b] {
                let undo = driver.prev.shortcut(doc, prev::shortcuts::Action::Undo);
                driver.add(undo);
                assert!(driver.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saving));
            }
            assert!(driver.run_until(LIMIT, settled));
            assert_eq!([pages(&mut driver, a), pages(&mut driver, b)], [2, 1]);
        }
    }
}

/// Copying is the safe answer: only a key held as the pages are let go takes
/// them out of the PDF they came from.
#[test]
fn a_remembered_command_does_not_move_dropped_pages() {
    let (_dir, _, _, mut driver, window, ..) = two_pdfs();
    let before = prev::dnd::drop_moves_pages();
    driver.send(Message::Modifiers(
        window,
        iced::keyboard::Modifiers::COMMAND,
    ));
    assert_eq!(prev::dnd::drop_moves_pages(), before);
}

#[test]
fn pages_dropped_as_a_copy_stay_in_the_pdf_they_came_from() {
    use prev::drag::{Action, Dropped};
    let (_dir, first, _, mut driver, _, a, b) = two_pdfs();
    let page = std::fs::read(&first).unwrap();
    let task = driver
        .prev
        .shortcut(a, prev::shortcuts::Action::InsertBlankPage);
    driver.add(task);
    let settled = |d: &Driver| {
        [a, b].map(|doc| d.prev.save_state(doc)) == [SaveState::Saved, SaveState::Saved]
    };
    assert!(driver.run_until(LIMIT, settled));
    driver.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
    driver.prev.drag_origin = Some(a);
    driver.send(Message::DropDecodedTargeted(
        b,
        driver.prev.drop_place(b, 200., 300.),
        Action::Copy,
        Dropped::Pages(std::sync::Arc::new(page)),
        true,
        pdf_window::DropTarget::AddToThisPdf,
    ));
    // The key came up just before: macOS still reports the move it last showed.
    driver.send(Message::External(External::Drag(DragEvent::SourceEnded {
        action: Some(Action::Move),
    })));
    driver.run_for(Duration::from_millis(250));
    assert!(driver.run_until(LIMIT, settled));
    let left = [a, b].map(|doc| {
        let pdf = driver.prev.pdf_mut(doc).unwrap();
        pdf.viewer().unwrap().page_count()
    });
    assert_eq!(left, [2, 2]);
}
