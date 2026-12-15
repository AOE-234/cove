//! Exercise document input and menu choices through real offscreen widgets.
use super::*;

#[test]
fn ui_invariant_wave_one_zoom_lock_consumes_command_wheel_and_laser_pinch() {
    use prev::ui::reading::controls::Control::*;
    let mut app = named_fixture(1024., "Lock test.pdf");
    app.wheel(-120.);
    app.shortcut(Action::Reading(Zoom));
    let id = app.doc();
    let z = app.pdf().viewer().unwrap().layout.zoom;
    let y = app.pdf().viewer().unwrap().view.y;
    for laser in [false, true] {
        app.deliver(vec![Message::Pdf(
            id,
            P::Laser(prev::pdf::window::laser::Event::SetActive(laser)),
        )]);
        app.pointer = mouse::Cursor::Available(iced::Point::new(420., 330.));
        let mods = |m| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
        app.settle(vec![
            mods(iced::keyboard::Modifiers::COMMAND),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y: -20. },
            }),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0., y: -1. },
            }),
            mods(iced::keyboard::Modifiers::empty()),
        ]);
        assert_eq!(
            (
                app.pdf().viewer().unwrap().layout.zoom,
                app.pdf().viewer().unwrap().view.y
            ),
            (z, y)
        );
        assert!(!inspect_geometry(&mut app).texts.iter().any(|(s, _)| s.contains("Unlock All")));
    }
    for action in [
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ActualSize,
        Action::ZoomToFit,
        Action::FitWidth,
    ] {
        app.shortcut(action);
        assert_eq!(app.pdf().viewer().unwrap().layout.zoom, z);
    }
    app.frame(TITLE_BAR, Size::new(750., 680.), false);
    assert_eq!(app.pdf().viewer().unwrap().layout.zoom, z);
    assert!(label_bounds(&mut app, "Unlock All").is_none());
    app.shortcut(Action::Reading(Unlock));
    assert!(!app.pdf().reading.locks.any());
    app.shortcut(Action::ZoomIn);
    assert!(app.pdf().viewer().unwrap().layout.zoom > z);
}

#[test]
fn ui_invariant_wave_one_markdown_and_photo_share_wheel_speed_and_locks() {
    use prev::ui::reading::controls::Control::*;
    use prev_store::settings::ScrollSpeed;
    let mut md = App::open_with(
        "Scrolling.md",
        |p| std::fs::write(p, SAMPLE_MD.repeat(16)).unwrap(),
        held,
    );
    finish(&mut md);
    let mut photo = photo_app(940.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ZoomTo(7.))]);
    photo.settle(vec![]);
    for app in [&mut md, &mut photo] {
        app.prev.settings_path = Some(app._dir.path().join("reading.toml"));
        app.shortcut(Action::Reading(Speed(ScrollSpeed::Fast)));
        let start = app.offset().y;
        app.wheel(-60.);
        assert!(
            (app.offset().y - start - 90.).abs() < 1.,
            "{start} -> {:?}",
            app.offset()
        );
        app.shortcut(Action::Reading(Vertical));
        app.shortcut(Action::Reading(Zoom));
        let before = app.scroller();
        app.wheel(-60.);
        app.shortcut(Action::ZoomIn);
        assert_eq!(app.scroller(), before);
        app.shortcut(Action::Reading(Unlock));
        app.wheel(40.);
        assert!((app.offset().y - start - 30.).abs() < 1.);
    }
}

