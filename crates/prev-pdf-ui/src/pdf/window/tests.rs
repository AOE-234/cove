use super::*;
use crate::pdf::viewer::fixture;
use prev_pdf::{engine::Bitmap, geometry::Size};

pub(super) fn test_output<T>(task: iced::Task<T>) -> T {
    use iced::futures::{StreamExt, executor::block_on};
    let mut stream = iced_runtime::task::into_stream(task).expect("expected a task");
    match block_on(stream.next()) {
        Some(iced_runtime::Action::Output(message)) => message,
        _ => panic!("expected a window message"),
    }
}

pub(super) fn all_outputs<T: 'static>(task: iced::Task<T>) -> Vec<T> {
    use iced::futures::{StreamExt, executor::block_on};
    let Some(stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    block_on(stream.collect::<Vec<_>>())
        .into_iter()
        .filter_map(|action| match action {
            iced_runtime::Action::Output(message) => Some(message),
            _ => None,
        })
        .collect()
}

pub(in crate::pdf) fn open_test_pdf() -> (tempfile::TempDir, PdfWindow) {
    let (dir, _, pdf) = open_pages("page.pdf", 1);
    (dir, pdf)
}

pub(in crate::pdf) fn test_viewer(pdf: PdfWindow) -> Box<PdfViewer> {
    let State::Ready(viewer) = pdf.state else {
        panic!("expected a ready PDF")
    };
    viewer
}

fn open_fixture(bytes: Vec<u8>) -> (tempfile::TempDir, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.pdf");
    std::fs::write(&path, bytes).unwrap();
    let (mut pdf, task) = PdfWindow::open(path);
    let _ = pdf.update(test_output(task));
    (dir, pdf)
}

fn open_pages(name: &str, pages: usize) -> (tempfile::TempDir, std::path::PathBuf, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    write_n_page_pdf(&path, pages);
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    (dir, path, pdf)
}

fn replace_pages(dir: &tempfile::TempDir, path: &Path, name: &str, pages: usize) {
    let replacement = dir.path().join(name);
    write_n_page_pdf(&replacement, pages);
    std::fs::rename(replacement, path).unwrap();
}

fn write_n_page_pdf(path: &Path, pages: usize) {
    let bitmap = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut bytes = prev_pdf::image_page_document(&bitmap, Size::new(200.0, 300.0)).unwrap();
    if pages > 1 {
        let mut doc = MupdfEngine.open_bytes(&bytes).unwrap();
        for at in 1..pages {
            doc.insert_blank_page(at, Size::new(200.0, 300.0)).unwrap();
        }
        bytes = doc.save().unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

fn export_with(
    pdf: &mut PdfWindow,
    dir: &tempfile::TempDir,
    choices: &[ExportMessage],
    name: &str,
) -> Vec<Message> {
    let _ = pdf.update(Message::PageAction(PageAction::Export));
    for choice in choices {
        let _ = pdf.update(Message::Export(choice.clone()));
    }
    all_outputs(pdf.update(Message::Export(ExportMessage::Target(Ok(Some(
        dir.path().join(name),
    ))))))
}

/// Reading a task to its end waits out the autosave pause, so shorten it.
fn saving_soon<T>(run: impl FnOnce() -> T) -> T {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), run)
}

fn deliver(pdf: &mut PdfWindow, messages: Vec<Message>) {
    for message in messages {
        let _ = pdf.update(message);
    }
}

#[test]
fn share_uses_pdf_and_image_save_acknowledgements() {
    let dir = tempfile::tempdir().unwrap();
    let (mut pdf, _) = PdfWindow::open(dir.path().join("paper.pdf"));
    assert!(pdf.share_status().permits(true));
    assert!(!pdf.share_status().permits(false));
    // Acknowledged redactions use this same Changed request. Enqueuing
    // a write and receiving a write error both leave its generation unpaid.
    let _ = pdf.perform_request(Request::Changed);
    assert!(!pdf.share_status().permits(true));
    let _ = pdf.update(Message::Saved(1, 0, Ok(())));
    assert!(pdf.share_status().permits(true));
    let _ = pdf.perform_request(Request::Changed);
    let _ = pdf.update(Message::Saved(2, 0, Err("write failed".into())));
    assert!(!pdf.share_status().permits(true));
}

#[test]
fn an_earlier_save_answering_late_does_not_say_that_saving_goes_on() {
    use crate::saving::SaveState;
    let (_dir, _path, mut pdf) = open_pages("late.pdf", 1);
    let _ = pdf.perform_request(Request::Changed);
    let _ = pdf.perform_request(Request::Changed);
    pdf.saves_running = 1;
    pdf.mark_rename_stopped("changed".into());
    let _ = pdf.update(Message::Saved(1, 0, Ok(())));
    assert_eq!(pdf.saved_generation, 1);
    assert_eq!(pdf.save_state(), SaveState::Failed);
    let stopped = crate::fl!("pdf-save-stopped");
    assert_eq!(pdf.shown_notice(), Some(stopped.as_str()));
}

#[test]
fn redaction_notice_waits_for_saved_disk_write_and_never_fires_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let (mut pdf, _) = PdfWindow::open(dir.path().join("redact.pdf"));
    let _ = pdf.perform_request(Request::Changed);
    let _ = pdf.perform_request(Request::RedactionsApplied(1));
    assert!(
        pdf.notice.is_none(),
        "Applied redaction notice must wait until the validated save lands on disk"
    );
    // A save failure must clear the pending notice and show the error instead.
    let _ = pdf.update(Message::Saved(1, 0, Err("disk full".into())));
    assert_eq!(pdf.notice.as_deref(), Some("disk full"));
    assert!(pdf.pending_redaction_notice.is_none());

    // Reset save_failed and test the success path: notice appears only on Ok(()).
    pdf.save_failed = false;
    pdf.notice = None;
    let _ = pdf.perform_request(Request::Changed);
    let _ = pdf.perform_request(Request::RedactionsApplied(2));
    assert!(pdf.notice.is_none());
    let _ = pdf.update(Message::Saved(2, 0, Ok(())));
    assert_eq!(
        pdf.notice.as_deref(),
        Some(crate::fl!("pages-redactions-applied", count = 2).as_str())
    );
}

#[test]
fn whole_export_keeps_print_and_share_available() {
    let password = [
        ExportMessage::Encrypt(true),
        ExportMessage::Password("pass".into()),
        ExportMessage::Confirm("pass".into()),
    ];
    for choices in [
        vec![],
        password.to_vec(),
        vec![ExportMessage::Flatten(true)],
        vec![ExportMessage::Clean(true)],
        vec![ExportMessage::Reduce(true)],
        vec![ExportMessage::SelectedOnly(true)],
    ] {
        let (dir, mut pdf) = open_test_pdf();
        let done = export_with(&mut pdf, &dir, &choices, "out.pdf");
        deliver(&mut pdf, done);
        MupdfEngine.open(&dir.path().join("out.pdf")).unwrap();
        assert!(pdf.print_available() && pdf.share_available());
    }
}

#[test]
fn failed_whole_export_keeps_print_and_share_available() {
    let (dir, mut pdf) = open_test_pdf();
    let done = export_with(&mut pdf, &dir, &[], "missing-folder/out.pdf");
    assert!(
        done.iter()
            .any(|m| matches!(m, Message::Export(ExportMessage::Done(Err(_)))))
    );
    deliver(&mut pdf, done);
    assert!(pdf.print_available() && pdf.share_available());
}

#[test]
fn export_holds_close_until_the_copy_is_written() {
    use crate::saving::SaveState;
    let (dir, mut pdf) = open_test_pdf();
    let _ = pdf.update(Message::PageAction(PageAction::Export));
    let _ = pdf.update(Message::Export(ExportMessage::Flatten(true)));
    let task = pdf.update(Message::Export(ExportMessage::Target(Ok(Some(
        dir.path().join("out.pdf"),
    )))));
    assert_eq!(pdf.save_state(), SaveState::Saving);
    deliver(&mut pdf, all_outputs(task));
    assert_eq!(pdf.save_state(), SaveState::Saved);
    MupdfEngine.open(&dir.path().join("out.pdf")).unwrap();
}

#[test]
fn numbered_export_refuses_collisions_before_writing_any_page() {
    let (dir, _, mut pdf) = open_pages("Essay.pdf", 2);
    let second = dir.path().join("Essay-2.png");
    std::fs::write(&second, b"existing").unwrap();
    let done = export_with(
        &mut pdf,
        &dir,
        &[ExportMessage::Format(crate::pdf::export::Format::Png)],
        "Essay.png",
    );
    assert_eq!(std::fs::read(&second).unwrap().as_slice(), b"existing");
    assert!(!dir.path().join("Essay-1.png").exists());
    assert!(done.iter().any(
        |m| matches!(m, Message::Export(ExportMessage::Done(Err(e))) if e.contains("Essay-2.png"))
    ));
}

