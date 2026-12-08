//! Anchored overlays for the reading bars.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

const POPOVER_BAR_GAP: f32 = 6.;
const WINDOW_INSET: f32 = 12.;
const POPOVER_WIDTH: f32 = 320.;

#[derive(Clone, Copy)]
pub(crate) enum Placement {
    Name { bar_bottom: f32 },
    More { page_tools: bool },
    PageTools { left: bool, pinned: bool },
    Submenu {
        left: bool,
        pinned: bool,
        width: f32,
        inset: f32,
    },
    DocumentMore,
    Search,
    Context(Point),
    /// Centered below the anchor button with a 6 pt gap and 8 pt window-edge margin.
    AnchoredCenter { width: f32 },
}

pub(crate) const MORE_WIDTH: f32 = 254.;
pub(crate) const PAGE_TOOLS_WIDTH: f32 = 224.;
const OVERLAP: f32 = 4.;

pub(crate) struct NamePopover<'a, M> {
    anchor: Element<'a, M>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
    on_escape: Option<M>,
}

pub(crate) fn anchored_popover<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
) -> Element<'a, M> {
    Element::new(NamePopover {
        anchor: anchor.into(),
        content,
        placement,
        dismissible,
        on_dismiss,
        on_escape: None,
    })
}

pub(crate) fn anchored_popover_escape<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
    on_escape: M,
) -> Element<'a, M> {
    Element::new(NamePopover {
        anchor: anchor.into(),
        content,
        placement,
        dismissible,
        on_dismiss,
        on_escape: Some(on_escape),
    })
}

