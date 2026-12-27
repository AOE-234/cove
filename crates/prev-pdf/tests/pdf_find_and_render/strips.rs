//! A page drawn in strips by several threads is the page drawn in one piece.

use mupdf::{Matrix, pdf::PdfDocument};
use prev_pdf::banded::draw_page_with;

use crate::common::{assemble_pdf, stream_object};

/// What depends on where a strip begins unless it is placed by the page:
/// slanted and curved edges, dashes, sharp corners and square ends that reach
/// past their line, clips, gradients, a turned picture and text.
const CONTENT: &[u8] = b"
q 1 0.7 0.2 rg 10.3 20.7 m 590.1 333.3 l 40 700.9 l f
0 0.3 0.6 RG 7 w 20 40 m 300.5 41 580 700 60 780 c S
[13.1 4.7 2] 5.3 d 3.3 w 0 0 0 RG -900 -700 m 1500 1400 l S [] 0 d
q 0.2 0 0 3 0 0 cm 2 J 12 w 900 60 m 1700 160 l S Q
q 72.4 90.2 m 72.4 400 l 72.4 720.6 l 540.7 720.6 l 540.7 90.2 l h W n /Fade sh Q
q 220 90 -80 190 330 400 cm
BI /W 3 /H 3 /CS /RGB /BPC 8 /I true /F /AHx ID
ff0000 00ff00 0000ff ffff00 00ffff ff00ff 101010 808080 f0f0f0> EI Q
/Half gs 0 0.5 0 rg 300 420 180 77.7 re f
BT /F1 61 Tf 0.9 0.3 -0.3 0.9 80 500 Tm (Strips of a page) Tj ET Q
26 w 10 M 100 500 m 100 300 l 160 300 l h S";

fn one_page(content: &[u8]) -> PdfDocument {
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << \
          /Font << /F1 5 0 R /Own 6 0 R >> /ExtGState << /Half << /ca 0.5 >> >> \
          /Shading << /Fade 8 0 R >> /XObject << /Broken 9 0 R >> >> >>"
            .to_vec(),
        stream_object("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
          /FirstChar 97 /LastChar 97 /Widths [1] /Encoding << /Differences [97 /fade] >> \
          /CharProcs << /fade 7 0 R >> /Resources << /Shading << /Fade 8 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"1 0 d0 0.001 0 0 0.001 0 0 cm /Fade sh"),
        b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [100 100 500 700] /Function << \
          /FunctionType 2 /Domain [0 1] /C0 [1 0.9 0.8] /C1 [0.1 0.3 0.7] /N 1 >> >>"
            .to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 9 /Height 9 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /BrotliDecode",
            b"not a picture",
        ),
    ]);
    PdfDocument::from_bytes(&pdf).unwrap()
}

fn assert_strips_have_the_same_bytes(content: &[u8]) {
    let doc = one_page(content);
    let page = doc.load_page(0).unwrap();
    for scale in [0.83, 1.7] {
        let ctm = Matrix::new_scale(scale, scale);
        let whole = draw_page_with(&page, &ctm, 1).unwrap();
        assert_eq!(whole.strips.len(), 1);
        for threads in [2, 5, 18] {
            let picture = draw_page_with(&page, &ctm, threads).unwrap();
            assert_eq!((picture.width, picture.height), (whole.width, whole.height));
            assert!(picture.strips.len() > threads);
            let rows = picture.strips.concat();
            let row = whole.width * 3;
            let moved = (0..whole.height)
                .filter(|y| rows[y * row..][..row] != whole.strips[0][y * row..][..row])
                .collect::<Vec<_>>();
            assert_eq!(moved, [], "rows at scale {scale} with {threads} threads");
        }
    }
}

#[test]
fn a_page_in_strips_has_the_same_bytes() {
    assert_strips_have_the_same_bytes(CONTENT);
}

/// It is a pixel wide at any scale, so its sharp corners reach pixels past its points.
#[test]
fn a_line_without_a_width_is_whole_where_two_strips_meet() {
    let spikes = (0..600).map(|i| {
        let (x, y) = (i % 50 * 200, f64::from(i) * 21.77);
        format!(
            "{x} {y:.2} m {} {:.2} l {} {y:.2} l S\n",
            x + 20,
            y + 150.0,
            x + 40
        )
    });
    let content = format!("0.06 0 0 0.06 0 0 cm 0 w {}", spikes.collect::<String>());
    assert_strips_have_the_same_bytes(content.as_bytes());
}

/// A gradient has no end, so every thread measures the letter for itself.
#[test]
fn a_letter_made_of_a_gradient_is_whole_on_every_thread() {
    for _ in 0..20 {
        assert_strips_have_the_same_bytes(b"BT /Own 600 Tf (a) Tj ET");
    }
}

#[test]
fn a_picture_that_cannot_be_read_leaves_out_only_itself() {
    let doc = one_page(b"q 612 0 0 792 0 0 cm /Broken Do Q 0 0 612 792 re f");
    let page = doc.load_page(0).unwrap();
    let picture = draw_page_with(&page, &Matrix::IDENTITY, 2).unwrap();
    assert!(picture.strips.concat().iter().all(|value| *value == 0));
}