#[test]
fn ui_invariant_wave_one_shift_diagonal_keyboard_and_queued_post_zoom_scroll() {
    use prev::ui::reading::controls::Control as C;
    use prev_store::settings::ScrollSpeed;
    let mut app = fixture(900.);
    app.prev.settings_path = Some(app._dir.path().join("wheel.toml"));
    app.shortcut(Action::Reading(C::Speed(ScrollSpeed::Fast)));
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(3.)));
    app.pointer = mouse::Cursor::Available(iced::Point::new(450., 290.));
    let mods = |m| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
    let wheel = |delta| Event::Mouse(mouse::Event::WheelScrolled { delta });
    let pixels = |x, y| wheel(mouse::ScrollDelta::Pixels { x, y });
    let mut messages = app.pass(&[
        mods(iced::keyboard::Modifiers::COMMAND),
        wheel(mouse::ScrollDelta::Lines { x: 0., y: 1. }),
        mods(iced::keyboard::Modifiers::empty()),
        pixels(-8., -20.),
    ]);
    let queued = messages.pop().expect("deferred scroll");
    assert!(matches!(
        &queued,
        Message::Pdf(_, P::Viewer(PdfMessage::ScrollBy { dx: 12., dy: 30. }))
    ));
    app.deliver(messages);
    let before = app.pdf().viewer().unwrap().view;
    app.deliver(vec![queued]);
    app.settle(vec![]);
    let after = app.pdf().viewer().unwrap().view;
    assert_eq!((after.x, after.y), (before.x + 12., before.y + 30.));
    app.shortcut(Action::Reading(C::Horizontal));
    let before = app.offset();
    // AppKit has already swapped the axes for a Shift-line scroll.
    let was_reduced = ui::motion::reduced();
    for reduced in [false, true] {
        ui::motion::set_reduced(reduced);
        let now = Instant::now();
        let mut events = vec![
            mods(iced::keyboard::Modifiers::SHIFT),
            wheel(mouse::ScrollDelta::Lines { x: -1., y: 0. }),
            mods(iced::keyboard::Modifiers::empty()),
        ];
        // Exercise the whole glide, even when every move is consumed.
        for i in 0..8 {
            events.push(Event::Window(iced::window::Event::RedrawRequested(
                now + Duration::from_millis(i * 80),
            )));
            let messages = app.pass(&events);
            app.deliver(messages);
            events.clear();
        }
        assert_eq!(app.offset(), before);
    }
    ui::motion::set_reduced(was_reduced);
    app.settle(vec![pixels(-30., -20.)]);
    assert_eq!(app.offset(), before + Vector::new(0., 30.));
    app.shortcut(Action::Reading(C::Vertical));
    let before = app.offset();
    for key in [
        iced::keyboard::key::Named::ArrowRight,
        iced::keyboard::key::Named::PageDown,
    ] {
        let task = app.prev.document_key(
            app.doc(),
            iced::keyboard::Key::Named(key),
            iced::keyboard::Modifiers::empty(),
        );
        app.absorb(task);
        app.settle(vec![]);
    }
    assert_eq!(app.offset(), before);
    app.shortcut(Action::Reading(C::Horizontal));
    app.settle(vec![pixels(-20., -30.)]);
    assert_eq!(app.offset(), before + Vector::new(30., 0.));
}

#[test]
fn ui_invariant_wave_one_speed_never_scales_thumb_drag_or_sidebar_wheels() {
    use prev::ui::reading::controls::Control as C;
    use prev_store::settings::ScrollSpeed;
    let drag = |speed, locked| {
        let mut app = fixture(920.);
        app.prev.settings_path = Some(app._dir.path().join("thumb.toml"));
        app.shortcut(Action::Reading(C::Speed(speed)));
        if locked {
            app.shortcut(Action::Reading(C::Vertical));
        }
        let b = app.scroller().0;
        let press = iced::Point::new(b.x + b.width - 7., b.y + 15.);
        let end = press + Vector::new(0., 87.);
        app.pointer = mouse::Cursor::Available(press);
        app.settle(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: press }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ]);
        app.pointer = mouse::Cursor::Available(end);
        app.settle(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: end }),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        let y = app.offset().y;
        app.shortcut(Action::Thumbnails);
        let sidebar = |app: &mut App| {
            app.scrollers()
                .into_iter()
                .find(|(b, c, _)| b.width < 380. && c.height > b.height + 100.)
                .unwrap()
        };
        let (bounds, _, start) = sidebar(&mut app);
        app.pointer = mouse::Cursor::Available(bounds.center());
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -64. },
        })]);
        assert_eq!(sidebar(&mut app).2.y, start.y + 64.);
        y
    };
    let normal = drag(ScrollSpeed::Normal, false);
    assert!(normal > 0.);
    assert_eq!(drag(ScrollSpeed::Fast, false), normal);
    assert_eq!(drag(ScrollSpeed::Slow, true), 0.);
}

