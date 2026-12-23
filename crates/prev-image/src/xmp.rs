//! XMP packets, and the notes of JPEG, PNG and WebP files put where other
//! programs look for them.

use std::io::Read;

use bytes::Bytes;
use img_parts::DynImage;
use img_parts::jpeg::{Jpeg, JpegSegment, markers};
use img_parts::png::PngChunk;
use img_parts::riff::{RiffChunk, RiffContent};
use img_parts::webp::{CHUNK_EXIF, CHUNK_ICCP, CHUNK_VP8L, CHUNK_VP8X, CHUNK_XMP, WebP};

const JPEG_XMP_PREFIX: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// What starts each part of the notes that are too long for one segment.
const JPEG_MORE_XMP: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
/// The most one JPEG segment holds, after the two bytes of its length.
pub(crate) const JPEG_SEGMENT: usize = 65_533;
const PNG_XMP_NAME: &[u8] = b"XML:com.adobe.xmp\0";
/// A compressed packet that opens to more than this is left out.
const MOST_XMP: u64 = 16 * 1024 * 1024;

fn is_jpeg_xmp(segment: &JpegSegment) -> bool {
    segment.marker() == markers::APP1 && segment.contents().starts_with(JPEG_XMP_PREFIX)
}

fn is_jpeg_exif(segment: &JpegSegment) -> bool {
    segment.marker() == markers::APP1 && segment.contents().starts_with(b"Exif\0\0")
}

fn is_png_xmp(chunk: &PngChunk) -> bool {
    &chunk.kind() == b"iTXt" && chunk.contents().starts_with(PNG_XMP_NAME)
}

