//! Window-owned split below the reading bar. A vacant side has neither
//! a document identifier nor a keyboard or save destination.
use super::*;
use crate::ui::{Outside, follow::follow, resize};
use iced::widget::{column, row, space, stack};
use iced::{Event, Fill, Point, mouse};
use prev_store::settings::SplitOrientation;
use std::cell::Cell;

pub fn tip(active: bool) -> String {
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
    pub fn apply(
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
pub struct Bounds {
    pub first: Cell<Rectangle>,
    pub second: Cell<Rectangle>,
    pub pointed: Pointed,
}

/// Which of two pages the reader means to zoom: the one the pointer is over,
/// as for a pinch, or once it is up at the bar the one it last pressed or
/// scrolled. No click has to focus a page first. Typing, tools, page commands
/// and saving stay with the page in use.
#[derive(Default)]
pub struct Pointed {
    pages: Cell<[Rectangle; 2]>,
    over: Cell<Option<controls::Pane>>,
    last: Cell<Option<controls::Pane>>,
    held: Cell<bool>,
    held_key: Cell<bool>,
}

impl Pointed {
    pub fn page(&self) -> Option<controls::Pane> {
        self.over.get().or(self.last.get())
    }

    /// The pages changed places, or another one is in use now.
    pub fn forget(&self) {
        self.over.set(None);
        self.last.set(None);
        self.held.set(false);
    }

    /// A left press that `starts` selecting text on the page not in use goes
    /// on to that page. Changing the page in use there and then would take
    /// the drag's own page from under it, so that waits for the end, and a
    /// press on harder, to look a word up, goes to the page as well.
    pub fn text_drag_takes(&self, event: &Event, starts: impl FnOnce() -> bool) -> bool {
        if left_press(event) {
            self.held.set(starts());
        }
        self.held.get()
    }

    /// Whether such a drag was just let go, or the window left: that page
    /// comes into use now.
    pub fn text_drag_ends(&self, event: &Event) -> bool {
        matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Window(iced::window::Event::Unfocused)
        ) && self.held.take()
    }

    /// A press brought another page into use. A key still held from before it
    /// must not type over a grade there.
    pub fn ignore_held_key(&self) {
        self.held_key.set(true);
    }

    /// Whether `event` only repeats such a key.
    fn ignores(&self, event: &Event) -> bool {
        let Event::Keyboard(iced::keyboard::Event::KeyPressed { repeat, .. }) = event else {
            return false;
        };
        self.held_key.set(self.held_key.get() && *repeat);
        self.held_key.get()
    }

    /// `at` is `None` where something else lies over the pages.
    pub(crate) fn note(&self, event: &Event, at: Option<Point>) {
        if left_press(event) {
            self.held.set(false);
        }
        let page = at.and_then(|at| {
            let [first, second] = self.pages.get();
            (first.contains(at).then_some(controls::Pane::First))
                .or(second.contains(at).then_some(controls::Pane::Second))
        });
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => self.over.set(page),
            Event::Mouse(mouse::Event::CursorLeft) => self.over.set(None),
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
            | Event::Touch(iced::touch::Event::FingerPressed { .. })
                if page.is_some() =>
            {
                self.last.set(page);
            }
            _ => {}
        }
    }
}

pub fn left_press(event: &Event) -> bool {
    let left = mouse::Event::ButtonPressed(mouse::Button::Left);
    matches!(event, Event::Mouse(press) if *press == left)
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
            [
                crate::ui::probe::probe(first, &self.first),
                crate::ui::probe::probe(second, &self.second),
            ],
            orientation,
            ratio,
            0,
            link,
            &self.pointed,
            resize,
        )
    }
}

/// Active document cue for two different files. This overlays only the
/// seam below the toolbar and never takes height away from the page.
pub fn primary<'a, M: Clone + 'a>(body: Element<'a, M>, panels: u8) -> Element<'a, M> {
    let cue = container(space())
        .height(1.5)
        .width(Fill)
        .style(|t| container::Style::default().background(accent(t)));
    stack![body, follow(cue, panels).whole()]
        .width(Fill)
        .height(Fill)
        .into()
}

/// Photo and mixed document pairs have continuous surfaces. PDF pairs
/// and Markdown references already follow their own page-aware scroll events.
#[derive(Clone, Copy)]
pub struct ScrollLink {
    pub scroll: controls::LinkedScroll,
    pub mode: prev_store::settings::LinkedScrollMode,
}

/// The toolbar hand or Command can pan without taking editing focus.
pub fn pan_press(button: iced::mouse::Button, keys: iced::keyboard::Modifiers, hand: bool) -> bool {
    button == iced::mouse::Button::Left
        && !keys.control()
        && (hand || crate::page_area::pan_command(keys))
}

pub struct Companion<'a> {
    pub link: Option<ScrollLink>,
    pub body: Element<'a, Outside>,
    pub first: bool,
    pub ratio: f32,
    pub orientation: SplitOrientation,
    pub bounds: &'a Cell<Rectangle>,
    pub pointed: &'a Pointed,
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
        panels: u8,
        send: fn(Outside) -> M,
    ) -> Element<'a, M> {
        let other = crate::ui::probe::probe(self.body.map(send), self.bounds);
        let other = follow(other, panels).into();
        let primary = self::primary(primary, panels);
        let (a, b) = if self.first {
            (other, primary)
        } else {
            (primary, other)
        };
        panes(
            [a, b],
            self.orientation,
            self.ratio,
            panels,
            self.link,
            self.pointed,
            move |drag| send((self.resize)(drag)),
        )
    }
}

/// Two panes and their divider. The divider moves over with the pages when
/// `panels`, which says what stands around them, changes; it is 0 where the
/// whole split does.
pub fn panes<'a, M: Clone + 'a>(
    [a, b]: [Element<'a, M>; 2],
    orientation: SplitOrientation,
    ratio: f32,
    panels: u8,
    link: Option<ScrollLink>,
    pointed: &'a Pointed,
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
        pointed,
        child,
        orientation,
        panels,
        resize: Box::new(on_resize),
    })
}

mod divider;
pub(crate) use divider::divider_zone;
