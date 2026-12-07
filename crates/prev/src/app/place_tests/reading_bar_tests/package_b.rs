//! Package B workflows through the real widgets and document worker.

use super::*;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::engine::Engine;
use prev_store::settings::AssistantMode;

fn survey(path: &Path) {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [6 0 R] /Resources << /Font << /F1 5 0 R >> /XObject << /Im 7 0 R >> >> >>".to_vec(),
        pdf_fixtures::stream_object("", b"
0.22 0.25 0.28 rg
BT /F1 29 Tf 64 690 Td (Coastal survey) Tj ET
BT /F1 12 Tf 64 658 Td (Field notes for the north shore transect) Tj ET
BT /F1 11 Tf 64 555 Td (Observations) Tj 17 TL T* (The upper shore was dry at the start of the survey.) Tj T* (Wave exposure increased toward the end of the transect.) Tj T* (The samples reflect conditions at low tide.) Tj ET
q 485 0 0 30 64 618 cm /Im Do Q
"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [64 618 550 648] /Border [0 0 0] /Dest [3 0 R /Fit] >>".to_vec(),
        pdf_fixtures::stream_object(
            "/Type /XObject /Subtype /Image /Width 4 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &[39, 56, 62, 71, 100, 103, 111, 144, 139, 159, 182, 173],
        ),
    ];
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

fn survey_window(width: f32) -> App {
    let mut app = App::open_with("Coastal survey.pdf", survey, |app, opening| {
        app.held = Some(Held::new());
        app.absorb(opening);
    });
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    app
}

fn pdf_message(app: &mut App, message: pdf_window::Message) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

fn tool(app: &mut App, tool: Tool) {
    pdf_message(app, pdf_window::Message::Edit(EditMessage::SetTool(tool)));
}

fn page_position(app: &mut App, point: Point) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (x, y) = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, point)
        .unwrap();
    let at = iced::Point::new(bounds.x + x - offset.x, bounds.y + y - offset.y);
    assert!(bounds.contains(at), "{at:?} is outside {bounds:?}");
    at
}

fn note_at(app: &mut App, x: f32, y: f32) {
    tool(app, Tool::Note);
    let at = page_position(app, Point::new(x, y));
    toolbar_click(app, at);
    assert!(app.pdf().viewer().unwrap().edit.text.is_some());
}

fn press_key(app: &mut App, named: keyboard::key::Named, modifiers: Modifiers) {
    let key = keyboard::Key::Named(named);
    app.settle(vec![Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })]);
}

fn document_path(app: &App) -> PathBuf {
    let Content::Document(document) = &app.prev.windows[&app.id].active_tab().content else {
        panic!("no document")
    };
    document.path.clone()
}

fn annotations(app: &App) -> &[Annotation] {
    &app.pdf().viewer().unwrap().markup[&0].annotations
}

#[test]
fn note_command_return_closes_and_autosaves_with_multiline_undo_redo() {
    let mut app = fixture(1000.);
    let path = document_path(&app);
    note_at(&mut app, 135., 160.);
    type_text_in_app(&mut app, "First line");
    press_key(&mut app, keyboard::key::Named::Enter, Modifiers::empty());
    type_text_in_app(&mut app, "Second line");
    assert_eq!(
        app.pdf()
            .viewer()
            .unwrap()
            .edit
            .text
            .as_ref()
            .unwrap()
            .content
            .text()
            .trim_end_matches('\n'),
        "First line\nSecond line"
    );
    press_key(&mut app, keyboard::key::Named::Enter, Modifiers::LOGO);
    assert!(app.pdf().viewer().unwrap().edit.text.is_none());
    finish(&mut app);
    let expected = "First line\nSecond line";
    assert_eq!(annotations(&app)[0].contents, expected);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !super::super::super::save_tests::notes_on_disk(&path)
        .iter()
        .any(|note| note == expected)
    {
        assert!(Instant::now() < deadline, "note did not autosave");
        finish(&mut app);
    }

    app.shortcut(Action::Undo);
    finish(&mut app);
    assert!(annotations(&app).is_empty());
    app.shortcut(Action::Redo);
    finish(&mut app);
    assert_eq!(annotations(&app)[0].contents, expected);
}

