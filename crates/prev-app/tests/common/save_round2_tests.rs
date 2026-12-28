//! Saving, export, print, Finder-lock, external-replacement, and page-targeting
//! safeguards across PDF, photo, and Markdown documents (consolidated from
//! saving rounds 2, 3, and step 6).

use super::*;
use prev_pdf::engine::ExportOptions;
use std::sync::Arc;

const AMPLE: Duration = Duration::from_secs(10);

pub(super) fn form_fixture_in_folder() -> (tempfile::TempDir, PathBuf) {
    prev_test_kit::file_in_folder("original.pdf", fixture::form_fixture())
}

fn page_count(path: &Path, password: Option<&str>) -> Option<usize> {
    let mut document = MupdfEngine.open(path).ok()?;
    if document.needs_password() && !document.authenticate(password?) {
        return None;
    }
    document.page_count().ok()
}

fn form_state(path: &Path, password: Option<&str>) -> (bool, Option<Vec<(String, String)>>) {
    let mut document = MupdfEngine.open(path).unwrap();
    let asked = document.needs_password();
    if asked && !password.is_some_and(|pw| document.authenticate(pw)) {
        return (asked, None);
    }
    let fields = document
        .fields(0)
        .ok()
        .map(|fields| fields.into_iter().map(|f| (f.name, f.value)).collect());
    (asked, fields)
}

fn field_value(state: &(bool, Option<Vec<(String, String)>>), name: &str) -> Option<String> {
    state
        .1
        .as_ref()?
        .iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value.clone())
}

fn notice(driver: &Driver, id: window::Id) -> Option<String> {
    driver
        .pdf(id)
        .and_then(|pdf| pdf.shown_notice())
        .map(str::to_owned)
}

fn student(name: &str) -> Vec<u8> {
    let content = |page: usize| {
        let mut stream = vec![b' '; 96 * 1024];
        stream.extend_from_slice(
            format!("\nBT /F1 18 Tf 50 400 Td ({name} STUDENT PAGE {page}) Tj ET\n").as_bytes(),
        );
        fixture::stream_object("", &stream)
    };
    let page = |contents: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {contents} 0 R \
/Resources << /Font << /F1 6 0 R >> >> >>"
        )
        .into_bytes()
    };
    fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_vec(),
        page(7),
        page(8),
        page(9),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        content(1),
        content(2),
        content(3),
    ])
}

fn has_text(path: &Path, text: &str) -> bool {
    let document = MupdfEngine.open(path).unwrap();
    (0..document.page_count().unwrap()).any(|page| {
        document
            .display(page)
            .and_then(|display| display.search(text))
            .is_ok_and(|hits| !hits.is_empty())
    })
}

pub(super) fn student_in_folder(name: &str) -> (tempfile::TempDir, PathBuf) {
    prev_test_kit::file_in_folder("original.pdf", student(name))
}

fn all_notes(path: &Path) -> Vec<String> {
    let document = MupdfEngine.open(path).unwrap();
    (0..document.page_count().unwrap())
        .flat_map(|page| document.annotations(page).unwrap())
        .map(|annotation| annotation.contents)
        .collect()
}

fn saved(driver: &Driver, id: window::Id) -> bool {
    driver.pdf(id).unwrap().save_state() == SaveState::Saved
}

/// Longer than any test here, so only what a test sends can start a save.
const NO_AUTOSAVE: u64 = 600_000;

/// Waits until the window has heard back about every edit.
fn edits_heard(driver: &mut Driver, id: window::Id) {
    assert!(driver.run_until(AMPLE, |d| {
        let pdf = d.pdf(id).unwrap();
        pdf.edits() > 0 && !pdf.viewer().unwrap().has_edits_in_flight()
    }));
}

/// Failed Close, Autosave, or Share writes are never retried automatically once
/// the folder becomes writable again.
#[test]
fn a_failed_write_is_never_tried_again() {
    let triggers = ["close", "autosave", "share"];
    for trigger in triggers {
        let (_dir, path) = form_fixture_in_folder();
        let before = std::fs::read(&path).unwrap();
        let (mut driver, id) = Driver::timed(NO_AUTOSAVE).with_file(&path);
        driver.send(Message::WindowFocused(id));
        driver.edit(id, note("Before failure"));
        edits_heard(&mut driver, id);
        let guard = ReadOnlyFolder::lock_parent(&path);
        match trigger {
            "close" => {
                driver.send(Message::CloseRequested(id));
                assert!(
                    driver.run_until(AMPLE, |d| {
                        notice(d, id).is_some_and(|n| n.starts_with("Could not save"))
                    }),
                    "{trigger}"
                );
            }
            "autosave" => {
                let generation = driver.pdf(id).unwrap().edits();
                driver.send_pdf(
                    driver.prev.doc(id),
                    pdf_window::Message::AutosaveDue(generation),
                );
                assert!(
                    driver.run_until(AMPLE, |d| {
                        notice(d, id).is_some_and(|n| n.starts_with("Could not save"))
                    }),
                    "{trigger}"
                );
            }
            "share" => {
                driver.send(Message::External(External::SaveForShare));
                assert!(
                    driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()),
                    "{trigger}"
                );
                driver.run_for(Duration::from_millis(100));
                assert!(!driver.pdf(id).unwrap().share_status().permits(true));
            }
            _ => unreachable!(),
        }
        drop(guard);
        // The edit's own autosave comes due with the folder writable again.
        let generation = driver.pdf(id).unwrap().edits();
        let doc = driver.prev.doc(id);
        driver.send_pdf(doc, pdf_window::Message::AutosaveDue(generation));
        let pdf = driver.pdf(id).unwrap();
        assert!(!pdf.has_saves_running(), "{trigger}: tried again");
        assert_eq!(page_count(&path, None), Some(1), "{trigger}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{trigger}");
    }
}

