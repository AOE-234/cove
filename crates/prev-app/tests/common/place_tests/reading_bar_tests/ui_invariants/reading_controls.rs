//! Document reading locks, scroll speed, More menus, Settings Reading defaults,
//! Cove Tips, and macOS mouse-wheel burst acceleration.
use super::*;
use prev::ui::reading::controls::Control as C;
use prev_store::settings::{
    LinkedScrollMode, ScrollSpeed, Settings, SplitOrientation, WidthMargins,
};

fn open_more(app: &mut App, reader_idx: usize) {
    let doc = app.doc();
    let msg = match reader_idx {
        0 => Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
        1 => Message::Markdown(doc, M::More(true)),
        _ => Message::Image(doc, I::ToggleOverflow),
    };
    app.deliver(vec![msg]);
    app.settle(vec![]);
}

pub(super) fn wheel_px(app: &mut App, at: iced::Point, x: f32, y: f32) {
    app.pointer = mouse::Cursor::Available(at);
    app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x, y },
    })]);
}

#[test]
fn ui_invariant_wave_one_locks_speed_diagonal_and_thumb_independence() {
    // 1. Zoom lock consumes ⌘+wheel, Laser pinch, shortcuts and resize.
    let mut app = named_fixture(1024., "Lock test.pdf");
    app.wheel(-120.);
    app.shortcut(Action::Reading(C::Zoom));
    let (z, y) = (app.viewer().layout.zoom, app.viewer().view.y);
    let mods = |m| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
    let wheel = |delta| Event::Mouse(mouse::Event::WheelScrolled { delta });
    for laser in [false, true] {
        app.send_pdf(P::Laser(prev::pdf::window::laser::Event::SetActive(laser)));
        app.pointer = mouse::Cursor::Available(iced::Point::new(420., 330.));
        app.settle(vec![
            mods(iced::keyboard::Modifiers::COMMAND),
            wheel(mouse::ScrollDelta::Pixels { x: 0., y: -20. }),
            wheel(mouse::ScrollDelta::Lines { x: 0., y: -1. }),
            mods(iced::keyboard::Modifiers::empty()),
        ]);
        assert_eq!((app.viewer().layout.zoom, app.viewer().view.y), (z, y));
        assert!(
            !inspect_geometry(&mut app)
                .texts
                .iter()
                .any(|(s, _)| s.contains("Unlock All"))
        );
    }
    for act in [
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ActualSize,
        Action::ZoomToFit,
        Action::FitWidth,
    ] {
        app.shortcut(act);
        assert_eq!(app.viewer().layout.zoom, z);
    }
    app.frame(TITLE_BAR, Size::new(750., 680.), false);
    assert!(app.viewer().layout.zoom == z && label_bounds(&mut app, "Unlock All").is_none());
    app.shortcut(Action::Reading(C::Unlock));
    assert!(!app.pdf().reading.locks.any());
    app.shortcut(Action::ZoomIn);
    assert!(app.viewer().layout.zoom > z);

    // 2. Markdown and Photo share wheel speed and locks.
    let mut md = App::open_with(
        "Scrolling.md",
        |p| std::fs::write(p, SAMPLE_MD.repeat(16)).unwrap(),
        held,
    );
    finish(&mut md);
    let mut photo = photo_app(940.);
    photo.send_image(I::ZoomTo(7.));
    for app in [&mut md, &mut photo] {
        app.prev.settings_path = Some(app._dir.path().join("reading.toml"));
        app.shortcut(Action::Reading(C::Speed(ScrollSpeed::Fast)));
        let start = app.offset().y;
        app.wheel(-60.);
        assert!((app.offset().y - start - 90.).abs() < 1.);
        app.shortcut(Action::Reading(C::Vertical));
        app.shortcut(Action::Reading(C::Zoom));
        let before = app.scroller();
        app.wheel(-60.);
        app.shortcut(Action::ZoomIn);
        assert_eq!(app.scroller(), before);
        app.shortcut(Action::Reading(C::Unlock));
        app.wheel(40.);
        assert!((app.offset().y - start - 30.).abs() < 1.);
    }

    // 3. Queued post-zoom scroll, Shift horizontal lock, diagonal lock, keyboard lock.
    let mut app = fixture(900.);
    app.prev.settings_path = Some(app._dir.path().join("wheel.toml"));
    app.shortcut(Action::Reading(C::Speed(ScrollSpeed::Fast)));
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(3.)));
    app.pointer = mouse::Cursor::Available(iced::Point::new(450., 290.));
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
    let before = app.viewer().view;
    app.deliver(vec![queued]);
    app.settle(vec![]);
    assert_eq!(
        (app.viewer().view.x, app.viewer().view.y),
        (before.x + 12., before.y + 30.)
    );

    app.shortcut(Action::Reading(C::Horizontal));
    let before = app.offset();
    let was_reduced = ui::motion::reduced();
    for reduced in [false, true] {
        ui::motion::set_reduced(reduced);
        let now = Instant::now();
        let mut events = vec![
            mods(iced::keyboard::Modifiers::SHIFT),
            wheel(mouse::ScrollDelta::Lines { x: -1., y: 0. }),
            mods(iced::keyboard::Modifiers::empty()),
        ];
        for i in 0..8 {
            events.push(Event::Window(iced::window::Event::RedrawRequested(
                now + Duration::from_millis(i * 80),
            )));
            let msgs = app.pass(&events);
            app.deliver(msgs);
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

    // 4. Scroll speed never scales thumb drag or sidebar wheel.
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
        let sidebar = |a: &mut App| {
            a.scrollers()
                .into_iter()
                .find(|(b, c, _)| b.width < 380. && c.height > b.height + 100.)
                .unwrap()
        };
        let (bounds, _, start) = sidebar(&mut app);
        wheel_px(&mut app, bounds.center(), 0., -64.);
        assert_eq!(sidebar(&mut app).2.y, start.y + 64.);
        y
    };
    let normal = drag(ScrollSpeed::Normal, false);
    assert!(
        normal > 0.
            && drag(ScrollSpeed::Fast, false) == normal
            && drag(ScrollSpeed::Slow, true) == 0.
    );
}

