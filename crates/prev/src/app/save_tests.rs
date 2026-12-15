//! Closing, quitting, exporting and sharing with edits not yet written,
//! through the real app and real document threads, headless: what each
//! leaves in the file is checked by opening the file again.
//!
//! No window is shown. A window closing is what the app asks iced for
//! (`window::close`), and quitting is its `iced::exit()`; the tests then
//! tell the app the window is gone, as iced does.

#[cfg(target_os = "macos")]
mod system_quit;

use super::*;
use iced::futures::{FutureExt, StreamExt, stream::BoxStream};
use iced_runtime::Action as Run;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_pdf::annotation::{Annotation, Field, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use std::time::{Duration, Instant};

/// Version history, signatures and bookmarks go to a folder of the
/// tests' own, not the user's.
pub(super) fn isolate_stores() {
    // Test builds already keep these in a folder of their own (see
    // prev_store::paths::ISOLATED_FOR_TESTS); this undoes any test that
    // pointed them somewhere else.
    prev_store::paths::set_locations(
        prev_store::paths::Locations::defaults().expect("test builds have their own folders"),
    );
}

/// prev, with the tasks it has started running as iced runs them.
pub(super) struct Driver {
    pub prev: Prev,
    /// Window drag frames delivered by the task runner.
    pub drop_ticks: usize,
    autosave: Option<Duration>,
    streams: Vec<BoxStream<'static, Run<Message>>>,
    /// Windows the app asked iced to close, in order.
    pub closed: Vec<window::Id>,
    #[cfg(target_os = "macos")]
    pub focused: Vec<window::Id>,
    /// The app asked iced to end.
    pub exited: bool,
    /// What a PDF window handed to the print sheet, in order; no sheet is
    /// shown.
    pub printed: Vec<Vec<u8>>,
}

impl Driver {
    pub fn new() -> Self {
        isolate_stores();
        Self {
            prev: Prev::with_settings(Settings::default(), None, None, None),
            streams: Vec::new(),
            drop_ticks: 0,
            autosave: None,
            closed: Vec::new(),
            #[cfg(target_os = "macos")]
            focused: Vec::new(),
            exited: false,
            printed: Vec::new(),
        }
    }

    pub(super) fn timed(ms: u64) -> Self {
        Self {
            autosave: Some(Duration::from_millis(ms)),
            ..Self::new()
        }
    }

    pub fn add(&mut self, task: Task<Message>) {
        self.streams.extend(iced_runtime::task::into_stream(task));
    }

    pub fn send(&mut self, message: Message) {
        if matches!(message, Message::WindowDropTick(_)) {
            self.drop_ticks += 1;
        }
        let task = match self.autosave {
            Some(delay) => prev::with_autosave_delay(delay, || self.prev.update(message)),
            None => self.prev.update(message),
        };
        self.add(task);
    }

    /// Runs what prev has started, handing back what it gives, until
    /// `done` holds or `limit` passes. Returns whether `done` held.
    pub fn run_until(&mut self, limit: Duration, mut done: impl FnMut(&Self) -> bool) -> bool {
        let started = Instant::now();
        loop {
            if done(self) {
                return true;
            }
            if started.elapsed() > limit {
                return false;
            }
            let mut outputs = Vec::new();
            let mut closes = Vec::new();
            self.streams.retain_mut(|stream| {
                loop {
                    match stream.next().now_or_never() {
                        Some(Some(Run::Output(message))) => outputs.push(message),
                        Some(Some(Run::Window(iced_runtime::window::Action::Close(id)))) => {
                            closes.push(id);
                        }
                        #[cfg(target_os = "macos")]
                        Some(Some(Run::Window(iced_runtime::window::Action::GainFocus(id)))) => {
                            self.focused.push(id);
                        }
                        Some(Some(Run::Exit)) => self.exited = true,
                        Some(Some(Run::Image(iced_runtime::image::Action::Allocate(
                            _,
                            answer,
                        )))) => {
                            // No GPU is attached to this driver; use the normal fallback.
                            let _ = answer.send(Err(iced::advanced::image::Error::Unsupported));
                        }
                        Some(Some(_)) => {}
                        Some(None) => return false,
                        None => return true,
                    }
                }
            });
            for id in closes {
                self.closed.push(id);
                // iced closes it and says so.
                self.send(Message::WindowClosed(id));
            }
            if outputs.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            for message in outputs {
                // The copy a PDF window would print: kept here, and the
                // print sheet never shown.
                if let Message::Pdf(id, pdf_window::Message::PrintReady(Ok(file))) = &message {
                    self.printed.push(std::fs::read(file.as_ref()).unwrap());
                    let id = *id;
                    drop(message);
                    self.send(Message::Pdf(id, pdf_window::Message::PrintFinished(Ok(()))));
                    continue;
                }
                self.send(message);
            }
        }
    }

    /// Runs for `time`, whatever happens.
    pub fn run_for(&mut self, time: Duration) {
        let _ = self.run_until(time, |_| false);
    }

    pub fn pdf(&self, id: window::Id) -> Option<&PdfWindow> {
        match &self.prev.windows.get(&id)?.active_tab().content {
            Content::Document(document) => document.pdf.as_deref(),
            _ => None,
        }
    }

    pub fn images(&self, id: window::Id) -> Option<&ImageWindow> {
        match &self.prev.windows.get(&id)?.active_tab().content {
            Content::Document(document) => document.images.as_deref(),
            _ => None,
        }
    }

    /// Opens `path` as prev opens a file, waiting until it shows.
    pub fn open(&mut self, path: &Path) -> window::Id {
        let before: Vec<window::Id> = self.prev.windows.keys().copied().collect();
        let kind = filetype::detect_path(path).unwrap();
        let opening = match kind {
            Some(FileKind::Image(format)) => self
                .prev
                .open_images(vec![(path.to_path_buf(), Source::Raster(format))]),
            _ => self.prev.open_document(path.to_path_buf()),
        };
        self.add(opening);
        let id = *self
            .prev
            .windows
            .keys()
            .find(|id| !before.contains(id))
            .expect("a new window");
        let ready = self.run_until(Duration::from_secs(30), |driver| {
            driver.pdf(id).is_some_and(|pdf| pdf.viewer().is_some())
                || driver
                    .images(id)
                    .is_some_and(|images| images.shown_image().is_some())
        });
        assert!(ready, "{} never opened", path.display());
        id
    }

    /// An edit an agent or the markup tools make, sent to window `id`.
    pub fn edit(&mut self, id: window::Id, edit: AgentEdit) {
        self.send(Message::Pdf(
            self.prev.doc(id),
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(edit))),
        ));
    }

    /// Command-Q, as the menu bar or its shortcut sends it.
    pub fn quit(&mut self, id: window::Id) {
        let task = self.prev.shortcut(self.prev.doc(id), Action::Quit);
        self.add(task);
    }
}

