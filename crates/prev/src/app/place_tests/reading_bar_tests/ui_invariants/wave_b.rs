//! Reproducible full-window review views for the wide toolbar and Finder drop.
//! The extra assertions run during the UI gate without writing any pictures.
use super::*;
use prev_store::settings::EdgeSplitDelay;

fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

fn shade(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

fn prepare(app: &mut App, size: Size, fullscreen: bool, dark: bool) {
    app.prev.theme = cove(dark);
    app.pointer = mouse::Cursor::Unavailable;
    app.frame(if fullscreen { 0. } else { TITLE_BAR }, size, fullscreen);
    finish(app);
}

fn drag(app: &mut App, point: Option<iced::Point>) {
    let doc = app.doc();
    let _ = app.prev.pdf_mut(doc).unwrap().drag_over_with_info(
        point.map(|p| (p.x, p.y)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    app.settle(vec![]);
}

fn check_drop(dark: bool, out: Option<&Path>) {
    let mut app = fixture(1120.);
    let theme = cove(dark);
    prepare(&mut app, Size::new(1120., 760.), false, dark);
    let _ = premium_a::image_of(&mut app, &theme);
    let blank = iced::Point::new(560., 185.);
    drag(&mut app, Some(blank));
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
        drag(&mut app, Some(point));
        let img = premium_a::image_of(&mut app, &theme);
        for (index, card) in cards.iter().enumerate() {
            // Two samples well inside the painted card, away from title ink.
            for dx in [-93., 93.] {
                let p = img
                    .get_pixel(((card.x + dx) * 2.) as u32, (card.y * 2.) as u32)
                    .0;
                let expected = if selected == Some(index) { lit } else { idle };
                assert_eq!(
                    &p[..3],
                    &expected,
                    "{state}, dark {dark}, card {index} at {card:?}"
                );
            }
        }
        if let Some(out) = out
            && state != "off-add"
        {
            img.save(out.join(format!("98-wave-b-drop-{state}-{}.png", shade(dark))))
                .unwrap();
        }
    }
    drag(&mut app, None);
    assert!(!app.pdf().has_canvas_drop_overlay());
    for name in ["Add to This PDF", "Open in New Tab"] {
        assert!(
            label_bounds(&mut app, name).is_none(),
            "card survived DragEvent::Left"
        );
    }
}

#[test]
fn ui_invariant_wave_b_finder_leaves_no_selected_card_on_blank_canvas() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        check_drop(dark, None);
    }
}

fn settings(dark: bool, out: Option<&Path>) {
    let mut app = fixture(1080.);
    app.prev.settings_path = Some(app._dir.path().join("edge-drag.toml"));
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = settings_view::SettingsTab::General;
    prepare(&mut app, Size::new(1080., 850.), false, dark);
    let header = label_bounds(&mut app, "Edge-Drag Split").unwrap();
    let buttons = ["Brief hold", "Instant", "Off"].map(|s| label_bounds(&mut app, s).unwrap());
    assert!(buttons[0].y > header.y && buttons[2].y + buttons[2].height < app.size.height);
    for pair in buttons.windows(2) {
        assert!(pair[0].x + pair[0].width < pair[1].x);
        assert!((pair[0].center_y() - pair[1].center_y()).abs() < 1.);
    }
    assert_eq!(
        app.prev.settings.edge_split_delay,
        EdgeSplitDelay::BriefHold
    );
    for (label, state, name) in [
        ("Brief hold", EdgeSplitDelay::BriefHold, "brief-hold"),
        ("Instant", EdgeSplitDelay::Instant, "instant"),
        ("Off", EdgeSplitDelay::Off, "off"),
    ] {
        toolbar_click_label(&mut app, label);
        finish(&mut app);
        assert_eq!(app.prev.settings.edge_split_delay, state);
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        if let Some(out) = out {
            render_with_theme(
                &mut app,
                cove(dark),
                out,
                &format!("99-wave-b-settings-{name}-{}.png", shade(dark)),
            );
        }
    }
}

#[test]
fn ui_invariant_wave_b_edge_drag_settings_are_aligned_and_clickable() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for dark in [false, true] {
        settings(dark, None);
    }
}

fn named_sample(name: &str, photo: bool) -> App {
    // Optional staged samples from the existing visual audit. The generated
    // fallback makes a plain checkout self-contained.
    let samples = std::env::var_os("PREV_WAVE_B_ART").map(PathBuf::from);
    App::open_with(
        name,
        |path| {
            if let Some(samples) = &samples {
                if photo {
                    std::fs::copy(samples.join("Coastal ridge.png"), path).unwrap();
                } else {
                    std::fs::copy(samples.join("Survey notes.md"), path).unwrap();
                    std::fs::copy(samples.join("ridge.png"), path.with_file_name("ridge.png"))
                        .unwrap();
                }
            } else if photo {
                ::image::RgbaImage::from_pixel(720, 480, ::image::Rgba([220, 140, 110, 255]))
                    .save(path)
                    .unwrap();
            } else {
                std::fs::write(path, SAMPLE_MD).unwrap();
            }
        },
        held,
    )
}

pub(super) fn pictures(out: &Path) {
    let textbook = format!("{}.pdf", equal_spacing::BIOCHEMISTRY);
    let mut pdf = named_fixture(1280., &textbook);
    for (width, height) in [(1280., 800.), (1440., 900.), (1600., 1000.), (1728., 1117.)] {
        for full in [false, true] {
            for dark in [false, true] {
                prepare(&mut pdf, Size::new(width, height), full, dark);
                let mode = if full { "fullscreen" } else { "windowed" };
                assert!(pdf.pdf().wide_full_screen_bar());
                if width >= 1600. {
                    assert!(label_bounds(&mut pdf, &textbook).is_some());
                }
                render_with_theme(
                    &mut pdf,
                    cove(dark),
                    out,
                    &format!("96-wave-b-pdf-{mode}-{width}-{}.png", shade(dark)),
                );
            }
        }
    }
    for (format, ext) in [("markdown", "md"), ("photo", "png")] {
        let name = format!(
            "Coastal Field Survey (North Pacific Observation Station, Winter Session).{ext}"
        );
        let mut sample = named_sample(&name, format == "photo");
        for width in [1600., 1728.] {
            for dark in [false, true] {
                prepare(&mut sample, Size::new(width, 960.), false, dark);
                assert!(
                    label_bounds(&mut sample, &name).is_some(),
                    "{format} name clipped at {width}"
                );
                render_with_theme(
                    &mut sample,
                    cove(dark),
                    out,
                    &format!("97-wave-b-{format}-windowed-{width}-{}.png", shade(dark)),
                );
            }
        }
    }
    for dark in [false, true] {
        check_drop(dark, Some(out));
        settings(dark, Some(out));
    }
}
