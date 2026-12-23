use super::{FavoriteEvent, Message};
use iced::advanced::widget::operation::{self, Focusable, Operation, Outcome, Scrollable};
use iced::advanced::widget::{Id, operate};
use iced::{Element, Rectangle, Task, Vector};

pub(super) fn button<'a>(
    face: impl Into<Element<'a, Message>>,
    event: FavoriteEvent,
) -> Element<'a, Message> {
    crate::ui::key_button::button(face, Message::Favorite(event))
}

// Count the controls that are actually on this sheet. The current tool
// determines which inputs exist, and an invalid draft has no Save target.
pub(super) fn tab(backward: bool) -> Task<Message> {
    let next = if backward {
        FocusAt::previous
    } else {
        FocusAt::next
    };
    operate(operation::scope(
        Id::from("favorite-editor"),
        operation::then(operation::focusable::count(), next),
    ))
}

#[derive(Default)]
struct FocusAt {
    target: usize,
    index: usize,
    viewport: Option<(Rectangle, f32)>,
    reveal: Option<f32>,
}

impl FocusAt {
    fn next(count: operation::focusable::Count) -> Self {
        Self {
            target: count.focused.map_or(0, |i| (i + 1) % count.total),
            ..Self::default()
        }
    }

    fn previous(count: operation::focusable::Count) -> Self {
        let target = count
            .focused
            .unwrap_or(0)
            .checked_sub(1)
            .unwrap_or_else(|| count.total.saturating_sub(1));
        Self {
            target,
            ..Self::default()
        }
    }
}

impl Operation<Message> for FocusAt {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        offset: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.viewport = Some((bounds, offset.y));
    }

    fn container(&mut self, id: Option<&Id>, _: Rectangle) {
        if id == Some(&Id::from("favorite-footer")) {
            self.viewport = None;
        }
    }

    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if self.index == self.target {
            state.focus();
            if let Some((view, offset)) = self.viewport {
                let top = bounds.y - view.y - 4.;
                let bottom = bounds.y + bounds.height - view.y - view.height + 4.;
                if top < offset || bottom > offset {
                    self.reveal = Some(if top < offset { top } else { bottom });
                }
            }
        } else {
            state.unfocus();
        }
        self.index += 1;
    }

    fn finish(&self) -> Outcome<Message> {
        let Some(y) = self.reveal else {
            return Outcome::None;
        };
        Outcome::Chain(Box::new(operation::scrollable::scroll_to(
            Id::from("favorite-fields"),
            operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        )))
    }
}
