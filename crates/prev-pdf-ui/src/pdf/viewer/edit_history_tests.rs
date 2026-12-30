use super::*;
use crate::pdf::test_fixtures as fixture;
use editing::{AgentEdit, EditMessage};
use iced::futures::{StreamExt, executor::block_on};
use iced::widget::text_editor::{Action, Edit};
use prev_pdf::annotation::{Annotation, Field, Kind, StampContent};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};
use tempfile::TempDir;

mod stale_pages;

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

fn pasted(words: &str) -> Action {
    Action::Edit(Edit::Paste(Arc::new(words.into())))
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
        let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitleAction(pasted(
            "Iron\n filings",
        ))));
        let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(pasted(
            "Add units",
        ))));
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
        for action in [Action::SelectAll, Action::Edit(Edit::Backspace)] {
            let _ = viewer.update(PdfMessage::Editing(EditMessage::NoteTitleAction(action)));
        }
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
                && text.fresh
        );
        let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(pasted("B+"))));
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

#[test]
fn narrowed_text_box_keeps_its_width_after_typing_and_reopening() {
    let (dir, mut viewer) = super::tests::navigation_pdf();
    let mut mark = Annotation::new(
        "feedback",
        Kind::FreeText,
        Rect::new(470., 760., 580., 790.),
    );
    mark.style.color = None;
    let added = agent(
        &mut viewer,
        AgentEdit::Add {
            page: 0,
            annotation: mark.clone(),
        },
    );
    deliver(&mut viewer, added);
    viewer.open_text(0, &mark);
    let words = "Check the last line of the calculation and include the units.";
    let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(Action::Edit(
        Edit::Paste(Arc::new(words.into())),
    ))));
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    let saved = &page.annotations[0];
    assert_eq!(saved.contents, words);
    assert_eq!(saved.rect.width(), 110.);
    assert!(saved.rect.height() >= 4. * 14. && saved.rect.y1 <= 800.);
}

#[test]
fn each_typing_handle_resizes_and_one_undo_restores_the_typed_box() {
    use crate::pdf::markup::{handle_point, handle_positions};
    for (hx, hy) in handle_positions() {
        let (_dir, mut viewer) = super::tests::navigation_pdf();
        let mut mark = Annotation::new(
            "feedback",
            Kind::FreeText,
            Rect::new(140., 100., 310., 180.),
        );
        mark.style.color = None;
        let added = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: mark.clone(),
            },
        );
        deliver(&mut viewer, added);
        viewer.open_text(0, &mark);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::TextAction(Action::Edit(
            Edit::Paste(Arc::new("Keep the units".into())),
        ))));
        let p = handle_point(viewer.typing_frame(&viewer.typing_box().unwrap().1), hx, hy);
        let (x, y) = viewer.layout.to_document(0, p).unwrap();
        let _ = viewer.update(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        });
        let end = Point::new(p.x + 20. * hx as f32, p.y + 20. * hy as f32);
        let (x, y) = viewer.layout.to_document(0, end).unwrap();
        let _ = viewer.update(PdfMessage::Drag { x, y });
        let (_, draft) = viewer.preview().unwrap();
        let at = handle_point(viewer.typing_frame(&draft), hx, hy);
        assert!((at.x - end.x).abs() < 0.01 && (at.y - end.y).abs() < 0.01);
        let _ = viewer.update(PdfMessage::Release { x, y });
        step(&mut viewer, EditMessage::CommitText);
        step(&mut viewer, EditMessage::Undo);
        let page = flatten(block_on(viewer.handle.markup(0))).unwrap();
        assert_eq!(page.annotations[0].rect, mark.rect);
        assert_eq!(page.annotations[0].contents, "Keep the units");
    }
}

