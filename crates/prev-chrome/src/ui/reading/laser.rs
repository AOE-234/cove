//! Reading-side laser pointer overlay (zero-tessellation GPU ribbon mesh).
//!
//! Ephemeral pointing only: lives completely outside `PdfViewer::edit`, never
//! creates annotations, never touches Undo history, and never modifies or
//! dirties the document on disk. Can be toggled cleanly even while the Markup
//! toolbar is open.

#[cfg(any(test, feature = "test-support"))]
mod demo;
mod options_card;
mod overlay;
mod ribbon_mesh;
mod state;

pub use options_card::*;
pub use overlay::*;
pub use ribbon_mesh::*;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Mesh, Renderer as _, SolidVertex2D};
use iced::advanced::layout::Layout;
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::widget::{Column, Row, button, container, space, text};
use iced::{
    Center, Color, Element, Fill, Point, Rectangle, Renderer, Size, Theme, Transformation, Vector,
    mouse, window,
};
use prev_store::settings::{LaserSize, LaserTrailDuration};

use crate::ui::reading as bar;
use crate::ui::{self, Scheme};

mod flight;
use flight::Flight;

// Laser is a presentation tool, like the stroke and its fading tail.
// The default setting for moving panels, pages and menus is off.
// System Reduce Motion still disables flight in every reader on this UI thread.
thread_local! {
    static SYSTEM_MOTION: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub fn set_system_motion(allowed: bool) {
    SYSTEM_MOTION.set(allowed);
}

/// Seven vivid laser colors readable over bright white paper and dark themes alike.
pub const PRESETS: [([u8; 3], &str); 7] = [
    ([0xEA, 0x33, 0x23], "Red"),
    ([0xFF, 0x8A, 0x00], "Orange"),
    ([0xFF, 0xD0, 0x00], "Yellow"),
    ([0x28, 0xCD, 0x41], "Green"),
    ([0x0A, 0x84, 0xFF], "Blue"),
    ([0xBF, 0x5A, 0xF2], "Purple"),
    ([0xFF, 0x2D, 0x55], "Pink"),
];

pub const DEFAULT_COLOR: [u8; 3] = PRESETS[0].0;
const MAX_TRAIL_POINTS: usize = 768;
const MIN_STEP: f32 = 1.25;
const WAKE_LIFETIME: Duration = Duration::from_millis(160);
const WAKE_MAX_POINTS: usize = 48;
const WAKE_MIN_STEP: f32 = 0.75;
const WAKE_MAX_LENGTH: f32 = 56.0;
const WAKE_RESAMPLE_STEP: f32 = 1.0;
const WAKE_BODY_HALF_W: f32 = 6.0;
const WAKE_BODY_ALPHA: f32 = 0.48;
const WAKE_FEATHER: f32 = 1.25;
const TRAIL_CORE_HALF_W: f32 = 3.0;
const TRAIL_GLOW_HALF_W: f32 = 6.0;
const TRAIL_GLOW_GAP: f32 = 0.75;
const TRAIL_CORE_ALPHA: f32 = 1.0;
const TRAIL_GLOW_ALPHA: f32 = 0.16;
const CATMULL_CHORD_MAX: f32 = 0.5;
const CUSP_ANGLE_RAD: f32 = 100.0 * std::f32::consts::PI / 180.0;
const CUSP_CAP_SEGMENTS: usize = 10;
const LIGHT_DOT_LUMINANCE_THRESHOLD: f32 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Toggle,
    Button,
    CloseOptions,
    SetActive(bool),
    SetColor([u8; 3]),
    SetTail(bool),
    SetGravity(bool),
    SetDuration(LaserTrailDuration),
    SetSize(LaserSize),
    #[cfg(any(test, feature = "test-support"))]
    Press(Point),
    #[cfg(any(test, feature = "test-support"))]
    Move(Point),
    #[cfg(any(test, feature = "test-support"))]
    Release,
}

/// Oldest stroke first. A press always adds its own first point, even if it
/// lands on the end of the previous stroke.
#[derive(Debug, Clone, Default)]
struct Trail {
    strokes: VecDeque<Vec<(Point, Instant)>>,
}

impl Trail {
    fn len(&self) -> usize {
        self.strokes.iter().map(Vec::len).sum()
    }

    fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    fn clear(&mut self) {
        self.strokes.clear();
    }

