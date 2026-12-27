//! Keys and pointer in the boxes notes, grades and form answers are typed
//! into, as Mac text boxes take them.
use std::time::{Duration, Instant};

use iced::advanced::{clipboard, renderer::Headless};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::mouse::{self, Button, Cursor};
use iced::widget::text_editor::{self, Action, Content, Motion};
use iced::widget::{container, slider};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("tiny-skia")))
        .unwrap()
}

fn key(named: Named, modifiers: Modifiers) -> Event {
    let key = Key::Named(named);
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(Button::Left));

/// A box 150 wide and 60 high at (20, 20), whose app applies what it asks.
struct Page {
    content: Content,
    cache: Cache,
    renderer: Renderer,
}

impl Page {
    fn new(text: &str) -> Self {
        let mut page = Self {
            content: Content::with_text(text),
            cache: Cache::default(),
            renderer: renderer(),
        };
        page.click(Point::new(150., 25.));
        page.content.perform(Action::Move(Motion::DocumentEnd));
        page
    }

    fn send(&mut self, event: Event, at: Point) {
        let mut actions = Vec::new();
        let editor = text_editor::TextEditor::new(&self.content)
            .on_action(|action| action)
            .padding(0)
            .height(60)
            .width(150);
        let page: Element<'_, Action, Theme, Renderer> = container(editor).padding(20).into();
        let mut view = UserInterface::build(
            page,
            Size::new(400., 300.),
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let _ = view.update(
            &[event],
            Cursor::Available(at),
            &mut self.renderer,
            &mut clipboard::Null,
            &mut actions,
        );
        self.cache = view.into_cache();
        for action in actions {
            self.content.perform(action);
        }
    }

    fn type_key(&mut self, named: Named, modifiers: Modifiers) {
        self.send(key(named, modifiers), Point::ORIGIN);
    }

    fn move_to(&mut self, at: Point) {
        self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }), at);
    }

    fn click(&mut self, at: Point) {
        self.send(PRESS, at);
        self.send(RELEASE, at);
    }

    fn selected(&self) -> String {
        self.content.selection().unwrap_or_default()
    }
}

#[test]
fn option_and_command_delete_a_word_and_a_line() {
    const TEXT: &str = "First line here\nGood work overall";
    let (option, command) = (Modifiers::ALT, Modifiers::LOGO);
    for (start, named, modifiers, left) in [
        (
            Motion::DocumentEnd,
            Named::Backspace,
            option,
            "First line here\nGood work ",
        ),
        (
            Motion::DocumentEnd,
            Named::Backspace,
            command,
            "First line here\n",
        ),
        (
            Motion::DocumentStart,
            Named::Delete,
            option,
            " line here\nGood work overall",
        ),
        (
            Motion::DocumentStart,
            Named::Delete,
            command,
            "\nGood work overall",
        ),
        // There is nothing on that side to take.
        (Motion::DocumentStart, Named::Backspace, option, TEXT),
        (Motion::DocumentEnd, Named::Delete, option, TEXT),
        (Motion::DocumentEnd, Named::Delete, command, TEXT),
    ] {
        let mut page = Page::new(TEXT);
        page.content.perform(Action::Move(start));
        page.type_key(named, modifiers);
        assert_eq!(page.content.text(), left, "{named:?} {modifiers:?}");
    }
    // At the start of a later line, Option joins it to the one above and
    // Command does nothing.
    for (modifiers, left) in [
        (option, "First line hereGood work overall"),
        (command, TEXT),
    ] {
        let mut page = Page::new(TEXT);
        page.content.perform(Action::Move(Motion::Home));
        page.type_key(Named::Backspace, modifiers);
        assert_eq!(page.content.text(), left, "{modifiers:?}");
    }
    // A selection goes by itself, however much of the line is before it.
    for modifiers in [option, command] {
        let mut page = Page::new(TEXT);
        for _ in 0..3 {
            page.content.perform(Action::Select(Motion::Left));
        }
        page.type_key(Named::Backspace, modifiers);
        assert_eq!(page.content.text(), "First line here\nGood work over");
    }
}

#[test]
fn option_delete_takes_the_word_before_in_right_to_left_text() {
    let mut page = Page::new("\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5d0}\u{5d1}\u{5d2}");
    page.type_key(Named::Backspace, Modifiers::ALT);
    assert_eq!(page.content.text(), "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ");
}

#[test]
fn command_up_and_down_go_to_the_ends_of_the_text() {
    let mut page = Page::new("one\ntwo\nthree");
    page.type_key(Named::ArrowUp, Modifiers::LOGO);
    assert_eq!(page.content.cursor().position.line, 0);
    page.type_key(Named::ArrowDown, Modifiers::LOGO | Modifiers::SHIFT);
    assert_eq!(page.selected(), "one\ntwo\nthree");
}

#[test]
fn a_drag_goes_on_selecting_past_every_edge() {
    let mut page = Page::new("one two\nthree four");
    page.send(PRESS, Point::new(20., 25.));
    for (at, wanted) in [
        (Point::new(300., 25.), "one two"),
        (Point::new(300., 45.), "one two\nthree four"),
        (Point::new(30., 250.), "one two\nthree four"),
    ] {
        page.move_to(at);
        assert_eq!(page.selected(), wanted, "{at:?}");
    }
    page.send(RELEASE, Point::new(300., 250.));
    page.move_to(Point::new(300., 25.));
    assert_eq!(page.selected(), "one two\nthree four", "let go");

    page.send(PRESS, Point::new(169., 45.));
    page.move_to(Point::new(2., 45.));
    assert_eq!(page.selected(), "three four");
    page.move_to(Point::new(2., 2.));
    assert_eq!(page.selected(), "one two\nthree four");
}

