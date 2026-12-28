//! Finder drag-and-drop split targets, off-target cancellation, sidebar corner
//! coexistence, join cards, and Start drop ring.
use super::*;
use prev::dnd::{DragEvent, DragPayloadInfo};
use prev_store::settings::EdgeSplitDelay::{BriefHold, Instant as Immediate, Off};

/// This test's own window number. The process shares each number's drag state.
pub(super) fn finder_surface() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1_000_000);
    thread_local! {
        static OWN: usize = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    OWN.with(|own| *own)
}

pub(super) fn send(app: &mut App, event: DragEvent) {
    send_on(app, finder_surface(), event);
}

/// Delivers a one-file Finder drag event, then draws so the next native
/// callback sees the badge the view publishes.
pub(super) fn send_on(app: &mut App, surface: usize, event: DragEvent) {
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    if matches!(event, DragEvent::Entered { .. }) {
        prev::dnd::set_surface_drag(surface, info);
    }
    let task = app.prev.handle_surface_drag(event, surface, info);
    app.absorb(task);
    app.settle(vec![]);
    let theme = app.prev.theme.clone();
    app.probe(|probe| probe.draw(&theme, theme.palette().text));
}

pub(super) fn enter(app: &mut App, at: iced::Point) {
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(finder_surface());
    send(
        app,
        DragEvent::Entered {
            surface: finder_surface(),
            accepted: true,
            x: at.x.into(),
            y: at.y.into(),
        },
    );
}

pub(super) fn hover(app: &mut App, at: iced::Point) {
    send(
        app,
        DragEvent::Moved {
            surface: finder_surface(),
            x: at.x.into(),
            y: at.y.into(),
        },
    );
}

pub(super) fn drop_file(app: &mut App, at: iced::Point) {
    let path = app._dir.path().join("Incoming.pdf");
    numbered_packet(&path, &[(430, 610); 2]);
    drop_path(app, at, &path);
}

fn drop_path(app: &mut App, at: iced::Point, path: &std::path::Path) {
    send(
        app,
        DragEvent::Dropped {
            surface: finder_surface(),
            x: at.x.into(),
            y: at.y.into(),
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(path),
            action: prev::drag::Action::Copy,
        },
    );
    finish(app);
}

pub(super) fn within(inner: Rectangle, outer: Rectangle) -> bool {
    inner.x >= outer.x - 0.01
        && inner.y >= outer.y - 0.01
        && inner.x + inner.width <= outer.x + outer.width + 0.01
        && inner.y + inner.height <= outer.y + outer.height + 0.01
}

pub(super) fn prepare(app: &mut App, size: Size) -> Rectangle {
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(finder_surface());
    app.frame(TITLE_BAR, size, false);
    finish(app);
    draw_only(app, &reading_theme(false));
    app.window().split_area(false).expect("visible canvas")
}

