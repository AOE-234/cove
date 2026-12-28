//! Shadings that change slowly: exact in the corners of squares of samples, and in between where the middle shows
//! that nothing happens there. The corners lie between samples, so that a square holds those that belong to it.

use super::*;

/// Colors of a shading as RGB, and which points it paints.
pub(super) fn colors(
    shading: &Shading,
    points: &[(f64, f64)],
) -> Option<(Vec<[f32; 3]>, Vec<bool>)> {
    let n = shading.function.outputs();
    let (mut out, mut inside) = (vec![Vec::new(); n], Vec::new());
    shading.colours(points, &mut out, &mut inside)?;
    let rgb = |i: usize| {
        let v = |k: usize| out[k][i].clamp(0.0, 1.0) as f32;
        match n {
            1 => Some([v(0); 3]),
            3 => Some([v(0), v(1), v(2)]),
            4 => Some([0, 1, 2].map(|k| (1.0 - v(k)) * (1.0 - v(3)))),
            _ => None,
        }
    };
    Some(((0..points.len()).map(rgb).collect::<Option<_>>()?, inside))
}

/// Samples across and down the squares of [`Coarse`].
pub(super) const CELL: usize = 8;

/// A shading that changes slowly: exact in the corners of squares of samples, and in between where the middle shows that
/// nothing happens there.
pub(super) struct Coarse {
    pub(super) top: usize,
    pub(super) across: usize,
    pub(super) corners: Vec<[f32; 3]>,
    smooth: Vec<bool>,
}

impl Coarse {
    pub(super) fn new(shading: &Shading, back: &Matrix, grid: &Grid, clip: &Clip) -> Option<Self> {
        if !shading.is_plain() || clip.spans.len() * grid.cols < 16 * CELL * CELL {
            return None;
        }
        let top = clip.top / CELL;
        let (across, down) = (
            grid.cols.div_ceil(CELL),
            (clip.top + clip.spans.len()).div_ceil(CELL) - top,
        );
        let place = |i: f64, j: f64| {
            let (x, y) = (
                i * CELL as f64 / grid.q.across as f64,
                (top as f64 + j) * CELL as f64 / grid.q.down as f64,
            );
            back.apply(grid.x0 + x, grid.y0 + y)
        };
        let mut points = Vec::with_capacity((across + 1) * (down + 1) + across * down);
        (0..=down).for_each(|j| points.extend((0..=across).map(|i| place(i as f64, j as f64))));
        let middles = points.len();
        (0..down).for_each(|j| {
            points.extend((0..across).map(|i| place(i as f64 + 0.5, j as f64 + 0.5)))
        });
        let (mut corners, inside) = colors(shading, &points)?;
        let smooth = (0..across * down)
            .map(|c| {
                let i = c / across * (across + 1) + c % across;
                let four = [i, i + 1, i + across + 1, i + across + 2];
                inside[middles + c]
                    && four.iter().all(|&i| inside[i])
                    && (0..3).all(|k| {
                        (four.iter().map(|&i| corners[i][k]).sum::<f32>() / 4.0
                            - corners[middles + c][k])
                            .abs()
                            < 1.0 / 1024.0
                    })
            })
            .collect();
        corners.truncate(middles);
        Some(Self {
            top,
            across,
            corners,
            smooth,
        })
    }

    /// Calls `f` for some samples of one square. Does nothing if it is not smooth.
    #[inline]
    pub(super) fn row(
        &self,
        row: usize,
        from: usize,
        to: usize,
        mut f: impl FnMut(usize, [f32; 3]),
    ) -> bool {
        let (i, j) = (from / CELL, row / CELL - self.top);
        if !self.smooth[j * self.across + i] {
            return false;
        }
        let at = j * (self.across + 1) + i;
        let four =
            [at, at + 1, at + self.across + 1, at + self.across + 2].map(|i| self.corners[i]);
        let v = ((row % CELL) as f32 + 0.5) / CELL as f32;
        let ends: [[f32; 3]; 2] =
            [0, 1].map(|i| std::array::from_fn(|k| four[i][k] + (four[i + 2][k] - four[i][k]) * v));
        for col in from..to {
            let u = ((col % CELL) as f32 + 0.5) / CELL as f32;
            f(
                col,
                std::array::from_fn(|k| ends[0][k] + (ends[1][k] - ends[0][k]) * u),
            );
        }
        true
    }
}
