//! Independent reader regressions for wish 185. Run unchanged on installed
//! a2d6544d and candidate 11a93f6f; fixtures contain no user documents.
use crate::common;

use common::{assemble_pdf, stream_object};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;

fn pdf(content: &[u8], extra: &str) -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R {extra} >>").into_bytes(),
        stream_object("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

fn hits(name: &str, bytes: &[u8], word: &str) -> Vec<prev_pdf::geometry::Rect> {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    if let Ok(out) = std::env::var("COVE_SOL_FIXTURES") {
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(std::path::Path::new(&out).join(name), bytes).unwrap();
    }
    let doc = MupdfEngine.open(&path).unwrap();
    doc.display(0)
        .unwrap()
        .search(word)
        .unwrap()
        .iter()
        .map(|h| h.bounds())
        .collect()
}

#[test]
fn chrome_table_header_does_not_leave_blank_space_matches() {
    // Two repeated header words are covered by Chrome's later page paint.
    // The visible body words are at a different, independently checked y.
    let bytes = pdf(b"BT /F1 16 Tf 72 720 Td (glycogen glycogen) Tj ET\n1 g 50 690 500 60 re f\n0 g BT /F1 16 Tf 72 620 Td (glycogen glycogen) Tj ET", "");
    let found = hits("chrome-header.pdf", &bytes, "glycogen");
    assert_eq!(
        found.len(),
        2,
        "blank-space headers must not count: {found:?}"
    );
    assert!(found.iter().all(|r| r.y0 > 150.0 && r.y1 < 185.0));
}

#[test]
fn visible_white_and_outlined_text_survives_on_rotated_dark_page() {
    // Filled white type on black, plus white fill with a black outline on
    // white paper: neither is an invisible white-on-white word.
    let bytes = pdf(b"0 g 50 600 500 100 re f\n1 g BT /F1 24 Tf 72 650 Td (visible insulin) Tj ET\n0 G 1 g 0.6 w BT 2 Tr /F1 24 Tf 72 500 Td (outline insulin) Tj ET", "/Rotate 90");
    assert_eq!(
        hits("rotated-white-outline.pdf", &bytes, "insulin").len(),
        2
    );
}

#[test]
fn ocr_before_page_background_and_scan_remains_findable() {
    // Valid sandwich OCR: the recognised layer precedes the scanned image.
    // Page paint may occur between them, but the final image shows the word.
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("original.pdf");
    std::fs::write(
        &path,
        pdf(b"BT /F1 24 Tf 72 650 Td (scanned insulin) Tj ET", ""),
    )
    .unwrap();
    let doc = MupdfEngine.open(&path).unwrap();
    let scan = doc
        .display(0)
        .unwrap()
        .render(
            1.0,
            prev_pdf::geometry::PixelRect {
                x: 0,
                y: 0,
                width: 612,
                height: 792,
            },
        )
        .unwrap();
    let mut content = b"BT 3 Tr /F1 24 Tf 72 650 Td (scanned insulin) Tj ET\n1 g 0 0 612 792 re f\nq 612 0 0 792 0 0 cm BI /W 612 /H 792 /CS /RGB /BPC 8 ID ".to_vec();
    for pixel in scan.pixels.as_chunks::<4>().0 {
        content.extend_from_slice(&pixel[..3]);
    }
    content.extend_from_slice(b"\nEI Q");
    let bytes = pdf(&content, "");
    assert_eq!(
        hits("ocr-before-scan.pdf", &bytes, "insulin").len(),
        1,
        "the visible scan still needs its recognised word"
    );
}

#[test]
fn cove_typed_grade_and_filled_field_stay_findable_after_save() {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::Rect;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("form.pdf");
    std::fs::write(&path, common::form_fixture()).unwrap();
    let mut doc = MupdfEngine.open(&path).unwrap();
    let name = doc
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "name")
        .unwrap();
    doc.set_field(0, name.id, "Sol insulin").unwrap();
    let mut note = Annotation::new(
        new_id(),
        Kind::FreeText,
        Rect::new(72.0, 350.0, 300.0, 390.0),
    );
    note.contents = "Grade insulin".into();
    doc.add_annotation(0, &note, None).unwrap();
    let display = doc.display(0).unwrap();
    let area = prev_pdf::geometry::PixelRect {
        x: 0,
        y: 0,
        width: 612,
        height: 792,
    };
    let before_find = display.render(1.0, area).unwrap();
    assert_eq!(display.search("insulin").unwrap().len(), 2);
    assert_eq!(
        before_find,
        display.render(1.0, area).unwrap(),
        "Find must not alter drawing"
    );
    let saved = doc.save().unwrap();
    assert_eq!(hits("filled-and-graded.pdf", &saved, "insulin").len(), 2);
}