pub(super) fn note(text: &str) -> AgentEdit {
    let mut annotation = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = text.into();
    AgentEdit::Add {
        page: 0,
        annotation,
    }
}

/// The notes on the first page of the PDF at `path`, read from the file.
pub(super) fn notes_on_disk(path: &Path) -> Vec<String> {
    let document = MupdfEngine.open(path).unwrap();
    document
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|annotation| annotation.contents)
        .collect()
}

/// The text field named `name` on the first page of the PDF at `path`.
pub(super) fn field_on_disk(path: &Path, name: &str) -> Field {
    let document = MupdfEngine.open(path).unwrap();
    document
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|field| field.name == name)
        .unwrap()
}

/// A US Letter page with a text field `name` at the top, as a student's
/// form might have.
pub(super) fn form_pdf() -> Vec<u8> {
    let objects: [&[u8]; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [4 0 R] >>",
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 700 300 724] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A folder with `form.pdf` in it.
pub(super) fn form_in_folder() -> (tempfile::TempDir, PathBuf) {
    let dir = crate::app::test_folder();
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, form_pdf()).unwrap();
    (dir, path)
}

/// The field to fill, as the window knows it.
pub(super) fn fill(path: &Path, value: &str) -> AgentEdit {
    AgentEdit::Field {
        page: 0,
        field: Box::new(field_on_disk(path, "name")),
        value: value.into(),
    }
}

/// A filled-in form field and a note, then Command-Q at once: prev ends
/// only after both are in the file.
#[test]
fn quit_right_after_an_edit_writes_it_first() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Ada Lovelace"));
    driver.edit(id, note("Grade B"));
    driver.quit(id);
    let ended = driver.run_until(Duration::from_secs(30), |driver| driver.exited);
    assert!(ended, "prev did not quit");
    // At the moment prev ends, the file already holds both.
    assert_eq!(field_on_disk(&path, "name").value, "Ada Lovelace");
    assert_eq!(notes_on_disk(&path), ["Grade B"]);
}

/// The same for closing the window: the edit is in the file by the time
/// it closes, though the window had not heard back about it yet.
#[test]
fn closing_right_after_an_edit_writes_it_first() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Grace Hopper"));
    driver.send(Message::CloseRequested(id));
    let closed = driver.run_until(Duration::from_secs(30), |driver| {
        driver.closed.contains(&id)
    });
    assert!(closed, "the window did not close");
    assert_eq!(field_on_disk(&path, "name").value, "Grace Hopper");
    // Nothing more comes later.
    driver.run_for(Duration::from_millis(300));
    assert_eq!(field_on_disk(&path, "name").value, "Grace Hopper");
}

/// A page turned with Rotate, then the window closed at once.
#[test]
fn closing_right_after_a_page_turn_writes_it_first() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
    ));
    driver.send(Message::CloseRequested(id));
    let closed = driver.run_until(Duration::from_secs(30), |driver| {
        driver.closed.contains(&id)
    });
    assert!(closed, "the window did not close");
    let size = MupdfEngine.open(&path).unwrap().page_size(0).unwrap();
    assert_eq!((size.width, size.height), (792.0, 612.0));
}

