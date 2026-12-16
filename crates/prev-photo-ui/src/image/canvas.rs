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
use iced::keyboard::{self, Modifiers};
use iced::mouse::{self, Cursor};
use iced::widget::image::Handle;
use iced::{Background, Color, Element, Event, Length, Rectangle, Size, Theme, Vector, window};
use prev_pdf::geometry::{Point, Rect};

use super::view::Placement;
use crate::pdf::markup;
use crate::pdf::{canvas::handle_interaction, overlay};

const LINE_SCROLL_ZOOM: f32 = 1.1;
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
    Pan {
        dx: f32,
        dy: f32,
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
    svg_tile: Option<SvgTileDraw<'a>>,
    zoom_locked: bool,
    is_svg: bool,
    pixel_grid: bool,
    placement: Placement,
    /// When the next animation frame is due.
    next_frame: Option<Instant>,
    /// Dragging draws a selection instead of panning.
    selecting: bool,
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
            svg_tile: None,
            zoom_locked: false,
            is_svg: false,
            pixel_grid: false,
            placement,
            next_frame,
            selecting: false,
            shadow: false,
            cropping: false,
            selection: None,
            device_scale: 1.0,
            on_event: Box::new(on_event),
        }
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

#[derive(Default)]
struct State {
    /// A drag that pans is under way.
    panning: bool,
    /// Where that drag last had the pointer, in window coordinates.
    drag_from: Option<iced::Point>,
    /// Where the pointer last moved to, in window coordinates, which a pan
    /// starts from, so the content follows the pointer from the press on.
    /// The cursor a press comes with is offset by the scroll position.
    /// `None` until a move since this state was made, when the pan starts
    /// at its first move instead.
    pointer: Option<iced::Point>,
    /// Image pixel where a selection drag started.
    select_from: Option<(f32, f32)>,
    /// A handle of the selection being dragged: the selection as the drag
    /// began, the handle, and the image pixel where it began.
    resize: Option<(Rect, markup::Handle, (f32, f32))>,
    modifiers: Modifiers,
    reported: Option<(f32, f32, f32, f32)>,
    /// Timestamp of the last plain (non-Command) or blocked wheel scroll event,
    /// used as a widget-level cooldown guard against accidental Command+scroll
    /// zoom during trackpad or smooth-scroll mouse momentum coasting.
    last_plain_wheel: Option<Instant>,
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

        if let Some(due) = self.next_frame {
            if let Event::Window(window::Event::RedrawRequested(now)) = event
                && *now >= due
            {
                shell.publish((self.on_event)(CanvasEvent::Tick(*now)));
            } else {
                shell.request_redraw_at(window::RedrawRequest::At(due));
            }
        }

