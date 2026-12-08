use super::*;
use pdf_window::{Bar, Message as P};
use prev::pdf::markup::Tool;
use prev_store::settings::{MarkupBar, MarkupItem as Item};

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
