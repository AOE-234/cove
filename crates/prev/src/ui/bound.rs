//! A press that belongs to what was pressed, not to where it was pressed.
//!
//! Iced keeps a button's state, including a mouse press in progress, by
//! the button's place in the widget tree. In a list whose rows can change
//! while the mouse is down (a recent file removed, two swapped, a picture
//! replaced), the row under the pointer at the release can be another
//! file's, and the plain button would open it. [`Bound`] names what its
//! content stands for; when the widget at its place stands for something
//! else, everything under it starts afresh, so the press is forgotten and
//! the release does nothing. A press and release on an unchanged row work
//! as they always did.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

type Observe<'a, M> = Box<dyn Fn(&Event, mouse::Cursor, Rectangle) -> Option<(M, bool)> + 'a>;

/// `content`, whose state lasts only while it stands for `target`.
pub struct Bound<'a, T, Message, Theme, Renderer> {
    target: T,
    keyboard_blocked: bool,
    keep_modifiers: bool,
    observe: Option<Observe<'a, Message>>,
    content: Element<'a, Message, Theme, Renderer>,
}

impl<'a, T, Message, Theme, Renderer> Bound<'a, T, Message, Theme, Renderer> {
    pub fn new(target: T, content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            target,
            keyboard_blocked: false,
            keep_modifiers: false,
            observe: None,
            content: content.into(),
        }
    }

    pub fn block_keyboard(mut self, blocked: bool) -> Self {
        self.keyboard_blocked = blocked;
        self
    }

    /// A second viewport still needs transient Command changes for pinch zoom.
    pub(crate) fn viewport_only(mut self) -> Self {
        self.keyboard_blocked = true;
        self.keep_modifiers = true;
        self
    }

    pub fn observe(
        mut self,
        observe: impl Fn(&Event, mouse::Cursor, Rectangle) -> Option<(Message, bool)> + 'a,
    ) -> Self {
        self.observe = Some(Box::new(observe));
        self
    }
}

/// What the content at this place stood for when its state was made.
struct Target<T>(T);

impl<T, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Bound<'_, T, Message, Theme, Renderer>
where
    T: Clone + PartialEq + 'static,
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Target<T>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Target(self.target.clone()))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let was = tree.state.downcast_mut::<Target<T>>();
        if was.0 == self.target {
            tree.diff_children(std::slice::from_ref(&self.content));
        } else {
            was.0 = self.target.clone();
            tree.children = self.children();
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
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
        self.content.as_widget().draw(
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
        self.content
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
        if self.keyboard_blocked
            && matches!(event, Event::Keyboard(_) | Event::InputMethod(_))
            && !(self.keep_modifiers
                && matches!(event, Event::Keyboard(iced::keyboard::Event::ModifiersChanged(_))))
        {
            return;
        }
        if let Some((message, capture)) = self
            .observe
            .as_ref()
            .and_then(|observe| observe(event, cursor, layout.bounds()))
        {
            shell.publish(message);
            if capture {
                shell.capture_event();
                return;
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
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
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, T, Message, Theme, Renderer> From<Bound<'a, T, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    T: Clone + PartialEq + 'static,
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(bound: Bound<'a, T, Message, Theme, Renderer>) -> Self {
        Element::new(bound)
    }
}
