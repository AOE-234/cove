//! Paint an expanding vertical thumb over the existing iced scroller. Its layout,
//! offsets, wheel handling, horizontal bar and scroll notifications stay with iced.
use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::mouse::{self, Cursor};
use iced::time::{Duration, Instant};
use iced::widget::scrollable;
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, Vector, window};

/// A pointer this close to the right edge widens a page or sidebar bar, at once.
pub(crate) const ZONE: f32 = 22.;
/// A press this close to the right edge takes hold of the bar. Farther in it
/// still reaches the page, so the wider `ZONE` takes no clicks from it.
pub(crate) const GRAB: f32 = 14.;
const EXPAND: Duration = Duration::from_millis(120);
const RETRACT: Duration = Duration::from_millis(120);
const HOLD: Duration = Duration::from_millis(90);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Page,
    Menu,
    Sidebar,
}
impl Kind {
    fn margin(self) -> f32 {
        match self {
            Self::Page | Self::Sidebar => 4.5,
            Self::Menu => 3.,
        }
    }
    fn hover_zone(self) -> f32 {
        match self {
            Self::Menu => 9.,
            Self::Page | Self::Sidebar => ZONE,
        }
    }
    fn grab_zone(self) -> f32 {
        self.hover_zone().min(GRAB)
    }
    pub(crate) fn width(self, t: f32) -> f32 {
        self.rest() + (self.wide() - self.rest()) * t.clamp(0., 1.)
    }
    fn rest(self) -> f32 {
        match self {
            Self::Page | Self::Sidebar => 3.5,
            Self::Menu => 3.,
        }
    }
    fn wide(self) -> f32 {
        match self {
            // The reader, wish #149: "i like the now without crowding the page and
            // then a for the bigger" -- rest stays 3.5, hovered grows to 9.
            Self::Page | Self::Sidebar => 9.,
            Self::Menu => 6.,
        }
    }
    fn inset(self) -> (f32, f32) {
        match self {
            Self::Page => (6., 12.),
            Self::Menu | Self::Sidebar => (6., 6.),
        }
    }
    pub(crate) fn native(self) -> scrollable::Scrollbar {
        scrollable::Scrollbar::default()
            .width(self.rest())
            .scroller_width(self.rest())
            .margin(self.margin())
    }
}

pub(crate) fn transparent(style: &mut scrollable::Style) {
    style.vertical_rail.background = None;
    style.vertical_rail.border = Default::default();
    style.vertical_rail.scroller.background = Color::TRANSPARENT.into();
    style.vertical_rail.scroller.border = Default::default();
}

pub(crate) fn page<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
) -> scrollable::Scrollable<'a, M> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(Kind::Page.native()))
        .style(|theme, status| {
            let mut st = crate::ui::style::scrollbar(theme, status);
            transparent(&mut st);
            st
        })
}

pub(crate) fn decorate<'a, M: 'a>(child: impl Into<Element<'a, M>>, kind: Kind) -> Element<'a, M> {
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
pub(crate) struct Motion {
    pub(crate) value: f32,
    start: f32,
    wide: bool,
    since: Option<Instant>,
    leave: Option<Instant>,
}
impl Motion {
    pub(crate) fn tick<M>(
        &mut self,
        now: Instant,
        engaged: bool,
        immediate: bool,
        released: bool,
        shell: &mut Shell<'_, M>,
    ) {
        let previous = self.value;
        self.advance(
            now,
            engaged,
            immediate,
            released,
            crate::ui::motion::reduced(),
        );
        if self.since.is_some() || previous != self.value {
            shell.request_redraw();
        } else if let Some(deadline) = self.leave {
            shell.request_redraw_at(deadline);
        }
    }

    fn advance(
        &mut self,
        now: Instant,
        engaged: bool,
        immediate: bool,
        hold_after_release: bool,
        reduced: bool,
    ) {
        let wanted = if engaged {
            self.leave = None;
            true
        } else if self.wide {
            if immediate {
                self.leave = None;
                false
            } else if let Some(deadline) = self.leave {
                now < deadline
            } else if self.value >= 1.0 || hold_after_release {
                let deadline = now + HOLD;
                self.leave = Some(deadline);
                now < deadline
            } else {
                false
            }
        } else {
            self.leave = None;
            false
        };
        if wanted != self.wide {
            self.wide = wanted;
            self.leave = None;
            if reduced {
                self.value = if self.wide { 1. } else { 0. };
                self.start = self.value;
                self.since = None;
            } else {
                self.start = self.value;
                self.since = Some(now);
            }
        }
        if let Some(since) = self.since {
            if reduced {
                self.value = if self.wide { 1. } else { 0. };
                self.since = None;
            } else {
                let duration = if self.wide { EXPAND } else { RETRACT };
                let t = (now.saturating_duration_since(since).as_secs_f32()
                    / duration.as_secs_f32())
                .min(1.);
                let target = if self.wide { 1. } else { 0. };
                self.value = target + (self.start - target) * (1. - t).powi(3);
                if t >= 1. {
                    self.since = None;
                }
            }
        }
    }
}

struct State {
    offset: f32,
    motion: Motion,
    grabbed: Option<f32>,
    focused: bool,
    pointer_left: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            offset: 0.0,
            motion: Motion::default(),
            grabbed: None,
            focused: true,
            pointer_left: false,
        }
    }
}

