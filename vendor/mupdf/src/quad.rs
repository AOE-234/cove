use mupdf_sys::fz_quad;

use crate::{same_fields, Point};

/// A representation for a region defined by 4 points
#[derive(Debug, Clone, PartialEq)]
pub struct Quad {
    pub ul: Point,
    pub ur: Point,
    pub ll: Point,
    pub lr: Point,
}

impl Quad {
    pub fn new(ul: Point, ur: Point, ll: Point, lr: Point) -> Self {
        Self { ul, ur, ll, lr }
    }
}

same_fields!(Quad, fz_quad, ul, ur, ll, lr);