#[test]
fn ui_invariant_wave_one_more_menu_clicks_and_native_state_agree() {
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
        open_more(&mut app, index);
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
            assert!(app.prev.menu_state().enabled_for("fit-width"));
            app.shortcut(Action::FitWidth);
            assert_eq!(image_fit(&mut app), Some(SavedFit::Width));
            for choice in ["Actual Size", "Fit Width", "Zoom to Fit"] {
                toolbar_click_label(&mut app, choice);
                assert!(label_bounds(&mut app, "Image Display").is_some());
                if choice == "Fit Width" {
                    assert_eq!(image_fit(&mut app), Some(SavedFit::Width));
                }
            }
        }
        for _ in 0..2 {
            toolbar_click_label(&mut app, &prev::fl!("laser-pointer"));
            assert!(label_bounds(&mut app, "Reading Locks").is_some());
        }
        toolbar_click_label(&mut app, "Reading Locks");
        for label in [
            "Lock Zoom",
            "Lock Horizontal Scroll",
            "Lock Vertical Scroll",
        ] {
            toolbar_click_label(&mut app, label);
        }
        let state = app.prev.menu_state();
        assert!(state.reading.locks.zoom && state.reading.locks.vertical);
        assert!(state.enabled_for("fit-width"));
        if index >= 2 {
            let locked = app.prev.images_mut(app.doc()).unwrap().zoom();
            app.shortcut(Action::FitWidth);
            assert_eq!(app.prev.images_mut(app.doc()).unwrap().zoom(), locked);
        }
        assert_eq!(
            (
                state.reading.locks.horizontal,
                state.enabled_for("lock-horizontal")
            ),
            (index != 1, index != 1)
        );
        assert!(label_bounds(&mut app, "Unlock All").is_none());
        for label in [
            "Lock Zoom",
            "Lock Horizontal Scroll",
            "Lock Vertical Scroll",
        ] {
            toolbar_click_label(&mut app, label);
        }
        assert!(
            label_bounds(&mut app, "Lock Zoom").is_some()
                && !app.prev.menu_state().reading.locks.any()
        );
        dispatch_real_escape(&mut app);
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
        open_more(&mut app, index);
        toolbar_click(&mut app, iced::Point::new(120., 310.));
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
        open_more(&mut app, index);
        toolbar_click_label(&mut app, "Cove Tips");
        assert!(label_bounds(&mut app, "Reading Locks").is_none());
    }
}

