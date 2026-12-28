use super::*;
use paired_pdfs::{add_with, viewer};
use prev::pdf::{
    markup::{QuickStamp, Shape, Tool},
    viewer::editing::EditMessage,
};
use prev::ui::shortcuts::ToolKey;
use prev_pdf::annotation::TextMarkup;
use prev_pdf::{engine::Engine, mupdf_engine::MupdfEngine};

mod every_thing;

const LINE: &str = "Sample lesson words to copy";
const BESIDE_LINE: (f32, f32) = (92., 46.);
const PAST_LINE: (f32, f32) = (330., 46.);
const LINK: (f32, f32) = (110., 78.);
const MARK: (f32, f32) = (130., 117.);
const FIELD: (f32, f32) = (250., 117.);
const BUTTON: (f32, f32) = (390., 117.);

fn sheet(path: &Path) {
    let page = |annots, contents| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 7 0 R >> >> /Contents {contents} 0 R {annots} >>"
        )
    };
    let stream = |text: &str| format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        page("/Annots [8 0 R 9 0 R 10 0 R 11 0 R]", 5),
        page("", 6),
        stream(&format!("BT /F1 18 Tf 100 740 Td ({LINE}) Tj 0 -32 Td (Linked line of words) Tj ET")),
        stream("BT /F1 18 Tf 100 740 Td (Second page) Tj ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Annot /Subtype /Link /Rect [100 704 280 724] /Border [0 0 0] /Dest [4 0 R /Fit] >>".into(),
        "<< /Type /Annot /Subtype /Highlight /Rect [100 660 160 690] /QuadPoints [100 690 160 690 100 660 160 660] /C [1 1 0] /NM (mark) /P 3 0 R /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [200 660 300 690] /DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (go) /Rect [340 660 440 690] /P 3 0 R /F 4 >>".into(),
    ]
    .map(String::into_bytes);
    std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

struct Split {
    app: App,
    front: DocId,
    beside: DocId,
}

impl Split {
    fn new(app: App, sheet_beside: bool) -> Self {
        Self::with(app, sheet_beside, sheet)
    }

    fn with(mut app: App, sheet_beside: bool, sheet: fn(&Path)) -> Self {
        app.frame(TITLE_BAR, Size::new(1240., 900.), false);
        finish(&mut app);
        let first = app.doc();
        let sheet = add_with(&mut app, "Sheet.pdf", sheet);
        app.shortcut(Action::ToggleSplitView);
        let ticket = app.window().choosing().unwrap().ticket;
        app.send(Message::Choose(ticket, paired::Choice::Tab(first)));
        finish(&mut app);
        let (front, beside) = if sheet_beside {
            (first, sheet)
        } else {
            (sheet, first)
        };
        let mut split = Self { app, front, beside };
        split.back_to_front();
        split
    }

    fn papers() -> Self {
        Self::new(pdf_fixture_with(1240., "Other.pdf", sheet), true)
    }

    fn back_to_front(&mut self) {
        let select = tabs::StripMessage::Select(self.front);
        self.app.send(Message::Strip(self.app.id, select));
        finish(&mut self.app);
        assert_eq!(self.app.doc(), self.front);
    }

    fn pane(&mut self, doc: DocId) -> Rectangle {
        let own = self.app.prev.menu_state().reading.pane;
        let pane = if doc == self.app.doc() {
            own
        } else {
            own.other()
        };
        panes(&mut self.app)[pane as usize].0
    }

    fn on(&mut self, doc: DocId, (x, y): (f32, f32)) -> iced::Point {
        let pane = self.pane(doc);
        let offset = (self.app.scrollers().into_iter())
            .find(|(at, _, _)| *at == pane)
            .unwrap()
            .2;
        let (x, y) = viewer(&self.app, doc)
            .layout
            .to_document(0, Point::new(x, y))
            .unwrap();
        let at = iced::Point::new(pane.x + x - offset.x, pane.y + y - offset.y);
        assert!(pane.contains(at), "{at:?} outside {pane:?}");
        at
    }

