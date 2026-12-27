//! Files that lie about how large something is, or nest past any real use
//! (CVE-2026-3308, CVE-2026-7233 and later faults, see `vendor/PATCHES.md`).

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(
    unsafe_code,
    reason = "Calls raw mupdf-sys C APIs that Cove reaches only through PDFs"
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, stream_object};
use harness::{open_doc, page_text, render_pixel};
use mupdf_sys::{
    fz_context, fz_drop_buffer, fz_drop_context, fz_drop_stream, fz_open_memory, fz_stream,
    fz_unpack_stream, mupdf_new_base_context, pdf_document, pdf_drop_document,
    pdf_load_stream_number, pdf_open_document_with_stream, pdf_subset_fonts,
};
use std::ptr::null;

fn with_context<T>(work: impl FnOnce(*mut fz_context) -> T) -> T {
    // SAFETY: one context on this thread, dropped after its last use.
    unsafe {
        let ctx = mupdf_new_base_context();
        assert!(!ctx.is_null(), "a MuPDF context");
        let found = work(ctx);
        fz_drop_context(ctx);
        found
    }
}

/// The first byte of the row, or -1 when the picture ends before the row does.
///
/// SAFETY: both pointers are live.
unsafe fn first_byte(ctx: *mut fz_context, stream: *mut fz_stream) -> i32 {
    unsafe { ((*stream).next.unwrap())(ctx, stream, 1) }
}

/// A row of 536,870,913 gray samples with room for transparency. Its length in
/// bits is eight more than 32 bits can hold, so it used to pass for one byte.
#[test]
fn a_row_too_wide_for_32_bits_needs_all_of_its_bytes() {
    let width = (1 << 29) + 1;
    let first = with_context(|ctx| unsafe {
        // SAFETY: the byte outlives both streams. The size is valid, so
        // nothing here can fail and leave this frame.
        let source = fz_open_memory(ctx, [7].as_ptr(), 1);
        let rows = fz_unpack_stream(ctx, source, 8, width, 1, 1, 0, 1, 0);
        let first = first_byte(ctx, rows);
        fz_drop_stream(ctx, rows);
        fz_drop_stream(ctx, source);
        first
    });
    assert_eq!(first, -1, "one byte was taken for the whole row");
}

/// A picture on the page and one written among the page's own commands, each
/// larger than any computer can hold. The words around them still show.
#[test]
fn a_page_with_impossible_pictures_still_shows_its_words() {
    const MOST: i32 = i32::MAX;
    let page = format!(
        "BT /F1 14 Tf 72 700 Td (before) Tj ET\n/Im Do\n\
BI /W {MOST} /H {MOST} /BPC 16 /CS /CMYK ID x\nEI\n\
BI /W {MOST} /H 2 /BPC 8 /CS /G ID x\nEI\n\
BT /F1 14 Tf 72 600 Td (after) Tj ET\n"
    );
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> /XObject << /Im 6 0 R >> >> >>"
            .to_vec(),
        stream_object("", page.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {MOST} /Height {MOST} \
/BitsPerComponent 16 /ColorSpace /DeviceCMYK"
            ),
            b"x",
        ),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let shown = page_text(&*document.display(0).unwrap());
    assert!(shown.contains("before"), "{shown}");
}

/// A font with one letter shape in each of two glyphs. The last table, the
/// glyphs, says it goes on for `missing` bytes more than the file has.
fn compact_font(missing: u8) -> Vec<u8> {
    let table = |parts: &[&[u8]]| {
        let mut out = vec![0, parts.len() as u8, 1, 1];
        let mut end = 1;
        for part in parts {
            end += part.len() as u8;
            out.push(end);
        }
        out.extend(parts.concat());
        out
    };
    let whole = |number: usize| [28, 0, number as u8];
    let private = [139, 20]; // defaultWidthX 0
    let top = |private_at: usize, glyphs_at: usize| {
        let mut top = Vec::new();
        top.extend(whole(glyphs_at));
        top.push(17);
        top.extend(whole(private.len()));
        top.extend(whole(private_at));
        top.push(18);
        top
    };
    let head = |private_at, glyphs_at| {
        let mut out = vec![1, 0, 4, 1];
        out.extend(table(&[b"Cut"]));
        out.extend(table(&[&top(private_at, glyphs_at)]));
        out.extend([0, 0, 0, 0]); // no strings, no shared outlines
        out
    };
    let private_at = head(0, 0).len();
    let mut font = head(private_at, private_at + private.len());
    font.extend(private);
    // 100 100 rmoveto 100 hlineto endchar
    let glyph: &[u8] = &[239, 239, 21, 239, 6, 14];
    let mut glyphs = table(&[glyph, glyph]);
    glyphs[5] += missing;
    font.extend(glyphs);
    font
}

