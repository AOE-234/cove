//! Wish 172: a Cove window dragged by its top bar, or a tab pulled out of
//! one, let go on the cards another PDF window shows for it; wish 186: with
//! no waiting, any number of tabs, onto a tab bar or a Markdown or photo
//! window's page too. Headless, through the real app and real document
//! threads; the pointer and the mouse button are set as macOS would report
//! them, and what reaches each file is read back from it.
use super::window_drop::{SETTLE_CARD, TEST_BUTTON, TEST_HIDDEN, TEST_POINTER, TEST_TAB_BUTTON};
use super::*;
use crate::app::save_tests::{Driver, click_field, fill, form_in_folder};
use iced::{Point, Rectangle, Vector};
use prev::pdf::viewer::editing::EditMessage;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use std::time::Duration;
use tabs::StripMessage;

const LIMIT: Duration = Duration::from_secs(15);

/// Where the window taking the drop sits on the screen.
const TARGET: Point = Point::new(100.0, 100.0);
/// Where in its top bar the dragged window is held.
const GRAB: Vector = Vector::new(300.0, 20.0);

/// Independent Sol check: joining a whole window must carry both edited
/// documents, retain a non-last active tab, and leave each grade in its own
/// file. This uses the application message/task driver and reopens all files.
#[test]
fn sol_186_join_keeps_each_grade_and_the_first_active_tab() {
    let mut s = setup("Sol first.pdf", None);
    let (second_path, second_doc) = second_tab(&mut s);
    s.driver.edit(s.source, fill(&second_path, "Second 72"));
    s.driver.edit(s.target, fill(&s.target_path, "Target 63"));
    s.driver
        .send(Message::Strip(s.source, StripMessage::Select(s.source_doc)));
    click_field(&mut s.driver, s.source, "name");
    s.driver.send(Message::Pdf(
        s.source_doc,
        pdf_window::Message::Edit(EditMessage::FieldInput("First 94".into())),
    ));
    assert!(
        s.driver.pdf(s.source).unwrap().is_typing(),
        "first grade is still being typed"
    );

    let width = s.driver.prev.windows[&s.target].size.width;
    s.driver.prev.windows[&s.target]
        .strip
        .bounds
        .set(Some(Rectangle::new(
            Point::new(0.0, 54.0),
            Size::new(width, 32.0),
        )));
    let row = s.on_target(Point::new(220.0, 70.0));
    s.move_to(row);
    // Real elapsed settling, without changing the drag's internal clock.
    wait_for_choice(&mut s.driver, s.target);
    s.let_go();
    assert_eq!(
        s.driver.prev.windows[&s.target]
            .tabs
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        [s.target_doc, s.source_doc, second_doc],
        "both edited tabs arrive in their original order",
    );
    assert_eq!(
        s.driver.prev.active(s.target),
        Some(s.source_doc),
        "the first tab stays active"
    );
    assert!(
        s.driver
            .run_until(LIMIT, |d| !d.prev.windows.contains_key(&s.source))
    );

    for (doc, path, grade) in [
        (s.source_doc, &s.source_path, "First 94"),
        (second_doc, &second_path, "Second 72"),
        (s.target_doc, &s.target_path, "Target 63"),
    ] {
        s.driver
            .send(Message::Strip(s.target, StripMessage::Select(doc)));
        s.driver.send(Message::Perform(s.target, Action::Save));
        assert!(
            s.driver
                .run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved)
        );
        let reopened = MupdfEngine.open(path).unwrap();
        assert_eq!(
            reopened.page_count().unwrap(),
            1,
            "joining tabs never adds pages to {}",
            path.display()
        );
        let values = fields_on_disk(path, 0);
        assert_eq!(
            values,
            vec![("name".into(), grade.into())],
            "only this document's grade in {}",
            path.display()
        );
    }
    assert!(
        s.driver.run_until(LIMIT, |d| d.prev.motions.is_empty()),
        "animation work finishes"
    );
    TEST_POINTER.set(None);
}

/// Independent Sol check: the native target may disappear between the last
/// hover tick and release. Neither Add nor a whole-window tab join may use
/// the formerly lit target in that case.
#[test]
fn sol_186_release_rejects_a_newly_hidden_target_for_add_and_join() {
    for row in [false, true] {
        let mut s = setup("Sol release.pdf", None);
        let source_before = std::fs::read(&s.source_path).unwrap();
        let target_before = std::fs::read(&s.target_path).unwrap();
        let pointer = if row {
            let width = s.driver.prev.windows[&s.target].size.width;
            s.driver.prev.windows[&s.target]
                .strip
                .bounds
                .set(Some(Rectangle::new(
                    Point::new(0.0, 54.0),
                    Size::new(width, 32.0),
                )));
            s.on_target(Point::new(220.0, 70.0))
        } else {
            s.card(true)
        };
        s.move_to(pointer);
        wait_for_choice(&mut s.driver, s.target);
        TEST_HIDDEN.with(|hidden| hidden.borrow_mut().push(s.target));
        TEST_BUTTON.set(false);
        // No intervening hover: the very next message observes release.
        s.driver.send(Message::WindowDropTick(
            s.driver.prev.window_drop.as_ref().unwrap().serial,
        ));
        s.driver.run_for(Duration::from_millis(300));
        TEST_HIDDEN.with(|hidden| hidden.borrow_mut().clear());
        assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);
        assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
        assert_eq!(s.pages(s.target), 1);
        assert_eq!(std::fs::read(&s.source_path).unwrap(), source_before);
        assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);
        assert!(s.driver.prev.window_drop.is_none());
        assert!(
            s.driver.prev.motions.is_empty(),
            "cancelled animation terminates"
        );
        TEST_POINTER.set(None);
    }
}

/// A form PDF named `name` in `dir`, a copy of `like`.
fn student(dir: &Path, like: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy(like, &path).unwrap();
    path
}

/// Opens `path` in a window of its own and waits until it shows.
fn own_window(driver: &mut Driver, path: &Path) -> (window::Id, DocId) {
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![
        path.to_path_buf(),
    ])));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.open_batches.is_empty()
            && driver.prev.tab_showing(path).is_some_and(|doc| {
                driver.prev.locate(doc).is_some_and(|(id, _)| {
                    driver.pdf(id).and_then(PdfWindow::viewer).is_some()
                        || driver.images(id).is_some_and(|i| i.shown_image().is_some())
                        || matches!(
                            driver.prev.tab(doc).map(|tab| &tab.content),
                            Some(Content::Document(Document {
                                markdown: Some(_),
                                ..
                            }))
                        )
                })
            })
    }));
    let doc = driver.prev.tab_showing(path).unwrap();
    (driver.prev.locate(doc).unwrap().0, doc)
}

/// Window `id` is open on the screen, its top-left corner at `corner`.
fn place(driver: &mut Driver, id: window::Id, corner: Point) {
    let window = driver.prev.windows.get_mut(&id).unwrap();
    window.position = Some(corner);
    window.native_open = true;
}

/// Student B's form open at `TARGET`, its page canvas laid out as Cove
/// draws it; and `source` opened in a window of its own to its right.
struct Setup {
    _dir: tempfile::TempDir,
    driver: Driver,
    target_path: PathBuf,
    target: window::Id,
    target_doc: DocId,
    source_path: PathBuf,
    source: window::Id,
    source_doc: DocId,
    home: Point,
    canvas: Rectangle,
}

