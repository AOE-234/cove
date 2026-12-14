//! AppKit's termination request through the app's ordinary update path.
//! Headless: document work is real and AppKit replies are recorded.

use super::round2::{click_field, type_text};
use super::*;
use iced::futures::executor::block_on;
use prev_pdf::engine::ExportOptions;
use prev_pdf::worker::flatten;
use std::sync::mpsc;

const LIMIT: Duration = Duration::from_secs(5);

fn system_quit(driver: &mut Driver) {
    driver.send(Message::External(External::SystemQuitRequested));
}

fn wait_for(driver: &mut Driver, purpose: &str, done: impl FnMut(&Driver) -> bool) {
    assert!(
        driver.run_until(LIMIT, done),
        "timed out waiting for {purpose}"
    );
}

fn expect_reply(driver: &mut Driver, should_terminate: bool) {
    wait_for(driver, "the AppKit reply", |d| {
        !d.prev.system_quit_replies.is_empty()
    });
    assert_eq!(driver.prev.system_quit_replies, [should_terminate]);
    assert!(!driver.prev.system_terminating);
    assert!(driver.closed.is_empty());
    assert!(!driver.exited, "system Quit used iced::exit()");
}

/// Blocks the real PDF worker the way a slow export or write can, without
/// relying on the speed of this machine to leave the save outstanding.
fn block_pdf(driver: &Driver, id: window::Id) -> impl FnOnce() + use<> {
    let (entered, busy) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let hold = driver.pdf(id).unwrap().document().unwrap().export(
        ExportOptions::default(),
        Box::new(move |_| {
            entered.send(()).unwrap();
            released
                .recv_timeout(Duration::from_secs(15))
                .map_err(|error| error.to_string())
        }),
    );
    busy.recv_timeout(LIMIT).unwrap();
    move || {
        release.send(()).unwrap();
        flatten(block_on(hold)).unwrap();
    }
}

#[test]
fn clean_pdf_replies_yes_on_settle() {
    let (_dir, path) = form_in_folder();
    let old = std::fs::read(&path).unwrap();
    let mut d = Driver::new();
    let id = d.open(&path);
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Saved);
    system_quit(&mut d);
    expect_reply(&mut d, true);
    assert_eq!(std::fs::read(&path).unwrap(), old);
}

#[test]
fn waits_for_grade_still_being_typed() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let id = d.open(&path);
    use iced::widget::text_editor::{Action as TextAction, Edit};
    use prev::pdf::{markup::Tool, viewer::PdfMessage};
    use prev_pdf::geometry::Point;

    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::Edit(EditMessage::SetTool(Tool::TextBox)),
    ));
    let viewer = d.pdf(id).unwrap().viewer().unwrap();
    let (x, y) = viewer.layout.to_document(0, Point::new(90., 300.)).unwrap();
    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        }),
    ));
    d.send(Message::Pdf(
        d.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Release { x, y }),
    ));
    wait_for(&mut d, "the grade text box to be ready", |d| {
        d.pdf(id).unwrap().viewer().unwrap().edit.text.is_some()
    });
    for character in "Grade A".chars() {
        d.send(Message::Pdf(
            d.prev.doc(id),
            pdf_window::Message::Edit(EditMessage::TextAction(TextAction::Edit(Edit::Insert(
                character,
            )))),
        ));
    }
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Owed);
    let release = block_pdf(&d, id);
    system_quit(&mut d);
    d.run_for(Duration::from_millis(30));
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Saving);
    assert!(d.prev.system_quit_replies.is_empty());
    assert!(!notes_on_disk(&path).contains(&"Grade A".to_owned()));

    release();
    expect_reply(&mut d, true);
    assert_eq!(notes_on_disk(&path), ["Grade A"]);
}

#[test]
fn checks_early_window_again_after_other_window_saves() {
    let (_dir_a, a) = form_in_folder();
    let (_dir_b, b) = form_in_folder();
    let mut d = Driver::new();
    let wa = d.open(&a);
    let wb = d.open(&b);
    click_field(&mut d, wb, "name");
    type_text(&mut d, wb, "Grade B");
    let release_b = block_pdf(&d, wb);
    system_quit(&mut d);
    wait_for(&mut d, "A to settle while B is blocked", |d| {
        !d.prev.closing.contains_key(&d.prev.doc(wa))
            && d.prev.save_state(d.prev.doc(wb)) == SaveState::Saving
    });
    let release_a = block_pdf(&d, wa);
    click_field(&mut d, wa, "name");
    type_text(&mut d, wa, "Grade A");
    assert_eq!(d.prev.save_state(d.prev.doc(wa)), SaveState::Owed);

    release_b();
    wait_for(
        &mut d,
        "B saved and the second pass started saving A",
        |d| {
            d.prev.save_state(d.prev.doc(wb)) == SaveState::Saved
                && d.prev.save_state(d.prev.doc(wa)) == SaveState::Saving
        },
    );
    assert!(d.prev.system_quit_replies.is_empty());
    assert_eq!(field_on_disk(&b, "name").value, "Grade B");
    assert_eq!(field_on_disk(&a, "name").value, "");
    release_a();
    expect_reply(&mut d, true);
    assert_eq!(field_on_disk(&a, "name").value, "Grade A");
}

