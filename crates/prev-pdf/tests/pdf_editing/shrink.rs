use crate::common::{assemble_pdf, stream_object};
use crate::harness::{export_handle, open_handle, page_edit, picture_size, qpdf_check};
use prev_pdf::engine::{Document, Engine, ExportOptions, Marks, Reduce};
use prev_pdf::geometry::{PixelRect, Rect};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, PageEdit};

const PAGE: [u32; 2] = [612, 792];

fn first_page_on_white(document: &dyn Document, dpi: u32) -> Vec<u8> {
    let [width, height] = PAGE.map(|side| side * dpi / 72);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let sheet = document
        .display(0)
        .unwrap()
        .render(dpi as f32 / 72., area)
        .unwrap();
    let on_white = |c: u8, a: u8| c.saturating_add(255 - a);
    let dots = sheet.pixels.as_chunks::<4>().0.iter();
    dots.flat_map(|&[r, g, b, a]| [r, g, b].map(|c| on_white(c, a)))
        .collect()
}

fn page_of(contents: &str, resources: &str, more: Vec<u8>) -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << {resources} >> >>"
        )
        .into_bytes(),
        stream_object("", contents.as_bytes()),
        more,
    ])
}

#[test]
fn a_scan_made_smaller_keeps_its_small_print_and_colors() {
    let dir = tempfile::tempdir().unwrap();
    let mut words = String::from(
        "1 0 0 rg 0 732 60 60 re f 0 0.6 0 rg 552 732 60 60 re f 0 0 1 rg 0 0 60 60 re f 0 g \
BT /F 7 Tf 9 TL 70 700 Td ",
    );
    for line in 0..68 {
        words +=
            &format!("({line}. Score 87/100: 3.5 mg/dL x 1.25 = 4.375, but don't round it.) ' ");
    }
    let font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec();
    let typed = page_of(&(words + "ET"), "/Font << /F 5 0 R >>", font);
    let typed = MupdfEngine.open_bytes(&typed).unwrap();
    let scan = first_page_on_white(&*typed, 300);
    for gray in [true, false] {
        let (space, dots) = if gray {
            (
                "Gray",
                scan.as_chunks::<3>().0.iter().map(|dot| dot[1]).collect(),
            )
        } else {
            ("RGB", scan.clone())
        };
        let picture = format!(
            "/Type /XObject /Subtype /Image /Width 2550 /Height 3300 \
/ColorSpace /Device{space} /BitsPerComponent 8"
        );
        let scanned = page_of(
            "q 612 0 0 792 0 0 cm /Im0 Do Q\n",
            "/XObject << /Im0 5 0 R >>",
            stream_object(&picture, &dots),
        );
        let (handle, _, path) = open_handle(&dir, "scan.pdf", &scanned);
        let copy = dir.path().join("smaller.pdf");
        let reduce = Some(Reduce::DEFAULT);
        export_handle(
            &handle,
            ExportOptions {
                reduce,
                ..Default::default()
            },
            &copy,
        );

        assert_eq!(
            std::fs::read(&path).unwrap(),
            scanned,
            "the open file changed"
        );
        qpdf_check(&copy);
        assert!(std::fs::metadata(&copy).unwrap().len() * 10 < scanned.len() as u64);
        let file = mupdf::pdf::PdfDocument::open(copy.to_str().unwrap()).unwrap();
        assert_eq!(picture_size(&file, 0), [1275, 1650]);

        let [before, after] =
            [&path, &copy].map(|at| first_page_on_white(&*MupdfEngine.open(at).unwrap(), 150));
        let average_distance = |other: &dyn Fn(usize) -> u8| {
            let sum: u64 = (0..before.len())
                .map(|i| u64::from(before[i].abs_diff(other(i))))
                .sum();
            sum as f64 / before.len() as f64
        };
        let (change, ink) = (average_distance(&|i| after[i]), average_distance(&|_| 255));
        assert!(change < ink / 5., "{space}: {change:.2} off, of {ink:.2}");
        for (x, y) in [(60, 60), (1215, 60), (60, 1590), (1215, 1590)] {
            let at = (y * 1275 + x) * 3;
            let pairs = before[at..at + 3].iter().zip(&after[at..at + 3]);
            assert!(
                pairs.clone().all(|(a, b)| a.abs_diff(*b) < 8),
                "{space} {x},{y}: {pairs:?}"
            );
        }
    }
}

