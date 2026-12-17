use super::*;
use crate::pdf::test_fixtures as fixture;
use editing::{AgentEdit, EditMessage};
use iced::futures::{StreamExt, executor::block_on};
use prev_pdf::annotation::{Annotation, Field, Kind, StampContent};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};
use tempfile::TempDir;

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
    let msg = agent(
        viewer,
        AgentEdit::AddStamp {
            page: 0,
            annotation: annotation.clone(),
            content,
        },
    );
    assert_eq!(deliver(viewer, msg), 1);
    annotation
}

fn colored_pixels(handle: &DocumentHandle, x: i32, channel: usize) -> usize {
    let bitmap = flatten(block_on(handle.display(0)))
        .unwrap()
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

fn name_field(handle: &DocumentHandle) -> Field {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|f| f.name == "name")
        .unwrap()
}

fn note(id: &str, contents: &str) -> Annotation {
    let mut a = Annotation::new(id, Kind::Note, Rect::new(30., 30., 60., 60.));
    a.contents = contents.into();
    a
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
fn late_removals_across_structure_changes_preserve_the_saved_image() {
    for (op, two) in [
        (Structure::Rotate, false),
        (Structure::Rotate, true),
        (Structure::Delete, false),
        (Structure::Reorder, false),
    ] {
        stamps_after_structure(op, true, two);
    }
}

#[test]
fn out_of_order_undo_field_edit_and_viewer_ownership() {
    // 1. Undo before removal reply restores picture on disk, with or without rotation.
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
        assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
        let redo = reply(viewer.update(PdfMessage::Editing(EditMessage::Redo)));
        step(&mut viewer, EditMessage::Undo);
        assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
        assert_eq!(
            (deliver(&mut viewer, redo), deliver(&mut viewer, removal)),
            (1, 1)
        );
    }

    // 2. Late field edit survives rotation, undo, and redo.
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
    assert_eq!(
        (deliver(&mut viewer, rotate), deliver(&mut viewer, change)),
        (1, 1)
    );
    for _ in 0..2 {
        step(&mut viewer, EditMessage::Undo);
    }
    assert_eq!(name_field(&saved(&viewer, &dir)).value, original);
    for _ in 0..2 {
        step(&mut viewer, EditMessage::Redo);
    }
    assert_eq!(name_field(&saved(&viewer, &dir)).value, "Grade A");

    // 3. Edit acknowledgement belongs only to its original viewer.
    let (_d1, mut orig) = tests::navigation_pdf();
    let stamp = add_stamp(&mut orig, 20, [0, 180, 0, 255]);
    let removed = agent(
        &mut orig,
        AgentEdit::Remove {
            page: 0,
            annotation: stamp,
        },
    );
    let (_d2, mut other) = tests::navigation_pdf();
    assert!(deliver(&mut other, removed) == 0 && other.displays.is_empty());
}

#[test]
fn failed_edits_and_unreadable_metadata_preserve_undo_and_changed_signals() {
    // 1. Failed add/update/remove/field edits show notice without consuming Undo.
    for kind in ["add", "update", "remove", "field"] {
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
                let mut f = name_field(&viewer.handle);
                f.id = 999;
                AgentEdit::Field {
                    page: 0,
                    field: Box::new(f),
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
        let reqs = viewer.take_requests();
        assert!(
            reqs.iter().any(|r| matches!(r, Request::Notice(_)))
                && !reqs.iter().any(|r| matches!(r, Request::Changed))
        );
        step(&mut viewer, EditMessage::Undo);
        let after_one = flatten(block_on(viewer.handle.markup(0))).unwrap();
        assert!(after_one.annotations.len() == 1 && after_one.annotations[0].id == "first");
        let undo = reply(viewer.update(PdfMessage::Editing(EditMessage::Undo)));
        assert_eq!(deliver(&mut viewer, undo), 1);
        assert!(
            flatten(block_on(saved(&viewer, &dir).markup(0)))
                .unwrap()
                .annotations
                .is_empty(),
            "{kind}"
        );
    }

    // 2. Applied edit signals Changed even when page metadata cannot be read back.
    let bytes = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Screen /NM (screen) >>".to_vec(),
    ]);
    let (dir, mut viewer) = open_fixture(bytes);
    assert!(flatten(block_on(viewer.handle.markup(0))).is_err());
    let ann = add_stamp(&mut viewer, 20, [0, 180, 0, 255]);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
    let rem = agent(
        &mut viewer,
        AgentEdit::Remove {
            page: 0,
            annotation: ann,
        },
    );
    assert!(deliver(&mut viewer, rem) == 1 && colored_pixels(&saved(&viewer, &dir), 20, 1) == 0);
    step(&mut viewer, EditMessage::Undo);
    assert_eq!(colored_pixels(&saved(&viewer, &dir), 20, 1), 10_000);
}

