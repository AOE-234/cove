//! How light and how dark each pixel may become. The background side is held
//! close to what the picture shows. The ink side is loose, because a blurred
//! thin line is much paler than the line was.
use crate::plane::{Plane, step};

pub(crate) struct Limits {
    pub low: Plane,
    pub high: Plane,
    /// 1 on a light background, -1 on a dark one.
    pub side: Plane,
}

pub(crate) fn limits(p: &Plane, sigma: f32, uneven: f32) -> Limits {
    let loose = (0.6 + 1.5 * sigma).clamp(1.3, 5.);
    let r = (3. * sigma + 7.) as usize;
    let soft = p.blur(0.8);
    let light = soft.lightest(r).mean(r);
    let dark = soft.darkest(r).mean(r);
    let mean = p.mean(2 * r);
    let side = Plane::from_rows(p.w, p.h, |y, out| {
        for (((o, &m), &l), &d) in
            (out.iter_mut().zip(mean.row(y)).zip(light.row(y))).zip(dark.row(y))
        {
            *o = (((m - d) / (l - d).max(1e-4) - 0.5) * 3.).clamp(-1., 1.);
        }
    });
    let limit = |up: bool| {
        Plane::from_rows(p.w, p.h, |y, out| {
            for (((o, &t), &l), &d) in
                (out.iter_mut().zip(side.row(y)).zip(light.row(y))).zip(dark.row(y))
            {
                let span = (l - d).max(1e-4);
                let give = |t: f32| 0.02 + (loose - 1.) * t.max(0.);
                *o = if up {
                    (l + give(-t) * span + 0.5 * uneven).min(1.)
                } else {
                    (d - give(t) * span - 0.5 * uneven).max(0.)
                };
            }
        })
    };
    Limits {
        low: limit(false),
        high: limit(true),
        side,
    }
}

/// The tone of the bare paper, or of a dark slide, under the ink: fill in
/// every mark narrower than `2r`.
pub(crate) fn ground(p: &Plane, side: &Plane, r: usize) -> Plane {
    let soft = p.blur(1.);
    let wide = 0.6 * r as f32;
    let paper = soft.lightest(r).darkest(r).blur(wide);
    let slate = soft.darkest(r).lightest(r).blur(wide);
    let side = side.blur(r as f32);
    Plane::from_rows(p.w, p.h, |y, out| {
        for (((o, &t), &a), &b) in
            (out.iter_mut().zip(side.row(y)).zip(paper.row(y))).zip(slate.row(y))
        {
            let t = step(t, -0.3, 0.3);
            *o = t * a + (1. - t) * b;
        }
    })
}

/// The mean of what lies near that tone, not its brightest grain.
pub(crate) fn level(p: &Plane, ground: &Plane, uneven: f32) -> Plane {
    let mut tone = ground.clone();
    for reach in [6., 3.5] {
        let reach = reach * uneven + 0.008;
        let near = p.with(&tone, |v, b| (-((v - b) / reach).powi(2)).exp());
        let sum = p.with(&near, |v, k| v * k).blur(5.);
        let count = near.blur(5.);
        tone = Plane::from_rows(p.w, p.h, |y, out| {
            for (((o, &s), &n), &b) in
                (out.iter_mut().zip(sum.row(y)).zip(count.row(y))).zip(tone.row(y))
            {
                *o = (s + 1e-3 * b) / (n + 1e-3);
            }
        });
    }
    tone
}