    fn press(&mut self, at: iced::Point) {
        point(&mut self.app, at);
        self.app
            .mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    }

    fn release(&mut self) {
        self.app
            .mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        finish(&mut self.app);
    }

    fn drag(&mut self, from: iced::Point, to: iced::Point) {
        self.press(from);
        point(&mut self.app, from + (to - from) * 0.5);
        point(&mut self.app, to);
        self.release();
    }

    fn across_line(&mut self) -> (iced::Point, iced::Point) {
        let beside = self.beside;
        if !self.has_words() {
            let middle = self.pane(beside).center();
            return (middle, middle + Vector::new(60., 0.));
        }
        if self.app.prev.markdown_mut(beside).is_none() {
            return (self.on(beside, BESIDE_LINE), self.on(beside, PAST_LINE));
        }
        let pane = self.pane(beside);
        let from = second_line(&reading_image(&mut self.app, false), pane);
        (from, from + Vector::new(150., 0.))
    }

    fn has_words(&mut self) -> bool {
        self.app.prev.images_mut(self.beside).is_none()
    }

    fn is_pdf(&mut self) -> bool {
        self.app.prev.pdf_mut(self.beside).is_some()
    }

    fn selected(&mut self, doc: DocId) -> Option<String> {
        if self.app.prev.images_mut(doc).is_some() {
            return None;
        }
        if let Some(md) = self.app.prev.markdown_mut(doc) {
            return md.selected_text().map(str::to_owned);
        }
        viewer(&self.app, doc).selected_text()
    }

    fn untouched(&self) -> bool {
        let sheet = viewer(&self.app, self.beside);
        sheet.edits_sent() == 0
            && sheet.current == 0
            && sheet.selection().is_none()
            && !sheet.is_dragging_selection()
            && sheet.edit.text.is_none()
            && sheet.edit.field.is_none()
            && sheet.edit.selected.is_none()
            && sheet.markup[&0].annotations.len() == 1
    }
}

fn second_line(page: &::image::RgbaImage, pane: Rectangle) -> iced::Point {
    let doubled = |at: f32| (at * 2.) as u32;
    let columns = doubled(pane.x + 20.)..doubled(pane.x + pane.width - 20.);
    let rows = doubled(pane.y + 8.)..doubled(pane.y + pane.height - 8.);
    let blank = page.get_pixel(columns.start, rows.start).0;
    let inked = |x, y| pixel_diff(page.get_pixel(x, y).0, blank) >= 25;
    let lines: Vec<u32> = rows
        .filter(|&y| columns.clone().any(|x| inked(x, y)))
        .collect();
    let after_heading = lines
        .windows(2)
        .position(|two| two[1] > two[0] + 8)
        .unwrap()
        + 1;
    let y = lines[after_heading] + 10;
    let x = columns.clone().find(|&x| inked(x, y)).unwrap();
    iced::Point::new(x as f32 / 2. + 2., y as f32 / 2.)
}

fn every_pair(mut check: impl FnMut(&mut Split, &str)) {
    for (name, app, sheet_beside) in [
        (
            "two PDFs",
            pdf_fixture_with(1240., "Other.pdf", sheet),
            true,
        ),
        ("PDF beside Markdown", markdown_app(1240.), true),
        ("Markdown beside PDF", markdown_app(1240.), false),
        ("Photo beside PDF", photo_app(1240.), false),
        ("SVG beside PDF", svg_app(1240.), false),
    ] {
        let mut split = Split::new(app, sheet_beside);
        for orientation in [Vertical, Horizontal] {
            for side in ["first", "second"] {
                if split.app.prev.menu_state().split_active != Some(orientation) {
                    split.app.shortcut(Action::SplitOrientation(orientation));
                }
                split.app.shortcut(Action::SwapSides);
                finish(&mut split.app);
                check(&mut split, &format!("{name} {orientation:?} {side}"));
                split.back_to_front();
            }
        }
    }
}

