//! The table of drawing kernels that MuPDF calls while it records a page for
//! one size (`mupdf/include/mupdf/fitz/cove.h`). Each checks what it is given,
//! and returns 0 for whatever it cannot draw, which MuPDF then draws itself.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_void};
use std::mem::offset_of;
use std::panic::{AssertUnwindSafe, catch_unwind};

use cove_pdf_kernels::adaptive_xobject::{Group, Pattern};
use cove_pdf_kernels::blend::{Blend, Rgba};
use cove_pdf_kernels::content::{Content, Font, Host, State, Text};
use cove_pdf_kernels::geom::{Matrix, Rect};
use cove_pdf_kernels::image::inflate::{self, Found};
use cove_pdf_kernels::image::{Image, Place, Predictor, reduce};
use cove_pdf_kernels::par;
use cove_pdf_kernels::ps4::Calculator;
use cove_pdf_kernels::recorder::{Begun, Recorder};
use cove_pdf_kernels::shading::{Function, Geometry, Painted, Shading, standing_out};
use cove_pdf_kernels::tree;
use cove_pdf_kernels::vector::coverage::{self, Seen, Window};
use cove_pdf_kernels::vector::dash::Dash;
use cove_pdf_kernels::vector::mesh::{Kind, Mesh, WholeBytes};
use cove_pdf_kernels::vector::pile::{self, Sheet};
use cove_pdf_kernels::vector::path::{Cap, Join, Line, Rule, Segment, Stroke, flatten, stroke as outline};
use mupdf_sys::*;

pub static KERNELS: fz_cove_kernels = fz_cove_kernels {
    shade: Some(shade),
    image: Some(image),
    fill: Some(fill),
    stroke: Some(stroke),
    pile: Some(pile),
    mesh: Some(mesh),
    new_scene: Some(new_scene),
    drop_scene: Some(drop_scene),
    scene_step: Some(scene_step),
    scene_shading: Some(scene_shading),
    scene_work: Some(scene_work),
    scene_draw: Some(scene_draw),
    content: Some(content),
    glyph: Some(glyph),
};

/// Runs a kernel. A panic must not reach the C code that called it.
fn guard(draw: impl FnOnce() -> Option<()>) -> i32 {
    i32::from(catch_unwind(AssertUnwindSafe(draw)).ok().flatten().is_some())
}

fn matrix(m: &[f64; 6]) -> Matrix {
    Matrix::new(m[0], m[1], m[2], m[3], m[4], m[5])
}

fn pairs(values: &[f64]) -> Vec<(f64, f64)> {
    values.as_chunks().0.iter().map(|&[a, b]| (a, b)).collect()
}

/// The nearest level. Halfway it goes up, also if a sum fell a little short of that.
fn byte(v: f32) -> u8 {
    (v * 255.0 + 0.5 + 1.0 / 4096.0) as u8
}

/// A premultiplied pixel. Its colors are rounded so that they are the nearest
/// ones once it is painted on white paper; rounding color and paper each on
/// their own is off by one in every fourth.
fn pixel([r, g, b, alpha]: [f32; 4]) -> [u8; 4] {
    let covered = byte(alpha);
    let color = |v: f32| {
        let on_white = i32::from(byte(v + (1.0 - alpha)));
        (on_white - 255 + i32::from(covered)).clamp(0, i32::from(covered)) as u8
    };
    [color(r), color(g), color(b), covered]
}

/// Gray or RGB colors as opaque pixels; those outside the mark stay clear.
fn write_painted(painted: &Painted, rgba: &mut [u8]) -> Option<()> {
    let colors = painted.values.chunks_exact(painted.outputs);
    let pixels = rgba.as_chunks_mut::<4>().0;
    for ((pixel, color), inside) in pixels.iter_mut().zip(colors).zip(&painted.inside) {
        if *inside {
            *pixel = match *color {
                [r, g, b] => [byte(r), byte(g), byte(b), 255],
                [v] => [byte(v), byte(v), byte(v), 255],
                _ => return None,
            };
        }
    }
    Some(())
}

unsafe extern "C" fn shade(
    function: *const fz_cove_function,
    domain: *const f64,
    to_pixels: *const f64,
    w: i32,
    h: i32,
    rgba: *mut u8,
    quick: Option<unsafe extern "C" fn(*mut c_void) -> i32>,
    arg: *mut c_void,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole function, and four and six numbers.
        let (function, &[x0, x1, y0, y1], to_pixels) = unsafe {
            (
                Written::copy(function)?,
                &*domain.cast::<[f64; 4]>(),
                matrix(&*to_pixels.cast::<[f64; 6]>()),
            )
        };
        // Long functions take as long to compile as the quick way takes to draw.
        let (drawn, calculator) = std::thread::scope(|scope| {
            let compiling = std::thread::Builder::new().spawn_scoped(scope, move || function.compile()).ok()?;
            // SAFETY: C draws to the picture before it returns, on this thread.
            let drawn = quick.is_some_and(|quick| unsafe { quick(arg) } != 0);
            Some((drawn, compiling.join().ok().flatten()))
        })?;
        // SAFETY: the samples of a picture of `w` x `h` pixels, which nothing else uses now.
        let rgba = unsafe { std::slice::from_raw_parts_mut(rgba, w * h * 4) };
        let odd = if drawn { standing_out(rgba.as_chunks().0, w, ODD) } else { None };
        if drawn && odd.as_ref().is_none_or(Vec::is_empty) {
            return Some(());
        }
        let Some(calculator) = calculator else { return drawn.then_some(()) };
        let shading = Shading {
            geometry: Geometry::Plane {
                domain: [(x0, x1), (y0, y1)],
                matrix: Matrix::IDENTITY,
            },
            function: Function::Calculator(Box::new(calculator)),
        };
        let Some(odd) = odd else {
            rgba.fill(0);
            return write_painted(&shading.paint(&to_pixels, w, h)?, rgba);
        };
        let painted = shading.paint_at(&to_pixels, &odd)?;
        let mut exact = vec![0; odd.len() * 4];
        write_painted(&painted, &mut exact)?;
        let pixels = rgba.as_chunks_mut::<4>().0;
        for (&(x, y), color) in odd.iter().zip(exact.as_chunks().0) {
            pixels[y as usize * w + x as usize] = *color;
        }
        Some(())
    })
}

