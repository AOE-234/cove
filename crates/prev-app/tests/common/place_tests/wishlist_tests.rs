use super::*;
use iced::keyboard::key::Named;
use prev_pdf::worker::SearchEvent;

mod menu_bar;
mod numbered_marks;

fn named(key: Named, modifiers: Modifiers) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key),
        modified_key: Key::Named(key),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

fn send_key(app: &mut App, key: Named, modifiers: Modifiers) {
    app.deliver(vec![Message::Key(app.id, Key::Named(key), modifiers)]);
}

fn search_fixture() -> App {
    let mut app = App::open_pdf("wishes.pdf", |path| numbered_packet(path, &[(612, 792); 3]));
    app.frame(TITLE_BAR, Size::new(1200., 700.), false);
    app.tell_pdf(PdfMessage::SearchChanged("alpha".into()));
    let target = prev_pdf::text::Hit::from(Rect::new(46., 185., 99., 200.));
    for page in [0, 1, 2] {
        app.tell_pdf(PdfMessage::SearchEvent(
            1,
            SearchEvent::Matches {
                page,
                hits: vec![target.clone()],
            },
        ));
        app.tell_pdf(PdfMessage::SearchEvent(
            1,
            SearchEvent::Progress {
                searched: page + 1,
                total: 3,
            },
        ));
        assert_eq!(app.viewer().search.current, Some(0));
    }
    assert_eq!(app.viewer().search.matches.len(), 3);
    app.shortcut(Action::Find);
    app
}

#[test]
fn pdf_search_escape_return_and_modal_ownership() {
    use pdf_window::Message as Pdf;
    use prev::pdf::viewer::editing::EditMessage;

    // One Escape clears the highlights and drops focus before the next key.
    let mut app = search_fixture();
    app.settle(vec![named(Named::Escape, Modifiers::empty()), typed("b")]);
    assert!(app.viewer().search.query.is_empty() && !app.pdf().search_focused());
    assert!(app.viewer().search.matches.is_empty() && app.viewer().page_matches(0).count() == 0);

    // 2. Modified Escape ignored; double Escape before redraw drops trailing key
    let mut app = search_fixture();
    app.settle(vec![named(Named::Escape, Modifiers::SHIFT)]);
    assert_eq!(app.viewer().search.query, "alpha");
    app.shortcut(Action::Find);
    app.settle(vec![
        named(Named::Escape, Modifiers::empty()),
        named(Named::Escape, Modifiers::empty()),
        typed("b"),
    ]);
    assert!(app.viewer().search.query.is_empty() && !app.pdf().search_focused());

    // 3. Return steps forward/backward; Page Tools owns Return when open
    let mut app = search_fixture();
    for (mods, expected) in [
        (Modifiers::SHIFT, 2),
        (Modifiers::empty(), 0),
        (Modifiers::SHIFT | Modifiers::ALT, 1),
    ] {
        app.settle(vec![named(Named::Enter, mods)]);
        assert_eq!(
            (app.viewer().current, app.viewer().search.current),
            (expected, Some(expected))
        );
    }
    app.send_pdf_batch(vec![
        Pdf::Overflow(Some(pdf_window::Bar::Main)),
        Pdf::PinPageTools,
    ]);
    app.shortcut(Action::Find);
    let before = app.viewer().current;
    let msgs = app.pass(&[named(Named::Enter, Modifiers::SHIFT)]);
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, Pdf::SearchReturn { previous: true })))
    );
    app.deliver(msgs);
    assert_eq!(app.viewer().current, before);

    // 4. Queued Shift+Return cannot navigate after an editor/dialog opens
    for owner in [
        Pdf::Menu(Some(pdf_window::Menu::Pages)),
        Pdf::PageInputChanged("2".into()),
        Pdf::NewSignature,
        Pdf::Viewer(PdfMessage::Editing(EditMessage::CreateContextText {
            page: 0,
            point: Point::new(80.0, 160.0),
            note: true,
        })),
        Pdf::ToggleNamePopover,
    ] {
        let mut app = search_fixture();
        let queued = app.pass(&[named(Named::Enter, Modifiers::SHIFT)]);
        assert!(
            queued
                .iter()
                .any(|m| matches!(m, Message::Pdf(_, Pdf::SearchReturn { previous: true })))
        );
        app.deliver(vec![Message::Pdf(app.doc(), owner)]);
        app.deliver(queued);
        assert_eq!(app.viewer().current, 0);
    }

    // 5. Settings captures keyboard & Ctrl+Tab without leaking into PDF search underneath
    let mut app = search_fixture();
    let prev_key = named(Named::Enter, Modifiers::SHIFT);
    let queued = app.pass(&[prev_key.clone(), named(Named::Escape, Modifiers::empty())]);
    assert!(
        queued
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, Pdf::SearchReturn { previous: true })))
    );
    app.deliver(vec![Message::Perform(app.id, Action::Settings)]);
    app.deliver(queued);
    let msgs = app.pass(&[typed("z"), prev_key]);
    assert!(!msgs.iter().any(|m| matches!(
        m,
        Message::Pdf(
            _,
            Pdf::Viewer(PdfMessage::SearchChanged(_)) | Pdf::SearchReturn { .. }
        )
    )));
    app.deliver(msgs);
    send_key(&mut app, Named::Tab, Modifiers::CTRL);
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::Reading);
    send_key(&mut app, Named::Tab, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::General);
    send_key(&mut app, Named::Escape, Modifiers::empty());
    assert!(!app.window().settings_open);
    assert_eq!(
        (app.viewer().search.query.as_str(), app.viewer().current),
        ("alpha", 0)
    );
}

