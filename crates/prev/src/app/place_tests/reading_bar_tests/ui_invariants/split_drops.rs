//! Finder events, hit testing and offscreen frames use the same window.
use super::*;
use prev::dnd::{DragEvent, DragPayloadInfo};
use prev_store::settings::EdgeSplitDelay::{BriefHold, Instant as Immediate, Off};

pub(super) const SURFACE: usize = 26263;

pub(super) fn send(app: &mut App, event: DragEvent) {
    let info = DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let task = app.prev.handle_surface_drag(event, SURFACE, info);
    app.absorb(task);
    app.settle(vec![]);
}

pub(super) fn enter(app: &mut App, at: iced::Point) {
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
    send(
        app,
        DragEvent::Entered {
            surface: SURFACE,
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
            surface: SURFACE,
            x: at.x.into(),
            y: at.y.into(),
        },
    );
}

pub(super) fn drop_file(app: &mut App, at: iced::Point) {
    let path = app._dir.path().join("Incoming.pdf");
    numbered_packet(&path, &[(430, 610); 2]);
    send(
        app,
        DragEvent::Dropped {
            surface: SURFACE,
            x: at.x.into(),
            y: at.y.into(),
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(&path),
            action: prev::drag::Action::Copy,
        },
    );
    finish(app);
}

/// Whether `inner` lies in `outer`, its edges included.
pub(super) fn within(inner: Rectangle, outer: Rectangle) -> bool {
    inner.x >= outer.x - 0.01
        && inner.y >= outer.y - 0.01
        && inner.x + inner.width <= outer.x + outer.width + 0.01
        && inner.y + inner.height <= outer.y + outer.height + 0.01
}

pub(super) fn prepare(app: &mut App, size: Size) -> Rectangle {
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(SURFACE);
    app.frame(TITLE_BAR, size, false);
    finish(app);
    let _ = reading_image(app, false);
    app.prev.windows[&app.id]
        .split_area(false)
        .expect("visible canvas")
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
                app.prev.windows[&app.id].card_bounds()
            };
            let targets = app.prev.windows[&app.id].split_targets(false).unwrap();
            let top = targets[2].bounds();
            let blank = iced::Point::new(area.center_x(), top.y + top.height + 2.);
            assert!(!open.contains(blank) && (pages.is_none() || !add.contains(blank)));
            for (i, edge) in targets.iter().enumerate() {
                let b = edge.bounds();
                assert!(within(b, area), "{b:?} in {area:?}");
                assert!(b.intersection(&open).is_none());
                assert!(pages.is_none() || b.intersection(&add).is_none());
                for other in &targets[..i] {
                    assert!(b.intersection(&other.bounds()).is_none());
                }
                let window = &app.prev.windows[&app.id];
                assert_eq!(window.split_edge(b.center(), false), Some(*edge));
                assert_eq!(
                    window.split_edge(iced::Point::new(b.x + 0.1, b.y + 0.1), false),
                    Some(*edge)
                );
                assert_eq!(
                    window.split_edge(iced::Point::new(b.x - 0.1, b.center_y()), false),
                    None
                );
                // The spot lies within where holding on it counts, which
                // goes on to the very edge of the document.
                let rest = edge.rest();
                assert!(within(rest, b), "{rest:?} in {b:?}");
                let (centre, right, bottom) =
                    (area.center(), area.x + area.width, area.y + area.height);
                let (edge_point, past) = [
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
                ][i];
                assert_eq!(window.split_edge(edge_point, false), Some(*edge));
                assert_eq!(window.split_edge(past, false), None);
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
                        let bounds = geo.texts.iter().find(|(name, _)| name == label);
                        assert_eq!(bounds.is_some(), delay != Off, "{label} {delay:?}");
                        if let Some((_, b)) = bounds {
                            assert!(edge.bounds().contains(b.center()));
                        }
                    }
                }
                hover(&mut app, blank);
                assert!(app.prev.windows[&app.id].file_split.is_none());
                drop_file(&mut app, blank);
                assert_eq!(app.prev.windows.len(), 1);
                assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
                assert_eq!(app.doc(), owner);
                assert!(app.prev.windows[&app.id].comparison_state.is_none());
                assert_eq!(
                    app.prev
                        .pdf_mut(owner)
                        .and_then(|p| p.viewer().map(|v| v.page_count())),
                    pages
                );
                assert!(app.prev.split_rails(app.id).is_none());
            }
        }
    }
}