#[test]
fn one_box_write_preserves_each_gesture_and_rejects_all_steps_on_failure() {
    use editing::StyleChange;
    use prev_pdf::annotation::Font;
    for missing in [false, true] {
        let (_dir, mut viewer) = super::tests::navigation_pdf();
        if missing {
            viewer.open_text(
                0,
                &Annotation::new("missing", Kind::FreeText, Rect::new(10., 10., 210., 38.)),
            );
        } else {
            let _ = viewer.update(PdfMessage::Editing(EditMessage::CreateContextText {
                page: 0,
                point: Point::new(10., 10.),
                note: false,
            }));
        }
        for action in [
            EditMessage::TextAction(Action::Edit(Edit::Paste(Arc::new(
                "Explain your work.".into(),
            )))),
            EditMessage::BoxStyle(StyleChange::Font(Font::Times)),
            EditMessage::BoxStyle(StyleChange::FontSize(18.)),
            EditMessage::ToggleWrap,
        ] {
            let _ = viewer.update(PdfMessage::Editing(action));
        }
        let msg = reply(viewer.update(PdfMessage::Editing(EditMessage::CommitText)));
        assert_eq!(deliver(&mut viewer, msg), usize::from(!missing));
        if missing {
            assert!(!viewer.undo_state().available(false));
            continue;
        }
        let check = |viewer: &PdfViewer, font, size, wrap| {
            let page = flatten(block_on(viewer.handle.markup(0))).unwrap();
            let mark = &page.annotations[0];
            assert_eq!(mark.contents, "Explain your work.");
            assert_eq!(
                (mark.style.font, mark.style.font_size, mark.style.wrap_width),
                (font, size, wrap)
            );
        };
        check(&viewer, Font::Times, 18., Some(200.));
        for (font, size) in [
            (Font::Times, 18.),
            (Font::Times, 14.),
            (Font::Helvetica, 14.),
        ] {
            step(&mut viewer, EditMessage::Undo);
            check(&viewer, font, size, None);
        }
        step(&mut viewer, EditMessage::Undo);
        assert!(
            flatten(block_on(viewer.handle.markup(0)))
                .unwrap()
                .annotations
                .is_empty()
        );
        for _ in 0..4 {
            step(&mut viewer, EditMessage::Redo);
        }
        check(&viewer, Font::Times, 18., Some(200.));
    }
}

fn paste(words: &str) -> EditMessage {
    EditMessage::TextAction(Action::Edit(Edit::Paste(Arc::new(words.into()))))
}

#[test]
fn bold_is_only_for_the_selected_lines_of_text_pasted_from_elsewhere() {
    use iced::widget::text_editor::Motion;
    let (dir, mut viewer) = super::tests::navigation_pdf();
    for edit in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: false,
        },
        paste("First\r\nSecond\r\nThird"),
        EditMessage::TextAction(Action::Move(Motion::DocumentStart)),
        EditMessage::TextAction(Action::Select(Motion::Down)),
        EditMessage::TextAction(Action::Select(Motion::End)),
        EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
    ] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    let bold: String = (viewer.typing_box().unwrap().1.runs.iter())
        .filter(|run| run.bold)
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(bold, "First\nSecond");
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    assert_eq!(page.annotations[0].contents, "First\nSecond\nThird");
}

#[test]
fn bold_words_typed_while_a_handle_is_held_are_saved() {
    use iced::widget::text_editor::Motion;
    let (dir, mut viewer) = super::tests::navigation_pdf();
    for edit in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: false,
        },
        paste("Keep the units"),
        EditMessage::TextAction(Action::SelectAll),
        EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
    ] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    let typed = viewer.typing_box().unwrap().1;
    let grip = crate::pdf::markup::handle_point(viewer.typing_frame(&typed), 1, 0);
    let (x, y) = viewer.layout.to_document(0, grip).unwrap();
    let _ = viewer.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    for edit in [
        EditMessage::TextAction(Action::Move(Motion::DocumentEnd)),
        paste(" and show every step"),
    ] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    let x = x - 20.;
    let _ = viewer.update(PdfMessage::Drag { x, y });
    let _ = viewer.update(PdfMessage::Release { x, y });
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    let mark = &page.annotations[0];
    let styled: String = mark.runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(mark.contents, "Keep the units and show every step");
    assert_eq!(styled, mark.contents);
    assert!(mark.rect.width() < typed.rect.width());
}

#[test]
fn restyling_a_box_hides_its_old_words_after_another_box_was_deleted() {
    use editing::StyleChange;
    let (_dir, mut viewer) = super::tests::navigation_pdf();
    for (id, y) in [("first", 20.), ("second", 120.)] {
        let mut mark = Annotation::new(id, Kind::FreeText, Rect::new(20., y, 220., y + 28.));
        mark.contents = "Keep the units".into();
        let edit = AgentEdit::Add {
            page: 0,
            annotation: mark,
        };
        let added = agent(&mut viewer, edit);
        deliver(&mut viewer, added);
    }
    for id in ["first", "second"] {
        let mark = viewer.annotation(0, id).unwrap().clone();
        viewer.open_text(0, &mark);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::BoxStyle(
            StyleChange::FontSize(10.),
        )));
        assert_eq!(viewer.edit.lift.as_ref().unwrap().id, id);
        if id == "first" {
            step(&mut viewer, EditMessage::Delete);
        }
    }
}

