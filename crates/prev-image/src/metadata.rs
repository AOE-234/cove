//! Reading metadata for the inspector, and the edits it offers: remove
//! location, and set keywords and a description (stored in XMP).

use bytes::Bytes;
use img_parts::DynImage;

const DC: &str = "http://purl.org/dc/elements/1.1/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    /// The camera's fields, in display order.
    pub fields: Vec<MetaField>,
    /// Latitude and longitude in degrees.
    pub location: Option<(f64, f64)>,
    /// Why no location does not mean that the photo names none.
    pub unsure: Option<Unsure>,
    pub keywords: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsure {
    /// macOS finds a place that cannot be shown here.
    Place,
    /// Some notes, or the file, could not be read.
    Unread,
}

/// A field of the camera's data shown in the inspector. The inspector
/// names sections, labels and worded values in the user's language.
#[derive(Debug, Clone, PartialEq)]
pub struct MetaField {
    pub section: Section,
    pub label: Label,
    pub value: Value,
}

/// The inspector's groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Camera,
    Exposure,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Make,
    Model,
    Lens,
    ExposureTime,
    FNumber,
    Iso,
    FocalLength,
    ExposureBias,
    Flash,
    DateTaken,
    Orientation,
    ColorSpace,
    Software,
    Artist,
    Copyright,
}

/// A field's value: text to show as it is, or one the inspector words.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Shown as stored: names, software, dates, numbers.
    Text(String),
    /// An exposure time in seconds, such as "1/200".
    Seconds(String),
    /// A length in millimetres, such as "50".
    Millimeters(String),
    /// An exposure compensation in EV, such as "-0.7".
    Ev(String),
    /// EXIF orientation, 1 to 8.
    Orientation(u32),
    Flash {
        fired: bool,
        mode: FlashMode,
        red_eye: bool,
    },
    ColorSpace(ColorSpace),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashMode {
    Unknown,
    /// Fired whatever the light.
    On,
    /// Suppressed.
    Off,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    Srgb,
    AdobeRgb,
    Uncalibrated,
    Other(u32),
}

/// EXIF fields shown in the inspector.
const SHOWN: &[(Section, Label, exif::Tag)] = &[
    (Section::Camera, Label::Make, exif::Tag::Make),
    (Section::Camera, Label::Model, exif::Tag::Model),
    (Section::Camera, Label::Lens, exif::Tag::LensModel),
    (
        Section::Exposure,
        Label::ExposureTime,
        exif::Tag::ExposureTime,
    ),
    (Section::Exposure, Label::FNumber, exif::Tag::FNumber),
    (
        Section::Exposure,
        Label::Iso,
        exif::Tag::PhotographicSensitivity,
    ),
    (
        Section::Exposure,
        Label::FocalLength,
        exif::Tag::FocalLength,
    ),
    (
        Section::Exposure,
        Label::ExposureBias,
        exif::Tag::ExposureBiasValue,
    ),
    (Section::Exposure, Label::Flash, exif::Tag::Flash),
    (
        Section::Image,
        Label::DateTaken,
        exif::Tag::DateTimeOriginal,
    ),
    (Section::Image, Label::Orientation, exif::Tag::Orientation),
    (Section::Image, Label::ColorSpace, exif::Tag::ColorSpace),
    (Section::Image, Label::Software, exif::Tag::Software),
    (Section::Image, Label::Artist, exif::Tag::Artist),
    (Section::Image, Label::Copyright, exif::Tag::Copyright),
];

