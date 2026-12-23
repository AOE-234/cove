//! Page operations, redaction, image-to-PDF conversion, layered exports and snapshots.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    display_of, edit_doc, export_handle, markup_of, note, open_handle, page_edit, page_text,
    render_pixel, save_handle,
};

use std::path::Path;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, FieldKind, Kind, Rgb, new_id};
use prev_pdf::engine::{Bitmap, Engine, ExportOptions, LinkTarget, Reduce};
use prev_pdf::geometry::{PixelRect, Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::pages;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, PageOutcome, flatten};

const HELLO: &str = "Hello world";
const TWO: &str = "Page two text";
const ROTATED: &str = "Rotated page";

fn page_names(handle: &DocumentHandle, count: usize) -> Vec<String> {
    (0..count)
        .map(|page| {
            display_of(handle, page)
                .text()
                .unwrap()
                .lines
                .first()
                .map(|line| line.chars.iter().map(|c| c.character).collect())
                .unwrap_or_default()
        })
        .collect()
}

fn decoded_streams(path: &Path) -> Vec<Vec<u8>> {
    let document = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
    (1..document.xref_len().unwrap() as i32)
        .filter_map(|number| {
            let object = document.new_indirect(number, 0).ok()?;
            object
                .is_stream()
                .ok()?
                .then(|| object.read_stream().ok())?
        })
        .collect()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn mark(rect: Rect) -> Annotation {
    Annotation::new(new_id(), Kind::Redact, rect)
}

fn solid_bitmap(width: u32, height: u32, rgba: [u8; 4]) -> Bitmap {
    Bitmap {
        width,
        height,
        pixels: rgba.repeat((width * height) as usize),
    }
}

#[test]
fn page_rotate_remove_reorder_insert_and_crop_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let nav = common::navigation_fixture();

    // Rotate and turn back.
    let (handle, info, path) = open_handle(&dir, "nav.pdf", &nav);
    assert_eq!(info.page_sizes[0], Size::new(612.0, 792.0));
    let turned = page_edit(
        &handle,
        PageEdit::Rotate {
            pages: vec![0, 2],
            quarter_turns: 1,
        },
    );
    assert_eq!(
        (turned.info.page_sizes[0], turned.info.page_sizes[2]),
        (Size::new(792.0, 612.0), Size::new(612.0, 792.0))
    );
    let back = page_edit(
        &handle,
        PageEdit::Rotate {
            pages: vec![0, 2],
            quarter_turns: -1,
        },
    );
    assert_eq!(back.info.page_sizes, info.page_sizes);

    // Removing the last remaining pages fails.
    assert!(flatten(block_on(handle.pages(PageEdit::Remove(vec![0, 1, 2])))).is_err());

    // Remove pages, save, restore, and verify links survive on disk.
    let removed = page_edit(&handle, PageEdit::Remove(vec![2, 0]));
    assert_eq!(
        (removed.info.page_sizes.len(), page_names(&handle, 1)),
        (1, vec![TWO.to_owned()])
    );
    let PageOutcome::Removed(tokens) = removed.outcome else {
        panic!("no removal tokens");
    };
    assert_eq!(
        tokens.iter().map(|(page, _)| *page).collect::<Vec<_>>(),
        [0, 2]
    );
    save_handle(&handle, &path);
    assert_eq!(MupdfEngine.open(&path).unwrap().page_count().unwrap(), 1);
    let restored = page_edit(&handle, PageEdit::Restore(tokens));
    assert_eq!(
        (restored.info.page_sizes.len(), page_names(&handle, 3)),
        (3, vec![HELLO.into(), TWO.into(), ROTATED.into()])
    );
    save_handle(&handle, &path);
    let reopened = MupdfEngine.open(&path).unwrap();
    assert_eq!(
        (
            reopened.page_count().unwrap(),
            reopened.links(0).unwrap().len()
        ),
        (3, 2)
    );

    // Reorder preserves positional labels and reverses cleanly.
    let (handle, _, path) = open_handle(&dir, "reorder.pdf", &nav);
    let order = pages::moved_order(3, &[0], 3);
    let reordered = page_edit(&handle, PageEdit::Reorder(order.clone()));
    assert_eq!(
        reordered.info.page_labels,
        [Some("i".into()), Some("ii".into()), Some("1".into())]
    );
    assert_eq!(page_names(&handle, 3), [TWO, ROTATED, HELLO]);
    save_handle(&handle, &path);
    assert_eq!(
        MupdfEngine.open(&path).unwrap().page_size(2).unwrap(),
        Size::new(612.0, 792.0)
    );
    page_edit(&handle, PageEdit::Reorder(pages::inverse(&order)));
    assert_eq!(page_names(&handle, 3), [HELLO, TWO, ROTATED]);

    // Insert blank page and another document, then undo insertion.
    let blank = page_edit(
        &handle,
        PageEdit::InsertBlank {
            at: 1,
            size: Size::new(300.0, 400.0),
        },
    );
    assert_eq!(
        (blank.outcome, blank.info.page_sizes[1]),
        (
            PageOutcome::Inserted { at: 1, count: 1 },
            Size::new(300.0, 400.0)
        )
    );
    let (plain, _, _) = open_handle(&dir, "plain.pdf", &common::form_fixture());
    let first = page_edit(
        &plain,
        PageEdit::InsertBlank {
            at: 0,
            size: Size::new(100.0, 100.0),
        },
    );
    assert_eq!(first.info.page_labels, [None, None]);
    let moved = page_edit(&plain, PageEdit::Reorder(pages::moved_order(2, &[1], 0)));
    assert_eq!(moved.info.page_labels, [None, None]);

    let inserted = page_edit(
        &handle,
        PageEdit::Insert {
            at: 4,
            bytes: Arc::new(nav.clone()),
        },
    );
    assert_eq!(inserted.outcome, PageOutcome::Inserted { at: 4, count: 3 });
    assert_eq!(
        page_names(&handle, 7),
        [HELLO, "", TWO, ROTATED, HELLO, TWO, ROTATED]
    );
    assert_eq!(
        page_edit(&handle, PageEdit::Remove((4..7).collect()))
            .info
            .page_sizes
            .len(),
        4
    );
    save_handle(&handle, &path);
    assert_eq!(MupdfEngine.open(&path).unwrap().page_count().unwrap(), 4);

    // Crop, undo crop after save, and crop a rotated page.
    let (handle, _, path) = open_handle(&dir, "crop.pdf", &nav);
    let cropped = page_edit(
        &handle,
        PageEdit::Crop {
            pages: vec![0],
            rect: Rect::new(50.0, 60.0, 350.0, 260.0),
        },
    );
    let size = cropped.info.page_sizes[0];
    assert!((size.width - 300.0).abs() < 0.5 && (size.height - 200.0).abs() < 0.5);
    let first_line = &display_of(&handle, 0).text().unwrap().lines[0];
    assert!(
        (first_line.bounds.x0 - 22.0).abs() < 2.0,
        "{:?}",
        first_line.bounds
    );
    let PageOutcome::Cropped(before) = cropped.outcome else {
        panic!("no crop to undo");
    };
    save_handle(&handle, &path);
    assert_eq!(
        page_edit(&handle, PageEdit::SetCrop(before))
            .info
            .page_sizes[0],
        Size::new(612.0, 792.0)
    );
    let rotated = page_edit(
        &handle,
        PageEdit::Crop {
            pages: vec![2],
            rect: Rect::new(0.0, 0.0, 400.0, 100.0),
        },
    );
    let size = rotated.info.page_sizes[2];
    assert!((size.width - 400.0).abs() < 0.5 && (size.height - 100.0).abs() < 0.5);
}

