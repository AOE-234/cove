use super::*;
use crate::app::save_tests::{click_field, fill};
use iced::{Point, Rectangle, Vector};
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::window::{DropTarget, Fade};
use prev_app::app::window_drop::{TEST_HIDDEN, TEST_TAB_BUTTON};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_test_kit::drop_window::*;
use prev_test_kit::save::{Driver, form_in_folder};
use std::time::Duration;
use tabs::StripMessage;

fn draw_target_row(s: &Setup) {
    let width = s.driver.prev.windows[&s.target].size.width;
    s.driver.prev.windows[&s.target]
        .strip
        .bounds
        .set(Some(Rectangle::new(
            Point::new(0.0, 54.0),
            Size::new(width, 32.0),
        )));
}

fn open_student_c(s: &mut Setup) -> DocId {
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
            .run_until(LIMIT, |d| d.prev.open_batches.is_empty())
    );
    let c = s.driver.prev.tab_showing(&second).unwrap();
    assert_eq!(s.driver.prev.locate(c).unwrap().0, s.source);
    c
}

fn wait_pages(driver: &mut Driver, target: window::Id, expected: usize, msg: &str) {
    assert!(
        driver.run_until(LIMIT, |d| {
            d.pdf(target)
                .and_then(PdfWindow::viewer)
                .is_some_and(|v| v.page_count() == expected && !v.page_change_pending())
        }),
        "{msg}"
    );
}

fn wait_saved(driver: &mut Driver, doc: DocId) {
    assert!(driver.run_until_saved(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
}

fn wait_gone(driver: &mut Driver, win: window::Id, msg: &str) {
    assert!(
        driver.run_until(LIMIT, |d| !d.prev.windows.contains_key(&win)),
        "{msg}"
    );
}

fn has_grade(path: &Path, page: usize, expected: &str) -> bool {
    fields_on_disk(path, page)
        .iter()
        .any(|(_, v)| v == expected)
}

fn fields_empty(path: &Path, page: usize) -> bool {
    fields_on_disk(path, page).iter().all(|(_, v)| v.is_empty())
}

fn carry_tab(driver: &mut Driver, win: window::Id, doc: DocId, at: Option<Point>, grab: Vector) {
    driver.send(Message::Strip(win, StripMessage::Carry { doc, at, grab }));
}

pub(super) fn surface_drag(
    driver: &mut Driver,
    surface: usize,
    event: prev::dnd::DragEvent,
    file_count: usize,
) {
    let task = driver.prev.handle_surface_drag(
        event,
        surface,
        prev::dnd::DragPayloadInfo {
            file_count,
            is_single_image: false,
        },
    );
    driver.add(task);
}

#[test]
fn join_keeps_each_grade_and_the_first_active_tab() {
    let mut s = setup("First.pdf", None);
    let (second_path, second_doc) = second_tab(&mut s);
    s.driver.edit(s.source, fill(&second_path, "Second 72"));
    s.driver.edit(s.target, fill(&s.target_path, "Target 63"));
    s.driver
        .send(Message::Strip(s.source, StripMessage::Select(s.source_doc)));
    click_field(&mut s.driver, s.source, "name");
    s.driver
        .send_edit(s.source_doc, EditMessage::FieldInput("First 94".into()));
    assert!(s.driver.pdf(s.source).unwrap().is_typing());

    draw_target_row(&s);
    s.move_to(s.on_target(Point::new(220.0, 70.0)));
    wait_for_choice(&mut s.driver, s.target);
    s.let_go();
    assert_eq!(
        s.driver.tabs(s.target),
        [s.target_doc, s.source_doc, second_doc]
    );
    assert_eq!(s.driver.prev.active(s.target), Some(s.source_doc));
    wait_gone(&mut s.driver, s.source, "emptied source window closes");

    for (doc, path, grade) in [
        (s.source_doc, &s.source_path, "First 94"),
        (second_doc, &second_path, "Second 72"),
        (s.target_doc, &s.target_path, "Target 63"),
    ] {
        s.driver
            .send(Message::Strip(s.target, StripMessage::Select(doc)));
        s.driver.send(Message::Perform(s.target, Action::Save));
        wait_saved(&mut s.driver, doc);
        assert_eq!(MupdfEngine.open(path).unwrap().page_count().unwrap(), 1);
        assert_eq!(fields_on_disk(path, 0), vec![("name".into(), grade.into())]);
    }
    assert!(s.driver.run_until(LIMIT, |d| d.prev.motions.is_empty()));
    TEST_POINTER.set(None);
}

#[test]
fn moving_a_window_over_pages_adds_nothing_unless_a_card_is_chosen() {
    let mut s = setup("Student A.pdf", None);
    let target_before = std::fs::read(&s.target_path).unwrap();
    let add = s.card(true);
    let pages = s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0));

    // Pass over Add and release immediately
    s.move_on(pages);
    assert!(s.driver.prev.window_drop.is_some() && s.cards_up());
    s.move_on(add);
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(200));
    assert!(!s.cards_up() && s.pages(s.target) == 1 && s.pages(s.source) == 1);

    // Pause shorter than settle delay
    s.move_on(pages);
    s.move_to(add);
    s.driver.run_for(SETTLE_CARD / 2);
    let drop = s.driver.prev.window_drop.as_ref().unwrap();
    assert!(drop.spot.is_some() && !drop.chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert!(!s.cards_up() && s.pages(s.target) == 1);
    assert_eq!(
        (s.driver.tabs(s.source).len(), s.driver.tabs(s.target).len()),
        (1, 1)
    );
    assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);

    // Carried slowly across Add without resting
    let start = add - Vector::new(40.0, 0.0);
    s.move_on(start);
    assert!(s.cards_up());
    for step in 1..=20 {
        s.move_to(start + Vector::new(4.0 * step as f32, 0.0));
        s.driver.run_for(Duration::from_millis(40));
        assert!(
            !s.driver.prev.window_drop.as_ref().is_some_and(|d| d.chosen),
            "passing over Add chose it at step {step}"
        );
    }
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!((s.pages(s.target), s.driver.tabs(s.target).len()), (1, 1));
    TEST_POINTER.set(None);
}

