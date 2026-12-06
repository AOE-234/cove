//! Paint an expanding vertical thumb over the existing iced scroller. Its layout,
//! offsets, wheel handling, horizontal bar and scroll notifications stay with iced.
use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::time::{Duration, Instant};
use iced::widget::scrollable;
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector, window};

const ZONE: f32 = 14.;
const EXPAND: Duration = Duration::from_millis(150);
const HOLD: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Page,
    Menu,
    Sidebar,
}
impl Kind {
    fn margin(self) -> f32 {
        match self {
            Self::Page => 5.,
            Self::Menu => 3.,
            Self::Sidebar => 2.,
        }
    }
    fn hit_zone(self) -> f32 {
        match self {
            Self::Menu => 9.,
            Self::Page | Self::Sidebar => ZONE,
        }
    }
    fn rest(self) -> f32 {
        match self {
            Self::Page | Self::Menu => 3.,
            Self::Sidebar => 6.,
        }
    }
}

pub(super) fn transparent(style: &mut scrollable::Style) {
    style.vertical_rail.background = None;
    style.vertical_rail.border = Default::default();
    style.vertical_rail.scroller.background = Color::TRANSPARENT.into();
    style.vertical_rail.scroller.border = Default::default();
}

pub(super) fn decorate<'a, M: 'a>(child: impl Into<Element<'a, M>>, kind: Kind) -> Element<'a, M> {
    Element::new(ReadingScroll {
        child: child.into(),
        kind,
    })
}
struct ReadingScroll<'a, M> {
    child: Element<'a, M>,
    kind: Kind,
}

#[derive(Default)]
struct Offset(f32);
impl Operation for Offset {
    // Stop at this scrollable; its descendants can have their own offsets.
    fn traverse(&mut self, _: &mut dyn FnMut(&mut dyn Operation)) {}
    fn scrollable(
        &mut self,
        _: Option<&iced::widget::Id>,
        _: Rectangle,
        _: Rectangle,
        offset: Vector,
        _: &mut dyn operation::Scrollable,
    ) {
        self.0 = offset.y;
    }
}

#[derive(Default)]
struct Motion {
    value: f32,
    start: f32,
    wide: bool,
    since: Option<Instant>,
    leave: Option<Instant>,
}
impl Motion {
    fn advance(&mut self, now: Instant, engaged: bool) {
        let wanted = if engaged {
            self.leave = None;
            true
        } else if self.wide {
            now < *self.leave.get_or_insert(now + HOLD)
        } else {
            false
        };
        if wanted != self.wide {
            self.start = self.value;
            self.wide = wanted;
            self.since = Some(now);
            self.leave = None;
        }
        if let Some(since) = self.since {
            let t =
                (now.saturating_duration_since(since).as_secs_f32() / EXPAND.as_secs_f32()).min(1.);
            let target = if self.wide { 1. } else { 0. };
            self.value = target + (self.start - target) * (1. - t).powi(3);
            if t >= 1. {
                self.since = None;
            }
        }
    }
}

#[derive(Default)]
struct State {
    offset: f32,
    motion: Motion,
    grabbed: Option<f32>,
}

