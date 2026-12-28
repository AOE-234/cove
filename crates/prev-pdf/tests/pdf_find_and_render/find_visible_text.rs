//! Find meets only text a reader can see.

use crate::common::{assemble_pdf, stream_object};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;

const PAGE_HEIGHT: f32 = 792.0;
const PICTURE: &[u8] =
    b"q 400 0 0 24 60 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n";

fn page_pdf(content: &[u8], annots: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> /ExtGState << /Clear << /ca 0 >> \
             /Half << /ca 0.5 >> /Multiply << /BM /Multiply >> >> >> {annots} >>"
        )
        .into_bytes(),
        stream_object("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(extra);
    assemble_pdf(&objects)
}

fn found(pdf: &[u8], needle: &str) -> Vec<Rect> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("find.pdf");
    std::fs::write(&path, pdf).unwrap();
    MupdfEngine
        .open(&path)
        .unwrap()
        .display(0)
        .unwrap()
        .search(needle)
        .unwrap()
        .iter()
        .map(|hit| hit.bounds())
        .collect()
}

fn top_of(baseline: f32) -> f32 {
    PAGE_HEIGHT - baseline
}

#[test]
fn hidden_covered_clipped_and_transparent_text_visibility() {
    // 1. Heading painted over with background is skipped; covering heading & visible body stay.
    let covered = page_pdf(
        b"0 0 0 rg BT /F1 10 Tf 60 750 Td (Stop 7 \\(cont.\\). Describe lowtide and lowtidemark.) Tj ET\n\
          1 1 1 rg 40 700 532 72 re f\n\
          0 0 0 rg BT /F1 24 Tf 60 740 Td (Stop 7) Tj ET\n\
          BT /F1 12 Tf 60 650 Td (Describe lowtide and lowtidemark.) Tj ET\n",
        "",
        vec![],
    );
    let hits = found(&covered, "lowtide");
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter()
            .all(|h| h.y0 > top_of(665.0) && h.y1 < top_of(640.0))
    );
    assert_eq!(found(&covered, "Stop 7").len(), 1);

    // 2. Same-colour, clipped, curved-card-covered, and transparent/invisible-over-picture rules.
    let with_pic = |tail: &[u8]| [PICTURE, tail].concat();
    for (what, content, needle, band) in [
        (
            "same colour beneath",
            b"1 1 1 rg BT /F1 12 Tf 60 700 Td (invisible keyword) Tj ET\n\
              0 0 1 rg 50 600 300 40 re f\n\
              0 0 1 rg BT /F1 12 Tf 60 615 Td (blue keyword on blue) Tj ET\n\
              0 0 0 rg 50 500 300 40 re f\n\
              1 1 1 rg BT /F1 12 Tf 60 515 Td (white keyword on black) Tj ET\n"
                .to_vec(),
            "keyword",
            (top_of(540.0), top_of(500.0)),
        ),
        (
            "transparent over picture vs blank",
            with_pic(
                b"q /Clear gs BT /F1 12 Tf 70 640 Td (scanned enzyme) Tj ET Q\n\
                  q /Clear gs BT /F1 12 Tf 70 400 Td (stray enzyme) Tj ET Q\n",
            ),
            "enzyme",
            (top_of(660.0), top_of(630.0)),
        ),
        (
            "invisible 3 Tr over picture vs blank",
            with_pic(
                b"BT 3 Tr /F1 12 Tf 70 640 Td (recognised insulin) Tj ET\n\
                  BT 3 Tr /F1 12 Tf 70 300 Td (forgotten insulin) Tj ET\n",
            ),
            "insulin",
            (top_of(660.0), top_of(630.0)),
        ),
        (
            "rounded card over text",
            b"BT /F1 12 Tf 80 650 Td (covered pyruvate) Tj ET\n\
              1 1 1 rg 70 630 m 260 630 l 270 630 270 640 270 640 c 270 670 l 270 680 260 680 260 680 c \
              70 680 l 60 680 60 670 60 670 c 60 640 l 60 630 70 630 70 630 c f\n\
              0 0 0 rg BT /F1 12 Tf 80 500 Td (shown pyruvate) Tj ET\n"
                .to_vec(),
            "pyruvate",
            (top_of(515.0), PAGE_HEIGHT),
        ),
    ] {
        let hits = found(&page_pdf(&content, "", vec![]), needle);
        assert_eq!(hits.len(), 1, "{what}: {hits:?}");
        assert!(hits[0].y0 > band.0 && hits[0].y1 < band.1, "{what}: {hits:?}");
    }

    // 3. Text-only pages check pale and 3 Tr text independently.
    for extra in [
        "0.99 0.99 0.99 rg BT /F1 12 Tf 60 600 Td (pale keyword) Tj ET",
        "BT /F1 12 Tf 3 Tr 60 500 Td (invisible keyword) Tj ET",
        "",
    ] {
        let text = format!("BT /F1 12 Tf 60 700 Td (ordinary keyword) Tj ET\n{extra}\n");
        let hits = found(&page_pdf(text.as_bytes(), "", vec![]), "keyword");
        assert_eq!(hits.len(), 1, "{extra}");
        assert!(hits[0].y0 < top_of(700.));
    }

    // 4. Clipped-away text is skipped while inside-page text stays findable.
    let clipped = page_pdf(
        b"q 0 0 100 100 re W n BT /F1 12 Tf 300 700 Td (outside the clip) Tj ET Q\n\
          BT /F1 12 Tf 300 600 Td (inside the page) Tj ET\n",
        "",
        vec![],
    );
    assert!(found(&clipped, "outside").is_empty());
    assert_eq!(found(&clipped, "inside").len(), 1);
}

