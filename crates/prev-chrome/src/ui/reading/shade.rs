//! Hover and press shading that eases, for a button that paints its own.
//!
//! The button itself is untouched: it answers at once, over the same area.
//! Only its [`fill`] comes and goes with the shade around it.

use iced::advanced::layout::Layout;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::button;
use iced::{Color, Element, Event, Rectangle, Theme, window};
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
    let mix = |from, to| crate::ui::mix(from, to, down);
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
    crate::delegate_widget!(
        self.0,
        M => children, diff, size, size_hint, layout, operate, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            shading: Shading::new(false),
            pressed: false,
        })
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
            // A window left behind may never hear of the release.
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(window::Event::Unfocused) => {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::{Point, Size};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use std::rc::Rc;

    /// A press whose release went to another app leaves nothing pressed.
    #[test]
    fn leaving_the_window_lets_go_of_a_pressed_button() {
        crate::ui::motion::set_reduced(true);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut cache = Cache::default();
        let mut pressed = |events: &[Event]| {
            let seen = Rc::new(Cell::new(None));
            let drawn = Rc::clone(&seen);
            let face = button("")
                .width(40)
                .height(40)
                .on_press(())
                .style(move |_, _| {
                    drawn.set(SHOWN.get());
                    button::Style::default()
                });
            let mut ui = UserInterface::build(
                eased(face),
                Size::new(40.0, 40.0),
                std::mem::take(&mut cache),
                &mut renderer,
            );
            let at = Cursor::Available(Point::new(20.0, 20.0));
            let _ = ui.update(events, at, &mut renderer, &mut clipboard::Null, &mut vec![]);
            ui.draw(
                &mut renderer,
                &Theme::Light,
                &renderer::Style::default(),
                at,
            );
            cache = ui.into_cache();
            seen.get().unwrap().1 == 1.0
        };
        let left = mouse::Button::Left;
        assert!(pressed(&[Event::Mouse(mouse::Event::ButtonPressed(left))]));
        assert!(!pressed(&[Event::Window(window::Event::Unfocused)]));
    }
}
