use super::*;
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

fn click_tab(app: &mut App, right: bool) -> (DocId, bool) {
    draw_only(app, &reading_theme(false));
    let row = app.window().strip.bounds.get().unwrap();
    let x = row.x + row.width * if right { 0.6 } else { 0.2 };
    toolbar_click(app, iced::Point::new(x, row.center_y()));
    finish(app);
    draw_only(app, &reading_theme(false));
    let window = app.window();
    let on_left = window.comparison(app.id).map_or_else(
        || window.companion_bounds.get().center_x() > app.size.width / 2.,
        |pair| pair.left_active,
    );
    (app.doc(), on_left)
}

fn assert_over_own_pages(app: &mut App, when: &str) {
    let shown = app.doc();
    let (left, on_left) = click_tab(app, false);
    assert!(on_left, "{when}: the left tab opened the right page");
    let (right, on_left) = click_tab(app, true);
    assert!(!on_left, "{when}: the right tab opened the left page");
    assert_ne!(left, right, "{when}");
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(shown)));
    finish(app);
}

/// The tabs as the row shows them, left to right.
fn order(app: &mut App) -> Vec<DocId> {
    draw_only(app, &reading_theme(false));
    let window = app.window();
    let mut docs: Vec<_> = window.tabs.iter().map(|t| t.id).collect();
    docs.sort_by(|a, b| {
        let x = |doc| window.strip.drawn(doc).unwrap().x;
        x(*a).total_cmp(&x(*b))
    });
    docs
}

fn select(app: &mut App, doc: DocId) {
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    finish(app);
}

/// Which side each marked tab says its page is on.
fn marks(app: &App, docs: &[DocId]) -> Vec<Option<bool>> {
    use prev::ui::reading::controls::Pane;
    (docs.iter())
        .map(|&doc| Some(app.window().page_mark(doc)?.1 == Pane::Second))
        .collect()
}

/// Every shown page's own name is over it, none of the other's.
fn assert_ends_over_pages(app: &mut App, when: &str) {
    let row = order(app);
    let window = app.window();
    let active = app.doc();
    let other = window.pair().unwrap().other(active).unwrap();
    let on_left = window.comparison(app.id).unwrap().left_active;
    let (left, right) = if on_left {
        (active, other)
    } else {
        (other, active)
    };
    assert_eq!((row[0], row[row.len() - 1]), (left, right), "{when}");
    let strip = &window.strip;
    let name = |doc| strip.drawn(doc).unwrap().center_x() + strip.bounds.get().unwrap().x;
    let middle = app.size.width / 2.;
    assert!(name(left) < middle && name(right) > middle, "{when}");
    assert_eq!(
        marks(app, &row)[1..row.len() - 1],
        vec![None; row.len() - 2],
        "{when}: waiting tabs say nothing"
    );
    assert_eq!(
        marks(app, &[left, right]),
        [Some(false), Some(true)],
        "{when}"
    );
}

fn orientation(app: &mut App, to: settings::SplitOrientation) {
    app.shortcut(Action::SplitOrientation(to));
    finish(app);
}

