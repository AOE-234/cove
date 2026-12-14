//! Threads around an engine: one document thread per open document, which
//! owns the (non-`Send`) document, and a shared render pool that turns page
//! displays into bitmaps and text layouts. Results arrive as futures.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use futures_channel::{mpsc as stream, oneshot};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    Bitmap, CropBox, Document, Engine, Error, ExportOptions, Lifted, Link, Metadata, OutlineItem,
    PageDisplay, RemovedPage, Result, WriteStop,
};
use crate::geometry::{PixelRect, Rect, Size};
use crate::sharpen::Enhancements;
use crate::text::{Hit, TextLayout};
mod figures;

const DISPLAY_CACHE_PAGES: usize = 48;

/// Marks work as no longer wanted. Cancelled jobs are skipped and their
/// futures resolve to `Err(Canceled)`.
#[derive(Debug, Clone, Default)]
pub struct Ticket(Arc<AtomicBool>);

impl Ticket {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Whether `other` is this ticket or a clone of it.
    pub fn is(&self, other: &Ticket) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub use oneshot::Canceled;

type Job = Box<dyn FnOnce() + Send>;

struct QueuedJob {
    priority: u32,
    sequence: u64,
    ticket: Ticket,
    job: Job,
}

impl PartialEq for QueuedJob {
    fn eq(&self, other: &Self) -> bool {
        (self.priority, self.sequence) == (other.priority, other.sequence)
    }
}

impl Eq for QueuedJob {}

impl PartialOrd for QueuedJob {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueuedJob {
    /// Lowest priority value first, then oldest first.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        Reverse((self.priority, self.sequence)).cmp(&Reverse((other.priority, other.sequence)))
    }
}

/// Worker threads shared by all documents.
pub struct RenderPool {
    queue: Mutex<BinaryHeap<QueuedJob>>,
    available: Condvar,
    sequence: AtomicU64,
}

impl RenderPool {
    pub fn new(threads: usize) -> Arc<Self> {
        let pool = Arc::new(Self {
            queue: Mutex::new(BinaryHeap::new()),
            available: Condvar::new(),
            sequence: AtomicU64::new(0),
        });
        for index in 0..threads.max(1) {
            let pool = Arc::clone(&pool);
            std::thread::Builder::new()
                .name(format!("prev-render-{index}"))
                .spawn(move || pool.run())
                .expect("spawn render thread");
        }
        pool
    }

    /// One thread fewer than the machine has, at most six.
    pub fn default_threads() -> usize {
        std::thread::available_parallelism()
            .map_or(2, |count| count.get().saturating_sub(1))
            .clamp(1, 6)
    }

    /// Whether no job is waiting for a worker.
    pub fn is_idle_queue(&self) -> bool {
        self.queue.lock().unwrap().is_empty()
    }

    /// Moves the jobs of `ticket` still waiting for a worker up to
    /// `priority`, if that runs them sooner, keeping their place among
    /// jobs of the same priority. Returns whether any was still waiting;
    /// a job already started or finished is left as it is.
    pub fn raise(&self, ticket: &Ticket, priority: u32) -> bool {
        let mut queue = self.queue.lock().unwrap();
        if !queue.iter().any(|queued| queued.ticket.is(ticket)) {
            return false;
        }
        let mut jobs = std::mem::take(&mut *queue).into_vec();
        for queued in &mut jobs {
            if queued.ticket.is(ticket) {
                queued.priority = queued.priority.min(priority);
            }
        }
        *queue = BinaryHeap::from(jobs);
        true
    }

    fn run(&self) {
        loop {
            let queued = {
                let mut queue = self.queue.lock().unwrap();
                loop {
                    match queue.pop() {
                        Some(queued) if queued.ticket.is_cancelled() => continue,
                        Some(queued) => break queued,
                        None => queue = self.available.wait(queue).unwrap(),
                    }
                }
            };
            (queued.job)();
        }
    }

    fn submit<T: Send + 'static>(
        &self,
        priority: u32,
        ticket: Ticket,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let job_ticket = ticket.clone();
        let job: Job = Box::new(move || {
            if !job_ticket.is_cancelled() {
                let _ = sender.send(work());
            }
        });
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        self.queue.lock().unwrap().push(QueuedJob {
            priority,
            sequence,
            ticket,
            job,
        });
        self.available.notify_one();
        receiver
    }

    /// Renders `area` of a page at `scale`. Lower `priority` runs first.
    pub fn render(
        &self,
        display: Arc<dyn PageDisplay>,
        scale: f32,
        area: PixelRect,
        priority: u32,
        ticket: Ticket,
    ) -> oneshot::Receiver<Result<Bitmap>> {
        self.submit(priority, ticket, move || display.render(scale, area))
    }

    pub fn text(
        &self,
        display: Arc<dyn PageDisplay>,
        priority: u32,
        ticket: Ticket,
    ) -> oneshot::Receiver<Result<TextLayout>> {
        self.submit(priority, ticket, move || display.text())
    }
}

/// What the UI needs to lay out a document.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentInfo {
    pub page_sizes: Vec<Size>,
    pub page_labels: Vec<Option<String>>,
    pub title: Option<String>,
    /// Empty until loaded with `DocumentHandle::outline`, which can be slow
    /// for large documents.
    pub outline: Vec<OutlineItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    Ready(DocumentInfo),
    NeedsPassword,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SearchEvent {
    /// Matches on one page; pages without matches are skipped.
    Matches {
        page: usize,
        hits: Vec<Hit>,
    },
    /// A page whose picture Find should read too (a scan, or letters the
    /// file does not name), sent as the search passes it.
    NeedsReading {
        page: usize,
    },
    /// Pages searched so far, out of the total.
    Progress {
        searched: usize,
        total: usize,
    },
    Finished,
}

/// Filled by the document thread before processing the next edit. An undo
/// queued while a removal reply is in flight can still use the exact object.
pub type RemovalToken = Arc<OnceLock<Removed>>;

/// A change to a page's annotations or form fields.
#[derive(Debug, Clone)]
pub enum Edit {
    Add(Annotation, Option<StampContent>),
    Update(Annotation, Option<StampContent>),
    Remove(String),
    Restore(Removed),
    RemoveForUndo(String, RemovalToken),
    RestoreAfterRemoval(RemovalToken),
    SetField { id: i32, value: String },
}

/// An applied edit. Its undo data survives even if reading back the page fails.
#[derive(Clone)]
pub struct Edited {
    pub page: usize,
    pub snapshot: Result<EditedPage>,
    /// Set when the edit removed an annotation, to undo it with.
    pub removed: Option<Removed>,
}