#[test]
fn ui_invariant_lock_parent_and_child_share_the_active_ink() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut app = fixture(1120.);
    app.prev.settings_path = Some(app._dir.path().join("locks.toml"));
    toolbar_click(&mut app, iced::Point::new(1099., 27.));
    toolbar_click_label(&mut app, "Reading Locks");
    let ink = |app: &mut App, label: &str| {
        let b = label_bounds(app, label).unwrap();
        let theme = app.prev.theme.clone();
        accent_pixels(app, &theme, iced::Point::new(b.x - 14., b.center_y()))
    };
    for (step, active) in [false, true, false].into_iter().enumerate() {
        for label in ["Reading Locks", "Lock Zoom"] {
            let count = ink(&mut app, label);
            assert_eq!(count > 20, active, "{label} active={active}, ink={count}");
        }
        if step == 2 {
            break;
        }
        toolbar_click_label(&mut app, "Lock Zoom");
    }
}

#[test]
fn ui_invariant_split_drop_pictures_and_feedback() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let picture = |app: &mut App, name: &str, both: bool| {
        if let Some(out) = std::env::var_os("COVE_SPLIT_PROOFS") {
            for dark in [false, true] {
                if dark && !both {
                    continue;
                }
                let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
                let suffix = if dark { "dark" } else { "light" };
                render_with_theme(app, theme, Path::new(&out), &format!("{name}-{suffix}.png"));
            }
        }
    };
    let mut app = fixture(1120.);
    prepare(&mut app, Size::new(1120., 780.));
    let more = |app: &mut App| toolbar_click(app, iced::Point::new(1099., 27.));
    more(&mut app);
    toolbar_click_label(&mut app, "Reading Locks");
    toolbar_click_label(&mut app, "Lock Zoom");
    picture(&mut app, "reading-locks-active", true);
    toolbar_click_label(&mut app, "Lock Zoom");
    dispatch_real_escape(&mut app);
    app.frame(TITLE_BAR, Size::new(1120., 1120.), false);
    more(&mut app);
    for label in ["Split View", "Side by Side", "Link Scrolling"] {
        toolbar_click_label(&mut app, label);
    }
    finish(&mut app);
    assert!(app.prev.windows[&app.id].choosing().is_some());
    assert!(label_bounds(&mut app, "Right speed").is_some());
    picture(&mut app, "split-menu-choosing", true);
    toolbar_click_label(&mut app, "Side by Side");
    dispatch_real_escape(&mut app);
    finish(&mut app);
    let area = prepare(&mut app, Size::new(1120., 780.));
    app.prev.settings.edge_split_delay = BriefHold;
    let start = Instant::now();
    paired::TEST_EDGE_TIME.set(Some(start));
    enter(&mut app, area.center());
    assert!(label_bounds(&mut app, "Open in New Tab").is_some());
    assert!(label_bounds(&mut app, "Split Right").is_some());
    picture(&mut app, "drag-overlay-4edges-resting", true);
    let left = app.prev.windows[&app.id].split_targets(false).unwrap()[0].bounds();
    hover(&mut app, left.center());
    // Held, it still says its name, as do the others.
    assert!(label_bounds(&mut app, "Split Left").is_some());
    assert!(label_bounds(&mut app, "Split Right").is_some());
    assert!(label_bounds(&mut app, "Open in New Tab").is_some());
    let generation = app.prev.windows[&app.id].file_split.unwrap().generation;
    paired::TEST_EDGE_TIME.set(Some(start + BriefHold.duration().unwrap()));
    app.deliver(vec![Message::EdgeWake(app.id, generation)]);
    app.settle(vec![]);
    assert!(label_bounds(&mut app, "Release to open here").is_some());
    for gone in ["Split Left", "Split Right", "Split Top", "Open in New Tab"] {
        assert!(label_bounds(&mut app, gone).is_none(), "{gone}");
    }
    picture(&mut app, "drag-overlay-edge-ready", false);
    paired::TEST_EDGE_TIME.set(None);
    send(&mut app, DragEvent::Left { surface: SURFACE });
    let area = prepare(&mut app, Size::new(420., 320.));
    enter(&mut app, iced::Point::new(area.center_x(), area.y + 43.));
    picture(&mut app, "drag-overlay-narrow", false);
}

