//! Rows that a press and drag puts in another order, for Customize Share
//! Menu. A row follows the pointer, the others make room, and the order is
//! told once, at the release.
//!
//! - A press lifts its row once the pointer has moved `LIFT`. `GRIP` is the
//!   three bars that say so, `GRIP_ROOM` the room up to the row, and `MARGIN`
//!   how far a lifted row reaches past both ends.
//! - Within `EDGE` of the list's visible edge a held row scrolls the list.
//!   Only a scroller's owner can move it, so `EdgeScroll` around the list
//!   does what `ShareRows` inside it asks for.
//! - Each row is drawn `shifts` from its place, which glide back to nothing.
//! - While a row is held, the others still hear of each frame, or their
//!   switches would lose their color, and a wheel turn still scrolls.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, overlay};
use iced::keyboard::{self, Key, key::Named};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use super::Message;
use prev::ui::Scheme;
use prev::ui::motion::Glide;

const GAP: f32 = 4.;
const LIFT: f32 = 3.;
const GRIP: f32 = 11.;
const GRIP_ROOM: f32 = GRIP + 6.;
const MARGIN: f32 = 8.;
const EDGE: f32 = 28.;
const EDGE_SPEED: f32 = 600.;
const LIST: iced::widget::Id = iced::widget::Id::new("share-rows");

/// `rows` in a scroller of their own.
pub(super) fn list<'a>(rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let scroll = Rc::new(Cell::new(0.));
    let rows = Element::new(ShareRows {
        rows,
        scroll: scroll.clone(),
    });
    Element::new(EdgeScroll {
        list: prev::ui::component::scroll(rows).id(LIST).into(),
        by: scroll,
    })
}

struct EdgeScroll<'a> {
    list: Element<'a, Message>,
    by: Rc<Cell<f32>>,
}

impl Widget<Message, Theme, Renderer> for EdgeScroll<'_> {
    prev::delegate_widget!(
        self.list,
        Message => children, diff, size, size_hint, layout, operate, mouse_interaction, draw, overlay
    );

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let (list, tree) = (self.list.as_widget_mut(), &mut tree.children[0]);
        list.update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let y = self.by.take();
        if y != 0. {
            let by = operation::scrollable::AbsoluteOffset { x: 0., y };
            let mut scroll = operation::scrollable::scroll_by::<()>(LIST, by);
            list.operate(tree, layout, renderer, &mut scroll);
            shell.request_redraw();
        }
    }
}

fn grab_area(row: Rectangle) -> Rectangle {
    Rectangle {
        x: row.x - GRIP_ROOM,
        width: row.width + GRIP_ROOM,
        ..row
    }
}

struct ShareRows<'a> {
    rows: Vec<Element<'a, Message>>,
    scroll: Rc<Cell<f32>>,
}

struct State {
    drag: Option<Drag>,
    shifts: Vec<Glide>,
}

#[derive(Clone, Copy)]
struct Drag {
    row: usize,
    to: usize,
    pressed: f32,
    moved: f32,
    lifted: bool,
    frame: Option<Instant>,
}

impl State {
    fn lifted(&self) -> Option<Drag> {
        self.drag.filter(|drag| drag.lifted)
    }

    fn shift(&self, row: usize) -> f32 {
        match self.lifted() {
            Some(drag) if drag.row == row => drag.moved,
            _ => self.shifts[row].value(),
        }
    }

    fn follow(&mut self, pointer: f32, rows: &[Rectangle]) {
        let Some(drag) = &mut self.drag else { return };
        let held = rows[drag.row];
        let (first, last) = (rows[0], rows[rows.len() - 1]);
        drag.moved = (pointer - drag.pressed).clamp(
            first.y - held.y,
            last.y + last.height - held.y - held.height,
        );
        let (top, bottom) = (held.y + drag.moved, held.y + held.height + drag.moved);
        drag.to = rows
            .iter()
            .enumerate()
            .filter(|(i, other)| match i.cmp(&drag.row) {
                std::cmp::Ordering::Less => other.center_y() <= top,
                std::cmp::Ordering::Equal => false,
                std::cmp::Ordering::Greater => other.center_y() < bottom,
            })
            .count();
        for (i, shift) in self.shifts.iter_mut().enumerate() {
            let room = if (drag.row + 1..=drag.to).contains(&i) {
                -(held.height + GAP)
            } else if (drag.to..drag.row).contains(&i) {
                held.height + GAP
            } else {
                0.
            };
            shift.go_to(room, Glide::APPEAR);
        }
    }

