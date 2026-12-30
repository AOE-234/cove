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
    round_trip(8);
}

fn round_trip(repeats: usize) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    let line = format!("{}\n", "A line for grading. ".repeat(5));
    let original = format!("# 中文 🧪\r\n{}\n", line.repeat(repeats));
    std::fs::write(&path, &original).unwrap();
    let mut window = loaded(&path);
    let _ = window.update(Message::ToggleEdit);
    assert!(!window.has_unsaved_edits());
    type_char(&mut window, '✓');
    type_char(&mut window, ' ');
    type_char(&mut window, '9');
    type_char(&mut window, '2');
    let _ = window.shortcut(Action::Undo).unwrap();
    let _ = window.update(Message::ToggleEdit);
    assert!(window.has_unsaved_edits());
    let _ = window.update(Message::ToggleEdit);
    assert!(window.undo_state().redo.is_some());
    let _ = window.shortcut(Action::Redo).unwrap();
    let _ = window.shortcut(Action::Undo).unwrap();
    save(&mut window);
    assert!(!window.has_unsaved_edits());
    assert!(window.request_close());
    drop(window);
    let expected = format!("✓ {original}");
    assert!(std::fs::read(&path).unwrap() == expected.as_bytes());
    let reopened = loaded(&path);
    assert!(reopened.edit.current_text() == expected);
    assert!(!reopened.has_unsaved_edits());
}

#[test]
fn new_lines_end_as_the_files_own_do() {
    for (ending, pasted) in [("\r\n", "x\ny"), ("\n", "x\r\ny")] {
        let (_dir, mut w) = editable(&format!("one{ending}two{ending}"));
        assert!(!w.has_unsaved_edits());
        for edit in [Edit::Enter, Edit::Paste(Arc::new(pasted.into()))] {
            let _ = w.update(Message::EditAction(Input::Edit(edit)));
        }
        save(&mut w);
        assert_eq!(
            std::fs::read_to_string(&w.path).unwrap(),
            format!("{ending}x{ending}yone{ending}two{ending}")
        );
    }
}

#[test]
fn the_mark_a_file_begins_with_stays_there_and_out_of_the_text() {
    let (_dir, mut w) = editable("\u{feff}# Title\r\n");
    assert_eq!(w.edit.current_text(), "# Title\r\n");
    assert_eq!(w.headings().count(), 1);
    for typed in ["9", "99"] {
        type_char(&mut w, '9');
        save(&mut w);
        assert!(!w.save_failed() && !w.has_unsaved_edits());
        assert_eq!(
            std::fs::read_to_string(&w.path).unwrap(),
            format!("\u{feff}{typed}# Title\r\n")
        );
    }
}

#[test]
fn words_typed_under_the_divider_button_stay_on_the_page() {
    let (_dir, mut w) = editable("");
    for word in ["Beans", "Rice", "Tea"] {
        let _ = w.update(Message::Format(prev_chrome::shortcuts::Format::Divider));
        word.chars().for_each(|c| type_char(&mut w, c));
    }
    save(&mut w);
    let written = std::fs::read_to_string(&w.path).unwrap();
    assert_eq!(written, "\n---\nBeans\n\n---\nRice\n\n---\nTea");
    let _ = w.update(Message::ToggleEdit);
    for word in ["Beans", "Rice", "Tea"] {
        let _ = w.update(Message::SearchChanged(word.into()));
        let _ = w.document(&Theme::Light, 800.);
        assert_eq!(w.found.get(), 1, "{word}");
    }
}

fn read_again(w: &mut MarkdownWindow) {
    let _ = w.update(Message::Loaded(Ok(read_revision(&w.path).unwrap())));
}

