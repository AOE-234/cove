//! Cove's document tab strip. Geometry, hit regions and clipping use one
//! calculation so wheel scrolling and narrow windows agree with drawing.

mod overlays;
mod strip;
mod widget;

use overlays::*;
pub use strip::*;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

use crate::ui::{self, reading as bar};
use bar::controls::Pane;
use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::text::{self, Renderer as _};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::widget::{canvas, container, responsive, space, text as label};
use iced::{
    Background, Border, Color, Element, Event, Fill, Length, Pixels, Point, Rectangle, Shadow,
    Size, Theme, Vector, border, keyboard, mouse,
};
use prev_store::settings::SplitOrientation;

/// An open document, wherever it is shown. Never reused during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(transparent)]
pub struct DocId(pub u64);

pub const HEIGHT: f32 = bar::TAB_ROW_HEIGHT;
const INSET: f32 = 8.0;
const PLUS: f32 = 24.0;
const GAP: f32 = 2.0;
const SEPARATION: f32 = 4.0;
const MIN_WIDTH: f32 = 112.0;
const PILL_HEIGHT: f32 = 24.0;
const FADE: f32 = 20.0;
/// How far a pressed tab moves before it counts as dragged rather than
/// clicked.
const LIFT: f32 = 4.0;
/// How far above or below the tab row the pointer goes before letting go
/// takes the tab out of its window. Closer than this, the drag
/// ends as the click it began as.
pub const DETACH: f32 = 24.0;
/// How quickly tabs slide aside for one carried along the row, and back:
/// the gap left to close shrinks by about two-thirds every this long
///, so a slide looks done in about 105 ms.
const SLIDE: f32 = 0.035;

#[derive(Debug, Clone)]
pub enum StripMessage {
    Select(DocId),
    Close(DocId),
    /// A right-click on a tab, at a window point.
    Context(DocId, iced::Point),
    PlusHover(DocId),
    PlusTogglePin(DocId),
    PlusClose(DocId),
    OpenRecent(DocId, std::path::PathBuf),
    OpenFinder(DocId),
    Scroll(DocId, f32),
    /// A tab was pulled out of the row and let go at `to`; `from` is where
    /// its press began. Both are in the window's own coordinates, and `to`
    /// may lie outside the window.
    DragOut {
        doc: DocId,
        from: Point,
        to: Point,
    },
    /// A tab pulled out of its row is carried over `at` (in its window's
    /// coordinates, perhaps outside it), held `grab` in from its corner;
    /// `None` once it is back in its row or let go.
    Carry {
        doc: DocId,
        at: Option<Point>,
        grab: Vector,
    },
    /// A tab was carried along its row and let go over the place of the
    /// tab now at `to`: it goes there, the others close up.
    Reorder {
        doc: DocId,
        to: usize,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlusMenu {
    #[default]
    Closed,
    Hover,
    Pinned,
}

#[derive(Debug, Default)]
pub struct Strip {
    /// In a blank split, pressing a tab may start a drag into the empty pane.
    pub defer_selection: Cell<bool>,
    pub scroll: f32,
    pub follow_active: bool,
    appeared: Option<Instant>,
    pub bounds: Cell<Option<Rectangle>>,
    pub over: Cell<bool>,
    pub plus_menu: PlusMenu,
    names: RefCell<HashMap<DocId, ShownName>>,
    pressed: Cell<Option<Press>>,
    drag: Cell<Option<TabDrag>>,
    /// The pointer moved with the button reported up while a press waited:
    /// its release may be on its way with that move, or lost.
    up_seen: Cell<bool>,
    /// Where each tab is drawn, measured from the strip's corner: on its
    /// way to its place in the row, under the pointer while carried.
    drawn: RefCell<HashMap<DocId, Rectangle>>,
    /// When the tabs last moved on towards their places.
    slid: Cell<Option<Instant>>,
    /// Whether any tab is still on its way.
    moving: Cell<bool>,
    /// How far the row was scrolled when its tabs last moved on.
    scrolled: Cell<f32>,
    /// A tab of another window carried over this row, which opens a gap
    /// for it.
    incoming: RefCell<Option<Incoming>>,
    /// The place that gap is at: where the tab goes if let go now.
    pub landing: Cell<Option<usize>>,
    /// How strongly the tab coming in shows in its gap, from 0 to 1, and
    /// when that last moved on: faint while it only passes over
    /// the row, solid once letting go would set it there.
    incoming_strength: Cell<f32>,
    strength_moved: Cell<Option<Instant>>,
    /// How strongly every tab's edges show, from 0 to 1: they come up
    /// while a tab is carried along or into the row and fade
    /// once it is let go.
    edges: Cell<f32>,
    /// A picture of the tab's window follows the pointer outside the row
    ///, so the tab's own small picture stays hidden.
    previewed: Cell<bool>,
    /// A tab wholly in view was pressed, and how far the row was scrolled
    /// then: choosing it leaves the row there.
    pub kept_scroll: Cell<Option<(DocId, f32)>>,
}

/// A tab of another window carried over this window's tab row.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub doc: DocId,
    pub name: String,
    /// The left edge of its picture, in this window's coordinates.
    pub left: f32,
    /// Letting go now sets it here: a window moved over the row
    /// only passing by shows it faint, and is not taken in.
    pub settled: bool,
    /// Every tab a whole window brings, in the order they land,
    /// `doc` among them; empty for one tab. Each waits in the gap.
    pub group: Vec<(DocId, String)>,
}

impl Incoming {
    /// The tabs waiting in the gap, in order.
    fn members(&self) -> Vec<(DocId, String)> {
        if self.group.is_empty() {
            vec![(self.doc, self.name.clone())]
        } else {
            self.group.clone()
        }
    }

