//! Page operations, redaction and export with MuPDF.

use std::collections::{HashMap, HashSet};

use mupdf::pdf::{
    Encryption, InsertPdfOptions, InsertPosition, PageSelection, PdfAnnotationType, PdfDocument,
    PdfObject, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions, PdfRedactTextMethod,
    PdfWriteOptions, Permission,
};
use mupdf::{Buffer, Size as MupdfSize};

use crate::engine::{
    CropBox, DetachedField, Error, ExportOptions, FieldList, KeptObject, KeptObjects, Reduce,
    RemovedPage, Result,
};
use crate::geometry::{Rect, Size};
use crate::mupdf_annotations::Space;

mod copy_annots;
mod crop_redact;
mod ops;

pub(crate) use copy_annots::*;
pub(crate) use crop_redact::*;
pub(crate) use ops::*;

fn engine_error(error: mupdf::Error) -> Error {
    Error::Engine(error.to_string())
}

fn page_count(document: &PdfDocument) -> Result<usize> {
    document
        .page_count()
        .map(|count| count.max(0) as usize)
        .map_err(engine_error)
}

fn check_page(document: &PdfDocument, page: usize) -> Result<i32> {
    if page >= page_count(document)? {
        return Err(Error::PageOutOfRange(page));
    }
    Ok(page as i32)
}

/// The document's page labels, written out, to put back after MuPDF
/// adjusts them.
fn page_labels(document: &PdfDocument) -> Result<Option<String>> {
    let catalog = document.catalog().map_err(engine_error)?;
    let labels = catalog
        .get_dict("PageLabels")
        .map_err(engine_error)?
        .map(|labels| labels.resolve())
        .transpose()
        .map_err(engine_error)?
        .flatten();
    Ok(labels.map(|labels| labels.to_string()))
}

fn set_page_labels(document: &PdfDocument, labels: Option<&str>) -> Result<()> {
    let mut catalog = document.catalog().map_err(engine_error)?;
    match labels {
        Some(labels) => catalog
            .dict_put(
                "PageLabels",
                document.new_object_from_str(labels).map_err(engine_error)?,
            )
            .map_err(engine_error),
        None => catalog.dict_delete("PageLabels").map_err(engine_error),
    }
}

/// Runs a page tree change that MuPDF follows by shifting page label
/// ranges. In a document without labels it makes some up, numbering
/// pages from 1 again where one was inserted at the start; those go.
fn keeping_labels<T>(
    document: &mut PdfDocument,
    change: impl FnOnce(&mut PdfDocument) -> Result<T>,
) -> Result<T> {
    let before = page_labels(document)?;
    let result = change(document)?;
    if before.is_none() && page_labels(document)?.is_some() {
        set_page_labels(document, None)?;
    }
    Ok(result)
}

/// Options for a complete rewrite: nothing incremental, unused objects
/// dropped and duplicates merged.
fn rewrite_options() -> PdfWriteOptions {
    let mut options = PdfWriteOptions::default();
    options
        .set_incremental(false)
        .set_garbage_level(3)
        .set_compress(true)
        .set_compress_fonts(true)
        .set_compress_images(true)
        .set_encryption(Encryption::None);
    options
}

pub(crate) fn write(document: &PdfDocument, options: PdfWriteOptions) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    document
        .write_to_with_options(&mut bytes, options)
        .map_err(engine_error)?;
    Ok(bytes)
}

/// A copy ready for garbage collection. MuPDF drops unused objects
/// from the document it writes, and a page removed and kept for undo or
/// redo is one of them: written from the document itself, it
/// could not come back, or another object could take its number. The copy
/// keeps the document's protection when `keep_protection`, opened with
/// `password`.
pub(crate) fn clean_copy(
    document: &PdfDocument,
    keep_protection: bool,
    password: Option<&str>,
) -> Result<PdfDocument> {
    let mut plain = PdfWriteOptions::default();
    plain.set_encryption(if keep_protection {
        Encryption::Keep
    } else {
        Encryption::None
    });
    let bytes = write(document, plain)?;
    let mut copy = PdfDocument::from_bytes(&bytes).map_err(engine_error)?;
    if copy.needs_password().map_err(engine_error)?
        && !copy
            .authenticate(password.unwrap_or(""))
            .map_err(engine_error)?
    {
        return Err(Error::Engine(
            "could not open a copy of the document to write it".into(),
        ));
    }
    drop_orphans(&copy)?;
    Ok(copy)
}

