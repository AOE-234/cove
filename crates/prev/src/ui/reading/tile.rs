//! A paint-only layer. The containing iced button still owns the whole hit area.
use super::*;
use iced::advanced::{Clipboard, Renderer as _, Shell, widget::tree};
use iced::{Event, window};

pub(super) struct Tile {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub tail: f32,
    pub active: bool,
    pub enabled: bool,
}

impl<M> Widget<M, Theme, iced::Renderer> for Tile {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<bool>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(false)
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let pressed = tree.state.downcast_mut::<bool>();
        let next = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                self.enabled && cursor.is_over(layout.bounds())
            }
            Event::Mouse(
                mouse::Event::ButtonReleased(mouse::Button::Left) | mouse::Event::CursorLeft,
            )
            | Event::Window(window::Event::Unfocused) => false,
            _ => return,
        };
        if next != *pressed {
            *pressed = next;
            shell.request_redraw();
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        if !self.enabled {
            return;
        }
        let bounds = layout.bounds();
        let quad = renderer::Quad {
            bounds: Rectangle {
                x: bounds.center_x() - (self.width + self.tail) / 2.,
                y: bounds.center_y() - self.height / 2.,
                width: self.width,
                height: self.height,
            },
            border: iced::border::rounded(self.radius),
            ..Default::default()
        };
        if self.active {
            renderer.fill_quad(quad, tone(theme, 0xf4ddd3, 0x3d2a22));
        }
        if cursor.is_over(bounds) {
            let pressed = *tree.state.downcast_ref::<bool>();
            let alpha = match (theme.extended_palette().is_dark, pressed) {
                (false, false) => 0.08,
                (false, true) => 0.16,
                (true, false) => 0.12,
                (true, true) => 0.22,
            };
            let shade = if self.active {
                Color::BLACK
            } else {
                ink(theme)
            };
            renderer.fill_quad(quad, shade.scale_alpha(alpha));
        }
    }
}
