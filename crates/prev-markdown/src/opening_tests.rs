use super::*;
use iced::futures::{StreamExt, executor::block_on};
use iced::widget::text_editor::{Action as Input, Edit};

fn loaded(path: &Path) -> MarkdownWindow {
    let (mut window, task) = MarkdownWindow::open(path.to_owned());
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(msg @ Message::FileLoaded(..)) = action {
            let _ = window.update(msg);
            assert!(window.edit.disk_identity.is_some());
            return window;
        }
    }
    panic!("missing load reply")
}

fn type_char(window: &mut MarkdownWindow, c: char) {
    let _ = window.update(Message::EditAction(Input::Edit(Edit::Insert(c))));
}

fn save(window: &mut MarkdownWindow) {
    let task = window.update(Message::SaveEdit);
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(msg @ Message::SaveFinished(_)) = action {
            let _ = window.update(msg);
            return;
        }
    }
    panic!("missing save reply")
}

#[test]
fn reading_shares_the_loaded_text_until_editing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    std::fs::write(&path, "# Study\n\nOriginal.\n").unwrap();
    let window = loaded(&path);
    assert!(!window.has_unsaved_edits());
    assert_eq!(window.source.as_ptr(), window.edit.saved_text.as_ptr());
    assert!(window.edit.content.is_none());
}

#[test]
fn undo_done_save_and_reopen_keep_exact_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    let repeats = if std::env::var_os("COVE_TEST_LARGE_MARKDOWN").is_some() {
        65536
    } else {
        8
    };
    let line = format!("{}\n", "A line for grading. ".repeat(5));
    let original = format!("# 中文 🧪\r\n{}\n", line.repeat(repeats));
    eprintln!("Markdown round trip covering {} original bytes", original.len());
    std::fs::write(&path, &original).unwrap();
    let mut window = loaded(&path);
    let _ = window.update(Message::ToggleEdit);
    assert!(!window.has_unsaved_edits());
    type_char(&mut window, '✓');
    type_char(&mut window, '?');
    let _ = window.shortcut(Action::Undo).unwrap();
    let _ = window.update(Message::ToggleEdit);
    assert!(window.has_unsaved_edits());
    let _ = window.update(Message::ToggleEdit);
    assert!(window.can_redo());
    let _ = window.shortcut(Action::Redo).unwrap();
    let _ = window.shortcut(Action::Undo).unwrap();
    save(&mut window);
    assert!(!window.has_unsaved_edits());
    assert!(window.request_close());
    drop(window);
    let expected = format!("✓{original}");
    assert!(std::fs::read(&path).unwrap() == expected.as_bytes());
    let reopened = loaded(&path);
    assert!(reopened.edit.current_text() == expected);
    assert!(!reopened.has_unsaved_edits());
}

#[test]
fn a_failed_reload_does_not_empty_a_readable_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    std::fs::write(&path, "# original").unwrap();
    let mut window = loaded(&path);
    std::fs::remove_file(&path).unwrap();
    let mut stream =
        iced_runtime::task::into_stream(window.update(Message::FileChanged)).unwrap();
    let Some(iced_runtime::Action::Output(reply)) = block_on(stream.next()) else {
        panic!("missing reload reply");
    };
    let _ = window.update(reply);
    assert!(window.has_content());
    assert!(window.edit.content.is_none());
    assert_eq!(window.edit.current_text(), "# original");
    let _ = window.update(Message::ToggleEdit);
    type_char(&mut window, '!');
    save(&mut window);
    assert!(window.save_failed() && !path.exists());
    assert_eq!(window.edit.current_text(), "!# original");
}

#[test]
fn a_clean_reload_while_editing_uses_the_new_text_and_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    std::fs::write(&path, "first").unwrap();
    let mut window = loaded(&path);
    let _ = window.update(Message::ToggleEdit);
    prev_store::atomic::write(&path, b"second").unwrap();
    let _ = window.update(Message::Loaded(Ok(read_revision(&path).unwrap())));
    assert!(window.edit.active && window.edit.content.is_some());
    assert!(!window.has_unsaved_edits());
    type_char(&mut window, '!');
    save(&mut window);
    assert_eq!(std::fs::read(&path).unwrap(), b"!second");
}

#[test]
fn first_edit_after_an_outside_change_keeps_both_versions() {
    for change in ["replace", "shorten", "delete"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.md");
        std::fs::write(&path, "original").unwrap();
        let mut window = loaded(&path);
        match change {
            "replace" => prev_store::atomic::write(&path, b"replacement").unwrap(),
            "shorten" => std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(0)
                .unwrap(),
            _ => std::fs::remove_file(&path).unwrap(),
        }
        let outside = std::fs::read(&path).ok();
        let _ = window.update(Message::ToggleEdit);
        type_char(&mut window, '!');
        let _ = window.update(Message::FileChanged);
        save(&mut window);
        assert!(window.save_failed() && window.has_unsaved_edits());
        assert_eq!(window.edit.current_text(), "!original");
        assert_eq!(std::fs::read(&path).ok(), outside);
    }
}
