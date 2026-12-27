//! From damaged bytes to restored bytes.
use crate::blur::Blur;
use crate::clean::{Dots, along, dots, print};
use crate::fine::strokes;
use crate::limits::{ground, level, limits};
use crate::look::{Look, dark, look, windows};
use crate::plane::{Plane, percentile, rows_with, step};
use crate::settings::{Choice, Mode, Settings};
use crate::solve::Solver;
use crate::trust::trust;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

struct Source<'a, const N: usize> {
    w: usize,
    h: usize,
    pixels: &'a [[u8; N]],
}

impl<const N: usize> Source<'_, N> {
    fn plane(&self, [x, y, w, h]: [usize; 4], f: impl Fn(&[u8; N]) -> f32 + Sync) -> Plane {
        Plane::from_rows(w, h, |row, out| {
            let from = &self.pixels[(y + row) * self.w + x..][..w];
            for (o, p) in out.iter_mut().zip(from) {
                *o = f(p);
            }
        })
    }
    fn light(&self, area: [usize; 4]) -> Plane {
        self.plane(area, light)
    }
}

fn light<const N: usize>(p: &[u8; N]) -> f32 {
    if N == 1 {
        1. - f32::from(p[0]) / 255.
    } else {
        (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.
    }
}

/// Everything decided once for the whole picture.
#[derive(Clone, Copy, Debug)]
struct Plan {
    look: Look,
    /// How much of a shape covers each pixel, not a picture of anything.
    shape: bool,
    mode: Mode,
    /// What an edge costs, and how far thin strokes are deepened.
    cost: f32,
    firm: f32,
    /// Smooth the paper.
    quiet: bool,
    /// How dark the restored strokes come out, when they need rescue.
    faint: Option<f32>,
}

/// Work on this many rows of context above and below each slab.
const CONTEXT: usize = 96;

/// Restore a picture of `w` pixels a row: red, green and blue, or how much
/// of a shape covers each pixel. The result is `scale` times as wide and as
/// high. `None` if `stop` was raised.
pub fn restore<const N: usize>(
    input: &[u8],
    w: usize,
    scale: usize,
    settings: Settings,
    stop: &AtomicBool,
) -> Option<Vec<u8>> {
    restore_inner::<N>(input, w, scale, settings, stop, true)
}

/// The negative of a dark picture can be dark too: turn it only once.
fn restore_inner<const N: usize>(
    input: &[u8],
    w: usize,
    scale: usize,
    settings: Settings,
    stop: &AtomicBool,
    allow_flip: bool,
) -> Option<Vec<u8>> {
    let pixels = input.as_chunks::<N>().0;
    if w == 0 || scale == 0 || pixels.len() < w {
        return Some(Vec::new());
    }
    let source = Source {
        w,
        h: pixels.len() / w,
        pixels,
    };
    let text = settings.mode != Mode::Photo;
    let samples = windows(source.w, source.h, |area| source.light(area));
    if allow_flip && N > 1 && text && settings.rescue == Choice::On && dark(&samples) {
        // Chalk on a dark board is pencil on paper, the other way round.
        let turned: Vec<u8> = input.iter().map(|v| 255 - v).collect();
        let out = restore_inner::<N>(&turned, w, scale, settings, stop, false)?;
        return Some(out.iter().map(|v| 255 - v).collect());
    }
    let [wider, cost, firm] = settings.strength.push();
    let mut look = look(&samples, settings.mode == Mode::Motion, text).cleaned(settings.clean);
    look.blur.sigma *= wider;
    let mut plan = Plan {
        look,
        shape: N == 1,
        mode: settings.mode,
        cost,
        firm,
        quiet: settings.clean != Choice::Off,
        faint: None,
    };
    if N > 1 && text && plan.look.screen.is_none() && settings.rescue != Choice::Off {
        plan.faint = faint(&samples, &plan, settings.rescue == Choice::On, stop);
    }
    let mut out = Vec::with_capacity(input.len() * scale * scale);
    let rows = (1_500_000 / w).max(128);
    let stride = solver(&plan.look.blur, scale).stride();
    let mut y = 0;
    while y < source.h {
        if stop.load(Relaxed) {
            return None;
        }
        let end = (y + rows).min(source.h);
        // Keep to the solver's grid of tiles, so that no seam can show.
        let top = y.saturating_sub(CONTEXT) / stride * stride;
        let bottom = (end + CONTEXT).min(source.h);
        let area = [0, top, w, bottom - top];
        let keep = y - top..end - top;
        slab(&source, area, keep, &plan, scale, stop, &mut out)?;
        y = end;
    }
    Some(out)
}

/// One stretch of the picture with its edges restored, in brightness only.
struct Restored {
    x: Plane,
    /// Fine pixels of `x` per pixel.
    fine: usize,
    ground: Plane,
    side: Plane,
    print: Plane,
    /// The strokes were redrawn and are already even.
    drawn: bool,
}

/// Finer than the picture where the blur left enough detail for it.
fn solver(blur: &Blur, scale: usize) -> Solver {
    let fine = scale > 1 && (blur.sigma <= 1.9 || blur.shake.is_some());
    let sigma = if fine {
        blur.sigma
    } else {
        blur.sigma.hypot(0.29)
    };
    Solver::new(Blur { sigma, ..*blur }, 1 + usize::from(fine), 128)
}

fn solve(light: &Plane, plan: &Plan, scale: usize, stop: &AtomicBool) -> Option<Restored> {
    let Look {
        grain,
        speckle,
        blur,
        screen,
        ..
    } = plan.look;
    let uneven = plan.look.unevenness();
    let print = match plan.mode {
        Mode::Auto | Mode::Motion => print(light, grain.hypot(speckle)),
        Mode::Document => light.map(|_| 1.),
        Mode::Photo => light.map(|_| 0.),
    };
    let r = (3. * blur.sigma + 8.) as usize;
    let side = limits(light, blur.sigma, uneven).side;
    let ground = level(light, &ground(light, &side, r), uneven);
    // Quieten the paper. Small departures from its tone go first.
    let tau = 2.2 * grain.hypot(1.3 * speckle);
    let away = light.with(&ground, |a, b| a - b);
    let keep = away.blur(0.6).map(|v| step(v.abs(), 0.5 * tau, 1.5 * tau));
    let calm = Plane::from_rows(light.w, light.h, |y, out| {
        for (x, o) in out.iter_mut().enumerate() {
            let i = y * light.w + x;
            let quiet = ground.v[i] + away.v[i] * keep.v[i];
            let share = if plan.quiet { print.v[i] } else { 0. };
            *o = light.v[i] + (quiet - light.v[i]) * share;
        }
    });
    let reach = if blur.shake.is_some() { 2. } else { blur.sigma };
    let mut limits = limits(&calm, reach, uneven);
    let slack = 0.012 + 0.4 * grain;
    let clear = 3. * uneven + 0.02;
    for i in 0..light.v.len() {
        let (v, b, t) = (light.v[i], ground.v[i], limits.side.v[i]);
        if t > 0.3 {
            limits.high.v[i] = limits.high.v[i].min(b + slack);
        }
        if t < -0.3 {
            limits.low.v[i] = limits.low.v[i].max(b - slack);
            if v < b - clear {
                limits.low.v[i] = limits.low.v[i].min(v);
            }
        }
        if v > b + clear {
            limits.high.v[i] = limits.high.v[i].max(v);
        }
    }
    let bounds = [&limits.low, &limits.high];
    // Bare paper needs no work.
    let still = 0.02_f32.min(2. * uneven);
    // Little to undo: small print mostly needs finer strokes. Undoing the
    // blur first would do the same work twice and break thin strokes. Print
    // with no blur at all is only made of too few pixels, and must keep them:
    // redrawn, the two lines of an equals sign become one.
    if scale > 1
        && blur.shake.is_none()
        && blur.sigma < 1.05
        && (blur.sigma >= 0.3 || plan.shape)
        && screen.is_none()
        && plan.look.grain < 2.5 / 255.
    {
        return Some(Restored {
            x: strokes(&calm, &limits.side, scale, plan.cost < 1.5),
            fine: scale,
            ground,
            side: limits.side,
            print,
            drawn: true,
        });
    }
    let solver = solver(&blur, scale);
    let fine = solver.scale();
    let weight = plan.cost * plan.look.weight() / fine as f32;
    let rounds = if fine > 1 { 45 } else { 60 };
    let mut x = solver.restore(&calm, bounds, weight, rounds, still, stop)?;
    if let Some(screen) = screen {
        let Dots { mask, pattern } = dots(light, screen);
        let flat = Plane::from_rows(light.w, light.h, |y, out| {
            for (x, o) in out.iter_mut().enumerate() {
                let i = y * light.w + x;
                *o = light.v[i] - pattern.v[i] * mask.v[i];
            }
        });
        let soft = 0.42 * screen.period();
        let flat = flat.blur(soft);
        let limits = crate::limits::limits(&flat, 1.6, 0.004);
        let solver = Solver::new(
            Blur {
                sigma: 0.7 * soft,
                shake: None,
            },
            1,
            128,
        );
        let picture =
            solver.restore(&flat, [&limits.low, &limits.high], 1.2e-3, 40, 0.004, stop)?;
        let picture = picture.enlarged_smooth(fine);
        let mask = mask.enlarged(fine);
        x = Plane::from_rows(x.w, x.h, |y, out| {
            for (k, o) in out.iter_mut().enumerate() {
                let i = y * x.w + k;
                *o = x.v[i] + (picture.v[i] - x.v[i]) * mask.v[i];
            }
        });
    }
    Some(Restored {
        x,
        fine,
        ground,
        side: limits.side,
        print,
        drawn: false,
    })
}

/// Judge the restored strokes, not the blurred ones: is this pencil?
fn faint(samples: &[Plane], plan: &Plan, wanted: bool, stop: &AtomicBool) -> Option<f32> {
    let mut depths = Vec::new();
    let (mut light, mut print, mut count) = (0f32, 0f32, 0f32);
    let mut all = 0usize;
    for sample in samples.iter().take(6) {
        let done = solve(sample, plan, 1, stop)?;
        for i in 0..sample.v.len() {
            let (b, t) = (done.ground.v[i], done.side.v[i]);
            light += f32::from(t > 0.);
            print += done.print.v[i];
            count += 1.;
            if done.print.v[i] > 0.5 {
                let range = if t > 0. { b } else { 1. - b };
                let depth = (b - done.x.v[i]) * t.signum() / range.max(0.05);
                all += 1;
                if depth > 0.02 {
                    depths.push(depth.min(1.));
                }
            }
        }
    }
    if depths.len() * 500 < all.max(1) {
        return None;
    }
    let core = percentile(&mut depths, 0.9);
    (light > 0.5 * count && (wanted || core < 0.3 && print > 0.6 * count)).then_some(core)
}

/// Slowly changing planes, read at the finer size one row at a time.
struct Guide<'a> {
    plane: &'a Plane,
    scale: usize,
}
impl Guide<'_> {
    fn row(&self, y: usize, above: &mut Vec<f32>, out: &mut Vec<f32>) {
        let (p, s) = (self.plane, self.scale);
        out.clear();
        if s == 1 {
            out.extend_from_slice(p.row(y));
            return;
        }
        let place = |i: usize| {
            let v = ((i as f32 + 0.5) / s as f32 - 0.5).max(0.);
            (v as usize, v.fract())
        };
        let (row, t) = place(y);
        let (a, b) = (p.row(row), p.row((row + 1).min(p.h - 1)));
        above.clear();
        above.extend(a.iter().zip(b).map(|(a, b)| a + (b - a) * t));
        for (x, _) in above.iter().enumerate() {
            let now = above[x];
            let (last, next) = (above[x.saturating_sub(1)], above[(x + 1).min(p.w - 1)]);
            for k in 0..s {
                let t = (k as f32 + 0.5) / s as f32 - 0.5;
                out.push(if t < 0. {
                    now + (last - now) * -t
                } else {
                    now + (next - now) * t
                });
            }
        }
    }
}

