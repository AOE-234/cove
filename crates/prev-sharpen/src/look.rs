//! Work out what happened to a picture: how grainy it is, whether it was
//! compressed hard, printed through a dot screen, out of focus or shaken.
//! Everything is measured on a few windows, so a large photo costs no more
//! than a small one.
use crate::blur::Blur;
use crate::fft::{Fft, Field};
use crate::plane::{Plane, percentile, step};
use crate::settings::Choice;
use crate::solve::shared;
use std::f32::consts::{PI, TAU};
use trial::Trial;

mod trial;

/// Eight-bit pictures are rounded to this at best.
const ROUNDING: f32 = 0.29 / 255.;

/// Up to this many windows of `side` pixels, the liveliest first.
const WINDOWS: usize = 14;

/// A regular print screen: its wave, in turns per pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub fx: f32,
    pub fy: f32,
}

impl Screen {
    pub fn period(self) -> f32 {
        1. / self.fx.hypot(self.fy)
    }

    /// The waves that make up the dots, short of what pixels can hold.
    pub fn waves(self) -> impl Iterator<Item = (f32, f32)> {
        let Self { fx, fy } = self;
        [(fx, fy), (-fy, fx), (fx - fy, fy + fx), (fx + fy, fy - fx)]
            .into_iter()
            .filter(|(x, y)| x.abs().max(y.abs()) < 0.47)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// Even grain, and the speckle beside ink that hard compression leaves.
    pub grain: f32,
    /// How much of the grain covers several pixels, 1 if it does not. Cameras
    /// and compression smear it, and then it passes for detail.
    pub smear: f32,
    pub speckle: f32,
    /// 1 where that speckle behaves like compression, 0 like ordinary grain.
    pub packed: f32,
    pub blur: Blur,
    pub screen: Option<Screen>,
}

impl Look {
    /// Take out more than was measured, or leave the grain where it is.
    pub fn cleaned(self, clean: Choice) -> Self {
        let (grain, speckle, packed) = match clean {
            Choice::Auto => (self.grain, self.speckle, self.packed),
            Choice::On => (
                (1.6 * self.grain).max(1.5 / 255.),
                (1.5 * self.speckle).max(1.5 / 255.),
                1.,
            ),
            Choice::Off => (self.grain, 0., 0.),
        };
        Self {
            grain,
            speckle,
            packed,
            screen: self.screen.filter(|_| clean != Choice::Off),
            ..self
        }
    }

    pub fn unevenness(&self) -> f32 {
        self.grain.hypot(self.speckle)
    }

