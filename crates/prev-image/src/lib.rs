//! Image decoding, editing, metadata and export.

pub mod decode;
pub mod edit;
pub mod encode;
pub mod exif_edit;
pub mod format;
pub mod metadata;
mod mupdf_image;
pub mod svg;
pub mod system;
mod tiff_meta;
pub mod xmp;

pub use format::ImageFormat;

/// Linear light, 0 to 1, as sRGB numbers have it. Anything outside is cut off.
pub(crate) fn srgb_encode(linear: f32) -> f32 {
    let linear = linear.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// Threads worth starting for work on this many pixels: a photo is shared
/// among the cores, a screen icon is not.
pub(crate) fn threads_for(pixels: usize) -> usize {
    if pixels < 1_000_000 {
        return 1;
    }
    std::thread::available_parallelism().map_or(4, |count| count.get().min(12))
}