fn setup(source_name: &str, source_bytes: Option<Vec<u8>>) -> Setup {
    let (dir, form) = form_in_folder();
    let root = form.parent().unwrap().to_path_buf();
    let target_path = student(&root, &form, "Student B.pdf");
    let source_path = match source_bytes {
        Some(bytes) => {
            let path = root.join(source_name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
        None => student(&root, &form, source_name),
    };
    let mut driver = Driver::new();
    let target = driver.open(&target_path);
    let target_doc = driver.prev.doc(target);
    place(&mut driver, target, TARGET);
    let size = driver.prev.windows[&target].size;
    let canvas = Rectangle::new(
        Point::new(0.0, 92.0),
        Size::new(size.width, size.height - 92.0),
    );
    driver.pdf(target).unwrap().lay_out_canvas(canvas);
    let (source, source_doc) = own_window(&mut driver, &source_path);
    assert_ne!(source, target);
    let home = Point::new(TARGET.x + size.width + 100.0, TARGET.y);
    place(&mut driver, source, home);
    driver.send(Message::WindowFocused(target));
    driver.send(Message::WindowFocused(source));
    Setup {
        _dir: dir,
        driver,
        target_path,
        target,
        target_doc,
        source_path,
        source,
        source_doc,
        home,
        canvas,
    }
}

/// Use real elapsed time. A busy runner may not deliver the first drag
/// frame until after a fixed sleep. Require the intended target to light.
fn wait_for_choice(driver: &mut Driver, target: window::Id) {
    assert!(
        driver.run_until(LIMIT, |d| {
            d.prev
                .window_drop
                .as_ref()
                .is_some_and(|drop| drop.armed == Some(target) && drop.chosen)
        }),
        "the intended target never lit"
    );
}

// Drive the same clock as settle() for negative cases. Give each frame
// a chance to arm a target, even when there should be no eligible spot.
fn past_settle(driver: &mut Driver) {
    for _ in 0..3 {
        if let Some(drop) = driver.prev.window_drop.as_mut() {
            drop.shown_since -= SETTLE_CARD;
            if let Some((_, since)) = &mut drop.spot {
                *since -= SETTLE_CARD;
            }
        }
        if let Some(drop) = &driver.prev.window_drop {
            driver.send(Message::WindowDropTick(drop.serial));
        }
    }
}

/// Check the very next delivered frame. A busy runner can spend the
/// entire old 40–60 ms delay processing unrelated window messages.
fn next_drag_frame(driver: &mut Driver) {
    let before = driver.drop_ticks;
    assert!(
        driver.run_until(LIMIT, |d| d.drop_ticks > before),
        "the drag must schedule a frame"
    );
}

impl Setup {
    /// A point of the target window, on the screen.
    fn on_target(&self, local: Point) -> Point {
        Point::new(TARGET.x + local.x, TARGET.y + local.y)
    }

    /// The middle of the Add to This PDF card, or of Open in New Tab.
    fn card(&self, add: bool) -> Point {
        let (add_card, open_card) = pdf_window::drop_card_bounds(self.canvas);
        self.on_target(if add { add_card } else { open_card }.center())
    }

    /// The source window, held by its top bar with the pointer at
    /// `pointer`, has moved there, as macOS reports it.
    fn move_to(&mut self, pointer: Point) {
        TEST_POINTER.set(Some(pointer));
        TEST_BUTTON.set(true);
        self.driver
            .send(Message::Moved(self.source, Some(pointer - GRAB)));
    }

    /// The pointer moves on, the window with it.
    fn move_on(&mut self, pointer: Point) {
        self.move_to(pointer);
        next_drag_frame(&mut self.driver);
    }

    /// The pointer has stayed on the card (or gap, or tab bar) it is on
    /// for as long as choosing it takes; it is chosen.
    fn settle(&mut self) {
        settle(&mut self.driver);
    }

    /// The mouse button comes up; the drag ends.
    fn let_go(&mut self) {
        TEST_BUTTON.set(false);
        assert!(
            self.driver
                .run_until(LIMIT, |driver| driver.prev.window_drop.is_none())
        );
    }

    fn pages(&self, id: window::Id) -> usize {
        self.driver
            .pdf(id)
            .and_then(PdfWindow::viewer)
            .map_or(0, |viewer| viewer.page_count())
    }

    fn cards_up(&self) -> bool {
        self.driver
            .pdf(self.target)
            .is_some_and(PdfWindow::has_canvas_drop_overlay)
    }

    /// Saves the target window and waits until its file holds it all.
    fn save_target(&mut self) {
        self.driver
            .send(Message::Perform(self.target, Action::Save));
        let doc = self.target_doc;
        assert!(
            self.driver
                .run_until(LIMIT, |driver| driver.prev.save_state(doc)
                    == SaveState::Saved)
        );
    }
}

/// The pointer of the window drag under way has stayed on what it is on
/// for as long as choosing it takes: it is chosen.
fn settle(driver: &mut Driver) {
    assert!(
        driver.run_until(LIMIT, |driver| {
            driver
                .prev
                .window_drop
                .as_ref()
                .is_some_and(|drop| drop.spot.is_some())
        }),
        "the pointer is on something to choose"
    );
    let drop = driver.prev.window_drop.as_mut().unwrap();
    if let Some((spot, since)) = drop.spot.as_mut() {
        *since -=
            spot.settle(driver.prev.settings.edge_split_delay).unwrap() + Duration::from_millis(20);
    }
    assert!(
        driver.run_until(LIMIT, |driver| {
            driver
                .prev
                .window_drop
                .as_ref()
                .is_some_and(|drop| drop.chosen)
        }),
        "staying on it chooses it"
    );
}

/// The form fields on page `page` of the file at `path`, name and value.
fn fields_on_disk(path: &Path, page: usize) -> Vec<(String, String)> {
    MupdfEngine
        .open(path)
        .unwrap()
        .fields(page)
        .unwrap()
        .into_iter()
        .map(|field| (field.name, field.value))
        .collect()
}

fn page_count_on_disk(path: &Path) -> usize {
    MupdfEngine.open(path).unwrap().page_count().unwrap()
}

/// Moving a window over another PDF's pages never adds pages by accident:
/// passing over a card, or stopping on it and letting go before it lights,
/// leaves both documents as they were. Wish 186: the cards come up at once,
/// with no pause first.
#[test]
fn moving_a_window_over_pages_adds_nothing_unless_a_card_is_chosen() {
    let mut s = setup("Student A.pdf", None);
    let target_before = std::fs::read(&s.target_path).unwrap();
    let add = s.card(true);

    // Over the pages, the cards are up within a few frames: no waiting.
    let pages = s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0));
    s.move_on(pages);
    assert!(s.driver.prev.window_drop.is_some(), "the drag is watched");
    assert!(s.cards_up(), "the cards come up at once");
    // Passing over the Add card and letting go there.
    s.move_on(add);
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(200));
    assert!(!s.cards_up(), "they go with the drag");
    assert_eq!(s.pages(s.target), 1);
    assert_eq!(s.pages(s.source), 1);

    // Stopping on it, as a window is put down there, and letting go
    // before it lights: a move.
    s.move_on(pages);
    s.move_to(add);
    s.driver.run_for(SETTLE_CARD / 2);
    let drop = s.driver.prev.window_drop.as_ref().unwrap();
    assert!(
        drop.spot.is_some() && !drop.chosen,
        "on the card, not yet chosen"
    );
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert!(!s.cards_up());
    assert_eq!(s.pages(s.target), 1, "no pages added by a window put down");
    assert_eq!(s.driver.prev.windows[&s.source].tabs.len(), 1);
    assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
    assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);
    TEST_POINTER.set(None);
}

/// Dragged by its top bar, rested on another PDF's pages and let go on
/// Add to This PDF: that PDF gets the dragged one's page at its end, with
/// the grade still being typed in it, in one step ⌘Z takes back; the
/// dragged window stays open, its document as it was, and its file gains
/// no pages (only its own typed grade, by the usual autosave).
#[test]
fn a_window_let_go_on_add_copies_its_pages_with_the_typed_grade() {
    let mut s = setup("Student A.pdf", None);
    let source_fields = fields_on_disk(&s.source_path, 0);
    click_field(&mut s.driver, s.source, "name");
    s.driver.send(Message::Pdf(
        s.source_doc,
        pdf_window::Message::Edit(EditMessage::FieldInput("A 95/100".into())),
    ));
    assert!(s.driver.pdf(s.source).unwrap().is_typing());

    let add = s.card(true);
    s.move_on(add);
    s.settle();
    s.let_go();
    let target = s.target;
    assert!(
        s.driver.run_until(LIMIT, |driver| {
            driver
                .pdf(target)
                .and_then(PdfWindow::viewer)
                .is_some_and(|viewer| viewer.page_count() == 2 && !viewer.page_change_pending())
        }),
        "the page went in"
    );
    // The dragged window is still open with its document, typing taken.
    assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);
    assert_eq!(s.pages(s.source), 1);
    assert!(!s.driver.pdf(s.source).unwrap().is_typing());
    // The drop's pages never go into the dragged file. Only its own typed
    // grade may be saved there, by the usual autosave, as when switching
    // tabs (Council review of 9c29d7e7, finding 2).
    assert_eq!(page_count_on_disk(&s.source_path), 1);
    for ((name, value), (_, before)) in fields_on_disk(&s.source_path, 0).iter().zip(&source_fields)
    {
        if name == "name" {
            assert!(value == before || value == "A 95/100", "{name} = {value}");
        } else {
            assert_eq!(value, before, "{name}");
        }
    }

    s.save_target();
    assert_eq!(page_count_on_disk(&s.target_path), 2);
    let added = fields_on_disk(&s.target_path, 1);
    assert!(
        added.iter().any(|(_, value)| value == "A 95/100"),
        "the added page carries the typed grade: {added:?}"
    );
    assert!(
        fields_on_disk(&s.target_path, 0)
            .iter()
            .all(|(_, value)| value.is_empty()),
        "Student B's own page keeps its own (empty) grade"
    );

    // One ⌘Z takes the page back out.
    let undo = s.driver.prev.shortcut(s.target_doc, Action::Undo);
    s.driver.add(undo);
    let target = s.target;
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver
            .pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|viewer| viewer.page_count() == 1)
    }));
    TEST_POINTER.set(None);
}

/// Over the left edge, the Pages sidebar opens as for a dragged file;
/// settled on the gap before the first page and let go, the dragged PDF's
/// page, with the grade filled in it, goes in first.
#[test]
fn a_window_let_go_between_pages_goes_in_there() {
    let mut s = setup("Student A.pdf", None);
    s.driver.edit(s.source, fill(&s.source_path, "Source A"));
    let edge = s.on_target(Point::new(20., s.canvas.y + 48.));
    s.move_on(edge);
    assert!(
        s.driver
            .pdf(s.target)
            .unwrap()
            .drops_on_pages(90.0, s.canvas.y + 40.0),
        "the Pages sidebar opened"
    );
    s.move_on(s.on_target(Point::new(90.0, s.canvas.y + 40.0)));
    s.settle();
    s.let_go();
    let target = s.target;
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver
            .pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|viewer| viewer.page_count() == 2 && !viewer.page_change_pending())
    }));
    s.save_target();
    assert!(
        fields_on_disk(&s.target_path, 0)
            .iter()
            .any(|(_, value)| value == "Source A"),
        "the dragged page went in first: {:?}",
        fields_on_disk(&s.target_path, 0)
    );
    assert!(
        fields_on_disk(&s.target_path, 1)
            .iter()
            .all(|(_, value)| value.is_empty())
    );
    TEST_POINTER.set(None);
}

/// A tab pulled out of its row, settled on another PDF's Open in New Tab
/// card and let go there, moves there as a tab, its window keeping its
/// other tab.
#[test]
fn a_tab_let_go_on_open_in_new_tab_joins_that_window() {
    let mut s = setup("Student A.pdf", None);
    let second = student(
        s.source_path.parent().unwrap(),
        &s.source_path,
        "Student C.pdf",
    );
    s.driver.send(Message::WindowFocused(s.source));
    s.driver.send(Message::OpenInTabs(true));
    s.driver
        .send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(
        s.driver
            .run_until(LIMIT, |driver| driver.prev.open_batches.is_empty())
    );
    let c = s.driver.prev.tab_showing(&second).unwrap();
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.source);
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver.pdf(s.source).and_then(PdfWindow::viewer).is_some()
    }));
    place(&mut s.driver, s.source, s.home);
    let local = |s: &Setup, screen: Point| screen - Vector::new(s.home.x, s.home.y);
    let carry = |s: &mut Setup, at: Option<Point>| {
        s.driver.send(Message::Strip(
            s.source,
            StripMessage::Carry {
                doc: c,
                at,
                grab: Vector::new(100.0, 12.0),
            },
        ));
    };

    let open = s.card(false);
    let at = local(&s, open);
    carry(&mut s, Some(at));
    next_drag_frame(&mut s.driver);
    assert!(s.cards_up(), "the cards come up at once");
    let chosen = open + Vector::new(-12.0, 8.0);
    let at = local(&s, chosen);
    carry(&mut s, Some(at));
    s.settle();
    s.driver.send(Message::Strip(
        s.source,
        StripMessage::DragOut {
            doc: c,
            from: Point::new(487.0, 70.0),
            to: local(&s, chosen),
        },
    ));
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.target);
    assert_eq!(
        s.driver.prev.windows[&s.target]
            .tabs
            .iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        [s.target_doc, c]
    );
    assert_eq!(s.driver.prev.windows[&s.source].tabs.len(), 1);
    assert!(s.driver.prev.window_drop.is_none());
    assert!(!s.cards_up());
    assert_eq!(s.pages(s.target), 1, "no pages were added");
    TEST_POINTER.set(None);
}

