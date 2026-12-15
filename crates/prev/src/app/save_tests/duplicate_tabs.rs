//! Exercise the drag routes, full task delivery and independent disk reopen.
use super::*;
use prev::pdf::viewer::{PdfMessage, PdfViewer};

const LIMIT: Duration = Duration::from_secs(10);

fn drag(driver: &mut Driver, window: window::Id, path: &Path, strip: bool) -> DocId {
    let before = driver.prev.windows[&window].tabs.len();
    let doc = driver.prev.doc(window);
    let task = if strip {
        driver
            .prev
            .open_from(vec![path.into()], OpenFrom::Strip(window))
    } else {
        driver.prev.drop_in_targeted(
            doc,
            (355., 382.),
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![path.into()]),
            false,
            pdf_window::DropTarget::OpenInNewTab,
        )
    };
    driver.add(task);
    assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert_eq!(
        driver.prev.windows[&window].tabs.len(),
        before + 1,
        "one more tab for a file drag"
    );
    driver.prev.doc(window)
}

fn viewer(d: &Driver, doc: DocId) -> &PdfViewer {
    let Content::Document(document) = &d.prev.tab(doc).unwrap().content else {
        panic!()
    };
    document.pdf.as_ref().unwrap().viewer().unwrap()
}

/// Read the final AcroForm through a different implementation from the
/// one that writes it. A damaged file that requires repair fails this check.
fn check_grade_with_qpdf(path: &Path, expected: Option<&str>) {
    let run = |args: &[&str]| {
        let output = std::process::Command::new("qpdf")
            .args(args)
            .arg(path)
            .output()
            .expect("qpdf is needed to reopen the saved grade");
        assert!(
            output.status.success(),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    run(&["--check"]);
    let data = run(&["--json=2", "--json-key=acroform"]);
    let form: serde_json::Value = serde_json::from_slice(&data).unwrap();
    let fields = form["acroform"]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0]["fullname"], "name");
    assert_eq!(fields[0]["pageposfrom1"], 1);
    if let Some(value) = expected {
        assert_eq!(fields[0]["value"], format!("u:{value}"));
    } else {
        assert!(fields[0]["value"].is_null());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn finder_can_duplicate_the_background_form_without_grading_its_same_named_neighbor() {
    use iced::{Point, Rectangle, Size};
    use prev::dnd::{DragEvent, DragPayloadInfo};
    for miss_strip_first in [true, false] {
        let (_dir, path) = form_in_folder();
        let (_other_dir, other) = form_in_folder();
        assert_eq!(path.file_name(), other.file_name());
        let untouched = std::fs::read(&other).unwrap();
        check_grade_with_qpdf(&path, None);
        let mut d = Driver::new();
        let w = d.open(&path);
        let original = d.prev.doc(w);
        let opening = d.prev.open_from(vec![other.clone()], OpenFrom::Strip(w));
        d.add(opening);
        assert!(d.run_until(LIMIT, |d| {
            d.pdf(w)
                .is_some_and(|pdf| pdf.path() == other && pdf.viewer().is_some())
        }));
        let neighbor = d.prev.doc(w);
        let surface = 29071;
        let win = d.prev.windows.get_mut(&w).unwrap();
        win.surface = Some(surface);
        win.size = Size::new(1100., 780.);
        let row = Rectangle::new(Point::new(0., 54.), Size::new(1100., 36.));
        win.strip.bounds.set(Some(row));
        let canvas = Rectangle::new(Point::new(0., 90.), Size::new(1100., 690.));
        d.pdf(w).unwrap().lay_out_canvas(canvas);
        let open = pdf_window::drop_card_bounds(canvas).1;
        let point = open.center();
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        let send = |d: &mut Driver, event| {
            let info = DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            };
            let task = d.prev.handle_surface_drag(event, surface, info);
            d.add(task);
        };
        send(
            &mut d,
            DragEvent::Entered {
                surface,
                x: 410.,
                y: 212.,
                accepted: true,
            },
        );
        if miss_strip_first {
            let (x, y) = (row.center_x().into(), row.center_y().into());
            send(&mut d, DragEvent::Moved { surface, x, y });
            assert!(!d.pdf(w).unwrap().has_canvas_drop_overlay());
            send(
                &mut d,
                DragEvent::Dropped {
                    surface,
                    x,
                    y,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&path),
                    action: prev::drag::Action::Copy,
                },
            );
            assert_eq!(d.prev.windows[&w].tabs.len(), 2);
            assert_eq!(d.prev.doc(w), neighbor);
            send(
                &mut d,
                DragEvent::Entered {
                    surface,
                    x,
                    y,
                    accepted: true,
                },
            );
        }
        send(&mut d, DragEvent::Moved { surface, x, y });
        assert!(d.pdf(w).unwrap().has_canvas_drop_overlay());
        send(
            &mut d,
            DragEvent::Dropped {
                surface,
                x,
                y,
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&path),
                action: prev::drag::Action::Copy,
            },
        );
        assert!(d.run_until(LIMIT, |d| d.prev.windows[&w].tabs.len() == 3));
        let copy = d.prev.doc(w);
        assert_ne!(copy, original);
        assert_ne!(copy, neighbor);
        assert_eq!(d.pdf(w).unwrap().path(), path);
        assert!(
            viewer(&d, copy)
                .handle
                .same_document(&viewer(&d, original).handle)
        );
        assert!(
            !viewer(&d, copy)
                .handle
                .same_document(&viewer(&d, neighbor).handle)
        );
        click_field(&mut d, w, "name");
        d.send(Message::Pdf(
            copy,
            pdf_window::Message::Edit(EditMessage::FieldInput("Grade 94".into())),
        ));
        d.quit(w);
        assert!(d.run_until(LIMIT, |d| d.exited));
        check_grade_with_qpdf(&path, Some("Grade 94"));
        assert_eq!(std::fs::read(&other).unwrap(), untouched);
    }
}

