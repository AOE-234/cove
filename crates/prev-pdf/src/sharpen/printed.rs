//! Local stroke reconstruction for antialiased line art on transparent
//! or colored backgrounds. Continuous guides avoid a visible pixel grid
//! when interpolating from the original image onto the finer estimate.
use super::{Cubic, ink};

#[derive(Clone, Copy, Default)]
pub(super) struct Detail {
    print: f32,
    stroke: f32,
    paper: f32,
    peak: f32,
    paper_color: [f32; 3],
    ink_color: [f32; 3],
    axis: [f32; 2],
    crowding: f32,
    packed: f32,
    valley: f32,
}

impl Detail {
    fn interpolate(self, other: Self, t: f32) -> Self {
        let mix = |a, b| a + (b - a) * t;
        Self {
            print: mix(self.print, other.print),
            stroke: mix(self.stroke, other.stroke),
            paper: mix(self.paper, other.paper),
            peak: mix(self.peak, other.peak),
            paper_color: std::array::from_fn(|i| mix(self.paper_color[i], other.paper_color[i])),
            ink_color: std::array::from_fn(|i| mix(self.ink_color[i], other.ink_color[i])),
            axis: std::array::from_fn(|i| mix(self.axis[i], other.axis[i])),
            crowding: mix(self.crowding, other.crowding),
            packed: mix(self.packed, other.packed),
            valley: mix(self.valley, other.valley),
        }
    }

    pub(super) fn sample(grid: &[Detail], w: usize, x: Cubic, y: Cubic) -> Self {
        let row = |i| {
            let p = &grid[i * w..];
            p[x.indices[1]].interpolate(p[x.indices[2]], x.t)
        };
        row(y.indices[1]).interpolate(row(y.indices[2]), y.t)
    }
}

/// Local, because a single figure can contain a photograph, a plot and
/// small labels. Printed lines have a quiet surround and return to paper
/// on both sides. A photo has many unrelated gradients. A solid fill has
/// a quiet surround but no ridge. Use a summed-area table for the former
/// and inspect opposite samples across each possible stroke for the latter.
pub(super) fn guide<const N: usize>(
    pixels: &[[u8; N]],
    measured: &[f32],
    bounds: &[[f32; 2]],
    w: usize,
) -> Vec<Detail> {
    let h = bounds.len() / w;
    let pitch = w + 1;
    let mut flat = vec![0u32; (h + 1) * pitch];
    let mut ridges = vec![0f32; w * h];
    for y in 0..h {
        let mut count = 0;
        for x in 0..w {
            let i = y * w + x;
            let [lo, hi] = bounds[i];
            // Narrow gaps between plot traces need not contain a whole
            // 3×3 blank square. Near-white samples count as paper too.
            count += u32::from(hi - lo < 6. || measured[i] < 7.);
            flat[(y + 1) * pitch + x + 1] = flat[y * pitch + x + 1] + count;
            if x >= 2 && y >= 2 && x + 2 < w && y + 2 < h && hi - lo > 8. {
                let mut prominence = 0f32;
                for d in [2, 2 * w, 2 * w + 2, 2 * w - 2] {
                    let outside = measured[i - d].max(measured[i + d]);
                    prominence = prominence.max(measured[i] - outside);
                }
                ridges[i] = ((prominence - 14.) / 40.).clamp(0., 1.);
            }
        }
    }
    let mut out = vec![Detail::default(); w * h];
    for (i, info) in out.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let (x0, x1) = (x.saturating_sub(8), (x + 9).min(w));
        let (y0, y1) = (y.saturating_sub(8), (y + 9).min(h));
        let a = flat[y1 * pitch + x1] - flat[y0 * pitch + x1];
        let b = flat[y1 * pitch + x0] - flat[y0 * pitch + x0];
        let fraction = (a - b) as f32 / ((x1 - x0) * (y1 - y0)) as f32;
        info.print = if N == 1 {
            1.
        } else {
            ((fraction - 0.02) * 5.0).clamp(0., 1.)
        };
        let (mut dark, mut light) = (i, i);
        let (mut xx, mut yy, mut xy) = (0f32, 0f32, 0f32);
        let mut total_ink = 0f32;
        let mut n = 0f32;
        if info.print > 0. {
            for row in y.saturating_sub(2)..=(y + 2).min(h - 1) {
                for col in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                    let j = row * w + col;
                    info.stroke = info.stroke.max(ridges[j]);
                    total_ink += measured[j];
                    n += 1.;
                    if measured[j] > measured[dark] {
                        dark = j;
                    }
                    if measured[j] < measured[light] {
                        light = j;
                    }
                    if col > 0 && col + 1 < w && row > 0 && row + 1 < h {
                        let weight = 1. / (1. + (col).abs_diff(x) as f32 + row.abs_diff(y) as f32);
                        let dx = measured[j + 1] - measured[j - 1];
                        let dy = measured[j + w] - measured[j - w];
                        xx += weight * dx * dx;
                        yy += weight * dy * dy;
                        xy += weight * dx * dy;
                    }
                }
            }
        }
        info.peak = ink(&pixels[dark]);
        info.paper = ink(&pixels[light]);
        let fill = (total_ink / n.max(1.) - info.paper) / (info.peak - info.paper).max(1.);
        info.crowding = ((fill - 0.26) * 3.5).clamp(0., 1.);
        // Store twice the angle so that opposite directions interpolate
        // continuously. Length is stroke coherence, near zero at corners.
        let total = xx + yy + 250.;
        info.axis = [(yy - xx) / total, -2. * xy / total];
        if N == 3 {
            info.paper_color = std::array::from_fn(|k| f32::from(pixels[light][k]));
            info.ink_color = std::array::from_fn(|k| f32::from(pixels[dark][k]));
        }
        info.stroke *= info.print * ((100. - info.paper) / 55.).clamp(0., 1.);
        if N == 3 && info.print > 0. && info.axis[0] < -0.18 && info.peak - info.paper > 70. {
            info.valley = valley(pixels, w, i) * info.print;
        }
        if N == 3 && info.stroke > 0. && info.peak - info.paper < 160. {
            info.packed = small_print(measured, w, x, y, info.paper);
        }
    }
    out
}

