//! The second round on saving: each test is one of the reproductions in
//! "Review of the saving fixes (1c1c7ac)", made part of the suite, plus
//! the ordinary flows that review found holding. Every file is a
//! disposable one in a temporary folder; no window is shown.

use super::*;
use prev::pdf::viewer::PdfMessage;
use prev_pdf::engine::ExportOptions;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

const AMPLE: Duration = Duration::from_secs(10);

/// A form with a text field `name` and a checkbox `agree`, in a folder of
/// its own.
pub(super) fn form_fixture_in_folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path())
        .unwrap()
        .join("original.pdf");
    std::fs::write(&path, fixture::form_fixture()).unwrap();
    (dir, path)
}

fn set_folder_writable(path: &Path, writable: bool) {
    let mode = if writable { 0o755 } else { 0o555 };
    std::fs::set_permissions(
        path.parent().unwrap(),
        std::fs::Permissions::from_mode(mode),
    )
    .unwrap();
}

pub(super) fn page_count(path: &Path, password: Option<&str>) -> Option<usize> {
    let mut document = MupdfEngine.open(path).ok()?;
    if document.needs_password() && !document.authenticate(password?) {
        return None;
    }
    document.page_count().ok()
}

/// `bytes` encrypted with `password`, as a protected student form is.
fn protect(bytes: &[u8], password: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.pdf");
    std::fs::write(&path, bytes).unwrap();
    MupdfEngine
        .open(&path)
        .unwrap()
        .export(&ExportOptions {
            password: Some(password.into()),
            ..Default::default()
        })
        .unwrap()
}

/// What the file at `path` holds, opened with `password` when it asks
/// for one: whether it asked, and its first page's fields by name.
fn form_state(path: &Path, password: Option<&str>) -> (bool, Option<Vec<(String, String)>>) {
    let mut document = MupdfEngine.open(path).unwrap();
    let asked = document.needs_password();
    if asked && !password.is_some_and(|password| document.authenticate(password)) {
        return (asked, None);
    }
    let fields = document.fields(0).ok().map(|fields| {
        fields
            .into_iter()
            .map(|field| (field.name, field.value))
            .collect()
    });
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

/// Clicks the form field `name` on the first page, as the reader does.
pub(super) fn click_field(driver: &mut Driver, id: window::Id, name: &str) {
    assert!(driver.run_until(AMPLE, |driver| {
        driver
            .pdf(id)
            .and_then(|pdf| pdf.viewer())
            // An earlier edit may publish a snapshot while a page rotation
            // is still in flight. The viewer rejects presses until the page
            // has its final geometry.
            .filter(|viewer| !viewer.page_change_pending())
            .and_then(|viewer| viewer.markup.get(&0))
            .is_some_and(|markup| markup.fields.iter().any(|field| field.name == name))
    }));
    let viewer = driver.pdf(id).unwrap().viewer().unwrap();
    let center = viewer.markup[&0]
        .fields
        .iter()
        .find(|field| field.name == name)
        .unwrap()
        .rect
        .center();
    let (x, y) = viewer.layout.to_document(0, center).unwrap();
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        }),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Release { x, y }),
    ));
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .edit
            .field
            .as_ref()
            .is_some_and(|edit| edit.field.name == name),
        "the form field {name} did not accept the click",
    );
}

pub(super) fn type_text(driver: &mut Driver, id: window::Id, text: &str) {
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Edit(EditMessage::FieldInput(text.into())),
    ));
}

fn notice(driver: &Driver, id: window::Id) -> Option<String> {
    driver
        .pdf(id)
        .and_then(|pdf| pdf.shown_notice())
        .map(str::to_owned)
}

/// Three pages of a student's work, each saying whose it is. The padding
/// puts each page's text far from the file's start and end.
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

/// Whether any page of the PDF at `path` has `text` on it.
pub(super) fn has_text(path: &Path, text: &str) -> bool {
    let document = MupdfEngine.open(path).unwrap();
    (0..document.page_count().unwrap()).any(|page| {
        document
            .display(page)
            .and_then(|display| display.search(text))
            .is_ok_and(|hits| !hits.is_empty())
    })
}

pub(super) fn student_in_folder(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path())
        .unwrap()
        .join("original.pdf");
    std::fs::write(&path, student(name)).unwrap();
    (dir, path)
}