/// Edits after a failed write stay in the window, never touch the original,
/// and Export a Copy recovers all of them cleanly.
#[test]
fn edits_after_a_failed_write_stay_in_the_window_and_export_whole() {
    let (dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::timed(NO_AUTOSAVE).with_file(&path);
    driver.edit(id, note("Before failure"));
    edits_heard(&mut driver, id);
    let guard = ReadOnlyFolder::lock_parent(&path);
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| {
        notice(d, id).is_some_and(|n| n.starts_with("Could not save"))
    }));
    drop(guard);
    driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Cancel);
    driver.edit(id, note("Later grade"));
    edits_heard(&mut driver, id);
    let generation = driver.pdf(id).unwrap().edits();
    let doc = driver.prev.doc(id);
    driver.send_pdf(doc, pdf_window::Message::AutosaveDue(generation));
    assert!(!driver.pdf(id).unwrap().has_saves_running());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let copy = dir.path().join("copy.pdf");
    driver.export(id, &[], &copy);
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(150));
    assert_eq!(page_count(&copy, None), Some(1));
    assert_eq!(notes_on_disk(&copy), ["Before failure", "Later grade"]);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn the_document_thread_never_writes_again_after_a_failed_write() {
    use iced::futures::executor::block_on;
    use prev_pdf::worker::{DocumentHandle, Edit, flatten};
    let (dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let engine: Arc<dyn prev_pdf::engine::Engine> = Arc::new(MupdfEngine);
    let (handle, opened) = DocumentHandle::open(engine, path.clone());
    block_on(opened).unwrap().unwrap();
    let mut annotation = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = "Grade".into();
    flatten(block_on(handle.edit(0, Edit::Add(annotation, None)))).unwrap();
    assert!(
        flatten(block_on(
            handle.save(Box::new(|_| Err("No space left on device".into())))
        ))
        .is_err()
    );
    let target = path.clone();
    assert!(
        flatten(block_on(handle.save(Box::new(move |bytes| {
            prev_store::atomic::write(&target, bytes).map_err(|e| e.to_string())
        }))))
        .is_err()
    );
    assert_eq!(page_count(&path, None), Some(1));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let copy = dir.path().join("copy.pdf");
    let dest = copy.clone();
    flatten(block_on(handle.export(
        ExportOptions::default(),
        Box::new(move |bytes| prev_store::atomic::write(&dest, bytes).map_err(|e| e.to_string())),
    )))
    .unwrap();
    assert_eq!(page_count(&copy, None), Some(1));
    assert_eq!(notes_on_disk(&copy), ["Grade"]);
}

/// Whole exports (plain or password-protected) never alter the original's
/// password, and subsequent active field edits reach the original cleanly.
#[test]
fn whole_exports_preserve_original_password_across_close_quit_and_copy_passwords() {
    for act in ["close", "quit", "second export"] {
        let (dir, path) = form_fixture_in_folder();
        std::fs::write(
            &path,
            protect_pdf(&std::fs::read(&path).unwrap(), "original"),
        )
        .unwrap();
        let mut driver = Driver::timed(25);
        let id = driver.open_locked(&path, "original");
        let first = dir.path().join("first.pdf");
        driver.export(id, &[], &first);
        assert!(driver.run_until(AMPLE, |_| first.is_file()), "{act}");
        driver.run_for(Duration::from_millis(50));
        click_field(&mut driver, id, "name");
        type_text(&mut driver, id, "Completed form");
        driver.run_for(Duration::from_millis(80));
        match act {
            "close" => driver.close_and_wait(id, AMPLE),
            "quit" => driver.quit_and_wait(id, AMPLE),
            _ => {
                let second = dir.path().join("second.pdf");
                driver.export(id, &[], &second);
                assert!(driver.run_until(AMPLE, |_| second.is_file()), "{act}");
                driver.run_for(Duration::from_millis(100));
            }
        }
        driver.run_for(Duration::from_millis(80));
        let state = form_state(&path, Some("original"));
        assert!(state.0 && state.1.is_some(), "{act}");
        assert_eq!(
            field_value(&state, "name").as_deref(),
            Some("Completed form")
        );
        assert_eq!(page_count(&path, Some("original")), Some(1));
    }

    // Exported copy's password never leaks onto the original (protected or not).
    for original_pw in [None, Some("original")] {
        let (dir, path) = form_fixture_in_folder();
        let mut driver = Driver::timed(25);
        let id = match original_pw {
            Some(pw) => {
                std::fs::write(&path, protect_pdf(&std::fs::read(&path).unwrap(), pw)).unwrap();
                driver.open_locked(&path, pw)
            }
            None => driver.open(&path),
        };
        let copy = dir.path().join("copy.pdf");
        driver.export(id, &password_choices("copy"), &copy);
        assert!(driver.run_until(AMPLE, |_| copy.is_file()));
        driver.run_for(Duration::from_millis(50));
        click_field(&mut driver, id, "name");
        type_text(&mut driver, id, "New grade");
        driver.run_for(Duration::from_millis(80));
        driver.close_and_wait(id, AMPLE);
        let state = form_state(&path, original_pw);
        assert_eq!(state.0, original_pw.is_some());
        assert_eq!(field_value(&state, "name").as_deref(), Some("New grade"));
        let mut doc = MupdfEngine.open(&path).unwrap();
        if doc.needs_password() {
            assert!(!doc.authenticate("copy"));
        }
        assert!(form_state(&copy, Some("copy")).0);
    }

    // Selected-page and picture exports keep a protected original's password.
    for (name, choices, copy_name) in [
        (
            "selected",
            vec![pdf_window::ExportMessage::SelectedOnly(true)],
            "copy.pdf",
        ),
        (
            "picture",
            vec![pdf_window::ExportMessage::Format(
                prev::pdf::export::Format::Png,
            )],
            "copy.png",
        ),
    ] {
        let (dir, path) = form_fixture_in_folder();
        std::fs::write(&path, protect_pdf(&std::fs::read(&path).unwrap(), "secret")).unwrap();
        let copy = dir.path().join(copy_name);
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "secret");
        driver.edit(id, note("Grade B"));
        driver.export(id, &choices, &copy);
        assert!(driver.run_until(AMPLE, |_| copy.is_file()), "{name}");
        driver.run_for(Duration::from_millis(200));
        driver.close_and_wait(id, AMPLE);
        assert!(MupdfEngine.open(&path).unwrap().needs_password(), "{name}");
        assert_eq!(
            notes_unlocked(&path, Some("secret")),
            Some(vec!["Grade B".into()])
        );
    }
}

#[test]
fn a_slow_write_never_holds_up_the_window() {
    use std::io::Write;
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.send(Message::WindowFocused(id));
    let hash = path
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    let folder = prev_store::paths::locations()
        .unwrap()
        .versions
        .join(format!("{hash:016x}"));
    std::fs::create_dir_all(&folder).unwrap();
    let fifo = folder.join("index.toml");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let (entered, ready) = std::sync::mpsc::channel();
    let (release, held) = std::sync::mpsc::channel();
    let stall = std::thread::spawn(move || {
        let path = fifo;
        let mut fifo = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        entered.send(()).unwrap();
        let _ = held.recv_timeout(Duration::from_secs(3));
        // A list that is empty is read once more, and nobody would write again.
        std::fs::remove_file(path).unwrap();
        fifo.write_all(b"").unwrap();
    });
    driver.edit(id, note("Slow grade"));
    driver.run_for(Duration::from_millis(100));
    let task = driver.prev.begin_close(id, None);
    driver.add(task);
    ready.recv_timeout(AMPLE).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    driver.send(Message::WindowFocused(id));
    let took = started.elapsed();
    let _ = release.send(());
    stall.join().unwrap();
    assert!(took < Duration::from_millis(500), "waited {took:?}");
    assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id)));
    assert_eq!(notes_on_disk(&path), ["Slow grade"]);
}

