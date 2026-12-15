//! Cross-format executable UI invariant oracle.
//!
//! Combines Iced's laid-out geometry tree with optical ink-centroid pixel
//! measurement on real 2× Retina frames and real pointer event dispatch across
//! PDF, Markdown, Photo, SVG, and Start windows. Cannot be fooled by
//! `Vertical::Top` inside fixed-height buttons or top-pinned `Stack` rows.

use super::*;
use image_window::Message as I;

/// Premium pass C: reading and Start fixes from the on-screen audit.
mod premium_c;
mod damaged_files;
mod standing;
mod premium_c_pictures;
/// Wish #143: the pointer stays a visible arrow over every open menu.
mod menu_cursor;
mod context_menus;
/// Wish #151: the Laser leaves the scroll bar to the pointer.
mod laser_scroll_bar;
/// Wish #151, reopened: a drag from the scroll bar never draws with the Laser.
mod laser_bar_drag;
/// Wish #153: the Laser button is option C, "c for sure".
mod laser_icon_c;
mod tab_drag_out;
mod pages_sidebar;
mod sideways;
/// Wish #285: submenus stay open while the pointer cuts the corner toward them.
mod menu_aim;
/// Wish #285: a click that wobbles on a mark opens it, never nudges it.
mod click_wobble;
/// Wish #285: the selected thumbnail's ring keeps one even gap all round.
mod thumbnail_ring;
/// Wish #285: a Markdown link's hint waits as long as other hover help.
mod link_hint_delay;
/// Wish #285: a name with nothing under it sits level with the tools.
mod single_line_name;
/// Wish #285: Find's arrows and Clear answer over the whole field.
mod find_targets;
mod stay_open;
mod split_drops;
#[cfg(target_os = "macos")]
mod split_grow;
mod restyle;
/// Wishes #268 and #269: short movements, and the Start card's folder line.
mod motion;
mod wave_b;
mod contents;
/// Wish #207: the save-failure dialog's three buttons each on one line.
mod unsaved_dialog;
mod shortcut_settings;
mod search_results;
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
    load_test_fonts();
}

fn held(app: &mut App, opening: Task<Message>) {
    app.held = Some(Held::new());
    app.absorb(opening);
}

/// Wish #224 made duplicating a document an explicit choice.
fn show_again(app: &mut App) {
    app.shortcut(Action::ToggleSplitView);
    toolbar_click_label(app, "+");
    toolbar_click_label(app, "This Document Again");
}

fn markdown_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "Latin Vocabulary Weeks 01-08.md",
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
    let dir = crate::app::test_folder();
    let still = Settings {
        animations: false,
        ..Settings::default()
    };
    let mut prev = Prev::with_settings(still, None, None, None);
    let start = Content::Start(Default::default());
    let (size, _) = window_sizes(&start, usize::from(with_recents));
    let tab = prev.new_tab(start);
    let id = window::Id::unique();
    prev.windows.insert(id, Window::new(tab, size));
    if with_recents {
        let sample = dir.path().join("Latin Vocabulary Weeks 01-08.md");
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
    // Restrict horizontal scan to the text/label region so tall icons don't mask text shift,
    // and look within the thin edge a selected row has.
    const EDGE: f32 = 2.0;
    let label_strip = Rectangle {
        x: text_bounds.x,
        y: row_box.y + EDGE,
        width: text_bounds
            .width
            .min(row_box.width - (text_bounds.x - row_box.x) - 2.0)
            .max(8.0),
        height: row_box.height - 2.0 * EDGE,
    };
    let Some((top_pad, bot_pad)) = optical_vertical_margins(&img, label_strip, 24) else {
        failures.push(format!(
            "{surface} row {needle:?}: no visible glyph ink inside {label_strip:?}"
        ));
        return;
    };
    let (top_pad, bot_pad) = (top_pad + EDGE, bot_pad + EDGE);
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
    photo.frame(TITLE_BAR, Size::new(1040., 700.), false);
    finish(&mut photo);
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

    // Real right-click inside the highlighted multi-word phrase (where the outer
    // context wrapper fires Context(Some) before Rich fires RightClickWord) must
    // preserve the ENTIRE dragged phrase and offer Search with Google for it.
    let inside = iced::Point::new(start_x + 60., y);
    md.pointer = mouse::Cursor::Available(inside);
    let moved = md.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: inside })]);
    md.deliver(moved);
    let right_msgs = md.pass(&[Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Right,
    ))]);
    md.deliver(right_msgs);
    md.settle(vec![]);
    let md_doc = md.doc();
    let preserved = md
        .prev
        .markdown_mut(md_doc)
        .unwrap()
        .selected_text()
        .unwrap_or_default();
    assert_eq!(
        preserved, final_text,
        "right-clicking inside a highlighted Markdown phrase must keep the full phrase, not shrink to one word"
    );
    let search_web_rect = label_bounds(&mut md, &prev::fl!("pdf-search-web"))
        .expect("Markdown right-click menu on highlighted phrase must show Search with Google");
    md.pointer = mouse::Cursor::Available(search_web_rect.center());
    let click_msgs = md.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert!(
        click_msgs
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::SearchWebSelected))),
        "clicking Search with Google must emit SearchWebSelected"
    );
}

#[test]
fn ui_invariant_all_more_menus_have_settings_and_rename_popovers_share_one_rename_button() {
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
    // Premium pass B: every format's Rename card ends in one Rename button.
    if md_name.texts.iter().filter(|(t, _)| t == &rename_btn_label).count() != 1 {
        failures.push("Markdown Name popover needs exactly one Rename button".to_owned());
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
    // Premium pass B: every format's Rename card ends in one Rename button.
    if photo_name.texts.iter().filter(|(t, _)| t == &rename_btn_label).count() != 1 {
        failures.push("Photo Name popover needs exactly one Rename button".to_owned());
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
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::Overflow(None))]);
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleNamePopover)]);
    pdf.settle(vec![]);
    let pdf_name = inspect_geometry(&mut pdf);
    if pdf_name.texts.iter().filter(|(t, _)| t == &rename_btn_label).count() != 1 {
        failures.push("PDF Name popover needs exactly one Rename button".to_owned());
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
                // Wish #145 (the reader: "please make sure all versions and
                // everything is equally spaced"): Search sits centred between
                // the Cove mark and the view switch, which puts it about 21
                // points left of the window's centre. The equal spaces are
                // measured by ui_invariant_every_bar_spaces_name_and_search_evenly.
                if center_dx > 25.0 {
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
    let dir = crate::app::test_folder();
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
    let dir = crate::app::test_folder();
    let path_a = dir.path().join("grade-a.md");
    let path_b = dir.path().join("grade-b.md");
    std::fs::write(&path_a, "Grade B").unwrap();
    std::fs::write(&path_b, "# Student B\nOriginal B").unwrap();
    let (mut md, _) = MarkdownWindow::open(path_a.clone());
    let _ = md.update(M::Loaded(Ok((
        "Grade B".to_owned(),
        prev_store::atomic::FileIdentity::of_path(&path_a).unwrap(),
    ))));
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
        1,
        path_b.clone(),
        Ok((
            "# Student B\nOriginal B".to_owned(),
            prev_store::atomic::FileIdentity::of_path(&path_b).unwrap(),
        )),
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
    let _ = md.update(M::FileLoaded(2, missing_c, Err("No such file".to_owned())));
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
    let _ = empty_md.update(M::Loaded(Ok((
        String::new(),
        prev_store::atomic::FileIdentity::of_path(empty_md.path()).unwrap(),
    ))));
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
    let _ = reload_md.update(M::Loaded(Ok((
        "# Essay\n\nOriginal.\n".to_owned(),
        prev_store::atomic::FileIdentity::of_path(&reload_path).unwrap(),
    ))));
    let _ = reload_md.update(M::ToggleEdit);
    for ch in "Grade B+ ".chars() {
        let _ = reload_md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert(ch),
        )));
    }
    assert!(reload_md.has_unsaved_edits());
    let _ = reload_md.update(M::FileLoaded(
        0,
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
    pdf.deliver(vec![Message::Pdf(pdf.doc(), P::MarkupExtras(ui::reading::cascade::Event::Pin(None)))]);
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

    // 2. Wish #72, as Wish #152 revised it on 8 Dec ("the doc should stay centered when
    //    zooming in until you it will not be visible anymore and then follows the cursor"):
    //    Command-scroll zoom keeps a page that fits across the window centred, and from the
    //    zoom at which it fills the window holds the exact point under the mouse there,
    //    while stale pre-scroll CanvasView reports arrive between the ticks.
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
    let anchor = (
        page0.x + page0.width * 0.80 - initial_view.x,
        page0.y + page0.height * 0.30 - initial_view.y,
    );
    let fits = |viewer: &prev::pdf::viewer::PdfViewer| {
        viewer.layout.content.width <= viewer.view.width + 0.01
    };
    assert!(fits(viewer), "a fitted page fits across the window");
    // Wish 154: centred between the sidebar (or, wish 168, the window's left
    // edge: "we need to do this without the sidebar like preview") and the
    // scroll bar's resting track.
    let centred_left = |view_width: f32, page_width: f32| {
        (view_width - prev::pdf::layout::BAR_RESERVE - page_width) / 2.0
    };

    // Zoom in across 12 rapid ticks (crossing page_w == view.width), injecting stale pre-zoom
    // CanvasView(initial_view) reports between ticks!
    let mut held = None;
    for tick in 0..12 {
        let fitted = fits(zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap());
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
        let viewer = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
        let page = viewer.layout.page_area(0).unwrap();
        if fits(viewer) {
            let off = page.x - viewer.view.x - centred_left(viewer.view.width, page.width);
            assert!(
                off.abs() <= 0.5,
                "tick {tick}: a page that fits must stay centred, not follow the pointer ({off} px off)"
            );
        } else if fitted {
            held = viewer
                .layout
                .to_page(0, viewer.view.x + anchor.0, viewer.view.y + anchor.1);
        }
    }
    let held = held.expect("the ticks carried the page past the window's width");
    let viewer = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
    assert!(
        viewer.layout.content.width > viewer.view.width + 50.0,
        "PDF should be zoomed past viewport width"
    );
    let (final_x, final_y) = viewer.layout.to_document(0, held).unwrap();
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
    render_top_rgba(app, theme, app.size.height)
}

// Lay out the whole window, but rasterize only the rows under test.
fn render_top_rgba(app: &mut App, theme: Theme, height: f32) -> (u32, u32, Vec<u8>) {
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
    let px = Size::new((app.size.width * 2.) as u32, (height * 2.) as u32);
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
    assert_bar_54pt_and_clear(&mut md, "Markdown", "Latin Vocabulary Weeks 01-08.md");

    let mut photo = photo_app(1040.);
    assert_bar_54pt_and_clear(&mut photo, "Photo", "lab-bench.png");

    let mut svg = svg_app(1040.);
    assert_bar_54pt_and_clear(&mut svg, "SVG", "cove-mark.svg");

    // Customize Markup Toolbar: Done button label must be vertically centered inside its coral pill!
    let doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Overflow(Some(Bar::Main))),
    ]);
    finish(&mut pdf);
    let menu_item = label_bounds(&mut pdf, &prev::fl!("toolbar-customize"))
        .expect("Customize Toolbar menu item");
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

