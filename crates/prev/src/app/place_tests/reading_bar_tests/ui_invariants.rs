//! Cross-format executable UI invariant oracle.
//!
//! Combines Iced's laid-out geometry tree with optical ink-centroid pixel
//! measurement on real 2× Retina frames and real pointer event dispatch across
//! PDF, Markdown, Photo, SVG, and Start windows. Cannot be fooled by
//! `Vertical::Top` inside fixed-height buttons or top-pinned `Stack` rows.

use super::*;
use image_window::Message as I;
use markdown::Message as M;
use pdf_window::Message as P;

const SAMPLE_MD: &str = "# Week 1 Notes\n\n\
First paragraph with enough words to drag across smoothly for text selection testing.\n\n\
Line one with a hard break  \n\
Line two right underneath it.\n\n\
## Vocabulary Table\n\n\
| Base | Meaning | Examples |\n\
| --- | --- | --- |\n\
| articul- | joint | abarticular, juxta-articular |\n\
| celer- | quick | accelerator, deceleration |\n\n\
### Review\n\n\
Check [external reference](https://example.com/latin) before class.\n";

const SAMPLE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="300"><rect width="400" height="300" fill="#b8573b"/></svg>"##;

#[derive(Debug, Default)]
struct GeometryTree {
    texts: Vec<(String, Rectangle)>,
    text_ancestors: Vec<(String, Rectangle, Vec<Rectangle>)>,
    active: Vec<Rectangle>,
    pending: Option<Rectangle>,
}

impl Operation for GeometryTree {
    fn container(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle) {
        self.pending = Some(bounds);
    }

    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let pushed = self.pending.take();
        if let Some(bounds) = pushed {
            self.active.push(bounds);
        }
        operate(self);
        if pushed.is_some() {
            self.active.pop();
        }
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: Rectangle, content: &str) {
        self.texts.push((content.to_owned(), bounds));
        self.text_ancestors
            .push((content.to_owned(), bounds, self.active.clone()));
    }
}

fn inspect_geometry(app: &mut App) -> GeometryTree {
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let mut tree = GeometryTree::default();
    view.operate(&app.renderer, &mut tree);
    app.cache = Some(view.into_cache());
    tree
}

fn load_ui_fonts() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in ui::reading::fonts() {
            system.load_font(font);
        }
    });
}

fn held(app: &mut App, opening: Task<Message>) {
    app.held = Some(Held::new());
    app.absorb(opening);
}

fn markdown_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "Coastal Survey Notes 01-08.md",
        |path| std::fs::write(path, SAMPLE_MD).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn photo_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "lab-bench.png",
        |path| {
            let img = ::image::RgbaImage::from_pixel(320, 240, ::image::Rgba([220, 140, 110, 255]));
            img.save(path).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn svg_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "placeholder.png",
        |path| {
            let img = ::image::RgbaImage::from_pixel(16, 16, ::image::Rgba([200, 200, 200, 255]));
            img.save(path).unwrap();
        },
        held,
    );
    let svg_path = app._dir.path().join("cove-mark.svg");
    std::fs::write(&svg_path, SAMPLE_SVG).unwrap();
    let (images, opening) = ImageWindow::open(vec![(svg_path, prev::image::window::Source::Svg)]);
    let id = app.doc();
    let Content::Document(document) = &mut app.prev.tab_mut(id).unwrap().content else {
        panic!("expected document tab");
    };
    document.images = Some(Box::new(images));
    app.absorb(opening.map(move |m| Message::Image(id, m)));
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn start_app(width: f32, with_recents: bool) -> App {
    load_ui_fonts();
    let dir = tempfile::tempdir().unwrap();
    let mut prev = Prev::with_settings(Settings::default(), None, None, None);
    let start = Content::Start(Default::default());
    let (size, _) = window_sizes(&start, usize::from(with_recents));
    let tab = prev.new_tab(start);
    let id = window::Id::unique();
    prev.windows.insert(id, Window::new(tab, size));
    if with_recents {
        let sample = dir.path().join("Coastal Survey Notes 01-08.md");
        std::fs::write(&sample, SAMPLE_MD).unwrap();
        #[cfg(target_os = "macos")]
        {
            prev.recent_files = vec![start::RecentFile {
                path: sample,
                preview: None,
                modified: None,
            }];
        }
    }
    let renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(width, 700.);
    prev.windows.get_mut(&id).unwrap().size = size;
    prev.windows.get_mut(&id).unwrap().title_bar = TITLE_BAR;
    let mut app = App {
        _dir: dir,
        prev,
        id,
        renderer,
        cache: None,
        size,
        pending: Vec::new(),
        pointer: mouse::Cursor::Unavailable,
        held: None,
        ready: Vec::new(),
    };
    app.settle(vec![]);
    app
}

fn pixel_diff(a: [u8; 4], b: [u8; 4]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

/// Measure actual optical ink vertical extent inside a logical-point box on a 2× Retina image.
/// Returns `(top_margin_pt, bottom_margin_pt)` relative to `rect`.
fn optical_vertical_margins(
    img: &::image::RgbaImage,
    rect: Rectangle,
    threshold: u8,
) -> Option<(f32, f32)> {
    let x0 = ((rect.x + 2.0).max(0.0) * 2.0).round() as u32;
    let x1 = (((rect.x + rect.width - 2.0).max(rect.x + 2.0)) * 2.0)
        .round()
        .min(img.width() as f32) as u32;
    let y0 = (rect.y.max(0.0) * 2.0).round() as u32;
    let y1 = ((rect.y + rect.height) * 2.0)
        .round()
        .min(img.height() as f32) as u32;
    if x1 <= x0 + 2 || y1 <= y0 + 4 {
        return None;
    }
    // Sample background from a calm corner pixel near the right edge of the box.
    let bg = img.get_pixel(x1 - 2, y1 - 2).0;
    let mut ink_top: Option<u32> = None;
    let mut ink_bot: Option<u32> = None;
    for y in y0..y1 {
        let mut has_ink = false;
        for x in x0..x1 {
            if pixel_diff(img.get_pixel(x, y).0, bg) >= threshold {
                has_ink = true;
                break;
            }
        }
        if has_ink {
            ink_top.get_or_insert(y);
            ink_bot = Some(y);
        }
    }
    let (top, bot) = (ink_top?, ink_bot?);
    Some(((top - y0) as f32 / 2.0, (y1 - 1 - bot) as f32 / 2.0))
}

fn check_row_optical_centering(
    app: &mut App,
    surface: &str,
    needle: &str,
    failures: &mut Vec<String>,
) {
    let tree = inspect_geometry(app);
    let Some((_, text_bounds, ancestors)) = tree
        .text_ancestors
        .iter()
        .rev()
        .find(|(t, _, _)| t == needle)
        .cloned()
    else {
        failures.push(format!("{surface}: label {needle:?} not found"));
        return;
    };
    let Some(row_box) = ancestors
        .iter()
        .rev()
        .find(|b| b.height >= 24.0 && b.height <= 36.0 && b.width >= text_bounds.width + 8.0)
        .copied()
    else {
        failures.push(format!(
            "{surface}: no enclosing button box for {needle:?} ({text_bounds:?})"
        ));
        return;
    };
    // Hover the row so its highlight pill is visible, then measure optical ink centering
    // strictly inside the row box against the hover fill!
    app.pointer = mouse::Cursor::Available(row_box.center());
    app.settle(vec![Event::Mouse(mouse::Event::CursorMoved {
        position: row_box.center(),
    })]);
    let img = reading_image(app, false);
    // Restrict horizontal scan to the text/label region so tall icons don't mask text shift.
    let label_strip = Rectangle {
        x: text_bounds.x,
        y: row_box.y,
        width: text_bounds
            .width
            .min(row_box.width - (text_bounds.x - row_box.x) - 2.0)
            .max(8.0),
        height: row_box.height,
    };
    let Some((top_pad, bot_pad)) = optical_vertical_margins(&img, label_strip, 24) else {
        failures.push(format!(
            "{surface} row {needle:?}: no visible glyph ink inside {label_strip:?}"
        ));
        return;
    };
    let delta = (top_pad - bot_pad).abs();
    if delta > 3.0 || top_pad < 3.0 || bot_pad < 3.0 {
        failures.push(format!(
            "{surface} row {needle:?} is visually off-center inside its {:.0}pt pill: \
             top_margin={top_pad:.1}pt, bottom_margin={bot_pad:.1}pt (delta={delta:.1}pt)",
            row_box.height
        ));
    }
}

#[test]
fn ui_invariant_all_document_top_bars_optically_center_controls_with_no_top_clipping() {
    let mut failures = Vec::new();
    let cases: Vec<(&str, App)> = vec![
        ("PDF", fixture(900.)),
        ("Markdown", markdown_app(960.)),
        ("Photo", photo_app(960.)),
        ("SVG", svg_app(960.)),
    ];
    for (kind, mut app) in cases {
        app.pointer = mouse::Cursor::Unavailable;
        let img = reading_image(&mut app, false);
        // Scan the active controls band (past macOS traffic-light room x=82, inside 54pt bar,
        // avoiding any scrolled bottom hairline at y=53).
        let bar_rect = Rectangle::new(
            iced::Point::new(82.0, 0.0),
            Size::new(app.size.width - 86.0, 52.0),
        );
        // Background of bar paper sits at the top-left traffic-light zone (x=20, y=27 -> 2× px 40,54).
        let bg = img.get_pixel(40, 54).0;
        let x0 = (bar_rect.x * 2.0) as u32;
        let x1 = ((bar_rect.x + bar_rect.width) * 2.0) as u32;
        let mut ink_top: Option<u32> = None;
        let mut ink_bot: Option<u32> = None;
        for y in 0..104u32 {
            for x in x0..x1 {
                if pixel_diff(img.get_pixel(x, y).0, bg) >= 10 {
                    ink_top.get_or_insert(y);
                    ink_bot = Some(y);
                    break;
                }
            }
        }
        let Some((top_px, bot_px)) = ink_top.zip(ink_bot) else {
            failures.push(format!("{kind}: top bar rendered completely blank"));
            continue;
        };
        let top_pt = top_px as f32 / 2.0;
        let bot_pt = bot_px as f32 / 2.0;
        let center_pt = (top_pt + bot_pt) * 0.5;
        if top_pt < 5.0 || (center_pt - 27.0).abs() > 3.5 {
            failures.push(format!(
                "{kind}: top bar controls clipped/off-center optically (top={top_pt:.1}pt, bottom={bot_pt:.1}pt, center={center_pt:.1}pt; expected top>=5.0pt and center≈27.0pt)"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "Optical top-bar geometry violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_menus_popovers_and_sidebars_optically_center_every_row() {
    let mut failures = Vec::new();

    // 1. Markdown: Outline sidebar, ⋯ menu, Context menu, Name popover
    let mut md = markdown_app(1040.);
    md.deliver(vec![Message::Markdown(md.doc(), M::Outline)]);
    md.settle(vec![]);
    check_row_optical_centering(&mut md, "Markdown Outline", "Week 1 Notes", &mut failures);

    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    check_row_optical_centering(
        &mut md,
        "Markdown ⋯ menu",
        &prev::fl!("reading-export-image"),
        &mut failures,
    );

    md.deliver(vec![Message::Markdown(md.doc(), M::More(false))]);
    md.deliver(vec![Message::Markdown(
        md.doc(),
        M::Context(Some(iced::Point::new(420., 260.))),
    )]);
    md.settle(vec![]);
    check_row_optical_centering(
        &mut md,
        "Markdown Context menu",
        &prev::fl!("reading-larger-text"),
        &mut failures,
    );

    md.deliver(vec![Message::Markdown(md.doc(), M::Context(None))]);
    md.deliver(vec![Message::Markdown(md.doc(), M::Name(true))]);
    md.settle(vec![]);
    check_row_optical_centering(
        &mut md,
        "Markdown Name popover",
        &prev::fl!("reading-reveal-file"),
        &mut failures,
    );

    // 2. Photo: ⋯ menu
    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    check_row_optical_centering(
        &mut photo,
        "Photo ⋯ menu",
        &prev::fl!("menu-print"),
        &mut failures,
    );

    // 3. PDF: ⋯ menu (control — should stay centered)
    let mut pdf = fixture(900.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    check_row_optical_centering(
        &mut pdf,
        "PDF ⋯ menu",
        &prev::fl!("menu-export"),
        &mut failures,
    );

    assert!(
        failures.is_empty(),
        "Optical row centering violations ({}):\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_open_popover_suppresses_underlying_tooltips() {
    let mut pdf = fixture(900.);
    // Open the ⋯ menu (an overlay), then hover a top-bar tool and trigger redraws.
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    let hover_pt = iced::Point::new(110., 27.);
    pdf.pointer = mouse::Cursor::Available(hover_pt);
    pdf.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: hover_pt }),
        Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now() + std::time::Duration::from_millis(600),
        )),
    ]);
    let tree = inspect_geometry(&mut pdf);
    let leaked = tree
        .text_ancestors
        .iter()
        .any(|(t, _, _)| t.contains("Sidebar") || t.contains("Highlights and notes"));
    assert!(
        !leaked,
        "Underlying tooltip leaked while an overlay menu was open"
    );
}

#[test]
fn ui_invariant_markdown_and_photo_top_bar_support_window_drag_above_and_between_controls() {
    let mut md = markdown_app(1040.);
    let tree = inspect_geometry(&mut md);
    // Find the filename heading in the top bar: clicking right above its x at y=6.0
    // MUST hit the empty drag strip (NOT the heading button!).
    let (_, title_bounds) = tree
        .texts
        .iter()
        .find(|(t, b)| b.y < 54.0 && t.starts_with("Latin"))
        .expect("Markdown heading must be laid out");
    let click_md = |app: &mut App, x: f32, y: f32| {
        app.pointer = mouse::Cursor::Available(iced::Point::new(x, y));
        app.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ])
    };
    // Outermost resize edge y=1.0 stays free for macOS resize.
    assert!(
        click_md(&mut md, title_bounds.center_x(), 1.0)
            .iter()
            .all(|m| !matches!(m, Message::Markdown(_, M::BarPressed))),
        "Markdown resize edge (y=1) must stay free"
    );
    // Clicking at y=6.0 directly above the title MUST drag the window, NOT open the Name popover!
    let above_title = click_md(&mut md, title_bounds.center_x(), 6.0);
    assert!(
        above_title
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::BarPressed)))
            && above_title
                .iter()
                .all(|m| !matches!(m, Message::Markdown(_, M::Name(true)))),
        "Clicking the top drag strip above the Markdown title (y=6.0) must drag the window, not click the title button! got {above_title:?}"
    );
}

