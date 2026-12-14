//! Wish #153 pin: The reader looked at four Laser pictures and said "c for sure".
//! Option C is a slim pointer pen at the lower left shining a short beam onto
//! a small dot. This fixes its drawn size and line weight so a later change
//! cannot quietly redraw it.

use super::*;

/// (width, height, ink box width, ink box height, ink box left, ink box top,
/// ink area in px) of a mask, counting pixels at least a quarter covered.
fn measure(mask: &[u8]) -> (usize, usize, usize, usize, usize, usize, f32) {
    let (w, h) = (usize::from(mask[0]), usize::from(mask[1]));
    let alpha = &mask[2..2 + w * h];
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, &a) in alpha.iter().enumerate() {
        if a >= 64 {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    let area = alpha.iter().map(|&a| f32::from(a) / 255.).sum();
    (w, h, x1 - x0, y1 - y0, x0, y0, area)
}

/// Ink across one row, in px: on the beam's middle row this is the beam's
/// line weight measured sideways (the true weight times √2 on a 45° line).
fn row_ink(mask: &[u8], row: usize) -> f32 {
    let w = usize::from(mask[0]);
    mask[2 + row * w..2 + (row + 1) * w]
        .iter()
        .map(|&a| f32::from(a) / 255.)
        .sum()
}

#[test]
fn ui_invariant_laser_icon_is_option_c_as_chosen() {
    let (bar, tile) = ui::reading::laser_pin_masks();
    // PDF (Windowed) bar: trimmed to its drawn width, 37 × 37 px of ink
    // at 2×, on the bar's usual 70 px tall mask.
    let (w, h, iw, ih, ix, iy, area) = measure(bar);
    assert_eq!((w, h, iw, ih, ix, iy), (37, 70, 37, 37, 0, 18), "bar ink box");
    assert!((area - 215.3).abs() < 3.0, "bar ink area {area:.1}");
    // Line weight: the beam crosses row 31 alone, 3.6 px sideways, which is
    // a 2.5 px (1.25 pt) stroke on the 45° line, the Light symbols' weight.
    let beam = row_ink(bar, 31);
    assert!((beam - 3.63).abs() < 0.15, "beam line weight {beam:.2}");
    // 18 pt tile (⋯ menu, Customize, Laser options): 31 × 31 px of ink.
    let (tw, th, tiw, tih, tix, tiy, tarea) = measure(tile);
    assert_eq!((tw, th, tiw, tih, tix, tiy), (36, 36, 31, 31, 1, 4), "tile ink box");
    assert!((tarea - 150.1).abs() < 3.0, "tile ink area {tarea:.1}");
}