#[test]
fn pdf_live_reload_reloads_clean_external_replacement_preserving_page_and_zoom() {
    let (dir, path, mut pdf) = open_pages("live.pdf", 3);
    assert_eq!(pdf.viewer().unwrap().page_count(), 3);

    // Move to page 2 (index 1) at explicit zoom 1.35.
    let _ = pdf.viewer_update(PdfMessage::GoTo {
        page: 1,
        point: None,
    });
    let _ = pdf.viewer_update(PdfMessage::Zoom(Zoom::To(1.35)));
    assert_eq!(pdf.viewer().unwrap().current, 1);
    assert_eq!(pdf.viewer().unwrap().fit, Fit::Zoom(1.35));

    // External program atomically replaces the PDF with a 4-page build.
    replace_pages(&dir, &path, "live-new.pdf", 4);

    let reload_task = pdf.update(Message::FileChangedOnDisk);
    let opened_msg = test_output(reload_task);
    let _ = pdf.update(opened_msg);

    let viewer = pdf.viewer().unwrap();
    assert_eq!(viewer.page_count(), 4);
    assert_eq!(viewer.current, 1);
    assert_eq!(viewer.fit, Fit::Zoom(1.35));
    assert!(pdf.disk_identity_matches());
}

#[test]
fn pdf_live_reload_protects_unsaved_edits_when_file_replaced_on_disk() {
    let (dir, path, mut pdf) = open_pages("dirty.pdf", 2);
    assert_eq!(pdf.viewer().unwrap().page_count(), 2);

    // Simulate an un-saved edit queued in this window.
    pdf.save_generation += 1;

    replace_pages(&dir, &path, "dirty-new.pdf", 4);

    let _ = pdf.update(Message::FileChangedOnDisk);
    assert!(pdf.live_reload_pending.is_none());
    assert_eq!(pdf.viewer().unwrap().page_count(), 2);
    assert!(
        pdf.shown_notice()
            .is_some_and(|n| n.contains("changed on disk")),
        "expected non-destructive dirty notice, got {:?}",
        pdf.shown_notice()
    );
}

#[test]
fn lock_zoom_holds_back_neither_a_slideshow_nor_new_margins() {
    use prev_store::settings::WidthMargins;
    let (_dir, _, mut pdf) = open_pages("locked.pdf", 3);
    let _ = pdf.shortcut(Action::ToggleSplitView);
    let view = Area {
        x: 0.,
        y: 0.,
        width: 900.,
        height: 600.,
    };
    let _ = pdf.viewer_update(PdfMessage::ViewChanged(view));
    let _ = pdf.split_viewer_update(PdfMessage::ViewChanged(view));
    let _ = pdf.viewer_update(PdfMessage::Zoom(Zoom::To(2.)));
    let _ = pdf.split_viewer_update(PdfMessage::Zoom(Zoom::To(2.)));
    pdf.reading.locks.zoom = true;
    pdf.sync_locks();
    let columns = |pdf: &PdfWindow| {
        [pdf.viewer(), pdf.split_viewer.as_deref()].map(|viewer| {
            let viewer = viewer.unwrap();
            assert!(viewer.layout.zoom == 2. && viewer.locks.zoom);
            viewer.layout.page_area(0).unwrap().x
        })
    };
    let before = columns(&pdf);
    let _ = pdf.set_width_margins(WidthMargins::Edge);
    let after = columns(&pdf);
    assert!(after[0] > before[0] && after[1] > before[1]);

    let _ = pdf.shortcut(Action::ToggleSplitView);
    assert!(!pdf.split_view_active());
    let _ = pdf.shortcut(Action::Slideshow);
    let shown = pdf.viewer().unwrap();
    assert!(pdf.in_slideshow() && shown.fit == Fit::Page && shown.locks.zoom);
    let _ = pdf.shortcut(Action::Slideshow);
    let shown = pdf.viewer().unwrap();
    assert!(!pdf.in_slideshow() && shown.locks.zoom);
    assert!((shown.layout.zoom - 2.).abs() < 0.001);
    assert!(pdf.reading.locks.zoom && !pdf.reading.zoom_notice);
}

#[test]
fn a_file_changed_beside_unsaved_edits_is_told_once_for_each_change() {
    let (dir, path, mut pdf) = open_pages("told.pdf", 2);
    pdf.save_generation += 1;
    pdf.mark_save_failed_for_rename();
    let not_saved = pdf.shown_notice().map(str::to_owned);
    assert!(not_saved.is_some());
    for (name, pages) in [("first.pdf", 4), ("second.pdf", 5)] {
        replace_pages(&dir, &path, name, pages);
        let _ = pdf.update(Message::FileChangedOnDisk);
        assert!(pdf.shown_notice().unwrap().contains("changed on disk"));
        let _ = pdf.update(Message::DismissNotice);
        let _ = pdf.update(Message::FileChangedOnDisk);
        assert_eq!(pdf.shown_notice(), not_saved.as_deref());
    }
}

#[test]
fn the_tool_in_hand_stays_when_the_file_is_read_again() {
    use crate::pdf::markup::Tool;
    use crate::pdf::viewer::ReadingPointer;
    for reverted in [false, true] {
        for hand in [false, true] {
            let (dir, path, mut pdf) = open_pages("tool.pdf", 2);
            let viewer = pdf.viewer_mut().unwrap();
            if hand {
                viewer.reading_pointer.set(ReadingPointer::KeyHand);
            } else {
                viewer.edit.tool = Tool::Draw;
            }
            let before = pdf.step_tool();
            replace_pages(&dir, &path, "new.pdf", 4);
            let reload = if reverted {
                pdf.saves_running += 1;
                pdf.update(Message::Revert(RevertMessage::Done(Ok(()))))
            } else {
                pdf.update(Message::FileChangedOnDisk)
            };
            let opened = test_output(reload);
            let _ = pdf.update(opened);
            assert_eq!(pdf.viewer().unwrap().page_count(), 4);
            let after = pdf.step_tool();
            assert!(after.hand == hand && after.tool == before.tool);
        }
    }
}

/// Checking again twice a second for as long as the file stays damaged would
/// read the whole of it each time.
#[test]
fn a_damaged_replacement_is_opened_once_and_a_good_one_after_it_is_shown() {
    let (dir, path, mut pdf) = open_pages("damaged.pdf", 2);
    std::fs::write(&path, b"%PDF-1.7 half a file").unwrap();
    let first = pdf.update(Message::FileChangedOnDisk);
    assert!(pdf.live_reload_pending.is_some());
    let opened = test_output(first);
    let _ = pdf.update(opened);
    assert_eq!(pdf.viewer().unwrap().page_count(), 2);
    let _ = pdf.update(Message::FileChangedOnDisk);
    assert!(pdf.live_reload_pending.is_none());

    replace_pages(&dir, &path, "whole.pdf", 4);
    let task = pdf.update(Message::FileChangedOnDisk);
    let opened = test_output(task);
    let _ = pdf.update(opened);
    assert_eq!(pdf.viewer().unwrap().page_count(), 4);
}

#[test]
fn other_windows_can_change_bookmarks_while_clear_bookmarks_asks() {
    let (_dir, _, mut pdf) = open_pages("marked.pdf", 2);
    let _ = pdf.update(Message::ToggleBookmark(0));
    assert_eq!(pdf.bookmarks().len(), 1);
    let store = prev_store::bookmarks::default_path().unwrap();
    for agreed in [false, true] {
        let _ = pdf.clear_bookmarks_if(|_, _, _| {
            assert!(prev_store::catalog_lock(&store).is_ok());
            agreed
        });
        assert_eq!(pdf.bookmarks().is_empty(), agreed);
    }
}

#[test]
fn bookmarks_that_could_not_be_read_at_opening_are_kept() {
    if !super::save_tests::alone() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let (_dir, path, mut pdf) = open_pages("marked.pdf", 3);
    let _ = pdf.update(Message::ToggleBookmark(0));
    pdf.rename_bookmark(0, "Grades", false);
    let store = prev_store::bookmarks::default_path().unwrap();
    let readable = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&store, mode).unwrap();
    };
    let kept = || {
        let all = BookmarkStore::read_for_update(&store).unwrap();
        let rows = all.get(&pdf.path).iter();
        rows.map(|b| (b.page, b.title.clone())).collect::<Vec<_>>()
    };
    let grades = (0, "Grades".to_owned());
    for page in [0, 2] {
        readable(0);
        let (mut again, open) = PdfWindow::open(path.clone());
        let _ = again.update(test_output(open));
        let _ = again.update(Message::ToggleBookmark(page));
        readable(0o644);
        assert!(again.notice().is_some() && again.bookmarks().is_empty());
        assert_eq!(kept(), std::slice::from_ref(&grades));

        let _ = again.update(Message::ToggleBookmark(page));
        assert_eq!(again.notice(), None);
        assert_eq!(kept()[0], grades);
        let pages: Vec<_> = kept().iter().map(|(page, _)| *page).collect();
        assert_eq!(pages, if page == 0 { vec![0] } else { vec![0, page] });
        assert_eq!(again.bookmarks().len(), pages.len());
    }
}