    /// How many places the gap opens.
    fn count(&self) -> usize {
        self.group.len().max(1)
    }

    fn has(&self, doc: DocId) -> bool {
        self.doc == doc || self.group.iter().any(|(member, _)| *member == doc)
    }
}

/// How strongly a tab coming into the row shows while it only passes over
///: enough to see where it would go.
const PASSING: f32 = 0.45;
/// How quickly it comes up, or firms up once settled: most of the way in
/// about 90 ms.
const FIRM_UP: f32 = 0.03;

/// A tab held down, followed until it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabDrag {
    pub doc: DocId,
    /// Where the press began, in window coordinates.
    pub from: Point,
    /// Where the pointer is now; it may be outside the window.
    pub at: Point,
    /// Where in the pill the press began, so its picture keeps that spot
    /// under the pointer.
    pub grab: Vector,
    /// The pill's size when pressed.
    pub size: Size,
    /// The pointer has moved far enough for this to be a drag.
    pub lifted: bool,
    /// The pointer is far enough from the row for the tab to be carried
    /// out of the window: a picture of it follows the pointer.
    pub pulled: bool,
    /// The pointer is outside the window too. Over its own window, the
    /// app decides: over its page, with other tabs left, the tab gets a
    /// window of its own; elsewhere it stays.
    pub out: bool,
    /// Carried along its row (lifted, not pulled out): the place among
    /// the tabs it would take if let go now.
    pub slot: Option<usize>,
}

/// Whether the left mouse button is down now, as the Mac reports it. A
/// release can be lost on its way (AppKit hands it to the view the press
/// went to); this tells a press or drag still waiting for one that it is
/// over. Tests set [`BUTTON_DOWN`] instead.
fn left_button_down() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(down) = BUTTON_DOWN.get() {
        return down;
    }
    bar::left_mouse_button_down()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The left button's state for this test's window, when set.
    pub static BUTTON_DOWN: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Where a tab sliding from `current` towards `target` is `elapsed`
/// seconds on: most of the way there in about 150 ms, there within half a
/// point, or there at once with Reduce Motion.
fn ease(current: f32, target: f32, elapsed: f32, reduced: bool) -> f32 {
    let next = if reduced {
        target
    } else {
        target + (current - target) * (-elapsed / SLIDE).exp()
    };
    if (next - target).abs() < 0.5 {
        target
    } else {
        next
    }
}

