//! The engine-neutral PDF interface. The UI only talks to these traits, so a
//! second engine can be added without touching it.

use std::path::Path;
use std::sync::Arc;

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::geometry::{PixelRect, Point, Rect, Size};
use crate::text::{Hit, TextLayout};
use crate::worker::FileStamp;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The file could not be read or parsed.
    Open(String),
    /// A page or operation failed.
    Engine(String),
    PageOutOfRange(usize),
    /// The document shows some of its pages in two places, so none can be
    /// added, moved or taken out without changing another.
    PagesListedTwice,
    /// Pages cannot be inserted from a password protected document.
    PasswordProtected,
    /// Extracting was asked for no pages.
    NoPages,
    /// The crop area misses the page.
    CropOutsidePage,
    /// The document was closed while a request waited.
    Closed,
    /// The document was saved, but the saved file does not open.
    SavedUnreadable,
    /// The document was saved, but the saved file is missing notes the
    /// open document has, so it did not replace the file.
    SavedLostNotes,
    /// Writing the file failed.
    Write(String),
    /// The document is no longer written to its file, for the reason
    /// given; it can still be exported.
    WritesStopped(WriteStop),
}

/// Why a document is no longer written to its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStop {
    Repaired,
    /// A write failed or would not open. A later one would build on bytes
    /// the file never got.
    Failed,
    HalfRedacted,
}

