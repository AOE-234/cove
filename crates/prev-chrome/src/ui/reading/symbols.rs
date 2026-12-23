//! The icons as alpha masks, two pixels to the point. They go by the names
//! Apple gave its own. Each mask is read once per process, and each picture of
//! one in a colour is kept while it is in use.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use iced::widget::image::Handle;

mod draw;

pub use draw::stamp_text;
use draw::{render_baseline_mask, render_centered_square_mask, render_windowed_mask};

use super::{BarScale, Glyph, MarkGlyph};

/// Standard reading-bar mask height in pixels (26 pt).
const STANDARD_HEIGHT: usize = 52;
/// Markup-strip square mask side in pixels (15 pt).
const MARK_SIDE: usize = 30;
/// Point size matching the locked 50 px glyph scale on a 52 px canvas.
const STANDARD_POINT: f64 = 14.0;
const READING_SYMBOL_COUNT: usize = 23;
/// Apple's set has one icon for two pages side by side and for a split view.
const TWO_PAGES: &str = if cfg!(feature = "mac-icons") {
    "rectangle.split.2x1"
} else {
    "two.pages"
};

#[derive(Clone, Copy)]
enum SymbolWeight {
    Regular,
    Medium,
    Light,
}

/// Standard slots first, followed by Windowed slots in the same order.
static GLYPH_CACHE: [OnceLock<Option<Vec<u8>>>; READING_SYMBOL_COUNT * 2] =
    [const { OnceLock::new() }; READING_SYMBOL_COUNT * 2];

/// One cache slot per markup-strip symbol.
static MARK_CACHE: [OnceLock<Option<Vec<u8>>>; 9] = [const { OnceLock::new() }; 9];

/// The reading bar's symbol for `(glyph, scale)`.
pub(super) fn glyph_mask(glyph: Glyph, scale: BarScale) -> Option<&'static [u8]> {
    let (slot, name, pixels, center_rows) = match glyph {
        Glyph::Back => (0, "chevron.left", 36.25, 69),
        Glyph::Forward => (1, "chevron.right", 37.75, 69),
        Glyph::Search => (2, "magnifyingglass", 28.0, 69),
        Glyph::Assistant => (3, super::document::ASSISTANT_SYMBOL, 38.25, 66),
        Glyph::Width => (4, "arrow.left.and.right.square", 38.25, 70),
        Glyph::Page => (5, "arrow.up.and.down.square", 38.25, 70),
        Glyph::Info => (6, "info.circle", 37.5, 67),
        Glyph::Share => (7, "square.and.arrow.up", 38.25, 63),
        Glyph::OneColumn => (8, "rectangle.portrait", 38.75, 67),
        Glyph::TwoPages => (9, TWO_PAGES, 47.5, 67),
        Glyph::Bookmark => (10, "bookmark", 39.75, 67),
        Glyph::Bookmarked => (11, "bookmark.fill", 39.75, 67),
        Glyph::Undo => (12, "arrow.uturn.backward", 38.5, 69),
        Glyph::Redo => (13, "arrow.uturn.forward", 38.75, 69),
        Glyph::Select => (14, "cursorarrow", 39.0, 66),
        Glyph::Hand => (15, "hand.raised", 38.5, 66),
        Glyph::ZoomOut => (16, "minus.magnifyingglass", 42.5, 67),
        Glyph::ZoomIn => (17, "plus.magnifyingglass", 42.5, 67),
        Glyph::SearchTool => (18, "magnifyingglass", 38.25, 69),
        Glyph::ClearSearch => (19, "xmark.circle.fill", 28.0, 69),
        Glyph::Split => (21, "rectangle.split.2x1", 43., 67),
        Glyph::AddNote => (20, "note.text.badge.plus", 38.25, 67),
        // Typing at a text cursor, unlike Markup's pencil.
        Glyph::Edit => (22, "character.cursor.ibeam", 38.25, 67),
        Glyph::Laser
        | Glyph::Sidebar
        | Glyph::Rotate
        | Glyph::Pen
        | Glyph::More
        | Glyph::RotateLeft => return None,
    };
    let slot = match scale {
        BarScale::Standard => slot,
        BarScale::Windowed => slot + READING_SYMBOL_COUNT,
    };
    GLYPH_CACHE[slot]
        .get_or_init(|| match scale {
            BarScale::Standard => {
                let (point, baseline, weight) = match glyph {
                    Glyph::Search | Glyph::ClearSearch => (10.5, 10.5, SymbolWeight::Regular),
                    Glyph::ZoomOut | Glyph::ZoomIn => (12.2, STANDARD_POINT, SymbolWeight::Regular),
                    Glyph::Hand => (STANDARD_POINT, STANDARD_POINT, SymbolWeight::Light),
                    _ => (STANDARD_POINT, STANDARD_POINT, SymbolWeight::Regular),
                };
                render_baseline_mask(name, point, baseline, weight, STANDARD_HEIGHT)
            }
            BarScale::Windowed => render_windowed_mask(name, pixels, center_rows),
        })
        .as_deref()
}

