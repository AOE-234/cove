//! Pages whose marks come from the drawing kernels as finished pixels, and
//! pages that are found without MuPDF's own walk (`vendor/PATCHES.md`).

use std::fmt::Write;

use cove_pdf_kernels::test_rng::Rng;
use mupdf::{Image, Matrix, Page, pdf::PdfDocument};
use prev_pdf::banded::{draw_page, warm_up};

use crate::common::{assemble_pdf, stream_object};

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
    // Only a file that stays in memory as it is can be read this way.
    PdfDocument::from_static(pdf.leak()).unwrap()
}

#[test]
fn reused_forms_keep_the_callers_clip_placement_and_inherited_ink() {
    // Two uses under different colors and clips. Only the form that sets
    // its own color can be recorded independently of its caller.
    for ink in ["q /DeviceRGB cs 0 1 0 scn", "q"] {
        let form = format!("{ink} {} Q", "0 0 20 20 re f ".repeat(320));
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 20] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> >> >>".to_vec(),
            stream_object("", b"q 1 0 0 rg 0 0 10 20 re W n /F Do Q 0 0 1 rg 1 0 0 1 30 0 cm /F Do"),
            stream_object("/Type /XObject /Subtype /Form /BBox [0 0 20 20]", form.as_bytes()),
        ]);
        let doc = PdfDocument::from_static(pdf.leak()).unwrap();
        let page = doc.load_page(0).unwrap();
        for _ in 0..2 {
            let row = drawn(&page);
            let rgb = |x: usize| &row[3 * x..3 * x + 3];
            assert_eq!(rgb(5), if ink == "q" { [255, 0, 0] } else { [0, 255, 0] });
            assert_eq!(rgb(15), [255; 3]);
            assert_eq!(rgb(35), if ink == "q" { [0, 0, 255] } else { [0, 255, 0] });
        }
    }
}

/// Contents of several megabytes are read by all threads at once, from places
/// in the middle. They must show what they show when read from the beginning.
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
                0 => writeln!(content, "{:.4} {:.4} {c:.4} rg {x:.4} {y:.4} {a:.4} {b:.4} re f", real(0.0, 1.0), real(0.0, 1.0)),
                1 => writeln!(content, "q {c:.4} 0 0 RG {:.4} w {x:.4} {y:.4} m {:.4} {:.4} l S Q", real(0.4, 3.0), x + a, y + b),
                2 => writeln!(content, "q 1 0 0 1 {x:.4} {y:.4} cm {c:.4} g 0 0 m {a:.4} {b:.4} 3.5 -4.1234 {:.4} 2 c h f Q", real(1.0, 9.0)),
                3 => writeln!(content, "BT /F1 {:.4} Tf {x:.4} {y:.4} Td (a\\(b 7) Tj ET", real(3.0, 12.0)),
                _ => writeln!(content, "q {x:.4} {y:.4} 9 9 re W n {c:.4} 0.5 0.2 rg {x:.4} {y:.4} m {:.4} {:.4} l {:.4} {y:.4} l f Q", x + a, y + 12.0, x + 9.0),
            };
        }
    };
    group(&mut rng, 160_000);
    let packed = Image::deflate(content.as_bytes()).unwrap();
    assert!(packed.len() > 2 << 20, "{}", packed.len());
    let doc = one_page(500, "/Font << /F1 5 0 R >>", "/Filter /FlateDecode", &packed);
    let page = doc.load_page(0).unwrap();
    let own = page.to_pixmap(&Matrix::IDENTITY).unwrap();
    let (got, want) = (drawn(&page), own.samples());
    let n = want.len() / (500 * 500);
    let mut off = [0_usize; 2];
    for (got, want) in got.chunks_exact(3).zip(want.chunks_exact(n)) {
        let worst = (0..3).map(|k| got[k].abs_diff(want[k])).max().unwrap();
        off[0] += usize::from(worst);
        off[1] += usize::from(worst > 60);
    }
    // They measure edges differently, which adds up where many lie on top of
    // each other. A mark missing or out of place is another matter.
    assert!(off[0] < 6 * 250_000 && off[1] < 2_000, "{off:?}");
}

