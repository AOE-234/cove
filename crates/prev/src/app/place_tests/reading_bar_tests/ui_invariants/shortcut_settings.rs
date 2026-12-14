use super::*;
use crate::app::shortcut_editor::Edit;
use iced::keyboard::key::Named;
use prev::{pdf::markup::Tool, shortcuts::ToolKey};

const PEN: Action = Action::Tool(ToolKey::Pen);

fn edit(app: &mut App, edit: Edit) {
    app.deliver(vec![Message::ShortcutEdit(app.id, edit)]);
    app.settle(vec![]);
}

fn press(app: &mut App, key: Key, mods: Modifiers) {
    app.deliver(vec![Message::Key(app.id, key, mods)]);
    app.settle(vec![]);
}

fn letter(app: &mut App, ch: &str) {
    press(app, Key::Character(ch.into()), Modifiers::empty());
}

fn open(app: &mut App) {
    app.shortcut(Action::Settings);
    app.settle(vec![]);
    toolbar_click_label(app, "Shortcuts");
    assert_eq!(app.prev.settings_tab, settings_view::SettingsTab::Shortcuts);
}

#[test]
fn ui_invariant_shortcut_settings_layout_filter_and_recording() {
    let mut app = fixture(980.);
    open(&mut app);
    for width in [980., 420.] {
        app.frame(TITLE_BAR, Size::new(width, 750.), false);
        let mut end = 0.;
        for title in [
            "General",
            "Reading",
            "Appearance",
            "Shortcuts",
            "Assistant",
            "Storage",
        ] {
            let b = label_bounds(&mut app, title).unwrap();
            assert!(b.x > end && b.height < 24., "{title}: {b:?}");
            end = b.x + b.width;
        }
        assert_scene_text_enclosure(&mut app, "Shortcuts");
        let filter = text_inputs(&mut app).pop().expect("filter field");
        let restore = label_bounds(&mut app, "Restore All Defaults").unwrap();
        assert!(
            (filter.center_y() - restore.center_y()).abs() <= 2.0,
            "{filter:?} {restore:?}"
        );
    }
    let filter = text_inputs(&mut app).pop().unwrap();
    toolbar_click(&mut app, filter.center());
    type_text_in_app(&mut app, "split view");
    assert!(label_bounds(&mut app, "Zoom In").is_some());
    assert!(label_bounds(&mut app, "Pen (Freehand)").is_none());
    edit(&mut app, Edit::Filter("⌘F".into()));
    assert!(label_bounds(&mut app, "Find").is_some());
    edit(&mut app, Edit::Filter("freehand".into()));
    toolbar_click_label(&mut app, "P");
    assert!(label_bounds(&mut app, "Press shortcut…").is_some());
    assert_scene_text_enclosure(&mut app, "Recording");
    press(&mut app, Key::Character("q".into()), Modifiers::COMMAND);
    assert!(!app.prev.quitting);
    assert!(label_bounds(&mut app, "Reserved for Quit. Try another key.").is_some());
    press(&mut app, Key::Named(Named::Escape), Modifiers::empty());
    assert!(app.prev.shortcut_editor.active().is_none());
    toolbar_click_label(&mut app, "P");
    letter(&mut app, "e");
    assert!(app.prev.settings.keys.is_empty());
    let key = label_bounds(&mut app, "⇧E").unwrap();
    assert!(key.y > label_bounds(&mut app, "Pen (Freehand)").unwrap().y);
    assert!(label_bounds(&mut app, "Custom…").is_some());
    assert!(label_bounds(&mut app, "Leave blank").is_some());
    assert_scene_text_enclosure(&mut app, "Conflict");
    toolbar_click_label(&mut app, "Cancel");
    assert!(app.prev.settings.keys.is_empty());
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Select);
}

