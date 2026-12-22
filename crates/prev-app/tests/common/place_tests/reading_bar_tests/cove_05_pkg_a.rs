//! Cove 0.5 Package A, through the real widget tree and isolated stores.

include!("notes_driver.rs");
use pdf_window::ContextTarget;
use prev_store::settings::ColorChoice;

#[test]
fn cove_05_color_modes_choose_the_seed_and_preserve_the_reading_paper() {
    let mut app = App::open_pdf("Color check.pdf", five_pages);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.settings.appearance = Appearance::Dark;
    app.prev.system_accent = Some(Color::from_rgb8(0, 120, 212));
    app.prev.refresh_theme();
    let scheme = |app: &App| ui::Scheme::of(&app.prev.theme);
    assert_eq!(scheme(&app).chrome.into_rgba8(), [37, 34, 32, 255]);
    let cove_dark_primary = scheme(&app).primary.into_rgba8();
    let paper = ui::reading::paper(&app.prev.theme).background;
    app.deliver(vec![Message::ColorChoiceSelected(ColorChoice::System)]);
    assert_ne!(scheme(&app).primary.into_rgba8(), cove_dark_primary);
    // System Accent keeps neutral graphite surfaces (never tinted with the blue accent).
    assert_eq!(scheme(&app).chrome.into_rgba8(), [34, 35, 38, 255]);
    assert_ne!(ui::reading::paper(&app.prev.theme).background, paper);
    app.deliver(vec![
        Message::AppearanceSelected(Appearance::Light),
        Message::ColorChoiceSelected(ColorChoice::Custom),
        Message::AccentSlotClicked(0, "#43A047".to_owned()),
    ]);
    let accent = scheme(&app).primary;
    assert!(accent.g > accent.r && accent.g > accent.b);
    app.deliver(vec![Message::ColorChoiceSelected(ColorChoice::Cove)]);
    assert_eq!(
        scheme(&app).outline_variant.into_rgba8(),
        [224, 217, 206, 255]
    );
}

#[test]
fn cove_05_heading_hover_hugs_the_filename_and_still_selects_the_number() {
    load_toolbar_picture_fonts();
    let mut app = fixture(900.);
    let name = label_bounds(&mut app, "Coastal survey.pdf").unwrap();
    let page = label_bounds(&mut app, "Page").unwrap();
    let suffix = label_bounds(&mut app, "of 12").unwrap();
    for dark in [false, true] {
        app.pointer = mouse::Cursor::Unavailable;
        app.mouse(mouse::Event::CursorLeft);
        let rest = reading_image(&mut app, dark);
        move_pointer(&mut app, page.center());
        let hover = reading_image(&mut app, dark);
        move_pointer(&mut app, name.center());
        let name_hover = reading_image(&mut app, dark);
        let x = (name.x * 2.).round() as u32 - 4;
        // Separates the name from the editable page control.
        let title_y = (name.center_y() * 2.).round() as u32;
        let page_y = (page.center_y() * 2.).round() as u32;
        assert_ne!(name_hover.get_pixel(x, title_y), rest.get_pixel(x, title_y));
        assert_eq!(name_hover.get_pixel(x, page_y), rest.get_pixel(x, page_y));
        assert_eq!(hover.get_pixel(x, title_y), rest.get_pixel(x, title_y));
        assert_eq!(hover.get_pixel(x, page_y), rest.get_pixel(x, page_y));
        assert_eq!(label_bounds(&mut app, "Coastal survey.pdf"), Some(name));
        assert_eq!(label_bounds(&mut app, "Page"), Some(page));
    }
    let messages = click_at(&mut app, suffix.center_x(), suffix.center_y());
    assert!(
        matches!(messages.as_slice(), [Pdf::PageInputFocused]),
        "{messages:?}"
    );
    app.send_pdf(Pdf::PageInputFocused);
    app.settle(vec![typed("3"), named_key(keyboard::key::Named::Enter)]);
    assert_eq!(
        app.viewer().current,
        2,
        "the page field selected the old value"
    );
}