/// A shallow dip between close vertical traces can disappear in the
/// inverse filter, even before the ink response is applied. Look for one
/// or two lighter samples bracketed by darker walls in the original.
/// Require a repeated dip along the trace to reject isolated noise.
fn valley<const N: usize>(pixels: &[[u8; N]], w: usize, i: usize) -> f32 {
    let x = i % w;
    if x < 2 || x + 2 >= w || i < w || i + w >= pixels.len() {
        return 0.;
    }
    let dip = |j: usize| {
        let at = |k: usize| ink(&pixels[k]);
        let center = at(j);
        let left = at(j - 1);
        let right = at(j + 1);
        let depth = (left.min(right) - center)
            .max(at(j - 2).min(right) - left.max(center))
            .max(left.min(at(j + 2)) - right.max(center));
        let curvature = left + right - 2. * center;
        (depth * 0.6).clamp(0., 1.) * (curvature / 14.).clamp(0., 1.)
    };
    let here = dip(i);
    if here == 0. {
        return 0.;
    }
    here.min(dip(i - w).max(dip(i + w)))
}

/// A few crowded, low-coverage strokes can encode an entire subscript.
/// Estimate the thickness of a run of print along its shorter axis using
/// the effective number of occupied rows or columns (sum² / sum of squares).
/// A single line or a curve with plenty of room needs no protection.
fn small_print(ink: &[f32], w: usize, x: usize, y: usize, paper: f32) -> f32 {
    let (x0, x1) = (x.saturating_sub(5), (x + 6).min(w));
    let (y0, y1) = (y.saturating_sub(5), (y + 6).min(ink.len() / w));
    let mut columns = [0f32; 11];
    let mut total = 0.;
    let mut rows2 = 0.;
    for row in y0..y1 {
        let mut count = 0.;
        for (&amount, col) in ink[row * w + x0..row * w + x1].iter().zip(&mut columns) {
            let coverage = ((amount - paper - 8.) / 45.).clamp(0., 1.);
            count += coverage;
            *col += coverage;
        }
        total += count;
        rows2 += count * count;
    }
    let cols2 = columns.iter().map(|v| v * v).sum::<f32>();
    let height = total * total / rows2.max(cols2).max(1.);
    let width = total * total / rows2.min(cols2).max(1.);
    let density = total / ((x1 - x0) * (y1 - y0)) as f32;
    ((density - 0.17) * 10.).clamp(0., 1.)
        * ((6.85 - height) * 1.15).clamp(0., 1.)
        * ((width - 6.) * 0.5).clamp(0., 1.)
}

