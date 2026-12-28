//! Per-occurrence image edits. Keep the original resources in the worker's
//! editing document. Only materialize replacements on a private output.
mod cache;
mod detail;
mod diagram;
mod replay;
mod restored;
pub(crate) use cache::Cache;
pub use cache::{cached_bytes, release_idle};
pub use prev_sharpen::{Choice, Mode, Settings, Strength, Upscale};

use crate::engine::{Error, Result};
use mupdf::{Image, Matrix, pdf::ImageUse};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

/// Ordinal among the page's raster draws, guarded by the full transform
/// and native size. An xref alone would also select every other use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageId {
    /// Stencils and soft mask content are counted apart from pictures. Their
    /// separate numbering cannot shift an edit of a picture.
    kind: ImageUse,
    ordinal: usize,
    size: (u32, u32),
    transform: [f32; 6],
}

impl ImageId {
    fn new(kind: ImageUse, ordinal: usize, image: &Image, m: &Matrix) -> Self {
        Self {
            kind,
            ordinal,
            size: (image.width(), image.height()),
            transform: [m.a, m.b, m.c, m.d, m.e, m.f],
        }
    }

    pub fn ordinal(self) -> usize {
        self.ordinal
    }

    /// How much of the page it covers, in square points.
    pub fn area(self) -> f32 {
        let [a, b, c, d, ..] = self.transform;
        (a * d - b * c).abs()
    }

    fn same_draw(self, other: Self) -> bool {
        self.kind == other.kind && self.ordinal == other.ordinal
    }

    pub(crate) fn rotate(&mut self, size: crate::geometry::Size, turns: i32) {
        let (mut w, mut h) = (size.width, size.height);
        for _ in 0..turns.rem_euclid(4) {
            let [a, b, c, d, e, f] = self.transform;
            self.transform = [-b, a, -d, c, h - f, e];
            std::mem::swap(&mut w, &mut h);
        }
    }

    /// The page draws a soft mask again for everything seen through it, so
    /// its images are told apart by their place and size, not by counting.
    fn matches(self, other: Self) -> bool {
        self.kind == other.kind
            && (self.kind != ImageUse::Picture || self.ordinal == other.ordinal)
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
    pub settings: Settings,
}

pub type Enhancements = BTreeMap<usize, Vec<Enhancement>>;

pub(crate) fn mismatch() -> Error {
    Error::Engine("Could not safely identify the same image in the copy.".into())
}

/// What an edit of the page leaves an image to be known by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Its turn among the page's images. It may have moved, not turned.
    Order,
    /// Its place and size.
    Place,
}

pub(crate) use replay::{
    ANNOTATIONS, FigureIndex, diagram_pixels, enhanced, figure_at, follow, page_list, pixels,
    whole_figure,
};

/// Whether the pictures the file has on a page are the ones `list` shows, in
/// that order, as [`apply`] needs. Pictures in a hidden layer are not shown.
pub(crate) fn tells_apart(
    document: &mupdf::pdf::PdfDocument,
    index: usize,
    list: &mupdf::DisplayList,
) -> Result<bool> {
    let shown = replay::images(list)?.pictures;
    if shown.is_empty() {
        return Ok(true);
    }
    let copy = crate::mupdf_pages::page_copy(document, index, &|_| false, false, false)?;
    let mut page = copy.load_pdf_page(0)?;
    let page_ctm = page.ctm()?;
    let (mut seen, mut matched) = (0, true);
    page.filter_image_instances(false, |ctm, image, kind| {
        if kind == ImageUse::Picture {
            let id = ImageId::new(kind, seen, image, &on_page(ctm, &page_ctm));
            matched &= shown.get(seen).is_some_and(|shown| shown.matches(id));
            seen += 1;
        }
        Ok(None)
    })?;
    Ok(matched)
}

/// PDF image coordinates have their origin at the bottom left.
fn on_page(ctm: Matrix, page_ctm: &Matrix) -> Matrix {
    Matrix::new(1., 0., 0., -1., 0., 1.) * ctm * page_ctm.clone()
}

/// Called only on a private, whole-document copy. MuPDF assigns a fresh
/// resource name to each invocation and recursively instances shared forms.
pub(crate) fn apply(
    bytes: &[u8],
    changes: &Enhancements,
    password: Option<&str>,
) -> Result<Vec<u8>> {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions};
    let doc = PdfDocument::from_bytes(bytes)?;
    let mut expected = Vec::new();
    for (&index, edits) in changes {
        let mut page = doc.load_pdf_page(index as i32)?;
        let list = page.to_display_list(false)?;
        let mut before = replay::images(&list)?;
        // The very pictures the screen shows, not a second attempt at them.
        let mut made = replay::replacements(&list, edits, &AtomicBool::new(false))?;
        for r in &mut made {
            r.image = r.image.repacked()?;
        }
        let page_ctm = page.ctm()?;
        let mut seen = 0;
        let mut used = vec![false; made.len()];
        let mut matched = true;
        let masks = edits.iter().any(|e| e.image.kind == ImageUse::Mask);
        page.filter_image_instances(masks, |ctm, image, kind| {
            let id = ImageId::new(kind, seen, image, &on_page(ctm, &page_ctm));
            if kind == ImageUse::Picture {
                matched &= before
                    .pictures
                    .get(seen)
                    .is_some_and(|expected| expected.matches(id));
                seen += 1;
            }
            let found = made.iter().position(|r| r.id.matches(id));
            Ok(found.filter(|_| matched).map(|i| {
                used[i] = true;
                made[i].image.clone()
            }))
        })?;
        if !matched || seen != before.pictures.len() || used.contains(&false) {
            return Err(mismatch());
        }
        for r in &made {
            before.resized(r.id, (r.image.width(), r.image.height()));
        }
        expected.push((index, before));
    }
    let mut options = PdfWriteOptions::default();
    options
        .set_garbage_level(1)
        .set_compress(true)
        .set_compress_images(true);
    if let Some(password) = password {
        crate::mupdf_pages::protect(&mut options, password)?;
    }
    let out = crate::mupdf_pages::write(&doc, options)?;
    // Re-identify every invocation on each rewritten page, including the
    // new native dimensions, before the writer can publish any bytes.
    let mut reopened = PdfDocument::from_bytes(&out)?;
    if let Some(password) = password
        && !reopened.authenticate(password)?
    {
        return Err(Error::PasswordProtected);
    }
    for (index, wanted) in expected {
        let page = reopened.load_pdf_page(index as i32)?;
        let actual = replay::images(&page.to_display_list(false)?)?;
        if !actual.matches(&wanted) {
            return Err(mismatch());
        }
    }
    Ok(out)
}

/// Validate the actual staged bytes before publishing the new name.
pub(crate) fn validate(
    bytes: &[u8],
    pages: usize,
    password: Option<&str>,
) -> Result<Box<dyn crate::engine::Document>> {
    let engine = &crate::mupdf_engine::MupdfEngine;
    let doc = crate::worker::opened_whole(engine, bytes, password, pages)
        .filter(|_| pages > 0)
        .ok_or(Error::SavedUnreadable)?;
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
