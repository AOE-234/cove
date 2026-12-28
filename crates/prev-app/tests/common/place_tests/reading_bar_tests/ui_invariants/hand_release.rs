use super::continuity::tall_reader;
use super::*;
use iced::Vector;
use mouse::{Button::Left, Event::*, Interaction};
use prev::ui::shortcuts::ToolKey;
use prev_app::app::combine_ui::CombineDialog;

fn grabbed(ext: &str) -> (App, iced::Point, f32) {
    let mut app = tall_reader(ext);
    app.shortcut(Action::FitWidth);
    finish(&mut app);
    let at = app.scroller().0.center();
    move_pointer(&mut app, at);
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        Modifiers::COMMAND,
    ))]);
    app.mouse(ButtonPressed(Left));
    assert_eq!(reading_cursor(&mut app), Interaction::Grabbing, "{ext}");
    let start = app.scroller().2.y;
    (app, at, start)
}

fn arrive(app: &mut App, events: &[Event]) -> f32 {
    let messages = app.pass(events);
    app.deliver(messages);
    app.scroller().2.y
}

fn let_go(app: &mut App, position: iced::Point) -> f32 {
    app.pointer = mouse::Cursor::Available(position);
    let events = [CursorMoved { position }, ButtonReleased(Left)];
    arrive(app, &events.map(Event::Mouse))
}

#[test]
fn a_page_let_go_of_in_mid_drag_keeps_its_last_move_and_glides_on() {
    for ext in prev_test_kit::EVERY_READER {
        let (mut app, mut at, start) = grabbed(ext);
        at.y -= 40.;
        move_pointer(&mut app, at);
        at.y -= 40.;
        let released = let_go(&mut app, at);
        assert_eq!(released - start, 80., "{ext}: lost the last move");
        let next = std::time::Instant::now() + Duration::from_millis(16);
        let frame = Event::Window(window::Event::RedrawRequested(next));
        assert!(arrive(&mut app, &[frame]) > released, "{ext}: stopped dead");
    }
}

#[test]
fn a_drag_that_ends_outside_the_window_lets_the_page_go() {
    for ext in prev_test_kit::EVERY_READER {
        for lost in [true, false] {
            let (mut app, at, start) = grabbed(ext);
            app.pointer = mouse::Cursor::Unavailable;
            arrive(&mut app, &[Event::Mouse(CursorLeft)]);
            let stopped = if lost {
                winit::platform::scroll_touch::clear_buttons();
                start
            } else {
                let_go(&mut app, iced::Point::new(at.x, -20.))
            };
            assert_eq!(stopped > start, !lost, "{ext}");
            for y in [60., 120.] {
                let position = iced::Point::new(at.x, at.y - y);
                app.pointer = mouse::Cursor::Available(position);
                let now = arrive(&mut app, &[Event::Mouse(CursorMoved { position })]);
                assert_eq!(now, stopped, "{ext}, lost {lost}: still held");
                assert_ne!(reading_cursor(&mut app), Interaction::Grabbing, "{ext}");
            }
        }
    }
}

#[test]
fn ctrl_let_go_of_over_settings_is_not_still_held_once_they_close() {
    let keys = |held| vec![Event::Keyboard(keyboard::Event::ModifiersChanged(held))];
    for ext in ["pdf", "png", "svg", "md"] {
        let mut app = tall_reader(ext);
        app.shortcut(Action::FitWidth);
        finish(&mut app);
        let at = app.scroller().0.center();
        move_pointer(&mut app, at);
        app.settle(keys(Modifiers::COMMAND));
        assert_eq!(reading_cursor(&mut app), Interaction::Grab, "{ext}");
        app.shortcut(Action::Settings);
        assert!(app.window().settings_open, "{ext}");
        app.settle(keys(Modifiers::empty()));
        dispatch_real_escape(&mut app);
        finish(&mut app);
        assert!(!app.window().settings_open, "{ext}");
        move_pointer(&mut app, at);
        assert_ne!(reading_cursor(&mut app), Interaction::Grab, "{ext}");
        let before = app.scroller().2;
        app.mouse(ButtonPressed(Left));
        move_pointer(&mut app, at - iced::Vector::new(0., 60.));
        app.mouse(ButtonReleased(Left));
        assert_eq!(app.scroller().2, before, "{ext}: the page moved");
    }
}

