//! Two real PDF tabs, their actual window widgets and no desktop.
use super::*;
use prev::pdf::viewer::PdfViewer;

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
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(doc),
    )]);
    app.settle(vec![]);
    finish(app);
    assert_eq!(app.doc(), doc);
    doc
}
fn turn(app: &mut App, x: f32, dy: f32) {
    app.pointer = mouse::Cursor::Available(iced::Point::new(app.size.width * x, 380.0));
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: dy },
    })]);
}

#[test]
fn paired_pdfs_scroll_in_their_own_panes_and_link_from_the_current_alignment() {
    let mut app = named_fixture(1120., "Answer key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Student paper.pdf", &[(530, 690); 8]);
    app.shortcut(Action::CompareTabs);
    assert!(app.prev.windows[&app.id].pair().is_some());
    assert_eq!(app.doc(), b);
    let scrollers = app.scrollers();
    assert!(scrollers.len() >= 2);
    for doc in [a, b] {
        assert!(
            viewer(&app, doc).view.width < 570.,
            "{:?}",
            viewer(&app, doc).view
        );
    }
    turn(&mut app, 0.25, -540.);
    assert!(viewer(&app, a).view.y > 500.);
    assert_eq!(viewer(&app, b).view.y, 0.);
    assert_eq!(app.doc(), b);
    turn(&mut app, 0.75, -1470.);
    let y = |app: &App, doc| viewer(app, doc).view.y;
    let (first, second) = (y(&app, a), y(&app, b));
    assert!(
        (first - 540.).abs() < 1. && (second - 1470.).abs() < 1.,
        "{first} {second}"
    );
    let zoom = viewer(&app, a).layout.zoom;
    app.shortcut(Action::ZoomIn);
    assert_eq!(viewer(&app, a).layout.zoom, zoom);
    app.shortcut(Action::LinkScrolling);
    let before = (y(&app, a), y(&app, b));
    turn(&mut app, 0.75, -121.);
    assert!(
        y(&app, a) > before.0 + 4.,
        "{:?} {:?}",
        before,
        (y(&app, a), y(&app, b))
    );
    assert!((y(&app, b) - before.1 - 121.).abs() < 1.);
    turn(&mut app, 0.75, 121.);
    assert!(
        (y(&app, a) - before.0).abs() < 1.,
        "{:?} {:?}",
        before,
        (y(&app, a), y(&app, b))
    );
    turn(&mut app, 0.25, -125.);
    assert!(y(&app, b) > before.1 + 4.);
    let positions = (y(&app, a), y(&app, b));
    app.pointer = mouse::Cursor::Available(iced::Point::new(220., 390.));
    app.settle(vec![
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert_eq!(app.doc(), a);
    assert!(
        (y(&app, a) - positions.0).abs() < 1. && (y(&app, b) - positions.1).abs() < 1.,
        "focus changed {:?} to {:?}",
        positions,
        (y(&app, a), y(&app, b))
    );
    app.shortcut(Action::NextTab);
    assert_eq!(app.doc(), b);
    app.frame(TITLE_BAR, Size::new(620., 700.), false);
    app.full_screen(true);
    assert!(app.prev.windows[&app.id].pair().is_some());
    app.full_screen(false);
    app.shortcut(Action::CompareTabs);
    assert!(app.prev.windows[&app.id].pair().is_none());
    assert_eq!(app.doc(), b);
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 2);
}

#[test]
fn paired_pdfs_send_the_mac_zoom_gesture_to_the_page_under_the_pointer() {
    let mut app = named_fixture(1060., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Longer form.pdf", &[(540, 790); 5]);
    app.shortcut(Action::CompareTabs);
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
    assert!(viewer(&app, a).layout.zoom > z1);
    assert_eq!(viewer(&app, b).layout.zoom, z2);
    assert_eq!(app.doc(), b);
}

#[test]
fn paired_pdfs_show_the_drop_before_release_and_keep_the_key() {
    let mut app = named_fixture(1060., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Response 1.pdf", &[(540, 790); 5]);
    let pointer = |app: &mut App, at: iced::Point, e| {
        app.pointer = mouse::Cursor::Available(at);
        let messages = app.pass(&[Event::Mouse(e)]);
        app.deliver(messages);
        app.settle(vec![]);
    };
    let theme = app.prev.theme.clone();
    let _ = super::premium_a::image_of(&mut app, &theme);
    let row = app.prev.windows[&app.id].strip.bounds.get().unwrap();
    let start = iced::Point::new(row.x + row.width * 0.7, row.y + 15.);
    app.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
    let edge = iced::Point::new(1010., 350.);
    pointer(
        &mut app,
        start,
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    for at in [
        iced::Point::new(start.x, start.y + 25.),
        iced::Point::new(535., 345.),
        edge,
    ] {
        pointer(&mut app, at, mouse::Event::CursorMoved { position: at });
    }
    assert_eq!(app.prev.new_window_card, Some(app.id));
    pointer(
        &mut app,
        edge,
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    assert_eq!(
        app.prev.windows[&app.id].pair().and_then(|p| p.other(a)),
        Some(b)
    );
    let c = add(&mut app, "Response 2.pdf", &[(530, 720); 7]);
    assert_eq!(
        app.prev.windows[&app.id].pair().and_then(|p| p.other(a)),
        Some(c)
    );
}

#[test]
fn paired_pdfs_use_the_saved_fit_width_action_across_sidebar_and_divider_changes() {
    use prev_store::settings::WidthMargins;
    let mut app = named_fixture(1250., "Key.pdf");
    app.prev.settings_path = Some(app._dir.path().join("fixture.toml"));
    let a = app.doc();
    let b = add(&mut app, "Response.pdf", &[(530, 720); 4]);
    app.shortcut(Action::CompareTabs);
    let front = |app: &mut App, act| {
        app.deliver(vec![Message::Pair(app.id, b, a, act)]);
        app.settle(vec![]);
    };
    for (choice, reserve) in [
        (WidthMargins::Edge, 0.),
        (WidthMargins::Small, 8.),
        (WidthMargins::Wide, 8.),
        (WidthMargins::ExtraWide, 8.),
    ] {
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
                for drag in [Drag::Started, Drag::Moved(79.), Drag::Ended] {
                    front(&mut app, Resize(drag));
                }
            }
            let v = viewer(&app, b);
            let rect = v.layout.page_area(0).unwrap();
            let available = v.view.width - reserve;
            let edge = match choice {
                WidthMargins::Edge => 0.,
                WidthMargins::Small => 4.25,
                WidthMargins::Wide => (available * 0.10).min(48.) + 0.25,
                WidthMargins::ExtraWide => (available * 0.15).min(96.) + 0.25,
            };
            assert_eq!(v.view.x, 0.);
            assert!(v.layout.content.width <= v.view.width + 0.001);
            assert!(
                (rect.x - edge).abs() < 0.1
                    && (v.view.width - rect.right() - edge - reserve).abs() < 0.1,
                "{choice:?} {step} {rect:?} {:?}",
                v.view
            );
        }
        assert_eq!(app.prev.settings.width_margins, choice);
    }
}

#[test]
fn paired_pdfs_have_independent_papers_and_one_command_destination() {
    use prev::pdf::PaperMode::{Hearth, Night, Original};
    let sample = std::env::var_os("COVE_PAIR_SAMPLE");
    let write = |p: &Path| {
        if let Some(src) = &sample {
            std::fs::copy(src, p).unwrap();
        } else {
            numbered_packet(p, &[(470, 600); 5]);
        }
    };
    let mut app = pdf_fixture_with(1180., "Answer key.pdf", write);
    let a = app.doc();
    let b = add_with(&mut app, "Student submission.pdf", write);
    app.shortcut(Action::CompareTabs);
    let place = viewer(&app, b).view;
    app.shortcut(Action::Paper(Night));
    assert_eq!(viewer(&app, b).paper_mode(), Night);
    assert_eq!(viewer(&app, a).paper_mode(), Original);
    assert_eq!(viewer(&app, b).view, place);
    app.shortcut(Action::PreviousTab);
    app.shortcut(Action::Paper(Hearth));
    assert_eq!(viewer(&app, a).paper_mode(), Hearth);
    assert_eq!(viewer(&app, b).paper_mode(), Night);
    assert_eq!(app.prev.save_state(b), SaveState::Saved);
    app.shortcut(Action::Paper(Original));
    assert_eq!(viewer(&app, b).paper_mode(), Night);
    app.shortcut(Action::CustomizeToolbar);
    assert!(app.prev.pdf_mut(a).unwrap().is_customizing());
    app.shortcut(Action::Escape);
    assert!(!app.prev.pdf_mut(a).unwrap().is_customizing());
    app.shortcut(Action::CompareTabs);
    show_again(&mut app);
    assert!(app.prev.pdf_mut(a).unwrap().split_view_active());
    app.shortcut(Action::Paper(Night));
    assert_eq!(viewer(&app, a).paper_mode(), Night);
    app.shortcut(Action::ToggleSplitView);
    assert!(!app.prev.pdf_mut(a).unwrap().split_view_active());
    assert_eq!(app.prev.save_state(a), SaveState::Saved);
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
}

#[test]
fn ui_invariant_margin_choices_match_the_manual_zoom_cutoff_and_the_fit_button() {
    use prev::pdf::viewer::{PdfMessage, Zoom};
    use prev_store::settings::WidthMargins;
    let mut app = pdf_fixture_with(720., "Light over the water.pdf", |out| {
        if let Some(sample) = std::env::var_os("COVE_PAIR_SAMPLE") {
            std::fs::copy(sample, out).unwrap();
        } else {
            numbered_packet(out, &[(460, 584); 3]);
        }
    });
    let doc = app.doc();
    let path = app._dir.path().join("width.toml");
    app.prev.settings_path = Some(path.clone());
    for margin in [WidthMargins::Edge, WidthMargins::Small, WidthMargins::Wide, WidthMargins::ExtraWide] {
        app.deliver(vec![Message::WidthMargins(margin)]);
        app.shortcut(Action::FitWidth);
        assert_eq!(Settings::load_from(&path).unwrap().width_margins, margin);
        let fitted = viewer(&app, doc).layout.zoom;
        let page = viewer(&app, doc).layout.page_area(0).unwrap();
        let expected = match margin {
            WidthMargins::Edge => 0.,
            WidthMargins::Small => 4.25,
            WidthMargins::Wide => 48.25,
            WidthMargins::ExtraWide => 96.25,
        };
        assert!((page.x - expected).abs() < 0.01);
        for factor in [1.08, 0.998, 1.08, 0.95] {
            app.deliver(vec![Message::Pdf(doc, pdf_window::Message::Viewer(
                PdfMessage::Zoom(Zoom::To(fitted * factor)),
            ))]);
            app.settle(vec![]);
            app.pointer = mouse::Cursor::Available(iced::Point::new(230., 335.));
            app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: -58., y: 0. },
            })]);
            let v = viewer(&app, doc);
            assert_eq!(v.view.x > 0., factor > 1., "{margin:?} {factor} {:?}", v.view);
            assert_eq!(v.layout.content.width > v.view.width, factor > 1.);
        }
    }
}