#[test]
fn pending_delete_of_printed_page_two_prevents_immediate_copy_of_printed_page_three() {
    use iced::futures::{StreamExt, executor::block_on};
    let mut app = App::open_pdf("numbered.pdf", |path| {
        numbered_packet(path, &[(612, 792); 3])
    });
    assert_eq!(printed_numbers(&app), [1, 2, 3]);
    app.tell_pdf(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert_eq!(app.viewer().target_pages(), [1]);
    let doc = app.doc();
    let action = |a| Message::Pdf(doc, pdf_window::Message::PageAction(a));
    let deleting = app.prev.update(action(pdf_window::PageAction::Delete));
    assert!(app.viewer().page_change_pending());
    let copy = app.prev.update(action(pdf_window::PageAction::Copy));
    if let Some(mut stream) = iced_runtime::task::into_stream(copy) {
        while let Some(ev) = block_on(stream.next()) {
            assert!(!matches!(
                ev,
                iced_runtime::Action::Output(Message::Pdf(_, pdf_window::Message::PagesCopied(..)))
            ));
        }
    }
    assert_eq!(app.viewer().page_count(), 3);
    app.load(deleting);
    assert_eq!(printed_numbers(&app), [1, 3]);
    assert!(!app.viewer().page_change_pending());
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

fn ask(
    app: &mut App,
    name: &str,
    arguments: serde_json::Value,
) -> (
    iced::Task<Message>,
    std::sync::mpsc::Receiver<Result<serde_json::Value, prev::control::Error>>,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let call = prev::control::Call::local(
        "tools/call",
        serde_json::json!({ "name": name, "arguments": arguments }),
        move |result| tx.send(result).unwrap(),
    );
    let task = app.prev.run_tool_for_user(call, "assistant".into());
    (task, rx)
}

#[test]
fn assistant_notes_off_the_page_are_refused_with_its_size() {
    use prev_test_kit::formats::photo_fixture;
    use serde_json::json;
    fn sheet(app: &mut App) -> (prev_pdf::worker::DocumentHandle, PageSize, f32) {
        let doc = app.doc();
        if let Some(images) = app.prev.images_mut(doc) {
            let (_, viewer, scale) = images.agent_markup().unwrap();
            let viewer = viewer.unwrap();
            return (viewer.handle.clone(), viewer.info.page_sizes[0], scale);
        }
        let viewer = app.viewer();
        (viewer.handle.clone(), viewer.info.page_sizes[0], 1.0)
    }
    let mut photo = photo_fixture(false);
    let task = photo.prev.update(Message::Image(
        photo.doc(),
        image_window::Message::ToggleMarkup,
    ));
    photo.wait_for_load(task, "the photo's markup never opened", &|a| {
        matches!(
            &a.window().active_tab().content,
            Content::Document(Document { images: Some(images), .. })
                if images.agent_markup().is_some_and(|(_, viewer, _)| viewer.is_some())
        )
    });
    photo.settle(vec![]);
    for (what, mut app) in [("letter", open_numbered(&[(612, 792)])), ("photo", photo)] {
        let (handle, size, scale) = sheet(&mut app);
        let [width, height] =
            [size.width, size.height].map(|side| f64::from((side * scale).round()));
        let places = [
            (width + 288.0, height + 108.0, false),
            (-1.0, 60.0, false),
            (40.0, height + 2.0, false),
            (1e39, 60.0, false),
            (0.0, height - 1.0, true),
            (40.0, 60.0, true),
        ];
        for (x, y, fits) in places {
            let note = json!({"doc": app.doc().0, "page": 1, "x": x, "y": y, "text": "92"});
            let (task, answer) = ask(&mut app, "add_note", note);
            app.load(task);
            let answer = answer.recv_timeout(std::time::Duration::from_secs(30));
            match answer.unwrap() {
                Ok(_) => assert!(fits, "{what}: {x} {y}"),
                Err(error) => {
                    assert!(!fits, "{what}: {x} {y}: {}", error.message);
                    let sides = format!("{width} wide and {height} high");
                    assert!(error.message.contains(&sides), "{what}: {}", error.message);
                }
            }
        }
        let markup = iced::futures::executor::block_on(handle.markup(0)).unwrap();
        assert_eq!(markup.unwrap().annotations.len(), 2, "{what}");
    }
}

/// The assistant names a page by its number. While a page is being deleted, or
/// once it is gone, that number is another page's: say so and mark nothing.
#[test]
fn assistant_marks_never_claim_success_across_a_page_change() {
    use prev_pdf::engine::Engine;
    use serde_json::json;
    let notes = |app: &mut App| -> Vec<(usize, String)> {
        let reopened = app.saved_and_reopened();
        assert_eq!(printed_numbers(&reopened), [2, 3]);
        let file = prev_pdf::mupdf_engine::MupdfEngine
            .open(reopened.pdf().path())
            .unwrap();
        (0..2)
            .flat_map(|page| {
                let marks = file.annotations(page).unwrap();
                marks.into_iter().map(move |mark| (page, mark.contents))
            })
            .collect()
    };
    for change in ["still running", "finished during the search"] {
        let mut app = open_numbered(&[(612, 792); 3]);
        let doc = app.doc().0;
        let note = json!({"doc": doc, "page": 2, "x": 40, "y": 60, "text": "92/100"});
        let highlight = json!({"doc": doc, "page": 2, "box": [0, 0, 612, 792]});
        let delete = Message::Pdf(
            app.doc(),
            pdf_window::Message::PageAction(pdf_window::PageAction::Delete),
        );
        let mut asked = Vec::new();
        if change == "still running" {
            let deleting = app.prev.update(delete);
            assert!(app.viewer().page_change_pending());
            asked.push(ask(&mut app, "add_note", note.clone()));
            asked.push(ask(&mut app, "highlight", highlight));
            app.load(deleting);
        } else {
            asked.push(ask(&mut app, "highlight", highlight));
            let deleting = app.prev.update(delete);
            app.load(deleting);
        }
        assert!(!app.viewer().page_change_pending());
        for (task, answer) in asked {
            app.load(task);
            let answer = answer.recv_timeout(std::time::Duration::from_secs(5));
            let told = answer.unwrap().expect_err(change).message;
            assert!(
                told.contains("Wait for the page change"),
                "{change}: {told}"
            );
        }
        assert_eq!(notes(&mut app), [], "{change}");

        // Asked again once the pages have settled, the note is made.
        let (task, answer) = ask(&mut app, "add_note", note);
        app.load(task);
        assert!(answer.recv().unwrap().is_ok());
        assert_eq!(notes(&mut app), [(1, "92/100".into())], "{change}");
    }
}

#[test]
fn start_search_photo_arrows_and_markdown_popovers_route_keyboard() {
    use crate::app::save_tests::Driver;
    use std::time::Duration;

    // 1. Start search routes arrows and Return to filtered recents
    let mut app = App::open("seed.md", |p| std::fs::write(p, "seed").unwrap());
    start_with_forty(&mut app);
    app.shortcut(Action::Find);
    app.settle(["s", "t", "u", "d", "e", "n", "t"].map(typed).to_vec());
    assert_eq!(app.prev.start_mut(app.id).unwrap().query, "student");
    send_key(&mut app, Named::ArrowDown, Modifiers::empty());
    let target = app
        .prev
        .start_mut(app.id)
        .unwrap()
        .selected
        .clone()
        .unwrap();
    let opening = app.prev.update(Message::Key(
        app.id,
        Key::Named(Named::Enter),
        Modifiers::empty(),
    ));
    app.load(opening);
    let (_, win) = app
        .prev
        .windows
        .iter()
        .find(|(id, _)| **id != app.id)
        .expect("opened file");
    let Content::Document(doc) = &win.active_tab().content else {
        panic!("expected document")
    };
    assert_eq!(doc.path, target.canonicalize().unwrap());

    // 2. Photo/SVG arrow navigation blocked under Settings and resumes after Escape
    let temp = crate::app::test_folder();
    let (photo, svg) = (
        temp.path().join("first.png"),
        temp.path().join("second.svg"),
    );
    ::image::RgbaImage::new(4, 4).save(&photo).unwrap();
    std::fs::write(
        &svg,
        "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='20'/>",
    )
    .unwrap();
    let [photo, svg] = [photo, svg].map(|p| p.canonicalize().unwrap());
    let mut driver = Driver::new();
    // Keep both pictures in one filmstrip. Tabs split mixed formats.
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![
        photo.clone(),
        svg.clone(),
    ])));
    assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
    let doc = driver.prev.tab_showing(&photo).unwrap();
    assert_eq!(driver.prev.tab_showing(&svg), Some(doc));
    let (id, _) = driver.prev.locate(doc).unwrap();
    let key = |k| Message::Key(id, Key::Named(k), Modifiers::empty());
    driver.send(Message::Perform(id, Action::Settings));
    driver.send(key(Named::ArrowRight));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), photo);
    driver.send(key(Named::Escape));
    driver.send(key(Named::ArrowRight));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), svg);
    driver.send(key(Named::ArrowLeft));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), photo);

    // 3. Markdown context popover dismisses on zoom and tips dismisses on Escape
    let mut md = App::open("Notes.md", |p| {
        std::fs::write(p, "# Section One\n\nParagraph text.\n").unwrap()
    });
    let doc = md.doc();
    let _ = md.prev.update(Message::Markdown(
        doc,
        prev::markdown::Message::Context(Some(iced::Point::new(40., 40.))),
    ));
    let _ = md
        .prev
        .update(Message::Markdown(doc, prev::markdown::Message::ZoomIn));
    assert!(!md.prev.markdown_mut(doc).unwrap().context_open());
    let _ = md
        .prev
        .update(Message::Markdown(doc, prev::markdown::Message::Tips(true)));
    assert!(md.prev.markdown_mut(doc).unwrap().tips_open());
    md.shortcut(Action::Escape);
    assert!(!md.prev.markdown_mut(doc).unwrap().tips_open());
    md.shortcut(Action::Contents);
    md.shortcut(Action::HideSidebar);
}

