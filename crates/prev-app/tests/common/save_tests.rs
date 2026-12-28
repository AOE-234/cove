//! Reopen files after closing, quitting, exporting and sharing with pending edits.

pub(in crate::app) mod closing;
mod closing_photos;
mod grading;
mod native_close;
mod outputs;
mod redacting;
mod revert;
mod system_quit;

use super::*;
use iced::futures::{FutureExt, StreamExt};
use iced_runtime::Action as Run;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
pub(super) use prev_test_kit::save::*;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(30);

/// Closing or quitting immediately after form, note, or page-turn edits writes
/// every edit to disk before the window closes or app exits.
#[test]
fn closing_or_quitting_right_after_edits_writes_them_first() {
    // Quit after form field + note.
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Ada Lovelace"));
    driver.edit(id, note("Grade B"));
    driver.quit_and_wait(id, LIMIT);
    assert_eq!(field_on_disk(&path, "name").value, "Ada Lovelace");
    assert_eq!(notes_on_disk(&path), ["Grade B"]);

    // Close after form field + page turn.
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Grace Hopper"));
    driver.page_action(driver.prev.doc(id), pdf_window::PageAction::RotateRight);
    driver.close_and_wait(id, LIMIT);
    assert_eq!(field_on_disk(&path, "name").value, "Grace Hopper");
    let size = MupdfEngine.open(&path).unwrap().page_size(0).unwrap();
    assert_eq!((size.width, size.height), (792.0, 612.0));
    driver.run_for(Duration::from_millis(200));
    assert_eq!(field_on_disk(&path, "name").value, "Grace Hopper");
}

/// macOS allows names of 255 characters, and a downloaded submission can come
/// close. Its grade must reach it, and an exported copy, like any other.
#[test]
fn a_grade_reaches_a_file_with_the_longest_name_and_its_exported_copy() {
    let (dir, form) = form_in_folder();
    let path = dir.path().join(format!("{}.pdf", "Essay é ".repeat(31)));
    std::fs::rename(&form, &path).unwrap();
    let copy = path.with_file_name(format!("{}.pdf", "Copy é  ".repeat(31)));
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Ada Lovelace"));
    driver.export(id, &[], &copy);
    assert!(driver.run_until(LIMIT, |_| copy.is_file()));
    click_field(&mut driver, id, "name");
    let doc = driver.prev.doc(id);
    driver.send_edit(doc, EditMessage::FieldInput("Grade B".into()));
    driver.close_and_wait(id, LIMIT);
    assert_eq!(field_on_disk(&path, "name").value, "Grade B");
    assert_eq!(field_on_disk(&copy, "name").value, "Ada Lovelace");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

/// A failed write at Close or Quit keeps the window open, shows "Could not save",
/// leaves the original intact, and requires deliberate recovery (Cancel / Discard).
#[test]
fn a_failed_save_at_close_or_quit_keeps_window_open_and_requires_choice() {
    for quit in [false, true] {
        let (_dir, path) = form_in_folder();
        let before = std::fs::read(&path).unwrap();
        let (mut driver, id) = Driver::new().with_file(&path);
        let guard = ReadOnlyFolder::lock_parent(&path);
        driver.edit(id, fill(&path, "Alan Turing"));
        if quit {
            driver.quit(id);
        } else {
            driver.send(Message::CloseRequested(id));
        }
        let failed = driver.run_until(LIMIT, |d| {
            d.closed.contains(&id)
                || d.exited
                || d.pdf(id)
                    .and_then(|pdf| pdf.notice())
                    .is_some_and(|n| n.starts_with("Could not save"))
        });
        drop(guard);
        assert!(failed, "quit={quit}: neither closed nor said why");
        driver.run_for(Duration::from_millis(250));
        assert!(!driver.closed.contains(&id) && !driver.exited);
        assert!(driver.prev.windows.contains_key(&id));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        if !quit {
            // Closing again writes nothing and asks; Cancel keeps; Discard closes.
            driver.send(Message::CloseRequested(id));
            driver.run_for(Duration::from_millis(200));
            assert!(!driver.closed.contains(&id));
            assert_eq!(std::fs::read(&path).unwrap(), before);
            driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Cancel);
            driver.run_for(Duration::from_millis(100));
            assert!(!driver.closed.contains(&id));
            driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Discard);
            assert!(driver.run_until(Duration::from_secs(10), |d| d.closed.contains(&id)));
            driver.run_for(Duration::from_millis(200));
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(field_on_disk(&path, "name").value, "");
        }
    }
}

#[test]
fn closing_or_quitting_after_an_image_edit_writes_it_first() {
    for (quit, edit) in [
        (false, image_window::Edit::RotateRight),
        (true, image_window::Edit::RotateLeft),
    ] {
        let (_dir, path) = png_in_folder(40, 20);
        let (mut driver, id) = Driver::new().with_file(&path);
        driver.edit_image(driver.prev.doc(id), edit);
        if quit {
            driver.quit_and_wait(id, LIMIT);
        } else {
            driver.close_and_wait(id, LIMIT);
        }
        assert_eq!(image_size(&path), (20, 40));
    }
}

