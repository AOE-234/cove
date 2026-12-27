//! Files made so that a step in MuPDF never ends, holds itself or runs past
//! its room (see `vendor/PATCHES.md`). Each must open like any other.

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(
    unsafe_code,
    reason = "Calls raw mupdf-sys C APIs that Cove reaches only through PDFs"
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, stream_object};
use harness::{
    cove_fields, export_handle, open_doc, open_handle, page_text, render_pixel, save_handle,
    set_field,
};
use mupdf_sys::{
    fz_drop_buffer, fz_drop_context, fz_drop_stream, fz_open_memory, mupdf_new_base_context,
    pdf_annot_ap, pdf_annot_pop_local_xref, pdf_annot_push_local_xref, pdf_drop_document,
    pdf_drop_page, pdf_first_annot, pdf_first_widget, pdf_load_page, pdf_load_stream,
    pdf_open_document_with_stream,
};
use prev_pdf::engine::{Engine, ExportOptions, Marks, OutlineItem};
use prev_pdf::mupdf_engine::MupdfEngine;

const PAGES: &[u8] = b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>";
const FONT: &[u8] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

/// One page reading "found". `page` goes into it, `extra` start at 6 0 R.
fn one_page(catalog: &str, page: &str, extra: Vec<Vec<u8>>) -> Vec<u8> {
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>").into_bytes(),
        PAGES.to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> {page} >>"
        )
        .into_bytes(),
        stream_object("", b"BT /F1 14 Tf 72 700 Td (found) Tj ET"),
        FONT.to_vec(),
    ];
    objects.extend(extra);
    assemble_pdf(&objects)
}

/// The number of a page used to wrap around past the largest one, and its
/// letters were then written far outside their room.
#[test]
fn page_labels_near_the_largest_number_are_written_as_numbers() {
    let label = |style: &str, start: i64| {
        let labels = format!("/PageLabels << /Nums [0 << /S /{style} /St {start} >>] >>");
        let (_dir, document) = open_doc(&one_page(&labels, "", vec![]));
        document.page_label(0).unwrap()
    };
    let most = i64::from(i32::MAX);
    for style in ["A", "a", "R", "r", "D"] {
        assert_eq!(label(style, most), most.to_string(), "{style}");
    }
    assert_eq!([label("A", 28), label("r", 9)], ["BB", "ix"]);

    // Three pages on, there is no larger number to go to.
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /A /St {most} >>] >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
    ];
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>";
    objects.extend(vec![page.to_vec(); 3]);
    let (_dir, document) = open_doc(&assemble_pdf(&objects));
    assert_eq!(document.page_label(2).unwrap(), most.to_string());
}

#[test]
fn page_labels_that_hold_themselves_still_name_the_page() {
    let bytes = one_page(
        "/PageLabels 6 0 R",
        "",
        vec![
            b"<< /Kids [7 0 R] >>".to_vec(),
            b"<< /Kids [6 0 R 7 0 R] /Nums [0 << /S /r /St 4 >>] >>".to_vec(),
        ],
    );
    let (_dir, document) = open_doc(&bytes);
    assert_eq!(document.page_label(0).unwrap(), "iv");
}

/// How many bytes MuPDF writes to draw the page's first mark or field.
fn drawing_length(bytes: &[u8], field: bool) -> usize {
    // SAFETY: the document reads `bytes`, which outlive it, and everything is
    // dropped on the thread that made it. The mark is valid, so nothing here
    // throws.
    unsafe {
        let ctx = mupdf_new_base_context();
        let file = fz_open_memory(ctx, bytes.as_ptr(), bytes.len());
        let document = pdf_open_document_with_stream(ctx, file);
        let page = pdf_load_page(ctx, document, 0);
        let mark = if field {
            pdf_first_widget(ctx, page)
        } else {
            pdf_first_annot(ctx, page)
        };
        assert!(!mark.is_null());
        // A drawing MuPDF made is not part of the file, only of the mark.
        pdf_annot_push_local_xref(ctx, mark);
        let drawing = pdf_load_stream(ctx, pdf_annot_ap(ctx, mark));
        pdf_annot_pop_local_xref(ctx, mark);
        let length = (*drawing).len;
        fz_drop_buffer(ctx, drawing);
        pdf_drop_page(ctx, page);
        pdf_drop_document(ctx, document);
        fz_drop_stream(ctx, file);
        fz_drop_context(ctx);
        length
    }
}

