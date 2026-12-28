//! Mesh shadings, types 4 to 7 (ISO 32000 §8.7.4.5.5-8).
//!
//! Later triangles cover earlier ones. Instead of painting in order, every triangle leaves its number in the pixels
//! it covers if it is the largest there, which any number of threads can do at once; then each pixel is shaded a
//! single time, from the triangle that won it. The vertex stream is decoded piece by piece and never kept.
//!
//! The last strips go first, as what they cover settles most pixels early: where a mesh is dense or folded, most
//! of it lies under what has been seen already. Neighbouring strips are in one place of the picture, which
//! threads had better not share.
//!
//! A pixel barely outside of its triangle is shaded too, as who found the triangle may have rounded its corners.
//! Control points come in the order of the stream: around the edge, then the four inner ones of a tensor patch.

mod cells;

use crate::geom::Matrix;
use crate::par;
use crate::shading::{Function, Painted};
use cells::{Lattice, MAX_CELLS, Patch, cell, coons_inner, cover, gaps, sides};
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering};

/// - `Free`: Type 4: triangles that share edges by their flags.
/// - `Lattice`: Type 5: a lattice with this many vertices a row.
/// - `Patches`: Type 6 (Coons) or 7 (tensor-product) patches.
pub enum Kind {
    Free { bits_flag: u32 },
    Lattice { per_row: usize },
    Patches { bits_flag: u32, tensor: bool },
}

/// - `decode`: `[xmin xmax ymin ymax c1min c1max ...]`
/// - `function`: With a function, vertices carry its argument instead of a colour.
pub struct Mesh<'a> {
    pub kind: Kind,
    pub data: &'a [u8],
    pub bits_coordinate: u32,
    pub bits_component: u32,
    pub decode: Vec<f64>,
    pub function: Option<Function>,
}

/// A lattice as it is in the file, with every vertex at a whole byte, for the graphics processor.
///
/// - `x`: Pixel `x` is `x[0] * first + x[1] * second + x[2]` of the two coordinates; `y` likewise.
pub struct WholeBytes<'a> {
    pub data: &'a [u8],
    pub rows: usize,
    pub per_row: usize,
    pub stride: usize,
    pub coordinate_bytes: usize,
    pub x: [f64; 3],
    pub y: [f64; 3],
}

const FURTHEST: f64 = 16384.0;

const MANY: usize = 1 << 17;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    at: Point,
    c: [f32; MAX_COMPONENTS],
}

type Point = (f64, f64);

const MAX_COMPONENTS: usize = 4;

const PIECE: usize = 1 << 14;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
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
            let both = bits.window();
            bits.at += 2 * n as usize;
            ((both >> (64 - n)) as u32, (both << n >> (64 - n)) as u32)
        } else {
            (bits.take(n), bits.take(n))
        };
        self.ctm.apply(
            d[0] + f64::from(x) * (d[1] - d[0]) * self.scale[0],
            d[2] + f64::from(y) * (d[3] - d[2]) * self.scale[0],
        )
    }

    fn colour(&self, bits: &mut Bits) -> [f32; MAX_COMPONENTS] {
        let mut c = [0.0; MAX_COMPONENTS];
        for (c, d) in c.iter_mut().zip(self.mesh.decode[4..].as_chunks::<2>().0) {
            *c = (d[0]
                + f64::from(bits.take(self.mesh.bits_component)) * (d[1] - d[0]) * self.scale[1])
                as f32;
        }
        c
    }

    fn vertex_bits(&self) -> usize {
        2 * self.mesh.bits_coordinate as usize + self.components * self.mesh.bits_component as usize
    }

    fn bits(&self, i: usize, flag: u32) -> Bits<'_> {
        let stride = (self.vertex_bits() + flag as usize).next_multiple_of(8);
        Bits {
            data: self.mesh.data,
            at: i * stride + flag as usize,
        }
    }

    fn vertex(&self, i: usize, flag: u32) -> Vertex {
        let mut bits = self.bits(i, flag);
        Vertex {
            at: self.point(&mut bits),
            c: self.colour(&mut bits),
        }
    }

    fn whole_bytes(&self, rows: usize, per_row: usize) -> Option<WholeBytes<'_>> {
        let (d, m) = (&self.mesh.decode, &self.ctm);
        let corners =
            [(d[0], d[2]), (d[0], d[3]), (d[1], d[2]), (d[1], d[3])].map(|(x, y)| m.apply(x, y));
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

    fn place(&self, i: usize, flag: u32) -> Point {
        self.point(&mut self.bits(i, flag))
    }
}