#[test]
fn reducing_a_jpeg_scan_keeps_the_original_and_reopens_at_the_new_size() {
    let dir = tempfile::tempdir().unwrap();
    let scan = page_of(
        "q 170 0 0 130 0 0 cm /Scan Do Q",
        "/XObject << /Scan 5 0 R >>",
        stream_object(
            "/Type /XObject /Subtype /Image /Width 170 /Height 130 \
             /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
            include_bytes!("../common/scan-420.jpg"),
        ),
    );
    let (handle, _, original) = open_handle(&dir, "original.pdf", &scan);
    let copy = dir.path().join("reduced.pdf");
    let options = ExportOptions {
        reduce: Some(Reduce {
            dpi: 8.,
            quality: 75,
        }),
        ..Default::default()
    };
    export_handle(&handle, options, &copy);
    assert_eq!(std::fs::read(original).unwrap(), scan);
    qpdf_check(&copy);
    let file = mupdf::pdf::PdfDocument::open(copy.to_str().unwrap()).unwrap();
    assert_eq!(picture_size(&file, 0), [88, 67]);
}

fn picture(side: usize, more: &str) -> Vec<u8> {
    let dots: Vec<_> = (0..side * side)
        .map(|at| ((at / side * 7) ^ (at % side * 13)) as u8)
        .collect();
    stream_object(
        &format!(
            "/Type /XObject /Subtype /Image /Width {side} /Height {side} \
/ColorSpace /DeviceGray /BitsPerComponent 8 {more}"
        ),
        &dots,
    )
}

fn form(content: &str, resources: &str) -> Vec<u8> {
    stream_object(
        &format!("/Type /XObject /Subtype /Form /BBox [0 0 1 1] {resources}"),
        content.as_bytes(),
    )
}

fn sheet(boxes: &str, content: usize, pictures: &str) -> Vec<u8> {
    format!(
        "<< /Type /Page /Parent 2 0 R {boxes} /Contents {content} 0 R \
/Resources << /XObject << {pictures} >> >> >>"
    )
    .into_bytes()
}

fn smaller(
    dir: &tempfile::TempDir,
    handle: &DocumentHandle,
    marks: Marks,
) -> mupdf::pdf::PdfDocument {
    let copy = dir.path().join("smaller.pdf");
    let options = ExportOptions {
        reduce: Some(Reduce::DEFAULT),
        marks,
        ..Default::default()
    };
    export_handle(handle, options, &copy);
    qpdf_check(&copy);
    mupdf::pdf::PdfDocument::open(copy.to_str().unwrap()).unwrap()
}

/// How many dots wide the picture is that `names` lead to, through forms.
fn width_of(file: &mupdf::pdf::PdfDocument, page: i32, names: &[&str]) -> i32 {
    let mut holder = file.find_page(page).unwrap();
    for name in names {
        for key in ["Resources", "XObject", *name] {
            holder = holder.get_dict(key).unwrap().expect(key);
        }
    }
    holder.get_dict("Width").unwrap().unwrap().as_int().unwrap()
}