#[test]
fn ui_invariant_settings_reading_defaults_edge_bounce_and_tips() {
    use prev::pdf::window::laser::Event as Laser;
    use prev_store::settings::EdgeSplitDelay;
    use settings_view::SettingsTab;

    // 1. Edge bounce persists and Settings scroll ignores document locks/speed.
    let mut app = fixture(1100.);
    let path = app._dir.path().join("wave-one.toml");
    app.prev.settings_path = Some(path.clone());
    app.shortcut(Action::LaserPointer);
    app.send_pdf(P::Laser(Laser::Button));
    // Its switch ends where the choices above it do.
    let bounce = label_bounds(&mut app, "Edge Bounce").unwrap().center_y();
    let switch = label_bounds(&mut app, "Long").unwrap().center_x() + 16.;
    toolbar_click(&mut app, iced::Point::new(switch, bounce));
    finish(&mut app);
    app.prev.drain_preferences();
    assert!(!app.prev.settings.laser_gravity && !Settings::load_from(&path).unwrap().laser_gravity);
    app.send_pdf(P::Laser(Laser::CloseOptions));
    app.shortcut(Action::Reading(C::Vertical));
    app.shortcut(Action::Reading(C::Speed(ScrollSpeed::Fast)));
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = SettingsTab::Appearance;
    app.frame(TITLE_BAR, Size::new(820., 420.), false);
    let settings = |a: &mut App| {
        a.scrollers()
            .into_iter()
            .rfind(|(b, c, _)| c.height > b.height + 60.)
            .unwrap()
    };
    let (bounds, _, start) = settings(&mut app);
    wheel_px(&mut app, bounds.center(), 0., -60.);
    assert_eq!(settings(&mut app).2.y, start.y + 60.);

    // 2. Settings tabs, Reading defaults, narrow enclosure, and Assistant > Agents tab.
    let mut app = fixture(1000.);
    let path = app._dir.path().join("reading-defaults.toml");
    app.prev.settings_path = Some(path.clone());
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.frame(TITLE_BAR, Size::new(1000., 800.), false);
    let tabs = ["General", "Reading", "Appearance", "Assistant", "Storage"];
    let xs: Vec<_> = tabs
        .iter()
        .map(|t| label_bounds(&mut app, t).unwrap().x)
        .collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]) && label_bounds(&mut app, "Agents").is_none());
    assert_eq!(
        app.prev.settings.edge_split_delay,
        EdgeSplitDelay::BriefHold
    );
    for (label, expected) in [
        ("Instant", EdgeSplitDelay::Instant),
        ("Off", EdgeSplitDelay::Off),
        ("Brief Hold", EdgeSplitDelay::BriefHold),
    ] {
        toolbar_click_label(&mut app, label);
        finish(&mut app);
        app.prev.drain_preferences();
        assert_eq!(
            Settings::load_from(&path).unwrap().edge_split_delay,
            expected
        );
    }
    toolbar_click_label(&mut app, "Reading");
    assert_eq!(app.prev.settings_tab, SettingsTab::Reading);
    app.frame(TITLE_BAR, Size::new(420., 640.), false);
    assert_scene_text_enclosure(&mut app, "Narrow Reading defaults");
    let mut right = 0.;
    for label in ["Edge to Edge", "Small", "Wide", "Extra Wide"] {
        let b = label_bounds(&mut app, label).unwrap();
        assert!(b.x > right && b.height < 24. && b.x + b.width < app.size.width);
        right = b.x + b.width;
    }
    for tab in tabs {
        assert!(label_bounds(&mut app, tab).unwrap().height < 24.);
    }
    app.frame(TITLE_BAR, Size::new(1000., 800.), false);
    assert_scene_text_enclosure(&mut app, "Reading defaults");
    for label in ["Fast", "Keep Pages Aligned", "Wide", "Extra Wide"] {
        toolbar_click_label(&mut app, label);
    }
    // Edge Bounce lives only in Laser Options, and the two
    // reading switches show without a More button.
    assert!(label_bounds(&mut app, "Laser Edge Bounce").is_none());
    finish(&mut app);
    app.prev.drain_preferences();
    let saved = Settings::load_from(&path).unwrap();
    assert_eq!(
        (
            saved.scroll_speed,
            saved.linked_scroll_mode,
            saved.width_margins
        ),
        (
            ScrollSpeed::Fast,
            LinkedScrollMode::MatchPagePosition,
            WidthMargins::ExtraWide,
        )
    );
    assert_eq!(
        (app.pdf().reading.speed, app.pdf().reading.mode),
        (saved.scroll_speed, saved.linked_scroll_mode)
    );
    assert!(
        label_bounds(&mut app, "Recognize text in scanned pages").is_some()
            && label_bounds(&mut app, "Show quick actions over selected text").is_some()
            && label_bounds(&mut app, "More reading options").is_none()
    );
    app.prev.model_form.found = assistant::Found::NoServer;
    toolbar_click_label(&mut app, "Assistant");
    // Without outside control built in, there is no Agents sub-tab.
    assert!(
        app.prev.settings_tab == SettingsTab::Assistant
            && label_bounds(&mut app, "Agents").is_none() == !cfg!(feature = "mcp")
    );

    // 3. Cove Tips & upward hover grace on Reading Locks.
    let mut tips = fixture(1100.);
    tips.send_pdf_batch(vec![P::Tips(true), P::MoreTips(true)]);
    let labels = laid_out_labels(&mut tips);
    for expected in [
        "Customize Toolbar…",
        "Reading Locks",
        "Show All Results",
        "Split View",
        "Sharpen Image",
        "Ask Assistant",
        "Look Up",
        "Settings → Shortcuts",
    ] {
        assert!(
            labels.iter().any(|(s, _)| s.contains(expected)),
            "missing {expected}"
        );
    }

    let mut grace = fixture(1120.);
    grace.frame(TITLE_BAR, Size::new(1120., 980.), false);
    grace.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    let anchor = label_bounds(&mut grace, "Reading Locks").unwrap();
    move_pointer(&mut grace, anchor.center());
    let first = label_bounds(&mut grace, "Lock Zoom").unwrap();
    move_pointer(&mut grace, first.center());
    move_pointer(
        &mut grace,
        iced::Point::new(first.center_x(), first.y - 28.),
    );
    assert!(label_bounds(&mut grace, "Lock Zoom").is_some());
    move_pointer(
        &mut grace,
        iced::Point::new(first.center_x(), first.y - 64.),
    );
    assert!(
        label_bounds(&mut grace, "Lock Zoom").is_none()
            && label_bounds(&mut grace, "Reading Locks").is_some()
    );
}