fn text_of(field: &exif::Field) -> Option<String> {
    let text = field.display_value().to_string();
    let text = text.trim_matches('"').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The value of `field`, which is shown as `label`.
fn value_of(label: Label, field: &exif::Field, exif: &exif::Exif) -> Option<Value> {
    let bare = || text_of(field);
    let number = || field.value.get_uint(0);
    Some(match label {
        Label::ExposureTime => Value::Seconds(bare()?),
        Label::FocalLength => Value::Millimeters(bare()?),
        Label::ExposureBias => Value::Ev(bare()?),
        // "f/2.8" reads the same everywhere.
        Label::FNumber => Value::Text(field.display_value().with_unit(exif).to_string()),
        Label::Orientation => Value::Orientation(number()?),
        Label::Flash => {
            let bits = number()?;
            Value::Flash {
                fired: bits & 1 != 0,
                mode: match (bits >> 3) & 3 {
                    1 => FlashMode::On,
                    2 => FlashMode::Off,
                    3 => FlashMode::Auto,
                    _ => FlashMode::Unknown,
                },
                red_eye: bits & 0x40 != 0,
            }
        }
        Label::ColorSpace => Value::ColorSpace(match number()? {
            1 => ColorSpace::Srgb,
            2 => ColorSpace::AdobeRgb,
            0xffff => ColorSpace::Uncalibrated,
            other => ColorSpace::Other(other),
        }),
        _ => Value::Text(bare()?),
    })
}

pub fn read(file: &[u8]) -> Details {
    let mut details = Details::default();
    let image = crate::notes::open(file);
    let exif = match &image {
        Some(image) => crate::notes::exif(image)
            .map(|block| crate::exif_read::block(block.into()).ok_or(()))
            .transpose(),
        None => crate::exif_read::photo(file),
    };
    if let Ok(Some(exif)) = &exif {
        for &(section, label, tag) in SHOWN {
            if let Some(field) = exif.get_field(tag, exif::In::PRIMARY)
                && let Some(value) = value_of(label, field, exif)
            {
                details.fields.push(MetaField {
                    section,
                    label,
                    value,
                });
            }
        }
        details.location = gps_location(exif);
        details.description = exif
            .get_field(exif::Tag::ImageDescription, exif::In::PRIMARY)
            .and_then(text_of);
    }
    let packet = match &image {
        Some(image) => crate::xmp::packet(image),
        None => crate::xmp::extract(file),
    };
    if let Some(packet) = packet
        && let Ok(text) = packet_text(&packet)
        && let Ok(document) = crate::guard::notes(text)
    {
        details.keywords = xmp_list(&document, "subject");
        if let Some(description) = xmp_list(&document, "description").into_iter().next() {
            details.description = Some(description);
        }
        if details.location.is_none() {
            details.location = xmp_location(&document);
        }
    }
    if details.location.is_none()
        && let Some(image) = &image
        && let Ok(further) = crate::xmp::further_on(image)
        && let Ok(text) = packet_text(&further)
        && let Ok(document) = crate::guard::notes(text)
    {
        details.location = xmp_location(&document);
    }
    if details.location.is_none() {
        let known = image.is_some() || crate::tiff_meta::is_tiff(file) || crate::xmp::is_heif(file);
        let unread = exif.is_err();
        let mut block = exif.ok().flatten().map(|exif| exif.buf().to_vec());
        let clear = block
            .as_deref_mut()
            .is_none_or(crate::exif_edit::clear_of_places);
        let mut block = block.unwrap_or_default();
        let nested = crate::exif_edit::values(&mut block, 700);
        let nested = nested.into_iter().filter_map(|at| block.get(at));
        let plain = crate::xmp::heif_packets(file);
        let plain = plain.into_iter().filter_map(|at| file.get(at));
        let packets: Vec<&[u8]> = nested.chain(plain).collect();
        details.location = packets.iter().find_map(|packet| {
            let text = packet_text(packet).ok()?;
            xmp_location(&crate::guard::notes(text).ok()?)
        });
        if details.location.is_none() {
            let silent = !unread
                && clear
                && image.as_ref().is_none_or(silent_notes)
                && packets.into_iter().all(silent_packet);
            details.unsure = unsure(file, known, silent);
            if details.unsure != Some(Unsure::Place)
                && cleared(file.to_vec()).is_ok_and(|(_, said)| said)
            {
                details.unsure = Some(Unsure::Place);
            }
        }
    }
    details
}

/// What to say of a photo in which no place could be read.
fn unsure(file: &[u8], known: bool, silent: bool) -> Option<Unsure> {
    if known && silent {
        return None;
    }
    let file = std::sync::Arc::new(file.to_vec());
    if crate::apple::names_a_place(&file) == Some(true) {
        return Some(Unsure::Place);
    }
    // Other kinds, such as a drawing, have no notes Cove knows of.
    (known || file.is_empty() || crate::notes::in_pieces(&file)).then_some(Unsure::Unread)
}

/// Whether the packets of a JPEG, PNG or WebP can be read and name no place.
fn silent_notes(image: &DynImage) -> bool {
    let first = crate::xmp::checked_packet(image);
    first.is_ok_and(|packet| packet.is_none_or(|packet| silent_packet(&packet)))
        && crate::xmp::further_on(image).is_ok_and(|further| silent_packet(&further))
}

fn silent_packet(packet: &[u8]) -> bool {
    packet_text(packet).is_ok_and(|text| {
        let place = |namespace: Option<&str>, name: &str| {
            namespace == Some(EXIF_NS) && matches!(name, "GPSLatitude" | "GPSLongitude")
        };
        match remove_properties(text, place) {
            Some(rest) => rest == text,
            None => !text.contains("GPS"),
        }
    })
}

/// The first place any of the file's pictures names.
fn gps_location(exif: &exif::Exif) -> Option<(f64, f64)> {
    // The reader stops after eight.
    (0..8).find_map(|picture| picture_location(exif, exif::In(picture)))
}

fn picture_location(exif: &exif::Exif, picture: exif::In) -> Option<(f64, f64)> {
    let degrees = |tag, reference, negative: &str| {
        let value = match &exif.get_field(tag, picture)?.value {
            exif::Value::Rational(parts) if parts.len() == 3 => {
                // Some programs leave the minutes or seconds at 0/0.
                let part = |n: usize| Some(parts[n].to_f64()).filter(|part| part.is_finite());
                parts[0].to_f64() + part(1).unwrap_or(0.0) / 60.0 + part(2).unwrap_or(0.0) / 3600.0
            }
            _ => return None,
        };
        let sign = match exif.get_field(reference, picture) {
            Some(field) if field.display_value().to_string().contains(negative) => -1.0,
            _ => 1.0,
        };
        // A camera without a fix writes 0/0, which is no place.
        value.is_finite().then_some(value * sign)
    };
    Some((
        degrees(exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef, "S")?,
        degrees(exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef, "W")?,
    ))
}

/// Values of a Dublin Core property: `rdf:li` items, or plain text.
fn xmp_list(document: &roxmltree::Document, name: &str) -> Vec<String> {
    let Some(node) = document
        .descendants()
        .find(|node| node.has_tag_name((DC, name)))
    else {
        return Vec::new();
    };
    let items: Vec<String> = node
        .descendants()
        .filter(|node| node.has_tag_name((RDF, "li")))
        .filter_map(|node| node.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    if items.is_empty() {
        node.text()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .into_iter()
            .collect()
    } else {
        items
    }
}

/// XMP GPS values look like "52,30.0N" or "52,30,15N".
fn xmp_location(document: &roxmltree::Document) -> Option<(f64, f64)> {
    let value = |name| {
        let text = document.descendants().find_map(|node| {
            node.attribute((EXIF_NS, name))
                .map(str::to_owned)
                .or_else(|| {
                    node.has_tag_name((EXIF_NS, name))
                        .then(|| node.text().unwrap_or_default().to_owned())
                })
        })?;
        let text = text.trim();
        let (number, direction) = text.split_at_checked(text.len().checked_sub(1)?)?;
        let mut degrees = 0.0;
        for (part, share) in number.split(',').zip([1.0, 60.0, 3600.0]) {
            degrees += part.parse::<f64>().ok()? / share;
        }
        Some(if matches!(direction, "S" | "W") {
            -degrees
        } else {
            degrees
        })
    };
    Some((value("GPSLatitude")?, value("GPSLongitude")?))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataError {
    /// The EXIF data could not be edited to remove the location.
    RemoveLocation(crate::exif_edit::ExifError),
    /// Location info can only be removed from JPEG, PNG, HEIC, WebP and TIFF.
    LocationUnsupported,
    /// Keywords and descriptions can only be saved in JPEG, PNG and WebP.
    XmpUnsupported,
}

impl std::fmt::Display for MetadataError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RemoveLocation(error) => {
                write!(formatter, "could not remove the location: {error}")
            }
            Self::LocationUnsupported => formatter.write_str(
                "location info can be removed from JPEG, PNG, HEIC, WebP and TIFF files",
            ),
            Self::XmpUnsupported => formatter.write_str(
                "keywords and descriptions can only be saved in JPEG, PNG and WebP files",
            ),
        }
    }
}