struct Rail {
    track: Rectangle,
    hit: Rectangle,
    native_x: f32,
    native: f32,
    thumb: f32,
    position: f32,
}
impl Rail {
    fn from_layout(layout: Layout<'_>, offset: f32, kind: Kind) -> Option<Self> {
        let bounds = layout.bounds();
        let content = layout.children().next()?.bounds();
        if content.height <= bounds.height || bounds.height <= 0. {
            return None;
        }
        // iced reserves the last eight points for the horizontal rail when visible.
        let height = bounds.height
            - if kind == Kind::Page && content.width > bounds.width {
                8.
            } else {
                0.
            };
        if height <= 0. {
            return None;
        }
        let natural = height * bounds.height / content.height;
        let native = natural.max(2.).min(height);
        let thumb = natural.max(32.).min(height);
        let fraction = (offset / (content.height - bounds.height)).clamp(0., 1.);
        let track = Rectangle {
            x: bounds.x + bounds.width - ZONE,
            y: bounds.y,
            width: ZONE,
            height,
        };
        let hit_width = kind.hit_zone();
        let hit = Rectangle {
            x: bounds.x + bounds.width - hit_width,
            y: bounds.y,
            width: hit_width,
            height,
        };
        let native_x = bounds.x + bounds.width - kind.margin() - kind.rest() / 2.;
        Some(Self {
            track,
            hit,
            native_x,
            native,
            thumb,
            position: track.y + (height - thumb) * fraction,
        })
    }
    /// Give iced the equivalent point on its native thumb. Pressing anywhere
    /// on the extended thumb grabs it in place, including in very long PDFs.
    fn native_cursor(&self, y: f32, grab: f32) -> Cursor {
        let travel = self.track.height - self.thumb;
        let fraction = if travel > 0. {
            (y - self.track.y - grab * self.thumb) / travel
        } else {
            0.
        };
        Cursor::Available(Point::new(
            self.native_x,
            self.track.y
                + self.native / 2.
                + fraction.clamp(0., 1.) * (self.track.height - self.native),
        ))
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for ReadingScroll<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }
    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.child.as_widget().size_hint()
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
        let child = self.child.as_widget_mut();
        child.operate(&mut tree.children[0], layout, r, op);
        let mut offset = Offset::default();
        child.operate(&mut tree.children[0], layout, r, &mut offset);
        tree.state.downcast_mut::<State>().offset = offset.0;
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
        let state = tree.state.downcast_mut::<State>();
        let now = match event {
            Event::Window(window::Event::RedrawRequested(t)) => *t,
            _ => Instant::now(),
        };
        let rail = Rail::from_layout(layout, state.offset, self.kind);
        let over = rail.as_ref().is_some_and(|g| cursor.is_over(g.hit));
        let mut input = cursor;
        if let Some(g) = &rail
            && let Some(p) = cursor.position()
        {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                    let within = (p.y - g.position) / g.thumb;
                    let grab = if (0. ..=1.).contains(&within) {
                        within
                    } else {
                        0.5
                    };
                    state.grabbed = Some(grab);
                    input = g.native_cursor(p.y, grab);
                }
                Event::Mouse(mouse::Event::CursorMoved { .. })
                    if let Some(grab) = state.grabbed =>
                {
                    input = g.native_cursor(p.y, grab);
                }
                _ => {}
            }
        }
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Window(window::Event::Unfocused)
        ) {
            state.grabbed = None;
        }
        let previous = state.motion.value;
        state.motion.advance(now, over || state.grabbed.is_some());
        if state.motion.since.is_some() || previous != state.motion.value {
            shell.request_redraw();
        }
        if let Some(deadline) = state.motion.leave {
            shell.request_redraw_at(deadline);
        }
        let child = self.child.as_widget_mut();
        child.update(
            &mut tree.children[0],
            event,
            layout,
            input,
            r,
            cb,
            shell,
            viewport,
        );
        let mut offset = Offset::default();
        child.operate(&mut tree.children[0], layout, r, &mut offset);
        state.offset = offset.0;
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
        let state = tree.state.downcast_ref::<State>();
        let Some(g) = Rail::from_layout(layout, state.offset, self.kind) else {
            return;
        };
        let Some(clip) = g.track.intersection(viewport) else {
            return;
        };
        if self.kind == Kind::Menu {
            menu_fades(r, theme, layout, state.offset, viewport);
        }
        let t = state.motion.value;
        let w = self.kind.rest() + (9. - self.kind.rest()) * t;
        let track = Rectangle {
            x: g.track.x + ZONE - self.kind.margin() - w,
            width: w,
            ..g.track
        };
        let quad = |bounds| renderer::Quad {
            bounds,
            border: iced::border::rounded(5),
            ..Default::default()
        };
        r.with_layer(clip, |r| {
            let ink = crate::ui::reading::ink(theme);
            if t > 0. {
                r.fill_quad(quad(track), ink.scale_alpha(0.06 * t));
            }
            let thumb = match self.kind {
                Kind::Page | Kind::Menu => {
                    crate::ui::reading::tone(theme, 0xc2c6ce, 0x4e525a).into()
                }
                Kind::Sidebar => {
                    crate::ui::style::scrollbar(
                        theme,
                        scrollable::Status::Active {
                            is_horizontal_scrollbar_disabled: true,
                            is_vertical_scrollbar_disabled: false,
                        },
                    )
                    .vertical_rail
                    .scroller
                    .background
                }
            };
            r.fill_quad(
                quad(Rectangle {
                    y: g.position,
                    height: g.thumb,
                    ..track
                }),
                thumb,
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
        self.child
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, r)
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

fn menu_fades(
    r: &mut iced::Renderer,
    theme: &Theme,
    layout: Layout<'_>,
    offset: f32,
    viewport: &Rectangle,
) {
    use crate::ui::{Icon, font, reading as bar};
    use iced::advanced::text::{self, Renderer as _};
    use iced::gradient::Linear;

    let bounds = layout.bounds();
    let Some(clip) = bounds.intersection(viewport) else {
        return;
    };
    let fill = bar::menu_fill(theme);
    let fade = |y, height, top, bottom| {
        (
            renderer::Quad {
                bounds: Rectangle {
                    y,
                    height,
                    ..bounds
                },
                ..Default::default()
            },
            Linear::new(iced::Radians::PI)
                .add_stop(0., top)
                .add_stop(1., bottom),
        )
    };
    r.with_layer(clip, |r| {
        if offset > 1. {
            let (quad, gradient) = fade(bounds.y, 16., fill, fill.scale_alpha(0.));
            r.fill_quad(quad, gradient);
        }
        if layout
            .children()
            .next()
            .is_some_and(|content| offset + bounds.height < content.bounds().height - 1.)
        {
            let bottom = bounds.y + bounds.height;
            let (quad, gradient) = fade(bottom - 28., 28., fill.scale_alpha(0.), fill);
            r.fill_quad(quad, gradient);
            r.fill_text(
                text::Text {
                    content: Icon::KeyboardArrowDown.codepoint().to_string(),
                    bounds: Size::new(24., 14.),
                    size: iced::Pixels(14.),
                    line_height: text::LineHeight::Absolute(iced::Pixels(14.)),
                    font: font::ICONS,
                    align_x: text::Alignment::Center,
                    align_y: iced::alignment::Vertical::Top,
                    shaping: text::Shaping::Advanced,
                    wrapping: text::Wrapping::None,
                },
                Point::new(bounds.center_x(), bottom - 17.),
                bar::paper_hint(theme),
                clip,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::widget::{scrollable, space};
    use iced::{Pixels, mouse::Event as MouseEvent};

    #[test]
    fn the_native_offset_stays_put_on_hover_and_the_extended_thumb_drags_without_jumping() {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        for kind in [Kind::Page, Kind::Sidebar] {
            let native = scrollable(space().width(180).height(4381. * 792.))
                .width(200)
                .height(300)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::default()
                        .width(kind.rest())
                        .scroller_width(kind.rest())
                        .margin(kind.margin()),
                ));
            let mut widget = ReadingScroll::<()> {
                child: native.into(),
                kind,
            };
            let mut tree = Tree::new(&widget as &dyn Widget<(), Theme, iced::Renderer>);
            let node = widget.layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200., 300.)),
            );
            let layout = Layout::new(&node);
            let bounds = layout.bounds();
            let send = |widget: &mut ReadingScroll<'_, ()>,
                        tree: &mut Tree,
                        event: Event,
                        cursor: Cursor| {
                widget.update(
                    tree,
                    &event,
                    layout,
                    cursor,
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut vec![]),
                    &bounds,
                );
                let state = tree.state.downcast_ref::<State>();
                (state.offset, state.motion.value)
            };
            let pos = Point::new(187., 27.);
            let edge = Cursor::Available(pos);
            let outside = Cursor::Available(Point::new(100., 27.));
            let now = Instant::now();
            let redraw = |t| Event::Window(window::Event::RedrawRequested(t));
            assert_eq!(send(&mut widget, &mut tree, redraw(now), edge), (0., 0.));
            let (offset, partial) = send(
                &mut widget,
                &mut tree,
                redraw(now + Duration::from_millis(75)),
                edge,
            );
            assert_eq!(offset, 0.);
            assert!(partial > 0.5 && partial < 1.);
            assert_eq!(
                send(&mut widget, &mut tree, redraw(now + EXPAND), edge),
                (0., 1.)
            );
            assert_eq!(Rail::from_layout(layout, 0., kind).unwrap().thumb, 32.);
            // The native thumb would be only two points high. Click its visible extension.
            assert_eq!(
                send(
                    &mut widget,
                    &mut tree,
                    Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left)),
                    edge
                )
                .0,
                0.
            );
            let (moved, _) = send(
                &mut widget,
                &mut tree,
                Event::Mouse(MouseEvent::CursorMoved {
                    position: Point::new(100., 100.),
                }),
                Cursor::Available(Point::new(100., 100.)),
            );
            assert!(moved > 0.);
            assert_eq!(
                send(
                    &mut widget,
                    &mut tree,
                    redraw(now + Duration::from_secs(2)),
                    outside
                ),
                (moved, 1.)
            );
            send(
                &mut widget,
                &mut tree,
                Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left)),
                outside,
            );
            let deadline = tree.state.downcast_ref::<State>().motion.leave.unwrap();
            assert_eq!(
                send(
                    &mut widget,
                    &mut tree,
                    redraw(deadline - Duration::from_millis(1)),
                    outside
                ),
                (moved, 1.)
            );
            send(&mut widget, &mut tree, redraw(deadline), outside);
            assert_eq!(
                send(&mut widget, &mut tree, redraw(deadline + EXPAND), outside),
                (moved, 0.)
            );
            assert_eq!(bounds, layout.bounds());
        }
    }
}
