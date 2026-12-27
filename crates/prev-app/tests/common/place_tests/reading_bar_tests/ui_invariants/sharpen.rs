//! The Sharpen panel, the same over a scanned page and over a photo, and the
//! ways to open it. Run by check-ui.zsh with the rest of ui_invariants.
use super::*;
use pdf_fixtures::{assemble_pdf, stream_object};
use prev::ui::reading::sharpen;

const SIZE: (u32, u32) = (420, 300);

/// A soft drawing: letters made of bars, a circle and a few shades.
fn soft_picture() -> ::image::RgbImage {
    let sharp = ::image::RgbImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let letter = y % 40 > 14 && y % 40 < 30 && (x / 3 * 7 + y / 40 * 5) % 11 < 4 && x % 29 > 3;
        let ring = (f64::from(x) - 300.).hypot(f64::from(y) - 200.);
        let ink = letter && !(200..400).contains(&x) || (60. ..64.).contains(&ring);
        ::image::Rgb(if ink {
            [38, 44, 70]
        } else if ring < 60. {
            [246, 214, 190]
        } else {
            [250, 248, 243]
        })
    });
    ::image::imageops::blur(&sharp, 1.3)
}

/// The picture as a page of its own, twice, with a page of text between.
fn scan() -> Vec<u8> {
    let picture = soft_picture();
    let page = |contents: usize| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 300] /Resources << /Font << /F 6 0 R >> /XObject << /I 7 0 R >> >> /Contents {contents} 0 R >>").into_bytes()
    };
    let whole = stream_object("", b"q 420 0 0 300 0 0 cm /I Do Q");
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        page(8),
        page(9),
        page(8),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8",
                SIZE.0, SIZE.1
            ),
            picture.as_raw(),
        ),
        whole,
        stream_object("", b"BT /F 18 Tf 40 200 Td (A page of typed text) Tj ET"),
    ])
}

fn scan_app(width: f32) -> App {
    load_ui_fonts();
    pdf_fixture_with(width, "Scan.pdf", |path| {
        std::fs::write(path, scan()).unwrap()
    })
}