/// How much a pixel has to differ from one beside it to be worth a second look.
const ODD: u8 = 48;

unsafe extern "C" fn image(image: *const fz_cove_image, w: i32, h: i32, rgba: *mut u8) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole image, a pair of numbers for each
        // of its components, and the samples of a picture of `w` x `h` pixels.
        let (image, data, decode, rgba) = unsafe {
            let image = &*image;
            let pairs = usize::try_from(image.components).ok()? * 2;
            (
                image,
                std::slice::from_raw_parts(image.data, image.length),
                std::slice::from_raw_parts(image.decode, pairs),
                std::slice::from_raw_parts_mut(rgba, w * h * 4),
            )
        };
        let decode: Vec<(f64, f64)> = decode
            .as_chunks()
            .0
            .iter()
            .map(|&[a, b]| (f64::from(a), f64::from(b)))
            .collect();
        let n = decode.len();
        let source = Image {
            data,
            width: usize::try_from(image.width).ok()?,
            height: usize::try_from(image.height).ok()?,
            components: n,
            bits: usize::try_from(image.bits).ok()?,
            predictor: match image.predictor {
                ..=1 => Predictor::None,
                2 => Predictor::Tiff,
                _ => Predictor::Png,
            },
            decode: Some(&decode),
        };
        let place = Place {
            x: (image.x0, image.x1),
            y: (image.y0, image.y1),
            width: w,
            height: h,
        };
        let reduced = reduce(&source, &place)?;
        let colors = reduced.values.chunks_exact(n);
        let pixels = rgba.as_chunks_mut::<4>().0;
        for ((to, color), &alpha) in pixels.iter_mut().zip(colors).zip(&reduced.coverage) {
            let [r, g, b] = match *color {
                [r, g, b] => [r, g, b],
                [v] => [v, v, v],
                _ => return None,
            };
            *to = pixel([r * alpha, g * alpha, b * alpha, alpha]);
        }
        Some(())
    })
}