#[test]
fn both_drag_routes_share_grades_and_close_only_after_the_edit_is_safe() {
    for strip in [true, false] {
        let (_dir, path) = form_in_folder();
        let mut d = Driver::new();
        let w = d.open(&path);
        let a = d.prev.doc(w);
        let b = drag(&mut d, w, &path, strip);
        assert_ne!(a, b);
        click_field(&mut d, w, "name");
        d.send(Message::Pdf(
            b,
            pdf_window::Message::Edit(EditMessage::FieldInput("Grade 92".into())),
        ));
        assert!(d.pdf(w).unwrap().is_typing());
        d.send(Message::Strip(w, tabs::StripMessage::Close(b)));
        assert!(d.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
        assert_eq!(d.prev.doc(w), a);
        assert_eq!(viewer(&d, a).markup[&0].fields[0].value, "Grade 92");
        assert_eq!(field_on_disk(&path, "name").value, "Grade 92");
        d.edit(w, note("Check the calculation"));
        d.send(Message::CloseRequested(w));
        assert!(d.run_until(LIMIT, |d| d.closed.contains(&w)));
        assert_eq!(notes_on_disk(&path), ["Check the calculation"]);
        assert_eq!(field_on_disk(&path, "name").value, "Grade 92");
    }
}

#[test]
fn a_late_grade_reply_cannot_replace_a_newer_sibling_snapshot_or_escape_quit() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    let delayed = grade_not_yet_heard(&mut d, w);
    d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
    assert!(!d.pdf(w).unwrap().share_status().permits(true));
    d.edit(w, note("Revise part two"));
    let both = |d: &Driver| {
        [a, b].into_iter().all(|doc| {
            viewer(d, doc).markup.get(&0).is_some_and(|p| {
                p.annotations.len() == 2
                    && p.annotations
                        .iter()
                        .any(|n| n.contents == "Revise part two")
                    && p.annotations
                        .iter()
                        .any(|n| n.contents.contains("Excellent reasoning"))
            })
        })
    };
    assert!(d.run_until(LIMIT, both));
    d.send(delayed);
    assert!(both(&d));
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.exited));
    let notes = notes_on_disk(&path);
    assert_eq!(notes.len(), 2);
    assert!(has_grade(&path));
    assert!(notes.iter().any(|n| n == "Revise part two"));
}

