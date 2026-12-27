//! Linked scroll rates across paired PDFs, same-file splits, photos, Markdown,
//! and split rails.
use super::*;
use prev::ui::reading::controls::{
    Control,
    Pane::*,
    Rate::{self, *},
};
use prev_store::settings::{
    LinkedScrollMode, ScrollSpeed,
    SplitOrientation::{Horizontal, Vertical},
};

fn two_tabs() -> (App, [DocId; 2]) {
    let mut app = named_fixture(1120., "Text.pdf");
    app.prev.settings_path = Some(app._dir.path().join("motion.toml"));
    let left = app.doc();
    let right = add(&mut app, "Notes.pdf", &[(502, 672); 14]);
    app.shortcut(Action::CompareTabs);
    app.shortcut(Action::LinkScrolling);
    assert!(app.prev.menu_state().linked);
    (app, [left, right])
}

fn rates(app: &mut App, left: Rate, right: Rate) {
    for (pane, rate) in [(First, left), (Second, right)] {
        app.shortcut(Action::Reading(Control::PaneSpeed(pane, rate)));
        assert!(
            app.prev
                .menu_state()
                .reading
                .selected(Control::PaneSpeed(pane, rate))
        );
    }
}

fn check_delta(before: [f32; 2], after: [f32; 2], expected: [f32; 2]) {
    for i in 0..2 {
        assert!(
            (after[i] - before[i] - expected[i]).abs() < 0.2,
            "pane {i}: {before:?} -> {after:?}, expected {expected:?}"
        );
    }
}

fn offsets(app: &mut App) -> [f32; 2] {
    let mut pages: Vec<_> = app
        .scrollers()
        .into_iter()
        .filter(|(b, c, _)| b.height > 120. && c.height > b.height + 100.)
        .collect();
    pages.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    assert_eq!(pages.len(), 2, "{pages:?}");
    [pages[0].2.y, pages[1].2.y]
}