#[test]
fn ui_invariant_four_edges_match_their_hits_and_blank_releases_cancel() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for mut app in [
        fixture(1120.),
        markdown_app(1120.),
        photo_app(1120.),
        svg_app(1120.),
    ] {
        let owner = app.doc();
        let pages = app
            .prev
            .pdf_mut(owner)
            .and_then(|pdf| pdf.viewer().map(|v| v.page_count()));
        for size in [Size::new(1120., 780.), Size::new(420., 320.)] {
            let area = prepare(&mut app, size);
            let (add, open) = pdf_window::drop_card_bounds(area);
            let open = if pages.is_some() {
                open
            } else {
                app.window().card_bounds()
            };
            let targets = app.window().split_targets(false).unwrap();
            let top = targets[2].bounds();
            let blank = iced::Point::new(area.center_x(), top.y + top.height + 2.);
            assert!(!open.contains(blank) && (pages.is_none() || !add.contains(blank)));
            let (centre, right, bottom) =
                (area.center(), area.x + area.width, area.y + area.height);
            let edge_pts = [
                (
                    iced::Point::new(area.x, centre.y),
                    iced::Point::new(area.x - 0.1, centre.y),
                ),
                (
                    iced::Point::new(right, centre.y),
                    iced::Point::new(right + 0.1, centre.y),
                ),
                (
                    iced::Point::new(centre.x, area.y),
                    iced::Point::new(centre.x, area.y - 0.1),
                ),
                (
                    iced::Point::new(centre.x, bottom),
                    iced::Point::new(centre.x, bottom + 0.1),
                ),
            ];
            for (i, edge) in targets.iter().enumerate() {
                let b = edge.bounds();
                assert!(
                    within(b, area) && within(edge.rest(), b) && b.intersection(&open).is_none()
                );
                assert!(pages.is_none() || b.intersection(&add).is_none());
                assert!(
                    targets[..i]
                        .iter()
                        .all(|o| b.intersection(&o.bounds()).is_none())
                );
                let win = app.window();
                assert_eq!(win.split_edge(b.center(), false), Some(*edge));
                assert_eq!(
                    win.split_edge(iced::Point::new(b.x + 0.1, b.y + 0.1), false),
                    Some(*edge)
                );
                assert_eq!(
                    win.split_edge(iced::Point::new(b.x - 0.1, b.center_y()), false),
                    None
                );
                assert_eq!(win.split_edge(edge_pts[i].0, false), Some(*edge));
                assert_eq!(win.split_edge(edge_pts[i].1, false), None);
            }
            for delay in [BriefHold, Immediate, Off] {
                app.prev.settings.edge_split_delay = delay;
                enter(&mut app, open.center());
                let geo = inspect_geometry(&mut app);
                assert!(
                    geo.texts
                        .iter()
                        .any(|(t, _)| t == "Open in New Tab" || t == "New Tab")
                );
                assert_eq!(app.prev.split_rails(app.id).is_some(), delay != Off);
                if size.width > 1000. {
                    for (edge, label) in targets.iter().zip([
                        "Split Left",
                        "Split Right",
                        "Split Top",
                        "Split Bottom",
                    ]) {
                        let bounds = geo.texts.iter().find(|(n, _)| n == label);
                        assert_eq!(bounds.is_some(), delay != Off);
                        if let Some((_, b)) = bounds {
                            assert!(edge.bounds().contains(b.center()));
                        }
                    }
                }
                let badge = |at| prev::dnd::surface_badge_at(finder_surface(), at);
                assert!(!badge(blank));
                hover(&mut app, blank);
                assert!(badge(open.center()));
                if pages.is_some() {
                    assert!(badge(add.center()));
                }
                for edge in targets {
                    assert_eq!(badge(edge.bounds().center()), delay == Immediate);
                }
                assert!(app.window().file_split.is_none());
                drop_file(&mut app, blank);
                assert!(
                    app.prev.windows.len() == 1
                        && app.window().tabs.len() == 1
                        && app.doc() == owner
                );
                assert!(
                    app.window().comparison_state.is_none()
                        && app.prev.split_rails(app.id).is_none()
                );
                assert_eq!(
                    app.prev
                        .pdf_mut(owner)
                        .and_then(|p| p.viewer().map(|v| v.page_count())),
                    pages
                );
            }
        }
    }
}

