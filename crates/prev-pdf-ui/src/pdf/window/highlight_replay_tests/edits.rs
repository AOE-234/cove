use super::*;
use editing::AgentEdit;
use prev_pdf::{
    annotation::{Rgb, StampContent},
    engine::Bitmap,
};

pub(in crate::pdf::window) fn marks(page: usize) -> Vec<EditMessage> {
    // Cross a tile seam, including a signature with partially transparent ink.
    let r = Rect::new(185., 165., 285., 189.);
    let mut actions = Vec::new();
    let ink = Kind::Ink(vec![vec![Point::new(r.x0, r.y0), Point::new(r.x1, r.y1)]]);
    let markup = |style| Kind::Markup {
        style,
        quads: vec![r.into()],
    };
    for (name, kind) in [
        ("pen", ink),
        ("underline", markup(TextMarkup::Underline)),
        ("strike", markup(TextMarkup::StrikeOut)),
        ("note", Kind::Note),
        ("grade", Kind::FreeText),
        ("signature", Kind::Stamp),
        ("rectangle", Kind::Square),
        ("redact", Kind::Redact),
        ("highlight", markup(TextMarkup::Highlight)),
    ] {
        let mut annotation = Annotation::new(name, kind, r);
        if matches!(annotation.kind, Kind::Note | Kind::FreeText) {
            annotation.contents = "Score 97".to_owned();
        }
        let add = if annotation.kind == Kind::Stamp {
            let image = Arc::new(Bitmap {
                width: 2,
                height: 1,
                pixels: vec![0, 20, 200, 255, 0, 10, 140, 120],
            });
            AgentEdit::AddStamp {
                page,
                annotation,
                content: StampContent::Image {
                    image,
                    round: false,
                    border: None,
                },
            }
        } else {
            AgentEdit::Add { page, annotation }
        };
        actions.push(EditMessage::Agent(Box::new(add)));
    }
    actions
}

fn settled(v: &mut PdfViewer, action: EditMessage) {
    let task = v.update(PdfMessage::Editing(action));
    drain(v, task);
    assert!(v.page_tiles_ready(0) && v.pending_overlays(0).next().is_none());
}

// Check every byte, including the distant glyphs which change when a first
// highlight causes MuPDF to composite the page through an isolated group.
#[test]
fn settled_markup_matches_a_complete_fresh_render() {
    use iced::widget::image::Handle;
    use sha2::{Digest, Sha256};
    let (_dir, mut v) = document();
    let area = v.layout.page_area(0).unwrap();
    let grid = crate::pdf::layout::visible_tiles(&area, &area, v.device_scale);
    let check = |v: &PdfViewer, name: &str| {
        let display = v.image_display(0).unwrap();
        let mut digest = Sha256::new();
        for tile in &grid {
            let key = v.tile_key(0, tile);
            let (generation, Handle::Rgba { pixels, .. }) = v.tile_version(&key).unwrap() else {
                panic!()
            };
            assert_eq!(generation, key.generation);
            let fresh = display.render(v.render_scale(), *tile).unwrap();
            assert!(
                pixels.as_ref() == fresh.pixels.as_slice(),
                "{name} {tile:?}"
            );
            digest.update(pixels.as_ref());
        }
        println!("page {name} {:02x?}", digest.finalize().as_slice());
    };
    for add in marks(0) {
        settled(&mut v, add);
        let mark = v.markup[&0].annotations[0].clone();
        check(&v, &mark.id);
        if mark.kind == Kind::Stamp {
            // The selection follows a drag before the reply. Cross several
            // tile seams and verify that the original position also clears.
            let moved = mark.translated(223.25, 403.75);
            v.markup.get_mut(&0).unwrap().annotations[0] = moved.clone();
            settled(
                &mut v,
                EditMessage::Agent(Box::new(AgentEdit::Change {
                    page: 0,
                    before: Box::new(mark.clone()),
                    after: Box::new(moved),
                })),
            );
            check(&v, "signature-move");
            settled(&mut v, EditMessage::Undo);
            check(&v, "undo-move");
        }
        if mark.id == "pen" {
            let mut after = mark.clone();
            after.style.color = Some(Rgb::new(0., 0.3, 0.9));
            settled(
                &mut v,
                EditMessage::Agent(Box::new(AgentEdit::Change {
                    page: 0,
                    before: Box::new(mark),
                    after: Box::new(after.clone()),
                })),
            );
            check(&v, "restyle");
            settled(
                &mut v,
                EditMessage::Agent(Box::new(AgentEdit::Remove {
                    page: 0,
                    annotation: after,
                })),
            );
            check(&v, "erase");
            settled(&mut v, EditMessage::Undo);
            check(&v, "undo-erase");
            settled(&mut v, EditMessage::Undo);
        }
        settled(&mut v, EditMessage::Undo);
        check(&v, "undo");
        settled(&mut v, EditMessage::Redo);
        check(&v, "redo");
        settled(&mut v, EditMessage::Undo);
        assert!(v.markup[&0].annotations.is_empty());
    }
}