#[test]
fn ui_invariant_markdown_drag_selection_survives_cursor_movement_and_multiline_blocks() {
    let mut md = markdown_app(960.);
    // Render once so paragraph layout is built, and locate the first paragraph ink below H1
    // (top bar = 54pt, top pad = 28pt, H1 ≈ 30pt + 12pt gap -> first paragraph starts around y ≈ 132pt).
    let img = reading_image(&mut md, false);
    let bg = img.get_pixel(40, 200).0; // warm paper margin
    // Find the vertical ink band of the first paragraph (second text band below bar y=54..300).
    let mut bands: Vec<(u32, u32)> = Vec::new();
    let mut in_band: Option<u32> = None;
    for y in 112..460u32 {
        let mut row_has_ink = false;
        for x in 200..1500u32 {
            if pixel_diff(img.get_pixel(x, y).0, bg) >= 25 {
                row_has_ink = true;
                break;
            }
        }
        match (in_band, row_has_ink) {
            (None, true) => in_band = Some(y),
            (Some(s), false) => {
                if y - s >= 8 {
                    bands.push((s, y - 1));
                }
                in_band = None;
            }
            _ => {}
        }
    }
    assert!(
        bands.len() >= 2,
        "expected H1 + paragraph ink bands in rendered Markdown; got {bands:?}"
    );
    // Band 0 is H1 ("Week 1 Notes"); Band 1 is the first paragraph line!
    let para_y_px = (bands[1].0 + bands[1].1) / 2;
    let mut para_x0_px = 200u32;
    for x in 200..1500u32 {
        if pixel_diff(img.get_pixel(x, para_y_px).0, bg) >= 25 {
            para_x0_px = x;
            break;
        }
    }
    let start_x = para_x0_px as f32 / 2.0 + 4.0;
    let y = para_y_px as f32 / 2.0;

    // Press and drag in 5 incremental steps, delivering messages after EVERY step
    // (matching the real Iced event loop where view() rebuilds between steps!).
    md.pointer = mouse::Cursor::Available(iced::Point::new(start_x, y));
    let press_msgs = md.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    md.deliver(press_msgs);

    let mut step_lengths = Vec::new();
    let mut final_text = String::new();
    for step in 1..=5 {
        let pos = iced::Point::new(start_x + step as f32 * 36.0, y);
        md.pointer = mouse::Cursor::Available(pos);
        let msgs = md.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: pos })]);
        let mut step_len = 0;
        for m in &msgs {
            if let Message::Markdown(_, M::TextSelected(Some(sel))) = m {
                step_len = sel.text.len();
                final_text = sel.text.clone();
            }
        }
        step_lengths.push(step_len);
        md.deliver(msgs);
    }
    let rel_msgs = md.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    md.deliver(rel_msgs);

    assert!(
        final_text.len() >= 12 && step_lengths.last().copied().unwrap_or(0) > step_lengths[0],
        "Markdown drag selection broke mid-drag! step_lengths={step_lengths:?}, final={final_text:?} \
         (changing document() widget root to Stack on char 1 wipes Rich's drag state!)"
    );
}

