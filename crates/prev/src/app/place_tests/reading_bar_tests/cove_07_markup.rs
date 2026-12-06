use super::*;
use pdf_window::{Bar, Menu, Message as P};
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::{AgentEdit, EditMessage as E, ToolSetting};
use prev_pdf::annotation::{Annotation, Kind, Rgb, TextMarkup};
use prev_pdf::geometry::Rect;
use prev_store::settings::{EraserMode, MarkupBar, MarkupItem as Item};

fn send(app: &mut App, message: P) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

fn click(app: &mut App, name: &str) {
    let messages = click_label(app, name);
    assert!(!messages.is_empty(), "no action for {name}");
    let id = app.doc();
    app.deliver(
        messages
            .into_iter()
            .map(|message| Message::Pdf(id, message))
            .collect(),
    );
    app.settle(vec![]);
}

#[test]
fn markup_active_click_opens_closes_and_remembers_setting() {
    let mut app = fixture(950.0);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    send(&mut app, P::ToggleMarkupBar);
    let pen = prev::fl!("reading-pen");
    let eraser = prev::fl!("markup-tool-eraser");
    let first_frame = label_bounds(&mut app, &eraser).unwrap();
    click(&mut app, &pen);
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Draw);
    assert!(label_bounds(&mut app, &prev::fl!("markup-section-thickness")).is_none());
    click(&mut app, &pen);
    assert!(label_bounds(&mut app, &prev::fl!("markup-section-thickness")).is_some());
    click(&mut app, &prev::fl!("markup-pen-bold"));
    finish(&mut app);
    assert_eq!(app.pdf().viewer().unwrap().edit.tools.pen_width, 4.0);
    assert_eq!(app.pdf().viewer().unwrap().edit.style.line_width, 2.0);
    assert!(label_bounds(&mut app, &prev::fl!("markup-section-thickness")).is_some());
    click(&mut app, &pen);
    assert!(label_bounds(&mut app, &prev::fl!("markup-section-thickness")).is_none());
    click(&mut app, &eraser);
    assert_eq!(first_frame, label_bounds(&mut app, &eraser).unwrap());
    let saved = std::fs::read_to_string(app.prev.settings_path.as_ref().unwrap()).unwrap();
    assert!(saved.contains("pen-width = 4.0"));
}

#[test]
fn markup_tray_click_pins_and_hidden_tools_keep_their_names() {
    let mut app = fixture(950.0);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    send(&mut app, P::ToggleMarkupBar);
    send(&mut app, P::Overflow(Some(Bar::Markup)));
    click(&mut app, &prev::fl!("markup-customize-menu"));
    click(&mut app, &prev::fl!("markup-pin-pen-color"));
    finish(&mut app);
    assert_eq!(
        app.prev.settings.markup_bar.as_ref().unwrap().items[1],
        Item::PenColor
    );
    click(&mut app, &prev::fl!("toolbar-done"));
    let docked = app.prev.settings.markup_bar.as_ref().unwrap();
    assert_eq!(docked.items[0], Item::Pen);
    let id = app.doc();
    app.prev.pdf_mut(id).unwrap().set_markup_layout(MarkupBar {
        items: vec![Item::Pen],
    });
    send(&mut app, P::Overflow(Some(Bar::Markup)));
    assert!(label_bounds(&mut app, &prev::fl!("markup-more-hidden")).is_some());
    assert!(label_bounds(&mut app, &prev::fl!("markup-tool-note")).is_some());
}

fn picture(app: &mut App, root: &Path, name: &str, dark: bool, height: u32) {
    let screenshot = reading_image(app, dark);
    let image = ::image::imageops::crop_imm(
        &screenshot,
        0,
        0,
        screenshot.width(),
        height.min(screenshot.height()),
    );
    let theme = if dark { "dark" } else { "light" };
    image
        .to_image()
        .save(root.join(format!("{name}-{theme}.png")))
        .unwrap();
}

fn select(app: &mut App, tool: Tool) {
    send(app, P::Edit(E::SetTool(tool)));
}

fn option_picture(app: &mut App, root: &Path, tool: Tool, item: Item, menu: Menu, name: &str) {
    select(app, tool);
    send(app, P::MarkupOption(item, menu, false));
    for dark in [false, true] {
        picture(app, root, name, dark, 620);
    }
    send(app, P::Menu(None));
}

fn page_location(app: &App, x: f32, y: f32) -> (f32, f32) {
    app.pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, Point::new(x, y))
        .unwrap()
}