#[test]
fn local_ink_keeps_distant_tiles_and_recognized_scan_words() {
    let (_dir, reader) = document();
    let words = reader.texts[&0].clone();
    let image = reader
        .image_display(0)
        .unwrap()
        .render(
            1.,
            prev_pdf::geometry::PixelRect {
                x: 0,
                y: 0,
                width: 612,
                height: 792,
            },
        )
        .unwrap();
    let bytes: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[0])
        .collect();
    let scan = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Scan 5 0 R >> >> >>".to_vec(),
        fixture::stream_object("", b"q 612 0 0 792 0 0 cm /Scan Do Q"),
        fixture::stream_object("/Type /XObject /Subtype /Image /Width 612 /Height 792 /BitsPerComponent 8 /ColorSpace /DeviceGray", &bytes),
    ]);
    let (_scan, mut v) = open_document(&scan);
    assert!(v.texts[&0].is_empty());
    let task = v.update(PdfMessage::OcrReady {
        page: 0,
        read_from: SharedDisplay(v.image_display(0).unwrap()),
        result: Ok(words.clone()),
        manual: true,
    });
    drain(&mut v, task);
    let area = v.layout.page_area(0).unwrap();
    let distant = *crate::pdf::layout::visible_tiles(&area, &area, v.device_scale)
        .last()
        .unwrap();
    let far_id = |v: &PdfViewer| v.tile(&v.tile_key(0, &distant)).unwrap().id();
    let before = far_id(&v);
    for edit in marks(0).into_iter().take(3) {
        settled(&mut v, edit);
        assert!(v.is_page_ocr(0) && Arc::ptr_eq(&v.texts[&0], &words));
        assert_eq!(before, far_id(&v));
    }
}

#[test]
fn previews_are_drawn_before_collecting_any_document_reply() {
    let (_dir, mut v) = document();
    let mut canvas = Canvas::new();
    let mut draw = |v: &PdfViewer| {
        canvas.draw(v, iced::Point::ORIGIN);
        canvas.pixels()
    };
    let blank = draw(&v);
    for add in marks(0) {
        let task = v.update(PdfMessage::Editing(add));
        assert!(draw(&v) != blank, "missing mark {}", v.edits_sent());
        drain(&mut v, task);
        let marked = draw(&v);
        assert!(marked != blank);
        let undo = v.update(PdfMessage::Editing(EditMessage::Undo));
        let is_ink = v.markup[&0].annotations[0].id == "pen";
        if is_ink {
            assert!(draw(&v) == blank, "undo preview lost page text");
        }
        drain(&mut v, undo);
        assert!(draw(&v) == blank);
        if is_ink {
            let redo = v.update(PdfMessage::Editing(EditMessage::Redo));
            assert!(draw(&v) == marked, "redo preview is missing");
            drain(&mut v, redo);
            let pen = v.markup[&0].annotations[0].clone();
            let erase = v.update(PdfMessage::Editing(EditMessage::Agent(Box::new(
                AgentEdit::Remove {
                    page: 0,
                    annotation: pen,
                },
            ))));
            assert!(
                draw(&v) == blank,
                "eraser should reveal the student's writing"
            );
            drain(&mut v, erase);
        }
    }
}