#[test]
fn switching_to_the_other_tab_then_sharing_or_exporting_keeps_the_typed_grade() {
    for share in [false, true] {
        let (dir, path) = form_in_folder();
        let copy = dir.path().join("To send.pdf");
        let mut d = Driver::new();
        let w = d.open(&path);
        let a = d.prev.doc(w);
        let b = drag(&mut d, w, &path, false);
        d.send(Message::WindowFocused(w));
        click_field(&mut d, w, "name");
        d.send(Message::Pdf(
            b,
            pdf_window::Message::Edit(EditMessage::FieldInput("Grade A".into())),
        ));
        assert!(d.pdf(w).unwrap().is_typing());
        d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
        if share {
            // Drive only the local file readiness check, with no service selected.
            d.send(Message::External(External::SaveForShare));
            assert!(d.prev.share_wait.is_some());
            assert!(d.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
            assert!(d.pdf(w).unwrap().share_status().permits(true));
            assert_eq!(field_on_disk(&path, "name").value, "Grade A");
            check_grade_with_qpdf(&path, Some("Grade A"));
        } else {
            d.export(w, &[], &copy);
            assert!(d.run_until(LIMIT, |_| copy.is_file()));
            assert_eq!(field_on_disk(&copy, "name").value, "Grade A");
            check_grade_with_qpdf(&copy, Some("Grade A"));
        }
        d.quit(w);
        assert!(d.run_until(LIMIT, |d| d.exited));
        assert_eq!(field_on_disk(&path, "name").value, "Grade A");
    }
}

#[test]
fn pdf_mirrors_follow_edits_and_page_turns_without_linking_navigation() {
    let (_dir, path) = form_in_folder();
    let mut document = MupdfEngine.open(&path).unwrap();
    for index in 1..3 {
        document
            .insert_blank_page(index, prev_pdf::geometry::Size::new(380., 716.))
            .unwrap();
    }
    std::fs::write(&path, document.copy_whole().unwrap()).unwrap();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    d.send(Message::Pdf(
        b,
        pdf_window::Message::Viewer(PdfMessage::GoTo {
            page: 2,
            point: None,
        }),
    ));
    assert_eq!((viewer(&d, a).current, viewer(&d, b).current), (0, 2));
    d.send(Message::Pdf(
        b,
        pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
    ));
    assert!(d.run_until(LIMIT, |d| !viewer(d, b).page_change_pending()));
    assert_eq!(viewer(&d, a).info.page_sizes[2].width, 716.);
    assert_eq!(viewer(&d, a).current, 0);
    d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
    d.edit(w, note("From the first tab"));
    assert!(d.run_until(LIMIT, |d| !viewer(d, a).has_edits_in_flight()));
    assert!(
        viewer(&d, b).markup[&0]
            .annotations
            .iter()
            .any(|a| a.contents == "From the first tab")
    );
    d.send(Message::Strip(w, tabs::StripMessage::Select(b)));
    d.edit(w, fill(&path, "From the second tab"));
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(field_on_disk(&path, "name").value, "From the second tab");
    assert_eq!(notes_on_disk(&path), ["From the first tab"]);
    assert_eq!(
        MupdfEngine.open(&path).unwrap().page_size(2).unwrap().width,
        716.
    );
}

#[test]
fn replacement_while_the_other_tab_is_typing_cannot_be_overwritten() {
    let (dir, path) = form_in_folder();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, false);
    click_field(&mut d, w, "name");
    d.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("Never overwrite".into())),
    ));
    let replacement = dir.path().join("incoming.pdf");
    let bytes = form_pdf();
    std::fs::write(&replacement, &bytes).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    d.send(Message::PdfWatchTick);
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(b) == SaveState::Failed));
    assert!(!d.exited && d.closed.is_empty());
    assert_eq!(d.prev.save_state(a), SaveState::Failed);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

fn markdown_ready(d: &Driver, doc: DocId) -> bool {
    d.prev.tab(doc).is_some_and(|tab| {
        matches!(&tab.content, Content::Document(doc) if doc.markdown.as_ref().is_some_and(|md| md.has_content()))
    })
}