#[test]
fn ui_invariant_lock_ink_split_feedback_and_sidebar_corner_drops() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // 1. Lock parent and child share active ink.
    let mut app = fixture(1120.);
    app.prev.settings_path = Some(app._dir.path().join("locks.toml"));
    toolbar_click(&mut app, iced::Point::new(1099., 27.));
    toolbar_click_label(&mut app, "Reading Locks");
    let ink = |a: &mut App, label: &str| {
        let b = label_bounds(a, label).unwrap();
        let theme = a.prev.theme.clone();
        accent_pixels(a, &theme, iced::Point::new(b.x - 14., b.center_y()))
    };
    for (step, active) in [false, true, false].into_iter().enumerate() {
        for label in ["Reading Locks", "Lock Zoom"] {
            assert_eq!(ink(&mut app, label) > 20, active, "{label} active={active}");
        }
        if step < 2 {
            toolbar_click_label(&mut app, "Lock Zoom");
        }
    }

    // 2. BriefHold feedback holds spot names until EdgeWake promotes "Release to open here".
    let mut app = fixture(1120.);
    prepare(&mut app, Size::new(1120., 780.));
    let more = |a: &mut App| toolbar_click(a, iced::Point::new(1099., 27.));
    app.frame(TITLE_BAR, Size::new(1120., 1120.), false);
    more(&mut app);
    for label in ["Split View", "Side by Side", "Link Scrolling"] {
        toolbar_click_label(&mut app, label);
    }
    finish(&mut app);
    assert!(app.window().choosing().is_some() && label_bounds(&mut app, "Right speed").is_some());
    toolbar_click_label(&mut app, "Side by Side");
    dispatch_real_escape(&mut app);
    finish(&mut app);
    let area = prepare(&mut app, Size::new(1120., 780.));
    app.prev.settings.edge_split_delay = BriefHold;
    let start = Instant::now();
    paired::TEST_EDGE_TIME.set(Some(start));
    enter(&mut app, area.center());
    assert!(
        label_bounds(&mut app, "Open in New Tab").is_some()
            && label_bounds(&mut app, "Split Right").is_some()
    );
    let left = app.window().split_targets(false).unwrap()[0].bounds();
    hover(&mut app, left.center());
    assert!(
        ["Split Left", "Split Right", "Open in New Tab"]
            .iter()
            .all(|l| label_bounds(&mut app, l).is_some())
    );
    let generation = app.window().file_split.unwrap().generation;
    paired::TEST_EDGE_TIME.set(Some(start + BriefHold.duration().unwrap()));
    app.send(Message::EdgeWake(app.id, generation));
    assert!(label_bounds(&mut app, "Release to open here").is_some());
    assert!(
        ["Split Left", "Split Right", "Split Top", "Open in New Tab"]
            .iter()
            .all(|g| label_bounds(&mut app, g).is_none())
    );
    paired::TEST_EDGE_TIME.set(None);
    send(
        &mut app,
        DragEvent::Left {
            surface: finder_surface(),
        },
    );
    let area = prepare(&mut app, Size::new(420., 320.));
    enter(&mut app, iced::Point::new(area.center_x(), area.y + 43.));

    // 3. Pages corner & Split Left coexist cleanly, both with sidebar hidden and pinned open.
    let mut app = fixture(1120.);
    let area = prepare(&mut app, Size::new(1120., 780.));
    let pages = app.viewer().page_count();
    assert_eq!(app.pdf().sidebar(), None);
    app.prev.settings.edge_split_delay = Immediate;
    let rail = app.window().split_targets(false).unwrap()[0].bounds();
    enter(&mut app, iced::Point::new(20., rail.center_y()));
    assert!(app.prev.chosen_edge(app.id).is_some() && app.pdf().sidebar().is_none());
    let corner = iced::Point::new(20., area.y + 60.);
    assert!(corner.y < rail.y);
    hover(&mut app, corner);
    assert!(
        app.pdf().sidebar() == Some(pdf_window::Sidebar::Thumbnails)
            && app.pdf().sidebar_drop_gap().is_some()
    );
    draw_only(&mut app, &reading_theme(false));
    let shifted = app.window().document_area().unwrap();
    assert!(shifted.x > 100.);
    hover(&mut app, shifted.center());
    drop_file(&mut app, shifted.center());
    assert!(
        app.pdf().sidebar().is_none()
            && app.viewer().page_count() == pages
            && app.window().tabs.len() == 1
    );

    app.shortcut(Action::Thumbnails);
    for size in [Size::new(420., 320.), Size::new(900., 700.)] {
        let canvas = prepare(&mut app, size);
        assert!(canvas.x > 100.);
        let edges = app.window().split_targets(false).unwrap();
        let (add, open) = pdf_window::drop_card_bounds(canvas);
        assert!(edges.iter().all(|e| {
            let b = e.bounds();
            b.x >= canvas.x
                && b.y >= canvas.y
                && b.intersection(&add).is_none()
                && b.intersection(&open).is_none()
        }));
        enter(&mut app, edges[0].bounds().center());
        assert!(prev::dnd::surface_badge_at(
            finder_surface(),
            iced::Point::new(50., 200.)
        ));
        assert!(
            app.prev.chosen_edge(app.id).is_some()
                && app.pdf().sidebar_drop_gap().is_none()
                && app.prev.split_rails(app.id).is_some()
        );
        send(
            &mut app,
            DragEvent::Left {
                surface: finder_surface(),
            },
        );
        assert_eq!(app.pdf().sidebar(), Some(pdf_window::Sidebar::Thumbnails));
    }
}

