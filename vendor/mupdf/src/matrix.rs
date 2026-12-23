use std::f32::consts::PI;
use std::ops::Mul;

use mupdf_sys::*;

use crate::same_fields;

/// A row-major 3x3 matrix used for representing transformations of coordinates
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Matrix {
    pub const IDENTITY: Matrix = Matrix {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Self {
        Self { a, b, c, d, e, f }
    }

    pub fn new_scale(x: f32, y: f32) -> Self {
        Self::new(x, 0.0, 0.0, y, 0.0, 0.0)
    }

    pub fn new_translate(x: f32, y: f32) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    pub fn new_rotate(degrees: f32) -> Self {
        let mut degrees = degrees;
        while degrees < 0.0 {
            degrees += 360.0;
        }
        while degrees >= 360.0 {
            degrees -= 360.0
        }
        let (sin, cos) = if (0.0 - degrees).abs() < 0.0001 {
            (0.0, 1.0)
        } else if (90.0 - degrees).abs() < 0.0001 {
            (1.0, 0.0)
        } else if (180.0 - degrees).abs() < 0.0001 {
            (0.0, -1.0)
        } else if (270.0 - degrees).abs() < 0.0001 {
            (-1.0, 0.0)
        } else {
            ((degrees * PI / 180.0).sin(), (degrees * PI / 180.0).cos())
        };
        Self::new(cos, sin, -sin, cos, 0.0, 0.0)
    }

    pub fn concat(&mut self, m: Matrix) -> &mut Self {
        let a = self.a * m.a + self.b * m.c;
        let b = self.a * m.b + self.b * m.d;
        let c = self.c * m.a + self.d * m.c;
        let d = self.c * m.b + self.d * m.d;
        let e = self.e * m.a + self.f * m.c + m.e;
        let f = self.e * m.b + self.f * m.d + m.f;

        self.a = a;
        self.b = b;
        self.c = c;
        self.d = d;
        self.e = e;
        self.f = f;
        self
    }

    pub fn expansion(&self) -> f32 {
        (self.a * self.d - self.b * self.c).abs().sqrt()
    }

    /// Inverts this matrix.
    ///
    /// Returns the inverse matrix, or `None` if the matrix is singular
    /// (determinant is zero or near-zero).
    pub fn invert(&self) -> Option<Self> {
        // Use double precision for intermediate calculations (matching MuPDF)
        let sa = self.a as f64;
        let sb = self.b as f64;
        let sc = self.c as f64;
        let sd = self.d as f64;

        let det = sa * sd - sb * sc;

        // Check for singular matrix
        if det.abs() > f64::EPSILON {
            let det = 1.0 / det;
            let da = sd * det;
            let db = -sb * det;
            let dc = -sc * det;
            let dd = sa * det;
            let de = -(self.e as f64) * da - (self.f as f64) * dc;
            let df = -(self.e as f64) * db - (self.f as f64) * dd;

            return Some(Self {
                a: da as f32,
                b: db as f32,
                c: dc as f32,
                d: dd as f32,
                e: de as f32,
                f: df as f32,
            });
        }

        None
    }

    /// The bare sums, without checking for NaN.
    #[inline(always)]
    pub fn transform_xy(&self, x: f32, y: f32) -> (f32, f32) {
        (
            x * self.a + y * self.c + self.e,
            x * self.b + y * self.d + self.f,
        )
    }
}

/// The transformation of `self`, then that of the other.
impl Mul for Matrix {
    type Output = Self;

    fn mul(mut self, then: Matrix) -> Self {
        self.concat(then);
        self
    }
}

same_fields!(Matrix, fz_matrix, a, b, c, d, e, f);

impl From<&Matrix> for fz_matrix {
    fn from(val: &Matrix) -> Self {
        val.clone().into()
    }
}