#[test]
fn reopened_pdf_redaction_confirm_loads_actual_mark_count_when_notes_unloaded() {
    use prev_pdf::annotation::{Annotation, Kind};
    use prev_pdf::geometry::Rect;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reopened-redact.pdf");
    write_n_page_pdf(&path, 1);
    {
        let mut doc = MupdfEngine.open(&path).unwrap();
        doc.add_annotation(
            0,
            &Annotation::new(
                "saved-redact-1",
                Kind::Redact,
                Rect::new(20., 20., 120., 60.),
            ),
            None,
        )
        .unwrap();
        std::fs::write(&path, doc.save().unwrap()).unwrap();
    }
    let (mut pdf, open_task) = PdfWindow::open(path);
    deliver(&mut pdf, all_outputs(open_task));
    assert!(pdf.notes.is_empty() && pdf.notes_current_at.is_none());

    let confirm = pdf.update(Message::PageAction(PageAction::Redact));
    assert!(pdf.redact_confirm.is_none() && pdf.redact_confirm_pending.is_some());
    deliver(&mut pdf, all_outputs(confirm));
    assert!(pdf.redact_confirm.map(|(_, c, _)| c) == Some(1) && pdf.redaction_count() == 1);

    assert!(
        pdf.shortcut(Action::Undo).is_some() && pdf.redact_confirm.map(|(_, c, _)| c) == Some(1)
    );
    let _ = pdf.update(Message::Edit(EditMessage::Undo));
    assert_eq!(pdf.redact_confirm.map(|(_, c, _)| c), Some(1));

    let (stale_ticket, _, _) = pdf.redact_confirm.unwrap();
    let _ = pdf.perform_request(Request::Changed);
    assert!(pdf.redact_confirm.is_none());
    assert!(all_outputs(pdf.update(Message::ApplyConfirmedRedactions(stale_ticket))).is_empty());
    assert!(!pdf.original_kept && pdf.redact_confirm.is_none());

    pdf.notes_current_at = None;
    let pending = pdf.update(Message::PageAction(PageAction::Redact));
    assert!(pdf.redact_confirm_pending.is_some());
    let _ = pdf.shortcut(Action::Escape);
    assert!(pdf.redact_confirm_pending.is_none());
    deliver(&mut pdf, all_outputs(pending));
    assert!(pdf.redact_confirm.is_none());

    let old_gen = pdf.viewer_generation.saturating_sub(1);
    let ticket = pdf.redact_confirm_ticket;
    let _ = pdf.update(Message::RedactCountLoaded(
        ticket,
        old_gen,
        0,
        Ok(pdf.notes.clone()),
    ));
    assert!(pdf.redact_confirm.is_none());

    let stale_edits = pdf.viewer().unwrap().edits_sent() + 1;
    let cur = pdf.redact_confirm_ticket;
    pdf.redact_confirm = Some((cur, 1, stale_edits));
    let refresh = pdf.update(Message::ApplyConfirmedRedactions(cur));
    assert!(!pdf.original_kept);
    deliver(&mut pdf, all_outputs(refresh));
    assert_eq!(pdf.redact_confirm.map(|(_, c, _)| c), Some(1));

    let (_, _, mut plain) = open_pages("no-redactions.pdf", 1);
    let plain_task = plain.update(Message::PageAction(PageAction::Redact));
    deliver(&mut plain, all_outputs(plain_task));
    assert!(
        plain.redact_confirm.is_none()
            && plain.notice.as_deref() == Some(crate::fl!("pages-no-redactions").as_str())
    );
}

#[test]
fn sidebar_search_page_move_hidden_thumbnails_and_note_filters() {
    use iced::futures::executor::block_on;
    use prev_pdf::annotation::{Kind, TextMarkup};

    // 1. Context search switches once and restores prior sidebar + rail offset.
    let (_d1, mut pdf) = open_fixture(fixture::form_fixture());
    let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    pdf.thumbnails_view = (417., 240.);
    pdf.search_focused = true;
    let width = pdf.sidebar_width.value;
    let q = |s: &str| Message::Viewer(PdfMessage::SearchChanged(s.into()));
    let _ = pdf.update(q("  "));
    assert_eq!(pdf.sidebar, Some(Sidebar::Thumbnails));
    let _ = pdf.update(q("a"));
    assert!(
        pdf.sidebar == Some(Sidebar::Search)
            && pdf.sidebar_width.value == width
            && pdf.search_focused
    );
    let _ = pdf.update(Message::CloseResults);
    assert_eq!(pdf.thumbnails_view, (417., 240.));
    let _ = pdf.update(q("ab"));
    assert_eq!(pdf.sidebar, Some(Sidebar::Thumbnails));
    let _ = pdf.update(q(""));
    let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Contents)));
    pdf.results.rail_y = 122.;
    let _ = pdf.shortcut(Action::ShowAllResults);
    assert_eq!(pdf.sidebar, Some(Sidebar::Search));
    let _ = pdf.update(Message::CloseResults);
    assert!(pdf.sidebar == Some(Sidebar::Contents) && pdf.results.rail_y == 122.);

    // 2. Undo/redo of page move keeps thumbnail scroll view and rejects stale outlines.
    let kids = (3..15)
        .map(|n| format!("{n} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut objs = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count 12 >>").into_bytes(),
    ];
    objs.extend((3..15).map(|n| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 {}] >>",
            77 + n
        )
        .into_bytes()
    }));
    let (_d2, mut pdf) = open_fixture(fixture::assemble_pdf(&objs));
    let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    let view = (800.0, 500.0);
    pdf.thumbnails_view = view;
    let original = pdf.viewer().unwrap().info.page_sizes.clone();
    let epoch = pdf.viewer().unwrap().page_map();
    let heading = OutlineItem {
        title: "Old heading".into(),
        target: Some(prev_pdf::engine::LinkTarget::Page {
            index: 10,
            point: None,
        }),
        children: vec![],
    };
    let _ = pdf.update(Message::OutlineLoaded(
        pdf.viewer_generation,
        epoch,
        vec![heading.clone()],
    ));
    let moved = test_output(pdf.viewer_mut().unwrap().move_pages(&[10], 12));
    let _ = pdf.update(Message::Viewer(moved));
    assert_ne!(pdf.viewer().unwrap().page_map(), epoch);
    let _ = pdf.update(Message::OutlineLoaded(
        pdf.viewer_generation,
        epoch,
        vec![heading],
    ));
    assert!(
        pdf.viewer().unwrap().info.outline.is_empty()
            && pdf.viewer().unwrap().info.page_sizes != original
            && pdf.thumbnails_view == view
    );
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
        page: 0,
        point: None,
    }));
    pdf.thumbnails_view = view;
    let undo = test_output(pdf.shortcut(Action::Undo).unwrap());
    let thumbs = all_outputs(saving_soon(|| pdf.update(undo)));
    assert!(
        pdf.viewer().unwrap().current == 0
            && pdf.viewer().unwrap().info.page_sizes == original
            && pdf.thumbnails_view == view
    );
    assert!(thumbs.iter().any(|m| matches!(m, Message::Viewer(PdfMessage::Fresh(_, inner)) if matches!(inner.as_ref(), PdfMessage::DisplayReady(7.., Some(_))))));
    let redo = test_output(pdf.shortcut(Action::Redo).unwrap());
    let _ = pdf.update(redo);
    assert!(pdf.thumbnails_view == view && pdf.viewer().unwrap().info.page_sizes != original);
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
        page: 11,
        point: None,
    }));
    assert!(pdf.thumbnails_view.0 > view.0);

    // 3. Hidden thumbnails clear multi-selection and cannot route page actions to hidden pages.
    for sidebar in [None, Some(Sidebar::Notes)] {
        for action in [PageAction::RotateRight, PageAction::Delete] {
            let (_dir, _, mut pdf) = open_pages("pages.pdf", 4);
            let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
            pdf.viewer_mut().unwrap().selected_pages.extend([0, 1, 2]);
            pdf.pages_focus = true;
            let _ = pdf.update(Message::ShowSidebar(sidebar));
            assert!(!pdf.pages_focus && pdf.viewer().unwrap().selected_pages.is_empty());
            pdf.pages_focus = true;
            assert!(iced_runtime::task::into_stream(pdf.shortcut(Action::Copy).unwrap()).is_none());
            let _ = pdf.shortcut(Action::SelectAll);
            assert_eq!(pdf.viewer().unwrap().target_pages(), vec![0]);
            let _ = pdf.page_action(action);
            let copy = flatten(block_on(pdf.viewer().unwrap().handle.print_copy())).unwrap();
            let doc = MupdfEngine.open_bytes(&copy).unwrap();
            if matches!(action, PageAction::Delete) {
                assert_eq!(doc.page_count().unwrap(), 3);
            } else {
                assert_eq!(
                    (doc.page_size(0).unwrap(), doc.page_size(1).unwrap()),
                    (Size::new(300., 200.), Size::new(200., 300.))
                );
            }
        }
    }

    // 4. NoteFilter matches each annotation category cleanly.
    let (hl, note, text, ink) = (
        Kind::Markup {
            style: TextMarkup::Highlight,
            quads: vec![],
        },
        Kind::Note,
        Kind::FreeText,
        Kind::Ink(vec![]),
    );
    assert!(NoteFilter::All.matches(&hl) && NoteFilter::All.matches(&ink));
    assert!(NoteFilter::Highlights.matches(&hl) && !NoteFilter::Highlights.matches(&note));
    assert!(
        NoteFilter::NotesAndText.matches(&note)
            && NoteFilter::NotesAndText.matches(&text)
            && !NoteFilter::NotesAndText.matches(&hl)
    );
    assert!(
        NoteFilter::DrawingsAndShapes.matches(&ink)
            && !NoteFilter::DrawingsAndShapes.matches(&note)
    );
}