/// The page's font once unused letters have been left out.
fn font_after_leaving_letters_out(font: &[u8]) -> Vec<u8> {
    const FONT: i32 = 8;
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"BT /F1 14 Tf 72 700 Td <0001> Tj ET"),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /Cut /Encoding /Identity-H \
/DescendantFonts [6 0 R] >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Cut /FontDescriptor 7 0 R \
/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>"
            .to_vec(),
        b"<< /Type /FontDescriptor /FontName /Cut /Flags 4 /FontBBox [0 0 500 500] \
/ItalicAngle 0 /Ascent 500 /Descent 0 /CapHeight 500 /StemV 80 /FontFile3 8 0 R >>"
            .to_vec(),
        stream_object("/Subtype /CIDFontType0C", font),
    ]);
    // SAFETY: the document reads `bytes`, which outlive it. Leaving letters
    // out keeps its own errors, and the font's stream is always there.
    with_context(|ctx| unsafe {
        let file = fz_open_memory(ctx, bytes.as_ptr(), bytes.len());
        let document: *mut pdf_document = pdf_open_document_with_stream(ctx, file);
        pdf_subset_fonts(ctx, document, 0, null());
        let data = pdf_load_stream_number(ctx, document, FONT);
        let after = std::slice::from_raw_parts((*data).data, (*data).len).to_vec();
        fz_drop_buffer(ctx, data);
        pdf_drop_document(ctx, document);
        fz_drop_stream(ctx, file);
        after
    })
}

#[test]
fn a_font_cut_off_inside_its_last_table_is_left_alone() {
    let whole = compact_font(0);
    assert_ne!(font_after_leaving_letters_out(&whole), whole);
    // Four bytes short: the table still ends before the length of the file.
    let cut = compact_font(4);
    assert_eq!(font_after_leaving_letters_out(&cut), cut);
}

/// A JPEG header with two samples a pixel, and a color profile for one.
/// Reading it made room for one and wrote both.
#[test]
fn a_photo_whose_colors_do_not_fit_its_profile_is_refused() {
    let profile: Vec<u8> =
        include_str!("../../../vendor/mupdf-sys/mupdf/source/fitz/icc/gray.icc.h")
            .split([',', '\n'])
            .filter_map(|byte| u8::from_str_radix(byte.trim().strip_prefix("0x")?, 16).ok())
            .collect();
    let photo = |samples: u8| {
        let mut out = vec![0xff, 0xd8];
        let mut part = |marker: u8, body: &[u8]| {
            out.extend([0xff, marker]);
            out.extend((body.len() as u16 + 2).to_be_bytes());
            out.extend(body);
        };
        part(0xe2, &[b"ICC_PROFILE\0\x01\x01", &*profile].concat());
        let mut frame = vec![8, 0, 8, 0, 8, samples];
        let mut scan = vec![samples];
        for id in 1..=samples {
            frame.extend([id, 0x11, 0]);
            scan.extend([id, 0]);
        }
        scan.extend([0, 63, 0]);
        part(0xc0, &frame);
        part(0xda, &scan);
        out
    };
    assert_eq!(mupdf::Image::from_bytes(&photo(1)).unwrap().n(), 1);
    let refused = mupdf::Image::from_bytes(&photo(2))
        .err()
        .map(|e| e.to_string());
    assert!(
        refused
            .as_ref()
            .is_some_and(|why| why.contains("does not match")),
        "{refused:?}"
    );
}