impl std::error::Error for MetadataError {}

/// Whether keywords and descriptions can be written to this file.
pub fn supports_xmp(file: Vec<u8>) -> bool {
    crate::xmp::open(file).is_some_and(|image| packet_with(&image, "").is_some())
}

/// Clears the details in question wherever the file keeps them. Everything
/// else stays as it is.
pub fn remove_location(file: Vec<u8>) -> Result<Vec<u8>, MetadataError> {
    let (file, _) = cleared(file)?;
    let heif = crate::xmp::is_heif(&file);
    let file = std::sync::Arc::new(file);
    // macOS reads the notes on its own. A photo in which it still finds a
    // place must not be called clean.
    let found = crate::apple::names_a_place(&file);
    if found == Some(true) || (heif && found.is_none()) || left(&file) {
        return Err(MetadataError::RemoveLocation(crate::exif_edit::ExifError));
    }
    Ok(std::sync::Arc::unwrap_or_clone(file))
}

/// Whether some part of the file Cove does not write names them still.
fn left(file: &[u8]) -> bool {
    let film = |at: &[u8]| {
        at.starts_with(b"\xa9xyz\0") && matches!(at[8], b'+' | b'-') && at[9].is_ascii_digit()
    };
    file.windows(b"GPSLatitude".len())
        .any(|at| at == b"GPSLatitude" || film(at))
}