#[test]
fn ui_invariant_wave_one_more_menu_clicks_and_native_state_agree() {
    use prev_store::settings::ScrollSpeed;
    for (index, mut app) in [
        fixture(1120.),
        markdown_app(1120.),
        photo_app(1120.),
        svg_app(1120.),
    ]
    .into_iter()
    .enumerate()
    {
        app.prev.settings_path = Some(app._dir.path().join("menu.toml"));
        app.frame(TITLE_BAR, Size::new(1120., 980.), false);
        let id = app.doc();
        let open = match index {
            0 => Message::Pdf(id, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(id, M::More(true)),
            _ => Message::Image(id, I::ToggleOverflow),
        };
        app.deliver(vec![open.clone()]);
        app.settle(vec![]);
        toolbar_click_label(
            &mut app,
            if index < 2 {
                "Page Layout"
            } else {
                "Image Display"
            },
        );
        toolbar_click_label(&mut app, "Fast");
        assert_eq!(app.prev.menu_state().reading.speed, ScrollSpeed::Fast);
        toolbar_click_label(&mut app, "Slow");
        assert_eq!(app.prev.menu_state().reading.speed, ScrollSpeed::Slow);
        if index < 2 {
            toolbar_click_label(&mut app, "Paper");
            for mode in ["Night", "Hearth", "Original"] {
                toolbar_click_label(&mut app, mode);
                assert!(label_bounds(&mut app, "Night").is_some());
            }
        } else {
            for choice in ["Actual Size", "Zoom to Fit", "Details", "Details"] {
                toolbar_click_label(&mut app, choice);
                assert!(label_bounds(&mut app, "Image Display").is_some());
            }
        }
        for _ in 0..2 {
            toolbar_click_label(&mut app, &prev::fl!("laser-pointer"));
            assert!(label_bounds(&mut app, "Reading Locks").is_some());
        }
        toolbar_click_label(&mut app, "Reading Locks");
        toolbar_click_label(&mut app, "Lock Zoom");
        toolbar_click_label(&mut app, "Lock Horizontal Scroll");
        toolbar_click_label(&mut app, "Lock Vertical Scroll");
        let state = app.prev.menu_state();
        assert!(state.reading.locks.zoom && state.reading.locks.vertical);
        assert_eq!(state.reading.locks.horizontal, index != 1);
        assert_eq!(state.enabled_for("lock-horizontal"), index != 1);
        assert!(state.enabled_for("unlock-all"));
        assert!(label_bounds(&mut app, "Unlock All").is_none());
        toolbar_click_label(&mut app, "Lock Zoom");
        toolbar_click_label(&mut app, "Lock Horizontal Scroll");
        toolbar_click_label(&mut app, "Lock Vertical Scroll");
        assert!(label_bounds(&mut app, "Lock Zoom").is_some());
        assert!(!app.prev.menu_state().reading.locks.any());
        dispatch_real_escape(&mut app);
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
        app.deliver(vec![open.clone()]);
        app.settle(vec![]);
        toolbar_click(&mut app, iced::Point::new(120., 310.));
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
        app.deliver(vec![open]);
        app.settle(vec![]);
        toolbar_click_label(&mut app, "Cove Tips");
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
    }
}

#[test]
fn ui_invariant_wave_one_edge_bounce_persists_and_settings_ignore_document_locks() {
    use prev::pdf::window::laser::Event as Laser;
    use prev::ui::reading::controls::Control as C;
    use prev_store::settings::ScrollSpeed;
    let mut app = fixture(1100.);
    let path = app._dir.path().join("wave-one.toml");
    app.prev.settings_path = Some(path.clone());
    app.shortcut(Action::LaserPointer);
    app.deliver(vec![Message::Pdf(app.doc(), P::Laser(Laser::Button))]);
    app.settle(vec![]);
    assert!(label_bounds(&mut app, "Edge Bounce").is_some());
    toolbar_click_label(&mut app, "Off");
    finish(&mut app);
    assert!(!app.prev.settings.laser_gravity);
    assert!(
        !prev_store::settings::Settings::load_from(&path)
            .unwrap()
            .laser_gravity
    );
    app.deliver(vec![Message::Pdf(app.doc(), P::Laser(Laser::CloseOptions))]);
    app.shortcut(Action::Reading(C::Vertical));
    app.shortcut(Action::Reading(C::Speed(ScrollSpeed::Fast)));
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = settings_view::SettingsTab::Appearance;
    app.frame(TITLE_BAR, Size::new(820., 420.), false);
    let settings = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .rfind(|(b, c, _)| c.height > b.height + 60.)
            .expect("scrollable Settings")
    };
    let (bounds, _, start) = settings(&mut app);
    app.pointer = mouse::Cursor::Available(bounds.center());
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: -60. },
    })]);
    assert_eq!(settings(&mut app).2.y, start.y + 60.);
}