    /// What one step across an edge costs the solver.
    pub fn weight(&self) -> f32 {
        let speckle = self.speckle * self.speckle;
        let packed = speckle * (0.3 + 6.7 * self.packed);
        (1.2 * self.smear * self.grain * self.grain + packed).max(8e-6)
    }
}

/// Whether most of the picture is darker than half way.
pub(crate) fn dark(samples: &[Plane]) -> bool {
    let all: usize = samples.iter().map(|p| p.v.len()).sum();
    let light = samples.iter().flat_map(|p| &p.v).filter(|v| **v > 0.5);
    light.count() * 2 < all
}

/// Windows spread over the picture and over its busiest parts.
pub(crate) fn windows(w: usize, h: usize, cut: impl Fn([usize; 4]) -> Plane + Sync) -> Vec<Plane> {
    const SIDE: usize = 256;
    if w <= 720 && h <= 720 {
        return vec![cut([0, 0, w, h])];
    }
    let steps = |n: usize| -> Vec<usize> {
        let count = (n / SIDE).clamp(1, 12);
        let size = n.min(SIDE);
        (0..count)
            .map(|i| {
                if count == 1 {
                    0
                } else {
                    i * (n - size) / (count - 1)
                }
            })
            .collect()
    };
    let places: Vec<(usize, usize)> = steps(h)
        .into_iter()
        .flat_map(|y| steps(w).into_iter().map(move |x| (x, y)))
        .collect();
    let mut all = shared(places.len(), |i, _: &mut ()| {
        let (x, y) = places[i];
        let window = cut([x, y, w.min(SIDE), h.min(SIDE)]);
        (liveliness(&window), i, window)
    });
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    all.truncate(WINDOWS);
    all.into_iter().map(|(_, _, window)| window).collect()
}

fn liveliness(p: &Plane) -> f32 {
    let mut sum = 0.;
    for y in (0..p.h.saturating_sub(1)).step_by(2) {
        let (row, next) = (p.row(y), p.row(y + 1));
        for x in 0..p.w.saturating_sub(1) {
            sum += (row[x + 1] - row[x]).abs() + (next[x] - row[x]).abs();
        }
    }
    sum / p.v.len().max(1) as f32
}

/// The usual change that neither a slope nor an edge explains, and how much
/// larger it is two pixels apart than one.
fn grain(windows: &[Plane]) -> (f32, f32) {
    let at = |reach: usize| {
        let mut all = Vec::new();
        for p in windows {
            for y in (0..p.h.saturating_sub(reach)).step_by(2) {
                let (row, next) = (p.row(y), p.row(y + reach));
                for x in (y / 2 % 2..p.w.saturating_sub(reach)).step_by(2) {
                    all.push((row[x] - row[x + reach] - next[x] + next[x + reach]).abs());
                }
            }
        }
        percentile(&mut all, 0.5) / 2. / 0.6745
    };
    let (near, far) = (at(1), at(2));
    let smear = (far / near.max(ROUNDING)).clamp(1., 3.);
    (near.max(ROUNDING) * smear, smear)
}

/// Roughness on the background close beside strong edges, and whether it
/// comes in blocks (many still pixels, a few rough ones) or evenly.
fn speckle(windows: &[Plane], grain: f32) -> (f32, f32) {
    let mut found = Vec::new();
    for p in windows {
        let (light, dark) = (p.lightest(4), p.darkest(4));
        let (wide, deep, mean) = (p.lightest(16), p.darkest(16), p.mean(16));
        let (high, low) = (p.lightest(1), p.darkest(1));
        let still = |y: usize, x: usize| {
            let i = y * p.w + x;
            let paper = mean.v[i] > (wide.v[i] + deep.v[i]) / 2.;
            let from = if paper {
                light.v[i] - p.v[i]
            } else {
                p.v[i] - dark.v[i]
            };
            light.v[i] - dark.v[i] > 0.35 && from < 0.14 && high.v[i] - low.v[i] < 0.14
        };
        for y in 0..p.h.saturating_sub(1) {
            for x in 0..p.w.saturating_sub(1) {
                if still(y, x) && still(y + 1, x) && still(y, x + 1) && still(y + 1, x + 1) {
                    let (a, b) = (p.row(y), p.row(y + 1));
                    found.push(((a[x] - b[x] - a[x + 1] + b[x + 1]) / 2.).abs());
                }
            }
        }
    }
    if found.len() < 200 {
        return (0., 0.);
    }
    let rms = (found.iter().map(|v| v * v).sum::<f32>() / found.len() as f32).sqrt();
    let usual = percentile(&mut found, 0.5) / 0.6745;
    let extra = (rms * rms - (1.1 * grain).powi(2)).max(0.).sqrt() * 255.;
    if extra < 0.4 {
        return (0., 0.);
    }
    // Paper that is as light as can be hides half its grain. Beside ink it
    // shows. Compression does more harm than this roughness alone tells.
    let packed = step(rms / usual.max(1e-6), 1.1, 1.45);
    let harm = 0.73 * (extra / 0.66).powf(1.6);
    ((extra + (harm - extra) * packed) / 255., packed)
}

/// How wide edges and thin lines are, as the spread of a round blur. The
/// narrower quarter is the blur itself. The rest were drawn soft.
fn width(windows: &[Plane], uneven: f32) -> Option<f32> {
    let mut found = Vec::new();
    let ranges: Vec<f32> = (windows.iter())
        .map(|p| {
            let mut sample: Vec<f32> = p.v.iter().step_by(7).copied().collect();
            percentile(&mut sample, 0.995) - percentile(&mut sample, 0.005)
        })
        .collect();
    // Bare paper has edges too: its own grain. Leave such windows out.
    let least = (0.3 * ranges.iter().copied().fold(0., f32::max)).max(9. * uneven);
    for (p, range) in windows.iter().zip(ranges) {
        if range < least {
            continue;
        }
        let mut line = Vec::new();
        for (count, length, step) in [(p.h, p.w, 1), (p.w, p.h, p.w)] {
            let every = (count / 160).max(1);
            for i in (0..count).step_by(every) {
                let first = if step == 1 { i * p.w } else { i };
                line.clear();
                line.extend((0..length).map(|j| p.v[first + j * step]));
                edges(&line, range, &mut found);
            }
        }
    }
    (found.len() >= 150).then(|| percentile(&mut found, 0.25))
}

fn edges(line: &[f32], range: f32, found: &mut Vec<f32>) {
    let slope: Vec<f32> = line.windows(2).map(|p| p[1] - p[0]).collect();
    for c in 1..slope.len().saturating_sub(1) {
        let d = slope[c].abs();
        if d < 0.02 * range || d < slope[c - 1].abs() || d <= slope[c + 1].abs() {
            continue;
        }
        let along = |v: f32| v * slope[c].signum() > 0.04 * d;
        let first = (c.saturating_sub(14)..c)
            .rev()
            .take_while(|&i| along(slope[i]))
            .last()
            .unwrap_or(c);
        let last = (c + 1..(c + 15).min(slope.len()))
            .take_while(|&i| along(slope[i]))
            .last()
            .unwrap_or(c);
        let rise = (line[last + 1] - line[first]).abs();
        if rise < 0.25 * range {
            continue;
        }
        // The steepest point is half way up a step, but further up the side
        // of a thin line. That tells the two apart.
        let up = ((line[c] + line[c + 1]) / 2. - line[first]).abs() / rise;
        let thin = ((up.max(1. - up) - 0.5) / 0.107).clamp(0., 1.);
        found.push(rise / d * (0.399 + 0.208 * thin));
    }
}

/// Dots of a print screen: two like waves at right angles, in many windows.
fn screen(windows: &[Plane]) -> Option<Screen> {
    const N: usize = 64;
    let fft = Fft::new(N);
    let signed = |f: usize| {
        if f >= N / 2 {
            f as isize - N as isize
        } else {
            f as isize
        }
    };
    let taper: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / N as f32).cos())
        .collect();
    let mut seen = 0usize;
    let mut votes = Vec::new();
    let (mut field, mut spare) = (Field::new(N * N), Field::new(N * N));
    let mut power = vec![0f32; N * N];
    for p in windows {
        let rough = p.with(&p.blur(3.), |a, b| a - b);
        for top in (0..(p.h + 1).saturating_sub(N)).step_by(N / 2) {
            for left in (0..(p.w + 1).saturating_sub(N)).step_by(N / 2) {
                let mut energy = 0.;
                for y in 0..N {
                    for (x, &v) in rough.row(top + y)[left..left + N].iter().enumerate() {
                        energy += v * v;
                        field.re[y * N + x] = v * taper[x] * taper[y];
                    }
                }
                field.im.fill(0.);
                if energy < 0.03 * 0.03 * (N * N) as f32 {
                    continue;
                }
                seen += 1;
                fft.forward(&mut field, &mut spare);
                let mut total = 0.;
                let mut best = (0., 0, 0);
                for py in 0..N {
                    for px in 0..N {
                        let (fx, fy) = (signed(fft.order[py]), signed(fft.order[px]));
                        let radius = (fx as f32).hypot(fy as f32) / N as f32;
                        let i = py * N + px;
                        let v = if (0.1..0.45).contains(&radius) {
                            field.re[i] * field.re[i] + field.im[i] * field.im[i]
                        } else {
                            0.
                        };
                        let to = fft.order[py] * N + fft.order[px];
                        power[to] = v;
                        total += v;
                        if v > best.0 {
                            best = (v, fx, fy);
                        }
                    }
                }
                let wrap = |f: isize| f.rem_euclid(N as isize) as usize;
                let around = |fx: isize, fy: isize| {
                    let (mut sum, mut x, mut y) = (0., 0., 0.);
                    for (dx, dy) in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b))) {
                        let v = power[wrap(fx + dx) * N + wrap(fy + dy)];
                        sum += v;
                        x += v * (fx + dx) as f32;
                        y += v * (fy + dy) as f32;
                    }
                    (2. * sum / total, x / sum / N as f32, y / sum / N as f32)
                };
                let (one, fx, fy) = around(best.1, best.2);
                let (two, ..) = around(-best.2, best.1);
                if one + two > 0.55 && one.min(two) > 0.18 {
                    votes.push((fx, fy));
                }
            }
        }
    }
    if votes.len() < 4 || votes.len() * 8 < seen {
        return None;
    }
    // Any of the four directions may be the strongest. Turn them together.
    let turned = |(fx, fy): (f32, f32)| fy.atan2(fx).rem_euclid(PI / 2.);
    let mut radii: Vec<f32> = votes.iter().map(|v| v.0.hypot(v.1)).collect();
    let radius = percentile(&mut radii, 0.5);
    let mut angles: Vec<f32> = votes.iter().copied().map(turned).collect();
    let angle = percentile(&mut angles, 0.5);
    let near = |v: &(f32, f32)| {
        let turn = (turned(*v) - angle + PI / 4.).rem_euclid(PI / 2.) - PI / 4.;
        ((v.0.hypot(v.1) - radius).abs() < 0.03 && turn.abs() < 0.2).then_some(turn)
    };
    let agree: Vec<f32> = votes.iter().filter_map(near).collect();
    if agree.len() * 5 < votes.len() * 3 {
        return None;
    }
    let angle = angle + agree.iter().sum::<f32>() / agree.len() as f32;
    let (s, c) = angle.sin_cos();
    Some(Screen {
        fx: radius * c,
        fy: radius * s,
    })
}

