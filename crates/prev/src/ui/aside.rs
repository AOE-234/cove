//! Lets the drop cards and their hint line step aside while a split spot
//! fills its half of the window (wish 273), and come back when it lets go.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Transformation, window};
use std::cell::Cell;

use super::motion::{self, Glide};

/// How long stepping aside takes, and coming back.
pub const SECONDS: f32 = 0.16;

thread_local! {
    static SHARE: Cell<f32> = const { Cell::new(1.0) };
}

/// How much of what is being drawn still shows. Its colours multiply their
/// opacity by it.
pub fn share() -> f32 {
    SHARE.get()
}

pub struct Aside<'a, M> {
    content: Element<'a, M>,
    away: Option<bool>,
    shrink: f32,
}

/// `content` out of the way while `away`, shrinking to `shrink` as it goes.
/// Without a say (`None`) it stays as it was.
pub fn aside<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    away: Option<bool>,
    shrink: f32,
) -> Element<'a, M> {
    Element::new(Aside {
        content: content.into(),
        away,
        shrink,
    })
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Aside<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Glide>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Glide::new(1.0))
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
        // Its place is still looked up, but it says nothing while away.
        let away = self
            .away
            .unwrap_or_else(|| tree.state.downcast_ref::<Glide>().target() == 0.0);
        if !away {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout,
                renderer,
                operation,
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let shown = tree.state.downcast_mut::<Glide>();
            if let Some(away) = self.away {
                shown.go_to(if away { 0.0 } else { 1.0 }, SECONDS);
            }
            if shown.advance(*now) {
                shell.request_redraw();
            }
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
        let shown = tree.state.downcast_ref::<Glide>().value();
        if shown <= 0.0 {
            return;
        }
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
        if shown >= 1.0 {
            draw(renderer);
            return;
        }
        let before = SHARE.replace(SHARE.get() * shown);
        let scale = self.shrink + (1.0 - self.shrink) * shown;
        let centre = layout.bounds().center();
        let at = |middle: f32| motion::snap(middle - middle * scale);
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_transformation(
                Transformation::translate(at(centre.x), at(centre.y))
                    * Transformation::scale(scale),
                draw,
            );
        });
        SHARE.set(before);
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
}