#[test]
fn closing_or_quitting_during_heic_rotation_flushes_the_right_file() {
    for quit in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turn.heic");
        std::fs::write(&path, include_bytes!("corpus_tests/coral.heic")).unwrap();
        let (mut driver, id) = Driver::new().with_file(&path);
        driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
        if quit {
            driver.quit_and_wait(id, LIMIT);
        } else {
            driver.close_and_wait(id, LIMIT);
        }
        let reopened =
            prev_image::decode::decode_file(&path, prev_image::ImageFormat::Heif).unwrap();
        assert_eq!((reopened.width(), reopened.height()), (48, 64));
    }
}

/// A grade pasted as a text box, accepted by the worker, with its UI reply held back.
fn grade_not_yet_heard(driver: &mut Driver, id: window::Id) -> Message {
    use prev::pdf::viewer::PdfMessage;
    let grade = PdfMessage::Editing(EditMessage::PasteText("Excellent reasoning".into(), None));
    let task = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(grade),
    ));
    let mut stream = iced_runtime::task::into_stream(task).expect("the grade went nowhere");
    iced::futures::executor::block_on(async {
        while let Some(action) = stream.next().await {
            if let Run::Output(message) = action
                && let Message::Pdf(_, pdf_window::Message::Viewer(PdfMessage::Edited(_, Ok(_)))) =
                    &message
            {
                return message;
            }
        }
        panic!("the document never took the grade")
    })
}

fn has_grade(path: &Path) -> bool {
    notes_on_disk(path)
        .iter()
        .any(|note| note.contains("Excellent reasoning"))
}

/// Close, Quit, Export, Share or Print chosen after the worker accepted a grade
/// but before the window heard back: the grade reaches the file, copy, or printout.
#[test]
fn a_grade_the_window_has_not_heard_about_yet_is_kept() {
    let commands = [
        "close",
        "close, never heard",
        "quit",
        "export",
        "print",
        "share",
    ];
    for command in commands {
        let (dir, path) = form_in_folder();
        let copy = dir.path().join("copy.pdf");
        let (mut driver, id) = Driver::new().with_file(&path);
        driver.send(Message::WindowFocused(id));
        let reply = grade_not_yet_heard(&mut driver, id);
        match command {
            "close" | "close, never heard" => driver.send(Message::CloseRequested(id)),
            "quit" => driver.quit(id),
            "export" => driver.export(id, &[], &copy),
            "print" => driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print),
            "share" => driver.send(Message::External(External::SaveForShare)),
            _ => unreachable!(),
        }
        if command != "close, never heard" {
            driver.send(reply);
        }
        assert!(
            driver.run_until(LIMIT, |d| match command {
                "quit" => d.exited,
                "export" => copy.is_file(),
                "print" => !d.printed.is_empty(),
                "share" => d.prev.share_wait.is_none(),
                _ => d.closed.contains(&id),
            }),
            "{command}: never finished"
        );
        driver.run_for(Duration::from_millis(250));
        match command {
            "export" => {
                assert!(has_grade(&copy), "{command}: copy lacks grade");
                assert!(has_grade(&path), "{command}: original lacks grade");
            }
            "print" => {
                std::fs::write(&copy, driver.printed.last().unwrap()).unwrap();
                assert!(has_grade(&copy), "{command}: printout lacks grade");
            }
            _ => assert!(has_grade(&path), "{command}: file lacks grade"),
        }
    }
}

#[test]
fn a_save_that_takes_too_long_leaves_the_window_open_and_says_so() {
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Katherine Johnson"));
    driver.send(Message::CloseRequested(id));
    let wait = driver.prev.closing[&driver.prev.doc(id)].ticket;
    driver.send(Message::CloseWaitOver(driver.prev.doc(id), wait));
    assert!(driver.prev.closing.is_empty());
    assert_eq!(
        driver.prev.windows[&id].active_tab().notice.as_deref(),
        Some(prev::fl!("app-still-saving").as_str())
    );
    assert!(driver.run_until(LIMIT, |_| {
        field_on_disk(&path, "name").value == "Katherine Johnson"
    }));
    driver.run_for(Duration::from_millis(100));
    assert!(!driver.closed.contains(&id));

    driver.edit(id, note("Grade A"));
    driver.quit(id);
    let wait = driver.prev.closing[&driver.prev.doc(id)].ticket;
    driver.send(Message::CloseWaitOver(driver.prev.doc(id), wait));
    assert!(driver.run_until(LIMIT, |_| notes_on_disk(&path) == ["Grade A"]));
    driver.run_for(Duration::from_millis(100));
    assert!(!driver.exited);
}