impl Mesh<'_> {
    fn components(&self) -> usize {
        self.decode.len() / 2 - 2
    }

    fn is_valid(&self) -> bool {
        let flags = match self.kind {
            Kind::Free { bits_flag } | Kind::Patches { bits_flag, .. } => {
                matches!(bits_flag, 2 | 4 | 8)
            }
            Kind::Lattice { per_row } => per_row >= 2,
        };
        flags
            && matches!(self.bits_coordinate, 1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)
            && matches!(self.bits_component, 1 | 2 | 4 | 8 | 12 | 16)
            && self.decode.len().is_multiple_of(2)
            && (6..=4 + 2 * MAX_COMPONENTS).contains(&self.decode.len())
            && self.decode.iter().all(|v| v.is_finite())
            && self
                .function
                .as_ref()
                .is_none_or(|f| f.is_valid() && f.inputs() == 1 && self.decode.len() == 6)
    }

    /// Paints the mesh on `w x h` pixels; `ctm` maps its space to them. `None` for parameters outside the
    /// specification or more than four components. `last` may answer, for a large lattice, which triangle is the
    /// last one over each pixel: 1 more than its number, or 0.
    pub fn paint(
        &self,
        ctm: &Matrix,
        w: usize,
        h: usize,
        last: impl Fn(&WholeBytes) -> Option<Vec<u32>>,
    ) -> Option<Painted> {
        if self.decode.len() < 6 || !self.is_valid() || !ctm.is_finite() {
            return None;
        }
        u32::try_from(self.data.len() + 1).ok()?;
        let full = |bits: u32| 1.0 / (2f64.powi(bits as i32) - 1.0);
        let r = Reader {
            mesh: self,
            components: self.components(),
            ctm: *ctm,
            scale: [full(self.bits_coordinate), full(self.bits_component)],
        };
        let top: Vec<AtomicU32> = (0..w * h).map(|_| AtomicU32::new(0)).collect();
        let claim = |t: &[Point; 3], number: u32| {
            let open = |px: usize| top[px].load(Ordering::Relaxed) <= number;
            cover(t, t.map(gaps), w, h, open, |px| {
                top[px].fetch_max(number + 1, Ordering::Relaxed);
            });
        };
        let done = |top: Vec<AtomicU32>| {
            top.into_iter()
                .map(AtomicU32::into_inner)
                .collect::<Vec<u32>>()
        };
        match self.kind {
            Kind::Lattice { per_row } => {
                let vertices = self.data.len() / r.vertex_bits().div_ceil(8);
                let cells = (vertices / per_row).saturating_sub(1);
                u32::try_from(2 * vertices + 2).ok()?;
                let triangle =
                    |n: u32| cell(n as usize / 2, per_row, n as usize % 2).map(|k| r.vertex(k, 0));
                if let Some(top) = r
                    .whole_bytes(cells + 1, per_row)
                    .and_then(|lattice| last(&lattice))
                {
                    return self.shade(&top, w, triangle);
                }
                let strip = (PIECE / per_row).max(1);
                let strips = cells.div_ceil(strip);
                let together = strips.div_ceil(4 * par::threads()).max(1);
                let strip_at = |l: &mut Lattice, s: usize| {
                    let from = s * strip;
                    let rows = strip.min(cells - from);
                    l.read(&r, from * per_row..(from + rows + 1) * per_row);
                    for row in (0..rows).rev() {
                        let first = row * per_row;
                        l.boxes(first, per_row, w, h);
                        for (i, &[x0, x1, y0, y1]) in l.boxes.iter().enumerate().rev() {
                            let number = 2 * (from * per_row + first + i) as u32;
                            let open = |y: i32| {
                                let row = y as usize * w;
                                top[row + x0 as usize..row + x1 as usize]
                                    .iter()
                                    .any(|t| t.load(Ordering::Relaxed) <= number + 1)
                            };
                            if x0 < x1 && (y0..y1).any(open) {
                                for half in 0..2 {
                                    claim(
                                        &cell(first + i, per_row, half).map(|k| l.at[k]),
                                        number + half as u32,
                                    );
                                }
                            }
                        }
                    }
                };
                par::each(strips.div_ceil(together), Lattice::default, |l, group| {
                    let end = strips - group * together;
                    (end.saturating_sub(together)..end)
                        .rev()
                        .for_each(|s| strip_at(l, s));
                });
                self.shade(&done(top), w, triangle)
            }
            Kind::Free { bits_flag } => {
                let triangles = self.free(&r, bits_flag);
                let pieces = triangles.len().div_ceil(PIECE);
                par::each(
                    pieces,
                    || (),
                    |(), p| {
                        let from = (pieces - 1 - p) * PIECE;
                        (from..triangles.len().min(from + PIECE))
                            .rev()
                            .for_each(|i| {
                                claim(
                                    &triangles[i].map(|k| r.place(k as usize, bits_flag)),
                                    i as u32,
                                );
                            });
                    },
                );
                self.shade(&done(top), w, |n| {
                    triangles[n as usize].map(|k| r.vertex(k as usize, bits_flag))
                })
            }
            Kind::Patches { bits_flag, tensor } => {
                let patches = self.patches(&r, bits_flag, tensor)?;
                par::each(patches.len(), Vec::new, |v: &mut Vec<Point>, i| {
                    let p = &patches[patches.len() - 1 - i];
                    let n = p.cells + 1;
                    v.clear();
                    v.extend((0..n * n).map(|k| p.vertex(k % n, k / n).at));
                    for i in (0..2 * p.cells * p.cells).rev() {
                        claim(
                            &cell(i / 2 / p.cells * n + i / 2 % p.cells, n, i % 2).map(|k| v[k]),
                            p.first + i as u32,
                        );
                    }
                });
                self.shade(&done(top), w, |n| {
                    let p = &patches[patches.partition_point(|p| p.first <= n) - 1];
                    p.triangle((n - p.first) as usize)
                })
            }
        }
    }

    fn shade(
        &self,
        top: &[u32],
        w: usize,
        triangle: impl Fn(u32) -> [Vertex; 3] + Sync,
    ) -> Option<Painted> {
        let (n, h) = (self.components(), top.len() / w.max(1));
        let outputs = self.function.as_ref().map_or(n, Function::outputs);
        let rows = par::map(h, |y| {
            let mut inside = vec![false; w];
            let mut own = vec![vec![0.0f64; w]; n];
            for x in 0..w {
                let Some(number) = top[y * w + x].checked_sub(1) else {
                    continue;
                };
                let t = triangle(number);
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
            Some((
                (0..w)
                    .flat_map(|x| own.iter().map(move |c| c[x] as f32))
                    .collect::<Vec<f32>>(),
                inside,
            ))
        });
        let mut painted = Painted {
            width: w,
            height: h,
            outputs,
            values: Vec::with_capacity(top.len() * outputs),
            inside: Vec::with_capacity(top.len()),
        };
        for row in rows {
            let (values, inside) = row?;
            painted.values.extend(values);
            painted.inside.extend(inside);
        }
        Some(painted)
    }

    fn free(&self, r: &Reader, bits_flag: u32) -> Vec<[u32; 3]> {
        let stride = (r.vertex_bits() + bits_flag as usize).div_ceil(8);
        let count = self.data.len() / stride;
        let mut out: Vec<[u32; 3]> = Vec::new();
        let mut i = 0;
        while i < count {
            let flag = Bits {
                data: self.data,
                at: i * stride * 8,
            }
            .take(bits_flag)
                & 3;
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
        const ORDER: [(usize, usize); 16] = [
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 3),
            (2, 3),
            (3, 3),
            (3, 2),
            (3, 1),
            (3, 0),
            (2, 0),
            (1, 0),
            (1, 1),
            (1, 2),
            (2, 2),
            (2, 1),
        ];
        let total = if tensor { 16 } else { 12 };
        let mut out: Vec<Patch> = Vec::new();
        let mut bits = Bits {
            data: self.data,
            at: 0,
        };
        let mut first = 0;
        loop {
            let rest = 8 * self.data.len() - bits.at.min(8 * self.data.len());
            if rest < bits_flag as usize + 8 {
                break;
            }
            let flag = bits.take(bits_flag) & 3;
            let (kept, kept_colours) = if flag == 0 { (0, 0) } else { (4, 2) };
            let need = (total - kept) * 2 * self.bits_coordinate as usize
                + (4 - kept_colours) * r.components * self.bits_component as usize;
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
            let length = |q: [(f64, f64); 4]| {
                q.windows(2)
                    .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
                    .sum::<f64>()
            };
            let longest = (0..4)
                .map(|i| length(p[i]).max(length([p[0][i], p[1][i], p[2][i], p[3][i]])))
                .fold(0.0, f64::max);
            let cells = (longest / 1.5).ceil().clamp(1.0, MAX_CELLS as f64) as usize;
            out.push(Patch { p, c, cells, first });
            first = u32::try_from(u64::from(first) + 2 * (cells * cells) as u64).ok()?;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests;