impl From<mupdf::Error> for Error {
    fn from(error: mupdf::Error) -> Self {
        Self::Engine(error.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Open(message) => write!(formatter, "cannot open document: {message}"),
            Self::Engine(message) => formatter.write_str(message),
            Self::PageOutOfRange(index) => write!(formatter, "page {} does not exist", index + 1),
            Self::PagesListedTwice => {
                formatter.write_str("the document lists the same pages twice")
            }
            Self::PasswordProtected => formatter.write_str(
                "the document is password protected; open it and copy its pages instead",
            ),
            Self::NoPages => formatter.write_str("no pages to extract"),
            Self::CropOutsidePage => formatter.write_str("the crop area is outside the page"),
            Self::Closed => formatter.write_str("document closed"),
            Self::SavedUnreadable => formatter.write_str("the saved document no longer opens"),
            Self::SavedLostNotes => formatter.write_str("the saved document was missing notes"),
            Self::Write(message) => formatter.write_str(message),
            Self::WritesStopped(WriteStop::Repaired) => {
                formatter.write_str("repaired PDF requires a recovery copy")
            }
            Self::WritesStopped(WriteStop::HalfRedacted) => formatter.write_str("half redacted"),
            Self::WritesStopped(WriteStop::Failed) => {
                formatter.write_str("an earlier save failed, so the file is not written again")
            }
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Creates documents. Shared between threads.
pub trait Engine: Send + Sync + 'static {
    fn open(&self, path: &Path) -> Result<Box<dyn Document>>;
    /// Opens a document and identifies the file it was read from. Engines
    /// that open a file handle can obtain the identity from that handle.
    fn open_with_stamp(&self, path: &Path) -> Result<(Box<dyn Document>, Option<FileStamp>)> {
        let document = self.open(path)?;
        Ok((document, FileStamp::of_path(path).ok()))
    }
    /// Opens a document from its bytes, as a check of what a save would
    /// write.
    fn open_bytes(&self, bytes: &[u8]) -> Result<Box<dyn Document>>;
}

/// Looks at the bytes that would replace the file after a redaction. Fails if
/// they still hold what was redacted, or lost anything else.
pub type RedactionCheck = Box<dyn FnOnce(&[u8]) -> Result<()>>;

/// An open document. Not `Send`: it lives on its document thread.
pub trait Document {
    fn needs_password(&self) -> bool;
    fn figure_access(&self) -> (bool, bool) {
        (false, false)
    }
    /// Returns whether the password was accepted.
    fn authenticate(&mut self, password: &str) -> bool;
    fn page_count(&self) -> Result<usize>;
    /// Page size in points after the page's own rotation.
    fn page_size(&self, index: usize) -> Result<Size>;
    fn page_sizes(&self) -> Result<Vec<Size>> {
        (0..self.page_count()?)
            .map(|index| self.page_size(index))
            .collect()
    }
    /// Each page's object number and turn.
    fn page_places(&self) -> Result<Vec<(i32, i32)>>;
    fn page_label(&self, index: usize) -> Option<String>;
    fn title(&self) -> Option<String>;
    /// The document information, as MuPDF reads it: title, author and so
    /// on, with dates as the PDF stores them (`D:YYYYMMDDHHmmSS…`).
    fn metadata(&self) -> Metadata;
    fn outline(&self) -> Result<Vec<OutlineItem>>;
    /// The same in short steps: `None` after each page read into `read`,
    /// which starts empty.
    fn outline_step(&self, _read: &mut Vec<ContentsPage>) -> Result<Option<Vec<OutlineItem>>> {
        self.outline().map(Some)
    }
    fn links(&self, index: usize) -> Result<Vec<Link>>;
    /// A parsed page that can be rendered on any thread, any number of times.
    fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>>;

    /// Annotations on a page, without links, popups and form widgets.
    fn annotations(&self, page: usize) -> Result<Vec<Annotation>>;
    /// Adds `annotation` with its id; stamps take their appearance from
    /// `content`.
    fn add_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()>;
    /// Changes the annotation with `annotation.id` to match it. A stamp's
    /// appearance is replaced only when `content` is given.
    fn update_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        content: Option<&StampContent>,
    ) -> Result<()>;
    fn remove_annotation(&mut self, page: usize, id: &str) -> Result<Removed>;
    /// Puts a removed annotation back, exactly as it was.
    fn restore_annotation(&mut self, page: usize, removed: &Removed) -> Result<()>;
    fn has_form(&self) -> bool {
        false
    }
    fn fields(&self, page: usize) -> Result<Vec<Field>>;
    /// Both of the above from one read of the page.
    fn marks_and_fields(&self, page: usize) -> Result<(Result<Vec<Annotation>>, Vec<Field>)> {
        Ok((self.annotations(page), self.fields(page)?))
    }
    /// Returns the pages of any widgets sharing the field.
    fn set_field(&mut self, page: usize, id: i32, value: &str) -> Result<Vec<usize>>;
    fn has_changes(&self) -> bool;
    /// The very bytes the document was read from, while nothing has changed
    /// since. `None` where the engine cannot tell or give them back.
    fn unchanged_bytes(&self) -> Option<Vec<u8>> {
        None
    }
    /// Whether the engine had to rebuild the file's structure to open it,
    /// as for a damaged file.
    fn was_repaired(&self) -> bool;
    /// The document with its changes, written whole with only what it
    /// still uses, so no earlier copy of a changed or removed value (a
    /// grade typed over, a deleted note) survives in the file.
    /// A signed document is appended to instead, keeping its signatures
    /// valid, unless pages were removed or something redacted.
    fn save(&mut self) -> Result<Vec<u8>>;
    /// What the last save left out of the file that undo may still need
    /// (an annotation removed, say), kept in memory only; taken once.
    fn left_out(&mut self) -> Option<KeptObjects> {
        None
    }
    /// Takes over `kept` from the document this one was read back from
    /// after a save, to put back if an undo needs it; no new object takes
    /// one of their numbers meanwhile.
    fn carry(&mut self, _kept: KeptObjects) -> Result<()> {
        Ok(())
    }

    fn rotate_page(&mut self, page: usize, quarter_turns: i32) -> Result<()>;
    /// Takes a page out of the document, keeping it to put back.
    fn remove_page(&mut self, page: usize) -> Result<RemovedPage>;
    /// Puts a removed page back at index `at`.
    fn restore_page(&mut self, at: usize, removed: &RemovedPage) -> Result<()>;
    /// Moves the page at `from` so it ends up at index `to`.
    fn move_page(&mut self, from: usize, to: usize) -> Result<()>;
    /// Inserts an empty page of `size` points at index `at`.
    fn insert_blank_page(&mut self, at: usize, size: Size) -> Result<()>;
    /// Inserts every page of the PDF in `bytes` at index `at`, with its
    /// annotations and form fields. Returns how many pages were inserted.
    fn insert_document(&mut self, at: usize, bytes: &[u8]) -> Result<usize>;
    /// A new, unencrypted PDF with copies of `pages`, in that order.
    fn extract_pages(&self, pages: &[usize]) -> Result<Vec<u8>>;
    /// Crops a page to `rect`, in page space. Returns the crop it had.
    fn crop_page(&mut self, page: usize, rect: Rect) -> Result<CropBox>;
    /// Gives a page a crop box it had before. Returns the one it replaces.
    fn set_crop_box(&mut self, page: usize, crop: &CropBox) -> Result<CropBox>;
    /// Applies every redaction mark: text, images, drawings, marks and form
    /// values underneath are removed and covered with a solid box. Returns
    /// the number applied. Cannot be undone.
    fn apply_redactions(&mut self) -> Result<usize>;
    /// The check for the redactions just applied; taken once.
    fn redaction_check(&mut self) -> Option<RedactionCheck> {
        None
    }
    /// Displays for moving an annotation on screen: the page without it,
    /// and the annotation alone on a transparent page.
    fn lift_annotation(&self, page: usize, id: &str) -> Result<Lifted>;
    /// The annotation with `annotation.id`, as `annotation` has it, alone
    /// on a transparent page: how it looks while its handles are dragged.
    /// Text markup previews include the underlying page for PDF blending.
    /// The document is not changed. `fresh` starts again from the
    /// annotation as the document has it, as each drag must.
    fn draft_annotation(
        &mut self,
        page: usize,
        annotation: &Annotation,
        fresh: bool,
    ) -> Result<Arc<dyn PageDisplay>>;
    /// A page's annotations alone on a transparent page.
    fn annotation_layer(&self, page: usize) -> Result<Arc<dyn PageDisplay>>;
    /// The whole document written anew for another file: unused objects
    /// dropped, streams compressed, optionally encrypted and with images
    /// made smaller.
    fn export(&mut self, options: &ExportOptions) -> Result<Vec<u8>>;

    /// The whole document as it is open, every edit included, written as
    /// a new document apart from it, unprotected: what its catalog
    /// reaches, with its pages, forms and layers and which of them show.
    /// The open document is only read, so its own saves are as before.
    fn copy_whole(&self) -> Result<Vec<u8>>;
}

/// A document's information entries, empty when absent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metadata {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    /// The app that made the original document.
    pub creator: String,
    /// The app that wrote the PDF.
    pub producer: String,
    pub created: String,
    pub modified: String,
    /// Such as "PDF 1.7".
    pub format: String,
    /// Such as "Standard V5 R6 256-bit AES", or "None".
    pub encryption: String,
}