#[test]
fn a_cropped_page_stays_as_sharp_as_the_whole_one_in_a_reduced_copy() {
    let dir = tempfile::tempdir().unwrap();
    for (boxes, wanted) in [
        ("/MediaBox [0 0 288 216]", 600),
        ("/MediaBox [0 0 288 216] /CropBox [0 0 72 72]", 600),
        (
            "/MediaBox [288 216 0 0] /CropBox [36 36 72 72] /Rotate 90",
            600,
        ),
        (
            "/MediaBox [0 0 288 216] /CropBox [0 0 72 72] /UserUnit 1.5",
            900,
        ),
        // Of the page tree.
        ("/CropBox [0 0 36 36]", 600),
        ("/MediaBox [0 0 72 72] /CropBox [0 0 288 216]", 150),
    ] {
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 216 288] >>".to_vec(),
            sheet(boxes, 4, "/Scan 5 0 R"),
            stream_object("", b"q 288 0 0 216 0 0 cm /Scan Do Q"),
            picture(1000, ""),
        ]);
        let (handle, _, path) = open_handle(&dir, "sheet.pdf", &pdf);
        let file = smaller(&dir, &handle, Marks::Keep);
        assert_eq!(width_of(&file, 0, &["Scan"]), wanted, "{boxes}");
        assert!(std::fs::read(&path).unwrap() == pdf, "{boxes}");
    }

    let scan = page_of(
        "q 612 0 0 792 0 0 cm /Scan Do Q",
        "/XObject << /Scan 5 0 R >>",
        picture(2000, ""),
    );
    let (handle, _, _) = open_handle(&dir, "scan.pdf", &scan);
    page_edit(
        &handle,
        PageEdit::Crop {
            pages: vec![0],
            rect: Rect::new(100., 100., 244., 244.),
        },
    );
    let file = smaller(&dir, &handle, Marks::Keep);
    assert_eq!(width_of(&file, 0, &["Scan"]), 1650);
}

#[test]
fn a_picture_in_a_form_is_reduced_for_the_largest_page_that_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let inner = "/Resources << /XObject << /Both 9 0 R /Small 10 0 R /Itself 7 0 R >> >>";
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        sheet("/MediaBox [0 0 72 72]", 5, "/Form 7 0 R"),
        sheet("/MediaBox [0 0 288 288]", 6, "/Outer 8 0 R"),
        stream_object("", b"q 72 0 0 72 0 0 cm /Form Do Q"),
        stream_object("", b"q 288 0 0 288 0 0 cm /Outer Do Q"),
        form("/Both Do q .5 0 0 .5 0 0 cm /Small Do Q", inner),
        form(
            "/Inner Do",
            "/Resources << /XObject << /Inner 11 0 R /None 99 0 R >> >>",
        ),
        picture(1000, ""),
        picture(900, ""),
        form(
            "/Both Do",
            "/Resources << /XObject << /Both 9 0 R /Outer 8 0 R >> >>",
        ),
    ]);
    let (handle, _, path) = open_handle(&dir, "forms.pdf", &pdf);
    for marks in [Marks::Keep, Marks::Flatten, Marks::Remove] {
        let file = smaller(&dir, &handle, marks);
        assert_eq!(width_of(&file, 0, &["Form", "Both"]), 600, "{marks:?}");
        assert_eq!(width_of(&file, 0, &["Form", "Small"]), 150, "{marks:?}");
        assert_eq!(width_of(&file, 1, &["Outer", "Inner", "Both"]), 600);
    }
    assert!(std::fs::read(&path).unwrap() == pdf);
}

#[test]
fn a_picture_blended_with_a_matte_keeps_its_dots_in_a_reduced_copy() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        sheet("/MediaBox [0 0 72 72]", 4, "/Matte 5 0 R /Soft 6 0 R"),
        stream_object(
            "",
            b"q 72 0 0 36 0 0 cm /Matte Do Q q 72 0 0 36 0 36 cm /Soft Do Q",
        ),
        picture(400, "/SMask 7 0 R"),
        picture(400, "/SMask 8 0 R"),
        picture(400, "/Matte [0]"),
        picture(400, ""),
    ]);
    let (handle, _, _) = open_handle(&dir, "matte.pdf", &pdf);
    let file = smaller(&dir, &handle, Marks::Keep);
    assert_eq!(width_of(&file, 0, &["Matte"]), 400);
    assert_eq!(width_of(&file, 0, &["Soft"]), 150);
    let page = file.find_page(0).unwrap();
    let named = page.get_dict("Resources").unwrap().unwrap();
    let named = named.get_dict("XObject").unwrap().unwrap();
    let kept = named.get_dict("Matte").unwrap().unwrap();
    let wanted: Vec<_> = (0..400 * 400)
        .map(|at| ((at / 400 * 7) ^ (at % 400 * 13)) as u8)
        .collect();
    assert!(kept.read_stream().unwrap() == wanted);
}