#[test]
fn split_drop_keeps_the_valid_file_beside_an_unusable_address() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut app = markdown_app(1024.);
    prepare(&mut app, Size::new(1024., 700.));
    app.prev.settings.edge_split_delay = Immediate;
    let edge = app.window().split_targets(false).unwrap()[2]
        .bounds()
        .center();
    let owner = app.doc();
    let path = app._dir.path().join("Incoming.pdf");
    numbered_packet(&path, &[(430, 610)]);
    let mut data = b"file://unavailable/missing.pdf\r\n".to_vec();
    data.extend(prev::drag::uri_list(&path));
    enter(&mut app, edge);
    send(
        &mut app,
        DragEvent::Dropped {
            surface: finder_surface(),
            x: edge.x.into(),
            y: edge.y.into(),
            mime: prev::dnd::URI_LIST_MIME.into(),
            data,
            action: prev::drag::Action::Copy,
        },
    );
    finish(&mut app);
    let peer = app
        .window()
        .pair()
        .expect("split opened")
        .other(owner)
        .unwrap();
    assert_eq!(app.prev.tab_showing(&path), Some(peer));
}

#[test]
fn ui_invariant_finder_join_cards_edge_splits_and_off_target_guards() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // 1. Join card opens intended tab while blank cancels; top edge splits without stealing owner.
    for make in [
        (|| markdown_app(1024.)) as fn() -> App,
        || photo_app(1024.),
        || svg_app(1024.),
    ] {
        let mut app = make();
        let owner = app.doc();
        prepare(&mut app, Size::new(1024., 700.));
        let path = app._dir.path().join("More notes.md");
        std::fs::write(&path, "# More notes\n").unwrap();
        let card = app.window().card_bounds();
        let blank = iced::Point::new(card.x - 5., card.center_y());
        for pt in [blank, card.center()] {
            enter(&mut app, card.center());
            send(
                &mut app,
                DragEvent::Dropped {
                    surface: finder_surface(),
                    x: pt.x.into(),
                    y: pt.y.into(),
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&path),
                    action: prev::drag::Action::Copy,
                },
            );
            finish(&mut app);
            assert!(app.prev.windows.len() == 1 && app.window().tabs[0].id == owner);
            assert!(
                app.window().tabs.len() == if pt == blank { 1 } else { 2 }
                    && app.window().comparison_state.is_none()
            );
        }
        assert_eq!(app.prev.tab_showing(&path), Some(app.doc()));

        let mut split = make();
        let owner = split.doc();
        prepare(&mut split, Size::new(1024., 700.));
        split.prev.settings.edge_split_delay = Immediate;
        let edge = split.window().split_targets(false).unwrap()[2]
            .bounds()
            .center();
        enter(&mut split, edge);
        assert!(
            split.prev.chosen_edge(split.id).is_some()
                && label_bounds(&mut split, "Open in New Tab").is_none()
                && label_bounds(&mut split, "Release to open here").is_some()
        );
        drop_file(&mut split, edge);
        assert_eq!(split.doc(), owner);
        let peer = split.window().pair().unwrap().other(owner).unwrap();
        assert_eq!(
            split
                .prev
                .tab_showing(&split._dir.path().join("Incoming.pdf")),
            Some(peer)
        );
        assert_eq!(
            split.prev.menu_state().split_active,
            Some(settings::SplitOrientation::Horizontal)
        );
        assert_eq!(
            split.prev.menu_state().reading.pane,
            ui::reading::controls::Pane::Second
        );
    }

    // 2. The tab strip accepts files, even after crossing the PDF cards.
    // Settings still blocks the drop.
    for settings_open in [false, true] {
        let mut app = named_fixture(1120., "One.pdf");
        let b = paired_pdfs::add(&mut app, "Two.pdf", &[(540, 790); 5]);
        let area = prepare(&mut app, Size::new(1120., 700.));
        let open = pdf_window::drop_card_bounds(area).1.center();
        let strip = app.window().strip.bounds.get().unwrap().center();
        let snaps = ["One.pdf", "Two.pdf"].map(|n| {
            let p = app._dir.path().join(n);
            let d = std::fs::read(&p).unwrap();
            (p, d)
        });
        enter(&mut app, strip);
        dispatch_real_escape(&mut app);
        drop_file(&mut app, strip);
        assert_eq!((app.window().tabs.len(), app.doc()), (2, b));

        enter(&mut app, open);
        assert!(app.pdf().has_canvas_drop_overlay());
        app.prev.windows.get_mut(&app.id).unwrap().settings_open = settings_open;
        let at = if settings_open { open } else { strip };
        hover(&mut app, at);
        assert_eq!(
            prev::dnd::surface_takes_drop(finder_surface()),
            !settings_open
        );
        assert_eq!(
            prev::dnd::surface_badge_at(finder_surface(), at),
            !settings_open
        );
        drop_file(&mut app, at);
        assert_eq!(app.prev.windows.len(), 1);
        if settings_open {
            assert_eq!((app.window().tabs.len(), app.doc()), (2, b));
        } else {
            assert_eq!(app.window().tabs.len(), 3);
            assert!(app.pdf().path().ends_with("Incoming.pdf"));
            assert_eq!(app.viewer().page_count(), 2);
        }
        let behind = app.prev.pdf_mut(b).unwrap();
        assert!(!behind.has_canvas_drop_overlay());
        assert_eq!(behind.viewer().unwrap().page_count(), 5);
        assert!(!behind.viewer().unwrap().page_change_pending());
        assert!(
            snaps
                .iter()
                .all(|(p, before)| &std::fs::read(p).unwrap() == before)
        );
    }

    // 3. Missing a visible card cancels. A fallback without a card opens a tab.
    for (mut app, markup) in [(photo_app(1024.), true), (svg_app(1024.), false)] {
        let owner = app.doc();
        if markup {
            app.send_image(I::ToggleMarkup);
            finish(&mut app);
        }
        draw_only(&mut app, &reading_theme(false));
        let card = app.window().card_bounds();
        let blank = iced::Point::new(card.x - 20., card.center_y());
        assert!(
            !markup
                || app
                    .prev
                    .images_mut(owner)
                    .unwrap()
                    .drop_on_markup(blank.x, blank.y, false)
        );
        enter(&mut app, card.center());
        assert!(label_bounds(&mut app, "Open in New Tab").is_some());
        hover(&mut app, blank);
        drop_file(&mut app, blank);
        assert!(app.doc() == owner && app.prev.windows.len() == 1 && app.window().tabs.len() == 1);
        let path = app._dir.path().join("Incoming.pdf");
        assert!(app.prev.tab_showing(&path).is_none());
        enter(&mut app, card.center());
        drop_file(&mut app, card.center());
        assert!(app.prev.tab_showing(&path).is_some());
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(owner)));
        finish(&mut app);
        let fallback = app._dir.path().join("Fallback.pdf");
        numbered_packet(&fallback, &[(430, 610)]);
        app.deliver(vec![Message::DropDecodedTargeted(
            owner,
            app.prev.drop_place(owner, blank.x, blank.y),
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![fallback.clone()]),
            false,
            pdf_window::DropTarget::Default,
        )]);
        finish(&mut app);
        assert_eq!(app.prev.tab_showing(&fallback), Some(app.doc()));
        assert_eq!(app.window().tabs.len(), 3);
        assert!(app.prev.images_mut(owner).is_some());
    }

    // 4. BriefHold waits for preview wake before dropping into split.
    let mut hold = fixture(1120.);
    prepare(&mut hold, Size::new(1120., 700.));
    let at = hold.window().split_targets(false).unwrap()[1]
        .bounds()
        .center();
    hold.prev.settings.edge_split_delay = BriefHold;
    let start = Instant::now();
    paired::TEST_EDGE_TIME.set(Some(start));
    enter(&mut hold, at);
    paired::TEST_EDGE_TIME.set(Some(start + BriefHold.duration().unwrap()));
    assert!(hold.prev.chosen_edge(hold.id).is_none());
    drop_file(&mut hold, at);
    paired::TEST_EDGE_TIME.set(None);
    assert!(hold.window().comparison_state.is_none() && hold.window().tabs.len() == 1);

    // 5. Start requires dropping inside the drop ring.
    let mut start_w = start_app(960., false);
    let center = iced::Rectangle::new(iced::Point::ORIGIN, start_w.size).center();
    let path = start_w._dir.path().join("Start.pdf");
    numbered_packet(&path, &[(540, 790)]);
    for at in [
        iced::Point::new(480., 20.),
        iced::Point::new(5., 300.),
        center,
    ] {
        enter(&mut start_w, center);
        hover(&mut start_w, at);
        let task = start_w.prev.handle_surface_drag(
            DragEvent::Dropped {
                surface: finder_surface(),
                x: at.x.into(),
                y: at.y.into(),
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&path),
                action: prev::drag::Action::Copy,
            },
            finder_surface(),
            DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
        if at == center {
            let mut driver = crate::app::save_tests::Driver::new();
            driver.prev = start_w.prev;
            driver.add(task);
            assert!(driver.run_until(Duration::from_secs(10), |d| {
                d.prev.tab_showing(&path).is_some_and(|doc| {
                    d.prev.locate(doc).is_some_and(|(id, _)| {
                        d.pdf(id).is_some_and(|pdf| {
                            pdf.viewer().is_some()
                                && prev_store::paths::canonical(pdf.path())
                                    == prev_store::paths::canonical(&path)
                        })
                    })
                })
            }));
            return;
        }
        assert!(iced_runtime::task::into_stream(task).is_none());
    }
}