#[test]
fn ui_invariant_wish_220_reading_defaults_and_nested_agents() {
    use prev_store::settings::{LinkedScrollMode, ScrollSpeed, Settings, WidthMargins};
    use settings_view::SettingsTab;
    let mut app = fixture(1000.);
    let path = app._dir.path().join("reading-defaults.toml");
    app.prev.settings_path = Some(path.clone());
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.frame(TITLE_BAR, Size::new(1000., 800.), false);
    let mut x = 0.;
    for tab in ["General", "Reading", "Appearance", "Assistant", "Storage"] {
        let bounds = label_bounds(&mut app, tab).unwrap_or_else(|| panic!("{tab}"));
        assert!(bounds.x > x);
        x = bounds.x;
    }
    assert!(label_bounds(&mut app, "Agents").is_none());
    assert_eq!(
        app.prev.settings.edge_split_delay,
        prev_store::settings::EdgeSplitDelay::BriefHold
    );
    toolbar_click_label(&mut app, "Instant");
    finish(&mut app);
    assert_eq!(
        Settings::load_from(&path).unwrap().edge_split_delay,
        prev_store::settings::EdgeSplitDelay::Instant
    );
    toolbar_click_label(&mut app, "Off");
    finish(&mut app);
    assert_eq!(
        Settings::load_from(&path).unwrap().edge_split_delay,
        prev_store::settings::EdgeSplitDelay::Off
    );
    toolbar_click_label(&mut app, "Brief hold");
    finish(&mut app);
    assert_eq!(
        Settings::load_from(&path).unwrap().edge_split_delay,
        prev_store::settings::EdgeSplitDelay::BriefHold
    );
    toolbar_click_label(&mut app, "Reading");
    assert_eq!(app.prev.settings_tab, SettingsTab::Reading);
    app.frame(TITLE_BAR, Size::new(420., 640.), false);
    assert_scene_text_enclosure(&mut app, "Narrow Reading defaults");
    let mut right = 0.;
    for label in ["Edge to Edge", "Small", "Wide", "Extra Wide"] {
        let b = label_bounds(&mut app, label).unwrap();
        assert!(b.x > right && b.height < 24., "{label}: {b:?}");
        right = b.x + b.width;
        assert!(right < app.size.width);
    }
    for tab in ["General", "Reading", "Appearance", "Assistant", "Storage"] {
        let b = label_bounds(&mut app, tab).unwrap();
        assert!(b.height < 24., "{tab}: {b:?}");
    }
    app.frame(TITLE_BAR, Size::new(1000., 800.), false);
    assert_scene_text_enclosure(&mut app, "Reading defaults");
    for label in ["Fast", "Keep Pages Aligned", "Wide", "Extra Wide"] {
        toolbar_click_label(&mut app, label);
    }
    let gravity = app.prev.settings.laser_gravity;
    let bounce = label_bounds(&mut app, "Laser Edge Bounce").unwrap();
    let switch = iced::Point::new(app.size.width / 2. + 216., bounce.center_y() + 10.);
    toolbar_click(&mut app, switch);
    finish(&mut app);
    let saved = Settings::load_from(&path).unwrap();
    assert_eq!(saved.scroll_speed, ScrollSpeed::Fast);
    assert_eq!(
        saved.linked_scroll_mode,
        LinkedScrollMode::MatchPagePosition
    );
    assert_eq!(saved.width_margins, WidthMargins::ExtraWide);
    assert_eq!(saved.laser_gravity, !gravity);
    assert_eq!(app.pdf().reading.speed, saved.scroll_speed);
    assert_eq!(app.pdf().reading.mode, saved.linked_scroll_mode);
    let option = "Recognize text in scanned pages";
    assert!(label_bounds(&mut app, option).is_none());
    toolbar_click_label(&mut app, "More reading options");
    assert!(label_bounds(&mut app, option).is_some());
    toolbar_click_label(&mut app, "Fewer reading options");
    assert!(label_bounds(&mut app, option).is_none());
    app.prev.model_form.found = assistant::Found::NoServer;
    toolbar_click_label(&mut app, "Assistant");
    toolbar_click_label(&mut app, "Agents");
    assert_eq!(app.prev.settings_tab, SettingsTab::AssistantAgents);
    assert!(label_bounds(&mut app, &prev::fl!("settings-allow-outside-control")).is_some());
    toolbar_click_label(&mut app, "Setup");
    assert_eq!(app.prev.settings_tab, SettingsTab::Assistant);
}

