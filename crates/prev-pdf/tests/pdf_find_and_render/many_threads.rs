//! Cove draws a page's tiles on many threads at once. They share MuPDF's
//! letters and decoded scans, so each tile must still come out exactly as
//! it does on its own (`vendor/PATCHES.md`).

use crate::common::{assemble_pdf, stream_object};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, Ordering};

use prev_pdf::engine::{Engine, PageDisplay, page_pixels};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;

const SCAN_420: &[u8] = include_bytes!("../common/scan-420.jpg");
const SCAN_444: &[u8] = include_bytes!("../common/scan-444.jpg");
/// Pixels of the pictures above, along and down.
const SCAN: (u32, u32) = (170, 130);

fn scan_object(jpeg: &[u8]) -> Vec<u8> {
    let (width, height) = SCAN;
    stream_object(
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"
        ),
        jpeg,
    )
}

/// A scan under type in three fonts, and letters drawn by the PDF itself,
/// which MuPDF forgets whenever any PDF closes.
fn busy_page() -> Vec<u8> {
    let mut content = String::from("q 500 0 0 380 50 380 cm /Scan Do Q BT\n");
    for line in 0..60 {
        let font = ["Helv", "Tim", "Own"][line % 3];
        let size = 7 + line % 9;
        content += &format!(
            "/{font} {size} Tf 1 0 0 1 40 {} Tm (aa bab abacab{line} aa) Tj\n",
            770 - line * 12
        );
    }
    content += "ET";
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << \
         /XObject << /Scan 5 0 R >> /Font << \
         /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> \
         /Tim << /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >> /Own 6 0 R >> >> >>"
            .to_vec(),
        stream_object("", content.as_bytes()),
        scan_object(SCAN_420),
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 750 750] \
         /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 98 /Widths [900 900] \
         /Encoding << /Type /Encoding /Differences [97 /box /corner] >> \
         /CharProcs << /box 7 0 R /corner 8 0 R >> /Resources << >> >>"
            .to_vec(),
        stream_object("", b"900 0 0 0 750 750 d1 0 0 750 750 re f"),
        stream_object("", b"900 0 0 0 750 750 d1 0 0 m 375 750 l 750 0 l f"),
    ])
}

const SCALE: f32 = 2.0;

fn tiles(display: &dyn PageDisplay, scale: f32) -> Vec<PixelRect> {
    let (width, height) = page_pixels(display.size(), scale);
    (0..height)
        .step_by(256)
        .flat_map(|y| {
            (0..width).step_by(256).map(move |x| PixelRect {
                x: x as i32,
                y: y as i32,
                width: 256.min(width - x),
                height: 256.min(height - y),
            })
        })
        .collect()
}

fn draw(display: &dyn PageDisplay, area: PixelRect) -> Vec<u8> {
    display.render_for_display(SCALE, area).unwrap().pixels
}

#[test]
fn many_threads_draw_the_same_pixels_as_one() {
    let bytes = busy_page();
    let open = || MupdfEngine.open_bytes(&bytes).unwrap();
    let document = open();
    let display = document.display(0).unwrap();
    let tiles = tiles(display.as_ref(), SCALE);
    let alone: Vec<_> = tiles.iter().map(|t| draw(display.as_ref(), *t)).collect();
    assert!(
        alone.iter().flatten().any(|byte| *byte < 100),
        "the page has something on it"
    );

    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Another PDF opening and closing empties the shared letters.
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                let other = open();
                draw(other.display(0).unwrap().as_ref(), tiles[0]);
            }
        });
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _stop = Stop(&done);
        for _ in 0..6 {
            // A page just opened: every thread wants the scan and the
            // letters before anything has kept them.
            let document = open();
            let display = document.display(0).unwrap();
            let start = Barrier::new(8);
            std::thread::scope(|scope| {
                for thread in 0..8 {
                    let (display, start, tiles, alone) = (&display, &start, &tiles, &alone);
                    scope.spawn(move || {
                        start.wait();
                        for turn in 0..tiles.len() {
                            let at = (turn + thread * 3) % tiles.len();
                            assert!(
                                draw(display.as_ref(), tiles[at]) == alone[at],
                                "tile {:?} differs on thread {thread}",
                                tiles[at]
                            );
                        }
                    });
                }
            });
        }
    });
}

/// The decoder works on many values at a time on a Mac. The expected sums come
/// from the same library built without that.
#[test]
fn a_scan_keeps_its_exact_pixels() {
    let (width, height) = SCAN;
    let sums = [SCAN_420, SCAN_444].map(|jpeg| {
        let document = MupdfEngine
            .open_bytes(&assemble_pdf(&[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
                     /Contents 4 0 R /Resources << /XObject << /Scan 5 0 R >> >> >>"
                )
                .into_bytes(),
                stream_object(
                    "",
                    format!("{width} 0 0 {height} 0 0 cm /Scan Do").as_bytes(),
                ),
                scan_object(jpeg),
            ]))
            .unwrap();
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let pixels = document
            .display(0)
            .unwrap()
            .render(1.0, area)
            .unwrap()
            .pixels;
        assert_eq!(pixels.len(), (width * height * 4) as usize);
        pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
            (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
        })
    });
    assert_eq!(
        sums,
        [17_100_080_121_765_408_881, 5_606_870_567_751_100_651]
    );
}

/// A screenshot pasted into a document. Its tiles used to decode only their
/// own part and could land a fraction of a pixel away from the same picture
/// in a print or an export, which draw the page in one piece.
#[test]
fn tiles_of_a_picture_match_the_page_drawn_in_one_piece() {
    let (width, height) = (900u32, 1100u32);
    let picture: Vec<u8> = (0..width * height)
        .flat_map(|at| {
            let (x, y) = (at % width, at / width);
            let ink = (x / 3 + y / 5) % 4 == 0;
            [if ink { 20 } else { 240 }, (x / 4) as u8, (y / 5) as u8]
        })
        .collect();
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
          /Resources << /XObject << /Shot 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"540 0 0 700 36 40 cm /Shot Do"),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                 /ColorSpace /DeviceRGB /BitsPerComponent 8"
            ),
            &picture,
        ),
    ]);
    for scale in [0.8, 1.3] {
        let document = MupdfEngine.open_bytes(&bytes).unwrap();
        let display = document.display(0).unwrap();
        let tiles = tiles(display.as_ref(), scale);
        let drawn: Vec<_> = tiles
            .iter()
            .map(|t| display.render_for_display(scale, *t).unwrap().pixels)
            .collect();
        let (width, height) = page_pixels(display.size(), scale);
        let page = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let whole = display.render(scale, page).unwrap().pixels;
        for (tile, drawn) in tiles.iter().zip(drawn) {
            for (row, pixels) in drawn.chunks(tile.width as usize * 4).enumerate() {
                let at = ((tile.y as usize + row) * width as usize + tile.x as usize) * 4;
                assert!(
                    whole[at..at + pixels.len()] == *pixels,
                    "row {row} of {tile:?} at {scale}"
                );
            }
        }
    }
}
