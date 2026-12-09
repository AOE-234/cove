//! The page number field reports when it stops being edited without
//! Return: Esc, a click elsewhere, or the window losing focus. Iced's text
//! input keeps no such callback, so this wrapper compares its focus before
//! and after each event.
use std::{cell::Cell, rc::Rc};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay, renderer};
use iced::keyboard::{Event as KeyEvent, Key, Modifiers, key::Named};
use iced::widget::text_input::TextInput;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

type FieldState =
    iced::widget::text_input::State<<Renderer as iced::advanced::text::Renderer>::Paragraph>;
type FocusBinding<Message> = (bool, fn(bool) -> Message);

#[cfg(target_os = "macos")]
pub(crate) struct Leaving<'a, Message> {
    field: Element<'a, Message>,
    on_leave: Message,
    on_enter: Option<Message>,
}

#[cfg(target_os = "macos")]
pub(crate) fn leaving<'a, Message: Clone + 'a>(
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

#[cfg(target_os = "macos")]
impl<Message: Clone> Widget<Message, Theme, Renderer> for Leaving<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.field)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.field));
    }

    fn size(&self) -> Size<Length> {
        self.field.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.field.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.field
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.field.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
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
        let was = focused(field).is_some();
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
        match (was, focused(field).is_some()) {
            (true, false) => shell.publish(self.on_leave.clone()),
            (false, true) => {
                if let Some(message) = self.on_enter.clone() {
                    shell.publish(message);
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.field.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.field.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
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

pub(crate) struct FocusWatch<'a, Message> {
    field: Element<'a, Message>,
    focused: bool,
    on_change: Option<Box<dyn Fn(bool) -> Message + 'a>>,
    search: Option<SearchState<Message>>,
    /// Sent when the person presses inside the field.
    on_press: Option<Message>,
}

/// Reports when a text input gains or loses focus, including via Esc,
/// clicking outside, window focus loss, or widget operations.
pub(crate) struct SearchKeys<Message> {
    pub next: Message,
    pub previous: Message,
    pub dismiss: Option<Message>,
    pub enabled: bool,
}

struct SearchState<Message> {
    keys: SearchKeys<Message>,
    nonempty: Rc<Cell<bool>>,
}

pub(crate) fn search<'a, Message: Clone + 'a>(
    field: TextInput<'a, Message>,
    nonempty: bool,
    changed: impl Fn(String) -> Message + 'a,
    focus: Option<FocusBinding<Message>>,
    keys: SearchKeys<Message>,
) -> Element<'a, Message> {
    let nonempty = Rc::new(Cell::new(nonempty));
    let current = Rc::clone(&nonempty);
    let field = field
        .on_submit_maybe(keys.enabled.then(|| keys.next.clone()))
        .on_input(move |query| {
            current.set(!query.is_empty());
            changed(query)
        });
    Element::new(FocusWatch {
        field: field.into(),
        focused: focus.is_some_and(|(focused, _)| focused),
        on_change: focus.map(|(_, message)| {
            Box::new(message) as Box<dyn Fn(bool) -> Message + 'a>
        }),
        search: Some(SearchState { keys, nonempty }),
        on_press: None,
    })
}

/// Reports when `field` gains or loses keyboard focus (a click, Tab, ⌘F,
/// Esc, a click elsewhere, or the window going inactive), so the field's
/// frame can show the focus ring only while typing would reach it.
pub fn watch_focus<'a, Message: Clone + 'a>(
    field: impl Into<Element<'a, Message>>,
    focused: bool,
    on_change: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(FocusWatch {
        field: field.into(),
        focused,
        on_change: Some(Box::new(on_change)),
        search: None,
        on_press: None,
    })
}

/// Like [`watch_focus`], and also sends `on_press` when the person presses
/// inside the field, so a deliberate click can be told apart from focus
/// the app gave the field by itself.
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

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.field));
    }

    fn size(&self) -> Size<Length> {
        self.field.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.field.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.field
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.field.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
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
        let mut backspace = None;
        if active
            && !shell.is_event_captured()
            && let Some(search) = &self.search
            && search.keys.enabled
            && let Some(state) = focused(field)
            && let Event::Keyboard(KeyEvent::KeyPressed { key, modifiers, .. }) = event
        {
            match (key, *modifiers) {
                (Key::Named(Named::Enter), Modifiers::SHIFT) => {
                    shell.publish(search.keys.previous.clone());
                    shell.capture_event();
                    return;
                }
                (Key::Named(Named::Escape), modifiers)
                    if modifiers.is_empty() && search.keys.dismiss.is_some() =>
                {
                    if search.nonempty.get() {
                        // TextInput owns an editable value for the entire event
                        // batch. Clear that value now so a following key starts
                        // with an empty buffer even before the model is rebuilt.
                        state.select_all();
                        let key = Key::Named(Named::Backspace);
                        backspace = Some(Event::Keyboard(KeyEvent::KeyPressed {
                            key: key.clone(),
                            modified_key: key,
                            physical_key: iced::keyboard::key::Physical::Unidentified(
                                iced::keyboard::key::NativeCode::Unidentified,
                            ),
                            location: iced::keyboard::Location::Standard,
                            modifiers: Modifiers::empty(),
                            text: None,
                            repeat: false,
                        }));
                    } else if let Some(dismiss) = &search.keys.dismiss {
                        state.unfocus();
                        shell.publish(dismiss.clone());
                        shell.capture_event();
                    }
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
        let event = backspace.as_ref().unwrap_or(event);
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

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.field.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.field.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Keep the exact text-field drawing without registering a focus target.
#[cfg(target_os = "macos")]
pub(crate) fn display<'a, Message: 'a>(
    field: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Display(field.into()))
}

#[cfg(target_os = "macos")]
struct Display<'a, Message>(Element<'a, Message>);

#[cfg(target_os = "macos")]
impl<Message> Widget<Message, Theme, Renderer> for Display<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Display<'static, ()>>()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.0.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
