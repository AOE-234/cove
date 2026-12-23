use super::*;
pub use crate::fixture;
use iced::futures::{FutureExt, StreamExt, stream::BoxStream};
use iced_runtime::Action as Run;
use prev::External;
use prev::image::window::ImageWindow;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_pdf::annotation::{Annotation, Field, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use std::time::{Duration, Instant};

/// Version history, signatures and bookmarks go to the tests' isolated folder.
pub fn isolate_stores() {
    prev_store::paths::set_locations(
        prev_store::paths::Locations::defaults().expect("test builds have their own folders"),
    );
}

/// prev, with the tasks it has started running as iced runs them.
pub struct SaveDriver {
    pub prev: Prev,
    pub drop_ticks: usize,
    autosave: Option<Duration>,
    streams: Vec<BoxStream<'static, Run<Message>>>,
    pub closed: Vec<window::Id>,
    pub focused: Vec<window::Id>,
    pub exited: bool,
    pub printed: Vec<Vec<u8>>,
}

pub use SaveDriver as Driver;

impl Default for SaveDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl SaveDriver {
    pub fn new() -> Self {
        isolate_stores();
        // Blank test pages look scanned. Turn recognition on where a test
        // reads words from a picture.
        let settings = Settings {
            live_text_ocr: false,
            ..Settings::default()
        };
        let mut prev = Prev::with_settings(settings, None, None);
        prev.without_a_screen();
        Self {
            prev,
            streams: Vec::new(),
            drop_ticks: 0,
            autosave: None,
            closed: Vec::new(),
            focused: Vec::new(),
            exited: false,
            printed: Vec::new(),
        }
    }

    pub fn timed(ms: u64) -> Self {
        Self {
            autosave: Some(Duration::from_millis(ms)),
            ..Self::new()
        }
    }

    pub fn add(&mut self, task: Task<Message>) {
        self.streams.extend(iced_runtime::task::into_stream(task));
    }

    pub fn send_pdf(&mut self, doc: DocId, message: pdf_window::Message) {
        self.send(Message::Pdf(doc, message));
    }

    pub fn send_image(&mut self, doc: DocId, message: image_window::Message) {
        self.send(Message::Image(doc, message));
    }

    pub fn send_markdown(&mut self, doc: DocId, message: prev::markdown::Message) {
        self.send(Message::Markdown(doc, message));
    }

    pub fn send_edit(&mut self, doc: DocId, edit: EditMessage) {
        self.send_pdf(doc, pdf_window::Message::Edit(edit));
    }

    pub fn send_viewer(&mut self, doc: DocId, message: prev::pdf::viewer::PdfMessage) {
        self.send_pdf(doc, pdf_window::Message::Viewer(message));
    }

    pub fn page_action(&mut self, doc: DocId, action: pdf_window::PageAction) {
        self.send_pdf(doc, pdf_window::Message::PageAction(action));
    }

    pub fn unsaved_choice(&mut self, doc: DocId, choice: pdf_window::UnsavedChoice) {
        self.send_pdf(doc, pdf_window::Message::Unsaved(choice));
    }

    pub fn edit_image(&mut self, doc: DocId, edit: image_window::Edit) {
        self.send_image(doc, image_window::Message::Edit(edit));
    }

    pub fn viewer(&self, id: window::Id) -> &prev::pdf::viewer::PdfViewer {
        self.pdf(id).unwrap().viewer().unwrap()
    }

    pub fn tabs(&self, id: window::Id) -> Vec<DocId> {
        self.prev.windows[&id].tabs.iter().map(|t| t.id).collect()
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

    pub fn run_until(&mut self, limit: Duration, mut done: impl FnMut(&Self) -> bool) -> bool {
        self.drive_until(limit, &mut done)
    }

    fn drive_until(&mut self, limit: Duration, done: &mut dyn FnMut(&Self) -> bool) -> bool {
        let started = Instant::now();
        loop {
            if done(self) {
                return true;
            }
            if started.elapsed() > limit {
                return false;
            }
            let (mut outputs, mut closes) = (Vec::new(), Vec::new());
            self.streams.retain_mut(|stream| {
                loop {
                    match stream.next().now_or_never() {
                        Some(Some(Run::Output(msg))) => outputs.push(msg),
                        Some(Some(Run::Window(iced_runtime::window::Action::Close(id)))) => {
                            closes.push(id);
                        }
                        Some(Some(Run::Window(iced_runtime::window::Action::GainFocus(id)))) => {
                            self.focused.push(id);
                        }
                        Some(Some(Run::Exit)) => self.exited = true,
                        Some(Some(Run::Image(iced_runtime::image::Action::Allocate(
                            _,
                            answer,
                        )))) => {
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
                self.send(Message::WindowClosed(id));
            }
            if outputs.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            for message in outputs {
                if let Message::Pdf(id, pdf_window::Message::PrintReady(Ok(file))) = &message {
                    self.printed.push(std::fs::read(file.as_ref()).unwrap());
                    let id = *id;
                    drop(message);
                    self.send_pdf(id, pdf_window::Message::PrintFinished(Ok(())));
                    continue;
                }
                self.send(message);
            }
        }
    }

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

    pub fn with_file(mut self, path: &Path) -> (Self, window::Id) {
        let id = self.open(path);
        (self, id)
    }

    pub fn open(&mut self, path: &Path) -> window::Id {
        let before: Vec<window::Id> = self.prev.windows.keys().copied().collect();
        let opening = super::formats::open(&mut self.prev, path);
        self.add(opening);
        let id = *self
            .prev
            .windows
            .keys()
            .find(|id| !before.contains(id))
            .expect("a new window");
        let ready = self.run_until(Duration::from_secs(30), |d| {
            d.pdf(id).is_some_and(|p| p.viewer().is_some())
                || d.images(id).is_some_and(|i| i.shown_image().is_some())
        });
        assert!(ready, "{} never opened", path.display());
        id
    }

    pub fn edit(&mut self, id: window::Id, edit: AgentEdit) {
        self.send_edit(self.prev.doc(id), EditMessage::Agent(Box::new(edit)));
    }

    pub fn save_now(&mut self, id: window::Id) {
        let doc = self.prev.doc(id);
        let task = self.prev.shortcut(doc, Action::Save);
        self.add(task);
        self.send(Message::Nothing);
        assert_eq!(self.prev.save_state(doc), SaveState::Saving);
    }

    pub fn quit(&mut self, id: window::Id) {
        let task = self.prev.shortcut(self.prev.doc(id), Action::Quit);
        self.add(task);
    }

    pub fn export(&mut self, id: window::Id, choices: &[pdf_window::ExportMessage], target: &Path) {
        let doc = self.prev.doc(id);
        self.page_action(doc, pdf_window::PageAction::Export);
        for choice in choices {
            self.send_pdf(doc, pdf_window::Message::Export(choice.clone()));
        }
        self.send_pdf(
            doc,
            pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
                target.to_path_buf(),
            )))),
        );
    }

    pub fn open_locked(&mut self, path: &Path, password: &str) -> window::Id {
        let opening = self.prev.open_document(path.to_path_buf());
        self.add(opening);
        let id = *self.prev.windows.keys().last().unwrap();
        assert!(self.run_until(Duration::from_secs(30), |d| {
            d.pdf(id).is_some_and(PdfWindow::is_locked)
        }));
        let doc = self.prev.doc(id);
        self.send_pdf(doc, pdf_window::Message::PasswordChanged(password.into()));
        self.send_pdf(doc, pdf_window::Message::SubmitPassword);
        assert!(self.run_until(Duration::from_secs(30), |d| {
            d.pdf(id).is_some_and(|p| p.viewer().is_some())
        }));
        id
    }

    pub fn close_and_wait(&mut self, id: window::Id, limit: Duration) {
        self.send(Message::CloseRequested(id));
        assert!(
            self.run_until(limit, |d| d.closed.contains(&id)),
            "window did not close"
        );
    }

    pub fn quit_and_wait(&mut self, id: window::Id, limit: Duration) {
        self.quit(id);
        assert!(self.run_until(limit, |d| d.exited), "app did not quit");
    }

    pub fn open_markdown(&mut self, path: &Path, limit: Duration) -> (window::Id, DocId) {
        let opening = self.prev.open_document(path.to_path_buf());
        self.add(opening);
        assert!(
            self.run_until(limit, |d| {
                d.prev
                    .tab_showing(path)
                    .and_then(|doc| match &d.prev.tab(doc)?.content {
                        Content::Document(document) => document.markdown.as_deref(),
                        Content::Start(_) => None,
                    })
                    .is_some_and(|md| md.has_content())
            }),
            "{} never loaded as Markdown",
            path.display()
        );
        let doc = self.prev.tab_showing(path).unwrap();
        let window = self.prev.locate(doc).unwrap().0;
        (window, doc)
    }

    pub fn open_photo_markup(&mut self, id: window::Id, draw_note: Option<&str>, limit: Duration) {
        let doc = self.prev.doc(id);
        self.send(Message::Image(doc, image_window::Message::ToggleMarkup));
        assert!(
            self.run_until(limit, |d| {
                d.images(id)
                    .and_then(|images| images.agent_markup())
                    .is_some_and(|(_, viewer, _)| viewer.is_some())
            }),
            "photo markup viewer never opened"
        );
        if let Some(text) = draw_note {
            self.send_image(
                doc,
                image_window::Message::Markup(
                    0,
                    pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(text)))),
                ),
            );
            assert!(
                self.run_until(limit, |d| {
                    d.images(id)
                        .and_then(|images| images.agent_markup())
                        .is_some_and(|(_, viewer, _)| {
                            viewer.is_some_and(|v| v.selected_annotation().is_some())
                        })
                }),
                "photo markup note was not accepted"
            );
        }
    }

    pub fn export_photo_png(&mut self, id: window::Id, target: &Path) {
        let doc = self.prev.doc(id);
        self.send(Message::Image(doc, image_window::Message::Export));
        self.send(Message::Image(
            doc,
            image_window::Message::ExportFormat("png"),
        ));
        self.send_image(
            doc,
            image_window::Message::ExportTarget(Ok(Some(target.to_path_buf()))),
        );
    }

    /// Blocks the real PDF worker queue via a gated export so tests do not race CPU speed.
    pub fn block_pdf_worker(&self, id: window::Id, limit: Duration) -> impl FnOnce() + use<> {
        let (entered, busy) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let hold = self.pdf(id).unwrap().document().unwrap().export(
            prev_pdf::engine::ExportOptions::default(),
            Box::new(move |_| {
                entered.send(()).unwrap();
                released
                    .recv_timeout(Duration::from_secs(15))
                    .map_err(|error| error.to_string())
            }),
        );
        busy.recv_timeout(limit).unwrap();
        move || {
            release.send(()).unwrap();
            prev_pdf::worker::flatten(iced::futures::executor::block_on(hold)).unwrap();
        }
    }
}

