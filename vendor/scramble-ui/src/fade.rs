//! Lets parts of a window come and go softly without holding anything up.
//!
//! The app's side of a change is immediate: an opened menu takes clicks and
//! keys in its final place on its first frame, and a closed one is gone from
//! the widget tree. Only what is drawn eases. A part that is gone is drawn
//! from the [`Picture`] of how it last looked, under which nothing can be
//! pressed. With motion off all of it is skipped.

use std::cell::{Cell, RefCell};
use std::time::Instant;

use iced::advanced::graphics::afterimage::{self, Op, Picture};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector, window};

use super::motion::{self, Glide, snap};

/// Draws `picture` again.
pub fn replay(picture: &Picture, renderer: &mut iced::Renderer) {
    use iced::advanced::Renderer as _;
    use iced::advanced::graphics::geometry::{self, Renderer as _};
    use iced::advanced::image::Renderer as _;
    use iced::advanced::text::Renderer as _;

    for op in picture.ops() {
        match op {
            Op::StartLayer(bounds) => renderer.start_layer(*bounds),
            Op::EndLayer => renderer.end_layer(),
            Op::StartTransformation(by) => renderer.start_transformation(*by),
            Op::EndTransformation => renderer.end_transformation(),
            Op::Quad(quad, background) => renderer.fill_quad(*quad, *background),
            Op::Paragraph(text, at, color, clip) => {
                renderer.fill_paragraph(text, *at, *color, *clip);
            }
            Op::Text(text, at, color, clip) => {
                renderer.fill_text(text.clone(), *at, *color, *clip);
            }
            Op::Image(image, bounds, clip) => {
                renderer.draw_image(image.clone(), *bounds, *clip);
            }
            Op::Geometry(recorded) => {
                let frame = geometry::Frame::new(renderer, Size::new(1.0, 1.0));
                afterimage::replay_geometry(recorded, || {
                    renderer.draw_geometry(frame.into_geometry());
                });
            }
        }
    }
}

/// How a part comes and goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// Where it comes from and goes back to: a share of its own size, and
    /// points on top of that.
    pub slide: (Vector, Vector),
    /// Whether it fades too. Panels that slide out of the window's edge
    /// stay solid.
    pub fade: bool,
    pub appear: f32,
    pub vanish: f32,
}

impl Look {
    /// A dialog over the window: a plain fade, with no growing or bounce.
    pub const DIALOG: Look = Look {
        slide: (Vector::ZERO, Vector::ZERO),
        fade: true,
        appear: Glide::APPEAR,
        vanish: Glide::VANISH,
    };
    /// A menu or popover below what opened it.
    pub const MENU: Look = Look {
        slide: (Vector::ZERO, Vector::new(0.0, -5.0)),
        ..Look::DIALOG
    };
    /// A notice above the bottom of the page.
    pub const NOTICE: Look = Look {
        slide: (Vector::ZERO, Vector::new(0.0, 5.0)),
        ..Look::DIALOG
    };
    pub const FROM_LEFT: Look = Look::panel(-1.0, 0.0);
    pub const FROM_RIGHT: Look = Look::panel(1.0, 0.0);
    pub const FROM_ABOVE: Look = Look::panel(0.0, -1.0);

    const fn panel(x: f32, y: f32) -> Look {
        Look {
            slide: (Vector::new(x, y), Vector::ZERO),
            fade: false,
            appear: Glide::PANEL,
            vanish: Glide::PANEL,
        }
    }

    fn offset(&self, size: Size, shown: f32) -> Vector {
        let away = 1.0 - shown;
        Vector::new(
            snap((self.slide.0.x * size.width + self.slide.1.x) * away),
            snap((self.slide.0.y * size.height + self.slide.1.y) * away),
        )
    }
}

/// How far in a part is, and how it last looked. Kept in the widget tree by
/// whatever shows the part.
pub struct Presence {
    progress: Glide,
    shown: bool,
    picture: RefCell<Picture>,
    bounds: Cell<Rectangle>,
    away: Cell<Vector>,
}

impl Presence {
    /// A part first seen `shown`. It comes in if `appears`, and is simply
    /// there otherwise.
    pub fn new(shown: bool, appears: bool, look: &Look) -> Self {
        let mut progress = Glide::new(f32::from(shown && !appears));
        if shown {
            progress.go_to(1.0, look.appear);
        }
        Self {
            progress,
            shown,
            picture: RefCell::default(),
            bounds: Cell::default(),
            away: Cell::default(),
        }
    }

    /// Tells it whether the part is there now.
    pub fn set(&mut self, shown: bool, look: &Look) {
        if shown == self.shown {
            return;
        }
        self.shown = shown;
        if shown {
            self.progress.go_to(1.0, look.appear);
        } else {
            self.progress.go_to(0.0, look.vanish);
        }
        if !self.progress.moving() && !shown {
            self.picture.take();
        }
    }

