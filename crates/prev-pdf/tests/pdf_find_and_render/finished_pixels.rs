#[path = "finished_pixels/crowded_functions.rs"]
mod crowded_functions;
#[path = "finished_pixels/dashed_forms.rs"]
mod dashed_forms;
#[path = "finished_pixels/long_contents.rs"]
mod long_contents;
#[path = "finished_pixels/page_tree.rs"]
mod page_tree;
#[path = "finished_pixels/states.rs"]
mod states;

use crate::common::{assemble_pdf, stream_object};
use cove_pdf_kernels::test_rng::Rng;
use mupdf::{Image, Matrix, Page, pdf::PdfDocument};
use prev_pdf::banded::{draw_page, warm_up};
use std::fmt::Write;
use std::ops::Range;

fn drawn(page: &Page) -> Vec<u8> {
    draw_page(page, &Matrix::IDENTITY).unwrap().strips.concat()
}

fn one_page(size: usize, resources: &str, dict: &str, content: &[u8]) -> PdfDocument {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {size} {size}] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
        stream_object(dict, content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    PdfDocument::from_static(pdf.leak()).unwrap()
}

/// The mean difference between what the kernels and MuPDF alone draw, within some rows of a page of 300 by 300.
fn apart(doc: &PdfDocument, rows: Range<usize>) -> f64 {
    let page = doc.load_page(0).unwrap();
    let own = page.to_pixmap(&Matrix::IDENTITY).unwrap();
    let (got, want) = (drawn(&page), own.samples());
    let n = want.len() / (300 * 300);
    let part = rows.start * 300..rows.end * 300;
    let got = &got.as_chunks::<3>().0[part.clone()];
    let want = want.chunks_exact(n).skip(part.start);
    let off = got.iter().zip(want).flat_map(|(a, b)| a.iter().zip(b));
    off.map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / (got.len() * 3) as f64
}

#[test]
fn long_contents_look_as_mupdf_draws_them() {
    let mut rng = Rng::new(3);
    let mut content = String::from("0.97 0.95 0.9 rg 0 0 500 500 re f\n");
    let mut group = |rng: &mut Rng, many: usize| {
        let mut real = |lo, hi| rng.real(lo, hi);
        for _ in 0..many {
            let (x, y) = (real(0.0, 480.0), real(0.0, 480.0));
            let (a, b, c) = (real(-9.0, 9.0), real(-9.0, 9.0), real(0.0, 1.0));
            let _ = match (c * 5.0) as usize {
                0 => writeln!(
                    content,
                    "{:.4} {:.4} {c:.4} rg {x:.4} {y:.4} {a:.4} {b:.4} re f",
                    real(0.0, 1.0),
                    real(0.0, 1.0)
                ),
                1 => writeln!(
                    content,
                    "q {c:.4} 0 0 RG {:.4} w {x:.4} {y:.4} m {:.4} {:.4} l S Q",
                    real(0.4, 3.0),
                    x + a,
                    y + b
                ),
                2 => writeln!(
                    content,
                    "q 1 0 0 1 {x:.4} {y:.4} cm {c:.4} g 0 0 m {a:.4} {b:.4} 3.5 -4.1234 {:.4} 2 c h f Q",
                    real(1.0, 9.0)
                ),
                3 => writeln!(
                    content,
                    "BT /F1 {:.4} Tf {x:.4} {y:.4} Td (a\\(b 7) Tj ET",
                    real(3.0, 12.0)
                ),
                _ => writeln!(
                    content,
                    "q {x:.4} {y:.4} 9 9 re W n {c:.4} 0.5 0.2 rg {x:.4} {y:.4} m {:.4} {:.4} l {:.4} {y:.4} l f Q",
                    x + a,
                    y + 12.0,
                    x + 9.0
                ),
            };
        }
    };
    group(&mut rng, 160_000);
    let packed = Image::deflate(content.as_bytes()).unwrap();
    assert!(packed.len() > 2 << 20, "{}", packed.len());
    let doc = one_page(
        500,
        "/Font << /F1 5 0 R >>",
        "/Filter /FlateDecode",
        &packed,
    );
    let page = doc.load_page(0).unwrap();
    let own = page.to_pixmap(&Matrix::IDENTITY).unwrap();
    let (got, want) = (drawn(&page), own.samples());
    let n = want.len() / (500 * 500);
    let mut off = [0_usize; 2];
    for (got, want) in got.as_chunks::<3>().0.iter().zip(want.chunks_exact(n)) {
        let worst = (0..3).map(|k| got[k].abs_diff(want[k])).max().unwrap();
        off[0] += usize::from(worst);
        off[1] += usize::from(worst > 60);
    }
    assert!(off[0] < 6 * 250_000 && off[1] < 2_000, "{off:?}");
}