/// A page split for moving one of its annotations: `without` shows the
/// page as if the annotation were gone, `alone` only the annotation, on a
/// transparent background.
#[derive(Clone)]
pub struct Lifted {
    pub without: Arc<dyn PageDisplay>,
    pub alone: Arc<dyn PageDisplay>,
}

impl std::fmt::Debug for Lifted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Lifted")
    }
}

/// A page taken out of the document, kept so the removal can be undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedPage {
    pub(crate) object: i32,
    /// The form fields that went with it, in the order they
    /// were taken off the form, to put back where they were.
    pub(crate) fields: Vec<DetachedField>,
    /// The page's own objects, kept here only: a save leaves them out of
    /// the file, and undoing it puts them back under their own numbers.
    pub(crate) kept: KeptObjects,
    pub(crate) labels: Option<String>,
    pub(crate) gone: Gone,
}

/// What a page used when it was deleted, to find what only it used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Gone {
    pub(crate) page: i32,
    /// The fields taken off the form with it, and all under them.
    pub(crate) fields: Vec<i32>,
    pub(crate) reached: Vec<i32>,
    /// Those of `reached` that its content names, such as pictures.
    pub(crate) named: Vec<i32>,
    /// The entries its content names that have no number: the name, and the
    /// entry as text.
    pub(crate) written: Vec<(Vec<u8>, String)>,
}

