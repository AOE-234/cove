use super::*;
use prev_test_kit::formats::*;
use image_window::Message as I;

fn open_markup(app: &mut App) {
    send_image(app, I::ToggleMarkup);
    let start = Instant::now();
    while !app.prev.images_mut(app.doc()).unwrap().markup_ready_shown() {
        pump(app);
        assert!(start.elapsed() < Duration::from_secs(15), "waiting for photo markup");
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn ui_invariant_photo_save_row_describes_the_destination() {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;

    load_test_fonts();
    let mut app = photo_fixture(false);
    send_image(&mut app, I::ToggleOverflow);
    assert!(label_bounds(&mut app, "Save").is_some());
    assert!(label_bounds(&mut app, "Save Copy…").is_none());
    toolbar_click_label(&mut app, "Image Display");
    assert!(label_bounds(&mut app, "Inspector").is_some());
    drop(app);

    let mut app = photo_fixture(false);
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
    let mut heic = photo_fixture(true);
    send_image(&mut heic, I::Edit(image_window::Edit::RotateLeft));
    finish(&mut heic);
    send_image(&mut heic, I::ToggleOverflow);
    for photo in [&mut app, &mut heic] {
        assert!(label_bounds(photo, "Save").is_none());
        let row = label_bounds(photo, "Save Copy…").expect("exporting a copy");
        move_pointer(photo, row.center());
        photo.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        // Inspect the command without running a native save dialog.
        let sent = photo.pass(&[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        assert!(sent.iter().any(|m| matches!(m, Message::Image(_, I::Save))));
    }
}

#[test]
fn ui_invariant_photo_note_warning_before_close_and_export() {
    use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
    use prev_pdf::annotation::{Annotation, Kind, new_id};

    load_test_fonts();
    let mut app = photo_fixture(false);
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
    app.send(Message::CloseRequested(app.id));
    let warning = |app: &mut App| {
        laid_out_labels(app)
            .into_iter()
            .any(|(text, _)| text.contains("note icons") && text.contains("note text"))
    };
    let close = warning(&mut app);
    send_image(&mut app, I::Close(image_window::CloseChoice::Export));
    let export = warning(&mut app);
    assert!(
        close && export,
        "note warning on close {close}, export {export}"
    );
}
