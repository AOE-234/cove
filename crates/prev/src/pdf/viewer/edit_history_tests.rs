use super::*;
use crate::pdf::test_fixtures as fixture;
use editing::{AgentEdit, EditMessage};
use iced::futures::{StreamExt, executor::block_on};
use prev_pdf::annotation::{Annotation, Field, Kind, StampContent};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};
use tempfile::TempDir;

// Collect a real worker acknowledgement without delivering it to the viewer yet.
fn reply(task: Task<PdfMessage>) -> PdfMessage {
    let mut stream = iced_runtime::task::into_stream(task).expect("an edit was sent");
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            return message;
        }
    }
    panic!("missing acknowledgement")
}

fn agent(viewer: &mut PdfViewer, edit: AgentEdit) -> PdfMessage {
    reply(viewer.update(PdfMessage::Editing(EditMessage::Agent(Box::new(edit)))))
}

fn deliver(viewer: &mut PdfViewer, reply: PdfMessage) -> usize {
    let _ = viewer.update(reply);
    viewer
        .take_requests()
        .iter()
        .filter(|r| matches!(r, Request::Changed))
        .count()
}

fn step(viewer: &mut PdfViewer, command: EditMessage) {
    let message = reply(viewer.update(PdfMessage::Editing(command)));
    assert_eq!(deliver(viewer, message), 1);
}

fn saved(viewer: &PdfViewer, dir: &TempDir) -> DocumentHandle {
    let path = dir.path().join("navigation.pdf");
    let dest = path.clone();
    flatten(block_on(viewer.handle.save(Box::new(move |bytes| {
        std::fs::write(dest, bytes).map_err(|err| err.to_string())
    }))))
    .unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::Ready(_)
    ));
    handle
}

fn open_fixture(bytes: Vec<u8>) -> (TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("navigation.pdf");
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("locked fixture")
    };
    (dir, PdfViewer::new(handle, info, RenderPool::new(1)))
}

fn add_stamp(viewer: &mut PdfViewer, x: i32, color: [u8; 4]) -> Annotation {
    let annotation = Annotation::new(
        format!("stamp-{x}"),
        Kind::Stamp,
        Rect::new(x as f32, 20., (x + 100) as f32, 120.),
    );
    let content = StampContent::Image {
        image: Arc::new(Bitmap {
            width: 1,
            height: 1,
            pixels: color.to_vec(),
        }),
        round: false,
        border: None,
    };
    let message = agent(
        viewer,
        AgentEdit::AddStamp {
            page: 0,
            annotation: annotation.clone(),
            content,
        },
    );
    assert_eq!(deliver(viewer, message), 1);
    annotation
}

fn colored_pixels(handle: &DocumentHandle, x: i32, channel: usize) -> usize {
    let display = flatten(block_on(handle.display(0))).unwrap();
    let bitmap = display
        .render(
            1.,
            PixelRect {
                x,
                y: 20,
                width: 100,
                height: 100,
            },
        )
        .unwrap();
    bitmap
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[channel] > 120 && p[(channel + 1) % 3] < 65 && p[(channel + 2) % 3] < 65)
        .count()
}

#[derive(Clone, Copy, Debug)]
enum Structure {
    Rotate,
    Delete,
    Reorder,
}

fn structure(viewer: &mut PdfViewer, op: Structure) -> PdfMessage {
    reply(match op {
        Structure::Rotate => viewer.rotate_pages(1),
        Structure::Delete => viewer.remove_pages(),
        Structure::Reorder => viewer.move_pages(&[0], 2),
    })
}

