//! Only the divider handles presses in the center strip and the two overlay
//! rails. Never dispatch a track press into a page (including a passive tab).
use super::{SplitOrientation, resize};
use crate::pdf::window::reading_scroll::{self, Kind, Motion};
use crate::ui::reading as bar;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::widget::{Id, scrollable::SplitPage};
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector, window};
use std::sync::atomic::{AtomicU64, Ordering};

const LANE: f32 = reading_scroll::GRAB;
const PAD: f32 = 6.;

pub(super) struct Divider<'a, M> {
    pub link: Option<super::ScrollLink>,
    pub child: Element<'a, M>,
    pub orientation: SplitOrientation,
    pub resize: Box<dyn Fn(resize::Drag) -> M + 'a>,
}

pub(crate) fn divider_zone(a: Rectangle, b: Rectangle) -> Option<Rectangle> {
    if a.width < 1. || b.width < 1. {
        return None;
    }
    let mut seam = a.union(&b);
    if (a.x - b.x).abs() > (a.y - b.y).abs() {
        seam.x = (a.x + a.width).min(b.x + b.width) - LANE;
        seam.width = resize::HANDLE_WIDTH + 2. * LANE;
    } else {
        seam.y = (a.y + a.height).min(b.y + b.height) - LANE;
        seam.height = resize::HANDLE_WIDTH + 2. * LANE;
    }
    Some(seam)
}

#[derive(Clone, Copy)]
struct Axis {
    strip: Rectangle,
    vertical: bool,
}
impl Axis {
    fn across(self, p: Point) -> f32 {
        if self.vertical {
            p.x - self.strip.x
        } else {
            p.y - self.strip.y
        }
    }
    fn along(self, p: Point) -> f32 {
        if self.vertical {
            p.y - self.strip.y
        } else {
            p.x - self.strip.x
        }
    }
    fn length(self) -> f32 {
        if self.vertical {
            self.strip.height
        } else {
            self.strip.width
        }
    }
    fn rect(self, x: f32, y: f32, w: f32, h: f32) -> Rectangle {
        let (x, y, width, height) = if self.vertical {
            (x, y, w, h)
        } else {
            (y, x, h, w)
        };
        Rectangle {
            x: self.strip.x + x,
            y: self.strip.y + y,
            width,
            height,
        }
    }
    fn hit(self, p: Point) -> Option<Hit> {
        let x = self.across(p);
        if !(0. ..self.length()).contains(&self.along(p))
            || !(-LANE..resize::HANDLE_WIDTH + LANE).contains(&x)
        {
            None
        } else if x < 0. {
            Some(Hit::Rail(0))
        } else if x >= resize::HANDLE_WIDTH {
            Some(Hit::Rail(1))
        } else {
            Some(Hit::Resize)
        }
    }
    fn thumb(self, page: SplitPage) -> Option<Thumb> {
        let length = self.length() - 2. * PAD;
        if page.locked || page.extent <= 0. || length <= 32. {
            return None;
        }
        let size = (length * page.height / (page.height + page.extent)).clamp(32., length - 1.);
        let travel = length - size;
        Some(Thumb {
            start: PAD + travel * (page.y / page.extent).clamp(0., 1.),
            size,
            travel,
        })
    }
}

struct Thumb {
    start: f32,
    size: f32,
    travel: f32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Resize,
    Rail(usize),
}
enum Grab {
    Resize(f32),
    Scroll {
        pane: usize,
        id: Id,
        gesture: u64,
        offset: f32,
    },
}
#[derive(Default)]
struct State {
    visibility: Motion,
    expansion: [Motion; 2],
    handle: Motion,
    outside: bool,
    unfocused: bool,
    hover: Option<Hit>,
    grab: Option<Grab>,
    pages: [Option<(Id, SplitPage)>; 2],
}