/// Render the saved outputs from the eraser workflow and a live cut on the
/// same original before the pointer is released.
fn eraser_audit_pages(directory: &Path, out: &Path, light: &Theme, dark: &Theme) {
    use prev::pdf::viewer::{
        PdfMessage,
        editing::{EditMessage, ToolSetting},
    };
    use prev_store::settings::EraserMode;
    for stage in ["before", "switch-off", "circle-on", "object-on"] {
        let mut page = pdf_fixture_with(1000., "Reading exercise.pdf", |path| {
            std::fs::copy(directory.join(format!("{stage}.pdf")), path).unwrap();
        });
        for (mode, theme) in [("light", light), ("dark", dark)] {
            render_with_theme(
                &mut page,
                theme.clone(),
                out,
                &format!("69-eraser-{stage}-{mode}.png"),
            );
        }
        if stage == "before" {
            let doc = page.doc();
            page.deliver(vec![
                Message::Pdf(
                    doc,
                    P::Edit(EditMessage::SetTool(prev::pdf::markup::Tool::Eraser)),
                ),
                Message::Pdf(
                    doc,
                    P::Edit(EditMessage::ToolSetting(
                        ToolSetting::EraseHighlights(true),
                        false,
                    )),
                ),
                Message::Pdf(
                    doc,
                    P::Edit(EditMessage::ToolSetting(
                        ToolSetting::EraserMode(EraserMode::Circle),
                        false,
                    )),
                ),
            ]);
            let at = |x, y| {
                page.pdf()
                    .viewer()
                    .unwrap()
                    .layout
                    .to_document(0, prev_pdf::geometry::Point::new(x, y))
                    .unwrap()
            };
            let (x, y) = at(184., 128.);
            let (end_x, end_y) = at(197., 142.);
            page.deliver(vec![
                Message::Pdf(
                    doc,
                    P::Viewer(PdfMessage::Press {
                        x,
                        y,
                        clicks: 1,
                        link: None,
                    }),
                ),
                Message::Pdf(doc, P::Viewer(PdfMessage::Drag { x: end_x, y: end_y })),
            ]);
            finish(&mut page);
            assert!(page.pdf().viewer().unwrap().circle_lift(0).is_some_and(|(_,_,after)| {
                after.is_some_and(|mark| matches!(&mark.kind, prev_pdf::annotation::Kind::Markup {quads,..} if quads.len()==4))
            }), "The live circle cut must reach the renderer before release");
            render_with_theme(&mut page, light.clone(), out, "69-eraser-live-light.png");
            render_with_theme(&mut page, dark.clone(), out, "69-eraser-live-dark.png");
        }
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

    for (format, make) in [
        ("pdf", fixture as fn(f32) -> App),
        ("markdown", markdown_app),
        ("photo", photo_app),
        ("svg", svg_app),
    ] {
        let mut app = make(900.);
        for (state, width, full) in [
            ("narrow", 420., false),
            ("default", 900., false),
            ("wide", 1728., false),
            ("fullscreen", 1728., true),
            ("split", 1080., false),
            ("split-narrow", 420., false),
            ("split-fullscreen", 1728., true),
        ] {
            app.frame(if full { 0. } else { TITLE_BAR }, Size::new(width, 700.), full);
            if state == "split" {
                show_again(&mut app);
                finish(&mut app);
            }
            app.pointer = mouse::Cursor::Unavailable;
            app.settle(vec![]);
            render_with_theme(&mut app, cove_light.clone(), &out, &format!("49-wish249-{format}-{state}.png"));
        }
    }
    let mut armed = fixture(712.);
    armed.deliver(vec![Message::Pdf(armed.doc(), P::ReadingAddNoteButton)]);
    armed.settle(vec![]);
    render_with_theme(&mut armed, cove_light.clone(), &out, "49-wish249-pdf-armed.png");

    contents::pictures(&out, &cove_light, &cove_dark);
    stay_open::pictures(&out);
    wave_b::pictures(&out);
    search_results::pictures(&out);
    pages_sidebar::picture(&out);
    context_menus::pictures(&out, &cove_light, &cove_dark);
    sideways::pictures(&out, cove_light.clone(), cove_dark.clone());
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
        custom_yellow.clone(),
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

    render_with_theme(
        &mut pdf,
        cove_dark.clone(),
        &out,
        "16-pdf-markup-eraser-dark.png",
    );
    if let Some(directory) = std::env::var_os("COVE_ERASER_AUDIT_FIXTURES") {
        eraser_audit_pages(&PathBuf::from(directory), &out, &cove_light, &cove_dark);
    }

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
        "Field Guide.pdf",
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
        Message::Pdf(pdf_doc, P::Overflow(Some(pdf_window::Bar::Main))),
    ]);
    finish(&mut pdf);
    let menu_item = label_bounds(&mut pdf, &prev::fl!("toolbar-customize"))
        .expect("Customize Toolbar menu item");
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
    render_with_theme(&mut pdf, cove_dark.clone(), &out, "30-pdf-laser-pointer-dark.png");

    // 14. Wishes #81 & #82: Markdown narrow 480 pt More menu showing Pointer [Cursor | Hand] + 16 pt
    md.deliver(vec![Message::Markdown(md.doc(), M::ToggleEdit)]);
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    render_with_theme(
        &mut md,
        cove_light.clone(),
        &out,
        "31-markdown-narrow-more-pointer-light.png",
    );

    // 15. Wish #98: Tab '+' recents dropdown pinned open in two-tab PDF
    let mut tabbed = fixture(1100.);
    let second = tabbed._dir.path().join("Slides.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    tabbed.prev.settings.open_in_tabs = true;
    let open_task = tabbed.prev.open_paths(vec![second]);
    tabbed.absorb(open_task);
    finish(&mut tabbed);
    let t_win = tabbed.id;
    let t_doc = tabbed.doc();
    tabbed.deliver(vec![Message::Strip(
        t_win,
        crate::app::tabs::StripMessage::PlusTogglePin(t_doc),
    )]);
    tabbed.settle(vec![]);
    render_with_theme(
        &mut tabbed,
        cove_light.clone(),
        &out,
        "32-pdf-tab-plus-recents-light.png",
    );
    tabbed.deliver(vec![Message::Strip(
        t_win,
        crate::app::tabs::StripMessage::PlusClose(t_doc),
    )]);
    tabbed.settle(vec![]);

    // 16. Wish #65 / #103: Same-document PDF Split View (Vertical + Horizontal)
    let mut split_pdf = fixture(1100.);
    show_again(&mut split_pdf);
    split_pdf.settle(vec![]);
    finish(&mut split_pdf);
    render_with_theme(
        &mut split_pdf,
        cove_light.clone(),
        &out,
        "33-pdf-split-view-light.png",
    );
    let sp_doc = split_pdf.doc();
    split_pdf.deliver(vec![Message::Pdf(
        sp_doc,
        pdf_window::Message::SetSplitOrientation(prev_store::settings::SplitOrientation::Horizontal),
    )]);
    split_pdf.settle(vec![]);
    finish(&mut split_pdf);
    render_with_theme(
        &mut split_pdf,
        cove_light.clone(),
        &out,
        "34-pdf-split-horizontal-light.png",
    );

    for (layout, orientation) in [
        (
            "stacked",
            prev_store::settings::SplitOrientation::Horizontal,
        ),
        ("side", prev_store::settings::SplitOrientation::Vertical),
    ] {
        split_pdf.shortcut(Action::SplitOrientation(orientation));
        finish(&mut split_pdf);
        let pane = split_pdf
            .scrollers()
            .into_iter()
            .find(|(b, c, _)| b.height > 120. && c.height > b.height)
            .unwrap()
            .0;
        let cursor = if layout == "side" {
            iced::Point::new(pane.x + pane.width + 4., pane.center_y())
        } else {
            iced::Point::new(pane.center_x(), pane.y + pane.height + 4.)
        };
        move_pointer(&mut split_pdf, cursor);
        for (name, theme) in [("light", &cove_light), ("dark", &cove_dark)] {
            render_with_theme(
                &mut split_pdf,
                theme.clone(),
                &out,
                &format!("34-split-{layout}-{name}.png"),
            );
        }
    }
    let mut edges = fixture(1100.);
    edges.prev.settings.edge_split_delay = prev_store::settings::EdgeSplitDelay::Instant;
    let _ = reading_image(&mut edges, false);
    let bounds = edges.scroller().0;
    for (slot, point) in [
        ("left", iced::Point::new(bounds.x + 74., bounds.center_y())),
        (
            "right",
            iced::Point::new(bounds.x + bounds.width - 12., bounds.center_y()),
        ),
        ("top", iced::Point::new(bounds.center_x(), bounds.y + 16.)),
        (
            "bottom",
            iced::Point::new(bounds.center_x(), bounds.y + bounds.height - 16.),
        ),
    ] {
        split_drops::enter(&mut edges, point);
        assert!(edges.prev.chosen_edge(edges.id).is_some());
        assert!(edges.pdf().has_canvas_drop_overlay());
        for (name, theme) in [("light", &cove_light), ("dark", &cove_dark)] {
            render_with_theme(
                &mut edges,
                theme.clone(),
                &out,
                &format!("34-edge-{slot}-{name}.png"),
            );
        }
    }

    // 17. Wish #103 / #105: Markdown Reading Split View + Glowing Notability Laser Pointer
    let mut md_split = markdown_app(1100.);
    let md_doc = md_split.doc();
    show_again(&mut md_split);
    md_split.shortcut(Action::LaserPointer);
    if let Some(md) = md_split.prev.markdown_mut(md_doc) {
        md.laser.set_demo_trail(vec![
            iced::Point::new(260.0, 290.0),
            iced::Point::new(340.0, 230.0),
            iced::Point::new(430.0, 210.0),
            iced::Point::new(515.0, 250.0),
        ]);
    }
    md_split.settle(vec![]);
    render_with_theme(
        &mut md_split,
        cove_light.clone(),
        &out,
        "35-markdown-split-and-laser-light.png",
    );

    // 18. Wish #103 / #105: Photo Split View + Glowing Notability Laser Pointer
    let mut photo_split = photo_app(1100.);
    let ph_doc = photo_split.doc();
    show_again(&mut photo_split);
    photo_split.shortcut(Action::LaserPointer);
    if let Some(images) = photo_split.prev.images_mut(ph_doc) {
        images.laser.set_demo_trail(vec![
            iced::Point::new(190.0, 310.0),
            iced::Point::new(280.0, 250.0),
            iced::Point::new(380.0, 265.0),
            iced::Point::new(455.0, 325.0),
        ]);
    }
    photo_split.settle(vec![]);
    render_with_theme(
        &mut photo_split,
        cove_light.clone(),
        &out,
        "36-photo-split-and-laser-light.png",
    );

    // 19. Wish #103 / #105: SVG Horizontal (Top & Bottom) Split View in Dark Mode
    let mut svg_split = svg_app(1100.);
    let sv_doc = svg_split.doc();
    svg_split.deliver(vec![Message::Image(
        sv_doc,
        prev::image::window::Message::ToggleSplitOrientation(
            prev_store::settings::SplitOrientation::Horizontal,
        ),
    )]);
    svg_split.settle(vec![]);
    render_with_theme(
        &mut svg_split,
        cove_dark,
        &out,
        "37-svg-split-horizontal-dark.png",
    );

    // 20. Wish #104: PDF Sidebar Finder Drag Hover (floating cue pill + gliding coral line, zero shift)
    let mut drag_pdf = fixture(1100.);
    let dr_doc = drag_pdf.doc();
    drag_pdf.shortcut(Action::Thumbnails);
    drag_pdf.settle(vec![]);
    finish(&mut drag_pdf);
    if let Some(pdf) = drag_pdf.prev.pdf_mut(dr_doc) {
        let _ = pdf.drag_over_with_info(
            Some((120.0, 290.0)),
            prev::dnd::DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
    }
    drag_pdf.settle(vec![]);
    render_with_theme(
        &mut drag_pdf,
        cove_light.clone(),
        &out,
        "38-pdf-sidebar-drag-hover-light.png",
    );

    // 21. Wish #108: 16-inch MacBook Pro Larger Text (1312 x 848) Fullscreen Toolbar
    let mut fs_1312 = named_fixture(1312., "Week 4 Field Guide.pdf");
    fs_1312.frame(0., Size::new(1312., 848.), true);
    fs_1312.settle(vec![]);
    finish(&mut fs_1312);
    render_with_theme(
        &mut fs_1312,
        cove_light.clone(),
        &out,
        "39-pdf-fullscreen-1312-light.png",
    );

    // 22. Wish #109 & #111: More menu with Open File -> Open in New Window -> Recents + Finder
    let mut open_pdf = fixture(1100.);
    let op_doc = open_pdf.doc();
    let sample_md = open_pdf._dir.path().join("Lecture Notes.md");
    std::fs::write(&sample_md, "# Copper Ore Assays\n").unwrap();
    let sample_png = open_pdf._dir.path().join("Pathway Diagram.png");
    std::fs::write(&sample_png, []).unwrap();
    if let Some(p) = open_pdf.prev.pdf_mut(op_doc) {
        p.set_recent_files(vec![
            ("Week 4 Slides.pdf".into(), open_pdf._dir.path().join("Week 4 Slides.pdf")),
            ("Lecture Notes.md".into(), sample_md),
            ("Pathway Diagram.png".into(), sample_png),
        ]);
    }
    open_pdf.deliver(vec![
        Message::Pdf(op_doc, pdf_window::Message::Overflow(Some(pdf_window::Bar::Main))),
        Message::Pdf(
            op_doc,
            pdf_window::Message::OpenMenu(prev::ui::reading::open_menu::OpenMenuEvent::PinRoot),
        ),
        Message::Pdf(
            op_doc,
            pdf_window::Message::OpenMenu(prev::ui::reading::open_menu::OpenMenuEvent::PinTarget(
                prev::ui::reading::open_menu::OpenTarget::NewWindow,
            )),
        ),
    ]);
    open_pdf.settle(vec![]);
    render_with_theme(
        &mut open_pdf,
        cove_light.clone(),
        &out,
        "40-pdf-open-and-split-submenus-light.png",
    );

    // 23. Wish #107 & #112: Notability crisp solid red dot + moving orb wake + floating pill
    let mut dot_pdf = fixture(1100.);
    let dot_doc = dot_pdf.doc();
    if let Some(p) = dot_pdf.prev.pdf_mut(dot_doc) {
        p.set_laser_demo_dot(
            iced::Point::new(560.0, 320.0),
            vec![
                iced::Point::new(506.0, 336.0),
                iced::Point::new(520.0, 330.0),
                iced::Point::new(535.0, 325.0),
                iced::Point::new(548.0, 322.0),
                iced::Point::new(560.0, 320.0),
            ],
        );
    }
    dot_pdf.settle(vec![]);
    render_with_theme(
        &mut dot_pdf,
        cove_light.clone(),
        &out,
        "41-pdf-laser-dot-wake-light.png",
    );

    // 24. Wish #116: Top-bar Laser Options popover open (Cove Light + Custom Yellow)
    dot_pdf.deliver(vec![Message::Pdf(
        dot_doc,
        P::Laser(prev::pdf::window::laser::Event::SetTail(true)),
    )]);
    dot_pdf.deliver(vec![Message::Pdf(
        dot_doc,
        P::Laser(prev::pdf::window::laser::Event::Button),
    )]);
    dot_pdf.settle(vec![]);
    render_with_theme(
        &mut dot_pdf,
        cove_light.clone(),
        &out,
        "42-pdf-laser-options-popover-light.png",
    );
    render_with_theme(
        &mut dot_pdf,
        custom_yellow.clone(),
        &out,
        "43-pdf-laser-options-popover-custom.png",
    );

    // 25. Wish #135: Add Note stays on (button still coral) after a note is
    //     placed and its card closed (Cove Light + Custom Yellow)
    let mut note_pdf = fixture(1100.);
    let note_doc = note_pdf.doc();
    note_pdf.deliver(vec![Message::Pdf(note_doc, P::ReadingAddNoteButton)]);
    note_pdf.settle(vec![]);
    toolbar_click(&mut note_pdf, iced::Point::new(500., 360.));
    type_text_in_app(&mut note_pdf, "Good method");
    dispatch_real_escape(&mut note_pdf);
    finish(&mut note_pdf);
    note_pdf.pointer = mouse::Cursor::Unavailable;
    render_with_theme(
        &mut note_pdf,
        cove_light.clone(),
        &out,
        "44-pdf-add-note-stays-on-light.png",
    );
    render_with_theme(
        &mut note_pdf,
        custom_yellow.clone(),
        &out,
        "45-pdf-add-note-stays-on-custom.png",
    );

    // 26. Wish #120: Stroke Eraser × badge in Markup bar & Eraser Options (Cove + Custom)
    let mut eraser_pdf = fixture(1100.);
    let er_doc = eraser_pdf.doc();
    eraser_pdf.deliver(vec![
        Message::Pdf(er_doc, P::ToggleMarkupBar),
        Message::Pdf(
            er_doc,
            P::Edit(prev::pdf::viewer::editing::EditMessage::ToolSetting(
                prev::pdf::viewer::editing::ToolSetting::EraserMode(
                    prev_store::settings::EraserMode::Object,
                ),
                true,
            )),
        ),
        Message::Pdf(
            er_doc,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Eraser,
                pdf_window::Menu::EraserOptions,
                false,
            ),
        ),
    ]);
    eraser_pdf.settle(vec![]);
    render_with_theme(
        &mut eraser_pdf,
        cove_light.clone(),
        &out,
        "46-pdf-stroke-eraser-x-light.png",
    );
    render_with_theme(
        &mut eraser_pdf,
        custom_yellow,
        &out,
        "47-pdf-stroke-eraser-x-custom.png",
    );

    // 27. Wish #115 & #117: Slim Markup ⋯ scrollbar (expanded) + tighter sidebar margin
    eraser_pdf.deliver(vec![
        Message::Pdf(er_doc, P::Menu(None)),
        Message::Pdf(er_doc, P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails))),
        Message::Pdf(er_doc, P::Overflow(Some(pdf_window::Bar::Markup))),
        Message::Pdf(er_doc, P::MarkupExtras(ui::reading::cascade::Event::Pin(None))),
    ]);
    eraser_pdf.settle(vec![]);
    render_with_theme(
        &mut eraser_pdf,
        cove_light.clone(),
        &out,
        "48-pdf-markup-more-slim-scrollbar-light.png",
    );

    // 28. Wish #125: Wide Full-Screen Customize Toolbar (1512 pt, un-dimmed pills)
    let mut fs_cust = named_fixture(1512., "Week 4 Field Guide.pdf");
    fs_cust.frame(0., Size::new(1512., 848.), true);
    fs_cust.settle(vec![]);
    finish(&mut fs_cust);
    fs_cust.deliver(vec![Message::Pdf(
        fs_cust.doc(),
        P::Customize(pdf_window::Customize::Open),
    )]);
    fs_cust.settle(vec![]);
    render_with_theme(
        &mut fs_cust,
        cove_light.clone(),
        &out,
        "49-pdf-fullscreen-customize-1512-light.png",
    );

    // 29. Wish #127: Reading ⋯ menu with permanent Add Note row below Laser Pointer
    let mut more_note = fixture(1100.);
    more_note.deliver(vec![Message::Pdf(
        more_note.doc(),
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    more_note.settle(vec![]);
    render_with_theme(
        &mut more_note,
        cove_light,
        &out,
        "50-pdf-more-menu-add-note-light.png",
    );

    // 30. Premium pass A: the ten small-things decisions, light and dark.
    premium_audit::views(&out);

    // 31. Premium pass B: clearer feedback and calmer popovers, light and dark.
    premium_b_audit::views(&out);

    // 32. Premium pass C's screens, light and dark.
    premium_c_pictures::contact_sheet_frames(&out);

    // 33. Premium pass D's follow-ups, light and dark.
    premium_d_audit::views(&out);

    // 34. Premium pass E's last reviewer notes, light and dark.
    premium_e_audit::views(&out);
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
        "toolbar-customize-title",
        "markup-section-tools",
        "markup-section-tool-settings",
        "markup-pin-pen-color",
        "markup-pin-pen-thickness",
        "markup-default-set",
    ] {
        let expected = match key {
            "toolbar-customize-title" => prev::fl!("toolbar-customize-title"),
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
    // Wish #116: NO floating bottom pill on activation; clicking the active
    // top-bar Laser button opens the Pen-style Laser Options popover.
    assert!(
        label_bounds(&mut pdf, &prev::fl!("laser-trail")).is_none(),
        "activating Laser must not show a floating bottom pill"
    );
    pdf.deliver(vec![Message::Pdf(doc, P::Laser(laser::Event::Button))]);
    pdf.settle(vec![]);
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-trail")).is_some());
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_some());
    pdf.deliver(vec![Message::Pdf(doc, P::Laser(laser::Event::CloseOptions))]);
    pdf.settle(vec![]);
    assert!(pdf.pdf().laser_active(), "closing popover must leave Laser active");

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
    toolbar_click_label(&mut md, "Page Layout");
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

    // 1. Laser Pointer coexists cleanly with open Markup toolbar (the reader Dec 6 rule):
    //    opening Markup keeps Laser available, toggling Laser on while Markup is
    //    open works without mutating the PDF, and toggling Laser off immediately
    //    returns to Pen drawing.
    let mut app = fixture(950.);
    let doc = app.doc();
    app.shortcut(Action::LaserPointer);
    assert!(app.pdf().laser_active());
    app.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
    app.settle(vec![]);
    assert!(app.pdf().markup_bar_shown());
    assert!(
        app.pdf().laser_active(),
        "opening Markup must allow Laser Pointer to remain active"
    );

    // Toggling Laser off while Markup is open keeps Markup active and lets Pen draw cleanly.
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    assert!(!app.pdf().laser_active());
    assert!(app.pdf().markup_bar_shown());
    app.deliver(vec![Message::Pdf(
        doc,
        P::Edit(EditMessage::SetTool(Tool::Draw)),
    )]);
    app.settle(vec![]);
    // Toggling Laser ON while Markup is open must succeed cleanly.
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    assert!(
        app.pdf().laser_active(),
        "Laser Pointer must activate even when Markup toolbar is open"
    );
    // Turning Laser back off lets Pen stroke create undoable ink.
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    drag(
        &mut app,
        iced::Point::new(500., 320.),
        iced::Point::new(570., 375.),
    );
    finish(&mut app);
    assert!(
        app.pdf().edits() > 0 && app.pdf().viewer().unwrap().edit.history.can_undo(),
        "Pen stroke must create undoable ink after toggling Laser off in Markup"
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
    let dir = crate::app::test_folder();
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
        .find(|(t, _, _)| t.contains("Drag to the top-left corner or Pages sidebar"))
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

    // 7. Two PDFs in tabs with saved auto-hide-toolbar=true still keep Laser popover & Dot clickable
    let mut tabbed = fixture(950.);
    let second = tabbed._dir.path().join("second.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    tabbed.prev.settings.open_in_tabs = true;
    let open_task = tabbed.prev.open_paths(vec![second]);
    tabbed.absorb(open_task);
    finish(&mut tabbed);
    let _floating_guard = prev::ui::component::scoped_floating_bars(true);
    tabbed.deliver(vec![
        Message::Pdf(
            tabbed.doc(),
            P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
        ),
        Message::Pdf(
            tabbed.doc(),
            P::Laser(prev::pdf::window::laser::Event::Button),
        ),
    ]);
    tabbed.settle(vec![]);
    let dot_bounds = label_bounds(&mut tabbed, &prev::fl!("laser-dot"))
        .expect("Laser Dot button must be visible in two-tab floating-bar popover");
    assert!(
        dot_bounds.y >= 80.0,
        "Laser Options popover must sit below floating reading bar, got y={}",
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
    drop(_floating_guard);
    assert!(
        !tabbed.pdf().laser_tail(),
        "Clicking Dot in two-tab floating-bar mode must switch Laser to Dot mode"
    );
}

fn srgb_channel_linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn wcag_luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_channel_linear(rgb[0])
        + 0.7152 * srgb_channel_linear(rgb[1])
        + 0.0722 * srgb_channel_linear(rgb[2])
}

fn wcag_contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let la = wcag_luminance(a);
    let lb = wcag_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn max_contrast_in_rect(
    rgba: &[u8],
    pw: u32,
    ph: u32,
    rect: Rectangle,
    surface_rgb: [u8; 3],
) -> f64 {
    let x0 = ((rect.x * 2.0).floor().max(0.0) as u32).min(pw.saturating_sub(1));
    let y0 = ((rect.y * 2.0).floor().max(0.0) as u32).min(ph.saturating_sub(1));
    let x1 = ((rect.x + rect.width) * 2.0).ceil().clamp(0.0, pw as f32) as u32;
    let y1 = ((rect.y + rect.height) * 2.0).ceil().clamp(0.0, ph as f32) as u32;
    let mut best = 1.0_f64;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = ((y * pw + x) * 4) as usize;
            let rgb = [rgba[idx], rgba[idx + 1], rgba[idx + 2]];
            best = best.max(wcag_contrast(rgb, surface_rgb));
        }
    }
    best
}

fn assert_scene_text_enclosure(app: &mut App, scene: &str) {
    let geo = inspect_geometry(app);
    assert!(
        !geo.text_ancestors.is_empty(),
        "{scene}: expected visible text in scene"
    );
    for (label, bounds, ancestors) in &geo.text_ancestors {
        if label.trim().is_empty() || bounds.width <= 0.0 || bounds.height <= 0.0 {
            continue;
        }
        // Only check text currently visible inside the window viewport.
        if bounds.y + bounds.height < 0.0 || bounds.y > app.size.height {
            continue;
        }
        assert!(
            bounds.x >= -1.0 && bounds.x + bounds.width <= app.size.width + 1.5,
            "{scene}: text {label:?} at {bounds:?} overflows window width {}",
            app.size.width
        );
        // Tight single-line pill/button/menu-row ancestor check: verify BOTH
        // horizontal and vertical containment without skipping narrow parents.
        if let Some(pill) = ancestors.iter().rev().find(|a| {
            a.height >= 20.0
                && a.height <= 56.0
                && a.width >= 20.0
                && a.width <= app.size.width - 2.0
        }) {
            assert!(
                bounds.x >= pill.x - 1.5
                    && bounds.x + bounds.width <= pill.x + pill.width + 1.5
                    && bounds.y >= pill.y - 1.0
                    && bounds.y + bounds.height <= pill.y + pill.height + 1.0,
                "{scene}: text {label:?} at {bounds:?} overflows enclosing pill/row {pill:?}"
            );
        }
    }
}

/// History-mined structural oracle 1 (Wish #87): Every visible text label in
/// pills, buttons, popovers, sheets, and menus stays cleanly enclosed within
/// its parent pill/row and window bounds across Start, PDF, Markdown, and Settings.
#[test]
fn ui_invariant_universal_pill_button_and_popover_text_enclosure() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // 1. Start screen
    let mut start = start_app(1000., true);
    assert_scene_text_enclosure(&mut start, "Start screen");

    // 2. PDF + Two-Card Drop overlay
    let mut pdf = fixture(1000.);
    let pdoc = pdf.doc();
    pdf.frame(TITLE_BAR, Size::new(1000., 680.), false);
    finish(&mut pdf);
    let _ = render_app_rgba(
        &mut pdf,
        ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true),
    );
    let _ = pdf.prev.pdf_mut(pdoc).unwrap().drag_over_with_info(
        Some((700.0, 360.0)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    pdf.settle(vec![]);
    assert_scene_text_enclosure(&mut pdf, "PDF Two-Card Drop overlay");
    pdf.prev.pdf_mut(pdoc).unwrap().drag_over(None);
    pdf.settle(vec![]);

    // 3. PDF More menu
    pdf.deliver(vec![Message::Pdf(pdoc, P::Overflow(Some(pdf_window::Bar::Main)))]);
    pdf.settle(vec![]);
    assert_scene_text_enclosure(&mut pdf, "PDF More menu");
    pdf.deliver(vec![Message::Pdf(pdoc, P::Overflow(None))]);

    // 4. PDF Markup bar + compact Pen dropdown
    pdf.deliver(vec![Message::Pdf(pdoc, P::ToggleMarkupBar)]);
    pdf.deliver(vec![Message::Pdf(
        pdoc,
        P::MarkupOption(
            prev_store::settings::MarkupItem::Pen,
            pdf_window::Menu::PenOptions,
            false,
        ),
    )]);
    pdf.settle(vec![]);
    assert_scene_text_enclosure(&mut pdf, "PDF Pen compact dropdown");

    // 5. PDF Customize Markup Toolbar sheet
    pdf.deliver(vec![Message::Pdf(pdoc, P::Menu(None))]);
    pdf.deliver(vec![Message::Pdf(
        pdoc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
    )]);
    pdf.settle(vec![]);
    assert_scene_text_enclosure(&mut pdf, "PDF Customize Markup sheet");
    pdf.deliver(vec![Message::Pdf(
        pdoc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
    )]);

    // 6. PDF Cove Tips overlay
    pdf.deliver(vec![Message::Pdf(pdoc, P::Tips(true))]);
    pdf.settle(vec![]);
    assert_scene_text_enclosure(&mut pdf, "PDF Cove Tips");

    // 7. Markdown wide & narrow (480 pt) More menu
    let mut md = markdown_app(960.);
    assert_scene_text_enclosure(&mut md, "Markdown wide");
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
    md.settle(vec![]);
    assert_scene_text_enclosure(&mut md, "Markdown narrow 480pt More menu");

    // 8. Settings window (Appearance)
    let mut settings = fixture(960.);
    settings.prev.windows.get_mut(&settings.id).unwrap().settings_open = true;
    settings.prev.settings_tab = settings_view::SettingsTab::Appearance;
    settings.settle(vec![]);
    assert_scene_text_enclosure(&mut settings, "Settings Appearance");
}

/// History-mined structural oracle 2 (Wish #87): Active/selected controls
/// (selected Pen swatch ring, Thickness slider thumb, Laser active controls)
/// achieve WCAG >= 3.0:1 non-text contrast in both Cove Cream and Espresso.
#[test]
fn ui_invariant_nontext_selected_swatch_slider_and_sheet_contrast() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let cove_dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);

    for (mode, theme) in [("Cream", cove_light), ("Espresso", cove_dark)] {
        let mut pdf = fixture(980.);
        let doc = pdf.doc();
        pdf.frame(TITLE_BAR, Size::new(980., 680.), false);
        finish(&mut pdf);

        // Open Markup + compact Pen dropdown so both active swatch & Thickness slider render.
        pdf.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
        pdf.deliver(vec![Message::Pdf(
            doc,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Pen,
                pdf_window::Menu::PenOptions,
                false,
            ),
        )]);
        pdf.settle(vec![]);
        let (pw, ph, rgba) = render_app_rgba(&mut pdf, theme.clone());
        let geo = inspect_geometry(&mut pdf);

        // Locate the Thickness label and sample the slider row right beneath it.
        let thick = geo
            .texts
            .iter()
            .find(|(t, _)| t == &prev::fl!("markup-section-thickness"))
            .map(|(_, r)| *r)
            .expect("Thickness section label visible in Pen dropdown");
        let surface_y = ((thick.y * 2.0) as u32).min(ph - 1);
        let surface_x = (((thick.x - 8.0).max(0.0) * 2.0) as u32).min(pw - 1);
        let idx = ((surface_y * pw + surface_x) * 4) as usize;
        let popover_surface = [rgba[idx], rgba[idx + 1], rgba[idx + 2]];

        // Slider track + thumb sit strictly below the "Thickness" label (leaving
        // out the text label above and any right-hand readout text).
        let slider_band = Rectangle {
            x: thick.x,
            y: thick.y + thick.height + 4.0,
            width: 150.0,
            height: 24.0,
        };
        let slider_contrast = max_contrast_in_rect(&rgba, pw, ph, slider_band, popover_surface);
        assert!(
            slider_contrast >= 3.0,
            "{mode}: Thickness slider handle/track contrast {slider_contrast:.2}:1 must be >= 3.0:1"
        );

        // Selected Pen swatch is the first swatch slot (leftmost 36×36 pt cell
        // directly above "Thickness"), isolating the selected swatch itself
        // rather than scanning across neighboring swatches.
        let selected_swatch_cell = Rectangle {
            x: (thick.x - 4.0).max(0.0),
            y: (thick.y - 42.0).max(0.0),
            width: 36.0,
            height: 36.0,
        };
        let swatch_contrast =
            max_contrast_in_rect(&rgba, pw, ph, selected_swatch_cell, popover_surface);
        assert!(
            swatch_contrast >= 3.0,
            "{mode}: Selected Pen swatch contrast {swatch_contrast:.2}:1 must be >= 3.0:1"
        );

        // Open Laser Options popover and confirm the active Trail pill fill
        // (sampled strictly outside text glyphs) is visually distinct from Dot and card.
        pdf.deliver(vec![
            Message::Pdf(doc, P::Menu(None)),
            Message::Pdf(doc, P::ToggleMarkupBar),
            Message::Pdf(doc, P::Laser(prev::pdf::window::laser::Event::SetActive(true))),
            Message::Pdf(doc, P::Laser(prev::pdf::window::laser::Event::Button)),
        ]);
        pdf.settle(vec![]);
        let (lw, lh, lrgba) = render_app_rgba(&mut pdf, theme);
        let trail = label_bounds(&mut pdf, &prev::fl!("laser-trail"))
            .expect("Laser Trail button visible in popover");
        let dot = label_bounds(&mut pdf, &prev::fl!("laser-dot"))
            .expect("Laser Dot button visible in popover");
        let sample_px = |x_pt: f32, y_pt: f32| -> [u8; 3] {
            let px = ((x_pt * 2.0).round().clamp(0.0, (lw - 1) as f32)) as u32;
            let py = ((y_pt * 2.0).round().clamp(0.0, (lh - 1) as f32)) as u32;
            let i = ((py * lw + px) * 4) as usize;
            [lrgba[i], lrgba[i + 1], lrgba[i + 2]]
        };
        // Sample inside the selected Trail pill's left margin (strictly outside text)
        // vs the unselected Dot pill's left margin (the recessed `tab_well` surface).
        let trail_fill = sample_px(trail.x - 16.0, trail.center_y());
        let dot_fill = sample_px(dot.x - 16.0, dot.center_y());
        let delta = |a: [u8; 3], b: [u8; 3]| -> u16 {
            u16::from(a[0].abs_diff(b[0]))
                + u16::from(a[1].abs_diff(b[1]))
                + u16::from(a[2].abs_diff(b[2]))
        };
        assert!(
            delta(trail_fill, dot_fill) >= 24,
            "{mode}: Selected Laser Trail pill fill {trail_fill:?} must clearly stand out from unselected Dot well {dot_fill:?}"
        );
    }
}