/// Letter shortcuts and Escape wait while a note's colors show, so those
/// must go with the note.
#[test]
fn deleting_a_note_closes_its_colors() {
    let (_dir, mut viewer) = super::tests::navigation_pdf();
    let mut note = Annotation::new("note", Kind::Note, Rect::new(20., 20., 44., 44.));
    note.contents = "Keep the units".into();
    let added = agent(
        &mut viewer,
        AgentEdit::Add {
            page: 0,
            annotation: note.clone(),
        },
    );
    deliver(&mut viewer, added);
    viewer.open_text(0, &note);
    let _ = viewer.update(PdfMessage::Editing(EditMessage::ToggleNoteColors));
    assert!(viewer.edit.open.colors_open);
    step(&mut viewer, EditMessage::Delete);
    assert!(!viewer.edit.open.colors_open);
}

#[test]
fn an_entry_over_its_limit_can_be_shortened_one_letter_at_a_time() {
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let mut field = flatten(block_on(viewer.handle.markup(0)))
        .unwrap()
        .fields
        .remove(0);
    field.kind = prev_pdf::annotation::FieldKind::Text {
        multiline: false,
        password: false,
    };
    field.value = "10000".into();
    field.max_len = Some(3);
    viewer.focus_field(0, field);
    for (typed, kept) in [
        ("1000", "1000"),
        ("10009", "1000"),
        ("100", "100"),
        ("1009", "100"),
    ] {
        let _ = viewer.update(PdfMessage::Editing(EditMessage::FieldInput(typed.into())));
        assert_eq!(viewer.edit.field.as_ref().unwrap().value, kept);
    }
}

#[test]
fn typing_in_a_filled_comment_adds_at_the_end_and_keeps_its_old_line_breaks() {
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let mut field = flatten(block_on(viewer.handle.markup(0)))
        .unwrap()
        .fields
        .remove(0);
    field.kind = prev_pdf::annotation::FieldKind::Text {
        multiline: true,
        password: false,
    };
    field.value = "First\rSecond\r\nThird".into();
    viewer.focus_field(0, field);
    let EditMessage::TextAction(typing) = paste(".") else {
        unreachable!()
    };
    let _ = viewer.update(PdfMessage::Editing(EditMessage::FieldAction(typing)));
    let value = &viewer.edit.field.as_ref().unwrap().value;
    assert_eq!(value.lines().count(), 3, "{value:?}");
    assert!(value.ends_with("Third."));
}

/// Two round buttons of one question, and one name written in two places.
fn shared_answers() -> (TempDir, PdfViewer, Vec<Field>) {
    let widget = |body: &str| {
        format!("<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 {body} >>").into_bytes()
    };
    let button = |on: &str, x: i32| {
        widget(&format!(
            "/Parent 4 0 R /Rect [{x} 700 {} 718] /AS /Off /AP << /N << /{on} 10 0 R /Off 10 0 R >> >>",
            x + 18
        ))
    };
    let (dir, mut viewer) = open_fixture(fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R 7 0 R] /DA (/Helv 12 Tf 0 g) >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [5 0 R 6 0 R 8 0 R 9 0 R] >>".to_vec(),
        b"<< /FT /Btn /T (step) /Ff 49152 /V /Off /Kids [5 0 R 6 0 R] >>".to_vec(),
        button("Revise", 72),
        button("Complete", 172),
        b"<< /FT /Tx /T (name) /Kids [8 0 R 9 0 R] >>".to_vec(),
        widget("/Parent 7 0 R /Rect [72 600 272 620]"),
        widget("/Parent 7 0 R /Rect [72 500 272 520]"),
        fixture::stream_object("/Type /XObject /Subtype /Form /BBox [0 0 18 18]", b""),
    ]));
    let markup = flatten(block_on(viewer.handle.markup(0))).unwrap();
    let fields = markup.fields.clone();
    viewer.markup.insert(0, markup.into());
    (dir, viewer, fields)
}