    fn push(&mut self, pos: Point, now: Instant, new_stroke: bool) {
        if new_stroke || self.strokes.is_empty() {
            self.strokes.push_back(vec![(pos, now)]);
        } else if let Some(stroke) = self.strokes.back_mut() {
            if stroke
                .last()
                .is_some_and(|(last, _)| last.distance(pos) < MIN_STEP)
            {
                return;
            }
            stroke.push((pos, now));
        }

        if self.len() > MAX_TRAIL_POINTS {
            let oldest = self.strokes.front_mut().unwrap();
            oldest.remove(0);
            if oldest.is_empty() {
                self.strokes.pop_front();
            }
        }
    }

    fn prune(&mut self, now: Instant, lifetime: Duration) {
        self.strokes.retain_mut(|stroke| {
            let expired =
                stroke.partition_point(|(_, ts)| now.saturating_duration_since(*ts) >= lifetime);
            if expired == stroke.len() {
                return false;
            }
            // The segment crossing the cutoff can still be visible after a pause.
            stroke.drain(..expired.saturating_sub(1));
            true
        });
    }

    fn iter(&self) -> impl Iterator<Item = &[(Point, Instant)]> {
        self.strokes.iter().map(Vec::as_slice)
    }
}

#[derive(Debug, Clone)]
pub struct LaserState {
    pub active: bool,
    pub options_open: bool,
    pub color: [u8; 3],
    pub tail: bool,
    pub gravity: bool,
    pub duration: LaserTrailDuration,
    pub size: LaserSize,
    /// Incremented whenever the Laser is cleared or put away, so
    /// `LaserOverlayState` lets go of what it drew without a message.
    clear_seq: u64,
    /// What the picture tests show in place of the live dot and trail.
    #[cfg(any(test, feature = "test-support"))]
    demo: Option<demo::Demo>,
    /// From a press on a scroll bar or split control to its release:
    /// the Laser draws nothing and `veil` shows the arrow, wherever the
    /// pointer goes. Set by the Laser layer as it sees the press.
    bar_hold: std::cell::Cell<Option<Hold>>,
    /// The bars inside the page, such as a wide code block's, as last drawn.
    pub inside: InsideBars,
}

/// Where bars inside a page are in the window. They scroll with the page, so
/// `veil` empties this before each picture and each bar in view adds itself.
pub type InsideBars = std::rc::Rc<std::cell::RefCell<Vec<Rectangle>>>;

