//! Two real PDF tabs, split/paired panes, margins, drags, and Go bookmark state.
use super::*;
use prev::pdf::viewer::{PdfViewer, Zoom};
use prev_store::settings::{
    SplitOrientation::{Horizontal, Vertical},
    WidthMargins,
};

mod positions;
mod rates;

fn viewer(app: &App, doc: DocId) -> &PdfViewer {
    let Content::Document(d) = &app.prev.tab(doc).unwrap().content else {
        panic!()
    };
    d.pdf.as_ref().unwrap().viewer().unwrap()
}

pub(super) fn add(app: &mut App, name: &str, sizes: &[(u32, u32)]) -> DocId {
    add_with(app, name, |path| numbered_packet(path, sizes))
}

pub(super) fn add_with(app: &mut App, name: &str, write: impl FnOnce(&Path)) -> DocId {
    let other = app._dir.path().join(name);
    write(&other);
    let (doc, open) = app
        .prev
        .open_file_in(other, Ok(Some(FileKind::Pdf)), Some(app.id));
    app.absorb(open);
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
    finish(app);
    assert_eq!(app.doc(), doc);
    doc
}

fn paired_app(width: f32, a_name: &str, b_name: &str, sizes: &[(u32, u32)]) -> (App, DocId, DocId) {
    let mut app = named_fixture(width, a_name);
    let a = app.doc();
    let b = add(&mut app, b_name, sizes);
    app.shortcut(Action::CompareTabs);
    (app, a, b)
}

fn turn(app: &mut App, x: f32, dy: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(app.size.width * x, 380.0));
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: dy },
    })]);
}

fn hwheel(app: &mut App, x: f32, dx: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(x, 335.));
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: dx, y: 0. },
    })]);
}

fn click_split(app: &mut App) {
    toolbar_click(app, iced::Point::new(105., 27.));
    let layout = match app.prev.menu_state().split_active.unwrap() {
        Vertical => "Side by Side",
        Horizontal => "Top & Bottom",
    };
    toolbar_click_label(app, layout);
    app.settle(vec![]);
}

#[test]
fn paired_pdfs_scroll_link_zoom_gesture_drop_and_restore_positions() {
    let (mut app, a, b) = paired_app(
        1120.,
        "Answer key.pdf",
        "Student paper.pdf",
        &[(530, 690); 8],
    );
    assert!(app.window().pair().is_some() && app.doc() == b && app.scrollers().len() >= 2);
    assert!([a, b].iter().all(|&d| viewer(&app, d).view.width < 570.));
    let y = |a: &App, d| viewer(a, d).view.y;
    turn(&mut app, 0.25, -540.);
    assert!(y(&app, a) > 500. && y(&app, b) == 0. && app.doc() == b);
    turn(&mut app, 0.75, -1470.);
    assert!((y(&app, a) - 540.).abs() < 1. && (y(&app, b) - 1470.).abs() < 1.);
    let zoom = viewer(&app, a).layout.zoom;
    app.shortcut(Action::ZoomIn);
    assert_eq!(viewer(&app, a).layout.zoom, zoom);

    app.shortcut(Action::LinkScrolling);
    let before = (y(&app, a), y(&app, b));
    turn(&mut app, 0.75, -121.);
    assert!(y(&app, a) > before.0 + 4. && (y(&app, b) - before.1 - 121.).abs() < 1.);
    turn(&mut app, 0.75, 121.);
    assert!((y(&app, a) - before.0).abs() < 1.);
    turn(&mut app, 0.25, -125.);
    assert!(y(&app, b) > before.1 + 4.);

    let pos = (y(&app, a), y(&app, b));
    toolbar_click(&mut app, iced::Point::new(220., 390.));
    assert!(app.doc() == a && (y(&app, a) - pos.0).abs() < 1. && (y(&app, b) - pos.1).abs() < 1.);
    app.shortcut(Action::NextTab);
    assert_eq!(app.doc(), b);
    app.frame(TITLE_BAR, Size::new(620., 700.), false);
    app.full_screen(true);
    assert!(app.window().pair().is_some());
    app.full_screen(false);
    app.shortcut(Action::CompareTabs);
    assert!(app.window().pair().is_none() && app.doc() == b && app.window().tabs.len() == 2);

    // ⌘+wheel zooms hovered pane without stealing focus.
    let (mut app, a, b) = paired_app(1060., "Key.pdf", "Longer form.pdf", &[(540, 790); 5]);
    let (z1, z2) = (viewer(&app, a).layout.zoom, viewer(&app, b).layout.zoom);
    app.pointer = mouse::Cursor::Available(iced::Point::new(240., 350.));
    let mods = |m| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
    app.settle(vec![
        mods(iced::keyboard::Modifiers::COMMAND),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: 4. },
        }),
        mods(iced::keyboard::Modifiers::empty()),
    ]);
    assert!(
        viewer(&app, a).layout.zoom > z1 && viewer(&app, b).layout.zoom == z2 && app.doc() == b
    );

    // Dragging a tab onto the split edge pairs it and keeps key across new responses.
    let mut app = named_fixture(1060., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Response 1.pdf", &[(540, 790); 5]);
    let theme = app.prev.theme.clone();
    let _ = super::premium_a::image_of(&mut app, &theme);
    let row = app.window().strip.bounds.get().unwrap();
    let start = iced::Point::new(row.x + row.width * 0.7, row.y + 15.);
    app.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let edge = iced::Point::new(1010., 350.);
    let ptr = |a: &mut App, at, e| {
        a.pointer = mouse::Cursor::Available(at);
        let m = a.pass(&[Event::Mouse(e)]);
        a.deliver(m);
        a.settle(vec![]);
    };
    ptr(
        &mut app,
        start,
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    for at in [
        iced::Point::new(start.x, start.y + 25.),
        iced::Point::new(535., 345.),
        edge,
    ] {
        ptr(&mut app, at, mouse::Event::CursorMoved { position: at });
    }
    assert_eq!(app.prev.new_window_card, Some(app.id));
    ptr(
        &mut app,
        edge,
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    assert_eq!(app.window().pair().and_then(|p| p.other(a)), Some(b));
    let c = add(&mut app, "Response 2.pdf", &[(530, 720); 7]);
    assert_eq!(app.window().pair().and_then(|p| p.other(a)), Some(c));

    // Drawn scroll positions match document view across tab switches.
    let (mut app, a, b) = paired_app(1100., "Key.pdf", "Grading.pdf", &[(540, 790); 9]);
    turn(&mut app, 0.75, -120.);
    for (doc, x) in [(a, 0.75), (b, 0.25), (a, 0.75), (b, 0.25)] {
        app.shortcut(Action::NextTab);
        assert_eq!(app.doc(), doc);
        let mut views: Vec<_> = app
            .scrollers()
            .into_iter()
            .filter(|(r, c, _)| r.height > 350. && c.height > r.height)
            .collect();
        views.sort_by(|x, y| x.0.x.total_cmp(&y.0.x));
        assert_eq!(views.len(), 2);
        for (id, (_, _, scroll)) in [a, b].into_iter().zip(views) {
            assert!((scroll.y - viewer(&app, id).view.y).abs() < 1.);
        }
        turn(&mut app, x, -1130.);
    }
}

#[test]
fn ui_invariant_svg_384_pen_in_either_split_pane() {
    use prev::shortcuts::ToolKey;
    let mut app = svg_app(1120.);
    let svg = app.doc();
    let pdf = add(&mut app, "Notes.pdf", &[(480, 720)]);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Tab(svg)));
    finish(&mut app);
    for dark in [false, true] {
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(svg)));
        app.shortcut(Action::Tool(ToolKey::Pen));
        finish(&mut app);
        let _ = reading_image(&mut app, dark);
        assert_eq!(app.prev.menu_state().active_tool, Some(ToolKey::Pen));
        let pane = app.window().companion_bounds.get();
        assert!(pane.width > 300. && pane.width < 700.);
        app.shortcut(Action::FitWidth);
        app.shortcut(Action::ZoomIn);
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(pdf)));
        finish(&mut app);
        let _ = reading_image(&mut app, dark);
        assert_eq!(app.window().pair().unwrap().other(pdf), Some(svg));
        assert!(app.prev.images_mut(svg).unwrap().markup_ready_shown());
        app.send(Message::Pair(
            app.id,
            pdf,
            svg,
            pdf_window::PaneAction::Swap,
        ));
    }
}

