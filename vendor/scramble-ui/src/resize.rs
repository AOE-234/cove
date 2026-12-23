//! A drag handle for resizing a side panel, upright on its edge, shown as
//! an M3 drag handle while hovered or dragged.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::mouse::{self, Cursor};
use iced::{Background, Element, Event, Length, Rectangle, Size, Theme, border};

use super::{Scheme, shape};

/// Width of the grab area.
pub const HANDLE_WIDTH: f32 = 8.0;
const PILL: Size = Size::new(4.0, 48.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    Started,
    /// Distance from where the drag started, positive rightwards.
    Moved(f32),
    Ended,
}

pub struct Handle<'a, Message> {
    on_drag: Box<dyn Fn(Drag) -> Message + 'a>,
}

pub fn handle<'a, Message>(on_drag: impl Fn(Drag) -> Message + 'a) -> Handle<'a, Message> {
    Handle {
        on_drag: Box::new(on_drag),
    }
}

#[derive(Default)]
struct State {
    /// Cursor x where the drag started.
    origin: Option<f32>,
    hovered: bool,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Handle<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(HANDLE_WIDTH), Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(HANDLE_WIDTH, Length::Fill, Size::ZERO))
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
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let hovered = cursor.is_over(layout.bounds());
        if hovered != state.hovered {
            state.hovered = hovered;
            shell.request_redraw();
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if hovered => {
                if let Some(position) = cursor.position() {
                    state.origin = Some(position.x);
                    shell.publish((self.on_drag)(Drag::Started));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(origin) = state.origin {
                    let moved = position.x - origin;
                    shell.publish((self.on_drag)(Drag::Moved(moved)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.origin.take().is_some() =>
            {
                shell.publish((self.on_drag)(Drag::Ended));
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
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
        _viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let dragging = state.origin.is_some();
        if !state.hovered && !dragging {
            return;
        }
        let scheme = Scheme::of(theme);
        let bounds = layout.bounds();
        let color = if dragging {
            scheme.on_surface
        } else {
            scheme.outline
        };
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(
                    iced::Point::new(
                        bounds.center_x() - PILL.width / 2.0,
                        bounds.center_y() - PILL.height / 2.0,
                    ),
                    PILL,
                ),
                border: border::rounded(shape::FULL),
                ..Quad::default()
            },
            Background::Color(color),
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        if state.origin.is_some() || cursor.is_over(layout.bounds()) {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::default()
        }
    }
}

impl<'a, Message: 'a> From<Handle<'a, Message>> for Element<'a, Message> {
    fn from(handle: Handle<'a, Message>) -> Self {
        Element::new(handle)
    }
}

/// `panel` with a handle over its left edge, for a panel on the window's
/// right: the handle lies on the panel's own margin, so no gap opens
/// between the panel and what is beside it.
pub fn on_left_edge<'a, Message: 'a>(
    panel: impl Into<Element<'a, Message>>,
    on_drag: impl Fn(Drag) -> Message + 'a,
) -> Element<'a, Message> {
    iced::widget::stack![panel.into(), handle(on_drag)].into()
}

/// A panel width being resized between `min` and `max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Width {
    pub value: f32,
    min: f32,
    max: f32,
    /// Width when the current drag started.
    start: Option<f32>,
}

impl Width {
    pub const fn new(value: f32, min: f32, max: f32) -> Self {
        Self {
            value,
            min,
            max,
            start: None,
        }
    }

    /// Applies a drag of the handle on the panel's right edge, as for a
    /// panel on the window's left.
    pub fn drag(&mut self, drag: Drag) {
        match drag {
            Drag::Started => self.start = Some(self.value),
            Drag::Moved(offset) => {
                if let Some(start) = self.start {
                    self.value = (start + offset).clamp(self.min, self.max);
                }
            }
            Drag::Ended => self.start = None,
        }
    }

    /// Applies a drag of the handle on the panel's left edge, as for a
    /// panel on the window's right, which widens as it moves left.
    pub fn drag_left_edge(&mut self, drag: Drag) {
        self.drag(match drag {
            Drag::Moved(offset) => Drag::Moved(-offset),
            drag => drag,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_within_limits() {
        let mut width = Width::new(264.0, 200.0, 480.0);
        width.drag(Drag::Started);
        width.drag(Drag::Moved(40.0));
        assert_eq!(width.value, 304.0);
        width.drag(Drag::Moved(-500.0));
        assert_eq!(width.value, 200.0);
        // Coming back from past the limit follows the cursor again.
        width.drag(Drag::Moved(10.0));
        assert_eq!(width.value, 274.0);
        width.drag(Drag::Moved(900.0));
        assert_eq!(width.value, 480.0);
        width.drag(Drag::Ended);
        width.drag(Drag::Moved(-100.0));
        assert_eq!(width.value, 480.0, "moves outside a drag are ignored");
    }

    #[test]
    fn a_left_edge_widens_leftwards() {
        let mut width = Width::new(320.0, 280.0, 560.0);
        width.drag_left_edge(Drag::Started);
        width.drag_left_edge(Drag::Moved(-60.0));
        assert_eq!(width.value, 380.0);
        width.drag_left_edge(Drag::Moved(100.0));
        assert_eq!(width.value, 280.0);
        width.drag_left_edge(Drag::Moved(-900.0));
        assert_eq!(width.value, 560.0);
        width.drag_left_edge(Drag::Ended);
    }

    /// The drags a handle at a window's left sends as the cursor presses at
    /// `from`, moves to each of `path` and lets go.
    fn drags(from: iced::Point, path: &[iced::Point]) -> Vec<Drag> {
        let content = iced::widget::row![
            handle(|drag| drag),
            iced::widget::container("").width(Length::Fill)
        ];
        let mut simulator = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(400.0, 300.0),
            content,
        );
        simulator.point_at(from);
        let mut events = vec![Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Left,
        ))];
        events.extend(
            path.iter()
                .map(|&position| Event::Mouse(mouse::Event::CursorMoved { position })),
        );
        events.push(Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        )));
        let _ = simulator.simulate(events);
        simulator.into_messages().collect()
    }

    #[test]
    fn a_handle_measures_across_and_ignores_a_press_beside_it() {
        use iced::Point;
        // Standing at x 0 to 8: only the cursor's x counts.
        assert_eq!(
            drags(
                Point::new(4.0, 150.0),
                &[Point::new(44.0, 10.0), Point::new(1.0, 290.0)]
            ),
            [
                Drag::Started,
                Drag::Moved(40.0),
                Drag::Moved(-3.0),
                Drag::Ended
            ]
        );
        let beside = drags(Point::new(40.0, 150.0), &[Point::new(90.0, 150.0)]);
        assert!(beside.is_empty(), "{beside:?}");
    }
}
