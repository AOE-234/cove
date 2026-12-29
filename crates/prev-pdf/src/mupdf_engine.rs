//! `Engine` implementation backed by MuPDF.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use mupdf::pdf::{PdfDocument, PdfObject};
use mupdf::{Colorspace, Device, DisplayList, IRect, Matrix, MetadataName, Pixmap};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    Bitmap, ContentsPage, CropBox, Document, Engine, Error, ExportOptions, KeptObjects, Lifted,
    Link, LinkTarget, Metadata, OutlineItem, PageDisplay, RedactionCheck, RemovedPage, Result,
};
use crate::geometry::{PixelRect, Point, Quad, Rect, Size};
use crate::mupdf_visibility::Visibility;
use crate::text::{TextChar, TextLayout, TextLine};
use crate::worker::FileStamp;
use crate::{mupdf_annotations, mupdf_pages};

mod offset;
mod photo;
use offset::{offset_quad, offset_rect};
pub use photo::{PhotoEngine, ScreenColours};

pub struct MupdfEngine;

impl Engine for MupdfEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>> {
        self.open_with_stamp(path).map(|(document, _)| document)
    }

    fn open_with_stamp(&self, path: &Path) -> Result<(Box<dyn Document>, Option<FileStamp>)> {
        let (document, stamp) = MupdfDocument::read(path)?;
        Ok((Box::new(document), Some(stamp)))
    }

    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>> {
        let document =
            PdfDocument::from_bytes(bytes).map_err(|error| Error::Open(error.to_string()))?;
        Ok(Box::new(MupdfDocument::new(document)))
    }
}

struct MupdfDocument {
    photo: Option<Arc<photo::Background>>,
    document: PdfDocument,
    /// Set by redaction and by removing a page: the next save must
    /// rewrite the whole file, so the removed content does not survive in
    /// an earlier revision.
    rewrite: bool,
    /// What the file must keep that is saved after a redaction.
    promise: Option<mupdf_pages::Promise>,
    /// The password the document was opened with, if it needed one.
    password: Option<String>,
    /// What the last save left out of the file, for the document read
    /// back from it to carry.
    left_out: Option<KeptObjects>,
    /// What an earlier save left out, carried over from the document this
    /// was read back from: put back before an undo that may need it.
    carried: Option<KeptObjects>,
    /// The page and id of the annotation being dragged, and a copy of the
    /// page with it alone, which each step of the drag changes.
    draft: Option<(usize, String, PdfDocument)>,
    /// The order of a tagged form's fields, worked out when first needed.
    tagged: OnceCell<HashMap<i32, usize>>,
    /// Every field has been drawn since the file that asked for it was read.
    all_drawn: bool,
    /// The bytes of what is kept for undo, shared between removed pages.
    streams: mupdf_pages::KeptStreams,
    /// The pages deleted since the file was last written, and after an undo those
    /// deleted before.
    gone: Vec<crate::engine::Gone>,
}

impl MupdfDocument {
    fn read(path: &Path) -> Result<(Self, FileStamp)> {
        let open_error = |error: std::io::Error| Error::Open(error.to_string());
        let file = File::open(path).map_err(open_error)?;
        let stamp = FileStamp::from_metadata(&file.metadata().map_err(open_error)?);
        // MuPDF must keep its own bytes. An in-place rewrite of this file
        // would otherwise change what it reads for an incremental save.
        let document = PdfDocument::from_reader(&file, stamp.len)
            .map_err(|error| Error::Open(error.to_string()))?;
        if FileStamp::from_metadata(&file.metadata().map_err(open_error)?) != stamp {
            return Err(Error::Open("PDF changed while opening".into()));
        }
        Ok((Self::new(document), stamp))
    }

    fn new(document: PdfDocument) -> Self {
        Self {
            document,
            photo: None,
            rewrite: false,
            promise: None,
            password: None,
            left_out: None,
            carried: None,
            draft: None,
            tagged: OnceCell::new(),
            all_drawn: false,
            streams: Default::default(),
            gone: Vec::new(),
        }
    }

    /// Puts back, of what an earlier save left out, what the
    /// objects `roots` lead to, before an undo that brings them back; the
    /// rest stays left out.
    fn bring_back(&mut self, roots: &[i32]) -> Result<()> {
        if let Some(kept) = self.carried.take() {
            let rest = mupdf_pages::bring_back(&mut self.document, &kept, roots);
            // Kept again whatever happened, for a later undo.
            self.carried = Some(rest.as_ref().map_or(kept, Clone::clone));
            rest?;
        }
        Ok(())
    }

    fn load_pdf_page(&self, index: usize) -> Result<mupdf::pdf::PdfPage> {
        Ok(self.document.load_pdf_page(self.number(index)?)?)
    }

    fn load_page(&self, index: usize) -> Result<mupdf::Page> {
        Ok(self.document.load_page(self.number(index)?)?)
    }

    fn number(&self, index: usize) -> Result<i32> {
        if index >= self.page_count()? {
            return Err(Error::PageOutOfRange(index));
        }
        Ok(index as i32)
    }

    fn fields_on(&self, page: &mupdf::pdf::PdfPage) -> Result<Vec<Field>> {
        mupdf_annotations::read_fields(page, || {
            self.tagged
                .get_or_init(|| mupdf_annotations::structure_order(&self.document))
        })
    }

    /// Converts a destination to a target in top-left page space. MuPDF
    /// already moves each page's crop box origin to (0, 0), so destination
    /// coordinates need no per-page offset.
    fn target(
        dest: Option<mupdf::link::LinkDestination>,
        uri: &str,
        page_count: usize,
    ) -> Option<LinkTarget> {
        match dest {
            Some(dest) => {
                let index = dest.page as usize;
                let point = dest.point.map(|point| Point::new(point.x, point.y));
                (index < page_count).then_some(LinkTarget::Page { index, point })
            }
            None if !uri.is_empty() => Some(LinkTarget::Uri(uri.to_owned())),
            None => None,
        }
    }