// Visit only the page scrollables explicitly delegated to this divider.
// Nested diagrams, sidebars and chooser lists never participate.
struct Pages<'a> {
    axis: Axis,
    found: &'a mut [Option<(Id, SplitPage)>; 2],
    request: Option<(usize, &'a Id, u64, f32)>,
}
impl Operation for Pages<'_> {
    fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
        if self.found.iter().any(Option::is_none) {
            f(self);
        }
    }
    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn std::any::Any) {
        let (Some(id), Some(page)) = (id, state.downcast_mut::<SplitPage>()) else {
            return;
        };
        let pane = usize::from(self.axis.across(bounds.center()) > 0.);
        if let Some((target, expected, gesture, fraction)) = self.request
            && pane == target
            && expected == id
            && !page.locked
        {
            page.y = fraction * page.extent;
            page.request = Some((gesture, page.y));
        }
        self.found[pane] = Some((id.clone(), *page));
    }
}
impl super::ScrollLink {
    fn follower<'a>(
        self,
        before: &[Option<(Id, SplitPage)>; 2],
        after: &'a [Option<(Id, SplitPage)>; 2],
    ) -> Option<(usize, &'a Id, f32)> {
        use super::controls::Pane;
        use prev_store::settings::LinkedScrollMode;
        let change = |i: usize| {
            let (id, previous) = before[i].as_ref()?;
            let (current, page) = after[i].as_ref()?;
            (id == current && !page.locked && page.extent > 0. && previous.extent == page.extent)
                .then_some(page.y - previous.y)
        };
        let (leader, delta) = match (change(0)?, change(1)?) {
            (dy, 0.) if dy != 0. => (Pane::First, dy),
            (0., dy) if dy != 0. => (Pane::Second, dy),
            _ => return None,
        };
        let follower = leader.other() as usize;
        let (id, page) = after[follower].as_ref()?;
        let scale = match self.mode {
            LinkedScrollMode::EqualDistance => 1.,
            LinkedScrollMode::MatchPagePosition => {
                page.extent / after[leader as usize].as_ref()?.1.extent
            }
        };
        let y = page.y + delta * scale * self.scroll.ratio(leader);
        Some((follower, id, (y / page.extent).clamp(0., 1.)))
    }
}

