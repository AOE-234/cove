//! Probe the assembled bar, including the actual action issued by
//! each control. Never dispatch a probe: Share, Print and Open stay local.
use super::*;

pub(super) fn commands(app: &mut App) -> Vec<String> {
    let mut result = Vec::new();
    for x in (4..app.size.width as usize).step_by(8) {
        app.pointer = mouse::Cursor::Available(iced::Point::new(x as f32, 27.));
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
        if !action.is_empty() && !action.contains("BarPressed") && result.last() != Some(&action) {
            result.push(action);
        }
    }
    app.pointer = mouse::Cursor::Unavailable;
    result
}

#[test]
fn ui_invariant_default_bar_actions_match_in_wide_windows_and_full_screen() {
    for (name, mut app) in [
        ("PDF", fixture(1280.)),
        ("Markdown", markdown_app(1280.)),
        ("Photo", photo_app(1280.)),
        ("SVG", svg_app(1280.)),
        ("Start", start_app(1280., true)),
    ] {
        for width in [1280., 1728.] {
            for fullscreen in [false, true] {
                app.frame(
                    if fullscreen { 0. } else { TITLE_BAR },
                    Size::new(width, 450.),
                    fullscreen,
                );
                app.settle(vec![]);
                let actions = commands(&mut app);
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
                        "ReadingShortcut FitWidth",
                        "ReadingShortcut ZoomToFit",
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
        // Locked, the button still answers, and offers the unlock.
        assert!(commands(&mut app).iter().any(|cmd| cmd == "FitWidth"));
        let doc = app.doc();
        let fit = image_fit(&mut app);
        app.deliver(vec![Message::Image(doc, I::FitWidth)]);
        app.settle(vec![]);
        assert_eq!(image_fit(&mut app), fit);
        toolbar_click_label(&mut app, "Unlock Zoom");
        assert!(!app.prev.menu_state().reading.locks.zoom);
        app.frame(TITLE_BAR, Size::new(340., 820.), false);
        app.settle(vec![]);
        assert!(!commands(&mut app).iter().any(|cmd| cmd == "FitWidth"));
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
    draw_only(&mut app, &theme);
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
                    pixel_diff(rgba[i..i + 4].try_into().unwrap(), scroll_palette(false).0) < 5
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

/// The macOS release the `standing/*.png` references were drawn on. The bar
/// uses macOS's own symbols and system font, which another release draws a
/// pixel or two differently, enough to move the first icon.
const REFERENCE_MACOS: u32 = 27;

fn macos_major() -> Option<u32> {
    let out = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    String::from_utf8(out.stdout)
        .ok()?
        .trim()
        .split('.')
        .next()?
        .parse()
        .ok()
}

pub(super) fn reference_mac(name: &str, pictures: &str) -> bool {
    let major = macos_major();
    if major != Some(REFERENCE_MACOS) {
        // The public build machines run an older macOS. A different local
        // release must be checked by eye before replacing any pictures.
        assert!(
            std::env::var_os("CI").is_some(),
            "the {name} references were drawn on macOS {REFERENCE_MACOS}, \
             this Mac runs {major:?}: check the pictures by eye and retake {pictures}"
        );
        eprintln!(
            "{name} picture comparison skipped: references drawn on macOS \
             {REFERENCE_MACOS}, this build machine runs {major:?}"
        );
        return false;
    }
    true
}

#[test]
fn ui_invariant_complete_default_bars_keep_their_icons() {
    // 1280 pt at 2x, the entire 54 pt bar including disabled icons.
    // The five PNGs are offscreen samples of Cove 0.14.9 on macOS 27.2.1.
    // Photo and SVG retaken with Fit Width beside the Fit toggle.
    // Compare local patches so removing one small icon cannot be hidden
    // by a large expanse of blank paper. Allow minor antialiasing noise.
    if !reference_mac("default-bar", "standing/*.png") {
        return;
    }
    let pdf = pdf_fixture_with(1280., "Coastal survey.pdf", |p| {
        numbered_packet(p, &[(612, 792); 12]);
    });
    let retake = std::env::var_os("PREV_RETAKE_STANDING_PICTURES");
    for (name, mut app, reference) in [
        ("PDF", pdf, include_bytes!("standing/PDF.png").as_slice()),
        (
            "Markdown",
            markdown_app(1280.),
            include_bytes!("standing/Markdown.png"),
        ),
        (
            "Photo",
            photo_app(1280.),
            include_bytes!("standing/Photo.png"),
        ),
        ("SVG", svg_app(1280.), include_bytes!("standing/SVG.png")),
        (
            "Start",
            start_app(1280., true),
            include_bytes!("standing/Start.png"),
        ),
    ] {
        app.frame(TITLE_BAR, Size::new(1280., 450.), false);
        app.settle(vec![]);
        let theme = cove_theme(false);
        let (w, h, rgba) = render_top_rgba(&mut app, theme, 54.);
        // Retake after a deliberate change, then check the pictures by eye
        // and copy the changed ones over `standing/*.png`.
        if let Some(out) = &retake {
            let file = std::path::Path::new(out).join(format!("{name}.png"));
            ::image::RgbaImage::from_raw(w, h, rgba)
                .unwrap()
                .save(file)
                .unwrap();
            continue;
        }
        let original = ::image::load_from_memory(reference).unwrap().to_rgba8();
        assert_eq!(original.dimensions(), (w, h));
        let mut changes = vec![0; (w / 32) as usize];
        for (i, (now, was)) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(original.pixels())
            .enumerate()
        {
            if pixel_diff(*now, was.0) > 32 {
                changes[i % w as usize / 32] += 1;
            }
        }
        for (i, changed) in changes.into_iter().enumerate() {
            assert!(
                changed < 32,
                "{name} at x={}..{} pt: {changed} changed pixels",
                i * 16,
                (i + 1) * 16
            );
        }
    }
    assert!(retake.is_none(), "pictures retaken, unset the variable");
}

/// In a narrow window ⋯ holds Save. A typed description is an edit like any
/// other, so it can be saved from there.
#[test]
fn more_saves_a_photo_description() {
    let mut app = photo_app(340.);
    let doc = app.doc();
    let details =
        prev::image::window::Message::InspectorLoaded(0, Default::default(), true, vec![]);
    app.deliver(vec![Message::Image(doc, details)]);
    app.deliver(vec![Message::Image(
        doc,
        I::DescriptionChanged("Resubmit by Friday".into()),
    )]);
    app.deliver(vec![Message::Image(doc, I::ToggleOverflow)]);
    app.settle(vec![]);
    let at = label_bounds(&mut app, "Save")
        .expect("Save in More")
        .center();
    let sent = app.mouse_click(at);
    assert!(
        sent.iter().any(|m| matches!(m, Message::Image(_, I::Save))),
        "{sent:?}"
    );
    app.deliver(sent);
    prev_test_kit::reading::wait_for(&mut app, |a| {
        a.prev.save_state(doc) == prev::saving::SaveState::Saved
    });
    let bytes = std::fs::read(app._dir.path().join("lab-bench.png")).unwrap();
    assert_eq!(
        prev_image::metadata::read(&bytes).description.as_deref(),
        Some("Resubmit by Friday")
    );
}

/// The blank end of a narrow window's Contents is still the list: a click
/// there must not reach the page under it.
#[test]
fn a_click_in_blank_contents_never_reaches_the_page() {
    let mut app = markdown_app(520.);
    let doc = app.doc();
    app.deliver(vec![Message::Markdown(
        doc,
        prev::markdown::Message::Outline,
    )]);
    app.settle(vec![]);
    let at = iced::Point::new(120., 640.);
    let sent = app.mouse_click(at);
    app.deliver(sent);
    let pressed = app.probe(|p| {
        p.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            ))],
            &mut vec![],
        )
        .1
    });
    assert_eq!(pressed, [iced::event::Status::Captured]);
}
