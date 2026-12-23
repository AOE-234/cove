//! Documents as each reader draws them at 200%, against pictures
//! kept beside them. The two photos are one chart that is not symmetric,
//! turned a quarter each way (JPEG EXIF 6 and HEIC irot 1).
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
    // As wide as the kept pictures.
    app.frame(TITLE_BAR, Size::new(480., height), false);
    app.deliver(vec![Message::ScaleFactor(app.id, 2.)]);
    finish(&mut app);
    // Keep document reference pictures independent of the auto-hiding folder bar's arrival peek.
    app.shortcut(Action::FolderBar(ui::reading::folder::Mode::Off));
    finish(&mut app);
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
    }
    // The page with its margins, below the bar. A note's text is as wide and
    // tall as the PC's own font, so there only the illustration is compared.
    let shown = if name.ends_with(".md") {
        let bounds = diagram_selection::wait_for_picture(&mut app);
        assert!(
            bounds.y + bounds.height <= height,
            "clipped illustration: {bounds:?}"
        );
        bounds
    } else {
        Rectangle::new(iced::Point::new(0., 54.), Size::new(480., height - 54.))
    };
    let mut frame = image_of(&mut app, &theme);
    let [x, y, w, h] =
        [shown.x, shown.y, shown.width, shown.height].map(|v| (v * 2.).round() as u32);
    ::image::imageops::crop(&mut frame, x, y, w, h).to_image()
}

/// The average colour of each square of 16 pixels.
fn squares(img: &RgbaImage) -> Vec<[u8; 3]> {
    let (w, h) = (img.width().div_ceil(16), img.height().div_ceil(16));
    let mut sums = vec![[0u32; 4]; (w * h) as usize];
    for (x, y, p) in img.enumerate_pixels() {
        let sum = &mut sums[(y / 16 * w + x / 16) as usize];
        for c in 0..3 {
            sum[c] += u32::from(p[c]);
        }
        sum[3] += 1;
    }
    sums.iter()
        .map(|s| [0, 1, 2].map(|c| (s[c] / s[3]) as u8))
        .collect()
}

/// Compares each square's average, which a missing, misplaced, turned or
/// wrongly coloured part changes and the softness of an edge does not.
fn check(name: &str) {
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
        for (i, (now, was)) in squares(&actual)
            .into_iter()
            .zip(squares(&expected))
            .enumerate()
        {
            if !rgb_near(now, was, 12) {
                failures.push(format!("{file}, square {i}: {was:?} became {now:?}"));
            }
        }
        if !failures.is_empty() {
            let drawn = std::env::temp_dir().join(&file);
            actual.save(&drawn).unwrap();
            failures.push(format!("what was drawn is in {}", drawn.display()));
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
fn markdown_local_illustration() {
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
