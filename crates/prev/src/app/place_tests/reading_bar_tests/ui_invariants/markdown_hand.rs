//! Wish #147: the Markdown bar's Cursor and Hand buttons draw their icons at
//! the symbols' own proportions, never squashed into a box of another shape.
//! Measured on the drawn 2× window. Synthetic files only.

use super::*;
use prev::ui::reading::Glyph;

/// How far a drawn icon's width-to-height ratio may drift from its symbol's.
const RATIO_TOLERANCE: f64 = 0.06;
/// How many 2× pixels a drawn icon's ink box may differ from its symbol's.
const SIZE_TOLERANCE: i64 = 3;

type Frame = (u32, u32, Vec<u8>);

fn pixel(frame: &Frame, x: u32, y: u32) -> [i32; 3] {
    let i = ((y * frame.0 + x) * 4) as usize;
    [
        frame.2[i] as i32,
        frame.2[i + 1] as i32,
        frame.2[i + 2] as i32,
    ]
}

fn distance(a: [i32; 3], b: [i32; 3]) -> f64 {
    let d = |c: usize| f64::from(a[c] - b[c]);
    (d(0).powi(2) + d(1).powi(2) + d(2).powi(2)).sqrt()
}

/// The box (x0, y0, x1, y1) in 2× pixels where two frames of the bar differ:
/// turning Hand on and off swaps the chosen look of the two buttons, so this
/// is the Cursor and Hand pair.
fn changed_box(a: &Frame, b: &Frame, band: u32) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..band.min(a.1) {
        for x in 0..a.0 {
            if distance(pixel(a, x, y), pixel(b, x, y)) > 6. {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

/// The ink box (width, height) of the icon drawn inside one button, in 2×
/// pixels. The fill is the most common colour in the middle of the button
/// and the strongest ink is the furthest colour from it there; ink is every
/// pixel at least a quarter of the way from the fill to that strongest ink,
/// matching `window_ink_size`. Shapes reaching the button's edge (its own
/// outline, shadow and rounded corners) are left out.
fn drawn_ink(frame: &Frame, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> Option<(u32, u32)> {
    const MIDDLE: u32 = 8;
    const EDGE: u32 = 3;
    let (w, h) = (x1 - x0, y1 - y0);
    let middle = |x: u32, y: u32| x >= MIDDLE && x + MIDDLE < w && y >= MIDDLE && y + MIDDLE < h;
    let at = |x: u32, y: u32| pixel(frame, x0 + x, y0 + y);
    let mut counts = std::collections::HashMap::<[i32; 3], u32>::new();
    for y in 0..h {
        for x in 0..w {
            if middle(x, y) {
                *counts.entry(at(x, y)).or_default() += 1;
            }
        }
    }
    let fill = counts.into_iter().max_by_key(|&(_, n)| n)?.0;
    let mut strongest: f64 = 0.;
    for y in 0..h {
        for x in 0..w {
            if middle(x, y) {
                strongest = strongest.max(distance(at(x, y), fill));
            }
        }
    }
    if strongest < 40. {
        return None;
    }
    let ink: Vec<bool> = (0..h * w)
        .map(|i| distance(at(i % w, i / w), fill) >= strongest * 0.25)
        .collect();
    let mut seen = vec![false; ink.len()];
    let (mut ix0, mut iy0, mut ix1, mut iy1) = (u32::MAX, u32::MAX, 0, 0);
    for start in 0..ink.len() {
        if !ink[start] || seen[start] {
            continue;
        }
        let mut shape = vec![start];
        let mut stack = vec![start];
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
        let edge = |i: &usize| {
            let (x, y) = (*i as u32 % w, *i as u32 / w);
            x < EDGE || y < EDGE || x + EDGE >= w || y + EDGE >= h
        };
        if shape.iter().any(edge) {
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

/// Saves the full window and a 2× crop of the Cursor and Hand pair when
/// `PREV_MD_HAND_OUT` names a folder (review pictures only).
fn keep_pictures(frame: &Frame, pair: (u32, u32, u32, u32), name: &str) {
    let Some(out) = std::env::var_os("PREV_MD_HAND_OUT") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let picture = ::image::RgbaImage::from_raw(frame.0, frame.1, frame.2.clone()).unwrap();
    picture
        .save(out.join(format!("{name}-window.png")))
        .unwrap();
    let (x0, y0, x1, y1) = pair;
    let pad = 24;
    let (cx, cy) = (x0.saturating_sub(pad), y0.saturating_sub(pad));
    let (cw, ch) = ((x1 + pad).min(frame.0) - cx, (y1 + pad).min(frame.1) - cy);
    let crop = ::image::imageops::crop_imm(&picture, cx, cy, cw, ch).to_image();
    crop.save(out.join(format!("{name}-pair-2x.png"))).unwrap();
    ::image::imageops::resize(
        &crop,
        cw * 4,
        ch * 4,
        ::image::imageops::FilterType::Nearest,
    )
    .save(out.join(format!("{name}-pair-enlarged.png")))
    .unwrap();
}

/// The Cursor and Hand icons in the Markdown bar keep the width-to-height
/// ratio and size of their symbols, chosen or not, in a window and in full
/// screen, light and dark (wish #147: "the hands on the md are stretched").
#[test]
fn ui_invariant_markdown_cursor_and_hand_keep_their_proportions() {
    ui::motion::set_reduced(true);
    let light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
    let dark = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true);
    let wanted = [Glyph::Select, Glyph::Hand].map(|glyph| {
        let (w, h) = ui::reading::window_ink_size(glyph).expect("symbol ink");
        (glyph, w, h)
    });
    let mut failures = Vec::new();
    for fullscreen in [false, true] {
        let mut md = markdown_app(1040.);
        if fullscreen {
            md.frame(0., FULL_SCREEN, true);
        }
        let doc = md.doc();
        for (theme_name, theme) in [("light", &light), ("dark", &dark)] {
            let mut frames = Vec::new();
            for pan in [false, true] {
                md.deliver(vec![Message::Markdown(doc, M::SetPanMode(pan))]);
                md.settle(vec![]);
                frames.push(render_app_rgba(&mut md, theme.clone()));
            }
            let place = if fullscreen { "full-screen" } else { "window" };
            let pair = changed_box(&frames[0], &frames[1], 2 * 80)
                .unwrap_or_else(|| panic!("{place} {theme_name}: no Cursor and Hand pair found"));
            let (x0, y0, x1, y1) = pair;
            assert!(
                (128..=144).contains(&(x1 - x0)) && (48..=56).contains(&(y1 - y0)),
                "{place} {theme_name}: the changed area {pair:?} is not the 68 × 26 pt pair"
            );
            let middle = (x0 + x1) / 2;
            let halves = [(x0, y0, middle, y1), (middle, y0, x1, y1)];
            for (pan, frame) in [false, true].into_iter().zip(&frames) {
                let state = if pan { "hand-on" } else { "hand-off" };
                keep_pictures(frame, pair, &format!("{place}-{theme_name}-{state}"));
                for (&(glyph, want_w, want_h), half) in wanted.iter().zip(halves) {
                    let chosen = (glyph == Glyph::Hand) == pan;
                    let label = format!(
                        "{place} {theme_name} {glyph:?} {}",
                        if chosen { "chosen" } else { "not chosen" }
                    );
                    let Some((w, h)) = drawn_ink(frame, half) else {
                        failures.push(format!("{label}: no ink found"));
                        continue;
                    };
                    let want = f64::from(want_w) / f64::from(want_h);
                    let got = f64::from(w) / f64::from(h);
                    let drift = (got / want - 1.).abs();
                    let off_w = (i64::from(w) - i64::from(want_w)).abs();
                    let off_h = (i64::from(h) - i64::from(want_h)).abs();
                    eprintln!(
                        "{label}: drawn {w} × {h} px (ratio {got:.3}), symbol {want_w} × {want_h} px (ratio {want:.3}), drift {:.1}%",
                        drift * 100.
                    );
                    if drift > RATIO_TOLERANCE || off_w > SIZE_TOLERANCE || off_h > SIZE_TOLERANCE {
                        failures.push(format!(
                            "{label}: drawn {w} × {h} px (ratio {got:.3}) but the symbol is \
                             {want_w} × {want_h} px (ratio {want:.3})"
                        ));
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