/// Marks a file Read-only, as its Properties do, until dropped, even on panic.
pub struct ReadOnlyLock(PathBuf);

fn read_only(path: &Path, only: bool) {
    let mut allowed = std::fs::metadata(path).unwrap().permissions();
    allowed.set_readonly(only);
    std::fs::set_permissions(path, allowed).unwrap();
}

impl ReadOnlyLock {
    pub fn lock(path: &Path) -> Self {
        read_only(path, true);
        Self(path.to_path_buf())
    }
}

impl Drop for ReadOnlyLock {
    fn drop(&mut self) {
        read_only(&self.0, false);
    }
}

/// Changes who may do what in `folder`, with Windows' own tool.
fn access(folder: &Path, change: &[&str]) -> bool {
    std::process::Command::new("icacls")
        .arg(folder)
        .args(change)
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Whether anyone may read the file at `path`.
pub fn let_read(path: &Path, may: bool) {
    if may {
        assert!(access(path, &["/remove:d", "*S-1-1-0"]));
    } else {
        assert!(access(path, &["/deny", "*S-1-1-0:(RD)"]));
    }
}

/// Refuses every write to a folder until dropped, even on panic.
pub struct ReadOnlyFolder(PathBuf);

impl ReadOnlyFolder {
    pub fn lock_dir(dir: &Path) -> Self {
        // Nobody may add a file or folder here, or take one away. Whoever
        // may delete a file itself needs no right to the folder.
        assert!(access(
            dir,
            &["/deny", "*S-1-1-0:(WD,AD,DC)", "*S-1-1-0:(OI)(IO)(DE)"]
        ));
        assert!(
            tempfile::tempfile_in(dir).is_err(),
            "needs permissions, which this drive may lack"
        );
        Self(dir.to_path_buf())
    }

    pub fn lock_parent(path: &Path) -> Self {
        Self::lock_dir(path.parent().unwrap())
    }
}

impl Drop for ReadOnlyFolder {
    fn drop(&mut self) {
        access(&self.0, &["/remove:d", "*S-1-1-0"]);
    }
}

pub fn png_in_folder(width: u32, height: u32) -> (tempfile::TempDir, PathBuf) {
    let dir = test_folder();
    let path = dir.path().join("photo.png");
    ImageFixture::rgba(&path, width, height, [200, 30, 30, 255]);
    (dir, path)
}

pub fn image_size(path: &Path) -> (u32, u32) {
    settled(|| image::image_dimensions(path))
}

/// What `read` gives of a file Cove may be saving just then. Windows puts a
/// new file in an old one's place in two steps, and for a moment there is
/// none, or none that can be opened.
pub fn settled<T, E: std::fmt::Debug>(read: impl Fn() -> Result<T, E>) -> T {
    let mut tries = 100;
    loop {
        match read() {
            Err(_) if tries > 0 => tries -= 1,
            read => return read.unwrap(),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn protect_pdf(bytes: &[u8], password: &str) -> Vec<u8> {
    let dir = test_folder();
    let path = dir.path().join("plain.pdf");
    std::fs::write(&path, bytes).unwrap();
    MupdfEngine
        .open(&path)
        .unwrap()
        .export(&prev_pdf::engine::ExportOptions {
            password: Some(password.into()),
            ..Default::default()
        })
        .unwrap()
}

pub fn replace_on_disk(path: &Path, bytes: &[u8]) {
    let incoming = path.with_extension("incoming");
    std::fs::write(&incoming, bytes).unwrap();
    date_later(&incoming);
    std::fs::rename(&incoming, path).unwrap();
}

/// Gives a file that takes another's place a later date on a USB stick. Only
/// what a file holds and when it was written, to two seconds, tell one from
/// the next there.
pub fn date_later(path: &Path) {
    if !numbers_files(path) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(3600);
        file.set_modified(later).unwrap();
    }
}

pub fn notes_unlocked(path: &Path, password: Option<&str>) -> Option<Vec<String>> {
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

pub fn password_choices(password: &str) -> Vec<pdf_window::ExportMessage> {
    vec![
        pdf_window::ExportMessage::Encrypt(true),
        pdf_window::ExportMessage::Password(password.into()),
        pdf_window::ExportMessage::Confirm(password.into()),
    ]
}

pub fn note(text: &str) -> AgentEdit {
    let mut annotation = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
    annotation.contents = text.into();
    AgentEdit::Add {
        page: 0,
        annotation,
    }
}

fn on_disk(path: &Path) -> Box<dyn prev_pdf::engine::Document> {
    settled(|| MupdfEngine.open(path))
}

pub fn notes_on_disk(path: &Path) -> Vec<String> {
    on_disk(path)
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|a| a.contents)
        .collect()
}

pub fn field_on_disk(path: &Path, name: &str) -> Field {
    on_disk(path)
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|f| f.name == name)
        .unwrap()
}

pub fn form_pdf() -> Vec<u8> {
    let objects: [&[u8]; 5] = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [4 0 R] >>",
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 700 300 724] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    crate::PdfBuilder::V1_7.assemble(&objects)
}

pub fn form_in_folder() -> (tempfile::TempDir, PathBuf) {
    file_in_folder("form.pdf", form_pdf())
}

pub fn fill(path: &Path, value: &str) -> AgentEdit {
    AgentEdit::Field {
        page: 0,
        field: Box::new(field_on_disk(path, "name")),
        value: value.into(),
    }
}

pub fn click_field(driver: &mut SaveDriver, id: window::Id, name: &str) {
    use prev::pdf::viewer::PdfMessage;
    assert!(driver.run_until(Duration::from_secs(10), |d| {
        d.pdf(id)
            .and_then(|p| p.viewer())
            .filter(|v| !v.page_change_pending())
            .and_then(|v| v.markup.get(&0))
            .is_some_and(|m| m.fields.iter().any(|f| f.name == name))
    }));
    let viewer = driver.viewer(id);
    let center = viewer.markup[&0]
        .fields
        .iter()
        .find(|f| f.name == name)
        .unwrap()
        .rect
        .center();
    let (x, y) = viewer.layout.to_document(0, center).unwrap();
    let doc = driver.prev.doc(id);
    driver.send_viewer(
        doc,
        PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        },
    );
    driver.send_viewer(doc, PdfMessage::Release { x, y });
    assert!(
        driver
            .viewer(id)
            .edit
            .field
            .as_ref()
            .is_some_and(|e| e.field.name == name),
        "the form field {name} did not accept the click",
    );
}

