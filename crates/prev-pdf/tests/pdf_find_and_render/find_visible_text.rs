//! Find meets only text a reader can see (wish 185).
//!
//! The reader searched "glycogen" in a study guide Chrome printed and got four
//! highlights floating in blank space beside "Question 7": Chrome had
//! written the table's repeated heading there and then painted the page's
//! white background over it. Each page below is a small made-up PDF that
//! hides (or deliberately does not hide) text in one of the ways real
//! PDFs do. The tests use only `display.search` and `.bounds()`, so they
//! also run against the code from before the fix, where the hidden cases
//! fail.

use crate::common;

use common::{assemble_pdf, stream_object};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;

const PAGE_HEIGHT: f32 = 792.0;

/// A one-page letter PDF drawing `content`, with Helvetica as /F1, the
/// graphics states /Clear (fully transparent fill), /Half (50% fill) and
/// /Multiply, and `extra` objects numbered from 6 (with `annots` naming
/// any annotations among them).
fn page_pdf(content: &[u8], annots: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        // 1
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> /ExtGState << /Clear << /ca 0 >> /Half << /ca 0.5 >> \
/Multiply << /BM /Multiply >> >> >> {annots} >>"
        )
        .into_bytes(),
        // 4
        stream_object("", content),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(extra);
    assemble_pdf(&objects)
}

/// Where `needle` is found on the page, as rectangles in page points with
/// the origin at the top left.
fn found(pdf: &[u8], needle: &str) -> Vec<Rect> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("find.pdf");
    std::fs::write(&path, pdf).unwrap();
    let document = MupdfEngine.open(&path).unwrap();
    let display = document.display(0).unwrap();
    display
        .search(needle)
        .unwrap()
        .iter()
        .map(|hit| hit.bounds())
        .collect()
}

/// Top of a line whose baseline is at `baseline` (PDF points, from the
/// bottom), in the search's top-down points.
fn top_of(baseline: f32) -> f32 {
    PAGE_HEIGHT - baseline
}

/// 2×2 grey picture filling a strip at x 60–460, baseline 640.
const PICTURE: &[u8] =
    b"q 400 0 0 24 60 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n";

#[test]
fn a_heading_painted_over_with_the_page_background_is_not_found() {
    // As Chrome prints a table whose heading repeats on every page: the
    // copy on the table's first page is drawn, then covered.
    let pdf = page_pdf(
        b"0 0 0 rg BT /F1 10 Tf 60 750 Td (Question 7 \\(cont.\\). Describe glycogenesis and glycogenolysis.) Tj ET\n\
1 1 1 rg 40 700 532 72 re f\n\
0 0 0 rg BT /F1 24 Tf 60 740 Td (Question 7) Tj ET\n\
BT /F1 12 Tf 60 650 Td (Describe the processes of glycogenesis and glycogenolysis.) Tj ET\n",
        "",
        Vec::new(),
    );
    let hits = found(&pdf, "glycogen");
    assert_eq!(hits.len(), 2, "only the two words on show: {hits:?}");
    for hit in &hits {
        assert!(
            hit.y0 > top_of(665.0) && hit.y1 < top_of(640.0),
            "every highlight sits on the visible line: {hit:?}"
        );
    }
    // The heading that covered it is still found.
    assert_eq!(found(&pdf, "Question 7").len(), 1);
}

#[test]
fn text_in_the_colour_beneath_it_is_not_found() {
    let pdf = page_pdf(
        b"1 1 1 rg BT /F1 12 Tf 60 700 Td (invisible keyword) Tj ET\n\
0 0 1 rg 50 600 300 40 re f\n\
0 0 1 rg BT /F1 12 Tf 60 615 Td (blue keyword on blue) Tj ET\n\
0 0 0 rg 50 500 300 40 re f\n\
1 1 1 rg BT /F1 12 Tf 60 515 Td (white keyword on black) Tj ET\n",
        "",
        Vec::new(),
    );
    let hits = found(&pdf, "keyword");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].y0 > top_of(540.0) && hits[0].y1 < top_of(500.0));
}

#[test]
fn text_only_pages_still_check_white_and_invisible_letters() {
    // Check each reason independently, so neither can mask a missed check.
    for extra in [
        "0.99 0.99 0.99 rg BT /F1 12 Tf 60 600 Td (pale keyword) Tj ET",
        "BT /F1 12 Tf 3 Tr 60 500 Td (invisible keyword) Tj ET",
        "",
    ] {
        let text = format!("BT /F1 12 Tf 60 700 Td (ordinary keyword) Tj ET\n{extra}\n");
        let pdf = page_pdf(text.as_bytes(), "", Vec::new());
        let hits = found(&pdf, "keyword");
        assert_eq!(hits.len(), 1, "{extra}");
        assert!(hits[0].y0 < top_of(700.));
    }
}

#[test]
fn text_clipped_away_is_not_found() {
    let pdf = page_pdf(
        b"q 0 0 100 100 re W n BT /F1 12 Tf 300 700 Td (outside the clip) Tj ET Q\n\
BT /F1 12 Tf 300 600 Td (inside the page) Tj ET\n",
        "",
        Vec::new(),
    );
    assert!(found(&pdf, "outside").is_empty());
    assert_eq!(found(&pdf, "inside").len(), 1);
}