/// Clears a small circular knockout at the bottom-right of a square alpha mask
/// and stamps a crisp anti-aliased `×` badge (Stroke Eraser).
fn stamp_x_badge(mask: &mut [u8]) {
    if mask.len() < 2 {
        return;
    }
    let w = usize::from(mask[0]);
    let h = usize::from(mask[1]);
    if w == 0 || w != h || mask.len() != 2 + w * h {
        return;
    }
    let side = w as f32;
    let unit = side / 15.0; // 15 pt reference box
    let cx = 12.0 * unit;
    let cy = 12.0 * unit;
    let clear_r = 3.75 * unit;
    let arm = 2.25 * unit;
    let half_w = 0.70 * unit; // 1.4 pt stroke with round caps

    let dist_segment = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let (vx, vy) = (bx - ax, by - ay);
        let (wx, wy) = (px - ax, py - ay);
        let len2 = vx * vx + vy * vy;
        let t = if len2 > 0.0 {
            ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (wx - t * vx).hypot(wy - t * vy)
    };

    let pixels = &mut mask[2..];
    for py in 0..h {
        for px in 0..w {
            let mut keep_sum = 0.0_f32;
            let mut cross_sum = 0.0_f32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = px as f32 + (sx as f32 + 0.5) * 0.25;
                    let fy = py as f32 + (sy as f32 + 0.5) * 0.25;
                    if (fx - cx).hypot(fy - cy) >= clear_r {
                        keep_sum += 1.0;
                    }
                    let d1 = dist_segment(fx, fy, cx - arm, cy - arm, cx + arm, cy + arm);
                    let d2 = dist_segment(fx, fy, cx - arm, cy + arm, cx + arm, cy - arm);
                    if d1.min(d2) <= half_w {
                        cross_sum += 1.0;
                    }
                }
            }
            let keep = keep_sum / 16.0;
            let cross = cross_sum / 16.0;
            let base = f32::from(pixels[py * w + px]) * keep;
            let out = base.max(cross * 255.0).round().clamp(0.0, 255.0) as u8;
            pixels[py * w + px] = out;
        }
    }
}

/// A markup-strip symbol, 30 pixels square.
pub(super) fn mark_mask(mark: MarkGlyph) -> Option<&'static [u8]> {
    let (slot, name, badge_x) = match mark {
        MarkGlyph::Pen => (0, "pencil", false),
        MarkGlyph::Eraser => (7, "eraser", false),
        MarkGlyph::EraserObject => (8, "eraser", true),
        MarkGlyph::Highlight => (1, "highlighter", false),
        MarkGlyph::Text => (2, "textformat", false),
        MarkGlyph::Shape => (3, "square.on.circle", false),
        MarkGlyph::Note => (4, "note.text", false),
        MarkGlyph::Sign => (5, "signature", false),
        MarkGlyph::Redact => (6, "rectangle.fill", false),
    };
    MARK_CACHE[slot]
        .get_or_init(|| {
            let mut mask =
                render_centered_square_mask(name, 13.0, SymbolWeight::Regular, MARK_SIDE, 14.0)?;
            if badge_x {
                stamp_x_badge(&mut mask);
            }
            Some(mask)
        })
        .as_deref()
}

pub(super) fn tab_mask(failed: bool) -> Option<&'static [u8]> {
    static CACHE: [OnceLock<Option<Vec<u8>>>; 2] = [const { OnceLock::new() }; 2];
    CACHE[usize::from(failed)]
        .get_or_init(|| {
            let (name, size) = if failed {
                ("exclamationmark.circle.fill", 12)
            } else {
                ("plus", 11)
            };
            render_centered_square_mask(
                name,
                size as f64,
                SymbolWeight::Regular,
                size * 2,
                size as f64,
            )
        })
        .as_deref()
}