#[test]
fn an_open_question_about_the_files_version_never_drops_the_typing() {
    let (_dir, mut w) = editable("report");
    type_char(&mut w, 'A');
    let _ = w.update(Message::Loaded(Err("gone".into())));
    let _ = w.update(Message::ShowTheirVersion(false));
    assert!(w.edit_sheet_id().is_some());
    read_again(&mut w);
    assert_eq!(w.edit.current_text(), "Areport");
    assert!(w.edit_sheet_id().is_none() && w.undo_state().undo.is_some());
    save(&mut w);
    assert_eq!(std::fs::read(&w.path).unwrap(), b"Areport");

    type_char(&mut w, 'B');
    prev_store::atomic::write(&w.path, b"theirs").unwrap();
    let _ = w.update(Message::FileChanged);
    let _ = w.update(Message::ShowTheirVersion(false));
    let _ = w.update(Message::Loaded(Err("gone".into())));
    read_again(&mut w);
    assert_eq!(w.edit.current_text(), "ABreport");
    assert!(w.edit_sheet_id().is_some());
    let _ = w.update(Message::ShowTheirVersion(true));
    type_char(&mut w, 'C');
    assert_eq!(w.edit.current_text(), "ABreport");
    read_again(&mut w);
    assert_eq!(w.edit.current_text(), "theirs");
    assert!(w.edit_sheet_id().is_none());
}

#[test]
fn a_read_begun_before_a_save_never_brings_older_text_back() {
    let (_dir, mut w) = editable("report");
    type_char(&mut w, 'A');
    save(&mut w);
    let mut late = iced_runtime::task::into_stream(w.update(Message::FileChanged)).unwrap();
    let Some(iced_runtime::Action::Output(late)) = block_on(late.next()) else {
        panic!("missing watcher reply");
    };
    type_char(&mut w, 'B');
    save(&mut w);
    let _ = w.update(late);
    assert_eq!(w.edit.current_text(), "ABreport");
    assert!(w.undo_state().undo.is_some());
}

#[test]
fn a_note_that_was_not_read_offers_no_editor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.md");
    std::fs::write(&path, b"\xff\xfeA").unwrap();
    let (mut w, load) = MarkdownWindow::open(path.clone());
    let _ = w.update(Message::ToggleEdit);
    assert!(!w.is_editing());
    let mut replies = iced_runtime::task::into_stream(load).unwrap();
    while let Some(action) = block_on(replies.next()) {
        if let iced_runtime::Action::Output(reply @ Message::FileLoaded(..)) = action {
            let _ = w.update(reply);
            break;
        }
    }
    assert!(w.error.is_some());
    let _ = w.update(Message::ToggleEdit);
    assert!(!w.is_editing());
    std::fs::write(&path, "report").unwrap();
    read_again(&mut w);
    let _ = w.update(Message::ToggleEdit);
    assert!(w.is_editing());
    std::fs::remove_file(&path).unwrap();
    let _ = w.update(Message::ToggleEdit);
    assert!(!w.is_editing());
}

#[test]
fn a_link_that_opens_leaves_the_notice_up() {
    let (_dir, mut w) = editable("report");
    let _ = w.update(Message::SaveFinished(edit::SaveOutcome::Failed(
        "full".into(),
    )));
    let shown = w.notice.clone();
    assert!(shown.is_some());
    let _ = w.update(Message::UriOpened(Ok(())));
    assert_eq!(w.notice, shown);
    let _ = w.update(Message::UriOpened(Err("no browser".into())));
    assert_eq!(w.notice.as_deref(), Some("no browser"));
}

#[test]
fn a_file_that_could_not_be_read_for_a_moment_is_not_called_changed() {
    let (_dir, mut w) = editable("report");
    for typing in [false, true] {
        if typing {
            type_char(&mut w, 'A');
        }
        let _ = w.update(Message::Loaded(Err("in use".into())));
        assert!(w.edit.external_change);
        let _ = w.update(Message::Loaded(Ok(read_revision(&w.path).unwrap())));
        assert!(!w.edit.external_change && !w.save_failed());
    }
    assert_eq!(w.edit.current_text(), "Areport");
}

