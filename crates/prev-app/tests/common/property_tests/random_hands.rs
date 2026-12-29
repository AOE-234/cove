//! Two students' PDFs of one name in one window, graded in random order.
//! Each page carries its own word, so a grade on a wrong page shows. A plain
//! list of what each page should hold is kept beside Cove and compared after
//! every step with the document, its undo history and both files.
use super::*;
use crate::app::tab_open::OpenFrom;
use crate::app::{Action, DocId, SaveState};
use iced::futures::executor::block_on;
use pdf_window::{Message as P, PageAction, RevertMessage};
use prev::pdf::viewer::editing::AgentEdit;
use prev_store::versions::VersionStore;
use prev_test_kit::save::{qpdf_check, qpdf_fields};
use std::path::{Path, PathBuf};
use std::time::Instant;

const STUDENTS: [&str; 2] = ["Blue", "Omar"];
const PAGES: usize = 4;

/// One thing a hand does. A page number counts round the pages there are, so
/// the steps left still mean something when others are taken out.
#[derive(Clone, Copy, Debug)]
enum Step {
    SwitchTab,
    TwoPages,
    Note(usize),
    /// Types a grade in a text box and leaves it open.
    Type(usize),
    PasteText(usize),
    Answer(usize),
    Turn(usize),
    Delete(usize),
    Blank(usize),
    /// Drops three handouts of one page quickly, one after the other.
    Insert(usize),
    Move(usize, usize),
    Undo,
    Redo,
    Save,
    Revert(usize),
    Reopen,
}

fn random_steps(seed: u64, count: usize) -> Vec<Step> {
    let mut rng = Rng::new(seed);
    let step = |_| {
        let (page, other) = (rng.usize(12), rng.usize(12));
        match rng.usize(24) {
            0..=2 => Step::SwitchTab,
            3 => Step::TwoPages,
            4 | 5 => Step::Note(page),
            6..=8 => Step::Type(page),
            9 => Step::PasteText(page),
            10 | 11 => Step::Answer(page),
            12 => Step::Turn(page),
            13 | 14 => Step::Delete(page),
            15 => Step::Blank(page),
            16 => Step::Insert(page),
            17 => Step::Move(page, other),
            18 | 19 => Step::Undo,
            20 => Step::Redo,
            21 => Step::Save,
            22 => Step::Revert(page),
            _ => Step::Reopen,
        }
    };
    (0..count).map(step).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    word: String,
    turn: i32,
    answer: Option<String>,
    marks: Vec<String>,
}

type Sheets = Vec<Sheet>;

impl Sheet {
    fn mark(&mut self, text: String) {
        self.marks.push(text);
        self.marks.sort();
    }
}

fn packet(path: &Path, words: &[String]) {
    let count = words.len();
    let list = |first: usize| -> String {
        (0..count)
            .map(|at| format!("{} 0 R ", first + 3 * at))
            .collect()
    };
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 3 0 R >> >> >> >>",
            list(6)
        )
        .into_bytes(),
        format!("<< /Type /Pages /Count {count} /Kids [{}] >>", list(4)).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    for (at, word) in words.iter().enumerate() {
        let page = 4 + 3 * at;
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
/Resources << /Font << /F1 3 0 R >> >> /Annots [{} 0 R] >>",
                page + 1,
                page + 2
            )
            .into_bytes(),
        );
        let text = format!("BT /F1 24 Tf 72 700 Td ({word}) Tj ET");
        objects.push(prev_test_kit::fixture::stream_object("", text.as_bytes()));
        objects.push(
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade{at}) /V () \
/Rect [400 700 520 730] /DA (/Helv 12 Tf 0 g) /P {page} 0 R /F 4 >>"
            )
            .into_bytes(),
        );
    }
    std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

/// A place of its own for the text of each step, clear of the page's word.
fn spot(number: usize) -> Point {
    let (column, row) = (number % 3, number / 3 % 14);
    Point::new(140. + 160. * column as f32, 140. + 30. * row as f32)
}

