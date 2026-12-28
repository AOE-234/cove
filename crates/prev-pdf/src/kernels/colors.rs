//! Shadings, images and piles of opaque shapes. A long function takes as long
//! to compile as the quick way takes to draw, so both are done at once. Pixels
//! that differ by `ODD` from one beside them get a second look.

use super::*;

/// Gray or RGB colors as opaque pixels; those outside the mark stay clear.
pub(super) fn write_painted(painted: &Painted, rgba: &mut [u8]) -> Option<()> {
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

pub(super) unsafe extern "C" fn shade(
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
        let (drawn, calculator) = std::thread::scope(|scope| {
            let compiling = std::thread::Builder::new()
                .spawn_scoped(scope, move || function.compile())
                .ok()?;
            // SAFETY: C draws to the picture before it returns, on this thread.
            let drawn = quick.is_some_and(|quick| unsafe { quick(arg) } != 0);
            Some((drawn, compiling.join().ok().flatten()))
        })?;
        // SAFETY: the samples of a picture of `w` x `h` pixels, which nothing else uses now.
        let rgba = unsafe { std::slice::from_raw_parts_mut(rgba, w * h * 4) };
        let odd = if drawn {
            standing_out(rgba.as_chunks().0, w, ODD)
        } else {
            None
        };
        if drawn && odd.as_ref().is_none_or(Vec::is_empty) {
            return Some(());
        }
        let Some(calculator) = calculator else {
            return drawn.then_some(());
        };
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

const ODD: u8 = 48;

pub(super) unsafe extern "C" fn image(
    image: *const fz_cove_image,
    w: i32,
    h: i32,
    rgba: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove.c` passes a whole image, a pair of numbers for each of its components, and the samples of a picture of `w` x `h` pixels.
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

/// The function of a calculator shading, as it is written.
pub(super) struct Written {
    pub(super) source: Vec<u8>,
    pub(super) domain: Vec<(f64, f64)>,
    pub(super) range: Vec<(f64, f64)>,
}

impl Written {
    /// # Safety
    /// `function` must point to a function whose source has the length it says.
    pub(super) unsafe fn copy(function: *const fz_cove_function) -> Option<Self> {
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

    pub(super) fn compile(&self) -> Option<Calculator> {
        Calculator::new(&self.source, &self.domain, &self.range)
    }
}

const SAMPLES: usize = 256;

/// An axial or radial shading.
///
/// # Safety
/// Its samples must be as many as it says.
pub(super) unsafe fn gradient(s: &fz_cove_shading) -> Option<Shading> {
    let (n, stride) = (
        usize::try_from(s.outputs).ok()?,
        usize::try_from(s.stride).ok()?,
    );
    // SAFETY: the samples of a shading lie `stride` apart.
    let samples = unsafe { std::slice::from_raw_parts(s.samples, SAMPLES * stride) };
    let function = Function::Sampled {
        domain: (0.0, 1.0),
        encode: (0.0, (SAMPLES - 1) as f64),
        samples: (0..n)
            .map(|i| {
                samples
                    .chunks_exact(stride)
                    .map(|c| f64::from(c[i]))
                    .collect()
            })
            .collect(),
        range: vec![(0.0, 1.0); n],
    };
    let (v, domain, extend) = (s.numbers, (0.0, 1.0), (s.extend[0] != 0, s.extend[1] != 0));
    let geometry = if s.type_ == 2 {
        Geometry::Axis {
            from: (v[0], v[1]),
            to: (v[3], v[4]),
            domain,
            extend,
        }
    } else {
        Geometry::Circles {
            from: (v[0], v[1], v[2]),
            to: (v[3], v[4], v[5]),
            domain,
            extend,
        }
    };
    Some(Shading { geometry, function })
}

pub(super) unsafe extern "C" fn pile(
    sheets: *const fz_cove_sheet,
    count: i32,
    top: *const fz_cove_top,
    w: i32,
    h: i32,
    rgba: *mut u8,
) -> i32 {
    guard(|| {
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        // SAFETY: `pdf-cove-exact.c` passes `count` sheets with whole paths, what is on top, and the samples of a picture of `w` x `h` pixels.
        let (sheets, top, rgba) = unsafe {
            let sheets = std::slice::from_raw_parts(sheets, usize::try_from(count).ok()?);
            (
                sheets,
                &*top,
                std::slice::from_raw_parts_mut(rgba, w * h * 4),
            )
        };
        let read = |s: &fz_cove_sheet| {
            Some(Sheet {
                // SAFETY: the same.
                lines: flatten(
                    &unsafe { segments(&raw const s.path) }?,
                    &Matrix::IDENTITY,
                    TOLERANCE,
                )?,
                rule: if s.even_odd == 0 {
                    Rule::NonZero
                } else {
                    Rule::EvenOdd
                },
                colour: (s.clip == 0).then_some([s.color[0], s.color[1], s.color[2], 1.0]),
            })
        };
        let mut sheets = sheets.iter().map(read).collect::<Option<Vec<_>>>()?;
        let window = Window { x: 0, y: 0, w, h };
        let pixels = rgba.as_chunks_mut::<4>().0;
        // SAFETY: a shading, if there is one, comes with its samples.
        let painted = match unsafe { top.shading.as_ref() } {
            Some(shading) => {
                Some(unsafe { gradient(shading) }?.paint(&matrix(&top.to_pixels), w, h)?)
            }
            None if top.rgba.is_null() => {
                let shown = pile::pile(&sheets, [0.0; 4], window)?;
                pixels
                    .iter_mut()
                    .zip(shown)
                    .for_each(|(to, from)| *to = pixel(from));
                return Some(());
            }
            None => None,
        };
        // SAFETY: the finished pixels fill their place.
        let finished = |_| unsafe {
            let at = top.place;
            let pixels = std::slice::from_raw_parts(
                top.rgba.cast::<[u8; 4]>(),
                (at.x1 - at.x0) as usize * (at.y1 - at.y0) as usize,
            );
            (pixels, [at.x0, at.y0, at.x1, at.y1].map(|v| v as isize))
        };
        let finished = painted.is_none().then_some(()).map(finished);
        let over = |i: usize| match &painted {
            Some(p) if !p.inside[i] => [0.0; 4],
            Some(p) => {
                let v = &p.values[i * p.outputs..][..p.outputs];
                [v[0], v[v.len() / 2], v[v.len() - 1], 1.0]
            }
            None => {
                let Some((finished, [x0, y0, x1, y1])) = finished else {
                    return [0.0; 4];
                };
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                if x < x0 || x >= x1 || y < y0 || y >= y1 {
                    return [0.0; 4];
                }
                finished[((y - y0) * (x1 - x0) + x - x0) as usize].map(|v| f32::from(v) / 255.0)
            }
        };
        let below = if sheets.iter().any(|s| s.colour.is_some()) {
            Some(pile::pile(&sheets, [0.0; 4], window)?)
        } else {
            None
        };
        sheets.retain(|s| s.colour.is_none());
        let clips = if sheets.is_empty() {
            None
        } else {
            Some(pile::pile(&sheets, [1.0; 4], window)?)
        };
        par::chunks_mut(
            pixels,
            w * 16,
            || (),
            |(), part, pixels| {
                for (i, to) in (part * w * 16..).zip(pixels) {
                    let (over, share) = (over(i), clips.as_ref().map_or(1.0, |clips| clips[i][3]));
                    let below = below.as_ref().map_or([0.0; 4], |below| below[i]);
                    *to = pixel(std::array::from_fn(|k| {
                        over[k] * share + below[k] * (1.0 - over[3])
                    }));
                }
            },
        );
        Some(())
    })
}
