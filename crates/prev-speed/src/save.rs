#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! The same edits, saves and exports every time, through the same calls
//! the app makes, so that two builds of one commit can be compared byte
//! for byte. Only made-up files are touched: copies of the fixtures,
//! inside `out`.

use std::path::{Path, PathBuf};

use iced::futures::executor::block_on;
use prev_image::edit::{ColorAdjust, EditStack, Operation};
use prev_image::encode::{self, SaveFormat};
use prev_image::format::ImageFormat;
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::engine::{ExportOptions, Marks, Reduce};
use prev_pdf::geometry::{PixelRect, Point, Rect};
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, flatten};

use crate::open;

fn writer(path: PathBuf) -> prev_pdf::worker::Writer {
    Box::new(move |bytes: &[u8]| std::fs::write(&path, bytes).map_err(|error| error.to_string()))
}

/// Writes the document as saved so far to `out/name`, through its own file
/// as the app does.
fn save_as(handle: &DocumentHandle, working: &Path, out: &Path, name: &str) {
    flatten(block_on(handle.save(writer(working.to_owned())))).expect("save");
    std::fs::copy(working, out.join(name)).expect("keep the saved copy");
}

fn export(handle: &DocumentHandle, options: ExportOptions, out: &Path, name: &str) {
    flatten(block_on(handle.export(options, writer(out.join(name))))).expect("export");
}

fn edit(handle: &DocumentHandle, page: usize, edit: Edit) {
    flatten(block_on(handle.edit(page, edit))).expect("edit");
}

fn marked(id: &str, kind: Kind, rect: Rect, color: Rgb) -> Annotation {
    let mut annotation = Annotation::new(id, kind, rect);
    annotation.style.color = Some(color);
    annotation.author = Some("Teacher".into());
    annotation
}

pub fn save(fixtures: &Path, out: &Path) {
    std::fs::create_dir_all(out.join("work")).expect("output folder");
    typed_packet(fixtures, out);
    scanned_packet(fixtures, out);
    photos(fixtures, out);
    println!("written to {}", out.display());
}

/// A typed packet: markup, a filled field, a turned page, a save; then a
/// redaction, a save; then exports.
fn typed_packet(fixtures: &Path, out: &Path) {
    let working = out.join("work/form.pdf");
    std::fs::copy(fixtures.join("form-3.pdf"), &working).expect("copy fixture");
    let (handle, _) = open(&working);
    let red = Rgb::new(0.85, 0.1, 0.1);
    let stroke: Vec<Point> = (0..40)
        .map(|step| {
            Point::new(
                100.0 + step as f32 * 5.0,
                300.0 + (step as f32 / 3.0).sin() * 12.0,
            )
        })
        .collect();
    edit(
        &handle,
        0,
        Edit::Add(
            marked(
                "ink-1",
                Kind::Ink(vec![stroke]),
                Rect::new(95.0, 285.0, 305.0, 315.0),
                red,
            ),
            None,
        ),
    );
    let mut comment = marked(
        "text-1",
        Kind::FreeText,
        Rect::new(320.0, 100.0, 540.0, 160.0),
        red,
    );
    comment.contents = "Good work — check your units in part 2.".into();
    edit(&handle, 0, Edit::Add(comment, None));
    edit(
        &handle,
        1,
        Edit::Add(
            marked(
                "box-1",
                Kind::Square,
                Rect::new(60.0, 400.0, 300.0, 460.0),
                red,
            ),
            None,
        ),
    );
    let markup = flatten(block_on(handle.markup(0))).expect("markup");
    let field = markup.fields.first().expect("the fixture's field").id;
    edit(
        &handle,
        0,
        Edit::SetField {
            id: field,
            value: "Ada Lovelace".into(),
        },
    );
    flatten(block_on(handle.pages(PageEdit::Rotate {
        pages: vec![1],
        quarter_turns: 1,
    })))
    .expect("rotate");
    save_as(&handle, &working, out, "typed-1-marked.pdf");

    edit(
        &handle,
        2,
        Edit::Add(
            marked(
                "redact-1",
                Kind::Redact,
                Rect::new(50.0, 60.0, 560.0, 130.0),
                red,
            ),
            None,
        ),
    );
    flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).expect("redact");
    save_as(&handle, &working, out, "typed-2-redacted.pdf");

    export(&handle, ExportOptions::default(), out, "typed-3-export.pdf");
    export(
        &handle,
        ExportOptions {
            marks: Marks::Flatten,
            ..ExportOptions::default()
        },
        out,
        "typed-4-export-flattened.pdf",
    );
    export(
        &handle,
        ExportOptions {
            pages: Some(vec![2, 0]),
            ..ExportOptions::default()
        },
        out,
        "typed-5-export-pages.pdf",
    );
    let extracted = flatten(block_on(handle.extract(vec![0, 1]))).expect("extract");
    std::fs::write(out.join("typed-6-extract.pdf"), extracted).expect("write extract");
}