#[test]
fn window_drop_onto_add_card_or_pages_gap_copies_pages_with_grades() {
    // 1. Add card carries in-progress typing + undo restores 1 page
    let mut s = setup("Student A.pdf", None);
    let mut source_fields = fields_on_disk(&s.source_path, 0);
    click_field(&mut s.driver, s.source, "name");
    s.driver
        .send_edit(s.source_doc, EditMessage::FieldInput("A 95/100".into()));
    assert!(s.driver.pdf(s.source).unwrap().is_typing());
    s.move_on(s.card(true));
    s.settle();
    s.let_go();
    wait_pages(&mut s.driver, s.target, 2, "page went in");
    assert_eq!(
        (
            s.driver.prev.locate(s.source_doc).unwrap().0,
            s.pages(s.source)
        ),
        (s.source, 1)
    );
    assert!(!s.driver.pdf(s.source).unwrap().is_typing());
    s.driver.send(Message::Perform(s.source, Action::Save));
    wait_saved(&mut s.driver, s.source_doc);
    assert_eq!(page_count_on_disk(&s.source_path), 1);
    for (name, value) in &mut source_fields {
        if name == "name" {
            *value = "A 95/100".into();
        }
    }
    assert_eq!(fields_on_disk(&s.source_path, 0), source_fields);
    assert!(has_grade(&s.source_path, 0, "A 95/100"));
    s.save_target();
    assert_eq!(page_count_on_disk(&s.target_path), 2);
    assert!(has_grade(&s.target_path, 1, "A 95/100") && fields_empty(&s.target_path, 0));
    let undo = s.driver.prev.shortcut(s.target_doc, Action::Undo);
    s.driver.add(undo);
    wait_pages(&mut s.driver, s.target, 1, "undo removed page");
    TEST_POINTER.set(None);

    // 2. Left edge reveals Pages sidebar; gap before first page inserts first
    let mut s = setup("Student A.pdf", None);
    s.driver.edit(s.source, fill(&s.source_path, "Source A"));
    s.move_on(s.on_target(Point::new(20., s.canvas.y + 48.)));
    assert!(
        s.driver
            .pdf(s.target)
            .unwrap()
            .drops_on_pages(90.0, s.canvas.y + 40.0)
    );
    s.move_on(s.on_target(Point::new(90.0, s.canvas.y + 40.0)));
    s.settle();
    s.let_go();
    wait_pages(&mut s.driver, s.target, 2, "inserted before page 1");
    s.save_target();
    assert!(has_grade(&s.target_path, 0, "Source A") && fields_empty(&s.target_path, 1));
    TEST_POINTER.set(None);

    // 3. Switching from Add card to Pages gap works immediately on first frame
    let mut s = setup("Source.pdf", None);
    let before = std::fs::read(&s.source_path).unwrap();
    s.driver
        .edit(s.target, fill(&s.target_path, "Keep on original"));
    s.move_on(s.card(true));
    assert!(s.cards_up());
    s.move_on(s.on_target(Point::new(18., s.canvas.y + 48.)));
    assert!(!s.cards_up());
    s.move_on(s.on_target(Point::new(115., s.canvas.y + 56.)));
    let drop = s.driver.prev.window_drop.as_ref().unwrap();
    assert!(drop.chosen);
    assert!(matches!(
        drop.spot,
        Some((window_drop::Spot::Card(_, DropTarget::PagesGap(0)), _))
    ));
    s.let_go();
    wait_pages(&mut s.driver, s.target, 2, "gap drop inserted page");
    s.save_target();
    assert!(has_grade(&s.target_path, 1, "Keep on original"));
    assert_eq!(page_count_on_disk(&s.target_path), 2);
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
    TEST_POINTER.set(None);
}

#[test]
fn tab_and_multi_tab_window_drops_join_target_windows() {
    // 1. Single tab pulled onto Open in New Tab card
    let mut s = setup("Student A.pdf", None);
    let c = open_student_c(&mut s);
    assert!(s.driver.run_until(LIMIT, |d| {
        d.pdf(s.source).and_then(PdfWindow::viewer).is_some()
    }));
    place(&mut s.driver, s.source, s.home);
    let local = |s: &Setup, screen: Point| screen - Vector::new(s.home.x, s.home.y);
    let open = s.card(false);
    let grab = Vector::new(100.0, 12.0);
    let open_local = local(&s, open);
    carry_tab(&mut s.driver, s.source, c, Some(open_local), grab);
    next_drag_frame(&mut s.driver);
    assert!(s.cards_up());
    let chosen = open + Vector::new(-12.0, 8.0);
    let chosen_local = local(&s, chosen);
    carry_tab(&mut s.driver, s.source, c, Some(chosen_local), grab);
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
    assert_eq!(s.driver.tabs(s.target), [s.target_doc, c]);
    assert_eq!((s.driver.tabs(s.source).len(), s.pages(s.target)), (1, 1));
    assert!(s.driver.prev.window_drop.is_none() && !s.cards_up());
    TEST_POINTER.set(None);

    // 2. Multi-tab window over tab bar (pass-over cancels, settled joins with live grade)
    let mut s = setup("Student A.pdf", None);
    let (second, c) = second_tab(&mut s);
    click_field(&mut s.driver, s.source, "name");
    s.driver
        .send_edit(c, EditMessage::FieldInput("C 88/100".into()));
    assert!(s.driver.pdf(s.source).unwrap().is_typing());
    draw_target_row(&s);
    let on_row = s.on_target(Point::new(200.0, 70.0));
    s.move_to(on_row);
    // Its time on the tab bar starts later, so that a slow frame cannot choose it.
    let drop = s.driver.prev.window_drop.as_mut().unwrap();
    drop.spot.as_mut().unwrap().1 += LIMIT;
    next_drag_frame(&mut s.driver);
    assert_eq!(s.driver.prev.windows[&s.target].strip.incoming(), Some(c));
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(100));
    assert_eq!(
        (s.driver.tabs(s.target).len(), s.driver.tabs(s.source).len()),
        (1, 2)
    );
    assert_eq!(s.driver.prev.windows[&s.target].strip.incoming(), None);
    place(&mut s.driver, s.source, s.home);
    s.move_on(on_row);
    s.settle();
    s.let_go();
    assert_eq!(s.driver.tabs(s.target), [s.target_doc, s.source_doc, c]);
    assert_eq!(s.driver.prev.active(s.target), Some(c));
    wait_gone(&mut s.driver, s.source, "emptied source closed");
    assert_eq!(s.pages(s.target), 1);
    s.driver.send(Message::Perform(s.target, Action::Save));
    wait_saved(&mut s.driver, c);
    assert!(has_grade(&second, 0, "C 88/100") && fields_empty(&s.target_path, 0));
    TEST_POINTER.set(None);

    // 3. Multi-tab PDF window over pages offers only Open in New Tabs
    let mut s = setup("Student A.pdf", None);
    let (_, c) = second_tab(&mut s);
    let open =
        prev::pdf::window::join_card_bounds(s.canvas.size()) + Vector::new(s.canvas.x, s.canvas.y);
    s.move_on(s.on_target(open.center()));
    assert!(s.cards_up());
    let add = pdf_window::drop_card_bounds(s.canvas).0.center();
    assert_eq!(
        s.driver
            .pdf(s.target)
            .unwrap()
            .window_drop_spot(add.x, add.y),
        None
    );
    s.settle();
    s.let_go();
    assert_eq!(s.driver.tabs(s.target), [s.target_doc, s.source_doc, c]);
    assert_eq!(
        (s.driver.prev.active(s.target), s.pages(s.target)),
        (Some(c), 1)
    );
    TEST_POINTER.set(None);
}