    fn outline_items(items: Vec<mupdf::Outline>, page_count: usize) -> Vec<OutlineItem> {
        items
            .into_iter()
            .map(|item| OutlineItem {
                target: Self::target(
                    item.dest,
                    item.uri.as_deref().unwrap_or_default(),
                    page_count,
                ),
                title: item.title,
                children: Self::outline_items(item.down, page_count),
            })
            .collect()
    }
    fn linked_contents(opening: Vec<ContentsPage>) -> Vec<OutlineItem> {
        // Find the cue across the entire opening range before choosing a block.
        let cue = opening.iter().position(|page| page.cue);
        let (first, minimum) = cue.map_or((0, 4), |index| (index, 3));
        let qualifies =
            |page: &ContentsPage| page.destinations >= minimum && page.entries.len() >= minimum;
        let Some(start) = (first..opening.len())
            .take_while(|&index| cue.is_some() || index < 10)
            .find(|&index| qualifies(&opening[index]))
        else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for entry in opening
            .into_iter()
            .skip(start)
            .take_while(qualifies)
            .flat_map(|p| p.entries)
        {
            let same_destination = matches!(
                (entries.last(), &entry),
                (Some(OutlineItem { title, target: Some(LinkTarget::Page { index, .. }), .. }),
                 OutlineItem { title: next, target: Some(LinkTarget::Page { index: next_index, .. }), .. })
                    if title == next && index == next_index
            );
            if !same_destination {
                entries.push(entry);
            }
        }
        entries
    }

    fn contents_page(&self, index: usize, page_count: usize) -> Result<ContentsPage> {
        let page = self.document.load_page(index as i32)?;
        let origin = page.bounds()?;
        let text = page.to_text_page()?;
        let layout = text_layout(text, origin, None);
        let lines: Vec<_> = layout
            .lines
            .iter()
            .map(|line| {
                (
                    line.bounds,
                    line.chars.iter().map(|c| c.character).collect::<String>(),
                )
            })
            .collect();
        let cue = lines.iter().any(|(_, line)| {
            let line = line.trim().to_lowercase();
            line.split(|c: char| !c.is_alphabetic())
                .any(|word| word == "contents")
        });
        let mut links: Vec<_> = page
            .links()?
            .into_iter()
            .filter_map(|link| {
                let target = Self::target(link.dest, &link.uri, page_count)?;
                matches!(target, LinkTarget::Page { index: target, .. } if target > index)
                    .then(|| (offset_rect(link.bounds, origin), target))
            })
            .collect();
        links.sort_by(|(a, _), (b, _)| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
        let mut destinations = std::collections::BTreeSet::new();
        let mut entries = Vec::new();
        let mut previous_y: Option<f32> = None;
        let mut rows = 0;
        for (bounds, target) in links {
            let LinkTarget::Page { index, .. } = target else {
                continue;
            };
            if let Some((y, title)) = contents_label(bounds, &lines) {
                destinations.insert(index);
                if previous_y.is_none_or(|previous| (y - previous).abs() > 3.) {
                    rows += 1;
                    previous_y = Some(y);
                }
                entries.push(OutlineItem {
                    title,
                    target: Some(target),
                    children: Vec::new(),
                });
            }
        }
        Ok(ContentsPage {
            cue,
            destinations: destinations.len().min(rows),
            entries,
        })
    }
}

impl Document for MupdfDocument {
    fn figure_access(&self) -> (bool, bool) {
        use mupdf::pdf::Permission;
        let copy = self.document.permissions().contains(Permission::COPY);
        let editable = matches!(
            self.document.trailer().and_then(|t| t.get_dict("Encrypt")),
            Ok(None)
        ) && matches!(mupdf_pages::is_signed(&self.document), Ok(false));
        (copy, editable)
    }
    fn needs_password(&self) -> bool {
        self.document.needs_password().unwrap_or(false)
    }

    fn authenticate(&mut self, password: &str) -> bool {
        let opened = self.document.authenticate(password).unwrap_or(false);
        if opened {
            // To open the copy a whole-file save is written from.
            self.password = Some(password.to_owned());
        }
        opened
    }

    fn page_count(&self) -> Result<usize> {
        self.document
            .page_count()
            .map(|count| count.max(0) as usize)
            .map_err(Error::from)
    }

    fn page_size(&self, index: usize) -> Result<Size> {
        let bounds = self.load_page(index)?.bounds()?;
        Ok(Size::new(bounds.width(), bounds.height()))
    }

    /// Reads sizes from the page dictionaries instead of loading each page,
    /// which matters for documents with thousands of pages.
    fn page_sizes(&self) -> Result<Vec<Size>> {
        (0..self.page_count()?)
            .map(|index| {
                let fast = self
                    .document
                    .find_page(index as i32)
                    .ok()
                    .and_then(|page| page_dictionary_size(&page));
                match fast {
                    Some(size) => Ok(size),
                    None => self.page_size(index),
                }
            })
            .collect()
    }

    fn page_places(&self) -> Result<Vec<(i32, i32)>> {
        mupdf_pages::page_places(&self.document)
    }

    fn page_label(&self, index: usize) -> Option<String> {
        self.document
            .page_label(index)
            .ok()
            .filter(|label| !label.is_empty())
    }

