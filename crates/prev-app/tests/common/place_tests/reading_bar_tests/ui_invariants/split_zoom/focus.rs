use super::*;
use continuity::tall_reader;
use prev::ui::reading::controls::Control;

fn modifiers(app: &mut App, keys: Modifiers) {
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        keys,
    ))]);
    app.send(Message::Modifiers(app.id, keys));
}

fn peer(app: &mut App) -> Rectangle {
    panes(app)[app.prev.menu_state().reading.pane.other() as usize].0
}

fn at_bar(app: &mut App, at: iced::Point) {
    point(app, at);
    wheel_at(app, at, -12.);
    point(app, iced::Point::new(at.x, 27.));
}

#[test]
fn new_command_stroke_after_plain_pixels_zooms_immediately() {
    if !in_own_process(
        module_path!(),
        "new_command_stroke_after_plain_pixels_zooms_immediately",
    ) {
        return;
    }
    use winit::platform::{pinch, scroll_touch};
    for ext in ["pdf", "png", "svg", "md"] {
        let mut app = tall_reader(ext);
        let doc = app.doc();
        let zoom = |app: &mut App| match ext {
            "pdf" => app.viewer().layout.zoom,
            "md" => app.prev.markdown_mut(doc).unwrap().reading_preferences().0 as f32,
            _ => app.prev.images_mut(doc).unwrap().zoom(),
        };
        app.shortcut(Action::FitWidth);
        finish(&mut app);
        let at = app.scroller().0.center();
        point(&mut app, at);
        let mut gate = pinch::ScrollZoomGate::default();
        let mut sample = |app: &mut App, phase, momentum, command, y| {
            pinch::set_wheel_zoom_allowed(gate.allows_command_zoom(phase, momentum, command));
            scroll_touch::set_touch(scroll_touch::from_phases(phase, momentum));
            app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y },
            })]);
        };
        let before = zoom(&mut app);
        sample(&mut app, 1, 0, false, -30.);
        modifiers(&mut app, Modifiers::COMMAND);
        sample(&mut app, 4, 0, true, -24.);
        sample(&mut app, 0, 4, true, -24.);
        sample(&mut app, 0, 0, true, -24.);
        assert_eq!(zoom(&mut app), before, "{ext}");
        sample(&mut app, 1, 0, true, 0.);
        sample(&mut app, 4, 0, true, -24.);
        assert!(zoom(&mut app) < before, "{ext}");
    }
}

#[test]
fn first_secondary_press_opens_the_peer_menu() {
    for control in [false, true] {
        for other in [photo_app(1240.), svg_app(1240.), markdown_app(1240.)] {
            let doc = other.doc();
            let (_, mut app) = pair("peer", other);
            let at = peer(&mut app).center();
            if control {
                modifiers(&mut app, Modifiers::CTRL);
                toolbar_click(&mut app, at);
            } else {
                context_menus::right_click(&mut app, at);
            }
            finish(&mut app);
            assert_eq!(app.doc(), doc);
            assert!(label_bounds(&mut app, "View, Share and Print").is_some());
        }
    }
}

#[test]
fn first_hand_or_command_drag_moves_only_the_peer() {
    for hand in [false, true] {
        for ext in ["pdf", "png", "svg", "md"] {
            let mut other = tall_reader(ext);
            other.frame(TITLE_BAR, Size::new(1240., 760.), false);
            other.shortcut(Action::ActualSize);
            let (_, mut app) = pair("peer", other);
            let owner = app.doc();
            if hand {
                app.shortcut(Action::Pointer(true));
            } else {
                modifiers(&mut app, Modifiers::COMMAND);
            }
            finish(&mut app);
            let at = peer(&mut app).center();
            let offsets = |app: &mut App| {
                let mut out = [0.; 2];
                for (r, _, offset) in app
                    .scrollers()
                    .into_iter()
                    .filter(|(r, _, _)| r.height > 350. && r.width > 300.)
                {
                    out[usize::from(r.contains(at))] = offset.y;
                }
                out
            };
            point(&mut app, at);
            let before = offsets(&mut app);
            app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            point(&mut app, at - Vector::new(0., 48.));
            let after = offsets(&mut app);
            app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            assert_eq!(app.doc(), owner, "{ext} hand={hand}");
            assert_eq!(before[0], after[0]);
            assert!(
                (after[1] - before[1] - 48.).abs() < 1.,
                "{ext} {hand} {before:?} {after:?}"
            );
        }
    }
}