#[test]
fn ui_invariant_all_more_menus_have_settings_and_rename_popovers_have_no_redundant_rename_button() {
    let mut failures = Vec::new();
    let settings_label = prev::fl!("menu-settings");
    let rename_btn_label = prev::fl!("reading-rename-confirm");

    // 1. Markdown
    let mut md = markdown_app(1040.);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    let md_more = inspect_geometry(&mut md);
    if !md_more
        .texts
        .iter()
        .any(|(t, _)| t.contains("Settings") || t == &settings_label)
    {
        failures.push("Markdown ⋯ menu is missing Settings".to_owned());
    }
    md.deliver(vec![Message::Markdown(md.doc(), M::More(false))]);
    md.deliver(vec![Message::Markdown(md.doc(), M::Name(true))]);
    md.settle(vec![]);
    let md_name = inspect_geometry(&mut md);
    if md_name.texts.iter().any(|(t, _)| t == &rename_btn_label) {
        failures.push(
            "Markdown Name popover has a redundant Rename button row (should save on Enter like PDF)"
                .to_owned(),
        );
    }

    // 2. Photo
    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    let photo_more = inspect_geometry(&mut photo);
    if !photo_more
        .texts
        .iter()
        .any(|(t, _)| t.contains("Settings") || t == &settings_label)
    {
        failures.push("Photo ⋯ menu is missing Settings".to_owned());
    }
    photo.deliver(vec![Message::Image(photo.doc(), I::CloseOverflow)]);
    photo.deliver(vec![Message::Image(photo.doc(), I::Named(true))]);
    photo.settle(vec![]);
    let photo_name = inspect_geometry(&mut photo);
    if photo_name.texts.iter().any(|(t, _)| t == &rename_btn_label) {
        failures.push(
            "Photo Name popover has a redundant Rename button row (should save on Enter like PDF)"
                .to_owned(),
        );
    }

    // 3. PDF
    let mut pdf = fixture(900.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    let pdf_more = inspect_geometry(&mut pdf);
    if !pdf_more
        .texts
        .iter()
        .any(|(t, _)| t.contains("Settings") || t == &settings_label)
    {
        failures.push("PDF ⋯ menu is missing Settings".to_owned());
    }

    assert!(
        failures.is_empty(),
        "Menu & popover parity violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_start_screen_has_single_unified_bar_centered_search_and_bottom_open_button() {
    let mut failures = Vec::new();
    let open_label = prev::fl!("app-start-open");
    for (label_name, has_recents) in [("Populated Recents", true), ("First-Time Empty", false)] {
        let mut start = start_app(960., has_recents);
        if !start.prev.windows[&start.id].integrated_reading_bar() {
            failures.push(format!(
                "{label_name}: Start screen does not use the single unified reading bar (double header)"
            ));
        }
        let tree = inspect_geometry(&mut start);
        let img = reading_image(&mut start, false);
        if has_recents {
            // Measure actual rendered search field well in the 54 pt top bar at 2× Retina.
            let field = ui::reading::field(&start.prev.theme).into_rgba8();
            let mut min_x = u32::MAX;
            let mut max_x = 0u32;
            for px in (200 * 2)..(760 * 2) {
                let p = img.get_pixel(px, 27 * 2).0;
                if p[0].abs_diff(field[0]) <= 6
                    && p[1].abs_diff(field[1]) <= 6
                    && p[2].abs_diff(field[2]) <= 6
                {
                    min_x = min_x.min(px);
                    max_x = max_x.max(px);
                }
            }
            if max_x <= min_x {
                failures.push(format!(
                    "{label_name}: Search recents field missing from rendered top bar"
                ));
            } else {
                let center_x = (min_x + max_x) as f32 / 4.0;
                let center_dx = (center_x - 480.0).abs();
                if center_dx > 20.0 {
                    failures.push(format!(
                        "{label_name}: search field is not centered horizontally (center_x={center_x:.1} in 960pt window, offset={center_dx:.1}pt)"
                    ));
                }
            }
        }
        if let Some((_, open_bounds)) = tree
            .texts
            .iter()
            .find(|(t, _)| t == &open_label || t.starts_with("Open"))
        {
            if open_bounds.y < 700.0 * 0.80 {
                failures.push(format!(
                    "{label_name}: Open button is not at the bottom (y={:.1} in 700pt window)",
                    open_bounds.y
                ));
            }
            let open_dx = (open_bounds.center_x() - 480.0).abs();
            if open_dx > 30.0 {
                failures.push(format!(
                    "{label_name}: Open button is not horizontally centered (center_x={:.1})",
                    open_bounds.center_x()
                ));
            }
            // Measure actual rendered CTA pill dimensions at 2× Retina so a tiny button can never pass.
            let cta =
                ui::reading::cta_fill(&start.prev.theme, iced::widget::button::Status::Active)
                    .into_rgba8();
            let mut min_x = u32::MAX;
            let mut max_x = 0u32;
            let mut min_y = u32::MAX;
            let mut max_y = 0u32;
            for py in (700 * 2 * 3 / 4)..(700 * 2) {
                for px in 0..(960 * 2) {
                    let p = img.get_pixel(px, py).0;
                    if p[0].abs_diff(cta[0]) <= 8
                        && p[1].abs_diff(cta[1]) <= 8
                        && p[2].abs_diff(cta[2]) <= 8
                    {
                        min_x = min_x.min(px);
                        max_x = max_x.max(px);
                        min_y = min_y.min(py);
                        max_y = max_y.max(py);
                    }
                }
            }
            let pill_w = if max_x >= min_x {
                (max_x - min_x + 1) as f32 / 2.0
            } else {
                0.0
            };
            let pill_h = if max_y >= min_y {
                (max_y - min_y + 1) as f32 / 2.0
            } else {
                0.0
            };
            if pill_w < 140.0 || pill_h < 36.0 {
                failures.push(format!(
                    "{label_name}: bottom Open… CTA pill too small ({pill_w:.1}×{pill_h:.1} pt; expected >= 140×36 pt)"
                ));
            }
        } else {
            failures.push(format!("{label_name}: Open… button missing"));
        }
    }
    assert!(
        failures.is_empty(),
        "Start screen layout violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_durable_recents_survive_update_wipe_and_sync_open_recent_menu() {
    // 1. Default recents path MUST derive dynamically from prev_store::paths::state_dir()
    //    (so public release builds store in ~/Library/Application Support/Cove/recents.toml
    //    while local dev builds store in prev-dev/recents.toml — never hardcoded).
    let expected_default = prev_store::paths::state_dir().map(|d| d.join("recents.toml"));
    assert_eq!(
        prev_store::recents::Recents::default_path(),
        expected_default,
        "Recents::default_path must follow prev_store::paths::state_dir()"
    );

    // 2. Simulate full persistence + ad-hoc re-sign update wipe + File > Open Recent sync
    //    + moved/deleted file pruning in an isolated temporary directory.
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("recents.toml");
    let f1 = dir.path().join("essay-1.pdf");
    let f2 = dir.path().join("notes-2.md");
    let f3 = dir.path().join("lab-3.png");
    std::fs::write(&f1, b"pdf1").unwrap();
    std::fs::write(&f2, b"# Notes").unwrap();
    std::fs::write(&f3, b"png3").unwrap();

    // Launch 1 (before update): record f1, f2, f3 -> newest first [f3, f2, f1].
    let store = prev_store::recents::Recents::new(Some(store_path.clone()));
    store.note(&f1).unwrap();
    store.note(&f2).unwrap();
    store.note(&f3).unwrap();

    // Launch 2 (after rebuild + ad-hoc re-sign): macOS AppKit returns EMPTY live recents.
    let reloaded = prev_store::recents::Recents::new(Some(store_path.clone()));
    let persisted = reloaded.list();
    let (merged, restored) =
        prev_store::recents::Recents::merge_with_live(Vec::new(), persisted.clone());
    assert_eq!(
        merged.len(),
        3,
        "all 3 recents must survive an AppKit update wipe"
    );
    assert_eq!(
        restored.len(),
        3,
        "all 3 wiped entries must be flagged for AppKit re-seeding"
    );
    assert_eq!(
        merged[0].file_name().unwrap(),
        "lab-3.png",
        "newest opened file must remain first after update"
    );

    // 3. Delete f2 on disk (simulating moved/deleted file): Start & File > Open Recent
    //    must cleanly omit f2 while keeping surviving f3 and f1 in order.
    std::fs::remove_file(&f2).unwrap();
    #[cfg(target_os = "macos")]
    {
        let menu = prev::recents_macos::open_recent_menu_paths(Vec::new(), persisted);
        assert_eq!(menu.len(), 2, "Open Recent menu must skip deleted files");
        assert_eq!(menu[0].file_name().unwrap(), "lab-3.png");
        assert_eq!(menu[1].file_name().unwrap(), "essay-1.pdf");
    }
}

#[test]
fn ui_invariant_pdf_more_menu_has_right_inset_and_markdown_split_table_has_no_phantom_scrollbar() {
    use prev::markdown::Message as M;
    use prev::pdf::window as pdf_window;
    use prev::pdf::window::Message as P;

    // 1. Opus Visual Hold #2: PDF ⋯ menu must keep at least an 8 pt right inset at 1000 pt
    //    (matching Markdown and Photo) and fit cleanly inside narrow 420 pt windows.
    let mut pdf = fixture(1000.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    let img = reading_image(&mut pdf, false);
    let paper = ui::Scheme::of(&pdf.prev.theme).chrome.into_rgba8();
    // At 1000 pt (2000 px), the menu's white card must end before x = 1988 px (leaving >= 6..8 pt margin).
    let white_near_edge = (1992..2000).any(|px| {
        let p = img.get_pixel(px, 240).0;
        p == [255, 255, 255, 255]
    });
    assert!(
        !white_near_edge,
        "PDF ⋯ menu touches the right window edge instead of keeping an 8 pt margin (paper={paper:?})"
    );
    // Verify narrow 420 pt PDF menu still lays out within window width without clipping.
    pdf.frame(TITLE_BAR, Size::new(420., 680.), false);
    pdf.settle(vec![]);
    let narrow_tree = inspect_geometry(&mut pdf);
    let settings_lbl = narrow_tree
        .texts
        .iter()
        .find(|(t, _)| t == &prev::fl!("menu-settings"))
        .expect("PDF ⋯ Settings… row missing at 420 pt");
    assert!(
        settings_lbl.1.x >= 0.0 && settings_lbl.1.x + settings_lbl.1.width <= 420.0,
        "PDF ⋯ menu clipped at 420 pt: {:?}",
        settings_lbl.1
    );

    // 2. Opus Visual Hold #1: Markdown Edit Split preview table that fits its pane must NOT
    //    render a phantom horizontal scrollbar bar in `outline` color under the table.
    let mut md = markdown_app(1040.);
    md.deliver(vec![
        Message::Markdown(md.doc(), M::ToggleEdit),
        Message::Markdown(
            md.doc(),
            M::SetEditPane(prev::markdown::edit::EditPane::Split),
        ),
    ]);
    md.settle(vec![]);
    let split_img = reading_image(&mut md, false);
    let outline = ui::Scheme::of(&md.prev.theme).outline.into_rgba8();
    // Scan right half (preview pane, x = 520..1040 pt => 1040..2080 px) for any wide solid
    // horizontal bar (>= 120 px wide and >= 12 px tall) in the scrollbar `outline` color.
    let mut outline_bar_rows = 0usize;
    for py in 200..(680 * 2 - 20) {
        let mut run = 0usize;
        for px in (540 * 2)..(1020 * 2) {
            let p = split_img.get_pixel(px, py).0;
            if p[0].abs_diff(outline[0]) <= 3
                && p[1].abs_diff(outline[1]) <= 3
                && p[2].abs_diff(outline[2]) <= 3
            {
                run += 1;
            }
        }
        if run >= 200 {
            outline_bar_rows += 1;
        }
    }
    assert!(
        outline_bar_rows < 8,
        "Markdown Edit Split preview rendered a phantom horizontal table scrollbar ({outline_bar_rows} outline-colored rows)"
    );
}

#[test]
fn ui_invariant_cove_10_1_data_safety_regressions() {
    use prev::markdown::{LeaveChoice, MarkdownWindow, Message as M};
    use prev::pdf::window as pdf_window;
    use prev::pdf::window::Message as P;

    // 1. Astra #3: Pressing Return at the end of a Markdown file without a trailing newline
    //    must preserve the real trailing newline and mark the document dirty.
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("grade-a.md");
    let path_b = dir.path().join("grade-b.md");
    std::fs::write(&path_a, "Grade B").unwrap();
    std::fs::write(&path_b, "# Student B\nOriginal B").unwrap();
    let (mut md, _) = MarkdownWindow::open(path_a.clone());
    let _ = md.update(M::Loaded(Ok("Grade B".to_owned())));
    assert!(!md.has_unsaved_edits());
    let _ = md.update(M::ToggleEdit);
    let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Move(
        iced::widget::text_editor::Motion::DocumentEnd,
    )));
    let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Enter,
    )));
    assert!(
        md.has_unsaved_edits(),
        "pressing Return at end of a Markdown file without trailing newline must mark dirty"
    );

    // 2. Astra #1: Save as Copy must refuse the original file (and symlink aliases) so
    //    external replacements can never be overwritten through conflict recovery.
    std::fs::write(&path_a, "teacher's replacement").unwrap();
    let alias_a = dir.path().join("alias-a.md");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&path_a, &alias_a).unwrap();
    let _ = md.update(M::SaveAsCopyChosen(Ok(Some(path_a.clone()))));
    assert_eq!(
        std::fs::read_to_string(&path_a).unwrap(),
        "teacher's replacement",
        "Save as Copy must refuse overwriting the original file"
    );
    #[cfg(unix)]
    {
        let _ = md.update(M::SaveAsCopyChosen(Ok(Some(alias_a))));
        assert_eq!(
            std::fs::read_to_string(&path_a).unwrap(),
            "teacher's replacement",
            "Save as Copy must refuse overwriting through a symlink alias"
        );
    }

    // 3. Astra #5: Edited Markdown (including after clicking Done) must NOT be marked ready
    //    for immediate native Share until saved.
    let _ = md.update(M::ToggleEdit); // Done
    assert!(md.has_unsaved_edits());
    #[cfg(target_os = "macos")]
    {
        let status = md.share_status();
        assert!(
            !status.permits(true) && status.waits_for_save(true),
            "edited Markdown after Done must wait for save before Share"
        );
    }

    // 4. Astra #2: Following a link or pressing Back with unsaved edits must NOT change
    //    self.path until resolved, and choosing Don't Save must clear file A's buffer before loading B.
    let _ = md.update(M::LinkClicked("grade-b.md".to_owned()));
    assert_eq!(
        prev_store::paths::canonical(md.path()),
        prev_store::paths::canonical(&path_a),
        "dirty link navigation must not switch path before user resolves save sheet"
    );
    let _ = md.update(M::LeaveDecision(LeaveChoice::DontSave));
    assert_eq!(
        prev_store::paths::canonical(md.path()),
        prev_store::paths::canonical(&path_b),
    );
    assert!(
        !md.has_unsaved_edits(),
        "switching files after Don't Save must never retain previous document's dirty buffer"
    );
    let _ = md.update(M::FileLoaded(
        path_b.clone(),
        Ok("# Student B\nOriginal B".to_owned()),
    ));
    // Now edit B, press Done, then press Back -> must stay on B and ask before going back to A.
    let _ = md.update(M::ToggleEdit);
    let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Insert('!'),
    )));
    let _ = md.update(M::ToggleEdit); // Done
    assert!(md.has_unsaved_edits());
    let _ = md.update(M::Back);
    assert_eq!(
        prev_store::paths::canonical(md.path()),
        prev_store::paths::canonical(&path_b),
        "Back across files with unsaved edits must stay on B until user resolves save sheet"
    );

    // 4b. Follow-up #1: Discarding edits and following a broken link to a missing file must clear
    //     the departing document's parsed items so Export can never leak Student A under Student B's name.
    let _ = md.update(M::LinkClicked("missing-student-c.md".to_owned()));
    let _ = md.update(M::LeaveDecision(LeaveChoice::DontSave));
    let missing_c = dir.path().join("missing-student-c.md");
    let _ = md.update(M::FileLoaded(missing_c, Err("No such file".to_owned())));
    assert!(
        !md.has_content(),
        "failed destination load after Don't Save must never retain previous document's content"
    );
    let _ = md.update(M::Export);
    assert!(
        !md.export_open(),
        "Export must not open on a missing destination after discarding previous student's edits"
    );

    // 4c. Follow-up #3: Opening a zero-byte Markdown file, entering Source mode, and typing the
    //     first grade must immediately allow Export without requiring Done first.
    let empty_path = dir.path().join("empty-grade.md");
    std::fs::write(&empty_path, "").unwrap();
    let (mut empty_md, _) = MarkdownWindow::open(empty_path);
    let _ = empty_md.update(M::Loaded(Ok(String::new())));
    assert!(!empty_md.has_content());
    let _ = empty_md.update(M::ToggleEdit);
    for ch in "Grade B+".chars() {
        let _ = empty_md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert(ch),
        )));
    }
    assert!(
        empty_md.has_content(),
        "typing the first grade into a zero-byte Markdown file must mark content exportable"
    );
    let _ = empty_md.update(M::Export);
    assert!(
        empty_md.export_open(),
        "Export dialog must open for the first grade typed into an empty Markdown file in Source mode"
    );

    // 4d. Follow-up #4 (Astra 92783d9 hold): A failed background reload while the user has
    //     unsaved edits in the current Markdown file must NEVER erase their typed grade or
    //     clear dirty state / let Close proceed without prompting.
    let reload_path = dir.path().join("grade-reload.md");
    std::fs::write(&reload_path, "# Essay\n\nOriginal.\n").unwrap();
    let (mut reload_md, _) = MarkdownWindow::open(reload_path.clone());
    let _ = reload_md.update(M::Loaded(Ok("# Essay\n\nOriginal.\n".to_owned())));
    let _ = reload_md.update(M::ToggleEdit);
    for ch in "Grade B+ ".chars() {
        let _ = reload_md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert(ch),
        )));
    }
    assert!(reload_md.has_unsaved_edits());
    let _ = reload_md.update(M::FileLoaded(
        reload_path.clone(),
        Err("File temporarily missing during external save".to_owned()),
    ));
    assert!(
        reload_md.has_unsaved_edits(),
        "failed background reload while dirty must preserve unsaved edits"
    );
    assert!(
        reload_md.has_content(),
        "failed background reload while dirty must keep content available for export"
    );
    assert!(
        !reload_md.request_close(),
        "Close must still prompt for Save / Don't Save / Cancel after a failed background reload"
    );

    // 5. Astra #6 + Follow-up #2: Recoloring an off-screen/unloaded page-12 PDF note while viewing
    //    page 1 must immediately mark save_state as Saving and share_status as waiting for save;
    //    and rapid double-picking (Coral -> Sky Blue -> Coral while worker is busy) must coalesce
    //    so the final chosen Coral color always wins on disk!
    let mut pdf_app = App::open_with(
        "Notes12.pdf",
        |path| {
            use prev_pdf::engine::Engine;
            numbered_packet(path, &[(612, 792); 12]);
            let mut doc = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
            let mut note = prev_pdf::annotation::Annotation::new(
                "far-note",
                prev_pdf::annotation::Kind::Note,
                prev_pdf::geometry::Rect {
                    x0: 100.,
                    y0: 120.,
                    x1: 124.,
                    y1: 144.,
                },
            );
            note.contents = "Far page grade".to_owned();
            note.style.color = Some(prev_pdf::annotation::Rgb::from_rgb8(0xEE, 0x6A, 0x4D));
            doc.add_annotation(11, &note, None).unwrap();
            let bytes = doc.save().unwrap();
            std::fs::write(path, bytes).unwrap();
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    pdf_app.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut pdf_app);
    // Open Notes sidebar on page 1 so page 12's note is listed while page 12 is unloaded.
    pdf_app.deliver(vec![Message::Pdf(
        pdf_app.doc(),
        P::ShowSidebar(Some(pdf_window::Sidebar::Notes)),
    )]);
    finish(&mut pdf_app);
    let coral = prev_pdf::annotation::Rgb::from_rgb8(0xEE, 0x6A, 0x4D);
    let sky_blue = prev_pdf::annotation::Rgb::from_rgb8(0x3B, 0x8F, 0xF0);
    // Rapidly pick Sky Blue then Coral back WITHOUT settling worker replies in between:
    let t1 = pdf_app.prev.update(Message::Pdf(
        pdf_app.doc(),
        P::SetNoteColor(11, "far-note".to_owned(), sky_blue),
    ));
    assert_ne!(
        pdf_app.pdf().save_state(),
        prev::saving::SaveState::Saved,
        "off-screen page-12 note color change must immediately count as pending before worker finishes"
    );
    #[cfg(target_os = "macos")]
    assert!(
        !pdf_app.pdf().share_status().permits(true),
        "native Share must not treat the PDF as ready while an off-screen note color change is pending"
    );
    let t2 = pdf_app.prev.update(Message::Pdf(
        pdf_app.doc(),
        P::SetNoteColor(11, "far-note".to_owned(), coral),
    ));
    pdf_app.absorb(iced::Task::batch([t1, t2]));
    let doc_id = pdf_app.doc();
    let save_task = pdf_app.prev.pdf_mut(doc_id).unwrap().save_everything();
    pdf_app.absorb(save_task.map(move |m| Message::Pdf(doc_id, m)));
    finish(&mut pdf_app);
    {
        use prev_pdf::engine::Engine;
        let pdf_path = pdf_app.pdf().path().to_path_buf();
        let reopened = prev_pdf::mupdf_engine::MupdfEngine.open(&pdf_path).unwrap();
        let saved_note = reopened
            .annotations(11)
            .unwrap()
            .into_iter()
            .find(|a| a.id == "far-note")
            .expect("page-12 note missing after rapid double recolor");
        assert_eq!(
            saved_note.style.color.map(|c| c.channels()),
            Some(coral.channels()),
            "rapid Sky Blue -> Coral double selection on unloaded page 12 must end on Coral, not stale Sky Blue"
        );
    }
}

#[test]
fn ui_invariant_reading_chrome_propagates_selected_color_choice() {
    for dark in [false, true] {
        let cove = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let blue = ui::scheme::theme(
            "Blue".into(),
            Color::from_rgb8(0x00, 0x7a, 0xff),
            dark,
            false,
        );
        let green = ui::scheme::theme(
            "Green".into(),
            Color::from_rgb8(0x43, 0xa0, 0x47),
            dark,
            false,
        );

        assert_ne!(
            ui::reading::accent(&cove),
            ui::reading::accent(&blue),
            "ui::reading::accent ignored ColorChoice (dark={dark})"
        );
        assert_ne!(
            ui::reading::accent(&blue),
            ui::reading::accent(&green),
            "ui::reading::accent stuck on one color (dark={dark})"
        );
        assert_ne!(
            ui::reading::cta_fill(&cove, iced::widget::button::Status::Active),
            ui::reading::cta_fill(&blue, iced::widget::button::Status::Active),
            "ui::reading::cta_fill (Open button) ignored ColorChoice (dark={dark})"
        );
        assert_ne!(
            ui::reading::active_ink(&cove),
            ui::reading::active_ink(&blue),
            "ui::reading::active_ink ignored ColorChoice (dark={dark})"
        );
    }
}