#[test]
fn a_drag_held_below_the_box_scrolls_to_the_text_there() {
    let lines: Vec<_> = (1..=12).map(|line| format!("line {line}")).collect();
    let mut page = Page::new(&lines.join("\n"));
    page.type_key(Named::ArrowUp, Modifiers::LOGO);
    page.send(PRESS, Point::new(20., 25.));
    let below = Point::new(60., 120.);
    page.move_to(below);
    let start = Instant::now();
    let mut frames = 0;
    while page.selected() != lines.join("\n") {
        frames += 1;
        assert!(frames < 240, "stopped at {:?}", page.selected());
        let now = start + Duration::from_secs_f32(frames as f32 / 120.);
        page.send(Event::Window(window::Event::RedrawRequested(now)), below);
    }
    assert!(frames > 30, "{frames} frames is too quick to stop in time");
}

#[test]
fn shift_click_moves_the_end_of_the_selection() {
    let mut page = Page::new("one two three");
    let shift = |held| {
        Event::Keyboard(keyboard::Event::ModifiersChanged(if held {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        }))
    };
    page.click(Point::new(20., 25.));
    page.send(shift(true), Point::ORIGIN);
    page.click(Point::new(160., 25.));
    assert_eq!(page.selected(), "one two three");
    // The start stays where the first click put it.
    page.click(Point::new(21., 25.));
    assert_eq!(page.selected(), "");
    page.click(Point::new(165., 25.));
    assert_eq!(page.selected(), "one two three");
    page.send(shift(false), Point::ORIGIN);
    page.click(Point::new(100., 25.));
    assert_eq!(page.selected(), "");
}

#[test]
fn a_double_click_takes_one_word_and_a_drag_from_it_whole_words() {
    // The right half of a word's last letter, and the left half of its first.
    for (x, wanted) in [(24., "aaaa"), (52., "aaaa"), (62., "bbbb"), (90., "bbbb")] {
        let mut page = Page::new("aaaa bbbb cccc");
        let at = Point::new(x, 25.);
        page.click(at);
        page.send(PRESS, at);
        assert_eq!(page.selected(), wanted, "at {x}");
        page.move_to(Point::new(300., 25.));
        assert!(page.selected().starts_with(wanted));
        assert!(page.selected().ends_with("cccc"));
    }
}

/// What a slider from 0 to 100 at `value`, 200 wide, asks for on `events`.
fn slide(value: f32, events: &[(Event, f32)]) -> Vec<f32> {
    let mut renderer = renderer();
    let mut cache = Cache::default();
    let mut asked = Vec::new();
    for (event, x) in events {
        let bar = slider(0.0..=100.0, asked.last().copied().unwrap_or(value), |v| v)
            .step(1.0_f32)
            .width(200)
            .style(scramble_ui::style::slider(iced::Color::WHITE));
        let mut view: UserInterface<'_, f32, Theme, Renderer> =
            UserInterface::build(bar, Size::new(400., 40.), cache, &mut renderer);
        view.draw(
            &mut renderer,
            &Theme::Light,
            &Default::default(),
            Cursor::Unavailable,
        );
        let _ = view.update(
            std::slice::from_ref(event),
            Cursor::Available(Point::new(*x, 8.)),
            &mut renderer,
            &mut clipboard::Null,
            &mut asked,
        );
        cache = view.into_cache();
    }
    asked
}

#[test]
fn a_click_on_the_knob_leaves_the_value_and_a_drag_moves_it_from_there() {
    let moved = |x: f32| {
        let position = Point::new(x, 8.);
        (Event::Mouse(mouse::Event::CursorMoved { position }), x)
    };
    // The knob is 16 wide and travels over 184.
    for (value, knob) in [(0., 8.), (50., 100.), (100., 192.)] {
        for off in [-7., 0., 7.] {
            let x = knob + off;
            let still = slide(value, &[(PRESS, x), moved(x), (RELEASE, x)]);
            assert_eq!(still, [], "at {value}, {off} from its middle");
        }
    }
    assert_eq!(slide(50., &[(PRESS, 105.), moved(105. + 18.4)]), [60.]);
    // Elsewhere on the bar the knob comes to the pointer.
    assert_eq!(slide(100., &[(PRESS, 100.)]), [50.]);
    assert_eq!(slide(50., &[(PRESS, 199.)]), [100.]);
    assert_eq!(slide(50., &[(PRESS, 1.)]), [0.]);
}

#[test]
fn control_a_e_b_and_f_move_as_in_every_mac_text_box() {
    let control = |letter: &str| {
        let Event::Keyboard(keyboard::Event::KeyPressed {
            physical_key,
            location,
            repeat,
            ..
        }) = key(Named::Home, Modifiers::CTRL)
        else {
            unreachable!()
        };
        let code = letter.as_bytes()[0] - b'a' + 1;
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character(letter.into()),
            modified_key: Key::Character(letter.into()),
            physical_key,
            location,
            modifiers: Modifiers::CTRL,
            text: Some((code as char).to_string().into()),
            repeat,
        })
    };
    let mut page = Page::new("First line\nGood work");
    for (letter, line, column) in [
        ("a", 1, 0),
        ("f", 1, 1),
        ("e", 1, 9),
        ("b", 1, 8),
        ("d", 1, 8),
    ] {
        page.send(control(letter), Point::ORIGIN);
        let at = page.content.cursor().position;
        assert_eq!((at.line, at.column), (line, column), "⌃{letter}");
    }
    assert_eq!(page.content.text().trim_end(), "First line\nGood wor");
}