    fn title(&self) -> Option<String> {
        self.document
            .metadata(MetadataName::Title)
            .ok()
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    fn metadata(&self) -> Metadata {
        let read = |name: MetadataName| {
            self.document
                .metadata(name)
                .map(|value| value.trim().to_owned())
                .unwrap_or_default()
        };
        Metadata {
            title: read(MetadataName::Title),
            author: read(MetadataName::Author),
            subject: read(MetadataName::Subject),
            keywords: read(MetadataName::Keywords),
            creator: read(MetadataName::Creator),
            producer: read(MetadataName::Producer),
            created: read(MetadataName::CreationDate),
            modified: read(MetadataName::ModDate),
            format: read(MetadataName::Format),
            encryption: read(MetadataName::Encryption),
        }
    }

    fn outline(&self) -> Result<Vec<OutlineItem>> {
        let mut read = Vec::new();
        loop {
            if let Some(outline) = self.outline_step(&mut read)? {
                return Ok(outline);
            }
        }
    }

    fn outline_step(&self, read: &mut Vec<ContentsPage>) -> Result<Option<Vec<OutlineItem>>> {
        let page_count = self.page_count()?;
        if read.is_empty() {
            let outlines = self.document.outlines()?;
            if !outlines.is_empty() {
                return Ok(Some(Self::outline_items(outlines, page_count)));
            }
        }
        if read.len() < page_count.min(20) {
            let page = self.contents_page(read.len(), page_count);
            read.push(page.unwrap_or_default());
            return Ok(None);
        }
        Ok(Some(Self::linked_contents(std::mem::take(read))))
    }

    fn links(&self, index: usize) -> Result<Vec<Link>> {
        let page = self.load_page(index)?;
        let origin = page.bounds()?;
        let page_count = self.page_count()?;
        Ok(page
            .links()?
            .into_iter()
            .filter_map(|link| {
                let target = Self::target(link.dest, &link.uri, page_count)?;
                let bounds = offset_rect(link.bounds, origin);
                Some(Link { bounds, target })
            })
            .collect())
    }

    fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>> {
        let page = self.load_pdf_page(index)?;
        // Keep the original display path when the document uses optional-content
        // layers so hidden layers stay hidden instead of losing `/OCProperties`
        // in a one-page display copy.
        if mupdf_annotations::has_legacy_note_pin(&page)
            && !mupdf_pages::has_layers(&self.document).unwrap_or(true)
            && let Ok(mut copy) =
                mupdf_pages::page_copy(&self.document, index, &|_| true, false, false)
            && let Ok(copied_page) = copy.load_pdf_page(0)
            && mupdf_annotations::refresh_legacy_note_pins(&mut copy, &copied_page).is_ok()
        {
            return page_display(&copy, false);
        }
        let bounds = page.bounds()?;
        let list = crate::sharpen::page_list(&page, bounds)?;
        let hides_pictures = mupdf_pages::has_hidden_layers(&self.document)?
            // A page with something unread cannot tell, but it still shows.
            && !crate::sharpen::tells_apart(&self.document, index, &list).unwrap_or(false);
        let mut display = MupdfPage::new(list, bounds, false);
        display.hides_pictures = hides_pictures;
        display.page_transparency = Some(page.has_transparency());
        if let Some(photo) = &self.photo {
            let marks = Device::recording(bounds)?;
            page.run_annotations(&marks, &Matrix::IDENTITY)?;
            display.photo = Some((Arc::clone(photo), marks.finish_recording()?));
        }
        Ok(Arc::new(display))
    }

    fn annotations(&self, page: usize) -> Result<Vec<Annotation>> {
        mupdf_annotations::read_annotations(&self.load_pdf_page(page)?)
    }

    fn add_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()> {
        let mut pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::add_annotation(&mut self.document, &mut pdf_page, annotation, content)?;
        pdf_page.update()?;
        Ok(())
    }

    fn update_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()> {
        mupdf_annotations::number_marks(&mut self.document, page)?;
        let mut pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::update_annotation(
            &mut self.document,
            &mut pdf_page,
            annotation,
            content,
        )?;
        pdf_page.update()?;
        Ok(())
    }

    fn remove_annotation(&mut self, page: usize, id: &str) -> Result<Removed> {
        mupdf_annotations::number_marks(&mut self.document, page)?;
        let mut pdf_page = self.load_pdf_page(page)?;
        let mut removed = mupdf_annotations::remove_annotation(&mut pdf_page, id)?;
        // Tags that cannot be read do not keep the mark from being deleted.
        let _ = mupdf_pages::untag(&self.document, &mut removed);
        pdf_page.update()?;
        Ok(removed)
    }

    fn restore_annotation(&mut self, page: usize, removed: &Removed) -> Result<()> {
        let objects: Vec<i32> = removed
            .0
            .entries
            .iter()
            .flatten()
            .map(|entry| entry.object)
            .collect();
        self.bring_back(&objects)?;
        // What a save left out and could not keep (past the limit, say) is
        // gone: say so rather than put back a note that is not there.
        for &object in &objects {
            if !mupdf_pages::present(&self.document, object)? {
                return Err(Error::Engine(
                    "the deleted item wasn’t kept after saving and can’t be restored".into(),
                ));
            }
        }
        mupdf_pages::retag(&self.document, removed)?;
        {
            let mut pdf_page = self.load_pdf_page(page)?;
            mupdf_annotations::restore_annotation(&self.document, &mut pdf_page, removed)?;
        }
        // Loading the page again picks up the restored entry.
        self.load_pdf_page(page)?.update()?;
        Ok(())
    }

    fn has_form(&self) -> bool {
        self.document
            .catalog()
            .and_then(|c| c.get_dict("AcroForm"))
            .ok()
            .flatten()
            .and_then(|f| f.get_dict("Fields").ok().flatten())
            .is_some_and(|f| f.len().unwrap_or(0) > 0)
    }

    fn fields(&self, page: usize) -> Result<Vec<Field>> {
        self.fields_on(&self.load_pdf_page(page)?)
    }

    fn marks_and_fields(&self, page: usize) -> Result<(Result<Vec<Annotation>>, Vec<Field>)> {
        let page = self.load_pdf_page(page)?;
        let marks = mupdf_annotations::read_annotations(&page);
        Ok((marks, self.fields_on(&page)?))
    }

    fn set_field(&mut self, page: usize, id: i32, value: &str) -> Result<Vec<usize>> {
        let pdf_page = self.load_pdf_page(page)?;
        mupdf_annotations::set_field(
            &mut self.document,
            &pdf_page,
            id,
            value,
            &mut self.all_drawn,
        )
    }

    fn has_changes(&self) -> bool {
        self.document.has_unsaved_changes()
    }

    /// MuPDF writes a repaired file only whole, never appending to it,
    /// and says so; nothing else stops that in a document just opened.
    fn was_repaired(&self) -> bool {
        !self.document.can_be_saved_incrementally()
    }

    /// MuPDF's appending save starts with the file as it was read, and adds
    /// nothing where nothing changed.
    fn unchanged_bytes(&self) -> Option<Vec<u8>> {
        if self.rewrite || self.has_changes() || self.was_repaired() {
            return None;
        }
        let mut options = mupdf::pdf::PdfWriteOptions::default();
        options.set_incremental(true);
        let mut bytes = Vec::new();
        let written = self.document.write_to_with_options(&mut bytes, options);
        written.is_ok().then_some(bytes)
    }

    fn save(&mut self) -> Result<Vec<u8>> {
        let mut options = mupdf::pdf::PdfWriteOptions::default();
        // A signature covers the file's bytes as signed, so a signed
        // document is appended to, as long as nothing was taken out of it
        // and it can be.
        let append = !self.rewrite
            && self.document.can_be_saved_incrementally()
            && mupdf_pages::is_signed(&self.document)?;
        if append {
            // Nothing is left out of an appended save, but what an earlier
            // whole save left out is still not in the document: it goes on
            // to the document read back, for undo.
            self.left_out = self.carried.clone();
            options.set_incremental(true);
            let mut bytes = Vec::new();
            self.document.write_to_with_options(&mut bytes, options)?;
            return Ok(bytes);
        }
        // Whole, from a copy, with only what the document still uses: no
        // earlier revision with a grade typed over or a note deleted
        //, and pages no longer in the document cut loose. Objects keep their numbers (no renumbering above level
        // 1), so the edits that can be undone still name the right ones
        // once Cove carries on from the file written; what is left out
        // stays in memory for undo.
        // An outline or structure tree can still refer to a deleted page.
        // Reserve its objects after cutting those links, before collection.
        let password = self.password.as_deref();
        let (copy, in_use, cuts) =
            mupdf_pages::clean_copy(&self.document, true, password, &self.gone)?;
        let carried = self.carried.as_ref();
        self.left_out =
            mupdf_pages::left_out(&copy, &in_use, cuts, &self.gone, carried, &mut self.streams)?;
        options
            .set_garbage_level(1)
            .set_compress(true)
            .set_encryption(mupdf::pdf::Encryption::Keep);
        mupdf_pages::write(&copy, options)
    }

    fn left_out(&mut self) -> Option<KeptObjects> {
        self.left_out.take()
    }

    fn carry(&mut self, kept: KeptObjects) -> Result<()> {
        // Only with their numbers held: otherwise a new note could take
        // one, and an undo put back the wrong thing. Without them, an
        // undo that needs them says it cannot.
        mupdf_pages::reserve(&mut self.document, &kept)?;
        self.carried = Some(kept);
        Ok(())
    }

    fn rotate_page(&mut self, page: usize, quarter_turns: i32) -> Result<()> {
        mupdf_pages::rotate_page(&self.document, page, quarter_turns)
    }

    fn remove_page(&mut self, page: usize) -> Result<RemovedPage> {
        // First, as a refusal changes nothing.
        mupdf_pages::check_page_list(&self.document)?;
        if self.gone.is_empty() {
            mupdf_pages::name_pages(&self.document)?;
        }
        let removed = mupdf_pages::remove_page(&mut self.document, page, &mut self.streams)?;
        // Like redaction: what the page held, its form fields and grades
        // among it, must not survive in an earlier revision of the file
        // or as objects nothing leads to.
        self.rewrite = true;
        self.gone.push(removed.gone.clone());
        Ok(removed)
    }

    fn restore_page(&mut self, at: usize, removed: &RemovedPage) -> Result<()> {
        let mut objects = vec![removed.object];
        objects.extend(removed.kept.0.iter().map(|object| object.number));
        objects.extend(removed.fields.iter().map(|field| field.object));
        self.all_drawn = false;
        // What it shares comes back with entries of pages that stay deleted.
        if let Some(carried) = &mut self.carried {
            let gone = std::mem::take(&mut carried.2);
            self.rewrite |= gone.iter().any(|gone| gone.page != removed.object);
            self.gone.extend(gone.iter().cloned());
        }
        // First as it was when it went: what the save left out can lead to
        // other pages deleted since.
        let restored = mupdf_pages::put_back(&mut self.document, &removed.kept)
            .and_then(|()| self.bring_back(&objects))
            .and_then(|()| mupdf_pages::restore_page(&mut self.document, at, removed));
        if restored.is_err() {
            // The next save cleans up what is back without its page.
            self.gone.push(removed.gone.clone());
        }
        restored
    }

    fn move_page(&mut self, from: usize, to: usize) -> Result<()> {
        mupdf_pages::move_page(&mut self.document, from, to)
    }

    fn insert_blank_page(&mut self, at: usize, size: Size) -> Result<()> {
        mupdf_pages::insert_blank_page(&mut self.document, at, size)
    }

    fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize> {
        self.all_drawn = false;
        mupdf_pages::insert_document(&mut self.document, at, bytes)
    }

    fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>> {
        mupdf_pages::extract_pages(&self.document, pages)
    }

    fn crop_page(&mut self, page: usize, rect: Rect) -> Result<CropBox> {
        mupdf_pages::crop_page(&self.document, page, rect)
    }

    fn set_crop_box(&mut self, page: usize, crop: &CropBox) -> Result<CropBox> {
        mupdf_pages::set_crop_box(&self.document, page, crop)
    }

    fn apply_redactions(&mut self) -> Result<usize> {
        let (applied, promise) =
            mupdf_pages::apply_redactions(&mut self.document, &mut self.rewrite)?;
        self.promise = promise;
        Ok(applied)
    }

    /// A photo is saved as a picture, never as the PDF it is shown in.
    fn redaction_check(&mut self) -> Option<RedactionCheck> {
        let promise = self.promise.take().filter(|_| self.photo.is_none())?;
        let password = self.password.clone();
        Some(Box::new(move |saved| {
            promise.check(saved, password.as_deref())
        }))
    }

    fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>> {
        mupdf_pages::export(&self.document, options, &self.gone)
    }

    fn copy_whole(&self) -> Result<Vec<u8>> {
        mupdf_pages::copy_whole(&self.document, &self.gone)
    }

    fn lift_annotation(&self, page: usize, id: &str) -> Result<Lifted> {
        let (without, alone) = mupdf_pages::lift(&self.document, page, id)?;
        Ok(Lifted {
            without: page_display(&without, false)?,
            alone: page_display(&alone, true)?,
        })
    }

    fn draft_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        fresh: bool,
    ) -> Result<Arc<dyn PageDisplay>> {
        let kept = matches!(&self.draft, Some((on, id, _)) if *on == page && *id == annotation.id);
        let text_markup = matches!(annotation.kind, crate::annotation::Kind::Markup { .. });
        if fresh || !kept {
            let (copy, ids) = if text_markup {
                // A text erase must show the native blend with the letters
                // and other marks underneath. Work only on this preview copy.
                (
                    mupdf_pages::page_copy(&self.document, page, &|_| true, false, true)?,
                    mupdf_annotations::mark_ids(&self.load_pdf_page(page)?),
                )
            } else {
                (
                    mupdf_pages::alone(&self.document, page, &annotation.id)?,
                    vec![annotation.id.clone()],
                )
            };
            mupdf_annotations::name_copies(&copy.load_pdf_page(0)?, ids)?;
            self.draft = Some((page, annotation.id.clone(), copy));
        }
        let Some((_, _, copy)) = self.draft.as_mut() else {
            return Err(Error::Engine("no draft".into()));
        };
        let mut pdf_page = copy.load_pdf_page(0)?;
        mupdf_annotations::update_annotation(copy, &mut pdf_page, annotation, None)?;
        pdf_page.update()?;
        page_display(copy, !text_markup)
    }

    fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        page_display(&mupdf_pages::annotations_alone(&self.document, page)?, true)
    }
}

/// The first page of `document`, to render.
fn page_display(document: &PdfDocument, transparent: bool) -> Result<Arc<dyn PageDisplay>> {
    let page = document.load_page(0)?;
    let bounds = page.bounds()?;
    let list = crate::sharpen::page_list(&page, bounds)?;
    Ok(Arc::new(MupdfPage::new(list, bounds, transparent)))
}

struct MupdfPage {
    page_transparency: Option<bool>,
    hides_pictures: bool,
    photo: Option<(Arc<photo::Background>, DisplayList)>,
    /// One cached variant per source display, shared across tiles and panes.
    enhanced: crate::sharpen::Cache,
    figures: OnceLock<crate::sharpen::FigureIndex>,
    list: DisplayList,
    bounds: mupdf::Rect,
    /// Renders on a transparent background instead of white paper.
    transparent: bool,
    /// The text a reader can see, worked out once (see `shared_text`).
    text: OnceLock<std::result::Result<Arc<TextLayout>, String>>,
    original_colors: OnceLock<Option<Vec<crate::engine::OriginalColorArea>>>,
}

impl MupdfPage {
    fn new(list: DisplayList, bounds: mupdf::Rect, transparent: bool) -> Self {
        MupdfPage {
            page_transparency: None,
            hides_pictures: false,
            photo: None,
            enhanced: Default::default(),
            figures: OnceLock::new(),
            list,
            bounds,
            transparent,
            text: OnceLock::new(),
            original_colors: OnceLock::new(),
        }
    }