/// A cipher's rounds, as the graphics processor calculates them with small
/// numbers, against the same rounds here. The last one begins with numbers
/// above all that its rounds make.
#[test]
fn a_long_table_of_remainders_is_exact() {
    warm_up();
    let mut rng = Rng::new(11);
    for (prime, remainders) in [(4093, 600), (3001, 600), (251, 1200)] {
        let mut source = String::from("{ cvi exch cvi exch\n");
        let mut rounds = Vec::new();
        for i in 0..1200 {
            let (kind, factor) = (if i < remainders { 0 } else { 1 + rng.below(3) }, rng.below(2) * rng.below(3000));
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
        for (i, got) in got.chunks_exact(3).enumerate() {
            let (mut x, mut y) = ((i % 300) as i64, (299 - i / 300) as i64);
            for &(kind, factor, key) in &rounds {
                let mixed = if factor == 0 { y * y + key } else { y * factor + key };
                (x, y) = (y, match kind {
                    0 => (mixed + x) % prime as i64,
                    1 => (mixed + x) & 4095,
                    _ => (mixed ^ x) & 4095,
                });
            }
            let level = |v: i64| (v as f32 / 4095.0 * 255.0).round() as u8;
            let want = [level(y), level(x), 0];
            assert!((0..3).all(|k| got[k].abs_diff(want[k]) <= 1), "pixel {i}: {got:?} for {want:?}");
        }
    }
}

/// A mesh folded over itself, so that much of it is hidden, shown twice in
/// different places as large files do.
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
        let off = got.chunks_exact(3).zip(own.samples().chunks_exact(n));
        let off = off.filter(|(got, want)| (0..3).any(|k| got[k].abs_diff(want[k]) > 3)).count();
        // At the outline only.
        assert!(off < 1_500, "{off}");
        assert!(got.chunks_exact(3).filter(|p| p != &[255; 3]).count() > 40_000);
    }
}

/// A page of 300 by 300 with a function shading `/S` over it, and what else is
/// in `resources`, from object 6 on.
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
        stream_object("/FunctionType 4 /Domain [0 300 0 300] /Range [0 1 0 1 0 1]", b"{ 300 div exch 300 div 0.25 }"),
    ];
    objects.extend_from_slice(others);
    PdfDocument::from_static(assemble_pdf(&objects).leak()).unwrap()
}

/// Shapes, dashes and a turned picture on a page that also has a large mark,
/// against the share of 1,024 points that they cover in each pixel.
#[test]
fn loose_marks_cover_as_much_as_they_should() {
    warm_up();
    let picture = stream_object("/Type /XObject /Subtype /Image /Width 3 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8", &[64; 6]);
    let content = "q 200 200 100 100 re W n /S sh Q 0 0 0 rg 20.3 30.1 m 90.7 41.9 l 71.2 97.7 l 13.4 80.8 l f \
                   7 w [13 5] 4 d 20 150 m 100 210 l S q 60 25 -20 48 180.6 40.2 cm /P Do Q";
    let doc = with_shading("/XObject << /P 6 0 R >>", content, &[picture]);
    let got = drawn(&doc.load_page(0).unwrap());

    let mut shapes = vec![(vec![(20.3, 30.1), (90.7, 41.9), (71.2, 97.7), (13.4, 80.8)], 0.0)];
    let corner = |u: f64, v: f64| (180.6 + 60.0 * u - 20.0 * v, 40.2 + 25.0 * u + 48.0 * v);
    shapes.push((vec![corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)], 64.0));
    for dash in 0..6 {
        let (from, to) = ((18.0 * dash as f64 - 4.0).max(0.0), (18.0 * dash as f64 + 9.0).min(100.0));
        let side = |along: f64, across: f64| (20.0 + 0.8 * along - 0.6 * across, 150.0 + 0.6 * along + 0.8 * across);
        shapes.push((vec![side(from, -3.5), side(to, -3.5), side(to, 3.5), side(from, 3.5)], 0.0));
    }
    for (i, got) in got.chunks_exact(3).enumerate() {
        let (column, row) = (i % 300, i / 300);
        if column >= 200 && row < 100 {
            continue;
        }
        let mut want = 255.0;
        for (corners, level) in &shapes {
            let inside = (0..1024).filter(|k| {
                let (x, y) = (column as f64 + ((k % 32) as f64 + 0.5) / 32.0, 300.0 - row as f64 - ((k / 32) as f64 + 0.5) / 32.0);
                (0..4).all(|c| {
                    let (a, b) = (corners[c], corners[(c + 1) % 4]);
                    (b.0 - a.0) * (y - a.1) >= (b.1 - a.1) * (x - a.0)
                })
            });
            want -= (255.0 - level) * inside.count() as f64 / 1024.0;
        }
        assert!((f64::from(got[0]) - want).abs() < 5.0, "{column} {row}: {got:?} for {want}");
    }
}