#[test]
fn extracted_and_copied_pages_keep_links_annotations_and_form_fields() {
    let dir = tempfile::tempdir().unwrap();
    let (nav_handle, _, _) = open_handle(&dir, "nav.pdf", &common::navigation_fixture());
    let extracted_bytes = flatten(block_on(nav_handle.extract(vec![2, 0]))).unwrap();
    let (extracted, _, extracted_path) = open_handle(&dir, "extracted.pdf", &extracted_bytes);
    assert_eq!(page_names(&extracted, 2), [ROTATED, HELLO]);
    let reopened = MupdfEngine.open(&extracted_path).unwrap();
    assert_eq!(reopened.page_size(0).unwrap(), Size::new(792.0, 612.0));
    let links = reopened.links(1).unwrap();
    assert_eq!(links.len(), 1);
    assert!(matches!(links[0].target, LinkTarget::Uri(_)));

    let (handle, _, _) = open_handle(&dir, "form.pdf", &common::form_fixture());
    let square = Annotation::new(
        new_id(),
        Kind::Square,
        Rect::new(300.0, 300.0, 400.0, 400.0),
    );
    edit_doc(&handle, 0, Edit::Add(square.clone(), None));
    let bytes = flatten(block_on(handle.extract(vec![0]))).unwrap();
    let (copy, _, _) = open_handle(&dir, "copy.pdf", &bytes);
    let markup = markup_of(&copy, 0);
    assert!(markup.annotations.iter().any(|a| a.id == square.id));
    let mut names: Vec<&str> = markup.fields.iter().map(|f| f.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["agree", "color", "name", "size", "size"]);
    let radios: Vec<_> = markup
        .fields
        .iter()
        .filter(|f| f.kind == FieldKind::Radio)
        .cloned()
        .collect();
    let on = |f: &prev_pdf::annotation::Field| f.on_value.clone().unwrap();
    edit_doc(
        &copy,
        0,
        Edit::SetField {
            id: radios[0].id,
            value: on(&radios[0]),
        },
    );
    let edited = flatten(block_on(copy.edit(
        0,
        Edit::SetField {
            id: radios[1].id,
            value: on(&radios[1]),
        },
    )))
    .unwrap();
    let states: Vec<bool> = edited
        .snapshot
        .unwrap()
        .unwrap()
        .markup
        .fields
        .iter()
        .filter(|f| f.kind == FieldKind::Radio)
        .map(|f| f.is_on())
        .collect();
    assert_eq!(states, [false, true]);
    let inserted = page_edit(
        &handle,
        PageEdit::Insert {
            at: 1,
            bytes: Arc::new(bytes),
        },
    );
    assert_eq!(
        (
            inserted.info.page_sizes.len(),
            markup_of(&handle, 1).fields.len()
        ),
        (2, 5)
    );
}

