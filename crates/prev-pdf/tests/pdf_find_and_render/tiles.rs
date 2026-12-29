//! Each tile of a page shows what the page drawn in one piece shows there.

use prev_pdf::engine::{PageDisplay, page_pixels};
use prev_pdf::geometry::PixelRect;

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{open_doc, render_page};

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
BT /F1 61 Tf 0.9 0.3 -0.3 0.9 80 500 Tm (Tiles of a page) Tj ET Q
26 w 10 M 100 500 m 100 300 l 160 300 l h S";

fn one_page(content: &[u8]) -> Vec<u8> {
    assemble_pdf(&[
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
    ])
}

fn draw(display: &dyn PageDisplay, scale: f32, area: PixelRect) -> Vec<u8> {
    display.render(scale, area).unwrap().pixels
}

/// Draws the page in one piece, and then its tiles, all at once on some threads.
fn assert_tiles_have_the_same_bytes(content: &[u8]) {
    let bytes = one_page(content);
    for scale in [0.83, 1.7] {
        let (_dir, document) = open_doc(&bytes);
        let display = document.display(0).unwrap();
        let (width, height) = page_pixels(display.size(), scale);
        let tiles = |side: u32| {
            (0..height).step_by(side as usize).flat_map(move |y| {
                (0..width).step_by(side as usize).map(move |x| PixelRect {
                    x: x as i32,
                    y: y as i32,
                    width: side.min(width - x),
                    height: side.min(height - y),
                })
            })
        };
        let whole = draw(&*display, scale, tiles(u32::MAX).next().unwrap());
        let row = width as usize * 4;
        std::thread::scope(|scope| {
            for side in [61, 256] {
                for thread in 0..6 {
                    let (display, whole) = (&display, &whole);
                    scope.spawn(move || {
                        for tile in tiles(side).skip(thread).step_by(6) {
                            let pixels = draw(&**display, scale, tile);
                            let same = pixels.chunks(tile.width as usize * 4).enumerate().all(
                                |(y, part)| {
                                    let at = (tile.y as usize + y) * row + tile.x as usize * 4;
                                    part == &whole[at..][..part.len()]
                                },
                            );
                            assert!(same, "{tile:?} at scale {scale}");
                        }
                    });
                }
            }
        });
    }
}

#[test]
fn a_page_in_tiles_has_the_same_bytes() {
    assert_tiles_have_the_same_bytes(CONTENT);
}

#[test]
fn a_line_without_a_width_is_whole_where_two_tiles_meet() {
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
    assert_tiles_have_the_same_bytes(content.as_bytes());
}

#[test]
fn a_letter_made_of_a_gradient_is_whole_on_every_thread() {
    for _ in 0..20 {
        assert_tiles_have_the_same_bytes(b"BT /Own 600 Tf (a) Tj ET");
    }
}

#[test]
fn a_picture_that_cannot_be_read_leaves_out_only_itself() {
    let page = one_page(b"q 612 0 0 792 0 0 cm /Broken Do Q 0 0 612 792 re f");
    let picture = render_page(&page, 612, 792);
    assert!(picture.iter().all(|pixel| *pixel == [0, 0, 0, 255]));
}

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
    let draw = |content: String| render_page(&one_page(content.as_bytes()), 612, 792);
    let (inside, outside) = (
        draw(format!("{triangles} f*")),
        draw(format!("0 0 612 792 re {triangles} f*")),
    );
    let sums = || (inside.iter().zip(&outside)).map(|(a, b)| u16::from(a[0]) + u16::from(b[0]));
    assert_eq!(sums().filter(|sum| sum.abs_diff(255) > 2).count(), 0);
    let content = format!("{triangles} f* 3 w {triangles} S 9 w 1 j {triangles} S");
    assert_tiles_have_the_same_bytes(content.as_bytes());
}

#[test]
fn a_number_means_the_same_however_it_is_written() {
    let draw = |content: &str| render_page(&one_page(content.as_bytes()), 612, 792);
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
