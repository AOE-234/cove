//! The page number field reports when it stops being edited without
//! Return: Esc, a click elsewhere, the window losing focus, or a command
//! such as Find that gives the keyboard to another field. Iced's text input
//! keeps no such callback, so this wrapper remembers the focus it saw last.

use iced::advanced::layout::Layout;
use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Shell, Widget, renderer};
use iced::keyboard::{Event as KeyEvent, Key, Modifiers, key::Named};
use iced::widget::text_input::TextInput;
use iced::{Element, Event, Rectangle, Renderer, Theme, mouse, window};
use std::cell::Cell;

type FieldState =
    iced::widget::text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>;
type FocusBinding<Message> = (bool, fn(bool) -> Message);

pub struct Leaving<'a, Message> {
    field: Element<'a, Message>,
    on_leave: Message,
    on_enter: Option<Message>,
}

pub fn leaving<'a, Message: Clone + 'a>(
    field: impl Into<Element<'a, Message>>,
    on_leave: Message,
    on_enter: Option<Message>,
) -> Element<'a, Message> {
    Element::new(Leaving {
        field: field.into(),
        on_leave,
        on_enter,
    })
}

fn focused(tree: &mut Tree) -> Option<&mut FieldState> {
    let state = tree.state.downcast_mut::<FieldState>();
    state.is_focused().then_some(state)
}

/// Whether the field had the keyboard when it was last looked at.
#[derive(Default)]
struct Held(bool);

impl<Message: Clone> Widget<Message, Theme, Renderer> for Leaving<'_, Message> {
    crate::delegate_widget!(
        self.field,
        Message => children, diff, size, size_hint, layout, draw, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let field = &mut tree.children[0];
        tree.state.downcast_mut::<Held>().0 |= focused(field).is_some();
        (self.field.as_widget_mut()).operate(field, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let field = &mut tree.children[0];
        let held = tree.state.downcast_mut::<Held>();
        let was = held.0 || focused(field).is_some();
        // The text input stays focused behind an inactive window; an
        // abandoned number should not wait there.
        if let Event::Window(window::Event::Unfocused) = event
            && let Some(state) = focused(field)
        {
            state.unfocus();
        }
        self.field.as_widget_mut().update(
            field, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        held.0 = focused(field).is_some();
        match (was, held.0) {
            (true, false) => shell.publish(self.on_leave.clone()),
            (false, true) => {
                if let Some(message) = self.on_enter.clone() {
                    shell.publish(message);
                }
            }
            _ => {}
        }
    }
}

struct WatchState {
    /// Focus state observed after a widget operation (such as ⌘F or Tab).
    operated: Option<bool>,
    /// Whether the window itself is active; losing window focus hides the
    /// visual ring without clearing the text input's returning keyboard target.
    window_active: bool,
}

impl Default for WatchState {
    fn default() -> Self {
        Self {
            operated: None,
            window_active: true,
        }
    }
}

/// Reports when a text input gains or loses focus, including via Esc,
/// clicking outside, window focus loss, or widget operations.
pub struct FocusWatch<'a, Message> {
    field: Element<'a, Message>,
    focused: bool,
    on_change: Option<Box<dyn Fn(bool) -> Message + 'a>>,
    search: Option<SearchKeys<Message>>,
    /// Sent when the person presses inside the field.
    on_press: Option<Message>,
}

pub struct SearchKeys<Message> {
    pub next: Message,
    pub previous: Message,
    pub dismiss: Message,
    pub enabled: bool,
}

pub fn search<'a, Message: Clone + 'a>(
    field: TextInput<'a, Message>,
    changed: impl Fn(String) -> Message + 'a,
    focus: Option<FocusBinding<Message>>,
    keys: SearchKeys<Message>,
) -> Element<'a, Message> {
    let field = field
        .on_submit_maybe(keys.enabled.then(|| keys.next.clone()))
        .on_input(changed);
    Element::new(FocusWatch {
        field: field.into(),
        focused: focus.is_some_and(|(focused, _)| focused),
        on_change: focus.map(|(_, message)| Box::new(message) as Box<dyn Fn(bool) -> Message + 'a>),
        search: Some(keys),
        on_press: None,
    })
}