/// The text of an iTXt chunk: keyword NUL, compression flag, compression
/// method, language NUL, translated keyword NUL, text.
fn png_itxt_text(contents: &[u8]) -> Option<Vec<u8>> {
    let after_nul = |from: &[u8]| from.iter().position(|byte| *byte == 0).map(|at| at + 1);
    let rest = &contents[after_nul(contents)?..];
    let [flag @ 0..=1, 0, rest @ ..] = rest else {
        return None;
    };
    let rest = &rest[after_nul(rest)?..];
    let text = &rest[after_nul(rest)?..];
    if *flag == 0 {
        return Some(text.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(text)
        .take(MOST_XMP + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= MOST_XMP).then_some(out)
}

/// A JPEG, PNG or WebP file taken apart, to read or change its notes.
pub(crate) fn open(file: impl Into<Bytes>) -> Option<DynImage> {
    DynImage::from_bytes(file.into()).ok().flatten()
}

/// The XMP packet of a JPEG, PNG, WebP or TIFF file, if it has one.
pub fn extract(file: &[u8]) -> Option<Vec<u8>> {
    if crate::tiff_meta::is_tiff(file) {
        return crate::tiff_meta::xmp(file);
    }
    packet(&open(Bytes::copy_from_slice(file))?)
}

pub(crate) fn packet(image: &DynImage) -> Option<Vec<u8>> {
    checked_packet(image).ok().flatten()
}

/// The file's one packet, if it has any. Notes that are damaged, too long or
/// there twice are an error: they must not be written over in silence, nor
/// called free of a location.
pub(crate) fn checked_packet(image: &DynImage) -> Result<Option<Vec<u8>>, ()> {
    let mut packets: Vec<Option<Vec<u8>>> = match image {
        DynImage::Jpeg(jpeg) => jpeg
            .segments()
            .iter()
            .filter(|segment| is_jpeg_xmp(segment))
            .map(|segment| Some(segment.contents()[JPEG_XMP_PREFIX.len()..].to_vec()))
            .collect(),
        DynImage::Png(png) => png
            .chunks()
            .iter()
            .filter(|chunk| is_png_xmp(chunk))
            .map(|chunk| png_itxt_text(chunk.contents()))
            .collect(),
        DynImage::WebP(webp) => webp
            .chunks()
            .iter()
            .filter(|chunk| chunk.id() == CHUNK_XMP)
            .map(|chunk| chunk.content().data().map(|data| data.to_vec()))
            .collect(),
    };
    match packets.len() {
        0 => Ok(None),
        1 => packets.remove(0).ok_or(()).map(Some),
        _ => Err(()),
    }
}

/// The notes of a JPEG that go on past the first segment, put together.
/// Cove shows a location in them and changes nothing there.
pub(crate) fn further_on(image: &DynImage) -> Vec<u8> {
    let DynImage::Jpeg(jpeg) = image else {
        return Vec::new();
    };
    // Each part begins with whose it is (32 bytes), how long the whole is (4)
    // and where in it the part goes (4).
    let mut parts: Vec<_> = jpeg
        .segments()
        .iter()
        .filter(|segment| segment.marker() == markers::APP1)
        .filter_map(|segment| {
            let part = segment.contents().strip_prefix(JPEG_MORE_XMP)?;
            Some(((part.get(..32)?, part.get(36..40)?), part.get(40..)?))
        })
        .collect();
    parts.sort_by_key(|(place, _)| *place);
    parts.iter().flat_map(|(_, part)| *part).copied().collect()
}

/// Replaces or adds the XMP packet. False, and nothing changed, when the
/// packet is longer than a JPEG can hold.
#[must_use]
pub(crate) fn set_packet(image: &mut DynImage, packet: &[u8]) -> bool {
    match image {
        DynImage::Jpeg(jpeg) => {
            if JPEG_XMP_PREFIX.len() + packet.len() > JPEG_SEGMENT {
                return false;
            }
            let segments = jpeg.segments_mut();
            segments.retain(|segment| !is_jpeg_xmp(segment));
            let contents = [JPEG_XMP_PREFIX, packet].concat();
            segments.insert(
                0,
                JpegSegment::new_with_contents(markers::APP1, contents.into()),
            );
        }
        DynImage::Png(png) => {
            let chunks = png.chunks_mut();
            chunks.retain(|chunk| !is_png_xmp(chunk));
            // Not compressed, and no language or translated keyword.
            let contents = [PNG_XMP_NAME, &[0; 4], packet].concat();
            // Just after IHDR, as the XMP specification recommends.
            chunks.insert(
                1.min(chunks.len()),
                PngChunk::new(*b"iTXt", contents.into()),
            );
        }
        DynImage::WebP(webp) => {
            webp.remove_chunks_by_id(CHUNK_XMP);
            webp.chunks_mut().push(RiffChunk::new(
                CHUNK_XMP,
                RiffContent::Data(Bytes::copy_from_slice(packet)),
            ));
        }
    }
    true
}

/// The file, with its notes in the order and under the marks other programs
/// find them by.
pub(crate) fn into_bytes(mut image: DynImage) -> Vec<u8> {
    match &mut image {
        DynImage::Jpeg(jpeg) => order_segments(jpeg),
        DynImage::WebP(webp) => {
            mark_webp(webp);
        }
        DynImage::Png(_) => {}
    }
    image.encoder().bytes().into()
}

/// Every APPn comes before the image data (libjpeg takes no notice of a
/// colour profile after the frame header), JFIF first, then EXIF, then XMP.
/// The order of everything else is kept.
fn order_segments(jpeg: &mut Jpeg) {
    // A stable sort keeps the order the file had within each rank.
    jpeg.segments_mut().sort_by_key(|segment| match segment {
        segment if segment.marker() == markers::APP0 => 0,
        segment if is_jpeg_exif(segment) => 1,
        segment if is_jpeg_xmp(segment) => 2,
        segment if (markers::APP1..=markers::APP15).contains(&segment.marker()) => 3,
        _ => 4,
    });
}

/// A WebP with notes needs a header that says which it has. Readers pass
/// over the notes, and the transparency, it does not name.
fn mark_webp(webp: &mut WebP) -> Option<()> {
    let mut marks = 0;
    for (chunk, mark) in [(CHUNK_ICCP, 0x20), (CHUNK_EXIF, 0x08), (CHUNK_XMP, 0x04)] {
        if webp.has_chunk(chunk) {
            marks |= mark;
        }
    }
    if marks == 0 {
        return Some(());
    }
    // The lossless picture says itself whether it has transparency.
    let lossless = webp
        .chunk_by_id(CHUNK_VP8L)
        .and_then(|c| c.content().data());
    if lossless.is_some_and(|data| data.get(4).is_some_and(|flags| flags & 0x10 != 0)) {
        marks |= 0x10;
    }
    if !webp.has_chunk(CHUNK_VP8X) {
        let (width, height) = webp.dimensions()?;
        let [w, h] = [width, height].map(|side| side.saturating_sub(1).to_le_bytes());
        let header = [&[0; 4], &w[..3], &h[..3]].concat();
        let header = RiffChunk::new(CHUNK_VP8X, RiffContent::Data(header.into()));
        webp.chunks_mut().insert(0, header);
    }
    let mut chunks = webp.chunks_mut().iter_mut();
    let header = chunks.find(|chunk| chunk.id() == CHUNK_VP8X)?;
    if let RiffContent::Data(data) = header.content_mut() {
        let mut bytes = data.to_vec();
        *bytes.first_mut()? |= marks;
        *data = bytes.into();
    }
    Some(())
}

/// The packet of a photo for a picture made from it: upright now, and
/// without the small preview some programs keep, which shows the photo as
/// it was, with what has been cropped away or covered. `None` when it cannot
/// be read, so cannot be told free of one.
pub(crate) fn for_edited(mut packet: Vec<u8>) -> Option<Vec<u8>> {
    const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
    reset_orientation(&mut packet);
    let text = std::str::from_utf8(&packet).ok()?;
    if !text.contains("Thumbnails") {
        return Some(packet);
    }
    let text = text.trim_end_matches('\0');
    crate::metadata::remove_properties(text, XMP_NS, |name| name == "Thumbnails")
        .map(String::into_bytes)
}

/// Sets the orientation a packet gives to 1 (upright), in place.
fn reset_orientation(packet: &mut [u8]) {
    const NAME: &[u8] = b"tiff:Orientation";
    let mut from = 0;
    while let Some(at) = packet[from..]
        .windows(NAME.len())
        .position(|window| window == NAME)
    {
        from += at + NAME.len();
        // `="6"` as an attribute, `>6<` as an element.
        let skip = match packet.get(from) {
            Some(b'=') => 2,
            Some(b'>') => 1,
            _ => continue,
        };
        if let Some(turn @ b'1'..=b'8') = packet.get_mut(from + skip) {
            *turn = b'1';
        }
    }
}

/// `file` with `packet`, as the saving and keyword code writes it.
#[cfg(test)]
pub(crate) fn embed(file: Vec<u8>, packet: &[u8]) -> Vec<u8> {
    let mut image = open(file).unwrap();
    assert!(set_packet(&mut image, packet));
    into_bytes(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, RgbaImage};
    use std::io::Cursor;

    const PACKET: &[u8] = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF/></x:xmpmeta>"#;

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let image =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 200])));
        let image = if format == image::ImageFormat::Jpeg {
            DynamicImage::ImageRgb8(image.to_rgb8())
        } else {
            image
        };
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn round_trips_in_each_container() {
        for format in [
            image::ImageFormat::Jpeg,
            image::ImageFormat::Png,
            image::ImageFormat::WebP,
        ] {
            let original = encoded(format);
            let pixels = image::load_from_memory(&original).unwrap();
            assert_eq!(extract(&original), None, "{format:?}");
            let with_xmp = embed(original, PACKET);
            assert_eq!(extract(&with_xmp).as_deref(), Some(PACKET), "{format:?}");
            let replaced = embed(with_xmp, b"<x:xmpmeta/>");
            assert_eq!(
                extract(&replaced).as_deref(),
                Some(&b"<x:xmpmeta/>"[..]),
                "{format:?}"
            );
            assert!(
                image::load_from_memory(&replaced).unwrap() == pixels,
                "{format:?} keeps its picture and transparency"
            );
        }
        assert_eq!(extract(b"not an image"), None);
    }

    /// Other programs look for a WebP's notes only when its header names them.
    #[test]
    fn a_webps_header_names_its_notes_and_transparency() {
        let noted = embed(encoded(image::ImageFormat::WebP), PACKET);
        let Some(DynImage::WebP(webp)) = open(noted) else {
            panic!("not a WebP")
        };
        assert_eq!(webp.chunks()[0].id(), CHUNK_VP8X);
        let header = webp.chunks()[0].content().data().unwrap();
        assert_eq!(header[..], [0x14, 0, 0, 0, 3, 0, 0, 3, 0, 0]);
    }

    #[test]
    fn a_compressed_png_packet_is_read_and_replaced() {
        let mut packed =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut packed, PACKET).unwrap();
        let contents = [PNG_XMP_NAME, &[1, 0, 0, 0], &packed.finish().unwrap()].concat();
        let Some(DynImage::Png(mut png)) = open(encoded(image::ImageFormat::Png)) else {
            panic!("not a PNG")
        };
        png.chunks_mut()
            .insert(1, PngChunk::new(*b"iTXt", contents.into()));
        let file = png.encoder().bytes().to_vec();
        assert_eq!(extract(&file).as_deref(), Some(PACKET));
        let replaced = embed(file, b"<x/>");
        assert_eq!(extract(&replaced).as_deref(), Some(&b"<x/>"[..]));
    }

    #[test]
    fn a_jpeg_refuses_a_packet_longer_than_it_can_hold() {
        let mut jpeg = open(encoded(image::ImageFormat::Jpeg)).unwrap();
        let room = JPEG_SEGMENT - JPEG_XMP_PREFIX.len();
        assert!(!set_packet(&mut jpeg, &vec![b' '; room + 1]));
        assert_eq!(packet(&jpeg), None);
        assert!(set_packet(&mut jpeg, &vec![b' '; room]));
        assert_eq!(extract(&into_bytes(jpeg)).unwrap().len(), room);
    }

    #[test]
    fn damaged_or_doubled_notes_are_neither_replaced_nor_called_clean() {
        let refused = |file: Vec<u8>| {
            assert!(crate::metadata::remove_location(file.clone()).is_err());
            assert!(!crate::metadata::supports_xmp(file.clone()));
            assert!(
                crate::metadata::set_description_and_keywords(file, None, &["x".into()]).is_err()
            );
        };
        let Some(DynImage::Png(mut png)) = open(encoded(image::ImageFormat::Png)) else {
            panic!("not a PNG")
        };
        let contents = [PNG_XMP_NAME, &[1, 0, 0, 0], b"bad compressed data"].concat();
        png.chunks_mut()
            .insert(1, PngChunk::new(*b"iTXt", contents.into()));
        refused(png.encoder().bytes().to_vec());

        let noted = embed(encoded(image::ImageFormat::Jpeg), PACKET);
        let Some(DynImage::Jpeg(mut jpeg)) = open(noted) else {
            panic!("not a JPEG")
        };
        let twice = jpeg.segments().iter().find(|s| is_jpeg_xmp(s)).cloned();
        jpeg.segments_mut().insert(1, twice.unwrap());
        refused(jpeg.encoder().bytes().to_vec());

        refused(embed(encoded(image::ImageFormat::WebP), b"<x:xmpmeta"));
    }

    #[test]
    fn a_location_in_notes_that_go_on_is_not_called_gone() {
        let with_more = |parts: [&str; 2]| {
            let Some(DynImage::Jpeg(mut jpeg)) = open(encoded(image::ImageFormat::Jpeg)) else {
                panic!("not a JPEG")
            };
            // The second part comes first in the file.
            for (part, at) in [(parts[0], 0), (parts[1], parts[0].len() as u32)] {
                let whole = (parts.concat().len() as u32).to_be_bytes();
                let place = [&[b'0'; 32][..], &whole, &at.to_be_bytes()].concat();
                let contents = [JPEG_MORE_XMP, &place, part.as_bytes()].concat();
                let part = JpegSegment::new_with_contents(markers::APP1, contents.into());
                jpeg.segments_mut().insert(1, part);
            }
            jpeg.encoder().bytes().to_vec()
        };
        let depth = with_more(["<Data>AGPSb", "GPS=</Data>"]);
        assert_eq!(crate::metadata::read(&depth).location, None);
        assert_eq!(
            crate::metadata::remove_location(depth.clone()).unwrap(),
            depth
        );
        let place = with_more([
            "<m xmlns:exif='http://ns.adobe.com/exif/1.0/'><exif:GPSLongitude>13,24.0E</exif:GPSLongitude><exif:GP",
            "SLatitude>52,30.0S</exif:GPSLatitude></m>",
        ]);
        assert_eq!(crate::metadata::read(&place).location, Some((-52.5, 13.4)));
        assert!(crate::metadata::remove_location(place).is_err());
        // Named without the usual `exif:`, and cut off.
        for (start, end) in [
            (
                "<GPSLatitude xmlns='http://ns.adobe.com/exif/1.0/'>",
                "52,30.0N</GPSLatitude>",
            ),
            ("<Data>", "52,30.0N"),
        ] {
            assert!(crate::metadata::remove_location(with_more([start, end])).is_err());
        }
    }
}