/// Every object reachable from the trailer of `document`, each once, with
/// its number, visited in turn by `visit`.
fn walk_objects(
    document: &PdfDocument,
    visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<()> {
    walk_kept_objects(document, |_| true, visit)
}

fn walk_kept_objects(
    document: &PdfDocument,
    follow: impl Fn(i32) -> bool,
    mut visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<()> {
    let mut seen = HashSet::new();
    let mut stack = vec![(0, document.trailer().map_err(engine_error)?)];
    while let Some((number, object)) = stack.pop() {
        if number > 0 {
            visit(number, &object)?;
        }
        let mut values = vec![object];
        while let Some(value) = values.pop() {
            if value.is_indirect().map_err(engine_error)? {
                let target = value.as_indirect().map_err(engine_error)?;
                if target > 0
                    && follow(target)
                    && seen.insert(target)
                    && let Some(resolved) = value.resolve().map_err(engine_error)?
                {
                    stack.push((target, resolved));
                }
            } else if value.is_array().map_err(engine_error)? {
                for index in 0..value.len().map_err(engine_error)? {
                    if let Some(item) = value.get_array(index as i32).map_err(engine_error)? {
                        values.push(item);
                    }
                }
            } else if value.is_dict().map_err(engine_error)? {
                values.extend(
                    dict_entries(&value)?
                        .into_iter()
                        .filter_map(|(_, value)| value),
                );
            }
        }
    }
    Ok(())
}

/// In `document`, a copy about to be written whole: pages no longer in its
/// page tree that something still leads to (a bookmark, a link, the tags
/// for accessibility, a form field's widget) and their widgets are cut
/// loose, and form fields only on them go, so writing leaves
/// them all out. Older files that kept fields of removed pages are cleaned
/// the same way.
fn drop_orphans(document: &PdfDocument) -> Result<()> {
    let mut live_pages = HashSet::new();
    let mut live_widgets = HashSet::new();
    for index in 0..page_count(document)? {
        let page = document.find_page(index as i32).map_err(engine_error)?;
        live_pages.insert(page.as_indirect().unwrap_or(0));
        live_widgets.extend(page_widgets(&page)?);
    }
    let mut orphan_pages = HashSet::new();
    let mut widget_pages = Vec::new();
    walk_objects(document, |number, object| {
        if !live_pages.contains(&number)
            && object
                .get_dict("Type")
                .map_err(engine_error)?
                .and_then(|kind| kind.as_name().ok())
                .is_some_and(|name| name == b"Page")
        {
            orphan_pages.insert(number);
        }
        if is_widget(object)? && !live_widgets.contains(&number) {
            let page = object
                .get_dict("P")
                .map_err(engine_error)?
                .map_or(0, |page| page.as_indirect().unwrap_or(0));
            widget_pages.push((number, page));
        }
        Ok(())
    })?;
    if orphan_pages.is_empty() {
        return Ok(());
    }
    let mut orphans: HashSet<i32> = widget_pages
        .into_iter()
        .filter(|(_, page)| orphan_pages.contains(page))
        .map(|(widget, _)| widget)
        .collect();
    for &page in &orphan_pages {
        let page = document.new_indirect(page, 0).map_err(engine_error)?;
        orphans.extend(
            page_widgets(&page)?
                .into_iter()
                .filter(|widget| !live_widgets.contains(widget)),
        );
    }
    detach_fields(document, &orphans)?;
    orphans.extend(orphan_pages);
    // Whatever still leads to them lets go. Each is looked up again by
    // its number to change it: a handle kept from the walk can be one
    // MuPDF has since set aside, and a change to it would not be written.
    let mut holders = Vec::new();
    // A detached widget can still reach its parent through a deleted
    // page's outline. Cut only links from objects that will survive.
    // Rewriting a detached parent's Kids here would corrupt the copy
    // retained in memory for undo after saving.
    walk_kept_objects(
        document,
        |number| !orphans.contains(&number),
        |number, _| {
            holders.push(number);
            Ok(())
        },
    )?;
    for number in holders {
        if let Some(holder) = document
            .new_indirect(number, 0)
            .and_then(|reference| reference.resolve())
            .map_err(engine_error)?
        {
            cut_references(document, holder, &orphans, 0)?;
        }
    }
    cut_references(
        document,
        document.trailer().map_err(engine_error)?,
        &orphans,
        0,
    )?;
    Ok(())
}

/// Takes out of `value` (and the arrays and dictionaries written inside
/// it) every reference to an object in `orphans`.
fn cut_references(
    document: &PdfDocument,
    mut value: PdfObject,
    orphans: &HashSet<i32>,
    depth: u32,
) -> Result<()> {
    if depth > FIELD_DEPTH || value.is_indirect().map_err(engine_error)? {
        return Ok(());
    }
    let points_to_orphan = |item: &PdfObject| -> Result<bool> {
        Ok(item.is_indirect().map_err(engine_error)?
            && orphans.contains(&item.as_indirect().map_err(engine_error)?))
    };
    if value.is_array().map_err(engine_error)? {
        for index in 0..value.len().map_err(engine_error)? {
            let Some(item) = value.get_array(index as i32).map_err(engine_error)? else {
                continue;
            };
            if points_to_orphan(&item)? {
                value
                    .array_put(index as i32, document.new_null())
                    .map_err(engine_error)?;
            } else {
                cut_references(document, item, orphans, depth + 1)?;
            }
        }
    } else if value.is_dict().map_err(engine_error)? {
        let mut cut = Vec::new();
        let mut inner = Vec::new();
        for (key, item) in dict_entries(&value)? {
            let Some(item) = item else {
                continue;
            };
            if points_to_orphan(&item)? {
                cut.push(key.as_name().map_err(engine_error)?);
            } else {
                inner.push(item);
            }
        }
        for key in cut {
            value
                .dict_delete(String::from_utf8_lossy(&key).as_ref())
                .map_err(engine_error)?;
        }
        for item in inner {
            cut_references(document, item, orphans, depth + 1)?;
        }
    }
    Ok(())
}

/// The PDF `bytes` with only `pages`, from 0, in this order, a page as
/// often as it is named: the pages and copies of a printout.
pub fn select_pages(bytes: &[u8], pages: &[usize]) -> Result<Vec<u8>> {
    let document =
        PdfDocument::from_bytes(bytes).map_err(|error| Error::Open(error.to_string()))?;
    extract_pages(&document, pages)
}

/// The whole document as it is open, every edit included, as a new
/// document: everything its catalog and information dictionary reach is
/// copied across, with its pages, forms, layers and the settings for
/// which layers show; unprotected. `document` is only read.
pub(crate) fn copy_whole(document: &PdfDocument) -> Result<Vec<u8>> {
    let source = document.trailer().map_err(engine_error)?;
    let root = source
        .get_dict("Root")
        .map_err(engine_error)?
        .ok_or_else(|| Error::Engine("the document has no catalog".into()))?;
    let info = source.get_dict("Info").map_err(engine_error)?;
    let copy = PdfDocument::new();
    // One map for everything, so an object reached twice is copied once
    // and every reference to it (a layer named by a page and by the
    // layer settings, say) leads to that one copy.
    let mut map = copy.new_graft_map().map_err(engine_error)?;
    let root = map.graft_object(&root).map_err(engine_error)?;
    let info = info
        .map(|info| map.graft_object(&info))
        .transpose()
        .map_err(engine_error)?;
    drop(map);
    let mut trailer = copy.trailer().map_err(engine_error)?;
    trailer.dict_put("Root", root).map_err(engine_error)?;
    if let Some(info) = info {
        trailer.dict_put("Info", info).map_err(engine_error)?;
    }
    write(&copy, rewrite_options())
}

/// Whether the document has optional content, layers a viewer can show
/// or hide, with settings for which show.
pub(crate) fn has_layers(document: &PdfDocument) -> Result<bool> {
    Ok(document
        .catalog()
        .map_err(engine_error)?
        .get_dict("OCProperties")
        .map_err(engine_error)?
        .is_some())
}

/// What MuPDF copies of a page when it copies one into another
/// document: never anything that leads to other pages.
const PAGE_KEYS: [&str; 9] = [
    "Contents",
    "Resources",
    "MediaBox",
    "CropBox",
    "BleedBox",
    "TrimBox",
    "ArtBox",
    "Rotate",
    "UserUnit",
];

/// `pages` of a document with layers, in that order, a page as often as
/// it is named, copied as MuPDF copies pages but through one map, with
/// the layer settings through the same map: a layer a page or annotation
/// names is then the very layer the settings hide or show. MuPDF's own
/// page copying uses a map for each page, and leaves the settings behind,
/// so a layer hidden on screen would show.
fn extract_with_layers(document: &PdfDocument, pages: &[usize]) -> Result<Vec<u8>> {
    let mut extracted = PdfDocument::new();
    let mut map = extracted.new_graft_map().map_err(engine_error)?;
    for (to, &from) in pages.iter().enumerate() {
        let source = document.find_page(from as i32).map_err(engine_error)?;
        let mut page = extracted.new_dict().map_err(engine_error)?;
        page.dict_put("Type", PdfObject::new_name("Page").map_err(engine_error)?)
            .map_err(engine_error)?;
        for key in PAGE_KEYS {
            if let Some(value) = source.get_dict_inheritable(key).map_err(engine_error)? {
                page.dict_put(key, map.graft_object(&value).map_err(engine_error)?)
                    .map_err(engine_error)?;
            }
        }
        let page = extracted.add_object(&page).map_err(engine_error)?;
        extracted
            .insert_page(to as i32, &page)
            .map_err(engine_error)?;
    }
    if let Some(layers) = document
        .catalog()
        .map_err(engine_error)?
        .get_dict("OCProperties")
        .map_err(engine_error)?
    {
        let layers = map.graft_object(&layers).map_err(engine_error)?;
        extracted
            .catalog()
            .map_err(engine_error)?
            .dict_put("OCProperties", layers)
            .map_err(engine_error)?;
    }
    let pairs: Vec<(usize, usize)> = pages.iter().copied().zip(0..).collect();
    copy_annotations_mapped(&mut extracted, &mut map, document, &pairs, &|_| true)?;
    drop(map);
    write(&extracted, rewrite_options())
}

pub(crate) fn extract_pages(document: &PdfDocument, pages: &[usize]) -> Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(Error::NoPages);
    }
    for page in pages {
        check_page(document, *page)?;
    }
    if has_layers(document)? {
        return extract_with_layers(document, pages);
    }
    let mut extracted = PdfDocument::new();
    extracted
        .insert_pdf(
            document,
            InsertPdfOptions {
                source_pages: PageSelection::Pages(pages.to_vec()),
                ..InsertPdfOptions::default()
            },
        )
        .map_err(engine_error)?;
    let pairs: Vec<(usize, usize)> = pages.iter().copied().zip(0..).collect();
    copy_annotations(&mut extracted, document, &pairs, &|_| true)?;
    write(&extracted, rewrite_options())
}