#[test]
fn photo_window_can_join_a_pdf_but_only_a_saved_photo_can_add_a_page() {
    for edited in [false, true] {
        let photo = ImageFixture::png(150, 100, [200, 30, 30, 255]);
        let mut s = setup("Lab photo.png", Some(photo));
        if edited {
            s.driver
                .edit_image(s.source_doc, image_window::Edit::RotateRight);
        }
        let open = s.card(false);
        s.move_on(open);
        assert!(s.cards_up());
        let pdf = s.driver.pdf(s.target).unwrap();
        let add = pdf_window::drop_card_bounds(s.canvas).0.center();
        assert_eq!(
            pdf.window_drop_spot(add.x, add.y),
            (!edited).then_some(DropTarget::AddToThisPdf)
        );
        s.settle();
        s.let_go();
        assert_eq!(s.driver.tabs(s.target), [s.target_doc, s.source_doc]);
        assert_eq!(s.driver.prev.active(s.target), Some(s.source_doc));
        s.driver
            .send(Message::Strip(s.target, StripMessage::Select(s.target_doc)));
        assert_eq!(s.pages(s.target), 1);
        TEST_POINTER.set(None);
    }
}

#[test]
fn svg_tab_can_join_a_pdf_by_card_or_tab_bar() {
    for row in [false, true] {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="60"><rect width="80" height="60"/></svg>"#;
        let mut s = setup("Chart.svg", Some(svg.to_vec()));
        draw_target_row(&s);
        let point = if row {
            s.on_target(Point::new(220., 70.))
        } else {
            s.card(false)
        };
        let to = point - Vector::new(s.home.x, s.home.y);
        carry_tab(
            &mut s.driver,
            s.source,
            s.source_doc,
            Some(to),
            Vector::new(100., 12.),
        );
        if row {
            assert_eq!(
                s.driver.prev.windows[&s.target].strip.incoming(),
                Some(s.source_doc)
            );
        } else {
            next_drag_frame(&mut s.driver);
            assert!(s.cards_up());
            s.settle();
        }
        s.driver.send(Message::Strip(
            s.source,
            StripMessage::DragOut {
                doc: s.source_doc,
                from: Point::new(220., 70.),
                to,
            },
        ));
        assert_eq!(s.driver.prev.active(s.target), Some(s.source_doc));
        assert_eq!(s.driver.tabs(s.target).len(), 2);
    }
}

#[test]
fn photo_and_markdown_window_drops_follow_format_rules() {
    // Photo window adds a page; Markdown offers a tab only
    let photo = ImageFixture::png(150, 100, [200, 30, 30, 255]);
    let mut s = setup("Lab photo.png", Some(photo));
    assert!(s.driver.images(s.source).is_some());
    let add = s.card(true);
    s.move_on(add);
    assert!(s.cards_up());
    s.settle();
    s.let_go();
    wait_pages(&mut s.driver, s.target, 2, "photo added page");
    assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);

    let notes = s.source_path.parent().unwrap().join("Notes.md");
    std::fs::write(&notes, "# Notes\n\nNothing to add.").unwrap();
    place(&mut s.driver, s.source, Point::new(3000.0, 100.0));
    let (markdown, notes_doc) = own_window(&mut s.driver, &notes);
    place(&mut s.driver, markdown, s.home);
    s.source = markdown;
    s.move_on(s.on_target(s.canvas.center()));
    assert!(s.cards_up());
    s.settle();
    s.let_go();
    assert_eq!(s.driver.tabs(s.target), [s.target_doc, notes_doc]);
    s.driver
        .send(Message::Strip(s.target, StripMessage::Select(s.target_doc)));
    assert_eq!(s.pages(s.target), 2);
    TEST_POINTER.set(None);

    // Markdown over another Markdown joins tabs; PDF over Markdown joins too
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
    let drag = |d: &mut Driver, pt: Point, src: window::Id| {
        TEST_POINTER.set(Some(pt));
        TEST_BUTTON.set(true);
        d.send(Message::Moved(src, Some(pt - GRAB)));
        next_drag_frame(d);
    };
    let release = |d: &mut Driver| {
        TEST_BUTTON.set(false);
        assert!(d.run_until(LIMIT, |d| d.prev.window_drop.is_none()));
        d.run_for(Duration::from_millis(200));
    };
    let shown = |d: &Driver| {
        d.prev
            .join_card
            .is_some_and(|c| c.window == target && c.look.fade.now() > 0.0)
    };
    drag(&mut driver, card, source);
    assert!(shown(&driver));
    release(&mut driver);
    assert!(!shown(&driver) && driver.tabs(target).len() == 1 && driver.tabs(source).len() == 1);

    place(&mut driver, source, home);
    drag(&mut driver, card, source);
    settle(&mut driver);
    assert!(driver.prev.join_card.is_some_and(|c| c.look.lit));
    drag(&mut driver, card + Vector::new(0., 146.), source);
    let look = driver.prev.join_card.unwrap().look;
    assert!(!look.lit && look.fill == 0. && !driver.prev.window_drop.as_ref().unwrap().chosen);
    drag(&mut driver, card, source);
    settle(&mut driver);
    release(&mut driver);
    assert_eq!(driver.tabs(target), [target_doc, source_doc]);
    wait_gone(&mut driver, source, "joined markdown window closed");

    let pdf = student(&root, &form, "Student A.pdf");
    let (pdf_win, pdf_doc) = own_window(&mut driver, &pdf);
    place(&mut driver, pdf_win, home);
    driver.send(Message::WindowFocused(pdf_win));
    drag(&mut driver, card, pdf_win);
    assert!(shown(&driver));
    settle(&mut driver);
    release(&mut driver);
    assert_eq!(driver.tabs(target), [target_doc, source_doc, pdf_doc]);
    TEST_POINTER.set(None);
}

