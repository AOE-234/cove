//! Dispatch real widget events using an isolated clipboard and software renderer.
use iced::advanced::graphics::text::{Editor, Paragraph};
use iced::advanced::text::editor::{Action, Editor as _, Motion, Selection};
use iced::advanced::text::highlighter::PlainText;
use iced::advanced::text::{Alignment, Hit, LineHeight, Paragraph as _, Shaping, Text, Wrapping};
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, clipboard, layout, renderer::Headless, widget::Tree,
};
use iced::keyboard::{self, Key, Modifiers, key};
use iced::widget::{Slider, TextInput, text_input};
use iced::{Event, Font, Point, Renderer, Size, Theme, mouse};
use iced::{Pixels, alignment};

#[derive(Default)]
struct Local(Option<String>);
impl Clipboard for Local {
    fn read(&self, _: clipboard::Kind) -> Option<String> {
        self.0.clone()
    }
    fn write(&mut self, _: clipboard::Kind, value: String) {
        self.0 = Some(value);
    }
}

fn press(key: Key, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn send<M: Clone>(
    widget: &mut dyn Widget<M, Theme, Renderer>,
    tree: &mut Tree,
    local: &mut Local,
    events: Vec<Event>,
) -> Vec<M> {
    let renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        16.into(),
        Some("tiny-skia"),
    ))
    .unwrap();
    let node = widget.layout(
        tree,
        &renderer,
        &layout::Limits::new(Size::ZERO, Size::new(220., 40.)),
    );
    let mut messages = Vec::new();
    for event in events {
        widget.update(
            tree,
            &event,
            Layout::new(&node),
            mouse::Cursor::Available(Point::new(5., 5.)),
            &renderer,
            local,
            &mut Shell::new(&mut messages),
            &node.bounds(),
        );
    }
    messages
}

#[test]
fn typing_pasting_and_cutting_preserve_names() {
    let edit = |selected, key: &str, clipboard: Option<&str>, text: Option<&str>| {
        let mut input = TextInput::new("", "one two").on_input(|s| s);
        let mut tree = Tree::new(&input as &dyn Widget<String, Theme, Renderer>);
        let state: &mut text_input::State<Paragraph> = tree.state.downcast_mut();
        state.focus();
        if selected {
            state.select_range(0, 3);
        } else {
            state.move_cursor_to(0);
        }
        let mut local = Local(clipboard.map(str::to_owned));
        let modifiers = if text.is_some() {
            Modifiers::empty()
        } else {
            Modifiers::COMMAND
        };
        let messages = send(
            &mut input,
            &mut tree,
            &mut local,
            vec![press(Key::Character(key.into()), modifiers, text)],
        );
        (messages, local.0)
    };
    assert_eq!(edit(true, "v", None, None), (vec![], None));
    assert_eq!(edit(false, "x", None, None), (vec![], None));
    assert_eq!(
        edit(true, "x", None, None),
        (vec![" two".into()], Some("one".into()))
    );
    assert_eq!(edit(true, "v", Some("A\r\nB\nC"), None).0, ["A B C two"]);
    assert_eq!(edit(true, "z", None, Some("´z")).0, ["´z two"]);
    let words = text_input::Value::new("one two");
    assert_eq!(words.word_at(3), 0..3);
    assert_eq!(words.word_at(4), 4..7);
}

#[test]
fn arrow_and_wheel_commit_only_changes() {
    for (key, delta, value, next) in [
        (key::Named::ArrowUp, 1., 2, 3),
        (key::Named::ArrowDown, -1., 2, 1),
    ] {
        for start in [value, next] {
            let arrow = press(Key::Named(key), Modifiers::empty(), None);
            let wheel = Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0., y: delta },
            });
            for events in [
                vec![arrow],
                vec![
                    Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::CTRL)),
                    wheel,
                ],
            ] {
                let mut slider = Slider::new(1..=3, start, Some).on_release(None);
                let mut tree = Tree::new(&slider as &dyn Widget<Option<i32>, Theme, Renderer>);
                let messages = send(&mut slider, &mut tree, &mut Local::default(), events);
                if start == value {
                    assert_eq!(messages, [Some(next), None]);
                } else {
                    assert!(messages.is_empty());
                }
            }
        }
    }
}

#[test]
fn a_right_to_left_line_can_begin_with_a_number() {
    let mut editor = Editor::with_text("12. \u{5e9}\u{5dc}\u{5d5}\u{5dd}");
    editor.update(
        Size::new(300.0, 100.0),
        Font::DEFAULT,
        Pixels(16.0),
        LineHeight::default(),
        Wrapping::Word,
        &mut PlainText,
    );
    let caret = |editor: &Editor| match editor.selection() {
        Selection::Caret(position) => position.x,
        Selection::Range(_) => panic!("nothing is selected"),
    };

    // The start is on the right, the end on the left.
    let start = caret(&editor);
    editor.perform(Action::Move(Motion::End));
    assert!(caret(&editor) < start);

    editor.perform(Action::SelectAll);
    assert!(matches!(editor.selection(), Selection::Range(ranges) if !ranges.is_empty()));
}

#[test]
fn a_place_in_a_later_line_counts_what_comes_before() {
    for (content, second) in [("one\ntwo", 4), ("one\r\ntwo", 5)] {
        let paragraph = Paragraph::with_text(Text {
            content,
            bounds: Size::new(200.0, 200.0),
            size: Pixels(16.0),
            line_height: LineHeight::Absolute(Pixels(20.0)),
            font: Font::DEFAULT,
            align_x: Alignment::Default,
            align_y: alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::Word,
        });
        let hit = |y| paragraph.hit_test(Point::new(0.0, y));

        assert_eq!(hit(10.0), Some(Hit::CharOffset(0)));
        assert_eq!(hit(30.0), Some(Hit::CharOffset(second)));
    }
}

#[test]
fn a_multiline_editor_takes_both_characters_of_an_accent_key() {
    use iced::widget::text_editor::{Binding, KeyPress, Status};
    let key = Key::Character("z".into());
    let binding = Binding::<()>::from_key_press(KeyPress {
        key: key.clone(),
        modified_key: key,
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        modifiers: Modifiers::empty(),
        text: Some("´z".into()),
        status: Status::Focused { is_hovered: false },
    });
    assert!(
        matches!(binding, Some(Binding::Sequence(keys)) if matches!(keys.as_slice(), [Binding::Insert('´'), Binding::Insert('z')]))
    );
}