impl<'a, M: Clone + 'a> Widget<M, Theme, iced::Renderer> for NamePopover<'a, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.anchor)];
        if let Some(content) = &self.content {
            children.push(Tree::new(content));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.content {
            Some(content) => tree.diff_children(&[&self.anchor, content]),
            None => tree.diff_children(&[&self.anchor]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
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
        self.anchor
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget_mut().update(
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
        self.anchor.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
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
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        let (anchor_tree, rest) = tree.children.split_first_mut()?;
        let Some(content) = self.content.as_mut() else {
            return self.anchor.as_widget_mut().overlay(
                anchor_tree,
                layout,
                renderer,
                viewport,
                translation,
            );
        };
        let bounds = layout.bounds();
        Some(overlay::Element::new(Box::new(NamePopoverOverlay {
            content,
            tree: &mut rest[0],
            anchor: Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                ..bounds
            },
            placement: self.placement,
            dismissible: self.dismissible,
            on_dismiss: self.on_dismiss.clone(),
            on_escape: self.on_escape.clone(),
        })))
    }
}

struct NamePopoverOverlay<'a, 'b, M> {
    content: &'a mut Element<'b, M>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
    on_escape: Option<M>,
}

impl<M: Clone> overlay::Overlay<M, Theme, iced::Renderer> for NamePopoverOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = match self.placement {
            Placement::Name { bar_bottom } => {
                let width = (bounds.width - 2.0 * WINDOW_INSET).clamp(0.0, POPOVER_WIDTH);
                let max_height =
                    (bounds.height - bar_bottom - POPOVER_BAR_GAP - WINDOW_INSET).max(0.0);
                layout::Limits::new(Size::new(width, 0.0), Size::new(width, max_height))
            }
            Placement::More { .. } | Placement::Context(_) => {
                layout::Limits::new(Size::ZERO, bounds)
            }
            Placement::DocumentMore | Placement::Search => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - 66.).max(0.)),
            ),
            Placement::PageTools { .. } => {
                let width = if bounds.width >= MORE_WIDTH + PAGE_TOOLS_WIDTH {
                    PAGE_TOOLS_WIDTH
                } else {
                    // At the minimum window width both menus still fit.
                    (bounds.width - MORE_WIDTH + OVERLAP).max(0.)
                };
                layout::Limits::new(Size::new(width, 0.), Size::new(width, bounds.height))
            }
            Placement::Submenu { width, .. } => {
                let width = width.min((bounds.width - 16.).max(0.));
                layout::Limits::new(
                    Size::new(width, 0.),
                    Size::new(width, (bounds.height - 16.).max(0.)),
                )
            }
            Placement::AnchoredCenter { width } => {
                let width = width.min((bounds.width - 16.).max(0.));
                layout::Limits::new(
                    Size::new(width, 0.),
                    Size::new(width, (bounds.height - 66.).max(0.)),
                )
            }
        };
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let size = node.size();
        let max_x = (bounds.width - size.width).max(0.);
        let max_y = (bounds.height - size.height).max(0.);
        let position = match self.placement {
            Placement::Name { bar_bottom } => Point::new(
                self.anchor
                    .x
                    .clamp(WINDOW_INSET, (max_x - WINDOW_INSET).max(WINDOW_INSET)),
                bar_bottom + POPOVER_BAR_GAP,
            ),
            Placement::More { page_tools } => {
                let inset = if bounds.width >= size.width + 16. {
                    8.
                } else {
                    0.
                };
                let right_limit = (max_x - inset).max(inset);
                let x = if page_tools && bounds.width < 480. {
                    0.
                } else if crate::ui::dir::rtl() {
                    (self.anchor.x + self.anchor.width - size.width).clamp(inset, right_limit)
                } else {
                    self.anchor.x.clamp(inset, right_limit)
                };
                let below = self.anchor.y + self.anchor.height + POPOVER_BAR_GAP;
                let y = if below <= max_y {
                    below
                } else {
                    (self.anchor.y - size.height - POPOVER_BAR_GAP).max(0.)
                };
                Point::new(x, y)
            }
            Placement::DocumentMore => Point::new((max_x - 8.).max(0.), 58.),
            Placement::Context(point) => {
                Point::new(point.x.clamp(0., max_x), point.y.clamp(0., max_y))
            }
            Placement::Search => Point::new(self.anchor.x.clamp(0., max_x), 58.),
            Placement::PageTools { left, .. } => {
                // More insets each row by nine points. Leave a four-point
                // bridge under that outer margin between the two surfaces.
                let x = if left {
                    self.anchor.x - 9. - size.width + OVERLAP
                } else {
                    self.anchor.x + self.anchor.width + 9. - OVERLAP
                };
                Point::new(x.clamp(0., max_x), self.anchor.y.clamp(0., max_y))
            }
            Placement::Submenu { left, inset, .. } => {
                let x = if left {
                    self.anchor.x - inset - size.width + OVERLAP
                } else {
                    self.anchor.x + self.anchor.width + inset - OVERLAP
                };
                Point::new(x.clamp(0., max_x), self.anchor.y.clamp(0., max_y))
            }
            Placement::AnchoredCenter { .. } => {
                let inset = if bounds.width >= size.width + 16. {
                    8.
                } else {
                    0.
                };
                let centered = self.anchor.x + (self.anchor.width - size.width) / 2.0;
                let right_limit = (max_x - inset).max(inset);
                let below = self.anchor.y + self.anchor.height + POPOVER_BAR_GAP;
                let y = if below <= max_y {
                    below
                } else {
                    (self.anchor.y - size.height - POPOVER_BAR_GAP).max(0.)
                };
                Point::new(centered.clamp(inset, right_limit), y)
            }
        };
        node.move_to(position)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        let bounds = layout.bounds();
        self.content
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        let submenu_flyout = match self.placement {
            Placement::PageTools { left, pinned } | Placement::Submenu { left, pinned, .. } => {
                Some((left, pinned))
            }
            _ => None,
        };
        if let Some((left, pinned)) = submenu_flyout {
            // Span the full vertical overlap between the anchor row and the
            // flyout card so moving diagonally toward any submenu row stays open.
            let bridge_x = if left {
                bounds.x + bounds.width
            } else {
                self.anchor.x + self.anchor.width
            };
            let other_x = if left { self.anchor.x } else { bounds.x };
            let bridge_top = self.anchor.y.min(bounds.y);
            let bridge_bottom = (self.anchor.y + self.anchor.height).max(bounds.y + bounds.height);
            let bridge = Rectangle {
                x: bridge_x.min(other_x),
                y: bridge_top,
                width: (other_x - bridge_x).abs(),
                height: (bridge_bottom - bridge_top).max(self.anchor.height),
            };
            if !pinned
                && matches!(
                    event,
                    Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                )
                && !cursor.is_over(bounds)
                && !cursor.is_over(self.anchor)
                && !cursor.is_over(bridge)
            {
                shell.publish(self.on_dismiss.clone());
            }
            // The parent More overlay owns outside presses and Escape.
            // Still notify inner MouseAreas with Cursor::Unavailable on outside
            // mouse moves so row hover state resets cleanly instead of getting
            // stuck when returning to Open in New Tab / Open in New Window.
            if !cursor.is_over(bounds) {
                if matches!(
                    event,
                    Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                ) {
                    self.content.as_widget_mut().update(
                        self.tree,
                        event,
                        layout,
                        Cursor::Unavailable,
                        renderer,
                        clipboard,
                        shell,
                        &bounds,
                    );
                }
                return;
            }
            if matches!(event, Event::Keyboard(_)) {
                return;
            }
        }
        if matches!(self.placement, Placement::DocumentMore)
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                })
            )
        {
            // A focused field cancels its pending value before More handles Escape.
            self.content.as_widget_mut().update(
                self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
            );
            if shell.is_event_captured() {
                return;
            }
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                if !self.dismissible {
                    shell.capture_event();
                    return;
                }
                if matches!(self.placement, Placement::Context(_)) || !cursor.is_over(self.anchor) {
                    shell.publish(self.on_dismiss.clone());
                }
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => {
                if self.dismissible {
                    let msg = self
                        .on_escape
                        .as_ref()
                        .unwrap_or(&self.on_dismiss)
                        .clone();
                    shell.publish(msg);
                }
                shell.capture_event();
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            }) if matches!(self.placement, Placement::Name { .. }) => {
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        if let Event::Mouse(_) = event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let interaction = self
            .content
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer);
        if matches!(
            self.placement,
            Placement::PageTools { .. } | Placement::Submenu { .. }
        ) && cursor.is_over(bounds)
        {
            interaction.max(mouse::Interaction::Idle)
        } else {
            interaction
        }
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, iced::Renderer>> {
        let bounds = layout.bounds();
        self.content
            .as_widget_mut()
            .overlay(self.tree, layout, renderer, &bounds, Vector::ZERO)
    }
}