/// A smooth coverage response. The toe removes the low-density skirt
/// while the shoulder evens out fractional sample peaks on thin strokes.
fn coverage(v: f32, contrast: f32, crowding: f32, strong: bool) -> f32 {
    let t = (v / 255.).clamp(0., 1.);
    let gap = 1. - t;
    let k = if strong { 0.055 } else { 0.087 } * (0.70 + ((contrast - 95.) / 54.).clamp(0., 2.5))
        + 0.22 * crowding;
    255. * t * t / (t * t + k * gap * gap)
}

/// Two bilinear samples on the stroke's local tangent even out the
/// subpixel phase of diagonals. Skip dots, junctions and weak directions.
fn along_line(data: &[f32], w: usize, j: usize, s: usize, axis: [f32; 2], v: f32) -> f32 {
    let [u, t] = axis;
    let len = (u * u + t * t).sqrt();
    if len <= 0.38 {
        return v;
    }
    let dx = ((0.5 + 0.5 * u / len).max(0.)).sqrt();
    let dy = ((0.5 - 0.5 * u / len).max(0.)).sqrt().copysign(t);
    let at = |step: f32| {
        let x = dx * step;
        let y = dy * step;
        let top = (j as isize + x.floor() as isize + y.floor() as isize * w as isize) as usize;
        let mix = |i| data[i] + (data[i + 1] - data[i]) * (x - x.floor());
        mix(top) + (mix(top + w) - mix(top)) * (y - y.floor())
    };
    let a = 0.73 * s as f32;
    let smooth = (at(a) + at(-a)) * 0.5;
    v + (smooth - v) * ((len - 0.38) * 1.16).min(0.62)
}

