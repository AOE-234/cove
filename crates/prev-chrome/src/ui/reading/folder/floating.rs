//! Only the pill owns clicks. Its larger hover zones observe movement without
//! capturing it, and only request a frame when a deadline falls due. Dragging
//! the pill past a few points moves it to the nearest window edge instead.
use super::{Action, Edge, Folder, INSET, Item, Mode};
use iced::advanced::widget::{Operation, Tree, Widget, operation, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::time::{Duration, Instant};
use iced::{Element, Event, Point, Rectangle, Size, Theme, Vector, window};
use scramble_ui::fade::{Look, Presence};

const LOOK: Look = Look {
    slide: (Vector::ZERO, Vector::new(0., 7.)),
    appear: 0.16,
    vanish: 0.16,
    ..Look::DIALOG
};
const REST: Duration = Duration::from_millis(120);
const GRACE: Duration = Duration::from_millis(450);
const PEEK: Duration = Duration::from_millis(1600);
/// A press that travels this far moves the bar rather than clicking it.
const DRAG: f32 = 4.;

#[derive(Default)]
struct Hover {
    visible: bool,
    last: Option<(Point, Instant)>,
    deadline: Option<Instant>,
    arrival: Option<Instant>,
    peek_until: Option<Instant>,
    scroll_origin: Option<Point>,
    held: bool,
    edge: Edge,
}

impl Hover {
    fn arrive(&mut self, arrival: Option<Instant>) {
        self.arrival = arrival;
        self.peek_until = arrival.map(|at| at + PEEK);
        self.scroll_origin = None;
        self.deadline = None;
    }

    fn moved(&mut self, point: Point, now: Instant) {
        if self.held {
            return;
        }
        if let Some((last, at)) = self.last {
            let delta = point - last;
            // Heading for the docked edge (the Dock, say) is a pass, not a pause.
            let (toward, across) = match self.edge {
                Edge::Bottom => (delta.y, delta.x),
                Edge::Top => (-delta.y, delta.x),
                Edge::Left => (-delta.x, delta.y),
                Edge::Right => (delta.x, delta.y),
            };
            if !self.visible
                && (toward > across.abs()
                    || point.distance(last)
                        > 150. * now.saturating_duration_since(at).as_secs_f32())
            {
                self.deadline = None;
            }
        }
        if self.scroll_origin.is_some_and(|p| p.distance(point) >= 4.) {
            self.scroll_origin = None;
        }
        self.last = Some((point, now));
    }

    fn scroll(&mut self, point: Point) {
        self.peek_until = None;
        self.visible = false;
        self.deadline = None;
        self.scroll_origin = Some(point);
    }

    fn update(
        &mut self,
        now: Instant,
        pinned: bool,
        pill: Rectangle,
        canvas: Size,
    ) -> Option<Instant> {
        let edge = self.edge;
        let span = if edge.side() {
            canvas.height
        } else {
            canvas.width
        };
        let inside = |w: f32, h: f32, margin: f32| {
            self.last.is_some_and(|(p, _)| {
                let (along, depth) = match edge {
                    Edge::Bottom => (p.x - pill.center_x(), pill.y + pill.height + INSET - p.y),
                    Edge::Top => (p.x - pill.center_x(), p.y - pill.y + INSET),
                    Edge::Left => (p.y - pill.center_y(), p.x - pill.x + INSET),
                    Edge::Right => (p.y - pill.center_y(), pill.x + pill.width + INSET - p.x),
                };
                along.abs() < (span * 0.5 - margin).min(w * 0.5) && depth > 0. && depth <= h
            })
        };
        let keep = inside(420., 108., 12.) || self.last.is_some_and(|(p, _)| pill.contains(p));
        if pinned {
            self.visible = true;
            self.scroll_origin = None;
            self.deadline = None;
        } else if let Some(end) = self.peek_until.filter(|end| *end - GRACE > now) {
            self.visible = true;
            self.deadline = None;
            return Some(end - GRACE);
        } else if self.held
            || self.scroll_origin.is_some()
            || (if self.visible {
                keep
            } else {
                !inside(340., 60., 24.)
            })
        {
            self.deadline = None;
        } else {
            // The last 450 ms of an arrival are already leave grace.
            let next = self.deadline.get_or_insert_with(|| {
                if self.visible {
                    self.peek_until.unwrap_or(now + GRACE)
                } else {
                    now + REST
                }
            });
            if now < *next {
                return Some(*next);
            }
            self.visible = !self.visible;
            self.deadline = None;
        }
        self.peek_until = None;
        None
    }
}

struct Pill<'a> {
    folder: &'a Folder,
    canvas: Size,
    content: Item<'a>,
}

