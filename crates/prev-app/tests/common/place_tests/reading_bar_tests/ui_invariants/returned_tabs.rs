//! A tab hidden before its page scrolled shows, when it is back, the page
//! that commands act on.

use super::tab_drag_out::two_tabs;
use super::*;
use prev_store::places::Places;

const PAGE: usize = 1;

fn choose(app: &mut App, doc: DocId) {
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    finish(app);
}

/// Works until a scroll of `doc` to `PAGE` waits to be carried out.
fn until_scroll_waits(app: &mut App, doc: DocId) {
    let started = Instant::now();
    let there = |app: &mut App| {
        let viewer = app.prev.pdf_mut(doc).and_then(|pdf| pdf.viewer());
        viewer.is_some_and(|viewer| viewer.current == PAGE)
    };
    while !there(app) {
        assert!(started.elapsed() < Duration::from_secs(30), "never opened");
        let held = app.held.as_mut().unwrap();
        held.pool.run_until_stalled();
        while let Ok(action) = held.receiver.try_recv() {
            match action {
                iced_runtime::Action::Widget(op) => app.pending.push(op),
                iced_runtime::Action::Output(message) => app.ready.push(message),
                _ => {}
            }
        }
        app.drain();
        let frame = Event::Window(window::Event::RedrawRequested(Instant::now()));
        let messages = app.pass(&[frame]);
        app.deliver(messages);
    }
    assert!(
        !app.pending.is_empty(),
        "the scroll was already carried out"
    );
}

/// The ways back to a hidden tab.
#[derive(Clone, Copy, Debug)]
enum Back {
    Chosen,
    Stepped,
    LeftAlone,
    OwnWindow,
}

fn come_back(app: &mut App, way: Back, other: DocId, doc: DocId) {
    match way {
        Back::Chosen => choose(app, doc),
        Back::Stepped => app.shortcut(Action::PreviousTab),
        Back::LeftAlone => app.send(Message::Strip(app.id, tabs::StripMessage::Close(other))),
        Back::OwnWindow => returned_panes::into_own_window(app, doc),
    }
    finish(app);
    assert_eq!(app.doc(), doc, "{way:?}");
}

/// 28 Dec 2026: a tab showed one page while Rotate turned another.
#[test]
fn quick_a_tab_hidden_before_it_scrolled_shows_the_page_a_command_turns() {
    use Back::{Chosen, LeftAlone, OwnWindow, Stepped};
    load_ui_fonts();
    let ways = [Chosen, Stepped, LeftAlone, OwnWindow].map(|way| (way, false));
    let mut wrong = vec![];
    for (way, opened_again) in [(Chosen, true)].into_iter().chain(ways) {
        let mut app = two_tabs(1100.);
        app.prev.places = Places::new(Some(app._dir.path().join("places.toml")));
        let [other, mut doc] = [0, 1].map(|at| app.window().tabs[at].id);
        assert_eq!(app.doc(), doc);
        let go = PdfMessage::GoTo {
            page: PAGE,
            point: None,
        };
        if opened_again {
            app.tell_pdf(go);
            finish(&mut app);
            let path = app.pdf().path().to_path_buf();
            app.send(Message::Strip(app.id, tabs::StripMessage::Close(doc)));
            finish(&mut app);
            assert_eq!(app.prev.places.get(&path).unwrap().page, PAGE);
            app.deliver(vec![Message::External(External::OpenPaths(vec![
                path.clone(),
            ]))]);
            let started = Instant::now();
            while app.prev.tab_showing(&path).is_none() {
                assert!(started.elapsed() < Duration::from_secs(30));
                app.drain();
                app.held.as_mut().unwrap().pool.run_until_stalled();
                while let Ok(action) = app.held.as_mut().unwrap().receiver.try_recv() {
                    if let iced_runtime::Action::Output(message) = action {
                        app.deliver(vec![message]);
                    }
                }
            }
            doc = app.prev.tab_showing(&path).unwrap();
            assert_eq!(app.doc(), doc);
            until_scroll_waits(&mut app, doc);
        } else {
            app.deliver(vec![Message::Pdf(doc, P::Viewer(go))]);
        }
        choose(&mut app, other);
        come_back(&mut app, way, other, doc);

        let (shown, _) = app.place();
        app.shortcut(Action::RotateRight);
        finish(&mut app);
        let sizes = app.saved_and_reopened().page_sizes();
        let turned = sizes.iter().position(|&(width, height)| width > height);
        if (shown, turned) != (PAGE, Some(PAGE)) {
            wrong.push((way, opened_again, shown, turned));
        }
    }
    assert!(
        wrong.is_empty(),
        "way back, opened again, page on the screen, page turned: {wrong:?}"
    );
}
