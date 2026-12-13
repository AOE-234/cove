//! A partial erase keeps the highlight's own drawing and only clips it.
//!
//! Apple PDFKit (Preview) keeps a highlight's opacity inside its appearance
//! stream, not on the annotation. Redrawing the surviving pieces would turn
//! the untouched lines fully opaque, so these tests read the saved file back
//! with Poppler and qpdf and compare the untouched line pixel for pixel.

use super::*;
use ::image::RgbImage;
use std::process::Command;

/// Written by Apple PDFKit with the same two-line highlight at 35% and 80%:
/// the opacity is an ExtGState inside the appearance, with no /CA. One edit
/// since: the page's Helvetica, which PDFKit kept inline, is now its own
/// object 10 (problem 71: MuPDF can crash comparing inline fonts while a
/// parallel test's document closes). The highlight objects are as written.
const PDFKIT_35: &[u8] = include_bytes!("pdfkit-highlight-35.pdf");
const PDFKIT_80: &[u8] = include_bytes!("pdfkit-highlight-80.pdf");
const ID: &str = "mac-highlight";
/// Page height in points; the fixtures' MediaBox is [0 0 340 420].
const HEIGHT: f64 = 420.;
const DPI: f64 = 144.;

/// The page rendered by Poppler at 144 dpi.
fn render(path: &Path) -> RgbImage {
    let dir = tempfile::tempdir().unwrap();
    let prefix = dir.path().join("page");
    let out = Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", "144"])
        .arg(path)
        .arg(&prefix)
        .output()
        .expect("Poppler's pdftoppm is needed to read the saved file back");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    ::image::open(prefix.with_extension("png"))
        .unwrap()
        .to_rgb8()
}