/// WCAG 2.1 relative luminance for an sRGB triple (0.0 = black, 1.0 = white).
pub fn relative_luminance(rgb: [u8; 3]) -> f32 {
    fn channel(byte: u8) -> f32 {
        let s = f32::from(byte) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// High-frequency interactive laser pointer state kept inside `LaserOverlay` so
/// mouse press, 120 Hz drags, moving orb wake, and trail fade animations repaint
/// directly via `shell.request_redraw()` without rebuilding `Prev::view()`.
#[derive(Default)]
struct LaserOverlayState {
    /// The real document pointer is never moved by an animation.
    cursor: Option<Point>,
    last_inside: Option<Point>,
    flight: Option<Flight>,
    dragging: bool,
    trail: Trail,
    wake: VecDeque<(Point, Instant)>,
    seen_clear_seq: u64,
}

/// What a press on a scroll bar's strip took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// A split divider, header or badge owns the gesture through release.
    Control,
    /// The bar itself: the press and the drag go through to it.
    Bar,
    /// A page bar's widened strip, left of where it takes hold: the press
    /// reaches nothing, as without the Laser the page would get it, so what
    /// follows it reaches nothing either.
    Strip,
}

impl LaserOverlayState {
    fn sync(&mut self, clear_seq: u64, tail: bool, paused: bool) {
        if self.seen_clear_seq != clear_seq {
            self.seen_clear_seq = clear_seq;
            self.hide();
            self.trail.clear();
        }
        if !tail {
            self.trail.clear();
        }
        if paused {
            self.hide();
        }
    }

    fn hide(&mut self) {
        self.cursor = None;
        self.last_inside = None;
        self.flight = None;
        self.dragging = false;
        self.wake.clear();
    }

    fn dot(&self) -> Option<Point> {
        self.flight.map(|f| f.point).or(self.cursor)
    }

    /// Crossing a toolbar or the scroll strip alone is not a window exit.
    fn over_controls(&mut self) -> bool {
        if self.cursor.take().is_none() && !self.dragging {
            return false;
        }
        self.dragging = false;
        self.flight = None;
        true
    }

    fn sync_motion(&mut self, enabled: bool) {
        if (!enabled || !SYSTEM_MOTION.get()) && self.flight.take().is_some() {
            self.wake.clear();
        }
    }

    fn leave_window(&mut self, now: Instant, size: Size, enabled: bool) {
        self.dragging = false;
        let last = self.cursor.take().or(self.last_inside.take());
        if !enabled || !SYSTEM_MOTION.get() {
            self.hide();
            return;
        }
        let Some(origin) = last else { return };
        let point = self.flight.map_or(origin, |flight| flight.point);
        let velocity = self
            .wake
            .iter()
            .find_map(|&(pos, time)| {
                let dt = now.saturating_duration_since(time).as_secs_f32();
                (0.008..0.095)
                    .contains(&dt)
                    .then(|| (point - pos) * (1. / dt))
            })
            .unwrap_or_default();
        self.flight = Some(Flight::launch(point, velocity, size, now));
        self.wake.clear();
    }

    fn animate(&mut self, now: Instant, size: Size, radius: f32) {
        if let Some(flight) = &mut self.flight {
            if !SYSTEM_MOTION.get() || flight.advance(now, size, radius, self.cursor) {
                self.flight = None;
                self.wake.clear();
            } else if flight.moving() {
                let pos = flight.point;
                self.push_wake(pos, now);
            }
        }
    }

    fn push_wake(&mut self, pos: Point, now: Instant) {
        if let Some((last, _)) = self.wake.back()
            && last.distance(pos) < WAKE_MIN_STEP
        {
            return;
        }
        self.wake.push_back((pos, now));
        while self.wake.len() > WAKE_MAX_POINTS {
            self.wake.pop_front();
        }
        self.prune_wake(now);
    }

    fn prune(&mut self, now: Instant, lifetime: Duration) {
        self.trail.prune(now, lifetime);
        self.prune_wake(now);
    }

    fn prune_wake(&mut self, now: Instant) {
        while let Some((_, ts)) = self.wake.front() {
            if now.saturating_duration_since(*ts) >= WAKE_LIFETIME {
                self.wake.pop_front();
            } else {
                break;
            }
        }
    }
}

fn core_color(rgb: [u8; 3]) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

struct LaserOverlay<'a> {
    state: &'a LaserState,
    /// True while a menu, popover, or sheet is open over the page: restores
    /// the normal system cursor and lets clicks go straight to the popover.
    paused: bool,
    pinch_zoom: bool,
    /// Where the scroll bars under the Laser sit in the window.
    /// Over a bar the Laser draws nothing and lets the pointer through,
    /// so the bar grows and the pointer shows; a press on the bar and the
    /// drag that follows go to the bar.
    bars: Vec<BarZone>,
    split: Option<SplitCanvases<'a>>,
}

/// One Laser spans both pages. Only the two drawn canvases belong to
/// it, leaving the divider and its adjacent scroll tracks interactive.
pub struct SplitCanvases<'a> {
    pub first: &'a std::cell::Cell<Rectangle>,
    pub second: &'a std::cell::Cell<Rectangle>,
    pub pointed: &'a ui::reading::split::Pointed,
}

impl<'a> From<&'a ui::reading::split::Bounds> for SplitCanvases<'a> {
    fn from(c: &'a ui::reading::split::Bounds) -> Self {
        Self {
            first: &c.first,
            second: &c.second,
            pointed: &c.pointed,
        }
    }
}

impl SplitCanvases<'_> {
    fn control(&self, point: Point) -> bool {
        let (a, b) = (self.first.get(), self.second.get());
        ui::reading::split::divider_zone(a, b).is_some_and(|zone| zone.contains(point))
    }
}

/// One scroll bar's place in the window: `over`, where the pointer belongs to
/// it (a page bar widens there), and `grab`, where a press takes hold of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarZone {
    pub over: Rectangle,
    pub grab: Rectangle,
}

/// The scroll bars one scroller shows, vertical then horizontal, as last laid
/// out. Kept by the window and read when it builds the Laser over them.
pub type NotedBars = std::cell::Cell<[Option<BarZone>; 2]>;

/// How far in from the scroller's edge each of its bars reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarReach {
    /// The vertical bar: where the pointer widens it, and where a press holds it.
    pub vertical_over: f32,
    pub vertical_grab: f32,
    /// The horizontal bar along the bottom.
    pub horizontal: f32,
}