/// The temporary working page is read immediately and discarded. Keep
/// its image stream uncompressed, leaving print and export sizes alone.
pub fn markup_document(width: u32, height: u32, pixels: &[u8], size: Size) -> Result<Vec<u8>> {
    let mut picture = PictureDocument::new();
    let pixmap = crate::mupdf_annotations::rgba_samples(width, height, pixels)?;
    picture.add_pixmap(pixmap, size, Rect::new(0.0, 0.0, size.width, size.height))?;
    write(&picture.document, PdfWriteOptions::default())
}

/// A PDF of one page of `size` points filled by `image`, for marking up
/// an image with the PDF tools.
pub fn image_document(image: &crate::engine::Bitmap, size: Size) -> Result<Vec<u8>> {
    image_page(image, size, (0.0, 0.0, size.width, size.height))
}

/// A PDF of one page of `size` points with `image` as large as fits,
/// centered, for adding an image to a document as a page.
pub fn image_page_document(image: &crate::engine::Bitmap, size: Size) -> Result<Vec<u8>> {
    let mut pdf = PictureDocument::new();
    pdf.add_fitted(image, size)?;
    pdf.finish()
}

/// A PDF of one page of `size` points with `image` drawn at `place`: its
/// left, bottom, width and height.
fn image_page(
    image: &crate::engine::Bitmap,
    size: Size,
    (left, bottom, width, height): (f32, f32, f32, f32),
) -> Result<Vec<u8>> {
    let mut document = PictureDocument::new();
    document.add(
        image,
        size,
        Rect::new(left, bottom, left + width, bottom + height),
    )?;
    document.finish()
}

