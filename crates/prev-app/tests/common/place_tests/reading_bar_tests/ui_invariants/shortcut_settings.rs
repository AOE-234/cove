use super::*;
use crate::app::shortcut_editor::Edit;
use iced::keyboard::key::Named;
use prev::{pdf::markup::Tool, shortcuts::ToolKey};

const PEN: Action = Action::Tool(ToolKey::Pen);
const ERASER: Action = Action::Tool(ToolKey::Eraser);

fn edit(app: &mut App, e: Edit) {
    app.send(Message::ShortcutEdit(app.id, e));
}

fn press(app: &mut App, key: Key, mods: Modifiers) {
    app.send(Message::Key(app.id, key, mods));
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
    for width in [980., NARROWEST] {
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
    edit(&mut app, Edit::Filter("Ctrl+F".to_owned()));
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
    assert!(
        label_bounds(&mut app, "Shift+E").unwrap().y
            > label_bounds(&mut app, "Pen (Freehand)").unwrap().y
    );
    assert!(
        label_bounds(&mut app, "Custom…").is_some()
            && label_bounds(&mut app, "Leave blank").is_some()
    );
    assert_scene_text_enclosure(&mut app, "Conflict");
    toolbar_click_label(&mut app, "Cancel");
    assert!(app.prev.settings.keys.is_empty());
    assert_eq!(app.viewer().edit.tool, Tool::Select);
}

#[test]
fn ui_invariant_shortcuts_live_across_open_documents() {
    // Process-wide shortcut map: run this mutating case in its own child process.
    const CHILD: &str = "COVE_TEST_SHORTCUT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        return;
    }
    let mut app = fixture(980.);
    let (mut photo, mut md, mut note, mut split) = (
        photo_app(980.),
        markdown_app(980.),
        fixture(980.),
        fixture(1080.),
    );
    let path = app._dir.path().join("keys.toml");
    app.prev.settings_path = Some(path.clone());
    let mut form =
        reading_pointer_app(|p| std::fs::write(p, pdf_fixtures::form_fixture()).unwrap());
    let assert_saved = |app: &mut App| {
        app.prev.drain_preferences();
        assert_eq!(
            Settings::load_from(&path).unwrap().keys,
            app.prev.settings.keys
        )
    };

    open(&mut app);
    edit(&mut app, Edit::Record(Action::ToggleSplitView));
    press(&mut app, Key::Character("u".into()), Modifiers::COMMAND);
    press(&mut split, Key::Character("u".into()), Modifiers::COMMAND);
    assert_eq!(split.window().choosing().unwrap().ticket.owner, split.doc());

    // Conflict resolution: pick suggested shift key, custom key, and leave blank.
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    toolbar_click_label(&mut app, "Shift+E");
    assert_eq!(shortcuts::label(ERASER).unwrap(), "Shift+E");
    assert_saved(&mut app);

    for a in [PEN, ERASER] {
        edit(&mut app, Edit::Reset(a));
    }
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    let original = std::fs::read(&path).unwrap();
    toolbar_click_label(&mut app, "Custom…");
    letter(&mut app, "l");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    press(&mut app, Key::Character("q".into()), Modifiers::COMMAND);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    press(
        &mut app,
        Key::Character("j".into()),
        Modifiers::COMMAND | Modifiers::SHIFT,
    );
    assert_eq!(shortcuts::label(ERASER).unwrap(), "Ctrl+Shift+J");
    assert_eq!(
        shortcuts::binding(ERASER),
        Some(shortcuts::Binding::parse("Ctrl+Shift+J").unwrap())
    );
    assert_saved(&mut app);

    for a in [PEN, ERASER] {
        edit(&mut app, Edit::Reset(a));
    }
    edit(&mut app, Edit::Record(PEN));
    letter(&mut app, "e");
    toolbar_click_label(&mut app, "Leave blank");
    assert_eq!(shortcuts::label(PEN).as_deref(), Some("E"));
    assert_eq!(shortcuts::label(ERASER), None);
    edit(&mut app, Edit::Record(Action::LaserPointer));
    press(&mut app, Key::Character("j".into()), Modifiers::COMMAND);
    assert_eq!(shortcuts::label(Action::LaserPointer).unwrap(), "Ctrl+J");
    assert_saved(&mut app);

    // Live dispatch across PDF, Photo, Markdown, form field, note editor, and modal inputs.
    app.deliver(vec![Message::CloseSettings(app.id)]);
    letter(&mut app, "p");
    assert_eq!(app.viewer().edit.tool, Tool::Select);
    letter(&mut app, "e");
    assert_eq!(app.viewer().edit.tool, Tool::Draw);
    letter(&mut photo, "e");
    finish(&mut photo);
    let photo_id = photo.doc();
    assert_eq!(
        photo
            .prev
            .images_mut(photo_id)
            .unwrap()
            .agent_markup()
            .unwrap()
            .1
            .unwrap()
            .edit
            .tool,
        Tool::Draw
    );
    letter(&mut md, "l");
    let md_id = md.doc();
    assert!(!md.prev.markdown_mut(md_id).unwrap().laser_active());
    press(&mut md, Key::Character("j".into()), Modifiers::COMMAND);
    assert!(md.prev.markdown_mut(md_id).unwrap().laser_active());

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

    // Backspace clears, Reset restores one, Restore clears all saved keys.
    app.shortcut(Action::Settings);
    edit(&mut app, Edit::Record(PEN));
    press(&mut app, Key::Named(Named::Backspace), Modifiers::empty());
    assert_eq!(shortcuts::label(PEN), None);
    edit(&mut app, Edit::Reset(PEN));
    assert_eq!(shortcuts::label(PEN).as_deref(), Some("P"));
    edit(&mut app, Edit::Restore);
    app.prev.drain_preferences();
    assert!(Settings::load_from(&path).unwrap().keys.is_empty());
    assert_eq!(shortcuts::label(Action::LaserPointer).as_deref(), Some("L"));
}
