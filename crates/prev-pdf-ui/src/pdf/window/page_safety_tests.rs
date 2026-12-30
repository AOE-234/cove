//! Reopen PDFs with distinct page widths after drags and overlapping edits.
use super::*;
use crate::drag::{Action as Drag, Dropped};
use crate::pdf::markup::Tool;
use crate::pdf::test_fixtures::{assemble_pdf, stream_object};
use crate::pdf::viewer::editing::{AgentEdit, EditMessage};
use crate::pdf::viewer::{Granularity, TextSelection};
use crate::saving::SaveState;
use iced::futures::{FutureExt, StreamExt, executor::block_on};
use iced::widget::text_editor::{Action as Type, Edit};
use prev_pdf::annotation::{Annotation, Kind, Rgb, TextMarkup};
use prev_pdf::engine::{Bitmap, Engine};
use prev_pdf::geometry::{Point, Rect};

const WIDTHS: [u32; 5] = [200, 210, 220, 230, 240];

fn picture() -> Bitmap {
    Bitmap {
        width: 1,
        height: 1,
        pixels: vec![80, 120, 160, 255],
    }
}

fn open(widths: &[u32]) -> (tempfile::TempDir, PathBuf, PdfWindow) {
    super::save_tests::isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pages.pdf");
    let kids: String = (0..widths.len())
        .map(|at| format!("{} 0 R ", at + 5))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", widths.len()).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object("", b"BT /F1 20 Tf 40 200 Td (Kidney) Tj ET"),
    ];
    objects.extend(widths.iter().map(|width| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 300] /Contents 4 0 R /Resources << /Font << /F1 3 0 R >> >> >>").into_bytes()
    }));
    std::fs::write(&path, assemble_pdf(&objects)).unwrap();
    let (mut window, opening) = PdfWindow::open(path.clone());
    deliver(&mut window, opening);
    (dir, path, window)
}

/// Runs `task` and what it leads to until the document has answered. Timers,
/// such as the pause before an autosave, are not waited for.
fn deliver(window: &mut PdfWindow, task: Task<Message>) {
    deliver_until(window, task, |window| {
        let busy = window
            .viewer()
            .is_none_or(|viewer| viewer.has_edits_in_flight() || viewer.changing_pages());
        !busy && window.saves_running == 0
    });
}