fn words_of(text: &str) -> String {
    let words = text
        .split_whitespace()
        .filter(|word| word.starts_with("Page-"));
    words.collect::<Vec<_>>().join(" ")
}

fn read(bytes: &[u8]) -> Sheets {
    let file = MupdfEngine.open_bytes(bytes).unwrap();
    let places = file.page_places().unwrap();
    let sheet = |(page, (_, turn)): (usize, (i32, i32))| {
        let text = file.display(page).unwrap().text().unwrap();
        let text = text
            .select_all()
            .map_or(String::new(), |all| text.text(all));
        let mut marks: Vec<_> = (file.annotations(page).unwrap().into_iter())
            .map(|mark| mark.contents)
            .collect();
        marks.sort();
        let answers: Vec<_> = (file.fields(page).unwrap().into_iter())
            .map(|field| field.value)
            .collect();
        Sheet {
            word: words_of(&text),
            turn: turn.rem_euclid(360),
            answer: (!answers.is_empty()).then(|| answers.join(" and ")),
            marks,
        }
    };
    places.into_iter().enumerate().map(sheet).collect()
}

fn read_file(path: &Path) -> Sheets {
    read(&std::fs::read(path).unwrap())
}

/// The file as Poppler and qpdf see it: each page's word, and on it the
/// answer and every grade typed, with none that belongs elsewhere.
fn check_with_other_readers(path: &Path, sheets: &Sheets) {
    qpdf_check(path);
    let out = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .expect("run pdftotext");
    let text = String::from_utf8(out.stdout).unwrap();
    let pages: Vec<_> = text.split_terminator('\x0c').collect();
    assert_eq!(pages.len(), sheets.len(), "pages in Poppler");
    for (page, sheet) in pages.iter().zip(sheets) {
        assert_eq!(words_of(page), sheet.word, "words in Poppler");
        let mut shown: Vec<_> = (page.split_whitespace())
            .filter(|word| word.starts_with("Typed") || word.starts_with("Answer"))
            .collect();
        shown.sort_unstable();
        let mut asked: Vec<_> = (sheet.marks.iter().chain(&sheet.answer))
            .map(String::as_str)
            .filter(|text| text.starts_with("Typed") || text.starts_with("Answer"))
            .collect();
        asked.sort_unstable();
        assert_eq!(shown, asked, "grades in Poppler on {}", sheet.word);
    }
    let mut answers: Vec<_> = (qpdf_fields(path).into_iter())
        .map(|(_, page, value)| (page as usize, value))
        .collect();
    answers.sort();
    let asked: Vec<_> = (sheets.iter().enumerate())
        .filter_map(|(page, sheet)| Some((page + 1, sheet.answer.clone()?)))
        .collect();
    assert_eq!(answers, asked, "answers in qpdf");
}

/// What one student's PDF should be.
struct Paper {
    path: PathBuf,
    original: Vec<u8>,
    doc: DocId,
    now: Sheets,
    /// The grade in the open text box: in the file, not yet in the history.
    typing: Option<(usize, String)>,
    undo: Vec<Sheets>,
    redo: Vec<Sheets>,
    /// Every state this file has been in. The disk never holds another.
    seen: Vec<Sheets>,
}

impl Paper {
    fn change(&mut self, change: impl FnOnce(&mut Sheets)) {
        self.undo.push(self.now.clone());
        self.redo.clear();
        change(&mut self.now);
        self.remember();
    }

    fn whole(&self) -> Sheets {
        let mut sheets = self.now.clone();
        if let Some((page, text)) = &self.typing {
            sheets[*page].mark(text.clone());
        }
        sheets
    }

    fn remember(&mut self) {
        for sheets in [self.now.clone(), self.whole()] {
            if !self.seen.contains(&sheets) {
                self.seen.push(sheets);
            }
        }
    }

    fn typed(&mut self) {
        if let Some((page, text)) = self.typing.take() {
            self.change(|sheets| sheets[page].mark(text));
        }
    }

    fn step_back(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(sheets) = from.pop() {
            to.push(std::mem::replace(&mut self.now, sheets));
            self.remember();
        }
    }
}

