//! Same keyboard and pointer workflow on both sides of the Cove 0.7
//! change. Optional output is reopened independently for comparison.
use super::*;
use iced::widget::text_editor::{self, Motion};
use prev::pdf::layout::Area;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::PdfMessage;
use prev_pdf::annotation::{Rgb, TextMarkup};
use prev_pdf::geometry::Point;

fn viewer(driver: &mut Driver, id: window::Id, message: PdfMessage) {
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(message),
    ));
}

fn tool(driver: &mut Driver, id: window::Id, tool: Tool) {
    edit(driver, id, EditMessage::SetTool(tool));
}

fn edit(driver: &mut Driver, id: window::Id, message: EditMessage) {
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Edit(message),
    ));
}

fn gesture(driver: &mut Driver, id: window::Id, from: (f32, f32), to: (f32, f32)) {
    let layout = &driver.pdf(id).unwrap().viewer().unwrap().layout;
    let (x0, y0) = layout.to_document(0, Point::new(from.0, from.1)).unwrap();
    let (x, y) = layout.to_document(0, Point::new(to.0, to.1)).unwrap();
    viewer(
        driver,
        id,
        PdfMessage::Press {
            x: x0,
            y: y0,
            clicks: 1,
            link: None,
        },
    );
    if from != to {
        viewer(driver, id, PdfMessage::Drag { x, y });
    }
    viewer(driver, id, PdfMessage::Release { x, y });
}

fn ready(driver: &mut Driver, id: window::Id) {
    assert!(
        driver.run_until(Duration::from_secs(8), |d| {
            d.pdf(id)
                .and_then(|pdf| pdf.viewer())
                .is_some_and(|v| v.texts.contains_key(&0) && v.markup.contains_key(&0))
        }),
        "page 0 text and markup should load before gesture"
    );
}

fn settled(driver: &mut Driver, id: window::Id) {
    assert!(
        driver.run_until(Duration::from_secs(8), |d| d.pdf(id).unwrap().save_state()
            == SaveState::Saved)
    );
}

fn write_text(driver: &mut Driver, id: window::Id, words: &str) {
    for action in [
        text_editor::Action::Move(Motion::DocumentEnd),
        text_editor::Action::Select(Motion::DocumentStart),
        text_editor::Action::Edit(text_editor::Edit::Paste(std::sync::Arc::new(
            words.to_owned(),
        ))),
    ] {
        edit(driver, id, EditMessage::TextAction(action));
    }
    edit(driver, id, EditMessage::CommitText);
    settled(driver, id);
}

#[test]
fn markup_defaults_round_trip_through_the_same_tools() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grades.pdf");
    let data = fixture::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 340 420] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        fixture::stream_object("", b"BT /F1 18 Tf 50 270 Td (GRADE THIS) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ]);
    std::fs::write(&path, data).unwrap();

    let mut driver = Driver::timed(15);
    let id = driver.open(&path);
    viewer(
        &mut driver,
        id,
        PdfMessage::ViewChanged(Area {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 720.0,
        }),
    );
    ready(&mut driver, id);
    tool(&mut driver, id, Tool::Draw);
    gesture(&mut driver, id, (45.0, 63.0), (130.0, 63.0));
    gesture(&mut driver, id, (45.0, 90.0), (130.0, 90.0));
    settled(&mut driver, id);
    ready(&mut driver, id);
    tool(&mut driver, id, Tool::Eraser);
    gesture(&mut driver, id, (90.0, 90.0), (90.0, 90.0));
    settled(&mut driver, id);

    // Each annotation edit invalidates cached page text and queues a fresh
    // extraction; wait until page 0 text has reloaded before dragging over it.
    ready(&mut driver, id);
    tool(&mut driver, id, Tool::Highlight(TextMarkup::Highlight));
    gesture(&mut driver, id, (50.0, 145.0), (97.0, 145.0));
    settled(&mut driver, id);
    ready(&mut driver, id);
    tool(&mut driver, id, Tool::Highlight(TextMarkup::Underline));
    gesture(&mut driver, id, (112.0, 145.0), (151.0, 145.0));
    settled(&mut driver, id);

    tool(&mut driver, id, Tool::TextBox);
    gesture(&mut driver, id, (50.0, 208.0), (50.0, 208.0));
    assert!(driver.run_until(Duration::from_secs(8), |d| {
        d.pdf(id).unwrap().viewer().unwrap().edit.text.is_some()
    }));
    write_text(&mut driver, id, "A-");

    tool(&mut driver, id, Tool::Note);
    gesture(&mut driver, id, (50.0, 270.0), (50.0, 270.0));
    assert!(driver.pdf(id).unwrap().editing_note());
    write_text(&mut driver, id, "Show units");

    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 5, "unexpected annotation list {marks:?}");
    assert!(matches!(&marks[0].kind, Kind::Ink(strokes) if strokes[0][0].y == 63.0));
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
    assert_eq!(marks[3].style.text_color, Rgb::BLACK);
    assert_eq!(marks[3].contents, "A-");
    assert_eq!(marks[4].contents, "Show units");
    if let Some(out) = std::env::var_os("COVE_MARKUP_DEFAULTS_OUTPUT") {
        std::fs::copy(&path, PathBuf::from(out)).unwrap();
    }
}
