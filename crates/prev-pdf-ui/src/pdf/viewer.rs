//! State of one PDF window: layout, caches, selection and search, and the
//! scheduling that keeps visible tiles rendered.

mod navigation;
mod ocr;
mod overview;
mod render;
mod search;
mod selection;
mod state;
mod tile_cache;
mod update;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Task;
use iced::widget::image::Handle;
use prev_chrome::page_area::ZOOM_STEP;
use prev_pdf::engine::{Bitmap, Link, LinkTarget, PageDisplay};
use prev_pdf::geometry::{PixelRect, Point, Quad, Rect, Size};
use prev_pdf::text::{Hit, Selection, TextLayout};
use prev_pdf::worker::{DocumentHandle, DocumentInfo, RenderPool, SearchEvent, Ticket};

use super::layout::{self, Area, Fit, Layout, ViewMode};
use super::{PaperMode, paper};

/// How many jumps Back remembers.
const HISTORY: usize = 100;

pub use pages::Pick;
use prev_pdf::worker::{Edited, PageMarkup, Restructured};

#[cfg(test)]
pub(super) use super::test_fixtures as fixture;

#[cfg(test)]
mod edit_history_tests;
pub mod editing;
#[cfg(test)]
#[path = "../../../test_rng.rs"]
mod random;
mod siblings;
pub(super) use siblings::SharedChange;
pub mod pages;
mod sections;
pub use editing::{Editing, FieldEdit, TextEdit};

/// Device pixels across a page preview, used until sharp tiles arrive and
/// for sidebar thumbnails.
const PREVIEW_WIDTH: f32 = 768.0;
/// A link peek's width on screen, in points, and how much of the page it
/// shows from the link's target down, in page points.
pub const PEEK_WIDTH: f32 = 400.0;
const PEEK_DEPTH: f32 = 230.0;

/// A force click's peek at where a link goes, as in Preview: a slice of
/// the target page from the link's point down, over the page.
#[derive(Debug, Clone)]
pub struct Peek {
    pub page: usize,
    pub point: Option<Point>,
    /// The document-space point force-clicked.
    pub anchor: (f32, f32),
    /// The slice's size in page points.
    pub size: (f32, f32),
    pub image: Option<Handle>,
    generation: u64,
}
/// Render pool priority of a page's text, for selection: after the
/// visible pages' sharp tiles, which start at 16.
const TEXT_PRIORITY: u32 = 1024;
/// How far, in logical pixels, pages may pass the view's edge and still
/// count as fitting, or the view stop short of where a zoom asked it to
/// be and still count as there: float error, not a real difference.
const FITS_SLACK: f32 = 0.01;
/// Logical pixels inside the view's edge where a drag starts scrolling.
const EDGE_ZONE: f32 = 6.0;
/// Pixels scrolled per step for each pixel the pointer is into that zone
/// or past the edge, up to `EDGE_STEP_MAX`.
const EDGE_SPEED: f32 = 0.175;
const EDGE_STEP_MAX: f32 = 12.0;
/// Time between scrolling steps at the edge: one frame.
const EDGE_TICK: Duration = Duration::from_nanos(8_333_333);
const LATENCY_SAMPLES: usize = 4096;
/// How many other zooms' tiles may stand in for a page at once while its
/// own render.
const STAND_IN_ZOOMS: usize = 3;
/// Delay only speculative work while the zoom moves.
const ZOOM_STILL: Duration = Duration::from_millis(18);
/// Scans benefit from drawing tiles side by side (some 20 ms each on an
/// M5 Pro, against half a millisecond for a typed page).
const SLOW_TILE: Duration = Duration::from_millis(4);
/// The same for the page's first tile, which may also load its fonts: a
/// typed page's takes some 0.6 ms (2.8 at most), a scanned page's 9 to 12.
const SLOW_FIRST_TILE: Duration = Duration::from_millis(5);