#[test]
fn ui_invariant_wave_b_finder_drop_and_edge_drag_settings() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let prep = |app: &mut App, size: Size, dark: bool| {
        app.prev.theme = cove_theme(dark);
        app.pointer = mouse::Cursor::Unavailable;
        app.frame(TITLE_BAR, size, false);
        finish(app);
    };
    let drag_over = |app: &mut App, point: Option<iced::Point>| {
        let doc = app.doc();
        let _ = app.prev.pdf_mut(doc).unwrap().drag_over_with_info(
            point.map(|p| (p.x, p.y)),
            DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
        app.settle(vec![]);
    };
    for dark in [false, true] {
        // Finder drop cards highlight individually and clear on leave.
        let mut app = fixture(1120.);
        let theme = cove_theme(dark);
        prep(&mut app, Size::new(1120., 760.), dark);
        let _ = premium_a::image_of(&mut app, &theme);
        let blank = iced::Point::new(560., 185.);
        drag_over(&mut app, Some(blank));
        let _ = premium_a::image_of(&mut app, &theme);
        let cards = ["Add to This PDF", "Open in New Tab"].map(|s| {
            label_bounds(&mut app, s)
                .unwrap_or_else(|| panic!("missing {s}"))
                .center()
        });
        assert!(cards[0].x < cards[1].x);
        let lit = if dark { [53, 41, 39] } else { [253, 243, 240] };
        let idle = if dark { [43, 45, 49] } else { [255, 255, 255] };
        for (state, point, selected) in [
            ("add", cards[0], Some(0)),
            ("off-add", blank, None),
            ("open", cards[1], Some(1)),
            ("neither", blank, None),
        ] {
            drag_over(&mut app, Some(point));
            let img = premium_a::image_of(&mut app, &theme);
            for (index, card) in cards.iter().enumerate() {
                let expected = if selected == Some(index) { lit } else { idle };
                for dx in [-93., 93.] {
                    let p = img
                        .get_pixel(((card.x + dx) * 2.) as u32, (card.y * 2.) as u32)
                        .0;
                    assert_eq!(
                        &p[..3],
                        &expected,
                        "{state}, dark {dark}, card {index} at {card:?}"
                    );
                }
            }
        }
        drag_over(&mut app, None);
        assert!(!app.pdf().has_canvas_drop_overlay());
        for name in ["Add to This PDF", "Open in New Tab"] {
            assert!(
                label_bounds(&mut app, name).is_none(),
                "card survived DragEvent::Left"
            );
        }

        // Edge-Drag Split settings row layout and state updates.
        let mut app = fixture(1080.);
        app.prev.settings_path = Some(app._dir.path().join("edge-drag.toml"));
        app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
        app.prev.settings_tab = settings_view::SettingsTab::General;
        prep(&mut app, Size::new(1080., 850.), dark);
        let header = label_bounds(&mut app, "Edge-Drag Split").unwrap();
        let buttons = ["Brief Hold", "Instant", "Off"].map(|s| label_bounds(&mut app, s).unwrap());
        assert!(buttons[0].y > header.y && buttons[2].y + buttons[2].height < app.size.height);
        for pair in buttons.windows(2) {
            assert!(
                pair[0].x + pair[0].width < pair[1].x
                    && (pair[0].center_y() - pair[1].center_y()).abs() < 1.
            );
        }
        assert_eq!(app.prev.settings.edge_split_delay, BriefHold);
        for (label, state) in [
            ("Brief Hold", BriefHold),
            ("Instant", Immediate),
            ("Off", Off),
        ] {
            toolbar_click_label(&mut app, label);
            finish(&mut app);
            assert_eq!(app.prev.settings.edge_split_delay, state);
            app.pointer = mouse::Cursor::Unavailable;
            app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        }
    }
}

