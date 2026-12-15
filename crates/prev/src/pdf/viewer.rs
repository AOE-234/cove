//! State of one PDF window: layout, caches, selection and search, and the
//! scheduling that keeps visible tiles rendered.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Task;
use iced::widget::image::Handle;
use prev_pdf::engine::{Bitmap, Link, LinkTarget, PageDisplay};
use prev_pdf::geometry::{PixelRect, Point, Rect, Size};
use prev_pdf::text::{Hit, Selection, TextLayout};
use prev_pdf::worker::{DocumentHandle, DocumentInfo, RenderPool, SearchEvent, Ticket};

use super::layout::{self, Area, Fit, Layout, ViewMode};
use super::paper::{self, PaperMode};

/// How many jumps Back remembers.
const HISTORY: usize = 100;

pub use pages::Pick;
use prev_pdf::worker::{Edited, PageMarkup, Restructured};

#[cfg(test)]
pub(super) use super::test_fixtures as fixture;

#[cfg(test)]
#[path = "../../../test_rng.rs"]
mod random;
#[cfg(test)]
mod edit_history_tests;
pub mod editing;
mod siblings;
pub(super) use siblings::SharedChange;
mod sections;
pub mod pages;
pub use editing::{Editing, FieldEdit, TextEdit};

/// Device pixels across a page preview, used until sharp tiles arrive and
/// for sidebar thumbnails.
const PREVIEW_WIDTH: f32 = 320.0;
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
const ZOOM_STEP: f32 = 1.25;
/// How far, in logical pixels, pages may pass the view's edge and still
/// count as fitting, or the view stop short of where a zoom asked it to
/// be and still count as there: float error, not a real difference.
const FITS_SLACK: f32 = 0.01;
/// Logical pixels inside the view's edge where a drag starts scrolling.
const EDGE_ZONE: f32 = 6.0;
/// Pixels scrolled per step for each pixel the pointer is into that zone
/// or past the edge, up to `EDGE_STEP_MAX`.
const EDGE_SPEED: f32 = 0.35;
const EDGE_STEP_MAX: f32 = 24.0;
/// Time between steps of scrolling at the edge: about one frame.
const EDGE_TICK: Duration = Duration::from_millis(16);
const LATENCY_SAMPLES: usize = 4096;
/// How many other zooms' tiles may stand in for a page at once while its
/// own render.
const STAND_IN_ZOOMS: usize = 3;
/// How long a zoom by steps (a pinch, a command-scroll) must stay still
/// before tiles are drawn at it: a pinch passes through a new zoom on
/// every frame, and tiles drawn for those are thrown away unseen. Fingers
/// that pause up to this long between small moves draw nothing meanwhile:
/// measured with pauses of 40 ms, 30 ms drew some 2,000 to 4,000 tiles
/// during the pinch and 60 ms none, for about 30 ms more before the page
/// is sharp once the pinch ends.
const ZOOM_STILL: Duration = Duration::from_millis(60);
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
        let late = took > if prior == 0 { SLOW_FIRST_TILE } else { SLOW_TILE };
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
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "Read thread CPU time from the system clock")]
fn thread_cpu_time() -> Option<Duration> {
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
        #[cfg(target_os = "macos")]
        let cpu = thread_cpu_time();
        let bitmap = self.display.render(scale, area);
        let took = started.elapsed();
        #[cfg(target_os = "macos")]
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
    /// A tile drawn, or not, for the request with this ticket.
    TileReady(TileKey, Ticket, Option<(Handle, usize)>),
    /// A page's text, read from this parsed page.
    TextReady(usize, SharedDisplay, Option<Arc<TextLayout>>, Option<Ticket>),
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
    SearchOcrSkipped { generation: u64, page: usize },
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
        pages: Vec<usize>,
        quarter_turns: i32,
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
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadingPointer {
    Hidden,
    Select,
    Hand,
    KeyHand,
}

#[cfg(target_os = "macos")]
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
    #[cfg(target_os = "macos")]
    pub(super) sharpening: Option<super::history::Entry>,
    displays_requested: HashSet<usize>,
    paper_mode: PaperMode,
    /// Cancels peeks and guards picture replies independently of text and
    /// edits. Tiles and previews have individual queue tickets.
    pictures: Ticket,
    pub previews: HashMap<usize, Handle>,
    previews_requested: HashMap<usize, PendingPreview>,
    /// Pages holding a rotated stand-in preview until the worker returns a fresh render.
    previews_stale: HashSet<usize>,
    /// Sidebar thumbnails waiting for their page to load.
    thumbnails_waiting: HashSet<usize>,
    tiles: std::collections::BTreeMap<TileKey, (Handle, usize, u64)>,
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
    /// are unreadable, kept for Find (wish 189).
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
    pub selection: Option<TextSelection>,
    pub(super) selection_by_mouse: bool,
    pub(super) selection_release_doc: Option<(f32, f32)>,
    press: Option<(f32, f32)>,
    pressed_link: Option<LinkTarget>,
    dragged: bool,
    /// The selection a text Copy was asked for, waiting for its pages'
    /// text; what is selected later does not change what it copies.
    pending_copy: Option<TextSelection>,
    pub(super) place_to_restore: Option<prev_store::places::Place>,
    /// How the view fitted the page when its tab was moved to another
    /// window, put back once `place_to_restore` has been gone back to
    /// there (wish 144).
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
    /// Wish 155: after the pages' column widened or narrowed under a
    /// scroll, the x the scroller may still report until it takes the move
    /// that keeps the pages in place, and the x it was asked to move to.
    across_scroll: Option<(f32, f32)>,
    /// Wish 156: the page, or the pair it is in, that Fit Width and Fit
    /// Page fit in continuous and two-page views: the page in view when
    /// the reader chose the fit or the view last changed size. `None`
    /// until then, which fits the document's usual page width.
    fit_page: Option<usize>,
    #[cfg(target_os = "macos")]
    pub(super) reading_pointer: std::cell::Cell<ReadingPointer>,
    /// A drag begun by Hand alone must stop if its toolbar choice disappears.
    #[cfg(target_os = "macos")]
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

impl PdfViewer {
    /// Resident CPU tile payload and its current share of the process budget.
    pub fn tile_memory(&self) -> (usize, usize) {
        (self.tile_bytes, super::tile_budget::per_window())
    }

    /// Whether any edit or page edit is still in flight on the document thread.
    pub fn has_edits_in_flight(&self) -> bool {
        self.edits_in_flight > 0
    }

    pub(super) fn pending_edit_count(&self) -> u64 {
        self.edits_in_flight as u64
    }

    /// Total edit and page-edit requests dispatched to the document thread so
    /// far, in FIFO channel order.
    pub fn edits_sent(&self) -> u64 {
        self.edits_sent
    }

    /// Number of in-place image-enhancement mutations applied to this viewer.
    pub fn figure_edits(&self) -> u64 {
        self.figure_edits
    }

    /// Shared render pool, so a split-view pane shares workers with the primary
    /// viewer instead of spawning a second pool.
    pub fn render_pool(&self) -> Arc<RenderPool> {
        Arc::clone(&self.pool)
    }

    /// Refreshes this viewer (used by a split-view reference pane) after the
    /// primary viewer edits annotations or restructures pages on the shared
    /// `DocumentHandle`.
    pub fn sync_external_mutation(&mut self, info: DocumentInfo) -> Task<PdfMessage> {
        self.epoch = self.epoch.wrapping_add(1);
        self.info = info;
        if self.info.page_sizes.is_empty() {
            return Task::none();
        }
        self.current = self.current.min(self.info.page_sizes.len() - 1);
        for (ticket, _) in self.tiles_in_flight.drain().map(|(_, v)| v) {
            ticket.cancel();
        }
        self.serial_in_flight.clear();
        self.ahead_in_flight.clear();
        self.cancel_text_requests();
        self.displays.clear();
        self.display_use.clear();
        self.thumbnail_pages.clear();
        self.displays_requested.clear();
        self.previews.clear();
        self.previews_requested.clear();
        self.previews_stale.clear();
        self.tiles.clear();
        self.tile_bytes = 0;
        for page in 0..self.info.page_sizes.len() {
            let entry = self.generations.entry(page).or_insert(0);
            *entry = entry.wrapping_add(1);
        }
        self.relayout(self.current);
        let max_x = (self.layout.content.width - self.view.width).max(0.0);
        let max_y = (self.layout.content.height - self.view.height).max(0.0);
        self.view.x = self.view.x.clamp(0.0, max_x);
        self.view.y = self.view.y.clamp(0.0, max_y);
        self.settle_across();
        self.schedule()
    }

    /// Restores view mode, fit, page, and clamped scroll offset seamlessly
    /// after an automatic on-disk PDF reload.
    pub fn restore_live_place(
        &mut self,
        mode: ViewMode,
        fit: Fit,
        page: usize,
        view: Area,
    ) -> Task<PdfMessage> {
        self.mode = mode;
        self.fit = fit;
        let last = self.info.page_sizes.len().saturating_sub(1);
        let clamped_page = page.min(last);
        self.current = clamped_page;
        if view.width > 1.0 && view.height > 1.0 {
            self.view.width = view.width;
            self.view.height = view.height;
        }
        self.relayout(clamped_page);
        let max_x = (self.layout.content.width - self.view.width).max(0.0);
        let max_y = (self.layout.content.height - self.view.height).max(0.0);
        let (x, y) = if clamped_page != page {
            self.layout
                .page_area(clamped_page)
                .map(|area| (area.x.clamp(0.0, max_x), area.y.clamp(0.0, max_y)))
                .unwrap_or((0.0, 0.0))
        } else {
            (view.x.clamp(0.0, max_x), view.y.clamp(0.0, max_y))
        };
        let from_origin = (self.view.x, self.view.y);
        self.view.x = x;
        self.view.y = y;
        self.pending_scroll_to = Some((from_origin, (x, y)));
        self.requests.push(Request::ScrollTo { x, y });
        self.settle_across();
        self.schedule()
    }

    pub fn new(handle: DocumentHandle, info: DocumentInfo, pool: Arc<RenderPool>) -> Self {
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        };
        let fit = Fit::Width;
        let zoom = layout::resolve_zoom(
            fit,
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            size_of(&view),
        );
        let layout = layout::layout(
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            zoom,
            size_of(&view),
        );
        Self {
            handle,
            info,
            pool,
            mode: ViewMode::Continuous,
            fit,
            locks: Default::default(),
            layout,
            placement: layout::Placement::Reading,
            view,
            page_cause: PageChangeCause::Neither,
            pinned_page: None,
            result_highlights: Default::default(),
            device_scale: 1.0,
            current: 0,
            displays: HashMap::new(),
            display_use: HashMap::new(),
            thumbnail_pages: HashSet::new(),
            enhancements: Default::default(),
            #[cfg(target_os = "macos")]
            sharpening: None,
            displays_requested: HashSet::new(),
            paper_mode: PaperMode::Original,
            pictures: Ticket::new(),
            previews: HashMap::new(),
            previews_requested: HashMap::new(),
            previews_stale: HashSet::new(),
            thumbnails_waiting: HashSet::new(),
            tiles: Default::default(),
            tile_bytes: 0,
            tile_share: Some(super::tile_budget::Share::new()),
            #[cfg(test)]
            test_share: None,
            tiles_in_flight: HashMap::new(),
            serial_in_flight: HashSet::new(),
            ahead_in_flight: HashSet::new(),
            scroll_speed: 0.0,
            scrolled_at: None,
            tile_costs: HashMap::new(),
            edits_sent: 0,
            shared_changes: Vec::new(),
            peer_changing_pages: false,
            peer_drafting: false,
            figure_edits: 0,
            edits_shown: HashMap::new(),
            edits_in_flight: 0,
            alive: Ticket::new(),
            slow_pages: false,
            zooming: None,
            zoom_timer: false,
            tile_latencies: VecDeque::new(),
            use_clock: 0,
            texts: HashMap::new(),
            selection_cache: Default::default(),
            texts_requested: HashMap::new(),
            live_text_enabled: true,
            native_texts: HashMap::new(),
            ocr_pages: HashSet::new(),
            ocr_attempted: HashSet::new(),
            ocr_in_flight: HashSet::new(),
            ocr_forced_native: HashSet::new(),
            ocr_patches: HashMap::new(),
            ocr_manual_waiting: HashSet::new(),
            links: HashMap::new(),
            links_requested: HashSet::new(),
            back: Vec::new(),
            forward: Vec::new(),
            peek: None,
            peeks: 0,
            selection: None,
            selection_by_mouse: false,
            selection_release_doc: None,
            press: None,
            pressed_link: None,
            dragged: false,
            pending_copy: None,
            place_to_restore: None,
            carried_fit: None,
            reading_place_change: None,
            pending_view: None,
            edge: None,
            edge_ticking: false,
            search: SearchState::default(),
            requests: Vec::new(),
            markup: HashMap::new(),
            markup_requested: HashSet::new(),
            generations: HashMap::new(),
            geometry_generations: HashMap::new(),
            edit: Editing::default(),
            shift: false,
            command: false,
            wheel_zoom_queued: std::cell::Cell::new(false),
            pending_scroll_to: None,
            zoom_anchor: None,
            across_scroll: None,
            fit_page: None,
            #[cfg(target_os = "macos")]
            reading_pointer: std::cell::Cell::new(ReadingPointer::Hidden),
            #[cfg(target_os = "macos")]
            hand_drag: std::cell::Cell::new(HandDrag::Idle),
            panning: false,
            epoch: 0,
            page_changes_in_flight: 0,
            selected_pages: std::collections::BTreeSet::new(),
            pointed: None,
            read_only: false,
            page_moves: 0,
            page_move: PageMove::Still,
        }
    }

    /// Runs `future` and makes its result a message, dropped if the page
    /// numbers change before it arrives.
    fn current<T: Send + 'static>(
        &self,
        future: impl std::future::Future<Output = T> + Send + 'static,
        message: impl FnOnce(T) -> PdfMessage + Send + 'static,
    ) -> Task<PdfMessage> {
        let revision = Revision {
            alive: self.alive.clone(),
            pages: self.epoch,
            pictures: None,
        };
        Task::perform(future, move |result| {
            PdfMessage::Fresh(revision, Box::new(message(result)))
        })
    }

    fn picture<T: Send + 'static>(
        &self,
        future: impl std::future::Future<Output = T> + Send + 'static,
        message: impl FnOnce(T) -> PdfMessage + Send + 'static,
    ) -> Task<PdfMessage> {
        let revision = Revision {
            alive: self.alive.clone(),
            pages: self.epoch,
            pictures: Some(self.pictures.clone()),
        };
        Task::perform(future, move |result| {
            PdfMessage::Fresh(revision, Box::new(message(result)))
        })
    }

    #[cfg(target_os = "macos")]
    pub(super) fn image_display(&self, page: usize) -> Option<Arc<dyn PageDisplay>> {
        self.displays.get(&page).cloned()
    }

    pub(super) fn image_edits(&self, page: usize) -> &[prev_pdf::sharpen::Enhancement] {
        self.enhancements.get(&page).map_or(&[], Vec::as_slice)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn checking_figure(&mut self, entry: super::history::Entry) {
        self.sharpening = Some(entry);
        self.edits_in_flight += 1;
    }

    #[cfg(target_os = "macos")]
    pub(super) fn checked_figure(&mut self) -> Option<super::history::Entry> {
        let entry = self.sharpening.take()?;
        self.edits_in_flight -= 1;
        Some(entry)
    }

    pub(super) fn figures_dirty(&self) -> bool {
        self.handle.figures_dirty(&self.enhancements)
    }

    pub(super) fn set_enhancements(
        &mut self,
        next: prev_pdf::sharpen::Enhancements,
    ) -> Task<PdfMessage> {
        if !self.read_only {
            self.edits_sent = self.edit.history.number_edit();
            self.figure_edits += 1;
            self.handle.set_figures(next.clone());
            if self.edit.history.shared() {
                self.shared_changes.push(SharedChange::Figures(next.clone(), self.figure_edits));
            }
        }
        self.display_enhancements(next)
    }

    fn display_enhancements(
        &mut self,
        next: prev_pdf::sharpen::Enhancements,
    ) -> Task<PdfMessage> {
        let changed: HashSet<_> = self
            .enhancements
            .keys()
            .chain(next.keys())
            .copied()
            .filter(|page| self.enhancements.get(page) != next.get(page))
            .collect();
        self.enhancements = next;
        self.edit.forget_kept_lift();
        let mut tasks = Vec::new();
        for page in changed {
            *self.generations.entry(page).or_default() += 1;
            if let Some(display) = self.displays.get(&page).cloned() {
                tasks.push(self.refresh_preview(page, &display));
                if self.peek.as_ref().is_some_and(|peek| peek.page == page) {
                    tasks.push(self.render_peek(&display));
                }
            } else {
                self.previews.remove(&page);
            }
        }
        tasks.push(self.schedule());
        Task::batch(tasks)
    }

    pub fn paper_mode(&self) -> PaperMode {
        self.paper_mode
    }

    pub fn paper_color(&self) -> iced::Color {
        let [r, g, b, _] = self.paper_mode.page();
        iced::Color::from_rgb8(r, g, b)
    }

    /// Inherit the choice before scheduling a fresh split or reloaded page.
    pub fn init_paper_mode(&mut self, mode: PaperMode) {
        debug_assert!(self.previews_requested.is_empty() && self.tiles_in_flight.is_empty());
        if !self.edit.image_mode {
            self.paper_mode = mode;
        }
    }

    /// Replace only cached pictures. Do not advance page or edit generations,
    /// discard a pending edit, restart Find, or invalidate an OCR request.
    pub fn set_paper_mode(&mut self, mode: PaperMode) -> Task<PdfMessage> {
        if self.paper_mode == mode || self.edit.image_mode {
            return Task::none();
        }
        self.paper_mode = mode;
        self.pictures.cancel();
        self.pictures = Ticket::new();
        for (_, (ticket, _)) in self.tiles_in_flight.drain() {
            ticket.cancel();
        }
        self.serial_in_flight.clear();
        self.ahead_in_flight.clear();
        self.tiles.clear();
        self.tile_bytes = 0;
        self.previews.clear();
        self.previews_requested.clear();
        self.previews_stale.clear();
        self.edit.forget_kept_lift();
        // A placed mark's move has already been sent to the document.
        // Its temporary patch must not cover the freshly chosen paper.
        if self
            .edit
            .lift
            .as_ref()
            .is_some_and(|lift| lift.placed.is_some())
        {
            self.edit.lift = None;
        }
        let peek = self.peek.as_mut().and_then(|peek| {
            peek.image = None;
            self.displays.get(&peek.page).cloned()
        });
        let peek = peek.map_or_else(Task::none, |display| self.render_peek(&display));
        Task::batch([peek, self.schedule()])
    }

    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn command(&self) -> bool {
        self.command
    }

    pub fn hand_active(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(
                self.reading_pointer.get(),
                ReadingPointer::Hand | ReadingPointer::KeyHand
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    #[cfg(target_os = "macos")]
    pub fn release_hand(&self) {
        if self.hand_active() {
            self.reading_pointer.set(ReadingPointer::Select);
        }
    }

    #[cfg(target_os = "macos")]
    pub fn interrupt_hand_drag(&self) {
        if self.hand_drag.get() == HandDrag::Held {
            self.hand_drag.set(HandDrag::Interrupted);
        }
    }

    /// Notes that the pages moved by a command, or by hand.
    fn moved(&mut self, how: PageMove) {
        // Nothing to tell a canvas that is already still.
        if how == PageMove::Still && self.page_move == PageMove::Still {
            return;
        }
        self.page_moves = self.page_moves.wrapping_add(1);
        self.page_move = how;
    }

    pub(super) fn page_moves(&self) -> u64 {
        self.page_moves
    }

    pub(super) fn last_page_move(&self) -> &PageMove {
        &self.page_move
    }

    /// Whether the pages must show exactly where they are: while something
    /// on one is typed in, held or drawn, or the page itself is.
    pub(super) fn holds_still(&self) -> bool {
        self.edit.text.is_some()
            || self.edit.field.is_some()
            || self.edit.image_mode
            || self.panning
            || self.press.is_some()
            || self.zooming.is_some()
            || self.live_ink().is_some()
            || self.dragged_handle().is_some()
            || self.place_to_restore.is_some()
    }

    pub fn panning(&self) -> bool {
        self.panning
    }

    pub fn page_count(&self) -> usize {
        self.info.page_sizes.len()
    }

    /// Requests collected since the last call.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Device pixels per point for the current zoom.
    pub fn render_scale(&self) -> f32 {
        layout::points_to_pixels(self.layout.zoom) * self.device_scale
    }

    /// The tile, or the freshest cached tile at the same `(page, scale, x, y)`
    /// from before recent in-place edits (never crossing a geometry-changing
    /// edit like Rotate/Crop) so rapid `Cmd+Z` bursts stay razor-sharp instead
    /// of flashing blurry low-res previews.
    pub fn tile(&self, key: &TileKey) -> Option<&Handle> {
        if let Some((handle, _, _)) = self.tiles.get(key) {
            return Some(handle);
        }
        let floor = self.geometry_generations.get(&key.page).copied().unwrap_or(0);
        if key.generation <= floor {
            return None;
        }
        let previous = TileKey {
            generation: key.generation - 1,
            ..*key
        };
        if let Some((handle, _, _)) = self.tiles.get(&previous) {
            return Some(handle);
        }
        if key.generation <= floor + 1 {
            return None;
        }
        self.tiles
            .range(page_tiles(key.page))
            .filter(|(other, _)| {
                other.page == key.page
                    && other.scale == key.scale
                    && other.x == key.x
                    && other.y == key.y
                    && other.generation >= floor
                    && other.generation < key.generation
            })
            .max_by_key(|(other, _)| other.generation)
            .map(|(_, (handle, _, _))| handle)
    }

    /// Tiles of `page` drawn at other zooms, which stand in while the
    /// current zoom's render: each with its pixels and its device pixels
    /// per point, the nearest zoom last, to lie on top.
    ///
    /// Only the [`STAND_IN_ZOOMS`] zooms that cover most of the page stand
    /// in. A pinch passes through a new zoom on every frame and each leaves
    /// a few tiles behind; with room in memory for thousands of tiles,
    /// drawing all of them, one over another, on every frame of the next
    /// zoom is what made zooming stutter.
    pub fn stand_in_tiles(&self, page: usize) -> Vec<(PixelRect, f32, &Handle)> {
        self.stand_ins(page)
            .map(|(_, pixels, scale, handle)| (pixels, scale, handle))
            .collect()
    }

    /// Cull in the canvas's coordinate space, after the glide transform.
    /// A turning page passes no clip because its corners can rotate into view.
    pub(super) fn visible_stand_ins(
        &self,
        page: usize,
        paper: iced::Rectangle,
        points_to_pixels: f32,
        clip: Option<iced::Rectangle>,
    ) -> impl Iterator<Item = (iced::Rectangle, &Handle)> {
        self.stand_ins(page).filter_map(move |(_, pixels, scale, handle)| {
            let per_pixel = points_to_pixels / scale;
            let rect = iced::Rectangle {
                x: paper.x + pixels.x as f32 * per_pixel,
                y: paper.y + pixels.y as f32 * per_pixel,
                width: pixels.width as f32 * per_pixel,
                height: pixels.height as f32 * per_pixel,
            };
            clip.is_none_or(|view| rect.intersects(&view)).then_some((rect, handle))
        })
    }

    /// The tile tree already groups one generation's keys by scale. Rank
    /// whole-page coverage once per scale on the stack, then stream just
    /// those ranges in paint order. Offscreen tiles still count for rank.
    fn stand_ins(&self, page: usize) -> impl Iterator<Item = (TileKey, PixelRect, f32, &Handle)> {
        let generation = self.generation(page);
        let current = scale_key(self.render_scale());
        let first = TileKey { page, generation, scale: 0, x: i32::MIN, y: i32::MIN };
        let last = TileKey { scale: u32::MAX, x: i32::MAX, y: i32::MAX, ..first };
        let mut entries = self.tiles.range(first..=last).peekable();
        let mut best = [(0_u32, 0.0_f64); STAND_IN_ZOOMS];
        let mut count = 0;
        while let Some((key, _)) = entries.peek() {
            let scale = key.scale;
            let per_point = f64::from(scale) / 1000.0;
            let mut cover = 0.0;
            let mut found = false;
            while let Some((_, (handle, _, _))) = entries.next_if(|(key, _)| key.scale == scale) {
                if scale != current && let Handle::Rgba { width, height, .. } = handle {
                    cover += f64::from(*width) * f64::from(*height) / (per_point * per_point);
                    found = true;
                }
            }
            if found {
                // In increasing scale order, ties keep the lower scale first.
                let at = best[..count].partition_point(|&(_, area)| area >= cover);
                if at < STAND_IN_ZOOMS {
                    count = (count + 1).min(STAND_IN_ZOOMS);
                    best[at..count].rotate_right(1);
                    best[at] = (scale, cover);
                }
            }
        }
        let distance = |scale: u32| (scale as f32 / current as f32).ln().abs();
        best[..count].sort_unstable_by(|a, b| {
            distance(b.0).total_cmp(&distance(a.0)).then(a.0.cmp(&b.0))
        });
        best.into_iter().take(count).flat_map(move |(scale, _)| {
            self.tiles.range(TileKey { scale, ..first }..=TileKey { scale, ..last })
                .filter_map(move |(key, (handle, _, _))| {
                    let Handle::Rgba { width, height, .. } = handle else { return None };
                    let rect = PixelRect { x: key.x, y: key.y, width: *width, height: *height };
                    Some((*key, rect, scale as f32 / 1000.0, handle))
                })
        })
    }

    pub fn tile_key(&self, page: usize, tile: &PixelRect) -> TileKey {
        TileKey {
            page,
            generation: self.generation(page),
            scale: scale_key(self.render_scale()),
            x: tile.x,
            y: tile.y,
        }
    }

    /// Whether every tile the view needs of `page` is drawn at its current
    /// generation.
    pub fn page_tiles_ready(&self, page: usize) -> bool {
        let Some(area) = self.layout.page_area(page) else {
            return true;
        };
        layout::visible_tiles(&area, &self.view, self.device_scale)
            .iter()
            .all(|tile| self.tiles.contains_key(&self.tile_key(page, tile)))
    }

    pub fn generation(&self, page: usize) -> u32 {
        self.generations.get(&page).copied().unwrap_or(0)
    }

    pub fn page_label(&self, page: usize) -> String {
        self.info
            .page_labels
            .get(page)
            .cloned()
            .flatten()
            .unwrap_or_else(|| (page + 1).to_string())
    }

    /// Only a settled vertical reading position can be carried across
    /// title strips. Resizing such a view should keep its left margin too.
    ///
    /// Pages of any widths, and a view zoomed in or scrolled sideways,
    /// may carry it, as long as every page lies across the view sideways
    /// by at least half of its own width or of the view's, whichever is
    /// less: wherever the reader goes up or down from there, there is
    /// paper in view, never a stretch of empty margin beside the pages.
    pub(super) fn can_keep_place(&self) -> bool {
        let view = self.view;
        let layout = &self.layout;
        self.mode == ViewMode::Continuous
            && self.pending_view.is_none()
            && self.selected_pages.is_empty()
            && view.width > 0.0
            && view.height > 0.0
            && view.y <= layout.content.height - view.height - 1.0
            && layout.pages.iter().all(|page| {
                page.is_some_and(|page| {
                    let across = page.right().min(view.right()) - page.x.max(view.x);
                    across >= 0.5 * page.width.min(view.width)
                })
            })
            && layout
                .hit_nearest(view.x, view.y)
                .and_then(|(page, _)| layout.page_area(page))
                .is_some_and(|page| page.bottom() - view.y >= 1.0)
    }

    fn relayout(&mut self, page: usize) {
        let viewport = size_of(&self.view);
        let fitted = match self.mode {
            ViewMode::SinglePage => None,
            ViewMode::Continuous | ViewMode::TwoPages => self.fit_page,
        };
        let zoom = layout::zoom_for(
            self.placement,
            self.fit,
            self.mode,
            &self.info.page_sizes,
            page,
            fitted,
            viewport,
        );
        self.layout = layout::layout_for(
            self.placement,
            self.mode,
            &self.info.page_sizes,
            page,
            zoom,
            viewport,
        );
        // The pages the view reaches now. A scroll that follows centres
        // them again for where it goes: see `scroll_to`.
        let shown = self.layout.shown(&self.view);
        self.layout.centre_across(Some(shown));
    }

    /// Wish 155: keeps the pages' column as wide as the widest row the
    /// view reaches down to, as it scrolls up and down, and moves the view
    /// sideways with the pages, so they stay where they were on screen.
    /// Narrow pages centred in the view stay centred as a wide page comes
    /// into view, and the wide page is centred over them; once it leaves,
    /// the view cannot scroll sideways and they are centred.
    fn settle_across(&mut self) {
        let shown = self.layout.shown(&self.view);
        let moved = self.layout.centre_across(Some(shown));
        if moved == 0.0 {
            return;
        }
        let stale = self.view.x;
        self.view = self.clamped_view(self.view.x + moved, self.view.y);
        self.requests.push(Request::ScrollTo {
            x: self.view.x,
            y: self.view.y,
        });
        if let Some((from, _)) = self.pending_scroll_to {
            self.pending_scroll_to = Some((from, (self.view.x, self.view.y)));
        } else {
            self.across_scroll = Some((stale, self.view.x));
        }
    }

    pub fn set_locks(&mut self, locks: crate::ui::reading::controls::ViewLocks) {
        if locks.zoom && !self.locks.zoom {
            self.fit = Fit::Zoom(self.layout.zoom);
            self.fit_page = None;
            self.carried_fit = None;
            self.wheel_zoom_queued.set(false);
        }
        self.locks = locks;
    }

    pub fn update(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        let previous = self.view;
        let page_count = self.page_count();
        let retry_steps = self.search.pending_steps != 0 && matches!(
            &message,
            PdfMessage::SearchEvent(
                _,
                SearchEvent::Matches { .. } | SearchEvent::Progress { .. } | SearchEvent::Finished
            )
                | PdfMessage::SearchOcrPage { .. }
                | PdfMessage::SearchOcrPatch { .. }
                | PdfMessage::SearchOcrFinished(_)
                | PdfMessage::Fresh(..)
        );
        let may_focus = retry_steps || (self.search.select_first
            && self.search.current.is_none()
            && !self.search.matches.is_empty()
            && matches!(&message, PdfMessage::SearchEvent(_, SearchEvent::Progress { .. })));
        let reading_input = !self.edit.image_mode
            && (may_focus || matches!(
                &message,
                PdfMessage::UserViewChanged(_)
                    | PdfMessage::Zoom(_)
                    | PdfMessage::SetMode(_)
                    | PdfMessage::GoTo { .. }
                    | PdfMessage::Show { .. }
                    | PdfMessage::Back
                    | PdfMessage::Forward
                    | PdfMessage::FollowLink(_)
                    | PdfMessage::OpenPeek
                    | PdfMessage::Release { .. }
                    | PdfMessage::NextPage
                    | PdfMessage::PreviousPage
                    | PdfMessage::ScrollBy { .. }
                    | PdfMessage::Pan { .. }
                    | PdfMessage::ChooseMatch { .. }
                    | PdfMessage::NextMatch
                    | PdfMessage::PreviousMatch
                    | PdfMessage::SearchEvent(_, SearchEvent::Matches { .. })
            ));
        let before_place = reading_input.then(|| self.reading_place()).flatten();
        let restoring = self.place_to_restore.is_some();
        let mut task = self.handle_message(message);
        if retry_steps && self.search.pending_steps != 0 {
            task = Task::batch([task, self.step_match(0)]);
        }
        self.settle_across();
        let cause = std::mem::take(&mut self.page_cause);
        self.settle_page(cause, previous);
        if reading_input && !restoring {
            let place = self.reading_place();
            if place != before_place {
                self.reading_place_change = place;
            }
        }
        if self.page_count() < page_count {
            self.prune_history_after_removal();
        }
        task
    }

    fn handle_message(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        // Arrow keys and edge scrolling move a little and often; they and
        // the hand are followed as they go. Page Down is a step.
        if let PdfMessage::ScrollBy { dy, .. } = &message
            && dy.abs() > 0.5 * self.view.height
        {
            self.moved(PageMove::Stepped);
        } else if matches!(
            &message,
            PdfMessage::UserViewChanged(_)
                | PdfMessage::Pan { .. }
                | PdfMessage::ScrollBy { .. }
                | PdfMessage::EdgeScroll
                | PdfMessage::Press { .. }
                | PdfMessage::Zoom(Zoom::By { .. })
        ) {
            self.moved(PageMove::Still);
        }
        match message {
            PdfMessage::CanvasView(mut view) => {
                // A wheel delta and its redraw may be delivered in one batch.
                // Keep any precise axis the scroller has already reported.
                let drawn = self.view.drawn();
                if drawn.x == view.x {
                    view.x = self.view.x;
                }
                if drawn.y == view.y {
                    view.y = self.view.y;
                }
                if self.is_stale_pre_scroll(&view) {
                    return Task::none();
                }
                self.handle_message(PdfMessage::ViewChanged(view))
            }
            PdfMessage::UserViewChanged(mut view) => {
                if self.locks.horizontal {
                    view.x = self.view.x;
                }
                if self.locks.vertical {
                    view.y = self.view.y;
                }
                self.search.cancel_pending_jump();
                self.pending_scroll_to = None;
                self.zoom_anchor = None;
                self.apply_view_changed(view)
            }
            PdfMessage::ViewChanged(view) => {
                if self.is_stale_pre_scroll(&view) {
                    return Task::none();
                }
                self.apply_view_changed(view)
            }
            PdfMessage::DeviceScale(scale) => {
                self.device_scale = scale;
                self.schedule()
            }
            PdfMessage::DisplayReady(page, display) => {
                let Some(SharedDisplay(display)) = display else {
                    self.displays_requested.remove(&page);
                    self.copy_failed(page);
                    return Task::none();
                };
                // A page an edit has replaced meanwhile keeps the edited
                // look: this parse is of the page before it.
                self.displays_requested.remove(&page);
                let display = Arc::clone(self.displays.entry(page).or_insert(display));
                self.touch_display(page);
                let copy_text = if self.pending_copy.is_some_and(|copy| copy.includes_page(page)) {
                    self.request_text(page, &display)
                } else {
                    Task::none()
                };
                let thumbnail = if self.thumbnails_waiting.remove(&page) {
                    self.request_preview(page, &display, 12)
                } else {
                    Task::none()
                };
                let peek = if self
                    .peek
                    .as_ref()
                    .is_some_and(|peek| peek.page == page && peek.image.is_none())
                {
                    self.render_peek(&display)
                } else {
                    Task::none()
                };
                let manual_ocr = if self.ocr_manual_waiting.remove(&page) {
                    self.request_ocr(page, &display, true)
                } else {
                    Task::none()
                };
                Task::batch([copy_text, thumbnail, peek, manual_ocr, self.schedule()])
            }
            // A preview of the page from before an edit does not replace
            // the edited one, nor count as it.
            PdfMessage::PreviewReady(page, generation, _)
                if generation != self.generation(page) =>
            {
                Task::none()
            }
            PdfMessage::PreviewReady(page, _, handle) => {
                self.previews_requested.remove(&page);
                if let Some(handle) = handle {
                    self.previews.insert(page, handle);
                    self.trim_page_caches();
                    self.previews_stale.remove(&page);
                }
                Task::none()
            }
            PdfMessage::TileReady(key, ticket, result) => self.tile_ready(key, &ticket, result),
            PdfMessage::TextReady(page, read_from, text, ticket) => {
                // A cancelled worker can still deliver an answer, including
                // a failure, after the same page has been requested again.
                if let Some(ticket) = ticket {
                    if !self.texts_requested.get(&page).is_some_and(|t| t.is(&ticket)) {
                        return Task::none();
                    }
                    self.texts_requested.remove(&page);
                }
                self.text_ready(page, &read_from, text)
            }
            PdfMessage::OcrReady {
                page,
                read_from,
                result,
                manual,
            } => self.ocr_ready(page, &read_from, result, manual),
            PdfMessage::RecognizePageText(page) => self.recognize_page_text(page),
            PdfMessage::UseNativePageText(page) => self.use_native_page_text(page),
            PdfMessage::SearchOcrPage {
                generation,
                page,
                read_from,
                text,
                matches,
                scanned,
                total,
            } => {
                self.search_ocr_page(generation, page, &read_from, text, matches, scanned, total);
                Task::none()
            }
            PdfMessage::SearchOcrPatch {
                generation,
                page,
                read_from,
                patch,
                matches,
                scanned,
                total,
            } => {
                // The pages are as they were when it was read (see `Fresh`).
                // Read for this search, it counts, even when the window
                // holds another parse of the page than the reader did (a
                // turn of another page makes the reader parse every page
                // again). Read for an earlier search, it counts if it is of
                // the very page the window shows.
                let current_display = generation == self.search.generation
                    || self
                        .displays
                        .get(&page)
                        .is_none_or(|d| Arc::ptr_eq(d, &read_from.0));
                if generation == self.search.generation {
                    self.search.ocr_scanning = Some((scanned, total));
                }
                if current_display {
                    // Kept for the page as it still is, so no later search
                    // reads it again: its words must count for the search
                    // running now, even when the reading was started by an
                    // earlier one (a turn of another page runs Find again
                    // while a slow reading is on its way).
                    let matches = if generation == self.search.generation {
                        matches
                    } else if self.search.query.trim().is_empty() {
                        Vec::new()
                    } else {
                        patch.search(&self.search.query)
                    };
                    self.ocr_attempted.insert(page);
                    if generation == self.search.generation {
                        self.search.ocr_done.insert(page);
                    }
                    self.ocr_patches.insert(page, patch);
                    self.append_patch_matches(page, matches);
                    self.select_first_when_settled();
                }
                Task::none()
            }
            PdfMessage::SearchOcrSkipped { generation, page } => {
                if generation == self.search.generation
                    && let Some((done, _)) = &mut self.search.ocr_scanning
                {
                    self.search.ocr_done.insert(page);
                    *done = self.search.ocr_done.len();
                }
                Task::none()
            }
            PdfMessage::SearchOcrFinished(generation) => {
                if generation == self.search.generation {
                    self.search.ocr_scanning = None;
                    self.select_first_when_settled();
                    self.settle_resume();
                }
                Task::none()
            }
            PdfMessage::LinksReady(page, links) => {
                self.links.insert(page, links);
                Task::none()
            }
            PdfMessage::Zoom(_) if self.locks.zoom => Task::none(),
            PdfMessage::Zoom(zoom) => self.zoom(zoom),
            PdfMessage::ZoomStill => self.zoom_still(),
            PdfMessage::SetMode(mode) => {
                self.zoom_anchor = None;
                self.mode = mode;
                self.keep_position(false);
                self.schedule()
            }
            PdfMessage::GoTo { page, point } => {
                self.zoom_anchor = None;
                self.jump(page, point)
            }
            PdfMessage::Peek { x, y } => self.start_peek(x, y),
            PdfMessage::PeekReady(generation, image) => {
                if let Some(peek) = &mut self.peek
                    && peek.generation == generation
                {
                    match image {
                        Some(image) => peek.image = Some(image),
                        None => self.peek = None,
                    }
                }
                Task::none()
            }
            PdfMessage::OpenPeek => match self.peek.take() {
                Some(peek) => self.follow_page_link(peek.page, peek.point),
                None => Task::none(),
            },
            PdfMessage::Unpeek => {
                self.peek = None;
                Task::none()
            }
            PdfMessage::Back => self.travel(true),
            PdfMessage::Forward => self.travel(false),
            PdfMessage::Show { page, point, fit } => self.show(page, point, fit),
            PdfMessage::PointAt {
                page,
                rect,
                id,
                seconds,
            } => {
                self.pointed = Some((page, rect, id));
                self.reveal(page, rect);
                let shown = Task::perform(
                    crate::image::editor::spawn(move || {
                        std::thread::sleep(Duration::from_secs_f32(seconds))
                    }),
                    move |_| PdfMessage::PointDone(id),
                );
                Task::batch([self.schedule(), shown])
            }
            PdfMessage::PointDone(id) => {
                if self.pointed.is_some_and(|(_, _, pointed)| pointed == id) {
                    self.pointed = None;
                }
                Task::none()
            }
            PdfMessage::NextPage => self.step_page(1),
            PdfMessage::PreviousPage => self.step_page(-1),
            PdfMessage::ScrollBy { dx, dy } | PdfMessage::Pan { dx, dy } => {
                self.search.cancel_pending_jump();
                self.zoom_anchor = None;
                self.pending_scroll_to = None;
                let (dx, dy) = self.locks.filter(dx, dy);
                self.scroll_by(dx, dy);
                self.schedule()
            }
            PdfMessage::CancelPress => {
                self.press = None;
                self.pressed_link = None;
                self.edge = None;
                self.edit.drag = None;
                self.finish_circle_erase()
            }
            PdfMessage::FollowLink(target) => self.follow_link(target),
            PdfMessage::Press { x, y, clicks, link } => {
                self.search.cancel_pending_jump();
                self.zoom_anchor = None;
                self.press(x, y, clicks, link)
            }
            PdfMessage::Drag { x, y } => {
                if let Some(task) = self.erase_drag(x, y) {
                    return task;
                }
                self.drag(x, y);
                self.edge = self.edge_scrolls().then_some((x, y));
                Task::batch([self.request_draft(), self.start_edge_scroll()])
            }
            PdfMessage::EdgeScroll => {
                self.edge_ticking = false;
                self.edge_scroll()
            }
            PdfMessage::Release { x, y } => {
                self.edge = None;
                self.release(x, y)
            }
            PdfMessage::Shift(shift) => {
                self.shift = shift;
                self.request_draft()
            }
            PdfMessage::Command(command) => {
                self.command = command;
                Task::none()
            }
            PdfMessage::Panning(panning) => {
                self.panning = panning;
                Task::none()
            }
            PdfMessage::MarkupReady(page, markup) => {
                match markup {
                    // A page an edit has changed meanwhile keeps the notes
                    // and fields the edit gave it: this read is of the page
                    // before it.
                    Some(markup) => {
                        self.markup.entry(page).or_insert_with(|| markup.into());
                    }
                    None => {
                        self.markup_requested.remove(&page);
                    }
                }
                Task::none()
            }
            PdfMessage::Edited(sent, result) => self.edited(sent, result),
            PdfMessage::Editing(message) => self.editing(message),
            PdfMessage::SearchChanged(query) => self.start_search(query, true),
            PdfMessage::SearchEvent(generation, event) => self.search_event(generation, event),
            PdfMessage::ChooseMatch { generation, page, hit } => {
                if generation != self.search.generation || self.page_change_pending() {
                    return Task::none();
                }
                let Some(index) = self.search.page_range(page)
                    .find(|&i| self.search.matches[i].1.quads == hit.quads) else {
                    return Task::none();
                };
                let preview = self.search.preview;
                self.search.cancel_pending_jump();
                self.search.preview = preview;
                self.select_match(index);
                self.search.preview = None;
                self.schedule()
            }
            PdfMessage::NextMatch => self.step_match(1),
            PdfMessage::PreviousMatch => self.step_match(-1),
            PdfMessage::Fresh(revision, message)
                if revision.alive.is(&self.alive)
                    && revision.pages == self.epoch
                    && revision
                        .pictures
                        .as_ref()
                        .is_none_or(|ticket| ticket.is(&self.pictures)) =>
            {
                // The picture of a moving mark has a second asynchronous
                // step. A late allocation must not attach to the next move
                // of the same mark after a change of paper.
                use editing::EditMessage::{Drafted, Lifted};
                if revision.pictures.is_some()
                    && matches!(*message, PdfMessage::Editing(Lifted(..) | Drafted(..)))
                {
                    self.handle_message(*message)
                        .map(move |reply| PdfMessage::Fresh(revision.clone(), Box::new(reply)))
                } else {
                    self.handle_message(*message)
                }
            }
            PdfMessage::Fresh(..) => Task::none(),
            PdfMessage::Restructured(sent, result) => {
                self.zoom_anchor = None;
                self.restructured(sent, result)
            }
        }
    }

    /// Whether `view` is a stale pre-scroll report arriving before an
    /// in-flight zoom `Request::ScrollTo` has been applied by the scroller.
    fn is_stale_pre_scroll(&mut self, view: &Area) -> bool {
        let Some((from, to)) = self.pending_scroll_to else {
            return false;
        };
        let resized = (view.width, view.height) != (self.view.width, self.view.height);
        if resized {
            self.pending_scroll_to = None;
            self.zoom_anchor = None;
            return false;
        }
        let at_target = (view.x - to.0).abs() <= 1.5 && (view.y - to.1).abs() <= 1.5;
        if at_target {
            self.pending_scroll_to = None;
            return false;
        }
        let at_old = (view.x - from.0).abs() <= 1.5 && (view.y - from.1).abs() <= 1.5;
        if at_old && ((from.0 - to.0).abs() > 1.5 || (from.1 - to.1).abs() > 1.5) {
            return true;
        }
        // Any other position came from an explicit scroll or test fixture.
        self.pending_scroll_to = None;
        self.zoom_anchor = None;
        false
    }

    pub(super) fn has_stale_canvas_view(&self, view: &Area) -> bool {
        let Some((from, to)) = self.pending_scroll_to else {
            return false;
        };
        (view.width, view.height) == (self.view.width, self.view.height)
            && (view.x - from.0).abs() <= 1.5
            && (view.y - from.1).abs() <= 1.5
            && ((from.0 - to.0).abs() > 1.5 || (from.1 - to.1).abs() > 1.5)
    }

    fn apply_view_changed(&mut self, mut view: Area) -> Task<PdfMessage> {
        // Reports queued before the scroller took the move `settle_across`
        // asked for still carry the x from before it.
        if let Some((stale, asked)) = self.across_scroll {
            if (view.x - stale).abs() <= 0.5 && (view.x - asked).abs() > 0.5 {
                view.x = asked;
            } else {
                self.across_scroll = None;
            }
        }
        if let Some(place) = self.place_to_restore.take()
            && place.page < self.page_count()
        {
            self.view = view;
            self.restore_place(place);
            // The canvas and scrollable can both have queued their
            // pre-layout offsets. Acknowledge the new position before
            // accepting the old one again, just as after a zoom.
            self.pending_scroll_to = Some(((view.x, view.y), (self.view.x, self.view.y)));
            return self.schedule();
        }
        self.carried_fit = None;
        let resized = (view.width, view.height) != (self.view.width, self.view.height);
        let keep_left = resized && view.x == 0.0 && self.can_keep_place();
        self.note_scroll(&view, resized);
        self.view = view;
        if let Some((zoom, fraction)) = self.pending_view.take() {
            self.center_on(zoom, fraction);
            return self.schedule();
        }
        if resized {
            self.zoom_anchor = None;
            self.keep_position(keep_left);
        }
        self.schedule()
    }

    /// Runs a relayout while keeping the point at the top-left of the view
    /// (or the page start in single page modes) in place.
    fn keep_position(&mut self, keep_left: bool) {
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        // A fit chosen by the reader fits the page in view in the new
        // space, as choosing it again there would (wish 156).
        if self.fit_page.is_some() {
            self.fit_page = Some(self.current);
        }
        let anchor = self.layout.hit_nearest(self.view.x, self.view.y);
        self.relayout(self.current);
        if let Some((page, point)) = anchor {
            // Continuous and two-page views scroll through every page, so
            // they keep the point; a single page shows from its top.
            if self.mode != ViewMode::SinglePage {
                if let Some((x, y)) = self.layout.to_document(page, point) {
                    // At the left edge, hit_nearest returns a point on
                    // the paper. Preserve the gutter the reader also saw.
                    self.scroll_to(if keep_left { 0.0 } else { x }, y);
                }
            } else {
                self.scroll_to(0.0, 0.0);
            }
        }
    }

    /// Zooms to `zoom` with the point of the first page at `fraction` of
    /// its size in the middle of the view.
    fn center_on(&mut self, zoom: f32, fraction: (f32, f32)) {
        let Some(size) = self.info.page_sizes.first().copied() else {
            return;
        };
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        self.fit = Fit::Zoom(zoom);
        self.relayout(self.current);
        let point = Point::new(fraction.0 * size.width, fraction.1 * size.height);
        if let Some((x, y)) = self.layout.to_document(0, point) {
            self.scroll_to(x - self.view.width / 2.0, y - self.view.height / 2.0);
        }
    }

    /// The zoom, and the point of the first page in the middle of the view
    /// as fractions of its size, when the zoom is not a fit.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        if !matches!(self.fit, Fit::Zoom(_)) {
            return None;
        }
        let size = self.info.page_sizes.first()?;
        let (page, point) = self.layout.hit_nearest(
            self.view.x + self.view.width / 2.0,
            self.view.y + self.view.height / 2.0,
        )?;
        (page == 0).then(|| {
            (
                self.layout.zoom,
                (
                    point.x / size.width.max(1.0),
                    point.y / size.height.max(1.0),
                ),
            )
        })
    }

    /// How far to scroll for one step while a drag has the pointer at `x`,
    /// `y`: nothing inside the view, more the farther past its edge.
    fn edge_velocity(&self, x: f32, y: f32) -> (f32, f32) {
        let axis = |position: f32, start: f32, length: f32| {
            let (low, high) = (start + EDGE_ZONE, start + length - EDGE_ZONE);
            if position < low {
                -((low - position) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else if position > high {
                ((position - high) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else {
                0.0
            }
        };
        self.locks.filter(
            axis(x, self.view.x, self.view.width),
            axis(y, self.view.y, self.view.height),
        )
    }

    /// Starts scrolling when a drag has the pointer at the view's edge.
    fn start_edge_scroll(&mut self) -> Task<PdfMessage> {
        let Some((x, y)) = self.edge else {
            return Task::none();
        };
        if self.edge_ticking || self.edge_velocity(x, y) == (0.0, 0.0) {
            return Task::none();
        }
        self.edge_ticking = true;
        Task::perform(
            crate::image::editor::spawn(|| std::thread::sleep(EDGE_TICK)),
            |_| PdfMessage::EdgeScroll,
        )
    }

    /// One step of scrolling at the edge: the view moves, and the drag
    /// with it, as if the pointer had moved over the page by as much.
    fn edge_scroll(&mut self) -> Task<PdfMessage> {
        let Some((x, y)) = self.edge.filter(|_| self.edge_scrolls()) else {
            self.edge = None;
            return Task::none();
        };
        let (dx, dy) = self.edge_velocity(x, y);
        let before = (self.view.x, self.view.y);
        self.scroll_by(dx, dy);
        let (moved_x, moved_y) = (self.view.x - before.0, self.view.y - before.1);
        if moved_x == 0.0 && moved_y == 0.0 {
            return Task::none();
        }
        let point = (x + moved_x, y + moved_y);
        self.edge = Some(point);
        self.drag(point.0, point.1);
        Task::batch([
            self.schedule(),
            self.request_draft(),
            self.start_edge_scroll(),
        ])
    }

    fn clamped_view(&self, x: f32, y: f32) -> Area {
        Area {
            x: x.clamp(0.0, (self.layout.content.width - self.view.width).max(0.0)),
            y: y.clamp(
                0.0,
                (self.layout.content.height - self.view.height).max(0.0),
            ),
            ..self.view
        }
    }

    /// Scrolls to `x`, `y` in the layout as it is, after centring the
    /// pages for the rows the view will reach there (wish 155).
    fn scroll_to(&mut self, x: f32, y: f32) {
        let top = self.clamped_view(self.view.x, y).y;
        let shown = self.layout.shown(&Area {
            y: top,
            ..self.view
        });
        let moved = self.layout.centre_across(Some(shown));
        self.across_scroll = None;
        self.view = self.clamped_view(x + moved, y);
        self.requests.push(Request::ScrollTo {
            x: self.view.x,
            y: self.view.y,
        });
    }

    fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_to(self.view.x + dx, self.view.y + dy);
    }

    /// The counter itself retains an explicit destination until a real
    /// scroll or a relayout that leaves too little of the page visible.
    fn settle_page(&mut self, cause: PageChangeCause, previous: Area) {
        let view = self.clamped_view(self.view.x, self.view.y).drawn();
        let previous = previous.drawn();
        if let Some(page) = self.pinned_page {
            let scrolled = view != previous && matches!(cause, PageChangeCause::Neither);
            let visible = self
                .layout
                .page_area(page)
                .is_some_and(|area| area.intersects(&view));
            if visible
                && (!scrolled
                    || self.layout.current_page(&previous) == self.layout.current_page(&view))
            {
                self.current = page;
                return;
            }
            self.pinned_page = None;
            if let Some(best) = self.layout.current_page(&view) {
                self.current = best;
            }
        }
        if self.mode == ViewMode::SinglePage {
            return;
        }
        if !self.selected_pages.is_empty() {
            // An explicit jump owns its landing. Re-evaluate the selection
            // when the reader actually moves, including keyboard and edge scrolls.
            let stayed = view == previous || matches!(cause, PageChangeCause::Navigated(_));
            let selected_in_view = self
                .layout
                .page_area(self.current)
                .is_some_and(|area| area.intersects(&view));
            if stayed && (self.selected_pages.len() > 1 || selected_in_view) {
                return;
            }
            let Some(&page) = self.layout.visible_pages(&view).first() else {
                return;
            };
            if self.selected_pages.contains(&page) {
                self.current = page;
                return;
            }
            self.clear_page_selection();
        }
        let preferred = match cause {
            PageChangeCause::Navigated(page) => Some(page),
            PageChangeCause::Relaid(previous_page) => previous_page,
            PageChangeCause::Neither if view == previous => Some(self.current),
            PageChangeCause::Neither => None,
        };
        let meaningful = |page| {
            self.layout
                .page_area(page)
                .is_some_and(|area| area.meaningfully_visible(&view))
        };
        if let Some(page) = preferred
            .filter(|&page| meaningful(page))
            .or_else(|| self.layout.current_page(&view))
        {
            self.current = page;
        }
        debug_assert!(
            meaningful(self.current)
                || self
                    .layout
                    .current_page(&view)
                    .is_none_or(|best| best == self.current)
        );
    }

    pub(super) fn clear_page_selection(&mut self) {
        self.selected_pages.clear();
        self.result_highlights.clear();
    }

    pub(super) fn selection_cleared(&mut self) {
        self.settle_page(PageChangeCause::Relaid(Some(self.current)), self.view);
    }

    /// Single pages and spreads retain the installed assistant's ranking.
    pub fn assistant_page(&self) -> usize {
        if self.mode == ViewMode::Continuous {
            self.current
        } else {
            self.layout
                .visible_pages(&self.view)
                .first()
                .copied()
                .unwrap_or(self.current)
        }
    }

    fn navigate_to(&mut self, page: usize) {
        self.search.cancel_pending_jump();
        self.pinned_page = None;
        self.page_cause = PageChangeCause::Navigated(page);
        self.current = page;
    }

    fn zoom(&mut self, zoom: Zoom) -> Task<PdfMessage> {
        self.wheel_zoom_queued.set(false);
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        let timer = if matches!(zoom, Zoom::By { .. }) {
            let rested = match self.zooming {
                Some((_, rested)) => rested,
                None => scale_key(self.render_scale()),
            };
            // A pinch supersedes both the old scroll direction and every
            // speculative tile queued for that scroll. Cancel before layout.
            self.scrolled_at = None;
            for key in self.ahead_in_flight.drain() {
                if let Some((ticket, _)) = self.tiles_in_flight.remove(&key) {
                    ticket.cancel();
                }
                self.serial_in_flight.remove(&key);
            }
            self.zooming = Some((Instant::now(), rested));
            self.zoom_timer(ZOOM_STILL)
        } else {
            self.zooming = None;
            self.zoom_anchor = None;
            Task::none()
        };
        let center = (self.view.width / 2.0, self.view.height / 2.0);
        let pointer_zoom = matches!(zoom, Zoom::By { .. });
        if !pointer_zoom {
            self.moved(PageMove::Stepped);
        }
        let (fit, anchor) = match zoom {
            Zoom::In => (Fit::Zoom(self.layout.zoom * ZOOM_STEP), center),
            Zoom::Out => (Fit::Zoom(self.layout.zoom / ZOOM_STEP), center),
            Zoom::ActualSize => (Fit::Zoom(1.0), center),
            Zoom::FitWidth => (Fit::Width, center),
            Zoom::FitPage => (Fit::Page, center),
            Zoom::By { factor, anchor } => (Fit::Zoom(self.layout.zoom * factor), anchor),
            Zoom::To(zoom) => (Fit::Zoom(zoom), center),
        };
        let held = self.zoom_anchor.take().filter(|&(prev_anchor, page, _)| {
            pointer_zoom
                && (prev_anchor.0 - anchor.0).hypot(prev_anchor.1 - anchor.1) <= 2.5
                && page < self.page_count()
        });
        let before = match held {
            Some((_, page, point)) => Some((page, point)),
            None => self
                .layout
                .anchor_nearest(self.view.x + anchor.0, self.view.y + anchor.1),
        };
        let fitted = (self.fits_across(), self.fits_down());
        let zoomed_from = self.layout.zoom;
        let from_origin = self
            .pending_scroll_to
            .map_or((self.view.x, self.view.y), |(from, _)| from);
        self.fit = fit;
        // Wish 156, the reader: "for wide pages shouldnt fit to width button fit
        // to width". Fit Width and Fit Page fit the page in view: the one
        // the page number names, across the middle of the reading space.
        if matches!(fit, Fit::Width | Fit::Page) {
            self.fit_page = Some(self.current);
        }
        self.relayout(self.current);
        if let Some((page, point)) = before {
            let point = self.past_fitting(page, point, anchor, fitted, zoomed_from);
            if let Some((x, y)) = self.layout.to_document(page, point) {
                let wanted = (x - anchor.0, y - anchor.1);
                self.scroll_to(wanted.0, wanted.1);
                if pointer_zoom {
                    self.pending_scroll_to = Some((from_origin, (self.view.x, self.view.y)));
                    let point = self.still_under(page, point, anchor, wanted);
                    self.zoom_anchor = Some((anchor, page, point));
                }
            }
        }
        Task::batch([self.schedule(), timer])
    }

    /// Whether the pages fit across the view, so they sit centred in it.
    fn fits_across(&self) -> bool {
        self.layout.content.width <= self.view.width + FITS_SLACK
    }

    /// Whether the pages fit down the view, so it cannot scroll down.
    fn fits_down(&self) -> bool {
        self.layout.content.height <= self.view.height + FITS_SLACK
    }

    /// Wish 152: pages that fit across the view stay centred as they zoom,
    /// and follow the pointer only once they no longer fit. A step that
    /// takes them from fitting to not fitting therefore zooms around the
    /// point that was under the pointer at the zoom where they just filled
    /// the view, as if the step had been split there. So the page leaves the
    /// centre with no jump, and wherever the steps of a pinch fall, it ends
    /// in the same place. The same holds down the view, for pages short
    /// enough to fit it.
    ///
    /// Wish 155: across, what counts is the rows the view reaches down to
    /// after the step, as only they set how wide the pages' column is. So
    /// in a book of narrow pages with a few wide ones, the narrow pages stay
    /// centred until they fill the view themselves. If the step brings into
    /// view a page that was already too wide at the zoom before it, as
    /// zooming out can, the view centres it over the pages that fitted, as
    /// scrolling to it does. This centres the pages' column for that view.
    fn past_fitting(
        &mut self,
        page: usize,
        mut point: Point,
        anchor: (f32, f32),
        fitted: (bool, bool),
        zoomed_from: f32,
    ) -> Point {
        let viewport = size_of(&self.view);
        let filling = |viewer: &Self, zoom: f32, shown: Option<std::ops::Range<usize>>| {
            let mut layout = layout::layout_for(
                viewer.placement,
                viewer.mode,
                &viewer.info.page_sizes,
                viewer.current,
                zoom,
                viewport,
            );
            layout.centre_across(shown);
            layout
                .page_area(page)
                .map(|area| (area, layout::points_to_pixels(zoom)))
        };
        // While pages fit, the view sits at the start of that axis.
        if fitted.1
            && !self.fits_down()
            && let Some(zoom) = layout::fits_down_until(
                self.placement,
                self.mode,
                &self.info.page_sizes,
                self.current,
                viewport.height,
            )
            && let Some((area, scale)) = filling(self, zoom, None)
        {
            point.y = (anchor.1 - area.y) / scale;
        }
        // Down first: where the view lands down the pages decides which
        // rows it shows, and so how wide their column is.
        let Some((_, y)) = self.layout.to_document(page, point) else {
            return point;
        };
        let top = self.clamped_view(self.view.x, y - anchor.1).y;
        let shown = Some(self.layout.shown(&Area {
            y: top,
            ..self.view
        }));
        self.layout.centre_across(shown.clone());
        if fitted.0
            && !self.fits_across()
            && let Some(zoom) = layout::fits_across_until(
                self.placement,
                self.mode,
                &self.info.page_sizes,
                self.current,
                viewport.width,
                shown.clone(),
            )
        {
            if zoomed_from <= zoom * 1.001 {
                if let Some((area, scale)) = filling(self, zoom, shown) {
                    point.x = (anchor.0 - area.x) / scale;
                }
            } else if let Some(area) = self.layout.page_area(page) {
                let middle = (self.layout.content.width - self.view.width) / 2.0;
                let scale = layout::points_to_pixels(self.layout.zoom);
                point.x = (middle + anchor.0 - area.x) / scale;
            }
        }
        point
    }

    /// The point of `page` the next step of a pinch zooms around: `point`,
    /// unless the view could not scroll to keep it under the pointer, as
    /// when the pages fit or the view is at an edge. Then it is the point
    /// that is under the pointer now, so the pinch goes on from where the
    /// page is rather than catching up with a point the pointer left.
    fn still_under(
        &self,
        page: usize,
        point: Point,
        anchor: (f32, f32),
        wanted: (f32, f32),
    ) -> Point {
        let Some(area) = self.layout.page_area(page) else {
            return point;
        };
        let scale = layout::points_to_pixels(self.layout.zoom);
        let under = |view: f32, anchor: f32, start: f32, held: f32, wanted: f32| {
            if (view - wanted).abs() > FITS_SLACK {
                (view + anchor - start) / scale
            } else {
                held
            }
        };
        Point::new(
            under(self.view.x, anchor.0, area.x, point.x, wanted.0),
            under(self.view.y, anchor.1, area.y, point.y, wanted.1),
        )
    }

    /// Sends [`PdfMessage::ZoomStill`] after `wait`, unless one is already
    /// on its way.
    fn zoom_timer(&mut self, wait: Duration) -> Task<PdfMessage> {
        if self.zoom_timer {
            return Task::none();
        }
        self.zoom_timer = true;
        Task::perform(
            crate::image::editor::spawn(move || std::thread::sleep(wait)),
            |_| PdfMessage::ZoomStill,
        )
    }

    /// Once a zoom by steps has been still for [`ZOOM_STILL`]: drops the
    /// tiles of the zooms it passed through, keeping this zoom's and the
    /// one it rested at before, and draws this one.
    fn zoom_still(&mut self) -> Task<PdfMessage> {
        self.zoom_timer = false;
        let Some((moved, rested)) = self.zooming else {
            return Task::none();
        };
        let still = moved.elapsed();
        if still < ZOOM_STILL {
            return self.zoom_timer(ZOOM_STILL - still);
        }
        self.zooming = None;
        self.zoom_anchor = None;
        let scale = scale_key(self.render_scale());
        let mut freed = 0;
        self.tiles.retain(|key, (_, bytes, _)| {
            let keep = key.scale == scale || key.scale == rested;
            if !keep {
                freed += *bytes;
            }
            keep
        });
        self.tile_bytes -= freed;
        self.schedule()
    }

    fn go_to(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if self.mode != ViewMode::Continuous {
            self.relayout(self.current);
        }
        let mut point = point.unwrap_or_default();
        if self.placement != layout::Placement::Centered {
            // With no top inset, a link to the exact bottom edge would hide its
            // own page. Leave one logical point of paper under the bar.
            let last = self.info.page_sizes[page].height
                - 1.0 / layout::points_to_pixels(self.layout.zoom);
            point.y = point.y.min(last.max(0.0));
        }
        if let Some((x, y)) = self.layout.to_document(page, point) {
            // Across, only as far as needed to show the target: an outline
            // entry's left edge leaves a page already in view where it is.
            let in_view = x >= self.view.x && x <= self.view.x + self.view.width;
            let x = if point.x > 0.0 && !in_view {
                x - layout::MARGIN
            } else {
                self.view.x
            };
            self.scroll_to(x, y - self.placement.top_margin());
        }
        self.schedule()
    }

    fn show(&mut self, page: usize, point: Point, fit: Option<Fit>) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if let Some(fit) = fit.filter(|_| !self.locks.zoom) {
            self.fit = fit;
            if matches!(fit, Fit::Width | Fit::Page) {
                self.fit_page = Some(page);
            }
        }
        self.relayout(page);
        if let Some((x, y)) = self.layout.to_document(page, point) {
            self.scroll_to(x - self.view.width / 2.0, y - self.view.height / 2.0);
        }
        self.schedule()
    }

    /// Scrolls `rect` of `page` into view when it is not.
    fn reveal(&mut self, page: usize, rect: Rect) {
        if self.mode != ViewMode::Continuous && self.current != page {
            self.current = page;
            self.relayout(self.current);
        }
        self.pinned_page = None;
        let corner = |x, y| self.layout.to_document(page, Point::new(x, y));
        let (Some(top_left), Some(bottom_right)) =
            (corner(rect.x0, rect.y0), corner(rect.x1, rect.y1))
        else {
            return;
        };
        if self.mode == ViewMode::Continuous && self.selected_pages.is_empty() {
            self.page_cause = PageChangeCause::Navigated(page);
        }
        let visible = self.view.contains(top_left.0, top_left.1)
            && self.view.contains(bottom_right.0, bottom_right.1);
        if !visible {
            self.moved(PageMove::Stepped);
            let middle = (
                (top_left.0 + bottom_right.0) / 2.0,
                (top_left.1 + bottom_right.1) / 2.0,
            );
            self.scroll_to(
                middle.0 - self.view.width / 2.0,
                middle.1 - self.view.height / 2.0,
            );
        }
    }

    /// Peeks at where the link at a document-space point goes, if it goes
    /// to a page of this document.
    fn start_peek(&mut self, x: f32, y: f32) -> Task<PdfMessage> {
        let Some(LinkTarget::Page { index, point }) = self.link_at(x, y) else {
            return Task::none();
        };
        if index >= self.page_count() {
            return Task::none();
        }
        self.peeks += 1;
        self.peek = Some(Peek {
            page: index,
            point,
            anchor: (x, y),
            size: (0.0, 0.0),
            image: None,
            generation: self.peeks,
        });
        match self.displays.get(&index).cloned() {
            Some(display) => self.render_peek(&display),
            None => self.ensure_display(index),
        }
    }

    /// Renders the peek's slice, sharp at the screen's scale.
    fn render_peek(&mut self, display: &Arc<dyn PageDisplay>) -> Task<PdfMessage> {
        let size = display.size();
        let device_scale = self.device_scale;
        let Some(peek) = &mut self.peek else {
            return Task::none();
        };
        let depth = PEEK_DEPTH.min(size.height);
        let target = peek.point.map_or(0.0, |point| point.y);
        let top = (target - 12.0).clamp(0.0, (size.height - depth).max(0.0));
        let scale = PEEK_WIDTH * device_scale / size.width.max(1.0);
        let (width, height) = prev_pdf::engine::page_pixels(size, scale);
        let y = (top * scale).floor() as u32;
        let area = PixelRect {
            x: 0,
            y: y as i32,
            width,
            height: ((depth * scale).ceil() as u32).min(height.saturating_sub(y)),
        };
        peek.size = (size.width, area.height as f32 / scale);
        let generation = peek.generation;
        let display = paper::screen_images(
            Arc::clone(display),
            self.paper_mode,
            self.enhancements.get(&peek.page).map_or(&[], Vec::as_slice),
        );
        let receiver = self
            .pool
            .render(display, scale, area, 0, self.pictures.clone());
        self.picture(receiver, move |result| {
            PdfMessage::PeekReady(
                generation,
                result
                    .ok()
                    .and_then(Result::ok)
                    .map(|bitmap| to_handle(bitmap).0),
            )
        })
    }

    pub(super) fn take_reading_place_change(&mut self) -> Option<prev_store::places::Place> {
        self.reading_place_change.take()
    }

    pub(super) fn current_reading_place(&self) -> Option<prev_store::places::Place> {
        self.reading_place()
    }

    /// The document is about to be shown in another window, whose scroller
    /// starts at the top: once laid out there, it goes back to the page,
    /// zoom and point it shows now, as a document reopened at its reading
    /// place does (wish 144).
    pub(super) fn carry_place(&mut self) {
        if self.place_to_restore.is_none()
            && self.view.height > 0.
            && self.view.width > 0.
            && let Some(place) = self.reading_place()
        {
            self.place_to_restore = Some(place);
            self.carried_fit = Some((self.fit, self.fit_page));
        }
    }

    /// The chooser already occupies the other pane. Start in the owner's
    /// coordinates and let the new scroller report its actual size.
    pub(super) fn start_reference(&mut self, owner: &Self) -> Task<PdfMessage> {
        self.mode = owner.mode;
        self.fit = owner.fit;
        self.fit_page = owner.fit_page;
        self.current = owner.current;
        self.view = owner.view;
        self.relayout(self.current);
        self.place_to_restore = owner.reading_place();
        self.carried_fit = Some((self.fit, self.fit_page));
        self.schedule()
    }

    fn reading_place(&self) -> Option<prev_store::places::Place> {
        use prev_store::places::{Layout, Place, SavedFit};
        let (page, point) = self.here()?;
        Some(Place {
            page,
            x: point.x,
            y: point.y,
            zoom: self.layout.zoom,
            fit: Some(match self.fit {
                Fit::Width => SavedFit::Width,
                Fit::Page => SavedFit::Page,
                Fit::Zoom(_) => SavedFit::Fixed,
            }),
            layout: match self.mode {
                ViewMode::Continuous => Layout::Continuous,
                ViewMode::SinglePage => Layout::SinglePage,
                ViewMode::TwoPages => Layout::TwoPages,
            },
            sidebar: None,
            sidebar_only: false,
        })
    }

    fn restore_place(&mut self, place: prev_store::places::Place) {
        use prev_store::places::Layout;
        self.mode = match place.layout {
            Layout::Continuous => ViewMode::Continuous,
            Layout::SinglePage => ViewMode::SinglePage,
            Layout::TwoPages => ViewMode::TwoPages,
        };
        // Fit only once at the measured pane size. Fitting after a
        // provisional fixed-zoom layout clamps points in the page gap
        // and emits a second, conflicting scroll operation.
        let carried = self.carried_fit.take();
        if let Some((fit, page)) = carried {
            self.fit = fit;
            self.fit_page = page;
        } else if !self.locks.zoom {
            use prev_store::places::SavedFit;
            self.fit = match place.fit {
                Some(SavedFit::Width) => Fit::Width,
                Some(SavedFit::Page) => Fit::Page,
                // Old places stored only a number. Recover an exact width fit
                // at this size, leaving actual size and other zooms alone.
                None if place.zoom != 1.0
                    && place.zoom
                        == layout::zoom_for(
                            self.placement,
                            Fit::Width,
                            self.mode,
                            &self.info.page_sizes,
                            place.page,
                            Some(place.page),
                            size_of(&self.view),
                        ) =>
                {
                    Fit::Width
                }
                _ => Fit::Zoom(place.zoom.clamp(layout::MIN_ZOOM, layout::MAX_ZOOM)),
            };
            self.fit_page = (!matches!(self.fit, Fit::Zoom(_))).then_some(place.page);
        }
        self.relayout(place.page);
        if let Some((x, y)) = self
            .layout
            .to_document(place.page, Point::new(place.x, place.y))
        {
            if carried.is_some() {
                // Changing the layout is not a page command. Preserve an
                // explicit page selection and the current page counter.
                self.page_cause = PageChangeCause::Relaid(Some(place.page));
                self.pinned_page = Some(place.page);
                self.current = place.page;
            } else {
                self.pin_destination(place.page);
            }
            self.scroll_to(x, y);
        }
    }

    /// Where the view is: the current page, and the point of it at the
    /// view's top left corner, in page points, which may lie in the gap
    /// above it.
    fn here(&self) -> Option<(usize, Point)> {
        let point = self
            .layout
            .to_page(self.current, self.view.x, self.view.y)?;
        Some((self.current, point))
    }

    /// Goes to `point` of `page`, remembering where the view was, for Back.
    fn jump(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        let before = self.view.drawn();
        let origin = self.here();
        let task = self.go_to(page, point);
        // A link back to the very same line is not a new branch. In
        // particular it must not erase an existing Forward destination.
        if let Some(here) = origin
            && (self.current != here.0 || self.view.drawn() != before)
        {
            self.record_jump(here);
        }
        task
    }

    fn record_jump(&mut self, here: (usize, Point)) {
        Self::remember(&mut self.back, here);
        self.forward.clear();
    }

    fn remember(stack: &mut Vec<(usize, Point)>, stop: (usize, Point)) {
        if stack.last() == Some(&stop) {
            return;
        }
        if stack.len() >= HISTORY {
            stack.remove(0);
        }
        stack.push(stop);
    }

    pub(super) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
            || (!self.edit.image_mode && self.page_count() > 0
                && (self.current != 0 || self.view.y >= 0.5 || self.view.x >= 0.5))
    }

    pub(super) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Back through actual stops first. With none left, the beginning is
    /// one more reversible destination, even after an ordinary scroll.
    fn travel(&mut self, back: bool) -> Task<PdfMessage> {
        if back && !self.can_go_back() || !back && !self.can_go_forward() {
            return Task::none();
        }
        let here = self.here();
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let destination = from.pop();
        if let Some(here) = here {
            Self::remember(to, here);
        }
        let page = destination.map_or(0, |(page, _)| page);
        self.zoom_anchor = None;
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if self.mode != ViewMode::Continuous {
            self.relayout(self.current);
        }
        match destination {
            Some((_, point)) => {
                if let Some((x, y)) = self.layout.to_document(page, point) {
                    self.scroll_to(x, y);
                }
            }
            None => self.scroll_to(0., 0.),
        }
        self.schedule()
    }

    fn step_page(&mut self, step: i64) -> Task<PdfMessage> {
        // Two pages steps a pair at a time, from its left page.
        let current = self.current as i64;
        let target = match self.mode {
            ViewMode::TwoPages => current - current % 2 + step * 2,
            _ => current + step,
        };
        let target = target.clamp(0, self.page_count() as i64 - 1) as usize;
        self.go_to(target, None)
    }

    /// Renders what the view needs, cancels what it no longer needs.
    /// Where other work on `page` goes, its preview and text: with its
    /// tiles on the one-at-a-time thread unless the page is known to be
    /// slow, as scans are. Side by side with the tiles of a typed page it
    /// would only hold them up, all waiting on MuPDF in turn.
    fn pool_for(&self, page: usize) -> Arc<RenderPool> {
        let slow = self
            .tile_costs
            .get(&page)
            .and_then(|cost| cost.slow())
            .unwrap_or(self.slow_pages);
        if slow {
            Arc::clone(&self.pool)
        } else {
            self.serial_pool()
        }
    }

    /// The worker that draws this viewer's cheap pages one at a time.
    pub(crate) fn serial_pool(&self) -> Arc<RenderPool> {
        one_at_a_time()
    }

    /// Follows the scroll's speed and direction from each move of the view.
    fn note_scroll(&mut self, view: &Area, resized: bool) {
        let now = Instant::now();
        let moved = view.y - self.view.y;
        if resized || moved == 0.0 {
            return;
        }
        let speed = match self.scrolled_at {
            Some(at) if now.duration_since(at) < SCROLL_RESTED => {
                let seconds = now.duration_since(at).as_secs_f32().max(0.001);
                let instant = moved / seconds;
                // A reversal is followed at once; otherwise smoothed.
                if instant.signum() == self.scroll_speed.signum() {
                    0.5 * self.scroll_speed + 0.5 * instant
                } else {
                    instant
                }
            }
            // A first move after rest: its direction, at reading speed.
            _ => moved.signum() * 500.0,
        };
        self.scroll_speed = speed;
        self.scrolled_at = Some(now);
    }

    /// The part of the document whose tiles are drawn ahead of the view:
    /// the view stretched in the scroll's direction by a screen or more,
    /// more the faster it goes, and a little the other way. Down when the
    /// view has not moved.
    pub fn ahead_area(&self) -> Area {
        // Once the view has rested, one screen in the last direction.
        let moving = self
            .scrolled_at
            .is_some_and(|at| at.elapsed() < SCROLL_RESTED);
        let speed = if moving {
            self.scroll_speed
        } else {
            self.scroll_speed.signum() * f32::MIN_POSITIVE
        };
        let screens = (AHEAD_LEAST + speed.abs() / AHEAD_SPEED).min(AHEAD_MOST);
        let (above, below) = if speed < 0.0 {
            (screens, BEHIND)
        } else {
            (BEHIND, screens)
        };
        let height = self.view.height;
        let top = (self.view.y - above * height).max(0.0);
        let bottom = (self.view.y + height + below * height).min(self.layout.content.height);
        Area {
            x: self.view.x,
            y: top,
            width: self.view.width,
            height: (bottom - top).max(0.0),
        }
    }

    pub fn schedule(&mut self) -> Task<PdfMessage> {
        let mut tasks = Vec::new();
        let visible = self.layout.visible_pages(&self.view);
        let mut wanted_pages: Vec<usize> = visible.clone();
        // Prefetch the pages around the visible ones.
        if let (Some(&first), Some(&last)) = (visible.iter().min(), visible.iter().max()) {
            wanted_pages.extend(first.checked_sub(1));
            wanted_pages.extend((last + 1 < self.page_count()).then_some(last + 1));
        }

        self.texts_requested.retain(|page, ticket| {
            let keep = wanted_pages.contains(page)
                || self.pending_copy.is_some_and(|copy| copy.includes_page(*page));
            if !keep {
                ticket.cancel();
            }
            keep
        });

        for &page in &wanted_pages {
            if self.displays.contains_key(&page) {
                self.touch_display(page);
            }
            tasks.push(self.ensure_display(page));
            tasks.push(self.ensure_markup(page));
            if !self.links.contains_key(&page) && self.links_requested.insert(page) {
                let receiver = self.handle.links(page);
                tasks.push(self.current(receiver, move |result| {
                    PdfMessage::LinksReady(
                        page,
                        result.ok().and_then(Result::ok).unwrap_or_default(),
                    )
                }));
            }
        }

        self.trim_page_caches();
        let scale = self.render_scale();
        let mut wanted_tiles = HashSet::new();
        // While a zoom moves, nothing new is drawn: its stand-ins show.
        let moving = self.zooming.is_some();
        if !moving {
            // A Copy or manual recognition started during a zoom must
            // resume even if its page is no longer on screen.
            if let Some(copy) = self.pending_copy {
                tasks.push(self.copy_text(copy));
            }
            if !self.ocr_manual_waiting.is_empty() {
                for page in std::mem::take(&mut self.ocr_manual_waiting) {
                    if let Some(display) = self.displays.get(&page).cloned() {
                        tasks.push(self.request_ocr(page, &display, true));
                    } else {
                        self.ocr_manual_waiting.insert(page);
                        tasks.push(self.ensure_display(page));
                    }
                }
            }
        }
        self.serial_in_flight
            .retain(|key| self.tiles_in_flight.contains_key(key));
        for (order, &page) in visible.iter().enumerate() {
            let Some(display) = self.displays.get(&page).cloned() else {
                continue;
            };
            // Cheap tiles go one at a time, slow ones side by side; a page
            // not yet measured goes as the last one measured did.
            let cost = Arc::clone(self.tile_costs.entry(page).or_default());
            let known = cost.slow();
            // Let the first tiles measure an unknown document. Once a scan
            // is detected, show the next preview before its parallel tiles.
            let preview = order as u32 + if known.is_none() && !self.slow_pages { 17 } else { 0 };
            tasks.push(self.request_preview(page, &display, preview));
            tasks.push(self.request_text(page, &display));
            if self.should_auto_ocr(page) {
                tasks.push(self.request_ocr(page, &display, false));
            }
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            if let Some(slow) = known {
                self.slow_pages = slow;
            }
            for tile in layout::visible_tiles(&area, &self.view, self.device_scale) {
                let key = self.tile_key(page, &tile);
                let serial = self.goes_serial(&key, known);
                wanted_tiles.insert(key);
                // A tile drawn ahead that the view has reached is no longer
                // the first to give way, and if still waiting for a worker
                // is moved up among the view's own.
                let was_ahead = self.ahead_in_flight.remove(&key);
                if let Some(entry) = self.tiles.get_mut(&key) {
                    self.use_clock += 1;
                    entry.2 = self.use_clock;
                    continue;
                }
                if moving {
                    continue;
                }
                // A tile waiting on the one-at-a-time thread for a page now
                // known to be slow moves to the pool.
                if self.serial_in_flight.contains(&key) && !serial {
                    if let Some((ticket, _)) = self.tiles_in_flight.remove(&key) {
                        ticket.cancel();
                    }
                    self.serial_in_flight.remove(&key);
                }
                let priority = 16 + (order as u32).min(TEXT_PRIORITY - 32);
                if let Some((ticket, _)) = self.tiles_in_flight.get(&key) {
                    if was_ahead {
                        let pool = if self.serial_in_flight.contains(&key) {
                            self.serial_pool()
                        } else {
                            Arc::clone(&self.pool)
                        };
                        pool.raise(ticket, priority);
                    }
                    continue;
                }
                let ticket = Ticket::new();
                self.tiles_in_flight
                    .insert(key, (ticket.clone(), Instant::now()));
                let reply = ticket.clone();
                let drawing = paper::screen_images(
                    Arc::clone(&display),
                    self.paper_mode,
                    self.image_edits(page),
                );
                let receiver = if serial {
                    self.serial_in_flight.insert(key);
                    let timed: Arc<dyn PageDisplay> = Arc::new(Timed {
                        display: drawing,
                        cost: Arc::clone(&cost),
                    });
                    self.serial_pool()
                        .render(timed, scale, tile, priority, ticket)
                } else {
                    self.pool.render(drawing, scale, tile, priority, ticket)
                };
                tasks.push(self.picture(receiver, move |result| {
                    PdfMessage::TileReady(
                        key,
                        reply,
                        result.ok().and_then(Result::ok).map(to_handle),
                    )
                }));
            }
        }
        if !moving {
            self.draw_ahead(scale, &mut wanted_tiles, &mut tasks);
        }
        self.tiles_in_flight.retain(|key, (ticket, _)| {
            let keep = wanted_tiles.contains(key);
            if !keep {
                ticket.cancel();
            }
            keep
        });
        self.ahead_in_flight
            .retain(|key| self.tiles_in_flight.contains_key(key));
        Task::batch(tasks)
    }

    /// Whether a tile goes to the one-at-a-time thread: those of cheap
    /// pages do, those of slow pages do not. On a page not yet measured the
    /// first two do, so they are timed, and the rest go as the last page
    /// measured did.
    fn goes_serial(&self, key: &TileKey, known: Option<bool>) -> bool {
        match known {
            Some(slow) => !slow,
            None => {
                !self.slow_pages
                    || self.serial_in_flight.contains(key)
                    || self
                        .serial_in_flight
                        .iter()
                        .filter(|other| other.page == key.page)
                        .count()
                        < 2
            }
        }
    }

    /// Takes in a drawn tile. Only the reply to the request now on its way
    /// settles that request: an older one for the same tile, from before it
    /// moved between workers, leaves its replacement waiting. A tile that
    /// replaces one already kept frees the bytes of the one replaced.
    fn tile_ready(
        &mut self,
        key: TileKey,
        ticket: &Ticket,
        result: Option<(Handle, usize)>,
    ) -> Task<PdfMessage> {
        let answered = self
            .tiles_in_flight
            .get(&key)
            .is_some_and(|(waiting, _)| waiting.is(ticket));
        let (was_ahead, was_serial) = if answered {
            if let Some((_, requested)) = self.tiles_in_flight.remove(&key) {
                if self.tile_latencies.len() == LATENCY_SAMPLES {
                    self.tile_latencies.pop_front();
                }
                self.tile_latencies.push_back(requested.elapsed());
            }
            (
                self.ahead_in_flight.remove(&key),
                self.serial_in_flight.remove(&key),
            )
        } else {
            (false, false)
        };
        // A late tile no longer asked for, at a zoom no longer shown, is kept
        // only as a stand-in for a page with nothing drawn: else the trim to
        // two zooms after a pinch would not hold.
        let unasked = !answered && !self.tiles_in_flight.contains_key(&key);
        let old_zoom = key.scale != scale_key(self.render_scale())
            && self.tiles.range(page_tiles(key.page)).next().is_some();
        // Nor is one for a page out of view, such as a tile drawn ahead and
        // given up once drawn, kept past the three quarters of memory that
        // drawing ahead may fill.
        let no_room = result
            .as_ref()
            .is_some_and(|(_, bytes)| *bytes > self.ahead_room(self.tile_share()))
            && !self.layout.visible_pages(&self.view).contains(&key.page);
        let background =
            self.tile_share.is_none() && !self.layout.visible_pages(&self.view).contains(&key.page);
        let unwanted = background || (unasked && (old_zoom || no_room));
        if let Some((handle, bytes)) = result.filter(|_| !unwanted) {
            // Older generations of this exact tile are no longer needed once
            // a fresher generation arrives.
            if key.generation > 0 {
                let stale: Vec<TileKey> = self
                    .tiles
                    .range(page_tiles(key.page))
                    .map(|(k, _)| *k)
                    .filter(|other| {
                        other.page == key.page
                            && other.scale == key.scale
                            && other.x == key.x
                            && other.y == key.y
                            && other.generation < key.generation
                    })
                    .collect();
                for old_key in stale {
                    if let Some((_, old_bytes, _)) = self.tiles.remove(&old_key) {
                        self.tile_bytes -= old_bytes;
                    }
                }
            }
            self.use_clock += 1;
            // A tile drawn ahead and not yet seen, or one no longer asked
            // for, is the first to go when memory runs short.
            let used = if was_ahead || !answered {
                0
            } else {
                self.use_clock
            };
            if let Some((_, replaced, _)) = self.tiles.insert(key, (handle, bytes, used)) {
                self.tile_bytes -= replaced;
            }
            self.tile_bytes += bytes;
            self.evict_tiles();
        }
        self.settle_lift();
        // A page found slow moves its waiting tiles to the pool.
        let page_slow = self
            .tile_costs
            .get(&key.page)
            .is_some_and(|cost| cost.slow() == Some(true));
        if was_serial
            && page_slow
            && self
                .serial_in_flight
                .iter()
                .any(|other| other.page == key.page)
        {
            return self.schedule();
        }
        Task::none()
    }

    /// The tiles of [`Self::ahead_area`] not in `wanted` (the view's own):
    /// all of them, to keep those already drawn or on their way; those to
    /// request, nearest to the view first, each with its page and place;
    /// and the pages ahead not yet parsed.
    #[expect(clippy::type_complexity, reason = "Return requested tiles, upcoming jobs and page priorities together")]
    fn plan_ahead(
        &self,
        wanted: &HashSet<TileKey>,
    ) -> (Vec<TileKey>, Vec<(usize, PixelRect, TileKey)>, Vec<usize>) {
        let ahead = self.ahead_area();
        let view = self.view;
        let distance = |y: f32, height: f32| {
            if y + height <= view.y {
                view.y - (y + height)
            } else {
                (y - (view.y + view.height)).max(0.0)
            }
        };
        let mut all = Vec::new();
        let mut chosen = Vec::new();
        let mut unparsed = Vec::new();
        for page in self.layout.visible_pages(&ahead) {
            if !self.displays.contains_key(&page) {
                unparsed.push(page);
                continue;
            }
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            for tile in layout::visible_tiles(&area, &ahead, self.device_scale) {
                let key = self.tile_key(page, &tile);
                if wanted.contains(&key) {
                    continue;
                }
                all.push(key);
                if self.tiles.contains_key(&key) || self.tiles_in_flight.contains_key(&key) {
                    continue;
                }
                let y = area.y + tile.y as f32 / self.device_scale;
                let height = tile.height as f32 / self.device_scale;
                chosen.push((distance(y, height), page, tile, key));
            }
        }
        chosen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let chosen = chosen
            .into_iter()
            .map(|(_, page, tile, key)| (page, tile, key))
            .collect();
        (all, chosen, unparsed)
    }

    /// Bytes of tiles that may still be drawn ahead with `share` bytes for
    /// this window's tiles: up to three quarters of it, counting tiles kept
    /// and, at their largest, tiles asked for and not yet arrived.
    fn ahead_room(&self, share: usize) -> usize {
        let largest = (layout::TILE * layout::TILE * 4) as usize;
        let expected = self.tile_bytes + self.tiles_in_flight.len() * largest;
        (share / 4 * 3).saturating_sub(expected)
    }

    /// Requests the tiles [`Self::plan_ahead`] chooses, after everything
    /// in view, while the window's tile memory is under three quarters
    /// full; and keeps the ones already on their way, still ahead.
    fn draw_ahead(
        &mut self,
        scale: f32,
        wanted: &mut HashSet<TileKey>,
        tasks: &mut Vec<Task<PdfMessage>>,
    ) {
        // Previews have their own cache. At deep zoom sharp tiles can
        // exhaust their budget several pages before the next fast jump.
        for page in self.layout.visible_pages(&self.ahead_area()) {
            if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
                continue;
            }
            if let Some(display) = self.displays.get(&page).cloned() {
                tasks.push(self.request_preview(page, &display, TEXT_PRIORITY - 1));
            } else {
                tasks.push(self.ensure_display(page));
            }
        }
        let mut room = self.ahead_room(self.tile_share());
        if room == 0 {
            return;
        }
        let (all, mut chosen, unparsed) = self.plan_ahead(wanted);
        // Until a scroll gives us a direction, spend at most three tiles
        // speculatively. Count completed work too, so each reply doesn't
        // refill another screen of tiles at a zoom we may be leaving.
        if self
            .scrolled_at
            .is_none_or(|at| at.elapsed() >= SCROLL_RESTED)
        {
            let already = all.len().saturating_sub(chosen.len());
            chosen.truncate(3usize.saturating_sub(already));
        }
        for page in unparsed {
            tasks.push(self.ensure_display(page));
        }
        // Tiles ahead already on their way stay wanted while still ahead.
        wanted.extend(all);
        let chosen: Vec<_> = chosen
            .into_iter()
            .filter_map(|(page, tile, key)| {
                Some((page, tile, key, self.displays.get(&page).cloned()?))
            })
            .take_while(|(_, tile, _, _)| {
                let bytes = tile.width as usize * tile.height as usize * 4;
                room = room.saturating_sub(bytes);
                room > 0
            })
            .collect();
        for (page, tile, key, display) in chosen {
            let cost = Arc::clone(self.tile_costs.entry(page).or_default());
            let serial = self.goes_serial(&key, cost.slow());
            let ticket = Ticket::new();
            self.tiles_in_flight
                .insert(key, (ticket.clone(), Instant::now()));
            self.ahead_in_flight.insert(key);
            let reply = ticket.clone();
            let display = paper::screen_images(display, self.paper_mode, self.image_edits(page));
            let receiver = if serial {
                self.serial_in_flight.insert(key);
                let timed: Arc<dyn PageDisplay> = Arc::new(Timed { display, cost });
                self.serial_pool()
                    .render(timed, scale, tile, AHEAD_PRIORITY, ticket)
            } else {
                self.pool
                    .render(display, scale, tile, AHEAD_PRIORITY, ticket)
            };
            tasks.push(self.picture(receiver, move |result| {
                PdfMessage::TileReady(key, reply, result.ok().and_then(Result::ok).map(to_handle))
            }));
        }
    }

    fn request_preview(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
        priority: u32,
    ) -> Task<PdfMessage> {
        if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
            return Task::none();
        }
        let generation = self.generation(page);
        if let Some(pending) = self.previews_requested.get_mut(&page)
            && pending.generation == generation
        {
            // Like the sharp tiles, a preview requested ahead moves up
            // when reached. Leave all other pages behind visible work.
            if priority < pending.priority {
                pending.pool.raise(&pending.ticket, priority);
                pending.priority = priority;
            }
            return Task::none();
        }
        let size = display.size();
        let scale = PREVIEW_WIDTH / size.width.max(1.0);
        let (width, height) = prev_pdf::engine::page_pixels(size, scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let pending = PendingPreview {
            pool: self.pool_for(page),
            ticket: Ticket::new(),
            priority,
            generation,
        };
        let receiver = pending.pool.render(
            paper::screen_images(Arc::clone(display), self.paper_mode, self.image_edits(page)),
            scale,
            area,
            priority,
            pending.ticket.clone(),
        );
        self.previews_requested.insert(page, pending);
        self.picture(receiver, move |result| {
            PdfMessage::PreviewReady(
                page,
                generation,
                result
                    .ok()
                    .and_then(Result::ok)
                    .map(|bitmap| to_handle(bitmap).0),
            )
        })
    }

    fn cancel_text_requests(&mut self) {
        for (_, ticket) in self.texts_requested.drain() {
            ticket.cancel();
        }
    }

    fn cancel_text(&mut self, page: usize) {
        if let Some(ticket) = self.texts_requested.remove(&page) {
            ticket.cancel();
        }
    }

    fn request_text(&mut self, page: usize, display: &Arc<dyn PageDisplay>) -> Task<PdfMessage> {
        if self.zooming.is_some() || self.texts.contains_key(&page) || self.texts_requested.contains_key(&page) {
            return Task::none();
        }
        let ticket = Ticket::new();
        self.texts_requested.insert(page, ticket.clone());
        let read_from = SharedDisplay(Arc::clone(display));
        let receiver = self.pool_for(page).text(Arc::clone(display), TEXT_PRIORITY, ticket.clone());
        self.current(receiver, move |result| {
            PdfMessage::TextReady(
                page,
                read_from,
                result.ok().and_then(Result::ok).map(Arc::new),
                Some(ticket),
            )
        })
    }

    /// Takes in a page's text, if read from the page as it now shows:
    /// text read from a page since edited is not kept, whatever order the
    /// replies came in.
    fn text_ready(
        &mut self,
        page: usize,
        read_from: &SharedDisplay,
        text: Option<Arc<TextLayout>>,
    ) -> Task<PdfMessage> {
        let shown = self
            .displays
            .get(&page)
            .is_some_and(|display| Arc::ptr_eq(display, &read_from.0));
        if !shown {
            // Read from the page before an edit: a Copy waiting for it asks
            // again for the edited page's text.
            return match self.pending_copy {
                Some(selection) => self.copy_text(selection),
                None => Task::none(),
            };
        }
        match text {
            Some(text) => {
                let looks_scanned = crate::pdf::ocr::looks_scanned(&text);
                self.native_texts.insert(page, Arc::clone(&text));
                // Keep manual OCR text if the user already recognized this page.
                if !self.ocr_pages.contains(&page) {
                    self.texts.insert(page, text);
                }
                let ocr_task = if looks_scanned
                    && self.live_text_enabled
                    && !self.ocr_forced_native.contains(&page)
                    && !self.ocr_attempted.contains(&page)
                    && self.is_near_visible(page)
                {
                    let display = Arc::clone(&read_from.0);
                    self.request_ocr(page, &display, false)
                } else {
                    Task::none()
                };
                if let Some(selection) = self.pending_copy {
                    return Task::batch([ocr_task, self.copy_text(selection)]);
                }
                return ocr_task;
            }
            None => {
                // The page as it shows could not be read: asking again
                // would fail again.
                self.copy_failed(page);
            }
        }
        if let Some(selection) = self.pending_copy {
            return self.copy_text(selection);
        }
        Task::none()
    }

    pub fn set_live_text_enabled(&mut self, enabled: bool) -> Task<PdfMessage> {
        if self.live_text_enabled == enabled {
            return Task::none();
        }
        self.live_text_enabled = enabled;
        if enabled {
            self.schedule()
        } else {
            Task::none()
        }
    }

    pub fn is_page_ocr(&self, page: usize) -> bool {
        self.ocr_pages.contains(&page)
    }

    pub fn page_has_native_text(&self, page: usize) -> bool {
        self.native_texts
            .get(&page)
            .is_some_and(|layout| !layout.is_empty())
    }

    fn is_near_visible(&self, page: usize) -> bool {
        let visible = self.layout.visible_pages(&self.view);
        if visible.is_empty() {
            return page == self.current;
        }
        let first = visible.iter().copied().min().unwrap_or(self.current);
        let last = visible.iter().copied().max().unwrap_or(self.current);
        page >= first.saturating_sub(1) && page <= last + 1
    }

    fn should_auto_ocr(&self, page: usize) -> bool {
        self.live_text_enabled
            && !self.ocr_forced_native.contains(&page)
            && !self.ocr_attempted.contains(&page)
            && !self.ocr_pages.contains(&page)
            && self
                .native_texts
                .get(&page)
                .is_some_and(|text| crate::pdf::ocr::looks_scanned(text))
    }

    fn request_ocr(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
        manual: bool,
    ) -> Task<PdfMessage> {
        if self.zooming.is_some() {
            if manual {
                self.ocr_manual_waiting.insert(page);
            }
            return Task::none();
        }
        if !manual && (self.ocr_attempted.contains(&page) || self.ocr_in_flight.len() >= 2) {
            return Task::none();
        }
        if !self.ocr_in_flight.insert(page) {
            return Task::none();
        }
        self.ocr_attempted.insert(page);
        let read_from = SharedDisplay(Arc::clone(display));
        let display_for_thread = Arc::clone(display);
        let (sender, receiver) = iced::futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new()
            .name(format!("prev-pdf-ocr-{page}"))
            .spawn(move || {
                let result = crate::pdf::ocr::recognize_page(&*display_for_thread).map(Arc::new);
                let _ = sender.send(result);
            });
        self.current(receiver, move |result| PdfMessage::OcrReady {
            page,
            read_from,
            result: result.unwrap_or_else(|_| Err("Text recognition was stopped".to_owned())),
            manual,
        })
    }

    fn recognize_page_text(&mut self, page: usize) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.ocr_forced_native.remove(&page);
        self.ocr_attempted.remove(&page);
        if let Some(display) = self.displays.get(&page).cloned() {
            self.request_ocr(page, &display, true)
        } else {
            self.ocr_manual_waiting.insert(page);
            self.ensure_display(page)
        }
    }

    fn use_native_page_text(&mut self, page: usize) -> Task<PdfMessage> {
        self.ocr_forced_native.insert(page);
        self.ocr_pages.remove(&page);
        if let Some(native) = self.native_texts.get(&page).cloned() {
            self.texts.insert(page, native);
        } else {
            self.texts.remove(&page);
            self.cancel_text(page);
        }
        if self
            .selection
            .is_some_and(|sel| sel.anchor.0 == page || sel.focus.0 == page)
        {
            self.selection = None;
        }
        self.schedule()
    }

    fn ocr_ready(
        &mut self,
        page: usize,
        read_from: &SharedDisplay,
        result: Result<Arc<TextLayout>, String>,
        manual: bool,
    ) -> Task<PdfMessage> {
        self.ocr_in_flight.remove(&page);
        let shown = self
            .displays
            .get(&page)
            .is_some_and(|display| Arc::ptr_eq(display, &read_from.0));
        if !shown || self.ocr_forced_native.contains(&page) {
            return Task::none();
        }
        match result {
            Ok(text) => {
                if text.is_empty() {
                    if manual {
                        self.requests.push(Request::Notice(format!(
                            "No text found on page {}",
                            page + 1
                        )));
                    }
                } else {
                    if !self.native_texts.contains_key(&page)
                        && let Some(existing) = self.texts.get(&page).cloned()
                    {
                        self.native_texts.insert(page, existing);
                    }
                    self.texts.insert(page, Arc::clone(&text));
                    self.ocr_pages.insert(page);
                    if self
                        .selection
                        .is_some_and(|sel| sel.anchor.0 == page || sel.focus.0 == page)
                    {
                        self.selection = None;
                    }
                    if !self.search.query.trim().is_empty()
                        && !self.search.matched_pages.contains(&page)
                    {
                        let matches = text.search(&self.search.query);
                        if !matches.is_empty() {
                            self.append_recognized_matches(page, matches);
                        }
                    }
                }
            }
            Err(error) => {
                if manual {
                    self.requests.push(Request::Notice(format!(
                        "Could not recognize text: {error}"
                    )));
                }
            }
        }
        let copy = match self.pending_copy {
            Some(selection) => self.copy_text(selection),
            None => Task::none(),
        };
        Task::batch([copy, self.schedule()])
    }

    fn ensure_markup(&mut self, page: usize) -> Task<PdfMessage> {
        if self.markup.contains_key(&page) || !self.markup_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.handle.markup(page);
        self.current(receiver, move |result| {
            PdfMessage::MarkupReady(page, result.ok().and_then(Result::ok))
        })
    }

    fn touch_display(&mut self, page: usize) {
        self.use_clock += 1;
        self.display_use.insert(page, self.use_clock);
    }

    // The worker owns the document. Evict only derived pictures, never
    // pending edits. Protect the visible area even at extreme zoom-out.
    fn trim_page_caches(&mut self) {
        const CAP: usize = 48;
        if self.displays.len() <= CAP && self.previews.len() <= CAP {
            return;
        }
        let visible = self.layout.visible_pages(&self.view);
        let protected = |p: &usize| visible.contains(p) || self.thumbnail_pages.contains(p);
        let oldest = |p: &usize| self.display_use.get(p).copied().unwrap_or_default();
        if self.displays.len() > CAP {
            let ahead = self.layout.visible_pages(&self.ahead_area());
            let mut victims: Vec<_> = self
                .displays
                .keys()
                .copied()
                .filter(|p| !protected(p) && !ahead.contains(p) && p.abs_diff(self.current) > 1)
                .collect();
            victims.sort_unstable_by_key(&oldest);
            for page in victims.into_iter().take(self.displays.len() - CAP) {
                self.displays.remove(&page);
            }
        }
        if self.previews.len() > CAP {
            let mut victims: Vec<_> = self
                .previews
                .keys()
                .copied()
                .filter(|p| !protected(p))
                .collect();
            victims.sort_unstable_by_key(oldest);
            for page in victims.into_iter().take(self.previews.len() - CAP) {
                self.previews.remove(&page);
                self.previews_stale.remove(&page);
            }
        }
        self.display_use
            .retain(|p, _| self.displays.contains_key(p) || self.previews.contains_key(p));
    }

    /// Requests the parsed page, unless it is loaded or on its way.
    fn ensure_display(&mut self, page: usize) -> Task<PdfMessage> {
        if self.displays.contains_key(&page) || !self.displays_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.handle.display(page);
        self.current(receiver, move |result| {
            PdfMessage::DisplayReady(page, result.ok().and_then(Result::ok).map(SharedDisplay))
        })
    }

    /// Requests previews for pages shown as sidebar thumbnails.
    pub fn request_thumbnails(
        &mut self,
        pages: impl IntoIterator<Item = usize>,
    ) -> Task<PdfMessage> {
        let count = self.page_count();
        let mut tasks = Vec::new();
        self.thumbnail_pages.clear();
        for page in pages.into_iter().filter(|page| *page < count) {
            self.thumbnail_pages.insert(page);
            if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
                continue;
            }
            match self.displays.get(&page).cloned() {
                Some(display) => tasks.push(self.request_preview(page, &display, 12)),
                None => {
                    self.thumbnails_waiting.insert(page);
                    tasks.push(self.ensure_display(page));
                }
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn set_tab_active(&mut self, active: bool) {
        if active == self.tile_share.is_some() {
            return;
        }
        self.tile_share = active.then(super::tile_budget::Share::new);
        if !active {
            let visible = self.layout.visible_pages(&self.view);
            self.tiles.retain(|key, (_, bytes, _)| {
                let keep = visible.contains(&key.page);
                if !keep {
                    self.tile_bytes -= *bytes;
                }
                keep
            });
        }
    }

    /// Gives back tile memory over this window's share, as when another
    /// window opened, without waiting for a tile to arrive.
    pub fn fit_tile_memory(&mut self) {
        self.evict_tiles();
    }

    /// Bytes of tiles this window may keep now.
    fn tile_share(&self) -> usize {
        #[cfg(test)]
        if let Some(share) = self.test_share {
            return share;
        }
        super::tile_budget::per_window()
    }

    /// Evicts least recently used tiles over the budget, keeping those the
    /// view uses now.
    fn evict_tiles(&mut self) {
        let budget = self.tile_share();
        if self.tile_bytes <= budget {
            return;
        }
        let mut by_age: Vec<(TileKey, u64, usize)> = self
            .tiles
            .iter()
            .map(|(key, (_, bytes, used))| (*key, *used, *bytes))
            .collect();
        by_age.sort_by_key(|(_, used, _)| *used);
        let scale = scale_key(self.render_scale());
        let visible: HashSet<usize> = self.layout.visible_pages(&self.view).into_iter().collect();
        // What a page in view shows while its own tiles are missing.
        let standing_in: HashSet<TileKey> = visible
            .iter()
            .filter(|page| !self.page_tiles_ready(**page))
            .flat_map(|page| self.stand_ins(*page).map(|(key, ..)| key))
            .collect();
        for (key, _, bytes) in by_age {
            if self.tile_bytes <= budget * 3 / 4 {
                break;
            }
            if (key.scale == scale && visible.contains(&key.page)) || standing_in.contains(&key) {
                continue;
            }
            self.tiles.remove(&key);
            self.tile_bytes -= bytes;
        }
    }

    // Selection and links.

    fn press(&mut self, x: f32, y: f32, clicks: u8, link: Option<LinkTarget>) -> Task<PdfMessage> {
        self.press = None;
        self.pressed_link = link;
        // Pressing inside an explicit Area crop box starts dragging it out as
        // an image; dragging over selected text always begins a normal text
        // selection rather than turning selected text into a dropped textbox.
        if clicks == 1
            && self.edit.tool == super::markup::Tool::Area
            && self.edit.text.is_none()
            && let Some(out) = self.drag_out_at(x, y)
        {
            self.edit.drag = Some(editing::Drag::Out { start: (x, y), out });
            return Task::none();
        }
        if !self.read_only
            && let Some(task) = self.editing_press(x, y, clicks)
        {
            return task;
        }
        self.text_press(x, y, clicks)
    }

    fn text_press(&mut self, x: f32, y: f32, clicks: u8) -> Task<PdfMessage> {
        self.press = Some((x, y));
        self.dragged = false;
        let Some(anchor) = self.layout.hit_nearest(x, y) else {
            return Task::none();
        };
        let granularity = match clicks {
            2 => Granularity::Word,
            3.. => Granularity::Line,
            _ => Granularity::Character,
        };
        self.selection = Some(TextSelection {
            anchor,
            focus: anchor,
            granularity,
        });
        Task::none()
    }

    fn drag(&mut self, x: f32, y: f32) {
        if !self.read_only && self.editing_drag(x, y) {
            return;
        }
        if let Some((press_x, press_y)) = self.press
            && (x - press_x).abs() + (y - press_y).abs() > 3.0
        {
            self.dragged = true;
        }
        // Only a press that began a selection extends it; one that went
        // on to drag the selection out does not.
        if self.press.is_none() {
            return;
        }
        if let (Some(selection), Some(focus)) =
            (self.selection.as_mut(), self.layout.hit_nearest(x, y))
        {
            selection.focus = focus;
            if selection.granularity != Granularity::Character && self.dragged {
                selection.granularity = Granularity::Character;
            }
        }
    }

    fn release(&mut self, x: f32, y: f32) -> Task<PdfMessage> {
        if !self.read_only
            && let Some(task) = self.editing_release(x, y)
        {
            return task;
        }
        let was_click = self.press.is_some() && !self.dragged;
        let pressed_link = self.pressed_link.take();
        self.press = None;
        if let Some(selection) = self.selection
            && selection.granularity == Granularity::Character
            && was_click
        {
            self.selection = None;
        }
        if self.selection.is_some() {
            self.selection_by_mouse = true;
            self.selection_release_doc = Some((x, y));
        } else {
            self.selection_by_mouse = false;
            self.selection_release_doc = None;
        }
        if was_click
            && let Some(target) = pressed_link
            && self.link_at(x, y).as_ref() == Some(&target)
        {
            return self.follow_link(target);
        }
        Task::none()
    }

    fn pin_destination(&mut self, page: usize) {
        self.clear_page_selection();
        self.pinned_page = Some(page);
        self.page_cause = PageChangeCause::Navigated(page);
        self.current = page;
    }

    fn follow_page_link(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        let task = self.jump(page, point);
        if page < self.page_count() {
            self.pin_destination(page);
        }
        task
    }

    fn follow_link(&mut self, target: LinkTarget) -> Task<PdfMessage> {
        match target {
            LinkTarget::Page { index, point } => self.follow_page_link(index, point),
            LinkTarget::Uri(uri) => {
                self.requests.push(Request::OpenUri(uri));
                Task::none()
            }
        }
    }

    pub fn link_at(&self, x: f32, y: f32) -> Option<LinkTarget> {
        let (page, point) = self.layout.hit(x, y)?;
        self.links
            .get(&page)?
            .iter()
            .find(|link| link.bounds.contains(point))
            .map(|link| link.target.clone())
    }

    pub fn is_over_text(&self, x: f32, y: f32) -> bool {
        self.layout.hit(x, y).is_some_and(|(page, point)| {
            self.texts
                .get(&page)
                .is_some_and(|text| text.is_over_text(point))
        })
    }

    pub fn is_dragging_selection(&self) -> bool {
        self.press.is_some()
    }

    pub fn selection_made_by_mouse(&self) -> bool {
        self.selection.is_some() && self.selection_by_mouse
    }

    /// Viewport-local geometry of the current mouse-made selection for
    /// placing Opus's floating selection pill (margin rail or horizontal fallback).
    pub fn selection_pill_geometry(&self) -> Option<SelectionPillGeometry> {
        let selection = self.selection?;
        if !self.selection_by_mouse || self.press.is_some() {
            return None;
        }
        let first_page = selection.anchor.0.min(selection.focus.0);
        let last_page = selection.anchor.0.max(selection.focus.0);
        let view = self.view;
        let viewport = iced::Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(view.width.max(1.0), view.height.max(1.0)),
        );

        let mut first_line: Option<(usize, iced::Rectangle, Point)> = None;
        let mut last_line: Option<iced::Rectangle> = None;
        let mut has_non_space = false;

        for page in first_page..=last_page {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            if !has_non_space && !layout_text.text(&range).trim().is_empty() {
                has_non_space = true;
            }
            for rect in layout_text.highlight(&range) {
                let (Some((x0, y0)), Some((x1, y1))) = (
                    self.layout.to_document(page, Point::new(rect.x0, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y1)),
                ) else {
                    continue;
                };
                let vx0 = x0 - view.x;
                let vy0 = y0 - view.y;
                let vx1 = x1 - view.x;
                let vy1 = y1 - view.y;
                let line_rect = iced::Rectangle::new(
                    iced::Point::new(vx0.min(vx1), vy0.min(vy1)),
                    iced::Size::new((vx1 - vx0).abs().max(1.0), (vy1 - vy0).abs().max(1.0)),
                );
                // Only consider lines at least partially visible in the viewport.
                if line_rect.y + line_rect.height < 0.0 || line_rect.y > viewport.height {
                    continue;
                }
                if first_line.is_none() {
                    first_line = Some((page, line_rect, Point::new(rect.x1, rect.y0)));
                }
                last_line = Some(line_rect);
            }
        }

        if !has_non_space {
            return None;
        }
        let (page, first_rect, note_anchor) = first_line?;
        let last_rect = last_line.unwrap_or(first_rect);
        let page_area = self.layout.page_area(page)?;
        let page_right = (page_area.x + page_area.width) - view.x;

        // Right-most text character on this page defines the text column edge C.
        let column_right = self
            .texts
            .get(&page)
            .and_then(|t| {
                t.lines
                    .iter()
                    .map(|line| line.bounds.x1)
                    .reduce(f32::max)
                    .and_then(|max_x| self.layout.to_document(page, Point::new(max_x, 0.0)))
                    .map(|(doc_x, _)| doc_x - view.x)
            })
            .unwrap_or(first_rect.x + first_rect.width);

        let pointer = self
            .selection_release_doc
            .map(|(dx, dy)| iced::Point::new(dx - view.x, dy - view.y));
        let context_doc = (
            first_rect.x + view.x + first_rect.width * 0.5,
            first_rect.y + view.y + first_rect.height * 0.5,
        );

        Some(SelectionPillGeometry {
            first_line: first_rect,
            last_line: last_rect,
            viewport,
            column_right,
            margin_edge: page_right,
            page,
            note_anchor,
            pointer,
            context_doc,
        })
    }

    /// The word under a document-space point, for Look Up: its text, the
    /// start of its baseline (or midpoint for vertical 90°/270° lines) in
    /// document space, and its font height there.
    pub fn word_at(&self, x: f32, y: f32) -> Option<(String, (f32, f32), f32)> {
        let (page, point) = self.layout.hit(x, y)?;
        let (word, bounds, line_vertical) = self.texts.get(&page)?.word_rect_at(point)?;
        let c0 = self
            .layout
            .to_document(page, Point::new(bounds.x0, bounds.y0))?;
        let c1 = self
            .layout
            .to_document(page, Point::new(bounds.x1, bounds.y0))?;
        let c2 = self
            .layout
            .to_document(page, Point::new(bounds.x1, bounds.y1))?;
        let c3 = self
            .layout
            .to_document(page, Point::new(bounds.x0, bounds.y1))?;
        let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
        let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
        let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
        let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let layout_vertical = (c1.1 - c0.1).abs() > (c1.0 - c0.0).abs();
        let vertical = line_vertical ^ layout_vertical;
        if vertical {
            Some((word, (min_x, min_y + span_y * 0.5), span_x.max(8.0)))
        } else {
            Some((word, (min_x, max_y - span_y * 0.2), span_y))
        }
    }

    /// Whether the current text selection already covers the document-space point `(x, y)`.
    pub fn selection_contains(&self, x: f32, y: f32) -> bool {
        let Some((page, point)) = self.layout.hit(x, y) else {
            return false;
        };
        let Some(range) = self.page_selection(page) else {
            return false;
        };
        let Some(layout_text) = self.texts.get(&page) else {
            return false;
        };
        layout_text.highlight(range).into_iter().any(|rect| {
            point.x >= rect.x0 - 2.0
                && point.x <= rect.x1 + 2.0
                && point.y >= rect.y0 - 2.0
                && point.y <= rect.y1 + 2.0
        })
    }

    /// Selects and highlights the single word under document-space point `(x, y)`
    /// (used when right-clicking a word so its word-specific menu appears).
    pub fn select_word_at(&mut self, x: f32, y: f32) -> Option<String> {
        let (page, point) = self.layout.hit(x, y)?;
        let (word, _) = self.texts.get(&page)?.word_at(point)?;
        if word.trim().is_empty() {
            return None;
        }
        self.selection = Some(TextSelection {
            anchor: (page, point),
            focus: (page, point),
            granularity: Granularity::Word,
        });
        self.selection_by_mouse = false;
        self.selection_release_doc = None;
        Some(word)
    }

    /// Anchor for macOS Look Up on the current selection: its text, the start of
    /// the first visible selected line's baseline in document space, and its
    /// height there.
    pub fn selection_lookup_anchor(&self) -> Option<(String, (f32, f32), f32)> {
        let selection = self.selection?;
        let text = self.selected_text()?;
        if text.trim().is_empty() {
            return None;
        }
        let first_page = selection.anchor.0.min(selection.focus.0);
        let last_page = selection.anchor.0.max(selection.focus.0);
        let mut fallback: Option<((f32, f32), f32)> = None;
        for page in first_page..=last_page {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            for rect in layout_text.highlight(range) {
                let corners = [
                    self.layout.to_document(page, Point::new(rect.x0, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y1)),
                    self.layout.to_document(page, Point::new(rect.x0, rect.y1)),
                ];
                let (Some(c0), Some(c1), Some(c2), Some(c3)) =
                    (corners[0], corners[1], corners[2], corners[3])
                else {
                    continue;
                };
                let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
                let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
                let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
                let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
                let span_x = (max_x - min_x).max(1.0);
                let span_y = (max_y - min_y).max(1.0);
                let (origin, h) = if span_y > span_x * 1.5 {
                    // Quarter-rotated vertical line: anchor at the word's midpoint
                    // with its actual cross-axis font height rather than word length.
                    ((min_x, min_y + span_y * 0.5), span_x.max(8.0))
                } else {
                    let h = span_y.max(8.0);
                    ((min_x, max_y - h * 0.2), h)
                };
                let visible = max_y >= self.view.y && min_y <= self.view.y + self.view.height;
                if visible {
                    return Some((text, origin, h));
                }
                fallback.get_or_insert((origin, h));
            }
        }
        fallback.map(|(origin, h)| (text, origin, h))
    }

    /// The selected range on `page`, if the selection covers it.
    pub fn page_selection(&self, page: usize) -> Option<Selection> {
        self.page_selection_in(self.selection?, page)
    }

    /// The part of `selection` on `page`, from its text.
    fn page_selection_in(&self, selection: TextSelection, page: usize) -> Option<Selection> {
        Self::selection_on_layout(
            selection, page, self.texts.get(&page)?, &mut self.selection_cache.borrow_mut(),
        )
    }

    pub(super) fn selection_on_layout(
        selection: TextSelection,
        page: usize,
        text: &Arc<TextLayout>,
        cache: &mut prev_pdf::text::SelectionCache,
    ) -> Option<Selection> {
        if selection.anchor.0 == selection.focus.0 {
            if page != selection.anchor.0 {
                return None;
            }
            let same_point = selection.anchor.1 == selection.focus.1;
            let range = match selection.granularity {
                Granularity::Word if same_point => text.select_word(selection.anchor.1)?,
                Granularity::Line if same_point => text.select_line(selection.anchor.1)?,
                _ => cache.select(
                    text,
                    selection.anchor.1,
                    selection.focus.1,
                )?,
            };
            return (!range.is_empty()).then_some(range);
        }
        let (start, end) = if selection.anchor.0 < selection.focus.0 {
            (selection.anchor, selection.focus)
        } else {
            (selection.focus, selection.anchor)
        };
        if page < start.0 || page > end.0 {
            return None;
        }
        let all = text.select_all()?;
        let range = if page == start.0 {
            Selection::range(text.caret_at(start.1)?, all.end)
        } else if page == end.0 {
            Selection::range(all.start, text.caret_at(end.1)?)
        } else {
            all
        };
        (!range.is_empty()).then_some(range)
    }

    pub fn select_all(&mut self) {
        let last = self.page_count().saturating_sub(1);
        let end = self
            .info
            .page_sizes
            .get(last)
            .map_or(Point::default(), |size| Point::new(size.width, size.height));
        self.selection = Some(TextSelection {
            anchor: (0, Point::default()),
            focus: (last, end),
            granularity: Granularity::Character,
        });
        self.selection_by_mouse = false;
        self.selection_release_doc = None;
    }

    /// Copies the selection, loading text for pages not yet seen.
    pub fn copy_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection else {
            return Task::none();
        };
        self.copy_text(selection)
    }

    /// Copies the text of `selection`, as selected when Copy was asked
    /// for, once every page of it has its text, asking again for any read
    /// no longer on its way.
    fn copy_text(&mut self, selection: TextSelection) -> Task<PdfMessage> {
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let missing: Vec<usize> = (first..=last)
            .filter(|page| !self.texts.contains_key(page))
            .collect();
        if !missing.is_empty() {
            self.pending_copy = Some(selection);
            let mut tasks = Vec::new();
            for page in missing {
                match self.displays.get(&page).cloned() {
                    Some(display) => tasks.push(self.request_text(page, &display)),
                    // Its text is requested when it arrives, see `DisplayReady`.
                    None => tasks.push(self.ensure_display(page)),
                }
            }
            return Task::batch(tasks);
        }
        self.pending_copy = None;
        match self.selected_text_in(selection) {
            Some(text) => iced::clipboard::write(text),
            None => Task::none(),
        }
    }

    /// Gives up a Copy waiting for `page`, which could not be read, and
    /// says so: nothing is copied rather than the selection without it.
    fn copy_failed(&mut self, page: usize) {
        let Some(selection) = self.pending_copy else {
            return;
        };
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        if (first..=last).contains(&page) {
            self.pending_copy = None;
            self.requests.push(Request::Notice(crate::fl!(
                "pdf-copy-text-failed",
                page = self.page_label(page)
            )));
        }
    }

    /// The selected text, from the pages whose text is loaded.
    pub fn selected_text(&self) -> Option<String> {
        self.selected_text_in(self.selection?)
    }

    fn selected_text_in(&self, selection: TextSelection) -> Option<String> {
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let text: Vec<String> = (first..=last)
            .filter_map(|page| {
                Some(
                    self.texts
                        .get(&page)?
                        .text(self.page_selection_in(selection, page)?),
                )
            })
            .collect();
        (!text.is_empty()).then(|| text.join("\n"))
    }

    // Search.

    fn start_search(&mut self, query: String, select_first: bool) -> Task<PdfMessage> {
        self.restart_search(query, select_first, None)
    }

    /// Runs Find again, after a page edit, keeping `resume` as the current
    /// match once its page's matches arrive.
    pub(super) fn restart_search(
        &mut self,
        query: String,
        select_first: bool,
        resume: Option<Resume>,
    ) -> Task<PdfMessage> {
        if let Some(ticket) = self.search.ticket.take() {
            ticket.cancel();
        }
        let generation = self.search.generation + 1;
        let origin_page = self.current.min(self.page_count().saturating_sub(1));
        self.search = SearchState {
            query: query.clone(),
            preview: self.search.preview.filter(|_| select_first && !query.trim().is_empty()),
            sections: sections::Sections::new(&self.info.outline),
            select_first,
            origin_page,
            generation,
            focused_at: self.search.focused_at,
            focused_place: self.search.focused_place,
            resume,
            ..SearchState::default()
        };
        if query.trim().is_empty() {
            return Task::none();
        }
        // Match already-recognized OCR pages immediately so scanned pages
        // currently on screen respond with zero latency.
        let mut ocr_pages: Vec<usize> = self.ocr_pages.iter().copied().collect();
        ocr_pages.sort_unstable();
        for page in ocr_pages {
            if let Some(layout) = self.texts.get(&page) {
                let hits = layout.search(&query);
                if !hits.is_empty() {
                    self.append_recognized_matches(page, hits);
                }
            }
        }
        let mut patched: Vec<(usize, Vec<Hit>)> = self
            .ocr_patches
            .iter()
            .map(|(page, patch)| (*page, patch.search(&query)))
            .collect();
        patched.sort_unstable_by_key(|(page, _)| *page);
        for (page, hits) in patched {
            self.append_patch_matches(page, hits);
        }
        let ticket = Ticket::new();
        self.search.ticket = Some(ticket.clone());
        let events = self.handle.search_in_view(Some(self.alive.clone()), origin_page, query, ticket);
        Task::run(events, move |event| {
            PdfMessage::SearchEvent(generation, event)
        })
    }

    // Provenance belongs to the hit. A page with cached OCR can still
    // yield a native word the recognition missed.
    fn append_recognized_matches(&mut self, page: usize, mut hits: Vec<Hit>) {
        for hit in &mut hits {
            hit.from_ocr = true;
        }
        self.append_search_matches(page, hits);
    }

    fn append_search_matches(&mut self, page: usize, hits: Vec<Hit>) {
        if hits.is_empty() {
            return;
        }
        self.search.matched_pages.insert(page);
        self.search.insert_hits(page, hits);
        self.search.refresh_sections(page);
        self.select_first_when_settled();
        if self.search.patched.contains(&page) {
            self.order_page_matches(page);
        }
        self.resume_match(page, false);
    }

    /// Adds matches read from the picture of `page` where its own letters
    /// are unreadable, beside the page's other matches, in reading order.
    fn append_patch_matches(&mut self, page: usize, hits: Vec<Hit>) {
        let existing = self.search.matches.range(self.search.page_range(page));
        let fresh: Vec<Hit> = hits
            .into_iter()
            .map(|hit| Hit { from_ocr: true, ..hit })
            .filter(|hit| !existing.clone().any(|(_, found)| found.same_place(hit)))
            .collect();
        if fresh.is_empty() {
            return;
        }
        self.search.patched.insert(page);
        self.search.insert_hits(page, fresh);
        self.order_page_matches(page);
        self.resume_match(page, false);
        self.select_first_when_settled();
    }

    /// First known word from the origin forward, otherwise the first
    /// word on the nearest earlier page. Called with at least one match.
    fn first_known_match(&self) -> usize {
        let origin = self.search.origin_page;
        let forward = self.search.matches.partition_point(|(page, _)| *page < origin);
        if forward < self.search.matches.len() {
            forward
        } else {
            let nearest = self.search.matches[forward - 1].0;
            self.search.matches.partition_point(|(p, _)| *p < nearest)
        }
    }

    /// Cached matches may arrive ahead of the native search. Wait only
    /// for native coverage in search order (origin forward, then backward).
    /// Later OCR inserts words around the selection without moving it.
    fn select_first_when_settled(&mut self) {
        if !self.search.select_first
            || self.search.current.is_some()
            || self.search.matches.is_empty()
        {
            return;
        }
        let index = self.first_known_match();
        let (page, ref hit) = self.search.matches[index];
        let preceding = if page >= self.search.origin_page {
            page - self.search.origin_page
        } else {
            self.page_count() - 1 - page
        };
        // A native Matches event already covers its own page. Cached OCR
        // may precede that event, so wait for native progress on its page too.
        let required = preceding + usize::from(hit.from_ocr);
        if self.search.finished || self.search.searched >= required {
            let before = self.view;
            let previous = self.layout.page_area(page);
            self.select_match(index);
            if self.view != before || previous != self.layout.page_area(page) {
                self.search.preview = self.here();
            }
        }
    }

    /// Puts `page`'s matches top to bottom, then left to right, keeping
    /// the current match current.
    fn order_page_matches(&mut self, page: usize) {
        let std::ops::Range { start, end } = self.search.page_range(page);
        let current = self
            .search
            .current
            .filter(|index| (start..end).contains(index))
            .map(|index| self.search.matches[index].1.bounds());
        // As the page reads when level: a turned page keeps its order, and
        // so its numbering, however it is turned.
        let turns = self
            .ocr_patches
            .get(&page)
            .or_else(|| self.native_texts.get(&page))
            .or_else(|| self.texts.get(&page))
            .map_or(0, |text| text.quarter_turns_to_level());
        let row = |hit: &Hit| {
            let bounds = hit.bounds();
            let (x, y) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
            let (across, down) = match turns.rem_euclid(4) {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            ((down / 6.0).floor() as i64, (across * 8.0) as i64)
        };
        self.search.matches.make_contiguous()[start..end].sort_by_key(|(_, hit)| row(hit));
        self.search.refresh_sections(page);
        if let Some(bounds) = current {
            self.search.current = (start..end)
                .find(|&index| self.search.matches[index].1.bounds() == bounds)
                .or(self.search.current);
        }
    }

    /// Picks the match that was current before a page edit again, once
    /// its page's matches (`found`) are in, without moving the view or
    /// drawing its focus again.
    fn resume_match(&mut self, page: usize, settle: bool) {
        let Some(resume) = self.search.resume else {
            return;
        };
        if resume.page != page || self.search.current.is_some() {
            return;
        }
        let std::ops::Range { start, end } = self.search.page_range(page);
        if start == end {
            return;
        }
        let pick = match resume.bounds {
            Some(was) => {
                let distance = |index: usize| {
                    let now = self.search.matches[index].1.bounds();
                    let dx = (now.x0 + now.x1 - was.x0 - was.x1) / 2.0;
                    let dy = (now.y0 + now.y1 - was.y0 - was.y1) / 2.0;
                    (dx * dx + dy * dy).sqrt()
                };
                let nearest = (start..end).min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
                // The word itself is where it was turned to; until it comes
                // in (words read from the picture can come later), wait.
                let close = (was.width().min(was.height()) / 2.0).max(4.0);
                nearest.filter(|&index| settle || distance(index) <= close)
            }
            None => Some(start + resume.rank.min(end - start - 1)),
        };
        let Some(pick) = pick else {
            return;
        };
        self.search.resume = None;
        // The same word: its focus is not drawn again, but if the turn
        // carried it out of sight, the view goes to it.
        let now = self.search.matches[pick].1.bounds();
        self.search.focused_place = Some((page, now.x0, now.y0));
        self.select_match(pick);
    }

    /// Once every match is in: take the nearest match to the one that was
    /// current before a page edit, or show the honest count if its page
    /// has none left.
    fn settle_resume(&mut self) {
        if let Some(resume) = self.search.resume {
            self.resume_match(resume.page, true);
        }
        self.search.resume = None;
    }

    fn search_event(&mut self, generation: u64, event: SearchEvent) -> Task<PdfMessage> {
        if generation != self.search.generation {
            return Task::none();
        }
        match event {
            SearchEvent::Matches { page, hits } => {
                if !self.search.matched_pages.contains(&page) {
                    self.append_search_matches(page, hits);
                }
                Task::none()
            }
            SearchEvent::NeedsReading { page } => {
                self.search.to_read.push(page);
                Task::none()
            }
            SearchEvent::Progress { searched, .. } => {
                self.search.searched = searched;
                self.select_first_when_settled();
                Task::none()
            }
            SearchEvent::Finished => {
                self.search.finished = true;
                let reading = self.start_search_ocr(generation);
                self.select_first_when_settled();
                // Unless pictures are still being read, every match is in.
                if self.search.ocr_scanning.is_none() {
                    self.settle_resume();
                }
                reading
            }
        }
    }

    fn start_search_ocr(&mut self, generation: u64) -> Task<PdfMessage> {
        if !self.live_text_enabled || self.search.query.trim().is_empty() {
            return Task::none();
        }
        let Some(ticket) = self.search.ticket.clone() else {
            return Task::none();
        };
        // NeedsReading arrives in the worker's search order. Keep that
        // order and consider only the pages it actually flagged.
        let candidates: Vec<usize> = self.search.to_read.iter().copied()
            .filter(|page| {
                !self.ocr_pages.contains(page)
                    && !self.ocr_forced_native.contains(page)
                    && !self.ocr_patches.contains_key(page)
            })
            .collect();
        if candidates.is_empty() {
            return Task::none();
        }
        let total = candidates.len();
        // From now until the last page is read the count may still grow,
        // so the counter says so ("1 of 3+") from the start.
        self.search.ocr_scanning = Some((0, total));
        let query = self.search.query.clone();
        let handle = self.handle.clone();
        let alive = self.alive.clone();
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        let worker = std::thread::Builder::new()
            .name("prev-pdf-search-ocr".into())
            .spawn(move || {
                let cancelled = || ticket.is_cancelled() || alive.is_cancelled();
                for (i, page) in candidates.into_iter().enumerate() {
                    if cancelled() {
                        break;
                    }
                    // Every candidate reports one outcome, even if the page
                    // is already readable or a display or Vision request fails.
                    let read = || {
                        let display = prev_pdf::worker::flatten(
                            iced::futures::executor::block_on(handle.display(page)),
                        )
                        .ok()?;
                        if cancelled() {
                            return None;
                        }
                        let native = display.text().ok()?;
                        let scan = crate::pdf::ocr::looks_scanned(&native);
                        if !scan && !crate::pdf::ocr::has_unreadable(&native) {
                            return None;
                        }
                        let recognised = crate::pdf::ocr::recognize_page(&*display).ok()?;
                        if cancelled() {
                            return None;
                        }
                        let scanned = i + 1;
                        if scan {
                            Some(PdfMessage::SearchOcrPage {
                                generation,
                                page,
                                read_from: SharedDisplay(display),
                                matches: recognised.search(&query),
                                text: Arc::new(recognised),
                                scanned,
                                total,
                            })
                        } else {
                            // Keep only words where the file's letters are unreadable.
                            let patch = crate::pdf::ocr::unreadable_patch(&native, &recognised);
                            Some(PdfMessage::SearchOcrPatch {
                                generation,
                                page,
                                read_from: SharedDisplay(display),
                                matches: patch.search(&query),
                                patch: Arc::new(patch),
                                scanned,
                                total,
                            })
                        }
                    };
                    let msg = read().unwrap_or(PdfMessage::SearchOcrSkipped { generation, page });
                    if cancelled() || sender.unbounded_send(msg).is_err() {
                        break;
                    }
                }
                let _ = sender.unbounded_send(PdfMessage::SearchOcrFinished(generation));
            });
        if worker.is_err() {
            self.search.ocr_scanning = None;
            return Task::none();
        }
        // A reading that lands after the pages were turned, moved or
        // removed is of a page as it no longer is (or no longer numbered
        // so): it is dropped, and the page is read again.
        let epoch = self.epoch;
        let lifetime = self.alive.clone();
        Task::run(receiver, move |msg| {
            PdfMessage::Fresh(
                Revision {
                    alive: lifetime.clone(),
                    pages: epoch,
                    pictures: None,
                },
                Box::new(msg),
            )
        })
    }

    #[expect(clippy::too_many_arguments, reason = "Keep the OCR search request tied to its page, generation and cancellation ticket")]
    fn search_ocr_page(
        &mut self,
        generation: u64,
        page: usize,
        _read_from: &SharedDisplay,
        text: Arc<TextLayout>,
        matches: Vec<Hit>,
        scanned: usize,
        total: usize,
    ) {
        if generation != self.search.generation {
            return;
        }
        self.search.ocr_scanning = Some((scanned, total));
        self.ocr_attempted.insert(page);
        self.search.ocr_done.insert(page);
        // Read for this search, after the last change to the pages (see
        // `Fresh`): it is of the page as it is, whichever parse of the page
        // the window holds.
        if self.ocr_forced_native.contains(&page) {
            return;
        }
        if !text.is_empty() {
            if !self.native_texts.contains_key(&page)
                && let Some(existing) = self.texts.get(&page).cloned()
            {
                self.native_texts.insert(page, existing);
            }
            self.texts.insert(page, text);
            self.ocr_pages.insert(page);
        }
        if !matches.is_empty() && !self.search.matched_pages.contains(&page) {
            self.append_recognized_matches(page, matches);
        } else {
            self.select_first_when_settled();
        }
    }

    fn step_match(&mut self, step: i64) -> Task<PdfMessage> {
        let count = self.search.matches.len() as i64;
        if count == 0 {
            return Task::none();
        }
        self.search.pending_steps += step;
        // After a page edit, step relative to the word being restored.
        if self.search.current.is_none() && self.search.resume.is_some() {
            return Task::none();
        }
        let mut moved = false;
        while self.search.pending_steps != 0 {
            let direction = self.search.pending_steps.signum();
            let next = if let Some(current) = self.search.current {
                let target = current as i64 + direction;
                // Step to any known neighbor immediately. Only wrapping
                // needs both ends of the native search to have arrived.
                if !(0..count).contains(&target)
                    && self.search.ticket.is_some()
                    && !self.search.finished
                    && self.search.searched < self.page_count()
                {
                    break;
                }
                target.rem_euclid(count) as usize
            } else if direction < 0 {
                self.search.matches.len() - 1
            } else if self.search.select_first {
                self.first_known_match()
            } else {
                0
            };
            self.search.preview = None;
            self.search.pending_steps -= direction;
            self.select_match(next);
            moved = true;
        }
        if moved { self.schedule() } else { Task::none() }
    }

    fn select_match(&mut self, index: usize) {
        self.search.current = Some(index);
        let (page, ref hit) = self.search.matches[index];
        let bounds = hit.bounds();
        let place = (page, bounds.x0, bounds.y0);
        let moved = self.search.focused_place.is_none_or(|(at, x, y)| {
            at != page || (x - place.1).abs() > 0.5 || (y - place.2).abs() > 0.5
        });
        if moved {
            self.search.focused_at = Some(std::time::Instant::now());
            self.search.focused_place = Some(place);
        }
        let here = self.here();
        let continuing = self.search.preview.take().is_some_and(|p| Some(p) == here);
        let corner = |layout: &layout::Layout, x, y| layout.to_document(page, Point::new(x, y));
        if corner(&self.layout, bounds.x0, bounds.y0)
            .zip(corner(&self.layout, bounds.x1, bounds.y1))
            .is_some_and(|((x0, y0), (x1, y1))| {
                self.view.contains(x0, y0) && self.view.contains(x1, y1)
            })
        {
            // Pinning a visible word on the other facing page does not
            // move the view and must not branch away from Forward.
            self.pin_destination(page);
            if continuing {
                self.search.preview = self.here();
            }
            return;
        }

        let before = self.view;
        let previous_arrangement = self.layout.page_area(page);
        if self.mode != ViewMode::Continuous && self.current != page {
            self.current = page;
            self.relayout(page);
        }
        let Some((x, y)) = corner(&self.layout, bounds.x0, bounds.y0) else {
            return;
        };
        self.pin_destination(page);
        // A vertical jump shouldn't pan a visible word sideways. For a
        // genuinely enlarged page move only as far as the match needs.
        let right = corner(&self.layout, bounds.x1, bounds.y1).map_or(x, |p| p.0);
        let inset = layout::MARGIN.min(((self.view.width - (right - x)) / 2.).max(0.));
        let left = self
            .view
            .x
            .clamp((right + inset - self.view.width).min(x - inset), x - inset);
        self.scroll_to(left, y - self.view.height / 3.0);
        if !continuing && (before != self.view || previous_arrangement != self.layout.page_area(page))
            && let Some(here) = here
        {
            self.record_jump(here);
        }
    }

    /// Whether the current match is still drawing its focus in.
    pub fn match_focusing(&self, now: std::time::Instant) -> bool {
        self.search.current.is_some()
            && self.search.focused_at.is_some_and(|since| {
                now.saturating_duration_since(since) < crate::ui::reading::find_marks::FOCUS_TIME
            })
            && !crate::ui::motion::reduced()
    }

    /// The boxes of the search matches on `page` (one per line a match
    /// spans), with whether each belongs to the current match.
    pub fn page_matches(&self, page: usize) -> impl Iterator<Item = (Rect, bool)> + '_ {
        let range = self.search.page_range(page);
        let start = range.start;
        self.search.matches.range(range)
            .enumerate()
            .flat_map(move |(offset, (_, hit))| {
                let current = self.search.current == Some(start + offset);
                hit.quads.iter().map(move |quad| (quad.bounds(), current))
            })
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
mod tests {
    use super::*;
    use iced::futures::executor::block_on;
    use prev_pdf::mupdf_engine::MupdfEngine;
    use prev_pdf::worker::{Opened, flatten};

    pub(super) fn navigation_pdf() -> (tempfile::TempDir, PdfViewer) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("navigation.pdf");
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut pdf = prev_pdf::PictureDocument::new();
        for _ in 0..3 {
            pdf.add(
                &pixel,
                Size::new(600.0, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
        }
        std::fs::write(&path, pdf.finish().unwrap()).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
            panic!("expected an unlocked PDF")
        };
        (dir, PdfViewer::new(handle, info, RenderPool::new(1)))
    }

    /// After a long pinch the cache holds a few tiles at each of many
    /// zooms. Only the zooms covering most of the page may stand in, so a
    /// frame never draws them all, and the zoom the reader rested at, which
    /// covers the whole page, is always among them.
    #[test]
    fn derived_page_caches_bound_a_long_read_and_keep_sidebar_pictures() {
        let (_dir, mut viewer) = navigation_pdf();
        let display =
            prev_pdf::worker::flatten(iced::futures::executor::block_on(viewer.handle.display(0)))
                .unwrap();
        viewer.thumbnail_pages.insert(12);
        for page in 0..300 {
            viewer.displays.insert(page, display.clone());
            viewer
                .previews
                .insert(page, Handle::from_rgba(1, 1, vec![0; 4]));
            viewer.touch_display(page);
            viewer.trim_page_caches();
        }
        assert_eq!(viewer.displays.len(), 48);
        assert_eq!(viewer.previews.len(), 48);
        assert!(viewer.previews.contains_key(&12) && viewer.displays.contains_key(&299));
        assert!(!viewer.displays_requested.contains(&100));
    }

    #[test]
    fn old_display_cannot_fill_a_new_viewer_at_the_same_epoch() {
        let (_old_dir, old) = navigation_pdf();
        let (_new_dir, mut current) = navigation_pdf();
        let display =
            prev_pdf::worker::flatten(iced::futures::executor::block_on(old.handle.display(0)))
                .unwrap();
        let reply = PdfMessage::Fresh(
            Revision {
                alive: old.alive.clone(),
                pages: old.epoch,
                pictures: None,
            },
            Box::new(PdfMessage::DisplayReady(0, Some(SharedDisplay(display)))),
        );
        assert_eq!(old.epoch, current.epoch);
        current.displays.clear();
        let _ = current.update(reply);
        assert!(!current.displays.contains_key(&0));
    }

    #[test]
    fn only_the_fullest_few_zooms_stand_in_while_a_page_renders() {
        let (_dir, mut viewer) = navigation_pdf();
        let now = scale_key(viewer.render_scale());
        let put = |viewer: &mut PdfViewer, scale: u32, x: i32, y: i32| {
            let key = TileKey {
                page: 0,
                generation: viewer.generation(0),
                scale,
                x,
                y,
            };
            let handle = Handle::from_rgba(512, 512, vec![0; 512 * 512 * 4]);
            viewer.tiles.insert(key, (handle, 512 * 512 * 4, 0));
        };
        // The zoom rested at before the pinch: the whole page, twelve tiles.
        let rested = now * 2;
        for x in 0..3 {
            for y in 0..4 {
                put(&mut viewer, rested, x * 512, y * 512);
            }
        }
        // Forty zooms passed through, two tiles finished at each.
        let passed: Vec<u32> = (1..=40).map(|step| now + step * 7).collect();
        for &scale in &passed {
            put(&mut viewer, scale, 0, 0);
            put(&mut viewer, scale, 512, 0);
        }
        // Other pages' tiles and the current zoom's own never stand in.
        put(&mut viewer, now, 0, 0);
        let other = TileKey {
            page: 1,
            generation: viewer.generation(1),
            scale: rested,
            x: 0,
            y: 0,
        };
        let handle = Handle::from_rgba(1, 1, vec![0; 4]);
        viewer.tiles.insert(other, (handle, 4, 0));

        let shown = viewer.stand_in_tiles(0);
        let zooms: HashSet<u32> = shown
            .iter()
            .map(|(_, scale, _)| scale_key(*scale))
            .collect();
        assert_eq!(zooms.len(), STAND_IN_ZOOMS, "{zooms:?}");
        assert!(!zooms.contains(&now));
        assert_eq!(
            shown
                .iter()
                .filter(|(_, scale, _)| scale_key(*scale) == rested)
                .count(),
            12,
            "the zoom covering the whole page must stand in"
        );
        // Tiles at a lower zoom cover more of the page each, so of the
        // passed zooms the two lowest are kept; all forty were drawn before.
        assert!(
            zooms.contains(&passed[0]) && zooms.contains(&passed[1]),
            "{zooms:?}"
        );
        assert_eq!(shown.len(), 12 + 2 + 2);
        // The nearest zoom still comes last, to lie on top.
        assert_eq!(scale_key(shown.last().unwrap().1), passed[0]);

        // With no more zooms than the limit, nothing is left out.
        let (_dir, mut few) = navigation_pdf();
        for scale in [rested, passed[0], passed[1]] {
            put(&mut few, scale, 0, 0);
        }
        assert_eq!(few.stand_in_tiles(0).len(), 3);
    }

    #[test]
    fn drawing_culls_only_offscreen_stand_ins_and_keeps_the_full_public_list() {
        let (_dir, mut viewer) = navigation_pdf();
        let scale = scale_key(viewer.render_scale()) * 2;
        for x in [0, 512, 1024] {
            let key = TileKey { page: 0, generation: 0, scale, x, y: 0 };
            viewer.tiles.insert(key, (Handle::from_rgba(512, 512, vec![0; 512 * 512 * 4]), 0, 0));
        }
        let paper = iced::Rectangle { x: -256., y: 0., width: 768., height: 256. };
        let clip = iced::Rectangle { x: 0., y: 0., width: 256., height: 256. };
        let factor = scale as f32 / 2000.;
        let all = viewer.stand_in_tiles(0);
        assert_eq!(all.len(), 3);
        let visible: Vec<_> = viewer.visible_stand_ins(0, paper, factor, Some(clip)).collect();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].1.id(), all[1].2.id());
        assert_eq!(viewer.visible_stand_ins(0, paper, factor, None).count(), 3);
    }

    /// A pinch starts no renders for the zooms it passes through; once it
    /// has been still, only its own zoom's tiles and those of the zoom
    /// rested at before are kept, and its own are drawn.
    #[test]
    fn a_pinch_draws_only_where_it_comes_to_rest() {
        let (_dir, mut viewer) = navigation_pdf();
        let _ = viewer.update(PdfMessage::DisplayReady(
            0,
            Some(SharedDisplay(
                flatten(block_on(viewer.handle.display(0))).unwrap(),
            )),
        ));
        let rested = scale_key(viewer.render_scale());
        let handle = || Handle::from_rgba(1, 1, vec![0; 4]);
        let put = |viewer: &mut PdfViewer, scale: u32| {
            let key = TileKey {
                page: 0,
                generation: 0,
                scale,
                x: 0,
                y: 0,
            };
            viewer.tile_bytes += 4;
            viewer.tiles.insert(key, (handle(), 4, 0));
        };
        put(&mut viewer, rested);
        let anchor = (10.0, 10.0);
        for _ in 0..5 {
            let _ = viewer.update(PdfMessage::Zoom(Zoom::By {
                factor: 1.05,
                anchor,
            }));
            // A tile finished for a zoom passed through, as one under way
            // when the pinch moved on would.
            let passing = scale_key(viewer.render_scale());
            put(&mut viewer, passing);
            assert!(viewer.tiles_in_flight.is_empty(), "no render while moving");
        }
        assert_eq!(viewer.tiles.len(), 6);
        // Not yet still: nothing changes.
        let _ = viewer.update(PdfMessage::ZoomStill);
        assert!(viewer.tiles_in_flight.is_empty());
        std::thread::sleep(ZOOM_STILL);
        let _ = viewer.update(PdfMessage::ZoomStill);
        let now = scale_key(viewer.render_scale());
        let kept: HashSet<u32> = viewer.tiles.keys().map(|key| key.scale).collect();
        assert_eq!(kept, HashSet::from([rested, now]));
        assert_eq!(viewer.tile_bytes, 8);
        assert!(
            !viewer.tiles_in_flight.is_empty(),
            "the resting zoom is drawn"
        );
        assert!(viewer.tiles_in_flight.keys().all(|key| key.scale == now));
    }

    /// Pages whose tiles draw in well under a few milliseconds are told
    /// from those, like scans, that take tens; a slow first tile alone,
    /// which may only be loading fonts, is not enough unless very slow.
    #[test]
    fn slow_tiles_are_told_from_cheap_ones() {
        enum Fake {
            Work(Duration),
            #[cfg(target_os = "macos")]
            Paused,
        }
        impl PageDisplay for Fake {
            fn size(&self) -> Size {
                Size::new(100.0, 100.0)
            }
            fn render(&self, _: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
                match *self {
                    #[cfg(target_os = "macos")]
                    Fake::Paused => std::thread::sleep(Duration::from_millis(9)),
                    #[cfg(target_os = "macos")]
                    Fake::Work(work) => {
                        // A real scan keeps the worker busy. Sleeping for
                        // the same nine milliseconds must give the opposite
                        // decision, including on the very first tile.
                        let start = thread_cpu_time().unwrap();
                        let limit = Instant::now() + Duration::from_secs(2);
                        while thread_cpu_time().unwrap() - start < work {
                            assert!(Instant::now() < limit);
                            std::hint::spin_loop();
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    Fake::Work(work) => std::thread::sleep(work),
                }
                Ok(Bitmap {
                    width: area.width,
                    height: area.height,
                    pixels: Vec::new(),
                })
            }
            fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
                unimplemented!()
            }
        }
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let timed = |cost: &Arc<TileCost>, took| Timed {
            display: Arc::new(Fake::Work(took)),
            cost: Arc::clone(cost),
        };
        let cheap = Arc::new(TileCost::default());
        assert_eq!(cheap.slow(), None);
        // Use deterministic durations so virtualized CI runners do not turn
        // a 3 ms sleep into > SLOW_FIRST_TILE under load.
        cheap.record(Duration::from_millis(3));
        assert_eq!(cheap.slow(), None, "a first tile loading fonts");
        timed(&cheap, Duration::ZERO).render(1.0, area).unwrap();
        assert_eq!(cheap.slow(), Some(false));
        let scan = Arc::new(TileCost::default());
        scan.record(Duration::ZERO);
        scan.record(Duration::from_millis(12));
        assert_eq!(scan.slow(), Some(true));
        let big = Arc::new(TileCost::default());
        big.record(Duration::from_millis(30));
        assert_eq!(big.slow(), Some(true));
        // A scanned page's first tile takes some 9 ms: found at once.
        let scanned = Arc::new(TileCost::default());
        timed(&scanned, Duration::from_millis(9))
            .render(1.0, area)
            .unwrap();
        assert_eq!(scanned.slow(), Some(true));
        #[cfg(target_os = "macos")]
        for opening in [0, 1] {
            let text = Arc::new(TileCost::default());
            if opening == 1 {
                text.record(Duration::from_micros(640));
            }
            Timed {
                display: Arc::new(Fake::Paused),
                cost: Arc::clone(&text),
            }
            .render(1.0, area)
            .unwrap();
            if opening == 0 {
                assert_eq!(text.slow(), None, "scheduling wait on the first tile");
                text.record(Duration::from_micros(640));
            }
            assert_eq!(text.slow(), Some(false), "pause at index {opening}");
        }
    }

    #[test]
    fn a_single_late_tile_does_not_send_a_text_page_to_competing_workers() {
        let cost = TileCost::default();
        let us = Duration::from_micros;
        // One real page had 95 cheap tiles and a 6342 us sample that used
        // just 682 us of CPU. The next page inherits this decision.
        for _ in 0..95 {
            cost.record(us(682));
        }
        cost.record(us(6342));
        assert_eq!(cost.slow(), Some(false));
        cost.record(us(610));
        cost.record(us(45_878));
        assert_eq!(cost.slow(), Some(false), "separate interruptions");
        // A region of genuinely expensive tiles must still switch quickly,
        // even on a page whose earlier text was cheap.
        cost.record(us(9200));
        assert_eq!(cost.slow(), Some(true));
        cost.record(us(610));
        assert_eq!(cost.slow(), Some(true), "already scheduled work finishing");
    }

    fn parsed(viewer: &mut PdfViewer) {
        for page in 0..viewer.page_count() {
            let display = flatten(block_on(viewer.handle.display(page))).unwrap();
            viewer.displays.insert(page, display);
        }
    }

    /// Where a tile starts and ends down the document.
    fn span(viewer: &PdfViewer, key: &TileKey) -> (f32, f32) {
        let area = viewer.layout.page_area(key.page).unwrap();
        let top = area.y + key.y as f32 / viewer.device_scale;
        (top, top + 512.0 / viewer.device_scale)
    }

    /// Tiles drawn ahead lie outside the view, in the scroll's direction,
    /// nearest first; a page not yet parsed is asked for.
    #[test]
    fn tiles_ahead_are_out_of_view_nearest_first() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let view = viewer.view;
        let (all, _, _) = viewer.plan_ahead(&HashSet::new());
        let visible: HashSet<TileKey> = all
            .iter()
            .copied()
            .filter(|key| span(&viewer, key).0 < view.y + view.height)
            .collect();
        let (_, chosen, unparsed) = viewer.plan_ahead(&visible);
        assert!(unparsed.is_empty());
        assert!(!chosen.is_empty());
        let mut last = 0.0;
        for (_, _, key) in &chosen {
            let (top, _) = span(&viewer, key);
            assert!(top >= view.y + view.height, "below the view, at rest");
            assert!(top >= last, "nearest first");
            last = top;
        }
        let ahead = viewer.ahead_area();
        assert!(ahead.y + ahead.height <= view.y + view.height * (1.0 + AHEAD_LEAST) + 0.5);
        viewer.displays.remove(&1);
        let (_, _, unparsed) = viewer.plan_ahead(&visible);
        assert_eq!(
            unparsed,
            vec![1],
            "the page ahead not yet parsed is asked for"
        );
    }

    /// The look-ahead follows the scroll: further ahead the faster it
    /// goes, and turned round at once when the scroll turns, the tiles
    /// still on their way below given up.
    #[test]
    fn tiles_ahead_turn_with_the_scroll() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let at = |viewer: &mut PdfViewer, y: f32| {
            let view = Area { y, ..viewer.view };
            let _ = viewer.update(PdfMessage::ViewChanged(view));
        };
        at(&mut viewer, 0.0);
        let resting = viewer.ahead_area();
        at(&mut viewer, 300.0);
        at(&mut viewer, 600.0);
        assert!(viewer.scroll_speed > 0.0);
        let down = viewer.ahead_area();
        assert!(
            down.height > resting.height,
            "further ahead when moving fast"
        );
        assert!(!viewer.ahead_in_flight.is_empty());
        // Tiles drawn ahead that the view has reached count as in view.
        let view = viewer.view;
        assert!(
            viewer
                .ahead_in_flight
                .iter()
                .all(|key| span(&viewer, key).1 > view.y + view.height)
        );
        // The reader turns back up.
        at(&mut viewer, 450.0);
        assert!(viewer.scroll_speed < 0.0);
        let view = viewer.view;
        let behind = view.y + view.height * (1.0 + BEHIND);
        assert!(
            viewer
                .tiles_in_flight
                .keys()
                .all(|key| span(&viewer, key).0 < behind)
        );
        assert!(
            viewer
                .tiles_in_flight
                .keys()
                .any(|key| span(&viewer, key).0 < view.y),
            "now drawn above"
        );
    }

    /// What a [`Logged`] page drew: page, left, top, and width.
    type DrawLog = Arc<std::sync::Mutex<Vec<(usize, i32, i32, u32)>>>;

    /// A page whose renders are logged, and the first of which can be held
    /// until let go, to see the order the worker really draws in.
    struct Logged {
        page: usize,
        log: DrawLog,
        gate: Option<(
            std::sync::mpsc::Sender<()>,
            std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
        )>,
    }

    impl PageDisplay for Logged {
        fn size(&self) -> Size {
            Size::new(600.0, 800.0)
        }

        fn render(&self, _: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            if let Some((started, release)) = &self.gate {
                started.send(()).unwrap();
                release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(10))
                    .unwrap();
            }
            self.log
                .lock()
                .unwrap()
                .push((self.page, area.x, area.y, area.width));
            Ok(Bitmap {
                width: area.width,
                height: area.height,
                pixels: vec![255; (area.width * area.height * 4) as usize],
            })
        }

        fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
            Ok(TextLayout::default())
        }
    }

    /// A tile drawn ahead that the view reaches before it is drawn keeps
    /// its one request, and the worker really draws it before work for the
    /// view queued after it; tiles still ahead wait for the view's text.
    /// (After the review's own test of the real queue.)
    #[test]
    fn a_tile_drawn_ahead_moves_up_when_the_view_reaches_it() {
        use iced::futures::StreamExt;
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (started, held) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let pixel = PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let (_dir, mut viewer) = navigation_pdf();
        let worker = viewer.serial_pool();
        // The worker is kept busy while the queue is filled.
        let blocker = Logged {
            page: 100,
            log: Arc::clone(&log),
            gate: Some((started, std::sync::Mutex::new(gate))),
        };
        let blocked = worker.render(Arc::new(blocker), 1.0, pixel, 0, Ticket::new());
        held.recv_timeout(Duration::from_secs(10)).unwrap();
        for page in 0..viewer.page_count() {
            let display: Arc<dyn PageDisplay> = Arc::new(Logged {
                page,
                log: Arc::clone(&log),
                gate: None,
            });
            viewer.displays.insert(page, display);
            viewer.previews_requested.insert(
                page,
                PendingPreview {
                    pool: Arc::clone(&worker),
                    ticket: Ticket::new(),
                    priority: 0,
                    generation: viewer.generation(page),
                },
            );
            viewer.texts_requested.insert(page, Ticket::new());
        }
        let first = viewer.schedule();
        let view = viewer.view;
        let key = *viewer
            .ahead_in_flight
            .iter()
            .min_by(|a, b| span(&viewer, a).0.total_cmp(&span(&viewer, b).0))
            .expect("tiles ahead");
        let ticket = viewer.tiles_in_flight[&key].0.clone();
        let marker = |page, priority| {
            let display = Logged {
                page,
                log: Arc::clone(&log),
                gate: None,
            };
            worker.render(Arc::new(display), 1.0, pixel, priority, Ticket::new())
        };
        // Work for the view, queued after the tile.
        let in_view = marker(99, 32);
        let text = marker(98, TEXT_PRIORITY);
        let reached = Area {
            y: span(&viewer, &key).1 - view.height + 1.0,
            ..view
        };
        let after = viewer.update(PdfMessage::ViewChanged(reached));
        assert!(!viewer.ahead_in_flight.contains(&key));
        let (still, _) = &viewer.tiles_in_flight[&key];
        assert!(still.is(&ticket), "the same request, not a second one");
        assert!(!still.is_cancelled());
        let still_ahead: Vec<TileKey> = viewer.ahead_in_flight.iter().copied().collect();
        release.send(()).unwrap();
        for task in [first, after] {
            if let Some(mut stream) = iced_runtime::task::into_stream(task) {
                while block_on(stream.next()).is_some() {}
            }
        }
        for receiver in [blocked, in_view, text] {
            block_on(receiver).unwrap().unwrap();
        }
        let log = log.lock().unwrap();
        let at = |(page, x, y): (usize, i32, i32)| {
            log.iter()
                .position(|logged| (logged.0, logged.1, logged.2) == (page, x, y))
        };
        let tile = at((key.page, key.x, key.y)).expect("the tile drawn");
        let in_view = log.iter().position(|logged| logged.0 == 99).unwrap();
        let text = log.iter().position(|logged| logged.0 == 98).unwrap();
        assert!(tile < in_view, "moved up: {tile} before {in_view}");
        for ahead in still_ahead {
            if let Some(position) = at((ahead.page, ahead.x, ahead.y)) {
                assert!(position > text, "ahead waits for the view's text");
            }
        }
    }

    /// Only the visible preview precedes visible detail. The next preview
    /// precedes text, while a distant preview waits for both.
    #[test]
    fn scan_previews_move_up_in_order_of_visibility() {
        use iced::futures::StreamExt;

        let (_dir, mut viewer) = navigation_pdf();
        let pool = Arc::clone(&viewer.pool);
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (started, held) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let pixel = PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let page = |page, gate| -> Arc<dyn PageDisplay> {
            Arc::new(Logged {
                page,
                log: Arc::clone(&log),
                gate,
            })
        };
        let blocked = pool.render(
            page(100, Some((started, std::sync::Mutex::new(gate)))),
            1.,
            pixel,
            0,
            Ticket::new(),
        );
        held.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut requests = Vec::new();
        for p in [2, 1, 0] {
            let display = page(p, None);
            viewer
                .tile_costs
                .entry(p)
                .or_default()
                .record(Duration::from_millis(10));
            requests.push(viewer.request_preview(p, &display, AHEAD_PRIORITY - 4));
            viewer.displays.insert(p, display);
        }
        assert_eq!(viewer.layout.visible_pages(&viewer.view), vec![0]);
        let _visible = viewer.schedule();
        let _again = viewer.schedule();
        let after_text = pool.render(page(99, None), 1., pixel, TEXT_PRIORITY + 1, Ticket::new());
        release.send(()).unwrap();
        block_on(blocked).unwrap().unwrap();
        block_on(after_text).unwrap().unwrap();

        // All three original receivers must complete. Cancelling and
        // starting over could draw the same scan twice.
        for request in requests {
            let mut stream = iced_runtime::task::into_stream(request).unwrap();
            let Some(iced_runtime::Action::Output(PdfMessage::Fresh(_, msg))) =
                block_on(stream.next())
            else {
                panic!("no preview reply")
            };
            assert!(matches!(*msg, PdfMessage::PreviewReady(_, _, Some(_))));
        }
        let log = log.lock().unwrap().clone();
        let small = PREVIEW_WIDTH as u32;
        let here = log.iter().position(|r| r.0 == 0 && r.3 == small).unwrap();
        let sharp = log.iter().position(|r| r.0 == 0 && r.3 != small).unwrap();
        let text = log.iter().position(|r| r.0 == 99).unwrap();
        assert!(
            here < sharp,
            "a visible preview waited behind detail: {log:?}"
        );
        assert_eq!(log.iter().filter(|r| r.3 == small).count(), 3);
        let at = |page| log.iter().position(|r| r.0 == page && r.3 == small).unwrap();
        assert!(sharp < at(1) && at(1) < text, "upcoming preview: {log:?}");
        assert!(text < at(2), "distant preview displaced foreground work: {log:?}");
    }

    /// A new page in a slow document should show its preview first.
    #[test]
    fn an_unmeasured_scan_draws_its_preview_before_parallel_tiles() {
        use iced::futures::StreamExt;
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (started, held) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let pixel = PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        let (_dir, mut viewer) = navigation_pdf();
        viewer.slow_pages = true;
        // The side-by-side worker is kept busy while the queue is filled.
        let blocker = Logged {
            page: 100,
            log: Arc::clone(&log),
            gate: Some((started, std::sync::Mutex::new(gate))),
        };
        let pool = Arc::clone(&viewer.pool);
        let blocked = pool.render(Arc::new(blocker), 1.0, pixel, 0, Ticket::new());
        held.recv_timeout(Duration::from_secs(10)).unwrap();
        for page in 0..viewer.page_count() {
            let display: Arc<dyn PageDisplay> = Arc::new(Logged {
                page,
                log: Arc::clone(&log),
                gate: None,
            });
            viewer.displays.insert(page, display);
            viewer.texts_requested.insert(page, Ticket::new());
        }
        let tasks = viewer.schedule();
        let side_by_side: Vec<TileKey> = viewer
            .tiles_in_flight
            .keys()
            .filter(|key| {
                key.page == 0
                    && !viewer.serial_in_flight.contains(key)
                    && !viewer.ahead_in_flight.contains(key)
            })
            .copied()
            .collect();
        assert!(
            !side_by_side.is_empty(),
            "page 0 has tiles in view side by side"
        );
        assert!(viewer.previews_requested.contains_key(&0));
        release.send(()).unwrap();
        if let Some(mut stream) = iced_runtime::task::into_stream(tasks) {
            while block_on(stream.next()).is_some() {}
        }
        block_on(blocked).unwrap().unwrap();
        let log = log.lock().unwrap();
        let preview_width = (PREVIEW_WIDTH).round() as u32;
        let preview = log
            .iter()
            .position(|logged| logged.0 == 0 && logged.3 == preview_width)
            .expect("the preview drawn");
        for key in side_by_side {
            let tile = log
                .iter()
                .position(|logged| {
                    (logged.0, logged.1, logged.2) == (0, key.x, key.y) && logged.3 != preview_width
                })
                .expect("the tile drawn");
            assert!(
                preview < tile,
                "tile at {tile}, preview at {preview}: {log:?}"
            );
        }
    }

    /// Tiles drawn ahead and given up once already drawn do not take the
    /// window past the three quarters of its memory that drawing ahead may
    /// fill. (After the review's own test.)
    #[test]
    fn tiles_given_up_once_drawn_stay_within_the_room_ahead() {
        use iced::futures::StreamExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.pdf");
        let pixel = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut pdf = prev_pdf::PictureDocument::new();
        for _ in 0..48 {
            pdf.add(
                &pixel,
                Size::new(600.0, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
        }
        std::fs::write(&path, pdf.finish().unwrap()).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
            panic!("expected an unlocked PDF")
        };
        let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
        parsed(&mut viewer);
        let share = 12 * 1024 * 1024;
        viewer.test_share = Some(share);
        let start = viewer.view;
        let mut held = Vec::new();
        for y in [0.0, 4500.0, 9500.0, 14500.0, 19500.0] {
            let moved = viewer.update(PdfMessage::ViewChanged(Area { y, ..start }));
            let again = viewer.schedule();
            let ahead = viewer.ahead_in_flight.clone();
            let mut stream = iced_runtime::task::into_stream(Task::batch([moved, again])).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message @ PdfMessage::Fresh(..)) = action
                    && matches!(&message, PdfMessage::Fresh(_, inner)
                        if matches!(inner.as_ref(), PdfMessage::TileReady(key, _, Some(_)) if ahead.contains(key)))
                {
                    held.push(message);
                }
            }
        }
        assert!(
            held.len() > 4,
            "enough drawn ahead to fill the room: {}",
            held.len()
        );
        let mut most = 0;
        for message in held {
            let _ = viewer.update(message);
            most = most.max(viewer.tile_bytes);
        }
        assert!(
            most <= share / 4 * 3,
            "{most} bytes kept, room for {}",
            share / 4 * 3
        );
        let counted: usize = viewer.tiles.values().map(|(_, bytes, _)| bytes).sum();
        assert_eq!(viewer.tile_bytes, counted);
    }

    /// Review point (a): a tile moved between workers is settled only by
    /// the reply to its new request, and a tile drawn twice is counted once.
    #[test]
    fn a_tile_asked_for_twice_is_settled_and_counted_once() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let key = *viewer
            .tiles_in_flight
            .keys()
            .next()
            .expect("tiles asked for");
        let first = viewer.tiles_in_flight[&key].0.clone();
        // The tile moves to another worker under the same key.
        let second = Ticket::new();
        viewer
            .tiles_in_flight
            .insert(key, (second.clone(), Instant::now()));
        let bytes = viewer.tile_bytes;
        let drawn = || Some((Handle::from_rgba(1, 1, vec![0; 4]), 100));
        // The first request's cancellation leaves the second waiting...
        let _ = viewer.update(PdfMessage::TileReady(key, first.clone(), None));
        assert!(viewer.tiles_in_flight[&key].0.is(&second));
        // ...and so does its success, had it already started.
        let _ = viewer.update(PdfMessage::TileReady(key, first, drawn()));
        assert!(viewer.tiles_in_flight[&key].0.is(&second));
        assert_eq!(viewer.tile_bytes, bytes + 100);
        let _ = viewer.update(PdfMessage::TileReady(key, second, drawn()));
        assert!(!viewer.tiles_in_flight.contains_key(&key));
        assert_eq!(
            viewer.tile_bytes,
            bytes + 100,
            "one tile kept, counted once"
        );
        let counted: usize = viewer.tiles.values().map(|(_, bytes, _)| bytes).sum();
        assert_eq!(viewer.tile_bytes, counted);
    }

    /// Review point (b): closing a viewer cancels what it still has queued.
    #[test]
    fn a_closed_viewer_cancels_its_queued_work() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let mut tickets: Vec<Ticket> = viewer
            .tiles_in_flight
            .values()
            .map(|(ticket, _)| ticket.clone())
            .collect();
        assert!(!tickets.is_empty());
        assert!(!viewer.previews_requested.is_empty());
        tickets.extend(
            viewer
                .previews_requested
                .values()
                .map(|pending| pending.ticket.clone()),
        );
        tickets.push(viewer.alive.clone());
        assert!(tickets.iter().all(|ticket| !ticket.is_cancelled()));
        drop(viewer);
        assert!(tickets.iter().all(Ticket::is_cancelled));
    }

    /// Review point (c): after slow pages, a page not yet measured still has
    /// two tiles timed on the one-at-a-time thread, so a cheap page is found
    /// out; and a page's timing moves with it when pages are reordered.
    #[test]
    fn an_unmeasured_page_is_still_timed_after_slow_ones() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        viewer.slow_pages = true;
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let pages: HashSet<usize> = viewer.tiles_in_flight.keys().map(|key| key.page).collect();
        for page in pages {
            let timed = viewer
                .serial_in_flight
                .iter()
                .filter(|key| key.page == page)
                .count();
            let all = viewer
                .tiles_in_flight
                .keys()
                .filter(|key| key.page == page)
                .count();
            assert_eq!(timed, all.min(2), "page {page}");
        }
        let cost = Arc::new(TileCost::default());
        viewer.tile_costs.clear();
        viewer.tile_costs.insert(0, Arc::clone(&cost));
        // Page 0 becomes page 1.
        viewer.remap(&[Some(1), Some(0), Some(2)], &HashSet::new());
        assert!(Arc::ptr_eq(&viewer.tile_costs[&1], &cost));
        assert!(!viewer.tile_costs.contains_key(&0));
        assert!(viewer.serial_in_flight.is_empty() && viewer.ahead_in_flight.is_empty());
    }

    /// Opening another viewer is noticed, and a viewer over its share
    /// gives tiles back when told, keeping those in view.
    #[test]
    fn an_idle_viewer_gives_back_memory_over_its_share() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let before = super::super::tile_budget::changes();
        let (_other_dir, other) = navigation_pdf();
        assert_ne!(super::super::tile_budget::changes(), before);
        drop(other);
        let scale = scale_key(viewer.render_scale());
        let key = |page, y| TileKey {
            page,
            generation: 0,
            scale,
            x: 0,
            y,
        };
        // Over any share, however many other tests' viewers are open.
        let over = super::super::tile_budget::per_window() * 8;
        for (tile, bytes) in [(key(0, 0), 4), (key(2, 0), over), (key(2, 512), 4)] {
            viewer
                .tiles
                .insert(tile, (Handle::from_rgba(1, 1, vec![0; 4]), bytes, 1));
            viewer.tile_bytes += bytes;
        }
        viewer.fit_tile_memory();
        assert!(viewer.tile_bytes < over);
        assert!(viewer.tiles.contains_key(&key(0, 0)), "in view, kept");
        assert!(!viewer.tiles.contains_key(&key(2, 0)));
    }

    #[test]
    fn text_tickets_follow_the_view_and_ignore_late_failures_during_copy() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.schedule();
        let first = viewer.texts_requested[&0].clone();
        let page = SharedDisplay(Arc::clone(&viewer.displays[&0]));
        let _ = viewer.update(PdfMessage::GoTo { page: 1, point: None });
        assert!(!first.is_cancelled(), "one page away");
        let _ = viewer.update(PdfMessage::GoTo { page: 2, point: None });
        assert!(first.is_cancelled());
        assert!(!viewer.texts_requested.contains_key(&0));
        viewer.select_all();
        let copy = viewer.copy_selection();
        let second = viewer.texts_requested[&0].clone();
        let _ = viewer.schedule();
        assert!(!second.is_cancelled(), "Copy still needs page 0");
        let _ = viewer.update(PdfMessage::TextReady(0, page, None, Some(first)));
        assert!(viewer.texts_requested[&0].is(&second));
        assert!(viewer.pending_copy.is_some());
        drain_text(&mut viewer, copy);
        assert!(viewer.texts.contains_key(&0));
        assert!(!viewer.texts_requested.contains_key(&0));
    }

    #[test]
    fn zoom_defers_text_and_ocr_and_resumes_offscreen_copy() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let display = Arc::clone(&viewer.displays[&0]);
        let _ = viewer.update(PdfMessage::Zoom(Zoom::By { factor: 1.2, anchor: (120., 90.) }));
        viewer.select_all();
        let _ = viewer.copy_selection();
        let _ = viewer.request_ocr(0, &display, false);
        let _ = viewer.request_ocr(0, &display, true);
        assert!(viewer.ocr_manual_waiting.contains(&0));
        assert!(viewer.ocr_attempted.is_empty() && viewer.ocr_in_flight.is_empty());
        assert!(viewer.texts_requested.is_empty());
        assert!(viewer.pending_copy.is_some());
        // Keep the test independent of the platform recognition service.
        viewer.ocr_manual_waiting.clear();
        viewer.zooming.as_mut().unwrap().0 = Instant::now() - ZOOM_STILL;
        let _ = viewer.update(PdfMessage::ZoomStill);
        assert!(viewer.zooming.is_none());
        assert_eq!(viewer.texts_requested.len(), 3);
        let ticket = viewer.texts_requested[&0].clone();
        drop(viewer);
        assert!(ticket.is_cancelled());
    }

    #[test]
    fn preview_lookahead_survives_a_full_tile_budget() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        viewer.test_share = Some(1);
        let _ = viewer.schedule();
        assert!(viewer.ahead_in_flight.is_empty());
        assert_eq!(viewer.previews_requested[&0].priority, 17, "cold measurement");
        assert!(viewer.previews_requested[&1].priority < TEXT_PRIORITY);
        assert!(!viewer.previews_requested.contains_key(&2));
        viewer.slow_pages = true;
        let _ = viewer.schedule();
        assert_eq!(viewer.previews_requested[&0].priority, 0);
    }

    /// Text read from a page before it was edited is not kept: the page
    /// is read again, so selecting and copying give what it now says.
    #[test]
    fn text_read_before_an_edit_is_read_again() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        assert!(viewer.texts_requested.contains_key(&0));
        let before = SharedDisplay(viewer.displays[&0].clone());
        let note = prev_pdf::annotation::Annotation::new(
            prev_pdf::annotation::new_id(),
            prev_pdf::annotation::Kind::FreeText,
            Rect::new(40.0, 40.0, 450.0, 100.0),
        );
        let edit = prev_pdf::worker::Edit::Add(note, None);
        let edited = flatten(block_on(viewer.handle.edit(0, edit))).unwrap();
        let _ = viewer.edited(editing::Sent::plain(&viewer), Ok(edited));
        assert!(viewer.texts_requested.contains_key(&0), "asked for again");
        // The reply to the read from before the edit comes in late.
        let old = Arc::new(TextLayout::default());
        let _ = viewer.update(PdfMessage::TextReady(0, before, Some(old), None));
        assert!(!viewer.texts.contains_key(&0), "the old text is not kept");
        let new = Arc::new(TextLayout::default());
        let now = SharedDisplay(viewer.displays[&0].clone());
        let _ = viewer.update(PdfMessage::TextReady(0, now, Some(new.clone()), None));
        assert!(Arc::ptr_eq(&viewer.texts[&0], &new));
    }

    /// Re-check point 5: a tile from an older zoom arriving late is not
    /// kept beside a page's other tiles, so a pinch keeps two zooms at most;
    /// for a page with nothing drawn it still stands in.
    #[test]
    fn a_late_tile_from_an_old_zoom_is_kept_only_as_a_stand_in() {
        let (_dir, mut viewer) = navigation_pdf();
        let current = scale_key(viewer.render_scale());
        let key = |page, scale| TileKey {
            page,
            generation: 0,
            scale,
            x: 0,
            y: 0,
        };
        let pixels = || Some((Handle::from_rgba(1, 1, vec![0; 4]), 4));
        viewer
            .tiles
            .insert(key(0, current), (Handle::from_rgba(1, 1, vec![0; 4]), 4, 1));
        viewer.tile_bytes = 4;
        let old = current / 2;
        let _ = viewer.update(PdfMessage::TileReady(key(0, old), Ticket::new(), pixels()));
        assert!(!viewer.tiles.contains_key(&key(0, old)));
        assert_eq!(viewer.tile_bytes, 4);
        let _ = viewer.update(PdfMessage::TileReady(key(1, old), Ticket::new(), pixels()));
        assert!(
            viewer.tiles.contains_key(&key(1, old)),
            "a stand-in for an empty page"
        );
    }

    /// Review finding 10: once the view has rested, the band drawn ahead
    /// falls back to one screen, whatever speed the last flick had.
    #[test]
    fn the_band_ahead_shrinks_at_rest() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let view = viewer.view;
        let _ = viewer.update(PdfMessage::ViewChanged(Area { y: 200.0, ..view }));
        let _ = viewer.update(PdfMessage::ViewChanged(Area { y: 350.0, ..view }));
        let fast = viewer.ahead_area();
        viewer.scrolled_at = Some(Instant::now() - Duration::from_secs(5));
        let rested = viewer.ahead_area();
        assert!(rested.height < fast.height);
        assert!(rested.height <= view.height * (1.0 + AHEAD_LEAST + BEHIND) + 1.0);
        assert!(
            rested.y >= viewer.view.y - view.height * BEHIND - 1.0,
            "still downwards"
        );
    }

    /// Review finding 8: tiles asked for and not yet arrived count toward
    /// the three quarters that may be drawn ahead, so arrivals cannot carry
    /// the window past it.
    #[test]
    fn tiles_on_their_way_count_toward_the_limit_ahead() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let tile = (layout::TILE * layout::TILE * 4) as usize;
        let share = 40 * tile;
        assert_eq!(viewer.ahead_room(share), 30 * tile);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let flight = viewer.tiles_in_flight.len();
        assert!(flight > 0);
        assert_eq!(viewer.ahead_room(share), (30 - flight) * tile);
        viewer.tile_bytes = 30 * tile - flight * tile;
        assert_eq!(viewer.ahead_room(share), 0, "full once all arrive");
        // With the window's real share: kept tiles that leave no room for
        // those on their way stop drawing ahead.
        let real = super::super::tile_budget::per_window() * 8;
        viewer.tile_bytes = real / 4 * 3 - flight * tile;
        let _ = viewer.update(PdfMessage::ScrollBy { dx: 0.0, dy: 1.0 });
        assert!(viewer.ahead_in_flight.is_empty());
        viewer.tile_bytes = 0;
    }

    /// Review finding 9: giving back memory never takes the only picture a
    /// page in view has while its own tiles are missing; a tile of a page
    /// out of view still goes.
    #[test]
    fn giving_back_memory_keeps_what_stands_in_for_a_page_in_view() {
        let (_dir, mut viewer) = navigation_pdf();
        let over = super::super::tile_budget::per_window() * 8;
        let old = scale_key(viewer.render_scale()) / 2;
        let key = |page| TileKey {
            page,
            generation: 0,
            scale: old,
            x: 0,
            y: 0,
        };
        for page in [0, 2] {
            viewer
                .tiles
                .insert(key(page), (Handle::from_rgba(1, 1, vec![0; 4]), over, 1));
            viewer.tile_bytes += over;
        }
        assert!(viewer.layout.visible_pages(&viewer.view).contains(&0));
        assert!(!viewer.layout.visible_pages(&viewer.view).contains(&2));
        assert_eq!(viewer.stand_in_tiles(0).len(), 1);
        viewer.fit_tile_memory();
        assert_eq!(viewer.stand_in_tiles(0).len(), 1, "still shown");
        assert!(
            !viewer.tiles.contains_key(&key(2)),
            "out of view, given back"
        );
    }

    /// Runs a task's messages through the viewer, and the tasks they start,
    /// returning what Copy wrote to the clipboard.
    fn drain(viewer: &mut PdfViewer, task: Task<PdfMessage>, copied: &mut Option<String>) {
        use iced::futures::StreamExt;
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(action) = block_on(stream.next()) {
            match action {
                iced_runtime::Action::Output(message) => {
                    let next = viewer.update(message);
                    drain(viewer, next, copied);
                }
                iced_runtime::Action::Clipboard(iced_runtime::clipboard::Action::Write {
                    contents,
                    ..
                }) => *copied = Some(contents),
                _ => {}
            }
        }
    }

    /// Review finding 7: a text Copy waiting for a page's text copies what
    /// was selected when it was asked for, not what is selected later.
    #[test]
    fn a_waiting_copy_copies_what_was_selected_then() {
        use prev_pdf::annotation::{Annotation, Kind, new_id};
        use prev_pdf::worker::Edit;
        let (_dir, mut viewer) = navigation_pdf();
        for (page, grade) in [(0, "PAGE ONE"), (1, "PAGE TWO")] {
            let mut note = Annotation::new(
                new_id(),
                Kind::FreeText,
                Rect::new(40.0, 40.0, 450.0, 100.0),
            );
            note.contents = grade.into();
            let changed = flatten(block_on(viewer.handle.edit(page, Edit::Add(note, None))))
                .unwrap()
                .snapshot
                .unwrap();
            if page == 1 {
                viewer
                    .texts
                    .insert(page, Arc::new(changed.display.text().unwrap()));
            }
            viewer.displays.insert(page, changed.display);
        }
        let select = |viewer: &mut PdfViewer, page| {
            let (x, y) = viewer
                .layout
                .to_document(page, Point::new(37.0, 37.0))
                .unwrap();
            let _ = viewer.text_press(x, y, 1);
            let (x, y) = viewer
                .layout
                .to_document(page, Point::new(445.0, 95.0))
                .unwrap();
            viewer.drag(x, y);
        };
        select(&mut viewer, 0);
        let asked = viewer.copy_selection();
        assert!(viewer.pending_copy.is_some());
        select(&mut viewer, 1);
        let mut copied = None;
        drain(&mut viewer, asked, &mut copied);
        assert_eq!(copied.as_deref(), Some("PAGE ONE"));
    }

    /// Review finding 7: a Copy waiting for the text of a page out of view
    /// that is edited meanwhile reads the edited page and finishes.
    #[test]
    fn a_waiting_copy_finishes_after_its_page_is_edited() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        viewer.select_all();
        for page in [0, 1] {
            viewer.texts.insert(page, Arc::new(TextLayout::default()));
        }
        assert!(!viewer.layout.visible_pages(&viewer.view).contains(&2));
        let waiting = viewer.copy_selection();
        assert!(viewer.pending_copy.is_some() && viewer.texts_requested.contains_key(&2));
        let edited = prev_pdf::worker::Edited {
            page: 2,
            snapshot: Ok(prev_pdf::worker::EditedPage {
                display: viewer.displays[&2].clone(),
                markup: PageMarkup::default(),
            }),
            removed: None,
        };
        let task = viewer.update(PdfMessage::Edited(
            editing::Sent::plain(&viewer),
            Ok(edited),
        ));
        let mut copied = None;
        drain(&mut viewer, task, &mut copied);
        drain(&mut viewer, waiting, &mut copied);
        assert!(viewer.pending_copy.is_none(), "finished");
        assert!(viewer.texts.contains_key(&2));
    }

    /// A page whose text cannot be read.
    struct Unreadable;

    impl PageDisplay for Unreadable {
        fn size(&self) -> Size {
            Size::new(600.0, 800.0)
        }

        fn render(&self, _: f32, area: PixelRect) -> prev_pdf::engine::Result<Bitmap> {
            Ok(Bitmap {
                width: area.width,
                height: area.height,
                pixels: vec![255; (area.width * area.height * 4) as usize],
            })
        }

        fn text(&self) -> prev_pdf::engine::Result<TextLayout> {
            Err(prev_pdf::engine::Error::Engine(
                "cannot read this page".into(),
            ))
        }
    }

    /// A Copy whose page cannot be read gives up after the one failed read,
    /// even once the selection is cleared, and says which page it was.
    /// (After the review's own test.)
    #[test]
    fn a_copy_of_an_unreadable_page_stops_and_says_so() {
        use iced::futures::StreamExt;
        let (_dir, mut viewer) = navigation_pdf();
        viewer.displays.insert(0, Arc::new(Unreadable));
        viewer.select_all();
        viewer.selection.as_mut().unwrap().focus.0 = 0;
        let mut task = viewer.copy_selection();
        let (x, y) = viewer
            .layout
            .to_document(0, Point::new(50.0, 50.0))
            .unwrap();
        let _ = viewer.text_press(x, y, 1);
        let _ = viewer.release(x, y);
        assert!(viewer.selection.is_none());
        let mut replies = 0;
        while replies < 5 {
            let Some(mut stream) = iced_runtime::task::into_stream(task) else {
                break;
            };
            let Some(iced_runtime::Action::Output(message)) = block_on(stream.next()) else {
                break;
            };
            replies += 1;
            task = viewer.update(message);
        }
        assert_eq!(replies, 1, "one failed read, not asked for again");
        assert!(viewer.pending_copy.is_none());
        let notices: Vec<Request> = viewer
            .take_requests()
            .into_iter()
            .filter(|request| matches!(request, Request::Notice(_)))
            .collect();
        assert_eq!(notices.len(), 1);
        let Request::Notice(notice) = &notices[0] else {
            unreachable!()
        };
        assert!(notice.contains('1'), "names the page: {notice}");
    }

    /// A Copy waiting for a page that cannot be opened gives up and says
    /// so, rather than waiting for ever.
    #[test]
    fn a_copy_of_a_page_that_cannot_be_opened_stops_and_says_so() {
        let (_dir, mut viewer) = navigation_pdf();
        viewer.select_all();
        let _ = viewer.copy_selection();
        assert!(viewer.pending_copy.is_some() && viewer.displays_requested.contains(&1));
        let _ = viewer.update(PdfMessage::DisplayReady(1, None));
        assert!(viewer.pending_copy.is_none());
        assert!(
            viewer
                .take_requests()
                .iter()
                .any(|request| matches!(request, Request::Notice(notice) if notice.contains('2')))
        );
        // A page outside a Copy's selection failing leaves the Copy waiting.
        let (_dir, mut viewer) = navigation_pdf();
        viewer.select_all();
        viewer.selection.as_mut().unwrap().focus.0 = 0;
        let _ = viewer.copy_selection();
        let _ = viewer.update(PdfMessage::DisplayReady(1, None));
        assert!(viewer.pending_copy.is_some());
    }

    /// Runs only the text replies among a task's messages.
    fn drain_text(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
        use iced::futures::StreamExt;
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message @ PdfMessage::Fresh(_, _)) = action
                && matches!(&message, PdfMessage::Fresh(_, inner) if matches!(inner.as_ref(), PdfMessage::TextReady(..)))
            {
                let _ = viewer.update(message);
            }
        }
    }

    /// A first read of a page's notes and fields that arrives after an edit
    /// of the page does not take the edit's notes back.
    #[test]
    fn a_late_first_read_of_notes_keeps_the_edited_ones() {
        use prev_pdf::annotation::{Annotation, Kind, new_id};
        use prev_pdf::worker::Edit;
        let (_dir, mut viewer) = navigation_pdf();
        let before = flatten(block_on(viewer.handle.markup(0))).unwrap();
        assert!(before.annotations.is_empty());
        let mut note = Annotation::new(
            new_id(),
            Kind::FreeText,
            Rect::new(40.0, 40.0, 450.0, 120.0),
        );
        note.contents = "FINAL GRADE".into();
        let edited = flatten(block_on(
            viewer.handle.edit(0, Edit::Add(note.clone(), None)),
        ))
        .unwrap();
        let _ = viewer.update(PdfMessage::Edited(
            editing::Sent::plain(&viewer),
            Ok(edited),
        ));
        assert_eq!(viewer.markup[&0].annotations.len(), 1);
        let _ = viewer.update(PdfMessage::MarkupReady(0, Some(before)));
        let annotations = &viewer.markup[&0].annotations;
        assert_eq!(annotations.len(), 1, "the edited notes kept");
        assert_eq!(annotations[0].contents, "FINAL GRADE");
    }

    /// Review finding 6: two edits' replies arriving in reverse order leave
    /// the page, and its selectable text, as the later edit made it.
    #[test]
    fn edit_replies_in_reverse_leave_the_later_edit_shown() {
        use prev_pdf::annotation::{Annotation, Kind, new_id};
        use prev_pdf::worker::Edit;
        let (_dir, mut viewer) = navigation_pdf();
        let mut note = Annotation::new(
            new_id(),
            Kind::FreeText,
            Rect::new(40.0, 40.0, 450.0, 120.0),
        );
        note.contents = "FIRST GRADE".into();
        let first = flatten(block_on(
            viewer.handle.edit(0, Edit::Add(note.clone(), None)),
        ))
        .unwrap();
        note.contents = "FINAL GRADE".into();
        let last = flatten(block_on(viewer.handle.edit(0, Edit::Update(note, None)))).unwrap();
        for (order, reply) in [(2, last), (1, first)] {
            let task = viewer.update(PdfMessage::Edited(
                editing::Sent::numbered(&viewer, order),
                Ok(reply),
            ));
            drain_text(&mut viewer, task);
        }
        viewer.select_all();
        let selected = viewer.selected_text().unwrap_or_default();
        assert!(selected.contains("FINAL GRADE"), "selected: {selected:?}");
        assert_eq!(viewer.markup[&0].annotations[0].contents, "FINAL GRADE");
    }

    /// Review finding 6: a parse of a page from before an edit, arriving
    /// after it, does not put the page's earlier look and text back.
    #[test]
    fn a_late_parse_does_not_undo_an_edit() {
        use iced::futures::StreamExt;
        use prev_pdf::annotation::{Annotation, Kind, new_id};
        use prev_pdf::worker::Edit;
        let (_dir, mut viewer) = navigation_pdf();
        let old = viewer.ensure_display(2);
        let mut note = Annotation::new(
            new_id(),
            Kind::FreeText,
            Rect::new(40.0, 40.0, 450.0, 100.0),
        );
        note.contents = "FINAL GRADE".into();
        let edited = flatten(block_on(viewer.handle.edit(2, Edit::Add(note, None)))).unwrap();
        let fresh = Arc::clone(&edited.snapshot.as_ref().unwrap().display);
        let _ = viewer.update(PdfMessage::Edited(
            editing::Sent::numbered(&viewer, 1),
            Ok(edited),
        ));
        let mut stream = iced_runtime::task::into_stream(old).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let _ = viewer.update(message);
            }
        }
        assert!(
            Arc::ptr_eq(&viewer.displays[&2], &fresh),
            "the edited page stays"
        );
        let task = viewer.update(PdfMessage::GoTo {
            page: 2,
            point: None,
        });
        drain_text(&mut viewer, task);
        viewer.select_all();
        let selected = viewer.selected_text().unwrap_or_default();
        assert!(selected.contains("FINAL GRADE"), "selected: {selected:?}");
    }

    /// Review finding 12: a preview drawn before an edit, arriving after
    /// it, does not replace the edited page's thumbnail.
    #[test]
    fn a_preview_from_before_an_edit_is_not_kept() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let before = viewer.generation(0);
        let note = prev_pdf::annotation::Annotation::new(
            prev_pdf::annotation::new_id(),
            prev_pdf::annotation::Kind::FreeText,
            Rect::new(40.0, 40.0, 450.0, 100.0),
        );
        let edit = prev_pdf::worker::Edit::Add(note, None);
        let edited = flatten(block_on(viewer.handle.edit(0, edit))).unwrap();
        let _ = viewer.edited(editing::Sent::plain(&viewer), Ok(edited));
        let old = Handle::from_rgba(1, 1, vec![1; 4]);
        let _ = viewer.update(PdfMessage::PreviewReady(0, before, Some(old.clone())));
        assert!(
            viewer
                .previews
                .get(&0)
                .is_none_or(|kept| kept.id() != old.id())
        );
        let new = Handle::from_rgba(1, 1, vec![2; 4]);
        let _ = viewer.update(PdfMessage::PreviewReady(
            0,
            viewer.generation(0),
            Some(new.clone()),
        ));
        assert_eq!(viewer.previews[&0].id(), new.id());
    }

    /// Review finding 12: a tile no longer asked for that arrives anyway,
    /// as a cancelled tile drawn ahead after the scroll turned, is the
    /// first to go when memory runs short.
    #[test]
    fn a_tile_no_longer_asked_for_is_the_first_to_go() {
        let (_dir, mut viewer) = navigation_pdf();
        let key = TileKey {
            page: 0,
            generation: 0,
            scale: scale_key(viewer.render_scale()),
            x: 0,
            y: 0,
        };
        viewer.use_clock = 10;
        let pixels = Some((Handle::from_rgba(1, 1, vec![0; 4]), 4));
        let _ = viewer.update(PdfMessage::TileReady(key, Ticket::new(), pixels));
        assert_eq!(viewer.tiles[&key].2, 0);
    }

    /// A pinch whose fingers pause for 45 ms between small moves draws
    /// nothing at the zoom it passes through.
    #[test]
    fn a_short_pause_in_a_pinch_draws_nothing() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let anchor = (100.0, 100.0);
        let _ = viewer.update(PdfMessage::Zoom(Zoom::By {
            factor: 1.02,
            anchor,
        }));
        let (_, rested) = viewer.zooming.expect("a zoom moving");
        viewer.tiles_in_flight.clear();
        viewer.zooming = Some((Instant::now() - Duration::from_millis(45), rested));
        let _ = viewer.update(PdfMessage::ZoomStill);
        assert!(viewer.zooming.is_some(), "still waiting");
        assert!(viewer.tiles_in_flight.is_empty(), "nothing drawn");
    }

    /// A tile drawn ahead is the first to go when memory runs short, and
    /// none is drawn ahead once the window's tile memory is three quarters
    /// full.
    #[test]
    fn tiles_ahead_give_way_to_tiles_in_view() {
        let (_dir, mut viewer) = navigation_pdf();
        parsed(&mut viewer);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view));
        let key = *viewer.ahead_in_flight.iter().next().expect("tiles ahead");
        let handle = Handle::from_rgba(1, 1, vec![0; 4]);
        let ticket = viewer.tiles_in_flight[&key].0.clone();
        let _ = viewer.update(PdfMessage::TileReady(key, ticket, Some((handle, 4))));
        assert_eq!(viewer.tiles[&key].2, 0, "oldest of all");
        viewer.tile_bytes = super::super::tile_budget::per_window();
        let _ = viewer.update(PdfMessage::ScrollBy { dx: 0.0, dy: 1.0 });
        assert!(viewer.ahead_in_flight.is_empty());
        viewer.tile_bytes = 4;
    }

    #[test]
    fn deleting_a_page_removes_repeated_history_stops() {
        use iced::futures::StreamExt;
        let (_dir, mut viewer) = navigation_pdf();
        viewer.scroll_to(0.0, 125.0);
        let a = viewer.here().unwrap();
        let b = (1, a.1);
        let c = (2, a.1);
        // From C through B and C, then A through B back to this same A.
        viewer.back = vec![c, b, c, a, b];
        viewer.forward = vec![a, b];
        viewer.selected_pages.insert(1);
        let mut task = iced_runtime::task::into_stream(viewer.remove_pages()).unwrap();
        let Some(iced_runtime::Action::Output(removed)) = block_on(task.next()) else {
            panic!("missing page-edit result")
        };
        let _ = viewer.update(removed);
        assert_eq!(viewer.back, vec![(1, c.1)]);
        assert!(!viewer.can_go_forward());
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!(viewer.current, 1);
        assert!(viewer.back.is_empty(), "no duplicate stops after deletion");
        assert!(viewer.can_go_back(), "the beginning remains reachable");
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!((viewer.current, viewer.view.y), (0, 0.));
        assert!(!viewer.can_go_back());
    }

    #[test]
    fn back_and_forward_follow_jumps_and_restore_scroll_positions() {
        let (_dir, mut viewer) = navigation_pdf();
        let available = |v: &PdfViewer| (v.can_go_back(), v.can_go_forward());
        let jump = |page| PdfMessage::GoTo {
            page,
            point: Some(Point::new(0.0, 90.0)),
        };

        viewer.scroll_to(0.0, 125.0);
        let origin = viewer.view.y;
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, false));
        let _ = viewer.update(jump(1));
        let destination = viewer.view.y;
        assert!(destination > origin);
        assert_eq!(available(&viewer), (true, false));
        let _ = viewer.update(PdfMessage::Back);
        assert!((viewer.view.y - origin).abs() < 0.01);
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, true));
        let _ = viewer.update(PdfMessage::Forward);
        assert!((viewer.view.y - destination).abs() < 0.01);
        assert_eq!(available(&viewer), (true, false));
        let _ = viewer.update(PdfMessage::Back);
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, true));
        let _ = viewer.update(jump(2));
        assert_eq!(available(&viewer), (true, false));

        let _ = viewer.update(PdfMessage::Back);
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, true));
        viewer.remap(&[Some(0), Some(1)], &Default::default());
        viewer.info.page_sizes.truncate(2);
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, false));

        let point = Point::new(1.0, 75.0);
        viewer.current = 1;
        viewer.back = vec![(1, point), (0, point)];
        viewer.forward = vec![(0, point), (1, point)];
        viewer.remap(&[Some(1), None], &Default::default());
        assert_eq!(viewer.back, vec![(0, point)]);
        assert_eq!(viewer.forward, vec![(0, point)]);
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!(viewer.current, 0);
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, true));

        viewer.back = vec![(1, point)];
        viewer.forward.clear();
        viewer.remap(&[Some(0)], &Default::default());
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (true, false));
        let _ = viewer.update(PdfMessage::Back);
        assert_eq!((viewer.current, viewer.view.y), (0, 0.));
        assert!(viewer.back.is_empty());
        assert_eq!(available(&viewer), (false, true));
    }

    #[test]
    fn dragging_over_selected_text_starts_a_new_selection_without_drag_out_or_textbox() {
        use prev_pdf::geometry::Rect;
        use prev_pdf::text::{TextChar, TextLayout, TextLine};

        let (_dir, mut viewer) = navigation_pdf();
        let chars: Vec<TextChar> = "Hello world from grading"
            .chars()
            .enumerate()
            .map(|(i, character)| TextChar {
                character,
                quad: Rect::new(50.0 + i as f32 * 8.0, 100.0, 58.0 + i as f32 * 8.0, 114.0).into(),
            })
            .collect();
        viewer.texts.insert(
            0,
            std::sync::Arc::new(TextLayout {
                lines: vec![TextLine {
                    bounds: Rect::new(50.0, 100.0, 242.0, 114.0),
                    chars,
                }],
            }),
        );
        let to_doc = |viewer: &PdfViewer, px: f32, py: f32| {
            viewer.layout.to_document(0, Point::new(px, py)).unwrap()
        };

        // Select "Hello world".
        let (x0, y0) = to_doc(&viewer, 52.0, 107.0);
        let (x1, y1) = to_doc(&viewer, 140.0, 107.0);
        let _ = viewer.update(PdfMessage::Press {
            x: x0,
            y: y0,
            clicks: 1,
            link: None,
        });
        let _ = viewer.update(PdfMessage::Drag { x: x1, y: y1 });
        let _ = viewer.update(PdfMessage::Release { x: x1, y: y1 });
        assert_eq!(viewer.selected_text().as_deref(), Some("Hello world"));

        // Press inside the selected text and drag 20 px: must start a fresh
        // text selection, never emit DragOut and never create a FreeText box.
        let (dx0, dy0) = to_doc(&viewer, 98.0, 107.0);
        let (dx1, dy1) = to_doc(&viewer, 178.0, 107.0);
        let _ = viewer.update(PdfMessage::Press {
            x: dx0,
            y: dy0,
            clicks: 1,
            link: None,
        });
        let _ = viewer.update(PdfMessage::Drag { x: dx1, y: dy1 });
        let _ = viewer.update(PdfMessage::Release { x: dx1, y: dy1 });
        let requests = viewer.take_requests();
        assert!(
            !requests.iter().any(|r| matches!(r, Request::DragOut(_))),
            "dragging over selected text must not start a text drag-out: {requests:?}"
        );
        assert!(
            viewer.edit.text.is_none() && viewer.edits_sent == 0,
            "dragging over selected text must not create a FreeText box"
        );
        assert_eq!(viewer.selected_text().as_deref(), Some("world from"));

        // Explicit Area tool still drags out its chosen crop box cleanly.
        viewer.edit.tool = crate::pdf::markup::Tool::Area;
        viewer.edit.area = Some((0, Rect::new(40.0, 80.0, 200.0, 160.0)));
        let (ax0, ay0) = to_doc(&viewer, 100.0, 120.0);
        let (ax1, ay1) = to_doc(&viewer, 120.0, 120.0);
        let _ = viewer.update(PdfMessage::Press {
            x: ax0,
            y: ay0,
            clicks: 1,
            link: None,
        });
        let _ = viewer.update(PdfMessage::Drag { x: ax1, y: ay1 });
        let requests = viewer.take_requests();
        assert!(
            requests
                .iter()
                .any(|r| matches!(r, Request::DragOut(editing::Outgoing::Area(0, _)))),
            "Area tool should still drag out its chosen region"
        );
    }

    #[test]
    fn pen_stroke_keeps_pending_overlay_and_undo_uses_multi_gen_tile_fallback() {
        use crate::pdf::layout::visible_tiles;
        use crate::pdf::viewer::editing::EditMessage;

        let (_dir, mut viewer) = navigation_pdf();
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let _ = viewer.update(PdfMessage::ViewChanged(view));
        let page_area = viewer.layout.page_area(0).unwrap();
        let tile = visible_tiles(&page_area, &view, viewer.device_scale)[0];
        let base_key = viewer.tile_key(0, &tile);
        let handle = Handle::from_rgba(1, 1, vec![255, 255, 255, 255]);
        let _ = viewer.update(PdfMessage::TileReady(
            base_key,
            Ticket::new(),
            Some((handle.clone(), 4)),
        ));
        assert!(viewer.tile(&base_key).is_some());

        // Drawing and releasing a pen stroke must retain a pending vector overlay
        // until the edit is acknowledged and new page tiles arrive (zero flicker).
        viewer.edit.tool = crate::pdf::markup::Tool::Draw;
        let p0 = viewer.layout.to_document(0, Point::new(80.0, 100.0)).unwrap();
        let p1 = viewer.layout.to_document(0, Point::new(160.0, 140.0)).unwrap();
        let _ = viewer.update(PdfMessage::Press {
            x: p0.0,
            y: p0.1,
            clicks: 1,
            link: None,
        });
        let _ = viewer.update(PdfMessage::Drag { x: p1.0, y: p1.1 });
        let _ = viewer.update(PdfMessage::Release { x: p1.0, y: p1.1 });
        assert_eq!(
            viewer.pending_overlays(0).count(),
            1,
            "finished pen stroke must stay painted via pending overlay until tiles update"
        );

        // Simulate two rapid generation increments (e.g. rapid Cmd+Z undo burst)
        // before intermediate tiles render: `tile()` must still fall back to the
        // crisp cached generation-0 tile instead of flashing a blurry preview.
        *viewer.generations.entry(0).or_insert(0) += 3;
        let newer_key = TileKey {
            generation: viewer.generation(0),
            ..base_key
        };
        assert!(
            viewer.tile(&newer_key).is_some(),
            "rapid multi-step Undo must fall back to freshest pre-edit crisp tile"
        );

        // Undo must clear pending overlays immediately so stale marks never linger.
        let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
        assert_eq!(
            viewer.pending_overlays(0).count(),
            0,
            "Undo must clear pending overlays immediately"
        );
        assert!(viewer.edit.lift.is_none());

        // After a geometry change (e.g. Rotate), pre-rotation tiles must NOT be
        // reused across the geometry boundary.
        viewer.geometry_generations.insert(0, newer_key.generation);
        assert!(
            viewer.tile(&newer_key).is_none(),
            "tile fallback must never cross a geometry-changing edit boundary"
        );
    }

    #[test]
    fn a_worker_rejecting_undo_or_redo_keeps_the_history_cursor() {
        use crate::pdf::history::Change;
        use crate::pdf::viewer::editing::EditMessage;
        use iced::futures::{StreamExt, executor::block_on};
        let (_dir, mut viewer) = navigation_pdf();
        viewer.edit.history.record(Change::Field {
            page: 0,
            id: 99999,
            before: "B".into(),
            after: "A".into(),
        });
        for undo in [true, false] {
            if !undo {
                viewer.edit.history.undo().unwrap();
            }
            let command = if undo {
                EditMessage::Undo
            } else {
                EditMessage::Redo
            };
            let task = viewer.update(PdfMessage::Editing(command));
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            let Some(iced_runtime::Action::Output(msg @ PdfMessage::Edited(_, Err(_)))) =
                block_on(stream.next())
            else {
                panic!("expected missing widget error");
            };
            let _ = viewer.update(msg);
            assert_eq!(viewer.edit.history.can_undo(), undo);
            assert_eq!(viewer.edit.history.can_redo(), !undo);
        }
    }

    #[test]
    fn coalesced_erase_flushes_deferred_refresh_when_trailing_edit_errors() {
        use iced::futures::{StreamExt, executor::block_on};
        use prev_pdf::annotation::{Annotation, Kind};
        use prev_pdf::geometry::Rect;

        let (_dir, mut viewer) = navigation_pdf();
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let _ = viewer.update(PdfMessage::ViewChanged(view));

        // Add three ink strokes cleanly via the real worker.
        let add_and_drain = |viewer: &mut PdfViewer, id: &str, y: f32| {
            let mut ann = Annotation::new(
                id,
                Kind::Ink(vec![vec![Point::new(50.0, y), Point::new(150.0, y)]]),
                Rect::new(48.0, y - 4.0, 152.0, y + 4.0),
            );
            ann.style.line_width = 2.0;
            let task = viewer.add(0, ann, None, false);
            if let Some(mut stream) = iced_runtime::task::into_stream(task) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(msg) = action {
                        let _ = viewer.update(msg);
                    }
                }
            }
        };
        add_and_drain(&mut viewer, "stroke-a", 120.0);
        add_and_drain(&mut viewer, "stroke-b", 180.0);
        add_and_drain(&mut viewer, "stroke-c", 240.0);
        viewer.previews_requested.clear();

        let next_output = |task: iced::Task<PdfMessage>| {
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    return msg;
                }
            }
            panic!("expected output message from task")
        };

        // 1. Queue TWO removals on page 0 concurrently: first succeeds (deferred),
        //    second fails with a worker error -> deferred refresh MUST flush!
        let first_task = viewer.remove_annotation(0, "stroke-a");
        let second_task = viewer.remove_annotation(0, "nonexistent-stroke-id");
        let first_msg = next_output(first_task);
        let _ = viewer.update(first_msg);
        assert!(
            !viewer.previews_requested.contains_key(&0),
            "first edit should defer refresh while trailing edit on page 0 is still in flight"
        );
        let second_msg = next_output(second_task);
        let _ = viewer.update(second_msg);
        assert!(
            viewer.previews_requested.contains_key(&0),
            "trailing worker error must flush the deferred thumbnail/tile refresh for page 0"
        );

        // 2. Queue TWO removals and deliver their replies in REVERSE order:
        //    second arrives first (defers), stale first arrives second -> MUST flush!
        viewer.previews_requested.clear();
        let rev_a = viewer.remove_annotation(0, "stroke-b");
        let rev_b = viewer.remove_annotation(0, "stroke-c");
        let msg_a = next_output(rev_a);
        let msg_b = next_output(rev_b);
        let _ = viewer.update(msg_b);
        assert!(
            !viewer.previews_requested.contains_key(&0),
            "out-of-order newer reply defers while older edit on page 0 is still tracked"
        );
        let _ = viewer.update(msg_a);
        assert!(
            viewer.previews_requested.contains_key(&0),
            "stale out-of-order reply must flush the deferred thumbnail/tile refresh for page 0"
        );

        // After a partial success the reader can scroll before the
        // trailing failure arrives. The newly visible page has already
        // requested the right thumbnail. Preserve its receiver.
        add_and_drain(&mut viewer, "stroke-d", 180.0);
        viewer.previews_requested.clear();
        viewer.previews.clear();
        let first = viewer.remove_annotation(0, "stroke-d");
        let trailing = viewer.remove_annotation(0, "absent");
        let _ = viewer.update(next_output(first));
        assert!(!viewer.previews_requested.contains_key(&0));
        let display = Arc::clone(&viewer.displays[&0]);
        let request = viewer.request_preview(0, &display, AHEAD_PRIORITY - 4);
        let pending = viewer.previews_requested[&0].ticket.clone();
        let _ = viewer.update(next_output(trailing));
        assert!(viewer.previews_requested[&0].ticket.is(&pending));
        assert!(!pending.is_cancelled());
        let _ = viewer.update(next_output(request));
        assert!(viewer.previews.contains_key(&0));
        assert!(!viewer.previews_requested.contains_key(&0));
    }
}

#[cfg(test)]
mod wishlist_tests;

#[cfg(test)]
pub(super) mod find_tests;

#[cfg(test)]
mod zoom_tests;

#[cfg(test)]
mod mixed_widths_tests;

#[cfg(test)]
mod sol_followups_tests;

#[cfg(test)]
#[path = "paper/viewer_tests.rs"]
mod paper_viewer_tests;