fn answer(viewer: &PdfViewer, field: usize) -> String {
    let page = flatten(block_on(viewer.handle.markup(0))).unwrap();
    page.fields[field].value.clone()
}

#[test]
fn a_checked_box_can_be_undone_without_leaving_the_field_first() {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    let checkbox = |handle: &DocumentHandle| {
        flatten(block_on(handle.markup(0)))
            .unwrap()
            .fields
            .into_iter()
            .find(|field| field.name == "agree")
            .unwrap()
    };
    viewer.focus_field(0, checkbox(&viewer.handle));
    step(&mut viewer, EditMessage::ToggleField);
    assert!(checkbox(&viewer.handle).is_on());
    step(&mut viewer, EditMessage::Undo);
    assert!(!checkbox(&saved(&viewer, &dir)).is_on());
}

#[test]
fn a_box_whose_change_failed_goes_back_to_what_the_page_has() {
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let agrees = |viewer: &PdfViewer| {
        let page = flatten(block_on(viewer.handle.markup(0))).unwrap();
        page.fields
            .into_iter()
            .find(|field| field.name == "agree")
            .unwrap()
    };
    let tick = |viewer: &mut PdfViewer| {
        let update = PdfMessage::Editing(EditMessage::ToggleField);
        let PdfMessage::Edited(sent, _) = reply(viewer.update(update)) else {
            panic!("no answer")
        };
        sent
    };
    let shown = |viewer: &PdfViewer| viewer.edit.field.as_ref().unwrap().field.is_on();
    let fail = |sent| PdfMessage::Edited(sent, Err("rejected".into()));
    let markup = flatten(block_on(viewer.handle.markup(0))).unwrap();
    viewer.markup.insert(0, markup.into());
    let field = agrees(&viewer);
    viewer.focus_field(0, field);

    let first = tick(&mut viewer);
    assert!(shown(&viewer));
    let _ = viewer.update(fail(first));
    assert!(!shown(&viewer));
    let first = tick(&mut viewer);
    assert!(shown(&viewer) && agrees(&viewer).is_on());

    // A later change on its way beats the page.
    let _ = tick(&mut viewer);
    let _ = tick(&mut viewer);
    let _ = viewer.update(fail(first));
    assert!(shown(&viewer) && agrees(&viewer).is_on());
}

#[test]
fn a_quick_change_of_mind_keeps_the_last_round_button_and_undoes_one_at_a_time() {
    let (_dir, mut viewer, buttons) = shared_answers();
    // The page still shows its old answer while each press is on its way.
    for pressed in [0, 1, 0] {
        viewer.focus_field(0, buttons[pressed].clone());
        let _ = viewer.update(PdfMessage::Editing(EditMessage::ToggleField));
    }
    assert_eq!(answer(&viewer, 0), "Revise");
    for before in ["Complete", "Revise", "Off"] {
        let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
        assert_eq!(answer(&viewer, 0), before);
    }
}

#[test]
fn tab_to_another_copy_of_an_entry_shows_what_was_just_typed() {
    let (_dir, mut viewer, fields) = shared_answers();
    viewer.focus_field(0, fields[2].clone());
    for edit in [
        EditMessage::FieldInput("Sample".into()),
        EditMessage::TabField(false),
    ] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    let open = viewer.edit.field.as_ref().unwrap();
    assert_eq!(
        (open.field.id, open.value.as_str()),
        (fields[3].id, "Sample")
    );
}

#[test]
fn tab_carries_on_from_the_field_that_saving_closed() {
    let (_dir, mut viewer, fields) = shared_answers();
    viewer.focus_field(0, fields[2].clone());
    for edit in [EditMessage::CommitField, EditMessage::TabField(false)] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    assert_eq!(viewer.edit.field.as_ref().unwrap().field.id, fields[3].id);
}

#[test]
fn a_color_chosen_with_nothing_selected_is_for_the_whole_box() {
    use prev_pdf::rich::RunChange;
    let (dir, mut viewer) = super::tests::navigation_pdf();
    let blue = prev_pdf::annotation::Rgb::new(0., 0., 1.);
    for edit in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: false,
        },
        EditMessage::TextRun(RunChange::Color(Some(blue))),
        paste("Keep the units"),
        EditMessage::TextRun(RunChange::Bold),
    ] {
        let _ = viewer.update(PdfMessage::Editing(edit));
    }
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    let mark = &page.annotations[0];
    assert_eq!(mark.style.text_color, blue);
    assert!(mark.runs.iter().all(|run| run.bold), "{:?}", mark.runs);
}