/// Tinted symbols kept before starting afresh. A window shows a few dozen; a
/// fading or changing colour leaves the rest behind.
pub(super) const TINTED_LIMIT: usize = 256;

/// Any symbol in `color`, in a square `side_pt` points across.
pub(crate) fn tinted_symbol(
    name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
    color: iced::Color,
) -> Option<Handle> {
    // The graphics card takes in a handle made anew as another picture, so
    // each one is kept for the frames after it.
    thread_local! {
        static TINTED: RefCell<HashMap<(SymbolKey, [u8; 4]), Handle>> = RefCell::default();
    }
    let ink = color.into_rgba8();
    let key = (symbol_key(name, point, side_pt, medium), ink);
    if let Some(made) = TINTED.with_borrow(|made| made.get(&key).cloned()) {
        return Some(made);
    }
    let (w, h, pixels) = symbol_alpha(name, point, side_pt, medium)?;
    let [r, g, b, a] = ink;
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &alpha in pixels.iter() {
        let out_a = ((u16::from(alpha) * u16::from(a) + 127) / 255) as u8;
        rgba.extend_from_slice(&[r, g, b, out_a]);
    }
    let handle = Handle::from_rgba(w, h, rgba);
    TINTED.with_borrow_mut(|made| {
        if made.len() >= TINTED_LIMIT {
            made.clear();
        }
        made.insert(key, handle.clone());
    });
    Some(handle)
}

/// Where a symbol drawn by [`super::symbol`] has ink across its square,
/// in points from the square's left edge.
pub fn symbol_ink(
    name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
) -> Option<(f32, f32)> {
    let (w, h, pixels) = symbol_alpha(name, point, side_pt, medium)?;
    let inked = |x: u32| (0..h).any(|y| pixels[(y * w + x) as usize] > 8);
    let left = (0..w).find(|&x| inked(x))?;
    let right = (0..w).rev().find(|&x| inked(x))?;
    Some((left as f32 / 2., (right + 1) as f32 / 2.))
}

/// Not one of Apple's names: its eraser with an x badge.
pub(super) const STROKE_ERASER: &str = "eraser, x badge";