#[test]
fn paired_pdfs_reject_text_over_the_other_document_and_accept_it_on_the_active_page() {
    use prev::dnd::DragEvent;
    let mut app = named_fixture(1100., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Grading.pdf", &[(540, 790); 5]);
    app.shortcut(Action::CompareTabs);
    // Drag destinations use the canvas bounds recorded at draw time.
    let _ = reading_image(&mut app, false);
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(20711);
    for x in [200., 550., 815.] {
        let drop = DragEvent::Dropped {
            surface: 20711, x, y: 340., mime: "text/plain".into(),
            data: b"Check units".to_vec(), action: prev::drag::Action::Copy,
        };
        app.deliver(vec![Message::External(crate::External::Drag(drop))]);
        finish(&mut app);
        assert_eq!(app.doc(), b);
        assert_eq!(app.prev.save_state(a), SaveState::Saved);
        let changed = app.prev.save_state(b) != SaveState::Saved
            || app.pdf().is_typing() || app.pdf().edits() != 0;
        assert_eq!(changed, x > 600., "drop at {x} on the window");
    }
}

#[test]
fn paired_pdfs_reject_a_page_move_outside_the_active_canvas_without_removing_the_source() {
    use prev::dnd::DragEvent;
    let mut app = named_fixture(1100., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Grading.pdf", &[(540, 790); 5]);
    app.shortcut(Action::CompareTabs);
    // Drag destinations use the canvas bounds recorded at draw time.
    let _ = reading_image(&mut app, false);
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(20712);
    let page = app._dir.path().join("moving.pdf");
    numbered_packet(&page, &[(612, 792)]);
    app.prev.drag_origin = Some(a);
    app.prev.pdf_mut(a).unwrap().set_outgoing_pages(vec![0]);
    let action = prev::drag::Action::Move;
    for drag in [
        DragEvent::Dropped { surface: 20712, x: 200., y: 340.,
            mime: prev::paste::PAGES_TYPE.into(), data: std::fs::read(page).unwrap(), action },
        DragEvent::SourceEnded { action: Some(action) },
    ] {
        app.deliver(vec![Message::External(crate::External::Drag(drag))]);
    }
    finish(&mut app);
    assert_eq!(viewer(&app, a).page_count(), 12);
    assert_eq!(viewer(&app, b).page_count(), 5);
    for doc in [a, b] {
        assert_eq!(app.prev.pdf_mut(doc).unwrap().edits(), 0);
    }
}

#[test]
fn paired_pdfs_restore_the_drawn_position_when_switching_back_without_resizing() {
    let mut app = named_fixture(1100., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Grading.pdf", &[(540, 790); 9]);
    app.shortcut(Action::CompareTabs);
    turn(&mut app, 0.75, -120.);
    for (doc, x) in [(a, 0.75), (b, 0.25), (a, 0.75), (b, 0.25)] {
        app.shortcut(Action::NextTab);
        assert_eq!(app.doc(), doc);
        let mut views: Vec<_> = app.scrollers().into_iter()
            .filter(|(rect, contents, _)| rect.height>350. && contents.height > rect.height)
            .collect();
        views.sort_by(|a,b| a.0.x.total_cmp(&b.0.x));
        assert_eq!(views.len(), 2, "{views:?}");
        for (id, (bounds, _, scroll)) in [a, b].into_iter().zip(views) {
            let view = viewer(&app, id).view;
            assert!((scroll.y - view.y).abs() < 1.,
                "drawn {scroll:?}, document {view:?} at {bounds:?}");
        }
        turn(&mut app, x, -1130.);
    }
}

#[test]
fn paired_pdfs_use_each_panes_width_for_horizontal_input_at_ordinary_zooms() {
    use prev::pdf::viewer::{PdfMessage, Zoom};
    use prev_store::settings::WidthMargins;
    let mut app = named_fixture(1130., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Grading.pdf", &[(540, 790); 5]);
    app.shortcut(Action::CompareTabs);
    for choice in [WidthMargins::Edge, WidthMargins::Small, WidthMargins::Wide, WidthMargins::ExtraWide] {
        app.deliver(vec![Message::WidthMargins(choice)]);
        for (id, other, x) in [(a, b, 250.), (b, a, 850.)] {
            app.deliver(vec![Message::Pdf(id, pdf_window::Message::Viewer(
                PdfMessage::Zoom(Zoom::FitWidth),
            ))]);
            app.settle(vec![]);
            let fit = viewer(&app, id).layout.zoom;
            let other_x = viewer(&app, other).view.x;
            for factor in [1.08, 0.998, 1.08, 0.96] {
                app.deliver(vec![Message::Pdf(id, pdf_window::Message::Viewer(
                    PdfMessage::Zoom(Zoom::To(fit * factor)),
                ))]);
                app.settle(vec![]);
                app.pointer = mouse::Cursor::Available(iced::Point::new(x, 335.));
                app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: -58., y: 0. },
                })]);
                let v = viewer(&app, id);
                assert_eq!(v.view.x > 0., factor > 1., "{choice:?} {x} {factor} {:?}", v.view);
                assert_eq!(v.layout.content.width > v.view.width, factor > 1.);
                assert_eq!(viewer(&app, other).view.x, other_x);
                assert_eq!(app.doc(), b);
            }
        }
    }
}

