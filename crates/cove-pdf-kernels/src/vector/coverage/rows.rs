//! Crowded rows, measured along `LINES` lines that are exact along each.
//!
//! Up to `SORTED` edges per pixel, sorting their crossings beats going through all bins. With more, each crossing
//! changes the winding of one bin, and one pass over the bins measures every pixel. That is done a strip at a
//! time, whose bins stay in the nearest caches. The last strip may reach past the row: what is there is still
//! needed to empty the bins. More edges than an `i16` can count could overflow a bin, so there the winding is
//! kept apart.

use super::*;

/// Working space for crowded rows.
#[derive(Default)]
pub(super) struct Crowd {
    pub(super) crossings: Vec<(f64, i32)>,
    strips: Vec<Strip>,
    bins: Vec<i16>,
}

#[derive(Default)]
struct Strip {
    steep: Vec<Crossing>,
    single: Vec<(u8, u16, i16)>,
}

#[derive(Clone, Copy)]
struct Crossing {
    x: i32,
    step: i32,
    first: u8,
    last: u8,
    dir: i16,
}

const STRIP: usize = 16;

const STRIP_BINS: usize = STRIP << BINS_LOG2;

const FRACTION: u32 = 8;

/// Up to this many edges per pixel, sorting their crossings beats going through all bins.
pub(super) const SORTED: usize = 6;

fn crossed(e: &Edge, y: usize) -> std::ops::Range<usize> {
    let line = |v: f64| {
        ((v - y as f64) * LINES as f64 - 0.5)
            .ceil()
            .clamp(0.0, LINES as f64) as usize
    };
    line(e.y0)..line(e.y1)
}

fn line_at(y: usize, k: usize) -> f64 {
    y as f64 + (k as f64 + 0.5) / LINES as f64
}

/// A row along `LINES` lines, exact along each.
pub(super) fn sorted_row(
    y: usize,
    active: &[Edge],
    rule: Rule,
    crossings: &mut Vec<(f64, i32)>,
    out: &mut [f32],
) {
    let w = out.len() as f64;
    out.fill(0.0);
    for k in 0..LINES {
        crossings.clear();
        crossings.extend(
            active
                .iter()
                .filter(|e| crossed(e, y).contains(&k))
                .map(|e| (e.at(line_at(y, k)).clamp(0.0, w), e.dir)),
        );
        crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let (mut winding, mut from) = (0, 0.0);
        for &(x, dir) in crossings.iter() {
            let was = rule.holds(winding);
            winding += dir;
            match (was, rule.holds(winding)) {
                (false, true) => from = x,
                (true, false) if x > from => {
                    let last = (x.ceil() as usize).min(out.len()) - 1;
                    for (i, px) in out
                        .iter_mut()
                        .enumerate()
                        .take(last + 1)
                        .skip(from as usize)
                    {
                        *px += ((x.min((i + 1) as f64) - from.max(i as f64)) / LINES as f64) as f32;
                    }
                }
                _ => {}
            }
        }
    }
}

