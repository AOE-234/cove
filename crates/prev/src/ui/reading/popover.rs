//! Anchored overlays for the reading bars.

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};
use scramble_ui::fade::{self, Look, Presence};
use std::cell::Cell;
use std::rc::Rc;

const POPOVER_BAR_GAP: f32 = 6.;
const WINDOW_INSET: f32 = 12.;
const POPOVER_WIDTH: f32 = 320.;

#[derive(Clone, Copy)]
pub(crate) enum Placement {
    Name {
        bar_bottom: f32,
    },
    More,
    Submenu {
        pinned: bool,
        width: f32,
        inset: f32,
    },
    DocumentMore,
    MarkupMore,
    /// A tool editor normally attached below a toolbar button, here in More.
    ToolCard,
    /// The Search drop-down under a narrow bar's Search button, its top
    /// `top` points down the window: under the bar, or under the tab row
    /// when one shows (wish #201).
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

/// How long a pointer that stops on its way to a submenu keeps it open over
/// the rows it is crossing: a pause mid-diagonal keeps it, a rest on another
/// row hands that row the hover. macOS menus wait about as long.
const AIM_GRACE: std::time::Duration = std::time::Duration::from_millis(300);
/// How far beyond a submenu's top and bottom corners a pointer still counts
/// as heading for it, so a path to its first or last row is not cut short.
const AIM_SPREAD: f32 = 24.;

/// Where a pointer heading for an open submenu has been: the "menu aim" of
/// macOS menus. While the pointer moves from the row that opened the submenu
/// toward it, the rows it crosses on the way neither take the hover nor
/// close the submenu. Moving any other way, or stopping for `AIM_GRACE`,
/// ends it. Hover only: a click or a scroll still reaches the row beneath.
#[derive(Debug, Clone, Copy, Default)]
struct Aim {
    /// The pointer's last few places, oldest first. Single samples at 120 Hz
    /// are a point or two apart and point every which way, so the heading is
    /// measured from the oldest.
    trail: [Option<Point>; 3],
    /// While the pointer heads for the submenu: when that ends should it stop.
    until: Option<iced::time::Instant>,
}

impl Aim {
    fn last(&self) -> Option<Point> {
        self.trail.iter().rev().flatten().next().copied()
    }

    /// Whether the pointer, now at `to`, is on its way from `anchor` to
    /// `submenu`, outside both.
    fn heading(&self, to: Point, anchor: Rectangle, submenu: Rectangle) -> bool {
        if self.last() == Some(to) {
            return self.until.is_some();
        }
        if anchor.contains(to) || submenu.contains(to) {
            return false;
        }
        let Some(edge) = near_edge(anchor, submenu) else {
            return false;
        };
        self.trail
            .iter()
            .flatten()
            .next()
            .is_some_and(|&from| heads_for(from, to, edge))
    }