/// How the picture was damaged. `wanted` looks harder for a shake.
pub(crate) fn look(windows: &[Plane], wanted: bool, text: bool) -> Look {
    let screen = if text { screen(windows) } else { None };
    let mut quiet;
    let mut windows = windows;
    if let Some(screen) = screen {
        // Measure the rest of the page, away from the dots.
        quiet = windows.to_vec();
        for p in &mut quiet {
            let mask = crate::clean::dots(p, screen).mask;
            for (v, m) in p.v.iter_mut().zip(&mask.v) {
                *v = if *m > 0.02 { 1. } else { *v };
            }
        }
        windows = &quiet;
    }
    let (grain, smear) = grain(windows);
    let (speckle, packed) = speckle(windows, grain);
    let uneven = grain.hypot(speckle);
    // Heavy grain makes edges look steeper than they are. Smooth it by a
    // known amount and take that off again. Even a perfect edge spans a pixel.
    let extra = if grain > 3.5 / 255. { 1. } else { 0. };
    let smooth: Vec<Plane>;
    let calm = if extra > 0. {
        smooth = windows.iter().map(|p| p.blur(extra)).collect();
        &smooth
    } else {
        windows
    };
    let guess = width(calm, grain).map_or(0.3, |w| {
        (w * w - 0.38 * 0.38 - extra * extra).max(0.0144).sqrt()
    });
    let guess = guess.min(4.2);
    let mut blur = Blur {
        sigma: guess,
        shake: None,
    };
    if let Some(trial) = Trial::new(windows, uneven) {
        // Hard compression drops the finest waves, which blurs a little more.
        let packed = 0.3 * packed * step(255. * speckle, 3.2, 4.2);
        blur.sigma = trial.largest(guess).hypot(packed.sqrt()).min(4.2);
        if screen.is_none()
            && let Some(shake) = trial.shake(windows, blur.sigma, wanted)
        {
            blur = Blur {
                sigma: 0.5,
                shake: Some(shake),
            };
        }
    }
    Look {
        grain,
        smear,
        speckle,
        packed,
        blur,
        screen,
    }
}