    /// Moves on to `now`. Returns whether another frame is needed.
    pub fn advance(&mut self, now: Instant) -> bool {
        let moving = self.progress.advance(now);
        if !moving && !self.shown {
            self.picture.take();
        }
        moving
    }

    /// Follows `event`, asking for the frames the move needs.
    pub fn update<Message>(&mut self, event: &Event, shell: &mut Shell<'_, Message>) {
        if self.progress.moving() {
            if let Event::Window(window::Event::RedrawRequested(now)) = event {
                // Removing Leaving shifts every later sibling in iced's
                // overlay group. Rebuild before hit testing or drawing.
                let leaving = self.leaving();
                if !self.advance(*now) && leaving {
                    shell.invalidate_layout();
                }
            }
            if self.progress.moving() {
                shell.request_redraw();
            }
        }
    }

    /// Whether the part is gone and its picture is still going.
    pub fn leaving(&self) -> bool {
        !self.shown && self.progress.moving() && !self.picture.borrow().is_empty()
    }

    /// Draws the part, which takes `bounds`, with `draw`. A panel slides out
    /// from under the edge of its place. What fades keeps its shadow, which
    /// falls outside.
    pub fn draw(
        &self,
        renderer: &mut iced::Renderer,
        look: &Look,
        bounds: Rectangle,
        draw: impl FnOnce(&mut iced::Renderer),
    ) {
        if motion::reduced() {
            draw(renderer);
            return;
        }
        self.bounds.set(bounds);
        let away = look.offset(bounds.size(), self.progress.value());
        self.away.set(away);
        if self.progress.moving() {
            let mut noted = Picture::default();
            self.placed(renderer, look, away, |renderer| {
                noted = afterimage::record(|| draw(renderer));
            });
            self.picture.replace(noted);
        } else {
            self.picture.replace(afterimage::record(|| draw(renderer)));
        }
    }

    /// Draws what is left of a part that is gone.
    pub fn draw_leaving(&self, renderer: &mut iced::Renderer, look: &Look) {
        if !self.leaving() {
            return;
        }
        // Menus go where they stand; only panels slide back.
        let away = if look.fade {
            self.away.get()
        } else {
            look.offset(self.bounds.get().size(), self.progress.value())
        };
        let picture = self.picture.borrow();
        self.placed(renderer, look, away, |renderer| {
            replay(&picture, renderer);
        });
    }

    fn placed(
        &self,
        renderer: &mut iced::Renderer,
        look: &Look,
        away: Vector,
        draw: impl FnOnce(&mut iced::Renderer),
    ) {
        use iced::advanced::Renderer as _;
        let (clip, alpha) = if look.fade {
            (Rectangle::with_size(Size::INFINITE), self.progress.value())
        } else {
            (self.bounds.get(), 1.0)
        };
        renderer.with_layer(clip, |renderer| {
            renderer.with_translation(away, |renderer| {
                afterimage::with_alpha(alpha, || draw(renderer));
            });
        });
    }
}

/// An overlay showing only what is left of a closed menu. It has no place
/// of its own for the pointer, the keys or the menus around it.
pub struct Leaving<'a> {
    pub presence: &'a Presence,
    pub look: Look,
}

impl<Message> overlay::Overlay<Message, Theme, iced::Renderer> for Leaving<'_> {
    fn layout(&mut self, _: &iced::Renderer, _: Size) -> layout::Node {
        // Nothing to point at, so clicks go to what is really there. It is
        // drawn in a layer of its own.
        layout::Node::new(Size::ZERO)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        _: &Theme,
        _: &renderer::Style,
        _: Layout<'_>,
        _: Cursor,
    ) {
        self.presence.draw_leaving(renderer, &self.look);
    }
}

/// `anchor`'s own overlay, such as its hover name, or else what is left of
/// the menu that just closed there.
pub fn with_leaving<'a, Message: 'a>(
    anchor: Option<overlay::Element<'a, Message, Theme, iced::Renderer>>,
    presence: &'a Presence,
    look: Look,
) -> Option<overlay::Element<'a, Message, Theme, iced::Renderer>> {
    if !presence.leaving() {
        return anchor;
    }
    // What the anchor itself shows matters more than what is going away.
    anchor.or_else(|| Some(overlay::Element::new(Box::new(Leaving { presence, look }))))
}

/// A place in a window for a part that comes and goes: a panel, a row of
/// tools or a dialog. It has the part's size while there is one and none
/// otherwise, at once.
pub struct Slot<'a, Message> {
    content: Option<Element<'a, Message>>,
    look: Look,
    appears: bool,
}

