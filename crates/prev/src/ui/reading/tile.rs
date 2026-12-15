//! A paint-only layer. The containing iced button still owns the whole hit area.
use super::*;
use super::shade::Shading;
use iced::advanced::{Clipboard, Renderer as _, Shell, widget::tree};
use iced::{Event, window};

pub(super) struct Tile {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub outset: Option<iced::Padding>,
    /// A file name's plate: drawn around the heading's ink with equal
    /// paddings (see [`super::PLATE_X`]) instead of around its box.
    pub ink: Option<super::HeadingInk>,
    #[cfg(target_os = "macos")]
    pub heading: Option<std::rc::Rc<std::cell::Cell<TileState>>>,
    pub tail: f32,
    pub active: bool,
    pub enabled: bool,
    pub held: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct TileState {
    hovered: bool,
    pressed: bool,
}

/// A tile's pointer, and how far its shading has come.
struct Shaded {
    pointer: TileState,
    shading: Shading,
}

impl Tile {
    /// Whether the pointer is over the tile, and whether it is down on it.
    fn pointer(&self, pointer: TileState, bounds: Rectangle, cursor: mouse::Cursor) -> (bool, bool) {
        let pointer = TileState {
            hovered: cursor.is_over(bounds),
            pressed: pointer.pressed,
        };
        #[cfg(target_os = "macos")]
        let pointer = self.heading.as_ref().map_or(pointer, |state| state.get());
        let over = self.held || pointer.hovered;
        (over, over && (self.held || pointer.pressed))
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for Tile {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Shaded>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Shaded {
            pointer: TileState::default(),
            shading: Shading::new(self.held),
        })
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &iced::Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        _: &Rectangle,
    ) {
        let shaded = tree.state.downcast_mut::<Shaded>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let (over, down) = self.pointer(shaded.pointer, layout.bounds(), cursor);
            if shaded.shading.advance(over, down, *now) {
                shell.request_redraw();
            }
        }
        let state = &mut shaded.pointer;
        let previous = *state;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.hovered = self.enabled && cursor.is_over(layout.bounds());
                state.pressed = state.hovered;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.pressed = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                state.hovered = self.enabled && cursor.is_over(layout.bounds());
            }
            Event::Mouse(mouse::Event::CursorLeft) | Event::Window(window::Event::Unfocused) => {
                *state = TileState::default();
            }
            _ => {}
        }
        if previous != *state {
            shell.request_redraw();
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        if !self.enabled {
            return;
        }
        let bounds = layout.bounds();
        let quad = renderer::Quad {
            bounds: if let Some(ink) = self.ink {
                Rectangle {
                    x: bounds.x + ink.name.0 - super::PLATE_X,
                    y: bounds.y + ink.cap_top - super::PLATE_Y,
                    width: ink.name.1 - ink.name.0 + 2. * super::PLATE_X + super::CHEVRON_SPACE,
                    height: ink.name_baseline - ink.cap_top + 2. * super::PLATE_Y,
                }
            } else {
                self.outset.map_or_else(
                    || Rectangle {
                        x: bounds.center_x() - (self.width + self.tail) / 2.,
                        y: bounds.center_y() - self.height / 2.,
                        width: self.width,
                        height: self.height,
                    },
                    |padding| bounds.expand(padding),
                )
            },
            border: iced::border::rounded(self.radius),
            ..Default::default()
        };
        if self.active {
            renderer.fill_quad(quad, tool_sel_fill(theme));
        }
        let shaded = tree.state.downcast_ref::<Shaded>();
        let (over, down) = self.pointer(shaded.pointer, bounds, cursor);
        let (hover, press) = shaded.shading.shown(over, down);
        if (self.outset.is_none() || !self.active) && hover > 0. {
            let (over, down) = if theme.extended_palette().is_dark {
                (0.12, 0.22)
            } else {
                (0.08, 0.16)
            };
            let alpha = hover * (over + press * (down - over));
            let shade = if self.active {
                Color::BLACK
            } else {
                ink(theme)
            };
            renderer.fill_quad(quad, shade.scale_alpha(alpha));
        }
        #[cfg(target_os = "macos")]
        if self.ink.is_some() && (self.active || hover > 0.)
            && let Some(handle) = super::symbols_macos::tinted_sf_symbol_medium("chevron.down", 9., 12, title(theme))
        {
            let r = quad.bounds;
            let rect = Rectangle { x: r.x + r.width - super::PLATE_X - 11., y: r.center_y() - 6., width: 12., height: 12. };
            let shown = if self.active { 1. } else { hover };
            renderer.draw_image(Image::new(handle).opacity(shown), rect, rect);
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) struct ArrangedTile {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub selected: bool,
    pub dragging: bool,
}

#[cfg(target_os = "macos")]
impl<M> Widget<M, Theme, iced::Renderer> for ArrangedTile {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let tile = Rectangle::new(
            iced::Point::new(
                bounds.center_x() - self.width / 2.,
                bounds.center_y() - self.height / 2.,
            ),
            Size::new(self.width, self.height),
        );
        if self.selected {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: tile.expand(2.),
                    border: iced::border::rounded(self.radius + 2.)
                        .width(2.)
                        .color(accent(theme).scale_alpha(0.85)),
                    ..Default::default()
                },
                Color::TRANSPARENT,
            );
        }
        renderer.fill_quad(
            renderer::Quad {
                bounds: tile,
                border: iced::border::rounded(self.radius),
                ..Default::default()
            },
            if !self.selected && !self.dragging && cursor.is_over(bounds) {
                hover_fill(theme)
            } else {
                field(theme)
            },
        );
    }
}

