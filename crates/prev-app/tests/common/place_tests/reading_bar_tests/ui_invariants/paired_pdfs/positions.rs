//! Document position stability across split open, file/tab drops, orientation
//! swaps, same-file splits, and closing split view.
use super::*;
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

#[derive(Clone, Copy, Debug)]
struct Position {
    page: usize,
    zoom: f32,
    /// The scroll offset across.
    x: f32,
    /// How far into the page the view's left edge is. Margins are a share
    /// of the pane, so a narrower pane moves the page and the
    /// offset together and leaves this alone.
    into_page: f32,
    y: f32,
    point_y: f32,
}

fn position(app: &App, doc: DocId) -> Position {
    let v = viewer(app, doc);
    let point = v.layout.to_page(v.current, v.view.x, v.view.y).unwrap();
    Position {
        page: v.current,
        zoom: v.layout.zoom,
        x: v.view.x,
        into_page: point.x,
        y: v.view.y,
        point_y: point.y,
    }
}

fn go_to_seven(app: &mut App, fixed: bool) -> Position {
    app.prev.settings_path = Some(app._dir.path().join("options.toml"));
    app.tell_pdf(PdfMessage::Zoom(if fixed {
        Zoom::To(1.5)
    } else {
        Zoom::FitWidth
    }));
    let v = viewer(app, app.doc());
    let y = v.layout.page_area(6).unwrap().y + 127.375;
    app.wheel(v.view.y - y);
    finish(app);
    let place = position(app, app.doc());
    assert!(place.page == 6 && (place.y - y).abs() < 1., "{place:?}");
    place
}

fn stays(app: &mut App, doc: DocId, place: Position, step: &str) {
    app.settle(vec![]);
    finish(app);
    let now = position(app, doc);
    let scrolls: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(r, c, _)| r.height > 150. && c.height > r.height * 2.)
        .collect();
    let report = format!("{step}: expected {place:?}, actual {now:?}, drawn {scrolls:?}");
    assert!(
        now.page == place.page && (now.point_y - place.point_y).abs() < 0.04,
        "{report}"
    );
    if (now.zoom - place.zoom).abs() < 0.0001 {
        assert!(
            (now.y - place.y).abs() < 0.04
                && ((now.into_page - place.into_page).abs() < 0.04
                    || (now.x == 0. && place.x == 0.)),
            "{report}"
        );
    }
    assert!(
        scrolls
            .iter()
            .any(|(_, _, p)| (p.y - now.y).abs() <= 0.51 && (p.x - now.x).abs() <= 0.51),
        "{report}"
    );
}

fn prepare_link(app: &mut App) {
    use prev::ui::reading::controls::{Control, Pane, Rate};
    for action in [
        Action::LinkScrolling,
        Action::Reading(Control::Link(
            prev_store::settings::LinkedScrollMode::MatchPagePosition,
        )),
        Action::Reading(Control::PaneSpeed(Pane::First, Rate::Double)),
        Action::Reading(Control::PaneSpeed(Pane::Second, Rate::Half)),
        Action::SwapSides,
    ] {
        app.send(Message::External(crate::External::Menu(action)));
    }
    check_link(app);
}

fn check_link(app: &App) {
    use prev::ui::reading::controls::{Pane, Rate};
    let r = app.prev.menu_state().reading;
    assert!(
        r.linked.enabled && r.mode == prev_store::settings::LinkedScrollMode::MatchPagePosition
    );
    assert_eq!(
        (r.linked.rates, r.pane),
        ([Rate::Half, Rate::Double], Pane::Second)
    );
}

