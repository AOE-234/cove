//! Probe the pinned MuPDF build with the same apply options Cove uses.
mod common;

use common::{assemble_pdf, stream_object};
use mupdf::pdf::{
    PdfDocument, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions,
    PdfRedactTextMethod, PdfWriteOptions,
};
use mupdf::{Colorspace, Matrix, TextExtractOptions};

fn fixture(fill: Option<f32>) -> Vec<u8> {
    let overlay = fill.map_or(String::new(), |channel| {
        format!("/IC [{channel} {channel} {channel}] /RO 7 0 R")
    });
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>".to_vec(),
        stream_object("", b"0 1 0 rg 0 0 200 200 re f BT /F1 12 Tf 50 100 Td (SECRET) Tj 0 50 Td (Public) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!("<< /Type /Annot /Subtype /Redact /Rect [45 97 110 115] {overlay} >>").into_bytes(),
    ];
    if let Some(channel) = fill {
        objects.push(stream_object(
            "/Type /XObject /Subtype /Form /BBox [45 97 110 115] /Matrix [1 0 0 1 0 0]",
            format!("q {channel:.7} {channel:.7} {channel:.7} rg 45 97 65 18 re f Q").as_bytes(),
        ));
    }
    assemble_pdf(&objects)
}

#[test]
fn overlay_stream_is_rendered_and_redacted_text_is_removed() {
    for (fill, expected) in [(None, 0), (Some(43.0 / 255.0), 43), (Some(1.0), 255)] {
        let doc = PdfDocument::from_bytes(&fixture(fill)).unwrap();
        {
            let mut page = doc.load_pdf_page(0).unwrap();
            let text = page.text(TextExtractOptions::default()).unwrap();
            assert!(text.contains("SECRET"));
            page.redact_with_options(PdfRedactOptions {
                black_boxes: true,
                image_method: PdfRedactImageMethod::Pixels,
                line_art: PdfRedactLineArtMethod::RemoveIfCovered,
                text: PdfRedactTextMethod::Remove,
            })
            .unwrap();
        }
        let mut bytes = Vec::new();
        let mut options = PdfWriteOptions::default();
        options.set_garbage_level(4).set_decompress(true);
        doc.write_to_with_options(&mut bytes, options).unwrap();
        assert!(!bytes.windows(6).any(|value| value == b"SECRET"));
        if fill.is_none() {
            let legacy = b" 0 g\n45 97 m\n110 97 l\n110 115 l\n45 115 l\nf\n";
            assert!(bytes.windows(legacy.len()).any(|value| value == legacy));
        }
        let saved = PdfDocument::from_bytes(&bytes).unwrap();
        let page = saved.load_page(0).unwrap();
        let text = page.text(TextExtractOptions::default()).unwrap();
        assert_eq!(text.trim(), "Public");
        let pixels = page
            .to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, true)
            .unwrap();
        let offset = 90 * pixels.stride() as usize + 70 * pixels.n() as usize;
        let pixel = &pixels.samples()[offset..offset + 3];
        println!("Expected {expected}, rendered {pixel:?}, extracted {text:?}");
        assert!(pixel.iter().all(|value| value.abs_diff(expected) <= 2));
    }
}

#[test]
fn cove_marks_write_a_standard_fill_and_apply_it_after_reopening() {
    use prev_pdf::annotation::{Annotation, Kind, Rgb};
    use prev_pdf::engine::Engine;
    use prev_pdf::geometry::Rect as PageRect;
    use prev_pdf::mupdf_engine::MupdfEngine;

    // Use the original page from the probe, with its pre-existing mark
    // removed, so Cove must author all of the properties on the new mark.
    let fixture = PdfDocument::from_bytes(&fixture(None)).unwrap();
    fixture.find_page(0).unwrap().dict_delete("Annots").unwrap();
    let original = save_pdf(&fixture);
    for (fill, expected) in [
        (None, 0),
        (Some(Rgb::from_rgb8(43, 43, 43)), 43),
        (Some(Rgb::WHITE), 255),
    ] {
        let mut doc = MupdfEngine.open_bytes(&original).unwrap();
        let mut mark = Annotation::new(
            "cove-mark",
            Kind::Redact,
            PageRect::new(45., 85., 110., 103.),
        );
        mark.style.fill = fill;
        doc.add_annotation(0, &mark, None).unwrap();
        let saved_mark = doc.save().unwrap();
        let pdf = PdfDocument::from_bytes(&saved_mark).unwrap();
        let page = pdf.load_pdf_page(0).unwrap();
        let redaction = page.annotations().next().unwrap().object();
        assert_eq!(redaction.get_dict("IC").unwrap().is_some(), fill.is_some());
        assert_eq!(redaction.get_dict("RO").unwrap().is_some(), fill.is_some());
        let mut reopened = MupdfEngine.open_bytes(&saved_mark).unwrap();
        assert_eq!(reopened.annotations(0).unwrap()[0].style.fill, fill);
        assert_eq!(reopened.apply_redactions().unwrap(), 1);
        let result = reopened.save().unwrap();
        if let Some(out) = std::env::var_os("COVE_MARKUP_PDF_EVIDENCE") {
            let folder = std::path::PathBuf::from(out);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("T8-redacted-{expected}.pdf")), &result).unwrap();
        }
        let pdf = PdfDocument::from_bytes(&result).unwrap();
        let page = pdf.load_page(0).unwrap();
        assert_eq!(
            page.text(TextExtractOptions::default()).unwrap().trim(),
            "Public"
        );
        let pixels = page
            .to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, true)
            .unwrap();
        let offset = 90 * pixels.stride() as usize + 70 * pixels.n() as usize;
        assert_eq!(pixels.samples()[offset..offset + 3], [expected; 3]);
    }
}

fn save_pdf(doc: &PdfDocument) -> Vec<u8> {
    let mut bytes = Vec::new();
    doc.write_to_with_options(&mut bytes, PdfWriteOptions::default())
        .unwrap();
    bytes
}