#[test]
fn finder_plural_card_and_strip_open_each_file_in_drop_order() {
    load_ui_fonts();
    let mut app = named_fixture(1120., "One.pdf");
    let owner = paired_pdfs::add(&mut app, "Two.pdf", &[(540, 790); 5]);
    let area = prepare(&mut app, Size::new(1120., 700.));
    let open = pdf_window::drop_card_bounds(area).1.center();
    let strip = app.window().strip.bounds.get().unwrap().center();
    let files = ["First.png", "Notes.md", "Last.png"].map(|name| app._dir.path().join(name));
    for path in [&files[0], &files[2]] {
        ImageFixture::rgba(path, 32, 24, [200, 30, 30, 255]);
    }
    std::fs::write(&files[1], "# Lab").unwrap();
    let info = DragPayloadInfo {
        file_count: files.len(),
        is_single_image: false,
    };
    prev::dnd::set_surface_drag(finder_surface(), info);
    let task = app.prev.handle_surface_drag(
        DragEvent::Entered {
            surface: finder_surface(),
            accepted: true,
            x: open.x.into(),
            y: open.y.into(),
        },
        finder_surface(),
        info,
    );
    app.absorb(task);
    app.settle(vec![]);
    assert!(label_bounds(&mut app, "Open in New Tabs").is_some());
    assert!(prev::dnd::surface_badge_at(finder_surface(), strip));
    let task = app.prev.handle_surface_drag(
        DragEvent::Dropped {
            surface: finder_surface(),
            x: strip.x.into(),
            y: strip.y.into(),
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: files.iter().flat_map(|p| prev::drag::uri_list(p)).collect(),
            action: prev::drag::Action::Copy,
        },
        finder_surface(),
        info,
    );
    app.absorb(task);
    finish(&mut app);
    assert_eq!(app.prev.windows.len(), 1);
    assert_eq!(app.window().tabs.len(), 5);
    for (tab, file) in app.window().tabs[2..].iter().zip(&files) {
        assert_eq!(app.prev.tab_showing(file), Some(tab.id));
    }
    assert_eq!(
        app.prev
            .pdf_mut(owner)
            .unwrap()
            .viewer()
            .unwrap()
            .page_count(),
        5
    );
}