#[test]
fn cove_05_note_card_expands_in_place_and_its_page_link_navigates() {
    let mut app = notes();
    let before = app.viewer().view;
    let link = label_bounds(&mut app, "Page 3").unwrap();
    let collapsed = label_bounds(&mut app, "more").unwrap();
    let messages = click_at(&mut app, collapsed.center_x(), collapsed.center_y());
    assert!(
        matches!(messages.as_slice(), [Pdf::NoteCardPressed(2, id, _), Pdf::NoteCardReleased(2, released)] if id == "note-b" && released == id),
        "{messages:?}"
    );
    for message in messages {
        app.send_pdf(message);
    }
    let expanded = label_bounds(&mut app, NOTE_B).unwrap();
    assert!(expanded.height > 72.);
    assert!(label_bounds(&mut app, "Page 3").unwrap().y > link.y);
    assert_eq!(app.viewer().view, before);
    assert!(
        matches!(click_label(&mut app, "Page 3").as_slice(), [Pdf::ShowAnnotation(2, id)] if id == "note-b")
    );
    app.send_pdf(Pdf::ShowAnnotation(2, "note-b".to_owned()));
    assert_eq!(app.viewer().current, 2);

    // The pencil reaches the existing on-page editor using the original ID.
    app.send_pdf(Pdf::EditSidebarNote(0, "note-a".to_owned()));
    finish(&mut app);
    let edit = app.viewer().edit.text.as_ref().unwrap();
    assert_eq!(edit.page, 0);
    assert_eq!(edit.annotation.id, "note-a");
    assert_eq!(edit.content.text().trim_end(), NOTE_A);
}

#[test]
fn cove_05_secondary_presses_stay_on_the_clicked_widget() {
    let mut app = notes();
    let card = label_bounds(&mut app, "Page 1").unwrap().center();
    app.pointer = mouse::Cursor::Available(card);
    for button in [mouse::Button::Right, mouse::Button::Left] {
        if button == mouse::Button::Left {
            let _ = app.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(
                Modifiers::CTRL,
            ))]);
        }
        let out = app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ]);
        assert!(
            matches!(out.as_slice(), [Message::Pdf(_, Pdf::SidebarContext(ContextTarget::Note(0, id), at))] if id == "note-a" && *at == card),
            "{out:?}"
        );
    }
    let _ = app.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::empty(),
    ))]);
    let name = label_bounds(&mut app, "GEOG 210 Field Guide.pdf")
        .unwrap()
        .center();
    app.pointer = mouse::Cursor::Available(name);
    let out = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Right,
    ))]);
    assert!(
        matches!(out.as_slice(), [Message::Pdf(_, Pdf::SidebarContext(ContextTarget::Toolbar, at))] if *at == name),
        "{out:?}"
    );
}

#[test]
fn cove_05_opening_notes_without_typing_leaves_trailing_newlines_untouched() {
    use iced::widget::text_editor::{Action as TextAction, Edit as TextEditAction};
    use prev::pdf::viewer::editing::EditMessage;

    let mut app = pdf_fixture_with(960., "Graded packet.pdf", |path| {
        numbered_packet(path, &[(612, 792); 4]);
        let mut pdf = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
        for (page, id, contents) in [(0, "n1", "Grade A\n"), (1, "n2", "Grade B")] {
            let mut note = Annotation::new(id, Kind::Note, Rect::new(80., 114., 104., 138.));
            note.contents = contents.into();
            pdf.add_annotation(page, &note, None).unwrap();
        }
        std::fs::write(path, pdf.save().unwrap()).unwrap();
    });
    app.send_pdf(Pdf::ShowSidebar(Some(Sidebar::Notes)));
    finish(&mut app);

    for (page, id) in [(0, "n1"), (1, "n2")] {
        assert_eq!(app.pdf().edits(), 0);
        app.send_pdf(Pdf::EditSidebarNote(page, id.to_owned()));
        finish(&mut app);
    }
    assert_eq!(app.pdf().edits(), 0);

    // Deliberate typing in note 2 still commits cleanly.
    app.send_pdf_batch(vec![
        Pdf::Edit(EditMessage::TextAction(TextAction::Edit(
            TextEditAction::Insert('+'),
        ))),
        Pdf::Edit(EditMessage::CommitText),
    ]);
    finish(&mut app);
    assert_ne!(app.pdf().edits(), 0);

    let check_path = app._dir.path().join("reopened.pdf");
    let out = check_path.clone();
    iced::futures::executor::block_on(app.viewer().handle.save(Box::new(move |bytes| {
        std::fs::write(&out, bytes).map_err(|e| e.to_string())
    })))
    .unwrap()
    .unwrap();
    let saved = prev_pdf::mupdf_engine::MupdfEngine
        .open(&check_path)
        .unwrap();
    for (page, id, expected) in [(0, "n1", "Grade A\n"), (1, "n2", "+Grade B")] {
        let note = saved
            .annotations(page)
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap();
        assert_eq!(note.contents, expected);
    }
}
