//! Draws one image inside a scrollable, zooms with Ctrl+scroll, pans or
//! selects by dragging, and wakes up for the next animation frame. The
//! selection is framed as a selected annotation is, and its handles
//! resize it.

use std::time::Instant;

use iced::advanced::image::{FilterMethod, Image};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
#[cfg(test)]
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, Cursor};
use iced::widget::image::Handle;
use iced::{Background, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};
use prev_pdf::geometry::{Point, Rect};

use super::view::Placement;
use crate::pdf::markup;
use crate::pdf::{canvas::handle_interaction, overlay};

use prev_chrome::page_area::{Gesture, Input, Mode};
use prev_chrome::rotation::{self, Pose};
/// How far from a crop corner's centre a press takes it, on screen. The
/// corner draws 9 pt square, so this reaches 5 pt past its edge, as
/// `markup::HANDLE_PIXELS` does past a selection's 7 pt handles.
const CROP_CORNER_PIXELS: f32 = 9.5;
/// Zoom at or above which pixels are shown sharp instead of smoothed.
const PIXEL_ZOOM: f32 = 3.0;

/// Two corners in image pixels.
pub type Selection = (f32, f32, f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasEvent {
    /// The visible part of the content: offset and size in logical pixels.
    ViewChanged {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    ZoomBy {
        factor: f32,
        anchor: (f32, f32),
    },
    Tick(Instant),
    /// A selection being drawn; `None` when a new drag starts.
    Selection(Option<Selection>),
}

/// A viewport-cropped Retina SVG tile drawn in place of the whole-artboard
/// base texture so deep vector zoom stays crisp without double-blending.
#[derive(Clone, Copy)]
pub struct SvgTileDraw<'a> {
    pub handle: &'a Handle,
    pub origin_px: (i32, i32),
    pub size_px: (u32, u32),
    pub tile_scale: f32,
}

pub struct ImageCanvas<'a, Message> {
    handle: Option<&'a Handle>,
    load: u64,
    turns: i32,
    pending: u8,
    svg_tile: Option<SvgTileDraw<'a>>,
    hits: &'a [prev_pdf::text::Hit],
    current: usize,
    zoom_locked: bool,
    is_svg: bool,
    pixel_grid: bool,
    placement: Placement,
    /// When the next animation frame is due.
    next_frame: Option<Instant>,
    /// Dragging draws a selection instead of panning.
    selecting: bool,
    hand: bool,
    shadow: bool,
    cropping: bool,
    selection: Option<Selection>,
    /// Screen pixels per logical pixel.
    device_scale: f32,
    on_event: Box<dyn Fn(CanvasEvent) -> Message + 'a>,
}

impl<'a, Message> ImageCanvas<'a, Message> {
    pub fn new(
        handle: Option<&'a Handle>,
        placement: Placement,
        next_frame: Option<Instant>,
        on_event: impl Fn(CanvasEvent) -> Message + 'a,
    ) -> Self {
        Self {
            handle,
            load: 0,
            turns: 0,
            pending: 0,
            svg_tile: None,
            hits: &[],
            current: 0,
            zoom_locked: false,
            is_svg: false,
            pixel_grid: false,
            placement,
            next_frame,
            selecting: false,
            hand: false,
            shadow: false,
            cropping: false,
            selection: None,
            device_scale: 1.0,
            on_event: Box::new(on_event),
        }
    }

    pub(super) fn turns(mut self, load: u64, turns: i32, pending: u8) -> Self {
        self.load = load;
        self.pending = pending;
        self.turns = turns;
        self
    }

    pub fn search(mut self, hits: &'a [prev_pdf::text::Hit], current: usize) -> Self {
        self.hits = hits;
        self.current = current;
        self
    }

    pub fn lock_zoom(mut self, locked: bool) -> Self {
        self.zoom_locked = locked;
        self
    }

    pub fn svg(mut self, is_svg: bool) -> Self {
        self.is_svg = is_svg;
        self
    }

    pub fn svg_tile(mut self, tile: Option<SvgTileDraw<'a>>) -> Self {
        self.svg_tile = tile;
        self
    }

    pub fn pixel_grid(mut self, show: bool) -> Self {
        self.pixel_grid = show;
        self
    }

    pub fn selection(mut self, selecting: bool, selection: Option<Selection>) -> Self {
        self.selecting = selecting;
        self.selection = selection;
        self
    }

