//! A page area that moves over with the panels around it, for the formats
//! whose page is one thing to look at: a Markdown column or a photo. (A PDF's
//! pages are placed one by one; see `pdf/canvas/glide.rs`.)
//!
//! The area is laid out in its final place at once and takes clicks there.
//! Only its drawing starts from where it was and eases over. A press or a
//! scroll on it ends the move.

use iced::advanced::layout::Layout;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::container;
use iced::{Element, Event, Point, Rectangle, Size, Theme, Transformation, Vector, window};
use std::cell::Cell;
use std::time::Instant;

use super::motion::{self, Glide};

pub struct Follow<'a, Message> {
    content: Element<'a, Message>,
    panels: u8,
    of: u64,
    subject: Option<Rectangle>,
    whole: bool,
    from_top: bool,
    backdrop: Option<container::StyleFn<'a, Theme>>,
}

/// `content`, easing over whenever `panels`, which says what stands around
/// it, changes.
pub fn follow<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    panels: u8,
) -> Follow<'a, Message> {
    Follow {
        content: content.into(),
        panels,
        of: 0,
        subject: None,
        whole: false,
        from_top: false,
        backdrop: None,
    }
}

impl<'a, Message> Follow<'a, Message> {
    /// What lies behind the page, for the room it has not filled yet.
    pub fn backdrop(mut self, style: impl Fn(&Theme) -> container::Style + 'a) -> Self {
        self.backdrop = Some(Box::new(style));
        self
    }

    /// The area as it is, stretched to the room it has.
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    /// For a page of text, which keeps its place below the top of its area
    /// when a row of tools comes or goes above it.
    pub fn from_top(mut self) -> Self {
        self.from_top = true;
        self
    }

    /// What in the area the eye is on, within it: a photo, which changes
    /// size with its room. Otherwise the middle of the area is followed.
    /// Another photo, by its number `of`, is there at once.
    pub fn subject(mut self, of: u64, subject: Option<Rectangle>) -> Self {
        self.of = of;
        self.subject = subject;
        self
    }
}

/// A part of the window, and what in it the eye is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub pane: Rectangle,
    pub subject: Rectangle,
}

impl From<Rectangle> for Place {
    fn from(pane: Rectangle) -> Self {
        Self {
            pane,
            subject: pane,
        }
    }
}

/// Where something shows while it moves over with the panels around it, on
/// the clock they move by.
#[derive(Default)]
pub struct Moving {
    /// What stands around it. Another number starts a move.
    around: Option<u16>,
    progress: Glide,
    from: Option<Place>,
    to: Rectangle,
    /// Where it was drawn last, if it were at rest.
    last: Cell<Option<Place>>,
}

impl Moving {
    /// Goes on with `event`, bound for `to`, asking for the frames it needs.
    pub fn update<Message>(
        &mut self,
        around: u16,
        to: Place,
        event: &Event,
        shell: &mut Shell<'_, Message>,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && self.advance(around, to, *now)
        {
            shell.request_redraw();
        }
    }

    fn advance(&mut self, around: u16, to: Place, now: Instant) -> bool {
        if self.around != Some(around) {
            self.around = Some(around);
            self.from = self
                .last
                .get()
                .filter(|_| !motion::reduced())
                .map(|last| self.shown(last))
                .filter(|from| *from != to);
            self.to = to.pane;
            self.progress = Glide::new(0.0);
            self.progress.go_to(1.0, Glide::PANEL);
        } else if self.to != to.pane {
            // The window or a divider is being dragged.
            self.from = None;
        }
        if self.from.is_some() && !self.progress.advance(now) {
            self.from = None;
        }
        self.from.is_some()
    }

    /// Ends a move where it is going. Returns whether there was one.
    pub fn land(&mut self) -> bool {
        self.from.take().is_some()
    }

    /// Has the next frame start a move from `at`, where a hand let it go.
    pub fn let_go(&mut self, at: Rectangle) {
        self.around = None;
        self.from = None;
        self.last.set(Some(at.into()));
    }

    /// Where it is drawn now, on its way to `to`.
    pub fn drawn(&self, to: Place) -> Place {
        self.last.set(Some(to));
        self.shown(to)
    }

    fn shown(&self, to: Place) -> Place {
        match self.from {
            Some(from) => Place {
                pane: crate::ui::mix_bounds(from.pane, to.pane, self.progress.value()),
                subject: crate::ui::mix_bounds(from.subject, to.subject, self.progress.value()),
            },
            None => to,
        }
    }
}

struct State {
    of: u64,
    moving: Moving,
}

impl<Message> Follow<'_, Message> {
    fn place(&self, pane: Rectangle) -> Place {
        if self.whole {
            return pane.into();
        }
        Place {
            pane,
            subject: self.subject.map_or_else(
                || {
                    let y = if self.from_top {
                        pane.y
                    } else {
                        pane.center_y()
                    };
                    Rectangle::new(Point::new(pane.center_x(), y), Size::new(1.0, 1.0))
                },
                |subject| subject + Vector::new(pane.x, pane.y),
            ),
        }
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Follow<'a, Message> {
    crate::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, mouse_interaction, overlay
    );

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            of: self.of,
            moving: Moving::default(),
        })
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Window(window::Event::RedrawRequested(_)) if state.of != self.of => {
                state.of = self.of;
                state.moving = Moving::default();
            }
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
                if state.moving.land() =>
            {
                shell.request_redraw();
            }
            _ => {}
        }
        let to = self.place(layout.bounds());
        state.moving.update(self.panels.into(), to, event, shell);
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
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let to = self.place(layout.bounds());
        let shown = state.moving.drawn(to);
        let draw = |renderer: &mut iced::Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        };
        if shown == to {
            draw(renderer);
            return;
        }
        let scale = shown.subject.width / to.subject.width.max(0.01);
        // By whole pixels, so text and shapes move together.
        let at = Point::new(
            motion::snap(shown.subject.x - to.subject.x * scale),
            motion::snap(shown.subject.y - to.subject.y * scale),
        );
        renderer.with_layer(shown.pane, |renderer| {
            if let Some(background) = self
                .backdrop
                .as_ref()
                .and_then(|style| style(theme).background)
            {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: shown.pane,
                        ..Default::default()
                    },
                    background,
                );
            }
            renderer.with_transformation(
                Transformation::translate(at.x, at.y) * Transformation::scale(scale),
                draw,
            );
        });
    }
}

impl<'a, Message: 'a> From<Follow<'a, Message>> for Element<'a, Message> {
    fn from(follow: Follow<'a, Message>) -> Self {
        Element::new(follow)
    }
}