        let pointer = state.pointer;
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                state.pointer = Some(*position);
                // A pinch zooms only over the page, not lists and sliders.
                winit::platform::pinch::set_zooms(cursor.is_over(*viewport));
            }
            // Positions from before may be in another scale, or stale.
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Rescaled(_)) => {
                state.pointer = None;
                winit::platform::pinch::set_zooms(false);
            }
            _ => {}
        }
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers
            }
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
                    } else {
                        state.panning = true;
                        state.drag_from = pointer;
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some((
                    original,
                    markup::Handle::Edge {
                        x: side_x,
                        y: side_y,
                    },
                    from,
                )) = state.resize
                {
                    let (x, y) = self.to_image(bounds, cursor.position().unwrap_or(*position));
                    let (width, height) = self.image_size();
                    let (dx, dy) = (x.clamp(0.0, width) - from.0, y.clamp(0.0, height) - from.1);
                    let keep_ratio = state.modifiers.shift();
                    let rect = markup::resized(original, side_x, side_y, dx, dy, keep_ratio);
                    shell.publish((self.on_event)(CanvasEvent::Selection(Some((
                        rect.x0, rect.y0, rect.x1, rect.y1,
                    )))));
                } else if let Some((x0, y0)) = state.select_from {
                    // The event has window coordinates; the cursor given to
                    // this widget is moved by the scroll offset.
                    let (x1, y1) = self.to_image(bounds, cursor.position().unwrap_or(*position));
                    shell.publish((self.on_event)(CanvasEvent::Selection(Some((
                        x0, y0, x1, y1,
                    )))));
                } else if state.panning
                    && let Some(from) = state.drag_from.replace(*position)
                {
                    // The content moves under the cursor, so pan against it.
                    let (dx, dy) = (from.x - position.x, from.y - position.y);
                    if dx != 0.0 || dy != 0.0 {
                        shell.publish((self.on_event)(CanvasEvent::Pan { dx, dy }));
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.panning = false;
                state.drag_from = None;
                state.select_from = None;
                state.resize = None;
            }
            // A wheel or touchpad brushed during a pan would zoom about the
            // pointer and throw the view; the drag keeps it.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if state.panning => {
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if state.modifiers.command()
                    && (self.zoom_locked
                        || crate::pdf::canvas::wheel_zoom_ready(&mut state.last_plain_wheel, delta))
                {
                    let Some(position) = cursor.position_over(*viewport) else {
                        return;
                    };
                    let lines = crate::pdf::canvas::wheel_steps(delta);
                    if lines != 0.0 {
                        let anchor = (position.x - viewport.x, position.y - viewport.y);
                        let factor = LINE_SCROLL_ZOOM.powf(lines);
                        shell.publish((self.on_event)(CanvasEvent::ZoomBy { factor, anchor }));
                    }
                    shell.capture_event();
                } else if !state.modifiers.command() {
                    state.last_plain_wheel = Some(Instant::now());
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
        if let Some((_, handle, _)) = state.resize {
            return handle_interaction(handle);
        }
        if self.selecting
            && let Some(position) = cursor.position_over(*viewport)
        {
            return self
                .handle_at(layout.bounds(), position)
                .map_or(mouse::Interaction::Crosshair, handle_interaction);
        }
        let (content_width, content_height) = self.placement.content;
        let scrolls =
            content_width > viewport.width + 0.5 || content_height > viewport.height + 0.5;
        // An open hand where a drag pans, and a closed one while it does.
        match (scrolls, state.panning) {
            (true, true) => mouse::Interaction::Grabbing,
            (true, false) if cursor.is_over(*viewport) => mouse::Interaction::Grab,
            _ => mouse::Interaction::None,
        }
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
        let Some(handle) = self.handle else { return };
        let bounds = layout.bounds();
        let image = self.placement.image;
        let rect = Rectangle::new(
            iced::Point::new(bounds.x + image.x, bounds.y + image.y),
            Size::new(image.width, image.height),
        );
        let filter = if !self.is_svg && self.placement.zoom >= PIXEL_ZOOM {
            FilterMethod::Nearest
        } else {
            FilterMethod::Linear
        };
        if self.shadow {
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
        let mut drew_svg_tile = false;
        if let Some(tile) = self.svg_tile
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
            let covers_visible = tile_rect.x <= visible_artboard.x + 1.0
                && tile_rect.y <= visible_artboard.y + 1.0
                && tile_rect.x + tile_rect.width
                    >= visible_artboard.x + visible_artboard.width - 1.0
                && tile_rect.y + tile_rect.height
                    >= visible_artboard.y + visible_artboard.height - 1.0;
            if covers_visible {
                renderer.draw_image(
                    Image::new(tile.handle.clone()).filter_method(FilterMethod::Linear),
                    tile_rect,
                    visible_artboard,
                );
                drew_svg_tile = true;
            }
        }
        if !drew_svg_tile {
            renderer.draw_image(
                Image::new(handle.clone()).filter_method(filter),
                rect,
                *viewport,
            );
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
                    (left, bottom, width, 1.5),
                    (left, top, 1.5, height),
                    (right, top, 1.5, height),
                ] {
                    let horizontal = w > h;
                    let len = if horizontal { w } else { h };
                    let mut offset = 0.;
                    while offset < len {
                        let dash = (len - offset).min(3.);
                        let quad = if horizontal {
                            area(x + offset, y, dash, h)
                        } else {
                            area(x, y + offset, w, dash)
                        };
                        renderer.fill_quad(quad, Color::WHITE);
                        offset += 5.;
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
}