#[test]
fn a_keyboard_colour_change_does_not_hold_up_quit() {
    for quit in [true, false] {
        let (_dir, path) = png_in_folder(40, 20);
        let before = std::fs::read(&path).unwrap();
        let (mut driver, id) = Driver::timed(25).with_file(&path);
        driver.send(Message::WindowFocused(id));
        driver.send_image(
            driver.prev.doc(id),
            image_window::Message::TogglePanel(image_window::Panel::AdjustColor),
        );
        driver.edit_image(
            driver.prev.doc(id),
            image_window::Edit::Color(prev_image::edit::ColorAdjust {
                exposure: 0.5,
                ..Default::default()
            }),
        );
        driver.run_for(Duration::from_millis(250));
        if quit {
            driver.quit_and_wait(id, Duration::from_secs(8));
        } else {
            driver.close_and_wait(id, Duration::from_secs(8));
        }
        assert_ne!(std::fs::read(&path).unwrap(), before, "quit={quit}");
    }
}

#[test]
fn export_a_copy_recovers_typing_and_all_pages_regardless_of_selection() {
    // Active form typing recovered via Export a Copy.
    let (dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let copy = dir.path().join("recovered.pdf");
    let (mut driver, id) = Driver::new().with_file(&path);
    let guard = ReadOnlyFolder::lock_parent(&path);
    driver.edit(id, note("First grade"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| {
        notice(d, id).is_some_and(|n| n.starts_with("Could not save"))
    }));
    drop(guard);
    driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Cancel);
    click_field(&mut driver, id, "name");
    type_text(&mut driver, id, "Final name");
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(120));
    driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Export);
    driver.send_pdf(
        driver.prev.doc(id),
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
    );
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(150));
    assert_eq!(field_on_disk(&copy, "name").value, "Final name");
    assert_eq!(notes_on_disk(&copy), ["First grade"]);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // Selected thumbnails still export all 3 pages including page 3's grade.
    let (_dir, path) = student_in_folder("OLD");
    let elsewhere = crate::app::test_folder();
    let copy = elsewhere.path().join("recovery.pdf");
    let (mut driver, id) = Driver::new().with_file(&path);
    let before = std::fs::read(&path).unwrap();
    let guard = ReadOnlyFolder::lock_parent(&path);
    let mut annotation = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = "Grade on page three".into();
    driver.edit(
        id,
        AgentEdit::Add {
            page: 2,
            annotation,
        },
    );
    driver.run_for(Duration::from_millis(150));
    let doc = driver.prev.doc(id);
    driver.send_pdf(doc, pdf_window::Message::ThumbnailPressed(0));
    driver.send_pdf(doc, pdf_window::Message::ThumbnailsReleased);
    driver.send(Message::Modifiers(id, Modifiers::SHIFT));
    driver.send_pdf(doc, pdf_window::Message::ThumbnailPressed(1));
    driver.send_pdf(doc, pdf_window::Message::ThumbnailsReleased);
    driver.send(Message::Modifiers(id, Modifiers::default()));
    assert_eq!(driver.viewer(id).selected_pages.len(), 2);
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(250));
    driver.unsaved_choice(doc, pdf_window::UnsavedChoice::Export);
    driver.send_pdf(
        doc,
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
    );
    let exported = driver.run_until(AMPLE, |_| copy.is_file());
    driver.run_for(Duration::from_millis(150));
    drop(guard);
    assert!(exported);
    assert_eq!(page_count(&copy, None), Some(3));
    assert_eq!(all_notes(&copy), ["Grade on page three"]);
    assert!(has_text(&copy, "OLD STUDENT PAGE 3"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

fn printed_copy(driver: &mut Driver, id: window::Id) -> (tempfile::TempDir, PathBuf) {
    let before = driver.printed.len();
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
    assert!(driver.run_until(AMPLE, |d| d.printed.len() > before));
    let dir = crate::app::test_folder();
    let path = dir.path().join("printed.pdf");
    std::fs::write(&path, driver.printed.last().unwrap()).unwrap();
    (dir, path)
}

#[test]
fn print_uses_live_window_edits_keeps_hidden_layers_and_never_corrupts_saves() {
    // 1. Replaced on disk -> prints the window's document with live grade.
    let (_dir, path) = student_in_folder("OLD");
    let (mut driver, id) = Driver::new().with_file(&path);
    replace_on_disk(&path, &student("NEW"));
    driver.edit(id, note("Grade for first student"));
    let (_pd, printed) = printed_copy(&mut driver, id);
    assert!(has_text(&printed, "OLD STUDENT PAGE 1") && !has_text(&printed, "NEW STUDENT"));
    assert_eq!(page_count(&printed, None), Some(3));
    assert_eq!(notes_on_disk(&printed), ["Grade for first student"]);

    // 2. Typing + note + page turn printed without modifying disk file.
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::new().with_file(&path);
    click_field(&mut driver, id, "name");
    type_text(&mut driver, id, "Typed name");
    driver.edit(id, note("Grade A"));
    driver.page_action(driver.prev.doc(id), pdf_window::PageAction::RotateRight);
    let (_pd, printed) = printed_copy(&mut driver, id);
    assert_eq!(notes_on_disk(&printed), ["Grade A"]);
    assert_eq!(field_on_disk(&printed, "name").value, "Typed name");
    let size = MupdfEngine.open(&printed).unwrap().page_size(0).unwrap();
    assert!(size.width > size.height);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // 3. Protected form prints unlocked private copy.
    let (_dir, path) = form_fixture_in_folder();
    std::fs::write(
        &path,
        protect_pdf(&std::fs::read(&path).unwrap(), "original"),
    )
    .unwrap();
    let mut driver = Driver::new();
    let id = driver.open_locked(&path, "original");
    driver.edit(id, note("Protected grade"));
    let (_pd, printed) = printed_copy(&mut driver, id);
    assert_eq!(notes_on_disk(&printed), ["Protected grade"]);

    // 4. Hidden answer-key OCG stays hidden before and after grading.
    let worksheet = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] /D << /Name (Student) \
/BaseState /ON /OFF [5 0 R] /Order [5 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 200] /Resources << /Font << /F1 6 0 R \
>> /Properties << /Key 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        fixture::stream_object(
            "",
            b"BT /F1 16 Tf 12 160 Td (Student worksheet) Tj ET\n/OC /Key BDC 1 0 0 rg 20 20 90 \
60 re f BT /F1 16 Tf 12 110 Td (TEACHER ANSWER 42) Tj ET EMC",
        ),
        b"<< /Type /OCG /Name (Answer key) >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    let drawn = |bytes: &[u8]| {
        MupdfEngine
            .open_bytes(bytes)
            .unwrap()
            .display(0)
            .unwrap()
            .render(
                1.0,
                prev_pdf::geometry::PixelRect {
                    x: 0,
                    y: 0,
                    width: 240,
                    height: 200,
                },
            )
            .unwrap()
            .pixels
    };
    let lower_red = |px: &[u8]| {
        px.as_chunks::<4>()
            .0
            .iter()
            .skip(240 * 100)
            .filter(|p| p[0] > 200 && p[1] < 64)
            .count()
    };
    assert_eq!(lower_red(&drawn(&worksheet)), 0);
    let (_dir, path) = prev_test_kit::file_in_folder("worksheet.pdf", &worksheet);
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
    assert!(driver.run_until(AMPLE, |d| d.printed.len() == 1));
    assert_eq!(drawn(&driver.printed[0]), drawn(&worksheet));
    driver.edit(id, note("Grade 10/10"));
    driver.run_for(Duration::from_millis(80));
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
    assert!(driver.run_until(AMPLE, |d| d.printed.len() == 2));
    assert_eq!(lower_red(&drawn(&driver.printed[1])), 0);

    // 5. Interleaved printing never corrupts autosaves.
    let (_dir, path) = form_fixture_in_folder();
    let (mut driver, id) = Driver::timed(25).with_file(&path);
    for (round, grade) in ["First grade", "Second grade", "Third grade"]
        .into_iter()
        .enumerate()
    {
        driver.edit(id, note(grade));
        driver.run_for(Duration::from_millis(15));
        driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
        assert!(driver.run_until(AMPLE, |d| d.printed.len() == round + 1));
        assert!(driver.run_until(AMPLE, |_| notes_on_disk(&path).len() == round + 1));
    }
    let doc = MupdfEngine.open(&path).unwrap();
    assert!(!doc.was_repaired() && doc.page_count().unwrap() == 1);
    assert_eq!(
        notes_on_disk(&path),
        ["First grade", "Second grade", "Third grade"]
    );
}

