//! Cross-format executable UI invariant oracle.
//!
//! Combines Iced's laid-out geometry tree with optical ink-centroid pixel
//! measurement on real 2× Retina frames and real pointer event dispatch across
//! PDF, Markdown, Photo, SVG, and Start windows. Cannot be fooled by
//! `Vertical::Top` inside fixed-height buttons or top-pinned `Stack` rows.

use super::*;
use image_window::Message as I;
use prev_store::places::SavedFit;
use prev_test_kit::rgba::{RgbaAssert, max_contrast_in_rect, pixel_diff, wcag_contrast};

mod arrivals;
/// A click that wobbles on a mark opens it, never nudges it.
mod click_wobble;
mod contents;
mod context_menus;
mod continuity;
mod damaged_files;
mod documents;
mod field_box;
/// Laser scroll bars, flight, and option-C icon pin.
mod laser_bar_drag;
/// A link's hint waits as long as other hover help.
mod link_hint_delay;
/// Submenus stay open while the pointer cuts the corner toward them.
mod menu_aim;
/// The pointer stays an arrow over open menus.
mod menu_cursor;
mod motion;
mod mutations;
mod names;
mod next_file;
mod pages_after_changes;
mod pages_sidebar;
/// Premium pass C: reading and Start fixes from the on-screen audit.
mod premium_c;
mod recheck_324;
mod restyle;
mod review_stuck;
mod search_results;
mod selection_circles;
mod settings_defaults;
mod several_open;
mod shortcut_settings;
mod sideways;
/// Warm sideways scroll bars, and Split View bars drag with the Laser.
mod sideways_bars;
mod split_drops;
mod split_grow;
mod stage;
mod standing;
mod stay_open;
mod stretch_324;
mod stretch_324_clicks;
mod tab_drag_out;
mod tabs_over_pages;
/// Cove Tips opens on a few everyday tips, the rest behind More Tips.
mod tips_318;
/// The save-failure dialog's buttons on one line.
mod unsaved_dialog;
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
    let mut tree = GeometryTree::default();
    app.operate(&mut tree);
    tree
}

fn load_ui_fonts() {
    load_test_fonts();
}

/// Made duplicating a document an explicit choice.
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

fn image_fit(app: &mut App) -> Option<SavedFit> {
    app.prev
        .images_mut(app.doc())
        .unwrap()
        .reading_place()
        .unwrap()
        .fit
}

fn photo_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "lab-bench.png",
        |path| {
            ImageFixture::rgba(path, 320, 240, [220, 140, 110, 255]);
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn svg_app(width: f32) -> App {
    load_ui_fonts();
    svg_with_bytes("cove-mark.svg", SAMPLE_SVG, width)
}

fn start_app(width: f32, with_recents: bool) -> App {
    load_ui_fonts();
    let dir = crate::app::test_folder();
    let still = Settings {
        animations: false,
        ..Settings::default()
    };
    let mut prev = Prev::with_settings(still, None, None);
    let start = Content::Start(Default::default());
    let (size, _) = window_sizes(&start, usize::from(with_recents));
    let tab = prev.new_tab(start);
    let id = window::Id::unique();
    prev.windows.insert(id, Window::new(tab, size));
    if with_recents {
        let folder = dir.path().join("Documents").join("Field Notes");
        std::fs::create_dir_all(&folder).unwrap();
        let sample = folder.join("Latin Vocabulary Weeks 01-08.md");
        std::fs::write(&sample, SAMPLE_MD).unwrap();
        {
            prev.recent_files = vec![start::RecentFile {
                path: sample,
                preview: None,
                modified: None,
            }];
        }
    }
    let size = Size::new(width, 700.);
    prev.windows.get_mut(&id).unwrap().size = size;
    prev.windows.get_mut(&id).unwrap().title_bar = TITLE_BAR;
    let mut app = App::from_window(dir, prev, id, size);
    app.settle(vec![]);
    app
}

const NOTES_MD: &str = "# Coastal Watershed Survey Lab Notes\n\n\
Opening paragraph about the bay.\n\n\
## 1. Sediment Transport & Shoreline Dynamics\n\n\
Free energy $\\Delta G^{\\circ\\prime}$ is about $-30.5\\ \\text{kJ}\\cdot\\text{mol}^{-1}$ for ATP.\n\n\
### 1.1 Longshore Current Measurement\n\n\
| Compound | $\\Delta G^{\\circ\\prime}$ |\n| --- | --- |\n| ATP | $-30.5$ |\n\n\
```python\n\
rate = vmax * s / (km * (1 + i / ki) + s)  # optional sediment retention term for the coastal flume trial lab, with a long comment\n\
```\n\n\
## 2. Tidal Inundation\n\n\
### 2.1 Salt Marsh Accretion and the Sediment Budgets\n\n\
Text.\n\n\
## 3. Groundwater Seepage\n\n\
### 3.1 Beach Cusp Formations\n\n\
Water is $H_2O$ and area is $x^2$.\n";

fn notes_app(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "Field Survey Lab Notes.md",
        |path| std::fs::write(path, NOTES_MD).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 900.), false);
    finish(&mut app);
    app
}

/// Draws `make()` in a bare window with the pointer resting at `at`; with
/// `wait`, long enough for hover help to open.
fn hovered_element<'a>(
    make: impl Fn() -> Element<'a, ()>,
    size: Size,
    at: iced::Point,
    theme: &Theme,
    wait: bool,
) -> ::image::RgbaImage {
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let cursor = mouse::Cursor::Available(at);
    let mut cache = Cache::default();
    let start = Instant::now();
    let end = if wait {
        start + Duration::from_millis(650)
    } else {
        start
    };
    for (moved, now) in [(true, start), (false, end)] {
        let mut ui = UserInterface::build(make(), size, cache, &mut renderer);
        let mut events = Vec::new();
        if moved {
            events.push(Event::Mouse(mouse::Event::CursorMoved { position: at }));
        }
        events.push(Event::Window(window::Event::RedrawRequested(now)));
        let _ = ui.update(
            &events,
            cursor,
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        cache = ui.into_cache();
    }
    let mut ui = UserInterface::build(make(), size, cache, &mut renderer);
    let _ = ui.update(
        &[Event::Window(window::Event::RedrawRequested(end))],
        cursor,
        &mut renderer,
        &mut clipboard::Null,
        &mut vec![],
    );
    ui.draw(
        &mut renderer,
        theme,
        &iced::advanced::renderer::Style {
            text_color: theme.palette().text,
        },
        cursor,
    );
    let px = Size::new((size.width * 2.) as u32, (size.height * 2.) as u32);
    let rgba = renderer.screenshot(px, 2., ui::Scheme::of(theme).surface);
    ::image::RgbaImage::from_raw(px.width, px.height, rgba).unwrap()
}

/// A Start window listing `names` as recent files inside a stable folder path.
fn start_listing(names: &[&str]) -> App {
    let mut app = start_app(960., false);
    let folder = app._dir.path().join("Documents").join("Field Notes");
    std::fs::create_dir_all(&folder).unwrap();
    app.prev.recent_files = names
        .iter()
        .map(|name| {
            let path = folder.join(name);
            std::fs::write(&path, SAMPLE_MD).unwrap();
            start::RecentFile {
                path,
                preview: None,
                modified: None,
            }
        })
        .collect();
    app.settle(vec![]);
    app
}

/// A photo window of several similarly named photos, with its thumbnail
/// sidebar open.
fn photo_folder() -> App {
    let mut app = photo_app(1040.);
    let names = [
        "Lab bench before titration.png",
        "Lab bench after titration.png",
        "Lab bench after titration (2).png",
        "Lab bench after titration (3).png",
    ];
    let files = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let path = app._dir.path().join(name);
            ImageFixture::rgba(&path, 320, 240, [120 + 30 * i as u8, 140, 110, 255]);
            (
                path,
                prev::image::window::Source::Raster(prev_image::ImageFormat::Png),
            )
        })
        .collect();
    let (images, opening) = ImageWindow::open(files);
    let id = app.doc();
    let Content::Document(document) = &mut app.prev.tab_mut(id).unwrap().content else {
        panic!("expected document tab");
    };
    document.images = Some(Box::new(images));
    app.absorb(opening.map(move |m| Message::Image(id, m)));
    finish(&mut app);
    if !app
        .prev
        .images_mut(id)
        .is_some_and(|images| images.sidebar_shown())
    {
        app.deliver(vec![Message::Image(id, I::ToggleSidebar)]);
    }
    finish(&mut app);
    app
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

fn rgb(color: Color) -> [u8; 3] {
    let [r, g, b, _] = color.into_rgba8();
    [r, g, b]
}

fn image_of(app: &mut App, theme: &Theme) -> ::image::RgbaImage {
    let (w, h, rgba) = render_app_rgba(app, theme.clone());
    ::image::RgbaImage::from_raw(w, h, rgba).unwrap()
}

fn px_rgb(img: &::image::RgbaImage, x_pt: f32, y_pt: f32) -> [u8; 3] {
    let p = img
        .get_pixel(
            ((x_pt * 2.).round().max(0.) as u32).min(img.width() - 1),
            ((y_pt * 2.).round().max(0.) as u32).min(img.height() - 1),
        )
        .0;
    [p[0], p[1], p[2]]
}

fn color_box(
    img: &::image::RgbaImage,
    color: [u8; 3],
    region: Rectangle,
    min_run: usize,
) -> Option<Rectangle> {
    let (x0, y0) = (
        (region.x * 2.).max(0.) as u32,
        (region.y * 2.).max(0.) as u32,
    );
    let x1 = ((region.x + region.width) * 2.).min(img.width() as f32) as u32;
    let y1 = ((region.y + region.height) * 2.).min(img.height() as f32) as u32;
    let hit = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        rgb_near([p[0], p[1], p[2]], color, 3)
    };
    let rows: Vec<u32> = (y0..y1)
        .filter(|&y| (x0..x1).filter(|&x| hit(x, y)).count() >= min_run)
        .collect();
    let cols: Vec<u32> = (x0..x1)
        .filter(|&x| (y0..y1).filter(|&y| hit(x, y)).count() >= min_run)
        .collect();
    let (&top, &bottom) = (rows.first()?, rows.last()?);
    let (&left, &right) = (cols.first()?, cols.last()?);
    Some(Rectangle::new(
        iced::Point::new(left as f32 / 2., top as f32 / 2.),
        Size::new(
            (right + 1 - left) as f32 / 2.,
            (bottom + 1 - top) as f32 / 2.,
        ),
    ))
}

fn ring_pixels(img: &::image::RgbaImage, band: Rectangle) -> usize {
    ((band.y * 2.) as u32..((band.y + band.height) * 2.) as u32)
        .flat_map(|y| {
            ((band.x * 2.) as u32..((band.x + band.width) * 2.) as u32).map(move |x| (x, y))
        })
        .filter(|&(x, y)| {
            let p = img.get_pixel(x, y).0;
            p[0] as i32 - p[2] as i32 > 45
        })
        .count()
}

fn tooltip_pixels(app: &mut App, theme: &Theme, area: Rectangle) -> (usize, usize) {
    let img = image_of(app, theme);
    let scheme = ui::Scheme::of(theme);
    let (warm, slate) = (
        rgb(ui::style::tooltip_colors(&scheme).0),
        rgb(scheme.inverse_surface),
    );
    let (x0, y0) = ((area.x.max(0.) * 2.) as u32, (area.y.max(0.) * 2.) as u32);
    let (x1, y1) = (
        (((area.x + area.width) * 2.) as u32).min(img.width()),
        (((area.y + area.height) * 2.) as u32).min(img.height()),
    );
    let (mut warm_n, mut slate_n) = (0, 0);
    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0;
            let c = [p[0], p[1], p[2]];
            warm_n += usize::from(rgb_near(c, warm, 2));
            slate_n += usize::from(rgb_near(c, slate, 2));
        }
    }
    (warm_n, slate_n)
}

fn open_settings_tab(mut app: App, tab: settings_view::SettingsTab) -> App {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = tab;
    app.settle(vec![]);
    app
}

fn with_assistant(width: f32) -> App {
    let mut app = fixture(width);
    app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
    let doc = app.doc();
    app.send(Message::ToggleAssistant(doc));
    finish(&mut app);
    app.pointer = mouse::Cursor::Unavailable;
    app
}

fn markdown_para_band(img: &::image::RgbaImage, bg: [u8; 4]) -> (f32, f32) {
    let (mut bands, mut in_band) = (Vec::new(), None);
    for y in 112..img.height() {
        let has_ink = (180..1500u32).any(|x| pixel_diff(img.get_pixel(x, y).0, bg) >= 25);
        match (in_band, has_ink) {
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
    assert!(bands.len() >= 2, "expected H1 + paragraph bands: {bands:?}");
    let py = (bands[1].0 + bands[1].1) / 2;
    let px0 = (200..1500u32)
        .find(|&x| pixel_diff(img.get_pixel(x, py).0, bg) >= 25)
        .unwrap_or(200);
    (px0 as f32 / 2.0 + 4.0, py as f32 / 2.0)
}

fn open_second_tab(app: &mut App, path: PathBuf) {
    app.prev.settings.open_in_tabs = true;
    let task = app.prev.open_paths(vec![path]);
    app.absorb(task);
    finish(app);
}

fn rgba_rgb(rgba: &[u8], w: u32, h: u32, x_pt: f32, y_pt: f32) -> [u8; 3] {
    let px = (x_pt * 2.0).round().clamp(0.0, (w - 1) as f32) as u32;
    let py = (y_pt * 2.0).round().clamp(0.0, (h - 1) as f32) as u32;
    let i = ((py * w + px) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

fn rgb_near(a: [u8; 3], b: [u8; 3], tol: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= tol)
}

fn mouse_at(app: &mut App, p: iced::Point, event: mouse::Event) {
    app.pointer = mouse::Cursor::Available(p);
    app.mouse(event);
    app.drain();
}

fn click_mouse(app: &mut App, p: iced::Point) {
    mouse_at(app, p, mouse::Event::CursorMoved { position: p });
    mouse_at(app, p, mouse::Event::ButtonPressed(mouse::Button::Left));
    mouse_at(app, p, mouse::Event::ButtonReleased(mouse::Button::Left));
}

fn drag_mouse(app: &mut App, from: iced::Point, to: iced::Point) {
    mouse_at(app, from, mouse::Event::CursorMoved { position: from });
    mouse_at(app, from, mouse::Event::ButtonPressed(mouse::Button::Left));
    mouse_at(app, to, mouse::Event::CursorMoved { position: to });
    mouse_at(app, to, mouse::Event::ButtonReleased(mouse::Button::Left));
}

fn wheel_at(app: &mut App, p: iced::Point, dy: f32) {
    app.pointer = mouse::Cursor::Available(p);
    app.mouse(mouse::Event::CursorMoved { position: p });
    app.mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
    });
    app.drain();
    app.settle(vec![]);
}

fn press_char(app: &mut App, ch: &'static str, mods: Modifiers) {
    let task = app
        .prev
        .update(Message::Key(app.id, Key::Character(ch.into()), mods));
    app.absorb(task);
    app.settle(vec![]);
}

fn md_insert(md: &mut prev::markdown::MarkdownWindow, text: &str) {
    for ch in text.chars() {
        let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert(ch),
        )));
    }
}

fn drop_on_combine(
    app: &mut App,
    surface: usize,
    mime: &str,
    data: Vec<u8>,
) -> iced::Task<Message> {
    app.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Dropped {
            surface,
            x: 500.0,
            y: 350.0,
            mime: mime.into(),
            data,
            action: prev::drag::Action::Copy,
        },
    )))
}

