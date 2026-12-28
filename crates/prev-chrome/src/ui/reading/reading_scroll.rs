//! Paint an expanding vertical thumb over the existing iced scroller. Its layout,
//! offsets, wheel handling, horizontal bar and scroll notifications stay with iced;
//! [`style`] gives that horizontal bar the same warm colours.

mod geometry;
mod widget;

use iced::advanced::widget::{Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, renderer};
use iced::mouse::{self, Cursor};
use iced::time::{Duration, Instant};
use iced::widget::scrollable;
use iced::{Color, Element, Event, Point, Rectangle, Size, Theme, Vector, window};

use crate::ui::motion::Glide;

/// A pointer this close to the right edge widens a page or sidebar bar, at once.
pub(crate) const ZONE: f32 = 22.;
/// A press this close to the right edge takes hold of the bar. Farther in it
/// still reaches the page, so the wider `ZONE` takes no clicks from it.
pub const GRAB: f32 = 14.;
const WIDEN: Duration = Duration::from_millis(120);
const HOLD: Duration = Duration::from_millis(90);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Page,
    Menu,
    Sidebar,
}

pub fn transparent(style: &mut scrollable::Style) {
    style.vertical_rail.background = None;
    style.vertical_rail.border = Default::default();
    style.vertical_rail.scroller.background = Color::TRANSPARENT.into();
    style.vertical_rail.scroller.border = Default::default();
}

/// The scroller's own style, leaving its vertical bar to [`decorate`]. Its
/// sideways bar (a zoomed page, a wide code block or table) is iced's own,
/// painted like a page bar at rest: the coral thumb on the faint warm rail,
/// unchanged when pointed at or dragged.
pub fn style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = crate::ui::style::scrollbar(theme, status);
    transparent(&mut style);
    let under = rail(theme, Kind::Page, 0., false);
    let thumb = crate::ui::blend(under, crate::ui::reading::accent(theme), rest_alpha(theme));
    let round = iced::border::rounded(crate::ui::shape::FULL);
    style.horizontal_rail = scrollable::Rail {
        background: Some(under.into()),
        border: round,
        scroller: scrollable::Scroller {
            background: thumb.into(),
            border: round,
        },
    };
    style
}

#[allow(
    clippy::disallowed_methods,
    reason = "Cove's page and panel scroll bars"
)]
pub fn styled<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content).style(style)
}

/// A vertical scroller for [`decorate`] to draw the bar of.
pub fn scroll<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    kind: Kind,
) -> scrollable::Scrollable<'a, M> {
    styled(content).direction(scrollable::Direction::Vertical(kind.native()))
}

pub fn decorate<'a, M: 'a>(child: impl Into<Element<'a, M>>, kind: Kind) -> Element<'a, M> {
    Element::new(ReadingScroll {
        child: child.into(),
        kind,
        bar: true,
        fades: (kind == Kind::Menu).then_some(crate::ui::reading::menu_fill),
        covered: kind == Kind::Page && COVERED.get(),
    })
}

/// A list in a dialog, fading out where it goes on past an edge, as menus
/// do. It draws the list's bar only when `bar` says so; otherwise iced does.
pub fn on_dialog<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    kind: Kind,
    bar: bool,
) -> Element<'a, M> {
    Element::new(ReadingScroll {
        child: child.into(),
        kind,
        bar,
        fades: Some(|theme| crate::ui::Scheme::of(theme).chrome),
        covered: false,
    })
}

