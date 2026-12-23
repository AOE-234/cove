use super::*;
use iced::{Point, Rectangle, Vector};
use prev_test_kit::drop_window::*;
use std::time::Duration;

const ONE_FILE_DRAG: prev::dnd::DragPayloadInfo = prev::dnd::DragPayloadInfo {
    file_count: 1,
    is_single_image: false,
};

fn send_surface_drag(s: &mut Setup, surface: usize, event: prev::dnd::DragEvent) {
    let task = s
        .driver
        .prev
        .handle_surface_drag(event, surface, ONE_FILE_DRAG);
    s.driver.add(task);
}

fn clear_drop_globals() {
    paired::TEST_EDGE_TIME.set(None);
    TEST_POINTER.set(None);
    TEST_BUTTON.set(false);
}

#[test]
fn ui_invariant_split_edge_every_source_obeys_the_same_deadline_and_slot() {
    use prev::dnd::DragEvent;
    use settings::EdgeSplitDelay::{BriefHold, Instant, Off};

    let mut rng = crate::random::Rng::new(0x0002_5426_3382);
    let tick = Duration::from_nanos(1);
    let hold = BriefHold.duration().unwrap();
    assert_eq!(hold, Duration::from_millis(380));
    for source in ["File Explorer", "tab", "window"] {
        for (orientation, first) in EVERY_EDGE {
            let elapsed = Duration::from_millis(rng.usize(760) as u64);
            for (delay, elapsed, ready) in [
                (BriefHold, elapsed, elapsed >= hold),
                (BriefHold, hold - tick, false),
                (BriefHold, hold + tick, true),
                (Instant, Duration::ZERO, true),
                (Off, hold + Duration::from_secs(1), false),
            ] {
                let mut s = setup("Companion.pdf", None);
                let mut id = s.target;
                let carried = s.source_doc;
                let area = s.canvas;
                let mut at = edge_point(area, orientation, first);
                let shift = rng.usize(31) as f32 - 15.;
                if (at.x - area.center_x()).abs() < 1. {
                    at.x += shift;
                } else {
                    at.y += shift;
                }
                let surface = 23001;
                let (x, y) = (f64::from(at.x), f64::from(at.y));
                let start = std::time::Instant::now();
                paired::TEST_EDGE_TIME.set(Some(start));
                s.driver.prev.settings.edge_split_delay = delay;
                match source {
                    "File Explorer" => {
                        s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
                        send_surface_drag(
                            &mut s,
                            surface,
                            DragEvent::Entered {
                                accepted: true,
                                surface,
                                x,
                                y,
                            },
                        );
                    }
                    "tab" => {
                        second_tab(&mut s);
                        id = s.source;
                        s.driver.prev.windows[&id]
                            .strip
                            .bounds
                            .set(Some(Rectangle::new(
                                Point::new(0., 54.),
                                Size::new(area.width, 36.),
                            )));
                        s.driver.pdf(id).unwrap().lay_out_canvas(area);
                        let task = s.driver.prev.carry_tab(id, carried, Some(at), Vector::ZERO);
                        s.driver.add(task);
                    }
                    _ => s.move_on(s.on_target(at)),
                }
                let owner = s.driver.prev.active(id).unwrap();
                let tabs = s.driver.prev.windows[&id].tabs.len();
                paired::TEST_EDGE_TIME.set(Some(start + elapsed));
                if delay == Off {
                    assert!(s.driver.prev.windows[&id].file_split.is_none());
                    assert!(!matches!(
                        s.driver.prev.window_drop.as_ref().and_then(|d| d.over),
                        Some(window_drop::Over::Edge(..))
                    ));
                } else if source == "window" {
                    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
                    s.driver.send(Message::WindowDropTick(serial));
                } else {
                    let token = s.driver.prev.windows[&id]
                        .file_split
                        .expect("edge hold")
                        .generation;
                    s.driver.send(Message::EdgeWake(id, token.wrapping_sub(1)));
                    assert_eq!(s.driver.prev.chosen_edge(id).is_some(), delay == Instant);
                    s.driver.send(Message::EdgeWake(id, token));
                }
                assert_eq!(
                    s.driver.prev.chosen_edge(id).is_some(),
                    ready,
                    "{source} {at:?} {elapsed:?}"
                );
                match source {
                    "File Explorer" => {
                        let incoming = student(
                            s.target_path.parent().unwrap(),
                            &s.source_path,
                            "Incoming.pdf",
                        );
                        send_surface_drag(
                            &mut s,
                            surface,
                            DragEvent::Dropped {
                                surface,
                                x,
                                y,
                                mime: prev::dnd::URI_LIST_MIME.into(),
                                data: prev::drag::uri_list(&incoming),
                                action: prev::drag::Action::Copy,
                            },
                        );
                    }
                    "tab" => {
                        let task =
                            s.driver
                                .prev
                                .drag_tab_out(id, carried, Point::new(60., 72.), at);
                        s.driver.add(task);
                    }
                    _ => s.let_go(),
                }
                clear_drop_globals();
                assert!(s.driver.prev.chosen_edge(id).is_none());
                if delay == Off {
                    // Usual open/tear-off actions still work, only the
                    // edge target and split action are disabled.
                    assert!(
                        s.driver
                            .prev
                            .windows
                            .values()
                            .all(|w| w.comparison_state.is_none())
                    );
                    assert_eq!(s.pages(id), 1);
                    continue;
                }
                if ready {
                    assert!(
                        s.driver
                            .run_until(LIMIT, |d| d.prev.windows[&id].comparison(id).is_some()),
                        "{source} {at:?}"
                    );
                    let split = s.driver.prev.windows[&id].comparison(id).unwrap();
                    assert_eq!(split.orientation, orientation);
                    assert_eq!(split.left_active, !first);
                } else {
                    let win = &s.driver.prev.windows[&id];
                    assert!(win.comparison_state.is_none());
                    assert_eq!(win.tabs.len(), tabs);
                    assert_eq!(s.pages(id), 1);
                    assert_eq!(s.driver.prev.locate(carried).unwrap().0, s.source);
                }
                assert_eq!(s.driver.prev.active(id), Some(owner));
            }
        }
    }
}