    pub fn hand(mut self, hand: bool) -> Self {
        self.hand = hand;
        self
    }

    pub fn cropping(mut self, cropping: bool) -> Self {
        self.cropping = cropping;
        self
    }

    pub fn shadow(mut self, shadow: bool) -> Self {
        self.shadow = shadow;
        self
    }

    pub fn device_scale(mut self, scale: f32) -> Self {
        self.device_scale = scale;
        self
    }

    /// The image's size in its own pixels.
    fn image_size(&self) -> (f32, f32) {
        let zoom = self.placement.zoom.max(f32::EPSILON);
        (
            self.placement.image.width / zoom,
            self.placement.image.height / zoom,
        )
    }

    /// The selection in image pixels, in order and kept on the image.
    fn selection_rect(&self) -> Option<Rect> {
        let (x0, y0, x1, y1) = self.selection?;
        let (width, height) = self.image_size();
        let on_x = |value: f32| value.clamp(0.0, width);
        let on_y = |value: f32| value.clamp(0.0, height);
        Some(Rect::new(
            on_x(x0.min(x1)),
            on_y(y0.min(y1)),
            on_x(x0.max(x1)),
            on_y(y0.max(y1)),
        ))
    }

    /// The selection's handle under `position`, a position in the window.
    fn handle_at(&self, bounds: Rectangle, position: iced::Point) -> Option<markup::Handle> {
        let rect = self.selection_rect()?;
        let (x, y) = self.to_image(bounds, position);
        let zoom = self.placement.zoom.max(f32::EPSILON);
        let point = Point::new(x, y);
        if self.cropping {
            markup::hit_corner(rect, point, CROP_CORNER_PIXELS / zoom)
        } else {
            markup::hit_edge(rect, point, markup::HANDLE_PIXELS / zoom)
        }
    }

    /// A position in the window to image pixels.
    fn to_image(&self, bounds: Rectangle, position: iced::Point) -> (f32, f32) {
        let image = self.placement.image;
        let zoom = self.placement.zoom.max(f32::EPSILON);
        (
            (position.x - bounds.x - image.x) / zoom,
            (position.y - bounds.y - image.y) / zoom,
        )
    }
}

fn uncovered(view: Rectangle, sharp: Rectangle) -> [Rectangle; 4] {
    let bottom = sharp.y + sharp.height;
    let right = sharp.x + sharp.width;
    [
        Rectangle {
            height: sharp.y - view.y,
            ..view
        },
        Rectangle {
            y: bottom,
            height: view.y + view.height - bottom,
            ..view
        },
        Rectangle {
            x: view.x,
            width: sharp.x - view.x,
            ..sharp
        },
        Rectangle {
            x: right,
            width: view.x + view.width - right,
            ..sharp
        },
    ]
}

/// Start at the first three-point dash that overlaps the viewport, keeping
/// the five-point spacing anchored to the uncropped edge.
fn dashes(len: f32, from: f32, room: f32) -> impl Iterator<Item = f32> {
    let first = (((from - 3.) / 5.).floor() + 1.).max(0.) as usize;
    let end = (len.min(from + room) / 5.).ceil() as usize;
    (first..end).map(|number| number as f32 * 5.)
}

