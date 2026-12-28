//! A page shown or rebuilt by a quick shortcut takes every kind of mark, in
//! the file opened again, although Command was up before it was there.

use super::context_menus::wait_page_text;
use super::first_click::stroke;
use super::tab_drag_out::two_tabs;
use super::*;
use prev::pdf::markup::{Shape, Tool};
use prev::pdf::viewer::editing::EditMessage;
use prev::ui::shortcuts::ToolKey;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::places::Places;

const LEFT_ON: usize = 2;
const GOES_TO: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Words,
    Box,
    Pen,
    Highlight,
    Note,
    Field,
}

const MARKS: [Mark; 6] = [
    Mark::Words,
    Mark::Box,
    Mark::Pen,
    Mark::Highlight,
    Mark::Note,
    Mark::Field,
];

/// Five pages of words, with an empty field near the top of the fourth.
fn five_pages(path: &Path) {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [14 0 R] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 13 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 5 /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] >>".to_vec(),
    ];
    for page in 0..5 {
        let field = if page == GOES_TO {
            "/Annots [14 0 R]"
        } else {
            ""
        };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {field} \
/Resources << /Font << /F1 13 0 R >> >> /Contents {} 0 R >>",
                page + 8
            )
            .into_bytes(),
        );
    }
    for page in 1..=5 {
        let words = format!("BT /F1 40 Tf 60 640 Td (Page {page}) Tj ET");
        objects.push(pdf_fixtures::stream_object("", words.as_bytes()));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.push(
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [300 640 420 664] \
/DA (/Helv 12 Tf 0 g) /P 6 0 R /F 4 >>"
            .to_vec(),
    );
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

fn over_words(app: &mut App) -> iced::Point {
    let (page, _, offset) = app.scroller();
    let viewer = app.viewer();
    (0..page.height as usize * 40)
        .map(|n| Vector::new((n % 200) as f32 * 5., (n / 200) as f32 * 5.))
        .find(|by| viewer.is_over_text(by.x + offset.x, by.y + offset.y))
        .map(|by| page.position() + by)
        .expect("words")
}

fn make(app: &mut App, mark: Mark) {
    let tool = match mark {
        Mark::Words => Some(ToolKey::Text),
        Mark::Box => Some(ToolKey::Draw(Shape::Rectangle)),
        Mark::Pen => Some(ToolKey::Pen),
        Mark::Highlight => Some(ToolKey::Highlight),
        Mark::Note => Some(ToolKey::Note),
        Mark::Field => None,
    };
    if let Some(tool) = tool {
        app.shortcut(Action::Tool(tool));
        finish(app);
    }
    let middle = app.scroller().0.center();
    match mark {
        Mark::Words | Mark::Note => {
            stroke(app, middle, 0.);
            app.settle(vec![typed("A")]);
            app.send_pdf(P::Edit(EditMessage::CommitText));
        }
        Mark::Box | Mark::Pen => stroke(app, middle, 60.),
        Mark::Highlight => {
            wait_page_text(app, GOES_TO);
            let words = over_words(app);
            stroke(app, words, 60.);
        }
        Mark::Field => {
            let field = app.viewer().markup.get(&GOES_TO).map(|m| m.fields[0].rect);
            let field = field.expect("the page was never read");
            let (x, y) = ((field.x0 + field.x1) / 2., (field.y0 + field.y1) / 2.);
            let at = page_point(app, GOES_TO, x, y);
            stroke(app, at, 0.);
            app.settle(vec![typed("A")]);
            app.send_pdf(P::Edit(EditMessage::CommitField));
        }
    }
    finish(app);
}

fn is_in_file(app: &mut App, mark: Mark) -> bool {
    let saved = app.saved_and_reopened();
    let file = MupdfEngine.open(saved.pdf().path()).unwrap();
    if mark == Mark::Field {
        let fields = file.fields(GOES_TO).unwrap();
        return fields.iter().any(|field| field.value == "A");
    }
    let marks = file.annotations(GOES_TO).unwrap();
    marks.iter().any(|mark| mark.kind.is_editable())
}

/// Does `act` as a shortcut with Command. `quick`: the page hears Command let
/// go before the app hears of any key, as when all come in one batch.
fn with_command(app: &mut App, quick: bool, act: impl FnOnce(&mut App)) {
    let keys = |held| Event::Keyboard(keyboard::Event::ModifiersChanged(held));
    let none = Modifiers::empty();
    app.settle(vec![keys(Modifiers::COMMAND)]);
    if quick {
        app.settle(vec![keys(none)]);
    }
    app.send(Message::Modifiers(app.id, Modifiers::COMMAND));
    act(app);
    if !quick {
        app.settle(vec![keys(none)]);
    }
    app.send(Message::Modifiers(app.id, none));
    finish(app);
}

fn command_digit(app: &mut App, doc: DocId, quick: bool) {
    with_command(app, quick, |app| {
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    });
    assert_eq!(app.doc(), doc);
}

fn is_split(app: &App) -> bool {
    let window = app.window();
    let own = app.prev.menu_state().split_active.is_some();
    window.choosing().is_some() || window.pair().is_some() || own
}

fn open_all(app: &mut App, paths: &[PathBuf]) -> Vec<DocId> {
    app.deliver(vec![Message::External(External::OpenPaths(paths.to_vec()))]);
    finish(app);
    let tab = |path: &PathBuf| app.prev.tab_showing(path).unwrap();
    paths.iter().map(tab).collect()
}

#[test]
fn pdfs_opened_together_take_marks_after_a_quick_command_digit() {
    load_ui_fonts();
    let mut wrong = vec![];
    for quick in [false, true] {
        let mut app = two_tabs(1100.);
        app.prev.places = Places::new(Some(app._dir.path().join("places.toml")));
        let mut paths = vec![app._dir.path().join("Front.pdf")];
        paths.extend(MARKS.map(|mark| app._dir.path().join(format!("{mark:?}.pdf"))));
        for path in &paths {
            five_pages(path);
        }
        for doc in open_all(&mut app, &paths) {
            app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
            finish(&mut app);
            app.tell_pdf(PdfMessage::GoTo {
                page: LEFT_ON,
                point: None,
            });
            finish(&mut app);
            app.send(Message::Strip(app.id, tabs::StripMessage::Close(doc)));
            finish(&mut app);
        }
        let docs = open_all(&mut app, &paths);
        assert_eq!(app.doc(), docs[0]);
        for (&doc, mark) in docs[1..].iter().zip(MARKS) {
            command_digit(&mut app, doc, quick);
            assert_eq!(app.place().0, LEFT_ON);
            app.enter_page_number(GOES_TO + 1);
            finish(&mut app);
            make(&mut app, mark);
            if !is_in_file(&mut app, mark) {
                wrong.push(format!("{mark:?}, quick {quick}"));
            }
        }
    }
    assert!(wrong.is_empty(), "not in the file: {wrong:?}");
}

#[test]
fn a_page_first_shown_by_a_quick_command_digit_has_no_hand() {
    load_ui_fonts();
    let mut wrong = vec![];
    for ext in prev_test_kit::EVERY_READER {
        let mut app = continuity::tall_reader(ext);
        app.prev.settings.open_in_tabs = true;
        let Content::Document(document) = &app.window().active_tab().content else {
            panic!("no document")
        };
        let original = document.path.clone();
        let front = app._dir.path().join("Front.pdf");
        five_pages(&front);
        let copy = app._dir.path().join(format!("Behind.{ext}"));
        std::fs::copy(&original, &copy).unwrap();
        let docs = open_all(&mut app, &[front, copy]);
        assert_eq!(app.doc(), docs[0], "{ext}");
        command_digit(&mut app, docs[1], true);
        let middle = app.scroller().0.center();
        move_pointer(&mut app, middle);
        if reading_cursor(&mut app) == mouse::Interaction::Grab {
            wrong.push(ext);
        }
    }
    assert!(wrong.is_empty(), "the hand stays in {wrong:?}");
}

#[test]
fn a_page_split_or_joined_by_a_quick_command_takes_marks() {
    load_ui_fonts();
    let mut wrong = vec![];
    for action in [Action::ToggleSplitView, Action::CompareTabs] {
        for closes in [false, true] {
            for mark in [Mark::Words, Mark::Box, Mark::Field] {
                let mut app = two_tabs(1500.);
                let paths = ["Behind.pdf", "Front.pdf"].map(|name| app._dir.path().join(name));
                paths.iter().for_each(|path| five_pages(path));
                let front = open_all(&mut app, &paths)[1];
                command_digit(&mut app, front, false);
                if closes && action == Action::CompareTabs {
                    app.shortcut(action);
                } else if closes {
                    show_again(&mut app);
                }
                finish(&mut app);
                assert_eq!(is_split(&app), closes);
                with_command(&mut app, true, |app| app.shortcut(action));
                assert_eq!((is_split(&app), app.doc()), (!closes, front));
                app.enter_page_number(GOES_TO + 1);
                finish(&mut app);
                make(&mut app, mark);
                assert_eq!(app.doc(), front);
                if !is_in_file(&mut app, mark) {
                    wrong.push(format!("{action:?}, closes {closes}: {mark:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "not in the file: {wrong:?}");
}

#[test]
fn a_note_split_or_joined_by_a_quick_command_gives_its_words() {
    load_ui_fonts();
    let mut app = continuity::tall_reader("md");
    let mut wrong = vec![];
    for closes in [false, true] {
        if closes {
            app.shortcut(Action::ToggleSplitView);
            show_again(&mut app);
            finish(&mut app);
        }
        assert_eq!(is_split(&app), closes);
        with_command(&mut app, true, |app| app.shortcut(Action::ToggleSplitView));
        assert_eq!(is_split(&app), !closes);
        let words = Vector::new(if closes { 100. } else { 60. }, 100.);
        let page = app.scroller().0;
        stroke(&mut app, page.position() + words, 60.);
        let doc = app.doc();
        if !app.prev.markdown_mut(doc).unwrap().has_selection() {
            wrong.push(closes);
        }
    }
    assert!(wrong.is_empty(), "no words, closing {wrong:?}");
}

#[test]
fn a_page_in_and_out_of_full_screen_with_command_let_go_takes_marks() {
    load_ui_fonts();
    let mut wrong = vec![];
    for full in [true, false] {
        for mark in [Mark::Words, Mark::Box, Mark::Field] {
            let mut app = App::open_with("Grades.pdf", five_pages, held);
            let frame = |app: &mut App, full| {
                let bar = if full { 0. } else { TITLE_BAR };
                app.frame(bar, Size::new(1100., 760.), full);
            };
            frame(&mut app, !full);
            finish(&mut app);
            with_command(&mut app, true, |app| frame(app, full));
            app.enter_page_number(GOES_TO + 1);
            finish(&mut app);
            make(&mut app, mark);
            if !is_in_file(&mut app, mark) {
                wrong.push(format!("full screen {full}: {mark:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "not in the file: {wrong:?}");
}

#[test]
fn a_tab_back_after_its_save_failed_at_command_w_takes_a_grade() {
    load_ui_fonts();
    let mut app = App::open_with("Grades.pdf", five_pages, held);
    let doc = app.doc();
    app.frame(TITLE_BAR, Size::new(1100., 760.), false);
    app.enter_page_number(GOES_TO + 1);
    finish(&mut app);
    let locked = prev_test_kit::save::ReadOnlyFolder::lock_dir(app._dir.path());
    make(&mut app, Mark::Box);
    app.shortcut(Action::Save);
    finish(&mut app);
    assert_eq!(app.prev.save_state(doc), prev::saving::SaveState::Failed);
    app.send(Message::Modifiers(app.id, Modifiers::COMMAND));
    app.deliver(vec![Message::WindowClosed(app.id)]);
    drop(locked);
    app.id = app.prev.locate(doc).expect("the tab is back").0;
    app.cache = None;
    app.frame(TITLE_BAR, Size::new(1100., 760.), false);
    app.send_pdf(P::Unsaved(pdf_window::UnsavedChoice::Cancel));
    app.enter_page_number(GOES_TO + 1);
    finish(&mut app);
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Select)));
    make(&mut app, Mark::Field);
    let copy = app._dir.path().join("Copy.pdf");
    let target = pdf_window::ExportMessage::Target(Ok(Some(copy.clone())));
    app.send_pdf(P::Unsaved(pdf_window::UnsavedChoice::Export));
    app.send_pdf(P::Export(target));
    prev_test_kit::reading::wait_for(&mut app, |_| copy.is_file());
    let file = MupdfEngine.open(&copy).unwrap();
    let mut marks = (0..5).flat_map(|page| file.annotations(page).unwrap());
    assert!(marks.any(|mark| mark.kind.is_editable()), "no box");
    let fields = file.fields(GOES_TO).unwrap();
    assert!(fields.iter().any(|field| field.value == "A"), "no grade");
}
