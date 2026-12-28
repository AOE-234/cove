//! Which pixels a triangle covers, and the cells that lattices and patches are cut into.
//!
//! A coordinate is known by the pixel centres it lies between, an odd number, or by the one it is on, an even
//! one. Where a patch folds over itself the larger v is on top, then the larger u. Inner control points that make
//! a tensor patch equal to a Coons patch are those of ISO 32000 §8.7.4.5.8.

use super::*;

/// Most cells along one side of a patch.
pub(super) const MAX_CELLS: usize = 256;

type Gaps = (i32, i32);

#[inline(always)]
pub(super) fn gaps(p: Point) -> Gaps {
    let gap = |v: f64| {
        let v = v.clamp(-1e9, 1e9) - 0.5;
        let below = v.floor();
        2 * below as i32 + i32::from(v != below)
    };
    (gap(p.0), gap(p.1))
}

#[inline(always)]
fn between(least: i32, greatest: i32, end: i32) -> (i32, i32) {
    (((least + 1) >> 1).max(0), ((greatest >> 1) + 1).min(end))
}

/// The pixels whose centre lies in the triangle, edges included, among those that are `open`. The gaps are those of
/// its corners.
#[inline(always)]
pub(super) fn cover(
    t: &[Point; 3],
    gaps: [Gaps; 3],
    w: usize,
    h: usize,
    open: impl Fn(usize) -> bool,
    mut f: impl FnMut(usize),
) {
    let span = |v: [i32; 3], end: usize| {
        between(
            v[0].min(v[1]).min(v[2]),
            v[0].max(v[1]).max(v[2]),
            end as i32,
        )
    };
    let (x0, x1) = span(gaps.map(|g| g.0), w);
    let (y0, y1) = span(gaps.map(|g| g.1), h);
    for y in y0..y1 {
        for x in x0..x1 {
            let (x, y) = (x as usize, y as usize);
            if open(y * w + x) && holds(t, x as f64 + 0.5, y as f64 + 0.5) {
                f(y * w + x);
            }
        }
    }
}

/// On which side of each edge a point lies, and how far, as twice the area that it makes with it.
#[inline]
pub(super) fn sides(t: &[Point; 3], x: f64, y: f64) -> [f64; 3] {
    let side = |a: &Point, b: &Point| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
    [side(&t[1], &t[2]), side(&t[2], &t[0]), side(&t[0], &t[1])]
}

/// Whether a point is in the triangle, which may turn either way.
#[inline]
pub(super) fn holds(t: &[Point; 3], x: f64, y: f64) -> bool {
    let e = sides(t, x, y);
    (e.iter().all(|v| *v >= 0.0) || e.iter().all(|v| *v <= 0.0)) && e[0] + e[1] + e[2] != 0.0
}

/// The two triangles of a lattice cell, by the numbers of their corners.
pub(super) fn cell(first: usize, per_row: usize, half: usize) -> [usize; 3] {
    let (a, b, c, d) = (first, first + 1, first + per_row, first + per_row + 1);
    if half == 0 { [a, b, c] } else { [b, c, d] }
}

/// Some rows of a lattice.
#[derive(Default)]
pub(super) struct Lattice {
    pub(super) at: Vec<Point>,
    pub(super) across: Vec<i32>,
    pub(super) down: Vec<i32>,
    pub(super) boxes: Vec<[i32; 4]>,
}

impl Lattice {
    pub(super) fn read(&mut self, r: &Reader, vertices: Range<usize>) {
        self.at.clear();
        self.at.extend(vertices.map(|i| r.place(i, 0)));
        self.across.clear();
        self.across.extend(self.at.iter().map(|p| gaps(*p).0));
        self.down.clear();
        self.down.extend(self.at.iter().map(|p| gaps(*p).1));
    }

    /// The pixels whose centres the cells of the row of vertices from `first` may cover: from and to columns, from
    /// and to rows.
    pub(super) fn boxes(&mut self, first: usize, per_row: usize, w: usize, h: usize) {
        let corners = |of: &[i32], i: usize| {
            let (a, b, c, d) = (
                of[first + i],
                of[first + i + 1],
                of[first + per_row + i],
                of[first + per_row + i + 1],
            );
            (a.min(b).min(c.min(d)), a.max(b).max(c.max(d)))
        };
        self.boxes.clear();
        self.boxes.extend((0..per_row - 1).map(|i| {
            let (x, y) = (corners(&self.across, i), corners(&self.down, i));
            let (x, y) = (between(x.0, x.1, w as i32), between(y.0, y.1, h as i32));
            [x.0, x.1, y.0, y.1]
        }));
    }
}

pub(super) struct Patch {
    pub(super) p: [[(f64, f64); 4]; 4],
    pub(super) c: [[f32; MAX_COMPONENTS]; 4],
    pub(super) cells: usize,
    pub(super) first: u32,
}

impl Patch {
    fn weights(i: usize, n: usize) -> [f64; 4] {
        let t = i as f64 / n as f64;
        let u = 1.0 - t;
        [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
    }

    pub(super) fn vertex(&self, iu: usize, iv: usize) -> Vertex {
        let (bu, bv) = (Self::weights(iu, self.cells), Self::weights(iv, self.cells));
        let (mut x, mut y) = (0.0, 0.0);
        for (row, bu) in self.p.iter().zip(bu) {
            for (p, bv) in row.iter().zip(bv) {
                x += p.0 * bu * bv;
                y += p.1 * bu * bv;
            }
        }
        let (u, v) = (iu as f32 / self.cells as f32, iv as f32 / self.cells as f32);
        let c = std::array::from_fn(|k| {
            (1.0 - u) * ((1.0 - v) * self.c[0][k] + v * self.c[1][k])
                + u * (v * self.c[2][k] + (1.0 - v) * self.c[3][k])
        });
        Vertex { at: (x, y), c }
    }

    /// Triangle `i` of this patch. Where a patch folds over itself the larger v is on top, then the larger u.
    pub(super) fn triangle(&self, i: usize) -> [Vertex; 3] {
        let n = self.cells + 1;
        cell(i / 2 / self.cells * n + i / 2 % self.cells, n, i % 2)
            .map(|k| self.vertex(k % n, k / n))
    }
}

/// The inner control points that make a tensor patch equal to a Coons patch (ISO 32000 §8.7.4.5.8).
pub(super) fn coons_inner(p: &mut [[(f64, f64); 4]; 4]) {
    let q = *p;
    for (i, j) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        let (ci, cj) = (if i == 1 { 0 } else { 3 }, if j == 1 { 0 } else { 3 });
        let (oi, oj) = (3 - ci, 3 - cj);
        let mix = |f: fn((f64, f64)) -> f64| {
            (-4.0 * f(q[ci][cj]) + 6.0 * (f(q[ci][j]) + f(q[i][cj]))
                - 2.0 * (f(q[ci][oj]) + f(q[oi][cj]))
                + 3.0 * (f(q[oi][j]) + f(q[i][oj]))
                - f(q[oi][oj]))
                / 9.0
        };
        p[i][j] = (mix(|p| p.0), mix(|p| p.1));
    }
}