#[test]
fn ui_invariant_all_document_top_bars_optically_center_controls_with_no_top_clipping() {
    let mut failures = Vec::new();
    for (kind, mut app) in [
        ("PDF", fixture(900.)),
        ("Markdown", markdown_app(960.)),
        ("Photo", photo_app(960.)),
        ("SVG", svg_app(960.)),
    ] {
        app.pointer = mouse::Cursor::Unavailable;
        let img = reading_image(&mut app, false);
        let bg = img.get_pixel(40, 54).0;
        let (x0, x1) = (164u32, ((app.size.width - 4.0) * 2.0) as u32);
        let (mut ink_top, mut ink_bot) = (None, None);
        for y in 0..104u32 {
            if (x0..x1).any(|x| pixel_diff(img.get_pixel(x, y).0, bg) >= 10) {
                ink_top.get_or_insert(y);
                ink_bot = Some(y);
            }
        }
        let Some((top_px, bot_px)) = ink_top.zip(ink_bot) else {
            failures.push(format!("{kind}: top bar rendered completely blank"));
            continue;
        };
        let (top_pt, bot_pt) = (top_px as f32 / 2.0, bot_px as f32 / 2.0);
        let center_pt = (top_pt + bot_pt) * 0.5;
        if top_pt < 5.0 || (center_pt - 27.0).abs() > 3.5 {
            failures.push(format!(
                "{kind}: top bar off-center (top={top_pt:.1}pt, bot={bot_pt:.1}pt, center={center_pt:.1}pt)"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "Optical top-bar violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_menus_popovers_and_sidebars_optically_center_every_row() {
    let mut failures = Vec::new();
    let mut md = markdown_app(1040.);
    md.send_markdown(M::Outline);
    check_row_optical_centering(&mut md, "Markdown Outline", "Week 1 Notes", &mut failures);
    md.send_markdown(M::More(true));
    check_row_optical_centering(
        &mut md,
        "Markdown ⋯ menu",
        &prev::fl!("reading-export-image"),
        &mut failures,
    );
    md.send_markdown(M::More(false));
    md.send_markdown(M::Context(Some(iced::Point::new(420., 260.))));
    check_row_optical_centering(
        &mut md,
        "Markdown Context menu",
        &prev::fl!("reading-view-share-print"),
        &mut failures,
    );
    md.send_markdown(M::ContextDrill(true));
    check_row_optical_centering(
        &mut md,
        "Markdown Context submenu",
        &prev::fl!("reading-larger-text"),
        &mut failures,
    );
    md.send_markdown(M::Context(None));
    md.send_markdown(M::Name(true));
    check_row_optical_centering(
        &mut md,
        "Markdown Name popover",
        &prev::fl!("reading-reveal-file"),
        &mut failures,
    );

    let mut photo = photo_app(1040.);
    photo.send_image(I::ToggleOverflow);
    check_row_optical_centering(
        &mut photo,
        "Photo ⋯ menu",
        &prev::fl!("menu-print"),
        &mut failures,
    );

    let mut pdf = fixture(900.);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    check_row_optical_centering(
        &mut pdf,
        "PDF ⋯ menu",
        &prev::fl!("menu-export"),
        &mut failures,
    );

    assert!(
        failures.is_empty(),
        "Optical row centering violations:\n  {}",
        failures.join("\n  ")
    );
}

#[test]
fn ui_invariant_open_popover_suppresses_underlying_tooltips() {
    let mut pdf = fixture(900.);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    hover_until_tip(&mut pdf, iced::Point::new(110., 27.));
    let leaked = inspect_geometry(&mut pdf)
        .text_ancestors
        .iter()
        .any(|(t, _, _)| t.contains("Sidebar") || t.contains("Highlights and Notes"));
    assert!(
        !leaked,
        "Underlying tooltip leaked while an overlay menu was open"
    );
}

#[test]
fn ui_invariant_markdown_drag_selection_survives_cursor_movement_and_multiline_blocks() {
    let mut md = markdown_app(960.);
    let img = reading_image(&mut md, false);
    let bg = img.get_pixel(40, 200).0;
    let (start_x, y) = markdown_para_band(&img, bg);

    mouse_at(
        &mut md,
        iced::Point::new(start_x, y),
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    let (mut step_lengths, mut final_text) = (Vec::new(), String::new());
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
    mouse_at(
        &mut md,
        iced::Point::new(start_x + 180.0, y),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    assert!(
        final_text.len() >= 12 && step_lengths.last().copied().unwrap_or(0) > step_lengths[0],
        "Markdown drag selection broke mid-drag: {step_lengths:?}, final={final_text:?}"
    );

    // Right-clicking inside the highlighted phrase must preserve the full phrase and offer Google search.
    let inside = iced::Point::new(start_x + 60., y);
    mouse_at(
        &mut md,
        inside,
        mouse::Event::CursorMoved { position: inside },
    );
    mouse_at(
        &mut md,
        inside,
        mouse::Event::ButtonPressed(mouse::Button::Right),
    );
    md.settle(vec![]);
    let md_doc = md.doc();
    assert_eq!(
        md.prev
            .markdown_mut(md_doc)
            .unwrap()
            .selected_text()
            .unwrap_or_default(),
        final_text
    );
    let search_rect = label_bounds(&mut md, &prev::fl!("pdf-search-web"))
        .expect("Markdown right-click menu on highlighted phrase must show Search with Google");
    md.pointer = mouse::Cursor::Available(search_rect.center());
    let click_msgs = md.pass(&[
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    assert!(
        click_msgs
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::SearchWebSelected)))
    );
}

#[test]
fn ui_invariant_start_screen_has_single_unified_bar_centered_search_and_bottom_open_button() {
    let mut failures = Vec::new();
    let open_label = prev::fl!("app-start-open");
    for (label_name, has_recents) in [("Populated Recents", true), ("First-Time Empty", false)] {
        let mut start = start_app(960., has_recents);
        if !start.window().integrated_reading_bar() {
            failures.push(format!(
                "{label_name}: Start screen lacks unified reading bar"
            ));
        }
        let tree = inspect_geometry(&mut start);
        let img = reading_image(&mut start, false);
        if has_recents {
            let field = ui::reading::field(&start.prev.theme).into_rgba8();
            let xs: Vec<u32> = (400..1520)
                .filter(|&px| {
                    rgb_near(
                        [
                            img.get_pixel(px, 54).0[0],
                            img.get_pixel(px, 54).0[1],
                            img.get_pixel(px, 54).0[2],
                        ],
                        [field[0], field[1], field[2]],
                        6,
                    )
                })
                .collect();
            match (xs.first(), xs.last()) {
                (Some(&min_x), Some(&max_x)) if max_x > min_x => {
                    // As much room before the field, from the
                    // Cove name's end, as after it, to the next control.
                    let bg = img.get_pixel(1530, 20).0;
                    // Past the field's own soft edge.
                    let after = (max_x + 3..1920)
                        .find(|&px| pixel_diff(img.get_pixel(px, 54).0, bg) >= 10)
                        .map_or(960.0, |px| px as f32 / 2.0);
                    let cove = tree
                        .texts
                        .iter()
                        .find(|(t, _)| t == "Cove")
                        .expect("Cove name")
                        .1;
                    let before = min_x as f32 / 2.0 - (cove.x + cove.width);
                    let after = after - (max_x + 1) as f32 / 2.0;
                    if (before - after).abs() > 2.0 {
                        failures.push(format!(
                            "{label_name}: search field off-center ({before:.1} pt before, {after:.1} after)"
                        ));
                    }
                }
                _ => failures.push(format!("{label_name}: Search recents field missing")),
            }
        }
        if let Some((_, open_bounds)) = tree
            .texts
            .iter()
            .find(|(t, _)| t == &open_label || t.starts_with("Open"))
        {
            if open_bounds.y < 700.0 * 0.80 || (open_bounds.center_x() - 480.0).abs() > 30.0 {
                failures.push(format!(
                    "{label_name}: Open button misplaced ({open_bounds:?})"
                ));
            }
            let cta =
                ui::reading::cta_fill(&start.prev.theme, iced::widget::button::Status::Active)
                    .into_rgba8();
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0u32, u32::MAX, 0u32);
            for py in 1050..1400 {
                for px in 0..1920 {
                    let p = img.get_pixel(px, py).0;
                    if rgb_near([p[0], p[1], p[2]], [cta[0], cta[1], cta[2]], 8) {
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
                    "{label_name}: bottom Open CTA too small ({pill_w:.1}×{pill_h:.1}pt)"
                ));
            }
        } else {
            failures.push(format!("{label_name}: Open button missing"));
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
    assert_eq!(
        prev_store::recents::Recents::default_path(),
        prev_store::paths::state_dir().map(|d| d.join("recents.toml"))
    );
    let dir = crate::app::test_folder();
    let store_path = dir.path().join("recents.toml");
    let files = [
        (dir.path().join("essay-1.pdf"), &b"pdf1"[..]),
        (dir.path().join("notes-2.md"), &b"# Notes"[..]),
        (dir.path().join("lab-3.png"), &b"png3"[..]),
    ];
    let store = prev_store::recents::Recents::new(Some(store_path.clone()));
    for (path, bytes) in &files {
        std::fs::write(path, bytes).unwrap();
        store.note(path).unwrap();
    }
    let persisted = prev_store::recents::Recents::new(Some(store_path)).list();
    let (merged, restored) =
        prev_store::recents::Recents::merge_with_live(Vec::new(), persisted.clone());
    assert_eq!((merged.len(), restored.len()), (3, 3));
    assert_eq!(merged[0].file_name().unwrap(), "lab-3.png");

    std::fs::remove_file(&files[1].0).unwrap();
    {
        let menu = prev::recents_macos::open_recent_menu_paths(Vec::new(), persisted);
        assert_eq!(
            menu.iter()
                .map(|p| p.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            ["lab-3.png", "essay-1.pdf"]
        );
    }
}

#[test]
fn ui_invariant_pdf_more_menu_has_right_inset_and_markdown_split_table_has_no_phantom_scrollbar() {
    let mut pdf = fixture(1000.);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    let img = reading_image(&mut pdf, false);
    assert!(
        !(1992..2000).any(|px| img.get_pixel(px, 240).0 == [255, 255, 255, 255]),
        "PDF ⋯ menu touches the right window edge instead of keeping an 8 pt margin"
    );
    pdf.frame(TITLE_BAR, Size::new(420., 680.), false);
    pdf.settle(vec![]);
    let settings_lbl = label_bounds(&mut pdf, &prev::fl!("menu-settings"))
        .expect("PDF ⋯ Settings… row missing at 420 pt");
    assert!(settings_lbl.x >= 0.0 && settings_lbl.x + settings_lbl.width <= 420.0);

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
    let o = ui::Scheme::of(&md.prev.theme).outline.into_rgba8();
    let outline_bar_rows = (200..1340)
        .filter(|&py| {
            (1080..2040)
                .filter(|&px| {
                    let p = split_img.get_pixel(px, py).0;
                    rgb_near([p[0], p[1], p[2]], [o[0], o[1], o[2]], 3)
                })
                .count()
                >= 200
        })
        .count();
    assert!(
        outline_bar_rows < 8,
        "phantom horizontal table scrollbar ({outline_bar_rows} rows)"
    );
}

#[test]
fn ui_invariant_cove_10_1_data_safety_regressions() {
    use prev::markdown::{LeaveChoice, MarkdownWindow};
    use prev_pdf::engine::Engine;
    use prev_store::atomic::FileIdentity;
    use prev_store::paths::canonical;

    // 1. Return at end of Markdown without trailing newline marks dirty.
    let dir = crate::app::test_folder();
    let path_a = dir.path().join("grade-a.md");
    let path_b = dir.path().join("grade-b.md");
    std::fs::write(&path_a, "Grade B").unwrap();
    std::fs::write(&path_b, "# Student B\nOriginal B").unwrap();
    let (mut md, _) = MarkdownWindow::open(path_a.clone());
    let _ = md.update(M::Loaded(Ok((
        "Grade B".into(),
        FileIdentity::of_path(&path_a).unwrap(),
    ))));
    assert!(!md.has_unsaved_edits());
    let _ = md.update(M::ToggleEdit);
    let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Move(
        iced::widget::text_editor::Motion::DocumentEnd,
    )));
    let _ = md.update(M::EditAction(iced::widget::text_editor::Action::Edit(
        iced::widget::text_editor::Edit::Enter,
    )));
    assert!(md.has_unsaved_edits());

    // 2. Save as Copy refuses original path and symlink alias.
    std::fs::write(&path_a, "teacher's replacement").unwrap();
    let alias_a = dir.path().join("alias-a.md");
    std::os::unix::fs::symlink(&path_a, &alias_a).unwrap();
    let _ = md.update(M::SaveAsCopyChosen(Ok(Some(path_a.clone()))));
    assert_eq!(
        std::fs::read_to_string(&path_a).unwrap(),
        "teacher's replacement"
    );
    {
        let _ = md.update(M::SaveAsCopyChosen(Ok(Some(alias_a))));
        assert_eq!(
            std::fs::read_to_string(&path_a).unwrap(),
            "teacher's replacement"
        );
    }

    // 3. Edited Markdown after Done waits for save before Share.
    let _ = md.update(M::ToggleEdit);
    assert!(md.has_unsaved_edits());
    {
        let status = md.share_status();
        assert!(!status.permits(true) && status.waits_for_save(true));
    }

    // 4. Dirty link navigation / Back keeps original path until resolved; Don't Save clears buffer.
    let _ = md.update(M::LinkClicked("grade-b.md".into()));
    assert_eq!(canonical(md.path()), canonical(&path_a));
    let _ = md.update(M::LeaveDecision(LeaveChoice::DontSave));
    assert_eq!(canonical(md.path()), canonical(&path_b));
    assert!(!md.has_unsaved_edits());
    let _ = md.update(M::FileLoaded(
        1,
        path_b.clone(),
        Ok((
            "# Student B\nOriginal B".into(),
            FileIdentity::of_path(&path_b).unwrap(),
        )),
    ));
    let _ = md.update(M::ToggleEdit);
    md_insert(&mut md, "!");
    let _ = md.update(M::ToggleEdit);
    assert!(md.has_unsaved_edits());
    let _ = md.update(M::Back);
    assert_eq!(canonical(md.path()), canonical(&path_b));

    // 4b. Failed destination after Don't Save clears previous content and blocks Export.
    let _ = md.update(M::LinkClicked("missing-student-c.md".into()));
    let _ = md.update(M::LeaveDecision(LeaveChoice::DontSave));
    let _ = md.update(M::FileLoaded(
        2,
        dir.path().join("missing-student-c.md"),
        Err("No such file".into()),
    ));
    assert!(!md.has_content());
    let _ = md.update(M::Export);
    assert!(!md.export_open());

    // 4c. First grade typed into zero-byte Markdown in Source mode is immediately exportable.
    let empty_path = dir.path().join("empty-grade.md");
    std::fs::write(&empty_path, "").unwrap();
    let (mut empty_md, _) = MarkdownWindow::open(empty_path.clone());
    let _ = empty_md.update(M::Loaded(Ok((
        String::new(),
        FileIdentity::of_path(&empty_path).unwrap(),
    ))));
    assert!(!empty_md.has_content());
    let _ = empty_md.update(M::ToggleEdit);
    md_insert(&mut empty_md, "Grade B+");
    assert!(empty_md.has_content());
    let _ = empty_md.update(M::Export);
    assert!(empty_md.export_open());

    // 4d. Failed background reload while dirty preserves edits, content, and Close prompt.
    let reload_path = dir.path().join("grade-reload.md");
    std::fs::write(&reload_path, "# Essay\n\nOriginal.\n").unwrap();
    let (mut reload_md, _) = MarkdownWindow::open(reload_path.clone());
    let _ = reload_md.update(M::Loaded(Ok((
        "# Essay\n\nOriginal.\n".into(),
        FileIdentity::of_path(&reload_path).unwrap(),
    ))));
    let _ = reload_md.update(M::ToggleEdit);
    md_insert(&mut reload_md, "Grade B+ ");
    assert!(reload_md.has_unsaved_edits());
    let _ = reload_md.update(M::FileLoaded(
        0,
        reload_path,
        Err("File temporarily missing".into()),
    ));
    assert!(reload_md.has_unsaved_edits() && reload_md.has_content() && !reload_md.request_close());

    // 5. Off-screen page-12 note rapid recolor coalesces so final Coral wins on reopened disk file.
    let coral = prev_pdf::annotation::Rgb::from_rgb8(0xEE, 0x6A, 0x4D);
    let sky_blue = prev_pdf::annotation::Rgb::from_rgb8(0x3B, 0x8F, 0xF0);
    let mut pdf_app = App::open_with(
        "Notes12.pdf",
        |path| {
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
            note.style.color = Some(coral);
            doc.add_annotation(11, &note, None).unwrap();
            std::fs::write(path, doc.save().unwrap()).unwrap();
        },
        held,
    );
    pdf_app.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut pdf_app);
    pdf_app.send_pdf(P::ShowSidebar(Some(pdf_window::Sidebar::Notes)));
    finish(&mut pdf_app);
    let t1 = pdf_app.prev.update(Message::Pdf(
        pdf_app.doc(),
        P::SetNoteColor(11, "far-note".into(), sky_blue),
    ));
    assert_ne!(pdf_app.pdf().save_state(), prev::saving::SaveState::Saved);
    assert!(!pdf_app.pdf().share_status().permits(true));
    let t2 = pdf_app.prev.update(Message::Pdf(
        pdf_app.doc(),
        P::SetNoteColor(11, "far-note".into(), coral),
    ));
    pdf_app.absorb(iced::Task::batch([t1, t2]));
    let doc_id = pdf_app.doc();
    let save_task = pdf_app.prev.pdf_mut(doc_id).unwrap().save_everything();
    pdf_app.absorb(save_task.map(move |m| Message::Pdf(doc_id, m)));
    finish(&mut pdf_app);
    let reopened = prev_pdf::mupdf_engine::MupdfEngine
        .open(pdf_app.pdf().path())
        .unwrap();
    let saved_note = reopened
        .annotations(11)
        .unwrap()
        .into_iter()
        .find(|a| a.id == "far-note")
        .unwrap();
    assert_eq!(
        saved_note.style.color.map(|c| c.channels()),
        Some(coral.channels())
    );
}

#[test]
fn ui_invariant_reading_chrome_propagates_selected_color_choice() {
    for dark in [false, true] {
        let cove = cove_theme(dark);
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
        assert_ne!(ui::reading::accent(&cove), ui::reading::accent(&blue));
        assert_ne!(ui::reading::accent(&blue), ui::reading::accent(&green));
        assert_ne!(
            ui::reading::cta_fill(&cove, iced::widget::button::Status::Active),
            ui::reading::cta_fill(&blue, iced::widget::button::Status::Active),
        );
        assert_ne!(
            ui::reading::active_ink(&cove),
            ui::reading::active_ink(&blue)
        );
    }
}

#[test]
fn ui_invariant_markup_more_menu_centers_rows_collapsed_and_expanded() {
    let mut pdf = fixture(960.);
    pdf.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Overflow(Some(pdf_window::Bar::Markup)),
    ]);
    assert!(label_bounds(&mut pdf, &prev::fl!("markup-more-extras")).is_some());
    assert!(label_bounds(&mut pdf, &prev::fl!("menu-settings")).is_some());
    assert!(label_bounds(&mut pdf, &prev::fl!("markup-shape-star")).is_none());
    pdf.send_pdf(P::MarkupExtras(ui::reading::cascade::Event::Pin(None)));
    for key in [
        prev::fl!("markup-shape-star"),
        prev::fl!("markup-shape-polygon"),
        prev::fl!("markup-shape-speech-bubble"),
        prev::fl!("markup-shape-loupe"),
        prev::fl!("markup-shape-mask"),
    ] {
        assert!(label_bounds(&mut pdf, &key).is_some(), "missing '{key}'");
    }
}

#[test]
fn ui_invariant_markdown_pan_history_word_context_and_edit_close_safety() {
    let mut md = markdown_app(1000.);
    let sibling = md._dir.path().join("linked.md");
    std::fs::write(&sibling, "# Linked Page\n\nSecond document body.\n").unwrap();
    let doc_id = md.doc();
    let original_path = md.prev.markdown_mut(doc_id).unwrap().path().to_path_buf();

    md.send(Message::Markdown(doc_id, M::TogglePan));
    for (msg, expected) in [
        (M::LinkClicked("linked.md".into()), &sibling),
        (M::Back, &original_path),
        (M::Forward, &sibling),
    ] {
        md.deliver(vec![Message::Markdown(doc_id, msg)]);
        finish(&mut md);
        assert_eq!(
            prev_store::paths::canonical(md.prev.markdown_mut(doc_id).unwrap().path()),
            prev_store::paths::canonical(expected)
        );
    }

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
            .any(|(t, _)| t.contains("Search “Second”"))
    );
    assert!(
        !word_menu
            .texts
            .iter()
            .any(|(t, _)| t == &prev::fl!("reading-copy-all-markdown"))
    );

    md.send(Message::Markdown(
        doc_id,
        M::Context(Some(iced::Point::new(300., 220.))),
    ));
    assert!(label_bounds(&mut md, &prev::fl!("reading-copy-all-markdown")).is_some());
    md.deliver(vec![
        Message::Markdown(doc_id, M::Context(None)),
        Message::Markdown(doc_id, M::ToggleEdit),
    ]);
    md.send(Message::Markdown(
        doc_id,
        M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    ));
    assert!(md.prev.markdown_mut(doc_id).unwrap().has_unsaved_edits());
    assert!(!md.prev.markdown_mut(doc_id).unwrap().request_close());
    assert!(
        inspect_geometry(&mut md)
            .texts
            .iter()
            .any(|(t, _)| t.contains("Do you want to save"))
    );
}

#[test]
fn ui_invariant_pdf_drag_combine_momentum_gate_and_cursor_anchored_zoom() {
    use prev::pdf::viewer::{PdfMessage, Zoom};

    // 1. Trackpad momentum & mid-scroll Command press never zoom (PDF + Photo).
    let mut gate = winit::platform::pinch::ScrollZoomGate::default();
    for (touch, mom, cmd, want) in [
        (1, 0, false, false),
        (4, 0, true, false),
        (8, 0, true, false),
        (0, 1, true, false),
        (0, 4, true, false),
        (0, 8, true, false),
        (1, 0, true, true),
        (0, 0, true, true),
    ] {
        assert_eq!(gate.allows_command_zoom(touch, mom, cmd), want);
    }

    let check_momentum = |app: &mut App, label: &str, zoom: fn(&mut App) -> f32| {
        let before = zoom(app);
        let pt = iced::Point::new(500., 360.);
        app.pointer = mouse::Cursor::Available(pt);
        winit::platform::pinch::set_wheel_zoom_allowed(false);
        app.settle(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: pt }),
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 18.0 },
            }),
        ]);
        winit::platform::pinch::set_wheel_zoom_allowed(true);
        assert!((zoom(app) - before).abs() < 1e-4, "momentum zoomed {label}");
        app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: 9.0 },
        })]);
        assert!(
            zoom(app) > before * 1.05,
            "allowed Command-scroll did not zoom {label}"
        );
    };
    check_momentum(&mut fixture(1000.), "PDF", |a| a.viewer().layout.zoom);
    check_momentum(&mut photo_app(1000.), "Photo", |a| {
        let id = a.doc();
        a.prev.images_mut(id).unwrap().zoom()
    });

    // 2. Command-scroll zoom stays centered while page fits, then locks onto the cursor despite stale CanvasView.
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
    let anchor = (
        page0.x + page0.width * 0.80 - initial_view.x,
        page0.y + page0.height * 0.30 - initial_view.y,
    );
    let fits = |v: &prev::pdf::viewer::PdfViewer| v.layout.content.width <= v.view.width + 0.01;
    assert!(fits(viewer));
    let mut held_pt = None;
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
        let v = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
        let page = v.layout.page_area(0).unwrap();
        if fits(v) {
            let want_x = (v.view.width - prev::pdf::layout::BAR_RESERVE - page.width) / 2.0;
            assert!(
                (page.x - v.view.x - want_x).abs() <= 0.5,
                "tick {tick}: page drifted off center"
            );
        } else if fitted {
            held_pt = v
                .layout
                .to_page(0, v.view.x + anchor.0, v.view.y + anchor.1);
        }
    }
    let v = zpdf.prev.pdf_mut(doc_id).unwrap().viewer().unwrap();
    assert!(v.layout.content.width > v.view.width + 50.0);
    let (fx, fy) = v
        .layout
        .to_document(0, held_pt.expect("crossed viewport width"))
        .unwrap();
    assert!(((fx - v.view.x) - anchor.0).abs() <= 1.0 && ((fy - v.view.y) - anchor.1).abs() <= 1.0);

    // Photo cursor-anchored zoom across rapid unsettled ticks with stale ViewChanged.
    let mut zphoto = photo_app(1000.);
    let pdoc = zphoto.doc();
    let img = zphoto.prev.images_mut(pdoc).unwrap();
    let stale = I::Canvas(prev::image::canvas::CanvasEvent::ViewChanged {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 646.0,
    });
    let _ = img.update(stale.clone());
    let before_p = img.placement().unwrap();
    let anchor_img = (
        before_p.image.x + before_p.image.width * 0.72,
        before_p.image.y + before_p.image.height * 0.30,
    );
    // Each axis starts following the pointer at its own fit boundary.
    // This photo fills the height first, with a 24 pt inset on both axes.
    let target_frac = ((anchor_img.0 - 24.) / 952., (anchor_img.1 - 24.) / 598.);
    for _ in 0..12 {
        let _ = img.update(I::Canvas(prev::image::canvas::CanvasEvent::ZoomBy {
            factor: 1.15,
            anchor: anchor_img,
        }));
        let _ = img.update(stale.clone());
    }
    let after_p = img.placement().unwrap();
    let (ax, ay) = prev::image::view::fraction_to_content(&after_p, target_frac);
    let (vx, vy, vw, vh) = img.view_rect();
    assert!(after_p.content.0 > vw + 50.0 && after_p.content.1 > vh + 50.0);
    assert!(((ax - vx) - anchor_img.0).abs() <= 1.0 && ((ay - vy) - anchor_img.1).abs() <= 1.0);

    // 3. Dragging a PDF onto Combine Files highlights it and appends the PDF.
    let mut cpdf = fixture(1000.);
    let cid = cpdf.id;
    cpdf.prev.windows.get_mut(&cid).unwrap().surface = Some(9901);
    let extra = cpdf._dir.path().join("ExtraDrop.pdf");
    numbered_packet(&extra, &[(612, 792); 2]);
    let open = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(open);
    finish(&mut cpdf);
    let initial = cpdf.prev.combine_dialog.as_ref().unwrap().entries.len();
    let _ = cpdf.prev.update(Message::External(crate::External::Drag(
        prev::dnd::DragEvent::Entered {
            surface: 9901,
            x: 500.0,
            y: 350.0,
            accepted: true,
        },
    )));
    assert!(cpdf.prev.combine_dialog.as_ref().unwrap().drag_hover);
    let drop_task = drop_on_combine(
        &mut cpdf,
        9901,
        prev::dnd::URI_LIST_MIME,
        prev::drag::uri_list(&extra),
    );
    cpdf.absorb(drop_task);
    finish(&mut cpdf);
    assert_eq!(
        cpdf.prev.combine_dialog.as_ref().unwrap().entries.len(),
        initial + 1
    );
}

