//! Draws the visible pages of a `PdfViewer` and turns mouse input into
//! viewer messages. Sized to the whole document; meant to sit inside a
//! scrollable, and only draws what the scrollable shows.

#[cfg(target_os = "macos")]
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
use super::markup::{self, Handle, Tool};
use super::overlay::{self, Mapping};
use super::viewer::{PdfMessage, PdfViewer, Zoom};
use glide::Placed;
use crate::ui::reading::find_marks;
use prev_pdf::annotation::{FieldKind, Kind};

mod glide;
mod ink;

const LINE_SCROLL_ZOOM: f32 = 1.1;

pub struct PageCanvas<'a, Message> {
    viewer: &'a PdfViewer,
    scroller_reports: bool,
    pub(super) wheel_speed: f32,
    on_message: Box<dyn Fn(PdfMessage) -> Message + 'a>,
    #[cfg(target_os = "macos")]
    pub(super) on_context: Option<fn(f32, f32) -> Message>,
    /// AppKit has one pinch permission for the whole window. Both canvases
    /// see the same move, so neither may disarm its visible neighbor.
    #[cfg(target_os = "macos")]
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
            #[cfg(target_os = "macos")]
            on_context: None,
            #[cfg(target_os = "macos")]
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

#[derive(Default)]
struct State {
    pages: glide::Pages,
    ink: std::cell::RefCell<Option<ink::InkCache>>,
    last_ink: Option<(f32, f32)>,
    pressed: bool,
    /// Where a pan last had the pointer, in window coordinates.
    pan_from: Option<iced::Point>,
    /// Where the pointer last moved to, in window coordinates, which a pan
    /// starts from, so the content follows the pointer from the press on.
    /// The cursor a press comes with is offset by the scroll position.
    /// `None` until a move since this state was made, when the pan starts
    /// at its first move instead.
    pointer: Option<iced::Point>,
    /// Whether a pan is under way, as this canvas last saw; `None` once its
    /// state is made anew, when the viewer's copy says.
    panning: Option<bool>,
    /// Whether Command and Shift are held, as this canvas last saw and told
    /// the viewer; `None` once its state is made anew, when the viewer's
    /// copy, a message behind, says.
    command: Option<bool>,
    shift: Option<bool>,
    last_click: Option<Click>,
    modifiers: Modifiers,
    reported_view: Option<Area>,
    /// Whether the pointer was over the canvas viewport while `Tool::Eraser`
    /// was active, so leaving the viewport triggers one redraw to clear the ring.
    eraser_was_over: bool,
    /// Last document coordinate published during an active `Tool::Eraser` drag,
    /// coalescing sub-pixel 120 Hz trackpad jitter without dropping cursor redraws.
    last_eraser_drag: Option<(f32, f32)>,
    /// Currently hovered sticky note `(page, id)` for crisp hover preview updates.
    hovered_note: Option<(usize, String)>,
    /// Timestamp of the last plain (non-Command) or momentum-blocked wheel
    /// scroll event, acting as a widget-level cooldown guard against accidental
    /// Command+scroll zoom right after scrolling.
    last_plain_wheel: Option<std::time::Instant>,
    /// True after `window::Event::Unfocused` until `Focused` returns; prevents
    /// background/occluded windows from popping up Look Up or link previews.
    unfocused: bool,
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
const PIXELS_PER_ZOOM_STEP: f32 = if cfg!(target_os = "macos") { 3.0 } else { 40.0 };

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
    #[cfg(target_os = "macos")]
    {
        winit::platform::pinch::wheel_zoom_allowed()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Whether a native macOS trackpad pinch gesture is currently being dispatched.
pub(crate) fn pinch_active() -> bool {
    #[cfg(target_os = "macos")]
    {
        winit::platform::pinch::pinch_active()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Combines the platform `ScrollZoomGate` with a widget-level plain-scroll
/// cooldown so pressing `⌘` immediately after trackpad or smooth-scroll mouse
/// motion never hijacks scrolling into zoom, while genuine trackpad pinches
/// always zoom immediately.
pub(crate) fn wheel_zoom_ready(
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

/// Checks macOS hardware mouse button state so a missed release can never
/// leave an eraser stroke stuck active while hovering. In headless/unit/bin
/// tests no `NSApplication` event loop is running, so we return true to let
/// synthetic press/drag sequences run cleanly.
pub fn left_mouse_button_down() -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            if app.isRunning() {
                return (objc2_app_kit::NSEvent::pressedMouseButtons() & 1) != 0;
            }
        }
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

impl<Message> PageCanvas<'_, Message> {
    /// The cursor for markup tools, annotations and form fields.
    fn editing_interaction(&self, x: f32, y: f32) -> Option<mouse::Interaction> {
        let viewer = self.viewer;
        if self.backdrop.is_some() {
            return None;
        }
        match viewer.edit.tool {
            Tool::Select => {}
            Tool::Highlight(_) => return Some(mouse::Interaction::Text),
            Tool::Eraser => {
                if viewer.layout.hit(x, y).is_some() {
                    return Some(mouse::Interaction::Hidden);
                }
                return Some(mouse::Interaction::Idle);
            }
            Tool::Area => {
                let handle = viewer
                    .dragged_handle()
                    .or_else(|| viewer.area_handle_at(x, y).map(|(_, _, handle, _)| handle));
                return Some(handle.map_or(mouse::Interaction::Crosshair, handle_interaction));
            }
            Tool::Redact => {
                let handle = viewer
                    .dragged_handle()
                    .or_else(|| viewer.redaction_at(x, y).map(|(_, _, handle, _)| handle));
                return Some(match handle {
                    Some(Handle::Body) => mouse::Interaction::Idle,
                    Some(handle) => handle_interaction(handle),
                    None => mouse::Interaction::Crosshair,
                });
            }
            _ => return Some(mouse::Interaction::Crosshair),
        }
        // A drag keeps its pointer, wherever it goes.
        if let Some(handle) = viewer.dragged_handle() {
            return Some(match handle {
                Handle::Body => mouse::Interaction::Idle,
                handle => handle_interaction(handle),
            });
        }
        let per_pixel = 1.0 / super::layout::points_to_pixels(viewer.layout.zoom);
        if let Some((page, annotation)) = viewer.selected_annotation() {
            let point = viewer.layout.to_page(page, x, y)?;
            match markup::hit_handle(annotation, point, markup::HANDLE_PIXELS * per_pixel) {
                Some(Handle::Body) if markup::movable(annotation) => {
                    return Some(mouse::Interaction::Idle);
                }
                Some(Handle::Body) | None => {}
                Some(handle) => return Some(handle_interaction(handle)),
            }
        }
        let (page, point) = viewer.layout.hit(x, y)?;
        let markup = viewer.markup.get(&page)?;
        let slop = markup::HIT_SLOP * per_pixel.max(1.0);
        if markup.hit(point, slop).is_some() {
            return Some(mouse::Interaction::Idle);
        }
        let field = markup
            .fields
            .iter()
            .find(|field| field.rect.contains(point) && !field.read_only)?;
        Some(match field.kind {
            FieldKind::Text { .. } => mouse::Interaction::Text,
            FieldKind::Button | FieldKind::Signature => return None,
            _ => mouse::Interaction::Idle,
        })
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for PageCanvas<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        let content = self.viewer.layout.content;
        Size::new(Length::Fixed(content.width), Length::Fixed(content.height))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self.viewer.layout.content;
        layout::Node::new(limits.resolve(
            Length::Fixed(content.width),
            Length::Fixed(content.height),
            Size::new(content.width, content.height),
        ))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();

        // Report the visible area whenever it changes: scrolling and resizing.
        let view = visible_area(bounds, viewport);
        // A cached tab's scroller can have its old offset at exactly the
        // same size. Reconcile it with any position carried from another pane.
        let restoring = self.viewer.place_to_restore.is_some()
            && matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if (state.reported_view != Some(view) || restoring) && view.width > 0.0 && view.height > 0.0 {
            state.reported_view = Some(view);
            // The scroller reports precise offsets, including resizes, on redraw.
            // Keep the canvas report for fitting content and for a changed
            // translation already visible to input before that redraw.
            let fits = bounds.width <= viewport.width && bounds.height <= viewport.height;
            let previous = self.viewer.view;
            if self.viewer.place_to_restore.is_some() {
                shell.publish((self.on_message)(PdfMessage::ViewChanged(view)));
            } else if !self.scroller_reports {
                if view != previous {
                    shell.publish((self.on_message)(PdfMessage::ViewChanged(view)));
                }
            } else if (fits || (view.width, view.height) == (previous.width, previous.height))
                && view != previous.drawn()
                && !self.viewer.has_stale_canvas_view(&view)
            {
                shell.publish((self.on_message)(PdfMessage::CanvasView(view)));
            }
        }

        // Where the pages are painted follows where they are.
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let pane = Rectangle::new(bounds.position(), viewport.size());
            let was = state.pages.pane(pane);
            if state.pages.advance(self.viewer, view, pane, self.panels, *now)
                || was != state.pages.pane(pane)
            {
                shell.request_redraw();
            }
        } else if glide::takes_hold(event) && state.pages.land() {
            shell.request_redraw();
        }

        let to_document = |point: iced::Point| (point.x - bounds.x, point.y - bounds.y);
        // The viewer's copy is a message behind: a press and its release
        // that come together would otherwise leave a pan going.
        #[cfg(target_os = "macos")]
        if self.viewer.hand_drag.get() == HandDrag::Interrupted
            || (self.viewer.hand_drag.get() == HandDrag::Held
                && (!self.viewer.hand_active()
                    || matches!(
                        event,
                        Event::Window(window::Event::Unfocused)
                            | Event::Mouse(mouse::Event::CursorLeft)
                    )))
        {
            self.viewer.hand_drag.set(HandDrag::Idle);
            state.pan_from = None;
            state.panning = Some(false);
            shell.publish((self.on_message)(PdfMessage::Panning(false)));
        }
        let panning = state.panning.unwrap_or(self.viewer.panning());
        let pointer = state.pointer;
        match event {
            Event::Window(window::Event::Unfocused) => {
                state.unfocused = true;
            }
            Event::Window(window::Event::Focused) => {
                state.unfocused = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.pointer = Some(*position);
                let over = cursor.is_over(*viewport);
                // A pinch zooms only over the page, not lists and sliders.
                // The scroller translates its own cursor and marks it as
                // unavailable over its neighbor. That pane's bounds and the
                // original move both use window coordinates.
                #[cfg(target_os = "macos")]
                winit::platform::pinch::set_zooms(
                    over || self.pinch_peer.is_some_and(|rect| rect.get().contains(*position)),
                );
                // The Eraser hides the OS cursor over pages and draws its own
                // custom ring/circle in `draw`, so every pointer move must
                // schedule a redraw or the eraser cursor freezes on screen.
                if self.viewer.edit.tool == Tool::Eraser {
                    if over || state.eraser_was_over {
                        shell.request_redraw();
                    }
                    state.eraser_was_over = over;
                } else if state.eraser_was_over {
                    state.eraser_was_over = false;
                    shell.request_redraw();
                }
                if matches!(self.viewer.edit.tool, Tool::Select | Tool::Note) {
                    let hovered = cursor.position_over(*viewport).and_then(|pos| {
                        let (dx, dy) = to_document(pos);
                        let (page, pt) = self.viewer.layout.hit(dx, dy)?;
                        let markup = self.viewer.markup.get(&page)?;
                        let per_pixel =
                            1.0 / super::layout::points_to_pixels(self.viewer.layout.zoom);
                        let note = markup.hit(pt, markup::HIT_SLOP * per_pixel)?;
                        (note.kind == Kind::Note).then(|| (page, note.id.clone()))
                    });
                    if hovered != state.hovered_note {
                        state.hovered_note = hovered;
                        shell.request_redraw();
                    }
                } else if state.hovered_note.is_some() {
                    state.hovered_note = None;
                    shell.request_redraw();
                }
            }
            // Positions from before may be in another scale, or stale.
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Rescaled(_)) => {
                state.pointer = None;
                if state.eraser_was_over {
                    state.eraser_was_over = false;
                    shell.request_redraw();
                }
                if state.hovered_note.take().is_some() {
                    shell.request_redraw();
                }
                #[cfg(target_os = "macos")]
                winit::platform::pinch::set_zooms(false);
            }
            _ => {}
        }
        #[cfg(target_os = "macos")]
        let press_point = || -> Option<(iced::Point, (f64, f64))> {
            let scroll_x = (viewport.x - bounds.x).max(0.0);
            let scroll_y = (viewport.y - bounds.y).max(0.0);
            if let Some(win_p) = pointer {
                let translated = iced::Point::new(win_p.x + scroll_x, win_p.y + scroll_y);
                return viewport
                    .contains(translated)
                    .then_some((translated, (f64::from(win_p.x), f64::from(win_p.y))));
            }
            let over = cursor.position_over(*viewport)?;
            let window_at = crate::lookup_macos::pointer_in_key_window()
                .unwrap_or_else(|| (f64::from(over.x - scroll_x), f64::from(over.y - scroll_y)));
            Some((over, window_at))
        };
        #[cfg(target_os = "macos")]
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Other(
            winit::platform::force_click::BUTTON,
        ))) = event
        {
            state.pressed = false;
            state.last_click = None;
            if panning {
                state.pan_from = None;
                state.panning = Some(false);
                self.viewer.hand_drag.set(HandDrag::Idle);
                shell.publish((self.on_message)(PdfMessage::Panning(false)));
            }
            shell.publish((self.on_message)(PdfMessage::CancelPress));
            if !state.unfocused
                && let Some((over, window_at)) = press_point()
            {
                let (x, y) = to_document(over);
                if self.viewer.link_at(x, y).is_some() {
                    shell.publish((self.on_message)(PdfMessage::Peek { x, y }));
                } else {
                    let _ = show_lookup_word(self.viewer, x, y, window_at);
                }
            }
            shell.capture_event();
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(open) = self.on_context
            && let Event::Mouse(mouse::Event::ButtonPressed(button)) = event
            && super::context_macos::secondary(*button, state.modifiers)
            && let Some(at) = cursor.position_over(*viewport)
        {
            let (x, y) = to_document(at);
            if self.viewer.layout.hit(x, y).is_some() {
                shell.publish(open(x, y));
            }
            shell.capture_event();
            return;
        }
        // Control + Command + D (macOS universal Look Up shortcut) looks up
        // the word under the pointer (or the selected text) without engaging
        // Command pan hand or triggering Cmd+D Bookmark.
        #[cfg(target_os = "macos")]
        if let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = event
            && modifiers.control()
            && modifiers.logo()
            && matches!(key.as_ref(), iced::keyboard::Key::Character("d" | "D"))
        {
            let mut shown = false;
            if let Some((over, window_at)) = press_point() {
                let (x, y) = to_document(over);
                shown = show_lookup_word(self.viewer, x, y, window_at);
            }
            if !shown && let Some((text, origin, height)) = self.viewer.selection_lookup_anchor() {
                let scroll_x = (viewport.x - bounds.x).max(0.0);
                let scroll_y = (viewport.y - bounds.y).max(0.0);
                let view_pt = (
                    f64::from(bounds.x + origin.0 - scroll_x),
                    f64::from(bounds.y + origin.1 - scroll_y),
                );
                crate::lookup_macos::show(&text, view_pt, f64::from(height / 1.2));
            }
            shell.capture_event();
            return;
        }
        // Middle click over a PDF word opens macOS Look Up without modifying
        // selection, sending Command, activating Hand panning, following a
        // link preview, or starting middle-button auto-scroll.
        //
        #[cfg(target_os = "macos")]
        if !state.unfocused
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)) = event
            && let Some((over, window_at)) = press_point()
        {
            if self.viewer.peek.is_some() {
                let inside = peek_rect(self.viewer, bounds, viewport)
                    .is_some_and(|rect| rect.contains(over));
                if inside {
                    shell.capture_event();
                    return;
                }
                shell.publish((self.on_message)(PdfMessage::Unpeek));
            }
            let (x, y) = to_document(over);
            let _ = show_lookup_word(self.viewer, x, y, window_at);
            shell.capture_event();
            return;
        }
        #[cfg(target_os = "macos")]
        if let Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)) = event
            && press_point().is_some()
        {
            shell.capture_event();
            return;
        }
        if self.viewer.peek.is_some() {
            match event {
                // Hand can dismiss an open link preview, but its left press
                // still belongs to the page pan below and cannot navigate.
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    if self.viewer.hand_active() =>
                {
                    shell.publish((self.on_message)(PdfMessage::Unpeek));
                }
                // A click in the peek goes there, one elsewhere closes it.
                Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                    let inside = peek_rect(self.viewer, bounds, viewport)
                        .zip(cursor.position())
                        .is_some_and(|(rect, point)| rect.contains(point));
                    shell.publish((self.on_message)(if inside {
                        PdfMessage::OpenPeek
                    } else {
                        PdfMessage::Unpeek
                    }));
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::WheelScrolled { .. })
                | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                    shell.publish((self.on_message)(PdfMessage::Unpeek));
                }
                _ => {}
            }
        }
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                // Compared with what this canvas last told the viewer, as
                // the viewer's copy is a message behind: a key pressed and
                // let go in one batch, as a pinch does with Command, would
                // otherwise send the press and not the release.
                if modifiers.shift() != state.shift.unwrap_or(self.viewer.shift()) {
                    shell.publish((self.on_message)(PdfMessage::Shift(modifiers.shift())));
                }
                // With bare Command (not Control+Command for Look Up or Option+Command),
                // a drag pans and the pointer shows the grab hand over the page.
                let pan_command = modifiers.command() && !modifiers.control() && !modifiers.alt();
                if pan_command != state.command.unwrap_or(self.viewer.command()) {
                    shell.publish((self.on_message)(PdfMessage::Command(pan_command)));
                }
                state.shift = Some(modifiers.shift());
                state.command = Some(pan_command);
                state.modifiers = *modifiers
            }
            // With the command key (Ctrl, ⌘ on macOS), dragging moves the
            // view around whatever tool is chosen. On macOS, middle click
            // over the PDF canvas triggers Look Up above instead of auto-scroll.
            // The canvas's own record comes first: the viewer's copy is a
            // message behind, so a click straight after the key went down
            // would select text instead, and one straight after it came up
            // would pan.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.viewer.hand_active() || state.command.unwrap_or(self.viewer.command()) =>
            {
                if cursor.position_over(*viewport).is_some() {
                    #[cfg(target_os = "macos")]
                    self.viewer.hand_drag.set(if self.viewer.hand_active() {
                        HandDrag::Held
                    } else {
                        HandDrag::Idle
                    });
                    state.pan_from = pointer;
                    state.panning = Some(true);
                    shell.publish((self.on_message)(PdfMessage::Panning(true)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if panning => {
                if let Some(from) = state.pan_from.replace(*position) {
                    // The content moves under the pointer, so scroll against it.
                    let (dx, dy) = (from.x - position.x, from.y - position.y);
                    if dx != 0.0 || dy != 0.0 {
                        shell.publish((self.on_message)(PdfMessage::Pan { dx, dy }));
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if panning => {
                #[cfg(target_os = "macos")]
                self.viewer.hand_drag.set(HandDrag::Idle);
                state.pan_from = None;
                state.panning = Some(false);
                shell.publish((self.on_message)(PdfMessage::Panning(false)));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(position) = cursor.position_over(*viewport) else {
                    return;
                };
                let click = Click::new(position, mouse::Button::Left, state.last_click);
                state.last_click = Some(click);
                state.pressed = true;
                let clicks = match click.kind() {
                    click::Kind::Single => 1,
                    click::Kind::Double => 2,
                    click::Kind::Triple => 3,
                };
                let (x, y) = to_document(position);
                state.last_ink =
                    matches!(self.viewer.edit.tool, Tool::Draw | Tool::Sketch).then_some((x, y));
                if state.last_ink.is_some() {
                    shell.request_redraw();
                }
                state.last_eraser_drag = (self.viewer.edit.tool == Tool::Eraser).then_some((x, y));
                shell.publish((self.on_message)(PdfMessage::Press {
                    x,
                    y,
                    clicks,
                    link: self.viewer.link_at(x, y),
                }));
                shell.capture_event();
            }
            // Check hardware mouse-button state BEFORE `if state.pressed` so a
            // missed release (e.g. macOS Three-Finger Drag) can never leave an
            // eraser stroke permanently stuck in drag mode.
            Event::Mouse(mouse::Event::CursorMoved { .. })
                if self.viewer.eraser_active() && !left_mouse_button_down() =>
            {
                state.pressed = false;
                state.last_eraser_drag = None;
                shell.publish((self.on_message)(PdfMessage::CancelPress));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                // The event has window coordinates; the cursor given to this
                // widget is already moved by the scroll offset. Past the
                // view's edge the scrollable hands it on as levitating; a
                // drag goes on following it there.
                let Some(position) = cursor.land().position() else {
                    return;
                };
                let (x, y) = to_document(position);
                if self.viewer.edit.tool == Tool::Eraser {
                    if let Some((lx, ly)) = state.last_eraser_drag
                        && (x - lx).hypot(y - ly) < 1.5
                    {
                        return;
                    }
                    state.last_eraser_drag = Some((x, y));
                }
                if state.last_ink.is_some() {
                    if state.last_ink == Some((x, y)) {
                        return;
                    }
                    state.last_ink = Some((x, y));
                    shell.request_redraw();
                    shell.capture_event();
                }
                shell.publish((self.on_message)(PdfMessage::Drag { x, y }));
            }
            // A drag out of the window took the pointer, and with it the
            // release; the press is over. Finish any active erase cleanly so
            // the eraser can never remain stuck after leaving the window.
            Event::Mouse(mouse::Event::CursorLeft)
                if state.pressed || self.viewer.eraser_active() =>
            {
                let was_eraser =
                    self.viewer.edit.tool == Tool::Eraser || self.viewer.eraser_active();
                state.pressed = false;
                state.last_eraser_drag = None;
                if let Some((x, y)) = state.last_ink.take() {
                    // AppKit may take the mouse-up outside this window.
                    // Conclude the stroke at the last delivered sample.
                    shell.publish((self.on_message)(PdfMessage::Release { x, y }));
                } else if was_eraser {
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            Event::Window(window::Event::Unfocused) => {
                state.pointer = None;
                if state.pressed || self.viewer.eraser_active() {
                    state.pressed = false;
                    state.last_ink = None;
                    state.last_eraser_drag = None;
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.pressed || self.viewer.eraser_active() =>
            {
                state.pressed = false;
                state.last_eraser_drag = None;
                let ink_end = state.last_ink.take();
                if let Some((x, y)) = cursor.land().position().map(to_document).or(ink_end) {
                    shell.publish((self.on_message)(PdfMessage::Release { x, y }));
                } else {
                    shell.publish((self.on_message)(PdfMessage::CancelPress));
                }
            }
            // A wheel or touchpad brushed during a pan would zoom about the
            // pointer and throw the view; the drag keeps it.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if panning => {
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta })
                if state.modifiers.command()
                    && (self.viewer.locks.zoom
                        || wheel_zoom_ready(&mut state.last_plain_wheel, delta)) =>
            {
                let Some(position) = cursor.position_over(*viewport) else {
                    return;
                };
                let lines = wheel_steps(delta);
                if lines != 0.0 {
                    let factor = LINE_SCROLL_ZOOM.powf(lines);
                    let anchor = (position.x - viewport.x, position.y - viewport.y);
                    self.viewer.wheel_zoom_queued.set(!self.viewer.locks.zoom);
                    shell.publish((self.on_message)(PdfMessage::Zoom(Zoom::By {
                        factor,
                        anchor,
                    })));
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if !state.modifiers.command() {
                    state.last_plain_wheel = Some(std::time::Instant::now());
                }
                if self.scroller_reports
                    && self.viewer.wheel_zoom_queued.get()
                    && cursor.position_over(*viewport).is_some()
                {
                    // Keep this wheel in message order with the zoom. Scrolling
                    // the widget now would move its old layout, then the pending
                    // zoom operation would overwrite that offset.
                    let travel = iced::widget::scrollable::wheel_distance(
                        *delta,
                        state.modifiers.shift(),
                        self.wheel_speed,
                    );
                    shell.publish((self.on_message)(PdfMessage::ScrollBy {
                        dx: travel.x,
                        dy: travel.y,
                    }));
                    shell.capture_event();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                // Keep drawing while the current match's focus settles.
                if self.viewer.match_focusing(*now) {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if self.laser_active && cursor.is_over(*viewport) {
            return mouse::Interaction::Hidden;
        }
        // A closed hand while panning, an open one with the command key
        // held, as a drag will pan.
        if state.panning.unwrap_or(self.viewer.panning()) {
            return mouse::Interaction::Grabbing;
        }
        if (self.viewer.command() || self.viewer.hand_active()) && cursor.is_over(*viewport) {
            return mouse::Interaction::Grab;
        }
        let Some(position) = cursor.position_over(*viewport) else {
            return mouse::Interaction::None;
        };
        let bounds = layout.bounds();
        let (x, y) = (position.x - bounds.x, position.y - bounds.y);
        if let Some(interaction) = self.editing_interaction(x, y) {
            return interaction;
        }
        if self.viewer.link_at(x, y).is_some() {
            // A pointing hand over links, as in Preview and browsers. The
            // vendored winit shows the arrow for `Pointer`, which iced's
            // buttons ask for, and the pointing hand for `Alias`.
            mouse::Interaction::Alias
        } else if self.viewer.is_over_text(x, y) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let view = visible_area(bounds, viewport);
        let pane = Rectangle::new(bounds.position(), viewport.size());
        state
            .pages
            .painted_at(self.viewer, view, pane, self.panels);
        let Some(passes) = state.pages.painted(self.viewer, view, pane) else {
            let viewer = self.viewer;
            let pages: Vec<Placed> = viewer
                .layout
                .visible_pages(&view)
                .into_iter()
                .filter_map(|page| {
                    let area = viewer.layout.page_area(page)?;
                    Some(Placed {
                        page,
                        area,
                        rect: snapped_page(bounds, viewport, &area, viewer.device_scale),
                        scale: 1.0,
                        angle: 0.0,
                    })
                })
                .collect();
            self.draw_pages(tree, renderer, theme, bounds, cursor, viewport, &pages, true);
            return;
        };
        // While a panel comes or goes the pages show in all of the room it
        // has left, which is more or less than the pane they are laid out in.
        let shift = iced::Vector::new(viewport.x - bounds.x, viewport.y - bounds.y);
        let shown = state.pages.pane(pane) + shift;
        let last = passes.len() - 1;
        for (pass, (alpha, mut pages)) in passes.into_iter().enumerate() {
            for page in &mut pages {
                page.rect = page.rect + shift;
            }
            renderer.with_layer(shown, |renderer| {
                iced::advanced::graphics::afterimage::with_alpha(alpha, || {
                    self.draw_pages(
                        tree, renderer, theme, bounds, cursor, &shown, &pages, pass == last,
                    );
                });
            });
        }
    }
}

impl<Message> PageCanvas<'_, Message> {
    /// Paints `pages` in `viewport`, with what is on them when `marks` is
    /// set: matches, fields, the selection and what is being drawn.
    #[expect(clippy::too_many_arguments, reason = "Draw one page layer using the current viewport and renderer state")]
    fn draw_pages(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: Cursor,
        viewport: &Rectangle,
        pages: &[Placed],
        marks: bool,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::image::Renderer as _;

        let viewer = self.viewer;
        if let Some(color) = self.backdrop {
            renderer.fill_quad(
                Quad {
                    bounds: *viewport,
                    ..Quad::default()
                },
                Background::Color(color),
            );
        }
        let points_to_pixels = viewer.render_scale() / viewer.device_scale;
        let at_rest = !tree.state.downcast_ref::<State>().pages.moving();
        let palette = theme.extended_palette();
        let selection_color = Color {
            a: 0.35,
            ..palette.primary.base.color
        };

        // Previews and tiles share the linear filter: iced batches images by
        // filter method, which would otherwise reorder them.
        for &Placed {
            page,
            area,
            rect: page_rect,
            scale: shown_scale,
            angle,
        } in pages
        {
            let shadow = if self.backdrop.is_some() {
                Shadow::default()
            } else {
                crate::ui::elevation::shadow(&crate::ui::Scheme::of(theme), 2)
            };
            // Quads soften their edges over about a pixel, so the paper
            // backing sits a device pixel inside the page, where the tiles
            // drawn over it hide that edge.
            let inset = 1.0 / viewer.device_scale.max(0.01);
            let image = |handle: &iced::widget::image::Handle| {
                Image::new(handle.clone())
                    .filter_method(FilterMethod::Linear)
                    .rotation(iced::Radians(angle))
            };
            let paper = page_rect.shrink(inset);
            if angle == 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: paper,
                        border: Border::default(),
                        shadow,
                        snap: false,
                    },
                    Background::Color(viewer.paper_color()),
                );
            } else {
                renderer.draw_image(image(&glide::swatch(viewer.paper_color())), paper, *viewport);
            }
            // Device pixels of the page's own tiles, as they show.
            let per_device = shown_scale / viewer.device_scale;
            let view = if angle == 0.0 {
                Area {
                    x: area.x + (viewport.x - page_rect.x) / shown_scale,
                    y: area.y + (viewport.y - page_rect.y) / shown_scale,
                    width: viewport.width / shown_scale,
                    height: viewport.height / shown_scale,
                }
            } else {
                area
            };
            // The pages at rest ask for exactly what the view shows.
            let view = if at_rest {
                visible_area(bounds, viewport)
            } else {
                view
            };
            let tiles: Vec<_> = visible_tiles(&area, &view, viewer.device_scale)
                .into_iter()
                .map(|tile| {
                    let rect = Rectangle::new(
                        iced::Point::new(
                            page_rect.x + tile.x as f32 * per_device,
                            page_rect.y + tile.y as f32 * per_device,
                        ),
                        Size::new(
                            tile.width as f32 * per_device,
                            tile.height as f32 * per_device,
                        ),
                    );
                    (rect, viewer.tile(&viewer.tile_key(page, &tile)))
                })
                .collect();
            let points_to_pixels = points_to_pixels * shown_scale;
            // While tiles render, as after a zoom, the page's tiles from the
            // zooms before stand in, over its preview for what they miss.
            if tiles.iter().any(|(_, handle)| handle.is_none()) {
                if let Some(preview) = viewer.previews.get(&page) {
                    renderer.draw_image(image(preview), page_rect, *viewport);
                }
                let clip = (angle == 0.0).then_some(*viewport);
                for (rect, handle) in viewer.visible_stand_ins(page, page_rect, points_to_pixels, clip) {
                    prev_frame_timing::tile(handle.id());
                    renderer.draw_image(
                        image(handle),
                        glide::turned(rect, page_rect, angle),
                        *viewport,
                    );
                }
            }
            for (rect, handle) in tiles {
                if let Some(handle) = handle {
                    prev_frame_timing::tile(handle.id());
                    renderer.draw_image(
                        image(handle),
                        glide::turned(rect, page_rect, angle),
                        *viewport,
                    );
                }
            }
            if angle != 0.0 {
                // The fields' tints turn with their page; the rest of what
                // is drawn over a page comes back when it is in place.
                if let Some(markup) = viewer.markup.get(&page)
                    && marks
                    && viewer.edit.tool == Tool::Select
                {
                    for field in markup.fields.iter().filter(|field| tinted(field)) {
                        let rect = Rectangle::new(
                            iced::Point::new(
                                page_rect.x + field.rect.x0 * points_to_pixels,
                                page_rect.y + field.rect.y0 * points_to_pixels,
                            ),
                            Size::new(
                                field.rect.width() * points_to_pixels,
                                field.rect.height() * points_to_pixels,
                            ),
                        );
                        renderer.draw_image(
                            image(&glide::swatch(FIELD_TINT)),
                            glide::turned(rect, page_rect, angle),
                            *viewport,
                        );
                    }
                }
                continue;
            }
            // An annotation being moved: the page without it where it was,
            // then the annotation where it is going.
            let on_page = |rect: prev_pdf::geometry::Rect| {
                Rectangle::new(
                    iced::Point::new(
                        page_rect.x + rect.x0 * points_to_pixels,
                        page_rect.y + rect.y0 * points_to_pixels,
                    ),
                    Size::new(
                        rect.width() * points_to_pixels,
                        rect.height() * points_to_pixels,
                    ),
                )
            };
            let mut draw_lift = |handle: &_, rect| {
                renderer.draw_image(
                    Image::new(iced::widget::image::Handle::clone(handle))
                        .filter_method(FilterMethod::Linear),
                    on_page(rect),
                    page_rect,
                );
            };
            if let Some((without, from, alone, to)) = viewer.lift_images(page) {
                draw_lift(without, from);
                draw_lift(alone, to);
            } else if let Some((background, area, _)) = viewer.circle_lift(page) {
                draw_lift(background, area);
            }
        }
        if !marks {
            return;
        }
        // What is drawn over the pages follows those lying straight.
        let pages: Vec<(usize, Rectangle, f32)> = pages
            .iter()
            .filter(|placed| placed.angle == 0.0)
            .map(|placed| (placed.page, placed.rect, points_to_pixels * placed.scale))
            .collect();

        // Quads draw before images within a layer, so highlights need their own.
        let mut slanted_selections: Vec<(usize, prev_pdf::geometry::Quad)> = Vec::new();
        let highlights = viewer.selection.is_some()
            || viewer.pointed.is_some()
            || pages.iter().any(|&(page, _, _)| {
                viewer.page_matches(page).next().is_some()
                    || (viewer.edit.tool == Tool::Select
                        && self.backdrop.is_none()
                        && viewer
                            .markup
                            .get(&page)
                            .is_some_and(|m| !m.fields.is_empty()))
            });
        if highlights {
            renderer.with_layer(*viewport, |renderer| {
                for &(page, page_rect, points_to_pixels) in &pages {
                    let to_screen = |rect: prev_pdf::geometry::Rect| {
                        Rectangle::new(
                            iced::Point::new(
                                page_rect.x + rect.x0 * points_to_pixels,
                                page_rect.y + rect.y0 * points_to_pixels,
                            ),
                            Size::new(
                                rect.width() * points_to_pixels,
                                rect.height() * points_to_pixels,
                            ),
                        )
                    };
                    // Find's marks use soft rounded tints, and the
                    // current match drawn last, in amber with a ring and glow
                    // that draw in as it becomes current.
                    let (current, others): (Vec<_>, Vec<_>) =
                        viewer.page_matches(page).partition(|(_, current)| *current);
                    for (rect, _) in others {
                        let (bounds, radius) = find_marks::mark(to_screen(rect));
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border::default().rounded(radius),
                                ..Quad::default()
                            },
                            Background::Color(find_marks::MATCH),
                        );
                    }
                    let focus = find_marks::focus(
                        viewer.search.focused_at,
                        std::time::Instant::now(),
                        crate::ui::motion::reduced(),
                    );
                    for (rect, _) in current {
                        let (bounds, radius) = find_marks::mark(to_screen(rect));
                        let reach = find_marks::FOCUS_REACH * (1.0 - focus);
                        let faded = |color: Color| Color {
                            a: color.a * focus,
                            ..color
                        };
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border::default().rounded(radius),
                                shadow: Shadow {
                                    color: faded(find_marks::GLOW),
                                    offset: iced::Vector::ZERO,
                                    blur_radius: find_marks::GLOW_BLUR,
                                },
                                ..Quad::default()
                            },
                            Background::Color(find_marks::mix(
                                find_marks::MATCH,
                                find_marks::CURRENT,
                                focus,
                            )),
                        );
                        let (ring_rect, ring_radius) =
                            find_marks::ring_bounds(bounds, radius, reach);
                        renderer.fill_quad(
                            Quad {
                                bounds: ring_rect,
                                border: Border {
                                    color: faded(find_marks::RING),
                                    width: find_marks::RING_WIDTH,
                                    radius: ring_radius.into(),
                                },
                                ..Quad::default()
                            },
                            Background::Color(Color::TRANSPARENT),
                        );
                    }
                    // An area an agent points at, outlined in the accent.
                    if let Some((pointed_page, rect, _)) = viewer.pointed
                        && pointed_page == page
                    {
                        let accent = theme.palette().primary;
                        // Room around the area, and a shadow that sets the
                        // outline off on light and dark pages alike.
                        let bounds = to_screen(rect).expand(6.0);
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border {
                                    color: accent,
                                    width: 4.0,
                                    radius: 8.0.into(),
                                },
                                shadow: Shadow {
                                    color: Color::from_rgba8(0, 0, 0, 0.45),
                                    offset: iced::Vector::ZERO,
                                    blur_radius: 10.0,
                                },
                                ..Quad::default()
                            },
                            Background::Color(Color { a: 0.15, ..accent }),
                        );
                    }
                    // Fillable form fields get Preview's light blue tint.
                    if viewer.edit.tool == Tool::Select
                        && self.backdrop.is_none()
                        && let Some(markup) = viewer.markup.get(&page)
                    {
                        for field in markup.fields.iter().filter(|field| tinted(field)) {
                            let bounds = to_screen(field.rect);
                            // Radio buttons are round, so their tint is too.
                            let radius = if field.kind == FieldKind::Radio {
                                bounds.width.min(bounds.height) / 2.0
                            } else {
                                0.0
                            };
                            renderer.fill_quad(
                                Quad {
                                    bounds,
                                    border: Border {
                                        radius: radius.into(),
                                        ..Border::default()
                                    },
                                    ..Quad::default()
                                },
                                Background::Color(FIELD_TINT),
                            );
                        }
                    }
                    if let (Some(selection), Some(text)) =
                        (viewer.page_selection(page), viewer.texts.get(&page))
                    {
                        for quad in text.highlight_quads(&selection) {
                            let axis_aligned = ((quad.ul.y - quad.ur.y).abs() < 0.05
                                && (quad.ul.x - quad.ll.x).abs() < 0.05)
                                || ((quad.ul.x - quad.ur.x).abs() < 0.05
                                    && (quad.ul.y - quad.ll.y).abs() < 0.05);
                            if axis_aligned {
                                renderer.fill_quad(
                                    Quad {
                                        bounds: to_screen(quad.bounds()),
                                        ..Quad::default()
                                    },
                                    Background::Color(selection_color),
                                );
                            } else {
                                slanted_selections.push((page, quad));
                            }
                        }
                    }
                }
            });
        }
        use iced::advanced::graphics::geometry::Renderer as _;
        let mapping_for = |page: usize| {
            let (_, page_rect, points_to_pixels) =
                *pages.iter().find(|(visible, _, _)| *visible == page)?;
            Some(Mapping {
                origin: iced::Point::new(page_rect.x - viewport.x, page_rect.y - viewport.y),
                scale: points_to_pixels,
            })
        };
        if !slanted_selections.is_empty() {
            let mut sel_frame = iced::widget::canvas::Frame::new(renderer, viewport.size());
            for (page, quad) in slanted_selections {
                if let Some(mapping) = mapping_for(page) {
                    let path = iced::widget::canvas::Path::new(|b| {
                        b.move_to(mapping.point(quad.ul));
                        b.line_to(mapping.point(quad.ur));
                        b.line_to(mapping.point(quad.lr));
                        b.line_to(mapping.point(quad.ll));
                        b.close();
                    });
                    sel_frame.fill(&path, selection_color);
                }
            }
            let geometry = sel_frame.into_geometry();
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(iced::Vector::new(viewport.x, viewport.y), |renderer| {
                    renderer.draw_geometry(geometry);
                });
            });
        }

        if self.backdrop.is_some() {
            return;
        }
        // Annotations being made or moved, and the selection, as vector
        // geometry above everything else.
        let accent = crate::ui::Scheme::of(theme).primary;
        let preview = viewer.preview();
        let selected = viewer.selected_annotation();
        let overlays = preview.is_some()
            || selected.is_some()
            || viewer.edit.text.is_some()
            || viewer.shown_area().is_some()
            || viewer.edit.tool == Tool::Eraser
            || viewer.live_ink().is_some()
            || pages.iter().any(|&(page, _, _)| {
                viewer.circle_lift(page).is_some()
                    || viewer.pending_overlays(page).next().is_some()
                    || viewer.markup.get(&page).is_some_and(|m| {
                        m.annotations
                            .iter()
                            .any(|a| matches!(a.kind, Kind::Redact | Kind::Note))
                    })
            });
        if overlays {
            let mut frame = iced::widget::canvas::Frame::new(renderer, viewport.size());
            for &(page, _, _) in &pages {
                if let Some((_, _, Some(survivor))) = viewer.circle_lift(page)
                    && let Some(mapping) = mapping_for(page)
                {
                    overlay::circle_ink(&mut frame, survivor, &mapping, viewer.paper_mode());
                }
                if viewer.edit.tool == Tool::Eraser
                    && let Some(mapping) = mapping_for(page)
                {
                    for pending in viewer.pending_erase_annotations(page) {
                        overlay::eraser_outline(&mut frame, pending, &mapping, accent.scale_alpha(0.45));
                    }
                }
            }
            // A moved annotation shows as its own image. Until that is ready it
            // stays as the page shows it, rather than as an outline, which is
            // all text boxes and images would get here.
            let lifted = |page: usize, id: &str| {
                viewer
                    .edit
                    .lift
                    .as_ref()
                    .is_some_and(|lift| lift.page == page && lift.id == id)
            };
            // Redaction marks have no outline of their own; the selected one
            // gets its handles with it below.
            for (page, _, _) in &pages {
                let (Some(markup), Some(mapping)) = (viewer.markup.get(page), mapping_for(*page))
                else {
                    continue;
                };
                for mark in &markup.annotations {
                    let chosen =
                        selected.is_some_and(|(at, chosen)| at == *page && chosen.id == mark.id);
                    if mark.kind == Kind::Redact && !chosen {
                        overlay::redaction_outline(&mut frame, mark, &mapping, viewer.device_scale);
                    }
                }
            }
            // Keep the real samples outside the page so a pen may leave and
            // re-enter at any angle. Clip only the drawing, including the
            // period between mouse-up and arrival of the committed tiles.
            let live = viewer.live_ink();
            let mut ink = tree.state.downcast_ref::<State>().ink.borrow_mut();
            if live.is_none() {
                *ink = None;
            }
            for &(page, rect, _) in &pages {
                let active = live.filter(|(p, _, _)| *p == page);
                let mut pending = viewer.pending_overlays(page).peekable();
                if active.is_none() && pending.peek().is_none() {
                    continue;
                }
                let Some(clip) = rect.intersection(viewport) else {
                    continue;
                };
                let Some(mapping) = mapping_for(page) else {
                    continue;
                };
                renderer.with_layer(clip, |renderer| {
                    renderer.with_translation(iced::Vector::new(viewport.x, viewport.y), |renderer| {
                        if pending.peek().is_some() {
                            let mut committed =
                                iced::widget::canvas::Frame::new(renderer, viewport.size());
                            for annotation in pending {
                                overlay::paint(
                                    &mut committed,
                                    annotation,
                                    &mapping,
                                    viewer.device_scale,
                                    viewer.paper_mode(),
                                );
                            }
                            renderer.draw_geometry(committed.into_geometry());
                        }
                        if let Some((_, stroke, style)) = active {
                            ink.get_or_insert_default().draw(
                                renderer,
                                viewport.size(),
                                stroke,
                                &mapping,
                                style,
                                viewer.paper_mode(),
                            );
                        }
                    });
                });
            }
            if let Some((page, annotation)) = &preview
                && let Some(mapping) = mapping_for(*page)
                && !lifted(*page, &annotation.id)
            {
                overlay::paint(
                    &mut frame,
                    annotation,
                    &mapping,
                    viewer.device_scale,
                    viewer.paper_mode(),
                );
            }
            let pin_color = |annotation: &prev_pdf::annotation::Annotation| {
                super::window::markup_ui::palette::note_dot(
                    annotation
                        .style
                        .color
                        .unwrap_or(prev_pdf::annotation::Rgb::CREAM_CORAL),
                    theme,
                )
            };
            let open_note = viewer
                .edit
                .text
                .as_ref()
                .filter(|edit| edit.annotation.kind == Kind::Note);
            if let Some(edit) = open_note
                && let Some(mapping) = mapping_for(edit.page)
            {
                if edit.fresh
                    || selected.is_some_and(|(_, original)| {
                        original.style.color != edit.annotation.style.color
                    })
                {
                    overlay::note_pin(&mut frame, &edit.annotation, &mapping);
                }
                overlay::note_focus(
                    &mut frame,
                    &edit.annotation,
                    &mapping,
                    pin_color(&edit.annotation),
                );
            }
            if let Some((page, annotation)) = selected
                && let Some(mapping) = mapping_for(page)
            {
                let shown = match &preview {
                    Some((_, moved)) if moved.id == annotation.id => moved,
                    _ => annotation,
                };
                if shown.kind == Kind::Note {
                    if open_note.is_none() {
                        overlay::note_focus(&mut frame, shown, &mapping, pin_color(shown));
                    }
                } else if viewer.edit.text.is_none() {
                    overlay::selection(&mut frame, shown, &mapping, viewer.device_scale);
                }
            }
            if let Some(position) = cursor.position_over(*viewport) {
                let (x, y) = (position.x - bounds.x, position.y - bounds.y);
                match viewer.edit.tool {
                    Tool::Eraser => {
                        let center = iced::Point::new(position.x - viewport.x, position.y - viewport.y);
                        if let Some(radius) = viewer.circle_eraser_radius() {
                            if viewer.layout.hit(x, y).is_some() {
                                overlay::eraser_circle(
                                    &mut frame,
                                    center,
                                    radius,
                                    viewer.circle_erasing(),
                                    accent,
                                );
                            }
                        } else if viewer.layout.hit(x, y).is_some() {
                            let mut hovered_target = false;
                            if let Some((page, annotation)) = viewer.eraser_at(x, y)
                                && let Some(mapping) = mapping_for(page)
                            {
                                hovered_target = true;
                                overlay::eraser_outline(&mut frame, annotation, &mapping, accent);
                            }
                            overlay::eraser_object_cross(
                                &mut frame,
                                center,
                                hovered_target,
                                viewer.object_erasing(),
                                accent,
                            );
                        }
                    }
                    Tool::Select | Tool::Note => {
                        if let Some((page, point)) = viewer.layout.hit(x, y)
                            && let Some(markup) = viewer.markup.get(&page)
                            && let Some(note) = markup.hit(point, markup::HIT_SLOP / points_to_pixels)
                            && note.kind == Kind::Note
                            && let Some(mapping) = mapping_for(page)
                        {
                            if !selected
                                .is_some_and(|(at, annotation)| at == page && annotation.id == note.id)
                            {
                                overlay::note_focus(&mut frame, note, &mapping, pin_color(note));
                            }
                            if open_note.is_none() && !note.contents.trim().is_empty() {
                                let scheme = crate::ui::Scheme::of(theme);
                                let raw = note.contents.trim();
                                let snippet: String = if raw.chars().count() > 120 {
                                    format!("{}…", raw.chars().take(120).collect::<String>())
                                } else {
                                    raw.to_owned()
                                };
                                let pin_center = mapping.point(markup::frame(note).center());
                                let max_w = 240.0_f32.min((viewport.width - 16.0).max(80.0));
                                let char_w = 6.3_f32;
                                let est_w = (snippet.chars().count() as f32 * char_w + 16.0).min(max_w);
                                let lines = ((snippet.chars().count() as f32 * char_w)
                                    / (est_w - 16.0).max(40.0))
                                .ceil()
                                .clamp(1.0, 4.0);
                                let pill_h = lines * 15.0 + 12.0;
                                let pill_x = (pin_center.x - est_w * 0.5)
                                    .clamp(8.0, (viewport.width - est_w - 8.0).max(8.0));
                                let pill_y = if pin_center.y - pill_h - 14.0 >= 8.0 {
                                    pin_center.y - pill_h - 14.0
                                } else {
                                    (pin_center.y + 14.0).min((viewport.height - pill_h - 8.0).max(8.0))
                                };
                                let pill_path = iced::widget::canvas::Path::rounded_rectangle(
                                    iced::Point::new(pill_x, pill_y),
                                    Size::new(est_w, pill_h),
                                    7.0.into(),
                                );
                                frame.fill(&pill_path, scheme.menu);
                                frame.stroke(
                                    &pill_path,
                                    iced::widget::canvas::Stroke::default()
                                        .with_color(scheme.outline_variant)
                                        .with_width(1.0),
                                );
                                frame.fill_text(iced::widget::canvas::Text {
                                    content: snippet,
                                    position: iced::Point::new(pill_x + 8.0, pill_y + 6.0),
                                    max_width: (est_w - 16.0).max(40.0),
                                    color: scheme.on_surface,
                                    size: iced::Pixels(11.5),
                                    line_height: iced::widget::text::LineHeight::Absolute(
                                        iced::Pixels(15.0),
                                    ),
                                    font: crate::ui::font::TEXT,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some((page, area, handles)) = viewer.shown_area()
                && let Some(mapping) = mapping_for(page)
            {
                overlay::area(
                    &mut frame,
                    area,
                    &mapping,
                    accent,
                    handles,
                    viewer.device_scale,
                );
            }
            let geometry = frame.into_geometry();
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(iced::Vector::new(viewport.x, viewport.y), |renderer| {
                    renderer.draw_geometry(geometry);
                });
            });
        } else {
            *tree.state.downcast_ref::<State>().ink.borrow_mut() = None;
        }
        // A link's peek, as a card over everything.
        if let Some(rect) = peek_rect(viewer, bounds, viewport)
            && let Some(image) = viewer.peek.as_ref().and_then(|peek| peek.image.clone())
        {
            let scheme = crate::ui::Scheme::of(theme);
            renderer.with_layer(*viewport, |renderer| {
                let pad = 6.0;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle {
                            x: rect.x - pad,
                            y: rect.y - pad,
                            width: rect.width + 2.0 * pad,
                            height: rect.height + 2.0 * pad,
                        },
                        border: Border {
                            color: scheme.outline_variant,
                            width: 1.0,
                            radius: 14.0.into(),
                        },
                        shadow: crate::ui::elevation::shadow(&scheme, 3),
                        snap: false,
                    },
                    Background::Color(viewer.paper_color()),
                );
                renderer.draw_image(
                    Image::new(image).filter_method(FilterMethod::Linear),
                    rect,
                    rect,
                );
            });
        }
    }
}

/// Preview's light blue over a form field that can be filled in.
const FIELD_TINT: Color = Color::from_rgba8(80, 140, 255, 0.12);

fn tinted(field: &prev_pdf::annotation::Field) -> bool {
    !field.read_only && !matches!(field.kind, FieldKind::Button | FieldKind::Signature)
}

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

#[cfg(target_os = "macos")]
fn show_lookup_word(viewer: &PdfViewer, x: f32, y: f32, at: (f64, f64)) -> bool {
    let Some((word, origin, height)) = viewer.word_at(x, y) else {
        return false;
    };
    let view = (
        at.0 + f64::from(origin.0 - x),
        at.1 + f64::from(origin.1 - y),
    );
    crate::lookup_macos::show(&word, view, f64::from(height / 1.2));
    true
}

#[cfg(all(test, target_os = "macos"))]
mod lookup_tests {
    use super::*;
    use iced::advanced::widget::operation;
    use iced::widget::{container, scrollable};
    use iced_runtime::user_interface::{Cache, UserInterface};
    use prev_pdf::geometry::{Point, Rect};
    use prev_pdf::text::{TextChar, TextLayout, TextLine};

    #[derive(Debug, Clone)]
    #[expect(clippy::large_enum_variant, reason = "Test messages mirror production canvas events")]
    enum TestMsg {
        Pdf(PdfMessage),
        Context(f32, f32),
    }

    pub(super) fn two_page_pdf_with_word() -> (tempfile::TempDir, PdfViewer) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lookup.pdf");
        // Minimal two-page PDF (612 x 792 pt each).
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = vec![0usize];
        let mut obj = |body: &str| {
            offsets.push(out.len());
            let id = offsets.len() - 1;
            out.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
        };
        obj("<< /Type /Catalog /Pages 2 0 R >>");
        obj("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>");
        obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>");
        obj("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>");
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets[1..] {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        std::fs::write(&path, out).unwrap();

        let (handle, opened) = prev_pdf::worker::DocumentHandle::open(
            std::sync::Arc::new(prev_pdf::mupdf_engine::MupdfEngine),
            path,
        );
        let prev_pdf::worker::Opened::Ready(info) =
            iced::futures::executor::block_on(opened).unwrap().unwrap()
        else {
            panic!("expected unlocked PDF");
        };
        let mut viewer = PdfViewer::new(handle, info, prev_pdf::worker::RenderPool::new(1));
        let _ = viewer.update(PdfMessage::ViewChanged(Area {
            x: 0.0,
            y: 0.0,
            width: 700.0,
            height: 600.0,
        }));
        // Put selectable text on page 1 (second sheet) so scrolled-page coordinates are exercised.
        let chars: Vec<TextChar> = "Aldosterone regulates sodium"
            .chars()
            .enumerate()
            .map(|(i, character)| TextChar {
                character,
                quad: Rect::new(80.0 + i as f32 * 8.0, 120.0, 88.0 + i as f32 * 8.0, 135.0).into(),
            })
            .collect();
        viewer.texts.insert(
            1,
            std::sync::Arc::new(TextLayout {
                lines: vec![TextLine {
                    bounds: Rect::new(80.0, 120.0, 304.0, 135.0),
                    chars,
                }],
            }),
        );
        (dir, viewer)
    }

    #[test]
    fn mouse_down_snapshots_the_loaded_link_and_force_click_discards_the_release() {
        use iced::advanced::renderer::Headless;
        use prev_pdf::engine::{Link, LinkTarget};

        let (_dir, mut viewer) = two_page_pdf_with_word();
        let (x, y) = viewer.layout.to_document(0, Point::new(55., 55.)).unwrap();
        let position = iced::Point::new(x, y);
        let link = Link {
            bounds: Rect::new(50., 50., 80., 70.),
            target: LinkTarget::Page {
                index: 1,
                point: None,
            },
        };
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let left = mouse::Button::Left;
        let force = mouse::Button::Other(winit::platform::force_click::BUTTON);
        let press = Event::Mouse(mouse::Event::ButtonPressed(left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(left));
        let mut input = |viewer: &PdfViewer, events: &[Event]| {
            let mut ui = UserInterface::build(
                Element::new(PageCanvas::new(viewer, |message| message, false)),
                Size::new(700., 600.),
                Cache::default(),
                &mut renderer,
            );
            let mut messages = Vec::new();
            let _ = ui.update(
                events,
                Cursor::Available(position),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            messages
        };

        let messages = input(&viewer, &[press.clone(), release.clone()]);
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, PdfMessage::Press { link: None, .. }))
        );
        let _ = viewer.update(PdfMessage::LinksReady(0, vec![link]));
        for message in messages {
            let _ = viewer.update(message);
        }
        assert_eq!(viewer.current, 0);

        let messages = input(
            &viewer,
            &[
                press,
                Event::Mouse(mouse::Event::CursorMoved { position }),
                Event::Mouse(mouse::Event::ButtonPressed(force)),
                Event::Mouse(mouse::Event::ButtonReleased(force)),
                release,
            ],
        );
        assert!(messages.iter().any(|message| matches!(
            message,
            PdfMessage::Press {
                link: Some(LinkTarget::Page { index: 1, .. }),
                ..
            }
        )));
        assert!(
            !messages
                .iter()
                .any(|message| matches!(message, PdfMessage::Release { .. }))
        );
        for message in messages {
            let _ = viewer.update(message);
        }
        assert_eq!(viewer.current, 0);
        assert_eq!(viewer.peek.as_ref().unwrap().page, 1);
    }

    #[test]
    fn middle_click_looks_up_word_on_scrolled_page_without_selection_command_or_panning() {
        use iced::advanced::renderer::Headless;

        let (_dir, viewer) = two_page_pdf_with_word();
        let scroll_id = iced::widget::Id::unique();
        let sidebar = 180.0_f32;
        let top_bar = 54.0_f32;
        let window_size = Size::new(sidebar + 700.0, top_bar + 600.0);
        let scroll_y = 950.0_f32;

        // Place page 1's word "Aldosterone" in view by scrolling down 950 pt.
        let (doc_x, doc_y) = viewer
            .layout
            .to_document(1, Point::new(110.0, 127.0))
            .unwrap();
        let (_, expected_origin, expected_height) = viewer.word_at(doc_x, doc_y).unwrap();
        let win_x = sidebar + doc_x;
        let win_y = top_bar + doc_y - scroll_y;
        assert!(
            win_y > top_bar + 10.0 && win_y < window_size.height - 10.0,
            "test word should be visible on scrolled page: win_y={win_y}"
        );

        fn build<'a>(
            viewer: &'a PdfViewer,
            scroll_id: &iced::widget::Id,
            top_bar: f32,
            sidebar: f32,
        ) -> Element<'a, TestMsg> {
            let mut canvas = PageCanvas::new(viewer, TestMsg::Pdf, true);
            canvas.on_context = Some(TestMsg::Context);
            let scroller = scrollable(canvas)
                .id(scroll_id.clone())
                .width(iced::Length::Fill)
                .height(iced::Length::Fill);
            container(scroller)
                .padding(iced::Padding {
                    top: top_bar,
                    right: 0.0,
                    bottom: 0.0,
                    left: sidebar,
                })
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        }
        let build = |viewer| build(viewer, &scroll_id, top_bar, sidebar);

        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut cache = Cache::default();

        // Scroll the real iced scrollable to y = 950.
        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut op = operation::scrollable::scroll_to(
            scroll_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: Some(scroll_y),
            },
        );
        ui.operate(&renderer, &mut op);
        cache = ui.into_cache();

        // 1. Middle click over "Aldosterone" with NO text selected.
        let _ = crate::lookup_macos::take_recorded();
        let point = iced::Point::new(win_x, win_y);
        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: point }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
            ],
            Cursor::Available(point),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();

        assert_eq!(statuses[1], iced::event::Status::Captured);
        let calls = crate::lookup_macos::take_recorded();
        assert_eq!(
            calls.len(),
            1,
            "expected exactly one Look Up call: {calls:?}"
        );
        assert_eq!(calls[0].0, "Aldosterone");
        let expected_win_origin_x = f64::from(win_x + (expected_origin.0 - doc_x));
        let expected_win_origin_y = f64::from(win_y + (expected_origin.1 - doc_y));
        assert!((calls[0].1.0 - expected_win_origin_x).abs() < 0.01);
        assert!((calls[0].1.1 - expected_win_origin_y).abs() < 0.01);
        assert!((calls[0].2 - f64::from(expected_height / 1.2)).abs() < 0.01);
        assert!(
            !messages.iter().any(|m| matches!(
                m,
                TestMsg::Pdf(
                    PdfMessage::Command(_)
                        | PdfMessage::Panning(_)
                        | PdfMessage::Press { .. }
                        | PdfMessage::Pan { .. }
                ) | TestMsg::Context(_, _)
            )),
            "Middle click must not trigger Command, panning, selection, or context menu: {messages:?}"
        );
        assert!(viewer.selection.is_none());
        assert!(!viewer.panning());
        assert!(!viewer.command());

        // 2. Middle click outside text (blank margin) leaves document alone and opens no Look Up.
        let blank = iced::Point::new(sidebar + 20.0, top_bar + 40.0);
        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: blank }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
            ],
            Cursor::Available(blank),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert_eq!(statuses[1], iced::event::Status::Captured);
        assert!(crate::lookup_macos::take_recorded().is_empty());
        assert!(
            !messages.iter().any(|m| matches!(
                m,
                TestMsg::Pdf(
                    PdfMessage::Command(_)
                        | PdfMessage::Panning(_)
                        | PdfMessage::Press { .. }
                        | PdfMessage::Pan { .. }
                )
            )),
            "Middle click outside text must leave document alone: {messages:?}"
        );

        // 3. Controls: left-button press still starts selection, right-click opens context menu,
        // Command+left starts panning, and genuine Force Click opens Look Up.
        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: point }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            Cursor::Available(point),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Press { .. })))
        );

        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Right,
            ))],
            Cursor::Available(point),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert!(messages.iter().any(|m| matches!(
            m,
            TestMsg::Context(x, y) if (*x - doc_x).abs() < 1.0 && (*y - doc_y).abs() < 1.0
        )));

        let mut ui = UserInterface::build(build(&viewer), window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
                Event::Mouse(mouse::Event::CursorMoved { position: point }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::empty())),
            ],
            Cursor::Available(point),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let _ = ui.into_cache();
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Panning(true))))
        );

        // Shared Force Click / Middle Click word-lookup helper places the popover on the word.
        let _ = crate::lookup_macos::take_recorded();
        assert!(show_lookup_word(
            &viewer,
            doc_x,
            doc_y,
            (f64::from(win_x), f64::from(win_y))
        ));
        let force_calls = crate::lookup_macos::take_recorded();
        assert_eq!(force_calls.len(), 1);
        assert_eq!(force_calls[0].0, "Aldosterone");
        assert!((force_calls[0].1.0 - expected_win_origin_x).abs() < 0.01);
        assert!((force_calls[0].1.1 - expected_win_origin_y).abs() < 0.01);
    }

    #[test]
    fn middle_click_uses_press_time_position_and_respects_open_link_preview() {
        use iced::advanced::renderer::Headless;

        let (_dir, mut viewer) = two_page_pdf_with_word();
        let scroll_id = iced::widget::Id::unique();
        let sidebar = 143.0_f32;
        let top_bar = 61.0_f32;
        let window_size = Size::new(sidebar + 700.0, top_bar + 600.0);
        let scroll_y = 950.0_f32;

        // "Aldosterone" occupies x=80..168, space 168..176, "regulates" 176..248 on page 1.
        let (doc_press_x, doc_press_y) = viewer
            .layout
            .to_document(1, Point::new(164.0, 127.0))
            .unwrap();
        let (doc_after_x, doc_after_y) = viewer
            .layout
            .to_document(1, Point::new(180.0, 127.0))
            .unwrap();
        let (word_press, expected_origin, _) = viewer.word_at(doc_press_x, doc_press_y).unwrap();
        assert_eq!(word_press, "Aldosterone");
        assert_eq!(
            viewer.word_at(doc_after_x, doc_after_y).unwrap().0,
            "regulates"
        );

        let press_win = iced::Point::new(sidebar + doc_press_x, top_bar + doc_press_y - scroll_y);
        let after_win = iced::Point::new(sidebar + doc_after_x, top_bar + doc_after_y - scroll_y);

        fn build<'a>(
            viewer: &'a PdfViewer,
            scroll_id: &iced::widget::Id,
            top_bar: f32,
            sidebar: f32,
        ) -> Element<'a, TestMsg> {
            let mut canvas = PageCanvas::new(viewer, TestMsg::Pdf, true);
            canvas.on_context = Some(TestMsg::Context);
            let scroller = scrollable(canvas)
                .id(scroll_id.clone())
                .width(iced::Length::Fill)
                .height(iced::Length::Fill);
            container(scroller)
                .padding(iced::Padding {
                    top: top_bar,
                    right: 0.0,
                    bottom: 0.0,
                    left: sidebar,
                })
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        }

        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut cache = Cache::default();

        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut op = operation::scrollable::scroll_to(
            scroll_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: Some(scroll_y),
            },
        );
        ui.operate(&renderer, &mut op);
        cache = ui.into_cache();

        // 1. Press on the end of "Aldosterone", then move onto "regulates" in the SAME batch.
        // Batch cursor reflects `after_win`, but Look Up must use press-time `press_win`.
        let _ = crate::lookup_macos::take_recorded();
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved {
                    position: press_win,
                }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
                Event::Mouse(mouse::Event::CursorMoved {
                    position: after_win,
                }),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
            ],
            Cursor::Available(after_win),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert_eq!(statuses[1], iced::event::Status::Captured);
        let calls = crate::lookup_macos::take_recorded();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "Aldosterone");
        let expected_win_x = f64::from(press_win.x + (expected_origin.0 - doc_press_x));
        let expected_win_y = f64::from(press_win.y + (expected_origin.1 - doc_press_y));
        assert!((calls[0].1.0 - expected_win_x).abs() < 0.01);
        assert!((calls[0].1.1 - expected_win_y).abs() < 0.01);

        // 2. Open a link preview positioned below y=300 on page 1 (above y=127 stays exposed).
        let (anchor_x, anchor_y) = viewer
            .layout
            .to_document(1, Point::new(140.0, 260.0))
            .unwrap();
        viewer.links.insert(
            1,
            vec![prev_pdf::engine::Link {
                bounds: Rect::new(120.0, 250.0, 180.0, 270.0),
                target: prev_pdf::engine::LinkTarget::Page {
                    index: 0,
                    point: None,
                },
            }],
        );
        let _ = viewer.update(PdfMessage::Peek {
            x: anchor_x,
            y: anchor_y,
        });
        let peek = viewer.peek.as_mut().expect("peek should open");
        peek.size = (612.0, 180.0);
        peek.image = Some(iced::widget::image::Handle::from_rgba(1, 1, vec![255; 4]));

        let bounds = Rectangle::new(
            iced::Point::new(sidebar, top_bar),
            Size::new(viewer.layout.content.width, viewer.layout.content.height),
        );
        let viewport = Rectangle::new(
            iced::Point::new(sidebar, top_bar + scroll_y),
            Size::new(700.0, 600.0),
        );
        let rect = peek_rect(&viewer, bounds, &viewport).expect("peek rect should exist");
        let inside_win = iced::Point::new(
            rect.x + rect.width / 2.0,
            rect.y + rect.height / 2.0 - scroll_y,
        );

        // 2a. Middle click INSIDE the preview must NOT follow the link (no OpenPeek).
        let _ = crate::lookup_macos::take_recorded();
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved {
                    position: inside_win,
                }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
            ],
            Cursor::Available(inside_win),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert_eq!(statuses[1], iced::event::Status::Captured);
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek))),
            "middle click inside peek must not navigate: {messages:?}"
        );
        assert!(crate::lookup_macos::take_recorded().is_empty());

        // 2b. Middle click on exposed word OUTSIDE the preview dismisses it and looks up the word.
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved {
                    position: press_win,
                }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Middle)),
            ],
            Cursor::Available(press_win),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        cache = ui.into_cache();
        assert_eq!(statuses[1], iced::event::Status::Captured);
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::Unpeek)))
        );
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek)))
        );
        let calls = crate::lookup_macos::take_recorded();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "Aldosterone");

        // 2c. Control: left click INSIDE the preview still follows the link (OpenPeek).
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved {
                    position: inside_win,
                }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            Cursor::Available(inside_win),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let _ = ui.into_cache();
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, TestMsg::Pdf(PdfMessage::OpenPeek)))
        );
    }

    #[test]
    fn ctrl_cmd_d_looks_up_word_without_activating_pan_hand_and_selection_anchor_matches_word() {
        use iced::advanced::renderer::Headless;

        let (_dir, mut viewer) = two_page_pdf_with_word();
        let scroll_id = iced::widget::Id::unique();
        let sidebar = 143.0_f32;
        let top_bar = 61.0_f32;
        let window_size = Size::new(sidebar + 700.0, top_bar + 600.0);
        let scroll_y = 950.0_f32;

        let (doc_x, doc_y) = viewer
            .layout
            .to_document(1, Point::new(110.0, 127.0))
            .unwrap();
        let win_pt = iced::Point::new(sidebar + doc_x, top_bar + doc_y - scroll_y);

        fn build<'a>(
            viewer: &'a PdfViewer,
            scroll_id: &iced::widget::Id,
            top_bar: f32,
            sidebar: f32,
        ) -> Element<'a, TestMsg> {
            let canvas = PageCanvas::new(viewer, TestMsg::Pdf, true);
            let scroller = scrollable(canvas)
                .id(scroll_id.clone())
                .width(iced::Length::Fill)
                .height(iced::Length::Fill);
            container(scroller)
                .padding(iced::Padding {
                    top: top_bar,
                    right: 0.0,
                    bottom: 0.0,
                    left: sidebar,
                })
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .into()
        }

        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut cache = Cache::default();
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut op = operation::scrollable::scroll_to(
            scroll_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: Some(scroll_y),
            },
        );
        ui.operate(&renderer, &mut op);
        cache = ui.into_cache();

        // 1. Holding Control + Command + D (macOS Look Up) must NOT activate Command pan hand,
        // and must open Look Up cleanly on the word under the cursor.
        let _ = crate::lookup_macos::take_recorded();
        let ctrl_cmd = keyboard::Modifiers::CTRL | keyboard::Modifiers::LOGO;
        let mut ui = UserInterface::build(
            build(&viewer, &scroll_id, top_bar, sidebar),
            window_size,
            cache,
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: win_pt }),
                Event::Keyboard(keyboard::Event::ModifiersChanged(ctrl_cmd)),
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Character("d".into()),
                    modified_key: keyboard::Key::Character("d".into()),
                    physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyD),
                    location: keyboard::Location::Standard,
                    modifiers: ctrl_cmd,
                    text: None,
                    repeat: false,
                }),
            ],
            Cursor::Available(win_pt),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let _ = ui.into_cache();
        assert_eq!(statuses[2], iced::event::Status::Captured);
        assert!(
            !messages.iter().any(|m| matches!(
                m,
                TestMsg::Pdf(PdfMessage::Command(true) | PdfMessage::Panning(true))
            )),
            "Control+Command+D must never activate Command pan hand: {messages:?}"
        );
        let calls = crate::lookup_macos::take_recorded();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "Aldosterone");

        // 2. Right-click single-word selection highlights the exact word and computes its anchor.
        assert_eq!(
            viewer.select_word_at(doc_x, doc_y).as_deref(),
            Some("Aldosterone")
        );
        assert!(viewer.selection_contains(doc_x, doc_y));
        assert_eq!(viewer.selected_text().as_deref(), Some("Aldosterone"));
        let (sel_word, sel_origin, sel_h) = viewer
            .selection_lookup_anchor()
            .expect("selected word must have a document-space lookup anchor");
        assert_eq!(sel_word, "Aldosterone");
        assert!(sel_h > 8.0);
        let (_, word_origin, _) = viewer.word_at(doc_x, doc_y).unwrap();
        assert!((sel_origin.0 - word_origin.0).abs() <= 2.0);
        assert!((sel_origin.1 - word_origin.1).abs() <= 2.0);

        // 3. On quarter-rotated (90° and 270°) vertical text lines, gesture-based `word_at`
        // MUST agree with `selection_lookup_anchor` on the word, midpoint, and cross-axis font size.
        for deg in [0i32, 90, 180, 270] {
            let rotate = |p: Point| -> Point {
                let (dx, dy) = (p.x - 250.0, p.y - 250.0);
                match deg {
                    90 => Point::new(250.0 - dy, 250.0 + dx),
                    180 => Point::new(250.0 - dx, 250.0 - dy),
                    270 => Point::new(250.0 + dy, 250.0 - dx),
                    _ => p,
                }
            };
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            let chars: Vec<TextChar> = "Source page 1"
                .chars()
                .enumerate()
                .map(|(i, character)| {
                    let x0 = 120.0 + i as f32 * 16.0;
                    let x1 = x0 + 16.0;
                    let y0 = 234.0;
                    let y1 = 266.0; // 32 pt line height -> 26.67 pt Dictionary font size at 100%
                    let quad = prev_pdf::geometry::Quad {
                        ul: rotate(Point::new(x0, y0)),
                        ur: rotate(Point::new(x1, y0)),
                        ll: rotate(Point::new(x0, y1)),
                        lr: rotate(Point::new(x1, y1)),
                    };
                    let b = quad.bounds();
                    min_x = min_x.min(b.x0);
                    min_y = min_y.min(b.y0);
                    max_x = max_x.max(b.x1);
                    max_y = max_y.max(b.y1);
                    TextChar { character, quad }
                })
                .collect();
            let u_pt = chars[2].quad.bounds().center();
            viewer.texts.insert(
                0,
                std::sync::Arc::new(TextLayout {
                    lines: vec![TextLine {
                        bounds: Rect::new(min_x, min_y, max_x, max_y),
                        chars,
                    }],
                }),
            );
            let (ux, uy) = viewer.layout.to_document(0, u_pt).unwrap();
            let (w_word, w_origin, w_h) = viewer
                .word_at(ux, uy)
                .unwrap_or_else(|| panic!("deg {deg}: word_at failed"));
            assert_eq!(w_word, "Source", "deg {deg}: gesture word_at mismatch");
            assert_eq!(viewer.select_word_at(ux, uy).as_deref(), Some("Source"));
            let (s_word, s_origin, s_h) = viewer
                .selection_lookup_anchor()
                .unwrap_or_else(|| panic!("deg {deg}: selection_lookup_anchor failed"));
            assert_eq!(s_word, "Source");
            assert!(
                (w_origin.0 - s_origin.0).abs() <= 0.5 && (w_origin.1 - s_origin.1).abs() <= 0.5,
                "deg {deg}: gesture origin {w_origin:?} must match selection anchor {s_origin:?}"
            );
            assert!(
                (w_h - s_h).abs() <= 0.5,
                "deg {deg}: gesture height {w_h} must match selection height {s_h}"
            );
        }
    }

    #[test]
    fn eraser_cursor_move_requests_redraw_and_scroll_cooldown_blocks_accidental_zoom() {
        use iced::advanced::renderer::Headless;
        use iced::widget::{container, scrollable};
        use iced_runtime::user_interface::{Cache, State as UiState, UserInterface};

        let (_dir, mut viewer) = two_page_pdf_with_word();
        viewer.edit.tool = Tool::Eraser;
        let window_size = iced::Size::new(800.0, 600.0);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();

        fn make_ui<'a>(
            viewer: &'a PdfViewer,
            window_size: iced::Size,
            cache: Cache,
            renderer: &mut iced::Renderer,
        ) -> UserInterface<'a, PdfMessage, Theme, iced::Renderer> {
            let canvas = PageCanvas::new(viewer, |m| m, true);
            let root: Element<'a, PdfMessage> = container(
                scrollable(canvas)
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill),
            )
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
            UserInterface::build(root, window_size, cache, renderer)
        }

        let mut cache = Cache::default();
        let pt1 = iced::Point::new(350.0, 220.0);
        let pt2 = iced::Point::new(410.0, 280.0);

        // 1. Moving cursor over the page with Eraser active must request a redraw
        // so the custom eraser circle/ring never freezes while the OS cursor is hidden.
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        let mut messages = Vec::new();
        let (state, _) = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved { position: pt1 })],
            Cursor::Available(pt1),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            matches!(
                state,
                UiState::Updated {
                    redraw_request: window::RedrawRequest::NextFrame,
                    ..
                }
            ),
            "Eraser CursorMoved must request a redraw, got {state:?}"
        );
        cache = ui.into_cache();

        // Moving to a second point with Eraser still active must also request redraw.
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        messages.clear();
        let (state, _) = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved { position: pt2 })],
            Cursor::Available(pt2),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            matches!(
                state,
                UiState::Updated {
                    redraw_request: window::RedrawRequest::NextFrame,
                    ..
                }
            ),
            "second Eraser CursorMoved must also request a redraw"
        );
        cache = ui.into_cache();

        // 2. Plain scroll immediately followed by pressing Cmd + continuing wheel
        // ticks (smooth-scroll mouse or trackpad coasting) must NOT hijack into zoom.
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        messages.clear();
        let (_, _) = ui.update(
            &[
                Event::Mouse(mouse::Event::WheelScrolled {
                    delta: ScrollDelta::Pixels { x: 0.0, y: -12.0 },
                }),
                Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::COMMAND)),
                Event::Mouse(mouse::Event::WheelScrolled {
                    delta: ScrollDelta::Pixels { x: 0.0, y: -10.0 },
                }),
            ],
            Cursor::Available(pt2),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, PdfMessage::Zoom(Zoom::By { .. }))),
            "Cmd pressed immediately after plain scrolling must not trigger accidental zoom: {messages:?}"
        );
        let _ = ui.into_cache();
    }

    #[test]
    fn eraser_drag_coalesces_subpixel_jitter_while_keeping_cursor_redraws_and_release() {
        use iced::advanced::renderer::Headless;
        use iced::widget::{container, scrollable};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{Cache, State as UiState, UserInterface};

        let (_dir, mut viewer) = two_page_pdf_with_word();
        viewer.edit.tool = Tool::Eraser;
        let window_size = Size::new(800.0, 600.0);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        fn make_ui<'a>(
            viewer: &'a PdfViewer,
            window_size: Size,
            cache: Cache,
            renderer: &mut iced::Renderer,
        ) -> UserInterface<'a, PdfMessage, Theme, iced::Renderer> {
            let canvas = PageCanvas::new(viewer, |m| m, true);
            let root: Element<'a, PdfMessage> = container(
                scrollable(canvas)
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill),
            )
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
            UserInterface::build(root, window_size, cache, renderer)
        }

        let start = iced::Point::new(220.0, 200.0);
        let tiny_jitter = iced::Point::new(220.6, 200.4); // < 1.5 pt: must coalesce Drag publish
        let real_move = iced::Point::new(236.0, 208.0); // >= 1.5 pt: must publish Drag
        let end = iced::Point::new(236.5, 208.2); // final release point: must ALWAYS publish Release

        let mut messages = Vec::new();
        let mut ui = make_ui(&viewer, window_size, Cache::new(), &mut renderer);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))],
            Cursor::Available(start),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            messages.iter().any(|m| matches!(m, PdfMessage::Press { .. })),
            "Eraser press must publish Press"
        );
        let mut cache = ui.into_cache();

        // Sub-1.5 pt jitter must request redraw for silky 120 Hz cursor ring WITHOUT
        // publishing redundant PdfMessage::Drag floods.
        messages.clear();
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        let (state, _) = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved {
                position: tiny_jitter,
            })],
            Cursor::Available(tiny_jitter),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            !messages.iter().any(|m| matches!(m, PdfMessage::Drag { .. })),
            "sub-1.5 pt eraser jitter must coalesce without flooding App::view: {messages:?}"
        );
        assert!(
            matches!(
                state,
                UiState::Updated {
                    redraw_request: window::RedrawRequest::NextFrame,
                    ..
                }
            ),
            "sub-1.5 pt eraser move must still schedule cursor redraw"
        );
        cache = ui.into_cache();

        // Real drag >= 1.5 pt publishes Drag cleanly.
        messages.clear();
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::CursorMoved {
                position: real_move,
            })],
            Cursor::Available(real_move),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            messages.iter().any(|m| matches!(m, PdfMessage::Drag { .. })),
            "real eraser movement must publish Drag"
        );
        cache = ui.into_cache();

        // Release always delivers the exact final point.
        messages.clear();
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        let _ = ui.update(
            &[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))],
            Cursor::Available(end),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            messages.iter().any(|m| matches!(m, PdfMessage::Release { .. })),
            "Eraser release must always deliver final Release"
        );
        let _ = ui.into_cache();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unfocused_canvas_drops_force_click_and_middle_click_lookup_and_peek() {
        use iced::advanced::renderer::Headless;
        use iced::widget::{container, scrollable};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};

        let (_dir, viewer) = two_page_pdf_with_word();
        let window_size = Size::new(800.0, 600.0);
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        fn make_ui<'a>(
            viewer: &'a PdfViewer,
            window_size: Size,
            cache: Cache,
            renderer: &mut iced::Renderer,
        ) -> UserInterface<'a, PdfMessage, Theme, iced::Renderer> {
            let canvas = PageCanvas::new(viewer, |m| m, true);
            let root: Element<'a, PdfMessage> = container(
                scrollable(canvas)
                    .width(iced::Length::Fill)
                    .height(iced::Length::Fill),
            )
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into();
            UserInterface::build(root, window_size, cache, renderer)
        }

        // Move pointer over a word, then lose focus (another app in front of Cove).
        let over_word = iced::Point::new(140.0, 140.0);
        let mut messages = Vec::new();
        let mut ui = make_ui(&viewer, window_size, Cache::new(), &mut renderer);
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved {
                    position: over_word,
                }),
                Event::Window(window::Event::Unfocused),
            ],
            Cursor::Available(over_word),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let cache = ui.into_cache();

        let _ = crate::lookup_macos::take_recorded();
        messages.clear();
        let mut ui = make_ui(&viewer, window_size, cache, &mut renderer);
        let force = mouse::Button::Other(winit::platform::force_click::BUTTON);
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::ButtonPressed(force)),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Middle)),
            ],
            Cursor::Available(over_word),
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        assert!(
            crate::lookup_macos::take_recorded().is_empty(),
            "Wish #133: unfocused PDF canvas must never trigger Dictionary Look Up"
        );
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, PdfMessage::Peek { .. })),
            "Wish #133: unfocused PDF canvas must never trigger Link Peek"
        );
        let _ = ui.into_cache();
    }
}

// Cargo's workspace suite also runs the native bridge's gesture-state tests.
#[cfg(all(test, target_os = "macos"))]
#[path = "../../../../vendor/winit/src/platform/force_click.rs"]
mod force_click_tests;

#[cfg(all(test, target_os = "macos"))]
#[expect(dead_code, reason = "Run the native pinch tests without compiling the entire winit event loop")]
#[path = "../../../../vendor/winit/src/platform/pinch.rs"]
mod pinch_tests;

#[cfg(all(test, target_os = "macos"))]
#[path = "canvas/ink_tests.rs"]
mod ink_tests;