/// `component::thin_scrollbar`: 6 points wide with a 2-point margin each side.
pub const THIN_BAR: f32 = 10.;

/// Every reader's page: the warm reading bar on the right, which widens
/// from 22 points and takes presses within 14, and a thin bar along the
/// bottom of a page zoomed wider than the window.
pub const READING: BarReach = BarReach {
    vertical_over: super::reading_scroll::ZONE,
    vertical_grab: super::reading_scroll::GRAB,
    horizontal: THIN_BAR,
};

impl BarReach {
    /// The bars a scroller laid out at `layout` shows: a vertical one when its
    /// content is taller than it, a horizontal one when wider.
    fn zones(self, layout: Layout<'_>) -> [Option<BarZone>; 2] {
        let bounds = layout.bounds();
        let Some(content) = layout.children().next().map(|c| c.bounds()) else {
            return [None, None];
        };
        let right = |width: f32| Rectangle {
            x: bounds.x + bounds.width - width,
            width,
            ..bounds
        };
        let vertical = (content.height > bounds.height).then(|| BarZone {
            over: right(self.vertical_over),
            grab: right(self.vertical_grab),
        });
        let horizontal = (content.width > bounds.width).then(|| {
            let strip = Rectangle {
                y: bounds.y + bounds.height - self.horizontal,
                height: self.horizontal,
                ..bounds
            };
            BarZone {
                over: strip,
                grab: strip,
            }
        });
        [vertical, horizontal]
    }
}

/// `scroller`, noting in `noted` where its scroll bars are each time it
/// handles an event or is drawn. It passes everything else straight through.
pub fn note_bars<'a, M: 'a>(
    scroller: impl Into<Element<'a, M>>,
    reach: BarReach,
    noted: &'a NotedBars,
) -> Element<'a, M> {
    Element::new(NoteBars {
        content: scroller.into(),
        reach,
        noted,
    })
}

struct NoteBars<'a, M> {
    content: Element<'a, M>,
    reach: BarReach,
    noted: &'a NotedBars,
}

impl<M> Widget<M, Theme, Renderer> for NoteBars<'_, M> {
    crate::delegate_widget!(
        self.content,
        M => size, size_hint, children, diff, layout, operate, mouse_interaction, overlay
    );

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        // After the scroller, so a bar that just appeared or went is noted.
        self.noted.set(self.reach.zones(layout));
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.noted.set(self.reach.zones(layout));
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}

/// `scroller`, a sideways one inside a page, noting in `noted` where the part
/// of its bar in view is, from the page's corner: [`place_inside`] adds that.
pub fn inside<'a, M: 'a>(
    scroller: impl Into<Element<'a, M>>,
    height: f32,
    noted: Option<InsideBars>,
) -> Element<'a, M> {
    Element::new(InsideBar {
        content: scroller.into(),
        height,
        noted,
    })
}

struct InsideBar<'a, M> {
    content: Element<'a, M>,
    height: f32,
    noted: Option<InsideBars>,
}

impl<M> Widget<M, Theme, Renderer> for InsideBar<'_, M> {
    crate::delegate_widget!(
        self.content,
        M => size, size_hint, children, diff, layout, operate, update, mouse_interaction, overlay
    );

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let reach = BarReach {
            vertical_over: 0.,
            vertical_grab: 0.,
            horizontal: self.height,
        };
        if let Some(noted) = &self.noted
            && let [_, Some(bar)] = reach.zones(layout)
            && let Some(shown) = bar.over.intersection(viewport)
        {
            let corner = Vector::new(viewport.x, viewport.y);
            noted.borrow_mut().push(shown - corner);
        }
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }
}

/// Draws a page whose part in view starts at `corner` of the window, so the
/// bars inside it are noted where they show.
pub fn place_inside(noted: &InsideBars, corner: Point, draw: impl FnOnce()) {
    let before = noted.borrow().len();
    draw();
    for bar in &mut noted.borrow_mut()[before..] {
        *bar = *bar + (corner - Point::ORIGIN);
    }
}

/// The bars noted in `noted`, for the Laser over them.
pub fn bars(noted: &[&NotedBars]) -> Vec<BarZone> {
    noted.iter().flat_map(|n| n.get()).flatten().collect()
}

#[cfg(test)]
mod tests;