/// A photo's window, its file holding all it shows, over a PDF's pages
/// brings up only Add to This PDF; settled on it and let go, the photo
/// becomes a page there, as the same file dropped from Finder does. A
/// Markdown window brings up no cards at all.
#[test]
fn a_photo_window_adds_a_page_and_a_markdown_window_brings_no_cards() {
    let photo = {
        let mut bytes = std::io::Cursor::new(Vec::new());
        ::image::RgbaImage::from_pixel(150, 100, ::image::Rgba([200, 30, 30, 255]))
            .write_to(&mut bytes, ::image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    };
    let mut s = setup("Lab photo.png", Some(photo));
    assert!(s.driver.images(s.source).is_some());
    let add = s.card(true);
    s.move_on(add);
    assert!(s.cards_up());
    s.settle();
    s.let_go();
    let target = s.target;
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver
            .pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|viewer| viewer.page_count() == 2 && !viewer.page_change_pending())
    }));
    assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);

    let notes = s.source_path.parent().unwrap().join("Notes.md");
    std::fs::write(&notes, "# Notes\n\nNothing to add.").unwrap();
    // The photo's window, moved over the PDF, goes back out of the way.
    place(&mut s.driver, s.source, Point::new(3000.0, 100.0));
    let (markdown, _) = own_window(&mut s.driver, &notes);
    place(&mut s.driver, markdown, s.home);
    s.source = markdown;
    s.move_on(add);
    assert!(s.driver.prev.window_drop.is_some(), "watched");
    past_settle(&mut s.driver);
    assert!(!s.cards_up(), "nothing of a Markdown page can be added");
    let drag = s.driver.prev.window_drop.as_ref().unwrap();
    assert!(drag.spot.is_none() && !drag.chosen);
    #[cfg(target_os = "macos")]
    assert!(s.driver.prev.split_rails(s.target).is_some());
    s.let_go();
    assert_eq!(s.pages(s.target), 2);
    TEST_POINTER.set(None);
}

/// Esc takes the cards away for the rest of the drag, which then ends as
/// a plain move; a window whose size changes while held is being resized,
/// not moved, and brings no cards.
#[test]
fn esc_and_resizing_bring_no_drop() {
    let mut s = setup("Student A.pdf", None);
    let add = s.card(true);
    s.move_on(add);
    assert!(s.cards_up());
    s.driver.send(Message::Key(
        s.source,
        Key::Named(keyboard::key::Named::Escape),
        Modifiers::default(),
    ));
    assert!(!s.cards_up(), "Esc takes the cards away");
    s.move_on(add + Vector::new(10.0, 4.0));
    past_settle(&mut s.driver);
    assert!(!s.cards_up(), "and they stay away");
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(200));
    assert_eq!(s.pages(s.target), 1);

    // Held by its top edge and resized.
    s.move_on(add);
    s.driver
        .prev
        .windows
        .get_mut(&s.source)
        .unwrap()
        .size
        .height += 40.0;
    next_drag_frame(&mut s.driver);
    assert!(s.driver.prev.window_drop.is_none(), "a resize is no drag");
    TEST_BUTTON.set(false);
    assert_eq!(s.pages(s.target), 1);
    TEST_POINTER.set(None);
}

/// A PDF window the reader cannot see (behind another app's window, minimized, or
/// on another desktop) never takes a dragged window: staying there brings
/// no cards, and letting go on its Add card adds nothing. Cards already up
/// go once it is out of sight, and a let-go after that adds nothing
/// (Council review of 9c29d7e7, finding 1).
#[test]
fn a_pdf_window_out_of_sight_never_takes_the_drop() {
    let mut s = setup("Student A.pdf", None);
    let target_before = std::fs::read(&s.target_path).unwrap();
    let add = s.card(true);
    let target = s.target;
    let hide = |hidden: bool| {
        TEST_HIDDEN.with(|list| {
            let mut list = list.borrow_mut();
            list.clear();
            if hidden {
                list.push(target);
            }
        });
    };

    // Out of sight: resting on where its Add card would be, then moving
    // on and letting go there.
    hide(true);
    s.move_on(s.on_target(Point::new(40.0, 300.0)));
    s.move_to(add);
    // Staying there for longer than choosing a card takes.
    past_settle(&mut s.driver);
    assert_eq!(
        s.driver
            .prev
            .window_drop
            .as_ref()
            .and_then(|drop| drop.armed),
        None,
        "no cards on a window out of sight"
    );
    assert!(!s.cards_up());
    s.move_on(add + Vector::new(14.0, 6.0));
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(
        s.pages(s.target),
        1,
        "nothing goes into a window out of sight"
    );

    // In sight, the cards come up and Add is chosen; then another app's
    // window comes over it before the let-go.
    hide(false);
    s.move_on(s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0)));
    assert!(s.cards_up(), "in sight, the cards come up");
    s.move_on(add);
    s.settle();
    hide(true);
    s.move_on(add + Vector::new(16.0, 8.0));
    assert!(!s.cards_up(), "the cards go once it is out of sight");
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(s.pages(s.target), 1, "a let-go there adds nothing");
    assert_eq!(s.pages(s.source), 1);
    assert_eq!(s.driver.prev.windows[&s.source].tabs.len(), 1);
    assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);
    hide(false);
    TEST_POINTER.set(None);
}

/// Opens a second form, Student C, as a tab of `s`'s source window, shown
/// there, and returns it.
fn second_tab(s: &mut Setup) -> (PathBuf, DocId) {
    let second = student(
        s.source_path.parent().unwrap(),
        &s.source_path,
        "Student C.pdf",
    );
    s.driver.send(Message::WindowFocused(s.source));
    s.driver.send(Message::OpenInTabs(true));
    s.driver
        .send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(
        s.driver
            .run_until(LIMIT, |driver| driver.prev.open_batches.is_empty())
    );
    let c = s.driver.prev.tab_showing(&second).unwrap();
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.source);
    let source = s.source;
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver.pdf(source).and_then(PdfWindow::viewer).is_some()
    }));
    place(&mut s.driver, s.source, s.home);
    s.driver.send(Message::WindowFocused(s.source));
    (second, c)
}

/// Wish 186: a window holding several PDFs, dragged by its top bar over
/// another PDF window's tab bar, opens a gap there at once; let go before
/// the pointer settles, it is only moved. Settled and let go, all its tabs
/// join that window in order, the one it showed still shown, with the
/// grade being typed in it, and the emptied window goes. No pages are
/// added anywhere.
#[test]
fn a_window_of_several_tabs_joins_another_by_its_tab_bar_bringing_them_all() {
    let mut s = setup("Student A.pdf", None);
    let (second, c) = second_tab(&mut s);
    click_field(&mut s.driver, s.source, "name");
    s.driver.send(Message::Pdf(
        c,
        pdf_window::Message::Edit(EditMessage::FieldInput("C 88/100".into())),
    ));
    assert!(s.driver.pdf(s.source).unwrap().is_typing());
    // The target's tab bar, where Cove draws it.
    let width = s.driver.prev.windows[&s.target].size.width;
    s.driver.prev.windows[&s.target]
        .strip
        .bounds
        .set(Some(Rectangle::new(
            Point::new(0.0, 54.0),
            Size::new(width, 32.0),
        )));
    let on_row = s.on_target(Point::new(200.0, 70.0));

    // Passing over the tab bar: the gap is there at once; let go now, it
    // is a move.
    s.move_on(on_row);
    assert_eq!(
        s.driver.prev.windows[&s.target].strip.incoming(),
        Some(c),
        "a gap opens for it at once"
    );
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(100));
    assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
    assert_eq!(s.driver.prev.windows[&s.source].tabs.len(), 2);
    assert_eq!(s.driver.prev.windows[&s.target].strip.incoming(), None);

    // Settled over it and let go: both tabs join.
    place(&mut s.driver, s.source, s.home);
    s.move_on(on_row);
    s.settle();
    s.let_go();
    let tabs: Vec<_> = s.driver.prev.windows[&s.target]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(
        tabs,
        [s.target_doc, s.source_doc, c],
        "all of them, in order"
    );
    assert_eq!(s.driver.prev.active(s.target), Some(c), "the one it showed");
    assert!(
        s.driver
            .run_until(LIMIT, |driver| !driver.prev.windows.contains_key(&s.source)),
        "the emptied window goes"
    );
    assert_eq!(s.pages(s.target), 1, "no pages were added");
    // The grade typed in C went with it, and reaches C's own file.
    s.driver.send(Message::Perform(s.target, Action::Save));
    assert!(s.driver.run_until(LIMIT, |driver| driver.prev.save_state(c)
        == SaveState::Saved));
    assert!(
        fields_on_disk(&second, 0)
            .iter()
            .any(|(_, value)| value == "C 88/100"),
        "{:?}",
        fields_on_disk(&second, 0)
    );
    assert!(
        fields_on_disk(&s.target_path, 0)
            .iter()
            .all(|(_, value)| value.is_empty())
    );
    TEST_POINTER.set(None);
}

/// Wish 186: a window of several PDFs over another PDF's pages brings up
/// only Open in New Tabs (their pages cannot all be added at once); settled
/// on it and let go, all its tabs join that window.
#[test]
fn a_window_of_several_pdfs_over_pages_opens_them_all_as_tabs() {
    let mut s = setup("Student A.pdf", None);
    let (_, c) = second_tab(&mut s);
    let open =
        prev::pdf::window::join_card_bounds(s.canvas.size()) + Vector::new(s.canvas.x, s.canvas.y);
    let open = s.on_target(open.center());
    s.move_on(open);
    assert!(s.cards_up(), "the card comes up at once");
    let pdf = s.driver.pdf(s.target).unwrap();
    let add = pdf_window::drop_card_bounds(s.canvas).0.center();
    assert_eq!(
        pdf.window_drop_spot(add.x, add.y),
        None,
        "no Add to This PDF for several PDFs"
    );
    s.settle();
    s.let_go();
    let tabs: Vec<_> = s.driver.prev.windows[&s.target]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(tabs, [s.target_doc, s.source_doc, c]);
    assert_eq!(s.driver.prev.active(s.target), Some(c));
    assert_eq!(s.pages(s.target), 1, "no pages were added");
    TEST_POINTER.set(None);
}

