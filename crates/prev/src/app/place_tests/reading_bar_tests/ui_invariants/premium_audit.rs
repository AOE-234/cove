//! Views for Premium pass A's before-and-after pictures: each of the ten
//! small-things decisions shown in Cove light and dark (and a bright custom
//! accent where colour is the point). Part of the canonical contact sheet,
//! driven by `tools/ui-visual-audit.zsh`; written against interfaces that
//! existed before the pass, so the same views render the old build too.

use super::*;
use prev::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};

fn renderer() -> iced::Renderer {
    iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap()
}

/// Draws `make()` in a bare window with the pointer resting at `at`; with
/// `wait`, long enough for hover help to open.
pub(super) fn hovered_element<'a>(
    make: impl Fn() -> Element<'a, ()>,
    size: Size,
    at: iced::Point,
    theme: &Theme,
    wait: bool,
) -> ::image::RgbaImage {
    let mut renderer = renderer();
    let cursor = mouse::Cursor::Available(at);
    let mut cache = Cache::default();
    let start = Instant::now();
    let end = if wait {
        start + Duration::from_millis(650)
    } else {
        start
    };
    for moved in [true, false] {
        let now = if moved { start } else { end };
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

/// Rests the pointer on `at` in `app` until its hover help opens.
pub(super) fn hover_until_tip(app: &mut App, at: iced::Point) {
    app.pointer = mouse::Cursor::Available(at);
    let moved = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    app.deliver(moved);
    let now = Instant::now() + Duration::from_millis(650);
    let opened = app.pass(&[Event::Window(window::Event::RedrawRequested(now))]);
    app.deliver(opened);
}

/// The selection pill above a selected line, with two buttons.
pub(super) fn pill_layer<'a>() -> (selection_pill::Placement, impl Fn() -> Element<'a, ()>) {
    let placement = selection_pill::place(PlacementInput {
        first_line: Rectangle::new(iced::Point::new(100., 200.), Size::new(200., 20.)),
        last_line: Rectangle::new(iced::Point::new(100., 200.), Size::new(200., 20.)),
        viewport: Rectangle::new(iced::Point::ORIGIN, Size::new(800., 600.)),
        column_right: 700.,
        margin_edge: 800.,
        button_count: 2,
        pointer: None,
    });
    let make = move || {
        selection_pill::overlay(
            placement,
            vec![
                PillAction {
                    glyph: PillGlyph::Icon(ui::Icon::ContentCopy),
                    tip: "Copy ⌘C".into(),
                    on_press: (),
                },
                PillAction {
                    glyph: PillGlyph::Icon(ui::Icon::Search),
                    tip: "Look Up ⌃⌘D".into(),
                    on_press: (),
                },
            ],
            false,
            None,
        )
    };
    (placement, make)
}

fn save(img: ::image::RgbaImage, out: &Path, name: &str) {
    img.save(out.join(name)).unwrap();
}

/// A Start window listing `names` as recent files.
pub(super) fn start_listing(names: &[&str]) -> App {
    let mut app = start_app(960., true);
    let files = names
        .iter()
        .map(|name| {
            let path = app._dir.path().join(name);
            std::fs::write(&path, SAMPLE_MD).unwrap();
            start::RecentFile {
                path,
                preview: None,
                modified: None,
            }
        })
        .collect();
    app.prev.recent_files = files;
    app.settle(vec![]);
    app
}

/// A photo window of several similarly named photos, with its thumbnail
/// sidebar open.
pub(super) fn photo_folder() -> App {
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
            let shade = 120 + 30 * i as u8;
            ::image::RgbaImage::from_pixel(320, 240, ::image::Rgba([shade, 140, 110, 255]))
                .save(&path)
                .unwrap();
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
    if !app.prev.images_mut(id).is_some_and(|images| images.sidebar_shown()) {
        app.deliver(vec![Message::Image(id, I::ToggleSidebar)]);
    }
    finish(&mut app);
    app
}

pub(super) fn views(out: &Path) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let themes = [
        (
            "light",
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true),
        ),
        (
            "dark",
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true),
        ),
    ];
    let yellow = ui::scheme::theme(
        "Custom Yellow".into(),
        Color::from_rgb8(255, 230, 0),
        false,
        false,
    );

    // 1. The badge beside tools already on the markup bar (Customize sheet).
    let mut pdf = fixture(1100.);
    let doc = pdf.doc();
    pdf.deliver(vec![
        Message::Pdf(doc, P::ToggleMarkupBar),
        Message::Pdf(doc, P::Overflow(Some(pdf_window::Bar::Main))),
    ]);
    finish(&mut pdf);
    let item = label_bounds(&mut pdf, &prev::fl!("toolbar-customize"))
        .expect("Customize Toolbar menu item");
    toolbar_click(&mut pdf, item.center());
    finish(&mut pdf);
    pdf.pointer = mouse::Cursor::Unavailable;
    for (mode, theme) in &themes {
        render_with_theme(&mut pdf, theme.clone(), out, &format!("51-pa1-badge-{mode}.png"));
    }
    render_with_theme(&mut pdf, yellow.clone(), out, "51-pa1-badge-yellow-light.png");

    // 2. The search ring: Start with text but no focus, Start focused and
    //    empty, Markdown with text after clicking the page.
    for (mode, theme) in &themes {
        let mut start = start_app(960., true);
        let id = start.id;
        start.deliver(vec![Message::StartQuery(id, "Latin".into())]);
        start.settle(vec![]);
        render_with_theme(&mut start, theme.clone(), out, &format!("52-pa2-start-typed-unfocused-{mode}.png"));
        let mut empty = start_app(960., true);
        toolbar_click(&mut empty, iced::Point::new(480., 27.));
        empty.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut empty, theme.clone(), out, &format!("52-pa2-start-focused-empty-{mode}.png"));
        let mut md = markdown_app(1040.);
        let label = label_bounds(&mut md, &prev::fl!("markdown-search")).expect("Markdown search");
        toolbar_click(&mut md, label.center());
        type_text_in_app(&mut md, "Week");
        toolbar_click(&mut md, iced::Point::new(520., 420.));
        md.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut md, theme.clone(), out, &format!("52-pa2-markdown-typed-unfocused-{mode}.png"));
    }

    // 3 & 4. The selection pill: hovered (fill), then resting long enough
    //        for its help to open.
    let (placement, make) = pill_layer();
    let first = iced::Point::new(
        placement.bounds.x + selection_pill::PILL_PAD + selection_pill::BUTTON_SIZE / 2.,
        placement.bounds.y + selection_pill::PILL_PAD + selection_pill::BUTTON_SIZE / 2.,
    );
    for (mode, theme) in &themes {
        save(
            hovered_element(&make, Size::new(800., 600.), first, theme, false),
            out,
            &format!("53-pa3-pill-hover-{mode}.png"),
        );
        save(
            hovered_element(&make, Size::new(800., 600.), first, theme, true),
            out,
            &format!("54-pa4-pill-tooltip-{mode}.png"),
        );
    }

    // 4. Hover help on the reading bar and on Start.
    for (mode, theme) in &themes {
        let mut pdf = fixture(900.);
        hover_until_tip(&mut pdf, iced::Point::new(110., 27.));
        render_with_theme(&mut pdf, theme.clone(), out, &format!("54-pa4-reading-bar-tooltip-{mode}.png"));
        let mut start = start_app(960., true);
        let tree = inspect_geometry(&mut start);
        let settings = tree
            .texts
            .iter()
            .filter(|(_, r)| r.y < 54. && r.x > 960. - 80.)
            .map(|(_, r)| *r)
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .expect("Start's Settings button");
        hover_until_tip(&mut start, settings.center());
        render_with_theme(&mut start, theme.clone(), out, &format!("54-pa4-start-tooltip-{mode}.png"));
    }

    // 5. Recent-file names in Grid and List, one long enough for two lines
    //    with descenders.
    let names = [
        "Quiz typography - graphing jumpy groups (Spring).pdf",
        "Quiz answers.md",
        "Lab report - pigment yields.md",
    ];
    for (mode, theme) in &themes {
        for view in [
            prev_store::settings::StartView::Grid,
            prev_store::settings::StartView::List,
        ] {
            let mut app = start_listing(&names);
            let id = app.id;
            app.deliver(vec![Message::StartView(id, view)]);
            app.settle(vec![]);
            let view = format!("{view:?}").to_lowercase();
            render_with_theme(&mut app, theme.clone(), out, &format!("55-pa5-start-{view}-{mode}.png"));
        }
    }

    // 6. Rename in PDF and Photo.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1040.);
        pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleNamePopover)]);
        pdf.settle(vec![]);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("56-pa6-pdf-rename-{mode}.png"));
        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::Named(true))]);
        photo.settle(vec![]);
        render_with_theme(&mut photo, theme.clone(), out, &format!("56-pa6-photo-rename-{mode}.png"));
    }

    // 7. Selected text in Start's search.
    for (mode, theme) in &themes {
        let mut start = start_app(960., true);
        toolbar_click(&mut start, iced::Point::new(480., 27.));
        type_text_in_app(&mut start, "Latin");
        // What ⌘F does on Start: focus the filter and select its text.
        let field = match &start.prev.windows[&start.id].active_tab().content {
            Content::Start(s) => s.search.clone(),
            Content::Document(_) => unreachable!(),
        };
        start.absorb(iced::widget::operation::select_all(field));
        start.settle(vec![]);
        start.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut start, theme.clone(), out, &format!("57-pa7-start-selection-{mode}.png"));
    }

    // 8. Photo names in the thumbnail sidebar.
    for (mode, theme) in &themes {
        let mut photos = photo_folder();
        render_with_theme(&mut photos, theme.clone(), out, &format!("58-pa8-photo-names-{mode}.png"));
    }

    // 9. Share destinations and the assistant choice in Settings.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1000.);
        pdf.prev.focused = Some(pdf.id);
        pdf.deliver(vec![Message::External(crate::External::Share(
            prev::share_macos::Event::Customize,
        ))]);
        pdf.settle(vec![]);
        // Two added apps whose rows carry a detail line under the name.
        for (label, kind, present) in [
            ("Gradebook", prev::share_macos::AppKind::Web, true),
            ("Old Scanner", prev::share_macos::AppKind::Missing, false),
        ] {
            pdf.prev.share_customizer_entries.push(prev::share_macos::ShareEntry {
                id: label.into(),
                label: label.into(),
                sf_symbol: None,
                app_path: None,
                kind: Some(kind),
                present,
            });
        }
        pdf.settle(vec![]);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("59-pa9-share-destinations-{mode}.png"));
        let mut start = start_app(960., true);
        start.prev.windows.get_mut(&start.id).unwrap().settings_open = true;
        start.prev.settings_tab = settings_view::SettingsTab::Assistant;
        start.settle(vec![]);
        render_with_theme(&mut start, theme.clone(), out, &format!("59-pa9-assistant-choice-{mode}.png"));
    }

    // 10. Popover text: PDF More, Laser Options, Markdown More, Photo More.
    for (mode, theme) in &themes {
        let mut more = fixture(1100.);
        more.deliver(vec![Message::Pdf(more.doc(), P::Overflow(Some(pdf_window::Bar::Main)))]);
        more.settle(vec![]);
        render_with_theme(&mut more, theme.clone(), out, &format!("60-pa10-pdf-more-{mode}.png"));
        let mut laser = fixture(1100.);
        laser.deliver(vec![
            Message::Pdf(
                laser.doc(),
                P::Laser(prev::pdf::window::laser::Event::SetTail(true)),
            ),
            Message::Pdf(laser.doc(), P::Laser(prev::pdf::window::laser::Event::Button)),
        ]);
        laser.settle(vec![]);
        // The first press turns the laser on; the next opens its options.
        laser.deliver(vec![Message::Pdf(
            laser.doc(),
            P::Laser(prev::pdf::window::laser::Event::Button),
        )]);
        laser.settle(vec![]);
        render_with_theme(&mut laser, theme.clone(), out, &format!("60-pa10-laser-options-{mode}.png"));
        let mut md = markdown_app(1040.);
        md.deliver(vec![Message::Markdown(md.doc(), M::More(true))]);
        md.settle(vec![]);
        render_with_theme(&mut md, theme.clone(), out, &format!("60-pa10-markdown-more-{mode}.png"));
        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
        photo.settle(vec![]);
        render_with_theme(&mut photo, theme.clone(), out, &format!("60-pa10-photo-more-{mode}.png"));
    }
}
