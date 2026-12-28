use super::*;
use iced::keyboard::key::Named;
use prev_test_kit::{fixture::stream_object, place::press_key, reading::*};

const FIRST: &str = "Trace the evidence from the diagram to the conclusion. Explain the steps clearly and include the units in the final calculation.";
const LAST: &str = "Check the last line.";

fn worksheet() -> Vec<u8> {
    let widget = |body: &str| {
        format!("<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 {body} >>").into_bytes()
    };
    prev_test_kit::PdfBuilder::V1_7.assemble(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /NeedAppearances true /Fields [6 0 R 7 0 R 8 0 R 17 0 R 11 0 R 14 0 R 15 0 R 16 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Tabs /R /Annots [15 0 R 14 0 R 11 0 R 10 0 R 9 0 R 8 0 R 7 0 R 6 0 R 16 0 R] >>".to_vec(),
        stream_object("", b"0.15 0.22 0.27 rg BT /F1 24 Tf 60 712 Td (Practice review) Tj ET
BT /F1 12 Tf 60 660 Td (Score) Tj 0 -60 Td (Feedback) Tj 0 -76 Td (Reviewed) Tj 0 -46 Td (Next step) Tj 0 -48 Td (Result) Tj 0 -245 Td (Topic) Tj ET
BT /F1 12 Tf 198 478 Td (Revise) Tj 100 0 Td (Complete) Tj ET
0.55 G 0.8 w 170 652 100 26 re 170 569 228 45 re 170 520 18 18 re S q 1 0 0 1 9 0 cm 179 483 m 179 488 175 492 170 492 c 165 492 161 488 161 483 c 161 478 165 474 170 474 c 175 474 179 478 179 483 c
279 483 m 279 488 275 492 270 492 c 265 492 261 488 261 483 c 261 478 265 474 270 474 c 275 474 279 478 279 483 c S Q 170 422 180 26 re 170 177 180 26 re S"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        widget("/FT /Tx /T (score) /Ff 2 /MaxLen 3 /Rect [170 652 270 678] /DA (/Helv 14 Tf 0 g)"),
        widget("/FT /Tx /Ff 4096 /T (comments) /Rect [170 569 398 614] /DA (/Helv 0 Tf 0 g)"),
        widget("/FT /Btn /T (reviewed) /Rect [170 520 188 538] /V /Off /AS /Off /AP << /N << /Yes 12 0 R /Off 13 0 R >> >>"),
        widget("/Parent 17 0 R /Rect [170 474 188 492] /AS /Off /AP << /N << /Revise 18 0 R /Off 13 0 R >> >>"),
        widget("/Parent 17 0 R /Rect [270 474 288 492] /AS /Off /AP << /N << /Complete 18 0 R /Off 13 0 R >> >>"),
        widget("/FT /Ch /Ff 131072 /T (result) /Rect [170 422 350 448] /Opt [[(A) (Almost)] [(P) (Passed)]] /V (A) /DA (/Helv 12 Tf 0 g)"),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 18 18]", b"2 w 3 9 m 8 4 l 15 15 l S"),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 18 18]", b""),
        widget("/FT /Tx /Ff 1 /T (fixed) /Rect [370 422 440 448] /V (Fixed)"),
        widget("/FT /Ch /Ff 393216 /T (topic) /Rect [170 177 350 203] /Opt [(Other)] /DA (/Helv 12 Tf 0 g)"),
        widget("/FT /Tx /Ff 1 /T (code) /Rect [370 652 440 678] /V (Lab)"),
        b"<< /FT /Btn /T (step) /Ff 49152 /V /Off /Kids [9 0 R 10 0 R] >>".to_vec(),
        stream_object("/Type /XObject /Subtype /Form /BBox [0 0 18 18]", b"14 9 m 14 12 12 14 9 14 c 6 14 4 12 4 9 c 4 6 6 4 9 4 c 12 4 14 6 14 9 c f"),
    ])
}