#[derive(Default)]
struct State {
    /// Last painted frame in pane coordinates, independent of scroll offset.
    last: Option<(u64, i32, Pose)>,
    turning: Option<(Pose, crate::ui::motion::Glide)>,
    /// Keep the last still and its orientation together while replacement pixels arrive.
    still: Option<(Handle, u8)>,
    input: Input,
    /// Image pixel where a selection drag started.
    select_from: Option<(f32, f32)>,
    /// A handle of the selection being dragged: the selection as the drag
    /// began, the handle, and the image pixel where it began.
    resize: Option<(Rect, markup::Handle, (f32, f32))>,
    reported: Option<(f32, f32, f32, f32)>,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for ImageCanvas<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        let (width, height) = self.placement.content;
        Size::new(Length::Fixed(width), Length::Fixed(height))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let (width, height) = self.placement.content;
        layout::Node::new(limits.resolve(
            Length::Fixed(width),
            Length::Fixed(height),
            Size::new(width, height),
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

        let view = (
            viewport.x - bounds.x,
            viewport.y - bounds.y,
            viewport.width,
            viewport.height,
        );
        if state.reported != Some(view) && view.2 > 0.0 && view.3 > 0.0 {
            state.reported = Some(view);
            let (x, y, width, height) = view;
            shell.publish((self.on_event)(CanvasEvent::ViewChanged {
                x,
                y,
                width,
                height,
            }));
        }

        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let image = self.placement.image;
            let target = Rectangle {
                x: image.x - view.0,
                y: image.y - view.1,
                width: image.width,
                height: image.height,
            };
            if let Some((load, turns, pose)) = state.last {
                if load != self.load {
                    state.turning = None;
                } else if self.turns != turns {
                    let delta = self.turns.wrapping_sub(turns);
                    if let Some((_, pending)) = &mut state.still {
                        *pending = (*pending + delta.rem_euclid(4) as u8) % 4;
                    }
                    state.turning = Some((pose.retarget(delta), rotation::progress()));
                }
            }
            let pose = if let Some((from, glide)) = &mut state.turning
                && glide.advance(*now)
            {
                shell.request_redraw();
                from.toward(target, glide.value())
            } else {
                state.turning = None;
                state.still = self.handle.map(|h| (h.clone(), self.pending));
                Pose::settled(target)
            };
            state.last = Some((self.load, self.turns, pose));
        } else if cursor.is_over(*viewport)
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
            )
            && state.turning.take().is_some()
        {
            shell.request_redraw();
        }

        if let Some(due) = self.next_frame {
            if let Event::Window(window::Event::RedrawRequested(now)) = event
                && *now >= due
            {
                shell.publish((self.on_event)(CanvasEvent::Tick(*now)));
            } else {
                shell.request_redraw_at(window::RedrawRequest::At(due));
            }
        }

