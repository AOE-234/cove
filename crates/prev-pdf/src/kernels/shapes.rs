//! Paths, strokes and meshes. The graphics processor only measures shapes with
//! so many sides in a row of pixels that they can only be sampled. Farther than
//! `FAR` away, single precision does not place a side well enough.

use super::*;

/// The segments of a path that MuPDF hands over.
///
/// # Safety
/// The path's two lists must have the lengths it says.
pub(super) unsafe fn segments(path: *const fz_cove_path) -> Option<Vec<Segment>> {
    // SAFETY: as the caller promises.
    let (steps, points) = unsafe {
        let path = &*path;
        (
            std::slice::from_raw_parts(path.steps.cast::<u8>(), path.length),
            std::slice::from_raw_parts(path.points, path.numbers),
        )
    };
    let mut points = points.as_chunks().0.iter().map(|&[x, y]| (x, y));
    steps
        .iter()
        .map(|step| {
            Some(match step {
                b'm' => Segment::Move(points.next()?),
                b'l' => Segment::Line(points.next()?),
                b'c' => Segment::Curve(points.next()?, points.next()?, points.next()?),
                _ => Segment::Close,
            })
        })
        .collect()
}

pub(super) unsafe extern "C" fn fill(
    path: *const fz_cove_path,
    even_odd: i32,
    w: i32,
    h: i32,
    coverage: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole path and a mask of `w` x `h` bytes.
        let (path, mask) = unsafe {
            (
                segments(path)?,
                std::slice::from_raw_parts_mut(coverage, w * h),
            )
        };
        let rule = if even_odd == 0 {
            Rule::NonZero
        } else {
            Rule::EvenOdd
        };
        put(measure(&[path], &Matrix::IDENTITY, rule, w, h)?, mask);
        Some(())
    })
}

/// How far a chord may be from its curve, in pixels.
pub(super) const TOLERANCE: f64 = 0.01;

fn put(covered: Vec<f32>, mask: &mut [u8]) {
    for (to, from) in mask.iter_mut().zip(covered) {
        *to = byte(from);
    }
}

/// How much of each pixel a path covers. Every part of it begins a subpath.
pub(super) fn measure(
    parts: &[Vec<Segment>],
    m: &Matrix,
    rule: Rule,
    w: usize,
    h: usize,
) -> Option<Vec<f32>> {
    let lines = par::map(parts.len(), |i| flatten(&parts[i], m, TOLERANCE));
    let lines = lines.into_iter().collect::<Option<Vec<_>>>()?;
    if let Some(covered) = measure_crowd(&lines, rule, w, h) {
        return Some(covered);
    }
    coverage::fill(&lines.concat(), rule, Window { x: 0, y: 0, w, h })
}

/// The same on the graphics processor, if a row of pixels holds so many sides that they can only be sampled.
pub(super) fn measure_crowd(
    parts: &[Vec<Line>],
    rule: Rule,
    w: usize,
    h: usize,
) -> Option<Vec<f32>> {
    const CROWD: f64 = 1000.0;
    let counts: Vec<usize> = parts
        .iter()
        .map(|lines| lines.iter().map(|l| l.points.len()).sum())
        .collect();
    let mut sides = vec![
        cove_metal_segment_t {
            x0: 0.0,
            y0: 0.0,
            x1: 0.0,
            y1: 0.0
        };
        counts.iter().sum()
    ];
    if (sides.len() as f64) < CROWD {
        return None;
    }
    let mut rest = &mut sides[..];
    let mut work = Vec::new();
    for (lines, count) in parts.iter().zip(counts) {
        let (own, behind) = rest.split_at_mut(count);
        work.push((lines, own, 0.0));
        rest = behind;
    }
    par::chunks_mut(
        &mut work,
        1,
        || (),
        |(), _, work| {
            let (lines, sides, rows) = &mut work[0];
            let pairs = lines.iter().flat_map(|l| {
                l.points
                    .iter()
                    .cycle()
                    .skip(l.points.len().max(1) - 1)
                    .zip(&l.points)
            });
            for (side, (a, b)) in sides.iter_mut().zip(pairs) {
                *side = cove_metal_segment_t {
                    x0: a.0 as f32,
                    y0: a.1 as f32,
                    x1: b.0 as f32,
                    y1: b.1 as f32,
                };
                *rows += (b.1.clamp(0.0, h as f64) - a.1.clamp(0.0, h as f64)).abs();
            }
        },
    );
    if work.iter().map(|part| part.2).sum::<f64>() < CROWD * h as f64 {
        return None;
    }
    drop(work);
    const FAR: f32 = 65536.0;
    let tiles = par::map(sides.len().div_ceil(PART), |i| {
        let mut tiles = 0.0;
        for s in sides[i * PART..].iter().take(PART) {
            let far = [s.x0, s.y0, s.x1, s.y1]
                .iter()
                .any(|v| v.is_nan() || v.abs() >= FAR);
            tiles += if far {
                f32::INFINITY
            } else {
                (s.x1 - s.x0).abs() / 16.0 + (s.y1 - s.y0).abs() / 8.0 + 3.0
            };
        }
        f64::from(tiles)
    });
    let tiles = tiles.iter().sum::<f64>();
    let mut seen = vec![Seen::default(); w * h];
    // SAFETY: all sides, and a place for every pixel.
    let done = unsafe {
        cove_metal_cover_path(
            sides.as_ptr(),
            u32::try_from(sides.len()).ok()?,
            if tiles.is_finite() {
                tiles as u64
            } else {
                return None;
            },
            u32::try_from(w).ok()?,
            u32::try_from(h).ok()?,
            i32::from(rule == Rule::EvenOdd),
            16,
            seen.as_mut_ptr().cast(),
        )
    };
    (done == 1).then(|| coverage::settle(&seen, rule, w, h))
}

