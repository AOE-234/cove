//! Which parts of a window's bar move it. Windows asks the window that itself,
//! before iced hears of the press, so the answer has to be ready: controls in
//! the bar are wrapped in [`no_drag`] and the window's root in [`scope`], which
//! collects where they were laid out on every draw and hands it over.

use std::cell::RefCell;

use iced::advanced::layout::Layout;
use iced::advanced::widget::Tree;
use iced::advanced::{Widget, renderer};
use iced::{Element, Rectangle, mouse};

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
    #[cfg(any(test, feature = "test-support"))]
    pub fn point_drags_window(&self, x: f32, y: f32) -> bool {
        if !self.draggable || y < 0.0 || y >= self.bar_height {
            return false;
        }
        !self.no_drag_rects.iter().any(|&[rx, ry, rw, rh]| {
            x >= rx.floor() && x < (rx + rw).ceil() && y >= ry.floor() && y < (ry + rh).ceil()
        })
    }
}

struct Collector {
    draggable: bool,
    bar_height: f32,
    suppressed: bool,
    rects: Vec<[f32; 4]>,
}

/// Says which window is being drawn.
pub fn drawn_on(surface: usize, fullscreen: bool) {
    SURFACE.set(Some((surface, fullscreen)));
}

fn publish(plan: Plan) {
    if let Some((surface, fullscreen)) = SURFACE.take() {
        let bar = prev_windows::window::Bar {
            moves: plan.draggable,
            height: plan.bar_height,
            controls: plan.no_drag_rects,
            fullscreen,
        };
        prev_windows::window::set_bar(surface, bar);
    }
}

thread_local! {
    /// The window being drawn, and whether it fills the screen.
    static SURFACE: std::cell::Cell<Option<(usize, bool)>> = const { std::cell::Cell::new(None) };
    static ACTIVE: RefCell<Option<Collector>> = const { RefCell::new(None) };
    #[cfg(any(test, feature = "test-support"))]
    static LAST_PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
}

/// Keeps the bar from moving the window in the frame being drawn, as while a
/// menu is open.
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
#[cfg(any(test, feature = "test-support"))]
pub fn last_plan() -> Option<Plan> {
    LAST_PLAN.with(|slot| slot.borrow().clone())
}

/// Marks `content` as a control: a press or drag on it inside the bar must not
/// move the window.
pub fn no_drag<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    Element::new(NoDrag {
        content: content.into(),
    })
}

/// Wraps a window's root view to collect every [`no_drag`] control's place
/// during `draw`, and tells Windows once it is over.
pub fn scope<'a, M: 'a>(
    draggable: bool,
    bar_height: f32,
    content: impl Into<Element<'a, M>>,
    after_draw: impl Fn() + 'a,
) -> Element<'a, M> {
    Element::new(Scope {
        draggable,
        bar_height,
        after_draw,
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
    crate::delegate_widget!(
        self.content,
        M, Theme, Renderer => children, diff, size, size_hint, layout, operate, update, mouse_interaction, overlay
    );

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
}

struct Scope<'a, M, Theme, Renderer, F> {
    after_draw: F,
    draggable: bool,
    bar_height: f32,
    content: Element<'a, M, Theme, Renderer>,
}

impl<M, Theme, Renderer, F: Fn()> Widget<M, Theme, Renderer> for Scope<'_, M, Theme, Renderer, F>
where
    Renderer: renderer::Renderer,
{
    crate::delegate_widget!(
        self.content,
        M, Theme, Renderer => children, diff, size, size_hint, layout, operate, update, mouse_interaction, overlay
    );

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
        (self.after_draw)();
        let collected = ACTIVE.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), prev));
        if let Some(collector) = collected {
            let plan = Plan {
                draggable: collector.draggable && !collector.suppressed,
                bar_height: collector.bar_height,
                no_drag_rects: collector.rects,
            };
            #[cfg(any(test, feature = "test-support"))]
            LAST_PLAN.with(|slot| *slot.borrow_mut() = Some(plan.clone()));
            publish(plan);
        }
    }
}
