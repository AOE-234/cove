use super::*;
use prev_test_kit::PdfBuilder;

const FIELDS: [(&str, &str); 4] = [
    ("grade", "/FT /Tx /Rect [190 255 290 280]"),
    ("comment", "/FT /Tx /Ff 4096 /Rect [320 210 420 280]"),
    (
        "letter",
        "/FT /Ch /Ff 131072 /Opt [(A) (B)] /V (A) /Rect [190 220 290 245]",
    ),
    (
        "other",
        "/FT /Ch /Ff 393216 /Opt [(A) (B)] /V (B) /Rect [190 185 290 210]",
    ),
];

fn form(path: &Path) {
    let refs = "4 0 R 5 0 R 6 0 R 7 0 R";
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{refs}] \
             /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 8 0 R >> >> >> >>"
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 400] /Resources << >> \
             /Annots [{refs}] >>"
        ),
    ];
    objects.extend(FIELDS.map(|(name, rest)| {
        format!(
            "<< /Type /Annot /Subtype /Widget /T ({name}) {rest} \
             /DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
        )
    }));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    std::fs::write(path, PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

#[test]
fn ui_invariant_a_field_being_filled_in_is_one_box_as_tall_as_the_field() {
    load_test_fonts();
    for (width, zooms) in [(700., 0), (1000., 0), (1500., 0), (1000., 3)] {
        let mut app = pdf_fixture_with(width, "Quiz.pdf", form);
        for _ in 0..zooms {
            app.shortcut(Action::ZoomIn);
        }
        finish(&mut app);
        for (name, _) in FIELDS {
            let rect = app.viewer().markup[&0]
                .fields
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .rect;
            let top = page_point(&mut app, 0, rect.x0, rect.y0);
            let low = page_point(&mut app, 0, rect.x1, rect.y1);
            toolbar_click(
                &mut app,
                iced::Point::new((top.x + low.x) / 2., (top.y + low.y) / 2.),
            );
            assert!(app.viewer().edit.field.is_some(), "{name} did not open");
            app.pointer = mouse::Cursor::Unavailable;
            app.settle(vec![]);
            let picture = reading_image(&mut app, false);
            let accent = ui::Scheme::of(&cove_theme(false)).primary.into_rgba8();
            let x = ((low.x - 14.) * 2.) as u32;
            let mut lines = vec![];
            for y in ((top.y - 6.) * 2.) as u32..((low.y + 6.) * 2.) as u32 {
                let is_accent = pixel_diff(picture.get_pixel(x, y).0, accent) < 24;
                let at = y as f32 / 2.;
                match lines.last_mut() {
                    Some((_, end)) if is_accent && at - *end < 0.75 => *end = at,
                    _ if is_accent => lines.push((at, at)),
                    _ => {}
                }
            }
            assert_eq!(lines.len(), 2, "{name} at {width}, {zooms}: {lines:?}");
            assert!(
                (lines[0].0 - top.y).abs() <= 1. && (lines[1].1 + 0.5 - low.y).abs() <= 1.,
                "{name} at {width}, {zooms}: {lines:?} for {}..{}",
                top.y,
                low.y
            );
            app.shortcut(Action::Escape);
        }
    }
}
