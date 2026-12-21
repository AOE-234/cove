//! Loads macOS system SF Symbols at runtime into Retina alpha masks.
//!
//! AppKit draws each symbol off-screen. Standard icons follow the text-attachment
//! baseline, and the larger Light icons follow the Round 7 ink centres in both
//! window modes. Results are cached once per process.
#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit NSImage/NSFont Objective-C FFI to render SF Symbols into Retina alpha masks"
)]

use std::ptr;
use std::sync::{Mutex, OnceLock};

use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{
    NSAttributedStringAttachmentConveniences, NSAttributedStringNSStringDrawing, NSBitmapImageRep,
    NSCompositingOperation, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName, NSFontWeight,
    NSFontWeightLight, NSFontWeightMedium, NSFontWeightRegular, NSGraphicsContext, NSImage,
    NSImageSymbolConfiguration, NSTextAttachment,
};
use objc2_foundation::{
    NSAttributedString, NSMutableAttributedString, NSPoint, NSRange, NSRect, NSSize, NSString,
};

use super::{BarScale, Glyph, MarkGlyph};

/// Standard reading-bar mask height in 2x Retina pixels (26 pt).
const STANDARD_HEIGHT: usize = 52;
/// Windowed reading-bar mask height in 2x Retina pixels (35 pt).
const WINDOWED_HEIGHT: usize = 70;
/// Markup-strip square mask side in 2x Retina pixels (15 pt).
const MARK_SIDE: usize = 30;
/// Point size matching the locked 50 px Retina glyph scale on a 52 px canvas.
const STANDARD_POINT: f64 = 14.0;
/// Alpha threshold used when stripping transparent left and right margins.
const STANDARD_MARGIN_ALPHA: u8 = 20;
const WINDOWED_MARGIN_ALPHA: u8 = 8;
const SOLID_INK_ALPHA: u8 = 41;
const READING_SYMBOL_COUNT: usize = 23;

#[derive(Clone, Copy)]
enum SymbolWeight {
    Regular,
    Medium,
    Light,
}

impl SymbolWeight {
    fn ns_weight(self) -> NSFontWeight {
        // SAFETY: AppKit exports immutable `NSFontWeight` globals.
        unsafe {
            match self {
                Self::Regular => NSFontWeightRegular,
                Self::Medium => NSFontWeightMedium,
                Self::Light => NSFontWeightLight,
            }
        }
    }
}

/// Serializes first-time AppKit off-screen rasterization across threads.
static RENDER_LOCK: Mutex<()> = Mutex::new(());

/// Standard slots first, followed by Windowed slots in the same order.
static GLYPH_CACHE: [OnceLock<Option<Vec<u8>>>; READING_SYMBOL_COUNT * 2] =
    [const { OnceLock::new() }; READING_SYMBOL_COUNT * 2];

/// One cache slot per markup-strip SF Symbol.
static MARK_CACHE: [OnceLock<Option<Vec<u8>>>; 9] = [const { OnceLock::new() }; 9];

