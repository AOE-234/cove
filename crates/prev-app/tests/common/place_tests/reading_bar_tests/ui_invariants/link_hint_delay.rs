//! A Markdown link's hint waits as long as every other hover help does.
use super::*;

const HINT: &str = "Open “Notes.md”";

fn hint_shown(app: &mut App) -> bool {
    laid_out_labels(app).iter().any(|(label, _)| label == HINT)
}

#[test]
fn ui_invariant_a_markdown_link_hint_waits_as_long_as_other_hover_help() {
    load_test_fonts();
    let mut app = App::open_with(
        "Reading.md",
        |path| {
            let lines = "Water from the snowfields crosses the valley floor.\n\n".repeat(8);
            std::fs::write(
                path,
                format!("# Watershed\n\n[Read the notes](Notes.md)\n\n{lines}"),
            )
            .unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(900., 700.), false);
    finish(&mut app);
    let position = (90..app.size.height as usize)
        .step_by(3)
        .find_map(|y| {
            let position = iced::Point::new(160., y as f32);
            app.pointer = mouse::Cursor::Available(position);
            let hovered = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
            let found = hovered
                .iter()
                .any(|m| matches!(m, Message::Markdown(_, M::LinkHovered(_, Some(_)))));
            app.deliver(hovered);
            found.then_some(position)
        })
        .expect("the link in the first paragraph");
    assert!(!hint_shown(&mut app), "the hint showed before any wait");
    // The pointer rests on the link from here.
    let start = Instant::now();
    let _ = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position })]);
    let redraw = |at: Duration| [Event::Window(window::Event::RedrawRequested(start + at))];
    let _ = app.pass(&redraw(ui::reading::TIP_DELAY - Duration::from_millis(30)));
    assert!(
        !hint_shown(&mut app),
        "the link hint showed before the {:?} every other hover help waits",
        ui::reading::TIP_DELAY
    );
    let _ = app.pass(&redraw(Duration::from_secs(2)));
    assert!(hint_shown(&mut app), "the link hint never showed");
}