#[test]
fn pane_rates_presets_clamping_alignment_and_bidirectional_splits() {
    // 1. All presets in both directions, fast speed, swap, unlink/relink, reset on close.
    let (mut app, docs) = two_tabs();
    let y = |a: &App| docs.map(|id| viewer(a, id).view.y);
    for (left, right) in [
        (One, Half),
        (One, OneAndHalf),
        (ThreeQuarters, OneAndQuarter),
        (Half, Double),
    ] {
        let before = y(&app);
        rates(&mut app, left, right);
        assert_eq!(before, y(&app));
        for pane in [0.25, 0.75] {
            let before = y(&app);
            turn(&mut app, pane, -80.);
            let after = y(&app);
            check_delta(
                before,
                after,
                [80. * left.multiplier(), 80. * right.multiplier()],
            );
            for _ in 0..3 {
                app.settle(vec![]);
            }
            assert_eq!(y(&app), after);
            check_delta(after, offsets(&mut app), [0., 0.]);
            assert_eq!(app.doc(), docs[1]);
        }
    }
    app.shortcut(Action::Reading(Control::Speed(ScrollSpeed::Fast)));
    let before = y(&app);
    turn(&mut app, 0.25, -40.);
    check_delta(before, y(&app), [30., 120.]);
    app.shortcut(Action::SwapSides);
    let after = y(&app);
    assert_eq!(app.prev.menu_state().reading.linked.rates, [Double, Half]);
    turn(&mut app, 0.75, -40.);
    check_delta(after, y(&app), [30., 120.]);
    app.shortcut(Action::LinkScrolling);
    let before = y(&app);
    turn(&mut app, 0.25, -40.);
    check_delta(before, y(&app), [0., 60.]);
    app.shortcut(Action::LinkScrolling);
    assert_eq!(app.prev.menu_state().reading.linked.rates, [Double, Half]);
    app.shortcut(Action::ToggleSplitView);
    assert_eq!(app.prev.menu_state().reading.linked, Default::default());
    assert_eq!(app.prev.settings.scroll_speed, ScrollSpeed::Fast);
    app.shortcut(Action::PreviousTab);
    assert_eq!(app.prev.menu_state().reading.linked, Default::default());

    // 2. Clamping leader and follower without reversal debt, plus vertical lock/unlock.
    let (mut app, docs) = two_tabs();
    let y = |a: &App| docs.map(|id| viewer(a, id).view.y);
    let ends = docs.map(|id| {
        let v = viewer(&app, id);
        v.layout.content.height - v.view.height
    });
    rates(&mut app, One, Half);
    turn(&mut app, 0.25, -50000.);
    check_delta([0., 0.], y(&app), [ends[0], (ends[0] * 0.5).min(ends[1])]);
    for (pane, dy, exp) in [(0.25, 20., [-20., -10.]), (0.25, -400., [20., 10.])] {
        let before = y(&app);
        turn(&mut app, pane, dy);
        check_delta(before, y(&app), exp);
    }
    turn(&mut app, 0.75, -50000.);
    check_delta(ends, y(&app), [0., 0.]);
    let before = y(&app);
    turn(&mut app, 0.75, 80.);
    check_delta(before, y(&app), [-80., -40.]);
    app.shortcut(Action::Reading(Control::Vertical));
    let before = y(&app);
    turn(&mut app, 0.25, 60.);
    check_delta(before, y(&app), [-60., 0.]);
    app.shortcut(Action::Reading(Control::Unlock));
    let before = y(&app);
    turn(&mut app, 0.25, 60.);
    check_delta(before, y(&app), [-60., -30.]);

    // 3. Aligned scrolling scales by page size and rebases on rate change.
    let (mut app, docs) = two_tabs();
    let y = |a: &App| docs.map(|id| viewer(a, id).view.y);
    let spans = docs.map(|id| {
        let l = &viewer(&app, id).layout;
        l.page_area(1).unwrap().y - l.page_area(0).unwrap().y
    });
    app.shortcut(Action::Reading(Control::Link(
        LinkedScrollMode::MatchPagePosition,
    )));
    for rate in [Half, OneAndHalf] {
        let before = y(&app);
        rates(&mut app, One, rate);
        turn(&mut app, 0.25, -60.);
        check_delta(
            before,
            y(&app),
            [60., 60. * rate.multiplier() * spans[1] / spans[0]],
        );
        turn(&mut app, 0.75, 60. * spans[1] / spans[0]);
        check_delta(before, y(&app), [0., 0.]);
    }

    // 4. Same-file reference split in PDF and Markdown is bidirectional across swaps.
    let mut md = App::open_with(
        "Long notes.md",
        |p| std::fs::write(p, "# A page\n\nOne example to read.\n\n".repeat(70)).unwrap(),
        held,
    );
    md.frame(TITLE_BAR, Size::new(1120., 700.), false);
    finish(&mut md);
    for mut app in [fixture(1120.), md] {
        app.shortcut(Action::SplitOrientation(Vertical));
        let ticket = app.window().choosing().unwrap().ticket;
        app.send(Message::Choose(ticket, paired::Choice::Again));
        finish(&mut app);
        app.shortcut(Action::LinkScrolling);
        assert!(app.prev.menu_state().linked);
        rates(&mut app, One, OneAndHalf);
        for pane in [0.25, 0.75] {
            let before = offsets(&mut app);
            turn(&mut app, pane, -64.);
            check_delta(before, offsets(&mut app), [64., 96.]);
        }
        let before = offsets(&mut app);
        app.shortcut(Action::SwapSides);
        finish(&mut app);
        check_delta([before[1], before[0]], offsets(&mut app), [0., 0.]);
        for x in [0.25, 0.75] {
            let before = offsets(&mut app);
            turn(&mut app, x, -64.);
            check_delta(before, offsets(&mut app), [96., 64.]);
        }
        app.shortcut(Action::ToggleSplitView);
        assert_eq!(app.prev.menu_state().reading.linked, Default::default());
    }
}