#[test]
fn a_whole_export_or_image_export_right_after_an_edit_writes_original_too() {
    for (name, choices, password) in [
        ("plain", vec![], None),
        ("password", password_choices("copy"), Some("copy")),
    ] {
        let (dir, path) = form_in_folder();
        let copy = dir.path().join("copy.pdf");
        let (mut driver, id) = Driver::timed(25).with_file(&path);
        driver.edit(id, note("Grade B"));
        driver.export(id, &choices, &copy);
        assert!(driver.run_until(LIMIT, |_| copy.is_file()));
        driver.run_for(Duration::from_millis(100));
        assert_eq!(
            notes_unlocked(&copy, password),
            Some(vec!["Grade B".into()]),
            "{name}"
        );
        assert_eq!(notes_on_disk(&path), ["Grade B"], "{name}");
        driver.edit(id, note("Grade B+"));
        assert!(driver.run_until(Duration::from_secs(10), |_| {
            notes_on_disk(&path) == ["Grade B", "Grade B+"]
        }));
    }

    // Image export right after a form edit also saves the original.
    let (dir, path) = form_in_folder();
    let copy = dir.path().join("copy.png");
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Dorothy Vaughan"));
    driver.export(
        id,
        &[pdf_window::ExportMessage::Format(
            prev::pdf::export::Format::Png,
        )],
        &copy,
    );
    assert!(driver.run_until(LIMIT, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(100));
    assert_eq!(field_on_disk(&path, "name").value, "Dorothy Vaughan");
}

/// Password-protected originals keep their password and notes whether exported
/// clean, right after an edit, or edited after export, across all whole-PDF modes.
#[test]
fn protected_original_keeps_password_across_whole_exports() {
    let modes = [
        ("plain", vec![]),
        ("password", password_choices("copy")),
        ("flatten", vec![pdf_window::ExportMessage::Flatten(true)]),
        (
            "without marks",
            vec![pdf_window::ExportMessage::Clean(true)],
        ),
        ("reduce", vec![pdf_window::ExportMessage::Reduce(true)]),
    ];
    for phase in ["before", "clean", "after"] {
        for (name, choices) in &modes {
            if phase == "clean" && *name == "password" {
                continue;
            }
            let (dir, path) = form_in_folder();
            let locked = protect_pdf(&std::fs::read(&path).unwrap(), "secret");
            std::fs::write(&path, &locked).unwrap();
            let copy = dir.path().join("copy.pdf");
            let mut driver = Driver::timed(25);
            let id = driver.open_locked(&path, "secret");
            if phase == "before" {
                driver.edit(id, note("Grade B"));
            }
            driver.export(id, choices, &copy);
            assert!(
                driver.run_until(LIMIT, |driver| copy.is_file()
                    && !driver.pdf(id).unwrap().has_exports_running()),
                "{phase}/{name}"
            );
            if phase == "after" {
                driver.edit(id, note("after the export"));
            }
            driver.close_and_wait(id, LIMIT);
            if phase == "clean" {
                assert_eq!(std::fs::read(&path).unwrap(), locked, "{phase}/{name}");
            } else {
                let expected = if phase == "before" {
                    "Grade B"
                } else {
                    "after the export"
                };
                assert!(
                    MupdfEngine.open(&path).unwrap().needs_password(),
                    "{phase}/{name}"
                );
                assert_eq!(
                    notes_unlocked(&path, Some("secret")),
                    Some(vec![expected.into()]),
                    "{phase}/{name}"
                );
            }
        }
    }
}

#[test]
fn share_right_after_edits_writes_first_and_stops_on_replacement() {
    // PDF: every edit is written before Share.
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.send(Message::WindowFocused(id));
    driver.edit(id, fill(&path, "Ada Lovelace"));
    driver.edit(id, note("Grade B"));
    driver.page_action(driver.prev.doc(id), pdf_window::PageAction::RotateRight);
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.prev.share_wait.is_some());
    assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .share_status()
            .permits(path.is_file())
    );
    assert_eq!(field_on_disk(&path, "name").value, "Ada Lovelace");
    assert_eq!(notes_on_disk(&path), ["Grade B"]);
    let size = MupdfEngine.open(&path).unwrap().page_size(0).unwrap();
    assert_eq!((size.width, size.height), (792.0, 612.0));

    // A file replaced during the save stops Share and stays untouched.
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.send(Message::WindowFocused(id));
    let _ = prev::share_macos::take_settled();
    driver.edit(id, note("Unsaved grade"));
    let bytes = form_pdf();
    replace_on_disk(&path, &bytes);
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(false));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // After a whole export, edits still save and share.
    let (dir, path) = form_in_folder();
    let (mut driver, id) = Driver::timed(25).with_file(&path);
    driver.send(Message::WindowFocused(id));
    driver.export(id, &[], &dir.path().join("copy.pdf"));
    driver.edit(id, note("Grade B"));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.prev.share_wait.is_some());
    assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
    assert!(driver.pdf(id).unwrap().share_status().permits(true));
    assert_eq!(notes_on_disk(&path), ["Grade B"]);
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
    assert!(driver.run_until(LIMIT, |d| !d.printed.is_empty()));
    let printout = dir.path().join("print.pdf");
    std::fs::write(&printout, &driver.printed[0]).unwrap();
    assert_eq!(notes_on_disk(&printout), ["Grade B"]);
}

#[test]
fn share_says_why_a_file_changed_or_gone_outside_is_not_shared() {
    let share = |path: &Path, change: &dyn Fn(&Path), why: String| {
        let (mut driver, id) = Driver::new().with_file(path);
        driver.send(Message::WindowFocused(id));
        let _ = prev::share_macos::take_settled();
        change(path);
        driver.send(Message::External(External::SaveForShare));
        assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
        assert_eq!(prev::share_macos::take_settled(), Some(false));
        let tab = driver.prev.windows[&id].active_tab();
        assert_eq!(tab.notice.as_deref(), Some(why.as_str()), "{path:?}");
    };
    let remove = |path: &Path| std::fs::remove_file(path).unwrap();
    let (_dir, path) = form_in_folder();
    let mut theirs = form_pdf();
    theirs.extend_from_slice(b"\n% another program\n");
    share(
        &path,
        &|path| replace_on_disk(path, &theirs),
        prev::fl!("share-changed"),
    );
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    share(&path, &remove, prev::fl!("share-missing"));
    let (_dir, photo) = png_in_folder(40, 20);
    share(&photo, &remove, prev::fl!("share-missing"));
}

