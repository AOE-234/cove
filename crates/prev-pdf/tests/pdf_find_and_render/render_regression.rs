//! Render regression against stored grayscale references (`PREV_CORPUS`, `PREV_CORPUS_REQUIRED`, `PREV_CORPUS_UPDATE`).

use prev_pdf::engine::{Engine, page_pixels};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;
use std::path::{Path, PathBuf};

const REFERENCE_WIDTH: f32 = 128.0;
const PIXEL_TOLERANCE: u8 = 40;
const MAX_DIFFERING: f64 = 0.015;

struct Gray {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

fn render_first_page(path: &Path) -> Gray {
    let doc = MupdfEngine
        .open(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let display = doc.display(0).unwrap();
    let scale = REFERENCE_WIDTH / display.size().width;
    let (width, height) = page_pixels(display.size(), scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let pixels = display
        .render(scale, area)
        .unwrap()
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            ((u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000) as u8
        })
        .collect();
    Gray {
        width: width as usize,
        height: height as usize,
        pixels,
    }
}

fn read_pgm(path: &Path) -> Option<Gray> {
    let bytes = std::fs::read(path).ok()?;
    let (mut fields, mut start, mut i) = (Vec::new(), 0, 0);
    while fields.len() < 4 && i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            if i > start {
                fields.push(std::str::from_utf8(&bytes[start..i]).ok()?);
            }
            start = i + 1;
        }
        i += 1;
    }
    if fields.first().copied() != Some("P5") || fields.len() < 4 {
        return None;
    }
    let (width, height) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    Some(Gray {
        width,
        height,
        pixels: bytes.get(start..start + width * height)?.to_vec(),
    })
}

fn unmatched_share(from: &Gray, to: &Gray) -> f64 {
    let at = |img: &Gray, x: i64, y: i64| {
        img.pixels[y.clamp(0, img.height as i64 - 1) as usize * img.width
            + x.clamp(0, img.width as i64 - 1) as usize]
    };
    let unmatched = (0..from.height as i64)
        .flat_map(|y| (0..from.width as i64).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let v = at(from, x, y);
            !(-1..=1)
                .any(|dy| (-1..=1).any(|dx| v.abs_diff(at(to, x + dx, y + dy)) <= PIXEL_TOLERANCE))
        })
        .count();
    unmatched as f64 / (from.width * from.height) as f64
}

fn differing_share(actual: &Gray, expected: &Gray) -> f64 {
    unmatched_share(actual, expected).max(unmatched_share(expected, actual))
}

#[test]
fn first_pages_match_references() {
    let Some(corpus) = std::env::var_os("PREV_CORPUS").map(PathBuf::from) else {
        assert!(
            std::env::var_os("PREV_CORPUS_REQUIRED").is_none(),
            "PREV_CORPUS is not set"
        );
        eprintln!("skipping render regression: PREV_CORPUS is not set");
        return;
    };
    let update = std::env::var_os("PREV_CORPUS_UPDATE").is_some();
    let refs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/render-corpus/refs");
    let mut failures = Vec::new();
    for name in include_str!("../render-corpus/files.sha256")
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
    {
        let actual = render_first_page(&corpus.join(name));
        let reference = refs.join(format!("{}.pgm", name.trim_end_matches(".pdf")));
        if update {
            let mut out = format!("P5\n{} {}\n255\n", actual.width, actual.height).into_bytes();
            out.extend_from_slice(&actual.pixels);
            std::fs::write(&reference, out).unwrap();
            continue;
        }
        match read_pgm(&reference) {
            None => failures.push(format!("{name}: no reference image")),
            Some(exp) if (exp.width, exp.height) != (actual.width, actual.height) => {
                failures.push(format!(
                    "{name}: size {}x{} instead of {}x{}",
                    actual.width, actual.height, exp.width, exp.height
                ))
            }
            Some(exp) => {
                let share = differing_share(&actual, &exp);
                if share > MAX_DIFFERING {
                    failures.push(format!("{name}: {:.1}% of pixels differ", share * 100.0));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "render regressions:\n{}",
        failures.join("\n")
    );
}

#[test]
fn comparison_catches_blank_pages() {
    let striped = |r| Gray {
        width: 20,
        height: 20,
        pixels: (0..400).map(|i| if i % 3 == r { 0 } else { 255 }).collect(),
    };
    let (page, shifted) = (striped(0), striped(1));
    let blank = Gray {
        width: 20,
        height: 20,
        pixels: vec![255; 400],
    };
    assert_eq!(differing_share(&page, &page), 0.0);
    assert!(differing_share(&blank, &page) > MAX_DIFFERING);
    assert!(differing_share(&page, &blank) > MAX_DIFFERING);
    assert!(differing_share(&shifted, &page) <= MAX_DIFFERING);
}
