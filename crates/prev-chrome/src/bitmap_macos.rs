//! Cove's pictures as AppKit's bitmaps.

#![allow(
    unsafe_code,
    reason = "Calls macOS AppKit NSBitmapImageRep FFI to fill a bitmap AppKit allocates"
)]

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSImage};
use objc2_foundation::{NSInteger, NSSize};

/// A bitmap with room for `width` by `height` pixels, four bytes each.
fn empty(width: u32, height: u32) -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: a null plane pointer asks AppKit to allocate the packed pixels.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width as NSInteger,
            height as NSInteger,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            (width * 4) as NSInteger,
            32,
        )
    }
}

/// A clear bitmap to draw in, with `scale` pixels to the point.
pub(crate) fn clear(width: usize, height: usize, scale: f64) -> Option<Retained<NSBitmapImageRep>> {
    let rep = empty(u32::try_from(width).ok()?, u32::try_from(height).ok()?)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    let length = usize::try_from(rep.bytesPerRow()).ok()? * height;
    // SAFETY: `rep` owns `length` writable bytes at `pixels`.
    unsafe { pixels.write_bytes(0, length) };
    rep.setSize(NSSize::new(width as f64 / scale, height as f64 / scale));
    Some(rep)
}

/// `rgba`, `width` by `height`, as a bitmap: what shows through is left clear,
/// or white where it lies `on_paper`.
pub(crate) fn filled(
    (width, height): (u32, u32),
    rgba: &[u8],
    on_paper: bool,
) -> Option<Retained<NSBitmapImageRep>> {
    let length = (width * height * 4) as usize;
    if rgba.len() < length {
        return None;
    }
    let rep = empty(width, height)?;
    let pixels = rep.bitmapData();
    if pixels.is_null() {
        return None;
    }
    // SAFETY: AppKit allocated `length` bytes for the plane.
    let target = unsafe { std::slice::from_raw_parts_mut(pixels, length) };
    let ground = if on_paper { 255 } else { 0 };
    // AppKit's bitmaps hold premultiplied alpha.
    for (out, pixel) in target
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        let alpha = u16::from(pixel[3]);
        for channel in 0..3 {
            out[channel] =
                ((u16::from(pixel[channel]) * alpha + ground * (255 - alpha)) / 255) as u8;
        }
        out[3] = pixel[3].max(ground as u8);
    }
    Some(rep)
}

/// `rgba`, `pixels` wide and high, as an image `size` points large.
pub fn image(rgba: &[u8], pixels: (u32, u32), size: NSSize) -> Option<Retained<NSImage>> {
    let rep = filled(pixels, rgba, false)?;
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    image.addRepresentation(&rep);
    Some(image)
}
