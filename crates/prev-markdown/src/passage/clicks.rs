//! Which passage of the page a click is on, and where the open one stands.
use super::*;

use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Layout, Shell};
use iced::mouse::{self, Button};
use iced::widget::text::Words;
use iced::{Event, Point, Rectangle, Vector};

/// Finds the open passage on the page.
pub(super) struct Locate {
    pub(super) scroll: Id,
    pub(super) frame: Id,
    pub(super) shown: Shown,
}

impl Operation<Shown> for Locate {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Shown>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        if id == Some(&self.scroll) {
            self.shown = Shown {
                origin: content.y,
                top: None,
                y: translation.y,
                viewport: bounds.height,
                extent: (content.height - bounds.height).max(0.),
            };
        }
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.frame) {
            self.shown.top = Some(bounds.y - self.shown.origin);
        }
    }

    fn finish(&self) -> Outcome<Shown> {
        Outcome::Some(self.shown.clone())
    }
}

pub(super) struct Clicks<'a> {
    pub(super) content: Element<'a, Message>,
    pub(super) blocks: &'a [Id],
    pub(super) open: Option<&'a Id>,
    pub(super) on: bool,
}

/// Finds what is under a point of the page.
struct Find<'a> {
    point: Point,
    blocks: &'a [Id],
    open: Option<&'a Id>,
    in_passage: bool,
    inside: bool,
    nearest: f32,
    under: Option<Under>,
    /// How far the box about to be entered is scrolled, a wide table's say.
    scrolled: Vector,
}

impl Operation for Find<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let point = self.point;
        self.point = point + std::mem::take(&mut self.scrolled);
        operate(self);
        self.point = point;
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        _: Rectangle,
        _: Rectangle,
        translation: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.scrolled = translation;
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        let Some(id) = id else { return };
        if *id == CELL {
            if let (true, Some(under)) = (self.inside, &mut self.under) {
                under.shown.cells.push(bounds);
                under.shown.point = self.point;
            }
        } else if self.open == Some(id) {
            self.in_passage |= bounds.contains(self.point);
        } else if let Some(block) = self.blocks.iter().position(|block| block == id) {
            self.inside = bounds.contains(self.point);
            if self.inside {
                let shown = caret::Shown {
                    point: self.point,
                    ..caret::Shown::default()
                };
                self.under = Some(Under { block, shown });
            }
        }
    }

    fn custom(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        let (Some(words), Some(under), true) =
            (state.downcast_mut::<Words>(), &mut self.under, self.inside)
        else {
            return;
        };
        let shown = &mut under.shown;
        if words.point.is_some() {
            shown.offset = words.offset.unwrap_or_default();
            return;
        }
        shown.texts.push(words.text.clone());
        let near = self.point.distance(Point::new(
            self.point.x.clamp(bounds.x, bounds.x + bounds.width),
            self.point.y.clamp(bounds.y, bounds.y + bounds.height),
        ));
        if near < self.nearest {
            self.nearest = near;
            shown.nearest = shown.texts.len() - 1;
            // Words after a table are in none of its cells.
            let last = shown.cells.last();
            let inside = last.is_some_and(|cell| cell.contains(bounds.center()));
            shown.cell = inside.then(|| shown.cells.len() - 1);
            words.point = Some(self.point);
        }
    }
}

impl Widget<Message, Theme, iced::Renderer> for Clicks<'_> {
    prev_chrome::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, operate, mouse_interaction, draw, overlay
    );

    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Option<Point>>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(None::<Point>)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let content = self.content.as_widget_mut();
        let shown = layout.bounds().intersection(viewport);
        let over = shown.and_then(|shown| cursor.position_over(shown));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let free = self.on && !shell.is_event_captured();
                // Links, boxes and buttons do their own.
                let on_words = over.filter(|_| {
                    let child = &tree.children[0];
                    let asked =
                        content.mouse_interaction(child, layout, cursor, viewport, renderer);
                    !matches!(
                        asked,
                        mouse::Interaction::Pointer | mouse::Interaction::Alias
                    )
                });
                *tree.state.downcast_mut() = on_words.filter(|_| free);
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let pressed = tree.state.downcast_mut::<Option<Point>>().take();
                if let (Some(pressed), Some(point)) = (pressed, over)
                    && pressed.distance(point) < 4.
                    && self.on
                {
                    let mut find = Find {
                        point,
                        blocks: self.blocks,
                        open: self.open,
                        in_passage: false,
                        inside: false,
                        nearest: f32::INFINITY,
                        under: None,
                        scrolled: Vector::ZERO,
                    };
                    content.operate(&mut tree.children[0], layout, renderer, &mut find);
                    if !find.in_passage {
                        shell.publish(Message::PageClicked(Click {
                            below: point.y - viewport.y,
                            under: find.under,
                        }));
                    }
                }
            }
            _ => {}
        }
        content.update(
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