/// How strongly the picture of a dragged tab shows while it is still over
/// its own window, where the Open in New Window card may show through it
///.
const GHOST_OVER_WINDOW: f32 = 0.6;

/// Whether `at` is far enough from the tab `row` (the strip's whole
/// width, [`HEIGHT`] tall) for the tab to be pulled out of it.
pub fn beyond_row(row: Rectangle, at: Point) -> bool {
    at.y < row.y - DETACH
        || at.y > row.y + row.height + DETACH
        || at.x < row.x - DETACH
        || at.x > row.x + row.width + DETACH
}

#[derive(Debug, Default)]
struct ShownName {
    original: String,
    folder: Option<String>,
    shortened: String,
    width: f32,
    font: iced::Font,
}

#[derive(Clone, Copy)]
struct Geometry {
    area: f32,
    pill: f32,
    scroll: f32,
    max_scroll: f32,
}

impl Geometry {
    fn new(width: f32, count: usize, active: usize, strip: &Strip) -> Self {
        let area = (width - (2.0 * INSET + PLUS + SEPARATION)).max(0.0);
        let gaps = GAP * count.saturating_sub(1) as f32;
        let pill = ((area - gaps) / count as f32).max(MIN_WIDTH);
        let max_scroll = (count as f32 * pill + gaps - area).max(0.0);
        let mut scroll = strip.scroll;
        if strip.follow_active {
            let left = active as f32 * (pill + GAP);
            let spare = if active == 0 || active + 1 == count {
                0.0
            } else {
                (FADE + 2.0).min(((area - pill) / 2.0).max(0.0))
            };
            let min = left + pill + spare - area;
            let max = left - spare;
            scroll = scroll.clamp(min.min(max), max);
        }
        Self {
            area,
            pill,
            scroll: scroll.clamp(0.0, max_scroll),
            max_scroll,
        }
    }

    fn row(self, at: Point) -> Rectangle {
        rect(at.x + INSET, at.y, self.area, HEIGHT)
    }

    fn pill(self, index: usize, at: Point) -> Rectangle {
        rect(
            at.x + INSET + index as f32 * (self.pill + GAP) - self.scroll,
            at.y + 4.0,
            self.pill,
            PILL_HEIGHT,
        )
    }

    fn plus(self, at: Point) -> Rectangle {
        rect(
            at.x + INSET + self.area + SEPARATION,
            at.y + 4.0,
            PLUS,
            PLUS,
        )
    }

    fn faded_left(self) -> bool {
        self.scroll > 0.01
    }

    fn faded_right(self) -> bool {
        self.scroll + 0.01 < self.max_scroll
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

fn close_at(pill: Rectangle) -> Rectangle {
    rect(pill.x + 4.0, pill.y + 4.0, 16.0, 16.0)
}

/// The strip. `detach` is the size of its window when its tabs may be
/// dragged out of it, and `None` when not: in full screen,
/// where they may still be carried along the row to reorder them.
/// `labels` is false while a Search drop-down opens over the row's
/// bottom edge: a tab's hover label would cover its left end.
pub fn view(
    strip: &Strip,
    pills: Vec<Pill>,
    active: usize,
    recents: Vec<(String, std::path::PathBuf)>,
    detach: Option<Size>,
    labels: bool,
) -> Element<'_, StripMessage> {
    if detach.is_none() && !strip.defer_selection.get() {
        strip.stay_in_row();
    }
    container(responsive(move |size| {
        Element::new(Row::new(
            strip,
            pills.clone(),
            active,
            size.width,
            recents.clone(),
            detach,
            labels,
        ))
    }))
    .width(Fill)
    .height(HEIGHT)
    .into()
}

/// How the row's places are shared out while tabs come and go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// One place per tab; one carried along the row takes the place it is
    /// over, the others closing up around it.
    Plain,
    /// The tab at this index is pulled out of the row: its place closes.
    Pulled(usize),
    /// Another window's tab is carried over the row: a place opens for it
    /// here, or as many as a whole window brings.
    Incoming(usize, usize),
}

