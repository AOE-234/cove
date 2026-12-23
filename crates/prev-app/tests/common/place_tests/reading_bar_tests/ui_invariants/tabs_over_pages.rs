use super::*;
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

fn click_tab(app: &mut App, right: bool) -> (DocId, bool) {
    let _ = reading_image(app, false);
    let row = app.window().strip.bounds.get().unwrap();
    let x = row.x + row.width * if right { 0.6 } else { 0.2 };
    toolbar_click(app, iced::Point::new(x, row.center_y()));
    finish(app);
    let _ = reading_image(app, false);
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

fn order(app: &App) -> Vec<DocId> {
    app.window().tabs.iter().map(|t| t.id).collect()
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
    load_test_fonts();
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
    let _ = reading_image(&mut app, false);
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
    let before = order(&app);
    drag(&mut app, &[tab(0.2), tab(0.4), tab(0.8)]);
    assert_eq!(order(&app), [before[1], before[0]], "the drag holds");
    assert_over_own_pages(&mut app, "dragged along the row");
}

#[test]
fn ui_invariant_other_tab_rows_keep_their_order_until_two_stand_side_by_side() {
    let mut app = named_fixture(1120., "Key.pdf");
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    let answer = paired_pdfs::add(&mut app, "Answer.pdf", &[(530, 720); 3]);
    app.shortcut(Action::CompareTabs);
    orientation(&mut app, Horizontal);
    let before = order(&app);
    app.shortcut(Action::SwapSides);
    assert_eq!(order(&app), before, "top and bottom panes move no tabs");
    orientation(&mut app, Vertical);
    assert_over_own_pages(&mut app, "turned side by side");

    let third = paired_pdfs::add(&mut app, "Third.pdf", &[(530, 720); 3]);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(answer)));
    let before = order(&app);
    app.shortcut(Action::SwapSides);
    assert_eq!(order(&app), before, "three tabs stay where they are");
    let spare = before
        .into_iter()
        .find(|&doc| app.window().pair().unwrap().other(doc).is_none())
        .unwrap();
    assert_ne!(spare, answer);
    assert!(app.prev.all_docs().contains(&third));
    app.send(Message::Strip(app.id, tabs::StripMessage::Close(spare)));
    finish(&mut app);
    assert_eq!(order(&app).len(), 2);
    assert_over_own_pages(&mut app, "after the third tab closed");
}