#[test]
fn note_escape_done_delete_and_outside_click_discard_blank_drafts_or_keep_text() {
    use keyboard::key::Named::Escape;
    let mut app = fixture(1000.);
    let outside = page_position(&mut app, Point::new(72., 105.));
    for close in ["escape", "done", "outside", "delete"] {
        note_at(&mut app, 135., 160.);
        if close == "delete" {
            type_text_in_app(&mut app, "Do not keep this");
        }
        match close {
            "escape" => press_key(&mut app, Escape, Modifiers::empty()),
            "done" => toolbar_click_label(&mut app, "Done"),
            "outside" => toolbar_click(&mut app, outside),
            _ => {
                let done = label_bounds(&mut app, "Done").unwrap();
                let trash = iced::Point::new(done.x + done.width - 1., done.y - 134.);
                toolbar_click(&mut app, trash);
            }
        }
        let viewer = app.pdf().viewer().unwrap();
        assert!(viewer.edit.text.is_none(), "{close}");
        assert!(!viewer.edit.history.can_undo(), "{close} added history");
        assert!(annotations(&app).is_empty(), "{close}");
    }
    for (close, x) in [("outside", 135.), ("escape", 210.), ("done", 285.)] {
        note_at(&mut app, x, 160.);
        type_text_in_app(&mut app, close);
        match close {
            "outside" => toolbar_click(&mut app, outside),
            "escape" => press_key(&mut app, Escape, Modifiers::empty()),
            _ => toolbar_click_label(&mut app, "Done"),
        }
        finish(&mut app);
        assert!(app.pdf().viewer().unwrap().edit.text.is_none());
        assert!(annotations(&app).iter().any(|note| note.contents == close));
    }
}

#[test]
fn eraser_clicks_and_sweeps_live_with_undo_and_redo() {
    let mut app = survey_window(1100.);
    let disk = prev_pdf::mupdf_engine::MupdfEngine
        .open(&document_path(&app))
        .unwrap();
    let baseline = disk.display(0).unwrap();
    let links = disk.links(0).unwrap();
    assert_eq!(links.len(), 1);
    let stroke = |id, x| {
        let top = Point::new(x, 130.);
        let bottom = Point::new(x + 20., 190.);
        Annotation::new(
            id,
            Kind::Ink(vec![vec![top, bottom]]),
            Rect::new(top.x, top.y, bottom.x, bottom.y),
        )
    };
    let mark = Annotation::new("redaction", Kind::Redact, Rect::new(320., 140., 345., 180.));
    let note = Annotation::new("sticky", Kind::Note, Rect::new(440., 153., 454., 167.));
    for annotation in [stroke("click", 120.), stroke("swipe", 220.), mark, note] {
        pdf_message(
            &mut app,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        );
    }
    finish(&mut app);
    let before = annotations(&app).to_vec();
    assert_eq!(before.len(), 4);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let disk = prev_pdf::mupdf_engine::MupdfEngine
            .open(&document_path(&app))
            .unwrap();
        if disk.annotations(0).unwrap().len() == 4 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "original markup did not autosave"
        );
        finish(&mut app);
    }
    let selected_point = page_position(&mut app, Point::new(130., 160.));
    tool(&mut app, Tool::Eraser);
    move_pointer(&mut app, selected_point);
    let hover = reading_image(&mut app, false);
    app.pointer = mouse::Cursor::Unavailable;
    let idle = reading_image(&mut app, false);
    assert_ne!(hover, idle, "eraser hover has no outline");

    toolbar_click(&mut app, selected_point);
    finish(&mut app);
    assert!(!annotations(&app).iter().any(|a| a.id == "click"));
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert!(annotations(&app).contains(&before[0]));
    app.shortcut(Action::Redo);
    finish(&mut app);
    assert!(!annotations(&app).iter().any(|a| a.id == "click"));

    let start = page_position(&mut app, Point::new(165., 160.));
    let end = page_position(&mut app, Point::new(470., 160.));
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(&mut app, end);
    // The worker receives the sweep before button release.
    finish(&mut app);
    assert!(annotations(&app).is_empty());
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    for _ in 0..3 {
        app.shortcut(Action::Undo);
        finish(&mut app);
    }
    assert_eq!(annotations(&app).len(), 3);
    assert!(
        before
            .iter()
            .filter(|a| a.id != "click")
            .all(|a| annotations(&app).contains(a))
    );
    for _ in 0..3 {
        app.shortcut(Action::Redo);
        finish(&mut app);
    }
    assert!(annotations(&app).is_empty());
    let deadline = Instant::now() + Duration::from_secs(5);
    let disk = loop {
        let read = prev_pdf::mupdf_engine::MupdfEngine
            .open(&document_path(&app))
            .unwrap();
        if !read
            .annotations(0)
            .unwrap()
            .iter()
            .any(|annotation| annotation.kind.is_editable())
        {
            break read;
        }
        assert!(Instant::now() < deadline, "erasures did not autosave");
        finish(&mut app);
    };
    assert_eq!(disk.links(0).unwrap(), links);
    let area = prev_pdf::geometry::PixelRect {
        x: 0,
        y: 0,
        width: 612,
        height: 792,
    };
    let after = disk.display(0).unwrap();
    assert_eq!(
        after.render(1., area).unwrap().pixels,
        baseline.render(1., area).unwrap().pixels
    );
}