#[test]
fn image_share_writes_pending_edit_and_leaves_subsequent_autosave_delay_intact() {
    for edit_before_share in [true, false] {
        let (_dir, path) = png_in_folder(40, 20);
        let (mut driver, id) = Driver::timed(350).with_file(&path);
        driver.send(Message::WindowFocused(id));
        if edit_before_share {
            driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
            assert!(!driver.images(id).unwrap().share_status().permits(true));
        }
        driver.send(Message::External(External::SaveForShare));
        assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
        assert!(driver.images(id).unwrap().share_status().permits(true));
        let expected_after_share = if edit_before_share {
            (20, 40)
        } else {
            (40, 20)
        };
        let expected_after_wait = if edit_before_share {
            (40, 20)
        } else {
            (20, 40)
        };
        assert_eq!(image_size(&path), expected_after_share);
        driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
        driver.run_for(Duration::from_millis(100));
        assert_eq!(image_size(&path), expected_after_share);
        assert!(driver.run_until(LIMIT, |d| {
            d.images(id).unwrap().share_status().permits(true)
        }));
        assert_eq!(image_size(&path), expected_after_wait);
    }
}

fn edits_held(driver: &Driver, id: window::Id) -> bool {
    let status = driver.pdf(id).unwrap().share_status();
    status.edited > status.saved
}

#[test]
fn moving_past_the_window_edge_prepares_the_thumbnail_drag() {
    use iced::Point;

    let (_dir, path) = round2::student_in_folder("Grade");
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    for msg in [
        Message::Resized(id, Size::new(800., 600.)),
        Message::Pdf(
            doc,
            pdf_window::Message::ThumbnailsViewportMoved(Point::new(50., 80.)),
        ),
        Message::Pdf(
            doc,
            pdf_window::Message::ThumbnailsMoved(Point::new(50., 80.)),
        ),
        Message::Pdf(doc, pdf_window::Message::ThumbnailPressed(0)),
        Message::Pdf(
            doc,
            pdf_window::Message::ThumbnailsViewportMoved(Point::new(30., 80.)),
        ),
        Message::Pdf(
            doc,
            pdf_window::Message::ThumbnailsMoved(Point::new(30., 80.)),
        ),
        Message::PointerMoved(id, Point::new(30., 80.)),
    ] {
        let _ = driver.prev.update(msg);
    }
    assert!(driver.pdf(id).unwrap().wants_release());
    let outside = driver
        .prev
        .update(Message::PointerMoved(id, Point::new(-1., 80.)));
    assert!(!driver.pdf(id).unwrap().wants_release());
    let actions = iced::futures::executor::block_on(
        iced_runtime::task::into_stream(outside)
            .unwrap()
            .collect::<Vec<_>>(),
    );
    let result = actions.into_iter().find_map(|action| match action {
        Run::Output(Message::Pdf(window, pdf_window::Message::PagesDragReady(pages, result))) => {
            assert_eq!((window, pages), (doc, vec![0]));
            Some(result)
        }
        _ => None,
    });
    result
        .expect("outside the window prepares a PDF")
        .expect("exported drag file");
    prev::drag::clean_up();
}

#[path = "save_round2_tests.rs"]
mod round2;

fn pdfs_in_one_window(driver: &mut Driver, first: &Path, second: &Path) -> window::Id {
    let window = driver.open(first);
    let other = driver.open(second);
    let mut other = driver.prev.windows.remove(&other).unwrap();
    driver
        .prev
        .windows
        .get_mut(&window)
        .unwrap()
        .tabs
        .append(&mut other.tabs);
    window
}

#[test]
fn window_closed_and_begin_quit_both_flush_every_pdf_tab() {
    for use_begin_quit in [false, true] {
        let (_first, a) = form_in_folder();
        let (_second, b) = form_in_folder();
        let mut driver = Driver::new();
        let window = pdfs_in_one_window(&mut driver, &a, &b);
        let docs = driver.prev.all_docs();
        for (doc, grade) in docs.iter().copied().zip(["Grade A", "Grade B"]) {
            driver.send_edit(doc, EditMessage::Agent(Box::new(note(grade))));
        }
        if use_begin_quit {
            let task = driver.prev.begin_quit();
            assert_eq!(
                driver.prev.closing.keys().copied().collect::<Vec<_>>(),
                docs
            );
            assert!(!driver.exited);
            driver.add(task);
            assert!(driver.run_until(Duration::from_secs(5), |d| d.exited));
            assert!(driver.closed.is_empty());
            assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
        } else {
            driver.send(Message::WindowClosed(window));
            assert!(driver.prev.windows.is_empty());
            assert_eq!(driver.prev.pending_saves.len(), 2);
            assert!(driver.run_until(Duration::from_secs(5), |d| d.exited));
            assert_eq!(driver.prev.pending_saves.len(), 0);
        }
        assert_eq!(notes_on_disk(&a), ["Grade A"]);
        assert_eq!(notes_on_disk(&b), ["Grade B"]);
    }
}