/// The display and interaction data read together after an edit.
#[derive(Clone)]
pub struct EditedPage {
    pub display: Arc<dyn PageDisplay>,
    pub markup: PageMarkup,
}

impl std::fmt::Debug for Edited {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Edited(page {})", self.page)
    }
}

/// A change to the document's pages. Page numbers are those before the
/// change.
#[derive(Debug, Clone)]
pub enum PageEdit {
    /// Turns pages clockwise by quarter turns; negative turns go back.
    Rotate {
        pages: Vec<usize>,
        quarter_turns: i32,
    },
    /// Takes pages out; the outcome holds them, to put back.
    Remove(Vec<usize>),
    /// Puts removed pages back, each at its index, lowest first.
    Restore(Vec<(usize, RemovedPage)>),
    /// Puts pages in a new order: `order[i]` is the page that goes to `i`.
    Reorder(Vec<usize>),
    InsertBlank {
        at: usize,
        size: Size,
    },
    /// Inserts every page of a PDF.
    Insert {
        at: usize,
        bytes: Arc<Vec<u8>>,
    },
    /// Crops pages to a rect in page space.
    Crop {
        pages: Vec<usize>,
        rect: Rect,
    },
    /// Gives pages back the crop boxes they had.
    SetCrop(Vec<(usize, CropBox)>),
    /// Applies every redaction mark. Cannot be undone.
    ApplyRedactions,
}

/// What a page edit returned, to undo it with.
#[derive(Debug, Clone, PartialEq)]
pub enum PageOutcome {
    Done,
    /// The removed pages with the index each had, lowest first.
    Removed(Vec<(usize, RemovedPage)>),
    Inserted {
        at: usize,
        count: usize,
    },
    /// The crop boxes the pages had.
    Cropped(Vec<(usize, CropBox)>),
    /// How many redaction marks were applied.
    Redacted(usize),
}

/// The document after a page edit.
#[derive(Debug, Clone)]
pub struct Restructured {
    pub info: DocumentInfo,
    pub outcome: PageOutcome,
    pub figures: Enhancements,
}

/// The revision of the file used to open or last save a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    #[cfg(unix)]
    pub dev: u64,
    #[cfg(unix)]
    pub ino: u64,
    #[cfg(unix)]
    pub mtime_sec: i64,
    #[cfg(unix)]
    pub mtime_nsec: i64,
    #[cfg(not(unix))]
    pub modified: Option<std::time::SystemTime>,
}

impl FileStamp {
    pub fn from_metadata(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            len: metadata.len(),
            #[cfg(unix)]
            dev: metadata.dev(),
            #[cfg(unix)]
            ino: metadata.ino(),
            #[cfg(unix)]
            mtime_sec: metadata.mtime(),
            #[cfg(unix)]
            mtime_nsec: metadata.mtime_nsec(),
            #[cfg(not(unix))]
            modified: metadata.modified().ok(),
        }
    }

    pub fn of_path(path: &Path) -> std::io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "the file is a symbolic link",
            ));
        }
        Ok(Self::from_metadata(&metadata))
    }
}

/// The writer must validate the staged bytes before publishing its new file.
pub type EnhancedWriter =
    Box<dyn FnOnce(&[u8], &dyn Fn(&[u8]) -> Result<()>) -> std::result::Result<(), String> + Send>;

/// Writes a saved document's bytes to its file.
pub type Writer = Box<dyn FnOnce(&[u8]) -> std::result::Result<(), String> + Send>;

/// Checks the expected revision when writing and returns the new revision.
pub type GuardedWriter = Box<
    dyn FnOnce(&[u8], Option<&FileStamp>) -> std::result::Result<Option<FileStamp>, String> + Send,
>;

/// Outcome of a rename performed on the document thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameMove {
    /// The file moved to `path`, which now has `identity`.
    Moved {
        path: PathBuf,
        identity: Option<FileStamp>,
    },
    /// The rename was refused or failed safely; the file stays at its old path.
    Refused(String),
    /// The file changed before or during the move: stop further writes so prev never
    /// writes over the wrong file.
    Stopped(String),
}

/// Moves the document's file on the document thread, given its current path
/// and the identity recorded when it was opened or last saved.
pub type Renamer = Box<dyn FnOnce(&std::path::Path, Option<FileStamp>) -> RenameMove + Send>;

/// Annotations of every page that has any.
pub type DocumentAnnotations = Vec<(usize, Vec<Annotation>)>;

/// A page's annotations and form fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageMarkup {
    pub annotations: Vec<Annotation>,
    pub fields: Vec<Field>,
}

enum Request {
    Markup(usize, oneshot::Sender<Result<PageMarkup>>),
    AllAnnotations(oneshot::Sender<Result<DocumentAnnotations>>),
    Edit(usize, Box<Edit>, oneshot::Sender<Result<Edited>>),
    Figures(u64, Enhancements),
    Save(GuardedWriter, bool, oneshot::Sender<Result<()>>),
    DiskMatchesOpened(oneshot::Sender<bool>),
    StopWrites,
    Rename(Renamer, oneshot::Sender<Result<RenameMove>>),
    Pages(PageEdit, oneshot::Sender<Result<Restructured>>),
    Extract(Vec<usize>, oneshot::Sender<Result<Vec<u8>>>),
    Lift(usize, String, oneshot::Sender<Result<Lifted>>),
    Draft(
        usize,
        Box<Annotation>,
        bool,
        oneshot::Sender<Result<Arc<dyn PageDisplay>>>,
    ),
    AnnotationLayer(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Metadata(oneshot::Sender<Metadata>),
    Export(ExportOptions, Writer, oneshot::Sender<Result<()>>),
    EnhancedCopy(
        crate::sharpen::Enhancements,
        EnhancedWriter,
        oneshot::Sender<Result<()>>,
    ),
    PrintCopy(oneshot::Sender<Result<Vec<u8>>>),
    Authenticate(String, oneshot::Sender<Result<Option<DocumentInfo>>>),
    Display(usize, oneshot::Sender<Result<Arc<dyn PageDisplay>>>),
    Links(usize, oneshot::Sender<Result<Vec<Link>>>),
    Outline(oneshot::Sender<Result<Vec<OutlineItem>>>),
    Search {
        view: Option<Ticket>,
        origin: usize,
        needle: String,
        ticket: Ticket,
        events: stream::UnboundedSender<SearchEvent>,
    },
}

/// A cheap, cloneable handle to a document thread. The thread ends when the
/// last handle is dropped.
#[derive(Clone)]
pub struct DocumentHandle {
    requests: mpsc::Sender<Request>,
    figures: figures::Shared,
    stamp: Arc<Mutex<Option<FileStamp>>>,
}

impl std::fmt::Debug for DocumentHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DocumentHandle")
    }
}