/// A PDF made a page at a time, each page showing a picture, as a
/// printout of what is not a PDF.
pub struct PictureDocument {
    document: PdfDocument,
    pages: i32,
}

impl Default for PictureDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl PictureDocument {
    pub fn new() -> Self {
        Self {
            document: PdfDocument::new(),
            pages: 0,
        }
    }

    pub fn add_fitted(&mut self, image: &crate::engine::Bitmap, size: Size) -> Result<()> {
        let (width, height) = (image.width.max(1) as f32, image.height.max(1) as f32);
        let scale = (size.width / width).min(size.height / height);
        let (fitted_width, fitted_height) = (width * scale, height * scale);
        let x = (size.width - fitted_width) / 2.;
        let y = (size.height - fitted_height) / 2.;
        self.add(
            image,
            size,
            Rect::new(x, y, x + fitted_width, y + fitted_height),
        )
    }

    /// Adds a page of `size` points with `image` drawn in `place`, in
    /// points from the page's bottom left.
    pub fn add(&mut self, image: &crate::engine::Bitmap, size: Size, place: Rect) -> Result<()> {
        self.add_pixmap(crate::mupdf_annotations::rgba_pixmap(image)?, size, place)
    }

    fn add_pixmap(&mut self, pixmap: mupdf::Pixmap, size: Size, place: Rect) -> Result<()> {
        let document = &mut self.document;
        document
            .new_page(MupdfSize::new(size.width, size.height))
            .map_err(engine_error)?;
        let image = mupdf::Image::from_pixmap(&pixmap).map_err(engine_error)?;
        let image = document.add_image(&image).map_err(engine_error)?;
        let mut xobjects = document.new_dict().map_err(engine_error)?;
        xobjects.dict_put("Im", image).map_err(engine_error)?;
        let mut resources = document.new_dict().map_err(engine_error)?;
        resources
            .dict_put("XObject", xobjects)
            .map_err(engine_error)?;
        let (width, height) = (place.x1 - place.x0, place.y1 - place.y0);
        let contents = format!(
            "q {width} 0 0 {height} {} {} cm /Im Do Q",
            place.x0, place.y0
        );
        let contents = Buffer::from_bytes(contents.as_bytes()).map_err(engine_error)?;
        let contents = document
            .add_stream(&contents, None, false)
            .map_err(engine_error)?;
        let mut page = document.find_page(self.pages).map_err(engine_error)?;
        page.dict_put("Resources", resources)
            .map_err(engine_error)?;
        page.dict_put("Contents", contents).map_err(engine_error)?;
        self.pages += 1;
        Ok(())
    }

