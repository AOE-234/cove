//! A command chosen while something is still on its way works or says why not.
use super::guards::add;
use super::*;

/// Runs `task` until the count of redactions is settled.
fn count(window: &mut PdfWindow, task: Task<Message>) -> Option<usize> {
    let mut tasks: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    let started = std::time::Instant::now();
    loop {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "the count never came"
        );
        let mut messages = Vec::new();
        tasks.retain_mut(|task| {
            loop {
                match task.next().now_or_never() {
                    Some(Some(iced_runtime::Action::Output(message))) => messages.push(message),
                    Some(Some(_)) => {}
                    answer => return answer.is_none(),
                }
            }
        });
        let busy = window.redact_confirm_pending.is_some()
            || window.saves_running > 0
            || window.viewer().unwrap().has_edits_in_flight();
        if messages.is_empty() && !busy {
            return window.redact_confirm.map(|(_, count, _)| count);
        }
        for message in messages {
            tasks.extend(iced_runtime::task::into_stream(window.update(message)));
        }
        // waits: a pause between two looks at the tasks.
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn write_note(window: &mut PdfWindow, words: &str) {
    let _ = window.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: true,
    }));
    let _ = window.update(Message::Edit(EditMessage::TextAction(Type::Edit(
        Edit::Paste(Arc::new(words.into())),
    ))));
}

fn rename(window: &mut PdfWindow, path: &Path) {
    let mut name = RenameController::named("pages.pdf");
    name.transition(RenamePhase::Renaming {
        target: path.to_path_buf(),
    });
    window.name_popover = Some(name);
}

#[test]
fn apply_redactions_asks_the_first_time_with_a_note_open() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    add(&mut a, 0, "hide", Kind::Redact);
    write_note(&mut a, "Well argued");
    assert!(a.editing_note());
    let task = a.update(Message::PageAction(PageAction::Redact));
    assert_eq!(count(&mut a, task), Some(1));
    let (ticket, _, _) = a.redact_confirm.unwrap();
    let applied = a.update(Message::ApplyConfirmedRedactions(ticket));
    deliver(&mut a, applied);
    save(&mut a);
    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].contents, "Well argued");
}

#[test]
fn a_redaction_drawn_just_before_is_counted() {
    let (_dir, _, mut a) = open(&WIDTHS[..1]);
    add(&mut a, 0, "first", Kind::Redact);
    let drawn = a.update(Message::Edit(EditMessage::Agent(Box::new(
        AgentEdit::Add {
            page: 0,
            annotation: Annotation::new("second", Kind::Redact, Rect::new(30., 0., 60., 24.)),
        },
    ))));
    let asked = a.update(Message::PageAction(PageAction::Redact));
    assert_eq!(count(&mut a, Task::batch([drawn, asked])), Some(2));
}

#[test]
fn a_rename_begun_while_redactions_are_counted_does_not_end_typing() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    add(&mut a, 0, "hide", Kind::Redact);
    a.notes_current_at = None;
    let asked = a.update(Message::PageAction(PageAction::Redact));
    assert!(a.redact_confirm_pending.is_some());
    rename(&mut a, &path);
    for message in super::super::tests::all_outputs(asked) {
        let _ = a.update(message);
    }
    assert!(a.redact_confirm.is_none());
    assert_eq!(a.notice(), Some(&*crate::fl!("pages-redact-wait")));
    a.name_popover = None;
    write_note(&mut a, "92/100");
    save(&mut a);
    assert!(notes_on_disk(&path).contains(&"92/100".to_owned()));
}

#[test]
fn chosen_pages_say_why_they_wait() {
    let (dir, path, mut a) = open(&WIDTHS[..2]);
    let more = dir.path().join("more.pdf");
    std::fs::copy(&path, &more).unwrap();
    let busy = crate::fl!("pages-insert-busy");
    rename(&mut a, &path);
    let _ = a.update(Message::InsertChosen(Ok(vec![more.clone()])));
    assert_eq!(a.notice(), Some(&*busy), "during a rename");
    a.name_popover = None;
    a.notice = None;
    let turned = a.viewer_mut().unwrap().rotate_pages_at(1, Some(0));
    let turned = a.viewer_task(turned);
    let _ = a.update(Message::InsertChosen(Ok(vec![more.clone()])));
    assert_eq!(a.notice(), Some(&*busy), "during a page change");
    deliver(&mut a, turned);
    a.notice = None;
    let inserted = a.update(Message::InsertChosen(Ok(vec![more])));
    let mut answers = super::super::tests::all_outputs(inserted);
    let inserted = a.update(answers.remove(0));
    deliver(&mut a, inserted);
    save(&mut a);
    assert_eq!(on_disk(&path).len(), 4);
}