/// The file without them, and whether they said anything.
fn cleared(file: Vec<u8>) -> Result<(Vec<u8>, bool), MetadataError> {
    let failed = |_| MetadataError::RemoveLocation(crate::exif_edit::ExifError);
    let mut sweep = crate::details::Sweep::default();
    let bytes = Bytes::from(file);
    let Some(mut image) = crate::notes::whole(&bytes) else {
        let mut file = Vec::from(bytes);
        if crate::xmp::is_heif(&file) {
            clear_heif(&mut file, &mut sweep).map_err(failed)?;
        } else if crate::notes::in_pieces(&file) {
            return Err(failed(crate::exif_edit::ExifError));
        } else if crate::tiff_meta::is_tiff(&file) {
            // A TIFF file is itself the structure EXIF uses.
            sweep.tiff(&mut file).map_err(failed)?;
            sweep.jpegs(&mut file, true).map_err(failed)?;
        } else {
            return Err(MetadataError::LocationUnsupported);
        }
        return Ok((file, sweep.said));
    };
    crate::xmp::checked_packet(&image).map_err(|()| failed(crate::exif_edit::ExifError))?;
    match &mut image {
        DynImage::Jpeg(_) => {
            drop(image);
            let mut file = Vec::from(bytes);
            sweep.jpegs(&mut file, true).map_err(failed)?;
            return Ok((file, sweep.said));
        }
        DynImage::Png(png) => clear_png(png, &mut sweep).map_err(failed)?,
        DynImage::WebP(webp) => clear_webp(webp, &mut sweep).map_err(failed)?,
    }
    let file = if sweep.changed {
        image.encoder().bytes().into()
    } else {
        bytes.into()
    };
    Ok((file, sweep.said))
}

fn clear_png(
    png: &mut img_parts::png::Png,
    sweep: &mut crate::details::Sweep,
) -> Result<(), crate::exif_edit::ExifError> {
    let mut chunks = Vec::with_capacity(png.chunks().len());
    for chunk in png.chunks_mut().drain(..) {
        let old = chunk.contents();
        let new = match &chunk.kind() {
            b"eXIf" => {
                let mut block = old.to_vec();
                sweep.exif(&mut block)?;
                Some(block)
            }
            b"iTXt" if crate::xmp::is_png_xmp(&chunk) => {
                let text = crate::xmp::png_text(*b"iTXt", old);
                let text = text.ok_or(crate::exif_edit::ExifError)?;
                let mut packet = text.clone();
                sweep.packet(&mut packet)?;
                Some(if packet == text {
                    old.to_vec()
                } else {
                    crate::xmp::png_text_contents(*b"iTXt", "XML:com.adobe.xmp", &packet)
                })
            }
            b"tEXt" | b"zTXt" | b"iTXt" => sweep.png_text(chunk.kind(), old)?,
            _ => {
                chunks.push(chunk);
                continue;
            }
        };
        chunks.extend(new.map(|new| img_parts::png::PngChunk::new(chunk.kind(), new.into())));
    }
    *png.chunks_mut() = chunks;
    Ok(())
}