impl DocumentHandle {
    /// True only for handles to the very same serialized document worker.
    /// Matching path strings alone cannot distinguish a file replacement.
    pub fn same_document(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.stamp, &other.stamp)
    }

    /// Starts a document thread and opens `path` on it.
    pub fn open(
        engine: Arc<dyn Engine>,
        path: PathBuf,
    ) -> (Self, oneshot::Receiver<Result<Opened>>) {
        let (requests, receiver) = mpsc::channel();
        let (opened_sender, opened) = oneshot::channel();
        let shared_stamp = Arc::new(Mutex::new(None));
        let worker_stamp = Arc::clone(&shared_stamp);
        let figures = figures::Shared::default();
        let shared = figures.clone();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::thread::Builder::new()
            .name(format!("prev-doc-{name}"))
            .spawn(move || {
                let (document, stamp) = match engine.open_with_stamp(&path) {
                    Ok(opened) => opened,
                    Err(error) => {
                        let _ = opened_sender.send(Err(error));
                        return;
                    }
                };
                let mut thread = DocumentThread::new(document, engine, path, stamp, worker_stamp);
                thread.figures.shared = shared;
                let _ = opened_sender.send(if thread.document.needs_password() {
                    Ok(Opened::NeedsPassword)
                } else {
                    thread.info().map(Opened::Ready)
                });
                thread.run(receiver);
            })
            .expect("spawn document thread");
        (
            Self {
                requests,
                stamp: shared_stamp,
                figures,
            },
            opened,
        )
    }

    /// The on-disk identity last recorded when the document opened, saved, or
    /// renamed.
    pub fn last_stamp(&self) -> Option<FileStamp> {
        *self
            .stamp
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn request<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Request) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let _ = self.requests.send(make(sender));
        receiver
    }

    /// Resolves to `Ok(None)` when the password is wrong.
    pub fn authenticate(
        &self,
        password: String,
    ) -> oneshot::Receiver<Result<Option<DocumentInfo>>> {
        self.request(|sender| Request::Authenticate(password, sender))
    }

    pub fn display(&self, page: usize) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::Display(page, sender))
    }

    pub fn links(&self, page: usize) -> oneshot::Receiver<Result<Vec<Link>>> {
        self.request(|sender| Request::Links(page, sender))
    }

    pub fn outline(&self) -> oneshot::Receiver<Result<Vec<OutlineItem>>> {
        self.request(Request::Outline)
    }

    pub fn markup(&self, page: usize) -> oneshot::Receiver<Result<PageMarkup>> {
        self.request(|sender| Request::Markup(page, sender))
    }

    /// Annotations on every page that has any.
    pub fn all_annotations(&self) -> oneshot::Receiver<Result<DocumentAnnotations>> {
        self.request(Request::AllAnnotations)
    }

    /// Applies an edit and re-parses the page.
    pub fn edit(&self, page: usize, edit: Edit) -> oneshot::Receiver<Result<Edited>> {
        self.request(|sender| Request::Edit(page, Box::new(edit), sender))
    }

    /// Saves every edit so far. Later edits build on the validated bytes
    /// that were handed to `write`.
    ///
    /// The bytes are first opened as a document of their own, and `write`
    /// is not called unless that document has every page and asks for the
    /// same password. Once a save has failed no later save writes: each
    /// answers [`Error::WritesStopped`]. The edits stay in the open
    /// document, for exporting.
    pub fn save(&self, write: Writer) -> oneshot::Receiver<Result<()>> {
        self.save_guarded(Box::new(move |bytes, _| write(bytes).map(|()| None)))
    }

    /// Saves as in [`Self::save`], with the expected revision for the writer.
    pub fn save_guarded(&self, write: GuardedWriter) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Save(write, true, sender))
    }

    pub fn save_markup(&self, write: GuardedWriter) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Save(write, false, sender))
    }

    pub fn set_figures(&self, images: Enhancements) {
        let revision = self.figures.revision.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.requests.send(Request::Figures(revision, images));
    }

    pub fn figures_dirty(&self, images: &Enhancements) -> bool {
        *self.figures.saved.lock().unwrap_or_else(|e| e.into_inner()) != *images
    }

    pub fn figure_access(&self) -> (bool, bool) {
        self.figures.access.get().copied().unwrap_or_default()
    }

    /// Runs a file rename on the document thread, serialized with saves so no
    /// save can run during the move.
    pub fn rename(&self, move_file: Renamer) -> oneshot::Receiver<Result<RenameMove>> {
        self.request(|sender| Request::Rename(move_file, sender))
    }

    /// Stops writes to the original after the window detects a disk conflict.
    /// The open document stays available for edits and recovery exports.
    pub fn stop_writes(&self) {
        let _ = self.requests.send(Request::StopWrites);
    }

    /// Whether the path still holds the revision opened or last saved.
    pub fn disk_matches_opened(&self) -> oneshot::Receiver<bool> {
        self.request(Request::DiskMatchesOpened)
    }

    /// Changes the pages. Every page's display and markup must be fetched
    /// again afterwards.
    pub fn pages(&self, edit: PageEdit) -> oneshot::Receiver<Result<Restructured>> {
        self.request(|sender| Request::Pages(edit, sender))
    }

    /// The document information: title, author, dates and so on.
    pub fn metadata(&self) -> oneshot::Receiver<Metadata> {
        self.request(Request::Metadata)
    }

    /// The page split for moving annotation `id` on screen.
    pub fn lift(&self, page: usize, id: String) -> oneshot::Receiver<Result<Lifted>> {
        self.request(|sender| Request::Lift(page, id, sender))
    }

    /// Annotation `annotation.id` as `annotation` has it, alone on a
    /// transparent page, for showing it while its handles are dragged.
    /// `fresh` starts from the annotation as the document has it.
    pub fn draft(
        &self,
        page: usize,
        annotation: Annotation,
        fresh: bool,
    ) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::Draft(page, Box::new(annotation), fresh, sender))
    }

    /// The annotations of `page` alone, on a transparent page.
    pub fn annotation_layer(&self, page: usize) -> oneshot::Receiver<Result<Arc<dyn PageDisplay>>> {
        self.request(|sender| Request::AnnotationLayer(page, sender))
    }

    /// A new PDF with copies of `pages`, in that order.
    pub fn extract(&self, pages: Vec<usize>) -> oneshot::Receiver<Result<Vec<u8>>> {
        self.request(|sender| Request::Extract(pages, sender))
    }

    /// Writes the document, rewritten with `options`, through `write`.
    ///
    /// The export is made from a second document, so the open one keeps
    /// its file's password and structure for later saves: the open one
    /// copied whole, every edit included, or the pages chosen copied out.
    /// `write` is not called unless the export opens as a document of its
    /// own, with the password chosen (or none), and every page.
    pub fn export(&self, options: ExportOptions, write: Writer) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Export(options, write, sender))
    }

    /// A private copy including accepted edits. Does not save, rebase,
    /// or acknowledge a change to the open document.
    pub fn enhanced_copy(
        &self,
        edits: crate::sharpen::Enhancements,
        write: EnhancedWriter,
    ) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::EnhancedCopy(edits, write, sender))
    }

    /// The document as it is open, every edit asked before included, as a
    /// new unprotected PDF of all its pages, for printing: its layers show
    /// and hide as they do on screen, and pages taken out are not in it.
    /// The open document is only read.
    pub fn print_copy(&self) -> oneshot::Receiver<Result<Vec<u8>>> {
        self.request(Request::PrintCopy)
    }

    /// Streams matches page by page from the first page. Cancelling the
    /// ticket stops the search.
    pub fn search(&self, needle: String, ticket: Ticket) -> stream::UnboundedReceiver<SearchEvent> {
        self.search_from(0, needle, ticket)
    }

    /// Visit the reader's page and all later pages first, then step back
    /// from the reader's page. Progress counts pages, not page numbers.
    pub fn search_from(
        &self,
        origin: usize,
        needle: String,
        ticket: Ticket,
    ) -> stream::UnboundedReceiver<SearchEvent> {
        self.search_in_view(None, origin, needle, ticket)
    }

    /// Replace only this view's previous query. Callers without a viewer
    /// still share the document's original search slot.
    pub fn search_in_view(
        &self,
        view: Option<Ticket>,
        origin: usize,
        needle: String,
        ticket: Ticket,
    ) -> stream::UnboundedReceiver<SearchEvent> {
        let (events, receiver) = stream::unbounded();
        let _ = self.requests.send(Request::Search {
            view,
            origin,
            needle,
            ticket,
            events,
        });
        receiver
    }
}