#[test]
fn cancellation_visibility_fade_and_lifecycle_guards() {
    // 1. Esc & resizing cancel drops
    let mut s = setup("Student A.pdf", None);
    let add = s.card(true);
    s.move_on(add);
    assert!(s.cards_up());
    s.driver.send(Message::Key(
        s.source,
        Key::Named(keyboard::key::Named::Escape),
        Modifiers::default(),
    ));
    assert!(!s.cards_up());
    s.move_on(add + Vector::new(10.0, 4.0));
    past_settle(&mut s.driver);
    assert!(!s.cards_up() && !s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(200));
    assert_eq!(s.pages(s.target), 1);

    s.move_on(add);
    s.driver
        .prev
        .windows
        .get_mut(&s.source)
        .unwrap()
        .size
        .height += 40.0;
    next_drag_frame(&mut s.driver);
    assert!(s.driver.prev.window_drop.is_none());
    TEST_BUTTON.set(false);
    assert_eq!(s.pages(s.target), 1);
    TEST_POINTER.set(None);

    // 2. Hidden target refuses drop both initially and after cards appeared
    let mut s = setup("Student A.pdf", None);
    let target_before = std::fs::read(&s.target_path).unwrap();
    let add = s.card(true);
    let target = s.target;
    let hide = |hidden: bool| {
        TEST_HIDDEN.with(|l| {
            let mut l = l.borrow_mut();
            l.clear();
            if hidden {
                l.push(target);
            }
        });
    };
    hide(true);
    s.move_on(s.on_target(Point::new(40.0, 300.0)));
    s.move_to(add);
    past_settle(&mut s.driver);
    assert_eq!(
        s.driver.prev.window_drop.as_ref().and_then(|d| d.armed),
        None
    );
    assert!(!s.cards_up());
    s.move_on(add + Vector::new(14.0, 6.0));
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(s.pages(s.target), 1);

    hide(false);
    s.move_on(s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0)));
    assert!(s.cards_up());
    s.move_on(add);
    s.settle();
    hide(true);
    s.move_on(add + Vector::new(16.0, 8.0));
    assert!(!s.cards_up());
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(
        (
            s.pages(s.target),
            s.pages(s.source),
            s.driver.tabs(s.source).len()
        ),
        (1, 1, 1)
    );
    assert_eq!(std::fs::read(&s.target_path).unwrap(), target_before);
    hide(false);
    TEST_POINTER.set(None);

    // 3. Dragged window fades gradually and restores on release
    let mut s = setup("Student A.pdf", None);
    s.driver.prev.settings.animations = true;
    s.driver.prev.system_animations = true;
    let (source, target) = (s.source, s.target);
    s.move_to(s.on_target(Point::new(s.canvas.center_x(), s.canvas.y + 96.0)));
    assert!(s.driver.run_until(LIMIT, |d| {
        d.prev
            .window_drop
            .as_ref()
            .is_some_and(|w| w.armed == Some(target))
    }));
    assert!(s.driver.prev.window_alpha(source) > 0.5);
    s.driver.run_for(Duration::from_millis(300));
    assert!((s.driver.prev.window_alpha(source) - prev::drag_preview_macos::FADED).abs() < 0.01);
    s.let_go();
    s.driver.run_for(Duration::from_millis(300));
    assert_eq!(s.driver.prev.window_alpha(source), 1.0);
    assert!(s.driver.prev.motions.is_empty());
    TEST_POINTER.set(None);
}