/// Look up or rasterize a reading-bar SF Symbol mask for `(glyph, scale)`.
/// Markdown's Edit: typing at a text cursor, unlike Markup's pencil.
pub const EDIT_SYMBOL: &str = "character.cursor.ibeam";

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
        Glyph::TwoPages => (9, "rectangle.split.2x1", 47.5, 67),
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
        Glyph::Edit => (22, EDIT_SYMBOL, 38.25, 67),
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
        .get_or_init(|| {
            let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            match scale {
                BarScale::Standard => {
                    let (point, baseline, weight) = match glyph {
                        Glyph::Search | Glyph::ClearSearch => (10.5, 10.5, SymbolWeight::Regular),
                        Glyph::ZoomOut | Glyph::ZoomIn => {
                            (12.2, STANDARD_POINT, SymbolWeight::Regular)
                        }
                        Glyph::Hand => (STANDARD_POINT, STANDARD_POINT, SymbolWeight::Light),
                        _ => (STANDARD_POINT, STANDARD_POINT, SymbolWeight::Regular),
                    };
                    render_baseline_mask(name, point, baseline, weight, STANDARD_HEIGHT)
                }
                BarScale::Windowed => render_windowed_mask(name, pixels, center_rows),
            }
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

/// Look up or rasterize a markup-strip SF Symbol mask (30x30 Retina square).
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
            let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
            let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

/// Rasterizes and caches an arbitrary macOS SF Symbol as a 2× Retina square
/// alpha mask (`side_pt * 2` pixels per side), tinted to `color`.
pub fn tinted_sf_symbol(
    name: &'static str,
    point: f64,
    side_pt: usize,
    color: iced::Color,
) -> Option<iced::widget::image::Handle> {
    tinted_sf_symbol_weighted(name, point, side_pt, false, color)
}

pub(crate) fn tinted_stroke_eraser_symbol(
    point: f64,
    side_pt: usize,
    color: iced::Color,
) -> Option<iced::widget::image::Handle> {
    use std::collections::HashMap;
    type SymbolCache = Mutex<HashMap<(u32, usize), Option<Vec<u8>>>>;
    static EXTRA: OnceLock<SymbolCache> = OnceLock::new();
    let cache = EXTRA.get_or_init(|| Mutex::new(HashMap::new()));
    let key = ((point * 10.0).round() as u32, side_pt);
    let side_px = side_pt * 2;
    let mask = {
        let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key) {
            existing.clone()
        } else {
            let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut rendered = render_centered_square_mask(
                "eraser",
                point,
                SymbolWeight::Regular,
                side_px,
                side_pt as f64,
            );
            if let Some(mask) = rendered.as_mut() {
                stamp_x_badge(mask);
            }
            map.insert(key, rendered.clone());
            rendered
        }
    }?;
    if mask.len() < 2 {
        return None;
    }
    let w = u32::from(mask[0]);
    let h = u32::from(mask[1]);
    let pixels = &mask[2..];
    if pixels.len() != (w as usize) * (h as usize) {
        return None;
    }
    let [r, g, b, a] = color.into_rgba8();
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &alpha in pixels {
        let out_a = ((u16::from(alpha) * u16::from(a) + 127) / 255) as u8;
        rgba.extend_from_slice(&[r, g, b, out_a]);
    }
    Some(iced::widget::image::Handle::from_rgba(w, h, rgba))
}

pub(crate) fn tinted_sf_symbol_medium(
    name: &'static str,
    point: f64,
    side_pt: usize,
    color: iced::Color,
) -> Option<iced::widget::image::Handle> {
    tinted_sf_symbol_weighted(name, point, side_pt, true, color)
}

fn tinted_sf_symbol_weighted(
    name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
    color: iced::Color,
) -> Option<iced::widget::image::Handle> {
    let (w, h, pixels) = symbol_alpha(name, point, side_pt, medium)?;
    let [r, g, b, a] = color.into_rgba8();
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &alpha in &pixels {
        let out_a = ((u16::from(alpha) * u16::from(a) + 127) / 255) as u8;
        rgba.extend_from_slice(&[r, g, b, out_a]);
    }
    Some(iced::widget::image::Handle::from_rgba(w, h, rgba))
}

/// Where a symbol drawn by [`super::sf_symbol`] has ink across its square,
/// in points from the square's left edge.
pub fn sf_symbol_ink(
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

/// The symbol's 2x alpha mask, rasterized once per process.
fn symbol_alpha(
    name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    use std::collections::HashMap;
    type SymbolCache = Mutex<HashMap<(&'static str, u32, usize, bool), Option<Vec<u8>>>>;
    static EXTRA: OnceLock<SymbolCache> = OnceLock::new();
    let cache = EXTRA.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (name, (point * 10.0).round() as u32, side_pt, medium);
    let side_px = side_pt * 2;
    let mask = {
        let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = map.get(&key) {
            existing.clone()
        } else {
            let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let weight = if medium {
                SymbolWeight::Medium
            } else {
                SymbolWeight::Regular
            };
            let rendered =
                render_centered_square_mask(name, point, weight, side_px, side_pt as f64);
            map.insert(key, rendered.clone());
            rendered
        }
    }?;
    // `extract_alpha_mask` prepends a 2-byte `[width, height]` header before
    // the raw alpha bytes; skip those 2 header bytes so no stray pixels appear
    // in the top-left corner.
    if mask.len() < 2 {
        return None;
    }
    let w = u32::from(mask[0]);
    let h = u32::from(mask[1]);
    let pixels = &mask[2..];
    if pixels.len() != (w as usize) * (h as usize) {
        return None;
    }
    Some((w, h, pixels.to_vec()))
}

fn load_symbol(
    name: &str,
    point: f64,
    weight: SymbolWeight,
) -> Option<objc2::rc::Retained<NSImage>> {
    let symbol_name = NSString::from_str(name);
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(&symbol_name, None)?;
    let config =
        NSImageSymbolConfiguration::configurationWithPointSize_weight(point, weight.ns_weight());
    base.imageWithSymbolConfiguration(&config)
}

fn make_bitmap(
    pixels_w: usize,
    pixels_h: usize,
    scale: f64,
) -> Option<objc2::rc::Retained<NSBitmapImageRep>> {
    let bytes_per_row = pixels_w.checked_mul(4)?;
    // SAFETY: Passing null planes lets AppKit allocate and own the RGBA buffer.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            pixels_w as isize,
            pixels_h as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            bytes_per_row as isize,
            32,
        )
    }?;
    // Ensure a clean transparent canvas before drawing.
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    let bpr = usize::try_from(rep.bytesPerRow()).ok()?;
    let total = bpr.checked_mul(pixels_h)?;
    // SAFETY: `rep` owns `bpr * pixels_h` writable bytes at `data`.
    unsafe {
        std::slice::from_raw_parts_mut(data, total).fill(0);
    }
    rep.setSize(NSSize::new(
        pixels_w as f64 / scale,
        pixels_h as f64 / scale,
    ));
    Some(rep)
}

/// Render a stamp once with the Mac's fonts, including fallback glyphs
/// for the user's calendar and numbering system.
pub fn stamp_text(value: &str, ink: [u8; 3]) -> Option<prev_pdf::engine::Bitmap> {
    let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    autoreleasepool(|_| {
        let text = NSMutableAttributedString::initWithString(
            NSMutableAttributedString::alloc(),
            &NSString::from_str(value),
        );
        let font = NSFont::systemFontOfSize_weight(144., SymbolWeight::Medium.ns_weight());
        // SAFETY: The font attribute takes an NSFont over this UTF-16 range.
        unsafe {
            text.addAttribute_value_range(
                NSFontAttributeName,
                font.as_ref(),
                NSRange::new(0, text.length()),
            );
        }
        let size = text.size();
        let width = size.width.ceil() as u32 + 8;
        let height = size.height.ceil() as u32 + 8;
        let rep = make_bitmap(width as usize, height as usize, 1.)?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        text.drawAtPoint(NSPoint::new(4., 4.));
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: make_bitmap allocates and clears a packed RGBA plane of this size.
        let mut pixels = unsafe {
            std::slice::from_raw_parts(rep.bitmapData(), width as usize * height as usize * 4)
        }
        .to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[..3].copy_from_slice(&ink);
        }
        Some(prev_pdf::engine::Bitmap {
            width,
            height,
            pixels,
        })
    })
}