fn return_to_unfinished_favorite(switch_tabs: bool) {
    use pdf_window::{FavoriteEvent as F, Message as P};
    use prev_store::settings::{FavoriteStyle, MarkupItem};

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
        assert_eq!(app.doc(), key);
        assert!(!app.pdf().is_customizing());
        app.shortcut(Action::PreviousTab);
    } else {
        let size = Size::new(480., 414.);
        app.deliver(vec![Message::Resized(app.id, size)]);
        app.frame(TITLE_BAR, size, false);
    }
    assert_eq!(app.doc(), paper);
    assert!(app.prev.settings.toolbar_favorites.is_empty());
    assert!(app.pdf().is_typing(), "the unsaved favorite was dismissed");
    app.deliver(vec![Message::Pdf(paper, P::Favorite(F::Save))]);
    finish(&mut app);
    let favorites = &app.prev.settings.toolbar_favorites;
    assert_eq!(favorites.len(), 1);
    assert_eq!(favorites[0].name, "Evidence");
    assert!(matches!(&favorites[0].style, FavoriteStyle::Text { text, .. }
        if text == "Which line supports this?"));
    app.shortcut(Action::Escape);
    assert!(!app.pdf().is_customizing());
}

#[test]
fn favorite_draft_survives_switching_tabs() {
    return_to_unfinished_favorite(true);
}