#[test]
fn closing_a_photo_honors_the_confirmed_markup_discard() {
    let (_dir, path) = png_in_folder(100, 100);
    let original = std::fs::read(&path).unwrap();
    let (mut driver, window) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(window);
    driver.open_photo_markup(window, Some("Unsaved photo markup"), Duration::from_secs(5));
    driver.send(Message::CloseRequested(window));
    assert!(driver.prev.closing.is_empty());
    driver.send_image(
        doc,
        image_window::Message::Close(image_window::CloseChoice::Discard),
    );
    assert!(driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&window)));
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[path = "tab_save_tests.rs"]
mod tab_save_tests;

mod duplicate_tabs;

mod cove_07_markup;

mod cove_markup_defaults;

#[test]
fn moved_note_survives_replacement_and_old_window_close() {
    let (dir, original) = form_in_folder();
    let sibling = original.with_file_name("Other student.pdf");
    let sibling_bytes = form_pdf();
    std::fs::write(&sibling, &sibling_bytes).unwrap();
    let (mut driver, old) = Driver::new().with_file(&sibling);
    driver.send(Message::WindowFocused(old));
    driver.send(Message::External(External::OpenPaths(vec![
        original.clone(),
    ])));
    let limit = Duration::from_secs(15);
    assert!(driver.run_until(limit, |d| {
        d.prev.open_batches.is_empty()
            && d.prev.active(old) == d.prev.tab_showing(&original)
            && d.pdf(old).and_then(PdfWindow::viewer).is_some()
    }));
    let doc = driver.prev.doc(old);
    let replacement = [form_pdf(), b"\n% External revision\n".to_vec()].concat();
    replace_on_disk(&original, &replacement);
    driver.edit(old, note("B+ with partial credit"));
    driver.send(Message::Strip(
        old,
        tabs::StripMessage::DragOut {
            doc,
            from: iced::Point::new(340., 70.),
            to: iced::Point::new(340., 4000.),
        },
    ));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, old);
    driver.close_and_wait(old, limit);
    driver.quit(moved);
    assert!(driver.run_until(limit, |d| {
        d.exited || d.prev.save_state(doc) == SaveState::Failed
    }));
    assert!(!driver.exited);
    assert_eq!(driver.prev.active(moved), Some(doc));
    assert_eq!(std::fs::read(&original).unwrap(), replacement);

    driver.send(Message::CloseRequested(moved));
    driver.unsaved_choice(doc, pdf_window::UnsavedChoice::Export);
    let recovered = dir.path().join("Recovered grade.pdf");
    driver.send_pdf(
        doc,
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
            recovered.clone(),
        )))),
    );
    assert!(driver.run_until(limit, |_| recovered.is_file()));
    assert_eq!(notes_on_disk(&recovered), ["B+ with partial credit"]);
    assert_eq!(std::fs::read(&sibling).unwrap(), sibling_bytes);
    assert_eq!(std::fs::read(&original).unwrap(), replacement);
}

#[test]
fn walkthrough_photo_sharpen_undo_close_preserves_original_png() {
    use sha2::{Digest, Sha256};
    let (_dir, path) = png_in_folder(40, 20);
    ::image::RgbImage::from_fn(40, 20, |x, _| {
        ::image::Rgb([if x < 20 { 50 } else { 170 }, 90, 30])
    })
    .save(&path)
    .unwrap();
    let original = Sha256::digest(std::fs::read(&path).unwrap());
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    assert!(driver.images(id).unwrap().undo_state().undo.is_none());
    driver.edit_image(doc, image_window::Edit::Sharpen(Some(Default::default())));
    assert!(driver.images(id).unwrap().undo_state().undo.is_some());
    assert_ne!(driver.prev.save_state(doc), SaveState::Saved);
    driver.edit_image(doc, image_window::Edit::Undo);
    assert!(driver.images(id).unwrap().undo_state().redo.is_some());
    let state = driver.prev.save_state(doc);
    driver.close_and_wait(id, LIMIT);
    assert_eq!(Sha256::digest(std::fs::read(&path).unwrap()), original);
    assert_eq!(state, SaveState::Saved);
}