#[test]
fn text_box_undo_restores_styled_selection_and_discards_replaced_redo() {
    let (dir, mut viewer) = super::tests::navigation_pdf();
    for message in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: false,
        },
        paste("Units"),
        EditMessage::TextAction(Action::SelectAll),
        EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
    ] {
        let _ = viewer.update(PdfMessage::Editing(message));
    }
    let styled = viewer.typing_box().unwrap().1;
    assert!(styled.runs[0].bold);
    for message in [
        EditMessage::TextAction(Action::SelectAll),
        EditMessage::TextAction(Action::Edit(Edit::Backspace)),
        EditMessage::Undo,
    ] {
        let _ = viewer.update(PdfMessage::Editing(message));
    }
    assert_eq!(viewer.typing_box().unwrap().1, styled);
    let _ = viewer.update(PdfMessage::Editing(paste("Time")));
    assert!(!viewer.undo_state().available(true));
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    assert_eq!(page.annotations[0].contents, "Time");
}

fn replies(task: Task<PdfMessage>) -> Vec<PdfMessage> {
    let Some(stream) = iced_runtime::task::into_stream(task) else {
        return Vec::new();
    };
    let outputs = stream.filter_map(|action| async move {
        match action {
            iced_runtime::Action::Output(message) => Some(message),
            _ => None,
        }
    });
    block_on(outputs.collect())
}

#[test]
fn what_is_pasted_at_an_edge_from_the_page_menu_lies_on_the_page() {
    use crate::paste::Clip;
    let corners = [0., 600.].map(|x| [0., 800.].map(|y| Point::new(x, y)));
    for (row, point) in corners.into_iter().flatten().enumerate() {
        let (_dir, mut viewer) = super::tests::navigation_pdf();
        for clip in [
            Clip::Image(Bitmap {
                width: 200,
                height: 120,
                pixels: vec![90; 200 * 120 * 4],
            }),
            Clip::Text("Show the units in every step of your answer".into()),
        ] {
            step(
                &mut viewer,
                EditMessage::PasteOnPage {
                    page: 0,
                    point,
                    clip: Box::new(clip),
                },
            );
        }
        let page = flatten(block_on(viewer.handle.markup(0))).unwrap();
        assert_eq!(page.annotations.len(), 2);
        for mark in &page.annotations {
            let rect = mark.rect;
            assert!(rect.width() > 50. && rect.height() > 10., "{row}: {rect:?}");
            assert!(
                rect.x0 >= -0.01 && rect.y0 >= -0.01 && rect.x1 <= 600.01 && rect.y1 <= 800.01,
                "{row}: {rect:?}"
            );
        }
    }
}

#[test]
fn an_open_note_or_box_is_a_draft_only_once_it_was_changed() {
    let (_dir, mut viewer) = super::tests::navigation_pdf();
    for (id, kind, y) in [("note", Kind::Note, 60.), ("box", Kind::FreeText, 200.)] {
        let mut mark = Annotation::new(id, kind, Rect::new(60., y, 180., y + 30.));
        mark.contents = "Show the units".into();
        let added = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: mark,
            },
        );
        deliver(&mut viewer, added);
        let shown = viewer.annotation(0, id).unwrap().clone();
        for changed in ["words", "color"] {
            assert!(viewer.open_text(0, &shown));
            assert!(viewer.typing_snapshot().is_none(), "{id}");
            let blue = prev_pdf::annotation::Rgb::new(0., 0., 1.);
            let change = match (changed, id) {
                ("words", _) => EditMessage::TextAction(pasted("!")),
                (_, "note") => EditMessage::NoteColor(blue),
                _ => EditMessage::TextRun(prev_pdf::rich::RunChange::Color(Some(blue))),
            };
            let _ = viewer.update(PdfMessage::Editing(change));
            let (page, prev_pdf::worker::Edit::Update(draft, _)) =
                viewer.typing_snapshot().expect(changed)
            else {
                panic!("{id}: not an update")
            };
            assert_eq!((page, draft.id.as_str()), (0, id));
            assert_ne!(draft, shown);
            viewer.edit.text = None;
        }
    }
}

