//! Wish 279. Start after AppKit has accepted the title drag, then send
//! its file URL through the same surface events as a native drag.
use super::*;
use prev::dnd::{DragPayloadInfo, surface_takes_drop};
use ui::reading::controls::Pane;

const MEDIUM: Size = Size::new(865., 660.);

fn title(app: &mut App, surface: usize) -> PathBuf {
    let doc = app.doc();
    app.prev.drag_origin = Some(doc);
    app.prev.drag_whole = true;
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(surface);
    let Content::Document(d) = &app.prev.tab(doc).unwrap().content else {
        unreachable!()
    };
    d.shown_path().to_owned()
}

fn event(app: &mut App, event: DragEvent, image: bool) -> bool {
    let surface = app.prev.windows[&app.id].surface.unwrap();
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: image,
    };
    let task = app.prev.handle_surface_drag(event, surface, info);
    app.absorb(task);
    app.settle(vec![]);
    surface_takes_drop(surface)
}

fn release(app: &mut App, path: &Path, at: iced::Point) {
    let surface = app.prev.windows[&app.id].surface.unwrap();
    let drop = DragEvent::Dropped {
        surface,
        x: at.x.into(),
        y: at.y.into(),
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: prev::drag::uri_list(path),
        action: prev::drag::Action::Copy,
    };
    assert!(!event(
        app,
        drop,
        path.extension().is_some_and(|e| e == "png")
    ));
    app.deliver(vec![Message::External(crate::External::Drag(
        DragEvent::SourceEnded {
            action: Some(prev::drag::Action::Copy),
        },
    ))]);
    assert!(app.prev.drag_origin.is_none() && !app.prev.drag_whole);
}

fn view(app: &mut App) -> (bool, settings::SplitOrientation, Pane) {
    let doc = app.doc();
    if let Some(p) = app.prev.pdf_mut(doc) {
        (p.split_view_active(), p.split_orientation(), p.reading.pane)
    } else if let Some(m) = app.prev.markdown_mut(doc) {
        (m.split_view_active(), m.split_orientation(), m.reading.pane)
    } else {
        let i = app.prev.images_mut(doc).unwrap();
        (i.split_view_active(), i.split_orientation(), i.reading.pane)
    }
}

#[test]
fn ui_invariant_wish_279_title_opens_another_view_on_the_chosen_side() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let surface = 27901;
    for (index, (orientation, original)) in [
        (Vertical, Pane::Second),
        (Vertical, Pane::First),
        (Horizontal, Pane::Second),
        (Horizontal, Pane::First),
    ]
    .into_iter()
    .enumerate()
    {
        for (format, mut app) in formats().into_iter().chain([("Pages", fixture(865.))]) {
            let owner = app.doc();
            let image = format == "Photo";
            if format == "Pages" {
                app.shortcut(Action::Thumbnails);
            }
            let fullscreen = index >= 2;
            app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
            app.frame(TITLE_BAR, MEDIUM, fullscreen);
            finish(&mut app);
            let _ = reading_image(&mut app, false);
            let area = app.prev.windows[&app.id].split_area(image).unwrap();
            if format == "Pages" {
                assert!(area.x > 100.);
            }
            if fullscreen {
                assert!(!app.prev.can_move_tab(owner));
            }
            let path = title(&mut app, surface);
            let before = std::fs::read(&path).unwrap();
            let spot = edges(&app)[index];
            let at = spot.rest().center();
            let blank = iced::Point::new(area.center_x(), area.y + 100.);
            let enter = |p: iced::Point| DragEvent::Entered {
                surface,
                accepted: true,
                x: p.x.into(),
                y: p.y.into(),
            };
            if index == 0 {
                app.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Off;
                assert!(!event(&mut app, enter(at), image));
                assert!(app.prev.split_rails(app.id).is_none());
                release(&mut app, &path, at);
                assert!(!view(&mut app).0);
                assert!(app.prev.windows[&app.id].comparison_state.is_none());
                title(&mut app, surface);
            }
            let start = Instant::now();
            paired::TEST_EDGE_TIME.set(Some(start));
            let delay = if index % 2 == 0 { Immediate } else { BriefHold };
            app.prev.settings.edge_split_delay = delay;
            assert!(!event(&mut app, enter(blank), image));
            let labels = words(&mut app);
            for name in NAMES {
                assert!(
                    labels.iter().any(|s| s == name),
                    "{format} {area:?} {labels:?}"
                );
            }
            let moved = || DragEvent::Moved {
                surface,
                x: at.x.into(),
                y: at.y.into(),
            };
            assert_eq!(event(&mut app, moved(), image), delay == Immediate);
            if delay == BriefHold {
                let hold = app.prev.windows[&app.id].file_split.unwrap();
                paired::TEST_EDGE_TIME.set(Some(start + delay.duration().unwrap()));
                app.deliver(vec![Message::EdgeWake(app.id, hold.generation)]);
                assert!(event(&mut app, moved(), image));
            }
            assert_eq!(app.prev.chosen_edge(app.id), Some(spot));
            release(&mut app, &path, at);
            assert_eq!(
                view(&mut app),
                (true, orientation, original),
                "{format} {index}"
            );
            assert_eq!(app.doc(), owner);
            assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
            assert!(app.prev.windows[&app.id].comparison_state.is_none());
            assert_eq!(std::fs::read(path).unwrap(), before);
            paired::TEST_EDGE_TIME.set(None);
        }
    }
}

