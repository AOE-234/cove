//! Tab drag-out, join, reorder, split and merge safeguards through
//! the real app and document threads; every grade is verified on disk.
use super::*;
use crate::app::save_tests::{Driver, click_field, field_on_disk, fill};
use prev::pdf::layout::{Area, Fit};
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev_test_kit::drop_window::{place, tabs_showing as shown};
use std::time::Duration;
use tabs::StripMessage;

const LIMIT: Duration = Duration::from_secs(15);
const CORNER: iced::Point = iced::Point::new(100.0, 100.0);

fn two_tabs() -> prev_test_kit::save::FormTabs {
    let (dir, first, second, mut driver, window, a, b) =
        prev_test_kit::save::form_tabs("Second student.pdf", LIMIT);
    place(&mut driver, window, CORNER);
    (dir, first, second, driver, window, a, b)
}

fn drag_out(id: window::Id, doc: DocId, to: iced::Point) -> Message {
    Message::Strip(
        id,
        StripMessage::DragOut {
            doc,
            from: iced::Point::new(487.0, 70.0),
            to,
        },
    )
}

fn carry(driver: &mut Driver, id: window::Id, doc: DocId, at: Option<iced::Point>) {
    driver.send(Message::Strip(
        id,
        StripMessage::Carry {
            doc,
            at,
            grab: iced::Vector::new(100.0, 12.0),
        },
    ));
}

fn row_drawn(driver: &Driver, id: window::Id) {
    let w = &driver.prev.windows[&id];
    w.strip.bounds.set(Some(iced::Rectangle::new(
        iced::Point::new(0.0, 54.0),
        Size::new(w.size.width, tabs::HEIGHT),
    )));
}

fn over_row(driver: &Driver, source: window::Id, target: window::Id, x: f32) -> iced::Point {
    let from = driver.prev.windows[&source].position.unwrap();
    let to = driver.prev.windows[&target].position.unwrap();
    iced::Point::new(to.x + x - from.x, to.y + 54.0 + 16.0 - from.y)
}

fn below(driver: &Driver, id: window::Id) -> iced::Point {
    iced::Point::new(300.0, driver.prev.windows[&id].size.height + 200.0)
}

fn wait_saved_grade(driver: &mut Driver, doc: DocId, path: &Path, expected: &str) {
    assert!(driver.run_until_saved(LIMIT, |d| {
        d.prev.save_state(doc) == SaveState::Saved && field_on_disk(path, "name").value == expected
    }));
}

fn open_copy(
    driver: &mut Driver,
    dir: &Path,
    like: &Path,
    name: &str,
    in_tabs: bool,
) -> (PathBuf, window::Id, DocId) {
    let path = dir.join(name);
    std::fs::copy(like, &path).unwrap();
    driver.send(Message::OpenInTabs(in_tabs));
    driver.send(Message::External(External::OpenPaths(vec![path.clone()])));
    assert!(driver.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty()
            && d.prev
                .tab_showing(&path)
                .and_then(|doc| d.prev.tab(doc))
                .is_some()
    }));
    let doc = driver.prev.tab_showing(&path).unwrap();
    let (id, _) = driver.prev.locate(doc).unwrap();
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).and_then(PdfWindow::viewer).is_some()));
    (path, id, doc)
}

fn window_beside(
    driver: &mut Driver,
    dir: &Path,
    like: &Path,
    name: &str,
    beside: window::Id,
) -> (PathBuf, window::Id, DocId, iced::Point) {
    let (path, id, doc) = open_copy(driver, dir, like, name, false);
    assert_ne!(id, beside);
    let corner = iced::Point::new(
        CORNER.x + driver.prev.windows[&beside].size.width + 100.0,
        CORNER.y,
    );
    place(driver, id, corner);
    (path, id, doc, corner)
}

fn open_packet(driver: &mut Driver, folder: &Path, window: window::Id, previous: DocId) -> DocId {
    let packet = folder.join("Packet.pdf");
    let mut doc = prev_pdf::PictureDocument::new();
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    for _ in 0..3 {
        doc.add(
            &pixel,
            prev_pdf::geometry::Size::new(600., 800.),
            prev_pdf::geometry::Rect::new(0., 0., 1., 1.),
        )
        .unwrap();
    }
    std::fs::write(&packet, doc.finish().unwrap()).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![packet])));
    assert!(driver.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty() && d.pdf(window).and_then(PdfWindow::viewer).is_some()
    }));
    let id = driver.prev.doc(window);
    assert_ne!(id, previous);
    id
}