#[test]
fn first_text_drag_beside_selects_and_brings_the_page_into_use() {
    every_pair(|split, name| {
        let (from, to) = split.across_line();
        split.press(from);
        point(&mut split.app, to);
        let stays = split.app.doc() == split.front;
        assert_eq!(stays, split.has_words(), "{name}: page in use mid-drag");
        split.release();
        assert_eq!(split.app.doc(), split.beside, "{name}");
        let words = split.selected(split.beside).unwrap_or_default();
        let enough = words.len() >= 10;
        assert_eq!(enough, split.has_words(), "{name}: selected {words:?}");
        if split.is_pdf() {
            assert_eq!(words, LINE, "{name}");
            assert!(viewer(&split.app, split.beside).edits_sent() == 0);
        }
    });
}

#[test]
fn first_text_drag_in_one_batch_selects_and_lets_go() {
    every_pair(|split, name| {
        let (from, to) = split.across_line();
        point(&mut split.app, from);
        let app = &mut split.app;
        let mut sent = app.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))]);
        app.pointer = mouse::Cursor::Available(to);
        sent.extend(app.pass(&[
            Event::Mouse(mouse::Event::CursorMoved { position: to }),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]));
        app.deliver(sent);
        finish(app);
        assert_eq!(app.doc(), split.beside, "{name}");
        let words = split.selected(split.beside);
        assert_eq!(words.is_some(), split.has_words(), "{name}");
        if split.is_pdf() {
            assert!(!viewer(&split.app, split.beside).is_dragging_selection());
        }
        point(&mut split.app, from);
        assert_eq!(split.selected(split.beside), words, "{name}: still held");
    });
}

#[test]
fn plain_click_beside_brings_the_page_into_use_and_selects_nothing() {
    every_pair(|split, name| {
        let at = split.across_line().1;
        split.press(at);
        split.release();
        assert_eq!(split.app.doc(), split.beside, "{name}");
        assert_eq!(split.selected(split.beside), None, "{name}");
    });
}

#[test]
fn losing_the_window_ends_a_drag_beside_and_keeps_its_words() {
    let mut split = Split::papers();
    let (from, to) = split.across_line();
    split.press(from);
    point(&mut split.app, to);
    split
        .app
        .settle(vec![Event::Window(window::Event::Unfocused)]);
    assert_eq!(split.app.doc(), split.beside);
    assert!(!viewer(&split.app, split.beside).is_dragging_selection());
    assert_eq!(split.selected(split.beside).as_deref(), Some(LINE));
}

#[test]
fn first_press_with_a_tool_or_on_an_object_only_brings_the_page_into_use() {
    let mut split = Split::papers();
    let doc = split.beside;
    let to = split.on(doc, PAST_LINE);
    for (name, from) in [("mark", MARK), ("button", BUTTON), ("link", LINK)] {
        let from = split.on(doc, from);
        for drags in [false, true] {
            if name == "link" && drags {
                continue;
            }
            split.drag(from, if drags { to } else { from });
            assert_eq!(split.app.doc(), doc, "{name}");
            assert!(split.untouched(), "{name} drags={drags}");
            split.back_to_front();
        }
    }
    let from = split.on(doc, BESIDE_LINE);
    for tool in [
        Tool::Draw,
        Tool::Highlight(TextMarkup::Highlight),
        Tool::Eraser,
        Tool::Shape(Shape::Rectangle),
        Tool::Stamp(QuickStamp::Check),
        Tool::TextBox,
        Tool::Note,
        Tool::Redact,
    ] {
        let field = split.on(doc, FIELD);
        for from in [from, field] {
            let set = P::Edit(EditMessage::SetTool(tool));
            split.app.send(Message::Pdf(doc, set));
            finish(&mut split.app);
            split.drag(from, to);
            assert_eq!(split.app.doc(), doc, "{tool:?}");
            assert!(split.untouched(), "{tool:?}");
            split.back_to_front();
        }
    }
}

