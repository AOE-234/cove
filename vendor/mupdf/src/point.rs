use mupdf_sys::fz_point;

use crate::{same_fields, Matrix};

/// A point in a two-dimensional space.
/// This is `repr(C)`, with the layout of [`fz_point`], so that MuPDF can fill a slice of them.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Apply a transformation to a point. A coordinate that is not a number counts as 0.
    pub fn transform(self, matrix: &Matrix) -> Self {
        let number = |v: f32| if v.is_nan() { 0.0 } else { v };
        let (x, y) = matrix.transform_xy(number(self.x), number(self.y));
        Self { x, y }
    }
}

same_fields!(Point, fz_point, x, y);
