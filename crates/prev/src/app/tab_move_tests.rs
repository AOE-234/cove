//! Wish 144: a tab dragged out of its window takes its document, with
//! every edit not yet written, to its new window, and Save, Close and
//! Quit treat it there as they did before. Headless, through the real app
//! and real document threads; what reaches each file is read back from it.
use super::*;
use crate::app::save_tests::{Driver, click_field, field_on_disk, fill, form_in_folder};
use prev::pdf::layout::{Area, Fit};
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::viewer::{PdfMessage, Zoom};
use std::time::Duration;
use tabs::StripMessage;

const LIMIT: Duration = Duration::from_secs(15);

/// Where the test windows sit on the screen.
const CORNER: iced::Point = iced::Point::new(100.0, 100.0);

/// A window holding two form PDFs as tabs, the second in front, at
/// `CORNER` on the screen.
fn two_tabs() -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    Driver,
    window::Id,
    DocId,
    DocId,
) {
    let (dir, first) = form_in_folder();
    let second = dir.path().join("Second student.pdf");
    std::fs::copy(&first, &second).unwrap();
    let mut driver = Driver::new();
    let window = driver.open(&first);
    driver.send(Message::WindowFocused(window));
    let a = driver.prev.doc(window);
    driver.send(Message::External(External::OpenPaths(vec![second.clone()])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let b = driver.prev.doc(window);
    assert_ne!(a, b);
    assert!(driver.run_until(LIMIT, |driver| {
        driver.pdf(window).unwrap().viewer().is_some()
    }));
    place(&mut driver, window, CORNER);
    (dir, first, second, driver, window, a, b)
}

/// Window `id` is open on the screen with its top-left corner at `corner`.
fn place(driver: &mut Driver, id: window::Id, corner: iced::Point) {
    let window = driver.prev.windows.get_mut(&id).unwrap();
    window.position = Some(corner);
    window.native_open = true;
}

/// The tab `doc` of window `id`, pulled out of its row and let go at
/// `to`, in that window's coordinates.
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

/// Window `id`'s tab row as Cove draws it, under its 54 pt reading bar.
fn row_drawn(driver: &Driver, id: window::Id) {
    let window = &driver.prev.windows[&id];
    window.strip.bounds.set(Some(iced::Rectangle::new(
        iced::Point::new(0.0, 54.0),
        Size::new(window.size.width, tabs::HEIGHT),
    )));
}

/// The middle of window `target`'s tab row, `x` in from its left, in
/// window `source`'s coordinates.
fn over_row(driver: &Driver, source: window::Id, target: window::Id, x: f32) -> iced::Point {
    let from = driver.prev.windows[&source].position.unwrap();
    let to = driver.prev.windows[&target].position.unwrap();
    iced::Point::new(to.x + x - from.x, to.y + 54.0 + 16.0 - from.y)
}

/// Somewhere below window `id`, on no window.
fn below(driver: &Driver, id: window::Id) -> iced::Point {
    iced::Point::new(300.0, driver.prev.windows[&id].size.height + 200.0)
}

fn tabs_of(driver: &Driver, id: window::Id) -> Vec<DocId> {
    driver.prev.windows[&id]
        .tabs
        .iter()
        .map(|tab| tab.id)
        .collect()
}

/// How many tabs, in every window, show `path`.
fn shown(driver: &Driver, path: &Path) -> usize {
    driver
        .prev
        .windows
        .values()
        .flat_map(|window| &window.tabs)
        .filter(|tab| match &tab.content {
            Content::Document(document) => document.shown_path() == path,
            Content::Start(_) => false,
        })
        .count()
}

/// A grade typed into a form field and not yet committed goes with the
/// tab into its new window, and Save there writes it into that student's
/// file, not the one left behind.
#[test]
fn a_typed_grade_dragged_out_is_saved_to_its_own_file() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    let size = driver.prev.windows[&window].size;
    click_field(&mut driver, window, "name");
    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("B+ 88/100".into())),
    ));
    assert!(driver.pdf(window).unwrap().is_typing());

    let to = below(&driver, window);
    driver.send(drag_out(window, b, to));

    assert_eq!(driver.prev.windows.len(), 2);
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);
    assert_eq!(tabs_of(&driver, window), [a]);
    assert_eq!(tabs_of(&driver, moved), [b]);
    assert_eq!(driver.prev.active(window), Some(a));
    let new = &driver.prev.windows[&moved];
    assert_eq!(new.size, size);
    assert_eq!(new.kind, Kind::Reading);
    // Its top bar is under the pointer, as far in as the tab was.
    assert_eq!(
        new.position,
        Some(iced::Point::new(
            CORNER.x + to.x - 487.0,
            CORNER.y + to.y - GRAB_TOP
        ))
    );
    // The typing went into the document as the tab left, as switching
    // tabs commits it; the file is open once, in the new window.
    assert!(!driver.pdf(moved).unwrap().is_typing());
    assert_eq!(shown(&driver, &second), 1);
    assert_eq!(shown(&driver, &first), 1);

    driver.send(Message::Perform(moved, Action::Save));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "B+ 88/100"
    }));
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());
}

/// Closing the window a tab was dragged out of closes only what is left
/// in it; the moved document, its edit still being written, stays open
/// in its new window and its edit reaches its file.
#[test]
fn closing_the_old_window_keeps_the_moved_document() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.edit(window, fill(&second, "Moved, then old window closed"));
    driver.send(Message::Pdf(
        a,
        pdf_window::Message::Edit(EditMessage::Agent(Box::new(fill(&first, "Left behind")))),
    ));
    driver.send(drag_out(window, b, below(&driver, window)));
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);

    driver.send(Message::CloseRequested(window));
    assert!(!driver.prev.closing.contains_key(&b));
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&window)));
    assert!(!driver.closed.contains(&moved));
    assert_eq!(driver.prev.locate(b), Some((moved, 0)));
    assert!(driver.pdf(moved).unwrap().viewer().is_some());
    assert_eq!(field_on_disk(&first, "name").value, "Left behind");
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "Moved, then old window closed"
    }));
    // And it still closes as any window does, writing first.
    driver.edit(moved, fill(&second, "Last word"));
    driver.send(Message::CloseRequested(moved));
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&moved)));
    assert_eq!(field_on_disk(&second, "name").value, "Last word");
}