struct ActiveSearch {
    view: Option<Ticket>,
    needle: String,
    ticket: Ticket,
    events: stream::UnboundedSender<SearchEvent>,
    pages: std::iter::Chain<std::ops::Range<usize>, std::iter::Rev<std::ops::Range<usize>>>,
    searched: usize,
    total: usize,
}

struct DocumentThread {
    document: Box<dyn Document>,
    figures: figures::Figures,
    engine: Arc<dyn Engine>,
    path: PathBuf,
    expected_stamp: Option<FileStamp>,
    shared_stamp: Arc<Mutex<Option<FileStamp>>>,
    /// The password that unlocked the document, to open it again.
    password: Option<String>,
    displays: HashMap<usize, Arc<dyn PageDisplay>>,
    recent: VecDeque<usize>,
    searches: VecDeque<ActiveSearch>,
    /// An edit was made since the document was read or last written.
    edited: bool,
    /// Set for good once the document must not write its file again.
    stopped: Option<WriteStop>,
}

impl DocumentThread {
    fn new(
        document: Box<dyn Document>,
        engine: Arc<dyn Engine>,
        path: PathBuf,
        expected_stamp: Option<FileStamp>,
        shared_stamp: Arc<Mutex<Option<FileStamp>>>,
    ) -> Self {
        *shared_stamp
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = expected_stamp;
        Self {
            document,
            figures: Default::default(),
            engine,
            path,
            expected_stamp,
            shared_stamp,
            password: None,
            displays: HashMap::new(),
            recent: VecDeque::new(),
            searches: VecDeque::new(),
            edited: false,
            stopped: None,
        }
    }

    fn info(&self) -> Result<DocumentInfo> {
        self.figures
            .shared
            .access
            .get_or_init(|| self.document.figure_access());
        let count = self.document.page_count()?;
        let page_sizes = self.document.page_sizes()?;
        Ok(DocumentInfo {
            page_sizes,
            page_labels: (0..count)
                .map(|index| self.document.page_label(index))
                .collect(),
            title: self.document.title(),
            outline: Vec::new(),
        })
    }

    fn display(&mut self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        if let Some(display) = self.displays.get(&page) {
            let display = Arc::clone(display);
            self.recent.retain(|recent| *recent != page);
            self.recent.push_back(page);
            return Ok(display);
        }
        let display = self.document.display(page)?;
        self.displays.insert(page, Arc::clone(&display));
        self.recent.push_back(page);
        while self.recent.len() > DISPLAY_CACHE_PAGES {
            if let Some(oldest) = self.recent.pop_front() {
                self.displays.remove(&oldest);
            }
        }
        Ok(display)
    }

    fn markup(&self, page: usize) -> Result<PageMarkup> {
        Ok(PageMarkup {
            annotations: self.document.annotations(page)?,
            fields: self.document.fields(page)?,
        })
    }

    fn edit(&mut self, page: usize, edit: Edit) -> Result<Edited> {
        let mut removed = None;
        match &edit {
            Edit::Add(annotation, content) => {
                self.document
                    .add_annotation(page, annotation, content.as_ref())?
            }
            Edit::Update(annotation, content) => {
                self.document
                    .update_annotation(page, annotation, content.as_ref())?
            }
            Edit::Remove(id) => removed = Some(self.document.remove_annotation(page, id)?),
            Edit::Restore(removed) => self.document.restore_annotation(page, removed)?,
            Edit::RemoveForUndo(id, token) => {
                let object = self.document.remove_annotation(page, id)?;
                let _ = token.set(object.clone());
                removed = Some(object);
            }
            Edit::RestoreAfterRemoval(token) => {
                let object = token.get().ok_or_else(|| {
                    Error::Engine(
                        "the annotation could not be restored because removal failed".into(),
                    )
                })?;
                self.document.restore_annotation(page, object)?;
            }
            Edit::SetField { id, value } => self.document.set_field(page, *id, value)?,
        }
        self.displays.remove(&page);
        self.recent.retain(|recent| *recent != page);
        let snapshot = self.display(page).and_then(|display| {
            Ok(EditedPage {
                display,
                markup: self.markup(page)?,
            })
        });
        // Radio groups and checkboxes can have widgets on other pages.
        // Keep ordinary text entry local. If the snapshot failed, play safe.
        if let Edit::SetField { id, .. } = edit {
            use crate::annotation::FieldKind;
            let field = snapshot
                .as_ref()
                .ok()
                .and_then(|saved| saved.markup.fields.iter().find(|field| field.id == id));
            if field.is_none_or(|f| matches!(f.kind, FieldKind::Radio | FieldKind::Checkbox)) {
                self.displays.retain(|&other, _| other == page);
                self.recent.retain(|&other| other == page);
            }
        }
        Ok(Edited {
            page,
            snapshot,
            removed,
        })
    }

