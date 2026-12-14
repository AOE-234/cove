//! Record the document point at the top of page seven and independently
//! inspect the actual scroller translation after each change to the tree.
use super::*;
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

#[derive(Clone, Copy, Debug)]
struct Position {
    page: usize,
    zoom: f32,
    x: f32,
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
    let dy = v.view.y - y;
    app.wheel(dy);
    finish(app);
    let place = position(app, app.doc());
    assert_eq!(place.page, 6, "{place:?}");
    assert!((place.y - y).abs() < 1.);
    place
}

fn stays(app: &mut App, doc: DocId, place: Position, step: &str) {
    app.settle(vec![]);
    finish(app);
    let now = position(app, doc);
    let scrolls: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(rect, contents, _)| rect.height > 150. && contents.height > rect.height * 2.)
        .collect();
    let report = format!("{step}: expected {place:?}, actual {now:?}, drawn {scrolls:?}");
    if std::env::var_os("COVE_POSITION_TRACE").is_some() {
        eprintln!("{report}");
    }
    assert_eq!(now.page, place.page, "{report}");
    assert!((now.point_y - place.point_y).abs() < 0.04, "{report}");
    if (now.zoom - place.zoom).abs() < 0.0001 {
        assert!((now.y - place.y).abs() < 0.04, "{report}");
        assert!((now.x - place.x).abs() < 0.04, "{report}");
    }
    assert!(
        scrolls
            .iter()
            .any(|(_, _, p)| (p.y - now.y).abs() <= 0.51 && (p.x - now.x).abs() <= 0.51),
        "{report}"
    );
}

#[test]
fn split_position_stays_on_page_seven_when_a_file_is_dropped_in_the_empty_pane() {
    use prev::dnd::DragEvent;
    let mut app = pdf_fixture_with(1118., "Workbook.pdf", |path| {
        numbered_packet(path, &[(612, 792); 18])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, true);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "open side by side");
    prepare_link(&mut app);
    let _ = reading_image(&mut app, false);
    let at = app.prev.windows[&app.id].companion_bounds.get().center();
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
    assert!(app.prev.windows[&app.id].pair().is_some());
    assert_eq!(app.doc(), owner);
    app.shortcut(Action::SplitOrientation(Horizontal));
    stays(&mut app, owner, place, "top and bottom");
    app.shortcut(Action::SwapSides);
    stays(&mut app, owner, place, "swap");
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "side by side again");
    app.shortcut(Action::SplitOrientation(Vertical));
    assert!(app.prev.menu_state().split_active.is_none());
    stays(&mut app, owner, place, "close split");
}

#[test]
fn split_position_survives_fitting_and_selecting_an_open_tab() {
    let mut app = pdf_fixture_with(1118., "Notes.pdf", |path| {
        numbered_packet(path, &[(525, 671); 18])
    });
    let notes = app.doc();
    let notes_place = go_to_seven(&mut app, true);
    let owner = add(&mut app, "Workbook.pdf", &[(612, 792); 18]);
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "fit when opening");
    prepare_link(&mut app);
    let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(notes))]);
    stays(&mut app, owner, place, "fit when choosing tab");
    check_link(&app);
    stays(&mut app, notes, notes_place, "other tab");
    app.shortcut(Action::SwapSides);
    stays(&mut app, owner, place, "fit when swapping");
    stays(&mut app, notes, notes_place, "other tab after swap");
    app.shortcut(Action::SplitOrientation(Horizontal));
    stays(&mut app, owner, place, "fit after rotating");
    stays(&mut app, notes, notes_place, "other tab after rotating");
    app.shortcut(Action::SplitOrientation(Horizontal));
    assert!(app.prev.menu_state().split_active.is_none());
    stays(&mut app, owner, place, "fit after closing");
    assert!((position(&app, owner).zoom - place.zoom).abs() < 0.001);
}