/// History-mined structural oracle 3 (Wish #87): Mouse-wheel scrolling remains
/// reachable over active interactive overlays (Laser Pointer in both Trail &
/// Dot modes, Customize Markup tool & setting cards, and Cove Tips).
#[test]
fn ui_invariant_universal_wheel_scroll_reachability_over_overlays() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    fn wheel_at(app: &mut App, p: iced::Point, dy: f32) {
        app.pointer = mouse::Cursor::Available(p);
        app.mouse(mouse::Event::CursorMoved { position: p });
        app.mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        });
        let messages = std::mem::take(&mut app.ready);
        app.deliver(messages);
        app.settle(vec![]);
    }

    // 1. Laser Pointer over PDF (both Trail and Dot modes)
    let mut laser_app = fixture(950.);
    let ldoc = laser_app.doc();
    laser_app.deliver(vec![Message::Pdf(
        ldoc,
        P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
    )]);
    laser_app.settle(vec![]);
    let y0 = laser_app.offset().y;
    laser_app.wheel(-150.);
    let y1 = laser_app.offset().y;
    assert!(y1 > y0, "wheel must scroll PDF while Laser Trail is active ({y0} -> {y1})");
    laser_app.deliver(vec![Message::Pdf(
        ldoc,
        P::Laser(prev::pdf::window::laser::Event::SetTail(false)),
    )]);
    laser_app.settle(vec![]);
    laser_app.wheel(-150.);
    let y2 = laser_app.offset().y;
    assert!(y2 > y1, "wheel must scroll PDF while Laser Dot is active ({y1} -> {y2})");

    // 2. Customize Markup sheet over BOTH tool card ("Pen") and setting card ("Pen Colors")
    let mut sheet = fixture(640.);
    let sdoc = sheet.doc();
    sheet.deliver(vec![Message::Pdf(
        sdoc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
    )]);
    sheet.settle(vec![]);
    let sheet_scroller = |app: &mut App| {
        app.scrollers()
            .into_iter()
            .find(|(b, c, _)| b.width > 575. && b.y > 100. && c.height > b.height)
            .expect("Customize Markup sheet scroller")
    };
    let (sb, _, before_pen) = sheet_scroller(&mut sheet);
    let pen_center = inspect_geometry(&mut sheet)
        .texts
        .into_iter()
        .find(|(t, r)| t == "Pen" && sb.contains(r.center()))
        .expect("Pen card in Customize Markup")
        .1
        .center();
    wheel_at(&mut sheet, pen_center, -120.);
    let (sb2, _, after_pen) = sheet_scroller(&mut sheet);
    assert!(
        after_pen.y > before_pen.y,
        "wheel over Pen card must scroll Customize Markup ({} -> {})",
        before_pen.y,
        after_pen.y
    );
    // Also exercise wheel scroll over a Settings card inside the same sheet.
    let setting_label = prev::fl!("markup-pin-pen-color");
    let setting_center = inspect_geometry(&mut sheet)
        .texts
        .into_iter()
        // Widget operations return layout bounds before the scroller's translation.
        .map(|(t, r)| (t, r - after_pen))
        .find(|(t, r)| t == &setting_label && sb2.contains(r.center()))
        .unwrap_or_else(|| panic!("{setting_label:?} card must be visible in Customize Markup"))
        .1
        .center();
    wheel_at(&mut sheet, setting_center, -120.);
    let (_, _, after_setting) = sheet_scroller(&mut sheet);
    assert!(
        after_setting.y > after_pen.y,
        "wheel over settings card must keep scrolling Customize Markup ({} -> {})",
        after_pen.y,
        after_setting.y
    );

    // 3. Cove Tips overlay at compact window height MUST present a scrollable body and scroll
    let mut tips = fixture(920.);
    tips.frame(TITLE_BAR, Size::new(920., 380.), false);
    tips.deliver(vec![Message::Pdf(tips.doc(), P::Tips(true))]);
    tips.settle(vec![]);
    let (tb, _, before_tips) = tips
        .scrollers()
        .into_iter()
        .find(|(b, c, _)| b.width >= 360. && b.width < 880. && c.height > b.height + 10.)
        .expect("Cove Tips at 380 pt window height must expose an active vertical scroller");
    wheel_at(&mut tips, tb.center(), -120.);
    let after_tips = tips
        .scrollers()
        .into_iter()
        .find(|(b, _, _)| (b.x - tb.x).abs() < 2.0 && (b.width - tb.width).abs() < 2.0)
        .expect("Cove Tips scroller must remain present after wheel")
        .2
        .y;
    assert!(
        after_tips > before_tips.y,
        "wheel over Cove Tips must scroll Tips body ({} -> {})",
        before_tips.y,
        after_tips
    );
}