#[test]
fn ui_invariant_pages_corner_and_split_left_do_not_steal_each_others_drops() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let mut app = fixture(1120.);
    let area = prepare(&mut app, Size::new(1120., 780.));
    let original = app.pdf().sidebar();
    let pages = app.pdf().viewer().unwrap().page_count();
    assert_eq!(original, None);
    app.prev.settings.edge_split_delay = Immediate;
    let rail = app.prev.windows[&app.id].split_targets(false).unwrap()[0].bounds();
    let left = iced::Point::new(20., rail.center_y());
    enter(&mut app, left);
    assert!(app.prev.chosen_edge(app.id).is_some());
    assert_eq!(app.pdf().sidebar(), original);
    let corner = iced::Point::new(20., area.y + 60.);
    assert!(corner.y < rail.y);
    hover(&mut app, corner);
    assert_eq!(app.pdf().sidebar(), Some(pdf_window::Sidebar::Thumbnails));
    assert!(app.pdf().sidebar_drop_gap().is_some());
    let _ = reading_image(&mut app, false);
    let shifted = app.prev.windows[&app.id].document_area().unwrap();
    assert!(shifted.x > 100., "{shifted:?}");
    let blank = shifted.center();
    hover(&mut app, blank);
    drop_file(&mut app, blank);
    assert_eq!(app.pdf().sidebar(), original);
    assert_eq!(app.pdf().viewer().unwrap().page_count(), pages);
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);

    app.shortcut(Action::Thumbnails);
    for size in [Size::new(420., 320.), Size::new(900., 700.)] {
        let canvas = prepare(&mut app, size);
        assert!(canvas.x > 100., "{canvas:?}");
        let edges = app.prev.windows[&app.id].split_targets(false).unwrap();
        let (add, open) = pdf_window::drop_card_bounds(canvas);
        for edge in edges {
            let b = edge.bounds();
            assert!(b.x >= canvas.x && b.y >= canvas.y);
            assert!(b.intersection(&add).is_none() && b.intersection(&open).is_none());
        }
        enter(&mut app, edges[0].bounds().center());
        assert!(app.prev.chosen_edge(app.id).is_some());
        assert!(app.pdf().sidebar_drop_gap().is_none());
        assert!(app.prev.split_rails(app.id).is_some());
        send(&mut app, DragEvent::Left { surface: SURFACE });
        assert_eq!(app.pdf().sidebar(), Some(pdf_window::Sidebar::Thumbnails));
    }
}

#[test]
fn ui_invariant_finder_join_card_opens_only_the_intended_tab() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for mut app in [markdown_app(1024.), photo_app(1024.), svg_app(1024.)] {
        let owner = app.doc();
        prepare(&mut app, Size::new(1024., 700.));
        let path = app._dir.path().join("More notes.md");
        std::fs::write(&path, "# More notes\n").unwrap();
        let card = app.prev.windows[&app.id].card_bounds();
        let blank = iced::Point::new(card.x - 5., card.center_y());
        for point in [blank, card.center()] {
            enter(&mut app, card.center());
            // Release may supply a newer position than the last move.
            send(
                &mut app,
                DragEvent::Dropped {
                    surface: SURFACE,
                    x: point.x.into(),
                    y: point.y.into(),
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: prev::drag::uri_list(&path),
                    action: prev::drag::Action::Copy,
                },
            );
            finish(&mut app);
            assert_eq!(app.prev.windows.len(), 1);
            let window = &app.prev.windows[&app.id];
            assert_eq!(window.tabs[0].id, owner);
            assert_eq!(window.tabs.len(), if point == blank { 1 } else { 2 });
            assert!(window.comparison_state.is_none());
        }
        assert_eq!(app.prev.tab_showing(&path), Some(app.doc()));
    }
}

#[test]
fn ui_invariant_finder_edge_splits_markdown_photo_and_svg_without_changing_the_owner() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for mut app in [markdown_app(1024.), photo_app(1024.), svg_app(1024.)] {
        let owner = app.doc();
        prepare(&mut app, Size::new(1024., 700.));
        app.prev.settings.edge_split_delay = Immediate;
        let edge = app.prev.windows[&app.id].split_targets(false).unwrap()[2]
            .bounds()
            .center();
        enter(&mut app, edge);
        assert!(app.prev.chosen_edge(app.id).is_some());
        assert!(label_bounds(&mut app, "Open in New Tab").is_none());
        assert!(label_bounds(&mut app, "Release to open here").is_some());
        drop_file(&mut app, edge);
        assert_eq!(app.doc(), owner);
        let win = &app.prev.windows[&app.id];
        let peer = win.pair().unwrap().other(owner).unwrap();
        assert_eq!(
            app.prev.tab_showing(&app._dir.path().join("Incoming.pdf")),
            Some(peer)
        );
        assert_eq!(
            app.prev.menu_state().split_active,
            Some(settings::SplitOrientation::Horizontal)
        );
        assert_eq!(
            app.prev.menu_state().reading.pane,
            ui::reading::controls::Pane::Second
        );
    }
}

