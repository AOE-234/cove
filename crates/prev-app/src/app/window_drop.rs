//! A whole Cove window, dragged by its top bar, or a tab pulled
//! out of one, dropped onto another Cove PDF window's pages as a file from
//! File Explorer is: the same cards come up (Add to This PDF, Open in New Tab, and
//! the top-left corner or Pages sidebar to go in between pages), and letting go
//! on one does what it says.
//!
//! So that it feels light and immediate, as a browser joining
//! its windows' tabs does:
//!
//! - Nothing waits. Over another window's tab bar a gap opens at once where
//!   the tabs will land, the dragged window turning into its tab there;
//!   over a PDF's pages the cards fade in at once; over a Markdown, photo
//!   or drawing window's page one Open in New Tab card does.
//! - Any window joins, whatever its tabs: all of them come along, in
//!   order, the one it showed still shown.
//! - A visible Pages gap is an immediate copy destination.
//!   Everywhere else, letting go does something only on what the
//!   pointer has settled on: the tab bar for a moment (`SETTLE_ROW`, its
//!   tab firming from faint to solid), a card by resting on it a little
//!   longer (`SETTLE_CARD` within `STILL`, the card filling with the accent
//!   until lit). A window only moved past or slowly across, or let go
//!   before that, is only moved, and Esc takes
//!   everything away for the rest of the drag.
//!
//! Open in New Tab and the tab bar move the documents, as joining a tab row
//! does. Add to This PDF and a gap among the pages copy one document's
//! pages in: a PDF's pages with every edit accepted in it, read from Cove's
//! own copy (nothing is written to its file), and a photo's or drawing's
//! file only when that file holds everything its window shows. They go in
//! as a dropped file's do, one Ctrl+Z undoing them, and the dragged window
//! glides back to where it started.

use std::time::{Duration, Instant};

use iced::{Point, Rectangle, Size};

use super::*;
use prev::pdf::window::{CardLook, DropTarget, Fade, WindowCards};
use tab_move::Under;

/// How long the pointer stays over another window's tab bar before letting
/// go there joins it: long enough that a window flung past is only moved,
/// short enough to feel immediate.
pub(super) const SETTLE_ROW: Duration = Duration::from_millis(150);
/// How long the pointer stays on a card (or a gap among the pages) before
/// letting go there does what it says: the card fills with the accent
/// meanwhile, and is lit once it would.
pub const SETTLE_CARD: Duration = Duration::from_millis(240);
pub(super) const SETTLE_OPEN: Duration = Duration::from_millis(160);
/// How far the pointer may wander while resting on a card: a window
/// carried slowly across one never counts as resting there.
const STILL: f32 = 6.0;
/// A top-bar drag starts within this height of the window's top, below
/// the band where its top edge is pulled to resize it.
const TOP_BAR: std::ops::Range<f32> = 6.0..60.0;
/// How far in from its left a tab coming in by its window's top bar is
/// held.
const TAB_GRAB: f32 = 40.0;
/// A window over a tab bar turns into its tab there.
const INTO_TAB: f64 = 0.0;
/// How large the picture flying into a tab bar starts, as a share of the
/// window, when a card is let go on.
const FROM_CARD: f32 = 0.35;

/// What is dragged, and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    /// A tab pulled out of its row; its window stays where it is.
    Tab,
    /// A window moved by its top bar from `home`, `size` large.
    TopBar { home: Option<Point>, size: Size },
}

/// What the pointer is over, in the window `target`'s own coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Over {
    Start(window::Id),
    Edge(window::Id, paired::Edge),
    Rails(window::Id),
    Vacant(paired::Ticket),
    /// A PDF's pages.
    Pages(window::Id, Point),
    /// A Markdown, photo or drawing window's page.
    Join(window::Id, Point),
    /// A tab bar.
    Row(window::Id, Point),
}

impl Over {
    fn target(self) -> window::Id {
        match self {
            Over::Vacant(ticket) => ticket.window,
            Over::Start(id) | Over::Edge(id, _) | Over::Rails(id) => id,
            Over::Pages(id, _) | Over::Join(id, _) | Over::Row(id, _) => id,
        }
    }
}

/// What letting go would choose, once the pointer has settled on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Start(window::Id),
    Edge(window::Id, paired::Edge),
    Vacant(paired::Ticket),
    Row(window::Id),
    Card(window::Id, DropTarget),
    Join(window::Id),
}

impl Spot {
    /// How long the pointer must stay on it.
    pub fn settle(self, edge_delay: settings::EdgeSplitDelay) -> Option<Duration> {
        Some(match self {
            Spot::Row(_) => SETTLE_ROW,
            Spot::Start(_) | Spot::Vacant(_) => SETTLE_OPEN,
            Spot::Edge(..) => return edge_delay.duration(),
            Spot::Join(_) | Spot::Card(_, DropTarget::OpenInNewTab) => SETTLE_OPEN,
            Spot::Card(_, DropTarget::PagesGap(_)) => Duration::ZERO,
            Spot::Card(..) => SETTLE_CARD,
        })
    }