#[test]
fn a_repaired_file_saves_a_clean_copy_and_keeps_the_original() {
    let (dir, path) = form_fixture_in_folder();
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes
        .windows(10)
        .rposition(|w| w == b"startxref\n")
        .unwrap()
        + 10;
    bytes[at] = b'9';
    std::fs::write(&path, &bytes).unwrap();
    assert!(MupdfEngine.open(&path).unwrap().was_repaired());
    let (mut driver, id) = Driver::new().with_file(&path);
    assert!(driver.pdf(id).unwrap().notice().unwrap().contains("repair"));
    driver.edit(id, note("Repaired grade"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).unwrap().save_failed()));
    let copy = dir.path().join("recovered.pdf");
    let doc = driver.prev.doc(id);
    driver.unsaved_choice(doc, pdf_window::UnsavedChoice::Export);
    driver.send_pdf(
        doc,
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
    );
    assert!(driver.run_until(AMPLE, |d| !d.pdf(id).unwrap().has_exports_running()));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    qpdf_check(&copy);
    assert_eq!(notes_on_disk(&copy), ["Repaired grade"]);
    assert!(!MupdfEngine.open(&copy).unwrap().was_repaired());
}

#[test]
fn every_kind_of_edit_is_written_by_close_quit_share_and_export() {
    use prev_pdf::annotation::TextMarkup;
    use prev_pdf::geometry::Quad;
    for act in &["close", "quit", "share", "export"] {
        for tab in [false, true] {
            let (dir, path) = form_fixture_in_folder();
            let copy = dir.path().join("copy.pdf");
            let (mut driver, id) = Driver::new().with_file(&path);
            driver.send(Message::WindowFocused(id));
            let rect = Rect::new(72., 72., 200., 96.);
            let mut highlight = Annotation::new(
                new_id(),
                Kind::Markup {
                    style: TextMarkup::Highlight,
                    quads: vec![Quad::from(rect)],
                },
                rect,
            );
            highlight.contents = "Checked line".into();
            driver.edit(id, note("Grade B"));
            driver.edit(
                id,
                AgentEdit::Add {
                    page: 0,
                    annotation: highlight,
                },
            );
            driver.edit(
                id,
                AgentEdit::Field {
                    page: 0,
                    field: Box::new(field_on_disk(&path, "agree")),
                    value: "Yes".into(),
                },
            );
            driver.page_action(driver.prev.doc(id), pdf_window::PageAction::RotateRight);
            click_field(&mut driver, id, "name");
            type_text(&mut driver, id, "Latest field");
            if tab {
                driver.send(Message::Key(
                    id,
                    Key::Named(keyboard::key::Named::Tab),
                    keyboard::Modifiers::default(),
                ));
            }
            match *act {
                "close" => driver.close_and_wait(id, AMPLE),
                "quit" => driver.quit_and_wait(id, AMPLE),
                "share" => {
                    driver.send(Message::External(External::SaveForShare));
                    let mut permitted = false;
                    assert!(driver.run_until(AMPLE, |d| {
                        let done = d.prev.share_wait.is_none();
                        if done {
                            permitted = d.pdf(id).unwrap().share_status().permits(true);
                        }
                        done
                    }));
                    assert!(permitted, "tab={tab}");
                }
                _ => {
                    driver.export(id, &[], &copy);
                    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
                    driver.run_for(Duration::from_millis(200));
                }
            }
            let files: &[&Path] = if copy.is_file() {
                &[&path, &copy]
            } else {
                &[&path]
            };
            for file in files {
                assert_eq!(all_notes(file), ["Grade B", "Checked line"]);
                let state = form_state(file, None);
                assert_eq!(field_value(&state, "name").as_deref(), Some("Latest field"));
                assert_eq!(field_value(&state, "agree").as_deref(), Some("Yes"));
                let size = MupdfEngine.open(file).unwrap().page_size(0).unwrap();
                assert!(size.width > size.height);
            }
        }
    }
}