/// The rows of several planes, kept from one row of the result to the next.
#[derive(Default)]
struct Rows {
    above: Vec<f32>,
    rows: Vec<Vec<f32>>,
}
impl Rows {
    fn read(&mut self, planes: &[&Plane], scale: usize, y: usize) -> &[Vec<f32>] {
        self.rows.resize_with(planes.len(), Vec::new);
        for (&plane, row) in planes.iter().zip(&mut self.rows) {
            Guide { plane, scale }.row(y, &mut self.above, row);
        }
        &self.rows
    }
}

/// Clean paper, a touch warm.
const PAPER: [f32; 3] = [0.975, 0.97, 0.955];

/// Even light, then firm strokes on clean paper: the rows of faint pencil
/// from `top` that fit in `out`.
fn redraw<const N: usize>(
    light: &Plane,
    channels: &[Plane],
    done: &Restored,
    plan: &Plan,
    core: f32,
    top: usize,
    out: &mut [u8],
) {
    let r = (3. * plan.look.blur.sigma + 8.) as usize;
    // Which colour is the pencil? Ask everything drawn nearby.
    let ink = light.with(&done.ground, |v, b| (1. - v / b.max(0.03)).max(0.));
    let total = ink.map(|v| v * v).mean(11);
    let hues: Vec<Plane> = (channels.iter())
        .map(|c| {
            let paper = level(c, &ground(c, &done.side, r), 1.5 * plan.look.grain);
            let own = c.with(&paper, |v, b| 1. - (v / b.max(0.03)).min(1.1));
            let own = own.with(&ink, |a, b| a * b).mean(11);
            own.with(&total, |a, b| {
                (1. + 0.6 * (a / (b + 2e-5) - 1.)).clamp(0.4, 1.8)
            })
        })
        .collect();
    let scale = done.x.w / light.w;
    let planes: Vec<&Plane> = std::iter::once(&done.ground).chain(&hues).collect();
    rows_with(out, done.x.w * N, |y, out, space: &mut Rows| {
        let y = y + top * scale;
        let [g, hues @ ..] = space.read(&planes, scale, y) else {
            unreachable!("a row for each plane")
        };
        for (i, &x) in done.x.row(y).iter().enumerate() {
            let k = ((1. - x / g[i].max(0.03)) / core.max(0.02)).clamp(0., 1.4);
            let k = k * k * k;
            let cover = 0.74 * k / (k + 0.55 * (1.2 - k.cbrt()).max(0.).powi(3) + 1e-6);
            for c in 0..N {
                let v = PAPER[c % 3] * (1. - (cover * hues[c][i]).min(0.88));
                out[i * N + c] = (255. * v + 0.5) as u8;
            }
        }
    });
}

