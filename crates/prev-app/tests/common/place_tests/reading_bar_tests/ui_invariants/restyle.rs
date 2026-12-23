//! Unified segmented switches in Settings & Export, dimmed paper
//! tones in dark mode, list-selection parity with Start, side-panel title
//! parity, and Start/reading-bar search box parity.

use super::*;
use pdf_window::PageAction;
use prev_test_kit::reading::cove_theme as cove;
use settings_view::SettingsTab;

fn settings_over(mut app: App, width: f32, tab: SettingsTab) -> App {
    let height = app.size.height;
    app = open_settings_tab(app, tab);
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    rgb_near(a, b, 3)
}

fn at(image: &::image::RgbaImage, x: f32, y: f32) -> [u8; 3] {
    px_rgb(image, x, y)
}

fn run(
    image: &::image::RgbaImage,
    (x, y): (f32, f32),
    (dx, dy): (f32, f32),
    colors: &[[u8; 3]],
) -> (f32, f32) {
    let far = |way: f32| {
        let mut reached = 0.;
        for step in 1.. {
            let d = step as f32 / 2. * way;
            let (nx, ny) = (x + dx * d, y + dy * d);
            if nx < 0.
                || ny < 0.
                || (nx * 2.) as u32 >= image.width()
                || (ny * 2.) as u32 >= image.height()
                || !colors.iter().any(|c| near(at(image, nx, ny), *c))
            {
                break;
            }
            reached = d;
        }
        reached
    };
    (far(-1.), far(1.))
}

fn laser(dark: bool) -> ([u8; 3], [u8; 3]) {
    if dark {
        ([23, 21, 19], [60, 56, 52])
    } else {
        ([234, 228, 219], [255, 255, 255])
    }
}

/// The label operation returns content coordinates even after scrolling.
fn switch_bounds(app: &mut App, label: &str) -> Option<Rectangle> {
    let mut bounds = label_bounds(app, label)?;
    let point = iced::Point::new(480., 370.);
    let scrolled = app
        .scrollers()
        .into_iter()
        .rev()
        .find(|(view, _, _)| view.contains(point));
    if let Some((_, _, scroll)) = scrolled {
        bounds.y -= scroll.y;
    }
    Some(bounds)
}

fn check_switch(
    app: &mut App,
    rows: &[&[&str]],
    chosen: &str,
    width: f32,
    dark: bool,
    scene: &str,
) {
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
    let image = image_of(app, &cove(dark));
    let (track, pill) = laser(dark);
    for (row, labels) in rows.iter().enumerate() {
        let middle = switch_bounds(app, labels[0])
            .unwrap_or_else(|| panic!("{scene}: {}", labels[0]))
            .center_y();
        for &label in *labels {
            let bounds = switch_bounds(app, label).unwrap_or_else(|| panic!("{scene}: {label}"));
            assert!(
                (bounds.center_y() - middle).abs() <= 0.5,
                "{scene}: {label}'s row"
            );
            let fill = if label == chosen { pill } else { track };
            assert!(
                near(at(&image, bounds.x - 3., bounds.center_y()), fill),
                "{scene}: {label}"
            );
        }
        let first = label_bounds(app, labels[0]).unwrap();
        let line = middle - 9.;
        let end = |way: f32| {
            let (mut last, mut x) = (first.center_x(), first.center_x());
            while (x - last).abs() <= 3. && x >= 0. && x < image.width() as f32 / 2. {
                let seen = at(&image, x, line);
                if near(seen, track) || near(seen, pill) {
                    last = x;
                }
                x += way / 2.;
            }
            last
        };
        assert!(
            (end(1.) - end(-1.) + 0.5 - (width - 2.)).abs() <= 2.5,
            "{scene}: width"
        );
        if row == 0 {
            let height = 32. * rows.len() as f32;
            let (up, down) = labels
                .iter()
                .filter(|&&l| l != chosen)
                .map(|l| {
                    run(
                        &image,
                        (label_bounds(app, l).unwrap().x - 3., middle),
                        (0., 1.),
                        &[track],
                    )
                })
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
                .unwrap();
            assert!(
                (down - up + 0.5 - (height - 2.)).abs() <= 1.,
                "{scene}: height"
            );
        }
    }
}