pub(super) unsafe extern "C" fn stroke(
    path: *const fz_cove_path,
    to_pixels: *const f64,
    pen: *const fz_cove_pen,
    w: i32,
    h: i32,
    coverage: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-exact.c` passes a whole path, six numbers, a pen with all of its dashes and a mask of `w` x `h` bytes.
        let (path, to_pixels, pen, dashes, mask) = unsafe {
            let pen = &*pen;
            (
                segments(path)?,
                matrix(&*to_pixels.cast::<[f64; 6]>()),
                pen,
                std::slice::from_raw_parts(pen.dash, usize::try_from(pen.dashes).ok()?),
                std::slice::from_raw_parts_mut(coverage, w * h),
            )
        };
        let look = Stroke {
            width: pen.width,
            cap: *CAPS.get(usize::try_from(pen.cap).ok()?)?,
            join: *JOINS.get(usize::try_from(pen.join).ok()?)?,
            miter: pen.miter,
        };
        let tolerance = TOLERANCE
            / to_pixels
                .a
                .hypot(to_pixels.b)
                .max(to_pixels.c.hypot(to_pixels.d));
        let mut along = flatten(&path, &Matrix::IDENTITY, tolerance)?;
        if !dashes.is_empty() {
            let dashes: Vec<f64> = dashes.iter().map(|v| f64::from(*v)).collect();
            along = Dash::new(&dashes, pen.phase)?.cut(&along)?;
        }
        let mut lines = outline(&along, &look, tolerance);
        for point in lines.iter_mut().flat_map(|line| &mut line.points) {
            *point = to_pixels.apply(point.0, point.1);
        }
        put(
            coverage::fill(&lines, Rule::NonZero, Window { x: 0, y: 0, w, h })?,
            mask,
        );
        Some(())
    })
}

pub(super) const CAPS: [Cap; 3] = [Cap::Butt, Cap::Round, Cap::Square];

pub(super) const JOINS: [Join; 3] = [Join::Miter, Join::Round, Join::Bevel];

fn last_triangles(lattice: &WholeBytes, w: usize, h: usize) -> Option<Vec<u32>> {
    let mut last = vec![0; w * h];
    let mesh = cove_metal_lattice_t {
        data: lattice.data.as_ptr(),
        rows: u32::try_from(lattice.rows).ok()?,
        per_row: u32::try_from(lattice.per_row).ok()?,
        stride: u32::try_from(lattice.stride).ok()?,
        coordinate_bytes: u32::try_from(lattice.coordinate_bytes).ok()?,
        x: lattice.x,
        y: lattice.y,
    };
    assert!(lattice.data.len() >= lattice.rows * lattice.per_row * lattice.stride);
    let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    // SAFETY: the data are as long as the numbers say, which was just checked, and so are the pixels.
    let found = unsafe { cove_metal_lattice_top(&raw const mesh, w, h, last.as_mut_ptr()) };
    (found == 1).then_some(last)
}

const LARGEST_MESH: usize = 4 << 30;

pub(super) unsafe extern "C" fn mesh(
    mesh: *const fz_cove_mesh,
    w: i32,
    h: i32,
    rgba: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole mesh, as many pairs of numbers as it says, and the samples of a picture of `w` x `h` pixels.
        let (mesh, data, decode, rgba) = unsafe {
            let mesh = &*mesh;
            (
                mesh,
                std::slice::from_raw_parts(mesh.data, mesh.length),
                std::slice::from_raw_parts(mesh.decode, 2 * usize::try_from(mesh.pairs).ok()?),
                std::slice::from_raw_parts_mut(rgba, w * h * 4),
            )
        };
        let bits_flag = u32::try_from(mesh.bits_flag).ok()?;
        let vertices = inflate::whole(data, LARGEST_MESH)?;
        let source = Mesh {
            kind: match mesh.type_ {
                4 => Kind::Free { bits_flag },
                5 => Kind::Lattice {
                    per_row: usize::try_from(mesh.per_row).ok()?,
                },
                kind => Kind::Patches {
                    bits_flag,
                    tensor: kind == 7,
                },
            },
            data: &vertices,
            bits_coordinate: u32::try_from(mesh.bits_coordinate).ok()?,
            bits_component: u32::try_from(mesh.bits_component).ok()?,
            decode: decode.to_vec(),
            function: None,
        };
        let last = |lattice: &WholeBytes| last_triangles(lattice, w, h);
        write_painted(&source.paint(&matrix(&mesh.to_pixels), w, h, last)?, rgba)
    })
}