#[test]
#[ignore = "renders Cove UI at Retina scale to COVE_MARKUP_PREVIEWS"]
fn cove_07_markup_retina_previews() {
    ui::motion::set_reduced(true);
    let root = PathBuf::from(std::env::var_os("COVE_MARKUP_PREVIEWS").unwrap());
    std::fs::create_dir_all(&root).unwrap();
    for font in ui::reading::fonts() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(font);
    }
    let mut app = fixture(1180.0);
    app.pointer = mouse::Cursor::Unavailable;
    send(&mut app, P::ToggleMarkupBar);
    option_picture(
        &mut app,
        &root,
        Tool::Draw,
        Item::Pen,
        Menu::PenOptions,
        "strip-pen-popover",
    );
    send(
        &mut app,
        P::Edit(E::ToolSetting(
            ToolSetting::EraserMode(EraserMode::Circle),
            false,
        )),
    );
    option_picture(
        &mut app,
        &root,
        Tool::Eraser,
        Item::Eraser,
        Menu::EraserOptions,
        "strip-eraser-circle-popover",
    );
    option_picture(
        &mut app,
        &root,
        Tool::Highlight(TextMarkup::Highlight),
        Item::Highlight,
        Menu::HighlightOptions,
        "strip-highlight-popover",
    );
    send(&mut app, P::Overflow(Some(Bar::Markup)));
    for dark in [false, true] {
        picture(&mut app, &root, "markup-more-menu", dark, 1000);
    }
    send(&mut app, P::Overflow(None));

    select(&mut app, Tool::Note);
    let (x, y) = page_location(&app, 145.0, 150.0);
    app.tell_pdf(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    app.tell_pdf(PdfMessage::Release { x, y });
    send(
        &mut app,
        P::Edit(E::TextAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Paste(std::sync::Arc::new(
                "Check the units on this line.".into(),
            )),
        ))),
    );
    send(&mut app, P::Edit(E::NoteColor(Rgb::from_rgb8(47, 95, 191))));
    send(&mut app, P::Edit(E::ToggleNoteColors));
    finish(&mut app);
    for dark in [false, true] {
        picture(&mut app, &root, "note-card-color-row", dark, 1400);
    }
    send(&mut app, P::Edit(E::CommitText));
    app.shortcut(Action::NotesSidebar);
    finish(&mut app);
    for dark in [false, true] {
        picture(&mut app, &root, "notes-sidebar-pin", dark, 1000);
    }
    app.shortcut(Action::HideSidebar);
    finish(&mut app);

    let mut ink = Annotation::new(
        "long-ink",
        Kind::Ink(vec![vec![Point::new(130., 235.), Point::new(385., 235.)]]),
        Rect::new(128.0, 232.0, 387.0, 238.0),
    );
    ink.style.color = Some(Rgb::from_rgb8(31, 95, 209));
    ink.style.line_width = 4.0;
    send(
        &mut app,
        P::Edit(E::Agent(Box::new(AgentEdit::Add {
            page: 0,
            annotation: ink,
        }))),
    );
    finish(&mut app);
    select(&mut app, Tool::Eraser);
    let (x, y) = page_location(&app, 255.0, 235.0);
    let (x0, y0) = page_location(&app, 255.0, 210.0);
    app.tell_pdf(PdfMessage::Press {
        x: x0,
        y: y0,
        clicks: 1,
        link: None,
    });
    app.tell_pdf(PdfMessage::Drag { x, y });
    finish(&mut app);
    let viewer = app.pdf().viewer().unwrap();
    assert!(viewer.circle_erasing());
    let (_, _, survivors) = viewer.circle_lift(0).unwrap_or_else(|| {
        panic!(
            "circle lift missing, view {:?}, target {x}, {y}, ink {:?}, lift {:?}",
            viewer.view,
            viewer.annotation(0, "long-ink").map(|ink| ink.rect),
            viewer.edit.lift
        );
    });
    assert!(
        matches!(&survivors.expect("surviving ink").kind, Kind::Ink(strokes) if strokes.len() == 2)
    );
    let (view, _, offset) = app.scroller();
    app.pointer = mouse::Cursor::Available(iced::Point::new(
        view.x + x - offset.x,
        view.y + y - offset.y,
    ));
    picture(&mut app, &root, "circle-eraser-mid-swipe", false, 1280);
    app.tell_pdf(PdfMessage::Release { x, y });
    app.pointer = mouse::Cursor::Unavailable;
    finish(&mut app);

    let items = vec![
        Item::Pen,
        Item::PenColor,
        Item::Eraser,
        Item::Highlight,
        Item::EraserMode,
        Item::HighlightColor,
        Item::Text,
        Item::Shape,
        Item::Note,
        Item::Sign,
        Item::NoteColor,
        Item::Redact,
    ];
    let id = app.doc();
    app.prev
        .pdf_mut(id)
        .unwrap()
        .set_markup_layout(MarkupBar { items });
    select(&mut app, Tool::Draw);
    for dark in [false, true] {
        picture(&mut app, &root, "strip-pinned-expanded", dark, 260);
    }
    app.frame(TITLE_BAR, Size::new(520.0, 700.0), false);
    picture(&mut app, &root, "strip-pinned-compact", false, 260);
    app.frame(TITLE_BAR, Size::new(1180.0, 700.0), false);
    let visible = vec![
        Item::Pen,
        Item::PenColor,
        Item::Eraser,
        Item::Highlight,
        Item::HighlightColor,
        Item::Text,
        Item::QuickColors,
        Item::Note,
    ];
    app.prev
        .pdf_mut(id)
        .unwrap()
        .set_markup_layout(MarkupBar { items: visible });
    send(&mut app, P::Overflow(Some(Bar::Markup)));
    click(&mut app, &prev::fl!("markup-customize-menu"));
    for dark in [false, true] {
        picture(&mut app, &root, "customize-markup-tray", dark, 850);
    }
}