/// Wish 186, the reader: Markdown and photo windows showed nothing when another
/// window was dragged over them. A Markdown window dragged by its top bar
/// over another Markdown window's page brings up one Open in New Tab card
/// at once; let go before settling on it, it is only moved; settled and
/// let go, its tab joins that window. A PDF window there brings nothing.
#[test]
fn a_markdown_window_over_another_markdowns_page_joins_its_tabs() {
    let (_dir, form) = form_in_folder();
    let root = form.parent().unwrap().to_path_buf();
    let notes = root.join("Notes.md");
    let more = root.join("More notes.md");
    std::fs::write(&notes, "# Notes\n\nRead chapter 4.").unwrap();
    std::fs::write(&more, "# More notes\n\nGrade the lab.").unwrap();
    let mut driver = Driver::new();
    let (target, target_doc) = own_window(&mut driver, &notes);
    let (source, source_doc) = own_window(&mut driver, &more);
    assert_ne!(target, source);
    place(&mut driver, target, TARGET);
    let home = Point::new(
        TARGET.x + driver.prev.windows[&target].size.width + 100.0,
        TARGET.y,
    );
    place(&mut driver, source, home);
    driver.send(Message::WindowFocused(target));
    driver.send(Message::WindowFocused(source));
    let (top, area) = driver.prev.page_area(target).unwrap();
    let card = prev::pdf::window::join_card_bounds(area) + Vector::new(0.0, top);
    let card = Point::new(TARGET.x + card.center_x(), TARGET.y + card.center_y());
    let drag = |driver: &mut Driver, pointer: Point, source: window::Id| {
        TEST_POINTER.set(Some(pointer));
        TEST_BUTTON.set(true);
        driver.send(Message::Moved(source, Some(pointer - GRAB)));
        next_drag_frame(driver);
    };
    let let_go = |driver: &mut Driver| {
        TEST_BUTTON.set(false);
        assert!(driver.run_until(LIMIT, |driver| driver.prev.window_drop.is_none()));
        // Past the card's fade.
        driver.run_for(Duration::from_millis(200));
    };
    let shown = |driver: &Driver| {
        driver
            .prev
            .join_card
            .is_some_and(|card| card.window == target && card.look.fade.now() > 0.0)
    };

    drag(&mut driver, card, source);
    assert!(shown(&driver), "the card comes up at once");
    let_go(&mut driver);
    assert!(!shown(&driver), "and goes with the drag");
    assert_eq!(driver.prev.windows[&target].tabs.len(), 1, "only moved");
    assert_eq!(driver.prev.windows[&source].tabs.len(), 1);

    place(&mut driver, source, home);
    drag(&mut driver, card, source);
    settle(&mut driver);
    assert!(driver.prev.join_card.is_some_and(|card| card.look.lit));
    drag(&mut driver, card + Vector::new(0., 146.), source);
    let look = driver.prev.join_card.unwrap().look;
    assert!(!look.lit && look.fill == 0.);
    assert!(!driver.prev.window_drop.as_ref().unwrap().chosen);
    drag(&mut driver, card, source);
    settle(&mut driver);
    let_go(&mut driver);
    let tabs: Vec<_> = driver.prev.windows[&target]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect();
    assert_eq!(tabs, [target_doc, source_doc]);
    assert!(driver.run_until(LIMIT, |driver| !driver.prev.windows.contains_key(&source)));

    // A PDF window over that page brings nothing.
    let pdf = student(&root, &form, "Student A.pdf");
    let (pdf_window, _) = own_window(&mut driver, &pdf);
    place(&mut driver, pdf_window, home);
    driver.send(Message::WindowFocused(pdf_window));
    drag(&mut driver, card, pdf_window);
    past_settle(&mut driver);
    assert!(!shown(&driver), "no card for a PDF over a Markdown page");
    let_go(&mut driver);
    assert_eq!(driver.prev.windows[&target].tabs.len(), 2);
    TEST_POINTER.set(None);
}

/// Wish 186, found in the real-window trial: a window carried slowly
/// across the Add card, never resting on it, is only moved. Staying over
/// the card for longer than it takes to choose it is not enough; the
/// pointer has to come to rest there.
#[test]
fn a_window_carried_slowly_across_add_never_adds() {
    let mut s = setup("Student A.pdf", None);
    let add = s.card(true);
    let start = add - Vector::new(40.0, 0.0);
    s.move_on(start);
    assert!(s.cards_up(), "the cards come up at once");
    // 4 points every 40 ms: well over the time to choose a card, all of it
    // on the card, never resting.
    for step in 1..=20 {
        s.move_to(start + Vector::new(4.0 * step as f32, 0.0));
        s.driver.run_for(Duration::from_millis(40));
        assert!(
            !s.driver
                .prev
                .window_drop
                .as_ref()
                .is_some_and(|drop| drop.chosen),
            "passing over Add does not choose it (step {step})"
        );
    }
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(s.pages(s.target), 1, "no pages were added");
    assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
    TEST_POINTER.set(None);
}

/// Wish 186: on a real window the dragged window vanished in one frame,
/// as macOS runs no window animation while a window is held. Cove fades it
/// itself: over the pages it is still mostly shown the moment the cards
/// come up, a faint ghost a fade later, and fully shown again a fade after
/// a plain let-go.
#[test]
fn the_dragged_window_fades_over_frames_not_at_once() {
    let mut s = setup("Student A.pdf", None);
    // Animations on, as in the reader's settings.
    s.driver.prev.settings.animations = true;
    s.driver.prev.system_animations = true;
    let source = s.source;
    let target = s.target;
    s.move_to(s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0)));
    assert!(s.driver.run_until(LIMIT, |driver| {
        driver
            .prev
            .window_drop
            .as_ref()
            .is_some_and(|drop| drop.armed == Some(target))
    }));
    let alpha = s.driver.prev.window_alpha(source);
    assert!(
        alpha > 0.5,
        "just over the pages it is still mostly shown: {alpha}"
    );
    s.driver.run_for(Duration::from_millis(300));
    let alpha = s.driver.prev.window_alpha(source);
    assert!(
        (alpha - prev::drag_preview_macos::FADED).abs() < 0.01,
        "a fade later it is a faint ghost: {alpha}"
    );
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(s.driver.prev.window_alpha(source), 1.0, "shown fully again");
    assert!(s.driver.prev.motions.is_empty(), "and nothing left moving");
    TEST_POINTER.set(None);
}

/// Wish 204: a tab pulled out of its row and let go where no window is,
/// its let-go never reaching the row (the Mac can hand a release
/// elsewhere), still lands as a let-go there would: it opens in a window of
/// its own, and nothing is left hanging under the pointer. Before, the tab
/// and its picture stayed carried until Esc.
#[test]
fn a_torn_off_tab_whose_let_go_is_lost_still_gets_its_window() {
    let mut s = setup("Student A.pdf", None);
    let second = student(
        s.source_path.parent().unwrap(),
        &s.source_path,
        "Student C.pdf",
    );
    s.driver.send(Message::WindowFocused(s.source));
    s.driver.send(Message::OpenInTabs(true));
    s.driver
        .send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(
        s.driver
            .run_until(LIMIT, |driver| driver.prev.open_batches.is_empty())
    );
    let c = s.driver.prev.tab_showing(&second).unwrap();
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.source);
    place(&mut s.driver, s.source, s.home);
    let windows = s.driver.prev.windows.len();
    // Carried well below the window, over the empty desktop.
    let from = Point::new(487.0, 70.0);
    let at = Point::new(120.0, s.driver.prev.windows[&s.source].size.height + 160.0);
    s.driver.prev.windows[&s.source]
        .strip
        .carry_pulled_for_test(c, from, at);
    TEST_POINTER.set(Some(Point::new(s.home.x + at.x, s.home.y + at.y)));
    s.driver.send(Message::Strip(
        s.source,
        StripMessage::Carry {
            doc: c,
            at: Some(at),
            grab: Vector::new(20.0, 12.0),
        },
    ));
    s.driver.run_for(Duration::from_millis(40));
    assert!(s.driver.prev.window_drop.is_some(), "the tab is carried");
    // The button comes up; the row never hears it.
    TEST_TAB_BUTTON.set(Some(false));
    let landed = s.driver.run_until(LIMIT, |driver| {
        driver.prev.window_drop.is_none()
            && driver
                .prev
                .locate(c)
                .is_some_and(|(owner, _)| owner != s.source)
    });
    TEST_TAB_BUTTON.set(None);
    TEST_POINTER.set(None);
    assert!(landed, "the tab was left carried with its let-go lost");
    assert_eq!(
        s.driver.prev.windows.len(),
        windows + 1,
        "it got a window of its own"
    );
    assert_eq!(s.driver.prev.windows[&s.source].tabs.len(), 1);
    assert_eq!(s.pages(s.target), 1, "no pages were added anywhere");
}

/// Wish 191: each frame of a window drag redraws only the dragged window
/// and the windows it showed something in, never a Cove window it never
/// came near; the drag's last frame (let go) redraws them all.
#[test]
fn a_drag_frame_redraws_only_the_windows_it_shows_something_in() {
    let mut s = setup("Student A.pdf", None);
    let third_path = student(
        s.source_path.parent().unwrap(),
        &s.source_path,
        "Student F.pdf",
    );
    let (third, _) = own_window(&mut s.driver, &third_path);
    place(&mut s.driver, third, Point::new(2000.0, 900.0));
    let pages = s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0));
    s.move_on(pages);
    assert!(s.cards_up(), "the cards are up");
    let _ = prev_frame_timing::take_redraw_scope(0);
    let _ = s.driver.prev.window_drop_tick();
    assert_eq!(
        prev_frame_timing::take_redraw_scope(1),
        Some([s.source, s.target].into_iter().collect()),
        "only the dragged window and the one showing cards, not {third:?}"
    );
    TEST_BUTTON.set(false);
    let _ = prev_frame_timing::take_redraw_scope(0);
    let _ = s.driver.prev.window_drop_tick();
    assert_eq!(
        prev_frame_timing::take_redraw_scope(1),
        None,
        "letting go redraws every window"
    );
    s.let_go();
    TEST_POINTER.set(None);
}

/// Wish 191: a picture of the dragged window that arrives after its drag
/// ended is not kept, so the next drag cannot fly an old picture.
#[test]
fn a_window_picture_arriving_after_its_drag_ended_is_not_kept() {
    let mut s = setup("Student A.pdf", None);
    let pages = s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0));
    s.move_on(pages);
    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
    s.let_go();
    let picture = super::drag_preview::Thumbnail {
        rgba: vec![0; 4],
        width: 1,
        height: 1,
    };
    let _ = s
        .driver
        .prev
        .window_drop_picture(s.source, serial, Some(picture.clone()));
    assert!(
        s.driver.prev.window_drop_picture.is_none(),
        "kept after its drag"
    );
    // A new drag of the same window: the old drag's picture is still not
    // this one's.
    place(&mut s.driver, s.source, s.home);
    s.move_on(pages + Vector::new(10.0, 10.0));
    assert!(s.driver.prev.window_drop.is_some());
    let _ = s
        .driver
        .prev
        .window_drop_picture(s.source, serial, Some(picture));
    assert!(
        s.driver.prev.window_drop_picture.is_none(),
        "the earlier drag's picture taken for this one"
    );
    s.let_go();
    TEST_POINTER.set(None);
}

