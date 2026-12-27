//! Letters too small for their blur cannot be told apart for certain. There
//! the restored strokes run together into grey, and a guess can turn an "e"
//! into an "o". Go back to what the picture itself shows, only darker and a
//! little crisper, and leave the reading to the reader.
use crate::plane::{Plane, step};

/// `x` is restored, `first` the picture as it came, both at the finer size.
/// The rest is for each original pixel. `sigma` is the width of the blur.
pub(crate) fn trust(
    x: &Plane,
    first: &Plane,
    [ground, side, print]: [&Plane; 3],
    scale: usize,
    [sigma, grain]: [f32; 2],
) -> Plane {
    let fine = scale as f32;
    let r = ((sigma + 2.) * fine) as usize;
    let [ground, side, print] = [ground, side, print].map(|p| p.enlarged(scale));
    let depth = |p: &Plane| p.with(&ground, |v, g| (v - g).abs());
    let away = depth(x);
    let ink = away.blur(0.3 * fine).lightest(r).mean(r / 2);
    // Clear strokes are either ink or paper. Muddy ones are in between.
    let part = away.with(&ink, |a, k| (a / k.max(0.02)).min(1.));
    let whole = part.mean(r);
    let between = part.map(|p| 4. * p * (1. - p)).mean(r);
    // Grain would only be sharpened too, and makes any guess worse. So does a
    // wide blur: a faint side of a letter would vanish beside a dark one.
    let grainy = step(255. * grain, 1., 4.);
    let far = step(sigma, 1.4, 2.2);
    let crisp = (3. - 1.5 * far) * (1. - grainy);
    let around = first.blur(sigma.max(0.5) * fine);
    let crisper = first.with(&around, |v, m| v + crisp * (v - m));
    let deeper = ink.with(&depth(&crisper).lightest(r).mean(r / 2), |to, from| {
        (to / from.max(0.02)).clamp(1., 2. - grainy)
    });
    // Without finer pixels even a clear stroke has half-covered edges.
    let from = if scale == 1 { 1.2 } else { 0.8 } - 0.4 * grainy;
    let guess = Plane::from_rows(x.w, x.h, |y, out| {
        for (k, o) in out.iter_mut().enumerate() {
            let i = y * x.w + k;
            let muddy = step(between.v[i] / (whole.v[i] + 0.01), from, from + 0.5);
            // A line on its own is pale but plain to see.
            let crowded = step(whole.v[i], 0.12, 0.25);
            // Bare paper has nothing to read, only its grain.
            let drawn = step(ink.v[i], 0.03 + 4. * grain, 0.06 + 8. * grain);
            *o = muddy * crowded * drawn;
        }
    });
    // The first letter of a word has paper beside it, but is no surer.
    let guess = if far > 0. {
        let word = guess.lightest(2 * r).mean(r);
        guess.with(&word, |g, w| g + (w - g).max(0.) * far)
    } else {
        guess
    };
    let slack = 0.3 * grain;
    Plane::from_rows(x.w, x.h, |y, out| {
        for (k, o) in out.iter_mut().enumerate() {
            let i = y * x.w + k;
            let seen = 0.6 * far * (first.v[i] - ground.v[i]);
            let mut away = crisper.v[i] - ground.v[i];
            if away * seen.signum() < seen.abs() {
                away = seen;
            }
            away *= deeper.v[i];
            // Paper stays paper: no bright outline around a letter.
            if side.v[i] > 0.3 {
                away = away.min(slack);
            } else if side.v[i] < -0.3 {
                away = away.max(-slack);
            }
            let first = (ground.v[i] + away).clamp(0., 1.);
            *o = x.v[i] + (first - x.v[i]) * 0.8 * guess.v[i] * print.v[i];
        }
    })
}
