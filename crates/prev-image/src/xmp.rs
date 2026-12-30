//! XMP packets, and the notes of JPEG, PNG and WebP files put where other
//! programs look for them.

use std::io::{Read, Write};

use bytes::Bytes;
use img_parts::DynImage;
use img_parts::jpeg::{Jpeg, JpegSegment, markers};
use img_parts::png::PngChunk;
use img_parts::riff::{RiffChunk, RiffContent};
use img_parts::webp::{CHUNK_EXIF, CHUNK_ICCP, CHUNK_VP8L, CHUNK_VP8X, CHUNK_XMP, WebP};

pub(crate) const JPEG_XMP_PREFIX: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
pub(crate) const JPEG_MORE_XMP: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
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

pub(crate) fn is_png_xmp(chunk: &PngChunk) -> bool {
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
    unpacked(text)
}

fn unpacked(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(text)
        .take(MOST_XMP + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= MOST_XMP).then_some(out)
}

/// The text of any of a PNG's three kinds of text.
pub(crate) fn png_text(kind: [u8; 4], contents: &[u8]) -> Option<Vec<u8>> {
    let rest = &contents[contents.iter().position(|byte| *byte == 0)? + 1..];
    match &kind {
        b"tEXt" => Some(rest.to_vec()),
        b"zTXt" => unpacked(rest.strip_prefix(b"\0")?),
        _ => png_itxt_text(contents),
    }
}

/// The contents of a text of this kind. ASCII only.
pub(crate) fn png_text_contents(kind: [u8; 4], keyword: &str, text: &[u8]) -> Vec<u8> {
    let name = keyword.as_bytes();
    match &kind {
        b"tEXt" => [name, b"\0", text].concat(),
        b"zTXt" => {
            let start = [name, b"\0\0"].concat();
            let mut out = flate2::write::ZlibEncoder::new(start, flate2::Compression::default());
            // Writing to memory cannot fail.
            let _ = out.write_all(text);
            out.finish().unwrap_or_default()
        }
        _ => [name, &[0; 5], text].concat(),
    }
}

/// A JPEG, PNG or WebP file taken apart, to read or change its notes.
pub(crate) fn open(file: impl Into<Bytes>) -> Option<DynImage> {
    let file = file.into();
    if crate::riff::has_lists(&file) {
        return None;
    }
    DynImage::from_bytes(file).ok().flatten()
}

/// The XMP packet of a JPEG, PNG, WebP or TIFF file, if it has one.
pub fn extract(file: &[u8]) -> Option<Vec<u8>> {
    if crate::tiff_meta::is_tiff(file) {
        return crate::tiff_meta::xmp(file);
    }
    packet(&open(Bytes::copy_from_slice(file))?)
}

/// Whether the file is a HEIC or AVIF photo. Canon's CR3 is built the same way.
pub(crate) fn is_heif(file: &[u8]) -> bool {
    file.get(4..8) == Some(b"ftyp") && file.get(8..12) != Some(b"crx ")
}

/// Where the XMP packets of a HEIC or AVIF photo are, whatever prefix a
/// program gave their first element.
pub(crate) fn heif_packets(file: &[u8]) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while is_heif(file)
        && let Some(at) = file[from..].iter().position(|byte| *byte == b'<')
    {
        let start = from + at;
        from = start + 1;
        if let Some(end) = packet_end(&file[start..]) {
            from = start + end;
            found.push(start..from);
        }
    }
    found
}

/// Where the packet that opens `text` ends, if one does.
fn packet_end(text: &[u8]) -> Option<usize> {
    const LONGEST_NAME: usize = 64;
    let name = text.get(1..)?;
    let ends = |byte: &u8| byte.is_ascii_whitespace() || *byte == b'>';
    let name = &name[..name.iter().take(LONGEST_NAME).position(ends)?];
    let local = name.rsplit(|byte| *byte == b':').next()?;
    if !matches!(local, b"xmpmeta" | b"RDF") {
        return None;
    }
    let close = [b"</", name, b">"].concat();
    let at = text.windows(close.len()).position(|part| part == close)?;
    Some(at + close.len())
}

