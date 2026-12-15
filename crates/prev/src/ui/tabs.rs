//! Cove's document tab strip. Geometry, hit regions and clipping use one
//! calculation so wheel scrolling and narrow windows agree with drawing.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::advanced::graphics::geometry::Renderer as _;
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self, Paragraph as _, Renderer as _};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::widget::{canvas, container, responsive, space, text as label};
use iced::{
    Background, Border, Color, Element, Event, Fill, Length, Pixels, Point, Rectangle, Shadow,
    Size, Theme, Vector, border, keyboard, mouse,
};
use prev::ui::{self, reading as bar};

use super::DocId;

pub(super) const HEIGHT: f32 = bar::TAB_ROW_HEIGHT;
const INSET: f32 = 8.0;
const PLUS: f32 = 24.0;
const GAP: f32 = 2.0;
const SEPARATION: f32 = 4.0;
const MIN_WIDTH: f32 = 112.0;
const PILL_HEIGHT: f32 = 24.0;
const FADE: f32 = 20.0;
const FADE_TIME: Duration = Duration::from_millis(150);
/// How far a pressed tab moves before it counts as dragged rather than
/// clicked.
const LIFT: f32 = 4.0;
/// How far above or below the tab row the pointer goes before letting go
/// takes the tab out of its window (wish 144). Closer than this, the drag
/// ends as the click it began as.
pub(super) const DETACH: f32 = 24.0;
/// How quickly tabs slide aside for one carried along the row, and back:
/// the gap left to close shrinks by about two-thirds every this long
/// (wish 165), so a slide looks done in about 105 ms.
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
    /// `None` once it is back in its row or let go (wish 164).
    Carry {
        doc: DocId,
        at: Option<Point>,
        grab: Vector,
    },
    /// A tab was carried along its row and let go over the place of the
    /// tab now at `to` (wish 165): it goes there, the others close up.
    Reorder {
        doc: DocId,
        to: usize,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PlusMenu {
    #[default]
    Closed,
    Hover,
    Pinned,
}

#[derive(Debug, Default)]
pub(super) struct Strip {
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
    /// for it (wishes 164 and 165).
    incoming: RefCell<Option<Incoming>>,
    /// The place that gap is at: where the tab goes if let go now.
    pub(super) landing: Cell<Option<usize>>,
    /// How strongly the tab coming in shows in its gap, from 0 to 1, and
    /// when that last moved on (wish 186): faint while it only passes over
    /// the row, solid once letting go would set it there.
    incoming_strength: Cell<f32>,
    strength_moved: Cell<Option<Instant>>,
    /// How strongly every tab's edges show, from 0 to 1: they come up
    /// while a tab is carried along or into the row (wish 170) and fade
    /// once it is let go.
    edges: Cell<f32>,
    /// A picture of the tab's window follows the pointer outside the row
    /// (wish 170), so the tab's own small picture stays hidden.
    previewed: Cell<bool>,
    /// A tab wholly in view was pressed, and how far the row was scrolled
    /// then: choosing it leaves the row there (wish 171).
    pub(super) kept_scroll: Cell<Option<(DocId, f32)>>,
}

/// A tab of another window carried over this window's tab row.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Incoming {
    pub doc: DocId,
    pub name: String,
    /// The left edge of its picture, in this window's coordinates.
    pub left: f32,
    /// Letting go now sets it here (wish 186): a window moved over the row
    /// only passing by shows it faint, and is not taken in.
    pub settled: bool,
    /// Wish 191: every tab a whole window brings, in the order they land,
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
/// (wish 186): enough to see where it would go.
const PASSING: f32 = 0.45;
/// How quickly it comes up, or firms up once settled: most of the way in
/// about 90 ms.
const FIRM_UP: f32 = 0.03;

/// A tab held down, followed until it is let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TabDrag {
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
    /// window of its own (wish 184); elsewhere it stays.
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
    #[cfg(test)]
    if let Some(down) = BUTTON_DOWN.get() {
        return down;
    }
    prev::pdf::canvas::left_mouse_button_down()
}