fn redaction_fixture() -> Vec<u8> {
    let red: Vec<u8> = [255u8, 0, 0].repeat(16 * 16);
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>"
            .to_vec(),
        stream_object(
            "",
            b"BT /F1 18 Tf 72 700 Td (Visible text) Tj ET\n\
BT /F1 18 Tf 72 600 Td (SECRET-1234) Tj ET\n\
q 200 0 0 100 72 400 cm /Im1 Do Q\n\
0 0 1 rg 300 200 50 50 re f\n",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 16 /Height 16 \
/ColorSpace /DeviceRGB /BitsPerComponent 8",
            &red,
        ),
    ])
}

#[test]
fn redaction_removes_content_partial_images_and_custom_fills() {
    use mupdf::pdf::{
        PdfDocument, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions,
        PdfRedactTextMethod, PdfWriteOptions,
    };
    use mupdf::{Colorspace, Matrix, TextExtractOptions};

    // 1. Applying redactions permanently strips text, images, and drawings while keeping visible text.
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "redact.pdf", &redaction_fixture());
    for rect in [
        Rect::new(60.0, 170.0, 250.0, 200.0),
        Rect::new(60.0, 280.0, 290.0, 400.0),
        Rect::new(290.0, 530.0, 360.0, 600.0),
    ] {
        edit_doc(&handle, 0, Edit::Add(mark(rect), None));
    }
    assert_eq!(
        markup_of(&handle, 0)
            .annotations
            .iter()
            .filter(|a| a.kind == Kind::Redact)
            .count(),
        3
    );
    save_handle(&handle, &path);
    assert!(
        decoded_streams(&path)
            .iter()
            .any(|s| contains(s, b"SECRET-1234"))
    );

    assert_eq!(
        page_edit(&handle, PageEdit::ApplyRedactions).outcome,
        PageOutcome::Redacted(3)
    );
    save_handle(&handle, &path);
    let bytes = std::fs::read(&path).unwrap();
    assert!(!contains(&bytes, b"SECRET") && !contains(&bytes, b"%%EOF\n%"));
    let streams = decoded_streams(&path);
    let red_run: Vec<u8> = [255u8, 0, 0].repeat(8);
    for stream in &streams {
        assert!(!contains(stream, b"SECRET"));
        assert!(!contains(stream, &red_run));
        assert!(!contains(stream, b"0 0 1 rg"));
    }
    assert!(streams.iter().any(|s| contains(s, b"Visible text")));
    let reopened = MupdfEngine.open(&path).unwrap();
    assert!(reopened.annotations(0).unwrap().is_empty());
    assert_eq!(page_text(&*reopened.display(0).unwrap()), "Visible text");

    // 2. Partial image redaction clears only covered pixels.
    let red: Vec<u8> = [0xff, 0x00, 0x00].repeat(16);
    let partial_pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
          /Resources << /XObject << /Im1 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"q 100 0 0 100 300 250 cm /Im1 Do Q\n"),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &red,
        ),
    ]);
    let doc = PdfDocument::from_bytes(&partial_pdf).unwrap();
    {
        let mut page = doc.load_pdf_page(0).unwrap();
        page.add_redact_annotation(mupdf::Rect::new(290.0, 430.0, 352.0, 550.0))
            .unwrap();
        page.apply_redactions_with_options(PdfRedactOptions {
            image_method: PdfRedactImageMethod::Pixels,
            ..PdfRedactOptions::mupdf_default()
        })
        .unwrap();
    }
    let mut opts = PdfWriteOptions::default();
    opts.set_garbage_level(4).set_decompress(true);
    let mut out = Vec::new();
    doc.write_to_with_options(&mut out, opts).unwrap();
    let reopened = PdfDocument::from_bytes(&out).unwrap();
    assert_eq!(
        reopened.load_pdf_page(0).unwrap().images().unwrap().len(),
        1
    );
    let pix = reopened
        .load_page(0)
        .unwrap()
        .to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, true)
        .unwrap();
    let is_red = |x: usize, y: usize| {
        let i = y * pix.stride() as usize + x * pix.n() as usize;
        let s = pix.samples();
        s[i] > 200 && s[i + 1] < 60 && s[i + 2] < 60
    };
    assert!(!is_red(312, 490) && is_red(390, 490));

    // 3. Redaction overlay streams (/IC, /RO) render chosen fills and Cove marks round-trip fills.
    let fill_fixture = |fill: Option<f32>| {
        let overlay = fill.map_or(String::new(), |c| format!("/IC [{c} {c} {c}] /RO 7 0 R"));
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>".to_vec(),
            stream_object("", b"0 1 0 rg 0 0 200 200 re f BT /F1 12 Tf 50 100 Td (SECRET) Tj 0 50 Td (Public) Tj ET"),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            format!("<< /Type /Annot /Subtype /Redact /Rect [45 97 110 115] {overlay} >>").into_bytes(),
        ];
        if let Some(c) = fill {
            objects.push(stream_object(
                "/Type /XObject /Subtype /Form /BBox [45 97 110 115] /Matrix [1 0 0 1 0 0]",
                format!("q {c:.7} {c:.7} {c:.7} rg 45 97 65 18 re f Q").as_bytes(),
            ));
        }
        assemble_pdf(&objects)
    };
    let sample_rgb = |pdf_bytes: &[u8]| -> (String, [u8; 3]) {
        let saved = PdfDocument::from_bytes(pdf_bytes).unwrap();
        let page = saved.load_page(0).unwrap();
        let text = page.text(TextExtractOptions::default()).unwrap();
        let pixels = page
            .to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, true)
            .unwrap();
        let offset = 90 * pixels.stride() as usize + 70 * pixels.n() as usize;
        (
            text,
            pixels.samples()[offset..offset + 3].try_into().unwrap(),
        )
    };
    for (fill, expected) in [(None, 0), (Some(43.0 / 255.0), 43), (Some(1.0), 255)] {
        let doc = PdfDocument::from_bytes(&fill_fixture(fill)).unwrap();
        {
            let mut page = doc.load_pdf_page(0).unwrap();
            assert!(
                page.text(TextExtractOptions::default())
                    .unwrap()
                    .contains("SECRET")
            );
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
        assert!(!contains(&bytes, b"SECRET"));
        if fill.is_none() {
            assert!(contains(
                &bytes,
                b" 0 g\n45 97 m\n110 97 l\n110 115 l\n45 115 l\nf\n"
            ));
        }
        let (text, rgb) = sample_rgb(&bytes);
        assert_eq!(text.trim(), "Public");
        assert!(rgb.iter().all(|v| v.abs_diff(expected) <= 2), "{rgb:?}");
    }

    let base_doc = PdfDocument::from_bytes(&fill_fixture(None)).unwrap();
    base_doc
        .find_page(0)
        .unwrap()
        .dict_delete("Annots")
        .unwrap();
    let mut original = Vec::new();
    base_doc
        .write_to_with_options(&mut original, PdfWriteOptions::default())
        .unwrap();
    for (fill, expected) in [
        (None, 0),
        (Some(Rgb::from_rgb8(43, 43, 43)), 43),
        (Some(Rgb::WHITE), 255),
    ] {
        let mut doc = MupdfEngine.open_bytes(&original).unwrap();
        let mut m = Annotation::new("cove-mark", Kind::Redact, Rect::new(45., 85., 110., 103.));
        m.style.fill = fill;
        doc.add_annotation(0, &m, None).unwrap();
        let saved_mark = doc.save().unwrap();
        let pdf = PdfDocument::from_bytes(&saved_mark).unwrap();
        let redaction = pdf
            .load_pdf_page(0)
            .unwrap()
            .annotations()
            .next()
            .unwrap()
            .object();
        assert_eq!(
            (
                redaction.get_dict("IC").unwrap().is_some(),
                redaction.get_dict("RO").unwrap().is_some()
            ),
            (fill.is_some(), fill.is_some())
        );
        let mut reopened = MupdfEngine.open_bytes(&saved_mark).unwrap();
        assert_eq!(reopened.annotations(0).unwrap()[0].style.fill, fill);
        assert_eq!(reopened.apply_redactions().unwrap(), 1);
        let (text, rgb) = sample_rgb(&reopened.save().unwrap());
        assert_eq!((text.trim(), rgb), ("Public", [expected; 3]));
    }
}