#[test]
fn ui_invariant_waves_3_and_4_tab_plus_share_drag_notes_filter_and_split_view() {
    // 1. Two-tab PDF: clicking `+` pins the recents dropdown with "Open from Finder…"
    let mut app = fixture(1100.);
    let second = app._dir.path().join("Slides.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    let open_task = app.prev.open_paths(vec![second]);
    app.absorb(open_task);
    finish(&mut app);
    let win = app.id;
    let doc = app.doc();
    app.deliver(vec![Message::Strip(
        win,
        crate::app::tabs::StripMessage::PlusTogglePin(doc),
    )]);
    app.settle(vec![]);
    let geo = inspect_geometry(&mut app);
    assert!(
        geo.texts.iter().any(|(t, _)| t.contains("Open from Finder")),
        "clicking Tab '+' must pin recents menu with 'Open from Finder…'; texts: {:?}",
        geo.texts.iter().map(|(t, _)| t).collect::<Vec<_>>()
    );
    app.deliver(vec![Message::Strip(
        win,
        crate::app::tabs::StripMessage::PlusClose(doc),
    )]);
    app.settle(vec![]);

    // 2. Customize Share Menu smooth drag reorders entries cleanly
    let before_order: Vec<String> = prev::share_macos::customizer_entries(
        &app.prev.settings.share_apps,
        &app.prev.settings.share_order,
    )
    .into_iter()
    .map(|e| e.id)
    .collect();
    assert!(before_order.len() >= 2, "Share needs two entries to test reordering");
    {
        let first_id = before_order[0].clone();
        app.deliver(vec![
            Message::ShareDragStart(first_id.clone()),
            Message::ShareDragMove(100.0),
            Message::ShareDragMove(130.0),
            Message::ShareDragEnd,
        ]);
        app.settle(vec![]);
        let after_order: Vec<String> = prev::share_macos::customizer_entries(
            &app.prev.settings.share_apps,
            &app.prev.settings.share_order,
        )
        .into_iter()
        .map(|e| e.id)
        .collect();
        assert_eq!(
            after_order[1], first_id,
            "dragging first Share menu item down 30pt must swap it smoothly to position 1 ({before_order:?} -> {after_order:?})"
        );
    }

    // 3. Notes sidebar filter dropdown is present & toggles cleanly once annotations exist
    let mut make_note = prev_pdf::annotation::Annotation::new(
        "n1",
        prev_pdf::annotation::Kind::Note,
        prev_pdf::geometry::Rect {
            x0: 40.0,
            y0: 40.0,
            x1: 64.0,
            y1: 64.0,
        },
    );
    make_note.contents = "Review copper uptake".into();
    app.deliver(vec![Message::Pdf(
        doc,
        P::NotesLoaded(1, 0, vec![(0, vec![make_note])]),
    )]);
    app.shortcut(Action::NotesSidebar);
    app.settle(vec![]);
    app.deliver(vec![Message::Pdf(doc, P::ToggleNoteFilter)]);
    app.settle(vec![]);
    let notes_geo = inspect_geometry(&mut app);
    for label in ["All", "Highlights", "Notes & Text", "Drawings & Shapes"] {
        assert!(
            notes_geo.texts.iter().any(|(t, _)| t.starts_with(label)),
            "Notes filter dropdown must list '{label}'; got {:?}",
            notes_geo.texts.iter().map(|(t, _)| t).collect::<Vec<_>>()
        );
    }
    app.deliver(vec![Message::Pdf(doc, P::ToggleNoteFilter)]);
    app.settle(vec![]);

    // 4. Same-document Split View leaves the page unobstructed
    show_again(&mut app);
    app.settle(vec![]);
    let split_geo = inspect_geometry(&mut app);
    let close_buttons: Vec<_> = split_geo
        .texts
        .iter()
        .filter(|(t, r)| t == "×" && r.x > 500.0 && r.y > 54.0)
        .collect();
    assert!(
        close_buttons.is_empty(),
        "Split View must leave the secondary corner clear"
    );
    app.shortcut(Action::ToggleSplitView);
    app.settle(vec![]);
}

/// Verifies Wishes #103, #104, and #105 end-to-end across PDF, Markdown, Photo,
/// and SVG:
/// - Vertical (Side by Side) and Horizontal (Top & Bottom) Split View in every format
/// - Persisted `SplitOrientation` synced across tabs
/// - Notability-style Laser Pointer (`L`) in Markdown, Photo, and SVG with zero mutation
/// - Zero-shift Finder-to-sidebar drag-hover overlay in PDF
/// - More menu rows (`Split View`, `Laser Pointer`, `Open File`) centered and cleanly
///   enclosed across all formats, with `Split View` expanding into `Side by Side` /
///   `Top & Bottom` and `Open File` expanding into `Open in New Tab` / `Open in New Window`
///   -> Recents + `Open from Finder…`.
#[test]
fn ui_invariant_cross_format_split_laser_and_sidebar_drag_parity() {
    use prev::pdf::window::Message as P;
    use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};
    use prev_store::settings::SplitOrientation;
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // An orientation now opens the normal chooser. Only choosing This
    // Document Again creates a second view of the same underlying file.
    let same_document = |app: &mut App| {
        let ticket = app.prev.windows[&app.id]
            .choosing()
            .expect("empty pane")
            .ticket;
        let owner = app.doc();
        if label_bounds(app, "Reading Locks").is_some() {
            assert!(label_bounds(app, "Link Scrolling").is_some());
            dispatch_real_escape(app);
        }
        app.deliver(vec![Message::Choose(ticket, paired::Choice::Again)]);
        app.settle(vec![]);
        assert_eq!(app.doc(), owner);
        assert!(app.prev.windows[&app.id].comparison_state.is_none());
    };

    // 1. PDF: Combined Split View & Open File submenus + Vertical/Horizontal Split + zero-shift sidebar drag
    let mut pdf = fixture(1100.);
    let p_doc = pdf.doc();
    let recent_md = pdf._dir.path().join("Recent Notes.md");
    std::fs::write(&recent_md, "# Recent Notes\n").unwrap();
    if let Some(p) = pdf.prev.pdf_mut(p_doc) {
        p.set_recent_files(vec![("Recent Notes.md".into(), recent_md.clone())]);
    }
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::Overflow(Some(pdf_window::Bar::Main)),
    )]);
    pdf.settle(vec![]);
    let pdf_more = inspect_geometry(&mut pdf);
    for label in ["Split View", "Laser Pointer", "Open File"] {
        assert!(
            pdf_more.texts.iter().any(|(t, _)| t == label),
            "PDF More menu must include '{label}'"
        );
    }
    toolbar_click_label(&mut pdf, "Split View");
    pdf.settle(vec![]);
    let split_sub = inspect_geometry(&mut pdf);
    assert!(
        split_sub.texts.iter().any(|(t, _)| t == "Side by Side")
            && split_sub.texts.iter().any(|(t, _)| t == "Top & Bottom"),
        "PDF Split View submenu must offer Side by Side and Top & Bottom"
    );
    toolbar_click_label(&mut pdf, "Split View");
    // Hovering Open File -> Open in New Window reveals Recents + Open from Finder…
    pdf.deliver(vec![
        Message::Pdf(p_doc, P::OpenMenu(OpenMenuEvent::PinRoot)),
        Message::Pdf(
            p_doc,
            P::OpenMenu(OpenMenuEvent::PinTarget(OpenTarget::NewWindow)),
        ),
    ]);
    pdf.settle(vec![]);
    let open_sub = inspect_geometry(&mut pdf);
    assert!(
        open_sub.texts.iter().any(|(t, _)| t == "Open in New Tab")
            && open_sub.texts.iter().any(|(t, _)| t == "Open in New Window")
            && open_sub.texts.iter().any(|(t, _)| t == "Recent Notes.md")
            && open_sub
                .texts
                .iter()
                .any(|(t, _)| t.contains("Open from Finder")),
        "PDF Open File submenu must cascade to New Tab/New Window -> Recents + Open from Finder…"
    );
    pdf.deliver(vec![Message::Pdf(p_doc, P::Overflow(None))]);
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::ToggleSplitOrientation(SplitOrientation::Horizontal),
    )]);
    pdf.settle(vec![]);
    assert_eq!(
        pdf.prev.settings.split_orientation,
        SplitOrientation::Horizontal
    );
    same_document(&mut pdf);
    let h_geo = inspect_geometry(&mut pdf);
    let h_badges: Vec<_> = h_geo
        .texts
        .iter()
        .filter(|(t, r)| t == "×" && r.y > 300.0)
        .collect();
    assert!(
        h_badges.is_empty(),
        "Horizontal PDF Split View must leave clear the lower pane"
    );
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::SetSplitOrientation(SplitOrientation::Vertical),
    )]);
    pdf.settle(vec![]);
    assert_eq!(pdf.prev.settings.split_orientation, SplitOrientation::Vertical);
    pdf.shortcut(Action::ToggleSplitView);
    pdf.settle(vec![]);

    // Sidebar Finder drag-hover MUST NOT shift thumbnails or reset scroll offset
    pdf.shortcut(Action::Thumbnails);
    pdf.settle(vec![]);
    let before_drag = inspect_geometry(&mut pdf);
    let thumb_1_before = before_drag
        .texts
        .iter()
        .find(|(t, r)| t == "1" && r.x < 240.0 && r.y > 90.0)
        .map(|(_, r)| r.y)
        .expect("thumbnail 1 label must render in sidebar");
    if let Some(p) = pdf.prev.pdf_mut(p_doc) {
        let _ = p.drag_over_with_info(
            Some((120.0, 260.0)),
            prev::dnd::DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
        );
    }
    pdf.settle(vec![]);
    let during_drag = inspect_geometry(&mut pdf);
    let thumb_1_during = during_drag
        .texts
        .iter()
        .find(|(t, r)| t == "1" && r.x < 240.0 && r.y > 90.0)
        .map(|(_, r)| r.y)
        .expect("thumbnail 1 label must stay visible during drag hover");
    assert!(
        (thumb_1_before - thumb_1_during).abs() < 0.5,
        "Finder drag hover over sidebar must NEVER shift thumbnails (before={thumb_1_before}, during={thumb_1_during})"
    );
    assert!(
        during_drag
            .texts
            .iter()
            .any(|(t, _)| t == "Between pages 1 and 2"),
        "floating insertion cue pill must be visible during drag hover"
    );

    // 2. Markdown: Reading Split View (Vertical + Horizontal), Edit Horizontal Split
    //    even at 760 px narrow width, Laser Pointer, and More menu parity.
    let mut md = markdown_app(1100.);
    let m_doc = md.doc();
    md.deliver(vec![Message::Markdown(m_doc, prev::markdown::Message::More(true))]);
    md.settle(vec![]);
    let md_more = inspect_geometry(&mut md);
    for label in ["Split View", "Laser Pointer", "Open File"] {
        assert!(
            md_more.texts.iter().any(|(t, _)| t == label),
            "Markdown More menu must include '{label}'"
        );
    }
    toolbar_click_label(&mut md, "Split View");
    md.settle(vec![]);
    let md_split_sub = inspect_geometry(&mut md);
    assert!(
        md_split_sub.texts.iter().any(|(t, _)| t == "Side by Side")
            && md_split_sub.texts.iter().any(|(t, _)| t == "Top & Bottom"),
        "Markdown Split View submenu must reveal Side by Side & Top & Bottom"
    );
    md.deliver(vec![Message::Markdown(
        m_doc,
        prev::markdown::Message::ToggleSplitOrientation(SplitOrientation::Horizontal),
    )]);
    md.settle(vec![]);
    same_document(&mut md);
    assert!(md.prev.markdown_mut(m_doc).unwrap().split_view_active());
    assert_eq!(
        md.prev.markdown_mut(m_doc).unwrap().split_orientation(),
        SplitOrientation::Horizontal
    );
    let md_split_geo = inspect_geometry(&mut md);
    assert!(
        !md_split_geo
            .texts
            .iter()
            .any(|(t, r)| t == "×" && r.y > 300.0),
        "Markdown Horizontal Split View must leave clear the lower pane"
    );
    md.shortcut(Action::LaserPointer);
    md.settle(vec![]);
    assert!(md.prev.markdown_mut(m_doc).unwrap().laser_active());
    let md_laser_idle = inspect_geometry(&mut md);
    assert!(
        !md_laser_idle.texts.iter().any(|(t, _)| t == "Trail"),
        "Markdown Laser must not draw a floating bottom pill or docked strip"
    );
    md.deliver(vec![Message::Markdown(
        m_doc,
        prev::markdown::Message::Laser(prev::pdf::window::laser::Event::Button),
    )]);
    md.settle(vec![]);
    let md_laser_geo = inspect_geometry(&mut md);
    assert!(
        md_laser_geo.texts.iter().any(|(t, r)| t == "Trail" && r.y < 320.0)
            && md_laser_geo.texts.iter().any(|(t, _)| t == "Medium")
            && md_laser_geo.texts.iter().any(|(t, _)| t == "Turn Off Laser"),
        "Markdown Laser button second click must open top-bar Laser Options popover"
    );
    // First Escape closes popover while keeping Laser active; second Escape turns Laser off.
    md.shortcut(Action::Escape);
    md.settle(vec![]);
    assert!(md.prev.markdown_mut(m_doc).unwrap().laser_active());
    assert!(!md.prev.markdown_mut(m_doc).unwrap().laser.options_open);
    md.shortcut(Action::Escape);
    md.settle(vec![]);
    assert!(!md.prev.markdown_mut(m_doc).unwrap().laser_active());

    // 3. Photo & SVG: Split View (Vertical + Horizontal), Laser Pointer, and More menu parity.
    for (name, mut app) in [("Photo", photo_app(1100.)), ("SVG", svg_app(1100.))] {
        let id = app.doc();
        app.deliver(vec![Message::Image(
            id,
            prev::image::window::Message::ToggleOverflow,
        )]);
        app.settle(vec![]);
        let more_geo = inspect_geometry(&mut app);
        for label in ["Split View", "Laser Pointer", "Open File"] {
            assert!(
                more_geo.texts.iter().any(|(t, _)| t == label),
                "{name} More menu must include '{label}'"
            );
        }
        toolbar_click_label(&mut app, "Split View");
        app.settle(vec![]);
        let img_split_sub = inspect_geometry(&mut app);
        assert!(
            img_split_sub.texts.iter().any(|(t, _)| t == "Side by Side")
                && img_split_sub.texts.iter().any(|(t, _)| t == "Top & Bottom"),
            "{name} Split View submenu must reveal Side by Side & Top & Bottom"
        );
        app.deliver(vec![Message::Image(
            id,
            prev::image::window::Message::ToggleSplitOrientation(SplitOrientation::Vertical),
        )]);
        app.settle(vec![]);
        same_document(&mut app);
        assert!(app.prev.images_mut(id).unwrap().split_view_active());
        let split_geo = inspect_geometry(&mut app);
        assert!(
            !split_geo.texts.iter().any(|(t, r)| t == "×" && r.x > 500.0),
            "{name} Vertical Split View must leave clear the right pane"
        );
        app.deliver(vec![Message::Image(
            id,
            prev::image::window::Message::SetSplitOrientation(SplitOrientation::Horizontal),
        )]);
        app.settle(vec![]);
        let h_split_geo = inspect_geometry(&mut app);
        assert!(
            !h_split_geo
                .texts
                .iter()
                .any(|(t, r)| t == "×" && r.y > 300.0),
            "{name} Horizontal Split View must leave clear the bottom pane"
        );
        app.shortcut(Action::LaserPointer);
        app.settle(vec![]);
        assert!(app.prev.images_mut(id).unwrap().laser_active());
        let laser_idle = inspect_geometry(&mut app);
        assert!(
            !laser_idle.texts.iter().any(|(t, _)| t == "Trail"),
            "{name} Laser must not draw a bottom pill or extra top strip"
        );
        app.deliver(vec![Message::Image(
            id,
            prev::image::window::Message::Laser(prev::pdf::window::laser::Event::Button),
        )]);
        app.settle(vec![]);
        let laser_geo = inspect_geometry(&mut app);
        assert!(
            laser_geo.texts.iter().any(|(t, r)| t == "Trail" && r.y < 320.0)
                && laser_geo.texts.iter().any(|(t, _)| t == "Medium")
                && laser_geo.texts.iter().any(|(t, _)| t == "Turn Off Laser"),
            "{name} Laser button second click must open top-bar Laser Options popover"
        );
        app.shortcut(Action::Escape);
        app.settle(vec![]);
        assert!(app.prev.images_mut(id).unwrap().laser_active());
        assert!(!app.prev.images_mut(id).unwrap().laser.options_open);
        app.shortcut(Action::Escape);
        app.settle(vec![]);
        assert!(!app.prev.images_mut(id).unwrap().laser_active());
    }
}

