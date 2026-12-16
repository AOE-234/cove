//! AppKit's termination request through the app's ordinary update path.
//! Headless: document work is real and AppKit replies are recorded.

use super::*;
use iced::futures::executor::block_on;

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

#[test]
fn clean_pdf_replies_yes_on_settle() {
    let (_dir, path) = form_in_folder();
    let old = std::fs::read(&path).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Saved);
    system_quit(&mut d);
    expect_reply(&mut d, true);
    assert_eq!(std::fs::read(&path).unwrap(), old);
}

fn type_grade(d: &mut Driver, id: window::Id) {
    use iced::widget::text_editor::{Action as TextAction, Edit};
    use prev::pdf::{markup::Tool, viewer::PdfMessage};
    use prev_pdf::geometry::Point;

    let doc = d.prev.doc(id);
    d.send_edit(doc, EditMessage::SetTool(Tool::TextBox));
    let (x, y) = d
        .viewer(id)
        .layout
        .to_document(0, Point::new(90., 300.))
        .unwrap();
    d.send_viewer(
        doc,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    d.send_viewer(doc, PdfMessage::Release { x, y });
    wait_for(d, "grade text box", |d| d.viewer(id).edit.text.is_some());
    for ch in "Grade A".chars() {
        d.send_edit(
            doc,
            EditMessage::TextAction(TextAction::Edit(Edit::Insert(ch))),
        );
    }
    assert_eq!(d.prev.save_state(doc), SaveState::Owed);
}

#[test]
fn waits_for_grade_still_being_typed() {
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    type_grade(&mut d, id);
    let doc = d.prev.doc(id);
    let release = d.block_pdf_worker(id, LIMIT);
    system_quit(&mut d);
    d.run_for(Duration::from_millis(30));
    assert_eq!(d.prev.save_state(doc), SaveState::Saving);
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
    let (mut d, wa) = Driver::new().with_file(&a);
    let wb = d.open(&b);
    click_field(&mut d, wb, "name");
    type_text(&mut d, wb, "Grade B");
    let release_b = d.block_pdf_worker(wb, LIMIT);
    system_quit(&mut d);
    wait_for(&mut d, "A settled while B blocked", |d| {
        !d.prev.closing.contains_key(&d.prev.doc(wa))
            && d.prev.save_state(d.prev.doc(wb)) == SaveState::Saving
    });
    let release_a = d.block_pdf_worker(wa, LIMIT);
    click_field(&mut d, wa, "name");
    type_text(&mut d, wa, "Grade A");
    assert_eq!(d.prev.save_state(d.prev.doc(wa)), SaveState::Owed);
    release_b();
    wait_for(&mut d, "B saved and second pass saving A", |d| {
        d.prev.save_state(d.prev.doc(wb)) == SaveState::Saved
            && d.prev.save_state(d.prev.doc(wa)) == SaveState::Saving
    });
    assert!(d.prev.system_quit_replies.is_empty());
    assert_eq!(field_on_disk(&b, "name").value, "Grade B");
    assert_eq!(field_on_disk(&a, "name").value, "");
    release_a();
    expect_reply(&mut d, true);
    assert_eq!(field_on_disk(&a, "name").value, "Grade A");
}

#[test]
fn replaced_pdf_cancels_system_quit_and_shows_unsaved_prompt() {
    let (_dir, path) = form_in_folder();
    let (_other_dir, other) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    let other_id = d.open(&other);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let new_bytes = form_pdf();
    replace_on_disk(&path, &new_bytes);
    system_quit(&mut d);
    expect_reply(&mut d, false);
    wait_for(&mut d, "focus on unsaved window", |d| {
        d.focused.contains(&id)
    });
    assert!(d.prev.windows.contains_key(&id) && d.prev.windows.contains_key(&other_id));
    assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Failed);
    assert_eq!(std::fs::read(&path).unwrap(), new_bytes);
    let pdf = d.prev.pdf_mut(d.prev.doc(id)).unwrap();
    assert!(pdf.shortcut(Action::Escape).is_some());
    assert!(pdf.shortcut(Action::Escape).is_none());
}