fn markup_bar_button(pdf: &PdfWindow, action: Action) -> Option<Message> {
    use iced::{
        Event, Point, Size,
        advanced::{clipboard, renderer::Headless},
        futures::executor::block_on,
        mouse,
    };
    use iced_runtime::user_interface::UserInterface;
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .unwrap();
    let viewer = pdf.viewer().unwrap();
    let size = Size::new(280.0, 520.0);
    let mut menu = UserInterface::build(
        pdf.test_marking_overflow(viewer, 1100.0),
        size,
        Default::default(),
        &mut renderer,
    );
    for y in (12..480).step_by(12) {
        let center = Point::new(size.width / 2.0, y as f32);
        let mut msgs = vec![];
        let _ = menu.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: center }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(center),
            &mut renderer,
            &mut clipboard::Null,
            &mut msgs,
        );
        if matches!(msgs.as_slice(), [Message::ReadingShortcut(found)] if *found == action) {
            return msgs.pop();
        }
    }
    None
}

#[test]
fn typing_note_and_form_drafts_survive_document_undo_redo_and_shortcuts() {
    use crate::pdf::{
        markup::{Shape, Tool},
        viewer::editing::{AgentEdit, FieldEdit, TextEdit},
    };
    use crate::shortcuts::ToolKey;
    use iced::advanced::text::editor::{Action as TextAction, Edit as TextChange};
    use iced::futures::executor::block_on;
    use prev_pdf::{
        annotation::{Annotation, Kind, TextMarkup},
        geometry::Rect,
    };

    for form in [false, true] {
        let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
        let mut earlier = Annotation::new("earlier", Kind::Note, Rect::new(20., 20., 50., 50.));
        earlier.contents = "Earlier grade".into();
        let draft = Annotation::new("draft", Kind::Note, Rect::new(80., 20., 110., 50.));
        let expendable = Annotation::new("redo", Kind::Note, Rect::new(140., 20., 170., 50.));
        for annotation in [earlier, draft.clone(), expendable] {
            let t = pdf.update(Message::Edit(EditMessage::Agent(Box::new(
                AgentEdit::Add {
                    page: 0,
                    annotation,
                },
            ))));
            deliver(&mut pdf, all_outputs(t));
        }
        let undo = pdf.shortcut(Action::Undo).unwrap();
        deliver(&mut pdf, all_outputs(undo));
        pdf.image_mode = true;
        for action in [Action::Undo, Action::Redo] {
            assert!(markup_bar_button(&pdf, action).is_some());
        }
        pdf.image_mode = false;
        let get_markup = |h: &DocumentHandle| flatten(block_on(h.markup(0))).unwrap();
        let typing = if form {
            let field = get_markup(pdf.document().unwrap())
                .fields
                .into_iter()
                .find(|f| f.name == "name")
                .unwrap();
            pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
                page: 0,
                value: field.value.clone(),
                field,
            });
            EditMessage::FieldInput("Typed grade".into())
        } else {
            pdf.viewer_mut().unwrap().edit.text = Some(TextEdit {
                page: 0,
                annotation: draft,
                content: iced::widget::text_editor::Content::new(),
                runs: vec![],
                fresh: true,
                title: String::new(),
            });
            EditMessage::TextAction(TextAction::Edit(TextChange::Paste(Arc::new(
                "Typed grade".into(),
            ))))
        };
        let _ = pdf.update(Message::Edit(typing));
        assert!(pdf.blocks_shortcut_input());
        // A note's typing can be undone; the document's own history waits.
        let typing = (!form).then_some(crate::undo::Label::Step("typing"));
        assert_eq!(pdf.undo_state().undo, typing);
        assert_eq!(pdf.undo_state().redo, None);
        let before = pdf.viewer().unwrap().edit.tool;
        let _ = pdf.shortcut(Action::Tool(ToolKey::Pen)).unwrap();
        assert_eq!(pdf.viewer().unwrap().edit.tool, before);
        let key = Key::Character("z".into());
        for (action, mods) in [
            (Action::Undo, Modifiers::LOGO),
            (Action::Redo, Modifiers::LOGO | Modifiers::SHIFT),
        ] {
            let _ = pdf.update(Message::ReadingShortcut(action));
            let kb = crate::shortcuts::lookup(&key, mods).unwrap();
            assert_eq!(kb, action);
            let _ = pdf.shortcut(kb).unwrap();
            pdf.image_mode = true;
            assert!(markup_bar_button(&pdf, action).is_none());
            pdf.image_mode = false;
            assert!(
                pdf.viewer().unwrap().edit.field.is_some() == form
                    && pdf.viewer().unwrap().edit.text.is_some() == !form
            );
        }
        let direct = saving_soon(|| pdf.update(Message::Edit(EditMessage::Redo)));
        deliver(&mut pdf, all_outputs(direct));
        assert!(
            all_outputs(pdf.save_everything())
                .iter()
                .any(|m| matches!(m, Message::Saved(_, _, Ok(()))))
        );
        let (reopened, ready) = DocumentHandle::open(engine(), pdf.path.clone());
        assert!(matches!(
            flatten(block_on(ready)).unwrap(),
            Opened::Ready(_)
        ));
        let markup = get_markup(&reopened);
        assert!(
            markup
                .annotations
                .iter()
                .any(|a| a.id == "earlier" && a.contents == "Earlier grade")
                && !markup.annotations.iter().any(|a| a.id == "redo")
        );
        if form {
            assert!(
                markup
                    .fields
                    .iter()
                    .any(|f| f.name == "name" && f.value == "Typed grade")
            );
        } else {
            assert!(
                markup
                    .annotations
                    .iter()
                    .any(|a| a.id == "draft" && a.contents == "Typed grade")
            );
        }
    }

    // Tool style shortcuts & stamp target validation.
    let (_d2, mut pdf) = open_fixture(fixture::form_fixture());
    for (key, tool) in [
        (ToolKey::Underline, Tool::Highlight(TextMarkup::Underline)),
        (ToolKey::Strike, Tool::Highlight(TextMarkup::StrikeOut)),
        (ToolKey::Highlight, Tool::Highlight(TextMarkup::Highlight)),
        (ToolKey::Draw(Shape::Arrow), Tool::Shape(Shape::Arrow)),
        (ToolKey::Draw(Shape::Line), Tool::Shape(Shape::Line)),
        (
            ToolKey::Draw(Shape::Rectangle),
            Tool::Shape(Shape::Rectangle),
        ),
        (ToolKey::Redact, Tool::Redact),
    ] {
        let _ = pdf.shortcut(Action::Tool(key)).unwrap();
        assert_eq!(pdf.viewer().unwrap().edit.tool, tool);
    }
    let edits = pdf.viewer().unwrap().edits_sent();
    let on = |page| {
        drag_ui::ImageDrop::on(
            pdf.viewer().unwrap(),
            page,
            prev_pdf::geometry::Point::new(60., 60.),
        )
    };
    let (now, later) = (on(0), on(1));
    let img = || {
        Ok(crate::paste::Clip::Image(Bitmap {
            width: 2,
            height: 2,
            pixels: vec![255; 16],
        }))
    };
    for msg in [
        Message::ImageStamp(
            now.clone(),
            edits,
            Ok(crate::paste::Clip::Text("grade".into())),
        ),
        Message::ImageStamp(later, edits, img()),
        Message::ImageStamp(now.clone(), edits + 1, img()),
    ] {
        let _ = pdf.update(msg);
    }
    assert_eq!(pdf.viewer().unwrap().edits_sent(), edits);
    let _ = pdf.update(Message::ImageStamp(now, edits, img()));
    assert!(pdf.viewer().unwrap().edits_sent() > edits);
}