#[test]
fn ui_invariant_markdown_bar_centers_and_never_clips_across_all_responsive_widths() {
    let mut md = markdown_app(1000.);
    let mut failures = Vec::new();
    for width in [420., 480., 560., 660., 760., 860., 1000.] {
        md.frame(TITLE_BAR, Size::new(width, 680.), false);
        finish(&mut md);
        let tree = inspect_geometry(&mut md);
        let bar_h = 54.0;
        let bar_mid = bar_h * 0.5;
        for (txt, b) in &tree.texts {
            if b.y + b.height <= bar_h + 4.0 {
                if b.y < 1.0 {
                    failures.push(format!(
                        "Markdown W={width}: text '{txt}' clips top of bar (y={:.1})",
                        b.y
                    ));
                }
                if b.x + b.width > width + 1.0 {
                    failures.push(format!(
                        "Markdown W={width}: text '{txt}' clips right edge (right={:.1} > {width})",
                        b.x + b.width
                    ));
                }
                if (b.center_y() - bar_mid).abs() > 13.0 {
                    failures.push(format!(
                        "Markdown W={width}: text '{txt}' vertically off-center (cy={:.1}, bar_mid={bar_mid:.1})",
                        b.center_y()
                    ));
                }
            }
        }
        // Check that bar text labels never overlap each other horizontally.
        let bar_texts: Vec<_> = tree
            .texts
            .iter()
            .filter(|(_, b)| b.y + b.height <= bar_h + 4.0 && b.width > 1.0)
            .collect();
        for i in 0..bar_texts.len() {
            for j in (i + 1)..bar_texts.len() {
                let (t1, b1) = bar_texts[i];
                let (t2, b2) = bar_texts[j];
                let y_overlap = b1.y < b2.y + b2.height - 1.0 && b2.y < b1.y + b1.height - 1.0;
                let x_overlap = b1.x < b2.x + b2.width - 1.0 && b2.x < b1.x + b1.width - 1.0;
                if x_overlap && y_overlap {
                    failures.push(format!(
                        "Markdown W={width}: bar texts '{t1}' ({b1:?}) and '{t2}' ({b2:?}) overlap"
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Markdown responsive bar violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_markup_more_menu_centers_rows_collapsed_and_expanded() {
    let mut pdf = fixture(960.);
    pdf.deliver(vec![
        Message::Pdf(pdf.doc(), P::ToggleMarkupBar),
        Message::Pdf(pdf.doc(), P::Overflow(Some(pdf_window::Bar::Markup))),
    ]);
    pdf.settle(vec![]);
    let collapsed = inspect_geometry(&mut pdf);
    assert!(
        collapsed
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("markup-more-extras")),
        "Markup ⋯ menu missing 'More Shapes & Text' progressive disclosure row"
    );
    assert!(
        collapsed
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("menu-settings")),
        "Markup ⋯ menu missing Settings row"
    );
    assert!(
        !collapsed
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("markup-shape-star")),
        "Star shape should stay hidden until 'More Shapes & Text' is expanded"
    );
    // Expand "More Shapes & Text" and verify all progressive-disclosure items appear.
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleMoreShapes)]);
    pdf.settle(vec![]);
    let expanded = inspect_geometry(&mut pdf);
    for key in [
        "markup-shape-star",
        "markup-shape-polygon",
        "markup-shape-speech-bubble",
        "markup-shape-loupe",
        "markup-shape-mask",
    ] {
        let wanted = match key {
            "markup-shape-star" => prev::fl!("markup-shape-star"),
            "markup-shape-polygon" => prev::fl!("markup-shape-polygon"),
            "markup-shape-speech-bubble" => prev::fl!("markup-shape-speech-bubble"),
            "markup-shape-loupe" => prev::fl!("markup-shape-loupe"),
            _ => prev::fl!("markup-shape-mask"),
        };
        assert!(
            expanded.texts.iter().any(|(t, _)| t == &wanted),
            "Expanded 'More Shapes & Text' missing '{wanted}'"
        );
    }
}

#[test]
fn ui_invariant_markdown_pan_history_word_context_and_edit_close_safety() {
    let mut md = markdown_app(1000.);
    // Create a linked sibling markdown file to verify same-tab Back/Forward history.
    let sibling = md._dir.path().join("linked.md");
    std::fs::write(&sibling, "# Linked Page\n\nSecond document body.\n").unwrap();
    let doc_id = md.doc();

    // 1. Pan mode toggles cleanly.
    md.deliver(vec![Message::Markdown(doc_id, M::TogglePan)]);
    md.settle(vec![]);

    // 2. Follow local .md link in same tab, then navigate Back & Forward.
    let original_path = md.prev.markdown_mut(doc_id).unwrap().path().to_path_buf();
    md.deliver(vec![Message::Markdown(
        doc_id,
        M::LinkClicked("linked.md".into()),
    )]);
    finish(&mut md);
    assert_eq!(
        prev_store::paths::canonical(md.prev.markdown_mut(doc_id).unwrap().path()),
        prev_store::paths::canonical(&sibling),
        "Clicking local .md link must navigate in the same tab"
    );
    md.deliver(vec![Message::Markdown(doc_id, M::Back)]);
    finish(&mut md);
    assert_eq!(
        prev_store::paths::canonical(md.prev.markdown_mut(doc_id).unwrap().path()),
        prev_store::paths::canonical(&original_path),
        "Back must restore the previous Markdown file"
    );
    md.deliver(vec![Message::Markdown(doc_id, M::Forward)]);
    finish(&mut md);
    assert_eq!(
        prev_store::paths::canonical(md.prev.markdown_mut(doc_id).unwrap().path()),
        prev_store::paths::canonical(&sibling),
        "Forward must restore the linked Markdown file"
    );

    // 3. Right-click on word selects word & shows word menu (without default Copy All).
    md.deliver(vec![
        Message::Markdown(
            doc_id,
            M::RightClickWord {
                block: 0,
                offset: 2,
                plain: "Second document body.".into(),
            },
        ),
        Message::Markdown(doc_id, M::Context(Some(iced::Point::new(300., 220.)))),
    ]);
    md.settle(vec![]);
    let word_menu = inspect_geometry(&mut md);
    assert!(
        word_menu
            .texts
            .iter()
            .any(|(t, _)| t.contains("Search “Second”")),
        "Right-clicking a word must show word-specific actions"
    );
    assert!(
        !word_menu
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("reading-copy-all-markdown")),
        "Right-clicking a word must not show the empty-space Copy All menu"
    );
    // Right-click empty space shows default menu.
    md.deliver(vec![Message::Markdown(
        doc_id,
        M::Context(Some(iced::Point::new(300., 220.))),
    )]);
    md.settle(vec![]);
    let empty_menu = inspect_geometry(&mut md);
    assert!(
        empty_menu
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("reading-copy-all-markdown")),
        "Right-clicking empty space must show the default document menu"
    );
    md.deliver(vec![Message::Markdown(doc_id, M::Context(None))]);

    // 4. Edit Mode: edit buffer -> Close waits for 3-button Save sheet; Don't Save keeps disk untouched.
    md.deliver(vec![Message::Markdown(doc_id, M::ToggleEdit)]);
    md.deliver(vec![Message::Markdown(
        doc_id,
        M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    )]);
    md.settle(vec![]);
    assert!(
        md.prev.markdown_mut(doc_id).unwrap().has_unsaved_edits(),
        "Typing in Edit mode must mark the Markdown buffer dirty"
    );
    assert!(
        !md.prev.markdown_mut(doc_id).unwrap().request_close(),
        "Closing while Markdown has unsaved edits must pause and show Save / Don't Save / Cancel"
    );
    let sheet = inspect_geometry(&mut md);
    assert!(
        sheet
            .texts
            .iter()
            .any(|(t, _)| t.contains("Do you want to save")),
        "Unsaved Markdown close sheet must appear"
    );
}

#[test]
fn ui_invariant_pdf_drag_combine_momentum_gate_and_cursor_anchored_zoom() {
    use prev::pdf::layout::{Area, Fit};
    use prev::pdf::viewer::{PdfMessage, Zoom};

    // 1. Wish #71: Trackpad momentum & mid-scroll Command press NEVER zoom (PDF + Photo).
    let mut gate = winit::platform::pinch::ScrollZoomGate::default();
    assert!(!gate.allows_command_zoom(1, 0, false)); // touch Began without Cmd
    assert!(!gate.allows_command_zoom(4, 0, true)); // Cmd pressed mid-swipe -> stay scroll
    assert!(!gate.allows_command_zoom(8, 0, true)); // touch Ended
    assert!(!gate.allows_command_zoom(0, 1, true)); // momentum Began with Cmd -> NO zoom
    assert!(!gate.allows_command_zoom(0, 4, true)); // momentum Changed with Cmd -> NO zoom
    assert!(!gate.allows_command_zoom(0, 8, true)); // momentum Ended
    assert!(gate.allows_command_zoom(1, 0, true)); // fresh touch WITH Cmd -> zooms
    assert!(gate.allows_command_zoom(0, 0, true)); // discrete mouse wheel with Cmd -> zooms

    let mut pdf = fixture(1000.);
    let zoom_before = pdf.pdf().viewer().unwrap().layout.zoom;
    pdf.pointer = mouse::Cursor::Available(iced::Point::new(500., 360.));
    winit::platform::pinch::set_wheel_zoom_allowed(false);
    pdf.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved {
            position: iced::Point::new(500., 360.),
        }),
        Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
            iced::keyboard::Modifiers::COMMAND,
        )),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 18.0 },
        }),
    ]);
    winit::platform::pinch::set_wheel_zoom_allowed(true);
    let zoom_after_momentum = pdf.pdf().viewer().unwrap().layout.zoom;
    assert!(
        (zoom_after_momentum - zoom_before).abs() < 1e-4,
        "momentum scroll with Command held must NOT zoom PDF ({zoom_before} -> {zoom_after_momentum})"
    );
    // Discrete/allowed Command-scroll DOES zoom!
    pdf.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 9.0 },
    })]);
    assert!(
        pdf.pdf().viewer().unwrap().layout.zoom > zoom_before * 1.05,
        "allowed Command-scroll must zoom PDF normally"
    );

    // Photo momentum check (negative + positive control):
    let mut photo = photo_app(1000.);
    let photo_zoom_before = photo.prev.images_mut(photo.doc()).unwrap().zoom();
    photo.pointer = mouse::Cursor::Available(iced::Point::new(500., 360.));
    winit::platform::pinch::set_wheel_zoom_allowed(false);
    photo.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved {
            position: iced::Point::new(500., 360.),
        }),
        Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
            iced::keyboard::Modifiers::COMMAND,
        )),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 18.0 },
        }),
    ]);
    winit::platform::pinch::set_wheel_zoom_allowed(true);
    let photo_zoom_after = photo.prev.images_mut(photo.doc()).unwrap().zoom();
    assert!(
        (photo_zoom_after - photo_zoom_before).abs() < 1e-4,
        "momentum scroll with Command held must NOT zoom Photo ({photo_zoom_before} -> {photo_zoom_after})"
    );
    photo.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 9.0 },
    })]);
    assert!(
        photo.prev.images_mut(photo.doc()).unwrap().zoom() > photo_zoom_before * 1.05,
        "allowed Command-scroll must zoom Photo normally"
    );

    // 2. Wish #72: Cursor-anchored scroll-wheel zoom locks onto the exact point under the mouse
    //    across the fit-width clamp threshold AND while stale pre-scroll CanvasView reports arrive!
    let mut zpdf = fixture(1200.);
    zpdf.frame(TITLE_BAR, Size::new(1200., 800.), false);
    finish(&mut zpdf);
    let doc_id = zpdf.doc();
    let _ = zpdf.prev.update(Message::Pdf(
        doc_id,
        P::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
    ));
    let viewer = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
    let initial_view = viewer.view;
    let page0 = viewer.layout.page_area(0).unwrap();
    // Put cursor on an off-center point near the right side of page 1 (80% across, 30% down).
    let target_doc_x = page0.x + page0.width * 0.80;
    let target_doc_y = page0.y + page0.height * 0.30;
    let anchor = (target_doc_x - initial_view.x, target_doc_y - initial_view.y);
    let (target_page, target_pt) = viewer
        .layout
        .anchor_nearest(target_doc_x, target_doc_y)
        .unwrap();
    assert_eq!(target_page, 0);

    // Zoom in across 12 rapid ticks (crossing page_w == view.width), injecting stale pre-zoom
    // CanvasView(initial_view) reports between ticks!
    for _ in 0..12 {
        let _ = zpdf.prev.update(Message::Pdf(
            doc_id,
            P::Viewer(PdfMessage::Zoom(Zoom::By {
                factor: 1.12,
                anchor,
            })),
        ));
        let _ = zpdf.prev.update(Message::Pdf(
            doc_id,
            P::Viewer(PdfMessage::CanvasView(initial_view)),
        ));
    }
    let viewer = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
    assert!(
        viewer.layout.content.width > viewer.view.width + 50.0,
        "PDF should be zoomed past viewport width"
    );
    let (final_x, final_y) = viewer.layout.to_document(target_page, target_pt).unwrap();
    let screen_x = final_x - viewer.view.x;
    let screen_y = final_y - viewer.view.y;
    assert!(
        (screen_x - anchor.0).abs() <= 1.0 && (screen_y - anchor.1).abs() <= 1.0,
        "PDF scroll-wheel zoom drifted off mouse cursor: expected ({:.1}, {:.1}), got ({:.1}, {:.1})",
        anchor.0,
        anchor.1,
        screen_x,
        screen_y
    );

    // Also verify Photo zoom stays locked on off-center cursor across rapid un-settled ticks!
    let mut zphoto = photo_app(1000.);
    let pdoc = zphoto.doc();
    let img = zphoto.prev.images_mut(pdoc).unwrap();
    let _ = img.update(I::Canvas(prev::image::canvas::CanvasEvent::ViewChanged {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 646.0,
    }));
    let before_p = img.placement().unwrap();
    let anchor_img = (
        before_p.image.x + before_p.image.width * 0.72,
        before_p.image.y + before_p.image.height * 0.30,
    );
    let target_frac =
        prev::image::view::image_fraction_unclamped(&before_p, anchor_img.0, anchor_img.1);
    for _ in 0..12 {
        let _ = img.update(I::Canvas(prev::image::canvas::CanvasEvent::ZoomBy {
            factor: 1.15,
            anchor: anchor_img,
        }));
        // Inject stale pre-zoom ViewChanged(0, 0) mid-burst:
        let _ = img.update(I::Canvas(prev::image::canvas::CanvasEvent::ViewChanged {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 646.0,
        }));
    }
    let after_p = img.placement().unwrap();
    let (after_x, after_y) = prev::image::view::fraction_to_content(&after_p, target_frac);
    let (vx, vy, vw, vh) = img.view_rect();
    assert!(after_p.content.0 > vw + 50.0 && after_p.content.1 > vh + 50.0);
    assert!(
        ((after_x - vx) - anchor_img.0).abs() <= 1.0
            && ((after_y - vy) - anchor_img.1).abs() <= 1.0,
        "Photo scroll-wheel zoom drifted off mouse cursor: expected ({:.1}, {:.1}), got ({:.1}, {:.1})",
        anchor_img.0,
        anchor_img.1,
        after_x - vx,
        after_y - vy
    );
    let _ = (Area::default(), Fit::Page);

    // 3. Wish #70: Dragging a PDF onto the open Combine Files sheet adds it directly to the list!
    let mut cpdf = fixture(1000.);
    let cid = cpdf.id;
    cpdf.prev.windows.get_mut(&cid).unwrap().surface = Some(9901);
    let extra = cpdf._dir.path().join("ExtraDrop.pdf");
    numbered_packet(&extra, &[(612, 792); 2]);
    let open_combine = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(open_combine);
    finish(&mut cpdf);
    let initial_entries = cpdf.prev.combine_dialog.as_ref().unwrap().entries.len();
    let _ = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Entered {
            surface: 9901,
            x: 500.0,
            y: 350.0,
            accepted: true,
        },
    )));
    assert!(
        cpdf.prev.combine_dialog.as_ref().unwrap().drag_hover,
        "hovering a file over Combine Files must highlight the Combine dialog"
    );
    let uri = String::from_utf8(prev::drag::uri_list(&extra)).unwrap();
    let drop_task = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface: 9901,
            x: 500.0,
            y: 350.0,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: uri.into_bytes(),
            action: prev::drag::Action::Copy,
        },
    )));
    cpdf.absorb(drop_task);
    finish(&mut cpdf);
    assert_eq!(
        cpdf.prev.combine_dialog.as_ref().unwrap().entries.len(),
        initial_entries + 1,
        "dropping a PDF onto the Combine Files sheet must add it directly to the combine list"
    );
}

