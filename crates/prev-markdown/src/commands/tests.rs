use super::*;
use iced::widget::text_editor::{Action as Editing, Edit};

fn open(path: &Path) -> MarkdownWindow {
    let (mut window, _) = MarkdownWindow::open(path.to_owned());
    let _ = window.update(Message::Loaded(Ok(read_revision(path).unwrap())));
    window
}

fn type_in(window: &mut MarkdownWindow, letter: char) {
    let _ = window.update(Message::EditAction(Editing::Edit(Edit::Insert(letter))));
}

#[test]
fn undo_waits_for_the_other_tab_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("feedback.md");
    std::fs::write(&path, "Good work").unwrap();
    let mut first = open(&path);
    let mut second = open(&path);
    second.share_edits_with(&first);
    let _ = first.update(Message::ToggleEdit);
    type_in(&mut first, 'A');
    let _ = first.shortcut(Action::Undo);
    let _ = second.update(Message::ToggleEdit);
    type_in(&mut second, 'B');

    for redo in [false, true] {
        first.notice = None;
        let _ = first.update(Message::Replay { redo });
        assert_eq!(first.edit.current_text().trim(), "Good work");
        assert_eq!(
            first.notice.as_deref(),
            Some("Save or finish editing this file in the other tab first.")
        );
    }
    assert_eq!(second.edit.current_text().trim(), "BGood work");

    let _ = second.shortcut(Action::Undo);
    assert!(second.shortcut(Action::Undo).is_none());
    let _ = first.shortcut(Action::Redo);
    assert_eq!(first.edit.current_text().trim(), "AGood work");
}

#[test]
fn undo_and_redo_show_in_the_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "tea").unwrap();
    let mut window = open(&path);
    let _ = window.update(Message::ToggleEdit);
    type_in(&mut window, 'X');
    let _ = window.update(Message::SetEditPane(edit::EditPane::Preview));
    assert_eq!(window.source.trim(), "Xtea");
    let _ = window.shortcut(Action::Undo);
    assert_eq!(window.source.trim(), "tea");
    let _ = window.shortcut(Action::Redo);
    assert_eq!(window.source.trim(), "Xtea");
}
