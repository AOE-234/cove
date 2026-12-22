//! Encoding edited images, and carrying the original's metadata over.

use std::io::Cursor;

use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageBuffer, ImageEncoder, Rgba};
use img_parts::{DynImage, ImageEXIF, ImageICC};

use crate::ImageFormat;
use crate::decode::Frame;

pub const DEFAULT_JPEG_QUALITY: u8 = 92;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Png,
    Jpeg {
        quality: u8,
    },
    /// Lossless; the `image` crate has no lossy WebP encoder.
    WebP,
    Tiff,
    Bmp,
    Heic,
}

impl SaveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg { .. } => "jpg",
            Self::WebP => "webp",
            Self::Tiff => "tiff",
            Self::Bmp => "bmp",
            Self::Heic => "heic",
        }
    }

    /// The format an edited file is written back in, or `None` when it can
    /// only be exported: formats prev cannot encode, would lose range in
    /// (RAW), or animations.
    pub fn for_saving(format: ImageFormat, animated: bool) -> Option<Self> {
        if animated {
            return None;
        }
        Some(match format {
            ImageFormat::Png => Self::Png,
            ImageFormat::Jpeg => Self::Jpeg {
                quality: DEFAULT_JPEG_QUALITY,
            },
            ImageFormat::WebP => Self::WebP,
            ImageFormat::Tiff => Self::Tiff,
            ImageFormat::Bmp => Self::Bmp,
            ImageFormat::Heif => Self::Heic,
            ImageFormat::Gif
            | ImageFormat::Avif
            | ImageFormat::Ico
            | ImageFormat::Jpeg2000
            | ImageFormat::Raw => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeError(pub String);

impl std::fmt::Display for EncodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "cannot encode the image: {}", self.0)
    }
}

impl std::error::Error for EncodeError {}

impl From<image::ImageError> for EncodeError {
    fn from(error: image::ImageError) -> Self {
        Self(error.to_string())
    }
}

type Pixels<'a> = ImageBuffer<Rgba<u8>, &'a [u8]>;

/// Composites onto `matte`, for formats without transparency.
fn flatten_onto(image: &Pixels<'_>, matte: [u8; 3]) -> image::RgbImage {
    image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        if alpha == 255 {
            return image::Rgb([red, green, blue]);
        }
        let blend = |channel: u8, bg: u8| {
            ((u16::from(channel) * u16::from(alpha)
                + u16::from(bg) * (255 - u16::from(alpha))
                + 127)
                / 255) as u8
        };
        image::Rgb([
            blend(red, matte[0]),
            blend(green, matte[1]),
            blend(blue, matte[2]),
        ])
    })
}

pub fn encode(frame: &Frame, format: SaveFormat) -> Result<Vec<u8>, EncodeError> {
    encode_with_matte(frame, format, [255, 255, 255])
}

pub fn encode_with_matte(
    frame: &Frame,
    format: SaveFormat,
    matte: [u8; 3],
) -> Result<Vec<u8>, EncodeError> {
    let image = Pixels::from_raw(frame.width, frame.height, &frame.pixels)
        .ok_or_else(|| EncodeError("frame pixels do not match its size".into()))?;
    let mut out = Vec::new();
    match format {
        SaveFormat::Jpeg { quality } => {
            let rgb = flatten_onto(&image, matte);
            JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )?;
        }
        SaveFormat::Heic => return crate::apple::encode_heic(frame, None),
        SaveFormat::WebP => image.write_with_encoder(WebPEncoder::new_lossless(&mut out))?,
        SaveFormat::Png => image.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)?,
        // An opaque photo is written as 24-bit BMP with the original 40-byte
        // header, the layout every BMP reader takes. macOS 15's ImageIO
        // (Preview, Finder) cannot open the 32-bit V4 layout used for alpha.
        SaveFormat::Bmp if frame.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255) => {
            flatten_onto(&image, matte)
                .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Bmp)?;
        }
        SaveFormat::Bmp => image.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Bmp)?,
        SaveFormat::Tiff => {
            write_tiff(&image, &mut out).map_err(|error| EncodeError(error.to_string()))?;
        }
    }
    Ok(out)
}