    fn save(&mut self, write: GuardedWriter, explicit: bool) -> Result<()> {
        let explicit = explicit && !self.figures.superseded();
        let images = if explicit {
            &self.figures.active
        } else {
            &self.figures.baseline
        };
        let changed = *images != self.figures.baseline;
        if let Some(stop) = self.stopped {
            // With nothing since the file was read or last written, there
            // is nothing to lose; otherwise the edits are only here.
            return match self.edited || changed {
                true => Err(Error::WritesStopped(stop)),
                false => Ok(()),
            };
        }
        if !changed && !self.document.has_changes() {
            self.edited = false;
            return Ok(());
        }
        let result = self.save_checked(write, images.clone(), changed);
        if explicit && matches!(result, Ok(true)) {
            self.figures.acknowledge();
        }
        if result.is_err() {
            // MuPDF counts the save as made once it has produced the
            // bytes: its record of the file's last cross-reference table
            // now points into bytes the file may never have got, and a
            // later save would write a file that refers to itself in a
            // loop and opens with no pages. So no later save writes.
            self.stopped = Some(WriteStop::Failed);
        }
        result.map(|_| ())
    }

    fn save_checked(
        &mut self,
        write: GuardedWriter,
        images: Enhancements,
        changed: bool,
    ) -> Result<bool> {
        let markup = self.document.has_changes();
        let with_images = !images.is_empty() || !self.figures.baseline.is_empty();
        if with_images && (self.expected_stamp.is_none() || !self.document.figure_access().1) {
            return Err(Error::Engine(
                "Cannot safely replace images in this file. Export a copy instead.".into(),
            ));
        }
        let pages = self.document.page_count()?;
        let notes = notes_of(self.document.as_ref(), pages);
        let fields = field_values(self.document.as_ref(), pages)?;
        let bytes = self.document.save()?;
        let mut checked = self.check(&bytes, pages)?;
        // Every note the open document has must be in what would replace
        // the file (wish 162). A save that lost one is refused, and the
        // open document, which still has it, stays for an export.
        if !notes_kept(&notes, &notes_of(checked.as_ref(), pages)) {
            return Err(Error::SavedLostNotes);
        }
        if field_values(checked.as_ref(), pages)? != fields {
            return Err(Error::Engine(
                "The saved PDF did not keep every form field value.".into(),
            ));
        }
        // The worker always edits the current grade-bearing PDF with its
        // original resources intact. Never adopt the filtered PDF as that
        // base or a later edit would apply the filter twice.
        let materialize = |map: &Enhancements| -> Result<_> {
            let filtered = if map.is_empty() {
                None
            } else {
                Some(crate::sharpen::apply(&bytes, map, None)?)
            };
            let candidate =
                crate::sharpen::validate(filtered.as_deref().unwrap_or(&bytes), pages, None)?;
            figures::compare(self.document.as_ref(), candidate.as_ref(), pages)?;
            Ok(filtered)
        };
        let mut filtered = if with_images {
            materialize(&images)?
        } else {
            None
        };
        // An Undo may arrive while validating a textbook. Do not publish
        // the superseded filter. Still honor a grade due in the same save.
        let superseded = changed && self.figures.superseded();
        if superseded {
            if !markup {
                return Ok(false);
            }
            filtered = materialize(&self.figures.baseline)?;
        }
        let bytes = filtered.unwrap_or(bytes);
        // What the save left out of the file stays in memory, so an undo
        // after the save can still put it back (wish 181). If it cannot be
        // kept, the file is still right: an undo that needed it says it
        // cannot come back (wish 182), so the save goes on.
        if let Some(kept) = self.document.left_out()
            && let Err(error) = checked.carry(kept)
        {
            eprintln!("prev: what the save left out is not kept for undo: {error}");
        }
        // Keep the validated revision for later edits or recovery, even if
        // the writer refused it. Reading the path again could pick up a
        // different file and lose this window's edits.
        self.document = checked;
        let new_stamp = write(&bytes, self.expected_stamp.as_ref()).map_err(|error| {
            self.displays.clear();
            self.recent.clear();
            Error::Write(error)
        })?;
        self.set_expected_stamp(new_stamp);
        self.edited = false;
        Ok(!superseded)
    }

    fn set_expected_stamp(&mut self, stamp: Option<FileStamp>) {
        self.expected_stamp = stamp;
        *self
            .shared_stamp
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = stamp;
    }

    fn rename(&mut self, move_file: Renamer) -> Result<RenameMove> {
        if let Some(stop) = self.stopped {
            return Err(Error::WritesStopped(stop));
        }
        let outcome = move_file(&self.path, self.expected_stamp);
        match &outcome {
            RenameMove::Moved { path, identity } => {
                self.path = path.clone();
                self.set_expected_stamp(*identity);
            }
            RenameMove::Stopped(_) => {
                self.stopped = Some(WriteStop::Failed);
            }
            RenameMove::Refused(_) => {}
        }
        Ok(outcome)
    }

    /// The document `bytes` hold, if it opens without repair, asks for the
    /// password this one was unlocked with (or for none, as this one), and
    /// has `pages` pages.
    fn check(&self, bytes: &[u8], pages: usize) -> Result<Box<dyn Document>> {
        let mut copy = self
            .engine
            .open_bytes(bytes)
            .map_err(|_| Error::SavedUnreadable)?;
        let unlocked = match &self.password {
            Some(password) => copy.needs_password() && copy.authenticate(password),
            None => !copy.needs_password(),
        };
        if !unlocked || copy.page_count().ok() != Some(pages) || copy.was_repaired() {
            return Err(Error::SavedUnreadable);
        }
        Ok(copy)
    }

