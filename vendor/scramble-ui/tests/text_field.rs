//! Pointer and keys in the one-line boxes names, grades and form answers
//! are typed into.
use iced::advanced::{clipboard, renderer::Headless};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::mouse::{self, Button, Cursor};
use iced::widget::text_editor::{Action, Content, Edit, TextEditor};
use iced::widget::{container, text_input};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, UserInterface};

const ANSWER: &str = "The mitochondrion makes most of the energy a cell needs to live";
const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(Button::Left));
const OUTSIDE: Point = Point::new(300., 200.);

fn key(key: Key, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn letter(letter: &str, modifiers: Modifiers) -> Event {
    key(Key::Character(letter.into()), modifiers, Some(letter))
}

/// Sends `event` to `view` and draws, as a window does. Gives what the view
/// published and whether it kept the event.
fn send<M>(
    view: Element<'_, M, Theme, Renderer>,
    cache: &mut Cache,
    renderer: &mut Renderer,
    event: Event,
    at: Point,
) -> (Vec<M>, bool) {
    let mut published = Vec::new();
    let size = Size::new(400., 300.);
    let mut ui = UserInterface::build(view, size, std::mem::take(cache), renderer);
    let redraw = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
    let (_, statuses) = ui.update(
        &[event, redraw],
        Cursor::Available(at),
        renderer,
        &mut clipboard::Null,
        &mut published,
    );
    *cache = ui.into_cache();
    let kept = statuses[0] == iced::event::Status::Captured;
    (published, kept)
}

fn renderer() -> Renderer {
    iced::futures::executor::block_on(Renderer::new(Font::DEFAULT, Pixels(16.), Some("tiny-skia")))
        .unwrap()
}

/// A box 150 wide at (20, 20), whose app keeps what is typed.
struct Field {
    value: String,
    cache: Cache,
    renderer: Renderer,
}

impl Field {
    /// Holds [`ANSWER`], the cursor and the text in view at its end.
    fn at_its_end() -> Self {
        let mut field = Self {
            value: ANSWER.to_owned(),
            cache: Cache::default(),
            renderer: renderer(),
        };
        // Above where the tests click, or theirs would be the second of two.
        field.click(Point::new(25., 22.));
        field.send(
            key(Key::Named(Named::End), Modifiers::empty(), None),
            OUTSIDE,
        );
        field
    }

    fn send(&mut self, event: Event, at: Point) -> bool {
        let input = text_input("", &self.value)
            .on_input(|value| value)
            .padding(0)
            .width(150);
        let view = container(input).padding(20).into();
        let (mut typed, kept) = send(view, &mut self.cache, &mut self.renderer, event, at);
        if let Some(value) = typed.pop() {
            self.value = value;
        }
        kept
    }

    fn move_to(&mut self, at: Point) {
        self.send(Event::Mouse(mouse::Event::CursorMoved { position: at }), at);
    }

    /// As the Mac sends one: a move to the same place comes before the
    /// release.
    fn click(&mut self, at: Point) {
        self.send(PRESS, at);
        self.move_to(at);
        self.send(RELEASE, at);
    }

    /// Where an `X` typed now lands, if it takes nothing out.
    fn typed_at(&mut self) -> Option<usize> {
        self.send(letter("X", Modifiers::empty()), OUTSIDE);
        let at = self.value.find('X').expect("typed");
        (self.value.replace('X', "") == ANSWER).then_some(at)
    }
}

#[test]
fn a_plain_click_in_a_scrolled_box_selects_nothing() {
    let mut before = 0;
    // Also on the letters half hidden at either edge.
    for x in (20..170).step_by(3) {
        let mut field = Field::at_its_end();
        field.click(Point::new(x as f32, 36.));
        let at = field
            .typed_at()
            .unwrap_or_else(|| panic!("took letters at {x}"));
        assert!(at >= before && at > 10, "{at} after {before} at {x}");
        before = at;
    }
    assert_eq!(before, ANSWER.len());
}

#[test]
fn a_click_back_into_a_box_lands_on_the_letter_shown_there() {
    let mut field = Field::at_its_end();
    field.click(OUTSIDE);
    // It shows its start again.
    field.click(Point::new(21., 36.));
    assert_eq!(field.typed_at(), Some(0));
}

#[test]
fn a_drag_past_the_edge_still_reaches_the_rest_of_the_text() {
    let mut field = Field::at_its_end();
    field.send(PRESS, Point::new(90., 36.));
    for _ in 0..ANSWER.len() {
        field.move_to(Point::new(5., 36.));
    }
    field.send(RELEASE, Point::new(5., 36.));
    assert_eq!(field.typed_at(), None, "a selection was replaced");
    assert!(field.value.starts_with('X'), "{}", field.value);
}

#[test]
fn a_command_shortcut_types_nothing_and_is_left_for_the_app() {
    let mut field = Field::at_its_end();
    assert!(!field.send(letter("u", Modifiers::LOGO), OUTSIDE));
    assert_eq!(field.value, ANSWER);
    assert!(field.send(letter("é", Modifiers::ALT), OUTSIDE));
    assert_eq!(field.value, format!("{ANSWER}é"));

    let content = Content::with_text("note");
    let (mut cache, mut renderer) = (Cache::default(), renderer());
    let mut press = |event, at| {
        let editor = TextEditor::new(&content).on_action(|action| action);
        send(
            editor.height(60).into(),
            &mut cache,
            &mut renderer,
            event,
            at,
        )
    };
    press(PRESS, Point::new(10., 10.));
    press(RELEASE, Point::new(10., 10.));
    let (typed, kept) = press(letter("u", Modifiers::LOGO), OUTSIDE);
    assert!(typed.is_empty() && !kept, "{typed:?}");
    let (typed, kept) = press(letter("é", Modifiers::ALT), OUTSIDE);
    assert!(kept && matches!(typed[..], [Action::Edit(Edit::Insert('é'))]));
}