#[test]
fn canvas_context_press_find_select_narrow_more_split_and_reload_guards() {
    use crate::pdf::viewer::editing::TextEdit;
    use iced::{
        Event,
        advanced::{Layout, Shell, clipboard, layout::Limits, renderer::Headless, widget::Tree},
        futures::{StreamExt, executor::block_on},
        keyboard, mouse,
    };
    use iced_runtime::user_interface::{Cache, UserInterface};
    use prev_pdf::{
        annotation::{Annotation, Field, FieldKind, Kind},
        geometry::{Point, Rect},
    };

    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();

    // 1. Secondary press opens page menu over page, field editor, and note editor alike.
    let (_d1, mut pdf) = open_test_pdf();
    let rect = Rect::new(40., 40., 150., 80.);
    for editor in ["page", "field", "note"] {
        let v = pdf.viewer_mut().unwrap();
        (v.edit.field, v.edit.text) = (None, None);
        let point = match editor {
            "field" => {
                v.focus_field(
                    0,
                    Field {
                        id: 1,
                        owner: 0,
                        name: "Test".into(),
                        kind: FieldKind::Text {
                            multiline: false,
                            password: false,
                        },
                        rect,
                        value: "Student grade".into(),
                        on_value: None,
                        read_only: false,
                        font: Default::default(),
                        padding: 2.,
                        max_len: None,
                        font_size: 12.0,
                    },
                );
                Point::new(100., 60.)
            }
            "note" => {
                let mut ann = Annotation::new("note", Kind::Note, Rect::new(10., 10., 25., 25.));
                ann.contents = "Grade".into();
                v.edit.text = Some(TextEdit {
                    page: 0,
                    annotation: ann,
                    content: iced::widget::text_editor::Content::with_text("Grade"),
                    runs: vec![],
                    fresh: false,
                    title: String::new(),
                });
                Point::new(70., 50.)
            }
            _ => Point::new(100., 60.),
        };
        let v = pdf.viewer().unwrap();
        let (x, y) = v.layout.to_document(0, point).unwrap();
        let cursor = mouse::Cursor::Available(iced::Point::new(x - v.view.x, y - v.view.y));
        for (button, mods) in [
            (mouse::Button::Right, keyboard::Modifiers::empty()),
            (mouse::Button::Left, keyboard::Modifiers::CTRL),
        ] {
            let mut body = pdf.canvas(v, None);
            let mut tree = Tree::new(&body);
            let size = iced::Size::new(700., 600.);
            let node = body
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(size, size));
            let mut msgs = vec![];
            for ev in [
                Event::Keyboard(keyboard::Event::ModifiersChanged(mods)),
                Event::Mouse(mouse::Event::ButtonPressed(button)),
            ] {
                body.as_widget_mut().update(
                    &mut tree,
                    &ev,
                    Layout::new(&node),
                    cursor,
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut msgs),
                    &iced::Rectangle::with_size(size),
                );
            }
            assert_eq!(
                msgs.iter()
                    .filter(|m| matches!(m, Message::ContextMenu { .. }))
                    .count(),
                1,
                "{editor} {button:?}"
            );
            assert!(!msgs.iter().any(|m| matches!(
                m,
                Message::Viewer(PdfMessage::Press { .. } | PdfMessage::Panning(true))
                    | Message::Edit(_)
            )));
        }
    }

    // 2. Find selects the existing query so typing replaces it; narrow toolbar keeps More button width.
    let (_d2, mut pdf) = open_test_pdf();
    let _ = pdf.update(Message::Viewer(PdfMessage::SearchChanged("glucose".into())));
    let find_task = pdf.shortcut(Action::Find).unwrap();
    let mut ui = UserInterface::build(
        pdf.view(),
        iced::Size::new(1200.0, 700.0),
        Cache::default(),
        &mut renderer,
    );
    let mut stream = iced_runtime::task::into_stream(find_task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Widget(mut op) = action {
            ui.operate(&renderer, op.as_mut());
            let _ = op.finish();
        }
    }
    let typed = Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("x".into()),
        modified_key: Key::Character("x".into()),
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyX),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: Some("x".into()),
        repeat: false,
    });
    let mut msgs = Vec::new();
    let _ = ui.update(
        &[typed],
        mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut msgs,
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Viewer(PdfMessage::SearchChanged(q)) if q == "x"))
    );

    let narrowest = MIN_WINDOW.width - 2.0 * (component::FLOATING_MARGIN + 12.0);
    let viewer = pdf.viewer().unwrap();
    for width in [550.0, 500.0, narrowest] {
        let mut toolbar = pdf.toolbar_at(viewer, width);
        let mut tree = Tree::new(&toolbar);
        let layout = toolbar.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &Limits::new(iced::Size::ZERO, iced::Size::new(width, 56.0)),
        );
        let controls = &layout.children()[1];
        assert!(
            controls.children()[0]
                .children()
                .last()
                .unwrap()
                .size()
                .width
                >= component::TOOL_WIDTH,
            "{width}"
        );
    }

    // 3. Reload respects a closed split and rejects stale outline/notes; split scrolls independently & export defers reload.
    let (dir, path, mut pdf) = open_pages("live.pdf", 3);
    let old = pdf.viewer_generation;
    let _ = pdf.shortcut(Action::ToggleSplitView);
    replace_pages(&dir, &path, "replacement.pdf", 4);
    let reload = test_output(pdf.update(Message::FileChangedOnDisk));
    let _ = pdf.shortcut(Action::ToggleSplitView);
    assert!(!pdf.split_view_active());
    pdf.pairing.paired = true;
    pdf.reading.linked.enabled = true;
    pdf.reading.pane = crate::ui::reading::controls::Pane::Second;
    let _ = pdf.update(reload);
    assert!(
        pdf.viewer().unwrap().page_count() == 4
            && !pdf.split_view_active()
            && pdf.reading.linked.enabled
            && pdf.reading.pane == crate::ui::reading::controls::Pane::Second
    );
    let _ = pdf.update(Message::OutlineLoaded(old, 0, vec![]));
    let _ = pdf.update(Message::NotesLoaded(old, 0, vec![]));
    assert!(!pdf.outline_loaded && pdf.notes_current_at.is_none());
    let _ = pdf.update(Message::OutlineLoaded(pdf.viewer_generation, 0, vec![]));
    let _ = pdf.update(Message::NotesLoaded(pdf.viewer_generation, 0, vec![]));
    assert!(pdf.outline_loaded && pdf.notes_current_at == Some(0));

    let (dir, _, mut pdf) = open_pages("split.pdf", 3);
    let _ = pdf.shortcut(Action::ToggleSplitView);
    assert!(pdf.split_view_active() && pdf.split_viewer.as_ref().unwrap().read_only);
    let _ = pdf.update(Message::SplitViewer(PdfMessage::GoTo {
        page: 2,
        point: None,
    }));
    assert!(pdf.viewer().unwrap().current == 0 && pdf.split_viewer.as_ref().unwrap().current == 2);
    let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    pdf.viewer_mut().unwrap().selected_pages.insert(1);
    let _ = pdf.page_action(PageAction::Export);
    assert!(pdf.export_dialog.is_some());
    replace_pages(&dir, &pdf.path, "split-new.pdf", 5);
    let _ = pdf.update(Message::FileChangedOnDisk);
    assert!(
        pdf.live_reload_pending.is_none()
            && pdf.viewer().unwrap().page_count() == 3
            && pdf.viewer().unwrap().selected_pages.contains(&1)
    );
    // The file was swapped: only Cove may take it, as the document shown.
    crate::dnd::TEST_DRAGS.set(Some(Vec::new()));
    let _ = pdf.update(Message::DragDocumentTitle);
    let drags = crate::dnd::TEST_DRAGS.take().unwrap();
    assert!(drags[0].cove_only && pdf.take_drag_started());
    assert_eq!(pdf.file_gap(), Some(crate::fl!("drag-changed-outside")));
    pdf.export_dialog = None;
    let _ = pdf.shortcut(Action::ToggleSplitView);
    assert!(!pdf.split_view_active());
}