#[test]
fn a_typed_grade_dragged_out_is_saved_to_its_own_file() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    let size = driver.prev.windows[&window].size;
    click_field(&mut driver, window, "name");
    driver.send_edit(b, EditMessage::FieldInput("B+ 88/100".into()));
    assert!(driver.pdf(window).unwrap().is_typing());

    let to = below(&driver, window);
    driver.send(drag_out(window, b, to));

    assert_eq!(driver.prev.windows.len(), 2);
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);
    assert_eq!(driver.tabs(window), [a]);
    assert_eq!(driver.tabs(moved), [b]);
    assert_eq!(driver.prev.active(window), Some(a));
    let new = &driver.prev.windows[&moved];
    assert_eq!(new.size, size);
    assert_eq!(new.kind, Kind::Reading);
    assert_eq!(
        new.position,
        Some(iced::Point::new(
            CORNER.x + to.x - 487.0,
            CORNER.y + to.y - GRAB_TOP
        ))
    );
    assert!(!driver.pdf(moved).unwrap().is_typing());
    assert_eq!(shown(&driver, &second), 1);
    assert_eq!(shown(&driver, &first), 1);

    driver.send(Message::Perform(moved, Action::Save));
    wait_saved_grade(&mut driver, b, &second, "B+ 88/100");
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());
}

#[test]
fn closing_the_old_window_keeps_the_moved_document() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.edit(window, fill(&second, "Moved, then old window closed"));
    driver.send_edit(a, EditMessage::Agent(Box::new(fill(&first, "Left behind"))));
    driver.send(drag_out(window, b, below(&driver, window)));
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);

    driver.send(Message::CloseRequested(window));
    assert!(!driver.prev.closing.contains_key(&b));
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&window)));
    assert!(!driver.closed.contains(&moved));
    assert_eq!(driver.prev.locate(b), Some((moved, 0)));
    assert!(driver.pdf(moved).unwrap().viewer().is_some());
    assert_eq!(field_on_disk(&first, "name").value, "Left behind");
    wait_saved_grade(&mut driver, b, &second, "Moved, then old window closed");

    driver.edit(moved, fill(&second, "Last word"));
    driver.send(Message::CloseRequested(moved));
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&moved)));
    assert_eq!(field_on_disk(&second, "name").value, "Last word");
}

#[test]
fn quit_after_a_drag_out_writes_both_windows_first() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.send(drag_out(window, b, below(&driver, window)));
    let (moved, _) = driver.prev.locate(b).unwrap();
    for (doc, path, value) in [(a, &first, "Stayed"), (b, &second, "Moved")] {
        driver.send_edit(doc, EditMessage::Agent(Box::new(fill(path, value))));
    }
    driver.quit(moved);
    assert!(driver.run_until(LIMIT, |driver| driver.exited));
    assert_eq!(field_on_disk(&first, "name").value, "Stayed");
    assert_eq!(field_on_disk(&second, "name").value, "Moved");
}

#[test]
fn a_tab_let_go_on_another_window_joins_it() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (third, other, c, other_corner) =
        window_beside(&mut driver, dir.path(), &first, "Third student.pdf", window);
    let third_before = std::fs::read(&third).unwrap();

    driver.edit(window, fill(&second, "Joined another window"));
    row_drawn(&driver, other);
    driver.send(drag_out(window, b, over_row(&driver, window, other, 700.0)));
    assert_eq!(
        (
            driver.prev.windows.len(),
            driver.tabs(window),
            driver.tabs(other)
        ),
        (2, vec![a], vec![c, b])
    );
    assert_eq!(driver.prev.active(other), Some(b));
    wait_saved_grade(&mut driver, b, &second, "Joined another window");
    assert_eq!(std::fs::read(&third).unwrap(), third_before);

    row_drawn(&driver, other);
    driver.send_edit(
        a,
        EditMessage::Agent(Box::new(fill(&first, "Last tab moved"))),
    );
    let at = iced::Point::new(
        other_corner.x + 12.0 - CORNER.x,
        other_corner.y + 70.0 - CORNER.y,
    );
    driver.send(drag_out(window, a, at));
    assert_eq!(
        (driver.tabs(other), driver.prev.active(other)),
        (vec![a, c, b], Some(a))
    );
    assert!(!driver.prev.windows.contains_key(&window));
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&window)));
    wait_saved_grade(&mut driver, a, &first, "Last tab moved");
    assert!(!driver.exited && driver.prev.windows.len() == 1);
}