/// The row's mode and its places' sizes, for `pills` in a row `width` wide.
fn arrange(strip: &Strip, pills: &[Pill], active: usize, width: f32) -> (Mode, Geometry) {
    let count = pills.len();
    let incoming = strip
        .incoming
        .borrow()
        .as_ref()
        .filter(|incoming| !pills.iter().any(|pill| pill.doc == incoming.doc))
        .map(|incoming| (incoming.left, incoming.count()));
    if let Some((left, coming)) = incoming {
        let geometry = Geometry::new(width, count + coming, active, strip);
        let origin = strip.bounds.get().map_or(0.0, |bounds| bounds.x);
        let first = geometry.pill(0, Point::ORIGIN).x;
        let middle = left - origin + geometry.pill / 2.0 - first;
        let slot = ((middle / (geometry.pill + GAP)).floor().max(0.0) as usize).min(count);
        strip.landing.set(Some(slot));
        return (Mode::Incoming(slot, coming), geometry);
    }
    strip.landing.set(None);
    if let Some(drag) = strip.drag.get().filter(|drag| drag.lifted && drag.pulled)
        && let Some(from) = pills.iter().position(|pill| pill.doc == drag.doc)
    {
        let shown = if active > from { active - 1 } else { active };
        let left = count.saturating_sub(1).max(1);
        return (
            Mode::Pulled(from),
            Geometry::new(width, left, shown.min(left - 1), strip),
        );
    }
    (Mode::Plain, Geometry::new(width, count, active, strip))
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Pill(usize),
    Close(usize),
    Plus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Press {
    Pill(DocId),
    Close(DocId),
    Plus(DocId),
}

#[derive(Default)]
struct Pointer {
    modifiers: keyboard::Modifiers,
    over_plus: bool,
    hover: Option<Hit>,
}

struct Row<'a> {
    strip: &'a Strip,
    geometry: Geometry,
    /// The places with every tab in its own: where a tab carried along
    /// the row would go.
    full: Geometry,
    mode: Mode,
    pills: Vec<Pill>,
    active: usize,
    /// The window's size, when its tabs may be dragged out of it.
    detach: Option<Size>,
    children: Vec<Element<'a, StripMessage>>,
}