#[test]
fn menu_bar_guards_settings_zero_windows_and_per_view_state() {
    let mut app = App::open_pdf("Guarded.pdf", five_pages);
    let (initial_page, initial_zoom) = (app.viewer().current, app.viewer().layout.zoom);
    assert!(!app.pdf().markup_bar_shown());
    app.deliver(vec![Message::Perform(app.id, Action::Settings)]);
    assert!(app.window().settings_open);
    for action in [
        Action::NextPage,
        Action::ZoomIn,
        Action::ShowMarkup,
        Action::RotateRight,
        Action::ToggleBookmark,
    ] {
        app.deliver(vec![Message::External(External::Menu(action))]);
    }
    assert!(app.window().settings_open && !app.pdf().markup_bar_shown());
    assert_eq!(
        (app.viewer().current, app.viewer().layout.zoom),
        (initial_page, initial_zoom)
    );
    send_key(&mut app, Named::Escape, Modifiers::empty());
    assert!(!app.window().settings_open);
    app.deliver(vec![Message::External(External::Menu(Action::ShowMarkup))]);
    assert!(app.pdf().markup_bar_shown());

    let mut prev = crate::app::tests::bare(false);
    let z = prev.menu_state();
    assert!(
        !z.has_window
            && z.enabled_for("settings")
            && z.enabled_for("new-tab")
            && !z.enabled_for("print")
    );
    let _ = prev.update(Message::External(External::Menu(Action::Settings)));
    let (&win_id, window) = prev.windows.iter().next().unwrap();
    assert!(window.settings_open);
    let st = prev.menu_state();
    assert!(st.settings_open && !st.enabled_for("rotate-right") && st.enabled_for("settings"));
    let _ = prev.update(Message::CloseSettings(win_id));

    let pdf_state = App::open_pdf("MenuState.pdf", five_pages).prev.menu_state();
    assert!(
        pdf_state.save
            && pdf_state.rotate
            && pdf_state.customize_toolbar
            && pdf_state.tips
            && !pdf_state.adjust_color
    );

    let md_state = App::open("Outline.md", |p| {
        std::fs::write(p, "# Heading\n\nBody text.\n").unwrap()
    })
    .prev
    .menu_state();
    assert!(md_state.contents && !md_state.hide_sidebar && md_state.find && md_state.tips);
    assert!(
        !md_state.save && !md_state.rotate && !md_state.adjust_color && !md_state.customize_toolbar
    );
}

