//! Tiling patterns whose cells are turned, tiny, enormous or inside one another.

use mupdf::{Matrix, pdf::PdfDocument};
use prev_pdf::banded::draw_page_with;

use crate::common::{assemble_pdf, stream_object};

/// A 90 by 60 point page filled with the first of the patterns, which are
/// objects 5, 6, 7 ... Each is given as its dictionary entries and its content.
fn pixels(patterns: &[(String, String)]) -> Vec<[u8; 3]> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 60] /Contents 4 0 R \
          /Resources << /Pattern << /P 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"/Pattern cs /P scn 0 0 90 60 re f"),
    ];
    objects.extend(patterns.iter().map(|(entries, content)| {
        let entries = format!("/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 2 {entries}");
        stream_object(&entries, content.as_bytes())
    }));
    let doc = PdfDocument::from_bytes(&assemble_pdf(&objects)).unwrap();
    let page = doc.load_page(0).unwrap();
    let picture = draw_page_with(&page, &Matrix::IDENTITY, 1).unwrap();
    picture.strips[0].as_chunks().0.to_vec()
}

fn cell(matrix: &str, resources: &str) -> String {
    format!(
        "/BBox [-12 -70 88 30] /XStep 100 /YStep 100 /Matrix [{matrix}] /Resources << {resources} >>"
    )
}

fn assert_all_near(pixels: &[[u8; 3]], color: [u8; 3], by: u8) {
    assert_eq!(pixels.len(), 90 * 60);
    let far = |p: &&[u8; 3]| p.iter().zip(color).any(|(a, b)| a.abs_diff(b) > by);
    assert_eq!(
        pixels.iter().find(far),
        None,
        "all should be near {color:?}"
    );
}

#[test]
fn a_turned_pattern_leaves_no_gaps() {
    let matrix = "0.0956 0.0292 -0.0292 0.0956 3.3 4.4";
    let full = "0 0.4 0.8 rg -12 -70 100 100 re f".to_owned();
    assert_all_near(&pixels(&[(cell(matrix, ""), full)]), [0, 102, 204], 4);
}

#[test]
fn cells_smaller_than_a_pixel_show_their_average() {
    for size in [
        "0.004 0 0 0.003",
        "0.003 0.002 -0.002 0.003",
        "0.00003 0 0 0.00003",
    ] {
        let half = "1 0 0 rg -12 -70 50 100 re f".to_owned();
        let drawn = pixels(&[(cell(&format!("{size} 1 2"), ""), half)]);
        assert_all_near(&drawn, [255, 128, 128], 2);
    }
}

/// Each level holds both patterns of the next one, turned either way, and a
/// square of its own on a quarter of the cell: 2^42 ways down.
#[test]
fn patterns_inside_patterns_come_to_an_end() {
    let patterns = (0..84)
        .map(|n| {
            let level = n / 2;
            let matrix = match (level, n % 2) {
                (0, _) => "0.005 0 0 0.005 0 0",
                (_, 0) => "0.0956 0.0292 -0.0292 0.0956 0 0",
                _ => "0.0906 -0.0423 0.0423 0.0906 0 0",
            };
            let own = ["0 0 1 rg", "1 0 0 rg"][level % 2];
            let (next, below) = match level {
                41 => (String::new(), "1 g -12 -70 100 100 re f".to_owned()),
                _ => (
                    format!(
                        "/Pattern << /A {} 0 R /B {} 0 R >>",
                        2 * level + 7,
                        2 * level + 8
                    ),
                    "/Pattern cs /A scn -12 -70 50 100 re f /B scn 38 -70 50 100 re f".to_owned(),
                ),
            };
            (
                cell(matrix, &next),
                format!("{below} {own} 13 -45 50 50 re f"),
            )
        })
        .collect::<Vec<_>>();
    // e = b / 4 + 3 o / 4 and o = r / 4 + 3 e / 4, so e = (4 b + 3 r) / 7.
    assert_all_near(&pixels(&patterns), [109, 0, 146], 4);
}

/// The page lies inside one cell, far from its frame. The corners of the first
/// are 10^22 points away, and the last 32 bits of the other number are 0.5.
#[test]
fn a_pattern_enlarged_beyond_measure_is_in_its_place() {
    let turned = "93969262078590838405.4 34202014332566873304.4 \
                  -34202014332566873304.4 93969262078590838405.4 0 0";
    for matrix in [turned, "42949672960.5 0 0 42949672960.5 0 0"] {
        let framed = "0 0.6 0 rg -12 -70 100 100 re f 3 w -10.5 -68.5 97 97 re S".to_owned();
        assert_all_near(&pixels(&[(cell(matrix, ""), framed)]), [0, 153, 0], 1);
    }
}

#[test]
fn a_pattern_inside_itself_is_drawn_once() {
    let content = "0 0 1 rg -12 -70 100 100 re f /Pattern cs /A scn -12 -70 100 100 re f";
    for size in ["0.3 0 0 0.3 3.6 21", "0.0001 0 0 0.0001 0 0"] {
        let pattern = cell(size, "/Pattern << /A 5 0 R >>");
        assert_all_near(&pixels(&[(pattern, content.to_owned())]), [0, 0, 255], 1);
    }
}
