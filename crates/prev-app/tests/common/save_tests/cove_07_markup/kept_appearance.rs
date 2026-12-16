//! A partial erase keeps the highlight's own drawing and only clips it.
//! Verified by reopening with Poppler and qpdf and comparing untouched pixels.

use super::*;
use ::image::RgbImage;

const PDFKIT_35: &[u8] = include_bytes!("pdfkit-highlight-35.pdf");
const PDFKIT_80: &[u8] = include_bytes!("pdfkit-highlight-80.pdf");
const ID: &str = "mac-highlight";
const HEIGHT: f64 = 420.;
const DPI: f64 = 144.;

fn render(path: &Path) -> RgbImage {
    pdftoppm_rgb(path).expect("Poppler's pdftoppm is needed to read the saved file back")
}

struct Saved {
    quads: Vec<f64>,
    rect: Vec<f64>,
    bbox: serde_json::Value,
    matrix: serde_json::Value,
}

fn saved(path: &Path) -> Saved {
    let json: serde_json::Value =
        serde_json::from_slice(&qpdf_run(path, &["--json=2", "--json-key=qpdf"])).unwrap();
    let objects = json["qpdf"][1].as_object().unwrap();
    let value = |object: &serde_json::Value| -> serde_json::Value {
        object
            .get("value")
            .cloned()
            .unwrap_or_else(|| object["stream"]["dict"].clone())
    };
    let annot = objects
        .values()
        .map(value)
        .find(|v| v["/NM"] == format!("u:{ID}"))
        .expect("the highlight is in the saved file");
    let numbers = |array: &serde_json::Value| -> Vec<f64> {
        array
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_f64().unwrap())
            .collect()
    };
    let normal = annot["/AP"]["/N"].as_str().unwrap().to_owned();
    let form = value(&objects[&format!("obj:{normal}")]);
    Saved {
        quads: numbers(&annot["/QuadPoints"]),
        rect: numbers(&annot["/Rect"]),
        bbox: form["/BBox"].clone(),
        matrix: form["/Matrix"].clone(),
    }
}

fn rows(y0: f64, y1: f64) -> std::ops::Range<u32> {
    let px = |y: f64| ((HEIGHT - y) * DPI / 72.) as u32;
    px(y1)..px(y0)
}

fn cols(x0: f64, x1: f64) -> std::ops::Range<u32> {
    ((x0 * DPI / 72.).ceil() as u32)..((x1 * DPI / 72.).floor() as u32)
}

fn assert_untouched(
    before: &RgbImage,
    after: &RgbImage,
    skip: std::ops::Range<u32>,
    exact: (std::ops::Range<u32>, std::ops::Range<u32>),
    label: &str,
) {
    assert_eq!(before.dimensions(), after.dimensions());
    for (x, y, pixel) in before.enumerate_pixels() {
        if skip.contains(&y) {
            continue;
        }
        let other = after.get_pixel(x, y);
        let diff = (0..3)
            .map(|c| pixel.0[c].abs_diff(other.0[c]))
            .max()
            .unwrap();
        assert!(
            diff <= 1,
            "{label}: ({x}, {y}) {:?} -> {:?}",
            pixel.0,
            other.0
        );
        if exact.0.contains(&x) && exact.1.contains(&y) {
            assert_eq!(pixel, other, "{label}: inside the line at ({x}, {y})");
        }
    }
}

fn gaps(quads: &[f64]) -> Vec<(f64, f64)> {
    let line: Vec<_> = quads.chunks(8).skip(1).collect();
    line.windows(2)
        .map(|pair| (pair[0][2], pair[1][0]))
        .collect()
}