#[test]
fn ui_invariant_search_tips_pan_and_combine_drop_safety() {
    use prev::ui::reading as bar;
    use prev_pdf::engine::Engine;

    // 1. Search selection contrast & inline ClearSearch visibility.
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let style = bar::search_input_style(
            &theme,
            iced::widget::text_input::Status::Focused { is_hovered: false },
        );
        let f = bar::field(&theme);
        let delta = (style.selection.r - f.r).abs()
            + (style.selection.g - f.g).abs()
            + (style.selection.b - f.b).abs();
        assert!(style.selection.a >= 0.25 && delta > 0.15);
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
    assert!(find_clear_x(&mut spdf).is_none());
    spdf.send_pdf(P::Viewer(prev::pdf::viewer::PdfMessage::SearchChanged(
        "zzzzzzz".into(),
    )));
    let clear_x = find_clear_x(&mut spdf).expect("ClearSearch visible");
    toolbar_click(&mut spdf, iced::Point::new(clear_x, 27.));
    assert!(
        spdf.pdf().viewer().unwrap().search.query.is_empty() && find_clear_x(&mut spdf).is_none()
    );

    // 2. Cove Tips single-column layout fits window height.
    spdf.frame(TITLE_BAR, Size::new(1100., 800.), false);
    spdf.send_pdf_batch(vec![P::Tips(true), P::MoreTips(true)]);
    let reading_hdr = label_bounds(&mut spdf, &prev::fl!("tips-group-reading")).unwrap();
    let pages_hdr = label_bounds(&mut spdf, &prev::fl!("tips-group-pages")).unwrap();
    assert!((pages_hdr.x - reading_hdr.x).abs() <= 2.0 && pages_hdr.y > reading_hdr.y);
    let done = label_bounds(&mut spdf, "Done").unwrap();
    let title = label_bounds(&mut spdf, &prev::fl!("reading-tips")).unwrap();
    assert!(done.y - title.y <= 640.0);
    spdf.send_pdf(P::Tips(false));

    // 3. Combine Files defers Save until in-flight drops finish probing, preserves drop order, and accepts raw PDF bytes.
    let mut cpdf = fixture(1000.);
    let cid = cpdf.id;
    cpdf.prev.windows.get_mut(&cid).unwrap().surface = Some(9902);
    let first12 = cpdf._dir.path().join("Twelve.pdf");
    let raw2 = cpdf._dir.path().join("RawTwo.pdf");
    let out14 = cpdf._dir.path().join("Combined14.pdf");
    let drop_first = cpdf._dir.path().join("First301.pdf");
    let drop_second = cpdf._dir.path().join("Second401.pdf");
    numbered_packet(&first12, &[(612, 792); 12]);
    numbered_packet(&raw2, &[(612, 792); 2]);
    numbered_packet(&drop_first, &[(301, 400)]);
    numbered_packet(&drop_second, &[(401, 400)]);
    let raw_bytes = std::fs::read(&raw2).unwrap();

    let open = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(open);
    finish(&mut cpdf);
    let dialog_id = cpdf.prev.combine_dialog.as_ref().unwrap().id;
    let _ = cpdf.prev.update(Message::Combine(
        crate::app::combine_ui::CombineMessage::Remove(0),
    ));
    let load12 = cpdf.prev.update(Message::Combine(
        crate::app::combine_ui::CombineMessage::FilesPicked(dialog_id, Ok(vec![first12])),
    ));
    cpdf.absorb(load12);
    finish(&mut cpdf);
    assert_eq!(cpdf.prev.combine_dialog.as_ref().unwrap().total_pages(), 12);

    let probe1 = drop_on_combine(
        &mut cpdf,
        9902,
        prev::dnd::URI_LIST_MIME,
        prev::drag::uri_list(&drop_first),
    );
    let probe2 = drop_on_combine(
        &mut cpdf,
        9902,
        prev::dnd::URI_LIST_MIME,
        prev::drag::uri_list(&drop_second),
    );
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
            .is_some()
            && !out14.exists()
    );
    cpdf.absorb(probe2);
    finish(&mut cpdf);
    assert!(!out14.exists());
    cpdf.absorb(probe1);
    finish(&mut cpdf);
    let saved_doc = prev_pdf::mupdf_engine::MupdfEngine.open(&out14).unwrap();
    assert_eq!(saved_doc.page_count().unwrap(), 14);
    assert_eq!(
        (
            saved_doc.page_size(12).unwrap().width.round() as u32,
            saved_doc.page_size(13).unwrap().width.round() as u32
        ),
        (301, 401)
    );

    let reopen = cpdf.prev.open_combine_dialog(cid);
    cpdf.absorb(reopen);
    finish(&mut cpdf);
    let before_pages = cpdf.prev.combine_dialog.as_ref().unwrap().total_pages();
    let raw_drop = drop_on_combine(&mut cpdf, 9902, "application/pdf", raw_bytes);
    cpdf.absorb(raw_drop);
    finish(&mut cpdf);
    assert_eq!(
        cpdf.prev.combine_dialog.as_ref().unwrap().total_pages(),
        before_pages + 2
    );
    let _ = drop_on_combine(&mut cpdf, 9902, "text/plain", b"not a pdf".to_vec());
    assert!(cpdf.prev.combine_dialog.as_ref().unwrap().error.is_some());

    // 4. Markdown Ctrl+Command never engages Pan Hand; Escape closes Tips without clearing selection.
    let mut md = markdown_app(1000.);
    md.frame(TITLE_BAR, Size::new(1000., 680.), false);
    md.settle(vec![]);
    md.pass(&[Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::CTRL | Modifiers::LOGO,
    ))]);
    let md_doc = md.doc();
    assert!(!md.prev.markdown_mut(md_doc).unwrap().is_command_panning());
    md.deliver(vec![
        Message::Markdown(
            md_doc,
            M::RightClickWord {
                block: 0,
                offset: 1,
                plain: "First paragraph".into(),
            },
        ),
        Message::Markdown(md_doc, M::Tips(true)),
    ]);
    md.settle(vec![]);
    assert!(md.prev.markdown_mut(md_doc).unwrap().tips_open());
    md.shortcut(Action::Escape);
    assert!(
        !md.prev.markdown_mut(md_doc).unwrap().tips_open()
            && md.prev.markdown_mut(md_doc).unwrap().has_selection()
    );
}

fn render_with_theme(app: &mut App, theme: Theme, out: &Path, name: &str) {
    let (pw, ph, rgba) = render_app_rgba(app, theme);
    ::image::RgbaImage::from_raw(pw, ph, rgba)
        .unwrap()
        .save(out.join(name))
        .unwrap();
}

