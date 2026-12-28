use crate::common::{assemble_pdf, stream_object};
use crate::harness::{open_doc, render_page};
use cove_pdf_kernels::test_rng::Rng;
use prev_pdf::geometry::PixelRect;
use std::fmt::Write;

const SIDE: i64 = 100;

/// A pixel has 17 samples across and 15 down.
const ACROSS: i64 = 17;
const DOWN: i64 = 15;

/// How many samples of each pixel are inside of an outline, looked at one line after the other. Its points are in eighths of a
/// pixel, from the top.
fn samples_inside(outline: &[Vec<(i64, i64)>], even_odd: bool) -> Vec<i64> {
    let mut inside = vec![0; (SIDE * SIDE) as usize];
    let place = |(x, y): (i64, i64)| ((x * ACROSS).div_euclid(8), (y * DOWN).div_euclid(8));
    for line in 0..SIDE * DOWN {
        let mut crossings = Vec::new();
        for ring in outline {
            for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                let (a, b) = (place(*a), place(*b));
                let (top, end, way) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
                if line < top.1 || line >= end.1 {
                    continue;
                }
                // Rounded to the right, whichever way it goes.
                let (wide, tall) = (end.0 - top.0, end.1 - top.1);
                let x = top.0 - ((top.1 - line) * wide).div_euclid(tall);
                crossings.push((x.clamp(0, SIDE * ACROSS), way));
            }
        }
        crossings.sort_unstable();
        let mut winding = 0;
        for (i, (x, way)) in crossings.iter().enumerate() {
            winding = if even_odd { 1 - winding } else { winding + way };
            if winding != 0 {
                let end = crossings[i + 1].0;
                for pixel in x / ACROSS..(end + ACROSS - 1) / ACROSS {
                    let part = end.min((pixel + 1) * ACROSS) - x.max(&(pixel * ACROSS));
                    inside[(line / DOWN * SIDE + pixel) as usize] += part;
                }
            }
        }
    }
    inside
}

fn assert_filled_by_its_samples(outline: &[Vec<(i64, i64)>], even_odd: bool, name: &str) {
    let mut content = String::from("0 g ");
    for ring in outline {
        for (i, (x, y)) in ring.iter().enumerate() {
            let (x, y) = (*x as f64 / 8.0, SIDE as f64 - *y as f64 / 8.0);
            write!(content, "{x} {y} {} ", if i == 0 { 'm' } else { 'l' }).unwrap();
        }
        content += "h ";
    }
    content += if even_odd { "f*" } else { "f" };
    let page =
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIDE} {SIDE}] /Contents 4 0 R >>");
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream_object("", content.as_bytes()),
    ]);
    let picture = render_page(&pdf, SIDE as u32, SIDE as u32);
    let inside = samples_inside(outline, even_odd);
    for (i, (pixel, inside)) in picture.iter().zip(inside).enumerate() {
        let off = 255 - inside - i64::from(pixel[0]);
        let (x, y) = (i as i64 % SIDE, i as i64 / SIDE);
        assert!(off.abs() <= 1, "{name}: {off} at {x}, {y}");
    }
}

/// Shapes are filled a row of pixels at a time. Rows where every side is upright and goes on are filled together.
#[test]
fn a_shape_covers_the_samples_inside_of_it() {
    let mut rng = Rng::new(21);
    for (corners, reach) in [
        (3, 1200),
        (4, 60),
        (7, 600),
        (40, 1200),
        (300, 1200),
        (800, 400),
    ] {
        for kind in 0..3 {
            let (left, top) = (rng.below(500) as i64, rng.below(500) as i64);
            let mut at = (left, top);
            let ring = |rng: &mut Rng, at: &mut (i64, i64)| {
                let point = |i| {
                    let to = (
                        left + rng.below(reach) as i64 - 200,
                        top + rng.below(reach) as i64 - 200,
                    );
                    // Slanted sides, upright ones, or some of each.
                    match (kind, i % 2) {
                        (1, 0) => at.0 = to.0,
                        (1 | 2, 1) => at.1 = to.1,
                        _ => *at = to,
                    }
                    *at
                };
                (0..corners).map(point).collect::<Vec<_>>()
            };
            let outline = [ring(&mut rng, &mut at), ring(&mut rng, &mut at)];
            for even_odd in [false, true] {
                let name = format!("{corners} corners, kind {kind}, even-odd {even_odd}");
                assert_filled_by_its_samples(&outline, even_odd, &name);
            }
        }
    }
}

/// A curve above or below a tile is passed over whole. Tiles of all heights show what the whole page does.
#[test]
fn curves_above_and_below_a_tile_leave_its_pixels_as_they_are() {
    let mut content = String::new();
    // Closed loops of one curve, in small and in large units, and some with a handle that is far away.
    for i in 0..300 {
        let (x, y) = (f64::from(i % 17) * 17.3, f64::from(i) * 0.98);
        let (tall, large) = (f64::from(i % 23) * 9.7, [1.0, 300.0][i as usize % 2]);
        let far = if i % 50 == 7 { 1e3 } else { 1.0 };
        let point = |dx: f64, dy: f64| format!("{:.3} {:.3}", (x + dx) * large, (y + dy) * large);
        let (a, b) = (point(-40.0, tall * far), point(60.0, -tall));
        let small = 1.0 / large;
        writeln!(
            content,
            "q {small:.6} 0 0 {small:.6} 0 0 cm 0.{} 0.5 0.7 rg {} m {a} {b} {} c {a} {} v h f* Q",
            i % 10,
            point(0.0, 0.0),
            point(f64::from(i % 3), 0.0),
            point(9.0, 80.0),
        )
        .unwrap();
    }
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R >>".to_vec(),
        stream_object("", content.as_bytes()),
    ]);
    let whole = render_page(&pdf, 300, 300);
    assert!(whole.iter().filter(|c| **c != [255; 4]).count() > 10_000);
    let (_dir, document) = open_doc(&pdf);
    let display = document.display(0).unwrap();
    for height in [1, 7, 64] {
        for top in (0..300).step_by(height) {
            let height = height.min(300 - top);
            let area = PixelRect {
                x: 0,
                y: top as i32,
                width: 300,
                height: height as u32,
            };
            let tile = display.render(1.0, area).unwrap();
            let same = tile.pixels.as_chunks::<4>().0 == &whole[top * 300..(top + height) * 300];
            assert!(same, "{height} rows from {top}");
        }
    }
}