/// A scanned packet: markup and a redaction over the page image, which
/// MuPDF must re-encode; then a smaller export, which recompresses every
/// image; then a page drawn to a PNG, as File > Export as images does.
fn scanned_packet(fixtures: &Path, out: &Path) {
    let working = out.join("work/scans.pdf");
    std::fs::copy(fixtures.join("scans-form-3.pdf"), &working).expect("copy fixture");
    let (handle, _) = open(&working);
    let blue = Rgb::new(0.1, 0.2, 0.8);
    edit(
        &handle,
        0,
        Edit::Add(
            marked(
                "circle-1",
                Kind::Circle,
                Rect::new(200.0, 200.0, 320.0, 260.0),
                blue,
            ),
            None,
        ),
    );
    let markup = flatten(block_on(handle.markup(0))).expect("markup");
    let field = markup.fields.first().expect("the fixture's field").id;
    edit(
        &handle,
        0,
        Edit::SetField {
            id: field,
            value: "Grace Hopper".into(),
        },
    );
    edit(
        &handle,
        1,
        Edit::Add(
            marked(
                "redact-2",
                Kind::Redact,
                Rect::new(100.0, 150.0, 400.0, 300.0),
                blue,
            ),
            None,
        ),
    );
    flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).expect("redact");
    flatten(block_on(handle.pages(PageEdit::Rotate {
        pages: vec![2],
        quarter_turns: -1,
    })))
    .expect("rotate");
    save_as(&handle, &working, out, "scans-1-marked-redacted.pdf");
    export(
        &handle,
        ExportOptions {
            reduce: Some(Reduce::DEFAULT),
            ..ExportOptions::default()
        },
        out,
        "scans-2-export-reduced.pdf",
    );
    export(
        &handle,
        ExportOptions {
            marks: Marks::Flatten,
            ..ExportOptions::default()
        },
        out,
        "scans-3-export-flattened.pdf",
    );
    let display = flatten(block_on(handle.display(0))).expect("page");
    let scale = 150.0 / 72.0;
    let (width, height) = prev_pdf::engine::page_pixels(display.size(), scale);
    let bitmap = display
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )
        .expect("render");
    let frame = prev_image::decode::Frame {
        width: bitmap.width,
        height: bitmap.height,
        pixels: bitmap.pixels,
        delay: std::time::Duration::ZERO,
    };
    for (format, name) in [
        (SaveFormat::Png, "scans-4-page.png"),
        (SaveFormat::Jpeg { quality: 85 }, "scans-5-page.jpg"),
    ] {
        let bytes = encode::encode(&frame, format).expect("encode page");
        std::fs::write(out.join(name), bytes).expect("write page image");
    }
}

/// Phone photos turned, cropped and colour-adjusted, then saved as JPEG
/// and PNG with the original's metadata carried over, as the photo window
/// does.
fn photos(fixtures: &Path, out: &Path) {
    let mut stack = EditStack::default();
    stack.push(Operation::Rotate(1));
    stack.push(Operation::Crop(prev_image::edit::CropRect {
        x: 100,
        y: 200,
        width: 2400,
        height: 3000,
    }));
    stack.set_color(ColorAdjust {
        exposure: 0.3,
        contrast: 0.2,
        saturation: 1.2,
        temperature: 0.1,
        sharpness: 0.5,
        ..ColorAdjust::default()
    });
    for (file, format) in [
        ("photo-12mp.heic", ImageFormat::Heif),
        ("photo-12mp.jpg", ImageFormat::Jpeg),
    ] {
        let original = std::fs::read(fixtures.join(file)).expect("read photo");
        let decoded = prev_image::decode::decode(&original, format).expect("decode photo");
        let edited = stack.apply(&decoded.frames[0]);
        for (save, extension) in [
            (SaveFormat::Jpeg { quality: 85 }, "jpg"),
            (SaveFormat::Png, "png"),
        ] {
            let bytes = encode::encode(&edited, save).expect("encode photo");
            let bytes = encode::carry_metadata(&original, bytes);
            std::fs::write(out.join(format!("{file}-edited.{extension}")), bytes)
                .expect("write photo");
        }
    }
}

