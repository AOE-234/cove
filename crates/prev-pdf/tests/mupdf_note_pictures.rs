//! Pictures inside a PDF's text notes, made to be read or written outside
//! their room, and what else MuPDF's drawing did wrong with odd sizes or many
//! threads (see `vendor/PATCHES.md`).

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(
    unsafe_code,
    reason = "Calls raw mupdf-sys C APIs that Cove reaches only through PDFs"
)]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, stream_object};
use harness::{open_doc, page_text};
use mupdf::Image;
use mupdf_sys::{
    fz_clone_context, fz_context, fz_drop_buffer, fz_drop_context, fz_drop_font, fz_grow_buffer,
    fz_new_base14_font, fz_new_buffer_from_copied_data, fz_trim_buffer, mupdf_new_base_context,
};
use prev_pdf::geometry::PixelRect;
use std::sync::Barrier;
use std::time::{Duration, Instant};

fn decoded(file: &[u8]) -> Result<Vec<u8>, mupdf::Error> {
    Ok(Image::from_bytes(file)?.to_pixmap()?.samples().to_vec())
}

/// A PNG of gray (type 0) or RGB (type 2) pixels, 8 bits a sample.
fn png(width: u32, height: u32, kind: u8, interlaced: bool, rows: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(name);
        out.extend(data);
        out.extend([0; 4]); // MuPDF leaves the checksum alone.
    };
    let mut head = [width.to_be_bytes(), height.to_be_bytes()].concat();
    head.extend([8, kind, 0, 0, u8::from(interlaced)]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &Image::deflate(rows).unwrap());
    chunk(b"IEND", b"");
    out
}

/// A one-sample TIFF whose only picture data is a few zeros.
fn tiff(tags: &[(u16, u32)]) -> Vec<u8> {
    let mut tags = tags.to_vec();
    let data = 8 + 2 + 12 * (tags.len() as u32 + 2) + 4;
    tags.extend([(259, 32773), (277, 1)]); // runs of the same byte, one sample
    tags.sort_unstable();
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend((tags.len() as u16).to_le_bytes());
    for (tag, value) in tags {
        // The table of colors is six 16-bit numbers written after the tags.
        let (kind, count, value) = if tag == 320 {
            (3_u16, 6_u32, data)
        } else {
            (4, 1, value)
        };
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 4 + 64]);
    out
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes
        .chunks(3)
        .flat_map(|part| {
            let at = |n| u32::from(*part.get(n).unwrap_or(&0));
            let bits = at(0) << 16 | at(1) << 8 | at(2);
            (0..4).map(move |n| match n <= part.len() {
                true => LETTERS[(bits >> (18 - 6 * n) & 63) as usize] as char,
                false => '=',
            })
        })
        .collect()
}

fn page(contents: &[u8], entries: &str) -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> {entries} >>"
        )
        .into_bytes(),
        stream_object("", contents),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ])
}

/// The page's words, and how many of its dots are red.
fn shown(bytes: &[u8]) -> (String, usize) {
    let (_dir, document) = open_doc(bytes);
    let display = document.display(0).unwrap();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 612,
        height: 792,
    };
    let drawn = display.render(1.0, area).unwrap();
    let red = drawn.pixels.chunks(4).filter(|p| p[..3] == [255, 0, 0]);
    (page_text(&*display), red.count())
}

/// A text note with this file in it as a picture, said to be a PNG.
fn note_with(picture: &[u8]) -> (String, usize) {
    let note = format!(
        "/Annots [<< /Type /Annot /Subtype /FreeText /Rect [72 400 372 600] \
/DA (/Helv 12 Tf 0 g) /Contents (words) /RC (<body><p>words</p>\
<p><img src=\"data:image/png;base64,{}\"/></p></body>) >>]",
        base64(picture)
    );
    shown(&page(b"BT /F1 14 Tf 72 700 Td (found) Tj ET", &note))
}

/// The words in a file, not its label, choose what reads it. A note asked for
/// readers no PDF needs, as its page opened.
#[test]
fn a_note_shows_an_everyday_picture_and_no_other_kind() {
    let red = [255, 0, 0].repeat(40);
    let rows = [&[0], &red[..]].concat().repeat(40);
    let (words, dots) = note_with(&png(40, 40, 2, false, &rows));
    assert!(words.contains("found") && dots > 500, "{words} {dots}");

    let other = [b"P6 40 40 255\n", &red.repeat(40)[..]].concat();
    assert_eq!(decoded(&other).unwrap(), red.repeat(40));
    for file in [&other[..], b"P7", b""] {
        let (words, dots) = note_with(file);
        assert!(words.contains("found") && dots == 0, "{words} {dots}");
    }
}