/// Quit waits for the moved document's edits in its new window as for
/// any other.
#[test]
fn quit_after_a_drag_out_writes_both_windows_first() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.send(drag_out(window, b, below(&driver, window)));
    let (moved, _) = driver.prev.locate(b).unwrap();
    for (doc, path, value) in [(a, &first, "Stayed"), (b, &second, "Moved")] {
        driver.send(Message::Pdf(
            doc,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(fill(path, value)))),
        ));
    }
    driver.quit(moved);
    assert!(driver.run_until(LIMIT, |driver| driver.exited));
    assert_eq!(field_on_disk(&first, "name").value, "Stayed");
    assert_eq!(field_on_disk(&second, "name").value, "Moved");
}

/// Let go over another Cove window of its kind, a tab joins its tabs and
/// shows there; its edit still reaches its own file. The last tab of a
/// window, let go on another's tab row, goes where it was let go, and its
/// emptied window closes, with nothing left in it to write.
#[test]
fn a_tab_let_go_on_another_window_joins_it() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let third = dir.path().join("Third student.pdf");
    std::fs::copy(&first, &third).unwrap();
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![third.clone()])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let c = driver.prev.tab_showing(&third).unwrap();
    let (other, _) = driver.prev.locate(c).unwrap();
    assert_ne!(other, window);
    let other_corner = iced::Point::new(1200.0, 100.0);
    place(&mut driver, other, other_corner);
    let third_before = std::fs::read(&third).unwrap();

    driver.edit(window, fill(&second, "Joined another window"));
    // Over the other window's tab row, after its one tab.
    row_drawn(&driver, other);
    driver.send(drag_out(window, b, over_row(&driver, window, other, 700.0)));
    assert_eq!(driver.prev.windows.len(), 2);
    assert_eq!(tabs_of(&driver, window), [a]);
    assert_eq!(tabs_of(&driver, other), [c, b]);
    assert_eq!(driver.prev.active(other), Some(b));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "Joined another window"
    }));
    assert_eq!(std::fs::read(&third).unwrap(), third_before);

    // The other window's row is now drawn under its 54 pt bar; the last
    // tab let go over its start lands first.
    driver.prev.windows[&other]
        .strip
        .bounds
        .set(Some(iced::Rectangle::new(
            iced::Point::new(0.0, 54.0),
            Size::new(driver.prev.windows[&other].size.width, tabs::HEIGHT),
        )));
    driver.send(Message::Pdf(
        a,
        pdf_window::Message::Edit(EditMessage::Agent(Box::new(fill(&first, "Last tab moved")))),
    ));
    let at = iced::Point::new(other_corner.x + 12.0, other_corner.y + 70.0);
    driver.send(drag_out(
        window,
        a,
        iced::Point::new(at.x - CORNER.x, at.y - CORNER.y),
    ));
    assert_eq!(tabs_of(&driver, other), [a, c, b]);
    assert_eq!(driver.prev.active(other), Some(a));
    assert!(!driver.prev.windows.contains_key(&window));
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&window)));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(a) == SaveState::Saved
            && field_on_disk(&first, "name").value == "Last tab moved"
    }));
    assert!(!driver.exited);
    assert_eq!(driver.prev.windows.len(), 1);
}

/// The last tab of a window let go on no other window moves its window
/// there, as macOS does, rather than opening another.
#[test]
fn the_last_tab_dragged_out_moves_its_window() {
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    driver.send(Message::Strip(window, StripMessage::Close(b)));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.tab(b).is_none()));
    assert_eq!(tabs_of(&driver, window), [a]);
    let to = below(&driver, window);
    let task = driver.prev.update(drag_out(window, a, to));
    // What the update asks for at once; timers it starts run on.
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
    assert_eq!(driver.prev.windows.len(), 1);
    assert_eq!(tabs_of(&driver, window), [a]);
}

/// A tab waiting to close, or asking first, a window in full screen or
/// under Settings, and a quit under way keep their tabs where they are.
#[test]
fn a_tab_that_must_stay_does_not_move() {
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    let stays = |driver: &mut Driver, what: &str| {
        let to = below(driver, window);
        driver.send(drag_out(window, b, to));
        assert_eq!(driver.prev.windows.len(), 1, "{what}");
        assert_eq!(tabs_of(driver, window), [a, b], "{what}");
    };
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = true;
    stays(&mut driver, "full screen");
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = false;
    driver.prev.windows.get_mut(&window).unwrap().settings_open = true;
    stays(&mut driver, "Settings");
    driver.prev.windows.get_mut(&window).unwrap().settings_open = false;
    driver.prev.close_prompts.insert(b, Scope::Tab);
    stays(&mut driver, "asking about unsaved edits");
    driver.prev.close_prompts.clear();
    driver.prev.closing.insert(
        a,
        CloseWait {
            ticket: 0,
            scope: Scope::Window(window),
        },
    );
    stays(&mut driver, "its window closing");
    driver.prev.closing.clear();
    driver.prev.quitting = true;
    assert!(!driver.prev.can_move_tab(b), "quitting");
    driver.prev.quitting = false;
    assert!(driver.prev.can_move_tab(b));
    // And then it does.
    let to = below(&driver, window);
    driver.send(drag_out(window, b, to));
    assert_eq!(driver.prev.windows.len(), 2);
}