#[test]
fn active_grade_and_typing_supersede_waiting_find_steps() {
    use crate::pdf::viewer::{editing::FieldEdit, find_tests::pending_find};
    use iced::widget::text_editor;
    use prev_pdf::{
        annotation::{Annotation, Kind},
        geometry::Rect,
    };

    // 1. Opening an existing FreeText/Note (page or sidebar) cancels pending Find step.
    for (kind, sidebar) in [
        (Kind::FreeText, false),
        (Kind::Note, false),
        (Kind::Note, true),
    ] {
        let (_dir, _, mut pdf) = open_pages("notes.pdf", 3);
        let v = pdf.viewer_mut().unwrap();
        let _ = v.update(PdfMessage::SetMode(
            crate::pdf::layout::ViewMode::SinglePage,
        ));
        let remaining = pending_find(v, 0, 1);
        let _ = v.update(PdfMessage::NextMatch);
        let before = v.view;
        let mut grade = Annotation::new("grade", kind, Rect::new(40., 40., 150., 80.));
        grade.contents = "Grade".into();
        v.markup.entry(0).or_default().annotations.push(grade);
        if sidebar {
            let _ = pdf.update(Message::EditSidebarNote(0, "grade".into()));
        } else {
            let _ = pdf.edit_page_note(0, "grade");
        }
        let _ = pdf.update(Message::Edit(EditMessage::TextAction(
            text_editor::Action::Edit(text_editor::Edit::Insert('9')),
        )));
        let v = pdf.viewer_mut().unwrap();
        let typed = v.edit.text.as_ref().unwrap().content.text();
        assert!(typed.contains('9'));
        for msg in remaining {
            let _ = v.update(msg);
        }
        assert!(v.current == 0 && v.view == before);
        let edit = v.edit.text.as_ref().unwrap();
        assert!(edit.page == 0 && edit.annotation.id == "grade" && edit.content.text() == typed);
        let _ = v.update(PdfMessage::Editing(EditMessage::CommitText));
        let _ = v.update(PdfMessage::NextMatch);
        assert_eq!(v.current, 1);
    }

    // 2. Resuming typing/formatting/title/field input keeps grade in view; cursor-only still jumps.
    let mut doc = MupdfEngine.open_bytes(&fixture::form_fixture()).unwrap();
    for at in 1..=2 {
        doc.insert_blank_page(at, Size::new(600., 800.)).unwrap();
    }
    let bytes = doc.save().unwrap();
    for input in [
        "body",
        "title",
        "title paste",
        "field",
        "format",
        "cursor only",
    ] {
        let (_dir, mut pdf) = open_fixture(bytes.clone());
        let v = pdf.viewer_mut().unwrap();
        let _ = v.update(PdfMessage::SetMode(
            crate::pdf::layout::ViewMode::SinglePage,
        ));
        let remaining = pending_find(v, 0, 1);
        if input == "field" {
            let field = flatten(iced::futures::executor::block_on(v.handle.markup(0)))
                .unwrap()
                .fields
                .into_iter()
                .find(|f| f.name == "name")
                .unwrap();
            v.edit.field = Some(FieldEdit {
                page: 0,
                value: field.value.clone(),
                field,
            });
        } else {
            let _ = pdf.update(Message::Edit(EditMessage::CreateContextText {
                page: 0,
                point: prev_pdf::geometry::Point::new(100., 140.),
                note: input.starts_with("title"),
            }));
        }
        if input == "format" {
            for a in [
                text_editor::Action::Edit(text_editor::Edit::Insert('9')),
                text_editor::Action::SelectAll,
            ] {
                let _ = pdf.update(Message::Edit(EditMessage::TextAction(a)));
            }
        }
        let _ = pdf.shortcut(Action::FindNext).unwrap();
        assert_eq!(pdf.viewer().unwrap().current, 0);
        let insert = text_editor::Action::Edit(text_editor::Edit::Insert('9'));
        let edit = match input {
            "format" => EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
            "body" => EditMessage::TextAction(insert),
            "title" => EditMessage::NoteTitleAction(insert),
            "title paste" => EditMessage::NoteTitleAction(text_editor::Action::Edit(
                text_editor::Edit::Paste(Arc::new("9\r\n".repeat(130))),
            )),
            "field" => EditMessage::FieldInput("9".into()),
            _ => EditMessage::TextAction(text_editor::Action::Move(text_editor::Motion::Left)),
        };
        let _ = pdf.update(Message::Edit(edit));
        for msg in remaining {
            let _ = pdf.update(Message::Viewer(msg));
        }
        let v = pdf.viewer().unwrap();
        if input == "cursor only" {
            assert_eq!(v.current, 1);
            continue;
        }
        match input {
            "format" => assert!(
                v.edit
                    .text
                    .as_ref()
                    .unwrap()
                    .runs
                    .iter()
                    .any(|r| r.text == "9" && r.bold)
            ),
            "body" => assert!(v.edit.text.as_ref().unwrap().content.text().contains('9')),
            "title" => assert!(v.edit.text.as_ref().unwrap().title.contains('9')),
            "title paste" => assert_eq!(v.edit.text.as_ref().unwrap().title, "9".repeat(120)),
            _ => assert_eq!(v.edit.field.as_ref().unwrap().value, "9"),
        }
        assert_eq!(v.current, 0, "Find hid {input}");
        let _ = pdf.shortcut(Action::FindNext).unwrap();
        assert_eq!(pdf.viewer().unwrap().current, 1);
    }
}

#[test]
fn sequential_mark_changes_patch_only_their_pages_in_the_redaction_count() {
    use crate::pdf::viewer::editing::AgentEdit;
    use prev_pdf::{
        annotation::{Annotation, Kind},
        geometry::Rect,
    };
    let (_dir, _, mut pdf) = open_pages("count.pdf", 3);
    pdf.markup_bar = true;
    let initial = test_output(pdf.load_notes());
    let _ = pdf.update(initial);
    let mark = |page: usize| {
        EditMessage::Agent(Box::new(AgentEdit::Add {
            page,
            annotation: Annotation::new(
                format!("redact-{page}"),
                Kind::Redact,
                Rect::new(22., 25., 90., 47.),
            ),
        }))
    };
    // Send `edit`, hand back its reply, and collect what that asks for.
    let step = |pdf: &mut PdfWindow, edit| {
        let reply = test_output(pdf.update(Message::Viewer(PdfMessage::Editing(edit))));
        all_outputs(saving_soon(|| pdf.update(reply)))
    };
    for (edit, pages) in [
        (mark(2), vec![2]),
        (mark(0), vec![0, 2]),
        (EditMessage::Undo, vec![2]),
        (EditMessage::Redo, vec![0, 2]),
    ] {
        let refresh = step(&mut pdf, edit);
        assert_eq!(
            pdf.notes_current_at,
            Some(pdf.viewer().unwrap().edits_sent())
        );
        assert_eq!(pdf.redaction_count(), pages.len());
        assert_eq!(
            pdf.notes.iter().map(|(page, _)| *page).collect::<Vec<_>>(),
            pages
        );
        assert!(
            !refresh
                .iter()
                .any(|m| matches!(m, Message::NotesLoaded(..)))
        );
    }
    // A skipped snapshot cannot be guessed from the next changed page.
    pdf.notes_current_at = None;
    let reload = step(&mut pdf, EditMessage::Undo)
        .into_iter()
        .find(|m| matches!(m, Message::NotesLoaded(..)))
        .unwrap();
    let _ = pdf.update(reload);
    assert_eq!(pdf.redaction_count(), 1);
}

thread_local! {
    static TRACE: std::cell::RefCell<Option<Vec<crate::pdf::history::Step>>> = const { std::cell::RefCell::new(None) };
}

pub(in crate::pdf) fn trace_step(step: impl FnOnce() -> crate::pdf::history::Step) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.push(step());
        }
    });
}