/// The empty part of a short text box may lie past the edge of the page. Its
/// words are still where they were put, on a page turned or cut to size, and
/// in a flattened copy.
#[test]
fn a_text_box_over_the_edge_of_its_page_keeps_its_words_there() {
    for turn in [0, 90, 180, 270] {
        let dir = tempfile::tempdir().unwrap();
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 500] /CropBox [50 50 450 450] \
             /Rotate {turn} /Resources << >> >>"
        );
        let file = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            page.into_bytes(),
        ]);
        let (handle, _, _) = open_handle(&dir, "edge.pdf", &file);
        let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(365., 100., 565., 130.));
        mark.style.color = None;
        mark.style.font_size = 14.;
        mark.contents = "9/10".into();
        mark.rect = mark.fitted_text(Size::new(400., 400.));
        assert_eq!(mark.rect.x0, 365.);
        flatten(block_on(handle.edit(0, Edit::Add(mark, None)))).unwrap();
        for flat in [false, true] {
            let copy = dir.path().join(format!("copy-{flat}.pdf"));
            let options = ExportOptions {
                flatten: flat,
                ..Default::default()
            };
            export_handle(&handle, options, &copy);
            let doc = MupdfEngine.open(&copy).unwrap();
            assert_eq!(doc.annotations(0).unwrap().is_empty(), flat);
            let dark = |x: i32, width: u32| {
                let area = PixelRect {
                    x,
                    y: 100,
                    width,
                    height: 25,
                };
                let shown = doc.display(0).unwrap().render(1., area).unwrap();
                let dark = |c: &&[u8; 4]| c[0] < 110;
                shown.pixels.as_chunks::<4>().0.iter().filter(dark).count()
            };
            assert!(dark(365, 35) > 40, "turned {turn}, flat {flat}");
            assert_eq!(dark(0, 360), 0, "turned {turn}, flat {flat}");
        }
    }
}

