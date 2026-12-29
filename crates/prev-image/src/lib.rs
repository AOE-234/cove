//! Image decoding, editing, metadata and export.

pub mod apple;
pub mod decode;
mod details;
pub mod edit;
pub mod encode;
pub mod exif_edit;
mod exif_read;
pub mod format;
pub mod guard;
pub mod memory;
pub mod metadata;
mod mupdf_image;
mod notes;
mod riff;
pub mod svg;
mod tiff_kind;
mod tiff_meta;
mod xmp;

pub use format::ImageFormat;

/// Threads worth starting for work on this many pixels: a photo is shared
/// among the cores, a screen icon is not.
pub(crate) fn threads_for(pixels: usize) -> usize {
    if pixels < 1_000_000 {
        return 1;
    }
    std::thread::available_parallelism().map_or(4, |count| count.get().min(12))
}

/// CoreGraphics and tiny-skia both supply premultiplied RGBA. Leave
/// transparent pixels alone (a tiny-skia pixel with zero alpha is black).
pub fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
#[test]
fn unpremultiplies_with_rounding() {
    let mut pixels = vec![64, 32, 0, 128, 10, 20, 30, 255, 5, 5, 5, 0];
    unpremultiply(&mut pixels);
    assert_eq!(pixels, vec![128, 64, 0, 128, 10, 20, 30, 255, 5, 5, 5, 0]);
}
