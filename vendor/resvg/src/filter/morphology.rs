// Copyright 2020 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::ImageRefMut;
use rgb::RGBA8;
use usvg::filter::MorphologyOperator;

/// Applies a morphology filter.
///
/// `src` pixels should have a **premultiplied alpha**.
///
/// # Allocations
///
/// This method will allocate a copy of the `src` image as a back buffer.
pub fn apply(operator: MorphologyOperator, rx: f32, ry: f32, src: ImageRefMut) {
    // No point in making matrix larger than image.
    let columns = std::cmp::min((rx.ceil() as u32).saturating_mul(2), src.width) as usize;
    let rows = std::cmp::min((ry.ceil() as u32).saturating_mul(2), src.height) as usize;
    let width = src.width as usize;

    // The smallest value of a rectangle is the smallest of its rows' smallest
    // values, so the two directions are done one after the other.
    let mut buf = vec![RGBA8::default(); src.data.len()];
    match operator {
        MorphologyOperator::Erode => {
            for (line, out) in src.data.chunks(width).zip(buf.chunks_mut(width)) {
                slide(line, out, 1, columns, 255, u8::min);
            }
            slide(&buf, src.data, width, rows, 255, u8::min);
        }
        MorphologyOperator::Dilate => {
            for (line, out) in src.data.chunks(width).zip(buf.chunks_mut(width)) {
                slide(line, out, 1, columns, 0, u8::max);
            }
            slide(&buf, src.data, width, rows, 0, u8::max);
        }
    }
}

/// Picks the smallest or largest values of the `window` lines around each
/// line of `unit` pixels: half of them before it, the rest from it on. Lines
/// past the edges do not count. The work is the same for every window.
fn slide(
    src: &[RGBA8],
    out: &mut [RGBA8],
    unit: usize,
    window: usize,
    nothing: u8,
    pick: impl Fn(u8, u8) -> u8 + Copy,
) {
    let nothing = RGBA8::new(nothing, nothing, nothing, nothing);
    let merge = |into: &mut [RGBA8], from: &[RGBA8]| {
        for (a, b) in into.iter_mut().zip(from) {
            *a = RGBA8::new(pick(a.r, b.r), pick(a.g, b.g), pick(a.b, b.b), pick(a.a, b.a));
        }
    };
    let before = window / 2;
    let line = |at: usize| {
        let at = at.checked_sub(before)? * unit;
        src.get(at..at + unit)
    };

    // Per block of `window` lines: what lies from each line to the end of
    // the block, and what follows after the block.
    let mut rest = vec![nothing; window * unit];
    let mut after = vec![nothing; unit];
    for (block, out) in out.chunks_mut(window * unit).enumerate() {
        let start = block * window;
        after.fill(nothing);
        for at in (0..window).rev() {
            if let Some(line) = line(start + at) {
                merge(&mut after, line);
            }
            rest[at * unit..][..unit].copy_from_slice(&after);
        }
        after.fill(nothing);
        for (at, out) in out.chunks_mut(unit).enumerate() {
            if at > 0 {
                if let Some(line) = line(start + at + window - 1) {
                    merge(&mut after, line);
                }
            }
            out.copy_from_slice(&rest[at * unit..][..unit]);
            merge(out, &after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The filter as it was: every dot of the rectangle for every dot.
    fn by_hand(operator: MorphologyOperator, radius: u32, (w, h): (i32, i32), src: &[RGBA8]) -> Vec<RGBA8> {
        let columns = (radius as i32 * 2).min(w);
        let rows = (radius as i32 * 2).min(h);
        let erode = operator == MorphologyOperator::Erode;
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let start = if erode { 255 } else { 0 };
                let mut found = RGBA8::new(start, start, start, start);
                for ty in (y - rows / 2).max(0)..(y - rows / 2 + rows).min(h) {
                    for tx in (x - columns / 2).max(0)..(x - columns / 2 + columns).min(w) {
                        let p = src[(ty * w + tx) as usize];
                        let pick = if erode { u8::min } else { u8::max };
                        found = RGBA8::new(
                            pick(found.r, p.r),
                            pick(found.g, p.g),
                            pick(found.b, p.b),
                            pick(found.a, p.a),
                        );
                    }
                }
                out.push(found);
            }
        }
        out
    }

    #[test]
    fn both_directions_in_turn_give_the_same_dots() {
        let mut seed = 7u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        for (w, h) in [(23, 17), (5, 40), (1, 9), (16, 1)] {
            let src: Vec<RGBA8> = (0..w * h)
                .map(|_| RGBA8::new(random(), random(), random(), random()))
                .collect();
            for operator in [MorphologyOperator::Erode, MorphologyOperator::Dilate] {
                for radius in 1..=9 {
                    let mut dots = src.clone();
                    let image = ImageRefMut::new(w as u32, h as u32, &mut dots);
                    apply(operator, radius as f32, radius as f32, image);
                    let expected = by_hand(operator, radius, (w, h), &src);
                    assert!(dots == expected, "{operator:?} {radius} at {w} x {h}");
                }
            }
        }
    }
}