#[test]
fn favorite_draft_survives_narrowing_the_window() {
    return_to_unfinished_favorite(false);
}

#[test]
fn ui_invariant_wave_one_linked_distance_speed_locks_and_independent_ends() {
    use prev::ui::reading::controls::Control::*;
    use prev_store::settings::{LinkedScrollMode, ScrollSpeed};
    let mut app = named_fixture(1120., "Answer key.pdf");
    app.prev.settings_path = Some(app._dir.path().join("motion.toml"));
    let a = app.doc();
    let b = add(&mut app, "Tall paper.pdf", &[(480, 1250); 12]);
    app.shortcut(Action::CompareTabs);
    app.shortcut(Action::ZoomIn);
    app.shortcut(Action::LinkScrolling);
    let ys = |app: &App| [a, b].map(|id| viewer(app, id).view.y);
    assert_ne!(viewer(&app, a).layout.zoom, viewer(&app, b).layout.zoom);
    assert_ne!(
        viewer(&app, a).layout.page_area(0).unwrap().height,
        viewer(&app, b).layout.page_area(0).unwrap().height
    );
    for (pane, speed, expected) in [
        (0.75, ScrollSpeed::Normal, 100.),
        (0.25, ScrollSpeed::Slow, 65.),
        (0.75, ScrollSpeed::Fast, 150.),
    ] {
        app.shortcut(Action::Reading(Speed(speed)));
        let before = ys(&app);
        turn(&mut app, pane, -100.);
        for (y, start) in ys(&app).into_iter().zip(before) {
            assert!(
                (y - start - expected).abs() < 0.1,
                "{speed:?} {start} -> {y}"
            );
        }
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
    // Match Page Position reanchors when selected, without jumping.
    turn(&mut app, 0.75, 400.);
    let before = ys(&app);
    app.shortcut(Action::Reading(Link(LinkedScrollMode::MatchPagePosition)));
    assert_eq!(ys(&app), before);
    turn(&mut app, 0.75, 30.);
    assert!((ys(&app)[0] - before[0] + 45.).abs() > 1.);
    assert!(ys(&app)[0] < before[0]);
}

#[test]
fn ui_invariant_wish_220_split_menu_preserves_the_active_pdf_across_swaps() {
    let mut app = named_fixture(1120., "Key.pdf");
    let a = app.doc();
    let b = add(&mut app, "Answer.pdf", &[(530, 690); 7]);
    let choose = |app: &mut App, label: &str| {
        app.deliver(vec![Message::Pdf(
            b,
            P::Overflow(Some(pdf_window::Bar::Main)),
        )]);
        app.settle(vec![]);
        toolbar_click_label(app, "Split View");
        toolbar_click_label(app, label);
        assert_eq!(app.doc(), b);
    };
    choose(&mut app, "Side by Side");
    let ticket = app.prev.windows[&app.id]
        .choosing()
        .expect("empty pane")
        .ticket;
    assert!(label_bounds(&mut app, "Link Scrolling").is_some());
    dispatch_real_escape(&mut app);
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Tab(a))]);
    finish(&mut app);
    assert_eq!(
        app.prev.windows[&app.id].pair().and_then(|p| p.other(b)),
        Some(a)
    );
    choose(&mut app, "Link Scrolling");
    assert!(app.prev.menu_state().linked);
    let was_left = app.prev.windows[&app.id]
        .comparison(app.id)
        .unwrap()
        .left_active;
    choose(&mut app, "Swap Sides");
    let pair = app.prev.windows[&app.id].comparison(app.id).unwrap();
    assert_eq!(pair.left_active, !was_left);
    assert!(pair.linked);
    drop(pair);
    choose(&mut app, "Side by Side");
    assert!(app.prev.windows[&app.id].pair().is_none());
    assert!(!app.pdf().split_view_active());
}

