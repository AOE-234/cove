//! Dragging a window title onto split spots, vacant panes, or cancel/page drags.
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

fn send_title(app: &mut App, event: DragEvent, image: bool) -> bool {
    let surface = app.window().surface.unwrap();
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: image,
    };
    let task = app.prev.handle_surface_drag(event, surface, info);
    app.absorb(task);
    app.settle(vec![]);
    surface_takes_drop(surface)
}

fn enter_at(surface: usize, p: iced::Point) -> DragEvent {
    DragEvent::Entered {
        surface,
        accepted: true,
        x: p.x.into(),
        y: p.y.into(),
    }
}

fn move_at(surface: usize, p: iced::Point) -> DragEvent {
    DragEvent::Moved {
        surface,
        x: p.x.into(),
        y: p.y.into(),
    }
}

fn release(app: &mut App, path: &Path, at: iced::Point) {
    let surface = app.window().surface.unwrap();
    let drop = DragEvent::Dropped {
        surface,
        x: at.x.into(),
        y: at.y.into(),
        mime: prev::dnd::URI_LIST_MIME.into(),
        data: prev::drag::uri_list(path),
        action: prev::drag::Action::Copy,
    };
    assert!(!send_title(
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
fn ui_invariant_title_opens_another_view_on_the_chosen_side() {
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
            let (owner, image) = (app.doc(), format == "Photo");
            if format == "Pages" {
                app.shortcut(Action::Thumbnails);
            }
            let fullscreen = index >= 2;
            app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
            app.frame(TITLE_BAR, MEDIUM, fullscreen);
            finish(&mut app);
            draw_only(&mut app, &reading_theme(false));
            let area = app.window().split_area(image).unwrap();
            assert!(format != "Pages" || area.x > 100.);
            assert!(!fullscreen || !app.prev.can_move_tab(owner));
            let path = title(&mut app, surface);
            let before = std::fs::read(&path).unwrap();
            let spot = edges(&app)[index];
            let (at, blank) = (
                spot.rest().center(),
                iced::Point::new(area.center_x(), area.y + 100.),
            );
            if index == 0 {
                app.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Off;
                assert!(
                    !send_title(&mut app, enter_at(surface, at), image)
                        && app.prev.split_rails(app.id).is_none()
                );
                release(&mut app, &path, at);
                assert!(!view(&mut app).0 && app.window().comparison_state.is_none());
                title(&mut app, surface);
            }
            let start = Instant::now();
            let _clock = OnDrop(|| paired::TEST_EDGE_TIME.set(None));
            paired::TEST_EDGE_TIME.set(Some(start));
            let delay = if index % 2 == 0 { Immediate } else { BriefHold };
            app.prev.settings.edge_split_delay = delay;
            assert!(!send_title(&mut app, enter_at(surface, blank), image));
            let labels = words(&mut app);
            assert!(
                NAMES.iter().all(|n| labels.iter().any(|s| s == n)),
                "{format} {labels:?}"
            );
            assert_eq!(
                send_title(&mut app, move_at(surface, at), image),
                delay == Immediate
            );
            if delay == BriefHold {
                let generation = app.window().file_split.unwrap().generation;
                paired::TEST_EDGE_TIME.set(Some(start + delay.duration().unwrap()));
                app.deliver(vec![Message::EdgeWake(app.id, generation)]);
                assert!(send_title(&mut app, move_at(surface, at), image));
            }
            assert_eq!(app.prev.chosen_edge(app.id), Some(spot));
            release(&mut app, &path, at);
            assert_eq!(
                view(&mut app),
                (true, orientation, original),
                "{format} {index}"
            );
            assert!(
                app.doc() == owner
                    && app.window().tabs.len() == 1
                    && app.window().comparison_state.is_none()
            );
            assert_eq!(std::fs::read(path).unwrap(), before);
        }
    }
}

#[test]
fn ui_invariant_vacant_pane_cancel_and_page_drags() {
    use iced::keyboard::Modifiers;

    // 1. Vacant split pane accepts its own title.
    let mut app = fixture(865.);
    prepare(&mut app, MEDIUM);
    app.shortcut(Action::ToggleSplitView);
    draw_only(&mut app, &reading_theme(false));
    let at = app.window().companion_bounds.get().center();
    assert!(app.window().vacant_at(at).is_some());
    let path = title(&mut app, 27902);
    assert!(send_title(&mut app, enter_at(27902, at), false));
    release(&mut app, &path, at);
    assert!(app.pdf().split_view_active() && app.window().tabs.len() == 1);

    // 2. Sidebar edge, screenshot modifiers, cancel on blank, and outgoing page drags.
    let mut app = fixture(865.);
    app.shortcut(Action::Thumbnails);
    let area = prepare(&mut app, MEDIUM);
    assert!(area.x > 100.);
    let (surface, owner) = (27903, app.doc());
    let right = iced::Point::new(MEDIUM.width - 1., area.center_y());
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(surface);
    app.prev.settings.edge_split_delay = Immediate;
    assert!(
        send_title(&mut app, enter_at(surface, right), false)
            && app.prev.chosen_edge(app.id) == Some(edges(&app)[1])
    );
    send_title(&mut app, DragEvent::Left { surface }, false);

    let path = title(&mut app, surface);
    let (before, pages) = (std::fs::read(&path).unwrap(), app.viewer().page_count());
    app.deliver(vec![Message::Modifiers(
        app.id,
        Modifiers::CTRL | Modifiers::LOGO | Modifiers::SHIFT,
    )]);
    assert!(
        send_title(&mut app, enter_at(surface, right), false)
            && app.prev.chosen_edge(app.id) == Some(edges(&app)[1])
    );
    let blank = iced::Point::new(area.center_x(), area.y + 100.);
    assert!(!send_title(&mut app, move_at(surface, blank), false));
    release(&mut app, &path, blank);
    app.deliver(vec![Message::Modifiers(app.id, Modifiers::empty())]);
    assert!(!app.pdf().split_view_active() && app.window().comparison_state.is_none());
    assert!(
        app.doc() == owner
            && app.viewer().page_count() == pages
            && std::fs::read(path).unwrap() == before
    );

    app.prev.drag_origin = Some(owner);
    app.prev.pdf_mut(owner).unwrap().set_outgoing_pages(vec![0]);
    for whole in [false, true] {
        app.prev.drag_whole = whole;
        assert!(!send_title(&mut app, enter_at(surface, right), false));
        assert!(app.prev.split_rails(app.id).is_none() && app.prev.chosen_edge(app.id).is_none());
        send_title(&mut app, DragEvent::Left { surface }, false);
    }
}