pub fn submit_rename(driver: &mut Driver, id: window::Id, typed: &str) {
    let doc = driver.prev.doc(id);
    if let Some(pdf) = driver.prev.pdf_mut(doc) {
        let _ = pdf.open_name_popover_with_text(typed);
    }
    driver.send_pdf(doc, pdf_window::Message::RenameSubmitted);
}

pub fn type_text(driver: &mut Driver, id: window::Id, text: &str) {
    driver.send_edit(driver.prev.doc(id), EditMessage::FieldInput(text.into()));
}

pub type FormTabs = (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    Driver,
    window::Id,
    DocId,
    DocId,
);

pub fn form_tabs(second_name: &str, limit: Duration) -> FormTabs {
    let (dir, first) = form_in_folder();
    let second = dir.path().join(second_name);
    std::fs::copy(&first, &second).unwrap();
    let mut driver = Driver::new();
    let window = driver.open(&first);
    driver.send(Message::WindowFocused(window));
    let a = driver.prev.doc(window);
    driver.send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(driver.run_until(limit, |d| d.prev.open_batches.is_empty()));
    let b = driver.prev.doc(window);
    assert_ne!(a, b);
    assert!(driver.run_until(limit, |d| d.pdf(window).unwrap().viewer().is_some()));
    (dir, first, second, driver, window, a, b)
}

