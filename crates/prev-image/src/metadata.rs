//! Reading metadata for the inspector, and the edits it offers: remove
//! location, and set keywords and a description (stored in XMP).

use std::io::Cursor;

use bytes::Bytes;
use img_parts::{DynImage, ImageEXIF};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const EXIF_NS: &str = "http://ns.adobe.com/exif/1.0/";

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    /// The camera's fields, in display order.
    pub fields: Vec<MetaField>,
    /// Latitude and longitude in degrees.
    pub location: Option<(f64, f64)>,
    pub keywords: Vec<String>,
    pub description: Option<String>,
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
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(file)) {
        for &(section, label, tag) in SHOWN {
            if let Some(field) = exif.get_field(tag, exif::In::PRIMARY)
                && let Some(value) = value_of(label, field, &exif)
            {
                details.fields.push(MetaField {
                    section,
                    label,
                    value,
                });
            }
        }
        details.location = gps_location(&exif);
        details.description = exif
            .get_field(exif::Tag::ImageDescription, exif::In::PRIMARY)
            .and_then(text_of);
    }
    let image = crate::xmp::open(Bytes::copy_from_slice(file));
    let packet = match &image {
        Some(image) => crate::xmp::packet(image),
        None => crate::xmp::extract(file),
    };
    if let Some(packet) = packet
        && let Ok(text) = std::str::from_utf8(&packet)
        && let Ok(document) = roxmltree::Document::parse(text)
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
        && let Some(image) = image
        && let Ok(text) = str::from_utf8(&crate::xmp::further_on(&image))
        && let Ok(document) = roxmltree::Document::parse(text)
    {
        details.location = xmp_location(&document);
    }
    details
}