fn deliver_until(
    window: &mut PdfWindow,
    task: Task<Message>,
    settled: impl Fn(&PdfWindow) -> bool,
) {
    let mut tasks: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    let started = std::time::Instant::now();
    loop {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "PDF did not settle: {} pending tasks, {} saves, viewer ready: {}",
            tasks.len(),
            window.saves_running,
            window.viewer().is_some()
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
        if messages.is_empty() {
            if settled(window) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        for message in messages {
            tasks.extend(iced_runtime::task::into_stream(window.update(message)));
        }
    }
}

/// Tells both views what the other did, as the app does after every message.
fn sync(a: &mut PdfWindow, b: &mut PdfWindow) {
    let changes: Vec<_> = [a.take_tab_changes(), b.take_tab_changes()]
        .into_iter()
        .flatten()
        .collect();
    for view in [a, b] {
        let _ = view.sync_tab_changes(&changes);
    }
}

fn shown(window: &PdfWindow) -> Vec<u32> {
    let sizes = &window.viewer().unwrap().info.page_sizes;
    sizes.iter().map(|size| size.width as u32).collect()
}

fn on_disk(path: &Path) -> Vec<u32> {
    let document = MupdfEngine.open(path).unwrap();
    (0..document.page_count().unwrap())
        .map(|page| document.page_size(page).unwrap().width as u32)
        .collect()
}

fn notes_on_disk(path: &Path) -> Vec<String> {
    let notes = MupdfEngine.open(path).unwrap().annotations(0).unwrap();
    notes.into_iter().map(|note| note.contents).collect()
}

fn save(window: &mut PdfWindow) {
    let task = window.save_everything();
    deliver(window, task);
}

fn drop_pages(
    window: &mut PdfWindow,
    bytes: Vec<u8>,
    action: Drag,
    gap: usize,
) -> (Task<Message>, bool) {
    let pages = Dropped::Pages(Arc::new(bytes));
    let gap = DropTarget::PagesGap(gap);
    let (task, _, taken) = window.drop_in_with_target(5., 5., pages, action, true, gap);
    (task, taken)
}

/// Page 4 goes from the Pages list of one view to the front of the other's.
/// The drop and the news that the drag ended come in either order.
#[test]
fn a_page_dragged_between_two_views_of_one_pdf_moves_and_no_other_page_goes() {
    for drop_done_first in [true, false] {
        for action in [Drag::Move, Drag::Copy] {
            let (_dir, path, mut a) = open(&WIDTHS);
            let (mut b, ready) = a.duplicate_tab().unwrap();
            deliver(&mut b, ready);
            let (_other, dragged, _) = open(&[230]);
            a.set_outgoing_pages(vec![3]);
            let (drop, taken) = drop_pages(&mut b, std::fs::read(dragged).unwrap(), action, 0);
            assert!(taken);
            if drop_done_first {
                deliver(&mut b, drop);
                sync(&mut a, &mut b);
                let end = a.drag_ended(Some(action));
                deliver(&mut a, end);
            } else {
                sync(&mut a, &mut b);
                let end = a.drag_ended(Some(action));
                deliver(&mut b, drop);
                sync(&mut a, &mut b);
                deliver(&mut a, end);
            }
            sync(&mut a, &mut b);
            let wanted: &[u32] = match action {
                Drag::Move => &[230, 200, 210, 220, 240],
                _ => &[230, 200, 210, 220, 230, 240],
            };
            save(&mut a);
            assert_eq!(
                (shown(&a), shown(&b), on_disk(&path)),
                (wanted.to_vec(), wanted.to_vec(), wanted.to_vec()),
                "{action:?}, drop done first: {drop_done_first}"
            );
            let undo = b.shortcut(Action::Undo).unwrap();
            deliver(&mut b, undo);
            sync(&mut a, &mut b);
            save(&mut a);
            assert_eq!(
                (shown(&a), on_disk(&path)),
                (WIDTHS.to_vec(), WIDTHS.to_vec())
            );
        }
    }
}

/// The numbers a drag carries stop naming the same pages once another view
/// moves pages, or the file is read again. Nothing may be deleted or moved by
/// them then.
#[test]
fn pages_that_changed_during_a_drag_are_left_alone() {
    for dropped_in_another_pdf in [true, false] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let (mut b, ready) = a.duplicate_tab().unwrap();
        deliver(&mut b, ready);
        a.set_outgoing_pages(vec![3]);
        let removed = b.viewer_mut().unwrap();
        removed.selected_pages = [0].into();
        let removed = removed.remove_pages();
        let removed = b.viewer_task(removed);
        deliver(&mut b, removed);
        sync(&mut a, &mut b);
        if !dropped_in_another_pdf {
            let bytes = std::fs::read(&path).unwrap();
            let (drop, taken) = drop_pages(&mut b, bytes, Drag::Move, 0);
            deliver(&mut b, drop);
            assert!(!taken && b.notice().is_some_and(|n| n.contains("not moved")));
        }
        let end = a.drag_ended(Some(Drag::Move));
        deliver(&mut a, end);
        assert_eq!(
            a.notice().is_some_and(|n| n.contains("copied, not moved")),
            dropped_in_another_pdf
        );
        sync(&mut a, &mut b);
        save(&mut a);
        let kept = WIDTHS[1..].to_vec();
        assert_eq!(
            (shown(&a), shown(&b), on_disk(&path)),
            (kept.clone(), kept.clone(), kept)
        );
    }

    let (_dir, path, mut window) = open(&WIDTHS);
    window.set_outgoing_pages(vec![3]);
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("not locked")
    };
    window.state = State::Opening(handle);
    let ready = window.ready(info);
    deliver(&mut window, ready);
    let end = window.drag_ended(Some(Drag::Move));
    deliver(&mut window, end);
    assert_eq!(shown(&window), WIDTHS);
}