#[test]
fn ui_invariant_wish_279_vacant_pane_accepts_its_own_title() {
    let mut app = fixture(865.);
    prepare(&mut app, MEDIUM);
    app.shortcut(Action::ToggleSplitView);
    let _ = reading_image(&mut app, false);
    let at = app.prev.windows[&app.id].companion_bounds.get().center();
    assert!(app.prev.windows[&app.id].vacant_at(at).is_some());
    let surface = 27902;
    let path = title(&mut app, surface);
    let enter = DragEvent::Entered {
        surface,
        accepted: true,
        x: at.x.into(),
        y: at.y.into(),
    };
    assert!(event(&mut app, enter, false));
    release(&mut app, &path, at);
    assert!(app.pdf().split_view_active());
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
}

#[test]
fn ui_invariant_wish_279_sidebar_screenshot_cancel_and_page_drags() {
    use iced::keyboard::Modifiers;
    let mut app = fixture(865.);
    app.shortcut(Action::Thumbnails);
    let area = prepare(&mut app, MEDIUM);
    assert!(area.x > 100.);
    let surface = 27903;
    let owner = app.doc();
    let right = iced::Point::new(MEDIUM.width - 1., area.center_y());
    let enter = || DragEvent::Entered {
        surface,
        accepted: true,
        x: right.x.into(),
        y: right.y.into(),
    };
    let leave = DragEvent::Left { surface };
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(surface);
    app.prev.settings.edge_split_delay = Immediate;
    // Finder, then the window's title, on the same visible right edge.
    assert!(event(&mut app, enter(), false));
    assert_eq!(app.prev.chosen_edge(app.id), Some(edges(&app)[1]));
    event(&mut app, leave, false);
    let path = title(&mut app, surface);
    let before = std::fs::read(&path).unwrap();
    let pages = app.pdf().viewer().unwrap().page_count();
    app.deliver(vec![Message::Modifiers(
        app.id,
        Modifiers::CTRL | Modifiers::LOGO | Modifiers::SHIFT,
    )]);
    assert!(event(&mut app, enter(), false));
    assert_eq!(app.prev.chosen_edge(app.id), Some(edges(&app)[1]));
    let blank = iced::Point::new(area.center_x(), area.y + 100.);
    let moved = DragEvent::Moved {
        surface,
        x: blank.x.into(),
        y: blank.y.into(),
    };
    assert!(!event(&mut app, moved, false));
    release(&mut app, &path, blank);
    app.deliver(vec![Message::Modifiers(app.id, Modifiers::empty())]);

    assert!(!app.pdf().split_view_active());
    assert!(app.prev.windows[&app.id].comparison_state.is_none());
    assert_eq!(app.doc(), owner);
    assert_eq!(app.pdf().viewer().unwrap().page_count(), pages);
    assert_eq!(std::fs::read(path).unwrap(), before);

    app.prev.drag_origin = Some(owner);
    app.prev.pdf_mut(owner).unwrap().set_outgoing_pages(vec![0]);
    for whole in [false, true] {
        app.prev.drag_whole = whole;
        assert!(!event(&mut app, enter(), false));
        assert!(app.prev.split_rails(app.id).is_none());
        assert!(app.prev.chosen_edge(app.id).is_none());
        event(&mut app, DragEvent::Left { surface }, false);
    }
}