#[test]
fn a_failed_reload_does_not_empty_a_readable_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.md");
    std::fs::write(&path, "# original").unwrap();
    let mut window = loaded(&path);
    std::fs::remove_file(&path).unwrap();
    let mut stream = iced_runtime::task::into_stream(window.update(Message::FileChanged)).unwrap();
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
    assert!(window.edit_sheet_id().is_some() && window.edit.conflict_sheet);
    let refused = window.update(Message::SaveAsCopyChosen(Ok(Some(path.clone()))));
    assert!(iced_runtime::task::into_stream(refused).is_none() && !path.exists());
    let copy = dir.path().join("recovered.md");
    let task = window.update(Message::SaveAsCopyChosen(Ok(Some(copy.clone()))));
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    if let Some(iced_runtime::Action::Output(reply)) = block_on(stream.next()) {
        let _ = window.update(reply);
    }
    assert_eq!(loaded(&copy).edit.current_text(), "!# original");
    assert!(!path.exists());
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

fn editable(text: &str) -> (tempfile::TempDir, MarkdownWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.md");
    std::fs::write(&path, text).unwrap();
    let mut window = loaded(&path);
    let _ = window.update(Message::ToggleEdit);
    (dir, window)
}

fn watcher_reply(window: &mut MarkdownWindow) {
    let mut stream = iced_runtime::task::into_stream(window.update(Message::FileChanged)).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(reply @ Message::FileLoaded(..)) = action {
            let _ = window.update(reply);
            return;
        }
    }
    panic!("missing watcher reply");
}

#[test]
fn undo_pin_markdown_edit_script() {
    let (_dir, mut w) = editable("# Report\r\nRésumé 🧪\n");
    for c in "92".chars() {
        type_char(&mut w, c);
    }
    for action in [Edit::Paste(Arc::new(" ✓!".into())), Edit::Backspace] {
        let _ = w.update(Message::EditAction(Input::Edit(action)));
    }
    let _ = w.shortcut(Action::Undo).unwrap();
    assert!(w.edit.current_text().starts_with("92 ✓!"));
    let _ = w.shortcut(Action::Redo).unwrap();
    save(&mut w);
    let expected = "92 ✓# Report\r\nRésumé 🧪\n";
    assert_eq!(std::fs::read(&w.path).unwrap(), expected.as_bytes());
    assert_eq!(loaded(&w.path).edit.current_text(), expected);
}

#[test]
fn markdown_undo_groups_one_word() {
    let (_dir, mut w) = editable("feedback");
    for c in "Good work".chars() {
        type_char(&mut w, c);
    }
    let _ = w.shortcut(Action::Undo).unwrap();
    assert_eq!(w.edit.current_text(), "Good feedback");
    save(&mut w);
    assert_eq!(loaded(&w.path).edit.current_text(), "Good feedback");
}

#[test]
fn markdown_undo_keeps_the_cursor_at_the_change() {
    let (_dir, mut w) = editable("# 中文\nA 🧪");
    let _ = w.update(Message::EditAction(Input::Move(
        iced::widget::text_editor::Motion::DocumentEnd,
    )));
    let before = w.edit.editor_mut().cursor();
    type_char(&mut w, '?');
    let after = w.edit.editor_mut().cursor();
    let _ = w.shortcut(Action::Undo).unwrap();
    assert_eq!(w.edit.editor_mut().cursor(), before);
    let _ = w.shortcut(Action::Redo).unwrap();
    assert_eq!(w.edit.editor_mut().cursor(), after);
    save(&mut w);
    assert_eq!(loaded(&w.path).edit.current_text(), "# 中文\nA 🧪?");
}

#[test]
fn undo_after_save_and_reopen_markdown() {
    let (_dir, mut w) = editable("report");
    type_char(&mut w, 'A');
    save(&mut w);
    assert_eq!(std::fs::read(&w.path).unwrap(), b"Areport");
    let revision = w.content_revision;
    watcher_reply(&mut w);
    assert_eq!(w.content_revision, revision, "own save kept the page");
    let _ = w.shortcut(Action::Undo).expect("undo after own save");
    assert!(w.has_unsaved_edits());
    save(&mut w);
    let path = w.path.clone();
    assert!(w.request_close());
    drop(w);
    let mut w = loaded(&path);
    let _ = w.update(Message::ToggleEdit);
    assert!(w.undo_state().undo.is_none());
    let _ = w.shortcut(Action::Undo);
    assert_eq!(w.edit.current_text(), "report");
    assert_eq!(std::fs::read(path).unwrap(), b"report");
}

