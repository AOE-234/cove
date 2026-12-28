use super::*;
use prev::pdf::markup::Shape;
use prev::ui::shortcuts::ToolKey;
use winit::platform::scroll_touch::set_press_raised_window;

fn left_on_page(app: &mut App) -> String {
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

fn before_and_after(ext: &str, tool: ToolKey, by: f32, raises: bool) -> [String; 2] {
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
    let before = left_on_page(&mut app);
    set_press_raised_window(raises);
    stroke(&mut app, at, by);
    set_press_raised_window(false);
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