struct Hands {
    d: Driver,
    window: window::Id,
    papers: [Paper; 2],
    front: usize,
    handouts: [PathBuf; 3],
    _dir: tempfile::TempDir,
}

impl Hands {
    fn new(pause: u64) -> Self {
        isolate_stores();
        let dir = crate::app::test_folder();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let handouts = [1, 2, 3].map(|n| {
            let path = root.join(format!("Handout {n}.pdf"));
            packet(&path, &[format!("Page-Handout-{n}")]);
            path
        });
        let paths = STUDENTS.map(|student| {
            let path = root.join(student).join("essay.pdf");
            std::fs::create_dir(path.parent().unwrap()).unwrap();
            let words: Vec<_> = (1..=PAGES).map(|n| format!("Page-{student}-{n}")).collect();
            packet(&path, &words);
            path
        });
        let (mut d, window) = Driver::timed(15).with_file(&paths[0]);
        d.pause = Duration::from_millis(pause);
        let doc = d.prev.doc(window);
        let papers = paths.map(|path| {
            let original = std::fs::read(&path).unwrap();
            let now = read(&original);
            Paper {
                path,
                original,
                doc,
                seen: vec![now.clone()],
                now,
                typing: None,
                undo: Vec::new(),
                redo: Vec::new(),
            }
        });
        let mut hands = Self {
            d,
            window,
            papers,
            front: 1,
            handouts,
            _dir: dir,
        };
        hands.open();
        hands
    }

    /// Opens the front student's PDF in a tab of the window.
    fn open(&mut self) {
        let path = self.papers[self.front].path.clone();
        let open = (self.d.prev).open_from(vec![path.clone()], OpenFrom::Strip(self.window));
        self.d.add(open);
        let window = self.window;
        self.wait("the tab to open", |d| {
            (d.pdf(window)).is_some_and(|pdf| pdf.path() == path && pdf.viewer().is_some())
        });
        self.papers[self.front].doc = self.d.prev.doc(window);
    }

    #[track_caller]
    fn wait(&mut self, what: &str, done: impl FnMut(&Driver) -> bool) {
        assert!(self.d.run_until(WAIT, done), "waited in vain for {what}");
    }

    fn paper(&mut self) -> &mut Paper {
        &mut self.papers[self.front]
    }

    fn pdf(d: &Driver, doc: DocId) -> &pdf_window::PdfWindow {
        match &d.prev.tab(doc).unwrap().content {
            Content::Document(document) => document.pdf.as_deref().unwrap(),
            Content::Start(_) => panic!("a PDF tab"),
        }
    }

    fn send(&mut self, message: P) {
        let doc = self.paper().doc;
        self.d.send_pdf(doc, message);
    }

    fn settle(&mut self) {
        let docs = [self.papers[0].doc, self.papers[1].doc];
        self.wait("the edits", |d| {
            docs.iter().all(|&doc| {
                (Self::pdf(d, doc).viewer())
                    .is_some_and(|v| !v.has_edits_in_flight() && !v.page_change_pending())
            })
        });
    }

    fn commit(&mut self) {
        self.send(P::Edit(EditMessage::CommitText));
        self.settle();
        self.paper().typed();
    }

    /// Shows page `n`, counted round, as the page the next command is for.
    fn go(&mut self, n: usize) -> usize {
        let page = n % self.paper().now.len();
        self.send(P::Viewer(PdfMessage::GoTo { page, point: None }));
        let viewer = self.d.viewer(self.window);
        if !viewer.selected_pages.is_empty() {
            self.send(P::ThumbnailPressed(page));
            self.send(P::ThumbnailsReleased);
        }
        let viewer = self.d.viewer(self.window);
        assert_eq!(viewer.target_pages(), [page], "the page gone to");
        page
    }

