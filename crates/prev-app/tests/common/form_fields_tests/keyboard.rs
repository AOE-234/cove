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
    pictures(&mut app, "comment");
    assert!(app.pdf().blocks_shortcut_input());
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Space);
    assert!(!app.pdf().blocks_shortcut_input(), "letter shortcuts");
    press_key(&mut app, Named::Tab);
    pictures(&mut app, "radio");
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::Space);
    press_key(&mut app, Named::Tab);
    press_key(&mut app, Named::ArrowDown);
    pictures(&mut app, "choice");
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
    if let Some(folder) = std::env::var_os("COVE_FORM_SAMPLE") {
        std::fs::copy(&path, Path::new(&folder).join("Review.pdf")).unwrap();
    }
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

pub(super) fn pictures(app: &mut prev_test_kit::AppHarness, view: &str) {
    if let Some(folder) = std::env::var_os("COVE_FORM_SAMPLE") {
        finish(app);
        for dark in [false, true] {
            let (w, h, rgba) = render_app_rgba(app, cove_theme(dark));
            let mode = if dark { "dark" } else { "light" };
            ::image::RgbaImage::from_raw(w, h, rgba)
                .unwrap()
                .save(Path::new(&folder).join(format!("{view}-{mode}.png")))
                .unwrap();
        }
    }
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