#[test]
fn erasers_take_a_mark_the_page_does_not_show_yet() {
    use editing::ToolSetting;
    use prev_store::settings::EraserMode;
    let stroke = |y: f32| {
        let line = vec![Point::new(100., y), Point::new(101., y)];
        Annotation::new(
            "ink",
            Kind::Ink(vec![line]),
            Rect::new(98., y - 2., 103., y + 2.),
        )
    };
    let modes = [EraserMode::Object, EraserMode::Circle];
    for (mode, image, moved) in modes.into_iter().flat_map(|mode| {
        [(false, false), (false, true), (true, false), (true, true)]
            .map(|(image, moved)| (mode, image, moved))
    }) {
        let what = format!("{mode:?}, photo {image}, moved {moved}");
        let (dir, mut viewer) = super::tests::navigation_pdf();
        viewer.edit.image_mode = image;
        viewer.view.width = 900.;
        viewer.view.height = 900.;
        let mut held = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: stroke(60.),
            },
        );
        let place = if moved { 200. } else { 60. };
        if moved {
            deliver(&mut viewer, held);
            held = agent(
                &mut viewer,
                AgentEdit::Change {
                    page: 0,
                    before: Box::new(stroke(60.)),
                    after: Box::new(stroke(200.)),
                },
            );
        }
        let setting = ToolSetting::EraserMode(mode);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::ToolSetting(
            setting, false,
        )));
        viewer.edit.tool = crate::pdf::markup::Tool::Eraser;
        let sweep = |viewer: &mut PdfViewer, y: f32| {
            let ends = [y - 30., y + 30.].map(|y| Point::new(100.5, y));
            let [(x, top), (_, bottom)] =
                ends.map(|end| viewer.layout.to_document(0, end).unwrap());
            let mut answers = replies(viewer.update(PdfMessage::Press {
                x,
                y: top,
                clicks: 1,
                link: None,
            }));
            for end in [
                PdfMessage::Drag { x, y: bottom },
                PdfMessage::Release { x, y: bottom },
            ] {
                answers.extend(replies(viewer.update(end)));
            }
            answers.retain(|answer| matches!(answer, PdfMessage::Edited(..)));
            answers
        };
        if moved {
            assert!(sweep(&mut viewer, 60.).is_empty(), "{what}");
        }
        let erased = sweep(&mut viewer, place);
        assert_eq!(erased.len(), 1, "{what}");
        assert_eq!(viewer.pending_overlays(0).count(), 0, "{what}");
        assert!(sweep(&mut viewer, place).is_empty(), "{what}");
        deliver(&mut viewer, held);
        for answer in erased {
            deliver(&mut viewer, answer);
        }
        let file = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
        assert!(file.annotations.is_empty(), "{what}");
    }
}

#[test]
fn the_eraser_takes_a_mark_and_leaves_the_mask_around_it() {
    let (dir, mut viewer) = super::tests::navigation_pdf();
    viewer.view.width = 900.;
    viewer.view.height = 900.;
    let size = viewer.info.page_sizes[0];
    let mut mask = Annotation::new(
        "mask",
        Kind::Stamp,
        Rect::new(0., 0., size.width, size.height),
    );
    mask.subject = Some("Mask".into());
    let hole = Rect::new(40., 40., 160., 160.);
    let content = prev_pdf::annotation::StampContent::Mask {
        hole,
        round: false,
        opacity: 0.55,
    };
    let line = vec![Point::new(100., 60.), Point::new(101., 60.)];
    let ink = Annotation::new("ink", Kind::Ink(vec![line]), Rect::new(98., 58., 103., 62.));
    for edit in [
        AgentEdit::AddStamp {
            page: 0,
            annotation: mask,
            content,
        },
        AgentEdit::Add {
            page: 0,
            annotation: ink,
        },
    ] {
        let added = agent(&mut viewer, edit);
        deliver(&mut viewer, added);
    }
    viewer.edit.tool = crate::pdf::markup::Tool::Eraser;
    let ends = [40., 90.].map(|y| viewer.layout.to_document(0, Point::new(100.5, y)).unwrap());
    let [(x, top), (_, bottom)] = ends;
    for step in [
        PdfMessage::Press {
            x,
            y: top,
            clicks: 1,
            link: None,
        },
        PdfMessage::Drag { x, y: bottom },
        PdfMessage::Release { x, y: bottom },
    ] {
        for answer in replies(viewer.update(step)) {
            deliver(&mut viewer, answer);
        }
    }
    let left = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    let left: Vec<_> = (left.annotations.iter())
        .map(|mark| mark.subject.as_deref())
        .collect();
    assert_eq!(left, [Some("Mask")]);
}

