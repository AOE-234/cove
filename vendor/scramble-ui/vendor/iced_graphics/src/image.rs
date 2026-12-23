//! Load and operate on images.
use crate::core::{Bytes, Rectangle, image};

/// A picture, where it goes and what of it may show.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub image: image::Image,
    pub bounds: Rectangle,
    pub clip_bounds: Rectangle,
}

impl Image {
    /// The image at `alpha` of its strength.
    pub fn faded(mut self, alpha: f32) -> Self {
        self.image.opacity *= alpha;
        self
    }

    /// Returns the bounds of the [`Image`].
    pub fn bounds(&self) -> Rectangle {
        self.bounds.rotate(self.image.rotation)
    }
}

/// An image buffer.
pub type Buffer = ::image::ImageBuffer<::image::Rgba<u8>, Bytes>;

/// The pixels of a [`Handle`](image::Handle). Cove reads its files itself
/// and hands on nothing but pixels.
pub fn load(handle: &image::Handle) -> Result<Buffer, image::Error> {
    let image::Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = handle
    else {
        return Err(image::Error::Unsupported);
    };

    ::image::ImageBuffer::from_raw(*width, *height, pixels.clone()).ok_or_else(
        || {
            image::Error::Invalid(std::sync::Arc::new(
                ::image::ImageError::Limits(
                    ::image::error::LimitError::from_kind(
                        ::image::error::LimitErrorKind::DimensionError,
                    ),
                ),
            ))
        },
    )
}