fn all_notes(path: &Path) -> Vec<String> {
    let document = MupdfEngine.open(path).unwrap();
    (0..document.page_count().unwrap())
        .flat_map(|page| document.annotations(page).unwrap())
        .map(|annotation| annotation.contents)
        .collect()
}

// Finding 1: a failed write to the original is never tried again, by
// anything, and nothing prev writes there opens with pages missing.

/// Close with a note while the folder cannot be written: the window stays
/// and says why. Once the folder can be written again, with no further
/// input, the original stays as it was: the autosave timer does not try
/// the write again.
#[test]
fn a_failed_close_is_not_tried_again_by_the_timer() {
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, note("Before failure"));
    driver.run_for(Duration::from_millis(200));
    set_folder_writable(&path, false);
    driver.send(Message::CloseRequested(id));
    let said = driver.run_until(AMPLE, |driver| {
        notice(driver, id).is_some_and(|notice| notice.starts_with("Could not save"))
    });
    set_folder_writable(&path, true);
    assert!(said, "the failed write was not reported");
    // Past the autosave's wait.
    driver.run_for(Duration::from_millis(2500));
    assert!(driver.prev.windows.contains_key(&id));
    assert_eq!(page_count(&path, None), Some(1), "the original lost pages");
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original changed"
    );
}

/// The same when the autosave itself failed.
#[test]
fn a_failed_autosave_is_not_tried_again() {
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, note("Before failure"));
    driver.run_for(Duration::from_millis(200));
    set_folder_writable(&path, false);
    let generation = driver.pdf(id).unwrap().edits();
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::AutosaveDue(generation),
    ));
    let said = driver.run_until(AMPLE, |driver| {
        notice(driver, id).is_some_and(|notice| notice.starts_with("Could not save"))
    });
    set_folder_writable(&path, true);
    assert!(said, "the failed write was not reported");
    driver.run_for(Duration::from_millis(2500));
    assert_eq!(page_count(&path, None), Some(1), "the original lost pages");
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original changed"
    );
}

/// The same when File > Share wrote first and failed.
#[cfg(target_os = "macos")]
#[test]
fn a_failed_share_is_not_tried_again() {
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.edit(id, note("Email grade"));
    driver.run_for(Duration::from_millis(200));
    set_folder_writable(&path, false);
    driver.send(Message::External(External::SaveForShare));
    let settled = driver.run_until(AMPLE, |driver| driver.prev.share_wait.is_none());
    driver.run_for(Duration::from_millis(100));
    set_folder_writable(&path, true);
    assert!(settled, "Share never settled");
    assert!(!driver.pdf(id).unwrap().share_status().permits(true));
    driver.run_for(Duration::from_millis(2500));
    assert_eq!(page_count(&path, None), Some(1), "the original lost pages");
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original changed"
    );
}

/// After a failed write, a later edit is kept in the window but not
/// written to the original; Export a Copy holds both notes, and the copy
/// opens with every page.
#[test]
fn edits_after_a_failed_write_stay_in_the_window_and_export_whole() {
    let (dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, note("Before failure"));
    driver.run_for(Duration::from_millis(200));
    set_folder_writable(&path, false);
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |driver| {
        notice(driver, id).is_some_and(|notice| notice.starts_with("Could not save"))
    }));
    set_folder_writable(&path, true);
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
    ));
    driver.edit(id, note("Later grade"));
    driver.run_for(Duration::from_millis(2500));
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original changed"
    );
    let copy = dir.path().join("copy.pdf");
    driver.export(id, &[], &copy);
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(200));
    assert_eq!(page_count(&copy, None), Some(1));
    assert_eq!(notes_on_disk(&copy), ["Before failure", "Later grade"]);
    assert!(
        std::fs::read(&path).unwrap() == before,
        "the original changed"
    );
}