fn render_baseline_mask(
    name: &str,
    point: f64,
    baseline_point: f64,
    weight: SymbolWeight,
    canvas_h: usize,
) -> Option<Vec<u8>> {
    if canvas_h == 0 || canvas_h > u8::MAX as usize {
        return None;
    }
    autoreleasepool(|_| {
        let image = load_symbol(name, point, weight)?;
        let font = NSFont::systemFontOfSize(baseline_point);

        let attachment = NSTextAttachment::init(NSTextAttachment::alloc());
        attachment.setImage(Some(&image));
        let plain = NSAttributedString::attributedStringWithAttachment(&attachment);
        let text = NSMutableAttributedString::initWithAttributedString(
            NSMutableAttributedString::alloc(),
            &plain,
        );
        // SAFETY: `NSFontAttributeName` expects an `NSFont`, and `range` matches `text.length()`.
        unsafe {
            text.addAttribute_value_range(
                NSFontAttributeName,
                font.as_ref(),
                NSRange::new(0, text.length()),
            );
        }
        let text_size = text.size();

        // Give ample horizontal room before stripping transparent side bearings.
        let canvas_w = canvas_h * 2;
        let pt_w = canvas_w as f64 / 2.0;
        let pt_h = canvas_h as f64 / 2.0;
        let rep = make_bitmap(canvas_w, canvas_h, 2.0)?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;

        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        // Put the midpoint of a capital letter on the vertical center of the canvas.
        let baseline = pt_h / 2.0 - font.capHeight() / 2.0;
        text.drawAtPoint(NSPoint::new(
            (pt_w - text_size.width) / 2.0,
            baseline + font.descender(),
        ));
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        extract_alpha_mask(&rep, canvas_w, canvas_h, Some(STANDARD_MARGIN_ALPHA), None)
    })
}

fn render_windowed_mask(name: &str, pixels: f64, center_rows: usize) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        // Round 7 calibrated AppKit at one raster pixel per point, then placed
        // the glyph on a 2x canvas. Using the same raster grid keeps the line
        // weight and side bearings of the Light artwork at its drawn size.
        let image = load_symbol(name, pixels, SymbolWeight::Light)?;
        let size = image.size();
        let width = WINDOWED_HEIGHT * 2;
        let rep = make_bitmap(width, WINDOWED_HEIGHT, 1.0)?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        let inset = 4.0;
        if size.width + 2.0 * inset > width as f64
            || size.height + 2.0 * inset > WINDOWED_HEIGHT as f64
        {
            return None;
        }
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        image.drawInRect_fromRect_operation_fraction(
            NSRect::new(NSPoint::new(inset, inset), size),
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        NSGraphicsContext::restoreGraphicsState_class();

        extract_alpha_mask(
            &rep,
            width,
            WINDOWED_HEIGHT,
            Some(WINDOWED_MARGIN_ALPHA),
            Some(center_rows),
        )
    })
}