    fn act(&mut self, step: Step, number: usize) {
        let leaves_typing_open = matches!(
            step,
            Step::SwitchTab
                | Step::TwoPages
                | Step::Turn(_)
                | Step::Delete(_)
                | Step::Blank(_)
                | Step::Insert(_)
                | Step::Save
                | Step::Reopen
        );
        if !leaves_typing_open {
            self.commit();
        }
        match step {
            Step::SwitchTab => {
                self.front = 1 - self.front;
                let doc = self.paper().doc;
                let select = tabs::StripMessage::Select(doc);
                self.d.send(Message::Strip(self.window, select));
                assert_eq!(self.d.prev.doc(self.window), doc);
            }
            Step::TwoPages => {
                let mode = match self.d.viewer(self.window).mode {
                    ViewMode::TwoPages => ViewMode::Continuous,
                    _ => ViewMode::TwoPages,
                };
                self.send(P::ModeSelected(pdf_window::ModeChoice(mode)));
            }
            Step::Note(n) => {
                let page = n % self.paper().now.len();
                let text = format!("Note{number:03}");
                let AgentEdit::Add { annotation, .. } = note(&text) else {
                    unreachable!()
                };
                self.d
                    .edit(self.window, AgentEdit::Add { page, annotation });
                self.paper().change(|sheets| sheets[page].mark(text));
            }
            Step::Type(n) => {
                use iced::widget::text_editor::{Action, Edit};
                let page = self.go(n);
                self.send(P::Edit(EditMessage::CreateContextText {
                    page,
                    point: spot(number),
                    note: false,
                }));
                let text = format!("Typed{number:03}");
                let paste = Edit::Paste(std::sync::Arc::new(text.clone()));
                self.paper().typing = Some((page, text));
                self.paper().remember();
                self.send(P::Edit(EditMessage::TextAction(Action::Edit(paste))));
            }
            Step::PasteText(n) => {
                let page = self.go(n);
                let text = format!("Typed{number:03}");
                let at = Some((page, spot(number)));
                self.send(P::Edit(EditMessage::PasteText(text.clone(), at)));
                self.paper().change(|sheets| sheets[page].mark(text));
            }
            Step::Answer(n) => {
                let page = n % self.paper().now.len();
                let markup = block_on(self.d.viewer(self.window).handle.markup(page));
                let fields = prev_pdf::worker::flatten(markup).unwrap().fields;
                let Some(field) = fields.into_iter().next() else {
                    return;
                };
                let value = format!("Answer{number:03}");
                let answer = AgentEdit::Field {
                    page,
                    field: Box::new(field),
                    value: value.clone(),
                };
                self.d.edit(self.window, answer);
                self.paper()
                    .change(|sheets| sheets[page].answer = Some(value));
            }
            Step::Turn(n) => {
                let page = self.go(n);
                self.paper().typed();
                self.send(P::PageAction(PageAction::RotateRight));
                self.paper()
                    .change(|sheets| sheets[page].turn = (sheets[page].turn + 90) % 360);
            }
            Step::Delete(n) => {
                if self.paper().now.len() == 1 {
                    return;
                }
                let page = self.go(n);
                self.paper().typed();
                self.send(P::PageAction(PageAction::Delete));
                self.paper().change(|sheets| drop(sheets.remove(page)));
            }
            Step::Blank(n) => {
                let page = self.go(n);
                self.paper().typed();
                self.send(P::PageAction(PageAction::InsertBlank));
                self.paper()
                    .change(|sheets| sheets.insert(page + 1, Sheet::default()));
            }
            Step::Insert(n) => {
                let page = self.go(n);
                self.paper().typed();
                let count = self.paper().now.len() + self.handouts.len();
                for handout in self.handouts.clone() {
                    self.send(P::InsertChosen(Ok(vec![handout])));
                }
                let window = self.window;
                self.wait("three handouts", |d| d.viewer(window).page_count() == count);
                self.dropped(page + 1);
            }
            Step::Move(from, gap) => {
                let count = self.paper().now.len();
                let (from, to) = (from % count, gap % (count + 1));
                if to == from || to == from + 1 {
                    return;
                }
                let moving = vec![from];
                self.d
                    .edit(self.window, AgentEdit::MovePages { moving, to });
                self.paper().change(|sheets| {
                    let sheet = sheets.remove(from);
                    sheets.insert(if to > from { to - 1 } else { to }, sheet);
                });
            }
            Step::Undo | Step::Redo => {
                let redo = matches!(step, Step::Redo);
                let key = if redo { Action::Redo } else { Action::Undo };
                let doc = self.paper().doc;
                // Every second time twice, before the first is done.
                for _ in 0..=number % 2 {
                    self.press(doc, key);
                    self.paper().step_back(redo);
                }
            }
            Step::Save => {
                let doc = self.paper().doc;
                self.d.send(Message::Perform(self.window, Action::Save));
                self.wait("Save", |d| d.prev.save_state(doc) == SaveState::Saved);
                let paper = self.paper();
                assert_eq!(read_file(&paper.path), paper.whole(), "the saved file");
            }
            Step::Revert(n) => self.revert(n),
            Step::Reopen => {
                let doc = self.paper().doc;
                let close = tabs::StripMessage::Close(doc);
                self.d.send(Message::Strip(self.window, close));
                self.wait("the tab to close", |d| d.prev.tab(doc).is_none());
                let paper = self.paper();
                paper.typed();
                assert_eq!(read_file(&paper.path), paper.now, "the closed file");
                (paper.undo, paper.redo) = (Vec::new(), Vec::new());
                self.open();
            }
        }
    }

