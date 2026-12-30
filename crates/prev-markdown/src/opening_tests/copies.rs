use super::*;

fn select_on_page(window: &mut MarkdownWindow) {
    window.chrome.selection = Some(chrome::Selection {
        block: 0,
        range: 0..5,
        text: "Notes".into(),
    });
}

#[test]
fn copy_takes_what_was_selected_last_and_not_what_the_page_showed() {
    let (_dir, mut window) = editable("Notes");
    let _ = window.update(Message::SetEditPane(edit::EditPane::Preview));
    select_on_page(&mut window);
    let _ = window.update(Message::SetEditPane(edit::EditPane::Source));
    assert!(window.selected_text().is_none());
    // Beside the page, the last of the two counts.
    window.edit.pane_width.set(1200.);
    let _ = window.update(Message::SetEditPane(edit::EditPane::Split));
    select_on_page(&mut window);
    let _ = window.update(Message::EditAction(Input::Scroll { lines: 1 }));
    assert!(window.selected_text().is_some());
    let _ = window.update(Message::EditAction(Input::SelectAll));
    assert!(window.selected_text().is_none());
}

#[test]
fn split_view_is_on_only_where_it_shows() {
    let (_dir, mut window) = editable("Notes");
    let _ = window.update(Message::SetEditPane(edit::EditPane::Split));
    for (width, on) in [(1200., true), (700., false)] {
        window.edit.pane_width.set(width);
        assert_eq!(window.split_on(), on, "{width}");
    }
}

#[test]
fn a_file_read_again_ends_what_was_asked_about_the_old_one() {
    let (_dir, mut window) = editable("first");
    let _ = window.revert_update(revert::RevertMessage::Open);
    let _ = window.revert_update(revert::RevertMessage::Listed(vec![]));
    assert!(window.edit.revert.is_some());
    prev_store::atomic::write(&window.path, b"second").unwrap();
    let read = read_revision(&window.path).unwrap();
    let _ = window.update(Message::Loaded(Ok(read)));
    assert_eq!(window.edit.text().as_str(), "second");
    assert!(window.edit.revert.is_none());
}

#[test]
fn a_locked_file_is_said_to_be_locked_when_it_cannot_be_put_back() {
    let (_dir, mut window) = editable("Current");
    let now = window.edit.load;
    let locked = edit::SaveOutcome::Locked.begun_in(window.path.clone(), now);
    let task = window.update(Message::Revert(revert::RevertMessage::Done(locked)));
    assert_eq!(
        window.notice,
        Some(crate::fl!("markdown-save-failed-locked"))
    );
    assert!(iced_runtime::task::into_stream(task).is_none());
}

#[test]
fn a_copy_begins_with_the_mark_of_its_original() {
    for text in ["\u{feff}# Notes", "# Notes"] {
        let (dir, mut window) = editable(text);
        let copy = dir.path().join("copy.md");
        type_char(&mut window, '!');
        let task = window.update(Message::SaveAsCopyChosen(Ok(Some(copy.clone()))));
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while block_on(stream.next()).is_some() {}
        let written = std::fs::read_to_string(&copy).unwrap();
        assert_eq!(written, text.replace('#', "!#"));
    }
}

#[test]
fn only_a_file_of_its_own_and_of_a_size_to_show_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let (pipe, huge) = (dir.path().join("pipe.md"), dir.path().join("huge.md"));
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let file = std::fs::File::create(&huge).unwrap();
    file.set_len(65 * 1024 * 1024).unwrap();
    assert!(read_revision(&huge).is_err());
    // Opened as before, a pipe waits for a writer that never comes.
    let (sent, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || sent.send(read_revision(&pipe).is_err()));
    assert_eq!(answer.recv_timeout(Duration::from_secs(30)), Ok(true));
}