fn drag_up(app: &mut App, at: iced::Point) {
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for y in [24., 48.] {
        point(app, at - Vector::new(0., y));
    }
}

fn let_go(app: &mut App) {
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(app);
}

#[test]
fn hand_moves_a_marked_peer_photo_and_draws_nothing() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    let mut other = tall_reader("png");
    other.frame(TITLE_BAR, Size::new(1240., 760.), false);
    other.shortcut(Action::ActualSize);
    let photo = other.doc();
    other.send_image(I::ToggleMarkup);
    finish(&mut other);
    let pen = pdf_window::Message::Edit(EditMessage::SetTool(Tool::Draw));
    other.send_image(I::Markup(0, pen));
    let marks = |app: &mut App| {
        let (_, viewer, _) = app.prev.images_mut(photo).unwrap().agent_markup().unwrap();
        iced::futures::executor::block_on(viewer.unwrap().handle.markup(0))
            .unwrap()
            .unwrap()
            .annotations
            .len()
    };
    let at = other.scroller().0.center();
    point(&mut other, at);
    drag_up(&mut other, at);
    let_go(&mut other);
    assert_eq!(marks(&mut other), 1, "the Pen draws in front");

    let (_, mut app) = pair("marked", other);
    let owner = app.doc();
    let hand = P::ReadingShortcut(Action::Pointer(true));
    app.send(Message::Pdf(owner, hand));
    finish(&mut app);
    let tool = app.prev.images_mut(photo).unwrap().step_tool().tool;
    assert_eq!(tool, Tool::Draw);
    let pane = peer(&mut app);
    let offset = |app: &mut App| {
        let mut all = app.scrollers().into_iter();
        all.find(|(r, _, _)| *r == pane).unwrap().2.y
    };
    let before = offset(&mut app);
    point(&mut app, pane.center());
    let hover = reading_cursor(&mut app);
    drag_up(&mut app, pane.center());
    let moved = offset(&mut app) - before;
    let_go(&mut app);
    assert!((moved - 48.).abs() < 1., "the photo moved {moved}");
    assert_eq!(hover, mouse::Interaction::Grab);
    assert_eq!(app.doc(), owner);
    assert_eq!(marks(&mut app), 1);
}

#[test]
fn one_escape_closes_split_options_over_a_marked_photo() {
    let mut other = photo_app(1240.);
    let photo = other.doc();
    other.send_image(I::ToggleMarkup);
    finish(&mut other);
    let (_, mut app) = pair("options", other);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(photo)));
    finish(&mut app);
    app.send_image(I::Reading(Control::SplitOptions(true)));
    assert!(app.prev.menu_state().reading.split_options);
    app.shortcut(Action::Escape);
    assert!(!app.prev.menu_state().reading.split_options);
}

#[test]
fn no_thumb_leaves_the_edge_clickable() {
    for orientation in [Vertical, Horizontal] {
        let other = photo_app(1240.);
        let doc = other.doc();
        let (_, mut app) = pair("edge", other);
        if app.prev.menu_state().split_active != Some(orientation) {
            app.shortcut(Action::SplitOrientation(orientation));
            finish(&mut app);
        }
        let r = peer(&mut app);
        let mut at = r.center();
        if orientation == Vertical {
            at.x = if r.x < 100. {
                r.x + r.width - 7.
            } else {
                r.x + 7.
            };
        } else {
            at.y = if r.y < 150. {
                r.y + r.height - 7.
            } else {
                r.y + 7.
            };
        }
        toolbar_click(&mut app, at);
        finish(&mut app);
        assert_eq!(app.doc(), doc, "{orientation:?}");
    }
}