#[test]
fn ui_invariant_wish_224_blank_split_is_not_a_tab_in_any_reader() {
    use prev_store::settings::SplitOrientation::Horizontal;
    for (i, mut app) in [
        fixture(1080.),
        markdown_app(1080.),
        photo_app(1080.),
        svg_app(1080.),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = app.doc();
        let before = app.prev.all_docs();
        app.prev.settings_path = Some(app._dir.path().join("split.toml"));
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::ToggleSplitView,
        ))]);
        app.settle(vec![]);
        finish(&mut app);
        let c = app.prev.windows[&app.id].choosing().unwrap();
        assert_eq!(c.ticket.owner, owner);
        assert_eq!(app.prev.all_docs(), before);
        let plus = label_bounds(&mut app, "+").unwrap();
        assert!(plus.center_x() > app.size.width * 0.7, "{i}: {plus:?}");
        let _ = reading_image(&mut app, false);
        let bounds = app.prev.windows[&app.id].companion_bounds.get();
        assert!(bounds.contains(plus.center()));
        assert_eq!(app.doc(), owner);
        if let Some(img) = app.prev.images_mut(owner) {
            assert!(
                (img.view_rect().2 - bounds.width).abs() < 2.,
                "{:?} {bounds:?}",
                img.view_rect()
            );
        }
        toolbar_click(&mut app, plus.center());
        for name in [
            "Open Tabs",
            "This Document Again",
            "Recent Files",
            "Open File…",
        ] {
            assert!(label_bounds(&mut app, name).is_some(), "{i} missing {name}");
        }
        toolbar_click_label(&mut app, "Cancel");
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::SplitOrientation(Horizontal),
        ))]);
        finish(&mut app);
        assert_eq!(app.prev.menu_state().split_active, Some(Horizontal));
        assert!(label_bounds(&mut app, "+").unwrap().center_y() > app.size.height * 0.65);
        let _ = reading_image(&mut app, false);
        let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
        for drag in [
            ui::resize::Drag::Started,
            ui::resize::Drag::Moved(-65.),
            ui::resize::Drag::Ended,
        ] {
            app.deliver(vec![Message::Choose(ticket, paired::Choice::Resize(drag))]);
        }
        let _ = reading_image(&mut app, false);
        assert!(
            app.prev.windows[&app.id].companion_bounds.get().height
                > (app.size.height - 54.) * 0.54
        );
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::SwapSides,
        ))]);
        finish(&mut app);
        assert!(label_bounds(&mut app, "+").unwrap().center_y() < app.size.height * 0.5);
        toolbar_click_label(&mut app, "Cancel");
        assert!(app.prev.windows[&app.id].comparison_state.is_none());
        assert_eq!(app.doc(), owner);
        assert_eq!(app.prev.all_docs(), before);
        show_again(&mut app);
        assert_eq!(app.prev.menu_state().split_active, Some(Horizontal));
        assert!(app.prev.windows[&app.id].comparison_state.is_none());
        assert_eq!(app.prev.all_docs(), before);
    }
}

