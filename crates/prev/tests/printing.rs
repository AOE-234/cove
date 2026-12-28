#![allow(clippy::disallowed_methods, reason = "Only disposable test files")]

use std::path::Path;

use objc2::MainThreadMarker;
use prev_chrome::print_macos::print_to_file;
use prev_pdf::engine::{Document, Engine};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_test_kit::{PdfBuilder, fixture::stream_object};

fn shaded_page_with_a_black_corner(width: u32, height: u32) -> [Vec<u8>; 2] {
    let square = height - 60;
    [
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {{}} 0 R >>"
        )
        .into_bytes(),
        stream_object(
            "",
            format!("0.8 g 0 0 {width} {height} re f 0 g 0 {square} 60 60 re f").as_bytes(),
        ),
    ]
}

fn document(sizes: &[(u32, u32)], last_page_is_lost: bool) -> Vec<u8> {
    let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), Vec::new()];
    let mut kids = String::new();
    for &(width, height) in sizes {
        let [sheet, contents] = shaded_page_with_a_black_corner(width, height);
        let number = objects.len() + 1;
        kids += &format!("{number} 0 R ");
        let sheet = String::from_utf8(sheet).unwrap();
        objects.push(sheet.replace("{}", &(number + 1).to_string()).into_bytes());
        objects.push(contents);
    }
    if last_page_is_lost {
        kids += &format!("{} 0 R", objects.len() + 1);
        objects.push(b"<< /Type /Pages /Parent 2 0 R /Count 1 /Kids [2 0 R] >>".to_vec());
    }
    let count = sizes.len() + usize::from(last_page_is_lost);
    objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>").into_bytes();
    PdfBuilder::V1_7.assemble(&objects)
}

fn bounds(document: &dyn Document, index: usize, is: fn(u8) -> bool) -> [f32; 4] {
    let display = document.display(index).unwrap();
    let size = display.size();
    let (width, height) = (size.width as u32, size.height as u32);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let sheet = display.render(1., area).unwrap();
    let mut found = [f32::MAX, f32::MAX, 0., 0.];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            if sheet.pixels[i + 3] > 0 && is(sheet.pixels[i]) {
                let (x, y) = (x as f32, y as f32);
                found = [
                    found[0].min(x),
                    found[1].min(y),
                    found[2].max(x),
                    found[3].max(y),
                ];
            }
        }
    }
    found
}

fn printed(folder: &Path, bytes: &[u8]) -> (Result<(), String>, Box<dyn Document>, Vec<u8>) {
    let (source, out) = (folder.join("source.pdf"), folder.join("printed.pdf"));
    std::fs::write(&source, bytes).unwrap();
    let _ = std::fs::remove_file(&out);
    let main = MainThreadMarker::new().expect("AppKit prints on the main thread");
    let result = print_to_file(main, &source, &out);
    assert_eq!(
        std::fs::read(&source).unwrap(),
        bytes,
        "printing changed the file"
    );
    (
        result,
        MupdfEngine.open(&out).unwrap(),
        std::fs::read(&out).unwrap(),
    )
}

fn main() {
    prev_test_kit::on_main_thread(all);
}

fn all() {
    let folder = tempfile::tempdir().unwrap();
    let (result, paper, _) = printed(
        folder.path(),
        &document(&[(612, 792), (792, 612), (600, 600)], false),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(paper.page_count().unwrap(), 3);
    let shade = |index| bounds(&*paper, index, |c| c < 250);
    let square = |index| bounds(&*paper, index, |c| c < 60);
    let size = |[x0, y0, x1, y1]: [f32; 4]| (x1 - x0 + 1., y1 - y0 + 1.);
    let middle = |[x0, y0, x1, y1]: [f32; 4]| ((x0 + x1) / 2., (y0 + y1) / 2.);

    let (upright, mark) = (shade(0), square(0));
    let (width, height) = size(upright);
    assert!(width < height, "{upright:?}");
    assert!((mark[0] - upright[0]).abs() < 2. && (mark[1] - upright[1]).abs() < 2.);

    let (slide, mark) = (shade(1), square(1));
    let turned = size(slide);
    assert!(
        (turned.0 - width).abs() < 2. && (turned.1 - height).abs() < 2.,
        "{slide:?}"
    );
    assert!(
        (mark[0] - slide[0]).abs() < 2. && (mark[3] - slide[3]).abs() < 2.,
        "{mark:?}"
    );
    let gain = turned.1 / turned.0.min(turned.1);
    assert!(gain > 1.25, "only {gain} times larger");

    let (at, wanted) = (middle(shade(2)), middle(upright));
    assert!(
        (at.0 - wanted.0).abs() < 2. && (at.1 - wanted.1).abs() < 2.,
        "{at:?}"
    );
    assert_eq!(size(square(2)).0, size(square(2)).1);

    let (result, paper, _) = printed(folder.path(), &document(&[(612, 792)], true));
    assert_eq!(paper.page_count().unwrap(), 2);
    let told = result.expect_err("a blank sheet went unmentioned");
    let told = told.replace(['\u{2068}', '\u{2069}'], "");
    assert_eq!(
        told,
        "Page 2 could not be drawn, so its sheet came out blank."
    );
    println!("printing: ok");
}