/// A PDF moved to a new window shows the same page, zoom and point there
/// once its new view is laid out, as a fresh scroller there reports the
/// top of the document first; one fitted to its width keeps fitting it.
#[test]
fn a_moved_pdf_keeps_its_page_zoom_and_place() {
    let (dir, _, _, mut driver, window, _, b) = two_tabs();
    let packet = dir.path().join("Packet.pdf");
    let mut document = prev_pdf::PictureDocument::new();
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    for _ in 0..3 {
        document
            .add(
                &pixel,
                prev_pdf::geometry::Size::new(600., 800.),
                prev_pdf::geometry::Rect::new(0., 0., 1., 1.),
            )
            .unwrap();
    }
    std::fs::write(&packet, document.finish().unwrap()).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![packet.clone()])));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.open_batches.is_empty()
            && driver.pdf(window).and_then(PdfWindow::viewer).is_some()
    }));
    let doc = driver.prev.doc(window);
    assert_ne!(doc, b);
    let send = |driver: &mut Driver, message| {
        driver.send(Message::Pdf(doc, pdf_window::Message::Viewer(message)));
    };
    send(
        &mut driver,
        PdfMessage::GoTo {
            page: 1,
            point: None,
        },
    );
    send(&mut driver, PdfMessage::Zoom(Zoom::To(1.5)));
    send(
        &mut driver,
        PdfMessage::ScrollBy {
            dx: 53.5,
            dy: 63.25,
        },
    );
    let viewer = driver.pdf(window).unwrap().viewer().unwrap();
    let before = (viewer.current, viewer.layout.zoom, viewer.view);

    driver.send(drag_out(window, doc, below(&driver, window)));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, window);
    send(
        &mut driver,
        PdfMessage::ViewChanged(Area {
            x: 0.,
            y: 0.,
            ..before.2
        }),
    );
    let viewer = driver.pdf(moved).unwrap().viewer().unwrap();
    assert_eq!((viewer.current, viewer.layout.zoom, viewer.view), before);

    // Fitted to its width, moved back: still fitted, at the same point.
    send(&mut driver, PdfMessage::Zoom(Zoom::FitWidth));
    let viewer = driver.pdf(moved).unwrap().viewer().unwrap();
    let before = (viewer.current, viewer.layout.zoom, viewer.view);
    assert_eq!(viewer.fit, Fit::Width);
    place(&mut driver, moved, iced::Point::new(1200.0, 100.0));
    row_drawn(&driver, window);
    driver.send(drag_out(
        moved,
        doc,
        over_row(&driver, moved, window, 600.0),
    ));
    assert_eq!(driver.prev.locate(doc).map(|(id, _)| id), Some(window));
    send(
        &mut driver,
        PdfMessage::ViewChanged(Area {
            x: 0.,
            y: 0.,
            ..before.2
        }),
    );
    let viewer = driver.pdf(window).unwrap().viewer().unwrap();
    assert_eq!(viewer.fit, Fit::Width);
    assert_eq!((viewer.current, viewer.layout.zoom, viewer.view), before);
}

/// A Markdown page moved to a new window is scrolled back to where it was
/// once that window has opened.
#[test]
fn a_moved_markdown_page_is_scrolled_back_once_its_window_knows_its_title_bar() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let notes = root.join("Lab notes.md");
    let more = root.join("More notes.md");
    let long = (1..200)
        .map(|n| format!("Paragraph {n} of the lab notes.\n\n"))
        .collect::<String>();
    std::fs::write(&notes, &long).unwrap();
    std::fs::write(&more, "# More").unwrap();
    let mut driver = Driver::new();
    driver.send(Message::External(External::OpenPaths(vec![
        notes.clone(),
        more.clone(),
    ])));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.open_batches.is_empty() && driver.prev.tab_showing(&more).is_some()
    }));
    let doc = driver.prev.tab_showing(&notes).unwrap();
    let (window, _) = driver.prev.locate(doc).unwrap();
    assert_eq!(driver.prev.windows[&window].tabs.len(), 2);
    place(&mut driver, window, CORNER);
    driver.send(Message::Strip(window, StripMessage::Select(doc)));
    driver.prev.markdown_mut(doc).unwrap().scrolled_to(640.0);
    assert_eq!(driver.prev.markdown_mut(doc).unwrap().scroll_place(), 640.0);

    driver.send(drag_out(window, doc, below(&driver, window)));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, window);
    assert_eq!(driver.prev.carried.get(&doc), Some(&Carry::Markdown(640.0)));
    assert_eq!(
        driver.prev.windows[&moved].title_bar, driver.prev.windows[&window].title_bar,
        "the new window starts with its old window's title bar"
    );
    driver.prev.windows.get_mut(&moved).unwrap().title_bar = 0.0;
    // Not yet: the page is built afresh once the title bar is known.
    driver.send(Message::WindowOpened(moved));
    assert_eq!(driver.prev.carried.get(&doc), Some(&Carry::Markdown(640.0)));
    #[cfg(target_os = "macos")]
    {
        driver.send(Message::TitleBarMeasured(moved, 28.0));
        assert!(driver.prev.carried.is_empty());
    }
    assert!(driver.prev.markdown_mut(doc).is_some());
}

/// Opens `name`, a copy of `like`, in a window of its own next to window
/// `beside`, its left edge 100 pt past that window's right edge.
fn window_beside(
    driver: &mut Driver,
    dir: &Path,
    like: &Path,
    name: &str,
    beside: window::Id,
) -> (window::Id, DocId, iced::Point) {
    let path = dir.join(name);
    std::fs::copy(like, &path).unwrap();
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![path.clone()])));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.open_batches.is_empty()
            && driver
                .prev
                .tab_showing(&path)
                .and_then(|doc| driver.prev.tab(doc))
                .is_some()
    }));
    let doc = driver.prev.tab_showing(&path).unwrap();
    let (id, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(id, beside);
    assert!(driver.run_until(LIMIT, |driver| {
        driver.pdf(id).and_then(PdfWindow::viewer).is_some()
    }));
    let width = driver.prev.windows[&beside].size.width;
    let corner = iced::Point::new(CORNER.x + width + 100.0, CORNER.y);
    place(driver, id, corner);
    (id, doc, corner)
}