#[test]
fn exposed_background_divider_resizes_on_first_drag() {
    let (_, mut app) = pair("edge", photo_app(1240.));
    let [(first, _), _] = panes(&mut app);
    let at = iced::Point::new(first.x + first.width + 4., first.center_y());
    app.settle(vec![Event::Window(window::Event::Unfocused)]);
    point(&mut app, at);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    point(&mut app, at + Vector::new(65., 0.));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    assert!(panes(&mut app)[0].0.width > first.width + 55.);
}

#[test]
fn swapping_panes_never_moves_a_remembered_zoom_to_the_other_file() {
    let (_, mut app) = pair("swap", photo_app(1240.));
    let doc = app.doc();
    let at = panes(&mut app)[app.prev.menu_state().reading.pane as usize]
        .0
        .center();
    at_bar(&mut app, at);
    app.shortcut(Action::SwapSides);
    finish(&mut app);
    let before = app.viewer().layout.zoom;
    app.send(Message::Pdf(doc, P::ReadingShortcut(Action::ZoomOut)));
    assert!(app.viewer().layout.zoom < before);
}

#[test]
fn crossing_from_the_bar_arms_the_first_page_move() {
    if !in_own_process(
        module_path!(),
        "crossing_from_the_bar_arms_the_first_page_move",
    ) {
        return;
    }
    for mut app in [
        fixture(1240.),
        photo_app(1240.),
        svg_app(1240.),
        markdown_app(1240.),
    ] {
        let at = app.scroller().0.center();
        point(&mut app, iced::Point::new(at.x, 27.));
        assert!(!winit::platform::pinch::zooms());
        point(&mut app, at);
        assert_eq!(
            winit::platform::pinch::zooms(),
            app.prev.menu_state().markdown_width.is_none()
        );
    }
}

#[test]
fn blocked_peer_wheel_offers_only_a_deliberate_zoom_unlock() {
    if !in_own_process(
        module_path!(),
        "blocked_peer_wheel_offers_only_a_deliberate_zoom_unlock",
    ) {
        return;
    }
    for mut other in [
        photo_app(1240.),
        svg_app(1240.),
        markdown_app(1240.),
        fixture(1240.),
    ] {
        let doc = other.doc();
        other.shortcut(Action::Reading(Control::Zoom));
        other.shortcut(Action::Reading(Control::Vertical));
        let (_, mut app) = pair("locked", other);
        let owner = app.doc();
        let at = peer(&mut app).center();
        let before = sizes(&mut app);
        point(&mut app, at);
        assert!(
            winit::platform::pinch::zooms(),
            "a locked pinch must reach the notice"
        );
        modifiers(&mut app, Modifiers::COMMAND);
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0., y: 1. },
        });
        modifiers(&mut app, Modifiers::empty());
        assert_eq!(sizes(&mut app), before);
        let state = app.prev.menu_state();
        let side = state.reading.pane.other().name(state.split_active.unwrap());
        assert!(label_bounds(&mut app, &format!("{side} pane · Zoom is locked")).is_some());
        assert_eq!(app.doc(), owner);
        // The menu speaks for the page a zoom would reach.
        assert!(app.prev.menu_state().reading.locks.zoom);
        toolbar_click_label(&mut app, "Unlock Zoom");
        assert_eq!(app.doc(), owner);
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
        let locks = app.prev.menu_state().reading.locks;
        assert!(!locks.zoom && locks.vertical);
    }
}

#[test]
fn locked_reference_explains_a_blocked_shortcut() {
    for mut app in [
        photo_app(1240.),
        svg_app(1240.),
        fixture(1240.),
        markdown_app(1240.),
    ] {
        show_again(&mut app);
        finish(&mut app);
        app.shortcut(Action::Reading(Control::Zoom));
        let at = panes(&mut app)[1].0.center();
        point(&mut app, at);
        let before = sizes(&mut app);
        app.shortcut(Action::ZoomOut);
        assert_eq!(sizes(&mut app), before);
        assert!(app.prev.menu_state().reading.locks.zoom);
        assert!(label_bounds(&mut app, "Zoom is locked in both panes").is_some());
        toolbar_click_label(&mut app, "Unlock Zoom");
        assert!(!app.prev.menu_state().reading.locks.zoom);
    }
}