/// The reader looks at page 3, deletes page 1 and adds something at once. It
/// waits, and says so, instead of landing on the page that takes the number.
#[test]
fn nothing_added_during_a_page_change_lands_on_another_page() {
    let text = || Dropped::Text("92/100".into());
    let mark = Annotation::new("agent", Kind::Note, Rect::new(10., 10., 30., 30.));
    type Add = Box<dyn Fn(&mut PdfWindow) -> Task<Message>>;
    let edit = |message: EditMessage| -> Add {
        Box::new(move |w| w.update(Message::Edit(message.clone())))
    };
    let ways: Vec<(&str, Add)> = vec![
        (
            "dropped text",
            Box::new(move |w| w.drop_in(5., 5., text(), Drag::Copy, false).0),
        ),
        (
            "dropped picture",
            Box::new(|w| {
                w.markup_bar = true;
                w.drop_in(5., 5., Dropped::Image(picture()), Drag::Copy, false)
                    .0
            }),
        ),
        (
            "picture file",
            Box::new(|w| {
                let viewer = w.viewer().unwrap();
                let target = drag_ui::ImageDrop::on(viewer, 2, Point::new(20., 20.));
                w.update(Message::DroppedImage(Some(picture()), target))
            }),
        ),
        (
            "pasted text",
            Box::new(|w| {
                let place = w.paste_place().unwrap();
                w.update(Message::PastedText(place, Some("92/100".into())))
            }),
        ),
        (
            "signature",
            edit(EditMessage::PlaceStamp {
                image: Arc::new(picture()),
                subject: "Signature".into(),
                width: None,
            }),
        ),
        (
            "assistant",
            edit(EditMessage::Agent(Box::new(AgentEdit::Add {
                page: 2,
                annotation: mark,
            }))),
        ),
        (
            "highlight",
            edit(EditMessage::SetTool(Tool::Highlight(TextMarkup::Highlight))),
        ),
        ("redact", edit(EditMessage::SetTool(Tool::Redact))),
        (
            "selection pill",
            Box::new(|w| w.update(Message::PillHighlight)),
        ),
    ];
    for (way, add) in ways {
        let (_dir, path, mut window) = open(&WIDTHS);
        let go = window.update(Message::Viewer(PdfMessage::GoTo {
            page: 2,
            point: None,
        }));
        deliver(&mut window, go);
        let viewer = window.viewer_mut().unwrap();
        let display = flatten(block_on(viewer.handle.display(2))).unwrap();
        let words = display.text().unwrap();
        let letters = &words.lines[0].chars;
        let [from, to] = [letters.first(), letters.last()].map(|l| l.unwrap().quad.bounds());
        viewer.texts.insert(2, Arc::new(words.clone()));
        viewer.replace_selection(Some(TextSelection {
            anchor: (2, Point::new(from.x0, from.center().y)),
            focus: (2, Point::new(to.x1, to.center().y)),
            granularity: Granularity::Character,
        }));
        viewer.selected_pages = [0].into();
        let removing = viewer.remove_pages();
        let removing = window.viewer_task(removing);
        let adding = add(&mut window);
        let told = window.notice().map(str::to_owned);
        deliver(&mut window, Task::batch([removing, adding]));
        save(&mut window);
        let saved = MupdfEngine.open(&path).unwrap();
        assert_eq!(on_disk(&path), WIDTHS[1..]);
        for page in 0..4 {
            assert_eq!(saved.annotations(page).unwrap(), [], "{way}, page {page}");
        }
        assert!(
            told.as_ref()
                .is_some_and(|n| n.contains("Wait for the page change")),
            "{way}: {told:?}"
        );
        // Once the change shows, the same words land on the page in view.
        if way == "dropped text" {
            let again = add(&mut window);
            deliver(&mut window, again);
            save(&mut window);
            let saved = MupdfEngine.open(&path).unwrap();
            assert_eq!(saved.annotations(1).unwrap()[0].contents, "92/100");
        }
    }
}