#[test]
fn ui_invariant_shortcuts_live_across_open_documents() {
    // The live map is process-wide. Run this single mutating case alone,
    // including when the full suite runs other readers concurrently.
    const CHILD: &str = "COVE_TEST_SHORTCUT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .arg("--nocapture")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let mut app = fixture(980.);
    let mut photo = photo_app(980.);
    let mut md = markdown_app(980.);
    let path = app._dir.path().join("keys.toml");
    app.prev.settings_path = Some(path.clone());
    let mut form =
        reading_pointer_app(|path| std::fs::write(path, pdf_fixtures::form_fixture()).unwrap());
    let mut note = fixture(980.);
    let mut split = fixture(1080.);
    open(&mut app);
    edit(&mut app, Edit::Record(Action::ToggleSplitView));
    press(&mut app, Key::Character("u".into()), Modifiers::COMMAND);
    press(&mut split, Key::Character("u".into()), Modifiers::COMMAND);
    assert_eq!(
        split.prev.windows[&split.id]
            .choosing()
            .unwrap()
            .ticket
            .owner,
        split.doc()
    );
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    let eraser = Action::Tool(ToolKey::Eraser);
    toolbar_click_label(&mut app, "⇧E");
    assert_eq!(shortcuts::label(eraser).as_deref(), Some("⇧E"));
    assert_eq!(Settings::load_from(&path).unwrap().keys, app.prev.settings.keys);
    edit(&mut app, Edit::Reset(PEN));
    edit(&mut app, Edit::Reset(eraser));
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    let original = std::fs::read(&path).unwrap();
    toolbar_click_label(&mut app, "Custom…");
    letter(&mut app, "l");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    press(&mut app, Key::Character("q".into()), Modifiers::COMMAND);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    press(&mut app, Key::Character("j".into()), Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(shortcuts::label(eraser).as_deref(), Some("⇧⌘J"));
    assert_eq!(shortcuts::binding(eraser), Some(shortcuts::Binding::parse("⇧⌘J").unwrap()));
    assert_eq!(Settings::load_from(&path).unwrap().keys, app.prev.settings.keys);
    edit(&mut app, Edit::Reset(PEN));
    edit(&mut app, Edit::Reset(eraser));
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    toolbar_click_label(&mut app, "Leave blank");
    assert_eq!(shortcuts::label(PEN).as_deref(), Some("E"));
    assert_eq!(shortcuts::label(Action::Tool(ToolKey::Eraser)), None);
    edit(&mut app, Edit::Record(Action::LaserPointer));
    press(&mut app, Key::Character("j".into()), Modifiers::COMMAND);
    assert_eq!(
        shortcuts::label(Action::LaserPointer).as_deref(),
        Some("⌘J")
    );
    assert_eq!(
        Settings::load_from(&path).unwrap().keys,
        app.prev.settings.keys
    );
    app.deliver(vec![Message::CloseSettings(app.id)]);
    letter(&mut app, "p");
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Select);
    letter(&mut app, "e");
    assert_eq!(app.pdf().viewer().unwrap().edit.tool, Tool::Draw);
    letter(&mut photo, "e");
    finish(&mut photo);
    let photo_id = photo.doc();
    let image = photo.prev.images_mut(photo_id).unwrap();
    assert_eq!(
        image.agent_markup().unwrap().1.unwrap().edit.tool,
        Tool::Draw
    );
    letter(&mut md, "l");
    let md_id = md.doc();
    assert!(!md.prev.markdown_mut(md_id).unwrap().laser_active());
    press(&mut md, Key::Character("j".into()), Modifiers::COMMAND);
    assert!(md.prev.markdown_mut(md_id).unwrap().laser_active());
    // A raw key can arrive even before the widget receives its focus task.
    form.shortcut(Action::ActualSize);
    let markup = iced::futures::executor::block_on(form.pdf().viewer().unwrap().handle.markup(0))
        .unwrap()
        .unwrap();
    let rect = markup
        .fields
        .iter()
        .find(|f| f.name == "name")
        .unwrap()
        .rect;
    form.tell_pdf(PdfMessage::MarkupReady(0, Some(markup)));
    let at = reading_point(
        &mut form,
        (rect.x0 + rect.x1) / 2.,
        (rect.y0 + rect.y1) / 2.,
    );
    toolbar_click(&mut form, at);
    assert!(form.pdf().viewer().unwrap().edit.field.is_some());
    letter(&mut form, "e");
    assert!(form.pdf().viewer().unwrap().edit.field.is_some());
    assert_eq!(form.pdf().viewer().unwrap().edit.tool, Tool::Select);
    letter(&mut note, "n");
    let at = on_first_page(&mut note, 60., 60.);
    toolbar_click(&mut note, at);
    assert!(note.pdf().editing_note());
    letter(&mut note, "e");
    assert!(note.pdf().editing_note());
    assert_eq!(note.pdf().viewer().unwrap().edit.tool, Tool::Note);

    for action in [Action::Find, Action::Rename, Action::Export] {
        let mut reading = fixture(980.);
        let _ = shortcuts::configure(&app.prev.settings.keys);
        reading.shortcut(action);
        reading.settle(vec![]);
        assert!(reading.prev.blocks_shortcut_input(reading.id), "{action:?}");
        letter(&mut reading, "e");
        assert_eq!(reading.pdf().viewer().unwrap().edit.tool, Tool::Select);
    }
    app.shortcut(Action::Settings);
    edit(&mut app, Edit::Record(PEN));
    press(&mut app, Key::Named(Named::Backspace), Modifiers::empty());
    assert_eq!(shortcuts::label(PEN), None);
    edit(&mut app, Edit::Reset(PEN));
    assert_eq!(shortcuts::label(PEN).as_deref(), Some("P"));
    edit(&mut app, Edit::Restore);
    assert!(Settings::load_from(&path).unwrap().keys.is_empty());
    assert_eq!(shortcuts::label(Action::LaserPointer).as_deref(), Some("L"));
}