#[test]
fn multi_window_quit_and_locked_file_isolation() {
    // 2 and 3 windows with grades all flush on Quit (even pressed twice).
    for count in [2, 3] {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let mut driver = Driver::new();
        let mut windows = Vec::new();
        for i in 0..count {
            let path = folder.join(format!("{i}.pdf"));
            std::fs::write(&path, fixture::form_fixture()).unwrap();
            windows.push((driver.open(&path), path));
        }
        for (i, (id, _)) in windows.iter().enumerate() {
            driver.edit(*id, note(&format!("Grade {i}")));
        }
        driver.quit(windows[0].0);
        driver.quit(windows[0].0);
        assert!(driver.run_until(AMPLE, |d| d.exited));
        for (i, (_, path)) in windows.iter().enumerate() {
            assert_eq!(notes_on_disk(path), [format!("Grade {i}")]);
        }
    }

    // 3 windows closed at once (2 PDFs + 1 photo), middle locked: writable 2 save & close.
    {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let (one, two, three) = (
            folder.join("one.pdf"),
            folder.join("two.pdf"),
            folder.join("three.png"),
        );
        std::fs::write(&one, fixture::form_fixture()).unwrap();
        std::fs::write(&two, fixture::form_fixture()).unwrap();
        let two_before = std::fs::read(&two).unwrap();
        ImageFixture::rgba(&three, 40, 20, [255, 0, 0, 255]);
        let (mut driver, a) = Driver::new().with_file(&one);
        let (b, c) = (driver.open(&two), driver.open(&three));
        let lock = FinderLock::lock(&two);
        click_field(&mut driver, a, "name");
        type_text(&mut driver, a, "First");
        driver.edit(b, note("Second"));
        driver.edit_image(driver.prev.doc(c), image_window::Edit::RotateRight);
        for id in [a, b, c] {
            driver.send(Message::CloseRequested(id));
        }
        let settled = driver.run_until(AMPLE, |d| d.closed.contains(&a) && d.closed.contains(&c));
        driver.run_for(Duration::from_millis(200));
        drop(lock);
        assert!(settled && !driver.closed.contains(&b));
        assert_eq!(field_on_disk(&one, "name").value, "First");
        assert_eq!(image_size(&three), (20, 40));
        assert_eq!(std::fs::read(&two).unwrap(), two_before);
        assert!(edits_held(&driver, b));
    }

    // Quit with 3 PDFs, 1 locked: writable 2 save; all 3 stay open until Discard.
    {
        let dir = crate::app::test_folder();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let mut driver = Driver::timed(25);
        let windows: Vec<_> = (0..3)
            .map(|i| {
                let path = folder.join(format!("{i}.pdf"));
                std::fs::write(&path, fixture::form_fixture()).unwrap();
                (driver.open(&path), path)
            })
            .collect();
        let lock = FinderLock::lock(&windows[1].1);
        for (i, (id, _)) in windows.iter().enumerate() {
            driver.edit(*id, note(&format!("Grade {i}")));
        }
        driver.send(Message::External(External::Menu(Action::Quit)));
        // Wait for both writable PDFs to finish saving and the locked PDF's save
        // to fail, instead of a fixed 250 ms wall-clock wait that flakes under load.
        assert!(driver.run_until(AMPLE, |d| {
            d.pdf(windows[0].0)
                .is_some_and(|p| p.save_state() == prev::saving::SaveState::Saved)
                && d.pdf(windows[2].0)
                    .is_some_and(|p| p.save_state() == prev::saving::SaveState::Saved)
                && d.pdf(windows[1].0)
                    .is_some_and(|p| p.save_failed() && !p.has_saves_running())
        }));
        driver.run_for(Duration::from_millis(50));
        assert!(!driver.exited && driver.prev.windows.len() == 3);
        assert_eq!(notes_on_disk(&windows[0].1), ["Grade 0"]);
        assert_eq!(notes_on_disk(&windows[2].1), ["Grade 2"]);
        assert!(notes_on_disk(&windows[1].1).is_empty());
        driver.unsaved_choice(
            driver.prev.doc(windows[1].0),
            pdf_window::UnsavedChoice::Discard,
        );
        assert!(driver.run_until(AMPLE, |d| d.closed.contains(&windows[1].0)));
        driver.send(Message::External(External::Menu(Action::Quit)));
        assert!(driver.run_until(AMPLE, |d| d.exited));
        drop(lock);
    }
}