#[test]
fn replaced_pdf_cancels_system_quit_and_shows_unsaved_prompt() {
    let (dir, path) = form_in_folder();
    let (_other_dir, other) = form_in_folder();
    let mut d = Driver::new();
    let id = d.open(&path);
    let other_id = d.open(&other);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let replacement = dir.path().join("replacement.pdf");
    let new_bytes = form_pdf();
    std::fs::write(&replacement, &new_bytes).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    system_quit(&mut d);
    expect_reply(&mut d, false);
    wait_for(&mut d, "focus on the unsaved window", |d| {
        d.focused.contains(&id)
    });
    assert!(d.prev.windows.contains_key(&id));
    assert!(d.prev.windows.contains_key(&other_id));
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Failed);
    assert_eq!(std::fs::read(&path).unwrap(), new_bytes);
    // Escape is consumed specifically by the prompt, which then closes.
    let pdf = d.prev.pdf_mut(d.prev.doc(id)).unwrap();
    assert!(pdf.shortcut(Action::Escape).is_some());
    assert!(pdf.shortcut(Action::Escape).is_none());
}

#[test]
fn unexported_photo_markup_cancels_system_quit_and_focuses_photo() {
    use image_window::Message as Image;

    let (_dir, path) = png_in_folder(40, 20);
    let old = std::fs::read(&path).unwrap();
    let mut d = Driver::new();
    let id = d.open(&path);
    d.send(Message::Image(d.prev.doc(id), Image::ToggleMarkup));
    wait_for(&mut d, "the photo markup editor", |d| {
        d.images(id)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, viewer, _)| viewer.is_some())
    });
    d.send(Message::Image(
        d.prev.doc(id),
        Image::Markup(
            0,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(note("Grade A")))),
        ),
    ));
    wait_for(&mut d, "the markup to be accepted", |d| {
        d.images(id)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, viewer, _)| {
                viewer.is_some_and(|viewer| viewer.edit.selected.is_some())
            })
    });
    system_quit(&mut d);
    expect_reply(&mut d, false);
    wait_for(&mut d, "focus on the marked photo", |d| {
        d.focused.contains(&id)
    });
    assert!(d.prev.windows.contains_key(&id));
    assert_eq!(std::fs::read(&path).unwrap(), old);
    // The first Escape dismisses the prompt and leaves markup selected;
    // the next Escape dismisses the selection in the markup editor.
    let photo = d.prev.images_mut(d.prev.doc(id)).unwrap();
    assert!(photo.shortcut(Action::Escape).is_some());
    assert!(
        photo
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .edit
            .selected
            .is_some()
    );
    assert!(photo.shortcut(Action::Escape).is_some());
    assert!(
        photo
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .edit
            .selected
            .is_none()
    );
}

#[test]
fn repeated_system_quit_and_command_q_do_not_reissue_or_bypass_reply() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let id = d.open(&path);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let release = block_pdf(&d, id);
    system_quit(&mut d);
    let wait = d.prev.closing[&d.prev.doc(id)].ticket;
    system_quit(&mut d);
    d.send(Message::External(External::Menu(Action::Quit)));
    d.run_for(Duration::from_millis(30));
    assert_eq!(d.prev.closing[&d.prev.doc(id)].ticket, wait);
    assert!(d.prev.system_quit_replies.is_empty());
    release();
    expect_reply(&mut d, true);
    d.run_for(Duration::from_millis(30));
    assert_eq!(d.prev.system_quit_replies, [true]);
    assert!(!d.exited);
    assert_eq!(field_on_disk(&path, "name").value, "Grade A");
}