/// A way into an object: to an entry of a dictionary or an array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Key(Vec<u8>),
    Index(i32),
}

/// An entry a save took out of an object that stays, since it led to a deleted
/// page or held words of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cut {
    /// The number of the object, 0 for the trailer.
    pub(crate) holder: i32,
    pub(crate) path: Vec<Step>,
    pub(crate) value: String,
    /// The objects that must be back before the entry is.
    pub(crate) needs: Vec<i32>,
    /// If there are any, one of these pages must be back too.
    pub(crate) pages: Vec<i32>,
}

/// Objects written out as PDF text with their numbers (and a stream's
/// bytes as stored), to put back after a save has left them out of the
/// file: a removed page's, or those a save left out, with what it
/// cut from those that stay and the pages deleted before it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct KeptObjects(
    pub(crate) std::sync::Arc<Vec<KeptObject>>,
    pub(crate) std::sync::Arc<Vec<Cut>>,
    pub(crate) std::sync::Arc<Vec<Gone>>,
);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct KeptObject {
    pub(crate) number: i32,
    pub(crate) text: String,
    pub(crate) stream: Option<std::sync::Arc<Vec<u8>>>,
}

impl std::fmt::Debug for KeptObjects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeptObjects({} objects)", self.0.len())
    }
}

/// A form field taken off the form with a removed page: from which list,
/// at which place, and which object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetachedField {
    pub(crate) list: FieldList,
    pub(crate) index: usize,
    pub(crate) object: i32,
}

/// A list in the form that names fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldList {
    /// The form's top-level fields (`/AcroForm /Fields`).
    Fields,
    /// The kids of the field with this object number.
    Kids(i32),
    /// The order fields are calculated in (`/AcroForm /CO`).
    Calculation,
}

/// A page's crop box in PDF user space, or none, in which case the media
/// box shows.
#[derive(Debug, Clone, PartialEq)]
pub struct CropBox(pub(crate) Option<[f32; 4]>);

/// How a document is written for export.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportOptions {
    /// Encrypts with AES-256; the password is needed to open the file.
    pub password: Option<String>,
    pub reduce: Option<Reduce>,
    /// Only these pages, in this order; all when `None`.
    pub pages: Option<Vec<usize>>,
    pub marks: Marks,
}

/// What an exported copy does with the marks on its pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Marks {
    #[default]
    Keep,
    /// Draws annotations and form fields into the page content, so they
    /// can no longer be edited. Redaction marks not yet applied are left
    /// out: flattening them would cover content without removing it.
    Flatten,
    /// A clean copy: no highlight, note, text box, drawing, stamp or
    /// redaction mark not yet applied, nor any of their words left in the
    /// file. The pages, links and form fields stay.
    Remove,
}

/// Image downsampling and recompression, for a smaller file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reduce {
    /// Images are scaled down to at most this many pixels per inch of the
    /// page they are on.
    pub dpi: f32,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
}

impl Reduce {
    pub const DEFAULT: Reduce = Reduce {
        dpi: 150.0,
        quality: 75,
    };
}

/// Only an embedded image can ever become an image edit. A diagram is
/// a read-only crop in page points, shared by Copy Image and Ask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Figure {
    Image(crate::sharpen::ImageId),
    Diagram(Rect),
}

impl Figure {
    pub fn pixels(
        self,
        page: &dyn PageDisplay,
        edits: &[crate::sharpen::Enhancement],
    ) -> Result<Bitmap> {
        match self {
            Self::Image(id) => page.figure_pixels(id, edits),
            Self::Diagram(area) => page.diagram_pixels(area),
        }
    }
}