/// Autosave wrote the words of a new note while it was still being typed.
/// Its trash button must take them out of the file again.
#[test]
fn a_new_note_in_the_trash_leaves_the_file_too() {
    let (_dir, path, mut window) = open(&WIDTHS[..2]);
    for message in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: true,
        },
        EditMessage::TextAction(Type::Edit(Edit::Paste(Arc::new("private remark".into())))),
    ] {
        let _ = window.update(Message::Edit(message));
    }
    let pause = window.autosave(window.save_generation);
    deliver(&mut window, pause);
    assert_eq!(notes_on_disk(&path), ["private remark"]);

    let trash = window.update(Message::Edit(EditMessage::Delete));
    deliver(&mut window, trash);
    assert_ne!(
        (window.save_state(), notes_on_disk(&path)),
        (SaveState::Saved, vec!["private remark".into()]),
        "Cove says Saved while the file still holds the note"
    );
    let pause = window.autosave(window.save_generation);
    deliver(&mut window, pause);
    assert_eq!(
        (window.save_state(), notes_on_disk(&path)),
        (SaveState::Saved, vec![])
    );
}

/// Marks "Kidney" on the first page for redaction and saves the mark.
fn mark_the_word(window: &mut PdfWindow) {
    let mark = Annotation::new("redact", Kind::Redact, Rect::new(20., 40., 180., 150.));
    let add = window.update(Message::Edit(EditMessage::Agent(Box::new(
        AgentEdit::Add {
            page: 0,
            annotation: mark,
        },
    ))));
    deliver(window, add);
    save(window);
}

/// The refusal names the other tab, and the file still holds mark and word.
fn assert_not_redacted(window: &PdfWindow, path: &Path) {
    let told = window.notice().unwrap_or_default();
    assert!(told.contains("other tab"), "{told}");
    let saved = MupdfEngine.open(path).unwrap();
    let marks = saved.annotations(0).unwrap();
    assert!(matches!(&marks[..], [mark] if mark.kind == Kind::Redact));
    let words = saved.display(0).unwrap().text().unwrap();
    assert_eq!(words.search("Kidney").len(), 1);
}

/// Another view is still typing, so the redactions are refused. The reader can
/// still undo what came before.
#[test]
fn refused_redactions_keep_undo() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    mark_the_word(&mut a);
    let turn = a.viewer_mut().unwrap().rotate_pages(1);
    let turn = a.viewer_task(turn);
    deliver(&mut a, turn);
    let _ = b.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: true,
    }));
    sync(&mut a, &mut b);
    let refused = a.viewer_mut().unwrap().apply_redactions();
    let refused = a.viewer_task(refused);
    deliver(&mut a, refused);
    assert_not_redacted(&a, &path);
    assert!(a.viewer().unwrap().undo_state().available(false));
}

/// Refused redactions leave the original in the file, so its kept versions
/// stay too: they are the way back to it.
#[test]
fn refused_redactions_keep_the_kept_versions() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    mark_the_word(&mut a);
    sync(&mut a, &mut b);
    let store = prev_store::versions::VersionStore::default_location().unwrap();
    store.keep(&path).unwrap();
    let kept = store.list(&path).len();
    assert!(kept > 0);
    // The other tab is typing, so this one may not change the pages.
    let _ = b.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: true,
    }));
    sync(&mut a, &mut b);
    let refused = a.apply_redactions();
    deliver(&mut a, refused);
    assert_not_redacted(&a, &path);
    assert_eq!(store.list(&path).len(), kept);
}

