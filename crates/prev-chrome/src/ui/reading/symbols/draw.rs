//! The icons' masks, made before the program is built.

use super::*;

/// `asked.txt` in masks: each of its keys on a line, then the mask's width,
/// its height and its alpha.
#[cfg(not(feature = "mac-icons"))]
const DRAWN: &[u8] = include_bytes!("../../reading_icons/icons.bin");
/// The Mac app's own instead, as a Mac drew them. Apple allows its artwork
/// only on its own systems, so it is never kept with the source, and a
/// program meant for other people is built without this.
#[cfg(feature = "mac-icons")]
const DRAWN: &[u8] = include_bytes!(env!("COVE_MAC_ICONS"));

/// `[width, height]`, then the alpha, for a key of `asked.txt`.
fn mask(asked: &str) -> Option<Vec<u8>> {
    let mut rest = DRAWN;
    while !rest.is_empty() {
        let line = rest.iter().position(|&byte| byte == b'\n')?;
        let (key, drawn) = (&rest[..line], &rest[line + 1..]);
        let [width, height, ..] = *drawn else {
            return None;
        };
        let end = 2 + usize::from(width) * usize::from(height);
        if key == asked.as_bytes() {
            return drawn.get(..end).map(<[u8]>::to_vec);
        }
        rest = drawn.get(end..)?;
    }
    debug_assert!(
        asked.contains(" prev."),
        "add \"{asked}\" to asked.txt, and run packaging/windows/make-icons.py"
    );
    None
}

impl SymbolWeight {
    /// Its word in `asked.txt`.
    fn word(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Medium => "medium",
            Self::Light => "light",
        }
    }
}

pub(super) fn render_baseline_mask(
    name: &str,
    point: f64,
    baseline_point: f64,
    weight: SymbolWeight,
    canvas_h: usize,
) -> Option<Vec<u8>> {
    let weight = weight.word();
    mask(&format!(
        "baseline {name} {point} {baseline_point} {weight} {canvas_h}"
    ))
}

pub(super) fn render_windowed_mask(name: &str, pixels: f64, center_rows: usize) -> Option<Vec<u8>> {
    mask(&format!("windowed {name} {pixels} {center_rows}"))
}

pub(super) fn render_centered_square_mask(
    name: &str,
    point: f64,
    weight: SymbolWeight,
    side_px: usize,
    fit_box_pt: f64,
) -> Option<Vec<u8>> {
    let weight = weight.word();
    mask(&format!(
        "square {name} {point} {weight} {side_px} {fit_box_pt}"
    ))
}

/// A stamp's words, drawn once with Windows' fonts, including fallback glyphs for
/// the user's calendar and numbering system.
pub fn stamp_text(value: &str, ink: [u8; 3]) -> Option<prev_pdf::engine::Bitmap> {
    const MARGIN: usize = 4;
    let text = prev_windows::text::mask(value, 144, prev_windows::text::MEDIUM)?;
    let (width, height) = (text.width + 2 * MARGIN, text.height + 2 * MARGIN);
    let mut pixels = [ink[0], ink[1], ink[2], 0].repeat(width * height);
    for (y, row) in text.alpha.chunks_exact(text.width).enumerate() {
        for (x, &alpha) in row.iter().enumerate() {
            pixels[((y + MARGIN) * width + x + MARGIN) * 4 + 3] = alpha;
        }
    }
    Some(prev_pdf::engine::Bitmap {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        pixels,
    })
}
