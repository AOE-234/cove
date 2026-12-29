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
    ADD_TITLE, JOIN_HINT, JOIN_LINE, JOIN_LINES, JOIN_TITLE, JOIN_TITLES, NEW_WINDOW_HINT,
    NEW_WINDOW_LINE, NEW_WINDOW_TITLE, drop_card_bounds, join_card, join_card_bounds, join_overlay,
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

    /// Open all the tabs without offering insertion.
    pub fn opens(tabs: usize) -> Self {
        Self {
            blocked: None,
            add: false,
            tabs,
        }
    }
}

/// An opacity going from `from` to `to`
/// over `seconds` from `start`, easing out as AppKit's own fades do. It is
/// read when drawn, so it moves on every frame without the view being
/// built again; at once with Reduce Motion.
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

/// The user on the drop cards in a narrow window: "very ugly please
/// fix this". Each line of the cards and the hint stays on one line: the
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
pub(super) const PAGES_NOT_MOVED: &str =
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

    fn same_viewer(&self, viewer: &PdfViewer) -> bool {
        self.viewer.is(&viewer.alive)
    }

    /// A reload or a closed view cancels the ticket, and ends the order too.
    pub(super) fn still_in(&self, viewer: &PdfViewer) -> bool {
        !self.viewer.is_cancelled() && self.map == viewer.page_map()
    }
}

/// A file can finish decoding after a zoom, a page move or a reload.
#[derive(Debug, Clone)]
pub struct ImageDrop {
    pub(super) order: PageOrder,
    pub(super) page: usize,
    pub(super) point: prev_pdf::geometry::Point,
    arrival: crate::pdf::arrivals::Arrival,
}

impl ImageDrop {
    pub(super) fn on(viewer: &PdfViewer, page: usize, point: prev_pdf::geometry::Point) -> Self {
        Self {
            order: PageOrder::of(viewer),
            page,
            point,
            arrival: viewer.edit.history.arrival(),
        }
    }

    pub(super) fn into_arrival(self) -> crate::pdf::arrivals::Arrival {
        self.arrival
    }
}

/// Where a drop was let go. A picture that comes only as its address is
/// fetched first, and the pages can scroll or change before it arrives.
#[derive(Debug, Clone)]
pub struct DropPlace {
    x: f32,
    y: f32,
    /// The nearest place on a page, once a document shows.
    nearest: Option<ImageDrop>,
    on_page: bool,
    /// Whether the markup bar was open, so that a picture marks the page.
    marks: bool,
}

impl DropPlace {
    /// Let go where no document shows yet, so nothing can go on its pages.
    pub fn off_pages(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            nearest: None,
            on_page: false,
            marks: false,
        }
    }

    pub fn point(&self) -> (f32, f32) {
        (self.x, self.y)
    }

    /// This place, moved down and right for the `nth` of several drops.
    pub fn beside(&self, nth: usize) -> Self {
        let by = 18. * nth as f32;
        let mut place = self.clone();
        (place.x, place.y) = (place.x + by, place.y + by);
        if let Some(on) = &mut place.nearest {
            (on.point.x, on.point.y) = (on.point.x + by, on.point.y + by);
        }
        place
    }
}

/// A checked PDF written to a file that a file manager can copy.
#[derive(Debug, Clone)]
pub struct PagesDragFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
    /// The order the dragged page numbers were taken in.
    pub(super) order: PageOrder,
    pub(super) ticket: u64,
}

/// An area of a page, packed for a drag. Packing takes longer than the drawing
/// for a large one, so it is done there.
#[derive(Debug, Clone)]
pub struct AreaPicture {
    pub(super) png: Vec<u8>,
    pub(super) icon: Option<drag::Icon>,
}

impl AreaPicture {
    pub(super) fn pack(area: &Bitmap) -> Option<Self> {
        Some(Self {
            png: drag::png(area)?,
            icon: drag::icon(area.width, area.height, &area.pixels),
        })
    }
}

/// Where Paste was pressed. The clipboard is read in the background, and
/// another page can be in view, or the pages can change, before it has been.
#[derive(Debug, Clone)]
pub struct PastePlace {
    pub(super) mark: ImageDrop,
    pub(super) gap: usize,
}

/// Where a copied picture would go while a menu still asks what to do with it.
/// Unlike an [`ImageDrop`] it is not on its way, so no save or close waits.
#[derive(Debug, Clone)]
pub struct MenuPlace {
    order: PageOrder,
    page: usize,
    point: prev_pdf::geometry::Point,
}

impl MenuPlace {
    pub(super) fn on(viewer: &PdfViewer, page: usize, point: prev_pdf::geometry::Point) -> Self {
        Self {
            order: PageOrder::of(viewer),
            page,
            point,
        }
    }
}

#[cfg(test)]
#[path = "drag_tests.rs"]
mod tests;

impl PdfWindow {
    /// Paste was chosen in the menu: from now on the picture is on its way.
    pub fn paste_chosen(&self, place: MenuPlace) -> Option<PastePlace> {
        let viewer = self.viewer()?;
        let MenuPlace { order, page, point } = place;
        Some(PastePlace {
            mark: ImageDrop {
                order,
                ..ImageDrop::on(viewer, page, point)
            },
            gap: viewer.insertion_point(),
        })
    }

    /// The button came up, in whichever window. A drag out still being
    /// prepared must not start from a later press.
    pub fn pointer_released(&mut self) {
        self.drag_ticket += 1;
    }

    fn drag_holds_pointer(&self, ticket: u64) -> bool {
        ticket == self.drag_ticket && crate::ui::reading::left_mouse_button_down()
    }

    /// Pages another Cove PDF is putting in. They stay here, and this window
    /// open, until [`Self::pages_arrived`] says how that went.
    pub fn pages_leaving(&mut self) -> Option<OutgoingPages> {
        let leaving = self.outgoing_pages.take().filter(|pages| !pages.handled)?;
        self.pages_leaving += 1;
        Some(leaving)
    }

    pub fn pages_arrived(&mut self, pages: OutgoingPages, arrived: bool) -> Task<Message> {
        self.pages_leaving -= 1;
        if arrived {
            self.remove_moved(pages)
        } else {
            Task::none()
        }
    }

    /// A drag this window started ended. Pages moved to another app are
    /// removed here.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        match self.outgoing_pages.take() {
            Some(pages) if action == Some(Action::Move) && !pages.handled => {
                self.remove_moved(pages)
            }
            Some(_) | None => Task::none(),
        }
    }

    fn remove_moved(&mut self, outgoing: OutgoingPages) -> Task<Message> {
        if self.page_commands_wait() || !self.viewer().is_some_and(|v| outgoing.order.still_in(v)) {
            self.notice = Some(PAGES_KEPT.into());
            return Task::none();
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &mut self.state else {
            return commit;
        };
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        Task::batch([commit, self.viewer_task(task)])
    }
}
