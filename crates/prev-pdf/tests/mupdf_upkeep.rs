//! Faults of MuPDF's own that Cove's copy corrects (see `vendor/PATCHES.md`).

#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#![allow(unsafe_code, reason = "Asks macOS how much memory is in use")]

mod common;
#[path = "common/harness.rs"]
mod harness;

use common::{assemble_pdf, stream_object};
use harness::{open_doc, render_pixel};
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;

/// More than a hundred entries make MuPDF sort a dictionary once it is
/// changed. It then lost the last one.
#[test]
fn the_last_of_more_than_a_hundred_entries_is_still_found() {
    let filler: String = (0..120).map(|n| format!("/A{n:03} {n} ")).collect();
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< {filler} /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /UserUnit 2 >>")
            .into_bytes(),
    ]);
    let (_dir, mut document) = open_doc(&bytes);
    let before = document.page_size(0).unwrap();
    assert_eq!((before.width, before.height), (600., 800.));
    document.rotate_page(0, 1).unwrap();
    let after = document.page_size(0).unwrap();
    assert_eq!((after.width, after.height), (800., 600.));
}

/// Letters made of drawings, filled and outlined with a pattern. The
/// outline's pattern was looked up in the wrong place, past the end.
#[test]
fn a_drawn_letter_shows_its_pattern_fill_and_outline() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << \
/Font << /F1 5 0 R >> /Pattern << /Red 7 0 R /Blue 8 0 R >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"q q q q q q /Pattern cs /Red scn /Pattern CS /Blue SCN \
BT /F1 100 Tf 50 50 Td (a) Tj ET Q Q Q Q Q Q",
        ),
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
/CharProcs << /a 6 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> \
/FirstChar 97 /LastChar 97 /Widths [1] /Resources << >> >>"
            .to_vec(),
        stream_object("", b"1 0 d0 0.2 w 0.1 0.1 0.8 0.8 re B"),
        stream_object(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] \
/XStep 9 /YStep 9 /Resources << >>",
            b"1 0 0 rg 0 0 9 9 re f",
        ),
        stream_object(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] \
/XStep 9 /YStep 9 /Resources << >>",
            b"0 0 1 rg 0 0 9 9 re f",
        ),
    ]);
    let (_dir, document) = open_doc(&bytes);
    let page = document.display(0).unwrap();
    let at = |x, y| render_pixel(&*page, x, y);
    assert_eq!(at(100, 100), [255, 0, 0, 255]);
    assert_eq!(at(60, 100), [0, 0, 255, 255]);
}

/// Bytes the whole program holds.
fn in_use() -> usize {
    #[repr(C)]
    struct Statistics {
        total: usize,
        chunks_used: usize,
        bytes_used: usize,
        chunks_free: usize,
        bytes_free: usize,
    }
    unsafe extern "C" {
        fn mstats() -> Statistics;
    }
    // SAFETY: a macOS call that takes nothing and returns five numbers.
    unsafe { mstats() }.bytes_used
}

/// Every picture a redaction left alone stayed in memory until Cove quit.
#[test]
fn a_picture_that_redaction_leaves_alone_is_let_go() {
    const SIDE: usize = 1000;
    let mut random = 1_u32;
    let pixels: Vec<u8> = std::iter::repeat_with(|| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 24) as u8
    })
    .take(SIDE * SIDE * 3)
    .collect();
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 600] /Contents 4 0 R \
/Resources << /XObject << /Im 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"q 200 0 0 200 20 20 cm /Im Do Q"),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {SIDE} /Height {SIDE} \
/BitsPerComponent 8 /ColorSpace /DeviceRGB"
            ),
            &pixels,
        ),
    ]);
    let redact = || {
        let mut document = MupdfEngine.open_bytes(&bytes).unwrap();
        let mark = Annotation::new("mark", Kind::Redact, Rect::new(400., 20., 500., 60.));
        document.add_annotation(0, &mark, None).unwrap();
        assert_eq!(document.apply_redactions().unwrap(), 1);
    };
    redact();
    let before = in_use();
    for _ in 0..8 {
        redact();
    }
    let kept = in_use().saturating_sub(before);
    assert!(kept < pixels.len(), "{kept} bytes stayed behind");
}