#[test]
fn markdown_outside_replacement_still_clears_undo_and_never_writes_an_old_copy() {
    for outside in ["new", "Areport"] {
        let (_dir, mut w) = editable("report");
        type_char(&mut w, 'A');
        save(&mut w);
        prev_store::atomic::write(&w.path, outside.as_bytes()).unwrap();
        watcher_reply(&mut w);
        assert!(w.undo_state().undo.is_none());
        let _ = w.shortcut(Action::Undo);
        assert_eq!(w.edit.current_text(), outside);
        assert_eq!(std::fs::read(&w.path).unwrap(), outside.as_bytes());
    }
}

#[test]
fn markdown_other_tab_save_clears_this_tabs_undo() {
    let (_dir, mut a) = editable("report");
    type_char(&mut a, 'A');
    save(&mut a);
    let mut b = loaded(&a.path);
    b.share_edits_with(&a);
    let _ = b.update(Message::ToggleEdit);
    type_char(&mut b, 'B');
    save(&mut b);
    let _ = a.sync_saved_text().unwrap();
    assert!(a.undo_state().undo.is_none());
    assert_eq!(a.edit.current_text(), "BAreport");
    assert_eq!(std::fs::read(&a.path).unwrap(), b"BAreport");
}

#[test]
fn markdown_undo_breaks_at_a_pause_save_paste_and_caret_motion() {
    let (_dir, mut w) = editable("Report");
    type_char(&mut w, 'A');
    // Move the timestamp, never the global clock or a sleeping test thread.
    w.edit.typing = Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
    type_char(&mut w, 'B');
    let _ = w.shortcut(Action::Undo).unwrap();
    assert_eq!(w.edit.current_text(), "AReport");
    let _ = w.shortcut(Action::Redo).unwrap();
    save(&mut w);
    type_char(&mut w, 'C');
    let _ = w.shortcut(Action::Undo).unwrap();
    assert_eq!(w.edit.current_text(), "ABReport");
    assert!(!w.has_unsaved_edits());
    watcher_reply(&mut w);
    let _ = w.shortcut(Action::Redo).unwrap();
    let _ = w.update(Message::EditAction(Input::Move(
        iced::widget::text_editor::Motion::DocumentEnd,
    )));
    type_char(&mut w, '!');
    let _ = w.update(Message::EditAction(Input::Edit(Edit::Paste(Arc::new(
        "✓✓".into(),
    )))));
    for expected in ["ABCReport!", "ABCReport", "ABReport"] {
        let _ = w.shortcut(Action::Undo).unwrap();
        assert_eq!(w.edit.current_text(), expected);
    }
    assert_eq!(loaded(&w.path).edit.current_text(), "ABReport");
}

#[test]
fn markdown_undo_caps_history_and_keeps_the_reopened_text() {
    let (_dir, mut w) = editable("A");
    for _ in 0..205 {
        let _ = w.update(Message::EditAction(Input::Edit(Edit::Paste(Arc::new(
            "B".into(),
        )))));
    }
    for _ in 0..200 {
        let _ = w.shortcut(Action::Undo).unwrap();
    }
    assert!(w.undo_state().undo.is_none());
    save(&mut w);
    assert_eq!(loaded(&w.path).edit.current_text(), "BBBBBA");
}

/// Undo and Redo chosen from the `…` menu
/// take the same step as ⌘Z and ⇧⌘Z, and do nothing with nothing to undo.
#[test]
fn undo_and_redo_from_the_more_menu_step_through_typing() {
    let (_dir, mut w) = editable("Grade");
    assert!(w.undo_state().undo.is_none());
    let _ = w.update(Message::Replay { redo: false });
    assert_eq!(w.edit.current_text(), "Grade");
    type_char(&mut w, '!');
    assert_ne!(w.edit.current_text(), "Grade");
    let typed = w.edit.current_text().to_owned();
    let _ = w.update(Message::Replay { redo: false });
    assert_eq!(w.edit.current_text(), "Grade");
    assert!(w.undo_state().redo.is_some());
    let _ = w.update(Message::Replay { redo: true });
    assert_eq!(w.edit.current_text(), typed);
    // The menu's row is dimmed again once reading: nothing is undone.
    let _ = w.update(Message::ToggleEdit);
    assert!(w.undo_state().undo.is_none());
    let _ = w.update(Message::Replay { redo: false });
    assert_eq!(w.edit.current_text(), typed);
}