fn stamps_after_structure(op: Structure, late: bool, two: bool) {
    let (dir, mut viewer) = tests::navigation_pdf();
    let mut stamps = vec![add_stamp(&mut viewer, 20, [0, 180, 0, 255])];
    if two {
        stamps.push(add_stamp(&mut viewer, 180, [0, 0, 180, 255]));
    }
    let regions = [(20, 1), (180, 2)];
    let before: Vec<_> = regions[..stamps.len()]
        .iter()
        .map(|&(x, c)| colored_pixels(&viewer.handle, x, c))
        .collect();
    assert!(before.iter().all(|&pixels| pixels == 10_000));

    let mut removals: Vec<_> = stamps
        .iter()
        .map(|annotation| {
            agent(
                &mut viewer,
                AgentEdit::Remove {
                    page: 0,
                    annotation: annotation.clone(),
                },
            )
        })
        .collect();
    let pages = structure(&mut viewer, op);
    let changed: usize = if late {
        assert_eq!(deliver(&mut viewer, pages), 1);
        removals.reverse();
        removals.into_iter().map(|r| deliver(&mut viewer, r)).sum()
    } else {
        let n = removals.into_iter().map(|r| deliver(&mut viewer, r)).sum();
        assert_eq!(deliver(&mut viewer, pages), 1);
        n
    };
    for _ in 0..=stamps.len() {
        step(&mut viewer, EditMessage::Undo);
    }
    let reopened = saved(&viewer, &dir);
    let after: Vec<_> = regions[..stamps.len()]
        .iter()
        .map(|&(x, c)| colored_pixels(&reopened, x, c))
        .collect();
    assert_eq!(
        after, before,
        "{op:?}, late={late}, reopened colored pixels"
    );
    assert_eq!(changed, stamps.len());
    for _ in 0..=stamps.len() {
        step(&mut viewer, EditMessage::Redo);
    }
    let reopened = saved(&viewer, &dir);
    for page in 0..viewer.page_count() {
        assert!(
            flatten(block_on(reopened.markup(page)))
                .unwrap()
                .annotations
                .is_empty()
        );
    }
}

#[test]
fn stamp_replies_in_order_preserve_the_saved_image() {
    stamps_after_structure(Structure::Rotate, false, false);
}

#[test]
fn late_removal_across_rotation_preserves_the_saved_image() {
    stamps_after_structure(Structure::Rotate, true, false);
}

#[test]
fn undo_before_the_removal_reply_restores_the_picture_on_disk() {
    for rotate_first in [false, true] {
        let (dir, mut viewer) = tests::navigation_pdf();
        let annotation = add_stamp(&mut viewer, 20, [0, 180, 0, 255]);
        assert_eq!(colored_pixels(&viewer.handle, 20, 1), 10_000);
        let removal = agent(
            &mut viewer,
            AgentEdit::Remove {
                page: 0,
                annotation,
            },
        );
        if rotate_first {
            let rotation = structure(&mut viewer, Structure::Rotate);
            assert_eq!(deliver(&mut viewer, rotation), 1);
            step(&mut viewer, EditMessage::Undo);
        }
        step(&mut viewer, EditMessage::Undo);
        let reopened = saved(&viewer, &dir);
        assert_eq!(
            colored_pixels(&reopened, 20, 1),
            10_000,
            "saved picture after Undo before its removal reply, rotate_first={rotate_first}"
        );
        let redo = reply(viewer.update(PdfMessage::Editing(EditMessage::Redo)));
        step(&mut viewer, EditMessage::Undo);
        // Neither the first removal nor the redo acknowledgement has been delivered.
        assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
        assert_eq!(deliver(&mut viewer, redo), 1);
        assert_eq!(deliver(&mut viewer, removal), 1);
    }
}

#[test]
fn two_late_removals_restore_their_own_images() {
    stamps_after_structure(Structure::Rotate, true, true);
}

#[test]
fn late_removal_across_page_deletion_preserves_the_saved_image() {
    stamps_after_structure(Structure::Delete, true, false);
}

#[test]
fn late_removal_across_reordering_preserves_the_saved_image() {
    stamps_after_structure(Structure::Reorder, true, false);
}

fn name_field(handle: &DocumentHandle) -> Field {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|f| f.name == "name")
        .unwrap()
}

