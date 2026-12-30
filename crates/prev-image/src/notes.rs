//! A photo's own notes: its color profile, date, camera and captions, read
//! past the small faults that programs showing the picture pass over.

use std::io::Read;

use bytes::Bytes;
use img_parts::jpeg::{Jpeg, JpegSegment, markers};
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

/// Details an older PNG keeps as text, when they start as `wanted` says.
pub(crate) fn from_text(image: &DynImage, wanted: impl Fn(&[u8]) -> bool) -> Option<Bytes> {
    let DynImage::Png(png) = image else {
        return None;
    };
    let raw = |chunk: &PngChunk| {
        let named = chunk.contents().starts_with(RAW);
        let text = named.then(|| crate::xmp::png_text(chunk.kind(), chunk.contents()))??;
        Some(crate::details::raw_profile(&text)?.1).filter(|details| wanted(details))
    };
    png.chunks().iter().find_map(raw).map(Bytes::from)
}

/// Photoshop's resources, as an older PNG keeps them.
fn text_resources(image: &DynImage) -> Option<Bytes> {
    let mark = crate::details::resources_mark;
    let details = from_text(image, |details| mark(details).is_some())?;
    Some(details.slice(mark(&details)?..))
}

/// What else a JPEG or PNG says of itself, for a picture made from it and
/// written the same way: captions, comments, texts and print size, and for a
/// PNG the numbers that tell its colors. Whether there was anything.
pub(crate) fn carry_rest(from: &DynImage, to: &mut DynImage) -> bool {
    match (from, to) {
        (DynImage::Jpeg(from), DynImage::Jpeg(to)) => {
            const MARK: &[u8] = b"Photoshop 3.0\0";
            let resources = crate::details::jpeg_resources(from);
            let resources = crate::details::resources_for_edited(&resources).unwrap_or_default();
            let parts = resources.chunks(crate::xmp::JPEG_SEGMENT - MARK.len());
            let parts = parts.map(|part| {
                let contents = [MARK, part].concat().into();
                JpegSegment::new_with_contents(markers::APP13, contents)
            });
            let comments = from.segments_by_marker(markers::COM).cloned();
            let rest: Vec<_> = parts.chain(comments).collect();
            let size = jfif_size(from);
            let found = !rest.is_empty() || size.is_some();
            to.segments_mut().splice(0..0, rest);
            if let Some(size) = size
                && let Some(head) = to.segments_mut().iter_mut().find(|s| is_jfif(s))
            {
                let mut contents = head.contents().to_vec();
                contents[JFIF_SIZE].copy_from_slice(&size);
                *head = JpegSegment::new_with_contents(markers::APP0, contents.into());
            }
            found
        }
        (DynImage::Png(from), DynImage::Png(to)) => {
            let chunks = from.chunks().iter().filter(|chunk| match &chunk.kind() {
                b"gAMA" | b"cHRM" | b"sRGB" | b"cICP" | b"mDCV" | b"cLLI" => true,
                // One that is not even belongs to the photo as it was turned.
                b"pHYs" => {
                    let size = chunk.contents();
                    size.len() == 9 && size[..4] == size[4..8]
                }
                b"tEXt" | b"zTXt" | b"iTXt" => {
                    !crate::xmp::is_png_xmp(chunk) && !chunk.contents().starts_with(RAW)
                }
                _ => false,
            });
            let mut rest: Vec<_> = chunks.cloned().collect();
            if let Some(resources) = text_resources(&DynImage::Png(from.clone())) {
                let kept = crate::details::resources_for_edited(&resources);
                let kept = kept.unwrap_or_default();
                let digits: String = kept.iter().map(|byte| format!("{byte:02x}")).collect();
                let text = format!("\niptc\n{:8}\n{digits}\n", kept.len());
                let name = "Raw profile type iptc";
                let text = crate::xmp::png_text_contents(*b"zTXt", name, text.as_bytes());
                rest.push(PngChunk::new(*b"zTXt", text.into()));
            }
            let head = 1.min(to.chunks().len());
            let found = !rest.is_empty();
            to.chunks_mut().splice(head..head, rest);
            found
        }
        _ => false,
    }
}

const RAW: &[u8] = b"Raw profile type ";
/// The unit, and how many dots of it stand side by side and above another.
const JFIF_SIZE: std::ops::Range<usize> = 7..12;

fn is_jfif(segment: &JpegSegment) -> bool {
    let contents = segment.contents();
    segment.marker() == markers::APP0 && contents.starts_with(b"JFIF\0") && contents.len() >= 14
}

fn jfif_size(jpeg: &Jpeg) -> Option<[u8; 5]> {
    let head = jpeg.segments().iter().find(|segment| is_jfif(segment))?;
    let size: [u8; 5] = head.contents()[JFIF_SIZE].try_into().ok()?;
    (size[1..3] == size[3..5]).then_some(size)
}

/// The color profile. `Err` for one that is there and cannot be read.
pub(crate) fn profile(image: &DynImage) -> Result<Option<Bytes>, ()> {
    match image {
        // The package stops at a part without its two numbers.
        DynImage::Jpeg(jpeg) => {
            let cut = jpeg.segments().iter().any(|segment| {
                let part = segment.contents().strip_prefix(b"ICC_PROFILE\0");
                segment.marker() == markers::APP2 && part.is_some_and(|part| part.len() < 2)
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
    let resources = match &image {
        DynImage::Jpeg(jpeg) => {
            let resources = crate::details::jpeg_resources(jpeg);
            crate::details::resources_for_edited(&resources).is_ok()
        }
        DynImage::Png(_) => text_resources(&image)
            .is_none_or(|resources| crate::details::resources_for_edited(&resources).is_ok()),
        DynImage::WebP(_) => true,
    };
    block && captions && resources && profile(&image).is_ok()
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
