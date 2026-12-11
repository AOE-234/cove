//! Anchored overlays for the reading bars.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};
use std::cell::Cell;
use std::rc::Rc;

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
    /// The Search drop-down under a narrow bar's Search button, its top
    /// `top` points down the window: under the bar, or under the tab row
    /// when one shows.
    Search { top: f32 },
    Context(Point),
    /// Centered below the anchor button with a 6 pt gap and 8 pt window-edge margin.
    AnchoredCenter { width: f32 },
    /// Below the anchor with a 6 pt gap, its trailing edge lined up with the
    /// anchor's, so a menu from a button at a panel's end stays over the panel.
    BelowEnd { width: f32 },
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
        if self.content.is_some() {
            crate::ui::drag_region::suppress_bar();
        }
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
        Some(Covered::surface(overlay::Element::new(Box::new(
            NamePopoverOverlay {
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
            },
        ))))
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
            Placement::DocumentMore => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - 66.).max(0.)),
            ),
            Placement::Search { top } => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - top - 8.).max(0.)),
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
            Placement::AnchoredCenter { width } | Placement::BelowEnd { width } => {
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
            Placement::Search { top } => Point::new(self.anchor.x.clamp(0., max_x), top),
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
            Placement::BelowEnd { .. } => {
                let x = if crate::ui::dir::rtl() {
                    self.anchor.x
                } else {
                    self.anchor.x + self.anchor.width - size.width
                };
                let below = self.anchor.y + self.anchor.height + POPOVER_BAR_GAP;
                let y = if below <= max_y {
                    below
                } else {
                    (self.anchor.y - size.height - POPOVER_BAR_GAP).max(0.)
                };
                let right_limit = (max_x - 8.).max(0.);
                Point::new(x.clamp(8_f32.min(right_limit), right_limit), y)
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
        // Every popover takes the clicks over its surface (see `update`), so
        // it owns the pointer there too, headings, dividers and greyed-out
        // rows included: never what the page beneath asks for.
        claim(interaction, cursor, &[bounds])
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

/// The pointer a surface under the cursor shows: at least the arrow, never
/// hidden and never left to what lies beneath.
fn claim(
    interaction: mouse::Interaction,
    cursor: Cursor,
    surfaces: &[Rectangle],
) -> mouse::Interaction {
    if surfaces.iter().any(|surface| cursor.is_over(*surface)) {
        interaction.max(mouse::Interaction::Idle)
    } else {
        interaction
    }
}

/// A popover's surface, and the menus and hover tips opened from it (Page
/// Tools or Open File from More, Open in New Tab from Open File), each owning
/// the pointer over the menu surfaces beneath it as well as its own.
///
/// iced asks only the innermost of nested overlays for the pointer, so a
/// submenu that left the menus beneath to answer let the page under them all
/// decide, and an Eraser or the Laser hid it. iced also asks the same question
/// to decide which menu the pointer is over: a submenu answering "arrow" over
/// a menu beneath would take that menu's clicks, hover and highlight away.
/// So the submenu hands the real pointer back (`handback`), and each menu
/// beneath passes it on down until it reaches the menu that would have
/// answered for it on its own, at any depth. That menu gets clicks, hover and
/// drawing exactly as before.
///
/// Only popover surfaces count as menus. A group of overlays (two submenus
/// side by side, or one in a column of rows) spans the whole window in iced's
/// layout, and a hover tip is not a menu: neither covers the page.
struct Covered<'a, M> {
    inner: overlay::Element<'a, M, Theme, iced::Renderer>,
    /// The popover surfaces of the menus this one was opened from.
    covered: Vec<Rectangle>,
    /// Whether this overlay's own surface owns the pointer: a popover's,
    /// not a hover tip's.
    own: bool,
    /// Where the pointer is when a menu opened from this one answered for it
    /// over this one or the menus beneath.
    handback: Rc<Cell<Option<Point>>>,
    /// The `handback` of the menu this one was opened from.
    report: Option<Rc<Cell<Option<Point>>>>,
}

impl<'a, M: 'a> Covered<'a, M> {
    /// A popover's surface, at the top of its menus.
    fn surface(
        inner: overlay::Element<'a, M, Theme, iced::Renderer>,
    ) -> overlay::Element<'a, M, Theme, iced::Renderer> {
        overlay::Element::new(Box::new(Self {
            inner,
            covered: Vec::new(),
            own: true,
            handback: Rc::default(),
            report: None,
        }))
    }

    /// The pointer this overlay would answer with on its own: what its
    /// content asks for, at least the arrow over its own popover surface.
    fn own_answer(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self
            .inner
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer);
        if self.own {
            claim(interaction, cursor, &[layout.bounds()])
        } else {
            interaction
        }
    }

    /// The pointer for this menu's own update and drawing: the real one
    /// when a menu opened from it answered for the pointer over the menus
    /// beneath. If this menu would not answer for that spot itself, the menu
    /// it was opened from gets the real pointer too.
    fn handed_back(
        &self,
        cursor: Cursor,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
    ) -> Cursor {
        match (cursor, self.handback.get()) {
            (Cursor::Unavailable, Some(position)) => {
                if let Some(report) = &self.report
                    && self.own_answer(layout, Cursor::Available(position), renderer)
                        == mouse::Interaction::None
                {
                    report.set(Some(position));
                }
                Cursor::Available(position)
            }
            _ => cursor,
        }
    }
}