    fn press(&mut self, doc: DocId, key: Action) {
        let task = self.d.prev.shortcut(doc, key);
        self.d.add(task);
    }

    /// The three handouts stand from page `first` on, in the order dropped.
    /// Undo takes back first the one that was read last, whichever it was: so
    /// Undo and Redo tell the order, and each may take one handout and no more.
    fn dropped(&mut self, first: usize) {
        let base = self.paper().now.clone();
        let mut full = base.clone();
        full.splice(
            first..first,
            self.handouts.iter().flat_map(|path| read_file(path)),
        );
        let doc = self.paper().doc;
        let mut states = vec![full.clone()];
        self.settle();
        assert_eq!(self.live(), full, "the handouts");
        for left in (0..self.handouts.len()).rev() {
            self.press(doc, Action::Undo);
            self.settle();
            let (before, after) = (&states[states.len() - 1], self.live());
            let less = |at| {
                let mut sheets = before.clone();
                sheets.remove(at);
                sheets == after
            };
            assert!(
                (first..=first + left).any(less),
                "Undo of a handout: {after:?}"
            );
            states.push(after);
        }
        assert_eq!(states.pop(), Some(base.clone()), "all handouts undone");
        for wanted in states.iter().rev() {
            self.press(doc, Action::Redo);
            self.settle();
            assert_eq!(&self.live(), wanted, "Redo of a handout");
        }
        states.push(base);
        let paper = self.paper();
        paper.redo.clear();
        paper.seen.extend(states.iter().cloned());
        paper.now = states.remove(0);
        paper.undo.extend(states.into_iter().rev());
    }

    fn live(&self) -> Sheets {
        let handle = &self.d.viewer(self.window).handle;
        read(&block_on(handle.print_copy()).unwrap().unwrap())
    }

    /// Puts back version `n`, counted round, if Cove kept one.
    fn revert(&mut self, n: usize) {
        let window = self.window;
        self.d.send(Message::Perform(window, Action::Save));
        let doc = self.paper().doc;
        self.wait("the save before Revert", |d| {
            d.prev.save_state(doc) == SaveState::Saved && d.pdf(window).unwrap().can_revert()
        });
        let ask = self.d.prev.shortcut(doc, Action::RevertTo);
        self.d.add(ask);
        self.wait("the versions", |d| {
            d.pdf(window).unwrap().versions_shown().is_some()
        });
        let versions = self.d.pdf(window).unwrap().versions_shown().unwrap();
        if versions.is_empty() {
            self.send(P::Revert(RevertMessage::Cancel));
            return;
        }
        let version = versions[n % versions.len()].clone();
        let store = VersionStore::default_location().unwrap();
        let path = self.paper().path.clone();
        let kept = read(&store.contents(&path, &version).unwrap());
        assert!(self.paper().seen.contains(&kept), "never his: {kept:?}");
        self.send(P::Revert(RevertMessage::Ask(version)));
        self.send(P::Revert(RevertMessage::Confirm));
        if self.d.pause.as_millis() > 2 {
            // The save after the last edit comes due only now.
            let due = self.d.pdf(window).unwrap().edits();
            self.send(P::AutosaveDue(due));
        }
        self.wait("Revert", |d| {
            let pdf = d.pdf(window).unwrap();
            pdf.versions_shown().is_none()
                && pdf.can_revert()
                && pdf.is_settled()
                && read_file(&path) == kept
        });
        let paper = self.paper();
        (paper.undo, paper.redo) = (Vec::new(), Vec::new());
        paper.now = kept;
    }