fn gps_location(exif: &exif::Exif) -> Option<(f64, f64)> {
    let degrees = |tag, reference, negative: &str| {
        let value = match &exif.get_field(tag, exif::In::PRIMARY)?.value {
            exif::Value::Rational(parts) if parts.len() == 3 => {
                parts[0].to_f64() + parts[1].to_f64() / 60.0 + parts[2].to_f64() / 3600.0
            }
            _ => return None,
        };
        let sign = match exif.get_field(reference, exif::In::PRIMARY) {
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

/// XMP GPS values look like "52,30.0N".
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
        let (whole, minutes) = number.split_once(',')?;
        let degrees = whole.parse::<f64>().ok()? + minutes.parse::<f64>().ok()? / 60.0;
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
    /// Location info can only be removed from JPEG, PNG, WebP and TIFF.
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
            Self::LocationUnsupported => formatter
                .write_str("location info can be removed from JPEG, PNG, WebP and TIFF files"),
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

/// Removes GPS data from EXIF (overwriting it) and from XMP.
pub fn remove_location(file: Vec<u8>) -> Result<Vec<u8>, MetadataError> {
    let failed = MetadataError::RemoveLocation;
    let file = Bytes::from(file);
    let Some(mut image) = crate::xmp::open(file.clone()) else {
        if !crate::tiff_meta::is_tiff(&file) {
            return Err(MetadataError::LocationUnsupported);
        }
        // A TIFF file is itself the structure EXIF uses.
        let mut tiff = Vec::from(file);
        strip_tiff_location(&mut tiff)?;
        return Ok(tiff);
    };
    let packet =
        crate::xmp::checked_packet(&image).map_err(|()| failed(crate::exif_edit::ExifError))?;
    let further = crate::xmp::further_on(&image);
    if !further.is_empty() && without_location(&further)?.is_some() {
        return Err(failed(crate::exif_edit::ExifError));
    }
    let mut changed = false;
    if let Some(exif) = image.exif() {
        let mut exif = exif.to_vec();
        if strip_tiff_location(&mut exif)? {
            image.set_exif(Some(exif.into()));
            changed = true;
        }
    }
    if let Some(packet) = packet
        && let Some(cleaned) = without_location(&packet)?
    {
        if !crate::xmp::set_packet(&mut image, cleaned.as_bytes()) {
            return Err(failed(crate::exif_edit::ExifError));
        }
        changed = true;
    }
    Ok(if changed {
        crate::xmp::into_bytes(image)
    } else {
        file.into()
    })
}

/// Takes the place out of a TIFF file or an EXIF block, which may give it a
/// second time in an XMP packet of its own. Returns whether there was any.
fn strip_tiff_location(tiff: &mut [u8]) -> Result<bool, MetadataError> {
    let gps = crate::exif_edit::remove_gps(tiff).map_err(MetadataError::RemoveLocation)?;
    if let Some(packet) = crate::exif_edit::xmp_packet(tiff)
        && let Some(text) = without_location(packet)?
    {
        // Shorter than it was. Spaces fill the rest, as XMP allows.
        packet.fill(b' ');
        packet[..text.len()].copy_from_slice(text.as_bytes());
        return Ok(true);
    }
    Ok(gps)
}

/// The packet without its GPS properties, if it has any. A packet that
/// cannot be read is an error: it may still say where the photo was taken.
fn without_location(packet: &[u8]) -> Result<Option<String>, MetadataError> {
    let malformed = || MetadataError::RemoveLocation(crate::exif_edit::ExifError);
    let text = std::str::from_utf8(packet).map_err(|_| malformed())?;
    let text = text.trim_end_matches('\0');
    let cleaned =
        remove_properties(text, EXIF_NS, |name| name.starts_with("GPS")).ok_or_else(malformed)?;
    Ok((cleaned != text).then_some(cleaned))
}

/// Deletes properties of namespace `namespace` whose local name matches,
/// whether written as elements or as attributes, leaving the rest intact.
/// `None` when the packet cannot be read.
pub(crate) fn remove_properties(
    text: &str,
    namespace: &str,
    matches: impl Fn(&str) -> bool,
) -> Option<String> {
    let document = roxmltree::Document::parse(text).ok()?;
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    for node in document.descendants() {
        if node.is_element()
            && node.tag_name().namespace() == Some(namespace)
            && matches(node.tag_name().name())
        {
            cuts.push(node.range());
        }
        for attribute in node.attributes() {
            if attribute.namespace() == Some(namespace) && matches(attribute.name()) {
                cuts.push(attribute.range());
            }
        }
    }
    // One property may hold another. The outer cut takes both.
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

fn escape(text: &str) -> String {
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
    Ok(crate::xmp::into_bytes(image))
}

/// The file's packet with `elements` for its description and keywords, or a
/// new one. `None` for one that cannot be read: it stays as it is.
fn packet_with(image: &DynImage, elements: &str) -> Option<String> {
    match crate::xmp::checked_packet(image).ok()? {
        Some(existing) => {
            let text = std::str::from_utf8(&existing).ok()?;
            update_packet(text.trim_end_matches('\0'), elements)
        }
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
    let document = roxmltree::Document::parse(existing).ok()?;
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
    let tag_end = start + existing[start..].find('>')?;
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
    roxmltree::Document::parse(&updated).ok()?;
    Some(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Frame;
    use crate::encode::{SaveFormat, encode};
    use std::time::Duration;

    fn jpeg() -> Vec<u8> {
        let frame = Frame {
            width: 4,
            height: 4,
            pixels: vec![128; 64],
            delay: Duration::ZERO,
        };
        encode(&frame, SaveFormat::Jpeg { quality: 90 }).unwrap()
    }

    fn with_gps(file: Vec<u8>) -> Vec<u8> {
        let mut image = crate::xmp::open(file).unwrap();
        image.set_exif(Some(crate::exif_edit::fixture::exif(1).into()));
        crate::xmp::into_bytes(image)
    }

    #[test]
    fn reads_exif_fields_and_location() {
        let details = read(&with_gps(jpeg()));
        assert!(
            details
                .fields
                .iter()
                .any(|field| field.label == Label::Make
                    && field.value == Value::Text("prevcam".into())),
            "{details:?}"
        );
        let (latitude, longitude) = details.location.unwrap();
        assert!((latitude - 52.5).abs() < 1e-6 && (longitude + 13.4).abs() < 1e-6);
    }

    #[test]
    fn removes_location_from_exif_and_xmp() {
        let packet = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
             xmlns:exif=\"{EXIF_NS}\" exif:GPSLatitude=\"52,30.0N\" exif:ExposureTime=\"1/200\">\
             <exif:GPSLongitude>13,24.0W</exif:GPSLongitude></rdf:Description></rdf:RDF></x:xmpmeta>"
        );
        let file = crate::xmp::embed(with_gps(jpeg()), packet.as_bytes());
        assert!(read(&file).location.is_some());
        let cleaned = remove_location(file).unwrap();
        let details = read(&cleaned);
        assert_eq!(details.location, None);
        assert!(
            details
                .fields
                .iter()
                .any(|field| field.label == Label::Make),
            "other EXIF kept"
        );
        let xmp = String::from_utf8(crate::xmp::extract(&cleaned).unwrap()).unwrap();
        assert!(
            !xmp.contains("GPS") && xmp.contains("ExposureTime"),
            "{xmp}"
        );
        assert!(crate::decode::decode(&cleaned, crate::ImageFormat::Jpeg).is_ok());
    }

    #[test]
    fn writes_keywords_and_description() {
        let keywords = vec!["holiday".to_owned(), "a < b & c".to_owned()];
        let file = set_description_and_keywords(jpeg(), Some("Beach at dusk"), &keywords).unwrap();
        let details = read(&file);
        assert_eq!(details.keywords, keywords);
        assert_eq!(details.description.as_deref(), Some("Beach at dusk"));

        let replaced = set_description_and_keywords(file, None, &["one".to_owned()]).unwrap();
        let details = read(&replaced);
        assert_eq!(details.keywords, vec!["one"]);
        assert_eq!(details.description, None);
    }

    #[test]
    fn keeps_other_xmp_properties() {
        let packet = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description \
             xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" crs:Exposure2012=\"+0.50\"/>\
             </rdf:RDF></x:xmpmeta>"
        );
        let file = crate::xmp::embed(jpeg(), packet.as_bytes());
        let updated = set_description_and_keywords(file, Some("kept"), &[]).unwrap();
        let xmp = String::from_utf8(crate::xmp::extract(&updated).unwrap()).unwrap();
        assert!(xmp.contains("crs:Exposure2012=\"+0.50\""), "{xmp}");
        assert_eq!(read(&updated).description.as_deref(), Some("kept"));
    }

    #[test]
    fn unsupported_containers_are_refused() {
        let frame = Frame {
            width: 2,
            height: 2,
            pixels: vec![9; 16],
            delay: Duration::ZERO,
        };
        let tiff = encode(&frame, SaveFormat::Tiff).unwrap();
        assert!(!supports_xmp(tiff.clone()));
        assert!(set_description_and_keywords(tiff, Some("x"), &[]).is_err());
        // Nothing in it to put them in: not offered, rather than refused later.
        let empty = format!("<rdf:RDF xmlns:rdf=\"{RDF}\"/>");
        let bare = crate::xmp::embed(jpeg(), empty.as_bytes());
        assert!(!supports_xmp(bare.clone()));
        assert!(set_description_and_keywords(bare, Some("x"), &[]).is_err());
        assert!(supports_xmp(jpeg()));
    }

    #[test]
    fn a_webp_keyword_edit_preserves_alpha_and_other_notes() {
        let mut file = Cursor::new(Vec::new());
        let pixels = image::RgbaImage::from_pixel(11, 7, image::Rgba([5, 11, 17, 43]));
        pixels
            .write_to(&mut file, image::ImageFormat::WebP)
            .unwrap();
        let file =
            set_description_and_keywords(file.into_inner(), Some("diagram"), &["lab".into()])
                .unwrap();
        assert_eq!(read(&file).keywords, ["lab"]);
        assert_eq!(read(&file).description.as_deref(), Some("diagram"));
        assert!(image::load_from_memory(&file).unwrap().into_rgba8() == pixels);
        assert!(set_description_and_keywords(jpeg(), Some(&"x".repeat(70_000)), &[]).is_err());
    }

    /// The place inside a place: both go, and a sign that is no compass
    /// letter is no reason to stop.
    #[test]
    fn a_property_inside_another_goes_with_it() {
        let packet = format!(
            "<m xmlns:exif=\"{EXIF_NS}\"><exif:GPSLatitude>52,30.0N<exif:GPSNote>here</exif:GPSNote>\
             </exif:GPSLatitude><exif:GPSLongitude>13,24.0\u{b0}</exif:GPSLongitude>\
             <exif:ExposureTime>1/200</exif:ExposureTime></m>"
        );
        let file = crate::xmp::embed(jpeg(), packet.as_bytes());
        assert_eq!(read(&file).location, None);
        let cleaned = remove_location(file).unwrap();
        let left = String::from_utf8(crate::xmp::extract(&cleaned).unwrap()).unwrap();
        assert!(!left.contains("GPS") && !left.contains("52,30"), "{left}");
        assert!(left.contains("ExposureTime"), "{left}");
    }
}