    fn drop_row(&mut self, keep: bool, rows: &[Rectangle]) -> Option<(usize, usize)> {
        let drag = self.drag.take().filter(|drag| drag.lifted)?;
        self.shifts[drag.row] = Glide::new(drag.moved);
        let moved = keep && drag.to != drag.row;
        if moved {
            let mut order: Vec<_> = (0..rows.len()).collect();
            order.remove(drag.row);
            order.insert(drag.to, drag.row);
            let mut top = rows[0].y;
            self.shifts = order
                .into_iter()
                .map(|i| {
                    let shift = Glide::new(rows[i].y + self.shifts[i].value() - top);
                    top += rows[i].height + GAP;
                    shift
                })
                .collect();
        }
        for shift in &mut self.shifts {
            shift.go_to(0., Glide::APPEAR);
        }
        moved.then_some((drag.row, drag.to))
    }
}

impl ShareRows<'_> {
    #[allow(clippy::too_many_arguments, reason = "Those of Widget::update")]
    fn tell_rows(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let trees = self.rows.iter_mut().zip(&mut tree.children);
        for ((row, tree), layout) in trees.zip(layout.children()) {
            row.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }
}

impl Widget<Message, Theme, Renderer> for ShareRows<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            drag: None,
            shifts: vec![Glide::default(); self.rows.len()],
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.rows.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.rows);
        let state = tree.state.downcast_mut::<State>();
        if state.shifts.len() != self.rows.len() {
            state.drag = None;
            state.shifts = vec![Glide::default(); self.rows.len()];
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::flex::resolve(
            layout::flex::Axis::Vertical,
            renderer,
            limits,
            Length::Fill,
            Length::Shrink,
            iced::Padding::from([8, 20]).left(20. + GRIP_ROOM),
            GAP,
            iced::Alignment::Start,
            &mut self.rows,
            &mut tree.children,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            let trees = self.rows.iter_mut().zip(&mut tree.children);
            for ((row, tree), layout) in trees.zip(layout.children()) {
                row.as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let rows: Vec<_> = layout.children().map(|row| row.bounds()).collect();
        let pointer = cursor.land().position();
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let mut moving = false;
            for shift in &mut state.shifts {
                moving |= shift.advance(*now);
            }
            if let Some(at) = pointer
                && let Some(drag) = state.drag.as_mut().filter(|drag| drag.lifted)
            {
                let seconds = drag
                    .frame
                    .replace(*now)
                    .map_or(0., |last| (*now - last).as_secs_f32().min(0.05));
                let above = (viewport.y + EDGE - at.y).clamp(0., EDGE);
                let below = (at.y + EDGE - viewport.y - viewport.height).clamp(0., EDGE);
                let up = above.min(viewport.y - layout.bounds().y);
                let down = below
                    .min(layout.bounds().y + layout.bounds().height - viewport.y - viewport.height);
                let depth = down.max(0.) - up.max(0.);
                if depth != 0. {
                    self.scroll.set(depth / EDGE * EDGE_SPEED * seconds);
                    moving = true;
                }
                state.follow(at.y, &rows);
            }
            if moving {
                shell.request_redraw();
            }
        }
        if let Some(drag) = &mut state.drag {
            let done = match event {
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    if let Some(at) = pointer {
                        drag.lifted |= (at.y - drag.pressed).abs() >= LIFT;
                        if drag.lifted {
                            state.follow(at.y, &rows);
                        }
                    }
                    None
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(true),
                Event::Window(window::Event::Unfocused)
                | Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                }) => Some(false),
                _ => {
                    self.tell_rows(
                        tree,
                        event,
                        layout,
                        mouse::Cursor::Unavailable,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                    return;
                }
            };
            if let Some(keep) = done
                && let Some((from, to)) = state.drop_row(keep, &rows)
            {
                shell.publish(Message::ReorderShare(from, to));
            }
            if !matches!(event, Event::Window(_)) {
                shell.capture_event();
            }
            shell.request_redraw();
            return;
        }
        self.tell_rows(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && !shell.is_event_captured()
            && rows.len() > 1
            && let Some(at) = cursor.position()
            && let Some(row) = rows.iter().position(|row| grab_area(*row).contains(at))
        {
            tree.state.downcast_mut::<State>().drag = Some(Drag {
                row,
                to: row,
                pressed: at.y,
                moved: 0.,
                lifted: false,
                frame: None,
            });
            shell.capture_event();
        }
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
        let state = tree.state.downcast_ref::<State>();
        let lifted = state.lifted();
        let cursor = if lifted.is_some() {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        let s = Scheme::of(theme);
        let draw_row = |renderer: &mut Renderer, i: usize, layout: Layout<'_>| {
            let by = Vector::new(0., prev::ui::motion::snap(state.shift(i)));
            renderer.with_translation(by, |renderer| {
                let row = layout.bounds();
                for bar in [-5.5, -0.75, 4.] {
                    let bounds = Rectangle {
                        x: row.x - GRIP_ROOM,
                        y: row.center_y() + bar,
                        width: GRIP,
                        height: 1.5,
                    };
                    let grip = Quad {
                        bounds,
                        border: iced::border::rounded(0.75),
                        ..Quad::default()
                    };
                    renderer.fill_quad(grip, s.hint);
                }
                self.rows[i].as_widget().draw(
                    &tree.children[i],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    &(*viewport - by),
                );
            });
        };
        for (i, layout) in layout.children().enumerate() {
            if lifted.is_none_or(|drag| drag.row != i) {
                draw_row(renderer, i, layout);
            }
        }
        if let Some(drag) = lifted
            && let Some(layout) = layout.children().nth(drag.row)
        {
            renderer.with_layer(*viewport, |renderer| {
                let row = layout.bounds();
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle {
                            x: row.x - GRIP_ROOM - MARGIN,
                            y: row.y + prev::ui::motion::snap(drag.moved),
                            width: row.width + GRIP_ROOM + 2. * MARGIN,
                            ..row
                        },
                        border: iced::border::rounded(10).width(1).color(s.outline_variant),
                        shadow: iced::Shadow {
                            color: iced::Color::BLACK.scale_alpha(if s.dark { 0.5 } else { 0.18 }),
                            offset: Vector::new(0., 4.),
                            blur_radius: 14.,
                        },
                        ..Quad::default()
                    },
                    s.menu,
                );
                draw_row(renderer, drag.row, layout);
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if tree.state.downcast_ref::<State>().lifted().is_some() {
            return mouse::Interaction::Grabbing;
        }
        let trees = self.rows.iter().zip(&tree.children);
        let mut over = mouse::Interaction::None;
        for ((row, tree), layout) in trees.zip(layout.children()) {
            if cursor.is_over(grab_area(layout.bounds())) && self.rows.len() > 1 {
                over = mouse::Interaction::Grab;
            }
            let own = row
                .as_widget()
                .mouse_interaction(tree, layout, cursor, viewport, renderer);
            if own != mouse::Interaction::None {
                return own;
            }
        }
        over
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        if tree.state.downcast_ref::<State>().drag.is_some() {
            return None;
        }
        overlay::from_children(
            &mut self.rows,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_list_has_a_place_for_each_row() {
        let rows = (0..3).map(|_| iced::widget::text("Mail").into()).collect();
        let list: Element<'_, Message> = Element::new(ShareRows {
            rows,
            scroll: Rc::default(),
        });
        let tree = Tree::new(&list);
        assert_eq!(tree.state.downcast_ref::<State>().shifts.len(), 3);
    }
}
