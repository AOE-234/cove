//! Same keyboard and pointer workflow across the Cove 0.7 markup defaults,
//! verified by reopening the saved PDF independently.
use super::*;
use iced::widget::text_editor::{self, Motion};
use prev::pdf::layout::Area;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::PdfMessage;
use prev_pdf::annotation::{Rgb, TextMarkup};
use prev_pdf::geometry::Point;

#[test]
fn markup_defaults_round_trip_through_the_same_tools() {
    let dir = crate::app::test_folder();
    let path = dir.path().join("grades.pdf");
    let data = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 340 420] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        fixture::stream_object("", b"BT /F1 18 Tf 50 270 Td (GRADE THIS) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    std::fs::write(&path, data).unwrap();

    let (mut driver, id) = Driver::timed(15).with_file(&path);
    let doc = driver.prev.doc(id);
    let wait = Duration::from_secs(8);
    let ready = |d: &mut Driver| {
        assert!(d.run_until(wait, |d| {
            d.pdf(id)
                .and_then(|p| p.viewer())
                .is_some_and(|v| v.texts.contains_key(&0) && v.markup.contains_key(&0))
        }));
    };
    let settled = |d: &mut Driver| {
        assert!(d.run_until(wait, |d| d.pdf(id).unwrap().save_state()
            == SaveState::Saved));
    };
    let gesture = |d: &mut Driver, from: (f32, f32), to: (f32, f32)| {
        let layout = &d.viewer(id).layout;
        let ((x0, y0), (x, y)) = (
            layout.to_document(0, Point::new(from.0, from.1)).unwrap(),
            layout.to_document(0, Point::new(to.0, to.1)).unwrap(),
        );
        d.send_viewer(
            doc,
            PdfMessage::Press {
                x: x0,
                y: y0,
                clicks: 1,
                link: None,
            },
        );
        if from != to {
            d.send_viewer(doc, PdfMessage::Drag { x, y });
        }
        d.send_viewer(doc, PdfMessage::Release { x, y });
    };
    let write_text = |d: &mut Driver, words: &str| {
        for action in [
            text_editor::Action::Move(Motion::DocumentEnd),
            text_editor::Action::Select(Motion::DocumentStart),
            text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
                words.to_owned(),
            ))),
        ] {
            d.send_edit(doc, EditMessage::TextAction(action));
        }
        d.send_edit(doc, EditMessage::CommitText);
        settled(d);
    };

    driver.send_viewer(
        doc,
        PdfMessage::ViewChanged(Area {
            x: 0.,
            y: 0.,
            width: 700.,
            height: 720.,
        }),
    );
    ready(&mut driver);
    driver.send_edit(doc, EditMessage::SetTool(Tool::Draw));
    gesture(&mut driver, (45., 63.), (130., 63.));
    gesture(&mut driver, (45., 90.), (130., 90.));
    settled(&mut driver);
    ready(&mut driver);
    driver.send_edit(doc, EditMessage::SetTool(Tool::Eraser));
    gesture(&mut driver, (90., 90.), (90., 90.));
    settled(&mut driver);

    for (style, from, to) in [
        (TextMarkup::Highlight, (50., 145.), (97., 145.)),
        (TextMarkup::Underline, (112., 145.), (151., 145.)),
    ] {
        ready(&mut driver);
        driver.send_edit(doc, EditMessage::SetTool(Tool::Highlight(style)));
        gesture(&mut driver, from, to);
        settled(&mut driver);
    }

    driver.send_edit(doc, EditMessage::SetTool(Tool::TextBox));
    gesture(&mut driver, (50., 208.), (50., 208.));
    assert!(driver.run_until(wait, |d| d.viewer(id).edit.text.is_some()));
    write_text(&mut driver, "A-");

    driver.send_edit(doc, EditMessage::SetTool(Tool::Note));
    gesture(&mut driver, (50., 270.), (50., 270.));
    assert!(driver.pdf(id).unwrap().editing_note());
    write_text(&mut driver, "Show units");

    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 5, "unexpected annotations {marks:?}");
    assert!(matches!(&marks[0].kind, Kind::Ink(s) if s[0][0].y == 63.0));
    assert!(matches!(
        marks[1].kind,
        Kind::Markup {
            style: TextMarkup::Highlight,
            ..
        }
    ));
    assert!(matches!(
        marks[2].kind,
        Kind::Markup {
            style: TextMarkup::Underline,
            ..
        }
    ));
    assert_eq!(
        (
            marks[3].style.text_color,
            marks[3].contents.as_str(),
            marks[4].contents.as_str()
        ),
        (Rgb::BLACK, "A-", "Show units")
    );
}