#[test]
fn annotations_blends_duplicates_labels_and_word_spaces() {
    // 1. Annotations never hide page text.
    let annotated = page_pdf(
        b"BT /F1 12 Tf 60 650 Td (marked glucose) Tj ET\n\
          BT /F1 12 Tf 60 550 Td (boxed glucose) Tj ET\n",
        "/Annots [6 0 R 8 0 R]",
        vec![
            b"<< /Type /Annot /Subtype /Highlight /Rect [55 640 200 665] \
              /QuadPoints [55 665 200 665 55 640 200 640] /C [1 1 0] /AP << /N 7 0 R >> >>"
                .to_vec(),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [55 640 200 665]",
                b"1 1 0 rg 55 640 145 25 re f",
            ),
            b"<< /Type /Annot /Subtype /Square /Rect [55 540 200 565] /AP << /N 9 0 R >> >>"
                .to_vec(),
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [55 540 200 565]",
                b"1 1 0 rg 55 540 145 25 re f",
            ),
        ],
    );
    assert_eq!(found(&annotated, "glucose").len(), 2);

    // 2. Semi-transparent & Multiply overlays keep text visible; fake-bold collapses to 1 match.
    for (content, needle, expected) in [
        (
            b"BT /F1 12 Tf 60 650 Td (tinted lactate) Tj ET\nq /Half gs 1 0 0 rg 50 640 200 30 re f Q\n\
              BT /F1 12 Tf 60 550 Td (blended lactate) Tj ET\nq /Multiply gs 1 1 0 rg 50 540 200 30 re f Q\n"
                .as_slice(),
            "lactate",
            2,
        ),
        (
            b"BT /F1 12 Tf 60 650 Td (bold citrate) Tj ET\nBT /F1 12 Tf 60.3 650 Td (bold citrate) Tj ET\n"
                .as_slice(),
            "citrate",
            1,
        ),
    ] {
        assert_eq!(found(&page_pdf(content, "", vec![]), needle).len(), expected);
    }

    // 3. Invalid UTF-8 ActualText/tag names never abort search.
    let odd_labels = page_pdf(
        b"/Sp#FFan << /ActualText (\xef\xbb\xbf\xff\xfe bad) >> BDC BT /F1 12 Tf 60 650 Td (labelled urea) Tj ET EMC\n",
        "",
        vec![],
    );
    let _ = found(&odd_labels, "urea");

    // 4. Invisible space falling over a gap between two pictures never splits a phrase.
    let spaced = page_pdf(
        b"q 56 0 0 24 60 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n\
          q 100 0 0 24 128 634 cm BI /W 2 /H 2 /CS /G /BPC 8 ID \x20\x80\x40\xc0 EI Q\n\
          BT 3 Tr /F1 12 Tf 70 640 Td (glycogen) Tj ET\n\
          BT 3 Tr /F1 12 Tf 118.02 640 Td ( ) Tj ET\n\
          BT 3 Tr /F1 12 Tf 121.36 640 Td (synthase) Tj ET\n",
        "",
        vec![],
    );
    assert_eq!(found(&spaced, "glycogen").len(), 1);
    assert_eq!(found(&spaced, "glycogen synthase").len(), 1);
}