        if matches!(
            event,
            Event::Window(window::Event::Unfocused) | Event::Mouse(mouse::Event::CursorLeft)
        ) {
            state.select_from = None;
            state.resize = None;
            state.input.modifiers = iced::keyboard::Modifiers::empty();
        }
        let mode = Mode::Scale {
            locked: self.zoom_locked,
        };
        let gesture = state
            .input
            .handle(event, cursor, *viewport, self.hand, mode);
        if let Gesture::Zoom { factor, anchor } = gesture {
            shell.publish((self.on_event)(CanvasEvent::ZoomBy { factor, anchor }));
        }
        if !matches!(gesture, Gesture::Pass) {
            shell.capture_event();
            return;
        }
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                // A pinch zooms only over the page, not lists and sliders.
                let over = cursor.is_over(*viewport);
                winit::platform::pinch::set_zooms_at((*position).into(), over);
            }
            // Positions from before may be in another scale, or stale.
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Rescaled(_)) => {
                winit::platform::pinch::clear_zooms();
            }
            _ => {}
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(position) = cursor.position_over(*viewport) {
                    if self.selecting
                        && let Some(handle) = self.handle_at(bounds, position)
                        && let Some(rect) = self.selection_rect()
                    {
                        state.resize = Some((rect, handle, self.to_image(bounds, position)));
                    } else if self.selecting {
                        state.select_from = Some(self.to_image(bounds, position));
                        shell.publish((self.on_event)(CanvasEvent::Selection(None)));
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // The event has window coordinates; the cursor given to this
                // widget is moved by the scroll offset, and past the view's
                // edge the scrollable hands it on as levitating.
                let Some(position) = cursor.land().position() else {
                    return;
                };
                if let Some((
                    original,
                    markup::Handle::Edge {
                        x: side_x,
                        y: side_y,
                    },
                    from,
                )) = state.resize
                {
                    let (x, y) = self.to_image(bounds, position);
                    let (width, height) = self.image_size();
                    let (dx, dy) = (x.clamp(0.0, width) - from.0, y.clamp(0.0, height) - from.1);
                    let keep_ratio = state.input.modifiers.shift();
                    let rect = markup::resized(original, side_x, side_y, dx, dy, keep_ratio);
                    shell.publish((self.on_event)(CanvasEvent::Selection(Some((
                        rect.x0, rect.y0, rect.x1, rect.y1,
                    )))));
                } else if let Some((x0, y0)) = state.select_from {
                    let (x1, y1) = self.to_image(bounds, position);
                    shell.publish((self.on_event)(CanvasEvent::Selection(Some((
                        x0, y0, x1, y1,
                    )))));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.select_from = None;
                state.resize = None;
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
        if let Some((_, handle, _)) = state.resize {
            return handle_interaction(handle);
        }
        if self.selecting
            && !state.input.panning
            && !state.input.command()
            && let Some(position) = cursor.position_over(*viewport)
        {
            return self
                .handle_at(layout.bounds(), position)
                .map_or(mouse::Interaction::Crosshair, handle_interaction);
        }
        state
            .input
            .cursor(self.hand, cursor.is_over(*viewport))
            .unwrap_or(mouse::Interaction::None)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::image::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let image = self.placement.image;
        let bounds = layout.bounds();
        let (rect, angle, handle, pending) = if state.turning.is_some()
            && let Some((load, turns, pose)) = state.last
            && (load, turns) == (self.load, self.turns)
            && let Some((handle, pending)) = &state.still
        {
            (
                pose.rect + Vector::new(viewport.x, viewport.y),
                pose.angle,
                handle,
                *pending,
            )
        } else {
            let Some(handle) = self.handle else { return };
            (
                Rectangle::new(
                    iced::Point::new(bounds.x + image.x, bounds.y + image.y),
                    Size::new(image.width, image.height),
                ),
                0.,
                handle,
                self.pending,
            )
        };
        let filter = if !self.is_svg && self.placement.zoom >= PIXEL_ZOOM {
            FilterMethod::Nearest
        } else {
            FilterMethod::Linear
        };
        if self.shadow && angle == 0. {
            let dark = theme.extended_palette().is_dark;
            renderer.fill_quad(
                renderer::Quad {
                    bounds: rect,
                    shadow: iced::Shadow {
                        color: if dark {
                            Color::BLACK.scale_alpha(0.5)
                        } else {
                            Color::BLACK.scale_alpha(0.14)
                        },
                        blur_radius: if dark { 12. } else { 10. },
                        offset: Vector::new(0., 2.),
                    },
                    ..Default::default()
                },
                Color::WHITE,
            );
        }
        let base = Image::new(handle.clone())
            .filter_method(filter)
            .rotation(iced::Radians(
                angle + f32::from(pending) * std::f32::consts::FRAC_PI_2,
            ));
        let bounds = if pending % 2 == 1 {
            Rectangle::new(
                iced::Point::new(
                    rect.center_x() - rect.height / 2.,
                    rect.center_y() - rect.width / 2.,
                ),
                Size::new(rect.height, rect.width),
            )
        } else {
            rect
        };
        let mut drew_svg_tile = false;
        if angle == 0.
            && let Some(tile) = self.svg_tile
            && tile.tile_scale > 0.0
            && let Some(visible_artboard) = rect.intersection(viewport)
        {
            let ratio = self.placement.zoom / tile.tile_scale;
            let tile_rect = Rectangle::new(
                iced::Point::new(
                    rect.x + tile.origin_px.0 as f32 * ratio,
                    rect.y + tile.origin_px.1 as f32 * ratio,
                ),
                Size::new(tile.size_px.0 as f32 * ratio, tile.size_px.1 as f32 * ratio),
            );
            if let Some(sharp) = tile_rect.intersection(&visible_artboard) {
                // Never paint a translucent pixel twice. Only the newly
                // exposed strips use the base while the next tile renders.
                for clip in uncovered(visible_artboard, sharp) {
                    if clip.width > 0. && clip.height > 0. {
                        renderer.draw_image(base.clone(), bounds, clip);
                    }
                }
                renderer.draw_image(
                    Image::new(tile.handle.clone()).filter_method(FilterMethod::Linear),
                    tile_rect,
                    sharp,
                );
                drew_svg_tile = true;
            }
        }
        if !drew_svg_tile {
            renderer.draw_image(base, bounds, *viewport);
        }
        if angle != 0. {
            return;
        }
        if !self.hits.is_empty() {
            use crate::ui::reading::find_marks as marks;
            renderer.with_layer(*viewport, |renderer| {
                for (index, hit) in self.hits.iter().enumerate() {
                    for quad in &hit.quads {
                        let b = quad.bounds();
                        let (bounds, radius) = marks::mark(Rectangle {
                            x: rect.x + b.x0 * rect.width,
                            y: rect.y + b.y0 * rect.height,
                            width: b.width() * rect.width,
                            height: b.height() * rect.height,
                        });
                        let current = index == self.current;
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds,
                                border: iced::border::rounded(radius),
                                ..Default::default()
                            },
                            if current {
                                marks::CURRENT
                            } else {
                                marks::MATCH
                            },
                        );
                        if current {
                            let (bounds, radius) = marks::ring_bounds(bounds, radius, 0.);
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds,
                                    border: iced::border::rounded(radius)
                                        .width(marks::RING_WIDTH)
                                        .color(marks::RING),
                                    ..Default::default()
                                },
                                Color::TRANSPARENT,
                            );
                        }
                    }
                }
            });
        }
        // Subtle 1-device-pixel artboard hairline + optional SVG pixel grid.
        if self.is_svg {
            let dark = theme.extended_palette().is_dark;
            let px = 1.0 / self.device_scale.max(1.0);
            let edge_color = if dark {
                Color::WHITE.scale_alpha(0.16)
            } else {
                Color::BLACK.scale_alpha(0.12)
            };
            renderer.with_layer(*viewport, |renderer| {
                let outer = Rectangle::new(
                    iced::Point::new(rect.x - px, rect.y - px),
                    Size::new(rect.width + 2.0 * px, rect.height + 2.0 * px),
                );
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: outer,
                        border: iced::Border {
                            color: edge_color,
                            width: px,
                            radius: 0.0.into(),
                        },
                        ..Default::default()
                    },
                    Color::TRANSPARENT,
                );
                if self.pixel_grid
                    && self.placement.zoom >= 6.0
                    && let Some(vis) = rect.intersection(viewport)
                {
                    let fade = ((self.placement.zoom - 6.0) / 2.0).clamp(0.25, 1.0);
                    let minor_alpha = 0.08 * fade;
                    let major_alpha = 0.16 * fade;
                    let base = if dark { Color::WHITE } else { Color::BLACK };
                    let zoom = self.placement.zoom;
                    let col_start = ((vis.x - rect.x) / zoom).ceil().max(1.0) as i32;
                    let col_end = ((vis.x + vis.width - rect.x) / zoom).floor() as i32;
                    let row_start = ((vis.y - rect.y) / zoom).ceil().max(1.0) as i32;
                    let row_end = ((vis.y + vis.height - rect.y) / zoom).floor() as i32;
                    for col in col_start..=col_end {
                        let x = rect.x + col as f32 * zoom;
                        if x >= vis.x && x <= vis.x + vis.width {
                            let alpha = if col % 8 == 0 {
                                major_alpha
                            } else {
                                minor_alpha
                            };
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: Rectangle::new(
                                        iced::Point::new(x, vis.y),
                                        Size::new(px, vis.height),
                                    ),
                                    ..Default::default()
                                },
                                base.scale_alpha(alpha),
                            );
                        }
                    }
                    for row in row_start..=row_end {
                        let y = rect.y + row as f32 * zoom;
                        if y >= vis.y && y <= vis.y + vis.height {
                            let alpha = if row % 8 == 0 {
                                major_alpha
                            } else {
                                minor_alpha
                            };
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: Rectangle::new(
                                        iced::Point::new(vis.x, y),
                                        Size::new(vis.width, px),
                                    ),
                                    ..Default::default()
                                },
                                base.scale_alpha(alpha),
                            );
                        }
                    }
                }
            });
        }

        let Some(selection) = self.selection_rect() else {
            return;
        };
        let zoom = self.placement.zoom;
        let (left, right) = (rect.x + selection.x0 * zoom, rect.x + selection.x1 * zoom);
        let (top, bottom) = (rect.y + selection.y0 * zoom, rect.y + selection.y1 * zoom);
        let area = |x: f32, y: f32, width: f32, height: f32| renderer::Quad {
            bounds: Rectangle::new(
                iced::Point::new(x, y),
                Size::new(width.max(0.0), height.max(0.0)),
            ),
            ..renderer::Quad::default()
        };
        // Quads draw before images within a layer, so the overlay gets its own.
        renderer.with_layer(*viewport, |renderer| {
            let shade = Background::Color(Color::BLACK.scale_alpha(0.45));
            renderer.fill_quad(area(rect.x, rect.y, rect.width, top - rect.y), shade);
            renderer.fill_quad(
                area(rect.x, bottom, rect.width, rect.y + rect.height - bottom),
                shade,
            );
            renderer.fill_quad(area(rect.x, top, left - rect.x, bottom - top), shade);
            renderer.fill_quad(
                area(right, top, rect.x + rect.width - right, bottom - top),
                shade,
            );
        });
        let drawing = tree.state.downcast_ref::<State>().select_from.is_some();
        if self.cropping {
            renderer.with_layer(*viewport, |renderer| {
                let width = right - left;
                let height = bottom - top;
                for (x, y, w, h) in [
                    (left, top, width, 1.5),
                    (left, bottom - 1.5, width, 1.5),
                    (left, top, 1.5, height),
                    (right - 1.5, top, 1.5, height),
                ] {
                    if !area(x, y, w, h).bounds.intersects(viewport) {
                        continue;
                    }
                    let horizontal = w > h;
                    let len = if horizontal { w } else { h };
                    let (from, room) = if horizontal {
                        (viewport.x - x, viewport.width)
                    } else {
                        (viewport.y - y, viewport.height)
                    };
                    for offset in dashes(len, from, room) {
                        let dash = (len - offset).min(3.);
                        let quad = if horizontal {
                            area(x + offset, y, dash, h)
                        } else {
                            area(x, y + offset, w, dash)
                        };
                        renderer.fill_quad(quad, Color::WHITE);
                    }
                }
                if !drawing {
                    for (x, y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
                        let mut quad = area(x - 4.5, y - 4.5, 9., 9.);
                        quad.border = iced::border::rounded(2)
                            .width(1.)
                            .color(Color::BLACK.scale_alpha(0.25));
                        renderer.fill_quad(quad, Color::WHITE);
                    }
                }
            });
            return;
        }
        // The box on top of the shade, with its handles once drawn.
        use iced::advanced::graphics::geometry::Renderer as _;
        let mut frame = iced::widget::canvas::Frame::new(renderer, viewport.size());
        overlay::selection_rect(
            &mut frame,
            iced::Point::new(left - viewport.x, top - viewport.y),
            Size::new(right - left, bottom - top),
            !drawing,
            self.device_scale,
        );
        let geometry = frame.into_geometry();
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_translation(Vector::new(viewport.x, viewport.y), |renderer| {
                renderer.draw_geometry(geometry);
            });
        });
    }
}