pub(super) fn keys(app: &mut App, held: Modifiers) {
    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
        held,
    ))]);
    app.send(Message::Modifiers(app.id, held));
}

type Step = fn(&mut App);
const BEHIND: [(&str, Step, Step); 5] = [
    (
        "Settings",
        |a| a.shortcut(Action::Settings),
        dispatch_real_escape,
    ),
    (
        "Customize Share Menu",
        |a| a.send(Message::OpenShareCustomizer(a.id)),
        dispatch_real_escape,
    ),
    (
        "Combine",
        |a| {
            a.prev.combine_dialog = Some(CombineDialog {
                window: Some(a.id),
                ..CombineDialog::default()
            });
        },
        |a| a.prev.combine_dialog = None,
    ),
    (
        "another tab",
        |a| a.shortcut(Action::NextTab),
        |a| a.shortcut(Action::PreviousTab),
    ),
    ("Find", |a| a.shortcut(Action::Find), dispatch_real_escape),
];

/// the user, 19 Dec 2026: "the grabby hand wouldnt go away".
#[test]
fn command_let_go_of_behind_anything_never_leaves_the_hand_on_the_page() {
    load_ui_fonts();
    let mut stuck = vec![];
    for ext in prev_test_kit::EVERY_READER {
        let mut app = tall_reader(ext);
        paired_pdfs::add(&mut app, "Second.pdf", &[(612, 792)]);
        app.shortcut(Action::PreviousTab);
        if ext != "md" {
            app.shortcut(Action::Tool(ToolKey::Pen));
        }
        finish(&mut app);
        let at = app.scroller().0.center();
        for (name, open, close) in BEHIND {
            move_pointer(&mut app, at);
            keys(&mut app, Modifiers::COMMAND);
            assert_eq!(reading_cursor(&mut app), Interaction::Grab, "{ext}, {name}");
            open(&mut app);
            finish(&mut app);
            keys(&mut app, Modifiers::empty());
            close(&mut app);
            finish(&mut app);
            move_pointer(&mut app, at);
            let cursor = reading_cursor(&mut app);
            let start = app.scroller().2;
            app.mouse(ButtonPressed(Left));
            move_pointer(&mut app, at - Vector::new(0., 60.));
            let moved = app.scroller().2 != start;
            app.mouse(ButtonReleased(Left));
            finish(&mut app);
            if moved || cursor == Interaction::Grab {
                stuck.push(format!("{ext}, {name}: {cursor:?}, moved {moved}"));
            }
            // What one route leaves held must not spoil the next.
            keys(&mut app, Modifiers::COMMAND);
            keys(&mut app, Modifiers::empty());
        }
    }
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}

#[test]
fn command_let_go_of_behind_settings_or_in_another_window_does_not_pick_a_recent() {
    let picks = |app: &mut App| {
        let card = laid_out_labels(app)
            .into_iter()
            .find(|(label, _)| label.starts_with("Latin Vocabulary"))
            .unwrap()
            .1;
        (app.mouse_click(card.center()).iter()).any(|m| matches!(m, Message::StartPick(..)))
    };
    let mut app = start_app(1100., true);
    keys(&mut app, Modifiers::COMMAND);
    app.shortcut(Action::Settings);
    keys(&mut app, Modifiers::empty());
    dispatch_real_escape(&mut app);
    app.settle(vec![]);
    assert!(!app.window().settings_open);
    assert!(!picks(&mut app), "after Settings");

    // Command-N: the window left behind can still say Command is down, and
    // the new one covers it before it hears otherwise.
    let mut app = start_app(1100., true);
    let behind = window::Id::unique();
    let tab = app.prev.new_tab(Content::Start(Default::default()));
    (app.prev.windows).insert(behind, Window::new(tab, app.size));
    app.send(Message::WindowUnfocused(behind));
    app.send(Message::Modifiers(behind, Modifiers::COMMAND));
    app.send(Message::WindowFocused(app.id));
    assert!(!picks(&mut app), "after Command-N");
}
