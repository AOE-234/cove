//! Mesh shadings, types 4 to 7 (ISO 32000 §8.7.4.5.5-8).
//!
//! Later triangles cover earlier ones. Instead of painting in order, every triangle leaves its number in the pixels
//! it covers if it is the largest there, which any number of threads can do at once; then each pixel is shaded a
//! single time, from the triangle that won it. The vertex stream is decoded piece by piece and never kept.

use crate::geom::Matrix;
use crate::par;
use crate::shading::{Function, Painted};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

pub enum Kind {
    /// Type 4: triangles that share edges by their flags.
    Free { bits_flag: u32 },
    /// Type 5: a lattice with this many vertices a row.
    Lattice { per_row: usize },
    /// Type 6 (Coons) or 7 (tensor-product) patches.
    Patches { bits_flag: u32, tensor: bool },
}

pub struct Mesh<'a> {
    pub kind: Kind,
    pub data: &'a [u8],
    pub bits_coordinate: u32,
    pub bits_component: u32,
    /// `[xmin xmax ymin ymax c1min c1max ...]`
    pub decode: Vec<f64>,
    /// With a function, vertices carry its argument instead of a colour.
    pub function: Option<Function>,
}

/// A lattice as it is in the file, with every vertex at a whole byte, for the graphics processor.
pub struct WholeBytes<'a> {
    pub data: &'a [u8],
    pub rows: usize,
    pub per_row: usize,
    pub stride: usize,
    pub coordinate_bytes: usize,
    /// Pixel `x` is `x[0] * first + x[1] * second + x[2]` of the two coordinates; `y` likewise.
    pub x: [f64; 3],
    pub y: [f64; 3],
}

/// The furthest that a vertex of `WholeBytes` lies from the first pixel.
const FURTHEST: f64 = 16384.0;
/// Fewer vertices are not worth asking the graphics processor.
const MANY: usize = 1 << 17;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    at: Point,
    c: [f32; MAX_COMPONENTS],
}

type Point = (f64, f64);

const MAX_COMPONENTS: usize = 4;
/// Vertices a thread decodes at once.
const PIECE: usize = 1 << 14;
/// Most cells along one side of a patch.
const MAX_CELLS: usize = 256;

/// Reads fields of up to 32 bits, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next 64 bits less those before `at` in its byte, and zeros after the end.
    #[inline(always)]
    fn window(&self) -> u64 {
        let byte = self.at / 8;
        let window = match self.data.get(byte..byte + 8) {
            Some(all) => all.try_into().unwrap(),
            None => std::array::from_fn(|i| self.data.get(byte + i).copied().unwrap_or(0)),
        };
        u64::from_be_bytes(window) << (self.at % 8)
    }

    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        let v = self.window() >> (64 - n);
        self.at += n as usize;
        v as u32
    }
}

struct Reader<'a> {
    mesh: &'a Mesh<'a>,
    components: usize,
    ctm: Matrix,
    scale: [f64; 2],
}