#[test]
fn ui_invariant_more_groups_short_menus_and_markdown_paper_link() {
    use prev::pdf::PaperMode;

    // 1. More menu groups fit and dispatch across PDF, Markdown, Photo.
    let pdf_panels: &[(&str, &[&str])] = &[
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
    ];
    let md_panels: &[(&str, &[&str])] = &[
        ("Page Layout", &["Text Size", "Reading Width", "Pointer"]),
        ("Paper", &["Original", "Night", "Hearth"]),
    ];
    let photo_panels: &[(&str, &[&str])] = &[
        (
            "Image Display",
            &["Fit Width", "Zoom to Fit", "Actual Size"],
        ),
        (
            "Canvas Backdrop",
            &["Warm", "White", "Dark", "Checkerboard"],
        ),
        ("Image Tools", &["Crop", "Adjust Color…", "Resize…"]),
    ];
    for (index, (mut app, panels)) in [
        (fixture(1000.), pdf_panels),
        (markdown_app(1000.), md_panels),
        (photo_app(1000.), photo_panels),
    ]
    .into_iter()
    .enumerate()
    {
        let path = app._dir.path().join("orientation.toml");
        app.prev.settings_path = Some(path.clone());
        app.frame(TITLE_BAR, Size::new(1000., 600.), false);
        open_more(&mut app, index);
        let start = label_bounds(&mut app, "Start Screen").unwrap();
        let end = label_bounds(&mut app, "Settings…").unwrap();
        assert!(start.y >= 54. && end.y + end.height <= 592.);
        let mut rows = std::collections::BTreeSet::new();
        for (_, rect) in laid_out_labels(&mut app) {
            if (rect.x - start.x).abs() <= 1. && rect.y >= start.y {
                rows.insert(rect.center_y().round() as i32);
                assert!(rect.y + rect.height < 600.);
            }
        }
        assert!((10..=15).contains(&rows.len()));
        assert_scene_text_enclosure(&mut app, "More");
        for &(parent, children) in panels {
            toolbar_click_label(&mut app, parent);
            assert_scene_text_enclosure(&mut app, parent);
            let anchor = label_bounds(&mut app, parent).unwrap();
            for &child in children {
                let b = label_bounds(&mut app, child)
                    .unwrap_or_else(|| panic!("{index} {parent}: {child}"));
                assert!(b.y >= 0. && b.y + b.height < 600. && b.x + b.width < anchor.x);
            }
            if matches!(parent, "Page Layout" | "Image Display") {
                for label in ["Scroll Speed", "Slow", "Normal", "Fast"] {
                    assert!(label_bounds(&mut app, label).is_some());
                }
            }
            toolbar_click_label(&mut app, parent);
            assert!(app.prev.menu_state().reading.open_panel().is_none());
            assert!(
                !laid_out_labels(&mut app)
                    .iter()
                    .any(|(s, b)| children.contains(&s.as_str())
                        && b.x + b.width < anchor.x
                        && b.y >= 58.)
            );
        }
        toolbar_click_label(&mut app, "Split View");
        for label in ["Side by Side", "Top & Bottom"] {
            assert!(label_bounds(&mut app, label).is_some());
        }
        for gone in [
            "Show Split View",
            "Show in Other Pane",
            "Close Split View",
            "Link Scrolling",
            "Swap Panes",
            "Scroll Speed",
            "Slow",
            "Fast",
        ] {
            assert!(label_bounds(&mut app, gone).is_none());
        }
        assert_scene_text_enclosure(&mut app, "Split View");
        toolbar_click_label(&mut app, "Top & Bottom");
        finish(&mut app);
        assert_eq!(
            app.prev.menu_state().split_active,
            Some(SplitOrientation::Horizontal)
        );
        app.prev.drain_preferences();
        assert_eq!(
            Settings::load_from(&path).unwrap().split_orientation,
            SplitOrientation::Horizontal
        );
        app.deliver(vec![Message::External(crate::External::Menu(
            Action::ToggleSplitView,
        ))]);
        finish(&mut app);
        assert!(app.prev.menu_state().split_active.is_none());
    }

    // 2. Markdown Night paper + linked reference panes.
    let mut md = App::open_with(
        "Two places.md",
        |p| std::fs::write(p, SAMPLE_MD.repeat(15)).unwrap(),
        held,
    );
    finish(&mut md);
    md.prev.settings_path = Some(md._dir.path().join("markdown.toml"));
    md.frame(TITLE_BAR, Size::new(1060., 700.), false);
    md.shortcut(Action::Paper(PaperMode::Night));
    assert_eq!(md.prev.menu_state().paper, Some(PaperMode::Night));
    let theme = md.prev.theme.clone();
    let (w, _, pixels) = render_app_rgba(&mut md, theme);
    let at = (w * 400 + 20) as usize * 4;
    assert_eq!(&pixels[at..at + 3], &[21, 27, 36]);
    md.shortcut(Action::SplitOrientation(SplitOrientation::Vertical));
    let ticket = md.window().choosing().unwrap().ticket;
    md.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
    finish(&mut md);
    md.shortcut(Action::LinkScrolling);
    assert!(md.prev.menu_state().linked);
    let offsets = |a: &mut App| -> Vec<f32> {
        a.scrollers()
            .into_iter()
            .filter(|(b, c, _)| b.width > 300. && c.height > b.height + 100.)
            .map(|(_, _, o)| o.y)
            .collect()
    };
    for x in [240., 795.] {
        let before = offsets(&mut md);
        assert_eq!(before.len(), 2);
        wheel_px(&mut md, iced::Point::new(x, 370.), 0., -70.);
        let after = offsets(&mut md);
        for pane in 0..2 {
            assert!((after[pane] - before[pane] - 70.).abs() < 1.);
        }
    }

    // 3. Short 420×320 More menus scroll to Settings without moving the page underneath.
    for (index, mut app) in [fixture(420.), markdown_app(420.), photo_app(420.)]
        .into_iter()
        .enumerate()
    {
        app.frame(TITLE_BAR, Size::new(420., 320.), false);
        let (canvas, _, page) = app.scroller();
        open_more(&mut app, index);
        let (bounds, content, before) = menu_scroll(&mut app);
        assert!(
            bounds.y >= 54.
                && bounds.y + bounds.height <= 320.
                && content.width <= bounds.width + 0.5
        );
        assert_scene_text_enclosure(&mut app, "Short More menu");
        wheel_px(
            &mut app,
            iced::Point::new(bounds.center_x(), bounds.y + 16.),
            0.,
            -2000.,
        );
        assert!(menu_scroll(&mut app).2.y > before.y);
        assert!(
            app.scrollers()
                .iter()
                .any(|(b, _, y)| *b == canvas && *y == page)
        );
        toolbar_click(
            &mut app,
            iced::Point::new(bounds.x + 184., bounds.y + bounds.height - 17.),
        );
        assert!(app.window().settings_open);
    }
}