/// White under a large mark, both in the same slanted clip, and two shapes that
/// share a slanted side, all on black. Nothing white or black may show where
/// they meet, and a clip as large as the page in between changes nothing.
#[test]
fn marks_that_share_an_edge_leave_no_seam() {
    warm_up();
    let content = "0 g 0 0 300 300 re f q 30.3 20.1 m 170.7 41.9 l 111.2 277.7 l h W n 1 g 0 0 300 300 re f 0 0 300 300 re W n /S sh Q \
                   0.5 g 200 10 m 230.3 10 l 260.7 290 l 200 290 l f 0.5 0.5 0.5 rg 230.3 10 m 290 10 l 290 290 l 260.7 290 l f";
    let got = drawn(&with_shading("", content, &[]).load_page(0).unwrap());
    let corners = [(30.3, 20.1), (170.7, 41.9), (111.2, 277.7)];
    let mut edge = 0;
    for (i, got) in got.chunks_exact(3).enumerate() {
        let (column, row) = (i % 300, i / 300);
        let inside = (0..1024).filter(|k| {
            let (x, y) = (column as f64 + ((k % 32) as f64 + 0.5) / 32.0, 300.0 - row as f64 - ((k / 32) as f64 + 0.5) / 32.0);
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
            assert!((f64::from(*got) - want).abs() < 2.5, "{column} {row}: {got} for {want}");
        }
    }
    assert!(edge > 500, "{edge}");
}

/// The cell of a pattern and the glyph of a Type 3 font are recorded once, and
/// shown in many places. None of them is known yet, so pixels do not fit.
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
    let others = [cell, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(), glyph, font.to_vec()];
    // Two documents, as the glyphs stay with one.
    let [ours, stock] = [(); 2].map(|()| with_shading("/Pattern << /C 6 0 R >> /Font << /T 9 0 R >>", content, &others));
    let got = drawn(&ours.load_page(0).unwrap());
    let own = stock.load_page(0).unwrap().to_pixmap(&Matrix::IDENTITY).unwrap();
    let n = own.samples().len() / (300 * 300);
    let blank = |p: &[u8]| p[..3] == [255; 3];
    let off = got.chunks_exact(3).zip(own.samples().chunks_exact(n)).filter(|(got, want)| blank(got) != blank(want) || (0..3).any(|k| got[k].abs_diff(want[k]) > 24));
    let (off, marked) = (off.count(), own.samples().chunks_exact(n).filter(|p| !blank(p)).count());
    assert!(off < 500 && marked > 50_000, "{off} of {marked}");
}