/// The same for any number of edges: each crossing changes the winding of one bin, and one pass over the bins measures
/// every pixel.
pub(super) fn binned_row(
    y: usize,
    active: &[Edge],
    rule: Rule,
    crowd: &mut Crowd,
    out: &mut [f32],
) {
    let count = out.len().div_ceil(STRIP);
    crowd.strips.resize_with(count, Strip::default);
    crowd.bins.resize(LINES * STRIP_BINS, 0);
    let unit = f64::from(1u32 << (BINS_LOG2 + FRACTION));
    let wide = (STRIP_BINS as i64) << FRACTION;
    let end = count as i64 * wide;
    let round = 1i64 << (FRACTION - 1);
    let mut winding = [0i32; LINES];
    for e in active {
        let lines = crossed(e, y);
        if lines.is_empty() {
            continue;
        }
        if e.slope.abs() < 512.0 {
            let far = (1i64 << 40) as f64;
            let (x, step) = (
                (e.at(line_at(y, 0)) * unit).clamp(-far, far) as i64,
                (e.slope * unit / LINES as f64) as i64,
            );
            let (a, b) = (
                x + step * lines.start as i64 + round,
                x + step * (lines.end - 1) as i64 + round,
            );
            let (a, b) = (a.min(b).div_euclid(wide), a.max(b).div_euclid(wide));
            if b < 0 {
                lines.for_each(|k| winding[k] += e.dir);
                continue;
            }
            if a >= 0 && b - a < 3 {
                for s in a..=b.min(count as i64 - 1) {
                    crowd.strips[s as usize].steep.push(Crossing {
                        x: (x - s * wide) as i32,
                        step: step as i32,
                        first: lines.start as u8,
                        last: lines.end as u8,
                        dir: e.dir as i16,
                    });
                }
                continue;
            }
        }
        for k in lines {
            let x = (e.at(line_at(y, k)) * unit).clamp(-1.0 - unit, end as f64) as i64 + round;
            if x < 0 {
                winding[k] += e.dir;
            } else if x < end {
                crowd.strips[(x / wide) as usize].single.push((
                    k as u8,
                    ((x % wide) >> FRACTION) as u16,
                    e.dir as i16,
                ));
            }
        }
    }
    let scale = 1.0 / ((LINES << BINS_LOG2) as f32);
    for (strip, out) in crowd.strips.iter_mut().zip(out.chunks_mut(STRIP)) {
        let edges = strip.steep.len() + strip.single.len();
        if edges == 0 {
            let share = winding.iter().filter(|w| rule.holds(**w)).count() as f32 / LINES as f32;
            out.fill(share);
            continue;
        }
        let bins = &mut crowd.bins[..];
        let small = edges
            + winding
                .iter()
                .map(|w| w.unsigned_abs() as usize)
                .max()
                .unwrap_or(0)
            < 1 << 15;
        let mut large = if small {
            Vec::new()
        } else {
            vec![0i32; bins.len()]
        };
        let mut add = |line: usize, bin: usize, dir: i16| {
            if small {
                bins[line * STRIP_BINS + bin] += dir
            } else {
                large[line * STRIP_BINS + bin] += i32::from(dir)
            }
        };
        for c in strip.steep.drain(..) {
            let mut x = c.x + c.step * i32::from(c.first) + round as i32;
            for line in usize::from(c.first)..usize::from(c.last) {
                let bin = (x >> FRACTION) as usize;
                if bin < STRIP_BINS {
                    add(line, bin, c.dir);
                }
                x += c.step;
            }
        }
        for (line, bin, dir) in strip.single.drain(..) {
            add(usize::from(line), usize::from(bin), dir);
        }
        out.fill(0.0);
        for (line, winding) in winding.iter_mut().enumerate() {
            let line = line * STRIP_BINS..(line + 1) * STRIP_BINS;
            for (px, at) in line.step_by(1 << BINS_LOG2).enumerate() {
                let inside = if small {
                    let mut narrow = *winding as i16;
                    let inside =
                        count_inside(&mut bins[at..at + (1 << BINS_LOG2)], &mut narrow, rule);
                    *winding = i32::from(narrow);
                    inside
                } else {
                    large[at..at + (1 << BINS_LOG2)]
                        .iter()
                        .map(|b| {
                            *winding += b;
                            u32::from(rule.holds(*winding))
                        })
                        .sum()
                };
                if let Some(px) = out.get_mut(px) {
                    *px += inside as f32 * scale;
                }
            }
        }
    }
}

fn count_inside(bins: &mut [i16], winding: &mut i16, rule: Rule) -> u32 {
    let mut count = 0u32;
    let care: i16 = if rule == Rule::EvenOdd { 1 } else { -1 };
    let (eights, _) = bins.as_chunks_mut::<8>();
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::aarch64::*;
        // SAFETY: Arm SIMD is always present on aarch64; loads and stores stay within one array of eight.
        unsafe {
            let (zero, care) = (vdupq_n_s16(0), vdupq_n_s16(care));
            let mut last = vdupq_n_s16(*winding);
            for run in eights.chunks_mut(1 << 12) {
                let mut outside = vdupq_n_u16(0);
                for eight in run {
                    let v = vld1q_s16(eight.as_ptr());
                    vst1q_s16(eight.as_mut_ptr(), zero);
                    let v = vaddq_s16(v, vextq_s16::<7>(zero, v));
                    let v = vaddq_s16(v, vextq_s16::<6>(zero, v));
                    let v = vaddq_s16(vaddq_s16(v, vextq_s16::<4>(zero, v)), last);
                    last = vdupq_laneq_s16::<7>(v);
                    outside = vsubq_u16(outside, vtstq_s16(v, care));
                }
                count += vaddlvq_u16(outside);
            }
            *winding = vgetq_lane_s16::<0>(last);
        }
    }
    #[cfg(not(target_arch = "aarch64"))]
    for bin in eights.as_flattened_mut() {
        *winding = winding.wrapping_add(std::mem::take(bin));
        count += u32::from(*winding & care != 0);
    }
    count
}