#[test]
fn ui_invariant_wish_224_blank_split_accepts_a_chosen_tab_or_drag_without_selecting_on_press() {
    let mut app = named_fixture(1120., "Rubric.pdf");
    let other = app.doc();
    let owner = add(&mut app, "Exam.pdf", &[(540, 790); 4]);
    app.deliver(vec![Message::Pdf(
        owner,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    app.settle(vec![]);
    toolbar_click_label(&mut app, "Split View");
    toolbar_click_label(&mut app, "Side by Side");
    assert!(app.prev.windows[&app.id].choosing().is_some());
    let _ = reading_image(&mut app, false);
    let row = app.prev.windows[&app.id].strip.bounds.get().unwrap();
    let start = iced::Point::new(row.x + row.width * 0.22, row.y + 15.);
    let target = app.prev.windows[&app.id].companion_bounds.get().center();
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert_eq!(app.doc(), owner);
    move_pointer(&mut app, target);
    assert_eq!(app.doc(), owner);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    assert_eq!(
        app.prev.windows[&app.id]
            .pair()
            .and_then(|p| p.other(owner)),
        Some(other)
    );
    assert_eq!(app.doc(), owner);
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
        app.prev.windows[&app.id]
            .pair()
            .and_then(|p| p.other(owner)),
        Some(other)
    );
    assert_eq!(app.doc(), owner);
    app.prev.settings_path = Some(app._dir.path().join("split.toml"));
    app.shortcut(Action::SplitOrientation(
        prev_store::settings::SplitOrientation::Horizontal,
    ));
    finish(&mut app);
    let panes = app.scrollers();
    assert!(
        panes.iter().any(|(r, _, _)| r.y > 350. && r.width > 950.),
        "{panes:?}"
    );
    assert_eq!(app.doc(), owner);
}

#[test]
fn ui_invariant_wish_224_finder_and_filename_payloads_fill_only_the_current_invitation() {
    use prev::dnd::{DragEvent, URI_LIST_MIME};
    let mut app = named_fixture(1120., "Owner.pdf");
    app.prev.windows.get_mut(&app.id).unwrap().surface = Some(224);
    let owner = app.doc();
    let dir = app._dir.path().to_owned();
    std::fs::write(dir.join("Read.md"), "# Notes\n\nSample").unwrap();
    std::fs::write(dir.join("Diagram.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><rect width="80" height="80" fill="red"/></svg>"#).unwrap();
    ::image::RgbaImage::from_pixel(30, 40, ::image::Rgba([20u8, 70, 120, 255]))
        .save(dir.join("Image.png"))
        .unwrap();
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
        let at = app.prev.windows[&app.id].companion_bounds.get().center();
        let data = prev::drag::file_data(&path)
            .into_iter()
            .find(|(mime, _)| mime == URI_LIST_MIME)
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
        let other = app.prev.windows[&app.id]
            .pair()
            .and_then(|p| p.other(owner))
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(app.prev.tab(other).unwrap().content.title(), name);
        assert_eq!(app.doc(), owner);
        assert_eq!(app.prev.windows.len(), 1);
        assert_eq!(viewer(&app, owner).page_count(), 12);
        app.shortcut(Action::ToggleSplitView);
    }
    assert_eq!(
        app.prev.all_docs().len(),
        5,
        "a dragged filename reuses its live tab"
    );
    app.shortcut(Action::ToggleSplitView);
    let stale = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.shortcut(Action::ToggleSplitView);
    app.shortcut(Action::ToggleSplitView);
    app.deliver(vec![Message::Choose(
        stale,
        paired::Choice::Files(Ok(vec![dir.join("Other.pdf")])),
    )]);
    finish(&mut app);
    assert!(app.prev.windows[&app.id].choosing().is_some());
    let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(
        ticket,
        paired::Choice::Files(Ok(vec![dir.join("Other.pdf")])),
    )]);
    finish(&mut app);
    assert!(app.prev.windows[&app.id].pair().is_some());
    assert_eq!(app.doc(), owner);
}

#[test]
fn ui_invariant_wish_224_recent_markdown_and_mixed_pane_activation_keep_one_command_target() {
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
    let md = app.prev.windows[&app.id]
        .pair()
        .unwrap()
        .other(owner)
        .unwrap();
    assert_eq!(app.doc(), owner);
    assert!(app.prev.menu_state().pages);
    assert!(app.prev.menu_state().split_active.is_some());
    toolbar_click(&mut app, iced::Point::new(105., 27.));
    toolbar_click_label(&mut app, "Link Scrolling");
    assert!(app.prev.menu_state().linked);
    dispatch_real_escape(&mut app);
    let start = viewer(&app, owner).view.y;
    turn(&mut app, 0.75, -48.);
    assert!(viewer(&app, owner).view.y > start);
    app.shortcut(Action::LinkScrolling);
    assert!(!app.prev.menu_state().linked);
    assert!(app.prev.markdown_mut(md).unwrap().has_content());
    let _ = reading_image(&mut app, false);
    let bounds = app.prev.windows[&app.id].companion_bounds.get();
    let before = viewer(&app, owner).view.y;
    let rail = iced::Point::new(bounds.x + 7., bounds.center_y());
    toolbar_click(&mut app, rail);
    app.settle(vec![]);
    assert!(
        app.scrollers()
            .iter()
            .any(|(r, _, offset)| r.x >= bounds.x && offset.y > 100.)
    );
    assert_eq!(app.doc(), owner);
    assert_eq!(viewer(&app, owner).view.y, before);
    toolbar_click(&mut app, bounds.center());
    finish(&mut app);
    assert_eq!(app.doc(), md);
    assert!(!app.prev.menu_state().pages);
    assert_eq!(app.prev.markdown_mut(md).unwrap().path(), other);
    assert_eq!(
        app.prev.windows[&app.id].pair().unwrap().other(md),
        Some(owner)
    );
    app.shortcut(Action::SwapSides);
    app.settle(vec![]);
    assert_eq!(app.doc(), md);
    click_split(&mut app);
    assert_eq!(app.doc(), md);
    assert!(app.prev.windows[&app.id].comparison_state.is_none());
}

#[test]
fn ui_invariant_wish_224_split_preserves_the_reading_place() {
    let mut app = fixture(1080.);
    app.wheel(-2540.);
    let doc = app.doc();
    let page = viewer(&app, doc).current;
    assert!(page > 0);
    app.shortcut(Action::ToggleSplitView);
    finish(&mut app);
    assert_eq!(viewer(&app, doc).current, page);
    click_split(&mut app);
    finish(&mut app);
    assert_eq!(viewer(&app, doc).current, page);
}

#[test]
fn ui_invariant_wish_224_full_screen_can_fill_a_vacancy_without_detaching_a_window() {
    let mut app = named_fixture(1120., "Rubric.pdf");
    let other = app.doc();
    let owner = add(&mut app, "Exam.pdf", &[(540, 790); 4]);
    app.frame(0., Size::new(1180., 820.), true);
    app.shortcut(Action::ToggleSplitView);
    let _ = reading_image(&mut app, true);
    let row = app.prev.windows[&app.id].strip.bounds.get().unwrap();
    let start = iced::Point::new(row.x + row.width * 0.22, row.y + 15.);
    let target = app.prev.windows[&app.id].companion_bounds.get().center();
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(&mut app, target);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    assert_eq!(app.prev.windows.len(), 1);
    assert_eq!(app.doc(), owner);
    assert_eq!(
        app.prev.windows[&app.id]
            .pair()
            .and_then(|p| p.other(owner)),
        Some(other)
    );
}

fn click_split(app: &mut App) {
    let at = iced::Point::new(105., 27.);
    toolbar_click(app, at);
    let layout = match app.prev.menu_state().split_active.unwrap() {
        prev_store::settings::SplitOrientation::Vertical => "Side by Side",
        prev_store::settings::SplitOrientation::Horizontal => "Top & Bottom",
    };
    toolbar_click_label(app, layout);
    app.settle(vec![]);
}

mod positions;
mod rates;

#[test]
fn paired_pdfs_use_the_uninterrupted_viewport_and_close_without_changing_the_active_file() {
    let mut app = named_fixture(1120., "Answer key.pdf");
    let key = app.doc();
    let paper = add(&mut app, "Student.pdf", &[(530, 690); 8]);
    let full = viewer(&app, paper).view.height;
    app.shortcut(Action::CompareTabs);
    for id in [key, paper] {
        assert_eq!(
            viewer(&app, id).view.height,
            full,
            "a secondary toolbar took reading space"
        );
    }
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
        let buttons: Vec<_> = geo
            .texts
            .iter()
            .filter(|(s, r)| s == "×" && r.y > 55.)
            .collect();
        assert!(buttons.is_empty());
        click_split(&mut app);
        app.settle(vec![]);
        assert_eq!(app.doc(), paper);
        assert!(app.prev.windows[&app.id].pair().is_none(), "Laser={laser}");
        assert_eq!(app.prev.windows[&app.id].tabs.len(), 2);
        assert_eq!(app.prev.save_state(key), SaveState::Saved);
        assert_eq!(app.prev.save_state(paper), SaveState::Saved);
    }
}