impl<'a> Row<'a> {
    fn new(
        strip: &'a Strip,
        pills: Vec<Pill>,
        active: usize,
        width: f32,
        recents: Vec<(String, std::path::PathBuf)>,
        detach: Option<Size>,
        labels: bool,
    ) -> Self {
        let (mode, geometry) = arrange(strip, &pills, active, width);
        let full = Geometry::new(width, pills.len(), active, strip);
        let mut children = Vec::with_capacity(2 * pills.len() + 1);
        for (index, pill) in pills.iter().enumerate() {
            let active = index == active;
            let font = if active {
                bar::name_font()
            } else {
                ui::font::TEXT
            };
            let width = geometry.pill - 48.0;
            let mark = pill.page.map(page_mark);
            let shown = strip.label(pill, width - if mark.is_some() { MARK } else { 0. }, font);
            let shortened = shown != pill.name;
            // A tab the row's edge cuts through shows its faded
            // shape without its name, so no name shows cut off mid-word;
            // pointing at it still shows the whole name.
            let place = geometry.pill(index, Point::ORIGIN);
            let cut = mode == Mode::Plain
                && (place.x < INSET - 0.5 || place.x + place.width > INSET + geometry.area + 0.5);
            let name = label(if cut { String::new() } else { shown })
                .font(font)
                .size(12)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::None);
            let name = container(
                iced::widget::row![mark.filter(|_| !cut), name]
                    .spacing(MARK - MARK_SIZE.width)
                    .align_y(iced::Center),
            )
            .center_x(width)
            .center_y(PILL_HEIGHT)
            .clip(true);
            // The full name, and that the tab can be dragged out, where
            // it can.
            // A window's only tab moves its window rather than opening one.
            let name = if !labels {
                name.into()
            } else if detach.is_some() && !pill.closing && pills.len() > 1 {
                bar::hover_with_hint(name, pill.full_name(), crate::fl!("tab-drag-out-hint"))
            } else if shortened || cut || pill.folder.is_some() {
                bar::title_hover(name, pill.full_name(), 0.)
            } else {
                name.into()
            };
            children.push(Element::from(ui::bound::Bound::new(pill.doc, name)));
            let badge: Element<'_, StripMessage> = if pill.badge == Badge::Failed {
                let symbol = symbol(true);
                bar::hover(symbol, crate::fl!("tab-save-failed"))
            } else {
                space().into()
            };
            children.push(Element::from(ui::bound::Bound::new(pill.doc, badge)));
        }
        let active_doc = pills[active].doc;
        let plus_open = strip.plus_menu != PlusMenu::Closed;
        let plus_menu = plus_open.then(|| plus_recents_menu(active_doc, &recents));
        children.push(ui::popover::hover_popover(
            symbol(false),
            plus_menu,
            StripMessage::PlusClose(active_doc),
            strip.plus_menu == PlusMenu::Hover,
        ));
        Self {
            strip,
            geometry,
            full,
            mode,
            pills,
            active,
            detach,
            children,
        }
    }

    /// The place each tab takes in the row, by its index; `None` for one
    /// pulled out of it.
    fn places(&self) -> Vec<Option<usize>> {
        let count = self.pills.len();
        match self.mode {
            Mode::Incoming(slot, coming) => (0..count)
                .map(|index| Some(if index < slot { index } else { index + coming }))
                .collect(),
            Mode::Pulled(from) => (0..count)
                .map(|index| match index.cmp(&from) {
                    std::cmp::Ordering::Less => Some(index),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(index - 1),
                })
                .collect(),
            Mode::Plain => {
                let carried = self.carried().and_then(|drag| {
                    let from = self.pills.iter().position(|pill| pill.doc == drag.doc)?;
                    Some((from, drag.slot.unwrap_or(from)))
                });
                (0..count)
                    .map(|index| {
                        Some(match carried {
                            Some((from, to)) if index == from => to,
                            Some((from, to)) => {
                                let without = if index > from { index - 1 } else { index };
                                if without >= to { without + 1 } else { without }
                            }
                            None => index,
                        })
                    })
                    .collect()
            }
        }
    }

    /// The tab carried along this row, if one is.
    fn carried(&self) -> Option<TabDrag> {
        (self.mode == Mode::Plain)
            .then(|| self.strip.drag.get())
            .flatten()
            .filter(|drag| drag.lifted && !drag.pulled)
    }

    fn hit(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Hit> {
        let position = cursor.position_over(bounds)?;
        let at = bounds.position();
        if self.geometry.plus(at).contains(position) {
            return Some(Hit::Plus);
        }
        if !self.geometry.row(at).contains(position) {
            return None;
        }
        let places = self.places();
        self.pills.iter().enumerate().find_map(|(index, _)| {
            let pill = self.geometry.pill(places[index]?, at);
            pill.contains(position).then(|| {
                if close_at(pill).contains(position) {
                    Hit::Close(index)
                } else {
                    Hit::Pill(index)
                }
            })
        })
    }

    fn active_doc(&self) -> DocId {
        self.pills[self.active].doc
    }

    /// Where carried tab `drag` is drawn: its left edge under the pointer
    /// where it was grabbed, kept between the first and last places. `at`
    /// is the strip's corner.
    fn carried_x(&self, drag: &TabDrag, at: Point) -> f32 {
        let first = self.full.pill(0, at).x;
        let last = self.full.pill(self.pills.len().saturating_sub(1), at).x;
        (drag.at.x - drag.grab.x).clamp(first, last)
    }

    /// The place among the tabs of a tab drawn with its left edge at `x`:
    /// the one its middle is over.
    fn slot_at(&self, x: f32, at: Point) -> Option<usize> {
        let count = self.pills.len();
        if count == 0 {
            return None;
        }
        let first = self.full.pill(0, at).x;
        let step = self.full.pill + GAP;
        let middle = x + self.full.pill / 2.0 - first;
        Some(((middle / step).floor().max(0.0) as usize).min(count - 1))
    }

    /// Where each tab is headed, from the strip's corner: its place in the
    /// row, or under the pointer if carried along it or over it from
    /// another window.
    fn targets(&self, at: Point) -> Vec<(DocId, Rectangle)> {
        let places = self.places();
        let carried = self.carried();
        let width = self.geometry.pill;
        let first = self.geometry.pill(0, Point::ORIGIN).x;
        let last = self.geometry.pill(self.count() - 1, Point::ORIGIN).x;
        let mut targets: Vec<_> = self
            .pills
            .iter()
            .zip(places)
            .filter_map(|(pill, place)| {
                if let Some(drag) = carried.filter(|drag| drag.doc == pill.doc) {
                    let x = self.carried_x(&drag, at) - at.x;
                    return Some((pill.doc, rect(x, 4.0, width, PILL_HEIGHT)));
                }
                Some((pill.doc, self.geometry.pill(place?, Point::ORIGIN)))
            })
            .collect();
        if let Mode::Incoming(_, coming) = self.mode
            && let Some(incoming) = self.strip.incoming.borrow().as_ref()
        {
            // The tabs a window brings wait side by side, the first under
            // the pointer's tab.
            let step = width + GAP;
            let last = (last - step * (coming - 1) as f32).max(first);
            let x = (incoming.left - at.x).clamp(first, last);
            for (index, (doc, _)) in incoming.members().into_iter().enumerate() {
                targets.push((doc, rect(x + step * index as f32, 4.0, width, PILL_HEIGHT)));
            }
        }
        targets
    }

    /// How many places the row has.
    fn count(&self) -> usize {
        match self.mode {
            Mode::Plain => self.pills.len(),
            Mode::Pulled(_) => self.pills.len().saturating_sub(1).max(1),
            Mode::Incoming(_, coming) => self.pills.len() + coming,
        }
    }

    /// Moves each tab on towards where it is headed: one under the pointer
    /// at once, the others easing there (at once with Reduce Motion, or
    /// when the row itself was resized or scrolled). Whether any is still
    /// on its way.
    fn tick(&self, at: Point, now: Instant, shell: &mut Shell<'_, StripMessage>) -> bool {
        let targets = self.targets(at);
        let follows = |doc: DocId| {
            self.carried().is_some_and(|drag| drag.doc == doc)
                || self
                    .strip
                    .incoming
                    .borrow()
                    .as_ref()
                    .is_some_and(|incoming| incoming.has(doc))
        };
        let elapsed = self
            .strip
            .slid
            .replace(Some(now))
            .map_or(0.0, |then| {
                now.saturating_duration_since(then).as_secs_f32()
            })
            .min(0.1);
        let reduced = ui::motion::reduced();
        let scrolled =
            (self.strip.scrolled.replace(self.geometry.scroll) - self.geometry.scroll).abs() > 0.01;
        let mut drawn = self.strip.drawn.borrow_mut();
        drawn.retain(|doc, _| targets.iter().any(|(target, _)| target == doc));
        let mut moving = false;
        for (doc, target) in targets {
            let next = match drawn.get(&doc) {
                Some(current) if !follows(doc) && current.width > 0.0 => {
                    // A row resized or scrolled moves its tabs at once.
                    let resized = (current.width - target.width).abs() > 0.5
                        && self.mode == Mode::Plain
                        && self.carried().is_none();
                    if resized || scrolled {
                        target
                    } else {
                        Rectangle {
                            x: ease(current.x, target.x, elapsed, reduced),
                            width: ease(current.width, target.width, elapsed, reduced),
                            ..target
                        }
                    }
                }
                _ => target,
            };
            moving |= next != target;
            if drawn.insert(doc, next).is_none() && follows(doc) {
                // A raised tab joins the overlay group on its first frame.
                shell.invalidate_layout();
            }
        }
        drop(drawn);
        // Edges come up while a tab is carried along or into the row.
        let carrying = self.carried().is_some() || self.strip.incoming().is_some();
        let edges = self.strip.edges.get();
        let target = if carrying { 1.0 } else { 0.0 };
        let next = target + (edges - target) * (-elapsed.max(1.0 / 120.0) / SLIDE).exp();
        let next = if reduced || (next - target).abs() < 0.01 {
            target
        } else {
            next
        };
        self.strip.edges.set(next);
        moving |= next != target;
        self.strip.moving.set(moving);
        if !moving && self.carried().is_none() && self.strip.incoming().is_none() {
            self.strip.slid.set(None);
        }
        moving
    }
}