#[cfg(test)]
thread_local! {
    /// The left button's state for this test's window, when set.
    pub(crate) static BUTTON_DOWN: Cell<Option<bool>> = const { Cell::new(None) };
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
/// (wish 184).
const GHOST_OVER_WINDOW: f32 = 0.6;

/// Whether `at` is far enough from the tab `row` (the strip's whole
/// width, [`HEIGHT`] tall) for the tab to be pulled out of it.
pub(super) fn beyond_row(row: Rectangle, at: Point) -> bool {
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

impl Strip {
    pub fn reveal(&mut self) {
        self.appeared = Some(Instant::now());
        self.show_active();
    }

    pub fn show_active(&mut self) {
        self.follow_active = true;
    }

    pub fn forget(&mut self, doc: DocId) {
        self.names.get_mut().remove(&doc);
        self.drawn.get_mut().remove(&doc);
    }

    /// Where tab `doc` was last drawn, from the strip's corner.
    pub fn drawn(&self, doc: DocId) -> Option<Rectangle> {
        self.drawn.borrow().get(&doc).copied()
    }

    /// Tabs `docs` arrive together with `lead`, which was carried over the
    /// row (wish 186: a whole window's tabs joining it): each starts where
    /// `lead` was drawn and slides to its place.
    pub fn arrive_with(&self, lead: DocId, docs: &[DocId]) {
        let Some(from) = self.drawn(lead) else {
            return;
        };
        let mut drawn = self.drawn.borrow_mut();
        for &doc in docs {
            drawn.entry(doc).or_insert(from);
        }
    }

    /// Where the press under way began, in window coordinates.
    pub fn held_from(&self) -> Option<Point> {
        self.drag.get().map(|drag| drag.from)
    }

    /// Whether a picture of the carried tab's window is following it.
    #[cfg(test)]
    pub fn previewed(&self) -> bool {
        self.previewed.get()
    }

    /// How strongly the tabs' edges show now, from 0 to 1.
    #[cfg(test)]
    pub fn edges(&self) -> f32 {
        self.edges.get()
    }

    /// A picture of the carried tab's window follows the pointer, or no
    /// longer: the tab's own small picture hides while it does.
    pub fn set_previewed(&self, previewed: bool) {
        self.previewed.set(previewed);
    }

    /// Whether any tab is still on its way to its place.
    #[cfg(test)]
    pub fn sliding(&self) -> bool {
        self.moving.get()
    }

    /// A tab of another window is carried over this row, or no longer.
    pub fn set_incoming(&self, incoming: Option<Incoming>) {
        if incoming.is_none() {
            self.landing.set(None);
            self.incoming_strength.set(0.0);
            self.strength_moved.set(None);
        }
        self.incoming.replace(incoming);
    }

    /// How strongly the tab coming in shows now, from 0 to 1 (wish 186).
    #[cfg(test)]
    pub fn incoming_strength(&self) -> f32 {
        self.incoming_strength.get()
    }

    /// Moves the incoming tab's strength on to `now`: true while it is
    /// still on its way.
    fn firm_up(&self, now: Instant) -> bool {
        let Some(settled) = self
            .incoming
            .borrow()
            .as_ref()
            .map(|incoming| incoming.settled)
        else {
            return false;
        };
        let target = if settled { 1.0 } else { PASSING };
        let current = self.incoming_strength.get();
        let elapsed = self
            .strength_moved
            .replace(Some(now))
            .map_or(1.0 / 120.0, |before| {
                now.saturating_duration_since(before).as_secs_f32()
            });
        let next = if crate::ui::motion::reduced() {
            target
        } else {
            target + (current - target) * (-elapsed.max(1.0 / 240.0) / FIRM_UP).exp()
        };
        let next = if (next - target).abs() < 0.01 {
            target
        } else {
            next
        };
        self.incoming_strength.set(next);
        next != target
    }

    /// The tab carried over this row, if any.
    pub fn incoming(&self) -> Option<DocId> {
        self.incoming.borrow().as_ref().map(|incoming| incoming.doc)
    }

    /// Where the tab carried over this row goes if let go now.
    pub fn landing(&self) -> Option<usize> {
        self.landing.get()
    }

    #[cfg(test)]
    pub(crate) fn drawn_name(&self, doc: DocId) -> Option<String> {
        self.names
            .borrow()
            .get(&doc)
            .map(|name| name.shortened.clone())
    }

    fn label(&self, pill: &Pill, width: f32, font: iced::Font) -> String {
        let mut names = self.names.borrow_mut();
        let name = names.entry(pill.doc).or_default();
        if name.width != width
            || name.font != font
            || name.original != pill.name
            || name.folder != pill.folder
        {
            let shortened = if let Some(folder) = &pill.folder
                && width >= 112.
            {
                bar::fit_name_and_detail(&pill.name, folder, width, |s| measure(s, font)).0
            } else {
                bar::fit_tab_name(&pill.name, |name| measure(name, font) <= width)
            };
            *name = ShownName {
                original: pill.name.clone(),
                folder: pill.folder.clone(),
                shortened,
                width,
                font,
            };
        }
        name.shortened.clone()
    }

    fn opacity(&self) -> f32 {
        if ui::motion::reduced() {
            return 1.0;
        }
        let progress = self.appeared.map_or(1.0, |start| {
            (start.elapsed().as_secs_f32() / FADE_TIME.as_secs_f32()).clamp(0.0, 1.0)
        });
        1.0 - (1.0 - progress).powi(3)
    }

    pub fn contains(&self, at: Point) -> bool {
        self.bounds.get().is_some_and(|bounds| bounds.contains(at))
    }

    /// The tab drag under way, if any.
    pub fn dragging(&self) -> Option<TabDrag> {
        self.drag.get()
    }

    /// Whether a press on the row waits for its release.
    #[cfg(test)]
    pub fn pressing(&self) -> bool {
        self.pressed.get().is_some()
    }

    /// Forgets a drag under way, as when its tab leaves the window.
    /// Wish 204: if tab `doc` is pulled out of the row and carried, ends
    /// that drag and says where its press began (window coordinates), for
    /// the app to land it as a let-go its row never heard.
    pub fn take_pulled(&self, doc: DocId) -> Option<Point> {
        let drag = self
            .drag
            .get()
            .filter(|drag| drag.doc == doc && drag.pulled)?;
        self.end_drag();
        Some(drag.from)
    }

    /// Wish 204, for tests: tab `doc`, pressed at `from`, is pulled out of
    /// the row and carried to `at`, as a drag the row follows.
    #[cfg(test)]
    pub fn carry_pulled_for_test(&self, doc: DocId, from: Point, at: Point) {
        self.drag.set(Some(TabDrag {
            doc,
            from,
            at,
            grab: Vector::new(20.0, 12.0),
            size: Size::new(200.0, 28.0),
            lifted: true,
            pulled: true,
            out: true,
            slot: None,
        }));
    }

    pub fn end_drag(&self) {
        self.drag.set(None);
        self.pressed.set(None);
        self.up_seen.set(false);
        self.previewed.set(false);
    }

    /// Keeps a drag under way to its own row, as in full screen, where no
    /// tab leaves its window: it may still be carried along the row, and
    /// the press it began with still ends as its click.
    fn stay_in_row(&self) {
        if let Some(mut drag) = self.drag.get() {
            drag.pulled = false;
            drag.out = false;
            self.drag.set(Some(drag));
        }
    }

    /// Where a tab let go at `at` (window coordinates) goes among `count`
    /// tabs: the gap nearest the pointer, if it is over the row (with a
    /// little room above and below), or `None` to put it last.
    pub fn drop_index(&self, at: Point, count: usize, active: usize) -> Option<usize> {
        let bounds = self.bounds.get()?;
        if count == 0
            || at.y < bounds.y - INSET
            || at.y > bounds.y + bounds.height + INSET
            || at.x < bounds.x
            || at.x > bounds.x + bounds.width
        {
            return None;
        }
        let geometry = Geometry::new(bounds.width, count, active.min(count - 1), self);
        let along = at.x - bounds.x - INSET + geometry.scroll + geometry.pill / 2.0;
        Some(((along / (geometry.pill + GAP)).floor().max(0.0) as usize).min(count))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Badge {
    None,
    Dirty,
    Failed,
}

#[derive(Clone, Debug)]
pub(super) struct Pill {
    pub doc: DocId,
    pub name: String,
    pub folder: Option<String>,
    pub closing: bool,
    pub badge: Badge,
}

impl Pill {
    fn full_name(&self) -> String {
        match &self.folder {
            Some(folder) => format!("{} — {folder}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Add a short folder hint only where the window actually has namesakes.
/// Group borrowed paths once instead of scanning every tab for every title.
pub(super) fn distinguish(pills: &mut [Pill], tabs: &[super::Tab]) {
    if pills.len() < 2 {
        return;
    }
    let mut files: Vec<_> = tabs
        .iter()
        .enumerate()
        .filter_map(|(index, tab)| {
            let super::Content::Document(document) = &tab.content else {
                return None;
            };
            let path = document.shown_path();
            Some((path.file_name()?, index, path))
        })
        .collect();
    files.sort_unstable_by_key(|item| item.0);
    for group in files
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|items| items.len() > 1)
    {
        for &(_, index, file) in group {
            pills[index].folder =
                bar::open_menu::distinguishing_folder(file, group.iter().map(|item| item.2));
        }
    }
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
/// dragged out of it (wish 144), and `None` when not: in full screen,
/// where they may still be carried along the row to reorder them.
/// `labels` is false while a Search drop-down opens over the row's
/// bottom edge: a tab's hover label would cover its left end.
pub(super) fn view(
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
    /// here, or as many as a whole window brings (wish 191).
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
            let shown = strip.label(pill, width, font);
            let shortened = shown != pill.name;
            // Wish #206: a tab the row's edge cuts through shows its faded
            // shape without its name, so no name shows cut off mid-word;
            // pointing at it still shows the whole name.
            let place = geometry.pill(index, Point::ORIGIN);
            let cut = mode == Mode::Plain
                && (place.x < INSET - 0.5 || place.x + place.width > INSET + geometry.area + 0.5);
            let name = container(
                label(if cut { String::new() } else { shown })
                    .font(font)
                    .size(12)
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::None),
            )
            .center_x(width)
            .center_y(PILL_HEIGHT)
            .clip(true);
            // The full name, and that the tab can be dragged out, where
            // it can (wish 158).
            // A window's only tab moves its window rather than opening one.
            let name = if !labels {
                name.into()
            } else if detach.is_some() && !pill.closing && pills.len() > 1 {
                bar::hover_with_hint(name, pill.full_name(), prev::fl!("tab-drag-out-hint"))
            } else if shortened || cut || pill.folder.is_some() {
                bar::title_hover(name, pill.full_name(), 0.)
            } else {
                name.into()
            };
            children.push(Element::from(ui::bound::Bound::new(pill.doc, name)));
            let badge: Element<'_, StripMessage> = if pill.badge == Badge::Failed {
                let symbol = symbol(true);
                bar::hover(symbol, prev::fl!("tab-save-failed"))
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
            // the pointer's tab (wish 191).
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

    let finder_label = if cfg!(target_os = "macos") {
        "Open from Finder…"
    } else {
        "Open File…"
    };
    let shortcut = prev::shortcuts::label(prev::shortcuts::Action::NewTab).unwrap_or_default();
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
    container(panel).padding(Padding {
        top: 2.0,
        right: 6.0,
        bottom: 0.0,
        left: 0.0,
    })
    .into()
}

fn measure(content: &str, font: iced::Font) -> f32 {
    Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(12.0),
        line_height: text::LineHeight::default(),
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

impl Widget<StripMessage, Theme, iced::Renderer> for Row<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pointer>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pointer::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, HEIGHT.into())
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.resolve(Fill, HEIGHT, Size::ZERO);
        let places = self.places();
        let mut nodes = Vec::with_capacity(self.children.len());
        for (index, (children, states)) in self
            .children
            .chunks_mut(2)
            .zip(tree.children.chunks_mut(2))
            .enumerate()
        {
            if index == self.pills.len() {
                let bounds = self.geometry.plus(Point::ORIGIN);
                nodes.push(place(&mut children[0], &mut states[0], renderer, bounds));
                break;
            }
            // A tab pulled out of the row keeps its parts, out of sight.
            let pill = places[index].map_or_else(
                || rect(-10_000.0, 4.0, self.geometry.pill, PILL_HEIGHT),
                |place| self.geometry.pill(place, Point::ORIGIN),
            );
            nodes.push(place(
                &mut children[0],
                &mut states[0],
                renderer,
                rect(pill.x + 24.0, pill.y, pill.width - 48.0, PILL_HEIGHT),
            ));
            nodes.push(place(
                &mut children[1],
                &mut states[1],
                renderer,
                rect(pill.x + pill.width - 20.0, pill.y + 6.0, 12.0, 12.0),
            ));
        }
        layout::Node::with_children(size, nodes)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let at = bounds.position();
        self.strip.bounds.set(bounds.intersection(viewport));
        let well = bar::tab_well(theme);
        let opacity = self.strip.opacity();
        quad(renderer, bounds, 0.0, well);
        // While a tab is carried, no tab under it lights up as pointed at.
        let carried = self
            .strip
            .drag
            .get()
            .filter(|drag| drag.lifted)
            .map(|drag| drag.doc);
        let hit = if carried.is_some() || self.strip.incoming().is_some() {
            None
        } else {
            self.hit(bounds, cursor)
        };
        let places = self.places();
        let held = self.strip.pressed.get();
        let row = self.geometry.row(at);
        let children: Vec<_> = self
            .children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .collect();
        if let Some(clip) = row.intersection(viewport) {
            renderer.with_layer(clip, |renderer| {
                // The carried tab is drawn raised above the row, by
                // `overlay`, over the ones sliding aside.
                let edges = self.strip.edges.get() * opacity;
                let order =
                    (0..self.pills.len()).filter(|&index| Some(self.pills[index].doc) != carried);
                for index in order {
                    let pill = &self.pills[index];
                    let Some(place) = places[index] else {
                        continue;
                    };
                    // Laid out at its place; drawn where it has got to.
                    let home = self.geometry.pill(place, at);
                    let bounds = self
                        .strip
                        .drawn(pill.doc)
                        .map_or(home, |drawn| drawn + Vector::new(at.x, at.y));
                    let shift = bounds.x - home.x;
                    let hover = matches!(hit, Some(Hit::Pill(i) | Hit::Close(i)) if i == index);
                    // While a tab is carried, each tab shows where it
                    // begins and ends (wish 170).
                    if edges > 0.0 && index != self.active {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds,
                                border: Border {
                                    color: bar::tab_outline(theme).scale_alpha(edges),
                                    width: 1.0,
                                    radius: 7.0.into(),
                                },
                                ..renderer::Quad::default()
                            },
                            bar::tab_hover(theme, false).scale_alpha(edges),
                        );
                    }
                    if index == self.active {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds,
                                border: Border {
                                    color: bar::tab_outline(theme).scale_alpha(opacity),
                                    width: 1.0,
                                    radius: 7.0.into(),
                                },
                                ..renderer::Quad::default()
                            },
                            bar::tab_active(theme).scale_alpha(opacity),
                        );
                    }
                    if hover {
                        let press = held == Some(Press::Pill(pill.doc));
                        quad(
                            renderer,
                            bounds,
                            7.0,
                            bar::tab_hover(theme, press).scale_alpha(opacity),
                        );
                    }
                    if hover || index == self.active {
                        let close = close_at(bounds);
                        if hit == Some(Hit::Close(index)) && !pill.closing {
                            let press = held == Some(Press::Close(pill.doc));
                            quad(
                                renderer,
                                close,
                                8.0,
                                bar::tab_hover(theme, press).scale_alpha(opacity),
                            );
                        }
                        cross(
                            renderer,
                            close,
                            bar::ink(theme)
                                .scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 }),
                        );
                    }
                    let name = if index == self.active {
                        bar::title(theme)
                    } else {
                        bar::ink(theme)
                    };
                    let name = name.scale_alpha(opacity * if pill.closing { 0.5 } else { 1.0 });
                    let shown = Rectangle {
                        x: clip.x - shift,
                        ..clip
                    };
                    renderer.with_translation(Vector::new(shift, 0.0), |renderer| {
                        for (&((widget, state), layout), color) in children
                            [2 * index..2 * index + 2]
                            .iter()
                            .zip([name, bar::accent(theme).scale_alpha(opacity)])
                        {
                            widget.as_widget().draw(
                                state,
                                renderer,
                                theme,
                                &renderer::Style { text_color: color },
                                layout,
                                cursor,
                                &shown,
                            );
                        }
                    });
                    if pill.badge == Badge::Dirty {
                        quad(
                            renderer,
                            rect(bounds.x + bounds.width - 14.0, bounds.y + 9.0, 6.0, 6.0),
                            3.0,
                            bar::accent(theme).scale_alpha(opacity),
                        );
                    }
                }
            });
            let fade_area = rect(row.x, row.y, row.width, HEIGHT - 1.0);
            if (self.geometry.faded_left() || self.geometry.faded_right())
                && let Some(fade_clip) = fade_area.intersection(viewport)
            {
                // Draw edge fades in a subsequent layer above the scrolling row
                // so they cover clipped tab text (which iced renders after quads
                // within the same layer) without touching the 1-pt bottom hairline.
                renderer.with_layer(fade_clip, |renderer| {
                    let width = FADE.min(row.width);
                    if self.geometry.faded_left() {
                        fade(
                            renderer,
                            rect(row.x, row.y, width, HEIGHT - 1.0),
                            well,
                            false,
                        );
                    }
                    if self.geometry.faded_right() {
                        fade(
                            renderer,
                            rect(row.x + row.width - width, row.y, width, HEIGHT - 1.0),
                            well,
                            true,
                        );
                    }
                });
            }
        }
        if hit == Some(Hit::Plus) || self.strip.plus_menu != PlusMenu::Closed {
            quad(
                renderer,
                self.geometry.plus(at),
                7.0,
                bar::tab_hover(
                    theme,
                    held == Some(Press::Plus(self.active_doc()))
                        || self.strip.plus_menu == PlusMenu::Pinned,
                )
                .scale_alpha(opacity),
            );
        }
        if let Some(&((widget, state), layout)) = children.get(2 * self.pills.len()) {
            widget.as_widget().draw(
                state,
                renderer,
                theme,
                &renderer::Style {
                    text_color: bar::ink(theme).scale_alpha(opacity),
                },
                layout,
                cursor,
                viewport,
            );
        }
        quad(
            renderer,
            rect(bounds.x, bounds.y + HEIGHT - 1.0, bounds.width, 1.0),
            0.0,
            bar::scrolled_edge(theme, 1.0),
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StripMessage>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let position = cursor.position_over(bounds);
        let was_over = self.strip.over.replace(position.is_some());
        let row = self.geometry.row(bounds.position());
        let hit = self.hit(bounds, cursor);
        let state = tree.state.downcast_mut::<Pointer>();
        if matches!(event, Event::Window(iced::window::Event::RedrawRequested(_))) {
            // Tabs can slide under a stationary pointer.
            state.hover = hit;
        }
        let mut publish = None;
        // A lifted tab changes the overlay group even when its slot stays
        // None (a direct pull out of the row, or a lost release).
        let drag_layout = || {
            self.strip.drag.get().filter(|drag| drag.lifted)
                .map(|drag| (drag.pulled, drag.slot))
        };
        let before = drag_layout();
        // The pointer moves with the button up. The Mac sends a move with
        // each release, just before it, when the button already reads up;
        // so this waits for the frame after. If no release came by then, it
        // was lost: the press and any drag end, so nothing follows the
        // pointer and the next release goes where its press did.
        let waiting = self.strip.drag.get().is_some() || self.strip.pressed.get().is_some();
        if matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. }))
            && waiting
            && !left_button_down()
        {
            self.strip.up_seen.set(true);
            shell.request_redraw();
        }
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_))
        ) {
            self.strip.up_seen.set(false);
        }
        if matches!(
            event,
            Event::Window(iced::window::Event::RedrawRequested(_))
        ) && self.strip.up_seen.take()
            && waiting
            && !left_button_down()
        {
            if let Some(drag) = self.strip.drag.get().filter(|drag| drag.pulled) {
                shell.publish(StripMessage::Carry {
                    doc: drag.doc,
                    at: None,
                    grab: drag.grab,
                });
            }
            self.strip.end_drag();
            shell.request_redraw();
        }
        // Tabs sliding aside for one carried along the row, or home.
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event
            && self.tick(bounds.position(), *now, shell)
        {
            shell.request_redraw();
        }
        // Another window's tab coming up in its gap, or firming up there.
        if let Event::Window(iced::window::Event::RedrawRequested(now)) = event
            && self.strip.firm_up(*now)
        {
            shell.request_redraw();
        }
        match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if self.strip.opacity() < 1.0 =>
            {
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers
            }
            Event::Mouse(mouse::Event::CursorMoved { position: moved })
                if self.strip.drag.get().is_some() =>
            {
                if let Some(mut drag) = self.strip.drag.get() {
                    let at = *moved;
                    let was_pulled = drag.pulled;
                    drag.at = at;
                    drag.lifted |= at.distance(drag.from) > LIFT;
                    // In full screen a tab can still fill its own window’s blank pane.
                    drag.pulled = drag.lifted && (self.detach.is_some() || self.strip.defer_selection.get()) && beyond_row(bounds, at);
                    // Over its own window, the app decides where it goes.
                    let window =
                        Rectangle::new(Point::ORIGIN, self.detach.unwrap_or(Size::INFINITE));
                    drag.out = drag.pulled && !window.contains(at);
                    // Off the row (in full screen, where nothing is pulled
                    // out), letting go leaves the order as it was.
                    drag.slot = (drag.lifted && !drag.pulled && !beyond_row(bounds, at))
                        .then(|| {
                            let origin = bounds.position();
                            self.slot_at(self.carried_x(&drag, origin), origin)
                        })
                        .flatten();
                    self.strip.drag.set(Some(drag));
                    // Out of the row, the app follows it over its windows,
                    // whose rows open a gap for it (wish 164); back in, or
                    // let go, they close up.
                    if drag.pulled || was_pulled {
                        publish = Some(StripMessage::Carry {
                            doc: drag.doc,
                            at: drag.pulled.then_some(at),
                            grab: drag.grab,
                        });
                    }
                }
                shell.request_redraw();
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) if self.strip.drag.get().is_some_and(|drag| drag.lifted) => {
                if let Some(drag) = self.strip.drag.take().filter(|drag| drag.pulled) {
                    publish = Some(StripMessage::Carry {
                        doc: drag.doc,
                        at: None,
                        grab: drag.grab,
                    });
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let now_plus = hit == Some(Hit::Plus);
                if now_plus != state.over_plus {
                    state.over_plus = now_plus;
                    if now_plus && self.strip.plus_menu == PlusMenu::Closed {
                        publish = Some(StripMessage::PlusHover(self.active_doc()));
                    }
                }
                let previous = std::mem::replace(&mut state.hover, hit);
                if previous != hit || was_over != position.is_some() || waiting {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if position.is_some() => {
                let (x, y, factor) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x, y, 32.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y, 1.0),
                };
                let delta = if x.abs() > y.abs() { x } else { y };
                let next =
                    (self.geometry.scroll - delta * factor).clamp(0.0, self.geometry.max_scroll);
                if (next - self.geometry.scroll).abs() > 0.01 {
                    publish = Some(StripMessage::Scroll(self.active_doc(), next));
                }
                shell.capture_event();
            }
            // A new press: any earlier one on the row is over, its release
            // lost, and this press's release is not the row's.
            Event::Mouse(mouse::Event::ButtonPressed(_)) if position.is_none() => {
                self.strip.end_drag();
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if position.is_some() => {
                self.strip.end_drag();
                let secondary = *button == mouse::Button::Right
                    || (cfg!(target_os = "macos") && state.modifiers.control());
                if secondary {
                    if let (Some(Hit::Pill(index) | Hit::Close(index)), Some(at)) = (hit, position) {
                        publish = Some(StripMessage::Context(self.pills[index].doc, at));
                    }
                } else if *button == mouse::Button::Left {
                    match hit {
                        Some(Hit::Pill(index)) => {
                            let doc = self.pills[index].doc;
                            self.strip.pressed.set(Some(Press::Pill(doc)));
                            // A tab wholly in view stays under the pointer
                            // when chosen: the row keeps its place rather
                            // than following it (wish 171).
                            let pill = self.geometry.pill(index, bounds.position());
                            let row = self.geometry.row(bounds.position());
                            let whole = pill.x >= row.x - 0.5
                                && pill.x + pill.width <= row.x + row.width + 0.5;
                            self.strip
                                .kept_scroll
                                .set(whole.then_some((doc, self.geometry.scroll)));
                            if !self.pills[index].closing
                                && let Some(at) = position
                            {
                                let pill = self.geometry.pill(index, bounds.position());
                                self.strip.drag.set(Some(TabDrag {
                                    doc,
                                    from: at,
                                    at,
                                    grab: at - pill.position(),
                                    size: pill.size(),
                                    lifted: false,
                                    pulled: false,
                                    out: false,
                                    slot: None,
                                }));
                            }
                            if !self.strip.defer_selection.get() { publish = Some(StripMessage::Select(doc)); }
                        }
                        Some(Hit::Close(index)) if !self.pills[index].closing => {
                            self.strip
                                .pressed
                                .set(Some(Press::Close(self.pills[index].doc)));
                        }
                        Some(Hit::Plus) => {
                            self.strip.pressed.set(Some(Press::Plus(self.active_doc())))
                        }
                        _ => {}
                    }
                }
                shell.capture_event();
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let dragged = self.strip.drag.take();
                if let Some(press) = self.strip.pressed.take() {
                    publish = match (hit, press) {
                        (Some(Hit::Pill(index)), Press::Pill(doc)) if self.strip.defer_selection.get() && self.pills[index].doc == doc && dragged.is_none_or(|d| !d.lifted) => Some(StripMessage::Select(doc)),
                        (Some(Hit::Close(index)), Press::Close(doc))
                            if self.pills[index].doc == doc && !self.pills[index].closing =>
                        {
                            Some(StripMessage::Close(doc))
                        }
                        (Some(Hit::Plus), Press::Plus(doc)) if self.active_doc() == doc => {
                            Some(StripMessage::PlusTogglePin(doc))
                        }
                        _ => None,
                    };
                    shell.capture_event();
                    shell.request_redraw();
                }
                // Let go along the row, over another tab's place: it goes
                // there (wish 165).
                if let Some(drag) = dragged
                    && drag.lifted
                    && !drag.pulled
                    && let Some(to) = drag.slot
                    && let Some(from) = self.pills.iter().position(|pill| pill.doc == drag.doc)
                    && to != from
                {
                    publish = Some(StripMessage::Reorder { doc: drag.doc, to });
                    shell.capture_event();
                }
                if dragged.is_some_and(|drag| drag.lifted) {
                    shell.request_redraw();
                }
                // Let go away from the row: the app sees where, over which
                // window's row or page, or over none (wish 144), and takes
                // the tab there or leaves it. A drag that came back to the
                // row ends as its click did.
                if let Some(drag) = dragged
                    && drag.pulled
                    && self.pills.iter().any(|pill| pill.doc == drag.doc)
                {
                    let at = cursor.position().unwrap_or(drag.at);
                    publish = Some(StripMessage::DragOut {
                        doc: drag.doc,
                        from: drag.from,
                        to: at,
                    });
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
        if drag_layout() != before {
            shell.invalidate_layout();
        }
        if let Some(message) = publish {
            shell.publish(message);
        }
        let row_clip = row.intersection(viewport).unwrap_or_default();
        // While a tab is carried, the tabs under it are not pointed at: no
        // hover card opens over the drag (wish 166), and one already open
        // closes. They see the pointer again once it is let go.
        let carried = self.strip.drag.get().is_some_and(|drag| drag.lifted);
        for (index, ((child, state), layout)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
        {
            let plus = index == self.pills.len() * 2;
            let clip = if plus { *viewport } else { row_clip };
            let cursor = if !carried && cursor.is_over(clip) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            child.as_widget_mut().update(
                state, event, layout, cursor, renderer, clipboard, shell, &clip,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.strip.drag.get().is_some_and(|drag| drag.lifted) {
            mouse::Interaction::Grabbing
        } else if self.hit(layout.bounds(), cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, StripMessage, Theme, iced::Renderer>> {
        let row = self.geometry.row(layout.bounds().position());
        let clip = row.intersection(viewport).unwrap_or_default();
        let ghost = self
            .strip
            .drag
            .get()
            .filter(|drag| drag.pulled)
            .and_then(|drag| {
                let pill = self.pills.iter().find(|pill| pill.doc == drag.doc)?;
                let label =
                    self.strip
                        .label(pill, (drag.size.width - 48.0).max(0.0), bar::name_font());
                Some(overlay::Element::new(Box::new(Ghost {
                    strip: self.strip,
                    label,
                })))
            });
        // The tab carried along this row, or another window's tab over the
        // gap opened for it: raised on a soft shadow above the row, which
        // would clip the shadow (wish 170).
        let origin = layout.bounds().position() + translation;
        let carried = self.carried().map(|drag| drag.doc).and_then(|doc| {
            let pill = self.pills.iter().find(|pill| pill.doc == doc)?.clone();
            Some(vec![(pill, self.strip.drawn(doc)?)])
        });
        // Every tab a window brings, each where it waits (wish 191).
        let waiting = || {
            let Mode::Incoming(..) = self.mode else {
                return Vec::new();
            };
            let Some(incoming) = self.strip.incoming.borrow().clone() else {
                return Vec::new();
            };
            incoming
                .members()
                .into_iter()
                .filter_map(|(doc, name)| {
                    let drawn = self.strip.drawn(doc)?;
                    let pill = Pill {
                        doc,
                        name,
                        folder: None,
                        closing: false,
                        badge: Badge::None,
                    };
                    Some((pill, drawn))
                })
                .collect()
        };
        let incoming_strength = self.strip.incoming_strength.get();
        let raised: Vec<_> = carried
            .unwrap_or_else(waiting)
            .into_iter()
            .map(|(pill, drawn)| {
                let label =
                    self.strip
                        .label(&pill, (drawn.width - 48.0).max(0.0), bar::name_font());
                let opacity = if self.carried().is_some_and(|drag| drag.doc == pill.doc) {
                    1.0
                } else {
                    incoming_strength
                };
                overlay::Element::new(Box::new(Raised {
                    pill: drawn + Vector::new(origin.x, origin.y),
                    label,
                    opacity,
                }))
            })
            .collect();
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .enumerate()
            .filter_map(|(index, ((child, state), layout))| {
                let viewport = if index == self.pills.len() * 2 {
                    viewport
                } else {
                    &clip
                };
                child
                    .as_widget_mut()
                    .overlay(state, layout, renderer, viewport, translation)
            })
            .chain(ghost)
            .chain(raised)
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

/// A picture of the tab being dragged out, under the pointer, drawn above
/// everything in the window. It takes no events, so the strip below goes
/// on following the pointer.
struct Ghost<'a> {
    strip: &'a Strip,
    label: String,
}

impl overlay::Overlay<StripMessage, Theme, iced::Renderer> for Ghost<'_> {
    fn layout(&mut self, _: &iced::Renderer, bounds: Size) -> layout::Node {
        layout::Node::new(bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
    ) {
        let Some(drag) = self.strip.drag.get().filter(|drag| drag.pulled) else {
            return;
        };
        // A picture of the tab's whole window follows the pointer instead.
        if self.strip.previewed.get() {
            return;
        }
        let pill = Rectangle::new(drag.at - drag.grab, drag.size);
        let opacity = if drag.out { 1.0 } else { GHOST_OVER_WINDOW };
        renderer.with_layer(layout.bounds(), |renderer| {
            floating_pill(renderer, theme, pill, self.label.clone(), opacity);
        });
    }
}

/// A tab carried along a tab row, raised above it on a soft shadow.
struct Raised {
    pill: Rectangle,
    label: String,
    opacity: f32,
}

impl overlay::Overlay<StripMessage, Theme, iced::Renderer> for Raised {
    fn layout(&mut self, _: &iced::Renderer, bounds: Size) -> layout::Node {
        layout::Node::new(bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
    ) {
        renderer.with_layer(layout.bounds(), |renderer| {
            floating_pill(renderer, theme, self.pill, self.label.clone(), self.opacity);
        });
    }
}

/// A tab held by the pointer: raised on a soft shadow, its name in the
/// selected tab's ink.
fn floating_pill(
    renderer: &mut iced::Renderer,
    theme: &Theme,
    pill: Rectangle,
    label: String,
    opacity: f32,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds: pill,
            border: Border {
                color: bar::tab_outline(theme).scale_alpha(opacity),
                width: 1.0,
                radius: 7.0.into(),
            },
            shadow: Shadow {
                color: Color::BLACK.scale_alpha(0.22 * opacity),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 12.0,
            },
            ..renderer::Quad::default()
        },
        bar::tab_active(theme).scale_alpha(opacity),
    );
    renderer.fill_text(
        text::Text {
            content: label,
            bounds: Size::new((pill.width - 48.0).max(0.0), PILL_HEIGHT),
            size: Pixels(12.0),
            line_height: text::LineHeight::default(),
            font: bar::name_font(),
            align_x: text::Alignment::Center,
            align_y: iced::alignment::Vertical::Center,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        },
        pill.center(),
        bar::title(theme).scale_alpha(opacity),
        pill,
    );
}

fn place(
    child: &mut Element<'_, StripMessage>,
    state: &mut Tree,
    renderer: &iced::Renderer,
    bounds: Rectangle,
) -> layout::Node {
    let size = bounds.size();
    child
        .as_widget_mut()
        .layout(state, renderer, &layout::Limits::new(size, size))
        .move_to(bounds.position())
}

fn quad(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    radius: f32,
    color: impl Into<Background>,
) {
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: border::rounded(radius),
            ..Default::default()
        },
        color,
    );
}

fn cross(renderer: &mut iced::Renderer, bounds: Rectangle, ink: Color) {
    let mut frame = canvas::Frame::new(renderer, bounds.size());
    for (from, to) in [
        (Point::new(4.0, 4.0), Point::new(12.0, 12.0)),
        (Point::new(12.0, 4.0), Point::new(4.0, 12.0)),
    ] {
        frame.stroke(
            &canvas::Path::line(from, to),
            canvas::Stroke::default().with_width(1.25).with_color(ink),
        );
    }
    renderer.with_translation(Vector::new(bounds.x, bounds.y), |renderer| {
        renderer.draw_geometry(frame.into_geometry());
    });
}

fn fade(renderer: &mut iced::Renderer, bounds: Rectangle, well: Color, right: bool) {
    let (start, end) = if right {
        (well.scale_alpha(0.0), well)
    } else {
        (well, well.scale_alpha(0.0))
    };
    let gradient = iced::gradient::Linear::new(iced::Radians::PI.0 / 2.0)
        .add_stop(0.0, start)
        .add_stop(1.0, end);
    quad(renderer, bounds, 0.0, Background::Gradient(gradient.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_tabs_at_420_pin_plus_and_only_fade_clipped_edges() {
        let mut strip = Strip::default();
        strip.show_active();
        let start = Geometry::new(420.0, 12, 0, &strip);
        let middle = Geometry::new(420.0, 12, 6, &strip);
        let end = Geometry::new(420.0, 12, 11, &strip);
        assert_eq!(middle.pill, 112.0);
        assert_eq!(middle.area, 376.0);
        assert_eq!(middle.plus(Point::ORIGIN), start.plus(Point::ORIGIN));
        assert_eq!(middle.plus(Point::ORIGIN).x, 388.0);
        assert!(!start.faded_left() && start.faded_right());
        assert!(middle.faded_left() && middle.faded_right());
        assert!(end.faded_left() && !end.faded_right());
        let selected = middle.pill(6, Point::ORIGIN);
        assert!(selected.x >= 16.0 && selected.x + selected.width <= 376.0);
        let fit = Geometry::new(420.0, 2, 0, &strip);
        assert_eq!(fit.pill, 187.0);
        assert!(!fit.faded_left() && !fit.faded_right());
    }

    use iced::advanced::renderer::Headless as _;
    use iced_runtime::user_interface::{Cache, UserInterface};

    const WINDOW: Size = Size::new(800.0, 600.0);
    /// On the second of two tabs, in an 800 pt window: tabs 377 pt wide
    /// from x = 8 and x = 387, 24 pt tall from y = 4.
    const ON_SECOND: Point = Point::new(487.0, 16.0);

    fn pills() -> Vec<Pill> {
        ["First form.pdf", "Second form.pdf"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| Pill {
                doc: DocId(index as u64 + 1),
                name: name.into(),
                folder: None,
                closing: false,
                badge: Badge::None,
            })
            .collect()
    }

    enum Step {
        Press(Point),
        Move(Point),
        Leave,
        Escape,
        Release,
        /// A frame drawn this many milliseconds after the gesture began.
        Redraw(u64),
    }

    /// Runs `steps` through the strip at the top of a window as iced
    /// does, a new view for each event, and gives what the strip asked
    /// for, and whether a picture of the tab was drawn over the window
    /// after each step.
    fn gesture(strip: &Strip, detach: bool, steps: &[Step]) -> (Vec<StripMessage>, Vec<bool>) {
        gesture_over(strip, pills(), 1, detach, steps)
    }

    /// As [`gesture`], over the tabs `pills` with the one at `active` shown.
    fn gesture_over(
        strip: &Strip,
        pills: Vec<Pill>,
        active: usize,
        detach: bool,
        steps: &[Step],
    ) -> (Vec<StripMessage>, Vec<bool>) {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut cache = Cache::default();
        let mut cursor = mouse::Cursor::Unavailable;
        let mut messages = Vec::new();
        let mut ghosts = Vec::new();
        let began = Instant::now();
        for step in steps {
            let event = match *step {
                Step::Press(at) => {
                    cursor = mouse::Cursor::Available(at);
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                }
                Step::Move(at) => {
                    cursor = mouse::Cursor::Available(at);
                    Event::Mouse(mouse::Event::CursorMoved { position: at })
                }
                Step::Leave => {
                    cursor = mouse::Cursor::Unavailable;
                    Event::Mouse(mouse::Event::CursorLeft)
                }
                Step::Escape => Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                    physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                    location: keyboard::Location::Standard,
                    modifiers: keyboard::Modifiers::empty(),
                    text: None,
                    repeat: false,
                }),
                Step::Release => Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Step::Redraw(ms) => Event::Window(iced::window::Event::RedrawRequested(
                    began + Duration::from_millis(ms),
                )),
            };
            let view = iced::widget::column![
                view(
                    strip,
                    pills.clone(),
                    active,
                    Vec::new(),
                    detach.then_some(WINDOW),
                    true,
                ),
                space().height(Fill)
            ];
            let mut ui = UserInterface::build(view, WINDOW, cache, &mut renderer);
            let ghost = || strip.dragging().is_some_and(|drag| drag.pulled);
            let was_pulled = ghost();
            let (state, _) = ui.update(
                &[event],
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            if ghost() != was_pulled {
                assert!(state.has_layout_changed(), "the floating tab changed");
            }
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
            ui.draw(
                &mut renderer,
                &theme,
                &renderer::Style {
                    text_color: Color::BLACK,
                },
                cursor,
            );
            ghosts.push(ghost());
            cache = ui.into_cache();
        }
        (messages, ghosts)
    }

    fn dragged_out(messages: &[StripMessage]) -> Option<(DocId, Point, Point)> {
        messages.iter().find_map(|message| match *message {
            StripMessage::DragOut { doc, from, to } => Some((doc, from, to)),
            _ => None,
        })
    }

    fn reordered(messages: &[StripMessage]) -> Vec<(DocId, usize)> {
        messages
            .iter()
            .filter_map(|message| match *message {
                StripMessage::Reorder { doc, to } => Some((doc, to)),
                _ => None,
            })
            .collect()
    }

    fn selected(messages: &[StripMessage]) -> Vec<DocId> {
        messages
            .iter()
            .filter_map(|message| match *message {
                StripMessage::Select(doc) => Some(doc),
                _ => None,
            })
            .collect()
    }

    /// Wish 144's last check: a short drag that stays in the tab bar only
    /// selects the tab, as a click does; so does one that comes back to
    /// the bar, or that Escape ends.
    #[test]
    fn a_drag_that_stays_in_the_tab_row_only_selects_the_tab() {
        let near = |dx: f32, dy: f32| Point::new(ON_SECOND.x + dx, ON_SECOND.y + dy);
        for (what, steps) in [
            ("a click", vec![Step::Press(ON_SECOND), Step::Release]),
            (
                "a short drag",
                vec![
                    Step::Press(ON_SECOND),
                    Step::Move(near(3.0, 2.0)),
                    Step::Release,
                ],
            ),
            (
                // Less than half a tab along: its middle is still over its
                // own place.
                "a drag along the row that stays over its own place",
                vec![
                    Step::Press(ON_SECOND),
                    Step::Move(near(-150.0, 4.0)),
                    Step::Release,
                ],
            ),
            (
                // The strip ends at y = 32; 24 pt below it is y = 56.
                "a drag 22 pt under the row",
                vec![
                    Step::Press(ON_SECOND),
                    Step::Move(Point::new(487.0, 54.0)),
                    Step::Release,
                ],
            ),
            (
                "a drag out and back",
                vec![
                    Step::Press(ON_SECOND),
                    Step::Move(Point::new(487.0, 300.0)),
                    Step::Move(Point::new(480.0, 20.0)),
                    Step::Release,
                ],
            ),
            // Let go over its own window's page, the tab is reported to
            // the app, which gives it a window of its own when that window
            // is the front one there and keeps other tabs (wish 184,
            // `tab_move_tests`).
            (
                "a drag out that Escape ends",
                vec![
                    Step::Press(ON_SECOND),
                    Step::Move(Point::new(487.0, 300.0)),
                    Step::Escape,
                    Step::Release,
                ],
            ),
        ] {
            let strip = Strip::default();
            let (messages, _) = gesture(&strip, true, &steps);
            assert_eq!(selected(&messages), [DocId(2)], "{what}");
            assert_eq!(dragged_out(&messages), None, "{what}");
            assert_eq!(reordered(&messages), [], "{what}");
            assert_eq!(strip.dragging(), None, "{what} left a drag behind");
        }
    }

    /// Wish 165: a tab carried along its row and let go with its middle
    /// over another tab's place takes that place, windowed and in full
    /// screen; no window opens. Each tab is 377 pt wide, 2 pt apart.
    #[test]
    fn a_tab_carried_along_the_row_takes_the_place_it_is_let_go_over() {
        const ON_FIRST: Point = Point::new(100.0, 16.0);
        for (what, detach, press, to, expect) in [
            (
                "the second tab, carried left",
                true,
                ON_SECOND,
                Point::new(187.0, 20.0),
                (DocId(2), 0),
            ),
            (
                "the first tab, carried right",
                true,
                ON_FIRST,
                Point::new(400.0, 12.0),
                (DocId(1), 1),
            ),
            (
                "the second tab, carried left in full screen",
                false,
                ON_SECOND,
                Point::new(187.0, 20.0),
                (DocId(2), 0),
            ),
            (
                // Over the row's end, past the last place: the last place.
                "the first tab, carried past the row's end",
                true,
                ON_FIRST,
                Point::new(790.0, 16.0),
                (DocId(1), 1),
            ),
        ] {
            let strip = Strip::default();
            let (messages, ghosts) = gesture(
                &strip,
                detach,
                &[
                    Step::Press(press),
                    Step::Move(Point::new((press.x + to.x) / 2.0, to.y)),
                    Step::Move(to),
                    Step::Release,
                ],
            );
            assert_eq!(selected(&messages), [expect.0], "{what}");
            assert_eq!(reordered(&messages), [expect], "{what}");
            assert_eq!(dragged_out(&messages), None, "{what}");
            assert_eq!(ghosts, [false; 4], "{what}: a picture left the row");
            assert_eq!(strip.dragging(), None, "{what} left a drag behind");
        }
        // Pulled out of the row and back before letting go: it still
        // takes the place it is let go over.
        let strip = Strip::default();
        let (messages, ghosts) = gesture(
            &strip,
            true,
            &[
                Step::Press(ON_SECOND),
                Step::Move(Point::new(300.0, 300.0)),
                Step::Move(Point::new(187.0, 16.0)),
                Step::Release,
            ],
        );
        assert_eq!(reordered(&messages), [(DocId(2), 0)]);
        assert_eq!(ghosts, [false, true, false, false]);
        // Escape ends the carry: the tab stays where it was.
        let strip = Strip::default();
        let (messages, _) = gesture(
            &strip,
            true,
            &[
                Step::Press(ON_SECOND),
                Step::Move(Point::new(187.0, 16.0)),
                Step::Escape,
                Step::Release,
            ],
        );
        assert_eq!(reordered(&messages), []);
    }

    /// Wish 165: while a tab is carried along the row it stays under the
    /// pointer and the tab whose place it would take slides aside by one
    /// place; let go, the order changes and nothing jumps: each tab goes on
    /// from where it is drawn to its new place. With Reduce Motion or not,
    /// as other tests may change it meanwhile. Each place is 379 pt on from
    /// the last, the first at 8.
    #[test]
    fn tabs_slide_aside_for_a_carried_tab_and_home_after() {
        let strip = Strip::default();
        let frames = |from: u64| (0..40).map(move |frame| Step::Redraw(from + frame * 16));
        let at = |doc: u64| strip.drawn(DocId(doc)).map(|drawn| drawn.x);
        let mut steps = vec![Step::Press(ON_SECOND), Step::Move(Point::new(187.0, 20.0))];
        steps.extend(frames(0));
        let _ = gesture(&strip, true, &steps);
        // Grabbed 100 pt into the second tab: drawn at 87, under the
        // pointer; the first tab has slid to the second place.
        assert_eq!(at(2), Some(87.0));
        assert_eq!(at(1), Some(387.0));
        assert!(!strip.sliding());

        // Let go: the app puts the second tab first, and the row is drawn
        // in that order.
        let (messages, _) = gesture(&strip, true, &[Step::Release]);
        assert_eq!(reordered(&messages), [(DocId(2), 0)]);
        let mut swapped = pills();
        swapped.reverse();
        let _ = gesture_over(&strip, swapped.clone(), 0, true, &[Step::Redraw(700)]);
        assert_eq!(at(1), Some(387.0), "the first tab jumped");
        let first = at(2).unwrap();
        assert!(
            (8.0..=87.0).contains(&first),
            "the carried tab jumped to {first}"
        );
        let _ = gesture_over(&strip, swapped, 0, true, &frames(716).collect::<Vec<_>>());
        assert_eq!(at(2), Some(8.0));
        assert_eq!(at(1), Some(387.0));
        assert!(!strip.sliding(), "tabs still away from their places");
    }

    /// The trial window (9 Dec): the Mac sends a move with each release,
    /// just before it, when the button already reads up. That move must
    /// not end the drag before its release lands: the tab takes its new
    /// place. A move with the button up and no release by the next frame
    /// still ends it (the lost release of round 2, item 5).
    #[test]
    fn the_move_that_comes_with_a_release_does_not_end_the_drag() {
        let strip = Strip::default();
        BUTTON_DOWN.set(Some(true));
        let _ = gesture(
            &strip,
            true,
            &[Step::Press(ON_SECOND), Step::Move(Point::new(187.0, 20.0))],
        );
        BUTTON_DOWN.set(Some(false));
        let (messages, _) = gesture(
            &strip,
            true,
            &[Step::Move(Point::new(187.0, 20.0)), Step::Release],
        );
        assert_eq!(reordered(&messages), [(DocId(2), 0)]);
        assert_eq!(strip.dragging(), None);

        let strip = Strip::default();
        BUTTON_DOWN.set(Some(true));
        let _ = gesture(
            &strip,
            true,
            &[Step::Press(ON_SECOND), Step::Move(Point::new(187.0, 20.0))],
        );
        BUTTON_DOWN.set(Some(false));
        let (messages, ghosts) = gesture(
            &strip,
            true,
            &[
                Step::Move(Point::new(190.0, 300.0)),
                Step::Redraw(0),
                Step::Release,
            ],
        );
        BUTTON_DOWN.set(None);
        assert_eq!(reordered(&messages), []);
        assert_eq!(dragged_out(&messages), None);
        assert_eq!(strip.dragging(), None);
        assert_eq!(ghosts[1..], [false, false]);
    }

    /// The slide's pace: most of the way in 150 ms, never past its place,
    /// there at once with Reduce Motion.
    #[test]
    fn a_slide_eases_home_in_about_150_ms() {
        assert_eq!((SLIDE, FIRM_UP), (0.035, 0.03));
        let after = |ms: f32| ease(379.0, 0.0, ms / 1000.0, false);
        assert_eq!(after(0.0), 379.0);
        assert!(
            after(16.0) < 379.0 && after(16.0) > 200.0,
            "{}",
            after(16.0)
        );
        assert!(after(150.0) < 379.0 * 0.06, "{}", after(150.0));
        assert!(after(150.0) >= 0.0);
        assert_eq!(after(400.0), 0.0);
        assert_eq!(ease(379.0, 0.0, 0.0, true), 0.0);
        let rightwards = ease(-120.0, 379.0, 0.016, false);
        assert!(rightwards > -120.0 && rightwards < 379.0, "{rightwards}");
    }

    /// Pulled more than 24 pt from the row, a picture of the tab follows
    /// the pointer; let go outside the window, the tab asks to leave, with
    /// where its press began and where it was let go.
    #[test]
    fn a_tab_pulled_out_of_the_window_and_let_go_asks_to_leave() {
        for (what, to, leave) in [
            (
                "out of the window, above it",
                Point::new(-40.0, -60.0),
                true,
            ),
            (
                "past the window's right edge",
                Point::new(900.0, 16.0),
                true,
            ),
            ("below the window", Point::new(430.0, 640.0), true),
        ] {
            let strip = Strip::default();
            let mut steps = vec![
                Step::Press(ON_SECOND),
                Step::Move(Point::new(487.0, 30.0)),
                Step::Move(Point::new(487.0, 300.0)),
                Step::Move(to),
            ];
            if leave {
                steps.push(Step::Leave);
            }
            steps.push(Step::Release);
            let (messages, ghosts) = gesture(&strip, true, &steps);
            assert_eq!(selected(&messages), [DocId(2)], "{what}");
            assert_eq!(
                dragged_out(&messages),
                Some((DocId(2), ON_SECOND, to)),
                "{what}"
            );
            assert_eq!(ghosts[..4], [false, false, true, true], "{what}");
            assert_eq!(strip.dragging(), None, "{what} left a drag behind");
        }
    }

    /// In full screen, or on a tab being closed, a pull only selects.
    #[test]
    fn no_tab_leaves_in_full_screen_or_while_closing() {
        let steps = [
            Step::Press(ON_SECOND),
            Step::Move(Point::new(487.0, 300.0)),
            Step::Move(Point::new(-40.0, -60.0)),
            Step::Leave,
            Step::Release,
        ];
        let strip = Strip::default();
        let (messages, ghosts) = gesture(&strip, false, &steps);
        assert_eq!(selected(&messages), [DocId(2)]);
        assert_eq!(dragged_out(&messages), None);
        assert_eq!(reordered(&messages), []);
        assert_eq!(ghosts, [false; 5]);
    }

    /// Round 2 (Astra's panel): a press and release on a tab's close button
    /// closes it, in full screen too, even when the tab row is rebuilt
    /// between them, as Cove can do during a click.
    #[test]
    fn a_close_button_click_closes_the_tab_in_full_screen_too() {
        // The second tab's close button: 16 pt at x = 391, y = 8.
        let close = Point::new(399.0, 16.0);
        for detach in [true, false] {
            let (messages, _) = gesture(
                &Strip::default(),
                detach,
                &[Step::Press(close), Step::Release],
            );
            assert!(
                messages
                    .iter()
                    .any(|message| matches!(message, StripMessage::Close(DocId(2)))),
                "full screen {}: the click gave {messages:?}",
                !detach
            );
        }
    }

    #[test]
    fn a_tab_let_go_over_a_row_goes_to_the_nearest_gap() {
        let strip = Strip::default();
        assert_eq!(strip.drop_index(Point::new(100.0, 70.0), 2, 0), None);
        strip.bounds.set(Some(Rectangle::new(
            Point::new(0.0, 54.0),
            Size::new(800.0, HEIGHT),
        )));
        // Two tabs, 377 pt wide, from x = 8 and x = 387.
        for (x, index) in [
            (10.0, 0),
            (190.0, 0),
            (200.0, 1),
            (500.0, 1),
            (580.0, 2),
            (790.0, 2),
        ] {
            assert_eq!(
                strip.drop_index(Point::new(x, 70.0), 2, 0),
                Some(index),
                "x = {x}"
            );
        }
        assert_eq!(strip.drop_index(Point::new(500.0, 20.0), 2, 0), None);
        assert_eq!(strip.drop_index(Point::new(500.0, 200.0), 2, 0), None);
    }

    /// Wish 158: the hint's quieter line keeps WCAG AA contrast (4.5:1,
    /// the ratio of the lighter colour's luminance to the darker's) on the
    /// tooltip card, light and dark.
    #[test]
    fn tab_hint_line_is_quieter_but_readable() {
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let (card, ink) = ui::style::tooltip_colors(&ui::Scheme::of(&theme));
            let hint = bar::tip_hint(&theme);
            let shown = Color {
                r: hint.r * hint.a + card.r * (1.0 - hint.a),
                g: hint.g * hint.a + card.g * (1.0 - hint.a),
                b: hint.b * hint.a + card.b * (1.0 - hint.a),
                a: 1.0,
            };
            let hint_contrast = ui::scheme::contrast_ratio(shown, card);
            let name_contrast = ui::scheme::contrast_ratio(ink, card);
            assert!(hint_contrast >= 4.5, "dark {dark}: {hint_contrast:.2}");
            assert!(hint_contrast < name_contrast, "dark {dark}: not quieter");
        }
        assert_eq!(
            prev::fl!("tab-drag-out-hint"),
            "Drag out to open in a new window"
        );
    }
}