#[test]
fn late_field_edit_survives_rotation_undo_and_redo() {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    let field = name_field(&viewer.handle);
    let original = field.value.clone();
    let change = agent(
        &mut viewer,
        AgentEdit::Field {
            page: 0,
            field: Box::new(field),
            value: "Grade A".into(),
        },
    );
    let rotate = structure(&mut viewer, Structure::Rotate);
    assert_eq!(deliver(&mut viewer, rotate), 1);
    let changed = deliver(&mut viewer, change);
    for _ in 0..2 {
        step(&mut viewer, EditMessage::Undo);
    }
    assert_eq!(name_field(&saved(&viewer, &dir)).value, original);
    for _ in 0..2 {
        step(&mut viewer, EditMessage::Redo);
    }
    assert_eq!(name_field(&saved(&viewer, &dir)).value, "Grade A");
    assert_eq!(changed, 1);
}

#[test]
fn an_edit_acknowledgement_belongs_to_its_original_viewer() {
    let (_dir, mut original) = tests::navigation_pdf();
    let stamp = add_stamp(&mut original, 20, [0, 180, 0, 255]);
    let removed = agent(
        &mut original,
        AgentEdit::Remove {
            page: 0,
            annotation: stamp,
        },
    );
    let (_dir, mut replacement) = tests::navigation_pdf();
    assert_eq!(deliver(&mut replacement, removed), 0);
    assert!(replacement.displays.is_empty());
}

fn note(id: &str, contents: &str) -> Annotation {
    let mut annotation = Annotation::new(id, Kind::Note, Rect::new(30., 30., 60., 60.));
    annotation.contents = contents.into();
    annotation
}

fn failed_edit(kind: &str) {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    let first = agent(
        &mut viewer,
        AgentEdit::Add {
            page: 0,
            annotation: note("first", "First grade"),
        },
    );
    assert_eq!(deliver(&mut viewer, first), 1);
    let bad = match kind {
        "add" => AgentEdit::Add {
            page: 99,
            annotation: note("missing", ""),
        },
        "update" => AgentEdit::Change {
            page: 0,
            before: Box::new(note("missing", "")),
            after: Box::new(note("missing", "Updated")),
        },
        "remove" => AgentEdit::Remove {
            page: 0,
            annotation: note("missing", ""),
        },
        _ => {
            let mut field = name_field(&viewer.handle);
            field.id = 999;
            AgentEdit::Field {
                page: 0,
                field: Box::new(field),
                value: "Missing".into(),
            }
        }
    };
    let failure = agent(&mut viewer, bad);
    let last = agent(
        &mut viewer,
        AgentEdit::Add {
            page: 0,
            annotation: note("last", "Last grade"),
        },
    );
    assert_eq!(deliver(&mut viewer, last), 1);
    let _ = viewer.update(failure);
    let requests = viewer.take_requests();
    assert!(requests.iter().any(|r| matches!(r, Request::Notice(_))));
    assert!(!requests.iter().any(|r| matches!(r, Request::Changed)));
    step(&mut viewer, EditMessage::Undo);
    let after_one = flatten(block_on(viewer.handle.markup(0))).unwrap();
    assert_eq!(after_one.annotations.len(), 1);
    assert_eq!(after_one.annotations[0].id, "first");
    let undo = reply(viewer.update(PdfMessage::Editing(EditMessage::Undo)));
    let changed = deliver(&mut viewer, undo);
    let markup = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    assert!(
        markup.annotations.is_empty(),
        "{kind}: an Undo was consumed by a failed edit"
    );
    assert_eq!(changed, 1);
}

#[test]
fn failed_add_leaves_undo_for_the_last_real_change() {
    failed_edit("add");
}

#[test]
fn failed_update_leaves_undo_for_the_last_real_change() {
    failed_edit("update");
}

#[test]
fn failed_remove_leaves_undo_for_the_last_real_change() {
    failed_edit("remove");
}

#[test]
fn failed_field_leaves_undo_for_the_last_real_change() {
    failed_edit("field");
}