    /// What must hold after every step, for both students.
    fn check(&mut self) {
        self.settle();
        for paper in &mut self.papers {
            let pdf = Self::pdf(&self.d, paper.doc);
            let viewer = pdf.viewer().unwrap();
            if viewer.edit.text.is_none() {
                paper.typed();
            }
            let live = block_on(viewer.handle.print_copy()).unwrap().unwrap();
            assert_eq!(read(&live), paper.now, "the open document");
            assert!(self.d.prev.save_state(paper.doc) != SaveState::Failed);
            let labels = viewer.edit.history.labels();
            assert_eq!(
                (labels.undo.is_some(), labels.redo.is_some()),
                (!paper.undo.is_empty(), !paper.redo.is_empty()),
                "Undo and Redo on offer"
            );
            let bytes = std::fs::read(&paper.path).unwrap();
            if paper.seen.len() == 1 {
                assert!(bytes == paper.original, "a file nobody edited was written");
            } else {
                let disk = read(&bytes);
                assert!(paper.seen.contains(&disk), "never his: {disk:?}");
            }
        }
    }

    /// Undo back to the start, Redo to the end, quit, and look at the files.
    fn finish(mut self) {
        for _ in 0..2 {
            self.commit();
            self.check();
            let paper = self.paper();
            let start = paper.undo.first().unwrap_or(&paper.now).clone();
            let end = paper.redo.first().unwrap_or(&paper.now).clone();
            for (step, wanted) in [(Step::Undo, start), (Step::Redo, end)] {
                while match step {
                    Step::Undo => !self.paper().undo.is_empty(),
                    _ => !self.paper().redo.is_empty(),
                } {
                    self.act(step, 0);
                    self.settle();
                }
                assert_eq!(self.paper().now, wanted);
                self.check();
            }
            self.act(Step::SwitchTab, 0);
        }
        self.d.quit_and_wait(self.window, WAIT);
        for paper in &self.papers {
            assert_eq!(read_file(&paper.path), paper.now, "the file after quitting");
            check_with_other_readers(&paper.path, &paper.now);
        }
    }
}

/// What went wrong and at which step, if anything did.
fn grade(steps: &[Step], pause: u64) -> Result<(), String> {
    let at = std::cell::Cell::new(0);
    let run = std::panic::AssertUnwindSafe(|| {
        let mut hands = Hands::new(pause);
        for (number, &step) in steps.iter().enumerate() {
            at.set(number);
            hands.act(step, number);
            hands.check();
        }
        at.set(steps.len());
        hands.finish();
    });
    std::panic::catch_unwind(run).map_err(|panic| {
        let said = panic.downcast_ref::<String>().map(String::as_str);
        let said = said.or_else(|| panic.downcast_ref::<&str>().copied());
        let step = steps.get(at.get());
        let step = step.map_or("the end".to_owned(), |step| format!("{step:?}"));
        format!("at {step}: {}", said.unwrap_or("a panic without words"))
    })
}

