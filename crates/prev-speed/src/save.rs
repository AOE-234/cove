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
use prev_pdf::engine::{ExportOptions, Reduce};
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
            flatten: true,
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
            flatten: true,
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