const MARK_SIZE: Size = Size::new(13.0, 10.0);
/// A page's mark and the gap before its name.
const MARK: f32 = 18.0;

/// A small picture of the window with the tab's page filled in.
fn page_mark<'a>((orientation, side): (SplitOrientation, Pane)) -> Element<'a, StripMessage> {
    let (width, height) = match orientation {
        SplitOrientation::Vertical => (4.5, 6.0),
        SplitOrientation::Horizontal => (9.0, 3.0),
    };
    let page = container(space())
        .width(width)
        .height(height)
        .style(|theme| container::Style::default().background(bar::ink(theme)));
    let end = match side {
        Pane::First => iced::Alignment::Start,
        Pane::Second => iced::Alignment::End,
    };
    container(page)
        .width(MARK_SIZE.width)
        .height(MARK_SIZE.height)
        .padding(2)
        .align_x(end)
        .align_y(end)
        .style(|theme| container::Style {
            border: border::rounded(2.5).width(1).color(bar::ink(theme)),
            ..Default::default()
        })
        .into()
}

fn symbol<'a>(failed: bool) -> Element<'a, StripMessage> {
    let size = if failed { 12.0 } else { PLUS };
    container(bar::tab_symbol(failed))
        .center_x(size)
        .center_y(size)
        .into()
}

