//! Colors as the graphics card takes them.
use crate::core::Color;

use bytemuck::{Pod, Zeroable};

/// A color packed as 4 floats representing RGBA channels. They are mixed as
/// they are, as a web page mixes them.
#[derive(Debug, Clone, Copy, PartialEq, Zeroable, Pod)]
#[repr(C)]
pub struct Packed([f32; 4]);

impl Packed {
    /// Returns the internal components of the [`Packed`] color.
    pub fn components(self) -> [f32; 4] {
        self.0
    }

    /// The color at `alpha` of its strength.
    pub fn scale_alpha(self, alpha: f32) -> Self {
        let [r, g, b, a] = self.0;
        Self([r, g, b, a * alpha])
    }
}

/// Packs a [`Color`].
pub fn pack(color: impl Into<Color>) -> Packed {
    let Color { r, g, b, a } = color.into();
    Packed([r, g, b, a])
}