fn slab<const N: usize>(
    source: &Source<N>,
    area: [usize; 4],
    keep: std::ops::Range<usize>,
    plan: &Plan,
    scale: usize,
    stop: &AtomicBool,
    out: &mut Vec<u8>,
) -> Option<()> {
    let light = source.light(area);
    let [_, _, w, h] = area;
    let done = solve(&light, plan, scale, stop)?;
    let uneven = plan.look.unevenness();
    let grain = plan.look.grain;
    let sigma = if plan.look.blur.shake.is_some() {
        3.
    } else {
        plan.look.blur.sigma
    };
    let x = done.x.enlarged_smooth(scale / done.fine);
    let x = if done.drawn { x } else { along(&x, scale) };
    // A small screenshot has no blur, only too few pixels.
    let few = scale > 1 && sigma < 0.3 && !plan.shape;
    // No lens draws an edge harder than its pixels. A computer does.
    let mut x = x.blur(if few { 0.05 } else { 0.2 } * scale as f32);
    if plan.look.blur.shake.is_none() && plan.faint.is_none() {
        let known = [&done.ground, &done.side, &done.print];
        x = trust(
            &x,
            &light.enlarged_smooth(scale),
            known,
            scale,
            [sigma, grain],
        );
    }
    let channels: Vec<Plane> = if N == 1 {
        Vec::new()
    } else {
        (0..N)
            .map(|c| source.plane(area, |p| f32::from(p[c]) / 255.))
            .collect()
    };
    let first = out.len();
    out.resize(first + keep.len() * w * scale * scale * N, 0);
    let out = &mut out[first..];
    if let Some(core) = plan.faint {
        let done = Restored { x, ..done };
        redraw::<N>(&light, &channels, &done, plan, core, keep.start, out);
        return Some(());
    }
    // Each colour follows brightness along a line of its own nearby.
    let r = (1.5 * sigma).ceil() as usize + 2;
    let near = |p: &Plane| p.blur(0.5).mean(r);
    let ml = near(&light);
    let vl = near(&light.map(|v| v * v)).with(&ml, |s, m| s - m * m);
    let eps = (1.5 * grain).powi(2) + 2e-5;
    let lines: Vec<(Plane, Plane)> = channels
        .iter()
        .map(|c| {
            let mc = near(c);
            let both = near(&light.with(c, |a, b| a * b));
            let slope = Plane::from_rows(w, h, |y, out| {
                for (x, o) in out.iter_mut().enumerate() {
                    let i = y * w + x;
                    *o = ((both.v[i] - ml.v[i] * mc.v[i]) / (vl.v[i] + eps)).clamp(-0.5, 3.);
                }
            });
            let start = Plane::from_rows(w, h, |y, out| {
                for (x, o) in out.iter_mut().enumerate() {
                    let i = y * w + x;
                    *o = mc.v[i] - slope.v[i] * ml.v[i];
                }
            });
            (slope.mean(r), start.mean(r))
        })
        .collect();
    let reach = (3. * plan.look.blur.sigma + 8.) as usize;
    let ink = light
        .with(&done.ground, |a, b| (a - b).abs())
        .lightest(reach)
        .mean(reach);
    let soft = light.blur(0.7);
    let r = (1.5 * sigma + 1.).round() as usize;
    let edges = soft
        .lightest(r)
        .with(&soft.darkest(r), |a, b| {
            step(a - b, 0.03 + 3. * uneven, 0.09 + 5. * uneven)
        })
        .blur(1.);
    // A photograph has no paper to hold an edge down. Keep each point close
    // to what is around it, so that no edge gets an outline.
    let r = sigma.round().max(1.) as usize;
    let (high, low) = (soft.lightest(r), soft.darkest(r));
    // Where next to no blur was found to undo, a soft edge can still be made
    // steeper between the two shades it joins.
    let steep = if done.drawn {
        0.
    } else {
        1. - step(sigma, 0.35, 0.8)
    };
    let (bright, dim) = (soft.lightest(2), soft.darkest(2));
    let calm: Vec<Plane> = channels
        .iter()
        .map(|c| {
            if plan.quiet && uneven > 1.5 / 255. {
                c.blur((255. * uneven * 0.6).min(2.))
            } else {
                c.clone()
            }
        })
        .collect();
    let big: Vec<Plane> = channels.iter().map(|c| c.enlarged_smooth(scale)).collect();
    let flat: Vec<Plane> = calm.iter().map(|c| c.enlarged_smooth(scale)).collect();
    // Taking heavy smeared grain out of thin strokes also pales them.
    let smeared = step(grain, 2. / 255., 4. / 255.) * step(plan.look.smear, 1.2, 1.8);
    let firm = plan.firm.max(0.6 * smeared);
    // A photo keeps a little of its own texture, but not of a print screen.
    let take = if plan.look.screen.is_some() { 1. } else { 0.85 };
    // An edge between two shades, neither of them paper nor a dark slide,
    // belongs to a photograph, however smooth.
    let doubt = done
        .side
        .with(&edges, |t, e| e * (1. - step(t.abs(), 0.2, 0.5)));
    let sure = done.print.with(&doubt, |p, d| match plan.mode {
        Mode::Document => p,
        _ => p * (1. - d),
    });
    let wide = w * scale;
    let mut planes = vec![
        &done.ground,
        &sure,
        &edges,
        &ink,
        &low,
        &high,
        &dim,
        &bright,
    ];
    planes.extend(lines.iter().flat_map(|(slope, start)| [slope, start]));
    rows_with(out, wide * N, |y, out, space: &mut Rows| {
        let y = y + keep.start * scale;
        let [g, t, e, k, low, high, dim, bright, lines @ ..] = space.read(&planes, scale, y) else {
            unreachable!("a row for each plane")
        };
        let lines = lines.as_chunks::<2>().0;
        let x = x.row(y);
        for i in 0..wide {
            // Thin strokes fill only part of a pixel and look pale. Bring
            // print closer to the full depth of ink.
            let full = if x[i] < g[i] { g[i] } else { 1. - g[i] };
            let deep = (k[i] / full.max(0.05)).min(1.);
            let gain = 1. + firm * (deep.max(0.3).powf(-0.5) - 1.) * step(deep, 0.25, 0.5) * t[i];
            // Its thin strokes turned grey when they lost their pixels.
            let share = ((x[i] - g[i]).abs() / k[i].max(0.05)).min(1.);
            let gain = if few && k[i] > 0.12 {
                gain + 2. * share * (1. - share)
            } else {
                gain
            };
            if N == 1 {
                out[i] = (255. * (1. - g[i] - gain * (x[i] - g[i])).clamp(0., 1.) + 0.5) as u8;
                continue;
            }
            let big: [f32; N] = std::array::from_fn(|c| big[c].v[y * wide + i]);
            let lum = 0.299 * big[0] + 0.587 * big[1 % N] + 0.114 * big[2 % N];
            let give = 0.2 * (high[i] - low[i]) + 0.004;
            let natural = x[i].clamp(low[i] - give, high[i] + give);
            let change = natural - lum;
            let change = take * change * step(change.abs(), 0.008, 0.03);
            let range = bright[i] - dim[i];
            let part = ((natural - dim[i]) / range.max(0.02)).clamp(0., 1.);
            let change = change + steep * e[i] * range * part * (1. - part) * (2. * part - 1.);
            for c in 0..N {
                let [slope, start] = &lines[c];
                let paper = slope[i] * g[i] + start[i];
                let doc = paper + gain * slope[i] * (x[i] - g[i]);
                let flat = flat[c].v[y * wide + i];
                // Leave what did not really change exactly as it was.
                let doc = if (doc - flat).abs() < 1.2 / 255. {
                    flat
                } else {
                    flat + (doc - flat) * e[i]
                };
                let photo = big[c] + change;
                let v = photo + (doc - photo) * t[i];
                out[i * N + c] = (255. * v.clamp(0., 1.) + 0.5) as u8;
            }
        }
    });
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_with_no_width_or_size_stays_empty() {
        let stop = AtomicBool::new(false);
        for (pixels, w, scale) in [
            (&[][..], 0, 1),
            (&[], 4, 1),
            (&[9; 3], 0, 1),
            (&[9; 3], 1, 0),
        ] {
            let out = restore::<3>(pixels, w, scale, Settings::default(), &stop);
            assert_eq!(out, Some(vec![]));
        }
    }
}