pub(super) fn pill<'a>(folder: &'a Folder, canvas: Size, content: Item<'a>) -> Item<'a> {
    Element::new(Pill {
        folder,
        canvas,
        content: super::bar::popover::context_anchor(content, |_| Action::Context(true), true),
    })
}

struct State {
    hover: Hover,
    presence: Presence,
    focus: Focus,
    wheel: bool,
    drag: Option<Drag>,
}

/// A press on the pill; `edge` is where it would land once it moves past `DRAG`.
#[derive(Clone, Copy)]
struct Drag {
    origin: Point,
    at: Point,
    edge: Option<Edge>,
}

/// The reading area, from the pill's place against its edge.
fn canvas(edge: Edge, pill: Rectangle, size: Size) -> Rectangle {
    let origin = match edge {
        Edge::Bottom => Point::new(
            pill.center_x() - size.width / 2.,
            pill.y + pill.height + INSET - size.height,
        ),
        Edge::Top => Point::new(pill.center_x() - size.width / 2., pill.y - INSET),
        Edge::Left => Point::new(pill.x - INSET, pill.center_y() - size.height / 2.),
        Edge::Right => Point::new(
            pill.x + pill.width + INSET - size.width,
            pill.center_y() - size.height / 2.,
        ),
    };
    Rectangle::new(origin, size)
}

fn nearest(canvas: Rectangle, p: Point) -> Edge {
    let distance = |edge| match edge {
        Edge::Bottom => canvas.y + canvas.height - p.y,
        Edge::Top => p.y - canvas.y,
        Edge::Left => p.x - canvas.x,
        Edge::Right => canvas.x + canvas.width - p.x,
    };
    Edge::ALL
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap()
}

/// Auto-Hide's resting handle: a 4 pt line 6 pt in from the docked edge (14 on
/// the right, clear of the scroll bar), and the coral mark along it that
/// shows how far through the folder you are.
fn handle(edge: Edge, canvas: Rectangle, pill: Rectangle, progress: f32) -> (Rectangle, Rectangle) {
    const LENGTH: f32 = 56.;
    const MARK: f32 = 12.;
    let along = progress.clamp(0., 1.) * (LENGTH - MARK);
    let (x, y) = match edge {
        Edge::Bottom => (
            pill.center_x() - LENGTH / 2.,
            canvas.y + canvas.height - 10.,
        ),
        Edge::Top => (pill.center_x() - LENGTH / 2., canvas.y + 6.),
        Edge::Left => (canvas.x + 6., pill.center_y() - LENGTH / 2.),
        Edge::Right => (canvas.x + canvas.width - 18., pill.center_y() - LENGTH / 2.),
    };
    if edge.side() {
        (
            Rectangle::new(Point::new(x, y), Size::new(4., LENGTH)),
            Rectangle::new(Point::new(x, y + along), Size::new(4., MARK)),
        )
    } else {
        (
            Rectangle::new(Point::new(x, y), Size::new(LENGTH, 4.)),
            Rectangle::new(Point::new(x + along, y), Size::new(MARK, 4.)),
        )
    }
}

/// The coral landing spot shown while the bar is dragged.
fn zone(canvas: Rectangle, edge: Edge) -> Rectangle {
    let (width, height) = if edge.side() {
        (72., (canvas.height - 16.).min(360.))
    } else {
        ((canvas.width - 16.).min(360.), 56.)
    };
    let x = match edge {
        Edge::Left => canvas.x + 8.,
        Edge::Right => canvas.x + canvas.width - 8. - width,
        _ => canvas.center_x() - width / 2.,
    };
    let y = match edge {
        Edge::Top => canvas.y + 8.,
        Edge::Bottom => canvas.y + canvas.height - 8. - height,
        _ => canvas.center_y() - height / 2.,
    };
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

#[derive(Default)]
struct Focus(bool);
impl Operation for Focus {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        visit(self);
    }
    fn focusable(
        &mut self,
        _: Option<&iced::widget::Id>,
        _: Rectangle,
        state: &mut dyn operation::Focusable,
    ) {
        self.0 |= state.is_focused();
    }
}