#[test]
fn ui_invariant_margin_choices_fit_width_and_horizontal_pan_single_and_paired() {
    // The share of the pane each side leaves, with the scroll
    // bar floating over the right-hand gap.
    let all = [
        (WidthMargins::Edge, 0.),
        (WidthMargins::Small, 0.0125),
        (WidthMargins::Medium, 0.025),
        (WidthMargins::Wide, 0.0375),
        (WidthMargins::ExtraWide, 0.05),
    ];

    let (mut app, a, b) = paired_app(1250., "Key.pdf", "Response.pdf", &[(530, 720); 4]);
    app.prev.settings_path = Some(app._dir.path().join("fixture.toml"));
    for (choice, share) in all {
        app.deliver(vec![Message::WidthMargins(choice)]);
        app.shortcut(Action::ActualSize);
        app.shortcut(Action::FitWidth);
        for step in 0..4 {
            if step == 1 || step == 3 {
                app.shortcut(Action::Thumbnails);
            }
            if step == 2 {
                use prev::pdf::window::PaneAction::Resize;
                use ui::resize::Drag;
                for d in [Drag::Started, Drag::Moved(79.), Drag::Ended] {
                    app.send(Message::Pair(app.id, b, a, Resize(d)));
                }
            }
            let v = viewer(&app, b);
            let rect = v.layout.page_area(0).unwrap();
            // Gaps are equal from the page to the sidebar or left edge and
            // to the scroll bar's resting rail (Edge to Edge has no rail gap).
            let rail = if choice == WidthMargins::Edge {
                0.
            } else {
                prev::pdf::layout::BAR_RESERVE
            };
            let edge = match choice {
                WidthMargins::Edge => 0.,
                _ => (v.view.width - rail) * share + 0.25,
            };
            assert!(v.view.x == 0. && v.layout.content.width <= v.view.width + 0.001);
            assert!(
                (rect.x - edge).abs() < 0.1
                    && (v.view.width - rail - rect.right() - edge).abs() < 0.1
            );
        }
        assert_eq!(app.prev.settings.width_margins, choice);
    }

    let mut app = pdf_fixture_with(720., "Light over the water.pdf", |o| {
        numbered_packet(o, &[(460, 584); 3])
    });
    let doc = app.doc();
    let path = app._dir.path().join("width.toml");
    app.prev.settings_path = Some(path.clone());
    for (margin, share) in all {
        app.deliver(vec![Message::WidthMargins(margin)]);
        app.shortcut(Action::FitWidth);
        assert_eq!(Settings::load_from(&path).unwrap().width_margins, margin);
        let fitted = viewer(&app, doc).layout.zoom;
        let v = viewer(&app, doc);
        let want_x = if share == 0. {
            0.
        } else {
            (v.view.width - prev::pdf::layout::BAR_RESERVE) * share + 0.25
        };
        assert!((v.layout.page_area(0).unwrap().x - want_x).abs() < 0.01);
        for factor in [1.08, 0.998, 1.08, 0.95] {
            app.send_pdf(P::Viewer(PdfMessage::Zoom(Zoom::To(fitted * factor))));
            hwheel(&mut app, 230., -58.);
            let v = viewer(&app, doc);
            assert_eq!(
                (v.view.x > 0., v.layout.content.width > v.view.width),
                (factor > 1., factor > 1.)
            );
        }
    }

    let (mut app, a, b) = paired_app(1130., "Key.pdf", "Grading.pdf", &[(540, 790); 5]);
    for (choice, _) in all {
        app.deliver(vec![Message::WidthMargins(choice)]);
        for (id, other, x) in [(a, b, 250.), (b, a, 850.)] {
            app.send(Message::Pdf(
                id,
                P::Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            ));
            let (fit, other_x) = (viewer(&app, id).layout.zoom, viewer(&app, other).view.x);
            for factor in [1.08, 0.998, 1.08, 0.96] {
                app.send(Message::Pdf(
                    id,
                    P::Viewer(PdfMessage::Zoom(Zoom::To(fit * factor))),
                ));
                hwheel(&mut app, x, -58.);
                let v = viewer(&app, id);
                assert_eq!(
                    (v.view.x > 0., v.layout.content.width > v.view.width),
                    (factor > 1., factor > 1.)
                );
                assert_eq!((viewer(&app, other).view.x, app.doc()), (other_x, b));
            }
        }
    }
}