/// Takes steps out for a minute, as long as what is left still fails.
fn shortest(mut steps: Vec<Step>, pause: u64, mut said: String) -> (Vec<Step>, String) {
    let started = Instant::now();
    let mut size = steps.len().div_ceil(2);
    while size > 0 {
        let mut from = 0;
        while from < steps.len() && started.elapsed() < Duration::from_secs(60) {
            let mut fewer = steps.clone();
            fewer.drain(from..(from + size).min(steps.len()));
            match grade(&fewer, pause) {
                Err(error) => (steps, said) = (fewer, error),
                Ok(()) => from += size,
            }
        }
        size /= 2;
    }
    (steps, said)
}

fn fail(name: &str, steps: Vec<Step>, pause: u64, said: String) -> ! {
    let (steps, said) = shortest(steps, pause, said);
    panic!("{name}, looking every {pause} ms. Shortest order that fails: {steps:?}\n{said}");
}

/// The last order that failed. The short test begins with it, so that it
/// fails again when it is run again.
const FAILED: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/random-hands-failed.txt");

/// An order as a failure names it: its seed and how many steps it has.
fn order(told: &str) -> (u64, usize) {
    let mut words = told.split_whitespace();
    let seed = words.next().unwrap().trim_start_matches("0x");
    let count = words.next().map_or(40, |count| count.parse().unwrap());
    (u64::from_str_radix(seed, 16).unwrap(), count)
}

/// Cove looks for answers more seldom in some orders, as on a busy Mac. A save
/// then comes due in the middle of whatever else goes on.
fn try_order((seed, count): (u64, usize)) {
    let steps = random_steps(seed, count);
    let pause = 2 + 3 * (seed % 8);
    if let Err(said) = grade(&steps, pause) {
        let order = format!("{seed:#x} {count}");
        std::fs::write(FAILED, &order).unwrap();
        fail(&format!("HANDS_SEED=\"{order}\""), steps, pause, said);
    }
}

fn new_seed() -> u64 {
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
    now.as_secs() << 16
}

/// One fixed order, then new ones for ten seconds.
#[test]
fn grades_stay_on_their_pages_in_any_order_of_work() {
    use Step::*;
    if let Ok(failed) = std::fs::read_to_string(FAILED) {
        try_order(order(&failed));
        std::fs::remove_file(FAILED).unwrap();
    }
    // Typing left open while a page goes, the tab changes or the file closes.
    let known = [
        Type(1),
        Delete(0),
        Type(2),
        SwitchTab,
        Answer(1),
        Insert(0),
        TwoPages,
        Turn(2),
        Undo,
        SwitchTab,
        Type(0),
        Save,
        Move(0, 3),
        Revert(0),
        Type(1),
        Reopen,
    ];
    for pause in [2, 5, 8] {
        if let Err(said) = grade(&known, pause) {
            fail("the fixed order", known.to_vec(), pause, said);
        }
    }
    let end = Instant::now() + Duration::from_secs(10);
    for seed in new_seed().. {
        try_order((seed, 14));
        if Instant::now() > end {
            break;
        }
    }
}

/// New orders for `HANDS_SECONDS` (240), six at once. `HANDS_SEED` tries one.
#[test]
#[ignore = "some minutes of random grading; run by hand"]
fn grades_stay_on_their_pages_for_minutes() {
    let told = |name| std::env::var(name).ok();
    if let Some(told) = told("HANDS_SEED") {
        return try_order(order(&told));
    }
    let seconds = told("HANDS_SECONDS").map_or(240, |text| text.parse().unwrap());
    let end = Instant::now() + Duration::from_secs(seconds);
    let first = new_seed();
    let orders: u64 = std::thread::scope(|scope| {
        let hand = |hand: u64| {
            move || {
                let seeds = (0..).map(|n| first + n * 6 + hand);
                let seeds = seeds.take_while(|_| Instant::now() < end);
                seeds.map(|seed| try_order((seed, 40))).count() as u64
            }
        };
        let hands: Vec<_> = (0..6).map(|n| scope.spawn(hand(n))).collect();
        let done = hands.into_iter().map(|hand| hand.join());
        done.map(|done| done.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .sum()
    });
    eprintln!("{orders} orders of 40 steps");
}
