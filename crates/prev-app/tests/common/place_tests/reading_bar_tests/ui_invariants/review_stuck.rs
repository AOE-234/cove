//! Reviewer: after an ordinary right-click and Escape, does the document
//! still scroll once a trackpad scroll has met its top?
use super::context_menus::handout_app;
use super::motion::Stage;
use super::stretch_324::{content, lift, picture, push, shift};
use super::*;
use winit::platform::scroll_touch::{Touch, set_touch};

fn offset(stage: &mut Stage) -> f32 {
    content(&mut stage.app).2.y
}

fn idle(stage: &mut Stage, n: usize) {
    for _ in 0..n {
        stage.frame(vec![]);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Before {
    Nothing,
    LeftClick,
    RightClickEscape,
    ControlClickEscape,
    RightClickClickAway,
    RightClickChooseRow,
}

fn modifiers(stage: &mut Stage, m: keyboard::Modifiers) {
    stage.frame(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(m))]);
}

fn case(mut app: App, name: &str, before: Before) -> Result<(), String> {
    let _file = (before == Before::RightClickChooseRow).then(prev_test_kit::bookmark_file_lock);
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    let mut stage = Stage::new(app, true);
    let (bounds, content_bounds, _) = content(&mut stage.app);
    assert!(
        content_bounds.height > bounds.height + 300.,
        "{name}: scrolls"
    );
    let at = iced::Point::new(
        bounds.x + bounds.width * 0.62,
        bounds.y + bounds.height * 0.55,
    );
    let button = match before {
        Before::LeftClick | Before::ControlClickEscape => Some(mouse::Button::Left),
        Before::RightClickEscape | Before::RightClickClickAway | Before::RightClickChooseRow => {
            Some(mouse::Button::Right)
        }
        Before::Nothing => None,
    };
    let rest = picture(&mut stage);
    if let Some(button) = button {
        if before == Before::ControlClickEscape {
            modifiers(&mut stage, keyboard::Modifiers::CTRL);
        }
        stage.app.pointer = mouse::Cursor::Available(at);
        stage.frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(button)),
        ]);
        finish(&mut stage.app);
        idle(&mut stage, 12);
        stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(button))]);
        finish(&mut stage.app);
        idle(&mut stage, 12);
        if before != Before::LeftClick {
            let open = shift_diff(&rest, &picture(&mut stage));
            assert!(open > 2_000, "{name} {before:?}: no menu ({open} pixels)");
        }
        if before == Before::ControlClickEscape {
            modifiers(&mut stage, keyboard::Modifiers::empty());
        }
        match before {
            Before::RightClickEscape | Before::ControlClickEscape => {
                stage.frame(vec![named_key(keyboard::key::Named::Escape)]);
            }
            Before::RightClickClickAway => {
                let away = iced::Point::new(bounds.x + bounds.width - 40., bounds.y + 40.);
                stage.app.pointer = mouse::Cursor::Available(away);
                stage.frame(vec![
                    Event::Mouse(mouse::Event::CursorMoved { position: away }),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                ]);
                idle(&mut stage, 8);
                stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
                    mouse::Button::Left,
                ))]);
            }
            Before::RightClickChooseRow => {
                for name in ["Page Tools", "Add Bookmark"] {
                    let row = label_bounds(&mut stage.app, name).expect(name).center();
                    stage.app.pointer = mouse::Cursor::Available(row);
                    stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
                        position: row,
                    })]);
                    idle(&mut stage, 8);
                    if name == "Add Bookmark" {
                        stage.frame(vec![Event::Mouse(mouse::Event::ButtonPressed(
                            mouse::Button::Left,
                        ))]);
                        idle(&mut stage, 12);
                        stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
                            mouse::Button::Left,
                        ))]);
                    }
                    for _ in 0..4 {
                        finish(&mut stage.app);
                        idle(&mut stage, 20);
                    }
                }
                // Cove's menus stay open after a row is clicked; Escape closes it.
                stage.frame(vec![named_key(keyboard::key::Named::Escape)]);
            }
            _ => {}
        }
        finish(&mut stage.app);
        idle(&mut stage, 60);
    }
    // Later: fingers scroll up past the top of the document, and lift.
    let grab = iced::Point::new(bounds.x + bounds.width - 120., bounds.center_y());
    stage.app.pointer = mouse::Cursor::Available(grab);
    stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
        position: grab,
    })]);
    idle(&mut stage, 60);
    let settled = picture(&mut stage);
    push(&mut stage, grab, Touch::Fingers, &[9.; 18]);
    lift(&mut stage);
    idle(&mut stage, 240);
    let left = shift(&settled, &picture(&mut stage), bounds);
    let start = offset(&mut stage);
    push(&mut stage, grab, Touch::Fingers, &[-9.; 40]);
    lift(&mut stage);
    idle(&mut stage, 120);
    let trackpad = offset(&mut stage) - start;
    let start = offset(&mut stage);
    push(&mut stage, grab, Touch::Wheel, &[-40.; 5]);
    idle(&mut stage, 60);
    let wheel = offset(&mut stage) - start;
    set_touch(Touch::Wheel);
    let line = format!(
        "STUCK {name} after {before:?}: page left {left} pt stretched 2 s after the lift; trackpad down 360 pt moved it {trackpad:.0} pt; wheel down 200 pt moved it {wheel:.0} pt"
    );
    println!("{line}");
    if left.abs() > 2 || trackpad < 150. || wheel < 100. {
        Err(line)
    } else {
        Ok(())
    }
}

