use super::*;
use image_window::{CloseChoice, Message as I};

const LIMIT: Duration = Duration::from_secs(30);

fn pdf_and_photo() -> (tempfile::TempDir, Driver, window::Id, DocId, impl FnOnce()) {
    let (dir, pdf) = form_in_folder();
    let photo = dir.path().join("Lab bench.png");
    ::image::RgbaImage::new(300, 200).save(&photo).unwrap();
    let (mut d, window) = Driver::new().with_file(&pdf);
    let graded = d.prev.doc(window);
    d.send(Message::External(External::OpenPaths(vec![photo.clone()])));
    assert!(d.run_until(LIMIT, |d| d.prev.open_batches.is_empty()
        && loaded(d, window)));
    d.open_photo_markup(window, None, LIMIT);
    let photo = d.prev.tab_showing(&photo).unwrap();
    assert_eq!(d.tabs(window).len(), 2);
    let select = |doc| Message::Strip(window, tabs::StripMessage::Select(doc));
    d.send(select(graded));
    let release = d.block_pdf_worker(window, LIMIT);
    d.edit(window, note("Grade 90"));
    d.send(select(photo));
    (dir, d, window, photo, release)
}

fn loaded(d: &Driver, window: window::Id) -> bool {
    let images = d.images(window);
    images.is_some_and(|images| images.shown_image().is_some())
}

fn mark(d: &mut Driver, photo: DocId, text: &str) {
    let edit = pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(text))));
    d.send_image(photo, I::Markup(0, edit));
}

fn asks(d: &Driver, photo: DocId) -> bool {
    d.prev.close_prompts.contains_key(&photo)
}

#[test]
fn photo_markup_added_while_a_window_closes_is_asked_about() {
    let (_dir, mut d, window, photo, release) = pdf_and_photo();
    d.send(Message::CloseRequested(window));
    assert!(!asks(&d, photo) && d.prev.closing.len() == 2);
    mark(&mut d, photo, "Late");
    release();
    assert!(d.run_until(LIMIT, |d| asks(d, photo) || !d.closed.is_empty()));
    assert!(d.closed.is_empty() && d.prev.closing.is_empty());
    d.send_image(photo, I::Close(CloseChoice::Cancel));
    assert!(!d.run_until(Duration::from_millis(100), |d| !d.closed.is_empty()));
    assert!(!asks(&d, photo));
    assert!(d.images(window).unwrap().has_unexported_markup());
    d.send(Message::CloseRequested(window));
    assert!(asks(&d, photo));
    d.send_image(photo, I::Close(CloseChoice::Discard));
    assert!(d.run_until(LIMIT, |d| d.closed == [window]));
}

#[test]
fn a_discard_covers_only_the_markup_there_was() {
    for more in [false, true] {
        let (_dir, mut d, window, photo, release) = pdf_and_photo();
        mark(&mut d, photo, "Early");
        assert!(d.run_until(LIMIT, |d| {
            let markup = d.images(window).unwrap().agent_markup();
            markup.is_some_and(|(_, viewer, _)| viewer.unwrap().selected_annotation().is_some())
        }));
        d.send(Message::CloseRequested(window));
        assert!(asks(&d, photo));
        d.send_image(photo, I::Close(CloseChoice::Discard));
        assert!(!asks(&d, photo) && d.closed.is_empty());
        if more {
            mark(&mut d, photo, "Late");
        }
        release();
        assert!(d.run_until(LIMIT, |d| asks(d, photo) || !d.closed.is_empty()));
        assert_eq!((asks(&d, photo), d.closed.is_empty()), (more, more));
    }
}