    fn draw_page(&self, scale: f32, area: PixelRect, screen: bool) -> Result<Bitmap> {
        let mut ctm = Matrix::new_translate(-self.bounds.x0, -self.bounds.y0);
        ctm.concat(Matrix::new_scale(scale, scale));
        let rect = IRect {
            x0: area.x,
            y0: area.y,
            x1: area.x + area.width as i32,
            y1: area.y + area.height as i32,
        };
        let mut pixmap = Pixmap::new_with_rect(&Colorspace::device_rgb(), rect, self.transparent)?;
        let clip = mupdf::Rect::new(
            rect.x0 as f32,
            rect.y0 as f32,
            rect.x1 as f32,
            rect.y1 as f32,
        );
        let drawing = if let Some((photo, marks)) = &self.photo {
            photo.draw(&mut pixmap, scale, area, &ctm, clip, screen)?;
            marks
        } else {
            if self.transparent {
                pixmap.clear()?;
            } else {
                pixmap.clear_with(0xff)?;
            }
            &self.list
        };
        {
            let device = Device::from_pixmap(&pixmap)?;
            if screen {
                drawing.run_for_display(&device, &ctm, clip)
            } else {
                drawing.run(&device, &ctm, clip)
            }?;
        }
        if self.transparent {
            return Ok(premultiplied_to_rgba(&pixmap, area.width, area.height));
        }
        Ok(rgb_to_rgba(&pixmap, area.width, area.height))
    }
}