/// Tiles are drawn ahead of a scroll by at least this many screens, more
/// the faster it goes, up to [`AHEAD_MOST`]; and kept this far behind.
const AHEAD_LEAST: f32 = 1.0;
const AHEAD_MOST: f32 = 3.0;
const BEHIND: f32 = 0.5;
/// Scroll speed, in points a second, that adds one more screen ahead.
const AHEAD_SPEED: f32 = 3000.0;
/// Priority of tiles drawn ahead: after every visible tile and preview,
/// before text.
/// After everything for the view, its text included: a tile drawn ahead
/// never holds up one in view.
const AHEAD_PRIORITY: u32 = 4096;
/// How long after its last move the view counts as at rest.
const SCROLL_RESTED: Duration = Duration::from_millis(250);

/// The one thread that draws the tiles of pages with cheap tiles, such as
/// typed pages, one after another, shared by every window. Drawn side by
/// side, those tiles mostly wait for each other inside MuPDF: a typed
/// screen takes 19 ms on one thread and 106 ms on fourteen.
fn one_at_a_time() -> Arc<RenderPool> {
    static POOL: std::sync::OnceLock<Arc<RenderPool>> = std::sync::OnceLock::new();
    Arc::clone(POOL.get_or_init(|| RenderPool::new(1)))
}

/// Keep text extraction and overview crawls out of the visible tile queue.
fn background_pool() -> Arc<RenderPool> {
    static POOL: std::sync::OnceLock<Arc<RenderPool>> = std::sync::OnceLock::new();
    Arc::clone(POOL.get_or_init(|| RenderPool::new(1)))
}

/// How long a page's tiles take to draw, as measured on the one-at-a-time
/// thread, where they do not wait for each other.
#[derive(Default)]
struct TileCost {
    drawn: std::sync::atomic::AtomicU32,
    late: std::sync::atomic::AtomicBool,
    slow: std::sync::atomic::AtomicBool,
}

impl TileCost {
    fn record(&self, took: Duration) {
        use std::sync::atomic::Ordering;
        let prior = self.drawn.fetch_add(1, Ordering::Relaxed);
        let late = took
            > if prior == 0 {
                SLOW_FIRST_TILE
            } else {
                SLOW_TILE
            };
        // Keep the two opening probes decisive for scans. Once a page has
        // proved cheap, require two slow draws in a row. A single scheduling
        // pause otherwise sends this page and its neighbors to workers that
        // spend their time waiting for one another in MuPDF's glyph cache.
        let confirmed = prior < 2 || self.late.swap(late, Ordering::Relaxed);
        if late && confirmed {
            self.slow.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the page's tiles are slow, cheap, or not yet known.
    fn slow(&self) -> Option<bool> {
        use std::sync::atomic::Ordering;
        if self.slow.load(Ordering::Relaxed) {
            Some(true)
        } else if self.drawn.load(Ordering::Relaxed) >= 2 {
            Some(false)
        } else {
            None
        }
    }
}

/// On macOS a short scheduling pause can cost more than an entire scan
/// tile. Only actual work by the drawing thread benefits from parallelism.
#[expect(unsafe_code, reason = "Read thread CPU time from the system clock")]
pub(super) fn thread_cpu_time() -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: The current thread owns the clock, and time is writable for
    // the duration of the call. Only read the result on success.
    let status = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    (status == 0).then(|| Duration::new(time.tv_sec as u64, time.tv_nsec as u32))
}

/// A page whose renders are timed into its [`TileCost`].
struct Timed {
    display: Arc<dyn PageDisplay>,
    cost: Arc<TileCost>,
}

impl PageDisplay for Timed {
    fn size(&self) -> Size {
        self.display.size()
    }

    fn render(&self, scale: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
        let started = Instant::now();
        let cpu = thread_cpu_time();
        let bitmap = self.display.render_for_display(scale, area);
        let took = started.elapsed();
        let took = cpu
            .and_then(|start| thread_cpu_time()?.checked_sub(start))
            .unwrap_or(took);
        self.cost.record(took);
        bitmap
    }

    fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
        self.display.text()
    }

    fn search(&self, needle: &str) -> prev_pdf::engine::Result<Vec<Hit>> {
        self.display.search(needle)
    }
}

#[derive(Clone)]
pub struct SharedDisplay(pub Arc<dyn PageDisplay>);

