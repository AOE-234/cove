use crate::common::{assemble_pdf, stream_object};
use crate::harness::{export_handle, open_handle, picture_size, qpdf_check};
use prev_pdf::engine::{Document, Engine, ExportOptions, Reduce};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;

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
