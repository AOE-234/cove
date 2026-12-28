//! Forms and patterns that are taken down as a scene. `BLENDS` is in the order
//! of MuPDF's `FZ_BLEND_` numbers.

use super::*;

pub(super) unsafe extern "C" fn new_scene() -> *mut fz_cove_scene {
    Box::into_raw(Box::<Recorder>::default()).cast()
}

pub(super) unsafe extern "C" fn drop_scene(scene: *mut fz_cove_scene) {
    // SAFETY: made by `new_scene`, and dropped once.
    drop(unsafe { Box::from_raw(scene.cast::<Recorder>()) });
}

/// A number for the C code, or `none` after a failure.
pub(super) fn answer<T>(none: T, f: impl FnOnce() -> Option<T>) -> T {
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

pub(super) fn rule(number: f64) -> Option<Rule> {
    match number as i32 {
        1 => Some(Rule::NonZero),
        2 => Some(Rule::EvenOdd),
        _ => None,
    }
}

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

pub(super) unsafe extern "C" fn scene_step(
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

pub(super) unsafe extern "C" fn scene_shading(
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
                function: Function::Calculator(Box::new(
                    unsafe { Written::copy(s.function) }?.compile()?,
                )),
            }
        };
        i32::try_from(r.add_shading(shading)).ok()
    })
}

pub(super) unsafe extern "C" fn scene_work(scene: *const fz_cove_scene, form: i32) -> f64 {
    answer(0.0, || {
        // SAFETY: `pdf-cove-scene.c` passes the scene it made.
        let r = unsafe { &*scene.cast::<Recorder>() };
        Some(r.work(usize::try_from(form).ok()?))
    })
}

pub(super) unsafe extern "C" fn scene_draw(
    scene: *mut fz_cove_scene,
    form: i32,
    to_pixels: *const f64,
    w: i32,
    h: i32,
    rgba: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-scene.c` passes the scene it made, six numbers, and the samples of a picture of `w` x `h` pixels.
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