#[test]
fn transparent_text_is_found_only_where_something_shows_it() {
    // Recognised text laid over a scan, as scanners and slide exporters
    // store it, stays findable; the same over blank paper does not.
    let mut content = PICTURE.to_vec();
    content.extend_from_slice(
        b"q /Clear gs BT /F1 12 Tf 70 640 Td (scanned enzyme) Tj ET Q\n\
q /Clear gs BT /F1 12 Tf 70 400 Td (stray enzyme) Tj ET Q\n",
    );
    let pdf = page_pdf(&content, "", Vec::new());
    let hits = found(&pdf, "enzyme");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].y0 > top_of(660.0) && hits[0].y1 < top_of(630.0));
}

#[test]
fn invisible_text_over_a_picture_is_found_and_over_blank_space_is_not() {
    let mut content = PICTURE.to_vec();
    content.extend_from_slice(
        b"BT 3 Tr /F1 12 Tf 70 640 Td (recognised insulin) Tj ET\n\
BT 3 Tr /F1 12 Tf 70 300 Td (forgotten insulin) Tj ET\n",
    );
    let pdf = page_pdf(&content, "", Vec::new());
    let hits = found(&pdf, "insulin");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].y0 > top_of(660.0) && hits[0].y1 < top_of(630.0));
}

#[test]
fn annotations_never_hide_page_text() {
    // A solid yellow box and a highlight drawn without blending, both
    // over the text: what someone marks stays findable.
    let pdf = page_pdf(
        b"BT /F1 12 Tf 60 650 Td (marked glucose) Tj ET\nBT /F1 12 Tf 60 550 Td (boxed glucose) Tj ET\n",
        "/Annots [6 0 R 8 0 R]",
        vec![
            // 6
            b"<< /Type /Annot /Subtype /Highlight /Rect [55 640 200 665] \
/QuadPoints [55 665 200 665 55 640 200 640] /C [1 1 0] /AP << /N 7 0 R >> >>"
                .to_vec(),
            // 7
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [55 640 200 665]",
                b"1 1 0 rg 55 640 145 25 re f",
            ),
            // 8
            b"<< /Type /Annot /Subtype /Square /Rect [55 540 200 565] /AP << /N 9 0 R >> >>"
                .to_vec(),
            // 9
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [55 540 200 565]",
                b"1 1 0 rg 55 540 145 25 re f",
            ),
        ],
    );
    assert_eq!(found(&pdf, "glucose").len(), 2);
}

#[test]
fn see_through_and_blended_paint_does_not_hide_text() {
    let pdf = page_pdf(
        b"BT /F1 12 Tf 60 650 Td (tinted lactate) Tj ET\nq /Half gs 1 0 0 rg 50 640 200 30 re f Q\n\
BT /F1 12 Tf 60 550 Td (blended lactate) Tj ET\nq /Multiply gs 1 1 0 rg 50 540 200 30 re f Q\n",
        "",
        Vec::new(),
    );
    assert_eq!(found(&pdf, "lactate").len(), 2);
}

#[test]
fn a_rounded_card_painted_over_text_hides_it() {
    // Curved outlines count as well as rectangles.
    let pdf = page_pdf(
        b"BT /F1 12 Tf 80 650 Td (covered pyruvate) Tj ET\n\
1 1 1 rg 70 630 m 260 630 l 270 630 270 640 270 640 c 270 670 l 270 680 260 680 260 680 c \
70 680 l 60 680 60 670 60 670 c 60 640 l 60 630 70 630 70 630 c f\n\
0 0 0 rg BT /F1 12 Tf 80 500 Td (shown pyruvate) Tj ET\n",
        "",
        Vec::new(),
    );
    let hits = found(&pdf, "pyruvate");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].y0 > top_of(515.0));
}

#[test]
fn text_drawn_twice_in_one_place_is_one_match() {
    // Fake bold: the same words drawn twice, a hair apart.
    let pdf = page_pdf(
        b"BT /F1 12 Tf 60 650 Td (bold citrate) Tj ET\nBT /F1 12 Tf 60.3 650 Td (bold citrate) Tj ET\n",
        "",
        Vec::new(),
    );
    assert_eq!(found(&pdf, "citrate").len(), 1);
}

#[test]
fn unusual_labels_in_the_page_do_not_stop_find() {
    // Alternate text that claims to be UTF-8 but is not, and a tag name
    // that is not UTF-8. The PDF library's Rust bridge used to abort the
    // whole program on these (a panic cannot unwind through C).
    let pdf = page_pdf(
        b"/Sp#FFan << /ActualText (\xef\xbb\xbf\xff\xfe bad) >> BDC BT /F1 12 Tf 60 650 Td (labelled urea) Tj ET EMC\n",
        "",
        Vec::new(),
    );
    let _ = found(&pdf, "urea");
}

#[test]
fn a_space_between_words_drawn_one_by_one_keeps_a_phrase_findable() {
    // As on the reader's lecture slides: a see-through text layer over two
    // pictures, written a word at a time, with the space between the
    // words falling over the gap between the pictures. A space shows
    // nothing either way, so it must never split the phrase.
    // Helvetica 12 pt: "glycogen" ends at 118.02 and the space at 121.36,
    // so the words abut and nothing else stands for the space.
    let content = b"q 56 0 0 24 60 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n\
q 100 0 0 24 128 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n\
BT 3 Tr /F1 12 Tf 70 640 Td (glycogen) Tj ET\n\
BT 3 Tr /F1 12 Tf 118.02 640 Td ( ) Tj ET\n\
BT 3 Tr /F1 12 Tf 121.36 640 Td (synthase) Tj ET\n";
    let pdf = page_pdf(content, "", Vec::new());
    assert_eq!(found(&pdf, "glycogen").len(), 1);
    assert_eq!(found(&pdf, "glycogen synthase").len(), 1);
}