#[test]
fn a_long_table_of_remainders_is_exact() {
    warm_up();
    let mut rng = Rng::new(11);
    for (prime, remainders) in [(4093, 600), (3001, 600), (251, 1200)] {
        let mut source = String::from("{ cvi exch cvi exch\n");
        let mut rounds = Vec::new();
        for i in 0..1200 {
            let (kind, factor) = (
                if i < remainders { 0 } else { 1 + rng.below(3) },
                rng.below(2) * rng.below(3000),
            );
            let key = rng.below(if kind == 0 { prime } else { 4096 }) as i64;
            rounds.push((kind, factor as i64, key));
            let _ = match factor {
                0 => write!(source, "dup dup mul {key} add 3 -1 roll "),
                c => write!(source, "dup {c} mul {key} add 3 -1 roll "),
            };
            source.push_str(&match kind {
                0 => format!("add {prime} mod\n"),
                1 => "add 4095 and\n".into(),
                2 => "xor 4096 mod\n".into(),
                _ => "xor 4095 and\n".into(),
            });
        }
        source.push_str("4095 div exch 4095 div 0 }");
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Shading << /S << \
              /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 300 0 300] /Function 5 0 R >> >> >> >>"
                .to_vec(),
            stream_object("", b"/S sh"),
            stream_object("/FunctionType 4 /Domain [0 300 0 300] /Range [0 1 0 1 0 1]", source.as_bytes()),
        ]);
        let doc = PdfDocument::from_static(pdf.leak()).unwrap();
        let got = drawn(&doc.load_page(0).unwrap());
        for (i, got) in got.as_chunks::<3>().0.iter().enumerate() {
            let (mut x, mut y) = ((i % 300) as i64, (299 - i / 300) as i64);
            for &(kind, factor, key) in &rounds {
                let mixed = if factor == 0 {
                    y * y + key
                } else {
                    y * factor + key
                };
                (x, y) = (
                    y,
                    match kind {
                        0 => (mixed + x) % prime as i64,
                        1 => (mixed + x) & 4095,
                        _ => (mixed ^ x) & 4095,
                    },
                );
            }
            let level = |v: i64| (v as f32 / 4095.0 * 255.0).round() as u8;
            let want = [level(y), level(x), 0];
            assert!(
                (0..3).all(|k| got[k].abs_diff(want[k]) <= 1),
                "pixel {i}: {got:?} for {want:?}"
            );
        }
    }
}

#[test]
fn a_large_folded_mesh_looks_as_mupdf_draws_it() {
    warm_up();
    const ROWS: usize = 700;
    const COLUMNS: usize = 600;
    let mut rng = Rng::new(21);
    for bytes in [2, 3] {
        let mut vertices = Vec::new();
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let (u, v) = (column as f64 / COLUMNS as f64, row as f64 / ROWS as f64);
                let x = u + 0.001 * rng.real(-1.0, 1.0);
                let y = 0.5 + 0.45 * (7.0 * v).sin() * (0.6 + 0.4 * u);
                for at in [x, y] {
                    let whole = (at.clamp(0.0, 1.0) * (256_f64.powi(bytes) - 1.0)) as u32;
                    vertices.extend(&whole.to_be_bytes()[4 - bytes as usize..]);
                }
                vertices.extend([255.0 * v, 255.0 * u, 255.0 * (1.0 - v)].map(|c| c as u8));
            }
        }
        let packed = Image::deflate(&vertices).unwrap();
        assert!(packed.len() > 200_000, "{}", packed.len());
        let dict = format!(
            "/ShadingType 5 /ColorSpace /DeviceRGB /BitsPerCoordinate {} /BitsPerComponent 8 /VerticesPerRow {COLUMNS} \
             /Decode [20 280 10 290 0 1 0 1 0 1] /Filter /FlateDecode",
            8 * bytes
        );
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Shading << /M 5 0 R >> >> >>".to_vec(),
            stream_object("", b"q 0 0 150 300 re W n /M sh Q q 150 0 150 200 re W n /M sh Q"),
            stream_object(&dict, &packed),
        ]);
        let doc = PdfDocument::from_static(pdf.leak()).unwrap();
        let page = doc.load_page(0).unwrap();
        let (got, own) = (drawn(&page), page.to_pixmap(&Matrix::IDENTITY).unwrap());
        let n = own.samples().len() / (300 * 300);
        let off = got
            .as_chunks::<3>()
            .0
            .iter()
            .zip(own.samples().chunks_exact(n));
        let off = off
            .filter(|(got, want)| (0..3).any(|k| got[k].abs_diff(want[k]) > 3))
            .count();
        assert!(off < 1_500, "{off}");
        assert!(
            got.as_chunks::<3>()
                .0
                .iter()
                .filter(|p| **p != [255; 3])
                .count()
                > 40_000
        );
    }
}