// The generic RGBA writer leaves the fourth channel unspecified. TIFF
// readers need ExtraSamples to recognize it as straight alpha.
fn write_tiff(image: &Pixels<'_>, out: &mut Vec<u8>) -> tiff::TiffResult<()> {
    use tiff::encoder::{TiffEncoder, colortype::RGB8};
    use tiff::tags::ExtraSamples;

    let mut encoder = TiffEncoder::new(Cursor::new(out))?;
    let mut photo = encoder.new_image::<RGB8>(image.width(), image.height())?;
    photo.extra_samples(&[ExtraSamples::UnassociatedAlpha])?;
    photo.write_data(image)
}

/// Serializes `target`. img-parts writes an extended WebP header for
/// metadata without the alpha flag, so readers would discard the lossless
/// stream's alpha; set the flag when that stream has alpha.
fn into_bytes(mut target: DynImage) -> Vec<u8> {
    use img_parts::riff::RiffContent;
    use img_parts::webp::{CHUNK_VP8L, CHUNK_VP8X};

    const ALPHA: u8 = 0x10;
    if let DynImage::WebP(webp) = &mut target
        && let Some(data) = webp
            .chunk_by_id(CHUNK_VP8L)
            .and_then(|c| c.content().data())
        && data.get(4).is_some_and(|flags| flags & ALPHA != 0)
        && let Some(header) = webp.chunks_mut().iter_mut().find(|c| c.id() == CHUNK_VP8X)
        && let RiffContent::Data(flags) = header.content_mut()
        && !flags.is_empty()
    {
        let mut bytes = flags.to_vec();
        bytes[0] |= ALPHA;
        *flags = bytes.into();
    }
    target.encoder().bytes().to_vec()
}