    /// Undo completed operations in reverse order if a later page rejects
    /// the command (for example, a crop outside a smaller page).
    fn page_batch<T, U>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        apply: impl Fn(&mut dyn Document, T) -> Result<U>,
        rollback: impl Fn(&mut dyn Document, &U) -> Result<()>,
    ) -> Result<Vec<U>> {
        let mut completed = Vec::new();
        for item in items {
            match apply(self.document.as_mut(), item) {
                Ok(undo) => completed.push(undo),
                Err(error) => {
                    for undo in completed.iter().rev() {
                        if rollback(self.document.as_mut(), undo).is_err() {
                            self.stopped = Some(WriteStop::Failed);
                            return Err(Error::WritesStopped(WriteStop::Failed));
                        }
                    }
                    return Err(error);
                }
            }
        }
        Ok(completed)
    }

    fn page_edit(&mut self, edit: PageEdit) -> Result<Restructured> {
        // Page numbers change, so nothing cached by number holds.
        self.displays.clear();
        self.recent.clear();
        for search in self.searches.drain(..) {
            search.ticket.cancel();
        }
        let mapping = self.figures.prepare(self.document.as_ref(), &edit)?;
        let outcome = match edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => {
                let turns = quarter_turns.rem_euclid(4);
                self.page_batch(
                    pages,
                    |doc, page| doc.rotate_page(page, turns).map(|()| page),
                    |doc, &page| doc.rotate_page(page, -turns),
                )?;
                PageOutcome::Done
            }
            PageEdit::Remove(mut pages) => {
                pages.sort_unstable();
                pages.dedup();
                if pages.len() >= self.document.page_count()? {
                    return Err(Error::Engine("a document needs at least one page".into()));
                }
                let mut removed = self.page_batch(
                    pages.into_iter().rev(),
                    |doc, page| doc.remove_page(page).map(|removed| (page, removed)),
                    |doc, (page, removed)| doc.restore_page(*page, removed),
                )?;
                removed.reverse();
                PageOutcome::Removed(removed)
            }
            PageEdit::Restore(pages) => {
                self.page_batch(
                    pages,
                    |doc, (at, page)| doc.restore_page(at, &page).map(|()| at),
                    |doc, &at| doc.remove_page(at).map(|_| ()),
                )?;
                PageOutcome::Done
            }
            PageEdit::Reorder(order) => {
                let mut sorted = order.clone();
                sorted.sort_unstable();
                if order.len() != self.document.page_count()? || !crate::pages::is_identity(&sorted)
                {
                    return Err(Error::Engine(
                        "the page order does not match the document".into(),
                    ));
                }
                self.page_batch(
                    crate::pages::moves(&order),
                    |doc, (from, to)| doc.move_page(from, to).map(|()| (to, from)),
                    |doc, &(from, to)| doc.move_page(from, to),
                )?;
                PageOutcome::Done
            }
            PageEdit::InsertBlank { at, size } => {
                self.document.insert_blank_page(at, size)?;
                PageOutcome::Inserted { at, count: 1 }
            }
            PageEdit::Insert { at, bytes } => {
                let count = self.document.insert_document(at, &bytes)?;
                PageOutcome::Inserted { at, count }
            }
            PageEdit::Crop { pages, rect } => {
                let before = self.page_batch(
                    pages,
                    |doc, page| doc.crop_page(page, rect).map(|crop| (page, crop)),
                    |doc, (page, crop)| doc.set_crop_box(*page, crop).map(|_| ()),
                )?;
                PageOutcome::Cropped(before)
            }
            PageEdit::SetCrop(crops) => {
                let before = self.page_batch(
                    crops,
                    |doc, (page, crop)| doc.set_crop_box(page, &crop).map(|old| (page, old)),
                    |doc, (page, crop)| doc.set_crop_box(*page, crop).map(|_| ()),
                )?;
                PageOutcome::Cropped(before)
            }
            PageEdit::ApplyRedactions => PageOutcome::Redacted(self.document.apply_redactions()?),
        };
        self.figures.remap(mapping, &outcome);
        Ok(Restructured {
            figures: self.figures.active.clone(),
            info: self.info()?,
            outcome,
        })
    }

    fn enhanced_copy(
        &self,
        edits: crate::sharpen::Enhancements,
        write: EnhancedWriter,
    ) -> Result<()> {
        if edits.values().all(Vec::is_empty) {
            return Err(Error::Engine("No images are sharpened.".into()));
        }
        if !self.document.figure_access().1 {
            return Err(Error::PasswordProtected);
        }
        let password = self.password.as_deref();
        let bytes = crate::sharpen::apply(&self.document.copy_whole()?, &edits, password)?;
        let pages = self.document.page_count()?;
        let validate = |staged: &[u8]| {
            let copy = crate::sharpen::validate(staged, pages, password)?;
            figures::compare(self.document.as_ref(), copy.as_ref(), pages)?;
            if !notes_kept(
                &notes_of(self.document.as_ref(), pages),
                &notes_of(copy.as_ref(), pages),
            ) {
                return Err(Error::SavedLostNotes);
            }
            Ok(())
        };
        write(&bytes, &validate).map_err(Error::Write)
    }

    fn export(&mut self, options: &ExportOptions, write: Writer) -> Result<()> {
        let pages = match &options.pages {
            Some(pages) => pages.len(),
            None => self.document.page_count()?,
        };
        // Chosen pages are copied into a new document; the open one is
        // only read. A whole-document export rewrites the document it is
        // given, changing its structure and encryption, after which a save
        // of it would damage its file and could give it the copy's
        // password; so it is given a copy of the open one, never the open
        // one itself.
        let bytes = if !self.figures.active.is_empty() {
            self.figure_copy()?.export(options)?
        } else if options.pages.is_some() {
            self.document.export(options)?
        } else {
            self.copy_whole()?.1.export(options)?
        };
        self.check_export(&bytes, options, pages)?;
        write(&bytes).map_err(Error::Engine)
    }

    /// Whether an export's `bytes` open as a document of their own,
    /// without repair, asking for the password chosen for it (or for
    /// none), with `pages` pages.
    fn check_export(&self, bytes: &[u8], options: &ExportOptions, pages: usize) -> Result<()> {
        let failed = || Error::Engine("the copy did not come out as it should".into());
        let mut copy = self.engine.open_bytes(bytes).map_err(|_| failed())?;
        let unlocked = match options.password.as_deref().filter(|p| !p.is_empty()) {
            Some(password) => copy.needs_password() && copy.authenticate(password),
            None => !copy.needs_password(),
        };
        if !unlocked || copy.page_count().ok() != Some(pages) || copy.was_repaired() {
            return Err(failed());
        }
        Ok(())
    }

    /// The open document copied whole into a new one, every edit
    /// included, unprotected, and that copy read back: it must open
    /// without a password and have every page. The open document is only
    /// read.
    fn copy_whole(&self) -> Result<(Vec<u8>, Box<dyn Document>)> {
        let pages = self.document.page_count()?;
        let bytes = self.document.copy_whole()?;
        let copy = self.engine.open_bytes(&bytes)?;
        if copy.needs_password() || copy.page_count()? != pages {
            return Err(Error::Engine(
                "the copy of the document did not come out whole".into(),
            ));
        }
        Ok((bytes, copy))
    }

    /// Every page of the open document, as they are now, copied page by
    /// page into a new unprotected document, for printing: what the
    /// document's catalog points to beyond its pages (bookmarks to pages
    /// taken out, say) is left behind.
    fn print_copy(&self) -> Result<Vec<u8>> {
        let pages: Vec<usize> = (0..self.document.page_count()?).collect();
        let bytes = self.extract_visible(&pages)?;
        let copy = self.engine.open_bytes(&bytes)?;
        if copy.needs_password() || copy.page_count()? != pages.len() {
            return Err(Error::Engine(
                "the copy for printing did not come out whole".into(),
            ));
        }
        Ok(bytes)
    }

    fn run(&mut self, requests: mpsc::Receiver<Request>) {
        loop {
            // Serve requests first; search one page whenever the queue is idle.
            let request = if !self.searches.is_empty() {
                match requests.recv_timeout(Duration::ZERO) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match requests.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            };
            match request {
                Some(request) => self.handle(request),
                None => self.search_next_page(),
            }
        }
    }

    fn handle(&mut self, request: Request) {
        match request {
            Request::Authenticate(password, reply) => {
                let result = if self.document.authenticate(&password) {
                    self.password = Some(password);
                    self.info().map(Some)
                } else {
                    Ok(None)
                };
                let _ = reply.send(result);
            }
            Request::Display(page, reply) => {
                let _ = reply.send(self.display(page));
            }
            Request::Links(page, reply) => {
                let _ = reply.send(self.document.links(page));
            }
            Request::Outline(reply) => {
                let _ = reply.send(self.document.outline());
            }
            Request::Markup(page, reply) => {
                let _ = reply.send(self.markup(page));
            }
            Request::AllAnnotations(reply) => {
                let result = self.document.page_count().and_then(|count| {
                    let mut pages = Vec::new();
                    for page in 0..count {
                        let annotations = self.document.annotations(page)?;
                        if !annotations.is_empty() {
                            pages.push((page, annotations));
                        }
                    }
                    Ok(pages)
                });
                let _ = reply.send(result);
            }
            Request::Edit(page, edit, reply) => {
                self.edited = true;
                let _ = reply.send(self.edit(page, *edit));
            }
            Request::Figures(revision, map) => {
                self.figures.revision = revision;
                self.figures.active = map;
            }
            Request::Save(write, explicit, reply) => {
                let _ = reply.send(self.save(write, explicit));
            }
            Request::Rename(move_file, reply) => {
                let _ = reply.send(self.rename(move_file));
            }
            Request::StopWrites => {
                self.stopped.get_or_insert(WriteStop::Failed);
            }
            Request::DiskMatchesOpened(reply) => {
                let _ = reply.send(FileStamp::of_path(&self.path).ok() == self.expected_stamp);
            }
            Request::Pages(edit, reply) => {
                self.edited = true;
                let _ = reply.send(self.page_edit(edit));
            }
            Request::Metadata(reply) => {
                let _ = reply.send(self.document.metadata());
            }
            Request::Lift(page, id, reply) => {
                let _ = reply.send(self.document.lift_annotation(page, &id));
            }
            Request::Draft(page, annotation, fresh, reply) => {
                let _ = reply.send(self.document.draft_annotation(page, &annotation, fresh));
            }
            Request::AnnotationLayer(page, reply) => {
                let _ = reply.send(self.document.annotation_layer(page));
            }
            Request::Extract(pages, reply) => {
                let _ = reply.send(self.extract_visible(&pages));
            }
            Request::Export(options, write, reply) => {
                let _ = reply.send(self.export(&options, write));
            }
            Request::EnhancedCopy(edits, write, reply) => {
                let _ = reply.send(self.enhanced_copy(edits, write));
            }
            Request::PrintCopy(reply) => {
                let _ = reply.send(self.print_copy());
            }
            Request::Search {
                view,
                origin,
                needle,
                ticket,
                events,
            } => {
                self.searches.retain(|s| {
                    let same = match (&s.view, &view) {
                        (None, None) => true,
                        (Some(a), Some(b)) => a.is(b),
                        _ => false,
                    };
                    if same {
                        s.ticket.cancel();
                    }
                    !s.ticket.is_cancelled() && !s.events.is_closed()
                });
                let total = self.document.page_count().unwrap_or(0);
                let origin = origin.min(total.saturating_sub(1));
                self.searches.push_back(ActiveSearch {
                    view,
                    needle,
                    ticket,
                    events,
                    pages: (origin..total).chain((0..origin).rev()),
                    searched: 0,
                    total,
                });
            }
        }
    }

    fn search_next_page(&mut self) {
        let Some(mut search) = self.searches.pop_front() else {
            return;
        };
        if search.ticket.is_cancelled() || search.events.is_closed()
            || search.view.as_ref().is_some_and(Ticket::is_cancelled)
        {
            return;
        }
        let Some(page) = search.pages.next() else {
            let _ = search.events.unbounded_send(SearchEvent::Finished);
            return;
        };
        search.searched += 1;
        // Remember the page the reader asked about. A long background
        // sweep may fill free slots but must not push reading pages out.
        let display = if search.searched == 1 || self.displays.len() < DISPLAY_CACHE_PAGES {
            self.display(page)
        } else if let Some(cached) = self.displays.get(&page) {
            Ok(Arc::clone(cached))
        } else {
            self.document.display(page)
        };
        let hits = display
            .as_ref()
            .ok()
            .and_then(|display| display.search(&search.needle).ok())
            .unwrap_or_default();
        let matched = !hits.is_empty();
        if matched {
            let _ = search
                .events
                .unbounded_send(SearchEvent::Matches { page, hits });
        }
        if display.is_ok_and(|display| display.needs_reading(matched).unwrap_or(false)) {
            let _ = search
                .events
                .unbounded_send(SearchEvent::NeedsReading { page });
        }
        let _ = search.events.unbounded_send(SearchEvent::Progress {
            searched: search.searched,
            total: search.total,
        });
        self.searches.push_back(search);
    }
}

