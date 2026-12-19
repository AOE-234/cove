//! Draws the visible pages of a `PdfViewer` and turns mouse input into
//! viewer messages. Sized to the whole document; meant to sit inside a
//! scrollable, and only draws what the scrollable shows.

mod draw;
mod input;
mod state;

#[cfg(test)]
use input::show_lookup_word;
#[cfg(test)]
use state::NOTE_KEEP;
use state::{NoteKeep, Outline, State, note_preview};

use super::viewer::HandDrag;
use iced::advanced::image::{FilterMethod, Image};
use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse::click::{self, Click};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Theme, window,
};

use super::layout::{Area, visible_tiles};
use super::live_text;
use super::markup::{self, Handle, Tool};
use super::overlay::{self, Mapping};
use super::viewer::{PdfMessage, PdfViewer, Zoom};
use crate::ui::reading::find_marks;
use glide::Placed;
use prev_pdf::annotation::{FieldKind, Kind, TextMarkup};

mod glide;
mod ink;

const LINE_SCROLL_ZOOM: f32 = 1.1;

pub struct PageCanvas<'a, Message> {
    viewer: &'a PdfViewer,
    scroller_reports: bool,
    pub(super) wheel_speed: f32,
    on_message: Box<dyn Fn(PdfMessage) -> Message + 'a>,
    pub(super) on_context: Option<fn(f32, f32) -> Message>,
    /// AppKit has one pinch permission for the whole window. Both canvases
    /// see the same move, so neither may disarm its visible neighbor.
    pub(super) pinch_peer: Option<&'a std::cell::Cell<Rectangle>>,
    /// Page background, black in slideshow.
    backdrop: Option<Color>,
    /// True while the reading-side laser pointer overlay is active.
    laser_active: bool,
    /// Which panels and rows stand around the pages, so the pages move over
    /// with one as it comes or goes.
    panels: u8,
}

impl<'a, Message> PageCanvas<'a, Message> {
    pub fn new(
        viewer: &'a PdfViewer,
        on_message: impl Fn(PdfMessage) -> Message + 'a,
        scroller_reports: bool,
    ) -> Self {
        Self {
            viewer,
            scroller_reports,
            wheel_speed: 1.,
            on_message: Box::new(on_message),
            backdrop: None,
            laser_active: false,
            panels: 0,
            on_context: None,
            pinch_peer: None,
        }
    }

    pub fn backdrop(mut self, color: Color) -> Self {
        self.backdrop = Some(color);
        self
    }

    pub fn panels(mut self, panels: u8) -> Self {
        self.panels = panels;
        self
    }

    pub fn laser_active(mut self, active: bool) -> Self {
        self.laser_active = active;
        self
    }
}

/// The part of the canvas shown by the enclosing scrollable, in document space.
fn visible_area(bounds: Rectangle, viewport: &Rectangle) -> Area {
    Area {
        x: viewport.x - bounds.x,
        y: viewport.y - bounds.y,
        width: viewport.width,
        height: viewport.height,
    }
}

/// Pixels of scrolling that make one zoom step. macOS reports most mice,
/// not only touchpads, as moving by pixels, a few at a time, so a notch
/// there is only a handful of them; they are points there, on any display
/// (see the winit patch).
const PIXELS_PER_ZOOM_STEP: f32 = 3.0;

/// How many zoom steps a wheel event makes. A mouse wheel moves by whole
/// lines, and a slow notch reported as a fraction of one still counts for
/// a step; touchpads, and on macOS most mice, move by pixels.
pub fn wheel_steps(delta: &ScrollDelta) -> f32 {
    match *delta {
        ScrollDelta::Lines { y, .. } if y != 0.0 => y.signum() * y.abs().max(1.0),
        ScrollDelta::Lines { .. } => 0.0,
        ScrollDelta::Pixels { y, .. } => y / PIXELS_PER_ZOOM_STEP,
    }
}

/// Cool-down after a plain (non-Command) scroll wheel event during which
/// continuing wheel ticks (trackpad inertia or smooth-scroll mouse coasting)
/// will not hijack into Command-scroll zoom. Genuine trackpad pinches bypass
/// this cooldown via `winit::platform::pinch::pinch_active()`.
const PLAIN_WHEEL_COOLDOWN: std::time::Duration = std::time::Duration::from_millis(380);

/// Whether the current wheel event is allowed to trigger Command-scroll zoom.
/// On macOS this returns `false` during trackpad scroll momentum and for
/// trackpad scroll gestures that began without Command held.
pub(crate) fn wheel_allows_command_zoom() -> bool {
    winit::platform::pinch::wheel_zoom_allowed()
}

/// Whether a native macOS trackpad pinch gesture is currently being dispatched.
pub(crate) fn pinch_active() -> bool {
    winit::platform::pinch::pinch_active()
}