#[test]
fn ui_invariant_leaving_the_edge_cards_and_vacancy_clears_the_target() {
    use prev::dnd::DragEvent;
    let mut s = setup("Dropped.pdf", None);
    let id = s.target;
    let surface = 23710;
    s.driver.prev.windows.get_mut(&id).unwrap().surface = Some(surface);
    s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let edge = f64::from(s.canvas.width - 12.);
    send_surface_drag(
        &mut s,
        surface,
        DragEvent::Entered {
            surface,
            accepted: true,
            x: edge,
            y: 333.,
        },
    );
    let generation = s.driver.prev.windows[&id].file_split.unwrap().generation;
    assert!(s.driver.prev.chosen_edge(id).is_some());
    let (add, open) = pdf_window::drop_card_bounds(s.canvas);
    for card in [add, open] {
        send_surface_drag(
            &mut s,
            surface,
            DragEvent::Moved {
                surface,
                x: card.center_x().into(),
                y: card.center_y().into(),
            },
        );
        s.driver.send(Message::EdgeWake(id, generation));
        assert!(s.driver.prev.chosen_edge(id).is_none());
        assert!(s.cards_up());
        send_surface_drag(&mut s, surface, DragEvent::Left { surface });
        let win = &s.driver.prev.windows[&id];
        assert!(!win.drag_hover && !win.drag_accepted && win.file_split.is_none());
        assert!(!s.cards_up());
        assert!(s.driver.pdf(id).unwrap().sidebar_drop_gap().is_none());
        send_surface_drag(
            &mut s,
            surface,
            DragEvent::Entered {
                surface,
                accepted: true,
                x: edge,
                y: 333.,
            },
        );
    }
    send_surface_drag(&mut s, surface, DragEvent::Left { surface });
    s.driver
        .send_pdf(s.target_doc, pdf_window::Message::ToggleSplitView);
    let vacancy = Rectangle {
        x: s.canvas.width / 2. + 4.,
        width: s.canvas.width / 2. - 4.,
        ..s.canvas
    };
    s.driver.prev.windows[&id].companion_bounds.set(vacancy);
    send_surface_drag(
        &mut s,
        surface,
        DragEvent::Entered {
            surface,
            accepted: true,
            x: vacancy.center_x().into(),
            y: vacancy.center_y().into(),
        },
    );
    assert!(s.driver.prev.windows[&id].choosing().unwrap().hovering);
    send_surface_drag(&mut s, surface, DragEvent::Left { surface });
    assert!(!s.driver.prev.windows[&id].choosing().unwrap().hovering);
    assert!(s.driver.prev.windows[&id].strip.incoming().is_none());
}