#[test]
fn tab_drag_blocking_last_tab_move_and_window_z_order() {
    // 1. Last tab dragged out moves its window instead of opening another
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    driver.send(Message::Strip(window, StripMessage::Close(b)));
    assert!(driver.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
    assert_eq!(driver.tabs(window), [a]);
    let to = below(&driver, window);
    let task = driver.prev.update(drag_out(window, a, to));
    let mut actions = Vec::new();
    if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        use iced::futures::{FutureExt, StreamExt};
        while let Some(Some(action)) = stream.next().now_or_never() {
            actions.push(action);
        }
    }
    let moved_to = actions.iter().find_map(|action| match action {
        iced_runtime::Action::Window(iced_runtime::window::Action::Move(id, at)) => {
            Some((*id, *at))
        }
        _ => None,
    });
    assert_eq!(
        moved_to,
        Some((
            window,
            iced::Point::new(CORNER.x + to.x - 487.0, CORNER.y + to.y - GRAB_TOP)
        ))
    );
    assert_eq!(
        (driver.prev.windows.len(), driver.tabs(window)),
        (1, vec![a])
    );

    // 2. Tabs blocked by fullscreen, settings, prompts, closing, or quit stay put
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    let stays = |d: &mut Driver, what: &str| {
        let to = below(d, window);
        d.send(drag_out(window, b, to));
        assert_eq!(
            (d.prev.windows.len(), d.tabs(window)),
            (1, vec![a, b]),
            "{what}"
        );
    };
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = true;
    stays(&mut driver, "full screen");
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = false;
    driver.prev.windows.get_mut(&window).unwrap().settings_open = true;
    stays(&mut driver, "Settings");
    driver.prev.windows.get_mut(&window).unwrap().settings_open = false;
    driver.prev.close_prompts.insert(b, Scope::Tab);
    stays(&mut driver, "unsaved prompt");
    driver.prev.close_prompts.clear();
    driver.prev.closing.insert(
        a,
        CloseWait {
            ticket: 0,
            scope: Scope::Window(window),
        },
    );
    stays(&mut driver, "window closing");
    driver.prev.closing.clear();
    driver.prev.quitting = true;
    assert!(!driver.prev.can_move_tab(b));
    driver.prev.quitting = false;
    assert!(driver.prev.can_move_tab(b));
    let to = below(&driver, window);
    driver.send(drag_out(window, b, to));
    assert_eq!(driver.prev.windows.len(), 2);

    // 3. Tab let go on its own window never reaches one behind
    let (dir, first, _, mut driver, front, a, b) = two_tabs();
    let (_, back, c) = open_copy(&mut driver, dir.path(), &first, "Window behind.pdf", false);
    assert_ne!(back, front);
    place(
        &mut driver,
        back,
        iced::Point::new(CORNER.x + 200.0, CORNER.y),
    );
    driver.send(Message::WindowFocused(back));
    driver.send(Message::WindowFocused(front));
    row_drawn(&driver, front);
    for to in [iced::Point::new(250.0, 20.0), iced::Point::new(600.0, 30.0)] {
        driver.send(drag_out(front, b, to));
        assert_eq!(
            (
                driver.prev.windows.len(),
                driver.tabs(front),
                driver.tabs(back)
            ),
            (2, vec![a, b], vec![c])
        );
    }
    let (top, area) = driver.prev.page_area(front).unwrap();
    let card = pdf_window::join_card_bounds(area).center() + iced::Vector::new(0., top);
    let blank = iced::Point::new(600., 300.);
    carry(&mut driver, front, b, Some(card));
    carry(&mut driver, front, b, Some(blank));
    driver.send(drag_out(front, b, blank));
    assert_eq!(
        (driver.tabs(front), driver.tabs(back)),
        (vec![a, b], vec![c])
    );
    carry(&mut driver, front, b, Some(card));
    driver.send(drag_out(front, b, card));
    let (own, _) = driver.prev.locate(b).unwrap();
    assert!(own != front && own != back && driver.prev.windows.len() == 3);
    driver.send(drag_out(front, a, blank));
    assert_eq!(
        (driver.tabs(front), driver.prev.windows.len()),
        (vec![a], 3)
    );
    place(&mut driver, own, iced::Point::new(100.0, 900.0));
    let width = driver.prev.windows[&front].size.width;
    row_drawn(&driver, back);
    driver.send(drag_out(
        own,
        b,
        over_row(&driver, own, back, width - 200.0 + 100.0),
    ));
    assert_eq!(
        (driver.tabs(back), driver.tabs(front)),
        (vec![c, b], vec![a])
    );
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&own)));
}

