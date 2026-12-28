//! A photo's own notes: its color profile, date, camera and captions, read
//! past the small faults that programs showing the picture pass over.

use std::io::Read;

use bytes::Bytes;
use img_parts::png::{Png, PngChunk};
use img_parts::riff::{RiffChunk, RiffContent};
use img_parts::webp::{CHUNK_EXIF, CHUNK_ICCP, CHUNK_XMP, WebP};
use img_parts::{DynImage, ImageEXIF, ImageICC};

const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// A compressed profile that opens to more than this is left out.
const MOST_PROFILE: u64 = 16 * 1024 * 1024;

/// JPEG, PNG and WebP, which keep their notes in pieces beside the picture.
pub(crate) fn in_pieces(file: &[u8]) -> bool {
    file.starts_with(b"\xff\xd8") || file.starts_with(PNG_START) || file.starts_with(b"RIFF")
}

/// The whole file taken apart, to be written again.
pub(crate) fn whole(file: &Bytes) -> Option<DynImage> {
    crate::xmp::open(file.clone()).or_else(|| mended(file))
}

/// The file taken apart to read its notes. Never write this one: of a WebP
/// with a fault it holds the notes alone.
pub(crate) fn open(file: &[u8]) -> Option<DynImage> {
    if !in_pieces(file) {
        return None;
    }
    whole(&Bytes::copy_from_slice(file)).or_else(|| webp_notes(file))
}

/// Every reader leaves out a piece beside the picture whose checksum is
/// wrong, and shows the photo. Written notes are kept all the same: a date
/// with a wrong checksum is still the date.
fn mended(file: &[u8]) -> Option<DynImage> {
    let mut png = Png::from_bytes(Bytes::from_static(PNG_START)).ok()?;
    let mut rest = file.strip_prefix(PNG_START)?;
    while let Some((length, more)) = rest.split_first_chunk::<4>()
        && let Some((kind, more)) = more.split_first_chunk::<4>()
        && let Some((contents, more)) = more.split_at_checked(u32::from_be_bytes(*length) as usize)
        && let Some((sum, more)) = more.split_first_chunk::<4>()
    {
        rest = more;
        let mut checksum = flate2::Crc::new();
        checksum.update(kind);
        checksum.update(contents);
        let right = checksum.sum() == u32::from_be_bytes(*sum);
        if !right && kind[0].is_ascii_uppercase() {
            return None;
        }
        if right || matches!(kind, b"eXIf" | b"iTXt" | b"tEXt" | b"zTXt") {
            let chunk = PngChunk::new(*kind, Bytes::copy_from_slice(contents));
            png.chunks_mut().push(chunk);
        }
        if kind == b"IEND" {
            return Some(DynImage::Png(png));
        }
    }
    None
}

fn webp_notes(file: &[u8]) -> Option<DynImage> {
    let notes = crate::riff::pieces(file)
        .filter(|(name, _)| {
            [CHUNK_ICCP, CHUNK_EXIF, CHUNK_XMP]
                .iter()
                .any(|n| n == name)
        })
        .filter_map(|(name, data)| {
            let data = RiffContent::Data(Bytes::copy_from_slice(data));
            Some(RiffChunk::new(name.try_into().ok()?, data))
        })
        .collect();
    let list = RiffContent::List {
        kind: file.get(8..12)?.try_into().ok(),
        subchunks: notes,
    };
    let webp = WebP::new(RiffChunk::new(*b"RIFF", list)).ok()?;
    Some(DynImage::WebP(webp))
}

/// The EXIF block, also one that cannot be read. An empty one is none.
pub(crate) fn exif(image: &DynImage) -> Option<Bytes> {
    let block = match image {
        // The package passes over a block with a damaged start.
        DynImage::WebP(webp) => webp.chunk_by_id(CHUNK_EXIF)?.content().data()?.clone(),
        _ => image.exif()?,
    };
    let block = match block.strip_prefix(b"Exif\0\0") {
        Some(bare) => block.slice_ref(bare),
        None => block,
    };
    block.iter().any(|byte| *byte != 0).then_some(block)
}

/// Puts an EXIF block in. macOS passes over one that stands behind the picture
/// of a PNG, where the package puts it.
pub(crate) fn set_exif(image: &mut DynImage, block: Bytes) {
    image.set_exif(Some(block));
    if let DynImage::Png(png) = image {
        let at = |kind| png.chunks().iter().position(|chunk| &chunk.kind() == kind);
        if let (Some(block), Some(picture)) = (at(b"eXIf"), at(b"IDAT"))
            && picture < block
        {
            let block = png.chunks_mut().remove(block);
            png.chunks_mut().insert(picture, block);
        }
    }
}

/// The color profile. `Err` for one that is there and cannot be read.
pub(crate) fn profile(image: &DynImage) -> Result<Option<Bytes>, ()> {
    match image {
        // The package stops at a part without its two numbers.
        DynImage::Jpeg(jpeg) => {
            let cut = jpeg.segments().iter().any(|segment| {
                let part = segment.contents().strip_prefix(b"ICC_PROFILE\0");
                segment.marker() == img_parts::jpeg::markers::APP2
                    && part.is_some_and(|part| part.len() < 2)
            });
            (!cut).then(|| jpeg.icc_profile()).ok_or(())
        }
        DynImage::Png(png) => png_profile(png),
        DynImage::WebP(webp) => Ok(webp.icc_profile()),
    }
}

/// Not through the package, which has no limit on what a profile opens to
/// and stops at one without its name.
fn png_profile(png: &Png) -> Result<Option<Bytes>, ()> {
    let mut before = png.chunks().iter().take_while(|c| &c.kind() != b"IDAT");
    let Some(chunk) = before.find(|chunk| &chunk.kind() == b"iCCP") else {
        return Ok(None);
    };
    let contents = chunk.contents();
    let name = contents.iter().take(80).position(|byte| *byte == 0);
    let name = name.filter(|length| *length > 0).ok_or(())?;
    let Some([0, packed @ ..]) = contents.get(name + 1..) else {
        return Err(());
    };
    let mut profile = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .take(MOST_PROFILE + 1)
        .read_to_end(&mut profile)
        .map_err(|_| ())?;
    let fits = profile.len() as u64 <= MOST_PROFILE;
    fits.then(|| Some(profile.into())).ok_or(())
}

/// Whether an edited photo written over this file keeps its colors, date,
/// camera and captions. What it cannot keep is said before it is written.
pub(crate) fn kept(file: &[u8]) -> bool {
    if !in_pieces(file) {
        return !crate::tiff_meta::is_big(file)
            && (!crate::tiff_meta::is_tiff(file) || crate::tiff_meta::rewritable(file));
    }
    let Some(image) = open(file) else {
        return false;
    };
    let most = most_exif(&image);
    let block =
        exif(&image).is_none_or(|block| crate::tiff_meta::edited_exif(&block, most).is_some());
    let captions = crate::xmp::checked_packet(&image).is_ok_and(|packet| {
        packet.is_none_or(|p| p.is_empty() || !crate::xmp::for_edited(p).is_empty())
    });
    block && captions && profile(&image).is_ok()
}

/// A JPEG has room for so much and no more.
pub(crate) fn most_exif(image: &DynImage) -> usize {
    match image {
        DynImage::Jpeg(_) => crate::xmp::JPEG_SEGMENT - b"Exif\0\0".len(),
        _ => usize::MAX,
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
#[path = "notes_tests.rs"]
mod tests;
