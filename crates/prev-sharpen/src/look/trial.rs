//! Try out a guess at the blur: how wide it was, and whether the picture was
//! shaken, by how well each guess explains the busiest squares.
use super::liveliness;
use crate::blur::Blur;
use crate::fft::{Fft, Field};
use crate::limits::{Limits, limits};
use crate::plane::{Plane, percentile};
use crate::solve::{Solver, shared};
use std::f32::consts::TAU;

/// A shake cuts the same waves out of every part of a picture. Its length
/// and direction show as dips in the averaged, twice-transformed picture:
/// up to three, each with its depth against the usual unevenness there.
fn dips(windows: &[Plane]) -> Vec<(f32, f32, f32)> {
    const N: usize = 128;
    let mut tiles: Vec<(f32, usize, usize, usize)> = Vec::new();
    for (i, p) in windows.iter().enumerate() {
        for y in (0..(p.h + 1).saturating_sub(N)).step_by(N / 2) {
            for x in (0..(p.w + 1).saturating_sub(N)).step_by(N / 2) {
                let part = Plane::from_rows(N, N, |row, out| {
                    out.copy_from_slice(&p.row(y + row)[x..x + N]);
                });
                tiles.push((liveliness(&part), i, x, y));
            }
        }
    }
    if tiles.is_empty() {
        return Vec::new();
    }
    tiles.sort_by(|a, b| b.0.total_cmp(&a.0));
    tiles.truncate((tiles.len() / 2).clamp(6, 40));
    let fft = Fft::new(N);
    let taper: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (N - 1) as f32).cos())
        .collect();
    let logs = shared(tiles.len(), |t, _: &mut ()| {
        let (_, i, left, top) = tiles[t];
        let p = &windows[i];
        let mut field = Field::new(N * N);
        let mut spare = Field::new(N * N);
        let mean = (0..N)
            .map(|y| p.row(top + y)[left..left + N].iter().sum::<f32>())
            .sum::<f32>()
            / (N * N) as f32;
        for y in 0..N {
            for (x, &v) in p.row(top + y)[left..left + N].iter().enumerate() {
                field.re[y * N + x] = (v - mean) * taper[x] * taper[y];
            }
        }
        fft.forward(&mut field, &mut spare);
        (field.re.iter().zip(&field.im))
            .map(|(r, m)| (r * r + m * m + 1e-7 * (N * N) as f32).ln())
            .collect::<Vec<f32>>()
    });
    let mut field = Field::new(N * N);
    for log in &logs {
        for (sum, v) in field.re.iter_mut().zip(log) {
            *sum += v / logs.len() as f32;
        }
    }
    let radius = |i: usize| {
        let far = |p: usize| {
            let f = fft.order[p];
            f.min(N - f) as f32
        };
        far(i / N).hypot(far(i % N))
    };
    // Take out the smooth fall towards fine detail that every picture has.
    let mut rings = vec![(0f32, 0f32); N];
    for (i, v) in field.re.iter().enumerate() {
        let ring = &mut rings[radius(i) as usize];
        *ring = (ring.0 + v, ring.1 + 1.);
    }
    for (i, v) in field.re.iter_mut().enumerate() {
        let r = radius(i);
        let (sum, count) = rings[r as usize];
        let turns = r / N as f32;
        *v = if turns < 0.42 {
            (*v - sum / count) * (-(turns / 0.35).powi(4)).exp()
        } else {
            0.
        };
    }
    fft.inverse(&mut field, &mut Field::new(N * N));
    let at = |x: isize, y: isize| {
        let wrap = |v: isize| v.rem_euclid(N as isize) as usize;
        -field.re[wrap(y) * N + wrap(x)]
    };
    let mut places: Vec<(f32, isize, isize)> = (-20..=20)
        .flat_map(|y| (0..=20).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let r = (x as f32).hypot(y as f32);
            (3.9..20.).contains(&r) && (x > 0 || y < 0)
        })
        .map(|(x, y)| (at(x, y), x, y))
        .collect();
    let usual = (places.iter().map(|p| p.0 * p.0).sum::<f32>() / places.len() as f32).sqrt();
    places.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut best: Vec<(isize, isize, f32)> = Vec::new();
    for (v, x, y) in places {
        let near = |&(a, b, _): &(isize, isize, f32)| ((a - x) as f32).hypot((b - y) as f32) < 2.5;
        if v > 0. && !best.iter().any(near) {
            best.push((x, y, v / usual));
            if best.len() == 3 {
                break;
            }
        }
    }
    (best.into_iter())
        .map(|(x, y, depth)| {
            let (x, y) = (x as f32, y as f32);
            (x.hypot(y), (-y).atan2(x).to_degrees(), depth)
        })
        .collect()
}

/// The busiest small squares, on which a guess at the blur is tried out.
pub(super) struct Trial {
    squares: Vec<(Plane, Limits)>,
    uneven: f32,
    /// The range of these squares, in units of their unevenness.
    contrast: f32,
}

impl Trial {
    const SIDE: usize = 96;

