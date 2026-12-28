//! What a drawing may ask for, however it was made. The packages that read
//! and draw it count along; see vendor/PATCHES.md.

use super::xml;
use crate::decode::{DecodeError, still_decoder};
use crate::{ImageFormat, guard::caught};
use usvg::{ImageHrefResolver, ImageKind, Options, Tree, roxmltree};

/// For the threads that draw strips, as other work with files has.
pub(super) const STACK: usize = 16 << 20;
/// The memory for layers, shadows and pattern tiles while drawing.
pub(super) const ALONE: u64 = 4 << 30;

/// The same for each strip that is drawn while others are. A strip of Cove's
/// own icon takes two gigabytes at high zoom.
pub(super) fn together() -> u64 {
    const GB: u64 = 1 << 30;
    let installed = crate::memory::installed().unwrap_or(0) as u64;
    (installed / 16).clamp(GB, 5 * GB / 2)
}

pub(super) fn too_large() -> DecodeError {
    DecodeError::TooLarge(Some("this drawing is too large to draw".into()))
}

pub(super) fn invalid(error: impl std::fmt::Display) -> DecodeError {
    DecodeError::Invalid(error.to_string())
}

/// Give each drawing its own options: they count what it uses.
pub(super) fn read(
    document: &roxmltree::Document<'_>,
    options: &Options<'_>,
) -> Result<Tree, DecodeError> {
    use roxmltree::Error::NodesLimitReached;
    caught(|| {
        Tree::from_xmltree(document, options).map_err(|error| match error {
            usvg::Error::ElementsLimitReached | usvg::Error::ParsingFailed(NodesLimitReached) => {
                too_large()
            }
            error => invalid(error),
        })
    })
}

pub(super) fn draw(
    tree: &Tree,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::Pixmap,
    bytes: u64,
    live: &dyn Fn() -> bool,
) -> Result<(), DecodeError> {
    let limits = resvg::Limits {
        bytes,
        live,
        ..resvg::Limits::default()
    };
    caught(|| {
        resvg::render_within(tree, transform, &mut pixmap.as_mut(), limits)
            .map(|_| ())
            .map_err(|stopped| match stopped {
                resvg::Stopped::TooLarge => too_large(),
                resvg::Stopped::NotWanted => invalid("superseded viewport"),
            })
    })
}

/// Pictures come from the drawing itself, never from another file. A drawing
/// in a drawing is read like the outer one, a photo in it checked like a photo.
pub(super) fn embedded_only() -> ImageHrefResolver<'static> {
    let embedded = ImageHrefResolver::default_data_resolver();
    ImageHrefResolver {
        resolve_data: Box::new(move |mime, data, options| {
            let packed = data.starts_with(&[0x1f, 0x8b]);
            let drawing = match mime {
                "image/svg+xml" => true,
                "text/plain" => !is_picture(&data),
                _ => false,
            };
            if packed || drawing {
                let xml = xml::svg_xml(&data).ok()?;
                let document = xml::document(std::str::from_utf8(&xml).ok()?).ok()?;
                return Tree::from_xmltree(&document, options)
                    .ok()
                    .map(ImageKind::SVG);
            }
            let picture = embedded(mime, data, options)?;
            let (data, format) = match &picture {
                ImageKind::PNG(data) => (data, ImageFormat::Png),
                ImageKind::JPEG(data) => (data, ImageFormat::Jpeg),
                ImageKind::GIF(data) => (data, ImageFormat::Gif),
                ImageKind::WEBP(data) => (data, ImageFormat::WebP),
                ImageKind::SVG(_) => return None,
            };
            // One too large for a photo goes on. The memory for drawing
            // decides, and refuses the drawing aloud.
            let sound = matches!(
                still_decoder(data, format),
                Ok(_) | Err(DecodeError::TooLarge(_))
            );
            sound.then_some(picture)
        }),
        resolve_string: Box::new(|_, _| None),
    }
}

fn is_picture(data: &[u8]) -> bool {
    let starts: [&[u8]; 4] = [b"\x89PNG", b"\xff\xd8\xff", b"GIF8", b"RIFF"];
    starts.iter().any(|start| data.starts_with(start))
}

#[cfg(test)]
#[path = "door_tests.rs"]
mod tests;