/// The document thread itself: a write that failed once is never
/// followed by another write of the same document, whoever asks; and what
/// it holds can still be exported whole.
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
    let failed = flatten(block_on(
        handle.save(Box::new(|_| Err("No space left on device".into()))),
    ));
    assert!(failed.is_err());
    let target = path.clone();
    let again = flatten(block_on(handle.save(Box::new(move |bytes| {
        prev_store::atomic::write(&target, bytes).map_err(|error| error.to_string())
    }))));
    assert_eq!(page_count(&path, None), Some(1), "the original lost pages");
    assert!(again.is_err(), "a second write went ahead");
    assert!(std::fs::read(&path).unwrap() == before);
    let copy = dir.path().join("copy.pdf");
    let destination = copy.clone();
    flatten(block_on(handle.export(
        ExportOptions::default(),
        Box::new(move |bytes| {
            prev_store::atomic::write(&destination, bytes).map_err(|error| error.to_string())
        }),
    )))
    .unwrap();
    assert_eq!(page_count(&copy, None), Some(1));
    assert_eq!(notes_on_disk(&copy), ["Grade"]);
}

// Finding 2: a whole-document export never changes the original's
// password, nor what a later write puts in it.

/// A protected form, exported whole; then the name typed, the field left
/// active, and the window closed, prev quit, or the form exported again.
/// The original keeps its password and holds the name.
#[test]
fn a_whole_export_never_changes_the_originals_password() {
    for act in ["close", "quit", "second export"] {
        let (dir, path) = form_fixture_in_folder();
        let protected = protect(&std::fs::read(&path).unwrap(), "original");
        std::fs::write(&path, &protected).unwrap();
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "original");
        let first = dir.path().join("first.pdf");
        driver.export(id, &[], &first);
        assert!(driver.run_until(AMPLE, |_| first.is_file()), "{act}");
        driver.run_for(Duration::from_millis(100));
        click_field(&mut driver, id, "name");
        type_text(&mut driver, id, "Completed form");
        driver.run_for(Duration::from_millis(2000));
        match act {
            "close" => {
                driver.send(Message::CloseRequested(id));
                assert!(
                    driver.run_until(AMPLE, |driver| driver.closed.contains(&id)),
                    "{act}: did not close"
                );
            }
            "quit" => {
                driver.quit(id);
                assert!(
                    driver.run_until(AMPLE, |driver| driver.exited),
                    "{act}: did not quit"
                );
            }
            _ => {
                let second = dir.path().join("second.pdf");
                driver.export(id, &[], &second);
                assert!(driver.run_until(AMPLE, |_| second.is_file()), "{act}");
                driver.run_for(Duration::from_millis(300));
            }
        }
        driver.run_for(Duration::from_millis(200));
        let state = form_state(&path, Some("original"));
        assert!(state.0, "{act}: the original lost its password");
        assert!(
            state.1.is_some(),
            "{act}: the original password no longer opens it"
        );
        assert_eq!(
            field_value(&state, "name").as_deref(),
            Some("Completed form"),
            "{act}: the name is not in the original"
        );
        assert_eq!(page_count(&path, Some("original")), Some(1), "{act}");
    }
}

/// A copy exported with a password of its own never puts that password
/// on the original, protected or not; the name typed after lands in the
/// original as it was.
#[test]
fn a_copys_password_never_reaches_the_original() {
    for original_password in [None, Some("original")] {
        let (dir, path) = form_fixture_in_folder();
        let mut driver = Driver::new();
        let id = match original_password {
            Some(password) => {
                let protected = protect(&std::fs::read(&path).unwrap(), password);
                std::fs::write(&path, protected).unwrap();
                driver.open_locked(&path, password)
            }
            None => driver.open(&path),
        };
        let copy = dir.path().join("copy.pdf");
        driver.export(
            id,
            &[
                pdf_window::ExportMessage::Encrypt(true),
                pdf_window::ExportMessage::Password("copy".into()),
                pdf_window::ExportMessage::Confirm("copy".into()),
            ],
            &copy,
        );
        assert!(driver.run_until(AMPLE, |_| copy.is_file()));
        driver.run_for(Duration::from_millis(100));
        click_field(&mut driver, id, "name");
        type_text(&mut driver, id, "New grade");
        driver.run_for(Duration::from_millis(1800));
        driver.send(Message::CloseRequested(id));
        assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
        driver.run_for(Duration::from_millis(200));
        let state = form_state(&path, original_password);
        assert_eq!(
            state.0,
            original_password.is_some(),
            "{original_password:?}"
        );
        assert_eq!(
            field_value(&state, "name").as_deref(),
            Some("New grade"),
            "{original_password:?}"
        );
        let mut document = MupdfEngine.open(&path).unwrap();
        if document.needs_password() {
            assert!(!document.authenticate("copy"), "{original_password:?}");
        }
        // The copy has its own password.
        assert!(form_state(&copy, Some("copy")).0);
    }
}