/// Round 2 (Astra's panel, finding 1): let go over its own window, the
/// front window there, a tab never reaches a window behind that point. Over
/// its own top bar, above its tab row, it stays where it is. Over its own
/// page it used to stay too; wish 184, the reader, 10 Dec: "What about pulling a
/// tab out on its own window? And dropping it there can it open a new
/// window? If not build that". It now gets a window of its own there, as
/// anywhere else, and still not the window behind; a window's only tab
/// stays. Let go over the part of that window's tab row that shows, it
/// goes there.
#[test]
fn a_tab_let_go_on_its_own_window_never_reaches_one_behind() {
    let (dir, first, _, mut driver, front, a, b) = two_tabs();
    let third = dir.path().join("Window behind.pdf");
    std::fs::copy(&first, &third).unwrap();
    driver.send(Message::OpenInTabs(false));
    driver.send(Message::External(External::OpenPaths(vec![third.clone()])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let c = driver.prev.tab_showing(&third).unwrap();
    let (back, _) = driver.prev.locate(c).unwrap();
    assert_ne!(back, front);
    // The window behind starts 200 pt right of the front one, so most of
    // it is covered and its right part shows.
    place(
        &mut driver,
        back,
        iced::Point::new(CORNER.x + 200.0, CORNER.y),
    );
    driver.send(Message::WindowFocused(back));
    driver.send(Message::WindowFocused(front));
    row_drawn(&driver, front);

    // Over its own top bar, above its tab row: it stays.
    for to in [iced::Point::new(250.0, 20.0), iced::Point::new(600.0, 30.0)] {
        driver.send(drag_out(front, b, to));
        assert_eq!(driver.prev.windows.len(), 2, "let go at {to:?}");
        assert_eq!(tabs_of(&driver, front), [a, b], "let go at {to:?}");
        assert_eq!(tabs_of(&driver, back), [c], "let go at {to:?}");
    }

    // Only the visible card detaches a tab. A miss must not reach the
    // window behind this one either.
    let (top, area) = driver.prev.page_area(front).unwrap();
    let card = pdf_window::join_card_bounds(area).center() + iced::Vector::new(0., top);
    let blank = iced::Point::new(600., 300.);
    carry(&mut driver, front, b, Some(card));
    carry(&mut driver, front, b, Some(blank));
    driver.send(drag_out(front, b, blank));
    assert_eq!(tabs_of(&driver, front), [a, b]);
    assert_eq!(tabs_of(&driver, back), [c]);
    carry(&mut driver, front, b, Some(card));
    driver.send(drag_out(front, b, card));
    let (own, _) = driver.prev.locate(b).unwrap();
    assert!(own != front && own != back);
    assert_eq!(tabs_of(&driver, front), [a]);
    assert_eq!(tabs_of(&driver, back), [c]);
    assert_eq!(driver.prev.windows.len(), 3);

    // Its window's only tab, let go over its own page: it stays.
    driver.send(drag_out(front, a, iced::Point::new(600.0, 300.0)));
    assert_eq!(tabs_of(&driver, front), [a]);
    assert_eq!(driver.prev.windows.len(), 3);

    // Over the part of the window behind's tab row that shows: it joins it.
    place(&mut driver, own, iced::Point::new(100.0, 900.0));
    let width = driver.prev.windows[&front].size.width;
    row_drawn(&driver, back);
    driver.send(drag_out(
        own,
        b,
        over_row(&driver, own, back, width - 200.0 + 100.0),
    ));
    assert_eq!(tabs_of(&driver, back), [c, b]);
    assert_eq!(tabs_of(&driver, front), [a]);
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&own)));
}

/// Tab `doc` of window `id`, pulled out of its row, carried over `at` (in
/// that window's coordinates), or back in its row or Escape pressed
/// (`None`), as the row reports it.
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

/// Wish 184, the reader, 10 Dec: "What about pulling a tab out on its own window?
/// And dropping it there can it open a new window? If not build that". In a
/// window with two tabs, a tab pulled down out of the row and over that
/// window's page brings up the Open in New Window card there, and only
/// there: not over its top bar, and not once it is back in its row or
/// Escape is pressed, which leave both tabs where they were. Let go over
/// the page, the document opens in its own new window, its top bar under
/// the pointer, the grade still being typed in it carried along, and is
/// gone from the old window; Save there writes the grade to that student's
/// file only.
#[test]
fn a_tab_let_go_on_its_own_page_opens_in_a_new_window_with_its_edits() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    let size = driver.prev.windows[&window].size;
    row_drawn(&driver, window);
    click_field(&mut driver, window, "name");
    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("C+ 78/100".into())),
    ));
    assert!(driver.pdf(window).unwrap().is_typing());

    let page = iced::Point::new(420.0, 400.0);
    assert!(page.y < size.height);
    carry(&mut driver, window, b, Some(page));
    assert_eq!(driver.prev.new_window_card, Some(window), "over its page");
    carry(&mut driver, window, b, Some(iced::Point::new(250.0, 20.0)));
    assert_eq!(driver.prev.new_window_card, None, "over its top bar");
    carry(&mut driver, window, b, Some(page));
    assert_eq!(driver.prev.new_window_card, Some(window));
    // Back in its row, or Escape: the card goes, and nothing moves.
    carry(&mut driver, window, b, None);
    assert_eq!(driver.prev.new_window_card, None, "back in its row");
    assert_eq!(driver.prev.windows.len(), 1);
    assert_eq!(tabs_of(&driver, window), [a, b]);

    carry(&mut driver, window, b, Some(page));
    driver.send(drag_out(window, b, page));
    assert_eq!(driver.prev.new_window_card, None, "the card stayed up");
    assert_eq!(driver.prev.windows.len(), 2);
    let (moved, _) = driver.prev.locate(b).unwrap();
    assert_ne!(moved, window);
    assert_eq!(tabs_of(&driver, window), [a]);
    assert_eq!(tabs_of(&driver, moved), [b]);
    assert_eq!(driver.prev.active(window), Some(a));
    let new = &driver.prev.windows[&moved];
    assert_eq!(new.size, size);
    // Its top bar is under the pointer, as far in as the tab was.
    assert_eq!(
        new.position,
        Some(iced::Point::new(
            CORNER.x + page.x - 487.0,
            CORNER.y + page.y - GRAB_TOP
        ))
    );
    assert!(!driver.pdf(moved).unwrap().is_typing());
    assert_eq!(shown(&driver, &second), 1);
    assert_eq!(shown(&driver, &first), 1);

    driver.send(Message::Perform(moved, Action::Save));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "C+ 78/100"
    }));
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());
}