struct Rail {
    kind: Kind,
    native_track: Rectangle,
    visual: Rectangle,
    hover: Rectangle,
    grab: Rectangle,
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
        let (top_inset, bottom_inset) = kind.inset();
        let (vis_top, vis_height) = if height > top_inset + bottom_inset + 1. {
            (top_inset, height - top_inset - bottom_inset)
        } else {
            (0., height)
        };
        let natural_native = height * bounds.height / content.height;
        let native = natural_native.max(2.).min(height);
        let natural_visual = vis_height * bounds.height / content.height;
        let thumb = natural_visual.max(32.).min(vis_height);
        let fraction = (offset / (content.height - bounds.height)).clamp(0., 1.);
        let native_track = Rectangle {
            x: bounds.x + bounds.width - ZONE,
            y: bounds.y,
            width: ZONE,
            height,
        };
        let visual = Rectangle {
            x: native_track.x,
            y: bounds.y + vis_top,
            width: ZONE,
            height: vis_height,
        };
        let edge = |width| Rectangle {
            x: bounds.x + bounds.width - width,
            y: bounds.y,
            width,
            height,
        };
        let native_x = bounds.x + bounds.width - kind.margin() - kind.rest() / 2.;
        Some(Self {
            kind,
            native_track,
            visual,
            hover: edge(kind.hover_zone()),
            grab: edge(kind.grab_zone()),
            native_x,
            native,
            thumb,
            position: visual.y + (vis_height - thumb) * fraction,
        })
    }
    /// Pure visual geometry for `(track, thumb, corner_radius)` at expansion `t` in `[0, 1]`.
    fn geometry(&self, t: f32) -> (Rectangle, Rectangle, f32) {
        let w = self.kind.width(t);
        let track = Rectangle {
            x: self.visual.x + ZONE - self.kind.margin() - w,
            width: w,
            ..self.visual
        };
        let thumb = Rectangle {
            y: self.position,
            height: self.thumb,
            ..track
        };
        (track, thumb, w / 2.)
    }
    /// Give iced the equivalent point on its native thumb. Pressing anywhere
    /// on the extended thumb grabs it in place, including in very long PDFs.
    fn native_cursor(&self, y: f32, grab: f32) -> Cursor {
        let travel = self.visual.height - self.thumb;
        let fraction = if travel > 0. {
            (y - self.visual.y - grab * self.thumb) / travel
        } else {
            0.
        };
        Cursor::Available(Point::new(
            self.native_x,
            self.native_track.y
                + self.native / 2.
                + fraction.clamp(0., 1.) * (self.native_track.height - self.native),
        ))
    }
}

/// Wish #150, the reader: "also the scroll bar still doesnt have that nice warm look
/// like we said", after wish #146: "i liked the scroll bar once again
/// [screenshot] can we make it look like that and currently when expanded it
/// it dark and i want it a nice warm like this please". Measured from his
/// screenshot in light Cove: a faint warm rail #E3DFD7 on the #F5F2EC paper,
/// and a light warm coral thumb #B77663, the same whether the bar is slim or
/// widened. The rail is the window's chrome with 12% of its ink, at rest,
/// widened and while dragged alike, so pointing at the bar never darkens it.
/// Menus draw no rail at rest and 11% widened.
pub const RAIL_STRENGTH: f32 = 0.12;

/// How strongly the window's ink tints the rail behind a thumb.
pub fn rail_strength(kind: Kind, widened: f32, _dragged: bool) -> f32 {
    match kind {
        Kind::Page | Kind::Sidebar => RAIL_STRENGTH,
        Kind::Menu => 0.11 * widened,
    }
}