fn check_trim(
    original: &RgbImage,
    before_quads: &[f64],
    path: &Path,
    driver: &Driver,
    id: window::Id,
    pieces: usize,
    label: &str,
) -> RgbImage {
    qpdf_check(path);
    let file = saved(path);
    assert_eq!(file.quads.len(), 8 * (pieces + 1), "{label}");
    assert_eq!(
        &file.quads[..8],
        &before_quads[..8],
        "{label}: first line untouched"
    );
    let live = driver.viewer(id).annotation(0, ID).unwrap();
    let Kind::Markup { quads, .. } = &live.kind else {
        panic!("not a markup")
    };
    assert_eq!(quads.len(), file.quads.len() / 8, "{label}: live pieces");
    for (q, numbers) in quads.iter().zip(file.quads.chunks(8)) {
        for (point, pair) in [q.ul, q.ur, q.ll, q.lr].iter().zip(numbers.chunks(2)) {
            assert!(
                (f64::from(point.x) - pair[0]).abs() < 1e-3
                    && (HEIGHT - f64::from(point.y) - pair[1]).abs() < 1e-3,
                "{label}"
            );
        }
    }
    let second = &file.quads[8..];
    assert_eq!(&second[..2], &before_quads[8..10], "{label}: left end");
    assert_eq!(
        &second[second.len() - 6..second.len() - 4],
        &before_quads[10..12],
        "{label}: right end"
    );
    let page = render(path);
    assert_untouched(
        original,
        &page,
        rows(227., 249.),
        (cols(38., 268.), rows(300., 314.)),
        label,
    );
    for (left, right) in gaps(&file.quads) {
        for x in cols(left + 1., right - 1.) {
            for y in rows(242., 245.5) {
                assert_eq!(
                    page.get_pixel(x, y).0,
                    [255; 3],
                    "{label}: gap at ({x}, {y})"
                );
            }
        }
    }
    for x in [cols(44., 45.).start, cols(257., 258.).start] {
        let y = rows(243., 244.).start;
        assert_eq!(
            original.get_pixel(x, y),
            page.get_pixel(x, y),
            "{label}: piece at {x}"
        );
        assert_ne!(
            page.get_pixel(x, y).0,
            [255; 3],
            "{label}: piece highlighted"
        );
    }
    page
}

fn quads_of(annotation: &Annotation) -> usize {
    match &annotation.kind {
        Kind::Markup { quads, .. } => quads.len(),
        _ => 0,
    }
}

fn cut_twice_and_undo(path: &Path, label: &str) {
    let original = render(path);
    let before = saved(path);
    let mut driver = Driver::timed(15);
    let id = setup(&mut driver, path, ID);
    eraser(&mut driver, id, CircleSize::Medium);
    edit(
        &mut driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraseHighlights(true), false),
    );
    let wait_quads = |d: &mut Driver, n| {
        written(d, id, path, |marks| {
            marks.iter().any(|a| a.id == ID && quads_of(a) == n)
        });
    };
    sweep(&mut driver, id, (145., 168.), (145., 196.), true);
    wait_quads(&mut driver, 3);
    let once = check_trim(&original, &before.quads, path, &driver, id, 2, label);
    let after = saved(path);
    assert_eq!(
        (after.rect, after.bbox, after.matrix),
        (
            before.rect.clone(),
            before.bbox.clone(),
            before.matrix.clone()
        )
    );

    sweep(&mut driver, id, (225., 168.), (225., 196.), true);
    wait_quads(&mut driver, 4);
    check_trim(
        &original,
        &before.quads,
        path,
        &driver,
        id,
        3,
        &format!("{label} again"),
    );
    let twice = saved(path);
    assert_eq!(
        (twice.rect, twice.bbox, twice.matrix),
        (before.rect, before.bbox, before.matrix)
    );
    assert_eq!(gaps(&twice.quads).len(), 2);

    edit(&mut driver, id, EditMessage::Undo);
    wait_quads(&mut driver, 3);
    assert_eq!(render(path), once, "{label}: Undo to first cut");
    edit(&mut driver, id, EditMessage::Undo);
    wait_quads(&mut driver, 2);
    qpdf_check(path);
    assert_eq!(render(path), original, "{label}: Undo to original");
    assert_eq!(saved(path).quads, before.quads);
}

#[test]
fn text_eraser_keeps_untouched_lines_of_pdfkit_and_cove_highlights() {
    for (label, bytes, rewrite_cove) in [
        ("pdfkit-35", PDFKIT_35, false),
        ("pdfkit-80", PDFKIT_80, false),
        ("cove", PDFKIT_80, true),
    ] {
        let dir = crate::app::test_folder();
        let path = dir.path().join("graded.pdf");
        std::fs::write(&path, bytes).unwrap();
        if rewrite_cove {
            let mut document = MupdfEngine.open(&path).unwrap();
            let mut mark = document
                .annotations(0)
                .unwrap()
                .into_iter()
                .find(|a| a.id == ID)
                .unwrap();
            document.remove_annotation(0, ID).unwrap();
            mark.style.opacity = 0.5;
            document.add_annotation(0, &mark, None).unwrap();
            std::fs::write(&path, document.save().unwrap()).unwrap();
            drop(document);
            assert!(
                MupdfEngine
                    .open(&path)
                    .unwrap()
                    .annotations(0)
                    .unwrap()
                    .iter()
                    .any(|a| a.id == ID && quads_of(a) == 2)
            );
        }
        cut_twice_and_undo(&path, label);
    }
}