/// Wish 184: a PDF let go over its own window's page shows the same page,
/// zoom and point in its new window once its view there is laid out, as
/// one let go away from every window does.
#[test]
fn a_pdf_let_go_on_its_own_page_keeps_its_page_zoom_and_place() {
    let (dir, _, _, mut driver, window, _, b) = two_tabs();
    let packet = dir.path().join("Packet.pdf");
    let mut document = prev_pdf::PictureDocument::new();
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    for _ in 0..3 {
        document
            .add(
                &pixel,
                prev_pdf::geometry::Size::new(600., 800.),
                prev_pdf::geometry::Rect::new(0., 0., 1., 1.),
            )
            .unwrap();
    }
    std::fs::write(&packet, document.finish().unwrap()).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![packet.clone()])));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.open_batches.is_empty()
            && driver.pdf(window).and_then(PdfWindow::viewer).is_some()
    }));
    let doc = driver.prev.doc(window);
    assert_ne!(doc, b);
    let send = |driver: &mut Driver, message| {
        driver.send(Message::Pdf(doc, pdf_window::Message::Viewer(message)));
    };
    send(
        &mut driver,
        PdfMessage::GoTo {
            page: 2,
            point: None,
        },
    );
    send(&mut driver, PdfMessage::Zoom(Zoom::To(1.25)));
    send(
        &mut driver,
        PdfMessage::ScrollBy {
            dx: 31.5,
            dy: 47.75,
        },
    );
    let viewer = driver.pdf(window).unwrap().viewer().unwrap();
    let before = (viewer.current, viewer.layout.zoom, viewer.view);

    row_drawn(&driver, window);
    driver.send(drag_out(window, doc, iced::Point::new(420.0, 400.0)));
    let (moved, _) = driver.prev.locate(doc).unwrap();
    assert_ne!(moved, window);
    send(
        &mut driver,
        PdfMessage::ViewChanged(Area {
            x: 0.,
            y: 0.,
            ..before.2
        }),
    );
    let viewer = driver.pdf(moved).unwrap().viewer().unwrap();
    assert_eq!((viewer.current, viewer.layout.zoom, viewer.view), before);
}

/// Wish 184 keeps what it did not ask to change: over its own window's
/// page, a tab shows no card and stays in its row in full screen, while its
/// window shows a menu, and as its window's only tab.
#[test]
fn a_tab_over_its_own_page_stays_in_full_screen_under_a_menu_or_alone() {
    let (_dir, _, _, mut driver, window, a, b) = two_tabs();
    row_drawn(&driver, window);
    let page = iced::Point::new(420.0, 400.0);
    let stays = |driver: &mut Driver, doc: DocId, tabs: &[DocId], what: &str| {
        carry(driver, window, doc, Some(page));
        assert_eq!(driver.prev.new_window_card, None, "{what}: a card showed");
        driver.send(drag_out(window, doc, page));
        assert_eq!(driver.prev.windows.len(), 1, "{what}");
        assert_eq!(tabs_of(driver, window), tabs, "{what}");
    };
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = true;
    stays(&mut driver, b, &[a, b], "full screen");
    driver.prev.windows.get_mut(&window).unwrap().fullscreen = false;

    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
    ));
    assert!(driver.pdf(window).unwrap().blocks_title_bar_drag());
    stays(&mut driver, b, &[a, b], "a menu showing");
    driver.send(Message::Pdf(b, pdf_window::Message::Overflow(None)));
    assert!(!driver.pdf(window).unwrap().blocks_title_bar_drag());

    driver.send(Message::Strip(window, StripMessage::Close(a)));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.tab(a).is_none()));
    stays(&mut driver, b, &[b], "its window's only tab");
}

/// Round 2 (Astra's panel, finding 2): a window showing a choice (the
/// recovery choices for a grade that could not be saved) or a menu keeps
/// it in view: a tab let go on it stays where it was. Once the choice is
/// answered, the window takes the tab.
#[test]
fn a_window_showing_a_choice_or_menu_keeps_it_in_view() {
    let (dir, first, _, mut driver, window, a, b) = two_tabs();
    let (other, c, corner) = window_beside(&mut driver, dir.path(), &first, "Waiting.pdf", window);
    row_drawn(&driver, other);
    // Over the right end of its row: after its tab.
    let end = driver.prev.windows[&other].size.width - 60.0;
    let onto = over_row(&driver, window, other, end);
    assert_eq!(onto.x, corner.x - CORNER.x + end);
    assert!(onto.x > driver.prev.windows[&window].size.width);

    driver.prev.ask_unsaved(c);
    assert!(driver.pdf(other).unwrap().blocks_title_bar_drag());
    driver.send(drag_out(window, b, onto));
    assert_eq!(driver.prev.windows.len(), 2);
    assert_eq!(tabs_of(&driver, window), [a, b]);
    assert_eq!(tabs_of(&driver, other), [c]);
    assert_eq!(driver.prev.active(other), Some(c));
    assert!(driver.pdf(other).unwrap().blocks_title_bar_drag());

    driver.send(Message::Pdf(
        c,
        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
    ));
    driver.send(Message::Pdf(
        c,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Main)),
    ));
    assert!(driver.pdf(other).unwrap().blocks_title_bar_drag());
    driver.send(drag_out(window, b, onto));
    assert_eq!(tabs_of(&driver, other), [c], "a menu was showing");

    driver.send(Message::Pdf(c, pdf_window::Message::Overflow(None)));
    assert!(!driver.pdf(other).unwrap().blocks_title_bar_drag());
    driver.send(drag_out(window, b, onto));
    assert_eq!(tabs_of(&driver, other), [c, b]);
    assert_eq!(tabs_of(&driver, window), [a]);
}