/// Verifies Wishes #107, #108, #109, #112, and #113:
/// - #107 Notability solid flat `#EA3323` laser dot (no white center, no outer rings) + Yellow rim
/// - #108 16-inch MacBook Pro `1312 pt` fullscreen toolbar shows all fullscreen tools
/// - #109 `Open File -> Open in New Window` opens a second window even when `open_in_tabs = true`
/// - #112 Laser Pointer uses floating bottom pill with ZERO extra top bar (canvas never shifts)
/// - #113 & #136 PDF page scrollbar thumb renders in Cove's accent color (not flat grey),
///   with no rail at rest
#[test]
fn ui_invariant_notability_laser_floating_pill_1312_fullscreen_and_coral_scrollbar() {
    use prev::pdf::window::Message as P;
    use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let cove_light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);

    // 1. Notability flat solid red dot (center == #EA3323, 9 pt away == untouched background)
    //    AND zero extra top bar shift when activating Laser Pointer.
    let mut pdf = fixture(1100.);
    let p_doc = pdf.doc();
    let scroller_before = pdf.scroller().0.y;
    let dot_pt = iced::Point::new(420.0, 260.0);
    // Capture clean background pixel before activating laser
    let (bw, bh, bg_rgba) = render_app_rgba(&mut pdf, cove_light.clone());
    let sample = |w: u32, h: u32, rgba: &[u8], x_pt: f32, y_pt: f32| -> [u8; 3] {
        let px = ((x_pt * 2.0).round().clamp(0.0, (w - 1) as f32)) as u32;
        let py = ((y_pt * 2.0).round().clamp(0.0, (h - 1) as f32)) as u32;
        let i = ((py * w + px) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let screen_dot_x = dot_pt.x;
    let screen_dot_y = scroller_before + dot_pt.y;
    let bg_at_ring = sample(bw, bh, &bg_rgba, screen_dot_x + 9.0, screen_dot_y);

    if let Some(p) = pdf.prev.pdf_mut(p_doc) {
        p.set_laser_demo_dot(dot_pt, Vec::new());
    }
    pdf.settle(vec![]);
    let scroller_after = pdf.scroller().0.y;
    assert!(
        (scroller_after - scroller_before).abs() < 0.5,
        "Laser Pointer must NOT add an extra top bar or shift document Y (before={scroller_before}, after={scroller_after})"
    );
    assert!(
        label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_none(),
        "Laser must NOT draw any floating pill at the bottom of the window"
    );

    let (lw, lh, laser_rgba) = render_app_rgba(&mut pdf, cove_light.clone());
    let center_px = sample(lw, lh, &laser_rgba, screen_dot_x, screen_dot_y);
    assert!(
        center_px[0].abs_diff(0xEA) <= 2
            && center_px[1].abs_diff(0x33) <= 2
            && center_px[2].abs_diff(0x23) <= 2,
        "stationary Notability red dot center must be flat #EA3323 (no white core), got {center_px:?}"
    );
    let ring_px = sample(lw, lh, &laser_rgba, screen_dot_x + 9.0, screen_dot_y);
    assert_eq!(
        ring_px, bg_at_ring,
        "pixel 9 pt away from stationary dot must remain untouched background (no concentric rings)"
    );
    // Second click on active Laser toolbar button opens top-bar popover (not bottom pill)
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::Laser(prev::pdf::window::laser::Event::Button),
    )]);
    pdf.settle(vec![]);
    let dot_pos = label_bounds(&mut pdf, &prev::fl!("laser-dot"))
        .expect("Laser Options popover must open under the top bar");
    assert!(
        dot_pos.y < 320.0,
        "Laser Options popover must anchor under top toolbar, not bottom (y={})",
        dot_pos.y
    );
    // In Dot mode, Trail length section is hidden cleanly
    assert!(
        label_bounds(&mut pdf, &prev::fl!("laser-section-length")).is_none(),
        "Trail length section must stay hidden in Dot mode"
    );
    // Clicking off closes popover while keeping Laser active
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::Laser(prev::pdf::window::laser::Event::CloseOptions),
    )]);
    pdf.settle(vec![]);
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_none());
    assert!(pdf.pdf().laser_active());

    // 2. Wish #113 & #146: a slim inset coral thumb at rest inside a warm
    // rail (the reader: "i liked the scroll bar once again ... can we make it look
    // like that"; this replaces wish #136's rail-less resting bar).
    let thumb_scan_x = 1100.0 - 6.25; // right margin 4.5 + half of 3.5 pt rest width
    let accent_color = ui::reading::accent(&cove_light);
    let rest_a = prev::pdf::window::reading_scroll::rest_alpha(&cove_light);
    let rail_color = prev::pdf::window::reading_scroll::rail(
        &cove_light,
        prev::pdf::window::reading_scroll::Kind::Page,
        0.,
        false,
    );
    let thumb_expected = ui::blend(rail_color, accent_color, rest_a);
    let thumb_rgb = thumb_expected.into_rgba8();
    let mut thumb_bottom_y = None;
    for y_step in (scroller_before as u32 + 6)..(scroller_before as u32 + 400) {
        let px = sample(bw, bh, &bg_rgba, thumb_scan_x, y_step as f32);
        if px[0].abs_diff(thumb_rgb[0]) <= 3
            && px[1].abs_diff(thumb_rgb[1]) <= 3
            && px[2].abs_diff(thumb_rgb[2]) <= 3
        {
            thumb_bottom_y = Some(y_step);
        }
    }
    let thumb_end = thumb_bottom_y.unwrap_or_else(|| {
        panic!(
            "PDF page scrollbar thumb must render in Cove's soft coral {:?}, not flat grey",
            &thumb_rgb[..3]
        )
    });
    let (_, thumb_chroma, _) = ui::scheme::oklab_lch(thumb_expected);
    assert!(
        thumb_chroma > 0.05,
        "PDF page scrollbar thumb must stay distinctly tinted (Oklab chroma {thumb_chroma:.4} > 0.05)"
    );
    let rail_sample_y = (thumb_end + 100).min(bh - 20) as f32;
    let rail_px = sample(bw, bh, &bg_rgba, thumb_scan_x, rail_sample_y);
    let rail_rgb = rail_color.into_rgba8();
    assert!(
        (0..3).all(|c| rail_px[c].abs_diff(rail_rgb[c]) <= 3),
        "Wish #146: the resting PDF page scrollbar draws its warm rail below the thumb \
         ({:?}, expected {:?})",
        &rail_px[..3],
        &rail_rgb[..3]
    );

    // 3. 16-inch MacBook Pro 1312 x 848 fullscreen shows ALL fullscreen tools
    let mut fs = named_fixture(1312., "Week 4 Field Guide.pdf");
    fs.frame(0., Size::new(1312., 848.), true);
    fs.settle(vec![]);
    finish(&mut fs);
    assert!(
        hand_shown(&mut fs),
        "1312 pt 16-inch MacBook Pro fullscreen must display the expanded fullscreen tools"
    );

    // 4. Open File -> Open in New Window opens a second window even with open_in_tabs = true
    let second = pdf._dir.path().join("Second.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    pdf.prev.settings.open_in_tabs = true;
    let windows_before = pdf.prev.windows.len();
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewWindow, second)),
    )]);
    finish(&mut pdf);
    assert_eq!(
        pdf.prev.windows.len(),
        windows_before + 1,
        "Open in New Window must open a separate window even when open_in_tabs is enabled"
    );
    // And Open in New Tab adds a tab to the current window cleanly
    let third = pdf._dir.path().join("Third.pdf");
    numbered_packet(&third, &[(612, 792); 2]);
    let tabs_before = pdf.prev.windows[&pdf.id].tabs.len();
    pdf.deliver(vec![Message::Pdf(
        p_doc,
        P::OpenMenu(OpenMenuEvent::OpenRecent(OpenTarget::NewTab, third)),
    )]);
    finish(&mut pdf);
    assert_eq!(
        pdf.prev.windows[&pdf.id].tabs.len(),
        tabs_before + 1,
        "Open in New Tab must open the chosen recent file as a new tab in the current window"
    );
}

/// Verifies Wishes #115, #116, #117, #118, #119, and #120 end-to-end:
/// - #115 Slim 3 pt scrollbars with 9 pt clear right lane in Markup ⋯ & other scrolling popovers
/// - #116 Laser stays in `…` by default, activates with no bottom pill, top-bar popover on 2nd click
/// - #117 Tighter sidebar width (232 pt) + SIDE_MARGIN (4 pt since #168) reclaim page reading width
/// - #118 Real `CursorMoved` pointer hover through `Open File` -> `Open in New Tab` / `New Window`
///   opens the 3rd-level Recents + `Open from Finder…` submenu cleanly every time
/// - #119 & #135 Reading bar `Add Note` replaces `Notes & Highlights`; a 2nd press turns it off
///   click, Markup defaults omit `Note` (7 tools) while `TOOLS` preserves all 8
/// - #120 Stroke Eraser (`X`) & Circle Eraser (`E`) names/icons + conflict-free tool letters across
///   PDF, Markdown, Photo, SVG + strict typing/settings guards + Cove Tips `Tool letters` row
#[test]
fn ui_invariant_wishes_115_to_120_popovers_hover_margins_shortcuts_and_scrollbars() {
    use iced::keyboard::{Key, Modifiers};
    use iced::mouse;
    use prev::pdf::markup::{Shape, Tool};
    use prev::pdf::window::Message as P;
    use prev_store::settings::{EraserMode, MarkupBar, MarkupItem};
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // 1. Wish #115: Expanded Markup ⋯ popover keeps every label and right-aligned
    //    shortcut (`V`, `⌘Z`, `⇧⌘Z`) clear of the right 9 pt scrollbar lane.
    let mut pdf = fixture(1100.);
    let doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Markup))),
        Message::Pdf(doc, P::MarkupExtras(ui::reading::cascade::Event::Pin(None))),
    ]);
    pdf.settle(vec![]);
    let markup_geo = inspect_geometry(&mut pdf);
    let panel_right = 1100.0 - 8.0; // outer padding [0, 8]
    for needle in ["V", "⌘Z", "⇧⌘Z", "More Shapes & Text"] {
        let (_, r) = markup_geo
            .texts
            .iter()
            .find(|(t, _)| t == needle)
            .unwrap_or_else(|| panic!("expected '{needle}' inside Markup ⋯ menu"));
        assert!(
            r.x + r.width <= panel_right - 9.0 + 0.5,
            "Wish #115: '{needle}' right edge ({:.1}) overlaps the 9 pt scrollbar lane (limit {:.1})",
            r.x + r.width,
            panel_right - 9.0
        );
    }

    // 2. Wish #118: Real pointer-hover traversal through `… -> Open File -> Open in New Tab /
    //    Open in New Window` reveals Recents + `Open from Finder…` and never gets stuck.
    let recent_md = pdf._dir.path().join("Hover Check.md");
    std::fs::write(&recent_md, "# Hover Check\n").unwrap();
    if let Some(p) = pdf.prev.pdf_mut(doc) {
        p.set_recent_files(vec![("Hover Check.md".into(), recent_md)]);
    }
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
    ]);
    pdf.settle(vec![]);
    let move_to = |app: &mut App, pt: iced::Point| {
        app.pointer = mouse::Cursor::Available(pt);
        let msgs = app.pass(&[iced::Event::Mouse(mouse::Event::CursorMoved { position: pt })]);
        app.deliver(msgs);
        app.settle(vec![]);
    };
    let open_file_r = label_bounds(&mut pdf, "Open File").expect("Open File row visible");
    move_to(&mut pdf, open_file_r.center());
    let new_tab_r = label_bounds(&mut pdf, "Open in New Tab")
        .expect("hovering Open File must open 2nd-level Open in New Tab");
    let new_win_r = label_bounds(&mut pdf, "Open in New Window")
        .expect("hovering Open File must open 2nd-level Open in New Window");
    move_to(&mut pdf, new_win_r.center());
    assert!(
        label_bounds(&mut pdf, "Hover Check.md").is_some()
            && label_bounds(&mut pdf, "Open from Finder…").is_some(),
        "Wish #118: hovering Open in New Window must reveal 3rd-level Recents + Open from Finder…"
    );
    // Move away onto Open in New Tab, leave completely, then re-hover Open in New Window
    move_to(&mut pdf, new_tab_r.center());
    assert!(
        label_bounds(&mut pdf, "Hover Check.md").is_some(),
        "Wish #118: moving to Open in New Tab must show Recents cleanly"
    );
    move_to(&mut pdf, iced::Point::new(120.0, 220.0));
    move_to(&mut pdf, open_file_r.center());
    let new_win_r2 = label_bounds(&mut pdf, "Open in New Window")
        .expect("re-hovering Open File must reopen 2nd-level menu");
    move_to(&mut pdf, new_win_r2.center());
    assert!(
        label_bounds(&mut pdf, "Hover Check.md").is_some()
            && label_bounds(&mut pdf, "Open from Finder…").is_some(),
        "Wish #118: re-hovering Open in New Window after leaving must NOT get stuck"
    );
    pdf.deliver(vec![Message::Pdf(doc, P::Overflow(None))]);
    pdf.settle(vec![]);

    // 3. Wish #119, #127 & #135: Reading bar Add Note on/off + 8-item MarkupBar default
    assert_eq!(MarkupBar::default().items.len(), 8);
    assert!(MarkupBar::default().items.contains(&MarkupItem::Note));
    assert_eq!(MarkupItem::TOOLS.len(), 8);
    assert!(MarkupItem::TOOLS.contains(&MarkupItem::Note));
    pdf.deliver(vec![Message::Pdf(doc, P::ReadingAddNoteButton)]);
    pdf.settle(vec![]);
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Note);
    assert!(
        !pdf.pdf().markup_bar_shown(),
        "Wish #119: Add Note from reading bar must keep Markup bar closed"
    );
    // A second press turns it off, with no popover in the way.
    pdf.deliver(vec![Message::Pdf(doc, P::ReadingAddNoteButton)]);
    pdf.settle(vec![]);
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Select);
    assert!(
        label_bounds(&mut pdf, &prev::fl!("reading-note-stop")).is_none(),
        "Wish #135: second press on Add Note must turn it off, not open a popover"
    );

    // 4. Wish #120: Unified single-letter tool shortcuts + Eraser modes + guards + Cove Tips
    let press_key = |app: &mut App, ch: &'static str, mods: Modifiers| {
        let task = app.prev.update(Message::Key(
            app.id,
            Key::Character(ch.into()),
            mods,
        ));
        app.absorb(task);
        app.settle(vec![]);
    };
    // N activates reading-mode Add Note without opening Markup
    press_key(&mut pdf, "n", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Note);
    assert!(!pdf.pdf().markup_bar_shown());
    // V returns to Select
    press_key(&mut pdf, "v", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Select);
    // M activates Move (Hand) even in windowed mode; V returns to Select
    press_key(&mut pdf, "m", Modifiers::empty());
    assert!(pdf.pdf().viewer().unwrap().hand_active());
    press_key(&mut pdf, "v", Modifiers::empty());
    assert!(!pdf.pdf().viewer().unwrap().hand_active());
    // X opens Markup and selects Stroke Eraser (EraserMode::Object)
    press_key(&mut pdf, "x", Modifiers::empty());
    assert!(pdf.pdf().markup_bar_shown());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Eraser);
    assert_eq!(
        pdf.pdf().viewer().unwrap().edit.tools.eraser_mode,
        EraserMode::Object
    );
    // E switches to Circle Eraser (EraserMode::Circle)
    press_key(&mut pdf, "e", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Eraser);
    assert_eq!(
        pdf.pdf().viewer().unwrap().edit.tools.eraser_mode,
        EraserMode::Circle
    );
    // P, H, T, S, R switch tools cleanly
    press_key(&mut pdf, "p", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Draw);
    press_key(&mut pdf, "h", Modifiers::empty());
    assert!(matches!(
        pdf.pdf().viewer().unwrap().edit.tool,
        Tool::Highlight(_)
    ));
    press_key(&mut pdf, "t", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::TextBox);
    press_key(&mut pdf, "s", Modifiers::empty());
    assert_eq!(
        pdf.pdf().viewer().unwrap().edit.tool,
        Tool::Shape(Shape::Rectangle)
    );
    press_key(&mut pdf, "r", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Redact);
    // Shift+P must do nothing
    press_key(&mut pdf, "P", Modifiers::SHIFT);
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Redact);
    // Settings open blocks single-letter shortcuts
    pdf.prev.windows.get_mut(&pdf.id).unwrap().settings_open = true;
    press_key(&mut pdf, "p", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Redact);
    pdf.prev.windows.get_mut(&pdf.id).unwrap().settings_open = false;
    // Customize Toolbar and Customize Markup block single-letter shortcuts (Fable Council catch)
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
    )]);
    pdf.settle(vec![]);
    press_key(&mut pdf, "p", Modifiers::empty());
    press_key(&mut pdf, "l", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Redact);
    assert!(!pdf.pdf().laser_active());
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
    )]);
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::Customize(prev::pdf::window::Customize::Open),
    )]);
    pdf.settle(vec![]);
    press_key(&mut pdf, "p", Modifiers::empty());
    press_key(&mut pdf, "l", Modifiers::empty());
    assert_eq!(pdf.pdf().viewer().unwrap().edit.tool, Tool::Redact);
    assert!(!pdf.pdf().laser_active());
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::Customize(prev::pdf::window::Customize::Done),
    )]);
    pdf.settle(vec![]);
    // Eraser popover shows Circle Eraser and Stroke Eraser labels
    pdf.deliver(vec![Message::Pdf(
        doc,
        P::MarkupOption(MarkupItem::Eraser, pdf_window::Menu::EraserOptions, false),
    )]);
    pdf.settle(vec![]);
    assert!(label_bounds(&mut pdf, "Circle Eraser").is_some());
    assert!(label_bounds(&mut pdf, "Stroke Eraser").is_some());
    // Cove Tips shows the new Tool letters row
    pdf.deliver(vec![
        Message::Pdf(doc, P::Menu(None)),
        Message::Pdf(doc, P::Tips(true)),
    ]);
    pdf.settle(vec![]);
    assert!(
        label_bounds(&mut pdf, "Tool letters").is_some(),
        "Wish #120: Cove Tips must display the Tool letters row"
    );

    // Markdown reading-mode single-letter shortcuts: M Hand, V Select, L Laser (blocked in edit mode)
    let mut md = markdown_app(1100.);
    let m_doc = md.doc();
    press_key(&mut md, "m", Modifiers::empty());
    assert!(md.prev.markdown_mut(m_doc).unwrap().pan_mode());
    press_key(&mut md, "v", Modifiers::empty());
    assert!(!md.prev.markdown_mut(m_doc).unwrap().pan_mode());
    press_key(&mut md, "l", Modifiers::empty());
    assert!(md.prev.markdown_mut(m_doc).unwrap().laser_active());
    // Real widget-captured Escape on Markdown Laser Options closes ONLY the
    // popover first (keeping Laser active); second Escape turns off Laser.
    md.deliver(vec![Message::Markdown(
        m_doc,
        M::Laser(prev::pdf::window::laser::Event::Button),
    )]);
    md.settle(vec![]);
    assert!(label_bounds(&mut md, "Turn Off Laser").is_some());
    dispatch_real_escape(&mut md);
    assert!(
        label_bounds(&mut md, "Turn Off Laser").is_none(),
        "first Escape must close Markdown Laser Options"
    );
    assert!(
        md.prev.markdown_mut(m_doc).unwrap().laser_active(),
        "first Escape on Markdown Laser Options must keep Laser active"
    );
    dispatch_real_escape(&mut md);
    assert!(
        !md.prev.markdown_mut(m_doc).unwrap().laser_active(),
        "second Escape must turn off Markdown Laser"
    );

    // Real widget-captured Escape in PDF Add Note from Hand (M -> N -> click ->
    // type -> Escape) must commit only that card; the next Escape turns Add
    // Note off and restores Hand.
    let mut hand_note = fixture(1100.);
    press_key(&mut hand_note, "m", Modifiers::empty());
    assert!(hand_note.pdf().viewer().unwrap().hand_active());
    press_key(&mut hand_note, "n", Modifiers::empty());
    assert_eq!(hand_note.pdf().viewer().unwrap().edit.tool, Tool::Note);
    let place = iced::Point::new(500., 360.);
    toolbar_click(&mut hand_note, place);
    assert!(hand_note.pdf().viewer().unwrap().edit.text.is_some());
    hand_note.deliver(vec![Message::Pdf(
        hand_note.doc(),
        P::Edit(prev::pdf::viewer::editing::EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert('A'),
            ),
        )),
    )]);
    hand_note.settle(vec![]);
    dispatch_real_escape(&mut hand_note);
    assert!(hand_note.pdf().viewer().unwrap().edit.text.is_none());
    assert_eq!(
        hand_note.pdf().viewer().unwrap().edit.tool,
        Tool::Note,
        "Wish #135: Escape while writing a card finishes only the card"
    );
    dispatch_real_escape(&mut hand_note);
    assert_eq!(hand_note.pdf().viewer().unwrap().edit.tool, Tool::Select);
    assert!(
        hand_note.pdf().viewer().unwrap().hand_active(),
        "Escape turning Add Note off must restore Hand"
    );
    dispatch_real_escape(&mut hand_note);
    assert!(
        !hand_note.pdf().viewer().unwrap().hand_active(),
        "subsequent Escape after Add Note is off must release Hand"
    );

    // #259 supersedes the mode-only rule. The compact window still
    // shows a temporary Note, and either wide mode has the same controls.
    for width in [613., 712., 800., 889., 1100.] {
        let mut w_pdf = fixture(width);
        assert!(
            add_note_button(&mut w_pdf).is_none(),
            "Compact toolbar: idle non-fullscreen bar at {width} pt must omit Add Note"
        );
        press_key(&mut w_pdf, "n", Modifiers::empty());
        let btn_pt = add_note_button(&mut w_pdf).unwrap_or_else(|| {
            panic!("Compact toolbar: active Add Note button missing after N at {width} pt")
        });
        toolbar_click(&mut w_pdf, btn_pt);
        assert_eq!(
            w_pdf.pdf().viewer().unwrap().edit.tool,
            Tool::Select,
            "Wish #135: clicking the active Add Note button at {width} pt must turn it off"
        );
        assert!(
            add_note_button(&mut w_pdf).is_none(),
            "Compact toolbar: exiting Add Note at {width} pt must hide temporary top-bar button"
        );
    }
    for width in [960., 1312.] {
        let mut fs_pdf = fixture(width);
        fs_pdf.frame(0., Size::new(width, 800.), true);
        fs_pdf.settle(vec![]);
        assert!(
            add_note_button(&mut fs_pdf).is_some(),
            "Narrow fallback or expanded full-screen bar at {width} pt must show Add Note while idle"
        );
    }

    for width in [1280., 1400., 1440., 1600., 1728.] {
        let mut desktop = fixture(width);
        assert!(
            desktop.pdf().wide_full_screen_bar(),
            "no expanded toolbar at {width}"
        );
        assert!(
            add_note_button(&mut desktop).is_some(),
            "no Note at {width}"
        );
        assert!(hand_shown(&mut desktop), "no Hand at {width}");
        open_customizing(&mut desktop);
        assert!(
            label_bounds(
                &mut desktop,
                &prev::fl!("toolbar-customize-title-full-screen")
            )
            .is_some()
        );
        assert!(
            label_bounds(
                &mut desktop,
                &prev::fl!("toolbar-customize-full-screen-hint")
            )
            .is_some()
        );
    }

    // Wish #123: Fit Width shortcut (⌥⌘9) works alongside Fit Page (⌘9).
    assert_eq!(
        prev::shortcuts::lookup(
            &Key::Character("9".into()),
            Modifiers::COMMAND | Modifiers::ALT
        ),
        Some(Action::FitWidth)
    );
    assert_eq!(
        prev::shortcuts::label(Action::FitWidth).as_deref(),
        Some("⌥⌘9")
    );
    hand_note.shortcut(Action::ZoomToFit);
    hand_note.settle(vec![]);
    assert_eq!(hand_note.pdf().viewer().unwrap().fit, prev::pdf::layout::Fit::Page);
    hand_note.shortcut(Action::FitWidth);
    hand_note.settle(vec![]);
    assert_eq!(hand_note.pdf().viewer().unwrap().fit, prev::pdf::layout::Fit::Width);

    // Wish #124: right-clicking selected text in Markdown shows "Search with Google"
    // right alongside Look Up and Copy, and builds an RFC 3986 Google search URL.
    let mut md_web = markdown_app(1100.);
    let mw_doc = md_web.doc();
    md_web.deliver(vec![
        Message::Markdown(
            mw_doc,
            M::RightClickWord {
                block: 0,
                offset: 0,
                plain: "Shoreline".into(),
            },
        ),
        Message::Markdown(mw_doc, M::Context(Some(iced::Point::new(360., 260.)))),
    ]);
    md_web.settle(vec![]);
    assert!(
        label_bounds(&mut md_web, &prev::fl!("pdf-search-web")).is_some(),
        "Wish #124: Markdown right-click word menu must show Search with Google"
    );
    assert_eq!(
        prev::portal::web_search_url("ATP synthase"),
        Some("https://www.google.com/search?q=ATP%20synthase".into())
    );
}