#[test]
fn keyboard_form_survives_immediate_close() {
    let mut app = pdf_fixture_with(900., "Review.pdf", |path| {
        std::fs::write(path, worksheet()).unwrap()
    });
    let path = app.pdf().path().to_owned();
    press_key(&mut app, Named::Tab);
    assert_eq!(
        app.viewer().edit.field.as_ref().unwrap().field.name,
        "score"
    );
    type_text_in_app(&mut app, "1000");
    press_key(&mut app, Named::Tab);
    type_text_in_app(&mut app, FIRST);
    app.settle(vec![named_key(Named::Enter)]);
    type_text_in_app(&mut app, LAST);
    assert!(app.pdf().blocks_shortcut_input());
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Space);
    assert!(!app.pdf().blocks_shortcut_input(), "letter shortcuts");
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Space);
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::ArrowDown);
    press_key(&mut app, Named::Tab);
    finish(&mut app);
    let viewer = app.viewer();
    let focused = viewer.edit.field.as_ref().unwrap();
    let (x, y) = viewer
        .layout
        .to_document(0, focused.field.rect.center())
        .unwrap();
    assert!(
        viewer.view.contains(x, y),
        "Tab must scroll the next field into view"
    );
    assert!(!viewer.has_edits_in_flight());
    type_text_in_app(&mut app, "Forces");
    let mut driver = Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, LIMIT);
    let fields = qpdf_fields(&path);
    for (name, expected) in [
        ("score", "100"),
        ("comments", &format!("{FIRST}\n{LAST}")),
        ("reviewed", "/Yes"),
        ("step", "/Complete"),
        ("result", "P"),
        ("fixed", "Fixed"),
        ("topic", "Forces"),
    ] {
        assert!(
            fields.iter().any(|(n, _, v)| n == name && v == expected),
            "{name}: {fields:?}"
        );
    }
    check_appearance(&path);
}

fn check_appearance(path: &Path) {
    let pdf = qpdf_whole_file(path);
    assert!(!pdf.contains("/NeedAppearances true"));
    assert!(pdf.contains("/Ff 2\n") && pdf.contains("/MaxLen 3"));
    assert!(pdf.contains("(Passed) Tj") && pdf.contains("(Check the last line.) Tj"));
    let output = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Passed") && text.contains(LAST), "{text}");
}

#[test]
fn tab_follows_widget_order_across_pages_and_escape_finishes_the_field() {
    let mut app = pdf_fixture_with(780., "Booklet.pdf", |path| {
        std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&[
            b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 8 0 R >> >> >> >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /Resources << >> >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 2000] /Tabs /A /Annots [6 0 R 5 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [7 0 R] >>".to_vec(),
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /Ff 8192 /T (secret) /Rect [72 1900 300 1928] /MaxLen 4 /P 3 0 R >>".to_vec(),
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (first) /Rect [72 1700 300 1728] /P 3 0 R >>".to_vec(),
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (last) /Rect [72 700 300 728] /P 4 0 R >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ])).unwrap();
    });
    let path = app.pdf().path().to_owned();
    press_key(&mut app, Named::Tab);
    assert_eq!(
        app.viewer().edit.field.as_ref().unwrap().field.name,
        "first"
    );
    type_text_in_app(&mut app, "Review");
    press_key(&mut app, Named::Tab);
    type_text_in_app(&mut app, "57123");
    press_key(&mut app, Named::Tab);
    finish(&mut app);
    assert_eq!(app.viewer().edit.field.as_ref().unwrap().page, 1);
    type_text_in_app(&mut app, "Done");
    app.send(Message::Key(
        app.id,
        Key::Named(Named::Tab),
        Modifiers::SHIFT,
    ));
    finish(&mut app);
    assert_eq!(app.viewer().edit.field.as_ref().unwrap().value, "5712");
    app.settle(vec![named_key(Named::Escape)]);
    app.send(Message::EscapeCaptured(app.id));
    assert!(app.viewer().edit.field.is_none());
    app.shortcut(Action::Undo);
    finish(&mut app);
    assert!(app.viewer().markup[&1].fields[0].value.is_empty());
    app.shortcut(Action::Redo);
    finish(&mut app);
    let mut driver = Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, LIMIT);
    let fields = qpdf_fields(&path);
    assert!(fields.contains(&("first".into(), 1, "Review".into())));
    assert!(fields.contains(&("last".into(), 2, "Done".into())));
    assert!(fields.contains(&("secret".into(), 1, "5712".into())));
    let pdf = qpdf_whole_file(&path);
    assert!(!pdf.contains("(5712) Tj") && pdf.contains("(****) Tj"));
}