fn with_shading(resources: &str, content: &str, others: &[Vec<u8>]) -> PdfDocument {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << \
         /Shading << /S << /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 300 0 300] /Function 5 0 R >> >> {resources} >> >>"
    );
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream_object("", content.as_bytes()),
        stream_object(
            "/FunctionType 4 /Domain [0 300 0 300] /Range [0 1 0 1 0 1]",
            b"{ 300 div exch 300 div 0.25 }",
        ),
    ];
    objects.extend_from_slice(others);
    PdfDocument::from_static(assemble_pdf(&objects).leak()).unwrap()
}

#[test]
fn loose_marks_cover_as_much_as_they_should() {
    warm_up();
    let picture = stream_object(
        "/Type /XObject /Subtype /Image /Width 3 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &[64; 6],
    );
    let content = "q 200 200 100 100 re W n /S sh Q 0 0 0 rg 20.3 30.1 m 90.7 41.9 l 71.2 97.7 l 13.4 80.8 l f \
                   7 w [13 5] 4 d 20 150 m 100 210 l S q 60 25 -20 48 180.6 40.2 cm /P Do Q";
    let doc = with_shading("/XObject << /P 6 0 R >>", content, &[picture]);
    let got = drawn(&doc.load_page(0).unwrap());

    let mut shapes = vec![(
        vec![(20.3, 30.1), (90.7, 41.9), (71.2, 97.7), (13.4, 80.8)],
        0.0,
    )];
    let corner = |u: f64, v: f64| (180.6 + 60.0 * u - 20.0 * v, 40.2 + 25.0 * u + 48.0 * v);
    shapes.push((
        vec![
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ],
        64.0,
    ));
    for dash in 0..6 {
        let (from, to) = (
            (18.0 * dash as f64 - 4.0).max(0.0),
            (18.0 * dash as f64 + 9.0).min(100.0),
        );
        let side = |along: f64, across: f64| {
            (
                20.0 + 0.8 * along - 0.6 * across,
                150.0 + 0.6 * along + 0.8 * across,
            )
        };
        shapes.push((
            vec![
                side(from, -3.5),
                side(to, -3.5),
                side(to, 3.5),
                side(from, 3.5),
            ],
            0.0,
        ));
    }
    for (i, got) in got.as_chunks::<3>().0.iter().enumerate() {
        let (column, row) = (i % 300, i / 300);
        if column >= 200 && row < 100 {
            continue;
        }
        let mut want = 255.0;
        for (corners, level) in &shapes {
            // No point of a pixel beside the shape is inside it.
            let (x, y) = (column as f64, 299.0 - row as f64);
            let beside = corners.iter().all(|c| c.0 < x)
                || corners.iter().all(|c| c.0 > x + 1.0)
                || corners.iter().all(|c| c.1 < y)
                || corners.iter().all(|c| c.1 > y + 1.0);
            if beside {
                continue;
            }
            let inside = (0..1024).filter(|k| {
                let (x, y) = (
                    column as f64 + ((k % 32) as f64 + 0.5) / 32.0,
                    300.0 - row as f64 - ((k / 32) as f64 + 0.5) / 32.0,
                );
                (0..4).all(|c| {
                    let (a, b) = (corners[c], corners[(c + 1) % 4]);
                    (b.0 - a.0) * (y - a.1) >= (b.1 - a.1) * (x - a.0)
                })
            });
            want -= (255.0 - level) * inside.count() as f64 / 1024.0;
        }
        assert!(
            (f64::from(got[0]) - want).abs() < 5.0,
            "{column} {row}: {got:?} for {want}"
        );
    }
}

