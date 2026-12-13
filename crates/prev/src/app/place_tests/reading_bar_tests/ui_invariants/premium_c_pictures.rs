//! Premium pass C's frames of the canonical contact sheet (71 onward): the
//! screens the on-screen audit found wanting, in light and dark. Written by
//! `tools/ui-visual-audit.zsh` through `ui_audit_contact_sheet`. This module
//! uses only what the app had before Pass C, so the same frames can be made
//! from an older build for before-and-after pictures. Synthetic files only.

use super::*;

pub(super) const NOTES_MD: &str = "# Coastal Watershed Survey Lab Notes\n\n\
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

pub(super) fn notes_app(width: f32) -> App {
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

/// A light-paper diagram: an opaque cream page with dark lines.
const CREAM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"><rect width="600" height="400" fill="#faf3e3"/><circle cx="150" cy="200" r="60" fill="none" stroke="#3a3a3a" stroke-width="6"/><path d="M210 200 H390" stroke="#b8573b" stroke-width="6"/><rect x="390" y="150" width="120" height="100" rx="12" fill="none" stroke="#3a3a3a" stroke-width="6"/></svg>"##;

/// Light marks on a clear canvas: an icon meant for a dark page.
const WHITE_ICON_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><circle cx="100" cy="100" r="60" fill="none" stroke="#ffffff" stroke-width="14"/></svg>"##;

fn svg_document(name: &str, bytes: &[u8], width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "placeholder.png",
        |path| {
            ::image::RgbaImage::from_pixel(16, 16, ::image::Rgba([200, 200, 200, 255]))
                .save(path)
                .unwrap();
        },
        held,
    );
    let svg_path = app._dir.path().join(name);
    std::fs::write(&svg_path, bytes).unwrap();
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

/// Start listing an SVG drawing, a photo, notes and a PDF, each with the
/// picture the preview helper's own drawing code makes of it (none where it
/// makes none).
fn start_with_drawing(width: f32) -> App {
    let mut start = start_app(width, false);
    let dir = start._dir.path().to_owned();
    let drawing = dir.join("Metabolic Pathway Diagram.svg");
    std::fs::write(&drawing, CREAM_SVG).unwrap();
    let photo = dir.join("Bench photo.png");
    ::image::RgbaImage::from_fn(320, 240, |x, y| {
        ::image::Rgba([180 + (x % 60) as u8, 120 + (y % 80) as u8, 90, 255])
    })
    .save(&photo)
    .unwrap();
    let notes = dir.join("Field Survey Lab Notes.md");
    std::fs::write(&notes, NOTES_MD).unwrap();
    // The test app starts with previews off; the frames show them on.
    start.prev.recent_previews = true;
    start.recent(&[drawing.clone(), photo.clone(), notes]);
    for path in [drawing, photo] {
        let extension = path.extension().unwrap().to_str().unwrap().to_owned();
        let mut file = std::fs::File::open(&path).unwrap();
        let outcome = prev::preview_helper::render_from(&path, &mut file, &extension);
        let prev::preview_helper::Outcome::Picture {
            width,
            height,
            pixels,
            pages,
        } = outcome
        else {
            continue;
        };
        let Some(key) = start
            .prev
            .recent()
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| file.preview.clone())
        else {
            continue;
        };
        let _ = start.prev.previews.want([key.clone()]);
        let _ = start.prev.previews.made(
            key.clone(),
            Some(key),
            start::preview::Made::Picture(
                iced::widget::image::Handle::from_rgba(width, height, pixels),
                None,
                pages,
            ),
            true,
        );
    }
    start.settle(vec![]);
    start
}