#[test]
fn turning_away_during_a_drag_keeps_the_last_point_on_the_original_page() {
    let (_dir, path, mut a) = open(&WIDTHS[..2]);
    let v = a.viewer_mut().unwrap();
    let _ = v.update(PdfMessage::SetMode(ViewMode::SinglePage));
    v.edit.tool = Tool::Draw;
    let (x, y) = v.layout.to_document(0, Point::new(65., 75.)).unwrap();
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    let (x, y) = v.layout.to_document(0, Point::new(95., 85.)).unwrap();
    let _ = v.update(PdfMessage::Drag { x, y });
    let _ = v.update(PdfMessage::NextPage);
    assert_eq!(v.current, 1);
    let _ = v.update(PdfMessage::Drag { x, y });
    let release = v.update(PdfMessage::Release { x, y });
    let task = a.viewer_task(release);
    deliver(&mut a, task);
    save(&mut a);
    let doc = MupdfEngine.open(&path).unwrap();
    assert!(doc.annotations(1).unwrap().is_empty());
    let marks = doc.annotations(0).unwrap();
    let Kind::Ink(strokes) = &marks[0].kind else {
        panic!("missing ink")
    };
    let end = strokes[0].last().unwrap();
    assert!(
        (end.x - 95.).abs() < 0.1 && (end.y - 85.).abs() < 0.1,
        "{end:?}"
    );
}

#[test]
fn only_a_real_redaction_removes_kept_versions() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    let store = prev_store::versions::VersionStore::default_location().unwrap();
    store.keep(&path).unwrap();
    let empty = a.apply_redactions();
    deliver(&mut a, empty);
    assert_eq!(store.list(&path).len(), 1);
    let mark = Annotation::new("redact", Kind::Redact, Rect::new(20., 40., 180., 150.));
    let add = a.update(Message::Edit(EditMessage::Agent(Box::new(
        AgentEdit::Add {
            page: 0,
            annotation: mark,
        },
    ))));
    deliver(&mut a, add);
    let apply = a.apply_redactions();
    deliver(&mut a, apply);
    assert!(store.list(&path).is_empty());
    let doc = MupdfEngine.open(&path).unwrap();
    assert!(doc.annotations(0).unwrap().is_empty());
    assert!(
        doc.display(0)
            .unwrap()
            .text()
            .unwrap()
            .search("Kidney")
            .is_empty()
    );
}

#[test]
fn another_tabs_page_move_keeps_a_draft_started_before_sync() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    let moved = a.viewer_mut().unwrap().move_pages(&[3], 0);
    let moved = a.viewer_task(moved);
    let _ = b.update(Message::Edit(EditMessage::CreateContextText {
        page: 3,
        point: Point::new(60., 60.),
        note: true,
    }));
    let _ = b.update(Message::Edit(EditMessage::TextAction(Type::Edit(
        Edit::Paste(Arc::new("92/100".into())),
    ))));
    deliver(&mut a, moved);
    sync(&mut a, &mut b);
    assert!(b.editing_note());
    save(&mut b);
    assert_eq!(notes_on_disk(&path), ["92/100"]);
    assert!(
        MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(3)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn split_menu_waits_for_a_page_change_in_the_main_view() {
    let (_dir, _, mut a) = open(&WIDTHS);
    let _ = a.toggle_split_view();
    let guard = context_menu::Guard::of(a.split_viewer.as_ref().unwrap(), true);
    assert!(a.menu_holds(Some(&guard)));
    let moved = a.viewer_mut().unwrap().move_pages(&[3], 0);
    assert!(!a.menu_holds(Some(&guard)));
    let moved = a.viewer_task(moved);
    deliver(&mut a, moved);
    assert!(!a.menu_holds(Some(&guard)));
}

mod arrivals;
mod arriving;
mod bookmark_lists;
mod chosen;
mod edits;
mod first_time;
mod guards;
mod titles;

#[test]
fn blocked_crop_preserves_the_local_draft_and_box() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let _ = a.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: true,
    }));
    let _ = a.update(Message::Edit(EditMessage::TextAction(Type::Edit(
        Edit::Paste(Arc::new("A grade".into())),
    ))));
    let viewer = a.viewer_mut().unwrap();
    let area = Some((0, Rect::new(10., 10., 110., 150.)));
    viewer.edit.area = area;
    let _ = viewer.crop_to_area();
    assert_eq!(viewer.edit.area, area);
    assert!(!viewer.page_change_pending());
    assert!(a.editing_note());
    save(&mut a);
    assert_eq!(notes_on_disk(&path), ["A grade"]);
}