// Finding 4: a slow write never holds up the window.

/// The version-history step of a write is held for three seconds (a slow
/// disk); meanwhile an ordinary event, which refreshes what the window
/// tells File > Share, is handled at once.
#[test]
fn a_slow_write_never_holds_up_the_window() {
    use std::io::Write;
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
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
    let stall = std::thread::spawn(move || {
        let mut fifo = std::fs::OpenOptions::new().write(true).open(fifo).unwrap();
        entered.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        fifo.write_all(b"").unwrap();
    });
    driver.edit(id, note("Slow grade"));
    driver.run_for(Duration::from_millis(100));
    let task = driver.prev.begin_close(id, None);
    driver.add(task);
    ready.recv_timeout(AMPLE).unwrap();
    // The write is now held inside its version-history step.
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    driver.send(Message::WindowFocused(id));
    let took = started.elapsed();
    stall.join().unwrap();
    assert!(
        took < Duration::from_millis(500),
        "an event waited {took:?} for the write"
    );
    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
    assert_eq!(notes_on_disk(&path), ["Slow grade"]);
}

// Finding 5: a colour change made with the keyboard never holds up Close
// or Quit.

/// An arrow key on a colour slider changes the colour without a release;
/// Quit then writes the change and ends, well before its time limit.
#[test]
fn a_keyboard_colour_change_does_not_hold_up_quit() {
    for quit in [true, false] {
        let (_dir, path) = png_in_folder(40, 20);
        let before = std::fs::read(&path).unwrap();
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.send(Message::WindowFocused(id));
        driver.send(Message::Image(
            driver.prev.doc(id),
            image_window::Message::TogglePanel(image_window::Panel::AdjustColor),
        ));
        driver.send(Message::Image(
            driver.prev.doc(id),
            image_window::Message::Edit(image_window::Edit::Color(prev_image::edit::ColorAdjust {
                exposure: 0.5,
                ..Default::default()
            })),
        ));
        driver.run_for(Duration::from_millis(2100));
        if quit {
            driver.quit(id);
        } else {
            driver.send(Message::CloseRequested(id));
        }
        let done = driver.run_until(Duration::from_secs(8), |driver| {
            driver.exited || driver.closed.contains(&id)
        });
        assert!(done, "quit {quit}: still waiting");
        assert_ne!(std::fs::read(&path).unwrap(), before, "quit {quit}");
    }
}

fn image_export(driver: &mut Driver, id: window::Id, target: &Path) {
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Export,
    ));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::ExportFormat("png"),
    ));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::ExportTarget(Ok(Some((target.to_path_buf(), Vec::new())))),
    ));
}

// What "Export a Copy" recovers.

/// After a write failed, the reader types a name and closes; Export a
/// Copy holds the name being typed and the earlier note.
#[test]
fn export_a_copy_holds_the_text_being_typed() {
    let (dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let copy = dir.path().join("recovered.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&path);
    set_folder_writable(&path, false);
    driver.edit(id, note("First grade"));
    driver.send(Message::CloseRequested(id));
    let said = driver.run_until(AMPLE, |driver| {
        notice(driver, id).is_some_and(|notice| notice.starts_with("Could not save"))
    });
    set_folder_writable(&path, true);
    assert!(said);
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
    ));
    click_field(&mut driver, id, "name");
    type_text(&mut driver, id, "Final name");
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(150));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Export),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
    ));
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(200));
    assert_eq!(field_on_disk(&copy, "name").value, "Final name");
    assert_eq!(notes_on_disk(&copy), ["First grade"]);
    assert!(std::fs::read(&path).unwrap() == before);
}