/// Every document format and Start screen keeps an exact 54 pt top bar with
/// the macOS traffic-light zone clear, Customize Markup centers Done, and
/// Markdown Code Block Copy centers its icon + text in Light and Dark.
#[test]
fn ui_invariant_every_format_keeps_54pt_bar_clear_for_traffic_lights_and_centers_customize_done() {
    use pdf_window::Bar;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let cove_light = cove_theme(false);

    let assert_bar_clear = |app: &mut App, name: &str, expected: &str| {
        let lbl =
            label_bounds(app, expected).unwrap_or_else(|| panic!("{name}: missing {expected:?}"));
        let cy = lbl.y + lbl.height / 2.0;
        assert!(
            (10.0..=44.0).contains(&cy) && lbl.x >= 82.0,
            "{name}: {lbl:?}"
        );
        let (pw, ph, rgba) = render_app_rgba(app, cove_light.clone());
        let bg = [rgba[0], rgba[1], rgba[2]];
        let ink_px = (28..80usize.min(ph as usize))
            .flat_map(|y| (36..158usize.min(pw as usize)).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let i = (y * pw as usize + x) * 4;
                (0..3)
                    .map(|c| (rgba[i + c] as i32 - bg[c] as i32).abs())
                    .sum::<i32>()
                    > 25
            })
            .count();
        assert_eq!(
            ink_px, 0,
            "{name}: {ink_px} non-paper pixels in traffic-light zone"
        );
    };

    let mut pdf = fixture(1000.);
    pdf.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut pdf);
    for (name, mut app, lbl) in [
        ("Start Recents", start_app(960., true), "Cove"),
        ("Start Empty", start_app(960., false), "Cove"),
        (
            "Markdown",
            markdown_app(1040.),
            "Latin Vocabulary Weeks 01-08.md",
        ),
        ("Photo", photo_app(1040.), "lab-bench.png"),
        ("SVG", svg_app(1040.), "cove-mark.svg"),
    ] {
        assert_bar_clear(&mut app, name, lbl);
    }
    assert_bar_clear(&mut pdf, "PDF", "Coastal survey.pdf");

    // Customize Markup Toolbar: Done label vertically centered inside coral pill + tools & settings shown.
    pdf.send_pdf_batch(vec![P::ToggleMarkupBar, P::Overflow(Some(Bar::Main))]);
    finish(&mut pdf);
    let menu_item = label_bounds(&mut pdf, &prev::fl!("toolbar-customize")).unwrap();
    toolbar_click(&mut pdf, menu_item.center());
    finish(&mut pdf);
    let done_lbl = label_bounds(&mut pdf, &prev::fl!("toolbar-done")).unwrap();
    let (pw, ph, rgba) = render_app_rgba(&mut pdf, cove_light);
    let sx = ((done_lbl.x + done_lbl.width / 2.0) * 2.0).round() as usize;
    let y0 = ((done_lbl.y - 20.0).max(0.0) * 2.0) as usize;
    let y1 = (((done_lbl.y + done_lbl.height + 24.0) * 2.0) as usize).min(ph as usize);
    let coral_ys: Vec<usize> = (y0..y1)
        .filter(|&y| {
            let i = (y * pw as usize + sx) * 4;
            rgba[i] as i32 - rgba[i + 2] as i32 > 60
        })
        .collect();
    let (&pill_top, &pill_bot) = (coral_ys.first().unwrap(), coral_ys.last().unwrap());
    assert!(pill_bot > pill_top + 20);
    assert!(
        ((pill_top + pill_bot) as f32 / 4.0 - (done_lbl.y + done_lbl.height / 2.0)).abs() <= 2.0
    );
    assert!(label_bounds(&mut pdf, "Pen").is_some());
    assert!(
        label_bounds(&mut pdf, &prev::fl!("markup-section-tools")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-section-tool-settings")).is_some()
            && label_bounds(&mut pdf, &prev::fl!("markup-all-tools-on-bar")).is_none()
    );

    // Markdown Code Block Copy button centers icon + text in Cream Light and Espresso Dark.
    let mut code_md = App::open_with(
        "Snippet.md",
        |path| {
            std::fs::write(
                path,
                "# Field Notes\n\n```rust\nlet tide = 1.42;\nprintln!(\"{tide}\");\n```\n",
            )
            .unwrap()
        },
        held,
    );
    code_md.frame(TITLE_BAR, Size::new(960., 640.), false);
    finish(&mut code_md);
    code_md.send_markdown(M::HoverCode(Some(0)));
    for dark in [false, true] {
        let copy_lbl = label_bounds(&mut code_md, &prev::fl!("reading-copy")).unwrap();
        let (cw, ch, crgba) = render_app_rgba(&mut code_md, cove_theme(dark));
        let fill_x =
            (((copy_lbl.x + copy_lbl.width + 4.0) * 2.0).round() as usize).min(cw as usize - 1);
        let fill_y = ((copy_lbl.center_y() * 2.0).round() as usize).min(ch as usize - 1);
        let fi = (fill_y * cw as usize + fill_x) * 4;
        let fill = [crgba[fi], crgba[fi + 1], crgba[fi + 2]];
        let is_fill = |px: usize, py: usize| {
            let idx = (py * cw as usize + px) * 4;
            (0..3)
                .map(|c| (crgba[idx + c] as i32 - fill[c] as i32).abs())
                .sum::<i32>()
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
        let x0 = ((copy_lbl.x - 16.0).max(0.0) * 2.0) as usize;
        let x1 = (((copy_lbl.x + copy_lbl.width + 2.0) * 2.0) as usize).min(cw as usize);
        let (mut ink_top, mut ink_bot) = (btn_bot, btn_top);
        for py in (btn_top + 2)..btn_bot.saturating_sub(1) {
            if (x0..x1).any(|px| !is_fill(px, py)) {
                ink_top = ink_top.min(py);
                ink_bot = ink_bot.max(py);
            }
        }
        assert!(ink_bot > ink_top);
        assert!(((btn_top + btn_bot) as f32 / 4.0 - (ink_top + ink_bot) as f32 / 4.0).abs() <= 1.5);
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
                page.viewer()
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

/// A group may contain a sequence of related views of the same window.
/// Keep its filter key and renderer together so they cannot drift apart.
struct AuditShot(&'static str, fn(&Path));

const AUDIT_SHOTS: &[AuditShot] = &[
    AuditShot("start", audit_start_and_settings),
    AuditShot("pdf", audit_pdf_reading),
    AuditShot("markup", audit_pdf_markup),
    AuditShot("markdown", audit_markdown),
    AuditShot("photo", audit_photo_and_svg),
    AuditShot("menus", audit_menus_and_drops),
    AuditShot("revert", audit_revert_to),
];

/// Deterministic temporary folder for Inspector audit shots so neither the
/// file path nor its modification timestamp varies across runs.
struct AuditFixtureDir {
    _guard: std::sync::MutexGuard<'static, ()>,
    root: PathBuf,
    docs: PathBuf,
}

impl AuditFixtureDir {
    fn open() -> Self {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join("cove-visual-audit-fixture");
        let _ = std::fs::remove_dir_all(&root);
        let docs = root.join("Documents").join("Field Notes");
        std::fs::create_dir_all(&docs).unwrap();
        Self {
            _guard: guard,
            root,
            docs,
        }
    }

    fn write_with_fixed_mtime(&self, name: &str, write: impl FnOnce(&Path)) -> PathBuf {
        let path = self.docs.join(name);
        write(&path);
        let fixed = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_773_590_400);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(fixed).unwrap();
        path
    }
}

impl Drop for AuditFixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct AuditCtx<'a> {
    out: &'a Path,
    light: Theme,
    dark: Theme,
    next: std::cell::Cell<usize>,
}

impl<'a> AuditCtx<'a> {
    fn new(out: &'a Path, start: usize) -> Self {
        Self {
            out,
            light: cove_theme(false),
            dark: cove_theme(true),
            next: std::cell::Cell::new(start),
        }
    }

    fn slot(&self, suffix: &str) -> String {
        let n = self.next.get();
        self.next.set(n + 1);
        format!("{n:02}-{suffix}.png")
    }

    fn one(&self, app: &mut App, theme: Theme, suffix: &str) {
        let name = self.slot(suffix);
        render_with_theme(app, theme, self.out, &name);
    }

    fn light(&self, app: &mut App, stem: &str) {
        self.one(app, self.light.clone(), &format!("{stem}-light"));
    }

    fn dark(&self, app: &mut App, stem: &str) {
        self.one(app, self.dark.clone(), &format!("{stem}-dark"));
    }

    fn both(&self, app: &mut App, stem: &str) {
        self.light(app, stem);
        self.dark(app, stem);
    }
}

/// Curated 98-view full-window 2× Retina standing visual audit
/// covering every Cove surface, mode, sidebar, popover, and Settings tab.
/// Driven by `tools/ui-visual-audit.zsh`.
#[test]
#[ignore = "driven by tools/ui-visual-audit.zsh to write the full-window visual contact sheet"]
fn ui_audit_contact_sheet() {
    let out = PathBuf::from(std::env::var_os("PREV_UI_AUDIT_OUT").expect("PREV_UI_AUDIT_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    ui::motion::set_reduced(true);
    load_ui_fonts();

    let raw = std::env::var("PREV_UI_AUDIT_FILTER")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let filters: Vec<_> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let all = filters.is_empty() || filters.contains(&"all");
    if !all {
        let groups: Vec<_> = AUDIT_SHOTS.iter().map(|shot| shot.0).collect();
        let unmatched: Vec<_> = filters
            .iter()
            .copied()
            .filter(|needle| !groups.iter().any(|group| group.contains(needle)))
            .collect();
        assert!(
            unmatched.is_empty(),
            "PREV_UI_AUDIT_FILTER had unmatched filter(s): {}; available: {}",
            unmatched.join(", "),
            groups.join(", ")
        );
    }
    for AuditShot(group, render) in AUDIT_SHOTS {
        if all || filters.iter().any(|needle| group.contains(needle)) {
            render(&out);
        }
    }
}

const CREAM_DIAGRAM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"><rect width="600" height="400" fill="#faf3e3"/><circle cx="150" cy="200" r="60" fill="none" stroke="#3a3a3a" stroke-width="6"/><path d="M210 200 H390" stroke="#b8573b" stroke-width="6"/><rect x="390" y="150" width="120" height="100" rx="12" fill="none" stroke="#3a3a3a" stroke-width="6"/></svg>"##;
const WHITE_ICON_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><circle cx="100" cy="100" r="60" fill="none" stroke="#ffffff" stroke-width="14"/></svg>"##;

fn svg_with_bytes(name: &str, bytes: &[u8], width: f32) -> App {
    // Open the SVG itself. A placeholder PNG would turn this single-document
    // fixture into a two-file folder with an extra navigation bar.
    let mut app = App::open_with(name, |path| std::fs::write(path, bytes).unwrap(), held);
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn audit_start_and_settings(out: &Path) {
    use prev_store::settings::{ColorChoice, StartView};
    use settings_view::SettingsTab as Tab;
    let ctx = AuditCtx::new(out, 1);

    // Start Grid & List with deterministic folder path and thumbnails
    let mut start = start_app(1100., false);
    let folder = start._dir.path().join("Documents").join("Field Notes");
    std::fs::create_dir_all(&folder).unwrap();
    let pdf_path = folder.join("Coastal survey.pdf");
    if let Some(src) = std::env::var_os("PREV_READING_FIXTURE") {
        let _ = std::fs::copy(src, &pdf_path);
    } else {
        numbered_packet(&pdf_path, &[(612, 792); 4]);
    }
    let svg_path = folder.join("Coastal Transect Diagram.svg");
    std::fs::write(&svg_path, CREAM_DIAGRAM_SVG).unwrap();
    let photo_path = folder.join("Bench photo.png");
    ::image::RgbaImage::from_fn(320, 240, |x, y| {
        ::image::Rgba([180 + (x % 60) as u8, 120 + (y % 80) as u8, 90, 255])
    })
    .save(&photo_path)
    .unwrap();
    let notes_path = folder.join("Field Survey Lab Notes.md");
    std::fs::write(&notes_path, NOTES_MD).unwrap();
    start.prev.settings.show_recent_previews = true;
    start.recent(&[pdf_path, svg_path, photo_path, notes_path]);
    for file in &mut start.prev.recent_files {
        file.modified = None;
        if let Some(key) = file.preview.clone()
            && let Some(picture) = start::preview::thumbnail(&file.path)
        {
            start.prev.previews.insert(key, Some(picture));
        }
    }
    start.pointer = mouse::Cursor::Unavailable;
    start.settle(vec![]);
    ctx.both(&mut start, "start-grid");

    for (w, h, full, stem) in [
        (1512., 848., true, "start-fullscreen-1512"),
        (1728., 900., false, "start-wide-1728"),
    ] {
        start.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        start.pointer = mouse::Cursor::Unavailable;
        start.settle(vec![]);
        ctx.light(&mut start, stem);
    }
    start.frame(TITLE_BAR, Size::new(1100., 700.), false);
    start.send(Message::StartView(start.id, StartView::List));
    start.send(Message::StartMove(start.id, start::Move::Down));
    start.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut start, "start-list");

    // Start empty & search selected
    ctx.both(&mut start_app(960., false), "start-empty");
    let mut search = start_app(960., true);
    toolbar_click(&mut search, iced::Point::new(480., 27.));
    type_text_in_app(&mut search, "Latin");
    let Content::Start(s) = &search.window().active_tab().content else {
        unreachable!()
    };
    let field = s.search.clone();
    search.absorb(iced::widget::operation::select_all(field));
    search.settle(vec![]);
    search.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut search, "start-search");

    // Settings Appearance (Cove, System Blue, Custom Yellow) + General/Reading/Shortcuts/Storage
    let mut settings = open_settings_tab(start_app(960., false), Tab::Appearance);
    settings.prev.settings.outside_control = false;
    let deep = PathBuf::from(std::env::var_os("HOME").unwrap())
        .join("Library/Application Support/prev-dev/Grading 2026/Fall term");
    settings.prev.settings.signatures = deep.join("Teaching assistant signatures");
    settings.prev.settings.versions = deep.join("Earlier versions of graded work");
    settings.prev.settings.bookmarks = deep.join("Bookmarks for every course.json");
    settings.prev.reset_storage_drafts();

    settings.prev.settings.set_color_choice(ColorChoice::Cove);
    ctx.both(&mut settings, "settings-appearance-cove");
    settings.prev.settings.set_color_choice(ColorChoice::System);
    let blue = Color::from_rgb8(0x00, 0x7A, 0xFF);
    settings.prev.system_accent = Some(blue);
    ctx.one(
        &mut settings,
        ui::scheme::theme("System Blue".into(), blue, false, false),
        "settings-appearance-system-blue-light",
    );
    settings.prev.system_accent = None;
    settings.prev.settings.set_color_choice(ColorChoice::Custom);
    settings.prev.settings.accent_color = Some("#f9a825".to_owned());
    let yellow = Color::from_rgb8(0xF9, 0xA8, 0x25);
    ctx.one(
        &mut settings,
        ui::scheme::theme("Custom Yellow".into(), yellow, false, false),
        "settings-appearance-custom-yellow-light",
    );
    settings.prev.settings.set_color_choice(ColorChoice::Cove);
    let saved_settings_path = settings.prev.settings_path.take();
    for (tab, stem) in [
        (Tab::General, "settings-general"),
        (Tab::Reading, "settings-reading"),
        (Tab::Shortcuts, "settings-shortcuts"),
        (Tab::Storage, "settings-storage"),
    ] {
        settings.prev.settings_tab = tab;
        settings.settle(vec![]);
        if tab == Tab::Storage {
            settings.prev.settings_path = Some(deep.join("settings.toml"));
        }
        ctx.light(&mut settings, stem);
        settings.prev.settings_path = None;
    }
    settings.prev.settings_path = saved_settings_path;
}

fn audit_pdf_reading(out: &Path) {
    use prev::pdf::layout::ViewMode;
    use prev::pdf::window::laser::Event as L;
    use prev_store::settings::SplitOrientation;
    let ctx = AuditCtx::new(out, 19);

    // Default & Two-page spread
    ctx.both(&mut fixture(1000.), "pdf-default");
    let mut spread = fixture(1280.);
    spread.frame(TITLE_BAR, Size::new(1280., 760.), false);
    spread.send_pdf(P::ModeSelected(pdf_window::ModeChoice(ViewMode::TwoPages)));
    finish(&mut spread);
    ctx.both(&mut spread, "pdf-two-page");

    // Narrow 420, wide 1728, fullscreen 1312 light & 1728 dark
    let mut bars = named_fixture(420., "Week 4 Field Guide.pdf");
    for (w, h, full, dark, suffix) in [
        (420., 700., false, false, "pdf-narrow-420-light"),
        (1728., 900., false, false, "pdf-wide-1728-light"),
        (1312., 848., true, false, "pdf-fullscreen-1312-light"),
        (1728., 1040., true, true, "pdf-fullscreen-1728-dark"),
    ] {
        bars.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        finish(&mut bars);
        ctx.one(&mut bars, cove_theme(dark), suffix);
    }

    // Sidebars (Thumbnails, Contents, Bookmarks, Notes, Search results)
    let mut thumbs = fixture(1100.);
    thumbs.send_pdf(P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)));
    finish(&mut thumbs);
    ctx.light(&mut thumbs, "pdf-thumbnails");
    ctx.light(&mut contents::outlined(fixture(1120.)), "pdf-contents");

    let mut bookmarks = super::bookmark_fixture();
    bookmarks.send_pdf_batch(vec![
        P::ToggleBookmark(0),
        P::ToggleBookmark(1),
        P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)),
    ]);
    bookmarks.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut bookmarks, "pdf-bookmarks");

    let mut notes = super::cove_05_pkg_a::notes();
    notes.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut notes, "pdf-notes-sidebar");

    let mut results = search_results::packet();
    search_results::cached_scan(&mut results);
    search_results::find(&mut results);
    toolbar_click_label(&mut results, "40 of 60");
    finish(&mut results);
    results.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut results, "pdf-search-results");

    // PDF Inspector with deterministic path and modification time
    let fixed_dir = AuditFixtureDir::open();
    let pdf_path = fixed_dir.write_with_fixed_mtime("Coastal survey.pdf", |path| {
        if let Some(src) = std::env::var_os("PREV_READING_FIXTURE") {
            let _ = std::fs::copy(src, path);
        } else {
            numbered_packet(path, &[(612, 792); 12]);
        }
    });
    let mut inspector = App::open_existing(pdf_path, held);
    inspector.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut inspector);
    inspector.send_pdf(P::ToggleInspector);
    finish(&mut inspector);
    inspector.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut inspector, "pdf-inspector");

    // Split View vertical light & horizontal dark
    let mut split = fixture(1100.);
    show_again(&mut split);
    finish(&mut split);
    split.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut split, "pdf-split-vertical");
    split.send_pdf(P::SetSplitOrientation(SplitOrientation::Horizontal));
    finish(&mut split);
    ctx.dark(&mut split, "pdf-split-horizontal");

    // Laser trail light & Laser options + dot wake dark
    let mut laser = fixture(1100.);
    let ldoc = laser.doc();
    let trail = (0..26)
        .map(|i| {
            let t = i as f32 / 25.0;
            iced::Point::new(
                270.0 + t * 390.0,
                310.0 - (t * std::f32::consts::PI * 1.15).sin() * 68.0 + t * 30.0,
            )
        })
        .collect();
    laser
        .prev
        .pdf_mut(ldoc)
        .unwrap()
        .set_laser_demo_trail(trail);
    laser.settle(vec![]);
    ctx.light(&mut laser, "pdf-laser-trail");
    laser.prev.pdf_mut(ldoc).unwrap().set_laser_demo_dot(
        iced::Point::new(560., 320.),
        [
            (506., 336.),
            (520., 330.),
            (535., 325.),
            (548., 322.),
            (560., 320.),
        ]
        .map(|(x, y)| iced::Point::new(x, y))
        .to_vec(),
    );
    laser.send_pdf_batch(vec![P::Laser(L::SetTail(true)), P::Laser(L::Button)]);
    ctx.dark(&mut laser, "pdf-laser-options");

    // PDF More menu
    let mut more = fixture(1100.);
    more.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    more.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut more, "pdf-more");
}

fn audit_pdf_markup(out: &Path) {
    use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
    use prev_store::settings::{EraserMode, MarkupItem};
    let ctx = AuditCtx::new(out, 43);

    let mut pdf = fixture(1040.);
    pdf.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Edit(EditMessage::ToolSetting(
            ToolSetting::EraserMode(EraserMode::Circle),
            true,
        )),
        P::MarkupOption(MarkupItem::Eraser, pdf_window::Menu::EraserOptions, false),
    ]);
    ctx.both(&mut pdf, "pdf-markup-eraser-circle");
    if let Some(directory) = std::env::var_os("COVE_ERASER_AUDIT_FIXTURES") {
        eraser_audit_pages(&PathBuf::from(directory), out, &ctx.light, &ctx.dark);
    }

    pdf.send_pdf(P::Edit(EditMessage::ToolSetting(
        ToolSetting::EraserMode(EraserMode::Object),
        true,
    )));
    ctx.light(&mut pdf, "pdf-markup-eraser-stroke");

    pdf.send_pdf(P::MarkupOption(
        MarkupItem::Pen,
        pdf_window::Menu::PenOptions,
        false,
    ));
    ctx.both(&mut pdf, "pdf-markup-pen");

    pdf.send_pdf(P::OpenColorPicker(
        pdf_window::ColorPalette::Pen,
        prev_pdf::annotation::Rgb::from_rgb8(0xE0, 0x3E, 0x2D),
    ));
    ctx.light(&mut pdf, "pdf-markup-color-picker");

    pdf.send_pdf_batch(vec![
        P::Menu(None),
        P::Overflow(Some(pdf_window::Bar::Main)),
    ]);
    let customize = label_bounds(&mut pdf, &prev::fl!("toolbar-customize"))
        .unwrap()
        .center();
    toolbar_click(&mut pdf, customize);
    finish(&mut pdf);
    pdf.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut pdf, "pdf-customize-markup");

    let mut fs_cust = named_fixture(1512., "Week 4 Field Guide.pdf");
    fs_cust.frame(0., Size::new(1512., 848.), true);
    finish(&mut fs_cust);
    fs_cust.send_pdf(P::Customize(pdf_window::Customize::Open));
    ctx.light(&mut fs_cust, "pdf-customize-toolbar-fullscreen-1512");

    let mut note_pdf = fixture(1100.);
    note_pdf.send_pdf(P::ReadingAddNoteButton);
    toolbar_click(&mut note_pdf, iced::Point::new(500., 360.));
    type_text_in_app(&mut note_pdf, "Good method");
    dispatch_real_escape(&mut note_pdf);
    finish(&mut note_pdf);
    note_pdf.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut note_pdf, "pdf-add-note-armed");

    let mut rename = fixture(1040.);
    rename.send_pdf(P::ToggleNamePopover);
    ctx.light(&mut rename, "pdf-rename-popover");
    rename.send_pdf(P::ToggleNamePopover);
    rename.prev.focused = Some(rename.id);
    rename.send(Message::External(crate::External::Share(
        prev::share_macos::Event::Customize,
    )));
    ctx.light(&mut rename, "pdf-share-customizer");

    ctx.light(&mut with_assistant(1100.), "pdf-assistant-panel");
    let mut tips = fixture(1040.);
    tips.send_pdf(P::Tips(true));
    ctx.light(&mut tips, "pdf-cove-tips");
}

fn audit_markdown(out: &Path) {
    let ctx = AuditCtx::new(out, 57);

    // Markdown reading + Outline
    let mut md = notes_app(1040.);
    md.frame(TITLE_BAR, Size::new(1040., 700.), false);
    md.send_markdown(M::Outline);
    finish(&mut md);
    ctx.both(&mut md, "markdown-reading");

    // Markdown Live Edit Split (fresh buffer per theme so syntax palette matches)
    for (dark, suffix) in [
        (false, "markdown-edit-split-light"),
        (true, "markdown-edit-split-dark"),
    ] {
        let mut edit = notes_app(1080.);
        edit.frame(TITLE_BAR, Size::new(1080., 700.), false);
        edit.send_markdown(M::ToggleEdit);
        edit.send_markdown(M::SetEditPane(prev::markdown::edit::EditPane::Split));
        finish(&mut edit);
        ctx.one(&mut edit, cove_theme(dark), suffix);
    }

    // Offline Mermaid & LaTeX Math
    const MERMAID_MATH: &str = "# Tidal Harmonic Model\n\n\
Compute the semi-diurnal elevation using $M_2$ and $S_2$, keeping field fees ($25) literal.\n\n\
$$h(t) = h_0 + A_1 \\cos(\\omega_1 t - \\phi_1) + A_2 \\cos(\\omega_2 t - \\phi_2)$$\n\n\
```mermaid\nflowchart LR\n    A[Gauge Reading] --> B[Filter Gusts]\n    B --> C[Harmonic Fit]\n    C --> D[Publish Survey]\n```\n";
    let mut mm = App::open_with(
        "Tidal Harmonic Model.md",
        |path| std::fs::write(path, MERMAID_MATH).unwrap(),
        held,
    );
    mm.frame(TITLE_BAR, Size::new(1040., 700.), false);
    finish(&mut mm);
    ctx.both(&mut mm, "markdown-mermaid-math");

    // Split + Laser, narrow 480 bar, More menu, Rename popover
    let mut split = markdown_app(1100.);
    let mdoc = split.doc();
    show_again(&mut split);
    split.shortcut(Action::LaserPointer);
    split.prev.markdown_mut(mdoc).unwrap().laser.set_demo_trail(
        [(260., 290.), (340., 230.), (430., 210.), (515., 250.)]
            .map(|(x, y)| iced::Point::new(x, y))
            .to_vec(),
    );
    split.settle(vec![]);
    ctx.light(&mut split, "markdown-split-laser");

    let mut narrow = markdown_app(480.);
    narrow.frame(TITLE_BAR, Size::new(480., 680.), false);
    narrow.settle(vec![]);
    ctx.light(&mut narrow, "markdown-narrow-480");
    for (w, h, full, stem) in [
        (1512., 848., true, "markdown-fullscreen-1512"),
        (1728., 900., false, "markdown-wide-1728"),
    ] {
        narrow.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        finish(&mut narrow);
        narrow.pointer = mouse::Cursor::Unavailable;
        ctx.light(&mut narrow, stem);
    }

    let mut menus = markdown_app(1040.);
    menus.send_markdown(M::More(true));
    ctx.light(&mut menus, "markdown-more");
    menus.send_markdown(M::More(false));
    menus.send_markdown(M::Name(true));
    ctx.light(&mut menus, "markdown-rename-popover");

    // Live Selection Pill over Markdown text selection
    let mut pill = markdown_app(1040.);
    let img = image_of(&mut pill, &ctx.light);
    let (_, para_y) = markdown_para_band(&img, img.get_pixel(200, 140).0);
    let (start_x, end_x) = (260.0, 580.0);
    mouse_at(
        &mut pill,
        iced::Point::new(start_x, para_y),
        mouse::Event::ButtonPressed(mouse::Button::Left),
    );
    for step in 1..=8 {
        let pos = iced::Point::new(start_x + (step as f32 / 8.0) * (end_x - start_x), para_y);
        mouse_at(&mut pill, pos, mouse::Event::CursorMoved { position: pos });
    }
    mouse_at(
        &mut pill,
        iced::Point::new(end_x, para_y),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    );
    pill.settle(vec![]);
    ctx.both(&mut pill, "selection-pill");
}