pub(crate) fn packet(image: &DynImage) -> Option<Vec<u8>> {
    checked_packet(image).ok().flatten()
}

/// Absent notes may be created. Damaged, duplicate or oversized notes
/// must not silently be replaced, or reported as free of GPS data.
pub(crate) fn checked_packet(image: &DynImage) -> Result<Option<Vec<u8>>, ()> {
    match image {
        DynImage::Jpeg(jpeg) => {
            let mut notes = jpeg.segments().iter().filter(|s| is_jpeg_xmp(s));
            let first = notes
                .next()
                .map(|s| s.contents()[JPEG_XMP_PREFIX.len()..].to_vec());
            if notes.next().is_some() {
                return Err(());
            }
            Ok(first)
        }
        DynImage::Png(png) => {
            let mut notes = png.chunks().iter().filter(|c| is_png_xmp(c));
            let first = notes
                .next()
                .map(|c| png_itxt_text(c.contents()).ok_or(()))
                .transpose()?;
            if notes.next().is_some() {
                return Err(());
            }
            Ok(first)
        }
        DynImage::WebP(webp) => {
            let mut notes = webp.chunks().iter().filter(|c| c.id() == CHUNK_XMP);
            let first = notes
                .next()
                .map(|c| c.content().data().map(|d| d.to_vec()).ok_or(()))
                .transpose()?;
            if notes.next().is_some() {
                return Err(());
            }
            Ok(first)
        }
    }
}

/// The packet a JPEG carries on in more segments. `Err` unless it is whole.
pub(crate) fn further_on(image: &DynImage) -> Result<Vec<u8>, ()> {
    let DynImage::Jpeg(jpeg) = image else {
        return Ok(Vec::new());
    };
    let mut parts = Vec::new();
    for segment in jpeg
        .segments()
        .iter()
        .filter(|s| s.marker() == markers::APP1)
    {
        parts.extend(segment.contents().strip_prefix(JPEG_MORE_XMP));
    }
    joined(parts)
}

/// The packet these parts make, each with the number and the places of all.
pub(crate) fn joined(mut parts: Vec<&[u8]>) -> Result<Vec<u8>, ()> {
    if parts.len() > 4096 || parts.iter().any(|part| part.len() <= 40) {
        return Err(());
    }
    let Some(&first) = parts.first() else {
        return Ok(Vec::new());
    };
    let size = u32::from_be_bytes(first[32..36].try_into().unwrap()) as usize;
    if size > MOST_XMP as usize {
        return Err(());
    }
    parts.sort_unstable_by_key(|part| &part[36..40]);
    let mut packet = Vec::new();
    for part in parts {
        let at = u32::from_be_bytes(part[36..40].try_into().unwrap()) as usize;
        if part[..36] != first[..36] || at != packet.len() || part.len() - 40 > size - at {
            return Err(());
        }
        packet.extend_from_slice(&part[40..]);
    }
    (packet.len() == size).then_some(packet).ok_or(())
}

/// Takes the rest of a JPEG's packet along as it is, when the packet names it
/// by its number. The number belongs to the rest, whatever the packet says.
/// Some phones keep the whole untouched picture there, or its depth. Those
/// would show what was cut away, and no longer fit an edited photo.
pub(crate) fn carry_further(from: &DynImage, to: &mut DynImage, packet: &[u8]) {
    const LONGEST_WORD: usize = 1024;
    let (DynImage::Jpeg(from_jpeg), DynImage::Jpeg(to)) = (from, to) else {
        return;
    };
    let further = further_on(from).unwrap_or_default();
    let picture = std::str::from_utf8(&further).map_or(true, |text| {
        let word = |c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '/' | '=');
        ["Thumbnails", "/9j/", "iVBOR", "UklGR"]
            .iter()
            .any(|start| text.contains(start))
            || text.split(word).any(|word| word.len() > LONGEST_WORD)
    });
    if further.is_empty() || picture {
        return;
    }
    let more =
        |s: &&JpegSegment| s.marker() == markers::APP1 && s.contents().starts_with(JPEG_MORE_XMP);
    let parts: Vec<_> = from_jpeg.segments().iter().filter(more).cloned().collect();
    let number = parts[0].contents()[JPEG_MORE_XMP.len()..][..32].to_vec();
    if packet.windows(32).any(|part| part == number) {
        to.segments_mut().splice(0..0, parts);
    }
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
/// it was, with what has been cropped away or covered.
pub(crate) fn for_edited(mut packet: Vec<u8>) -> Vec<u8> {
    const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
    reset_orientation(&mut packet);
    match std::str::from_utf8(&packet) {
        Ok(text) if text.contains("Thumbnails") => {
            crate::metadata::remove_properties(text, |namespace, name| {
                namespace == Some(XMP_NS) && name == "Thumbnails"
            })
            .unwrap_or_default()
            .into()
        }
        Ok(_) => packet,
        Err(_) => Vec::new(),
    }
}