/// Wish 200, seen once on a real window and not reproduced: after a top-bar
/// drag of window C was cut short (another program moved the pointer with
/// the button held), and another window was then joined into C's window by
/// its tab bar while the two sat at exactly the same place, C's window
/// would not move by its top bar. This guards everything Cove itself could
/// leave behind to stop that: no drag left under way, no see-through or
/// gliding window, no customising lock and nothing open in the shown tab
/// that turns top-bar dragging off; and a new drag of it is followed.
#[test]
fn a_window_joined_into_after_a_drag_cut_short_still_drags_by_its_top_bar() {
    let mut s = setup("Student A.pdf", None);
    let width = s.driver.prev.windows[&s.target].size.width;
    s.driver.prev.windows[&s.target]
        .strip
        .bounds
        .set(Some(Rectangle::new(
            Point::new(0.0, 54.0),
            Size::new(width, 32.0),
        )));
    // C (the target here) is dragged by its top bar and the drag is cut
    // short: the pointer jumps away and the button comes up.
    let held = Point::new(TARGET.x + 340.0, TARGET.y + 50.0);
    TEST_POINTER.set(Some(held));
    TEST_BUTTON.set(true);
    s.driver.send(Message::Moved(s.target, Some(held - GRAB)));
    s.driver.run_for(Duration::from_millis(60));
    assert_eq!(
        s.driver.prev.window_drop.as_ref().map(|drop| drop.source),
        Some(s.target),
        "C's drag is followed"
    );
    TEST_POINTER.set(Some(Point::new(1700.0, 900.0)));
    TEST_BUTTON.set(false);
    assert!(
        s.driver
            .run_until(LIMIT, |driver| driver.prev.window_drop.is_none())
    );
    // Both windows at exactly the same place; the other joins C by its
    // tab bar.
    place(&mut s.driver, s.target, TARGET);
    place(&mut s.driver, s.source, TARGET);
    let on_row = s.on_target(Point::new(200.0, 70.0));
    s.move_on(on_row);
    s.settle();
    s.let_go();
    assert!(
        s.driver
            .run_until(LIMIT, |driver| !driver.prev.windows.contains_key(&s.source)),
        "the other window joined C's"
    );
    assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 2);
    s.driver.run_for(Duration::from_millis(400));

    // Nothing of Cove's stops C's window moving by its top bar.
    let prev = &s.driver.prev;
    assert!(prev.window_drop.is_none(), "no drag left under way");
    assert!(
        prev.window_alphas
            .get(&s.target)
            .is_none_or(|alpha| *alpha >= 0.999),
        "C's window is fully shown"
    );
    assert!(
        !prev
            .motions
            .iter()
            .any(|motion| motion.mover == window_motion::Mover::Window(s.target)),
        "nothing glides or fades C's window"
    );
    assert_ne!(
        prev.customizing_window(),
        Some(s.target),
        "no customising lock"
    );
    assert!(
        !s.driver.pdf(s.target).unwrap().blocks_title_bar_drag(),
        "nothing open in the shown tab turns top-bar dragging off"
    );
    // A new drag of C's window by its top bar is followed.
    let held = Point::new(TARGET.x + 320.0, TARGET.y + 40.0);
    TEST_POINTER.set(Some(held));
    TEST_BUTTON.set(true);
    s.driver.send(Message::Moved(s.target, Some(held - GRAB)));
    s.driver.run_for(Duration::from_millis(60));
    assert_eq!(
        s.driver.prev.window_drop.as_ref().map(|drop| drop.source),
        Some(s.target),
        "C's window is dragged again"
    );
    TEST_BUTTON.set(false);
    assert!(
        s.driver
            .run_until(LIMIT, |driver| driver.prev.window_drop.is_none())
    );
    TEST_POINTER.set(None);
}

#[test]
fn wish_224_window_settles_in_a_blank_pane_without_adding_pages_or_stealing_focus() {
    let mut s = setup("Answer sheet.pdf", None);
    let before = std::fs::read(&s.target_path).unwrap();
    s.driver.send(Message::Pdf(
        s.target_doc,
        pdf_window::Message::ToggleSplitView,
    ));
    let window = &s.driver.prev.windows[&s.target];
    let ticket = window.choosing().unwrap().ticket;
    let vacancy = Rectangle {
        x: s.canvas.width / 2. + 4.,
        width: s.canvas.width / 2. - 4.,
        ..s.canvas
    };
    window.companion_bounds.set(vacancy);
    s.move_on(s.on_target(vacancy.center()));
    wait_for_choice(&mut s.driver, s.target);
    assert_eq!(
        s.driver.prev.window_drop.as_ref().unwrap().over,
        Some(Over::Vacant(ticket))
    );
    assert!(!s.cards_up());
    s.let_go();
    assert_eq!(s.driver.prev.active(s.target), Some(s.target_doc));
    assert_eq!(
        s.driver.prev.windows[&s.target]
            .pair()
            .unwrap()
            .other(s.target_doc),
        Some(s.source_doc)
    );
    assert_eq!(s.pages(s.target), 1);
    assert_eq!(std::fs::read(&s.target_path).unwrap(), before);
    TEST_POINTER.set(None);
}

#[test]
fn wish_224_open_targets_settle_before_page_insertion_and_keep_both_cards() {
    use crate::app::window_drop::Spot;
    let s = setup("Example.pdf", None);
    let pdf = s.driver.prev.windows[&s.target].active_tab();
    assert!(matches!(&pdf.content,Content::Document(d) if d.pdf.is_some()));
    assert_ne!(s.card(true), s.card(false));
    assert_eq!(
        Spot::Card(s.target, DropTarget::OpenInNewTab)
            .settle(s.driver.prev.settings.edge_split_delay)
            .unwrap(),
        Duration::from_millis(160)
    );
    assert_eq!(
        Spot::Card(s.target, DropTarget::AddToThisPdf)
            .settle(s.driver.prev.settings.edge_split_delay)
            .unwrap(),
        Duration::from_millis(240)
    );
    assert_eq!(Fade::IN, 0.10);
    assert_eq!(Fade::OUT, 0.08);
    assert_eq!(prev::drag_preview_macos::FLIGHT_SECONDS, 0.19);
}

// The visible insertion line is itself a choice. Moving between gaps or
// holding at an auto-scrolling edge must not restart a canvas-card timer.
#[test]
fn pages_sidebar_window_can_release_on_the_first_frame_after_switching_gaps() {
    let mut s = setup("Source.pdf", None);
    let before = std::fs::read(&s.source_path).unwrap();
    s.driver
        .edit(s.target, fill(&s.target_path, "Keep on original"));
    s.move_on(s.card(true));
    assert!(s.cards_up());
    s.move_on(s.on_target(Point::new(18., s.canvas.y + 48.)));
    assert!(!s.cards_up());
    let top = Point::new(115., s.canvas.y + 56.);
    s.move_on(s.on_target(top));
    let drop = s.driver.prev.window_drop.as_ref().unwrap();
    assert!(
        drop.chosen,
        "the gap must work as soon as its line is shown"
    );
    assert!(matches!(
        drop.spot,
        Some((window_drop::Spot::Card(_, DropTarget::PagesGap(0)), _))
    ));
    s.let_go();
    let target = s.target;
    assert!(s.driver.run_until(LIMIT, |d| {
        d.pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|v| v.page_count() == 2 && !v.page_change_pending())
    }));
    s.save_target();
    assert!(
        fields_on_disk(&s.target_path, 1)
            .iter()
            .any(|(_, v)| v == "Keep on original")
    );
    assert_eq!(page_count_on_disk(&s.target_path), 2);
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
    TEST_POINTER.set(None);
}

#[cfg(target_os = "macos")]
#[test]
fn split_edge_background_tab_uses_the_visible_document_for_commands() {
    let mut s = setup("Background.pdf", None);
    let (front_path, front) = second_tab(&mut s);
    let id = s.source;
    let other = s.source_doc;
    let win = &s.driver.prev.windows[&id];
    let before = std::fs::read(&s.source_path).unwrap();
    win.strip.bounds.set(Some(Rectangle::new(
        Point::new(0., 54.),
        Size::new(win.size.width, 36.),
    )));
    s.driver.pdf(id).unwrap().lay_out_canvas(s.canvas);
    let side = Point::new(75., 340.);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let hover = s.driver.prev.carry_tab(id, other, Some(side), Vector::ZERO);
    s.driver.add(hover);
    assert!(s.driver.prev.chosen_edge(id).is_some());
    let task = s
        .driver
        .prev
        .drag_tab_out(id, other, Point::new(60., 72.), side);
    s.driver.add(task);
    let win = &s.driver.prev.windows[&id];
    assert_eq!(win.active_tab().id, front);
    assert_eq!(win.pair().and_then(|p| p.other(front)), Some(other));
    assert!(!win.comparison(id).unwrap().left_active);
    s.driver.edit(id, fill(&front_path, "Visible"));
    s.driver.send(Message::Perform(id, Action::Save));
    assert!(
        s.driver
            .run_until(LIMIT, |d| d.prev.save_state(front) == SaveState::Saved)
    );
    assert!(
        fields_on_disk(&front_path, 0)
            .iter()
            .any(|(_, v)| v == "Visible")
    );
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
}

#[cfg(target_os = "macos")]
#[test]
fn split_edge_takes_a_single_window_after_the_hint_and_keeps_the_receiver_active() {
    let mut s = setup("Key on the right.pdf", None);
    let target = s.target;
    let left = s.target_doc;
    let right = s.source_doc;
    let before = std::fs::read(&s.source_path).unwrap();
    s.move_on(s.card(true));
    s.move_on(s.on_target(Point::new(s.canvas.width - 22., 340.)));
    assert!(s.driver.prev.chosen_edge(target).is_none());
    assert!(s.driver.pdf(target).unwrap().has_canvas_drop_overlay());
    wait_for_choice(&mut s.driver, target);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    s.let_go();
    assert_eq!(s.driver.prev.active(target), Some(left));
    let win = &s.driver.prev.windows[&target];
    assert_eq!(win.pair().and_then(|p| p.other(left)), Some(right));
    let split = win.comparison(target).unwrap();
    assert!(split.left_active);
    assert_eq!(split.orientation, settings::SplitOrientation::Vertical);
    assert_eq!(split.ratio, 0.5);
    assert!(!split.linked);
    assert!(s.driver.prev.chosen_edge(target).is_none());
    assert_eq!(s.pages(target), 1);
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
}

#[cfg(target_os = "macos")]
#[test]
fn split_edge_finder_prefers_the_sidebar_and_interprets_the_confirmed_side_only() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    let mut s = setup("Practice.pdf", None);
    let target = s.target;
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let surface = 22801;
    s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
    let incoming = student(s.target_path.parent().unwrap(), &s.source_path, "Left.pdf");
    let send = |d: &mut Driver, event: DragEvent, file_count| {
        let task = d.prev.handle_surface_drag(
            event,
            surface,
            DragPayloadInfo {
                file_count,
                is_single_image: false,
            },
        );
        d.add(task);
    };
    let y = f64::from(s.canvas.center_y());
    let enter = |x| DragEvent::Entered {
        surface,
        x,
        y,
        accepted: true,
    };
    let to = |x| DragEvent::Moved {
        surface,
        x,
        y,
    };
    let release = |x| DragEvent::Dropped {
        surface,
        x,
        y,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: prev::drag::uri_list(&incoming),
        action: prev::drag::Action::Copy,
    };
    let right = f64::from(s.canvas.width - 21.);
    send(&mut s.driver, enter(right), 2);
    assert!(s.driver.prev.chosen_edge(target).is_none());
    send(&mut s.driver, DragEvent::Left { surface }, 2);
    let mut shifted = s.canvas;
    shifted.x = 220.;
    shifted.width -= shifted.x;
    s.driver.pdf(target).unwrap().lay_out_canvas(shifted);
    send(&mut s.driver, enter(238.), 1);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    send(&mut s.driver, DragEvent::Left { surface }, 1);
    s.driver.pdf(target).unwrap().lay_out_canvas(s.canvas);
    send(&mut s.driver, enter(right), 1);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    send(&mut s.driver, to(25.), 1);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    assert!(!s.driver.pdf(target).unwrap().drops_on_pages(25., y as f32));
    send(&mut s.driver, to(right), 1);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    assert!(s.driver.pdf(target).unwrap().sidebar_drop_gap().is_none());
    send(&mut s.driver, release(85.), 1);
    assert!(s.driver.prev.windows[&target].comparison_state.is_none());
    assert!(s.driver.prev.chosen_edge(target).is_none());
    assert_eq!(s.pages(target), 1);
    send(&mut s.driver, enter(25.), 1);
    assert!(s.driver.prev.chosen_edge(target).is_some());
    assert!(s.driver.pdf(target).unwrap().has_canvas_drop_overlay());
    send(&mut s.driver, release(25.), 1);
    assert!(s.driver.run_until(LIMIT, |d| {
        d.prev.windows[&target].comparison(target).is_some()
    }));
    let win = &s.driver.prev.windows[&target];
    let split = win.comparison(target).unwrap();
    assert_eq!(win.active_tab().id, s.target_doc);
    assert!(!split.left_active);
    assert_eq!(split.orientation, settings::SplitOrientation::Vertical);
    assert_eq!(split.ratio, 0.5);
    assert_eq!(s.pages(target), 1);
    assert!(s.driver.prev.chosen_edge(target).is_none());
}