#[test]
fn text_box_eraser_protects_clicks_and_swipes_until_enabled_in_pdf_and_photo() {
    use editing::ToolSetting;
    for image in [false, true] {
        let (dir, mut viewer) = super::tests::navigation_pdf();
        viewer.edit.image_mode = image;
        viewer.view.width = 900.;
        viewer.view.height = 900.;
        let mut mark = Annotation::new("box", Kind::FreeText, Rect::new(60., 60., 180., 90.));
        mark.contents = "Keep".into();
        let added = agent(
            &mut viewer,
            AgentEdit::Add {
                page: 0,
                annotation: mark,
            },
        );
        deliver(&mut viewer, added);
        viewer.edit.tool = crate::pdf::markup::Tool::Eraser;
        let (x, y) = viewer.layout.to_document(0, Point::new(70., 70.)).unwrap();
        let (left, _) = viewer.layout.to_document(0, Point::new(30., 70.)).unwrap();
        let press = |x| PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        };
        assert!(viewer.eraser_at(x, y).is_none());
        let _ = viewer.update(press(x));
        let _ = viewer.update(PdfMessage::Release { x, y });
        let _ = viewer.update(press(left));
        let _ = viewer.update(PdfMessage::Drag { x, y });
        let _ = viewer.update(PdfMessage::Release { x, y });
        assert_eq!(
            flatten(block_on(saved(&viewer, &dir).markup(0)))
                .unwrap()
                .annotations
                .len(),
            1
        );
        let _ = viewer.update(PdfMessage::Editing(EditMessage::ToolSetting(
            ToolSetting::EraseTextBoxes(true),
            false,
        )));
        assert_eq!(viewer.eraser_at(x, y).unwrap().1.contents, "Keep");
        let _ = viewer.update(press(left));
        let erased = reply(viewer.update(PdfMessage::Drag { x, y }));
        deliver(&mut viewer, erased);
        let _ = viewer.update(PdfMessage::Release { x, y });
        assert!(
            flatten(block_on(saved(&viewer, &dir).markup(0)))
                .unwrap()
                .annotations
                .is_empty()
        );
    }
}

#[test]
fn undone_text_box_formatting_stays_out_of_the_saved_page_and_its_history() {
    let (dir, mut viewer) = super::tests::navigation_pdf();
    for message in [
        EditMessage::CreateContextText {
            page: 0,
            point: Point::new(60., 60.),
            note: false,
        },
        paste("Units"),
        EditMessage::TextAction(Action::SelectAll),
        EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
        EditMessage::Undo,
    ] {
        let _ = viewer.update(PdfMessage::Editing(message));
    }
    step(&mut viewer, EditMessage::CommitText);
    let page = flatten(block_on(saved(&viewer, &dir).markup(0))).unwrap();
    assert_eq!(page.annotations[0].contents, "Units");
    assert!(page.annotations[0].runs.iter().all(|run| !run.bold));
    step(&mut viewer, EditMessage::Undo);
    assert!(
        flatten(block_on(saved(&viewer, &dir).markup(0)))
            .unwrap()
            .annotations
            .is_empty()
    );
}

#[test]
fn untouched_field_keeps_focus_and_the_previous_grade_on_undo() {
    let (dir, mut viewer) = open_fixture(fixture::form_fixture());
    let field = name_field(&viewer.handle);
    let change = agent(
        &mut viewer,
        AgentEdit::Field {
            page: 0,
            field: Box::new(field),
            value: "Grade A".into(),
        },
    );
    deliver(&mut viewer, change);
    assert!(viewer.undo_state().available(false));
    viewer.focus_field(0, name_field(&viewer.handle));
    let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
    assert!(viewer.edit.field.is_some());
    assert!(!viewer.undo_state().available(false));
    assert_eq!(name_field(&saved(&viewer, &dir)).value, "Grade A");
}

