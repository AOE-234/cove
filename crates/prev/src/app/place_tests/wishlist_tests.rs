use super::*;
use iced::keyboard::key::Named;
use prev_pdf::worker::SearchEvent;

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
        // The worker signals progress after reporting the page's matches
        // and whether its picture also needs to be read.
        app.tell_pdf(PdfMessage::SearchEvent(
            1,
            SearchEvent::Progress {
                searched: page + 1,
                total: 3,
            },
        ));
        assert_eq!(app.pdf().viewer().unwrap().search.current, Some(0));
    }
    assert_eq!(app.pdf().viewer().unwrap().search.matches.len(), 3);
    app.shortcut(Action::Find);
    app
}

#[test]
fn escape_clears_pdf_highlights_and_the_input_buffer_before_the_next_key_in_the_same_batch() {
    let mut app = search_fixture();
    let events = [named(Named::Escape, Modifiers::empty()), typed("b")];
    let messages = app.pass(&events);
    let mut queries = Vec::new();
    for message in messages {
        if let Message::Pdf(_, pdf_window::Message::Viewer(PdfMessage::SearchChanged(query))) =
            &message
        {
            queries.push(query.clone());
        }
        app.deliver(vec![message]);
        if queries == [""] {
            let viewer = app.pdf().viewer().unwrap();
            assert!(viewer.search.matches.is_empty());
            assert_eq!(viewer.page_matches(0).count(), 0);
        }
    }
    assert_eq!(queries, ["", "b"]);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "b");
    assert!(app.pdf().search_focused());

    app.settle(vec![named(Named::Escape, Modifiers::empty())]);
    assert!(app.pdf().search_focused());
    app.settle(vec![named(Named::Escape, Modifiers::empty())]);
    assert!(!app.pdf().search_focused());
}

#[test]
fn pdf_return_steps_both_ways_and_page_tools_owns_the_key_when_open() {
    let mut app = search_fixture();
    assert_eq!(app.pdf().viewer().unwrap().current, 0);
    app.settle(vec![named(Named::Enter, Modifiers::SHIFT)]);
    assert_eq!(app.pdf().viewer().unwrap().current, 2);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(2));
    app.settle(vec![named(Named::Enter, Modifiers::empty())]);
    assert_eq!(app.pdf().viewer().unwrap().current, 0);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(0));
    app.settle(vec![named(Named::Enter, Modifiers::SHIFT | Modifiers::ALT)]);
    assert_eq!(app.pdf().viewer().unwrap().current, 1);
    assert_eq!(app.pdf().viewer().unwrap().search.current, Some(1));

    app.deliver(vec![
        Message::Pdf(
            app.doc(),
            pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
        ),
        Message::Pdf(app.doc(), pdf_window::Message::PinPageTools),
    ]);
    // Even if Find restored the text field's focus, the open menu owns Return.
    app.shortcut(Action::Find);
    let before = app.pdf().viewer().unwrap().current;
    let messages = app.pass(&[named(Named::Enter, Modifiers::SHIFT)]);
    assert!(!messages.iter().any(|message| matches!(
        message,
        Message::Pdf(_, pdf_window::Message::SearchReturn { previous: true })
    )));
    app.deliver(messages);
    assert_eq!(app.pdf().viewer().unwrap().current, before);
}

#[test]
fn pdf_search_ignores_modified_escape_and_two_plain_escapes_work_before_redraw() {
    let mut app = search_fixture();
    app.settle(vec![named(Named::Escape, Modifiers::SHIFT)]);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "alpha");

    app.shortcut(Action::Find);
    app.settle(vec![
        named(Named::Escape, Modifiers::empty()),
        named(Named::Escape, Modifiers::empty()),
        typed("b"),
    ]);
    assert!(app.pdf().viewer().unwrap().search.query.is_empty());
    assert!(!app.pdf().search_focused());
}