#[test]
fn exports_encrypt_reduce_flatten_and_lift() {
    let dir = tempfile::tempdir().unwrap();
    // 1. Reduce downsamples large images cleanly while preserving the open file, and encryption locks copy.
    let size = 1000usize;
    let mut pixels = Vec::with_capacity(size * size * 3);
    for y in 0..size {
        for x in 0..size {
            pixels.extend_from_slice(&[(x * 255 / size) as u8, (y * 255 / size) as u8, 128]);
        }
    }
    let img_pdf = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 288 288] /Contents 4 0 R \
/Resources << /XObject << /Im1 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", b"q 288 0 0 288 0 0 cm /Im1 Do Q\n"),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {size} /Height {size} \
/ColorSpace /DeviceRGB /BitsPerComponent 8"
            ),
            &pixels,
        ),
    ]);
    let (handle, _, path) = open_handle(&dir, "img.pdf", &img_pdf);
    let plain = dir.path().join("plain.pdf");
    let reduced = dir.path().join("reduced.pdf");
    let locked = dir.path().join("locked.pdf");
    export_handle(&handle, ExportOptions::default(), &plain);
    export_handle(
        &handle,
        ExportOptions {
            reduce: Some(Reduce::DEFAULT),
            ..Default::default()
        },
        &reduced,
    );
    assert!(
        std::fs::metadata(&reduced).unwrap().len() * 4 < std::fs::metadata(&plain).unwrap().len()
    );
    let reduced_img = &mupdf::pdf::PdfDocument::open(reduced.to_str().unwrap())
        .unwrap()
        .load_pdf_page(0)
        .unwrap()
        .images()
        .unwrap()[0];
    assert_eq!((reduced_img.width, reduced_img.height), (600, 600));
    assert_eq!(
        mupdf::pdf::PdfDocument::open(path.to_str().unwrap())
            .unwrap()
            .load_pdf_page(0)
            .unwrap()
            .images()
            .unwrap()[0]
            .width,
        1000
    );
    let sample_px =
        |p: &Path| render_pixel(&*MupdfEngine.open(p).unwrap().display(0).unwrap(), 216, 144);
    let (before, after) = (sample_px(&plain), sample_px(&reduced));
    assert!(
        before[..3]
            .iter()
            .zip(&after[..3])
            .all(|(a, b)| a.abs_diff(*b) < 12)
    );

    export_handle(
        &handle,
        ExportOptions {
            password: Some("open sesame".into()),
            ..Default::default()
        },
        &locked,
    );
    let mut enc = MupdfEngine.open(&locked).unwrap();
    assert!(!enc.authenticate("") && enc.needs_password() && !enc.authenticate("wrong"));
    assert!(enc.authenticate("open sesame") && enc.page_count().unwrap() == 1);
    assert!(!contains(&std::fs::read(&locked).unwrap(), b"Im1 Do"));

    // 2. Flattened export draws annotations & form values into the page and hides unapplied redactions.
    let (handle, _, _) = open_handle(&dir, "form.pdf", &common::form_fixture());
    let mut square = Annotation::new(new_id(), Kind::Square, Rect::new(300., 300., 400., 400.));
    square.style.fill = Some(Rgb::new(0.0, 0.0, 1.0));
    edit_doc(&handle, 0, Edit::Add(square.clone(), None));
    edit_doc(
        &handle,
        0,
        Edit::Add(mark(Rect::new(72., 80., 300., 100.)), None),
    );
    let name_id = markup_of(&handle, 0)
        .fields
        .iter()
        .find(|f| f.name == "name")
        .unwrap()
        .id;
    edit_doc(
        &handle,
        0,
        Edit::SetField {
            id: name_id,
            value: "Ada".into(),
        },
    );
    let flat_path = dir.path().join("flat.pdf");
    export_handle(
        &handle,
        ExportOptions {
            flatten: true,
            ..Default::default()
        },
        &flat_path,
    );
    let flat = MupdfEngine.open(&flat_path).unwrap();
    assert!(flat.annotations(0).unwrap().is_empty() && flat.fields(0).unwrap().is_empty());
    let display = flat.display(0).unwrap();
    assert_eq!(&render_pixel(&*display, 350, 350)[..3], &[0, 0, 255]);
    let text = page_text(&*display);
    assert!(
        text.contains("Ada") && text.contains("Annotate this line"),
        "{text}"
    );

    // 3. Lifting an annotation splits it from the page without mutating the document.
    let (handle, _, _) = open_handle(&dir, "lift.pdf", &common::navigation_fixture());
    edit_doc(&handle, 0, Edit::Add(square.clone(), None));
    let lifted = flatten(block_on(handle.lift(0, square.id.clone()))).unwrap();
    assert_eq!(
        render_pixel(&*lifted.without, 350, 350),
        [255, 255, 255, 255]
    );
    assert!(!lifted.without.text().unwrap().lines.is_empty());
    assert_eq!(render_pixel(&*lifted.alone, 350, 350), [0, 0, 255, 255]);
    assert_eq!(render_pixel(&*lifted.alone, 100, 100)[3], 0);
    assert!(lifted.alone.text().unwrap().lines.is_empty());
    assert!(
        markup_of(&handle, 0)
            .annotations
            .iter()
            .any(|a| a.id == square.id)
    );
}

