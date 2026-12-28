//! Every way a page is made or comes back, with Command let go of before Cove
//! hears of it. 28 Dec 2026: such a page kept the hand and took no mark.
use super::*;
use crate::app::save_tests::Driver;
use crate::app::tab_open::OpenFrom;
use prev_store::session as saved;

/// Every way a page is made, or comes back.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Opened alone; `from` says where from.
    Opened(&'static str),
    /// In front of others opened with it.
    Together,
    /// Not in front of those: shown by a later command.
    Behind,
    BackToTab,
    ReopenedTab,
    OwnWindow,
    AtStart,
    Split,
    SplitClosed,
    Compared,
    CompareClosed,
    FullScreen,
    FullScreenLeft,
}

/// The names of all places Cove opens a file from. A new one fails to compile
/// here; it needs a name and its line in `opened_from`.
fn name(from: OpenFrom) -> &'static str {
    match from {
        OpenFrom::External => "Finder",
        OpenFrom::Window(_) => "the Open panel",
        OpenFrom::Start(_) => "Start",
        OpenFrom::NewTab(_) => "a new tab",
        OpenFrom::Folder(_) => "the Folder Bar",
        OpenFrom::NewWindow => "a new window",
        OpenFrom::Strip(_) => "a drop on the tabs",
    }
}

fn opened_from(id: window::Id) -> [OpenFrom; 7] {
    [
        OpenFrom::External,
        OpenFrom::Window(id),
        OpenFrom::Start(id),
        OpenFrom::NewTab(id),
        OpenFrom::Folder(id),
        OpenFrom::NewWindow,
        OpenFrom::Strip(id),
    ]
}

/// Goes to the window that shows `path`, and to its tab.
fn go_to(app: &mut App, path: &Path) {
    let started = Instant::now();
    while app.prev.tab_showing(path).is_none() {
        assert!(started.elapsed() < Duration::from_secs(30), "never opened");
        prev_test_kit::reading::pump(app);
    }
    let doc = app.prev.tab_showing(path).unwrap();
    if app.prev.locate(doc).unwrap().0 != app.id {
        returned_panes::follow(app, doc);
    }
    if app.doc() != doc {
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    }
    finish(app);
}

/// Quits with the tab open, and starts Cove again with it.
fn start_again(app: &mut App, path: &Path) {
    let file = app._dir.path().join("session.toml");
    let tab = app.prev.snapshot_tab(app.window().active_tab()).unwrap();
    let mut store = saved::Store::new(Some(file.clone()));
    store.set_enabled(true).unwrap();
    let window = saved::Window {
        frame: None,
        active: 0,
        tabs: vec![tab],
    };
    store.finish(vec![window]).unwrap();
    let mut driver = Driver::new();
    let open = driver.prev.open_at_launch(vec![], Some(file));
    driver.add(open);
    let shown = |driver: &Driver| {
        let doc = driver.prev.tab_showing(path)?;
        driver
            .pdf(driver.prev.locate(doc)?.0)?
            .viewer()
            .map(|_| doc)
    };
    assert!(driver.run_until(Duration::from_secs(8), |driver| shown(driver).is_some()));
    let doc = shown(&driver).unwrap();
    app.prev = driver.prev;
    app.hold(Task::none());
    app.id = app.prev.locate(doc).unwrap().0;
    app.send(Message::Modifiers(app.id, Modifiers::COMMAND));
    returned_panes::follow(app, doc);
}

