//! Anchored overlays for the reading bars.

mod guards;
mod overlay;
mod placement;

use super::document::SubmenuPosition;
use guards::*;
pub(crate) use placement::*;

use iced::advanced::layout::{self, Layout};
use iced::advanced::overlay as iced_overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Point, Rectangle, Size, Theme, Vector};
use scramble_ui::fade::{self, Look, Presence};
use std::cell::Cell;
use std::rc::Rc;

const POPOVER_BAR_GAP: f32 = 6.;
const WINDOW_INSET: f32 = 12.;
const POPOVER_WIDTH: f32 = 320.;

#[derive(Clone, Copy)]
pub enum Placement {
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
    /// when one shows.
    Search {
        top: f32,
    },
    Context(Point),
    /// Inherits the right-click menu's row order during its layout pass.
    ContextSubmenu {
        upward: bool,
        position: SubmenuPosition,
    },
    /// Centered below the anchor button with a 6 pt gap and 8 pt window-edge margin.
    AnchoredCenter {
        width: f32,
    },
    /// Below the anchor with a 6 pt gap, its trailing edge lined up with the
    /// anchor's, so a menu from a button at a panel's end stays over the panel.
    BelowEnd {
        width: f32,
    },
}

pub const MORE_WIDTH: f32 = 254.;
pub const PAGE_TOOLS_WIDTH: f32 = 224.;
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
        in_gap: bool,
        now: iced::time::Instant,
    ) -> Option<iced::time::Instant> {
        if self.last() == Some(to) {
            return self.until;
        }
        let crossing = in_gap
            && self
                .last()
                .is_some_and(|from| heads_into(from, to, anchor) || heads_into(from, to, submenu));
        self.until = (crossing || self.heading(to, anchor, submenu)).then_some(now + AIM_GRACE);
        self.trail = [self.trail[1], self.trail[2], Some(to)];
        self.until
    }
}

/// In the space between a right-click row and its submenu, either direction
/// can cross a horizontal or vertical edge, especially when the menus stack.
fn heads_into(from: Point, to: Point, target: Rectangle) -> bool {
    let x = to.x.clamp(target.x, target.x + target.width);
    let y = to.y.clamp(target.y, target.y + target.height);
    let swap = |p: Point| Point::new(p.y, p.x);
    (x != to.x && heads_for(from, to, (x, target.y, target.y + target.height)))
        || (y != to.y && heads_for(swap(from), swap(to), (y, target.x, target.x + target.width)))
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
    presence: Option<Presence>,
    aim: Cell<Aim>,
}

#[test]
fn right_click_submenu_stays_in_bounds_and_never_covers_its_parent_row() {
    use super::document::MENU_INSET;
    for bounds in [Size::new(420., 300.), Size::new(900., 700.)] {
        for x in [14., bounds.width / 2. - 118., bounds.width - 250.] {
            for y in [14., bounds.height / 2., bounds.height - 40.] {
                let row = Rectangle {
                    x,
                    y,
                    width: 236.,
                    height: 26.,
                };
                let size = Size::new(row.width + 2. * MENU_INSET, 242.);
                for upward in [false, true] {
                    let (area, _) =
                        context_submenu_place(row, size, bounds, upward, SubmenuPosition::Single);
                    assert!(!area.intersects(&row), "{area:?} covers {row:?}");
                    assert!(area.x >= 4. && area.y >= 4. && area.height > 0.);
                    assert!(area.x + area.width <= bounds.width - 4.);
                    assert!(area.y + area.height <= bounds.height - 4.);
                }
            }
        }
    }
}

thread_local! {
    /// Set only while a right-click menu that opens upward lays itself out
    /// a second time, so that its rows run bottom to top.
    static UPWARD: Cell<bool> = const { Cell::new(false) };
}

/// Whether the menu being laid out opens upward from a right-click, so its
/// rows run bottom to top: nearest the pointer, the rows that are nearest
/// it when a menu opens downward.
pub(crate) fn laying_out_upward() -> bool {
    UPWARD.with(Cell::get)
}

/// Keep the same child tree and forwarding for all anchor-sized wrappers.
/// Only an interactive menu takes over its anchor's overlay while open.
struct Anchored<'a, M> {
    anchor: Element<'a, M>,
    content: Option<Element<'a, M>>,
    kind: Kind<'a, M>,
}

enum Kind<'a, M> {
    Menu {
        placement: Placement,
        dismissible: bool,
        dismiss: Box<dyn Fn(bool) -> M + 'a>,
    },
    Attached(Attachment),
    Solid,
    Rows,
    Context {
        open: Box<dyn Fn(Point) -> M + 'a>,
        capture_right: bool,
    },
}

impl<'a, M: 'a> Anchored<'a, M> {
    fn wrap(anchor: Element<'a, M>, kind: Kind<'a, M>) -> Element<'a, M> {
        Element::new(Self {
            anchor,
            content: None,
            kind,
        })
    }
}

pub(super) fn context_anchor<'a, M: 'a>(
    anchor: Element<'a, M>,
    open: impl Fn(Point) -> M + 'a,
    capture_right: bool,
) -> Element<'a, M> {
    Anchored::wrap(
        anchor,
        Kind::Context {
            open: Box::new(open),
            capture_right,
        },
    )
}