    /// The pages added, as a PDF file's bytes.
    pub fn finish(self) -> Result<Vec<u8>> {
        let mut options = PdfWriteOptions::default();
        options.set_compress(true).set_compress_images(true);
        let mut bytes = Vec::new();
        self.document
            .write_to_with_options(&mut bytes, options)
            .map_err(engine_error)?;
        Ok(bytes)
    }
}

pub(crate) fn export(document: &PdfDocument, options: &ExportOptions) -> Result<Vec<u8>> {
    let mut write_options = rewrite_options();
    if let Some(password) = options
        .password
        .as_deref()
        .filter(|password| !password.is_empty())
    {
        write_options
            .set_encryption(Encryption::Aes256)
            .set_owner_password(password)
            .set_user_password(password)
            .set_permissions(Permission::all());
    }
    // Reducing and choosing pages work on a copy, so the open document
    // keeps its images and pages.
    let copy = match &options.pages {
        Some(pages) => Some(extract_pages(document, pages)?),
        None if options.reduce.is_some() || options.flatten => {
            let mut copy_options = PdfWriteOptions::default();
            copy_options.set_encryption(Encryption::None);
            Some(write(document, copy_options)?)
        }
        None => None,
    };
    let Some(copy) = copy else {
        return write(&clean_copy(document, false, None)?, write_options);
    };
    let mut copy = PdfDocument::from_bytes(&copy).map_err(engine_error)?;
    drop_orphans(&copy)?;
    if options.flatten {
        flatten(&mut copy)?;
    }
    if let Some(reduce) = options.reduce {
        reduce_images(&copy, reduce)?;
    }
    write(&copy, write_options)
}