#[test]
fn pages_sidebar_finder_file_preserves_the_receivers_grade_and_the_donor_bytes() {
    use prev::dnd::DragEvent;
    let mut s = setup("Finder example.pdf", None);
    let before = std::fs::read(&s.source_path).unwrap();
    let target = s.target;
    let surface = 23301;
    s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
    s.driver
        .edit(target, fill(&s.target_path, "Original first"));
    let drag = |event| Message::External(External::Drag(event));
    s.driver.send(drag(DragEvent::Entered {
        surface,
        x: 21.,
        y: 160.,
        accepted: true,
    }));
    s.driver.send(drag(DragEvent::Moved {
        surface,
        x: 121.,
        y: 490.,
    }));
    let pdf = s.driver.pdf(target).unwrap();
    assert!(pdf.drops_on_pages(121., 490.));
    assert!(!pdf.has_canvas_drop_overlay());
    s.driver.send(drag(DragEvent::Dropped {
        surface,
        x: 121.,
        y: 490.,
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: prev::drag::uri_list(&s.source_path),
        action: prev::drag::Action::Copy,
    }));
    assert!(s.driver.run_until(LIMIT, |d| {
        d.pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|v| v.page_count() == 2 && !v.page_change_pending())
    }));
    s.save_target();
    assert!(
        fields_on_disk(&s.target_path, 0)
            .iter()
            .any(|(_, v)| v == "Original first")
    );
    assert!(
        fields_on_disk(&s.target_path, 1)
            .iter()
            .all(|(_, v)| v.is_empty())
    );
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
    assert_eq!(s.driver.prev.windows[&target].tabs.len(), 1);
}