#[test]
fn ui_invariant_wish_220_more_groups_fit_and_dispatch_in_each_reader() {
    use prev_store::settings::{Settings, SplitOrientation};
    for (index, mut app) in [fixture(1000.), markdown_app(1000.), photo_app(1000.)]
        .into_iter()
        .enumerate()
    {
        let path = app._dir.path().join("orientation.toml");
        app.prev.settings_path = Some(path.clone());
        let doc = app.doc();
        let open = match index {
            0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(doc, M::More(true)),
            _ => Message::Image(doc, I::ToggleOverflow),
        };
        let panels: &[(&str, &[&str])] = match index {
            0 => &[
                (
                    "Page Layout",
                    &[
                        "One Page",
                        "Two Pages",
                        "Fit Width",
                        "Fit Page",
                        "Actual Size",
                        "Page Margins",
                        "Wide",
                        "Extra Wide",
                    ],
                ),
                ("Paper", &["Original", "Night", "Hearth"]),
                (
                    "Page Tools",
                    &[
                        "Rotate Left",
                        "Rotate Right",
                        "Insert Blank Page",
                        "Copy Page",
                        "Select All Pages",
                        "Delete Page",
                        "Crop to Selection",
                        "Recognize Text",
                        "Apply Redactions…",
                    ],
                ),
            ],
            1 => &[
                ("Page Layout", &["Text Size", "Reading Width", "Pointer"]),
                ("Paper", &["Original", "Night", "Hearth"]),
            ],
            _ => &[
                ("Image Display", &["Zoom to Fit", "Actual Size", "Details"]),
                (
                    "Canvas Backdrop",
                    &["Warm", "White", "Dark", "Checkerboard"],
                ),
                ("Image Tools", &["Crop", "Adjust Color…", "Resize…"]),
            ],
        };
        app.frame(TITLE_BAR, Size::new(1000., 600.), false);
        app.deliver(vec![open]);
        app.settle(vec![]);
        let start = label_bounds(&mut app, "Start Screen").unwrap();
        let end = label_bounds(&mut app, "Settings…").unwrap();
        assert!(
            start.y >= 54. && end.y + end.height <= 592.,
            "{index} {start:?} {end:?}"
        );
        let mut rows = std::collections::BTreeSet::new();
        for (label, rect) in laid_out_labels(&mut app) {
            if rect.x >= start.x - 1. && rect.x <= start.x + 1. && rect.y >= start.y {
                rows.insert(rect.center_y().round() as i32);
                assert!(rect.y + rect.height < 600., "{label}: {rect:?}");
            }
        }
        assert!((10..=14).contains(&rows.len()), "{index}: {rows:?}");
        assert_scene_text_enclosure(&mut app, "More");
        for &(parent, children) in panels {
            toolbar_click_label(&mut app, parent);
            assert_scene_text_enclosure(&mut app, parent);
            for &child in children {
                let b = label_bounds(&mut app, child)
                    .unwrap_or_else(|| panic!("{index} {parent}: {child}"));
                assert!(b.y >= 0. && b.y + b.height < 600., "{child} {b:?}");
            }
            let anchor = label_bounds(&mut app, parent).unwrap();
            for &child in children {
                let b = label_bounds(&mut app, child).unwrap();
                assert!(
                    b.x + b.width < anchor.x,
                    "{parent} / {child} must be beside the menu: {b:?} vs {anchor:?}"
                );
            }
            if matches!(parent, "Page Layout" | "Image Display") {
                for label in ["Scroll Speed", "Slow", "Normal", "Fast"] {
                    assert!(label_bounds(&mut app, label).is_some(), "{index} {label}");
                }
            }
            toolbar_click_label(&mut app, parent);
            assert!(
                app.prev.menu_state().reading.open_panel().is_none(),
                "{parent} should close"
            );
            assert!(
                !laid_out_labels(&mut app)
                    .iter()
                    .any(|(s, b)| children.contains(&s.as_str())
                        && b.x + b.width < anchor.x
                        && b.y >= 58.),
                "{parent} flyout should close"
            );
        }
        toolbar_click_label(&mut app, "Split View");
        for label in ["Side by Side", "Top & Bottom"] {
            assert!(label_bounds(&mut app, label).is_some(), "{index} {label}");
        }
        for label in [
            "Show Split View",
            "Show in Other Pane",
            "Close Split View",
            "Link Scrolling",
            "Swap Sides",
            "Scroll Speed",
            "Slow",
            "Fast",
        ] {
            assert!(
                label_bounds(&mut app, label).is_none(),
                "{index} unexpected {label}"
            );
        }
        assert_scene_text_enclosure(&mut app, "Split View");
        toolbar_click_label(&mut app, "Top & Bottom");
        finish(&mut app);
        assert_eq!(
            app.prev.menu_state().split_active,
            Some(SplitOrientation::Horizontal)
        );
        assert_eq!(
            Settings::load_from(&path).unwrap().split_orientation,
            SplitOrientation::Horizontal
        );
        // Run the complete window update, including menu state sync.
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::ToggleSplitView,
        ))]);
        finish(&mut app);
        assert!(
            app.prev.menu_state().split_active.is_none(),
            "reader {index}"
        );
    }
}