fn drag(app: &mut App, stops: &[iced::Point]) {
    let mut act = |at, event| {
        app.pointer = mouse::Cursor::Available(at);
        let messages = app.pass(&[Event::Mouse(event)]);
        app.deliver(messages);
        app.settle(vec![]);
        // As on screen, a page is drawn before the pointer moves over it.
        draw_only(app, &reading_theme(false));
    };
    act(stops[0], mouse::Event::ButtonPressed(mouse::Button::Left));
    for &position in &stops[1..] {
        act(position, mouse::Event::CursorMoved { position });
    }
    act(
        stops[stops.len() - 1],
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    finish(app);
}

#[test]
fn ui_invariant_two_tabs_side_by_side_stand_over_their_own_pages() {
    load_ui_fonts();
    for mut app in [
        fixture(1120.),
        markdown_app(1120.),
        photo_app(1120.),
        svg_app(1120.),
    ] {
        let first = app.doc();
        let second = paired_pdfs::add(&mut app, "Response.pdf", &[(530, 720); 3]);
        for (owner, partner) in [(first, second), (second, first)] {
            for empty_left in [false, true] {
                app.send(Message::Strip(app.id, tabs::StripMessage::Select(owner)));
                app.shortcut(Action::ToggleSplitView);
                let ticket = app.window().choosing().unwrap().ticket;
                if empty_left {
                    app.shortcut(Action::SwapSides);
                }
                app.send(Message::Choose(ticket, paired::Choice::Tab(partner)));
                finish(&mut app);
                assert_eq!(app.doc(), owner);
                assert_over_own_pages(&mut app, "chosen");
                app.shortcut(Action::SwapSides);
                finish(&mut app);
                assert_eq!(app.doc(), owner, "swapping keeps the page in use");
                assert_over_own_pages(&mut app, "swapped");
                app.shortcut(Action::ToggleSplitView);
                assert!(app.window().pair().is_none());
            }
        }
    }

    let mut app = named_fixture(1120., "Key.pdf");
    let key = app.doc();
    let answer = paired_pdfs::add(&mut app, "Answer.pdf", &[(530, 720); 3]);
    for shown in [answer, key] {
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(shown)));
        app.shortcut(Action::CompareTabs);
        assert!(app.window().pair().is_some());
        assert_over_own_pages(&mut app, "compared");
        app.shortcut(Action::CompareTabs);
    }

    app.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    draw_only(&mut app, &reading_theme(false));
    let row = app.window().strip.bounds.get().unwrap();
    let tab = |share| iced::Point::new(row.x + row.width * share, row.center_y());
    drag(
        &mut app,
        &[
            tab(0.6),
            iced::Point::new(tab(0.6).x, row.center_y() + 40.),
            iced::Point::new(500., 350.),
            iced::Point::new(60., 350.),
        ],
    );
    assert!(app.window().pair().is_some(), "the edge drop pairs");
    assert_over_own_pages(&mut app, "dropped on the left edge");
    let before = order(&mut app);
    drag(&mut app, &[tab(0.2), tab(0.4), tab(0.8)]);
    assert_eq!(order(&mut app), [before[1], before[0]], "the drag holds");
    assert_over_own_pages(&mut app, "dragged along the row");
}

/// with a tab waiting beside the two shown, or one page above the
/// other, a student's name must not pass for the other student's.
#[test]
fn ui_invariant_404_no_name_stands_over_another_students_page() {
    let mut app = named_fixture(1120., "Key.pdf");
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    let key = app.doc();
    let [ann, ben, cal] = ["Ann.pdf", "Ben.pdf", "Cal.pdf"]
        .map(|name| paired_pdfs::add(&mut app, name, &[(530, 720); 3]));
    let students = [key, ann, ben, cal];
    select(&mut app, key);
    select(&mut app, ann);
    app.shortcut(Action::CompareTabs);
    finish(&mut app);
    if app.window().comparison(app.id).unwrap().left_active {
        app.shortcut(Action::SwapSides);
        finish(&mut app);
    }
    assert_eq!(order(&mut app), [key, ben, cal, ann]);
    assert_ends_over_pages(&mut app, "compared");

    // The next student takes the page in use; the class keeps its order.
    app.shortcut(Action::NextTab);
    finish(&mut app);
    assert_eq!(
        (app.doc(), order(&mut app)),
        (ben, vec![key, ann, cal, ben])
    );
    assert_ends_over_pages(&mut app, "next student");
    select(&mut app, cal);
    assert_eq!(order(&mut app), [key, ann, ben, cal]);
    app.shortcut(Action::SelectTab(2));
    finish(&mut app);
    assert_eq!(app.doc(), ann, "Command-2 is the second name in the row");

    app.shortcut(Action::SwapSides);
    finish(&mut app);
    assert_eq!(order(&mut app), [ann, ben, cal, key]);
    assert_ends_over_pages(&mut app, "swapped");

    // One page above the other: only the mark can say which is which.
    orientation(&mut app, Horizontal);
    assert_eq!(
        order(&mut app),
        students,
        "top and bottom pages move no tabs"
    );
    assert_eq!(
        marks(&app, &students),
        [Some(true), Some(false), None, None],
        "top is Ann, bottom the key"
    );
    orientation(&mut app, Vertical);
    assert_ends_over_pages(&mut app, "side by side again");
    app.shortcut(Action::ToggleSplitView);
    finish(&mut app);
    assert!(app.window().pair().is_none());
    assert_eq!(order(&mut app), students, "closing the split moves no tab");
    assert_eq!(marks(&app, &students), [None; 4]);
}

