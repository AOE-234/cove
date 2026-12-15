//! Wish #285: a submenu stays open while the pointer cuts the corner toward
//! it ("menu aim", as macOS menus do).
//!
//! The `⋯` menus open their submenus to the left of the row that opened
//! them, top edge level with it. The straight path from that row to a lower
//! choice in its submenu crosses the rows beneath it, and each of those used
//! to take the hover on the spot: the submenu closed or swapped for the
//! crossed row's before the pointer got there. These checks move the real
//! pointer through the real menus of every reader.

use super::*;
use iced::Point;
use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};

fn open_more(app: &mut App, reader: usize) {
    let doc = app.doc();
    app.deliver(vec![match reader {
        0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
        1 => Message::Markdown(doc, M::More(true)),
        _ => Message::Image(doc, I::ToggleOverflow),
    }]);
    app.settle(vec![]);
}

fn at(app: &mut App, label: &str) -> Rectangle {
    label_bounds(app, label).unwrap_or_else(|| panic!("Missing {label}"))
}

/// The labels of the submenu open beside `parent`, top to bottom.
fn flyout(app: &mut App, parent: Rectangle) -> Vec<String> {
    let mut labels: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(_, b)| b.x + b.width < parent.x - 8. && b.y >= 65.)
        .collect();
    labels.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    labels.into_iter().map(|(name, _)| name).collect()
}

/// The lowest choice in the submenu open beside `parent`.
fn deepest(app: &mut App, parent: Rectangle) -> Rectangle {
    laid_out_labels(app)
        .into_iter()
        .filter(|(_, b)| b.x + b.width < parent.x - 8. && b.y >= 65.)
        .map(|(_, b)| b)
        .max_by(|a, b| a.y.total_cmp(&b.y))
        .expect("an open submenu")
}

/// The points of the straight path from `from` to `to`, about `step` apart.
fn path(from: Point, to: Point, step: f32) -> Vec<Point> {
    let n = (from.distance(to) / step).ceil().max(1.) as usize;
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
        })
        .collect()
}

/// Whether `point` is over the menu row whose label is `label`, inside the
/// menu itself rather than the gap beside it.
fn over_row(point: Point, label: Rectangle, parent: Rectangle) -> bool {
    point.x >= parent.x - 24. && (point.y - label.center_y()).abs() <= 11.
}

fn redraw(app: &mut App, instant: Instant) {
    let events = app.pass(&[Event::Window(window::Event::RedrawRequested(instant))]);
    app.deliver(events);
}

fn readers(width: f32) -> [(App, &'static str, &'static str); 4] {
    [
        (fixture(width), "Page Layout", "Paper"),
        (markdown_app(width), "Page Layout", "Paper"),
        (photo_app(width), "Image Display", "Canvas Backdrop"),
        (svg_app(width), "Image Display", "Canvas Backdrop"),
    ]
}

#[test]
fn ui_invariant_a_submenu_stays_open_while_the_pointer_cuts_the_corner_toward_it() {
    for width in [1100., 1440.] {
        for (reader, (mut app, parent, sibling)) in readers(width).into_iter().enumerate() {
            let tag = format!("{reader} at {width}");
            app.frame(TITLE_BAR, Size::new(width, 780.), false);
            open_more(&mut app, reader.min(2));
            let anchor = at(&mut app, parent);
            let below = at(&mut app, sibling);
            move_pointer(&mut app, anchor.center());
            let shown = flyout(&mut app, anchor);
            assert!(!shown.is_empty(), "{tag}: {parent} opened no submenu");
            let goal = deepest(&mut app, anchor);
            let mut crossed = false;
            for point in path(anchor.center(), goal.center(), 4.) {
                move_pointer(&mut app, point);
                crossed |= over_row(point, below, anchor);
                assert_eq!(
                    flyout(&mut app, anchor),
                    shown,
                    "{tag}: {parent}'s submenu changed with the pointer at {point:?}"
                );
            }
            assert!(
                crossed,
                "{tag}: the path never crossed {sibling}, so proved nothing"
            );
            assert!(
                matches!(
                    reading_cursor(&mut app),
                    mouse::Interaction::Pointer | mouse::Interaction::Idle
                ),
                "{tag}: the pointer must stay visible"
            );
        }
    }
}

