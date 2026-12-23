//! Metadata in TIFF files: carrying EXIF, GPS, the color profile and XMP
//! from an original TIFF into one written anew after an edit, and reading
//! XMP. img-parts, which does this for JPEG, PNG and WebP, has no TIFF.

use exif::experimental::Writer;
use exif::{Context, Field, In, Reader, Tag, Value};

/// XMLPacket, where TIFF keeps XMP.
const XMP: u16 = 700;

pub fn is_tiff(file: &[u8]) -> bool {
    file.starts_with(b"II*\0") || file.starts_with(b"MM\0*")
}

/// Tags that describe how a TIFF's pixels are laid out, which come from
/// the newly written image rather than the original, and Photoshop's own
/// copies of the picture as it was, which it would show instead.
fn is_layout(tag: Tag) -> bool {
    tag.context() == Context::Tiff
        && matches!(
            tag.number(),
            254 // NewSubfileType
                | 255 // SubfileType
                | 256 // ImageWidth
                | 257 // ImageLength
                | 258 // BitsPerSample
                | 259 // Compression
                | 262 // PhotometricInterpretation
                | 266 // FillOrder
                | 273 // StripOffsets
                | 274 // Orientation: edits apply to the upright image
                | 277 // SamplesPerPixel
                | 278 // RowsPerStrip
                | 279 // StripByteCounts
                | 284 // PlanarConfiguration
                | 317 // Predictor
                | 322..=325 // Tile layout
                | 330 // SubIFDs
                | 338 // ExtraSamples
                | 339 // SampleFormat
                | 347 // JPEGTables
                | 513 | 514 // JPEG thumbnail
                | 529..=532 // YCbCr layout and reference levels
                | 34377 // Photoshop's resources, with a small preview
                | 37724 // Photoshop's layers
        )
}

fn uint(field: &Field) -> Vec<u32> {
    (0..)
        .map_while(|index| field.value.get_uint(index))
        .collect()
}

/// The strips of the main image of `tiff`, as byte slices.
fn strips<'a>(tiff: &'a [u8], exif: &exif::Exif) -> Option<Vec<&'a [u8]>> {
    let offsets = uint(exif.get_field(Tag::StripOffsets, In::PRIMARY)?);
    let counts = uint(exif.get_field(Tag::StripByteCounts, In::PRIMARY)?);
    if offsets.len() != counts.len() || offsets.is_empty() {
        return None;
    }
    offsets
        .iter()
        .zip(&counts)
        .map(|(offset, count)| {
            let start = *offset as usize;
            tiff.get(start..start.checked_add(*count as usize)?)
        })
        .collect()
}

/// `encoded`, a TIFF written from edited pixels, with the metadata of
/// `original` added: EXIF, GPS, the color profile, XMP and descriptive
/// TIFF tags, and the orientation reset. `None` when either cannot be
/// read, in which case the caller keeps `encoded` as it is.
pub fn carry(original: &[u8], encoded: &[u8]) -> Option<Vec<u8>> {
    rewrite(original, Some(encoded))
}

/// The notes in the EXIF block of a photo, written anew for a picture made
/// from it: upright now, and without the pictures of the photo as it was,
/// with what has been cropped away or covered. Copied as it is, the block
/// would bring its small preview, and bytes nothing points to any more.
pub fn edited_exif(original: &[u8]) -> Option<Vec<u8>> {
    rewrite(original, None)
}

fn rewrite(original: &[u8], encoded: Option<&[u8]>) -> Option<Vec<u8>> {
    // One damaged note does not take the others with it.
    let source = Reader::new()
        .continue_on_error(true)
        .read_raw(original.to_vec())
        .or_else(|error| error.distill_partial_result(|_| {}))
        .ok()?;
    let packet = packet(&source)
        .and_then(crate::xmp::for_edited)
        .map(|packet| Field {
            tag: Tag(Context::Tiff, XMP),
            ifd_num: In::PRIMARY,
            value: Value::Byte(packet),
        });
    let others = source.fields().filter(|field| match field.tag {
        // The camera's private notes often hold a larger preview.
        Tag::MakerNote | Tag(Context::Tiff, XMP) => false,
        // The pixels are written as RGB.
        Tag(Context::Tiff, 34675) => match &field.value {
            Value::Byte(icc) | Value::Undefined(icc, _) => icc.get(16..20) == Some(b"RGB "),
            _ => false,
        },
        _ => !matches!(field.value, Value::Unknown(..)),
    });
    write(encoded, others.chain(&packet), source.little_endian())
}

/// Read both BYTE and UNDEFINED profiles without copying the whole TIFF.
pub fn profile(file: &[u8]) -> Option<Vec<u8>> {
    use tiff::tags::{Type, ValueBuffer};
    if !is_tiff(file) {
        return None;
    }
    let mut reader = tiff::decoder::Decoder::new(std::io::Cursor::new(file)).ok()?;
    let mut profile = ValueBuffer::empty(Type::UNDEFINED);
    reader
        .image_ifd()
        .find_tag_buf(tiff::tags::Tag::IccProfile, &mut profile)
        .ok()??;
    Some(profile.as_bytes().to_vec())
}