#[test]
fn link_beside_can_be_dragged_over_and_peeked_at_but_not_followed() {
    let mut split = Split::papers();
    let doc = split.beside;
    let [from, to] = [LINK, (330., LINK.1)].map(|at| split.on(doc, at));
    split.drag(from, to);
    assert_eq!(split.app.doc(), doc);
    assert!(split.selected(doc).unwrap().contains("line of words"));
    assert_eq!(viewer(&split.app, doc).current, 0);
    split.back_to_front();
    split.press(from);
    let harder = mouse::Button::Other(winit::platform::force_click::BUTTON);
    split.app.mouse(mouse::Event::ButtonPressed(harder));
    split.release();
    let sheet = viewer(&split.app, doc);
    assert_eq!(split.app.doc(), doc);
    assert!(sheet.peek.is_some() && !sheet.is_dragging_selection());
    assert_eq!((sheet.current, sheet.edits_sent()), (0, 0));
}

#[test]
fn text_drag_let_go_over_the_page_beside_keeps_its_own_page_in_use() {
    let mut split = Split::papers();
    let from = split.on(split.front, (200., 46.));
    let to = split.on(split.beside, PAST_LINE);
    split.drag(from, to);
    assert_eq!(split.app.doc(), split.front);
    assert!(split.selected(split.front).is_some());
    assert!(split.untouched());
}

#[test]
fn text_drag_beside_keeps_a_typed_grade_in_its_own_file() {
    let mut split = Split::papers();
    let [front, beside] = [split.front, split.beside];
    let paths = [front, beside].map(|doc| split.app.prev.pdf_mut(doc).unwrap().path().to_owned());
    let before = std::fs::read(&paths[1]).unwrap();
    let field = split.on(front, FIELD);
    split.press(field);
    split.release();
    let typed = EditMessage::FieldInput("93".into());
    split.app.send_pdf(P::Edit(typed));
    let (from, to) = split.across_line();
    split.drag(from, to);
    assert_eq!(split.app.doc(), beside);
    assert_eq!(split.selected(beside).as_deref(), Some(LINE));
    for doc in [beside, front] {
        assert_eq!(split.app.doc(), doc);
        let close = split.app.prev.shortcut(doc, Action::CloseWindow);
        split.app.absorb(close);
        let started = std::time::Instant::now();
        let closed = |app: &App| {
            app.prev.tab(doc).is_none()
                || (doc == front && app.prev.save_state(doc) == SaveState::Saved)
        };
        while !closed(&split.app) {
            assert!(started.elapsed().as_secs() < 60, "{doc:?} never closed");
            pump(&mut split.app);
        }
    }
    let grade = |path: &Path| {
        let fields = MupdfEngine.open(path).unwrap().fields(0).unwrap();
        fields
            .into_iter()
            .find(|f| f.name == "grade")
            .unwrap()
            .value
    };
    assert_eq!(
        (grade(&paths[0]).as_str(), grade(&paths[1]).as_str()),
        ("93", "")
    );
    assert_eq!(std::fs::read(&paths[1]).unwrap(), before);
}

#[test]
fn a_tab_left_with_ctrl_held_has_no_hand_when_it_comes_beside() {
    let mut app = pdf_fixture_with(1240., "Other.pdf", sheet);
    let front = app.doc();
    let beside = add_with(&mut app, "Sheet.pdf", sheet);
    let middle = app.scroller().0.center();
    point(&mut app, middle);
    hand_release::keys(&mut app, Modifiers::COMMAND);
    app.shortcut(Action::PreviousTab);
    finish(&mut app);
    hand_release::keys(&mut app, Modifiers::empty());
    assert_eq!(app.doc(), front);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Tab(beside)));
    finish(&mut app);
    assert_eq!(app.doc(), front);
    let mut split = Split { app, front, beside };
    let (from, to) = split.across_line();
    point(&mut split.app, from);
    assert_ne!(reading_cursor(&mut split.app), mouse::Interaction::Grab);
    split.drag(from, to);
    assert_eq!(split.app.doc(), beside);
    assert_eq!(split.selected(beside).as_deref(), Some(LINE));
}