/// One page under `levels` groups of pages, each inside the one before.
fn nested_pages(levels: usize) -> Vec<u8> {
    let page = levels + 2;
    let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    objects.extend((2..page).map(|at| {
        let parent = if at > 2 {
            format!("/Parent {} 0 R", at - 1)
        } else {
            String::new()
        };
        format!(
            "<< /Type /Pages /Kids [{} 0 R] /Count 1 {parent} >>",
            at + 1
        )
        .into_bytes()
    }));
    objects.push(
        format!(
            "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
/Resources << /Font << /F1 {} 0 R >> >> >>",
            page - 1,
            page + 1,
            page + 2
        )
        .into_bytes(),
    );
    objects.push(stream_object("", b"BT /F1 14 Tf 72 700 Td (found) Tj ET"));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    assemble_pdf(&objects)
}

/// Each level used to be a call inside the last, until the stack ran out.
#[test]
fn a_page_buried_under_fifty_thousand_groups_still_opens() {
    for levels in [3, 300, 50_000] {
        let (_dir, document) = open_doc(&nested_pages(levels));
        assert_eq!(document.page_count().unwrap(), 1);
        let shown = page_text(&*document.display(0).unwrap());
        assert_eq!(shown, "found", "{levels} levels");
    }
}

/// A group of pages that holds itself, written so that its count looks right.
#[test]
fn a_page_tree_that_holds_itself_is_refused() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Pages /Kids [2 0 R] /Count 1 /Parent 2 0 R >>".to_vec(),
    ]);
    let (_dir, document) = open_doc(&bytes);
    assert!(document.display(0).is_err());
}

/// A half-clear blend whose own area is smaller than the shape it fills. Its
/// background was painted past the end of a layer only as big as that area.
#[test]
fn a_blends_background_stays_inside_its_area() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << \
/ExtGState << /Half << /ca 0.5 >> >> /Pattern << /Blend << /PatternType 2 /Shading << \
/ShadingType 2 /ColorSpace /DeviceRGB /BBox [80 80 120 120] /Background [1 0 0] \
/Coords [80 0 90 0] /Function << /FunctionType 2 /Domain [0 1] /N 1 /C0 [0 0 1] /C1 [0 0 1] >> \
>> >> >> >> >>"
            .to_vec(),
        stream_object("", b"/Half gs /Pattern cs /Blend scn 10 10 180 180 re f"),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let page = document.display(0).unwrap();
    let at = |x, y| render_pixel(&*page, x, y);
    assert_eq!(at(40, 100), [255, 255, 255, 255], "outside the blend");
    let [red, green, blue, _] = at(110, 100);
    assert!(red > 250 && (120..136).contains(&green) && (120..136).contains(&blue));
    let [red, _, blue, _] = at(85, 100);
    assert!(blue > 250 && (120..136).contains(&red));
}

/// One colored letter, on the page and again inside a gray group. The page's
/// three samples a pixel were handed to the group, which has room for one.
#[test]
fn a_colored_letter_is_drawn_afresh_for_a_group_with_other_colors() {
    let letter = b"BT /F1 40 Tf 1 0 0 1 20 20 Tm (a) Tj ET";
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << \
/Font << /F1 5 0 R >> /XObject << /Gray 7 0 R >> >> >>"
            .to_vec(),
        stream_object(
            "",
            &[&letter[..], b" q 1 0 0 1 100 0 cm /Gray Do Q"].concat(),
        ),
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
/CharProcs << /a 6 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> \
/FirstChar 97 /LastChar 97 /Widths [1] /Resources << >> >>"
            .to_vec(),
        stream_object("", b"1 0 d0 1 0 0 rg 0 0 1 1 re f"),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] \
/Group << /S /Transparency /CS /DeviceGray /I true >> /Resources << /Font << /F1 5 0 R >> >>",
            letter,
        ),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let page = document.display(0).unwrap();
    let at = |x, y| render_pixel(&*page, x, y);
    assert_eq!(at(40, 60), [255, 0, 0, 255], "on the page");
    let [red, green, blue, _] = at(140, 60);
    assert!(
        red == green && green == blue && red < 200,
        "{red} {green} {blue}"
    );
}