#[test]
fn eraser_undo_preserves_annotation_stacking_order() {
    let mut app = survey_window(1100.);
    let mut white_box =
        Annotation::new("white-box", Kind::Square, Rect::new(100., 120., 260., 220.));
    white_box.style.color = Some(prev_pdf::annotation::Rgb::new(0.8, 0.8, 0.8));
    white_box.style.fill = Some(prev_pdf::annotation::Rgb::new(1., 1., 1.));
    white_box.style.line_width = 1.;

    let mut red_check = Annotation::new(
        "red-check",
        Kind::Ink(vec![vec![
            Point::new(150., 170.),
            Point::new(175., 195.),
            Point::new(215., 145.),
        ]]),
        Rect::new(150., 145., 215., 195.),
    );
    red_check.style.color = Some(prev_pdf::annotation::Rgb::new(1., 0., 0.));
    red_check.style.line_width = 4.;

    for annotation in [white_box, red_check] {
        pdf_message(
            &mut app,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 0,
                annotation,
            }))),
        );
    }
    finish(&mut app);
    assert_eq!(
        annotations(&app)
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        vec!["white-box", "red-check"]
    );

    // Click an exposed corner of the white rectangle with Eraser, wait for
    // autosave to disk so we know the post-Undo readback comes from Undo, then
    // press Undo once.
    tool(&mut app, Tool::Eraser);
    let corner = page_position(&mut app, Point::new(112., 132.));
    toolbar_click(&mut app, corner);
    finish(&mut app);
    assert_eq!(
        annotations(&app)
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        vec!["red-check"]
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let read = prev_pdf::mupdf_engine::MupdfEngine
            .open(&document_path(&app))
            .unwrap();
        let ids: Vec<_> = read
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        if ids == ["red-check"] {
            break;
        }
        assert!(Instant::now() < deadline, "erase did not autosave: {ids:?}");
        finish(&mut app);
    }

    app.shortcut(Action::Undo);
    finish(&mut app);
    assert_eq!(
        annotations(&app)
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        vec!["white-box", "red-check"]
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let disk = loop {
        let read = prev_pdf::mupdf_engine::MupdfEngine
            .open(&document_path(&app))
            .unwrap();
        let ids: Vec<_> = read
            .annotations(0)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        if ids == ["white-box", "red-check"] {
            break read;
        }
        assert!(Instant::now() < deadline, "undo did not autosave: {ids:?}");
        finish(&mut app);
    };
    let area = prev_pdf::geometry::PixelRect {
        x: 140,
        y: 135,
        width: 85,
        height: 70,
    };
    let rendered = disk.display(0).unwrap().render(1., area).unwrap();
    let red_pixels = rendered
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 180 && px[1] < 90 && px[2] < 90)
        .count();
    assert!(
        red_pixels > 100,
        "red check hidden behind restored rectangle: {red_pixels}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn eraser_undo_on_sticky_note_restores_popup_entry() {
    let page_annots = |path: &std::path::Path| -> Vec<(i32, String)> {
        let bytes = std::fs::read(path).unwrap();
        let raw = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
        let page = raw.load_pdf_page(0).unwrap();
        let Some(annots) = page.object().get_dict("Annots").unwrap() else {
            return Vec::new();
        };
        let count = annots.len().unwrap();
        (0..count as i32)
            .map(|i| {
                let entry = annots.get_array(i).unwrap().unwrap();
                let xref = entry.as_indirect().unwrap();
                let subtype = String::from_utf8(
                    entry
                        .get_dict("Subtype")
                        .unwrap()
                        .unwrap()
                        .as_name()
                        .unwrap(),
                )
                .unwrap();
                (xref, subtype)
            })
            .collect()
    };

    let mut app = survey_window(1100.);
    note_at(&mut app, 180., 160.);
    type_text_in_app(&mut app, "Score 8/10");
    press_key(&mut app, keyboard::key::Named::Enter, Modifiers::empty());
    type_text_in_app(&mut app, "Show units.");
    press_key(&mut app, keyboard::key::Named::Enter, Modifiers::LOGO);
    finish(&mut app);
    let path = document_path(&app);
    let deadline = Instant::now() + Duration::from_secs(5);
    let before = loop {
        let entries = page_annots(&path);
        if entries.iter().any(|(_, kind)| kind == "Text") {
            break entries;
        }
        assert!(
            Instant::now() < deadline,
            "note did not autosave: {entries:?}"
        );
        finish(&mut app);
    };
    let subtypes: Vec<_> = before.iter().map(|(_, s)| s.as_str()).collect();
    assert_eq!(subtypes, vec!["Link", "Text", "Popup"]);

    let pin = annotations(&app)
        .iter()
        .find(|a| a.kind == Kind::Note)
        .unwrap()
        .rect;
    let pin_center = page_position(
        &mut app,
        Point::new((pin.x0 + pin.x1) * 0.5, (pin.y0 + pin.y1) * 0.5),
    );
    tool(&mut app, Tool::Eraser);
    toolbar_click(&mut app, pin_center);
    finish(&mut app);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let entries = page_annots(&path);
        if entries.len() == 1 {
            assert_eq!(entries[0].1, "Link");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "erase did not autosave: {entries:?}"
        );
        finish(&mut app);
    }

    app.shortcut(Action::Undo);
    finish(&mut app);
    let deadline = Instant::now() + Duration::from_secs(5);
    let after_undo = loop {
        let entries = page_annots(&path);
        if entries.len() == before.len() {
            break entries;
        }
        assert!(
            Instant::now() < deadline,
            "undo did not autosave: {entries:?}"
        );
        finish(&mut app);
    };
    assert_eq!(after_undo, before);

    app.shortcut(Action::Redo);
    finish(&mut app);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let entries = page_annots(&path);
        if entries.len() == 1 {
            assert_eq!(entries[0].1, "Link");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "redo did not autosave: {entries:?}"
        );
        finish(&mut app);
    }
}