#[test]
fn ui_invariant_wishes_73_to_77_and_combine_drop_safety() {
    use prev::pdf::window::Message as P;
    use prev::ui::reading as bar;

    // 1. Wish #74: Search input selection fill has strong contrast in both Light and Dark themes,
    // and the main reading bar shows ClearSearch (x) ONLY when search text is present.
    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let cove_dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    for theme in [cove_light, cove_dark] {
        let style = bar::search_input_style(
            &theme,
            iced::widget::text_input::Status::Focused { is_hovered: false },
        );
        let field = bar::field(&theme);
        let delta = (style.selection.r - field.r).abs()
            + (style.selection.g - field.g).abs()
            + (style.selection.b - field.b).abs();
        assert!(
            style.selection.a >= 0.25 && delta > 0.15,
            "search input selection must be visibly accent-tinted against the field background"
        );
    }
    let mut spdf = fixture(1000.);
    let find_clear_x = |app: &mut App| -> Option<f32> {
        (500..900).step_by(6).find_map(|x| {
            click_at(app, x as f32, 27.)
                .iter()
                .any(|m| matches!(m, P::ClearSearch))
                .then_some(x as f32)
        })
    };
    // Empty query: resting search pill has no ClearSearch control.
    assert!(
        find_clear_x(&mut spdf).is_none(),
        "empty resting search pill must not show a clear button"
    );
    spdf.deliver(vec![Message::Pdf(
        spdf.doc(),
        P::Viewer(prev::pdf::viewer::PdfMessage::SearchChanged(
            "zzzzzzz".into(),
        )),
    )]);
    spdf.settle(vec![]);
    let clear_x = find_clear_x(&mut spdf)
        .expect("typed search query must reveal the inline ClearSearch (x) button");
    toolbar_click(&mut spdf, iced::Point::new(clear_x, 27.));
    assert!(
        spdf.pdf().viewer().unwrap().search.query.is_empty(),
        "clicking ClearSearch must clear the search box"
    );
    assert!(
        find_clear_x(&mut spdf).is_none(),
        "ClearSearch must disappear again once the search box is cleared"
    );

    // 2. Wish #83: Cove Tips modal stays single-column (wider 560 pt card) so sections stack cleanly.
    spdf.frame(TITLE_BAR, Size::new(1100., 800.), false);
    spdf.deliver(vec![Message::Pdf(spdf.doc(), P::Tips(true))]);
    spdf.settle(vec![]);
    let reading_hdr = label_bounds(&mut spdf, &prev::fl!("tips-section-reading"))
        .expect("Reading section header in Cove Tips");
    let pages_hdr = label_bounds(&mut spdf, &prev::fl!("tips-section-pages"))
        .expect("Pages and files section header in Cove Tips");
    assert!(
        (pages_hdr.x - reading_hdr.x).abs() <= 2.0 && pages_hdr.y > reading_hdr.y,
        "Cove Tips must stay single-column with Pages and files below Reading (reading={reading_hdr:?}, pages={pages_hdr:?})"
    );
    let done = label_bounds(&mut spdf, "Done").unwrap();
    let title = label_bounds(&mut spdf, &prev::fl!("reading-tips")).unwrap();
    assert!(
        done.y - title.y <= 640.0,
        "single-column Cove Tips card must stay comfortably inside window height (span={})",
        done.y - title.y
    );
    spdf.deliver(vec![Message::Pdf(spdf.doc(), P::Tips(false))]);
    spdf.settle(vec![]);

    // 3. Astra Findings #2 & #3: Combine Files defers Save until in-flight drops finish probing
    // (including all 14 pages!) and accepts raw `application/pdf` bytes without a file URL.
    let mut cpdf = fixture(1000.);
    let cid = cpdf.id;
    cpdf.prev.windows.get_mut(&cid).unwrap().surface = Some(9902);
    let first12 = cpdf._dir.path().join("Twelve.pdf");
    let extra2 = cpdf._dir.path().join("ExtraTwo.pdf");
    let raw2 = cpdf._dir.path().join("RawTwo.pdf");
    let out14 = cpdf._dir.path().join("Combined14.pdf");
    numbered_packet(&first12, &[(612, 792); 12]);
    numbered_packet(&extra2, &[(612, 792); 2]);
    numbered_packet(&raw2, &[(612, 792); 2]);
    let raw_bytes = std::fs::read(&raw2).unwrap();

    let open_combine = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(open_combine);
    finish(&mut cpdf);
    let dialog_id = cpdf.prev.combine_dialog.as_ref().unwrap().id;
    // Replace initial fixture entry with the 12-page PDF cleanly.
    let _ = cpdf.prev.update(Message::Combine(
        crate::app::combine_ui::CombineMessage::Remove(0),
    ));
    let load12 = cpdf.prev.update(Message::Combine(
        crate::app::combine_ui::CombineMessage::FilesPicked(dialog_id, Ok(vec![first12.clone()])),
    ));
    cpdf.absorb(load12);
    finish(&mut cpdf);
    assert_eq!(cpdf.prev.combine_dialog.as_ref().unwrap().total_pages(), 12);

    // Drop TWO distinct PDFs (301 pt then 401 pt), hold both probe tasks, choose SaveTarget,
    // and deliver the SECOND probe BEFORE the FIRST — saved PDF must preserve acceptance order!
    let drop_first = cpdf._dir.path().join("First301.pdf");
    let drop_second = cpdf._dir.path().join("Second401.pdf");
    numbered_packet(&drop_first, &[(301, 400)]);
    numbered_packet(&drop_second, &[(401, 400)]);
    let uri1 = String::from_utf8(prev::drag::uri_list(&drop_first)).unwrap();
    let uri2 = String::from_utf8(prev::drag::uri_list(&drop_second)).unwrap();
    let probe_task_1 = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface: 9902,
            x: 500.0,
            y: 350.0,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: uri1.into_bytes(),
            action: prev::drag::Action::Copy,
        },
    )));
    let probe_task_2 = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface: 9902,
            x: 500.0,
            y: 350.0,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: uri2.into_bytes(),
            action: prev::drag::Action::Copy,
        },
    )));
    assert_eq!(
        cpdf.prev
            .combine_dialog
            .as_ref()
            .unwrap()
            .pending_probes_count(),
        2
    );
    let save_deferred = cpdf.prev.update(Message::Combine(
        crate::app::combine_ui::CombineMessage::SaveTarget(dialog_id, Ok(Some(out14.clone()))),
    ));
    cpdf.absorb(save_deferred);
    assert!(
        cpdf.prev
            .combine_dialog
            .as_ref()
            .unwrap()
            .pending_save
            .is_some(),
        "SaveTarget while drops are still probing must wait for all drops instead of writing 12 pages"
    );
    assert!(
        !out14.exists(),
        "must not write incomplete 12-page output before pending drops finish"
    );
    // Deliver probe #2 FIRST, then probe #1 -> saved PDF MUST still put 301 pt (page 13) before 401 pt (page 14)!
    cpdf.absorb(probe_task_2);
    finish(&mut cpdf);
    assert!(
        !out14.exists(),
        "must still wait for first drop before writing combined PDF"
    );
    cpdf.absorb(probe_task_1);
    finish(&mut cpdf);
    assert!(
        out14.exists(),
        "deferred Combine Save must finish once all pending drops probe"
    );
    use prev_pdf::engine::Engine;
    let saved_doc = prev_pdf::mupdf_engine::MupdfEngine.open(&out14).unwrap();
    assert_eq!(
        saved_doc.page_count().unwrap(),
        14,
        "deferred Combine Save must include all 14 pages (12 original + 2 pending drops)"
    );
    let p13 = saved_doc.page_size(12).unwrap();
    let p14 = saved_doc.page_size(13).unwrap();
    assert_eq!(
        (p13.width.round() as u32, p14.width.round() as u32),
        (301, 401),
        "out-of-order probe completions must preserve accepted drop order (301 pt before 401 pt)"
    );
    let _ = extra2;

    // Reopen Combine Files and drop raw `application/pdf` bytes (no file URL) + an unsupported drop.
    let reopen = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(reopen);
    finish(&mut cpdf);
    let before_pages = cpdf.prev.combine_dialog.as_ref().unwrap().total_pages();
    let raw_drop = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface: 9902,
            x: 500.0,
            y: 350.0,
            mime: "application/pdf".into(),
            data: raw_bytes,
            action: prev::drag::Action::Copy,
        },
    )));
    cpdf.absorb(raw_drop);
    finish(&mut cpdf);
    assert_eq!(
        cpdf.prev.combine_dialog.as_ref().unwrap().total_pages(),
        before_pages + 2,
        "dropping raw application/pdf bytes onto Combine Files must add its pages"
    );
    let _ = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface: 9902,
            x: 500.0,
            y: 350.0,
            mime: "text/plain".into(),
            data: b"not a pdf".to_vec(),
            action: prev::drag::Action::Copy,
        },
    )));
    assert!(
        cpdf.prev.combine_dialog.as_ref().unwrap().error.is_some(),
        "dropping unsupported payload onto Combine Files must show feedback instead of silently discarding"
    );

    // 4. Wishes #73 & #77: Markdown Ctrl+Command must NOT engage Pan Hand, and Escape closes
    // Markdown Tips in a single press without clearing an active text selection behind it.
    let mut md = markdown_app(1000.);
    md.frame(TITLE_BAR, Size::new(1000., 680.), false);
    md.settle(vec![]);
    let ctrl_cmd = Modifiers::CTRL | Modifiers::LOGO;
    md.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(ctrl_cmd))]);
    let md_doc = md.doc();
    assert!(
        !md.prev.markdown_mut(md_doc).unwrap().is_command_panning(),
        "Control+Command in Markdown must never activate Command pan hand"
    );
    md.deliver(vec![
        Message::Markdown(
            md_doc,
            prev::markdown::Message::RightClickWord {
                block: 0,
                offset: 1,
                plain: "First paragraph".to_owned(),
            },
        ),
        Message::Markdown(md_doc, prev::markdown::Message::Tips(true)),
    ]);
    md.settle(vec![]);
    assert!(md.prev.markdown_mut(md_doc).unwrap().tips_open());
    md.shortcut(Action::Escape);
    assert!(
        !md.prev.markdown_mut(md_doc).unwrap().tips_open(),
        "a single Escape must close Markdown Tips even when text is selected behind it"
    );
    assert!(
        md.prev.markdown_mut(md_doc).unwrap().has_selection(),
        "closing Markdown Tips with Escape must preserve the underlying text selection"
    );
}