#[test]
fn finder_locked_pdf_photo_and_markdown_report_plain_messages_and_protect_originals() {
    // 1. PDF locked: plain message + lasting notice + Discard; second ⌘S keeps locked sentence.
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::new().with_file(&path);
    let lock = FinderLock::lock(&path);
    driver.edit(id, note("Grade B"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| {
        notice(d, id).is_some_and(|n| n.starts_with("Could not save"))
    }));
    driver.run_for(Duration::from_millis(200));
    let expected_locked = "Could not save this file because it is locked in Finder. \
                           Your changes are still in this window — export a copy to keep them.";
    assert_eq!(notice(&driver, id).as_deref(), Some(expected_locked));
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::DismissNotice);
    assert_eq!(
        notice(&driver, id).as_deref(),
        Some(
            "Cove could not save your latest changes to this file and will not try again, \
             as that could damage it. They are still in this window: export a copy to keep them."
        )
    );
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(200));
    assert!(!driver.closed.contains(&id));
    driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Discard);
    assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id)));
    drop(lock);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // A second ⌘S on locked PDF preserves the locked-file sentence.
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::new().with_file(&path);
    let lock = FinderLock::lock(&path);
    driver.edit(id, note("Grade B"));
    driver.run_for(Duration::from_millis(180));
    for _ in 0..2 {
        let save = driver.prev.shortcut(driver.prev.doc(id), Action::Save);
        driver.add(save);
        assert!(driver.run_until(AMPLE, |d| {
            d.pdf(id)
                .is_some_and(|p| p.save_failed() && !p.has_saves_running())
        }));
    }
    driver.run_for(Duration::from_millis(200));
    assert_eq!(notice(&driver, id).as_deref(), Some(expected_locked));
    drop(lock);
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // 2. Export through symlink alias after failed write never writes original.
    let (dir, path) = form_fixture_in_folder();
    let (mut driver, id) = Driver::timed(25).with_file(&path);
    let lock = FinderLock::lock(&path);
    driver.edit(id, note("Grade on locked original"));
    assert!(driver.run_until(AMPLE, |d| {
        d.prev.save_state(d.prev.doc(id)) == SaveState::Failed
    }));
    drop(lock);
    let alias = dir.path().join("other-spelling");
    std::os::unix::fs::symlink(path.parent().unwrap(), &alias).unwrap();
    let before = std::fs::read(&path).unwrap();
    driver.export(id, &password_choices("copy"), &alias.join("original.pdf"));
    assert!(driver.run_until(AMPLE, |d| !d.pdf(id).unwrap().has_exports_running()));
    driver.run_for(Duration::from_millis(50));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!MupdfEngine.open(&path).unwrap().needs_password());

    // 3. Photo locked (single + 2-photo filmstrip): warns, keeps warning across sibling save, saves when unlocked.
    let dir = crate::app::test_folder();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let (path_a, path_b) = (root.join("a.png"), root.join("b.png"));
    ImageFixture::rgba(&path_a, 40, 20, [200, 30, 30, 255]);
    ImageFixture::rgba(&path_b, 30, 16, [30, 120, 200, 255]);
    let mut driver = Driver::new();
    let Some(FileKind::Image(png)) = filetype::detect_path(&path_a).unwrap() else {
        panic!("expected png");
    };
    let open = driver.prev.open_images(vec![
        (path_a.clone(), Source::Raster(png)),
        (path_b.clone(), Source::Raster(png)),
    ]);
    driver.add(open);
    let id = *driver.prev.windows.keys().next().unwrap();
    assert!(driver.run_until(AMPLE, |d| {
        d.images(id).is_some_and(|i| i.shown_image().is_some())
    }));
    let expected_a =
        "Could not save a.png because it is locked in Finder. Unlock it there, then save again.";
    let lock = FinderLock::lock(&path_a);
    driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
    driver.send_image(driver.prev.doc(id), image_window::Message::Save);
    assert!(driver.run_until(AMPLE, |d| {
        d.images(id)
            .is_some_and(|i| i.notices().contains(&expected_a))
    }));
    // Saving photo B must keep A's warning.
    driver.send_image(driver.prev.doc(id), image_window::Message::Select(1));
    assert!(driver.run_until(AMPLE, |d| {
        d.images(id).is_some_and(|i| i.current_path() == path_b)
    }));
    driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
    driver.send_image(driver.prev.doc(id), image_window::Message::Save);
    assert!(driver.run_until(AMPLE, |_| image_size(&path_b) == (16, 30)));
    driver.run_for(Duration::from_millis(200));
    assert_eq!(image_size(&path_a), (40, 20));
    assert_eq!(driver.images(id).unwrap().notices(), [expected_a]);
    drop(lock);
    driver.send_image(driver.prev.doc(id), image_window::Message::Select(0));
    assert!(driver.run_until(AMPLE, |d| {
        d.images(id).is_some_and(|i| i.current_path() == path_a)
    }));
    driver.send_image(driver.prev.doc(id), image_window::Message::Save);
    assert!(driver.run_until(AMPLE, |d| {
        image_size(&path_a) == (20, 40) && d.images(id).unwrap().notices().is_empty()
    }));

    // 4. Markdown locked: warns on ⌘S, saves & clears notice once unlocked; Share works on Markdown.
    use prev::markdown::Message as M;
    let dir = crate::app::test_folder();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "# Notes\n\nGrade later.\n").unwrap();
    let mut driver = Driver::new();
    let (win, doc) = driver.open_markdown(&path, AMPLE);
    driver.send(Message::WindowFocused(win));
    let _ = prev::share_macos::take_settled();
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    driver.run_for(Duration::from_millis(80));
    assert_eq!(prev::share_macos::take_settled(), Some(true));

    driver.send(Message::Markdown(doc, M::ToggleEdit));
    driver.send_markdown(
        doc,
        M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    );
    let lock = FinderLock::lock(&path);
    driver.send(Message::Markdown(doc, M::SaveEdit));
    fn md(d: &Driver, doc: DocId) -> Option<&prev::markdown::MarkdownWindow> {
        match &d.prev.tab(doc)?.content {
            Content::Document(document) => document.markdown.as_deref(),
            Content::Start(_) => None,
        }
    }
    assert!(driver.run_until(AMPLE, |d| md(d, doc).is_some_and(|m| m.notice().is_some())));
    assert_eq!(
        md(&driver, doc).and_then(|m| m.notice()),
        Some(
            "Could not save this file because it is locked in Finder. Unlock it there, then save again."
        )
    );
    assert!(!std::fs::read_to_string(&path).unwrap().contains('!'));
    drop(lock);
    driver.send(Message::Markdown(doc, M::SaveEdit));
    assert!(driver.run_until(AMPLE, |d| {
        std::fs::read_to_string(&path).is_ok_and(|t| t.contains('!'))
            && md(d, doc).is_some_and(|m| m.notice().is_none())
    }));
}

#[test]
fn reading_and_quitting_leaves_files_alone() {
    let mut damaged = fixture::navigation_fixture();
    let at = damaged
        .windows(10)
        .rposition(|w| w == b"startxref\n")
        .unwrap()
        + 10;
    damaged[at] = b'0';
    let needs_appearances = String::from_utf8(form_pdf())
        .unwrap()
        .replace("/Fields [4 0 R]", "/NeedAppearances true /Fields [4 0 R]")
        .into_bytes();
    for (name, bytes) in [
        ("standard", fixture::navigation_fixture()),
        ("form", fixture::form_fixture()),
        ("damaged", damaged),
        ("no appearances", form_pdf()),
        ("needs appearances", needs_appearances),
    ] {
        let (_dir, path) = prev_test_kit::file_in_folder("original.pdf", &bytes);
        let (mut driver, id) = Driver::new().with_file(&path);
        driver.send(Message::WindowFocused(id));
        driver.run_for(Duration::from_millis(150));
        driver.quit_and_wait(id, AMPLE);
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
    }
}

#[test]
fn photo_print_export_and_autosave_close_keep_turns() {
    let dir = crate::app::test_folder();
    let path = dir.path().join("photo.jpg");
    ImageFixture::rgb(&path, 1200, 800, [230, 20, 20]);
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
    let (page, _) = driver.images(id).unwrap().printed_page().unwrap();
    let page = iced::futures::executor::block_on(page).unwrap();
    assert_eq!((page.picture.width, page.picture.height), (800, 1200));
    let copy = dir.path().join("copy.png");
    driver.export_photo_png(id, &copy);
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(200));
    assert_eq!(image_size(&copy), (800, 1200));

    // Closing a JPEG during autosave wait flushes the turn to disk.
    let dir = crate::app::test_folder();
    let path = dir.path().join("photo.jpg");
    ImageFixture::rgb(&path, 60, 40, [230, 20, 20]);
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit_image(driver.prev.doc(id), image_window::Edit::RotateRight);
    assert!(driver.run_until(AMPLE, |d| {
        d.images(id).unwrap().save_state() == SaveState::Owed
    }));
    assert_eq!(image_size(&path), (60, 40));
    driver.close_and_wait(id, AMPLE);
    assert_eq!(image_size(&path), (40, 60));
}