/// Keeps `ages` (in seconds) as versions of `path`, oldest first.
fn kept_versions(path: &Path, ages: &[u64]) {
    use prev_store::versions::VersionStore;
    let store = VersionStore::default_location().unwrap();
    let kept: Vec<_> = ages.iter().map(|_| store.keep(path).unwrap()).collect();
    let root = prev_store::paths::locations().unwrap().versions;
    let index = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|folder| folder.path().join("index.toml"))
        .find(|index| {
            std::fs::read_to_string(index).is_ok_and(|text| text.contains(path.to_str().unwrap()))
        })
        .unwrap();
    let mut text = std::fs::read_to_string(&index).unwrap();
    for (version, age) in kept.iter().zip(ages) {
        let now = format!("saved_at = {}\n", version.saved_at);
        let then = format!("saved_at = {}\n", version.saved_at - age);
        text = text.replacen(&now, &then, 1);
    }
    std::fs::write(&index, text).unwrap();
}

/// File ▸ Revert To's list and question, over a PDF and a photo.
fn audit_revert_to(out: &Path) {
    use pdf_window::RevertMessage;
    let ctx = AuditCtx::new(out, 99);
    let list = |app: &mut App| {
        app.shortcut(Action::RevertTo);
        for _ in 0..200 {
            finish(app);
            let document = app.prev.tab(app.doc()).unwrap();
            let Content::Document(document) = &document.content else {
                unreachable!()
            };
            let shown = match (&document.pdf, &document.images) {
                (Some(pdf), _) => pdf.versions_shown(),
                (_, Some(images)) => images.versions_shown(),
                _ => unreachable!(),
            };
            if let Some(versions) = shown {
                return versions.to_vec();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the versions were never listed");
    };
    const DAY: u64 = 86_400;

    let mut pdf = named_fixture(1040., "Week 4 Field Guide.pdf");
    let path = pdf.pdf().path().to_path_buf();
    pdf.pointer = mouse::Cursor::Unavailable;
    list(&mut pdf);
    ctx.light(&mut pdf, "revert-pdf-no-versions");
    pdf.send_pdf(P::Revert(RevertMessage::Cancel));
    let ages = [40 * DAY, 9 * DAY, 8 * DAY, 3 * DAY, DAY, 7200, 1500, 240];
    kept_versions(&path, &ages);
    let versions = list(&mut pdf);
    assert_eq!(versions.len(), ages.len());
    ctx.both(&mut pdf, "revert-pdf-list");
    // Cove's smallest window keeps the title and Cancel in view.
    pdf.frame(TITLE_BAR, Size::new(420., 320.), false);
    finish(&mut pdf);
    ctx.light(&mut pdf, "revert-pdf-list-smallest");
    pdf.frame(TITLE_BAR, Size::new(1040., 700.), false);
    finish(&mut pdf);
    pdf.send_pdf(P::Revert(RevertMessage::Ask(versions[1].clone())));
    ctx.both(&mut pdf, "revert-pdf-question");

    pdf.send_pdf_batch(vec![
        P::Revert(RevertMessage::Cancel),
        P::Revert(RevertMessage::Cancel),
        P::Overflow(Some(pdf_window::Bar::Main)),
    ]);
    pdf.frame(TITLE_BAR, Size::new(1040., 900.), false);
    finish(&mut pdf);
    ctx.light(&mut pdf, "revert-pdf-more");

    let mut photo = photo_app(1040.);
    let doc = photo.doc();
    let shown = photo.prev.images_mut(doc).unwrap().trash_target().unwrap();
    kept_versions(&shown, &ages[4..]);
    photo.pointer = mouse::Cursor::Unavailable;
    list(&mut photo);
    ctx.both(&mut photo, "revert-photo-list");
}

fn audit_photo_and_svg(out: &Path) {
    use prev_store::settings::SplitOrientation;
    let ctx = AuditCtx::new(out, 71);

    // Photo default + filmstrip sidebar
    let mut photos = photo_folder();
    photos.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut photos, "photo-default");

    // Photo Split + Laser & Photo Inspector with deterministic path/mtime
    let mut split = photo_app(1100.);
    let ph_doc = split.doc();
    show_again(&mut split);
    split.shortcut(Action::LaserPointer);
    split.prev.images_mut(ph_doc).unwrap().laser.set_demo_trail(
        [(190., 310.), (280., 250.), (380., 265.), (455., 325.)]
            .map(|(x, y)| iced::Point::new(x, y))
            .to_vec(),
    );
    split.settle(vec![]);
    ctx.light(&mut split, "photo-split-laser");

    let fixed_dir = AuditFixtureDir::open();
    let img_path = fixed_dir.write_with_fixed_mtime("lab-bench.png", |path| {
        ImageFixture::rgba(path, 320, 240, [220, 140, 110, 255]);
    });
    let mut insp = App::open_existing(img_path, held);
    insp.frame(TITLE_BAR, Size::new(1040., 700.), false);
    finish(&mut insp);
    insp.shortcut(Action::Inspector);
    finish(&mut insp);
    insp.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut insp, "photo-inspector");

    // Photo More/Rename + SVG light/dark/split/More
    let mut photo = photo_app(1040.);
    photo.send_image(I::ToggleOverflow);
    ctx.light(&mut photo, "photo-more");
    photo.send_image(I::CloseOverflow);
    photo.send_image(I::Named(true));
    ctx.light(&mut photo, "photo-rename-popover");
    photo.send_image(I::Named(false));
    for (w, h, full, stem) in [
        (1512., 848., true, "photo-fullscreen-1512"),
        (1728., 900., false, "photo-wide-1728"),
    ] {
        photo.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        finish(&mut photo);
        photo.pointer = mouse::Cursor::Unavailable;
        ctx.light(&mut photo, stem);
    }

    let mut photo_markup = photo_app(1040.);
    photo_markup.send_image(I::ToggleMarkup);
    finish(&mut photo_markup);
    assert!(
        photo_markup
            .prev
            .images_mut(photo_markup.doc())
            .unwrap()
            .markup_ready_shown(),
        "photo markup must be ready before capturing audit view"
    );
    photo_markup.pointer = mouse::Cursor::Unavailable;
    ctx.both(&mut photo_markup, "photo-markup-open");
    for (w, h, full, stem) in [
        (1728., 900., false, "photo-markup-open-wide-1728"),
        (1728., 1040., true, "photo-markup-open-fullscreen-1728"),
    ] {
        photo_markup.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        finish(&mut photo_markup);
        photo_markup.pointer = mouse::Cursor::Unavailable;
        ctx.light(&mut photo_markup, stem);
    }

    let mut svg_light = svg_with_bytes("Coastal Transect Diagram.svg", CREAM_DIAGRAM_SVG, 1040.);
    ctx.light(&mut svg_light, "svg-default");
    for (w, h, full, stem) in [
        (1512., 848., true, "svg-fullscreen-1512"),
        (1728., 900., false, "svg-wide-1728"),
    ] {
        svg_light.frame(if full { 0. } else { TITLE_BAR }, Size::new(w, h), full);
        finish(&mut svg_light);
        svg_light.pointer = mouse::Cursor::Unavailable;
        ctx.light(&mut svg_light, stem);
    }
    ctx.dark(
        &mut svg_with_bytes("White icon.svg", WHITE_ICON_SVG, 1040.),
        "svg-default",
    );
    let mut svg_split = svg_app(1040.);
    svg_split.send_image(I::ToggleSplitOrientation(SplitOrientation::Horizontal));
    ctx.dark(&mut svg_split, "svg-split-horizontal");
    let mut svg_more = svg_app(1040.);
    svg_more.send_image(I::ToggleOverflow);
    assert!(label_bounds(&mut svg_more, "Markup").is_some());
    ctx.light(&mut svg_more, "svg-more");
}

fn audit_menus_and_drops(out: &Path) {
    let ctx = AuditCtx::new(out, 89);

    // PDF selection, page, and thumbnail context menus
    let mut sel = context_menus::handout_app(1040., 700.);
    context_menus::select_paragraph(&mut sel);
    let at = reading_point(&mut sel, 200., 107.);
    context_menus::right_click(&mut sel, at);
    sel.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut sel, "menu-pdf-selection");

    let mut page = context_menus::handout_app(1040., 700.);
    let blank = context_menus::blank(&mut page);
    context_menus::right_click(&mut page, blank);
    page.pointer = mouse::Cursor::Unavailable;
    ctx.dark(&mut page, "menu-pdf-page");

    let mut thumb = context_menus::handout_app(1040., 700.);
    context_menus::open_thumbnails(&mut thumb);
    let second = label_bounds(&mut thumb, "2").unwrap().center();
    context_menus::right_click(&mut thumb, second);
    thumb.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut thumb, "menu-pdf-thumbnail");

    // Markdown context, Start card context, Tab '+' recents dropdown
    let mut md = markdown_app(1040.);
    md.send_markdown(M::Context(Some(iced::Point::new(420., 260.))));
    ctx.light(&mut md, "menu-markdown-context");

    let mut start = start_app(960., true);
    context_menus::right_click_start_card(&mut start);
    start.pointer = mouse::Cursor::Unavailable;
    ctx.light(&mut start, "menu-start-card");

    let mut tabbed = fixture(1100.);
    let folder = tabbed._dir.path().join("Documents").join("Field Notes");
    std::fs::create_dir_all(&folder).unwrap();
    let second_pdf = folder.join("Slides.pdf");
    numbered_packet(&second_pdf, &[(612, 792); 2]);
    open_second_tab(&mut tabbed, second_pdf);
    let recent_pdf = folder.join("Feedback.pdf");
    numbered_packet(&recent_pdf, &[(612, 792); 2]);
    {
        tabbed.prev.recent_files = vec![start::RecentFile {
            path: recent_pdf,
            preview: None,
            modified: None,
        }];
    }
    let (t_win, t_doc) = (tabbed.id, tabbed.doc());
    tabbed.send(Message::Strip(
        t_win,
        crate::app::tabs::StripMessage::PlusTogglePin(t_doc),
    ));
    ctx.light(&mut tabbed, "pdf-tab-plus-recents");

    // Lay out the canvas before asking it to hit-test the drag.
    let mut drop = fixture(1080.);
    let _ = render_app_rgba(&mut drop, ctx.light.clone());
    let doc = drop.doc();
    let _ = drop.prev.pdf_mut(doc).unwrap().drag_over_with_info(
        Some((700., 360.)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    drop.settle(vec![]);
    for title in ["Add to This PDF", "Open in New Tab"] {
        assert!(label_bounds(&mut drop, title).is_some(), "missing {title}");
    }
    ctx.both(&mut drop, "drop-cards");
    let _ = drop.prev.pdf_mut(doc).unwrap().window_drag_over(
        Some((700., 360.)),
        pdf_window::WindowCards {
            blocked: Some("Save edits first"),
            ..pdf_window::WindowCards::opens(1)
        },
        false,
        0.,
    );
    drop.settle(vec![]);
    assert!(label_bounds(&mut drop, "Save edits first").is_some());
    ctx.light(&mut drop, "drop-edited-photo-on-pdf");

    let mut notes = markdown_app(1040.);
    split_drops::enter(&mut notes, iced::Point::new(520., 320.));
    assert!(label_bounds(&mut notes, "Open in New Tab").is_some());
    assert!(label_bounds(&mut notes, "Add to This PDF").is_none());
    ctx.dark(&mut notes, "drop-on-markdown");
    split_drops::send(
        &mut notes,
        prev::dnd::DragEvent::Left {
            surface: split_drops::SURFACE,
        },
    );

    // Export options at Cove's smallest window, 420 × 320.
    for (stem, mut app) in [
        ("export-420-photo", photo_app(900.)),
        ("export-420-svg", svg_app(900.)),
        ("export-420-markdown", markdown_app(900.)),
    ] {
        app.frame(TITLE_BAR, Size::new(420., 320.), false);
        app.shortcut(Action::Export);
        app.settle(vec![]);
        app.pointer = mouse::Cursor::Unavailable;
        ctx.both(&mut app, stem);
    }
}

#[test]
fn ui_invariant_markup_sheet_apple_colors_laser_and_markdown() {
    use prev::pdf::window::laser;
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // 1. Pen dropdown opens compact (no spectrum), closes spectrum on reopen.
    let mut pdf = fixture(1100.);
    let doc = pdf.doc();
    pdf.frame(TITLE_BAR, Size::new(1100., 800.), false);
    finish(&mut pdf);
    let pen_menu = P::MarkupOption(
        prev_store::settings::MarkupItem::Pen,
        pdf_window::Menu::PenOptions,
        false,
    );
    pdf.send_pdf_batch(vec![P::ToggleMarkupBar, pen_menu.clone()]);
    assert!(label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_none());
    for lbl in [
        prev::fl!("markup-pen-fine"),
        prev::fl!("markup-pen-medium"),
        prev::fl!("markup-pen-bold"),
    ] {
        assert!(label_bounds(&mut pdf, &lbl).is_some());
    }
    pdf.send_pdf(P::OpenColorPicker(
        pdf_window::ColorPalette::Pen,
        prev_pdf::annotation::Rgb::from_rgb8(0xFF, 0x3B, 0x30),
    ));
    assert!(label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_some());
    pdf.send_pdf_batch(vec![P::Menu(None), pen_menu]);
    assert!(label_bounds(&mut pdf, &prev::fl!("color-picker-replace")).is_none());

    // 2. Customize Markup Toolbar floating sheet shows all tool & setting sections.
    pdf.send_pdf(P::ArrangeMarkup(pdf_window::MarkupArrange::Open));
    for lbl in [
        prev::fl!("toolbar-customize-title"),
        prev::fl!("markup-section-tools"),
        prev::fl!("markup-section-tool-settings"),
        prev::fl!("markup-pin-pen-color"),
        prev::fl!("markup-pin-pen-thickness"),
        prev::fl!("markup-default-set"),
    ] {
        assert!(label_bounds(&mut pdf, &lbl).is_some(), "missing {lbl}");
    }
    pdf.send_pdf_batch(vec![
        P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
        P::ToggleMarkupBar,
    ]);
    assert!(!pdf.pdf().markup_bar_shown());

    // 3. Reading-side Laser Pointer never opens Markup, dirties PDF, or mutates bytes.
    let path = pdf.pdf().path.clone();
    let bytes_before = std::fs::read(&path).unwrap();
    let (undo_before, edits_before) = (
        pdf.viewer().edit.history.labels().undo.is_some(),
        pdf.pdf().edits(),
    );
    assert!(!pdf.pdf().has_unsaved_in_flight_edits());

    pdf.send_pdf(P::Laser(laser::Event::Toggle));
    assert!(pdf.pdf().laser_active() && !pdf.pdf().markup_bar_shown() && pdf.pdf().laser_tail());
    assert_eq!(pdf.pdf().laser_color(), laser::DEFAULT_COLOR);
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-trail")).is_none());
    pdf.send_pdf(P::Laser(laser::Event::Button));
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-trail")).is_some());
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_some());
    pdf.send_pdf(P::Laser(laser::Event::CloseOptions));
    assert!(pdf.pdf().laser_active());

    pdf.send_pdf_batch(vec![
        P::Laser(laser::Event::Press(iced::Point::new(300., 300.))),
        P::Laser(laser::Event::Move(iced::Point::new(360., 320.))),
        P::Laser(laser::Event::Move(iced::Point::new(430., 310.))),
        P::Laser(laser::Event::Release),
    ]);
    assert!(pdf.pdf().laser_trail_len() >= 3);
    assert_eq!(
        (
            pdf.pdf().edits(),
            pdf.viewer().edit.history.labels().undo.is_some()
        ),
        (edits_before, undo_before)
    );
    assert!(!pdf.pdf().has_unsaved_in_flight_edits() && !pdf.pdf().has_saves_running());
    assert_eq!(std::fs::read(&path).unwrap(), bytes_before);

    let green = laser::PRESETS[3].0;
    pdf.send_pdf_batch(vec![
        P::Laser(laser::Event::SetColor(green)),
        P::Laser(laser::Event::SetTail(false)),
        P::Laser(laser::Event::Press(iced::Point::new(200., 220.))),
        P::Laser(laser::Event::Move(iced::Point::new(260., 250.))),
        P::Laser(laser::Event::Release),
    ]);
    assert_eq!(
        (
            pdf.pdf().laser_color(),
            pdf.pdf().laser_tail(),
            pdf.pdf().laser_trail_len()
        ),
        (green, false, 0)
    );
    pdf.shortcut(Action::Escape);
    pdf.settle(vec![]);
    assert!(!pdf.pdf().laser_active());

    // 4. Markdown [Cursor | Hand] pill & narrow More menu Pointer section.
    let mut md = markdown_app(1040.);
    let mdoc = md.doc();
    assert!(!md.prev.markdown_mut(mdoc).unwrap().pan_mode());
    md.send(Message::Markdown(mdoc, M::SetPanMode(true)));
    assert!(md.prev.markdown_mut(mdoc).unwrap().pan_mode());
    md.send(Message::Markdown(mdoc, M::SetPanMode(false)));
    assert!(!md.prev.markdown_mut(mdoc).unwrap().pan_mode());
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.send(Message::Markdown(mdoc, M::More(true)));
    toolbar_click_label(&mut md, "Page Layout");
    for lbl in [
        prev::fl!("reading-pointer"),
        prev::fl!("reading-pointer-cursor"),
        prev::fl!("reading-pointer-hand"),
    ] {
        assert!(label_bounds(&mut md, &lbl).is_some());
    }
    let _ = doc;
}