#[test]
fn pages_sidebar_takes_another_tab_in_this_window_or_another_without_moving_it() {
    for own in [false, true] {
        let mut s = setup("Old sheet.pdf", None);
        let (path, doc) = second_tab(&mut s);
        let before = std::fs::read(&path).unwrap();
        let receiver = if own { s.source } else { s.target };
        let original = if own { s.source_doc } else { s.target_doc };
        let receiver_path = if own { &s.source_path } else { &s.target_path };
        s.driver
            .send(Message::Strip(s.source, StripMessage::Select(s.source_doc)));
        s.driver.edit(receiver, fill(receiver_path, "Keep me here"));
        s.driver.send(Message::Pdf(
            original,
            pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
        ));
        let local = Point::new(104., 187.);
        let at = if own {
            local
        } else {
            s.on_target(local) - Vector::new(s.home.x, s.home.y)
        };
        s.driver.send(Message::Strip(
            s.source,
            StripMessage::Carry {
                doc,
                at: Some(at),
                grab: Vector::new(90., 10.),
            },
        ));
        next_drag_frame(&mut s.driver);
        let drop = s.driver.prev.window_drop.as_ref().unwrap();
        assert_eq!(drop.armed, Some(receiver), "own={own}");
        assert!(
            drop.chosen,
            "tab drop must follow the insertion line, own={own}"
        );
        assert!(s.driver.prev.new_window_card.is_none());
        s.driver.send(Message::Strip(
            s.source,
            StripMessage::DragOut {
                doc,
                from: Point::new(306., 66.),
                to: at,
            },
        ));
        assert!(
            s.driver.run_until(LIMIT, |d| d
                .pdf(receiver)
                .and_then(PdfWindow::viewer)
                .is_some_and(|v| v.page_count() == 2 && !v.page_change_pending())),
            "own={own}"
        );
        assert_eq!(s.driver.prev.doc(receiver), original);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        s.driver.send(Message::Perform(receiver, Action::Save));
        assert!(
            s.driver
                .run_until(LIMIT, |d| d.prev.save_state(original) == SaveState::Saved)
        );
        assert!(
            fields_on_disk(receiver_path, 1)
                .iter()
                .any(|(_, v)| v == "Keep me here")
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_split_edge_every_source_obeys_the_same_deadline_and_slot() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    use settings::{
        EdgeSplitDelay::{BriefHold, Instant, Off},
        SplitOrientation::{Horizontal, Vertical},
    };
    let tick = Duration::from_nanos(1);
    let hold = BriefHold.duration().unwrap();
    assert_eq!(hold, Duration::from_millis(380));
    for source in ["Finder", "tab", "window"] {
        for (orientation, first) in [
            (Vertical, true),
            (Vertical, false),
            (Horizontal, true),
            (Horizontal, false),
        ] {
            for (delay, elapsed, ready) in [
                (BriefHold, hold - tick, false),
                (BriefHold, hold + tick, true),
                (Instant, Duration::ZERO, true),
                (Off, hold + Duration::from_secs(1), false),
            ] {
                let mut s = setup("Companion.pdf", None);
                let mut id = s.target;
                let carried = s.source_doc;
                let area = s.canvas;
                let at = match (orientation, first) {
                    (Vertical, true) => Point::new(74., area.center_y()),
                    (Vertical, false) => Point::new(area.width - 20., area.center_y()),
                    (Horizontal, true) => Point::new(area.center_x(), area.y + 18.),
                    (Horizontal, false) => Point::new(area.center_x(), area.y + area.height - 18.),
                };
                let surface = 23001;
                let info = DragPayloadInfo {
                    file_count: 1,
                    is_single_image: false,
                };
                let (x, y) = (f64::from(at.x), f64::from(at.y));
                let start = std::time::Instant::now();
                paired::TEST_EDGE_TIME.set(Some(start));
                s.driver.prev.settings.edge_split_delay = delay;
                match source {
                    "Finder" => {
                        s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
                        let task = s.driver.prev.handle_surface_drag(
                            DragEvent::Entered {
                                accepted: true,
                                surface,
                                x,
                                y,
                            },
                            surface,
                            info,
                        );
                        s.driver.add(task);
                    }
                    "tab" => {
                        second_tab(&mut s);
                        id = s.source;
                        s.driver.prev.windows[&id]
                            .strip
                            .bounds
                            .set(Some(Rectangle::new(
                                Point::new(0., 54.),
                                Size::new(area.width, 36.),
                            )));
                        s.driver.pdf(id).unwrap().lay_out_canvas(area);
                        let task = s.driver.prev.carry_tab(id, carried, Some(at), Vector::ZERO);
                        s.driver.add(task);
                    }
                    _ => s.move_on(s.on_target(at)),
                }
                let owner = s.driver.prev.active(id).unwrap();
                let tabs = s.driver.prev.windows[&id].tabs.len();
                paired::TEST_EDGE_TIME.set(Some(start + elapsed));
                if delay == Off {
                    assert!(s.driver.prev.windows[&id].file_split.is_none());
                    assert!(!matches!(
                        s.driver.prev.window_drop.as_ref().and_then(|d| d.over),
                        Some(window_drop::Over::Edge(..))
                    ));
                } else if source == "window" {
                    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
                    s.driver.send(Message::WindowDropTick(serial));
                } else {
                    let token = s.driver.prev.windows[&id]
                        .file_split
                        .expect("edge hold")
                        .generation;
                    s.driver.send(Message::EdgeWake(id, token.wrapping_sub(1)));
                    assert_eq!(s.driver.prev.chosen_edge(id).is_some(), delay == Instant);
                    s.driver.send(Message::EdgeWake(id, token));
                }
                assert_eq!(
                    s.driver.prev.chosen_edge(id).is_some(),
                    ready,
                    "{source} {at:?} {elapsed:?}"
                );
                match source {
                    "Finder" => {
                        let incoming = student(
                            s.target_path.parent().unwrap(),
                            &s.source_path,
                            "Incoming.pdf",
                        );
                        let task = s.driver.prev.handle_surface_drag(
                            DragEvent::Dropped {
                                surface,
                                x,
                                y,
                                mime: prev::dnd::URI_LIST_MIME.into(),
                                data: prev::drag::uri_list(&incoming),
                                action: prev::drag::Action::Copy,
                            },
                            surface,
                            info,
                        );
                        s.driver.add(task);
                    }
                    "tab" => {
                        let task =
                            s.driver
                                .prev
                                .drag_tab_out(id, carried, Point::new(60., 72.), at);
                        s.driver.add(task);
                    }
                    _ => s.let_go(),
                }
                paired::TEST_EDGE_TIME.set(None);
                assert!(s.driver.prev.chosen_edge(id).is_none());
                if delay == Off {
                    // Usual open/tear-off actions still work, only the
                    // edge target and split action are disabled.
                    assert!(
                        s.driver
                            .prev
                            .windows
                            .values()
                            .all(|w| w.comparison_state.is_none())
                    );
                    assert_eq!(s.pages(id), 1);
                    TEST_POINTER.set(None);
                    TEST_BUTTON.set(false);
                    continue;
                }
                if ready {
                    assert!(
                        s.driver
                            .run_until(LIMIT, |d| d.prev.windows[&id].comparison(id).is_some()),
                        "{source} {at:?}"
                    );
                    let split = s.driver.prev.windows[&id].comparison(id).unwrap();
                    assert_eq!(split.orientation, orientation);
                    assert_eq!(split.left_active, !first);
                } else {
                    let win = &s.driver.prev.windows[&id];
                    assert!(win.comparison_state.is_none());
                    assert_eq!(win.tabs.len(), tabs);
                    assert_eq!(s.pages(id), 1);
                    assert_eq!(s.driver.prev.locate(carried).unwrap().0, s.source);
                }
                assert_eq!(s.driver.prev.active(id), Some(owner));
                TEST_POINTER.set(None);
                TEST_BUTTON.set(false);
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn split_edge_cancellation_invalidates_a_stationary_finder_wake_and_release() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    for cancel in ["left", "escape", "end", "unfocused"] {
        let mut s = setup("No merge.pdf", None);
        let id = s.target;
        let surface = 23214;
        s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
        let info = DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        };
        let (x, y) = (f64::from(s.canvas.width - 10.), 380.);
        let task = s.driver.prev.handle_surface_drag(
            DragEvent::Entered {
                surface,
                x,
                y,
                accepted: true,
            },
            surface,
            info,
        );
        s.driver.add(task);
        let token = s.driver.prev.windows[&id].file_split.unwrap().generation;
        match cancel {
            "left" => {
                let task =
                    s.driver
                        .prev
                        .handle_surface_drag(DragEvent::Left { surface }, surface, info);
                s.driver.add(task);
            }
            "escape" => s.driver.send(Message::EscapeCaptured(id)),
            "end" => s
                .driver
                .send(Message::External(External::Drag(DragEvent::SourceEnded {
                    action: None,
                }))),
            _ => s.driver.send(Message::WindowUnfocused(id)),
        }
        paired::TEST_EDGE_TIME.set(Some(std::time::Instant::now() + Duration::from_secs(1)));
        s.driver.send(Message::EdgeWake(id, token));
        assert!(s.driver.prev.chosen_edge(id).is_none());
        let task = s.driver.prev.handle_surface_drag(
            DragEvent::Dropped {
                surface,
                x,
                y,
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&s.source_path),
                action: prev::drag::Action::Copy,
            },
            surface,
            info,
        );
        s.driver.add(task);
        assert!(s.driver.prev.windows[&id].comparison_state.is_none());
        assert_eq!(s.driver.prev.windows[&id].tabs.len(), 1);
        paired::TEST_EDGE_TIME.set(None);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn split_menu_follows_the_foreground_window() {
    use settings::SplitOrientation::Horizontal;
    let mut s = setup("Compare.pdf", None);
    let task = s
        .driver
        .prev
        .show_split(s.target_doc, Some(Horizontal))
        .unwrap();
    s.driver.add(task);
    for id in [s.target, s.source, s.target] {
        s.driver.send(Message::WindowFocused(id));
        assert_eq!(
            s.driver.prev.menu_state().split_active,
            (id == s.target).then_some(Horizontal)
        );
    }
    s.driver
        .send(Message::External(External::Menu(Action::ToggleSplitView)));
    assert_eq!(s.driver.prev.menu_state().split_active, None);
    assert!(s.driver.prev.windows[&s.target].comparison_state.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_leaving_the_edge_cards_and_vacancy_clears_the_target() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    let mut s = setup("Dropped.pdf", None);
    let id = s.target;
    let surface = 23710;
    s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let send = |s: &mut Setup, event| {
        let task = s.driver.prev.handle_surface_drag(event, surface, info);
        s.driver.add(task);
    };
    let edge = f64::from(s.canvas.width - 12.);
    send(
        &mut s,
        DragEvent::Entered {
            surface,
            accepted: true,
            x: edge,
            y: 333.,
        },
    );
    let generation = s.driver.prev.windows[&id].file_split.unwrap().generation;
    assert!(s.driver.prev.chosen_edge(id).is_some());
    let (add, open) = pdf_window::drop_card_bounds(s.canvas);
    for card in [add, open] {
        send(
            &mut s,
            DragEvent::Moved {
                surface,
                x: card.center_x().into(),
                y: card.center_y().into(),
            },
        );
        s.driver.send(Message::EdgeWake(id, generation));
        assert!(s.driver.prev.chosen_edge(id).is_none());
        assert!(s.cards_up());
        send(&mut s, DragEvent::Left { surface });
        let win = &s.driver.prev.windows[&id];
        assert!(!win.drag_hover && !win.drag_accepted && win.file_split.is_none());
        assert!(!s.cards_up());
        assert!(s.driver.pdf(id).unwrap().sidebar_drop_gap().is_none());
        send(
            &mut s,
            DragEvent::Entered {
                surface,
                accepted: true,
                x: edge,
                y: 333.,
            },
        );
    }
    send(&mut s, DragEvent::Left { surface });
    s.driver.send(Message::Pdf(
        s.target_doc,
        pdf_window::Message::ToggleSplitView,
    ));
    let vacancy = Rectangle {
        x: s.canvas.width / 2. + 4.,
        width: s.canvas.width / 2. - 4.,
        ..s.canvas
    };
    s.driver.prev.windows[&id].companion_bounds.set(vacancy);
    send(
        &mut s,
        DragEvent::Entered {
            surface,
            accepted: true,
            x: vacancy.center_x().into(),
            y: vacancy.center_y().into(),
        },
    );
    assert!(s.driver.prev.windows[&id].choosing().unwrap().hovering);
    send(&mut s, DragEvent::Left { surface });
    assert!(!s.driver.prev.windows[&id].choosing().unwrap().hovering);
    assert!(s.driver.prev.windows[&id].strip.incoming().is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_a_quick_trip_off_the_edge_restarts_the_hold() {
    let mut s = setup("Side.pdf", None);
    let edge = s.on_target(Point::new(s.canvas.width - 14., 340.));
    let now = std::time::Instant::now();
    paired::TEST_EDGE_TIME.set(Some(now));
    s.move_to(edge);
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(379)));
    s.move_to(s.card(true));
    s.move_to(edge);
    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(381)));
    s.driver.send(Message::WindowDropTick(serial));
    assert!(s.driver.prev.chosen_edge(s.target).is_none());
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(759)));
    s.driver.send(Message::WindowDropTick(serial));
    assert!(s.driver.prev.chosen_edge(s.target).is_some());
    s.move_to(s.card(false));
    assert!(s.driver.prev.chosen_edge(s.target).is_none());
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    paired::TEST_EDGE_TIME.set(None);
    s.let_go();
    TEST_POINTER.set(None);
    assert!(s.driver.prev.windows[&s.target].comparison_state.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_torn_tab_and_window_cancel_off_a_previously_settled_card() {
    for tab in [true, false] {
        let mut s = setup("Do not move.pdf", None);
        let doc = s.source_doc;
        if tab {
            second_tab(&mut s);
        }
        let home = s.home;
        let local = |p: Point| p - Vector::new(home.x, home.y);
        let card = s.card(false);
        let blank = s.on_target(s.canvas.center());
        if tab {
            let task = s.driver.prev.carry_tab(s.source, doc, Some(local(card)), Vector::ZERO);
            s.driver.add(task);
            TEST_POINTER.set(Some(card));
            TEST_BUTTON.set(true);
            next_drag_frame(&mut s.driver);
        } else {
            s.move_on(card);
        }
        s.settle();
        assert!(s.driver.prev.window_drop.as_ref().unwrap().chosen);
        if tab {
            TEST_POINTER.set(Some(blank));
            let task = s.driver.prev.carry_tab(s.source, doc, Some(local(blank)), Vector::ZERO);
            s.driver.add(task);
            assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
            let task = s.driver.prev.drag_tab_out(s.source, doc, Point::new(60., 72.), local(blank));
            s.driver.add(task);
        } else {
            s.move_on(blank);
            assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
            s.let_go();
        }
        assert_eq!(s.driver.prev.windows.len(), 2);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
        assert!(s.driver.prev.windows[&s.target].comparison_state.is_none());
        assert_eq!(s.pages(s.target), 1);
        TEST_POINTER.set(None);
        TEST_BUTTON.set(false);
    }
}

#[test]
fn ui_invariant_off_target_torn_tab_on_another_title_bar_stays_home() {
    for single in [false, true] {
        let mut s = setup("Stay here.pdf", None);
        if !single {
            second_tab(&mut s);
        }
        let doc = s.source_doc;
        let origin = Vector::new(s.home.x, s.home.y);
        let title = s.on_target(Point::new(500., 22.)) - origin;
        for at in [s.card(false) - origin, title] {
            let task = s
                .driver
                .prev
                .carry_tab(s.source, doc, Some(at), Vector::ZERO);
            s.driver.add(task);
            if at != title {
                s.settle();
                assert!(s.cards_up());
            }
        }
        assert!(s.driver.prev.window_drop.as_ref().unwrap().over.is_none());
        let task = s
            .driver
            .prev
            .drag_tab_out(s.source, doc, Point::new(60., 72.), title);
        assert_eq!(s.driver.prev.windows.len(), 2);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        if let Some(mut actions) = iced_runtime::task::into_stream(task) {
            use iced::futures::{FutureExt, StreamExt};
            while let Some(Some(action)) = actions.next().now_or_never() {
                assert!(!matches!(
                    action,
                    iced_runtime::Action::Window(iced_runtime::window::Action::Move(..))
                ));
            }
        }
        assert!(!s.cards_up());
    }
}

#[test]
fn ui_invariant_off_target_window_needs_a_fresh_pointer_on_release() {
    for release in [None, Some(Point::new(500., 122.))] {
        let mut s = setup("Stay separate.pdf", None);
        s.move_on(s.card(false));
        s.settle();
        TEST_POINTER.set(release);
        s.let_go();
        TEST_POINTER.set(None);
        assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);
        assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
        assert!(!s.cards_up());
    }
}

/// The point of `area` (a window's document area) on its `orientation`
/// split spot, the first (left or top) side or the second.
#[cfg(target_os = "macos")]
fn edge_point(area: Rectangle, orientation: settings::SplitOrientation, first: bool) -> Point {
    use settings::SplitOrientation::{Horizontal, Vertical};
    match (orientation, first) {
        (Vertical, true) => Point::new(area.x + 74., area.center_y()),
        (Vertical, false) => Point::new(area.x + area.width - 20., area.center_y()),
        (Horizontal, true) => Point::new(area.center_x(), area.y + 18.),
        (Horizontal, false) => Point::new(area.center_x(), area.y + area.height - 18.),
    }
}

#[cfg(target_os = "macos")]
const EVERY_EDGE: [(settings::SplitOrientation, bool); 4] = [
    (settings::SplitOrientation::Vertical, true),
    (settings::SplitOrientation::Vertical, false),
    (settings::SplitOrientation::Horizontal, true),
    (settings::SplitOrientation::Horizontal, false),
];

/// A document of `format` for the window dragged onto Student B's form.
#[cfg(target_os = "macos")]
fn sample(format: &str) -> (String, Option<Vec<u8>>) {
    match format {
        "pdf" => ("Student A.pdf".into(), None),
        "md" => ("Notes.md".into(), Some(b"# Notes\n\nGraded in Cove.\n".to_vec())),
        "png" => {
            let mut bytes = std::io::Cursor::new(Vec::new());
            ::image::RgbaImage::from_pixel(150, 100, ::image::Rgba([200, 30, 30, 255]))
                .write_to(&mut bytes, ::image::ImageFormat::Png)
                .unwrap();
            ("Lab photo.png".into(), Some(bytes.into_inner()))
        }
        "svg" => (
            "Diagram.svg".into(),
            Some(
                br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="#c84"/></svg>"##
                    .to_vec(),
            ),
        ),
        _ => unreachable!(),
    }
}

/// How many tabs across every window show `path`.
fn tabs_showing(driver: &Driver, path: &Path) -> usize {
    driver
        .prev
        .windows
        .values()
        .flat_map(|window| window.tabs.iter())
        .filter(|tab| {
            matches!(&tab.content, Content::Document(d) if d.shown_path() == path)
        })
        .count()
}

/// Wish 276: "all files and windows should be able to do this if they
/// cant." A window holding two PDFs, dragged by its top bar onto any of
/// another window's four split spots, opens the one it shows on that side;
/// its other tab comes along behind the split, the emptied window goes, and
/// no page is added to any file.
#[cfg(target_os = "macos")]
#[test]
fn wish_276_a_window_of_several_tabs_splits_on_every_edge_keeping_every_tab() {
    for (orientation, first) in EVERY_EDGE {
        let mut s = setup("Student A.pdf", None);
        let (second_path, second) = second_tab(&mut s);
        let shown = s.driver.prev.active(s.source).unwrap();
        let other = if shown == second { s.source_doc } else { second };
        let before: Vec<_> = [&s.source_path, &second_path, &s.target_path]
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
        let start = std::time::Instant::now();
        paired::TEST_EDGE_TIME.set(Some(start));
        let at = edge_point(s.canvas, orientation, first);
        s.move_on(s.on_target(at));
        let over = s.driver.prev.window_drop.as_ref().and_then(|drop| drop.over);
        assert!(
            matches!(over, Some(window_drop::Over::Edge(id, _)) if id == s.target),
            "{orientation:?} {first}: a two-tab window is over the split spot, got {over:?}"
        );
        assert!(s.driver.prev.split_rails(s.target).is_some(), "the spots show");
        let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
        s.driver.send(Message::WindowDropTick(serial));
        assert!(s.driver.prev.chosen_edge(s.target).is_some(), "the spot is chosen");
        s.let_go();
        let target = s.target;
        assert!(
            s.driver
                .run_until(LIMIT, |d| d.prev.windows[&target].comparison(target).is_some()),
            "{orientation:?} {first}: Split View opens"
        );
        let orientation_now = s.driver.prev.windows[&target].comparison(target).unwrap().orientation;
        assert_eq!(orientation_now, orientation);
        assert_eq!(s.driver.prev.locate(shown).unwrap().0, target, "the shown tab splits");
        assert_eq!(s.driver.prev.locate(other).unwrap().0, target, "the other tab comes along");
        assert!(
            s.driver.run_until(LIMIT, |d| !d.prev.windows.contains_key(&s.source)),
            "the emptied window goes"
        );
        for path in [&s.source_path, &second_path, &s.target_path] {
            assert_eq!(tabs_showing(&s.driver, path), 1, "{} open once", path.display());
        }
        let after: Vec<_> = [&s.source_path, &second_path, &s.target_path]
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        assert_eq!(before, after, "no file is written");
        paired::TEST_EDGE_TIME.set(None);
        TEST_POINTER.set(None);
        TEST_BUTTON.set(false);
    }
}

/// Wish 276: "why cant i drag the title like the rest of files to open a
/// side or top split view?" A PDF, Markdown, photo or drawing window's
/// title dragged over another Cove window is Cove's own file drag; the four
/// split spots come up for it as for a file from Finder. Let go on one, the
/// tab itself moves beside (the file is never opened a second time), and
/// wish 275's plus shows only once the spot has come up.
#[cfg(target_os = "macos")]
#[test]
fn wish_276_a_title_dragged_onto_a_split_spot_moves_that_tab_beside() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    for format in ["pdf", "md", "png", "svg"] {
        for (orientation, first) in EVERY_EDGE {
            let (name, bytes) = sample(format);
            let mut s = setup(&name, bytes);
            let target = s.target;
            let carried = s.source_doc;
            if format == "pdf" {
                // Wish 279: the same four targets beside the Pages sidebar.
                s.driver.prev.windows.get_mut(&target).unwrap().size = Size::new(865., 660.);
                s.driver.send(Message::Pdf(
                    s.target_doc,
                    pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
                ));
                s.canvas = Rectangle::new(Point::new(220., 92.), Size::new(645., 568.));
                let pdf = s.driver.pdf(target).unwrap();
                assert_eq!(pdf.sidebar(), Some(pdf_window::Sidebar::Thumbnails));
                pdf.lay_out_canvas(s.canvas);
            }
            assert!(
                s.driver.prev.tab(carried).is_some_and(Tab::can_share_pane),
                "{format}: can share a side"
            );
            s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::BriefHold;
            let start = std::time::Instant::now();
            paired::TEST_EDGE_TIME.set(Some(start));
            // The source's title drag is under way, as macOS starts it.
            s.driver.prev.drag_origin = Some(carried);
            s.driver.prev.drag_whole = true;
            let surface = 27601;
            s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
            let info = DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            };
            let at = edge_point(s.canvas, orientation, first);
            let (x, y) = (f64::from(at.x), f64::from(at.y));
            let task = s.driver.prev.handle_surface_drag(
                DragEvent::Entered { accepted: true, surface, x, y },
                surface,
                info,
            );
            s.driver.add(task);
            let case = format!("{format} {orientation:?} {first}");
            assert!(
                s.driver.prev.windows[&target].file_split.is_some(),
                "{case}: the spot starts coming up for the title drag"
            );
            assert!(!prev::dnd::surface_takes_drop(surface), "{case}: no plus yet");
            paired::TEST_EDGE_TIME.set(Some(start + Duration::from_millis(400)));
            let token = s.driver.prev.windows[&target].file_split.unwrap().generation;
            s.driver.send(Message::EdgeWake(target, token));
            let task = s.driver.prev.handle_surface_drag(
                DragEvent::Moved { surface, x, y },
                surface,
                info,
            );
            s.driver.add(task);
            assert!(s.driver.prev.chosen_edge(target).is_some(), "{case}: chosen");
            assert!(prev::dnd::surface_takes_drop(surface), "{case}: the plus shows");
            let task = s.driver.prev.handle_surface_drag(
                DragEvent::Dropped {
                    surface,
                    x,
                    y,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&s.source_path),
                    action: prev::drag::Action::Copy,
                },
                surface,
                info,
            );
            s.driver.add(task);
            assert!(!prev::dnd::surface_takes_drop(surface), "{case}: forgotten once let go");
            assert!(
                s.driver
                    .run_until(LIMIT, |d| d.prev.windows[&target].comparison_state.is_some()
                        && d.prev.locate(carried).is_some_and(|(id, _)| id == target)),
                "{case}: the dragged tab itself moves beside"
            );
            assert_eq!(tabs_showing(&s.driver, &s.source_path), 1, "{case}: opened once");
            assert!(
                s.driver.run_until(LIMIT, |d| !d.prev.windows.contains_key(&s.source)),
                "{case}: its emptied window goes"
            );
            s.driver.send(Message::External(External::Drag(DragEvent::SourceEnded {
                action: Some(prev::drag::Action::Copy),
            })));
            assert!(!s.driver.prev.drag_whole && s.driver.prev.drag_origin.is_none());
            paired::TEST_EDGE_TIME.set(None);
        }
    }
}