impl<M> overlay::Overlay<M, Theme, iced::Renderer> for Covered<'_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        self.inner.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
    ) {
        let cursor = self.handed_back(cursor, layout, renderer);
        self.inner
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.inner
            .as_overlay_mut()
            .operate(layout, renderer, operation);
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
        let cursor = self.handed_back(cursor, layout, renderer);
        self.inner
            .as_overlay_mut()
            .update(event, layout, cursor, renderer, clipboard, shell);
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.own_answer(layout, cursor, renderer);
        if interaction == mouse::Interaction::None
            && let Some(position) = cursor.position()
            && self.covered.iter().any(|surface| surface.contains(position))
        {
            if let Some(report) = &self.report {
                report.set(Some(position));
            }
            return mouse::Interaction::Idle;
        }
        interaction
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, iced::Renderer>> {
        // iced asks for the nested menu before every pass over this one.
        self.handback.set(None);
        let mut covered = self.covered.clone();
        if self.own {
            covered.push(layout.bounds());
        }
        let report = Some(self.handback.clone());
        let inner = self.inner.as_overlay_mut().overlay(layout, renderer)?;
        Some(overlay::Element::new(Box::new(Covered {
            inner,
            covered,
            own: false,
            handback: Rc::default(),
            report,
        })))
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}

/// `content` with each popover it opens owning the pointer over its surface
/// and over the menus beneath any menu opened from it, as the reading bars'
/// own popovers do. For the interface library's popovers, which take the
/// clicks over their surface but otherwise let the page decide the pointer.
pub(crate) fn solid<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(Solid {
        content: content.into(),
    })
}

struct Solid<'a, M> {
    content: Element<'a, M>,
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Solid<'a, M> {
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
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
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
        self.content.as_widget().draw(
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
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        let inner = self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )?;
        Some(Covered::surface(inner))
    }
}

/// Draws `content` directly under `anchor`, at least as wide as it, as a
/// passive status line: it takes no clicks, keys or scrolling, so the page
/// under it keeps working. `overlap` pulls it up so its top outline sits on
/// the anchor's bottom outline.
pub(crate) fn attached_below<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    overlap: f32,
) -> Element<'a, M> {
    Element::new(AttachedBelow {
        anchor: anchor.into(),
        content,
        overlap,
    })
}

struct AttachedBelow<'a, M> {
    anchor: Element<'a, M>,
    content: Option<Element<'a, M>>,
    overlap: f32,
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for AttachedBelow<'a, M> {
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
        let anchor_overlay =
            self.anchor
                .as_widget_mut()
                .overlay(anchor_tree, layout, renderer, viewport, translation);
        let Some(content) = self.content.as_mut() else {
            return anchor_overlay;
        };
        let bounds = layout.bounds();
        let attached = overlay::Element::new(Box::new(AttachedOverlay {
            content,
            tree: &mut rest[0],
            anchor: Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                ..bounds
            },
            overlap: self.overlap,
        }));
        Some(match anchor_overlay {
            Some(other) => overlay::Group::with_children(vec![attached, other]).overlay(),
            None => attached,
        })
    }
}

struct AttachedOverlay<'a, 'b, M> {
    content: &'a mut Element<'b, M>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    overlap: f32,
}

impl<M> overlay::Overlay<M, Theme, iced::Renderer> for AttachedOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let room = (bounds.width - self.anchor.x).max(self.anchor.width);
        let limits = layout::Limits::new(
            Size::new(self.anchor.width, 0.),
            Size::new(room, bounds.height),
        );
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let x = if crate::ui::dir::rtl() {
            (self.anchor.x + self.anchor.width - node.size().width).max(0.)
        } else {
            self.anchor.x
        };
        node.move_to(Point::new(
            x,
            self.anchor.y + self.anchor.height - self.overlap,
        ))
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
}