fn select_first(app: &mut App, doc: DocId) {
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    finish(app);
    let at = peer(app).center();
    at_bar(app, at);
}

#[test]
fn menu_and_fit_width_follow_the_zoom_destination_in_both_directions() {
    for locked in [true, false] {
        for mut other in [photo_app(1440.), svg_app(1440.)] {
            let doc = other.doc();
            if !locked {
                other.shortcut(Action::Reading(Control::Zoom));
            }
            let (_, mut app) = pair("menu", other);
            if locked {
                app.shortcut(Action::Reading(Control::Zoom));
            }
            select_first(&mut app, doc);
            let menu = app.prev.menu_state();
            assert_eq!(menu.reading.locks.zoom, locked);
            for name in [
                "zoom-out",
                "zoom-in",
                "actual-size",
                "zoom-to-fit",
                "fit-width",
            ] {
                assert!(menu.enabled_for(name), "{name}");
            }
            if !locked {
                app.shortcut(Action::ZoomOut);
            }
            let before = sizes(&mut app);
            app.shortcut(Action::FitWidth);
            finish(&mut app);
            assert_eq!(sizes(&mut app) == before, locked);
            assert_eq!(label_bounds(&mut app, "Unlock Zoom").is_some(), locked);
        }
    }
}

#[test]
fn markdown_at_its_limit_can_still_zoom_the_neighbor_with_the_bar() {
    for (step, label) in [(Action::ZoomOut, "−"), (Action::ZoomIn, "+")] {
        let mut other = markdown_app(1440.);
        let doc = other.doc();
        for _ in 0..12 {
            other.shortcut(step);
        }
        let (_, mut app) = pair("stepper", other);
        let pdf = app.doc();
        app.shortcut(Action::ZoomIn);
        select_first(&mut app, doc);
        let zoom = |a: &mut App| a.prev.pdf_mut(pdf).unwrap().viewer().unwrap().layout.zoom;
        let before = zoom(&mut app);
        let at = laid_out_labels(&mut app)
            .into_iter()
            .find(|(name, r)| name == label && r.y < 54.)
            .unwrap()
            .1
            .center();
        toolbar_click(&mut app, at);
        assert_eq!(app.doc(), doc);
        assert!((zoom(&mut app) - before) * if label == "+" { 1. } else { -1. } > 0.);
    }
}

#[test]
fn fit_toggle_tracks_the_secondary_view_on_each_press() {
    for paired in [false, true] {
        for other in [photo_app(1440.), svg_app(1440.)] {
            let doc = other.doc();
            let mut app = if paired {
                let (_, mut app) = pair("toggle", other);
                select_first(&mut app, doc);
                app
            } else {
                let (_, mut app) = twice("toggle", other);
                let at = panes(&mut app)[1].0.center();
                at_bar(&mut app, at);
                app
            };
            app.shortcut(Action::ZoomIn);
            finish(&mut app);
            for fit in [true, false, true] {
                let msg = (4..1440)
                    .step_by(8)
                    .find_map(|x| {
                        app.pointer = mouse::Cursor::Available(iced::Point::new(x as f32, 27.));
                        app.pass(&[
                            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                        ])
                        .into_iter()
                        .find(|m| matches!(m, Message::Image(_, I::ActualSize | I::FitToWindow)))
                    })
                    .unwrap();
                assert_eq!(
                    matches!(msg, Message::Image(_, I::FitToWindow)),
                    fit,
                    "paired={paired}"
                );
                app.send(msg);
                finish(&mut app);
                assert_eq!(app.doc(), doc);
            }
        }
    }
}