/// The photo's worker is held, so a mark is still on its way there when Cove
/// looks again: one made before Discard is covered by it, one after is not.
#[test]
fn quick_a_discard_knows_the_marks_a_busy_photo_has_not_taken_in_yet() {
    let mut wrong = Vec::new();
    for (on_its_way, late) in [(false, true), (true, true), (true, false)] {
        let (_dir, mut d, window, photo, release) = pdf_and_photo();
        fn viewer(d: &Driver, window: window::Id) -> &prev::pdf::viewer::PdfViewer {
            d.images(window).unwrap().agent_markup().unwrap().1.unwrap()
        }
        let arrived = |d: &Driver| !viewer(d, window).has_edits_in_flight();
        if !on_its_way {
            mark(&mut d, photo, "Early");
            assert!(d.run_until(LIMIT, arrived));
        }
        let photo_goes_on = prev_test_kit::save::hold_document(&viewer(&d, window).handle, LIMIT);
        if on_its_way {
            mark(&mut d, photo, "Early");
        }
        d.send(Message::CloseRequested(window));
        assert!(asks(&d, photo));
        d.send_image(photo, I::Close(CloseChoice::Discard));
        assert!(!asks(&d, photo) && d.closed.is_empty());
        if late {
            mark(&mut d, photo, "Late");
            release();
        } else {
            photo_goes_on();
            assert!(d.run_until(LIMIT, arrived));
            release();
        }
        assert!(d.run_until(LIMIT, |d| asks(d, photo) || !d.closed.is_empty()));
        if (asks(&d, photo), d.closed.is_empty()) != (late, late) {
            wrong.push((on_its_way, late));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_photo_still_being_exported_asks_about_new_markup() {
    for tabs in [1, 2] {
        let (dir, photo) = png_in_folder(300, 200);
        let mut d = Driver::new();
        let (window, doc) = prev_test_kit::drop_window::own_window(&mut d, &photo);
        if tabs == 2 {
            let other = dir.path().join("Other.md");
            std::fs::write(&other, "Notes").unwrap();
            let from = Some(window);
            let (_, open) = (d.prev).open_file_in(other, Ok(Some(FileKind::Markdown)), from);
            d.add(open);
            d.send(Message::Strip(window, tabs::StripMessage::Select(doc)));
            assert_eq!(d.tabs(window).len(), 2);
        }
        assert!(d.run_until(LIMIT, |d| loaded(d, window)));
        d.open_photo_markup(window, None, LIMIT);
        d.send_image(doc, I::Export);
        d.send_image(doc, I::ExportFormat("png"));
        let copy = Ok(Some(dir.path().join("Copy.png")));
        let held = d.prev.update(Message::Image(doc, I::ExportTarget(copy)));
        let close = d.prev.shortcut(doc, Action::CloseWindow);
        d.add(close);
        assert_eq!(d.prev.save_state(doc), SaveState::Saving, "{tabs}");
        mark(&mut d, doc, "Late");
        d.add(held);
        let gone = |d: &Driver| d.prev.tab(doc).is_none() || !d.closed.is_empty();
        assert!(d.run_until(LIMIT, |d| asks(d, doc) || gone(d)), "{tabs}");
        assert!(asks(&d, doc) && !gone(&d), "{tabs}");
        assert!(d.images(window).unwrap().has_unexported_markup());
    }
}

#[test]
fn a_combine_that_fails_after_its_window_closed_is_shown_elsewhere() {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    let (_dir, path) = png_in_folder(100, 100);
    let (_other, second) = png_in_folder(100, 100);
    for windows in [1, 2] {
        let (mut d, id) = Driver::new().with_file(&path);
        if windows == 2 {
            d.open(&second);
        }
        d.prev.combine_dialog = Some(CombineDialog {
            saving: true,
            window: Some(id),
            ..Default::default()
        });
        d.send(Message::CloseRequested(id));
        assert!(d.run_until(LIMIT, |d| !d.prev.windows.contains_key(&id)));
        let full = Err("The disk is full.".to_owned());
        d.send(Message::Combine(CombineMessage::Saved(
            0,
            "x.pdf".into(),
            full,
        )));
        assert!(!d.run_until(Duration::from_millis(300), |d| d.exited));
        let dialog = d.prev.combine_dialog.as_ref().unwrap();
        assert_eq!(dialog.error.as_deref(), Some("The disk is full."));
        let shown = dialog.window.unwrap();
        assert!(d.prev.windows.contains_key(&shown), "{windows}");
        assert!(!d.prev.quit_in_progress());
    }
}

pub(super) fn markdown(d: &Driver, doc: DocId) -> &markdown::MarkdownWindow {
    match &d.prev.tab(doc).unwrap().content {
        Content::Document(document) => document.markdown.as_deref().unwrap(),
        Content::Start(_) => unreachable!(),
    }
}

pub(in crate::app) fn add_unsaved_note(d: &mut Driver, window: window::Id, path: &Path) -> DocId {
    use iced::widget::text_editor::{Action as Input, Edit};
    std::fs::write(path, "Kept").unwrap();
    let task = d
        .prev
        .open_from(vec![path.to_path_buf()], OpenFrom::Strip(window));
    d.add(task);
    assert!(d.run_until(LIMIT, |d| {
        let doc = d.prev.tab_showing(path);
        doc.is_some_and(|doc| markdown(d, doc).has_content())
    }));
    let doc = d.prev.tab_showing(path).unwrap();
    d.send_markdown(doc, markdown::Message::ToggleEdit);
    d.send_markdown(
        doc,
        markdown::Message::EditAction(Input::Edit(Edit::Insert('!'))),
    );
    assert!(markdown(d, doc).has_unsaved_edits());
    doc
}

pub(in crate::app) fn answer(d: &mut Driver, doc: DocId, choice: markdown::LeaveChoice) {
    assert!(d.prev.close_prompts.contains_key(&doc), "not asked");
    d.send_markdown(doc, markdown::Message::LeaveDecision(choice));
}

#[test]
fn a_note_not_saved_is_asked_about_again_after_the_close_is_cancelled() {
    use markdown::LeaveChoice::{Cancel, DontSave};
    let (dir, pdf) = form_in_folder();
    let (mut d, window) = Driver::new().with_file(&pdf);
    let paths = ["one.md", "two.md"].map(|name| dir.path().join(name));
    let [first, second] = [0, 1].map(|n| add_unsaved_note(&mut d, window, &paths[n]));
    d.send(Message::CloseRequested(window));
    answer(&mut d, first, DontSave);
    answer(&mut d, second, Cancel);
    assert!(d.closed.is_empty());
    for note in [first, second] {
        assert_eq!(d.prev.save_state(note), SaveState::Owed);
    }

    d.send(Message::CloseRequested(window));
    answer(&mut d, first, DontSave);
    answer(&mut d, second, DontSave);
    assert!(d.run_until(LIMIT, |d| d.closed == [window]));
    for path in paths {
        assert_eq!(std::fs::read(path).unwrap(), b"Kept");
    }
}

#[test]
fn quick_close_other_tabs_asks_about_one_tab_at_a_time() {
    use crate::app::WindowPick;
    use markdown::LeaveChoice::{Cancel, DontSave};
    let (dir, pdf) = form_in_folder();
    let (mut d, window) = Driver::new().with_file(&pdf);
    let kept = d.prev.doc(window);
    let notes = ["one.md", "two.md", "three.md"]
        .map(|name| add_unsaved_note(&mut d, window, &dir.path().join(name)));
    let asked = |d: &Driver| -> Vec<_> {
        let asks = |doc: &&DocId| markdown(d, **doc).edit_sheet_id().is_some();
        notes[..]
            .iter()
            .filter(|doc| d.prev.tab(**doc).is_some())
            .filter(asks)
            .copied()
            .collect()
    };
    let close_others = |d: &mut Driver| {
        let menu = tabs::StripMessage::Context(kept, iced::Point::ORIGIN);
        d.send(Message::Strip(window, menu));
        d.send(Message::WindowMenu(
            window,
            Some(WindowPick::CloseOtherTabs),
        ));
    };
    close_others(&mut d);
    assert_eq!(asked(&d), [notes[0]]);
    answer(&mut d, notes[0], DontSave);
    assert_eq!(asked(&d), [notes[1]]);
    assert_eq!(d.prev.doc(window), notes[1], "the question is in front");
    answer(&mut d, notes[1], Cancel);
    assert!(d.run_until(LIMIT, |d| d.prev.tab(notes[0]).is_none()));
    assert!(asked(&d).is_empty(), "Cancel stops the rest");

    close_others(&mut d);
    answer(&mut d, notes[1], DontSave);
    answer(&mut d, notes[2], DontSave);
    assert!(d.run_until(LIMIT, |d| d.tabs(window) == [kept]));
}

#[test]
fn a_note_not_saved_is_asked_about_again_after_a_failed_save_stops_the_close() {
    use markdown::LeaveChoice::DontSave;
    let (dir, pdf) = form_in_folder();
    let (mut d, window) = Driver::timed(600_000).with_file(&pdf);
    d.edit(window, note("Grade 90"));
    let path = dir.path().join("one.md");
    let first = add_unsaved_note(&mut d, window, &path);
    let locked = ReadOnlyFolder::lock_parent(&pdf);
    d.send(Message::CloseRequested(window));
    answer(&mut d, first, DontSave);
    assert!(d.run_until(LIMIT, |d| d.prev.closing.is_empty()));
    drop(locked);
    assert!(d.closed.is_empty());
    assert_eq!(d.prev.save_state(first), SaveState::Owed);
    d.send(Message::CloseRequested(window));
    assert!(d.prev.close_prompts.contains_key(&first));
}

#[test]
fn a_note_leaving_unsaved_stays_unsaved_when_another_close_stops() {
    use markdown::LeaveChoice::{Cancel, DontSave};
    for save_fails in [true, false] {
        let (dir, pdf) = form_in_folder();
        let (mut d, window) = Driver::timed(600_000).with_file(&pdf);
        let graded = d.prev.doc(window);
        d.edit(window, note("Grade 90"));
        let path = dir.path().join("one.md");
        let first = add_unsaved_note(&mut d, window, &path);
        let tabs = &mut d.prev.windows.get_mut(&window).unwrap().tabs;
        let tab = tabs.iter_mut().find(|tab| tab.id == first).unwrap();
        let Content::Document(document) = &mut tab.content else {
            unreachable!()
        };
        document.markdown_outputs = 1;
        let close = d.prev.shortcut(first, Action::CloseWindow);
        d.add(close);
        answer(&mut d, first, DontSave);
        assert!(d.prev.closing.contains_key(&first));

        if save_fails {
            let locked = ReadOnlyFolder::lock_parent(&pdf);
            let close = d.prev.shortcut(graded, Action::CloseWindow);
            d.add(close);
            assert!(d.run_until(LIMIT, |d| d.prev.save_state(graded) == SaveState::Failed));
            drop(locked);
        } else {
            let second = add_unsaved_note(&mut d, window, &dir.path().join("two.md"));
            d.send(Message::CloseRequested(window));
            answer(&mut d, second, Cancel);
        }
        assert!(d.prev.closing.contains_key(&first) && d.closed.is_empty());
        d.send(Message::MarkdownOutputFinished(first));
        assert!(d.run_until(LIMIT, |d| d.prev.tab(first).is_none()));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"Kept",
            "save fails: {save_fails}"
        );
    }
}

#[test]
fn a_combine_refused_once_its_last_file_is_read_says_so_also_while_leaving() {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    use prev::pdf::combine::{EntryKind, probe_entry};
    let (_other, second) = png_in_folder(100, 100);
    for leaving in ["quit", "close", "close the last"] {
        let (dir, path) = png_in_folder(100, 100);
        let (mut d, id) = Driver::new().with_file(&path);
        if leaving == "close" {
            d.open(&second);
        }
        d.prev.combine_dialog = Some(CombineDialog {
            window: Some(id),
            pending_probe_slots: vec![(1, None)],
            pending_save: Some(dir.path().join("All.pdf")),
            ..Default::default()
        });
        if leaving == "quit" {
            d.quit(id);
            assert!(d.prev.quit_in_progress());
        } else {
            d.send(Message::CloseRequested(id));
            assert!(d.run_until(LIMIT, |d| !d.prev.windows.contains_key(&id)));
        }
        let mut locked = probe_entry(path.clone());
        locked.pages = EntryKind::LockedPdf;
        let read = CombineMessage::Probed(0, 1, vec![locked]);
        d.send(Message::Combine(read));
        // waits: proves that Cove stays open while the question is there.
        assert!(!d.run_until(Duration::from_millis(300), |d| d.exited));
        assert!(!d.prev.quit_in_progress(), "{leaving}");
        let dialog = d.prev.combine_dialog.as_ref().unwrap();
        assert!(dialog.error.is_some() && !dialog.is_busy(), "{leaving}");
        let shown = dialog.window.unwrap();
        assert!(d.prev.windows.contains_key(&shown), "{leaving}");
    }
}

#[test]
fn a_file_left_out_of_a_combine_keeps_cove_open_to_say_so() {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    use prev::pdf::combine::CombinedPdf;
    let (_dir, path) = png_in_folder(100, 100);
    let (_other, whole) = form_in_folder();
    for skipped in [vec![], vec!["Locked.pdf".to_owned()]] {
        let (mut d, id) = Driver::new().with_file(&path);
        d.prev.combine_dialog = Some(CombineDialog {
            window: Some(id),
            saving: true,
            ..Default::default()
        });
        d.quit(id);
        assert!(d.prev.quit_in_progress());
        let said = !skipped.is_empty();
        let combined = Ok(CombinedPdf {
            bytes: Vec::new(),
            total_pages: 1,
            skipped_locked: skipped,
        });
        let saved = CombineMessage::Saved(0, whole.clone(), combined);
        d.send(Message::Combine(saved));
        if !said {
            assert!(d.run_until(LIMIT, |d| d.exited));
            continue;
        }
        assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&whole).is_some()));
        assert!(!d.exited && !d.prev.quit_in_progress());
        let doc = d.prev.tab_showing(&whole).unwrap();
        let notice = d.prev.tab(doc).unwrap().notice.clone().unwrap();
        assert!(notice.contains("Locked.pdf"), "{notice}");
    }
}