/// Carry an RGB profile across formats without copying layout or sensor tags.
pub fn with_profile(encoded: &[u8], profile: Vec<u8>) -> Option<Vec<u8>> {
    let field = Field {
        tag: Tag(Context::Tiff, 34675), // InterColorProfile
        ifd_num: In::PRIMARY,
        value: Value::Undefined(profile, 0),
    };
    write(Some(encoded), std::iter::once(&field), true)
}

/// `fields` as a TIFF, around the picture `encoded` if there is one.
fn write<'a>(
    encoded: Option<&[u8]>,
    fields: impl Iterator<Item = &'a Field>,
    little_endian: bool,
) -> Option<Vec<u8>> {
    let (target, data);
    let mut writer = Writer::new();
    if let Some(encoded) = encoded {
        target = Reader::new().read_raw(encoded.to_vec()).ok()?;
        data = strips(encoded, &target)?;
        for field in target.fields().filter(|field| field.ifd_num == In::PRIMARY) {
            if is_layout(field.tag) && field.tag != Tag::Orientation {
                writer.push_field(field);
            }
        }
        writer.set_strips(&data, In::PRIMARY);
    }
    let upright = Field {
        tag: Tag::Orientation,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![1]),
    };
    writer.push_field(&upright);
    for field in fields.filter(|field| field.ifd_num == In::PRIMARY) {
        if !is_layout(field.tag) {
            writer.push_field(field);
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    writer.write(&mut out, little_endian).ok()?;
    Some(out.into_inner())
}

/// The XMP packet of a TIFF file, from its first image's tags.
pub fn xmp(file: &[u8]) -> Option<Vec<u8>> {
    if !is_tiff(file) {
        return None;
    }
    packet(&Reader::new().read_raw(file.to_vec()).ok()?)
}

fn packet(exif: &exif::Exif) -> Option<Vec<u8>> {
    let field = exif.get_field(Tag(Context::Tiff, XMP), In::PRIMARY)?;
    match &field.value {
        Value::Byte(bytes) | Value::Undefined(bytes, _) => Some(bytes.clone()),
        Value::Ascii(parts) => Some(parts.concat()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small TIFF with a make, an EXIF exposure time, GPS, an ICC profile
    /// stand-in, XMP and a sideways orientation.
    fn original(xmp: &str) -> Vec<u8> {
        let pixels = vec![200u8; 4 * 3 * 3];
        let fields = [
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
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![6]),
            },
            Field {
                tag: Tag::Make,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"Prevcam".to_vec()]),
            },
            Field {
                tag: Tag::ExposureTime,
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![(1, 250).into()]),
            },
            Field {
                tag: Tag::GPSLatitudeRef,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"N".to_vec()]),
            },
            Field {
                tag: Tag(Context::Tiff, 34675),
                ifd_num: In::PRIMARY,
                value: Value::Undefined(b"0123456789abcdefRGB ".to_vec(), 0),
            },
            Field {
                tag: Tag(Context::Tiff, XMP),
                ifd_num: In::PRIMARY,
                value: Value::Byte(xmp.into()),
            },
            Field {
                tag: Tag(Context::Tiff, 37724),
                ifd_num: In::PRIMARY,
                value: Value::Undefined(b"layers".to_vec(), 0),
            },
            Field {
                tag: Tag::MakerNote,
                ifd_num: In::PRIMARY,
                value: Value::Undefined(b"private preview".to_vec(), 0),
            },
        ];
        let strips: [&[u8]; 1] = [&pixels];
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        writer.set_strips(&strips, In::PRIMARY);
        let mut out = std::io::Cursor::new(Vec::new());
        writer.write(&mut out, true).unwrap();
        out.into_inner()
    }

    fn edited() -> Vec<u8> {
        // As the editor writes it: through the image crate, without metadata.
        let image = image::RgbaImage::from_pixel(3, 4, image::Rgba([10, 20, 30, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut out, image::ImageFormat::Tiff)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn edited_tiffs_keep_the_metadata() {
        let carried = carry(&original("<x:xmpmeta/>"), &edited()).unwrap();
        let exif = Reader::new().read_raw(carried.clone()).unwrap();
        let text = |tag| {
            exif.get_field(tag, In::PRIMARY)
                .map(|field| field.display_value().to_string())
        };
        assert_eq!(text(Tag::Make).as_deref(), Some("\"Prevcam\""));
        assert!(exif.get_field(Tag::ExposureTime, In::PRIMARY).is_some());
        assert!(exif.get_field(Tag::GPSLatitudeRef, In::PRIMARY).is_some());
        assert!(
            exif.get_field(Tag(Context::Tiff, 34675), In::PRIMARY)
                .is_some()
        );
        assert_eq!(xmp(&carried).as_deref(), Some(&b"<x:xmpmeta/>"[..]));
        for old in [b"private preview".as_slice(), b"layers"] {
            assert!(!carried.windows(old.len()).any(|bytes| bytes == old));
        }
        // The new pixels and layout, upright.
        assert_eq!(
            uint(exif.get_field(Tag::ImageWidth, In::PRIMARY).unwrap()),
            [3]
        );
        assert_eq!(
            uint(exif.get_field(Tag::Orientation, In::PRIMARY).unwrap()),
            [1]
        );
        let image = image::load_from_memory(&carried).unwrap().into_rgba8();
        assert_eq!(image.dimensions(), (3, 4));
        assert_eq!(image.get_pixel(1, 1).0, [10, 20, 30, 255]);
    }

    #[test]
    fn xmp_is_read_from_tiffs_only() {
        let file = original("<x:xmpmeta/>");
        assert_eq!(xmp(&file).as_deref(), Some(&b"<x:xmpmeta/>"[..]));
        assert!(xmp(&edited()).is_none());
        assert!(xmp(b"\xff\xd8 not a tiff").is_none());
    }

    /// A TIFF may say where it was taken twice: in its EXIF and in its XMP.
    #[test]
    fn a_removed_location_is_gone_from_the_whole_file() {
        let file = original(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" xmlns:exif=\"http://ns.adobe.com/exif/1.0/\" \
             exif:GPSLatitude=\"52,30.0N\" exif:ExposureTime=\"1/200\"/>",
        );
        let cleaned = crate::metadata::remove_location(file).unwrap();
        let left = String::from_utf8(xmp(&cleaned).unwrap()).unwrap();
        assert!(
            !left.contains("GPS") && left.contains("ExposureTime"),
            "{left}"
        );
        assert!(!cleaned.windows(7).any(|part| part == b"52,30.0"));
        let exif = Reader::new().read_raw(cleaned.clone()).unwrap();
        assert!(exif.get_field(Tag::GPSLatitudeRef, In::PRIMARY).is_none());
        assert!(exif.get_field(Tag::Make, In::PRIMARY).is_some());
        assert!(image::load_from_memory(&cleaned).is_ok());
    }

    #[test]
    fn an_edited_photos_notes_hold_no_picture_of_it_before() {
        use crate::exif_edit::fixture::{PREVIEW, exif, with_preview};
        let holds = |notes: &[u8], old: &[u8]| notes.windows(old.len()).any(|part| part == old);
        let mut original_notes = with_preview(6);
        // Left behind by some other program: nothing points to it.
        original_notes.extend_from_slice(b"an older preview");
        let edited_notes = edited_exif(&original_notes).unwrap();
        assert!(!holds(&edited_notes, PREVIEW) && !holds(&edited_notes, b"older preview"));
        let read = |notes: Vec<u8>| Reader::new().read_raw(notes).unwrap();
        let (before, after) = (read(exif(1)), read(edited_notes));
        for field in before.fields() {
            let kept = after.get_field(field.tag, field.ifd_num).unwrap();
            assert_eq!(
                kept.display_value().to_string(),
                field.display_value().to_string()
            );
        }
        let layered = edited_exif(&original("<x:xmpmeta/>")).unwrap();
        assert!(!holds(&layered, b"private preview") && !holds(&layered, b"layers"));
        assert!(holds(&layered, b"Prevcam") && holds(&layered, b"<x:xmpmeta/>"));
        assert_eq!(edited_exif(b"not notes"), None);
    }

    /// One note that points outside the block leaves the others alone.
    #[test]
    fn a_damaged_note_does_not_take_the_others_with_it() {
        let mut notes = crate::exif_edit::fixture::exif(6);
        // The make, which now says it is elsewhere.
        notes[18..22].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Reader::new().read_raw(notes.clone()).is_err());
        let kept = Reader::new()
            .read_raw(edited_exif(&notes).unwrap())
            .unwrap();
        assert!(kept.get_field(Tag::Make, In::PRIMARY).is_none());
        assert!(kept.get_field(Tag::GPSLatitude, In::PRIMARY).is_some());
    }

    #[test]
    fn a_location_in_the_notes_within_a_jpegs_exif_block_goes_too() {
        use img_parts::ImageEXIF;
        let inner = original(
            r#"<metadata xmlns:e="http://ns.adobe.com/exif/1.0/" e:GPSLatitude="52,30.0N" e:ExposureTime="1/200"/>"#,
        );
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(4, 3)
            .write_to(&mut bytes, image::ImageFormat::Jpeg)
            .unwrap();
        let mut jpeg = crate::xmp::open(bytes.into_inner()).unwrap();
        jpeg.set_exif(Some(inner.into()));
        let saved = crate::metadata::remove_location(crate::xmp::into_bytes(jpeg)).unwrap();
        assert!(!saved.windows(7).any(|part| part == b"52,30.0"));
        assert!(saved.windows(12).any(|part| part == b"ExposureTime"));
        assert!(image::load_from_memory(&saved).is_ok());
    }
}
