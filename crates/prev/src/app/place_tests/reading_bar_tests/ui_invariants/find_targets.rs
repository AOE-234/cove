//! Find Previous, Find Next and Clear answer over the search field's whole
//! height, not only on their small symbols, and a click never reaches two.
use super::*;

/// Every format's top bar is 54 pt tall, the field on its middle.
const MIDDLE: f32 = 27.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Previous,
    Next,
    Clear,
}

fn control(message: &Message) -> Option<Control> {
    use pdf_window::Message as P;
    match message {
        Message::Pdf(_, P::Viewer(PdfMessage::PreviousMatch))
        | Message::Markdown(_, M::PreviousMatch) => Some(Control::Previous),
        Message::Pdf(_, P::Viewer(PdfMessage::NextMatch)) | Message::Markdown(_, M::NextMatch) => {
            Some(Control::Next)
        }
        Message::Pdf(_, P::ClearSearch) => Some(Control::Clear),
        _ => None,
    }
}

/// What a click at `at` reaches, without acting on it.
fn click(app: &mut App, at: iced::Point) -> Vec<Control> {
    app.pointer = mouse::Cursor::Available(at);
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
    let reached = app
        .pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ])
        .iter()
        .filter_map(control)
        .collect();
    app.pointer = mouse::Cursor::Unavailable;
    reached
}

/// Along the field's middle from `from`, where each control answers.
fn along(app: &mut App, from: f32) -> Vec<(Control, f32, f32)> {
    let mut runs: Vec<(Control, f32, f32)> = Vec::new();
    for step in 0..=180 {
        let x = from + step as f32 * 0.5;
        let reached = click(app, iced::Point::new(x, MIDDLE));
        assert!(reached.len() <= 1, "one click at {x} reached {reached:?}");
        if let Some(&hit) = reached.first() {
            match runs.last_mut() {
                Some((last, _, end)) if *last == hit && x - *end <= 0.5 => *end = x,
                _ => runs.push((hit, x, x)),
            }
        }
    }
    runs
}

fn check(app: &mut App, name: &str, field: f32, expected: &[Control]) {
    let count = laid_out_labels(app)
        .into_iter()
        .find(|(label, _)| label.contains(" of "))
        .map(|(_, bounds)| bounds)
        .unwrap_or_else(|| panic!("{name}: the match count"));
    let runs = along(app, count.x + count.width);
    let found: Vec<_> = runs.iter().map(|run| run.0).collect();
    assert_eq!(found, expected, "{name}: {runs:?}");
    for (hit, start, end) in runs {
        let x = (start + end) / 2.;
        // The field's height, all but its outline.
        let (top, bottom) = (MIDDLE - field / 2. + 1.5, MIDDLE + field / 2. - 1.5);
        let mut y = top;
        while y <= bottom {
            assert_eq!(
                click(app, iced::Point::new(x, y)),
                vec![hit],
                "{name}: {hit:?} at {x}, {y}, in a field from {top} to {bottom}"
            );
            y += 1.;
        }
        assert!(
            click(app, iced::Point::new(x, MIDDLE - field / 2. - 4.)).is_empty(),
            "{name}: {hit:?} answers above the field"
        );
    }
}

#[test]
fn ui_invariant_find_arrows_and_clear_answer_over_the_whole_field() {
    load_ui_fonts();
    let mut pdf = fixture(1100.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        pdf_window::Message::Viewer(PdfMessage::SearchChanged("1".into())),
    )]);
    finish(&mut pdf);
    // 28 pt at the bar's scale, as tall as Markdown's.
    check(
        &mut pdf,
        "PDF",
        37.8,
        &[Control::Previous, Control::Next, Control::Clear],
    );

    let mut markdown = markdown_app(1100.);
    super::search_text::type_word(&mut markdown, super::search_text::Field::Markdown, "line");
    check(
        &mut markdown,
        "Markdown",
        37.8,
        &[Control::Previous, Control::Next],
    );
}