/// What tells one symbol's mask from another: its name, its point size in
/// tenths, its side in points, and whether it is drawn medium.
type SymbolKey = (&'static str, u32, usize, bool);

fn symbol_key(name: &'static str, point: f64, side_pt: usize, medium: bool) -> SymbolKey {
    (name, (point * 10.0).round() as u32, side_pt, medium)
}

/// A mask's width and height in pixels, and its alpha bytes.
type Mask = (u32, u32, Arc<[u8]>);

/// The symbol's 2x alpha mask, drawn once per process.
fn symbol_alpha(name: &'static str, point: f64, side_pt: usize, medium: bool) -> Option<Mask> {
    static EXTRA: OnceLock<Mutex<HashMap<SymbolKey, Option<Mask>>>> = OnceLock::new();
    let mut masks = EXTRA
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let render = || {
        let weight = if medium {
            SymbolWeight::Medium
        } else {
            SymbolWeight::Regular
        };
        let badged = name == STROKE_ERASER;
        let symbol = if badged { "eraser" } else { name };
        let mut mask =
            render_centered_square_mask(symbol, point, weight, side_pt * 2, side_pt as f64)?;
        if badged {
            stamp_x_badge(&mut mask);
        }
        // The width and height come before the alpha bytes. Left in, they show
        // as stray pixels in the top-left corner.
        let (&[w, h], pixels) = mask.split_first_chunk()?;
        (pixels.len() == usize::from(w) * usize::from(h))
            .then(|| (w.into(), h.into(), pixels.into()))
    };
    masks
        .entry(symbol_key(name, point, side_pt, medium))
        .or_insert_with(render)
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_symbol_renders_and_reuses_its_mask() {
        for glyph in [
            Glyph::Back,
            Glyph::Forward,
            Glyph::Search,
            Glyph::SearchTool,
            Glyph::ClearSearch,
            Glyph::Assistant,
            Glyph::Width,
            Glyph::Page,
            Glyph::Info,
            Glyph::Share,
            Glyph::OneColumn,
            Glyph::TwoPages,
            Glyph::Split,
            Glyph::Bookmark,
            Glyph::Bookmarked,
            Glyph::Undo,
            Glyph::Redo,
            Glyph::Select,
            Glyph::Hand,
            Glyph::ZoomOut,
            Glyph::ZoomIn,
            Glyph::AddNote,
            Glyph::Edit,
        ] {
            for (scale, height) in [
                (BarScale::Standard, STANDARD_HEIGHT),
                (BarScale::Windowed, 70),
            ] {
                // Only the larger bar has a search field to clear.
                if (glyph, scale) == (Glyph::ClearSearch, BarScale::Standard) {
                    continue;
                }
                let mask = glyph_mask(glyph, scale)
                    .unwrap_or_else(|| panic!("no symbol for {glyph:?} at {height}px"));
                assert_eq!(mask[1] as usize, height, "{glyph:?}");
                let width = mask[0] as usize;
                assert_eq!(mask.len(), 2 + width * height, "{glyph:?}");
                assert!(
                    mask[2..2 + width]
                        .iter()
                        .chain(&mask[mask.len() - width..])
                        .all(|&alpha| alpha < 41),
                    "{glyph:?} vertical clearance"
                );
                assert!(std::ptr::eq(mask, glyph_mask(glyph, scale).unwrap()));
            }
        }
        for mark in [
            MarkGlyph::Pen,
            MarkGlyph::Eraser,
            MarkGlyph::EraserObject,
            MarkGlyph::Highlight,
            MarkGlyph::Text,
            MarkGlyph::Shape,
            MarkGlyph::Note,
            MarkGlyph::Sign,
            MarkGlyph::Redact,
        ] {
            let mask = mark_mask(mark).unwrap_or_else(|| panic!("no symbol for {mark:?}"));
            assert_eq!(&mask[..2], &[MARK_SIDE as u8; 2], "{mark:?}");
            assert!(std::ptr::eq(mask, mark_mask(mark).unwrap()));
        }
        for failed in [false, true] {
            assert!(tab_mask(failed).is_some());
        }
        assert!(
            render_baseline_mask(
                "prev.nonexistent.symbol.test",
                STANDARD_POINT,
                STANDARD_POINT,
                SymbolWeight::Regular,
                STANDARD_HEIGHT
            )
            .is_none()
        );
    }
}

/// One takes the other's place in the bar, which must not move.
#[test]
fn a_set_bookmark_is_as_wide_as_an_empty_one() {
    for scale in [BarScale::Standard, BarScale::Windowed] {
        let [empty, set] =
            [Glyph::Bookmark, Glyph::Bookmarked].map(|glyph| glyph_mask(glyph, scale).unwrap());
        assert_eq!(empty[0], set[0]);
        let ink = |mask: &[u8]| mask[2..].iter().map(|&alpha| u32::from(alpha)).sum::<u32>();
        assert!(ink(set) > ink(empty) * 3 / 2, "it is filled");
    }
}

#[test]
fn split_uses_the_outline_symbol() {
    let actual = glyph_mask(Glyph::Split, BarScale::Windowed).unwrap();
    let outline = render_windowed_mask("rectangle.split.2x1", 43., 67).unwrap();
    assert_eq!(actual, outline);
}

/// The graphics card knows a picture by its handle's id. One already sent has
/// to keep it, or every frame sends it again.
#[test]
fn a_tinted_symbol_is_one_picture_until_its_look_changes() {
    use iced::Color;
    let coral = Color::from_rgb8(0xee, 0x6a, 0x4d);
    let folder = |color| tinted_symbol("folder", 13., 16, false, color).unwrap();
    let first = folder(coral);
    assert_eq!(first.id(), folder(coral).id());
    for other in [
        folder(Color::from_rgb8(0xff, 0x92, 0x78)),
        folder(coral.scale_alpha(0.5)),
        tinted_symbol("folder", 12.5, 15, false, coral).unwrap(),
        tinted_symbol("folder", 12., 16, true, coral).unwrap(),
        tinted_symbol("doc", 13., 16, false, coral).unwrap(),
    ] {
        assert_ne!(first.id(), other.id());
    }
    // A colour that keeps changing does not keep every picture it passes.
    for step in 0..=TINTED_LIMIT {
        folder(Color::from_rgb8((step % 256) as u8, (step / 256) as u8, 0));
    }
    assert_ne!(first.id(), folder(coral).id(), "nothing was let go");
}
