//! Going through the photo details a file keeps, to clear some of them where
//! they stand. Nothing else in the file changes or moves.

use crate::exif_edit::{self, ExifError};
use crate::xmp;

type Answer = Result<(), ExifError>;

const PACKET: u16 = 700;
const CAPTIONS: u16 = 33723;
const RESOURCES: u16 = 34377;

#[derive(Default)]
pub(crate) struct Sweep {
    /// Something was cleared.
    pub changed: bool,
    /// What was cleared said something, and was not only an empty field.
    pub said: bool,
}

/// Whether an XMP property is one of those to clear.
fn ours(namespace: Option<&str>, name: &str) -> bool {
    const CORE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
    const MORE: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
    match namespace {
        Some("http://ns.adobe.com/photoshop/1.0/") => matches!(name, "City" | "State" | "Country"),
        Some(CORE) => matches!(name, "Location" | "CountryCode"),
        Some(MORE) => {
            name.starts_with("Location")
                || name.starts_with("Country")
                || matches!(
                    name,
                    "City" | "ProvinceState" | "Sublocation" | "WorldRegion"
                )
        }
        Some("http://ns.adobe.com/xmp/1.0/DynamicMedia/") => name == "shotLocation",
        Some("http://www.w3.org/2003/01/geo/wgs84_pos#") => true,
        _ => starts_gps(name),
    }
}

fn starts_gps(name: &str) -> bool {
    let start = name.as_bytes().get(..3);
    start.is_some_and(|start| start.eq_ignore_ascii_case(b"gps"))
}

/// A camera without a fix still writes some of these, which say nothing.
fn says(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let numbers = ["latitude", "longi", "areainformation"]
        .iter()
        .any(|part| name.contains(part));
    (numbers || !starts_gps(&name)) && !value.trim().is_empty()
}

fn packet_says(document: &roxmltree::Document) -> bool {
    document.descendants().any(|node| {
        let name = node.tag_name();
        let inside = ours(name.namespace(), name.name())
            && node
                .descendants()
                .any(|part| part.is_text() && says(name.name(), part.text().unwrap_or_default()));
        inside
            || node
                .attributes()
                .any(|a| ours(a.namespace(), a.name()) && says(a.name(), a.value()))
    })
}

impl Sweep {
    /// An XMP packet, which keeps its length.
    pub fn packet(&mut self, packet: &mut [u8]) -> Answer {
        let text = std::str::from_utf8(packet).map_err(|_| ExifError)?;
        let text = text.trim_end_matches('\0');
        let cleaned = crate::metadata::remove_properties(text, ours).ok_or(ExifError)?;
        if cleaned != text {
            self.said |= crate::guard::notes(text).is_ok_and(|document| packet_says(&document));
            self.changed = true;
            packet.fill(b' ');
            packet[..cleaned.len()].copy_from_slice(cleaned.as_bytes());
        }
        Ok(())
    }

    /// An EXIF block with or without its mark. An empty one is none.
    pub fn exif(&mut self, block: &mut [u8]) -> Answer {
        let mark = if block.starts_with(b"Exif\0\0") { 6 } else { 0 };
        if block[mark..].iter().all(|byte| *byte == 0) {
            return Ok(());
        }
        self.tiff(&mut block[mark..])
    }

    /// A TIFF file, or the same structure in an EXIF block.
    pub fn tiff(&mut self, tiff: &mut [u8]) -> Answer {
        self.said |= !exif_edit::clear_of_places(tiff);
        self.changed |= exif_edit::remove_gps(tiff)?;
        for at in exif_edit::values(tiff, PACKET) {
            self.packet(&mut tiff[at])?;
        }
        for at in exif_edit::values(tiff, CAPTIONS) {
            self.captions(&mut tiff[at])?;
        }
        for at in exif_edit::values(tiff, RESOURCES) {
            self.resources(&mut tiff[at])?;
        }
        Ok(())
    }

    /// IPTC captions: 1C, record, number, length, text. Later ones move up,
    /// and zeros fill the end.
    fn captions(&mut self, data: &mut [u8]) -> Answer {
        let (mut from, mut to) = (0, 0);
        while let Some(&[0x1c, record, number, high, low]) = data.get(from..from + 5) {
            let mut length = usize::from(u16::from_be_bytes([high, low]));
            let mut start = from + 5;
            if length >= 0x8000 {
                let long = data.get(start..start + (length & 0x7fff));
                let long = long.filter(|long| long.len() <= 4).ok_or(ExifError)?;
                start += long.len();
                length = long
                    .iter()
                    .fold(0, |sum, byte| sum << 8 | usize::from(*byte));
            }
            let end = start + length;
            if end > data.len() {
                return Err(ExifError);
            }
            if record == 2 && matches!(number, 26 | 27 | 90 | 92 | 95 | 100 | 101) {
                self.changed = true;
                self.said |= length > 0;
            } else {
                data.copy_within(from..end, to);
                to += end - from;
            }
            from = end;
        }
        // Some programs write each four bytes the other way around.
        if data[from..].contains(&0x1c) {
            return Err(ExifError);
        }
        if to < from {
            data[to..].fill(0);
        }
        Ok(())
    }