mod wheel_bursts {
    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, MouseScrollDelta as Delta, TouchPhase, WindowEvent};
    use winit::platform::macos::pacing::WheelAcceleration;

    const HERE: (f64, f64) = (400., 280.);
    const DOWN: Delta = Delta::LineDelta(0., -1.);

    fn pixels(y: f64) -> Delta {
        Delta::PixelDelta(PhysicalPosition::new(0., y))
    }

    #[test]
    fn wheel_uses_unboosted_points_and_time_for_both_mouse_types() {
        // A short fast spin passes 500 points. Slow reading passes 550 ms.
        // Neither one alone should get any assistance.
        for (delta, interval, count) in [
            (DOWN, 0.050, 7),
            (pixels(-10.), 0.010, 40),
            (Delta::LineDelta(0., -4.), 0.025, 22),
            (pixels(-60.), 0.025, 22),
            (DOWN, 0.050, 33),
            (pixels(-15.), 0.050, 33),
        ] {
            let mut wheel = WheelAcceleration::default();
            for i in 0..count {
                assert_eq!(
                    wheel.scroll(delta, i as f64 * interval, HERE, 0, 0, false),
                    delta
                );
            }
        }

        // Both wheels deliver 1,200 points/s. Compare the entire ramp,
        // including a smooth mouse reporting twice as often.
        let mut lines = WheelAcceleration::default();
        let mut smooth = WheelAcceleration::default();
        let mut last = 1.;
        for i in 0..=480 {
            let t = i as f64 / 80.;
            let Delta::PixelDelta(p) = smooth.scroll(pixels(-15.), t, HERE, 0, 0, false) else {
                panic!("lost pixel units")
            };
            let gain = -p.y / 15.;
            if i % 2 == 0 {
                let Delta::LineDelta(0., y) =
                    lines.scroll(Delta::LineDelta(0., -2.), t, HERE, 0, 0, false)
                else {
                    panic!("lost wheel units")
                };
                assert!((gain + f64::from(y) / 2.).abs() < 1e-6);
            }
            assert!((last..=12.).contains(&gain));
            if t <= 0.55 {
                assert_eq!(gain, 1.);
            } else if t < 1.75 {
                assert!(gain > last && gain - last < 0.04);
            } else if t == 1.75 {
                assert_eq!(gain, 3.);
            } else if t < 5. {
                assert!(gain > last && gain - last < 0.055, "{t}s: {last} to {gain}");
            } else {
                assert_eq!(gain, 12.);
            }
            if i == 92 {
                assert!((gain - 2.).abs() < 1e-6);
            }
            last = gain;
        }

        // At 400 points/s, distance is the later threshold and the cadence
        // weight is partial. Split each subsequent notch into two reports.
        let mut lines = WheelAcceleration::default();
        let mut smooth = WheelAcceleration::default();
        lines.scroll(DOWN, 0., HERE, 0, 0, false);
        smooth.scroll(pixels(-15.), 0., HERE, 0, 0, false);
        for i in 1..=80 {
            let t = i as f64 * 0.0375;
            smooth.scroll(pixels(-7.5), t - 0.01875, HERE, 0, 0, false);
            let Delta::PixelDelta(p) = smooth.scroll(pixels(-7.5), t, HERE, 0, 0, false) else {
                panic!("lost pixel units")
            };
            let Delta::LineDelta(0., y) = lines.scroll(DOWN, t, HERE, 0, 0, false) else {
                panic!("lost wheel units")
            };
            assert!((p.y / 7.5 - f64::from(y)).abs() < 1e-6);
            if i == 80 {
                assert!((1.0..3.0).contains(&-y));
            }
        }
    }

    #[test]
    fn wheel_reading_pace_never_creeps_or_primes_a_short_flick() {
        for (delta, step, count) in [
            (DOWN, 0.1, 60),
            (DOWN, 0.05, 120),
            (pixels(-1.5), 0.01, 600),
            (pixels(-3.), 0.01, 600),
        ] {
            let mut wheel = WheelAcceleration::default();
            for i in 0..=count {
                let t = i as f64 * step;
                assert_eq!(wheel.scroll(delta, t, HERE, 0, 0, false), delta, "{t}s");
            }
            // Six seconds of reading must not count as a six-second spin.
            let flick = if delta == DOWN {
                Delta::LineDelta(0., -4.)
            } else {
                pixels(-60.)
            };
            for i in 1..=20 {
                let t = 6. + i as f64 * 0.025;
                assert_eq!(wheel.scroll(flick, t, HERE, 0, 0, false), flick);
            }
        }
    }

    fn size(delta: Delta) -> f64 {
        match delta {
            Delta::LineDelta(_, y) => f64::from(y.abs()),
            Delta::PixelDelta(p) => p.y.abs() / 15.,
        }
    }

    #[test]
    fn wheel_regrip_holds_gain_and_keeps_ramping() {
        for delta in [DOWN, pixels(-15.)] {
            for end in [100, 240, 400] {
                let mut active = WheelAcceleration::default();
                for i in 0..end {
                    active.scroll(delta, i as f64 / 80., HERE, 0, 0, false);
                }
                let t = end as f64 / 80.;
                let held = size(active.scroll(delta, t, HERE, 0, 0, false));
                assert!(held > 1.);
                let mut unbroken = active;
                let next = size(unbroken.scroll(delta, t + 0.0125, HERE, 0, 0, false));
                for gap in [0.25, 0.30, 0.33] {
                    let mut wheel = active;
                    assert!(size(wheel.scroll(delta, t + gap, HERE, 0, 0, false)) >= held);
                    let mut slow = wheel;
                    assert_eq!(slow.scroll(delta, t + 2. * gap, HERE, 0, 0, false), delta);
                    let resumed = size(wheel.scroll(delta, t + gap + 0.0125, HERE, 0, 0, false));
                    assert!(resumed >= next - 1e-9);
                }
            }
        }
    }

    /// Repeats strokes of `n` reports `step` apart, each followed by `lift`,
    /// and returns the largest gain seen over `secs` and the gain at `at`.
    fn strokes(delta: Delta, n: usize, step: f64, lift: f64, secs: f64, at: f64) -> (f64, f64) {
        let mut wheel = WheelAcceleration::default();
        let (mut t, mut peak, mut then) = (0., 1f64, 1.);
        while t < secs {
            for _ in 0..n {
                let gain = size(wheel.scroll(delta, t, HERE, 0, 0, false)) / size(delta);
                peak = peak.max(gain);
                if t <= at {
                    then = gain;
                }
                t += step;
            }
            t += lift - step;
        }
        (peak, then)
    }

    #[test]
    fn wheel_flicks_with_regrips_reach_top_gear_on_the_clock() {
        // A notched wheel is spun in flicks, lifting the finger between them.
        // macOS already sends several lines per report on a hard flick.
        for (lines, n, step, lift) in [
            (3., 6, 0.0125, 0.25),
            (2., 10, 0.020, 0.25),
            (3., 6, 0.0125, 0.33),
        ] {
            let flick = Delta::LineDelta(0., -lines);
            let (_, at_3_5) = strokes(flick, n, step, lift, 3.5, 3.5);
            let (_, at_7) = strokes(flick, n, step, lift, 7.5, 7.);
            assert!(
                at_3_5 >= 2.5,
                "{n}x{lines} lines, {lift} s lifts: {at_3_5}x at 3.5 s"
            );
            assert!(
                at_7 >= 11.9,
                "{n}x{lines} lines, {lift} s lifts: {at_7}x at 7 s"
            );
        }
    }

    #[test]
    fn wheel_reading_nudges_with_lifts_never_speed_up() {
        // Small strokes with a finger lift move slowly overall, however quick
        // each stroke is, and on either side of the re-grip threshold.
        for (delta, n, step, lift) in [
            (DOWN, 2, 0.015, 0.30),
            (DOWN, 3, 0.025, 0.30),
            (DOWN, 3, 0.025, 0.27),
            (DOWN, 2, 0.015, 0.14),
            (DOWN, 2, 0.015, 0.16),
            (pixels(-5.), 8, 1. / 120., 0.25),
        ] {
            let (peak, _) = strokes(delta, n, step, lift, 25., 25.);
            assert_eq!(peak, 1., "{n} reports {step} s apart, {lift} s lifts");
        }
        // Uneven human timing: three notches about 25 ms apart, lifts of 210–330 ms.
        let mut wheel = WheelAcceleration::default();
        let mut t = 0.;
        for i in 0..80 {
            for j in 0..3 {
                assert_eq!(wheel.scroll(DOWN, t, HERE, 0, 0, false), DOWN, "{t}s");
                t += 0.025 * (0.7 + 0.3 * ((i * 3 + j) % 3) as f64);
            }
            t += 0.21 + 0.12 * ((i * 7) % 5) as f64 / 4.;
        }
    }

    #[test]
    fn wheel_ramps_only_after_the_later_threshold_and_eases_off() {
        let mut wheel = WheelAcceleration::default();
        // 500 points/s needs ten reports to cover the runway, later than 550 ms.
        for i in 0..10 {
            assert_eq!(
                wheel.scroll(pixels(-50.), i as f64 / 10., HERE, 0, 0, false),
                pixels(-50.)
            );
        }
        let Delta::PixelDelta(p) = wheel.scroll(pixels(-50.), 1., HERE, 0, 0, false) else {
            panic!()
        };
        assert!((-53.0..-50.0).contains(&p.y));
        for i in 1..100 {
            wheel.scroll(pixels(-60.), 1. + i as f64 / 20., HERE, 0, 0, false);
        }
        // The same gain applies to both components of a diagonal report.
        let diagonal = Delta::PixelDelta(PhysicalPosition::new(3., -60.));
        assert_eq!(
            wheel.scroll(diagonal, 6., HERE, 0, 0, false),
            Delta::PixelDelta(PhysicalPosition::new(36., -720.))
        );
        let mut previous = 12.;
        for i in 1..=20 {
            let Delta::PixelDelta(p) =
                wheel.scroll(pixels(-2.5), 6. + i as f64 / 20., HERE, 0, 0, false)
            else {
                panic!()
            };
            let gain = -p.y / 2.5;
            assert!((1.0..=previous).contains(&gain));
            if i == 4 {
                assert!((1.1..11.9).contains(&gain));
            }
            previous = gain;
        }
        assert_eq!(previous, 1.);
    }

    #[test]
    fn wheel_resets_an_accelerated_burst_for_each_interruption() {
        for (down, up, sideways, other_units) in [
            (
                DOWN,
                Delta::LineDelta(0., 1.),
                Delta::LineDelta(-1., 0.),
                pixels(-15.),
            ),
            (
                pixels(-15.),
                pixels(15.),
                Delta::PixelDelta(PhysicalPosition::new(-15., 0.)),
                DOWN,
            ),
        ] {
            let mut active = WheelAcceleration::default();
            for i in 0..500 {
                active.scroll(down, i as f64 / 100., HERE, 0, 0, false);
            }
            assert_ne!(active.scroll(down, 5., HERE, 0, 0, false), down);
            // A 200 ms re-grip and a move under 32 points remain continuous.
            let mut continuous = active;
            assert_ne!(
                continuous.scroll(down, 5.2, (431., 280.), 0, 0, false),
                down
            );
            for (delta, time, at) in [
                (down, 5.351, HERE),
                (down, 5., HERE),
                (down, 4.99, HERE),
                (down, -1., HERE),
                (down, 5.01, (432., 280.)),
                (down, 5.01, (424., 304.)),
                (up, 5.01, HERE),
                (sideways, 5.01, HERE),
                (other_units, 5.01, HERE),
            ] {
                let mut wheel = active;
                assert_eq!(wheel.scroll(delta, time, at, 0, 0, false), delta);
                assert_eq!(wheel.scroll(delta, time + 0.01, at, 0, 0, false), delta);
            }
            for (touch, momentum, command) in
                [(1, 0, false), (4, 0, false), (0, 4, false), (0, 0, true)]
            {
                let mut wheel = active;
                for i in 1..=200 {
                    let time = 5. + i as f64 / 100.;
                    assert_eq!(
                        wheel.scroll(down, time, HERE, touch, momentum, command),
                        down
                    );
                }
                assert_eq!(wheel.scroll(down, 7.01, HERE, 0, 0, false), down);
            }
        }
    }

    fn burst(delta: Delta, count: usize) -> Vec<Event> {
        let mut wheel = WheelAcceleration::default();
        (0..count)
            .map(|i| {
                let d = wheel.scroll(delta, i as f64 / 40., HERE, 0, 0, false);
                iced_winit::conversion::window_event(
                    WindowEvent::MouseWheel {
                        device_id: DeviceId::dummy(),
                        delta: d,
                        phase: TouchPhase::Moved,
                    },
                    2.,
                    Default::default(),
                )
                .unwrap()
            })
            .collect()
    }

    // Dispatch one event at full speed into a view with limited room to scroll.
    fn cruising(delta: Delta) -> Event {
        burst(delta, 225).pop().unwrap()
    }

    #[test]
    fn ui_invariant_mouse_wheel_bursts_linked_pdfs_and_lists() {
        // Both panes receive the same distance once, from either side.
        let mut app = fixture(1120.);
        app.prev.settings_path = Some(app._dir.path().join("pair.toml"));
        let a = app.doc();
        let b = paired_pdfs::add(&mut app, "Second.pdf", &[(540, 780); 12]);
        app.shortcut(Action::CompareTabs);
        app.shortcut(Action::LinkScrolling);
        let positions = |a_app: &mut App| {
            [a, b].map(|id| a_app.prev.pdf_mut(id).unwrap().viewer().unwrap().view.y)
        };
        // The 71 reports include 22 before the ramp and 49 across the
        // symmetric 1x to 3x ramp (average 2x), each worth 30 points.
        for (x, events, expected) in [
            (280., burst(pixels(-40.), 7), 280.),
            (840., burst(pixels(-30.), 71), 30. * (22. + 49. * 2.)),
            (840., vec![cruising(DOWN)], 180.),
        ] {
            let before = positions(&mut app);
            app.pointer = mouse::Cursor::Available(iced::Point::new(x, 380.));
            app.settle(events);
            for (s, e) in before.into_iter().zip(positions(&mut app)) {
                assert!(
                    (e - s - expected).abs() < 0.1,
                    "linked travel {} vs {expected}",
                    e - s
                );
            }
        }
        assert_eq!(app.doc(), b);

        let mut pdf = fixture(920.);
        let mut md = App::open_with(
            "Reading.md",
            |p| std::fs::write(p, SAMPLE_MD.repeat(64)).unwrap(),
            held,
        );
        finish(&mut md);
        let mut photo = photo_app(940.);
        let mut svg = svg_app(940.);
        for image in [&mut photo, &mut svg] {
            image.send_image(I::ZoomTo(9.));
            // Zooming about the centre can leave a fractional offset.
            // Start on a whole point before measuring rounded wheel travel.
            image.operate(&mut ScrollEach::new(0., 0.));
        }
        for app in [&mut pdf, &mut md, &mut photo, &mut svg] {
            app.prev.settings_path = Some(app._dir.path().join("wheel.toml"));
            for (speed, multiplier) in [
                (ScrollSpeed::Normal, 1.),
                (ScrollSpeed::Slow, 0.65),
                (ScrollSpeed::Fast, 1.5),
            ] {
                assert_eq!(speed.multiplier(), multiplier);
                app.shortcut(Action::Reading(C::Speed(speed)));
                app.pointer = mouse::Cursor::Available(app.scroller().0.center());
                // The widget rounds its painted translation to whole points.
                // Keep the fraction across ticks and check the final position.
                let mut expected = app.offset().y;
                for (events, points) in [
                    (burst(DOWN, 1), 15.),
                    (burst(DOWN, 7), 105.),
                    (vec![cruising(DOWN)], 180.),
                    (vec![cruising(pixels(15.))], -180.),
                ] {
                    app.settle(events);
                    expected += points * multiplier;
                    assert_eq!(app.offset().y, expected.round(), "{speed:?} at {expected}");
                }
            }
            app.shortcut(Action::Reading(C::Vertical));
            let locked = app.offset();
            app.settle(vec![cruising(DOWN), cruising(pixels(-15.))]);
            assert_eq!(app.offset(), locked);
        }
        pdf.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(3.)));
        pdf.shortcut(Action::Reading(C::Horizontal));
        let locked = pdf.offset();
        pdf.settle(vec![
            cruising(Delta::LineDelta(-1., 0.)),
            cruising(Delta::PixelDelta(PhysicalPosition::new(-15., 0.))),
        ]);
        assert_eq!(pdf.offset(), locked);

        // Pages follows the burst but ignores the document's locks and Fast setting.
        pdf.shortcut(Action::Thumbnails);
        let list = |a: &mut App| {
            a.scrollers()
                .into_iter()
                .find(|(b, c, _)| b.width < 380. && c.height > b.height + 880.)
                .unwrap()
        };
        let (bounds, content, start) = list(&mut pdf);
        pdf.pointer = mouse::Cursor::Available(bounds.center());
        let sign = if start.y + 420. <= content.height - bounds.height {
            -1.
        } else {
            1.
        };
        let line = Delta::LineDelta(0., sign);
        pdf.settle(burst(line, 4));
        assert!(((list(&mut pdf).2.y - start.y) * -sign - 60.).abs() < 0.1);
        pdf.settle(vec![
            cruising(line),
            cruising(pixels(15. * f64::from(sign))),
        ]);
        assert!(((list(&mut pdf).2.y - start.y) * -sign - 420.).abs() < 0.1);
    }
}