impl<'a, Message: 'a> From<ImageCanvas<'a, Message>> for Element<'a, Message> {
    fn from(canvas: ImageCanvas<'a, Message>) -> Self {
        Element::new(canvas)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::view::Rect as Area;

    #[test]
    fn panning_past_a_transparent_tile_exposes_only_the_new_strip() {
        let view = Rectangle {
            x: 301.,
            y: 10.,
            width: 800.,
            height: 500.,
        };
        let tile = Rectangle {
            x: 100.,
            y: 0.,
            width: 1000.,
            height: 600.,
        };
        let sharp = view.intersection(&tile).unwrap();
        let strips = uncovered(view, sharp);
        assert_eq!(strips.iter().map(|r| r.area()).sum::<f32>(), 500.);
        assert!(strips.iter().all(|r| !r.intersects(&sharp)));
    }

    #[test]
    fn a_crop_edge_draws_only_the_dashes_in_view() {
        let all: Vec<_> = dashes(23., 0., 100.).collect();
        assert_eq!(all, [0., 5., 10., 15., 20.]);
        // Zoomed in, the same dashes and no more.
        let part: Vec<_> = dashes(40_000., 1_002., 20.).collect();
        assert_eq!(part, [1_000., 1_005., 1_010., 1_015., 1_020.]);
        assert_eq!(dashes(40., 60., 100.).count(), 0);
        assert_eq!(dashes(40., -90., 80.).count(), 0);
    }

    #[test]
    fn picture_releases_the_hand_on_focus_loss_or_cursor_exit() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, State, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        for exit in [
            Event::Window(window::Event::Unfocused),
            Event::Mouse(mouse::Event::CursorLeft),
        ] {
            let picture = canvas(1., (0., 0., 1., 1.), false).selection(false, None);
            let mut ui = UserInterface::build(
                picture,
                Size::new(400., 300.),
                Cache::default(),
                &mut renderer,
            );
            let mut cursor = |events: &[Event]| {
                let (
                    State::Updated {
                        mouse_interaction, ..
                    },
                    _,
                ) = ui.update(
                    events,
                    Cursor::Available(iced::Point::new(50., 50.)),
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut vec![],
                )
                else {
                    panic!()
                };
                mouse_interaction
            };
            assert_eq!(
                cursor(&[
                    Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::LOGO)),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                ]),
                mouse::Interaction::Grabbing
            );
            assert_eq!(cursor(&[exit]), mouse::Interaction::None);
            assert_eq!(
                cursor(&[
                    Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::LOGO)),
                    Event::Mouse(mouse::Event::CursorMoved {
                        position: iced::Point::new(50., 50.)
                    }),
                ]),
                mouse::Interaction::Grab
            );
            assert_eq!(
                cursor(&[Event::Mouse(mouse::Event::ButtonPressed(
                    mouse::Button::Left
                ))]),
                mouse::Interaction::Grabbing
            );
            assert_eq!(
                cursor(&[
                    Event::Window(window::Event::Unfocused),
                    Event::Window(window::Event::Focused)
                ]),
                mouse::Interaction::None
            );
        }
    }

    /// A 400 by 300 photo shown at `zoom` from the canvas's top left, with
    /// `selection` (image pixels) drawn on it.
    fn canvas(zoom: f32, selection: Selection, cropping: bool) -> ImageCanvas<'static, ()> {
        let placement = Placement {
            zoom,
            content: (400.0 * zoom, 300.0 * zoom),
            image: Area {
                x: 0.0,
                y: 0.0,
                width: 400.0 * zoom,
                height: 300.0 * zoom,
            },
        };
        ImageCanvas::new(None, placement, None, |_| ())
            .selection(true, Some(selection))
            .cropping(cropping)
    }

    /// A crop corner draws 9 pt square, so a press up to 5 pt
    /// past its edge takes it, as a press 4.5 pt past a selection handle's
    /// 7 pt square does. Before, a crop corner answered 3.5 pt past its edge.
    #[test]
    fn a_crop_corner_takes_a_press_a_few_points_past_its_edge() {
        let bounds = Rectangle::new(iced::Point::ORIGIN, Size::new(400.0, 300.0));
        for zoom in [0.5, 1.0, 2.0] {
            let crop = canvas(zoom, (100.0, 80.0, 300.0, 220.0), true);
            // The bottom right corner sits at (300, 220) in the image.
            let corner = iced::Point::new(300.0 * zoom, 220.0 * zoom);
            for (dx, dy) in [(9.0, 0.0), (0.0, 9.0), (-9.0, 9.0), (9.0, 9.0)] {
                assert_eq!(
                    crop.handle_at(bounds, corner + Vector::new(dx, dy)),
                    Some(markup::Handle::Edge { x: 1, y: 1 }),
                    "zoom {zoom}, {dx},{dy} pt from the corner"
                );
            }
            assert_eq!(
                crop.handle_at(bounds, corner + Vector::new(11.0, 0.0)),
                None,
                "zoom {zoom}: past the reach nothing is taken"
            );
        }
    }

    /// In a small crop, a press on a corner takes that corner even where an
    /// edge's midpoint is nearer, since a crop has no edge handles.
    #[test]
    fn a_small_crop_keeps_its_corners_reachable() {
        let bounds = Rectangle::new(iced::Point::ORIGIN, Size::new(400.0, 300.0));
        let crop = canvas(1.0, (100.0, 100.0, 116.0, 116.0), true);
        // Nearer the top right corner than the top edge's middle (108, 100),
        // but within the middle's reach too.
        assert_eq!(
            crop.handle_at(bounds, iced::Point::new(113.0, 99.0)),
            Some(markup::Handle::Edge { x: 1, y: -1 })
        );
        // A selection keeps its edge handles, the nearest of them winning.
        let select = canvas(1.0, (100.0, 100.0, 116.0, 116.0), false);
        assert_eq!(
            select.handle_at(bounds, iced::Point::new(107.0, 99.0)),
            Some(markup::Handle::Edge { x: 0, y: -1 })
        );
    }

    #[test]
    fn a_crop_corner_dragged_past_a_scrolled_view_follows_the_pointer() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let placement = canvas(2., (0., 0., 1., 1.), false).placement;
        let picture = ImageCanvas::new(None, placement, None, |event| match event {
            CanvasEvent::Selection(Some(selection)) => selection,
            _ => Default::default(),
        })
        .selection(true, Some((100., 80., 300., 220.)))
        .cropping(true);
        let size = Size::new(800., 600.);
        let mut ui = UserInterface::build(picture, size, Cache::default(), &mut renderer);
        let mut chosen = vec![];
        // The view is scrolled by (300, 200): the pointer is at (320, 290) in
        // the window, below the view, which the scrollable says is levitating.
        for (event, cursor) in [
            (
                mouse::Event::ButtonPressed(mouse::Button::Left),
                Cursor::Available(iced::Point::new(600., 440.)),
            ),
            (
                mouse::Event::CursorMoved {
                    position: iced::Point::new(320., 290.),
                },
                Cursor::Levitating(iced::Point::new(620., 490.)),
            ),
        ] {
            let _ = ui.update(
                &[Event::Mouse(event)],
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut chosen,
            );
        }
        assert_eq!(chosen.last(), Some(&(100., 80., 310., 245.)));
    }

    #[test]
    fn rotation_keeps_one_picture_until_landing_even_if_a_replacement_arrives() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let start = Instant::now();
        // Different colours make a swap visible even at the pivot.
        let original = Handle::from_rgba(1, 1, vec![255, 0, 0, 255]);
        let replacement = Handle::from_rgba(1, 1, vec![0, 0, 255, 255]);
        for svg in [false, true] {
            let mut cache = Cache::default();
            for frame in 0..=30 {
                let turns = match frame {
                    0 | 7.. => 0,
                    _ => 1,
                };
                let handle = if frame < 4 { &original } else { &replacement };
                let placement = canvas(0.08, (0., 0., 1., 1.), false).placement;
                let picture = ImageCanvas::new(Some(handle), placement, None, |_| ())
                    .svg(svg)
                    .turns(1, turns, if svg || frame < 4 { turns as u8 } else { 0 });
                let mut ui =
                    UserInterface::build(picture, Size::new(32., 24.), cache, &mut renderer);
                let now = start + std::time::Duration::from_nanos(frame * 8_333_333);
                let _ = ui.update(
                    &[Event::Window(window::Event::RedrawRequested(now))],
                    Cursor::Unavailable,
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut vec![],
                );
                ui.draw(
                    &mut renderer,
                    &Theme::Light,
                    &renderer::Style::default(),
                    Cursor::Unavailable,
                );
                cache = ui.into_cache();
                let rgba = renderer.screenshot(Size::new(32, 24), 1., Color::BLACK);
                let center = (12 * 32 + 16) * 4;
                let expected = if frame < 27 { [255, 0, 0] } else { [0, 0, 255] };
                assert_eq!(
                    rgba[center..center + 3],
                    expected,
                    "frame {frame}, svg={svg}"
                );
            }
        }
    }

    #[test]
    fn rectangular_gpu_preview_maps_all_four_corners_through_each_turn() {
        use iced::advanced::{Renderer as _, image::Renderer as _, renderer::Headless};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.),
            Some("wgpu"),
        ))
        .expect("Metal renderer");
        let pixels = image::RgbaImage::from_fn(400, 200, |x, y| {
            image::Rgba([
                if x < 200 { 0 } else { 255 },
                if y < 100 { 0 } else { 255 },
                0,
                255,
            ])
        });
        let handle = Handle::from_rgba(400, 200, pixels.into_raw());
        let clip = Rectangle::with_size(Size::new(480., 480.));
        // A reduced preview need not have exactly the displayed aspect ratio.
        for width in [400., 320.] {
            let tile = Rectangle {
                x: 240. - width / 2.,
                y: 140.,
                width,
                height: 200.,
            };
            for turns in 1..=3 {
                renderer.reset(clip);
                renderer.draw_image(
                    Image::new(handle.clone())
                        .rotation(iced::Radians(turns as f32 * std::f32::consts::FRAC_PI_2)),
                    tile,
                    clip,
                );
                let frame = renderer.screenshot(Size::new(480, 480), 1., Color::WHITE);
                for x in [-1, 1] {
                    for y in [-1, 1] {
                        let dx = x * (width as i32 / 2 - 5);
                        let dy = y * 95;
                        let (u, v) = match turns {
                            1 => (-dy, dx),
                            2 => (-dx, -dy),
                            _ => (dy, -dx),
                        };
                        let i = ((240 + v) * 480 + 240 + u) as usize * 4;
                        assert_eq!(
                            &frame[i..i + 3],
                            &[if x < 0 { 0 } else { 255 }, if y < 0 { 0 } else { 255 }, 0],
                            "width {width}, turns {turns}, corner {x},{y}"
                        );
                    }
                }
            }
        }
    }
}