#[test]
fn an_applied_edit_signals_changed_when_the_page_cannot_be_read_back() {
    // A Screen annotation without a rectangle can be rendered, but its
    // interaction metadata cannot be read.
    let bytes = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Screen /NM (screen) >>".to_vec(),
    ]);
    let (dir, mut viewer) = open_fixture(bytes);
    assert!(
        flatten(block_on(viewer.handle.markup(0))).is_err(),
        "fixture must fail metadata read"
    );
    let annotation = Annotation::new("image", Kind::Stamp, Rect::new(20., 20., 120., 120.));
    let content = StampContent::Image {
        image: Arc::new(Bitmap {
            width: 1,
            height: 1,
            pixels: vec![0, 180, 0, 255],
        }),
        round: false,
        border: None,
    };
    let added = agent(
        &mut viewer,
        AgentEdit::AddStamp {
            page: 0,
            annotation: annotation.clone(),
            content,
        },
    );
    let changed = deliver(&mut viewer, added);
    assert_eq!(
        colored_pixels(&saved(&viewer, &dir), 20, 1),
        10_000,
        "engine applied the edit"
    );
    assert_eq!(changed, 1, "window learns that the edit succeeded");
    let removed = agent(
        &mut viewer,
        AgentEdit::Remove {
            page: 0,
            annotation,
        },
    );
    assert_eq!(deliver(&mut viewer, removed), 1);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 0);
    step(&mut viewer, EditMessage::Undo);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
}

#[test]
fn cove_05_pkg_b_clear_annotations_replays_one_action_in_popup_order() {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    for (id, kind) in [
        ("first", Kind::Note),
        ("middle", Kind::Square),
        ("last", Kind::Note),
    ] {
        let mut annotation = Annotation::new(id, kind, Rect::new(60., 60., 90., 90.));
        annotation.contents = format!("Contents of {id}");
        let added = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation,
            },
        );
        assert_eq!(deliver(&mut viewer, added), 1);
    }
    let contents = |viewer: &PdfViewer| {
        let path = dir.path().join("check-order.pdf");
        let output = path.clone();
        flatten(block_on(viewer.handle.save(Box::new(move |bytes| {
            std::fs::write(output, bytes).map_err(|err| err.to_string())
        }))))
        .unwrap();
        let raw = mupdf::pdf::PdfDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let page = raw.load_pdf_page(0).unwrap();
        let annots = page.object().get_dict("Annots").unwrap().unwrap();
        (0..annots.len().unwrap())
            .map(|index| {
                let object = annots.get_array(index as i32).unwrap().unwrap();
                let kind = object
                    .get_dict("Subtype")
                    .unwrap()
                    .unwrap()
                    .as_name()
                    .unwrap();
                let name = object
                    .get_dict("NM")
                    .unwrap()
                    .and_then(|v| v.as_string().ok())
                    .unwrap_or_default();
                (object.as_indirect().unwrap(), kind, name)
            })
            .collect::<Vec<_>>()
    };
    let original = contents(&viewer);
    assert_eq!(
        original
            .iter()
            .filter(|(_, kind, _)| kind == b"Popup")
            .count(),
        2
    );
    let targets = ["first", "middle", "last"].map(|id| (0, id.to_owned()));
    let apply = |viewer: &mut PdfViewer, task: Task<PdfMessage>| {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        let mut edits = 0;
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                edits += deliver(viewer, message);
            }
        }
        assert_eq!(edits, 3);
    };
    let remove = viewer.remove_annotations(targets.to_vec());
    apply(&mut viewer, remove);
    let cleared = contents(&viewer);
    assert!(cleared.iter().all(|(_, kind, _)| kind == b"Widget"));
    let undo = viewer.update(PdfMessage::Editing(EditMessage::Undo));
    apply(&mut viewer, undo);
    assert_eq!(contents(&viewer), original);
    let redo = viewer.update(PdfMessage::Editing(EditMessage::Redo));
    apply(&mut viewer, redo);
    assert_eq!(contents(&viewer), cleared);
}