#[test]
fn lost_release_redraw_scope_late_picture_and_post_join_drag() {
    // 1. Torn-off tab whose mouse-up is lost still gets its window
    let mut s = setup("Student A.pdf", None);
    let c = open_student_c(&mut s);
    place(&mut s.driver, s.source, s.home);
    let windows = s.driver.prev.windows.len();
    let at = Point::new(120.0, s.driver.prev.windows[&s.source].size.height + 160.0);
    s.driver.prev.windows[&s.source]
        .strip
        .carry_pulled_for_test(c, Point::new(487.0, 70.0), at);
    TEST_POINTER.set(Some(Point::new(s.home.x + at.x, s.home.y + at.y)));
    carry_tab(
        &mut s.driver,
        s.source,
        c,
        Some(at),
        Vector::new(20.0, 12.0),
    );
    s.driver.run_for(Duration::from_millis(40));
    assert!(s.driver.prev.window_drop.is_some());
    TEST_TAB_BUTTON.set(Some(false));
    let landed = s.driver.run_until(LIMIT, |d| {
        d.prev.window_drop.is_none() && d.prev.locate(c).is_some_and(|(owner, _)| owner != s.source)
    });
    TEST_TAB_BUTTON.set(None);
    TEST_POINTER.set(None);
    assert!(landed && s.driver.prev.windows.len() == windows + 1);
    assert_eq!((s.driver.tabs(s.source).len(), s.pages(s.target)), (1, 1));

    // 2. Redraw scope excludes untouched third window; late picture discarded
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
    assert!(s.cards_up());
    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
    let _ = prev_frame_timing::take_redraw_scope(0);
    let _ = s.driver.prev.window_drop_tick();
    assert_eq!(
        prev_frame_timing::take_redraw_scope(1),
        Some([s.source, s.target].into_iter().collect())
    );
    TEST_BUTTON.set(false);
    let _ = prev_frame_timing::take_redraw_scope(0);
    let _ = s.driver.prev.window_drop_tick();
    assert_eq!(prev_frame_timing::take_redraw_scope(1), None);
    s.let_go();
    let pic = super::drag_preview::Thumbnail {
        rgba: vec![0; 4],
        width: 1,
        height: 1,
    };
    let _ = s
        .driver
        .prev
        .window_drop_picture(s.source, serial, Some(pic.clone()));
    assert!(s.driver.prev.window_drop_picture.is_none());
    place(&mut s.driver, s.source, s.home);
    s.move_on(pages + Vector::new(10.0, 10.0));
    let _ = s
        .driver
        .prev
        .window_drop_picture(s.source, serial, Some(pic));
    assert!(s.driver.prev.window_drop_picture.is_none());
    s.let_go();
    TEST_POINTER.set(None);

    // 3. Window joined into after an aborted drag still drags by its top bar
    let mut s = setup("Student A.pdf", None);
    draw_target_row(&s);
    let drag_target = |s: &mut Setup, pt: Point| {
        TEST_POINTER.set(Some(pt));
        TEST_BUTTON.set(true);
        s.driver.send(Message::Moved(s.target, Some(pt - GRAB)));
        s.driver.run_for(Duration::from_millis(60));
        assert_eq!(
            s.driver.prev.window_drop.as_ref().map(|d| d.source),
            Some(s.target)
        );
    };
    drag_target(&mut s, Point::new(TARGET.x + 340.0, TARGET.y + 50.0));
    TEST_POINTER.set(Some(Point::new(1700.0, 900.0)));
    TEST_BUTTON.set(false);
    assert!(s.driver.run_until(LIMIT, |d| d.prev.window_drop.is_none()));
    place(&mut s.driver, s.target, TARGET);
    place(&mut s.driver, s.source, TARGET);
    s.move_on(s.on_target(Point::new(200.0, 70.0)));
    s.settle();
    s.let_go();
    wait_gone(&mut s.driver, s.source, "joined into target");
    assert_eq!(s.driver.tabs(s.target).len(), 2);
    s.driver.run_for(Duration::from_millis(400));
    let prev = &s.driver.prev;
    assert!(prev.window_drop.is_none());
    assert!(
        prev.window_alphas
            .get(&s.target)
            .is_none_or(|a| *a >= 0.999)
    );
    assert!(
        !prev
            .motions
            .iter()
            .any(|m| m.mover == window_motion::Mover::Window(s.target))
    );
    assert_ne!(prev.customizing_window(), Some(s.target));
    assert!(!s.driver.pdf(s.target).unwrap().blocks_title_bar_drag());
    drag_target(&mut s, Point::new(TARGET.x + 320.0, TARGET.y + 40.0));
    s.let_go();
    TEST_POINTER.set(None);
}

