//! Page operations, redaction and export with MuPDF.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};

use mupdf::Buffer;
use mupdf::pdf::{
    Encryption, PdfAnnotationType, PdfDocument, PdfGraftMap, PdfObject, PdfRedactImageMethod,
    PdfRedactLineArtMethod, PdfRedactOptions, PdfRedactTextMethod, PdfWriteOptions, Permission,
    WidgetType,
};

use crate::engine::{
    CropBox, Cut, DetachedField, Error, ExportOptions, FieldList, Gone, KeptObject, KeptObjects,
    Marks, Reduce, RemovedPage, Result, Step,
};
use crate::geometry::{Rect, Size};
use crate::mupdf_annotations::Space;
use crate::mupdf_engine::{dictionary_rect, user_unit};

mod copy_annots;
mod crop_redact;
mod labels;
mod layers;
mod mark_tags;
mod merge;
mod ops;
mod removed;
mod shrink;
mod whole;

pub(crate) use copy_annots::*;
pub(crate) use crop_redact::*;
use labels::{keeping_labels, page_labels, set_page_labels};
pub(crate) use layers::has_hidden_layers;
pub(crate) use mark_tags::{retag, untag};
pub(crate) use ops::*;
pub(crate) use removed::name_pages;
use removed::{Trail, drop_orphans, name_page};
pub(crate) use whole::copy_whole;
use whole::graft_whole;

pub(crate) fn page_places(document: &PdfDocument) -> Result<Vec<(i32, i32)>> {
    (0..page_count(document)?)
        .map(|index| {
            let page = document.find_page(index as i32)?;
            let turn = page.get_dict_inheritable("Rotate")?;
            let turn = turn.and_then(|turn| turn.as_int().ok()).unwrap_or(0);
            Ok((page.as_indirect()?, turn))
        })
        .collect()
}

fn page_count(document: &PdfDocument) -> Result<usize> {
    document
        .page_count()
        .map(|count| count.max(0) as usize)
        .map_err(Error::from)
}

pub(crate) fn check_page(document: &PdfDocument, page: usize) -> Result<i32> {
    if page >= page_count(document)? {
        return Err(Error::PageOutOfRange(page));
    }
    Ok(page as i32)
}

/// Options for a complete rewrite: nothing incremental, unused objects
/// dropped. [`rewrite`] also merges equal ones.
fn rewrite_options() -> PdfWriteOptions {
    let mut options = PdfWriteOptions::default();
    options
        .set_incremental(false)
        .set_garbage_level(2)
        .set_compress(true)
        .set_compress_fonts(true)
        .set_compress_images(true)
        .set_encryption(Encryption::None);
    options
}

pub(crate) fn write(document: &PdfDocument, options: PdfWriteOptions) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    document.write_to_with_options(&mut bytes, options)?;
    Ok(bytes)
}

/// Writes `copy`, a document nothing else uses, whole, with equal objects
/// merged.
fn rewrite(copy: &PdfDocument, options: PdfWriteOptions) -> Result<Vec<u8>> {
    merge::merge_equal_objects(copy)?;
    write(copy, options)
}

/// A copy ready for garbage collection. MuPDF drops unused objects
/// from the document it writes, and a page removed and kept for undo or
/// redo is one of them: written from the document itself, it
/// could not come back, or another object could take its number. The copy
/// keeps the document's protection when `keep_protection`, opened with
/// `password`. With it come the numbers of the objects in use, and what was cut
/// from them since only the pages in `gone` used it.
pub(crate) fn clean_copy(
    document: &PdfDocument,
    keep_protection: bool,
    password: Option<&str>,
    gone: &[Gone],
) -> Result<(PdfDocument, HashSet<i32>, Vec<Cut>)> {
    let mut plain = PdfWriteOptions::default();
    plain.set_encryption(if keep_protection {
        Encryption::Keep
    } else {
        Encryption::None
    });
    let bytes = write(document, plain)?;
    let mut copy = PdfDocument::from_bytes(&bytes)?;
    if copy.needs_password()? && !copy.authenticate(password.unwrap_or(""))? {
        return Err(Error::Engine(
            "could not open a copy of the document to write it".into(),
        ));
    }
    let (reachable, cuts) = drop_orphans(&copy, gone, false)?;
    Ok((copy, reachable, cuts))
}