#[test]
fn ui_invariant_photo_link_and_repeated_document_divider_behavior() {
    use prev::image::canvas::CanvasEvent;
    use ui::resize::Drag;

    // Photo linked scroll respects per-pane rates.
    let mut photo = photo_app(1120.);
    show_again(&mut photo);
    let doc = photo.doc();
    photo.deliver(vec![
        Message::Image(doc, I::ZoomTo(8.)),
        Message::Image(
            doc,
            I::SplitCanvas(CanvasEvent::ZoomBy {
                factor: 6.,
                anchor: (20., 20.),
            }),
        ),
    ]);
    finish(&mut photo);
    photo.shortcut(Action::LinkScrolling);
    assert!(photo.prev.menu_state().linked);
    rates(&mut photo, Half, OneAndHalf);
    for pane in [0.25, 0.75] {
        let before = offsets(&mut photo);
        turn(&mut photo, pane, -40.);
        check_delta(before, offsets(&mut photo), [20., 60.]);
    }
    photo.shortcut(Action::ToggleSplitView);
    assert_eq!(photo.prev.menu_state().reading.linked, Default::default());

    // Repeated document fills chosen side and preserves divider across all 4 readers.
    for (i, mut app) in [
        fixture(1100.),
        markdown_app(1100.),
        photo_app(1100.),
        svg_app(1100.),
    ]
    .into_iter()
    .enumerate()
    {
        let doc = app.doc();
        app.shortcut(Action::SplitOrientation(Vertical));
        let ticket = app.window().choosing().unwrap().ticket;
        draw_only(&mut app, &reading_theme(false));
        for action in [
            paired::Choice::Swap,
            paired::Choice::Resize(Drag::Started),
            paired::Choice::Resize(Drag::Moved(-100.)),
            paired::Choice::Resize(Drag::Ended),
        ] {
            app.send(Message::Choose(ticket, action));
            draw_only(&mut app, &reading_theme(false));
        }
        let vacancy = app.window().companion_bounds.get();
        assert!(vacancy.x < 12. && vacancy.width < 500., "{i}: {vacancy:?}");
        app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
        finish(&mut app);
        assert!(
            app.prev.menu_state().enabled_for("swap-sides")
                && label_bounds(&mut app, "×").is_none()
        );
        assert_eq!(app.prev.menu_state().reading.pane, Second);
        app.deliver(vec![match i {
            0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(doc, M::More(true)),
            _ => Message::Image(doc, I::ToggleOverflow),
        }]);
        app.settle(vec![]);
        toolbar_click_label(&mut app, "Split View");
        toolbar_click_label(&mut app, "Swap Panes");
        finish(&mut app);
        assert!(label_bounds(&mut app, "Swap Panes").is_some());
        dispatch_real_escape(&mut app);
        assert!(
            label_bounds(&mut app, "Swap Panes").is_none() && label_bounds(&mut app, "×").is_none()
        );
        assert_eq!(app.prev.menu_state().reading.pane, First);
        click_split(&mut app);
        assert!(
            app.doc() == doc
                && app.prev.menu_state().split_active.is_none()
                && !app.prev.menu_state().enabled_for("swap-sides")
        );
    }
}