pub fn blank_packet(path: &Path, pages: usize) {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {pages} /Kids [{}] >>",
            (0..pages)
                .map(|i| format!("{} 0 R", i + 3))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
    ];
    for _ in 0..pages {
        objects.push(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>".to_vec());
    }
    std::fs::write(path, crate::PdfBuilder::V1_4.assemble(&objects)).unwrap();
}

pub fn qpdf_run(path: &Path, args: &[&str]) -> Vec<u8> {
    let out = std::process::Command::new("qpdf")
        .args(args)
        .arg(path)
        .output()
        .expect("qpdf is needed to verify saved PDFs");
    assert!(
        out.status.success(),
        "qpdf {args:?}: {} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

pub fn qpdf_check(path: &Path) {
    let _ = qpdf_run(path, &["--check"]);
}

/// The words on the PDF's pages, as another program reads them.
pub fn pdftotext(path: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("pdftotext")
        .args(args)
        .arg(path)
        .arg("-")
        .output()
        .expect("Poppler's pdftotext is needed to read the saved file back");
    assert!(
        out.status.success(),
        "pdftotext {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

pub fn qpdf_fields(path: &Path) -> Vec<(String, u64, String)> {
    let json: serde_json::Value =
        serde_json::from_slice(&qpdf_run(path, &["--json=2", "--json-key=acroform"])).unwrap();
    json["acroform"]["fields"]
        .as_array()
        .expect("qpdf lists the form's fields")
        .iter()
        .map(|field| {
            (
                field["fullname"].as_str().unwrap_or_default().to_owned(),
                field["pageposfrom1"].as_u64().unwrap_or_default(),
                field["value"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("u:")
                    .to_owned(),
            )
        })
        .collect()
}

pub fn qpdf_whole_file(path: &Path) -> String {
    let read = settled(|| {
        let out = std::process::Command::new("qpdf")
            .args([
                "--qdf",
                "--object-streams=disable",
                "--stream-data=uncompress",
            ])
            .arg(path)
            .arg("-")
            .output()
            .expect("run qpdf");
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(format!("qpdf: {}", String::from_utf8_lossy(&out.stderr)))
        }
    });
    let mut text = String::from_utf8_lossy(&read).into_owned();
    text.push_str(&String::from_utf8_lossy(&settled(|| std::fs::read(path))));
    text
}

pub fn pdftk_names(path: &Path) -> Vec<String> {
    let out = std::process::Command::new("pdftk")
        .arg(path)
        .arg("dump_data_fields_utf8")
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("FieldName: ").map(str::to_owned))
        .collect()
}

/// The first page as Poppler, which shares nothing with Cove, draws it.
pub fn pdftoppm_rgb(path: &Path) -> image::RgbImage {
    let dir = test_folder();
    let prefix = dir.path().join("page");
    let out = std::process::Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", "144"])
        .arg(path)
        .arg(&prefix)
        .output()
        .expect("Poppler's pdftoppm is needed to read the saved file back");
    assert!(
        out.status.success(),
        "pdftoppm: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    image::open(prefix.with_extension("png")).unwrap().to_rgb8()
}