    /// Takes the pointer's move to `to` at `now`. Returns when the heading
    /// lapses should the pointer stop, if it is heading for the submenu.
    fn step(
        &mut self,
        to: Point,
        anchor: Rectangle,
        submenu: Rectangle,
        now: iced::time::Instant,
    ) -> Option<iced::time::Instant> {
        if self.last() == Some(to) {
            return self.until;
        }
        self.until = self.heading(to, anchor, submenu).then_some(now + AIM_GRACE);
        self.trail = [self.trail[1], self.trail[2], Some(to)];
        self.until
    }
}

/// The edge of `submenu` facing `anchor`, as its x and the top and bottom a
/// pointer may aim for; none when the two overlap, as on a narrow window.
fn near_edge(anchor: Rectangle, submenu: Rectangle) -> Option<(f32, f32, f32)> {
    let x = if submenu.x + submenu.width <= anchor.x + OVERLAP {
        submenu.x + submenu.width
    } else if submenu.x >= anchor.x + anchor.width - OVERLAP {
        submenu.x
    } else {
        return None;
    };
    Some((
        x,
        submenu.y - AIM_SPREAD,
        submenu.y + submenu.height + AIM_SPREAD,
    ))
}

/// Whether `to` lies in the triangle between `from` and the near `edge`:
/// closer to the edge than `from`, and between the lines from `from` to the
/// edge's two ends.
fn heads_for(from: Point, to: Point, (x, top, bottom): (f32, f32, f32)) -> bool {
    let span = x - from.x;
    if span.abs() < 1. {
        return false;
    }
    let t = (to.x - from.x) / span;
    if !(t > 0. && t <= 1.) {
        return false;
    }
    let low = from.y + (top - from.y) * t;
    let high = from.y + (bottom - from.y) * t;
    (low..=high).contains(&to.y)
}

/// The menus beneath the ones being built, and where to hand the pointer
/// back to the nearest of them (`Covered::handback`).
#[derive(Clone, Default)]
struct Beneath {
    surfaces: Vec<Rectangle>,
    handback: Option<Rc<Cell<Option<Point>>>>,
}

thread_local! {
    /// Set only while `Covered::overlay` builds the menus opened from its
    /// own, so that a flyout knows the menus it covers (see `Aim`).
    static BENEATH: std::cell::RefCell<Beneath> = std::cell::RefCell::default();
}

/// A popover's fade, and for a submenu where the pointer heading for it has
/// been.
struct PopoverState {
    presence: Presence,
    aim: Cell<Aim>,
}

/// How near a right-click menu comes to the window's edges.
const CONTEXT_MARGIN: f32 = 4.;

/// A right-click menu's corner: at the click, opening down and to the right
/// as macOS menus do, or up or to the left of the click where the window
/// has no room, and kept inside the window's edges.
pub(crate) fn context_corner(click: Point, size: Size, bounds: Size) -> Point {
    let axis = |at: f32, extent: f32, room: f32| {
        let low = CONTEXT_MARGIN.min((room - extent).max(0.) / 2.);
        let high = (room - extent - low).max(low);
        let start = if at + extent + low <= room || at - extent < low {
            at
        } else {
            at - extent
        };
        start.clamp(low, high)
    };
    Point::new(
        axis(click.x, size.width, bounds.width),
        axis(click.y, size.height, bounds.height),
    )
}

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
        tree::Tag::of::<PopoverState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(PopoverState {
            presence: Presence::new(self.content.is_some(), true, &Look::MENU),
            aim: Cell::default(),
        })
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.anchor)];
        if let Some(content) = &self.content {
            children.push(Tree::new(content));
        }
        children
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<PopoverState>();
        state.presence.set(self.content.is_some(), &Look::MENU);
        if self.content.is_none() {
            state.aim.take();
        }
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
        tree.state
            .downcast_mut::<PopoverState>()
            .presence
            .update(event, shell);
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
        let PopoverState { presence, aim } = tree.state.downcast_ref::<PopoverState>();
        let (anchor_tree, rest) = tree.children.split_first_mut()?;
        let Some(content) = self.content.as_mut() else {
            let anchor = self.anchor.as_widget_mut().overlay(
                anchor_tree,
                layout,
                renderer,
                viewport,
                translation,
            );
            return fade::with_leaving(anchor, presence, Look::MENU);
        };
        let bounds = layout.bounds();
        Some(Covered::surface(overlay::Element::new(Box::new(
            NamePopoverOverlay {
                content,
                tree: &mut rest[0],
                presence,
                anchor: Rectangle {
                    x: bounds.x + translation.x,
                    y: bounds.y + translation.y,
                    ..bounds
                },
                aim,
                beneath: BENEATH.with_borrow(Clone::clone),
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
    presence: &'a Presence,
    aim: &'a Cell<Aim>,
    /// The menus this one was opened from, and where to hand them the pointer.
    beneath: Beneath,
    anchor: Rectangle,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
    on_escape: Option<M>,
}

impl<M> NamePopoverOverlay<'_, '_, M> {
    /// Whether this flyout answers for the pointer at `at` off its own
    /// surface: the pointer heading for it, over a menu it was opened from.
    fn aimed(&self, at: Point, bounds: Rectangle) -> bool {
        matches!(self.placement, Placement::Submenu { .. })
            && self.beneath.surfaces.iter().any(|menu| menu.contains(at))
            && self.aim.get().heading(at, self.anchor, bounds)
    }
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
            Placement::More => layout::Limits::new(Size::ZERO, bounds),
            // A short window scrolls the menu inside its edges.
            Placement::Context(_) => layout::Limits::new(
                Size::ZERO,
                Size::new(
                    (bounds.width - 2. * CONTEXT_MARGIN).max(0.),
                    (bounds.height - 2. * CONTEXT_MARGIN).max(0.),
                ),
            ),
            Placement::MarkupMore => {
                let top = self.anchor.y + self.anchor.height + POPOVER_BAR_GAP;
                layout::Limits::new(
                    Size::ZERO,
                    Size::new(bounds.width, (bounds.height - top - 8.).max(0.)),
                )
            }
            Placement::DocumentMore => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - 66.).max(0.)),
            ),
            Placement::ToolCard => layout::Limits::new(
                Size::ZERO,
                Size::new((bounds.width - 8.).max(0.), (bounds.height - 64.).max(0.)),
            ),
            Placement::Search { top } => layout::Limits::new(
                Size::ZERO,
                Size::new(bounds.width, (bounds.height - top - 8.).max(0.)),
            ),
            Placement::Submenu { width, inset, .. } => {
                // All first-level menus fit to the left of More even at
                // 420 points. Nested recents use the next column when it
                // fits, and share the left column on a small screen.
                let available = if inset >= 9. {
                    (self.anchor.x - inset + OVERLAP).max(162.)
                } else {
                    width
                };
                let width = width.min(available).min((bounds.width - 16.).max(0.));
                let height = (bounds.height - super::document::HEIGHT - 10.).max(0.);
                layout::Limits::new(Size::new(width, 0.), Size::new(width, height))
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
            Placement::More => {
                let inset = if bounds.width >= size.width + 16. {
                    8.
                } else {
                    0.
                };
                let right_limit = (max_x - inset).max(inset);
                let x = if crate::ui::dir::rtl() {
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
            Placement::MarkupMore => Point::new(
                (max_x - 8.).max(0.),
                (self.anchor.y + self.anchor.height + POPOVER_BAR_GAP).min(max_y),
            ),
            Placement::DocumentMore => Point::new((max_x - 8.).max(0.), 58.),
            Placement::Context(point) => context_corner(point, size, bounds),
            Placement::Search { top } => Point::new(self.anchor.x.clamp(0., max_x), top),
            Placement::ToolCard => {
                // A full palette can be wider than the free column. When
                // possible, clear the clicked row above or below as well.
                let left = self.anchor.x - 9. + OVERLAP - size.width;
                let top = super::document::HEIGHT.min(max_y);
                let bottom = (max_y - 6.).max(top);
                let below = self.anchor.y + self.anchor.height;
                let above = self.anchor.y - size.height;
                let y = if left < 0. && below <= bottom {
                    below
                } else if left < 0. && above >= top {
                    above
                } else {
                    self.anchor.y.clamp(top, bottom)
                };
                Point::new(left.clamp(0., max_x), y)
            }
            Placement::Submenu { inset, .. } => {
                let x = self.anchor.x - inset - size.width + OVERLAP;
                let y = self.anchor.y.clamp(
                    super::document::HEIGHT.min(max_y),
                    (max_y - 6.).max(super::document::HEIGHT.min(max_y)),
                );
                Point::new(x.clamp(0., max_x), y)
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
        self.presence
            .draw(renderer, &Look::MENU, bounds, bounds, |renderer| {
                self.content
                    .as_widget()
                    .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
            });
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
        if let Placement::Submenu { pinned, .. } = self.placement {
            // Bridge the inset between the parent row and the flyout,
            // including a diagonal crossing to the first or last choice.
            let bridge_x = bounds.x + bounds.width;
            let other_x = self.anchor.x;
            let bridge_top = self.anchor.y.min(bounds.y);
            let bridge_bottom = (self.anchor.y + self.anchor.height).max(bounds.y + bounds.height);
            let bridge = Rectangle {
                x: bridge_x.min(other_x),
                y: bridge_top,
                width: (other_x - bridge_x).abs(),
                height: (bridge_bottom - bridge_top).max(self.anchor.height),
            };
            // Aim takes only the hover: a click or a scroll on the way goes
            // to the menu beneath, handed the real pointer as if this flyout
            // had not answered there.
            if let Event::Mouse(
                mouse::Event::ButtonPressed(_)
                | mouse::Event::ButtonReleased(_)
                | mouse::Event::WheelScrolled { .. },
            ) = event
                && let Some(at) = cursor.position()
                && self.aimed(at, bounds)
                && let Some(handback) = &self.beneath.handback
            {
                handback.set(Some(at));
            }
            // A pointer cutting the corner toward the flyout keeps it, and
            // the rows it crosses do not take the hover (see `Aim`).
            let mut aim = self.aim.get();
            let mut lapsed = false;
            // A flyout opens a frame after the pointer reached its row: start
            // the trail there, so a quick diagonal out of the row still counts.
            if aim.last().is_none()
                && let Some(at) = cursor.position()
                && self.anchor.contains(at)
            {
                aim.trail[2] = Some(at);
            }
            match event {
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    if let Some(to) = cursor.position()
                        && let Some(until) =
                            aim.step(to, self.anchor, bounds, iced::time::Instant::now())
                    {
                        shell.request_redraw_at(until);
                    }
                }
                Event::Mouse(mouse::Event::CursorLeft) => aim = Aim::default(),
                Event::Window(iced::window::Event::RedrawRequested(now))
                    if aim.until.is_some_and(|until| *now >= until) =>
                {
                    // Stopped on the way: the row beneath gets the hover on
                    // the next frame, and an unpinned flyout closes now.
                    aim.until = None;
                    lapsed = true;
                    shell.request_redraw();
                }
                _ => {}
            }
            self.aim.set(aim);
            if !pinned
                && (lapsed
                    || matches!(
                        event,
                        Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
                    ))
                && aim.until.is_none()
                && ![bounds, self.anchor, bridge].into_iter().any(|region| {
                    // Only hover has grace. A press still reaches the real button underneath.
                    let grace = region.y.clamp(0., 20.);
                    cursor.is_over(Rectangle {
                        y: region.y - grace,
                        height: region.height + grace,
                        ..region
                    })
                })
            {
                shell.publish(self.on_dismiss.clone());
            }
            // A field in a flyout (Markdown text size) must get its
            // keystrokes and focus changes even with the pointer elsewhere.
            // Escape reaches More only when the field did not use it.
            if matches!(
                event,
                Event::Keyboard(_) | Event::Window(iced::window::Event::Unfocused)
            ) {
                self.content.as_widget_mut().update(
                    self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
                );
                return;
            }
            // The parent More overlay owns outside presses.
            // Still notify inner MouseAreas with Cursor::Unavailable on outside
            // mouse moves so row hover state resets cleanly instead of getting
            // stuck when returning to Open in New Tab / Open in New Window.
            if !cursor.is_over(bounds) {
                if matches!(
                    event,
                    Event::Mouse(
                        mouse::Event::CursorMoved { .. }
                            | mouse::Event::CursorLeft
                            | mouse::Event::ButtonPressed(_)
                    )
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
        if matches!(self.placement, Placement::Context(_)) {
            // As with a macOS menu, the page beneath neither scrolls nor
            // takes keys while a right-click menu is open, and the menu
            // closes when the window is left.
            match event {
                Event::Window(iced::window::Event::Unfocused) => {
                    shell.publish(self.on_dismiss.clone());
                    return;
                }
                Event::Mouse(mouse::Event::WheelScrolled { .. }) if !cursor.is_over(bounds) => {
                    shell.capture_event();
                    return;
                }
                Event::Keyboard(keyboard::Event::KeyPressed { key, .. })
                    if *key != Key::Named(Named::Escape) =>
                {
                    shell.capture_event();
                    return;
                }
                _ => {}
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
        // A flyout the pointer is heading for answers over the menus beneath
        // along the way, so they neither highlight nor open the rows it
        // crosses. Clicks and scrolls there still reach them (`update`).
        if cursor.position().is_some_and(|at| self.aimed(at, bounds)) {
            return interaction.max(mouse::Interaction::Idle);
        }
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
/// the pointer over the menu surfaces beneath it as well as its own (wish
/// #143).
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
        let mut beneath = BENEATH.with_borrow(Clone::clone);
        beneath.surfaces.extend(covered.iter().copied());
        beneath.handback = report.clone();
        let outer = BENEATH.replace(beneath);
        let inner = self.inner.as_overlay_mut().overlay(layout, renderer);
        BENEATH.set(outer);
        let inner = inner?;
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
/// status line. Only an interactive child (the PDF match count) takes clicks.
/// `overlap` pulls it up so its top outline sits on
/// the anchor's bottom outline.
pub(crate) fn attached_below<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    overlap: f32,
) -> Element<'a, M> {
    Element::new(Attached {
        anchor: anchor.into(),
        content,
        kind: Attachment::Status { overlap },
    })
}

/// A file name can span several lines. Give it the same passive surface
/// as Find status, but choose the free side once we know its real size.
pub(super) fn file_card<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    card: impl Into<Element<'a, M>>,
    placement: super::FilePlacement,
) -> Element<'a, M> {
    Element::new(Attached {
        anchor: anchor.into(),
        content: Some(card.into()),
        kind: Attachment::Hover {
            placement,
            explanation: false,
        },
    })
}

/// Delayed hover help is the same warm card as every tooltip (wish 278).
fn explanation_style(theme: &Theme) -> iced::widget::container::Style {
    crate::ui::style::tooltip(theme)
}

#[test]
fn walkthrough_delayed_help_has_readable_theme_colors() {
    use crate::ui::scheme::{COVE_SEED, CoveTone, contrast_ratio, theme_with_tone};
    for dark in [false, true] {
        for tone in [CoveTone::WarmCream, CoveTone::SoftStone] {
            let theme = theme_with_tone("Cove".into(), COVE_SEED, dark, true, tone);
            let card = explanation_style(&theme);
            let Some(iced::Background::Color(fill)) = card.background else {
                panic!()
            };
            let contrast = contrast_ratio(fill, card.text_color.unwrap());
            assert!(contrast >= 4.5, "{dark} {tone:?} {contrast}");
            let scheme = crate::ui::Scheme::of(&theme);
            assert_ne!(fill, scheme.inverse_surface, "{dark} {tone:?}: inverted card");
            if dark {
                assert_eq!(fill, scheme.menu);
            } else {
                assert_eq!(fill, scheme.surface_container_low);
            }
            assert!(card.border.width > 0.);
            assert_eq!(card.background, crate::ui::style::tooltip(&theme).background);
        }
    }
}

pub(crate) fn explanation<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    text: impl Into<String>,
    placement: super::FilePlacement,
) -> Element<'a, M> {
    let card = super::tip_body(text.into()).style(explanation_style).into();
    Element::new(Attached {
        anchor: anchor.into(),
        content: Some(card),
        kind: Attachment::Hover {
            placement,
            explanation: true,
        },
    })
}

#[derive(Clone, Copy)]
enum Attachment {
    Status {
        overlap: f32,
    },
    Hover {
        placement: super::FilePlacement,
        explanation: bool,
    },
}

#[derive(Default)]
struct FileHover {
    opens: Option<iced::time::Instant>,
    shown: bool,
}

impl FileHover {
    fn update<M>(
        &mut self,
        event: &Event,
        over: bool,
        delay: std::time::Duration,
        shell: &mut Shell<'_, M>,
    ) {
        let was_shown = self.shown;
        let now = if let Event::Window(iced::window::Event::RedrawRequested(now)) = event {
            *now
        } else {
            iced::time::Instant::now()
        };
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) if over => {
                self.opens.get_or_insert(now + delay);
            }
            Event::Window(iced::window::Event::RedrawRequested(_)) if over => {}
            Event::Mouse(_)
            | Event::Keyboard(_)
            | Event::Window(
                iced::window::Event::Unfocused | iced::window::Event::RedrawRequested(_),
            ) => {
                *self = Self::default();
            }
            _ => return,
        }
        if let Some(opens) = self.opens {
            self.shown = self.shown || now >= opens;
            if !self.shown {
                shell.request_redraw_at(opens);
            }
        }
        if was_shown != self.shown {
            shell.invalidate_layout();
            shell.request_redraw();
        }
    }
}

struct Attached<'a, M> {
    anchor: Element<'a, M>,
    content: Option<Element<'a, M>>,
    kind: Attachment,
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Attached<'a, M> {
    fn tag(&self) -> tree::Tag {
        match self.kind {
            Attachment::Status { .. } => tree::Tag::stateless(),
            Attachment::Hover { .. } => tree::Tag::of::<FileHover>(),
        }
    }

    fn state(&self) -> tree::State {
        match self.kind {
            Attachment::Status { .. } => tree::State::None,
            Attachment::Hover { .. } => tree::State::new(FileHover::default()),
        }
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
        if let Attachment::Hover { explanation, .. } = self.kind {
            let delay = if explanation {
                std::time::Duration::from_millis(700)
            } else {
                super::TIP_DELAY
            };
            let over = cursor.is_over(layout.bounds()) && cursor.is_over(*viewport);
            tree.state
                .downcast_mut::<FileHover>()
                .update(event, over, delay, shell);
        }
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
        if let Attachment::Hover { .. } = self.kind
            && (!tree.state.downcast_ref::<FileHover>().shown || anchor_overlay.is_some())
        {
            return anchor_overlay;
        }
        let bounds = layout.bounds();
        let attached = overlay::Element::new(Box::new(AttachedOverlay {
            content,
            tree: &mut rest[0],
            panel: *viewport,
            anchor: Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                ..bounds
            },
            kind: self.kind,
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
    panel: Rectangle,
    kind: Attachment,
}

impl<M> overlay::Overlay<M, Theme, iced::Renderer> for AttachedOverlay<'_, '_, M> {
    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        if matches!(self.kind, Attachment::Status { .. }) {
            self.content.as_widget_mut().update(
                self.tree, event, layout, cursor, renderer, clipboard, shell, &layout.bounds(),
            );
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if matches!(self.kind, Attachment::Status { .. }) {
            return self.content.as_widget().mouse_interaction(
                self.tree, layout, cursor, &layout.bounds(), renderer,
            );
        }
        mouse::Interaction::None
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &iced::Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, iced::Renderer>> {
        if matches!(self.kind, Attachment::Status { .. }) {
            return self.content.as_widget_mut().overlay(
                self.tree, layout, renderer, &layout.bounds(), Vector::ZERO,
            );
        }
        None
    }

    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let overlap = match self.kind {
            Attachment::Status { overlap } => overlap,
            Attachment::Hover { placement, explanation } => {
                return self.file_layout(renderer, bounds, placement, explanation);
            }
        };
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
            self.anchor.y + self.anchor.height - overlap,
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

impl<M> AttachedOverlay<'_, '_, M> {
    fn file_layout(
        &mut self,
        renderer: &iced::Renderer,
        bounds: Size,
        placement: super::FilePlacement,
        explanation: bool,
    ) -> layout::Node {
        use super::{FilePlacement, document};
        let pad = super::TIP_MARGIN;
        let gap = super::TIP_GAP;
        let a = self.anchor;
        let beside = !matches!(placement, FilePlacement::Below);
        // In a cascade the parent menu occupies the inside edge. Use
        // the full submenu bounds so even a very long name can be read
        // without hiding the choices that led here.
        let menu = matches!(placement, FilePlacement::Menu | FilePlacement::Submenu);
        let area = if menu { self.panel } else { a };
        let edge = area.x + area.width;
        let left = area.x - gap - pad;
        let right = if matches!(placement, FilePlacement::Submenu) {
            0.
        } else {
            bounds.width - edge - gap - pad
        };
        let room = if beside && left >= 164. {
            left
        } else if beside && right >= 244. {
            right
        } else if menu {
            area.width + (left.max(right) + gap).max(0.)
        } else {
            bounds.width - 2. * pad
        };
        let room = if explanation { room.min(218.) } else { room };
        let limits = layout::Limits::new(
            Size::ZERO,
            Size::new(room.max(0.), (bounds.height - 2. * pad).max(0.)),
        );
        let card = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let Size { width, height } = card.size();
        let below = area.y + area.height + gap;
        let above = area.y - gap - height;
        let fits_below = below + height + pad <= bounds.height;
        // In a short, narrow window the two menus can use all the space
        // below the toolbar. A wider, two-line note above them leaves every
        // choice visible. Keep both the window buttons and More clear.
        if explanation
            && menu
            && left < width
            && right < width
            && !fits_below
            && above < document::HEIGHT + pad
            && area.y >= document::HEIGHT
        {
            let start = document::TRAFFIC_LIGHT_ROOM + gap;
            let end = bounds.width - document::PITCH - document::END - gap;
            let room = (end - start).max(0.);
            let limits = layout::Limits::new(Size::ZERO, Size::new(room, document::HEIGHT));
            let card = self
                .content
                .as_widget_mut()
                .layout(self.tree, renderer, &limits);
            let x = start + (room - card.size().width) * 0.5;
            let y = (document::HEIGHT - card.size().height) * 0.5;
            return card.move_to(Point::new(x, y));
        }
        let prefer_side = beside || (!fits_below && above < pad);
        let mut side_y = a.center_y() - height / 2.;
        if menu {
            side_y = side_y.max(area.y);
        }
        let (x, y) = if prefer_side && left >= width {
            (area.x - gap - width, side_y)
        } else if prefer_side && right >= width {
            (edge + gap, side_y)
        } else {
            let x = match placement {
                FilePlacement::Submenu => edge - width,
                _ => a.center_x() - width / 2.,
            };
            let y = if fits_below {
                below
            } else if above >= pad {
                above
            } else if a.center_y() <= bounds.height / 2. {
                a.y + a.height + gap
            } else {
                a.y - height - gap
            };
            (x, y)
        };
        card.move_to(Point::new(
            x.clamp(pad, (bounds.width - width - pad).max(pad)),
            y.clamp(pad, (bounds.height - height - pad).max(pad)),
        ))
    }
}