thread_local! {
    static COVERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Builds a window whose page bar is out of sight while a menu hangs from
/// the right end of its toolbar, where the two would touch.
pub(super) fn with_page_bar_covered<R>(covered: bool, build: impl FnOnce() -> R) -> R {
    let before = COVERED.replace(covered);
    let built = build();
    COVERED.set(before);
    built
}

struct ReadingScroll<'a, M> {
    child: Element<'a, M>,
    kind: Kind,
    bar: bool,
    /// The surface that rows past the top and bottom edges fade into.
    fades: Option<fn(&Theme) -> Color>,
    covered: bool,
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
pub struct Motion {
    pub value: f32,
    start: f32,
    wide: bool,
    since: Option<Instant>,
    leave: Option<Instant>,
}
impl Motion {
    pub fn tick<M>(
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
            self.start = self.value;
            self.since = Some(now);
        }
        if let Some(since) = self.since {
            let target = f32::from(self.wide);
            let t = crate::ui::motion::eased(since, now, WIDEN.as_secs_f32());
            if reduced || t >= 1. {
                self.value = target;
                self.since = None;
            } else {
                self.value = crate::ui::mix(self.start, target, t);
            }
        }
    }
}

struct State {
    offset: f32,
    motion: Motion,
    /// How much of the bar shows: none under a menu.
    shown: Glide,
    grabbed: Option<f32>,
    pointer_left: bool,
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

/// The scroll bar keeps one warm look, slim or widened. Measured from a
/// reference screenshot in light Cove: a faint warm rail #E3DFD7 on the #F5F2EC paper,
/// and a light warm coral thumb #B77663, the same whether the bar is slim or
/// widened. The rail is the window's chrome with 12% of its ink, at rest,
/// widened and while dragged alike, so pointing at the bar never darkens it.
/// Menus draw no rail at rest and 11% widened.
const RAIL_STRENGTH: f32 = 0.12;

/// The rail's colour. A page or sidebar rail is solid: the window's chrome
/// tinted by `RAIL_STRENGTH`, so the thumb looks the same whether a white
/// page, a dark picture or the grey gutter lies under the bar. A menu rail
/// stays a see-through tint over the menu.
pub fn rail(theme: &Theme, kind: Kind, widened: f32, _dragged: bool) -> Color {
    let ink = crate::ui::reading::ink(theme);
    match kind {
        Kind::Page | Kind::Sidebar => {
            crate::ui::blend(crate::ui::Scheme::of(theme).chrome, ink, RAIL_STRENGTH)
        }
        Kind::Menu => ink.scale_alpha(0.11 * widened),
    }
}

/// The page and sidebar thumb's coral over its rail, the same at rest,
/// widened and dragged (never darker or browner when pointed at).
/// In light mode it starts from 0.66, which on Cove's rail gives the
/// measured #B77663; dark mode keeps its warm coral from 0.72. It takes the
/// first alpha whose thumb reaches WCAG 3:1 (the contrast that keeps a
/// control's shape readable) against the bare chrome and the reading surface
/// beside the bar, and in dark mode against white paper zoomed under it.
///
/// Against its own faint rail the light thumb measures 2.7:1, by choice: see
/// docs/decisions/0006-scroll-thumb-contrast-tradeoff.md.
fn rest_alpha(theme: &Theme) -> f32 {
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

/// The thumb's alpha over its rail at widening `t` in `[0, 1]`.
pub fn thumb_alpha(theme: &Theme, kind: Kind, widened: f32, dragged: bool) -> f32 {
    let t = if dragged { 1. } else { widened.clamp(0., 1.) };
    match kind {
        Kind::Page | Kind::Sidebar => rest_alpha(theme),
        // Menus keep their own slim bar: a light coral thumb at rest that
        // turns full coral when widened.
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
/// one physical pixel on 2× (Retina) screens.
pub const OUTLINE: f32 = 0.5;

/// A dark-mode outline in the window's chrome colour, drawn only if the warm
/// widened thumb could not reach 3:1 against white paper on its own. With the
/// solid rail and one alpha that never happens in Cove, System or the
/// custom colours the tests try, so no outline is drawn; this stays as a
/// safety net for an unusual custom colour.
pub fn thumb_outline(theme: &Theme, kind: Kind, widened: f32, dragged: bool) -> Option<Color> {
    let scheme = crate::ui::Scheme::of(theme);
    if !scheme.dark || kind == Kind::Menu || !(widened > 0. || dragged) {
        return None;
    }
    thumb_colors(theme).1
}

#[cfg(test)]
mod tests;
