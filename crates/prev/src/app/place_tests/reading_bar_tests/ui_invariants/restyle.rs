//! Wish #272: one look for choices, for the row a list is at, for the side
//! panels' titles and for the search boxes.

use super::premium_a::{image_of, rgb};
use super::*;
use pdf_window::PageAction;
use settings_view::SettingsTab;

fn cove(dark: bool) -> Theme {
    ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true)
}

fn settings_app(width: f32, tab: SettingsTab) -> App {
    settings_over(start_app(960., false), width, tab)
}

fn settings_over(mut app: App, width: f32, tab: SettingsTab) -> App {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = tab;
    let height = app.size.height;
    app.frame(TITLE_BAR, Size::new(width, height), false);
    app
}

/// Writes 2x pictures of every restyled place into `COVE_RESTYLE_PROOFS`.
#[test]
fn restyle_pictures() {
    let Some(out) = std::env::var_os("COVE_RESTYLE_PROOFS") else {
        return;
    };
    let out = Path::new(&out);
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let both = |app: &mut App, name: &str| {
        for (dark, shade) in [(false, "light"), (true, "dark")] {
            render_with_theme(app, cove(dark), out, &format!("{name}-{shade}.png"));
        }
    };
    for (width, narrow) in [(960., ""), (420., "-narrow")] {
        for (tab, name) in [
            (SettingsTab::General, "general"),
            (SettingsTab::Reading, "reading"),
            (SettingsTab::Appearance, "appearance"),
            (SettingsTab::Assistant, "assistant"),
            (SettingsTab::AssistantAgents, "assistant-agents"),
        ] {
            both(
                &mut settings_app(width, tab),
                &format!("settings-{name}{narrow}"),
            );
            if tab == SettingsTab::Reading {
                let mut more = settings_app(width, tab);
                more.prev.more_reading_options = true;
                both(&mut more, &format!("settings-reading-more{narrow}"));
            }
        }
        let mut pdf = search_results::guide(width);
        pdf.frame(TITLE_BAR, Size::new(width, 700.), false);
        pdf.deliver(vec![Message::Pdf(
            pdf.doc(),
            P::PageAction(PageAction::Export),
        )]);
        finish(&mut pdf);
        both(&mut pdf, &format!("export-pdf{narrow}"));
        toolbar_click_label(&mut pdf, "JPEG");
        finish(&mut pdf);
        both(&mut pdf, &format!("export-pdf-jpeg{narrow}"));
        for (mut app, name) in [(photo_app(width), "photo"), (svg_app(width), "svg")] {
            app.deliver(vec![Message::Image(app.doc(), I::Export)]);
            finish(&mut app);
            both(&mut app, &format!("export-{name}{narrow}"));
            toolbar_click_label(&mut app, "JPEG");
            finish(&mut app);
            both(&mut app, &format!("export-{name}-jpeg{narrow}"));
        }
        let mut notes = markdown_app(width);
        notes.deliver(vec![Message::Markdown(notes.doc(), M::Export)]);
        finish(&mut notes);
        both(&mut notes, &format!("export-markdown{narrow}"));
    }

    both(
        &mut contents::outlined(search_results::guide(1100.)),
        "selected-outline-pdf",
    );
    let mut notes = premium_c_pictures::notes_app(1100.);
    notes.deliver(vec![Message::Markdown(notes.doc(), M::Outline)]);
    finish(&mut notes);
    both(&mut notes, "selected-outline-markdown");
    let mut found = search_results::guide(1140.);
    search_results::find(&mut found);
    toolbar_click_label(&mut found, "40 of 60");
    finish(&mut found);
    found.pointer = mouse::Cursor::Unavailable;
    both(&mut found, "selected-search-result");

    let mut inspector = search_results::guide(1100.);
    inspector.deliver(vec![Message::Pdf(inspector.doc(), P::ToggleInspector)]);
    finish(&mut inspector);
    both(&mut inspector, "title-inspector");
    both(&mut assistant_panel(1100.), "title-assistant");

    both(&mut start_app(960., true), "search-start");
    let mut typed = start_app(960., true);
    let id = typed.id;
    typed.deliver(vec![
        Message::StartSearchFocus(id, true),
        Message::StartQuery(id, "latin".into()),
    ]);
    typed.settle(vec![]);
    both(&mut typed, "search-start-typed");
    let mut narrow = start_app(960., true);
    narrow.frame(TITLE_BAR, Size::new(480., 600.), false);
    both(&mut narrow, "search-start-narrow");
    let mut bar = search_results::guide(1100.);
    bar.shortcut(Action::Find);
    finish(&mut bar);
    both(&mut bar, "search-reading-bar");
}