impl Detail {
    pub(super) fn plain(lo: f32, hi: f32) -> Self {
        Self {
            print: 1.,
            peak: hi,
            paper: lo,
            ..Self::default()
        }
    }
    pub(super) fn smooth(&self, values: &[f32], w: usize, i: usize, s: usize, v: f32) -> f32 {
        if self.stroke > 0. {
            along_line(values, w, i, s, self.axis, v)
        } else {
            v
        }
    }
    pub(super) fn opacity(&self, [lo, hi]: [f32; 2], base: f32, v: f32, strong: bool) -> u8 {
        let contrast = self.peak - self.paper;
        // A hairline may be split between two low-coverage pixels.
        // Its integrated opacity is evidence, even without an opaque core.
        let ceiling = (hi * (1. + ((12. - lo) / 8.).clamp(0., 1.) + 1.5 * self.stroke)).min(255.);
        // Keep the ink weight of thin antialiased strokes as their
        // centers contract. Do not darken uniformly translucent fills.
        let density = if strong { 0.54 } else { 0.32 };
        let core = v + density * v * (1. - v / 255.) * ((hi - lo) / 80.).min(1.);
        let detail_contrast = 0.84 * contrast + 0.16 * base;
        let response = coverage(v, detail_contrast, self.crowding * 0.14, strong);
        let core = core + (response - core) * self.stroke * 0.92;
        core.clamp(lo, ceiling).round() as u8
    }
    pub(super) fn color<const N: usize>(
        &self,
        [lo, hi]: [f32; 2],
        pixel: &[u8; N],
        v: f32,
        strong: bool,
        sigma: f32,
        enlarged: bool,
    ) -> [u8; N] {
        let base = ink(pixel);
        let contrast = self.peak - self.paper;
        // A broad defocus needs more contrast than a single-pixel
        // edge. Compensate for the final reduction to screen size
        // without taking highlights past the local paper color.
        let gain = if enlarged {
            1. + ((sigma - 0.80) * 8.).clamp(0., 1.1)
        } else {
            1.
        };
        let photo = if strong { 0.65 } else { 0.49 };
        let amount = ((hi - lo - 3.) / 18.).clamp(0., 1.) * (photo + self.print * (gain - photo));
        // A faint inverse lobe in a letter's counter can sit inside
        // the 3×3 envelope. Require support in the interpolated sample
        // before darkening clean paper or brightening a solid stroke.
        let delta =
            ((base - v) * amount).clamp(-1.6 * (base - lo).max(0.), 1.6 * (hi - base).max(0.));
        let shift = delta.round() as i16;
        let min_shift = ((base - hi).ceil() as i16).max(-i16::from(*pixel.iter().min().unwrap()));
        let max_shift =
            ((base - lo).floor() as i16).min(255 - i16::from(*pixel.iter().max().unwrap()));
        let shift = if min_shift <= max_shift {
            shift.clamp(min_shift, max_shift)
        } else {
            0
        };
        let simple = pixel.map(|v| (i16::from(v) + shift) as u8);
        // Limit ink in a measured valley after both reconstruction and
        // coverage. Interpolate its support on the fine grid so the sides
        // stay sharp and the opening follows the surrounding paper color.
        let preserve = |color: [u8; N]| {
            if self.valley <= 0. {
                return color;
            }
            let limit = (base - self.paper).max(0.) * 0.60;
            let amount = self.valley * (1. - limit / (ink(&color) - self.paper).max(1.)).max(0.);
            std::array::from_fn(|k| {
                let value = f32::from(color[k]);
                (value + amount * (self.paper_color[k] - value)).round() as u8
            })
        };
        if self.stroke <= 0. || contrast < 10. {
            return preserve(simple);
        }

        // In a printed diagram, ink is a coverage layer over the
        // surrounding paper. Restore it as such, so partially covered
        // red and blue letters do not leave a colored cloud behind.
        let chroma = self.ink_color.into_iter().fold(0f32, f32::max)
            - self.ink_color.into_iter().fold(255f32, f32::min);
        let neutral = ((56. - chroma) / 37.).clamp(0., 1.);
        let raw = (base - self.paper).max(0.);
        let adjusted = (v - self.paper) + (v - base) * self.crowding * 0.35;
        let density = coverage(adjusted, contrast, self.crowding, strong).min(raw * 3.0);
        // Dark lines can be too thin for any sample to reach the
        // foreground. Extrapolate neutral ink only. Preserve saturated hues.
        let headroom = if strong { 1.19 } else { 0.96 };
        let target = (density.max(lo - self.paper) / contrast).clamp(0., 1. + headroom * neutral);
        let t = raw / contrast;
        let mut error = 0f32;
        for (c, &value) in pixel.iter().enumerate() {
            let expected = self.paper_color[c] + t * (self.ink_color[c] - self.paper_color[c]);
            error = error.max((f32::from(value) - expected).abs());
        }
        let support = self.stroke * ((73. - error) / 40.).clamp(0., 1.);
        let weight = support * (0.93 - neutral * 0.19);

        // A tiny stroke that changes direction in a handful of samples
        // has no reliable direction for extrapolation. Keep intermediate
        // coverage in crowded low-contrast print, especially punctuation.
        let [u, t] = self.axis;
        let crossing = ((0.93 - (u * u + t * t).sqrt()) * 4.4).clamp(0., 1.);
        let compact =
            ((160. - contrast) / 44.).clamp(0., 1.) * self.packed * crossing * support * neutral;
        let partial =
            (raw + (v - base) * if strong { 0.20 } else { 0.1 } - 0.035 * contrast).max(0.);
        let coverage = ((if strong { 1.54 } else { 1.42 }) * partial / (255. - self.paper)).min(1.);
        let blended = std::array::from_fn(|c| {
            let f = self.ink_color[c] * (1. - neutral * 0.86) + (255. - self.peak) * neutral * 0.86;
            let proposed = (self.paper_color[c] + target.min(1.) * (f - self.paper_color[c])
                - (target - 1.).max(0.) * contrast)
                .max(0.);
            let original = f32::from(simple[c]);
            let sharpened = original + (proposed - original) * weight;
            let small = self.paper_color[c] * (1. - coverage);
            (sharpened + compact * (small - sharpened)).round() as u8
        });
        // Keep the bright side within the observed paper, including
        // rounding at transitions between two differently colored fills.
        if ink(&blended) < lo - 0.5 {
            preserve(simple)
        } else {
            preserve(blended)
        }
    }
}