/// The rail's colour. A page or sidebar rail is solid: the window's chrome
/// tinted by `rail_strength`, so the thumb looks the same whether a white
/// page, a dark picture or the grey gutter lies under the bar. A menu rail
/// stays a see-through tint over the menu.
pub fn rail(theme: &Theme, kind: Kind, widened: f32, dragged: bool) -> Color {
    let scheme = crate::ui::Scheme::of(theme);
    let ink = crate::ui::reading::ink(theme);
    let strength = rail_strength(kind, widened, dragged);
    match kind {
        Kind::Page | Kind::Sidebar => crate::ui::blend(scheme.chrome, ink, strength),
        Kind::Menu => ink.scale_alpha(strength),
    }
}

/// The page and sidebar thumb's coral over its rail, the same at rest,
/// widened and dragged (wish #150: never darker or browner when pointed at).
/// In light mode it starts from 0.66, which on Cove's rail gives the reader's
/// measured #B77663; dark mode keeps its warm coral from 0.72. It takes the
/// first alpha whose thumb reaches WCAG 3:1 (the contrast that keeps a
/// control's shape readable) against the bare chrome and the reading surface
/// beside the bar, and in dark mode against white paper zoomed under it.
///
/// Against its own faint rail, the reader's light thumb measures 2.7:1, below the
/// 3:1 that wish #146 used to darken the widened thumb for. Reaching 3:1
/// there would need a darker, browner thumb (what he asked to undo) or a rail
/// about a third as strong (#EFEAE4, no longer his track), so his chosen look
/// wins and that ratio is reported, not raised.
pub fn rest_alpha(theme: &Theme) -> f32 {
    thumb_colors(theme).0
}

fn thumb_colors(theme: &Theme) -> (f32, Option<Color>) {
    type Key = (Color, Color, Color, Color, bool);
    type Cached = (Key, (f32, Option<Color>));
    thread_local! { static LAST: std::cell::Cell<Option<Cached>> = const { std::cell::Cell::new(None) }; }
    let scheme = crate::ui::Scheme::of(theme);
    let accent = crate::ui::reading::accent(theme);
    let under = rail(theme, Kind::Page, 0., false);
    let key = (
        accent,
        under,
        scheme.chrome,
        scheme.surface_container_low,
        scheme.dark,
    );
    if let Some((known, value)) = LAST.get()
        && known == key
    {
        return value;
    }
    let alpha = compute_alpha(theme);
    let outline = (scheme.dark
        && crate::ui::scheme::contrast_ratio(crate::ui::blend(under, accent, alpha), Color::WHITE)
            < 3.)
        .then_some(Color {
            a: 1.,
            ..scheme.chrome
        });
    LAST.set(Some((key, (alpha, outline))));
    (alpha, outline)
}

fn compute_alpha(theme: &Theme) -> f32 {
    use crate::ui::scheme::contrast_ratio;
    let scheme = crate::ui::Scheme::of(theme);
    let accent = crate::ui::reading::accent(theme);
    let under = rail(theme, Kind::Page, 0., false);
    let tries: &[f32] = if scheme.dark {
        &[0.72, 0.80, 0.88, 1.0]
    } else {
        &[0.66, 0.72, 0.80, 0.88, 1.0]
    };
    tries
        .iter()
        .copied()
        .find(|&alpha| {
            let thumb = crate::ui::blend(under, accent, alpha);
            contrast_ratio(thumb, scheme.chrome) >= 3.0
                && contrast_ratio(thumb, scheme.surface_container_low) >= 3.0
                && (!scheme.dark || contrast_ratio(thumb, Color::WHITE) >= 3.0)
        })
        .unwrap_or(1.0)
}

/// The widened (hovered or dragged) thumb's alpha: the resting one, so the
/// bar only grows and keeps its colour (wish #150).
pub fn wide_alpha(theme: &Theme) -> f32 {
    rest_alpha(theme)
}

/// The thumb's alpha over its rail at widening `t` in `[0, 1]`.
pub fn thumb_alpha(theme: &Theme, kind: Kind, widened: f32, dragged: bool) -> f32 {
    let t = if dragged { 1. } else { widened.clamp(0., 1.) };
    match kind {
        Kind::Page | Kind::Sidebar => rest_alpha(theme),
        // Menus keep their own slim bar: a light coral thumb at rest that
        // turns full coral when widened (wish #136).
        Kind::Menu => {
            let rest = if crate::ui::Scheme::of(theme).dark {
                0.60
            } else {
                0.55
            };
            rest + (1. - rest) * t
        }
    }
}