#[test]
fn undo_pin_pdf_edit_script() {
    use crate::pdf::history::{PageChange, Step};
    use crate::pdf::viewer::editing::AgentEdit;
    use mupdf::pdf::PdfDocument;
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::worker::{Edit, PageEdit};

    super::save_tests::isolate_stores();
    let bytes = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 700 300 724] /DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 640] /CropBox [10 10 410 630] /Resources << >> >>".to_vec(),
    ]);
    let (_dir, mut pdf) = open_fixture(bytes);
    let path = pdf.path.clone();
    let field = MupdfEngine
        .open(&path)
        .unwrap()
        .fields(0)
        .unwrap()
        .remove(0);
    let id = field.id;
    let mut annotation = Annotation::new(
        new_id(),
        Kind::Note,
        prev_pdf::geometry::Rect::new(20., 30., 45., 55.),
    );
    annotation.contents = "Grade".into();
    let name = annotation.id.clone();
    TRACE.set(Some(Vec::new()));
    for (edit, label) in [
        AgentEdit::Add {
            page: 0,
            annotation: annotation.clone(),
        },
        AgentEdit::Field {
            page: 0,
            field: Box::new(field),
            value: "92".into(),
        },
        AgentEdit::Pages(PageChange::Rotated {
            pages: vec![1],
            quarter_turns: 1,
        }),
        AgentEdit::Remove {
            page: 0,
            annotation,
        },
    ]
    .into_iter()
    .zip(["Add Note", "Form Entry", "Rotate Pages", "Delete Note"])
    {
        let task = pdf.update(Message::Edit(EditMessage::Agent(Box::new(edit))));
        deliver(&mut pdf, all_outputs(task));
        assert_eq!(pdf.undo_state().title(false), format!("Undo {label}"));
    }
    for action in [Action::Undo, Action::Redo, Action::Undo] {
        let task = pdf.shortcut(action).unwrap();
        deliver(&mut pdf, all_outputs(task));
    }
    assert_eq!(pdf.undo_state().title(true), "Redo Delete Note");
    let steps = TRACE.take().unwrap();
    assert!(
        matches!(steps.as_slice(), [
        Step::Annotation(0, add), Step::Annotation(0, fill),
        Step::Pages(PageEdit::Rotate {pages, quarter_turns: 1}),
        Step::Annotation(0, delete), Step::Annotation(0, undo),
        Step::Annotation(0, redo), Step::Annotation(0, again)
    ] if matches!(add.as_ref(), Edit::Add(a, None) if a.id == name && a.contents == "Grade")
        && matches!(fill.as_ref(), Edit::SetField {id: i,value} if *i == id && value == "92")
        && pages == &[1]
        && [delete, redo].iter().all(|e| matches!(e.as_ref(), Edit::RemoveForUndo(i, _) if *i == name))
        && [undo, again].iter().all(|e| matches!(e.as_ref(), Edit::RestoreAfterRemoval(_)))),
        "{steps:?}"
    );
    assert!(
        all_outputs(pdf.save_everything())
            .iter()
            .any(|m| matches!(m, Message::Saved(_, _, Ok(()))))
    );
    drop(pdf);
    let doc = PdfDocument::open(path.to_str().unwrap()).unwrap();
    assert_eq!(doc.page_count().unwrap(), 2);
    let mut dump = Vec::new();
    let mut serial = 0;
    for index in 0..2 {
        let page = doc.find_page(index).unwrap();
        for key in ["MediaBox", "CropBox", "Rotate"] {
            dump.push(format!(
                "{key} {}",
                page.get_dict_inheritable(key)
                    .unwrap()
                    .map(|o| o.to_string())
                    .unwrap_or_default()
            ));
        }
        if let Some(marks) = page.get_dict("Annots").unwrap() {
            for i in 0..marks.len().unwrap() {
                let mut mark = marks
                    .get_array(i as i32)
                    .unwrap()
                    .unwrap()
                    .copy_dict()
                    .unwrap();
                for key in ["M", "CreationDate", "ModDate", "ID"] {
                    mark.dict_delete(key).unwrap();
                }
                if mark.get_dict("NM").unwrap().is_some() {
                    serial += 1;
                    mark.dict_put("NM", doc.new_string(&format!("mark{serial}")).unwrap())
                        .unwrap();
                }
                dump.push(mark.to_string());
            }
        }
    }
    assert_eq!(
        MupdfEngine.open(&path).unwrap().fields(0).unwrap()[0].value,
        "92"
    );
    assert_eq!(
        dump.join("\n"),
        concat!(
            "MediaBox [0 0 612 792]\n",
            "CropBox \n",
            "Rotate \n",
            "<</Type/Annot/Subtype/Widget/FT/Tx/T(name)/Rect[72 700 300 724]/DA(/Helv 12 Tf 0 g)/P 3 0 R/F 4/V(92)/AP<</N 12 0 R>>>>\n",
            "<</Type/Annot/Subtype/Text/Rect[20 748 34 762]/C[.9 .1 .1]/Popup 8 0 R/P 3 0 R/F 4/Contents(Grade)/NM(mark1)/AP<</N 10 0 R>>>>\n",
            "<</Type/Annot/Subtype/Popup/Parent 7 0 R/Rect[32 680 232 780]>>\n",
            "MediaBox [0 0 420 640]\n",
            "CropBox [10 10 410 630]\n",
            "Rotate 90",
        )
    );
}

#[test]
fn undo_names_and_restores_each_mark_including_custom_ink_and_signatures() {
    use crate::pdf::viewer::editing::AgentEdit;
    use prev_pdf::annotation::{Annotation, Kind, LineEnd, Rgb, TextMarkup};
    use prev_pdf::geometry::{Point, Rect};
    super::save_tests::isolate_stores();
    let (_dir, mut pdf) = open_fixture(fixture::navigation_fixture());
    let mut marks = super::highlight_replay_tests::edits::marks(0);
    let r = Rect::new(60., 80., 240., 110.);
    let path = vec![
        Point::new(60., 80.),
        Point::new(120., 110.),
        Point::new(240., 80.),
    ];
    for (id, kind) in [
        ("circle", Kind::Circle),
        ("polygon", Kind::Polygon(path.clone())),
        ("polyline", Kind::PolyLine(path.clone())),
        (
            "arrow",
            Kind::Line {
                start: path[0],
                end: path[1],
                endings: (LineEnd::None, LineEnd::OpenArrow),
            },
        ),
        (
            "squiggly",
            Kind::Markup {
                style: TextMarkup::Squiggly,
                quads: vec![r.into()],
            },
        ),
    ] {
        marks.push(EditMessage::Agent(Box::new(AgentEdit::Add {
            page: 0,
            annotation: Annotation::new(id, kind, r),
        })));
    }
    let mut expected = Vec::new();
    for mut message in marks {
        let EditMessage::Agent(action) = &mut message else {
            unreachable!()
        };
        let (AgentEdit::Add { annotation, .. } | AgentEdit::AddStamp { annotation, .. }) =
            action.as_mut()
        else {
            unreachable!()
        };
        let title = match annotation.id.as_str() {
            "pen" => "Drawing",
            "note" => "Note",
            "grade" => "Text Box",
            "underline" => "Underline",
            "strike" => "Strikethrough",
            "highlight" => "Highlight",
            "squiggly" => "Squiggly",
            "arrow" => "Line",
            "redact" => "Redaction",
            "signature" => {
                annotation.subject = Some("Signature".into());
                "Signature"
            }
            "circle" | "polygon" | "polyline" | "rectangle" => "Shape",
            other => panic!("unexpected {other}"),
        };
        annotation.style.line_width = 3.5;
        annotation.style.color = Some(Rgb::from_rgb8(47, 95, 191));
        expected.push(annotation.id.clone());
        let task = pdf.update(Message::Edit(message));
        deliver(&mut pdf, all_outputs(task));
        assert_eq!(pdf.undo_state().title(false), format!("Undo Add {title}"));
        let task = pdf.shortcut(Action::Undo).unwrap();
        deliver(&mut pdf, all_outputs(task));
        assert_eq!(pdf.undo_state().title(true), format!("Redo Add {title}"));
        let task = pdf.shortcut(Action::Redo).unwrap();
        deliver(&mut pdf, all_outputs(task));
        assert_eq!(pdf.undo_state().title(false), format!("Undo Add {title}"));
    }
    assert!(
        all_outputs(pdf.save_everything())
            .iter()
            .any(|m| matches!(m, Message::Saved(_, _, Ok(()))))
    );
    let marks = MupdfEngine.open(&pdf.path).unwrap().annotations(0).unwrap();
    assert_eq!(
        marks.iter().map(|a| &a.id).collect::<Vec<_>>(),
        expected.iter().collect::<Vec<_>>()
    );
    let ink = marks.iter().find(|a| a.id == "pen").unwrap();
    assert_eq!(ink.style.color.unwrap().channels(), [47, 95, 191]);
    assert_eq!(ink.style.line_width, 3.5);
}

