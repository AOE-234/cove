//! Wish #285: the small wobble of a click on a mark opens or selects it,
//! never nudges it. A trackpad press moves the pointer a point or two, and a
//! press on a sticky note that moved that far used to move the note (an
//! edit the document keeps) instead of opening it.

use super::*;
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::EditMessage;
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev_pdf::annotation::Annotation;
use prev_pdf::geometry::Point as PagePoint;

fn on_page(app: &mut App, point: PagePoint) -> iced::Point {
    let (bounds, _, offset) = app.scroller();
    let (x, y) = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .to_document(0, point)
        .unwrap();
    let at = iced::Point::new(bounds.x + x - offset.x, bounds.y + y - offset.y);
    assert!(bounds.contains(at), "{at:?} is outside {bounds:?}");
    at
}

fn notes(app: &App) -> Vec<Annotation> {
    app.pdf().viewer().unwrap().markup[&0].annotations.clone()
}

fn set_tool(app: &mut App, tool: Tool) {
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Edit(EditMessage::SetTool(tool)),
    )]);
    app.settle(vec![]);
}

/// Presses at `from`, moves through `path`, and lets go at its end.
fn drag(app: &mut App, from: iced::Point, path: &[iced::Point]) {
    app.pointer = mouse::Cursor::Available(from);
    app.settle(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: from }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    ]);
    for &position in path {
        app.pointer = mouse::Cursor::Available(position);
        app.settle(vec![Event::Mouse(mouse::Event::CursorMoved { position })]);
    }
    app.settle(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    finish(app);
}

fn centre(note: &Annotation) -> PagePoint {
    PagePoint::new(
        (note.rect.x0 + note.rect.x1) / 2.,
        (note.rect.y0 + note.rect.y1) / 2.,
    )
}

#[test]
fn ui_invariant_a_wobbling_click_opens_a_sticky_note_without_moving_it() {
    let mut app = fixture(1000.);
    // Actual size, where a page point is the fewest screen points.
    app.deliver(vec![Message::Pdf(
        app.doc(),
        P::Viewer(PdfMessage::Zoom(Zoom::To(1.0))),
    )]);
    finish(&mut app);
    set_tool(&mut app, Tool::Note);
    let at = on_page(&mut app, PagePoint::new(135., 160.));
    toolbar_click(&mut app, at);
    type_text_in_app(&mut app, "Show the units");
    set_tool(&mut app, Tool::Select);
    finish(&mut app);
    assert!(app.pdf().viewer().unwrap().edit.text.is_none());
    let placed = notes(&app)[0].clone();

    // A real drag still moves it, so the press reaches the note.
    let start = on_page(&mut app, centre(&placed));
    let steps: Vec<_> = (1..=3)
        .map(|i| iced::Point::new(start.x + 4. * i as f32, start.y))
        .collect();
    drag(&mut app, start, &steps);
    let moved = notes(&app)[0].clone();
    assert!(
        moved.rect.x0 > placed.rect.x0 + 5.,
        "a 12 point drag must move the note: {:?} to {:?}",
        placed.rect,
        moved.rect
    );
    assert!(app.pdf().viewer().unwrap().edit.text.is_none());

    // A click that wobbles two points across and down opens it in place.
    let start = on_page(&mut app, centre(&moved));
    drag(
        &mut app,
        start,
        &[
            iced::Point::new(start.x + 1., start.y + 1.),
            iced::Point::new(start.x + 2., start.y + 2.),
        ],
    );
    assert_eq!(
        notes(&app)[0].rect,
        moved.rect,
        "a click's wobble must not move the note"
    );
    assert!(
        app.pdf().viewer().unwrap().edit.text.is_some(),
        "the click must open the note for typing"
    );
}