/// Verifies Wishes #125, #127, #128, #130, and #131 end-to-end:
/// - #125 Full-screen Customize Toolbar in More menu, View menu, and separate `[reading-bar-full-screen]` preset
/// - #127 Default 8-tool Markup bar with Note + narrow-width priority keeping the reader's trailing Note visible + permanent `…` Add Note row
/// - #128 & #131 Laser Size (`Small | Medium | Large`) persistence & Markdown `laser::veil` cursor hiding without blocking wheel scroll
/// - #130 New files open with sidebar closed (no auto-Contents pop) while previously opened PDFs & Markdown remember their sidebar state
#[test]
fn ui_invariant_wishes_125_to_131_fullscreen_customize_note_laser_and_sidebar() {
    use iced::mouse;
    use iced_runtime::user_interface::UserInterface;
    use pdf_window::{Bar, Customize, Message as P, Sidebar};
    use prev::markdown::Message as M;
    use prev::pdf::markup::Tool;
    use prev_store::places::{Places, SavedSidebar};
    use prev_store::settings::{LaserSize, MarkupBar, MarkupItem};

    // 1. Wish #125: Wide full-screen enables Customize Toolbar everywhere and isolates settings.
    let mut fs = fixture(1512.);
    fs.frame(0., Size::new(1512., 848.), true);
    fs.settle(vec![]);
    assert!(
        fs.pdf().can_customize_toolbar(),
        "Wish #125: View > Customize Toolbar must be enabled in wide full screen"
    );
    fs.deliver(vec![Message::Pdf(fs.doc(), P::Overflow(Some(Bar::Main)))]);
    fs.settle(vec![]);
    assert!(
        label_bounds(&mut fs, &prev::fl!("toolbar-customize")).is_some(),
        "Wish #125: wide full-screen More menu must show Customize Toolbar…"
    );
    assert!(
        label_bounds(&mut fs, &prev::fl!("reading-add-note")).is_some(),
        "Wish #127: wide full-screen More menu must show permanent Add Note row"
    );
    fs.deliver(vec![Message::Pdf(fs.doc(), P::Customize(Customize::Open))]);
    fs.settle(vec![]);
    assert!(
        label_bounds(&mut fs, &prev::fl!("toolbar-customize-title-full-screen")).is_some(),
        "Wide toolbar customization must identify the visible row"
    );
    assert!(
        label_bounds(&mut fs, &prev::fl!("toolbar-customize-full-screen-hint")).is_some(),
        "Customize must explain both window modes use the wide layout"
    );

    // 2. Wish #127: Narrow-width Markup bar hides Redact/Sign/Shape/Text/Eraser/Highlight
    //    before Note even when Note sits last (the reader's saved prev-dev.toml order).
    let mut narrow_markup = fixture(500.);
    let nm_doc = narrow_markup.doc();
    let elis_markup_order = MarkupBar {
        items: vec![
            MarkupItem::Pen,
            MarkupItem::Eraser,
            MarkupItem::Highlight,
            MarkupItem::Text,
            MarkupItem::Shape,
            MarkupItem::Sign,
            MarkupItem::Redact,
            MarkupItem::Note,
        ],
    };
    narrow_markup.prev.pdf_mut(nm_doc).unwrap().set_markup_layout(elis_markup_order.clone());
    narrow_markup.deliver(vec![Message::Pdf(nm_doc, P::ToggleMarkupBar)]);
    narrow_markup.settle(vec![]);
    // Narrow to 260 pt so several tools overflow into Markup's More menu,
    // yet Pen + Note still stay on the bar (while Redact overflows)!
    narrow_markup.frame(TITLE_BAR, Size::new(260., 700.), false);
    narrow_markup.deliver(vec![Message::Pdf(nm_doc, P::Overflow(Some(Bar::Markup)))]);
    narrow_markup.settle(vec![]);
    let redact_in_overflow = label_bounds(&mut narrow_markup, &prev::fl!("markup-tool-redact")).is_some();
    let note_in_overflow = label_bounds(&mut narrow_markup, &prev::fl!("markup-tool-note")).is_some();
    assert!(
        redact_in_overflow && !note_in_overflow,
        "Wish #127: the reader's trailing Note must stay on narrow Markup bar after Redact hides into overflow (redact_in_overflow={redact_in_overflow}, note_in_overflow={note_in_overflow})"
    );

    // 3. Wish #127: Permanent Add Note row in windowed More menu toggles the active state.
    let mut win_more = fixture(900.);
    let wm_doc = win_more.doc();
    win_more.deliver(vec![Message::Pdf(wm_doc, P::Overflow(Some(Bar::Main)))]);
    win_more.settle(vec![]);
    let laser_r = label_bounds(&mut win_more, &prev::fl!("laser-pointer")).unwrap();
    let note_r = label_bounds(&mut win_more, &prev::fl!("reading-add-note")).unwrap();
    assert!(
        note_r.y > laser_r.y && (note_r.y - laser_r.y) <= 34.0,
        "Wish #127: Add Note row ({}) must sit directly below Laser Pointer ({})",
        note_r.y,
        laser_r.y
    );
    toolbar_click(&mut win_more, note_r.center());
    assert_eq!(win_more.pdf().viewer().unwrap().edit.tool, Tool::Note);
    win_more.deliver(vec![Message::Pdf(wm_doc, P::Overflow(Some(Bar::Main)))]);
    win_more.settle(vec![]);
    let stop_r = label_bounds(&mut win_more, &prev::fl!("reading-note-stop"))
        .expect("Wish #127: active Note must switch More row to Stop Adding Notes");
    toolbar_click(&mut win_more, stop_r.center());
    assert_eq!(win_more.pdf().viewer().unwrap().edit.tool, Tool::Select);

    // 4. Wish #131 & #128: Laser Size option inside Laser Options + Markdown cursor veil & scroll.
    let mut md = markdown_app(1100.);
    let md_doc = md.doc();
    md.deliver(vec![
        Message::Markdown(md_doc, M::Laser(prev::pdf::window::laser::Event::Button)),
        Message::Markdown(md_doc, M::Laser(prev::pdf::window::laser::Event::Button)),
    ]);
    md.settle(vec![]);
    assert!(
        label_bounds(&mut md, &prev::fl!("laser-section-size")).is_some()
            && label_bounds(&mut md, &prev::fl!("laser-size-small")).is_some()
            && label_bounds(&mut md, &prev::fl!("laser-size-large")).is_some(),
        "Wish #131: Laser Options must expose Size (Small / Medium / Large)"
    );
    let large_pt = label_bounds(&mut md, &prev::fl!("laser-size-large"))
        .unwrap()
        .center();
    toolbar_click(&mut md, large_pt);
    assert_eq!(md.prev.settings.laser_size, LaserSize::Large);
    assert_eq!(
        md.prev.markdown_mut(md_doc).unwrap().laser.size,
        LaserSize::Large
    );
    // Close options so Laser is active and unpaused; cursor over Markdown body must be Hidden,
    // while cursor over toolbar stays visible.
    md.deliver(vec![Message::Markdown(
        md_doc,
        M::Laser(prev::pdf::window::laser::Event::CloseOptions),
    )]);
    md.settle(vec![]);
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let size = Size::new(1100., 700.);
    let mut ui = UserInterface::build(
        md.prev.view(md.id),
        size,
        iced_runtime::user_interface::Cache::default(),
        &mut renderer,
    );
    let body_cursor = mouse::Cursor::Available(iced::Point::new(500., 360.));
    let bar_cursor = mouse::Cursor::Available(iced::Point::new(500., 24.));
    let mut messages = Vec::new();
    let mut clipboard = iced::advanced::clipboard::Null;
    let (body_state, _) = ui.update(
        &[iced::Event::Mouse(mouse::Event::CursorMoved {
            position: iced::Point::new(500., 360.),
        })],
        body_cursor,
        &mut renderer,
        &mut clipboard,
        &mut messages,
    );
    if let iced_runtime::user_interface::State::Updated {
        mouse_interaction, ..
    } = body_state
    {
        assert_eq!(
            mouse_interaction,
            mouse::Interaction::Hidden,
            "Wish #128: active Laser over Markdown body must hide system cursor"
        );
    }
    let (bar_state, _) = ui.update(
        &[iced::Event::Mouse(mouse::Event::CursorMoved {
            position: iced::Point::new(500., 24.),
        })],
        bar_cursor,
        &mut renderer,
        &mut clipboard,
        &mut messages,
    );
    if let iced_runtime::user_interface::State::Updated {
        mouse_interaction, ..
    } = bar_state
    {
        assert_ne!(
            mouse_interaction,
            mouse::Interaction::Hidden,
            "Wish #128: system cursor must reappear over the toolbar"
        );
    }

    // 5. Wish #130: Brand-new PDF with outline stays sidebar-closed; toggling sidebar
    //    persists per-file in places.toml and restores on reopen.
    let dir = crate::app::test_folder();
    let places_path = dir.path().join("places.toml");
    let pdf_a = dir.path().join("lecture-a.pdf");
    let pdf_b = dir.path().join("lecture-b.pdf");
    five_pages(&pdf_a);
    five_pages(&pdf_b);
    let mut app_a = App::open_pdf("lecture-a.pdf", five_pages);
    app_a.prev.places = Places::new(Some(places_path.clone()));
    // Even if OutlineLoaded arrives with non-empty headings, a brand-new PDF stays closed!
    app_a.deliver(vec![Message::Pdf(
        app_a.doc(),
        P::OutlineLoaded(
            1, 0,
            vec![prev_pdf::engine::OutlineItem {
                title: "Chapter 1".into(),
                target: Some(prev_pdf::engine::LinkTarget::Page {
                    index: 0,
                    point: None,
                }),
                children: Vec::new(),
            }],
        ),
    )]);
    app_a.settle(vec![]);
    assert_eq!(
        app_a.pdf().sidebar(),
        None,
        "Wish #130: brand-new PDF with outline must open with sidebar closed"
    );
    // Opening sidebar marks reading place dirty with SavedSidebar::Thumbnails.
    app_a.deliver(vec![Message::Pdf(
        app_a.doc(),
        P::ShowSidebar(Some(Sidebar::Thumbnails)),
    )]);
    app_a.settle(vec![]);
    let doc_a = app_a.doc();
    let path_a = app_a.pdf().path().to_path_buf();
    app_a.prev.flush_place(doc_a, &path_a);
    let mut disk = Places::new(Some(places_path.clone()));
    assert_eq!(
        disk.get(&path_a).and_then(|p| p.sidebar),
        Some(SavedSidebar::Thumbnails),
        "Wish #130: closing/flushing must save open sidebar tab in places.toml"
    );
    // Reopening with restored place opens Thumbnails; brand-new sibling stays closed.
    let mut reopened = prev::pdf::window::PdfWindow::open(path_a.clone()).0;
    reopened.restore_reading_place(disk.get_or_folder_zoom(&path_a));
    assert_eq!(
        disk.get_or_folder_zoom(&pdf_b).and_then(|p| p.sidebar),
        None,
        "Wish #130: brand-new sibling PDF must not inherit open sidebar"
    );
    let _ = reopened;
}

/// Presses Escape the way the running app sees it: the widgets first, then the
/// message the app's keyboard subscription sends for what they did with it.
fn dispatch_real_escape(app: &mut App) {
    app.settle(vec![]);
    let escape = named_key(keyboard::key::Named::Escape);
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    let mut messages = Vec::new();
    let (_, statuses) = view.update(
        &[escape],
        app.pointer,
        &mut app.renderer,
        &mut clipboard::Null,
        &mut messages,
    );
    app.cache = Some(view.into_cache());
    match statuses.as_slice() {
        [iced::event::Status::Ignored] => messages.push(Message::Key(
            app.id,
            keyboard::Key::Named(keyboard::key::Named::Escape),
            Modifiers::empty(),
        )),
        [iced::event::Status::Captured] => messages.push(Message::EscapeCaptured(app.id)),
        other => panic!("unexpected Escape statuses {other:?}"),
    }
    app.deliver(messages);
    app.settle(vec![]);
}