impl std::fmt::Debug for SharedDisplay {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PageDisplay")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileKey {
    pub page: usize,
    /// Bumped each time the page changes, so older tiles can stand in
    /// until the new ones arrive.
    pub generation: u32,
    /// Device pixels per point, times 1000.
    pub scale: u32,
    pub x: i32,
    pub y: i32,
}

// Page is the first component of TileKey's sort order.
fn page_tiles(page: usize) -> std::ops::RangeInclusive<TileKey> {
    TileKey {
        page,
        generation: 0,
        scale: 0,
        x: i32::MIN,
        y: i32::MIN,
    }..=TileKey {
        page,
        generation: u32::MAX,
        scale: u32::MAX,
        x: i32::MAX,
        y: i32::MAX,
    }
}

fn scale_key(scale: f32) -> u32 {
    (scale * 1000.0).round() as u32
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Granularity {
    Character,
    Word,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSelection {
    pub anchor: (usize, Point),
    pub focus: (usize, Point),
    pub granularity: Granularity,
}

impl TextSelection {
    fn includes_page(self, page: usize) -> bool {
        let (a, b) = (self.anchor.0, self.focus.0);
        (a.min(b)..=a.max(b)).contains(&page)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zoom {
    In,
    Out,
    ActualSize,
    FitWidth,
    FitPage,
    /// Multiply by a factor around a point in the view (logical pixels).
    By {
        factor: f32,
        anchor: (f32, f32),
    },
    /// A zoom, where 1.0 is actual size, around the middle of the view.
    To(f32),
}

/// Page moves invalidate any reply about a numbered page. A change of
/// paper invalidates only pictures, even if they finished before the
/// switch and are waiting to be delivered.
#[derive(Debug, Clone)]
pub struct Revision {
    alive: Ticket,
    pages: u64,
    pictures: Option<Ticket>,
    read: Option<(usize, u64)>,
}

#[derive(Debug, Clone)]
pub enum PdfMessage {
    /// The visible part of the document, in document space.
    ViewChanged(Area),
    UserViewChanged(Area),
    /// Fallback from the canvas, which sees the drawn, whole-pixel translation.
    CanvasView(Area),
    DeviceScale(f32),
    DisplayReady(usize, Option<SharedDisplay>),
    /// A page's preview, drawn from the page at this markup generation.
    PreviewReady(usize, u32, Option<Handle>),
    OverviewsReady(Vec<(usize, u32, Handle)>),
    /// A tile drawn, or not, for the request with this ticket.
    TileReady(TileKey, Ticket, Option<(Handle, usize)>),
    /// A page's text, read from this parsed page.
    TextReady(
        usize,
        SharedDisplay,
        Option<Arc<TextLayout>>,
        Option<Ticket>,
    ),
    /// On-device Live Text OCR finished for `page`.
    OcrReady {
        page: usize,
        read_from: SharedDisplay,
        result: Result<Arc<TextLayout>, String>,
        manual: bool,
    },
    /// Manually run Live Text OCR on `page` (replacing any bad embedded text).
    RecognizePageText(usize),
    /// Revert `page` from Live Text OCR back to the PDF's own text layer.
    UseNativePageText(usize),
    /// One scanned page processed during scan-aware Find.
    SearchOcrPage {
        generation: u64,
        page: usize,
        read_from: SharedDisplay,
        text: Arc<TextLayout>,
        matches: Vec<Hit>,
        scanned: usize,
        total: usize,
    },
    /// Words read from the picture of a page whose own letters are
    /// unreadable, and Find's matches among them.
    SearchOcrPatch {
        generation: u64,
        page: usize,
        read_from: SharedDisplay,
        patch: Arc<TextLayout>,
        matches: Vec<Hit>,
        scanned: usize,
        total: usize,
    },
    /// This candidate needed no recognition or could not be read.
    SearchOcrSkipped {
        generation: u64,
        page: usize,
    },
    /// Scan-aware Find finished walking candidate pages.
    SearchOcrFinished(u64),
    LinksReady(usize, Vec<Link>),
    Zoom(Zoom),
    /// Scroll the view by this much, for a drag that pans.
    Pan {
        dx: f32,
        dy: f32,
    },
    SetMode(ViewMode),
    GoTo {
        page: usize,
        point: Option<Point>,
    },
    NextPage,
    PreviousPage,
    /// A force click on a link at this document-space point: a peek at
    /// where it goes; then its slice, a click into it, or away.
    Peek {
        x: f32,
        y: f32,
    },
    PeekReady(u64, Option<Handle>),
    OpenPeek,
    FollowLink(LinkTarget),
    CancelPress,
    Unpeek,
    /// Back to where the view was before the last jump, and forward again.
    Back,
    Forward,
    /// Shows `point` of `page`, in page points, in the middle of the view,
    /// at `fit` if given.
    Show {
        page: usize,
        point: Point,
        fit: Option<Fit>,
    },
    /// Outlines `rect` of `page` for `seconds`, showing it if it is out
    /// of view; the number tells this outline from a later one.
    PointAt {
        page: usize,
        rect: Rect,
        id: u64,
        seconds: f32,
    },
    PointDone(u64),
    /// Scroll by logical pixels.
    ScrollBy {
        dx: f32,
        dy: f32,
    },
    /// Mouse press in document space, with the click count (1 to 3).
    Press {
        x: f32,
        y: f32,
        clicks: u8,
        link: Option<LinkTarget>,
    },
    Drag {
        x: f32,
        y: f32,
    },
    Release {
        x: f32,
        y: f32,
    },
    /// Shift held during a press or drag.
    Shift(bool),
    /// The command key (Ctrl, ⌘ on macOS) is held, so a drag pans.
    Command(bool),
    /// A pan by dragging started or ended.
    Panning(bool),
    MarkupReady(usize, Option<PageMarkup>),
    Edited(editing::Sent, Result<Edited, String>),
    Editing(editing::EditMessage),
    SearchChanged(String),
    /// A result row identifies the word, since earlier pages can still arrive.
    ChooseMatch {
        generation: u64,
        page: usize,
        hit: Box<Hit>,
    },
    SearchEvent(u64, SearchEvent),
    NextMatch,
    PreviousMatch,
    /// A result about pages, from before or after the page numbers last
    /// changed; stale ones are dropped.
    Fresh(Revision, Box<PdfMessage>),
    /// A step of scrolling while an annotation is dragged at the view's edge.
    EdgeScroll,
    /// Time to look whether a zoom by steps has come to rest.
    ZoomStill,
    Restructured(pages::PagesSent, Result<Restructured, String>),
}

pub struct SelectionPillGeometry {
    pub first_line: iced::Rectangle,
    pub last_line: iced::Rectangle,
    pub viewport: iced::Rectangle,
    pub column_right: f32,
    pub margin_edge: f32,
    pub page: usize,
    pub note_anchor: Point,
    pub pointer: Option<iced::Point>,
    pub context_doc: (f32, f32),
}

/// Something the app must do on the viewer's behalf.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    ScrollTo {
        x: f32,
        y: f32,
    },
    OpenUri(String),
    MarkupSettingChanged(editing::ToolSetting),
    /// The document changed; autosave it.
    Changed,
    /// Pages were added, removed, moved or changed: thumbnails, outline
    /// and notes need loading again.
    PagesChanged {
        /// The same old-to-new map used for thumbnails. A sibling only
        /// repositions its own editor, never remaps the shared list twice.
        reindex: Option<(Option<super::history::Entry>, HashMap<usize, usize>)>,
        follow_thumbnail: bool,
        reload_outline: bool,
    },
    Notice(String),
    /// Permanent redactions applied in memory; flush to disk before announcing.
    RedactionsApplied(usize),
    /// Selected text or an area is being dragged out of the document.
    DragOut(editing::Outgoing),
}

#[derive(Debug, Default)]
pub struct SearchState {
    pub query: String,
    pub(super) sections: sections::Sections,
    // A live preview owns one Back stop until the reader chooses a result,
    // navigates deliberately or leaves the preview location.
    preview: Option<(usize, Point)>,
    pub(super) generation: u64,
    ticket: Option<Ticket>,
    /// Matches in document order, each with a box per line it spans.
    pub matches: VecDeque<(usize, Hit)>,
    pub current: Option<usize>,
    /// When the current match became current, for its focus animation,
    /// and where it starts (page and top-left corner): typing more of a
    /// word keeps that place, and does not draw the focus again.
    pub focused_at: Option<std::time::Instant>,
    focused_place: Option<(usize, f32, f32)>,
    select_first: bool,
    /// A step past the known results waits for native search before wrapping.
    /// Opposite key presses cancel, and a new query resets the count.
    pending_steps: i64,
    /// First page visited, followed by later pages, then earlier ones in reverse.
    pub(super) origin_page: usize,
    /// Page headings in document order. The sidebar can lay out just
    /// the visible rows, even for a common word in a large book.
    pub(super) groups: VecDeque<usize>,
    /// Number of pages whose native matches and OCR needs are both known.
    pub searched: usize,
    pub finished: bool,
    /// Pages that already yielded native or OCR matches for this query.
    matched_pages: HashSet<usize>,
    /// Progress `(done, total)` while scanning image-only pages for Find.
    pub ocr_scanning: Option<(usize, usize)>,
    /// After a page edit runs Find again: the match that was current, to
    /// pick again when its page's matches arrive.
    resume: Option<Resume>,
    /// Pages with matches read from the picture where the file's letters
    /// are unreadable.
    patched: HashSet<usize>,
    /// Pages whose picture Find reads too once the file's own search is
    /// done (scans, and pages with letters the file does not name).
    to_read: Vec<usize>,
    /// Candidates resolved for this query, including skipped or failed pages.
    /// These do not all have a cached result usable by a future query.
    ocr_done: HashSet<usize>,
}

/// The current match as it lies after a page edit, in the new page
/// numbering and turn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Resume {
    pub page: usize,
    /// Where it now is on the page, when the edit kept the page's text in
    /// place or turned it by a known amount.
    pub bounds: Option<Rect>,
    /// Its place among the page's matches, for edits like cropping.
    pub rank: usize,
    /// The counter shown before the edit, held until the match is back.
    pub shown: (usize, usize),
}

impl SearchState {
    /// A deliberate page choice supersedes a jump waiting for text.
    /// Keep collecting results and leave an already focused word intact.
    pub(super) fn cancel_pending_jump(&mut self) {
        self.preview = None;
        self.pending_steps = 0;
        self.select_first = false;
        self.resume = None;
    }

    pub(super) fn page_range(&self, page: usize) -> std::ops::Range<usize> {
        let start = self.matches.partition_point(|(p, _)| *p < page);
        let end = self.matches.partition_point(|(p, _)| *p <= page);
        start..end
    }

    /// Keep the selected word when a slower page contributes earlier hits.
    fn insert_hits(&mut self, page: usize, hits: Vec<Hit>) {
        let group = self.groups.partition_point(|&p| p < page);
        if self.groups.get(group) != Some(&page) {
            self.groups.insert(group, page);
        }
        let at = self.matches.partition_point(|(p, _)| *p <= page);
        if let Some(current) = &mut self.current
            && *current >= at
        {
            *current += hits.len();
        }
        // Native search walks forward, then backward. Both ends grow
        // without moving all earlier results on each page.
        if at == 0 {
            self.matches.reserve(hits.len());
            for hit in hits.into_iter().rev() {
                self.matches.push_front((page, hit));
            }
        } else {
            let added = hits.len();
            let middle = at < self.matches.len();
            self.matches.extend(hits.into_iter().map(|hit| (page, hit)));
            if middle {
                // A late OCR page can land between two known pages.
                self.matches.make_contiguous()[at..].rotate_right(added);
            }
        }
    }

    /// The counter to show while Find runs again after a page edit:
    /// "26 of 87" rather than "0 of …" until that match is back.
    pub fn held_count(&self) -> Option<(usize, usize)> {
        if self.current.is_some() {
            return None;
        }
        self.resume.map(|resume| resume.shown)
    }
}

/// How the pages last moved by a command, for the canvas to ease. The move
/// itself is already done: the layout, the view and the current page are
/// final, and only the painting catches up.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) enum PageMove {
    /// Scrolled or pinched by hand, which follows the hand exactly.
    #[default]
    Still,
    /// A jump or a zoom step.
    Stepped,
    Turned {
        /// Visible page to the generation still on screen and its turns to the new axes.
        tiles: HashMap<usize, (u32, i32)>,
    },
}