/// Timed saving benchmark across typed PDF, scanned PDF, 12 MP photo (JPEG & PNG),
/// and Markdown atomic write, reporting median, p95, min, max and IQR.
pub fn save_bench(fixtures: &Path, out: &Path, rounds: usize) {
    use crate::scroll::ms;
    use crate::stats;
    use std::time::Instant;

    println!("=== Saving benchmark (PDF typed/scanned, Photo 12 MP JPEG/PNG, Markdown) ===");
    std::fs::create_dir_all(out.join("bench-work")).expect("output folder");
    let work = out.join("bench-work");

    let mut typed_save = Vec::new();
    let mut typed_redact_save = Vec::new();
    let mut typed_300_save = Vec::new();
    let mut scan_save = Vec::new();
    let mut scan_20_save = Vec::new();
    let mut photo_jpg_save = Vec::new();
    let mut photo_png_save = Vec::new();
    let mut md_save = Vec::new();

    // Decode 12 MP JPEG once outside the photo save-encode timing, or include edit+encode+write
    let photo_orig = std::fs::read(fixtures.join("photo-12mp.jpg")).expect("read 12mp jpg");
    let photo_dec = prev_image::decode::decode(&photo_orig, ImageFormat::Jpeg).expect("decode jpg");
    let mut stack = EditStack::default();
    stack.push(Operation::Rotate(1));
    stack.set_color(ColorAdjust {
        exposure: 0.2,
        contrast: 0.15,
        ..ColorAdjust::default()
    });
    let md_bytes = "# Graded Study Guide\n\n".repeat(2500).into_bytes();

    for round in 0..=rounds.max(5) {
        // 1. Typed PDF (3-page form): ink + text + field + rotate -> save
        let working = work.join("form.pdf");
        std::fs::copy(fixtures.join("form-3.pdf"), &working).expect("copy form");
        let (handle, _) = open(&working);
        let red = Rgb::new(0.85, 0.1, 0.1);
        let stroke: Vec<Point> = (0..40)
            .map(|s| {
                Point::new(
                    100.0 + s as f32 * 5.0,
                    300.0 + (s as f32 / 3.0).sin() * 12.0,
                )
            })
            .collect();
        edit(
            &handle,
            0,
            Edit::Add(
                marked(
                    "ink-1",
                    Kind::Ink(vec![stroke]),
                    Rect::new(95.0, 285.0, 305.0, 315.0),
                    red,
                ),
                None,
            ),
        );
        let markup = flatten(block_on(handle.markup(0))).expect("markup");
        let field = markup.fields.first().expect("field").id;
        edit(
            &handle,
            0,
            Edit::SetField {
                id: field,
                value: "Ada Lovelace".into(),
            },
        );
        let t0 = Instant::now();
        flatten(block_on(handle.save(writer(working.clone())))).expect("save typed");
        let dt_typed = ms(t0.elapsed());

        // 2. Typed PDF redaction + save
        edit(
            &handle,
            2,
            Edit::Add(
                marked(
                    "redact-1",
                    Kind::Redact,
                    Rect::new(50.0, 60.0, 560.0, 130.0),
                    red,
                ),
                None,
            ),
        );
        let t0 = Instant::now();
        flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).expect("redact");
        flatten(block_on(handle.save(writer(working.clone())))).expect("save redacted");
        let dt_redact = ms(t0.elapsed());

        // 3. Scanned PDF (3-page scanned form): circle + field + save
        let scan_working = work.join("scans.pdf");
        std::fs::copy(fixtures.join("scans-form-3.pdf"), &scan_working).expect("copy scan");
        let (shandle, _) = open(&scan_working);
        edit(
            &shandle,
            0,
            Edit::Add(
                marked(
                    "circle-1",
                    Kind::Circle,
                    Rect::new(200.0, 200.0, 320.0, 260.0),
                    Rgb::new(0.1, 0.2, 0.8),
                ),
                None,
            ),
        );
        let t0 = Instant::now();
        flatten(block_on(shandle.save(writer(scan_working.clone())))).expect("save scan");
        let dt_scan = ms(t0.elapsed());

        // 3b. Large 300-page typed PDF + 20-page scanned PDF save (real grading packet sizes)
        let pkt_working = work.join("packet-300.pdf");
        std::fs::copy(fixtures.join("packet-300.pdf"), &pkt_working).expect("copy packet-300");
        let (phandle, _) = open(&pkt_working);
        edit(
            &phandle,
            0,
            Edit::Add(
                marked(
                    "box-300",
                    Kind::Square,
                    Rect::new(60.0, 400.0, 300.0, 460.0),
                    red,
                ),
                None,
            ),
        );
        let t0 = Instant::now();
        flatten(block_on(phandle.save(writer(pkt_working.clone())))).expect("save packet-300");
        let dt_typed_300 = ms(t0.elapsed());

        let s20_working = work.join("scans-20.pdf");
        std::fs::copy(fixtures.join("scans-20.pdf"), &s20_working).expect("copy scans-20");
        let (s20handle, _) = open(&s20_working);
        edit(
            &s20handle,
            0,
            Edit::Add(
                marked(
                    "box-s20",
                    Kind::Square,
                    Rect::new(60.0, 400.0, 300.0, 460.0),
                    red,
                ),
                None,
            ),
        );
        let t0 = Instant::now();
        flatten(block_on(s20handle.save(writer(s20_working.clone())))).expect("save scans-20");
        let dt_scan_20 = ms(t0.elapsed());

        // 4. Photo 12 MP JPEG & PNG (apply edits + encode + carry metadata + atomic write)
        let t0 = Instant::now();
        let edited = stack.apply(&photo_dec.frames[0]);
        let jpg_bytes = encode::encode(&edited, SaveFormat::Jpeg { quality: 85 }).expect("jpg");
        let jpg_bytes = encode::carry_metadata(&photo_orig, jpg_bytes);
        prev_store::atomic::write(&work.join("photo-out.jpg"), &jpg_bytes).expect("write jpg");
        let dt_pjpg = ms(t0.elapsed());

        let t0 = Instant::now();
        let png_bytes = encode::encode(&edited, SaveFormat::Png).expect("png");
        let png_bytes = encode::carry_metadata(&photo_orig, png_bytes);
        prev_store::atomic::write(&work.join("photo-out.png"), &png_bytes).expect("write png");
        let dt_ppng = ms(t0.elapsed());

        // 5. Markdown atomic write (~55 KB)
        let t0 = Instant::now();
        prev_store::atomic::write(&work.join("guide.md"), &md_bytes).expect("write md");
        let dt_md = ms(t0.elapsed());

        if round > 0 {
            typed_save.push(dt_typed);
            typed_redact_save.push(dt_redact);
            typed_300_save.push(dt_typed_300);
            scan_save.push(dt_scan);
            scan_20_save.push(dt_scan_20);
            photo_jpg_save.push(dt_pjpg);
            photo_png_save.push(dt_ppng);
            md_save.push(dt_md);
        }
    }
    println!(
        "  typed PDF save (3p):          {}",
        stats::format_ms(&typed_save)
    );
    println!(
        "  typed PDF redact + save (3p): {}",
        stats::format_ms(&typed_redact_save)
    );
    println!(
        "  typed PDF save (300p):        {}",
        stats::format_ms(&typed_300_save)
    );
    println!(
        "  scanned PDF save (3p):        {}",
        stats::format_ms(&scan_save)
    );
    println!(
        "  scanned PDF save (20p, 25MB): {}",
        stats::format_ms(&scan_20_save)
    );
    println!(
        "  photo 12 MP edit+JPEG save:   {}",
        stats::format_ms(&photo_jpg_save)
    );
    println!(
        "  photo 12 MP PNG encode+save:  {}",
        stats::format_ms(&photo_png_save)
    );
    println!(
        "  Markdown 55 KB atomic save:   {}",
        stats::format_ms(&md_save)
    );
    let _ = std::fs::remove_dir_all(&work);
}
