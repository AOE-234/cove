//! Window-owned split below the reading bar. A vacant side has neither
//! a document identifier nor a keyboard or save destination.
use super::*;
use crate::ui::{Outside, resize};
use iced::Fill;
use iced::widget::{column, row, space, stack};
use prev_store::settings::SplitOrientation;
use std::cell::Cell;

/// Two views of a single file keep one writer. Their side is independent
/// of which view owns editing, shortcuts and the next save.
#[derive(Clone, Copy)]
pub enum Reference {
    Fill {
        empty_first: bool,
        first_share: f32,
        orientation: SplitOrientation,
    },
    Swap,
}

impl Reference {
    pub(crate) fn apply(
        self,
        active: bool,
        reading: &mut controls::Reading,
        first_share: &mut f32,
        orientation: SplitOrientation,
    ) -> Option<SplitOrientation> {
        use controls::Pane;
        match self {
            Self::Fill {
                empty_first,
                first_share: share,
                orientation,
            } if !active => {
                reading.pane = if empty_first {
                    Pane::Second
                } else {
                    Pane::First
                };
                *first_share = share;
                Some(orientation)
            }
            Self::Swap if active => {
                reading.pane = reading.pane.other();
                reading.linked.rates.swap(0, 1);
                *first_share = 1. - *first_share;
                Some(orientation)
            }
            _ => None,
        }
    }
}

/// Measured on the actual split, so the Laser can yield to the close
/// button and divider even after a resize or a change of orientation.
#[derive(Default)]
pub(crate) struct Bounds {
    pub first: Cell<Rectangle>,
    pub second: Cell<Rectangle>,
    pub close: Cell<Rectangle>,
}

impl Bounds {
    pub fn view<'a, M: Clone + 'a>(
        &'a self,
        primary: Element<'a, M>,
        reference: Element<'a, M>,
        side: controls::Pane,
        orientation: SplitOrientation,
        ratio: f32,
        resize: fn(resize::Drag) -> M,
        close: M,
    ) -> Element<'a, M> {
        let secondary = secondary(reference, close, None, Some(&self.close));
        let (first, second) = side.order(primary, secondary);
        panes(
            crate::ui::probe::probe(first, &self.first).into(),
            crate::ui::probe::probe(second, &self.second).into(),
            orientation,
            ratio,
            resize,
        )
    }
}

/// Active document cue for two different files. This overlays only the
/// seam below the toolbar and never takes height away from the page.
pub fn primary<'a, M: Clone + 'a>(body: Element<'a, M>) -> Element<'a, M> {
    let cue = container(space())
        .height(1.5)
        .width(Fill)
        .style(|t| container::Style::default().background(accent(t)));
    stack![body, cue].width(Fill).height(Fill).into()
}

/// The only persistent control above a second page. Keep the rightmost
/// lane free for the scroll bar and keep document names in hover help.
pub fn secondary<'a, M: Clone + 'a>(
    body: Element<'a, M>,
    close: M,
    detail: Option<String>,
    bounds: Option<&'a Cell<Rectangle>>,
) -> Element<'a, M> {
    let control = button(
        text("×")
            .size(18)
            .align_x(Center)
            .align_y(Center)
            .width(Fill)
            .height(Fill),
    )
    .width(25)
    .height(25)
    .padding(0)
    .on_press(close)
    .style(|t, s| {
        let hovered = matches!(s, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: if hovered {
                Some(selection_fill(t).into())
            } else {
                paper(t).background
            },
            border: iced::border::rounded(13).width(1.).color(hairline(t)),
            text_color: if hovered { active_ink(t) } else { ink(t) },
            ..Default::default()
        }
    });
    let close = match detail {
        Some(detail) => hover_with_hint(control, "Close Split View", detail),
        None => hover(control, "Close Split View"),
    };
    let close = if let Some(area) = bounds {
        crate::ui::probe::probe(close, area).into()
    } else {
        close
    };
    stack![
        body,
        container(close)
            .padding(iced::Padding::default().top(9).right(15))
            .width(Fill)
            .align_x(iced::Right),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

pub struct Companion<'a> {
    pub body: Element<'a, Outside>,
    pub first: bool,
    pub ratio: f32,
    pub orientation: SplitOrientation,
    pub bounds: &'a Cell<Rectangle>,
    pub resize: Box<dyn Fn(resize::Drag) -> Outside + 'a>,
}

impl<'a> Companion<'a> {
    pub fn primary_width(&self, width: f32) -> f32 {
        if self.orientation == SplitOrientation::Vertical {
            (width - resize::HANDLE_WIDTH)
                * if self.first {
                    1. - self.ratio
                } else {
                    self.ratio
                }
        } else {
            width
        }
    }

    pub fn view<M: Clone + 'a>(
        self,
        primary: Element<'a, M>,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let other = crate::ui::probe::probe(self.body.map(send), self.bounds);
        let primary = self::primary(primary);
        let (a, b) = if self.first {
            (other, primary)
        } else {
            (primary, other)
        };
        panes(a, b, self.orientation, self.ratio, move |drag| {
            send((self.resize)(drag))
        })
    }
}

pub fn panes<'a, M: Clone + 'a>(
    a: Element<'a, M>,
    b: Element<'a, M>,
    orientation: SplitOrientation,
    ratio: f32,
    on_resize: impl Fn(resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let part = (ratio.clamp(0.25, 0.75) * 1000.).round() as u16;
    let rule = container(space()).style(|t| container::Style::default().background(hairline(t)));
    let handle = resize::handle(on_resize);
    let w = resize::HANDLE_WIDTH;
    let a = container(a).clip(true);
    let b = container(b).clip(true);
    match orientation {
        SplitOrientation::Vertical => row![
            a.width(Length::FillPortion(part)).height(Fill),
            stack![container(rule.width(1).height(Fill)).center_x(w), handle]
                .width(w)
                .height(Fill),
            b.width(Length::FillPortion(1000 - part)).height(Fill),
        ]
        .width(Fill)
        .height(Fill)
        .into(),
        SplitOrientation::Horizontal => column![
            a.height(Length::FillPortion(part)).width(Fill),
            stack![
                container(rule.height(1).width(Fill)).center_y(w),
                handle.height()
            ]
            .height(w)
            .width(Fill),
            b.height(Length::FillPortion(1000 - part)).width(Fill),
        ]
        .width(Fill)
        .height(Fill)
        .into(),
    }
}