#[test]
fn images_pictures_and_selected_pages_build_valid_pdfs() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Direct image document takes markup cleanly on its annotation layer.
    let mut pixels = Vec::new();
    for _ in 0..2 {
        for x in 0..4 {
            pixels.extend_from_slice(if x < 2 {
                &[255, 0, 0, 255]
            } else {
                &[0, 255, 0, 255]
            });
        }
    }
    let bytes = prev_pdf::image_document(
        &Bitmap {
            width: 4,
            height: 2,
            pixels,
        },
        Size::new(40.0, 20.0),
    )
    .unwrap();
    let (handle, info, _) = open_handle(&dir, "img_markup.pdf", &bytes);
    assert_eq!(info.page_sizes, vec![Size::new(40.0, 20.0)]);
    let page = display_of(&handle, 0);
    assert_eq!(render_pixel(&*page, 5, 10), [255, 0, 0, 255]);
    assert_eq!(render_pixel(&*page, 35, 10), [0, 255, 0, 255]);
    let mut square = Annotation::new(new_id(), Kind::Square, Rect::new(2., 2., 12., 18.));
    square.style.fill = Some(Rgb::new(0.0, 0.0, 1.0));
    edit_doc(&handle, 0, Edit::Add(square, None));
    let layer = flatten(block_on(handle.annotation_layer(0))).unwrap();
    assert_eq!(render_pixel(&*layer, 7, 10), [0, 0, 255, 255]);
    assert_eq!(render_pixel(&*layer, 35, 10)[3], 0);

    // 2. Image page fits centered with white bands above and below.
    let fit_bytes =
        prev_pdf::image_page_document(&solid_bitmap(2, 1, [255, 0, 0, 255]), Size::new(40.0, 40.0))
            .unwrap();
    let (handle, info, _) = open_handle(&dir, "img_fit.pdf", &fit_bytes);
    assert_eq!(info.page_sizes, vec![Size::new(40.0, 40.0)]);
    let page = display_of(&handle, 0);
    for (y, expected) in [
        (5, [255, 255, 255]),
        (20, [255, 0, 0]),
        (35, [255, 255, 255]),
    ] {
        assert_eq!(render_pixel(&*page, 20, y)[..3], expected);
    }

    // 3. PictureDocument builds multi-page PDFs and select_pages repeats collated copies.
    let mut doc = prev_pdf::PictureDocument::new();
    doc.add(
        &solid_bitmap(2, 2, [255, 0, 0, 255]),
        Size::new(40.0, 20.0),
        Rect::new(0.0, 0.0, 40.0, 20.0),
    )
    .unwrap();
    doc.add(
        &solid_bitmap(2, 2, [0, 0, 255, 255]),
        Size::new(30.0, 30.0),
        Rect::new(0.0, 15.0, 30.0, 30.0),
    )
    .unwrap();
    let multi = doc.finish().unwrap();
    let (handle, info, _) = open_handle(&dir, "pics.pdf", &multi);
    assert_eq!(
        info.page_sizes,
        vec![Size::new(40.0, 20.0), Size::new(30.0, 30.0)]
    );
    for (page, x, y, expected) in [
        (0, 20, 10, [255, 0, 0]),
        (1, 15, 5, [0, 0, 255]),
        (1, 15, 25, [255, 255, 255]),
    ] {
        assert_eq!(
            render_pixel(&*display_of(&handle, page), x, y)[..3],
            expected
        );
    }

    let copies = prev_pdf::select_pages(&multi, &[1, 0, 1, 0]).unwrap();
    let (handle, info, _) = open_handle(&dir, "copies.pdf", &copies);
    assert_eq!(info.page_sizes.len(), 4);
    let reds: Vec<bool> = (0..4)
        .map(|p| render_pixel(&*display_of(&handle, p), 10, 5)[0] == 255)
        .collect();
    assert_eq!(reds, [false, true, false, true]);
}

