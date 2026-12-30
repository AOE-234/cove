//! Dispatch real widget events using an isolated clipboard and software renderer.
use iced::advanced::graphics::text::{Editor, Paragraph};
use iced::advanced::text::editor::{Action, Editor as _, Motion, Position, Selection};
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
    send_at(widget, tree, local, events, Point::new(5., 5.))
}

fn send_at<M: Clone>(
    widget: &mut dyn Widget<M, Theme, Renderer>,
    tree: &mut Tree,
    local: &mut Local,
    events: Vec<Event>,
    pointer: Point,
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
            mouse::Cursor::Available(pointer),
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
fn a_selection_in_mixed_text_shades_only_its_own_letters() {
    // Drawn as "abc גבא": the aleph, chosen last, is at the far right.
    let mut editor = Editor::with_text("abc \u{5d0}\u{5d1}\u{5d2}");
    editor.update(
        Size::new(300.0, 100.0),
        Font::DEFAULT,
        Pixels(16.0),
        LineHeight::default(),
        Wrapping::Word,
        &mut PlainText,
    );
    let mut spans = |letters| {
        editor.perform(Action::Move(Motion::DocumentStart));
        for _ in 0..letters {
            editor.perform(Action::Select(Motion::Right));
        }
        match editor.selection() {
            Selection::Range(spans) => spans,
            Selection::Caret(_) => panic!("nothing is selected"),
        }
    };

    let latin = spans(4);
    assert_eq!(latin.len(), 1, "{latin:?}");
    let all = spans(7);
    assert_eq!(all.len(), 1, "{all:?}");
    let mixed = spans(5);
    let [first, aleph] = mixed.as_slice() else {
        panic!("one span for the Latin letters and one for the aleph: {mixed:?}")
    };
    assert_eq!(first, &latin[0]);
    assert_eq!(aleph.y, first.y);
    assert!(aleph.x > first.x + first.width + 1.0, "{mixed:?}");
    assert!((aleph.x + aleph.width - (all[0].x + all[0].width)).abs() < 0.5);
}

#[test]
fn typing_in_a_secure_field_keeps_the_caret_on_its_dots() {
    // Five narrow letters are drawn as five wide dots. A click past the third
    // dot lands there, before the next layout as well as after it.
    let typed_after_click = |value: &str, typed: Vec<Event>| {
        let mut input = TextInput::new("", value).secure(true).on_input(|s| s);
        let mut tree = Tree::new(&input as &dyn Widget<String, Theme, Renderer>);
        let state: &mut text_input::State<Paragraph> = tree.state.downcast_mut();
        state.focus();
        let mut events = typed;
        events.push(Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        )));
        events.push(press(
            Key::Character("X".into()),
            Modifiers::empty(),
            Some("X"),
        ));
        send_at(
            &mut input,
            &mut tree,
            &mut Local::default(),
            events,
            Point::new(24., 5.),
        )
        .pop()
        .unwrap()
    };
    let letter = || press(Key::Character("i".into()), Modifiers::empty(), Some("i"));
    let laid_out = typed_after_click("iiiii", vec![]);
    assert!(!laid_out.ends_with('X'), "{laid_out}");
    assert_eq!(
        typed_after_click("", std::iter::repeat_with(letter).take(5).collect()),
        laid_out
    );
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

#[test]
fn paste_after_switching_windows_reads_the_new_clipboard() {
    let mut input = TextInput::new("", "").on_input(|s| s);
    let mut tree = Tree::new(&input as &dyn Widget<String, Theme, Renderer>);
    tree.state
        .downcast_mut::<text_input::State<Paragraph>>()
        .focus();
    let paste = || press(Key::Character("v".into()), Modifiers::COMMAND, None);
    let mut local = Local(Some("first".into()));
    let first = send(
        &mut input,
        &mut tree,
        &mut local,
        vec![paste(), Event::Window(iced::window::Event::Unfocused)],
    );
    assert_eq!(first, ["first"]);
    local.0 = Some("second".into());
    let next = send(
        &mut input,
        &mut tree,
        &mut local,
        vec![Event::Window(iced::window::Event::Focused), paste()],
    );
    assert_eq!(next, ["firstsecond"]);
}

#[test]
fn rich_text_selects_without_a_link_click_handler() {
    use iced::widget::text::{Rich, Span};
    let mut rich = Rich::<(), _, Theme, Renderer>::with_spans([Span::new("Select these words")])
        .on_selection(|range| range);
    let mut tree = Tree::new(&rich as &dyn Widget<std::ops::Range<usize>, Theme, Renderer>);
    let mut local = Local::default();
    let mouse = |event| vec![Event::Mouse(event)];
    send(
        &mut rich,
        &mut tree,
        &mut local,
        mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    );
    let position = Point::new(70., 5.);
    let ranges = send_at(
        &mut rich,
        &mut tree,
        &mut local,
        mouse(mouse::Event::CursorMoved { position }),
        position,
    );
    assert!(matches!(&ranges[..], [range] if !range.is_empty()));
    // Dragged on past the end, it takes in the last letter too.
    let position = Point::new(500., 90.);
    let ranges = send_at(
        &mut rich,
        &mut tree,
        &mut local,
        mouse(mouse::Event::CursorMoved { position }),
        position,
    );
    assert!(matches!(&ranges[..], [range] if range.end == "Select these words".len()));
}

#[test]
fn right_click_after_a_link_disappears_has_no_target() {
    use iced::widget::text::{Rich, Span};
    let mut rich = Rich::<_, _, Theme, Renderer>::with_spans([Span::new("Link").link(1)])
        .on_link_context(|link| link);
    let mut tree = Tree::new(&rich as &dyn Widget<i32, Theme, Renderer>);
    let mut local = Local::default();
    let click = || {
        vec![Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Right,
        ))]
    };
    assert_eq!(send(&mut rich, &mut tree, &mut local, click()), [1]);
    let mut empty = Rich::<i32, _, Theme, Renderer>::new().on_link_context(|link| link);
    assert!(send(&mut empty, &mut tree, &mut local, click()).is_empty());
}

#[test]
fn a_table_without_columns_resolves_its_width_and_has_no_rows() {
    let mut table = iced::widget::table::Table::<(), Theme, Renderer>::new([], [()]).width(80);
    let mut tree = Tree::new(&table as &dyn Widget<(), Theme, Renderer>);
    let renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        16.into(),
        Some("tiny-skia"),
    ))
    .unwrap();
    let limits = layout::Limits::new(Size::ZERO, Size::new(220., 40.));
    let node = table.layout(&mut tree, &renderer, &limits);
    assert_eq!(node.size(), Size::new(80., 0.));
    assert!(node.children().is_empty());
}

#[test]
fn an_editor_tells_only_of_lines_it_has() {
    let lay_out = |height| {
        let mut editor = Editor::with_text("one\ntwo");
        editor.update(
            Size::new(300.0, height),
            Font::DEFAULT,
            Pixels(16.0),
            LineHeight::Absolute(Pixels(20.0)),
            Wrapping::Word,
            &mut PlainText,
        );
        editor
    };
    for (height, below) in (1..80).flat_map(|h| (0..60).map(move |b| (h as f32, b as f32))) {
        let mut editor = lay_out(height);
        editor.show(Position { line: 1, column: 0 }, -below);
        let first = editor.first_row().line;
        assert!(first < 2, "{height} {below}: {first}");
    }
    let editor = lay_out(100.0);
    assert_eq!(editor.line_top(1), Some(20.0));
    assert_eq!(editor.line_top(2), None);
}