/// When the last write fails, the window stays open and says why. It
/// never tries again on its own: after a failed write the engine's next
/// save can leave the file unreadable (report item 6), so closing again
/// asks whether to close without the edits, and the file stays as it was.
#[test]
fn a_failed_final_save_keeps_the_window_open_and_shows_why() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path) = form_in_folder();
    let before = std::fs::read(&path).unwrap();
    let folder = path.parent().unwrap().to_path_buf();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    // The file can no longer be replaced in its folder.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    driver.edit(id, fill(&path, "Alan Turing"));
    driver.send(Message::CloseRequested(id));
    let failed = driver.run_until(Duration::from_secs(30), |driver| {
        driver.closed.contains(&id)
            || driver
                .pdf(id)
                .and_then(|pdf| pdf.notice())
                .is_some_and(|notice| notice.starts_with("Could not save"))
    });
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(failed, "neither closed nor said why");
    driver.run_for(Duration::from_millis(300));
    assert!(
        !driver.closed.contains(&id),
        "the window closed after a failed save"
    );
    assert!(driver.prev.windows.contains_key(&id));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    // Closing again writes nothing and asks; Cancel keeps the window.
    driver.send(Message::CloseRequested(id));
    driver.run_for(Duration::from_millis(300));
    assert!(!driver.closed.contains(&id));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
    ));
    driver.run_for(Duration::from_millis(100));
    assert!(!driver.closed.contains(&id));
    // Close Without Saving closes it, the file as it was and readable.
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Discard),
    ));
    let closed = driver.run_until(Duration::from_secs(10), |driver| {
        driver.closed.contains(&id)
    });
    assert!(closed, "Close Without Saving did not close");
    driver.run_for(Duration::from_millis(300));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(field_on_disk(&path, "name").value, "");
}

/// Quit with a write that fails: prev stays, and the window says why.
#[test]
fn a_failed_save_at_quit_keeps_prev_running() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path) = form_in_folder();
    let folder = path.parent().unwrap().to_path_buf();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    driver.edit(id, note("Grade C"));
    driver.quit(id);
    let said = driver.run_until(Duration::from_secs(30), |driver| {
        driver.exited
            || driver
                .pdf(id)
                .and_then(|pdf| pdf.notice())
                .is_some_and(|notice| notice.starts_with("Could not save"))
    });
    driver.run_for(Duration::from_millis(300));
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(said, "prev neither quit nor said why");
    assert!(!driver.exited, "prev quit with an edit it could not write");
    assert!(driver.prev.windows.contains_key(&id));
}

fn png_in_folder(width: u32, height: u32) -> (tempfile::TempDir, PathBuf) {
    let dir = crate::app::test_folder();
    let path = dir.path().join("photo.png");
    ::image::RgbaImage::from_pixel(width, height, ::image::Rgba([200, 30, 30, 255]))
        .save(&path)
        .unwrap();
    (dir, path)
}

fn image_size(path: &Path) -> (u32, u32) {
    ::image::image_dimensions(path).unwrap()
}

/// An image turned, then its window closed at once: the turn is in the
/// file by the time the window closes.
#[test]
fn closing_an_image_right_after_an_edit_writes_it_first() {
    let (_dir, path) = png_in_folder(40, 20);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    driver.send(Message::CloseRequested(id));
    let closed = driver.run_until(Duration::from_secs(30), |driver| {
        driver.closed.contains(&id)
    });
    assert!(closed, "the window did not close");
    assert_eq!(image_size(&path), (20, 40));
}

/// The same for Command-Q.
#[test]
fn quitting_right_after_an_image_edit_writes_it_first() {
    let (_dir, path) = png_in_folder(40, 20);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateLeft),
    ));
    driver.quit(id);
    let ended = driver.run_until(Duration::from_secs(30), |driver| driver.exited);
    assert!(ended, "prev did not quit");
    assert_eq!(image_size(&path), (20, 40));
}

/// A window with nothing to write closes at once, and quitting with no
/// edits anywhere ends prev at once, the file untouched.
#[test]
fn nothing_to_write_closes_and_quits_at_once() {
    let (_dir, path) = form_in_folder();
    let before = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(Duration::from_secs(5), |driver| driver.closed.contains(&id)));
    let id = driver.open(&path);
    driver.quit(id);
    assert!(driver.run_until(Duration::from_secs(5), |driver| driver.exited));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// A grade pasted as a text box, which the document has taken and said
/// so, though the window has not yet heard: the reply is handed back
/// unread, as if still waiting in line behind what comes next.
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

