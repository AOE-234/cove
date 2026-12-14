//! Window-owned split below the reading bar. A vacant side has neither
//! a document identifier nor a keyboard or save destination.
use super::*;
use crate::ui::{Outside, resize};
use iced::Fill;
use iced::widget::{column, row, space, stack};
use prev_store::settings::SplitOrientation;
use std::cell::Cell;

pub(crate) fn tip(active: bool) -> String {
    if active {
        return "Split View Options".into();
    }
    let name = "Split View";
    match crate::shortcuts::label(crate::shortcuts::Action::ToggleSplitView) {
        Some(key) => format!("{name} ({key})"),
        None => name.into(),
    }
}

/// Two views of a single file keep one writer. Their side is independent
/// of which view owns editing, shortcuts and the next save.
#[derive(Clone, Copy)]
pub enum Reference {
    Fill {
        empty_first: bool,
        scroll: controls::LinkedScroll,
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
                scroll,
                first_share: share,
                orientation,
            } if !active => {
                reading.linked = scroll;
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

/// Measured on the actual split so Laser yields to the divider.
#[derive(Default)]
pub(crate) struct Bounds {
    pub first: Cell<Rectangle>,
    pub second: Cell<Rectangle>,
}

impl Bounds {
    pub fn view<'a, M: Clone + 'a>(
        &'a self,
        [primary, reference]: [Element<'a, M>; 2],
        side: controls::Pane,
        orientation: SplitOrientation,
        ratio: f32,
        resize: fn(resize::Drag) -> M,
        link: Option<ScrollLink>,
    ) -> Element<'a, M> {
        let (first, second) = side.order(primary, reference);
        panes(
            crate::ui::probe::probe(first, &self.first),
            crate::ui::probe::probe(second, &self.second),
            orientation,
            ratio,
            link,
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

/// Photo and mixed document pairs have continuous surfaces. PDF pairs
/// and Markdown references already follow their own page-aware scroll events.
#[derive(Clone, Copy)]
pub struct ScrollLink {
    pub scroll: controls::LinkedScroll,
    pub mode: prev_store::settings::LinkedScrollMode,
}

pub struct Companion<'a> {
    pub link: Option<ScrollLink>,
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
        panes(a, b, self.orientation, self.ratio, self.link, move |drag| {
            send((self.resize)(drag))
        })
    }
}

pub fn panes<'a, M: Clone + 'a>(
    a: Element<'a, M>,
    b: Element<'a, M>,
    orientation: SplitOrientation,
    ratio: f32,
    link: Option<ScrollLink>,
    on_resize: impl Fn(resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let part = (ratio.clamp(0.25, 0.75) * 1000.).round() as u16;
    let w = resize::HANDLE_WIDTH;
    let a = container(a).clip(true);
    let b = container(b).clip(true);
    let child = match orientation {
        SplitOrientation::Vertical => row![
            a.width(Length::FillPortion(part)).height(Fill),
            space().width(w).height(Fill),
            b.width(Length::FillPortion(1000 - part)).height(Fill),
        ]
        .width(Fill)
        .height(Fill)
        .into(),
        SplitOrientation::Horizontal => column![
            a.height(Length::FillPortion(part)).width(Fill),
            space().height(w).width(Fill),
            b.height(Length::FillPortion(1000 - part)).width(Fill),
        ]
        .width(Fill)
        .height(Fill)
        .into(),
    };
    Element::new(divider::Divider {
        link,
        child,
        orientation,
        resize: Box::new(on_resize),
    })
}

mod divider;
pub(crate) use divider::divider_zone;