#[cfg(target_os = "macos")]
#[test]
fn cove_05_pkg_b_context_text_uses_the_clicked_page_and_title_round_trips() {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    let point = Point::new(127., 225.);
    let _ = viewer.update(PdfMessage::Editing(EditMessage::SetTool(
        crate::pdf::markup::Tool::Note,
    )));
    assert!(viewer.edit.tool.is_sticky());
    let _ = viewer.update(PdfMessage::Editing(EditMessage::CreateContextText {
        page: 0,
        point,
        note: true,
    }));
    let edit = viewer.edit.text.as_ref().unwrap();
    assert_eq!(edit.page, 0);
    assert_eq!(edit.annotation.rect.center(), point);
    let note_id = edit.annotation.id.clone();
    let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitle(
        "Iron\n filings".into(),
    )));
    let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(
        iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(Arc::new(
            "Add units".into(),
        ))),
    )));
    step(&mut viewer, EditMessage::CommitText);
    assert_eq!(viewer.edit.tool, crate::pdf::markup::Tool::Note);
    let disk = saved(&viewer, &dir);
    let read = |handle: &DocumentHandle, id: &str| {
        flatten(block_on(handle.markup(0)))
            .unwrap()
            .annotations
            .into_iter()
            .find(|note| note.id == id)
            .unwrap()
    };
    let note = read(&disk, &note_id);
    assert_eq!(note.subject.as_deref(), Some("Iron filings"));
    assert_eq!(note.contents, "Add units");
    assert!(note.named);
    drop(disk);

    viewer.open_text(0, &note);
    let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitle(String::new())));
    step(&mut viewer, EditMessage::CommitText);
    let cleared = read(&saved(&viewer, &dir), &note_id);
    assert_eq!(cleared.subject.as_deref(), Some("Note"));
    assert_eq!(cleared.contents, note.contents);
    step(&mut viewer, EditMessage::Undo);
    assert_eq!(read(&saved(&viewer, &dir), &note_id).subject, note.subject);

    let _ = viewer.update(PdfMessage::Editing(EditMessage::CreateContextText {
        page: 0,
        point,
        note: false,
    }));
    let text = viewer.edit.text.as_ref().unwrap();
    assert_eq!(text.annotation.kind, Kind::FreeText);
    assert_eq!(
        (text.annotation.rect.x0, text.annotation.rect.y0),
        (point.x, point.y)
    );
    assert!(text.unwritten_box);
    let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(
        iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(Arc::new(
            "B+".into(),
        ))),
    )));
    step(&mut viewer, EditMessage::CommitText);
    step(&mut viewer, EditMessage::Undo);
    assert_eq!(
        flatten(block_on(viewer.handle.all_annotations())).unwrap()[0]
            .1
            .len(),
        1
    );
}

#[cfg(target_os = "macos")]
#[test]
fn cove_05_pkg_b_paste_uses_the_exact_context_point() {
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let point = Point::new(202., 360.);
    let message = reply(viewer.update(PdfMessage::Editing(EditMessage::PasteOnPage {
        page: 0,
        point,
        clip: Box::new(crate::paste::Clip::Text("14 / 15".into())),
    })));
    assert_eq!(deliver(&mut viewer, message), 1);
    let (page, annotation) = viewer.selected_annotation().unwrap();
    assert_eq!(page, 0);
    assert_eq!(annotation.rect.center(), point);
    assert_eq!(annotation.contents, "14 / 15");
}

