//! Reading EXIF from files that may be damaged, or made to fill the memory.

use std::io::Cursor;

use exif::{Error, Exif, Field, Reader, Value};

/// What could be read, also when a part is damaged.
fn partly(answer: Result<Exif, Error>) -> Option<Exif> {
    answer
        .or_else(|error| error.distill_partial_result(|_| ()))
        .ok()
}

fn reader() -> Reader {
    let mut reader = Reader::new();
    reader.continue_on_error(true);
    reader
}

/// From a photo. `Err` when there are notes, and none can be read.
pub(crate) fn photo(file: &[u8]) -> Result<Option<Exif>, ()> {
    match reader().read_from_container(&mut Cursor::new(file)) {
        Err(Error::NotFound(_)) => Ok(None),
        answer => partly(answer).map(Some).ok_or(()),
    }
}

/// From a TIFF file or an EXIF block.
pub(crate) fn block(data: Vec<u8>) -> Option<Exif> {
    partly(reader().read_raw(data))
}

fn size(value: &Value) -> usize {
    match value {
        Value::Byte(bytes) | Value::Undefined(bytes, _) => bytes.len(),
        Value::Ascii(parts) => parts.iter().map(|part| part.len() + 1).sum(),
        Value::SByte(values) => values.len(),
        Value::Short(values) => values.len() * 2,
        Value::SShort(values) => values.len() * 2,
        Value::Long(values) => values.len() * 4,
        Value::SLong(values) => values.len() * 4,
        Value::Rational(values) => values.len() * 8,
        Value::SRational(values) => values.len() * 8,
        Value::Float(values) => values.len() * 4,
        Value::Double(values) => values.len() * 8,
        Value::Unknown(..) => 0,
    }
}

/// All fields, or `None` when they are more than the block they come from
/// can hold: then many share the same bytes, and each is a copy.
pub(crate) fn fields(exif: &Exif) -> Option<Vec<&Field>> {
    fields_within(exif, exif.buf().len() + (64 << 20))
}

fn fields_within(exif: &Exif, most: usize) -> Option<Vec<&Field>> {
    let mut room = most;
    exif.fields()
        .map(|field| {
            room = room.checked_sub(size(&field.value))?;
            Some(field)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{In, Tag};

    /// Entries of one directory: tag, type, count and value or its place.
    fn directory(entries: &[(u16, u16, u32, u32)], next: u32) -> Vec<u8> {
        let mut out = (entries.len() as u16).to_le_bytes().to_vec();
        for (tag, kind, count, value) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend(next.to_le_bytes());
        out
    }

    #[test]
    fn a_directory_named_twice_leaves_the_rest_readable() {
        let camera = u32::from_le_bytes(*b"Cam\0");
        let list = directory(&[(0x010f, 2, 4, camera), (0x8769, 4, 1, 8)], 0);
        let tiff = [b"II*\0\x08\0\0\0".to_vec(), list].concat();
        let exif = block(tiff.clone()).unwrap();
        let make = exif.get_field(Tag::Make, In::PRIMARY).unwrap();
        assert_eq!(make.display_value().to_string(), "\"Cam\"");
        assert_eq!(fields(&exif).unwrap().len(), 1);

        let jpeg = {
            let mut out = Cursor::new(Vec::new());
            image::RgbImage::new(4, 4)
                .write_to(&mut out, image::ImageFormat::Jpeg)
                .unwrap();
            let mut photo = crate::xmp::open(out.into_inner()).unwrap();
            img_parts::ImageEXIF::set_exif(&mut photo, Some(tiff.into()));
            crate::xmp::into_bytes(photo)
        };
        let named = |photo: &[u8]| {
            let details = crate::metadata::read(photo);
            details
                .fields
                .iter()
                .any(|f| f.label == crate::metadata::Label::Make)
        };
        assert!(named(&jpeg));
        assert!(named(&crate::encode::carry_metadata(&jpeg, jpeg.clone())));
    }
}