fn assistant_panel(width: f32) -> App {
    let mut app = search_results::guide(width);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    let doc = app.doc();
    app.deliver(vec![
        Message::AssistantModeSelected(settings::AssistantMode::SidePanel),
        Message::Pdf(doc, P::OpenReadingAssistant),
    ]);
    app.settle(vec![]);
    app
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= 3)
}

fn at(image: &::image::RgbaImage, x: f32, y: f32) -> [u8; 3] {
    let p = image.get_pixel((x * 2.) as u32, (y * 2.) as u32).0;
    [p[0], p[1], p[2]]
}

/// How far, in points, `colors` go on from a point each way along an axis.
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
            let (x, y) = (x + dx * d, y + dy * d);
            let outside = x < 0. || y < 0.;
            if outside
                || (x * 2.) as u32 >= image.width()
                || (y * 2.) as u32 >= image.height()
                || !colors.iter().any(|color| near(at(image, x, y), *color))
            {
                break;
            }
            reached = d;
        }
        reached
    };
    (far(-1.), far(1.))
}

/// The Laser menu's switch, as sampled from it for the approved previews:
/// its track, and the pill on it.
fn laser(dark: bool) -> ([u8; 3], [u8; 3]) {
    if dark {
        ([23, 21, 19], [60, 56, 52])
    } else {
        ([234, 228, 219], [255, 255, 255])
    }
}

/// Checks that `rows` are the rows of one switch `width` points wide and
/// that only `chosen` is on its pill.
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
        let middle = label_bounds(app, labels[0])
            .unwrap_or_else(|| panic!("{scene}: no {}", labels[0]))
            .center_y();
        for label in *labels {
            let bounds = label_bounds(app, label).unwrap_or_else(|| panic!("{scene}: no {label}"));
            assert!(
                (bounds.center_y() - middle).abs() <= 0.5,
                "{scene}: {label}'s row"
            );
            let beside = at(&image, bounds.x - 3., bounds.center_y());
            let fill = if *label == chosen { pill } else { track };
            assert!(
                near(beside, fill),
                "{scene}: {label} on {beside:?}, not {fill:?}"
            );
        }
        // Along the line above the words, from the end of the first label.
        let first = label_bounds(app, labels[0]).unwrap();
        let line = middle - 9.;
        // On past the pill's edges and shade, but not off the switch.
        let end = |way: f32| {
            let mut last = first.center_x();
            let mut x = last;
            while (x - last).abs() <= 3. && x >= 0. && x < image.width() as f32 / 2. {
                let seen = at(&image, x, line);
                if near(seen, track) || near(seen, pill) {
                    last = x;
                }
                x += way / 2.;
            }
            last
        };
        let (left, right) = (end(-1.), end(1.));
        // Short of its thin edge on both sides, or of the pill's shade.
        assert!(
            (right - left + 0.5 - (width - 2.)).abs() <= 2.5,
            "{scene}: {} points wide, not {width}",
            right - left + 2.5
        );
        if row == 0 {
            let height = 32. * rows.len() as f32;
            // Where the pill is not in the way.
            let (up, down) = labels
                .iter()
                .filter(|label| **label != chosen)
                .map(|label| {
                    let x = label_bounds(app, label).unwrap().x - 3.;
                    run(&image, (x, middle), (0., 1.), &[track])
                })
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
                .unwrap();
            assert!(
                (down - up + 0.5 - (height - 2.)).abs() <= 1.,
                "{scene}: {} points tall, not {height}",
                down - up + 2.5
            );
        }
    }
}

/// Presses every choice of a switch, its first one last, and checks that the
/// pill is on it.
fn press_through(app: &mut App, rows: &[&[&str]], width: f32, dark: bool, scene: &str) {
    let labels: Vec<_> = rows.iter().flat_map(|row| row.iter()).collect();
    for label in labels.into_iter().rev() {
        toolbar_click_label(app, label);
        finish(app);
        check_switch(
            app,
            rows,
            label,
            width,
            dark,
            &format!("{scene}, {label}, dark {dark}"),
        );
    }
}