#[test]
fn ui_invariant_404_dragging_a_shown_name_takes_its_page_and_a_waiting_one_waits() {
    let mut app = named_fixture(1120., "Key.pdf");
    let key = app.doc();
    let [ann, ben, cal] = ["Ann.pdf", "Ben.pdf", "Cal.pdf"]
        .map(|name| paired_pdfs::add(&mut app, name, &[(530, 720); 3]));
    app.shortcut(Action::CompareTabs);
    finish(&mut app);
    let shown = order(&mut app);
    assert_ends_over_pages(&mut app, "compared");
    let tab = |app: &App, doc: DocId| {
        let strip = &app.window().strip;
        let row = strip.bounds.get().unwrap();
        strip.drawn(doc).unwrap().center() + Vector::new(row.x, row.y)
    };

    // Pressing a waiting tab shows it in place of the page in use, so its
    // name goes to that page's end and stays there wherever it is let go.
    let (from, to) = (tab(&app, shown[1]), tab(&app, shown[2]));
    drag(&mut app, &[from, from + Vector::new(20., 0.), to]);
    assert_eq!(order(&mut app), [shown[0], shown[2], shown[3], shown[1]]);
    assert_ends_over_pages(&mut app, "a waiting tab dragged");

    // A shown page's name let go in the middle returns to its page.
    let row = order(&mut app);
    let (from, to) = (tab(&app, row[0]), tab(&app, row[1]));
    drag(&mut app, &[from, from + Vector::new(20., 0.), to]);
    assert_eq!(order(&mut app), row);
    let (from, to) = (tab(&app, row[0]), tab(&app, row[3]));
    drag(&mut app, &[from, from + Vector::new(20., 0.), to]);
    assert_eq!(order(&mut app), [row[3], row[1], row[2], row[0]]);
    assert_ends_over_pages(&mut app, "a page dragged across");
    assert!([key, ann, ben, cal].iter().all(|doc| row.contains(doc)));
}

#[test]
fn ui_invariant_two_tabs_stand_over_their_pages_once_side_by_side() {
    let mut app = named_fixture(1120., "Key.pdf");
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    paired_pdfs::add(&mut app, "Answer.pdf", &[(530, 720); 3]);
    app.shortcut(Action::CompareTabs);
    orientation(&mut app, Horizontal);
    app.shortcut(Action::SwapSides);
    let docs = order(&mut app);
    assert!(marks(&app, &docs).iter().all(Option::is_some));
    orientation(&mut app, Vertical);
    assert_eq!(marks(&app, &docs), [None, None], "their places say it");
    assert_over_own_pages(&mut app, "turned side by side");

    paired_pdfs::add(&mut app, "Third.pdf", &[(530, 720); 3]);
    let row = order(&mut app);
    assert_ends_over_pages(&mut app, "a third tab opened");
    app.send(Message::Strip(app.id, tabs::StripMessage::Close(row[1])));
    finish(&mut app);
    assert_eq!(order(&mut app), [row[0], row[2]]);
    assert_over_own_pages(&mut app, "after the third tab closed");
}