/// The segments of a path that MuPDF hands over.
///
/// # Safety
/// The path's two lists must have the lengths it says.
unsafe fn segments(path: *const fz_cove_path) -> Option<Vec<Segment>> {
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

unsafe extern "C" fn fill(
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
const TOLERANCE: f64 = 0.01;

fn put(covered: Vec<f32>, mask: &mut [u8]) {
    for (to, from) in mask.iter_mut().zip(covered) {
        *to = byte(from);
    }
}

/// How much of each pixel a path covers. Every part of it begins a subpath.
fn measure(parts: &[Vec<Segment>], m: &Matrix, rule: Rule, w: usize, h: usize) -> Option<Vec<f32>> {
    let lines = par::map(parts.len(), |i| flatten(&parts[i], m, TOLERANCE));
    let lines = lines.into_iter().collect::<Option<Vec<_>>>()?;
    if let Some(covered) = measure_crowd(&lines, rule, w, h) {
        return Some(covered);
    }
    coverage::fill(&lines.concat(), rule, Window { x: 0, y: 0, w, h })
}

/// The same on the graphics processor, if a row of pixels holds so many sides that they can only be sampled.
fn measure_crowd(parts: &[Vec<Line>], rule: Rule, w: usize, h: usize) -> Option<Vec<f32>> {
    const CROWD: f64 = 1000.0;
    let counts: Vec<usize> = parts.iter().map(|lines| lines.iter().map(|l| l.points.len()).sum()).collect();
    let mut sides = vec![cove_metal_segment_t { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 }; counts.iter().sum()];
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
    par::chunks_mut(&mut work, 1, || (), |(), _, work| {
        let (lines, sides, rows) = &mut work[0];
        let pairs = lines.iter().flat_map(|l| l.points.iter().cycle().skip(l.points.len().max(1) - 1).zip(&l.points));
        for (side, (a, b)) in sides.iter_mut().zip(pairs) {
            *side = cove_metal_segment_t { x0: a.0 as f32, y0: a.1 as f32, x1: b.0 as f32, y1: b.1 as f32 };
            *rows += (b.1.clamp(0.0, h as f64) - a.1.clamp(0.0, h as f64)).abs();
        }
    });
    if work.iter().map(|part| part.2).sum::<f64>() < CROWD * h as f64 {
        return None;
    }
    drop(work);
    // Farther away, single precision does not place a side well enough.
    const FAR: f32 = 65536.0;
    let tiles = par::map(sides.len().div_ceil(PART), |i| {
        let mut tiles = 0.0;
        for s in sides[i * PART..].iter().take(PART) {
            let far = [s.x0, s.y0, s.x1, s.y1].iter().any(|v| !(v.abs() < FAR));
            tiles += if far { f32::INFINITY } else { (s.x1 - s.x0).abs() / 16.0 + (s.y1 - s.y0).abs() / 8.0 + 3.0 };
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
            if tiles.is_finite() { tiles as u64 } else { return None },
            u32::try_from(w).ok()?,
            u32::try_from(h).ok()?,
            i32::from(rule == Rule::EvenOdd),
            16,
            seen.as_mut_ptr().cast(),
        )
    };
    (done == 1).then(|| coverage::settle(&seen, rule, w, h))
}

const _: () = assert!(size_of::<Seen>() == size_of::<cove_metal_share_t>() && offset_of!(Seen, area) == offset_of!(cove_metal_share_t, area));

unsafe extern "C" fn stroke(
    path: *const fz_cove_path,
    to_pixels: *const f64,
    pen: *const fz_cove_pen,
    w: i32,
    h: i32,
    coverage: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-exact.c` passes a whole path, six numbers, a pen with
        // all of its dashes and a mask of `w` x `h` bytes.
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
        let tolerance = TOLERANCE / to_pixels.a.hypot(to_pixels.b).max(to_pixels.c.hypot(to_pixels.d));
        let mut along = flatten(&path, &Matrix::IDENTITY, tolerance)?;
        if !dashes.is_empty() {
            let dashes: Vec<f64> = dashes.iter().map(|v| f64::from(*v)).collect();
            along = Dash::new(&dashes, pen.phase)?.cut(&along)?;
        }
        let mut lines = outline(&along, &look, tolerance);
        for point in lines.iter_mut().flat_map(|line| &mut line.points) {
            *point = to_pixels.apply(point.0, point.1);
        }
        put(coverage::fill(&lines, Rule::NonZero, Window { x: 0, y: 0, w, h })?, mask);
        Some(())
    })
}

const CAPS: [Cap; 3] = [Cap::Butt, Cap::Round, Cap::Square];
const JOINS: [Join; 3] = [Join::Miter, Join::Round, Join::Bevel];

/// The last triangle of a lattice over each pixel, found by the graphics
/// processor. `None` if there is none, or if this lattice is not for it.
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
    // SAFETY: the data are as long as the numbers say, which was just checked,
    // and so are the pixels.
    let found = unsafe { cove_metal_lattice_top(&raw const mesh, w, h, last.as_mut_ptr()) };
    (found == 1).then_some(last)
}

/// More than any mesh needs, and still far from filling the memory.
const LARGEST_MESH: usize = 4 << 30;

unsafe extern "C" fn mesh(mesh: *const fz_cove_mesh, w: i32, h: i32, rgba: *mut u8) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole mesh, as many pairs of numbers as
        // it says, and the samples of a picture of `w` x `h` pixels.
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

unsafe extern "C" fn new_scene() -> *mut fz_cove_scene {
    Box::into_raw(Box::<Recorder>::default()).cast()
}

unsafe extern "C" fn drop_scene(scene: *mut fz_cove_scene) {
    // SAFETY: made by `new_scene`, and dropped once.
    drop(unsafe { Box::from_raw(scene.cast::<Recorder>()) });
}

/// A number for the C code, or `none` after a failure.
fn answer<T>(none: T, f: impl FnOnce() -> Option<T>) -> T {
    catch_unwind(AssertUnwindSafe(f))
        .ok()
        .flatten()
        .unwrap_or(none)
}

fn six(v: &[f64]) -> Option<Matrix> {
    v.first_chunk().map(matrix)
}

fn rgb(v: &[f64]) -> Option<[f32; 3]> {
    v.first_chunk::<3>().map(|v| v.map(|v| v as f32))
}

fn rule(number: f64) -> Option<Rule> {
    match number as i32 {
        1 => Some(Rule::NonZero),
        2 => Some(Rule::EvenOdd),
        _ => None,
    }
}

/// In the order of MuPDF's `FZ_BLEND_` numbers.
const BLENDS: [Blend; 16] = [
    Blend::Normal,
    Blend::Multiply,
    Blend::Screen,
    Blend::Overlay,
    Blend::Darken,
    Blend::Lighten,
    Blend::ColorDodge,
    Blend::ColorBurn,
    Blend::HardLight,
    Blend::SoftLight,
    Blend::Difference,
    Blend::Exclusion,
    Blend::Hue,
    Blend::Saturation,
    Blend::Color,
    Blend::Luminosity,
];

unsafe extern "C" fn scene_step(
    scene: *mut fz_cove_scene,
    step: fz_cove_step,
    numbers: *const f64,
    count: i32,
) -> i32 {
    answer(FZ_COVE_UNFIT, || {
        // SAFETY: `pdf-cove-scene.c` passes the scene it made and `count` numbers.
        let (r, v) = unsafe {
            let v = match usize::try_from(count).ok()? {
                0 => &[][..],
                n => std::slice::from_raw_parts(numbers, n),
            };
            (&mut *scene.cast::<Recorder>(), v)
        };
        let n = |i: usize| v.get(i).copied();
        let id = |i: usize| n(i).and_then(|v| usize::try_from(v as i64).ok());
        let point = |i: usize| Some((n(i)?, n(i + 1)?));
        let done = match step {
            FZ_COVE_BEGIN_FORM | FZ_COVE_BEGIN_CELL => {
                let bbox = Rect::new(n(1)?, n(2)?, n(3)?, n(4)?);
                let (group, cell) = if step == FZ_COVE_BEGIN_CELL {
                    (None, Some(n(5)? != 0.0))
                } else {
                    let group = Group {
                        isolated: n(6)? != 0.0,
                        knockout: n(7)? != 0.0,
                    };
                    ((n(5)? != 0.0).then_some(group), None)
                };
                return Some(match r.begin(n(0)? as i64, bbox, group, cell)? {
                    Begun::Known(form) => i32::try_from(form).ok()?,
                    Begun::New => FZ_COVE_NEW,
                });
            }
            FZ_COVE_END_FORM => return i32::try_from(r.end()?).ok(),
            FZ_COVE_PATTERN => {
                let pattern = r.add_pattern(Pattern {
                    cell: id(0)?,
                    matrix: six(v.get(1..)?)?,
                    step: point(7)?,
                    coloured: n(9)? != 0.0,
                });
                return i32::try_from(pattern).ok();
            }
            FZ_COVE_PLACE => r.place(id(0)?, &six(v.get(1..)?)?),
            FZ_COVE_SAVE => r.save(),
            FZ_COVE_RESTORE => r.restore(),
            FZ_COVE_CONCAT => r.concat(&six(v)?),
            FZ_COVE_WIDTH => r.width(n(0)?),
            FZ_COVE_CAP => {
                let cap = CAPS[id(0)?.min(2)];
                r.stroke(|s| s.cap = cap)
            }
            FZ_COVE_JOIN => {
                let join = JOINS[id(0)?.min(2)];
                r.stroke(|s| s.join = join)
            }
            FZ_COVE_MITER => {
                let miter = n(0)?;
                r.stroke(|s| s.miter = miter)
            }
            FZ_COVE_DASH => r.dash(v.get(1..)?, n(0)?),
            FZ_COVE_FILL_COLOR => r.solid(false, rgb(v)?),
            FZ_COVE_STROKE_COLOR => r.solid(true, rgb(v)?),
            FZ_COVE_FILL_PATTERN | FZ_COVE_STROKE_PATTERN => {
                r.tiled(step == FZ_COVE_STROKE_PATTERN, id(0)?, rgb(v.get(1..)?)?)
            }
            FZ_COVE_FILL_SHADING | FZ_COVE_STROKE_SHADING => {
                r.shaded(step == FZ_COVE_STROKE_SHADING, id(0)?, &six(v.get(1..)?)?)
            }
            FZ_COVE_FILL_ALPHA => r.alpha(false, n(0)? as f32),
            FZ_COVE_STROKE_ALPHA => r.alpha(true, n(0)? as f32),
            FZ_COVE_BLEND => r.blend(*BLENDS.get(id(0)?)?),
            FZ_COVE_MASK if v.is_empty() => r.mask(None),
            FZ_COVE_MASK => r.mask(Some((id(0)?, &six(v.get(2..)?)?, n(1)? != 0.0))),
            FZ_COVE_MOVE => r.segment(Segment::Move(point(0)?)),
            FZ_COVE_LINE => r.segment(Segment::Line(point(0)?)),
            FZ_COVE_CURVE if v.len() == 4 => {
                r.segment(Segment::Curve(r.here()?, point(0)?, point(2)?))
            }
            FZ_COVE_CURVE => r.segment(Segment::Curve(point(0)?, point(2)?, point(4)?)),
            FZ_COVE_CLOSE => r.segment(Segment::Close),
            FZ_COVE_CLIP => r.clip(rule(n(0)?)?),
            FZ_COVE_PAINT => r.paint(rule(n(0)?), n(1)? != 0.0),
            FZ_COVE_SHADE => r.shade(id(0)?),
            _ => None,
        };
        done.map(|()| 0)
    })
}

/// The function of a calculator shading, as it is written.
struct Written {
    source: Vec<u8>,
    domain: Vec<(f64, f64)>,
    range: Vec<(f64, f64)>,
}

impl Written {
    /// # Safety
    /// `function` must point to a function whose source has the length it says.
    unsafe fn copy(function: *const fz_cove_function) -> Option<Self> {
        // SAFETY: as the caller promises.
        let (function, source) = unsafe {
            let function = &*function;
            (
                function,
                std::slice::from_raw_parts(function.source, function.length),
            )
        };
        let n = usize::try_from(function.outputs).ok()?;
        Some(Self {
            source: source.to_vec(),
            domain: pairs(&function.domain),
            range: pairs(function.range.get(..2 * n)?),
        })
    }

    fn compile(&self) -> Option<Calculator> {
        Calculator::new(&self.source, &self.domain, &self.range)
    }
}

/// As many samples as MuPDF takes of a function of one number.
const SAMPLES: usize = 256;

/// An axial or radial shading.
///
/// # Safety
/// Its samples must be as many as it says.
unsafe fn gradient(s: &fz_cove_shading) -> Option<Shading> {
    let (n, stride) = (usize::try_from(s.outputs).ok()?, usize::try_from(s.stride).ok()?);
    // SAFETY: the samples of a shading lie `stride` apart.
    let samples = unsafe { std::slice::from_raw_parts(s.samples, SAMPLES * stride) };
    let function = Function::Sampled {
        domain: (0.0, 1.0),
        encode: (0.0, (SAMPLES - 1) as f64),
        samples: (0..n).map(|i| samples.chunks_exact(stride).map(|c| f64::from(c[i])).collect()).collect(),
        range: vec![(0.0, 1.0); n],
    };
    let (v, domain, extend) = (s.numbers, (0.0, 1.0), (s.extend[0] != 0, s.extend[1] != 0));
    let geometry = if s.type_ == 2 {
        Geometry::Axis { from: (v[0], v[1]), to: (v[3], v[4]), domain, extend }
    } else {
        Geometry::Circles { from: (v[0], v[1], v[2]), to: (v[3], v[4], v[5]), domain, extend }
    };
    Some(Shading { geometry, function })
}

unsafe extern "C" fn pile(sheets: *const fz_cove_sheet, count: i32, top: *const fz_cove_top, w: i32, h: i32, rgba: *mut u8) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-exact.c` passes `count` sheets with whole paths, what
        // is on top, and the samples of a picture of `w` x `h` pixels.
        let (sheets, top, rgba) = unsafe {
            let sheets = std::slice::from_raw_parts(sheets, usize::try_from(count).ok()?);
            (sheets, &*top, std::slice::from_raw_parts_mut(rgba, w * h * 4))
        };
        let read = |s: &fz_cove_sheet| {
            Some(Sheet {
                // SAFETY: the same.
                lines: flatten(&unsafe { segments(&raw const s.path) }?, &Matrix::IDENTITY, TOLERANCE)?,
                rule: if s.even_odd == 0 { Rule::NonZero } else { Rule::EvenOdd },
                colour: (s.clip == 0).then_some([s.color[0], s.color[1], s.color[2], 1.0]),
            })
        };
        let mut sheets = sheets.iter().map(read).collect::<Option<Vec<_>>>()?;
        let window = Window { x: 0, y: 0, w, h };
        let pixels = rgba.as_chunks_mut::<4>().0;
        // SAFETY: a shading, if there is one, comes with its samples.
        let painted = match unsafe { top.shading.as_ref() } {
            Some(shading) => Some(unsafe { gradient(shading) }?.paint(&matrix(&top.to_pixels), w, h)?),
            None if top.rgba.is_null() => {
                let shown = pile::pile(&sheets, [0.0; 4], window)?;
                pixels.iter_mut().zip(shown).for_each(|(to, from)| *to = pixel(from));
                return Some(());
            }
            None => None,
        };
        // SAFETY: the finished pixels fill their place.
        let finished = |_| unsafe {
            let at = top.place;
            let pixels = std::slice::from_raw_parts(top.rgba.cast::<[u8; 4]>(), (at.x1 - at.x0) as usize * (at.y1 - at.y0) as usize);
            (pixels, [at.x0, at.y0, at.x1, at.y1].map(|v| v as isize))
        };
        let finished = painted.is_none().then_some(()).map(finished);
        // The colour of the top in each pixel, premultiplied.
        let over = |i: usize| match &painted {
            Some(p) if !p.inside[i] => [0.0; 4],
            Some(p) => {
                let v = &p.values[i * p.outputs..][..p.outputs];
                [v[0], v[v.len() / 2], v[v.len() - 1], 1.0]
            }
            None => {
                let Some((finished, [x0, y0, x1, y1])) = finished else { return [0.0; 4] };
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                if x < x0 || x >= x1 || y < y0 || y >= y1 {
                    return [0.0; 4];
                }
                finished[((y - y0) * (x1 - x0) + x - x0) as usize].map(|v| f32::from(v) / 255.0)
            }
        };
        let below = if sheets.iter().any(|s| s.colour.is_some()) { Some(pile::pile(&sheets, [0.0; 4], window)?) } else { None };
        sheets.retain(|s| s.colour.is_none());
        let clips = if sheets.is_empty() { None } else { Some(pile::pile(&sheets, [1.0; 4], window)?) };
        par::chunks_mut(pixels, w * 16, || (), |(), part, pixels| {
            for (i, to) in (part * w * 16..).zip(pixels) {
                let (over, share) = (over(i), clips.as_ref().map_or(1.0, |clips| clips[i][3]));
                let below = below.as_ref().map_or([0.0; 4], |below| below[i]);
                *to = pixel(std::array::from_fn(|k| over[k] * share + below[k] * (1.0 - over[3])));
            }
        });
        Some(())
    })
}

unsafe extern "C" fn scene_shading(
    scene: *mut fz_cove_scene,
    shading: *const fz_cove_shading,
) -> i32 {
    answer(FZ_COVE_UNFIT, || {
        // SAFETY: `pdf-cove-scene.c` passes the scene it made and a whole shading.
        let (r, s) = unsafe { (&mut *scene.cast::<Recorder>(), &*shading) };
        let v = s.numbers;
        let shading = if s.function.is_null() {
            // SAFETY: a shading without a function has samples.
            unsafe { gradient(s) }?
        } else {
            Shading {
                geometry: Geometry::Plane {
                    domain: [(v[0], v[1]), (v[2], v[3])],
                    matrix: matrix(&s.matrix),
                },
                // SAFETY: the function belongs to the shading.
                function: Function::Calculator(Box::new(unsafe { Written::copy(s.function) }?.compile()?)),
            }
        };
        i32::try_from(r.add_shading(shading)).ok()
    })
}

unsafe extern "C" fn scene_work(scene: *const fz_cove_scene, form: i32) -> f64 {
    answer(0.0, || {
        // SAFETY: `pdf-cove-scene.c` passes the scene it made.
        let r = unsafe { &*scene.cast::<Recorder>() };
        Some(r.work(usize::try_from(form).ok()?))
    })
}

unsafe extern "C" fn scene_draw(
    scene: *mut fz_cove_scene,
    form: i32,
    to_pixels: *const f64,
    w: i32,
    h: i32,
    rgba: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-scene.c` passes the scene it made, six numbers, and
        // the samples of a picture of `w` x `h` pixels.
        let (r, to_pixels, rgba) = unsafe {
            (
                &mut *scene.cast::<Recorder>(),
                &*to_pixels.cast::<[f64; 6]>(),
                std::slice::from_raw_parts_mut(rgba, w * h * 4),
            )
        };
        let colors = r.draw(usize::try_from(form).ok()?, &matrix(to_pixels), w, h)?;
        for (to, color) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(colors) {
            *to = pixel(color);
        }
        Some(())
    })
}

/// The reader that MuPDF lends for what is not simple.
struct Reader {
    raw: *const fz_cove_reader,
    page: (usize, usize),
}

/// An outline drawn for a size of 1 may stray this far from its curves.
const GLYPH_TOLERANCE: f64 = 0.001;

unsafe extern "C" fn glyph(font: *mut std::ffi::c_void, advance: f64, outline: *const fz_cove_path) {
    answer((), || {
        // SAFETY: `font` is what `Reader::font` passed, and the outline is whole.
        let (glyphs, path) = unsafe {
            (
                &mut *font.cast::<Vec<Option<(f64, Vec<Line>)>>>(),
                segments(outline)?,
            )
        };
        let lines = flatten(&path, &Matrix::IDENTITY, GLYPH_TOLERANCE)?;
        glyphs.push((advance > -1e8).then_some((advance, lines)));
        Some(())
    });
}

impl Host for Reader {
    fn interpret(&mut self, content: &[u8]) -> Option<()> {
        // SAFETY: `pdf-cove-content.c` passes a reader that lasts until the end.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.read?)(reader.reader, content.as_ptr(), content.len())
        };
        (done != 0).then_some(())
    }

    fn state(&mut self) -> Option<State> {
        let mut s = std::mem::MaybeUninit::zeroed();
        // SAFETY: the same, and zeros are a state too.
        let (done, s): (_, fz_cove_state) = unsafe {
            let reader = &*self.raw;
            let done = (reader.state?)(reader.reader, s.as_mut_ptr());
            (done, s.assume_init())
        };
        if done == 0 {
            return None;
        }
        let dashes: Vec<f64> = s.dash.iter().take(usize::try_from(s.dashes).ok()?).map(|v| f64::from(*v)).collect();
        Some(State {
            ctm: matrix(&s.ctm),
            fill: (s.fill_space != 0).then_some(s.fill),
            line: (s.line_space != 0).then_some(s.line),
            fill_space: usize::try_from(s.fill_space).ok()?,
            line_space: usize::try_from(s.line_space).ok()?,
            stroke: Stroke {
                width: s.width,
                cap: [Cap::Butt, Cap::Round, Cap::Square][usize::try_from(s.cap).ok()?],
                join: [Join::Miter, Join::Round, Join::Bevel][usize::try_from(s.join).ok()?],
                miter: s.miter,
            },
            dash: if dashes.is_empty() { None } else { Some(Dash::new(&dashes, s.phase)?) },
            text: Text {
                font: None,
                size: 0.0,
                spacing: s.spacing,
                word: s.word,
                scale: s.scale,
                leading: s.leading,
                rise: s.rise,
            },
            clips: 0,
            frame: None,
        })
    }

    fn font(&mut self, name: &[u8]) -> Option<Font> {
        let name = std::ffi::CString::new(name).ok()?;
        let mut glyphs: Vec<Option<(f64, Vec<Line>)>> = Vec::with_capacity(256);
        // SAFETY: the same, and `glyph` gets the list back.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.font?)(reader.reader, name.as_ptr(), (&raw mut glyphs).cast())
        };
        (done != 0 && glyphs.len() == 256).then(|| Font::new(glyphs.into_iter()))
    }

    fn cover(&mut self, path: &[Vec<Segment>], m: &Matrix, rule: Rule, w: usize, h: usize) -> Option<Vec<f32>> {
        measure(path, m, rule, w, h)
    }

    fn picture(&mut self, pixels: Vec<Rgba>) -> Option<()> {
        if pixels.len() != self.page.0 * self.page.1 {
            return None;
        }
        let mut bytes = vec![[0; 4]; pixels.len()];
        let rows = self.page.0.max(1) * 16;
        par::chunks_mut(&mut bytes, rows, || (), |(), i, bytes| {
            for (to, color) in bytes.iter_mut().zip(&pixels[i * rows..]) {
                *to = pixel(*color);
            }
        });
        // SAFETY: the same, with as many pixels as the page has.
        let done = unsafe {
            let reader = &*self.raw;
            (reader.picture?)(reader.reader, bytes.as_ptr().cast())
        };
        (done != 0).then_some(())
    }
}

/// Compressed bytes that one thread decodes at a time.
const CONTENT_PIECE: usize = 1 << 19;

/// Room before the bytes of a round for what is left of the one before.
const ROOM: usize = 1 << 20;

struct Rounds<'h> {
    content: Content<'h, Reader>,
    going: bool,
}

impl inflate::Sink for Rounds<'_> {
    fn room(&mut self, len: usize) -> &mut [u8] {
        self.content.room(len)
    }

    fn full(&mut self) -> bool {
        self.going = self.content.read(false).is_some();
        self.going
    }
}

unsafe extern "C" fn content(
    parts: *const fz_cove_bytes,
    count: i32,
    w: i32,
    h: i32,
    reader: *const fz_cove_reader,
) -> i32 {
    guard(|| {
        let page = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-content.c` passes `count` parts and a whole reader.
        let parts = unsafe { std::slice::from_raw_parts(parts, usize::try_from(count).ok()?) };
        // SAFETY: the same.
        let data = |part: &fz_cove_bytes| unsafe { std::slice::from_raw_parts(part.data, part.length) };
        let mut host = Reader { raw: reader, page };
        let mut rounds = Rounds {
            content: Content::new(&mut host, page.0, page.1),
            going: true,
        };
        // Words do not go on in the next part.
        let plain = |content: &mut Content<Reader>, parts: &[fz_cove_bytes]| {
            for part in parts {
                content.push(data(part));
                content.push(b"\n");
            }
        };
        let packed: Vec<_> = parts.iter().enumerate().filter(|(_, part)| part.flate != 0).collect();
        let streams: Vec<_> = packed.iter().map(|(_, part)| data(part)).collect();
        plain(&mut rounds.content, &parts[..packed.first().map_or(parts.len(), |p| p.0)]);
        // Bytes of the stream handed over so far.
        let mut given = 0;
        inflate::ahead(&streams, CONTENT_PIECE, ROOM, |i, found| {
            let mut memory = Vec::new();
            match found {
                Found::Bytes(bytes) => {
                    given += bytes.len() - ROOM;
                    memory = rounds.content.take(bytes, ROOM);
                    rounds.going = rounds.content.read(false).is_some();
                }
                Found::Damage | Found::End => {
                    if matches!(found, Found::Damage) {
                        inflate::salvage(streams[i], given, &mut rounds);
                    }
                    given = 0;
                    rounds.content.push(b"\n");
                    let next = packed.get(i + 1).map_or(parts.len(), |p| p.0);
                    plain(&mut rounds.content, &parts[packed[i].0 + 1..next]);
                }
            }
            rounds.going.then_some(memory)
        });
        if !rounds.going {
            return None;
        }
        rounds.content.read(true)
    })
}