#[test]
fn split_position_stays_on_page_seven_across_drop_tab_and_same_file_flows() {
    use prev::dnd::DragEvent;

    // 1. File dropped in empty pane.
    let mut app = pdf_fixture_with(1118., "Workbook.pdf", |p| {
        numbered_packet(p, &[(612, 792); 18])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, true);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "open side by side");
    prepare_link(&mut app);
    let _ = reading_image(&mut app, false);
    let at = app.window().companion_bounds.get().center();
    let path = app._dir.path().join("Answers.pdf");
    numbered_packet(&path, &[(545, 665); 8]);
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(227);
    app.deliver(vec![Message::External(crate::External::Drag(
        DragEvent::Dropped {
            surface: 227,
            x: at.x as f64,
            y: at.y as f64,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(&path),
            action: prev::drag::Action::Copy,
        },
    ))]);
    stays(&mut app, owner, place, "drop a file");
    check_link(&app);
    assert!(app.window().pair().is_some() && app.doc() == owner);
    for (act, step) in [
        (Action::SplitOrientation(Horizontal), "top and bottom"),
        (Action::SwapSides, "swap"),
        (Action::SplitOrientation(Vertical), "side by side again"),
        (Action::SplitOrientation(Vertical), "close split"),
    ] {
        app.shortcut(act);
        stays(&mut app, owner, place, step);
    }
    assert!(app.prev.menu_state().split_active.is_none());

    // 2. Fit-width + selecting an open tab preserves both tabs' places.
    let mut app = pdf_fixture_with(1118., "Notes.pdf", |p| {
        numbered_packet(p, &[(525, 671); 18])
    });
    let notes = app.doc();
    let notes_place = go_to_seven(&mut app, true);
    let owner = add(&mut app, "Workbook.pdf", &[(612, 792); 18]);
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "fit when opening");
    prepare_link(&mut app);
    let ticket = app.window().choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(notes))]);
    stays(&mut app, owner, place, "fit when choosing tab");
    check_link(&app);
    stays(&mut app, notes, notes_place, "other tab");
    for (act, step) in [
        (Action::SwapSides, "swap"),
        (Action::SplitOrientation(Horizontal), "rotate"),
    ] {
        app.shortcut(act);
        stays(&mut app, owner, place, step);
        stays(&mut app, notes, notes_place, step);
    }
    app.shortcut(Action::SplitOrientation(Horizontal));
    assert!(app.prev.menu_state().split_active.is_none());
    stays(&mut app, owner, place, "fit after closing");
    assert!((position(&app, owner).zoom - place.zoom).abs() < 0.001);

    // 3. Second view of the same PDF preserves position through rotate/swap/close.
    let mut app = pdf_fixture_with(1100., "Workbook.pdf", |p| {
        numbered_packet(p, &[(612, 792); 16])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, true);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    stays(&mut app, owner, place, "same file");
    assert!(app.pdf().split_view_active());
    for (act, step) in [
        (Action::SplitOrientation(Horizontal), "rotate"),
        (Action::SwapSides, "swap"),
        (Action::ToggleSplitView, "close"),
    ] {
        app.shortcut(act);
        stays(&mut app, owner, place, step);
    }
}

#[test]
fn ui_invariant_walkthrough_companion_and_same_pdf_at_page_seven() {
    // 1. Drop fitted companion at page seven.
    let mut app = pdf_fixture_with(900., "First.pdf", |p| numbered_packet(p, &[(612, 792); 12]));
    app.shortcut(Action::FitWidth);
    app.prev.places = prev_store::places::Places::new(Some(app._dir.path().join("places.toml")));
    let first = app.pdf().path().to_owned();
    app.prev
        .places
        .remember(&first, app.pdf().session_place().unwrap())
        .unwrap();
    let companion = add(&mut app, "Companion.pdf", &[(612, 792); 12]);
    let full = viewer(&app, companion).layout.zoom;
    let owner = add(&mut app, "Coastal.pdf", &[(612, 792); 12]);
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "before drop");
    let _ = reading_image(&mut app, false);
    let at = app.window().companion_bounds.get().center();
    let task = app
        .prev
        .drag_tab_out(app.id, companion, iced::Point::new(410., 72.), at);
    app.absorb(task);
    stays(&mut app, owner, place, "after drop");
    assert_eq!(app.window().pair().unwrap().other(owner), Some(companion));
    for (step, orientation) in [Vertical, Horizontal, Vertical].into_iter().enumerate() {
        if step > 0 {
            app.shortcut(Action::SplitOrientation(orientation));
            finish(&mut app);
        }
        let v = viewer(&app, companion);
        let paper = v.layout.page_area(0).unwrap();
        assert!(paper.right() <= v.view.width + 0.01 && v.view.x == 0.);
        assert!((v.layout.zoom - viewer(&app, owner).layout.zoom).abs() < 0.001);
        if orientation == Vertical {
            assert!(v.layout.zoom < full * 0.55);
        }
    }

    // 2. Same PDF begins at the same line on page seven.
    let mut app = pdf_fixture_with(900., "Coastal.pdf", |p| {
        numbered_packet(p, &[(612, 792); 12])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "before choosing Again");
    let ticket = app.window().choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    stays(&mut app, owner, place, "after choosing Again");
    let views: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(r, c, _)| r.height > 150. && c.height > r.height * 2.)
        .collect();
    assert!(views.len() == 2 && (views[0].2.y - views[1].2.y).abs() < 0.51);
}