#[test]
fn files_asked_for_while_leaving_open_when_cove_stays_and_not_when_it_leaves() {
    use crate::app::combine_ui::{CombineDialog, CombineMessage};
    let (dir, path) = png_in_folder(100, 100);
    let notes = ["dropped.md", "being read.md"].map(|name| dir.path().join(name));
    for note in &notes {
        std::fs::write(note, "Rubric").unwrap();
    }
    let open = |path: &PathBuf| Message::External(External::OpenPaths(vec![path.clone()]));
    let shown = |d: &Driver| {
        notes
            .clone()
            .map(|note| d.prev.tab_showing(&note).is_some())
    };
    for stays in [true, false] {
        let (mut d, id) = Driver::new().with_file(&path);
        d.prev.combine_dialog = Some(CombineDialog {
            window: Some(id),
            saving: true,
            ..Default::default()
        });
        let being_read = d.prev.update(open(&notes[1]));
        d.quit(id);
        assert!(d.prev.quit_in_progress());
        d.add(being_read);
        d.send(open(&notes[0]));
        // waits: proves that no file opens while Cove is asked to quit.
        d.run_for(Duration::from_millis(200));
        assert_eq!(shown(&d), [false, false]);
        assert!(!d.exited);
        if stays {
            let full = Err("The disk is full.".to_owned());
            let saved = CombineMessage::Saved(0, "x.pdf".into(), full);
            d.send(Message::Combine(saved));
            assert!(d.run_until(LIMIT, |d| shown(d) == [true, true]));
            assert!(!d.exited && d.prev.open_batches.is_empty());
        } else {
            d.prev.combine_dialog = None;
            d.send(Message::Nothing);
            assert!(d.run_until(LIMIT, |d| d.exited));
            assert_eq!(shown(&d), [false, false]);
        }
    }
}