#[test]
fn first_find_reuses_unchanged_paragraphs() {
    use iced::advanced::renderer::Headless;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.md");
    std::fs::write(&path, "Keep me.\n\nCafé **grade**.\n\nKeep me too.").unwrap();
    let mut w = loaded(&path);
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut cache = None;
    let mut frame = |w: &MarkdownWindow| {
        viewer_blocks::TEXT_BUILDS.set(0);
        let theme = Theme::Light;
        let ui = iced_runtime::UserInterface::build(
            w.view(&theme),
            iced::Size::new(960., 720.),
            cache.take().unwrap_or_default(),
            &mut renderer,
        );
        cache = Some(ui.into_cache());
        viewer_blocks::TEXT_BUILDS.get()
    };
    assert_eq!(frame(&w), 3);
    let _ = w.update(Message::SearchChanged("cafe grade".into()));
    let changed = frame(&w);
    assert_eq!(w.match_count(), 1);
    assert_eq!(changed, 1);
}

#[test]
fn linked_pictures_stay_in_the_document_tree_even_after_refresh() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("notes");
    std::fs::create_dir_all(base.join("art")).unwrap();
    let path = base.join("study.md");
    std::fs::write(&path, "# Study").unwrap();
    let mut window = loaded(&path);
    let outside = dir.path().join("private.png");
    let image = ::image::RgbImage::new(12, 12);
    for file in [
        base.join("a b.png"),
        base.join("art/b.png"),
        outside.clone(),
    ] {
        image.save(file).unwrap();
    }
    symlink(&outside, base.join("escape.png")).unwrap();
    symlink(dir.path(), base.join("outside")).unwrap();
    symlink("art", base.join("inside")).unwrap();
    let alias = base.join("alias.png");
    image.save(&alias).unwrap();
    let allowed = ["a%20b.png", "art/b.png", "alias.png", "inside/b.png"];
    let urls = allowed
        .into_iter()
        .chain([
            "../private.png",
            "%2e%2e/private.png",
            "escape.png",
            "outside/private.png",
            outside.to_str().unwrap(),
            &format!("file://{}", outside.display()),
        ])
        .map(String::from)
        .collect();
    let drain = |window: &mut MarkdownWindow, task| {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg) = action {
                let _ = window.update(msg);
            }
        }
    };
    let task = window.request_images(urls);
    drain(&mut window, task);
    assert!(allowed.iter().all(|url| window.images.contains_key(*url)));
    assert_eq!(window.images.len(), allowed.len());
    std::fs::remove_file(&alias).unwrap();
    symlink(outside, alias).unwrap();
    let task = window.refresh_linked_images();
    drain(&mut window, task);
    assert!(!window.images.contains_key("alias.png"));
    assert_eq!(window.images.len(), allowed.len() - 1);
}

#[test]
fn late_revert_results_keep_the_current_versions_sheet_open() {
    use edit::SaveOutcome;
    use revert::RevertMessage;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("now.md");
    std::fs::write(&path, "Current").unwrap();
    let mut window = loaded(&path);
    let _ = window.revert_update(RevertMessage::Open);
    let _ = window.revert_update(RevertMessage::Listed(vec![]));
    assert!(window.versions_shown().is_some());
    let earlier = window.edit.load.wrapping_sub(1);
    for outcome in [
        SaveOutcome::Saved {
            saved_text: "Earlier".into(),
            identity: window.edit.disk_identity.clone().unwrap(),
            load: Some(earlier),
        },
        SaveOutcome::Failed("late".into()).begun_in(dir.path().join("old.md"), earlier),
    ] {
        let _ = window.update(Message::Revert(RevertMessage::Done(outcome)));
        assert!(window.versions_shown().is_some());
        assert_eq!(window.edit.text().as_str(), "Current");
    }
}

