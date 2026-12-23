//! Image decoding, editing, metadata and export.

pub mod apple;
pub mod decode;
pub mod edit;
pub mod encode;
pub mod exif_edit;
pub mod format;
pub mod metadata;
mod mupdf_image;
pub mod svg;
mod tiff_meta;
pub mod xmp;

pub use format::ImageFormat;

/// Threads worth starting for work on this many pixels: a photo is shared
/// among the cores, a screen icon is not.
pub(crate) fn threads_for(pixels: usize) -> usize {
    if pixels < 1_000_000 {
        return 1;
    }
    std::thread::available_parallelism().map_or(4, |count| count.get().min(12))
}