#[test]
fn a_tab_moved_with_ctrl_held_starts_without_it_in_its_new_window() {
    let mut app = pdf_fixture_with(1240., "Other.pdf", sheet);
    let moved = add_with(&mut app, "Sheet.pdf", sheet);
    hand_release::keys(&mut app, Modifiers::COMMAND);
    assert!(viewer(&app, moved).command());
    let new = crate::app::tab_move::Destination::NewWindow(None);
    let _ = app.prev.move_tab(moved, new);
    assert!(!viewer(&app, moved).command());
}

#[test]
fn command_let_go_of_over_another_tab_leaves_no_hand_beside() {
    let mut wrong = vec![];
    for ext in prev_test_kit::EVERY_READER {
        let mut app = continuity::tall_reader(ext);
        app.frame(TITLE_BAR, Size::new(1240., 700.), false);
        let beside = app.doc();
        if ext != "md" {
            app.shortcut(Action::Tool(ToolKey::Pen));
        }
        let front = paired_pdfs::add(&mut app, "Front.pdf", &[(612, 792)]);
        app.shortcut(Action::PreviousTab);
        finish(&mut app);
        let middle = app.scroller().0.center();
        point(&mut app, middle);
        hand_release::keys(&mut app, Modifiers::COMMAND);
        assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab, "{ext}");
        app.shortcut(Action::NextTab);
        finish(&mut app);
        hand_release::keys(&mut app, Modifiers::empty());
        app.shortcut(Action::ToggleSplitView);
        let ticket = app.window().choosing().unwrap().ticket;
        app.send(Message::Choose(ticket, paired::Choice::Tab(beside)));
        finish(&mut app);
        let mut split = Split { app, front, beside };
        let at = split.pane(beside).center();
        point(&mut split.app, at);
        if reading_cursor(&mut split.app) == mouse::Interaction::Grab {
            wrong.push(ext);
        }
    }
    assert!(wrong.is_empty(), "the hand stays in {wrong:?}");
}

#[test]
fn a_tab_moved_with_shift_held_draws_no_square_in_its_new_window() {
    let mut app = pdf_fixture_with(1240., "Other.pdf", sheet);
    let moved = add_with(&mut app, "Sheet.pdf", sheet);
    app.shortcut(Action::Tool(ToolKey::Draw(Shape::Rectangle)));
    finish(&mut app);
    hand_release::keys(&mut app, Modifiers::SHIFT);
    let new = crate::app::tab_move::Destination::NewWindow(None);
    let _ = app.prev.move_tab(moved, new);
    app.id = app.prev.locate(moved).unwrap().0;
    app.settle(vec![]);
    finish(&mut app);
    let at = app.scroller().0.center();
    point(&mut app, at);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    point(&mut app, at + Vector::new(80., 30.));
    let drawn = viewer(&app, moved).preview().unwrap().1.rect;
    let (width, height) = (drawn.x1 - drawn.x0, drawn.y1 - drawn.y0);
    assert!(width > 2. * height, "{width} by {height}");
}

#[test]
fn command_let_go_of_behind_settings_leaves_no_hand_on_either_page() {
    each_page(|app, _, _| {
        let cursor = |a: &mut App| reading_cursor(a) == mouse::Interaction::Grab;
        hand_release::keys(app, Modifiers::COMMAND);
        if !cursor(app) {
            return Err("Command shows no hand".into());
        }
        app.shortcut(Action::Settings);
        hand_release::keys(app, Modifiers::empty());
        dispatch_real_escape(app);
        finish(app);
        if cursor(app) {
            return Err("the hand stays".into());
        }
        Ok(())
    });
}

const FIRST: (f32, f32) = (200., 140.);
const SECOND: (f32, f32) = (200., 180.);
const TICK: (f32, f32) = (110., 260.);
const LEVEL: (f32, f32) = (200., 300.);
const EMPTY: (f32, f32) = (450., 400.);
const MARK_OVER_FIRST: (f32, f32) = (130., 131.);