#[test]
fn paired_pdfs_papers_favorites_and_drag_routing() {
    use pdf_window::FavoriteEvent as F;
    use prev::dnd::DragEvent;
    use prev::pdf::PaperMode::{Hearth, Night, Original};
    use prev_store::settings::{FavoriteStyle, MarkupItem};

    // 1. Independent papers & command routing.
    let write = |p: &Path| numbered_packet(p, &[(470, 600); 5]);
    let mut app = pdf_fixture_with(1180., "Answer key.pdf", write);
    let a = app.doc();
    let b = add_with(&mut app, "Student submission.pdf", write);
    app.shortcut(Action::CompareTabs);
    let place = viewer(&app, b).view;
    app.shortcut(Action::Paper(Night));
    assert_eq!(
        (
            viewer(&app, b).paper_mode(),
            viewer(&app, a).paper_mode(),
            viewer(&app, b).view
        ),
        (Night, Original, place)
    );
    app.shortcut(Action::PreviousTab);
    app.shortcut(Action::Paper(Hearth));
    assert_eq!(
        (
            viewer(&app, a).paper_mode(),
            viewer(&app, b).paper_mode(),
            app.prev.save_state(b)
        ),
        (Hearth, Night, SaveState::Saved)
    );
    app.shortcut(Action::Paper(Original));
    assert_eq!(viewer(&app, b).paper_mode(), Night);
    app.shortcut(Action::CustomizeToolbar);
    assert!(app.prev.pdf_mut(a).unwrap().is_customizing());
    app.shortcut(Action::Escape);
    assert!(!app.prev.pdf_mut(a).unwrap().is_customizing());
    app.shortcut(Action::CompareTabs);
    show_again(&mut app);
    app.shortcut(Action::Paper(Night));
    assert!(
        app.prev.pdf_mut(a).unwrap().split_view_active() && viewer(&app, a).paper_mode() == Night
    );
    app.shortcut(Action::ToggleSplitView);
    assert!(
        !app.prev.pdf_mut(a).unwrap().split_view_active()
            && app.prev.save_state(a) == SaveState::Saved
    );

    // 2. Text drops only land on active pane; off-canvas page moves keep source pages intact.
    let (mut app, a, b) = paired_app(1100., "Key.pdf", "Grading.pdf", &[(540, 790); 5]);
    let _ = reading_image(&mut app, false);
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(20711);
    for x in [200., 550., 815.] {
        app.deliver(vec![Message::External(crate::External::Drag(
            DragEvent::Dropped {
                surface: 20711,
                x,
                y: 340.,
                mime: "text/plain".into(),
                data: b"Check units".to_vec(),
                action: prev::drag::Action::Copy,
            },
        ))]);
        finish(&mut app);
        assert_eq!((app.doc(), app.prev.save_state(a)), (b, SaveState::Saved));
        assert_eq!(
            app.prev.save_state(b) != SaveState::Saved
                || app.pdf().is_typing()
                || app.pdf().edits() != 0,
            x > 600.
        );
    }
    let (mut app, a, b) = paired_app(1100., "Key.pdf", "Grading.pdf", &[(540, 790); 5]);
    let _ = reading_image(&mut app, false);
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(20712);
    let page = app._dir.path().join("moving.pdf");
    numbered_packet(&page, &[(612, 792)]);
    app.prev.drag_origin = Some(a);
    app.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
    for d in [
        DragEvent::Dropped {
            surface: 20712,
            x: 200.,
            y: 340.,
            mime: prev::paste::PAGES_TYPE.into(),
            data: std::fs::read(page).unwrap(),
            action: prev::drag::Action::Move,
        },
        DragEvent::SourceEnded {
            action: Some(prev::drag::Action::Move),
        },
    ] {
        app.deliver(vec![Message::External(crate::External::Drag(d))]);
    }
    finish(&mut app);
    assert_eq!(
        (
            viewer(&app, a).page_count(),
            viewer(&app, b).page_count(),
            app.prev.pdf_mut(a).unwrap().edits(),
            app.prev.pdf_mut(b).unwrap().edits()
        ),
        (12, 5, 0, 0)
    );

    // 3. Unfinished favorite draft survives switching tabs and narrowing window.
    for switch_tabs in [true, false] {
        let mut app = named_fixture(1120., "Answer key.pdf");
        app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
        let key = app.doc();
        let paper = add(&mut app, "Submission.pdf", &[(530, 690)]);
        app.shortcut(Action::CustomizeToolbar);
        for edit in [
            F::New,
            F::Name("Evidence".into()),
            F::Tool(MarkupItem::Text),
            F::Feedback("Which line supports this?".into()),
        ] {
            app.deliver(vec![Message::Pdf(paper, P::Favorite(edit))]);
        }
        app.settle(vec![]);
        assert!(app.pdf().is_typing());
        if switch_tabs {
            app.shortcut(Action::NextTab);
            assert!(app.doc() == key && !app.pdf().is_customizing());
            app.shortcut(Action::PreviousTab);
        } else {
            let sz = Size::new(480., 414.);
            app.deliver(vec![Message::Resized(app.id, sz)]);
            app.frame(TITLE_BAR, sz, false);
        }
        assert!(
            app.doc() == paper
                && app.prev.settings.toolbar_favorites.is_empty()
                && app.pdf().is_typing()
        );
        app.deliver(vec![Message::Pdf(paper, P::Favorite(F::Save))]);
        finish(&mut app);
        let favs = &app.prev.settings.toolbar_favorites;
        assert!(
            favs.len() == 1
                && favs[0].name == "Evidence"
                && matches!(&favs[0].style, FavoriteStyle::Text { text, .. } if text == "Which line supports this?")
        );
        app.shortcut(Action::Escape);
        assert!(!app.pdf().is_customizing());
    }
}

