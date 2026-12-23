//! The Markdown bar's Cursor and Hand buttons draw their icons at
//! the symbols' own proportions, never squashed into a box of another shape.

use super::*;
use prev::ui::reading::Glyph;
use prev_test_kit::rgba::Frame;

const RATIO_TOLERANCE: f64 = 0.06;
const SIZE_TOLERANCE: i64 = 3;

/// Ink box (width, height) in 2× pixels inside one button, ignoring shapes touching edges.
fn drawn_ink(frame: &Frame, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> Option<(u32, u32)> {
    const MIDDLE: u32 = 8;
    const EDGE: u32 = 3;
    let (w, h) = (x1 - x0, y1 - y0);
    let at = |x: u32, y: u32| RgbaAssert::pixel(frame, x0 + x, y0 + y);
    let mut counts = std::collections::HashMap::<[i32; 3], u32>::new();
    for y in MIDDLE..h.saturating_sub(MIDDLE) {
        for x in MIDDLE..w.saturating_sub(MIDDLE) {
            *counts.entry(at(x, y)).or_default() += 1;
        }
    }
    let fill = counts.into_iter().max_by_key(|&(_, n)| n)?.0;
    let mut strongest = 0.0_f64;
    for y in MIDDLE..h.saturating_sub(MIDDLE) {
        for x in MIDDLE..w.saturating_sub(MIDDLE) {
            strongest = strongest.max(RgbaAssert::distance(at(x, y), fill));
        }
    }
    if strongest < 40. {
        return None;
    }
    let ink: Vec<bool> = (0..h * w)
        .map(|i| RgbaAssert::distance(at(i % w, i / w), fill) >= strongest * 0.25)
        .collect();
    let mut seen = vec![false; ink.len()];
    let (mut ix0, mut iy0, mut ix1, mut iy1) = (u32::MAX, u32::MAX, 0, 0);
    for start in 0..ink.len() {
        if !ink[start] || seen[start] {
            continue;
        }
        let (mut shape, mut stack) = (vec![start], vec![start]);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as u32 % w) as i64, (i as u32 / w) as i64);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= i64::from(w) || ny >= i64::from(h) {
                    continue;
                }
                let n = (ny as u32 * w + nx as u32) as usize;
                if ink[n] && !seen[n] {
                    seen[n] = true;
                    shape.push(n);
                    stack.push(n);
                }
            }
        }
        if shape.iter().any(|&i| {
            let (x, y) = (i as u32 % w, i as u32 / w);
            x < EDGE || y < EDGE || x + EDGE >= w || y + EDGE >= h
        }) {
            continue;
        }
        for i in shape {
            let (x, y) = (i as u32 % w, i as u32 / w);
            ix0 = ix0.min(x);
            iy0 = iy0.min(y);
            ix1 = ix1.max(x + 1);
            iy1 = iy1.max(y + 1);
        }
    }
    (ix1 > ix0).then(|| (ix1 - ix0, iy1 - iy0))
}

#[test]
fn ui_invariant_markdown_cursor_and_hand_keep_their_proportions() {
    ui::motion::set_reduced(true);
    let wanted = [Glyph::Select, Glyph::Hand].map(|g| {
        let (w, h) = ui::reading::window_ink_size(g).expect("symbol ink");
        (g, w, h)
    });
    let mut failures = Vec::new();
    for fullscreen in [false, true] {
        let mut md = markdown_app(1040.);
        if fullscreen {
            md.frame(0., FULL_SCREEN, true);
        }
        let doc = md.doc();
        let place = if fullscreen { "full-screen" } else { "window" };
        for (theme_name, dark) in [("light", false), ("dark", true)] {
            let theme = cove_theme(dark);
            let frames: Vec<_> = [false, true]
                .into_iter()
                .map(|pan| {
                    md.send(Message::Markdown(doc, M::SetPanMode(pan)));
                    render_app_rgba(&mut md, theme.clone())
                })
                .collect();
            let pair = RgbaAssert::changed_box(&frames[0], &frames[1], 2 * 80, 6.)
                .unwrap_or_else(|| panic!("{place} {theme_name}: no Cursor/Hand pair found"));
            let (x0, y0, x1, y1) = pair;
            assert!(
                (128..=144).contains(&(x1 - x0)) && (48..=56).contains(&(y1 - y0)),
                "{place} {theme_name}: {pair:?}"
            );
            let mid = (x0 + x1) / 2;
            let halves = [(x0, y0, mid, y1), (mid, y0, x1, y1)];
            for (pan, frame) in [false, true].into_iter().zip(&frames) {
                for (&(glyph, want_w, want_h), half) in wanted.iter().zip(halves) {
                    let chosen = if (glyph == Glyph::Hand) == pan {
                        "chosen"
                    } else {
                        "not chosen"
                    };
                    let label = format!("{place} {theme_name} {glyph:?} {chosen}");
                    let Some((w, h)) = drawn_ink(frame, half) else {
                        failures.push(format!("{label}: no ink found"));
                        continue;
                    };
                    let (want, got) = (
                        f64::from(want_w) / f64::from(want_h),
                        f64::from(w) / f64::from(h),
                    );
                    if (got / want - 1.).abs() > RATIO_TOLERANCE
                        || (i64::from(w) - i64::from(want_w)).abs() > SIZE_TOLERANCE
                        || (i64::from(h) - i64::from(want_h)).abs() > SIZE_TOLERANCE
                    {
                        failures.push(format!("{label}: drawn {w}×{h} ({got:.3}) vs symbol {want_w}×{want_h} ({want:.3})"));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Markdown pointer icons are stretched:\n{}",
        failures.join("\n")
    );
}