#[test]
fn cove_05_pkg_b_clear_context_text_and_paste_order() {
    // 1. Clear annotations replays one action in exact Popup order on undo/redo.
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    for (id, kind) in [
        ("first", Kind::Note),
        ("middle", Kind::Square),
        ("last", Kind::Note),
    ] {
        let mut a = Annotation::new(id, kind, Rect::new(60., 60., 90., 90.));
        a.contents = format!("Contents of {id}");
        let added = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: a,
            },
        );
        assert_eq!(deliver(&mut viewer, added), 1);
    }
    let contents = |viewer: &PdfViewer| {
        let path = dir.path().join("check-order.pdf");
        let output = path.clone();
        flatten(block_on(viewer.handle.save(Box::new(move |b| {
            std::fs::write(output, b).map_err(|e| e.to_string())
        }))))
        .unwrap();
        let raw = mupdf::pdf::PdfDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let annots = raw
            .load_pdf_page(0)
            .unwrap()
            .object()
            .get_dict("Annots")
            .unwrap()
            .unwrap();
        (0..annots.len().unwrap())
            .map(|i| {
                let obj = annots.get_array(i as i32).unwrap().unwrap();
                let kind = obj.get_dict("Subtype").unwrap().unwrap().as_name().unwrap();
                let name = obj
                    .get_dict("NM")
                    .unwrap()
                    .and_then(|v| v.as_string().ok())
                    .unwrap_or_default();
                (obj.as_indirect().unwrap(), kind, name)
            })
            .collect::<Vec<_>>()
    };
    let original = contents(&viewer);
    assert_eq!(original.iter().filter(|(_, k, _)| k == b"Popup").count(), 2);
    let apply = |viewer: &mut PdfViewer, task: Task<PdfMessage>| {
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        let mut edits = 0;
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(msg) = action {
                edits += deliver(viewer, msg);
            }
        }
        assert_eq!(edits, 3);
    };
    let rem = viewer.remove_annotations(
        ["first", "middle", "last"]
            .map(|id| (0, id.to_owned()))
            .to_vec(),
    );
    apply(&mut viewer, rem);
    let cleared = contents(&viewer);
    assert!(cleared.iter().all(|(_, k, _)| k == b"Widget"));
    let undo = viewer.update(PdfMessage::Editing(EditMessage::Undo));
    apply(&mut viewer, undo);
    assert_eq!(contents(&viewer), original);
    let redo = viewer.update(PdfMessage::Editing(EditMessage::Redo));
    apply(&mut viewer, redo);
    assert_eq!(contents(&viewer), cleared);

    // 2. macOS context note/text creation, title round-trip, and exact paste point.
    {
        let (dir, mut viewer) = open_fixture(fixture::form_fixture());
        let pt = Point::new(127., 225.);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::SetTool(
            crate::pdf::markup::Tool::Note,
        )));
        assert!(viewer.edit.tool.is_sticky());
        let _ = viewer.update(PdfMessage::Editing(EditMessage::CreateContextText {
            page: 0,
            point: pt,
            note: true,
        }));
        let edit = viewer.edit.text.as_ref().unwrap();
        assert!(edit.page == 0 && edit.annotation.rect.center() == pt);
        let note_id = edit.annotation.id.clone();
        let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitle(
            "Iron\n filings".into(),
        )));
        let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
                Arc::new("Add units".into()),
            )),
        )));
        step(&mut viewer, EditMessage::CommitText);
        assert_eq!(viewer.edit.tool, crate::pdf::markup::Tool::Note);
        let read = |h: &DocumentHandle| {
            flatten(block_on(h.markup(0)))
                .unwrap()
                .annotations
                .into_iter()
                .find(|n| n.id == note_id)
                .unwrap()
        };
        let saved_note = read(&saved(&viewer, &dir));
        assert!(
            saved_note.subject.as_deref() == Some("Iron filings")
                && saved_note.contents == "Add units"
                && saved_note.named
        );
        viewer.open_text(0, &saved_note);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitle(String::new())));
        step(&mut viewer, EditMessage::CommitText);
        let cleared_note = read(&saved(&viewer, &dir));
        assert!(
            cleared_note.subject.as_deref() == Some("Note")
                && cleared_note.contents == saved_note.contents
        );
        step(&mut viewer, EditMessage::Undo);
        assert_eq!(read(&saved(&viewer, &dir)).subject, saved_note.subject);

        let _ = viewer.update(PdfMessage::Editing(EditMessage::CreateContextText {
            page: 0,
            point: pt,
            note: false,
        }));
        let text = viewer.edit.text.as_ref().unwrap();
        assert!(
            text.annotation.kind == Kind::FreeText
                && (text.annotation.rect.x0, text.annotation.rect.y0) == (pt.x, pt.y)
                && text.unwritten_box
        );
        let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
                Arc::new("B+".into()),
            )),
        )));
        step(&mut viewer, EditMessage::CommitText);
        step(&mut viewer, EditMessage::Undo);
        assert_eq!(
            flatten(block_on(viewer.handle.all_annotations())).unwrap()[0]
                .1
                .len(),
            1
        );

        let (_d2, mut paste_v) = open_fixture(fixture::form_fixture());
        let p = Point::new(202., 360.);
        let msg = reply(
            paste_v.update(PdfMessage::Editing(EditMessage::PasteOnPage {
                page: 0,
                point: p,
                clip: Box::new(crate::paste::Clip::Text("14 / 15".into())),
            })),
        );
        assert_eq!(deliver(&mut paste_v, msg), 1);
        let (page, ann) = paste_v.selected_annotation().unwrap();
        assert!(page == 0 && ann.rect.center() == p && ann.contents == "14 / 15");
    }
}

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
        let _ = saved(viewer, dir);
        let disk = MupdfEngine
            .open(&dir.path().join("navigation.pdf"))
            .unwrap();
        assert!(viewer.page_count() == sheets.len() && disk.page_count().unwrap() == sheets.len());
        for (page, sheet) in sheets.iter().enumerate() {
            assert!(
                viewer.info.page_sizes[page] == sheet.size
                    && disk.page_size(page).unwrap() == sheet.size
            );
            let live = flatten(block_on(viewer.handle.markup(page)))
                .unwrap()
                .annotations;
            for marks in [live, disk.annotations(page).unwrap()] {
                assert!(marks.len() == 1 && marks[0].id == sheet.id, "page {page}");
                let Kind::Ink(strokes) = &marks[0].kind else {
                    panic!("missing ink")
                };
                assert!(strokes.len() == 1 && strokes[0].len() == 2);
                for (found, want) in strokes[0].iter().zip(sheet.stroke) {
                    assert!((found.x - want.x).abs() < 0.01 && (found.y - want.y).abs() < 0.01);
                }
            }
        }
    }

    for seed in [0xc07e_0287, 0xc07e_0234, 0xc07e_0196] {
        let mut rng = random::Rng::new(seed);
        let (dir, mut viewer) = tests::navigation_pdf();
        let mut sheets = Vec::new();
        for page in 0..3 {
            let (x, y) = (80. + rng.usize(350) as f32, 100. + rng.usize(500) as f32);
            let stroke = [Point::new(x, y), Point::new(x + 45., y + 23.)];
            let id = format!("grade-{page}");
            let ann = Annotation::new(
                id.clone(),
                Kind::Ink(vec![stroke.to_vec()]),
                Rect::new(x - 2., y - 2., x + 47., y + 25.),
            );
            let ack = agent(
                &mut viewer,
                AgentEdit::Add {
                    page,
                    annotation: ann,
                },
            );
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
        assert!(deliver(&mut viewer, ack) == 1 && viewer.target_pages() == [to]);
        assert_eq!(viewer.undo_state().title(false), "Undo Move Pages");
        history.push(sheets.clone());

        for _ in 0..1 + rng.usize(3) {
            let ack = reply(viewer.rotate_pages(1));
            assert_eq!(deliver(&mut viewer, ack), 1);
            assert_eq!(viewer.undo_state().title(false), "Undo Rotate Pages");
            let s = &mut sheets[to];
            for pt in &mut s.stroke {
                *pt = Point::new(s.size.height - pt.y, pt.x);
            }
            s.size = Size::new(s.size.height, s.size.width);
            history.push(sheets.clone());
        }
        let s = &mut sheets[to];
        let (dx, dy) = (5. + rng.usize(30) as f32, 5. + rng.usize(30) as f32);
        let rect = Rect::new(dx, dy, s.size.width - 8., s.size.height - 17.);
        let ack = reply(viewer.change_pages(PageChange::Cropped {
            pages: vec![to],
            rect,
            before: None,
        }));
        assert_eq!(deliver(&mut viewer, ack), 1);
        assert_eq!(viewer.undo_state().title(false), "Undo Crop Pages");
        for pt in &mut s.stroke {
            pt.x -= dx;
            pt.y -= dy;
        }
        s.size = Size::new(rect.width(), rect.height());
        history.push(sheets.clone());
        let remove = (to + 1 + rng.usize(2)) % sheets.len();
        viewer.pick_page(remove, Pick::Only);
        let ack = reply(viewer.remove_pages());
        assert_eq!(deliver(&mut viewer, ack), 1);
        assert_eq!(viewer.undo_state().title(false), "Undo Delete Pages");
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
        assert!(viewer.edit.history.labels().redo.is_none());
    }
}