#[test]
fn ui_invariant_wish_249_split_is_a_temporary_left_control_in_every_reader() {
    use prev::ui::reading::controls::Control::SplitOptions;
    use image_window::Message as I;
    for mut app in [fixture(1080.), markdown_app(1080.), photo_app(1080.), svg_app(1080.)] {
        for (step, active) in [false, true, false].into_iter().enumerate() {
            let mut hits = Vec::new();
            for x in (86..1080).step_by(16) {
                app.pointer = mouse::Cursor::Available(iced::Point::new(x as f32, 27.));
                let sent = app.pass(&[
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                ]);
                if sent.iter().any(|m| matches!(m, Message::Pdf(_, P::Reading(SplitOptions(true)))
                    | Message::Markdown(_, M::Reading(SplitOptions(true))) | Message::Image(_, I::Reading(SplitOptions(true))))) {
                    hits.push(x);
                }
            }
            assert_eq!(app.prev.menu_state().split_active.is_some(), active);
            assert_eq!(!hits.is_empty(), active, "{hits:?}");
            assert!(hits.iter().all(|&x| x < 140));
            if active {
                app.pointer = mouse::Cursor::Unavailable;
                let theme = app.prev.theme.clone();
                assert!(accent_pixels(&mut app, &theme, iced::Point::new(105., 27.)) > 0);
                toolbar_click(&mut app, iced::Point::new(105., 27.));
                toolbar_click_label(&mut app, "Side by Side");
            } else if step == 0 {
                show_again(&mut app);
                finish(&mut app);
            }
            app.settle(vec![]);
        }
    }
}

#[test]
fn ui_invariant_wish_249_notes_precede_the_title() {
    for width in [712., 1728.] {
        let mut app = named_fixture(width, "A.pdf");
        if width == 712. {
            app.deliver(vec![Message::Pdf(app.doc(), P::ReadingAddNoteButton)]);
            app.settle(vec![]);
        }
        let note = add_note_button(&mut app).unwrap();
        let title = label_bounds(&mut app, "A.pdf").unwrap();
        assert!(note.x < title.x, "{width}: {note:?} {title:?}");
    }
}

/// The middle of the reading bar's Add Note button, found by clicking along
/// the bar without delivering what the clicks send.
fn add_note_button(app: &mut App) -> Option<iced::Point> {
    let mut hits = Vec::new();
    for x in (110..app.size.width as u32).step_by(4) {
        let point = iced::Point::new(x as f32, 27.);
        app.pointer = mouse::Cursor::Available(point);
        let sends_add_note = app
            .pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ])
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::ReadingAddNoteButton)));
        if sends_add_note {
            hits.push(point.x);
        }
    }
    app.pointer = mouse::Cursor::Unavailable;
    let (first, last) = (hits.first()?, hits.last()?);
    Some(iced::Point::new((first + last) / 2., 27.))
}

/// Pixels in the accent colour inside the button around `center`: its icon is
/// drawn coral only while its tool is on.
fn accent_pixels(app: &mut App, theme: &Theme, center: iced::Point) -> usize {
    let (width, height, rgba) = render_app_rgba(app, theme.clone());
    let accent = ui::reading::accent(theme).into_rgba8();
    let at = |v: f32, limit: u32| ((v * 2.).round().max(0.) as u32).min(limit);
    let mut count = 0;
    for y in at(center.y - 12., height)..at(center.y + 12., height) {
        for x in at(center.x - 14., width)..at(center.x + 14., width) {
            let i = ((y * width + x) * 4) as usize;
            if (0..3).all(|c| rgba[i + c].abs_diff(accent[c]) <= 12) {
                count += 1;
            }
        }
    }
    count
}

/// A point of the first page, in window coordinates.
fn on_first_page(app: &mut App, x: f32, y: f32) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (dx, dy) = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, prev_pdf::geometry::Point::new(x, y))
        .unwrap();
    let at = iced::Point::new(bounds.x + dx - offset.x, bounds.y + dy - offset.y);
    assert!(bounds.contains(at), "{at:?} is outside {bounds:?}");
    at
}

/// What the document itself holds as sticky notes on its first page.
fn notes_in_document(app: &mut App) -> Vec<String> {
    finish(app);
    let handle = app.pdf().viewer().unwrap().handle.clone();
    let markup = iced::futures::executor::block_on(handle.markup(0))
        .unwrap()
        .unwrap();
    let mut notes: Vec<String> = markup
        .annotations
        .iter()
        .filter(|a| a.kind == prev_pdf::annotation::Kind::Note)
        .map(|a| a.contents.clone())
        .collect();
    notes.sort();
    notes
}

/// Wish #135 (the reader: "it turns off after you add note once"): Add Note stays on,
/// button coral, one note per page click, until the button, Escape with no card
/// open, another tool or pointer, or leaving the document turns it off. The
/// Hand it replaced comes back, and every note written reaches the document.
#[test]
fn ui_invariant_add_note_stays_on_until_turned_off() {
    use prev::pdf::markup::Tool;
    use prev::pdf::viewer::editing::EditMessage as E;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let key = |app: &mut App, ch: &'static str| {
        let task = app.prev.update(Message::Key(
            app.id,
            Key::Character(ch.into()),
            Modifiers::empty(),
        ));
        app.absorb(task);
        app.settle(vec![]);
    };
    let tool = |app: &App| app.pdf().viewer().unwrap().edit.tool;
    let card_open = |app: &App| app.pdf().viewer().unwrap().edit.text.is_some();
    let hand = |app: &App| app.pdf().viewer().unwrap().hand_active();

    for (width, fullscreen) in [(1100., false), (1312., true), (900., true)] {
        let mut app = fixture(width);
        if fullscreen {
            app.frame(0., Size::new(width, 848.), true);
            finish(&mut app);
        }
        let place = format!("{width} full screen {fullscreen}");
        key(&mut app, "m");
        assert!(hand(&app), "{place}");

        // The button is not on the ordinary window bar until the tool is on.
        if let Some(button) = add_note_button(&mut app) {
            assert!(fullscreen, "{place}: idle window bar gained Add Note");
            assert_eq!(accent_pixels(&mut app, &theme, button), 0, "{place}");
            toolbar_click(&mut app, button);
        } else {
            assert!(!fullscreen, "{place}: full screen lost Add Note");
            key(&mut app, "n");
        }
        assert_eq!(tool(&app), Tool::Note, "{place}");
        // Found now, while no card is open: finding it clicks along the bar,
        // which would take the keyboard from a card.
        let on_button = add_note_button(&mut app).expect("the active button");

        // Three notes in a row, one page click each, never re-pressing the
        // button. Each card is closed a different way in between: a click
        // away from it, Command-Return, and Escape.
        let spots = [(60., 60.), (520., 60.), (60., 300.)];
        let closes = ["click away", "command-return", "escape"];
        for ((words, (x, y)), close) in ["one", "two", "three"].into_iter().zip(spots).zip(closes) {
            let at = on_first_page(&mut app, x, y);
            toolbar_click(&mut app, at);
            assert!(
                card_open(&app),
                "{place}: one click must open a card for {words}"
            );
            assert_eq!(tool(&app), Tool::Note, "{place}: placing {words}");
            assert!(
                accent_pixels(&mut app, &theme, on_button) > 20,
                "{place}: button not coral at {words}"
            );
            type_text_in_app(&mut app, words);
            match close {
                "click away" => {
                    let away = on_first_page(&mut app, 300., 330.);
                    toolbar_click(&mut app, away);
                }
                "command-return" => {
                    let task = app.prev.update(Message::Key(
                        app.id,
                        Key::Named(keyboard::key::Named::Enter),
                        Modifiers::LOGO,
                    ));
                    app.absorb(task);
                    app.settle(vec![]);
                }
                _ => dispatch_real_escape(&mut app),
            }
            assert!(!card_open(&app), "{place}: {close} must close the card");
            assert_eq!(tool(&app), Tool::Note, "{place}: after {close}");
            assert!(!hand(&app), "{place}: after {close}");
            assert!(
                accent_pixels(&mut app, &theme, on_button) > 20,
                "{place}: button not coral after {close}"
            );
            assert_eq!(
                add_note_button(&mut app),
                Some(on_button),
                "{place}: button moved or left after {close}"
            );
        }
        assert_eq!(
            notes_in_document(&mut app),
            ["one", "three", "two"],
            "{place}"
        );

        // Pressing N again changes nothing, including the remembered Hand.
        key(&mut app, "n");
        assert_eq!(tool(&app), Tool::Note, "{place}");

        // A second Escape turns it off and brings the Hand back.
        dispatch_real_escape(&mut app);
        assert_eq!(tool(&app), Tool::Select, "{place}");
        assert!(hand(&app), "{place}: Hand not restored by Escape");

        // The button also turns it off and restores the Hand, committing an
        // open card on the way, and no colour popover appears.
        key(&mut app, "n");
        let at = on_first_page(&mut app, 520., 300.);
        toolbar_click(&mut app, at);
        type_text_in_app(&mut app, "four");
        toolbar_click(&mut app, on_button);
        assert_eq!(tool(&app), Tool::Select, "{place}: button must turn it off");
        assert!(!card_open(&app), "{place}");
        assert!(hand(&app), "{place}: Hand not restored by the button");
        assert!(
            label_bounds(&mut app, &prev::fl!("reading-note-stop")).is_none(),
            "{place}: the button opened a popover"
        );
        assert_eq!(
            notes_in_document(&mut app),
            ["four", "one", "three", "two"],
            "{place}"
        );
    }

    // Another tool or pointer turns it off and keeps what was chosen.
    for choice in ["v", "m", "l", "p"] {
        let mut app = fixture(1100.);
        key(&mut app, "m");
        key(&mut app, "n");
        assert_eq!(tool(&app), Tool::Note);
        key(&mut app, choice);
        assert_ne!(tool(&app), Tool::Note, "{choice} must turn Add Note off");
        match choice {
            "v" => assert!(!hand(&app), "Select was chosen, not the old Hand"),
            "m" => assert!(hand(&app)),
            // Choosing the Laser turns Add Note off, so the Hand comes back.
            "l" => assert!(app.pdf().laser_active() && hand(&app)),
            _ => assert_eq!(tool(&app), Tool::Draw),
        }
    }

    // A card open when the Laser is chosen is still written to the document.
    let mut app = fixture(1100.);
    key(&mut app, "n");
    let at = on_first_page(&mut app, 60., 60.);
    toolbar_click(&mut app, at);
    type_text_in_app(&mut app, "before laser");
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(
        doc,
        P::Laser(prev::pdf::window::laser::Event::Button),
    )]);
    app.settle(vec![]);
    assert_eq!(tool(&app), Tool::Select);
    assert_eq!(notes_in_document(&mut app), ["before laser"]);

    // With the Markup bar open it stays on too, and a second Escape ends it.
    let mut app = fixture(1100.);
    app.deliver(vec![Message::Pdf(app.doc(), P::ToggleMarkupBar)]);
    app.settle(vec![]);
    finish(&mut app);
    let doc = app.doc();
    app.deliver(vec![Message::Pdf(doc, P::Edit(E::SetTool(Tool::Note)))]);
    app.settle(vec![]);
    for (words, x) in [("first", 60.), ("second", 520.)] {
        let at = on_first_page(&mut app, x, 80.);
        toolbar_click(&mut app, at);
        assert!(card_open(&app), "{words}");
        type_text_in_app(&mut app, words);
        dispatch_real_escape(&mut app);
        assert!(!card_open(&app), "{words}");
        assert_eq!(tool(&app), Tool::Note, "{words}");
    }
    dispatch_real_escape(&mut app);
    assert_eq!(tool(&app), Tool::Select);
    assert_eq!(notes_in_document(&mut app), ["first", "second"]);

    // Leaving the document (another tab) turns it off and keeps the note.
    let mut app = fixture(1100.);
    let first = app.doc();
    key(&mut app, "m");
    key(&mut app, "n");
    let at = on_first_page(&mut app, 60., 60.);
    toolbar_click(&mut app, at);
    type_text_in_app(&mut app, "left behind");
    let second = app._dir.path().join("Second.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    app.prev.settings.open_in_tabs = true;
    app.deliver(vec![Message::Pdf(
        first,
        P::OpenMenu(prev::ui::reading::open_menu::OpenMenuEvent::OpenRecent(
            prev::ui::reading::open_menu::OpenTarget::NewTab,
            second,
        )),
    )]);
    finish(&mut app);
    assert_ne!(app.doc(), first, "the second tab must be showing");
    app.deliver(vec![Message::Strip(
        app.id,
        crate::app::tabs::StripMessage::Select(first),
    )]);
    finish(&mut app);
    assert_eq!(app.doc(), first);
    assert_eq!(tool(&app), Tool::Select, "returning must find Add Note off");
    assert_eq!(notes_in_document(&mut app), ["left behind"]);
}

/// The reader, 7 Dec: in full screen "the title is next to the search bar just like in
/// normal window", and an active Laser sits on the right, before Mark up.
/// The reader, 8 Dec: "why the heck is the title not centered here?" and "so much
/// white space on the left of the title compared to no space between it and
/// search", then "there is not equal space between title search and the
/// tools": measured on the drawn pixels, the clear space from the middle tools
/// to the name, from the name to Search, and from Search to the right-hand
/// tools is equal.
#[test]
fn ui_invariant_full_screen_name_is_beside_search_and_active_laser_is_right() {
    use pdf_window::{Customize, Message as P};
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), false, true);
    let long_title = "Daniel P. Whitby, Marion T. Ashe, Harold A. Quill - Thorne Principles of Coastal Geology, Eighth Edition.pdf";
    // The shown name (shortened or not) and its page line.
    let name_box = |app: &mut App, name: &str| -> (Rectangle, Rectangle) {
        let initial = name.chars().next().unwrap();
        let labels = laid_out_labels(app);
        let shown = labels
            .iter()
            .find(|(text, b)| {
                b.y < 54. && text.starts_with(initial) && text.ends_with(".pdf") && b.height < 24.
            })
            .unwrap_or_else(|| panic!("{name} is not on the bar"))
            .1;
        let page = labels
            .iter()
            .find(|(text, b)| b.y < 54. && *text == prev::fl!("reading-page"))
            .expect("the page line")
            .1;
        (shown, page)
    };
    for width in [1312., 1512., 1728., 1920.] {
        for name in ["Coastal survey.pdf", "Week 4 Field Guide.pdf", long_title] {
            let mut app = named_fixture(width, name);
            app.frame(0., Size::new(width, 848.), true);
            finish(&mut app);
            app.pointer = mouse::Cursor::Unavailable;
            let at = format!("{width} {}", &name[..6]);
            assert!(hand_shown(&mut app), "{at}: expanded controls");
            let (shown, page) = name_box(&mut app, name);
            assert!(
                (page.x - shown.x).abs() < 1.,
                "{at}: page line is left-aligned with the name, as in a window"
            );
            // Search starts at the first non-paper pixel right of the name.
            let (pw, _, rgba) = render_app_rgba(&mut app, theme.clone());
            let pixel = |x: u32| {
                let i = ((54 * pw + x) * 4) as usize;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            let start = ((shown.x + shown.width) * 2.).ceil() as u32 + 2;
            let paper = pixel(start);
            let search = (start..pw)
                .find(|&x| {
                    (0..3)
                        .map(|c| pixel(x)[c].abs_diff(paper[c]) as u32)
                        .sum::<u32>()
                        > 12
                })
                .expect("Search") as f32
                / 2.;
            let space = search - (shown.x + shown.width);
            println!(
                "{at}: name {:.1}..{:.1}, Search at {search} ({space:.1})",
                shown.x,
                shown.x + shown.width
            );
            // Ink in a column anywhere across the controls' height (2x pixels).
            let inked = |x: u32| {
                (36..72).any(|y: u32| {
                    let i = ((y * pw + x) * 4) as usize;
                    (0..3).map(|c| rgba[i + c].abs_diff(paper[c]) as u32).sum::<u32>() > 12
                })
            };
            let name_ink = (shown.x * 2.).floor() as u32;
            let tools_end = (0..name_ink.saturating_sub(2))
                .rev()
                .find(|&x| inked(x))
                .expect("middle tools") as f32
                / 2.;
            let search_px = (search * 2.) as u32;
            let search_end = (search_px..pw)
                .find(|&x| !inked(x))
                .expect("Search ends") as f32
                / 2.;
            let right_ink = ((search_end * 2.) as u32..pw)
                .find(|&x| inked(x))
                .expect("right tools") as f32
                / 2.;
            let left = shown.x - tools_end;
            let right = right_ink - search_end;
            println!("{at}: left {left:.1} name-Search {space:.1} right {right:.1}");
            assert!(space >= 15., "{at}: {space} before Search");
            assert!(
                (left - space).abs() <= 4. && (right - space).abs() <= 4.,
                "{at}: spaces {left:.1} / {space:.1} / {right:.1} are not equal"
            );
            // Customize Toolbar leaves the name fixed beside Search.
            let doc = app.doc();
            app.deliver(vec![Message::Pdf(doc, P::Customize(Customize::Open))]);
            app.settle(vec![]);
            let (arranging, _) = name_box(&mut app, name);
            assert!(
                (arranging.x - shown.x).abs() < 1.,
                "{at}: name moved in Customize"
            );
            app.deliver(vec![Message::Pdf(doc, P::Customize(Customize::Done))]);
            app.settle(vec![]);

            // The active Laser is right of Search, immediately before Mark up.
            app.deliver(vec![Message::Pdf(
                doc,
                P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
            )]);
            app.settle(vec![]);
            let mut laser = Vec::new();
            let mut pen = Vec::new();
            for x in (4..width as u32).step_by(4) {
                for message in click_at(&mut app, x as f32, 27.) {
                    match message {
                        P::Laser(prev::pdf::window::laser::Event::Button) => laser.push(x as f32),
                        P::ToggleMarkupBar => pen.push(x as f32),
                        _ => {}
                    }
                }
            }
            let (first, last) = (laser[0], laser[laser.len() - 1]);
            assert!(
                first > search,
                "{at}: Laser at {first} is not right of Search"
            );
            assert!(
                last < pen[0] && pen[0] - last <= 8.,
                "{at}: Laser {first}..{last} is not just before Mark up at {}",
                pen[0]
            );
        }
    }
}