#[test]
fn ui_invariant_a_pointer_that_stops_on_the_way_hands_the_row_beneath_the_hover() {
    for (reader, (mut app, parent, sibling)) in readers(1100.).into_iter().enumerate() {
        app.frame(TITLE_BAR, Size::new(1100., 780.), false);
        open_more(&mut app, reader.min(2));
        let anchor = at(&mut app, parent);
        let below = at(&mut app, sibling);
        move_pointer(&mut app, anchor.center());
        let shown = flyout(&mut app, anchor);
        let goal = deepest(&mut app, anchor);
        let stop = path(anchor.center(), goal.center(), 4.)
            .into_iter()
            .find(|&point| over_row(point, below, anchor))
            .expect("the path crosses the row beneath");
        for point in path(anchor.center(), stop, 4.) {
            move_pointer(&mut app, point);
        }
        assert_eq!(
            flyout(&mut app, anchor),
            shown,
            "{reader}: kept while on the way"
        );
        redraw(&mut app, Instant::now() + Duration::from_millis(400));
        app.settle(vec![]);
        let now = flyout(&mut app, anchor);
        assert!(
            !now.is_empty() && now != shown,
            "{reader}: resting on {sibling} must open its submenu, still {now:?}"
        );
    }
}

#[test]
fn ui_invariant_moving_straight_to_the_next_row_opens_it_at_once() {
    for (reader, (mut app, parent, sibling)) in readers(1100.).into_iter().enumerate() {
        app.frame(TITLE_BAR, Size::new(1100., 780.), false);
        open_more(&mut app, reader.min(2));
        let anchor = at(&mut app, parent);
        let below = at(&mut app, sibling);
        move_pointer(&mut app, anchor.center());
        let shown = flyout(&mut app, anchor);
        for point in path(
            anchor.center(),
            Point::new(anchor.center_x(), below.center_y()),
            4.,
        ) {
            move_pointer(&mut app, point);
        }
        let now = flyout(&mut app, anchor);
        assert!(
            !now.is_empty() && now != shown,
            "{reader}: moving down onto {sibling} must open its submenu without a wait"
        );
    }
}

#[test]
fn ui_invariant_a_click_on_the_way_reaches_the_row_beneath() {
    let mut app = fixture(1100.);
    app.frame(TITLE_BAR, Size::new(1100., 780.), false);
    open_more(&mut app, 0);
    let anchor = at(&mut app, "Page Layout");
    let below = at(&mut app, "Paper");
    move_pointer(&mut app, anchor.center());
    let goal = deepest(&mut app, anchor);
    let stop = path(anchor.center(), goal.center(), 4.)
        .into_iter()
        .find(|&point| over_row(point, below, anchor))
        .expect("the path crosses Paper");
    for point in path(anchor.center(), stop, 4.) {
        move_pointer(&mut app, point);
    }
    let messages = click_at(&mut app, stop.x, stop.y);
    app.deliver(
        messages
            .into_iter()
            .map(|m| Message::Pdf(app.doc(), m))
            .collect(),
    );
    app.settle(vec![]);
    assert!(
        label_bounds(&mut app, "Night").is_some(),
        "the click on Paper must open Paper's choices"
    );
    assert!(
        label_bounds(&mut app, "Start Screen").is_some(),
        "the click must leave the ⋯ menu open"
    );
}

#[test]
fn ui_invariant_open_file_recents_survive_a_diagonal_past_open_in_new_window() {
    let mut app = fixture(1100.);
    app.frame(TITLE_BAR, Size::new(1100., 780.), false);
    let doc = app.doc();
    let files: Vec<_> = [
        "Week 4 Slides.pdf",
        "Lecture Notes.md",
        "Pathway Diagram.png",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), app._dir.path().join(name)))
    .collect();
    let last = files[2].1.clone();
    app.prev.pdf_mut(doc).unwrap().set_recent_files(files);
    open_more(&mut app, 0);
    let root = at(&mut app, "Open File");
    move_pointer(&mut app, root.center());
    let tab = at(&mut app, "Open in New Tab");
    let window_row = at(&mut app, "Open in New Window");
    move_pointer(&mut app, tab.center());
    let goal = at(&mut app, "Pathway Diagram.png");
    let mut crossed = false;
    for point in path(tab.center(), goal.center(), 4.) {
        move_pointer(&mut app, point);
        crossed |= over_row(point, window_row, tab);
        assert!(
            label_bounds(&mut app, "Pathway Diagram.png").is_some(),
            "the recents closed with the pointer at {point:?}"
        );
    }
    assert!(crossed, "the path never crossed Open in New Window");
    let messages = click_at(&mut app, goal.center_x(), goal.center_y());
    assert!(
        messages.iter().any(|m| matches!(
            m,
            P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, path)) if *path == last
        )),
        "the file must open in a new tab, as the row the pointer left: {messages:?}"
    );
}
