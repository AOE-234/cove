//! Read a bounded snapshot. No editable document, side files or linked images.
use super::*;
use prev::filetype::FileKind;
use prev_image::decode::Frame;
use prev_image::svg::Svg;
use prev_pdf::preview::{Preview, pdf_bytes};
use std::io::Read;

pub(super) const MOST_TEXT_BYTES: u64 = 4 * 1024 * 1024;
const MOST_PIXELS: u64 = 100_000_000;

pub fn fitted(w: f32, h: f32) -> Option<(u32, u32, f32)> {
    let scale = (MOST_WIDE as f32 / w).min(MOST_HIGH as f32 / h);
    if !(w > 0. && h > 0. && scale.is_finite() && scale > 0.) {
        return None;
    }
    let side = |length: f32, limit| ((length * scale).round() as u32).clamp(1, limit);
    Some((side(w, MOST_WIDE), side(h, MOST_HIGH), scale))
}

pub fn thumbnail(path: &Path) -> Option<Picture> {
    let key = Key::now(path)?;
    // Large PDFs can still get a native preview without copying the whole file.
    let mut bytes = prev_store::paths::read_regular(path, key.len.min(MOST_IMAGE_BYTES)).ok()?;
    if Key::now(path)? != key {
        return None;
    }
    let header = &bytes[..bytes.len().min(filetype::SNIFF_LEN)];
    let ext = path.extension().and_then(|e| e.to_str());
    let frame = match filetype::detect(header, ext)? {
        FileKind::Pdf => {
            // MuPDF can repair a truncated file. Don't depict a partial submission.
            if !bytes[bytes.len().saturating_sub(1024)..]
                .windows(5)
                .any(|w| w == b"%%EOF")
            {
                return None;
            }
            let Preview::Picture {
                width,
                height,
                pixels,
                pages,
            } = pdf_bytes(&bytes, fitted)?
            else {
                return None;
            };
            return Some(Picture {
                handle: Handle::from_rgba(width, height, pixels),
                pages,
            });
        }
        FileKind::Svg if key.len <= MOST_SVG_BYTES => {
            if bytes.starts_with(&[0x1f, 0x8b]) {
                let mut xml = Vec::new();
                flate2::read::GzDecoder::new(&bytes[..])
                    .take(MOST_SVG_BYTES + 1)
                    .read_to_end(&mut xml)
                    .ok()?;
                if xml.len() as u64 > MOST_SVG_BYTES || xml.starts_with(&[0x1f, 0x8b]) {
                    return None;
                }
                bytes = xml;
            }
            let svg = Svg::parse_isolated(&bytes).ok()?;
            let (w, h) = svg.size();
            let (w, h, _) = fitted(w, h)?;
            let dark = svg.ink().is_some_and(|ink| ink.wants_dark_backdrop());
            svg.render_exact(w, h, dark.then_some([0x14, 0x15, 0x17]))
                .ok()?
        }
        FileKind::Markdown if key.len <= MOST_TEXT_BYTES => {
            markdown(std::str::from_utf8(&bytes).ok()?)?
        }
        FileKind::Image(format) => raster(bytes, format)?,
        _ => return None,
    };
    let (w, h) = (frame.width, frame.height);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MOST_PIXELS {
        return None;
    }
    let mut image = ::image::RgbaImage::from_raw(w, h, frame.pixels)?;
    if w > MOST_WIDE || h > MOST_HIGH {
        let (w, h, _) = fitted(w as f32, h as f32)?;
        image = ::image::imageops::thumbnail(&image, w, h);
    }
    Some(Picture {
        handle: Handle::from_rgba(image.width(), image.height(), image.into_raw()),
        pages: 0,
    })
}

fn raster(bytes: Vec<u8>, format: prev_image::ImageFormat) -> Option<Frame> {
    use prev_image::ImageFormat;
    match format {
        ImageFormat::Jpeg if !bytes.windows(2).any(|w| w == [0xff, 0xd9]) => return None,
        ImageFormat::Png if !bytes.ends_with(b"IEND\xaeB\x60\x82") => return None,
        _ => {}
    }
    {
        let bytes = Arc::new(bytes);
        if let Some(copy) = prev_image::apple::display_copy(&bytes, |(w, h)| {
            fitted(w as f32, h as f32).map_or(1, |(w, h, _)| w.max(h))
        }) {
            return (u64::from(copy.size.0) * u64::from(copy.size.1) <= MOST_PIXELS)
                .then_some(copy.frame);
        }
        // ImageIO's RGB copy can decline a grayscale scan.
        prev_image::decode::first_frame(&bytes, format).ok()
    }
}

fn markdown(text: &str) -> Option<Frame> {
    use std::fmt::Write;
    use unicode_segmentation::UnicodeSegmentation;
    let text = text.trim();
    if text.is_empty() || text.contains('\0') {
        return None;
    }
    let mut page = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="184" height="244" font-family="Arial, DejaVu Sans, sans-serif" fill="#292728">"##,
    );
    for (i, line) in text
        .lines()
        .filter(|s| !s.trim().is_empty())
        .take(13)
        .enumerate()
    {
        let (size, limit) = if i == 0 { (13, 21) } else { (10, 28) };
        let line = line.trim_start_matches('#').trim();
        let mut chars = line.graphemes(true);
        let mut snippet: String = chars.by_ref().take(limit).collect();
        let fit = if chars.next().is_some() {
            snippet.push('…');
            r#" textLength="158" lengthAdjust="spacingAndGlyphs""#
        } else {
            ""
        };
        let line = snippet
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        write!(
            &mut page,
            r#"<text x="12" y="{}" font-size="{size}"{fit}>{line}</text>"#,
            22 + i * 17
        )
        .ok()?;
    }
    page.push_str("</svg>");
    Svg::parse_isolated(page.as_bytes())
        .ok()?
        .render_exact(184, 244, Some([255; 3]))
        .ok()
}