#[test]
fn vacant_pane_and_card_timings() {
    use crate::app::window_drop::Spot;
    let mut s = setup("Answer sheet.pdf", None);
    let before = std::fs::read(&s.target_path).unwrap();
    let pdf = s.driver.prev.windows[&s.target].active_tab();
    assert!(matches!(&pdf.content, Content::Document(d) if d.pdf.is_some()));
    assert_ne!(s.card(true), s.card(false));
    let delay = s.driver.prev.settings.edge_split_delay;
    assert_eq!(
        Spot::Card(s.target, DropTarget::OpenInNewTab).settle(delay),
        Some(Duration::from_millis(160))
    );
    assert_eq!(
        Spot::Card(s.target, DropTarget::AddToThisPdf).settle(delay),
        Some(Duration::from_millis(240))
    );
    assert_eq!(
        (
            Fade::IN,
            Fade::OUT,
            prev::drag_preview_macos::FLIGHT_SECONDS
        ),
        (0.10, 0.08, 0.19)
    );

    s.driver
        .send_pdf(s.target_doc, pdf_window::Message::ToggleSplitView);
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
fn split_edge_background_tab_uses_the_visible_document_for_commands() {
    let mut s = setup("Background.pdf", None);
    let (front_path, front) = second_tab(&mut s);
    let (id, other) = (s.source, s.source_doc);
    let before = std::fs::read(&s.source_path).unwrap();
    let width = s.driver.prev.windows[&id].size.width;
    s.driver.prev.windows[&id]
        .strip
        .bounds
        .set(Some(Rectangle::new(
            Point::new(0., 54.),
            Size::new(width, 36.),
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
    wait_saved(&mut s.driver, front);
    assert!(has_grade(&front_path, 0, "Visible"));
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
}

#[test]
fn split_edge_takes_a_single_window_after_the_hint_and_keeps_the_receiver_active() {
    let mut s = setup("Key on the right.pdf", None);
    let (target, left, right) = (s.target, s.target_doc, s.source_doc);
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
    assert!(split.left_active && split.orientation == settings::SplitOrientation::Vertical);
    assert_eq!((split.ratio, split.linked), (0.5, false));
    assert!(s.driver.prev.chosen_edge(target).is_none() && s.pages(target) == 1);
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
}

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
    let to = |x| DragEvent::Moved { surface, x, y };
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
    assert!(s.driver.prev.chosen_edge(target).is_some());
    send(&mut s.driver, DragEvent::Left { surface }, 2);
    assert!(s.driver.prev.chosen_edge(target).is_none());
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
    wait_pages(&mut s.driver, target, 2, "Finder file added page");
    s.save_target();
    assert!(has_grade(&s.target_path, 0, "Original first"));
    assert!(fields_empty(&s.target_path, 1));
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
    assert_eq!(s.driver.tabs(target).len(), 1);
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
        s.driver.send_pdf(
            original,
            pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
        );
        let local = Point::new(104., 187.);
        let at = if own {
            local
        } else {
            s.on_target(local) - Vector::new(s.home.x, s.home.y)
        };
        carry_tab(
            &mut s.driver,
            s.source,
            doc,
            Some(at),
            Vector::new(90., 10.),
        );
        next_drag_frame(&mut s.driver);
        let drop = s.driver.prev.window_drop.as_ref().unwrap();
        assert_eq!(
            (drop.armed, drop.chosen),
            (Some(receiver), true),
            "own={own}"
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
        wait_pages(&mut s.driver, receiver, 2, &format!("own={own}"));
        assert_eq!(s.driver.prev.doc(receiver), original);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        s.driver.send(Message::Perform(receiver, Action::Save));
        wait_saved(&mut s.driver, original);
        assert!(has_grade(receiver_path, 1, "Keep me here"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn split_edge_cancellation_and_foreground_menu() {
    use prev::dnd::DragEvent;
    for cancel in ["left", "escape", "end", "unfocused"] {
        let mut s = setup("No merge.pdf", None);
        let (id, surface) = (s.target, 23214);
        s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
        let (x, y) = (f64::from(s.canvas.width - 10.), 380.);
        surface_drag(
            &mut s.driver,
            surface,
            DragEvent::Entered {
                surface,
                x,
                y,
                accepted: true,
            },
            1,
        );
        let token = s.driver.prev.windows[&id].file_split.unwrap().generation;
        match cancel {
            "left" => surface_drag(&mut s.driver, surface, DragEvent::Left { surface }, 1),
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
        surface_drag(
            &mut s.driver,
            surface,
            DragEvent::Dropped {
                surface,
                x,
                y,
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&s.source_path),
                action: prev::drag::Action::Copy,
            },
            1,
        );
        assert!(s.driver.prev.windows[&id].comparison_state.is_none());
        assert_eq!(s.driver.tabs(id).len(), 1);
        paired::TEST_EDGE_TIME.set(None);
    }

    // Split menu follows foreground window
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

#[test]
fn multi_tab_and_title_drags_split_on_every_edge() {
    use prev::dnd::DragEvent;
    for (orientation, first) in EVERY_EDGE {
        let mut s = setup("Student A.pdf", None);
        let (second_path, second) = second_tab(&mut s);
        let shown = s.driver.prev.active(s.source).unwrap();
        let other = if shown == second {
            s.source_doc
        } else {
            second
        };
        let paths = [
            s.source_path.clone(),
            second_path.clone(),
            s.target_path.clone(),
        ];
        let before: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
        s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
        paired::TEST_EDGE_TIME.set(Some(std::time::Instant::now()));
        s.move_on(s.on_target(edge_point(s.canvas, orientation, first)));
        let over = s.driver.prev.window_drop.as_ref().and_then(|d| d.over);
        assert!(matches!(over, Some(window_drop::Over::Edge(id, _)) if id == s.target));
        assert!(s.driver.prev.split_rails(s.target).is_some());
        let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
        s.driver.send(Message::WindowDropTick(serial));
        assert!(s.driver.prev.chosen_edge(s.target).is_some());
        s.let_go();
        let target = s.target;
        assert!(s.driver.run_until(LIMIT, |d| {
            d.prev.windows[&target].comparison(target).is_some()
        }));
        assert_eq!(
            s.driver.prev.windows[&target]
                .comparison(target)
                .unwrap()
                .orientation,
            orientation
        );
        assert_eq!(s.driver.prev.locate(shown).unwrap().0, target);
        assert_eq!(s.driver.prev.locate(other).unwrap().0, target);
        wait_gone(&mut s.driver, s.source, "emptied source closed");
        for p in &paths {
            assert_eq!(tabs_showing(&s.driver, p), 1);
        }
        let after: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
        assert_eq!(before, after);
        paired::TEST_EDGE_TIME.set(None);
        TEST_POINTER.set(None);
        TEST_BUTTON.set(false);
    }

    for format in ["pdf", "md", "png", "svg"] {
        for (orientation, first) in EVERY_EDGE {
            let (name, bytes) = sample(format);
            let mut s = setup(&name, bytes);
            let (target, carried, surface) = (s.target, s.source_doc, 27601);
            if format == "pdf" {
                s.driver.prev.windows.get_mut(&target).unwrap().size = Size::new(865., 660.);
                s.driver.send_pdf(
                    s.target_doc,
                    pdf_window::Message::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
                );
                s.canvas = Rectangle::new(Point::new(220., 92.), Size::new(645., 568.));
                let pdf = s.driver.pdf(target).unwrap();
                assert_eq!(pdf.sidebar(), Some(pdf_window::Sidebar::Thumbnails));
                pdf.lay_out_canvas(s.canvas);
            }
            assert!(s.driver.prev.tab(carried).is_some_and(Tab::can_share_pane));
            s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::BriefHold;
            let start = std::time::Instant::now();
            paired::TEST_EDGE_TIME.set(Some(start));
            s.driver.prev.drag_origin = Some(carried);
            s.driver.prev.drag_whole = true;
            s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
            let at = edge_point(s.canvas, orientation, first);
            let (x, y) = (f64::from(at.x), f64::from(at.y));
            let case = format!("{format} {orientation:?} {first}");
            surface_drag(
                &mut s.driver,
                surface,
                DragEvent::Entered {
                    accepted: true,
                    surface,
                    x,
                    y,
                },
                1,
            );
            assert!(
                s.driver.prev.windows[&target].file_split.is_some(),
                "{case}"
            );
            assert!(
                !prev::dnd::surface_takes_drop(surface),
                "{case}: no plus yet"
            );
            paired::TEST_EDGE_TIME.set(Some(start + Duration::from_millis(400)));
            let token = s.driver.prev.windows[&target]
                .file_split
                .unwrap()
                .generation;
            s.driver.send(Message::EdgeWake(target, token));
            surface_drag(
                &mut s.driver,
                surface,
                DragEvent::Moved { surface, x, y },
                1,
            );
            assert!(
                s.driver.prev.chosen_edge(target).is_some()
                    && prev::dnd::surface_takes_drop(surface),
                "{case}"
            );
            surface_drag(
                &mut s.driver,
                surface,
                DragEvent::Dropped {
                    surface,
                    x,
                    y,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&s.source_path),
                    action: prev::drag::Action::Copy,
                },
                1,
            );
            assert!(!prev::dnd::surface_takes_drop(surface), "{case}");
            assert!(s.driver.run_until(LIMIT, |d| {
                d.prev.windows[&target].comparison_state.is_some()
                    && d.prev.locate(carried).is_some_and(|(id, _)| id == target)
            }));
            assert_eq!(tabs_showing(&s.driver, &s.source_path), 1, "{case}");
            wait_gone(&mut s.driver, s.source, &case);
            s.driver
                .send(Message::External(External::Drag(DragEvent::SourceEnded {
                    action: Some(prev::drag::Action::Copy),
                })));
            assert!(!s.driver.prev.drag_whole && s.driver.prev.drag_origin.is_none());
            paired::TEST_EDGE_TIME.set(None);
        }
    }
}

#[test]
fn and_276_title_drag_scope_and_finder_plus_badge() {
    use prev::dnd::DragEvent;
    // Only title drag carries whole tab
    let mut s = setup("Student A.pdf", None);
    let doc = s.source_doc;
    s.driver
        .send_pdf(doc, pdf_window::Message::DragDocumentTitle);
    assert!(s.driver.prev.drag_origin.is_none() && !s.driver.prev.drag_whole);
    s.driver
        .send_pdf(doc, pdf_window::Message::CloseNamePopover);
    assert_eq!(s.driver.prev.title_press, None);
    s.driver.prev.drag_origin = Some(doc);
    s.driver.prev.drag_whole = false;
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), None);
    s.driver.prev.drag_whole = true;
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), Some(doc));
    assert_eq!(s.driver.prev.carried_by_title(s.target, true), None);
    assert_eq!(s.driver.prev.carried_by_title(s.source, false), Some(doc));
    s.driver
        .prev
        .windows
        .get_mut(&s.source)
        .unwrap()
        .show_fullscreen(true);
    assert_eq!(s.driver.prev.carried_by_title(s.source, false), Some(doc));
    assert_eq!(s.driver.prev.carried_by_title(s.target, false), None);
    s.driver.prev.drag_origin = None;
    s.driver.prev.drag_whole = false;

    // Finder file shows green plus only over drop-accepting areas
    let mut s = setup("Student A.pdf", None);
    let (target, surface) = (s.target, 27501);
    s.driver.prev.windows.get_mut(&target).unwrap().surface = Some(surface);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::BriefHold;
    paired::TEST_EDGE_TIME.set(Some(std::time::Instant::now()));
    let send = |s: &mut Setup, ev: DragEvent| {
        surface_drag(&mut s.driver, surface, ev, 1);
        prev::dnd::surface_takes_drop(surface)
    };
    let to = |p: Point| DragEvent::Moved {
        surface,
        x: f64::from(p.x),
        y: f64::from(p.y),
    };
    let bar = Point::new(s.canvas.center_x() + 140., 24.);
    let (add, open) = pdf_window::drop_card_bounds(s.canvas);
    let blank = [0.25f32, 0.35, 0.65, 0.75]
        .into_iter()
        .flat_map(|fx| [0.3f32, 0.7].map(|fy| (fx, fy)))
        .map(|(fx, fy)| {
            Point::new(
                s.canvas.x + s.canvas.width * fx,
                s.canvas.y + s.canvas.height * fy,
            )
        })
        .find(|&p| {
            !add.contains(p)
                && !open.contains(p)
                && s.driver.prev.windows[&target]
                    .split_edge(p, false)
                    .is_none()
                && p.x > pdf_window::PAGES_REVEAL_WIDTH + 10.
        })
        .expect("a blank point of the page");
    let edge = edge_point(s.canvas, settings::SplitOrientation::Vertical, false);
    assert!(!send(
        &mut s,
        DragEvent::Entered {
            accepted: true,
            surface,
            x: f64::from(bar.x),
            y: f64::from(bar.y)
        }
    ));
    for (label, ev, takes) in [
        ("top bar", to(bar), false),
        ("Add card", to(add.center()), true),
        ("Open card", to(open.center()), true),
        ("blank page", to(blank), false),
        ("pending split edge", to(edge), false),
        ("Open card again", to(open.center()), true),
        ("left window", DragEvent::Left { surface }, false),
    ] {
        assert_eq!(send(&mut s, ev), takes, "{label}");
    }
    paired::TEST_EDGE_TIME.set(None);
}

#[test]
fn drops_382_menu_opens_mixed_files_in_this_window() {
    let mut s = setup("Source.pdf", None);
    let files =
        ["Photo.png", "Text.md", "Sheet.pdf", "Second.png"].map(|name| s._dir.path().join(name));
    ImageFixture::rgba(&files[0], 80, 60, [255; 4]);
    std::fs::write(&files[1], "# Notes").unwrap();
    std::fs::copy(&s.target_path, &files[2]).unwrap();
    std::fs::copy(&files[0], &files[3]).unwrap();
    let (_, other) = own_window(&mut s.driver, &files[1]);
    let task = s
        .driver
        .prev
        .open_from(files.to_vec(), tab_open::OpenFrom::NewTab(s.target));
    s.driver.add(task);
    assert!(
        s.driver
            .run_until(LIMIT, |d| d.prev.open_batches.is_empty())
    );
    assert_eq!(s.driver.tabs(s.target).len(), 5);
    for path in files {
        let doc = s.driver.tabs(s.target).into_iter().find(|&doc| matches!(&s.driver.prev.tab(doc).unwrap().content, Content::Document(d) if d.shown_path() == path)).unwrap();
        assert_ne!(doc, other);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.target);
    }
}

#[test]
fn drops_382_edited_photo_can_split_and_offers_open_beside_disabled_add() {
    let mut s = setup("Grade.png", Some(ImageFixture::png(320, 240, [255; 4])));
    s.driver.open_photo_markup(s.source, Some("82"), LIMIT);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let open = pdf_window::drop_card_bounds(s.canvas).1.center();
    s.move_on(s.on_target(open));
    assert_eq!(
        s.driver
            .pdf(s.target)
            .unwrap()
            .window_drop_spot(open.x, open.y),
        Some(DropTarget::OpenInNewTab)
    );
    let at = s.driver.prev.windows[&s.target]
        .split_targets(false)
        .unwrap()[1]
        .bounds()
        .center();
    s.move_on(s.on_target(at));
    s.let_go();
    assert!(s.driver.prev.windows[&s.target].pair().is_some());
    assert!(
        s.driver
            .prev
            .images_mut(s.source_doc)
            .unwrap()
            .has_unexported_markup()
    );
    TEST_POINTER.set(None);
}

#[test]
fn drops_382_markdown_editor_keeps_its_other_tabs_when_split() {
    let mut s = setup("Lab.md", Some(b"# Notes".to_vec()));
    let path = student(s._dir.path(), &s.target_path, "Peer.pdf");
    let task = s
        .driver
        .prev
        .open_from(vec![path.clone()], tab_open::OpenFrom::NewTab(s.source));
    s.driver.add(task);
    assert!(
        s.driver
            .run_until(LIMIT, |d| d.prev.open_batches.is_empty())
    );
    let peer = s.driver.prev.tab_showing(&path).unwrap();
    s.driver
        .send(Message::Strip(s.source, StripMessage::Select(s.source_doc)));
    let note = s.source_doc;
    assert!(s.driver.run_until(LIMIT, |d| {
        let Content::Document(doc) = &d.prev.tab(note).unwrap().content else {
            return false;
        };
        (doc.markdown.as_ref()).is_some_and(|note| note.counts().0 > 0)
    }));
    s.driver.send(Message::Markdown(
        s.source_doc,
        markdown::Message::ToggleEdit,
    ));
    assert!(
        s.driver
            .prev
            .markdown_mut(s.source_doc)
            .unwrap()
            .is_editing()
    );
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let at = s.driver.prev.windows[&s.target]
        .split_targets(false)
        .unwrap()[1]
        .bounds()
        .center();
    s.move_on(s.on_target(at));
    s.let_go();
    assert_eq!(
        s.driver.prev.windows[&s.target]
            .pair()
            .unwrap()
            .other(s.target_doc),
        Some(s.source_doc)
    );
    assert!(
        s.driver
            .prev
            .markdown_mut(s.source_doc)
            .unwrap()
            .is_editing()
    );
    assert_eq!(s.driver.prev.locate(peer).unwrap().0, s.target);
    TEST_POINTER.set(None);
}

#[test]
fn drops_382_drag_table() {
    #[path = "../../../../test_rng.rs"]
    mod random;
    let mut rng = random::Rng::new(0x0003_8200_0337);
    use prev_test_kit::reading;
    reading::load_toolbar_picture_fonts();
    let mut folder = reading::pdf_fixture_with(900., "First.pdf", |p| {
        std::fs::write(p, prev_test_kit::save::form_pdf()).unwrap();
        std::fs::write(p.with_file_name("Second.md"), "# Next").unwrap();
    });
    let bar = reading::label_bounds(&mut folder, "1 of 2")
        .unwrap()
        .center();
    let inset = folder.size.height - bar.y;
    for (receiver, cargo) in [("pdf", "pdf"), ("png", "md"), ("svg", "png"), ("md", "svg")] {
        for kind in ["tab", "window", "file", "files"] {
            for target in ["start", "page", "strip", "edge", "folder bar"] {
                let mut s = setup_target(receiver, &format!("Source.{cargo}"), sample(cargo).1);
                let start = target == "start";
                let finder = matches!(kind, "file" | "files");
                if start {
                    let task = s.driver.prev.open_paths(Vec::new());
                    s.driver.add(task);
                    place(&mut s.driver, s.target, Point::new(4000., 200.));
                    s.target = *s
                        .driver
                        .prev
                        .windows
                        .iter()
                        .find(|(_, w)| matches!(w.active_tab().content, Content::Start(_)))
                        .unwrap()
                        .0;
                    place(&mut s.driver, s.target, TARGET);
                } else {
                    draw_target_row(&s);
                }
                s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
                let window = &s.driver.prev.windows[&s.target];
                let at = match target {
                    "start" => Point::new(230., 180.),
                    "strip" => Point::new(210., 72.),
                    "edge" => window.split_targets(false).unwrap()[1].bounds().center(),
                    "page" if receiver == "pdf" => {
                        pdf_window::drop_card_bounds(s.canvas).1.center()
                    }
                    "page" => window.card_bounds().center(),
                    // The bottom middle Folder Bar shares the bottom split rail.
                    "folder bar" => {
                        Point::new(s.canvas.center_x(), s.canvas.y + s.canvas.height - inset)
                    }
                    _ => unreachable!(),
                };
                let split = matches!(target, "edge" | "folder bar");
                let at = at + Vector::new(rng.usize(13) as f32 - 6., rng.usize(5) as f32 - 2.);
                let count = if kind == "files" { 2 + rng.usize(4) } else { 1 };
                let files: Vec<_> = (0..count)
                    .map(|i| {
                        student(
                            s._dir.path(),
                            &s.source_path,
                            &format!("Dropped {i}.{cargo}"),
                        )
                    })
                    .collect();
                if finder {
                    let surface = 38333;
                    s.driver.prev.windows.get_mut(&s.target).unwrap().surface = Some(surface);
                    let (x, y) = (at.x.into(), at.y.into());
                    surface_drag(
                        &mut s.driver,
                        surface,
                        DragEvent::Entered {
                            surface,
                            x,
                            y,
                            accepted: true,
                        },
                        count,
                    );
                    surface_drag(
                        &mut s.driver,
                        surface,
                        DragEvent::Dropped {
                            surface,
                            x,
                            y,
                            mime: prev::dnd::URI_LIST_MIME.into(),
                            data: files.iter().flat_map(|p| prev::drag::uri_list(p)).collect(),
                            action: prev::drag::Action::Copy,
                        },
                        count,
                    );
                } else if kind == "tab" {
                    let to = s.on_target(at) - Vector::new(s.home.x, s.home.y);
                    carry_tab(
                        &mut s.driver,
                        s.source,
                        s.source_doc,
                        Some(to),
                        Vector::ZERO,
                    );
                    past_settle(&mut s.driver);
                    s.driver.send(Message::Strip(
                        s.source,
                        StripMessage::DragOut {
                            doc: s.source_doc,
                            from: Point::new(220., 70.),
                            to,
                        },
                    ));
                } else {
                    s.move_on(s.on_target(at));
                    past_settle(&mut s.driver);
                    s.let_go();
                }
                assert!(
                    s.driver.run_until(LIMIT, |d| {
                        let w = d.prev.windows.get(&s.target);
                        if split {
                            return w.is_some_and(|w| {
                                if count > 1 {
                                    w.active_tab()
                                        .notice
                                        .as_ref()
                                        .is_some_and(|n| n.contains("one document"))
                                } else {
                                    w.pair().is_some()
                                }
                            });
                        }
                        if finder {
                            files.iter().all(|f| {
                                d.prev.tab_showing(f).is_some_and(|doc| {
                                    start || d.prev.locate(doc).unwrap().0 == s.target
                                })
                            })
                        } else {
                            d.prev
                                .locate(s.source_doc)
                                .is_some_and(|(id, _)| id == s.target)
                        }
                    }),
                    "{kind} {cargo} onto {target} of {receiver}"
                );
                TEST_POINTER.set(None);
            }
        }
    }
}

mod cancel;