#[test]
fn moved_pdf_and_markdown_keep_their_place_across_windows() {
    // PDF moved below desktop, fitted & moved back, and dropped on its own page
    for (page, zoom, scroll, own_page) in [
        (1, 1.5, (53.5, 63.25), false),
        (2, 1.25, (31.5, 47.75), true),
    ] {
        let (dir, _, _, mut driver, window, _, b) = two_tabs();
        let doc = open_packet(&mut driver, dir.path(), window, b);
        driver.send_viewer(doc, PdfMessage::GoTo { page, point: None });
        driver.send_viewer(doc, PdfMessage::Zoom(Zoom::To(zoom)));
        driver.send_viewer(
            doc,
            PdfMessage::ScrollBy {
                dx: scroll.0,
                dy: scroll.1,
            },
        );
        let v = driver.viewer(window);
        let before = (v.current, v.layout.zoom, v.view);
        if own_page {
            row_drawn(&driver, window);
        }
        let target = if own_page {
            iced::Point::new(420.0, 400.0)
        } else {
            below(&driver, window)
        };
        driver.send(drag_out(window, doc, target));
        let (moved, _) = driver.prev.locate(doc).unwrap();
        assert_ne!(moved, window);
        driver.send_viewer(
            doc,
            PdfMessage::ViewChanged(Area {
                x: 0.,
                y: 0.,
                ..before.2
            }),
        );
        let v = driver.viewer(moved);
        assert_eq!((v.current, v.layout.zoom, v.view), before);
        if !own_page {
            driver.send_viewer(doc, PdfMessage::Zoom(Zoom::FitWidth));
            let v = driver.viewer(moved);
            let before = (v.current, v.layout.zoom, v.view);
            assert_eq!(v.fit, Fit::Width);
            place(&mut driver, moved, iced::Point::new(1200.0, 100.0));
            row_drawn(&driver, window);
            driver.send(drag_out(
                moved,
                doc,
                over_row(&driver, moved, window, 600.0),
            ));
            assert_eq!(driver.prev.locate(doc).map(|(id, _)| id), Some(window));
            driver.send_viewer(
                doc,
                PdfMessage::ViewChanged(Area {
                    x: 0.,
                    y: 0.,
                    ..before.2
                }),
            );
            let v = driver.viewer(window);
            assert_eq!(
                (v.fit, v.current, v.layout.zoom, v.view),
                (Fit::Width, before.0, before.1, before.2)
            );
        }
    }

    // Markdown scroll place carried until TitleBarMeasured
    let dir = crate::app::test_folder();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let (notes, more) = (root.join("Lab notes.md"), root.join("More notes.md"));
    let long: String = (1..200)
        .map(|n| format!("Paragraph {n} of the lab notes.\n\n"))
        .collect();
    std::fs::write(&notes, &long).unwrap();
    std::fs::write(&more, "# More").unwrap();
    let mut driver = Driver::new();
    driver.send(Message::External(External::OpenPaths(vec![
        notes.clone(),
        more.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && d.prev.tab_showing(&more).is_some()));
    let doc = driver.prev.tab_showing(&notes).unwrap();
    assert!(
        driver.run_until(LIMIT, |d| matches!(&d.prev.tab(doc).unwrap().content,
        Content::Document(shown) if shown.markdown.as_ref().is_some_and(|md| md.has_content())))
    );
    let (window, _) = driver.prev.locate(doc).unwrap();
    assert_eq!(driver.tabs(window).len(), 2);
    place(&mut driver, window, CORNER);
    driver.send(Message::Strip(window, StripMessage::Select(doc)));
    driver.prev.markdown_mut(doc).unwrap().scrolled_to(640.0);
    assert_eq!(driver.prev.markdown_mut(doc).unwrap().scroll_place(), 640.0);
    driver.send(drag_out(window, doc, below(&driver, window)));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, window);
    assert_eq!(driver.prev.carried.get(&doc), Some(&Carry::Markdown(640.0)));
    assert_eq!(
        driver.prev.windows[&moved].title_bar,
        driver.prev.windows[&window].title_bar
    );
    driver.prev.windows.get_mut(&moved).unwrap().title_bar = 0.0;
    driver.send(Message::WindowOpened(moved));
    assert_eq!(driver.prev.carried.get(&doc), Some(&Carry::Markdown(640.0)));
    let size = driver.prev.windows[&moved].size;
    let mut app = prev_test_kit::place::App::from_window(dir, driver.prev, moved, size);
    app.send(Message::TitleBarMeasured(moved, 28.0));
    app.settle(vec![]);
    assert!(app.prev.carried.is_empty());
    assert!((app.offset().y - 640.).abs() < 0.1, "{:?}", app.offset());
}

#[test]
fn tab_own_page_detach_guards_and_choice_blocking() {
    // 1. Detach over own page carries typed grade
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    let size = driver.prev.windows[&window].size;
    row_drawn(&driver, window);
    click_field(&mut driver, window, "name");
    driver.send_edit(b, EditMessage::FieldInput("C+ 78/100".into()));
    assert!(driver.pdf(window).unwrap().is_typing());
    let page = iced::Point::new(420.0, 400.0);
    carry(&mut driver, window, b, Some(page));
    assert_eq!(driver.prev.new_window_card, Some(window));
    carry(&mut driver, window, b, Some(iced::Point::new(250.0, 20.0)));
    assert_eq!(driver.prev.new_window_card, None);
    carry(&mut driver, window, b, Some(page));
    carry(&mut driver, window, b, None);
    assert_eq!(
        (
            driver.prev.new_window_card,
            driver.prev.windows.len(),
            driver.tabs(window)
        ),
        (None, 1, vec![a, b])
    );
    carry(&mut driver, window, b, Some(page));
    driver.send(drag_out(window, b, page));
    assert_eq!(
        (driver.prev.new_window_card, driver.prev.windows.len()),
        (None, 2)
    );
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);
    assert_eq!(
        (
            driver.tabs(window),
            driver.tabs(moved),
            driver.prev.active(window)
        ),
        (vec![a], vec![b], Some(a))
    );
    assert_eq!(driver.prev.windows[&moved].size, size);
    assert_eq!(
        driver.prev.windows[&moved].position,
        Some(iced::Point::new(
            CORNER.x + page.x - 487.0,
            CORNER.y + page.y - GRAB_TOP
        ))
    );
    assert!(!driver.pdf(moved).unwrap().is_typing());
    assert_eq!((shown(&driver, &second), shown(&driver, &first)), (1, 1));
    driver.send(Message::Perform(moved, Action::Save));
    wait_saved_grade(&mut driver, b, &second, "C+ 78/100");
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());

    // 2. Own page card suppressed in fullscreen, under menu, or when alone
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    row_drawn(&driver, window);
    let stays = |d: &mut Driver, doc: DocId, tabs: &[DocId], what: &str| {
        carry(d, window, doc, Some(page));
        assert_eq!(d.prev.new_window_card, None, "{what}");
        d.send(drag_out(window, doc, page));
        assert_eq!(
            (d.prev.windows.len(), d.tabs(window)),
            (1, tabs.to_vec()),
            "{what}"
        );
    };
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = true;
    stays(&mut driver, b, &[a, b], "full screen");
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = false;
    driver.send_pdf(
        b,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
    );
    assert!(driver.pdf(window).unwrap().blocks_title_bar_drag());
    stays(&mut driver, b, &[a, b], "menu");
    driver.send_pdf(b, pdf_window::Message::Overflow(None));
    driver.send(Message::Strip(window, StripMessage::Close(a)));
    assert!(driver.run_until(LIMIT, |d| d.prev.tab(a).is_none()));
    stays(&mut driver, b, &[b], "alone");

    // 3. Target window showing unsaved choice or menu refuses drop until dismissed
    let (dir, first, _, mut driver, window, a, b) = two_tabs();
    let (_, other, c, corner) =
        window_beside(&mut driver, dir.path(), &first, "Waiting.pdf", window);
    row_drawn(&driver, other);
    let end = driver.prev.windows[&other].size.width - 60.0;
    let onto = over_row(&driver, window, other, end);
    assert_eq!(onto.x, corner.x - CORNER.x + end);
    driver.prev.ask_unsaved(c);
    assert!(driver.pdf(other).unwrap().blocks_title_bar_drag());
    driver.send(drag_out(window, b, onto));
    assert_eq!(
        (
            driver.tabs(window),
            driver.tabs(other),
            driver.prev.active(other)
        ),
        (vec![a, b], vec![c], Some(c))
    );
    driver.unsaved_choice(c, pdf_window::UnsavedChoice::Cancel);
    driver.send_pdf(
        c,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
    );
    driver.send(drag_out(window, b, onto));
    assert_eq!(driver.tabs(other), [c]);
    driver.send_pdf(c, pdf_window::Message::Overflow(None));
    driver.send(drag_out(window, b, onto));
    assert_eq!(
        (driver.tabs(other), driver.tabs(window)),
        (vec![c, b], vec![a])
    );
}

