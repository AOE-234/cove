//! Drag and drop in a document window: drops of pages, images, text and
//! files where they land, and drags of pages, selected text and areas out
//! to other windows and apps.

mod canvas_drop;
mod overlay;
mod sidebar_drag;
mod sidebar_stamp;

#[cfg(test)]
use overlay::DropCard;
pub use overlay::{
    JOIN_HINT, JOIN_LINE, JOIN_LINES, JOIN_TITLE, JOIN_TITLES, NEW_WINDOW_HINT, NEW_WINDOW_LINE,
    NEW_WINDOW_TITLE, drop_card_bounds, join_card, join_card_bounds, join_overlay,
    new_window_overlay,
};
pub use sidebar_stamp::SidebarStamp;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::Task;
use prev_pdf::engine::Bitmap;

use super::{Message, PdfWindow, State};
use crate::bg::spawn;
use crate::drag::{self, Action, Dropped};
use crate::pdf::viewer::editing::{EditMessage, Outgoing};
use crate::pdf::viewer::{PdfMessage, PdfViewer};
use crate::ui::reading::{cards::card_paint, measure as line_width};

/// Which card of the Two-Card Drop Overlay is currently targeted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasDropCard {
    OpenInNewTab,
    AddToThisPdf,
}

/// Drop target resolved synchronously when a drag is released, so async file
/// decoding never loses track of which card or thumbnail gap the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    Default,
    Cancel,
    OpenInNewTab,
    AddToThisPdf,
    PagesGap(usize),
}

/// Active file drag hovering over the PDF canvas, driving the two-card drop overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasDropHover {
    pub card: Option<CanvasDropCard>,
    pub file_count: usize,
    pub page_count: Option<usize>,
}

/// The cards a Cove window, or a tab pulled out of one, brings up
/// over a PDF's pages: Add to This PDF for one PDF or a saved photo, and
/// Open in New Tab for as many tabs as it brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCards {
    pub add: bool,
    pub blocked: Option<&'static str>,
    pub tabs: usize,
}

impl WindowCards {
    /// One PDF: both cards.
    pub const BOTH: Self = Self {
        blocked: None,
        add: true,
        tabs: 1,
    };
    /// Dragged pages only offer insertion.
    pub const ADD_ONLY: Self = Self {
        blocked: None,
        add: true,
        tabs: 0,
    };

    pub(super) fn files(count: usize) -> Self {
        Self {
            blocked: None,
            add: true,
            tabs: count,
        }
    }

    /// Open all the tabs without offering insertion.
    pub fn opens(tabs: usize) -> Self {
        Self {
            blocked: None,
            add: false,
            tabs,
        }
    }
}

/// An opacity going from `from` to `to` over `seconds` from
/// `start`, easing out. It is read when drawn, so it moves on every frame
/// without the view being built again; at once with Windows' animation
/// effects off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    start: std::time::Instant,
    from: f32,
    to: f32,
    seconds: f32,
}

impl Fade {
    /// How long cards take to come up, and to go.
    pub const IN: f32 = 0.10;
    pub const OUT: f32 = 0.08;

    pub fn new(start: std::time::Instant, from: f32, to: f32, seconds: f32) -> Self {
        Self {
            start,
            from,
            to,
            seconds,
        }
    }

    /// Fully shown, with nothing to animate.
    pub fn shown() -> Self {
        Self::new(std::time::Instant::now(), 1.0, 1.0, 0.0)
    }

    /// The opacity at `now`.
    pub fn at(&self, now: std::time::Instant) -> f32 {
        if self.seconds <= 0.0 || crate::ui::motion::reduced() {
            return self.to;
        }
        self.from + (self.to - self.from) * crate::ui::motion::eased(self.start, now, self.seconds)
    }

    /// The opacity now, and less of it where what is drawn steps aside for
    /// a split spot ([`crate::ui::aside`]).
    pub fn now(&self) -> f32 {
        self.at(std::time::Instant::now()) * crate::ui::aside::share()
    }

    /// Whether it fades out.
    pub fn going(&self) -> bool {
        self.to <= 0.0
    }

    /// When it is done.
    pub fn until(&self) -> std::time::Instant {
        self.start + std::time::Duration::from_secs_f32(self.seconds.max(0.0))
    }
}

/// How a drop card is drawn: `lit` once letting go there does
/// what it says; until then `fill` (0 to 1) shows how far the pointer has
/// come to rest on it, the accent coming up in its edge and fill; `fade`
/// is the whole card's opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardLook {
    pub lit: bool,
    pub fill: f32,
    pub fade: Fade,
}