fn layered_worksheet() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /BaseState /ON \
/OFF [7 0 R] >> >> /Outlines 9 0 R /AcroForm << /Fields [11 0 R] >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 200] /Resources << /Font << /F1 8 0 R \
>> /Properties << /Key 7 0 R >> >> /Contents 5 0 R >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 200] /Resources << /Font << /F1 8 0 R \
>> >> /Contents 6 0 R /Annots [11 0 R] >>"
            .to_vec(),
        stream_object(
            "",
            b"BT /F1 16 Tf 12 160 Td (Page one) Tj ET\n/OC /Key BDC 1 0 0 rg 20 20 90 60 re f EMC",
        ),
        stream_object("", b"BT /F1 16 Tf 12 160 Td (SECRET PAGE TWO) Tj ET"),
        b"<< /Type /OCG /Name (Answer key) >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Outlines /First 10 0 R /Last 10 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Two) /Parent 9 0 R /Dest [4 0 R /Fit] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (answer) /V (ANSWER TWO) \
/Rect [10 10 100 30] /P 4 0 R >>"
            .to_vec(),
    ])
}

fn red_on(bytes: &[u8], page: usize) -> usize {
    MupdfEngine
        .open_bytes(bytes)
        .unwrap()
        .display(page)
        .unwrap()
        .render(
            1.0,
            PixelRect {
                x: 0,
                y: 0,
                width: 240,
                height: 200,
            },
        )
        .unwrap()
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 200 && px[1] < 64)
        .count()
}

fn every_object(bytes: &[u8]) -> String {
    let document = mupdf::pdf::PdfDocument::from_bytes(bytes).unwrap();
    let mut all = String::new();
    for number in 1..document.xref_len().unwrap() as i32 {
        let Ok(object) = document.new_indirect(number, 0) else {
            continue;
        };
        all.push_str(
            &object
                .resolve()
                .ok()
                .flatten()
                .map(|o| o.to_string())
                .unwrap_or_default(),
        );
        if object.is_stream().unwrap_or(false) {
            all.push_str(&String::from_utf8_lossy(
                &object.read_stream().unwrap_or_default(),
            ));
        }
        all.push('\n');
    }
    all
}