fn mark(entries: &str) -> Vec<u8> {
    one_page(
        "",
        "/Annots [6 0 R]",
        vec![format!("<< /Type /Annot /P 3 0 R /C [1 0 0] {entries} >>").into_bytes()],
    )
}

/// With no height the pen never moved on, and the line grew until memory ran
/// out. With next to none it took hundreds of thousands of steps.
#[test]
fn a_squiggly_line_without_height_ends() {
    let squiggly = |height: &str| {
        mark(&format!(
            "/Subtype /Squiggly /Rect [72 600 472 {height}] \
/QuadPoints [72 {height} 472 {height} 72 600 472 600]"
        ))
    };
    let usual = drawing_length(&squiggly("614"), false);
    assert!(usual > 2_000, "{usual}");
    for height in ["600", "600.01"] {
        let length = drawing_length(&squiggly(height), false);
        assert!(length < 100_000, "{height}: {length}");
    }
}

#[test]
fn a_cloudy_border_of_no_size_ends() {
    let cloudy = |intensity: &str, width: &str, side: &str| {
        mark(&format!(
            "/Subtype /Square /Rect [72 100 {side} 700] /BS << /W {width} >> \
/BE << /S /C /I {intensity} >>"
        ))
    };
    let usual = drawing_length(&cloudy("1", "1", "472"), false);
    assert!(usual > 2_000, "{usual}");
    for (intensity, width, side) in [("0.00001", "0", "472"), ("0.00001", "0", "9000000")] {
        let length = drawing_length(&cloudy(intensity, width, side), false);
        assert!(length < 40_000_000, "{intensity} {side}: {length}");
    }
    let short_side_after_long = mark(
        "/Subtype /Polygon /Rect [72 100 472 700] /BS << /W 0 >> \
/Vertices [72 100 34000000000 100 34000000000 200] /BE << /S /C /I 0.00001 >>",
    );
    let length = drawing_length(&short_side_after_long, false);
    assert!(length < 40_000_000, "polygon: {length}");
}

/// A field said to hold up to two billion letters, one to a box.
#[test]
fn a_field_with_more_boxes_than_fit_draws_none() {
    let comb = |most: i32| {
        one_page(
            "/AcroForm << /Fields [6 0 R] /DR << /Font << /Helv 5 0 R >> >> >>",
            "/Annots [6 0 R]",
            vec![
                format!(
                    "<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 16777216 /T (code) /V (AB) \
/DA (/Helv 12 Tf 0 g) /MaxLen {most} /MK << /BC [0 0 0] >> /P 3 0 R \
/Rect [72 600 272 620] >>"
                )
                .into_bytes(),
            ],
        )
    };
    let [eight, many, most] = [8, 100_000, i32::MAX].map(|n| drawing_length(&comb(n), true));
    assert!(eight > many && many < 1_000, "{eight} {many}");
    assert!(most < 1_000, "{most}");
}

/// A color of thirty inks looked up in a table with one entry. Each ink
/// doubled the work, for the same answer.
#[test]
fn a_color_table_with_thirty_inputs_is_read_once() {
    let inks: String = (0..30).map(|n| format!("/Ink{n} ")).collect();
    let page = format!(
        "/CS0 cs {} scn 100 100 200 200 re f",
        "0.5 ".repeat(30).trim_end()
    );
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        PAGES.to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources \
<< /ColorSpace << /CS0 [/DeviceN [{inks}] /DeviceRGB 5 0 R] >> >> >>"
        )
        .into_bytes(),
        stream_object("", page.as_bytes()),
        stream_object(
            &format!(
                "/FunctionType 0 /Domain [{}] /Range [0 1 0 1 0 1] /Size [{}] /BitsPerSample 8",
                "0 1 ".repeat(30),
                "1 ".repeat(30)
            ),
            &[255, 0, 0],
        ),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let display = document.display(0).unwrap();
    assert_eq!(&render_pixel(&*display, 200, 600)[..3], &[255, 0, 0]);
}