#[test]
fn ui_invariant_a_quick_trip_off_the_edge_restarts_the_hold() {
    let mut s = setup("Side.pdf", None);
    let edge = s.on_target(Point::new(s.canvas.width - 14., 340.));
    let now = std::time::Instant::now();
    paired::TEST_EDGE_TIME.set(Some(now));
    s.move_to(edge);
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(379)));
    s.move_to(s.card(true));
    s.move_to(edge);
    let serial = s.driver.prev.window_drop.as_ref().unwrap().serial;
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(381)));
    s.driver.send(Message::WindowDropTick(serial));
    assert!(s.driver.prev.chosen_edge(s.target).is_none());
    paired::TEST_EDGE_TIME.set(Some(now + Duration::from_millis(759)));
    s.driver.send(Message::WindowDropTick(serial));
    assert!(s.driver.prev.chosen_edge(s.target).is_some());
    s.move_to(s.card(false));
    assert!(s.driver.prev.chosen_edge(s.target).is_none());
    assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
    paired::TEST_EDGE_TIME.set(None);
    s.let_go();
    clear_drop_globals();
    assert!(s.driver.prev.windows[&s.target].comparison_state.is_none());
}

#[test]
fn ui_invariant_torn_tab_and_window_cancel_off_a_previously_settled_card() {
    for tab in [true, false] {
        let mut s = setup("Do not move.pdf", None);
        let doc = s.source_doc;
        if tab {
            second_tab(&mut s);
        }
        let home = s.home;
        let local = |p: Point| p - Vector::new(home.x, home.y);
        let card = s.card(false);
        let blank = s.on_target(s.canvas.center());
        if tab {
            let task = s
                .driver
                .prev
                .carry_tab(s.source, doc, Some(local(card)), Vector::ZERO);
            s.driver.add(task);
            TEST_POINTER.set(Some(card));
            TEST_BUTTON.set(true);
            next_drag_frame(&mut s.driver);
        } else {
            s.move_on(card);
        }
        s.settle();
        assert!(s.driver.prev.window_drop.as_ref().unwrap().chosen);
        if tab {
            TEST_POINTER.set(Some(blank));
            let task = s
                .driver
                .prev
                .carry_tab(s.source, doc, Some(local(blank)), Vector::ZERO);
            s.driver.add(task);
            assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
            let task =
                s.driver
                    .prev
                    .drag_tab_out(s.source, doc, Point::new(60., 72.), local(blank));
            s.driver.add(task);
        } else {
            s.move_on(blank);
            assert!(!s.driver.prev.window_drop.as_ref().unwrap().chosen);
            s.let_go();
        }
        assert_eq!(s.driver.prev.windows.len(), 2);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
        assert!(s.driver.prev.windows[&s.target].comparison_state.is_none());
        assert_eq!(s.pages(s.target), 1);
        clear_drop_globals();
    }
}

#[test]
fn ui_invariant_off_target_torn_tab_on_another_title_bar_stays_home() {
    for single in [false, true] {
        let mut s = setup("Stay here.pdf", None);
        if !single {
            second_tab(&mut s);
        }
        let doc = s.source_doc;
        let origin = Vector::new(s.home.x, s.home.y);
        let title = s.on_target(Point::new(500., 22.)) - origin;
        for at in [s.card(false) - origin, title] {
            let task = s
                .driver
                .prev
                .carry_tab(s.source, doc, Some(at), Vector::ZERO);
            s.driver.add(task);
            if at != title {
                s.settle();
                assert!(s.cards_up());
            }
        }
        assert!(s.driver.prev.window_drop.as_ref().unwrap().over.is_none());
        let task = s
            .driver
            .prev
            .drag_tab_out(s.source, doc, Point::new(60., 72.), title);
        assert_eq!(s.driver.prev.windows.len(), 2);
        assert_eq!(s.driver.prev.locate(doc).unwrap().0, s.source);
        if let Some(mut actions) = iced_runtime::task::into_stream(task) {
            use iced::futures::{FutureExt, StreamExt};
            while let Some(Some(action)) = actions.next().now_or_never() {
                assert!(!matches!(
                    action,
                    iced_runtime::Action::Window(iced_runtime::window::Action::Move(..))
                ));
            }
        }
        assert!(!s.cards_up());
    }
}

#[test]
fn ui_invariant_off_target_window_needs_a_fresh_pointer_on_release() {
    for release in [None, Some(Point::new(500., 122.))] {
        let mut s = setup("Stay separate.pdf", None);
        s.move_on(s.card(false));
        s.settle();
        TEST_POINTER.set(release);
        s.let_go();
        clear_drop_globals();
        assert_eq!(s.driver.prev.locate(s.source_doc).unwrap().0, s.source);
        assert_eq!(s.driver.prev.windows[&s.target].tabs.len(), 1);
        assert!(!s.cards_up());
    }
}