#[test]
fn a_queued_shift_return_cannot_navigate_after_a_pdf_editor_or_dialog_opens() {
    use pdf_window::Message as Pdf;
    use prev::pdf::viewer::editing::EditMessage;
    use prev_pdf::geometry::Point;

    let owners = [
        Pdf::Menu(Some(pdf_window::Menu::Pages)),
        Pdf::PageInputChanged("2".into()),
        Pdf::NewSignature,
        Pdf::Viewer(PdfMessage::Editing(EditMessage::CreateContextText {
            page: 0,
            point: Point::new(80.0, 160.0),
            note: true,
        })),
        #[cfg(target_os = "macos")]
        Pdf::ToggleNamePopover,
    ];
    for owner in owners {
        let mut app = search_fixture();
        let queued = app.pass(&[named(Named::Enter, Modifiers::SHIFT)]);
        assert!(queued.iter().any(|message| matches!(
            message,
            Message::Pdf(_, Pdf::SearchReturn { previous: true })
        )));
        app.deliver(vec![Message::Pdf(app.doc(), owner)]);
        app.deliver(queued);
        assert_eq!(app.pdf().viewer().unwrap().current, 0);
    }
}

#[test]
fn pending_delete_of_printed_page_two_prevents_immediate_copy_of_printed_page_three() {
    let mut app = App::open_pdf("numbered.pdf", |path| {
        numbered_packet(path, &[(612, 792); 3])
    });
    assert_eq!(printed_numbers(&app), [1, 2, 3]);
    app.tell_pdf(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    assert_eq!(app.pdf().viewer().unwrap().target_pages(), [1]);
    let doc = app.doc();
    let action = |action| Message::Pdf(doc, pdf_window::Message::PageAction(action));
    let deleting = app.prev.update(action(pdf_window::PageAction::Delete));
    assert!(app.pdf().viewer().unwrap().page_change_pending());
    use iced::futures::{StreamExt, executor::block_on};
    let copy = app.prev.update(action(pdf_window::PageAction::Copy));
    if let Some(mut stream) = iced_runtime::task::into_stream(copy) {
        while let Some(event) = block_on(stream.next()) {
            assert!(!matches!(
                event,
                iced_runtime::Action::Output(Message::Pdf(_, pdf_window::Message::PagesCopied(..)))
            ));
        }
    }
    assert_eq!(app.pdf().viewer().unwrap().page_count(), 3);
    app.load(deleting);
    assert_eq!(printed_numbers(&app), [1, 3]);
    assert!(!app.pdf().viewer().unwrap().page_change_pending());
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

#[test]
fn settings_keyboard_switches_tabs_without_typing_into_the_pdf_search_underneath() {
    let mut app = search_fixture();
    let previous = named(Named::Enter, Modifiers::SHIFT);
    let queued = app.pass(&[previous.clone(), named(Named::Escape, Modifiers::empty())]);
    assert!(queued.iter().any(|message| matches!(
        message,
        Message::Pdf(_, pdf_window::Message::SearchReturn { previous: true })
    )));
    app.deliver(vec![Message::Perform(app.id, Action::Settings)]);
    app.deliver(queued);
    let messages = app.pass(&[typed("z"), previous]);
    assert!(!messages.iter().any(|message| matches!(
        message,
        Message::Pdf(
            _,
            pdf_window::Message::Viewer(PdfMessage::SearchChanged(_))
                | pdf_window::Message::SearchReturn { .. }
        )
    )));
    app.deliver(messages);
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::Tab),
        Modifiers::CTRL,
    )]);
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::Reading);
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::Tab),
        Modifiers::CTRL | Modifiers::SHIFT,
    )]);
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::General);
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::Escape),
        Modifiers::empty(),
    )]);
    assert!(!app.prev.windows[&app.id].settings_open);
    assert_eq!(app.pdf().viewer().unwrap().search.query, "alpha");
    assert_eq!(app.pdf().viewer().unwrap().current, 0);
}