/// Close, Quit, Export, Share or Print chosen in the moment after the
/// document took a grade and before the window heard (review of
/// 103a162, finding 2): the grade is in the file, the copy and the
/// printout all the same, whether the window hears in the meantime or
/// never does.
#[test]
fn a_grade_the_window_has_not_heard_about_yet_is_kept() {
    let mut commands = vec!["close", "close, never heard", "quit", "export", "print"];
    if cfg!(target_os = "macos") {
        commands.push("share");
    }
    for command in commands {
        let (dir, path) = form_in_folder();
        let copy = dir.path().join("copy.pdf");
        let mut driver = Driver::new();
        let id = driver.open(&path);
        driver.send(Message::WindowFocused(id));
        let reply = grade_not_yet_heard(&mut driver, id);
        match command {
            "close" | "close, never heard" => driver.send(Message::CloseRequested(id)),
            "quit" => driver.quit(id),
            "export" => driver.export(id, &[], &copy),
            "print" => driver.send(Message::Pdf(
                driver.prev.doc(id),
                pdf_window::Message::Print,
            )),
            #[cfg(target_os = "macos")]
            "share" => driver.send(Message::External(External::SaveForShare)),
            _ => unreachable!(),
        }
        if command != "close, never heard" {
            driver.send(reply);
        }
        let done = driver.run_until(Duration::from_secs(30), |driver| match command {
            "quit" => driver.exited,
            "export" => copy.is_file(),
            "print" => !driver.printed.is_empty(),
            #[cfg(target_os = "macos")]
            "share" => driver.prev.share_wait.is_none(),
            _ => driver.closed.contains(&id),
        });
        assert!(done, "{command}: never finished");
        driver.run_for(Duration::from_millis(300));
        match command {
            "export" => {
                assert!(has_grade(&copy), "{command}: the copy lacks the grade");
                assert!(has_grade(&path), "{command}: the original lacks the grade");
            }
            "print" => {
                std::fs::write(&copy, driver.printed.last().unwrap()).unwrap();
                assert!(has_grade(&copy), "{command}: the printout lacks the grade");
            }
            _ => assert!(has_grade(&path), "{command}: the file lacks the grade"),
        }
    }
}

/// A write that has not answered after CLOSE_WAIT does not hold the
/// window for ever: it stays open and says so, and the write still lands.
#[test]
fn a_save_that_takes_too_long_leaves_the_window_open_and_says_so() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Katherine Johnson"));
    driver.send(Message::CloseRequested(id));
    // The time limit, at once, before the write has answered.
    let wait = driver.prev.closing[&driver.prev.doc(id)].ticket;
    driver.send(Message::CloseWaitOver(driver.prev.doc(id), wait));
    assert!(driver.prev.closing.is_empty());
    assert_eq!(
        driver.prev.windows[&id].active_tab().notice.as_deref(),
        Some(prev::fl!("app-still-saving").as_str())
    );
    driver.run_for(Duration::from_millis(500));
    assert!(!driver.closed.contains(&id));
    assert_eq!(field_on_disk(&path, "name").value, "Katherine Johnson");
    // The same for quitting: prev stays.
    driver.edit(id, note("Grade A"));
    driver.quit(id);
    let wait = driver.prev.closing[&driver.prev.doc(id)].ticket;
    driver.send(Message::CloseWaitOver(driver.prev.doc(id), wait));
    driver.run_for(Duration::from_millis(500));
    assert!(!driver.exited);
    assert_eq!(notes_on_disk(&path), ["Grade A"]);
}

// Exporting and sharing right after an edit (report item 4).

impl Driver {
    /// Exports window `id`'s whole document to `target` through the
    /// export dialog, with `choices`, as the reader does.
    pub fn export(&mut self, id: window::Id, choices: &[pdf_window::ExportMessage], target: &Path) {
        self.send(Message::Pdf(
            self.prev.doc(id),
            pdf_window::Message::PageAction(pdf_window::PageAction::Export),
        ));
        for choice in choices {
            self.send(Message::Pdf(
                self.prev.doc(id),
                pdf_window::Message::Export(choice.clone()),
            ));
        }
        self.send(Message::Pdf(
            self.prev.doc(id),
            pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
                target.to_path_buf(),
            )))),
        ));
    }

    /// Opens a password-protected PDF and unlocks it with `password`.
    pub fn open_locked(&mut self, path: &Path, password: &str) -> window::Id {
        let opening = self.prev.open_document(path.to_path_buf());
        self.add(opening);
        let id = *self.prev.windows.keys().last().unwrap();
        assert!(self.run_until(Duration::from_secs(30), |driver| {
            driver.pdf(id).is_some_and(PdfWindow::is_locked)
        }));
        self.send(Message::Pdf(
            self.prev.doc(id),
            pdf_window::Message::PasswordChanged(password.into()),
        ));
        self.send(Message::Pdf(
            self.prev.doc(id),
            pdf_window::Message::SubmitPassword,
        ));
        assert!(self.run_until(Duration::from_secs(30), |driver| {
            driver.pdf(id).is_some_and(|pdf| pdf.viewer().is_some())
        }));
        id
    }
}

