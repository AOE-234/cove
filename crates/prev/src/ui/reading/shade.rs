//! Hover and press shading that eases, for a button that paints its own.
//!
//! The button itself is untouched: it answers at once, over the same area.
//! Only its [`fill`] comes and goes with the shade around it.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::button;
use iced::{Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};
use std::cell::Cell;

use crate::ui::motion::Glide;

thread_local! {
    /// How far the hover and the press of the button being drawn have come.
    static SHOWN: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// How far a button's shading has come, its hover's and its press's, each
/// from 0 to 1.
pub struct Shading {
    hover: Glide,
    press: Glide,
}

impl Shading {
    pub fn new(shaded: bool) -> Self {
        let shown = f32::from(shaded);
        Self {
            hover: Glide::new(shown),
            press: Glide::new(shown),
        }
    }

    /// Eases towards a pointer `over` the button, or `down` on it. True
    /// while there is further to go.
    pub fn advance(&mut self, over: bool, down: bool, now: std::time::Instant) -> bool {
        self.hover.go_to(f32::from(over), Glide::SHADE);
        // It goes down faster than it comes up, as a key does.
        self.press
            .go_to(f32::from(down), if down { 0.06 } else { Glide::SHADE });
        let hovering = self.hover.advance(now);
        self.press.advance(now) || hovering
    }

    /// What to draw. At rest that is where the pointer is now.
    pub fn shown(&self, over: bool, down: bool) -> (f32, f32) {
        if self.hover.moving() || self.press.moving() {
            (self.hover.value(), self.press.value())
        } else {
            (f32::from(over), f32::from(down))
        }
    }
}

/// A button's fill between nothing, `hover` and `pressed`.
pub fn fill(status: button::Status, hover: Color, pressed: Color) -> Option<Color> {
    let (over, down) = SHOWN.get().unwrap_or(match status {
        button::Status::Pressed => (1.0, 1.0),
        button::Status::Hovered => (1.0, 0.0),
        _ => (0.0, 0.0),
    });
    let mix = |from: f32, to: f32| from + (to - from) * down;
    (over > 0.0).then(|| {
        Color {
            r: mix(hover.r, pressed.r),
            g: mix(hover.g, pressed.g),
            b: mix(hover.b, pressed.b),
            a: mix(hover.a, pressed.a),
        }
        .scale_alpha(over)
    })
}

/// Eases the [`fill`] of the button in `content`.
pub fn eased<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Eased(content.into()))
}

struct Eased<'a, M>(Element<'a, M>);

struct State {
    shading: Shading,
    pressed: bool,
}

impl State {
    fn pointer(&self, layout: Layout<'_>, cursor: Cursor) -> (bool, bool) {
        let over = cursor.is_over(layout.bounds());
        (over, over && self.pressed)
    }
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Eased<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            shading: Shading::new(false),
            pressed: false,
        })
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
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.0
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.pressed = cursor.is_over(layout.bounds());
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.pressed = false;
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                let (over, down) = state.pointer(layout, cursor);
                if state.shading.advance(over, down, *now) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        self.0.as_widget_mut().update(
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

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let (over, down) = state.pointer(layout, cursor);
        let before = SHOWN.replace(Some(state.shading.shown(over, down)));
        self.0.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        SHOWN.set(before);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.0
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.0.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