#[test]
fn tab_reorder_gap_landing_preview_and_edge_drop() {
    // 1. Reorder keeps typing & writes grade only to its file
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (third, _, c) = open_copy(&mut driver, dir.path(), &first, "Third student.pdf", true);
    assert_eq!(driver.tabs(window), [a, b, c]);
    let (first_before, third_before) = (
        std::fs::read(&first).unwrap(),
        std::fs::read(&third).unwrap(),
    );
    driver.send(Message::Strip(window, StripMessage::Select(b)));
    click_field(&mut driver, window, "name");
    driver.send_edit(b, EditMessage::FieldInput("A- 91/100".into()));
    for (doc, to, expected) in [(b, 2, [a, c, b]), (a, 1, [c, a, b]), (c, 9, [a, b, c])] {
        driver.send(Message::Strip(window, StripMessage::Reorder { doc, to }));
        assert_eq!(
            (driver.tabs(window), driver.prev.active(window)),
            (expected.to_vec(), Some(b))
        );
    }
    assert!(driver.pdf(window).unwrap().is_typing());
    let save = driver.prev.shortcut(b, Action::Save);
    driver.add(save);
    wait_saved_grade(&mut driver, b, &second, "A- 91/100");
    assert_eq!(
        (
            std::fs::read(&first).unwrap(),
            std::fs::read(&third).unwrap()
        ),
        (first_before, third_before)
    );

    // 2. Join another window only over its row at the opened gap + drag preview lifecycle
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (_, other, c, _) = window_beside(&mut driver, dir.path(), &first, "Other.pdf", window);
    driver.send(Message::WindowFocused(other));
    let (_, _, d) = open_copy(&mut driver, dir.path(), &first, "Other two.pdf", true);
    driver.send(Message::WindowFocused(window));
    assert_eq!(driver.tabs(other), [c, d]);
    row_drawn(&driver, window);
    row_drawn(&driver, other);

    let onto = over_row(&driver, window, other, 150.0);
    carry(&mut driver, window, b, Some(onto));
    assert_eq!(
        (
            driver.prev.windows[&other].strip.incoming(),
            driver.prev.windows[&window].strip.incoming()
        ),
        (Some(b), None)
    );
    assert!(!driver.prev.drag_preview.as_ref().unwrap().visible);
    let row = driver.prev.windows[&other].strip.bounds.get().unwrap();
    let (from, to) = (
        driver.prev.windows[&window].position.unwrap(),
        driver.prev.windows[&other].position.unwrap(),
    );
    for (dy, expected) in [(-0.5, Some(b)), (0.5, None), (9., None)] {
        let at = iced::Point::new(
            to.x - from.x + row.center_x(),
            to.y - from.y + row.y + row.height + dy,
        );
        carry(&mut driver, window, b, Some(at));
        assert_eq!(driver.prev.windows[&other].strip.incoming(), expected);
    }
    let page = iced::Point::new(300.0, 300.0);
    carry(&mut driver, window, b, Some(page));
    let source = &driver.prev.windows[&window];
    let expected_frame = drag_preview::preview_frame(source.size, source.strip.bounds.get(), 0.0);
    let preview = driver.prev.drag_preview.clone().expect("drag preview");
    assert_eq!(
        (preview.source, preview.doc, preview.frame, preview.visible),
        (window, b, expected_frame, true)
    );
    assert_eq!(
        preview.pointer,
        source.position.unwrap() + iced::Vector::new(page.x, page.y)
    );
    assert_eq!(preview.corner(), preview.pointer - expected_frame.anchor);
    assert!(expected_frame.size.width < source.size.width / 2.0);
    let lower = iced::Point::new(320.0, 420.0);
    carry(&mut driver, window, b, Some(lower));
    assert_eq!(
        driver.prev.drag_preview.as_ref().unwrap().ticket,
        preview.ticket
    );
    carry(&mut driver, window, b, None);
    assert!(
        driver.prev.drag_preview.is_none()
            && driver.prev.windows[&other].strip.incoming().is_none()
    );

    let other_page = over_row(&driver, window, other, 300.0) + iced::Vector::new(0.0, 200.0);
    driver.edit(window, fill(&second, "Own window over a page"));
    driver.send(drag_out(window, b, other_page));
    assert_eq!(
        (driver.tabs(window), driver.tabs(other)),
        (vec![a, b], vec![c, d])
    );
    carry(&mut driver, window, b, Some(page));
    driver.send(drag_out(window, b, below(&driver, window)));
    assert!(driver.prev.drag_preview.is_none() && !driver.prev.windows[&window].strip.previewed());
    let (own, _) = driver.prev.locate(b).unwrap();
    assert!(own != window && own != other);
    wait_saved_grade(&mut driver, b, &second, "Own window over a page");
    place(&mut driver, own, iced::Point::new(100.0, 900.0));
    driver.send(Message::WindowFocused(own));
    let between = over_row(&driver, own, other, 400.0);
    carry(&mut driver, own, b, Some(between));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), Some(b));
    driver.prev.windows[&other].strip.landing.set(Some(1));
    driver.send(drag_out(own, b, between));
    assert_eq!(
        (driver.tabs(other), driver.prev.active(other)),
        (vec![c, b, d], Some(b))
    );
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&own)));
    assert_eq!(
        (driver.prev.windows.len(), driver.tabs(window)),
        (2, vec![a])
    );
    assert_eq!(
        field_on_disk(&second, "name").value,
        "Own window over a page"
    );

    // 3. Reading edge drop keeps neighbor and grade
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    row_drawn(&driver, window);
    click_field(&mut driver, window, "name");
    driver.send_edit(b, EditMessage::FieldInput("Edge 84".into()));
    let size = driver.prev.windows[&window].size;
    driver.pdf(window).unwrap().lay_out_canvas(iced::Rectangle {
        x: 0.,
        y: 92.,
        width: size.width,
        height: size.height - 92.,
    });
    driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let edge = iced::Point::new(size.width - 22.0, size.height * 0.5);
    carry(&mut driver, window, b, Some(edge));
    driver.send(drag_out(window, b, edge));
    assert_eq!(
        (
            driver.prev.windows.len(),
            driver.tabs(window),
            driver.prev.active(window)
        ),
        (1, vec![a, b], Some(b))
    );
    assert_eq!(
        driver.prev.windows[&window].pair().and_then(|p| p.other(b)),
        Some(a)
    );
    assert_eq!((shown(&driver, &second), shown(&driver, &first)), (1, 1));
    driver.send(Message::Perform(window, Action::Save));
    driver.send(Message::Strip(window, StripMessage::Select(a)));
    wait_saved_grade(&mut driver, b, &second, "Edge 84");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());
}

