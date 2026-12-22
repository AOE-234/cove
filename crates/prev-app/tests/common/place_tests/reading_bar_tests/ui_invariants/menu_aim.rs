//! A submenu stays open while the pointer cuts the corner toward
//! it ("menu aim", as macOS menus do).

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

fn flyout_items(app: &mut App, parent: Rectangle) -> Vec<(String, Rectangle)> {
    let mut labels: Vec<_> = laid_out_labels(app)
        .into_iter()
        .filter(|(_, b)| b.x + b.width < parent.x - 8. && b.y >= 65.)
        .collect();
    labels.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    labels
}

fn flyout(app: &mut App, parent: Rectangle) -> Vec<String> {
    flyout_items(app, parent)
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

fn path(from: Point, to: Point, step: f32) -> Vec<Point> {
    let n = (from.distance(to) / step).ceil().max(1.) as usize;
    (1..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
        })
        .collect()
}

fn over_row(point: Point, label: Rectangle, parent: Rectangle) -> bool {
    point.x >= parent.x - 24. && (point.y - label.center_y()).abs() <= 11.
}

fn readers(width: f32) -> [(App, &'static str, &'static str); 4] {
    [
        (fixture(width), "Page Layout", "Paper"),
        (markdown_app(width), "Page Layout", "Paper"),
        (photo_app(width), "Image Display", "Canvas Backdrop"),
        (svg_app(width), "Image Display", "Canvas Backdrop"),
    ]
}

fn open_parent_submenu(
    app: &mut App,
    width: f32,
    reader: usize,
    parent: &str,
    sibling: &str,
) -> (Rectangle, Rectangle, Vec<String>, Rectangle) {
    app.frame(TITLE_BAR, Size::new(width, 780.), false);
    open_more(app, reader.min(2));
    let anchor = at(app, parent);
    let below = at(app, sibling);
    move_pointer(app, anchor.center());
    let items = flyout_items(app, anchor);
    let goal = items.last().expect("an open submenu").1;
    let shown = items.into_iter().map(|(n, _)| n).collect();
    (anchor, below, shown, goal)
}

fn move_to_crossing(app: &mut App, anchor: Rectangle, below: Rectangle, goal: Rectangle) -> Point {
    let stop = path(anchor.center(), goal.center(), 4.)
        .into_iter()
        .find(|&p| over_row(p, below, anchor))
        .expect("path crosses the row beneath");
    for p in path(anchor.center(), stop, 4.) {
        move_pointer(app, p);
    }
    stop
}

#[test]
fn ui_invariant_a_submenu_stays_open_while_the_pointer_cuts_the_corner_toward_it() {
    for width in [1100., 1440.] {
        for (reader, (mut app, parent, sibling)) in readers(width).into_iter().enumerate() {
            let tag = format!("{reader} at {width}");
            let (anchor, below, shown, goal) =
                open_parent_submenu(&mut app, width, reader, parent, sibling);
            assert!(!shown.is_empty(), "{tag}: {parent} opened no submenu");
            let mut crossed = false;
            for p in path(anchor.center(), goal.center(), 4.) {
                move_pointer(&mut app, p);
                crossed |= over_row(p, below, anchor);
                assert_eq!(
                    flyout(&mut app, anchor),
                    shown,
                    "{tag}: submenu changed at {p:?}"
                );
            }
            assert!(crossed, "{tag}: never crossed {sibling}");
            assert!(
                matches!(
                    reading_cursor(&mut app),
                    mouse::Interaction::Pointer | mouse::Interaction::Idle
                ),
                "{tag}: pointer must stay visible"
            );
        }
    }
}