/// With two of three page thumbnails selected, Export a Copy after a
/// failed write (the folder cannot be written) still holds every page,
/// the graded one included.
#[test]
fn export_a_copy_holds_every_page_whatever_is_selected() {
    let (_dir, path) = student_in_folder("OLD");
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("recovery.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let before = std::fs::read(&path).unwrap();
    set_folder_writable(&path, false);
    let mut annotation = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = "Grade on page three".into();
    driver.edit(
        id,
        AgentEdit::Add {
            page: 2,
            annotation,
        },
    );
    driver.run_for(Duration::from_millis(200));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailPressed(0),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsReleased,
    ));
    driver.send(Message::Modifiers(id, Modifiers::SHIFT));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailPressed(1),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsReleased,
    ));
    driver.send(Message::Modifiers(id, Modifiers::default()));
    assert_eq!(
        driver
            .pdf(id)
            .unwrap()
            .viewer()
            .unwrap()
            .selected_pages
            .len(),
        2
    );
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(300));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Export),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
    ));
    let exported = driver.run_until(AMPLE, |_| copy.is_file());
    driver.run_for(Duration::from_millis(200));
    set_folder_writable(&path, true);
    assert!(exported, "no copy was made");
    assert_eq!(page_count(&copy, None), Some(3));
    assert_eq!(all_notes(&copy), ["Grade on page three"]);
    assert!(has_text(&copy, "OLD STUDENT PAGE 3"));
    assert!(std::fs::read(&path).unwrap() == before);
}

// Finding 3, Print: what is printed is the document shown, edits
// included, not the file on disk.

fn printed_copy(driver: &mut Driver, id: window::Id) -> (tempfile::TempDir, PathBuf) {
    let before = driver.printed.len();
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Print,
    ));
    assert!(
        driver.run_until(AMPLE, |driver| driver.printed.len() > before),
        "nothing was printed"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("printed.pdf");
    std::fs::write(&path, driver.printed.last().unwrap()).unwrap();
    (dir, path)
}

/// The first student's work, replaced on disk by a second student's, then
/// graded in the open window and printed at once: the printout is the
/// window's document, the first student's with the grade, not the file
/// now on disk. (What a later save does to the second student's file is
/// left as in the installed build; see the design for part 2.)
#[test]
fn print_hands_over_the_window_not_the_file_on_disk() {
    let (_dir, path) = student_in_folder("OLD");
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let incoming = student("NEW");
    replace_on_disk(&path, &incoming);
    driver.edit(id, note("Grade for first student"));
    let (_printed_dir, printed) = printed_copy(&mut driver, id);
    assert!(has_text(&printed, "OLD STUDENT PAGE 1"));
    assert!(!has_text(&printed, "NEW STUDENT"));
    assert_eq!(page_count(&printed, None), Some(3));
    assert_eq!(notes_on_disk(&printed), ["Grade for first student"]);
}

/// A note, a page turn and a name being typed, then Print at once, before
/// the window has heard back about any of them: the printout has all
/// three. Printing writes nothing to the file.
#[test]
fn print_holds_every_edit_and_the_text_being_typed() {
    let (_dir, path) = form_fixture_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    click_field(&mut driver, id, "name");
    type_text(&mut driver, id, "Typed name");
    driver.edit(id, note("Grade A"));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
    ));
    let (_printed_dir, printed) = printed_copy(&mut driver, id);
    assert_eq!(notes_on_disk(&printed), ["Grade A"]);
    assert_eq!(field_on_disk(&printed, "name").value, "Typed name");
    let size = MupdfEngine.open(&printed).unwrap().page_size(0).unwrap();
    assert!(size.width > size.height, "the page turn is missing");
    assert!(
        std::fs::read(&path).unwrap() == before,
        "printing wrote the file"
    );
}

/// A protected form prints too: the printout is an unprotected copy of
/// what the window shows, made in a private file.
#[test]
fn a_protected_form_prints_what_the_window_shows() {
    let (_dir, path) = form_fixture_in_folder();
    std::fs::write(&path, protect(&std::fs::read(&path).unwrap(), "original")).unwrap();
    let mut driver = Driver::new();
    let id = driver.open_locked(&path, "original");
    driver.edit(id, note("Protected grade"));
    let (_printed_dir, printed) = printed_copy(&mut driver, id);
    assert_eq!(notes_on_disk(&printed), ["Protected grade"]);
}

// A damaged file that still opens is saved as before.