/// A page of filled fields under a highlight.
fn answers(path: &Path) {
    let field = |name: &str, top: u32, right: u32, extra: &str| {
        format!(
            "<< /Type /Annot /Subtype /Widget /T ({name}) /Rect [100 {} {right} {}] /DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 {extra} >>",
            792 - top - 24,
            792 - top
        )
    };
    let look =
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R 8 0 R 9 0 R 10 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> >> >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R 10 0 R] >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Annot /Subtype /Highlight /Rect [100 660 160 690] /QuadPoints [100 690 160 690 100 660 160 660] /C [1 1 0] /NM (mark) /P 3 0 R /F 4 >>".into(),
        field("first", 130, 300, "/FT /Tx /V (71)"),
        field("second", 170, 300, "/FT /Tx /V (72)"),
        field("third", 210, 300, "/FT /Tx /V (73)"),
        field("tick", 250, 124, "/FT /Btn /V /Off /AS /Off /AP << /N << /Yes 11 0 R /Off 11 0 R >> >>"),
        field("level", 290, 300, "/FT /Ch /Ff 131072 /Opt [(Low) (High)] /V (Low)"),
        look.into(),
    ]
    .map(String::into_bytes);
    std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

/// One key as the window gets it: to whatever has the keyboard, else to Cove.
fn strike(app: &mut App, key: keyboard::Key, repeat: bool) {
    let text = match &key {
        keyboard::Key::Character(text) => Some(text.clone()),
        _ => None,
    };
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text,
        repeat,
    });
    app.settle(vec![]);
    let mut messages = Vec::new();
    let (_, statuses) = app.probe(|probe| probe.update(&[event], &mut messages));
    if statuses == [iced::event::Status::Ignored] {
        messages.push(Message::Key(app.id, key, Modifiers::empty()));
    }
    app.deliver(messages);
    finish(app);
}

fn write(app: &mut App, words: &str) {
    for letter in words.chars() {
        strike(app, letter_key(letter), false);
    }
}

fn letter_key(letter: char) -> keyboard::Key {
    keyboard::Key::Character(letter.to_string().into())
}

fn press_named(app: &mut App, key: keyboard::key::Named) {
    strike(app, keyboard::Key::Named(key), false);
}

impl Split {
    fn click(&mut self, doc: DocId, at: (f32, f32)) {
        let at = self.on(doc, at);
        self.press(at);
        self.release();
        assert_eq!(self.app.doc(), doc);
    }

    /// Waits until the document is written, and says where.
    fn save(&mut self, doc: DocId) -> Option<PathBuf> {
        let task = self.app.prev.settle_leaving(doc);
        self.app.absorb(task);
        let save = self.app.prev.start_saving(doc);
        self.app.absorb(save);
        let started = std::time::Instant::now();
        while self.app.prev.save_state(doc) != SaveState::Saved {
            assert!(started.elapsed().as_secs() < 60, "{doc:?} never saved");
            pump(&mut self.app);
        }
        Some(self.app.prev.pdf_mut(doc)?.path().to_owned())
    }

    /// Both documents, read anew from their files.
    fn saved(&mut self) -> [Option<String>; 2] {
        [self.front, self.beside].map(|doc| {
            let path = self.save(doc)?;
            let file = MupdfEngine.open(&path).unwrap();
            let mut all: Vec<_> = (file.fields(0).unwrap().into_iter())
                .map(|field| format!("{}={}", field.name, field.value))
                .collect();
            all.sort();
            let marks = file.annotations(0).unwrap().len();
            Some(format!("{} marks={marks}", all.join(" ")))
        })
    }
}

const FILLED: &str = "first=71 level=Low second=72 third=73 tick=Off marks=1";

