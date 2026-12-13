//! Temporary, occurrence-specific image enhancements. The original display
//! remains the authority for selection, copying, printing and regular saves.
mod detail;
mod replay;

use crate::engine::{Error, Result};
use mupdf::{Image, Matrix};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strength {
    Normal,
    Strong,
}

/// Ordinal among the page's raster draws, guarded by the full transform
/// and native size. An xref alone would also select every other use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageId {
    ordinal: usize,
    size: (u32, u32),
    transform: [f32; 6],
}

impl ImageId {
    fn new(ordinal: usize, image: &Image, m: &Matrix) -> Self {
        Self {
            ordinal,
            size: (image.width(), image.height()),
            transform: [m.a, m.b, m.c, m.d, m.e, m.f],
        }
    }

    fn matches(self, other: Self) -> bool {
        self.ordinal == other.ordinal
            && self.size == other.size
            && self
                .transform
                .iter()
                .zip(other.transform)
                .all(|(a, b)| (a - b).abs() < 0.002)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Enhancement {
    pub image: ImageId,
    pub strength: Strength,
}

pub type Enhancements = BTreeMap<usize, Vec<Enhancement>>;

fn engine(error: mupdf::Error) -> Error {
    Error::Engine(error.to_string())
}
fn mismatch() -> Error {
    Error::Engine("Could not safely identify the same image in the copy.".into())
}

pub(crate) use replay::{enhanced, hit};

/// Called only on a private, whole-document copy. MuPDF assigns a fresh
/// resource name to each invocation and recursively instances shared forms.
pub(crate) fn apply(
    bytes: &[u8],
    changes: &Enhancements,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions};
    let doc = PdfDocument::from_bytes(bytes).map_err(engine)?;
    for (&index, edits) in changes {
        let mut page = doc.load_pdf_page(index as i32).map_err(engine)?;
        let before = replay::images(&page.to_display_list(false).map_err(engine)?)?;
        let page_ctm = page.ctm().map_err(engine)?;
        let mut seen = 0;
        let mut replaced = 0;
        let mut matched = true;
        page.filter_image_instances(|ctm, image| {
            // PDF image coordinates have their origin at the bottom left.
            let m = Matrix::new(1., 0., 0., -1., 0., 1.) * ctm * &page_ctm;
            let id = ImageId::new(seen, image, &m);
            matched &= before
                .get(seen)
                .is_some_and(|expected| expected.matches(id));
            seen += 1;
            if matched && let Some(edit) = edits.iter().find(|e| e.image.matches(id)) {
                replaced += 1;
                return detail::restore(image, id, edit.strength).map(Some);
            }
            Ok(None)
        })
        .map_err(engine)?;
        if !matched || seen != before.len() || replaced != edits.len() {
            return Err(mismatch());
        }
    }
    let mut options = PdfWriteOptions::default();
    options
        .set_garbage_level(1)
        .set_compress(true)
        .set_compress_images(true);
    if let Some(password) = password {
        if password.is_empty() || password.len() > 127 || password.as_bytes().contains(&0) {
            return Err(Error::PasswordProtected);
        }
        options
            .set_encryption(mupdf::pdf::Encryption::Aes256)
            .set_user_password(password)
            .set_owner_password(password)
            .set_permissions(mupdf::pdf::Permission::all());
    }
    let mut out = Vec::new();
    doc.write_to_with_options(&mut out, options)
        .map_err(engine)?;
    Ok(out)
}

/// Validate the actual staged bytes before publishing the new name.
pub(crate) fn validate(
    bytes: &[u8],
    pages: usize,
    password: Option<&str>,
) -> Result<Box<dyn crate::engine::Document>> {
    use crate::engine::Engine;
    let mut doc = crate::mupdf_engine::MupdfEngine.open_bytes(bytes)?;
    if doc.needs_password() != password.is_some() || password.is_some_and(|p| !doc.authenticate(p))
    {
        return Err(Error::SavedUnreadable);
    }
    if pages == 0 || doc.was_repaired() || doc.page_count()? != pages {
        return Err(Error::SavedUnreadable);
    }
    for n in 0..pages {
        let page = doc.display(n)?;
        let size = page.size();
        let extent = size.width.max(size.height);
        if !extent.is_finite() || size.width <= 0. || size.height <= 0. {
            return Err(Error::SavedUnreadable);
        }
        let scale = (96. / extent).min(1.);
        let (width, height) = crate::engine::page_pixels(size, scale);
        page.render(
            scale,
            crate::geometry::PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )?;
    }
    if doc.was_repaired() {
        return Err(Error::SavedUnreadable);
    }
    Ok(doc)
}

#[cfg(test)]
mod tests;