/// The notes on the first page of the PDF at `path`, unlocked with
/// `password` when it asks for one; `None` when it asks for one and
/// `password` does not open it.
fn notes_unlocked(path: &Path, password: Option<&str>) -> Option<Vec<String>> {
    let mut document = MupdfEngine.open(path).unwrap();
    if document.needs_password() && !document.authenticate(password?) {
        return None;
    }
    Some(
        document
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|annotation| annotation.contents)
            .collect(),
    )
}

fn password_choices(password: &str) -> Vec<pdf_window::ExportMessage> {
    vec![
        pdf_window::ExportMessage::Encrypt(true),
        pdf_window::ExportMessage::Password(password.into()),
        pdf_window::ExportMessage::Confirm(password.into()),
    ]
}

/// A note, then at once a whole-document export, plain or with a
/// password: the copy and the original both hold the note, and a later
/// note joins it in the original.
#[test]
fn a_whole_export_right_after_an_edit_writes_it_to_the_original_too() {
    for (name, choices, password) in [
        ("plain", vec![], None),
        ("password", password_choices("copy"), Some("copy")),
    ] {
        let (dir, path) = form_in_folder();
        let copy = dir.path().join("copy.pdf");
        let mut driver = Driver::timed(25);
        let id = driver.open(&path);
        driver.edit(id, note("Grade B"));
        driver.export(id, &choices, &copy);
        // Past the autosave's wait, so anything owed has been written.
        assert!(driver.run_until(Duration::from_secs(30), |_| copy.is_file()));
        driver.run_for(Duration::from_millis(100));
        assert_eq!(
            notes_unlocked(&copy, password),
            Some(vec!["Grade B".to_owned()]),
            "{name}: the copy"
        );
        assert_eq!(notes_on_disk(&path), ["Grade B"], "{name}: the original");
        driver.edit(id, note("Grade B+"));
        assert!(driver.run_until(Duration::from_secs(10), |_| {
            notes_on_disk(&path) == ["Grade B", "Grade B+"]
        }));
        assert_eq!(
            notes_on_disk(&path),
            ["Grade B", "Grade B+"],
            "{name}: the original after a later note"
        );
    }
}

/// A form field filled, then at once an export of the whole document as
/// a picture: the original holds the value too.
#[test]
fn an_image_export_right_after_an_edit_writes_it_to_the_original_too() {
    let (dir, path) = form_in_folder();
    let copy = dir.path().join("copy.png");
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Dorothy Vaughan"));
    driver.export(
        id,
        &[pdf_window::ExportMessage::Format(
            prev::pdf::export::Format::Png,
        )],
        &copy,
    );
    // The original has it as soon as the copy is made.
    assert!(driver.run_until(Duration::from_secs(30), |_| copy.is_file()));
    driver.run_for(Duration::from_millis(100));
    assert_eq!(field_on_disk(&path, "name").value, "Dorothy Vaughan");
}

/// A password-protected original: a note, then at once a whole export of
/// each kind, then closing. The original keeps its password and the note
/// stays readable, as the note is written before the export touches the
/// open document. (Exporting first and editing after is report item 1,
/// which this does not change.)
#[test]
fn a_protected_original_keeps_its_password_when_an_edit_is_exported_at_once() {
    let password = Some("secret");
    for (name, choices) in [
        ("plain", vec![]),
        ("with a password", password_choices("copy")),
        ("flatten", vec![pdf_window::ExportMessage::Flatten(true)]),
        ("reduce", vec![pdf_window::ExportMessage::Reduce(true)]),
    ] {
        let (dir, path) = form_in_folder();
        let locked = {
            let mut document = MupdfEngine.open(&path).unwrap();
            document
                .export(&prev_pdf::engine::ExportOptions {
                    password: password.map(str::to_owned),
                    ..Default::default()
                })
                .unwrap()
        };
        std::fs::write(&path, locked).unwrap();
        let copy = dir.path().join("copy.pdf");
        let mut driver = Driver::timed(25);
        let id = driver.open_locked(&path, "secret");
        driver.edit(id, note("Grade B"));
        driver.export(id, &choices, &copy);
        assert!(driver.run_until(Duration::from_secs(30), |_| copy.is_file()));
        driver.run_for(Duration::from_millis(100));
        driver.send(Message::CloseRequested(id));
        assert!(
            driver.run_until(Duration::from_secs(30), |driver| driver
                .closed
                .contains(&id)),
            "{name}: did not close"
        );
        driver.run_for(Duration::from_millis(100));
        assert!(
            MupdfEngine.open(&path).unwrap().needs_password(),
            "{name}: lost its password"
        );
        assert_eq!(
            notes_unlocked(&path, password),
            Some(vec!["Grade B".to_owned()]),
            "{name}: the original"
        );
    }
}