/// Wish 165: a tab carried to another place in its row takes it. The tab
/// shown stays shown, with a grade still being typed in it; every tab keeps
/// its own document, and Save writes the grade to that student's file only.
#[test]
fn a_reordered_tab_keeps_its_document_and_the_shown_tab() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let third = dir.path().join("Third student.pdf");
    std::fs::copy(&first, &third).unwrap();
    driver.send(Message::External(External::OpenPaths(vec![third.clone()])));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
    let c = driver.prev.tab_showing(&third).unwrap();
    assert_eq!(tabs_of(&driver, window), [a, b, c]);
    let (first_before, third_before) = (
        std::fs::read(&first).unwrap(),
        std::fs::read(&third).unwrap(),
    );

    driver.send(Message::Strip(window, StripMessage::Select(b)));
    click_field(&mut driver, window, "name");
    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("A- 91/100".into())),
    ));
    driver.send(Message::Strip(
        window,
        StripMessage::Reorder { doc: b, to: 2 },
    ));
    assert_eq!(tabs_of(&driver, window), [a, c, b]);
    assert_eq!(driver.prev.active(window), Some(b));
    driver.send(Message::Strip(
        window,
        StripMessage::Reorder { doc: a, to: 1 },
    ));
    assert_eq!(tabs_of(&driver, window), [c, a, b]);
    assert_eq!(driver.prev.active(window), Some(b));
    assert!(
        driver.pdf(window).unwrap().is_typing(),
        "the typing was cut off"
    );
    // Past the end is the last place; nothing else moves.
    driver.send(Message::Strip(
        window,
        StripMessage::Reorder { doc: c, to: 9 },
    ));
    assert_eq!(tabs_of(&driver, window), [a, b, c]);
    assert_eq!(driver.prev.active(window), Some(b));
    assert_eq!(driver.prev.windows.len(), 1);

    // ⌘S, as the keyboard sends it.
    let save = driver.prev.shortcut(b, Action::Save);
    driver.add(save);
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "A- 91/100"
    }));
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert_eq!(std::fs::read(&third).unwrap(), third_before);
}

/// A miss over another window cancels. The desktop detaches the tab and
/// the gap in a visible tab row accepts it.
#[test]
fn a_tab_joins_another_window_only_over_its_row_at_the_gap_opened() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (other, c, _) = window_beside(&mut driver, dir.path(), &first, "Other.pdf", window);
    let d = {
        let path = dir.path().join("Other two.pdf");
        std::fs::copy(&first, &path).unwrap();
        driver.send(Message::WindowFocused(other));
        driver.send(Message::OpenInTabs(true));
        driver.send(Message::External(External::OpenPaths(vec![path.clone()])));
        assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
        driver.prev.tab_showing(&path).unwrap()
    };
    driver.send(Message::WindowFocused(window));
    assert_eq!(tabs_of(&driver, other), [c, d]);
    row_drawn(&driver, other);
    let carry = |driver: &mut Driver, at: Option<iced::Point>| {
        driver.send(Message::Strip(
            window,
            StripMessage::Carry {
                doc: b,
                at,
                grab: iced::Vector::new(100.0, 12.0),
            },
        ));
    };

    // Carried over the other window's row: a gap opens there, and only
    // there; off the row, it closes.
    let onto = over_row(&driver, window, other, 150.0);
    carry(&mut driver, Some(onto));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), Some(b));
    assert_eq!(driver.prev.windows[&window].strip.incoming(), None);
    let row = driver.prev.windows[&other].strip.bounds.get().unwrap();
    let from = driver.prev.windows[&window].position.unwrap();
    let to = driver.prev.windows[&other].position.unwrap();
    for (dy, expected) in [(-0.5, Some(b)), (0.5, None), (9., None)] {
        let at = iced::Point::new(to.x - from.x + row.center_x(), to.y - from.y + row.y + row.height + dy);
        carry(&mut driver, Some(at));
        assert_eq!(driver.prev.windows[&other].strip.incoming(), expected);
    }
    let page = over_row(&driver, window, other, 300.0) + iced::Vector::new(0.0, 200.0);
    carry(&mut driver, Some(page));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), None);
    carry(&mut driver, Some(onto));
    carry(&mut driver, None);
    assert_eq!(driver.prev.windows[&other].strip.incoming(), None);

    // Without a selected target, only the desktop detaches the tab.
    driver.edit(window, fill(&second, "Own window over a page"));
    driver.send(drag_out(window, b, page));
    assert_eq!(tabs_of(&driver, window), [a, b]);
    assert_eq!(tabs_of(&driver, other), [c, d]);
    driver.send(drag_out(window, b, below(&driver, window)));
    let (own, _) = driver.prev.locate(b).unwrap();
    assert!(own != window && own != other);
    assert_eq!(tabs_of(&driver, other), [c, d]);
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "Own window over a page"
    }));

    // Its window's only tab, carried over the other row between its two
    // tabs and let go: it joins there, at the gap, and its window closes.
    place(&mut driver, own, iced::Point::new(100.0, 900.0));
    driver.send(Message::WindowFocused(own));
    let between = over_row(&driver, own, other, 400.0);
    driver.send(Message::Strip(
        own,
        StripMessage::Carry {
            doc: b,
            at: Some(between),
            grab: iced::Vector::new(100.0, 12.0),
        },
    ));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), Some(b));
    // As the row's view sets it from where the tab is: between c and d.
    driver.prev.windows[&other].strip.landing.set(Some(1));
    driver.send(drag_out(own, b, between));
    assert_eq!(tabs_of(&driver, other), [c, b, d]);
    assert_eq!(driver.prev.active(other), Some(b));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), None);
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&own)));
    assert_eq!(driver.prev.windows.len(), 2);
    assert_eq!(tabs_of(&driver, window), [a]);
    assert_eq!(
        field_on_disk(&second, "name").value,
        "Own window over a page"
    );
}