#[test]
fn ui_invariant_finder_pdf_opens_in_the_markdown_card_window() {
    let mut app = markdown_app(900.);
    let notes = app.doc();
    let origin = iced::Point::new(940., 140.);
    app.deliver(vec![
        Message::Moved(app.id, Some(origin)),
        Message::ScaleFactor(app.id, 2.),
    ]);
    prepare(&mut app, Size::new(900., 700.));
    // Finder reports window-local points, even on the 2x display.
    let local = |x, y| iced::Point::new(x - origin.x, y - origin.y);
    let blank = local(1150., 320.);
    let card = local(1390., 470.);
    enter(&mut app, blank);
    assert!(!prev::dnd::surface_badge_at(finder_surface(), blank));
    assert!(prev::dnd::surface_badge_at(finder_surface(), card));
    hover(&mut app, card);
    assert!(prev::dnd::surface_takes_drop(finder_surface()));
    drop_file(&mut app, card);
    assert_eq!(app.prev.windows.len(), 1);
    assert_eq!(app.window().tabs.len(), 2);
    assert_eq!(app.window().tabs[0].id, notes);
    assert!(app.pdf().path().ends_with("Incoming.pdf"));
    assert_eq!(app.viewer().page_count(), 2);

    // Open Markdown explicitly in a separate window. An
    // explicit drop on its Open card must not follow that other window.
    let other = app._dir.path().join("Other.md");
    std::fs::write(&other, "# Separate notes").unwrap();
    let task = app.prev.open_from(
        vec![other.clone()],
        prev::app::tab_open::OpenFrom::NewWindow,
    );
    app.absorb(task);
    finish(&mut app);
    assert_eq!(app.prev.windows.len(), 2);
    let owner = app.prev.tab_showing(&other).unwrap();
    let pdf = app.doc();
    draw_only(&mut app, &reading_theme(false));
    let open = pdf_window::drop_card_bounds(app.pdf().drop_area())
        .1
        .center();
    enter(&mut app, open);
    drop_path(&mut app, open, &other);
    assert_eq!(app.prev.windows.len(), 2);
    assert_eq!(app.window().tabs.len(), 3);
    assert_eq!(app.window().tabs[1].id, pdf);
    assert_ne!(app.doc(), owner);
    let active = app.doc();
    assert_eq!(app.prev.markdown_mut(active).unwrap().path(), other);
}