/// A password-protected original exported whole with no edit, then
/// closed: closing writes nothing, so the original is as it was.
#[test]
fn closing_after_a_clean_whole_export_leaves_a_protected_original_alone() {
    let (dir, path) = form_in_folder();
    let locked = MupdfEngine
        .open(&path)
        .unwrap()
        .export(&prev_pdf::engine::ExportOptions {
            password: Some("secret".into()),
            ..Default::default()
        })
        .unwrap();
    std::fs::write(&path, &locked).unwrap();
    for (name, choices) in [
        ("plain", vec![]),
        ("flatten", vec![pdf_window::ExportMessage::Flatten(true)]),
        ("reduce", vec![pdf_window::ExportMessage::Reduce(true)]),
    ] {
        let copy = dir.path().join(format!("{name}.pdf"));
        let mut driver = Driver::new();
        let id = driver.open_locked(&path, "secret");
        driver.export(id, &choices, &copy);
        assert!(driver.run_until(Duration::from_secs(30), |_| copy.is_file()));
        driver.send(Message::CloseRequested(id));
        assert!(driver.run_until(Duration::from_secs(30), |driver| {
            driver.closed.contains(&id)
        }));
        driver.run_for(Duration::from_millis(100));
        assert_eq!(std::fs::read(&path).unwrap(), locked, "{name}");
    }
}

/// File > Share chosen right after a note, a form field and a page turn:
/// prev writes them, then the window reports the file complete, which is
/// when the Share menu hands it to the service (the file itself, as
/// `the_only_shared_item_is_the_local_file_url` shows).
#[cfg(target_os = "macos")]
#[test]
fn share_right_after_edits_writes_them_first() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.edit(id, fill(&path, "Ada Lovelace"));
    driver.edit(id, note("Grade B"));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::PageAction(pdf_window::PageAction::RotateRight),
    ));
    // The document thread has not answered for these yet, so the window
    // does not know of them; Share writes first all the same.
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.prev.share_wait.is_some());
    let shared = driver.run_until(Duration::from_secs(30), |driver| {
        driver.prev.share_wait.is_none()
    });
    assert!(shared, "Share never went ahead");
    // At that moment the file holds all three, and Share permits it.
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
}

#[cfg(target_os = "macos")]
#[test]
fn cove_05_pkg_b_share_stops_on_a_replacement_during_the_save_gate() {
    let (_dir, path) = form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    let _ = prev::share_macos::take_settled();
    driver.edit(id, note("Unsaved grade"));
    let replacement = path.with_extension("replacement");
    std::fs::copy(&path, &replacement).unwrap();
    let bytes = std::fs::read(&replacement).unwrap();
    std::fs::rename(&replacement, &path).unwrap();
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(Duration::from_secs(30), |driver| {
        driver.prev.share_wait.is_none()
    }));
    assert_eq!(prev::share_macos::take_settled(), Some(false));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

/// The same for an image: Share writes the turned picture first.
#[cfg(target_os = "macos")]
#[test]
fn share_right_after_an_image_edit_writes_it_first() {
    let (_dir, path) = png_in_folder(40, 20);
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    assert!(!driver.images(id).unwrap().share_status().permits(true));
    driver.send(Message::External(External::SaveForShare));
    let shared = driver.run_until(Duration::from_secs(30), |driver| {
        driver.prev.share_wait.is_none()
    });
    assert!(shared, "Share never went ahead");
    assert!(driver.images(id).unwrap().share_status().permits(true));
    assert_eq!(image_size(&path), (20, 40));
}

/// After a whole-document export Share stays off (the latch), and a
/// request to write first changes nothing about that.
#[cfg(target_os = "macos")]
#[test]
fn share_stays_off_after_a_whole_export_even_when_asked_to_write_first() {
    let (dir, path) = form_in_folder();
    let mut driver = Driver::timed(25);
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.export(id, &[], &dir.path().join("copy.pdf"));
    driver.edit(id, note("Grade B"));
    driver.send(Message::External(External::SaveForShare));
    driver.run_for(Duration::from_millis(300));
    let status = driver.pdf(id).unwrap().share_status();
    assert!(status.stale);
    assert!(!status.permits(true));
    assert!(!status.waits_for_save(true));
}

/// What the window shows of its edits: the window still holds them.
fn edits_held(driver: &Driver, id: window::Id) -> bool {
    let status = driver.pdf(id).unwrap().share_status();
    status.edited > status.saved
}

// A file replaced on disk while open, as another program does it.

/// Puts `bytes` in place of the file at `path` as another program saving
/// a new version does: written beside it, then renamed over it.
fn replace_on_disk(path: &Path, bytes: &[u8]) {
    let incoming = path.with_extension("incoming");
    std::fs::write(&incoming, bytes).unwrap();
    std::fs::rename(&incoming, path).unwrap();
}