#[test]
fn marks_that_share_an_edge_leave_no_seam() {
    warm_up();
    let content = "0 g 0 0 300 300 re f q 30.3 20.1 m 170.7 41.9 l 111.2 277.7 l h W n 1 g 0 0 300 300 re f 0 0 300 300 re W n /S sh Q \
                   0.5 g 200 10 m 230.3 10 l 260.7 290 l 200 290 l f 0.5 0.5 0.5 rg 230.3 10 m 290 10 l 290 290 l 260.7 290 l f";
    let got = drawn(&with_shading("", content, &[]).load_page(0).unwrap());
    let corners = [(30.3, 20.1), (170.7, 41.9), (111.2, 277.7)];
    let mut edge = 0;
    for (i, got) in got.as_chunks::<3>().0.iter().enumerate() {
        let (column, row) = (i % 300, i / 300);
        let inside = (0..1024).filter(|k| {
            let (x, y) = (
                column as f64 + ((k % 32) as f64 + 0.5) / 32.0,
                300.0 - row as f64 - ((k / 32) as f64 + 0.5) / 32.0,
            );
            (0..3).all(|c| {
                let (a, b): ((f64, f64), (f64, f64)) = (corners[c], corners[(c + 1) % 3]);
                (b.0 - a.0) * (y - a.1) >= (b.1 - a.1) * (x - a.0)
            })
        });
        let share = inside.count() as f64 / 1024.0;
        edge += usize::from(share > 0.0 && share < 1.0);
        let stripes = (200..290).contains(&column) && (10..290).contains(&row);
        let place = [299.5 - row as f64, column as f64 + 0.5, 75.0];
        for (got, place) in got.iter().zip(place) {
            let want = if stripes { 127.5 } else { share * place * 0.85 };
            assert!(
                (f64::from(*got) - want).abs() < 2.5,
                "{column} {row}: {got} for {want}"
            );
        }
    }
    assert!(edge > 500, "{edge}");
}

#[test]
fn shadings_in_cells_and_glyphs_are_in_every_copy() {
    warm_up();
    let cell = stream_object(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 40 40] /XStep 40 /YStep 40 /Matrix [1 0 0 1 -73 -37] \
         /Resources << /Font << /F 7 0 R >> /Shading << /S << /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 300 0 300] /Matrix [0.1 0 0 0.1 0 0] /Function 5 0 R >> >> >>",
        b"/S sh BT /F 20 Tf 5 5 Td (g) Tj ET",
    );
    let glyph = stream_object("", b"1000 0 d0 3 0 0 2 0 0 cm /S sh");
    let font = b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 97 /Widths [1000] \
        /Encoding << /Type /Encoding /Differences [97 /a] >> /CharProcs << /a 8 0 R >> /Resources << /Shading << /S << /ShadingType 1 \
        /ColorSpace /DeviceRGB /Domain [0 300 0 300] /Function 5 0 R >> >> >> >>";
    let content = "q 0 200 300 100 re W n /S sh Q /Pattern cs /C scn 0 0 300 120 re f BT /T 50 Tf 10 140 Td (aaaa) Tj ET";
    let others = [
        cell,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        glyph,
        font.to_vec(),
    ];
    let [ours, stock] = [(); 2].map(|()| {
        with_shading(
            "/Pattern << /C 6 0 R >> /Font << /T 9 0 R >>",
            content,
            &others,
        )
    });
    let got = drawn(&ours.load_page(0).unwrap());
    let own = stock
        .load_page(0)
        .unwrap()
        .to_pixmap(&Matrix::IDENTITY)
        .unwrap();
    let n = own.samples().len() / (300 * 300);
    let blank = |p: &[u8]| p[..3] == [255; 3];
    let off = got
        .as_chunks::<3>()
        .0
        .iter()
        .zip(own.samples().chunks_exact(n))
        .filter(|(got, want)| {
            blank(&got[..]) != blank(want) || (0..3).any(|k| got[k].abs_diff(want[k]) > 24)
        });
    let (off, marked) = (
        off.count(),
        own.samples().chunks_exact(n).filter(|p| !blank(p)).count(),
    );
    assert!(off < 500 && marked > 50_000, "{off} of {marked}");
}