fn photo(width: f32) -> App {
    load_ui_fonts();
    let mut app = App::open_with(
        "Homework.png",
        |path| soft_picture().save(path).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn shown(app: &mut App, label: &str) -> bool {
    label_bounds(app, label).is_some()
}

/// Wait until the picture is sharpened and drawn.
fn finish_sharpening(app: &mut App) {
    let started = Instant::now();
    finish(app);
    while shown(app, "Sharpening…") {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "still sharpening"
        );
        finish(app);
    }
    finish(app);
    app.settle(vec![]);
}

fn click(app: &mut App, label: &str) {
    toolbar_click_label(app, label);
    finish_sharpening(app);
}

fn undo_title(app: &App) -> String {
    app.prev.menu_state().edits.title(false)
}

/// The three ways to open the panel.
fn from_more(app: &mut App, tools: &str) {
    toolbar_click(app, iced::Point::new(app.size.width - 21., 27.));
    if !shown(app, sharpen::NAME) {
        click(app, tools);
    }
    click(app, sharpen::NAME);
}

fn from_shortcut(app: &mut App) {
    app.shortcut(Action::Sharpen);
    finish_sharpening(app);
}

fn picture_point(app: &App) -> iced::Point {
    iced::Point::new(app.size.width / 2., 260.)
}

/// The middle of the document as it is drawn, clear of every bar and panel.
fn document_pixels(app: &mut App) -> Vec<u8> {
    let theme = cove_theme(false);
    app.pointer = mouse::Cursor::Unavailable;
    let doc = app.doc();
    if app.prev.pdf_mut(doc).is_some() {
        finish_sharp(app);
    }
    let image = image_of(app, &theme);
    let (x, y) = ((app.size.width / 2.) as u32 - 150, 200);
    ::image::imageops::crop_imm(&image, 2 * x, 2 * y, 500, 400)
        .to_image()
        .into_raw()
}

#[test]
fn ui_invariant_sharpen_opens_one_panel_from_every_menu_and_stays_open_pdf() {
    opens_one_panel_and_stays_open(scan_app(1000.), "Page Tools", "Undo Sharpen Images");
}

#[test]
fn ui_invariant_sharpen_opens_one_panel_from_every_menu_and_stays_open_photo() {
    opens_one_panel_and_stays_open(photo(1000.), "Image Tools", "Undo Sharpen");
}

fn opens_one_panel_and_stays_open(mut app: App, tools: &str, undo: &str) {
    let soft = document_pixels(&mut app);
    from_more(&mut app, tools);
    for label in [
        "Sharpen",
        "Mode",
        "Strength",
        "Compare",
        sharpen::MORE_OPTIONS,
    ] {
        assert!(shown(&mut app, label), "{tools}: no {label}");
    }
    assert!(
        !shown(&mut app, "Reading Locks"),
        "it took the menu's place"
    );
    // It has already sharpened, and undoing it is one step.
    assert_eq!(undo_title(&app), undo);
    let sharp = document_pixels(&mut app);
    assert!(sharp != soft, "{tools}: nothing changed on the screen");

    // Every choice keeps the panel open.
    for label in ["Strong", "Document", "Before", "After", "Max", "Standard"] {
        click(&mut app, label);
        assert!(
            shown(&mut app, "Strength"),
            "{tools}: {label} closed the panel"
        );
    }
    // Everyday controls first, the rest behind one disclosure.
    let advanced = [
        "Upscale Detail",
        "Clean Artifacts & Noise",
        "Rescue Faint Ink & Shadows",
        sharpen::RESTORE,
    ];
    assert!(advanced.iter().all(|label| !shown(&mut app, label)));
    click(&mut app, sharpen::MORE_OPTIONS);
    assert!(advanced.iter().all(|label| shown(&mut app, label)));
    for label in ["1×", "2×"] {
        click(&mut app, label);
        assert!(shown(&mut app, "Upscale Detail"), "{tools}: {label}");
    }
    click(&mut app, sharpen::MORE_OPTIONS);
    assert!(advanced.iter().all(|label| !shown(&mut app, label)));

    // A click outside and Escape close it. The picture stays sharpened.
    toolbar_click(&mut app, iced::Point::new(120., 640.));
    assert!(!shown(&mut app, "Strength"), "{tools}: outside click");
    assert_eq!(undo_title(&app), undo);
    from_shortcut(&mut app);
    assert!(shown(&mut app, "Strength"), "{tools}: shortcut");
    dispatch_real_escape(&mut app);
    assert!(!shown(&mut app, "Strength"), "{tools}: Escape");

    // Right-click offers it under the same name, with the way back.
    let at = picture_point(&app);
    context_menus::right_click(&mut app, at);
    for label in [sharpen::NAME, sharpen::RESTORE] {
        assert!(shown(&mut app, label), "{tools}: right-click lacks {label}");
    }
    click(&mut app, sharpen::NAME);
    assert!(shown(&mut app, "Strength") && !shown(&mut app, sharpen::NAME));
    dispatch_real_escape(&mut app);
    context_menus::right_click(&mut app, at);
    click(&mut app, sharpen::RESTORE);
    assert!(document_pixels(&mut app) == soft, "{tools}: not as it was");
}

#[test]
fn ui_invariant_sharpen_compare_shows_the_original_until_the_panel_closes() {
    for mut app in [scan_app(1000.), photo(1000.)] {
        let soft = document_pixels(&mut app);
        from_shortcut(&mut app);
        let sharp = document_pixels(&mut app);
        assert!(sharp != soft);
        click(&mut app, "Before");
        assert!(
            document_pixels(&mut app) == soft,
            "Before shows the original"
        );
        click(&mut app, "After");
        assert!(document_pixels(&mut app) == sharp);
        click(&mut app, "Before");
        click(&mut app, "Standard");
        assert!(document_pixels(&mut app) == sharp, "chosen again");
        // Leaving it on Before must not leave the reader with the original.
        click(&mut app, "Before");
        dispatch_real_escape(&mut app);
        finish(&mut app);
        app.settle(vec![]);
        assert!(document_pixels(&mut app) == sharp, "closed on Before");
    }
}

#[test]
fn ui_invariant_sharpen_offers_a_copy_while_any_page_is_sharpened() {
    let mut app = scan_app(1000.);
    let offered = |app: &mut App| {
        let row = label_bounds(app, "Save Enhanced Copy…").expect("the row");
        app.pointer = mouse::Cursor::Available(row.center());
        let press = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        !app.pass(&press).is_empty()
    };
    from_shortcut(&mut app);
    click(&mut app, sharpen::MORE_OPTIONS);
    assert!(offered(&mut app));
    click(&mut app, sharpen::RESTORE);
    assert!(!offered(&mut app), "nothing is sharpened");
    click(&mut app, "Sharpen All Scanned Pages");
    click(&mut app, sharpen::RESTORE);
    assert!(offered(&mut app), "another page is still sharpened");
}

#[test]
fn ui_invariant_sharpen_panel_fits_the_smallest_window_and_names_every_choice() {
    for (mut app, more) in [
        (scan_app(1000.), "Sharpen All Scanned Pages"),
        (photo(1000.), sharpen::RESTORE),
    ] {
        app.frame(TITLE_BAR, Size::new(420., 320.), false);
        finish(&mut app);
        from_shortcut(&mut app);
        click(&mut app, sharpen::MORE_OPTIONS);
        // The panel scrolls as one, down to its last row.
        let row = label_bounds(&mut app, more).unwrap_or_else(|| panic!("no {more}"));
        let panel = |app: &mut App| {
            (app.scrollers().into_iter())
                .filter(|(_, content, _)| content.contains(row.center()))
                .min_by(|a, b| a.1.width.total_cmp(&b.1.width))
                .expect("the panel scrolls")
        };
        let (area, _, _) = panel(&mut app);
        assert!(
            area.y >= TITLE_BAR && area.y + area.height <= 320.,
            "{area:?}"
        );
        for _ in 0..12 {
            wheel_at(&mut app, area.center(), -60.);
        }
        let (area, _, offset) = panel(&mut app);
        assert!(
            area.contains((row - offset).center()),
            "{more}: {row:?} {offset:?}"
        );
        // No label is cut short.
        for label in ["Rescue Faint Ink & Shadows", "Clean Artifacts & Noise"] {
            let bounds = label_bounds(&mut app, label).unwrap();
            assert!(bounds.height < 20. && bounds.x >= 0. && bounds.x + bounds.width <= 420.);
        }
    }
}

/// The panel in the picture sweep: folded and unfolded, light and dark, over
/// a scan and a photo, on Before, and in the smallest window.
pub(super) fn audit(out: &Path) {
    let ctx = AuditCtx::new(out, 201);
    let still = |app: &mut App| app.pointer = mouse::Cursor::Unavailable;
    let mut pdf = scan_app(1040.);
    ctx.light(&mut pdf, "sharpen-pdf-before");
    from_shortcut(&mut pdf);
    still(&mut pdf);
    ctx.both(&mut pdf, "sharpen-pdf");
    click(&mut pdf, sharpen::MORE_OPTIONS);
    still(&mut pdf);
    ctx.both(&mut pdf, "sharpen-pdf-more");
    let mut photo = photo(1040.);
    from_shortcut(&mut photo);
    still(&mut photo);
    ctx.both(&mut photo, "sharpen-photo");
    click(&mut photo, "Before");
    click(&mut photo, sharpen::MORE_OPTIONS);
    still(&mut photo);
    ctx.both(&mut photo, "sharpen-photo-more");
    dispatch_real_escape(&mut photo);
    let at = picture_point(&photo);
    context_menus::right_click(&mut photo, at);
    still(&mut photo);
    ctx.light(&mut photo, "sharpen-photo-context");
    pdf.frame(TITLE_BAR, Size::new(420., 320.), false);
    finish(&mut pdf);
    still(&mut pdf);
    ctx.light(&mut pdf, "sharpen-pdf-420");
}