#[test]
fn ui_invariant_laser_wheel_custom_swatch_and_overflow_hygiene() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    use prev_pdf::annotation::Rgb;
    use prev_store::settings::{MarkupBar, MarkupItem as Item, Settings};

    // 1. Laser Pointer coexists with open Markup toolbar and lets Pen draw when toggled off.
    let mut app = fixture(950.);
    app.shortcut(Action::LaserPointer);
    assert!(app.pdf().laser_active());
    app.send_pdf(P::ToggleMarkupBar);
    assert!(app.pdf().markup_bar_shown() && app.pdf().laser_active());
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    assert!(!app.pdf().laser_active() && app.pdf().markup_bar_shown());
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Draw)));
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    assert!(app.pdf().laser_active());
    app.shortcut(Action::LaserPointer);
    app.settle(vec![]);
    drag_mouse(
        &mut app,
        iced::Point::new(500., 320.),
        iced::Point::new(570., 375.),
    );
    finish(&mut app);
    assert!(app.pdf().edits() > 0 && app.viewer().edit.history.labels().undo.is_some());

    // 2. Previously saved standalone custom swatch survives v3 palette upgrade.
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
        Some([0x12, 0x34, 0x56])
    );

    // 3. Escape closing Markup More resets expanded color spectrum on reopen.
    let mut ov = fixture(640.);
    let odoc = ov.doc();
    ov.prev.pdf_mut(odoc).unwrap().set_markup_layout(MarkupBar {
        items: vec![Item::Eraser],
    });
    ov.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Overflow(Some(pdf_window::Bar::Markup)),
        P::MarkupOption(Item::Pen, pdf_window::Menu::PenOptions, true),
        P::OpenColorPicker(pdf_window::ColorPalette::Pen, Rgb::from_rgb8(255, 59, 48)),
    ]);
    let spectrum = prev::fl!("color-picker-replace");
    assert!(label_bounds(&mut ov, &spectrum).is_some());
    ov.shortcut(Action::Escape);
    ov.settle(vec![]);
    assert!(label_bounds(&mut ov, &spectrum).is_none());
    ov.send_pdf(P::Overflow(Some(pdf_window::Bar::Markup)));
    assert!(label_bounds(&mut ov, &spectrum).is_none());

    // 4. Two-Card Drop hint pill encloses its text inside its 30 pt capsule.
    let mut drop_app = fixture(1000.);
    let ddoc = drop_app.doc();
    drop_app.frame(TITLE_BAR, Size::new(1000., 680.), false);
    finish(&mut drop_app);
    let _ = render_app_rgba(&mut drop_app, cove_theme(false));
    let _ = drop_app.prev.pdf_mut(ddoc).unwrap().drag_over_with_info(
        Some((700.0, 360.0)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    drop_app.settle(vec![]);
    let drop_geo = inspect_geometry(&mut drop_app);
    let hint = drop_geo
        .text_ancestors
        .iter()
        .find(|(t, _, _)| t.contains("Drag to the top-left corner or Pages sidebar"))
        .expect("drop hint text visible");
    let pill = hint
        .2
        .iter()
        .rev()
        .find(|b| (b.height - 30.0).abs() <= 1.0 && b.width > hint.1.width)
        .expect("30 pt drop hint pill");
    assert!(hint.1.y >= pill.y + 3.0 && hint.1.y + hint.1.height <= pill.y + pill.height - 3.0);

    // 5. Two PDFs in tabs with floating bars keep Laser popover & Dot clickable.
    let mut tabbed = fixture(950.);
    let second = tabbed._dir.path().join("second.pdf");
    numbered_packet(&second, &[(612, 792); 2]);
    open_second_tab(&mut tabbed, second);
    let _floating_guard = prev::ui::component::scoped_floating_bars(true);
    tabbed.send_pdf_batch(vec![
        P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
        P::Laser(prev::pdf::window::laser::Event::Button),
    ]);
    let dot_bounds = label_bounds(&mut tabbed, &prev::fl!("laser-dot")).expect("Laser Dot button");
    assert!(dot_bounds.y >= 80.0 && tabbed.pdf().laser_tail());
    click_mouse(&mut tabbed, dot_bounds.center());
    tabbed.settle(vec![]);
    drop(_floating_guard);
    assert!(!tabbed.pdf().laser_tail());
}

fn assert_scene_text_enclosure(app: &mut App, scene: &str) {
    let geo = inspect_geometry(app);
    assert!(
        !geo.text_ancestors.is_empty(),
        "{scene}: expected visible text"
    );
    for (label, bounds, ancestors) in &geo.text_ancestors {
        if label.trim().is_empty()
            || bounds.width <= 0.0
            || bounds.height <= 0.0
            || bounds.y + bounds.height < 0.0
            || bounds.y > app.size.height
        {
            continue;
        }
        assert!(
            bounds.x >= -1.0 && bounds.x + bounds.width <= app.size.width + 1.5,
            "{scene}: text {label:?} at {bounds:?} overflows width {}",
            app.size.width
        );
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
                "{scene}: text {label:?} at {bounds:?} overflows pill {pill:?}"
            );
        }
    }
}

#[test]
fn ui_invariant_universal_pill_button_and_popover_text_enclosure() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    assert_scene_text_enclosure(&mut start_app(1000., true), "Start screen");

    let mut pdf = fixture(1000.);
    let pdoc = pdf.doc();
    pdf.frame(TITLE_BAR, Size::new(1000., 680.), false);
    finish(&mut pdf);
    let _ = render_app_rgba(&mut pdf, cove_theme(false));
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

    for (scene, msgs) in [
        (
            "PDF More menu",
            vec![P::Overflow(Some(pdf_window::Bar::Main))],
        ),
        (
            "PDF Pen compact dropdown",
            vec![
                P::Overflow(None),
                P::ToggleMarkupBar,
                P::MarkupOption(
                    prev_store::settings::MarkupItem::Pen,
                    pdf_window::Menu::PenOptions,
                    false,
                ),
            ],
        ),
        (
            "PDF Customize Markup sheet",
            vec![
                P::Menu(None),
                P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
            ],
        ),
        (
            "PDF Cove Tips",
            vec![
                P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
                P::Tips(true),
            ],
        ),
    ] {
        pdf.send_pdf_batch(msgs);
        assert_scene_text_enclosure(&mut pdf, scene);
    }

    let mut md = markdown_app(960.);
    assert_scene_text_enclosure(&mut md, "Markdown wide");
    md.frame(TITLE_BAR, Size::new(480., 680.), false);
    md.send_markdown(M::More(true));
    assert_scene_text_enclosure(&mut md, "Markdown narrow 480pt More menu");

    let mut settings = fixture(960.);
    settings
        .prev
        .windows
        .get_mut(&settings.id)
        .unwrap()
        .settings_open = true;
    settings.prev.settings_tab = settings_view::SettingsTab::Appearance;
    settings.settle(vec![]);
    assert_scene_text_enclosure(&mut settings, "Settings Appearance");
}

#[test]
fn ui_invariant_nontext_selected_swatch_slider_and_sheet_contrast() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    for (mode, dark) in [("Cream", false), ("Espresso", true)] {
        let theme = cove_theme(dark);
        let mut pdf = fixture(980.);
        pdf.frame(TITLE_BAR, Size::new(980., 680.), false);
        finish(&mut pdf);
        pdf.send_pdf_batch(vec![
            P::ToggleMarkupBar,
            P::MarkupOption(
                prev_store::settings::MarkupItem::Pen,
                pdf_window::Menu::PenOptions,
                false,
            ),
        ]);
        let (pw, ph, rgba) = render_app_rgba(&mut pdf, theme.clone());
        let thick = label_bounds(&mut pdf, &prev::fl!("markup-section-thickness")).unwrap();
        let surface = rgba_rgb(&rgba, pw, ph, (thick.x - 8.0).max(0.0), thick.y);
        let slider_band = Rectangle {
            x: thick.x,
            y: thick.y + thick.height + 4.0,
            width: 150.0,
            height: 24.0,
        };
        let swatch_cell = Rectangle {
            x: (thick.x - 4.0).max(0.0),
            y: (thick.y - 42.0).max(0.0),
            width: 36.0,
            height: 36.0,
        };
        assert!(
            max_contrast_in_rect(&rgba, pw, ph, slider_band, surface) >= 3.0,
            "{mode} slider contrast"
        );
        assert!(
            max_contrast_in_rect(&rgba, pw, ph, swatch_cell, surface) >= 3.0,
            "{mode} swatch contrast"
        );

        pdf.send_pdf_batch(vec![
            P::Menu(None),
            P::ToggleMarkupBar,
            P::Laser(prev::pdf::window::laser::Event::SetActive(true)),
            P::Laser(prev::pdf::window::laser::Event::Button),
        ]);
        let (lw, lh, lrgba) = render_app_rgba(&mut pdf, theme);
        let trail = label_bounds(&mut pdf, &prev::fl!("laser-trail")).unwrap();
        let dot = label_bounds(&mut pdf, &prev::fl!("laser-dot")).unwrap();
        let tf = rgba_rgb(&lrgba, lw, lh, trail.x - 16.0, trail.center_y());
        let df = rgba_rgb(&lrgba, lw, lh, dot.x - 16.0, dot.center_y());
        let delta: u16 = (0..3).map(|c| u16::from(tf[c].abs_diff(df[c]))).sum();
        assert!(delta >= 24, "{mode}: Trail {tf:?} vs Dot {df:?}");
    }
}

#[test]
fn ui_invariant_universal_wheel_scroll_reachability_over_overlays() {
    load_ui_fonts();
    ui::motion::set_reduced(true);

    // 1. Laser Pointer over PDF (Trail and Dot modes).
    let mut laser_app = fixture(950.);
    laser_app.send_pdf(P::Laser(prev::pdf::window::laser::Event::SetActive(true)));
    let y0 = laser_app.offset().y;
    laser_app.wheel(-150.);
    let y1 = laser_app.offset().y;
    assert!(y1 > y0);
    laser_app.send_pdf(P::Laser(prev::pdf::window::laser::Event::SetTail(false)));
    laser_app.wheel(-150.);
    assert!(laser_app.offset().y > y1);

    // 2. Customize Markup sheet over tool & setting cards.
    let mut sheet = fixture(640.);
    sheet.send_pdf(P::ArrangeMarkup(pdf_window::MarkupArrange::Open));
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
        .unwrap()
        .1
        .center();
    wheel_at(&mut sheet, pen_center, -120.);
    let (sb2, _, after_pen) = sheet_scroller(&mut sheet);
    assert!(after_pen.y > before_pen.y);
    let setting_label = prev::fl!("markup-pin-pen-color");
    let setting_center = inspect_geometry(&mut sheet)
        .texts
        .into_iter()
        .map(|(t, r)| (t, r - after_pen))
        .find(|(t, r)| t == &setting_label && sb2.contains(r.center()))
        .unwrap()
        .1
        .center();
    wheel_at(&mut sheet, setting_center, -120.);
    assert!(sheet_scroller(&mut sheet).2.y > after_pen.y);

    // 3. Cove Tips overlay at compact window height scrolls.
    let mut tips = fixture(920.);
    tips.frame(TITLE_BAR, Size::new(920., 380.), false);
    tips.send_pdf_batch(vec![P::Tips(true), P::MoreTips(true)]);
    let (tb, _, before_tips) = tips
        .scrollers()
        .into_iter()
        .find(|(b, c, _)| b.width >= 360. && b.width < 880. && c.height > b.height + 10.)
        .expect("Cove Tips vertical scroller");
    wheel_at(&mut tips, tb.center(), -120.);
    let after_tips = tips
        .scrollers()
        .into_iter()
        .find(|(b, _, _)| (b.x - tb.x).abs() < 2.0 && (b.width - tb.width).abs() < 2.0)
        .unwrap()
        .2
        .y;
    assert!(after_tips > before_tips.y);
}

#[test]
fn ui_invariant_waves_3_and_4_share_order_and_notes_filter() {
    let mut app = fixture(1100.);
    let order = |a: &App| -> Vec<String> {
        prev::share_macos::customizer_entries(
            &a.prev.settings.share_apps,
            &a.prev.settings.share_order,
        )
        .into_iter()
        .map(|e| e.id)
        .collect()
    };
    let before_order = order(&app);
    assert!(before_order.len() >= 2);
    let first_id = before_order[0].clone();
    app.send(Message::ReorderShare(0, 1));
    app.settle(vec![]);
    assert_eq!(order(&app)[1], first_id);

    let mut note = prev_pdf::annotation::Annotation::new(
        "n1",
        prev_pdf::annotation::Kind::Note,
        prev_pdf::geometry::Rect {
            x0: 40.,
            y0: 40.,
            x1: 64.,
            y1: 64.,
        },
    );
    note.contents = "Review copper uptake".into();
    app.send_pdf(P::NotesLoaded(1, 0, vec![(0, vec![note])]));
    app.shortcut(Action::NotesSidebar);
    app.settle(vec![]);
    app.send_pdf(P::ToggleNoteFilter);
    let notes_geo = inspect_geometry(&mut app);
    for label in ["All", "Highlights", "Notes & Text", "Drawings & Shapes"] {
        assert!(
            notes_geo.texts.iter().any(|(t, _)| t.starts_with(label)),
            "missing '{label}'"
        );
    }
    app.send_pdf(P::ToggleNoteFilter);
}

#[test]
fn ui_invariant_cross_format_split_laser_and_sidebar_drag_parity() {
    use prev::pdf::window::laser::Event as L;
    use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};
    use prev_store::settings::SplitOrientation;
    ui::motion::set_reduced(true);
    load_ui_fonts();

    let same_document = |app: &mut App| {
        let ticket = app.window().choosing().expect("empty pane").ticket;
        let owner = app.doc();
        if label_bounds(app, "Reading Locks").is_some() {
            assert!(label_bounds(app, "Link Scrolling").is_some());
            dispatch_real_escape(app);
        }
        app.send(Message::Choose(ticket, paired::Choice::Again));
        assert!(app.doc() == owner && app.window().comparison_state.is_none());
    };
    let check_more_and_split_sub = |app: &mut App, name: &str| {
        for label in ["Split View", "Laser Pointer", "Open File"] {
            assert!(
                label_bounds(app, label).is_some(),
                "{name} More missing '{label}'"
            );
        }
        toolbar_click_label(app, "Split View");
        app.settle(vec![]);
        assert!(
            label_bounds(app, "Side by Side").is_some()
                && label_bounds(app, "Top & Bottom").is_some()
        );
    };
    let assert_no_close_x = |app: &mut App, name: &str, check: fn(&Rectangle) -> bool| {
        assert!(
            !inspect_geometry(app)
                .texts
                .iter()
                .any(|(t, r)| t == "×" && check(r)),
            "{name} stray ×"
        );
    };
    let check_laser_cycle = |app: &mut App,
                             name: &str,
                             open_options: fn(&mut App),
                             state: fn(&mut App) -> (bool, bool)| {
        app.shortcut(Action::LaserPointer);
        app.settle(vec![]);
        assert!(
            state(app).0 && label_bounds(app, "Trail").is_none(),
            "{name} laser activate"
        );
        open_options(app);
        let geo = inspect_geometry(app);
        assert!(
            geo.texts.iter().any(|(t, r)| t == "Trail" && r.y < 320.)
                && geo.texts.iter().any(|(t, _)| t == "Medium")
                && geo.texts.iter().any(|(t, _)| t == "Turn Off Laser"),
            "{name} laser popover"
        );
        app.shortcut(Action::Escape);
        app.settle(vec![]);
        assert_eq!(state(app), (true, false), "{name} first Escape");
        app.shortcut(Action::Escape);
        app.settle(vec![]);
        assert!(!state(app).0, "{name} second Escape");
    };

    // 1. PDF: Split View & Open File submenus + Vertical/Horizontal Split + zero-shift sidebar drag.
    let mut pdf = fixture(1100.);
    let p_doc = pdf.doc();
    let recent_md = pdf._dir.path().join("Recent Notes.md");
    std::fs::write(&recent_md, "# Recent Notes\n").unwrap();
    pdf.prev
        .pdf_mut(p_doc)
        .unwrap()
        .set_recent_files(vec![("Recent Notes.md".into(), recent_md)]);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    check_more_and_split_sub(&mut pdf, "PDF");
    toolbar_click_label(&mut pdf, "Split View");
    pdf.send_pdf_batch(vec![
        P::OpenMenu(OpenMenuEvent::PinRoot),
        P::OpenMenu(OpenMenuEvent::PinTarget(OpenTarget::NewWindow)),
    ]);
    let open_sub = inspect_geometry(&mut pdf);
    for needle in ["Open in New Tab", "Open in New Window", "Recent Notes.md"] {
        assert!(open_sub.texts.iter().any(|(t, _)| t == needle));
    }
    assert!(
        open_sub
            .texts
            .iter()
            .any(|(t, _)| t.contains("Open from Finder"))
    );
    pdf.send_pdf_batch(vec![
        P::Overflow(None),
        P::ToggleSplitOrientation(SplitOrientation::Horizontal),
    ]);
    assert_eq!(
        pdf.prev.settings.split_orientation,
        SplitOrientation::Horizontal
    );
    same_document(&mut pdf);
    assert_no_close_x(&mut pdf, "PDF Horizontal", |r| r.y > 300.);
    pdf.send_pdf(P::SetSplitOrientation(SplitOrientation::Vertical));
    assert_eq!(
        pdf.prev.settings.split_orientation,
        SplitOrientation::Vertical
    );
    pdf.shortcut(Action::ToggleSplitView);
    pdf.settle(vec![]);

    pdf.shortcut(Action::Thumbnails);
    pdf.settle(vec![]);
    let thumb_y = |app: &mut App| {
        inspect_geometry(app)
            .texts
            .into_iter()
            .find(|(t, r)| t == "1" && r.x < 240. && r.y > 90.)
            .unwrap()
            .1
            .y
    };
    let thumb_before = thumb_y(&mut pdf);
    let _ = pdf.prev.pdf_mut(p_doc).unwrap().drag_over_with_info(
        Some((120.0, 260.0)),
        prev::dnd::DragPayloadInfo {
            file_count: 1,
            is_single_image: false,
        },
    );
    pdf.settle(vec![]);
    assert!((thumb_before - thumb_y(&mut pdf)).abs() < 0.5);
    assert!(label_bounds(&mut pdf, "Between pages 1 and 2").is_some());

    // 2. Markdown: Split View + Laser Pointer + More menu parity.
    let mut md = markdown_app(1100.);
    let m_doc = md.doc();
    md.send_markdown(M::More(true));
    check_more_and_split_sub(&mut md, "Markdown");
    md.send_markdown(M::ToggleSplitOrientation(SplitOrientation::Horizontal));
    same_document(&mut md);
    assert!(md.prev.markdown_mut(m_doc).unwrap().split_view_active());
    assert_eq!(
        md.prev.markdown_mut(m_doc).unwrap().split_orientation(),
        SplitOrientation::Horizontal
    );
    assert_no_close_x(&mut md, "Markdown Horizontal", |r| r.y > 300.);
    check_laser_cycle(
        &mut md,
        "Markdown",
        |a| a.send_markdown(M::Laser(L::Button)),
        |a| {
            let id = a.doc();
            let m = a.prev.markdown_mut(id).unwrap();
            (m.laser_active(), m.laser.options_open)
        },
    );

    // 3. Photo & SVG: Split View (Vertical + Horizontal), Laser Pointer, More menu parity.
    for (name, mut app) in [("Photo", photo_app(1100.)), ("SVG", svg_app(1100.))] {
        let id = app.doc();
        app.send_image(I::ToggleOverflow);
        check_more_and_split_sub(&mut app, name);
        app.send_image(I::ToggleSplitOrientation(SplitOrientation::Vertical));
        same_document(&mut app);
        assert!(app.prev.images_mut(id).unwrap().split_view_active());
        assert_no_close_x(&mut app, name, |r| r.x > 500.);
        app.send_image(I::SetSplitOrientation(SplitOrientation::Horizontal));
        assert_no_close_x(&mut app, name, |r| r.y > 300.);
        check_laser_cycle(
            &mut app,
            name,
            |a| a.send_image(I::Laser(L::Button)),
            |a| {
                let id = a.doc();
                let img = a.prev.images_mut(id).unwrap();
                (img.laser_active(), img.laser.options_open)
            },
        );
    }
}