#[test]
fn text_box_shortcuts_stay_in_the_editor_until_commit() {
    use iced::widget::text_editor::{Action as Input, Edit};
    use prev_pdf::geometry::Point;
    let (_dir, mut pdf) = open_test_pdf();
    let _ = pdf.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: false,
    }));
    let draft = |pdf: &PdfWindow| pdf.viewer().unwrap().typing_box().unwrap().1;
    let key = Key::Character("z".into());
    let undo = crate::shortcuts::lookup(&key, Modifiers::LOGO).unwrap();
    let redo = crate::shortcuts::lookup(&key, Modifiers::LOGO | Modifiers::SHIFT).unwrap();
    for c in "Good".chars() {
        let _ = pdf.update(Message::Edit(EditMessage::TextAction(Input::Edit(
            Edit::Insert(c),
        ))));
    }
    assert_eq!(pdf.undo_state().title(false), "Undo Typing");
    let _ = pdf.shortcut(undo).unwrap();
    assert_eq!(draft(&pdf).contents, "");
    assert_eq!(pdf.undo_state().title(true), "Redo Typing");
    let _ = pdf.update(Message::ReadingShortcut(redo));
    assert_eq!(draft(&pdf).contents, "Good");
    let task = pdf.update(Message::Edit(EditMessage::CommitText));
    deliver(&mut pdf, all_outputs(task));
    let mark = pdf.viewer().unwrap().markup[&0].annotations[0].clone();
    assert!(pdf.viewer_mut().unwrap().open_text(0, &mark));
    assert_eq!(pdf.undo_state(), Default::default());
    let task = saving_soon(|| pdf.shortcut(undo).unwrap());
    deliver(&mut pdf, all_outputs(task));
    assert_eq!(draft(&pdf).contents, "Good");
    assert_eq!(pdf.viewer().unwrap().markup[&0].annotations.len(), 1);
    for input in [Input::SelectAll, Input::Edit(Edit::Backspace)] {
        let _ = pdf.update(Message::Edit(EditMessage::TextAction(input)));
    }
    assert!(draft(&pdf).contents.is_empty());
    let _ = pdf.shortcut(undo).unwrap();
    assert_eq!(draft(&pdf).contents, "Good");
    let _ = pdf.shortcut(redo).unwrap();
    assert!(draft(&pdf).contents.is_empty());
    let _ = pdf.shortcut(undo).unwrap();
    let task = pdf.update(Message::Edit(EditMessage::CommitText));
    deliver(&mut pdf, all_outputs(task));
    let task = pdf.shortcut(undo).unwrap();
    deliver(&mut pdf, all_outputs(task));
    assert!(pdf.viewer().unwrap().markup[&0].annotations.is_empty());
    let task = pdf.shortcut(redo).unwrap();
    deliver(&mut pdf, all_outputs(task));
    assert_eq!(
        pdf.viewer().unwrap().markup[&0].annotations[0].contents,
        "Good"
    );
}

#[test]
fn export_onto_the_open_file_keeps_the_dialog_and_its_choices() {
    let (dir, path, mut pdf) = open_pages("Essay.pdf", 2);
    let link = dir.path().join("Same essay.pdf");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let before = std::fs::read(&path).unwrap();
    let _ = pdf.update(Message::PageAction(PageAction::Export));
    let target = |to: &Path| Message::Export(ExportMessage::Target(Ok(Some(to.to_owned()))));
    for choice in [
        ExportMessage::Encrypt(true),
        ExportMessage::Password("pass".into()),
        ExportMessage::Confirm("pass".into()),
    ] {
        let _ = pdf.update(Message::Export(choice));
    }
    for same in [&path, &link] {
        let _ = pdf.update(target(same));
        let dialog = pdf.export_dialog.as_ref().unwrap();
        assert_eq!(dialog.error, Some(crate::fl!("pages-export-same-file")));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    // Retyped while the Save panel was open, the two no longer agree.
    let copy = dir.path().join("Copy.pdf");
    let _ = pdf.update(Message::Export(ExportMessage::Confirm("past".into())));
    let _ = pdf.update(target(&copy));
    assert!(pdf.export_dialog.is_some() && !copy.exists());
    let _ = pdf.update(Message::Export(ExportMessage::Confirm("pass".into())));
    let done = all_outputs(pdf.update(target(&copy)));
    deliver(&mut pdf, done);
    assert!(pdf.export_dialog.is_none() && copy.exists());
}

#[test]
fn the_second_page_and_the_space_beside_a_page_have_a_full_menu() {
    use crate::ask::Destination;
    use crate::pdf::context_macos::{Command, MenuPick};
    use prev_pdf::geometry::Point;
    let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
    let _ = pdf.shortcut(Action::ToggleSplitView);
    let display = {
        let viewer = pdf.viewer().unwrap();
        flatten(iced::futures::executor::block_on(viewer.handle.display(0))).unwrap()
    };
    let text = Arc::new(display.text().unwrap());
    let first = text.lines[0].chars[0].quad.bounds().center();
    let picks = |pdf: &PdfWindow| -> Vec<_> {
        let menu = pdf.context.as_ref().expect("a menu");
        menu.entries.iter().flat_map(|row| row.picks()).collect()
    };
    for viewer in [true, false] {
        let viewer = if viewer {
            pdf.split_viewer.as_deref_mut().unwrap()
        } else {
            pdf.viewer_mut().unwrap()
        };
        let shown = crate::pdf::viewer::SharedDisplay(display.clone());
        let _ = viewer.update(PdfMessage::DisplayReady(0, Some(shown)));
        viewer.texts.insert(0, text.clone());
    }
    let split = pdf.split_viewer.as_deref().unwrap();
    let (x, y) = split.layout.to_document(0, first).unwrap();
    let _ = pdf.split_image_context(x, y, Destination::Panel);
    let word = pdf
        .split_viewer
        .as_deref()
        .unwrap()
        .selected_text()
        .unwrap();
    for command in [Command::LookUp, Command::SearchWeb, Command::Copy] {
        assert!(
            picks(&pdf).contains(&MenuPick::Page(command)),
            "{command:?}"
        );
    }
    let copied = pdf.context_pick(MenuPick::Page(Command::Copy));
    let mut actions = iced_runtime::task::into_stream(copied).unwrap();
    let action = iced::futures::executor::block_on(iced::futures::StreamExt::next(&mut actions));
    assert!(
        format!("{action:?}").contains(word.trim()),
        "{action:?} {word:?}"
    );

    let viewer = pdf.viewer().unwrap();
    let (x, y) = viewer.layout.to_document(0, Point::new(-4., 90.)).unwrap();
    assert!(viewer.layout.hit(x, y).is_none());
    let _ = pdf.context_menu(x, y, Destination::Panel);
    assert_eq!(pdf.context_target().unwrap().0, 0);
}

#[test]
fn linked_scrolling_keeps_pages_level_with_two_side_by_side() {
    use crate::pdf::layout::ViewMode;
    use crate::ui::reading::controls::Pane;
    use prev_store::settings::LinkedScrollMode;
    for scrolled in [true, false] {
        let (_dir, _, mut pdf) = open_pages("linked.pdf", 14);
        let _ = pdf.shortcut(Action::ToggleSplitView);
        pdf.reading.linked.enabled = true;
        pdf.reading.mode = LinkedScrollMode::MatchPagePosition;
        pdf.reading.pane = Pane::First;
        let area = crate::pdf::layout::Area {
            x: 0.,
            y: 0.,
            width: 420.,
            height: 300.,
        };
        let both = |pdf: &mut PdfWindow, message: PdfMessage| {
            let _ = pdf.update(Message::Viewer(message.clone()));
            let _ = pdf.update(Message::SplitViewer(message));
        };
        both(&mut pdf, PdfMessage::ViewChanged(area));
        let _ = pdf.update(Message::Viewer(PdfMessage::SetMode(ViewMode::TwoPages)));
        both(
            &mut pdf,
            PdfMessage::GoTo {
                page: 2,
                point: None,
            },
        );
        let top = |pdf: &PdfWindow, page| {
            let of =
                |v: &crate::pdf::viewer::PdfViewer| v.layout.page_area(page).unwrap().y - v.view.y;
            (
                of(pdf.viewer().unwrap()),
                of(pdf.split_viewer.as_deref().unwrap()),
            )
        };
        let before = (top(&pdf, 2), top(&pdf, 4));
        // From the third page to the fifth, one row on in one view and two
        // pages on in the other.
        let row = before.1.0 - before.0.0;
        let pages = before.1.1 - before.0.1;
        assert!(pages > 1.5 * row);
        let (message, dy) = if scrolled {
            (Message::Viewer as fn(PdfMessage) -> Message, row)
        } else {
            (Message::SplitViewer as fn(PdfMessage) -> Message, pages)
        };
        for _ in 0..4 {
            let _ = pdf.update(message(PdfMessage::ScrollBy {
                dx: 0.,
                dy: dy / 4.,
            }));
        }
        let after = top(&pdf, 4);
        assert!((after.0 - before.0.0).abs() < 1.5, "{after:?} {before:?}");
        assert!((after.1 - before.0.1).abs() < 1.5, "{after:?} {before:?}");
    }
}

#[test]
fn a_page_edit_asks_for_no_scroll_of_its_own() {
    use iced::futures::{StreamExt, executor::block_on};
    let (_dir, _, mut pdf) = open_pages("edited.pdf", 3);
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
        page: 2,
        point: None,
    }));
    // A scroll here would call off a jump or zoom still on its way.
    let turn = pdf.update(Message::PageAction(PageAction::RotateRight));
    let sent = iced_runtime::task::into_stream(turn).unwrap();
    for action in block_on(sent.collect::<Vec<_>>()) {
        match action {
            iced_runtime::Action::Output(message) => drop(pdf.update(message)),
            iced_runtime::Action::Widget(_) => panic!("a scroll"),
            _ => {}
        }
    }
    let (upright, turned) = (Size::new(200., 300.), Size::new(300., 200.));
    assert_eq!(
        pdf.viewer().unwrap().info.page_sizes,
        [upright, upright, turned]
    );
}