/// Width of the left window edge that auto-opens the Pages thumbnail sidebar
/// during a file/page drag so users can drop directly between specific pages.
pub const PAGES_REVEAL_WIDTH: f32 = 56.0;
/// Top/bottom edge band inside the thumbnails viewport that auto-scrolls the
/// page list smoothly while dragging a file over it.
const THUMB_DRAG_SCROLL_ZONE: f32 = 56.0;
const THUMB_DRAG_SCROLL_MIN_STEP: f32 = 2.5;
const THUMB_DRAG_SCROLL_INITIAL_STEP: f32 = 14.0;
const THUMB_DRAG_SCROLL_MAX_STEP: f32 = 64.0;
const THUMB_DRAG_RAMP_SECONDS: f32 = 1.2;
const THUMB_DRAG_STEP_SECONDS: f32 = 0.016;

pub(super) struct EdgeHold {
    start: Instant,
    last: Instant,
}

/// The overlay keeps this much of the canvas clear on each side.
const DROP_SIDE_ROOM: f32 = 52.0;

/// Each line of the cards and the hint stays on one line: the
/// first of `choices`, longest first, that fits `room` at `size` in `font`,
/// or else the last, shortest one. A normal window shows the full wording.
pub(super) fn fitting_line(choices: &[String], size: f32, font: iced::Font, room: f32) -> String {
    choices
        .iter()
        .find(|line| line_width(line, size, font) <= room)
        .or(choices.last())
        .cloned()
        .unwrap_or_default()
}

/// The narrowest a side-by-side drop card gets. A canvas too narrow for two
/// of them stacks the cards instead.
const DROP_CARD_MIN: f32 = 156.0;
/// The gap between the two side-by-side cards.
const DROP_CARD_GAP: f32 = 16.0;

/// Whether `canvas` is too narrow for the two drop cards side by
/// side, as in Cove's smallest window with the sidebar open. They then
/// stack as two short rows, Add to This PDF on top.
pub fn drop_cards_stacked(canvas: iced::Rectangle) -> bool {
    canvas.width < 2.0 * (DROP_SIDE_ROOM + DROP_CARD_MIN) + DROP_CARD_GAP
}

/// The order of the pages changed while some were dragged to another PDF.
const PAGES_KEPT: &str =
    "The pages were copied, not moved, because this PDF’s pages changed during the drag.";
/// The same, for a drag that stayed in this document.
const PAGES_NOT_MOVED: &str =
    "The pages were not moved, because this PDF’s pages changed during the drag. Try again.";

/// Pages being dragged out of a view of this document, until the drag ends.
#[derive(Debug, Clone)]
pub struct OutgoingPages {
    pages: Vec<usize>,
    order: PageOrder,
    /// Dropped back on this document, which moved or copied them itself.
    handled: bool,
}

/// The page order that page numbers were taken in. Another view of the same
/// document can change it during a drag, and the numbers then name other pages.
#[derive(Debug, Clone)]
pub(super) struct PageOrder {
    viewer: prev_pdf::worker::Ticket,
    map: u64,
}

impl PageOrder {
    pub(super) fn of(viewer: &PdfViewer) -> Self {
        Self {
            viewer: viewer.alive.clone(),
            map: viewer.page_map(),
        }
    }

    /// A reload or a closed view cancels the ticket, and ends the order too.
    fn still_in(&self, viewer: &PdfViewer) -> bool {
        !self.viewer.is_cancelled() && self.map == viewer.page_map()
    }
}

/// The spot on a page a picture file was dropped on. The view can move and
/// zoom while the file is read; the spot stays.
#[derive(Debug, Clone)]
pub struct Landing {
    order: PageOrder,
    page: usize,
    point: prev_pdf::geometry::Point,
}

impl Landing {
    fn at(viewer: &PdfViewer, (x, y): (f32, f32)) -> Option<Self> {
        let (page, point) = viewer.layout.hit(x, y)?;
        Some(Self {
            order: PageOrder::of(viewer),
            page,
            point,
        })
    }

    /// Where the spot is now, in document space.
    fn now_in(&self, viewer: &PdfViewer) -> Option<(f32, f32)> {
        self.order
            .still_in(viewer)
            .then(|| viewer.layout.to_document(self.page, self.point))?
    }
}

/// A checked PDF written to a file that File Explorer can copy.
#[derive(Debug, Clone)]
pub struct PagesDragFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
    /// The order the dragged page numbers were taken in.
    pub(super) order: PageOrder,
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;