fn clear_webp(
    webp: &mut img_parts::webp::WebP,
    sweep: &mut crate::details::Sweep,
) -> Result<(), crate::exif_edit::ExifError> {
    use img_parts::webp::{CHUNK_EXIF, CHUNK_XMP};
    for chunk in webp.chunks_mut() {
        let id = chunk.id();
        if let img_parts::riff::RiffContent::Data(data) = chunk.content_mut()
            && (id == CHUNK_EXIF || id == CHUNK_XMP)
        {
            let mut notes = data.to_vec();
            if id == CHUNK_EXIF {
                sweep.exif(&mut notes)?;
            } else {
                sweep.packet(&mut notes)?;
            }
            *data = notes.into();
        }
    }
    Ok(())
}

/// An iPhone photo's notes are cleared where they stand. Its picture, depth
/// and other parts are found by their place in the file, so nothing moves
/// and nothing is encoded again.
fn clear_heif(
    file: &mut [u8],
    sweep: &mut crate::details::Sweep,
) -> Result<(), crate::exif_edit::ExifError> {
    // Notes that cannot be read may still name a place.
    let exif = crate::exif_read::photo(file).map_err(|()| crate::exif_edit::ExifError)?;
    if let Some(exif) = exif {
        let old = exif.buf();
        let mut cleaned = old.to_vec();
        sweep.tiff(&mut cleaned)?;
        if cleaned != old {
            let next = |file: &[u8], from: usize| {
                let mut parts = file[from..].windows(old.len());
                Some(from + parts.position(|part| part == old)?)
            };
            let mut found = Some(next(file, 0).ok_or(crate::exif_edit::ExifError)?);
            while let Some(at) = found {
                let end = at + old.len();
                file[at..end].copy_from_slice(&cleaned);
                found = next(file, end);
            }
        }
    }
    for at in crate::xmp::heif_packets(file) {
        sweep.packet(&mut file[at])?;
    }
    Ok(())
}

fn packet_text(packet: &[u8]) -> Result<&str, std::str::Utf8Error> {
    std::str::from_utf8(packet).map(|s| s.trim_end_matches('\0'))
}

/// Cuts the matching properties, elements and attributes, by their namespace
/// and name.
pub(crate) fn remove_properties(
    text: &str,
    matches: impl Fn(Option<&str>, &str) -> bool,
) -> Option<String> {
    let document = crate::guard::notes(text).ok()?;
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    for node in document.descendants() {
        let name = node.tag_name();
        if node.is_element() && matches(name.namespace(), name.name()) {
            cuts.push(node.range());
        }
        for attribute in node.attributes() {
            if matches(attribute.namespace(), attribute.name()) {
                cuts.push(attribute.range());
            }
        }
    }
    // Cut the outermost of nested properties, so none of its text survives.
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for cut in cuts {
        if cut.start >= from {
            out.push_str(&text[from..cut.start]);
            from = cut.end;
        }
    }
    out.push_str(&text[from..]);
    Some(out)
}

/// Applies non-overlapping replacements, last first so offsets stay valid.
fn splice(text: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut out = text.to_owned();
    let mut previous_start = usize::MAX;
    for (range, replacement) in edits {
        if range.end <= previous_start {
            out.replace_range(range.clone(), &replacement);
            previous_start = range.start;
        }
    }
    out
}