/// External atomic replacement (before or after first save) and in-place
/// overwrite are never overwritten; Export a Copy recovers the window's edits.
#[test]
fn external_replacement_and_overwrite_stay_untouched_and_export_recovers() {
    use std::io::Write;
    use std::os::unix::fs::MetadataExt;

    for (name, save_first, overwrite) in [
        ("replace after first save", true, false),
        ("replace before first save", false, false),
        ("in-place overwrite after save", true, true),
    ] {
        let (dir, path) = form_in_folder();
        let (mut driver, id) = Driver::timed(15).with_file(&path);
        if save_first {
            driver.edit(id, note("mine first"));
            assert!(driver.run_until(AMPLE, |d| {
                saved(d, id) && notes_on_disk(&path) == ["mine first"]
            }));
        }
        let theirs = dir.path().join("incoming.pdf");
        std::fs::write(&theirs, form_pdf()).unwrap();
        let other = driver.open(&theirs);
        driver.edit(other, note("theirs"));
        assert!(driver.run_until(AMPLE, |d| {
            saved(d, other) && notes_on_disk(&theirs) == ["theirs"]
        }));
        driver.close_and_wait(other, AMPLE);
        let bytes = std::fs::read(&theirs).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        if overwrite {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&path)
                .unwrap();
            file.write_all(&bytes).unwrap();
            file.sync_all().unwrap();
        } else {
            std::fs::rename(&theirs, &path).unwrap();
        }
        assert_eq!(
            std::fs::metadata(&path).unwrap().ino() == before.ino(),
            overwrite
        );

        let newest = if save_first {
            "mine second"
        } else {
            "mine only"
        };
        driver.edit(id, note(newest));
        assert!(driver.run_until(AMPLE, |d| {
            d.pdf(id).unwrap().save_state() == SaveState::Failed
                || std::fs::read(&path).unwrap() != bytes
        }));
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
        assert_eq!(driver.pdf(id).unwrap().save_state(), SaveState::Failed);
        let store = prev_store::versions::VersionStore::default_location().unwrap();
        assert_eq!(store.list(&path).len(), usize::from(save_first), "{name}");

        driver.send(Message::CloseRequested(id));
        assert!(!driver.closed.contains(&id));
        driver.unsaved_choice(driver.prev.doc(id), pdf_window::UnsavedChoice::Export);
        let recovered = dir.path().join("recovered.pdf");
        driver.send_pdf(
            driver.prev.doc(id),
            pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
                recovered.clone(),
            )))),
        );
        assert!(driver.run_until(AMPLE, |_| recovered.is_file()));
        let mut expected = if save_first {
            vec!["mine first"]
        } else {
            vec![]
        };
        expected.push(newest);
        assert_eq!(notes_on_disk(&recovered), expected, "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
    }
}

