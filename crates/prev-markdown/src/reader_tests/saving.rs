use super::*;

fn save_reply(saving: iced::Task<Message>) -> Message {
    use iced::futures::{StreamExt, executor::block_on};
    let mut stream = iced_runtime::task::into_stream(saving).unwrap();
    loop {
        if let iced_runtime::Action::Output(msg @ Message::SaveFinished(_)) =
            block_on(stream.next()).expect("save reply")
        {
            break msg;
        }
    }
}

fn left_while_saving(
    before_it: impl FnOnce(&Path),
) -> (tempfile::TempDir, PathBuf, PathBuf, MarkdownWindow, Message) {
    let (dir, path, mut window) = open_md("first.md", "initial");
    let next = dir.path().join("second.md");
    std::fs::write(&next, "next").unwrap();
    window.edit.content = Some(typed("grade A"));
    before_it(&path);
    let saving = window.start_save();
    window.edit.pending_leave = Some(edit::PendingLeave::FollowLink {
        path: next.clone(),
        section: None,
    });
    let _ = window.update(Message::LeaveDecision(LeaveChoice::DontSave));
    let _ = window.update(Message::FileLoaded(
        window.load_generation,
        next.clone(),
        Ok(read_revision(&next).unwrap()),
    ));
    let late = save_reply(saving);
    (dir, path, next, window, late)
}

#[test]
fn a_covered_note_ignores_typing_and_commands() {
    use crate::shortcuts::Action;
    for conflict in [false, true] {
        let (_dir, path, mut w) = open_md("note.md", "before");
        let _ = w.update(Message::ToggleEdit);
        w.edit.content = Some(typed("after"));
        if conflict {
            w.edit.conflict_sheet = true;
        } else {
            w.edit.pending_leave = Some(edit::PendingLeave::Close);
        }
        assert!(w.edit_sheet_id().is_some());
        for action in [Action::Save, Action::EditMarkdown, Action::ShowAllResults] {
            assert!(w.shortcut(action).is_some());
            assert!(w.is_editing() && !w.is_saving() && !w.results_open());
        }
        let _ = w.update(Message::EditAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Insert('!')),
        ));
        assert_eq!(w.shared_text().as_str(), "after");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "before");
        let _ = w.update(w.cancel_edit_sheet());
        assert!(w.edit_sheet_id().is_none());
        let _ = w.shortcut(Action::ShowAllResults);
        assert!(w.results_open());
    }
}

#[test]
fn a_late_save_never_changes_the_next_file() {
    let (_dir, path, next, mut window, late) = left_while_saving(|_| {});
    let _ = window.update(late);
    assert_eq!(window.source.as_str(), "next");
    assert!(!window.has_unsaved_edits());
    window.edit.content = Some(typed("next, graded"));
    let saving = window.start_save();
    let _ = window.update(Message::SaveFinished(
        edit::SaveOutcome::Failed("late".into()).begun_in(path.clone(), 1),
    ));
    assert!(window.is_saving());
    let _ = window.update(save_reply(saving));
    assert!(!window.is_saving() && !window.has_unsaved_edits());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "grade A");
    assert_eq!(std::fs::read_to_string(&next).unwrap(), "next, graded");
}

#[test]
fn a_late_save_that_failed_names_its_own_file() {
    let (_dir, path, _, mut window, late) =
        left_while_saving(|path| std::fs::write(path, "from another program").unwrap());
    let _ = window.update(late);
    let notice = window.notice.clone().unwrap();
    assert!(notice.contains("first.md"), "{notice}");
    assert!(!window.save_failed() && !window.edit.conflict_sheet && !window.edit.external_change);
    assert_eq!(window.source.as_str(), "next");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "from another program"
    );
}