/// Lets MuPDF read very large files on all threads.
pub fn read_large_files() {
    static READERS: fz_cove_readers = fz_cove_readers { find_page: Some(find_page), read_table: Some(read_table), check_table: Some(check_table) };
    // SAFETY: called before any document is open; the functions stay for good.
    unsafe { fz_cove_large_files = &raw const READERS };
}

const NOT_USED: c_char = b'f' as c_char;
const IN_FILE: c_char = b'n' as c_char;
const IN_STREAM: c_char = b'o' as c_char;
/// Entries of a table for one thread at a time.
const PART: usize = 1 << 15;

/// A `pdf_xref_entry` whose pointers, which nobody follows here, are just numbers.
#[repr(C)]
struct Entry {
    kind: c_char,
    marked: u8,
    generation: u16,
    number: i32,
    offset: i64,
    stream_offset: i64,
    pointers: [usize; 2],
}

const _: () = assert!(
    size_of::<Entry>() == size_of::<pdf_xref_entry>()
        && offset_of!(Entry, generation) == offset_of!(pdf_xref_entry, gen_)
        && offset_of!(Entry, number) == offset_of!(pdf_xref_entry, num)
        && offset_of!(Entry, offset) == offset_of!(pdf_xref_entry, ofs)
);

/// See `fz_cove_readers`.
unsafe extern "C" fn read_table(data: *const u8, length: usize, flate: i32, widths: *const i32, count: i32, table: *mut c_void) -> i32 {
    guard(|| {
        let count = usize::try_from(count).ok()?;
        // SAFETY: the caller hands over all bytes, three widths and a table of `count` entries.
        let (data, widths, table) = unsafe {
            (std::slice::from_raw_parts(data, length), &*widths.cast::<[i32; 3]>(), std::slice::from_raw_parts_mut(table.cast::<Entry>(), count))
        };
        let [a, b, c] = widths.map(|w| usize::try_from(w).unwrap_or(usize::MAX));
        let row = a.checked_add(b)?.checked_add(c).filter(|row| (1..=24).contains(row))?;
        let unpacked = if flate != 0 { inflate::whole(data, count * row + PART)? } else { Vec::new() };
        let bytes = if flate != 0 { &unpacked[..] } else { data };
        if bytes.len() < count * row {
            return None;
        }
        let number = |bytes: &[u8]| bytes.iter().fold(0_u64, |n, b| n << 8 | u64::from(*b));
        par::chunks_mut(table, PART, || (), |(), part, entries| {
            let from = part * PART;
            for (i, (entry, fields)) in entries.iter_mut().zip(bytes[from * row..].chunks_exact(row)).enumerate() {
                if entry.kind != 0 {
                    continue;
                }
                entry.kind = match if a > 0 { number(&fields[..a]) } else { 1 } {
                    0 => NOT_USED,
                    1 => IN_FILE,
                    2 => IN_STREAM,
                    _ => 0,
                };
                entry.offset = number(&fields[a..a + b]) as i64;
                entry.generation = number(&fields[a + b..]) as u16;
                entry.number = (from + i) as i32;
            }
        });
        Some(())
    })
}