#[test]
fn close_wait_timeout_cancels_quit_and_edit_can_still_finish() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let id = d.open(&path);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let release = block_pdf(&d, id);
    system_quit(&mut d);
    let wait = d.prev.closing[&d.prev.doc(id)].ticket;
    d.send(Message::CloseWaitOver(d.prev.doc(id), wait));
    expect_reply(&mut d, false);
    assert!(d.prev.closing.is_empty());
    assert_eq!(
        d.prev.windows[&id].active_tab().notice.as_deref(),
        Some(prev::fl!("app-still-saving").as_str())
    );
    release();
    wait_for(&mut d, "the pending edit to finish writing", |d| {
        d.prev.save_state(d.prev.doc(id)) == SaveState::Saved
    });
    assert_eq!(field_on_disk(&path, "name").value, "Grade A");
    assert_eq!(d.prev.system_quit_replies, [false]);
}

#[test]
fn stopping_the_wait_cancels_quit_and_an_old_confirmation_cannot_approve_a_retry() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let id = d.open(&path);
    system_quit(&mut d);
    let old_ticket = d.prev.system_quit_ticket;
    d.prev.stop_closing(d.prev.doc(id));
    expect_reply(&mut d, false);

    system_quit(&mut d);
    d.send(Message::SystemQuitWaitOver(old_ticket));
    d.send(Message::SystemQuitReady(old_ticket));
    assert_eq!(d.prev.system_quit_replies, [false]);
    wait_for(&mut d, "the second AppKit reply", |d| {
        d.prev.system_quit_replies.len() == 2
    });
    assert_eq!(d.prev.system_quit_replies, [false, true]);
    assert!(!d.exited);
}

#[test]
fn revising_an_exported_photo_grade_cancels_system_quit_and_exports_the_revision() {
    use iced::widget::text_editor::{Action as TextAction, Edit};
    use image_window::Message as Image;
    use prev::pdf::markup::Tool;
    use prev::pdf::viewer::PdfMessage;
    use prev_pdf::geometry::Rect;

    let (dir, photo) = png_in_folder(500, 400);
    let export_first = dir.path().join("first-export.png");
    let export_revised = dir.path().join("revised-export.png");
    let mut d = Driver::new();
    let id = d.open(&photo);
    d.send(Message::Image(d.prev.doc(id), Image::ToggleMarkup));
    wait_for(&mut d, "the photo markup editor", |d| {
        d.images(id)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, viewer, _)| viewer.is_some())
    });

    let doc = d.prev.doc(id);
    let markup = |m| Message::Image(doc, Image::Markup(0, m));
    let edit = |m| markup(pdf_window::Message::Edit(m));
    let pointer = |m| markup(pdf_window::Message::Viewer(m));

    let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::new(20., 20., 170., 65.));
    annotation.contents = "Grade B".into();
    d.send(edit(EditMessage::Agent(Box::new(AgentEdit::Add {
        page: 0,
        annotation,
    }))));
    wait_for(&mut d, "Grade B annotation", |d| {
        d.images(id)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .selected_annotation()
            .is_some_and(|(_, a)| a.contents == "Grade B")
    });

    d.send(Message::Image(d.prev.doc(id), Image::Export));
    d.send(Message::Image(d.prev.doc(id), Image::ExportFormat("png")));
    d.send(Message::Image(
        d.prev.doc(id),
        Image::ExportTarget(Ok(Some((export_first.clone(), vec![])))),
    ));
    wait_for(&mut d, "first photo export", |_| export_first.is_file());
    d.run_for(Duration::from_millis(150));
    let first_pixels = ::image::open(&export_first).unwrap().to_rgba8();

    // Double-click the exported annotation and type '+' without committing.
    d.send(edit(EditMessage::SetTool(Tool::Select)));
    let (x, y) = {
        let viewer = d.images(id).unwrap().agent_markup().unwrap().1.unwrap();
        let center = viewer.markup[&0].annotations[0].rect.center();
        viewer.layout.to_document(0, center).unwrap()
    };
    d.send(pointer(PdfMessage::Press {
        x,
        y,
        clicks: 2,
        link: None,
    }));
    d.send(pointer(PdfMessage::Release { x, y }));
    d.send(edit(EditMessage::TextAction(TextAction::Move(
        iced::widget::text_editor::Motion::DocumentEnd,
    ))));
    d.send(edit(EditMessage::TextAction(TextAction::Edit(
        Edit::Insert('+'),
    ))));
    assert_eq!(
        d.images(id)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .edit
            .text
            .as_ref()
            .unwrap()
            .content
            .text()
            .trim_end(),
        "Grade B+"
    );

    // System quit must refuse once and keep the photo open with "Grade B+".
    system_quit(&mut d);
    expect_reply(&mut d, false);
    assert!(d.prev.windows.contains_key(&id));
    assert_eq!(
        d.images(id)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .edit
            .text
            .as_ref()
            .unwrap()
            .content
            .text()
            .trim_end(),
        "Grade B+"
    );

    // Choosing Export from the prompt commits and starts writing "Grade B+".
    // Requesting system quit again while that export is still in flight must
    // refuse rather than exiting before the revised PNG exists on disk.
    d.send(Message::Image(
        d.prev.doc(id),
        Image::Close(image_window::CloseChoice::Export),
    ));
    d.send(Message::Image(d.prev.doc(id), Image::ExportFormat("png")));
    d.send(Message::Image(
        d.prev.doc(id),
        Image::ExportTarget(Ok(Some((export_revised.clone(), vec![])))),
    ));
    assert!(!export_revised.exists());
    system_quit(&mut d);
    wait_for(&mut d, "refusal while revised export is in flight", |d| {
        d.prev.system_quit_replies.len() == 2
    });
    assert_eq!(d.prev.system_quit_replies, [false, false]);
    assert!(d.prev.windows.contains_key(&id));

    wait_for(&mut d, "revised photo export", |_| export_revised.is_file());
    d.run_for(Duration::from_millis(150));
    let revised_pixels = ::image::open(&export_revised).unwrap().to_rgba8();
    assert_ne!(
        first_pixels.as_raw(),
        revised_pixels.as_raw(),
        "revised export must include the uncommitted '+' revision"
    );

    // Once exported, a follow-up system quit approves cleanly.
    system_quit(&mut d);
    wait_for(&mut d, "approved quit after revised export", |d| {
        d.prev.system_quit_replies.len() == 3
    });
    assert_eq!(d.prev.system_quit_replies, [false, false, true]);
}

