//! Drawing with programs of one's own for the graphics card. Cove has none;
//! iced_renderer names these.
use crate::core::{self, Rectangle};

/// Something drawn with a program of its own.
pub trait Primitive {}

/// A renderer that can draw it.
pub trait Renderer: core::Renderer {
    /// Draws it within `bounds`.
    fn draw_primitive(&mut self, bounds: Rectangle, primitive: impl Primitive);
}