#[test]
fn ui_invariant_notability_laser_floating_pill_1312_fullscreen_and_coral_scrollbar() {
    use prev::ui::reading::open_menu::{OpenMenuEvent, OpenTarget};
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let cove_light = cove_theme(false);

    // 1. Notability flat solid red dot (#EA3323, no outer ring) + zero top-bar shift.
    let mut pdf = fixture(1100.);
    let p_doc = pdf.doc();
    let scroller_before = pdf.scroller().0.y;
    let dot_pt = iced::Point::new(420.0, 260.0);
    let (bw, bh, bg_rgba) = render_app_rgba(&mut pdf, cove_light.clone());
    let (sx, sy) = (dot_pt.x, scroller_before + dot_pt.y);
    let bg_at_ring = rgba_rgb(&bg_rgba, bw, bh, sx + 9.0, sy);

    if let Some(p) = pdf.prev.pdf_mut(p_doc) {
        p.set_laser_demo_dot(dot_pt, Vec::new());
    }
    pdf.settle(vec![]);
    assert!((pdf.scroller().0.y - scroller_before).abs() < 0.5);
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_none());

    let (lw, lh, laser_rgba) = render_app_rgba(&mut pdf, cove_light);
    assert!(rgb_near(
        rgba_rgb(&laser_rgba, lw, lh, sx, sy),
        [0xEA, 0x33, 0x23],
        2
    ));
    assert_eq!(rgba_rgb(&laser_rgba, lw, lh, sx + 9.0, sy), bg_at_ring);
    pdf.send_pdf(P::Laser(prev::pdf::window::laser::Event::Button));
    let dot_pos = label_bounds(&mut pdf, &prev::fl!("laser-dot")).unwrap();
    assert!(
        dot_pos.y < 320.0 && label_bounds(&mut pdf, &prev::fl!("laser-section-length")).is_none()
    );
    pdf.send_pdf(P::Laser(prev::pdf::window::laser::Event::CloseOptions));
    assert!(label_bounds(&mut pdf, &prev::fl!("laser-dot")).is_none() && pdf.pdf().laser_active());

    // 2. Open File -> Open in New Window / New Tab.
    let (second, third) = (
        pdf._dir.path().join("Second.pdf"),
        pdf._dir.path().join("Third.pdf"),
    );
    numbered_packet(&second, &[(612, 792); 2]);
    numbered_packet(&third, &[(612, 792); 2]);
    pdf.prev.settings.open_in_tabs = true;
    // The current PDF can be idle while the requested file is still being probed.
    let finish_open = |app: &mut App, path: &std::path::Path| {
        let start = Instant::now();
        while app.prev.tab_showing(path).is_none() {
            pump(app);
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "open request stalled"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        finish(app);
    };
    let windows_before = pdf.prev.windows.len();
    pdf.send_pdf(P::OpenMenu(OpenMenuEvent::OpenRecent(
        OpenTarget::NewWindow,
        second.clone(),
    )));
    finish_open(&mut pdf, &second);
    assert_eq!(pdf.prev.windows.len(), windows_before + 1);
    let tabs_before = pdf.window().tabs.len();
    pdf.send_pdf(P::OpenMenu(OpenMenuEvent::OpenRecent(
        OpenTarget::NewTab,
        third.clone(),
    )));
    finish_open(&mut pdf, &third);
    assert_eq!(pdf.window().tabs.len(), tabs_before + 1);
}

#[test]
fn ui_invariant_popovers_hover_margins_shortcuts_and_scrollbars() {
    use prev::pdf::markup::{Shape, Tool};
    use prev_store::settings::{EraserMode, MarkupBar, MarkupItem};
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // 1. Expanded Markup ⋯ popover stays clear of 9 pt scrollbar lane; default bar has 8 tools incl. Note.
    let mut pdf = fixture(1100.);
    pdf.send_pdf_batch(vec![
        P::ToggleMarkupBar,
        P::Overflow(Some(pdf_window::Bar::Markup)),
        P::MarkupExtras(ui::reading::cascade::Event::Pin(None)),
    ]);
    let panel_right = 1100.0 - 8.0;
    for needle in ["V", "⌘Z", "⇧⌘Z", "More Shapes & Text"] {
        let r = label_bounds(&mut pdf, needle).unwrap_or_else(|| panic!("missing '{needle}'"));
        assert!(
            r.x + r.width <= panel_right - 9.0 + 0.5,
            "'{needle}' overlaps scrollbar"
        );
    }
    pdf.send_pdf(P::ToggleMarkupBar);
    assert_eq!(
        (MarkupBar::default().items.len(), MarkupItem::TOOLS.len()),
        (8, 8)
    );
    assert!(
        MarkupBar::default().items.contains(&MarkupItem::Note)
            && MarkupItem::TOOLS.contains(&MarkupItem::Note)
    );

    // 2. Unified single-letter tool shortcuts, Eraser modes, modal guards, and Cove Tips.
    let hl = Tool::Highlight(prev_pdf::annotation::TextMarkup::Highlight);
    for (ch, tool, markup, hand, eraser) in [
        ("n", Tool::Note, Some(false), None, None),
        ("v", Tool::Select, None, None, None),
        ("m", Tool::Select, None, Some(true), None),
        ("v", Tool::Select, None, Some(false), None),
        (
            "x",
            Tool::Eraser,
            Some(true),
            None,
            Some(EraserMode::Object),
        ),
        ("e", Tool::Eraser, None, None, Some(EraserMode::Circle)),
        ("p", Tool::Draw, None, None, None),
        ("h", hl, None, None, None),
        ("t", Tool::TextBox, None, None, None),
        ("s", Tool::Shape(Shape::Rectangle), None, None, None),
        ("r", Tool::Redact, None, None, None),
    ] {
        press_char(&mut pdf, ch, Modifiers::empty());
        assert_eq!(pdf.viewer().edit.tool, tool, "key {ch}");
        if let Some(m) = markup {
            assert_eq!(pdf.pdf().markup_bar_shown(), m);
        }
        if let Some(h) = hand {
            assert_eq!(pdf.viewer().hand_active(), h);
        }
        if let Some(e) = eraser {
            assert_eq!(pdf.viewer().edit.tools.eraser_mode, e);
        }
    }
    press_char(&mut pdf, "P", Modifiers::SHIFT);
    assert_eq!(pdf.viewer().edit.tool, Tool::Redact);
    pdf.prev.windows.get_mut(&pdf.id).unwrap().settings_open = true;
    press_char(&mut pdf, "p", Modifiers::empty());
    assert_eq!(pdf.viewer().edit.tool, Tool::Redact);
    pdf.prev.windows.get_mut(&pdf.id).unwrap().settings_open = false;
    for (open, close) in [
        (
            P::ArrangeMarkup(pdf_window::MarkupArrange::Open),
            P::ArrangeMarkup(pdf_window::MarkupArrange::Done),
        ),
        (
            P::Customize(pdf_window::Customize::Open),
            P::Customize(pdf_window::Customize::Done),
        ),
    ] {
        pdf.send_pdf(open);
        press_char(&mut pdf, "p", Modifiers::empty());
        press_char(&mut pdf, "l", Modifiers::empty());
        assert!(pdf.viewer().edit.tool == Tool::Redact && !pdf.pdf().laser_active());
        pdf.send_pdf(close);
    }
    pdf.send_pdf(P::MarkupOption(
        MarkupItem::Eraser,
        pdf_window::Menu::EraserOptions,
        false,
    ));
    assert!(
        label_bounds(&mut pdf, "Circle Eraser").is_some()
            && label_bounds(&mut pdf, "Stroke Eraser").is_some()
    );
    pdf.send_pdf_batch(vec![P::Menu(None), P::Tips(true), P::MoreTips(true)]);
    assert!(label_bounds(&mut pdf, &prev::fl!("tips-tool-letters")).is_some());
    pdf.send_pdf(P::Tips(false));

    // Markdown single-letter shortcuts & real Escape popover/laser sequence.
    let mut md = markdown_app(1100.);
    let m_doc = md.doc();
    press_char(&mut md, "m", Modifiers::empty());
    assert!(md.prev.markdown_mut(m_doc).unwrap().pan_mode());
    press_char(&mut md, "v", Modifiers::empty());
    assert!(!md.prev.markdown_mut(m_doc).unwrap().pan_mode());
    press_char(&mut md, "l", Modifiers::empty());
    assert!(md.prev.markdown_mut(m_doc).unwrap().laser_active());
    md.send_markdown(M::Laser(prev::pdf::window::laser::Event::Button));
    assert!(label_bounds(&mut md, "Turn Off Laser").is_some());
    dispatch_real_escape(&mut md);
    assert!(
        label_bounds(&mut md, "Turn Off Laser").is_none()
            && md.prev.markdown_mut(m_doc).unwrap().laser_active()
    );
    dispatch_real_escape(&mut md);
    assert!(!md.prev.markdown_mut(m_doc).unwrap().laser_active());

    // Fit Width shortcut (⌥⌘9) + Fit Page (⌘9).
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
    pdf.shortcut(Action::ZoomToFit);
    pdf.settle(vec![]);
    assert_eq!(pdf.viewer().fit, prev::pdf::layout::Fit::Page);
    pdf.shortcut(Action::FitWidth);
    pdf.settle(vec![]);
    assert_eq!(pdf.viewer().fit, prev::pdf::layout::Fit::Width);

    // Markdown right-click word offers "Search with Google".
    md.deliver(vec![
        Message::Markdown(
            m_doc,
            M::RightClickWord {
                block: 0,
                offset: 0,
                plain: "Shoreline".into(),
            },
        ),
        Message::Markdown(m_doc, M::Context(Some(iced::Point::new(360., 260.)))),
    ]);
    md.settle(vec![]);
    assert!(label_bounds(&mut md, &prev::fl!("pdf-search-web")).is_some());
    assert_eq!(
        prev::portal::web_search_url("ATP synthase"),
        Some("https://www.google.com/search?q=ATP%20synthase".into())
    );
}

#[test]
fn ui_invariant_fullscreen_customize_note_laser_and_sidebar() {
    use pdf_window::{Bar, Customize, Sidebar};
    use prev_store::places::{Places, SavedSidebar};
    use prev_store::settings::{LaserSize, MarkupBar, MarkupItem};

    // 1. Wide full-screen enables Customize Toolbar & Add Note.
    let mut fs = fixture(1512.);
    fs.frame(0., Size::new(1512., 848.), true);
    fs.settle(vec![]);
    assert!(fs.pdf().can_customize_toolbar());
    fs.send_pdf(P::Overflow(Some(Bar::Main)));
    assert!(label_bounds(&mut fs, &prev::fl!("toolbar-customize")).is_some());
    assert!(label_bounds(&mut fs, &prev::fl!("reading-add-note")).is_some());
    fs.send_pdf(P::Customize(Customize::Open));
    assert!(label_bounds(&mut fs, &prev::fl!("toolbar-customize-title-full-screen")).is_some());
    assert!(label_bounds(&mut fs, &prev::fl!("toolbar-customize-full-screen-hint")).is_some());

    // 2. Narrow Markup bar keeps trailing Note visible while Redact overflows.
    let mut narrow_markup = fixture(500.);
    let nm_doc = narrow_markup.doc();
    narrow_markup
        .prev
        .pdf_mut(nm_doc)
        .unwrap()
        .set_markup_layout(MarkupBar {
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
        });
    narrow_markup.send_pdf(P::ToggleMarkupBar);
    narrow_markup.frame(TITLE_BAR, Size::new(260., 700.), false);
    narrow_markup.send_pdf(P::Overflow(Some(Bar::Markup)));
    assert!(label_bounds(&mut narrow_markup, &prev::fl!("markup-tool-redact")).is_some());
    assert!(label_bounds(&mut narrow_markup, &prev::fl!("markup-tool-note")).is_none());

    // 3. Laser Size option + Markdown cursor veil & toolbar cursor.
    let mut md = markdown_app(1100.);
    let md_doc = md.doc();
    md.send_markdown(M::Laser(prev::pdf::window::laser::Event::Button));
    md.send_markdown(M::Laser(prev::pdf::window::laser::Event::Button));
    for lbl in [
        prev::fl!("laser-section-size"),
        prev::fl!("laser-size-small"),
        prev::fl!("laser-size-large"),
    ] {
        assert!(label_bounds(&mut md, &lbl).is_some());
    }
    toolbar_click_label(&mut md, &prev::fl!("laser-size-large"));
    assert_eq!(
        (
            md.prev.settings.laser_size,
            md.prev.markdown_mut(md_doc).unwrap().laser.size
        ),
        (LaserSize::Large, LaserSize::Large)
    );
    md.send_markdown(M::Laser(prev::pdf::window::laser::Event::CloseOptions));
    move_pointer(&mut md, iced::Point::new(500., 360.));
    assert_eq!(reading_cursor(&mut md), mouse::Interaction::Hidden);
    move_pointer(&mut md, iced::Point::new(500., 24.));
    assert_ne!(reading_cursor(&mut md), mouse::Interaction::Hidden);

    // 4. Brand-new PDF with outline stays sidebar-closed; toggling persists per-file.
    let dir = crate::app::test_folder();
    let places_path = dir.path().join("places.toml");
    let pdf_b = dir.path().join("lecture-b.pdf");
    five_pages(&pdf_b);
    let mut app_a = App::open_pdf("lecture-a.pdf", five_pages);
    app_a.prev.places = Places::new(Some(places_path.clone()));
    app_a.send_pdf(P::OutlineLoaded(
        1,
        0,
        vec![prev_pdf::engine::OutlineItem {
            title: "Chapter 1".into(),
            target: Some(prev_pdf::engine::LinkTarget::Page {
                index: 0,
                point: None,
            }),
            children: Vec::new(),
        }],
    ));
    assert_eq!(app_a.pdf().sidebar(), None);
    app_a.send_pdf(P::ShowSidebar(Some(Sidebar::Thumbnails)));
    let (doc_a, path_a) = (app_a.doc(), app_a.pdf().path().to_path_buf());
    app_a.prev.flush_place(doc_a, &path_a);
    let mut disk = Places::new(Some(places_path));
    assert_eq!(
        disk.get(&path_a).and_then(|p| p.sidebar),
        Some(SavedSidebar::Thumbnails)
    );
    let mut reopened = prev::pdf::window::PdfWindow::open(path_a.clone()).0;
    reopened.restore_reading_place(disk.get_or_folder_zoom(&path_a));
    assert_eq!(
        disk.get_or_folder_zoom(&pdf_b).and_then(|p| p.sidebar),
        None
    );
}

fn dispatch_real_escape(app: &mut App) {
    app.settle(vec![]);
    let escape = named_key(keyboard::key::Named::Escape);
    let mut messages = Vec::new();
    let (_, statuses) = app.probe(|probe| probe.update(&[escape], &mut messages));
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
fn ui_invariant_split_is_a_temporary_left_control_in_every_reader() {
    use prev::ui::reading::controls::Control::SplitOptions;
    for mut app in [
        fixture(1080.),
        markdown_app(1080.),
        photo_app(1080.),
        svg_app(1080.),
    ] {
        for (step, active) in [false, true, false].into_iter().enumerate() {
            let hits: Vec<u32> = (86..1080)
                .step_by(16)
                .filter(|&x| {
                    app.pointer = mouse::Cursor::Available(iced::Point::new(x as f32, 27.));
                    app.pass(&[
                        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                    ])
                    .iter()
                    .any(|m| {
                        matches!(
                            m,
                            Message::Pdf(_, P::Reading(SplitOptions(true)))
                                | Message::Markdown(_, M::Reading(SplitOptions(true)))
                                | Message::Image(_, I::Reading(SplitOptions(true)))
                        )
                    })
                })
                .collect();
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
fn ui_invariant_notes_precede_the_title() {
    for width in [712., 1728.] {
        let mut app = named_fixture(width, "A.pdf");
        if width == 712. {
            app.send_pdf(P::ReadingAddNoteButton);
        }
        let note = add_note_button(&mut app).unwrap();
        let title = label_bounds(&mut app, "A.pdf").unwrap();
        assert!(note.x < title.x, "{width}: {note:?} {title:?}");
    }
}

fn add_note_button(app: &mut App) -> Option<iced::Point> {
    let hits: Vec<f32> = (110..app.size.width as u32)
        .step_by(4)
        .filter_map(|x| {
            let p = iced::Point::new(x as f32, 27.);
            app.pointer = mouse::Cursor::Available(p);
            app.pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ])
            .iter()
            .any(|m| matches!(m, Message::Pdf(_, P::ReadingAddNoteButton)))
            .then_some(p.x)
        })
        .collect();
    app.pointer = mouse::Cursor::Unavailable;
    Some(iced::Point::new((hits.first()? + hits.last()?) / 2., 27.))
}

fn accent_pixels(app: &mut App, theme: &Theme, center: iced::Point) -> usize {
    let (width, height, rgba) = render_app_rgba(app, theme.clone());
    let accent = ui::reading::accent(theme).into_rgba8();
    let at = |v: f32, limit: u32| ((v * 2.).round().max(0.) as u32).min(limit);
    (at(center.y - 12., height)..at(center.y + 12., height))
        .flat_map(|y| (at(center.x - 14., width)..at(center.x + 14., width)).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let i = ((y * width + x) * 4) as usize;
            rgb_near(
                [rgba[i], rgba[i + 1], rgba[i + 2]],
                [accent[0], accent[1], accent[2]],
                12,
            )
        })
        .count()
}

fn on_first_page(app: &mut App, x: f32, y: f32) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (dx, dy) = app
        .viewer()
        .layout
        .to_document(0, prev_pdf::geometry::Point::new(x, y))
        .unwrap();
    let at = iced::Point::new(bounds.x + dx - offset.x, bounds.y + dy - offset.y);
    assert!(bounds.contains(at), "{at:?} outside {bounds:?}");
    at
}