/// Whole saves preserve widget numbers. Compare the actual values, including
/// empty fields, without depending on the order of widgets on a page.
fn field_values(document: &dyn Document, pages: usize) -> Result<Vec<(usize, i32, String)>> {
    let mut values = Vec::new();
    for page in 0..pages {
        for field in document.fields(page)? {
            values.push((page, field.id, field.value));
        }
    }
    values.sort_unstable();
    Ok(values)
}

/// Each page's notes, to tell whether a saved copy kept them: a note with
/// a name by its name, others by their kind, as their object numbers can
/// change when a whole file is rewritten. `None` for a page whose notes
/// could not be read.
fn notes_of(document: &dyn Document, pages: usize) -> Vec<Option<Vec<String>>> {
    (0..pages)
        .map(|page| {
            document.annotations(page).ok().map(|notes| {
                let mut marks: Vec<String> = notes.iter().map(note_mark).collect();
                marks.sort();
                marks
            })
        })
        .collect()
}

fn note_mark(note: &crate::annotation::Annotation) -> String {
    if note.named {
        format!("named {}", note.id)
    } else {
        let kind = format!("{:?}", note.kind);
        kind.split(['(', '{', ' '])
            .next()
            .unwrap_or_default()
            .to_owned()
    }
}

/// Whether every note of `open` is in `saved`, page by page. A page the
/// open document could not read is not compared; notes the saved copy
/// gained (a pop-up MuPDF adds) are not a loss.
fn notes_kept(open: &[Option<Vec<String>>], saved: &[Option<Vec<String>>]) -> bool {
    open.iter().zip(saved).all(|(open, saved)| {
        let Some(open) = open else {
            return true;
        };
        let Some(saved) = saved else {
            return open.is_empty();
        };
        // Both are sorted: each of `open` must be matched in `saved`.
        let mut rest = saved.iter();
        open.iter().all(|mark| rest.any(|kept| kept == mark))
    })
}

