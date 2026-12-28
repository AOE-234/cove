//! What a TIFF's tags say before its pixels are read.

use std::io::Cursor;

use tiff::decoder::Decoder;
use tiff::tags::Tag;

use crate::ImageFormat;
use crate::decode::{self, DecodeError, Decoded, still_decoder};

struct Kind {
    /// The bytes one row takes while it is read, with all its channels.
    row: u64,
    /// The Mac reads this file right and our own reader does not.
    for_mac: bool,
    /// One channel besides the colors, which the file does not name. The Mac
    /// would take it for transparency.
    unnamed: bool,
    /// Our own reader shifts the colors of such a file.
    shifted: bool,
    /// The colors were already multiplied by the transparency.
    premultiplied: bool,
    /// The Mac opens this file and leaves its transparency out.
    loses_transparency: bool,
}

const FAX: std::ops::RangeInclusive<u64> = 2..=4;

fn look(bytes: &[u8]) -> Option<Kind> {
    let mut reader = Decoder::new(Cursor::new(bytes)).ok()?;
    let mut all = |tag| reader.find_tag_unsigned_vec::<u64>(tag).ok().flatten();
    let extra = all(Tag::ExtraSamples).unwrap_or_default();
    let bits = all(Tag::BitsPerSample).and_then(|bits| bits.into_iter().max());
    let mut one = |tag| all(tag).and_then(|values| values.first().copied());
    let samples = one(Tag::SamplesPerPixel).unwrap_or(1);
    let width = one(Tag::ImageWidth)?;
    let tile = one(Tag::TileWidth);
    let row = width
        .max(tile.unwrap_or(0))
        .saturating_mul(samples)
        .saturating_mul(bits.unwrap_or(1))
        .div_ceil(8);

    let is = |value: Option<u64>, wanted| value == Some(wanted);
    // Channels besides color and one transparency are left out before the
    // steps that still count them.
    let colors = match one(Tag::PhotometricInterpretation) {
        Some(0 | 1 | 3 | 4) => 1,
        Some(5) => 4,
        _ => 3,
    };
    let named = extra.len() > 1 || matches!(extra.first(), Some(1 | 2));
    let unnamed = samples == colors + 1 && !named;
    let stepped = tile.is_some() || one(Tag::Predictor).is_some_and(|kind| kind > 1);
    let separate = is(one(Tag::PlanarConfiguration), 2);
    let planes = separate && tile.is_some();
    let clear = extra.iter().any(|kind| matches!(kind, 1 | 2));
    let fax = one(Tag::Compression).is_some_and(|kind| FAX.contains(&kind))
        && (is(one(Tag::FillOrder), 2)
            || one(Tag::RowsPerStrip).is_some_and(|rows| rows > u64::from(u16::MAX)));
    Some(Kind {
        row,
        for_mac: !unnamed && (extra.len() > 1 && stepped || planes) || fax,
        unnamed,
        shifted: unnamed && stepped && !planes,
        premultiplied: extra.first() == Some(&1),
        loses_transparency: separate && clear && (tile.is_some() || colors != 3),
    })
}

/// A row is held in memory whatever the picture's own size is. Photoshop
/// files may have dozens of channels, so only the row has a limit.
pub(crate) fn rows_fit(bytes: &[u8]) -> Result<(), DecodeError> {
    const MOST: u64 = 64 << 20;
    let fits = look(bytes).is_none_or(|kind| kind.row <= MOST);
    fits.then_some(()).ok_or(DecodeError::TooLarge(None))
}

pub(crate) fn loses_transparency(bytes: &[u8]) -> bool {
    look(bytes).is_some_and(|kind| kind.loses_transparency)
}

/// The unnamed channel is read as transparency, which no step gets wrong,
/// and then not shown.
fn opaque(bytes: &[u8]) -> Option<Decoded> {
    let mut named = bytes.to_vec();
    crate::exif_edit::name_transparency(&mut named)?;
    let mut decoded = decode::still(&named, ImageFormat::Tiff).ok()?;
    for pixel in decoded.frames[0].pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Some(decoded)
}

/// The Mac's reader takes the kinds ours refuses or gets wrong.
pub(crate) fn still(bytes: &[u8]) -> Result<Decoded, DecodeError> {
    let kind = look(bytes);
    let mac = match still_decoder(bytes, ImageFormat::Tiff) {
        Ok(_) => kind.as_ref().is_some_and(|kind| kind.for_mac),
        Err(DecodeError::Invalid(_)) => {
            crate::tiff_meta::is_tiff(bytes) && kind.as_ref().is_none_or(|kind| !kind.unnamed)
        }
        Err(error) => return Err(error),
    };
    if mac && let Some(decoded) = crate::apple::first_tiff_page(bytes) {
        return Ok(decoded);
    }
    if kind.as_ref().is_some_and(|kind| kind.shifted)
        && let Some(decoded) = opaque(bytes)
    {
        return Ok(decoded);
    }
    let mut decoded = decode::still(bytes, ImageFormat::Tiff)?;
    if kind.is_some_and(|kind| kind.premultiplied) {
        crate::unpremultiply(&mut decoded.frames[0].pixels);
    }
    Ok(decoded)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#[path = "tiff_kind_tests.rs"]
mod tests;