/// Two clips, each repeated `times` times, with something painted inside both,
/// inside the outer one once the inner ones have ended, and after all of them.
/// Around them are `wide` clips that cut nothing off.
fn nested_clips(wide: usize, times: usize) -> Vec<u8> {
    let around = "q -900 -800 m 2000 -900 l 1800 2000 l -700 1900 l h W n\n".repeat(wide);
    let outer = "q 40 60 m 560 130 l 500 740 l 90 650 l h W n\n".repeat(times);
    let inner = "q 100 100 m 500 200 420 600 120 610 c h 200 220 90 130 re W* n\n".repeat(times);
    let end = "Q\n".repeat(times);
    let paint = "/Fade sh /Half gs 0 0.5 0 rg 90 90 400 200 re f \
        BT /F1 90 Tf 80 400 Td (Clipped) Tj ET q 180 400 100 100 re W n 1 0 0 rg 0 0 612 792 re f Q";
    format!(
        "{around}{outer}{inner}q {paint} Q\n{end}q 0.9 0.4 0.1 rg 0 250 612 90 re f Q \
         {inner}{end}{end}0 0 60 792 re f 30 g 9 w 70 0 m 70 792 l S"
    )
    .into_bytes()
}

/// The same outline many times over cuts no more than once. A mask for each
/// clip made the edges fade away, and memory run out.
#[test]
fn many_clips_inside_one_another_look_like_one() {
    let draw = |wide, times| {
        let doc = one_page(&nested_clips(wide, times));
        draw_page_with(&doc.load_page(0).unwrap(), &Matrix::IDENTITY, 1).unwrap()
    };
    let (once, often) = (draw(0, 1), draw(32, 40));
    let furthest = (once.strips[0].iter().zip(&often.strips[0]))
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(furthest <= Some(16), "a sample moved by {furthest:?}");
    assert_strips_have_the_same_bytes(&nested_clips(32, 40));
}

/// Three hundred triangles cross one another all over the page. With the page
/// itself added, an even-odd fill paints just what it left out before.
#[test]
fn edges_that_cross_many_others_stay_in_order() {
    let mut seed = 1_u32;
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 8) % below
    };
    let triangles = (0..300)
        .map(|_| {
            let mut point = || format!("{}.{} {}.5", random(700), random(10), random(900));
            format!("{} m {} l {} l h\n", point(), point(), point())
        })
        .collect::<String>();
    let draw = |content: String| {
        let doc = one_page(content.as_bytes());
        draw_page_with(&doc.load_page(0).unwrap(), &Matrix::IDENTITY, 1).unwrap()
    };
    let (inside, outside) = (
        draw(format!("{triangles} f*")),
        draw(format!("0 0 612 792 re {triangles} f*")),
    );
    let sums = || {
        (inside.strips[0].iter().zip(&outside.strips[0]))
            .map(|(a, b)| u16::from(*a) + u16::from(*b))
    };
    assert_eq!(sums().filter(|sum| sum.abs_diff(255) > 2).count(), 0);
    let content = format!("{triangles} f* 3 w {triangles} S 9 w 1 j {triangles} S");
    assert_strips_have_the_same_bytes(content.as_bytes());
}

#[test]
fn a_number_means_the_same_however_it_is_written() {
    let draw = |content: &str| {
        let doc = one_page(content.as_bytes());
        let page = doc.load_page(0).unwrap();
        draw_page_with(&page, &Matrix::IDENTITY, 1).unwrap().strips[0].clone()
    };
    let plain = draw("0 g 10.25 20 m -7 300.125 l 400.5 0.5 l f");
    for content in [
        "0 g 10.25000000000000000000 +20 m -7. 300.125 l 400.5 .5 l f",
        "0 g 0010.25 0000000000000000000000000020 m --7 300.1250 l 400.500000000000001 0.5 l f",
        "-0 g 10.25 20.0 m -007.000 300.125 l%\n400.5\n0.5 l f",
        "-.0 g 10.25 20 m[]0 d -7 300.125 l 400.5 0.5 l f",
    ] {
        assert!(draw(content) == plain, "{content}");
    }
}

/// A page tree of `levels` levels with one page, whose innermost node lists
/// `deepest` as its child.
fn deep_tree(levels: usize, deepest: &str) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 3 0 R >>".to_vec(),
        format!(
            "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 90 60] >>",
            levels + 2
        )
        .into_bytes(),
    ];
    for level in 0..levels {
        let parent = match level {
            0 => String::new(),
            _ => format!("/Parent {} 0 R", level + 2),
        };
        let kid = match level + 1 == levels {
            true => deepest.to_owned(),
            false => format!("{} 0 R", level + 4),
        };
        objects.push(format!("<< /Type /Pages {parent} /Count 1 /Kids [{kid}] >>").into_bytes());
    }
    assemble_pdf(&objects)
}

#[test]
fn a_deep_page_tree_opens_and_a_circular_one_is_refused() {
    for levels in [3, 200, 3000] {
        let doc = PdfDocument::from_bytes(&deep_tree(levels, "2 0 R")).unwrap();
        assert_eq!(doc.page_count().unwrap(), 1);
        assert_eq!(doc.load_page(0).unwrap().bounds().unwrap().width(), 90.0);
    }
    for levels in [1, 300] {
        let doc = PdfDocument::from_bytes(&deep_tree(levels, "3 0 R")).unwrap();
        assert!(doc.load_page(0).is_err());
    }
}