/// Compact recents dropdown anchored beneath the Tab `+` button (appears on
/// hover and stays pinned open when clicked, with an `"Open from Finder…"` row).
fn plus_recents_menu<'a>(
    doc: DocId,
    recents: &[(String, std::path::PathBuf)],
) -> Element<'a, StripMessage> {
    use iced::widget::{Column, Row as IcedRow, button};
    use iced::{Alignment, Padding};

    let mut items = Column::new().spacing(2).width(248);
    if !recents.is_empty() {
        items = items.push(
            container(
                label("Recent Files")
                    .size(11.0)
                    .font(iced::Font {
                        weight: iced::font::Weight::Semibold,
                        ..ui::font::TEXT
                    })
                    .style(|t| iced::widget::text::Style {
                        color: Some(bar::paper_hint(t)),
                    }),
            )
            .padding(Padding {
                top: 4.0,
                right: 8.0,
                bottom: 4.0,
                left: 8.0,
            }),
        );
        for (name, path) in recents.iter().take(7) {
            items = items.push(bar::open_menu::recent_row(
                bar::open_menu::RecentMenu::Tab,
                name,
                path,
                recents,
                StripMessage::OpenRecent(doc, path.clone()),
            ));
        }
        items = items.push(
            container(space())
                .width(Fill)
                .height(1)
                .padding([4, 0])
                .style(|theme| container::Style::default().background(bar::hairline(theme))),
        );
    }

    let finder_label = "Open from Finder…";
    let shortcut = crate::shortcuts::label(crate::shortcuts::Action::NewTab).unwrap_or_default();
    let finder_row = button(
        IcedRow::new()
            .height(Fill)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                container(bar::sf_symbol(
                    "folder",
                    ui::Icon::FolderOpen,
                    13.0,
                    16,
                    false,
                    bar::SymbolTint::Ink,
                ))
                .center_x(16)
                .center_y(16),
            )
            .push(label(finder_label).size(12.5))
            .push(space::horizontal())
            .push(label(shortcut).size(bar::MENU_SHORTCUT_SIZE).style(|t| {
                iced::widget::text::Style {
                    color: Some(bar::paper_hint(t)),
                }
            })),
    )
    .width(Fill)
    .height(30)
    .padding([0, 8])
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press(StripMessage::OpenFinder(doc));
    items = items.push(finder_row);

    let panel = container(items).padding(6).style(bar::menu_surface);
    container(panel)
        .padding(Padding {
            top: 2.0,
            right: 6.0,
            bottom: 0.0,
            left: 0.0,
        })
        .into()
}

#[cfg(test)]
mod tests;