/// After File > Share has written an image's edit at once, the next edit
/// waits the autosave's time again rather than being written at once.
#[cfg(target_os = "macos")]
#[test]
fn after_share_image_edits_wait_for_the_autosave_again() {
    let (_dir, path) = png_in_folder(40, 20);
    let mut driver = Driver::timed(350);
    let id = driver.open(&path);
    driver.send(Message::WindowFocused(id));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(Duration::from_secs(30), |driver| {
        driver.prev.share_wait.is_none()
    }));
    assert_eq!(image_size(&path), (20, 40));
    driver.send(Message::Image(
        driver.prev.doc(id),
        image_window::Message::Edit(image_window::Edit::RotateRight),
    ));
    driver.run_for(Duration::from_millis(100));
    assert_eq!(
        image_size(&path),
        (20, 40),
        "written before the autosave's wait"
    );
    driver.run_for(Duration::from_millis(600));
    assert_eq!(image_size(&path), (40, 20));
}

/// Test documents shared with the PDF engine's own tests.
#[path = "../../../prev-pdf/tests/common/mod.rs"]
pub(super) mod fixture;

#[test]
fn moving_past_the_window_edge_prepares_the_thumbnail_drag() {
    use iced::Point;

    let (_dir, path) = round2::student_in_folder("Grade");
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let _ = driver
        .prev
        .update(Message::Resized(id, Size::new(800., 600.)));
    let _ = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsViewportMoved(Point::new(50., 80.)),
    ));
    let _ = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsMoved(Point::new(50., 80.)),
    ));
    let _ = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailPressed(0),
    ));
    let _ = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsViewportMoved(Point::new(30., 80.)),
    ));
    let _ = driver.prev.update(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ThumbnailsMoved(Point::new(30., 80.)),
    ));
    let _ = driver
        .prev
        .update(Message::PointerMoved(id, Point::new(30., 80.)));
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
            assert_eq!(window, driver.prev.doc(id));
            assert_eq!(pages, [0]);
            Some(result)
        }
        _ => None,
    });
    result.expect("outside the window prepares a PDF").expect("exported drag file");
    prev::drag::clean_up();
}

#[path = "save_round2_tests.rs"]
mod round2;
pub(super) use round2::click_field;

#[path = "save_round3_tests.rs"]
mod round3;

#[cfg(unix)]
#[path = "save_step6_tests.rs"]
mod step6;

/// Two live PDFs in one native window, constructed headlessly for Step 1.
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
fn window_closed_flushes_each_pdf_tab() {
    let (_first, a) = form_in_folder();
    let (_second, b) = form_in_folder();
    let mut driver = Driver::new();
    let window = pdfs_in_one_window(&mut driver, &a, &b);
    for (doc, grade) in driver
        .prev
        .all_docs()
        .into_iter()
        .zip(["Grade A", "Grade B"])
    {
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(grade)))),
        ));
    }

    driver.send(Message::WindowClosed(window));
    assert!(driver.prev.windows.is_empty());
    assert_eq!(driver.prev.pending_saves, 2);
    assert!(driver.run_until(Duration::from_secs(5), |driver| driver.exited));
    assert_eq!(driver.prev.pending_saves, 0);
    assert_eq!(notes_on_disk(&a), ["Grade A"]);
    assert_eq!(notes_on_disk(&b), ["Grade B"]);
}

#[test]
fn begin_quit_waits_for_each_pdf_tab() {
    let (_first, a) = form_in_folder();
    let (_second, b) = form_in_folder();
    let mut driver = Driver::new();
    let window = pdfs_in_one_window(&mut driver, &a, &b);
    let docs = driver.prev.all_docs();
    for (doc, grade) in docs.iter().copied().zip(["Grade A", "Grade B"]) {
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(grade)))),
        ));
    }

    let task = driver.prev.begin_quit();
    assert_eq!(
        driver.prev.closing.keys().copied().collect::<Vec<_>>(),
        docs
    );
    assert!(!driver.exited);
    driver.add(task);
    assert!(driver.run_until(Duration::from_secs(5), |driver| driver.exited));
    assert!(driver.closed.is_empty());
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    assert_eq!(notes_on_disk(&a), ["Grade A"]);
    assert_eq!(notes_on_disk(&b), ["Grade B"]);
}

#[test]
fn closing_a_photo_honors_the_confirmed_markup_discard() {
    use image_window::Message as Image;

    let (_dir, path) = png_in_folder(100, 100);
    let original = std::fs::read(&path).unwrap();
    let mut driver = Driver::new();
    let window = driver.open(&path);
    let doc = driver.prev.doc(window);
    driver.send(Message::Image(doc, Image::ToggleMarkup));
    assert!(driver.run_until(Duration::from_secs(5), |driver| {
        driver
            .images(window)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, viewer, _)| viewer.is_some())
    }));
    driver.send(Message::Image(
        doc,
        Image::Markup(
            0,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(note("Unsaved photo markup")))),
        ),
    ));
    assert!(driver.run_until(Duration::from_secs(5), |driver| {
        driver
            .images(window)
            .unwrap()
            .agent_markup()
            .is_some_and(|(_, viewer, _)| {
                viewer.is_some_and(|viewer| viewer.selected_annotation().is_some())
            })
    }));

    driver.send(Message::CloseRequested(window));
    assert!(driver.prev.closing.is_empty());
    driver.send(Message::Image(
        doc,
        Image::Close(image_window::CloseChoice::Discard),
    ));
    assert!(driver.run_until(Duration::from_secs(5), |driver| {
        driver.closed.contains(&window)
    }));
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[path = "tab_save_tests.rs"]
mod tab_save_tests;

