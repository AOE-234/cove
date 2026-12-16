use crate::app::tools;
use base64::Engine;
use prev::control::Error;
pub(crate) use prev_app::app::assistant::panel::*;
use prev_assist::{Chat, Content, Event};
use serde_json::{Value, json};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_elsewhere_show_their_host() {
        assert_eq!(host_of("http://192.168.4.61:11434"), "192.168.4.61");
        assert_eq!(host_of("http://localhost:1234/v1"), "localhost");
        assert_eq!(host_of("http://[::1]:8080/v1"), "::1");
        assert_eq!(host_of("studio.lan:1234"), "studio.lan");
        assert!(is_local("localhost") && is_local("::1") && is_local("127.0.0.1"));
        assert!(!is_local("192.168.4.61"));
    }

    #[test]
    fn tool_results_keep_text_pictures_and_errors() {
        let png = vec![1, 2, 3];
        let result = tool_result(
            "a".to_owned(),
            Ok(json!({
                "content": [
                    { "type": "image", "data": base64::engine::general_purpose::STANDARD.encode(&png), "mimeType": "image/png" },
                    { "type": "text", "text": "Page 1" },
                ],
            })),
        );
        assert!(!result.failed);
        assert!(matches!(&result.content[0], Content::Png(bytes) if *bytes == png));
        assert!(matches!(&result.content[1], Content::Text(text) if text == "Page 1"));
        let failed = tool_result(
            "b".to_owned(),
            Err(Error::new(prev::control::code::INVALID_PARAMS, "no page 9")),
        );
        assert!(failed.failed);
        assert!(matches!(&failed.content[0], Content::Text(text) if text == "no page 9"));
    }
}

#[cfg(test)]
mod networking_tests;

#[cfg(test)]
#[test]
fn ask_draft_preserves_multiline_unicode_and_never_starts_a_chat() {
    let mut first = Panel::new(None);
    let second = Panel::new(None);
    first.input = "Explain this".into();
    first.insert_draft(prev::ask::Draft::text("αβ\n心 🧪".into()));
    assert_eq!(first.input, "Explain this\n\nαβ\n心 🧪");
    assert_eq!(first.editor.as_ref().unwrap().text(), first.input);
    assert!(first.captured && first.chat.is_none() && first.unsent.is_none());
    assert!(first.entries.is_empty() && !first.busy);
    assert!(second.input.is_empty() && !second.captured);
}

#[cfg(test)]
#[test]
fn ask_drafts_stay_in_sync_after_clearing_a_long_selection() {
    let mut panel = Panel::new(None);
    panel.insert_draft(prev::ask::Draft::text("Short".into()));
    assert!(panel.editor.is_none());
    assert_eq!(panel.input, "Short");
    let long = "αβ🧪".repeat(24);
    panel.insert_draft(prev::ask::Draft::text(long.clone()));
    assert_eq!(panel.input, format!("Short\n\n{long}"));
    assert_eq!(panel.editor.as_ref().unwrap().text(), panel.input);
    panel.input.clear();
    panel.insert_draft(prev::ask::Draft::text("Next".into()));
    assert_eq!(panel.input, "Next");
    assert!(panel.editor.is_none());
    panel.insert_draft(prev::ask::Draft::text("Last".into()));
    assert_eq!(panel.editor.as_ref().unwrap().text(), "Next\n\nLast");
}

#[cfg(test)]
#[test]
fn ask_editor_keeps_its_cursor_and_a_real_clear_drops_the_attachment_and_old_text() {
    use crate::app::save_tests::{Driver, form_in_folder};
    use iced::widget::text_editor::{Action as EditorAction, Edit};
    let (_dir, path) = form_in_folder();
    let (mut driver, w) = Driver::new().with_file(&path);
    let id = driver.prev.doc(w);
    let mut panel = Panel::new(None);
    let image = prev::paste::FigureData::encode(prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![0, 5, 10, 255],
    })
    .unwrap();
    panel.insert_draft(prev::ask::Draft {
        text: "[Figure]".into(),
        image: Some(image),
    });
    panel.insert_draft(prev::ask::Draft::text("αβ\n心 🧪".into()));
    let _ = driver
        .prev
        .panel_message(id, &mut panel, PanelMessage::Input("late".into()));
    let edit = |action| PanelMessage::DraftEdit(action);
    let _ = driver
        .prev
        .panel_message(id, &mut panel, edit(EditorAction::Edit(Edit::Insert('!'))));
    assert_eq!(panel.input, "[Figure]\n\nαβ\n心 🧪!");
    assert_eq!(panel.editor.as_ref().unwrap().text(), panel.input);
    assert_eq!(panel.attachments.len(), 1);
    let _ = driver
        .prev
        .panel_message(id, &mut panel, edit(EditorAction::SelectAll));
    let _ = driver
        .prev
        .panel_message(id, &mut panel, edit(EditorAction::Edit(Edit::Backspace)));
    assert!(panel.input.is_empty() && panel.editor.is_none() && panel.attachments.is_empty());
    assert!(!panel.captured);
    panel.insert_draft(prev::ask::Draft::text("Short".into()));
    assert_eq!(panel.input, "Short");
    assert!(panel.editor.is_none() && panel.captured && panel.chat.is_none());
}