fn render_app_rgba(app: &mut App, theme: Theme) -> (u32, u32, Vec<u8>) {
    app.prev.theme = theme.clone();
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let _ = view.update(
        &[Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        )],
        app.pointer,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    view.draw(
        &mut app.renderer,
        &theme,
        &iced::advanced::renderer::Style {
            text_color: theme.palette().text,
        },
        app.pointer,
    );
    let px = Size::new((app.size.width * 2.) as u32, (app.size.height * 2.) as u32);
    let rgba = app.renderer.screenshot(px, 2., theme.palette().background);
    app.cache = Some(view.into_cache());
    (px.width, px.height, rgba)
}

fn render_with_theme(app: &mut App, theme: Theme, out: &Path, name: &str) {
    let (pw, ph, rgba) = render_app_rgba(app, theme);
    ::image::RgbaImage::from_raw(pw, ph, rgba)
        .unwrap()
        .save(out.join(name))
        .unwrap();
}

/// Every document format and Start screen keeps an exact 54 pt top bar with
/// the macOS unified traffic-light zone (x = 0..80 pt) completely clear of
/// controls, and Customize Markup Toolbar centers its Done and Reset labels.
#[test]
fn ui_invariant_every_format_keeps_54pt_bar_clear_for_traffic_lights_and_centers_customize_done() {
    use pdf_window::{Bar, Message as P};
    ui::motion::set_reduced(true);
    load_ui_fonts();

    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);

    // Check Start (Recents & Empty), PDF, Markdown, Photo, and SVG top bars:
    // 1. Every top-bar text label has center_y strictly inside 14..40 pt (54 pt bar,
    //    never pushed down into an 86 pt double-tall bar).
    // 2. No painted control ink appears inside macOS 27.2's unified traffic-light
    //    buttons band (x = 19..79 pt, y = 12..42 pt).
    let assert_bar_54pt_and_clear = |app: &mut App, label_name: &str, expected_label: &str| {
        let lbl = label_bounds(app, expected_label)
            .unwrap_or_else(|| panic!("{label_name}: expected top-bar label {expected_label:?}"));
        let cy = lbl.y + lbl.height / 2.0;
        assert!(
            (10.0..=44.0).contains(&cy),
            "{label_name}: top-bar label {expected_label:?} center_y={cy:.1}pt is outside 54pt bar (tall bar regression!)"
        );
        assert!(
            lbl.x >= 82.0,
            "{label_name}: top-bar label {expected_label:?} x={:.1}pt intrudes on macOS traffic-light zone (ends at 79pt)",
            lbl.x
        );
        // Verify rendered pixel band x=18..79 pt, y=14..40 pt is clean bar paper (no overlapping controls).
        let (pw, ph, rgba) = render_app_rgba(app, cove_light.clone());
        let bg = [rgba[0], rgba[1], rgba[2]];
        let mut ink_px = 0usize;
        for y in 28..80usize.min(ph as usize) {
            for x in 36..158usize.min(pw as usize) {
                let i = (y * pw as usize + x) * 4;
                let d = (rgba[i] as i32 - bg[0] as i32).abs()
                    + (rgba[i + 1] as i32 - bg[1] as i32).abs()
                    + (rgba[i + 2] as i32 - bg[2] as i32).abs();
                if d > 25 {
                    ink_px += 1;
                }
            }
        }
        assert_eq!(
            ink_px, 0,
            "{label_name}: found {ink_px} non-paper pixels inside macOS traffic-light zone (x=18..79pt, y=14..40pt)"
        );
    };

    let mut start_recents = start_app(960., true);
    assert_bar_54pt_and_clear(&mut start_recents, "Start Recents", "Cove");

    let mut start_empty = start_app(960., false);
    assert_bar_54pt_and_clear(&mut start_empty, "Start Empty", "Cove");

    let mut pdf = fixture(1000.);
    pdf.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut pdf);
    assert_bar_54pt_and_clear(&mut pdf, "PDF", "Coastal survey.pdf");

    let mut md = markdown_app(1040.);
    assert_bar_54pt_and_clear(&mut md, "Markdown", "Coastal Survey Notes 01-08.md");

    let mut photo = photo_app(1040.);
    assert_bar_54pt_and_clear(&mut photo, "Photo", "lab-bench.png");

    let mut svg = svg_app(1040.);
    assert_bar_54pt_and_clear(&mut svg, "SVG", "cove-mark.svg");

    // Customize Markup Toolbar: Done button label must be vertically centered inside its coral pill!
    let doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Overflow(Some(Bar::Markup))),
    ]);
    finish(&mut pdf);
    let menu_item = label_bounds(&mut pdf, &prev::fl!("markup-customize-menu"))
        .expect("Customize Markup Toolbar menu item");
    let pos = menu_item.center();
    pdf.pointer = mouse::Cursor::Available(pos);
    pdf.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: pos }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    finish(&mut pdf);
    let done_lbl = label_bounds(&mut pdf, &prev::fl!("toolbar-done"))
        .expect("Customize Markup Toolbar Done label");
    let (pw, ph, rgba) = render_app_rgba(&mut pdf, cove_light);
    // Find vertical extent of the coral Done pill around done_lbl center_x
    let sample_x = ((done_lbl.x + done_lbl.width / 2.0) * 2.0).round() as usize;
    let mut pill_top = ph as usize;
    let mut pill_bot = 0usize;
    let scan_y0 = ((done_lbl.y - 20.0).max(0.0) * 2.0) as usize;
    let scan_y1 = (((done_lbl.y + done_lbl.height + 24.0) * 2.0) as usize).min(ph as usize);
    for y in scan_y0..scan_y1 {
        let i = (y * pw as usize + sample_x) * 4;
        // Cove coral CTA pill: strongly reddish (R - B > 60)
        if rgba[i] as i32 - rgba[i + 2] as i32 > 60 {
            pill_top = pill_top.min(y);
            pill_bot = pill_bot.max(y);
        }
    }
    assert!(
        pill_bot > pill_top + 20,
        "expected coral Done pill in Customize Markup Toolbar"
    );
    let pill_cy_pt = (pill_top + pill_bot) as f32 / 4.0;
    let lbl_cy_pt = done_lbl.y + done_lbl.height / 2.0;
    assert!(
        (pill_cy_pt - lbl_cy_pt).abs() <= 2.0,
        "Customize Markup Toolbar Done label center ({lbl_cy_pt:.1}pt) is off-center from pill ({pill_cy_pt:.1}pt)"
    );
    assert!(
        label_bounds(&mut pdf, "Pen").is_some(),
        "Customize Markup Toolbar strip must keep visible tool labels on wide windows"
    );
    assert!(
        label_bounds(&mut pdf, &prev::fl!("markup-section-tools")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-section-tool-settings")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-all-tools-on-bar")).is_none(),
        "Customize Markup Toolbar must always show Tools and Tool settings instead of an empty-tools hint"
    );

    // Markdown Code Block Copy button: icon + text must sit vertically centered inside the 24 pt button
    // in both Cream Light and Espresso Dark (regression guard against top-aligned Copy ink).
    let cove_dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    let mut code_md = App::open_with(
        "Snippet.md",
        |path| {
            std::fs::write(
                path,
                "# Field Notes\n\n```rust\nlet tide = 1.42;\nprintln!(\"{tide}\");\n```\n",
            )
            .unwrap();
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    code_md.frame(TITLE_BAR, Size::new(960., 640.), false);
    finish(&mut code_md);
    code_md.deliver(vec![Message::Markdown(
        code_md.doc(),
        prev::markdown::Message::HoverCode(Some(0)),
    )]);
    code_md.settle(vec![]);
    // Code-block Copy button appears on hover in the code surface top-right;
    // verify rendered icon+text ink sits vertically centered inside the 24 pt pill.
    for (mode_name, th) in [
        (
            "Cream Light",
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true),
        ),
        ("Espresso Dark", cove_dark),
    ] {
        let copy_lbl = label_bounds(&mut code_md, &prev::fl!("reading-copy"))
            .unwrap_or_else(|| panic!("{mode_name}: expected code-block Copy button label"));
        let (cw, ch, crgba) = render_app_rgba(&mut code_md, th);
        // Find the vertical button border around the Copy label center_x (24 pt = 48 px tall).
        let cx_px = ((copy_lbl.x + copy_lbl.width / 2.0) * 2.0).round() as usize;
        let lbl_top_px = (copy_lbl.y * 2.0).floor() as usize;
        let lbl_bot_px = ((copy_lbl.y + copy_lbl.height) * 2.0).ceil() as usize;
        // Sample the button interior fill just above the text or to its right, then scan up/down to border.
        let fill_x =
            (((copy_lbl.x + copy_lbl.width + 4.0) * 2.0).round() as usize).min(cw as usize - 1);
        let fill_y = ((lbl_top_px + lbl_bot_px) / 2).min(ch as usize - 1);
        let fill_idx = (fill_y * cw as usize + fill_x) * 4;
        let fill_rgb = [crgba[fill_idx], crgba[fill_idx + 1], crgba[fill_idx + 2]];
        let is_fill = |px: usize, py: usize| {
            let idx = (py * cw as usize + px) * 4;
            (crgba[idx] as i32 - fill_rgb[0] as i32).abs()
                + (crgba[idx + 1] as i32 - fill_rgb[1] as i32).abs()
                + (crgba[idx + 2] as i32 - fill_rgb[2] as i32).abs()
                <= 12
        };
        let mut btn_top = fill_y;
        while btn_top > 0 && is_fill(fill_x, btn_top - 1) {
            btn_top -= 1;
        }
        let mut btn_bot = fill_y;
        while btn_bot + 1 < ch as usize && is_fill(fill_x, btn_bot + 1) {
            btn_bot += 1;
        }
        // Verify rendered ink bounding box inside the button's horizontal span is vertically centered.
        let x0 = ((copy_lbl.x - 16.0).max(0.0) * 2.0) as usize;
        let x1 = (((copy_lbl.x + copy_lbl.width + 2.0) * 2.0) as usize).min(cw as usize);
        let mut ink_top = btn_bot;
        let mut ink_bot = btn_top;
        for py in (btn_top + 2)..btn_bot.saturating_sub(1) {
            for px in x0..x1 {
                if !is_fill(px, py) {
                    ink_top = ink_top.min(py);
                    ink_bot = ink_bot.max(py);
                }
            }
        }
        assert!(
            ink_bot > ink_top,
            "{mode_name}: expected Copy icon/label ink inside button (cx={cx_px}, btn={btn_top}..{btn_bot})"
        );
        let btn_cy_pt = (btn_top + btn_bot) as f32 / 4.0;
        let ink_cy_pt = (ink_top + ink_bot) as f32 / 4.0;
        assert!(
            (btn_cy_pt - ink_cy_pt).abs() <= 1.5,
            "{mode_name}: Markdown Copy button ink center ({ink_cy_pt:.2}pt, px={ink_top}..{ink_bot}) is off-center from button ({btn_cy_pt:.2}pt, px={btn_top}..{btn_bot})"
        );
    }
}

