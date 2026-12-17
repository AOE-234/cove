//! Decodes image files into 8-bit RGBA frames, applying EXIF orientation.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader};

use crate::ImageFormat;

/// Frames shorter than this are shown for this long, as browsers do.
const MIN_FRAME_DELAY: Duration = Duration::from_millis(20);
const DEFAULT_FRAME_DELAY: Duration = Duration::from_millis(100);

/// An image as straight (not premultiplied) 8-bit RGBA.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// How long an animation frame is shown; zero for still images.
    pub delay: Duration,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Frame({}x{}, {:?})",
            self.width, self.height, self.delay
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// One frame for still images, several for animations.
    pub frames: Vec<Frame>,
    /// Only for preparing display copies. Frames retain the file's RGB values.
    pub display_profile: Option<crate::apple::DisplayProfile>,
}

impl Decoded {
    pub fn width(&self) -> u32 {
        self.frames[0].width
    }

    pub fn height(&self) -> u32 {
        self.frames[0].height
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Io(String),
    /// The file is damaged or not what its format claims.
    Invalid(String),
    /// The image or requested render exceeds Cove's decode or pixel budget.
    TooLarge(Option<String>),
    /// Decoding needs a system library that is not installed.
    MissingLibrary(String),
    Unsupported(ImageFormat),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "cannot read the file: {message}"),
            Self::Invalid(message) => {
                write!(formatter, "the image is damaged or invalid: {message}")
            }
            Self::TooLarge(None) => formatter.write_str(
                "this image is too large to open in Cove (over the 512 MB memory limit)",
            ),
            Self::TooLarge(Some(message)) => formatter.write_str(message),
            Self::MissingLibrary(library) => write!(
                formatter,
                "opening this format needs {library}, which is not installed"
            ),
            Self::Unsupported(format) => {
                write!(formatter, "{format:?} images are not supported yet")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

impl From<image::ImageError> for DecodeError {
    fn from(error: image::ImageError) -> Self {
        match error {
            image::ImageError::IoError(error) => Self::Io(error.to_string()),
            image::ImageError::Limits(_) => Self::TooLarge(None),
            other => Self::Invalid(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, DecodeError>;

pub fn decode_file(path: &Path, format: ImageFormat) -> Result<Decoded> {
    let bytes = std::fs::read(path).map_err(|error| DecodeError::Io(error.to_string()))?;
    decode_owned(bytes, format)
}

/// Move the file buffer into decoders that need shared ownership, avoiding
/// a second copy of the original when the caller is finished reading.
pub fn decode_owned(bytes: Vec<u8>, format: ImageFormat) -> Result<Decoded> {
    decode_shared(&std::sync::Arc::new(bytes), format)
}

/// Keep the same file buffer alive while a phone photo's full image and
/// its thumbnail are decoded concurrently.
pub fn decode_shared(bytes: &std::sync::Arc<Vec<u8>>, format: ImageFormat) -> Result<Decoded> {
    match format {
        ImageFormat::Heif | ImageFormat::Avif | ImageFormat::Raw => {
            crate::apple::decode(bytes, format)
        }
        _ => decode(bytes, format),
    }
}

/// A Start thumbnail needs only the first frame, even for a long animation.
/// Use the still decoder's allocation checks before expanding those pixels.
pub fn first_frame(bytes: &[u8], format: ImageFormat) -> Result<Frame> {
    let decoded = if image_crate_format(format).is_some() {
        still(bytes, format)?
    } else {
        decode(bytes, format)?
    };
    decoded
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| DecodeError::Invalid("image has no frames".into()))
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<Decoded> {
    use ImageFormat::*;
    match format {
        Gif => animation(GifDecoder::new(Cursor::new(bytes))?),
        Png if is_animated_png(bytes)? => animation(PngDecoder::new(Cursor::new(bytes))?.apng()?),
        WebP if WebPDecoder::new(Cursor::new(bytes))?.has_animation() => {
            animation(WebPDecoder::new(Cursor::new(bytes))?)
        }
        Png | Jpeg | WebP | Bmp | Ico | Tiff => still(bytes, format),
        Jpeg2000 => crate::mupdf_image::decode(bytes),
        Avif | Heif | Raw => crate::apple::decode(&std::sync::Arc::new(bytes.to_vec()), format),
    }
}

fn is_animated_png(bytes: &[u8]) -> Result<bool> {
    Ok(PngDecoder::new(Cursor::new(bytes))?.is_apng()?)
}

fn image_crate_format(format: ImageFormat) -> Option<image::ImageFormat> {
    use ImageFormat::*;
    Some(match format {
        Png => image::ImageFormat::Png,
        Jpeg => image::ImageFormat::Jpeg,
        Gif => image::ImageFormat::Gif,
        WebP => image::ImageFormat::WebP,
        Bmp => image::ImageFormat::Bmp,
        Ico => image::ImageFormat::Ico,
        Tiff => image::ImageFormat::Tiff,
        Avif | Heif | Jpeg2000 | Raw => return None,
    })
}

fn still(bytes: &[u8], format: ImageFormat) -> Result<Decoded> {
    let mut reader = ImageReader::new(Cursor::new(bytes));
    reader.set_format(image_crate_format(format).ok_or(DecodeError::Unsupported(format))?);
    let mut decoder = reader.into_decoder()?;
    // Reading orientation requires into_decoder(), which skips the allocation
    // check in ImageReader::decode. Check both the native and RGBA buffers
    // before DynamicImage allocates from untrusted header dimensions.
    let (width, height) = decoder.dimensions();
    let rgba = (u64::from(width) * u64::from(height)).saturating_mul(4);
    image::Limits::default()
        .reserve(decoder.total_bytes().max(rgba))
        .map_err(|_| DecodeError::TooLarge(None))?;
    let display_profile = match format {
        ImageFormat::Bmp => crate::encode::bmp_profile(bytes).map(<[u8]>::to_vec),
        ImageFormat::Tiff => crate::tiff_meta::profile(bytes),
        _ => decoder.icc_profile().ok().flatten(),
    }
    .and_then(crate::apple::DisplayProfile::from_icc);
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(Decoded {
        frames: vec![to_frame(image)],
        display_profile,
    })
}

pub(crate) fn to_frame(image: DynamicImage) -> Frame {
    let (width, height) = (image.width(), image.height());
    let pixels = match image {
        // Floating point images hold linear light.
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
            tone_map(image.into_rgba32f().into_raw())
        }
        other => other.into_rgba8().into_raw(),
    };
    Frame {
        width,
        height,
        pixels,
        delay: Duration::ZERO,
    }
}

/// Linear floating point RGBA to sRGB 8-bit at exposure 0, clipping
/// highlights above 1.0 as most viewers do.
fn tone_map(linear: Vec<f32>) -> Vec<u8> {
    let encode = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        let srgb = if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0 + 0.5) as u8
    };
    linear
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|[red, green, blue, alpha]| {
            [
                encode(*red),
                encode(*green),
                encode(*blue),
                (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            ]
        })
        .collect()
}

fn animation<'a>(decoder: impl AnimationDecoder<'a>) -> Result<Decoded> {
    let frames = decoder
        .into_frames()
        .map(|frame| {
            let frame = frame?;
            let (numerator, denominator) = frame.delay().numer_denom_ms();
            let delay = if denominator == 0 {
                DEFAULT_FRAME_DELAY
            } else {
                Duration::from_micros(u64::from(numerator) * 1000 / u64::from(denominator))
                    .max(MIN_FRAME_DELAY)
            };
            let buffer = frame.into_buffer();
            Ok(Frame {
                width: buffer.width(),
                height: buffer.height(),
                pixels: buffer.into_raw(),
                delay,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if frames.is_empty() {
        return Err(DecodeError::Invalid("animation has no frames".into()));
    }
    Ok(Decoded {
        frames,
        display_profile: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, RgbaImage};

    fn encode(image: &RgbaImage, format: image::ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        DynamicImage::ImageRgba8(image.clone())
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn oversized_png_is_refused_before_allocating_the_declared_frame() {
        let mut png = encode(&gradient(2, 2), image::ImageFormat::Png);
        // Keep the tiny compressed stream. A valid IHDR and its CRC claim a
        // 16,384-square RGBA photo (1 GiB), well above the decoder budget.
        png[16..24].copy_from_slice(&[0, 0, 64, 0, 0, 0, 64, 0]);
        png[29..33].copy_from_slice(&[169, 200, 16, 132]);
        assert_eq!(
            PngDecoder::new(Cursor::new(&png)).unwrap().dimensions(),
            (16384, 16384)
        );
        let error = decode(&png, ImageFormat::Png).unwrap_err();
        assert_eq!(error, DecodeError::TooLarge(None));
        let message = error.to_string();
        assert!(message.contains("too large"), "{message}");
        assert!(!message.contains("damaged"), "{message}");
        assert!(!message.contains("invalid"), "{message}");
    }

    fn gradient(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x * 40) as u8, (y * 40) as u8, 128, 255])
        })
    }

    #[test]
    fn decodes_lossless_formats_exactly() {
        let source = gradient(5, 3);
        for format in [ImageFormat::Png, ImageFormat::Bmp, ImageFormat::Tiff] {
            let bytes = encode(&source, image_crate_format(format).unwrap());
            let decoded =
                decode(&bytes, format).unwrap_or_else(|error| panic!("{format:?}: {error}"));
            assert_eq!((decoded.width(), decoded.height()), (5, 3), "{format:?}");
            assert_eq!(
                decoded.frames[0].pixels,
                source.as_raw().clone(),
                "{format:?}"
            );
            assert!(!decoded.is_animated());
        }
    }

    #[test]
    fn jpeg_is_close() {
        let source = gradient(16, 16);
        let rgb = DynamicImage::ImageRgba8(source.clone()).into_rgb8();
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 95)
            .write_image(rgb.as_raw(), 16, 16, image::ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
        let worst = decoded.frames[0]
            .pixels
            .iter()
            .zip(source.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst < 24, "worst channel error {worst}");
    }

    #[test]
    fn gif_animation_keeps_frames_and_delays() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            let frames = [(255u8, 30u32), (0, 5)].map(|(red, centiseconds)| {
                image::Frame::from_parts(
                    RgbaImage::from_pixel(4, 4, image::Rgba([red, 0, 0, 255])),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(centiseconds * 10, 1),
                )
            });
            encoder.encode_frames(frames).unwrap();
        }
        let decoded = decode(&bytes, ImageFormat::Gif).unwrap();
        assert!(decoded.is_animated());
        let thumbnail = first_frame(&bytes, ImageFormat::Gif).unwrap();
        assert_eq!(thumbnail.pixels, decoded.frames[0].pixels);
        assert_eq!(decoded.frames[0].delay, Duration::from_millis(300));
        assert_eq!(
            decoded.frames[1].delay,
            MIN_FRAME_DELAY.max(Duration::from_millis(50))
        );
        assert_eq!(&decoded.frames[1].pixels[..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn float_images_are_srgb_encoded_and_clipped() {
        let pixels = tone_map(vec![0.0, 0.2159, 1.0, 1.0, 1000.0, -1.0, 0.5, 0.5]);
        assert_eq!(
            &pixels[..4],
            &[0, 128, 255, 255],
            "linear 0.2159 is sRGB 128"
        );
        assert_eq!(&pixels[4..6], &[255, 0], "highlights clip, negatives clamp");
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        for format in [
            ImageFormat::Png,
            ImageFormat::Jpeg,
            ImageFormat::Gif,
            ImageFormat::WebP,
            ImageFormat::Tiff,
        ] {
            assert!(
                decode(b"definitely not an image", format).is_err(),
                "{format:?}"
            );
        }
        assert!(decode(b"", ImageFormat::Raw).is_err());
    }
}