#[test]
fn unexported_photo_markup_cancels_system_quit_and_focuses_photo() {
    let (_dir, path) = png_in_folder(40, 20);
    let old = std::fs::read(&path).unwrap();
    let (mut d, id) = Driver::new().with_file(&path);
    d.open_photo_markup(id, Some("Grade A"), LIMIT);
    system_quit(&mut d);
    expect_reply(&mut d, false);
    wait_for(&mut d, "focus on marked photo", |d| d.focused.contains(&id));
    assert!(d.prev.windows.contains_key(&id));
    assert_eq!(std::fs::read(&path).unwrap(), old);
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
fn repeated_system_quit_timeout_and_stop_keep_replies_and_tickets_isolated() {
    // 1. Repeated SystemQuit + Cmd-Q reuse the same closing ticket.
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let release = d.block_pdf_worker(id, LIMIT);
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
    assert_eq!(field_on_disk(&path, "name").value, "Grade A");

    // 2. CloseWaitOver cancels quit while edit still completes.
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    click_field(&mut d, id, "name");
    type_text(&mut d, id, "Grade A");
    let release = d.block_pdf_worker(id, LIMIT);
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
    wait_for(&mut d, "pending edit saved", |d| {
        d.prev.save_state(d.prev.doc(id)) == SaveState::Saved
    });
    assert_eq!(field_on_disk(&path, "name").value, "Grade A");

    // 3. Stale confirmation cannot approve a retried quit.
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    system_quit(&mut d);
    let old_ticket = d.prev.system_quit_ticket;
    d.prev.stop_closing(d.prev.doc(id));
    expect_reply(&mut d, false);
    system_quit(&mut d);
    d.send(Message::SystemQuitWaitOver(old_ticket));
    d.send(Message::SystemQuitReady(old_ticket));
    assert_eq!(d.prev.system_quit_replies, [false]);
    wait_for(&mut d, "second AppKit reply", |d| {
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

    let (dir, photo) = png_in_folder(500, 400);
    let (export_first, export_revised) = (
        dir.path().join("first-export.png"),
        dir.path().join("revised-export.png"),
    );
    let (mut d, id) = Driver::new().with_file(&photo);
    d.open_photo_markup(id, None, LIMIT);

    let doc = d.prev.doc(id);
    let edit = |m| Message::Image(doc, Image::Markup(0, pdf_window::Message::Edit(m)));
    let pointer = |m| Message::Image(doc, Image::Markup(0, pdf_window::Message::Viewer(m)));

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

    d.export_photo_png(id, &export_first);
    wait_for(&mut d, "first export", |_| export_first.is_file());
    d.run_for(Duration::from_millis(120));
    let first_pixels = ::image::open(&export_first).unwrap().to_rgba8();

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
    let draft_text = |d: &Driver| {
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
            .trim_end()
            .to_owned()
    };
    assert_eq!(draft_text(&d), "Grade B+");

    system_quit(&mut d);
    expect_reply(&mut d, false);
    assert!(d.prev.windows.contains_key(&id));
    assert_eq!(draft_text(&d), "Grade B+");

    d.send_image(doc, Image::Close(image_window::CloseChoice::Export));
    d.send(Message::Image(doc, Image::ExportFormat("png")));
    d.send_image(
        doc,
        Image::ExportTarget(Ok(Some((export_revised.clone(), vec![])))),
    );
    assert!(!export_revised.exists());
    system_quit(&mut d);
    wait_for(&mut d, "refusal while revised export in flight", |d| {
        d.prev.system_quit_replies.len() == 2
    });
    assert_eq!(d.prev.system_quit_replies, [false, false]);
    wait_for(&mut d, "revised export", |_| export_revised.is_file());
    d.run_for(Duration::from_millis(120));
    assert_ne!(
        first_pixels.as_raw(),
        ::image::open(&export_revised).unwrap().to_rgba8().as_raw()
    );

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
            let (mut d, id) = Driver::new().with_file(&photo);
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
            assert!(viewer.markup.values().all(|p| p.annotations.is_empty()));
            if action == "print" {
                let images = d.prev.images_mut(doc).unwrap();
                drop(images.update(Image::Print));
                assert!(
                    images
                        .agent_markup()
                        .unwrap()
                        .1
                        .unwrap()
                        .edit
                        .text
                        .is_none()
                );
                let (page, _) = images.printed_page().unwrap();
                assert_ne!(
                    block_on(page).unwrap().picture.pixels.as_slice(),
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
            assert!(
                ::image::open(out).unwrap().to_rgba8() != original,
                "{action} (note={note})"
            );
            assert!(::image::open(photo).unwrap().to_rgba8() == original);
        }
    }
}

#[test]
fn menu_quit_can_stop_waiting_for_a_closed_windows_last_write() {
    let (_first, a) = form_in_folder();
    let (_second, b) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&a);
    let survivor = d.open(&b);
    let release = d.block_pdf_worker(w, LIMIT);
    d.edit(w, note("Still mine"));
    d.send(Message::WindowClosed(w));
    assert_eq!(d.prev.pending_saves, 1);
    d.quit(survivor);
    wait_for(&mut d, "other window settled", |d| {
        d.prev.closing.is_empty()
    });
    assert!(d.prev.quitting);
    let ticket = d.prev.system_quit_ticket;
    d.send(Message::SystemQuitWaitOver(ticket));
    let stopped = !d.prev.quit_in_progress();
    assert_eq!(d.prev.pending_saves, 1);
    assert!(!d.exited);
    release();
    wait_for(&mut d, "closed window's save", |d| {
        d.prev.pending_saves == 0
    });
    assert!(stopped && !d.exited);
    assert_eq!(notes_on_disk(&a), ["Still mine"]);
    assert!(notes_on_disk(&b).is_empty());
    d.quit(survivor);
    d.send(Message::SystemQuitWaitOver(ticket));
    wait_for(&mut d, "new quit unaffected", |d| d.exited);
}

#[test]
fn markup_preferences_report_disk_errors_after_the_input_event() {
    use prev::pdf::viewer::editing::ToolSetting;
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    d.prev.settings_path = Some(path.join("not-a-directory.toml"));
    d.send_edit(
        d.prev.doc(id),
        EditMessage::ToolSetting(ToolSetting::PenWidth(7.), false),
    );
    assert!(
        d.prev.settings_error.is_none(),
        "the input event waited for the disk"
    );
    wait_for(&mut d, "settings error", |d| {
        d.prev.settings_error.is_some()
    });
}

#[test]
fn last_markup_colour_and_width_survive_immediate_close_and_quit() {
    use prev::pdf::viewer::editing::ToolSetting;
    use prev_pdf::annotation::Rgb;

    for action in ["close", "quit", "system"] {
        let (dir, path) = form_in_folder();
        let prefs = dir.path().join("settings.toml");
        let (mut d, id) = Driver::new().with_file(&path);
        d.prev.settings_path = Some(prefs.clone());
        let doc = d.prev.doc(id);
        if action == "system" {
            for width in 3..12 {
                d.send_edit(
                    doc,
                    EditMessage::ToolSetting(ToolSetting::PenWidth(width as f32), false),
                );
            }
        }
        let ink = Rgb::from_rgb8(17, 66, 133);
        d.send_pdf(
            doc,
            pdf_window::Message::MarkupSwatchClicked(pdf_window::ColorPalette::Pen, 0, ink),
        );
        match action {
            "close" => {
                d.send(Message::CloseRequested(id));
                wait_for(&mut d, "Close", |d| d.closed.contains(&id));
            }
            "quit" => {
                d.quit(id);
                wait_for(&mut d, "Quit", |d| d.exited);
            }
            _ => {
                system_quit(&mut d);
                expect_reply(&mut d, true);
            }
        }
        let saved = Settings::load_from(&prefs).unwrap().markup_tools.unwrap();
        if action == "system" {
            assert_eq!(saved.pen_width, 11.);
        }
        assert_eq!(saved.pen_color, ink.channels());
    }
}

#[test]
fn explicit_preferences_win_over_queued_tool_writes() {
    use prev::pdf::viewer::editing::ToolSetting;
    let (dir, path) = form_in_folder();
    let prefs = dir.path().join("settings.toml");
    let (mut d, id) = Driver::new().with_file(&path);
    d.prev.settings_path = Some(prefs.clone());
    let pill = !d.prev.settings.selection_pill;
    let doc = d.prev.doc(id);
    for width in [3., 8.] {
        d.send_edit(
            doc,
            EditMessage::ToolSetting(ToolSetting::PenWidth(width), false),
        );
    }
    d.send(Message::SelectionPillToggled(pill));
    d.send_edit(
        doc,
        EditMessage::ToolSetting(ToolSetting::PenWidth(6.), false),
    );
    d.send(Message::CloseRequested(id));
    wait_for(&mut d, "Close", |d| d.closed.contains(&id));
    let saved = Settings::load_from(&prefs).unwrap();
    assert_eq!(saved.selection_pill, pill);
    assert_eq!(saved.markup_tools.unwrap().pen_width, 6.);
}

#[test]
fn photo_stroke_reopens_pixel_exact_after_export_or_close_with_another_file_open() {
    use image_window::Message as Image;
    use prev::pdf::markup::Tool;
    use prev::pdf::viewer::PdfMessage;
    use prev_pdf::geometry::Point;
    use sha2::{Digest, Sha256};

    for route in ["export", "close", "replace"] {
        let (dir, photo) = png_in_folder(1200, 900);
        let (_other_dir, other) = png_in_folder(320, 180);
        let original = std::fs::read(&photo).unwrap();
        let untouched = std::fs::read(&other).unwrap();
        let (mut d, id) = Driver::new().with_file(&photo);
        let second = d.open(&other);
        let doc = d.prev.doc(id);
        d.send_image(doc, Image::ToggleMarkup);
        wait_for(&mut d, "photo markup", |d| {
            d.images(id).unwrap().markup_ready_shown()
        });
        let markup = |m| Image::Markup(0, m);
        d.send_image(
            doc,
            markup(pdf_window::Message::Edit(EditMessage::SetTool(Tool::Draw))),
        );
        let viewer = d.images(id).unwrap().agent_markup().unwrap().1.unwrap();
        let point = |x, y| viewer.layout.to_document(0, Point::new(x, y)).unwrap();
        let (x, y) = point(100., 125.);
        let (mx, my) = point(220., 330.);
        let (ex, ey) = point(445., 100.);
        for event in [
            PdfMessage::Press {
                x,
                y,
                clicks: 1,
                link: None,
            },
            PdfMessage::Drag { x: mx, y: my },
            PdfMessage::Drag { x: ex, y: ey },
            PdfMessage::Release { x: ex, y: ey },
        ] {
            d.send_image(doc, markup(pdf_window::Message::Viewer(event)));
        }
        if route == "close" {
            d.send(Message::CloseRequested(id));
            assert!(d.prev.close_prompts.contains_key(&doc));
            d.send_image(doc, Image::Close(image_window::CloseChoice::Export));
        } else {
            d.send_image(doc, Image::Export);
        }
        let out = if route == "replace" {
            photo.clone()
        } else {
            dir.path().join("marked.png")
        };
        d.send_image(doc, Image::ExportFormat("png"));
        d.send_image(doc, Image::ExportTarget(Ok(Some((out.clone(), vec![])))));
        wait_for(&mut d, "export result", |d| {
            d.images(id)
                .unwrap()
                .notice_iter()
                .any(|text| text.contains(out.to_string_lossy().as_ref()))
        });
        d.send(Message::CloseRequested(id));
        wait_for(&mut d, "marked photo to close", |d| d.closed.contains(&id));
        let pixels = ::image::open(&out).unwrap().to_rgba8();
        assert_eq!(pixels.dimensions(), (1200, 900));
        // SHA-256 of all reopened RGBA pixels on the 0.14.19 baseline.
        let expected = [
            206, 143, 153, 126, 156, 87, 118, 183, 53, 52, 208, 124, 64, 103, 23, 250, 193, 185,
            43, 26, 207, 194, 233, 163, 142, 127, 240, 15, 161, 80, 134, 64,
        ];
        assert_eq!(Sha256::digest(pixels.as_raw()).as_slice(), expected);
        if route != "replace" {
            assert!(std::fs::read(&photo).unwrap() == original);
        }
        assert!(std::fs::read(&other).unwrap() == untouched);
        assert!(d.prev.windows.contains_key(&second));
    }
}

#[cfg(feature = "public-updates")]
mod update_311 {
    use super::*;
    use prev::app::updates::{Event, State};

    fn restart(d: &mut Driver, root: &Path) {
        d.prev.updates.fixture(root);
        d.send(Message::Updates(Event::Act));
    }

    #[test]
    fn typed_grade_and_late_edit_both_reach_disk_before_restart() {
        let (dir, a) = form_in_folder();
        let (_other, b) = form_in_folder();
        let original = std::fs::read(&b).unwrap();
        let (mut d, w) = Driver::new().with_file(&a);
        d.open(&b);
        type_grade(&mut d, w);
        let release = d.block_pdf_worker(w, LIMIT);
        restart(&mut d, dir.path());
        d.run_for(Duration::from_millis(25));
        assert!(d.prev.updates.handoffs.is_empty() && !d.exited);
        assert_eq!(d.prev.save_state(d.prev.doc(w)), SaveState::Saving);
        assert!(notes_on_disk(&a).is_empty());
        release();
        wait_for(&mut d, "grade and exit", |d| d.exited);
        assert_eq!(d.prev.updates.handoffs, [true]);
        assert_eq!(notes_on_disk(&a), ["Grade A"]);
        assert!(notes_on_disk(&b).is_empty());
        assert_eq!(std::fs::read(&b).unwrap(), original);

        let (mut d, wa) = Driver::new().with_file(&a);
        let wb = d.open(&b);
        let release = d.block_pdf_worker(wb, LIMIT);
        d.edit(wb, note("Pending"));
        restart(&mut d, dir.path());
        wait_for(&mut d, "first pass", |d| {
            !d.prev.closing.contains_key(&d.prev.doc(wa))
        });
        d.edit(wa, fill(&a, "Late"));
        release();
        wait_for(&mut d, "late edit", |d| d.exited);
        assert_eq!(field_on_disk(&a, "name").value, "Late");
        assert_eq!(notes_on_disk(&b), ["Pending"]);
        assert_eq!(d.prev.updates.handoffs, [true]);
    }

    #[test]
    fn pending_grade_and_form_hold_restart_and_quit_until_both_files_are_safe() {
        for relaunch in [true, false] {
            let (dir, a) = form_in_folder();
            let (_other, b) = form_in_folder();
            let before = std::fs::read(&b).unwrap();
            let (mut d, wa) = Driver::new().with_file(&a);
            let wb = d.open(&b);
            d.edit(wa, note("Grade A"));
            click_field(&mut d, wa, "name");
            type_text(&mut d, wa, "Ada");
            let release = d.block_pdf_worker(wa, LIMIT);
            d.prev.updates.fixture(dir.path());
            if relaunch {
                d.send(Message::Updates(Event::Act));
            } else {
                d.quit(wb);
            }
            d.run_for(Duration::from_millis(30));
            assert_eq!(d.prev.save_state(d.prev.doc(wa)), SaveState::Saving);
            assert!(d.prev.updates.handoffs.is_empty() && !d.exited);
            release();
            wait_for(&mut d, "safe exit", |d| d.exited);
            assert_eq!(d.prev.updates.handoffs, [relaunch]);
            assert_eq!(notes_on_disk(&a), ["Grade A"]);
            assert_eq!(field_on_disk(&a, "name").value, "Ada");
            assert!(notes_on_disk(&b).is_empty());
            assert_eq!(std::fs::read(&b).unwrap(), before);
        }
    }

    #[test]
    fn changed_file_timeout_and_layout_error_leave_offer_ready() {
        for reason in ["changed", "timeout", "layout"] {
            let (dir, a) = form_in_folder();
            let (mut d, w) = Driver::new().with_file(&a);
            d.edit(w, note("Grade A"));
            let release = d.block_pdf_worker(w, LIMIT);
            if reason == "changed" {
                replace_on_disk(&a, &form_pdf());
            }
            restart(&mut d, dir.path());
            if reason == "timeout" {
                d.send(Message::SystemQuitWaitOver(d.prev.system_quit_ticket));
            }
            if reason == "layout" {
                std::fs::create_dir(d.prev.updates.restart_path().unwrap()).unwrap();
            }
            release();
            wait_for(&mut d, "cancel", |d| !d.prev.quit_in_progress());
            assert!(!d.exited && !d.prev.updates.restart && d.prev.updates.handoffs.is_empty());
            assert!(matches!(d.prev.updates.state, State::Ready(..)));
            if reason == "layout" {
                assert!(d.prev.updates.problem.is_some());
            }
            if reason == "changed" {
                assert!(notes_on_disk(&a).is_empty());
            }
        }
    }

    #[test]
    fn opt_out_drops_stage_ignores_old_completion_and_suppresses_actions() {
        let (dir, a) = form_in_folder();
        let (mut d, w) = Driver::new().with_file(&a);
        d.prev.updates.fixture(dir.path());
        let State::Ready(_, stage) = &d.prev.updates.state else {
            unreachable!()
        };
        let path = stage.dir.clone();
        d.send(Message::Updates(Event::Enable(false)));
        assert!(!path.exists());
        for event in [
            Event::Act,
            Event::Timer(1),
            Event::Finished(0, State::Failed),
        ] {
            d.send(Message::Updates(event));
            assert!(matches!(d.prev.updates.state, State::Idle));
        }
        d.quit_and_wait(w, LIMIT);
        assert!(d.prev.updates.handoffs.is_empty());
        let mut second = Driver::new();
        second.prev.updates.fixture(dir.path());
        assert!(!second.prev.updates.enabled);
    }

    #[test]
    fn unexported_photo_and_closed_window_writes_veto_restart() {
        let (dir, p) = png_in_folder(500, 400);
        let (mut d, w) = Driver::new().with_file(&p);
        d.open_photo_markup(w, Some("Grade A"), LIMIT);
        restart(&mut d, dir.path());
        assert!(!d.prev.updates.restart && d.prev.updates.handoffs.is_empty());
        let output = dir.path().join("export.png");
        d.export_photo_png(w, &output);
        wait_for(&mut d, "exported image", |_| ::image::open(&output).is_ok());
        assert_ne!(
            ::image::open(output).unwrap().to_rgba8(),
            ::image::open(p).unwrap().to_rgba8()
        );

        let (dir, a) = form_in_folder();
        let (_other, b) = form_in_folder();
        let (mut d, w) = Driver::new().with_file(&a);
        d.open(&b);
        let release = d.block_pdf_worker(w, LIMIT);
        d.edit(w, note("Closed"));
        d.send(Message::WindowClosed(w));
        restart(&mut d, dir.path());
        assert!(d.prev.updates.handoffs.is_empty());
        release();
        wait_for(&mut d, "last write", |d| d.exited);
        assert_eq!(d.prev.updates.handoffs, [true]);
        assert_eq!(notes_on_disk(&a), ["Closed"]);
    }

    #[test]
    fn markdown_edit_is_never_discarded_on_restart() {
        use iced::widget::text_editor;
        use markdown::Message as M;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "exam").unwrap();
        let mut d = Driver::new();
        let (_, doc) = d.open_markdown(&file, LIMIT);
        d.send_markdown(doc, M::ToggleEdit);
        d.send_markdown(
            doc,
            M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        d.send_markdown(doc, M::SaveEdit);
        restart(&mut d, dir.path());
        assert!(d.prev.updates.handoffs.is_empty());
        wait_for(&mut d, "markdown saved", |_| {
            std::fs::read_to_string(&file).unwrap().contains('!')
        });
        assert_eq!(std::fs::read_to_string(&file).unwrap().len(), 5);
    }
}
