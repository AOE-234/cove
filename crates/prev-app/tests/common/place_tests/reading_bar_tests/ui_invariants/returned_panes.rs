//! Pages beside each other, hidden before they scrolled, show the page that
//! commands act on when they are back.

use super::tab_drag_out::two_tabs;
use super::*;

const PAGE: usize = 1;

fn choose(app: &mut App, doc: DocId) {
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    finish(app);
}

fn go() -> PdfMessage {
    PdfMessage::GoTo {
        page: PAGE,
        point: None,
    }
}

/// Moves the tab to a window of its own, and goes on in that window.
pub(super) fn into_own_window(app: &mut App, doc: DocId) {
    let to = crate::app::tab_move::Destination::NewWindow(None);
    let moved = app.prev.move_tab(doc, to);
    app.absorb(moved);
    follow(app, doc);
}

/// Goes on in the window that has the tab now.
pub(super) fn follow(app: &mut App, doc: DocId) {
    app.id = app.prev.locate(doc).unwrap().0;
    app.cache = None;
    app.size = app.window().size;
    let _ = app.pass(&[]);
    app.send(Message::WindowOpened(app.id));
    app.send(Message::TitleBarMeasured(app.id, TITLE_BAR));
    finish(app);
}

/// Where the page scrollers are, from left to right.
fn panes(app: &mut App) -> Vec<f32> {
    let mut panes: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(shown, all, _)| shown.height > 120. && all.height > shown.height + 100.)
        .collect();
    panes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    panes.iter().map(|pane| pane.2.y).collect()
}

fn select(app: &mut App, doc: DocId) {
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(doc),
    )]);
}

#[test]
fn a_split_pane_hidden_before_it_scrolled_shows_its_page_when_it_is_back() {
    load_ui_fonts();
    let mut app = two_tabs(1100.);
    let [first, second] = [0, 1].map(|at| app.window().tabs[at].id);
    let third = paired_pdfs::add(&mut app, "Third.pdf", &[(612, 792); 2]);
    choose(&mut app, first);
    choose(&mut app, second);
    app.shortcut(Action::CompareTabs);
    finish(&mut app);
    assert!(app.window().pair().is_some());
    let hidden = app.doc();
    app.deliver(vec![Message::Pdf(hidden, P::Viewer(go()))]);
    for _ in 0..2 {
        select(&mut app, third);
        finish(&mut app);
        assert!(app.window().pair().is_some() && app.doc() == third);
        select(&mut app, hidden);
        let frame = Event::Window(window::Event::RedrawRequested(Instant::now()));
        let messages = app.pass(&[frame]);
        app.deliver(messages);
        assert!(!app.pending.is_empty(), "the place was not asked for");
    }
    select(&mut app, third);
    finish(&mut app);
    choose(&mut app, hidden);
    let believed = app.viewer().view.y;
    let at = panes(&mut app);
    assert_eq!(app.viewer().current, PAGE);
    assert!(
        at.len() == 2 && believed > 100. && at.iter().any(|y| (y - believed).abs() < 2.),
        "panes at {at:?}, page commands at {believed}"
    );
    app.shortcut(Action::RotateRight);
    finish(&mut app);
    let sizes = app.saved_and_reopened().page_sizes();
    let wide: Vec<_> = sizes.iter().map(|size| size.0 > size.1).collect();
    assert_eq!(wide, [false, true], "the page turned in the file");
}

#[test]
fn both_views_of_one_pdf_show_their_page_when_its_tab_is_back() {
    load_ui_fonts();
    let mut app = two_tabs(1100.);
    let [other, doc] = [0, 1].map(|at| app.window().tabs[at].id);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Again));
    finish(&mut app);
    assert!(app.pdf().split_view_active());
    app.deliver(vec![
        Message::Pdf(doc, P::Viewer(go())),
        Message::Pdf(doc, P::SplitViewer(go())),
    ]);
    choose(&mut app, other);
    choose(&mut app, doc);
    let believed = app.viewer().view.y;
    let at = panes(&mut app);
    assert!(
        at.len() == 2 && believed > 100. && at.iter().all(|y| (y - believed).abs() < 2.),
        "views at {at:?}, page commands at {believed}"
    );
}

#[test]
fn a_tab_moved_before_it_scrolled_shows_its_page_in_the_other_window() {
    load_ui_fonts();
    for hidden in [false, true] {
        let mut app = two_tabs(1100.);
        let [other, doc] = [0, 1].map(|at| app.window().tabs[at].id);
        app.deliver(vec![Message::Pdf(doc, P::Viewer(go()))]);
        app.pending.clear();
        if hidden {
            choose(&mut app, other);
        }
        into_own_window(&mut app, doc);
        let (shown, _) = app.place();
        assert_eq!(
            (shown, app.viewer().current),
            (PAGE, PAGE),
            "page on the screen, page of commands; hidden first: {hidden}"
        );
    }
}