/// Width of the dark-mode outline around a widened page or sidebar thumb:
/// one physical pixel on the reader's 2× (Retina) screens.
pub const OUTLINE: f32 = 0.5;

/// A dark-mode outline in the window's chrome colour, drawn only if the warm
/// widened thumb could not reach 3:1 against white paper on its own. With the
/// solid rail and `wide_alpha` that never happens in Cove, System or the
/// custom colours the tests try, so no outline is drawn; this stays as a
/// safety net for an unusual custom colour.
pub fn thumb_outline(theme: &Theme, kind: Kind, widened: f32, dragged: bool) -> Option<Color> {
    let scheme = crate::ui::Scheme::of(theme);
    if !scheme.dark || kind == Kind::Menu || !(widened > 0. || dragged) {
        return None;
    }
    thumb_colors(theme).1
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
        let mut immediate = false;
        match event {
            Event::Window(window::Event::Unfocused) => {
                state.focused = false;
                state.grabbed = None;
                immediate = true;
            }
            Event::Window(window::Event::Focused) => {
                state.focused = true;
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.pointer_left = true;
                immediate = true;
            }
            Event::Mouse(
                mouse::Event::CursorEntered
                | mouse::Event::CursorMoved { .. }
                | mouse::Event::ButtonPressed(_),
            ) => {
                state.pointer_left = false;
            }
            _ => {}
        }
        let listening = state.focused && !state.pointer_left;
        let over = listening && rail.as_ref().is_some_and(|g| cursor.is_over(g.hover));
        let mut input = cursor;
        if let Some(g) = &rail
            && let Some(p) = cursor.position()
        {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    if listening && cursor.is_over(g.grab) =>
                {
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
        let mut released_drag = false;
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        ) {
            released_drag = state.grabbed.take().is_some();
        }
        let engaged = state.grabbed.is_some() || over;
        state.motion.tick(
            now,
            engaged,
            immediate || !state.focused || state.pointer_left,
            released_drag,
            shell,
        );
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
        if state.grabbed.is_some()
            || released_drag
            || matches!(
                event,
                Event::Mouse(mouse::Event::WheelScrolled { .. } | mouse::Event::ButtonPressed(_))
                    | Event::Touch(_)
                    | Event::Window(window::Event::RedrawRequested(_))
            )
        {
            let mut offset = Offset::default();
            child.operate(&mut tree.children[0], layout, r, &mut offset);
            state.offset = offset.0;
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
        let state = tree.state.downcast_ref::<State>();
        let Some(g) = Rail::from_layout(layout, state.offset, self.kind) else {
            return;
        };
        let Some(clip) = g.native_track.intersection(viewport) else {
            return;
        };
        if self.kind == Kind::Menu {
            menu_fades(r, theme, layout, state.offset, viewport);
        }
        let t = state.motion.value;
        let (track, thumb_rect, radius) = g.geometry(t);
        let quad = |bounds| renderer::Quad {
            bounds,
            border: iced::border::rounded(radius),
            ..Default::default()
        };
        r.with_layer(clip, |r| {
            let dragged = state.grabbed.is_some();
            let under = rail(theme, self.kind, t, dragged);
            if under.a > 0. {
                r.fill_quad(quad(track), under);
            }
            let accent = crate::ui::reading::accent(theme);
            let alpha = thumb_alpha(theme, self.kind, t, dragged);
            // Page and sidebar thumbs are the coral blended onto their solid
            // rail, so what shows is exactly the measured colour.
            let thumb: iced::Background = match self.kind {
                Kind::Page | Kind::Sidebar => crate::ui::blend(under, accent, alpha).into(),
                Kind::Menu => accent.scale_alpha(alpha).into(),
            };
            let mut thumb_quad = quad(thumb_rect);
            if let Some(color) = thumb_outline(theme, self.kind, t, state.grabbed.is_some()) {
                // iced draws a quad's border inside its bounds, so the
                // outline stays within the thumb's rounded shape.
                thumb_quad.border = iced::Border {
                    color,
                    width: OUTLINE,
                    radius: radius.into(),
                };
            }
            r.fill_quad(thumb_quad, thumb);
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

    fn test_renderer() -> iced::Renderer {
        iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap()
    }

    #[test]
    fn shared_rail_motion_fades_continuously_and_reduces_to_one_step() {
        let mut motion = Motion::default();
        let start = Instant::now();
        let mut frame = |ms, over, reduced| {
            motion.advance(
                start + Duration::from_millis(ms),
                over,
                reduced,
                false,
                reduced,
            );
            motion.value
        };
        assert_eq!(frame(0, true, false), 0.);
        let a = frame(8, true, false);
        let b = frame(16, true, false);
        assert!(0. < a && a < b && b < 1.);
        assert_eq!(frame(16, false, false), b);
        assert!(frame(32, false, false) < b);
        assert_eq!(frame(160, false, false), 0.);
        assert_eq!(frame(168, true, true), 1.);
        assert_eq!(frame(176, false, true), 0.);
    }

    /// Wish 154: PDF pages centre against the page bar's resting track, so
    /// the room they leave must match where that track really sits.
    #[test]
    fn pdf_pages_leave_room_for_the_resting_track() {
        assert_eq!(
            Kind::Page.margin() + Kind::Page.rest(),
            crate::pdf::layout::BAR_RESERVE
        );
    }

    #[test]
    fn the_native_offset_stays_put_on_hover_and_the_extended_thumb_drags_without_jumping() {
        let renderer = test_renderer();
        for kind in [Kind::Page, Kind::Sidebar] {
            let native = scrollable(space().width(180).height(4381. * 792.))
                .width(200)
                .height(300)
                .direction(scrollable::Direction::Vertical(kind.native()));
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

            // Widening starts the moment the pointer is in the zone and eases
            // over EXPAND (Wish #136: no wait).
            assert_eq!(send(&mut widget, &mut tree, redraw(now), edge), (0., 0.));
            let (offset, partial) = send(
                &mut widget,
                &mut tree,
                redraw(now + Duration::from_millis(60)),
                edge,
            );
            assert_eq!(offset, 0.);
            assert!(partial > 0.5 && partial < 1., "partial={partial}");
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
                send(&mut widget, &mut tree, redraw(deadline + RETRACT), outside),
                (moved, 0.)
            );
            // Regression check: losing focus while pointer remains parked on the
            // right rail must retract all the way to 0 across subsequent redraws
            // and never snap back to 1.0 until focus returns.
            let t_hover = deadline + RETRACT + Duration::from_millis(50);
            send(&mut widget, &mut tree, redraw(t_hover), edge);
            assert_eq!(
                send(&mut widget, &mut tree, redraw(t_hover + EXPAND), edge).1,
                1.
            );
            let t_unfocus = t_hover + EXPAND + Duration::from_millis(20);
            send(
                &mut widget,
                &mut tree,
                Event::Window(window::Event::Unfocused),
                edge,
            );
            let mid_retract = send(
                &mut widget,
                &mut tree,
                redraw(t_unfocus + Duration::from_millis(16)),
                edge,
            )
            .1;
            assert!(
                mid_retract < 1.0,
                "redraw 16 ms after Unfocused must keep retracting, not re-hover: {mid_retract}"
            );
            assert_eq!(
                send(
                    &mut widget,
                    &mut tree,
                    redraw(t_unfocus + RETRACT + Duration::from_millis(20)),
                    edge
                )
                .1,
                0.,
                "scrollbar must finish retracting to rest width while unfocused"
            );
            // Focus returning with pointer still on edge expands smoothly again.
            send(
                &mut widget,
                &mut tree,
                Event::Window(window::Event::Focused),
                edge,
            );
            let t_refocus = t_unfocus + RETRACT + Duration::from_millis(40);
            send(&mut widget, &mut tree, redraw(t_refocus), edge);
            assert_eq!(
                send(&mut widget, &mut tree, redraw(t_refocus + EXPAND), edge).1,
                1.
            );
            assert_eq!(bounds, layout.bounds());
        }
    }

    #[test]
    fn wish_132_brush_partial_leave_cursor_left_geometry_and_drag_extents() {
        let renderer = test_renderer();
        let native = scrollable(space().width(180).height(3000.))
            .width(200)
            .height(300)
            .direction(scrollable::Direction::Vertical(Kind::Page.native()));
        let mut widget = ReadingScroll::<()> {
            child: native.into(),
            kind: Kind::Page,
        };
        let mut tree = Tree::new(&widget as &dyn Widget<(), Theme, iced::Renderer>);
        let node = widget.layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(200., 300.)),
        );
        let layout = Layout::new(&node);
        let bounds = layout.bounds();
        let edge = Cursor::Available(Point::new(193., 80.));
        let outside = Cursor::Available(Point::new(100., 80.));
        let redraw = |t| Event::Window(window::Event::RedrawRequested(t));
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
            (state.offset, state.motion.value, state.motion.leave)
        };

        // (a) A 40 ms brush past the zone widens a little, then retracts with
        // no hold.
        let t0 = Instant::now();
        assert_eq!(send(&mut widget, &mut tree, redraw(t0), edge).1, 0.);
        let brushed = send(
            &mut widget,
            &mut tree,
            redraw(t0 + Duration::from_millis(40)),
            edge,
        )
        .1;
        assert!(brushed > 0. && brushed < 1., "brushed={brushed}");
        let gone = t0 + Duration::from_millis(41);
        assert_eq!(send(&mut widget, &mut tree, redraw(gone), outside).2, None);
        assert_eq!(
            send(&mut widget, &mut tree, redraw(gone + RETRACT), outside),
            (0., 0., None)
        );

        // (b) Leaving at 80 ms dwell (mid-expansion): retracts immediately with no hold
        // and reaches 0 by +RETRACT.
        let t1 = t0 + Duration::from_millis(200);
        send(&mut widget, &mut tree, redraw(t1), edge);
        let (_, partial, _) = send(
            &mut widget,
            &mut tree,
            redraw(t1 + Duration::from_millis(80)),
            edge,
        );
        assert!(partial > 0. && partial < 1., "partial={partial}");
        let leave_at = t1 + Duration::from_millis(80);
        let (_, _, leave_deadline) = send(&mut widget, &mut tree, redraw(leave_at), outside);
        assert!(
            leave_deadline.is_none(),
            "incomplete expansion must retract immediately with no hold"
        );
        assert_eq!(
            send(&mut widget, &mut tree, redraw(leave_at + RETRACT), outside).1,
            0.
        );

        // (c) CursorLeft while fully wide: retracts to 0 by +RETRACT with no hold.
        let t2 = leave_at + RETRACT + Duration::from_millis(50);
        send(&mut widget, &mut tree, redraw(t2), edge);
        assert_eq!(
            send(&mut widget, &mut tree, redraw(t2 + EXPAND), edge).1,
            1.
        );
        let left_at = t2 + EXPAND + Duration::from_millis(10);
        send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::CursorLeft),
            edge,
        );
        // Immediately drive retraction from `left_at` (actual Instant::now() inside CursorLeft
        // is <= left_at + small delta; advance generously by RETRACT + 50ms from now).
        let after_left = Instant::now() + RETRACT + Duration::from_millis(50);
        assert!(
            tree.state.downcast_ref::<State>().motion.leave.is_none(),
            "CursorLeft must bypass HOLD"
        );
        assert_eq!(send(&mut widget, &mut tree, redraw(after_left), edge).1, 0.);
        let _ = left_at;

        // (d) Pure geometry: top at bounds.y + 6 at offset 0, bottom at bounds.y + h - 12 at max,
        // and corner radius is w / 2 at every expansion fraction.
        let rail_top = Rail::from_layout(layout, 0., Kind::Page).unwrap();
        let (track0, thumb0, rad0) = rail_top.geometry(0.);
        assert!((track0.y - (bounds.y + 6.)).abs() < 1e-3);
        assert!((thumb0.y - (bounds.y + 6.)).abs() < 1e-3);
        assert!((track0.width - 3.5).abs() < 1e-3);
        assert!((rad0 - 1.75).abs() < 1e-3);
        assert!((track0.x + track0.width - (bounds.x + bounds.width - 4.5)).abs() < 1e-3);
        let (track1, _, rad1) = rail_top.geometry(1.);
        assert!((track1.width - 9.).abs() < 1e-3);
        assert!((rad1 - 4.5).abs() < 1e-3);
        assert!((track1.x + track1.width - (bounds.x + bounds.width - 4.5)).abs() < 1e-3);

        let max_offset = 3000. - 300.;
        let rail_bot = Rail::from_layout(layout, max_offset, Kind::Page).unwrap();
        let (_, thumb_bot, _) = rail_bot.geometry(0.);
        assert!(
            ((thumb_bot.y + thumb_bot.height) - (bounds.y + bounds.height - 12.)).abs() < 1e-3,
            "bottom {} vs {}",
            thumb_bot.y + thumb_bot.height,
            bounds.y + bounds.height - 12.
        );

        // (e) Dragging to the visible top gives offset 0; dragging to the visible bottom gives max.
        let drag_x = 193.;
        let top_grab = Point::new(drag_x, thumb0.y + thumb0.height * 0.5);
        send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::CursorEntered),
            Cursor::Available(top_grab),
        );
        send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left)),
            Cursor::Available(top_grab),
        );
        let bot_y = bounds.y + bounds.height - 12. - thumb0.height * 0.5;
        let (at_bottom, _, _) = send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::CursorMoved {
                position: Point::new(drag_x, bot_y),
            }),
            Cursor::Available(Point::new(drag_x, bot_y)),
        );
        assert!(
            (at_bottom - max_offset).abs() < 1.0,
            "drag to visible bottom must reach max offset {max_offset}, got {at_bottom}"
        );
        let (back_top, _, _) = send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::CursorMoved {
                position: top_grab,
            }),
            Cursor::Available(top_grab),
        );
        assert!(
            back_top.abs() < 1.0,
            "drag back to visible top must reach offset 0, got {back_top}"
        );
        send(
            &mut widget,
            &mut tree,
            Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left)),
            Cursor::Available(top_grab),
        );
    }

    #[test]
    fn wish_136_the_pointer_widens_the_bar_from_22_points_and_presses_there_reach_the_page() {
        use iced::widget::mouse_area;
        let renderer = test_renderer();
        // (kind, widens at this distance from the edge, not at this one)
        for (kind, near, far) in [
            (Kind::Page, 21.5, 23.),
            (Kind::Sidebar, 21.5, 23.),
            (Kind::Menu, 8.5, 10.),
        ] {
            let content = mouse_area(space().width(Length::Fill).height(3000.)).on_press("page");
            let native = scrollable(content)
                .width(200)
                .height(300)
                .direction(scrollable::Direction::Vertical(kind.native()));
            let mut widget = ReadingScroll::<&str> {
                child: native.into(),
                kind,
            };
            let mut tree = Tree::new(&widget as &dyn Widget<&str, Theme, iced::Renderer>);
            let node = widget.layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, Size::new(200., 300.)),
            );
            let layout = Layout::new(&node);
            let bounds = layout.bounds();
            let mut send = |event: Event, from_edge: f32| {
                let mut messages = Vec::new();
                widget.update(
                    &mut tree,
                    &event,
                    layout,
                    Cursor::Available(Point::new(bounds.width - from_edge, 150.)),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &bounds,
                );
                let state = tree.state.downcast_ref::<State>();
                (
                    state.motion.value,
                    state.grabbed.is_some(),
                    state.offset,
                    messages,
                )
            };
            let redraw = |t| Event::Window(window::Event::RedrawRequested(t));
            let press = Event::Mouse(MouseEvent::ButtonPressed(mouse::Button::Left));
            let release = Event::Mouse(MouseEvent::ButtonReleased(mouse::Button::Left));

            let t0 = Instant::now();
            send(redraw(t0), far);
            assert_eq!(send(redraw(t0 + EXPAND), far).0, 0., "{far} must not widen");
            let t1 = t0 + EXPAND + Duration::from_millis(20);
            send(redraw(t1), near);
            let first_frame = send(redraw(t1 + Duration::from_millis(8)), near).0;
            assert!(first_frame > 0., "{near} must widen on the next frame");
            assert_eq!(send(redraw(t1 + EXPAND), near).0, 1.);

            if kind == Kind::Menu {
                continue;
            }
            // Widened or not, a press farther in than the old 14 points is the
            // page's: it neither takes hold of the bar nor scrolls.
            for from_edge in [21.5, 18., 14.5] {
                let (_, grabbed, offset, messages) = send(press.clone(), from_edge);
                assert!(
                    !grabbed && offset == 0.,
                    "{from_edge}: the bar took the press"
                );
                assert_eq!(messages, ["page"], "{from_edge}");
                send(release.clone(), from_edge);
            }
            // On the drawn rail and out to the edge, the bar takes it as before.
            let rail = Rail::from_layout(layout, 0., kind).unwrap();
            assert!(
                rail.geometry(1.).0.x >= rail.grab.x,
                "the rail is grabbable"
            );
            for from_edge in [13.5, 7., 1.] {
                let (_, grabbed, offset, messages) = send(press.clone(), from_edge);
                assert!(
                    grabbed && offset > 0.,
                    "{from_edge}: grabbed={grabbed} {offset}"
                );
                assert!(messages.is_empty(), "{from_edge}: {messages:?}");
                send(release.clone(), from_edge);
            }
        }
    }

    /// Wish #149, the reader: "i like the now without crowding the page and then a
    /// for the bigger". He picked, from real-size pictures, today's resting
    /// bar ("now") and the 9-point hovered bar ("a for the bigger"). This pins
    /// both widths, the margin from the window edge, and the hover and grab
    /// zones.
    ///
    /// Wish #150, the reader: "also the scroll bar still doesnt have that nice warm
    /// look like we said" and "currently when expanded it it dark and i want
    /// it a nice warm like this please". The colours are pinned to his
    /// screenshot: in light Cove a #B77663 thumb on a #E3DFD7 rail, measured
    /// here as #B77762 on #E3DFD8, the same at rest and widened. Dark Cove
    /// keeps its warm coral, also unchanged when widened. Against its own
    /// rail his light thumb is 2.72:1; against the paper beside the bar it is
    /// 3.24:1.
    #[test]
    fn wish_149_pins_the_resting_bar_and_the_9_point_hovered_bar() {
        for kind in [Kind::Page, Kind::Sidebar] {
            assert_eq!(kind.rest(), 3.5, "rest stays as it is now");
            assert_eq!(kind.wide(), 9., "hovered grows to 9 pt");
            assert_eq!(kind.margin(), 4.5, "margin from the window edge");
            assert_eq!(kind.hover_zone(), 22.);
            assert_eq!(kind.grab_zone(), 14.);
        }
        assert_eq!(
            (Kind::Menu.rest(), Kind::Menu.wide()),
            (3., 6.),
            "menus keep their own slim bar"
        );
        // The widest bar still sits inside the grab zone, so every point of it
        // takes a press.
        assert!(Kind::Page.margin() + Kind::Page.wide() <= Kind::Page.grab_zone());

        let rgba = |c: Color| c.into_rgba8();
        let mut seen = Vec::new();
        for dark in [false, true] {
            let theme =
                crate::ui::scheme::theme("Cove".into(), crate::ui::scheme::COVE_SEED, dark, true);
            let accent = crate::ui::reading::accent(&theme);
            for kind in [Kind::Page, Kind::Sidebar] {
                let rest_rail = rail(&theme, kind, 0., false);
                let wide_rail = rail(&theme, kind, 1., false);
                let rest_thumb =
                    crate::ui::blend(rest_rail, accent, thumb_alpha(&theme, kind, 0., false));
                let wide_thumb =
                    crate::ui::blend(wide_rail, accent, thumb_alpha(&theme, kind, 1., false));
                seen.push((
                    dark,
                    rgba(rest_rail),
                    rgba(rest_thumb),
                    rgba(wide_rail),
                    rgba(wide_thumb),
                ));
            }
        }
        assert_eq!(seen, PINNED_149);
        // The reader's screenshot, light mode: within one step of each channel.
        let hex_rgb = |hex: u32| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8];
        for (pinned, measured) in [(seen[0].1, hex_rgb(0xE3DFD7)), (seen[0].2, hex_rgb(0xB77663))] {
            assert!(
                (0..3).all(|c| pinned[c].abs_diff(measured[c]) <= 1),
                "{pinned:?} is not the measured {measured:?}"
            );
        }
        for (_, rest_rail, rest_thumb, wide_rail, wide_thumb) in seen {
            assert_eq!(rest_rail, wide_rail, "pointing at the bar keeps its rail");
            assert_eq!(rest_thumb, wide_thumb, "pointing at the bar keeps its thumb");
        }
    }

    // (dark, resting rail, resting thumb, hovered rail, hovered thumb) for
    // the page bar, then the sidebar bar, in light and dark Cove.
    type ThumbSample = (bool, [u8; 4], [u8; 4], [u8; 4], [u8; 4]);
    #[rustfmt::skip]
    const PINNED_149: [ThumbSample; 4] = [
        (false, [227, 223, 216, 255], [183, 119, 98, 255], [227, 223, 216, 255], [183, 119, 98, 255]),
        (false, [227, 223, 216, 255], [183, 119, 98, 255], [227, 223, 216, 255], [183, 119, 98, 255]),
        (true, [55, 51, 49, 255], [190, 115, 93, 255], [55, 51, 49, 255], [190, 115, 93, 255]),
        (true, [55, 51, 49, 255], [190, 115, 93, 255], [55, 51, 49, 255], [190, 115, 93, 255]),
    ];
}