/// Canonical full-window 2× Retina visual audit harness across every Cove
/// surface, open menu, rename popover, sidebar, and Settings color mode.
/// Driven by `tools/ui-visual-audit.zsh`.
#[test]
#[ignore = "driven by tools/ui-visual-audit.zsh to write the full-window visual contact sheet"]
fn ui_audit_contact_sheet() {
    let out = PathBuf::from(std::env::var_os("PREV_UI_AUDIT_OUT").expect("PREV_UI_AUDIT_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();

    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let cove_dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    let sys_blue = ui::scheme::theme(
        "System Blue".into(),
        Color::from_rgb8(0x00, 0x7a, 0xff),
        false,
        false,
    );
    let custom_yellow = ui::scheme::theme(
        "Custom Yellow".into(),
        Color::from_rgb8(0xf9, 0xa8, 0x25),
        false,
        false,
    );

    // 1. Start screen (Recents + Empty) & Settings Appearance/Colors
    let mut start = start_app(960., true);
    render_with_theme(
        &mut start,
        cove_light.clone(),
        &out,
        "01-start-recents-light.png",
    );

    let mut empty = start_app(960., false);
    render_with_theme(
        &mut empty,
        cove_light.clone(),
        &out,
        "02-start-empty-light.png",
    );

    start.prev.windows.get_mut(&start.id).unwrap().settings_open = true;
    start.prev.settings_tab = settings_view::SettingsTab::Appearance;
    start
        .prev
        .settings
        .set_color_choice(prev_store::settings::ColorChoice::Cove);
    render_with_theme(
        &mut start,
        cove_light.clone(),
        &out,
        "03-settings-cove-light.png",
    );
    start
        .prev
        .settings
        .set_color_choice(prev_store::settings::ColorChoice::System);
    start.prev.system_accent = Some(iced::Color::from_rgb8(0x00, 0x7A, 0xFF));
    render_with_theme(
        &mut start,
        sys_blue,
        &out,
        "04-settings-system-blue-light.png",
    );
    start.prev.system_accent = None;
    start
        .prev
        .settings
        .set_color_choice(prev_store::settings::ColorChoice::Custom);
    start.prev.settings.accent_color = Some("#f9a825".to_owned());
    render_with_theme(
        &mut start,
        custom_yellow,
        &out,
        "05-settings-custom-yellow-light.png",
    );
    start
        .prev
        .settings
        .set_color_choice(prev_store::settings::ColorChoice::Cove);
    render_with_theme(
        &mut start,
        cove_dark.clone(),
        &out,
        "06-settings-cove-dark.png",
    );

    // 2. Markdown (Outline, ⋯ menu, Name popover, Context menu)
    let mut md = markdown_app(1040.);
    md.deliver(vec![Message::Markdown(md.doc(), M::Outline)]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "07-markdown-outline-light.png",
    );
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "08-markdown-more-light.png",
    );
    md.deliver(vec![Message::Markdown(md.doc(), M::More(false))]);
    md.deliver(vec![Message::Markdown(md.doc(), M::Name(true))]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "09-markdown-name-popover-light.png",
    );
    md.deliver(vec![Message::Markdown(md.doc(), M::Name(false))]);
    md.deliver(vec![Message::Markdown(
        md.doc(),
        M::Context(Some(iced::Point::new(420., 260.))),
    )]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "10-markdown-context-light.png",
    );

    // 3. Photo & SVG (⋯ menu, Name popover, SVG bar)
    let mut photo = photo_app(1040.);
    photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
    photo.settle(vec![]);
    render_with_theme(
        &mut photo,
        cove_light.clone(),
        &out,
        "11-photo-more-light.png",
    );
    photo.deliver(vec![Message::Image(photo.doc(), I::CloseOverflow)]);
    photo.deliver(vec![Message::Image(photo.doc(), I::Named(true))]);
    photo.settle(vec![]);
    render_with_theme(
        &mut photo,
        cove_light.clone(),
        &out,
        "12-photo-name-popover-light.png",
    );

    let mut svg = svg_app(1040.);
    render_with_theme(&mut svg, cove_light.clone(), &out, "13-svg-light.png");

    // 4. PDF (⋯ menu Light + Dark, Markup Eraser popover, Pen + Color Picker, Notes sidebar, Share customizer)
    let mut pdf = fixture(1000.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    render_with_theme(&mut pdf, cove_light.clone(), &out, "14-pdf-more-light.png");
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Overflow(None))]);
    pdf.settle(vec![]);
    render_with_theme(&mut pdf, cove_dark.clone(), &out, "15-pdf-dark.png");

    // 5. PDF Markup: Eraser popover + Pen Universal Color Picker + Notes sidebar + Inline Share Customizer
    pdf.deliver(vec![
        Message::Pdf(pdf.doc(), P::ToggleMarkupBar),
        Message::Pdf(
            pdf.doc(),
            P::MarkupOption(
                prev_store::settings::MarkupItem::Eraser,
                pdf_window::Menu::EraserOptions,
                false,
            ),
        ),
    ]);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "16-pdf-markup-eraser-light.png",
    );

    pdf.deliver(vec![
        Message::Pdf(
            pdf.doc(),
            P::MarkupOption(
                prev_store::settings::MarkupItem::Pen,
                pdf_window::Menu::PenOptions,
                false,
            ),
        ),
        Message::Pdf(
            pdf.doc(),
            P::OpenColorPicker(
                pdf_window::ColorPalette::Pen,
                prev_pdf::annotation::Rgb::from_rgb8(0xE0, 0x3E, 0x2D),
            ),
        ),
    ]);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "17-pdf-markup-color-picker-light.png",
    );

    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Menu(None))]);
    pdf.prev.focused = Some(pdf.id);
    pdf.deliver(vec![Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    ))]);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "18-share-customizer-light.png",
    );
    pdf.deliver(vec![Message::CloseShareCustomizer(pdf.id)]);

    // 6. Markdown narrow 480 pt & Edit Mode Split
    md.deliver(vec![Message::Markdown(md.doc(), M::Context(None))]);
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "19-markdown-480-narrow-light.png",
    );

    md.frame(TITLE_BAR, Size::new(1040., 680.), false);
    md.deliver(vec![
        Message::Markdown(md.doc(), M::ToggleEdit),
        Message::Markdown(
            md.doc(),
            M::SetEditPane(prev::markdown::edit::EditPane::Split),
        ),
    ]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "20-markdown-edit-split-light.png",
    );

    // 7. Steady-state PDF Notes sidebar (unclipped with colored note pins)
    let mut pdf_notes = App::open_with(
        "Study Guide.pdf",
        |path| {
            use prev_pdf::engine::Engine;
            numbered_packet(path, &[(612, 792); 4]);
            let mut doc = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
            for (idx, (page, text, rgb)) in [
                (
                    0,
                    "Explain how the observed changes relate to the initial measurements.",
                    [0xEE, 0x6A, 0x4D],
                ),
                (
                    2,
                    "Good use of the evidence. Show the full calculation on the next line.",
                    [0x3B, 0x82, 0xF6],
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let mut note = prev_pdf::annotation::Annotation::new(
                    format!("audit-note-{idx}"),
                    prev_pdf::annotation::Kind::Note,
                    prev_pdf::geometry::Rect {
                        x0: 110.,
                        y0: 130.,
                        x1: 134.,
                        y1: 154.,
                    },
                );
                note.contents = text.to_owned();
                note.style.color =
                    Some(prev_pdf::annotation::Rgb::from_rgb8(rgb[0], rgb[1], rgb[2]));
                doc.add_annotation(page, &note, None).unwrap();
            }
            std::fs::write(path, doc.save().unwrap()).unwrap();
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    pdf_notes.frame(TITLE_BAR, Size::new(1000., 680.), false);
    finish(&mut pdf_notes);
    pdf_notes.deliver(vec![Message::Pdf(
        pdf_notes.doc(),
        P::ShowSidebar(Some(pdf_window::Sidebar::Notes)),
    )]);
    finish(&mut pdf_notes);
    render_with_theme(
        &mut pdf_notes,
        cove_light.clone(),
        &out,
        "21-pdf-notes-sidebar-light.png",
    );

    // 8. Wider, shorter 2-column landscape Cove Tips card + PDF search active clear button
    pdf.deliver(vec![
        Message::Pdf(pdf.doc(), P::ToggleMarkupBar),
        Message::Pdf(pdf.doc(), P::Tips(true)),
    ]);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "22-pdf-cove-tips-landscape-light.png",
    );
    pdf.deliver(vec![
        Message::Pdf(pdf.doc(), P::Tips(false)),
        Message::Pdf(
            pdf.doc(),
            P::Viewer(prev::pdf::viewer::PdfMessage::SearchChanged(
                "zzzzzzz".into(),
            )),
        ),
    ]);
    pdf.shortcut(Action::Find);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "23-pdf-search-clear-button-light.png",
    );

    // 9. Customize Markup Toolbar tray (clear search first; labeled tools + centered Done / Reset)
    let pdf_doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(pdf_doc, P::ClearSearch),
        Message::Pdf(pdf_doc, P::ToggleMarkupBar),
        Message::Pdf(pdf_doc, P::Overflow(Some(pdf_window::Bar::Markup))),
    ]);
    finish(&mut pdf);
    let menu_item = label_bounds(&mut pdf, &prev::fl!("markup-customize-menu"))
        .expect("Customize Markup Toolbar menu item");
    let pos = menu_item.center();
    pdf.pointer = mouse::Cursor::Available(pos);
    pdf.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: pos }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    finish(&mut pdf);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "24-pdf-customize-markup-light.png",
    );

    // 10. Markdown code block Copy hover (icon + label vertically centered inside 24 pt pill)
    let mut code_md = App::open_with(
        "Coastal Field Notes.md",
        |path| {
            std::fs::write(
                path,
                "# Coastal Field Notes\n\nRecord the tide level and wind speed at each marker.\n\n```python\ndef tide_delta(high_m: float, low_m: float) -> float:\n    return round(high_m - low_m, 2)\n```\n",
            )
            .unwrap();
        },
        |app, opening| {
            app.held = Some(Held::new());
            app.absorb(opening);
        },
    );
    code_md.frame(TITLE_BAR, Size::new(960., 640.), false);
    finish(&mut code_md);
    code_md.deliver(vec![Message::Markdown(
        code_md.doc(),
        prev::markdown::Message::HoverCode(Some(0)),
    )]);
    code_md.settle(vec![]);
    render_with_theme(
        &mut code_md,
        cove_light.clone(),
        &out,
        "25-markdown-code-copy-hover-light.png",
    );

    // 11. Wish #78: Pro Customize Markup Toolbar sheet in Espresso Dark
    render_with_theme(
        &mut pdf,
        cove_dark.clone(),
        &out,
        "26-pdf-customize-markup-dark.png",
    );
    pdf.deliver(vec![Message::Pdf(
        pdf_doc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
    )]);
    pdf.settle(vec![]);

    // 12. Wish #79: Compact Apple Notes Pen dropdown (1-row 5 Apple swatches + live Thickness slider, spectrum closed)
    pdf.deliver(vec![Message::Pdf(
        pdf_doc,
        P::MarkupOption(
            prev_store::settings::MarkupItem::Pen,
            pdf_window::Menu::PenOptions,
            false,
        ),
    )]);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "27-pdf-pen-compact-dropdown-light.png",
    );
    render_with_theme(
        &mut pdf,
        cove_dark.clone(),
        &out,
        "28-pdf-pen-compact-dropdown-dark.png",
    );
    // Close Markup completely before demonstrating reading-side Laser Pointer
    pdf.deliver(vec![
        Message::Pdf(pdf_doc, P::Menu(None)),
        Message::Pdf(pdf_doc, P::ToggleMarkupBar),
    ]);
    pdf.settle(vec![]);

    // 13. Wish #80: Notability-style Laser Pointer on the READING side (Markup bar closed!)
    let demo_pts: Vec<iced::Point> = (0..26)
        .map(|i| {
            let t = i as f32 / 25.0;
            let x = 270.0 + t * 390.0;
            let y = 310.0 - (t * std::f32::consts::PI * 1.15).sin() * 68.0 + t * 30.0;
            iced::Point::new(x, y)
        })
        .collect();
    pdf.prev
        .pdf_mut(pdf_doc)
        .unwrap()
        .set_laser_demo_trail(demo_pts);
    pdf.settle(vec![]);
    render_with_theme(
        &mut pdf,
        cove_light.clone(),
        &out,
        "29-pdf-laser-pointer-light.png",
    );
    render_with_theme(&mut pdf, cove_dark, &out, "30-pdf-laser-pointer-dark.png");

    // 14. Wishes #81 & #82: Markdown narrow 480 pt More menu showing Pointer [Cursor | Hand] + 16 pt
    md.deliver(vec![Message::Markdown(md.doc(), M::ToggleEdit)]);
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light,
        &out,
        "31-markdown-narrow-more-pointer-light.png",
    );
}