fn open_text(d: &mut Driver, path: &Path) -> (window::Id, DocId) {
    let opening = d.prev.open_document(path.into());
    d.add(opening);
    assert!(d.run_until(LIMIT, |d| {
        d.prev
            .tab_showing(path)
            .is_some_and(|id| markdown_ready(d, id))
    }));
    let a = d.prev.tab_showing(path).unwrap();
    (d.prev.locate(a).unwrap().0, a)
}

fn insert(doc: DocId, c: char) -> Message {
    use iced::widget::text_editor;
    Message::Markdown(
        doc,
        markdown::Message::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert(c))),
    )
}

#[test]
fn markdown_writer_follows_the_edit_and_the_next_tab_starts_from_the_saved_text() {
    use markdown::{LeaveChoice, Message as M};
    for strip in [true, false] {
        let dir = crate::app::test_folder();
        let path = dir.path().join("feedback.md");
        std::fs::write(&path, "Good work").unwrap();
        let mut d = Driver::new();
        let (w, a) = open_text(&mut d, &path);
        let b = drag(&mut d, w, &path, strip);
        assert!(d.run_until(LIMIT, |d| markdown_ready(d, b)));
        d.send(Message::Markdown(b, M::ToggleEdit));
        d.send(insert(b, 'A'));
        assert!(d.prev.markdown_mut(b).unwrap().has_unsaved_edits());
        // Even a stale editor callback arriving before a save finishes
        // cannot start another independent writer.
        d.send(Message::Markdown(a, M::ToggleEdit));
        d.send(insert(a, 'X'));
        assert!(!d.prev.markdown_mut(a).unwrap().has_unsaved_edits());
        d.send(Message::Strip(w, tabs::StripMessage::Close(b)));
        d.send(Message::Markdown(b, M::LeaveDecision(LeaveChoice::Save)));
        assert!(d.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
        let first = std::fs::read_to_string(&path).unwrap();
        assert_eq!(first.trim(), "AGood work");
        d.send(Message::Markdown(a, M::ToggleEdit));
        d.send(insert(a, 'B'));
        d.quit(w);
        d.send(Message::Markdown(a, M::LeaveDecision(LeaveChoice::Save)));
        assert!(d.run_until(LIMIT, |d| d.exited));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            "BAGood work"
        );
    }
}

#[test]
fn photo_edits_wait_on_close_and_the_surviving_view_gets_fresh_pixels_for_quit() {
    use image_window::{Edit, Message as M};
    for strip in [true, false] {
        let (_dir, path) = png_in_folder(40, 20);
        let mut d = Driver::new();
        let w = d.open(&path);
        let a = d.prev.doc(w);
        let b = drag(&mut d, w, &path, strip);
        assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
        d.send(Message::Image(b, M::Edit(Edit::RotateRight)));
        d.send(Message::Image(a, M::Edit(Edit::RotateRight)));
        assert_eq!(d.prev.save_state(a), SaveState::Saved);
        d.send(Message::Strip(w, tabs::StripMessage::Close(b)));
        assert!(d.run_until(LIMIT, |d| d.prev.tab(b).is_none()
            && d.images(w).is_some_and(|i| {
                i.can_edit_current()
                    && i.shown_image()
                        .is_some_and(|s| (s.width, s.height) == (20, 40))
            })));
        assert_eq!(image_size(&path), (20, 40));
        d.send(Message::Image(a, M::Edit(Edit::RotateLeft)));
        d.quit(w);
        assert!(d.run_until(LIMIT, |d| d.exited));
        assert_eq!(image_size(&path), (40, 20));
        assert!(::image::open(path).is_ok());
    }
}