/// A name written into a field whose parents and children go around in a ring.
#[test]
fn a_field_that_is_its_own_ancestor_still_takes_a_grade() {
    let bytes = one_page(
        "/AcroForm << /Fields [6 0 R] /DR << /Font << /Helv 5 0 R >> >> >>",
        "/Annots [6 0 R]",
        vec![
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /DA (/Helv 12 Tf 0 g) \
/P 3 0 R /Rect [72 600 272 620] /Kids [7 0 R] >>"
                .to_vec(),
            b"<< /Parent 7 0 R /Kids [6 0 R 7 0 R] >>".to_vec(),
        ],
    );
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "ring.pdf", &bytes);
    set_field(&handle, 0, "grade", "A-");
    save_handle(&handle, &path);
    let (reopened, ..) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(cove_fields(&reopened, 0)[0].1, "A-");
}

/// Bookmarks inside bookmarks. Those too deep for any reader are left out,
/// and the rest stay.
#[test]
fn bookmarks_nested_past_any_use_are_cut_off_and_the_rest_kept() {
    fn depth(items: &[OutlineItem]) -> usize {
        items
            .iter()
            .map(|item| 1 + depth(&item.children))
            .max()
            .unwrap_or(0)
    }
    let nested = |levels: usize| {
        let mut extra = vec![format!("<< /First 7 0 R /Last {} 0 R >>", levels + 7).into_bytes()];
        extra.extend((0..levels).map(|level| {
            let at = level + 7;
            let next = if level == 0 {
                format!("/Next {} 0 R", levels + 7)
            } else {
                String::new()
            };
            let down = if level + 1 < levels {
                format!("/First {0} 0 R /Last {0} 0 R", at + 1)
            } else {
                String::new()
            };
            format!(
                "<< /Title (Level {level}) /Parent {} 0 R {next} {down} /Dest [3 0 R /Fit] >>",
                at - 1
            )
            .into_bytes()
        }));
        extra.push(b"<< /Title (Last) /Parent 6 0 R /Prev 7 0 R /Dest [3 0 R /Fit] >>".to_vec());
        let (_dir, document) = open_doc(&one_page("/Outlines 6 0 R", "", extra));
        let outline = document.outline().unwrap();
        assert_eq!(outline.last().unwrap().title, "Last");
        depth(&outline)
    };
    assert_eq!([nested(40), nested(400), nested(5_000)], [40, 128, 128]);
}

/// Marks written straight into the page's list have no numbers of their own.
/// Flattened, each was drawn as the last one.
#[test]
fn flattened_marks_without_numbers_keep_their_own_pictures() {
    let colors = ["1 0 0", "0 1 0", "0 0 1"];
    let marks: String = (0..3)
        .map(|n| {
            let x = 100 + 100 * n;
            format!(
                "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [{x} 100 {} 150] \
/AP << /N {} 0 R >> >> ",
                x + 50,
                6 + n
            )
        })
        .collect();
    let looks = colors.map(|color| {
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 50 50]",
            format!("{color} rg 0 0 50 50 re f").as_bytes(),
        )
    });
    let bytes = one_page("", &format!("/Annots [{marks}]"), looks.to_vec());
    let dir = tempfile::tempdir().unwrap();
    let (handle, ..) = open_handle(&dir, "marks.pdf", &bytes);
    let flat = dir.path().join("flat.pdf");
    let options = ExportOptions {
        marks: Marks::Flatten,
        ..Default::default()
    };
    export_handle(&handle, options, &flat);

    let document = MupdfEngine.open(&flat).unwrap();
    assert!(document.annotations(0).unwrap().is_empty());
    let display = document.display(0).unwrap();
    assert_eq!(page_text(&*display), "found");
    let shown = [125, 225, 325].map(|x| render_pixel(&*display, x, 667)[..3].to_vec());
    assert_eq!(shown, [[255, 0, 0], [0, 255, 0], [0, 0, 255]]);
}