impl Reader<'_> {
    #[inline(always)]
    fn point(&self, bits: &mut Bits) -> Point {
        let d: &[f64; 4] = self.mesh.decode[..4].try_into().unwrap();
        let n = self.mesh.bits_coordinate;
        let (x, y) = if bits.at.is_multiple_of(8) {
            // Two of up to 32 bits at once.
            let both = bits.window();
            bits.at += 2 * n as usize;
            ((both >> (64 - n)) as u32, (both << n >> (64 - n)) as u32)
        } else {
            (bits.take(n), bits.take(n))
        };
        self.ctm.apply(d[0] + f64::from(x) * (d[1] - d[0]) * self.scale[0], d[2] + f64::from(y) * (d[3] - d[2]) * self.scale[0])
    }

    fn colour(&self, bits: &mut Bits) -> [f32; MAX_COMPONENTS] {
        let mut c = [0.0; MAX_COMPONENTS];
        for (c, d) in c.iter_mut().zip(self.mesh.decode[4..].as_chunks::<2>().0) {
            *c = (d[0] + f64::from(bits.take(self.mesh.bits_component)) * (d[1] - d[0]) * self.scale[1]) as f32;
        }
        c
    }

    fn vertex_bits(&self) -> usize {
        2 * self.mesh.bits_coordinate as usize + self.components * self.mesh.bits_component as usize
    }

    /// Vertex `i` of a stream whose vertices have `flag` bits in front and fill whole bytes.
    fn bits(&self, i: usize, flag: u32) -> Bits<'_> {
        let stride = (self.vertex_bits() + flag as usize).next_multiple_of(8);
        Bits { data: self.mesh.data, at: i * stride + flag as usize }
    }

    fn vertex(&self, i: usize, flag: u32) -> Vertex {
        let mut bits = self.bits(i, flag);
        Vertex { at: self.point(&mut bits), c: self.colour(&mut bits) }
    }

    /// The lattice for the graphics processor, if it is large and simple enough.
    fn whole_bytes(&self, rows: usize, per_row: usize) -> Option<WholeBytes<'_>> {
        let (d, m) = (&self.mesh.decode, &self.ctm);
        let corners = [(d[0], d[2]), (d[0], d[3]), (d[1], d[2]), (d[1], d[3])].map(|(x, y)| m.apply(x, y));
        let near = corners.iter().all(|p| p.0.abs().max(p.1.abs()) <= FURTHEST);
        (near && rows * per_row >= MANY && self.mesh.bits_coordinate.is_multiple_of(8)).then(|| {
            let first = m.apply(d[0], d[2]);
            let (across, down) = ((d[1] - d[0]) * self.scale[0], (d[3] - d[2]) * self.scale[0]);
            WholeBytes {
                data: self.mesh.data,
                rows,
                per_row,
                stride: self.vertex_bits().div_ceil(8),
                coordinate_bytes: self.mesh.bits_coordinate as usize / 8,
                x: [m.a * across, m.c * down, first.0],
                y: [m.b * across, m.d * down, first.1],
            }
        })
    }

    /// Where vertex `i` is.
    fn place(&self, i: usize, flag: u32) -> Point {
        self.point(&mut self.bits(i, flag))
    }
}

/// Which columns (or rows) of pixel centres a coordinate lies between, an odd number, or is on, an even one.
type Gaps = (i32, i32);

#[inline(always)]
fn gaps(p: Point) -> Gaps {
    let gap = |v: f64| {
        let v = v.clamp(-1e9, 1e9) - 0.5;
        let below = v.floor();
        2 * below as i32 + i32::from(v != below)
    };
    (gap(p.0), gap(p.1))
}

/// The columns (or rows) of pixels, of `end`, whose centres lie between the least and the greatest gap, or on them.
#[inline(always)]
fn between(least: i32, greatest: i32, end: i32) -> (i32, i32) {
    (((least + 1) >> 1).max(0), ((greatest >> 1) + 1).min(end))
}

/// The pixels whose centre lies in the triangle, edges included, among those that are `open`. The gaps are those of
/// its corners.
#[inline(always)]
fn cover(t: &[Point; 3], gaps: [Gaps; 3], w: usize, h: usize, open: impl Fn(usize) -> bool, mut f: impl FnMut(usize)) {
    let span = |v: [i32; 3], end: usize| between(v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]), end as i32);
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
fn sides(t: &[Point; 3], x: f64, y: f64) -> [f64; 3] {
    let side = |a: &Point, b: &Point| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
    [side(&t[1], &t[2]), side(&t[2], &t[0]), side(&t[0], &t[1])]
}

/// Whether a point is in the triangle, which may turn either way.
#[inline]
fn holds(t: &[Point; 3], x: f64, y: f64) -> bool {
    let e = sides(t, x, y);
    (e.iter().all(|v| *v >= 0.0) || e.iter().all(|v| *v <= 0.0)) && e[0] + e[1] + e[2] != 0.0
}

/// The two triangles of a lattice cell, by the numbers of their corners.
fn cell(first: usize, per_row: usize, half: usize) -> [usize; 3] {
    let (a, b, c, d) = (first, first + 1, first + per_row, first + per_row + 1);
    if half == 0 { [a, b, c] } else { [b, c, d] }
}

/// Some rows of a lattice.
#[derive(Default)]
struct Lattice {
    at: Vec<Point>,
    across: Vec<i32>,
    down: Vec<i32>,
    boxes: Vec<[i32; 4]>,
}

impl Lattice {
    fn read(&mut self, r: &Reader, vertices: Range<usize>) {
        self.at.clear();
        self.at.extend(vertices.map(|i| r.place(i, 0)));
        self.across.clear();
        self.across.extend(self.at.iter().map(|p| gaps(*p).0));
        self.down.clear();
        self.down.extend(self.at.iter().map(|p| gaps(*p).1));
    }