#[test]
fn an_answer_is_typed_on_the_pages_own_paper() {
    use prev::ui::reading::paper::PaperMode;
    use prev_test_kit::rgba::{max_contrast_in_rect, wcag_contrast};

    let mut app = pdf_fixture_with(900., "Review.pdf", |path| {
        std::fs::write(path, worksheet()).unwrap()
    });
    load_toolbar_picture_fonts();
    for (typed, view) in [("87", "score"), ("Show your work.", "comment")] {
        press_key(&mut app, Named::Tab);
        type_text_in_app(&mut app, typed);
        for paper in [PaperMode::Night, PaperMode::Hearth, PaperMode::Original] {
            app.shortcut(Action::Paper(paper));
            finish(&mut app);
            let canvas = app.scroller().0;
            let viewer = app.viewer();
            let field = viewer.edit.field.as_ref().expect("still typing").field.rect;
            let (x, y) = viewer
                .layout
                .to_document(0, prev_pdf::geometry::Point::new(field.x0, field.y0))
                .unwrap();
            let scale = prev::pdf::layout::points_to_pixels(viewer.layout.zoom);
            let inside_outline = iced::Rectangle {
                x: canvas.x + x - viewer.view.x + 3.,
                y: canvas.y + y - viewer.view.y + 3.,
                width: field.width() * scale - 6.,
                height: field.height() * scale - 6.,
            };
            let [r, g, b, _] = paper.page();
            let (w, h, rgba) = render_app_rgba(&mut app, cove_theme(paper == PaperMode::Night));
            let at = |x: f32, y: f32| {
                let i = ((y * 2.) as u32 * w + (x * 2.) as u32) as usize * 4;
                [rgba[i], rgba[i + 1], rgba[i + 2]]
            };
            let far = inside_outline.x + inside_outline.width - 2.;
            assert_eq!(
                at(far, inside_outline.y + 2.),
                [r, g, b],
                "{view} on {paper:?}"
            );
            let ink = max_contrast_in_rect(&rgba, w, h, inside_outline, [r, g, b]);
            assert!(ink >= 7., "{view} on {paper:?}: contrast {ink}");
            let outline = at(
                inside_outline.x + inside_outline.width / 2.,
                inside_outline.y - 2.,
            );
            assert!(
                wcag_contrast(outline, [r, g, b]) >= 1.8,
                "outline {outline:?} on {paper:?}"
            );
        }
    }
}

/// The box around everything of `color` on the page area, in the window.
fn drawn(app: &mut prev_test_kit::AppHarness, color: [u8; 3]) -> Option<iced::Rectangle> {
    let canvas = app.scroller().0;
    let (w, _, rgba) = render_app_rgba(app, cove_theme(false));
    let spots = rgba.as_chunks::<4>().0.iter().enumerate();
    spots
        .filter(|(_, pixel)| pixel[..3] == color)
        .map(|(at, _)| {
            let (x, y) = (at as u32 % w, at as u32 / w);
            iced::Rectangle::new(
                iced::Point::new(x as f32 / 2., y as f32 / 2.),
                iced::Size::new(0.5, 0.5),
            )
        })
        .filter(|spot| spot.is_within(&canvas))
        .reduce(|a, b| a.union(&b))
}

/// The open field's place in the window, whether it is in view or not.
fn field_place(app: &mut prev_test_kit::AppHarness) -> iced::Rectangle {
    let canvas = app.scroller().0;
    let viewer = app.viewer();
    let rect = viewer.edit.field.as_ref().expect("still open").field.rect;
    let corner = prev_pdf::geometry::Point::new(rect.x0, rect.y0);
    let (x, y) = viewer.layout.to_document(0, corner).unwrap();
    let scale = prev::pdf::layout::points_to_pixels(viewer.layout.zoom);
    iced::Rectangle {
        x: canvas.x + x - viewer.view.x,
        y: canvas.y + y - viewer.view.y,
        width: rect.width() * scale,
        height: rect.height() * scale,
    }
}