#[test]
fn file_save_undo_and_redo_are_available_for_markdown_typing() {
    let mut md = App::open("Typed.md", |p| {
        std::fs::write(p, "# Notes\n\nBody.\n").unwrap()
    });
    let doc = md.doc();
    let path = md.prev.markdown_mut(doc).unwrap().path().to_path_buf();
    assert!(!md.prev.menu_state().save);
    md.deliver(vec![
        Message::Markdown(doc, prev::markdown::Message::ToggleEdit),
        Message::Markdown(
            doc,
            prev::markdown::Message::EditAction(iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert('!'),
            )),
        ),
    ]);
    assert!(md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let st = md.prev.menu_state();
    assert!(
        st.save && st.enabled_for("save") && st.edits.undo.is_some() && st.edits.redo.is_none()
    );

    md.deliver(vec![Message::External(External::Menu(Action::Undo))]);
    assert!(!md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let st = md.prev.menu_state();
    assert!(
        st.edits.redo.is_some() && st.enabled_for("redo") && st.edits.undo.is_none() && !st.save
    );
    md.deliver(vec![Message::External(External::Menu(Action::Redo))]);
    assert!(md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    assert!(md.prev.menu_state().edits.undo.is_some() && md.prev.menu_state().edits.redo.is_none());

    md.held = Some(Held::new());
    md.deliver(vec![Message::External(External::Menu(Action::Save))]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while md.prev.markdown_mut(doc).unwrap().has_unsaved_edits()
        && std::time::Instant::now() < deadline
    {
        let held = md.held.as_mut().unwrap();
        held.pool.run_until_stalled();
        let mut back = Vec::new();
        while let Ok(action) = held.receiver.try_recv() {
            if let iced_runtime::Action::Output(msg) = action {
                back.push(msg);
            }
        }
        md.deliver(back);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains('!') && text.contains("# Notes"), "{text:?}");
    assert!(!md.prev.markdown_mut(doc).unwrap().has_unsaved_edits() && !md.prev.menu_state().save);
}
