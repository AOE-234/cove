//! The sample points of a rectangle of pixels, and the part of them that a clip leaves: one interval per sample
//! row and, for other than convex clips, a mask.
//!
//! The points of a row are shifted by an odd step, which visits every position when the rows of a pixel are a
//! power of two. With 4 x 4 samples they are symmetric instead, so that repeated transparent layers stay aligned
//! with the four texels per pixel used for their blended colours.

use super::*;

/// The sample points of a rectangle of pixels.
///
/// - `cols`: Samples in a row, and rows.
#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub(super) x0: f64,
    pub(super) y0: f64,
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) q: Quality,
}

impl Grid {
    pub(super) fn new(x0: usize, y0: usize, w: usize, h: usize, q: Quality) -> Self {
        Self {
            x0: x0 as f64,
            y0: y0 as f64,
            cols: w * q.across,
            rows: h * q.down,
            q,
        }
    }

    fn shift(&self, row: usize) -> f64 {
        if self.q.down == 4 && self.q.across == 4 {
            return 0.5;
        }
        let step = [1, 1, 1, 3, 3, 3, 3, 3][self.q.down.ilog2().min(7) as usize];
        ((row * step % self.q.down) as f64 + 0.5) / self.q.down as f64
    }

    pub(super) fn y(&self, row: usize) -> f64 {
        self.y0 + (row as f64 + 0.5) / self.q.down as f64
    }

    pub(super) fn x(&self, row: usize, col: usize) -> f64 {
        self.x0 + (col as f64 + self.shift(row)) / self.q.across as f64
    }

    /// The first sample of a row at or right of `x`.
    pub(super) fn first(&self, row: usize, x: f64) -> usize {
        ((x - self.x0) * self.q.across as f64 - self.shift(row))
            .ceil()
            .clamp(0.0, self.cols as f64) as usize
    }

    pub(super) fn row_at(&self, y: f64) -> usize {
        ((y - self.y0) * self.q.down as f64 - 0.5)
            .ceil()
            .clamp(0.0, self.rows as f64) as usize
    }

    pub(super) fn centre(&self) -> (f64, f64) {
        (
            self.x0 + (self.cols / self.q.across) as f64 / 2.0,
            self.y0 + (self.rows / self.q.down) as f64 / 2.0,
        )
    }

    pub(super) fn rect(&self) -> Rect {
        Rect::new(
            self.x0,
            self.y0,
            self.x0 + (self.cols / self.q.across) as f64,
            self.y0 + (self.rows / self.q.down) as f64,
        )
    }
}

/// Where drawing may happen: one interval per sample row and, for other than convex clips, a mask.
#[derive(Clone)]
pub(super) struct Clip {
    pub(super) top: usize,
    pub(super) spans: Vec<(u32, u32)>,
    pub(super) mask: Option<Arc<Vec<bool>>>,
}

impl Clip {
    pub(super) fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| s.0 >= s.1)
    }
}

/// The least box around some points: left, top, right, bottom.
pub(super) struct Bounds(pub(super) [f64; 4]);

impl Bounds {
    pub(super) const NONE: Self = Self([
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ]);

    pub(super) fn add(&mut self, (x, y): (f64, f64)) {
        let Self([x0, y0, x1, y1]) = self;
        (*x0, *y0, *x1, *y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }

    pub(super) fn apart(&self, other: &Self, margin: f64) -> bool {
        let (Self([ax, ay, bx, by]), Self([cx, cy, dx, dy])) = (self, other);
        *ax > dx + margin || *ay > dy + margin || *bx < cx - margin || *by < cy - margin
    }
}

/// Splits a run where the mask is off.
pub(super) fn masked(
    mask: Option<&Vec<bool>>,
    cols: usize,
    row: usize,
    a: usize,
    b: usize,
    f: &mut impl FnMut(usize, usize, usize),
) {
    let Some(mask) = mask else {
        return f(row, a, b);
    };
    let line = &mask[row * cols..][..cols];
    let mut at = a;
    while at < b {
        if line[at] {
            let end = (at..b).find(|&i| !line[i]).unwrap_or(b);
            f(row, at, end);
            at = end;
        } else {
            at += 1;
        }
    }
}