#[test]
fn step5_clean_share_after_export_then_replacement() {
    for did_export in [false, true] {
        let (dir, path) = form_in_folder();
        let (mut d, id) = Driver::timed(15).with_file(&path);
        d.edit(id, note("open student"));
        assert!(d.run_until(AMPLE, |d| saved(d, id)
            && notes_on_disk(&path) == ["open student"]));
        if did_export {
            let copy = dir.path().join("copied.pdf");
            d.export(id, &[], &copy);
            assert!(d.run_until(AMPLE, |_| copy.exists()));
            assert_eq!(notes_on_disk(&copy), ["open student"]);
        }
        d.send(Message::WindowFocused(id));
        let share = |d: &mut Driver| {
            let _ = prev::share_macos::take_settled();
            d.send(Message::External(External::SaveForShare));
            assert!(d.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
            prev::share_macos::take_settled()
        };
        if !did_export {
            assert_eq!(share(&mut d), Some(true));
        }
        let theirs = dir.path().join("incoming.pdf");
        std::fs::write(&theirs, form_pdf()).unwrap();
        let other = d.open(&theirs);
        d.edit(other, note("different student"));
        assert!(d.run_until(AMPLE, |d| saved(d, other)));
        d.close_and_wait(other, AMPLE);
        std::fs::rename(&theirs, &path).unwrap();
        d.send(Message::WindowFocused(id));
        assert!(saved(&d, id));
        assert_eq!(share(&mut d), Some(false));
        assert_eq!(notes_on_disk(&path), ["different student"]);
    }
}

#[test]
fn step5_quit_keeps_an_edit_in_an_already_settled_window() {
    let (_dir_a, a) = form_fixture_in_folder();
    let (_dir_b, b) = form_fixture_in_folder();
    let (mut d, wa) = Driver::new().with_file(&a);
    let wb = d.open(&b);
    d.edit(wb, note("B before Quit"));
    assert!(d.run_until(AMPLE, |d| d.pdf(wb).unwrap().edits() > 0));
    let release = d.block_pdf_worker(wb, AMPLE);
    d.quit(wb);
    assert!(d.run_until(AMPLE, |d| {
        !d.prev.closing.contains_key(&d.prev.doc(wa))
            && d.pdf(wb).unwrap().save_state() == SaveState::Saving
    }));
    d.edit(wa, note("A after Quit began"));
    assert!(d.run_until(AMPLE, |d| d.pdf(wa).unwrap().edits() > 0));
    release();
    assert!(d.run_until(AMPLE, |d| d.exited));
    assert_eq!(notes_on_disk(&b), ["B before Quit"]);
    assert_eq!(notes_on_disk(&a), ["A after Quit began"]);
}

/// Page deletion requires Command/Ctrl-Backspace on an active thumbnail selection;
/// plain Backspace deletes a selected annotation but never deletes a page; Find
/// clears thumbnail selection so stray keys never delete pages.
#[test]
fn thumbnail_and_annotation_backspace_targeting() {
    let page_cmd = Modifiers::LOGO;
    let select_second = |d: &mut Driver, id: window::Id| {
        let open = d.prev.shortcut(d.prev.doc(id), Action::Thumbnails);
        d.add(open);
        d.send_pdf(d.prev.doc(id), pdf_window::Message::ThumbnailPressed(1));
        d.send_pdf(d.prev.doc(id), pdf_window::Message::ThumbnailsReleased);
        assert_eq!(d.viewer(id).target_pages(), vec![1]);
    };
    let backspace = |d: &mut Driver, id: window::Id, mods: Modifiers| {
        d.send(Message::Key(
            id,
            Key::Named(keyboard::key::Named::Backspace),
            mods,
        ));
    };

    // 1. Find handoff clears selection before keys arrive.
    let (_dir, path) = student_in_folder("FOCUS");
    let (mut d, id) = Driver::new().with_file(&path);
    select_second(&mut d, id);
    let find = d.prev.shortcut(d.prev.doc(id), Action::Find);
    backspace(&mut d, id, Modifiers::default());
    assert!(d.viewer(id).selected_pages.is_empty());
    backspace(&mut d, id, page_cmd);
    d.add(find);
    d.close_and_wait(id, AMPLE);
    assert_eq!(page_count(&path, None), Some(3));
    assert!(has_text(&path, "FOCUS STUDENT PAGE 2"));

    // 2. SearchFocusChanged clears thumbnail selection.
    let (_dir, path) = student_in_folder("FOCUS");
    let (mut d, id) = Driver::new().with_file(&path);
    select_second(&mut d, id);
    d.send_pdf(
        d.prev.doc(id),
        pdf_window::Message::SearchFocusChanged(true),
    );
    assert!(d.viewer(id).selected_pages.is_empty());
    backspace(&mut d, id, page_cmd);
    d.close_and_wait(id, AMPLE);
    assert_eq!(page_count(&path, None), Some(3));

    // 3. Plain Backspace on thumbnail keeps all pages; Cmd/Ctrl-Backspace deletes page 2 only.
    for (mods, expected_pages) in [(Modifiers::default(), 3), (page_cmd, 2)] {
        let (_dir, path) = student_in_folder("KEY");
        let (mut d, id) = Driver::new().with_file(&path);
        select_second(&mut d, id);
        backspace(&mut d, id, mods);
        d.close_and_wait(id, AMPLE);
        assert_eq!(page_count(&path, None), Some(expected_pages));
        assert!(has_text(&path, "KEY STUDENT PAGE 1") && has_text(&path, "KEY STUDENT PAGE 3"));
        assert_eq!(has_text(&path, "KEY STUDENT PAGE 2"), expected_pages == 3);
    }

    // 4. Plain Backspace deletes a selected annotation without deleting the page.
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::timed(15).with_file(&path);
    d.edit(id, note("delete me"));
    assert!(d.run_until(AMPLE, |d| {
        d.viewer(id).edit.selected.is_some()
            && saved(d, id)
            && notes_on_disk(&path) == ["delete me"]
    }));
    backspace(&mut d, id, Modifiers::default());
    d.close_and_wait(id, AMPLE);
    assert!(notes_on_disk(&path).is_empty() && page_count(&path, None) == Some(1));
}

#[test]
fn pdf_autosave_keeps_finder_tags_and_date_created() {
    use std::os::macos::fs::MetadataExt;
    use std::process::Command;

    const TAG: &str = "com.apple.metadata:_kMDItemUserTags";
    const TAG_BYTES: &str = "62706c6973743030a1015747726164650a36080a0000000000000101000000000000000200000000000000000000000000000012";
    let (_dir, path) = form_in_folder();
    let date = || {
        let meta = std::fs::metadata(&path).unwrap();
        (meta.st_birthtime(), meta.st_birthtime_nsec())
    };
    let tag = || {
        let out = Command::new("/usr/bin/xattr")
            .args(["-px", TAG])
            .arg(&path)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase()
    };
    let original_date = date();
    assert!(
        Command::new("/usr/bin/SetFile")
            .args(["-d", "02/13/2009 12:00:00"])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("/usr/bin/xattr")
            .args(["-wx", TAG, TAG_BYTES])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let historical = date();
    assert!(historical < original_date && tag() == TAG_BYTES);

    let (mut d, id) = Driver::timed(15).with_file(&path);
    d.edit(id, note("checked by autosave"));
    assert!(d.run_until(AMPLE, |d| {
        saved(d, id) && notes_on_disk(&path) == ["checked by autosave"]
    }));
    assert_eq!(date(), historical);
    assert_eq!(tag(), TAG_BYTES);
}

#[test]
fn step5_photo_mark_export_and_close() {
    for rotate in [false, true] {
        let dir = crate::app::test_folder();
        let path = dir.path().join("grade.png");
        let base = ::image::Rgba([200, 30, 30, 255]);
        ::image::RgbaImage::from_pixel(150, 100, base)
            .save(&path)
            .unwrap();
        let marked_count = || {
            ::image::open(&path)
                .unwrap()
                .to_rgba8()
                .pixels()
                .filter(|p| **p != base)
                .count()
        };
        let old = std::fs::read(&path).unwrap();
        let (mut d, id) = Driver::new().with_file(&path);
        if rotate {
            let guard = ReadOnlyFolder::lock_dir(dir.path());
            d.edit_image(d.prev.doc(id), image_window::Edit::RotateRight);
            let failed = d.run_until(AMPLE, |d| {
                d.images(id).unwrap().save_state() == SaveState::Failed
            });
            drop(guard);
            assert!(failed);
            assert_eq!(std::fs::read(&path).unwrap(), old);
        }
        d.open_photo_markup(id, Some("Grade A"), AMPLE);
        d.export_photo_png(id, &path);
        let done = prev::fl!("export-done", path = path.display().to_string());
        assert!(d.run_until(AMPLE, |d| {
            d.images(id).unwrap().notices().contains(&done.as_str())
        }));
        assert!(marked_count() > 0);
        let store = prev_store::versions::VersionStore::default_location().unwrap();
        assert!(
            store
                .list(&path)
                .iter()
                .any(|v| store.contents(&path, v).unwrap() == old)
        );
        d.close_and_wait(id, AMPLE);
        assert!(marked_count() > 0);
        assert_eq!(
            image_size(&path),
            if rotate { (100, 150) } else { (150, 100) }
        );
    }
}

#[test]
fn wide_colour_pdf_matches_the_photo_and_leaves_device_rgb_alone() {
    use ::image::{ImageEncoder, codecs::png::PngEncoder};
    use prev_pdf::geometry::PixelRect;
    for name in ["Display P3", "AdobeRGB1998"] {
        let profile =
            std::fs::read(format!("/System/Library/ColorSync/Profiles/{name}.icc")).unwrap();
        let pdf = fixture::assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 2] /Contents 4 0 R /Resources << /ColorSpace << /Wide [/ICCBased 5 0 R] >> >> >>".to_vec(),
            fixture::stream_object("", b"/Wide cs 0.8 0.4 0.2 scn 0 0 2 2 re f 0.8 0.4 0.2 rg 2 0 2 2 re f"),
            fixture::stream_object("/N 3", &profile),
        ]);
        let doc = MupdfEngine.open_bytes(&pdf).unwrap();
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 8,
            height: 4,
        };
        let display = doc.display(0).unwrap();
        let portable = display.render(2., area).unwrap();
        let page = display.render_for_display(2., area).unwrap();
        assert_eq!(display.render(2., area).unwrap(), portable);
        let rgb = [204, 102, 51];
        let mut bytes = Vec::new();
        let mut encoder = PngEncoder::new(&mut bytes);
        encoder.set_icc_profile(profile).unwrap();
        encoder
            .write_image(&rgb.repeat(16), 4, 4, ::image::ExtendedColorType::Rgb8)
            .unwrap();
        let reference = prev_image::apple::display_copy(&Arc::new(bytes), |_| 4).unwrap();
        assert!(
            page.pixels[..3]
                .iter()
                .zip(&reference.frame.pixels)
                .all(|(a, b)| a.abs_diff(*b) <= 3)
        );
        assert_eq!(page.pixels[20..23], rgb);
    }
}