#[test]
fn ui_invariant_wish_220_markdown_paper_and_link_follow_only_the_reading_panes() {
    use prev::pdf::PaperMode;
    let mut app = App::open_with(
        "Two places.md",
        |p| std::fs::write(p, SAMPLE_MD.repeat(15)).unwrap(),
        held,
    );
    finish(&mut app);
    app.prev.settings_path = Some(app._dir.path().join("markdown.toml"));
    app.frame(TITLE_BAR, Size::new(1060., 700.), false);
    app.shortcut(Action::Paper(PaperMode::Night));
    assert_eq!(app.prev.menu_state().paper, Some(PaperMode::Night));
    let theme = app.prev.theme.clone();
    let (w, _, pixels) = render_app_rgba(&mut app, theme);
    let at = (w * 400 + 20) as usize * 4;
    assert_eq!(&pixels[at..at + 3], &[21, 27, 36]);
    app.shortcut(Action::SplitOrientation(
        prev_store::settings::SplitOrientation::Vertical,
    ));
    let ticket = app.prev.windows[&app.id]
        .choosing()
        .expect("empty pane")
        .ticket;
    app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    finish(&mut app);
    app.shortcut(Action::LinkScrolling);
    assert!(app.prev.menu_state().linked);
    let offsets = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .filter(|(b, c, _)| b.width > 300. && c.height > b.height + 100.)
            .map(|(_, _, offset)| offset.y)
            .collect::<Vec<_>>()
    };
    for x in [240., 795.] {
        let before = offsets(&mut app);
        assert_eq!(before.len(), 2);
        app.pointer = mouse::Cursor::Available(iced::Point::new(x, 370.));
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -70. },
        })]);
        let after = offsets(&mut app);
        for pane in 0..2 {
            assert!(
                (after[pane] - before[pane] - 70.).abs() < 1.,
                "{x}: {before:?} -> {after:?}"
            );
        }
    }
}

#[test]
fn ui_invariant_wish_220_short_menus_scroll_to_settings_without_moving_the_page() {
    for (index, mut app) in [fixture(420.), markdown_app(420.), photo_app(420.)]
        .into_iter()
        .enumerate()
    {
        app.frame(TITLE_BAR, Size::new(420., 320.), false);
        let doc = app.doc();
        let open = match index {
            0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
            1 => Message::Markdown(doc, M::More(true)),
            _ => Message::Image(doc, I::ToggleOverflow),
        };
        // At minimum size the menu can have more scrollable area than
        // the document. Follow the original canvas by its viewport.
        let (canvas, _, page) = app.scroller();
        app.deliver(vec![open]);
        app.settle(vec![]);
        let (bounds, content, before) = menu_scroll(&mut app);
        assert!(bounds.y >= 54. && bounds.y + bounds.height <= 320.);
        assert!(content.width <= bounds.width + 0.5);
        assert_scene_text_enclosure(&mut app, "Short More menu");
        app.pointer = mouse::Cursor::Available(iced::Point::new(bounds.center_x(), bounds.y + 16.));
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -2000. },
        })]);
        let (_, _, after) = menu_scroll(&mut app);
        assert!(after.y > before.y);
        assert!(
            app.scrollers()
                .iter()
                .any(|(b, _, y)| *b == canvas && *y == page),
            "{index} {canvas:?} {page:?} {:?}",
            app.scrollers()
        );
        let point = iced::Point::new(bounds.x + 184., bounds.y + bounds.height - 17.);
        toolbar_click(&mut app, point);
        assert!(
            app.prev.windows[&app.id].settings_open,
            "{index}: {bounds:?}"
        );
    }
}