#[test]
fn visible_white_outline_ocr_grades_and_rotated_reading_order() {
    use prev_pdf::annotation::{Annotation, Kind, new_id};
    use prev_pdf::geometry::PixelRect;

    let simple_pdf = |content: &[u8], extra: &str| {
        assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R {extra} >>"
            )
            .into_bytes(),
            stream_object("", content),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ])
    };

    // 1. White-on-black & black-outlined white text survive on a rotated page.
    let rotated = simple_pdf(
        b"0 g 50 600 500 100 re f\n1 g BT /F1 24 Tf 72 650 Td (visible insulin) Tj ET\n\
          0 G 1 g 0.6 w BT 2 Tr /F1 24 Tf 72 500 Td (outline insulin) Tj ET",
        "/Rotate 90",
    );
    assert_eq!(found(&rotated, "insulin").len(), 2);

    // 2. Sandwich OCR preceding page paint and scanned image stays findable.
    let scan_src = simple_pdf(b"BT /F1 24 Tf 72 650 Td (scanned insulin) Tj ET", "");
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 612,
        height: 792,
    };
    let scan = MupdfEngine
        .open_bytes(&scan_src)
        .unwrap()
        .display(0)
        .unwrap()
        .render(1.0, area)
        .unwrap();
    let mut content = b"BT 3 Tr /F1 24 Tf 72 650 Td (scanned insulin) Tj ET\n\
        1 g 0 0 612 792 re f\n\
        q 612 0 0 792 0 0 cm BI /W 612 /H 792 /CS /RGB /BPC 8 ID "
        .to_vec();
    for px in scan.pixels.as_chunks::<4>().0 {
        content.extend_from_slice(&px[..3]);
    }
    content.extend_from_slice(b"\nEI Q");
    assert_eq!(found(&simple_pdf(&content, ""), "insulin").len(), 1);

    // 3. Typed grade & filled form field stay findable before and after save without altering rendering.
    let mut doc = MupdfEngine
        .open_bytes(&crate::common::form_fixture())
        .unwrap();
    let name = doc
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "name")
        .unwrap();
    doc.set_field(0, name.id, "Sample insulin").unwrap();
    let mut note = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 350., 300., 390.));
    note.contents = "Grade insulin".into();
    doc.add_annotation(0, &note, None).unwrap();
    let display = doc.display(0).unwrap();
    let before_find = display.render(1.0, area).unwrap();
    assert_eq!(display.search("insulin").unwrap().len(), 2);
    assert_eq!(before_find, display.render(1.0, area).unwrap());
    assert_eq!(found(&doc.save().unwrap(), "insulin").len(), 2);

    // 4. Match reading order follows words through all four 90-degree page rotations.
    let turns_pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream_object(
            "",
            b"BT /F 20 Tf 80 690 Td (insulin first) Tj ET\n\
              BT /F 20 Tf 160 450 Td (insulin second) Tj ET\n\
              BT /F 20 Tf 240 210 Td (insulin third) Tj ET",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    let mut doc = MupdfEngine.open_bytes(&turns_pdf).unwrap();
    let original = doc.display(0).unwrap().search("insulin").unwrap();
    assert_eq!(original.len(), 3);
    for turn in 1..=4 {
        doc.rotate_page(0, 1).unwrap();
        let rotated_hits = doc.display(0).unwrap().search("insulin").unwrap();
        assert_eq!(rotated_hits.len(), 3);
        for (was, now) in original.iter().zip(&rotated_hits) {
            let r = was.bounds();
            let expected = match turn % 4 {
                1 => Rect::new(800. - r.y1, r.x0, 800. - r.y0, r.x1),
                2 => Rect::new(600. - r.x1, 800. - r.y1, 600. - r.x0, 800. - r.y0),
                3 => Rect::new(r.y0, 600. - r.x1, r.y1, 600. - r.x0),
                _ => r,
            };
            let actual = now.bounds();
            assert!((expected.x0 - actual.x0).abs() < 1. && (expected.y0 - actual.y0).abs() < 1.);
        }
    }
}

