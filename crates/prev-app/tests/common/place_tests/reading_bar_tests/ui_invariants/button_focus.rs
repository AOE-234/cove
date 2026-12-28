//! A button that had the keyboard gives it up to the field clicked after it.

use super::*;
use crate::app::assistant::{AssistantModel, PanelMessage};
use iced::advanced::widget::operation::Focusable;

struct Focus {
    at: Option<Rectangle>,
    seen: Vec<Rectangle>,
}

impl Operation for Focus {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        bounds: Rectangle,
        state: &mut dyn Focusable,
    ) {
        self.seen.push(bounds);
        if self.at == Some(bounds) {
            state.focus();
        } else {
            state.unfocus();
        }
    }
}

fn focus(app: &mut App, at: Option<Rectangle>) -> Vec<Rectangle> {
    let mut focus = Focus { at, seen: vec![] };
    app.operate(&mut focus);
    focus.seen
}

/// What the window says to a Space typed in the clicked `field`, after the
/// button at `at` had the keyboard.
fn space_after(app: &mut App, at: Rectangle, field: Rectangle) -> Vec<Message> {
    focus(app, Some(at));
    toolbar_click(app, field.center());
    let space = Key::Named(keyboard::key::Named::Space);
    app.pass(&[Event::Keyboard(keyboard::Event::KeyPressed {
        key: space.clone(),
        modified_key: space,
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Space),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: Some(" ".into()),
        repeat: false,
    })])
}

#[test]
fn a_space_in_the_keywords_never_removes_the_photos_place() {
    load_ui_fonts();
    let mut app = App::open_with("Camera.jpg", prev_test_kit::formats::photo_with_place, held);
    app.frame(TITLE_BAR, Size::new(1200., 1400.), false);
    finish(&mut app);
    let path = app._dir.path().join("Camera.jpg");
    let before = std::fs::read(&path).unwrap();
    app.send_image(I::TogglePanel(image_window::Panel::Inspector));
    finish(&mut app);
    let label = label_bounds(&mut app, "Remove Location Info").expect("the button");
    let fields = text_inputs(&mut app);
    let (below, _) = (fields.iter().copied().map(|field| (field, field.y)))
        .filter(|(_, y)| *y > label.y)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .expect("the keywords");
    let buttons = focus(&mut app, None);
    let button = (buttons.into_iter())
        .find(|button| button.contains(label.center()))
        .expect("the button takes the keyboard");
    let messages = space_after(&mut app, button, below);
    let removes = |m: &Message| matches!(m, Message::Image(_, I::RemoveLocation));
    let typed =
        |m: &Message| matches!(m, Message::Image(_, I::KeywordsChanged(text)) if text == " ");
    let (removed, wrote) = (messages.iter().any(removes), messages.iter().any(typed));
    app.deliver(messages);
    finish(&mut app);
    let kept = std::fs::read(&path).unwrap() == before;
    assert!(
        kept && wrote && !removed,
        "file kept {kept}, typed {wrote}, asked to remove {removed}"
    );
}

#[test]
fn a_space_in_a_question_never_presses_the_assistants_buttons() {
    load_ui_fonts();
    let mut app = with_assistant(1300.);
    app.deliver(vec![Message::Models(Ok(vec![AssistantModel {
        id: "ollama-paper".into(),
        provider: "ollama".into(),
        model: "paper".into(),
        address: None,
        context: None,
        name: None,
        vision: None,
        other: Default::default(),
    }]))]);
    let doc = app.doc();
    app.send(Message::Assistant(
        doc,
        PanelMessage::Input("Is this".into()),
    ));
    let field = *text_inputs(&mut app).last().expect("the question");
    let fields = text_inputs(&mut app);
    let buttons = focus(&mut app, None);
    let (mut tried, mut wrong) = (0, vec![]);
    for button in buttons {
        if button.x < field.x - 40. || fields.contains(&button) {
            continue;
        }
        tried += 1;
        for message in space_after(&mut app, button, field) {
            if let Message::Assistant(_, message) = message
                && !matches!(&message, PanelMessage::Input(text) if text.trim() == "Is this")
            {
                wrong.push(format!("{message:?}"));
            }
        }
    }
    assert!(tried >= 2, "{tried} buttons");
    assert!(wrong.is_empty(), "pressed by a Space: {wrong:?}");
}