#[test]
fn ui_invariant_cove_tips_show_reading_controls_and_current_shortcuts() {
    let mut app = fixture(1100.);
    app.deliver(vec![Message::Pdf(app.doc(), P::Tips(true))]);
    app.settle(vec![]);
    let labels = laid_out_labels(&mut app);
    for expected in ["Widen the window", "Reading Locks", "⇧⌘F", "Split View", "Sharpen Image",
        "Ask Assistant", "section titles", "Back", "Copy Image", "⌘Z", "pick a suggestion"] {
        assert!(labels.iter().any(|(s, _)| s.contains(expected)), "missing {expected}");
    }
}

#[test]
fn ui_invariant_more_hover_grace_only_extends_the_flyout_upward() {
    let mut app = fixture(1120.);
    app.frame(TITLE_BAR, Size::new(1120., 980.), false);
    app.deliver(vec![Message::Pdf(app.doc(), P::Overflow(Some(pdf_window::Bar::Main)))]);
    app.settle(vec![]);
    let anchor = label_bounds(&mut app, "Reading Locks").unwrap();
    move_pointer(&mut app, anchor.center());
    let first = label_bounds(&mut app, "Lock Zoom").unwrap();
    move_pointer(&mut app, first.center());
    move_pointer(&mut app, iced::Point::new(first.center_x(), first.y - 28.));
    assert!(label_bounds(&mut app, "Lock Zoom").is_some());
    move_pointer(&mut app, iced::Point::new(first.center_x(), first.y - 64.));
    assert!(label_bounds(&mut app, "Lock Zoom").is_none());
    assert!(label_bounds(&mut app, "Reading Locks").is_some());
}