impl PageDisplay for MupdfPage {
    fn page_transparency(&self) -> Option<bool> {
        self.page_transparency
    }

    fn figure_at(&self, point: Point, text: Option<&TextLayout>) -> Option<crate::engine::Figure> {
        crate::sharpen::figure_at(&self.list, self.bounds, point, &self.figures, text)
    }
    fn diagram_pixels(&self, area: Rect) -> Result<Bitmap> {
        crate::sharpen::diagram_pixels(&self.list, self.bounds, area)
    }
    fn figure_pixels(
        &self,
        image: crate::sharpen::ImageId,
        edits: &[crate::sharpen::Enhancement],
    ) -> Result<Bitmap> {
        crate::sharpen::pixels(&self.list, self.bounds, image, edits)
    }
    fn whole_figure(
        &self,
        image: Option<crate::sharpen::ImageId>,
    ) -> Result<Vec<crate::sharpen::ImageId>> {
        crate::sharpen::whole_figure(&self.list, image)
    }
    fn follow(
        &self,
        image: crate::sharpen::ImageId,
        by: crate::sharpen::Follow,
    ) -> Option<crate::sharpen::ImageId> {
        crate::sharpen::follow(&self.list, image, by)
    }

    fn sharpened(&self, edits: &[crate::sharpen::Enhancement]) -> Result<Arc<dyn PageDisplay>> {
        if self.hides_pictures && !edits.is_empty() {
            return Err(crate::sharpen::mismatch());
        }
        self.enhanced.get(edits, || {
            let (list, bytes) = crate::sharpen::enhanced(&self.list, self.bounds, edits)?;
            Ok((
                Arc::new(Self::new(list, self.bounds, self.transparent)),
                bytes,
            ))
        })
    }
    fn size(&self) -> Size {
        Size::new(self.bounds.width(), self.bounds.height())
    }

    fn render(&self, scale: f32, area: PixelRect) -> Result<Bitmap> {
        self.draw_page(scale, area, false)
    }

    fn render_for_display(&self, scale: f32, area: PixelRect) -> Result<Bitmap> {
        self.draw_page(scale, area, true)
    }

    fn original_color_areas(&self) -> Option<&[crate::engine::OriginalColorArea]> {
        if self.transparent {
            return None;
        }
        self.original_colors
            .get_or_init(|| crate::mupdf_visibility::paper::areas(&self.list, self.bounds))
            .as_deref()
    }

    /// The page's text in reading order, leaving out letters nobody can see
    /// (covered over, clipped away, transparent, or the colour beneath
    /// them), so Find and selection only meet text that is on show.
    fn shared_text(&self) -> Result<Arc<TextLayout>> {
        self.text
            .get_or_init(|| {
                let page = self
                    .list
                    .to_text_page()
                    .map_err(|error| error.to_string())?;
                let visibility = Visibility::of(&self.list, !self.transparent);
                Ok(Arc::new(text_layout(
                    page,
                    self.bounds,
                    visibility.as_ref(),
                )))
            })
            .clone()
            .map_err(Error::Engine)
    }
}