#[test]
fn a_discovered_neighbor_cannot_compete_with_the_dragged_photo_for_a_save() {
    use image_window::{Edit, Message as M};
    for thumbnail in [true, false] {
        let (_dir, first) = png_in_folder(40, 20);
        let second = first.with_file_name("Another.png");
        std::fs::copy(&first, &second).unwrap();
        // Keep the edit pending until Close even on a slow test machine.
        let mut d = Driver::timed(30_000);
        let w = d.open(&first);
        let gallery = d.prev.doc(w);
        let task = d.prev.with_images(gallery, ImageWindow::discover_folder);
        d.add(task);
        assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().index_of(&second).is_some()));
        let index = d.images(w).unwrap().index_of(&second).unwrap();
        assert!(d.prev.tab_showing(&second).is_none());
        let opened = drag(&mut d, w, &second, true);
        let copy = drag(&mut d, w, &second, true);
        assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
        d.send(Message::Image(copy, M::Edit(Edit::RotateRight)));
        d.send(Message::Strip(w, tabs::StripMessage::Select(gallery)));
        if thumbnail {
            d.send(Message::Image(
                gallery,
                M::FilmstripEdit(index, Edit::RotateLeft),
            ));
            assert_eq!(d.images(w).unwrap().current_path(), first);
        } else {
            d.send(Message::Image(gallery, M::Select(index)));
            assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
            assert_eq!(d.images(w).unwrap().current_path(), second);
            d.send(Message::Image(gallery, M::Edit(Edit::RotateLeft)));
        }
        assert_ne!(d.prev.save_state(copy), SaveState::Saved);
        assert_eq!(d.prev.save_state(gallery), SaveState::Saved);
        assert_eq!(d.prev.save_state(opened), SaveState::Saved);
        assert!(
            d.images(w)
                .unwrap()
                .notices()
                .contains(&"Finish editing this photo in the other tab first.")
        );
        if thumbnail {
            d.send(Message::Image(gallery, M::Select(index)));
        }
        d.send(Message::Strip(w, tabs::StripMessage::Close(copy)));
        assert!(d.run_until(LIMIT, |d| {
            d.prev.tab(copy).is_none()
                && d.images(w)
                    .unwrap()
                    .shown_image()
                    .is_some_and(|s| (s.width, s.height) == (20, 40))
        }));
        // No outstanding I/O is needed to drive the next update. Deliver
        // the menu event through the whole closing loop even on an idle file.
        d.send(Message::WindowFocused(w));
        d.send(Message::External(External::Menu(Action::Quit)));
        assert!(d.run_until(LIMIT, |d| d.exited));
        assert_eq!(image_size(&first), (40, 20));
        assert_eq!(image_size(&second), (20, 40));
    }
}

#[test]
fn first_visit_to_a_prefetched_photo_uses_the_revision_just_saved_in_the_dragged_tab() {
    use image_window::{Edit, Message as M};
    let (_dir, first) = png_in_folder(40, 20);
    let second = first.with_file_name("Example.png");
    std::fs::copy(&first, &second).unwrap();
    let mut d = Driver::new();
    let w = d.open(&first);
    let gallery = d.prev.doc(w);
    let discover = d.prev.with_images(gallery, ImageWindow::discover_folder);
    d.add(discover);
    assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().index_of(&second).is_some()));
    let index = d.images(w).unwrap().index_of(&second).unwrap();
    let original = drag(&mut d, w, &second, true);
    let copy = drag(&mut d, w, &second, true);
    assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
    d.send(Message::Image(copy, M::Edit(Edit::RotateRight)));
    d.send(Message::Strip(w, tabs::StripMessage::Close(copy)));
    assert!(d.run_until(LIMIT, |d| {
        d.prev.tab(copy).is_none()
            && d.prev.doc(w) == original
            && d.images(w)
                .unwrap()
                .shown_image()
                .is_some_and(|s| (s.width, s.height) == (20, 40))
    }));
    assert_eq!(image_size(&second), (20, 40));
    d.send(Message::Strip(w, tabs::StripMessage::Select(gallery)));
    d.send(Message::Image(gallery, M::Select(index)));
    assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
    let shown = d.images(w).unwrap().shown_image().unwrap();
    assert_eq!((shown.width, shown.height), (20, 40));
    d.send(Message::Image(gallery, M::Edit(Edit::RotateLeft)));
    d.send(Message::WindowFocused(w));
    d.send(Message::External(External::Menu(Action::Quit)));
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(image_size(&first), (40, 20));
    assert_eq!(image_size(&second), (40, 20));
}