/// Every page hangs from the node of the page before it, and what they share
/// is written at a few nodes only.
#[test]
fn pages_deep_in_the_tree_are_the_ones_asked_for() {
    const PAGES: usize = 3000;
    let mut rng = Rng::new(8);
    // Numbers from 10 on, for nodes and pages in no order.
    let mut numbers: Vec<usize> = (10..10 + 2 * PAGES).collect();
    for i in (1..numbers.len()).rev() {
        numbers.swap(i, rng.below(i + 1));
    }
    let (nodes, pages) = numbers.split_at(PAGES);
    let mut objects = vec![(1, format!("<< /Type /Catalog /Pages {} 0 R >>", nodes[0]))];
    let mut boxes = Vec::new();
    let (mut size, mut turn) = ((100, 200), 0);
    for i in 0..PAGES {
        let mut own = String::new();
        if i == 0 || rng.below(300) == 0 {
            size = (100 + rng.below(300), 200 + rng.below(300));
            let _ = write!(own, "/MediaBox [0 0 {} {}] ", size.0, size.1);
        }
        if rng.below(500) == 0 {
            turn = 90 * rng.below(4);
            let _ = write!(own, "/Rotate {turn} ");
        }
        if i == 0 {
            own.push_str("/Resources << /ExtGState << /G << /ca 0.5 >> >> >> ");
        } else {
            let _ = write!(own, "/Parent {} 0 R ", nodes[i - 1]);
        }
        let next = nodes.get(i + 1).map(|n| format!("{n} 0 R")).unwrap_or_default();
        objects.push((nodes[i], format!("<< /Type /Pages /Kids [{} 0 R {next}] /Count {} {own}>>", pages[i], PAGES - i)));
        objects.push((pages[i], format!("<< /Type /Page /Parent {} 0 R /Contents 2 0 R >>", nodes[i])));
        boxes.push(if turn % 180 == 0 { size } else { (size.1, size.0) });
    }

    let mut pdf = b"%PDF-1.5\n".to_vec();
    let mut table = vec![[0_u8; 6]; 20 + 2 * PAGES];
    let place = |kind: u8, at: usize, index: usize| {
        let at = (at as u32).to_be_bytes();
        [kind, at[1], at[2], at[3], (index >> 8) as u8, index as u8]
    };
    let mut add = |pdf: &mut Vec<u8>, number: usize, body: &[u8]| {
        table[number] = place(1, pdf.len(), 0);
        pdf.extend(format!("{number} 0 obj\n").into_bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    };
    add(&mut pdf, 2, &stream_object("", b"/G gs 0 g 0 0 50 50 re f"));
    let mut homes = Vec::new();
    for (k, part) in objects.chunks(objects.len().div_ceil(6)).enumerate() {
        let (mut front, mut bodies) = (String::new(), String::new());
        for (index, (number, body)) in part.iter().enumerate() {
            let _ = write!(front, "{number} {} ", bodies.len());
            let _ = writeln!(bodies, "{body}");
            homes.push((*number, 3 + k, index));
        }
        let dict = format!("/Type /ObjStm /N {} /First {}", part.len(), front.len());
        add(&mut pdf, 3 + k, &stream_object(&dict, (front + &bodies).as_bytes()));
    }
    for (number, home, index) in homes {
        table[number] = place(2, home, index);
    }
    let at = pdf.len();
    table[9] = place(1, at, 0);
    let dict = format!("/Type /XRef /Size {} /W [1 3 2] /Root 1 0 R", table.len());
    pdf.extend(b"9 0 obj\n");
    pdf.extend(stream_object(&dict, table.as_flattened()));
    pdf.extend(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").into_bytes());

    warm_up();
    let doc = PdfDocument::from_static(pdf.leak()).unwrap();
    assert_eq!(doc.page_count().unwrap() as usize, PAGES);
    for i in [0, 1, 40, 700, 1499, 2998, 2999, 3] {
        let page = doc.load_pdf_page(i as i32).unwrap();
        let bounds = page.bounds().unwrap();
        assert_eq!((bounds.width() as usize, bounds.height() as usize), boxes[i], "page {i}");
        // Only the shared resources make the square gray.
        assert!(drawn(&page).contains(&127) || drawn(&page).contains(&128), "page {i}");
        assert!(!drawn(&page).contains(&0), "page {i}");
    }
}

#[test]
fn nested_groups_obey_visibility_and_inherit_both_inks_and_line_width() {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /OFF [7 0 R] >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 30] /Contents 4 0 R /Resources << /XObject << /F 5 0 R >> /Properties << /Hide 7 0 R >> >> >>".to_vec(),
        stream_object("", b"/OC /Hide BDC /F Do EMC 1 0 0 1 30 0 cm 1 0 0 rg 0 0 1 RG 6 w /F Do 1 0 0 1 30 0 cm 0 1 0 rg /F Do"),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 30 30] /Group << /S /Transparency /I true >> /Resources << /XObject << /G 6 0 R >> >>", &b"/G Do ".repeat(80)),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 30 30] /Group << /S /Transparency /I true >> /Resources << >>", b"5 5 20 20 re f 5 5 20 20 re S"),
        b"<< /Type /OCG /Name (hidden) >>".to_vec(),
    ]);
    let doc = PdfDocument::from_bytes(&pdf).unwrap();
    let pixels = drawn(&doc.load_page(0).unwrap());
    let mid = &pixels.as_chunks::<3>().0[15 * 90..];
    assert_eq!(mid[15], [255; 3]);
    assert_eq!(mid[45], [255, 0, 0]);
    assert_eq!(mid[33], [0, 0, 255]);
    assert_eq!(mid[75], [0, 255, 0]);
}