/// A transparent upper layer observes presses before the name button or
/// number field captures them. The lower Tile paints the shared feedback.
#[cfg(target_os = "macos")]
pub(super) fn heading_pointer<M>(
    pointer: std::rc::Rc<std::cell::Cell<TileState>>,
    ink: HeadingInk,
) -> iced::widget::Canvas<impl iced::widget::canvas::Program<M>, M> {
    struct Watch(std::rc::Rc<std::cell::Cell<TileState>>, HeadingInk);
    impl<M> iced::widget::canvas::Program<M> for Watch {
        type State = TileState;
        fn update(
            &self,
            state: &mut TileState,
            event: &Event,
            bounds: Rectangle,
            cursor: mouse::Cursor,
        ) -> Option<iced::widget::canvas::Action<M>> {
            let previous = *state;
            let bounds = Rectangle { width: self.1.name.1 + super::CHEVRON_SPACE, height: self.1.name_baseline + super::PLATE_Y, ..bounds };
            // A tooltip overlay can hide the cursor from the heading
            // during a redraw. Only real pointer movement clears a hover.
            if cursor.position().is_some() {
                state.hovered = cursor.is_over(bounds);
            }
            match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    state.hovered = bounds.contains(*position);
                }
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    state.pressed = cursor.is_over(bounds);
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    state.pressed = false;
                }
                Event::Mouse(mouse::Event::CursorLeft)
                | Event::Window(window::Event::Unfocused) => {
                    *state = TileState::default();
                }
                _ => {}
            }
            self.0.set(*state);
            (*state != previous).then(iced::widget::canvas::Action::request_redraw)
        }

        fn draw(
            &self,
            state: &TileState,
            _: &iced::Renderer,
            _: &Theme,
            _: Rectangle,
            _: mouse::Cursor,
        ) -> Vec<iced::widget::canvas::Geometry> {
            // Canvas state persists across view rebuilds.
            self.0.set(*state);
            Vec::new()
        }
    }
    iced::widget::canvas(Watch(pointer, ink))
        .width(Length::Fill)
        .height(Length::Fill)
}

/// A paint-only crisp pill around the editable page number digits while focused.
#[cfg(target_os = "macos")]
pub(super) struct PagePill {
    pub focused: bool,
    pub left: f32,
    pub right: f32,
}

#[cfg(target_os = "macos")]
impl<M> Widget<M, Theme, iced::Renderer> for PagePill {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        if !self.focused {
            return;
        }
        let bounds = layout.bounds();
        let width = (self.right - self.left).max(7.);
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: bounds.x + self.left,
                    y: bounds.y - 1.5,
                    width,
                    height: bounds.height + 3.,
                },
                border: iced::border::rounded(4.5)
                    .width(1.5)
                    .color(search_focus_ring(theme)),
                ..Default::default()
            },
            menu_fill(theme),
        );
    }
}