/// Maps a failed or cancelled future result into the engine error type.
pub fn flatten<T>(result: std::result::Result<Result<T>, Canceled>) -> Result<T> {
    result.unwrap_or_else(|_| Err(Error::Closed))
}

#[cfg(all(test, unix))]
mod identity_tests {
    use super::*;
    use crate::annotation::{Annotation, Kind, new_id};
    use crate::mupdf_engine::MupdfEngine;
    use futures::executor::block_on;

    fn sample_pdf() -> Vec<u8> {
        let mut doc = crate::PictureDocument::new();
        let bitmap = Bitmap {
            width: 8,
            height: 8,
            pixels: vec![255; 8 * 8 * 4],
        };
        doc.add(
            &bitmap,
            Size::new(200.0, 200.0),
            Rect::new(0.0, 0.0, 200.0, 200.0),
        )
        .unwrap();
        doc.finish().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn stamp_does_not_follow_a_link_back_to_the_open_file() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("paper.pdf");
        let link = dir.path().join("alias.pdf");
        fs::write(&original, sample_pdf()).unwrap();
        std::os::unix::fs::symlink(&original, &link).unwrap();
        assert!(FileStamp::of_path(&link).is_err());
        assert!(FileStamp::of_path(&original).is_ok());
    }

    #[test]
    fn worker_records_identity_at_open_and_after_save_and_updates_on_rename() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("paper.pdf");
        let new = dir.path().join("graded.pdf");
        std::fs::write(&old, sample_pdf()).unwrap();
        let open_id = FileStamp::of_path(&old).unwrap();

        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), old.clone());
        assert!(matches!(flatten(block_on(opened)), Ok(Opened::Ready(_))));
        assert_eq!(handle.last_stamp(), Some(open_id));

        // First rename probe sees the identity recorded at open.
        let seen = flatten(block_on(handle.rename(Box::new(move |path, identity| {
            assert_eq!(path, old.as_path());
            assert_eq!(identity, Some(open_id));
            RenameMove::Refused("probe".into())
        }))))
        .unwrap();
        assert_eq!(seen, RenameMove::Refused("probe".into()));

        // An edit + save replaces the file atomically (new inode/size) and refreshes identity.
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 40.0, 40.0));
        note.contents = "95".into();
        flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
        let old_for_save = dir.path().join("paper.pdf");
        flatten(block_on(handle.save_guarded(Box::new(
            move |bytes, expected| {
                assert_eq!(expected, Some(&open_id));
                let tmp = old_for_save.with_extension("tmp");
                std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &old_for_save).map_err(|e| e.to_string())?;
                FileStamp::of_path(&old_for_save)
                    .map(Some)
                    .map_err(|e| e.to_string())
            },
        ))))
        .unwrap();
        let saved_id = FileStamp::of_path(&dir.path().join("paper.pdf")).unwrap();
        assert_ne!(saved_id.ino, open_id.ino);
        assert_eq!(handle.last_stamp(), Some(saved_id));

        // Move the file via Request::Rename and confirm worker path + identity update.
        let new_for_move = new.clone();
        let moved = flatten(block_on(handle.rename(Box::new(move |path, identity| {
            assert_eq!(identity, Some(saved_id));
            std::fs::rename(path, &new_for_move).unwrap();
            let after = FileStamp::of_path(&new_for_move).unwrap();
            RenameMove::Moved {
                path: new_for_move,
                identity: Some(after),
            }
        }))))
        .unwrap();
        let moved_id = FileStamp::of_path(&new).unwrap();
        assert_eq!(
            moved,
            RenameMove::Moved {
                path: new.clone(),
                identity: Some(moved_id),
            }
        );
        assert_eq!(handle.last_stamp(), Some(moved_id));
        assert!(block_on(handle.disk_matches_opened()).unwrap());

        // A subsequent rename sees the new path and updated identity.
        let new_check = new.clone();
        let probe = flatten(block_on(handle.rename(Box::new(move |path, identity| {
            assert_eq!(path, new_check.as_path());
            assert_eq!(identity, Some(moved_id));
            RenameMove::Refused("ok".into())
        }))))
        .unwrap();
        assert_eq!(probe, RenameMove::Refused("ok".into()));
    }

    #[test]
    fn rename_stopped_latches_writes_stopped_on_worker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paper.pdf");
        std::fs::write(&path, sample_pdf()).unwrap();

        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
        assert!(matches!(flatten(block_on(opened)), Ok(Opened::Ready(_))));

        let stopped =
            flatten(block_on(handle.rename(Box::new(|_, _| {
                RenameMove::Stopped("swap detected".into())
            }))))
            .unwrap();
        assert_eq!(stopped, RenameMove::Stopped("swap detected".into()));

        // A later edit and save must refuse with WritesStopped(Failed) without calling Writer.
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10.0, 10.0, 40.0, 40.0));
        note.contents = "99".into();
        flatten(block_on(handle.edit(0, Edit::Add(note, None)))).unwrap();
        let result = flatten(block_on(handle.save(Box::new(|_| {
            panic!("writer must not be called after RenameMove::Stopped");
        }))));
        assert_eq!(result, Err(Error::WritesStopped(WriteStop::Failed)));

        // Another rename also refuses with WritesStopped(Failed).
        let again = flatten(block_on(handle.rename(Box::new(|_, _| {
            panic!("renamer must not be called after WritesStopped");
        }))));
        assert_eq!(again, Err(Error::WritesStopped(WriteStop::Failed)));
    }
}
