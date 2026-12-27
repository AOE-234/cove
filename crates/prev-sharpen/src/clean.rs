//! Take out what sharpening would otherwise make worse.
use crate::look::Screen;
use crate::plane::{Plane, step};

pub(crate) struct Dots {
    /// 1 inside a screened picture, 0 on ordinary print.
    pub mask: Plane,
    /// The dots themselves, to subtract.
    pub pattern: Plane,
}

/// Follow each wave of the screen across the picture. Letters contain a
/// little of the same waves, so a screened area must also be wide.
pub(crate) fn dots(p: &Plane, screen: Screen) -> Dots {
    let period = screen.period();
    let rough = p.with(&p.blur(3.), |a, b| a - b);
    let mut pattern = Plane::new(p.w, p.h, vec![0.; p.v.len()]);
    let mut strength: Option<Plane> = None;
    for (i, (fx, fy)) in screen.waves().enumerate() {
        let turn = |x: usize, y: usize| {
            // Work out whole turns first: large pages lose no precision.
            let t = f64::from(fx) * x as f64 + f64::from(fy) * y as f64;
            (t.fract() as f32 * std::f32::consts::TAU).sin_cos()
        };
        let part = |cos: bool| {
            Plane::from_rows(p.w, p.h, |y, out| {
                for (x, (o, &v)) in out.iter_mut().zip(rough.row(y)).enumerate() {
                    let (s, c) = turn(x, y);
                    *o = v * if cos { c } else { -s };
                }
            })
            .blur(0.85 * period)
        };
        let (re, im) = (part(true), part(false));
        pattern = Plane::from_rows(p.w, p.h, |y, out| {
            for (x, o) in out.iter_mut().enumerate() {
                let (s, c) = turn(x, y);
                let i = y * p.w + x;
                *o = pattern.v[i] + 2. * (re.v[i] * c - im.v[i] * s);
            }
        });
        if i < 2 {
            let size = re.with(&im, f32::hypot);
            strength = Some(match strength {
                Some(other) => size.with(&other, f32::min),
                None => size,
            });
        }
    }
    let found = strength.map_or_else(
        || Plane::new(p.w, p.h, vec![0.; p.v.len()]),
        |s| s.map(|v| f32::from(v > 0.018)),
    );
    let heart = found
        .blur(1.6 * period)
        .map(|v| f32::from(v > 0.62))
        .lightest((1.8 * period) as usize);
    let mask = found
        .blur(0.5 * period)
        .with(&heart, |near, heart| f32::from(near > 0.3) * heart)
        .blur(0.9);
    Dots { mask, pattern }
}

/// 1 where print sits on quiet paper, 0 in the texture of a photograph.
pub(crate) fn print(p: &Plane, grain: f32) -> Plane {
    let soft = p.blur(0.7);
    let limit = (2.5 * grain).max(0.022);
    soft.lightest(1)
        .with(&soft.darkest(1), |a, b| f32::from(a - b < limit))
        .mean(12)
        .map(|share| step(share, 0.12, 0.4))
        .blur(4.)
}

/// Even out strokes along their own direction, never across it. Corners,
/// dots and texture have no single direction and stay as they are.
pub(crate) fn along(p: &Plane, scale: usize) -> Plane {
    let (w, h) = (p.w, p.h);
    let slope = |f: fn(f32, f32) -> f32| {
        Plane::from_rows(w, h, |y, out| {
            let (up, here, down) = (
                p.row(y.saturating_sub(1)),
                p.row(y),
                p.row((y + 1).min(h - 1)),
            );
            for (x, o) in out.iter_mut().enumerate() {
                let across = here[(x + 1).min(w - 1)] - here[x.saturating_sub(1)];
                *o = f(across, down[x] - up[x]);
            }
        })
        .blur(0.8 * scale as f32)
    };
    let (xx, yy, xy) = (
        slope(|a, _| a * a),
        slope(|_, b| b * b),
        slope(|a, b| a * b),
    );
    Plane::from_rows(w, h, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let i = y * w + x;
            *o = p.v[i];
            let (a, b, c) = (xx.v[i], yy.v[i], xy.v[i]);
            let spread = (a - b).hypot(2. * c);
            let sure = step(spread / (a + b + 2e-4), 0.35, 0.85);
            let r = 2 * scale;
            if sure <= 0. || x < r || y < r || x + r + 1 >= w || y + r + 1 >= h {
                continue;
            }
            // The direction in which brightness changes least.
            let (dx, dy) = ((0.5 - 0.5 * (a - b) / spread).max(0.).sqrt(), {
                let dy = (0.5 + 0.5 * (a - b) / spread).max(0.).sqrt();
                if c > 0. { -dy } else { dy }
            });
            let at = |t: f32| {
                let (fx, fy) = (x as f32 + dx * t, y as f32 + dy * t);
                let (ix, iy) = (fx as usize, fy as usize);
                let (tx, ty) = (fx - ix as f32, fy - iy as f32);
                let j = iy * w + ix;
                let row = |j: usize| p.v[j] + (p.v[j + 1] - p.v[j]) * tx;
                row(j) + (row(j + w) - row(j)) * ty
            };
            let s = 0.5 * scale as f32;
            let near = at(s) + at(-s);
            let far = at(2. * s) + at(-2. * s);
            let smooth = 0.28 * p.v[i] + 0.24 * near + 0.12 * far;
            *o += (smooth - *o) * sure;
        }
    })
}