#[test]
fn merge_all_windows_gathers_every_tab_with_its_edits() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (third, other, c, _) = window_beside(&mut driver, dir.path(), &first, "Third.pdf", window);
    let notes: Vec<_> = ["One.md", "Two.md"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("# {name}\n\nNotes.\n")).unwrap();
            driver.send(Message::External(External::OpenPaths(vec![path.clone()])));
            assert!(driver.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
            driver
                .prev
                .locate(driver.prev.tab_showing(&path).unwrap())
                .unwrap()
                .0
        })
        .collect();
    assert!(notes[0] != notes[1] && driver.prev.windows.len() == 4);
    let first_before = std::fs::read(&first).unwrap();

    driver.send(Message::WindowFocused(other));
    click_field(&mut driver, other, "name");
    driver.send_edit(c, EditMessage::FieldInput("C 74/100".into()));
    driver.edit(window, fill(&second, "Merged in"));
    driver.send(Message::Strip(window, StripMessage::Select(a)));
    driver.send(Message::WindowFocused(window));
    assert!(driver.prev.can_merge_windows());

    driver.send(Message::Perform(window, Action::MergeAllWindows));
    assert_eq!(driver.prev.windows.len(), 1);
    assert_eq!(driver.prev.active(window), Some(a));
    let tabs = driver.tabs(window);
    assert_eq!(&tabs[..3], &[a, b, c]);
    assert_eq!(tabs.len(), 5);
    for name in ["One.md", "Two.md"] {
        assert!(tabs[3..].contains(&driver.prev.tab_showing(&dir.path().join(name)).unwrap()));
    }
    assert!(!driver.prev.can_merge_windows() && !driver.exited);
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&other)
        && notes.iter().all(|id| d.closed.contains(id))
        && d.focused.last() == Some(&window)));
    wait_saved_grade(&mut driver, c, &third, "C 74/100");
    wait_saved_grade(&mut driver, b, &second, "Merged in");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
}