impl Widget<Action, Theme, iced::Renderer> for Pill<'_> {
    crate::delegate_widget!(self.content, Action => children, diff, size, size_hint, layout, overlay);

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        let shown = self.folder.shown.get();
        tree::State::new(State {
            hover: Hover {
                visible: shown,
                ..Hover::default()
            },
            presence: Presence::new(shown, false, &LOOK),
            focus: Focus::default(),
            wheel: false,
            drag: None,
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        op: &mut dyn Operation,
    ) {
        // Keep the controls in the Tab order even when the mouse has left.
        let child = self.content.as_widget_mut();
        let state = tree.state.downcast_mut::<State>();
        child.operate(&mut tree.children[0], layout, renderer, op);
        state.focus.0 = false;
        child.operate(&mut tree.children[0], layout, renderer, &mut state.focus);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let edge = self.folder.prefs.edge;
        let frame = canvas(edge, bounds, self.canvas);
        let mut dropped = false;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if state.hover.visible =>
            {
                state.drag = cursor.position_over(bounds).map(|p| Drag {
                    origin: p,
                    at: p,
                    edge: None,
                });
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if let Some(drag) = &mut state.drag {
                    drag.at = *position;
                    if drag.edge.is_some() || drag.origin.distance(*position) >= DRAG {
                        drag.edge = Some(nearest(frame, *position));
                        shell.request_redraw();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some(to) = state.drag.take().and_then(|d| d.edge) {
                    dropped = true;
                    if to != edge {
                        shell.publish(Action::Edge(to));
                    }
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            })
            | Event::Window(window::Event::Unfocused)
            | Event::Mouse(mouse::Event::CursorLeft) => state.drag = None,
            _ => {}
        }
        let dragging = dropped || state.drag.is_some_and(|d| d.edge.is_some());
        let hover = &mut state.hover;
        hover.edge = edge;
        let now = match event {
            Event::Window(window::Event::RedrawRequested(at)) => *at,
            _ => Instant::now(),
        };
        if hover.arrival != self.folder.peek {
            hover.last = cursor.position().map(|p| (p, now));
            hover.arrive(self.folder.peek);
        }
        let locked = self.folder.context || self.folder.panel;
        state.wheel = matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. })) && !locked;
        hover.held = winit::platform::scroll_touch::button_down();
        let mut blur = false;
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = cursor.position() {
                    hover.moved(p, now);
                } else {
                    hover.last = None;
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(_)) => blur = true,
            Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                hover.last = cursor.position().map(|p| (p, now));
            }
            Event::Mouse(mouse::Event::CursorLeft) => hover.last = None,
            Event::Window(window::Event::Unfocused) => {
                hover.last = None;
                blur = true;
                if self.folder.context {
                    shell.publish(Action::Context(false));
                }
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => {
                blur = true;
                hover.peek_until = None;
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. })
                if !locked && self.folder.prefs.mode == Mode::AutoHide =>
            {
                if let Some(p) = cursor.position_over(frame) {
                    blur = true;
                    hover.scroll(p);
                }
            }
            _ => {}
        }
        let child = self.content.as_widget_mut();
        if blur && state.focus.0 {
            child.operate(
                &mut tree.children[0],
                layout,
                renderer,
                &mut operation::focusable::unfocus(),
            );
            state.focus.0 = false;
        }
        let pinned = locked
            || state.focus.0
            || state.drag.is_some()
            || self.folder.prefs.mode == Mode::Always;
        if let Some(at) = hover.update(now, pinned, bounds, self.canvas) {
            shell.request_redraw_at(at);
        }
        self.folder.shown.set(hover.visible);
        state.presence.set(hover.visible, &LOOK);
        state.presence.update(event, shell);
        child.update(
            &mut tree.children[0],
            event,
            layout,
            // A drag lets the controls release without clicking.
            if hover.visible && !dragging {
                cursor
            } else {
                Cursor::Unavailable
            },
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if (hover.visible
            && cursor.is_over(bounds)
            && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))))
            || (dragging && matches!(event, Event::Mouse(_)))
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        // An interactive layer normally makes the cursor unavailable to the
        // page below. Let the native scroller receive the original wheel event.
        if !state.hover.visible || state.wheel {
            return mouse::Interaction::None;
        }
        if state.drag.is_some_and(|d| d.edge.is_some()) {
            return mouse::Interaction::Grabbing;
        }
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
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let mut shift = Vector::ZERO;
        if let Some(Drag {
            origin,
            at,
            edge: Some(edge),
        }) = state.drag
        {
            let coral = super::coral(theme);
            let frame = canvas(self.folder.prefs.edge, layout.bounds(), self.canvas);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: zone(frame, edge),
                    border: iced::border::rounded(18)
                        .width(1.5)
                        .color(coral.scale_alpha(0.5)),
                    ..Default::default()
                },
                coral.scale_alpha(0.12),
            );
            shift = at - origin;
        }
        if state.hover.visible {
            renderer.with_translation(shift, |renderer| {
                state
                    .presence
                    .draw(renderer, &LOOK, layout.bounds(), *viewport, |renderer| {
                        self.content.as_widget().draw(
                            &tree.children[0],
                            renderer,
                            theme,
                            style,
                            layout,
                            cursor,
                            viewport,
                        );
                    });
            });
        } else {
            if self.folder.prefs.mode == Mode::AutoHide {
                let folder = self.folder;
                let progress = folder.current as f32 / (folder.files.len().max(2) - 1) as f32;
                let frame = canvas(folder.prefs.edge, layout.bounds(), self.canvas);
                let (line, mark) = handle(folder.prefs.edge, frame, layout.bounds(), progress);
                for (bounds, color) in [
                    (line, super::bar::ink(theme).scale_alpha(0.22)),
                    (mark, super::coral(theme)),
                ] {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            border: iced::border::rounded(2),
                            ..Default::default()
                        },
                        color,
                    );
                }
            }
            state.presence.draw_leaving(renderer, &LOOK, *viewport);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible(hover: &mut Hover, at: Instant, pinned: bool) -> bool {
        let pill = Rectangle {
            x: 300.,
            y: 648.,
            width: 200.,
            height: 38.,
        };
        hover.update(at, pinned, pill, Size::new(800., 700.));
        hover.visible
    }

    #[test]
    fn rest_reveals_but_a_dock_pass_or_click_wobble_does_not() {
        let mut h = Hover::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        h.moved(Point::new(400., 643.), now);
        assert!(!visible(&mut h, now, false));
        h.moved(Point::new(400., 650.), at(100));
        assert!(!visible(&mut h, at(100), false));
        assert!(!visible(&mut h, at(130), false));
        h.moved(Point::new(425., 650.), at(150));
        assert!(!visible(&mut h, at(150), false));
        assert!(!visible(&mut h, at(250), false));
        h.moved(Point::new(425., 701.), at(260));
        assert!(!visible(&mut h, at(500), false));
        h.held = true;
        h.moved(Point::new(400., 664.), at(501));
        assert!(!visible(&mut h, at(800), false));
        h.held = false;
        h.moved(Point::new(400., 664.), at(810));
        assert!(!visible(&mut h, at(810), false));
        assert!(visible(&mut h, at(930), false));
        h.moved(Point::new(600., 600.), at(950));
        assert!(visible(&mut h, at(1500), false));
        h.moved(Point::new(630., 600.), at(1510));
        assert!(visible(&mut h, at(1510), false));
        assert!(visible(&mut h, at(1959), false));
        assert!(!visible(&mut h, at(1960), false));
    }

    #[test]
    fn scrolling_cancels_the_peek_until_deliberate_motion_and_locks_hold() {
        let mut h = Hover::default();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        h.arrive(Some(now));
        assert!(visible(&mut h, now, false));
        assert!(visible(&mut h, at(1599), false));
        assert!(!visible(&mut h, at(1600), false));
        h.arrive(Some(at(1700)));
        assert!(visible(&mut h, at(1700), false));
        h.scroll(Point::new(400., 665.));
        h.moved(Point::new(403., 665.), at(1800));
        assert!(!visible(&mut h, at(1800), false));
        assert!(!visible(&mut h, at(2000), false));
        h.moved(Point::new(404., 665.), at(2010));
        assert!(!visible(&mut h, at(2010), false));
        assert!(visible(&mut h, at(2130), false));
        h.last = None;
        assert!(visible(&mut h, at(2200), true));
        assert!(visible(&mut h, at(5200), true));
        assert!(visible(&mut h, at(5200), false));
        assert!(!visible(&mut h, at(5650), false));
    }
}