#[test]
fn drag_during_first_open_waits_for_the_worker_and_ordinary_reopens_still_focus() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let opening = d.prev.open_document(path.clone());
    let a = d.prev.tab_showing(&path).unwrap();
    let w = d.prev.locate(a).unwrap().0;
    let second = d.prev.open_from(vec![path.clone()], OpenFrom::Strip(w));
    d.add(second);
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert_eq!(d.prev.windows[&w].tabs.len(), 1);
    assert_eq!(d.prev.pending_pdf_views.len(), 1);
    d.add(opening);
    assert!(d.run_until(LIMIT, |d| d.prev.windows[&w].tabs.len() == 2));
    let b = d.prev.doc(w);
    assert_ne!(a, b);
    assert!(viewer(&d, a).handle.same_document(&viewer(&d, b).handle));
    let ordinary = d.prev.open_from(vec![path], OpenFrom::External);
    d.add(ordinary);
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    assert_eq!(d.prev.windows[&w].tabs.len(), 2);
    assert_eq!(d.prev.windows.len(), 1);
}

#[test]
fn a_clean_external_replacement_reloads_both_views_into_one_new_worker() {
    let (dir, path) = form_in_folder();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    let old = viewer(&d, a).handle.clone();
    let mut replacement = MupdfEngine.open(&path).unwrap();
    replacement
        .insert_blank_page(1, prev_pdf::geometry::Size::new(201., 304.))
        .unwrap();
    let incoming = dir.path().join("incoming.pdf");
    std::fs::write(&incoming, replacement.copy_whole().unwrap()).unwrap();
    std::fs::rename(incoming, &path).unwrap();
    d.send(Message::PdfWatchTick);
    assert!(d.run_until(LIMIT, |d| viewer(d, a).page_count() == 2
        && viewer(d, b).page_count() == 2));
    assert!(viewer(&d, a).handle.same_document(&viewer(&d, b).handle));
    assert!(!old.same_document(&viewer(&d, a).handle));
    d.edit(w, note("After reload"));
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(notes_on_disk(&path), ["After reload"]);
    assert_eq!(
        MupdfEngine.open(&path).unwrap().page_size(1).unwrap().width,
        201.
    );
}

#[test]
fn three_views_have_one_undo_stack_and_only_one_copy_of_each_note() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    let c = drag(&mut d, w, &path, false);
    let count = |d: &Driver, doc| {
        viewer(d, doc)
            .markup
            .get(&0)
            .map_or(0, |m| m.annotations.len())
    };
    d.edit(w, note("Once"));
    assert!(d.run_until(LIMIT, |d| {
        [a, b, c].into_iter().all(|doc| count(d, doc) == 1)
    }));
    d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
    d.send(Message::Pdf(
        a,
        pdf_window::Message::Edit(EditMessage::Undo),
    ));
    assert!(d.run_until(LIMIT, |d| {
        [a, b, c].into_iter().all(|doc| count(d, doc) == 0)
    }));
    d.send(Message::Strip(w, tabs::StripMessage::Select(b)));
    d.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::Redo),
    ));
    assert!(d.run_until(LIMIT, |d| {
        [a, b, c].into_iter().all(|doc| count(d, doc) == 1)
    }));
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(notes_on_disk(&path), ["Once"]);
}

#[test]
fn outside_photo_and_text_replacements_are_never_overwritten_by_either_view() {
    let (dir, path) = png_in_folder(40, 20);
    let mut d = Driver::new();
    let w = d.open(&path);
    let b = drag(&mut d, w, &path, true);
    assert!(d.run_until(LIMIT, |d| d.images(w).unwrap().can_edit_current()));
    d.send(Message::Image(
        b,
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    let replacement = dir.path().join("another.png");
    ::image::RgbaImage::new(61, 50).save(&replacement).unwrap();
    let bytes = std::fs::read(&replacement).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    d.quit(w);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(b) == SaveState::Failed));
    assert!(!d.exited);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    let text = dir.path().join("feedback.md");
    std::fs::write(&text, "Original").unwrap();
    let mut d = Driver::new();
    let (w, _) = open_text(&mut d, &text);
    let b = drag(&mut d, w, &text, true);
    assert!(d.run_until(LIMIT, |d| markdown_ready(d, b)));
    d.send(Message::Markdown(b, markdown::Message::ToggleEdit));
    d.send(insert(b, 'A'));
    prev_store::atomic::write(&text, b"Outside replacement").unwrap();
    d.send(Message::Markdown(b, markdown::Message::SaveEdit));
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(b) == SaveState::Failed));
    assert_eq!(std::fs::read(&text).unwrap(), b"Outside replacement");
}