/// A parsed page, safe to share with render threads.
pub trait PageDisplay: Send + Sync {
    /// Does the page composite its contents as a transparency group? Changing
    /// this changes pixels even far from a mark. Unknown disables tile reuse.
    fn page_transparency(&self) -> Option<bool> {
        None
    }
    /// Reuse the reader's text for panel titles even after the page display
    /// was evicted. Don't extract a text layer on the interface thread.
    fn figure_at(&self, _point: Point, _text: Option<&TextLayout>) -> Option<Figure> {
        None
    }
    fn diagram_pixels(&self, _area: Rect) -> Result<Bitmap> {
        Err(Error::Engine(
            "This page has no extractable diagram.".into(),
        ))
    }
    fn figure_pixels(
        &self,
        _image: crate::sharpen::ImageId,
        _edits: &[crate::sharpen::Enhancement],
    ) -> Result<Bitmap> {
        Err(Error::Engine("This page has no extractable image.".into()))
    }
    /// Everything that belongs to one image: the strips a scanner cut it
    /// into and the masks that shape it. `None` names every picture.
    fn whole_figure(
        &self,
        _image: Option<crate::sharpen::ImageId>,
    ) -> Result<Vec<crate::sharpen::ImageId>> {
        Ok(Vec::new())
    }
    /// The same image after the page itself changed.
    fn follow(
        &self,
        _image: crate::sharpen::ImageId,
        _by: crate::sharpen::Follow,
    ) -> Option<crate::sharpen::ImageId> {
        None
    }
    /// Read-only display variant. Called off the interface thread.
    fn sharpened(&self, _changes: &[crate::sharpen::Enhancement]) -> Result<Arc<dyn PageDisplay>> {
        Err(Error::Engine("This page cannot be sharpened.".into()))
    }
    /// Page bounds in points; the origin is the page's top-left.
    fn size(&self) -> Size;
    /// Renders `area` of the page at `scale` device pixels per point.
    fn render(&self, scale: f32, area: PixelRect) -> Result<Bitmap>;
    /// Screen tiles may use monitor-specific RGB. Keep render() portable
    /// for printing, exporting, copying and document analysis.
    fn render_for_display(&self, scale: f32, area: PixelRect) -> Result<Bitmap> {
        self.render(scale, area)
    }
    /// Image and painted backdrop bounds to keep in their original colors
    /// when changing the viewer's paper. None keeps the entire page.
    fn original_color_areas(&self) -> Option<&[OriginalColorArea]> {
        None
    }
    /// The page's text in reading order, one copy for all who ask.
    fn shared_text(&self) -> Result<Arc<TextLayout>>;
    fn text(&self) -> Result<TextLayout> {
        self.shared_text().map(Arc::unwrap_or_clone)
    }
    /// Every match of `needle` in reading order, matched as Find matches
    /// (ignoring case and accents; see [`crate::find`]).
    fn search(&self, needle: &str) -> Result<Vec<Hit>> {
        Ok(self.shared_text()?.search(needle))
    }
}

/// A region of the composited page whose colors carry meaning. Highlights
/// may have rounded ends with some unpainted paper inside their bounds.
#[derive(Clone, Copy, Debug)]
pub struct OriginalColorArea {
    pub rect: Rect,
    pub highlight: bool,
}

/// An RGBA image, 8 bits per channel, not premultiplied.
#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Bitmap({}x{})", self.width, self.height)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    pub target: Option<LinkTarget>,
    pub children: Vec<OutlineItem>,
}

/// What one of the opening pages says of a table of contents.
#[derive(Default)]
pub struct ContentsPage {
    pub(crate) cue: bool,
    pub(crate) destinations: usize,
    pub(crate) entries: Vec<OutlineItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub bounds: Rect,
    pub target: LinkTarget,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    /// A place in this document; `point` is the top-left to show, if given.
    Page {
        index: usize,
        point: Option<Point>,
    },
    Uri(String),
}

/// Scales pages to device pixels per point for a zoom level, where 1.0 is
/// "actual size" at 96 dpi.
pub fn zoom_to_scale(zoom: f32) -> f32 {
    zoom * 96.0 / 72.0
}

/// The page area in device pixels at `scale`. Rounds up, but not for
/// float error: a page 320.0001 pixels wide is 320 pixels, not 321 with a
/// blank last column.
pub fn page_pixels(size: Size, scale: f32) -> (u32, u32) {
    let pixels = |length: f32| (length * scale - 0.01).ceil().max(1.0) as u32;
    (pixels(size.width), pixels(size.height))
}