#[test]
fn the_start_search_routes_arrows_and_return_to_the_filtered_recent_files() {
    let mut app = App::open("seed.md", |path| std::fs::write(path, "seed").unwrap());
    start_with_forty(&mut app);
    app.shortcut(Action::Find);
    app.settle(["s", "t", "u", "d", "e", "n", "t"].map(typed).to_vec());
    assert_eq!(app.prev.start_mut(app.id).unwrap().query, "student");
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::ArrowDown),
        Modifiers::empty(),
    )]);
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
    let (_, window) = app
        .prev
        .windows
        .iter()
        .find(|(id, _)| **id != app.id)
        .expect("Return opens the selected recent file");
    let Content::Document(document) = &window.active_tab().content else {
        panic!("expected a document");
    };
    assert_eq!(document.path, target.canonicalize().unwrap());
}

#[test]
fn photo_and_svg_arrow_navigation_stays_under_keyboard_control_after_settings() {
    use crate::app::save_tests::Driver;
    use std::time::Duration;

    let temp = tempfile::tempdir().unwrap();
    let photo = temp.path().join("first.png");
    let svg = temp.path().join("second.svg");
    ::image::RgbaImage::new(4, 4).save(&photo).unwrap();
    std::fs::write(
        &svg,
        "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='20'/>",
    )
    .unwrap();
    let [photo, svg] = [photo, svg].map(|path| path.canonicalize().unwrap());

    let mut driver = Driver::new();
    driver.send(Message::External(External::OpenPaths(vec![
        photo.clone(),
        svg.clone(),
    ])));
    assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
    let doc = driver.prev.tab_showing(&photo).unwrap();
    assert_eq!(driver.prev.tab_showing(&svg), Some(doc));
    let (id, _) = driver.prev.locate(doc).unwrap();
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), photo);
    let key = |key| Message::Key(id, Key::Named(key), Modifiers::empty());
    driver.send(Message::Perform(id, Action::Settings));
    driver.send(key(Named::ArrowRight));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), photo);
    driver.send(key(Named::Escape));
    driver.send(key(Named::ArrowRight));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), svg);
    driver.send(key(Named::ArrowLeft));
    assert_eq!(driver.prev.images_mut(doc).unwrap().current_path(), photo);
}

#[cfg(target_os = "macos")]
#[test]
fn menu_bar_cannot_mutate_hidden_document_while_settings_is_open() {
    let mut app = App::open_pdf("Guarded.pdf", five_pages);
    let initial_page = app.pdf().viewer().unwrap().current;
    let initial_zoom = app.pdf().viewer().unwrap().layout.zoom;
    assert!(!app.pdf().markup_bar_shown());

    app.deliver(vec![Message::Perform(app.id, Action::Settings)]);
    assert!(app.prev.windows[&app.id].settings_open);

    for action in [
        Action::NextPage,
        Action::ZoomIn,
        Action::ShowMarkup,
        Action::RotateRight,
        Action::ToggleBookmark,
    ] {
        app.deliver(vec![Message::External(External::Menu(action))]);
    }
    assert!(app.prev.windows[&app.id].settings_open);
    assert_eq!(app.pdf().viewer().unwrap().current, initial_page);
    assert_eq!(app.pdf().viewer().unwrap().layout.zoom, initial_zoom);
    assert!(!app.pdf().markup_bar_shown());

    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::Escape),
        Modifiers::empty(),
    )]);
    assert!(!app.prev.windows[&app.id].settings_open);
    app.deliver(vec![Message::External(External::Menu(Action::ShowMarkup))]);
    assert!(app.pdf().markup_bar_shown());
}