fn beside_answers() -> Vec<(&'static str, Split)> {
    load_ui_fonts();
    [
        ("PDF", pdf_fixture_with(1240., "Other.pdf", answers)),
        ("Markdown", markdown_app(1240.)),
        ("Photo", photo_app(1240.)),
        ("SVG", svg_app(1240.)),
    ]
    .map(|(name, app)| (name, Split::with(app, true, answers)))
    .into()
}

#[test]
fn first_click_on_a_field_beside_opens_it_and_the_next_keys_go_there() {
    for (name, mut split) in beside_answers() {
        let beside = split.beside;
        split.click(beside, SECOND);
        write(&mut split.app, "88");
        press_named(&mut split.app, keyboard::key::Named::Tab);
        write(&mut split.app, "90");
        let [front, answers] = split.saved();
        assert!(front.is_none_or(|front| front == FILLED), "{name}");
        assert_eq!(
            answers.unwrap(),
            "first=71 level=Low second=88 third=90 tick=Off marks=1",
            "{name}"
        );
    }
}

/// What a click there leaves chosen must be chosen in that same visit.
#[test]
fn keys_after_a_first_click_beside_act_on_nothing_chosen_before() {
    use keyboard::key::Named::{ArrowDown, Backspace, Delete, Enter, Space, Tab};
    for (name, mut split) in beside_answers() {
        let (front, beside) = (split.front, split.beside);
        for (place, at) in [("empty page", EMPTY), ("mark", MARK), ("tick box", TICK)] {
            split.click(beside, EMPTY);
            split.click(beside, SECOND);
            press_named(&mut split.app, keyboard::key::Named::Escape);
            split.click(beside, MARK);
            assert!(viewer(&split.app, beside).edit.selected.is_some());
            split.back_to_front();
            split.click(beside, at);
            write(&mut split.app, "88");
            for key in [Tab, Backspace, Delete, Enter, Space, ArrowDown] {
                press_named(&mut split.app, key);
            }
            write(&mut split.app, "90");
            press_named(&mut split.app, Backspace);
            assert_eq!(split.app.doc(), beside);
            assert_eq!(split.saved()[1].as_deref(), Some(FILLED), "{name}, {place}");
            split.back_to_front();
        }
        // From the next click on, everything works as on any page.
        split.click(beside, EMPTY);
        split.click(beside, TICK);
        split.click(beside, FIRST);
        write(&mut split.app, "5");
        press_named(&mut split.app, Tab);
        write(&mut split.app, "6");
        let read = split.saved();
        assert_eq!(
            read[1].as_deref(),
            Some("first=5 level=Low second=6 third=73 tick=Yes marks=1"),
            "{name}"
        );
        assert!(read[0].as_deref().is_none_or(|read| read == FILLED));
        assert_ne!(front, beside);
    }
}

#[test]
fn first_click_on_a_drop_down_beside_opens_its_list_and_keeps_the_answer() {
    for (name, mut split) in beside_answers() {
        let beside = split.beside;
        split.click(beside, LEVEL);
        assert!(label_bounds(&mut split.app, "High").is_some(), "{name}");
        split.back_to_front();
        assert_eq!(split.saved()[1].as_deref(), Some(FILLED), "{name}");
    }
}

/// A grade typed in one form, then one in the other, and back again.
#[test]
fn grades_typed_in_turn_in_both_forms_stay_in_their_own() {
    let mut split = beside_answers().remove(0).1;
    let (front, beside) = (split.front, split.beside);
    split.click(front, FIRST);
    write(&mut split.app, "11");
    split.click(beside, FIRST);
    write(&mut split.app, "21");
    press_named(&mut split.app, keyboard::key::Named::Tab);
    write(&mut split.app, "22");
    split.click(front, SECOND);
    write(&mut split.app, "12");
    press_named(&mut split.app, keyboard::key::Named::Tab);
    write(&mut split.app, "13");
    assert_eq!(
        split.saved(),
        [
            "first=11 level=Low second=12 third=13 tick=Off marks=1",
            "first=21 level=Low second=22 third=73 tick=Off marks=1",
        ]
        .map(|read| Some(read.to_owned()))
    );
}

