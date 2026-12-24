//! Real readers, 2× device scale, every RGBA channel exact.
//! Synthetic inputs. The two encodings of one asymmetric chart carry
//! opposite quarter-turns (JPEG EXIF 6 and HEIC irot 1).
use super::*;
use ::image::RgbaImage;
use prev::pdf::{PaperMode, viewer::Zoom};
use std::fs;

fn inputs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/common/place_tests/reading_bar_tests/ui_invariants/documents")
}

fn picture(name: &str, dark: bool) -> RgbaImage {
    let mut app = App::open_with(
        name,
        |path| {
            fs::copy(inputs().join(name), path).unwrap();
            if name.ends_with(".md") {
                fs::copy(
                    inputs().join("lenses.svg"),
                    path.with_file_name("lenses.svg"),
                )
                .unwrap();
            }
        },
        held,
    );
    let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
    app.prev.theme = theme.clone();
    let height = if name.ends_with(".md") {
        540.
    } else if name.ends_with(".pdf") {
        450.
    } else {
        300.
    };
    app.frame(TITLE_BAR, Size::new(480., height), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    // Only the Markdown fixture has a sibling (its illustration). Hide its
    // folder bar locally. Saving a preference here races other readers of
    // the shared test store and can put an error notice in the picture.
    if let Some(md) = app.prev.markdown_mut(app.doc()) {
        std::sync::Arc::make_mut(&mut md.folder.prefs).mode = ui::reading::folder::Mode::Off;
        app.settle(vec![]);
    }
    if name.ends_with(".pdf") {
        app.tell_pdf(PdfMessage::Zoom(Zoom::To(1.)));
        if dark {
            app.shortcut(Action::Paper(PaperMode::Night));
        }
        let start = Instant::now();
        loop {
            pump(&mut app);
            let viewer = app.pdf().viewer().unwrap();
            assert_eq!(viewer.page_count(), 2);
            if viewer.tile_memory().0 > 0 && (0..2).all(|p| viewer.page_tiles_ready(p)) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "missing PDF tiles"
            );
            std::thread::sleep(Duration::from_millis(3));
        }
    } else if name.ends_with(".md") {
        let bounds = diagram_selection::wait_for_picture(&mut app);
        assert!(
            bounds.y + bounds.height <= height,
            "clipped illustration: {bounds:?}"
        );
    }
    let (w, h, rgba) = render_app_rgba(&mut app, theme);
    // Keep the reading surface including its margins. The top bar has
    // its own tests and may change independently of the document.
    let mut frame = RgbaImage::from_raw(w, h, rgba).unwrap();
    ::image::imageops::crop(&mut frame, 0, 108, w, h - 108).to_image()
}

fn check(name: &str) {
    if !standing::reference_mac(name, "documents/*.png") {
        return;
    }
    let mut failures = Vec::new();
    for (tone, dark) in [("cream", false), ("espresso", true)] {
        let actual = picture(name, dark);
        let file = format!("{name}-{tone}.png");
        // Retake after a deliberate change, then check the pictures by eye.
        if std::env::var_os("PREV_RETAKE_DOCUMENT_PICTURES").is_some() {
            actual.save(inputs().join(&file)).unwrap();
            continue;
        }
        let expected = ::image::open(inputs().join(&file)).unwrap().to_rgba8();
        assert_eq!(actual.dimensions(), expected.dimensions(), "{file}");
        let mut changes = actual
            .enumerate_pixels()
            .filter(|&(x, y, p)| p != expected.get_pixel(x, y));
        if let Some((x, y, p)) = changes.next() {
            failures.push(format!(
                "{file}: {} changed pixels, first at ({x},{y}), expected {:?}, got {p:?}",
                1 + changes.count(),
                expected.get_pixel(x, y)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn pdf_forms_ink_transparency_and_rotated_page() {
    check("lab.pdf");
}

#[test]
fn svg_transparency_over_reader_background() {
    check("lenses.svg");
}

#[test]
fn markdown_table_code_and_local_illustration() {
    check("notes.md");
}

#[test]
fn heic_quarter_turn() {
    check("west.heic");
}

#[test]
fn jpeg_quarter_turn() {
    check("east.jpg");
}