/// Draws every annotation and form field into its page's content and
/// removes it, after taking out redaction marks not yet applied.
fn flatten(document: &mut PdfDocument) -> Result<()> {
    for index in 0..page_count(document)? {
        let mut page = document.load_pdf_page(index as i32).map_err(engine_error)?;
        let marks: Vec<_> = page
            .annotations()
            .filter(|annot| annot.r#type().ok() == Some(PdfAnnotationType::Redact))
            .collect();
        for mark in marks {
            page.delete_annotation(mark).map_err(engine_error)?;
        }
    }
    document.bake(true, true).map_err(engine_error)?;
    // The fields are drawn now; the form would only list empty entries.
    let mut catalog = document.catalog().map_err(engine_error)?;
    catalog.dict_delete("AcroForm").map_err(engine_error)
}

fn name(object: &PdfObject, key: &str) -> Option<Vec<u8>> {
    let value = object.get_dict(key).ok()??;
    if value.is_name().ok()? {
        return value.as_name().ok();
    }
    // A filter array with one entry.
    if value.is_array().ok()? && value.len().ok()? == 1 {
        return value.get_array(0).ok()??.as_name().ok();
    }
    None
}

/// Color components of an image's color space, for the ones prev can
/// write as JPEG: gray and RGB, device or ICC based.
fn components(image: &PdfObject) -> Option<u8> {
    let space = image.get_dict("ColorSpace").ok()??;
    if space.is_name().ok()? {
        return match space.as_name().ok()?.as_slice() {
            b"DeviceGray" | b"G" => Some(1),
            b"DeviceRGB" | b"RGB" => Some(3),
            _ => None,
        };
    }
    if space.is_array().ok()? && space.len().ok()? == 2 {
        let family = space.get_array(0).ok()??.as_name().ok()?;
        let stream = space.get_array(1).ok()??;
        if family == b"ICCBased" {
            return match stream.get_dict("N").ok()??.as_int().ok()? {
                1 => Some(1),
                3 => Some(3),
                _ => None,
            };
        }
    }
    None
}

/// The image's pixels, 8 bits per component, when prev can recompress it.
fn image_pixels(image: &PdfObject, width: u32, height: u32, components: u8) -> Option<Vec<u8>> {
    let bits = image.get_dict("BitsPerComponent").ok()??.as_int().ok()?;
    if bits != 8 {
        return None;
    }
    let length = width as usize * height as usize * components as usize;
    match name(image, "Filter").as_deref() {
        Some(b"DCTDecode") => {
            let raw = image.read_raw_stream().ok()?;
            let decoded =
                image::load_from_memory_with_format(&raw, image::ImageFormat::Jpeg).ok()?;
            let pixels = match components {
                1 => decoded.into_luma8().into_raw(),
                _ => decoded.into_rgb8().into_raw(),
            };
            (pixels.len() == length).then_some(pixels)
        }
        Some(b"FlateDecode") | None => {
            let pixels = image.read_stream().ok()?;
            (pixels.len() >= length).then(|| pixels[..length].to_vec())
        }
        _ => None,
    }
}

/// Makes one image smaller, in place, so every page using it gains.
/// Returns whether it changed.
fn reduce_image(image: &mut PdfObject, max_side: f32, quality: u8) -> Result<bool> {
    let int = |key: &str| {
        image
            .get_dict(key)
            .ok()
            .flatten()
            .and_then(|value| value.as_int().ok())
    };
    let (Some(width), Some(height)) = (int("Width"), int("Height")) else {
        return Ok(false);
    };
    let (width, height) = (width.max(0) as u32, height.max(0) as u32);
    // Stencil masks, color key masks and decode arrays do not survive
    // JPEG; small images gain nothing.
    let unsuitable = image
        .get_dict("ImageMask")
        .ok()
        .flatten()
        .is_some_and(|mask| mask.as_bool().unwrap_or(false))
        || image
            .get_dict("Mask")
            .ok()
            .flatten()
            .is_some_and(|mask| mask.is_array().unwrap_or(false))
        || image.get_dict("Decode").ok().flatten().is_some()
        || (width as u64 * height as u64) < 64 * 64;
    let Some(components) = components(image).filter(|_| !unsuitable) else {
        return Ok(false);
    };
    let is_jpeg = name(image, "Filter").as_deref() == Some(b"DCTDecode");
    let scale = (max_side / width.max(height) as f32).min(1.0);
    if is_jpeg && scale > 0.9 {
        return Ok(false);
    }
    let Some(pixels) = image_pixels(image, width, height, components) else {
        return Ok(false);
    };
    let new_width = ((width as f32 * scale).round() as u32).max(1);
    let new_height = ((height as f32 * scale).round() as u32).max(1);
    let filter = image::imageops::FilterType::Triangle;
    let (pixels, color) = if components == 1 {
        let gray = image::GrayImage::from_raw(width, height, pixels)
            .ok_or_else(|| Error::Engine("image size mismatch".into()))?;
        let gray = if scale < 1.0 {
            image::imageops::resize(&gray, new_width, new_height, filter)
        } else {
            gray
        };
        (gray.into_raw(), image::ExtendedColorType::L8)
    } else {
        let rgb = image::RgbImage::from_raw(width, height, pixels)
            .ok_or_else(|| Error::Engine("image size mismatch".into()))?;
        let rgb = if scale < 1.0 {
            image::imageops::resize(&rgb, new_width, new_height, filter)
        } else {
            rgb
        };
        (rgb.into_raw(), image::ExtendedColorType::Rgb8)
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(1, 100))
        .encode(&pixels, new_width, new_height, color)
        .map_err(|error| Error::Engine(error.to_string()))?;
    let before = image.read_raw_stream().map_or(usize::MAX, |raw| raw.len());
    if jpeg.len() as f32 > before as f32 * 0.9 {
        return Ok(false);
    }
    image
        .write_raw_stream_buffer(&Buffer::from_bytes(&jpeg).map_err(engine_error)?)
        .map_err(engine_error)?;
    let document = image
        .document()
        .ok_or_else(|| Error::Engine("image has no document".into()))?;
    image
        .dict_put(
            "Filter",
            document.new_name("DCTDecode").map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    image.dict_delete("DecodeParms").map_err(engine_error)?;
    for (key, value) in [("Width", new_width), ("Height", new_height)] {
        image
            .dict_put(key, document.new_int(value as i32).map_err(engine_error)?)
            .map_err(engine_error)?;
    }
    image
        .dict_put(
            "BitsPerComponent",
            document.new_int(8).map_err(engine_error)?,
        )
        .map_err(engine_error)?;
    Ok(true)
}

/// Downsamples and recompresses the images on every page. An image's
/// size limit comes from the largest page using it: its longer side may
/// have `dpi` pixels per inch of the page's longer side.
pub(crate) fn reduce_images(document: &PdfDocument, reduce: Reduce) -> Result<usize> {
    let mut seen = HashSet::new();
    let mut reduced = 0;
    for index in 0..page_count(document)? {
        let page = document.load_pdf_page(index as i32).map_err(engine_error)?;
        let bounds = page.bounds().map_err(engine_error)?;
        let max_side = bounds.width().max(bounds.height()) / 72.0 * reduce.dpi;
        for info in page.images().map_err(engine_error)? {
            if !seen.insert(info.xref) {
                continue;
            }
            // The reference, so stream writes find the object's number.
            let mut image = document.new_indirect(info.xref, 0).map_err(engine_error)?;
            if reduce_image(&mut image, max_side, reduce.quality)? {
                reduced += 1;
            }
        }
    }
    Ok(reduced)
}