#[test]
fn ui_invariant_split_reference_toolbar_exits_under_laser_in_every_reader() {
    for mut app in [
        fixture(1080.),
        markdown_app(1080.),
        photo_app(1080.),
        svg_app(1080.),
    ] {
        app.shortcut(Action::SplitOrientation(
            prev_store::settings::SplitOrientation::Vertical,
        ));
        let ticket = app.prev.windows[&app.id].choosing().unwrap().ticket;
        app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
        app.settle(vec![]);
        finish(&mut app);
        assert!(app.prev.menu_state().split_active.is_some());
        app.shortcut(Action::LaserPointer);
        let _ = reading_image(&mut app, false);
        assert!(label_bounds(&mut app, "×").is_none());
        click_split(&mut app);
        app.settle(vec![]);
        assert_eq!(app.prev.menu_state().split_active, None);
    }
}

#[test]
fn ui_invariant_split_toolbar_tracks_tab_swap_and_peer_close() {
    use prev_store::settings::SplitOrientation::{Horizontal, Vertical};
    let mut app = named_fixture(1120., "Rubric.pdf");
    let a = app.doc();
    let b = add(&mut app, "Answer.pdf", &[(530, 690); 7]);
    let verify = |app: &mut App, expected| {
        app.settle(vec![]);
        assert_eq!(app.prev.menu_state().split_active, expected);
        assert_eq!(app.pdf().active_split(), expected);
        app.pointer = mouse::Cursor::Unavailable;
        let img = reading_image(app, false);
        let tile = (188..240)
            .any(|x| (22..80).any(|y| img.get_pixel(x, y).0 == [230, 223, 213, 255]));
        assert_eq!(tile, expected.is_some(), "Split View pressed state");
    };
    verify(&mut app, None);
    app.shortcut(Action::ToggleSplitView);
    verify(&mut app, Some(Vertical));
    let choose = app.prev.windows[&app.id].choosing().unwrap().ticket;
    app.deliver(vec![Message::Choose(choose, paired::Choice::Tab(a))]);
    finish(&mut app);
    verify(&mut app, Some(Vertical));
    app.shortcut(Action::SwapSides);
    app.shortcut(Action::PreviousTab);
    assert_eq!(app.doc(), a);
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
}

#[test]
fn ui_invariant_off_target_page_moves_require_a_visible_destination() {
    use prev::dnd::{DragEvent, DragPayloadInfo};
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
        let (origin, index) = if where_to == "reorder" { (b, 4) } else { (a, 0) };
        app.prev.drag_origin = Some(origin);
        app.prev.control = where_to.starts_with("control");
        app.prev.pdf_mut(origin).unwrap().set_outgoing_pages(vec![index]);
        let send = |app: &mut App, event| {
            let task = app
                .prev
                .handle_surface_drag(event, surface, DragPayloadInfo::default());
            app.absorb(task);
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
            assert!(label_bounds(&mut app, "Add to This PDF").is_some());
            assert!(label_bounds(&mut app, "Open in New Tab").is_none());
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
            for doc in [a, b] {
                assert_eq!(app.prev.pdf_mut(doc).unwrap().edits(), 0, "{where_to}");
            }
        } else if where_to.contains("gap") {
            assert_eq!(printed_numbers(&app), [1, 1, 2, 3, 4, 5]);
        } else {
            assert_eq!(printed_numbers(&app), [1, 2, 3, 4, 5, 1]);
        }
    }
}