#[test]
fn a_combine_list_stays_when_another_begins_or_windows_are_merged() {
    let (dir, first, _, mut driver, window, ..) = two_tabs();
    let (_, other, c, _) = window_beside(&mut driver, dir.path(), &first, "Third.pdf", window);
    let combine = driver.prev.open_combine_dialog(other);
    driver.add(combine);
    let listed = |d: &Driver| {
        let dialog = d.prev.combine_dialog.as_ref().unwrap();
        (dialog.id, dialog.window, dialog.all_paths())
    };
    assert!(driver.run_until(LIMIT, |d| listed(d).2.len() == 1));
    let before = listed(&driver);

    driver.focused.clear();
    let again = driver.prev.open_combine_dialog(window);
    driver.add(again);
    assert!(driver.run_until(LIMIT, |d| d.focused == [other]));
    assert_eq!(listed(&driver), before);

    driver.send(Message::Perform(window, Action::MergeAllWindows));
    // waits: proves that the other window is not closed.
    assert!(!driver.run_until(Duration::from_millis(100), |d| d.closed.contains(&other)));
    assert_eq!(driver.tabs(other), [c]);
    assert_eq!(listed(&driver), before);

    driver.prev.combine_dialog.as_mut().unwrap().entries.clear();
    driver.send(Message::Perform(window, Action::MergeAllWindows));
    assert!(driver.run_until(LIMIT, |d| d.closed.contains(&other)));
    assert!(driver.tabs(window).contains(&c));
}

#[test]
fn empty_tabs_need_no_notice_timers_but_recurring_warnings_still_do() {
    let (_dir, _, _, mut driver, _, a, b) = two_tabs();
    let app = &mut driver.prev;
    for id in [a, b] {
        app.tab_mut(id).unwrap().notice = None;
    }
    let _ = app.time_notices();
    assert!(app.notices_seen.is_empty());
    for _ in 0..2 {
        app.tab_mut(a).unwrap().notice = Some("Save failed".into());
        let _ = app.time_notices();
        assert_eq!(app.notices_seen[&a], ["Save failed"]);
        app.tab_mut(a).unwrap().notice = Some("Try a copy".into());
        app.expire_notice(a, "Save failed");
        assert_eq!(app.tab(a).unwrap().notice.as_deref(), Some("Try a copy"));
        app.expire_notice(a, "Try a copy");
        let _ = app.time_notices();
        assert!(app.notices_seen.is_empty());
    }
}

#[test]
fn paired_pdfs_save_each_grade_once_and_ignore_a_stale_activation() {
    use pdf_window::PaneAction;
    use prev::pdf::PaperMode;
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.send(Message::Perform(window, Action::CompareTabs));
    assert_eq!(
        driver.prev.windows[&window].pair().unwrap().other(a),
        Some(b)
    );
    let activate = |front, other| Message::Pair(window, front, other, PaneAction::Activate);
    for (doc, peer, mark, mode) in [
        (b, a, "Second 81", PaperMode::Hearth),
        (a, b, "First 96", PaperMode::Night),
    ] {
        assert_eq!(driver.prev.doc(window), doc);
        driver.send(Message::External(External::Menu(Action::Paper(mode))));
        assert_eq!(driver.viewer(window).paper_mode(), mode);
        click_field(&mut driver, window, "name");
        driver.send_edit(doc, EditMessage::FieldInput(mark.into()));
        driver.send(Message::Perform(window, Action::Save));
        driver.send(activate(doc, peer));
        driver.send(activate(doc, peer));
        assert_eq!(driver.prev.doc(window), peer);
    }
    assert!(driver.run_until(LIMIT, |d| {
        [a, b]
            .iter()
            .all(|&doc| d.prev.save_state(doc) == SaveState::Saved)
    }));
    assert_eq!(field_on_disk(&first, "name").value, "First 96");
    assert_eq!(field_on_disk(&second, "name").value, "Second 81");
    assert_eq!(driver.tabs(window), [a, b]);
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| d.tabs(window) == [a]));
    assert_eq!(driver.prev.doc(window), a);
    assert!(driver.prev.windows[&window].pair().is_none());
}

#[test]
fn paired_pdfs_switch_then_immediate_close_keeps_a_live_grade_in_the_original_file() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.send(Message::Perform(window, Action::CompareTabs));
    click_field(&mut driver, window, "name");
    driver.send_edit(b, EditMessage::FieldInput("Needs units".into()));
    driver.send(Message::Pair(
        window,
        b,
        a,
        pdf_window::PaneAction::Activate,
    ));
    assert_eq!(driver.prev.doc(window), a);
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| d.tabs(window) == [b]));
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(field_on_disk(&second, "name").value, "Needs units");
}