#[test]
fn start_card_and_row_drag_to_tabs_split_and_pdf_cards() {
    use prev_store::settings::StartView;
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for (i, destination) in ["strip", "split", "open", "add"].into_iter().enumerate() {
        let mut start = start_app(960., false);
        let file = start._dir.path().join("Homework.pdf");
        numbered_packet(&file, &[(430, 610); 2]);
        start.recent(std::slice::from_ref(&file));
        let view = if i % 2 == 0 {
            StartView::Grid
        } else {
            StartView::List
        };
        start.send(Message::StartView(start.id, view));
        start.settle(vec![]);
        let at = label_bounds(&mut start, "Homework.pdf").unwrap().center();
        start.pointer = mouse::Cursor::Available(at);
        start.mouse(mouse::Event::CursorMoved { position: at });
        start.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let mut move_by = |dx| {
            let position = iced::Point::new(at.x + dx, at.y);
            start.pointer = mouse::Cursor::Available(position);
            start.mouse(mouse::Event::CursorMoved { position })
        };
        assert!(
            !move_by(2.)
                .iter()
                .any(|m| matches!(m, Message::StartDrag(..)))
        );
        let (mime, data) = move_by(12.)
            .into_iter()
            .find_map(|m| match m {
                Message::StartDrag(_, mut payload) => payload.pop(),
                _ => None,
            })
            .expect("a file drag");
        assert!(
            !start
                .mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                .iter()
                .any(|m| matches!(m, Message::StartOpen(..) | Message::StartPick(..)))
        );
        // AppKit can consume the original release. A later release over
        // the card must not complete that old click either.
        assert!(
            !start
                .pass(&[Event::Mouse(mouse::Event::ButtonReleased(
                    mouse::Button::Left
                ))])
                .iter()
                .any(|m| matches!(m, Message::StartOpen(..) | Message::StartPick(..)))
        );
        let mut app = fixture(1120.);
        if destination == "strip" {
            paired_pdfs::add(&mut app, "Two.pdf", &[(540, 790); 5]);
        }
        let area = prepare(&mut app, Size::new(1120., 780.));
        app.prev.settings.edge_split_delay = Immediate;
        let (add, open) = pdf_window::drop_card_bounds(area);
        let owner = app.doc();
        let pages = app.viewer().page_count();
        let to = match destination {
            "strip" => app.window().strip.bounds.get().unwrap().center(),
            "split" => app.window().split_targets(false).unwrap()[1]
                .bounds()
                .center(),
            "open" => open.center(),
            _ => add.center(),
        };
        enter(&mut app, to);
        if matches!(destination, "open" | "add") {
            for label in ["Add to This PDF", "Open in New Tab"] {
                assert!(label_bounds(&mut app, label).is_some(), "{label}");
            }
        }
        send(
            &mut app,
            DragEvent::Dropped {
                surface: finder_surface(),
                x: to.x.into(),
                y: to.y.into(),
                mime,
                data,
                action: prev::drag::Action::Copy,
            },
        );
        finish(&mut app);
        match destination {
            "add" => assert_eq!(app.viewer().page_count(), pages + 2),
            "split" => assert_eq!(
                app.prev.tab_showing(&file),
                Some(app.window().pair().unwrap().other(owner).unwrap())
            ),
            _ => assert_eq!(app.prev.tab_showing(&file), Some(app.doc())),
        }
    }
}
