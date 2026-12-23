//! Windows finishes an unfinished Japanese, Korean or Chinese word as the
//! window loses the keyboard. The focused text box must still be taking text
//! then, or the word is lost.
use iced::advanced::input_method::{Event as Ime, InputMethod};
use iced::advanced::{clipboard, renderer::Headless};
use iced::mouse::{Button, Cursor, Event as Mouse};
use iced::widget::{text_editor, text_input};
use iced::{Element, Event, Font, Pixels, Point, Renderer, Size, Theme, window};
use iced_runtime::user_interface::{Cache, State, UserInterface};

#[derive(Debug, Clone)]
enum Typed {
    Field(String),
    Editor(text_editor::Action),
}

/// Clicks the box, moves the keyboard to another window, then inserts.
/// Returns whether the box still takes text, and what arrived.
fn insert_while_unfocused(view: Element<'_, Typed, Theme, Renderer>) -> (bool, Vec<Typed>) {
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut ui = UserInterface::build(view, Size::new(200., 60.), Cache::default(), &mut renderer);
    let mut messages = vec![];
    let mut pass = |events: &[Event]| {
        let mut events = events.to_vec();
        events.push(Event::Window(window::Event::RedrawRequested(
            std::time::Instant::now(),
        )));
        let (state, _) = ui.update(
            &events,
            Cursor::Available(Point::new(20., 12.)),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        let State::Updated { input_method, .. } = state else {
            panic!("the box asked for another layout");
        };
        matches!(input_method, InputMethod::Enabled { .. })
    };
    assert!(pass(&[
        Event::Mouse(Mouse::ButtonPressed(Button::Left)),
        Event::Mouse(Mouse::ButtonReleased(Button::Left)),
    ]));
    let taking = pass(&[Event::Window(window::Event::Unfocused)]);
    pass(&[Event::InputMethod(Ime::Commit("한글".into()))]);
    (taking, messages)
}

#[test]
fn a_text_field_takes_the_word_finished_as_the_window_loses_the_keyboard() {
    let (taking, typed) =
        insert_while_unfocused(text_input("", "").on_input(Typed::Field).width(200).into());
    assert!(taking);
    assert!(matches!(&typed[..], [Typed::Field(text)] if text == "한글"));
}

#[test]
fn a_text_editor_takes_the_word_finished_as_the_window_loses_the_keyboard() {
    let content = text_editor::Content::new();
    let (taking, typed) = insert_while_unfocused(
        text_editor(&content)
            .on_action(Typed::Editor)
            .height(60)
            .into(),
    );
    assert!(taking);
    let pasted = typed.iter().filter(|typed| {
        matches!(typed, Typed::Editor(text_editor::Action::Edit(text_editor::Edit::Paste(text)))
            if text.as_str() == "한글")
    });
    assert_eq!(pasted.count(), 1);
}