#[test]
fn ui_invariant_wave_one_linked_distance_speed_locks_and_independent_ends() {
    use prev::ui::reading::controls::Control::*;
    use prev_store::settings::{LinkedScrollMode, ScrollSpeed};
    let (mut app, a, b) = paired_app(
        1120.,
        "Answer key.pdf",
        "Tall paper.pdf",
        &[(480, 1250); 12],
    );
    app.prev.settings_path = Some(app._dir.path().join("motion.toml"));
    app.shortcut(Action::ZoomIn);
    app.shortcut(Action::LinkScrolling);
    let ys = |a_app: &App| [a, b].map(|id| viewer(a_app, id).view.y);
    assert_ne!(viewer(&app, a).layout.zoom, viewer(&app, b).layout.zoom);
    for (pane, speed, expected) in [
        (0.75, ScrollSpeed::Normal, 100.),
        (0.25, ScrollSpeed::Slow, 65.),
        (0.75, ScrollSpeed::Fast, 150.),
    ] {
        app.shortcut(Action::Reading(Speed(speed)));
        let before = ys(&app);
        turn(&mut app, pane, -100.);
        assert!(
            ys(&app)
                .into_iter()
                .zip(before)
                .all(|(y, s)| (y - s - expected).abs() < 0.1)
        );
    }
    let before = ys(&app);
    app.tell_pdf(PdfMessage::Pan { dx: 0., dy: 41. });
    assert_eq!(ys(&app), before.map(|y| y + 41.));
    app.shortcut(Action::Reading(Vertical));
    assert!(!viewer(&app, a).locks.vertical && viewer(&app, b).locks.vertical);
    let [x, y] = ys(&app);
    turn(&mut app, 0.25, -60.);
    assert_eq!(ys(&app), [x + 90., y]);
    turn(&mut app, 0.75, -60.);
    assert_eq!(ys(&app), [x + 90., y]);
    app.shortcut(Action::Reading(Unlock));
    turn(&mut app, 0.75, -50000.);
    for id in [a, b] {
        let v = viewer(&app, id);
        assert!((v.view.y + v.view.height - v.layout.content.height).abs() < 1.);
    }
    let before = ys(&app);
    turn(&mut app, 0.75, 20.);
    assert_eq!(ys(&app), before.map(|y| y - 30.));
    let before = ys(&app);
    turn(&mut app, 0.25, -200.);
    assert_eq!(ys(&app), before.map(|y| y + 30.));
    turn(&mut app, 0.75, 400.);
    let before = ys(&app);
    app.shortcut(Action::Reading(Link(LinkedScrollMode::MatchPagePosition)));
    assert_eq!(ys(&app), before);
    turn(&mut app, 0.75, 30.);
    assert!((ys(&app)[0] - before[0] + 45.).abs() > 1. && ys(&app)[0] < before[0]);
}