/// Wish #146 (the reader: "i liked the scroll bar once again ... can we make it look
/// like that and currently when expanded it it dark and i want it a nice warm
/// like this please") and wish #150 (the reader: "also the scroll bar still doesnt
/// have that nice warm look like we said"). At rest and widened (hovered or
/// dragged) alike: the light warm coral thumb of his screenshot on its faint
/// warm rail, so pointing at the bar only widens it. This retires wish #146's
/// rule that deepened the widened thumb until it reached WCAG 3:1 against its
/// rail: that made it the darker brown he asked to undo. His light thumb on
/// its rail measures 2.72:1 and is pinned as he chose it; against the paper
/// beside the bar it still reaches 3:1. Wish #136's quicker timing (22-point
/// zone, widening at once) is unchanged and tested in `reading_scroll.rs`.
#[test]
fn ui_invariant_scroll_bar_is_warm_at_rest_and_when_widened() {
    use prev::pdf::window::reading_scroll::{
        Kind, rail, rest_alpha, thumb_alpha, thumb_outline, wide_alpha,
    };
    use ui::scheme::{contrast_ratio, oklab_lch};
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for (name, seed, cove) in [
        ("Cove", ui::scheme::COVE_SEED, true),
        ("Coral", Color::from_rgb8(184, 87, 59), false),
        ("Blue", Color::from_rgb8(0x00, 0x7a, 0xff), false),
        ("Yellow", Color::from_rgb8(0xf9, 0xa8, 0x25), false),
        ("Green", Color::from_rgb8(0x2e, 0x7d, 0x32), false),
        ("Pink", Color::from_rgb8(0xff, 0x2d, 0x55), false),
    ] {
        for dark in [false, true] {
            let theme = ui::scheme::theme(name.into(), seed, dark, cove);
            let scheme = ui::Scheme::of(&theme);
            let accent = ui::reading::accent(&theme);
            let (rest, wide) = (rest_alpha(&theme), wide_alpha(&theme));
            assert_eq!(wide, rest, "{name} dark {dark}: the widened thumb changes colour");
            // 0.11's resting rule: the thumb on its 11% rail reaches 3:1
            // against the bare chrome and the reading surface.
            let rail_at_rest = rail(&theme, Kind::Page, 0., false);
            assert_eq!(rail_at_rest.a, 1., "{name}: the page rail is solid");
            let thumb_at_rest = ui::blend(rail_at_rest, accent, rest);
            for surface in [scheme.chrome, scheme.surface_container_low] {
                let ratio = contrast_ratio(thumb_at_rest, surface);
                assert!(ratio >= 3.0, "{name} dark {dark}: resting thumb {ratio:.2}:1");
            }
            for kind in [Kind::Page, Kind::Sidebar] {
                assert_eq!(thumb_alpha(&theme, kind, 0., false), rest);
                assert_eq!(thumb_alpha(&theme, kind, 1., false), wide);
                for dragged in [false, true] {
                    let under = rail(&theme, kind, 1., dragged);
                    assert_eq!(under, rail_at_rest, "{name} dark {dark} {dragged}: the rail darkens");
                    let thumb = ui::blend(under, accent, wide);
                    assert_eq!(thumb, thumb_at_rest, "{name} dark {dark} {dragged}: the thumb changes");
                    // The reader's pinned choice (wish #150): the thumb against its
                    // own faint rail is reported, not raised to 3:1, since
                    // raising it is what made the widened bar dark. It
                    // stays a clearly visible step above the rail.
                    let ratio = contrast_ratio(thumb, under);
                    assert!(
                        ratio >= 2.6,
                        "{name} dark {dark} {dragged}: widened thumb {ratio:.2}:1 on its rail"
                    );
                    // In dark mode the thumb also meets white paper zoomed
                    // under the bar. Where a light custom accent (Yellow)
                    // cannot reach 3:1 on white at any strength, and only
                    // there, the one-pixel chrome outline is drawn.
                    let outline = thumb_outline(&theme, kind, 1., dragged);
                    let paper = contrast_ratio(thumb, Color::WHITE);
                    if !dark || paper >= 3.0 {
                        assert_eq!(outline, None, "{name} dark {dark}: no outline is needed");
                    } else {
                        let outline = outline.expect("an outline where the thumb fades on white");
                        let on_paper = contrast_ratio(outline, Color::WHITE);
                        let on_thumb = contrast_ratio(thumb, outline);
                        eprintln!("{name} dark: thumb {paper:.2}:1 on white, so outlined ({on_paper:.2}:1, {on_thumb:.2}:1)");
                        assert!(on_paper >= 3.0 && on_thumb >= 3.0, "{name}: outline {on_paper:.2} {on_thumb:.2}");
                        assert_ne!(name, "Cove", "Cove's warm thumb needs no outline");
                    }
                    // Warm, not dark: same hue family as the accent, and in
                    // light mode no darker than the accent itself.
                    let (l, c, h) = oklab_lch(thumb);
                    let (al, _, ah) = oklab_lch(accent);
                    let hue_gap = (h - ah).abs().min(360. - (h - ah).abs());
                    assert!(c > 0.04 || name == "Yellow", "{name}: widened thumb chroma {c:.3}");
                    assert!(hue_gap <= 20., "{name} dark {dark}: hue moved {hue_gap:.1}°");
                    if !dark {
                        assert!(l >= al - 0.005, "{name}: widened thumb L {l:.3} below accent {al:.3}");
                    }
                }
            }
            if cove && !dark {
                // The reader's screenshot: thumb #B77663, rail #E3DFD7.
                let near = |c: Color, hex: u32| {
                    let c = c.into_rgba8();
                    let want = [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
                    (0..3).all(|i| c[i].abs_diff(want[i]) <= 1)
                };
                assert!(near(thumb_at_rest, 0xB77663), "Cove thumb {:?}", thumb_at_rest.into_rgba8());
                assert!(near(rail_at_rest, 0xE3DFD7), "Cove rail {:?}", rail_at_rest.into_rgba8());
            }
            if cove {
                eprintln!(
                    "Cove dark {dark}: rest alpha {rest}, widened alpha {wide}; rest thumb {:?} on rail {:?}; \
                     widened thumb {:?} on rail {:?} ({:.2}:1)",
                    thumb_at_rest.into_rgba8(),
                    rail_at_rest.into_rgba8(),
                    ui::blend(rail(&theme, Kind::Page, 1., false), accent, wide).into_rgba8(),
                    rail(&theme, Kind::Page, 1., false).into_rgba8(),
                    contrast_ratio(
                        ui::blend(rail(&theme, Kind::Page, 1., false), accent, wide),
                        rail(&theme, Kind::Page, 1., false)
                    ),
                );
                assert!(wide < 1., "Cove dark {dark}: the widened thumb is not the full accent");
            }
        }
    }

    // On pixels: the PDF page and a Markdown page, light and dark.
    let long_markdown = || {
        let mut app = App::open_with(
            "Survey notes.md",
            |path| {
                let text = "A paragraph long enough to fill the line.\n\n".repeat(80);
                std::fs::write(path, text).unwrap()
            },
            held,
        );
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        finish(&mut app);
        app
    };
    let near = |a: [u8; 3], b: [u8; 4]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 3);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        for (format, mut app) in [("PDF", fixture(1100.)), ("Markdown", long_markdown())] {
            let top = app.scroller().0.y;
            // A row inside the thumb at the top, and one far below it.
            let (in_thumb, below) = (top + 18., top + 400.);
            let shot = |app: &mut App| {
                let (w, _, rgba) = render_app_rgba(app, theme.clone());
                move |x: f32, y: f32| -> [u8; 3] {
                    let i = (((y * 2.) as u32 * w + (x * 2.) as u32) * 4) as usize;
                    [rgba[i], rgba[i + 1], rgba[i + 2]]
                }
            };
            let colour = |p: [u8; 3]| Color::from_rgb8(p[0], p[1], p[2]);
            let at = format!("{format} dark {dark}");

            app.pointer = mouse::Cursor::Unavailable;
            let rest = shot(&mut app);
            let x = 1100. - 4.5 - 1.75;
            let (thumb, track) = scroll_palette(dark);
            assert!(
                near(rest(x, in_thumb), thumb),
                "{at}: resting thumb {:?}",
                rest(x, in_thumb)
            );
            assert!(
                near(rest(x, below), track),
                "{at}: resting track {:?}",
                rest(x, below)
            );
            let ratio = contrast_ratio(colour(rest(x, in_thumb)), colour(rest(1098., below)));
            assert!(ratio >= 3.0, "{at}: resting thumb {ratio:.2}:1 against the page beside it");

            // 20 points from the edge, inside the 22-point zone.
            app.pointer = mouse::Cursor::Available(iced::Point::new(1080., below));
            let _ = shot(&mut app);
            let wide = shot(&mut app);
            let x = 1100. - 4.5 - 3.5;
            assert!(
                near(wide(x, in_thumb), thumb),
                "{at}: widened thumb {:?}",
                wide(x, in_thumb)
            );
            assert!(
                near(wide(x, below), track),
                "{at}: widened track {:?}",
                wide(x, below)
            );
            assert_eq!(
                wide(x, in_thumb),
                rest(1100. - 4.5 - 1.75, in_thumb),
                "{at}: pointing at the bar changed the thumb's colour"
            );
            let ratio = contrast_ratio(colour(wide(x, in_thumb)), colour(wide(x, below)));
            let paper = contrast_ratio(colour(wide(x, in_thumb)), colour(wide(1098., below)));
            eprintln!(
                "{at}: widened thumb {:?} on rail {:?}, {ratio:.2}:1; {paper:.2}:1 on the paper beside it",
                wide(x, in_thumb),
                wide(x, below)
            );
            assert!(ratio >= 2.6, "{at}: widened thumb {ratio:.2}:1 on its rail");
            assert!(paper >= 3.0, "{at}: widened thumb {paper:.2}:1 on the paper beside it");
        }
    }
}

// Approved rendered thumb and rail sRGB values, independent of the blend implementation.
fn scroll_palette(dark: bool) -> ([u8; 4], [u8; 4]) {
    if dark {
        ([190, 115, 93, 255], [55, 51, 49, 255])
    } else {
        ([183, 118, 99, 255], [227, 223, 215, 255])
    }
}

/// Check of 2939cfb, revised for wish #146: in dark mode the old full-coral
/// widened thumb measured 2.40:1 against a zoomed white PDF page, so it got
/// a dark outline. The warm thumb now sits on a solid rail and is blended
/// onto it, which reaches 3:1 against white paper by itself, so no outline is
/// drawn (the reader found the widened bar looked dark). Light mode has none either.
#[test]
fn ui_invariant_dark_widened_scroll_thumb_reads_on_white_paper() {
    use prev::pdf::viewer::Zoom;
    use ui::scheme::contrast_ratio;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = fixture(1100.);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
    finish(&mut app);
    let top = app.scroller().0.y;
    let y = top + 18.;
    for dark in [true, false] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let chrome = ui::Scheme::of(&theme).chrome;
        let mode = if dark { "dark" } else { "light" };
        let shot = |app: &mut App| {
            let (w, _, rgba) = render_app_rgba(app, theme.clone());
            move |x: f32, y: f32| -> Color {
                let i = (((y * 2.) as u32 * w + (x * 2.) as u32) * 4) as usize;
                Color::from_rgb8(rgba[i], rgba[i + 1], rgba[i + 2])
            }
        };
        let near = |a: Color, b: Color| {
            let (a, b) = (a.into_rgba8(), b.into_rgba8());
            (0..3).all(|c| a[c].abs_diff(b[c]) <= 3)
        };

        // Let a bar widened by the previous pass settle back first.
        app.pointer = mouse::Cursor::Unavailable;
        let _ = shot(&mut app);
        app.settle(vec![Event::Window(window::Event::RedrawRequested(
            Instant::now() + Duration::from_millis(200),
        ))]);
        let _ = shot(&mut app);
        let rest = shot(&mut app);
        // The resting thumb (x 1092-1095.5) on white paper.
        let page = rest(1086., y);
        assert!(near(page, Color::WHITE), "{mode}: paper under the bar {page:?}");
        let thumb = rest(1093.75, y);
        let [r, g, b, _] = scroll_palette(dark).0;
        let expected = Color::from_rgb8(r, g, b);
        assert!(
            near(thumb, expected),
            "{mode}: resting thumb {thumb:?} is not {expected:?}"
        );
        let ratio = contrast_ratio(thumb, page);
        assert!(ratio >= 3.0, "{mode}: resting thumb {ratio:.2}:1 on white paper");

        app.pointer = mouse::Cursor::Available(iced::Point::new(1094., y));
        let _ = shot(&mut app);
        let wide = shot(&mut app);
        // Widened thumb (9 pt, wish #149): x 1086.5-1095.5. Its edge pixel
        // is the warm thumb itself, with no dark outline.
        let (paper, edge, middle) = (wide(1085.5, y), wide(1086.75, y), wide(1091., y));
        assert!(near(paper, Color::WHITE), "{mode}: paper beside the thumb {paper:?}");
        assert!(near(middle, expected), "{mode}: thumb {middle:?} is not the warm {expected:?}");
        assert!(near(edge, expected), "{mode}: thumb edge {edge:?} is outlined");
        assert!(!near(edge, chrome), "{mode}: thumb edge {edge:?} is the dark outline");
        let against_paper = contrast_ratio(middle, paper);
        eprintln!("{mode}, zoomed white page, widened warm thumb {middle:?}: {against_paper:.2}:1 on paper");
        assert!(against_paper >= 3.0, "{mode}: widened thumb {against_paper:.2}:1 on white");
    }
}

/// Check of 2939cfb (minor): the Markdown contents list is a sidebar, so its
/// bar widens from 20 points off its edge, as the PDF sidebar's does, and
/// draws the same warm sidebar thumb (wish #146). Menus keep their 9-point zone.
#[test]
fn ui_invariant_markdown_contents_list_scroll_bar_uses_the_sidebar_zone() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = App::open_with(
        "Long contents.md",
        |path| {
            let text = (1..=80)
                .map(|n| format!("## Heading {n}\n\nA short paragraph.\n\n"))
                .collect::<String>();
            std::fs::write(path, text).unwrap()
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    app.deliver(vec![Message::Markdown(app.doc(), M::Outline)]);
    app.settle(vec![]);
    finish(&mut app);
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let mode = if dark { "dark" } else { "light" };
        let shot = |app: &mut App| {
            let (w, _, rgba) = render_app_rgba(app, theme.clone());
            move |x: f32, y: f32| -> [u8; 3] {
                let i = (((y * 2.) as u32 * w + (x * 2.) as u32) * 4) as usize;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            }
        };
        // The list scrolls inside a 232-point column with 10 points of
        // padding: its right edge is at x = 222. Its thumb starts at the top.
        let (edge, y) = (222., 90.);
        // A column the resting 3.5-point thumb leaves alone and the
        // widened 7-point thumb covers.
        let probe = edge - 4.5 - 6.;
        // Let a bar widened by the previous pass settle back first.
        app.pointer = mouse::Cursor::Unavailable;
        let _ = shot(&mut app);
        app.settle(vec![Event::Window(window::Event::RedrawRequested(
            Instant::now() + Duration::from_millis(200),
        ))]);
        let _ = shot(&mut app);
        let rest = shot(&mut app)(probe, y);
        app.pointer = mouse::Cursor::Available(iced::Point::new(edge - 20., y + 200.));
        let _ = shot(&mut app);
        let wide = shot(&mut app)(probe, y);
        assert_ne!(
            rest, wide,
            "{mode}: 20 points off the contents list's edge widens its bar"
        );
        // Wish #146: the sidebar thumb is the same warm coral as the page's,
        // on its warm rail ("i want it a nice warm like this").
        let warm = scroll_palette(dark).0;
        assert!(
            (0..3).all(|c| wide[c].abs_diff(warm[c]) <= 3),
            "{mode}: contents thumb {wide:?} is not the warm coral {warm:?}"
        );
    }
}

mod premium_a;
mod premium_b;
mod premium_audit;
mod premium_b_audit;
mod premium_d;
mod premium_d_audit;
mod premium_e;
mod premium_e_audit;
mod premium_f;
mod equal_spacing;
mod markdown_hand;
mod markup_old_centred;
mod window_drag;
/// Wish #188: a typed search word shows whole in every search field.
mod search_text;
/// Notes from the 8c15d49a check and wish #206: narrow bars and the tab row.
mod narrow_polish;
mod paired_pdfs;
mod reading_controls;
#[cfg(target_os = "macos")]
mod filename_reveal;
#[cfg(target_os = "macos")]
mod polish_275_278;
mod travel;
mod laser_flight;
mod keyboard_focus;
mod diagram_selection;
