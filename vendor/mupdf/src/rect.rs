use mupdf_sys::*;

use crate::{same_fields, Matrix, Point, Quad};

/// A rectangle using integers instead of floats
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

/// A rectangle represented by two diagonally opposite corners at arbitrary coordinates
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl IRect {
    pub fn width(&self) -> usize {
        self.x1.saturating_sub(self.x0).max(0) as usize
    }

    pub fn height(&self) -> usize {
        self.y1.saturating_sub(self.y0).max(0) as usize
    }
}

impl Rect {
    /// MuPDF's rectangle without edges, `fz_infinite_rect`.
    pub const INF: Self = Rect {
        x0: 0x8000_0000_u32 as i32 as f32,
        y0: 0x8000_0000_u32 as i32 as f32,
        x1: 0x7fff_ff80 as f32,
        y1: 0x7fff_ff80 as f32,
    };

    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        !self.is_empty() && x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn width(&self) -> f32 {
        if self.is_empty() {
            0.0
        } else {
            self.x1 - self.x0
        }
    }

    pub fn height(&self) -> f32 {
        if self.is_empty() {
            0.0
        } else {
            self.y1 - self.y0
        }
    }

    /// The smallest rectangle holding every point; `None` without points.
    pub(crate) fn around(points: impl IntoIterator<Item = Point>) -> Option<Self> {
        points
            .into_iter()
            .map(|p| Self::new(p.x, p.y, p.x, p.y))
            .reduce(|a, b| {
                Self::new(
                    a.x0.min(b.x0),
                    a.y0.min(b.y0),
                    a.x1.max(b.x1),
                    a.y1.max(b.y1),
                )
            })
    }

    /// The whole pixels this covers, give or take a thousandth of one.
    pub fn round(&self) -> IRect {
        unsafe { fz_round_rect((*self).into()) }.into()
    }

    pub fn transform(&self, matrix: &Matrix) -> Self {
        unsafe { fz_transform_rect((*self).into(), matrix.into()) }.into()
    }

    pub fn intersect(&self, rect: &Self) -> Self {
        unsafe { fz_intersect_rect((*self).into(), (*rect).into()) }.into()
    }
}

impl From<Rect> for Quad {
    fn from(r: Rect) -> Self {
        Quad::new(
            Point::new(r.x0, r.y0),
            Point::new(r.x1, r.y0),
            Point::new(r.x0, r.y1),
            Point::new(r.x1, r.y1),
        )
    }
}

same_fields!(Rect, fz_rect, x0, y0, x1, y1);
same_fields!(IRect, fz_irect, x0, y0, x1, y1);
