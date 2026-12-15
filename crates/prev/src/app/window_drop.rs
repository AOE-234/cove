//! Wish 172: a whole Cove window, dragged by its top bar, or a tab pulled
//! out of one, dropped onto another Cove PDF window's pages as a file from
//! Finder is: the same cards come up (Add to This PDF, Open in New Tab, and
//! the top-left corner or Pages sidebar to go in between pages), and letting go
//! on one does what it says.
//!
//! Wish 186, the reader, after trying it: "it is so finicky dragging and waiting
//! and the transitions and just everything about it are bad. please fix
//! these. it should nice and apple like when done please." So, as Safari
//! and Finder join windows' tabs:
//!
//! - Nothing waits. Over another window's tab bar a gap opens at once where
//!   the tabs will land, the dragged window turning into its tab there;
//!   over a PDF's pages the cards fade in at once; over a Markdown, photo
//!   or drawing window's page one Open in New Tab card does.
//! - Any window joins, whatever its tabs: all of them come along, in
//!   order, the one it showed still shown.
//! - A visible Pages gap is an immediate copy destination (wish 233).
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
//! as a dropped file's do, one ⌘Z undoing them, and the dragged window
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
pub(super) const SETTLE_CARD: Duration = Duration::from_millis(240);
pub(super) const SETTLE_OPEN: Duration = Duration::from_millis(160);
/// How far the pointer may wander while resting on a card: a window
/// carried slowly across one never counts as resting there.
const STILL: f32 = 6.0;
/// How often a window drag looks at the pointer: every frame at 120 Hz, so
/// what it brings up follows smoothly.
const TICK: Duration = window_motion::FRAME;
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
pub(super) enum Origin {
    /// A tab pulled out of its row; its window stays where it is.
    Tab,
    /// A window moved by its top bar from `home`, `size` large.
    TopBar { home: Option<Point>, size: Size },
}

/// What the pointer is over, in the window `target`'s own coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Over {
    #[cfg(target_os = "macos")]
    Edge(window::Id, paired::Edge),
    #[cfg(target_os = "macos")]
    Rails(window::Id),
    #[cfg(target_os = "macos")]
    Vacant(paired::Ticket),
    /// A PDF's pages.
    Pages(window::Id, Point),
    /// A Markdown, photo or drawing window's page (wish 186).
    Join(window::Id, Point),
    /// A tab bar.
    Row(window::Id, Point),
}

impl Over {
    fn target(self) -> window::Id {
        match self {
            #[cfg(target_os = "macos")]
            Over::Vacant(ticket) => ticket.window,
            #[cfg(target_os = "macos")]
            Over::Edge(id, _) | Over::Rails(id) => id,
            Over::Pages(id, _) | Over::Join(id, _) | Over::Row(id, _) => id,
        }
    }
}

/// What letting go would choose, once the pointer has settled on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Spot {
    #[cfg(target_os = "macos")]
    Edge(window::Id, paired::Edge),
    #[cfg(target_os = "macos")]
    Vacant(paired::Ticket),
    Row(window::Id),
    Card(window::Id, DropTarget),
    Join(window::Id),
}

impl Spot {
    /// How long the pointer must stay on it.
    pub(super) fn settle(self, edge_delay: settings::EdgeSplitDelay) -> Option<Duration> {
        #[cfg(not(target_os = "macos"))]
        let _ = edge_delay;
        Some(match self {
            Spot::Row(_) => SETTLE_ROW,
            #[cfg(target_os = "macos")]
            Spot::Vacant(_) => SETTLE_OPEN,
            #[cfg(target_os = "macos")]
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
        #[cfg(target_os = "macos")]
        if matches!(self, Spot::Edge(..)) {
            return false;
        }
        !matches!(self, Spot::Row(_) | Spot::Card(_, DropTarget::PagesGap(_)))
    }
}

/// What may be dropped on another window's pages.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Offer {
    /// A PDF: both cards.
    Pdf,
    /// A photo or drawing whose file holds all its window shows: only
    /// Add to This PDF, from that file.
    File(PathBuf),
}

/// The Open in New Tab card over a Markdown, photo or drawing window's page
/// (wish 186), as the app draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct JoinCard {
    pub window: window::Id,
    pub tabs: usize,
    pub look: CardLook,
}

/// A window drag under way.
#[derive(Debug, Clone)]
pub(crate) struct WindowDrop {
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
    /// arriving late, is not this one's (wish 191).
    pub serial: u64,
    /// The windows this drag has shown anything in, and the dragged one:
    /// only these are redrawn with each of its frames (wish 191).
    pub touched: std::collections::BTreeSet<window::Id>,
    /// Frames in a row a carried tab's button has read up with no
    /// let-go from its tab row (wish 204).
    pub up_frames: u8,
}