#[test]
fn concurrent_searches_in_independent_tabs_both_finish() {
    let (_dir, path) = form_in_folder();
    let mut original = MupdfEngine.open(&path).unwrap();
    for page in 1..12 {
        original
            .insert_blank_page(page, prev_pdf::geometry::Size::new(200., 310.))
            .unwrap();
    }
    std::fs::write(&path, original.copy_whole().unwrap()).unwrap();
    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    for (doc, query) in [(a, "grade"), (b, "formula"), (a, "feedback")] {
        d.send(Message::Strip(w, tabs::StripMessage::Select(doc)));
        d.send(Message::Pdf(
            doc,
            pdf_window::Message::Viewer(PdfMessage::SearchChanged(query.into())),
        ));
        assert_eq!(viewer(&d, doc).search.query, query);
    }
    assert!(d.run_until(LIMIT, |d| [a, b].into_iter().all(|id| {
        let search = &viewer(d, id).search;
        search.finished && search.searched == 12
    })));
    assert_eq!(viewer(&d, a).search.query, "feedback");
    assert_eq!(viewer(&d, b).search.query, "formula");
}

#[cfg(target_os = "macos")]
#[test]
fn property_switching_writers_in_duplicate_tabs_keeps_both_same_named_files_distinct() {
    use crate::app::property_tests::random::Rng;
    for seed in [0x255, 0x234] {
        let mut rng = Rng::new(seed);
        let (_a, first) = form_in_folder();
        let (_b, second) = form_in_folder();
        assert_eq!(first.file_name(), second.file_name());
        assert_ne!(first.parent(), second.parent());
        let mut d = Driver::timed(20);
        let window = d.open(&first);
        let a = d.prev.doc(window);
        let b = drag(&mut d, window, &second, true);
        assert!(d.run_until(LIMIT, |d| {
            d.pdf(window).is_some_and(|p| p.viewer().is_some())
        }));
        let docs = [
            [a, drag(&mut d, window, &first, true)],
            [b, drag(&mut d, window, &second, true)],
        ];
        let mut grades = [Vec::new(), Vec::new()];
        for round in 0..4 {
            let order = rng.usize(2);
            for which in [order, 1 - order] {
                let doc = docs[which][round % 2];
                d.send(Message::Strip(window, tabs::StripMessage::Select(doc)));
                assert_eq!(d.prev.doc(window), doc);
                let grade = format!("grade {which}-{round}-{}", rng.usize(101));
                d.edit(window, note(&grade));
                grades[which].push(grade);
            }
            assert!(
                d.run_until(LIMIT, |d| docs.iter().enumerate().all(|(which, pair)| pair
                    .iter()
                    .all(|&doc| viewer(d, doc).markup.get(&0).is_some_and(|page| page
                        .annotations
                        .iter()
                        .map(|a| &a.contents)
                        .eq(&grades[which])))))
            );
        }
        let close = rng.usize(2);
        for pair in docs {
            d.send(Message::Strip(
                window,
                tabs::StripMessage::Close(pair[close]),
            ));
        }
        assert!(d.run_until(LIMIT, |d| {
            docs.iter().all(|pair| d.prev.tab(pair[close]).is_none())
        }));
        d.quit(window);
        assert!(d.run_until(LIMIT, |d| d.exited));
        assert_eq!(notes_on_disk(&first), grades[0]);
        assert_eq!(notes_on_disk(&second), grades[1]);
    }
}