/// Wish 164: Window > Merge All Windows gathers every Cove window's tabs
/// into the front window, PDFs with PDFs and Markdown with Markdown, and
/// closes the emptied windows. A grade still being typed in a window that
/// closes, and an edit not yet written in another, each reach their own
/// file; the tab shown in the front window stays shown.
#[test]
fn merge_all_windows_gathers_every_tab_with_its_edits() {
    let (dir, first, second, mut driver, window, a, b) = two_tabs();
    let (other, c, _) = window_beside(&mut driver, dir.path(), &first, "Third.pdf", window);
    let third = dir.path().join("Third.pdf");
    let notes: Vec<_> = ["One.md", "Two.md"]
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("# {name}\n\nNotes.\n")).unwrap();
            driver.send(Message::External(External::OpenPaths(vec![path.clone()])));
            assert!(driver.run_until(LIMIT, |driver| driver.prev.open_batches.is_empty()));
            let doc = driver.prev.tab_showing(&path).unwrap();
            driver.prev.locate(doc).unwrap().0
        })
        .collect();
    assert_ne!(notes[0], notes[1]);
    assert_eq!(driver.prev.windows.len(), 4);
    let first_before = std::fs::read(&first).unwrap();

    // A grade typed in the window that will close, not yet committed, and
    // an edit not yet written in the front window's hidden tab.
    driver.send(Message::WindowFocused(other));
    click_field(&mut driver, other, "name");
    driver.send(Message::Pdf(
        c,
        pdf_window::Message::Edit(EditMessage::FieldInput("C 74/100".into())),
    ));
    driver.edit(window, fill(&second, "Merged in"));
    driver.send(Message::Strip(window, StripMessage::Select(a)));
    driver.send(Message::WindowFocused(window));
    assert!(driver.prev.can_merge_windows());

    driver.send(Message::Perform(window, Action::MergeAllWindows));
    assert_eq!(tabs_of(&driver, window), [a, b, c]);
    assert_eq!(driver.prev.active(window), Some(a), "the tab shown changed");
    assert!(!driver.prev.windows.contains_key(&other));
    let viewers: Vec<_> = driver
        .prev
        .windows
        .iter()
        .filter(|(_, w)| w.kind == Kind::Viewer)
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(viewers.len(), 1, "the Markdown windows were not gathered");
    assert_eq!(driver.prev.windows[&viewers[0]].tabs.len(), 2);
    assert_eq!(driver.prev.windows.len(), 2);
    assert!(!driver.prev.can_merge_windows());
    assert!(driver.run_until(LIMIT, |driver| driver.closed.contains(&other)));
    assert!(!driver.exited);
    // Gathering the Markdown tabs brings their window forward; the window
    // the command came from still ends in front.
    #[cfg(target_os = "macos")]
    assert!(
        driver.run_until(LIMIT, |driver| driver.focused.contains(&viewers[0])
            && driver.focused.last() == Some(&window)),
        "the window Merge All Windows came from did not end in front: {:?}",
        driver.focused
    );

    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(c) == SaveState::Saved
            && field_on_disk(&third, "name").value == "C 74/100"
            && driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "Merged in"
    }));
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
}

/// Wish 170 ("when i drag the tab out of the window i think it should show
/// what i am dragging"): once a tab leaves its row, a picture of its
/// window, sized from that window, follows the pointer; over a tab row
/// that would take the tab it gives way to the tab itself; back in its
/// own row, or let go, it goes.
#[test]
fn a_tab_carried_out_of_its_row_brings_a_picture_of_its_window() {
    let (dir, first, _second, mut driver, window, _a, b) = two_tabs();
    let (other, _c, _) = window_beside(&mut driver, dir.path(), &first, "Other.pdf", window);
    driver.send(Message::WindowFocused(window));
    row_drawn(&driver, window);
    row_drawn(&driver, other);
    assert!(driver.prev.drag_preview.is_none());
    let carry = |driver: &mut Driver, at: Option<iced::Point>| {
        driver.send(Message::Strip(
            window,
            StripMessage::Carry {
                doc: b,
                at,
                grab: iced::Vector::new(100.0, 12.0),
            },
        ));
    };

    // Pulled down over its own page: the picture is there, its window
    // scaled down whole less its tab row.
    let page = iced::Point::new(300.0, 300.0);
    carry(&mut driver, Some(page));
    let source = &driver.prev.windows[&window];
    let expected = drag_preview::preview_frame(source.size, source.strip.bounds.get(), 0.0);
    let corner = source.position.unwrap();
    let preview = driver
        .prev
        .drag_preview
        .clone()
        .expect("no picture of the window");
    assert_eq!((preview.source, preview.doc), (window, b));
    assert_eq!(preview.frame, expected);
    assert!(preview.visible);
    assert_eq!(preview.pointer, corner + iced::Vector::new(page.x, page.y));
    assert_eq!(preview.corner(), preview.pointer - expected.anchor);
    assert!(expected.size.width < source.size.width / 2.0);

    // Following the pointer: the same picture, moved.
    let lower = iced::Point::new(320.0, 420.0);
    carry(&mut driver, Some(lower));
    let moved = driver.prev.drag_preview.clone().unwrap();
    assert_eq!(moved.ticket, preview.ticket, "a new picture for every move");
    assert_eq!(moved.pointer, corner + iced::Vector::new(lower.x, lower.y));

    // Over the other window's row it gives way to the tab there.
    let onto = over_row(&driver, window, other, 150.0);
    carry(&mut driver, Some(onto));
    assert_eq!(driver.prev.windows[&other].strip.incoming(), Some(b));
    assert!(!driver.prev.drag_preview.as_ref().unwrap().visible);
    carry(&mut driver, Some(page));
    assert!(driver.prev.drag_preview.as_ref().unwrap().visible);

    // Back in its own row: gone.
    carry(&mut driver, None);
    assert!(driver.prev.drag_preview.is_none());

    // Pulled out again and let go below every window: gone once the tab
    // has its window (here at once, as no picture was drawn headless).
    carry(&mut driver, Some(page));
    assert!(driver.prev.drag_preview.is_some());
    let away = below(&driver, window);
    driver.send(drag_out(window, b, away));
    assert!(driver.prev.drag_preview.is_none());
    assert!(!driver.prev.windows[&window].strip.previewed());
}