#[test]
fn markdown_failed_save_allows_undo_close_or_explicit_discard_at_quit() {
    use iced::widget::text_editor;
    use markdown::{LeaveChoice, Message as M, edit::SaveOutcome};
    for discard in [false, true] {
        let dir = crate::app::test_folder();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "before").unwrap();
        let mut d = Driver::new();
        let (window, id) = d.open_markdown(&path, Duration::from_secs(5));
        d.send(Message::Markdown(id, M::ToggleEdit));
        d.send_markdown(
            id,
            M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        d.send_markdown(id, M::SaveFinished(SaveOutcome::Failed("locked".into())));
        assert_eq!(d.prev.save_state(id), SaveState::Failed);
        d.prev.ask_unsaved(id);
        assert!(d.prev.markdown_mut(id).unwrap().edit_sheet_id().is_some());
        d.send(Message::Markdown(id, M::LeaveDecision(LeaveChoice::Cancel)));
        if discard {
            prev_store::atomic::write(&path, b"replacement").unwrap();
            d.send(Message::Markdown(id, M::FileChanged));
            d.quit(window);
            d.send_markdown(id, M::LeaveDecision(LeaveChoice::DontSave));
            assert!(d.run_until(Duration::from_secs(5), |d| d.exited));
            assert_eq!(std::fs::read(path).unwrap(), b"replacement");
        } else {
            let _ = d.prev.markdown_mut(id).unwrap().shortcut(Action::Undo);
            assert_eq!(d.prev.save_state(id), SaveState::Saved);
            d.close_and_wait(window, Duration::from_secs(5));
            assert_eq!(std::fs::read(path).unwrap(), b"before");
        }
    }
}