#[test]
fn a_key_held_since_before_the_first_click_beside_types_over_no_grade() {
    let backspace = keyboard::Key::Named(keyboard::key::Named::Backspace);
    for (name, mut split) in beside_answers() {
        let beside = split.beside;
        for key in [letter_key('5'), backspace.clone()] {
            strike(&mut split.app, key.clone(), false);
            split.click(beside, SECOND);
            for _ in 0..3 {
                strike(&mut split.app, key.clone(), true);
            }
            split.back_to_front();
            assert_eq!(split.saved()[1].as_deref(), Some(FILLED), "{name}");
        }
        split.click(beside, SECOND);
        strike(&mut split.app, letter_key('8'), false);
        strike(&mut split.app, letter_key('8'), true);
        assert_eq!(
            split.saved()[1].as_deref(),
            Some("first=71 level=Low second=88 third=73 tick=Off marks=1"),
            "{name}"
        );
    }
}

#[test]
fn first_click_on_a_mark_over_a_field_beside_only_brings_the_page_into_use() {
    for (name, mut split) in beside_answers() {
        let beside = split.beside;
        let from = split.on(beside, MARK_OVER_FIRST);
        let to = split.on(beside, EMPTY);
        for to in [from, to] {
            split.drag(from, to);
            assert_eq!(split.app.doc(), beside, "{name}");
            assert!(split.untouched(), "{name}");
            split.back_to_front();
        }
    }
}

#[test]
fn a_letter_after_a_first_click_beside_is_a_grade_and_undo_takes_it_back() {
    for (name, mut split) in beside_answers() {
        let beside = split.beside;
        split.click(beside, SECOND);
        split.back_to_front();
        assert!(split.untouched(), "{name}");
        split.click(beside, SECOND);
        write(&mut split.app, "E");
        assert_eq!(viewer(&split.app, beside).edit.tool, Tool::Select, "{name}");
        split.click(beside, EMPTY);
        assert_eq!(
            split.saved()[1].as_deref(),
            Some("first=71 level=Low second=E third=73 tick=Off marks=1"),
            "{name}"
        );
        split.app.shortcut(Action::Undo);
        finish(&mut split.app);
        assert_eq!(split.saved()[1].as_deref(), Some(FILLED), "{name}");
    }
}

#[test]
fn keys_after_a_click_in_the_second_view_of_a_form_act_on_nothing_in_the_first() {
    use keyboard::key::Named::{Backspace, Delete, Tab};
    load_ui_fonts();
    let mut app = pdf_fixture_with(1240., "Form.pdf", answers);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Again));
    finish(&mut app);
    assert!(app.pdf().split_view_active());
    let doc = app.doc();
    let mut split = Split {
        app,
        front: doc,
        beside: doc,
    };
    let own = split.app.prev.menu_state().reading.pane;
    let places = panes(&mut split.app);
    let across = places[own.other() as usize].0.position() - places[own as usize].0.position();
    for (chosen, words, read) in [
        (
            FIRST,
            "5",
            "first=5 level=Low second=72 third=73 tick=Off marks=1",
        ),
        (
            MARK,
            "",
            "first=5 level=Low second=72 third=73 tick=Off marks=1",
        ),
    ] {
        split.click(doc, chosen);
        write(&mut split.app, words);
        let second = split.on(doc, SECOND) + across;
        split.press(second);
        split.release();
        for key in [Tab, Backspace, Delete, Tab] {
            press_named(&mut split.app, key);
            write(&mut split.app, "9");
        }
        assert_eq!(split.saved()[0].as_deref(), Some(read));
    }
    split.click(doc, SECOND);
    write(&mut split.app, "6");
    press_named(&mut split.app, Tab);
    write(&mut split.app, "7");
    assert_eq!(
        split.saved()[0].as_deref(),
        Some("first=5 level=Low second=6 third=7 tick=Off marks=1")
    );
}