#[test]
fn a_refused_move_puts_the_handles_back_on_the_mark() {
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let first = note("first", "First grade");
    let shown = Annotation::new(
        "shown only",
        Kind::Square,
        Rect::new(300., 300., 360., 360.),
    );
    let add = AgentEdit::Add {
        page: 0,
        annotation: first,
    };
    let added = agent(&mut viewer, add);
    deliver(&mut viewer, added);
    // The document has no such mark, so the worker refuses to move it.
    let page = viewer.markup.get_mut(&0).unwrap();
    page.annotations.push(shown.clone());
    viewer.edit.selected = Some((0, shown.id.clone()));
    let at = |viewer: &PdfViewer, x| viewer.layout.to_document(0, Point::new(x, 300.)).unwrap();
    let ((x, y), (to_x, to_y)) = (at(&viewer, 315.), at(&viewer, 365.));
    let _ = viewer.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    let _ = viewer.update(PdfMessage::Drag { x: to_x, y: to_y });
    let refused = reply(viewer.update(PdfMessage::Release { x: to_x, y: to_y }));
    let rect = |viewer: &PdfViewer| viewer.selected_annotation().unwrap().1.rect;
    assert!(rect(&viewer).x0 > shown.rect.x0);
    assert_eq!(deliver(&mut viewer, refused), 0);
    assert_eq!(rect(&viewer), shown.rect);
}

#[test]
fn undo_in_an_open_note_takes_back_its_title_and_color() {
    use prev_pdf::annotation::Rgb;
    let (_dir, mut viewer) = open_fixture(fixture::form_fixture());
    let mut mark = note("note", "Units");
    mark.subject = Some("Lab".into());
    viewer.open_text(0, &mark);
    let color = Rgb::from_channels([20, 90, 200]);
    for change in [
        EditMessage::TextAction(pasted("Add ")),
        EditMessage::NoteTitleAction(pasted(" 4")),
        EditMessage::NoteColor(color),
    ] {
        let _ = viewer.update(PdfMessage::Editing(change));
    }
    let now = |viewer: &PdfViewer| {
        let edit = viewer.edit.text.as_ref().unwrap();
        let shown = viewer.edit.open.title.text();
        assert_eq!(shown.trim_end(), edit.title);
        let colored = edit.annotation.style.color == Some(color);
        (edit.title.clone(), edit.content.text(), colored)
    };
    let state = |title: &str, words: &str, colored| (title.to_owned(), words.to_owned(), colored);
    let steps = [
        state("Lab 4", "Add Units", true),
        state("Lab 4", "Add Units", false),
        state("Lab", "Add Units", false),
        state("Lab", "Units", false),
    ];
    for (at, expected) in steps.iter().enumerate() {
        if at > 0 {
            let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
        }
        assert_eq!(&now(&viewer), expected);
    }
    for expected in steps.iter().rev().skip(1) {
        let _ = viewer.update(PdfMessage::Editing(EditMessage::Redo));
        assert_eq!(&now(&viewer), expected);
    }
}

#[test]
fn the_words_of_a_stamp_that_undo_brings_back_are_read_again() {
    let (_dir, mut viewer) = open_fixture(fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> /Annots [4 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Stamp /NM (approved) /F 4 /P 3 0 R /Rect [40 200 180 240] /AP << /N 5 0 R >> >>".to_vec(),
        fixture::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 140 40] /Resources << /Font << /F1 6 0 R >> >>",
            b"BT /F1 20 Tf 5 10 Td (Approved) Tj ET",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]));
    let read = |viewer: &mut PdfViewer| {
        let display = flatten(block_on(viewer.handle.display(0))).unwrap();
        let words = display.shared_text().unwrap();
        let found = words.search("Approved").len();
        viewer.texts.insert(0, words);
        found
    };
    let markup = flatten(block_on(viewer.handle.markup(0))).unwrap();
    viewer.markup.insert(0, markup.into());
    assert_eq!(read(&mut viewer), 1);
    let removed = viewer.remove_annotation(0, "approved");
    let removed = reply(removed);
    deliver(&mut viewer, removed);
    assert_eq!(read(&mut viewer), 0);
    step(&mut viewer, EditMessage::Undo);
    assert!(!viewer.texts.contains_key(&0));
    assert_eq!(read(&mut viewer), 1);

    // A picture just placed has no words, so nothing is read again.
    let _ = add_stamp(&mut viewer, 40, [200, 0, 0, 255]);
    assert!(viewer.texts.contains_key(&0));
}