/// A form whose cross-reference table points to the wrong place opens
/// (MuPDF rebuilds it); a note is then saved whole, and the saved file
/// opens cleanly with the note.
#[test]
fn a_repaired_file_still_saves() {
    let (_dir, path) = form_fixture_in_folder();
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes
        .windows(10)
        .rposition(|window| window == b"startxref\n")
        .unwrap()
        + 10;
    bytes[at] = b'9';
    std::fs::write(&path, &bytes).unwrap();
    assert!(MupdfEngine.open(&path).unwrap().was_repaired());
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, note("Repaired grade"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
    assert_eq!(notes_on_disk(&path), ["Repaired grade"]);
    assert!(!MupdfEngine.open(&path).unwrap().was_repaired());
}

// What held on 1c1c7ac, kept.

/// A note, a highlight, a checked box, a page turn and a name being typed
/// (left in its field, or Tab pressed after it), then Close, Quit, Share
/// or a whole export at once: the file has all five, and so does the copy.
#[test]
fn every_kind_of_edit_is_written_by_close_quit_share_and_export() {
    use prev_pdf::annotation::TextMarkup;
    use prev_pdf::geometry::Quad;
    let acts: &[&str] = if cfg!(target_os = "macos") {
        &["close", "quit", "share", "export"]
    } else {
        &["close", "quit", "export"]
    };
    for act in acts {
        for tab in [false, true] {
            let (dir, path) = form_fixture_in_folder();
            let copy = dir.path().join("copy.pdf");
            let mut driver = Driver::new();
            let id = driver.open(&path);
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
            driver.send(Message::Pdf(
                driver.prev.doc(id),
                pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
            ));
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
                "close" => {
                    driver.send(Message::CloseRequested(id));
                    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
                }
                "quit" => {
                    driver.quit(id);
                    assert!(driver.run_until(AMPLE, |driver| driver.exited));
                }
                #[cfg(target_os = "macos")]
                "share" => {
                    driver.send(Message::External(External::SaveForShare));
                    let mut permitted = false;
                    assert!(driver.run_until(AMPLE, |driver| {
                        let done = driver.prev.share_wait.is_none();
                        if done {
                            permitted = driver.pdf(id).unwrap().share_status().permits(true);
                        }
                        done
                    }));
                    assert!(permitted, "tab {tab}: Share would not go ahead");
                }
                _ => {
                    driver.export(id, &[], &copy);
                    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
                    driver.run_for(Duration::from_millis(300));
                }
            }
            let files: &[&Path] = if copy.is_file() {
                &[&path, &copy]
            } else {
                &[&path]
            };
            for file in files {
                let what = format!("{act}, tab {tab}, {}", file.display());
                assert_eq!(all_notes(file), ["Grade B", "Checked line"], "{what}");
                let state = form_state(file, None);
                assert_eq!(
                    field_value(&state, "name").as_deref(),
                    Some("Latest field"),
                    "{what}"
                );
                assert_eq!(
                    field_value(&state, "agree").as_deref(),
                    Some("Yes"),
                    "{what}"
                );
                let size = MupdfEngine.open(file).unwrap().page_size(0).unwrap();
                assert!(size.width > size.height, "{what}: the page turn is missing");
            }
        }
    }
}

/// A protected form graded, then at once a selected-page or picture
/// export, then closed: the original keeps its password and the grade.
#[test]
fn a_protected_original_keeps_its_password_after_page_and_picture_exports() {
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
        std::fs::write(&path, protect(&std::fs::read(&path).unwrap(), "secret")).unwrap();
        let copy = dir.path().join(copy_name);
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "secret");
        driver.edit(id, note("Grade B"));
        driver.export(id, &choices, &copy);
        assert!(driver.run_until(AMPLE, |_| copy.is_file()), "{name}");
        driver.run_for(Duration::from_millis(300));
        driver.send(Message::CloseRequested(id));
        assert!(
            driver.run_until(AMPLE, |driver| driver.closed.contains(&id)),
            "{name}"
        );
        assert!(MupdfEngine.open(&path).unwrap().needs_password(), "{name}");
        let mut document = MupdfEngine.open(&path).unwrap();
        assert!(document.authenticate("secret"), "{name}");
        let notes: Vec<String> = document
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|annotation| annotation.contents)
            .collect();
        assert_eq!(notes, ["Grade B"], "{name}");
    }
}