/// What this message did to the reading position. Consumed once, after
/// handling the message, including messages delivered inside Fresh.
#[derive(Default)]
enum PageChangeCause {
    #[default]
    Neither,
    Navigated(usize),
    /// Previous page in the new numbering, or None if it was removed.
    Relaid(Option<usize>),
}

/// Transient per-document pointer choice. Hidden means a stale click from
/// a wider layout cannot arm Hand. The responsive bar records whether it fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadingPointer {
    Hidden,
    Select,
    Hand,
    KeyHand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HandDrag {
    Idle,
    Held,
    Interrupted,
}

/// A queued thumbnail may become the only readable image as a scan
/// scrolls into view. Keep its original worker and ticket until delivery.
struct PendingPreview {
    pool: Arc<RenderPool>,
    ticket: Ticket,
    priority: u32,
    generation: u32,
}

impl Drop for PendingPreview {
    fn drop(&mut self) {
        // Edits, paper changes and closing a tab all discard requests.
        self.ticket.cancel();
    }
}

pub struct PdfViewer {
    pub handle: DocumentHandle,
    pub info: DocumentInfo,
    pool: Arc<RenderPool>,
    pub mode: ViewMode,
    pub fit: Fit,
    pub locks: crate::ui::reading::controls::ViewLocks,
    pub layout: Layout,
    folder_margin: f32,
    pub(super) placement: layout::Placement,
    pub view: Area,
    page_cause: PageChangeCause,
    /// A Search or internal-link destination, including a sliver at the foot of a sheet.
    pinned_page: Option<usize>,
    /// Structural edits may highlight several pages without a multiple thumbnail pick.
    pub(super) result_highlights: std::collections::BTreeSet<usize>,
    pub device_scale: f32,
    /// The page the view is anchored to, for single page modes and fits.
    pub current: usize,
    displays: HashMap<usize, Arc<dyn PageDisplay>>,
    display_use: HashMap<usize, u64>,
    thumbnail_pages: HashSet<usize>,
    pub(super) enhancements: prev_pdf::sharpen::Enhancements,
    pub(super) sharpening: Option<super::history::Entry>,
    displays_requested: HashSet<usize>,
    paper_mode: PaperMode,
    /// Cancels peeks and guards picture replies independently of text and
    /// edits. Tiles and previews have individual queue tickets.
    pictures: Ticket,
    pub previews: HashMap<usize, Handle>,
    overviews: overview::Overviews,
    previews_requested: HashMap<usize, PendingPreview>,
    /// Pages holding a rotated stand-in preview until the worker returns a fresh render.
    previews_stale: HashSet<usize>,
    /// Sidebar thumbnails waiting for their page to load.
    thumbnails_waiting: HashSet<usize>,
    tiles: std::collections::BTreeMap<TileKey, (Handle, usize, u64)>,
    /// The canvas may still be gliding between two layouts. Remember IDs,
    /// without retaining the pictures, for every pass in its last frame.
    pub(super) drawn_pictures: std::cell::RefCell<Vec<iced::advanced::image::Id>>,
    tile_bytes: usize,
    /// This window's place in the tile memory the windows share.
    tile_share: Option<super::tile_budget::Share>,
    /// A share of tile memory for this viewer alone, in tests.
    #[cfg(test)]
    test_share: Option<usize>,
    tiles_in_flight: HashMap<TileKey, (Ticket, Instant)>,
    /// Those of them sent to the one-at-a-time thread.
    serial_in_flight: HashSet<TileKey>,
    /// Those of them drawn ahead of a scroll, not yet in view.
    ahead_in_flight: HashSet<TileKey>,
    /// The scroll's speed, in points a second, down positive, and when
    /// the view last moved.
    scroll_speed: f32,
    horizontal_speed: f32,
    scrolled_at: Option<Instant>,
    /// How long each page's tiles take, by page.
    tile_costs: HashMap<usize, Arc<TileCost>>,
    /// Edits sent so far, numbering each; and for each page the number of
    /// the latest edit shown, so an older edit's late reply cannot put an
    /// earlier look of the page back.
    edits_sent: u64,
    /// Acknowledged changes to deliver to other tabs before processing
    /// the next user action. The worker performs each mutation only once.
    pub(super) shared_changes: Vec<SharedChange>,
    pub(super) peer_changing_pages: bool,
    pub(super) peer_drafting: bool,
    figure_edits: u64,
    edits_shown: HashMap<usize, u64>,
    /// Edits or page edits sent to the document thread whose reply has not
    /// yet arrived.
    edits_in_flight: usize,
    /// Cancelled when the viewer goes, so its previews and text still
    /// queued are skipped.
    pub(super) alive: Ticket,
    /// Whether the last page measured had slow tiles: pages not yet
    /// measured start the same way, so a scanned packet pays for finding
    /// out only once.
    slow_pages: bool,
    /// While a zoom by steps moves: when it last moved, and the render
    /// scale it rested at before, whose tiles stand in meanwhile.
    zooming: Option<(Instant, u32)>,
    /// A [`PdfMessage::ZoomStill`] is on its way.
    zoom_timer: bool,
    /// Request to arrival time of recent tiles, for benchmarks.
    pub tile_latencies: VecDeque<Duration>,
    use_clock: u64,
    pub texts: HashMap<usize, Arc<TextLayout>>,
    selection_cache: std::cell::RefCell<prev_pdf::text::SelectionCache>,
    texts_requested: HashMap<usize, Ticket>,
    pub live_text_enabled: bool,
    pub(super) native_texts: HashMap<usize, Arc<TextLayout>>,
    pub ocr_pages: HashSet<usize>,
    pub(super) ocr_attempted: HashSet<usize>,
    pub(super) ocr_in_flight: HashSet<usize>,
    pub(super) ocr_forced_native: HashSet<usize>,
    /// Words read from the picture of a page where the file's own letters
    /// are unreadable, kept for Find.
    pub(super) ocr_patches: HashMap<usize, Arc<TextLayout>>,
    pub(super) ocr_manual_waiting: HashSet<usize>,
    pub links: HashMap<usize, Vec<Link>>,
    links_requested: HashSet<usize>,
    /// Where the view was before each jump, for Back, and where Back came
    /// from, for Forward: a page and the point of it at the view's corner.
    back: Vec<(usize, Point)>,
    forward: Vec<(usize, Point)>,
    pub peek: Option<Peek>,
    peeks: u64,
    // While highlighting, the page widget can move the live focus and ask
    // for a frame without rebuilding the window. Copy, menus, drawing and
    // release must all read the same selection, even between two frames.
    selection: std::cell::Cell<Option<TextSelection>>,
    pub(super) selection_by_mouse: bool,
    pub(super) selection_release_doc: Option<(f32, f32)>,
    press: Option<(f32, f32)>,
    pressed_link: Option<LinkTarget>,
    dragged: std::cell::Cell<bool>,
    /// The selection a text Copy was asked for, waiting for its pages'
    /// text; what is selected later does not change what it copies.
    pending_copy: Option<TextSelection>,
    pub(super) place_to_restore: Option<prev_store::places::Place>,
    /// How the view fitted the page when its tab was moved to another
    /// window, put back once `place_to_restore` has been gone back to
    /// there.
    carried_fit: Option<(Fit, Option<usize>)>,
    reading_place_change: Option<prev_store::places::Place>,
    /// A zoom and a point of the first page, as fractions of its size, to
    /// centre once the view's real size is known.
    pub pending_view: Option<(f32, (f32, f32))>,
    /// Where an annotation drag last had the pointer, in document space,
    /// for scrolling while it is at the view's edge.
    edge: Option<(f32, f32)>,
    /// A step of that scrolling is on its way.
    edge_ticking: bool,
    pub search: SearchState,
    requests: Vec<Request>,
    pub markup: HashMap<usize, super::markup::CachedMarkup>,
    markup_requested: HashSet<usize>,
    generations: HashMap<usize, u32>,
    /// Minimum safe tile generation per page after a geometry-changing edit
    /// (such as Rotate or Crop) so multi-step Undo fallback never blends
    /// pre-rotation tiles onto a rotated page.
    geometry_generations: HashMap<usize, u32>,
    pub edit: Editing,
    shift: bool,
    /// Kept here rather than in the canvas, whose state is made anew when
    /// the layout around it changes, as a redraw can.
    command: bool,
    /// A canvas has published a zoom that this viewer has yet to apply.
    pub(super) wheel_zoom_queued: std::cell::Cell<bool>,
    /// Pending programmatic `Request::ScrollTo` from a zoom step: tracks the
    /// pre-zoom offset (`from`) and intended post-zoom offset (`to`) so stale
    /// pre-scroll viewport reports never rewind `self.view` mid-zoom burst.
    pending_scroll_to: Option<((f32, f32), (f32, f32))>,
    /// Document point locked under the pointer for the active zoom gesture so
    /// multi-tick zooming across fit-width clamps or margins never drifts away
    /// from the exact point under the mouse cursor.
    zoom_anchor: Option<((f32, f32), usize, Point)>,
    /// After the pages' column widened or narrowed under a
    /// scroll, the x the scroller may still report until it takes the move
    /// that keeps the pages in place, and the x it was asked to move to.
    across_scroll: Option<(f32, f32)>,
    /// The page, or the pair it is in, that Fit Width and Fit
    /// Page fit in continuous and two-page views: the page in view when
    /// the reader chose the fit or the view last changed size. `None`
    /// until then, which fits the document's usual page width.
    fit_page: Option<usize>,
    pub(super) reading_pointer: std::cell::Cell<ReadingPointer>,
    /// A drag begun by Hand alone must stop if its toolbar choice disappears.
    pub(super) hand_drag: std::cell::Cell<HandDrag>,
    panning: bool,
    /// Bumped whenever page numbers change.
    epoch: u64,
    page_changes_in_flight: usize,
    /// Pages chosen in the sidebar, for page edits.
    pub selected_pages: std::collections::BTreeSet<usize>,
    /// An area outlined for a moment, as an agent points at it: its page,
    /// rectangle in page points and number.
    pub pointed: Option<(usize, Rect, u64)>,
    /// When true (e.g., secondary Split View reference pane), disables all
    /// annotation, form-field, and page mutations while keeping scroll, zoom,
    /// links, and text selection/copy fully active.
    pub read_only: bool,
    /// Counts the moves in `page_move`, so a canvas knows of a new one.
    page_moves: u64,
    /// Signed turns since the last structural change. Several worker replies
    /// can arrive between canvas frames. Only the animation reads this.
    pub(super) page_turns: HashMap<usize, i32>,
    page_move: PageMove,
}

impl Drop for PdfViewer {
    /// Work still queued for a closed viewer is skipped, so it cannot hold
    /// up other windows on the shared workers.
    fn drop(&mut self) {
        self.alive.cancel();
        self.cancel_text_requests();
        self.pictures.cancel();
        if let Some(ticket) = &self.search.ticket {
            ticket.cancel();
        }
        for (ticket, _) in self.tiles_in_flight.values() {
            ticket.cancel();
        }
    }
}

fn size_of(area: &Area) -> Size {
    Size::new(area.width, area.height)
}

fn to_handle(bitmap: Bitmap) -> (Handle, usize) {
    let bytes = bitmap.pixels.len();
    (
        Handle::from_rgba(bitmap.width, bitmap.height, bitmap.pixels),
        bytes,
    )
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod wishlist_tests;

#[cfg(test)]
pub(super) mod find_tests;

#[cfg(test)]
mod zoom_tests;

#[cfg(test)]
mod mixed_widths_tests;

#[cfg(test)]
mod find_rotation_tests;

#[cfg(test)]
#[path = "paper/viewer_tests.rs"]
mod paper_viewer_tests;