#[cfg(target_os = "macos")]
mod wheel_bursts {
    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, MouseScrollDelta as Delta, TouchPhase, WindowEvent};
    use winit::platform::macos::pacing::WheelAcceleration;

    const HERE: (f64, f64) = (400., 280.);
    const DOWN: Delta = Delta::LineDelta(0., -1.);

    #[test]
    fn ui_invariant_mouse_wheel_ramps_only_during_a_continuous_burst() {
        let mut wheel = WheelAcceleration::default();
        let mut last = 0.;
        let mut total = 0.;
        for i in 0..12 {
            let delta = wheel.scroll(DOWN, i as f64 * 0.030, HERE, 0, 0, false);
            let Delta::LineDelta(0., y) = delta else {
                panic!("lost wheel units")
            };
            if i == 0 {
                assert_eq!(delta, DOWN);
            } else if i <= 6 {
                assert!(-y > last);
            } else {
                assert_eq!(-y, 5.);
            }
            last = -y;
            total -= y;
        }
        assert!(
            total >= 45.,
            "12 fast ticks travelled {total} baseline ticks"
        );
        let reverse = Delta::LineDelta(0., 1.);
        let sideways = Delta::LineDelta(-1., 0.);
        assert_eq!(wheel.scroll(reverse, 0.35, HERE, 0, 0, false), reverse);
        assert_eq!(wheel.scroll(DOWN, 0.36, HERE, 0, 0, false), DOWN);
        assert_eq!(wheel.scroll(sideways, 0.37, HERE, 0, 0, false), sideways);
        assert_ne!(wheel.scroll(sideways, 0.39, HERE, 0, 0, false), sideways);
        assert_eq!(
            wheel.scroll(sideways, 0.40, (80., 280.), 0, 0, false),
            sideways
        );
        for i in 1..6 {
            assert_eq!(
                wheel.scroll(DOWN, i as f64 * 0.2 + 0.4, HERE, 0, 0, false),
                DOWN
            );
        }

        let smooth = Delta::PixelDelta(PhysicalPosition::new(1.5, -30.));
        assert_eq!(wheel.scroll(smooth, 1.42, HERE, 0, 0, false), smooth);
        let Delta::PixelDelta(p) = wheel.scroll(smooth, 1.44, HERE, 0, 0, false) else {
            panic!("lost precise scroll units")
        };
        assert!(p.y < -30. && (p.x * 20. + p.y).abs() < 1e-6);
        let mut t = 1.45;
        for (touch, momentum, command) in
            [(1, 0, false), (4, 0, false), (0, 4, false), (0, 0, true)]
        {
            for _ in 0..8 {
                t += 0.01;
                assert_eq!(
                    wheel.scroll(smooth, t, HERE, touch, momentum, command),
                    smooth
                );
            }
            t += 0.01;
            assert_eq!(wheel.scroll(smooth, t, HERE, 0, 0, false), smooth);
        }
        for _ in 0..5 {
            t += 0.01;
            assert_eq!(wheel.scroll(DOWN, t, HERE, 0, 0, true), DOWN);
        }
    }

    fn burst(delta: Delta, count: usize) -> Vec<Event> {
        let mut wheel = WheelAcceleration::default();
        (0..count)
            .map(|i| {
                let delta = wheel.scroll(delta, i as f64 * 0.030, HERE, 0, 0, false);
                iced_winit::conversion::window_event(
                    WindowEvent::MouseWheel {
                        device_id: DeviceId::dummy(),
                        delta,
                        phase: TouchPhase::Moved,
                    },
                    2.,
                    Default::default(),
                )
                .unwrap()
            })
            .collect()
    }

    #[test]
    fn ui_invariant_linked_pdfs_share_the_accelerated_distance_once() {
        let mut app = fixture(1120.);
        app.prev.settings_path = Some(app._dir.path().join("pair.toml"));
        let a = app.doc();
        let b = paired_pdfs::add(&mut app, "Second.pdf", &[(540, 780); 12]);
        app.shortcut(Action::CompareTabs);
        app.shortcut(Action::LinkScrolling);
        let positions =
            |app: &mut App| [a, b].map(|id| app.prev.pdf_mut(id).unwrap().viewer().unwrap().view.y);
        for x in [280., 840.] {
            let before = positions(&mut app);
            app.pointer = mouse::Cursor::Available(iced::Point::new(x, 380.));
            let smooth = Delta::PixelDelta(PhysicalPosition::new(0., -40.));
            app.settle(burst(smooth, 7));
            for (start, end) in before.into_iter().zip(positions(&mut app)) {
                assert!((end - start - 840.).abs() < 0.1, "{x}: {start} -> {end}");
            }
        }
        assert_eq!(app.doc(), b);
    }

    #[test]
    fn ui_invariant_wheel_bursts_reach_pdf_markdown_and_lists_with_speed_and_locks() {
        use prev::ui::reading::controls::Control as C;
        use prev_store::settings::ScrollSpeed;
        let mut pdf = fixture(920.);
        let mut md = App::open_with(
            "Reading.md",
            |p| std::fs::write(p, SAMPLE_MD.repeat(64)).unwrap(),
            held,
        );
        finish(&mut md);
        for app in [&mut pdf, &mut md] {
            app.prev.settings_path = Some(app._dir.path().join("wheel.toml"));
            for speed in [ScrollSpeed::Normal, ScrollSpeed::Slow, ScrollSpeed::Fast] {
                app.shortcut(Action::Reading(C::Speed(speed)));
                app.pointer = mouse::Cursor::Available(app.scroller().0.center());
                let y = app.offset().y;
                app.settle(burst(DOWN, 1));
                assert!((app.offset().y - y - 60. * speed.multiplier()).abs() < 0.1);
                let y = app.offset().y;
                app.settle(burst(DOWN, 7));
                // Seven ticks on the symmetric 1x to 5x ramp average 3x.
                assert!((app.offset().y - y - 1260. * speed.multiplier()).abs() < 0.1);
            }
            app.shortcut(Action::Reading(C::Vertical));
            let locked = app.offset();
            app.settle(burst(DOWN, 7));
            assert_eq!(app.offset(), locked);
        }
        pdf.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(3.)));
        pdf.shortcut(Action::Reading(C::Horizontal));
        let locked = pdf.offset();
        pdf.settle(burst(Delta::LineDelta(-1., 0.), 7));
        assert_eq!(pdf.offset(), locked);

        // The long Pages list gets acceleration but not document locks or Fast.
        pdf.shortcut(Action::Thumbnails);
        let list = |app: &mut App| {
            app.scrollers()
                .into_iter()
                .find(|(b, c, _)| b.width < 380. && c.height > b.height + 880.)
                .unwrap()
        };
        let (bounds, content, start) = list(&mut pdf);
        pdf.pointer = mouse::Cursor::Available(bounds.center());
        let sign = if start.y + 440. <= content.height - bounds.height {
            -1.
        } else {
            1.
        };
        pdf.settle(burst(Delta::LineDelta(0., sign), 4));
        let moved = (list(&mut pdf).2.y - start.y) * -sign;
        assert!((moved - 440.).abs() < 0.1, "list moved {moved}");
    }
}