/// The next drag's number (wish 191).
fn next_serial() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Prev {
    /// Window `id` moved (`before` was its corner): pressed in its top bar,
    /// it is being dragged by the bar; watch where it goes.
    pub(super) fn window_moved(&mut self, id: window::Id, before: Option<Point>) -> Task<Message> {
        if !button_down() {
            return Task::none();
        }
        if let Some(drop) = &self.window_drop {
            return match drop.origin {
                Origin::TopBar { .. } if drop.source == id => {
                    pointer_now().map_or_else(Task::none, |point| self.update_drop_targets(point))
                }
                _ => Task::none(),
            };
        }
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let (Some(corner), Some(pointer)) = (window.position, pointer_now()) else {
            return Task::none();
        };
        // Held by the top bar, not an edge being resized.
        let held = Point::new(pointer.x - corner.x, pointer.y - corner.y);
        if window.fullscreen
            || window.kind == Kind::Single
            || !matches!(window.active_tab().content, Content::Document(_))
            || !TOP_BAR.contains(&held.y)
            || !(0.0..window.size.width).contains(&held.x)
            || self.window_busy(id)
        {
            return Task::none();
        }
        let doc = window.active_tab().id;
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        if !docs.iter().all(|&doc| self.can_move_tab(doc)) {
            return Task::none();
        }
        self.window_drop = Some(WindowDrop {
            source: id,
            doc,
            docs,
            origin: Origin::TopBar {
                home: before,
                size: window.size,
            },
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
            touched: std::collections::BTreeSet::from([id]),
            up_frames: 0,
        });
        Task::batch([
            tick(self.window_drop.as_ref().unwrap().serial),
            self.update_drop_targets(pointer),
        ])
    }

    /// Tab `doc` of window `id`, pulled out of its row, is over `screen`,
    /// or no longer (`None`), or over a tab row that takes it (`row`).
    pub(super) fn tab_drop_moved(
        &mut self,
        id: window::Id,
        doc: DocId,
        screen: Option<Point>,
        row: bool,
    ) -> Task<Message> {
        let Some(screen) = screen else {
            return self.end_window_drop();
        };
        let start = match self.window_drop.as_mut() {
            Some(drop) if drop.doc == doc && drop.source == id => {
                drop.pointer = screen;
                false
            }
            Some(_) => return Task::none(),
            None => {
                self.window_drop = Some(WindowDrop {
                    source: id,
                    doc,
                    docs: vec![doc],
                    origin: Origin::Tab,
                    pointer: screen,
                    over: None,
                    armed: None,
                    spot: None,
                    rest: screen,
                    chosen: false,
                    cancelled: false,
                    shown: 1.0,
                    shown_since: Instant::now(),
                    pictured: false,
                    serial: next_serial(),
                    touched: std::collections::BTreeSet::from([id]),
                    up_frames: 0,
                });
                true
            }
        };
        // Re-evaluate on each pointer move as well as each timer frame. A
        // rapid exit and re-entry must restart the hold, even within a frame.
        let serial = self.window_drop.as_ref().unwrap().serial;
        let update = if row {
            self.window_drop.as_mut().unwrap().over = None;
            self.disarm()
        } else {
            self.update_drop_targets(screen)
        };
        Task::batch([update, if start { tick(serial) } else { Task::none() }])
    }

    /// The window drag looks at the pointer again.
    pub(super) fn window_drop_tick(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        if !self.windows.contains_key(&drop.source)
            || drop
                .docs
                .iter()
                .any(|&doc| self.locate(doc).map(|(owner, _)| owner) != Some(drop.source))
        {
            return self.end_window_drop();
        }
        let pointer = match drop.origin {
            Origin::TopBar { size, .. } => {
                if !button_down() {
                    return self.window_dropped();
                }
                // A window resized while held is not being moved.
                if self.windows[&drop.source].size != size {
                    return self.end_window_drop();
                }
                pointer_now().unwrap_or(drop.pointer)
            }
            // Its row says where it is carried, and when it is let go or
            // taken back (wish 164). Wish 204: a let-go its row never hears
            // (the Mac can hand a release elsewhere) would leave the tab and
            // its picture hanging under a still pointer; with the button up
            // two frames running and no let-go, it lands where the pointer
            // is, as a let-go there would.
            Origin::Tab => {
                let up = !tab_button_down();
                if let Some(drop) = self.window_drop.as_mut() {
                    drop.up_frames = if up {
                        drop.up_frames.saturating_add(1)
                    } else {
                        0
                    };
                    if drop.up_frames >= 2 {
                        return self.tab_let_go_unheard();
                    }
                }
                drop.pointer
            }
        };
        // The picture following a carried tab fades on smoothly (wish 186).
        #[cfg(target_os = "macos")]
        prev::drag_preview_macos::step_preview();
        let mut tasks = vec![
            tick(drop.serial),
            self.motion_frame(),
            self.update_drop_targets(pointer),
            self.fade_dragged(),
        ];
        // Wish 191: the picture to fly into a tab bar is taken as soon as
        // the dragged window overlaps another Cove window, before any tab
        // bar is reached, so its taking never holds up a frame there.
        if let Some(drop) = self.window_drop.clone()
            && matches!(drop.origin, Origin::TopBar { .. })
            && !drop.pictured
            && self.overlaps_another(&drop)
        {
            tasks.push(self.take_picture(&drop));
        }
        // Only the dragged window and the windows this drag showed anything
        // in are redrawn with this frame, not every Cove window (wish 191).
        let card = self.join_card.map(|card| card.window);
        if let Some(drop) = self.window_drop.as_mut() {
            drop.touched.insert(drop.source);
            drop.touched.extend(drop.over.map(Over::target));
            drop.touched.extend(drop.armed);
            drop.touched.extend(card);
            drop.touched.extend(self.new_window_card);
            prev_frame_timing::scope_redraw(drop.touched.iter().copied());
        }
        Task::batch(tasks)
    }

    fn update_drop_targets(&mut self, pointer: Point) -> Task<Message> {
        let Some(drop) = &self.window_drop else {
            return Task::none();
        };
        let over = (!drop.cancelled)
            .then(|| self.drop_over(drop, pointer))
            .flatten();
        let previous = drop.armed;
        let leave = if previous.is_some() && previous != over.map(Over::target) {
            self.disarm()
        } else {
            Task::none()
        };
        let spot = over.and_then(|over| self.spot_at(over));
        let now = match spot {
            #[cfg(target_os = "macos")]
            Some(Spot::Edge(..)) => paired::edge_now(),
            _ => Instant::now(),
        };
        window_motion::trace(format_args!("tick over {over:?} spot {spot:?}"));
        let drop = self.window_drop.as_mut().unwrap();
        drop.pointer = pointer;
        drop.over = over;
        drop.armed = over.map(Over::target);
        let wandered = spot.is_some_and(Spot::needs_rest) && pointer.distance(drop.rest) > STILL;
        if drop.spot.map(|(spot, _)| spot) != spot || wandered {
            drop.spot = spot.map(|spot| (spot, now));
            drop.rest = pointer;
        }
        let timer = drop.spot.and_then(|(spot, since)| {
            spot.settle(self.settings.edge_split_delay)
                .map(|delay| (now.saturating_duration_since(since), delay))
        });
        // Compare durations exactly. Rounding a fraction to 1.0 a frame
        // early must not enable a drop that the release path will reject.
        drop.chosen = timer.is_some_and(|(elapsed, delay)| elapsed >= delay);
        let settle = match timer {
            Some(_) if drop.chosen => 1.,
            Some((elapsed, delay)) => elapsed.as_secs_f32() / delay.as_secs_f32(),
            None => 0.,
        };
        match over {
            Some(over) => Task::batch([leave, self.show_drop(over, settle)]),
            None => leave,
        }
    }

    /// Whether the window moved by its top bar overlaps another Cove
    /// window now.
    fn overlaps_another(&self, drop: &WindowDrop) -> bool {
        let Some(dragged) = self.dragged_rect(drop) else {
            return false;
        };
        self.windows.iter().any(|(&id, window)| {
            id != drop.source
                && window.position.is_some_and(|corner| {
                    dragged
                        .intersection(&Rectangle::new(corner, window.size))
                        .is_some_and(|both| both.width > 1.0 && both.height > 1.0)
                })
        })
    }

    /// Wish 204: the tab carried by drag `self.window_drop`, whose let-go
    /// its row never heard, lands where the pointer is now.
    fn tab_let_go_unheard(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let Some(window) = self.windows.get(&drop.source) else {
            return self.end_window_drop();
        };
        let Some(from) = window.strip.take_pulled(drop.doc) else {
            // The row ended it itself.
            return self.end_window_drop();
        };
        let pointer = pointer_now().unwrap_or(drop.pointer);
        let corner = window.position.unwrap_or(Point::ORIGIN);
        let to = Point::new(pointer.x - corner.x, pointer.y - corner.y);
        self.drag_tab_out(drop.source, drop.doc, from, to)
    }

    /// What window drag `drop` is over at `pointer`: another Cove window's
    /// pages or page that would take it, or (moved by its top bar) a tab
    /// row that would.
    fn drop_over(&self, drop: &WindowDrop, pointer: Point) -> Option<Over> {
        let source = &self.windows[&drop.source];
        let (target, local) = match drop.origin {
            // The window under the dragged one.
            Origin::TopBar { .. } => self.window_beneath(pointer, drop.source)?,
            Origin::Tab => match self.window_under(pointer, drop.source, source.kind) {
                Under::Own => {
                    let corner = source.position?;
                    let local = pointer - iced::Vector::new(corner.x, corner.y);
                    if !self.own_thumbnail_target(drop.source, drop.doc, local) {
                        return None;
                    }
                    (drop.source, local)
                }
                Under::Other(id, local) => (id, local),
                Under::Takes(..) | Under::Busy | Under::Nothing => return None,
            },
        };
        if self.window_busy(target) {
            return None;
        }
        let window = &self.windows[&target];
        #[cfg(target_os = "macos")]
        if let Some(ticket) = window.vacant_at(local) {
            return self
                .tab(drop.doc)
                .is_some_and(Tab::can_share_pane)
                .then_some(Over::Vacant(ticket));
        }
        let shows_document = matches!(window.active_tab().content, Content::Document(_));
        if window.strip.contains(local) {
            let joins = matches!(drop.origin, Origin::TopBar { .. })
                && window.kind == source.kind
                && shows_document;
            return joins.then_some(Over::Row(target, local));
        }
        let mut fallback = None;
        #[cfg(target_os = "macos")]
        // Wish 276: any window splits, however many tabs it has: the
        // document it shows takes the side and the rest come along as tabs.
        if self.settings.edge_split_delay.duration().is_some()
            && target != drop.source
            && self.tab(drop.doc).is_some_and(Tab::can_share_pane)
            && let Some(area) = window.split_area(false)
        {
            if let Some(edge) = window.split_edge(local, false) {
                return Some(Over::Edge(target, edge));
            }
            if area.contains(local) {
                fallback = Some(Over::Rails(target));
            }
        }
        if let Some(pdf) = self.pdf_shown_in(target) {
            let Some(cards) = self.cards_for(drop) else { return fallback };
            let over_pages =
                pdf.is_over_pages(local.x, local.y) || pdf.drops_on_pages(local.x, local.y);
            // The left edge opens the Pages sidebar, as for a dragged file.
            let left_edge = cards.add
                && local.x <= pdf_window::PAGES_REVEAL_WIDTH
                && local.y >= 54.0
                && local.y <= window.size.height;
            return (over_pages || left_edge).then_some(Over::Pages(target, local));
        }
        // Wish 186: a Markdown, photo or drawing window's page takes the
        // tabs of another such window.
        let (top, area) = self.page_area(target)?;
        let joins = window.kind == Kind::Viewer
            && source.kind == Kind::Viewer
            && shows_document
            && local.y >= top
            && local.y <= top + area.height;
        joins.then_some(Over::Join(target, local)).or(fallback)
    }

    /// The receiver must be visible and distinct from the carried tab.
    /// Never insert a document into itself or into a hidden neighbour.
    pub(super) fn own_thumbnail_target(&self, id: window::Id, doc: DocId, at: Point) -> bool {
        self.active(id).is_some_and(|shown| shown != doc)
            && self.locate(doc).is_some_and(|(owner, _)| owner == id)
            && self.can_move_tab(doc)
            && !self.window_busy(id)
            && self
                .pdf_shown_in(id)
                .is_some_and(|p| p.drops_on_pages(at.x, at.y))
            && matches!(self.drop_offer(doc), Some(Offer::Pdf))
    }

    /// The cards window drag `drop` brings up over a PDF's pages: Add to
    /// This PDF for one PDF or saved photo, Open in New Tab for PDFs, as
    /// many as it brings (wish 186).
    fn cards_for(&self, drop: &WindowDrop) -> Option<WindowCards> {
        let source = self.windows.get(&drop.source)?;
        let add = drop.docs.len() == 1 && self.drop_offer(drop.doc).is_some();
        let tabs = if source.kind == Kind::Reading {
            drop.docs.len()
        } else {
            0
        };
        (add || tabs > 0).then_some(WindowCards { add, tabs })
    }

    /// Window `id`'s page below its tab row: how far down it starts, and
    /// how large it is.
    pub(super) fn page_area(&self, id: window::Id) -> Option<(f32, Size)> {
        let window = self.windows.get(&id)?;
        let top = window
            .strip
            .bounds
            .get()
            .map_or(window.title_bar.max(0.0), |row| row.y + row.height);
        Some((
            top,
            Size::new(window.size.width, (window.size.height - top).max(0.0)),
        ))
    }

    /// What letting go at `over` would choose.
    fn spot_at(&self, over: Over) -> Option<Spot> {
        match over {
            #[cfg(target_os = "macos")]
            Over::Vacant(ticket) => Some(Spot::Vacant(ticket)),
            #[cfg(target_os = "macos")]
            Over::Edge(id, edge) => Some(Spot::Edge(id, edge)),
            #[cfg(target_os = "macos")]
            Over::Rails(_) => None,
            Over::Row(id, _) => Some(Spot::Row(id)),
            Over::Pages(id, local) => {
                let pdf = self.pdf_shown_in(id)?;
                pdf.window_drop_spot(local.x, local.y)
                    .map(|target| Spot::Card(id, target))
            }
            Over::Join(id, local) => {
                let card = self.windows.get(&id)?.card_bounds();
                card.contains(local).then_some(Spot::Join(id))
            }
        }
    }

    /// The front Cove window other than `skip` at `screen`, and the point
    /// in it.
    fn window_beneath(&self, screen: Point, skip: window::Id) -> Option<(window::Id, Point)> {
        self.focus_order
            .iter()
            .rev()
            .chain(self.windows.keys())
            .copied()
            .filter(|&id| id != skip)
            .find_map(|id| {
                let window = self.windows.get(&id)?;
                let corner = window.position?;
                (!window.fullscreen
                    && window.native_open
                    && Rectangle::new(corner, window.size).contains(screen)
                    && self.shown_at_pointer(id, skip))
                .then(|| (id, Point::new(screen.x - corner.x, screen.y - corner.y)))
            })
    }

    /// Whether window `id` is what the screen shows under the pointer, with
    /// only the dragged window `skip` above it: not covered by another
    /// app's window, not minimized, and on this desktop. Cove's own list
    /// knows none of that, and a window the reader cannot see must never take
    /// pages.
    pub(super) fn shown_at_pointer(&self, id: window::Id, skip: window::Id) -> bool {
        #[cfg(test)]
        {
            let _ = skip;
            !TEST_HIDDEN.with(|hidden| hidden.borrow().contains(&id))
        }
        #[cfg(all(not(test), target_os = "macos"))]
        {
            let surface = |id| self.windows.get(&id).and_then(|window| window.surface);
            surface(id).is_some_and(|target| {
                prev::drag_preview_macos::shown_at_pointer(target, surface(skip))
            })
        }
        #[cfg(all(not(test), not(target_os = "macos")))]
        {
            let _ = (id, skip);
            true
        }
    }

    /// What document `doc` offers another window's pages.
    pub(super) fn drop_offer(&self, doc: DocId) -> Option<Offer> {
        let Content::Document(document) = &self.tab(doc)?.content else {
            return None;
        };
        if document
            .pdf
            .as_ref()
            .is_some_and(|pdf| pdf.viewer().is_some())
        {
            return Some(Offer::Pdf);
        }
        let images = document.images.as_ref()?;
        // Only a file that holds everything the window shows.
        if images.save_state() != SaveState::Saved {
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            let status = images.share_status();
            if status.edited != status.saved || status.draft || status.stale {
                return None;
            }
        }
        Some(Offer::File(images.current_path().to_path_buf()))
    }

    /// The PDF window `id` shows, if it shows one.
    fn pdf_shown_in(&self, id: window::Id) -> Option<&PdfWindow> {
        let window = self.windows.get(&id)?;
        if window.kind != Kind::Reading {
            return None;
        }
        match &window.active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) if pdf.viewer().is_some() => {
                Some(pdf)
            }
            _ => None,
        }
    }

    /// Shows window `over`'s cards, or its tab row's gap, under the
    /// pointer, the one under it `settle` of the way to chosen.
    fn show_drop(&mut self, over: Over, settle: f32) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let target = over.target();
        let chosen = drop.chosen;
        match over {
            #[cfg(target_os = "macos")]
            Over::Edge(_, edge) => {
                // Keep the centre cards visible, with no card selected.
                let at = edge.bounds().center();
                if self.pdf_shown_in(target).is_some() && self.cards_for(&drop).is_some() {
                    self.show_drop(Over::Pages(target, at), 0.)
                } else if self.windows[&target].kind == Kind::Viewer
                    && self.windows[&drop.source].kind == Kind::Viewer
                {
                    self.show_drop(Over::Join(target, at), 0.)
                } else {
                    self.clear_cards(target)
                }
            }
            #[cfg(target_os = "macos")]
            Over::Rails(_) | Over::Vacant(_) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                self.clear_cards(target)
            }
            Over::Pages(_, local) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                let Some(cards) = self.cards_for(&drop) else {
                    return Task::none();
                };
                let Some(doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
                    return Task::none();
                };
                #[cfg(target_os = "macos")]
                let rail = (self.settings.edge_split_delay.duration().is_some()
                    && self.tab(drop.doc).is_some_and(Tab::can_share_pane))
                    .then(|| self.windows[&target].split_targets(false))
                    .flatten().map(|edges| edges[0].bounds());
                #[cfg(not(target_os = "macos"))]
                let rail = None;
                let Some(pdf) = self.pdf_mut(doc) else {
                    return Task::none();
                };
                let hover = pdf
                    .window_drag_with_rails(Some((local.x, local.y)), cards, chosen, settle, rail)
                    .map(move |message| Message::Pdf(doc, message));
                if cards.add
                    && let Some(gap) = pdf.sidebar_drop_gap()
                    && let Some(drag) = self.window_drop.as_mut()
                {
                    drag.over = Some(over);
                    drag.chosen = true;
                    drag.spot = Some((
                        Spot::Card(target, DropTarget::PagesGap(gap)),
                        Instant::now(),
                    ));
                }
                hover
            }
            Over::Join(..) => {
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(None);
                }
                let on_card = matches!(drop.spot, Some((Spot::Join(id), _)) if id == target);
                let now = Instant::now();
                // It fades in, or back in from where it was fading out.
                let fade = match self.join_card {
                    Some(card) if card.window == target && !fade_is_out(card.look.fade) => {
                        card.look.fade
                    }
                    Some(card) if card.window == target => {
                        Fade::new(now, card.look.fade.at(now), 1.0, Fade::IN)
                    }
                    _ => Fade::new(now, 0.0, 1.0, Fade::IN),
                };
                self.join_card = Some(JoinCard {
                    window: target,
                    tabs: drop.docs.len(),
                    look: CardLook {
                        lit: on_card && chosen,
                        fill: if on_card { settle } else { 0.0 },
                        fade,
                    },
                });
                Task::none()
            }
            Over::Row(_, local) => {
                let task = self.clear_cards(target);
                let name = self
                    .tab(drop.doc)
                    .map(|tab| tab.content.title())
                    .unwrap_or_default();
                // Every tab the window brings waits in the gap, in the order
                // they land, the first under the pointer (wish 191).
                let group = if drop.docs.len() > 1 {
                    drop.docs
                        .iter()
                        .map(|&doc| {
                            let name = self
                                .tab(doc)
                                .map(|tab| tab.content.title())
                                .unwrap_or_default();
                            (doc, name)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                if let Some(window) = self.windows.get(&target) {
                    window.strip.set_incoming(Some(tabs::Incoming {
                        doc: drop.doc,
                        name,
                        left: local.x - TAB_GRAB,
                        settled: chosen,
                        group,
                    }));
                }
                task
            }
        }
    }

    /// The cards (and any tab row gap) the drag brought up go, fading out.
    fn disarm(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.as_mut() else {
            return Task::none();
        };
        let Some(target) = drop.armed.take() else {
            return Task::none();
        };
        drop.spot = None;
        drop.chosen = false;
        let clear = self.clear_cards(target);
        if let Some(window) = self.windows.get(&target) {
            window.strip.set_incoming(None);
        }
        self.join_card_leaves(target);
        let fade = self.fade_dragged();
        Task::batch([clear, fade])
    }

    fn clear_cards(&mut self, target: window::Id) -> Task<Message> {
        self.join_card_leaves(target);
        let Some(doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
            return Task::none();
        };
        let Some(pdf) = self.pdf_mut(doc) else {
            return Task::none();
        };
        pdf.window_drag_over(None, WindowCards::BOTH, false, 0.0)
            .map(move |message| Message::Pdf(doc, message))
    }

    /// The join card over window `target`, if up, fades out (wish 186).
    fn join_card_leaves(&mut self, target: window::Id) {
        if let Some(card) = self.join_card.as_mut().filter(|card| card.window == target)
            && !fade_is_out(card.look.fade)
        {
            let now = Instant::now();
            card.look.fade = Fade::new(now, card.look.fade.at(now), 0.0, Fade::OUT);
            card.look.lit = false;
            card.look.fill = 0.;
        }
    }

    /// What is dragged shows as the drag says (wish 186): a window over a
    /// tab bar turns into its tab there; over cards it is a faint ghost, so
    /// they show through it; anywhere else it shows fully. Each change
    /// fades smoothly.
    fn fade_dragged(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        match drop.origin {
            Origin::Tab => {
                // Over its own window's page the card there fades it too
                // (wish 184).
                #[cfg(target_os = "macos")]
                prev::drag_preview_macos::set_faded(
                    drop.armed.is_some() || self.new_window_card.is_some(),
                );
                Task::none()
            }
            // A window whose tabs all joined another is gone.
            Origin::TopBar { .. } if !self.windows.contains_key(&drop.source) => Task::none(),
            Origin::TopBar { .. } => {
                let shown = match (drop.armed, drop.over) {
                    (Some(_), Some(Over::Row(..))) => INTO_TAB,
                    (Some(_), Some(_)) => prev::drag_preview_macos::FADED,
                    _ => 1.0,
                };
                if (shown - drop.shown).abs() < 0.001 {
                    return Task::none();
                }
                let into_tab = shown == INTO_TAB;
                let out_of_tab = drop.shown == INTO_TAB;
                if let Some(drop) = self.window_drop.as_mut() {
                    drop.shown = shown;
                    drop.shown_since = Instant::now();
                }
                // The first time anything comes up, a picture of the window
                // is taken, for it to fly into the tab bar later.
                let picture = if into_tab || out_of_tab {
                    self.fly_with_tab(&drop, into_tab)
                } else if !drop.pictured && shown < 1.0 {
                    self.take_picture(&drop)
                } else {
                    Task::none()
                };
                let fade =
                    self.fade_window_to(drop.source, shown, prev::drag_preview_macos::FADE_SECONDS);
                Task::batch([fade, picture])
            }
        }
    }

    /// A picture of the window moved by its top bar shrinks into the tab
    /// it becomes (`into`), or grows back out of it (wish 186), as Safari's
    /// windows do. The first time, the picture is taken first.
    fn fly_with_tab(&mut self, drop: &WindowDrop, into: bool) -> Task<Message> {
        if !drop.pictured {
            return self.take_picture(drop);
        }
        self.fly_picture(drop, into)
    }

    /// Takes a picture of the window moved by its top bar, once a drag.
    fn take_picture(&mut self, drop: &WindowDrop) -> Task<Message> {
        if let Some(drop) = self.window_drop.as_mut() {
            drop.pictured = true;
        }
        let (source, serial) = (drop.source, drop.serial);
        window::screenshot(source).map(move |shot| Message::WindowDropShot(source, serial, shot))
    }

    /// The picture of the dragged window flies between the window and the
    /// tab it becomes, if it is ready.
    fn fly_picture(&mut self, drop: &WindowDrop, into: bool) -> Task<Message> {
        let (Some(window_rect), Some(tab_rect)) = (self.dragged_rect(drop), self.tab_rect(drop))
        else {
            return Task::none();
        };
        let (from, to) = if into {
            (window_rect, tab_rect)
        } else {
            (tab_rect, window_rect)
        };
        let alpha = if into {
            (Self::fading_from(drop), 0.0)
        } else {
            (0.9, 0.0)
        };
        self.fly(drop.source, from, to, alpha)
    }

    /// Flies window `source`'s picture from `from` to `to`, its opacity
    /// going as `alpha` says, a step each frame, and lands it once there.
    fn fly(
        &mut self,
        source: window::Id,
        from: Rectangle,
        to: Rectangle,
        alpha: (f64, f64),
    ) -> Task<Message> {
        let Some((pictured, picture)) = self.window_drop_picture.as_ref() else {
            return Task::none();
        };
        if *pictured != source {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        {
            let flight = prev::drag_preview_macos::fly(
                &picture.rgba,
                (picture.width, picture.height),
                (
                    f64::from(from.x),
                    f64::from(from.y),
                    f64::from(from.width),
                    f64::from(from.height),
                ),
                alpha.0,
            );
            let Some(flight) = flight else {
                return Task::none();
            };
            self.start_motion(window_motion::Motion {
                mover: window_motion::Mover::Flight(flight),
                alpha,
                rect: Some((from, to)),
                start: Instant::now(),
                seconds: prev::drag_preview_macos::FLIGHT_SECONDS,
                instant: self.motion_off(),
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (picture, from, to, alpha);
            Task::none()
        }
    }

    /// The screenshot of the window moved by its top bar, for its picture.
    pub(super) fn window_drop_shot(
        &mut self,
        source: window::Id,
        serial: u64,
        shot: window::Screenshot,
    ) -> Task<Message> {
        prev_frame_timing::scope_redraw([]);
        let Some(size) = self.windows.get(&source).map(|window| window.size) else {
            return Task::none();
        };
        let scale = (520.0 / size.width.max(1.0)).min(1.0);
        let frame = drag_preview::PreviewFrame {
            size: Size::new(size.width * scale, size.height * scale),
            scale,
            anchor: iced::Vector::ZERO,
            cut: None,
        };
        let edge = [128, 128, 128, 96];
        Task::perform(
            prev::image::editor::spawn(move || {
                drag_preview::thumbnail(
                    &shot.rgba,
                    shot.size.width,
                    shot.size.height,
                    shot.scale_factor,
                    frame,
                    edge,
                )
            }),
            move |picture| Message::WindowDropPicture(source, serial, picture.ok().flatten()),
        )
    }

    /// The picture of the window moved by its top bar is ready: if it is
    /// over a tab bar still, it flies into its tab now.
    pub(super) fn window_drop_picture(
        &mut self,
        source: window::Id,
        serial: u64,
        picture: Option<drag_preview::Thumbnail>,
    ) -> Task<Message> {
        prev_frame_timing::scope_redraw([]);
        // Only for the drag that asked for it: one arriving after its drag
        // ended is dropped, so the next drag never flies an old picture
        // (wish 191).
        let Some(drop) = self
            .window_drop
            .clone()
            .filter(|drop| drop.source == source && drop.serial == serial)
        else {
            return Task::none();
        };
        let Some(picture) = picture else {
            return Task::none();
        };
        self.window_drop_picture = Some((source, picture));
        if drop.shown == INTO_TAB {
            return self.fly_picture(&drop, true);
        }
        Task::none()
    }

    /// How strongly the window shows now, as it fades into its tab: the
    /// picture flying into the tab starts there, so nothing pops.
    fn fading_from(drop: &WindowDrop) -> f64 {
        let faded =
            drop.shown_since.elapsed().as_secs_f64() / prev::drag_preview_macos::FADE_SECONDS;
        (1.0 - faded).clamp(0.35, 1.0)
    }

    /// Where the window being dragged is on the screen.
    fn dragged_rect(&self, drop: &WindowDrop) -> Option<Rectangle> {
        let window = self.windows.get(&drop.source)?;
        let corner = match drop.origin {
            Origin::TopBar { .. } => window.position?,
            Origin::Tab => return None,
        };
        Some(Rectangle::new(corner, window.size))
    }

    /// Where the tab the dragged window becomes is drawn on the screen, in
    /// the tab bar it is over.
    fn tab_rect(&self, drop: &WindowDrop) -> Option<Rectangle> {
        let Some(Over::Row(target, local)) = drop.over else {
            return None;
        };
        let window = self.windows.get(&target)?;
        let corner = window.position?;
        let row = window.strip.bounds.get()?;
        let pill = window
            .strip
            .drawn(drop.doc)
            .map(|pill| pill + iced::Vector::new(row.x, row.y))
            .unwrap_or_else(|| {
                Rectangle::new(
                    Point::new(local.x - TAB_GRAB, row.y + 4.0),
                    Size::new(160.0, 28.0),
                )
            });
        Some(pill + iced::Vector::new(corner.x, corner.y))
    }

    /// Where window `target`'s new tabs end up: the end of its tab bar, on
    /// the screen.
    fn row_end(&self, target: window::Id) -> Option<Rectangle> {
        let window = self.windows.get(&target)?;
        let corner = window.position?;
        let row = window.strip.bounds.get().unwrap_or_else(|| {
            Rectangle::new(Point::new(0.0, 54.0), Size::new(window.size.width, 32.0))
        });
        let width = 160.0_f32.min(row.width / 2.0);
        Some(Rectangle::new(
            Point::new(
                corner.x + row.x + row.width - width - 40.0,
                corner.y + row.y + 4.0,
            ),
            Size::new(width, 28.0),
        ))
    }

    /// Esc: the cards go, and come up no more in this drag, which ends as
    /// a plain move.
    pub(super) fn cancel_window_drop(&mut self) -> Task<Message> {
        if let Some(drop) = self.window_drop.as_mut() {
            drop.cancelled = true;
            drop.over = None;
        }
        self.disarm()
    }

    /// The window drag ends with nothing dropped: whatever it brought up
    /// goes, and the window moved by its top bar shows fully again.
    pub(super) fn end_window_drop(&mut self) -> Task<Message> {
        let task = self.disarm();
        self.window_drop_picture = None;
        let restore = match self.window_drop.take() {
            #[cfg(target_os = "macos")]
            Some(drop) if matches!(drop.origin, Origin::Tab) => {
                if let Some(window) = self.windows.get_mut(&drop.source)
                    && window
                        .file_split
                        .is_some_and(|hold| hold.tab == Some(drop.doc))
                {
                    window.file_split = None;
                }
                Task::none()
            }
            Some(drop)
                if matches!(drop.origin, Origin::TopBar { .. })
                    && drop.shown < 1.0
                    && self.windows.contains_key(&drop.source) =>
            {
                self.fade_window_to(drop.source, 1.0, prev::drag_preview_macos::FADE_SECONDS)
            }
            _ => Task::none(),
        };
        // Anything still moving goes on with frames of its own.
        let going = self.keep_motion_going();
        Task::batch([task, restore, going])
    }

    /// The window moved by its top bar was let go.
    fn window_dropped(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let Origin::TopBar { home, .. } = drop.origin else {
            return self.end_window_drop();
        };
        let (task, dropped) = self.drop_where_armed(&drop, pointer_now());
        let mut tasks = vec![task];
        match dropped {
            // Its pages were copied: it glides back where it started, as a
            // drag that ends in another app does, and shows fully again.
            Some(Dropped::Copied) => {
                if let Some(home) = home {
                    if let Some(drop) = self.window_drop.as_mut() {
                        drop.shown = 1.0;
                    }
                    let from = self
                        .windows
                        .get(&drop.source)
                        .and_then(|window| window.position)
                        .unwrap_or(home);
                    tasks.push(self.glide_window_to(
                        drop.source,
                        from,
                        home,
                        prev::drag_preview_macos::FLIGHT_SECONDS,
                    ));
                }
            }
            // Its tabs joined another window: it is gone, or (if some tab
            // could not move after all) shows fully again where let go.
            Some(Dropped::Moved) | None => {}
        }
        tasks.push(self.end_window_drop());
        Task::batch(tasks)
    }

    /// A tab released over an overlay stays put on a miss. Return `true`
    /// when the overlay consumed the release.
    pub(super) fn tab_dropped(
        &mut self,
        doc: DocId,
        screen: Option<Point>,
    ) -> (Task<Message>, bool) {
        let Some(drop) = self.window_drop.clone().filter(|drop| drop.doc == doc) else {
            return (Task::none(), false);
        };
        let (task, dropped) = self.drop_where_armed(&drop, screen);
        let end = self.end_window_drop();
        // A missed card or an unfinished hold consumed the drag too.
        // Falling through would detach the tab into an unrelated window.
        let consumed = drop.cancelled || drop.over.is_some();
        (Task::batch([task, end]), dropped.is_some() || consumed)
    }

    /// A cached hover cannot establish where the button came up.
    fn drop_where_armed(
        &mut self,
        drop: &WindowDrop,
        screen: Option<Point>,
    ) -> (Task<Message>, Option<Dropped>) {
        let over = screen.and_then(|screen| self.drop_over(drop, screen));
        let (Some(armed), Some(over)) = (drop.armed, over) else {
            return (Task::none(), None);
        };
        let chosen = match drop.spot {
            #[cfg(target_os = "macos")]
            Some((spot @ Spot::Edge(..), since)) => drop.chosen && spot
                .settle(self.settings.edge_split_delay)
                .is_some_and(|wait| paired::edge_now() >= since + wait),
            _ => drop.chosen,
        };
        if drop.cancelled
            || !chosen
            || armed != over.target()
            || self.window_busy(armed)
            || !drop.docs.iter().all(|&doc| self.can_move_tab(doc))
        {
            return (Task::none(), None);
        }
        // A stationary pointer can see a new gap before the next window
        // tick. Require the line that is shown now, in the same receiver.
        let Some((previous, _)) = drop.spot else {
            return (Task::none(), None);
        };
        let confirmed = match self.spot_at(over) {
            Some(Spot::Card(id, DropTarget::PagesGap(gap))) => {
                matches!(previous, Spot::Card(window, DropTarget::PagesGap(_)) if window == id)
                    && self.pdf_shown_in(id).and_then(PdfWindow::sidebar_drop_gap) == Some(gap)
            }
            Some(spot) => spot == previous,
            None => false,
        };
        if !confirmed {
            return (Task::none(), None);
        }
        match over {
            #[cfg(target_os = "macos")]
            Over::Rails(_) => (Task::none(), None),
            #[cfg(target_os = "macos")]
            Over::Edge(target, edge) => {
                let kind = |id| self.windows.get(&id).map(|window| window.kind);
                let same_kind = kind(drop.source) == kind(target);
                let task = self.open_on_side(target, edge, paired::Choice::Tab(drop.doc));
                let moved = self.locate(drop.doc).is_some_and(|(id, _)| id == target);
                if !moved {
                    return (task, None);
                }
                // Wish 276: the window's other tabs come along, in order,
                // behind the split, as a window joining a tab bar's do; a
                // window of another kind keeps them, shown where let go.
                let rest = drop
                    .docs
                    .iter()
                    .copied()
                    .filter(|&d| same_kind && d != drop.doc)
                    .map(|d| self.move_tab(d, tab_move::Destination::Companion(target)))
                    .collect::<Vec<_>>();
                (
                    Task::batch(std::iter::once(task).chain(rest)),
                    Some(Dropped::Moved),
                )
            }
            #[cfg(target_os = "macos")]
            Over::Vacant(ticket) => {
                let dock = self.fill_pane(ticket, drop.doc);
                if self.locate(drop.doc).map(|p| p.0) != Some(ticket.window) {
                    return (dock, None);
                }
                let rest = drop
                    .docs
                    .iter()
                    .copied()
                    .filter(|&d| d != drop.doc)
                    .map(|d| self.move_tab(d, tab_move::Destination::Companion(ticket.window)));
                (
                    Task::batch(std::iter::once(dock).chain(rest)),
                    Some(Dropped::Moved),
                )
            }
            Over::Row(target, _) => {
                let window = &self.windows[&target];
                let index = window
                    .strip
                    .landing()
                    .filter(|_| window.strip.incoming() == Some(drop.doc));
                window.strip.set_incoming(None);
                let task = self.join_tabs(drop, target, index);
                // The tabs slide into place from where the tab was shown.
                if let Some(window) = self.windows.get(&target) {
                    window.strip.arrive_with(drop.doc, &drop.docs);
                }
                (task, Some(Dropped::Moved))
            }
            Over::Join(target, _) => {
                let flight = self.fly_into_row(drop, target);
                (
                    Task::batch([flight, self.join_tabs(drop, target, None)]),
                    Some(Dropped::Moved),
                )
            }
            Over::Pages(target, local) => {
                let Some(target_doc) = self.windows.get(&target).map(|w| w.active_tab().id) else {
                    return (Task::none(), None);
                };
                let Some(choice) = self
                    .pdf_mut(target_doc)
                    .and_then(|pdf| pdf.window_drop_target(local.x, local.y))
                else {
                    return (Task::none(), None);
                };
                self.drop_on_pages(drop, target, target_doc, choice, local)
            }
        }
    }

    /// Every tab `drop` brings joins window `target`, in order, at place
    /// `index` among its tabs or last; the one its window showed is shown.
    fn join_tabs(
        &mut self,
        drop: &WindowDrop,
        target: window::Id,
        index: Option<usize>,
    ) -> Task<Message> {
        let mut tasks = Vec::new();
        for (step, &doc) in drop.docs.iter().enumerate() {
            tasks.push(self.move_tab(
                doc,
                tab_move::Destination::Window(target, index.map(|at| at + step)),
            ));
        }
        if self.active(target) != Some(drop.doc) {
            tasks.push(self.select(target, drop.doc));
        }
        Task::batch(tasks)
    }

    /// The dragged window, small, flies from under the pointer into window
    /// `target`'s tab bar, where its tabs go (wish 186).
    fn fly_into_row(&mut self, drop: &WindowDrop, target: window::Id) -> Task<Message> {
        let Some(to) = self.row_end(target) else {
            return Task::none();
        };
        match drop.origin {
            Origin::Tab => {
                #[cfg(target_os = "macos")]
                if let Some((flight, (x, y, width, height), alpha)) =
                    prev::drag_preview_macos::preview_to_flight()
                {
                    let from = Rectangle::new(
                        Point::new(x as f32, y as f32),
                        Size::new(width as f32, height as f32),
                    );
                    return self.start_motion(window_motion::Motion {
                        mover: window_motion::Mover::Flight(flight),
                        alpha: (alpha.max(0.6), 0.0),
                        rect: Some((from, to)),
                        start: Instant::now(),
                        seconds: prev::drag_preview_macos::FLIGHT_SECONDS,
                        instant: self.motion_off(),
                    });
                }
                Task::none()
            }
            Origin::TopBar { size, .. } => {
                let small = Size::new(size.width * FROM_CARD, size.height * FROM_CARD);
                let from = Rectangle::new(
                    Point::new(
                        drop.pointer.x - small.width / 2.0,
                        drop.pointer.y - small.height / 2.0,
                    ),
                    small,
                );
                self.fly(drop.source, from, to, (0.9, 0.0))
            }
        }
    }

    /// Window drag `drop` let go on window `target`'s `choice`.
    fn drop_on_pages(
        &mut self,
        drop: &WindowDrop,
        target: window::Id,
        target_doc: DocId,
        choice: DropTarget,
        local: Point,
    ) -> (Task<Message>, Option<Dropped>) {
        let Some(cards) = self.cards_for(drop) else {
            return (Task::none(), None);
        };
        let doc = drop.doc;
        match choice {
            DropTarget::OpenInNewTab if cards.tabs > 0 => {
                let flight = self.fly_into_row(drop, target);
                (
                    Task::batch([flight, self.join_tabs(drop, target, None)]),
                    Some(Dropped::Moved),
                )
            }
            DropTarget::AddToThisPdf | DropTarget::PagesGap(_) if cards.add => {
                match self.drop_offer(doc) {
                    Some(Offer::File(path)) => {
                        // Exactly as the file dropped from Finder.
                        let Some(pdf) = self.pdf_mut(target_doc) else {
                            return (Task::none(), None);
                        };
                        let (task, _, taken) = pdf.drop_in_with_target(
                            local.x,
                            local.y,
                            prev::drag::Dropped::Files(vec![path]),
                            prev::drag::Action::Copy,
                            false,
                            choice,
                        );
                        (
                            task.map(move |message| Message::Pdf(target_doc, message)),
                            taken.then_some(Dropped::Copied),
                        )
                    }
                    Some(Offer::Pdf) => self.copy_pages_in(doc, target_doc, choice),
                    None => (Task::none(), None),
                }
            }
            _ => (Task::none(), None),
        }
    }

    /// PDF `doc`'s pages, with every edit accepted in it, go into PDF
    /// `target_doc` where `choice` says.
    fn copy_pages_in(
        &mut self,
        doc: DocId,
        target_doc: DocId,
        choice: DropTarget,
    ) -> (Task<Message>, Option<Dropped>) {
        let Some(pdf) = self.pdf_mut(target_doc) else {
            return (Task::none(), None);
        };
        let (commit_here, id) = pdf.begin_window_insert(choice);
        let commit_here = commit_here.map(move |message| Message::Pdf(target_doc, message));
        let Some(id) = id else {
            return (commit_here, None);
        };
        let Some(source) = self.pdf_mut(doc) else {
            return (commit_here, None);
        };
        let (commit_there, bytes) = source.export_document();
        let commit_there = commit_there.map(move |message| Message::Pdf(doc, message));
        let Some(bytes) = bytes else {
            // The dragged PDF is busy with a page change: say so where the reader
            // let go, rather than nothing happening.
            if let Some(pdf) = self.pdf_mut(target_doc) {
                pdf.cancel_pending_insert(id);
                pdf.set_notice(prev::fl!("pages-insert-busy"));
            }
            return (Task::batch([commit_here, commit_there]), None);
        };
        let insert = Task::perform(bytes, move |result| {
            Message::Pdf(
                target_doc,
                pdf_window::Message::InsertRead(id, result.map(|bytes| vec![bytes])),
            )
        });
        (
            Task::batch([commit_here, commit_there, insert]),
            Some(Dropped::Copied),
        )
    }
}

/// Whether `fade` is taking something away.
fn fade_is_out(fade: Fade) -> bool {
    fade.at(Instant::now() + Duration::from_secs(1)) < 0.5
}

/// How a window drag ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dropped {
    /// The documents moved into the other window.
    Moved,
    /// Its pages were copied in.
    Copied,
}

#[cfg(test)]
#[path = "window_drop_tests.rs"]
mod tests;

fn tick(serial: u64) -> Task<Message> {
    thread_local! {
        static DUE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let wait = DUE.with(|due| window_motion::until_next(due, TICK));
    Task::perform(futures_timer::Delay::new(wait), move |()| {
        Message::WindowDropTick(serial)
    })
}

#[cfg(test)]
thread_local! {
    /// The pointer and button as a test sets them.
    pub(super) static TEST_POINTER: std::cell::Cell<Option<Point>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_BUTTON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The button carrying a tab, when a test says (wish 204).
    pub(super) static TEST_TAB_BUTTON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// Windows a test puts out of sight: behind another app's window,
    /// minimized, or on another desktop.
    pub(super) static TEST_HIDDEN: std::cell::RefCell<Vec<window::Id>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether the button carrying a tab is down (wish 204). Tests say so
/// with [`TEST_TAB_BUTTON`]; one that does not is holding it.
fn tab_button_down() -> bool {
    #[cfg(test)]
    {
        TEST_TAB_BUTTON.get().unwrap_or(true)
    }
    #[cfg(not(test))]
    {
        button_down()
    }
}

/// Where the pointer is on the screen now.
fn pointer_now() -> Option<Point> {
    #[cfg(test)]
    {
        TEST_POINTER.get()
    }
    #[cfg(all(not(test), target_os = "macos"))]
    {
        prev::drag_preview_macos::pointer().map(|(x, y)| Point::new(x as f32, y as f32))
    }
    #[cfg(all(not(test), not(target_os = "macos")))]
    {
        None
    }
}

/// Whether the left mouse button is down now.
fn button_down() -> bool {
    #[cfg(test)]
    {
        TEST_BUTTON.get()
    }
    #[cfg(all(not(test), target_os = "macos"))]
    {
        prev::drag_preview_macos::left_button_down()
    }
    #[cfg(all(not(test), not(target_os = "macos")))]
    {
        false
    }
}