fn preferences(app: &mut App) {
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
}

fn settings_tab(app: &mut App, tab: settings_view::SettingsTab) {
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = true;
    app.prev.settings_tab = tab;
    app.settle(vec![]);
}

#[test]
fn settings_show_only_controls_for_the_selected_mac_mode() {
    use settings_view::SettingsTab;
    let mut app = fixture(950.);
    preferences(&mut app);
    app.prev.model_form.found = assistant::Found::NoServer;
    app.prev.settings.system_accent = false;
    settings_tab(&mut app, SettingsTab::Appearance);
    for label in [
        "System",
        "Light",
        "Dark",
        "Cove",
        "System Accent",
        "Custom",
        "Animations",
        "Show previews of recent files",
    ] {
        assert!(label_bounds(&mut app, label).is_some(), "{label}");
    }
    for label in [
        "Hide the toolbar when the pointer leaves",
        "Corner radius",
        "Overlay transparency",
    ] {
        assert!(label_bounds(&mut app, label).is_none(), "{label}");
    }
    settings_tab(&mut app, SettingsTab::Assistant);
    for label in [
        "Separate AI app",
        "Built-in side panel",
        "No app chosen",
        "Choose…",
    ] {
        assert!(label_bounds(&mut app, label).is_some(), "{label}");
    }
    assert!(label_bounds(&mut app, "Add a model").is_none());
    assert!(label_bounds(&mut app, "Clear").is_none());
    app.prev.settings.reading_assistant_app = Some("/Applications/Claude.app".into());
    assert!(label_bounds(&mut app, "Claude").is_some());
    toolbar_click_label(&mut app, "Clear");
    assert!(app.prev.settings.reading_assistant_app.is_none());

    toolbar_click_label(&mut app, "Built-in side panel");
    assert_eq!(app.prev.settings.assistant_mode, AssistantMode::SidePanel);
    assert!(label_bounds(&mut app, "Add a model").is_some());
    assert!(label_bounds(&mut app, "No app chosen").is_none());
    assert!(label_bounds(&mut app, "Choose…").is_none());
    toolbar_click_label(&mut app, "Separate AI app");
    assert_eq!(app.prev.settings.assistant_mode, AssistantMode::ExternalApp);
    assert!(label_bounds(&mut app, "Add a model").is_none());
}