#[test]
fn close_empty_split_or_close_owner_keeps_typing_on_its_student() {
    for exit_first in [false, true] {
        let (_dir, first, second, mut driver, window, a, b) = two_tabs();
        let untouched = std::fs::read(&first).unwrap();
        click_field(&mut driver, window, "name");
        driver.send_edit(b, EditMessage::FieldInput("Score 93".into()));
        driver.send(Message::External(External::Menu(Action::ToggleSplitView)));
        let w = &driver.prev.windows[&window];
        let ticket = w.choosing().unwrap().ticket;
        assert_eq!((ticket.owner, w.active_tab().id), (b, b));
        assert_eq!(
            w.active_tab().content.share_path(false),
            Some(second.as_path())
        );
        assert!(driver.prev.menu_state().export && driver.tabs(window) == [a, b]);
        if exit_first {
            driver.send(Message::Choose(ticket, paired::Choice::Close));
            assert!(driver.prev.windows[&window].comparison_state.is_none());
            assert_eq!(driver.prev.active(window), Some(b));
            driver.send(Message::Perform(window, Action::Save));
        }
        driver.send(Message::Perform(window, Action::CloseWindow));
        assert!(driver.run_until(LIMIT, |d| d.tabs(window) == [a]));
        assert_eq!(field_on_disk(&second, "name").value, "Score 93");
        assert_eq!(std::fs::read(&first).unwrap(), untouched);
        assert_eq!(driver.prev.active(window), Some(a));
        assert!(driver.prev.windows[&window].comparison_state.is_none());
    }
}

#[test]
fn blank_split_export_share_page_and_quit_use_only_the_filled_document() {
    use prev_pdf::engine::Engine;
    use prev_pdf::mupdf_engine::MupdfEngine;
    for action in ["export", "share", "quit"] {
        let (dir, first, second, mut driver, window, _, owner) = two_tabs();
        let untouched = std::fs::read(&first).unwrap();
        driver.send(Message::External(External::Menu(Action::ToggleSplitView)));
        driver.send(Message::External(External::Menu(Action::SwapSides)));
        assert_eq!(
            driver.prev.windows[&window]
                .choosing()
                .unwrap()
                .ticket
                .owner,
            owner
        );
        driver.edit(window, fill(&second, "Score 85"));
        driver.send(Message::External(External::Menu(Action::Page(
            pdf_window::PageAction::RotateRight,
        ))));
        match action {
            "export" => {
                assert!(driver.run_until(LIMIT, |d| !d.viewer(window).page_change_pending()));
                let copy = dir.path().join("Returned.pdf");
                driver.export(window, &[], &copy);
                assert!(driver.run_until(LIMIT, |d| copy.is_file()
                    && d.prev.save_state(owner) == SaveState::Saved));
                assert_eq!(field_on_disk(&copy, "name").value, "Score 85");
            }
            "share" => {
                driver.send(Message::External(External::SaveForShare));
                assert_eq!(driver.prev.share_wait.as_ref().unwrap().doc, owner);
                assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
                assert!(
                    driver
                        .pdf(window)
                        .unwrap()
                        .share_status()
                        .permits(second.is_file())
                );
            }
            _ => {
                driver.quit(window);
                assert!(driver.run_until(LIMIT, |d| d.exited));
            }
        }
        assert_eq!(std::fs::read(&first).unwrap(), untouched);
        assert_eq!(field_on_disk(&second, "name").value, "Score 85");
        let page = MupdfEngine.open(&second).unwrap().page_size(0).unwrap();
        assert_eq!((page.width, page.height), (792., 612.), "{action}");
    }
}

#[test]
fn both_pages_of_a_comparison_hear_the_command_key_and_losing_the_window() {
    let (dir, first) = prev_test_kit::save::form_in_folder();
    let note = dir.path().join("Rubric.md");
    std::fs::write(&note, "# Rubric\n").unwrap();
    let (mut d, window) = Driver::new().with_file(&first);
    d.send(Message::WindowFocused(window));
    let pdf = d.prev.doc(window);
    d.send(Message::External(External::OpenPaths(vec![note.clone()])));
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()));
    let text = d.prev.doc(window);
    d.send(Message::Strip(window, StripMessage::Select(pdf)));
    assert!(d.run_until(LIMIT, |d| d.pdf(window).unwrap().viewer().is_some()));
    d.send(Message::External(External::Menu(Action::ToggleSplitView)));
    let ticket = d.prev.windows[&window].choosing().unwrap().ticket;
    d.send(Message::Choose(ticket, paired::Choice::Tab(text)));
    assert!(d.prev.windows[&window].pair().is_some());
    let panning = |d: &mut Driver| {
        let Content::Document(document) = &d.prev.tab(text).unwrap().content else {
            unreachable!()
        };
        document.markdown.as_ref().unwrap().is_command_panning()
    };
    d.send(Message::Modifiers(window, Modifiers::COMMAND));
    assert_eq!(d.prev.doc(window), pdf);
    assert!(panning(&mut d));
    d.send(Message::WindowUnfocused(window));
    assert!(!panning(&mut d));
}