fn notes_in_document(app: &mut App) -> Vec<String> {
    finish(app);
    let markup = iced::futures::executor::block_on(app.viewer().handle.clone().markup(0))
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

#[test]
fn ui_invariant_add_note_stays_on_until_turned_off() {
    use prev::pdf::markup::Tool;
    use prev::pdf::viewer::editing::EditMessage as E;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let theme = cove_theme(false);
    let key = |app: &mut App, ch: &'static str| press_char(app, ch, Modifiers::empty());
    let tool = |app: &App| app.viewer().edit.tool;
    let card_open = |app: &App| app.viewer().edit.text.is_some();
    let hand = |app: &App| app.viewer().hand_active();

    for (width, fullscreen) in [(1100., false), (1312., true), (900., true)] {
        let mut app = fixture(width);
        if fullscreen {
            app.frame(0., Size::new(width, 848.), true);
            finish(&mut app);
        }
        key(&mut app, "m");
        assert!(hand(&app));
        if let Some(button) = add_note_button(&mut app) {
            assert!(fullscreen && accent_pixels(&mut app, &theme, button) == 0);
            toolbar_click(&mut app, button);
        } else {
            assert!(!fullscreen);
            key(&mut app, "n");
        }
        assert_eq!(tool(&app), Tool::Note);
        let on_button = add_note_button(&mut app).expect("active button");

        for ((words, (x, y)), close) in ["one", "two", "three"]
            .into_iter()
            .zip([(60., 60.), (520., 60.), (60., 300.)])
            .zip(["click away", "command-return", "escape"])
        {
            let at = on_first_page(&mut app, x, y);
            toolbar_click(&mut app, at);
            assert!(
                card_open(&app)
                    && tool(&app) == Tool::Note
                    && accent_pixels(&mut app, &theme, on_button) > 20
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
            assert!(!card_open(&app) && tool(&app) == Tool::Note && !hand(&app));
            assert!(
                accent_pixels(&mut app, &theme, on_button) > 20
                    && add_note_button(&mut app) == Some(on_button)
            );
        }
        assert_eq!(notes_in_document(&mut app), ["one", "three", "two"]);

        key(&mut app, "n");
        assert_eq!(tool(&app), Tool::Note);
        dispatch_real_escape(&mut app);
        assert!(tool(&app) == Tool::Select && hand(&app));

        key(&mut app, "n");
        let at = on_first_page(&mut app, 520., 300.);
        toolbar_click(&mut app, at);
        type_text_in_app(&mut app, "four");
        toolbar_click(&mut app, on_button);
        assert!(tool(&app) == Tool::Select && !card_open(&app) && hand(&app));
        assert!(label_bounds(&mut app, &prev::fl!("reading-note-stop")).is_none());
        assert_eq!(notes_in_document(&mut app), ["four", "one", "three", "two"]);
    }

    for choice in ["v", "m", "l", "p"] {
        let mut app = fixture(1100.);
        key(&mut app, "m");
        key(&mut app, "n");
        key(&mut app, choice);
        assert_ne!(tool(&app), Tool::Note);
        match choice {
            "v" => assert!(!hand(&app)),
            "m" => assert!(hand(&app)),
            "l" => assert!(app.pdf().laser_active() && hand(&app)),
            _ => assert_eq!(tool(&app), Tool::Draw),
        }
    }

    // Open card when Laser is chosen still writes to the document.
    let mut app = fixture(1100.);
    key(&mut app, "n");
    let at = on_first_page(&mut app, 60., 60.);
    toolbar_click(&mut app, at);
    type_text_in_app(&mut app, "before laser");
    app.send_pdf(P::Laser(prev::pdf::window::laser::Event::Button));
    assert!(tool(&app) == Tool::Select && notes_in_document(&mut app) == ["before laser"]);

    // Markup bar open keeps Add Note on until second Escape.
    let mut app = fixture(1100.);
    app.send_pdf(P::ToggleMarkupBar);
    finish(&mut app);
    app.send_pdf(P::Edit(E::SetTool(Tool::Note)));
    for (words, x) in [("first", 60.), ("second", 520.)] {
        let at = on_first_page(&mut app, x, 80.);
        toolbar_click(&mut app, at);
        assert!(card_open(&app));
        type_text_in_app(&mut app, words);
        dispatch_real_escape(&mut app);
        assert!(!card_open(&app) && tool(&app) == Tool::Note);
    }
    dispatch_real_escape(&mut app);
    assert!(tool(&app) == Tool::Select && notes_in_document(&mut app) == ["first", "second"]);

    // Leaving the document (another tab) turns Add Note off and keeps the note.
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
    assert_ne!(app.doc(), first);
    app.deliver(vec![Message::Strip(
        app.id,
        crate::app::tabs::StripMessage::Select(first),
    )]);
    finish(&mut app);
    assert!(
        app.doc() == first
            && tool(&app) == Tool::Select
            && notes_in_document(&mut app) == ["left behind"]
    );
}

#[test]
fn ui_invariant_full_screen_name_is_beside_search_and_active_laser_is_right() {
    use pdf_window::Customize;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let name_box = |app: &mut App, name: &str| -> Rectangle {
        let initial = name.chars().next().unwrap();
        laid_out_labels(app)
            .into_iter()
            .find(|(text, b)| {
                b.y < 54. && text.starts_with(initial) && text.ends_with(".pdf") && b.height < 24.
            })
            .unwrap()
            .1
    };
    for width in [1312., 1512., 1728., 1920.] {
        for name in ["Coastal survey.pdf", "Week 4 Field Guide.pdf", LONG_TITLE] {
            let mut app = named_fixture(width, name);
            app.frame(0., Size::new(width, 848.), true);
            finish(&mut app);
            app.pointer = mouse::Cursor::Unavailable;
            assert!(hand_shown(&mut app));
            let shown = name_box(&mut app, name);
            let search = search_bounds(&mut app).x;

            app.send_pdf(P::Customize(Customize::Open));
            assert!((name_box(&mut app, name).x - shown.x).abs() < 1.);
            app.send_pdf(P::Customize(Customize::Done));

            app.send_pdf(P::Laser(prev::pdf::window::laser::Event::SetActive(true)));
            let (mut laser, mut pen) = (Vec::new(), Vec::new());
            for x in (4..width as u32).step_by(4) {
                for msg in click_at(&mut app, x as f32, 27.) {
                    match msg {
                        P::Laser(prev::pdf::window::laser::Event::Button) => laser.push(x as f32),
                        P::ToggleMarkupBar => pen.push(x as f32),
                        _ => {}
                    }
                }
            }
            let (first, last) = (laser[0], laser[laser.len() - 1]);
            assert!(first > search && last < pen[0] && pen[0] - last <= 8.);
        }
    }
}

fn scroll_palette(dark: bool) -> ([u8; 4], [u8; 4]) {
    if dark {
        ([190, 115, 93, 255], [55, 51, 49, 255])
    } else {
        ([183, 118, 99, 255], [227, 223, 215, 255])
    }
}

fn scroll_rgb(dark: bool) -> ([u8; 3], [u8; 3]) {
    let ([tr, tg, tb, _], [kr, kg, kb, _]) = scroll_palette(dark);
    ([tr, tg, tb], [kr, kg, kb])
}

fn settle_scroll_rest(app: &mut App, theme: &Theme) -> (u32, u32, Vec<u8>) {
    app.pointer = mouse::Cursor::Unavailable;
    let _ = render_app_rgba(app, theme.clone());
    app.settle(vec![Event::Window(window::Event::RedrawRequested(
        Instant::now() + Duration::from_millis(200),
    ))]);
    let _ = render_app_rgba(app, theme.clone());
    render_app_rgba(app, theme.clone())
}

#[test]
fn ui_invariant_scroll_bar_is_warm_at_rest_and_when_widened() {
    use prev::ui::reading::reading_scroll::{Kind, rail, thumb_alpha, thumb_outline};
    use ui::scheme::contrast_ratio;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    // The thumb reads on what lies beside it with every accent.
    for (seed, cove) in [
        (ui::scheme::COVE_SEED, true),
        (Color::from_rgb8(184, 87, 59), false),
        (Color::from_rgb8(0x00, 0x7a, 0xff), false),
        (Color::from_rgb8(0xf9, 0xa8, 0x25), false),
        (Color::from_rgb8(0x2e, 0x7d, 0x32), false),
        (Color::from_rgb8(0xff, 0x2d, 0x55), false),
    ] {
        for dark in [false, true] {
            let theme = ui::scheme::theme("Accent".into(), seed, dark, cove);
            let scheme = ui::Scheme::of(&theme);
            let thumb = ui::blend(
                rail(&theme, Kind::Page, 0., false),
                ui::reading::accent(&theme),
                thumb_alpha(&theme, Kind::Page, 0., false),
            );
            for surface in [scheme.chrome, scheme.surface_container_low] {
                assert!(contrast_ratio(thumb, surface) >= 3.0, "{seed:?} {dark}");
            }
            let edge = thumb_outline(&theme, Kind::Page, 1., false).unwrap_or(thumb);
            assert!(
                !dark || contrast_ratio(edge, Color::WHITE) >= 3.0,
                "{seed:?}"
            );
        }
    }

    let long_markdown = || {
        let mut app = App::open_with(
            "Survey notes.md",
            |path| {
                std::fs::write(
                    path,
                    "A paragraph long enough to fill the line.\n\n".repeat(80),
                )
                .unwrap()
            },
            held,
        );
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        finish(&mut app);
        app
    };
    let to_color = |p: [u8; 3]| Color::from_rgb8(p[0], p[1], p[2]);
    for dark in [false, true] {
        let theme = cove_theme(dark);
        let (thumb, track) = scroll_rgb(dark);
        for mut app in [fixture(1100.), long_markdown()] {
            let top = app.scroller().0.y;
            let (in_thumb, below) = (top + 18., top + 400.);
            app.pointer = mouse::Cursor::Unavailable;
            let (rw, rh, rr) = render_app_rgba(&mut app, theme.clone());
            let (rx, wx) = (1100. - 4.5 - 1.75, 1100. - 4.5 - 3.5);
            let rest_thumb = rgba_rgb(&rr, rw, rh, rx, in_thumb);
            assert!(
                rgb_near(rest_thumb, thumb, 3)
                    && rgb_near(rgba_rgb(&rr, rw, rh, rx, below), track, 3)
            );
            assert!(
                contrast_ratio(
                    to_color(rest_thumb),
                    to_color(rgba_rgb(&rr, rw, rh, 1098., below))
                ) >= 3.0
            );

            app.pointer = mouse::Cursor::Available(iced::Point::new(1080., below));
            let _ = render_app_rgba(&mut app, theme.clone());
            let (ww, wh, wr) = render_app_rgba(&mut app, theme.clone());
            let wide_thumb = rgba_rgb(&wr, ww, wh, wx, in_thumb);
            let wide_track = rgba_rgb(&wr, ww, wh, wx, below);
            assert!(
                rgb_near(wide_thumb, thumb, 3)
                    && rgb_near(wide_track, track, 3)
                    && wide_thumb == rest_thumb
            );
            assert!(contrast_ratio(to_color(wide_thumb), to_color(wide_track)) >= 2.6);
            assert!(
                contrast_ratio(
                    to_color(wide_thumb),
                    to_color(rgba_rgb(&wr, ww, wh, 1098., below))
                ) >= 3.0
            );
        }
    }
}

#[test]
fn ui_invariant_dark_widened_scroll_thumb_reads_on_white_paper() {
    use prev::pdf::viewer::Zoom;
    use ui::scheme::contrast_ratio;
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut app = fixture(1100.);
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
    finish(&mut app);
    let y = app.scroller().0.y + 18.;
    let to_color = |p: [u8; 3]| Color::from_rgb8(p[0], p[1], p[2]);
    for dark in [true, false] {
        let theme = cove_theme(dark);
        let chrome_rgb = {
            let c = ui::Scheme::of(&theme).chrome.into_rgba8();
            [c[0], c[1], c[2]]
        };
        let expected = scroll_rgb(dark).0;
        let (rw, rh, rr) = settle_scroll_rest(&mut app, &theme);
        let (page, thumb) = (
            rgba_rgb(&rr, rw, rh, 1086., y),
            rgba_rgb(&rr, rw, rh, 1093.75, y),
        );
        assert!(rgb_near(page, [255, 255, 255], 3) && rgb_near(thumb, expected, 3));
        assert!(contrast_ratio(to_color(thumb), to_color(page)) >= 3.0);

        app.pointer = mouse::Cursor::Available(iced::Point::new(1094., y));
        let _ = render_app_rgba(&mut app, theme.clone());
        let (ww, wh, wr) = render_app_rgba(&mut app, theme.clone());
        let (paper, edge, middle) = (
            rgba_rgb(&wr, ww, wh, 1085.5, y),
            rgba_rgb(&wr, ww, wh, 1086.75, y),
            rgba_rgb(&wr, ww, wh, 1091., y),
        );
        assert!(
            rgb_near(paper, [255, 255, 255], 3)
                && rgb_near(middle, expected, 3)
                && rgb_near(edge, expected, 3)
        );
        assert!(
            !rgb_near(edge, chrome_rgb, 3)
                && contrast_ratio(to_color(middle), to_color(paper)) >= 3.0
        );
    }
}

/// Bar and menu continuity.
mod continuity_341;
mod continuity_357;
mod diagram_selection;
mod equal_spacing;
mod filename_reveal;
mod keyboard_focus;
mod markdown_hand;
mod markup_old_centred;
/// Narrow-bar and tab-strip layout checks.
mod narrow_polish;
mod paired_pdfs;
mod polish_275_278;
mod premium_a;
mod premium_b;
mod premium_d;
mod reading_controls;
/// A typed search word shows whole in every search field.
mod search_text;
mod travel;
mod window_drag;

/// The ↻ beside Start's gear, in each updater state.
#[cfg(feature = "public-updates")]
mod update_319 {
    use super::*;
    use prev::app::updates::{Event as U, State};

    /// Start with a recent file. Unless `ready`, the updates folder sits
    /// under a plain file, so a check fails at once without the network.
    pub(super) fn start(ready: bool) -> (App, tempfile::TempDir) {
        let root = tempfile::tempdir().unwrap();
        let mut app = start_app(960., true);
        if ready {
            app.prev.updates.fixture(root.path());
        } else {
            let blocker = root.path().join("blocker");
            std::fs::write(&blocker, b"").unwrap();
            app.prev.updates.fixture(&blocker);
            app.prev.updates.enabled = true;
        }
        refresh(&mut app);
        (app, root)
    }

    pub(super) fn refresh(app: &mut App) {
        app.prev.sync_updates(app.prev.menu_state().dialog_open);
        app.settle(vec![]);
    }

    /// The ↻'s centre: one 30-point button and 8 points left of the gear.
    pub(super) fn slot(app: &mut App) -> iced::Point {
        let gear = label_bounds(app, &ui::Icon::Settings.codepoint().to_string()).unwrap();
        iced::Point::new(gear.center().x - 38., gear.center().y)
    }

    fn coral_near(app: &mut App, theme: &Theme, at: iced::Point) -> usize {
        let img = image_of(app, theme);
        let coral = rgb(prev::ui::reading::accent(theme));
        let (x0, y0) = (((at.x + 2.) * 2.) as u32, ((at.y - 10.) * 2.) as u32);
        (x0..x0 + 20)
            .flat_map(|x| (y0..y0 + 20).map(move |y| (x, y)))
            .filter(|&(x, y)| {
                let p = img.get_pixel(x, y).0;
                rgb_near([p[0], p[1], p[2]], coral, 24)
            })
            .count()
    }

    #[test]
    fn update_319_start_button_shows_each_state_beside_the_gear() {
        ui::motion::set_reduced(true);
        let arrow = ui::Icon::Refresh.codepoint().to_string();
        let problem = ui::Icon::SyncProblem.codepoint().to_string();
        let (mut app, _root) = start(true);
        let ready = app.prev.updates.state.clone();
        let cases = [
            (State::Idle, Some(&arrow), "Check for Updates"),
            (State::Checking, None, "Checking for Updates…"),
            (
                ready,
                Some(&arrow),
                "Cove 0.14.24 is ready. Restart to Update",
            ),
            (
                State::Failed,
                Some(&problem),
                "Couldn't check. Click to try again",
            ),
        ];
        let theme = cove_theme(false);
        for (state, glyph, tip) in cases {
            app.prev.updates.state = state;
            refresh(&mut app);
            let at = slot(&mut app);
            match glyph {
                Some(glyph) => {
                    let b = label_bounds(&mut app, glyph).unwrap_or_else(|| panic!("{tip}"));
                    let off = b.center() - at;
                    assert!(
                        off.x.abs() < 0.5 && off.y.abs() < 0.5,
                        "{tip}: {b:?} vs {at:?}"
                    );
                }
                // The turning arrow is drawn, not text.
                None => assert!(label_bounds(&mut app, &arrow).is_none()),
            }
            let dot = coral_near(&mut app, &theme, at);
            assert_eq!(
                dot > 20,
                tip.ends_with("Restart to Update"),
                "{tip}: {dot} coral pixels"
            );
            hover_until_tip(&mut app, at);
            assert!(
                label_bounds(&mut app, tip).is_some(),
                "missing tooltip {tip:?}"
            );
            app.pointer = mouse::Cursor::Unavailable;
            app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
        }
        // Checks switched off hide the button; the gear keeps its place.
        let gear = slot(&mut app);
        app.prev.updates.enabled = false;
        refresh(&mut app);
        assert!(label_bounds(&mut app, &arrow).is_none());
        assert_eq!(slot(&mut app), gear);
    }

    #[test]
    fn update_319_start_button_checks_when_idle_and_restarts_when_ready() {
        ui::motion::set_reduced(true);
        let (mut app, _root) = start(false);
        let at = slot(&mut app);
        let sent = app.mouse_click(at);
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::Updates(U::Button)))
        );
        app.deliver(sent);
        assert!(matches!(app.prev.updates.state, State::Checking));
        assert!(!app.window().settings_open, "the ↻ checks in place");
        app.settle(vec![]);
        let busy = app.mouse_click(at);
        assert!(!busy.iter().any(|m| matches!(m, Message::Updates(_))));

        // Ready: the click asks first. Later (Escape answers the same)
        // leaves Cove running with the update still ready.
        let (mut app, _root) = start(true);
        let at = slot(&mut app);
        let question = (
            "Restart to update to Cove 0.14.24?".to_string(),
            "Cove saves your work, restarts and reopens your files.".to_string(),
        );
        for answer in [false, true] {
            let sent = app.mouse_click(at);
            assert!(
                sent.iter()
                    .any(|m| matches!(m, Message::Updates(U::Button)))
            );
            app.deliver(sent);
            let u = &app.prev.updates;
            assert!(
                u.asking && u.questions.last() == Some(&question),
                "{:?}",
                u.questions
            );
            assert!(!u.restart && !app.prev.quit_in_progress() && u.handoffs.is_empty());
            // A second click while it asks adds no second question.
            app.deliver(vec![Message::Updates(U::Button)]);
            assert_eq!(app.prev.updates.questions.len(), 1 + answer as usize);
            app.deliver(vec![Message::Updates(U::Answered(answer))]);
            app.settle(vec![]);
            assert!(!app.prev.updates.asking);
            if !answer {
                assert!(matches!(app.prev.updates.state, State::Ready(..)));
                assert!(!app.prev.updates.restart && !app.prev.quit_in_progress());
            }
        }
        assert!(app.prev.updates.restart, "Restart to Update");
        assert!(app.prev.quit_in_progress() || app.prev.updates.handoffs == [true]);

        // The ⋯ row, Settings and the Cove menu name the action, so they
        // don't ask.
        let (mut app, _root) = start(true);
        app.deliver(vec![Message::Updates(U::Act)]);
        assert!(app.prev.updates.questions.is_empty() && app.prev.updates.restart);
    }
}

#[cfg(not(feature = "public-updates"))]
#[test]
fn update_319_local_build_start_has_no_update_button() {
    let mut start = start_app(960., true);
    let labels = laid_out_labels(&mut start);
    for icon in [ui::Icon::Refresh, ui::Icon::SyncProblem] {
        assert!(
            !labels
                .iter()
                .any(|(text, _)| *text == icon.codepoint().to_string())
        );
    }
    let gear = label_bounds(&mut start, &ui::Icon::Settings.codepoint().to_string()).unwrap();
    assert!((start.size.width - 10. - 15. - gear.center().x).abs() < 0.5);
}

#[cfg(not(feature = "public-updates"))]
#[test]
fn update_311_local_build_has_no_check_or_restart_action() {
    let mut settings =
        open_settings_tab(start_app(960., false), settings_view::SettingsTab::General);
    let labels = laid_out_labels(&mut settings);
    assert!(labels.iter().any(|(text, _)| text == "Local build"));
    assert!(!labels.iter().any(|(text, _)| text == "Check Now"));
    let mut pdf = fixture(1000.);
    pdf.send_pdf(P::Overflow(Some(pdf_window::Bar::Main)));
    pdf.settle(vec![]);
    assert!(label_bounds(&mut pdf, "Restart to Update").is_none());
}