fn render_centered_square_mask(
    name: &str,
    point: f64,
    weight: SymbolWeight,
    side_px: usize,
    fit_box_pt: f64,
) -> Option<Vec<u8>> {
    if side_px == 0 || side_px > u8::MAX as usize {
        return None;
    }
    autoreleasepool(|_| {
        let image = load_symbol(name, point, weight)?;
        let img_size = image.size();
        if img_size.width <= 0.0 || img_size.height <= 0.0 {
            return None;
        }
        let pt_side = side_px as f64 / 2.0;
        let scale = (fit_box_pt / img_size.width).min(fit_box_pt / img_size.height);
        let draw_w = img_size.width * scale;
        let draw_h = img_size.height * scale;
        let dst = NSRect::new(
            NSPoint::new((pt_side - draw_w) / 2.0, (pt_side - draw_h) / 2.0),
            NSSize::new(draw_w, draw_h),
        );

        let rep = make_bitmap(side_px, side_px, 2.0)?;
        let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;

        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&ctx));
        image.drawInRect_fromRect_operation_fraction(
            dst,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
        );
        ctx.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        extract_alpha_mask(&rep, side_px, side_px, None, None)
    })
}

fn extract_alpha_mask(
    rep: &NSBitmapImageRep,
    width: usize,
    height: usize,
    trim_alpha: Option<u8>,
    center_rows: Option<usize>,
) -> Option<Vec<u8>> {
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    let bpr = usize::try_from(rep.bytesPerRow()).ok()?;
    let min_bpr = width.checked_mul(4)?;
    if bpr < min_bpr {
        return None;
    }
    let total = bpr.checked_mul(height)?;
    // SAFETY: `rep` owns `bpr * height` initialized bytes at `data`.
    let bytes = unsafe { std::slice::from_raw_parts(data, total) };

    let alpha_at = |x: usize, y: usize| bytes[y * bpr + x * 4 + 3];

    let (x0, x1) = if let Some(cutoff) = trim_alpha {
        let mut first = None;
        let mut last = None;
        for x in 0..width {
            if (0..height).any(|y| alpha_at(x, y) >= cutoff) {
                first.get_or_insert(x);
                last = Some(x);
            }
        }
        (first?, last?)
    } else {
        if !(0..height).any(|y| (0..width).any(|x| alpha_at(x, y) >= STANDARD_MARGIN_ALPHA)) {
            return None;
        }
        (0, width - 1)
    };

    // The sum of the first and last solid rows encodes the centre at half-pixel
    // precision. Translate only by whole rows to preserve the Retina raster.
    let row_shift = if let Some(center) = center_rows {
        let mut solid =
            (0..height).filter(|&y| (x0..=x1).any(|x| alpha_at(x, y) >= SOLID_INK_ALPHA));
        let first = solid.next()?;
        let last = solid.next_back().unwrap_or(first);
        (center as isize - (first + last) as isize) / 2
    } else {
        0
    };

    let out_w = x1 - x0 + 1;
    if out_w == 0 || out_w > u8::MAX as usize || height == 0 || height > u8::MAX as usize {
        return None;
    }
    let mut mask = Vec::with_capacity(2 + out_w * height);
    mask.push(out_w as u8);
    mask.push(height as u8);
    for y in 0..height {
        match y
            .checked_add_signed(-row_shift)
            .filter(|&source| source < height)
        {
            Some(source) => mask.extend((x0..=x1).map(|x| alpha_at(x, source))),
            None => mask.resize(mask.len() + out_w, 0),
        }
    }
    Some(mask)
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
                (BarScale::Windowed, WINDOWED_HEIGHT),
            ] {
                let mask = glyph_mask(glyph, scale)
                    .unwrap_or_else(|| panic!("missing SF Symbol for {glyph:?} at {height}px"));
                assert_eq!(mask[1] as usize, height, "{glyph:?}");
                let width = mask[0] as usize;
                assert_eq!(mask.len(), 2 + width * height, "{glyph:?}");
                assert!(
                    mask[2..2 + width]
                        .iter()
                        .chain(&mask[mask.len() - width..])
                        .all(|&alpha| alpha < SOLID_INK_ALPHA),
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
            let mask = mark_mask(mark).unwrap_or_else(|| panic!("missing SF Symbol for {mark:?}"));
            assert_eq!(&mask[..2], &[MARK_SIDE as u8; 2], "{mark:?}");
            assert!(std::ptr::eq(mask, mark_mask(mark).unwrap()));
        }
        let _guard = RENDER_LOCK.lock().unwrap();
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

#[test]
fn split_uses_the_outline_symbol() {
    let actual = glyph_mask(Glyph::Split, BarScale::Windowed).unwrap();
    let _guard = RENDER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let outline = render_windowed_mask("rectangle.split.2x1", 43., 67).unwrap();
    assert_eq!(actual, outline);
}