/// Each of these has a row or a tile whose size does not fit in 32 bits, and
/// used to be given a few bytes instead.
#[test]
fn a_tiff_with_an_impossible_row_or_tile_is_refused() {
    let palette = tiff(&[
        (256, 715_827_883),
        (257, 1),
        (258, 1),
        (262, 3),
        (273, 8),
        (278, 1),
        (279, 8),
        (320, 0),
    ]);
    let tile = |bits, width, height| {
        tiff(&[
            (256, 16),
            (257, 16),
            (258, bits),
            (262, 1),
            (322, width),
            (323, height),
            (324, 8),
            (325, 8),
        ])
    };
    let wide = tile(16, 268_435_472, 16);
    let tall = tile(8, 16, 268_435_472);
    for (file, name) in [(palette, "palette"), (wide, "wide"), (tall, "tall")] {
        let refused = decoded(&file).unwrap_err().to_string();
        assert!(refused.contains("too large"), "{name}: {refused}");
    }
}

/// Nine dots a row take two bytes. MuPDF moved on a byte after every dot.
#[test]
fn packed_dots_are_read_a_row_at_a_time() {
    let head = b"P7\nWIDTH 9\nHEIGHT 2\nDEPTH 1\nMAXVAL 1\nTUPLTYPE BLACKANDWHITE\nENDHDR\n";
    let whole = [&head[..], &[0b0101_0101, 0, 0xff, 0x80]].concat();
    let first = [255, 0, 255, 0, 255, 0, 255, 0, 255];
    assert_eq!(decoded(&whole).unwrap(), [first, [0; 9]].concat());
    let cut = decoded(&whole[..whole.len() - 2]).unwrap_err().to_string();
    assert!(cut.contains("truncated"), "{cut}");
}

#[test]
fn an_interlaced_png_still_shows_every_dot() {
    // Each row of each of the five passes that a 3 by 3 picture has.
    let rows = [
        &[0, 1][..],
        &[0, 3],
        &[0, 7, 9],
        &[0, 2],
        &[0, 8],
        &[0, 4, 5, 6],
    ];
    let file = png(3, 3, 0, true, &rows.concat());
    assert_eq!(decoded(&file).unwrap(), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

/// A round end was drawn in as many steps as its width asked for: here, two
/// billion.
#[test]
fn a_line_of_any_width_with_round_ends_is_drawn() {
    let begun = Instant::now();
    let (words, _) = shown(&page(
        b"BT /F1 14 Tf 72 700 Td (found) Tj ET\n1 J 1e30 w 0 0 m 1 1 l S 5 5 m 5 5 l S",
        "",
    ));
    assert_eq!(words, "found");
    assert!(begun.elapsed() < Duration::from_secs(5));
}

/// The room for one byte grew by half a byte, which is none, and the next
/// byte was written past it.
#[test]
fn a_buffer_of_one_byte_grows() {
    // SAFETY: one context on this thread, dropped after its last use.
    // Nothing here fails unless memory runs out.
    let room = unsafe {
        let ctx = mupdf_new_base_context();
        let buffer = fz_new_buffer_from_copied_data(ctx, [7].as_ptr(), 1);
        fz_trim_buffer(ctx, buffer);
        fz_grow_buffer(ctx, buffer);
        let room = (*buffer).cap;
        fz_drop_buffer(ctx, buffer);
        fz_drop_context(ctx);
        room
    };
    assert!(room > 1, "{room}");
}

/// Two threads that both needed a font first each kept their own, and one
/// was never let go.
#[test]
fn threads_that_load_a_font_at_once_share_it() {
    struct Shared(*mut fz_context);
    // SAFETY: each thread works on its own clone of the context, as Cove's do.
    unsafe impl Send for Shared {}
    for _ in 0..40 {
        // SAFETY: every clone and font is dropped before the context.
        unsafe {
            let ctx = mupdf_new_base_context();
            let start = Barrier::new(8);
            let fonts = std::thread::scope(|scope| {
                let load = |own: Shared| {
                    let start = &start;
                    scope.spawn(move || {
                        let own = own;
                        start.wait();
                        let font = fz_new_base14_font(own.0, c"Times-Roman".as_ptr());
                        fz_drop_font(own.0, font); // The context keeps it.
                        fz_drop_context(own.0);
                        font.addr()
                    })
                };
                let threads: Vec<_> = (0..8)
                    .map(|_| load(Shared(fz_clone_context(ctx))))
                    .collect();
                threads
                    .into_iter()
                    .map(|t| t.join().unwrap())
                    .collect::<Vec<_>>()
            });
            fz_drop_context(ctx);
            assert!(fonts.iter().all(|font| *font == fonts[0]), "{fonts:x?}");
        }
    }
}