/// Writes Pass C's frames into `out`.
pub(super) fn contact_sheet_frames(out: &Path) {
    use pdf_window::{Bar, Message as P};
    let light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    let both = |app: &mut App, name: &str| {
        render_with_theme(app, light.clone(), out, &format!("{name}-light.png"));
        render_with_theme(app, dark.clone(), out, &format!("{name}-dark.png"));
    };

    // C1: the Markdown contents list with numbered headings.
    let mut contents = notes_app(1040.);
    contents.deliver(vec![Message::Markdown(contents.doc(), M::Outline)]);
    contents.settle(vec![]);
    both(&mut contents, "71-pc-markdown-contents");

    // C2 and C4: the reading column on a maximised 27-inch window, with a
    // long code line, a table and inline math.
    let mut wide = notes_app(1920.);
    both(&mut wide, "72-pc-markdown-column-math-1920");

    // C3 and C5: Start with an SVG drawing, in Grid and List, at Start's
    // opening size.
    let mut start = start_with_drawing(1100.);
    both(&mut start, "73-pc-start-svg-grid");
    let id = start.id;
    start.deliver(vec![Message::StartView(id, prev_store::settings::StartView::List)]);
    start.settle(vec![]);
    both(&mut start, "74-pc-start-svg-list");

    // C6 and C9: a PDF's More menu with nothing to undo.
    let mut more = fixture(1100.);
    more.deliver(vec![Message::Pdf(more.doc(), P::Overflow(Some(Bar::Main)))]);
    more.settle(vec![]);
    both(&mut more, "75-pc-pdf-more-menu");
    for (name, label) in [
        ("75-pc-pdf-layout", "Page Layout"),
        ("75-pc-pdf-paper", "Paper"),
        ("75-pc-pdf-split", "Split View"),
        ("75-pc-pdf-locks", "Reading Locks"),
        ("75-pc-pdf-tools", "Page Tools"),
    ] {
        toolbar_click_label(&mut more, label);
        both(&mut more, name);
        toolbar_click_label(&mut more, label);
    }

    // C7: Settings, General (top and bottom), Storage, Agents with outside
    // control off, and Appearance.
    let mut settings = start_app(960., false);
    settings.prev.windows.get_mut(&settings.id).unwrap().settings_open = true;
    settings.prev.settings.outside_control = false;
    // Long saved places, so Storage shows its middle-shortened paths.
    // Only shown, never created.
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let deep = home.join("Library/Application Support/prev-dev/Grading 2026/Fall term");
    settings.prev.settings.signatures = deep.join("Teaching assistant signatures");
    settings.prev.settings.versions = deep.join("Earlier versions of graded work");
    settings.prev.settings.bookmarks = deep.join("Bookmarks for every course.json");
    settings.prev.reset_storage_drafts();
    for (tab, name) in [
        (
            settings_view::SettingsTab::General,
            "76-pc-settings-general",
        ),
        (
            settings_view::SettingsTab::Reading,
            "76-pc-settings-reading",
        ),
        (
            settings_view::SettingsTab::Shortcuts,
            "76-pc-settings-shortcuts",
        ),
        (
            settings_view::SettingsTab::Assistant,
            "76-pc-settings-assistant",
        ),
        (
            settings_view::SettingsTab::Storage,
            "78-pc-settings-storage",
        ),
        (
            settings_view::SettingsTab::AssistantAgents,
            "79-pc-settings-agents-off",
        ),
        (
            settings_view::SettingsTab::Appearance,
            "80-pc-settings-appearance",
        ),
    ] {
        settings.prev.settings_tab = tab;
        settings.settle(vec![]);
        both(&mut settings, name);
        if tab == settings_view::SettingsTab::Shortcuts {
            use prev::shortcuts::ToolKey;
            let stone = ui::scheme::theme_with_tone(
                "Cove".into(), ui::scheme::COVE_SEED, false, true, ui::scheme::CoveTone::SoftStone,
            );
            render_with_theme(&mut settings, stone, out, "76-pc-settings-shortcuts-stone.png");
            use crate::app::shortcut_editor::Edit;
            settings.deliver(vec![Message::ShortcutEdit(settings.id, Edit::Record(Action::Tool(ToolKey::Pen)))]);
            settings.settle(vec![]);
            both(&mut settings, "76-pc-shortcuts-record");
            settings.deliver(vec![Message::Key(settings.id, Key::Character("e".into()), Modifiers::empty())]);
            settings.settle(vec![]);
            both(&mut settings, "76-pc-shortcuts-conflict");
            settings.deliver(vec![Message::ShortcutEdit(settings.id, Edit::Cancel)]);
            settings.settle(vec![]);
        }
        if tab == settings_view::SettingsTab::General {
            // Scrolled to the end, where the last note meets the footer.
            let scrolled = iced::Point::new(480., 400.);
            settings.pointer = mouse::Cursor::Available(scrolled);
            settings.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y: -4000. },
            })]);
            both(&mut settings, "77-pc-settings-general-end");
        }
    }

    settings.prev.settings_tab = settings_view::SettingsTab::Reading;
    settings.prev.more_reading_options = true;
    settings.frame(TITLE_BAR, Size::new(420., 720.), false);
    both(&mut settings, "76-pc-settings-reading-narrow");

    // C8: a cream diagram with its own page, and white marks on a clear
    // canvas (dark backdrop, chosen swatch ringed in dark mode).
    let mut cream = svg_document("Metabolic Pathway Diagram.svg", CREAM_SVG, 1100.);
    both(&mut cream, "81-pc-svg-cream-diagram");
    let mut icon = svg_document("White icon.svg", WHITE_ICON_SVG, 1100.);
    both(&mut icon, "82-pc-svg-white-icon");
}