#[test]
fn combine_dropped_pdfs_are_private_unique_and_cleaned_up_with_the_dialog() {
    use super::combine_ui::{CombineDialog, CombineMessage};
    use std::os::unix::fs::PermissionsExt;
    let mut d = Driver::new();
    d.prev.combine_dialog = Some(CombineDialog::default());
    let bytes = form_pdf();
    for _ in 0..2 {
        d.send(Message::Combine(CombineMessage::AddPdfBytes(
            0,
            bytes.clone(),
        )));
    }
    let dialog = d.prev.combine_dialog.as_ref().unwrap();
    let paths: Vec<_> = dialog.temp_files.iter().map(|f| f.to_path_buf()).collect();
    assert_eq!(paths.len(), 2);
    assert_ne!(paths[0], paths[1]);
    for path in &paths {
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    d.send(Message::Combine(CombineMessage::Close));
    assert!(paths.iter().all(|path| !path.exists()));
}

mod lifecycle_stress;

#[test]
fn pdfkit_renders_saved_ink_and_rectangle_in_color() {
    use prev_pdf::annotation::Rgb;
    use prev_pdf::geometry::Point;

    let untouched = prev_test_kit::place::numbered_packet_bytes(&[(612, 792); 2]);
    let (dir, path) = prev_test_kit::file_in_folder("Grade.pdf", &untouched);
    let (_other_dir, other) = prev_test_kit::file_in_folder("Grade.pdf", &untouched);
    let (mut driver, neighbor) = Driver::new().with_file(&other);
    let id = driver.open(&path);
    let mut ink = Annotation::new(
        new_id(),
        Kind::Ink(vec![vec![Point::new(270., 360.), Point::new(350., 400.)]]),
        Rect::new(270., 360., 350., 400.),
    );
    ink.style.color = Some(Rgb::new(0., 122. / 255., 1.));
    ink.style.line_width = 4.;
    let mut square = Annotation::new(new_id(), Kind::Square, Rect::new(390., 210., 550., 300.));
    square.style.color = Some(Rgb::new(0.93, 0.16, 0.14));
    square.style.line_width = 2.;
    for annotation in [ink, square] {
        driver.edit(
            id,
            AgentEdit::Add {
                page: 0,
                annotation,
            },
        );
    }
    let copy = dir.path().join("export.pdf");
    driver.export(id, &[], &copy);
    assert!(driver.run_until(LIMIT, |_| copy.is_file()));
    driver.close_and_wait(id, LIMIT);
    assert!(driver.pdf(neighbor).is_some());
    assert_eq!(std::fs::read(&other).unwrap(), untouched);
    assert!(notes_on_disk(&other).is_empty());

    // PDFKit reports the right colors even for a blank or black drawing.
    for file in [&path, &copy] {
        let png = file.with_extension("png");
        assert!(
            std::process::Command::new("swift")
                .arg("../../tools/pdfkit-render.swift")
                .arg(file)
                .arg("1")
                .arg(&png)
                .status()
                .unwrap()
                .success()
        );
        let page = ::image::open(png).unwrap().into_rgb8();
        let blue = page.get_pixel(620, 760).0;
        let red = page.get_pixel(780, 500).0;
        assert!(
            blue[0] < 30
                && (100..=150).contains(&blue[1])
                && blue[2] > 230
                && red[0] > 200
                && red[1] < 80
                && red[2] < 80,
            "{file:?} PDFKit pen {blue:?}, rectangle {red:?}"
        );
    }
}
#[test]
fn perform_save_writes_grade_immediately_to_intended_same_named_pdf() {
    let dir = crate::app::test_folder();
    let a_dir = dir.path().join("student-a");
    let b_dir = dir.path().join("student-b");
    std::fs::create_dir_all(&a_dir).unwrap();
    std::fs::create_dir_all(&b_dir).unwrap();
    let path_a = a_dir.join("Homework.pdf");
    let path_b = b_dir.join("Homework.pdf");
    std::fs::write(&path_a, fixture::form_fixture()).unwrap();
    std::fs::write(&path_b, fixture::form_fixture()).unwrap();
    let b_before = std::fs::read(&path_b).unwrap();

    // Save writes at once, however long until the next autosave.
    let mut driver = Driver::timed(60_000);
    let win_a = driver.open(&path_a);
    let _win_b = driver.open(&path_b);
    driver.edit(win_a, note("Perform Save Grade"));
    assert!(driver.run_until(LIMIT, |d| {
        d.pdf(win_a).is_some_and(|p| {
            !p.has_unsaved_in_flight_edits() && p.save_state() == prev::saving::SaveState::Owed
        })
    }));
    assert!(
        notes_on_disk(&path_a).is_empty(),
        "autosave should not have fired yet"
    );
    driver.send(Message::Perform(win_a, Action::Save));
    assert!(
        driver.run_until(Duration::from_secs(5), |d| {
            d.pdf(win_a)
                .is_some_and(|p| p.save_state() == prev::saving::SaveState::Saved)
        }),
        "Message::Perform(Action::Save) did not save immediately"
    );
    assert_eq!(notes_on_disk(&path_a), ["Perform Save Grade"]);
    assert_eq!(std::fs::read(&path_b).unwrap(), b_before);
}
mod clean_copy;
mod undo;

#[test]
fn quit_waits_for_combine_and_photo_exports() {
    use super::combine_ui::CombineDialog;
    let (dir, path) = png_in_folder(100, 100);
    let (mut d, id) = Driver::new().with_file(&path);
    d.prev.combine_dialog = Some(CombineDialog {
        saving: true,
        ..Default::default()
    });
    d.quit(id);
    d.send(Message::Nothing);
    assert!(d.prev.quit_in_progress());
    d.prev.combine_dialog = None;
    d.send(Message::Nothing);
    assert!(d.run_until(Duration::from_secs(5), |d| d.exited));

    for marked in [false, true] {
        let (mut d, id) = Driver::new().with_file(&path);
        if marked {
            d.open_photo_markup(id, Some("Grade B"), LIMIT);
        }
        let target = dir.path().join(format!("export-{marked}.png"));
        d.export_photo_png(id, &target);
        assert_eq!(d.prev.save_state(d.prev.doc(id)), SaveState::Saving);
        d.quit_and_wait(id, Duration::from_secs(5));
        assert_eq!(image_size(&target), (100, 100));
    }
}

/// Leaving would hide that there is no combined file.
#[test]
fn a_combine_that_fails_during_quit_keeps_cove_open_to_say_so() {
    use super::combine_ui::{CombineDialog, CombineMessage};
    let (_dir, path) = png_in_folder(100, 100);
    for system in [false, true] {
        let (mut d, id) = Driver::new().with_file(&path);
        d.prev.combine_dialog = Some(CombineDialog {
            saving: true,
            ..Default::default()
        });
        if system {
            d.send(Message::External(External::SystemQuitRequested));
        } else {
            d.quit(id);
        }
        assert!(d.prev.quit_in_progress());
        let full = Err("The disk is full.".to_owned());
        d.send(Message::Combine(CombineMessage::Saved(
            0,
            "x.pdf".into(),
            full,
        )));
        assert!(!d.run_until(Duration::from_millis(300), |d| d.exited));
        assert!(!d.prev.quit_in_progress());
        assert!(!system || d.prev.system_quit_replies == [false]);
        let dialog = d.prev.combine_dialog.as_ref().unwrap();
        assert_eq!(dialog.error.as_deref(), Some("The disk is full."));
    }
}

#[test]
fn quit_discard_and_cancel_cover_all_marked_photos() {
    use image_window::{CloseChoice, Message as I};
    let (_a, a) = png_in_folder(100, 100);
    let (_b, b) = png_in_folder(100, 100);
    let (_c, c) = form_in_folder();
    let (mut d, first) = Driver::new().with_file(&a);
    let second = d.open(&b);
    d.open(&c);
    d.open_photo_markup(first, Some("Grade A"), LIMIT);
    d.open_photo_markup(second, Some("Grade B"), LIMIT);
    let (one, two) = (d.prev.doc(first), d.prev.doc(second));
    d.quit(first);
    assert_eq!(d.prev.close_prompts.len(), 2);
    d.send_image(one, I::Close(CloseChoice::Cancel));
    assert!(d.prev.close_prompts.is_empty());
    assert!(!d.images(second).unwrap().blocks_shortcut_input());
    d.send_image(two, I::Close(CloseChoice::Discard));
    assert!(d.prev.closing.is_empty());
    d.quit(first);
    d.send_image(one, I::Close(CloseChoice::Discard));
    assert_eq!(d.prev.close_prompts.len(), 1);
    d.send_image(two, I::Close(CloseChoice::Cancel));
    d.quit(first);
    assert_eq!(d.prev.close_prompts.len(), 2);
    d.send_image(one, I::Close(CloseChoice::Discard));
    d.send_image(two, I::Close(CloseChoice::Discard));
    assert!(d.run_until(Duration::from_secs(5), |d| d.exited));
    assert!(d.closed.is_empty());
}

#[test]
fn close_and_quit_write_photo_inspector_drafts() {
    use image_window::Message as I;
    for quit in [false, true] {
        let dir = crate::app::test_folder();
        let path = dir.path().join("photo.jpg");
        ::image::RgbImage::new(20, 20).save(&path).unwrap();
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        d.send_image(doc, I::InspectorLoaded(0, Default::default(), true, vec![]));
        d.send_image(doc, I::DescriptionChanged("Student work".into()));
        d.send_image(doc, I::KeywordsChanged("lab, graded".into()));
        assert_eq!(d.prev.save_state(doc), SaveState::Owed);
        if quit {
            d.quit_and_wait(id, Duration::from_secs(5));
        } else {
            d.close_and_wait(id, Duration::from_secs(5));
        }
        let details = prev_image::metadata::read(&std::fs::read(path).unwrap());
        assert_eq!(details.description.as_deref(), Some("Student work"));
        assert_eq!(details.keywords, ["lab", "graded"]);
    }
}

#[test]
fn cancel_quit_dismisses_sibling_markdown_and_photo_questions() {
    use iced::widget::text_editor;
    use markdown::{LeaveChoice, Message as M};
    let (dir, path) = png_in_folder(100, 100);
    let (mut d, window) = Driver::new().with_file(&path);
    d.open_photo_markup(window, Some("Grade A"), LIMIT);
    let photo = d.prev.doc(window);
    let notes = dir.path().join("notes.md");
    std::fs::write(&notes, "Notes").unwrap();
    let (_, md) = d.open_markdown(&notes, LIMIT);
    d.send_markdown(md, M::ToggleEdit);
    d.send_markdown(
        md,
        M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
    );
    d.quit(window);
    assert_eq!(d.prev.close_prompts.len(), 2);
    d.send_markdown(md, M::LeaveDecision(LeaveChoice::Cancel));
    assert!(d.prev.close_prompts.is_empty());
    assert!(!d.images(window).unwrap().blocks_shortcut_input());
    d.quit(window);
    let _ = d.prev.shortcut(photo, Action::Escape);
    assert!(d.prev.close_prompts.is_empty());
    assert!(d.prev.markdown_mut(md).unwrap().edit_sheet_id().is_none());
    assert!(d.prev.markdown_mut(md).unwrap().has_unsaved_edits());
}

#[test]
fn failed_insert_holds_close_until_acknowledged_without_claiming_a_failed_save() {
    use prev_app::pdf::window::Message as Pdf;
    use prev_test_kit::reading;
    let mut app = reading::pdf_fixture_with(900., "Grade.pdf", |p| {
        std::fs::write(p, prev_test_kit::save::form_pdf()).unwrap();
    });
    let path = app.pdf().path().to_owned();
    let original = std::fs::read(&path).unwrap();
    app.send_pdf(Pdf::InsertChosen(Ok(vec![
        path.with_file_name("missing.pdf"),
    ])));
    reading::finish(&mut app);
    app.send(Message::CloseRequested(app.id));
    reading::finish(&mut app);
    assert_eq!(app.pdf().save_state(), SaveState::Failed);
    assert!(reading::label_bounds(&mut app, "Pages couldn’t be inserted").is_some());
    assert!(reading::label_bounds(&mut app, "Close Without Saving").is_none());
    reading::toolbar_click_label(&mut app, "OK");
    assert_eq!(app.pdf().save_state(), SaveState::Saved);
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn print_and_link_replies_preserve_a_real_save_failure() {
    use pdf_window::Message::{OpenUriFinished, PrintFinished, PrintReady};
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    let doc = d.prev.doc(w);
    d.send_pdf(doc, OpenUriFinished(Err("Link failed".into())));
    assert_eq!(d.pdf(w).unwrap().notice(), Some("Link failed"));
    d.send_pdf(doc, PrintFinished(Err("Print failed".into())));
    assert_eq!(d.pdf(w).unwrap().notice(), Some("Print failed"));
    d.send_pdf(doc, pdf_window::Message::DismissNotice);
    let _guard = ReadOnlyFolder::lock_parent(&path);
    d.edit(w, fill(&path, "Grade A"));
    d.save_now(w);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Failed));
    let notice = d.pdf(w).unwrap().notice().unwrap().to_owned();
    assert!(notice.starts_with("Could not save"));
    for reply in [
        PrintReady(
            Err("Print preparation failed".into()),
            prev::pdf::arrivals::Arrivals::default().begin(),
        ),
        PrintFinished(Ok(())),
        OpenUriFinished(Ok(())),
        PrintFinished(Err("Print failed".into())),
        OpenUriFinished(Err("Link failed".into())),
    ] {
        d.send_pdf(doc, reply);
        assert_eq!(d.pdf(w).unwrap().notice(), Some(notice.as_str()));
    }
}

#[test]
fn combine_begins_with_the_photo_or_drawing_that_is_open() {
    for name in ["scan.png", "graph.svg"] {
        let dir = crate::app::test_folder();
        let path = std::fs::canonicalize(dir.path()).unwrap().join(name);
        if name.ends_with("png") {
            ::image::RgbaImage::new(40, 20).save(&path).unwrap();
        } else {
            let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#;
            std::fs::write(&path, svg).unwrap();
        }
        let (mut d, id) = Driver::new().with_file(&path);
        let open = d.prev.open_combine_dialog(id);
        d.add(open);
        assert!(
            d.run_until(LIMIT, |d| {
                d.prev.combine_dialog.as_ref().unwrap().valid_count() == 1
            }),
            "{name}"
        );
        let dialog = d.prev.combine_dialog.as_ref().unwrap();
        assert_eq!(dialog.entries[0].path, path);
    }
}
