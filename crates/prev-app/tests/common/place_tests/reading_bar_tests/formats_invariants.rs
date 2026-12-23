use super::*;
use image_window::Message as I;
use prev_test_kit::formats::*;

fn open_markup(app: &mut App) {
    send_image(app, I::ToggleMarkup);
    let start = Instant::now();
    while !app.prev.images_mut(app.doc()).unwrap().markup_ready_shown() {
        pump(app);
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "waiting for photo markup"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn ui_invariant_photo_save_row_describes_the_destination() {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    load_test_fonts();
    let mut app = photo_fixture();
    send_image(&mut app, I::ToggleOverflow);
    assert!(label_bounds(&mut app, "Save").is_some());
    assert!(label_bounds(&mut app, "Save Copy…").is_none());
    // at the menu's top level, without opening Image Display.
    assert!(label_bounds(&mut app, "Inspector").is_some());
    drop(app);

    let mut app = photo_fixture();
    open_markup(&mut app);
    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(25., 34., 140., 73.));
    annotation.contents = "Grade B".into();
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        ),
    );
    finish(&mut app);
    send_image(&mut app, I::ToggleMarkup);
    finish(&mut app);
    send_image(&mut app, I::ToggleOverflow);
    assert!(app.prev.images_mut(app.doc()).unwrap().can_save_current());
    let coral = include_bytes!("../../corpus_tests/coral.heic");
    let mut heic = App::open_with(
        "Lab bench.heic",
        |path| std::fs::write(path, coral).unwrap(),
        held,
    );
    heic.frame(TITLE_BAR, Size::new(1040., 780.), false);
    finish(&mut heic);
    send_image(&mut heic, I::Edit(image_window::Edit::RotateLeft));
    finish(&mut heic);
    send_image(&mut heic, I::ToggleOverflow);
    for (photo, action, other) in [
        (&mut app, "Save Copy…", "Save"),
        (&mut heic, "Save", "Save Copy…"),
    ] {
        assert!(label_bounds(photo, other).is_none());
        let row = label_bounds(photo, action).expect("photo save command");
        move_pointer(photo, row.center());
        photo.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        // Inspect the command without running a native save dialog.
        let sent = photo.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        assert!(sent.iter().any(|m| matches!(m, Message::Image(_, I::Save))));
    }
}

#[test]
fn ui_invariant_photo_note_warning_before_close_and_export() {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};

    load_test_fonts();
    let mut app = photo_fixture();
    open_markup(&mut app);
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(25., 34., 39., 48.));
    note.contents = "Photo Note".into();
    send_image(
        &mut app,
        I::Markup(
            1,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation: note,
            }))),
        ),
    );
    finish(&mut app);
    let warning = |app: &mut App| {
        laid_out_labels(app).into_iter().any(|(text, _)| {
            text.contains("note icons")
                && text.contains("note text")
                && !text.contains("before closing")
        })
    };
    send_image(&mut app, I::Export);
    assert!(warning(&mut app), "direct Export should not assume a close");
    send_image(&mut app, I::ExportCancel);
    app.send(Message::CloseRequested(app.id));
    let close = warning(&mut app);
    send_image(&mut app, I::Close(image_window::CloseChoice::Export));
    let export = warning(&mut app);
    assert!(
        close && export,
        "note warning on close {close}, export {export}"
    );
}

#[test]
fn ui_invariant_photo_pen_panel_changes_the_next_stroke() {
    load_test_fonts();
    let mut app = App::open_with("Photo.png", ImageFixture::lake, held);
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    open_markup(&mut app);
    let pen = prev::fl!("reading-pen");
    toolbar_click_label(&mut app, &pen);
    toolbar_click_label(&mut app, &pen);
    toolbar_click(&mut app, iced::Point::new(359., 142.)); // Blue
    toolbar_click_label(&mut app, &prev::fl!("markup-pen-bold"));
    toolbar_click_label(&mut app, &pen);
    drag(
        &mut app,
        iced::Point::new(370., 355.),
        iced::Point::new(540., 390.),
    );
    finish(&mut app);
    let photo = app.prev.images_mut(app.doc()).unwrap();
    let viewer = photo.agent_markup().unwrap().1.unwrap();
    let stroke = &viewer.markup[&0].annotations[0];
    assert_eq!(
        (
            stroke.style.color.unwrap().channels(),
            stroke.style.line_width
        ),
        ([0, 122, 255], 4.)
    );
}
