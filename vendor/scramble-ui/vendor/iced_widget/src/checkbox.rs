//! The box of a task in a list, which shows whether it is done.
use crate::core::alignment;
use crate::core::layout;
use crate::core::mouse;
use crate::core::renderer;
use crate::core::text;
use crate::core::widget::Tree;
use crate::core::{
    Border, Element, Layout, Length, Pixels, Rectangle, Size, Theme, Widget,
};

/// A box with or without a check mark. It cannot be pressed.
pub struct Checkbox {
    is_checked: bool,
    size: f32,
}

impl Checkbox {
    /// Creates a new [`Checkbox`].
    pub fn new(is_checked: bool) -> Self {
        Checkbox {
            is_checked,
            size: 16.0,
        }
    }

    /// Sets the size of the [`Checkbox`].
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = size.into().0;
        self
    }
}

impl<Message, Renderer> Widget<Message, Theme, Renderer> for Checkbox
where
    Renderer: text::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        _limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let palette = theme.extended_palette();
        let (background, border) = if self.is_checked {
            let color = palette.background.strong.color;
            (color, color)
        } else {
            (
                palette.background.weaker.color,
                palette.background.weak.color,
            )
        };

        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    radius: 2.0.into(),
                    width: 1.0,
                    color: border,
                },
                ..renderer::Quad::default()
            },
            background,
        );

        if self.is_checked {
            renderer.fill_text(
                text::Text {
                    content: Renderer::CHECKMARK_ICON.to_string(),
                    font: Renderer::ICON_FONT,
                    size: Pixels(bounds.height * 0.7),
                    line_height: text::LineHeight::default(),
                    bounds: bounds.size(),
                    align_x: text::Alignment::Center,
                    align_y: alignment::Vertical::Center,
                    shaping: text::Shaping::Basic,
                    wrapping: text::Wrapping::default(),
                },
                bounds.center(),
                palette.primary.base.text,
                *viewport,
            );
        }
    }
}

impl<'a, Message, Renderer> From<Checkbox>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Renderer: 'a + text::Renderer,
{
    fn from(checkbox: Checkbox) -> Self {
        Element::new(checkbox)
    }
}