#[test]
fn selection_at_the_end_of_a_long_line_includes_both_line_endings() {
    let mut edit = edit::EditState::default();
    let prefix = "é".repeat(25_000);
    for ending in ["\n", "\r\n"] {
        let text = format!("{prefix}grade{ending}here");
        let range = prefix.len()..text.len();
        edit.rewrite(text, range.clone(), "select");
        assert_eq!(edit.selected(), range);
    }
}

#[test]
fn the_formatting_bar_follows_the_caret_the_selection_and_the_words() {
    use crate::shortcuts::Format;
    use iced::widget::text_editor::Motion;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.md");
    std::fs::write(&path, "**ab** cd").unwrap();
    let mut w = loaded(&path);
    let _ = w.update(Message::ToggleEdit);
    let _ = w.update(Message::EditAction(Input::Move(Motion::DocumentStart)));
    for _ in 0..3 {
        let _ = w.update(Message::EditAction(Input::Move(Motion::Right)));
    }
    assert!(w.edit.has_format(Format::Bold) && !w.edit.has_format(Format::Heading));
    let _ = w.update(Message::EditAction(Input::Move(Motion::DocumentEnd)));
    assert!(!w.edit.has_format(Format::Bold));
    let _ = w.update(Message::EditAction(Input::SelectAll));
    assert!(!w.edit.has_format(Format::Bold));
    let _ = w.update(Message::Format(Format::Heading));
    assert!(w.edit.has_format(Format::Heading));
}

mod copies;
mod preview;

/// Return near the top puts a block above all others. What is laid out, what
/// is selected and what a link tells of itself move along with their words.
#[test]
fn a_new_block_at_the_top_leaves_those_below_laid_out() {
    use iced::advanced::renderer::Headless;
    use iced::{Event, Point, mouse};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.md");
    let below = "Second [link](https://example.org/a).\n\n- third\n- fourth\n\nLast.";
    std::fs::write(&path, format!("First.\n\n{below}")).unwrap();
    let mut w = loaded(&path);
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut cache = Some(iced_runtime::user_interface::Cache::default());
    let mut frame = |w: &MarkdownWindow| {
        viewer_blocks::TEXT_BUILDS.set(0);
        let mut ui = iced_runtime::UserInterface::build(
            w.view(&Theme::Light),
            iced::Size::new(960., 720.),
            cache.take().unwrap(),
            &mut renderer,
        );
        let mut hovered = Vec::new();
        for spot in 0..96 * 60 {
            let position = Point::new((spot % 96 * 10) as f32, (spot / 96 * 8) as f32);
            let moved = Event::Mouse(mouse::Event::CursorMoved { position });
            let _ = ui.update(
                &[moved],
                mouse::Cursor::Available(position),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut hovered,
            );
        }
        let link = hovered.iter().find_map(|message| match message {
            Message::LinkHovered(block, Some(_)) => Some(*block),
            _ => None,
        });
        cache = Some(ui.into_cache());
        (viewer_blocks::TEXT_BUILDS.get(), link)
    };
    let text = viewer_blocks::first_text;
    assert_eq!(frame(&w), (5, Some(text(1))));
    w.chrome.selection = Some(chrome::Selection {
        block: text(3),
        range: 0..4,
        text: "Last".into(),
    });
    let _ = frame(&w);

    w.set_items(&format!("New.\n\nFirst.\n\n{below}"));
    assert_eq!(w.chrome.selection.as_ref().unwrap().block, text(4));
    assert_eq!(frame(&w), (1, Some(text(2))));
    // And back.
    w.set_items(&format!("First.\n\n{below}"));
    assert_eq!(w.chrome.selection.as_ref().unwrap().block, text(3));
    assert_eq!(frame(&w), (0, Some(text(1))));
}