#[test]
fn stale_insert_clears_the_gap_and_a_later_insert_does_not_dismiss_a_failure() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let map = a.viewer().unwrap().page_map();
    let stale = a.queue_pending_insert(map.wrapping_add(1), Some(1));
    let _ = a.insert_read(stale, Ok(Vec::new()));
    assert!(a.pending_inserts.is_empty() && a.notice().is_some());
    let bad = a.queue_pending_insert(map, Some(1));
    let _ = a.insert_read(bad, Err("Missing page".into()));
    let next = a.queue_pending_insert(map, Some(1));
    let task = a.insert_read(next, Ok(vec![std::fs::read(path).unwrap()]));
    deliver(&mut a, task);
    assert_eq!(a.viewer().unwrap().page_count(), WIDTHS.len() * 2);
    assert_eq!(a.save_state(), SaveState::Failed);
}

#[test]
fn undo_inside_a_note_leaves_the_first_words_on_disk() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let _ = a.update(Message::Edit(EditMessage::CreateContextText {
        page: 0,
        point: Point::new(60., 60.),
        note: true,
    }));
    for text in ["Grade", " draft"] {
        let _ = a.update(Message::Edit(EditMessage::TextAction(Type::Edit(
            Edit::Paste(Arc::new(text.into())),
        ))));
    }
    let _ = a.update(Message::Edit(EditMessage::Undo));
    save(&mut a);
    assert_eq!(notes_on_disk(&path), ["Grade"]);
}

#[test]
fn a_second_tab_of_the_same_file_shows_its_note_folders() {
    let (_dir, _, mut a) = open(&WIDTHS);
    a.sidebar = Some(Sidebar::Notes);
    a.note_folders.push(prev_store::note_folders::NoteFolder {
        id: 1,
        name: "Late work".into(),
        collapsed: false,
        notes: vec![],
    });
    let (b, _) = a.duplicate_tab().unwrap();
    assert_eq!(b.sidebar, Some(Sidebar::Notes));
    assert_eq!(b.note_folders.len(), 1);
}

#[test]
fn words_typed_on_a_page_that_another_tab_deletes_do_not_go_unsaid() {
    for typed in [false, true] {
        let (_dir, _path, mut a) = open(&WIDTHS);
        let (mut b, ready) = a.duplicate_tab().unwrap();
        deliver(&mut b, ready);
        a.viewer_mut().unwrap().selected_pages = [3].into();
        let removed = a.viewer_mut().unwrap().remove_pages();
        let removed = a.viewer_task(removed);
        let _ = b.update(Message::Edit(EditMessage::CreateContextText {
            page: 3,
            point: Point::new(60., 60.),
            note: true,
        }));
        if typed {
            let _ = b.update(Message::Edit(EditMessage::TextAction(Type::Edit(
                Edit::Paste(Arc::new("92/100".into())),
            ))));
        }
        deliver(&mut a, removed);
        sync(&mut a, &mut b);
        assert!(!b.editing_note());
        assert_eq!(b.notice().is_some(), typed);
    }
}

#[test]
fn text_marked_over_several_lines_or_pages_is_one_step_of_undo() {
    for redacts in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let viewer = a.viewer_mut().unwrap();
        for page in [0, 1] {
            let display = flatten(block_on(viewer.handle.display(page))).unwrap();
            viewer.texts.insert(page, display.shared_text().unwrap());
        }
        viewer.replace_selection(Some(TextSelection {
            anchor: (0, Point::new(30., 90.)),
            focus: (1, Point::new(150., 105.)),
            granularity: Granularity::Line,
        }));
        let marking = if redacts {
            viewer.redact_selection()
        } else {
            viewer.highlight_selection(TextMarkup::Highlight)
        };
        let marking = a.viewer_task(marking);
        deliver(&mut a, marking);
        let marks = |a: &mut PdfWindow| {
            save(a);
            let saved = MupdfEngine.open(&path).unwrap();
            [0, 1].map(|page| saved.annotations(page).unwrap().len())
        };
        assert_eq!(marks(&mut a), [1, 1]);
        let undo = a.update(Message::Edit(EditMessage::Undo));
        deliver(&mut a, undo);
        assert_eq!(marks(&mut a), [0, 0]);
    }
}