/// Two and three windows, each with a grade, then Quit (pressed twice):
/// every grade is written, and prev ends.
#[test]
fn quitting_with_several_windows_writes_every_grade() {
    for count in [2, 3] {
        let dir = tempfile::tempdir().unwrap();
        let folder = std::fs::canonicalize(dir.path()).unwrap();
        let mut driver = Driver::new();
        let mut windows = Vec::new();
        for index in 0..count {
            let path = folder.join(format!("{index}.pdf"));
            std::fs::write(&path, fixture::form_fixture()).unwrap();
            let id = driver.open(&path);
            windows.push((id, path));
        }
        for (index, (id, _)) in windows.iter().enumerate() {
            driver.edit(*id, note(&format!("Grade {index}")));
        }
        driver.quit(windows[0].0);
        driver.quit(windows[0].0);
        assert!(driver.run_until(AMPLE, |driver| driver.exited), "{count}");
        for (index, (_, path)) in windows.iter().enumerate() {
            assert_eq!(notes_on_disk(path), [format!("Grade {index}")], "{count}");
        }
    }
}

/// Three windows closed at once (two forms, one turned picture), the
/// second form's file locked: the other two write and close; the locked
/// one stays open with its grade, and its file is as it was.
#[test]
fn closing_three_windows_at_once_with_one_file_locked() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let one = folder.join("one.pdf");
    let two = folder.join("two.pdf");
    std::fs::write(&one, fixture::form_fixture()).unwrap();
    std::fs::write(&two, fixture::form_fixture()).unwrap();
    let two_before = std::fs::read(&two).unwrap();
    let three = folder.join("three.png");
    ::image::RgbaImage::from_pixel(40, 20, ::image::Rgba([255, 0, 0, 255]))
        .save(&three)
        .unwrap();
    let mut driver = Driver::new();
    let a = driver.open(&one);
    let b = driver.open(&two);
    let c = driver.open(&three);
    let lock = |flag: &str| {
        assert!(
            std::process::Command::new("chflags")
                .arg(flag)
                .arg(&two)
                .status()
                .unwrap()
                .success()
        );
    };
    lock("uchg");
    click_field(&mut driver, a, "name");
    type_text(&mut driver, a, "First");
    driver.edit(b, note("Second"));
    driver.send(Message::Image(
        driver.prev.doc(c),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    for id in [a, b, c] {
        driver.send(Message::CloseRequested(id));
    }
    let settled = driver.run_until(AMPLE, |driver| {
        driver.closed.contains(&a) && driver.closed.contains(&c)
    });
    driver.run_for(Duration::from_millis(300));
    lock("nouchg");
    assert!(settled, "the two writable windows did not close");
    assert!(
        !driver.closed.contains(&b),
        "the locked file's window closed"
    );
    assert_eq!(field_on_disk(&one, "name").value, "First");
    assert_eq!(image_size(&three), (20, 40));
    assert!(std::fs::read(&two).unwrap() == two_before);
    assert!(edits_held(&driver, b));
}

/// Quit with three windows, one file locked: the other two write; all
/// three stay open; Close Without Saving on the locked one lets the next
/// Quit finish.
#[test]
fn quitting_with_one_locked_file_keeps_prev_open_until_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let mut driver = Driver::new();
    let mut windows = Vec::new();
    for index in 0..3 {
        let path = folder.join(format!("{index}.pdf"));
        std::fs::write(&path, fixture::form_fixture()).unwrap();
        windows.push((driver.open(&path), path));
    }
    let locked = windows[1].1.clone();
    let lock = |flag: &str| {
        assert!(
            std::process::Command::new("chflags")
                .arg(flag)
                .arg(&locked)
                .status()
                .unwrap()
                .success()
        );
    };
    lock("uchg");
    for (index, (id, _)) in windows.iter().enumerate() {
        driver.edit(*id, note(&format!("Grade {index}")));
    }
    driver.send(Message::External(External::Menu(Action::Quit)));
    driver.run_for(Duration::from_millis(2000));
    assert!(!driver.exited);
    assert_eq!(driver.prev.windows.len(), 3);
    assert_eq!(notes_on_disk(&windows[0].1), ["Grade 0"]);
    assert_eq!(notes_on_disk(&windows[2].1), ["Grade 2"]);
    assert!(notes_on_disk(&locked).is_empty());
    driver.send(Message::Pdf(
        driver.prev.doc(windows[1].0),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Discard),
    ));
    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&windows[1].0)));
    driver.send(Message::External(External::Menu(Action::Quit)));
    let ended = driver.run_until(AMPLE, |driver| driver.exited);
    lock("nouchg");
    assert!(ended, "the next Quit did not finish");
}

