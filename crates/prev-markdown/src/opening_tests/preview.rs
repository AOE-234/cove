use super::*;
#[test]
fn hidden_split_skips_parsing_until_the_page_is_visible() {
    let (_dir, mut w) = editable("# original");
    w.split_orientation = prev_store::settings::SplitOrientation::Vertical;
    let _ = w.update(Message::SetEditPane(edit::EditPane::Split));
    drop(w.edit_body(&Theme::Light, 800.));
    let before = w.content_revision;
    for _ in 0..20 {
        type_char(&mut w, 'a');
    }
    assert_eq!(w.content_revision - before, 0);
    drop(w.edit_body(&Theme::Light, 1200.));
    let _ = w.update(Message::PreviewDue);
    assert_eq!(w.content_revision - before, 1);
    assert_eq!(*w.source, "a".repeat(20) + "# original");
    let mut tasks = Vec::new();
    for _ in 0..20 {
        let task = w.update(Message::EditAction(Input::Edit(Edit::Insert('b'))));
        if let Some(stream) = iced_runtime::task::into_stream(task) {
            tasks.push(stream);
        }
    }
    assert_eq!(tasks.len(), 1);
    let Some(iced_runtime::Action::Output(reply)) = block_on(tasks[0].next()) else {
        panic!()
    };
    let _ = w.update(reply);
    assert_eq!(w.content_revision - before, 2);
    assert_eq!(*w.source, w.edit.current_text());
    type_char(&mut w, '!');
    let _ = w.prepare_output();
    assert_eq!(*w.source, w.edit.current_text());
    save(&mut w);
    assert_eq!(loaded(&w.path).edit.current_text(), w.edit.current_text());
}

#[test]
fn the_first_letter_after_a_pause_is_on_the_page_at_once() {
    use std::time::{Duration, Instant};
    let (_dir, mut w) = editable("# original");
    w.split_orientation = prev_store::settings::SplitOrientation::Vertical;
    let _ = w.update(Message::SetEditPane(edit::EditPane::Split));
    drop(w.edit_body(&Theme::Light, 1200.));
    let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    // The very first one too: opening the note showed how long the page takes.
    let (_, took) = w.edit.refreshed.expect("measured on opening");
    assert!(took > Duration::ZERO);
    for (took, shown) in [(Duration::ZERO, true), (Duration::from_secs(60), false)] {
        w.edit.refreshed = Some((long_ago, took));
        type_char(&mut w, 'a');
        assert_eq!(*w.source == w.edit.current_text(), shown);
        // Whatever follows quickly waits, and is shown together.
        w.edit.refreshed = Some((Instant::now() + Duration::from_secs(60), took));
        type_char(&mut w, 'b');
        assert_ne!(*w.source, w.edit.current_text());
        let _ = w.update(Message::PreviewDue);
        assert_eq!(*w.source, w.edit.current_text());
    }
}

#[test]
fn hidden_contents_leaves_the_whole_preview_width() {
    let (_dir, mut w) = editable("# heading");
    w.chrome.outline = true;
    assert_eq!(w.reading_page_width(900.), 900.);
    w.results.open = true;
    assert!(w.reading_page_width(900.) < 900.);
}

#[test]
fn rename_waits_for_the_current_save() {
    let (_dir, mut w) = editable("notes");
    w.edit.saving = true;
    let task = w.update(Message::Rename);
    assert!(iced_runtime::task::into_stream(task).is_none());
    assert_eq!(w.notice, Some(crate::fl!("rename-still-saving")));
}

#[test]
fn locked_notes_keep_the_unlock_and_retry_path() {
    let (_dir, mut w) = editable("notes");
    type_char(&mut w, '!');
    let _ = w.update(Message::SaveFinished(edit::SaveOutcome::Locked));
    assert!(w.edit_sheet_id().is_none() && w.save_failed());
    save(&mut w);
    assert_eq!(loaded(&w.path).edit.current_text(), "!notes");
}

#[test]
fn pill_menu_keeps_selection_at_window_coordinates() {
    let (_dir, mut w) = editable("notes");
    let _ = w.update(Message::ToggleEdit);
    w.chrome.outline = true;
    w.set_selection_pill_enabled(true);
    w.font_size = 32;
    let _ = w.update(Message::TextSelected(Some(chrome::Selection {
        block: 0,
        range: 0..5,
        text: "notes".into(),
    })));
    w.chrome.pill_pointer.set(Some(iced::Point::new(40., 80.)));
    assert!(w.markdown_pill_overlay(60., 48., 200.).is_none());
    assert!(w.markdown_pill_overlay(900., 48., 600.).is_some());
    w.chrome.lookup_window_point.set(Some((312., 140.)));
    let _ = w.update(Message::PillContext);
    assert_eq!(w.chrome.context, Some(iced::Point::new(312., 140.)));
    assert_eq!(w.chrome.selection.as_ref().unwrap().text, "notes");
}

#[test]
fn layout_menu_uses_the_pointed_notes_size_and_width() {
    let (_dir, mut w) = editable("notes");
    w.set_reading_preferences(16, false);
    w.peer_zoom
        .set(Some(prev_chrome::ui::reading::shell::ZoomState {
            locked: false,
            selected: Some(Action::FitWidth),
            percent: 125,
            text_size: Some(20),
        }));
    assert_eq!(w.pointed_layout(), (20, true));
    let _ = w.update(Message::TextSizeBegin);
    assert_eq!(w.chrome.font_draft.as_deref(), Some("20"));
    let _ = w.update(Message::TextSizeInput("24".into()));
    let _ = w.update(Message::TextSizeCommit);
    assert!(w.chrome.font_draft.is_none());
    assert_eq!(w.reading_preferences(), (16, false));
}