fn press_through(app: &mut App, rows: &[&[&str]], width: f32, dark: bool, scene: &str) {
    let labels: Vec<_> = rows.iter().flat_map(|row| row.iter()).collect();
    for label in labels.into_iter().rev() {
        let bounds = switch_bounds(app, label).unwrap();
        toolbar_click(app, bounds.center());
        finish(app);
        check_switch(
            app,
            rows,
            label,
            width,
            dark,
            &format!("{scene}, {label}, dark={dark}"),
        );
    }
}

#[test]
fn ui_invariant_settings_and_export_switches_and_dimmed_tones() {
    use prev_store::settings::CoveTone;
    type Rows = &'static [&'static [&'static str]];
    let pages: [(SettingsTab, Rows); 3] = [
        (
            SettingsTab::General,
            &[
                &["In Tabs", "In Separate Windows"],
                &["Brief Hold", "Instant", "Off"],
            ],
        ),
        (
            SettingsTab::Reading,
            &[
                &["Slow", "Normal", "Fast"],
                &["Same Distance", "Keep Pages Aligned"],
                &["Edge to Edge", "Small", "Wide", "Extra Wide"],
            ],
        ),
        (
            SettingsTab::Appearance,
            &[
                &["Warm Cream", "Soft Stone"],
                &["System", "Light", "Dark"],
                &["Cove", "System Accent", "Custom"],
            ],
        ),
    ];
    let quality: &[&[&str]] = &[&["Low", "Medium", "High", "Best"]];
    for dark in [false, true] {
        for (tab, switches) in pages {
            let mut app = settings_over(fixture(960.), 960., tab);
            for labels in switches {
                // Updates can put the Edge-Drag row below the Settings footer.
                // Scroll it into view before testing every choice and its pixels.
                if labels[0] == "Brief Hold" {
                    let y = label_bounds(&mut app, labels[0]).unwrap().center_y();
                    if y > 450. {
                        wheel_at(&mut app, iced::Point::new(480., 370.), 370. - y);
                    }
                }
                if !(dark && labels[0] == "Warm Cream") {
                    press_through(&mut app, &[labels], 472., dark, "Settings");
                }
            }
        }
        if cfg!(feature = "mcp") {
            let mut assist = settings_over(fixture(960.), 960., SettingsTab::Assistant);
            press_through(&mut assist, &[&["Setup", "Agents"]], 472., dark, "Settings");
            assert_eq!(assist.prev.settings_tab, SettingsTab::Assistant);
        }

        let mut pdf = fixture(1000.);
        load_test_fonts();
        pdf.send_pdf(P::PageAction(PageAction::Export));
        finish(&mut pdf);
        press_through(
            &mut pdf,
            &[&["PDF", "PNG", "JPEG", "TIFF", "WebP"]],
            440.,
            dark,
            "Export PDF",
        );
        toolbar_click_label(&mut pdf, "JPEG");
        press_through(
            &mut pdf,
            &[&["72 dpi", "150 dpi", "300 dpi", "600 dpi"]],
            440.,
            dark,
            "Export PDF",
        );
        press_through(&mut pdf, quality, 440., dark, "Export PDF");

        let mut photo = photo_app(1000.);
        photo.send_image(I::Export);
        finish(&mut photo);
        press_through(
            &mut photo,
            &[&["PNG", "JPEG", "WebP", "TIFF", "BMP"]],
            440.,
            dark,
            "Export photo",
        );
        toolbar_click_label(&mut photo, "JPEG");
        press_through(&mut photo, quality, 440., dark, "Export photo");

        let mut svg = svg_app(1000.);
        svg.send_image(I::Export);
        finish(&mut svg);
        for rows in [
            &[&["PNG", "JPEG", "WebP"][..]][..],
            &[&["@1x", "@2x", "@3x", "Custom"]],
            &[&["Transparent", "White", "Black"]],
        ] {
            press_through(&mut svg, rows, 440., dark, "Export SVG");
        }
        toolbar_click_label(&mut svg, "JPEG");
        press_through(&mut svg, quality, 440., dark, "Export SVG");

        let filled = rgb(ui::Scheme::of(&cove(dark)).filled);
        for app in [&mut pdf, &mut photo, &mut svg] {
            let image = image_of(app, &cove(dark));
            let button = label_bounds(app, "Export…").unwrap();
            assert!(near(at(&image, button.x - 4., button.center_y()), filled));
        }
    }

    // Dimmed paper tones in Dark mode remain readable (>=4.5:1 across accents) and clickable ahead of time.
    let mut app = settings_over(fixture(960.), 960., SettingsTab::Appearance);
    let max_ink = |a: &mut App, image: &::image::RgbaImage, label: &str| {
        let b = label_bounds(a, label).unwrap();
        let under = at(image, b.x - 3., b.center_y());
        ((b.y * 2.) as u32..((b.y + b.height) * 2.) as u32)
            .flat_map(|y| ((b.x * 2.) as u32..((b.x + b.width) * 2.) as u32).map(move |x| (x, y)))
            .map(|(x, y)| {
                let p = image.get_pixel(x, y).0;
                wcag_contrast([p[0], p[1], p[2]], under)
            })
            .fold(1.0_f64, f64::max)
    };
    let dark_themes = [
        ("Cove", cove(true)),
        (
            "System blue",
            ui::scheme::theme(
                "System".into(),
                Color::from_rgb8(0x00, 0x7A, 0xFF),
                true,
                false,
            ),
        ),
        (
            "Custom yellow",
            ui::scheme::theme(
                "Custom".into(),
                Color::from_rgb8(0xF9, 0xA8, 0x25),
                true,
                false,
            ),
        ),
    ];
    for (accent, theme) in dark_themes {
        for chosen_tone in [CoveTone::WarmCream, CoveTone::SoftStone] {
            app.prev.settings.cove_tone = chosen_tone;
            app.prev.theme = theme.clone();
            app.settle(vec![]);
            assert!(
                label_bounds(&mut app, "Used in light mode.").is_some(),
                "{accent}"
            );
            let image = image_of(&mut app, &theme);
            let bright = max_ink(&mut app, &image, "System Accent");
            for label in ["Warm Cream", "Soft Stone"] {
                let ratio = max_ink(&mut app, &image, label);
                assert!(
                    (4.5..bright - 1.5).contains(&ratio),
                    "{accent} {chosen_tone:?} {label}: {ratio:.2} vs {bright:.2}"
                );
            }
            if accent == "Cove" && chosen_tone == CoveTone::WarmCream {
                let chosen = label_bounds(&mut app, "Warm Cream").unwrap();
                assert!(!near(
                    at(&image, chosen.x - 3., chosen.center_y()),
                    laser(true).1
                ));
            }
        }
    }
    app.prev.settings.cove_tone = CoveTone::WarmCream;
    app.prev.theme = cove(true);
    app.settle(vec![]);
    toolbar_click_label(&mut app, "Soft Stone");
    assert_eq!(app.prev.settings.cove_tone, CoveTone::SoftStone);
}

#[test]
fn ui_invariant_list_selection_panel_titles_and_search_box_match_across_surfaces() {
    ui::motion::set_reduced(true);

    // 1. Contents, Markdown Outline, and Search Results match Start's selected-row styling.
    let mut results = search_results::guide(1140.);
    search_results::find(&mut results);
    toolbar_click_label(&mut results, "40 of 60");
    finish(&mut results);
    let mut notes = notes_app(1100.);
    notes.send_markdown(M::Outline);
    finish(&mut notes);
    let outline = contents::outlined(search_results::guide(1100.));
    for (mut app, here, elsewhere) in [
        (outline, "The changing shoreline", "Storm surge and tides"),
        (notes, "1. Sediment", "2. Tidal Inundation"),
        (results, "Coastal habitats", "...the shallow"),
    ] {
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        let find = |a: &mut App, start: &str| {
            laid_out_labels(a)
                .into_iter()
                .filter(|(_, b)| b.x < 240. && b.y > 60.)
                .find(|(t, _)| t.starts_with(start))
                .map(|(_, b)| b)
                .unwrap_or_else(|| {
                    let page = label_bounds(a, "Page 14").unwrap();
                    let (.., scrolled) = search_results::results_list(a);
                    Rectangle {
                        y: page.center_y() - scrolled.y
                            + 15.
                            + if start == here { 0. } else { 46. },
                        width: 150.,
                        height: 32.,
                        ..page
                    }
                })
        };
        let (here_at, other_at) = (find(&mut app, here), find(&mut app, elsewhere));
        for dark in [false, true] {
            let theme = cove(dark);
            let scheme = ui::Scheme::of(&theme);
            let image = image_of(&mut app, &theme);
            let fill = rgb(scheme.tool_sel);
            let edge_c = ui::style::picked_outline(&scheme, scheme.chrome);
            let edge = rgb(ui::reading::find_marks::mix(
                scheme.tool_sel,
                edge_c,
                edge_c.a,
            ));
            let beside = (here_at.x - 2., here_at.center_y());
            assert!(near(at(&image, beside.0, beside.1), fill));
            let (back, _) = run(&image, beside, (1., 0.), &[fill]);
            assert!(
                [0.5, 1., 1.5]
                    .iter()
                    .any(|d| near(at(&image, beside.0 + back - d, beside.1), edge))
            );
            assert!(
                i32::from(edge[0]) - i32::from(edge[2]) > 45
                    && wcag_contrast(edge, rgb(scheme.chrome)) >= 3.
            );
            let title = rgb(ui::reading::title(&theme));
            assert!(
                premium_a::color_box(&image, title, here_at, 1).is_some()
                    && wcag_contrast(title, fill) >= 7.
            );
            assert!(near(
                at(&image, other_at.x - 2., other_at.center_y()),
                rgb(scheme.chrome)
            ));
        }
    }

    // 2. Assistant title matches Inspector title.
    let mut inspector = search_results::guide(1100.);
    inspector.send_pdf(P::ToggleInspector);
    finish(&mut inspector);
    let mut assistant = search_results::guide(1100.);
    assistant.prev.settings_path = Some(assistant._dir.path().join("settings.toml"));
    let doc = assistant.doc();
    assistant.deliver(vec![
        Message::AssistantModeSelected(settings::AssistantMode::SidePanel),
        Message::Pdf(doc, P::OpenReadingAssistant),
    ]);
    assistant.settle(vec![]);
    let (a, b) = (
        label_bounds(&mut inspector, "Inspector").unwrap(),
        label_bounds(&mut assistant, "Assistant").unwrap(),
    );
    assert!((a.y - b.y).abs() <= 0.01 && (a.height - b.height).abs() <= 0.01);
    for dark in [false, true] {
        let theme = cove(dark);
        let title = rgb(ui::reading::title(&theme));
        let ia = premium_a::color_box(&image_of(&mut inspector, &theme), title, a, 1).unwrap();
        let ib = premium_a::color_box(&image_of(&mut assistant, &theme), title, b, 1).unwrap();
        assert!((ia.y - ib.y).abs() <= 1.);
    }

    // 3. Start search box matches reading bar search box geometry & caps.
    let mut start = start_app(window_for(960.), true);
    let mut bar = fixture(window_for(1100.));
    let find_box = |a: &mut App, dark: bool| {
        let keys = label_bounds(a, "Ctrl+F").unwrap();
        let img = image_of(a, &cove(dark));
        let from = (keys.x - 4., 15.);
        let (l, r) = run(&img, from, (1., 0.), &[at(&img, from.0, from.1)]);
        (img, keys, from.0 + l, from.0 + r)
    };
    for dark in [false, true] {
        let (a_img, a_keys, a_l, a_r) = find_box(&mut start, dark);
        let (b_img, b_keys, b_l, b_r) = find_box(&mut bar, dark);
        assert!(
            (a_keys.y - b_keys.y).abs() <= 0.5 && (a_keys.height - b_keys.height).abs() <= 0.01
        );
        let cut = |img: &::image::RgbaImage, x: f32, w: u32| {
            ::image::imageops::crop_imm(img, (x * 2.).round() as u32, 0, w, 104).to_image()
        };
        for (a_crop, b_crop) in [
            (cut(&a_img, a_l - 4., 150), cut(&b_img, b_l - 4., 150)),
            (cut(&a_img, a_r - 26., 60), cut(&b_img, b_r - 26., 60)),
        ] {
            let off = a_crop
                .enumerate_pixels()
                .filter(|(x, y, px)| {
                    (x.saturating_sub(1)..=(x + 1).min(b_crop.width() - 1))
                        .all(|nx| pixel_diff(px.0, b_crop.get_pixel(nx, *y).0) > 24)
                })
                .count();
            // Letters may start on another quarter of a pixel.
            assert!(off < 40, "dark {dark}: {off} px differ");
        }
        assert!((334. ..=339.).contains(&(a_r - a_l)) && b_r - b_l < 200.);
    }
}
