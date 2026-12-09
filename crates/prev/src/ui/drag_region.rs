//! Native macOS title-bar drag regions collected directly from iced's laid-out
//! top-bar widgets.
//!
//! On macOS, AppKit / WindowServer moves a full-size-content window smoothly at
//! 120 Hz when `WinitView::mouseDownCanMoveWindow` returns `true` and every
//! interactive control in the top bar (plus the band below the bar) is excluded
//! by a transparent non-draggable `NSView`. Wrapping interactive top-bar
//! controls in [`no_drag`] and wrapping the window root in [`scope`] collects
//! the exact laid-out control rectangles on every draw pass, with zero hardcoded
//! coordinates and zero per-frame AppKit mutations when the layout has not
//! changed.

use std::cell::RefCell;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

/// Collected top-bar drag plan for one drawn window frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub draggable: bool,
    pub bar_height: f32,
    pub no_drag_rects: Vec<[f32; 4]>,
}

impl Plan {
    /// Returns true when `(x, y)` lies inside the integrated top bar and is NOT
    /// covered by any non-draggable control rectangle.
    pub fn point_drags_window(&self, x: f32, y: f32) -> bool {
        if !self.draggable || y < 0.0 || y >= self.bar_height {
            return false;
        }
        !self.no_drag_rects.iter().any(|&[rx, ry, rw, rh]| {
            x >= rx.floor()
                && x < (rx + rw).ceil()
                && y >= ry.floor()
                && y < (ry + rh).ceil()
        })
    }
}

struct Collector {
    draggable: bool,
    bar_height: f32,
    suppressed: bool,
    rects: Vec<[f32; 4]>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Collector>> = const { RefCell::new(None) };
    static LAST_PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
}

/// Suppresses native top-bar window dragging for the current drawn frame (for
/// example while an anchored popover or menu is open).
pub fn suppress_bar() {
    ACTIVE.with(|slot| {
        if let Some(collector) = slot.borrow_mut().as_mut() {
            collector.suppressed = true;
        }
    });
}

/// Records `bounds` as a non-draggable control area if it intersects the top
/// bar of the currently drawing window.
pub fn record_no_drag(bounds: Rectangle) {
    if bounds.width <= 0.0 || bounds.height <= 0.0 {
        return;
    }
    ACTIVE.with(|slot| {
        if let Some(collector) = slot.borrow_mut().as_mut()
            && bounds.y < collector.bar_height
            && bounds.y + bounds.height > 0.0
        {
            collector
                .rects
                .push([bounds.x, bounds.y, bounds.width, bounds.height]);
        }
    });
}

/// Returns the most recently drawn window's drag plan (used by UI invariant tests).
pub fn last_plan() -> Option<Plan> {
    LAST_PLAN.with(|slot| slot.borrow().clone())
}

/// Marks `content` as an interactive control that must NOT initiate a native
/// window move when pressed or dragged inside the top bar.
pub fn no_drag<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(NoDrag {
        content: content.into(),
    })
}

/// Wraps a window's root view to collect all [`no_drag`] control bounds during
/// `draw` and publish the resulting plan to winit on macOS.
pub fn scope<'a, M: 'a>(
    draggable: bool,
    bar_height: f32,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    Element::new(Scope {
        draggable,
        bar_height,
        content: content.into(),
    })
}

struct NoDrag<'a, M, Theme, Renderer> {
    content: Element<'a, M, Theme, Renderer>,
}

impl<M, Theme, Renderer> Widget<M, Theme, Renderer> for NoDrag<'_, M, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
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
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(visible) = layout.bounds().intersection(viewport) {
            record_no_drag(visible);
        }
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

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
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

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

struct Scope<'a, M, Theme, Renderer> {
    draggable: bool,
    bar_height: f32,
    content: Element<'a, M, Theme, Renderer>,
}

impl<M, Theme, Renderer> Widget<M, Theme, Renderer> for Scope<'_, M, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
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
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let prev = ACTIVE.with(|slot| {
            slot.borrow_mut().replace(Collector {
                draggable: self.draggable,
                bar_height: self.bar_height,
                suppressed: false,
                rects: Vec::new(),
            })
        });
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let collected = ACTIVE.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), prev));
        if let Some(collector) = collected {
            let plan = Plan {
                draggable: collector.draggable && !collector.suppressed,
                bar_height: collector.bar_height,
                no_drag_rects: collector.rects,
            };
            #[cfg(target_os = "macos")]
            winit::platform::macos::set_title_bar_drag_plan(
                winit::platform::macos::TitleBarDragPlan {
                    draggable: plan.draggable,
                    bar_height: plan.bar_height,
                    no_drag_rects: plan.no_drag_rects.clone(),
                },
            );
            LAST_PLAN.with(|slot| *slot.borrow_mut() = Some(plan));
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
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

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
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
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