#[test]
fn ui_invariant_and_224_split_menu_blank_split_and_companion_flows() {
    use prev::dnd::{DragEvent, URI_LIST_MIME};
    super::split_drops::hold_finder_drag();

    // 1. Split menu preserves active PDF across swap & link.
    let mut app = named_fixture(1120., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Answer.pdf", &[(530, 690); 7]);
    let choose = |app: &mut App, label: &str| {
        app.send(Message::Pdf(b, P::Overflow(Some(pdf_window::Bar::Main))));
        toolbar_click_label(app, "Split View");
        toolbar_click_label(app, label);
        assert_eq!(app.doc(), b);
    };
    choose(&mut app, "Side by Side");
    let ticket = app.window().choosing().unwrap().ticket;
    assert!(label_bounds(&mut app, "Link Scrolling").is_some());
    dispatch_real_escape(&mut app);
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(a))]);
    finish(&mut app);
    assert_eq!(app.window().pair().and_then(|p| p.other(b)), Some(a));
    choose(&mut app, "Link Scrolling");
    let was_left = app.window().comparison(app.id).unwrap().left_active;
    choose(&mut app, "Swap Panes");
    let pair = app.window().comparison(app.id).unwrap();
    assert!(pair.left_active == !was_left && pair.linked);
    drop(pair);
    choose(&mut app, "Side by Side");
    assert!(app.window().pair().is_none() && !app.pdf().split_view_active());

    // 2. Blank split across all 4 readers: horizontal, resize, swap, cancel, and show-again.
    for mut app in [
        fixture(1080.),
        markdown_app(1080.),
        photo_app(1080.),
        svg_app(1080.),
    ] {
        let (owner, before) = (app.doc(), app.prev.all_docs());
        app.prev.settings_path = Some(app._dir.path().join("split.toml"));
        app.send(Message::External(crate::External::Menu(
            Action::ToggleSplitView,
        )));
        finish(&mut app);
        let plus = label_bounds(&mut app, "+").unwrap();
        let _ = reading_image(&mut app, false);
        let bounds = app.window().companion_bounds.get();
        assert!(
            app.window().choosing().unwrap().ticket.owner == owner
                && app.prev.all_docs() == before
                && plus.center_x() > app.size.width * 0.7
                && bounds.contains(plus.center())
        );
        if let Some(img) = app.prev.images_mut(owner) {
            assert!((img.view_rect().2 - bounds.width).abs() < 2.);
        }
        toolbar_click(&mut app, plus.center());
        for name in [
            "Open Tabs",
            "This Document Again",
            "Recent Files",
            "Open File…",
        ] {
            assert!(label_bounds(&mut app, name).is_some());
        }
        toolbar_click_label(&mut app, "Cancel");
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::SplitOrientation(Horizontal),
        ))]);
        finish(&mut app);
        assert!(
            app.prev.menu_state().split_active == Some(Horizontal)
                && label_bounds(&mut app, "+").unwrap().center_y() > app.size.height * 0.65
        );
        let _ = reading_image(&mut app, false);
        let ticket = app.window().choosing().unwrap().ticket;
        for d in [
            ui::resize::Drag::Started,
            ui::resize::Drag::Moved(-65.),
            ui::resize::Drag::Ended,
        ] {
            app.deliver(vec![Message::Choose(ticket, paired::Choice::Resize(d))]);
        }
        let _ = reading_image(&mut app, false);
        assert!(app.window().companion_bounds.get().height > (app.size.height - 54.) * 0.54);
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::SwapSides,
        ))]);
        finish(&mut app);
        assert!(label_bounds(&mut app, "+").unwrap().center_y() < app.size.height * 0.5);
        toolbar_click_label(&mut app, "Cancel");
        assert!(
            app.window().comparison_state.is_none()
                && app.doc() == owner
                && app.prev.all_docs() == before
        );
        show_again(&mut app);
        assert!(
            app.prev.menu_state().split_active == Some(Horizontal)
                && app.window().comparison_state.is_none()
        );
    }

    // 3. Dragging/picking open tab into blank split (windowed & full-screen).
    for full in [false, true] {
        let mut app = named_fixture(1120., "Rubric.pdf");
        let other = app.doc();
        let owner = add(&mut app, "Exam.pdf", &[(540, 790); 4]);
        if full {
            app.frame(0., Size::new(1180., 820.), true);
            app.shortcut(Action::ToggleSplitView);
        } else {
            app.send(Message::Pdf(
                owner,
                P::Overflow(Some(pdf_window::Bar::Main)),
            ));
            toolbar_click_label(&mut app, "Split View");
            toolbar_click_label(&mut app, "Side by Side");
        }
        let _ = reading_image(&mut app, full);
        let row = app.window().strip.bounds.get().unwrap();
        let start = iced::Point::new(row.x + row.width * 0.22, row.y + 15.);
        let target = app.window().companion_bounds.get().center();
        move_pointer(&mut app, start);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        assert_eq!(app.doc(), owner);
        move_pointer(&mut app, target);
        assert_eq!(app.doc(), owner);
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        finish(&mut app);
        assert_eq!(
            (
                app.prev.windows.len(),
                app.doc(),
                app.window().pair().and_then(|p| p.other(owner))
            ),
            (1, owner, Some(other))
        );
        if !full {
            app.shortcut(Action::ToggleSplitView);
            app.shortcut(Action::ToggleSplitView);
            toolbar_click_label(&mut app, "+");
            let at = laid_out_labels(&mut app)
                .into_iter()
                .find(|(s, r)| s == "Rubric.pdf" && r.y > 100.)
                .unwrap()
                .1
                .center();
            toolbar_click(&mut app, at);
            assert_eq!(
                app.window().pair().and_then(|p| p.other(owner)),
                Some(other)
            );
            app.prev.settings_path = Some(app._dir.path().join("split.toml"));
            app.shortcut(Action::SplitOrientation(Horizontal));
            finish(&mut app);
            assert!(
                app.scrollers()
                    .iter()
                    .any(|(r, _, _)| r.y > 350. && r.width > 950.)
                    && app.doc() == owner
            );
        }
    }

    // 4. Finder drops reuse live tabs and stale invitation tickets are ignored.
    let mut app = named_fixture(1120., "Owner.pdf");
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(224);
    let (owner, dir) = (app.doc(), app._dir.path().to_owned());
    std::fs::write(dir.join("Read.md"), "# Notes\n\nSample").unwrap();
    std::fs::write(dir.join("Diagram.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><rect width="80" height="80" fill="red"/></svg>"#).unwrap();
    ImageFixture::rgba(dir.join("Image.png"), 30, 40, [20u8, 70, 120, 255]);
    numbered_packet(&dir.join("Other.pdf"), &[(540, 780); 2]);
    for name in [
        "Other.pdf",
        "Read.md",
        "Image.png",
        "Diagram.svg",
        "Other.pdf",
    ] {
        let path = dir.join(name);
        app.shortcut(Action::ToggleSplitView);
        let _ = reading_image(&mut app, false);
        let at = app.window().companion_bounds.get().center();
        let data = prev::drag::file_data(&path)
            .into_iter()
            .find(|(m, _)| m == URI_LIST_MIME)
            .unwrap()
            .1;
        app.deliver(vec![Message::External(crate::External::Drag(
            DragEvent::Dropped {
                surface: 224,
                x: at.x as f64,
                y: at.y as f64,
                mime: URI_LIST_MIME.into(),
                data,
                action: prev::drag::Action::Copy,
            },
        ))]);
        finish(&mut app);
        let other = app.window().pair().and_then(|p| p.other(owner)).unwrap();
        assert_eq!(
            (
                app.prev.tab(other).unwrap().content.title(),
                app.doc(),
                app.prev.windows.len(),
                viewer(&app, owner).page_count()
            ),
            (name.to_string(), owner, 1, 12)
        );
        app.shortcut(Action::ToggleSplitView);
    }
    assert_eq!(app.prev.all_docs().len(), 5);
    app.shortcut(Action::ToggleSplitView);
    let stale = app.window().choosing().unwrap().ticket;
    app.shortcut(Action::ToggleSplitView);
    app.shortcut(Action::ToggleSplitView);
    app.deliver(vec![Message::Choose(
        stale,
        paired::Choice::Files(Ok(vec![dir.join("Other.pdf")])),
    )]);
    finish(&mut app);
    assert!(app.window().choosing().is_some());
    let ticket = app.window().choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(
        ticket,
        paired::Choice::Files(Ok(vec![dir.join("Other.pdf")])),
    )]);
    finish(&mut app);
    assert!(app.window().pair().is_some() && app.doc() == owner);

    // 5. Recent Markdown companion, mixed-pane activation, and reading place preservation.
    let mut app = named_fixture(1000., "Grade.pdf");
    let owner = app.doc();
    let other = app._dir.path().join("Answers.md");
    std::fs::write(&other, "# Answer key\n\nOne\n\n".repeat(64)).unwrap();
    app.prev.recent_files = vec![start::RecentFile::new(
        other.clone(),
        &other.metadata().unwrap(),
        false,
    )];
    app.shortcut(Action::ToggleSplitView);
    toolbar_click_label(&mut app, "+");
    toolbar_click_label(&mut app, "Answers.md");
    finish(&mut app);
    let md = app.window().pair().unwrap().other(owner).unwrap();
    assert!(
        app.doc() == owner
            && app.prev.menu_state().pages
            && app.prev.menu_state().split_active.is_some()
    );
    toolbar_click(&mut app, iced::Point::new(105., 27.));
    toolbar_click_label(&mut app, "Link Scrolling");
    assert!(app.prev.menu_state().linked);
    dispatch_real_escape(&mut app);
    let start = viewer(&app, owner).view.y;
    turn(&mut app, 0.75, -48.);
    assert!(viewer(&app, owner).view.y > start);
    app.shortcut(Action::LinkScrolling);
    let _ = reading_image(&mut app, false);
    let bounds = app.window().companion_bounds.get();
    let before = viewer(&app, owner).view.y;
    toolbar_click(&mut app, iced::Point::new(bounds.x + 7., bounds.center_y()));
    app.settle(vec![]);
    assert!(
        app.scrollers()
            .iter()
            .any(|(r, _, o)| r.x >= bounds.x && o.y > 100.)
            && app.doc() == owner
            && viewer(&app, owner).view.y == before
    );
    toolbar_click(&mut app, bounds.center());
    finish(&mut app);
    assert!(
        app.doc() == md
            && !app.prev.menu_state().pages
            && app.prev.markdown_mut(md).unwrap().path() == other
    );
    assert_eq!(app.window().pair().unwrap().other(md), Some(owner));
    app.shortcut(Action::SwapSides);
    app.settle(vec![]);
    assert_eq!(app.doc(), md);
    click_split(&mut app);
    assert!(app.doc() == md && app.window().comparison_state.is_none());

    let mut place_app = fixture(1080.);
    place_app.wheel(-2540.);
    let (doc, page) = (place_app.doc(), viewer(&place_app, place_app.doc()).current);
    assert!(page > 0);
    place_app.shortcut(Action::ToggleSplitView);
    finish(&mut place_app);
    assert_eq!(viewer(&place_app, doc).current, page);
    click_split(&mut place_app);
    finish(&mut place_app);
    assert_eq!(viewer(&place_app, doc).current, page);
}