#[test]
fn split_position_survives_a_second_view_of_the_same_pdf() {
    let mut app = pdf_fixture_with(1100., "Workbook.pdf", |path| {
        numbered_packet(path, &[(612, 792); 16])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, true);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    stays(&mut app, owner, place, "same file");
    assert!(app.pdf().split_view_active());
    app.shortcut(Action::SplitOrientation(Horizontal));
    stays(&mut app, owner, place, "rotate same file");
    app.shortcut(Action::SwapSides);
    stays(&mut app, owner, place, "swap the top and bottom views");
    app.shortcut(Action::ToggleSplitView);
    stays(&mut app, owner, place, "close same file");
}

#[test]
fn ui_invariant_walkthrough_drop_fitted_companion_at_page_seven() {
    let mut app = pdf_fixture_with(900., "First.pdf", |path| {
        numbered_packet(path, &[(612, 792); 12])
    });
    app.shortcut(Action::FitWidth);
    app.prev.places = prev_store::places::Places::new(Some(app._dir.path().join("places.toml")));
    let first = app.pdf().path().to_owned();
    let place = app.pdf().session_place().unwrap();
    app.prev.places.remember(&first, place).unwrap();
    let companion = add(&mut app, "Companion.pdf", &[(612, 792); 12]);
    let full = viewer(&app, companion).layout.zoom;
    let owner = add(&mut app, "Coastal.pdf", &[(612, 792); 12]);
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "before drop");
    let _ = reading_image(&mut app, false);
    let at = app.prev.windows[&app.id].companion_bounds.get().center();
    let task = app
        .prev
        .drag_tab_out(app.id, companion, iced::Point::new(410., 72.), at);
    app.absorb(task);
    stays(&mut app, owner, place, "after drop");
    assert_eq!(
        app.prev.windows[&app.id].pair().unwrap().other(owner),
        Some(companion)
    );
    for (step, orientation) in [Vertical, Horizontal, Vertical].into_iter().enumerate() {
        if step > 0 {
            app.shortcut(Action::SplitOrientation(orientation));
            finish(&mut app);
        }
        let v = viewer(&app, companion);
        let paper = v.layout.page_area(0).unwrap();
        assert!(
            paper.right() <= v.view.width + 0.01 && v.view.x == 0.,
            "{:?} {:?} {paper:?}",
            v.fit,
            v.view
        );
        assert!((v.layout.zoom - viewer(&app, owner).layout.zoom).abs() < 0.001);
        if orientation == Vertical {
            assert!(v.layout.zoom < full * 0.55);
        }
    }
}

#[test]
fn ui_invariant_walkthrough_same_pdf_begins_at_the_same_line_on_seven() {
    let mut app = pdf_fixture_with(900., "Coastal.pdf", |path| {
        numbered_packet(path, &[(612, 792); 12])
    });
    let owner = app.doc();
    let place = go_to_seven(&mut app, false);
    app.shortcut(Action::SplitOrientation(Vertical));
    stays(&mut app, owner, place, "before choosing Again");
    let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    stays(&mut app, owner, place, "after choosing Again");
    let views: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(r, c, _)| r.height > 150. && c.height > r.height * 2.)
        .collect();
    assert_eq!(views.len(), 2);
    assert!((views[0].2.y - views[1].2.y).abs() < 0.51, "{views:?}");
}

fn prepare_link(app: &mut App) {
    use prev::ui::reading::controls::{Control, Pane, Rate};
    for action in [
        Action::LinkScrolling,
        Action::Reading(Control::Link(prev_store::settings::LinkedScrollMode::MatchPagePosition)),
        Action::Reading(Control::PaneSpeed(Pane::First, Rate::Double)),
        Action::Reading(Control::PaneSpeed(Pane::Second, Rate::Half)),
        Action::SwapSides,
    ] {
        app.deliver(vec![Message::External(crate::External::Menu(action))]);
        app.settle(vec![]);
    }
    check_link(app);
}

fn check_link(app: &App) {
    use prev::ui::reading::controls::{Pane, Rate};
    let reading = app.prev.menu_state().reading;
    assert!(reading.linked.enabled);
    assert_eq!(reading.mode, prev_store::settings::LinkedScrollMode::MatchPagePosition);
    assert_eq!(reading.linked.rates, [Rate::Half, Rate::Double]);
    assert_eq!(reading.pane, Pane::Second);
}