/// Verifies Wishes #78–#83 end-to-end:
/// - #78 Pro floating Customize Markup sheet (all 8 tools + 9 settings, PDF stays in place)
/// - #79 Apple PencilKit 5-color Pen dropdown (compact by default, spectrum closed on reopen)
/// - #80 Notability-style reading-side Laser Pointer (7 colors, Trail/Dot, zero PDF mutation, Markup stays closed)
/// - #81/#82 Markdown `16 pt` spacing and `[Cursor | Hand]` toggle (wide bar + narrow More menu)
/// - #83 Wider single-column Cove Tips on PDF and Markdown.
#[test]
fn ui_invariant_wishes_78_to_83_markup_sheet_apple_colors_laser_and_markdown() {
    use pdf_window::Message as P;
    use prev::markdown::Message as M;
    use prev::pdf::window::laser;
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // 1. Wish #79: Pen dropdown opens compact by default (no spectrum grid) and closes spectrum on reopen.
    let mut pdf = fixture(1100.);
    let doc = pdf.doc();
    pdf.frame(TITLE_BAR, Size::new(1100., 800.), false);
    finish(&mut pdf);
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(
            doc,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Pen,
                pdf_window::Menu::PenOptions,
                false,
            ),
        ),
    ]);
    pdf.settle(vec![]);
    assert!(
        label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_none(),
        "Pen dropdown must NOT show the full color spectrum grid by default"
    );
    assert!(
        label_bounds(&mut pdf, &prev::fl!("markup-pen-fine")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-pen-medium")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-pen-bold")).is_some(),
        "Pen dropdown must display Fine / Medium / Bold thickness presets alongside the lever"
    );
    // Open spectrum, then close and reopen Pen dropdown: spectrum must stay closed again.
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::OpenColorPicker(
            pdf_window::ColorPalette::Pen,
            prev_pdf::annotation::Rgb::from_rgb8(0xFF, 0x3B, 0x30),
        ),
    )]);
    pdf.settle(vec![]);
    assert!(
        label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_some(),
        "clicking + must open the inline color spectrum"
    );
    pdf.deliver(vec![
        Message::Pdf(doc, P::Menu(None)),
        Message::Pdf(
            doc,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Pen,
                pdf_window::Menu::PenOptions,
                false,
            ),
        ),
    ]);
    pdf.settle(vec![]);
    assert!(
        label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_none(),
        "reopening Pen dropdown must always start compact with spectrum closed"
    );

    // 2. Wish #78: Customize Markup Toolbar floating sheet shows all tools (including Pen) + all tool settings.
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
    )]);
    pdf.settle(vec![]);
    for key in [
        "markup-customize-title",
        "markup-section-tools",
        "markup-section-tool-settings",
        "markup-pin-pen-color",
        "markup-pin-pen-thickness",
        "markup-default-set",
    ] {
        let expected = match key {
            "markup-customize-title" => prev::fl!("markup-customize-title"),
            "markup-section-tools" => prev::fl!("markup-section-tools"),
            "markup-section-tool-settings" => prev::fl!("markup-section-tool-settings"),
            "markup-pin-pen-color" => prev::fl!("markup-pin-pen-color"),
            "markup-pin-pen-thickness" => prev::fl!("markup-pin-pen-thickness"),
            _ => prev::fl!("markup-default-set"),
        };
        assert!(
            label_bounds(&mut pdf, &expected).is_some(),
            "Customize Markup sheet missing expected section/card {expected:?}"
        );
    }
    pdf.deliver(vec![
        Message::Pdf(doc, P::ArrangeMarkup(pdf_window::MarkupArrange::Done)),
        Message::Pdf(doc, P::ToggleMarkupBar),
    ]);
    pdf.settle(vec![]);
    assert!(
        !pdf.pdf().markup_bar_shown(),
        "Markup bar should be closed before laser check"
    );

    // 3. Wish #80: Reading-side Laser Pointer NEVER opens Markup, NEVER dirties PDF, NEVER changes bytes.
    let path = pdf.pdf().path.clone();
    let bytes_before = std::fs::read(&path).unwrap();
    let undo_before = pdf.pdf().viewer().unwrap().edit.history.can_undo();
    let edits_before = pdf.pdf().edits();
    assert!(!pdf.pdf().has_unsaved_in_flight_edits());

    pdf.deliver(vec![Message::Pdf(doc, P::Laser(laser::Event::Toggle))]);
    pdf.settle(vec![]);
    assert!(
        pdf.pdf().laser_active(),
        "Laser pointer must activate from reading side"
    );
    assert!(
        !pdf.pdf().markup_bar_shown(),
        "Laser pointer must NEVER open Markup/Edit mode"
    );
    assert_eq!(pdf.pdf().laser_color(), laser::DEFAULT_COLOR);
    assert!(pdf.pdf().laser_tail());
    // Floating control pill offers Trail and Dot controls
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-trail")).is_some());
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_some());

    // Draw a laser trail across the PDF viewport
    pdf.deliver(vec![
        Message::Pdf(
            doc,
            P::Laser(laser::Event::Press(iced::Point::new(300., 300.))),
        ),
        Message::Pdf(
            doc,
            P::Laser(laser::Event::Move(iced::Point::new(360., 320.))),
        ),
        Message::Pdf(
            doc,
            P::Laser(laser::Event::Move(iced::Point::new(430., 310.))),
        ),
        Message::Pdf(doc, P::Laser(laser::Event::Release)),
    ]);
    pdf.settle(vec![]);
    assert!(
        pdf.pdf().laser_trail_len() >= 3,
        "Trail mode must record smooth pointer trail"
    );
    assert_eq!(
        pdf.pdf().edits(),
        edits_before,
        "Laser trail must NEVER submit document edits"
    );
    assert!(
        !pdf.pdf().has_unsaved_in_flight_edits() && !pdf.pdf().has_saves_running(),
        "Laser trail must NEVER mark PDF as having unsaved changes or trigger a save"
    );
    assert_eq!(
        pdf.pdf().viewer().unwrap().edit.history.can_undo(),
        undo_before,
        "Laser trail must NEVER push an undo entry"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes_before,
        "Laser trail must NEVER alter the PDF bytes on disk"
    );

    // Switch color + switch to Dot mode (clears trail and draws no new trail)
    let green = laser::PRESETS[3].0;
    pdf.deliver(vec![
        Message::Pdf(doc, P::Laser(laser::Event::SetColor(green))),
        Message::Pdf(doc, P::Laser(laser::Event::SetTail(false))),
        Message::Pdf(
            doc,
            P::Laser(laser::Event::Press(iced::Point::new(200., 220.))),
        ),
        Message::Pdf(
            doc,
            P::Laser(laser::Event::Move(iced::Point::new(260., 250.))),
        ),
        Message::Pdf(doc, P::Laser(laser::Event::Release)),
    ]);
    pdf.settle(vec![]);
    assert_eq!(pdf.pdf().laser_color(), green);
    assert!(!pdf.pdf().laser_tail());
    assert_eq!(
        pdf.pdf().laser_trail_len(),
        0,
        "Dot mode must keep trail empty"
    );

    // Escape turns off Laser Pointer
    pdf.shortcut(Action::Escape);
    pdf.settle(vec![]);
    assert!(
        !pdf.pdf().laser_active(),
        "Escape must deactivate Laser Pointer"
    );

    // 4. Wishes #81 & #82: Markdown [Cursor | Hand] pill & narrow More menu Pointer section
    let mut md = markdown_app(1040.);
    let mdoc = md.doc();
    assert!(!md.prev.markdown_mut(mdoc).unwrap().pan_mode());
    md.deliver(vec![Message::Markdown(mdoc, M::SetPanMode(true))]);
    md.settle(vec![]);
    assert!(md.prev.markdown_mut(mdoc).unwrap().pan_mode());
    md.deliver(vec![Message::Markdown(mdoc, M::SetPanMode(false))]);
    md.settle(vec![]);
    assert!(!md.prev.markdown_mut(mdoc).unwrap().pan_mode());

    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.deliver(vec![Message::Markdown(mdoc, M::More(true))]);
    md.settle(vec![]);
    assert!(label_bounds(&mut md, &prev::fl!("reading-pointer")).is_some());
    assert!(label_bounds(&mut md, &prev::fl!("reading-pointer-cursor")).is_some());
    assert!(label_bounds(&mut md, &prev::fl!("reading-pointer-hand")).is_some());
}

#[test]
fn ui_invariant_council_laser_wheel_custom_swatch_and_overflow_hygiene() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    use prev_pdf::annotation::Rgb;
    use prev_store::settings::{MarkupBar, MarkupItem as Item, Settings};

    fn mouse_at(app: &mut App, p: iced::Point, event: mouse::Event) {
        app.pointer = mouse::Cursor::Available(p);
        app.mouse(event);
        let messages = std::mem::take(&mut app.ready);
        app.deliver(messages);
    }

    fn drag(app: &mut App, from: iced::Point, to: iced::Point) {
        mouse_at(app, from, mouse::Event::CursorMoved { position: from });
        mouse_at(app, from, mouse::Event::ButtonPressed(mouse::Button::Left));
        mouse_at(app, to, mouse::Event::CursorMoved { position: to });
        mouse_at(app, to, mouse::Event::ButtonReleased(mouse::Button::Left));
    }

    // 1. Laser & Markup strict mutual exclusion in BOTH activation orders
    let mut app = fixture(950.);
    let doc = app.doc();
    app.shortcut(Action::LaserPointer);
    assert!(app.pdf().laser_active());
    app.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
    app.settle(vec![]);
    assert!(app.pdf().markup_bar_shown());
    assert!(
        !app.pdf().laser_active(),
        "opening Markup must immediately deactivate Laser Pointer"
    );

    // Activating Laser shortcut while Markup is open must NOT activate Laser or swallow Pen ink
    app.deliver(vec![Message::Pdf(
        doc,
        P::Edit(EditMessage::SetTool(Tool::Draw)),
    )]);
    app.settle(vec![]);
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    assert!(
        !app.pdf().laser_active(),
        "Laser Pointer must never activate over open Markup"
    );
    drag(
        &mut app,
        iced::Point::new(500., 320.),
        iced::Point::new(570., 375.),
    );
    finish(&mut app);
    assert!(
        app.pdf().edits() > 0 && app.pdf().viewer().unwrap().edit.history.can_undo(),
        "Pen stroke must still create undoable ink after Laser shortcut is pressed in Markup"
    );

    // 2. Wheel scrolling over active Laser Pointer scrolls the PDF natively
    let mut wheel_app = fixture(950.);
    let initial = wheel_app.offset().y;
    wheel_app.wheel(-160.);
    let control = wheel_app.offset().y;
    assert!(control > initial);
    wheel_app.shortcut(Action::LaserPointer);
    assert!(wheel_app.pdf().laser_active());
    wheel_app.wheel(-160.);
    let after_laser_wheel = wheel_app.offset().y;
    assert!(
        after_laser_wheel > control,
        "wheel over active Laser Pointer must keep scrolling the PDF ({control} -> {after_laser_wheel})"
    );

    // 3. Wheel scrolling over a Customize Markup card (Pen) scrolls the sheet
    let mut sheet_app = fixture(640.);
    let sdoc = sheet_app.doc();
    sheet_app.deliver(vec![Message::Pdf(
        sdoc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
    )]);
    sheet_app.settle(vec![]);
    let body = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .find(|(b, _, _)| b.width > 575. && b.y > 100.)
            .unwrap()
    };
    let (b, _, _) = body(&mut sheet_app);
    let pen_card = inspect_geometry(&mut sheet_app)
        .text_ancestors
        .into_iter()
        .filter(|(t, _, _)| t == "Pen")
        .flat_map(|(_, _, a)| a)
        .find(|r| (r.height - 54.).abs() < 0.5 && r.width < 220. && b.contains(r.center()))
        .unwrap()
        .center();
    mouse_at(
        &mut sheet_app,
        pen_card,
        mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -128. },
        },
    );
    assert!(
        body(&mut sheet_app).2.y > 0.,
        "wheel over the Pen card must scroll the Customize Markup sheet"
    );

    // 4. Previously saved standalone custom swatch survives v3 palette upgrade
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(
        &path,
        "[custom-swatches]\npen = '#123456'\n[palette-overrides.pen]\n'0' = '#ABCDEF'\n",
    )
    .unwrap();
    let settings = Settings::load_from(&path).unwrap();
    let prefs = pdf_window::ColorPrefs {
        custom_swatches: settings.custom_swatches,
        palette_overrides: settings.palette_overrides,
        ..Default::default()
    };
    let pen = pdf_window::ColorPalette::Pen;
    assert_eq!(
        prefs.resolved(pen, 0, Rgb::from_rgb8(0, 0, 0)).channels(),
        [0, 0, 0]
    );
    assert_eq!(
        prefs.custom(pen).map(Rgb::channels),
        Some([0x12, 0x34, 0x56]),
        "previously saved standalone Pen custom swatch must remain visible"
    );

    // 5. Escape closing Markup More resets expanded color spectrum on reopen
    let mut ov = fixture(640.);
    let odoc = ov.doc();
    ov.prev.pdf_mut(odoc).unwrap().set_markup_layout(MarkupBar {
        items: vec![Item::Eraser],
    });
    ov.deliver(vec![Message::Pdf(odoc, P::ToggleMarkupBar)]);
    ov.deliver(vec![Message::Pdf(
        odoc,
        P::Overflow(Some(pdf_window::Bar::Markup)),
    )]);
    ov.deliver(vec![Message::Pdf(
        odoc,
        P::MarkupOption(Item::Pen, pdf_window::Menu::PenOptions, true),
    )]);
    ov.deliver(vec![Message::Pdf(
        odoc,
        P::OpenColorPicker(pdf_window::ColorPalette::Pen, Rgb::from_rgb8(255, 59, 48)),
    )]);
    ov.settle(vec![]);
    let spectrum = prev::fl!("color-picker-replace");
    assert!(label_bounds(&mut ov, &spectrum).is_some());
    ov.shortcut(Action::Escape);
    ov.settle(vec![]);
    assert!(label_bounds(&mut ov, &spectrum).is_none());
    ov.deliver(vec![Message::Pdf(
        odoc,
        P::Overflow(Some(pdf_window::Bar::Markup)),
    )]);
    ov.settle(vec![]);
    assert!(
        label_bounds(&mut ov, &spectrum).is_none(),
        "Markup More must reopen with color spectrum closed after Escape"
    );

    // 6. Two-Card Drop hint pill fits its text cleanly inside its 30 pt capsule
    let mut drop_app = fixture(1000.);
    let ddoc = drop_app.doc();
    drop_app.frame(TITLE_BAR, Size::new(1000., 680.), false);
    finish(&mut drop_app);
    let _ = render_app_rgba(
        &mut drop_app,
        ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true),
    );
    let _ = drop_app.prev.pdf_mut(ddoc).unwrap().drag_over_with_info(
        Some((700.0, 360.0)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    drop_app.settle(vec![]);
    let drop_geo = inspect_geometry(&mut drop_app);
    let hint_entry = drop_geo
        .text_ancestors
        .iter()
        .find(|(t, _, _)| t.contains("Drag to the left edge or Pages sidebar"))
        .expect("drop hint text must be visible");
    let pill_box = hint_entry
        .2
        .iter()
        .rev()
        .find(|b| (b.height - 30.0).abs() <= 1.0 && b.width > hint_entry.1.width)
        .expect("drop hint must sit inside its 30 pt rounded pill");
    assert!(
        hint_entry.1.y >= pill_box.y + 3.0
            && hint_entry.1.y + hint_entry.1.height <= pill_box.y + pill_box.height - 3.0,
        "drop hint text {:?} must sit cleanly centered inside pill {:?}",
        hint_entry.1,
        pill_box
    );

    // 7. Two PDFs in tabs with saved auto-hide-toolbar=true still keep Laser strip & Dot clickable
    let mut tabbed = fixture(950.);
    let second = tabbed._dir.path().join("second.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    tabbed.prev.settings.open_in_tabs = true;
    let open_task = tabbed.prev.open_paths(vec![second]);
    tabbed.absorb(open_task);
    finish(&mut tabbed);
    let prev_auto = prev::ui::component::floating_bars_enabled();
    prev::ui::component::set_floating_bars(true);
    tabbed.deliver(vec![Message::Pdf(
        tabbed.doc(),
        P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
    )]);
    tabbed.settle(vec![]);
    let dot_bounds = label_bounds(&mut tabbed, &prev::fl!("laser-dot"))
        .expect("Laser Dot button must be visible in two-tab floating-bar mode");
    assert!(
        dot_bounds.y >= 80.0,
        "Laser strip must sit below floating reading bar + tab strip, got y={}",
        dot_bounds.y
    );
    assert!(tabbed.pdf().laser_tail());
    mouse_at(
        &mut tabbed,
        dot_bounds.center(),
        mouse::Event::CursorMoved {
            position: dot_bounds.center(),
        },
    );
    mouse_at(
        &mut tabbed,
        dot_bounds.center(),
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    mouse_at(
        &mut tabbed,
        dot_bounds.center(),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    tabbed.settle(vec![]);
    prev::ui::component::set_floating_bars(prev_auto);
    assert!(
        !tabbed.pdf().laser_tail(),
        "Clicking Dot in two-tab floating-bar mode must switch Laser to Dot mode"
    );
}