/// Combines the platform `ScrollZoomGate` with a widget-level plain-scroll
/// cooldown so pressing `⌘` immediately after trackpad or smooth-scroll mouse
/// motion never hijacks scrolling into zoom, while genuine trackpad pinches
/// always zoom immediately.
pub fn wheel_zoom_ready(
    last_plain_wheel: &mut Option<std::time::Instant>,
    delta: &mouse::ScrollDelta,
) -> bool {
    if pinch_active() {
        *last_plain_wheel = None;
        return true;
    }
    if !wheel_allows_command_zoom() {
        return false;
    }
    // Native trackpad pinches and discrete mouse-wheel clicks arrive as
    // `ScrollDelta::Lines`, whereas trackpad scrolling and momentum coasting
    // arrive as `ScrollDelta::Pixels`. Only guard pixel-stream scrolling with
    // the plain-scroll cooldown so pinching immediately after scrolling works.
    if matches!(delta, mouse::ScrollDelta::Lines { .. }) {
        *last_plain_wheel = None;
        return true;
    }
    let now = std::time::Instant::now();
    if last_plain_wheel.is_some_and(|t| now.saturating_duration_since(t) < PLAIN_WHEEL_COOLDOWN) {
        *last_plain_wheel = Some(now);
        return false;
    }
    true
}

pub use crate::ui::reading::left_mouse_button_down;

impl<'a, Message: 'a> From<PageCanvas<'a, Message>> for Element<'a, Message> {
    fn from(canvas: PageCanvas<'a, Message>) -> Self {
        Element::new(canvas)
    }
}

/// The pointer over a handle that reshapes an annotation.
pub fn handle_interaction(handle: Handle) -> mouse::Interaction {
    match handle {
        Handle::Edge { x: 0, .. } => mouse::Interaction::ResizingVertically,
        Handle::Edge { y: 0, .. } => mouse::Interaction::ResizingHorizontally,
        Handle::Edge { x, y } if x == y => mouse::Interaction::ResizingDiagonallyDown,
        Handle::Edge { .. } => mouse::Interaction::ResizingDiagonallyUp,
        Handle::LineStart | Handle::LineEnd | Handle::Body => mouse::Interaction::Crosshair,
    }
}

/// A page's rectangle, moved and sized to whole device pixels on screen:
/// its tiles are drawn pixel for pixel, so no edge falls between pixels
/// and lets the shadow behind the page show. The scrollable draws the
/// content moved by `viewport - bounds`, which the snapping must include.
/// Where a link's peek shows: under the force-clicked point, or above it
/// when there is no room below, kept inside the view.
fn peek_rect(viewer: &PdfViewer, bounds: Rectangle, viewport: &Rectangle) -> Option<Rectangle> {
    let peek = viewer.peek.as_ref()?;
    peek.image.as_ref()?;
    let (page_width, depth) = peek.size;
    let width = crate::pdf::viewer::PEEK_WIDTH
        .min(viewport.width - 24.0)
        .max(80.0);
    let height = width * depth / page_width.max(1.0);
    let (x, y) = (bounds.x + peek.anchor.0, bounds.y + peek.anchor.1);
    let left = (x - 40.0).clamp(
        viewport.x + 12.0,
        (viewport.x + viewport.width - width - 12.0).max(viewport.x),
    );
    let below = y + 16.0;
    let top = if below + height <= viewport.y + viewport.height - 12.0 {
        below
    } else {
        (y - 16.0 - height).max(viewport.y + 12.0)
    };
    Some(Rectangle::new(
        iced::Point::new(left, top),
        Size::new(width, height),
    ))
}

fn snapped_page(
    bounds: Rectangle,
    viewport: &Rectangle,
    area: &Area,
    device_scale: f32,
) -> Rectangle {
    let device_scale = device_scale.max(0.01);
    let (shift_x, shift_y) = (viewport.x - bounds.x, viewport.y - bounds.y);
    let snap = |content: f32, shift: f32| {
        ((content - shift) * device_scale).round() / device_scale + shift
    };
    let x = snap(bounds.x + area.x, shift_x);
    let y = snap(bounds.y + area.y, shift_y);
    // As `visible_tiles` counts the page's pixels.
    let width = (area.width * device_scale - 0.01).ceil();
    let height = (area.height * device_scale - 0.01).ceil();
    Rectangle::new(
        iced::Point::new(x, y),
        Size::new(width / device_scale, height / device_scale),
    )
}

#[cfg(test)]
#[path = "canvas/tests.rs"]
mod lookup_tests;

// Cargo's workspace suite also runs the native bridge's gesture-state tests.
#[cfg(test)]
#[path = "../../../../vendor/winit/src/platform/force_click.rs"]
mod force_click_tests;

#[cfg(test)]
#[expect(
    dead_code,
    reason = "Run the native pinch tests without compiling the entire winit event loop"
)]
#[path = "../../../../vendor/winit/src/platform/pinch.rs"]
mod pinch_tests;

#[cfg(test)]
#[path = "canvas/ink_tests.rs"]
mod ink_tests;
#[cfg(test)]
mod note_preview_tests;