#[cfg(target_os = "macos")]
#[test]
fn menu_bar_settings_with_zero_windows_and_dynamic_menu_state_per_view() {
    let mut prev = crate::app::tests::bare(false);
    let zero_state = prev.menu_state();
    assert!(!zero_state.has_window);
    assert!(zero_state.enabled_for("settings"));
    assert!(zero_state.enabled_for("new-tab"));
    assert!(!zero_state.enabled_for("print"));

    let _ = prev.update(Message::External(External::Menu(Action::Settings)));
    assert_eq!(prev.windows.len(), 1);
    let (&win_id, window) = prev.windows.iter().next().unwrap();
    assert!(window.settings_open);
    let settings_state = prev.menu_state();
    assert!(settings_state.settings_open);
    assert!(!settings_state.enabled_for("rotate-right"));
    assert!(settings_state.enabled_for("settings"));
    let _ = prev.update(Message::CloseSettings(win_id));

    let pdf_app = App::open_pdf("MenuState.pdf", five_pages);
    let pdf_state = pdf_app.prev.menu_state();
    assert!(pdf_state.save);
    assert!(pdf_state.rotate);
    assert!(pdf_state.customize_toolbar);
    assert!(pdf_state.tips);
    assert!(!pdf_state.adjust_color);

    let md_app = App::open("Outline.md", |path| {
        std::fs::write(path, "# Heading\n\nBody text.\n").unwrap()
    });
    let md_state = md_app.prev.menu_state();
    assert!(md_state.contents);
    assert!(md_state.hide_sidebar);
    assert!(md_state.find);
    assert!(md_state.tips);
    assert!(!md_state.save);
    assert!(!md_state.rotate);
    assert!(!md_state.adjust_color);
    assert!(!md_state.customize_toolbar);
}

#[test]
fn markdown_and_photo_popovers_dismiss_on_actions_and_tips_escape() {
    let mut md = App::open("Notes.md", |path| {
        std::fs::write(path, "# Section One\n\nParagraph text.\n").unwrap()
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

/// Wish 175: typing into an open Markdown file makes File > Save available,
/// and choosing it writes the typing into the file; Edit > Undo and Redo
/// are available whenever they would act.
#[cfg(target_os = "macos")]
#[test]
fn file_save_undo_and_redo_are_available_for_markdown_typing() {
    let mut md = App::open("Typed.md", |path| {
        std::fs::write(path, "# Notes\n\nBody.\n").unwrap()
    });
    let doc = md.doc();
    let path = md.prev.markdown_mut(doc).unwrap().path().to_path_buf();
    assert!(!md.prev.menu_state().save, "nothing typed, nothing to save");
    md.deliver(vec![Message::Markdown(
        doc,
        prev::markdown::Message::ToggleEdit,
    )]);
    md.deliver(vec![Message::Markdown(
        doc,
        prev::markdown::Message::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    )]);
    assert!(md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let state = md.prev.menu_state();
    assert!(state.save, "File > Save is greyed out with unsaved typing");
    assert!(state.enabled_for("save"));
    assert!(state.undo, "Edit > Undo is greyed out with typing to undo");
    assert!(!state.redo, "nothing undone yet, nothing to redo");

    // Edit > Undo takes the typing back, and Redo is then available.
    md.deliver(vec![Message::External(External::Menu(Action::Undo))]);
    assert!(!md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let state = md.prev.menu_state();
    assert!(state.redo, "Edit > Redo is greyed out after an undo");
    assert!(state.enabled_for("redo"));
    assert!(!state.undo && !state.save);
    md.deliver(vec![Message::External(External::Menu(Action::Redo))]);
    assert!(md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    assert!(md.prev.menu_state().undo && !md.prev.menu_state().redo);

    // The save runs on as iced's runtime runs it: off the window, then
    // back with its outcome.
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
            if let iced_runtime::Action::Output(message) = action {
                back.push(message);
            }
        }
        md.deliver(back);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains('!') && text.contains("# Notes"), "{text:?}");
    assert!(!md.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    assert!(!md.prev.menu_state().save, "saved, so nothing left to save");
}