fn assistant_open(app: &App) -> bool {
    app.prev.windows[&app.id]
        .active_tab()
        .assistant
        .as_ref()
        .is_some_and(|panel| panel.open)
}

fn coral_count(image: &::image::RgbaImage, region: Rectangle, dark: bool) -> usize {
    let expected = if dark {
        [60, 56, 52, 255]
    } else {
        [232, 227, 220, 255]
    };
    let mut count = 0;
    for y in (2.0 * region.y) as u32..(2.0 * region.y + 2.0 * region.height) as u32 {
        for x in (2.0 * region.x) as u32..(2.0 * region.x + 2.0 * region.width) as u32 {
            count += usize::from(image.get_pixel(x, y).0 == expected);
        }
    }
    count
}

#[test]
fn assistant_routes_each_document_type_and_paints_coral_only_for_open_panel() {
    type AssistantRoute = (&'static str, fn(&Path), fn(DocId) -> Message);
    let routes: [AssistantRoute; 3] = [
        ("Reading.pdf", five_pages, |id| {
            Message::Pdf(id, pdf_window::Message::OpenReadingAssistant)
        }),
        (
            "Image.png",
            |p| {
                ::image::RgbaImage::from_pixel(320, 320, ::image::Rgba([230, 230, 230, 255]))
                    .save(p)
                    .unwrap()
            },
            |id| Message::Image(id, image_window::Message::OpenReadingAssistant),
        ),
        ("Notes.md", essay_with_code, |id| {
            Message::Markdown(id, markdown::Message::OpenReadingAssistant)
        }),
    ];
    for (name, write, assistant) in routes {
        let mut app = App::open(name, write);
        app.frame(TITLE_BAR, Size::new(1300., 700.), false);
        preferences(&mut app);
        let id = app.doc();
        let region = Rectangle::new(iced::Point::ORIGIN, Size::new(1300., 56.));
        // Receive the toolbar command without polling the native app picker.
        let picker = app.prev.update(assistant(id));
        assert!(iced_runtime::task::into_stream(picker).is_some(), "{name}");
        assert!(
            app.prev.reading_app_picker && !assistant_open(&app),
            "{name}"
        );
        app.prev.reading_app_picker = false;
        for dark in [false, true] {
            let inactive = reading_image(&mut app, dark);
            app.deliver(vec![
                Message::AssistantModeSelected(AssistantMode::SidePanel),
                assistant(id),
            ]);
            app.settle(vec![]);
            assert!(assistant_open(&app), "{name}");
            let active = reading_image(&mut app, dark);
            let active_tiles = coral_count(&active, region, dark);
            let inactive_tiles = coral_count(&inactive, region, dark);
            if name == "Image.png" {
                // Photo Assistant lives in More, leaving the reading bar's tools unchanged.
                assert_eq!(active_tiles, inactive_tiles, "{name}, dark={dark}");
            } else {
                assert!(active_tiles > inactive_tiles, "{name}, dark={dark}");
            }
            app.deliver(vec![assistant(id)]);
            assert!(!assistant_open(&app), "{name}");
            app.deliver(vec![
                assistant(id),
                Message::AssistantModeSelected(AssistantMode::ExternalApp),
            ]);
            app.settle(vec![]);
            assert!(!assistant_open(&app), "{name}");
            assert_eq!(
                coral_count(&reading_image(&mut app, dark), region, dark),
                coral_count(&inactive, region, dark),
                "{name}"
            );
        }
    }
}

#[test]
fn assistant_tile_in_more_tracks_the_panel() {
    use pdf_window::{Bar, Message as Pdf};
    let mut app = fixture(560.);
    preferences(&mut app);
    pdf_message(&mut app, Pdf::Overflow(Some(Bar::Main)));
    let tools_row = |app: &mut App| {
        let menu = label_bounds(app, "Tools").expect("overflow Tools row");
        Rectangle::new(
            iced::Point::new(menu.x, menu.y + menu.height),
            Size::new(222., 50.),
        )
    };
    let closed_row = tools_row(&mut app);
    let closed = reading_image(&mut app, false);
    app.deliver(vec![Message::AssistantModeSelected(
        AssistantMode::SidePanel,
    )]);
    pdf_message(&mut app, Pdf::OpenReadingAssistant);
    assert!(assistant_open(&app));
    assert!(
        label_bounds(&mut app, "Tools").is_none(),
        "the assistant command should dismiss overflow"
    );
    pdf_message(&mut app, Pdf::Overflow(Some(Bar::Main)));
    let open_row = tools_row(&mut app);
    let open = reading_image(&mut app, false);
    let closed_coral = coral_count(&closed, closed_row, false);
    let open_coral = coral_count(&open, open_row, false);
    assert!(
        open_coral > closed_coral,
        "{open_row:?} {open_coral} vs {closed_row:?} {closed_coral}"
    );
}

#[test]
fn marking_strip_exposes_eight_tools_and_the_active_tools_colors() {
    let mut app = fixture(1200.);
    load_toolbar_picture_fonts();
    pdf_message(&mut app, pdf_window::Message::ToggleMarkupBar);
    let marks = [
        "Pen",
        "Eraser",
        "Highlight",
        "Text",
        "Shape",
        "Note",
        "Sign",
        "Redact",
    ];
    let bounds =
        marks.map(|mark| label_bounds(&mut app, mark).unwrap_or_else(|| panic!("missing {mark}")));
    assert!(bounds.windows(2).all(|pair| pair[0].x < pair[1].x));
    toolbar_click_label(&mut app, "Eraser");
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Eraser);
    let tile = Rectangle::new(
        iced::Point::new(bounds[1].x - 23., bounds[1].y - 6.),
        Size::new(62., 26.),
    );
    for dark in [false, true] {
        app.pointer = mouse::Cursor::Unavailable;
        assert!(coral_count(&reading_image(&mut app, dark), tile, dark) > 20);
    }
    let strip = Rectangle::new(
        iced::Point::new(0., bounds[0].y - 12.),
        Size::new(1200., 40.),
    );
    let dots_of = |app: &mut App, rgb: [u8; 3]| {
        let image = reading_image(app, false);
        let pixels = ::image::imageops::crop_imm(
            &image,
            0,
            (2. * strip.y) as u32,
            image.width(),
            (2. * strip.height) as u32,
        );
        pixels
            .to_image()
            .pixels()
            .filter(|pixel| {
                let [r, g, b, _] = pixel.0;
                [r, g, b] == rgb
            })
            .count()
    };
    // Default markup strip omits mystery floating QuickColors dots; colors
    // live cleanly inside each tool's option popover instead.
    assert_eq!(dots_of(&mut app, [47, 95, 191]), 0);
    assert_eq!(dots_of(&mut app, [217, 45, 32]), 0);
    tool(&mut app, Tool::Note);
    assert_eq!(dots_of(&mut app, [47, 95, 191]), 0);
    tool(&mut app, Tool::Draw);
    assert_eq!(dots_of(&mut app, [217, 45, 32]), 0);

    app.frame(TITLE_BAR, Size::new(270., 700.), false);
    // Extra tools remain reachable at narrow width, with their labels.
    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Markup)),
    )]);
    app.settle(vec![]);
    assert!(label_bounds(&mut app, "Redact").is_some());
}