impl<M> Divider<'_, M> {
    fn axis(&self, layout: Layout<'_>) -> Axis {
        Axis {
            vertical: self.orientation == SplitOrientation::Vertical,
            strip: layout.children().nth(1).unwrap().bounds(),
        }
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for Divider<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        r: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.child
            .as_widget_mut()
            .layout(&mut tree.children[0], r, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        r: &iced::Renderer,
        op: &mut dyn Operation,
    ) {
        self.child
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, r, op);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        r: &iced::Renderer,
        cb: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        use mouse::Event as Mouse;
        let axis = self.axis(layout);
        let child = self.child.as_widget_mut();
        let t = &mut tree.children[0];
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Window(window::Event::Unfocused) => state.unfocused = true,
            Event::Window(window::Event::Focused) => state.unfocused = false,
            Event::Mouse(Mouse::CursorLeft) => state.outside = true,
            Event::Mouse(
                Mouse::CursorEntered | Mouse::CursorMoved { .. } | Mouse::ButtonPressed(_),
            ) => state.outside = false,
            _ => {}
        }
        let away = state.outside || state.unfocused;
        let pointer = cursor.position_over(layout.bounds()).filter(|_| !away);
        let hit = pointer.and_then(|p| axis.hit(p));
        if state.hover != hit {
            state.hover = hit;
            shell.request_redraw();
        }
        let press = matches!(
            event,
            Event::Mouse(Mouse::ButtonPressed(mouse::Button::Left))
        );
        let release = matches!(
            event,
            Event::Mouse(Mouse::ButtonReleased(mouse::Button::Left))
        );
        let cancel = matches!(
            event,
            Event::Window(window::Event::Unfocused)
                | Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                })
        );
        let now = match event {
            Event::Window(window::Event::RedrawRequested(t)) => *t,
            _ => iced::time::Instant::now(),
        };
        // Animate only the paint. Hit testing and direct drag positions
        // always use the full lanes, even on the very first hover frame.
        let near = pointer.filter(|&p| {
            (-reading_scroll::ZONE..resize::HANDLE_WIDTH + reading_scroll::ZONE)
                .contains(&axis.across(p))
        });
        let engaged = match &state.grab {
            Some(_) if cancel || release => hit,
            Some(Grab::Resize(_)) => Some(Hit::Resize),
            Some(Grab::Scroll { pane, .. }) => Some(Hit::Rail(*pane)),
            None => hit.or_else(|| near.map(|p| Hit::Rail(usize::from(axis.across(p) > 0.)))),
        };
        let direct = away || cancel || crate::ui::motion::reduced();
        state
            .visibility
            .tick(now, engaged.is_some(), direct, release, shell);
        for (pane, motion) in state.expansion.iter_mut().enumerate() {
            motion.tick(
                now,
                engaged == Some(Hit::Rail(pane)),
                direct,
                release,
                shell,
            );
        }
        state
            .handle
            .tick(now, engaged == Some(Hit::Resize), direct, release, shell);
        if (release || cancel)
            && let Some(grab) = state.grab.take()
        {
            if matches!(grab, Grab::Resize(_)) {
                shell.publish((self.resize)(resize::Drag::Ended));
            }
            if cancel {
                state.hover = None;
            }
            shell.capture_event();
            shell.request_redraw();
            return;
        }
        if press && hit.is_some() {
            state.pages = [None, None];
            child.operate(
                t,
                layout,
                r,
                &mut Pages {
                    axis,
                    found: &mut state.pages,
                    request: None,
                },
            );
        }
        if press
            && let Some(hit) = hit
            && let Some(p) = cursor.position()
        {
            shell.capture_event();
            if state.grab.is_some() {
                return;
            }
            match hit {
                Hit::Resize => {
                    state.grab = Some(Grab::Resize(if axis.vertical { p.x } else { p.y }));
                    shell.publish((self.resize)(resize::Drag::Started));
                }
                Hit::Rail(pane) => {
                    let Some((id, page)) = &state.pages[pane] else {
                        return;
                    };
                    let Some(thumb) = axis.thumb(*page) else {
                        return;
                    };
                    let at = axis.along(p) - thumb.start;
                    let offset = if (0. ..=thumb.size).contains(&at) {
                        at
                    } else {
                        thumb.size / 2.
                    };
                    static NEXT: AtomicU64 = AtomicU64::new(1);
                    state.grab = Some(Grab::Scroll {
                        pane,
                        id: id.clone(),
                        gesture: NEXT.fetch_add(1, Ordering::Relaxed),
                        offset,
                    });
                }
            }
        }
        if (press || matches!(event, Event::Mouse(Mouse::CursorMoved { .. })))
            && let Some(grab) = &state.grab
        {
            shell.capture_event();
            shell.request_redraw();
            let Some(p) = cursor.position() else { return };
            match grab {
                Grab::Resize(origin) => {
                    if !press {
                        let now = if axis.vertical { p.x } else { p.y };
                        shell.publish((self.resize)(resize::Drag::Moved(now - origin)));
                    }
                }
                Grab::Scroll {
                    pane,
                    id,
                    gesture,
                    offset,
                } => {
                    let Some(thumb) = state.pages[*pane]
                        .as_ref()
                        .and_then(|(_, page)| axis.thumb(*page))
                    else {
                        return;
                    };
                    let fraction = ((axis.along(p) - PAD - offset) / thumb.travel).clamp(0., 1.);
                    let mut pages = [None, None];
                    child.operate(
                        t,
                        layout,
                        r,
                        &mut Pages {
                            axis,
                            found: &mut pages,
                            request: Some((*pane, id, *gesture, fraction)),
                        },
                    );
                    if pages[*pane]
                        .as_ref()
                        .is_none_or(|(current, _)| current != id)
                    {
                        state.grab = None;
                    }
                    state.pages = pages;
                }
            }
            return;
        }
        // For surfaces without a common page model, measure the movement
        // actually consumed by this wheel event. Never echo zoom, resize,
        // programmatic restores, or direct divider drags into the other pane.
        let linked = self
            .link
            .filter(|_| matches!(event, Event::Mouse(Mouse::WheelScrolled { .. })));
        let mut before = [None, None];
        if linked.is_some() {
            child.operate(
                t,
                layout,
                r,
                &mut Pages {
                    axis,
                    found: &mut before,
                    request: None,
                },
            );
        }
        child.update(t, event, layout, cursor, r, cb, shell, viewport);
        if (linked.is_some() || engaged.is_some() || state.visibility.value > 0.)
            && matches!(
                event,
                Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_))
            )
        {
            state.pages = [None, None];
            child.operate(
                t,
                layout,
                r,
                &mut Pages {
                    axis,
                    found: &mut state.pages,
                    request: None,
                },
            );
            if let Some(link) = linked
                && let Some((pane, id, fraction)) = link.follower(&before, &state.pages)
            {
                let mut pages = [None, None];
                child.operate(
                    t,
                    layout,
                    r,
                    &mut Pages {
                        axis,
                        found: &mut pages,
                        request: Some((pane, id, 0, fraction)),
                    },
                );
                state.pages = pages;
                shell.request_redraw();
            }
        }
    }
    fn draw(
        &self,
        tree: &Tree,
        r: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.child
            .as_widget()
            .draw(&tree.children[0], r, theme, style, layout, cursor, viewport);
        let axis = self.axis(layout);
        let state = tree.state.downcast_ref::<State>();
        // The page images and clipped canvas each own a renderer layer.
        // Submit the rails in their own layer above both, including at zoom.
        let Some(clip) = axis
            .rect(-LANE, 0., resize::HANDLE_WIDTH + 2. * LANE, axis.length())
            .intersection(viewport)
        else {
            return;
        };
        r.with_layer(clip, |r| {
            let mut paint = |rect: Rectangle, color: Color, radius: f32| {
                r.fill_quad(
                    renderer::Quad {
                        bounds: rect,
                        border: iced::border::rounded(radius),
                        ..Default::default()
                    },
                    color,
                );
            };
            let mid = resize::HANDLE_WIDTH / 2.;
            paint(
                axis.rect(mid - 0.5, 0., 1., axis.length()),
                bar::hairline(theme),
                0.,
            );
            let opacity = state.visibility.value;
            if opacity <= 0. {
                return;
            }
            for (pane, entry) in state.pages.iter().enumerate() {
                let Some((_, page)) = entry else { continue };
                let Some(thumb) = axis.thumb(*page) else {
                    continue;
                };
                let t = state.expansion[pane].value;
                let width = Kind::Sidebar.width(t);
                let x = if pane == 0 {
                    -LANE / 2.
                } else {
                    resize::HANDLE_WIDTH + LANE / 2.
                } - width / 2.;
                let dragged = matches!(state.grab, Some(Grab::Scroll { pane: p, .. }) if p == pane);
                let rail = reading_scroll::rail(theme, Kind::Sidebar, t, dragged);
                let alpha = reading_scroll::thumb_alpha(theme, Kind::Sidebar, t, dragged);
                let color = crate::ui::blend(rail, bar::accent(theme), alpha);
                paint(
                    axis.rect(x, PAD, width, axis.length() - 2. * PAD),
                    rail.scale_alpha(opacity),
                    width / 2.,
                );
                paint(
                    axis.rect(x, thumb.start, width, thumb.size),
                    color.scale_alpha(opacity),
                    width / 2.,
                );
            }
            let h = 48_f32.min(axis.length());
            let width = 3. + state.handle.value;
            paint(
                axis.rect(mid - width / 2., (axis.length() - h) / 2., width, h),
                bar::ink(theme).scale_alpha(opacity * (0.65 + 0.35 * state.handle.value)),
                width / 2.,
            );
        });
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        r: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let axis = self.axis(layout);
        let hit = match state.grab {
            Some(Grab::Resize(_)) => Some(Hit::Resize),
            Some(Grab::Scroll { pane, .. }) => Some(Hit::Rail(pane)),
            None => cursor.position().and_then(|p| axis.hit(p)),
        };
        match hit {
            Some(Hit::Resize) if axis.vertical => mouse::Interaction::ResizingHorizontally,
            Some(Hit::Resize) => mouse::Interaction::ResizingVertically,
            Some(Hit::Rail(_)) if state.grab.is_some() => mouse::Interaction::Grabbing,
            Some(Hit::Rail(pane))
                if state.pages[pane]
                    .as_ref()
                    .is_some_and(|(_, page)| axis.thumb(*page).is_some()) =>
            {
                mouse::Interaction::Grab
            }
            _ => self.child.as_widget().mouse_interaction(
                &tree.children[0],
                layout,
                cursor,
                viewport,
                r,
            ),
        }
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        r: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.child
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, r, viewport, translation)
    }
}