/// Mirror row positions on the second layout pass, preserving child order and state.
pub(super) fn menu_rows<'a, M: 'a>(rows: Element<'a, M>) -> Element<'a, M> {
    Anchored::wrap(rows, Kind::Rows)
}

pub fn anchored_popover<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
) -> Element<'a, M> {
    Element::new(Anchored {
        anchor: anchor.into(),
        content,
        kind: Kind::Menu {
            placement,
            dismissible,
            dismiss: Box::new(move |_| on_dismiss.clone()),
        },
    })
}

pub fn anchored_popover_escape<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    content: Option<Element<'a, M>>,
    placement: Placement,
    dismissible: bool,
    on_dismiss: M,
    on_escape: M,
) -> Element<'a, M> {
    Element::new(Anchored {
        anchor: anchor.into(),
        content,
        kind: Kind::Menu {
            placement,
            dismissible,
            dismiss: Box::new(move |escape| {
                if escape {
                    on_escape.clone()
                } else {
                    on_dismiss.clone()
                }
            }),
        },
    })
}

impl<'a, M: 'a> Widget<M, Theme, iced::Renderer> for Anchored<'a, M> {
    crate::delegate_widget!(
        self.anchor,
        M => size, size_hint, operate, mouse_interaction
    );

    fn tag(&self) -> tree::Tag {
        match self.kind {
            Kind::Menu { .. } => tree::Tag::of::<PopoverState>(),
            Kind::Attached(Attachment::Hover { .. }) => tree::Tag::of::<FileHover>(),
            Kind::Context { .. } => tree::Tag::of::<keyboard::Modifiers>(),
            _ => tree::Tag::stateless(),
        }
    }

    fn state(&self) -> tree::State {
        match self.kind {
            Kind::Menu { placement, .. } => tree::State::new(PopoverState {
                // Adjacent hover rows share screen space. Never replay a
                // closing submenu underneath the next row's commands.
                presence: (!matches!(placement, Placement::ContextSubmenu { .. }))
                    .then(|| Presence::new(self.content.is_some(), true, &Look::MENU)),
                aim: Cell::default(),
            }),
            Kind::Attached(Attachment::Hover { .. }) => tree::State::new(FileHover::default()),
            Kind::Context { .. } => tree::State::new(keyboard::Modifiers::empty()),
            _ => tree::State::None,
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
        if matches!(self.kind, Kind::Menu { .. }) {
            let state = tree.state.downcast_mut::<PopoverState>();
            if let Some(presence) = &mut state.presence {
                presence.set(self.content.is_some(), &Look::MENU);
            }
            if self.content.is_none() {
                state.aim.take();
            }
        }
        match &self.content {
            Some(content) => tree.diff_children(&[&self.anchor, content]),
            None => tree.diff_children(&[&self.anchor]),
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        if let Kind::Menu {
            placement: Placement::ContextSubmenu { upward, .. },
            ..
        } = &mut self.kind
        {
            *upward = laying_out_upward();
        }
        let node = self
            .anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        if !matches!(self.kind, Kind::Rows) || !laying_out_upward() {
            return node;
        }
        // Each row mirrored top to bottom within the menu.
        let height = node.size().height;
        let rows = node
            .children()
            .iter()
            .map(|row| {
                let at = row.bounds();
                row.clone()
                    .move_to(iced::Point::new(at.x, height - at.y - at.height))
            })
            .collect();
        layout::Node::with_children(node.size(), rows)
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
        match &self.kind {
            Kind::Menu { .. } => {
                if let Some(presence) = &mut tree.state.downcast_mut::<PopoverState>().presence {
                    presence.update(event, shell);
                }
            }
            Kind::Attached(Attachment::Hover { explanation, .. }) => {
                let delay = if *explanation {
                    std::time::Duration::from_millis(700)
                } else {
                    super::TIP_DELAY
                };
                let over = cursor.is_over(layout.bounds()) && cursor.is_over(*viewport);
                tree.state
                    .downcast_mut::<FileHover>()
                    .update(event, over, delay, shell);
            }
            Kind::Context {
                open,
                capture_right,
            } => {
                let modifiers = tree.state.downcast_mut::<keyboard::Modifiers>();
                match event {
                    Event::Keyboard(keyboard::Event::ModifiersChanged(next)) => *modifiers = *next,
                    Event::Window(iced::window::Event::Unfocused) => {
                        *modifiers = keyboard::Modifiers::empty()
                    }
                    Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                        let right = *button == mouse::Button::Right;
                        let control = *button == mouse::Button::Left && modifiers.control();
                        if (right || control)
                            && let Some(at) = cursor.position_over(layout.bounds())
                        {
                            shell.publish(open(at));
                            if control || *capture_right {
                                shell.capture_event();
                                return;
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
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
        if self.content.is_some() && matches!(self.kind, Kind::Menu { .. }) {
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

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced_overlay::Element<'b, M, Theme, iced::Renderer>> {
        let (anchor_tree, rest) = tree.children.split_first_mut()?;
        let inner = if self.content.is_some() && matches!(self.kind, Kind::Menu { .. }) {
            None
        } else {
            self.anchor.as_widget_mut().overlay(
                anchor_tree,
                layout,
                renderer,
                viewport,
                translation,
            )
        };
        let Some(content) = self.content.as_mut() else {
            return match self.kind {
                Kind::Menu { .. } => match &tree.state.downcast_ref::<PopoverState>().presence {
                    Some(presence) => fade::with_leaving(inner, presence, Look::MENU),
                    None => inner,
                },
                Kind::Solid => inner.map(Covered::surface),
                _ => inner,
            };
        };
        let (layer, other) = match &self.kind {
            Kind::Menu {
                placement,
                dismissible,
                dismiss,
            } => (
                Layer::Menu(Menu {
                    state: tree.state.downcast_ref::<PopoverState>(),
                    beneath: BENEATH.with_borrow(Clone::clone),
                    placement: *placement,
                    dismissible: *dismissible,
                    dismiss: dismiss.as_ref(),
                }),
                None,
            ),
            Kind::Attached(kind) => {
                if matches!(kind, Attachment::Hover { .. })
                    && (!tree.state.downcast_ref::<FileHover>().shown || inner.is_some())
                {
                    return inner;
                }
                (Layer::Attached(*kind), inner)
            }
            _ => unreachable!("Only menus and attachments have content"),
        };
        let bounds = layout.bounds();
        let surface = iced_overlay::Element::new(Box::new(Surface {
            content,
            tree: &mut rest[0],
            layer,
            panel: *viewport,
            anchor: Rectangle {
                x: bounds.x + translation.x,
                y: bounds.y + translation.y,
                ..bounds
            },
        }));
        Some(if matches!(self.kind, Kind::Menu { .. }) {
            Covered::surface(surface)
        } else if let Some(other) = other {
            iced_overlay::Group::with_children(vec![surface, other]).overlay()
        } else {
            surface
        })
    }
}

struct Surface<'a, 'b, M> {
    content: &'a mut Element<'b, M>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    panel: Rectangle,
    layer: Layer<'a, M>,
}

enum Layer<'a, M> {
    Menu(Menu<'a, M>),
    Attached(Attachment),
}

struct Menu<'a, M> {
    state: &'a PopoverState,
    beneath: Beneath,
    placement: Placement,
    dismissible: bool,
    dismiss: &'a dyn Fn(bool) -> M,
}

impl<M> Menu<'_, M> {
    fn aimed(&self, at: Point, anchor: Rectangle, bounds: Rectangle) -> bool {
        let flyout = match self.placement {
            Placement::ContextSubmenu { .. } => true,
            Placement::Submenu { .. } => self.beneath.surfaces.iter().any(|menu| menu.contains(at)),
            _ => false,
        };
        flyout && self.state.aim.get().heading(at, anchor, bounds)
    }
}

/// `content` with each popover it opens owning the pointer over its surface
/// and over the menus beneath any menu opened from it, as the reading bars'
/// own popovers do. For the interface library's popovers, which take the
/// clicks over their surface but otherwise let the page decide the pointer.
pub fn solid<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Anchored::wrap(content.into(), Kind::Solid)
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
    Element::new(Anchored {
        anchor: anchor.into(),
        content,
        kind: Kind::Attached(Attachment::Status { overlap }),
    })
}

/// A file name can span several lines. Give it the same passive surface
/// as Find status, but choose the free side once we know its real size.
pub(super) fn file_card<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    card: impl Into<Element<'a, M>>,
    placement: super::FilePlacement,
) -> Element<'a, M> {
    Element::new(Anchored {
        anchor: anchor.into(),
        content: Some(card.into()),
        kind: Kind::Attached(Attachment::Hover {
            placement,
            explanation: false,
        }),
    })
}

/// Delayed hover help is the same warm card as every tooltip.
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
            assert_ne!(
                fill, scheme.inverse_surface,
                "{dark} {tone:?}: inverted card"
            );
            if dark {
                assert_eq!(fill, scheme.menu);
            } else {
                assert_eq!(fill, scheme.surface_container_low);
            }
            assert!(card.border.width > 0.);
            assert_eq!(
                card.background,
                crate::ui::style::tooltip(&theme).background
            );
        }
    }
}

pub fn explanation<'a, M: 'a>(
    anchor: impl Into<Element<'a, M>>,
    text: impl Into<String>,
    placement: super::FilePlacement,
) -> Element<'a, M> {
    let card = super::tip_body(text.into()).style(explanation_style).into();
    Element::new(Anchored {
        anchor: anchor.into(),
        content: Some(card),
        kind: Kind::Attached(Attachment::Hover {
            placement,
            explanation: true,
        }),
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

impl<M> Surface<'_, '_, M> {
    fn status_layout(
        &mut self,
        renderer: &iced::Renderer,
        bounds: Size,
        overlap: f32,
    ) -> layout::Node {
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
        node.move_to(Point::new(x, self.anchor.y + self.anchor.height - overlap))
    }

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