/// Edit only TIFF properties. Some cameras omit namespace declarations.
fn reset_orientation(packet: &mut [u8]) {
    const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
    const ROOT: &str = r#"<root xmlns:tiff="http://ns.adobe.com/tiff/1.0/" xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">"#;
    let Ok(text) = std::str::from_utf8(packet) else {
        return;
    };
    if !text.contains("Orientation") {
        return;
    }
    let text = text.trim_end_matches('\0');
    let wrapped;
    let (doc, offset) = match crate::guard::notes(text) {
        Ok(doc) => (doc, 0),
        Err(_) => {
            wrapped = format!("{ROOT}{text}</root>");
            let Ok(doc) = crate::guard::notes(&wrapped) else {
                return;
            };
            (doc, ROOT.len())
        }
    };
    let mut digits = Vec::new();
    let mut upright = |range: std::ops::Range<usize>| {
        let raw = &text[range.start - offset..range.end - offset];
        if matches!(raw.trim().as_bytes(), [b'1'..=b'8']) {
            digits.push(range.start - offset + raw.len() - raw.trim_start().len());
        }
    };
    for node in doc.descendants().filter(|n| n.is_element()) {
        if let Some(attr) = node.attribute_node((TIFF, "Orientation")) {
            upright(attr.range_value());
        }
        if node.has_tag_name((TIFF, "Orientation"))
            && let Some(value) = node.first_child().filter(|n| n.is_text())
        {
            upright(value.range());
        }
    }
    for index in digits {
        packet[index] = b'1';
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
    fn a_canon_raw_photo_is_not_taken_for_heic() {
        let file = b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom".to_vec();
        assert!(!is_heif(&file));
        assert_eq!(
            crate::metadata::remove_location(file),
            Err(crate::metadata::MetadataError::LocationUnsupported)
        );
    }

    #[test]
    fn damaged_png_notes_cannot_be_overwritten() {
        let Some(DynImage::Png(mut png)) = open(encoded(image::ImageFormat::Png)) else {
            panic!("not a PNG")
        };
        let contents = [PNG_XMP_NAME, &[1, 0, 0, 0], b"bad compressed data"].concat();
        png.chunks_mut()
            .insert(1, PngChunk::new(*b"iTXt", contents.into()));
        let file = png.encoder().bytes().to_vec();
        assert!(crate::metadata::remove_location(file.clone()).is_err());
        assert!(crate::metadata::set_description_and_keywords(file, None, &["x".into()]).is_err());
    }

    #[test]
    fn a_location_in_notes_that_go_on_is_not_called_gone() {
        let with_more = |parts: [&str; 2]| {
            let Some(DynImage::Jpeg(mut jpeg)) = open(encoded(image::ImageFormat::Jpeg)) else {
                panic!("not a JPEG")
            };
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

#[test]
fn only_orientation_properties_are_reset() {
    let xml = r#"<r xmlns:t="http://ns.adobe.com/tiff/1.0/" t:Orientation = '6'><t:Orientation> 8 </t:Orientation><d>tiff:Orientation="7"</d></r>"#;
    let result = String::from_utf8(for_edited(xml.as_bytes().to_vec())).unwrap();
    assert_eq!(result, xml.replace("'6'", "'1'").replace(" 8 ", " 1 "));
}
