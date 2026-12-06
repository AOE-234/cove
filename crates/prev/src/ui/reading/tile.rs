//! A paint-only layer. The containing iced button still owns the whole hit area.
use super::*;
use iced::advanced::{Clipboard, Renderer as _, Shell, widget::tree};
use iced::{Event, window};

pub(super) struct Tile {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub outset: Option<iced::Padding>,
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

impl<M> Widget<M, Theme, iced::Renderer> for Tile {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<TileState>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(TileState::default())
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
        let state = tree.state.downcast_mut::<TileState>();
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
            bounds: self.outset.map_or_else(
                || Rectangle {
                    x: bounds.center_x() - (self.width + self.tail) / 2.,
                    y: bounds.center_y() - self.height / 2.,
                    width: self.width,
                    height: self.height,
                },
                |padding| bounds.expand(padding),
            ),
            border: iced::border::rounded(self.radius),
            ..Default::default()
        };
        if self.active {
            renderer.fill_quad(quad, tone(theme, 0xf4ddd3, 0x3d2a22));
        }
        let pointer = TileState {
            hovered: cursor.is_over(bounds),
            pressed: tree.state.downcast_ref::<TileState>().pressed,
        };
        #[cfg(target_os = "macos")]
        let pointer = self.heading.as_ref().map_or(pointer, |state| state.get());
        if (self.outset.is_none() || !self.active) && (self.held || pointer.hovered) {
            let pressed = self.held || pointer.pressed;
            let alpha = match (theme.extended_palette().is_dark, pressed) {
                (false, false) => 0.08,
                (false, true) => 0.16,
                (true, false) => 0.12,
                (true, true) => 0.22,
            };
            let shade = if self.active {
                Color::BLACK
            } else {
                ink(theme)
            };
            renderer.fill_quad(quad, shade.scale_alpha(alpha));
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
                tone(theme, 0xe6dccf, 0x3d3734)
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
) -> iced::widget::Canvas<impl iced::widget::canvas::Program<M>, M> {
    struct Watch(std::rc::Rc<std::cell::Cell<TileState>>);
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
    iced::widget::canvas(Watch(pointer))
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
            tone(theme, 0xfffdfa, 0x302a26),
        );
    }
}