#[test]
fn ui_invariant_split_rails_own_one_document_and_rebase_linked_input() {
    use iced::Point;
    use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};
    use prev::ui::reading::reading_scroll::{Kind, rail, thumb_alpha};
    for orientation in [Vertical, Horizontal] {
        for kind in ["pair", "pdf", "md"] {
            let mut app = match kind {
                "pair" => two_tabs().0,
                "md" => {
                    let mut md = App::open_with(
                        "Two views.md",
                        |path| std::fs::write(path, "Example text here.\n\n".repeat(240)).unwrap(),
                        held,
                    );
                    md.frame(TITLE_BAR, Size::new(1120., 700.), false);
                    md
                }
                _ => fixture(1120.),
            };
            if kind != "pair" {
                show_again(&mut app);
                finish(&mut app);
                app.shortcut(Action::LinkScrolling);
            }
            if app.prev.menu_state().split_active != Some(orientation) {
                app.shortcut(Action::SplitOrientation(orientation));
            }
            finish(&mut app);
            assert!(app.prev.menu_state().linked);
            rates(&mut app, Half, Double);
            let owner = app.doc();
            let panes: Vec<_> = app
                .scrollers()
                .into_iter()
                .filter(|(b, c, _)| b.height > 120. && c.height > b.height + 100.)
                .map(|p| p.0)
                .collect();
            assert_eq!(panes.len(), 2);
            let a = panes[0];
            let point = |across: f32, along: f32| {
                if orientation == Vertical {
                    Point::new(a.x + a.width + 4. + across, a.y + along * a.height)
                } else {
                    Point::new(a.x + along * a.width, a.y + a.height + 4. + across)
                }
            };
            let ev = |a_app: &mut App, at, e| {
                a_app.pointer = mouse::Cursor::Available(at);
                a_app.settle(vec![Event::Mouse(e)]);
            };
            if kind == "pdf" {
                for b in panes.iter().skip(usize::from(orientation == Vertical)) {
                    let outer = Point::new(b.x + b.width - 6., b.y + 22.);
                    let end = Point::new(outer.x, b.center_y());
                    let before = offsets(&mut app);
                    ev(&mut app, outer, CursorMoved { position: outer });
                    ev(&mut app, outer, ButtonPressed(mouse::Button::Left));
                    ev(&mut app, end, CursorMoved { position: end });
                    ev(&mut app, end, ButtonReleased(mouse::Button::Left));
                    assert_eq!(before, offsets(&mut app));
                    assert_eq!(app.prev.menu_state().split_active, Some(orientation));
                }
                let seam = point(0., 0.5);
                ev(&mut app, seam, CursorMoved { position: seam });
                let frames = app.pass(&[Event::Window(window::Event::RedrawRequested(
                    Instant::now() + Duration::from_millis(150),
                ))]);
                app.deliver(frames);
                for dark in [false, true] {
                    let theme = cove_theme(dark);
                    let color = ui::blend(
                        rail(&theme, Kind::Sidebar, 0., false),
                        ui::reading::accent(&theme),
                        thumb_alpha(&theme, Kind::Sidebar, 0., false),
                    )
                    .into_rgba8();
                    let (width, _, pixels) = render_app_rgba(&mut app, theme);
                    for across in [-11., 11.] {
                        let p = point(across, 0.03);
                        let i = 4 * ((p.y * 2.) as usize * width as usize + (p.x * 2.) as usize);
                        assert!((0..3).all(|n| pixels[i + n].abs_diff(color[n]) <= 2));
                    }
                }
            }
            let hovered = app.scrollers();
            assert!(panes.iter().all(|b| hovered.iter().any(|(r, _, _)| r == b)));
            for pane in 0..2 {
                let start = point(if pane == 0 { -11. } else { 11. }, 0.03);
                let end = point(if pane == 0 { 95. } else { -95. }, 0.42);
                let before = offsets(&mut app);
                ev(&mut app, start, CursorMoved { position: start });
                assert_eq!(reading_cursor(&mut app), mouse::Interaction::Grab);
                ev(&mut app, start, ButtonPressed(mouse::Button::Left));
                ev(&mut app, end, CursorMoved { position: end });
                ev(
                    &mut app,
                    Point::new(-20., -20.),
                    ButtonReleased(mouse::Button::Left),
                );
                let after = offsets(&mut app);
                assert!(after[pane] > before[pane] + 50. && after[1 - pane] == before[1 - pane]);
                assert!(app.doc() == owner && app.prev.menu_state().linked);
                let here = a.center();
                ev(&mut app, here, CursorMoved { position: here });
                assert_eq!(after, offsets(&mut app));
                ev(
                    &mut app,
                    here,
                    mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Pixels { x: 0., y: -40. },
                    },
                );
                check_delta(after, offsets(&mut app), [20., 80.]);
            }
            if kind == "pdf" && orientation == Horizontal {
                let before = offsets(&mut app);
                let b = panes[1];
                for (x, at_end) in [(b.x + b.width - 6., true), (b.x + 6., false)] {
                    let at = Point::new(x, b.y + 7.);
                    ev(&mut app, at, ButtonPressed(mouse::Button::Left));
                    ev(&mut app, at, ButtonReleased(mouse::Button::Left));
                    let (_, content, offset) = app
                        .scrollers()
                        .into_iter()
                        .find(|(r, _, _)| *r == b)
                        .unwrap();
                    let expected = if at_end {
                        content.height - b.height
                    } else {
                        0.
                    };
                    assert!((offset.y - expected).abs() <= 1. && offsets(&mut app)[0] == before[0]);
                }
            }
            let (start, end) = (point(0., 0.5), point(64., 0.5));
            let before = offsets(&mut app);
            ev(&mut app, start, ButtonPressed(mouse::Button::Left));
            ev(&mut app, end, CursorMoved { position: end });
            ev(&mut app, end, ButtonReleased(mouse::Button::Left));
            let resized = app
                .scrollers()
                .into_iter()
                .find(|(b, c, _)| b.height > 120. && c.height > b.height + 100.)
                .unwrap()
                .0;
            assert!(resized.width > a.width + 40. || resized.height > a.height + 40.);
            if orientation == Horizontal {
                check_delta(before, offsets(&mut app), [0., 0.]);
            }
        }
    }
}
