use super::{DecodeError, door};
use usvg::roxmltree::{Document, ParsingOptions};

/// Matplotlib and older drawing programs name the SVG standard near the top,
/// and Illustrator adds short names for web addresses. Nothing is fetched.
/// Names that hold others, tags or something outside the file are refused:
/// without that, a short file could stand for gigabytes of text.
pub(super) fn document(xml: &str) -> Result<Document<'_>, DecodeError> {
    read(xml, entities_stay_small(xml))
}

pub(super) fn read(xml: &str, allow_dtd: bool) -> Result<Document<'_>, DecodeError> {
    let options = ParsingOptions {
        allow_dtd,
        ..Default::default()
    };
    crate::guard::few_bindings(xml).map_err(|_| door::too_large())?;
    let document = Document::parse_with_options(xml, options).map_err(door::invalid)?;
    let sound = nesting(&document) <= MOST_NESTED
        && document
            .descendants()
            .flat_map(|node| node.attributes())
            .all(|a| !MEASURES.contains(&a.name()) || numbers_fit(a.value()));
    sound.then_some(document).ok_or_else(door::too_large)
}

/// Reading goes one call deeper for each element inside another.
const MOST_NESTED: u32 = 1024;

fn nesting(document: &Document<'_>) -> u32 {
    let mut levels: Vec<u32> = Vec::new();
    for node in document.descendants() {
        let outer = node.parent().map_or(0, |n| levels[n.id().get_usize()]);
        levels.push(outer + 1);
    }
    levels.into_iter().max().unwrap_or(0)
}

/// Attributes that hold sizes and places. A curve is cut into more pieces
/// the larger it is, and the readers of paths expect numbers of this world.
const MEASURES: [&str; 40] = [
    "cx",
    "cy",
    "d",
    "dx",
    "dy",
    "font-size",
    "fr",
    "fx",
    "fy",
    "gradientTransform",
    "height",
    "letter-spacing",
    "markerHeight",
    "markerWidth",
    "patternTransform",
    "points",
    "r",
    "radius",
    "refX",
    "refY",
    "rx",
    "ry",
    "scale",
    "startOffset",
    "stdDeviation",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-miterlimit",
    "stroke-width",
    "textLength",
    "transform",
    "viewBox",
    "width",
    "word-spacing",
    "x",
    "x1",
    "x2",
    "y",
    "y1",
    "y2",
];

/// Whether no number in the text is beyond 1e12.
fn numbers_fit(text: &str) -> bool {
    const LARGEST: f64 = 1e12;
    let bytes = text.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        at = digits(at);
        let whole = at - start;
        if bytes.get(at) == Some(&b'.') {
            at = digits(at + 1);
        }
        if at == start {
            at += 1;
            continue;
        }
        let mut power = false;
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
            let end = digits(at + 1 + sign);
            power = end > at + 1 + sign;
            at = if power { end } else { at };
        }
        if (power || whole > 12) && text[start..at].parse::<f64>().is_ok_and(|n| n > LARGEST) {
            return false;
        }
    }
    true
}

fn entities_stay_small(xml: &str) -> bool {
    let lengths = xml.split("<!ENTITY").skip(1).map(|entity| {
        let start = entity.find(['"', '\''])?;
        let (name, value) = entity.split_at(start);
        let (value, _) = value[1..].split_once(&value[..1])?;
        let plain = !value.contains(['&', '<']) && !name.contains('%');
        let inside = !name.contains("SYSTEM") && !name.contains("PUBLIC");
        (plain && inside).then_some(value.len())
    });
    let longest = lengths.collect::<Option<Vec<_>>>();
    longest.is_some_and(|all| {
        let longest = all.into_iter().max().unwrap_or(0);
        longest.saturating_mul(xml.matches('&').count()) <= 4 << 20
    })
}

pub(super) fn svg_xml(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, DecodeError> {
    use std::io::Read;
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.into());
    }
    const MAX_XML: u64 = 32 * 1024 * 1024;
    let mut xml = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(MAX_XML + 1)
        .read_to_end(&mut xml)
        .map_err(|error| DecodeError::Invalid(error.to_string()))?;
    if xml.len() as u64 > MAX_XML {
        return Err(DecodeError::TooLarge(Some(
            "This compressed SVG expands to more than 32 MB.".into(),
        )));
    }
    Ok(xml.into())
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "Only disposable test files")]
mod tests;