/// Wishes 196 and 234. Each sheet carries its own short ink stroke. Follow
/// the sheet by identity, independently of the viewer's page mapping. Check
/// both the worker's current drawing and what a new reader gets from disk.
#[test]
fn property_ink_follows_moved_rotated_cropped_and_removed_sheets_through_history() {
    use crate::pdf::history::PageChange;
    use prev_pdf::engine::Engine;

    #[derive(Clone, Debug)]
    struct Sheet {
        id: String,
        size: Size,
        stroke: [Point; 2],
    }

    fn check(viewer: &PdfViewer, dir: &TempDir, sheets: &[Sheet]) {
        let _saved = saved(viewer, dir);
        let disk = MupdfEngine
            .open(&dir.path().join("navigation.pdf"))
            .unwrap();
        assert_eq!(viewer.page_count(), sheets.len());
        assert_eq!(disk.page_count().unwrap(), sheets.len());
        for (page, sheet) in sheets.iter().enumerate() {
            assert_eq!(viewer.info.page_sizes[page], sheet.size);
            assert_eq!(disk.page_size(page).unwrap(), sheet.size);
            let live = flatten(block_on(viewer.handle.markup(page))).unwrap();
            for marks in [live.annotations, disk.annotations(page).unwrap()] {
                assert_eq!(marks.len(), 1, "page {page}: {sheet:?}");
                assert_eq!(marks[0].id, sheet.id, "page {page}");
                let Kind::Ink(strokes) = &marks[0].kind else {
                    panic!("missing ink on {sheet:?}");
                };
                assert_eq!(strokes.len(), 1);
                assert_eq!(strokes[0].len(), 2);
                for (found, want) in strokes[0].iter().zip(sheet.stroke) {
                    assert!(
                        (found.x - want.x).abs() < 0.01 && (found.y - want.y).abs() < 0.01,
                        "{sheet:?} on page {page}: {found:?} instead of {want:?}"
                    );
                }
            }
        }
    }

    for seed in [0xc07e_0287, 0xc07e_0234, 0xc07e_0196] {
        let mut rng = random::Rng::new(seed);
        let (dir, mut viewer) = tests::navigation_pdf();
        let mut sheets = Vec::new();
        for page in 0..3 {
            let x = 80. + rng.usize(350) as f32;
            let y = 100. + rng.usize(500) as f32;
            let stroke = [Point::new(x, y), Point::new(x + 45., y + 23.)];
            let id = format!("grade-{page}");
            let annotation = Annotation::new(
                id.clone(),
                Kind::Ink(vec![stroke.to_vec()]),
                Rect::new(x - 2., y - 2., x + 47., y + 25.),
            );
            let ack = agent(&mut viewer, AgentEdit::Add { page, annotation });
            assert_eq!(deliver(&mut viewer, ack), 1);
            sheets.push(Sheet {
                id,
                size: Size::new(600., 800.),
                stroke,
            });
        }
        let mut history = vec![sheets.clone()];
        let from = rng.usize(3);
        let to = if from == 0 || (from == 1 && rng.usize(2) == 0) {
            2
        } else {
            0
        };
        let moved = sheets.remove(from);
        sheets.insert(to, moved);
        let ack = reply(viewer.move_pages(&[from], if to == 0 { 0 } else { 3 }));
        assert_eq!(deliver(&mut viewer, ack), 1);
        assert_eq!(viewer.target_pages(), [to]);
        history.push(sheets.clone());

        for _ in 0..1 + rng.usize(3) {
            let ack = reply(viewer.rotate_pages(1));
            assert_eq!(deliver(&mut viewer, ack), 1);
            let sheet = &mut sheets[to];
            for point in &mut sheet.stroke {
                *point = Point::new(sheet.size.height - point.y, point.x);
            }
            sheet.size = Size::new(sheet.size.height, sheet.size.width);
            history.push(sheets.clone());
        }
        let sheet = &mut sheets[to];
        let dx = 5. + rng.usize(30) as f32;
        let dy = 5. + rng.usize(30) as f32;
        let rect = Rect::new(dx, dy, sheet.size.width - 8., sheet.size.height - 17.);
        let ack = reply(viewer.change_pages(PageChange::Cropped {
            pages: vec![to],
            rect,
            before: None,
        }));
        assert_eq!(deliver(&mut viewer, ack), 1);
        for point in &mut sheet.stroke {
            point.x -= dx;
            point.y -= dy;
        }
        sheet.size = Size::new(rect.width(), rect.height());
        history.push(sheets.clone());
        let remove = (to + 1 + rng.usize(2)) % sheets.len();
        viewer.pick_page(remove, Pick::Only);
        let ack = reply(viewer.remove_pages());
        assert_eq!(deliver(&mut viewer, ack), 1);
        sheets.remove(remove);
        history.push(sheets.clone());
        check(&viewer, &dir, &sheets);
        for before in history.iter().rev().skip(1) {
            step(&mut viewer, EditMessage::Undo);
            check(&viewer, &dir, before);
        }
        for after in history.iter().skip(1) {
            step(&mut viewer, EditMessage::Redo);
            check(&viewer, &dir, after);
        }
        assert!(!viewer.edit.history.can_redo());
    }
}