    pub fn new(windows: &[Plane], uneven: f32) -> Option<Self> {
        let side = Self::SIDE;
        let mut found: Vec<(f32, usize, usize, usize)> = Vec::new();
        for (i, p) in windows.iter().enumerate() {
            if p.w < side || p.h < side {
                continue;
            }
            for y in (0..=p.h - side).step_by(side / 2) {
                for x in (0..=p.w - side).step_by(side / 2) {
                    let part = Plane::from_rows(side, side, |row, out| {
                        out.copy_from_slice(&p.row(y + row)[x..x + side]);
                    });
                    found.push((liveliness(&part), i, x, y));
                }
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut chosen: Vec<(usize, usize, usize)> = Vec::new();
        for (_, i, x, y) in found {
            let apart = |c: &(usize, usize, usize)| {
                c.0 != i || c.1.abs_diff(x) >= side || c.2.abs_diff(y) >= side
            };
            if chosen.iter().all(apart) {
                chosen.push((i, x, y));
                if chosen.len() == 3 {
                    break;
                }
            }
        }
        let mut spans = Vec::new();
        let squares: Vec<_> = chosen
            .into_iter()
            .map(|(i, x, y)| {
                let part = Plane::from_rows(side, side, |row, out| {
                    out.copy_from_slice(&windows[i].row(y + row)[x..x + side]);
                });
                let mut values = part.v.clone();
                spans.push(percentile(&mut values, 0.98) - percentile(&mut values, 0.02));
                let limits = limits(&part, 1.2, uneven);
                (part, limits)
            })
            .collect();
        (!squares.is_empty()).then(|| Self {
            contrast: percentile(&mut spans, 0.5) / uneven,
            squares,
            uneven,
        })
    }

    /// For each blur, what it leaves unexplained, in units of the grain.
    fn unexplained(&self, blurs: &[Blur]) -> Vec<f32> {
        let count = self.squares.len();
        let solvers = shared(blurs.len(), |i, _: &mut ()| Solver::new(blurs[i], 1, 128));
        let left = shared(blurs.len() * count, |i, work| {
            let (square, limits) = &self.squares[i % count];
            let weight = 0.3 * self.uneven * self.uneven;
            solvers[i / count].unexplained(work, square, [&limits.low, &limits.high], weight, 24)
        });
        left.chunks(count)
            .map(|c| (percentile(&mut c.to_vec(), 0.5) / (self.uneven * self.uneven)).max(1e-3))
            .collect()
    }

    /// Every blur smaller than the true one can explain the picture. Past
    /// the true one, what is left unexplained climbs steeply. Find where, near
    /// a guess taken from the edges, and settle between the two.
    pub fn largest(&self, guess: f32) -> f32 {
        const STEEP: f32 = 7.5;
        let sizes: Vec<f32> = (0..8).map(|i| 0.81 + 0.06 * i as f32).collect();
        let blurs: Vec<Blur> = (sizes.iter())
            .map(|m| Blur {
                sigma: (m * guess).hypot(0.29),
                shake: None,
            })
            .collect();
        let left = self.unexplained(&blurs);
        for (size, left) in sizes.windows(2).zip(left.windows(2)) {
            let climb = (left[1] / left[0]).ln() / (size[1] / size[0]).ln();
            if left[1] > 0.1 && climb > STEEP {
                let bend = (size[0] * size[1]).sqrt();
                return guess * (1.04 * bend.powf(0.8)).clamp(0.9, 1.2);
            }
        }
        // Grain can hide the climb. Then trust the edges alone.
        1.05 * guess
    }

    /// The shake that explains the picture best, if one does.
    pub fn shake(&self, windows: &[Plane], round: f32, wanted: bool) -> Option<(f32, f32)> {
        if self.contrast < 25. && !wanted {
            return None;
        }
        // A blur wide in every direction also passes for a short shake.
        let worth = if wanted { 0.4 } else { 1.5 };
        let long = |length: f32| length > 3.5 && length * length / 12. > worth * round * round;
        let guesses: Vec<(f32, f32)> = dips(windows)
            .into_iter()
            .filter(|&(length, _, depth)| long(length) && (wanted || depth > 3.))
            .map(|(length, angle, _)| (length, angle))
            .collect();
        let blur = |shake| Blur {
            sigma: 0.5,
            shake: Some(shake),
        };
        // The deepest dip that explains the picture. A shorter shake always
        // seems to fit too, so do not simply take the best fit.
        for first in guesses {
            let mut best = (f32::MAX, first);
            for (spread, turn) in [(0.6, 3.), (0.3, 1.5), (0.15, 0.8)] {
                let middle = best.1;
                let near: Vec<(f32, f32)> = (-1..=1)
                    .flat_map(|a| (-1..=1).map(move |b| (a as f32, b as f32)))
                    .map(|(a, b)| (middle.0 + a * spread, middle.1 + b * turn))
                    .collect();
                let left = self.unexplained(&near.iter().copied().map(blur).collect::<Vec<_>>());
                for (&left, &guess) in left.iter().zip(&near) {
                    if left < best.0 {
                        best = (left, guess);
                    }
                }
            }
            if best.0 < 1.3 && long(best.1.0) {
                return Some(best.1);
            }
        }
        None
    }
}
