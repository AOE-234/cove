use super::*;

#[test]
fn a_repaired_version_cannot_replace_the_current_pdf() {
    crate::pdf::window::save_tests::isolate_stores();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.pdf");
    let original = crate::pdf::test_fixtures::form_fixture();
    let mut damaged = original.clone();
    let at = damaged.windows(9).rposition(|s| s == b"startxref").unwrap();
    damaged[at] = b'?';
    assert!(engine().open_bytes(&damaged).unwrap().was_repaired());
    std::fs::write(&path, damaged).unwrap();
    let before = FileIdentity::of_path(&path).unwrap();
    let store = VersionStore::default_location().unwrap();
    let version = store.keep(&path).unwrap();
    std::fs::write(&path, &original).unwrap();
    let current = FileIdentity::of_path(&path).unwrap();
    store.wrote(&path, &before, &current).unwrap();
    assert!(store.offered_contents(&path, &version).is_ok());
    assert!(put_back(&path, &version, current).is_err());
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn revert_without_a_stamp_closes_the_sheet_and_explains_why() {
    crate::pdf::window::save_tests::isolate_stores();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.pdf");
    let original = crate::pdf::test_fixtures::form_fixture();
    std::fs::write(&path, &original).unwrap();
    let version = VersionStore::default_location()
        .unwrap()
        .keep(&path)
        .unwrap();
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(crate::pdf::window::tests::test_output(open));
    pdf.revert = Some(Sheet::Choosing(vec![version.clone()]));
    let _ = pdf.revert_update(RevertMessage::Ask(version));
    pdf.last_known_stamp = None;
    assert_eq!(pdf.save_state(), SaveState::Saved);
    let task = pdf.revert_update(RevertMessage::Confirm);
    assert!(iced_runtime::task::into_stream(task).is_none());
    assert!(pdf.revert.is_none() && pdf.revert_to.is_none());
    assert!(pdf.notice.is_some() && pdf.can_revert());
    assert_eq!(std::fs::read(path).unwrap(), original);
}

/// The timer of the last edit can end while the older version is put back.
#[test]
fn quick_a_save_that_comes_due_while_reverting_does_not_keep_the_old_pages() {
    crate::pdf::window::save_tests::isolate_stores();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let before = FileIdentity::of_path(&path).unwrap();
    let store = VersionStore::default_location().unwrap();
    let version = store.keep(&path).unwrap();
    std::fs::write(&path, crate::pdf::test_fixtures::navigation_fixture()).unwrap();
    let current = FileIdentity::of_path(&path).unwrap();
    store.wrote(&path, &before, &current).unwrap();
    let (mut pdf, open) = PdfWindow::open(path);
    let _ = pdf.update(crate::pdf::window::tests::test_output(open));
    let pages = |pdf: &PdfWindow| pdf.viewer().unwrap().page_count();
    let old = pages(&pdf);

    pdf.revert = Some(Sheet::Choosing(vec![version.clone()]));
    let _ = pdf.revert_update(RevertMessage::Ask(version));
    let putting_back = pdf.revert_update(RevertMessage::Confirm);
    assert!(pdf.revert == Some(Sheet::Reverting));
    let due = pdf.update(Message::AutosaveDue(pdf.save_generation));
    let done = crate::pdf::window::tests::test_output(putting_back);
    let reload = pdf.update(done);
    assert!(pdf.live_reload_pending.is_some(), "still the old pages");
    let _ = pdf.update(crate::pdf::window::tests::test_output(reload));
    drop(due);
    assert_ne!(pages(&pdf), old);
    assert!(pdf.can_revert() && pdf.is_settled());
}

#[test]
fn revert_waits_for_words_still_being_typed_and_goes_on() {
    use crate::pdf::viewer::editing::EditMessage;
    use iced::widget::text_editor::{Action as Type, Edit};
    crate::pdf::window::save_tests::isolate_stores();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("report.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::navigation_fixture()).unwrap();
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(crate::pdf::window::tests::test_output(open));
    let _ = pdf.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: prev_pdf::geometry::Point::new(60., 60.),
        note: true,
    }));
    let _ = pdf.update(Message::Edit(EditMessage::TextAction(Type::Edit(
        Edit::Paste(Arc::new("92/100".into())),
    ))));
    pdf.revert = Some(Sheet::Saving);
    let mut waiting = vec![pdf.revert_once_saved()];
    while let Some(task) = waiting.pop() {
        for message in crate::with_autosave_delay(std::time::Duration::ZERO, || {
            crate::pdf::window::tests::all_outputs(task)
        }) {
            waiting.push(pdf.update(message));
        }
    }
    assert!(matches!(pdf.revert, Some(Sheet::Choosing(_))));
    let saved = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(saved.last().unwrap().contents, "92/100");
}