/// Wish 276: only a drag started from a document's title carries the whole
/// tab. A page dragged from the same PDF, or a title drag whose start was
/// refused, never does.
#[cfg(target_os = "macos")]
#[test]
fn wish_276_only_a_title_drag_carries_the_whole_tab() {
    let mut s = setup("Student A.pdf", None);
    let doc = s.source_doc;
    s.driver.send(Message::Pdf(doc, pdf_window::Message::DragDocumentTitle));
    // No real drag starts headless: nothing is carried.
    assert!(s.driver.prev.drag_origin.is_none() && !s.driver.prev.drag_whole);
    // The next message of that document forgets the title press, so a
    // drag it starts (pages, a picture, text) is not the whole document.
    s.driver.send(Message::Pdf(doc, pdf_window::Message::CloseNamePopover));
    assert_eq!(s.driver.prev.title_press, None);
    // A page drag from another window never splits a window here.
    s.driver.prev.drag_origin = Some(doc);
    s.driver.prev.drag_whole = false;
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), None);
    s.driver.prev.drag_whole = true;
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), Some(doc));
    assert_eq!(s.driver.prev.carried_by_title(s.target, true), None, "pages are not the tab");
    assert_eq!(s.driver.prev.carried_by_title(s.source, false), Some(doc), "This Document Again");
    s.driver.prev.windows.get_mut(&s.source).unwrap().show_fullscreen(true);
    assert_eq!(s.driver.prev.carried_by_title(s.source, false), Some(doc));
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), None);
    s.driver.prev.drag_origin = None;
    s.driver.prev.drag_whole = false;
}

/// Wish 275: "the green plus of a file preview that shows but
/// shouldnt be so the user incorrectly assumes it is adding to
/// something". A Finder file over a PDF window: no plus over the top bar,
/// the page away from the cards or a split spot that has not come up; the
/// plus over Add to This PDF and Open in New Tab, and gone once it leaves.
#[cfg(target_os = "macos")]
#[test]
fn wish_275_finder_file_shows_the_plus_only_over_what_takes_it() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
    let mut s = setup("Student A.pdf", None);
    let target = s.target;
    let surface = 27501;
    s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::BriefHold;
    paired::TEST_EDGE_TIME.set(Some(std::time::Instant::now()));
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let send = |s: &mut Setup, event: DragEvent| {
        let task = s.driver.prev.handle_surface_drag(event, surface, info);
        s.driver.add(task);
        prev::dnd::surface_takes_drop(surface)
    };
    let to = |at: Point| DragEvent::Moved {
        surface,
        x: f64::from(at.x),
        y: f64::from(at.y),
    };
    let bar = Point::new(s.canvas.center_x() + 140., 24.);
    assert!(
        !send(&mut s, DragEvent::Entered { accepted: true, surface, x: f64::from(bar.x), y: f64::from(bar.y) }),
        "no plus entering over the top bar"
    );
    assert!(!send(&mut s, to(bar)), "no plus over the top bar");
    let (add, open) = pdf_window::drop_card_bounds(s.canvas);
    assert!(send(&mut s, to(add.center())), "the plus over Add to This PDF");
    assert!(send(&mut s, to(open.center())), "the plus over Open in New Tab");
    // A point of the page beside the cards, clear of every split spot.
    let blank = [0.25f32, 0.35, 0.65, 0.75]
        .into_iter()
        .flat_map(|fx| [0.3f32, 0.7].map(|fy| (fx, fy)))
        .map(|(fx, fy)| Point::new(s.canvas.x + s.canvas.width * fx, s.canvas.y + s.canvas.height * fy))
        .find(|&p| {
            !add.contains(p)
                && !open.contains(p)
                && s.driver.prev.windows[&target].split_edge(p, false).is_none()
                && p.x > pdf_window::PAGES_REVEAL_WIDTH + 10.
        })
        .expect("a blank point of the page");
    assert!(!send(&mut s, to(blank)), "no plus over the page away from the cards");
    let edge = edge_point(s.canvas, settings::SplitOrientation::Vertical, false);
    assert!(!send(&mut s, to(edge)), "no plus while the split spot is still coming up");
    assert!(send(&mut s, to(open.center())), "the plus again over a card");
    assert!(!send(&mut s, DragEvent::Left { surface }), "no plus once the drag leaves");
    paired::TEST_EDGE_TIME.set(None);
}