    /// The pixels whose centres the cells of the row of vertices from `first` may cover: from and to columns, from
    /// and to rows.
    fn boxes(&mut self, first: usize, per_row: usize, w: usize, h: usize) {
        let corners = |of: &[i32], i: usize| {
            let (a, b, c, d) = (of[first + i], of[first + i + 1], of[first + per_row + i], of[first + per_row + i + 1]);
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

struct Patch {
    p: [[(f64, f64); 4]; 4],
    c: [[f32; MAX_COMPONENTS]; 4],
    cells: usize,
    first: u32,
}

impl Patch {
    /// Bernstein weights at `i / n`.
    fn weights(i: usize, n: usize) -> [f64; 4] {
        let t = i as f64 / n as f64;
        let u = 1.0 - t;
        [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
    }

    fn vertex(&self, iu: usize, iv: usize) -> Vertex {
        let (bu, bv) = (Self::weights(iu, self.cells), Self::weights(iv, self.cells));
        let (mut x, mut y) = (0.0, 0.0);
        for (row, bu) in self.p.iter().zip(bu) {
            for (p, bv) in row.iter().zip(bv) {
                x += p.0 * bu * bv;
                y += p.1 * bu * bv;
            }
        }
        let (u, v) = (iu as f32 / self.cells as f32, iv as f32 / self.cells as f32);
        let c = std::array::from_fn(|k| (1.0 - u) * ((1.0 - v) * self.c[0][k] + v * self.c[1][k]) + u * (v * self.c[2][k] + (1.0 - v) * self.c[3][k]));
        Vertex { at: (x, y), c }
    }

    /// Triangle `i` of this patch. Where a patch folds over itself the larger v is on top, then the larger u.
    fn triangle(&self, i: usize) -> [Vertex; 3] {
        let n = self.cells + 1;
        cell(i / 2 / self.cells * n + i / 2 % self.cells, n, i % 2).map(|k| self.vertex(k % n, k / n))
    }
}

impl Mesh<'_> {
    fn components(&self) -> usize {
        self.decode.len() / 2 - 2
    }

    fn is_valid(&self) -> bool {
        let flags = match self.kind {
            Kind::Free { bits_flag } | Kind::Patches { bits_flag, .. } => matches!(bits_flag, 2 | 4 | 8),
            Kind::Lattice { per_row } => per_row >= 2,
        };
        flags
            && matches!(self.bits_coordinate, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)
            && matches!(self.bits_component, 1 | 2 | 4 | 8 | 12 | 16)
            && self.decode.len().is_multiple_of(2)
            && (6..=4 + 2 * MAX_COMPONENTS).contains(&self.decode.len())
            && self.decode.iter().all(|v| v.is_finite())
            && self.function.as_ref().is_none_or(|f| f.is_valid() && f.inputs() == 1 && self.decode.len() == 6)
    }

    /// Paints the mesh on `w x h` pixels; `ctm` maps its space to them. `None` for parameters outside the
    /// specification or more than four components. `last` may answer, for a large lattice, which triangle is the
    /// last one over each pixel: 1 more than its number, or 0.
    pub fn paint(&self, ctm: &Matrix, w: usize, h: usize, last: impl Fn(&WholeBytes) -> Option<Vec<u32>>) -> Option<Painted> {
        if self.decode.len() < 6 || !self.is_valid() || !ctm.is_finite() {
            return None;
        }
        u32::try_from(self.data.len() + 1).ok()?;
        let full = |bits: u32| 1.0 / (2f64.powi(bits as i32) - 1.0);
        let r = Reader { mesh: self, components: self.components(), ctm: *ctm, scale: [full(self.bits_coordinate), full(self.bits_component)] };
        // The number, plus one, of the last triangle over each pixel.
        let top: Vec<AtomicU32> = (0..w * h).map(|_| AtomicU32::new(0)).collect();
        let claim = |t: &[Point; 3], number: u32| {
            // Where a mesh is dense or folded, most of it lies under what has been seen already.
            let open = |px: usize| top[px].load(Ordering::Relaxed) <= number;
            cover(t, t.map(gaps), w, h, open, |px| {
                top[px].fetch_max(number + 1, Ordering::Relaxed);
            });
        };
        let done = |top: Vec<AtomicU32>| top.into_iter().map(AtomicU32::into_inner).collect::<Vec<u32>>();
        match self.kind {
            Kind::Lattice { per_row } => {
                let vertices = self.data.len() / r.vertex_bits().div_ceil(8);
                let cells = (vertices / per_row).saturating_sub(1);
                u32::try_from(2 * vertices + 2).ok()?;
                let triangle = |n: u32| cell(n as usize / 2, per_row, n as usize % 2).map(|k| r.vertex(k, 0));
                if let Some(top) = r.whole_bytes(cells + 1, per_row).and_then(|lattice| last(&lattice)) {
                    return self.shade(&top, w, triangle);
                }
                let strip = (PIECE / per_row).max(1);
                let strips = cells.div_ceil(strip);
                // Neighbouring strips are in one place of the picture, which threads had better not share.
                let together = strips.div_ceil(4 * par::threads()).max(1);
                let strip_at = |l: &mut Lattice, s: usize| {
                    let from = s * strip;
                    let rows = strip.min(cells - from);
                    l.read(&r, from * per_row..(from + rows + 1) * per_row);
                    for row in (0..rows).rev() {
                        let first = row * per_row;
                        l.boxes(first, per_row, w, h);
                        for (i, &[x0, x1, y0, y1]) in l.boxes.iter().enumerate().rev() {
                            // Both triangles of a cell at once: most cells are hidden already, or between centres.
                            let number = 2 * (from * per_row + first + i) as u32;
                            let open = |y: i32| {
                                let row = y as usize * w;
                                top[row + x0 as usize..row + x1 as usize].iter().any(|t| t.load(Ordering::Relaxed) <= number + 1)
                            };
                            if x0 < x1 && (y0..y1).any(open) {
                                for half in 0..2 {
                                    claim(&cell(first + i, per_row, half).map(|k| l.at[k]), number + half as u32);
                                }
                            }
                        }
                    }
                };
                // Last strips first: what they cover settles most pixels early.
                par::each(strips.div_ceil(together), Lattice::default, |l, group| {
                    let end = strips - group * together;
                    (end.saturating_sub(together)..end).rev().for_each(|s| strip_at(l, s));
                });
                self.shade(&done(top), w, triangle)
            }
            Kind::Free { bits_flag } => {
                let triangles = self.free(&r, bits_flag);
                let pieces = triangles.len().div_ceil(PIECE);
                par::each(pieces, || (), |(), p| {
                    let from = (pieces - 1 - p) * PIECE;
                    (from..triangles.len().min(from + PIECE)).rev().for_each(|i| {
                        claim(&triangles[i].map(|k| r.place(k as usize, bits_flag)), i as u32);
                    });
                });
                self.shade(&done(top), w, |n| triangles[n as usize].map(|k| r.vertex(k as usize, bits_flag)))
            }
            Kind::Patches { bits_flag, tensor } => {
                let patches = self.patches(&r, bits_flag, tensor)?;
                par::each(patches.len(), Vec::new, |v: &mut Vec<Point>, i| {
                    let p = &patches[patches.len() - 1 - i];
                    let n = p.cells + 1;
                    v.clear();
                    v.extend((0..n * n).map(|k| p.vertex(k % n, k / n).at));
                    for i in (0..2 * p.cells * p.cells).rev() {
                        claim(&cell(i / 2 / p.cells * n + i / 2 % p.cells, n, i % 2).map(|k| v[k]), p.first + i as u32);
                    }
                });
                self.shade(&done(top), w, |n| {
                    let p = &patches[patches.partition_point(|p| p.first <= n) - 1];
                    p.triangle((n - p.first) as usize)
                })
            }
        }
    }

    /// Colours each pixel from the triangle on top of it.
    fn shade(&self, top: &[u32], w: usize, triangle: impl Fn(u32) -> [Vertex; 3] + Sync) -> Option<Painted> {
        let (n, h) = (self.components(), top.len() / w.max(1));
        let outputs = self.function.as_ref().map_or(n, Function::outputs);
        let rows = par::map(h, |y| {
            let mut inside = vec![false; w];
            let mut own = vec![vec![0.0f64; w]; n];
            for x in 0..w {
                let Some(number) = top[y * w + x].checked_sub(1) else { continue };
                let t = triangle(number);
                // Barely outside will do: who found the triangle may have rounded its corners.
                let e = sides(&t.map(|v| v.at), x as f64 + 0.5, y as f64 + 0.5);
                let sum = e[0] + e[1] + e[2];
                if sum == 0.0 {
                    continue;
                }
                let k = e.map(|v| v / sum);
                inside[x] = true;
                for (c, own) in own.iter_mut().enumerate() {
                    own[x] = (0..3).map(|i| k[i] * f64::from(t[i].c[c])).sum();
                }
            }
            if let Some(f) = &self.function {
                let mut out = vec![vec![0.0; w]; outputs];
                f.run(&[&own[0]], &mut out)?;
                own = out;
            }
            Some(((0..w).flat_map(|x| own.iter().map(move |c| c[x] as f32)).collect::<Vec<f32>>(), inside))
        });
        let mut painted = Painted { width: w, height: h, outputs, values: Vec::with_capacity(top.len() * outputs), inside: Vec::with_capacity(top.len()) };
        for row in rows {
            let (values, inside) = row?;
            painted.values.extend(values);
            painted.inside.extend(inside);
        }
        Some(painted)
    }

    /// The corners of each type 4 triangle, as vertex numbers.
    fn free(&self, r: &Reader, bits_flag: u32) -> Vec<[u32; 3]> {
        let stride = (r.vertex_bits() + bits_flag as usize).div_ceil(8);
        let count = self.data.len() / stride;
        let mut out: Vec<[u32; 3]> = Vec::new();
        let mut i = 0;
        while i < count {
            let flag = Bits { data: self.data, at: i * stride * 8 }.take(bits_flag) & 3;
            let v = i as u32;
            match (flag, out.last()) {
                (1, Some(&[_, b, c])) => out.push([b, c, v]),
                (2, Some(&[a, _, c])) => out.push([a, c, v]),
                _ if i + 2 < count => {
                    out.push([v, v + 1, v + 2]);
                    i += 2;
                }
                _ => break,
            }
            i += 1;
        }
        out
    }

    fn patches(&self, r: &Reader, bits_flag: u32, tensor: bool) -> Option<Vec<Patch>> {
        // Stream order of the control points: around the edge, then the four inner ones of a tensor patch.
        const ORDER: [(usize, usize); 16] =
            [(0, 0), (0, 1), (0, 2), (0, 3), (1, 3), (2, 3), (3, 3), (3, 2), (3, 1), (3, 0), (2, 0), (1, 0), (1, 1), (1, 2), (2, 2), (2, 1)];
        let total = if tensor { 16 } else { 12 };
        let mut out: Vec<Patch> = Vec::new();
        let mut bits = Bits { data: self.data, at: 0 };
        let mut first = 0;
        loop {
            // Anything shorter than the smallest patch is padding.
            let rest = 8 * self.data.len() - bits.at.min(8 * self.data.len());
            if rest < bits_flag as usize + 8 {
                break;
            }
            let flag = bits.take(bits_flag) & 3;
            let (kept, kept_colours) = if flag == 0 { (0, 0) } else { (4, 2) };
            let need = (total - kept) * 2 * self.bits_coordinate as usize + (4 - kept_colours) * r.components * self.bits_component as usize;
            if rest < bits_flag as usize + need {
                break;
            }
            let mut p = [[(0.0, 0.0); 4]; 4];
            let mut c = [[0.0; MAX_COMPONENTS]; 4];
            if flag != 0 {
                let before = out.last()?;
                let from = flag as usize;
                for k in 0..4 {
                    let (i, j) = ORDER[(3 * from + k) % 12];
                    p[ORDER[k].0][ORDER[k].1] = before.p[i][j];
                }
                c[0] = before.c[from];
                c[1] = before.c[(from + 1) % 4];
            }
            for &(i, j) in &ORDER[kept..total] {
                p[i][j] = r.point(&mut bits);
            }
            for c in &mut c[kept_colours..] {
                *c = r.colour(&mut bits);
            }
            bits.at = bits.at.next_multiple_of(8);
            if !tensor {
                coons_inner(&mut p);
            }
            // Cells of about a pixel and a half: the longest control polygon bounds every curve of the patch.
            let length = |q: [(f64, f64); 4]| q.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f64>();
            let longest = (0..4).map(|i| length(p[i]).max(length([p[0][i], p[1][i], p[2][i], p[3][i]]))).fold(0.0, f64::max);
            let cells = (longest / 1.5).ceil().clamp(1.0, MAX_CELLS as f64) as usize;
            out.push(Patch { p, c, cells, first });
            first = u32::try_from(u64::from(first) + 2 * (cells * cells) as u64).ok()?;
        }
        Some(out)
    }
}

/// The inner control points that make a tensor patch equal to a Coons patch (ISO 32000 §8.7.4.5.8).
fn coons_inner(p: &mut [[(f64, f64); 4]; 4]) {
    let q = *p;
    for (i, j) in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        // The nearest corner, the opposite one, and the edge points in between.
        let (ci, cj) = (if i == 1 { 0 } else { 3 }, if j == 1 { 0 } else { 3 });
        let (oi, oj) = (3 - ci, 3 - cj);
        let mix = |f: fn((f64, f64)) -> f64| {
            (-4.0 * f(q[ci][cj]) + 6.0 * (f(q[ci][j]) + f(q[i][cj])) - 2.0 * (f(q[ci][oj]) + f(q[oi][cj]))
                + 3.0 * (f(q[oi][j]) + f(q[i][oj])) - f(q[oi][oj])) / 9.0
        };
        p[i][j] = (mix(|p| p.0), mix(|p| p.1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_rng::Rng;

    /// Every triangle in order over every pixel.
    fn painter(triangles: &[[Vertex; 3]], w: usize, h: usize, n: usize) -> (Vec<f32>, Vec<bool>) {
        let (mut values, mut inside) = (vec![0f32; w * h * n], vec![false; w * h]);
        for t in triangles {
            for px in 0..w * h {
                let (at, x, y) = (t.map(|v| v.at), (px % w) as f64 + 0.5, (px / w) as f64 + 0.5);
                if holds(&at, x, y) {
                    let e = sides(&at, x, y);
                    let k = e.map(|v| v / (e[0] + e[1] + e[2]));
                    inside[px] = true;
                    for c in 0..n {
                        values[px * n + c] = (0..3).map(|i| k[i] * f64::from(t[i].c[c])).sum::<f64>() as f32;
                    }
                }
            }
        }
        (values, inside)
    }

    fn bytes(rng: &mut Rng, n: usize) -> Vec<u8> {
        (0..n).map(|_| rng.next() as u8).collect()
    }

    #[test]
    fn lattices_match_painting_in_order() {
        let mut rng = Rng::new(4);
        for (bits_coordinate, bits_component, n) in [(16, 8, 3), (12, 4, 1), (32, 16, 4), (8, 8, 3)] {
            let decode = [vec![-5.0, 45.0, -5.0, 40.0], [0.0, 1.0].repeat(n)].concat();
            let stride = (2 * bits_coordinate as usize + n * bits_component as usize).div_ceil(8);
            let data = bytes(&mut rng, stride * 7 * 23 + 3);
            let m = Mesh { kind: Kind::Lattice { per_row: 7 }, data: &data, bits_coordinate, bits_component, decode, function: None };
            let ctm = Matrix::new(0.9, 0.1, -0.1, 1.0, 1.0, 0.0);
            let got = m.paint(&ctm, 40, 30, |_| None).unwrap();
            let r = Reader { mesh: &m, components: n, ctm, scale: [1.0 / (2f64.powi(bits_coordinate as i32) - 1.0), 1.0 / (2f64.powi(bits_component as i32) - 1.0)] };
            let mut all = Vec::new();
            for row in 0..22 {
                for i in 0..6 {
                    all.extend([0, 1].map(|half| cell(row * 7 + i, 7, half).map(|k| r.vertex(k, 0))));
                }
            }
            assert_eq!((got.values, got.inside), painter(&all, 40, 30, n));
        }
    }

    #[test]
    fn free_triangles_share_edges_by_flag() {
        let mut rng = Rng::new(6);
        let mut data = Vec::new();
        let mut want: Vec<[u32; 3]> = Vec::new();
        let mut n = 0u32;
        for i in 0..40 {
            let flag = if i == 0 { 0 } else { rng.below(3) as u8 };
            for k in 0..if flag == 0 { 3 } else { 1 } {
                data.push(if k == 0 { flag } else { 0 });
                data.extend(bytes(&mut rng, 5));
                n += 1;
            }
            want.push(match (flag, want.last()) {
                (1, Some(&[_, b, c])) => [b, c, n - 1],
                (2, Some(&[a, _, c])) => [a, c, n - 1],
                _ => [n - 3, n - 2, n - 1],
            });
        }
        let decode = vec![0.0, 40.0, 0.0, 30.0, 0.0, 1.0];
        let f = Function::Exponential { domain: (0.0, 1.0), c0: vec![1.0, 0.0], c1: vec![0.0, 1.0], n: 1.0 };
        let m = Mesh { kind: Kind::Free { bits_flag: 8 }, data: &data, bits_coordinate: 16, bits_component: 8, decode, function: Some(f) };
        let got = m.paint(&Matrix::IDENTITY, 40, 30, |_| None).unwrap();
        let r = Reader { mesh: &m, components: 1, ctm: Matrix::IDENTITY, scale: [1.0 / 65535.0, 1.0 / 255.0] };
        let all: Vec<_> = want.iter().map(|t| t.map(|k| r.vertex(k as usize, 8))).collect();
        let (t, inside) = painter(&all, 40, 30, 1);
        assert_eq!(got.inside, inside);
        for (i, t) in t.iter().enumerate().filter(|(i, _)| inside[*i]) {
            assert!((got.values[2 * i] - (1.0 - t)).abs() < 1e-6 && (got.values[2 * i + 1] - t).abs() < 1e-6);
        }
    }

    /// A Coons patch with straight evenly divided edges is a bilinear square, colours included; a second patch joins it.
    #[test]
    fn coons_patches_interpolate_and_join() {
        let mut data = vec![0u8];
        let point = |x: u16, y: u16| [x.to_be_bytes(), y.to_be_bytes()].concat();
        let ring = [(0, 0), (0, 10), (0, 20), (0, 30), (10, 30), (20, 30), (30, 30), (30, 20), (30, 10), (30, 0), (20, 0), (10, 0)];
        for (x, y) in ring {
            data.extend(point(x, y));
        }
        data.extend([0, 60, 180, 120]);
        // Shares the edge from (30, 30) to (30, 0) and mirrors the first patch to its right.
        data.push(2);
        for (x, y) in [(40, 0), (50, 0), (60, 0), (60, 10), (60, 20), (60, 30), (50, 30), (40, 30)] {
            data.extend(point(x, y));
        }
        data.extend([240, 255]);
        let decode = vec![0.0, 65535.0, 0.0, 65535.0, 0.0, 255.0];
        let m = Mesh { kind: Kind::Patches { bits_flag: 8, tensor: false }, data: &data, bits_coordinate: 16, bits_component: 8, decode, function: None };
        let p = m.paint(&Matrix::IDENTITY, 60, 30, |_| None).unwrap();
        assert!(p.inside.iter().all(|i| *i));
        for y in 0..30 {
            for x in 0..30 {
                let (u, v) = ((x as f32 + 0.5) / 30.0, (y as f32 + 0.5) / 30.0);
                assert!((p.values[y * 60 + x] - (120.0 * u + 60.0 * v)).abs() < 1e-3);
            }
            let v = (y as f32 + 0.5) / 30.0;
            let (left, right) = (120.0 + 60.0 * v, 240.0 + 15.0 * v);
            let want = left + (right - left) * (0.5 / 30.0);
            assert!((p.values[y * 60 + 30] - want).abs() < 0.2, "{} {want}", p.values[y * 60 + 30]);
        }
    }

    #[test]
    fn unusable_meshes_are_left_to_the_caller() {
        let make = |bits, decode| Mesh { kind: Kind::Lattice { per_row: 2 }, data: &[1; 99], bits_coordinate: bits, bits_component: 8, decode, function: None };
        assert!(make(16, vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0]).paint(&Matrix::IDENTITY, 4, 4, |_| None).is_some());
        assert!(make(7, vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0]).paint(&Matrix::IDENTITY, 4, 4, |_| None).is_none());
        assert!(make(16, vec![0.0, 1.0]).paint(&Matrix::IDENTITY, 4, 4, |_| None).is_none());
        assert!(make(16, vec![0.0; 14]).paint(&Matrix::IDENTITY, 4, 4, |_| None).is_none());
    }
}