/// Reports when `field` gains or loses keyboard focus (a click, Tab, ⌘F,
/// Esc, a click elsewhere, or the window going inactive), so the field's
/// frame can show the focus ring only while typing would reach it. Also
/// sends `on_press` when the person presses inside the field, so a
/// deliberate click can be told apart from focus the app gave the field by
/// itself.
pub fn watch_focus_and_press<'a, Message: Clone + 'a>(
    field: impl Into<Element<'a, Message>>,
    focused: bool,
    on_change: impl Fn(bool) -> Message + 'a,
    on_press: Message,
) -> Element<'a, Message> {
    Element::new(FocusWatch {
        field: field.into(),
        focused,
        on_change: Some(Box::new(on_change)),
        search: None,
        on_press: Some(on_press),
    })
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for FocusWatch<'_, Message> {
    crate::delegate_widget!(
        self.field,
        Message => diff, size, size_hint, layout, draw, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<WatchState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(WatchState::default())
    }

    fn children(&self) -> Vec<Tree> {
        let mut child = Tree::new(&self.field);
        if self.focused {
            let state = child.state.downcast_mut::<FieldState>();
            state.focus();
            state.move_cursor_to_end();
        }
        vec![child]
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.field
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
        tree.state.downcast_mut::<WatchState>().operated =
            Some(focused(&mut tree.children[0]).is_some());
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let field = &mut tree.children[0];
        let watch = tree.state.downcast_mut::<WatchState>();
        let was_shown = focused(field).is_some() && watch.window_active;
        match event {
            Event::Window(window::Event::Unfocused) => watch.window_active = false,
            Event::Window(window::Event::Focused) => watch.window_active = true,
            _ => {}
        }
        let active = watch.window_active;
        let operated = watch.operated.take();

        if active
            && !shell.is_event_captured()
            && let Some(search) = &self.search
            && search.enabled
            && let Some(state) = focused(field)
            && let Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. }) = event
        {
            match (key, *modifiers) {
                (Key::Named(Named::Enter), Modifiers::SHIFT) => {
                    shell.publish(search.previous.clone());
                    shell.capture_event();
                    return;
                }
                (Key::Named(Named::Escape), modifiers) if modifiers.is_empty() => {
                    state.unfocus();
                    shell.publish(search.dismiss.clone());
                    shell.capture_event();
                }
                _ => {}
            }
        }
        if let Some(message) = &self.on_press
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && cursor.is_over(layout.bounds())
            && !shell.is_event_captured()
        {
            shell.publish(message.clone());
        }

        self.field.as_widget_mut().update(
            field, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let now_shown = focused(field).is_some() && active;
        if let Some(on_change) = &self.on_change
            && (now_shown != was_shown
                || operated
                    .is_some_and(|op| (op && active) == now_shown && now_shown != self.focused))
        {
            shell.publish(on_change(now_shown));
        }
    }
}

/// Keeps `typing` telling whether a field anywhere in `content` has the
/// keyboard, so ⌘Z meant for its words never reaches the document. A press
/// outside gives the keyboard back even where a layer hides it from the field.
pub fn note_typing<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    typing: &'a Cell<bool>,
) -> Element<'a, Message> {
    Element::new(Typing(content.into(), typing))
}

struct Typing<'a, Message>(Element<'a, Message>, &'a Cell<bool>);

impl<Message> Widget<Message, Theme, Renderer> for Typing<'_, Message> {
    crate::delegate_widget!(
        self.0,
        Message => children, diff, size, size_hint, layout, draw, operate, mouse_interaction, overlay
    );

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let (content, tree) = (self.0.as_widget_mut(), &mut tree.children[0]);
        content.update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && !cursor.is_over(layout.bounds())
        {
            let mut leave = operation::focusable::unfocus::<()>();
            content.operate(tree, layout, renderer, &mut leave);
        }
        let mut focus = Focus::default();
        content.operate(tree, layout, renderer, &mut focus);
        self.1.set(focus.0);
    }
}

/// Whether anything it visits has the keyboard.
#[derive(Default)]
pub(super) struct Focus(pub(super) bool);

impl Operation for Focus {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        _: Rectangle,
        state: &mut dyn operation::Focusable,
    ) {
        self.0 |= state.is_focused();
    }
}

/// Keep the exact text-field drawing without registering a focus target.
pub fn display<'a, Message: 'a>(field: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Display(field.into()))
}

struct Display<'a, Message>(Element<'a, Message>);

impl<Message> Widget<Message, Theme, Renderer> for Display<'_, Message> {
    crate::delegate_widget!(self.0, Message => children, diff, size, size_hint, layout);

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Display<'static, ()>>()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.0.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            mouse::Cursor::Unavailable,
            viewport,
        );
    }
}