#[test]
fn first_typed_photo_grade_reaches_export_close_export_and_print() {
    use iced::widget::text_editor;
    use image_window::Message as Image;
    use prev_pdf::geometry::Point;
    for note in [false, true] {
        for action in ["export", "close", "bar", "print"] {
            let (dir, photo) = png_in_folder(500, 400);
            let original = ::image::open(&photo).unwrap().to_rgba8();
            let mut d = Driver::new();
            let id = d.open(&photo);
            let doc = d.prev.doc(id);
            let send = |m| Message::Image(doc, m);
            d.send(send(Image::ToggleMarkup));
            wait_for(&mut d, "photo markup", |d| {
                d.images(id).unwrap().markup_ready_shown()
            });
            let edit = |m| send(Image::Markup(0, pdf_window::Message::Edit(m)));
            d.send(edit(EditMessage::CreateContextText {
                page: 0,
                point: Point::new(150., 150.),
                note,
            }));
            d.send(edit(EditMessage::TextAction(text_editor::Action::Edit(
                text_editor::Edit::Paste(std::sync::Arc::new("95/100".into())),
            ))));
            let viewer = d.images(id).unwrap().agent_markup().unwrap().1.unwrap();
            assert_eq!(viewer.edit.text.as_ref().unwrap().content.text(), "95/100");
            assert!(
                viewer
                    .markup
                    .values()
                    .all(|page| page.annotations.is_empty())
            );
            if action == "print" {
                // Queue the real commit without polling the native print dialog.
                let images = d.prev.images_mut(doc).unwrap();
                drop(images.update(Image::Print));
                let viewer = images.agent_markup().unwrap().1.unwrap();
                assert!(viewer.edit.text.is_none());
                let (page, _) = images.printed_page().unwrap();
                let printed = block_on(page).unwrap();
                assert_ne!(
                    printed.picture.pixels.as_slice(),
                    original.as_raw().as_slice()
                );
                continue;
            }
            match action {
                "close" => {
                    d.send(Message::CloseRequested(id));
                    d.send(send(Image::Close(image_window::CloseChoice::Export)));
                }
                "bar" => {
                    d.send(send(Image::ToggleMarkup));
                    assert!(d.images(id).unwrap().agent_markup().is_some());
                    assert!(!d.prev.images_mut(doc).unwrap().request_close());
                    d.send(send(Image::Close(image_window::CloseChoice::Export)));
                }
                _ => d.send(send(Image::Export)),
            }
            let out = dir.path().join("marked.png");
            d.send(send(Image::ExportFormat("png")));
            d.send(send(Image::ExportTarget(Ok(Some((out.clone(), vec![]))))));
            wait_for(&mut d, "marked PNG", |_| out.is_file());
            let result = ::image::open(out).unwrap().to_rgba8();
            assert!(
                result != original,
                "{action} lost the first mark (note={note})"
            );
            assert!(::image::open(photo).unwrap().to_rgba8() == original);
        }
    }
}