#[test]
fn display_choices_obey_the_other_pages_lock() {
    for pdf in [true, false] {
        for locked in [true, false] {
            let mut image = photo_app(1440.);
            let image_id = image.doc();
            if pdf == locked {
                image.shortcut(Action::Reading(Control::Zoom));
            }
            let (_, mut app) = pair("display", image);
            if pdf != locked {
                app.shortcut(Action::Reading(Control::Zoom));
            }
            let owner = if pdf { app.doc() } else { image_id };
            select_first(&mut app, owner);
            if !locked {
                for _ in 0..4 {
                    app.shortcut(Action::ZoomIn);
                }
                finish(&mut app);
            }
            toolbar_click(&mut app, iced::Point::new(1419., 27.));
            toolbar_click_label(&mut app, if pdf { "Page Layout" } else { "Image Display" });
            let at = label_bounds(&mut app, "Fit Width").unwrap().center();
            let before = sizes(&mut app);
            toolbar_click(&mut app, at);
            finish(&mut app);
            assert_eq!(
                (
                    sizes(&mut app) == before,
                    label_bounds(&mut app, "Unlock Zoom").is_some()
                ),
                (locked, locked),
                "pdf={pdf} locked={locked}"
            );
        }
    }
}

/// Lock Zoom goes where a zoom would go, and nowhere else.
#[test]
fn lock_zoom_locks_the_page_pointed_at() {
    for other in [photo_app(1240.), svg_app(1240.), markdown_app(1240.)] {
        let doc = other.doc();
        let (_, mut app) = pair("lock", other);
        let owner = app.doc();
        let at = peer(&mut app).center();
        point(&mut app, at);
        app.shortcut(Action::Reading(Control::Zoom));
        assert!(app.prev.menu_state().reading.locks.zoom);
        assert_eq!(app.doc(), owner);
        let before = sizes(&mut app);
        app.shortcut(Action::ZoomOut);
        assert_eq!(sizes(&mut app), before);
        let own = panes(&mut app)[app.prev.menu_state().reading.pane as usize]
            .0
            .center();
        point(&mut app, own);
        assert!(!app.prev.menu_state().reading.locks.zoom);
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
        assert!(app.prev.menu_state().reading.locks.zoom);
    }
}

/// Markdown's Full Width, in its own menu, means the page pointed at too.
#[test]
fn markdown_width_choices_go_to_the_page_pointed_at() {
    let other = markdown_app(1440.);
    let doc = other.doc();
    let (_, mut app) = pair("width", other);
    let pdf = app.doc();
    app.shortcut(Action::ZoomIn);
    app.shortcut(Action::ZoomIn);
    select_first(&mut app, doc);
    let zoom = |a: &mut App| a.prev.pdf_mut(pdf).unwrap().viewer().unwrap().layout.zoom;
    let full = |a: &mut App| a.prev.markdown_mut(doc).unwrap().reading_preferences().1;
    let before = (zoom(&mut app), full(&mut app));
    app.send(Message::Markdown(
        doc,
        prev::markdown::Message::ToggleFullWidth,
    ));
    finish(&mut app);
    assert!(zoom(&mut app) < before.0);
    assert_eq!(full(&mut app), before.1);
}

/// That a file was not saved must be read before that a zoom is locked.
#[test]
fn a_save_warning_is_never_hidden_by_the_zoom_notice() {
    let mut other = photo_app(1240.);
    other.shortcut(Action::Reading(Control::Zoom));
    let doc = other.doc();
    let (_, mut app) = pair("warning", other);
    let at = peer(&mut app).center();
    point(&mut app, at);
    app.shortcut(Action::ZoomOut);
    assert!(label_bounds(&mut app, "Unlock Zoom").is_some());
    let warning = "Couldn’t save edits.";
    for id in [app.doc(), doc] {
        app.prev.tab_mut(id).unwrap().notice = Some(warning.into());
        assert!(label_bounds(&mut app, warning).is_some(), "{id:?}");
        assert!(label_bounds(&mut app, "Unlock Zoom").is_none());
        app.prev.tab_mut(id).unwrap().notice = None;
    }
    assert!(label_bounds(&mut app, "Unlock Zoom").is_some());
}