/// See `fz_cove_readers`.
unsafe extern "C" fn check_table(table: *const c_void, count: i32, file_size: i64) -> i32 {
    guard(|| {
        // SAFETY: the caller hands over a table of `count` entries, which nobody changes meanwhile.
        let table = unsafe { std::slice::from_raw_parts(table.cast::<Entry>(), usize::try_from(count).ok()?) };
        let is_fine = |entry: &Entry| match entry.kind {
            IN_FILE => entry.offset > 0 && entry.offset < file_size,
            IN_STREAM => entry.offset > 0 && usize::try_from(entry.offset).ok().and_then(|home| table.get(home)).is_some_and(|home| home.kind == IN_FILE),
            _ => true,
        };
        let parts = par::map(table.len().div_ceil(PART), |i| table[i * PART..table.len().min((i + 1) * PART)].iter().all(is_fine));
        parts.into_iter().all(|fine| fine).then_some(())
    })
}

/// See `fz_cove_readers`.
unsafe extern "C" fn find_page(
    data: *const u8,
    length: usize,
    tables: *const fz_cove_table,
    count: i32,
    objects: i32,
    start: i32,
    skip: i32,
    found: *mut fz_cove_found_page,
) -> i32 {
    guard(|| {
        let number = |n: i32| usize::try_from(n).ok();
        // SAFETY: the caller hands over all bytes of the file, and tables that nobody changes meanwhile.
        let (data, tables) = unsafe { (std::slice::from_raw_parts(data, length), std::slice::from_raw_parts(tables, number(count)?)) };
        let tables: Vec<(usize, &[Entry])> = tables
            .iter()
            // SAFETY: as above.
            .map(|t| Some((number(t.start)?, unsafe { std::slice::from_raw_parts(t.entries.cast::<Entry>(), number(t.count)?) })))
            .collect::<Option<_>>()?;
        let place = |i: usize| {
            let entry = tables.iter().find_map(|(start, entries)| entries.get(i.checked_sub(*start)?).filter(|e| e.kind != 0));
            match entry {
                Some(&Entry { kind: IN_FILE, offset, .. }) => usize::try_from(offset).map_or(tree::Place::Nowhere, tree::Place::At),
                Some(&Entry { kind: IN_STREAM, offset, .. }) => u32::try_from(offset).map_or(tree::Place::Nowhere, tree::Place::In),
                _ => tree::Place::Nowhere,
            }
        };
        let file = tree::File { data, objects: number(objects)?, place };
        let tree::Found { page, parent, index, holders } = file.find_page(u32::try_from(start).ok()?, u32::try_from(skip).ok()?)?;
        // SAFETY: a place for one result.
        unsafe { *found = fz_cove_found_page { page, parent, index: u32::try_from(index).ok()?, holders } };
        Some(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_repetitions_split_by_a_jump_compile_promptly() {
        let run = "1 add ".repeat(50_000);
        let source = format!("{{ dup 0 gt {{ {run}}} if {run}dup dup }}");
        let start = std::time::Instant::now();
        // SAFETY: one input, three outputs, and a pair of bounds per channel.
        unsafe {
            let range = [0.0, 110_000.0].repeat(3);
            let program = cove_ps4_compile_text(
                source.as_ptr().cast(),
                source.len(),
                1,
                3,
                [-1.0, 1.0].as_ptr(),
                range.as_ptr(),
            );
            assert!(!program.is_null());
            let mut colors = [[0.0; 3]; 2];
            for (input, color) in [-1.0, 1.0].iter().zip(&mut colors) {
                assert_eq!(
                    cove_ps4_eval_program_cpu(program, input, color.as_mut_ptr()),
                    1
                );
            }
            cove_ps4_free(program);
            assert!(start.elapsed().as_secs_f64() < 1.0);
            let cpu =
                Calculator::new(source.as_bytes(), &[(-1.0, 1.0)], &[(0.0, 110_000.0); 3]).unwrap();
            for (input, color) in [-1.0, 1.0].into_iter().zip(colors) {
                assert_eq!(color.map(f64::from).as_slice(), cpu.eval(&[input]).unwrap());
            }
        }
    }

    #[test]
    fn oversized_shader_leaves_the_pixel_for_the_cpu() {
        let run = "1 add ".repeat(6000);
        let source = format!("{{ pop dup 0 gt {{ {run}}} if {run}16384 div dup dup }}");
        // SAFETY: two inputs, three outputs and a single four-byte pixel.
        unsafe {
            let domain = [-1.0, 1.0, -1.0, 1.0];
            let range = [0.0, 1.0].repeat(3);
            let program = cove_ps4_compile_text(
                source.as_ptr().cast(),
                source.len(),
                2,
                3,
                domain.as_ptr(),
                range.as_ptr(),
            );
            assert!(!program.is_null());
            let mut stats = std::mem::zeroed();
            cove_ps4_get_stats(program, &mut stats);
            assert!(stats.inst_count > 10_000);
            let params = cove_metal_ps4_params_t {
                width: 1,
                height: 1,
                stride_bytes: 4,
                pix_format: COVE_PIX_RGBA8,
                inv_mat: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                ..std::mem::zeroed()
            };
            let mut pixel = [42; 4];
            let result =
                cove_metal_eval_ps4_shading(program, &raw const params, pixel.as_mut_ptr());
            cove_ps4_free(program);
            assert_eq!(result, 0);
            assert_eq!(pixel, [42; 4]);
        }
        let domain = [(-1.0, 1.0); 2];
        let cpu = Calculator::new(source.as_bytes(), &domain, &[(0.0, 1.0); 3]).unwrap();
        let expected = cpu.eval(&[0.5, 0.5]).unwrap();
        let shading = Shading {
            geometry: Geometry::Plane {
                domain,
                matrix: Matrix::IDENTITY,
            },
            function: Function::Calculator(Box::new(cpu)),
        };
        let painted = shading.paint(&Matrix::IDENTITY, 1, 1).unwrap();
        assert_eq!(painted.inside, [true]);
        assert_eq!(
            painted
                .values
                .iter()
                .copied()
                .map(f64::from)
                .collect::<Vec<_>>(),
            expected
        );
    }

    const COUNT: usize = 2 * PART + 77;

    /// The entries behind some that are set already, from a cross-reference stream that is not packed.
    fn read(rows: &[u8], widths: [i32; 3], set: usize) -> Option<Vec<Entry>> {
        let empty = |i: usize| Entry { kind: if i < set { IN_FILE } else { 0 }, marked: 0, generation: 0, number: 0, offset: 0, stream_offset: 0, pointers: [0; 2] };
        let mut table: Vec<Entry> = (0..COUNT).map(empty).collect();
        // SAFETY: all lengths are right.
        let done = unsafe { read_table(rows.as_ptr(), rows.len(), 0, widths.as_ptr(), COUNT as i32, table.as_mut_ptr().cast()) };
        (done != 0).then_some(table)
    }

    fn check(table: &[Entry], file_size: i64) -> bool {
        // SAFETY: as above.
        unsafe { check_table(table.as_ptr().cast(), table.len() as i32, file_size) != 0 }
    }

    #[test]
    fn crowds_cover_as_much_as_exact_shapes() {
        const SIZE: usize = 48;
        let mut seed = 7u32;
        let mut random = |most: f64| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1u32 << 24) * most
        };
        // Needles in all directions, more of them to the right, and a square around half of them.
        let mut path = vec![(4.25, 30.5), (44.5, 30.5), (44.5, 44.25), (4.25, 44.25)];
        for i in 0..24_000 {
            let (x, y, angle) = (random(1.0).sqrt() * 60.0 - 6.0, random(60.0) - 6.0, random(7.0));
            let (long, thin) = (3.0 + random(9.0), if i % 2 == 0 { 0.002 } else { -0.003 });
            let ((dx, dy), (tx, ty)) = ((angle.cos() * long, angle.sin() * long), (-angle.sin() * thin, angle.cos() * thin));
            path.extend([(x, y), (x + dx, y + dy), (x + dx + tx, y + dy + ty), (x + tx, y + ty)]);
        }
        let lines: Vec<Line> = path.chunks(4).map(|points| Line { points: points.to_vec(), closed: true }).collect();
        for rule in [Rule::NonZero, Rule::EvenOdd] {
            // Without a graphics processor there is nothing to check.
            let parts = [lines[..9].to_vec(), lines[9..].to_vec()];
            let Some(crowd) = measure_crowd(&parts, rule, SIZE, SIZE) else { return };
            let again = measure_crowd(&parts, rule, SIZE, SIZE).unwrap();
            assert!(crowd == again, "repeated drawing changed the coverage for {rule:?}");
            let exact = coverage::fill(&lines, rule, Window { x: 0, y: 0, w: SIZE, h: SIZE }).unwrap();
            let off: Vec<f32> = crowd.iter().zip(&exact).map(|(a, b)| (a - b).abs()).collect();
            let (mean, most) = (off.iter().sum::<f32>() / off.len() as f32, off.iter().fold(0f32, |a, b| a.max(*b)));
            assert!(mean < 0.01 && most < 0.08, "{rule:?} {mean} {most}");
        }
    }

    #[test]
    fn large_tables_are_read_as_they_are_written() {
        let kinds = [1, 2, 0, 9];
        let rows: Vec<u8> = (0..COUNT).flat_map(|i| [kinds[i % 4], 1, (i >> 16) as u8, (i >> 8) as u8, i as u8, 2, i as u8]).collect();
        let table = read(&rows, [1, 4, 2], 3).unwrap();
        for (i, entry) in table.iter().enumerate() {
            let expected = if i < 3 { (IN_FILE, 0, 0, 0) } else { ([IN_FILE, IN_STREAM, NOT_USED, 0][i % 4], (1 << 24) + i as i64, 512 + (i % 256) as u16, i as i32) };
            assert_eq!((entry.kind, entry.offset, entry.generation, entry.number), expected, "{i}");
        }
        assert!(read(&rows[1..], [1, 4, 2], 0).is_none());
        assert!(read(&rows, [0, 0, 0], 0).is_none());
        assert!(read(&rows, [1, -1, 2], 0).is_none());
        // Without a field for the kind all are in the file.
        assert!(read(&rows, [0, 4, 2], 0).unwrap().iter().all(|e| e.kind == IN_FILE));
    }

    #[test]
    fn impossible_places_in_large_tables_are_noticed() {
        let table = |at: usize, kind: u8, offset: u8| {
            // The first is not used, the second in the file, and the others in that one.
            let mut rows: Vec<u8> = (0..COUNT).flat_map(|i| [i.min(2) as u8, 1]).collect();
            rows[2 * at..2 * at + 2].copy_from_slice(&[kind, offset]);
            read(&rows, [1, 1, 0], 0).unwrap()
        };
        let last = COUNT - 1;
        assert!(check(&table(last, 1, 99), 100));
        assert!(!check(&table(last, 1, 100), 100));
        assert!(!check(&table(last, 1, 0), 100));
        assert!(!check(&table(last, 2, 0), 100));
        assert!(!check(&table(last, 2, 7), 100));
        assert!(!check(&table(1, 0, 1), 100));
    }
}

#[cfg(target_arch = "aarch64")]
#[test]
fn premultiplied_ink_rounds_and_saturates_at_full_intensity() {
    unsafe extern "C" {
        fn fz_cove_unpremultiply(sample: u32, alpha: u32) -> u16;
    }
    for alpha in 1..=255 {
        for sample in 0..=255 {
            let expected = (65535.0 * f64::from(sample) / f64::from(alpha)).round() as u16;
            // SAFETY: the color converter takes two bytes widened to unsigned ints.
            assert_eq!(unsafe { fz_cove_unpremultiply(sample, alpha) }, expected, "{sample}/{alpha}");
        }
    }
}
