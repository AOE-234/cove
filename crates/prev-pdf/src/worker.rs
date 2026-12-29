//! Threads around an engine: one document thread per open document, which
//! owns the (non-`Send`) document, and a shared render pool that turns page
//! displays into bitmaps and text layouts. Results arrive as futures.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use futures_channel::{mpsc as stream, oneshot};

use crate::annotation::{Annotation, Field, Removed, StampContent};
use crate::engine::{
    Bitmap, ContentsPage, CropBox, Document, Engine, Error, ExportOptions, Lifted, Link, Metadata,
    OutlineItem, PageDisplay, RemovedPage, Result, WriteStop,
};
use crate::geometry::{PixelRect, Rect, Size};
use crate::sharpen::Enhancements;
use crate::text::{Hit, TextLayout};
mod figures;
mod loop_actor;
mod protocol;
mod save_checked;
mod words;
pub(crate) use save_checked::opened_whole;
use words::{PageWords, ReadWords};

pub use protocol::*;

const DISPLAY_CACHE_PAGES: usize = 48;
/// Twice the main thread's: MuPDF calls itself once for each level of a nested
/// file. Only what is touched takes memory.
pub const WORKER_STACK: usize = 16 << 20;
/// Pages Find has open at once, waiting for or being read by a worker.
const SEARCH_AHEAD: usize = 16;
/// The longest a search holds up the other requests while it waits for a page.
const SEARCH_WAIT: Duration = Duration::from_millis(4);

/// A window asks for the contents a frame before its first page. The longest
/// the contents wait for that page.
const FIRST_PAGE_WAIT: Duration = Duration::from_millis(50);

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
                .stack_size(WORKER_STACK)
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

    /// Moves the jobs of `ticket` still waiting for a worker up to
    /// `priority`, if that runs them sooner, keeping their place among
    /// jobs of the same priority. Returns whether any was still waiting;
    /// a job already started or finished is left as it is.
    pub fn raise(&self, ticket: &Ticket, priority: u32) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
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
                let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    match queue.pop() {
                        Some(queued) if queued.ticket.is_cancelled() => continue,
                        Some(queued) => break queued,
                        None => {
                            queue = self
                                .available
                                .wait(queue)
                                .unwrap_or_else(|e| e.into_inner())
                        }
                    }
                }
            };
            // One page that cannot be drawn must not take a thread that draws
            // the pages of every open document with it.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(queued.job));
        }
    }

    pub fn submit<T: Send + 'static>(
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
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(QueuedJob {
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
        self.submit(priority, ticket, move || {
            display.render_for_display(scale, area)
        })
    }

    /// A transfer leaves this screen and must use portable colour values.
    pub fn render_portable(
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
    ) -> oneshot::Receiver<Result<Arc<TextLayout>>> {
        self.submit(priority, ticket, move || display.shared_text())
    }
}

/// A cheap, cloneable handle to a document thread. The thread ends when the
/// last handle is dropped.
#[derive(Clone)]
pub struct DocumentHandle {
    requests: mpsc::Sender<Request>,
    figures: figures::Shared,
    stamp: Arc<Mutex<Option<FileStamp>>>,
    in_front: Arc<Mutex<Vec<usize>>>,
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
        let in_front: Arc<Mutex<Vec<usize>>> = Arc::default();
        let read_first = Arc::clone(&in_front);
        let shared = figures.clone();
        // A crash note names the thread, so its name says nothing of the file.
        std::thread::Builder::new()
            .name("prev-document".into())
            .stack_size(WORKER_STACK)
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
                thread.in_front = read_first;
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
                in_front,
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

    /// The pages to read before any others asked for, the first one first.
    /// The others keep their place behind them; none is left out.
    pub fn read_first(&self, pages: Vec<usize>) {
        *self.in_front.lock().unwrap_or_else(|e| e.into_inner()) = pages;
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
        self.request(|sender| Request::Save(write, true, None, sender))
    }

    /// Saves without sharpened pictures. `typing` reaches the file while its
    /// editor stays open, but not the document's undo history.
    pub fn save_markup(
        &self,
        write: GuardedWriter,
        typing: Option<(usize, Edit)>,
    ) -> oneshot::Receiver<Result<()>> {
        self.request(|sender| Request::Save(write, false, typing.map(Box::new), sender))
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
        self.search_in_view(None, 0, needle, ticket)
    }

    /// Visits `origin`, the reader's page, and all later pages first, then
    /// steps back from it. Progress counts pages, not page numbers. Replaces
    /// only this view's previous query. Callers without a viewer still share
    /// the document's original search slot.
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
    /// The same, as [`PageWords`] has a page's.
    letters: String,
    ticket: Ticket,
    events: stream::UnboundedSender<SearchEvent>,
    pages: std::iter::Chain<std::ops::Range<usize>, std::iter::Rev<std::ops::Range<usize>>>,
    /// Pages handed to the search workers, in the order to report them.
    ahead: VecDeque<mpsc::Receiver<Found>>,
    searched: usize,
    total: usize,
}

/// What Find saw on one page.
struct Found {
    page: usize,
    hits: Vec<Hit>,
    needs_reading: bool,
}

/// Reads and matches the pages Find passes, for every open document.
fn search_pool() -> &'static RenderPool {
    static POOL: OnceLock<Arc<RenderPool>> = OnceLock::new();
    POOL.get_or_init(|| RenderPool::new(RenderPool::default_threads()))
}

/// The table of contents being looked for, and who asked.
struct ContentsSearch {
    read: Vec<ContentsPage>,
    asked: Vec<oneshot::Sender<Result<Vec<OutlineItem>>>>,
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
    contents: Option<ContentsSearch>,
    /// Find has just had its step, so the contents may have one.
    contents_turn: bool,
    words: ReadWords,
    /// Taken from the queue and not yet served, in order.
    waiting: VecDeque<Request>,
    in_front: Arc<Mutex<Vec<usize>>>,
    /// Counts the changes made to the document, in the order it made them.
    revision: u64,
    /// Set for good once the document must not write its file again.
    stopped: Option<WriteStop>,
    /// A failed page edit left the window and the document out of sync.
    page_order_lost: bool,
    /// A cancelled or undone draft still has to come off disk.
    typing_on_disk: bool,
    /// The file as it was checked after a redaction, until it is written.
    redacted: Option<Vec<u8>>,
}

/// Maps a failed or cancelled future result into the engine error type.
pub fn flatten<T>(result: std::result::Result<Result<T>, Canceled>) -> Result<T> {
    result.unwrap_or_else(|_| Err(Error::Closed))
}

#[cfg(test)]
mod identity_tests;
