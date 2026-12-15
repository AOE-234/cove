//! A page area that moves over with the panels around it, for the formats
//! whose page is one thing to look at: a Markdown column or a photo. (A PDF's
//! pages are placed one by one; see `pdf/canvas/glide.rs`.)
//!
//! The area is laid out in its final place at once and takes clicks there.
//! Only its drawing starts from where it was and eases over. A press or a
//! scroll on it ends the move.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::container;
use iced::{
    Element, Event, Length, Point, Rectangle, Size, Theme, Transformation, Vector, touch, window,
};
use std::cell::Cell;

use super::motion::{self, Glide};

pub struct Follow<'a, Message> {
    content: Element<'a, Message>,
    panels: u8,
    subject: Option<Rectangle>,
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
        subject: None,
        backdrop: None,
    }
}

impl<'a, Message> Follow<'a, Message> {
    /// What lies behind the page, for the room it has not filled yet.
    pub fn backdrop(mut self, style: impl Fn(&Theme) -> container::Style + 'a) -> Self {
        self.backdrop = Some(Box::new(style));
        self
    }

    /// What in the area the eye is on, within it: a photo, which changes
    /// size with its room. Otherwise the middle of the area is followed.
    pub fn subject(mut self, subject: Option<Rectangle>) -> Self {
        self.subject = subject;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    pane: Rectangle,
    subject: Rectangle,
}

struct State {
    panels: u8,
    progress: Glide,
    from: Option<Place>,
    /// The area it is easing to.
    to: Rectangle,
    /// Where it was drawn last, if it were at rest.
    last: Cell<Option<Place>>,
}

fn mix(from: Rectangle, to: Rectangle, t: f32) -> Rectangle {
    let mix = |from: f32, to: f32| from + (to - from) * t;
    Rectangle {
        x: mix(from.x, to.x),
        y: mix(from.y, to.y),
        width: mix(from.width, to.width),
        height: mix(from.height, to.height),
    }
}

impl State {
    fn shown(&self, to: Place) -> Place {
        match self.from {
            Some(from) => Place {
                pane: mix(from.pane, to.pane, self.progress.value()),
                subject: mix(from.subject, to.subject, self.progress.value()),
            },
            None => to,
        }
    }
}

impl<Message> Follow<'_, Message> {
    fn place(&self, pane: Rectangle) -> Place {
        Place {
            pane,
            subject: self.subject.map_or_else(
                || Rectangle::new(pane.center(), Size::new(1.0, 1.0)),
                |subject| subject + Vector::new(pane.x, pane.y),
            ),
        }
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Follow<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            panels: self.panels,
            progress: Glide::new(1.0),
            from: None,
            to: Rectangle::default(),
            last: Cell::new(None),
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
            Event::Window(window::Event::RedrawRequested(now)) => {
                let to = self.place(layout.bounds());
                if state.panels != self.panels {
                    state.panels = self.panels;
                    state.from = state
                        .last
                        .get()
                        .filter(|_| !motion::reduced())
                        .map(|last| state.shown(last));
                    state.to = to.pane;
                    state.progress = Glide::new(0.0);
                    state.progress.go_to(1.0, Glide::PANEL);
                } else if state.to != to.pane {
                    // The window or a divider is being dragged.
                    state.from = None;
                }
                if state.from.is_some() {
                    if state.progress.advance(*now) {
                        shell.request_redraw();
                    } else {
                        state.from = None;
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
            | Event::Touch(touch::Event::FingerPressed { .. })
                if state.from.take().is_some() =>
            {
                shell.request_redraw();
            }
            _ => {}
        }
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
        state.last.set(Some(to));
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
        if state.from.is_none() {
            draw(renderer);
            return;
        }
        let shown = state.shown(to);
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

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Follow<'a, Message>> for Element<'a, Message> {
    fn from(follow: Follow<'a, Message>) -> Self {
        Element::new(follow)
    }
}
