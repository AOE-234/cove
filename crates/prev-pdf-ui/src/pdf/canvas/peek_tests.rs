use super::lookup_tests::two_page_pdf_with_word;
use super::*;

#[test]
fn a_links_peek_stays_in_a_narrow_view() {
    let areas = [
        (489.632, 210.368_01, 186.368_01),
        (444.652, 255.348, 231.348),
        (0.0, 103.0, 80.0),
        (334.0, 98.0, 80.0),
    ]
    .map(|(x, width, card)| {
        let view = Rectangle::new(iced::Point::new(x, 40.0), Size::new(width, 600.0));
        (view, card)
    });
    // All of these first: `peek_rect` below would end the test program.
    for (view, card) in areas {
        let (first, last) = peek_sides(&view, card);
        assert!(first <= last, "{view:?}: {first} is past {last}");
    }

    let (_dir, mut viewer) = two_page_pdf_with_word();
    let link = prev_pdf::engine::Link {
        bounds: prev_pdf::geometry::Rect::new(0.0, 0.0, 612.0, 792.0),
        target: prev_pdf::engine::LinkTarget::Page {
            index: 1,
            point: None,
        },
    };
    viewer.links.insert(0, vec![link]);
    let (x, y) = (viewer.layout)
        .to_document(0, prev_pdf::geometry::Point::new(300.0, 100.0))
        .unwrap();
    let _ = viewer.update(PdfMessage::Peek { x, y });
    let peek = viewer.peek.as_mut().unwrap();
    peek.size = (612.0, 180.0);
    peek.image = Some(iced::widget::image::Handle::from_rgba(1, 1, vec![255; 4]));
    for (view, card) in areas {
        let shown = peek_rect(&viewer, view, &view).unwrap();
        assert_eq!((shown.x, shown.width), (view.x + 12.0, card), "{view:?}");
    }
}
