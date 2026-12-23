//! What each control of the assembled bar does and shows. No
//! command found here is carried out: nothing is shared, printed or opened.
use super::*;

/// What a click on each control asks for, and the points along the bar
/// where it does.
fn commands(app: &mut App) -> Vec<(String, std::ops::RangeInclusive<f32>)> {
    let mut result: Vec<(String, std::ops::RangeInclusive<f32>)> = Vec::new();
    for x in (4..app.size.width as usize).step_by(8) {
        let x = x as f32;
        app.pointer = mouse::Cursor::Available(iced::Point::new(x, 27.));
        let events = app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);
        let action = kinds(&events)
            .into_iter()
            .map(|kind| {
                kind.split_once("DocId ")
                    .map_or(kind.as_str(), |(_, name)| name)
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("/");
        if action.is_empty() || action.contains("BarPressed") {
            continue;
        }
        match result.last_mut() {
            Some((last, along)) if *last == action => *along = *along.start()..=x,
            _ => result.push((action, x..=x)),
        }
    }
    app.pointer = mouse::Cursor::Unavailable;
    result
}

#[test]
fn ui_invariant_default_bar_actions_match_and_each_control_shows_in_wide_windows_and_full_screen() {
    for (name, mut app) in [
        ("PDF", fixture(1280.)),
        ("Markdown", markdown_app(1280.)),
        ("Photo", photo_app(1280.)),
        ("SVG", svg_app(1280.)),
        ("Start", start_app(1280., true)),
    ] {
        for width in [window_for(1280.), 1728.] {
            for fullscreen in [false, true] {
                app.frame(
                    if fullscreen { 0. } else { TITLE_BAR },
                    Size::new(width, 450.),
                    fullscreen,
                );
                app.settle(vec![]);
                let controls = commands(&mut app);
                let actions: Vec<_> = controls.iter().map(|(action, _)| action).collect();
                let expected: &[&str] = match name {
                    "PDF" => &[
                        "ShowSidebar Some Thumbnails",
                        "ModeSelected ModeChoice Continuous",
                        "ModeSelected ModeChoice TwoPages",
                        "Edit SetTool Select",
                        "ChooseReadingHand",
                        "ReadingShortcut ZoomOut",
                        "ReadingShortcut ZoomIn",
                        "ReadingShortcut ToggleBookmark",
                        "ReadingAddNoteButton",
                        "ToggleNamePopover",
                        "SearchFocusChanged",
                        "OpenReadingAssistant",
                        "Viewer Zoom FitWidth",
                        "Viewer Zoom FitPage",
                        "PageAction RotateLeft",
                        "PageAction RotateRight",
                        "ToggleMarkupBar",
                        "ToggleInspector",
                        "ShowShareMenu",
                        "Overflow Some Main",
                    ],
                    "Markdown" => &[
                        "Outline",
                        "SetPanMode",
                        "ZoomOut",
                        "TextSizeBegin",
                        "ZoomIn",
                        "Name",
                        "FocusSearch",
                        "OpenReadingAssistant",
                        "ToggleEdit",
                        "Share",
                        "More",
                    ],
                    "Photo" => &[
                        "ZoomOut",
                        "ZoomIn",
                        "Named",
                        "FocusSearch",
                        "OpenReadingAssistant",
                        "FitWidth",
                        "ActualSize",
                        "Edit RotateLeft",
                        "Edit RotateRight",
                        "ToggleMarkup",
                        "Share",
                        "ToggleOverflow",
                    ],
                    "SVG" => &[
                        "ZoomOut",
                        "ZoomIn",
                        "Named",
                        "FocusSearch",
                        "OpenReadingAssistant",
                        "FitWidth",
                        "ActualSize",
                        "Backdrop Warm",
                        "Backdrop Light",
                        "Backdrop Dark",
                        "Backdrop Check",
                        "Edit RotateLeft",
                        "Edit RotateRight",
                        "ToggleMarkup",
                        "Share",
                        "ToggleOverflow",
                    ],
                    "Start" => &[
                        "StartSearchEngaged Id/StartSearchFocus Id",
                        "StartSearchEngaged Id",
                        "StartSearchFocus Id",
                        "StartView Id Grid",
                        "StartView Id List",
                        "Perform Id Settings",
                    ],
                    _ => unreachable!(),
                };
                assert_eq!(actions, expected, "{name} {width}, fullscreen={fullscreen}");
                let img = image_of(&mut app, &cove_theme(false));
                let bar = img.get_pixel(2, 54).0;
                // Less than a control wide is a field's edge.
                let whole =
                    |along: &std::ops::RangeInclusive<f32>| along.end() - along.start() > 12.;
                for (action, along) in controls.iter().filter(|(_, along)| whole(along)) {
                    let across = (along.start() * 2. - 6.) as u32..(along.end() * 2. + 6.) as u32;
                    let ink = across
                        .flat_map(|x| (20..88).map(move |y| (x, y)))
                        .filter(|&(x, y)| pixel_diff(img.get_pixel(x, y).0, bar) > 20)
                        .count();
                    assert!(
                        ink >= 12,
                        "{name} {width}, fullscreen={fullscreen}: {action} shows {ink} pixels"
                    );
                }
            }
        }
    }
}

#[test]
fn photo_and_svg_fit_width_obeys_zoom_lock_and_moves_to_more() {
    use prev::ui::reading::controls::Control;
    for mut app in [photo_app(1280.), svg_app(1280.)] {
        app.shortcut(Action::Reading(Control::Zoom));
        app.settle(vec![]);
        assert!(!commands(&mut app).iter().any(|(cmd, _)| cmd == "FitWidth"));
        app.shortcut(Action::Reading(Control::Zoom));
        app.frame(TITLE_BAR, Size::new(NARROWEST, 820.), false);
        app.settle(vec![]);
        assert!(!commands(&mut app).iter().any(|(cmd, _)| cmd == "FitWidth"));
        let doc = app.doc();
        app.deliver(vec![Message::Image(doc, I::ToggleOverflow)]);
        app.settle(vec![]);
        let label = label_bounds(&mut app, "Tools").unwrap();
        let hits = (0..6).find_map(|slot| {
            let point = iced::Point::new(
                label.x + (slot as f32 + 0.5) * prev::ui::reading::document::PITCH,
                label.y + label.height + 22.,
            );
            app.mouse_click(point)
                .into_iter()
                .find(|m| matches!(m, Message::Image(_, I::FitWidth)))
        });
        app.deliver(vec![hits.expect("Fit Width in More")]);
        app.settle(vec![]);
        assert_eq!(image_fit(&mut app), Some(SavedFit::Width));
        assert!(label_bounds(&mut app, "Fit Width").is_some());
    }
}

#[test]
fn ui_invariant_tab_plus_keeps_pointer_and_pin_until_recent_file_is_chosen() {
    let mut app = fixture(1100.);
    let second = app._dir.path().join("Slides.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open = app.prev.open_paths(vec![second]);
    app.absorb(open);
    finish(&mut app);
    let third = app._dir.path().join("Feedback.pdf");
    numbered_packet(&third, &[(612, 792); 2]);
    app.recent(std::slice::from_ref(&third));
    let theme = app.prev.theme.clone();
    let _ = render_app_rgba(&mut app, theme);
    let strip = app.window().strip.bounds.get().unwrap();
    let plus = iced::Point::new(strip.x + strip.width - 20., strip.y + 16.);
    toolbar_click(&mut app, plus);
    assert_eq!(app.window().strip.plus_menu, tabs::PlusMenu::Pinned);
    let row = label_bounds(&mut app, "Feedback.pdf").unwrap().center();
    move_pointer(&mut app, row);
    assert!(matches!(
        reading_cursor(&mut app),
        mouse::Interaction::Idle | mouse::Interaction::Pointer
    ));
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert_eq!(app.window().strip.plus_menu, tabs::PlusMenu::Pinned);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(&mut app);
    assert_eq!(
        app.prev.tab_showing(&third),
        Some(app.doc()),
        "recent row failed to open; menu: {:?}",
        app.window().strip.plus_menu
    );
}

#[test]
fn ui_invariant_scroll_thumb_matches_visible_fraction_and_retracts_promptly() {
    // The thumb stays visible. The extra width holds for 90 ms, then
    // retracts over 120 ms. Use the same clock for all four readers.
    let width = 800.;
    let mut md = App::open_with(
        "essay.md",
        |path| {
            std::fs::write(path, "A line of readable feedback.\n\n".repeat(32)).unwrap();
        },
        held,
    );
    finish(&mut md);
    let mut readers = vec![("PDF", fixture(width)), ("Markdown", md)];
    for name in ["photo.png", "drawing.svg"] {
        let mut app = App::open_with(
            name,
            |p| {
                if name.ends_with("svg") {
                    std::fs::write(p, r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="1400"><rect width="640" height="1400" fill="white"/></svg>"#).unwrap();
                } else {
                    ImageFixture::rgb(p, 640, 1400, [245; 3]);
                }
            },
            held,
        );
        finish(&mut app);
        app.shortcut(Action::ActualSize);
        readers.push((name, app));
    }
    for (name, mut app) in readers {
        app.frame(TITLE_BAR, Size::new(width, 500.), false);
        let mut stage = motion::Stage::new(app, true);
        let (view, content, _) = stage
            .app
            .scrollers()
            .into_iter()
            .filter(|(v, c, _)| c.height > v.height)
            .max_by(|a, b| a.0.width.total_cmp(&b.0.width))
            .unwrap_or_else(|| panic!("{name}: no vertical scrolling"));
        let right = view.x + view.width;
        let track = view.height - 18. - if content.width > view.width { 8. } else { 0. };
        let expected = (track * view.height / content.height).clamp(32., track);
        let length = |rgba: &[u8], inset: usize| {
            let x = right as usize - inset;
            (view.y as usize..(view.y + view.height) as usize)
                .filter(|&y| {
                    let i = 4 * (y * width as usize + x);
                    rgb_near([rgba[i], rgba[i + 1], rgba[i + 2]], scroll_rgb(false).0, 4)
                })
                .count() as f32
        };
        let rest = stage.picture();
        let actual = length(&rest, 6);
        assert!(
            (actual - expected).abs() <= 3.,
            "{name}: {actual} pt thumb, expected {expected} from viewport {view:?}, content {content:?}"
        );
        assert_eq!(length(&rest, 11), 0., "{name} already wide");
        stage.app.pointer = mouse::Cursor::Available(iced::Point::new(right - 5., view.center_y()));
        for _ in 0..17 {
            stage.frame(vec![]);
        }
        assert!(
            length(&stage.picture(), 11) >= expected - 6.,
            "{name}: failed to expand"
        );
        stage.app.pointer = mouse::Cursor::Available(view.center());
        for _ in 0..9 {
            stage.frame(vec![]);
        }
        assert!(
            length(&stage.picture(), 11) >= expected - 6.,
            "{name}: collapsed during hold"
        );
        for _ in 0..20 {
            stage.frame(vec![]);
        }
        let settled = stage.picture();
        assert_eq!(length(&settled, 11), 0., "{name}: wide after 240 ms");
        assert_eq!(length(&settled, 6), actual, "{name}: resting thumb changed");
    }
}