/// An edge drop is a view arrangement, never a transfer or a second open.
/// A grade already accepted in the dragged tab still belongs to that tab.
#[test]
fn a_pdf_dropped_at_the_reading_edge_stays_with_its_neighbor_and_its_grade() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    let first_before = std::fs::read(&first).unwrap();
    row_drawn(&driver, window);
    click_field(&mut driver, window, "name");
    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("Edge 84".into())),
    ));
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
    assert_eq!(driver.prev.windows.len(), 1, "edge drop detached the tab");
    assert_eq!(
        driver.prev.windows[&window].pair().and_then(|p| p.other(b)),
        Some(a)
    );
    assert_eq!(tabs_of(&driver, window), [a, b]);
    assert_eq!(driver.prev.active(window), Some(b));
    assert_eq!(shown(&driver, &second), 1);
    assert_eq!(shown(&driver, &first), 1);
    driver.send(Message::Perform(window, Action::Save));
    driver.send(Message::Strip(window, StripMessage::Select(a)));
    assert!(driver.run_until(LIMIT, |driver| {
        driver.prev.save_state(b) == SaveState::Saved
            && field_on_disk(&second, "name").value == "Edge 84"
    }));
    assert_eq!(std::fs::read(&first).unwrap(), first_before);
    assert!(driver.closed.is_empty());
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
        assert_eq!(app.notices_seen.len(), 1);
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
    assert_eq!(driver.prev.windows[&window].pair().unwrap().other(a), Some(b));
    let activate = |front, other| Message::Pair(window, front, other, PaneAction::Activate);
    for (doc, peer, mark, mode) in [
        (b, a, "Second 81", PaperMode::Hearth),
        (a, b, "First 96", PaperMode::Night),
    ] {
        assert_eq!(driver.prev.doc(window), doc);
        driver.send(Message::External(External::Menu(Action::Paper(mode))));
        assert_eq!(driver.pdf(window).unwrap().viewer().unwrap().paper_mode(), mode);
        click_field(&mut driver, window, "name");
        driver.send(Message::Pdf(doc,
            pdf_window::Message::Edit(EditMessage::FieldInput(mark.into())),
        ));
        driver.send(Message::Perform(window, Action::Save));
        driver.send(activate(doc, peer));
        driver.send(activate(doc, peer));
        assert_eq!(driver.prev.doc(window), peer);
    }
    assert!(driver.run_until(LIMIT, |d| [a, b].iter().all(|&doc| d.prev.save_state(doc) == SaveState::Saved)));
    assert_eq!(field_on_disk(&first, "name").value, "First 96");
    assert_eq!(field_on_disk(&second, "name").value, "Second 81");
    assert_eq!(tabs_of(&driver, window), [a, b]);
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| tabs_of(d, window) == [a]));
    assert_eq!(driver.prev.doc(window), a);
    assert!(driver.prev.windows[&window].pair().is_none());
}

#[test]
fn paired_pdfs_switch_then_immediate_close_keeps_a_live_grade_in_the_original_file() {
    let (_dir, first, second, mut driver, window, a, b) = two_tabs();
    driver.send(Message::Perform(window, Action::CompareTabs));
    click_field(&mut driver, window, "name");
    driver.send(Message::Pdf(
        b,
        pdf_window::Message::Edit(EditMessage::FieldInput("Needs units".into())),
    ));
    // No Save command and no wait for the field to settle before leaving.
    driver.send(Message::Pair(window, b, a, pdf_window::PaneAction::Activate));
    assert_eq!(driver.prev.doc(window), a);
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| tabs_of(d, window) == [b]));
    driver.send(Message::Perform(window, Action::CloseWindow));
    assert!(driver.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
    assert_eq!(field_on_disk(&first, "name").value, "");
    assert_eq!(field_on_disk(&second, "name").value, "Needs units");
}

#[test]
fn wish_224_close_empty_split_or_close_owner_keeps_typing_on_its_student() {
    for exit_first in [false, true] {
        let (_dir, first, second, mut driver, window, a, b) = two_tabs();
        let untouched = std::fs::read(&first).unwrap();
        click_field(&mut driver, window, "name");
        driver.send(Message::Pdf(
            b,
            pdf_window::Message::Edit(EditMessage::FieldInput("Score 93".into())),
        ));
        driver.send(Message::External(External::Menu(Action::ToggleSplitView)));
        let w = &driver.prev.windows[&window];
        let ticket = w.choosing().unwrap().ticket;
        assert_eq!(ticket.owner, b);
        assert_eq!(w.active_tab().id, b);
        assert_eq!(
            w.active_tab().content.share_path(false),
            Some(second.as_path())
        );
        assert!(driver.prev.menu_state().export);
        assert_eq!(tabs_of(&driver, window), [a, b]);
        if exit_first {
            driver.send(Message::Choose(ticket, paired::Choice::Close));
            assert!(driver.prev.windows[&window].comparison_state.is_none());
            assert_eq!(driver.prev.active(window), Some(b));
            driver.send(Message::Perform(window, Action::Save));
        }
        driver.send(Message::Perform(window, Action::CloseWindow));
        assert!(driver.run_until(LIMIT, |d| tabs_of(d, window) == [a]));
        assert_eq!(field_on_disk(&second, "name").value, "Score 93");
        assert_eq!(std::fs::read(&first).unwrap(), untouched);
        assert_eq!(driver.prev.active(window), Some(a));
        assert!(driver.prev.windows[&window].comparison_state.is_none());
    }
}

#[test]
fn wish_224_blank_split_export_share_page_and_quit_use_only_the_filled_document() {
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
                // Export, like every second page command, is unavailable until
                // the rotation has returned its new page map. No autosave wait.
                assert!(driver.run_until(LIMIT, |d| {
                    !d.pdf(window)
                        .unwrap()
                        .viewer()
                        .unwrap()
                        .page_change_pending()
                }));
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