/// An app in which `way` is the next thing to do, and then that, with
/// Command let go of before Cove hears of it.
fn page_by(way: Way) -> (App, DocId) {
    let mut app = if way == Way::Opened("Start") {
        let mut app = start_app(1500., false);
        app.hold(Task::none());
        app.prev.settings.open_in_tabs = true;
        app
    } else {
        two_tabs(1500.)
    };
    let folder = app._dir.path().to_owned();
    let [path, other] = ["Grades.pdf", "Another.pdf"].map(|name| folder.join(name));
    for path in [&path, &other] {
        five_pages(path);
    }
    let split = |app: &mut App| app.shortcut(Action::ToggleSplitView);
    let compare = |app: &mut App| app.shortcut(Action::CompareTabs);
    let full = |app: &mut App, full| {
        let bar = if full { 0. } else { TITLE_BAR };
        app.frame(bar, Size::new(1500., 760.), full);
    };
    // What is there before.
    match way {
        Way::Opened(_) | Way::Together => {}
        Way::Behind => {
            open_all(&mut app, &[other.clone(), path.clone()]);
        }
        _ => {
            open_all(&mut app, std::slice::from_ref(&path));
            go_to(&mut app, &path);
        }
    }
    let doc = app.doc();
    match way {
        Way::BackToTab => app.shortcut(Action::PreviousTab),
        Way::ReopenedTab => app.send(Message::Strip(app.id, tabs::StripMessage::Close(doc))),
        Way::SplitClosed => {
            show_again(&mut app);
        }
        Way::CompareClosed => compare(&mut app),
        Way::FullScreenLeft => full(&mut app, true),
        _ => {}
    }
    if way != Way::Opened("Start") {
        finish(&mut app);
    }
    let split_before = is_split(&app);
    with_command(&mut app, true, |app| match way {
        Way::Opened(place) => {
            let from = opened_from(app.id)
                .into_iter()
                .find(|&from| name(from) == place);
            let open = app.prev.open_from(vec![path.clone()], from.unwrap());
            app.absorb(open);
            go_to(app, &path);
        }
        Way::Together => {
            open_all(app, &[path.clone(), other.clone()]);
        }
        Way::Behind | Way::BackToTab => go_to(app, &path),
        Way::ReopenedTab => {
            app.shortcut(Action::ReopenClosedTab);
            go_to(app, &path);
        }
        Way::OwnWindow => returned_panes::into_own_window(app, doc),
        Way::AtStart => start_again(app, &path),
        Way::Split | Way::SplitClosed => split(app),
        Way::Compared | Way::CompareClosed => compare(app),
        Way::FullScreen => full(app, true),
        Way::FullScreenLeft => full(app, false),
    });
    let split_now = matches!(way, Way::Split | Way::Compared);
    let closed = matches!(way, Way::SplitClosed | Way::CompareClosed);
    assert_eq!(
        (split_before, is_split(&app)),
        (closed, split_now),
        "{way:?}"
    );
    let doc = app.prev.tab_showing(&path).unwrap();
    assert_eq!(app.doc(), doc, "{way:?}");
    (app, doc)
}

/// What is wrong with a page made that way: a grade, words and a box must be
/// in the file, on the page that is shown.
fn takes_marks(way: Way) -> Option<String> {
    let (mut app, doc) = page_by(way);
    app.enter_page_number(GOES_TO + 1);
    finish(&mut app);
    let pages = (app.place().0, app.viewer().current);
    if pages != (GOES_TO, GOES_TO) {
        return Some(format!("{way:?}: page shown, page of commands: {pages:?}"));
    }
    for mark in [Mark::Field, Mark::Words, Mark::Box] {
        make(&mut app, mark);
    }
    assert_eq!(app.doc(), doc, "{way:?}");
    let grade = is_in_file(&mut app, Mark::Field);
    let file = MupdfEngine.open(app.pdf().path()).unwrap();
    let marks = file.annotations(GOES_TO).unwrap();
    let marks = marks.iter().filter(|mark| mark.kind.is_editable()).count();
    (!grade || marks != 2).then(|| format!("{way:?}: grade {grade}, {marks} marks of 2"))
}

fn all_take_marks(ways: &[Way]) {
    load_ui_fonts();
    let wrong: Vec<_> = ways.iter().copied().filter_map(takes_marks).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// The rows are in three tests so that they run side by side.

#[test]
fn quick_a_page_opened_with_command_let_go_takes_marks() {
    let places = opened_from(window::Id::unique()).map(name);
    all_take_marks(&places.map(Way::Opened));
}

#[test]
fn quick_a_page_back_with_command_let_go_takes_marks() {
    all_take_marks(&[
        Way::Together,
        Way::Behind,
        Way::BackToTab,
        Way::ReopenedTab,
        Way::OwnWindow,
        Way::AtStart,
    ]);
}

#[test]
fn quick_a_page_split_or_in_full_screen_with_command_let_go_takes_marks() {
    all_take_marks(&[
        Way::Split,
        Way::SplitClosed,
        Way::Compared,
        Way::CompareClosed,
        Way::FullScreen,
        Way::FullScreenLeft,
    ]);
}