#[test]
fn a_field_scrolled_out_of_view_leaves_the_window_and_keeps_the_keyboard() {
    use prev::pdf::viewer::{PdfMessage, Zoom};
    load_toolbar_picture_fonts();
    for (tabs, name, typed) in [
        (1, "score", ["7", "8", "9"]),
        (2, "comments", ["Show ", "the ", "units"]),
        (6, "result", [""; 3]),
    ] {
        let mut app = pdf_fixture_with(900., "Review.pdf", |path| {
            std::fs::write(path, worksheet()).unwrap()
        });
        let path = app.pdf().path().to_owned();
        app.tell_pdf(PdfMessage::Zoom(Zoom::To(5.)));
        for _ in 0..tabs {
            press_key(&mut app, Named::Tab);
        }
        finish(&mut app);
        let open = app.viewer().edit.field.as_ref().unwrap();
        assert_eq!(open.field.name, name);
        let place = field_place(&mut app);
        let color = {
            let (w, _, rgba) = render_app_rgba(&mut app, cove_theme(false));
            let (x, y) = (place.center_x(), place.y + 1.);
            let at = ((y * 2.) as u32 * w + (x * 2.) as u32) as usize * 4;
            [rgba[at], rgba[at + 1], rgba[at + 2]]
        };
        assert!(color[0] > color[2].saturating_add(40), "{name}: {color:?}");
        let choices = |app: &mut prev_test_kit::AppHarness| label_bounds(app, "Passed").is_some();
        assert_eq!(choices(&mut app), name == "result");

        for (way, more) in ["above", "below", "left"].into_iter().zip(typed) {
            let (canvas, place) = (app.scroller().0, field_place(&mut app));
            let (dx, dy) = match way {
                "above" => (0., place.y + place.height + 6. - canvas.y),
                "below" => (0., place.y - canvas.y - canvas.height - 6.),
                _ => (
                    place.x + place.width / 2. - canvas.x,
                    place.y - canvas.y - 40.,
                ),
            };
            app.tell_pdf(PdfMessage::ScrollBy { dx, dy });
            finish(&mut app);
            let place = field_place(&mut app);
            let seen = drawn(&mut app, color);
            match (way, place.intersection(&canvas)) {
                ("left", Some(_)) if name == "result" => assert!(choices(&mut app)),
                ("left", Some(part)) => {
                    let seen = seen.expect("half of it shows");
                    assert!(
                        (seen.x - part.x).abs() < 3.
                            && (seen.y - part.y).abs() < 3.
                            && (seen.x + seen.width - part.x - part.width).abs() < 3.,
                        "{name}: {seen:?}, expected {part:?}"
                    );
                }
                (_, None) => {
                    assert_eq!(seen, None, "{name} {way}");
                    assert!(!choices(&mut app), "{name} {way}");
                }
                (_, part) => panic!("{name} {way}: scrolled to {part:?}"),
            }
            type_text_in_app(&mut app, more);
        }
        let mut driver = Driver::new();
        driver.prev = app.prev;
        driver.close_and_wait(app.id, LIMIT);
        let written = typed.concat();
        let expected = if name == "result" { "A" } else { &written };
        let fields = qpdf_fields(&path);
        assert!(
            fields.iter().any(|(n, _, v)| n == name && v == expected),
            "{name}: {fields:?}"
        );
    }
}

fn type_and_delete_a_word_then_a_line(
    app: &mut prev_test_kit::AppHarness,
    words: &str,
    last: &str,
) {
    let backspace = |modifiers| {
        let mut event = named_key(Named::Backspace);
        if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            modifiers: held, ..
        }) = &mut event
        {
            *held = modifiers;
        }
        vec![event]
    };
    type_text_in_app(app, words);
    app.settle(backspace(Modifiers::ALT));
    app.settle(vec![named_key(Named::Enter)]);
    type_text_in_app(app, "Not this line");
    app.settle(backspace(Modifiers::COMMAND));
    type_text_in_app(app, last);
}

#[test]
fn a_word_and_a_line_deleted_from_an_answer_and_a_note_stay_deleted_in_the_file() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage, window::Message as Pdf};
    let mut app = pdf_fixture_with(900., "Review.pdf", |path| {
        std::fs::write(path, worksheet()).unwrap()
    });
    let path = app.pdf().path().to_owned();
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Tab);
    type_and_delete_a_word_then_a_line(&mut app, "Good work overall", "Units");
    app.send_pdf(Pdf::Edit(EditMessage::SetTool(Tool::Note)));
    let at = page_point(&mut app, 0, 480., 300.);
    toolbar_click(&mut app, at);
    assert!(app.viewer().edit.text.is_some());
    type_and_delete_a_word_then_a_line(&mut app, "Show your units please", "87");
    let mut driver = Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, LIMIT);
    let fields = qpdf_fields(&path);
    let value = |name: &str| {
        fields
            .iter()
            .find(|(field, ..)| field == name)
            .unwrap()
            .2
            .clone()
    };
    assert_eq!(
        (value("comments").as_str(), value("score").as_str()),
        ("Good work \nUnits", "")
    );
    let notes = crate::app::save_tests::notes_on_disk(&path);
    assert_eq!(notes, ["Show your units \n87"]);
}