/// Reading a file and quitting, with the window brought to the front,
/// leaves it as it was: ordinary forms, a damaged one MuPDF repairs, and
/// forms with and without their fields' appearances.
#[test]
fn reading_and_quitting_leaves_files_alone() {
    let mut damaged = fixture::navigation_fixture();
    let at = damaged
        .windows(10)
        .rposition(|window| window == b"startxref\n")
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
        let dir = tempfile::tempdir().unwrap();
        let path = std::fs::canonicalize(dir.path())
            .unwrap()
            .join("original.pdf");
        std::fs::write(&path, &bytes).unwrap();
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.send(Message::WindowFocused(id));
        driver.run_for(Duration::from_millis(200));
        driver.quit(id);
        assert!(driver.run_until(AMPLE, |driver| driver.exited), "{name}");
        assert!(std::fs::read(&path).unwrap() == bytes, "{name}");
    }
}

// Images.

/// A clean picture shared, then turned: the turn waits for the autosave
/// as usual, rather than being written at once.
#[cfg(target_os = "macos")]
#[test]
fn sharing_a_clean_image_leaves_the_autosave_alone() {
    let (_dir, path) = png_in_folder(40, 20);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |driver| driver.prev.share_wait.is_none()));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    driver.run_for(Duration::from_millis(600));
    assert_eq!(
        image_size(&path),
        (40, 20),
        "written before the autosave's wait"
    );
    driver.run_for(Duration::from_millis(2000));
    assert_eq!(image_size(&path), (20, 40));
}

// Photo saving, as the review of showing photos through the Mac's photo
// engine found it on the installed build.

/// A photo of one colour, in a folder of its own, as `name`.
fn photo_in_folder(
    name: &str,
    width: u32,
    height: u32,
    rgb: [u8; 3],
) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(dir.path()).unwrap().join(name);
    ::image::RgbImage::from_pixel(width, height, ::image::Rgb(rgb))
        .save(&path)
        .unwrap();
    (dir, path)
}

fn rotate(driver: &mut Driver, id: window::Id) {
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
}

/// A photo turned, then exported or printed before its full-size turned
/// image is drawn: the copy and the printed page are turned.
#[test]
fn export_and_print_right_after_an_edit_hold_it() {
    let (dir, path) = photo_in_folder("photo.jpg", 1200, 800, [230, 20, 20]);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    rotate(&mut driver, id);
    // Nothing has run since the turn: its full-size image is not drawn.
    let (page, _) = driver.images(id).unwrap().printed_page().unwrap();
    let page = iced::futures::executor::block_on(page).unwrap();
    assert_eq!(
        (page.picture.width, page.picture.height),
        (800, 1200),
        "printed"
    );
    let copy = dir.path().join("copy.png");
    image_export(&mut driver, id, &copy);
    assert!(driver.run_until(AMPLE, |_| copy.is_file()));
    driver.run_for(Duration::from_millis(300));
    assert_eq!(image_size(&copy), (800, 1200), "exported");
}

/// A JPEG turned; its full-size turned image is drawn and shown; the
/// window is closed before the autosave's wait is over: the turn is in
/// the file by the time the window closes.
#[test]
fn closing_a_photo_during_the_autosave_wait_writes_the_edit() {
    let (_dir, path) = photo_in_folder("photo.jpg", 60, 40, [230, 20, 20]);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    rotate(&mut driver, id);
    assert!(driver.run_until(AMPLE, |driver| {
        driver.images(id).unwrap().save_state() == SaveState::Owed
    }));
    assert_eq!(
        image_size(&path),
        (60, 40),
        "written before the wait was over"
    );
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |driver| driver.closed.contains(&id)));
    assert_eq!(image_size(&path), (40, 60));
}
