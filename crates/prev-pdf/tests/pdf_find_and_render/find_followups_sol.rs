//! Independent reading-order contract: turning a page must not renumber its words.
use crate::common;
use prev_pdf::{engine::Engine, geometry::Rect, mupdf_engine::MupdfEngine};

#[test]
fn sol_match_numbers_follow_words_through_all_four_page_turns() {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        common::stream_object("", b"BT /F 20 Tf 80 690 Td (insulin first) Tj ET\nBT /F 20 Tf 160 450 Td (insulin second) Tj ET\nBT /F 20 Tf 240 210 Td (insulin third) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("turns.pdf");
    std::fs::write(&path, common::assemble_pdf(&objects)).unwrap();
    let mut doc = MupdfEngine.open(&path).unwrap();
    let original = doc.display(0).unwrap().search("insulin").unwrap();
    assert_eq!(original.len(), 3);
    for turn in 1..=4 {
        doc.rotate_page(0, 1).unwrap();
        let found = doc.display(0).unwrap().search("insulin").unwrap();
        assert_eq!(found.len(), 3);
        for (number, (was, now)) in original.iter().zip(&found).enumerate() {
            let r = was.bounds();
            let expected = match turn % 4 {
                1 => Rect::new(800. - r.y1, r.x0, 800. - r.y0, r.x1),
                2 => Rect::new(600. - r.x1, 800. - r.y1, 600. - r.x0, 800. - r.y0),
                3 => Rect::new(r.y0, 600. - r.x1, r.y1, 600. - r.x0),
                _ => r,
            };
            let actual = now.bounds();
            assert!((expected.x0 - actual.x0).abs() < 1. && (expected.y0 - actual.y0).abs() < 1.,
                "turn {turn}, match {} must still mark its original word: {actual:?}, expected {expected:?}", number + 1);
        }
    }
}