fn contents_label(link: Rect, lines: &[(Rect, String)]) -> Option<(f32, String)> {
    let center = |rect: Rect| (rect.y0 + rect.y1) / 2.;
    let (hit, _) = lines
        .iter()
        .filter(|(rect, _)| {
            rect.x0 < link.x1 && link.x0 < rect.x1 && rect.y0 < link.y1 && link.y0 < rect.y1
        })
        .min_by(|(a, _), (b, _)| {
            (center(*a) - center(link))
                .abs()
                .total_cmp(&(center(*b) - center(link)).abs())
        })?;
    let y = center(*hit);
    // MuPDF may split a title, its leaders, and the page number into
    // separate text lines even when they share a baseline.
    let mut row: Vec<_> = lines
        .iter()
        .filter(|(rect, _)| (center(*rect) - y).abs() <= 3.)
        .collect();
    row.sort_by(|(a, _), (b, _)| a.x0.total_cmp(&b.x0));
    let text = row
        .iter()
        .flat_map(|(_, text)| text.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = text.trim_end_matches(char::is_numeric);
    let title = if trimmed.len() != text.len() && trimmed.ends_with([' ', '.', '…']) {
        trimmed.trim_end_matches([' ', '.', '…'])
    } else {
        text.as_str()
    };
    title
        .chars()
        .any(char::is_alphabetic)
        .then(|| (y, title.to_owned()))
}

fn text_layout(
    page: mupdf::TextPage,
    bounds: mupdf::Rect,
    visibility: Option<&Visibility>,
) -> TextLayout {
    let mut lines = Vec::new();
    for block in page.blocks() {
        for line in block.lines() {
            // A space shows nothing either way, so it is never dropped:
            // dropping one would only split a phrase in two.
            let chars: Vec<TextChar> = line
                .chars()
                .filter(|char| {
                    char.char().is_some_and(char::is_whitespace)
                        || visibility
                            .is_none_or(|visibility| !visibility.hides(char.origin(), &char.quad()))
                })
                .filter_map(|char| {
                    Some(TextChar {
                        character: char.char()?,
                        quad: offset_quad(char.quad(), &bounds),
                    })
                })
                .collect();
            // With letters hidden, the line is only as wide as what shows.
            let shown = chars
                .iter()
                .filter(|char| !char.character.is_whitespace())
                .map(|char| char.quad.bounds())
                .reduce(|a, b| a.union(&b));
            let Some(shown) = shown else {
                continue;
            };
            let whole = chars.len() == line.chars().count();
            lines.push(TextLine {
                bounds: if whole {
                    offset_rect(line.bounds(), bounds)
                } else {
                    shown
                },
                chars,
            });
        }
    }
    let mut layout = TextLayout { lines };
    // Put the words in order as they read, left to right: a page turned
    // on its side (or text set sideways) is ordered as if turned level,
    // then turned back, so its words come in the same order, and Find
    // counts them the same way, however the page is turned.
    let size = Size::new(bounds.x1 - bounds.x0, bounds.y1 - bounds.y0);
    let turns = layout.quarter_turns_to_level();
    if turns == 0 {
        layout.normalize_reading_order();
        return layout;
    }
    let level = if turns % 2 == 1 {
        Size::new(size.height, size.width)
    } else {
        size
    };
    layout.turn(size, turns);
    layout.normalize_reading_order();
    layout.turn(level, 4 - turns);
    layout
}

pub(crate) fn dictionary_rect(page: &PdfObject, key: &str) -> Option<Rect> {
    let array = page.get_dict_inheritable(key).ok()??;
    if !array.is_array().ok()? || array.len().ok()? != 4 {
        return None;
    }
    let value = |index: i32| {
        array
            .get_array(index)
            .ok()?
            .and_then(|number| number.as_float().ok())
    };
    let (a, b, c, d) = (value(0)?, value(1)?, value(2)?, value(3)?);
    let rect = Rect::new(a.min(c), b.min(d), a.max(c), b.max(d));
    (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
}

pub(crate) fn user_unit(page: &PdfObject) -> f32 {
    page.get_dict("UserUnit")
        .ok()
        .flatten()
        .and_then(|unit| unit.as_float().ok())
        .filter(|unit| *unit > 0.0)
        .unwrap_or(1.0)
}

/// The size MuPDF would report for a page: the crop box within the media
/// box, scaled by UserUnit and rotated.
fn page_dictionary_size(page: &PdfObject) -> Option<Size> {
    let media = dictionary_rect(page, "MediaBox")?;
    let visible = match dictionary_rect(page, "CropBox") {
        Some(crop) => Rect::new(
            media.x0.max(crop.x0),
            media.y0.max(crop.y0),
            media.x1.min(crop.x1),
            media.y1.min(crop.y1),
        ),
        None => media,
    };
    if visible.width() <= 0.0 || visible.height() <= 0.0 {
        return None;
    }
    let user_unit = user_unit(page);
    let rotate = page
        .get_dict_inheritable("Rotate")
        .ok()
        .flatten()
        .and_then(|rotate| rotate.as_int().ok())
        .unwrap_or(0);
    let (width, height) = (visible.width() * user_unit, visible.height() * user_unit);
    // Snap to a quarter turn, as MuPDF does.
    let quarter_turns = (rotate.rem_euclid(360) + 45) / 90;
    Some(if quarter_turns % 2 == 1 {
        Size::new(height, width)
    } else {
        Size::new(width, height)
    })
}

/// A pixmap with premultiplied alpha, as MuPDF draws them, to straight
/// RGBA.
pub(crate) fn premultiplied_to_rgba(pixmap: &Pixmap, width: u32, height: u32) -> Bitmap {
    let stride = pixmap.stride() as usize;
    let samples = pixmap.samples();
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in 0..height as usize {
        let start = row * stride;
        pixels.extend_from_slice(&samples[start..start + width as usize * 4]);
    }
    for [red, green, blue, alpha] in pixels.as_chunks_mut::<4>().0 {
        // Nearly every pixel is empty or solid.
        match *alpha {
            0 => [*red, *green, *blue] = [0; 3],
            255 => {}
            alpha => {
                let alpha = u32::from(alpha);
                for channel in [red, green, blue] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
    }
    Bitmap {
        width,
        height,
        pixels,
    }
}

pub(crate) fn rgb_to_rgba(pixmap: &Pixmap, width: u32, height: u32) -> Bitmap {
    let stride = pixmap.stride() as usize;
    let samples = pixmap.samples();
    let mut pixels = vec![0; width as usize * height as usize * 4];
    for (row, target) in pixels
        .chunks_exact_mut(width.max(1) as usize * 4)
        .enumerate()
    {
        let start = row * stride;
        let source = &samples[start..start + width as usize * 3];
        for (to, &[red, green, blue]) in target
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(source.as_chunks::<3>().0)
        {
            *to = [red, green, blue, 0xff];
        }
    }
    Bitmap {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod text_order_tests {
    use super::*;

    fn pdf_with_stream(stream: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let mut obj = |body: &str| {
            offsets.push(out.len());
            let id = offsets.len() - 1;
            out.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
        };
        obj("<< /Type /Catalog /Pages 2 0 R >>");
        obj("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
        obj(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        );
        obj("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
        obj(&format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets[1..] {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn redacting_changes_no_page_when_a_later_page_cannot_be_read() {
        let bytes = pdf_with_stream("BT /F1 18 Tf 72 600 Td (SECRET-1234) Tj ET");
        let mut doc = MupdfDocument::new(PdfDocument::from_bytes(&bytes).unwrap());
        let root = doc.document.catalog().unwrap();
        let mut pages = root.get_dict("Pages").unwrap().unwrap();
        // The second page says it stands in itself, so it cannot be loaded.
        let mut kids = pages.get_dict("Kids").unwrap().unwrap();
        let mut page = doc.document.new_dict().unwrap();
        page.dict_put("Type", doc.document.new_name("Page").unwrap())
            .unwrap();
        let mut page = doc.document.add_object(&page).unwrap();
        let itself = page.as_indirect().unwrap();
        page.dict_put("Parent", doc.document.new_indirect(itself, 0).unwrap())
            .unwrap();
        kids.array_push(page).unwrap();
        pages
            .dict_put("Count", PdfObject::new_int(2).unwrap())
            .unwrap();
        let mark = Annotation::new(
            "redact",
            crate::annotation::Kind::Redact,
            Rect::new(60., 160., 250., 210.),
        );
        doc.add_annotation(0, &mark, None).unwrap();
        assert_eq!(doc.page_count(), Ok(2));
        assert!(doc.display(1).is_err());
        assert!(matches!(doc.apply_redactions(), Err(Error::Engine(_))));
        assert!(!doc.rewrite);
        kids.array_delete(1).unwrap();
        pages
            .dict_put("Count", PdfObject::new_int(1).unwrap())
            .unwrap();
        let mut saved = MupdfEngine.open_bytes(&doc.save().unwrap()).unwrap();
        let found = |doc: &dyn Document| {
            let text = doc.display(0).unwrap().text().unwrap();
            (
                doc.annotations(0).unwrap().len(),
                text.search("SECRET").len(),
            )
        };
        assert_eq!(found(&*saved), (1, 1));
        assert_eq!(saved.apply_redactions(), Ok(1));
        assert_eq!(found(&*saved), (0, 0));
    }

    #[test]
    fn late_overlay_symbol_in_pdf_stream_does_not_explode_selection_into_diagram() {
        // Page coordinates: MediaBox height 792, so PDF y = 700 -> layout y ≈ 92.
        // The `+` at the end of line 1 is emitted LAST, after item 2 and the diagram.
        let stream = "\
BT /F1 12 Tf 72 700 Td (1. Lowering plasma volume and pressure.) Tj ET
BT /F1 12 Tf 72 670 Td (2. The juxtaglomerular apparatus releases renin.) Tj ET
BT /F1 12 Tf 72 400 Td (Diagram angiotensinogen renin ACE) Tj ET
BT /F1 8 Tf 298 704 Td (+) Tj ET";
        let doc = MupdfEngine.open_bytes(&pdf_with_stream(stream)).unwrap();
        let text = doc.display(0).unwrap().text().unwrap();
        let item1_line = text
            .lines
            .iter()
            .find(|l| l.chars.iter().any(|c| c.character == '+'))
            .expect("merged `+` onto line 1");
        let y = (item1_line.bounds.y0 + item1_line.bounds.y1) * 0.5;
        let sel = text
            .select(
                Point::new(item1_line.bounds.x0 + 1.0, y),
                Point::new(item1_line.bounds.x1 + 36.0, y),
            )
            .unwrap();
        let got = text.text(sel);
        assert!(got.contains("pressure."), "got: {got:?}");
        assert!(got.contains('+'), "got: {got:?}");
        assert!(
            !got.contains("juxtaglomerular"),
            "selection leaked into item 2: {got:?}"
        );
        assert!(
            !got.contains("Diagram"),
            "selection leaked into diagram: {got:?}"
        );
    }

    #[test]
    fn diagram_pdf_selection_stays_on_dragged_label_without_axis_or_box_jumps() {
        // Real PDF stream with a 90° vertical axis label spanning y = 260..460,
        // scattered pathway labels, and interleaved left/right diagram boxes.
        // Page height is 792, so PDF y maps to layout y ≈ 792 - pdf_y.
        let stream = "\
BT /F1 10 Tf 0 1 -1 0 40 330 Tm (Concentration) Tj ET
BT /F1 10 Tf 100 500 Td (Glucose) Tj ET
BT /F1 10 Tf 360 504 Td (Pyruvate) Tj ET
BT /F1 10 Tf 100 420 Td (Left box one) Tj ET
BT /F1 10 Tf 320 414 Td (Right box one) Tj ET
BT /F1 10 Tf 100 404 Td (Left box two) Tj ET
BT /F1 10 Tf 320 398 Td (Right box two) Tj ET";
        let doc = MupdfEngine.open_bytes(&pdf_with_stream(stream)).unwrap();
        let text = doc.display(0).unwrap().text().unwrap();

        let glucose = text
            .lines
            .iter()
            .find(|l| l.chars.iter().map(|c| c.character).collect::<String>() == "Glucose")
            .expect("Glucose line");
        // Drag across Glucose while drifting 2 pt above its top edge (into Pyruvate & axis y-band).
        let sel = text
            .select(
                Point::new(glucose.bounds.x0 + 1.0, glucose.bounds.center().y),
                Point::new(glucose.bounds.x1 + 12.0, glucose.bounds.y0 - 2.0),
            )
            .unwrap();
        assert_eq!(text.text(&sel), "Glucose");

        let left1 = text
            .lines
            .iter()
            .find(|l| l.chars.iter().map(|c| c.character).collect::<String>() == "Left box one")
            .expect("Left box one");
        let left2 = text
            .lines
            .iter()
            .find(|l| l.chars.iter().map(|c| c.character).collect::<String>() == "Left box two")
            .expect("Left box two");
        let box_sel = text
            .select(
                Point::new(left1.bounds.x0 + 1.0, left1.bounds.center().y),
                Point::new(left2.bounds.x1 + 2.0, left2.bounds.center().y),
            )
            .unwrap();
        assert_eq!(text.text(&box_sel), "Left box one\nLeft box two");
    }
}