fn shift_diff(a: &::image::RgbaImage, b: &::image::RgbaImage) -> usize {
    a.pixels().zip(b.pixels()).filter(|(x, y)| x != y).count()
}

fn pdf() -> App {
    let mut app = handout_app(1100., 700.);
    app.shortcut(Action::ActualSize);
    finish_sharp(&mut app);
    app
}

fn markdown() -> App {
    let mut app = App::open_with(
        "Notes.md",
        |path| std::fs::write(path, SAMPLE_MD.repeat(8)).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    app
}

macro_rules! t {
    ($name:ident, $make:ident, $before:expr) => {
        #[test]
        fn $name() {
            load_ui_fonts();
            if let Err(e) = case($make(), stringify!($make), $before) {
                panic!("{e}");
            }
        }
    };
}
t!(review_stuck_pdf_nothing, pdf, Before::Nothing);
t!(review_stuck_pdf_left_click, pdf, Before::LeftClick);
t!(
    review_stuck_pdf_right_click_escape,
    pdf,
    Before::RightClickEscape
);
t!(
    review_stuck_pdf_control_click_escape,
    pdf,
    Before::ControlClickEscape
);
t!(
    review_stuck_pdf_right_click_click_away,
    pdf,
    Before::RightClickClickAway
);
t!(review_stuck_md_nothing, markdown, Before::Nothing);
t!(
    review_stuck_md_right_click_escape,
    markdown,
    Before::RightClickEscape
);
t!(
    review_stuck_pdf_right_click_choose_add_bookmark,
    pdf,
    Before::RightClickChooseRow
);

/// Right-clicking while a stretch is actively springing back opens the menu
/// overlay, which captures the button release; after release and Escape, the
/// page must return to rest and scroll normally.
fn mid_stretch_right_click(mut app: App, name: &str) {
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    let mut stage = Stage::new(app, true);
    let (bounds, _, _) = content(&mut stage.app);
    let settled = picture(&mut stage);
    let grab = iced::Point::new(bounds.x + bounds.width - 120., bounds.center_y());
    push(&mut stage, grab, Touch::Fingers, &[9.; 18]);
    lift(&mut stage);
    idle(&mut stage, 4);
    let stretched = shift(&settled, &picture(&mut stage), bounds);
    assert!(stretched >= 15, "{name}: stretched only {stretched} pt");

    let at = iced::Point::new(
        bounds.x + bounds.width * 0.62,
        bounds.y + bounds.height * 0.55,
    );
    stage.app.pointer = mouse::Cursor::Available(at);
    stage.frame(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: at }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
    ]);
    finish(&mut stage.app);
    idle(&mut stage, 12);
    stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Right,
    ))]);
    finish(&mut stage.app);
    idle(&mut stage, 12);
    stage.frame(vec![named_key(keyboard::key::Named::Escape)]);
    finish(&mut stage.app);
    idle(&mut stage, 180);

    let left = shift(&settled, &picture(&mut stage), bounds);
    let start = offset(&mut stage);
    push(&mut stage, grab, Touch::Fingers, &[-9.; 40]);
    lift(&mut stage);
    idle(&mut stage, 120);
    let trackpad = offset(&mut stage) - start;
    let start = offset(&mut stage);
    push(&mut stage, grab, Touch::Wheel, &[-40.; 5]);
    idle(&mut stage, 60);
    let wheel = offset(&mut stage) - start;
    set_touch(Touch::Wheel);
    assert!(
        left.abs() <= 2 && trackpad >= 150. && wheel >= 100.,
        "{name} mid-stretch right-click: left {left} pt, trackpad {trackpad:.0} pt, wheel {wheel:.0} pt"
    );
}

#[test]
fn review_stuck_pdf_mid_stretch_right_click_escape() {
    load_ui_fonts();
    mid_stretch_right_click(pdf(), "pdf");
}

#[test]
fn review_stuck_md_mid_stretch_right_click_escape() {
    load_ui_fonts();
    mid_stretch_right_click(markdown(), "markdown");
}

#[test]
fn review_stuck_pdf_mid_stretch_unfocused_releases_hold() {
    load_ui_fonts();
    let mut app = pdf();
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    let mut stage = Stage::new(app, true);
    let (bounds, _, _) = content(&mut stage.app);
    let settled = picture(&mut stage);
    let grab = iced::Point::new(bounds.x + bounds.width - 120., bounds.center_y());
    push(&mut stage, grab, Touch::Fingers, &[9.; 18]);
    lift(&mut stage);
    idle(&mut stage, 4);
    let stretched = shift(&settled, &picture(&mut stage), bounds);
    assert!(stretched >= 15, "stretched only {stretched} pt");
    let at = iced::Point::new(
        bounds.x + bounds.width * 0.62,
        bounds.y + bounds.height * 0.55,
    );
    stage.app.pointer = mouse::Cursor::Available(at);
    stage.frame(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: at }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    ]);
    idle(&mut stage, 12);
    // Focus leaves without a matching ButtonReleased.
    stage.frame(vec![Event::Window(window::Event::Unfocused)]);
    idle(&mut stage, 180);

    let left = shift(&settled, &picture(&mut stage), bounds);
    let start = offset(&mut stage);
    push(&mut stage, grab, Touch::Wheel, &[-40.; 5]);
    idle(&mut stage, 60);
    let wheel = offset(&mut stage) - start;
    set_touch(Touch::Wheel);
    assert!(
        left.abs() <= 2 && wheel >= 100.,
        "pdf mid-stretch unfocused: left {left} pt, wheel {wheel:.0} pt"
    );
}