#[test]
#[ignore = "writes the eight Package B Retina previews into COVE_PACKAGE_B_PREVIEWS"]
fn package_b_preview_pngs() {
    let out = PathBuf::from(std::env::var_os("COVE_PACKAGE_B_PREVIEWS").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    load_toolbar_picture_fonts();
    ui::motion::set_reduced(true);
    let save = |app: &mut App, dark, name: &str| {
        app.pointer = mouse::Cursor::Unavailable;
        reading_image(app, dark)
            .save(out.join(format!("{name}.png")))
            .unwrap();
    };
    let mut app = survey_window(1160.);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.75)));
    finish(&mut app);
    note_at(&mut app, 185., 141.);
    for (mode, dark) in [("light", false), ("dark", true)] {
        save(&mut app, dark, &format!("note-pin-and-card-{mode}"));
    }
    press_key(&mut app, keyboard::key::Named::Escape, Modifiers::empty());
    pdf_message(&mut app, pdf_window::Message::ToggleMarkupBar);
    tool(&mut app, Tool::Eraser);
    for (mode, dark) in [("light", false), ("dark", true)] {
        save(&mut app, dark, &format!("markup-strip-eraser-{mode}"));
    }
    pdf_message(&mut app, pdf_window::Message::ToggleMarkupBar);
    preferences(&mut app);
    app.prev.settings.system_accent = false;
    app.prev.recent_previews = true;
    settings_tab(&mut app, settings_view::SettingsTab::Appearance);
    save(&mut app, false, "settings-appearance-light");
    app.prev.settings.reading_assistant_app = Some("/Applications/Claude.app".into());
    settings_tab(&mut app, settings_view::SettingsTab::Assistant);
    save(&mut app, false, "settings-assistant-app-light");
    app.prev.settings.assistant_mode = AssistantMode::SidePanel;
    app.prev.settings.assistant_model = Some("fixture-model".into());
    app.prev.assistant_models.push(assistant::AssistantModel {
        id: "fixture-model".into(),
        provider: "ollama".into(),
        model: "qwen3.8".into(),
        address: Some("http://localhost:11434".into()),
        context: Some(prev_assist::DEFAULT_CONTEXT),
        name: Some("Qwen 3.8".into()),
        vision: None,
        other: Default::default(),
    });
    app.prev.model_form.found = assistant::Found::NoServer;
    save(&mut app, false, "settings-assistant-panel-light");
    app.prev.windows.get_mut(&app.id).unwrap().settings_open = false;
    pdf_message(&mut app, pdf_window::Message::OpenReadingAssistant);
    assert!(assistant_open(&app));
    save(&mut app, false, "bar-assistant-panel-active-light");
}
