//! Selection over generated flowcharts. The base image remains the same
//! for viewing, printing and export. Only the interactive view gets this
//! transparent layer, using the stops from the exact displayed layout.
use super::{Message, chrome::Selection};
use iced::widget::canvas;
use iced::{Color, Element, Event, Fill, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use prev_image::svg::{DiagramLine, DiagramText};

pub(super) fn selectable<'a>(
    picture: Element<'a, Message>,
    labels: &'a DiagramText,
    block: usize,
    selected: Option<&'a Selection>,
    image: iced::advanced::image::Id,
) -> Element<'a, Message> {
    let layer = LabelSelection {
        labels,
        block,
        selected: selected.filter(|s| s.block == block),
    };
    // A reload can supply different text at this exact position.
    crate::ui::bound::Bound::new(
        (block, image),
        iced::widget::stack![picture, canvas::Canvas::new(layer).width(Fill).height(Fill)],
    )
    .into()
}

struct LabelSelection<'a> {
    labels: &'a DiagramText,
    block: usize,
    selected: Option<&'a Selection>,
}

struct Drag {
    line: usize,
    start: usize,
    end: usize,
}

fn nearest(line: &DiagramLine, x: f32) -> usize {
    let i = line.stops.partition_point(|&(at, _)| at < x);
    let left = i.saturating_sub(1);
    let right = i.min(line.stops.len() - 1);
    if x - line.stops[left].0 < line.stops[right].0 - x {
        line.stops[left].1
    } else {
        line.stops[right].1
    }
}

impl LabelSelection<'_> {
    fn hit(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<(usize, usize)> {
        let p = cursor.position_in(bounds)?;
        let (x, y) = (p.x / bounds.width, p.y / bounds.height);
        self.labels.lines.iter().enumerate().find_map(|(i, line)| {
            (y >= line.top
                && y <= line.bottom
                && x >= line.stops.first()?.0
                && x <= line.stops.last()?.0)
                .then(|| (i, nearest(line, x)))
        })
    }
}

impl canvas::Program<Message> for LabelSelection<'_> {
    type State = Option<Drag>;

    fn update(
        &self,
        anchor: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use mouse::Event as Mouse;
        match event {
            Event::Mouse(Mouse::ButtonPressed(mouse::Button::Left)) => {
                *anchor = self.hit(bounds, cursor).map(|(line, start)| Drag {
                    line,
                    start,
                    end: start,
                });
                anchor.as_ref()?;
                Some(canvas::Action::publish(Message::TextSelected(None)).and_capture())
            }
            Event::Mouse(Mouse::ButtonPressed(mouse::Button::Right)) => {
                let (_, offset) = self.hit(bounds, cursor)?;
                Some(canvas::Action::publish(Message::RightClickWord {
                    block: self.block,
                    offset,
                    plain: self.labels.text.clone(),
                }))
            }
            Event::Mouse(Mouse::CursorMoved { .. }) => {
                // Stay in the line where the drag began, even when the
                // pointer drifts onto an arrow or into an adjacent node.
                let drag = anchor.as_mut()?;
                let line = self.labels.lines.get(drag.line)?;
                // Only the cursor carries horizontal scrolling inside a
                // wide diagram. The event position is in the outer window.
                let to = nearest(line, (cursor.position()?.x - bounds.x) / bounds.width);
                if to == drag.end {
                    return Some(canvas::Action::capture());
                }
                drag.end = to;
                let range = drag.start.min(to)..drag.start.max(to);
                let selected = self
                    .labels
                    .text
                    .get(range.clone())
                    .filter(|s| !s.is_empty())
                    .map(|text| Selection {
                        block: self.block,
                        text: text.to_owned(),
                        range,
                    });
                Some(canvas::Action::publish(Message::TextSelected(selected)).and_capture())
            }
            Event::Mouse(Mouse::ButtonReleased(mouse::Button::Left)) => {
                anchor.take().map(|_| canvas::Action::capture())
            }
            Event::Mouse(Mouse::CursorLeft) | Event::Window(window::Event::Unfocused) => {
                *anchor = None;
                None
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        anchor: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if anchor.is_some() || self.hit(bounds, cursor).is_some() {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Some(selected) = self.selected else {
            return vec![];
        };
        for line in &self.labels.lines {
            let x = |byte| {
                line.stops
                    .binary_search_by_key(&byte, |s| s.1)
                    .ok()
                    .map(|i| line.stops[i].0)
            };
            if let (Some(start), Some(end)) = (x(selected.range.start), x(selected.range.end)) {
                let mut frame = canvas::Frame::new(renderer, bounds.size());
                frame.fill_rectangle(
                    Point::new(start * bounds.width, line.top * bounds.height),
                    Size::new(
                        (end - start) * bounds.width,
                        (line.bottom - line.top) * bounds.height,
                    ),
                    // Match PDF selection over already-painted letters.
                    Color {
                        a: 0.35,
                        ..theme.extended_palette().primary.base.color
                    },
                );
                return vec![frame.into_geometry()];
            }
        }
        vec![]
    }
}