    /// Photoshop's resources: a mark, number, name, length and contents each.
    fn resources(&mut self, data: &mut [u8]) -> Answer {
        let mut at = 0;
        while let Some((number, contents)) = next_resource(data, &mut at)? {
            let contents = &mut data[contents];
            match number {
                0x0404 => self.captions(contents)?,
                0x0422 | 0x0423 => self.exif(contents)?,
                0x0424 => self.packet(contents)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Every JPEG in `file`, and with `within` those inside its segments.
    pub fn jpegs(&mut self, file: &mut [u8], within: bool) -> Answer {
        let mut from = 0;
        while let Some(at) = file[from..].windows(3).position(|w| w == b"\xff\xd8\xff") {
            from += at + 2;
            let (mut resources, mut further) = (Vec::new(), Vec::new());
            while let Some((marker, segment)) = next_segment(file, &mut from) {
                let contents = &mut file[segment.clone()];
                if within {
                    self.jpegs(contents, false)?;
                }
                if marker == 0xe1 && contents.starts_with(b"Exif\0\0") {
                    self.exif(contents)?;
                } else if marker == 0xe1 && contents.starts_with(xmp::JPEG_XMP_PREFIX) {
                    self.packet(&mut contents[xmp::JPEG_XMP_PREFIX.len()..])?;
                } else if marker == 0xe1 && contents.starts_with(xmp::JPEG_MORE_XMP) {
                    further.push(segment.start + xmp::JPEG_MORE_XMP.len()..segment.end);
                } else if marker == 0xed
                    && let Some(mark) = resources_mark(contents)
                {
                    resources.push(segment.start + mark..segment.end);
                }
            }
            let parts = further.into_iter().map(|part| &file[part]).collect();
            let mut packet = xmp::joined(parts).map_err(|()| ExifError)?;
            let mut rest = Self::default();
            // The packet that goes on is named by its contents: left as it is.
            if !packet.is_empty() && (rest.packet(&mut packet).is_err() || rest.changed) {
                return Err(ExifError);
            }
            // Resources too long for one segment go on in the next.
            let mut joined: Vec<u8> = Vec::new();
            for part in &resources {
                joined.extend_from_slice(&file[part.clone()]);
            }
            self.resources(&mut joined)?;
            for part in resources {
                let rest = joined.split_off(part.len());
                file[part].copy_from_slice(&joined);
                joined = rest;
            }
        }
        Ok(())
    }

    /// One of a PNG's texts. `None` when all of it goes.
    pub fn png_text(
        &mut self,
        kind: [u8; 4],
        contents: &[u8],
    ) -> Result<Option<Vec<u8>>, ExifError> {
        const WORDS: [&str; 7] = [
            "location",
            "sublocation",
            "city",
            "state",
            "province",
            "country",
            "countrycode",
        ];
        let end = contents.iter().position(|byte| *byte == 0);
        let keyword = String::from_utf8_lossy(&contents[..end.unwrap_or(contents.len())]);
        let name = keyword.rsplit(':').next().unwrap_or_default();
        if starts_gps(name) || WORDS.contains(&name.to_ascii_lowercase().as_str()) {
            (self.changed, self.said) = (true, true);
            return Ok(None);
        }
        if !keyword.starts_with("Raw profile type ") {
            return Ok(Some(contents.to_vec()));
        }
        let mut text = xmp::png_text(kind, contents).ok_or(ExifError)?;
        let (places, mut block) = raw_profile(&text).ok_or(ExifError)?;
        let before = block.clone();
        self.block(&mut block)?;
        if block == before {
            return Ok(Some(contents.to_vec()));
        }
        for (place, byte) in places.as_chunks::<2>().0.iter().zip(block) {
            for (at, digit) in place.iter().zip([byte >> 4, byte & 15]) {
                text[*at] = b"0123456789abcdef"[usize::from(digit)];
            }
        }
        Ok(Some(xmp::png_text_contents(kind, &keyword, &text)))
    }

    /// Details without a name, told apart by their start.
    fn block(&mut self, data: &mut [u8]) -> Answer {
        if data.starts_with(b"Exif\0\0") || crate::tiff_meta::is_tiff(data) {
            self.exif(data)
        } else if data.starts_with(xmp::JPEG_XMP_PREFIX) {
            self.packet(&mut data[xmp::JPEG_XMP_PREFIX.len()..])
        } else if let Some(mark) = resources_mark(data) {
            self.resources(&mut data[mark..])
        } else if data.starts_with(b"\x1c") {
            self.captions(data)
        } else if data.trim_ascii_start().starts_with(b"<") {
            self.packet(data)
        } else {
            Ok(())
        }
    }
}

type Resource = (u16, std::ops::Range<usize>);

/// The number and contents of the resource at `at`, which moves past it.
fn next_resource(data: &[u8], at: &mut usize) -> Result<Option<Resource>, ExifError> {
    let Some(head) = data.get(*at..*at + 7) else {
        return Ok(None);
    };
    if !head[..4].iter().all(u8::is_ascii_alphanumeric) {
        let more = data[*at..].windows(4).any(|mark| mark == b"8BIM");
        return (!more).then_some(None).ok_or(ExifError);
    }
    let name = 7 + usize::from(head[6]);
    let start = *at + name + name % 2 + 4;
    let length = data.get(start - 4..start).ok_or(ExifError)?;
    let length = length
        .iter()
        .fold(0, |sum, byte| sum << 8 | usize::from(*byte));
    if start + length > data.len() {
        return Err(ExifError);
    }
    *at = start + length + length % 2;
    let number = u16::from_be_bytes([head[4], head[5]]);
    Ok(Some((number, start..start + length)))
}

/// What Photoshop's resources say of the photo, for a picture made from it:
/// captions, print size and copyright. Not its small previews, nor paths and
/// guides, which show or fit the photo as it was.
pub(crate) fn resources_for_edited(data: &[u8]) -> Result<Vec<u8>, ExifError> {
    let (mut kept, mut at) = (Vec::new(), 0);
    while at < data.len() {
        let from = at;
        let Some((number, contents)) = next_resource(data, &mut at)? else {
            break;
        };
        // Captions can hold a preview too: record 8, and fields 200 to 202.
        let preview = number == 0x0404
            && data[contents]
                .windows(3)
                .any(|field| matches!(field, [0x1c, 8, _] | [0x1c, 2, 200..=202]));
        if matches!(number, 0x03ed | 0x0404 | 0x040a | 0x040b | 0x0425) && !preview {
            kept.extend_from_slice(&data[from..at.min(data.len())]);
            kept.resize(kept.len().next_multiple_of(2), 0);
        }
    }
    Ok(kept)
}

/// The contents of all segments with Photoshop's resources, as one.
pub(crate) fn jpeg_resources(jpeg: &img_parts::jpeg::Jpeg) -> Vec<u8> {
    let parts = jpeg.segments().iter().filter(|s| s.marker() == 0xed);
    let parts = parts.filter_map(|s| s.contents().get(resources_mark(s.contents())?..));
    parts.collect::<Vec<_>>().concat()
}

pub(crate) fn resources_mark(data: &[u8]) -> Option<usize> {
    let marks: [&[u8]; 2] = [b"Photoshop 3.0\0", b"Adobe_Photoshop2.5:"];
    let mark = marks.iter().find(|mark| data.starts_with(mark));
    mark.map(|mark| mark.len())
        .or_else(|| data.starts_with(b"8BIM").then_some(0))
}

/// ImageMagick's way to keep details in a PNG: a name, a length, and the
/// bytes in hexadecimal. Gives the places of the digits, and the bytes.
pub(crate) fn raw_profile(text: &[u8]) -> Option<(Vec<usize>, Vec<u8>)> {
    let mut lines = text.trim_ascii_start().splitn(3, |byte| *byte == b'\n');
    let digits = lines.nth(2)?;
    let first = text.len() - digits.len();
    let value = |byte: &u8| (*byte as char).to_digit(16).map(|digit| digit as u8);
    let (places, digits): (Vec<usize>, Vec<u8>) = (first..)
        .zip(digits)
        .filter_map(|(at, byte)| Some((at, value(byte)?)))
        .unzip();
    let bytes = digits.as_chunks::<2>().0.iter();
    Some((places, bytes.map(|[high, low]| high << 4 | low).collect()))
}

/// The next segment before a JPEG's picture data, and where it ends.
fn next_segment(file: &[u8], from: &mut usize) -> Option<(u8, std::ops::Range<usize>)> {
    loop {
        *from += file.get(*from..)?.iter().position(|byte| *byte == 0xff)?;
        *from += file[*from..].iter().position(|byte| *byte != 0xff)?;
        let marker = file[*from];
        match marker {
            0xd8 => {
                *from -= 1;
                return None;
            }
            0xd9 | 0xda => return None,
            0 | 1 | 0xd0..=0xd7 => continue,
            _ => {}
        }
        let start = *from + 1;
        let length = file.get(start..start + 2)?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        let end = start + length;
        if length < 2 || end > file.len() {
            return None;
        }
        *from = end;
        return Some((marker, start + 2..end));
    }
}
