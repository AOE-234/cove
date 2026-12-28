use super::*;
use prev::pdf::markup::Shape;
use prev::ui::shortcuts::ToolKey;
use winit::platform::scroll_touch::{left_press, window_came_forward};

/// The marks on the page in use, and whether an area or a box is open.
pub(super) fn left_on_page(app: &mut App) -> String {
    let doc = app.doc();
    let viewer = match app.prev.images_mut(doc) {
        Some(images) => images.agent_markup().unwrap().1,
        None => app.pdf().viewer(),
    }
    .unwrap();
    let page = iced::futures::executor::block_on(viewer.handle.markup(0));
    let marks = page.unwrap().unwrap().annotations.into_iter();
    let marks: Vec<_> = marks.map(|mark| (mark.rect, mark.kind)).collect();
    let edit = &viewer.edit;
    format!("{marks:?} {:?} {}", edit.area, edit.text.is_some())
}

/// The window becomes the active one, then gets a press made at 10 s. macOS
/// keeps this order also for the click that brings the window forward, so
/// the press always finds it active.
fn active_then_pressed(app: &mut App, active_at: f64) {
    window_came_forward(active_at);
    app.settle(vec![Event::Window(iced::window::Event::Focused)]);
    left_press(10., true);
}

pub(super) fn stroke(app: &mut App, from: iced::Point, by: f32) {
    move_pointer(app, from);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    if by > 0. {
        move_pointer(app, from + Vector::new(by / 2., by / 4.));
        move_pointer(app, from + Vector::new(by, by / 2.));
    }
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish(app);
}

/// A reader with `tool` chosen, and a point to use it at.
fn with_tool(ext: &str, tool: ToolKey) -> (App, iced::Point) {
    let mut app = if ext == "pdf" {
        pdf_fixture_with(1100., "Lesson.pdf", |path| {
            std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
        })
    } else {
        let mut app = continuity::tall_reader(ext);
        app.send_image(I::ToggleMarkup);
        finish(&mut app);
        app
    };
    let (page, _, offset) = app.scroller();
    let mut at = page.center();
    if tool == ToolKey::Highlight {
        let viewer = app.pdf().viewer().unwrap();
        at = (0..page.height as usize * 40)
            .map(|n| Vector::new((n % 200) as f32 * 5., (n / 200) as f32 * 5.))
            .find(|by| viewer.is_over_text(by.x + offset.x, by.y + offset.y))
            .map(|by| page.position() + by)
            .expect("words");
    }
    if matches!(tool, ToolKey::Eraser | ToolKey::StrokeEraser) {
        app.shortcut(Action::Tool(ToolKey::Pen));
        stroke(&mut app, at, 60.);
    }
    app.shortcut(Action::Tool(tool));
    finish(&mut app);
    (app, at)
}

fn before_and_after(ext: &str, tool: ToolKey, by: f32, raises: bool) -> [String; 2] {
    let (mut app, at) = with_tool(ext, tool);
    let before = left_on_page(&mut app);
    active_then_pressed(&mut app, if raises { 10.02 } else { 9. });
    stroke(&mut app, at, by);
    left_press(20., true);
    [before, left_on_page(&mut app)]
}

/// That press counts as any other. Only a Pen tap leaves no dot.
#[test]
fn the_press_that_brings_a_window_forward_works_every_tool() {
    load_ui_fonts();
    let mut wrong = vec![];
    for ext in prev_test_kit::EVERY_READER
        .into_iter()
        .filter(|e| *e != "md")
    {
        for tool in [
            ToolKey::Pen,
            ToolKey::Highlight,
            ToolKey::Text,
            ToolKey::Note,
            ToolKey::Draw(Shape::Rectangle),
            ToolKey::Redact,
            ToolKey::Eraser,
            ToolKey::StrokeEraser,
            ToolKey::Area,
        ] {
            if ext != "pdf" && !tool.photo() {
                continue;
            }
            for by in [0., 2., 60.] {
                if by == 2. && tool != ToolKey::Pen {
                    continue;
                }
                let [before, usual] = before_and_after(ext, tool, by, false);
                assert!(by < 60. || usual != before, "{ext}: {tool:?} does nothing");
                let tap = tool == ToolKey::Pen && by < 60.;
                let expected = if tap { &before } else { &usual };
                if before_and_after(ext, tool, by, true)[1] != *expected {
                    wrong.push(format!("{ext} {tool:?} by {by}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn quick_first_click_with_the_pen_leaves_no_dot_and_the_next_one_does() {
    load_ui_fonts();
    // only: a Markdown note has no pen.
    for ext in ["pdf", "png", "svg"] {
        let (mut app, at) = with_tool(ext, ToolKey::Pen);
        let before = left_on_page(&mut app);
        active_then_pressed(&mut app, 10.02);
        stroke(&mut app, at, 0.);
        assert_eq!(left_on_page(&mut app), before, "{ext}: the tap that raises");

        // On a busy Mac the second click of two may be older than that too.
        left_press(10.01, true);
        stroke(&mut app, at, 0.);
        let second = left_on_page(&mut app);
        assert_ne!(second, before, "{ext}: a tap straight after it");

        // Command-Tab or Command-` brought it forward, then a click.
        active_then_pressed(&mut app, 9.99);
        stroke(&mut app, at + Vector::new(0., 40.), 0.);
        let keyboard = left_on_page(&mut app);
        assert_ne!(keyboard, second, "{ext}: a tap after the keyboard");

        active_then_pressed(&mut app, 10.02);
        move_pointer(&mut app, at + Vector::new(0., 80.));
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        app.mouse(mouse::Event::CursorLeft);
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        finish(&mut app);
        let left = left_on_page(&mut app);
        assert_eq!(left, keyboard, "{ext}: the pointer left before the release");
    }
}