#[test]
fn ui_invariant_split_viewport_laser_exit_toolbar_state_and_off_target_page_moves() {
    use prev::dnd::{DragEvent, DragPayloadInfo};

    // 1. Uninterrupted viewport height and clean close under Laser.
    let mut app = named_fixture(1120., "Answer key.pdf");
    let key = app.doc();
    let paper = add(&mut app, "Student.pdf", &[(530, 690); 8]);
    let full = viewer(&app, paper).view.height;
    app.shortcut(Action::CompareTabs);
    assert_eq!(
        (
            viewer(&app, key).view.height,
            viewer(&app, paper).view.height
        ),
        (full, full)
    );
    for laser in [false, true] {
        if laser {
            app.shortcut(Action::CompareTabs);
            app.shortcut(Action::LaserPointer);
        }
        let _ = reading_image(&mut app, false);
        let geo = inspect_geometry(&mut app);
        assert!(!geo.texts.iter().any(|(s, _)| matches!(
            s.as_str(),
            "Done" | "Link Scroll" | "Unlink" | "Link Scrolling"
        )));
        assert!(!geo.texts.iter().any(|(s, r)| s == "×" && r.y > 55.));
        click_split(&mut app);
        app.settle(vec![]);
        assert!(
            app.doc() == paper && app.window().pair().is_none() && app.window().tabs.len() == 2
        );
        assert_eq!(
            (app.prev.save_state(key), app.prev.save_state(paper)),
            (SaveState::Saved, SaveState::Saved)
        );
    }

    // 2. Reference split exits under Laser across all 4 readers.
    for mut app in [
        fixture(1080.),
        markdown_app(1080.),
        photo_app(1080.),
        svg_app(1080.),
    ] {
        app.shortcut(Action::SplitOrientation(Vertical));
        let ticket = app.window().choosing().unwrap().ticket;
        app.send(Message::Choose(ticket, paired::Choice::Again));
        finish(&mut app);
        app.shortcut(Action::LaserPointer);
        let _ = reading_image(&mut app, false);
        assert!(label_bounds(&mut app, "×").is_none());
        click_split(&mut app);
        app.settle(vec![]);
        assert_eq!(app.prev.menu_state().split_active, None);
    }

    // 3. Split toolbar pressed state tracks tab swap, orientation, peer close, and same-file split.
    let mut app = named_fixture(1120., "Rubric.pdf");
    let a = app.doc();
    let b = add(&mut app, "Answer.pdf", &[(530, 690); 7]);
    let verify = |a_app: &mut App, expected| {
        a_app.settle(vec![]);
        assert_eq!(
            (
                a_app.prev.menu_state().split_active,
                a_app.pdf().active_split()
            ),
            (expected, expected)
        );
        a_app.pointer = mouse::Cursor::Unavailable;
        let img = reading_image(a_app, false);
        assert_eq!(
            (188..240).any(|x| (22..80).any(|y| img.get_pixel(x, y).0 == [230, 223, 213, 255])),
            expected.is_some()
        );
    };
    verify(&mut app, None);
    app.shortcut(Action::ToggleSplitView);
    verify(&mut app, Some(Vertical));
    let choose = app.window().choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(choose, paired::Choice::Tab(a))]);
    finish(&mut app);
    verify(&mut app, Some(Vertical));
    app.shortcut(Action::SwapSides);
    app.shortcut(Action::PreviousTab);
    verify(&mut app, Some(Vertical));
    app.deliver(vec![Message::External(crate::External::Menu(
        Action::SplitOrientation(Horizontal),
    ))]);
    verify(&mut app, Some(Horizontal));
    app.deliver(vec![Message::Strip(app.id, tabs::StripMessage::Close(b))]);
    finish(&mut app);
    verify(&mut app, None);
    show_again(&mut app);
    verify(&mut app, Some(Horizontal));
    click_split(&mut app);
    verify(&mut app, None);

    // 4. Off-target page moves require a visible destination.
    let surface = 26301;
    for (where_to, expected) in [
        ("toolbar", (12, 5)),
        ("blank", (12, 5)),
        ("closed receiver", (12, 5)),
        ("control toolbar", (12, 5)),
        ("strip", (12, 5)),
        ("settings", (12, 5)),
        ("add", (11, 6)),
        ("gap", (11, 6)),
        ("copy to gap", (12, 6)),
        ("reorder", (12, 5)),
        ("control page", (11, 6)),
    ] {
        let mut app = named_fixture(1120., "Source.pdf");
        let a = app.doc();
        let b = add(&mut app, "Receiver.pdf", &[(540, 790); 5]);
        let action = if where_to == "copy to gap" {
            prev::drag::Action::Copy
        } else {
            prev::drag::Action::Move
        };
        let _ = reading_image(&mut app, false);
        let area = app.pdf().drop_area();
        let card = iced::Point::new(
            area.center_x(),
            pdf_window::drop_card_bounds(area).0.center_y(),
        );
        let at = match where_to {
            "toolbar" | "control toolbar" => iced::Point::new(500., 22.),
            "blank" => iced::Point::new(806., 196.),
            "strip" => iced::Point::new(560., 70.),
            "gap" | "copy to gap" | "reorder" => iced::Point::new(20., area.y + 48.),
            "control page" => iced::Point::new(500., 230.),
            _ => card,
        };
        let win = app.prev.windows.get_mut(&app.id).unwrap();
        win.surface = Some(surface);
        win.settings_open = where_to == "settings";
        let (origin, index) = if where_to == "reorder" {
            (b, 4)
        } else {
            (a, 0)
        };
        app.prev.drag_origin = Some(origin);
        app.prev.control = where_to.starts_with("control");
        app.prev
            .pdf_mut(origin)
            .unwrap()
            .set_outgoing_pages(vec![index]);
        let send = |a_app: &mut App, ev| {
            let t = a_app
                .prev
                .handle_surface_drag(ev, surface, DragPayloadInfo::default());
            a_app.absorb(t);
        };
        send(
            &mut app,
            DragEvent::Entered {
                surface,
                x: card.x.into(),
                y: card.y.into(),
                accepted: true,
            },
        );
        let (x, y) = (at.x.into(), at.y.into());
        send(&mut app, DragEvent::Moved { surface, x, y });
        if where_to == "add" {
            assert!(
                label_bounds(&mut app, "Add to This PDF").is_some()
                    && label_bounds(&mut app, "Open in New Tab").is_none()
            );
        }
        if matches!(where_to, "gap" | "copy to gap" | "reorder") {
            assert_eq!(app.pdf().sidebar_drop_gap(), Some(0));
        }
        if where_to == "closed receiver" {
            app.prev.windows.get_mut(&app.id).unwrap().surface = None;
        }
        send(
            &mut app,
            DragEvent::Dropped {
                surface,
                x,
                y,
                mime: if where_to == "blank" {
                    "application/pdf"
                } else {
                    prev::paste::PAGES_TYPE
                }
                .into(),
                data: numbered_packet_bytes(&[(612, 792)]),
                action,
            },
        );
        app.deliver(vec![Message::External(crate::External::Drag(
            DragEvent::SourceEnded {
                action: Some(action),
            },
        ))]);
        finish(&mut app);
        assert_eq!(
            (viewer(&app, a).page_count(), viewer(&app, b).page_count()),
            expected,
            "{where_to}"
        );
        if where_to == "reorder" {
            assert_eq!(printed_numbers(&app), [5, 1, 2, 3, 4]);
        } else if expected == (12, 5) {
            assert_eq!(
                (
                    app.prev.pdf_mut(a).unwrap().edits(),
                    app.prev.pdf_mut(b).unwrap().edits()
                ),
                (0, 0)
            );
        } else if where_to.contains("gap") {
            assert_eq!(printed_numbers(&app), [1, 1, 2, 3, 4, 5]);
        } else {
            assert_eq!(printed_numbers(&app), [1, 2, 3, 4, 5, 1]);
        }
    }
}