/// Wish #272: every choice in Settings is the Laser menu's switch, 32 points
/// tall and as wide as the page, with the pill under the one pressed last.
#[test]
fn ui_invariant_every_choice_in_settings_is_the_laser_switch() {
    type Rows = &'static [&'static [&'static str]];
    let pages: [(SettingsTab, Rows); 3] = [
        (
            SettingsTab::General,
            &[&["Tabs", "New windows"], &["Brief hold", "Instant", "Off"]],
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
    for dark in [false, true] {
        for (tab, switches) in pages {
            let mut app = settings_over(fixture(960.), 960., tab);
            for labels in switches {
                if dark && labels[0] == "Warm Cream" {
                    continue;
                }
                press_through(&mut app, &[labels], 472., dark, "Settings");
            }
        }
        let mut app = settings_over(fixture(960.), 960., SettingsTab::Assistant);
        press_through(&mut app, &[&["Setup", "Agents"]], 472., dark, "Settings");
        assert_eq!(app.prev.settings_tab, SettingsTab::Assistant);
    }
}

/// In Dark, Warm Cream and Soft Stone do not show: their switch is dimmed,
/// and can still be set ahead of time.
#[test]
fn ui_invariant_the_paper_tones_stay_dimmed_where_they_do_not_apply() {
    use prev_store::settings::CoveTone;
    let mut app = settings_over(fixture(960.), 960., SettingsTab::Appearance);
    let dark = cove(true);
    let image = image_of(&mut app, &dark);
    let ink = |app: &mut App, image: &::image::RgbaImage, label: &str| {
        let b = label_bounds(app, label).unwrap();
        let under = at(image, b.x - 3., b.center_y());
        let mut best = 1.0_f64;
        for y in (b.y * 2.) as u32..((b.y + b.height) * 2.) as u32 {
            for x in (b.x * 2.) as u32..((b.x + b.width) * 2.) as u32 {
                let p = image.get_pixel(x, y).0;
                best = best.max(wcag_contrast([p[0], p[1], p[2]], under));
            }
        }
        best
    };
    let bright = ink(&mut app, &image, "System Accent");
    for label in ["Warm Cream", "Soft Stone"] {
        let dim = ink(&mut app, &image, label);
        assert!(
            (4.5..bright - 2.).contains(&dim),
            "{label}: {dim:.2} of {bright:.2}"
        );
    }
    let (_, pill) = laser(true);
    let chosen = label_bounds(&mut app, "Warm Cream").unwrap();
    assert!(
        !near(at(&image, chosen.x - 3., chosen.center_y()), pill),
        "its pill is dimmed"
    );
    assert_eq!(app.prev.settings.cove_tone, CoveTone::WarmCream);
    toolbar_click_label(&mut app, "Soft Stone");
    assert_eq!(app.prev.settings.cove_tone, CoveTone::SoftStone);
}

/// Wish #272: so is every choice in Export, for each kind of document. Its
/// buttons keep their own colours.
#[test]
fn ui_invariant_every_choice_in_export_is_the_laser_switch() {
    for dark in [false, true] {
        let quality: &[&[&str]] = &[&["Low", "Medium", "High", "Best"]];
        let mut pdf = fixture(1000.);
        load_ui_fonts();
        pdf.deliver(vec![Message::Pdf(
            pdf.doc(),
            P::PageAction(PageAction::Export),
        )]);
        finish(&mut pdf);
        let formats: &[&[&str]] = &[&["PDF", "PNG", "JPEG", "TIFF", "WebP", "OpenEXR"]];
        press_through(&mut pdf, formats, 440., dark, "Export PDF");
        toolbar_click_label(&mut pdf, "JPEG");
        let dpi: &[&[&str]] = &[&["72 dpi", "150 dpi", "300 dpi", "600 dpi"]];
        press_through(&mut pdf, dpi, 440., dark, "Export PDF");
        press_through(&mut pdf, quality, 440., dark, "Export PDF");

        let mut photo = photo_app(1000.);
        photo.deliver(vec![Message::Image(photo.doc(), I::Export)]);
        finish(&mut photo);
        let formats: &[&[&str]] = &[
            &["PNG", "JPEG", "WebP", "TIFF", "BMP"],
            &["TGA", "QOI", "PPM", "OpenEXR"],
        ];
        press_through(&mut photo, formats, 440., dark, "Export photo");
        toolbar_click_label(&mut photo, "JPEG");
        press_through(&mut photo, quality, 440., dark, "Export photo");

        let mut svg = svg_app(1000.);
        svg.deliver(vec![Message::Image(svg.doc(), I::Export)]);
        finish(&mut svg);
        press_through(
            &mut svg,
            &[&["PNG", "JPEG", "WebP"]],
            440.,
            dark,
            "Export SVG",
        );
        press_through(
            &mut svg,
            &[&["@1x", "@2x", "@3x", "Custom"]],
            440.,
            dark,
            "Export SVG",
        );
        press_through(
            &mut svg,
            &[&["Transparent", "White", "Black"]],
            440.,
            dark,
            "Export SVG",
        );
        toolbar_click_label(&mut svg, "JPEG");
        press_through(&mut svg, quality, 440., dark, "Export SVG");

        let filled = rgb(ui::Scheme::of(&cove(dark)).filled);
        for app in [&mut pdf, &mut photo, &mut svg] {
            let image = image_of(app, &cove(dark));
            let button = label_bounds(app, "Export…").unwrap();
            assert!(near(at(&image, button.x - 4., button.center_y()), filled));
        }
    }
}

/// Wish #272: the row a list is at has the look of the chosen file on Start:
/// its fill, its thin coral edge, and dark words that stay readable.
#[test]
fn ui_invariant_a_list_marks_its_place_as_start_marks_a_file() {
    ui::motion::set_reduced(true);
    let mut results = search_results::guide(1140.);
    search_results::find(&mut results);
    toolbar_click_label(&mut results, "40 of 60");
    finish(&mut results);
    let mut notes = premium_c_pictures::notes_app(1100.);
    notes.deliver(vec![Message::Markdown(notes.doc(), M::Outline)]);
    finish(&mut notes);
    let outline = contents::outlined(search_results::guide(1100.));
    for (mut app, here, elsewhere) in [
        (outline, "The changing shoreline", "Storm surge and tides"),
        (notes, "1. Sediment", "2. Tidal Inundation"),
        (results, "Coastal habitats", "...the shallow"),
    ] {
        app.pointer = mouse::Cursor::Unavailable;
        app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        let find = |app: &mut App, start: &str| {
            laid_out_labels(app)
                .into_iter()
                .filter(|(_, bounds)| bounds.x < 240. && bounds.y > 60.)
                .find(|(text, _)| text.starts_with(start))
                .map(|(_, bounds)| bounds)
                .unwrap_or_else(|| {
                    // A result's words are not among the labels: they are
                    // two lines, 46 points a result, under their page.
                    let page = label_bounds(app, "Page 14").unwrap();
                    let (.., scrolled) = search_results::results_list(app);
                    let row = if start == here { 0. } else { 1. };
                    Rectangle {
                        y: page.center_y() - scrolled.y + 15. + 46. * row,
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
            let edge = ui::style::picked_outline(&scheme, scheme.chrome);
            let edge = rgb(ui::reading::find_marks::mix(scheme.tool_sel, edge, edge.a));
            let beside = (here_at.x - 2., here_at.center_y());
            assert!(
                near(at(&image, beside.0, beside.1), fill),
                "{here} dark {dark}: fill"
            );
            let (back, _) = run(&image, beside, (1., 0.), &[fill]);
            let over = [0.5, 1., 1.5].map(|d| at(&image, beside.0 + back - d, beside.1));
            assert!(
                over.iter().any(|color| near(*color, edge)),
                "{here} dark {dark}: {over:?}, not {edge:?}"
            );
            assert!(
                i32::from(edge[0]) - i32::from(edge[2]) > 45,
                "{edge:?} is coral"
            );
            assert!(wcag_contrast(edge, rgb(scheme.chrome)) >= 3., "{edge:?}");
            let title = rgb(ui::reading::title(&theme));
            let words = premium_a::color_box(&image, title, here_at, 1);
            assert!(words.is_some(), "{here} dark {dark}: in the title's ink");
            assert!(wcag_contrast(title, fill) >= 7., "{title:?} on {fill:?}");
            let page = at(&image, other_at.x - 2., other_at.center_y());
            assert!(
                near(page, rgb(scheme.chrome)),
                "{elsewhere} dark {dark}: {page:?}"
            );
        }
    }
}

/// Wish #272: the Assistant's title is the Inspector's: as large, as bold
/// and as high.
#[test]
fn ui_invariant_the_assistants_title_matches_the_inspectors() {
    ui::motion::set_reduced(true);
    let mut inspector = search_results::guide(1100.);
    inspector.deliver(vec![Message::Pdf(inspector.doc(), P::ToggleInspector)]);
    finish(&mut inspector);
    let mut assistant = assistant_panel(1100.);
    let a = label_bounds(&mut inspector, "Inspector").unwrap();
    let b = label_bounds(&mut assistant, "Assistant").unwrap();
    assert!((a.y - b.y).abs() <= 0.01, "{a:?} {b:?}");
    assert!((a.height - b.height).abs() <= 0.01, "{a:?} {b:?}");
    for dark in [false, true] {
        let theme = cove(dark);
        let title = rgb(ui::reading::title(&theme));
        let first = |app: &mut App, b: Rectangle, word: &str| {
            let image = image_of(app, &theme);
            // Their shared letters, "t" and "r" aside, stand on one line
            // and reach as high as each other.
            premium_a::color_box(&image, title, b, 1).unwrap_or_else(|| panic!("{word}"))
        };
        let (a, b) = (
            first(&mut inspector, a, "Inspector"),
            first(&mut assistant, b, "Assistant"),
        );
        assert!((a.y - b.y).abs() <= 1., "dark {dark}: {a:?} {b:?}");
    }
}

/// Wish #272: Start's search box is the reading bar's, only wider: the same
/// height, corners, colours, icon and words.
#[test]
fn ui_invariant_starts_search_box_is_the_reading_bars() {
    ui::motion::set_reduced(true);
    let mut start = start_app(960., true);
    let mut bar = fixture(1100.);
    // Each box, from its fill above the words to the left of its "⌘F".
    let find = |app: &mut App, dark: bool| {
        let keys = label_bounds(app, "⌘F").unwrap();
        let image = image_of(app, &cove(dark));
        let from = (keys.x - 4., 15.);
        let fill = at(&image, from.0, from.1);
        let (left, right) = run(&image, from, (1., 0.), &[fill]);
        (image, keys, from.0 + left, from.0 + right)
    };
    for dark in [false, true] {
        let (a, a_keys, a_left, a_right) = find(&mut start, dark);
        let (b, b_keys, b_left, b_right) = find(&mut bar, dark);
        assert!((a_keys.y - b_keys.y).abs() <= 0.5, "{a_keys:?} {b_keys:?}");
        assert!(
            (a_keys.height - b_keys.height).abs() <= 0.01,
            "{a_keys:?} {b_keys:?}"
        );
        // Its left end up to the end of "Search", and its right end, with
        // the bar above and below.
        let cut = |image: &::image::RgbaImage, x: f32, width: u32| {
            let left = (x * 2.).round() as u32;
            ::image::imageops::crop_imm(image, left, 0, width, 104).to_image()
        };
        for (end, a, b) in [
            ("left", cut(&a, a_left - 4., 150), cut(&b, b_left - 4., 150)),
            (
                "right",
                cut(&a, a_right - 26., 60),
                cut(&b, b_right - 26., 60),
            ),
        ] {
            // Either may be a pixel further along, from rounding.
            let off = a
                .enumerate_pixels()
                .filter(|(x, y, a)| {
                    (x.saturating_sub(1)..=(x + 1).min(b.width() - 1))
                        .all(|x| pixel_diff(a.0, b.get_pixel(x, *y).0) > 24)
                })
                .count();
            assert!(off < 20, "dark {dark}: {off} pixels differ at its {end}");
        }
        // As wide as it was, and the reading bar's narrower.
        let width = a_right - a_left;
        // 340 points, less its edge and, this far up, its round corners.
        assert!(
            (334. ..=339.).contains(&width),
            "dark {dark}: {width} points wide"
        );
        assert!(b_right - b_left < 200.);
    }
}