#[test]
fn layered_selection_and_print_copy_keep_hidden_layers_and_drop_omitted_pages() {
    let original = layered_worksheet();
    assert_eq!(red_on(&original, 0), 0);
    for selected in [&[0][..], &[0, 0], &[1, 0, 0]] {
        let picked = prev_pdf::select_pages(&original, selected).unwrap();
        let doc = MupdfEngine.open_bytes(&picked).unwrap();
        assert_eq!(doc.page_count().unwrap(), selected.len());
        for (at, &from) in selected.iter().enumerate() {
            if from == 0 {
                assert_eq!(red_on(&picked, at), 0);
                assert!(
                    !doc.display(at)
                        .unwrap()
                        .search("Page one")
                        .unwrap()
                        .is_empty()
                );
            }
        }
        if !selected.contains(&1) {
            let inside = every_object(&picked);
            assert!(!inside.contains("SECRET PAGE TWO") && !inside.contains("ANSWER TWO"));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "layered.pdf", &original);
    page_edit(&handle, PageEdit::Remove(vec![1]));
    let printed = flatten(block_on(handle.print_copy())).unwrap();
    assert_eq!(
        (
            MupdfEngine
                .open_bytes(&printed)
                .unwrap()
                .page_count()
                .unwrap(),
            red_on(&printed, 0)
        ),
        (1, 0)
    );
    let inside = every_object(&printed);
    assert!(!inside.contains("SECRET PAGE TWO") && !inside.contains("ANSWER TWO"));
}

#[test]
fn export_before_autosave_signed_saves_and_rollback_safety() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Export before autosave preserves the grade in both the exported copy and saved original.
    let (handle, _, path) = open_handle(&dir, "grade.pdf", &common::navigation_fixture());
    edit_doc(&handle, 0, Edit::Add(note("Grade B", 10.0), None));
    let copy = dir.path().join("exported.pdf");
    export_handle(&handle, ExportOptions::default(), &copy);
    save_handle(&handle, &path);
    for file in [&copy, &path] {
        let doc = MupdfEngine.open(file).unwrap();
        assert!(
            doc.annotations(0)
                .unwrap()
                .iter()
                .any(|n| n.contents == "Grade B"),
            "missing grade in {file:?}"
        );
    }

    // 2. Normal save preserves signed PDF prefix bytes (and passes pdfsig if installed).
    let signed = include_bytes!("../common/signed.pdf");
    let (handle, _, path) = open_handle(&dir, "signed.pdf", signed);
    page_edit(
        &handle,
        PageEdit::Rotate {
            pages: vec![0],
            quarter_turns: 1,
        },
    );
    save_handle(&handle, &path);
    assert!(std::fs::read(&path).unwrap().starts_with(signed));
    assert_eq!(
        MupdfEngine.open(&path).unwrap().page_sizes().unwrap()[0],
        Size::new(300.0, 200.0)
    );
    if let Ok(result) = std::process::Command::new("pdfsig")
        .env("LC_ALL", "C")
        .arg(&path)
        .output()
    {
        let report = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && report.contains("Signature Validation: Signature is Valid."),
            "{report}"
        );
    }

    // 3. Invalid multi-page edits and failed restores roll back cleanly without breaking retry.
    let (handle, info, _) = open_handle(&dir, "rollback.pdf", &common::navigation_fixture());
    for change in [
        PageEdit::Rotate {
            pages: vec![0, 99],
            quarter_turns: 1,
        },
        PageEdit::Crop {
            pages: vec![0, 99],
            rect: Rect::new(20., 20., 90., 90.),
        },
        PageEdit::Reorder(vec![0, 0, 2]),
    ] {
        assert!(flatten(block_on(handle.pages(change))).is_err());
        let state = page_edit(
            &handle,
            PageEdit::Rotate {
                pages: vec![],
                quarter_turns: 1,
            },
        );
        assert_eq!(state.info.page_sizes, info.page_sizes);
        assert_eq!(page_names(&handle, 3), [HELLO, TWO, ROTATED]);
    }
    let PageOutcome::Removed(tokens) = page_edit(&handle, PageEdit::Remove(vec![0, 2])).outcome
    else {
        panic!("no removed pages");
    };
    let mut bad = tokens.clone();
    bad[1].0 = 99;
    assert!(flatten(block_on(handle.pages(PageEdit::Restore(bad)))).is_err());
    assert_eq!(page_names(&handle, 1), [TWO]);
    assert_eq!(
        (
            page_edit(&handle, PageEdit::Restore(tokens))
                .info
                .page_sizes
                .len(),
            page_names(&handle, 3)
        ),
        (3, vec![HELLO.into(), TWO.into(), ROTATED.into()])
    );
}

#[test]
fn opening_snapshot_protects_signed_original_and_rejects_short_reads() {
    let signed = include_bytes!("../common/signed.pdf");
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 200,
        height: 300,
    };
    let expected = MupdfEngine
        .open_bytes(signed)
        .unwrap()
        .display(0)
        .unwrap()
        .render(1.0, area)
        .unwrap()
        .pixels;
    for change in ["replace", "shorten", "delete", "overwrite"] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "signed.pdf", signed);
        let incoming = dir.path().join("other.pdf");
        std::fs::write(&incoming, common::navigation_fixture()).unwrap();
        match change {
            "replace" => std::fs::rename(&incoming, &path).unwrap(),
            "shorten" => std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(4096)
                .unwrap(),
            "delete" => std::fs::remove_file(&path).unwrap(),
            _ => std::fs::write(&path, common::navigation_fixture()).unwrap(),
        }
        let outside = std::fs::read(&path).ok();
        assert!(!block_on(handle.disk_matches_opened()).unwrap());
        assert_eq!(
            display_of(&handle, 0).render(1.0, area).unwrap().pixels,
            expected,
            "{change}"
        );
        page_edit(
            &handle,
            PageEdit::Rotate {
                pages: vec![0],
                quarter_turns: 1,
            },
        );
        let recovered = dir.path().join("recovered.pdf");
        save_handle(&handle, &recovered);
        drop(handle);
        assert!(
            std::fs::read(&recovered).unwrap().starts_with(signed),
            "{change}"
        );
        assert_eq!(
            MupdfEngine.open(&recovered).unwrap().page_size(0).unwrap(),
            Size::new(300., 200.)
        );
        assert_eq!(std::fs::read(path).ok(), outside);
    }

    let result = mupdf::pdf::PdfDocument::from_reader(&signed[..], signed.len() as u64 + 1);
    assert!(matches!(
        result,
        Err(mupdf::Error::Io(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof
    ));
}