#[test]
fn disjoint_clips_never_paint_the_gap_or_hand_it_back_as_a_clip() {
    for end in ["0 0 30 30 re f", "0 0 m 30 0 l 15 30 l h W n 0 0 30 30 re f", "0 0 0 1 k 0 0 30 30 re f"] {
        let content = format!("{} q 0 0 10 10 re W n 20 20 10 10 re W n {end} Q 1 0 0 rg 0 0 2 2 re f", "0 g ".repeat(530_000));
        let doc = one_page(30, "", "", content.as_bytes());
        let pixels = drawn(&doc.load_page(0).unwrap());
        assert_eq!(pixels.as_chunks::<3>().0[15 * 30 + 15], [255; 3], "{end}");
        assert_eq!(pixels.as_chunks::<3>().0[29 * 30], [255, 0, 0]);
    }
}

#[test]
fn long_runs_honor_the_default_rgb_and_gray_profiles() {
    for (space, profile, ink) in [
        ("RGB", "CalRGB << /WhitePoint [0.9505 1 1.089] /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] >>", "0.5 0.5 0.5 rg"),
        ("Gray", "CalGray << /WhitePoint [0.9505 1 1.089] >>", "0.5 g"),
    ] {
        let resources = format!("/ColorSpace << /Default{space} [/{profile}] >>");
        let mark = format!("{ink} 0 0 20 20 re f");
        let render = |content: &str| {
            let doc = one_page(20, &resources, "", content.as_bytes());
            drawn(&doc.load_page(0).unwrap())
        };
        let reference = render(&mark);
        assert!(reference[0] > 160, "{space} {:?}", &reference[..3]);
        let long = render(&format!("{}{mark}", "1 w ".repeat(530_000)));
        assert_eq!(&long[..3], &reference[..3], "{space}");
    }
}

#[test]
fn a_clip_covering_the_page_can_still_cut_each_pattern_cell() {
    // The left half of a cell lies outside the page in the first copy, but
    // appears at x=200 in the next one. The clip must travel with each copy.
    let cell = stream_object(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [-200 0 200 20] /XStep 400 /YStep 20 /Resources << >>",
        b"0 0 300 300 re W n 1 0 0 rg -200 0 400 20 re f",
    );
    let doc = with_shading("/Pattern << /C 6 0 R >>", "/S sh 1 g 0 0 300 300 re f /Pattern cs /C scn 0 0 300 300 re f", &[cell]);
    let image = drawn(&doc.load_page(0).unwrap());
    let row = &image.as_chunks::<3>().0[150 * 300..];
    assert_eq!(row[100], [255, 0, 0]);
    assert_eq!(row[250], [255; 3]);
}