    /// Whether the pointer must rest on it, not just stay over it: the
    /// cards add pages or take the window in, so passing slowly over one is
    /// not a choice; the tab bar follows the pointer, as Safari's does.
    fn needs_rest(self) -> bool {
        if matches!(self, Spot::Edge(..)) {
            return false;
        }
        !matches!(self, Spot::Row(_) | Spot::Card(_, DropTarget::PagesGap(_)))
    }
}

/// What may be dropped on another window's pages.
#[derive(Debug, Clone, PartialEq)]
pub enum Offer {
    /// A PDF: both cards.
    Pdf,
    /// A photo or drawing whose file holds all its window shows: only
    /// Add to This PDF, from that file.
    File(PathBuf),
}

/// The Open in New Tab card over a Markdown, photo or drawing window's page
///, as the app draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JoinCard {
    pub window: window::Id,
    pub tabs: usize,
    pub look: CardLook,
}

/// A window drag under way.
#[derive(Debug, Clone)]
pub struct WindowDrop {
    pub source: window::Id,
    /// The document its window shows.
    pub doc: DocId,
    /// Every document it brings, in their order: one for a tab, all of a
    /// window's moved by its top bar.
    pub docs: Vec<DocId>,
    pub origin: Origin,
    /// The pointer, in screen points.
    pub pointer: Point,
    /// What the pointer is over now.
    pub over: Option<Over>,
    /// The window whose cards (or tab bar gap) are up.
    pub armed: Option<window::Id>,
    /// What letting go would choose, and since when the pointer has been
    /// on it.
    pub spot: Option<(Spot, Instant)>,
    /// Where the pointer was when it last came to rest on `spot`.
    pub rest: Point,
    /// Whether the pointer has settled on it: until it has, letting go
    /// only moves the window.
    pub chosen: bool,
    /// Esc pressed: nothing comes up again until it is let go.
    pub cancelled: bool,
    /// How strongly the window moved by its top bar was last asked to
    /// show, and when.
    pub shown: f64,
    pub shown_since: Instant,
    /// A picture of it was asked for, to fly into a tab bar.
    pub pictured: bool,
    /// This drag, among all drags: a picture taken for an earlier one,
    /// arriving late, is not this one's.
    pub serial: u64,
    /// The windows this drag has shown anything in, and the dragged one:
    /// only these are redrawn with each of its frames.
    pub touched: std::collections::BTreeSet<window::Id>,
    /// Frames in a row a carried tab's button has read up with no
    /// let-go from its tab row.
    pub up_frames: u8,
}

impl WindowDrop {
    /// A drag of `docs`, `doc` the one showing, out of `source`, with the
    /// pointer at `pointer` and nothing chosen yet.
    fn new(
        source: window::Id,
        doc: DocId,
        docs: Vec<DocId>,
        origin: Origin,
        pointer: Point,
    ) -> Self {
        Self {
            source,
            doc,
            docs,
            origin,
            pointer,
            over: None,
            armed: None,
            spot: None,
            rest: pointer,
            chosen: false,
            cancelled: false,
            shown: 1.0,
            shown_since: Instant::now(),
            pictured: false,
            serial: next_serial(),
            touched: std::collections::BTreeSet::from([source]),
            up_frames: 0,
        }
    }
}

/// The next drag's number.
fn next_serial() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

mod commit;
mod overlay;
mod targeting;

/// Whether `fade` is taking something away.
fn fade_is_out(fade: Fade) -> bool {
    fade.at(Instant::now() + Duration::from_secs(1)) < 0.5
}

/// How a window drag ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// The documents moved into the other window.
    Moved,
    /// Its pages were copied in.
    Copied,
}

fn tick(serial: u64) -> Task<Message> {
    window_motion::next_tick(Some(serial))
}

#[cfg(headless)]
thread_local! {
    /// The pointer and button as a test sets them.
    pub static TEST_POINTER: std::cell::Cell<Option<Point>> = const { std::cell::Cell::new(None) };
    pub static TEST_BUTTON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The button carrying a tab, when a test says.
    pub static TEST_TAB_BUTTON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Windows a test puts out of sight: behind another app's window,
    /// minimized, or on another desktop.
    pub static TEST_HIDDEN: std::cell::RefCell<Vec<window::Id>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether the button carrying a tab is down. Tests say so
/// with [`TEST_TAB_BUTTON`]; one that does not is holding it.
fn tab_button_down() -> bool {
    #[cfg(headless)]
    {
        TEST_TAB_BUTTON.get().unwrap_or(true)
    }
    #[cfg(not(headless))]
    {
        button_down()
    }
}

/// Where the pointer is on the screen now.
fn pointer_now() -> Option<Point> {
    #[cfg(headless)]
    {
        TEST_POINTER.get()
    }
    #[cfg(not(headless))]
    {
        prev::drag_preview_system::pointer().map(|(x, y)| Point::new(x as f32, y as f32))
    }
}

/// Whether the left mouse button is down now.
fn button_down() -> bool {
    #[cfg(headless)]
    {
        TEST_BUTTON.get()
    }
    #[cfg(not(headless))]
    {
        prev::drag_preview_system::left_button_down()
    }
}