#[test]
fn go_bookmark_refreshes_and_tracks_navigation_and_removal() {
    let _file = bookmark_file_lock();
    let mut app = fixture(1120.);
    let add_state = app.prev.menu_state();
    assert!(add_state.enabled_for("bookmark"));
    app.shortcut(Action::ToggleBookmark);
    let saved = prev_store::bookmarks::BookmarkStore::load_from(
        &prev_store::bookmarks::default_path().unwrap(),
    );
    assert!(saved.get(app.pdf().path())[0].page == 0 && app.prev.menu_state() != add_state);

    let mut app = fixture(1120.);
    let first = app.doc();
    let second = add(&mut app, "Second.pdf", &[(612, 792); 12]);
    app.shortcut(Action::ToggleBookmark);
    app.shortcut(Action::NextPage);
    assert!(viewer(&app, second).current == 1 && !app.prev.menu_state().bookmarked);
    app.shortcut(Action::PreviousPage);
    assert!(app.prev.menu_state().bookmarked);
    for doc in [first, second] {
        app.send(Message::Strip(app.id, tabs::StripMessage::Select(doc)));
        assert_eq!(app.prev.menu_state().bookmarked, doc == second);
    }
    app.shortcut(Action::ToggleBookmark);
    assert!(app.pdf().bookmarks().is_empty() && !app.prev.menu_state().bookmarked);
}

#[test]
fn ui_invariant_first_right_click_in_other_pdf_opens_the_clicked_figure() {
    let mut app = pdf_fixture_with(1120., "Basin.pdf", |path| {
        std::fs::write(path, super::diagram_selection::flow_map()).unwrap()
    });
    let map = app.doc();
    let paper = add(&mut app, "Paper.pdf", &[(612, 792)]);
    app.shortcut(Action::CompareTabs);
    let mut panes: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(r, _, _)| r.height > 350.)
        .collect();
    panes.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    assert_eq!(panes.len(), 2);
    for (doc, (bounds, _, offset)) in [map, paper].into_iter().zip(panes) {
        assert_ne!(app.doc(), doc);
        let (x, y) = viewer(&app, doc)
            .layout
            .to_document(0, Point::new(260., 165.))
            .unwrap();
        let at = iced::Point::new(bounds.x + x - offset.x, bounds.y + y - offset.y);
        assert!(bounds.contains(at));
        super::context_menus::right_click(&mut app, at);
        assert_eq!(app.doc(), doc);
        assert!(app.pdf().context_open(), "first press must open the menu");
        assert_eq!(label_bounds(&mut app, "Copy Image").is_some(), doc == map);
        assert_eq!(app.viewer().edits_sent(), 0);
        app.send_pdf(P::ContextClose);
    }
}

#[test]
fn ui_invariant_mixed_pdf_first_control_click_opens_figure_and_plain_click_only_activates() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    for mut app in [markdown_app(900.), photo_app(900.)] {
        let owner = app.doc();
        let path = app._dir.path().join("Plots.pdf");
        std::fs::write(&path, super::diagram_selection::flow_map()).unwrap();
        app.shortcut(Action::ToggleSplitView);
        let ticket = app.window().choosing().unwrap().ticket;
        app.send(Message::Choose(
            ticket,
            paired::Choice::Files(Ok(vec![path])),
        ));
        finish(&mut app);
        let map = app.window().pair().unwrap().other(owner).unwrap();
        app.send(Message::Pdf(map, P::Edit(EditMessage::SetTool(Tool::Draw))));
        for control in [true, false] {
            assert_eq!(app.doc(), owner);
            let _ = reading_image(&mut app, false);
            let (bounds, _, offset) = app
                .scrollers()
                .into_iter()
                .find(|(r, _, _)| r.x > 400. && r.height > 350.)
                .unwrap();
            let (x, y) = viewer(&app, map)
                .layout
                .to_document(0, Point::new(260., 165.))
                .unwrap();
            let at = iced::Point::new(bounds.x + x - offset.x, bounds.y + y - offset.y);
            assert!(bounds.contains(at));
            let mods = if control {
                Modifiers::CTRL
            } else {
                Modifiers::empty()
            };
            app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
                mods,
            ))]);
            app.send(Message::Modifiers(app.id, mods));
            toolbar_click(&mut app, at);
            finish(&mut app);
            assert_eq!(app.doc(), map);
            assert_eq!(app.pdf().context_open(), control);
            assert_eq!(label_bounds(&mut app, "Copy Image").is_some(), control);
            assert_eq!(app.viewer().edits_sent(), 0);
            if control {
                app.send_pdf(P::ContextClose);
                app.send(Message::Strip(app.id, tabs::StripMessage::Select(owner)));
                finish(&mut app);
            }
        }
    }
}

