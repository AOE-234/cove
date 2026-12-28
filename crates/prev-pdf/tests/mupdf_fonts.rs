//! Fonts whose numbers do not fit any real font, and one that stands in for a
//! font that is missing (see `vendor/PATCHES.md`).

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(
    unsafe_code,
    reason = "Reads what MuPDF keeps for a font, which Cove never sees"
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, stream_object};
use harness::{open_doc, page_text, render_page};
use mupdf_sys::{
    fz_drop_context, fz_drop_stream, fz_open_memory, mupdf_new_base_context, pdf_drop_document,
    pdf_drop_font, pdf_drop_obj, pdf_font_desc, pdf_load_font, pdf_load_object,
    pdf_open_document_with_stream,
};
use std::ptr::null_mut;

const FONT: i32 = 5;

/// A page reading "Ab" in a Mac font that is embedded whole. `codes` says which
/// letter each code stands for, `widths` goes with the font, `list` is 10 0 R.
fn font_page(codes: &str, widths: &str, list: &str) -> Vec<u8> {
    let font = std::fs::read("/System/Library/Fonts/Supplemental/Arial.ttf").unwrap();
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"BT /F1 40 Tf 20 30 Td (Ab) Tj ET"),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /Arial /Encoding 9 0 R \
/DescendantFonts [6 0 R] >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Arial /FontDescriptor 7 0 R \
/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> {widths} >>"
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /Arial /Flags 4 /FontFile2 8 0 R >>".to_vec(),
        stream_object("", &font),
        stream_object(
            "/Type /CMap /CMapName /Own",
            format!(
                "begincmap /CMapName /Own def 1 begincodespacerange <00> <ff> endcodespacerange \
2 begincidrange <41> <5a> 36 <61> <7a> 68 endcidrange {codes} endcmap"
            )
            .as_bytes(),
        ),
        list.as_bytes().to_vec(),
    ])
}

/// What `look` finds in the font of the page once it is loaded.
fn loaded<T>(bytes: &[u8], look: impl FnOnce(&pdf_font_desc) -> T) -> T {
    // SAFETY: the document reads `bytes`, which outlive it. The font is there
    // and whole, so none of the calls fails, and all is dropped after its use.
    unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null(), "a MuPDF context");
        let file = fz_open_memory(ctx, bytes.as_ptr(), bytes.len());
        let document = pdf_open_document_with_stream(ctx, file);
        let dict = pdf_load_object(ctx, document, FONT);
        let font = pdf_load_font(ctx, document, null_mut(), dict);
        let found = look(&*font);
        pdf_drop_font(ctx, font);
        pdf_drop_obj(ctx, dict);
        pdf_drop_document(ctx, document);
        fz_drop_stream(ctx, file);
        fz_drop_context(ctx);
        found
    }
}

#[test]
fn a_font_with_a_width_for_each_of_its_65536_letters_keeps_them_all() {
    let every: String = (0..65_536).map(|code| format!("{} ", code % 999)).collect();
    let last = loaded(
        &font_page("", &format!("/W [0 [{every}]]"), "null"),
        |font| {
            // SAFETY: there are as many ranges as it says.
            let across = unsafe { std::slice::from_raw_parts(font.hmtx, font.hmtx_len as usize) };
            assert_eq!(across.len(), 65_536);
            let last = across.last().unwrap();
            (last.lo, last.hi, last.w)
        },
    );
    assert_eq!(last, (65_535, 65_535, 65_535 % 999));
}

/// The font that stands in is one for all files. Drawing leaves out what only
/// text needs, and search then found nothing.
#[test]
fn text_in_a_missing_font_is_found_after_the_page_was_drawn() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
/Resources << >> >>"
            .to_vec(),
        stream_object("", b"BT /Nope 40 Tf 20 30 Td (abc) Tj ET"),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let drawn = || render_page(&bytes, 200, 100);
    let text = || page_text(&*document.display(0).unwrap());
    let page = mupdf::pdf::PdfDocument::from_static(bytes.clone().leak()).unwrap();
    let page = page.load_page(0).unwrap();
    let only_drawn = || {
        let drawn = prev_pdf::banded::draw_page(&page, &mupdf::Matrix::IDENTITY).unwrap();
        drawn.strips.concat()
    };

    let first = only_drawn();
    assert!(first.iter().any(|ink| *ink < 40));
    assert_eq!(text(), "abc");
    let shown = drawn();
    assert!(shown.iter().any(|pixel| pixel[0] < 40));
    assert!(first == only_drawn());
    assert_eq!(text(), "abc");
}