#[test]
fn ui_invariant_off_target_finder_strip_and_settings_leave_both_tabs_untouched() {
    let mut app = named_fixture(1120., "One.pdf");
    let b = paired_pdfs::add(&mut app, "Two.pdf", &[(540, 790); 5]);
    let area = prepare(&mut app, Size::new(1120., 700.));
    let open = pdf_window::drop_card_bounds(area).1.center();
    let strip = iced::Point::new(560., 70.);
    assert!(app.prev.windows[&app.id].strip.contains(strip));
    let snapshots = ["One.pdf", "Two.pdf"].map(|name| {
        let path = app._dir.path().join(name);
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    });
    for settings in [false, true] {
        enter(&mut app, open);
        assert!(app.pdf().has_canvas_drop_overlay());
        app.prev.windows.get_mut(&app.id).unwrap().settings_open = settings;
        let at = if settings { open } else { strip };
        hover(&mut app, at);
        drop_file(&mut app, at);
        assert_eq!(app.prev.windows.len(), 1);
        assert_eq!(app.prev.windows[&app.id].tabs.len(), 2);
        assert_eq!(app.doc(), b);
        assert!(!app.pdf().has_canvas_drop_overlay());
        for (path, before) in &snapshots {
            assert_eq!(&std::fs::read(path).unwrap(), before);
        }
    }
}

#[test]
fn ui_invariant_off_target_non_image_on_photo_markup_or_svg_does_not_open() {
    for (mut app, markup) in [(photo_app(1024.), true), (svg_app(1024.), false)] {
        let owner = app.doc();
        if markup {
            app.deliver(vec![Message::Image(owner, I::ToggleMarkup)]);
            finish(&mut app);
        }
        let _ = reading_image(&mut app, false);
        let card = app.prev.windows[&app.id].card_bounds();
        let blank = iced::Point::new(card.x - 20., card.center_y());
        if markup {
            assert!(
                app.prev
                    .images_mut(owner)
                    .unwrap()
                    .drop_on_markup(blank.x, blank.y, false)
            );
        }
        enter(&mut app, card.center());
        assert!(label_bounds(&mut app, "Open in New Tab").is_some());
        hover(&mut app, blank);
        drop_file(&mut app, blank);
        assert_eq!(app.doc(), owner);
        assert_eq!(app.prev.windows.len(), 1);
        assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
        let path = app._dir.path().join("Incoming.pdf");
        // Even a delayed decode that bypassed hover must not forward a
        // refused markup file to the general opener.
        app.deliver(vec![Message::DropDecodedTargeted(
            owner,
            blank.x,
            blank.y,
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![path.clone()]),
            false,
            pdf_window::DropTarget::Default,
        )]);
        finish(&mut app);
        assert!(app.prev.tab_showing(&path).is_none());
        enter(&mut app, card.center());
        drop_file(&mut app, card.center());
        assert!(app.prev.tab_showing(&path).is_some());
    }
}

#[test]
fn ui_invariant_off_target_brief_hold_waits_for_the_preview_wake() {
    let mut app = fixture(1120.);
    prepare(&mut app, Size::new(1120., 700.));
    let at = app.prev.windows[&app.id].split_targets(false).unwrap()[1]
        .bounds()
        .center();
    app.prev.settings.edge_split_delay = BriefHold;
    let start = Instant::now();
    paired::TEST_EDGE_TIME.set(Some(start));
    enter(&mut app, at);
    paired::TEST_EDGE_TIME.set(Some(start + BriefHold.duration().unwrap()));
    assert!(app.prev.chosen_edge(app.id).is_none());
    drop_file(&mut app, at);
    paired::TEST_EDGE_TIME.set(None);
    assert!(app.prev.windows[&app.id].comparison_state.is_none());
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
}

#[test]
fn ui_invariant_off_target_start_requires_the_drop_ring() {
    let mut app = start_app(960., false);
    let center = iced::Rectangle::new(iced::Point::ORIGIN, app.size).center();
    let path = app._dir.path().join("Start.pdf");
    numbered_packet(&path, &[(540, 790)]);
    for at in [
        iced::Point::new(480., 20.),
        iced::Point::new(5., 300.),
        center,
    ] {
        enter(&mut app, center);
        hover(&mut app, at);
        let task = app.prev.handle_surface_drag(
            DragEvent::Dropped {
                surface: SURFACE,
                x: at.x.into(),
                y: at.y.into(),
                mime: prev::dnd::URI_LIST_MIME.into(),
                data: prev::drag::uri_list(&path),
                action: prev::drag::Action::Copy,
            },
            SURFACE,
            DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
        if at == center {
            // Opening from Start replaces the welcome window.
            let mut driver = crate::app::save_tests::Driver::new();
            driver.prev = app.prev;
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
        } else {
            assert!(iced_runtime::task::into_stream(task).is_none());
        }
    }
}