#[test]
fn find_keeps_text_when_a_poster_or_many_layers_exceed_the_grid_budget() {
    // The usual visibility pass removes the covered word. At either
    // limit Find should fall back to the unfiltered text, not a partial grid.
    for (scale, layers, expected) in [(1, 1, 0), (4, 1, 1), (1, 1300, 1)] {
        let mut content = b"BT /F1 12 Tf 60 500 Td (keyword) Tj ET\n".to_vec();
        content.extend(b"1 g 0 0 612 792 re f\n".repeat(layers));
        let bytes = page_pdf(&content, &format!("/UserUnit {scale}"), vec![]);
        assert_eq!(
            found(&bytes, "keyword").len(),
            expected,
            "scale {scale}, layers {layers}"
        );
    }
}

/// A figure that names its own colors tells the drawing to change them and
/// then to change them back. Neither is the end of the page.
#[test]
fn text_hidden_after_a_figure_with_its_own_colors_stays_hidden() {
    let content = b"q /Fig Do Q\n\
        0 0 0 rg BT /F1 12 Tf 60 750 Td (covered enzyme) Tj ET\n\
        1 1 1 rg 40 700 532 72 re f\n\
        0 0 0 rg BT /F1 12 Tf 60 650 Td (shown enzyme) Tj ET\n";
    let figure = stream_object(
        "/Type /XObject /Subtype /Form /BBox [0 0 50 50] /Resources << /ColorSpace \
         << /DefaultRGB [/CalRGB << /WhitePoint [0.95 1 1.09] >>] >> >>",
        b"1 0 0 rg 5 5 20 20 re f",
    );
    let pdf = page_pdf(content, "", vec![figure]);
    let pdf = String::from_utf8(pdf).unwrap().replacen(
        "/Resources << /Font",
        "/Resources << /XObject << /Fig 6 0 R >> /Font",
        1,
    );
    let hits = found(pdf.as_bytes(), "enzyme");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].y0 > top_of(665.));
}

/// `contents` with these words to be read in its place.
fn tagged(words: &str, contents: &[u8]) -> Vec<u8> {
    let mut hex = String::from("FEFF");
    hex.extend(words.encode_utf16().map(|unit| format!("{unit:04X}")));
    let open = format!("/Span << /ActualText <{hex}> >> BDC\n");
    [open.as_bytes(), contents, b" EMC\n"].concat()
}

fn text_of(content: &[u8]) -> String {
    let pdf = page_pdf(content, "", vec![]);
    let (_dir, document) = crate::harness::open_doc(&pdf);
    crate::harness::page_text(&*document.display(0).unwrap())
}

#[test]
fn words_around_other_tagged_words_are_read_once() {
    let inner = tagged("inside", b"BT /F1 12 Tf 200 650 Td (y) Tj ET");
    let outer = [b"BT /F1 12 Tf 60 650 Td (x) Tj ET\n", &inner[..]].concat();
    let text = text_of(&tagged("around", &outer));
    assert_eq!(text.matches("around").count(), 1, "{text}");
    assert_eq!(text.matches("inside").count(), 1, "{text}");
}

#[test]
fn tagged_words_that_differ_inside_are_read_as_tagged() {
    for (drawn, words) in [
        ("a?z", "a\u{e9}\u{e9}z"),
        ("ab?", "abc"),
        ("ab??yz", "ab\u{17d2}\u{1780}yz"),
        ("?bc", "\u{e9}bc"),
        ("a???z", "aqz"),
        ("same", "same"),
        ("a?", "a"),
        ("?????", "\u{1f600}\u{1f601}"),
    ] {
        let line = format!("BT /F1 12 Tf 60 650 Td ({drawn}) Tj ET");
        assert_eq!(text_of(&tagged(words, line.as_bytes())), words, "{drawn}");
    }
}