#[test]
fn ui_invariant_rectangle_after_pen_panel_erase_and_undo() {
    use prev::pdf::markup::{Shape, Tool};
    use prev_pdf::{annotation::Kind, engine::Engine, mupdf_engine::MupdfEngine};

    let mut app = named_fixture(900., "Grade.pdf");
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    add(&mut app, "Second.pdf", &[(612, 792); 8]);
    let point = iced::Point::new;
    let stroke = |app: &mut App, points: [(f32, f32); 4]| {
        move_pointer(app, points[0].into());
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        for p in &points[1..] {
            move_pointer(app, (*p).into());
        }
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        finish(app);
    };
    app.send_pdf(P::ToggleMarkupBar);
    for (x, y) in [(252., 106.), (252., 106.), (282., 175.), (422., 269.)] {
        toolbar_click(&mut app, point(x, y));
    }
    press_key(&mut app, keyboard::key::Named::Escape);
    assert_eq!(app.viewer().edit.tools.pen_color, [0, 122, 255]);
    assert_eq!(app.viewer().edit.tools.pen_width, 4.);
    stroke(
        &mut app,
        [(400., 390.), (440., 421.), (485., 360.), (530., 305.)],
    );
    let count = |a: &App| a.viewer().markup.get(&0).map_or(0, |m| m.annotations.len());
    assert_eq!(count(&app), 1);
    toolbar_click(&mut app, point(285., 106.));
    stroke(
        &mut app,
        [(414., 365.), (430., 389.), (440., 421.), (460., 450.)],
    );
    assert_eq!(count(&app), 0);
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::LOGO,
    ))]);
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(count(&app), 1);
    toolbar_click(&mut app, point(487., 106.));
    toolbar_click(&mut app, point(527., 154.));
    assert_eq!(app.viewer().edit.tool, Tool::Shape(Shape::Rectangle));
    let rect = [(610., 301.), (655., 334.), (700., 380.), (757., 417.)];
    // Undo's Command key is still down. Even with Shape selected, this pans.
    stroke(&mut app, rect);
    assert_eq!(count(&app), 1);
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::empty(),
    ))]);
    stroke(&mut app, rect);
    assert_eq!(count(&app), 2);

    let saved = app.saved_and_reopened();
    let page = MupdfEngine
        .open(saved.pdf().path())
        .unwrap()
        .annotations(0)
        .unwrap();
    assert_eq!(page.len(), 2);
    assert!(page.iter().any(|a| a.kind == Kind::Square));
}

/// Pictures: Fit Width at every margin, windowed and full screen,
/// with and without the sidebar, and each gap measured on the 2× pixels.
/// Run by hand with `PREV_WISH_SHOTS_OUT` set.
#[test]
#[ignore = "writes pictures when PREV_WISH_SHOTS_OUT is set"]
fn margin_pictures_and_pixel_gaps() {
    let out = PathBuf::from(std::env::var_os("PREV_WISH_SHOTS_OUT").expect("PREV_WISH_SHOTS_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let theme = cove_theme(false);
    let mut table =
        String::from("picture\tmargin\tpane pt\tleft gap px\tgap to scroll bar rail px\n");
    for (screen, title_bar, size, full) in [
        ("windowed", TITLE_BAR, Size::new(1100., 720.), false),
        ("fullscreen", 0., Size::new(1512., 982.), true),
    ] {
        for sidebar in [None, Some(pdf_window::Sidebar::Thumbnails)] {
            for choice in [
                WidthMargins::Edge,
                WidthMargins::Small,
                WidthMargins::Medium,
                WidthMargins::Wide,
                WidthMargins::ExtraWide,
            ] {
                let mut app = fixture(size.width);
                app.frame(title_bar, size, full);
                app.send_pdf(P::ShowSidebar(sidebar));
                app.deliver(vec![Message::WidthMargins(choice)]);
                app.shortcut(Action::FitWidth);
                finish(&mut app);
                app.pointer = mouse::Cursor::Unavailable;
                let name = format!(
                    "313-{screen}-{}-{choice:?}.png",
                    if sidebar.is_some() {
                        "sidebar"
                    } else {
                        "nosidebar"
                    }
                );
                let (pw, ph, rgba) = render_app_rgba(&mut app, theme.clone());
                let pane = viewer(&app, app.doc()).view.width;
                let row = ((size.height - 60.) * 2.) as usize;
                let paper = |x: usize| {
                    let i = (row * pw as usize + x) * 4;
                    rgba[i..i + 3].iter().all(|&c| c >= 250)
                };
                let start = ((size.width - pane) * 2.).round() as usize;
                let end = pw as usize;
                let left = (start..end).find(|&x| paper(x)).unwrap() - start;
                // Measured to the scroll bar's resting rail (BAR_RESERVE from
                // the edge, checked in the layout tests); Edge to Edge has none.
                let rail = if choice == WidthMargins::Edge {
                    0
                } else {
                    (prev::pdf::layout::BAR_RESERVE * 2.) as usize
                };
                let right = end - 1 - (start..end).rev().find(|&x| paper(x)).unwrap() - rail;
                assert!(left.abs_diff(right) <= 1, "{name}: {left} vs {right}");
                table.push_str(&format!("{name}\t{choice:?}\t{pane}\t{left}\t{right}\n"));
                ::image::RgbaImage::from_raw(pw, ph, rgba)
                    .unwrap()
                    .save(out.join(&name))
                    .unwrap();
            }
        }
    }
    std::fs::write(out.join("313-gaps.tsv"), table).unwrap();
}

/// The Split View chooser's + menu is a panel like the rest: a
/// click outside it or Escape closes the menu, leaving the chooser.
#[test]
fn ui_invariant_split_chooser_menu_closes_on_outside_click_and_escape() {
    let mut app = fixture(1080.);
    app.send(Message::External(crate::External::Menu(
        Action::ToggleSplitView,
    )));
    finish(&mut app);
    for close in ["outside", "escape"] {
        let plus = label_bounds(&mut app, "+").unwrap();
        toolbar_click(&mut app, plus.center());
        assert!(label_bounds(&mut app, "Recent Files").is_some(), "{close}");
        // A click on the menu itself keeps it.
        toolbar_click_label(&mut app, "Recent Files");
        assert!(label_bounds(&mut app, "Recent Files").is_some(), "{close}");
        if close == "outside" {
            let beside = iced::Point::new(app.size.width * 0.25, app.size.height * 0.5);
            toolbar_click(&mut app, beside);
        } else {
            press_key(&mut app, keyboard::key::Named::Escape);
        }
        assert!(label_bounds(&mut app, "Recent Files").is_none(), "{close}");
        assert!(
            app.window().choosing().is_some() && label_bounds(&mut app, "+").is_some(),
            "{close}: only the menu closes"
        );
    }
}