#[test]
fn ui_invariant_menu_aim_hands_hover_on_pause_vertical_move_or_click() {
    // Pausing on the crossed row hands hover after the aim timeout; moving straight down switches immediately.
    for (reader, (mut app, parent, sibling)) in readers(1100.).into_iter().enumerate() {
        let (anchor, below, shown, goal) =
            open_parent_submenu(&mut app, 1100., reader, parent, sibling);
        move_to_crossing(&mut app, anchor, below, goal);
        assert_eq!(
            flyout(&mut app, anchor),
            shown,
            "{reader}: kept while on the way"
        );
        let events = app.pass(&[Event::Window(window::Event::RedrawRequested(
            Instant::now() + Duration::from_millis(400),
        ))]);
        app.deliver(events);
        app.settle(vec![]);
        let now = flyout(&mut app, anchor);
        assert!(
            !now.is_empty() && now != shown,
            "{reader}: resting on {sibling} stayed {now:?}"
        );
    }
    for (reader, (mut app, parent, sibling)) in readers(1100.).into_iter().enumerate() {
        let (anchor, below, shown, _) =
            open_parent_submenu(&mut app, 1100., reader, parent, sibling);
        for p in path(
            anchor.center(),
            Point::new(anchor.center_x(), below.center_y()),
            4.,
        ) {
            move_pointer(&mut app, p);
        }
        let now = flyout(&mut app, anchor);
        assert!(
            !now.is_empty() && now != shown,
            "{reader}: straight move to {sibling} stayed {now:?}"
        );
    }

    // Clicking a crossed row on the way activates it and keeps the ⋯ menu open.
    let mut app = fixture(1100.);
    let (anchor, below, _, goal) = open_parent_submenu(&mut app, 1100., 0, "Page Layout", "Paper");
    let stop = move_to_crossing(&mut app, anchor, below, goal);
    let doc = app.doc();
    let msgs = click_at(&mut app, stop.x, stop.y);
    app.deliver(msgs.into_iter().map(|m| Message::Pdf(doc, m)).collect());
    app.settle(vec![]);
    assert!(
        label_bounds(&mut app, "Night").is_some(),
        "click on Paper opens Paper's choices"
    );
    assert!(
        label_bounds(&mut app, "Start Screen").is_some(),
        "click leaves ⋯ menu open"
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
    let root = at(&mut app, "Open File").center();
    move_pointer(&mut app, root);
    let (tab, window_row) = (
        at(&mut app, "Open in New Tab"),
        at(&mut app, "Open in New Window"),
    );
    move_pointer(&mut app, tab.center());
    let goal = at(&mut app, "Pathway Diagram.png");
    let mut crossed = false;
    for p in path(tab.center(), goal.center(), 4.) {
        move_pointer(&mut app, p);
        crossed |= over_row(p, window_row, tab);
        assert!(
            label_bounds(&mut app, "Pathway Diagram.png").is_some(),
            "recents closed at {p:?}"
        );
    }
    assert!(crossed, "path never crossed Open in New Window");
    let msgs = click_at(&mut app, goal.center_x(), goal.center_y());
    assert!(
        msgs.iter().any(|m| matches!(m, P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, path)) if *path == last)),
        "must open in a new tab: {msgs:?}"
    );
}

#[test]
fn generated_menu_paths_keep_the_flyout_until_dismissed() {
    let mut rng = crate::random::Rng::new(0x0002_4025_2303);
    for (reader, (mut app, parent, sibling)) in readers(1100.).into_iter().enumerate() {
        for escape in [true, false] {
            let width = 1000. + rng.usize(500) as f32;
            let (anchor, _, shown, goal) =
                open_parent_submenu(&mut app, width, reader, parent, sibling);
            let to = goal.center() + iced::Vector::new(0., rng.usize(9) as f32 - 4.);
            for p in path(anchor.center(), to, 5. + rng.usize(10) as f32) {
                move_pointer(&mut app, p);
                assert_eq!(flyout(&mut app, anchor), shown);
            }
            let row = at(&mut app, "Reading Locks");
            move_pointer(&mut app, row.center());
            for _ in 0..2 + rng.usize(4) {
                let choice = ["Lock Zoom", "Lock Vertical Scroll"][rng.usize(2)];
                toolbar_click_label(&mut app, choice);
                assert!(label_bounds(&mut app, "Lock Zoom").is_some());
            }
            if escape {
                dispatch_real_escape(&mut app);
            } else {
                toolbar_click(&mut app, Point::new(55., 400.));
            }
            assert!(label_bounds(&mut app, "Reading Locks").is_none());
        }
    }
}