fn qpdf_check(path: &Path) {
    let out = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("qpdf is needed to read the saved file back");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// What qpdf reads for the highlight: QuadPoints, Rect, and the normal
/// appearance's BBox and Matrix (as qpdf prints them).
struct Saved {
    quads: Vec<f64>,
    rect: Vec<f64>,
    bbox: serde_json::Value,
    matrix: serde_json::Value,
}

fn saved(path: &Path) -> Saved {
    let out = Command::new("qpdf")
        .args(["--json=2", "--json-key=qpdf"])
        .arg(path)
        .output()
        .expect("qpdf is needed to read the saved file back");
    assert!(out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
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

/// Pixel rows (top-down) of a PDF y range in points.
fn rows(y0: f64, y1: f64) -> std::ops::Range<u32> {
    let px = |y: f64| ((HEIGHT - y) * DPI / 72.) as u32;
    px(y1)..px(y0)
}

fn cols(x0: f64, x1: f64) -> std::ops::Range<u32> {
    ((x0 * DPI / 72.).ceil() as u32)..((x1 * DPI / 72.).floor() as u32)
}

/// Compares two renders. Outside `skip` (a band of pixel rows) no channel
/// may move by more than one level; inside `exact` nothing may move.
fn assert_untouched(
    before: &RgbImage,
    after: &RgbImage,
    skip: std::ops::Range<u32>,
    exact: (std::ops::Range<u32>, std::ops::Range<u32>),
    label: &str,
) {
    assert_eq!(before.dimensions(), after.dimensions());
    let mut worst = 0;
    for (x, y, pixel) in before.enumerate_pixels() {
        if skip.contains(&y) {
            continue;
        }
        let other = after.get_pixel(x, y);
        let diff = (0..3)
            .map(|c| pixel.0[c].abs_diff(other.0[c]))
            .max()
            .unwrap();
        worst = worst.max(diff);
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
    eprintln!("{label}: largest change outside the cut line is {worst} level(s)");
}

/// The x ranges (points) of the gaps between the second line's pieces.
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
    let first = saved_original(before_quads);
    // QuadPoints are exactly the kept pieces the viewer holds.
    assert_eq!(file.quads.len(), 8 * (pieces + 1), "{label}");
    assert_eq!(&file.quads[..8], first, "{label}: first line untouched");
    let viewer = driver.pdf(id).unwrap().viewer().unwrap();
    let live = viewer.annotation(0, ID).unwrap();
    let Kind::Markup { quads, .. } = &live.kind else {
        panic!("not a markup")
    };
    // The window holds as many pieces as the file; zip alone would stop at
    // the shorter list and miss a missing piece.
    assert_eq!(quads.len(), file.quads.len() / 8, "{label}: live pieces");
    for (q, numbers) in quads.iter().zip(file.quads.chunks(8)) {
        for (point, pair) in [q.ul, q.ur, q.ll, q.lr].iter().zip(numbers.chunks(2)) {
            assert!((f64::from(point.x) - pair[0]).abs() < 1e-3, "{label}");
            assert!(
                (HEIGHT - f64::from(point.y) - pair[1]).abs() < 1e-3,
                "{label}"
            );
        }
    }
    // The second line keeps its natural ends and gains flat cut edges.
    let second = &file.quads[8..];
    assert_eq!(&second[..2], &before_quads[8..10], "{label}: left end");
    let last = &second[second.len() - 8..];
    assert_eq!(&last[2..4], &before_quads[10..12], "{label}: right end");
    let page = render(path);
    // Everything but the cut line renders as before, and the first line's
    // inside is identical to the last level.
    assert_untouched(
        original,
        &page,
        // The cut line, plus a point for its anti-aliased edge.
        rows(227., 249.),
        (cols(38., 268.), rows(300., 314.)),
        label,
    );
    // The cut shows paper in the band above the letters.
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
    // The kept pieces of the cut line still look as they did.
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
            "{label}: piece at {x} is highlighted"
        );
    }
    page
}

/// The first line's eight numbers.
fn saved_original(quads: &[f64]) -> &[f64] {
    &quads[..8]
}

/// Cuts the second line twice, checking the saved file each time, then
/// undoes both cuts back to the original pixels.
fn cut_twice_and_undo(path: &Path, label: &str) {
    let original = render(path);
    let before = saved(path);
    let mut driver = Driver::new();
    let id = setup(&mut driver, path, ID);
    eraser(&mut driver, id, CircleSize::Medium);
    edit(
        &mut driver,
        id,
        EditMessage::ToolSetting(ToolSetting::EraseHighlights(true), false),
    );
    // Second line: PDF y 228-248, top-down 172-192.
    sweep(&mut driver, id, (145., 168.), (145., 196.), true);
    written(&mut driver, id, path, |marks| {
        marks.iter().any(|a| a.id == ID && quads_of(a) == 3)
    });
    evidence(path, &format!("{label}-cut.pdf"));
    let once = check_trim(&original, &before.quads, path, &driver, id, 2, label);
    let after = saved(path);
    assert_eq!(after.rect, before.rect, "{label}: Rect kept");
    assert_eq!(after.bbox, before.bbox, "{label}: BBox kept");
    assert_eq!(after.matrix, before.matrix, "{label}: Matrix kept");

    // A second cut of the same highlight.
    sweep(&mut driver, id, (225., 168.), (225., 196.), true);
    written(&mut driver, id, path, |marks| {
        marks.iter().any(|a| a.id == ID && quads_of(a) == 4)
    });
    evidence(path, &format!("{label}-cut-twice.pdf"));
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
    assert_eq!(twice.rect, before.rect);
    assert_eq!(twice.bbox, before.bbox);
    assert_eq!(twice.matrix, before.matrix);
    assert_eq!(gaps(&twice.quads).len(), 2);

    // Undo returns to the first cut exactly, then to the original.
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, path, |marks| {
        marks.iter().any(|a| a.id == ID && quads_of(a) == 3)
    });
    assert_eq!(render(path), once, "{label}: Undo to the first cut");
    edit(&mut driver, id, EditMessage::Undo);
    written(&mut driver, id, path, |marks| {
        marks.iter().any(|a| a.id == ID && quads_of(a) == 2)
    });
    qpdf_check(path);
    assert_eq!(render(path), original, "{label}: Undo to the original");
    assert_eq!(saved(path).quads, before.quads);
    evidence(path, &format!("{label}-undo.pdf"));
}

fn quads_of(annotation: &Annotation) -> usize {
    match &annotation.kind {
        Kind::Markup { quads, .. } => quads.len(),
        _ => 0,
    }
}

fn pdfkit(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graded.pdf");
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

#[test]
fn text_eraser_keeps_untouched_lines_of_an_apple_pdfkit_highlight_at_35_percent() {
    let (_dir, path) = pdfkit(PDFKIT_35);
    evidence(&path, "pdfkit-35-original.pdf");
    cut_twice_and_undo(&path, "pdfkit-35");
}

#[test]
fn text_eraser_keeps_untouched_lines_of_an_apple_pdfkit_highlight_at_80_percent() {
    let (_dir, path) = pdfkit(PDFKIT_80);
    evidence(&path, "pdfkit-80-original.pdf");
    cut_twice_and_undo(&path, "pdfkit-80");
}

#[test]
fn text_eraser_keeps_untouched_lines_of_a_cove_highlight() {
    // The same two lines highlighted by Cove itself (MuPDF's appearance,
    // opacity on the annotation and in its drawing).
    let (_dir, path) = pdfkit(PDFKIT_80);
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
    let reread = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert!(reread.iter().any(|a| a.id == ID && quads_of(a) == 2));
    evidence(&path, "cove-original.pdf");
    cut_twice_and_undo(&path, "cove");
}
