//! Premium pass F: the one contrast regression from the outside check of the
//! overnight pass (`work/Premium pass F - Soft Stone contrast (spec).md`).
//! Measured on the drawn window, the way the outside check measured it.
//! Synthetic files only.

use super::*;
use prev_store::settings::{ColorChoice, CoveTone};

/// The outside check's colour reading of one region of a 2× drawn window
/// (`sample_fg_bg` in `work/premium-pass/measure.py`): the background is the
/// region's median colour; the ink is the median of the pixels furthest from
/// it, among those more than 22 levels away. Returns (ink, background, ratio).
fn rendered_ink(rgba: &[u8], width: u32, height: u32, region: Rectangle) -> ([u8; 3], [u8; 3], f64) {
    let at = |v: f32, most: u32| ((v * 2.).round().max(0.) as u32).min(most);
    let (x0, y0) = (at(region.x, width - 1), at(region.y, height - 1));
    let x1 = at(region.x + region.width, width).max(x0 + 1);
    let y1 = at(region.y + region.height, height).max(y0 + 1);
    let mut crop = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * width + x) * 4) as usize;
            crop.push([rgba[i] as f64, rgba[i + 1] as f64, rgba[i + 2] as f64]);
        }
    }
    let median = |pixels: &[[f64; 3]]| {
        let mut out = [0.; 3];
        for (c, slot) in out.iter_mut().enumerate() {
            let mut v: Vec<f64> = pixels.iter().map(|p| p[c]).collect();
            v.sort_by(f64::total_cmp);
            let n = v.len();
            *slot = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2. };
        }
        out
    };
    let bg = median(&crop);
    let dist = |p: &[f64; 3]| ((p[0] - bg[0]).powi(2) + (p[1] - bg[1]).powi(2) + (p[2] - bg[2]).powi(2)).sqrt();
    let ink: Vec<[f64; 3]> = crop.iter().copied().filter(|p| dist(p) > 22.).collect();
    let (pool, k) = if ink.len() >= 6 {
        (ink.clone(), (ink.len() / 8).clamp(6, 28))
    } else {
        (crop.clone(), (crop.len() / 30).clamp(6, 24))
    };
    let mut pool = pool;
    pool.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
    let fg = median(&pool[pool.len() - k.min(pool.len())..]);
    let byte = |c: [f64; 3]| c.map(|v| v.round().clamp(0., 255.) as u8);
    let (fg, bg) = (byte(fg), byte(bg));
    let ratio = ui::scheme::contrast_ratio(
        Color::from_rgb8(fg[0], fg[1], fg[2]),
        Color::from_rgb8(bg[0], bg[1], bg[2]),
    );
    (fg, bg, ratio)
}

/// F1: in dark mode the light-only paper choices (Warm Cream, Soft Stone)
/// stay dimmed, but both labels, chosen or not, keep 4.5:1 text contrast in
/// drawn ink, whichever accent the theme is built from (Cove, a System blue,
/// a yellow Custom accent), and the "Used in light mode." note stays.
#[test]
fn ui_invariant_dark_light_only_tone_labels_keep_text_contrast() {
    let mut start = start_app(960., true);
    start.prev.windows.get_mut(&start.id).unwrap().settings_open = true;
    start.prev.settings_tab = settings_view::SettingsTab::Appearance;
    start.prev.settings.set_color_choice(ColorChoice::Cove);
    let accents = [
        ("Cove", ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true)),
        (
            "System blue",
            ui::scheme::theme("System".into(), Color::from_rgb8(0x00, 0x7A, 0xFF), true, false),
        ),
        (
            "Custom yellow",
            ui::scheme::theme("Custom".into(), Color::from_rgb8(0xF9, 0xA8, 0x25), true, false),
        ),
    ];
    let mut failures = Vec::new();
    for (accent, theme) in accents {
        for chosen in [CoveTone::WarmCream, CoveTone::SoftStone] {
            start.prev.settings.cove_tone = chosen;
            start.prev.theme = theme.clone();
            start.settle(vec![]);
            let texts: Vec<String> =
                laid_out_labels(&mut start).into_iter().map(|(t, _)| t).collect();
            assert!(texts.iter().any(|t| t == "Used in light mode."), "{accent}: {texts:?}");
            let (w, h, rgba) = render_app_rgba(&mut start, theme.clone());
            for (label, value) in [("Warm Cream", CoveTone::WarmCream), ("Soft Stone", CoveTone::SoftStone)] {
                let bounds = label_bounds(&mut start, label)
                    .unwrap_or_else(|| panic!("{accent}: no {label} label"));
                // A 24-point band around the label, inside its 40-point segment,
                // as the outside check's probe box was.
                let region = Rectangle {
                    x: bounds.x - 6.,
                    y: bounds.center_y() - 12.,
                    width: bounds.width + 12.,
                    height: 24.,
                };
                let (fg, bg, ratio) = rendered_ink(&rgba, w, h, region);
                let state = if value == chosen { "chosen" } else { "not chosen" };
                println!(
                    "F1 {accent:13} {label:10} {state:10} ink #{:02X}{:02X}{:02X} on #{:02X}{:02X}{:02X} = {ratio:.2}:1",
                    fg[0], fg[1], fg[2], bg[0], bg[1], bg[2]
                );
                if ratio < 4.5 {
                    failures.push(format!("{accent} {label} ({state}): {ratio:.2}:1"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "dark paper-tone labels below 4.5:1: {failures:?}");
}
