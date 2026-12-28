//! A mark holds everything up to where the button was let go, in the file
//! opened again.

use super::context_menus::handout_app;
use super::*;
use mouse::Event::{ButtonPressed, ButtonReleased, CursorMoved};
use prev::pdf::markup::{Shape, Tool};
use prev::pdf::viewer::editing::EditMessage;
use prev::ui::reading::BUTTON_DOWN;
use prev::ui::shortcuts::ToolKey;
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use winit::platform::scroll_touch;

const LEFT: mouse::Button = mouse::Button::Left;
type Spot = (f32, f32);

fn hover(app: &mut App, (x, y): Spot) -> Vec<Message> {
    let at = reading_point(app, x, y);
    move_pointer(app, at)
}

fn press(app: &mut App, spots: &[Spot]) {
    hover(app, spots[0]);
    app.mouse(ButtonPressed(LEFT));
    for &spot in &spots[1..] {
        hover(app, spot);
    }
}

fn let_go(app: &mut App) {
    app.mouse(ButtonReleased(LEFT));
    finish(app);
}

/// The last move and the release in one delivery, as the Mac sends them.
fn let_go_at(app: &mut App, (x, y): Spot) {
    let position = reading_point(app, x, y);
    app.pointer = mouse::Cursor::Available(position);
    let last = [CursorMoved { position }, ButtonReleased(LEFT)].map(Event::Mouse);
    let messages = app.pass(&last);
    app.deliver(messages);
    app.settle(vec![]);
    finish(app);
}

fn line(app: &mut App, from: Spot, to: Spot) {
    app.shortcut(Action::Tool(ToolKey::Pen));
    press(
        app,
        &[from, ((from.0 + to.0) / 2., (from.1 + to.1) / 2.), to],
    );
    let_go(app);
}

fn kept(app: &mut App) -> Vec<Annotation> {
    let saved = app.saved_and_reopened();
    let file = MupdfEngine.open(saved.pdf().path()).unwrap();
    let mut marks = file.annotations(0).unwrap();
    marks.retain(|mark| mark.kind.is_editable());
    marks
}

fn inked(marks: &[Annotation], (x, y): Spot) -> bool {
    let near = |ends: &[Point]| {
        let (a, b) = (ends[0], ends[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let along = ((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy).max(1e-6);
        let along = along.clamp(0., 1.);
        (a.x + along * dx - x).hypot(a.y + along * dy - y) < 2.
    };
    marks.iter().any(|mark| match &mark.kind {
        Kind::Ink(strokes) => strokes.iter().any(|stroke| stroke.windows(2).any(near)),
        _ => false,
    })
}

fn page_presses(messages: &[Message]) -> usize {
    let press = |message: &&Message| {
        matches!(
            message,
            Message::Pdf(
                _,
                P::Viewer(
                    PdfMessage::Press { .. } | PdfMessage::Drag { .. } | PdfMessage::Release { .. }
                )
            )
        )
    };
    messages.iter().filter(press).count()
}

#[test]
fn pen_lines_after_the_file_name_was_dragged_out_are_both_kept() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    let name = label_bounds(&mut app, "Renal handout.pdf")
        .unwrap()
        .center();
    prev::dnd::TEST_DRAGS.set(Some(Vec::new()));
    move_pointer(&mut app, name);
    app.mouse(ButtonPressed(LEFT));
    move_pointer(&mut app, name + Vector::new(20., 0.));
    assert_eq!(prev::dnd::TEST_DRAGS.take().unwrap().len(), 1);

    line(&mut app, (150., 200.), (220., 200.));
    line(&mut app, (150., 240.), (220., 240.));
    let marks = kept(&mut app);
    assert_eq!(marks.len(), 2, "{marks:?}");
    for y in [200., 240.] {
        assert!(inked(&marks, (220., y)), "the line at {y} lost its end");
    }
    assert!(!inked(&marks, (185., 220.)), "a line followed the pointer");
}

#[test]
fn a_mark_let_go_of_with_its_last_move_is_kept_to_the_end() {
    load_ui_fonts();
    for tool in [
        ToolKey::Pen,
        ToolKey::Draw(Shape::Rectangle),
        ToolKey::Highlight,
    ] {
        let mut app = handout_app(1100., 700.);
        app.shortcut(Action::Tool(tool));
        let slope = if tool == ToolKey::Highlight { 0. } else { 20. };
        let y = if slope == 0. { 107. } else { 200. };
        press(&mut app, &[(150., y), (228., y + slope)]);
        let_go_at(&mut app, (300., y + 2. * slope));
        let marks = kept(&mut app);
        assert_eq!(marks.len(), 1, "{tool:?}");
        let end = marks[0].rect.x1;
        assert!((290. ..=330.).contains(&end), "{tool:?} ends at {end}");
    }
}

#[test]
fn an_eraser_stroke_erases_up_to_where_it_is_let_go() {
    load_ui_fonts();
    for tool in [ToolKey::Eraser, ToolKey::StrokeEraser] {
        for lost in [false, true] {
            let mut app = handout_app(1100., 700.);
            line(&mut app, (200., 200.), (200., 240.));
            line(&mut app, (300., 200.), (300., 240.));
            app.shortcut(Action::Tool(tool));
            press(&mut app, &[(160., 220.), (240., 220.)]);
            if lost {
                scroll_touch::clear_buttons();
                hover(&mut app, (340., 220.));
                finish(&mut app);
            } else {
                BUTTON_DOWN.set(Some(false));
                let_go_at(&mut app, (340., 220.));
                BUTTON_DOWN.set(None);
            }
            let marks = kept(&mut app);
            assert!(!inked(&marks, (200., 220.)), "{tool:?}, lost {lost}");
            assert_eq!(inked(&marks, (300., 220.)), lost, "{tool:?}, lost {lost}");
        }
    }
}

#[test]
fn a_highlight_let_go_of_under_a_button_over_the_page_is_made() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    app.shortcut(Action::Tool(ToolKey::Highlight));
    press(&mut app, &[(150., 107.), (228., 107.), (300., 107.)]);
    app.pointer = mouse::Cursor::Unavailable;
    let_go(&mut app);
    let marks = kept(&mut app);
    assert_eq!(marks.len(), 1);
    assert!(marks[0].rect.x1 > 290., "{:?}", marks[0].rect);
}

#[test]
fn a_mark_let_go_of_after_the_laser_key_stays_where_it_was_moved() {
    load_ui_fonts();
    let mut app = handout_app(1100., 700.);
    line(&mut app, (200., 200.), (260., 200.));
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Select)));
    press(&mut app, &[(230., 200.), (230., 215.), (230., 240.)]);
    app.shortcut(Action::LaserPointer);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Hidden);
    let_go(&mut app);

    let mut sent = app.mouse(ButtonPressed(LEFT));
    sent.extend(hover(&mut app, (260., 250.)));
    sent.extend(app.mouse(ButtonReleased(LEFT)));
    assert_eq!(page_presses(&sent), 0, "the page heard the Laser's stroke");
    app.shortcut(Action::LaserPointer);
    let after = hover(&mut app, (300., 260.));
    assert_eq!(page_presses(&after), 0, "the mark is still held");

    let marks = kept(&mut app);
    assert_eq!(marks.len(), 1);
    assert!(inked(&marks, (230., 240.)), "{:?}", marks[0].rect);
}