/// Drag threshold (Manhattan pt) before pressing a document title starts a
/// file proxy drag instead of opening the rename popover.
pub(crate) const TITLE_DRAG_THRESHOLD: f32 = 6.0;

#[derive(Default, Clone, Copy)]
struct TitleDragState {
    pressed: Option<iced::Point>,
    dragged: bool,
}

/// Wraps a document title control so clicking (`< 6 pt`) still triggers the
/// inner button (opening Rename), while dragging (`>= 6 pt`) cancels the click
/// and publishes `on_drag` to start a native file drag.
pub(crate) struct TitleDrag<'a, M> {
    content: Element<'a, M>,
    on_drag: Option<M>,
}

impl<'a, M: Clone + 'a> TitleDrag<'a, M> {
    pub(crate) fn new(content: Element<'a, M>, on_drag: Option<M>) -> Self {
        Self { content, on_drag }
    }
}

impl<M: Clone> Widget<M, Theme, iced::Renderer> for TitleDrag<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<TitleDragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(TitleDragState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<TitleDragState>();
        if let Some(on_drag) = &self.on_drag {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    if cursor.is_over(layout.bounds()) {
                        state.pressed = cursor.position();
                        state.dragged = false;
                    }
                }
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    if let Some(start) = state.pressed
                        && !state.dragged
                        && (position.x - start.x).abs() + (position.y - start.y).abs()
                            >= TITLE_DRAG_THRESHOLD
                    {
                        state.dragged = true;
                        state.pressed = None;
                        // Clear the inner button's pressed visual without firing on_press.
                        let reset = Event::Window(window::Event::Unfocused);
                        self.content.as_widget_mut().update(
                            &mut tree.children[0],
                            &reset,
                            layout,
                            mouse::Cursor::Unavailable,
                            renderer,
                            clipboard,
                            shell,
                            viewport,
                        );
                        shell.publish(on_drag.clone());
                        shell.capture_event();
                        return;
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    state.pressed = None;
                    if state.dragged {
                        state.dragged = false;
                        shell.capture_event();
                        return;
                    }
                }
                Event::Window(window::Event::Unfocused) => {
                    *state = TitleDragState::default();
                }
                _ => {}
            }
        } else {
            *state = TitleDragState::default();
        }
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
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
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

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod title_drag_tests {
    use super::*;
    use iced::advanced::clipboard;
    use iced::advanced::renderer::Headless;
    use iced::widget::button;
    use iced_runtime::{UserInterface, user_interface::Cache};

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Msg {
        Rename,
        Drag,
    }

    #[test]
    fn title_drag_clicks_rename_under_threshold_and_drags_file_past_threshold() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let make = || {
            Element::new(TitleDrag::new(
                button(iced::widget::text("Exam.pdf"))
                    .on_press(Msg::Rename)
                    .into(),
                Some(Msg::Drag),
            ))
        };
        let bounds = Size::new(200.0, 40.0);

        // Short click (< 6 pt) opens rename popover, never starts drag.
        let mut ui = UserInterface::build(make(), bounds, Cache::default(), &mut renderer);
        let mut msgs = Vec::new();
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::CursorMoved {
                    position: iced::Point::new(22.0, 15.0),
                }),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(iced::Point::new(20.0, 15.0)),
            &mut renderer,
            &mut clipboard::Null,
            &mut msgs,
        );
        assert_eq!(msgs, vec![Msg::Rename]);

        // Drag >= 6 pt starts native file drag and suppresses rename click on release.
        let mut ui = UserInterface::build(make(), bounds, Cache::default(), &mut renderer);
        let mut msgs = Vec::new();
        let _ = ui.update(
            &[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::CursorMoved {
                    position: iced::Point::new(35.0, 15.0),
                }),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(iced::Point::new(20.0, 15.0)),
            &mut renderer,
            &mut clipboard::Null,
            &mut msgs,
        );
        assert_eq!(msgs, vec![Msg::Drag]);
    }
}