/// Without the control characters XML cannot hold, which pasted text can have.
fn escape(text: &str) -> String {
    let held = |c: &char| match c {
        '\t' | '\n' | '\r' => true,
        '\u{fffe}' | '\u{ffff}' => false,
        _ => *c >= ' ',
    };
    let text: String = text.chars().filter(held).collect();
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn dc_elements(description: Option<&str>, keywords: &[String]) -> String {
    let mut elements = String::new();
    if let Some(description) = description.filter(|text| !text.trim().is_empty()) {
        elements.push_str(&format!(
            "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:description>",
            escape(description.trim())
        ));
    }
    let keywords: Vec<&String> = keywords
        .iter()
        .filter(|keyword| !keyword.trim().is_empty())
        .collect();
    if !keywords.is_empty() {
        elements.push_str("<dc:subject><rdf:Bag>");
        for keyword in keywords {
            elements.push_str(&format!("<rdf:li>{}</rdf:li>", escape(keyword.trim())));
        }
        elements.push_str("</rdf:Bag></dc:subject>");
    }
    elements
}

/// Sets the description and keywords in the file's XMP, keeping any other
/// XMP properties. Supports JPEG, PNG and WebP.
pub fn set_description_and_keywords(
    file: Vec<u8>,
    description: Option<&str>,
    keywords: &[String],
) -> Result<Vec<u8>, MetadataError> {
    let mut image = crate::xmp::open(file).ok_or(MetadataError::XmpUnsupported)?;
    let packet = packet_with(&image, &dc_elements(description, keywords))
        .ok_or(MetadataError::XmpUnsupported)?;
    if !crate::xmp::set_packet(&mut image, packet.as_bytes()) {
        return Err(MetadataError::XmpUnsupported);
    }
    // A deleted caption would come back from the camera's own field.
    if description.is_none_or(|text| text.trim().is_empty())
        && let Some(exif) = crate::notes::exif(&image)
    {
        let mut exif = exif.to_vec();
        if crate::exif_edit::remove_description(&mut exif) == Some(true) {
            crate::notes::set_exif(&mut image, exif.into());
        }
    }
    Ok(crate::xmp::into_bytes(image))
}

/// The file's packet, or a new one, with `elements`. `None` if unreadable,
/// or if the rest of a long packet would still have the old ones.
fn packet_with(image: &DynImage, elements: &str) -> Option<String> {
    let further = crate::xmp::further_on(image).unwrap_or_default();
    if !further.is_empty() {
        let text = packet_text(&further).ok()?;
        let ours = |namespace: Option<&str>, name: &str| {
            namespace == Some(DC) && matches!(name, "description" | "subject")
        };
        if remove_properties(text, ours)? != text {
            return None;
        }
    }
    match crate::xmp::checked_packet(image).ok()? {
        Some(existing) => update_packet(packet_text(&existing).ok()?, elements),
        None => Some(new_packet(elements)),
    }
}

fn new_packet(elements: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">\
<rdf:Description rdf:about=\"\" xmlns:dc=\"{DC}\">{elements}</rdf:Description>\
</rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    )
}

/// Replaces dc:description and dc:subject in an existing packet, adding
/// them to its first rdf:Description. `None` if the packet is unusable.
fn update_packet(existing: &str, elements: &str) -> Option<String> {
    let document = crate::guard::notes(existing).ok()?;
    let target = document
        .descendants()
        .find(|node| node.has_tag_name((RDF, "Description")))?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for node in document.descendants() {
        if node.has_tag_name((DC, "description")) || node.has_tag_name((DC, "subject")) {
            edits.push((node.range(), String::new()));
        }
        for attribute in node.attributes() {
            if attribute.namespace() == Some(DC)
                && matches!(attribute.name(), "description" | "subject")
            {
                edits.push((attribute.range(), String::new()));
            }
        }
    }
    // Insert right after the start tag of the target description.
    let start = target.range().start;
    let mut quote = None;
    let tag_end = start
        + existing[start..].find(|c: char| {
            if matches!(c, '"' | '\'') && quote.is_none_or(|open| open == c) {
                quote = quote.xor(Some(c));
            }
            c == '>' && quote.is_none()
        })?;
    let self_closing = existing[..tag_end].ends_with('/');
    let dc_declared = target.lookup_prefix(DC) == Some("dc");
    let declaration = if dc_declared {
        String::new()
    } else {
        format!(" xmlns:dc=\"{DC}\"")
    };
    if self_closing {
        let name = &existing[start + 1..]
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()?
            .to_owned();
        edits.push((
            tag_end - 1..tag_end + 1,
            format!("{declaration}>{elements}</{name}>"),
        ));
    } else {
        edits.push((tag_end..tag_end + 1, format!("{declaration}>{elements}")));
    }
    let updated = splice(existing, edits);
    crate::guard::notes(&updated).ok()?;
    Some(updated)
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests;