#[cfg(target_os = "macos")]
mod duplicate_tabs;

#[cfg(target_os = "macos")]
mod cove_07_markup;

mod cove_markup_defaults;

#[test]
fn moved_note_survives_replacement_and_old_window_close() {
    let (dir, original) = form_in_folder();
    let sibling = original.with_file_name("Other student.pdf");
    let sibling_bytes = form_pdf();
    std::fs::write(&sibling, &sibling_bytes).unwrap();
    let mut driver = Driver::new();
    let old = driver.open(&sibling);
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
            // Round 2: let go below the old window, not on its own page,
            // where a tab now stays (the builder moved only this point).
            to: iced::Point::new(340., 4000.),
        },
    ));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, old);
    driver.send(Message::CloseRequested(old));
    assert!(driver.run_until(limit, |d| d.closed.contains(&old)));
    driver.quit(moved);
    assert!(driver.run_until(limit, |d| {
        d.exited || d.prev.save_state(doc) == SaveState::Failed
    }));
    assert!(!driver.exited);
    assert_eq!(driver.prev.active(moved), Some(doc));
    assert_eq!(std::fs::read(&original).unwrap(), replacement);

    driver.send(Message::CloseRequested(moved));
    driver.send(Message::Pdf(
        doc,
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Export),
    ));
    let recovered = dir.path().join("Recovered grade.pdf");
    driver.send(Message::Pdf(
        doc,
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
            recovered.clone(),
        )))),
    ));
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
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let doc = driver.prev.doc(id);
    assert!(!driver.images(id).unwrap().can_undo_current());
    driver.send(Message::Image(
        doc,
        image_window::Message::Edit(image_window::Edit::Sharpen),
    ));
    assert!(driver.images(id).unwrap().can_undo_current());
    assert_ne!(driver.prev.save_state(doc), SaveState::Saved);
    driver.send(Message::Image(
        doc,
        image_window::Message::Edit(image_window::Edit::Undo),
    ));
    assert!(driver.images(id).unwrap().can_redo_current());
    let state = driver.prev.save_state(doc);
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(Duration::from_secs(30), |d| d.closed.contains(&id)));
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
        let opening = d.prev.open_document(path.clone());
        d.add(opening);
        assert!(d.run_until(Duration::from_secs(5), |d| {
            d.prev.tab_showing(&path).and_then(|id| d.prev.tab(id)).is_some_and(|tab| {
                matches!(&tab.content, Content::Document(doc) if doc.markdown.as_ref().is_some_and(|md| md.has_content()))
            })
        }));
        let id = d.prev.tab_showing(&path).unwrap();
        let window = d.prev.locate(id).unwrap().0;
        d.send(Message::Markdown(id, M::ToggleEdit));
        d.send(Message::Markdown(
            id,
            M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        ));
        d.send(Message::Markdown(
            id,
            M::SaveFinished(SaveOutcome::Failed("locked".into())),
        ));
        assert_eq!(d.prev.save_state(id), SaveState::Failed);
        d.prev.ask_unsaved(id);
        assert!(d.prev.markdown_mut(id).unwrap().edit_sheet_id().is_some());
        d.send(Message::Markdown(id, M::LeaveDecision(LeaveChoice::Cancel)));
        if discard {
            prev_store::atomic::write(&path, b"replacement").unwrap();
            d.send(Message::Markdown(id, M::FileChanged));
            d.quit(window);
            d.send(Message::Markdown(
                id,
                M::LeaveDecision(LeaveChoice::DontSave),
            ));
            assert!(d.run_until(Duration::from_secs(5), |d| d.exited));
            assert_eq!(std::fs::read(path).unwrap(), b"replacement");
        } else {
            let _ = d.prev.markdown_mut(id).unwrap().shortcut(Action::Undo);
            assert_eq!(d.prev.save_state(id), SaveState::Saved);
            d.send(Message::CloseRequested(window));
            assert!(d.run_until(Duration::from_secs(5), |d| d.closed.contains(&window)));
            assert_eq!(std::fs::read(path).unwrap(), b"before");
        }
    }
}

#[cfg(unix)]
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
    let paths: Vec<_> = dialog
        .temp_files
        .iter()
        .map(|file| file.to_path_buf())
        .collect();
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