pub fn slot<'a, Message: 'a>(
    content: Option<Element<'a, Message>>,
    look: Look,
) -> Slot<'a, Message> {
    Slot {
        content,
        look,
        appears: true,
    }
}

impl<Message> Slot<'_, Message> {
    /// For a part that belongs to what the window opens with: there from
    /// the first frame, and eased only when it comes or goes after that.
    pub fn settled(mut self) -> Self {
        self.appears = false;
        self
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Slot<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Presence>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Presence::new(
            self.content.is_some(),
            self.appears,
            &self.look,
        ))
    }

    fn children(&self) -> Vec<Tree> {
        self.content.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.state
            .downcast_mut::<Presence>()
            .set(self.content.is_some(), &self.look);
        match &self.content {
            Some(content) => tree.diff_children(std::slice::from_ref(content)),
            None => tree.children.clear(),
        }
    }

    fn size(&self) -> Size<Length> {
        self.content
            .as_ref()
            .map_or(Size::new(Length::Shrink, Length::Shrink), |content| {
                content.as_widget().size()
            })
    }

    fn size_hint(&self) -> Size<Length> {
        self.content
            .as_ref()
            .map_or(Size::new(Length::Shrink, Length::Shrink), |content| {
                content.as_widget().size_hint()
            })
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        match &mut self.content {
            Some(content) => {
                content
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits)
            }
            None => layout::Node::new(Size::ZERO),
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(content) = &mut self.content {
            content
                .as_widget_mut()
                .operate(&mut tree.children[0], layout, renderer, operation);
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
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        tree.state.downcast_mut::<Presence>().update(event, shell);
        if let Some(content) = &mut self.content {
            content.as_widget_mut().update(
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
        let presence = tree.state.downcast_ref::<Presence>();
        let Some(content) = &self.content else {
            // Rows and columns skip a part without a size, so what is left
            // of a panel shows in `overlay`; a dialog's is drawn here, in
            // its place among the layers of its stack.
            if self.look.fade {
                presence.draw_leaving(renderer, &self.look);
            }
            return;
        };
        presence.draw(renderer, &self.look, layout.bounds(), |renderer| {
            content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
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
        self.content
            .as_ref()
            .map_or(mouse::Interaction::None, |content| {
                content.as_widget().mouse_interaction(
                    &tree.children[0],
                    layout,
                    cursor,
                    viewport,
                    renderer,
                )
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let Some(content) = &mut self.content else {
            // A panel goes back under the edge it came from.
            let presence: &Presence = tree.state.downcast_ref();
            let look = (!self.look.fade).then_some(self.look)?;
            return with_leaving(None, presence, look);
        };
        content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Slot<'a, Message>> for Element<'a, Message> {
    fn from(slot: Slot<'a, Message>) -> Self {
        Element::new(slot)
    }
}

#[test]
fn a_leaving_panel_finishes_beside_an_open_popover() {
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::widget::{container, row, text};
    use iced_runtime::{UserInterface, user_interface::State};
    use std::time::Duration;

    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        crate::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let view = |shown: bool| {
        let panel = shown.then(|| {
            container(text("Pages"))
                .style(|_| {
                    // Standalone tiny-skia lacks Cove's recording hooks. Supply
                    // one drawing operation so the panel really leaves a picture.
                    afterimage::note(|| {
                        Op::Quad(renderer::Quad::default(), iced::Color::BLACK.into())
                    });
                    Default::default()
                })
                .into()
        });
        row![
            slot(panel, Look::FROM_LEFT).settled(),
            crate::popover::popover(text("More"), Some(container(text("Paper")).into()), ()),
        ]
    };
    let size = Size::new(480., 320.);
    let mut ui = UserInterface::build(view(true), size, Default::default(), &mut renderer);
    let start = Instant::now();
    let frame = |renderer: &mut iced::Renderer,
                 ui: &mut UserInterface<'_, (), Theme, iced::Renderer>,
                 ms| {
        let cursor = Cursor::Unavailable;
        let (state, _) = ui.update(
            &[Event::Window(window::Event::RedrawRequested(
                start + Duration::from_millis(ms),
            ))],
            cursor,
            renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        ui.draw(renderer, &Theme::Light, &renderer::Style::default(), cursor);
        state
    };
    frame(&mut renderer, &mut ui, 0);
    let cache = ui.into_cache();
    let mut ui = UserInterface::build(view(false), size, cache, &mut renderer);
    let first = frame(&mut renderer, &mut ui, 10);
    assert!(!first.has_layout_changed());
    let last = frame(&mut renderer, &mut ui, 310);
    assert!(last.has_layout_changed(), "the leaving panel disappeared");
    assert!(matches!(
        last,
        State::Updated {
            redraw_request: window::RedrawRequest::Wait,
            ..
        }
    ));
}