/// Every object reachable from the trailer of `document`, each once, with
/// its number, visited in turn by `visit`. Returns the numbers.
fn walk_objects(
    document: &PdfDocument,
    visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<HashSet<i32>> {
    walk_kept_objects(document, |_| true, visit)
}

fn walk_kept_objects(
    document: &PdfDocument,
    follow: impl Fn(i32) -> bool,
    mut visit: impl FnMut(i32, &PdfObject) -> Result<()>,
) -> Result<HashSet<i32>> {
    let mut seen = HashSet::new();
    let mut stack = vec![(0, document.trailer()?)];
    while let Some((number, object)) = stack.pop() {
        if number > 0 {
            visit(number, &object)?;
        }
        let mut values = vec![object];
        while let Some(value) = values.pop() {
            if value.is_indirect()? {
                let target = value.as_indirect()?;
                if target > 0
                    && follow(target)
                    && !seen.contains(&target)
                    && let Some(resolved) = value.resolve()?
                {
                    seen.insert(target);
                    stack.push((target, resolved));
                }
            } else if value.is_array()? {
                for index in 0..value.len()? {
                    if let Some(item) = value.get_array(index as i32)? {
                        values.push(item);
                    }
                }
            } else if value.is_dict()? {
                values.extend(
                    dict_entries(&value)?
                        .into_iter()
                        .filter_map(|(_, value)| value),
                );
            }
        }
    }
    Ok(seen)
}

/// Whatever still leads to the objects numbered `orphans` lets go of them, so
/// that writing `document` leaves them out. Returns what was cut.
fn let_go(document: &PdfDocument, orphans: &HashSet<i32>) -> Result<Vec<Cut>> {
    hand_over(document, orphans, |_| 0)
}

/// [`let_go`] of `orphans`, each for what `to` says, or for nothing if that is 0.
fn hand_over(
    document: &PdfDocument,
    orphans: &HashSet<i32>,
    to: impl Fn(i32) -> i32,
) -> Result<Vec<Cut>> {
    // Each holder is looked up again by its number to change it: a handle
    // kept from the walk can be one MuPDF has since set aside, and a change
    // to it would not be written.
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
    let cut = |number| {
        if orphans.contains(&number) {
            to(number)
        } else {
            number
        }
    };
    let mut trail = Trail::default();
    for number in holders {
        if let Some(holder) = document.new_indirect(number, 0)?.resolve()? {
            trail.holder = number;
            redirect(document, holder, &cut, 0, &mut trail)?;
        }
    }
    trail.holder = 0;
    redirect(document, document.trailer()?, &cut, 0, &mut trail)?;
    Ok(trail.cuts)
}

/// Points every reference in `value` (and the arrays and dictionaries
/// written inside it) to where `to` says its object now is; 0 takes the
/// reference out, noted in `trail`.
fn redirect(
    document: &PdfDocument,
    mut value: PdfObject,
    to: &impl Fn(i32) -> i32,
    depth: u32,
    trail: &mut Trail,
) -> Result<()> {
    if depth > FIELD_DEPTH || value.is_indirect()? {
        return Ok(());
    }
    let moved = |item: &PdfObject| -> Result<Option<i32>> {
        if !item.is_indirect()? {
            return Ok(None);
        }
        let number = item.as_indirect()?;
        Ok(Some(to(number)).filter(|now| *now != number))
    };
    if value.is_array()? {
        for index in 0..value.len()? {
            let index = index as i32;
            let Some(item) = value.get_array(index)? else {
                continue;
            };
            match moved(&item)? {
                Some(0) => {
                    trail.cut(Step::Index(index), &item, vec![item.as_indirect()?])?;
                    value.array_put(index, document.new_null())?
                }
                Some(now) => value.array_put(index, document.new_indirect(now, 0)?)?,
                None => {
                    trail.path.push(Step::Index(index));
                    redirect(document, item, to, depth + 1, trail)?;
                    trail.path.pop();
                }
            }
        }
    } else if value.is_dict()? {
        for (key, item) in dict_entries(&value)? {
            let Some(item) = item else {
                continue;
            };
            match moved(&item)? {
                Some(0) => {
                    // The number of marked content in a form that is gone would
                    // be taken for one of the page.
                    let gone = item.as_indirect()?;
                    if key == b"Stm"
                        && let Some(mark) = value.get_dict("MCID")?
                    {
                        trail.cut(Step::Key(b"MCID".to_vec()), &mark, vec![gone])?;
                        value.dict_delete("MCID")?;
                    }
                    value.dict_delete(key.as_slice())?;
                    trail.cut(Step::Key(key), &item, vec![gone])?
                }
                Some(now) => value.dict_put(key, document.new_indirect(now, 0)?)?,
                None => {
                    trail.path.push(Step::Key(key));
                    redirect(document, item, to, depth + 1, trail)?;
                    trail.path.pop();
                }
            }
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

/// Whether the document has optional content, layers a viewer can show
/// or hide, with settings for which show.
pub(crate) fn has_layers(document: &PdfDocument) -> Result<bool> {
    Ok(document.catalog()?.get_dict("OCProperties")?.is_some())
}

/// What a copy of a page in another document takes of it: never anything
/// that leads to other pages.
const PAGE_KEYS: [&str; 10] = [
    "Contents",
    "Resources",
    "Group",
    "MediaBox",
    "CropBox",
    "BleedBox",
    "TrimBox",
    "ArtBox",
    "Rotate",
    "UserUnit",
];

/// Copies pages of `source` into `document` with the annotations `keep`
/// accepts; `pairs` are a page there and the place its copy takes here.
/// Everything goes through one `map`, so what pages share (a font, a
/// picture, a layer) is copied once. MuPDF's own page copying uses a map for
/// each page, which writes a textbook's fonts again for every page.
fn copy_pages(
    document: &mut PdfDocument,
    map: &mut PdfGraftMap,
    source: &PdfDocument,
    pairs: &[(usize, usize)],
    keys: &[&str],
    keep: &dyn Fn(&PdfObject) -> bool,
) -> Result<()> {
    for &(from, to) in pairs {
        let original = source.find_page(from as i32)?;
        let mut page = document.new_dict()?;
        page.dict_put("Type", PdfObject::new_name("Page")?)?;
        for &key in keys {
            if let Some(value) = original.get_dict_inheritable(key)? {
                page.dict_put(key, map.graft_object(&value)?)?;
            }
        }
        let page = document.add_object(&page)?;
        document.insert_page(to as i32, &page)?;
    }
    copy_annotations(document, map, source, pairs, keep)
}

/// `pages` of a document as a new one, in that order, a page as often as it
/// is named, with the settings for which layers show and only what they use.
pub(crate) fn extract_pages(document: &PdfDocument, pages: &[usize]) -> Result<Vec<u8>> {
    let copy = extract_pages_doc(document, pages)?;
    Drawn::keep_used(&copy)?;
    rewrite(&copy, rewrite_options())
}

fn extract_pages_doc(document: &PdfDocument, pages: &[usize]) -> Result<PdfDocument> {
    if pages.is_empty() {
        return Err(Error::NoPages);
    }
    for page in pages {
        check_page(document, *page)?;
    }
    let mut extracted = PdfDocument::new()?;
    let mut map = extracted.new_graft_map()?;
    let pairs: Vec<(usize, usize)> = pages.iter().copied().zip(0..).collect();
    copy_pages(
        &mut extracted,
        &mut map,
        document,
        &pairs,
        &PAGE_KEYS,
        &|_| true,
    )?;
    // Through the same map, a layer a page or annotation names is the very
    // layer these hide or show.
    if let Some(layers) = document.catalog()?.get_dict("OCProperties")? {
        let layers = map.graft_object(&layers)?;
        extracted.catalog()?.dict_put("OCProperties", layers)?;
    }
    // Pages that a button leads to came along. One that does not say it is a
    // page would stay. A stream is a drawing, whatever size it gives.
    let mut nameless = Vec::new();
    walk_objects(&extracted, |number, object| {
        if object.get_dict("Type")?.is_none()
            && matches!(object.get_dict_inheritable("MediaBox"), Ok(Some(_)))
            && !extracted.new_indirect(number, 0)?.is_stream()?
        {
            nameless.push(number);
        }
        Ok(())
    })?;
    for number in nameless {
        name_page(&mut extracted.new_indirect(number, 0)?)?;
    }
    drop_orphans(&extracted, &[], true)?;
    Ok(extracted)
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
    let mut document = PictureDocument::new();
    document.add(image, size, Rect::new(0.0, 0.0, size.width, size.height))?;
    document.finish()
}

/// A PDF of one page of `size` points with `image` as large as fits,
/// centered, for adding an image to a document as a page.
pub fn image_page_document(image: &crate::engine::Bitmap, size: Size) -> Result<Vec<u8>> {
    let mut pdf = PictureDocument::new();
    pdf.add_fitted(image, size)?;
    pdf.finish()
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
            document: PdfDocument::new().expect("memory for an empty PDF"),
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
        document.new_page_at(-1, size.width, size.height)?;
        let image = mupdf::Image::from_pixmap(&pixmap)?;
        let image = document.add_image(&image)?;
        let mut xobjects = document.new_dict()?;
        xobjects.dict_put("Im", image)?;
        let mut resources = document.new_dict()?;
        resources.dict_put("XObject", xobjects)?;
        let (width, height) = (place.x1 - place.x0, place.y1 - place.y0);
        let contents = format!(
            "q {width} 0 0 {height} {} {} cm /Im Do Q",
            place.x0, place.y0
        );
        let contents = Buffer::from_bytes(contents.as_bytes())?;
        let contents = document.add_stream(&contents, None, false)?;
        let mut page = document.find_page(self.pages)?;
        page.dict_put("Resources", resources)?;
        page.dict_put("Contents", contents)?;
        self.pages += 1;
        Ok(())
    }

    /// The pages added, as a PDF file's bytes.
    pub fn finish(self) -> Result<Vec<u8>> {
        let mut options = PdfWriteOptions::default();
        options.set_compress(true).set_compress_images(true);
        write(&self.document, options)
    }
}

/// Writes with `password`, which then opens the file and allows everything.
/// A PDF has room for 127 bytes of it.
pub(crate) fn protect(options: &mut PdfWriteOptions, password: &str) -> Result<()> {
    if password.is_empty() {
        return Err(Error::Engine("enter a password to protect the PDF".into()));
    }
    if password.contains('\0') {
        return Err(Error::Engine(
            "the password cannot contain a null character".into(),
        ));
    }
    if password.len() > 127 {
        return Err(Error::Engine(
            "the password is too long for a PDF; use a shorter one".into(),
        ));
    }
    options
        .set_encryption(Encryption::Aes256)
        .set_owner_password(password)
        .set_user_password(password)
        .set_permissions(Permission::all());
    Ok(())
}

pub(crate) fn export(
    document: &PdfDocument,
    options: &ExportOptions,
    gone: &[Gone],
) -> Result<Vec<u8>> {
    let mut write_options = rewrite_options();
    if let Some(password) = options
        .password
        .as_deref()
        .filter(|password| !password.is_empty())
    {
        protect(&mut write_options, password)?;
    }
    // From a copy, so the open document keeps its images and pages.
    let mut copy = match &options.pages {
        Some(pages) => extract_pages_doc(document, pages)?,
        None if is_signed(document)? || document.trailer()?.get_dict("Encrypt")?.is_some() => {
            // Graft once. Even a plain write from the live document can
            // disturb its incremental save state.
            graft_whole(document, gone)?
        }
        None => clean_copy(document, false, None, gone)?.0,
    };
    match options.marks {
        Marks::Keep => {}
        Marks::Flatten => flatten(&mut copy)?,
        Marks::Remove => remove_marks(&copy)?,
    }
    if options.pages.is_some() {
        Drawn::keep_used(&copy)?;
    }
    if let Some(reduce) = options.reduce {
        reduce_images(&copy, reduce)?;
    }
    rewrite(&copy, write_options)
}

/// Draws every annotation and form field into its page's content and
/// removes it, after taking out redaction marks not yet applied.
fn flatten(document: &mut PdfDocument) -> Result<()> {
    for index in 0..page_count(document)? {
        let mut page = document.load_pdf_page(index as i32)?;
        let marks: Vec<_> = page
            .annotations()
            .filter(|annot| annot.r#type().ok() == Some(PdfAnnotationType::Redact))
            .collect();
        for mark in marks {
            page.delete_annotation(mark)?;
        }
    }
    draw_asking_fields(document)?;
    document.bake(true, true)?;
    // The fields are drawn now; the form would only list empty entries.
    let mut catalog = document.catalog()?;
    catalog.dict_delete("AcroForm").map_err(Error::from)
}

/// Draws the answers of a form that asks its reader to, as the page shows them:
/// the pictures in the file can be empty or old. The first edit does the same.
/// A list keeps its picture: MuPDF would not show which entry is chosen.
fn draw_asking_fields(document: &PdfDocument) -> Result<()> {
    let form = document.catalog()?.get_dict("AcroForm")?;
    let asks = form.and_then(|form| form.get_dict("NeedAppearances").ok().flatten());
    if !asks.is_some_and(|asks| asks.as_bool().unwrap_or(false)) {
        return Ok(());
    }
    for index in 0..page_count(document)? {
        for mut widget in document.load_pdf_page(index as i32)?.widgets() {
            if matches!(
                widget.r#type()?,
                WidgetType::Checkbox | WidgetType::RadioButton
            ) {
                widget.request_appearance()?;
                widget.update()?;
            }
        }
    }
    let first = document.load_pdf_page(0)?;
    crate::mupdf_annotations::refresh_fields(document, &first, &[], &[], &mut false)
}

/// The annotations that are part of a page rather than marks on it. Any
/// other kind is taken for a mark, so that none is sent by oversight.
const PAGE_ANNOTATIONS: [&[u8]; 9] = [
    b"Link",
    b"Widget",
    b"Screen",
    b"Movie",
    b"RichMedia",
    b"3D",
    b"PrinterMark",
    b"TrapNet",
    b"Watermark",
];

/// Takes every mark off the pages of `document`, a copy about to be written
/// whole. The page's own list is read, not MuPDF's, which passes over some
/// marks it does not show.
fn remove_marks(document: &PdfDocument) -> Result<()> {
    let mut marks = HashSet::new();
    for index in 0..page_count(document)? {
        let mut page = document.find_page(index as i32)?;
        let Some(annotations) = page.get_dict("Annots")? else {
            continue;
        };
        if !annotations.is_array()? {
            continue;
        }
        let mut kept = document.new_array()?;
        for index in 0..annotations.len()? {
            let Some(annotation) = annotations.get_array(index as i32)? else {
                continue;
            };
            let kind = name(&annotation, "Subtype");
            if kind.is_some_and(|kind| PAGE_ANNOTATIONS.contains(&&*kind)) {
                kept.array_push(annotation)?;
            } else if annotation.is_indirect()? {
                marks.insert(annotation.as_indirect()?);
            }
        }
        if kept.len()? == 0 {
            page.dict_delete("Annots")?;
        } else {
            page.dict_put("Annots", kept)?;
        }
    }
    // The tags for accessibility lead to marks too, some to one that is on no
    // page any more, and repeat their words. All of it would stay in the file.
    walk_objects(document, |number, object| {
        if object.get_dict("Rect")?.is_some()
            && name(object, "Subtype").is_some_and(|kind| !PAGE_ANNOTATIONS.contains(&&*kind))
        {
            marks.insert(number);
        }
        Ok(())
    })?;
    forget_tags(document, &marks, false)?;
    let_go(document, &marks).map(drop)
}

pub(crate) fn name(object: &PdfObject, key: &str) -> Option<Vec<u8>> {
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
fn image_pixels(
    image: &PdfObject,
    width: u32,
    height: u32,
    components: u8,
) -> Option<(Vec<u8>, Option<usize>)> {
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
            (pixels.len() == length).then_some((pixels, Some(raw.len())))
        }
        Some(b"FlateDecode") | None => {
            let pixels = image.read_stream().ok()?;
            (pixels.len() >= length).then(|| (pixels[..length].to_vec(), None))
        }
        _ => None,
    }
}

/// Makes one image smaller, in place, so every page using it gains.
fn reduce_image(image: &mut PdfObject, max_side: f32, quality: u8) -> Result<()> {
    let int = |key: &str| {
        image
            .get_dict(key)
            .ok()
            .flatten()
            .and_then(|value| value.as_int().ok())
    };
    let (Some(width), Some(height)) = (int("Width"), int("Height")) else {
        return Ok(());
    };
    let (width, height) = (width.max(0) as u32, height.max(0) as u32);
    // Stencil masks, color key masks and decode arrays do not survive
    // JPEG, nor do colors blended with a matte, which also has to keep the
    // size of its mask; small images gain nothing.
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
        || image
            .get_dict("SMask")
            .ok()
            .flatten()
            .is_some_and(|mask| mask.get_dict("Matte").ok().flatten().is_some())
        || (width as u64 * height as u64) < 64 * 64;
    let Some(components) = components(image).filter(|_| !unsuitable) else {
        return Ok(());
    };
    let is_jpeg = name(image, "Filter").as_deref() == Some(b"DCTDecode");
    let scale = (max_side / width.max(height) as f32).min(1.0);
    if is_jpeg && scale > 0.9 {
        return Ok(());
    }
    let Some((pixels, raw_len)) = image_pixels(image, width, height, components) else {
        return Ok(());
    };
    let new_width = ((width as f32 * scale).round() as u32).max(1);
    let new_height = ((height as f32 * scale).round() as u32).max(1);
    let pixels = if scale < 1.0 {
        shrink::shrink(
            &pixels,
            [width, height],
            [new_width, new_height],
            components,
        )?
    } else {
        pixels
    };
    let color = if components == 1 {
        image::ExtendedColorType::L8
    } else {
        image::ExtendedColorType::Rgb8
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(1, 100))
        .encode(&pixels, new_width, new_height, color)
        .map_err(|error| Error::Engine(error.to_string()))?;
    let before =
        raw_len.unwrap_or_else(|| image.read_raw_stream().map_or(usize::MAX, |raw| raw.len()));
    if jpeg.len() as f32 > before as f32 * 0.9 {
        return Ok(());
    }
    image.write_raw_stream_buffer(&Buffer::from_bytes(&jpeg)?)?;
    let document = image
        .document()
        .ok_or_else(|| Error::Engine("image has no document".into()))?;
    image.dict_put("Filter", document.new_name("DCTDecode")?)?;
    image.dict_delete("DecodeParms")?;
    for (key, value) in [("Width", new_width), ("Height", new_height)] {
        image.dict_put(key, document.new_int(value as i32)?)?;
    }
    image.dict_put("BitsPerComponent", document.new_int(8)?)?;
    Ok(())
}

/// The longer side of the sheet of `page` in points. A crop hides part of the
/// sheet, but a picture still spans all of it.
fn longer_side(page: &mupdf::pdf::PdfPage) -> Result<f32> {
    let shown = page.bounds()?;
    let object = page.object();
    let sheet = dictionary_rect(&object, "MediaBox").map_or(0., |sheet| {
        sheet.width().max(sheet.height()) * user_unit(&object)
    });
    Ok(shown.width().max(shown.height()).max(sheet))
}

/// The numbers of the pictures in the resources of `page` and of the forms in
/// them that are not in `seen` yet.
fn pictures(page: &PdfObject, seen: &mut HashSet<i32>) -> Result<Vec<i32>> {
    let mut pictures = Vec::new();
    let mut lists = vec![page.get_dict_inheritable("Resources")?];
    while let Some(list) = lists.pop() {
        let Some(named) = list.map(|list| list.get_dict("XObject")).transpose()? else {
            continue;
        };
        let Some(named) = named.filter(|named| named.is_dict().unwrap_or(false)) else {
            continue;
        };
        if named.is_indirect()? && !seen.insert(named.as_indirect()?) {
            continue;
        }
        for (_, entry) in dict_entries(&named)? {
            let Some(entry) = entry.filter(|entry| entry.is_indirect().unwrap_or(false)) else {
                continue;
            };
            let number = entry.as_indirect()?;
            if !seen.insert(number) {
                continue;
            }
            match name(&entry, "Subtype").as_deref() {
                Some(b"Image") => pictures.push(number),
                Some(b"Form") => lists.push(entry.get_dict("Resources")?),
                _ => {}
            }
        }
    }
    Ok(pictures)
}

/// Downsamples and recompresses the images on every page and in its forms. An
/// image's size limit comes from the largest page using it: its longer side may
/// have `dpi` pixels per inch of the page's longer side.
fn reduce_images(document: &PdfDocument, reduce: Reduce) -> Result<()> {
    let mut pages = Vec::new();
    for index in 0..page_count(document)? {
        let page = document.load_pdf_page(index as i32)?;
        pages.push((longer_side(&page)?, page.object()));
    }
    pages.sort_by(|(one, _), (other, _)| other.total_cmp(one));
    let mut seen = HashSet::new();
    for (side, page) in pages {
        for number in pictures(&page, &mut seen)? {
            // The reference, so stream writes find the object's number.
            let mut image = document.new_indirect(number, 0)?;
            reduce_image(&mut image, side / 72.0 * reduce.dpi, reduce.quality)?;
        }
    }
    Ok(())
}

#[test]
fn invalid_pdf_passwords_explain_which_rule_failed() {
    for (password, reason) in [
        ("", "enter a password"),
        ("a\0b", "null character"),
        (&"é".repeat(64), "too long"),
    ] {
        let error = protect(&mut PdfWriteOptions::default(), password).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
    assert!(protect(&mut PdfWriteOptions::default(), &"a".repeat(127)).is_ok());
}