/// BMP offsets in the V5 header are relative to the DIB, after the 14-byte
/// file header. Only embedded data is usable. Never follow a linked profile.
pub(crate) fn bmp_profile(file: &[u8]) -> Option<&[u8]> {
    let dib = file.get(14..)?;
    let field = |offset| {
        Some(u32::from_le_bytes(
            dib.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    if field(0)? != 124 || field(56)? != 0x4d42_4544 {
        return None;
    }
    let offset = field(112)? as usize;
    dib.get(offset..offset.checked_add(field(116)? as usize)?)
}

/// ImageIO cannot open a BMP that embeds a profile and reads every BMP as
/// sRGB, so a wide-colour photo's BMP carries sRGB numbers instead.
fn bmp_in_srgb(out: Vec<u8>, profile: Option<&[u8]>) -> Vec<u8> {
    let Some(profile) = profile.and_then(|p| crate::apple::DisplayProfile::from_icc(p.to_vec()))
    else {
        return out;
    };
    crate::decode::decode(&out, ImageFormat::Bmp)
        .ok()
        .and_then(|decoded| profile.to_srgb(decoded.frames.first()?))
        .and_then(|srgb| encode(&srgb, SaveFormat::Bmp).ok())
        .unwrap_or(out)
}

/// Copies EXIF, the ICC color profile and XMP from `original` into
/// `encoded`, and resets the EXIF orientation because edits apply to the
/// upright image. BMP has no profile: its colours are converted to sRGB.
pub fn carry_metadata(original: &[u8], encoded: Vec<u8>) -> Vec<u8> {
    let tiff = crate::tiff_meta::is_tiff(original);
    let bmp = original.starts_with(b"BM");
    let tiff_out = crate::tiff_meta::is_tiff(&encoded);
    let bmp_out = encoded.starts_with(b"BM");
    // img-parts handles JPEG, PNG and WebP. For other formats keep
    // just the colour description, never the layout of the original.
    let source = (original.starts_with(b"\xff\xd8")
        || original.starts_with(b"\x89PNG")
        || original.starts_with(b"RIFF"))
    .then(|| {
        DynImage::from_bytes(Bytes::copy_from_slice(original))
            .ok()
            .flatten()
    })
    .flatten();
    let profile = if let Some(source) = &source {
        source.icc_profile()
    } else if bmp {
        bmp_profile(original).map(Bytes::copy_from_slice)
    } else {
        // A camera RAW file can have a TIFF header. Only carry layout
        // metadata from a regular TIFF, never from the sensor image.
        let native = crate::apple::profile(original);
        if tiff && native.is_none() && tiff_out {
            return crate::tiff_meta::carry(original, &encoded).unwrap_or(encoded);
        }
        native
            .or_else(|| crate::tiff_meta::profile(original))
            .map(Bytes::from)
    };
    // Cross-format TIFF and BMP exports contain RGB samples. A grayscale
    // or CMYK profile would mislabel those channels.
    let profile = if tiff || bmp || tiff_out || bmp_out {
        profile.filter(|p| p.get(16..20) == Some(b"RGB "))
    } else {
        profile
    };
    if tiff_out {
        return profile
            .and_then(|p| crate::tiff_meta::with_profile(&encoded, p.to_vec()))
            .unwrap_or(encoded);
    }
    if bmp_out {
        return bmp_in_srgb(encoded, profile.as_deref());
    }
    let xmp = crate::xmp::extract(original);
    if source.is_none() && profile.is_none() && xmp.is_none() {
        return encoded;
    }
    let Ok(Some(mut target)) = DynImage::from_bytes(Bytes::from(encoded.clone())) else {
        return encoded;
    };
    target.set_icc_profile(profile);
    if let Some(source) = source {
        target.set_exif(source.exif().map(|exif| {
            let mut exif = exif.to_vec();
            crate::exif_edit::reset_orientation(&mut exif);
            Bytes::from(exif)
        }));
    }
    let mut out = into_bytes(target);
    if let Some(packet) = xmp {
        out = crate::xmp::embed(out, &packet);
    }
    crate::xmp::normalize_jpeg(out)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests {
    use super::*;
    use crate::decode::decode;
    use image::RgbaImage;
    use std::time::Duration;

    fn frame() -> Frame {
        let image = RgbaImage::from_fn(8, 6, |x, y| {
            image::Rgba([x as u8 * 30, y as u8 * 40, 90, 255])
        });
        Frame {
            width: 8,
            height: 6,
            pixels: image.into_raw(),
            delay: Duration::ZERO,
        }
    }

    #[test]
    fn lossless_formats_round_trip() {
        for (format, source) in [
            (SaveFormat::Png, ImageFormat::Png),
            (SaveFormat::WebP, ImageFormat::WebP),
            (SaveFormat::Tiff, ImageFormat::Tiff),
            (SaveFormat::Bmp, ImageFormat::Bmp),
        ] {
            let bytes =
                encode(&frame(), format).unwrap_or_else(|error| panic!("{format:?}: {error}"));
            let decoded =
                decode(&bytes, source).unwrap_or_else(|error| panic!("{format:?}: {error}"));
            let worst = decoded.frames[0]
                .pixels
                .iter()
                .zip(&frame().pixels)
                .map(|(a, b)| a.abs_diff(*b))
                .max();
            assert!(worst <= Some(1), "{format:?} differs by {worst:?}");
        }
        let mut clear = frame();
        clear.pixels[3] = 0;
        let bmp = encode(&clear, SaveFormat::Bmp).unwrap();
        assert_eq!(
            decode(&bmp, ImageFormat::Bmp).unwrap().frames[0],
            clear,
            "alpha kept"
        );
    }

    #[test]
    fn jpeg_is_close_and_flattens_alpha() {
        let mut transparent = frame();
        transparent
            .pixels
            .iter_mut()
            .skip(3)
            .step_by(4)
            .for_each(|alpha| *alpha = 0);
        let bytes = encode(&transparent, SaveFormat::Jpeg { quality: 95 }).unwrap();
        let decoded = decode(&bytes, ImageFormat::Jpeg).unwrap();
        assert!(
            decoded.frames[0].pixels[..3]
                .iter()
                .all(|channel| *channel > 240),
            "transparent becomes white"
        );
    }

    #[test]
    fn jpeg_preserves_opaque_neighbors_of_translucent_pixels() {
        let mut photo = frame();
        photo.pixels[..8].copy_from_slice(&[255, 0, 0, 128, 50, 60, 70, 255]);
        let format = SaveFormat::Jpeg { quality: 85 };
        let actual = encode_with_matte(&photo, format, [0, 0, 255]).unwrap();
        photo.pixels[..4].copy_from_slice(&[128, 0, 127, 255]);
        assert_eq!(actual, encode(&photo, format).unwrap());
    }

    #[test]
    fn saving_formats() {
        assert_eq!(
            SaveFormat::for_saving(ImageFormat::Jpeg, false),
            Some(SaveFormat::Jpeg {
                quality: DEFAULT_JPEG_QUALITY
            })
        );
        assert_eq!(
            SaveFormat::for_saving(ImageFormat::Png, true),
            None,
            "animations are export only"
        );
        assert_eq!(
            SaveFormat::for_saving(ImageFormat::Heif, false),
            Some(SaveFormat::Heic)
        );
        assert_eq!(SaveFormat::for_saving(ImageFormat::Raw, false), None);
    }

    /// A JPEG with EXIF (camera make, orientation 6), an ICC profile and XMP.
    fn original_jpeg() -> Vec<u8> {
        let bytes = encode(&frame(), SaveFormat::Jpeg { quality: 90 }).unwrap();
        let mut jpeg = DynImage::from_bytes(Bytes::from(bytes)).unwrap().unwrap();
        jpeg.set_exif(Some(Bytes::from(crate::exif_edit::fixture::exif(6))));
        jpeg.set_icc_profile(Some(Bytes::from_static(b"fake icc profile")));
        crate::xmp::embed(jpeg.encoder().bytes().to_vec(), b"<x:xmpmeta/>")
    }

    #[test]
    fn lossless_exports_keep_straight_alpha_and_display_p3() {
        use image::{DynamicImage, ImageDecoder, ImageReader};

        let profile = std::fs::read("/System/Library/ColorSync/Profiles/Display P3.icc").unwrap();
        let mut jpeg = DynImage::from_bytes(Bytes::from(original_jpeg()))
            .unwrap()
            .unwrap();
        jpeg.set_icc_profile(Some(Bytes::copy_from_slice(&profile)));
        let jpeg = jpeg.encoder().bytes().to_vec();
        let plain_tiff = encode(&frame(), SaveFormat::Tiff).unwrap();
        let tiff = crate::tiff_meta::with_profile(&plain_tiff, profile.clone()).unwrap();
        let mut edited = frame();
        for (i, pixel) in edited.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[3] = [0, 1, 94, 255][i % 4];
        }
        for (format, original) in [
            (SaveFormat::Png, &jpeg),
            (SaveFormat::WebP, &jpeg),
            (SaveFormat::Tiff, &tiff),
            (SaveFormat::Tiff, &jpeg),
            (SaveFormat::Png, &tiff),
        ] {
            let saved = carry_metadata(original, encode(&edited, format).unwrap());
            let mut reader = ImageReader::new(Cursor::new(&saved))
                .with_guessed_format()
                .unwrap()
                .into_decoder()
                .unwrap();
            if format == SaveFormat::Tiff {
                // The image crate cannot read TIFF's UNDEFINED-typed ICC tag.
                let tags = exif::Reader::new().read_raw(saved.clone()).unwrap();
                let field = |id| {
                    let tag = exif::Tag(exif::Context::Tiff, id);
                    &tags.get_field(tag, exif::In::PRIMARY).unwrap().value
                };
                assert_eq!(field(338).get_uint(0), Some(2), "unassociated alpha");
                assert!(matches!(field(34675), exif::Value::Undefined(icc, _) if icc == &profile));
            } else {
                let icc = reader.icc_profile().unwrap();
                assert_eq!(icc.as_ref(), Some(&profile), "{format:?}");
            }
            assert_eq!(
                reader.orientation().unwrap(),
                image::metadata::Orientation::NoTransforms
            );
            let pixels = DynamicImage::from_decoder(reader).unwrap().into_rgba8();
            assert_eq!(pixels.as_raw(), &edited.pixels, "{format:?}");
        }
    }

    #[test]
    fn metadata_is_carried_and_orientation_reset() {
        let original = original_jpeg();
        let edited = encode(&frame(), SaveFormat::Jpeg { quality: 90 }).unwrap();
        let saved = carry_metadata(&original, edited);

        let exif = exif::Reader::new()
            .read_from_container(&mut Cursor::new(&saved))
            .unwrap();
        let make = exif
            .get_field(exif::Tag::Make, exif::In::PRIMARY)
            .unwrap()
            .display_value()
            .to_string();
        assert_eq!(make, "\"prevcam\"");
        let orientation = exif
            .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .unwrap();
        assert_eq!(orientation.value.get_uint(0), Some(1));

        let parsed = DynImage::from_bytes(Bytes::from(saved.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(
            parsed.icc_profile().as_deref(),
            Some(&b"fake icc profile"[..])
        );
        let DynImage::Jpeg(jpeg) = &parsed else {
            panic!("not a JPEG")
        };
        let order: Vec<u8> = jpeg
            .segments()
            .iter()
            .map(|segment| segment.marker())
            .collect();
        let first_non_app = order
            .iter()
            .position(|marker| !(0xE0..=0xEF).contains(marker))
            .unwrap();
        assert!(
            order[first_non_app..]
                .iter()
                .all(|marker| !(0xE0..=0xEF).contains(marker)),
            "{order:02X?}"
        );
        assert_eq!(order[0], 0xE0, "JFIF comes first: {order:02X?}");
        assert_eq!(
            crate::xmp::extract(&saved).as_deref(),
            Some(&b"<x:xmpmeta/>"[..])
        );
        assert!(decode(&saved, ImageFormat::Jpeg).is_ok());
    }

    #[test]
    fn metadata_free_originals_are_fine() {
        let plain = encode(&frame(), SaveFormat::Png).unwrap();
        let saved = carry_metadata(&plain, plain.clone());
        assert!(decode(&saved, ImageFormat::Png).is_ok());
        assert_eq!(carry_metadata(b"garbage", plain.clone()), plain);
    }

    #[test]
    fn tiff_exports_to_png_jpeg_and_webp_keep_xmp_with_or_without_profile() {
        use exif::experimental::Writer;
        use exif::{Context, Field, In, Tag, Value};

        let make_tiff = |with_profile: bool| {
            let pixels = vec![120u8; 4 * 3 * 3];
            let mut fields = vec![
                Field {
                    tag: Tag::ImageWidth,
                    ifd_num: In::PRIMARY,
                    value: Value::Long(vec![4]),
                },
                Field {
                    tag: Tag::ImageLength,
                    ifd_num: In::PRIMARY,
                    value: Value::Long(vec![3]),
                },
                Field {
                    tag: Tag::BitsPerSample,
                    ifd_num: In::PRIMARY,
                    value: Value::Short(vec![8, 8, 8]),
                },
                Field {
                    tag: Tag::Compression,
                    ifd_num: In::PRIMARY,
                    value: Value::Short(vec![1]),
                },
                Field {
                    tag: Tag::PhotometricInterpretation,
                    ifd_num: In::PRIMARY,
                    value: Value::Short(vec![2]),
                },
                Field {
                    tag: Tag::SamplesPerPixel,
                    ifd_num: In::PRIMARY,
                    value: Value::Short(vec![3]),
                },
                Field {
                    tag: Tag::RowsPerStrip,
                    ifd_num: In::PRIMARY,
                    value: Value::Long(vec![3]),
                },
                Field {
                    tag: Tag(Context::Tiff, 700),
                    ifd_num: In::PRIMARY,
                    value: Value::Byte(b"<x:xmpmeta>student note</x:xmpmeta>".to_vec()),
                },
            ];
            if with_profile {
                let icc =
                    std::fs::read("/System/Library/ColorSync/Profiles/sRGB Profile.icc").unwrap();
                fields.push(Field {
                    tag: Tag(Context::Tiff, 34675),
                    ifd_num: In::PRIMARY,
                    value: Value::Undefined(icc, 0),
                });
            }
            let strips: [&[u8]; 1] = [&pixels];
            let mut writer = Writer::new();
            for field in &fields {
                writer.push_field(field);
            }
            writer.set_strips(&strips, In::PRIMARY);
            let mut out = std::io::Cursor::new(Vec::new());
            writer.write(&mut out, true).unwrap();
            out.into_inner()
        };

        for with_profile in [false, true] {
            let tiff = make_tiff(with_profile);
            for (save_format, decode_format) in [
                (SaveFormat::Png, ImageFormat::Png),
                (SaveFormat::Jpeg { quality: 90 }, ImageFormat::Jpeg),
                (SaveFormat::WebP, ImageFormat::WebP),
            ] {
                let encoded = encode(&frame(), save_format).unwrap();
                let saved = carry_metadata(&tiff, encoded);
                assert_eq!(
                    crate::xmp::extract(&saved).as_deref(),
                    Some(&b"<x:xmpmeta>student note</x:xmpmeta>"[..]),
                    "with_profile={with_profile}, format={save_format:?}"
                );
                assert!(decode(&saved, decode_format).is_ok());
            }
        }
    }

    /// A BMP export of a tagged photo must open in macOS (ImageIO) and show
    /// the photo's colours there, for Display P3 and for ordinary sRGB.
    #[test]
    fn bmp_exports_open_in_imageio_with_the_photos_colours() {
        use image::codecs::png::PngEncoder;
        let photo = |profile: &str| {
            let icc = std::fs::read(format!("/System/Library/ColorSync/Profiles/{profile}.icc"));
            let mut png = Vec::new();
            let mut encoder = PngEncoder::new(&mut png);
            encoder.set_icc_profile(icc.unwrap()).unwrap();
            let pixels = [204u8, 102, 51, 255].repeat(64 * 48);
            encoder
                .write_image(&pixels, 64, 48, ExtendedColorType::Rgba8)
                .unwrap();
            png
        };
        // macOS's own BMP writer turns Display P3 (204, 102, 51) into sRGB
        // (219, 94, 32) (`sips -s format bmp`).
        for (profile, shown) in [
            ("Display P3", [219, 94, 32]),
            ("sRGB Profile", [204, 102, 51]),
        ] {
            let original = photo(profile);
            let frame = decode(&original, ImageFormat::Png)
                .unwrap()
                .frames
                .remove(0);
            let bmp = carry_metadata(&original, encode(&frame, SaveFormat::Bmp).unwrap());
            // Opaque, so 24-bit after the 40-byte header every reader takes.
            assert_eq!(
                (&bmp[14..18], &bmp[28..30]),
                (&[40, 0, 0, 0][..], &[24, 0][..])
            );
            let opened = crate::apple::copy(&std::sync::Arc::new(bmp), |(w, h)| w.max(h))
                .unwrap_or_else(|| panic!("ImageIO cannot open the {profile} BMP"));
            let pixel = &opened.frame.pixels[..3];
            assert!(
                pixel.iter().zip(shown).all(|(a, b)| a.abs_diff(b) <= 1),
                "{profile}: {pixel:?}, expected {shown:?}"
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod review_321_bmp {
    /// An ordinary photo tagged sRGB (as many are), exported as BMP.
    #[test]
    fn review_321_bmp_from_an_ordinary_srgb_tagged_png() {
        use image::{ImageEncoder, codecs::png::PngEncoder};
        let icc = std::fs::read("/System/Library/ColorSync/Profiles/sRGB Profile.icc").unwrap();
        let pixels = [204u8, 102, 51, 255].repeat(64 * 48);
        let mut png = Vec::new();
        let mut encoder = PngEncoder::new(&mut png);
        encoder.set_icc_profile(icc).unwrap();
        encoder
            .write_image(&pixels, 64, 48, image::ExtendedColorType::Rgba8)
            .unwrap();
        let frame = crate::decode::decode_owned(png.clone(), crate::ImageFormat::Png)
            .unwrap()
            .frames
            .remove(0);
        let bmp = crate::encode::carry_metadata(
            &png,
            crate::encode::encode(&frame, crate::encode::SaveFormat::Bmp).unwrap(),
        );
        let opened = crate::apple::copy(&std::sync::Arc::new(bmp.clone()), |(w, h)| w.max(h));
        assert_eq!(
            opened.expect("ImageIO opens it").frame.pixels[..4],
            [204, 102, 51, 255]
        );
        if let Ok(out) = std::env::var("REVIEW_OUT") {
            std::fs::write(
                std::path::Path::new(&out).join("srgb-tagged-export.bmp"),
                bmp,
            )
            .unwrap();
        }
    }
}
