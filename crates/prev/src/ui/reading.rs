//! The paper colours and Retina artwork from the locked Mac reading bar.
pub mod cascade;
pub mod controls;
pub mod split;
pub(crate) mod document;
pub use document::{ASSISTANT_SYMBOL, ContextRow, context_menu};
pub mod open_menu;
pub(crate) mod popover;
#[cfg(target_os = "macos")]
pub(crate) mod symbols_macos;
pub mod pill;
pub mod shade;
pub mod switch;
mod tile;
use std::cell::RefCell;
use std::collections::HashMap;
use tile::Tile;

use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::widget::{button, container, image::Handle, text, text_input, tooltip};
use iced::{Center, Color, Element, Length, Rectangle, Size, Theme, mouse};

pub fn tone(theme: &Theme, light: u32, dark: u32) -> Color {
    let rgb = if theme.extended_palette().is_dark {
        dark
    } else {
        light
    };
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
pub fn paper(theme: &Theme) -> container::Style {
    container::Style::default().background(crate::ui::Scheme::of(theme).chrome)
}
pub fn canvas(theme: &Theme) -> container::Style {
    container::Style::default().background(crate::ui::Scheme::of(theme).surface)
}
pub fn reading_page(theme: &Theme) -> container::Style {
    container::Style::default().background(crate::ui::Scheme::of(theme).surface_container_low)
}
pub fn ink(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).on_surface_variant
}
pub fn muted(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).disabled
}
pub fn disabled_ink(theme: &Theme) -> Color {
    muted(theme)
}
/// Subtle informational text on the bar's chrome (page subtitle, menu heading),
/// meeting WCAG AA (>= 4.5:1) in both light and dark modes.
pub fn paper_hint(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).hint
}
/// Subtle informational text on a search field (placeholder, ⌘F hint, match
/// count), meeting WCAG AA (>= 4.5:1) on the recessed field well.
pub fn field_hint(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).hint
}
pub fn title(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).on_surface
}
pub fn field(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).surface_container_highest
}
pub fn hairline(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).outline_variant
}
pub fn active_ink(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).primary
}
pub fn cta_fill(theme: &Theme, status: button::Status) -> Color {
    let s = crate::ui::Scheme::of(theme);
    match status {
        button::Status::Hovered => s.filled_hover,
        button::Status::Pressed => s.filled_pressed,
        button::Status::Disabled => s.filled.scale_alpha(0.45),
        button::Status::Active => s.filled,
    }
}
pub fn cta_ink(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).on_filled
}
pub fn selection_fill(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).selection
}
/// Find's mark behind text in Markdown (wish 213): warm sunlit honey for every
/// match and Cove coral-peach for the current one, matching Cove's warm palette
/// while staying strong enough to spot at a glance in light and dark.
pub fn search_match(theme: &Theme, current: bool) -> Color {
    if current {
        tone(theme, 0xf7b199, 0x993b24)
    } else {
        tone(theme, 0xfde09a, 0x694a14)
    }
}
pub fn search_match_ink(theme: &Theme) -> Color {
    tone(theme, 0x1c1e21, 0xffffff)
}
/// The crisp terracotta/coral ring around the current match in Markdown, at
/// least 3:1 against the page in light and dark.
pub fn search_match_ring(theme: &Theme) -> Color {
    tone(theme, 0xb83a1d, 0xff8c69)
}

/// How Find marks matches on a PDF page (wish 213). The marks lie over the
/// page picture, so they are see-through tints that read on white, warm or
/// dark pages and leave the words legible: warm sunlit honey for every match,
/// and for the current one vibrant Cove coral with a crisp terracotta ring
/// and soft glow that draws in when it becomes current.
pub mod find_marks {
    use std::time::{Duration, Instant};

    use iced::{Color, Rectangle};

    /// Every match: warm sunlit honey (#F5A524) at 44% — strong enough to pick
    /// out quickly on dense white pages while harmonizing with Cove coral.
    pub const MATCH: Color = Color::from_rgba(245.0 / 255.0, 165.0 / 255.0, 36.0 / 255.0, 0.44);
    /// The current match: vibrant Cove coral (#E04F2E) at 46%.
    pub const CURRENT: Color = Color::from_rgba(224.0 / 255.0, 79.0 / 255.0, 46.0 / 255.0, 0.46);
    /// Its ring: deep Cove terracotta (#B83A1D) at 95%, 1.5 pixels wide,
    /// drawn outside the matched glyph box so it never cuts into the letters
    /// themselves (wish #213), at least 3:1 against both white and black pages.
    pub const RING: Color = Color::from_rgba(184.0 / 255.0, 58.0 / 255.0, 29.0 / 255.0, 0.95);
    pub const RING_WIDTH: f32 = 1.5;
    /// Its glow: Cove coral at 38%, blurred 10 pixels.
    pub const GLOW: Color = Color::from_rgba(224.0 / 255.0, 79.0 / 255.0, 46.0 / 255.0, 0.38);
    pub const GLOW_BLUR: f32 = 10.0;
    /// How far outside its place the ring starts when a match becomes
    /// current, and how long it takes to settle.
    pub const FOCUS_REACH: f32 = 6.0;
    pub const FOCUS_TIME: Duration = Duration::from_millis(320);

    /// The mark around a line of matched text `line` (screen pixels): a tiny
    /// half-pixel horizontal cushion so the box never cuts into its own
    /// letters while staying clear of neighboring letters (wish #213), flush
    /// vertically, with gently rounded corners.
    pub fn mark(line: Rectangle) -> (Rectangle, f32) {
        let pad_x = (line.width * 0.04).clamp(0.25, 0.75);
        let bounds = Rectangle {
            x: line.x - pad_x,
            y: line.y,
            width: line.width + 2.0 * pad_x,
            height: line.height,
        };
        let radius = (bounds.height * 0.20).min(bounds.width * 0.35).clamp(2.0, 5.0);
        (bounds, radius)
    }

    /// The settled bounds and corner radius for the current match's outer
    /// ring: sits outside `bounds` by `RING_WIDTH` (plus any focus-in reach)
    /// so the inward-drawn border frames the matched word without ever
    /// cutting into its letters (wish #213).
    pub fn ring_bounds(bounds: Rectangle, radius: f32, reach: f32) -> (Rectangle, f32) {
        let outset = RING_WIDTH + reach;
        (bounds.expand(outset), radius + outset)
    }

    /// How far the current match's focus has come, from 0 to 1, eased
    /// out: quick at first, settling gently. Always 1 when motion is
    /// reduced.
    pub fn focus(since: Option<Instant>, now: Instant, reduced: bool) -> f32 {
        let Some(since) = since.filter(|_| !reduced) else {
            return 1.0;
        };
        let t = (now.saturating_duration_since(since).as_secs_f32() / FOCUS_TIME.as_secs_f32())
            .clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// `a` blended towards `b` by `t`.
    pub fn mix(a: Color, b: Color, t: f32) -> Color {
        Color {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: a.a + (b.a - a.a) * t,
        }
    }
}
/// Search's faint one-point outline: neutral ink at 14% in light and 18% in dark.
pub fn search_outline(theme: &Theme) -> Color {
    let dark = theme.extended_palette().is_dark;
    Color {
        a: if dark { 0.18 } else { 0.14 },
        ..ink(theme)
    }
}
/// Search's focused accent ring: 65% in light and 75% in dark.
pub fn search_focus_ring(theme: &Theme) -> Color {
    let s = crate::ui::Scheme::of(theme);
    Color {
        a: if s.dark { 0.75 } else { 0.65 },
        ..if s.dark { s.primary } else { s.filled }
    }
}
pub fn search_input_style(theme: &iced::Theme, _status: text_input::Status) -> text_input::Style {
    let dark = theme.extended_palette().is_dark;
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Default::default(),
        icon: field_hint(theme),
        placeholder: field_hint(theme),
        value: title(theme),
        selection: accent(theme).scale_alpha(if dark { 0.36 } else { 0.27 }),
    }
}
/// The hairline under the bar once the page is scrolled beneath it:
/// black at 12% in light, white at 16% in dark, faded in by `shown`.
pub fn scrolled_edge(theme: &Theme, shown: f32) -> Color {
    let shown = shown.clamp(0., 1.);
    if theme.extended_palette().is_dark {
        Color::from_rgba(1., 1., 1., 0.16 * shown)
    } else {
        Color::from_rgba(0., 0., 0., 0.12 * shown)
    }
}
pub fn tab_well(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).tab_well
}

pub fn tab_active(theme: &Theme) -> Color {
    let s = crate::ui::Scheme::of(theme);
    if s.dark {
        s.surface_container_high
    } else {
        s.menu
    }
}

pub fn tab_outline(theme: &Theme) -> Color {
    if theme.extended_palette().is_dark {
        Color::WHITE.scale_alpha(0.08)
    } else {
        ink(theme).scale_alpha(0.12)
    }
}

pub fn tab_hover(theme: &Theme, pressed: bool) -> Color {
    let base = if theme.extended_palette().is_dark {
        Color::WHITE
    } else {
        ink(theme)
    };
    base.scale_alpha(if pressed { 0.10 } else { 0.06 })
}

pub fn name_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..crate::ui::font::TEXT
    }
}

/// A side panel's title row, the same for the Inspector and the Assistant:
/// the title's size, its buttons' size, and the room above, after, below
/// and before them.
pub const PANEL_TITLE_SIZE: f32 = 15.0;
pub const PANEL_BUTTON: f32 = 24.0;
pub const PANEL_HEADER: [f32; 4] = [10.0, 12.0, 4.0, 24.0];

pub fn panel_title<'a>(title: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(title)
        .size(PANEL_TITLE_SIZE)
        .font(name_font())
        .wrapping(text::Wrapping::None)
}

/// The reading bar's search box as it is in a window, for Start's to be the
/// same one (wish 272): its height, its corners, the sizes of what is typed
/// and of the shortcut beside it, and the room inside it.
pub const SEARCH_HEIGHT: f32 = BarScale::Windowed.points(28.0);
pub const SEARCH_RADIUS: f32 = BarScale::Windowed.points(8.0);
pub const SEARCH_TEXT: f32 = BarScale::Windowed.points(11.5);
pub const SEARCH_KEYS: f32 = BarScale::Windowed.points(10.5);
pub const SEARCH_PADDING: f32 = 8.0;
pub const SEARCH_SPACING: f32 = 5.0;

/// The magnifying glass in that box.
pub fn search_glass<'a, M: 'a>() -> Element<'a, M> {
    Glyph::Search.image_at(BarScale::Windowed)
}

/// Only the filename receives hover feedback. The whole heading still
/// determines the spacing of neighbouring toolbar controls.
pub(crate) const PLATE_X: f32 = 5.;
pub(crate) const PLATE_Y: f32 = 4.;
pub(crate) const CHEVRON_SPACE: f32 = 13.;

/// Where a two-line heading's ink sits in its box, in points from the box's
/// top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct HeadingInk {
    pub left: f32,
    pub right: f32,
    pub name: (f32, f32),
    pub name_baseline: f32,
    /// The name's cap top.
    pub cap_top: f32,
    /// The second line's baseline, or the name's when there is no second line.
    pub baseline: f32,
}

impl HeadingInk {
    /// A name at `name_px` in the name face over an optional second line at
    /// `second_px` in the text face; each line's ink is `(left, right)` from
    /// the box's left edge.
    pub(crate) fn new(
        name: (f32, f32),
        name_px: f32,
        second: Option<(f32, f32)>,
        second_px: f32,
    ) -> Self {
        let first = line_metrics(name_px, name_font());
        match second {
            Some((left, right)) => Self {
                left: name.0.min(left),
                right: name.1.max(right),
                name,
                name_baseline: first.baseline,
                cap_top: first.cap_top,
                baseline: first.height + line_metrics(second_px, crate::ui::font::TEXT).baseline,
            },
            None => Self {
                left: name.0,
                right: name.1,
                name,
                name_baseline: first.baseline,
                cap_top: first.cap_top,
                baseline: first.baseline,
            },
        }
    }
}

/// One line of text at the default line height, in points from its top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LineMetrics {
    pub cap_top: f32,
    pub baseline: f32,
    pub height: f32,
}

pub(crate) fn line_metrics(px: f32, font: iced::Font) -> LineMetrics {
    type Cache = HashMap<(u32, u16), LineMetrics>;
    thread_local! {
        static METRICS: RefCell<Cache> = Default::default();
    }
    let key = (px.to_bits(), font.weight as u16);
    if let Some(found) = METRICS.with_borrow(|cache| cache.get(&key).copied()) {
        return found;
    }
    let height = text::LineHeight::default().to_absolute(iced::Pixels(px)).0;
    let (baseline, cap) = outline_extents("H", px, font)
        .map_or((px, px * 0.7), |extents| (extents.baseline, extents.top));
    let found = LineMetrics {
        cap_top: baseline - cap,
        baseline,
        height,
    };
    METRICS.with_borrow_mut(|cache| cache.insert(key, found));
    found
}

/// The horizontal extent of the text's ink from its layout origin, read
/// from the glyph outlines.
pub fn text_ink(s: &str, px: f32, font: iced::Font) -> Option<(f32, f32)> {
    type InkCache = HashMap<(String, u32, u16), Option<(f32, f32)>>;
    thread_local! {
        static INK: RefCell<InkCache> = Default::default();
    }
    let key = (s.to_owned(), px.to_bits(), font.weight as u16);
    if let Some(found) = INK.with_borrow(|cache| cache.get(&key).copied()) {
        return found;
    }
    let found = outline_extents(s, px, font).map(|extents| (extents.left, extents.right));
    INK.with_borrow_mut(|cache| {
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, found);
    });
    found
}

struct OutlineExtents {
    left: f32,
    right: f32,
    /// Highest point above the baseline.
    top: f32,
    /// The baseline, from the top of the line.
    baseline: f32,
}

fn outline_extents(s: &str, px: f32, font: iced::Font) -> Option<OutlineExtents> {
    use iced::advanced::graphics::text::{Paragraph, cosmic_text, font_system};
    use iced::advanced::text::{self as layout_text, Paragraph as _};
    let paragraph = Paragraph::with_text(layout_text::Text {
        content: s,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(px),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout_text::Shaping::Advanced,
        wrapping: layout_text::Wrapping::None,
    });
    thread_local! { static SWASH: std::cell::RefCell<cosmic_text::SwashCache> = std::cell::RefCell::new(cosmic_text::SwashCache::new()); }
    SWASH.with_borrow_mut(|swash| {
        let mut system = font_system().write().expect("Write font system");
        let (mut left, mut right, mut top) = (f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut baseline = None;
        for run in paragraph.buffer().layout_runs() {
            baseline.get_or_insert(run.line_y);
            for glyph in run.glyphs {
                let key = glyph.physical((0., 0.), 1.).cache_key;
                let origin = glyph.x + glyph.x_offset;
                for command in swash
                    .get_outline_commands(system.raw(), key)
                    .unwrap_or_default()
                {
                    use cosmic_text::Command;
                    let points = match *command {
                        Command::MoveTo(p) | Command::LineTo(p) => vec![p],
                        Command::QuadTo(a, b) => vec![a, b],
                        Command::CurveTo(a, b, c) => vec![a, b, c],
                        Command::Close => vec![],
                    };
                    for p in points {
                        left = left.min(origin + p.x);
                        right = right.max(origin + p.x);
                        top = top.max(p.y);
                    }
                }
            }
        }
        (left <= right).then_some(OutlineExtents {
            left,
            right,
            top,
            baseline: baseline?,
        })
    })
}

/// Where a symbol drawn by [`sf_symbol`] has ink across its square, in
/// points from the square's left edge.
pub(crate) fn sf_symbol_ink(
    sf_name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
) -> (f32, f32) {
    #[cfg(target_os = "macos")]
    if let Some(found) = symbols_macos::sf_symbol_ink(sf_name, point, side_pt, medium) {
        return found;
    }
    let _ = (sf_name, medium);
    let side = side_pt as f32;
    let width = point as f32 * 0.5;
    ((side - width) / 2., (side + width) / 2.)
}

pub fn accent(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).primary
}

/// A small solid accent badge (the check beside a tool already on the markup
/// bar): the accent fill and the foreground paired with that same fill, so
/// the mark keeps at least 4.5:1 in every theme and custom colour.
pub fn accent_badge(theme: &Theme) -> (Color, Color) {
    let s = crate::ui::Scheme::of(theme);
    (s.primary, s.on_primary)
}

pub fn hover_fill(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).hover
}

pub fn pressed_fill(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).pressed
}

pub fn tool_sel_fill(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).tool_sel
}

/// Roboto Flex at weight 600, cut from the bundled variable font, so the
/// reading bar's file name is drawn semibold rather than at the nearest
/// registered weight.
pub const NAME_FONT_FILE: &[u8] = include_bytes!("../../assets/fonts/RobotoFlexSemibold.ttf");

/// The interface fonts plus the file name's semibold face.
pub fn fonts() -> impl Iterator<Item = std::borrow::Cow<'static, [u8]>> {
    crate::ui::font::files().chain([std::borrow::Cow::Borrowed(NAME_FONT_FILE)])
}

/// The PDF window's larger artwork and controls (also used in full screen).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarScale {
    Standard,
    Windowed,
}

impl BarScale {
    pub(crate) const fn points(self, base: f32) -> f32 {
        match self {
            Self::Standard => base,
            Self::Windowed => base * 1.35,
        }
    }
}

/// Masks preserve the single AppKit text baseline. Only horizontal transparent
/// bearings are removed, so the row can space the actual ink.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum Glyph {
    Sidebar,
    Back,
    Forward,
    Search,
    SearchTool,
    ClearSearch,
    Assistant,
    Width,
    Page,
    Rotate,
    Pen,
    Info,
    Share,
    More,
    OneColumn,
    TwoPages,
    Split,
    Bookmark,
    Bookmarked,
    AddNote,
    Undo,
    Redo,
    Select,
    Hand,
    ZoomOut,
    ZoomIn,
    RotateLeft,
    Laser,
}
impl Glyph {
    fn mask(self, scale: BarScale) -> Option<&'static [u8]> {
        macro_rules! window_mask {
            ($name:literal) => {
                match scale {
                    BarScale::Standard => {
                        Some(include_bytes!(concat!("reading_icons/", $name, ".mask")).as_slice())
                    }
                    BarScale::Windowed => Some(
                        include_bytes!(concat!("reading_icons/window/", $name, ".mask")).as_slice(),
                    ),
                }
            };
        }
        match self {
            // Original Cove artwork and Material Symbols Rounded.
            Self::Sidebar => window_mask!("sidebar"),
            Self::Rotate => window_mask!("prev.rotate-right-crisp"),
            Self::Pen => window_mask!("pen"),
            Self::More => window_mask!("more"),
            Self::RotateLeft => window_mask!("prev.rotate-left-crisp"),
            Self::Laser => Some(laser_glyph_mask(scale)),
            // Runtime macOS SF Symbols; fall back to bundled Material Symbols Rounded otherwise.
            #[cfg(target_os = "macos")]
            _ => symbols_macos::glyph_mask(self, scale),
            #[cfg(not(target_os = "macos"))]
            _ => None,
        }
    }

    fn fallback_icon(self) -> (crate::ui::Icon, bool) {
        use crate::ui::Icon;
        match self {
            Self::Sidebar => (Icon::LeftPanelOpen, false),
            Self::Back => (Icon::ChevronLeft, false),
            Self::Forward => (Icon::ChevronRight, false),
            Self::Search | Self::SearchTool => (Icon::Search, false),
            Self::ClearSearch => (Icon::Close, false),
            Self::Assistant => (Icon::SmartToy, false),
            Self::Width => (Icon::FitWidth, false),
            Self::Page => (Icon::FitPage, false),
            Self::Rotate => (Icon::RotateRight, false),
            Self::Pen => (Icon::EditDocument, false),
            Self::Info => (Icon::Info, false),
            Self::Share => (Icon::Upload, false),
            Self::More => (Icon::MoreVert, false),
            Self::OneColumn => (Icon::Draft, false),
            Self::TwoPages | Self::Split => (Icon::TwoPager, false),
            Self::Bookmark => (Icon::Bookmark, false),
            Self::Bookmarked => (Icon::Bookmark, true),
            Self::AddNote => (Icon::StickyNote, false),
            Self::Undo => (Icon::Undo, false),
            Self::Redo => (Icon::Redo, false),
            Self::Select => (Icon::ArrowSelector, false),
            Self::Hand => (Icon::Resize, false),
            Self::ZoomOut => (Icon::ZoomOut, false),
            Self::ZoomIn => (Icon::ZoomIn, false),
            Self::RotateLeft => (Icon::RotateLeft, false),
            Self::Laser => (Icon::Circle, false),
        }
    }

    fn fallback_size(self, scale: BarScale) -> f32 {
        let base = match self {
            Self::Search | Self::ClearSearch => 12.0,
            Self::Back | Self::Forward => 14.0,
            Self::ZoomOut | Self::ZoomIn => 14.0,
            _ => 15.0,
        };
        scale.points(base)
    }

    fn fallback_image<'a, M: 'a>(self, scale: BarScale) -> Element<'a, M> {
        let (glyph, filled) = self.fallback_icon();
        let size = self.fallback_size(scale);
        let text_icon = if filled {
            crate::ui::icon::filled(glyph, size)
        } else {
            crate::ui::icon::icon(glyph, size)
        };
        container(text_icon)
            .center_x(size)
            .center_y(scale.points(26.))
            .into()
    }

    pub fn width(self) -> f32 {
        self.width_at(BarScale::Standard)
    }
    pub(crate) fn width_at(self, scale: BarScale) -> f32 {
        match self.mask(scale) {
            Some(mask) => mask[0] as f32 / 2.,
            None => self.fallback_size(scale),
        }
    }
    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        self.image_at(BarScale::Standard)
    }
    pub(crate) fn image_at<'a, M: 'a>(self, scale: BarScale) -> Element<'a, M> {
        self.image_at_opacity(scale, 1.)
    }

    pub(crate) fn image_at_opacity<'a, M: 'a>(
        self,
        scale: BarScale,
        opacity: f32,
    ) -> Element<'a, M> {
        match self.mask(scale) {
            Some(mask) => Element::new(Mask(mask, Some(opacity))),
            None if opacity < 1. => container(self.fallback_image(scale))
                .style(move |theme| {
                    container::Style::default().color(ink(theme).scale_alpha(opacity))
                })
                .into(),
            None => self.fallback_image(scale),
        }
    }
}

/// The box a window-bar icon's visible strokes fill, in 2× Retina pixels,
/// counting pixels at least a quarter opaque. Checks compare the drawn icon
/// with it to prove the icon keeps its own proportions, never stretched.
pub fn window_ink_size(glyph: Glyph) -> Option<(u32, u32)> {
    let mask = glyph.mask(BarScale::Windowed)?;
    let (width, height) = (usize::from(mask[0]), usize::from(mask[1]));
    let alpha = mask.get(2..2 + width * height)?;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, &a) in alpha.iter().enumerate() {
        if a >= 64 {
            let (x, y) = (i % width, i / width);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    (x1 > x0 && y1 > y0).then(|| ((x1 - x0) as u32, (y1 - y0) as u32))
}

/// The new-tab or failed-save icon, sized to its ink.
pub fn tab_symbol<'a, M: 'a>(failed: bool) -> Element<'a, M> {
    let size = if failed { 12.0 } else { 11.0 };
    #[cfg(target_os = "macos")]
    if let Some(mask) = symbols_macos::tab_mask(failed) {
        return Element::new(Mask(mask, None));
    }
    let glyph = if failed {
        crate::ui::Icon::Error
    } else {
        crate::ui::Icon::Add
    };
    crate::ui::icon::icon(glyph, size).into()
}

/// Markup-strip tool icons loaded from macOS SF Symbols at runtime,
/// falling back to bundled Material Symbols Rounded off macOS.
#[derive(Debug, Copy, Clone, Eq, PartialEq, Hash)]
pub enum MarkGlyph {
    Pen,
    Eraser,
    EraserObject,
    Highlight,
    Text,
    Shape,
    Note,
    Sign,
    Redact,
}

impl MarkGlyph {
    fn mask(self) -> Option<&'static [u8]> {
        #[cfg(target_os = "macos")]
        {
            symbols_macos::mark_mask(self)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = self;
            None
        }
    }

    fn fallback_image<'a, M: 'a>(self) -> Element<'a, M> {
        use crate::ui::Icon;
        let glyph = match self {
            Self::Eraser | Self::EraserObject => {
                return iced::widget::canvas(EraserIcon).width(15).height(15).into();
            }
            Self::Pen => Icon::Draw,
            Self::Highlight => Icon::InkHighlighter,
            Self::Text => Icon::TextFields,
            Self::Shape => Icon::Shapes,
            Self::Note => Icon::StickyNote,
            Self::Sign => Icon::Signature,
            Self::Redact => Icon::Rectangle,
        };
        let icon = if self == Self::Redact {
            crate::ui::icon::filled(glyph, 14.0)
        } else {
            crate::ui::icon::icon(glyph, 14.0)
        };
        container(icon).center_x(15.0).center_y(15.0).into()
    }

    pub fn image<'a, M: 'a>(self) -> Element<'a, M> {
        match self.mask() {
            Some(mask) => mask_image(mask),
            None => self.fallback_image(),
        }
    }
}

/// Colour choice for [`sf_symbol`].
#[derive(Debug, Copy, Clone)]
pub enum SymbolTint {
    Ink,
    Active,
    Hint,
    Error,
    Disabled,
    AlphaInk(f32),
}

impl SymbolTint {
    fn color(self, theme: &Theme) -> Color {
        let s = crate::ui::Scheme::of(theme);
        match self {
            Self::Ink => ink(theme),
            Self::Active => active_ink(theme),
            Self::Hint => s.hint,
            Self::Error => s.error,
            Self::Disabled => s.disabled,
            Self::AlphaInk(a) => ink(theme).scale_alpha(a),
        }
    }
}

/// Renders a crisp 2× Retina macOS SF Symbol tinted from the live theme, with
/// a Material Symbols Rounded fallback off macOS (or if a symbol name is
/// unavailable).
pub fn sf_symbol<'a, M: 'a>(
    sf_name: &'static str,
    fallback: crate::ui::Icon,
    point: f64,
    side_pt: usize,
    medium: bool,
    tint: SymbolTint,
) -> Element<'a, M> {
    #[cfg(target_os = "macos")]
    {
        let _ = fallback;
        Element::new(SfSymbolBox {
            sf_name,
            point,
            side_pt,
            medium,
            tint,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (sf_name, medium);
        let side = side_pt as f32;
        container(
            crate::ui::icon::icon(fallback, point as f32).style(move |theme| {
                iced::widget::text::Style {
                    color: Some(tint.color(theme)),
                }
            }),
        )
        .center_x(side)
        .center_y(side)
        .into()
    }
}

/// Renders the Stroke Eraser composite icon (SF Symbol `eraser` + crisp × badge)
/// sized to `side_pt` logical points and tinted from the live theme, for the
/// Eraser options mode card.
pub fn stroke_eraser_icon<'a, M: 'a>(
    point: f64,
    side_pt: usize,
    tint: SymbolTint,
) -> Element<'a, M> {
    #[cfg(target_os = "macos")]
    {
        Element::new(StrokeEraserSymbolBox {
            point,
            side_pt,
            tint,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (point, tint);
        let side = side_pt as f32;
        iced::widget::canvas(EraserIcon)
            .width(side)
            .height(side)
            .into()
    }
}

#[cfg(target_os = "macos")]
struct StrokeEraserSymbolBox {
    point: f64,
    side_pt: usize,
    tint: SymbolTint,
}

#[cfg(target_os = "macos")]
impl<M> iced::advanced::Widget<M, Theme, iced::Renderer> for StrokeEraserSymbolBox {
    fn size(&self) -> iced::Size<Length> {
        let side = self.side_pt as f32;
        iced::Size::new(Length::Fixed(side), Length::Fixed(side))
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        _: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        let side = self.side_pt as f32;
        iced::advanced::layout::Node::new(iced::Size::new(side, side))
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let color = self.tint.color(theme);
        let Some(handle) =
            symbols_macos::tinted_stroke_eraser_symbol(self.point, self.side_pt, color)
        else {
            return;
        };
        let bounds = layout.bounds();
        let side = self.side_pt as f32;
        let rect = Rectangle::new(
            iced::Point::new(
                bounds.x + (bounds.width - side) * 0.5,
                bounds.y + (bounds.height - side) * 0.5,
            ),
            iced::Size::new(side, side),
        );
        renderer.draw_image(
            iced::advanced::image::Image::new(handle)
                .filter_method(iced::widget::image::FilterMethod::Linear),
            rect,
            rect,
        );
    }
}

#[cfg(target_os = "macos")]
struct SfSymbolBox {
    sf_name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
    tint: SymbolTint,
}

#[cfg(target_os = "macos")]
impl<M> iced::advanced::Widget<M, Theme, iced::Renderer> for SfSymbolBox {
    fn size(&self) -> iced::Size<Length> {
        let side = self.side_pt as f32;
        iced::Size::new(Length::Fixed(side), Length::Fixed(side))
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        _: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        let side = self.side_pt as f32;
        iced::advanced::layout::Node::new(iced::Size::new(side, side))
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let color = self.tint.color(theme);
        let handle = if self.medium {
            symbols_macos::tinted_sf_symbol_medium(self.sf_name, self.point, self.side_pt, color)
        } else {
            symbols_macos::tinted_sf_symbol(self.sf_name, self.point, self.side_pt, color)
        };
        let Some(handle) = handle else {
            return;
        };
        let bounds = layout.bounds();
        let side = self.side_pt as f32;
        let rect = Rectangle::new(
            iced::Point::new(
                bounds.x + (bounds.width - side) * 0.5,
                bounds.y + (bounds.height - side) * 0.5,
            ),
            iced::Size::new(side, side),
        );
        renderer.draw_image(
            iced::advanced::image::Image::new(handle)
                .filter_method(iced::widget::image::FilterMethod::Linear),
            rect,
            rect,
        );
    }
}

struct EraserIcon;

impl<M> iced::widget::canvas::Program<M> for EraserIcon {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::Point;
        use iced::widget::canvas::{Frame, LineCap, LineJoin, Path, Stroke};
        let point = Point::new;
        let shape = Path::new(|path| {
            path.move_to(point(5.5, 12.5));
            path.line_to(point(2.0, 9.0));
            path.line_to(point(9.0, 2.0));
            path.line_to(point(13.0, 6.0));
            path.line_to(point(6.5, 12.5));
            path.close();
            path.move_to(point(5.0, 6.0));
            path.line_to(point(9.0, 10.0));
            path.move_to(point(6.5, 12.5));
            path.line_to(point(13.0, 12.5));
        });
        let mut frame = Frame::new(renderer, bounds.size());
        frame.stroke(
            &shape,
            Stroke {
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default().with_color(ink(theme)).with_width(1.2)
            },
        );
        vec![frame.into_geometry()]
    }
}

struct Mask(&'static [u8], Option<f32>);
pub fn mask_image<'a, M: 'a>(mask: &'static [u8]) -> Element<'a, M> {
    Element::new(Mask(mask, Some(1.)))
}

/// The four places the Laser picture appears: Standard bar, Windowed (PDF)
/// bar, and the 15 pt and 18 pt square tiles (Laser strip, ⋯ menu tray).
#[derive(Clone, Copy)]
enum LaserSlot {
    Standard,
    Windowed,
    Small15,
    Small18,
}

impl LaserSlot {
    /// (mask width px, mask height px, drawing box px, centre row px)
    fn frame(self) -> (usize, usize, f32, f32) {
        match self {
            Self::Standard => (34, 52, 28.0, 26.0),
            Self::Windowed => (46, 70, 36.0, 35.0),
            Self::Small15 => (30, 30, 25.0, 15.0),
            Self::Small18 => (36, 36, 30.0, 18.0),
        }
    }
}

/// The Laser picture the reader chose (Wish #153, option C, "c for sure"), as a 2×
/// Retina alpha mask. The bar masks keep only their drawn width, like the
/// system-symbol masks beside them, so the bar spaces the Laser by its ink.
fn laser_mask(slot: LaserSlot) -> &'static [u8] {
    use std::sync::OnceLock;
    static CACHE: [OnceLock<Vec<u8>>; 4] = [const { OnceLock::new() }; 4];
    CACHE[slot as usize]
        .get_or_init(|| {
            let (w, h, side, cy) = slot.frame();
            // Drawn about a tenth larger than the drawing box so its ink
            // matches the 34 to 38 px Light symbols beside it.
            let mask = rasterize_sdf(w, h, side * 1.12, cy, laser_beam);
            match slot {
                LaserSlot::Standard | LaserSlot::Windowed => trim_sides(&mask),
                LaserSlot::Small15 | LaserSlot::Small18 => mask,
            }
        })
        .as_slice()
}

fn laser_glyph_mask(scale: BarScale) -> &'static [u8] {
    match scale {
        BarScale::Standard => laser_mask(LaserSlot::Standard),
        BarScale::Windowed => laser_mask(LaserSlot::Windowed),
    }
}

/// Stroke half-width in drawing-box units (the box spans -1..1), matched to
/// the Light SF Symbols beside the Laser.
const LASER_STROKE: f32 = 0.062;

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (vx, vy) = (bx - ax, by - ay);
    let (wx, wy) = (px - ax, py - ay);
    let len2 = vx * vx + vy * vy;
    let t = if len2 > 0.0 {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (wx - t * vx).hypot(wy - t * vy)
}

/// The Laser picture: a slim outlined pointer pen at the lower left shines a
/// short beam onto a small solid dot at the upper right.
fn laser_beam(x: f32, y: f32) -> f32 {
    // Pointer body: an outlined capsule on the 45° diagonal.
    let body_r = 0.17;
    let body = (sd_segment(x, y, -0.74, 0.74, -0.22, 0.22) - body_r).abs() - LASER_STROKE;
    // Beam with a clear gap at each end.
    let beam = sd_segment(x, y, 0.04, -0.04, 0.33, -0.33) - LASER_STROKE;
    let dot = (x - 0.60).hypot(y + 0.60) - 0.22;
    body.min(beam).min(dot)
}

/// Draws a shape given as a signed distance (negative inside, in drawing-box
/// units) into a 2× Retina alpha mask with 8×8 supersampling.
fn rasterize_sdf(
    w: usize,
    h: usize,
    glyph_side: f32,
    cy_px: f32,
    shape: fn(f32, f32) -> f32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + w * h);
    out.push(w as u8);
    out.push(h as u8);
    let cx = w as f32 * 0.5;
    let half = glyph_side * 0.5;
    const N: usize = 8;
    for py in 0..h {
        for px in 0..w {
            let mut sum = 0usize;
            for sy in 0..N {
                for sx in 0..N {
                    let fx = (px as f32 + (sx as f32 + 0.5) / N as f32 - cx) / half;
                    let fy = (py as f32 + (sy as f32 + 0.5) / N as f32 - cy_px) / half;
                    if shape(fx, fy) <= 0.0 {
                        sum += 1;
                    }
                }
            }
            out.push(((sum as f32 / (N * N) as f32) * 255.0).round() as u8);
        }
    }
    out
}

/// Drops fully clear columns at each side, as the system-symbol masks do,
/// so the bar spaces the Laser by its ink like its neighbours.
fn trim_sides(mask: &[u8]) -> Vec<u8> {
    let (w, h) = (usize::from(mask[0]), usize::from(mask[1]));
    let alpha = &mask[2..];
    let used = |x: usize| (0..h).any(|y| alpha[y * w + x] > 8);
    let (Some(x0), Some(x1)) = ((0..w).find(|&x| used(x)), (0..w).rfind(|&x| used(x))) else {
        return mask.to_vec();
    };
    let nw = x1 + 1 - x0;
    let mut out = vec![nw as u8, h as u8];
    for y in 0..h {
        out.extend_from_slice(&alpha[y * w + x0..=y * w + x1]);
    }
    out
}

/// The Laser picture's mask at the Windowed (PDF) bar size and at the 18 pt
/// tile size, for the Wish #153 pin test.
pub fn laser_pin_masks() -> (&'static [u8], &'static [u8]) {
    (laser_mask(LaserSlot::Windowed), laser_mask(LaserSlot::Small18))
}

/// Square minimalist Laser Pointer icon sized to `side_pt` logical points,
/// tinted with `tint` (for the Laser control strip and Overflow menu).
pub fn laser_icon<'a, M: 'a>(side_pt: usize, tint: SymbolTint) -> Element<'a, M> {
    let mask: &'static [u8] = if side_pt <= 15 {
        laser_mask(LaserSlot::Small15)
    } else {
        laser_mask(LaserSlot::Small18)
    };
    container(Element::new(Mask(mask, None)))
        .width(side_pt as f32)
        .height(side_pt as f32)
        .center(side_pt as f32)
        .style(move |theme| container::Style::default().color(tint.color(theme)))
        .into()
}
thread_local! { static MASKS: RefCell<HashMap<(usize, [u8; 4]), Handle>> = RefCell::default(); }
impl<M> Widget<M, Theme, iced::Renderer> for Mask {
    fn size(&self) -> Size<Length> {
        Size::new(
            (self.0[0] as f32 / 2.).into(),
            (self.0[1] as f32 / 2.).into(),
        )
    }
    fn layout(
        &mut self,
        _: &mut Tree,
        _: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(self.0[0] as f32 / 2., self.0[1] as f32 / 2., Size::ZERO))
    }
    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        _: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let mut rgba = style.text_color.into_rgba8();
        rgba[3] = 255;
        let handle = MASKS.with_borrow_mut(|cache| {
            cache
                .entry((self.0.as_ptr() as usize, rgba))
                .or_insert_with(|| {
                    let mask = self.0;
                    let pixels: Vec<u8> = mask[2..]
                        .iter()
                        .flat_map(|a| [rgba[0], rgba[1], rgba[2], *a])
                        .collect();
                    Handle::from_rgba(mask[0] as u32, mask[1] as u32, pixels)
                })
                .clone()
        });
        // Never stretch the picture to a box of another shape: keep its own
        // width-to-height ratio at the scale of the side the box honoured,
        // centred in the box. The Markdown Cursor and Hand buttons are
        // shorter than their 35 pt window-bar pictures; drawn this way their
        // ink keeps its natural size and still fits inside the button.
        let bounds = layout.bounds();
        let (natural_w, natural_h) = (self.0[0] as f32 / 2., self.0[1] as f32 / 2.);
        let scale = (bounds.width / natural_w).max(bounds.height / natural_h);
        let size = Size::new(natural_w * scale, natural_h * scale);
        let drawn = Rectangle::new(
            iced::Point::new(
                bounds.center_x() - size.width / 2.,
                bounds.center_y() - size.height / 2.,
            ),
            size,
        );
        renderer.draw_image(
            Image::new(handle).opacity(self.1.unwrap_or(style.text_color.a)),
            drawn,
            *viewport,
        );
    }
}
/// Popover and menu text (More, Laser Options, Open and similar menus):
/// section headings and shortcut hints 11 pt, compact option labels 12 pt.
pub const MENU_HEADING_SIZE: f32 = 11.0;
pub const MENU_SHORTCUT_SIZE: f32 = 11.0;
pub const MENU_OPTION_SIZE: f32 = 12.0;

/// How far hover help sits from its control, in points, as drawn.
pub const TIP_GAP: f32 = 6.0;
/// The tooltip widget keeps this margin around its card (also its distance
/// from the window's edges) and adds it to the gap, so the gap it is given
/// is `TIP_GAP - TIP_MARGIN`.
const TIP_MARGIN: f32 = 5.0;
/// How long the pointer rests on a control before its help appears.
pub const TIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// The one hover-help card: the interface library's tooltip, with its 12 pt
/// type, inverse theme colours, corner radius and padding.
pub fn tip_card<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    tip_body(label).style(crate::ui::style::tooltip).into()
}

fn tip_body<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> iced::widget::Container<'a, M> {
    container(
        crate::ui::font::styled(label, crate::ui::Type::BodySmall)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding([4, 8])
}

/// Hover help on `control` at `position`, used alike by the reading bar,
/// the text-selection pill and Start.
pub fn tip_at<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    position: tooltip::Position,
) -> Element<'a, M> {
    if crate::ui::component::tooltips_suppressed() {
        return control.into();
    }
    tooltip(control, tip_card(label), position)
        .padding(TIP_MARGIN)
        .gap(TIP_GAP - TIP_MARGIN)
        .delay(TIP_DELAY)
        .into()
}

/// How strongly the quieter second line of a hover card shows: the card's
/// own text colour at this opacity, which keeps it above 4.5:1 on the
/// card in light and dark alike (see `tab_hint_line_is_quieter_but_readable`).
pub const TIP_HINT_ALPHA: f32 = 0.7;

/// The colour of a hover card's quieter second line.
pub fn tip_hint(theme: &Theme) -> Color {
    crate::ui::style::tooltip_colors(&crate::ui::Scheme::of(theme))
        .1
        .scale_alpha(TIP_HINT_ALPHA)
}

/// The hover card with a second, quieter line under its label, as a tab
/// shows its full name and what dragging it does (wish 158).
pub fn tip_card_with_hint<'a, M: 'a>(
    label: impl text::IntoFragment<'a>,
    hint: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    container(
        iced::widget::column![
            crate::ui::font::styled(label, crate::ui::Type::BodySmall)
                .wrapping(text::Wrapping::WordOrGlyph),
            crate::ui::font::styled(hint, crate::ui::Type::BodySmall).style(|theme| {
                iced::widget::text::Style {
                    color: Some(tip_hint(theme)),
                }
            }),
        ]
        .spacing(2),
    )
    .max_width(FILE_CARD_WIDTH)
    .padding([4, 8])
    .style(crate::ui::style::tooltip)
    .into()
}

/// Hover help below `control` in that two-line card.
pub fn hover_with_hint<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
    hint: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    if crate::ui::component::tooltips_suppressed() {
        return control.into();
    }
    tooltip(
        control,
        tip_card_with_hint(label, hint),
        tooltip::Position::Bottom,
    )
    .padding(TIP_MARGIN)
    .gap(TIP_GAP - TIP_MARGIN)
    .delay(TIP_DELAY)
    .into()
}

/// Hover help below `control`.
pub fn hover<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, M> {
    tip_at(control, label, tooltip::Position::Bottom)
}

const FILE_CARD_WIDTH: f32 = 356.;

/// The PDF title and its page field are separate click targets. Leave
/// the field visible when the pointer rests on the name above it.
pub fn title_hover<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    name: String,
    subtitle_height: f32,
) -> Element<'a, M> {
    if crate::ui::component::tooltips_suppressed() {
        return control.into();
    }
    let card = container(tip_card(name)).max_width(FILE_CARD_WIDTH);
    tooltip(control, card, tooltip::Position::Bottom)
        .padding(TIP_MARGIN)
        .gap(TIP_GAP - TIP_MARGIN + subtitle_height)
        .delay(TIP_DELAY)
        .into()
}

#[derive(Clone, Copy)]
pub enum FilePlacement {
    Below,
    Beside,
    Menu,
    Submenu,
}

/// Expand a file label on the same paper as its menu. This is also used
/// inside active menus, where background controls' help is suppressed.
pub fn file_reveal<'a, M: 'a>(
    control: impl Into<Element<'a, M>>,
    name: String,
    detail: Option<String>,
    placement: FilePlacement,
) -> Element<'a, M> {
    let filename = text(name)
        .size(12.5)
        .font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..crate::ui::font::TEXT
        })
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::WordOrGlyph)
        .style(|t| text::Style {
            color: Some(title(t)),
        });
    let mut lines = iced::widget::column![filename].spacing(3);
    if let Some(detail) = detail.filter(|s| !s.is_empty()) {
        lines = lines.push(
            text(detail)
                .size(12)
                .font(crate::ui::font::TEXT)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::WordOrGlyph)
                .style(|t| text::Style {
                    color: Some(paper_hint(t)),
                }),
        );
    }
    let card = container(lines)
        .max_width(FILE_CARD_WIDTH)
        .padding([7, 10])
        .style(|t| {
            let mut style = menu_surface(t);
            style.border.radius = 8.0.into();
            style
        });
    popover::file_card(control, card, placement)
}
#[cfg(target_os = "macos")]
pub use crate::title_bar_macos::BUTTONS_END as NATIVE_BUTTON_ROOM;

pub fn glyph_button<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    gap: f32,
) -> Element<'a, M> {
    glyph_button_with_tail(
        glyph,
        label,
        message,
        active,
        gap,
        0.,
        BarScale::Standard,
        false,
    )
}

/// Extend the click area on the trailing side without disturbing ink spacing.
#[expect(clippy::too_many_arguments, reason = "A trailing hit area must be independent of visible glyph spacing")]
pub(crate) fn glyph_button_with_tail<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    gap: f32,
    tail: f32,
    scale: BarScale,
    held: bool,
) -> Element<'a, M> {
    reading_glyph(
        glyph,
        label,
        message,
        active,
        glyph.width_at(scale) + gap + tail,
        tail,
        false,
        scale,
        held,
    )
}

pub(crate) fn boxed_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    width: f32,
    scale: BarScale,
) -> Element<'a, M> {
    reading_glyph(glyph, label, message, active, width, 0., true, scale, false)
}

/// Non-interactive pill segment used while customizing the wide full-screen
/// toolbar: keeps the exact live appearance (including the selected highlight)
/// with no press handler and without dimming to `disabled_ink`.
#[cfg(target_os = "macos")]
pub(crate) fn inert_boxed_glyph<'a, M: 'a>(
    glyph: Glyph,
    active: bool,
    width: f32,
    scale: BarScale,
) -> Element<'a, M> {
    let tile_height = scale.points(28.) - 2.;
    let tile_radius = (scale.points(8.) - 1.).max(0.);
    let icon = container(glyph.image_at(scale))
        .center_x(Length::Fill)
        .center_y(tile_height)
        .style(move |theme| {
            container::Style::default().color(if active {
                active_ink(theme)
            } else {
                ink(theme)
            })
        });
    let tile = Tile {
        width,
        height: tile_height,
        radius: tile_radius,
        outset: None,
        ink: None,
        heading: None,
        tail: 0.,
        active,
        enabled: false,
        held: false,
    };
    container(iced::widget::stack![icon].push_under(Element::new(tile)))
        .width(width)
        .height(tile_height)
        .into()
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
pub(crate) enum Arrangement {
    Fixed,
    Tool {
        selected: bool,
        dragging: bool,
        source: bool,
    },
}

#[cfg(target_os = "macos")]
pub(crate) fn arranged_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    width: f32,
    tail: f32,
    scale: BarScale,
    arrangement: Arrangement,
) -> Element<'a, M> {
    let height = scale.points(26.);
    let source = matches!(arrangement, Arrangement::Tool { source: true, .. });
    let icon = container(glyph.image_at_opacity(scale, if source { 0.3 } else { 1. }))
        .padding(iced::Padding::default().right(tail))
        .center_x(Length::Fill)
        .center_y(height);
    let face = if let Arrangement::Tool {
        selected,
        dragging,
        source: false,
    } = arrangement
    {
        iced::widget::stack![icon]
            .push_under(Element::new(tile::ArrangedTile {
                width: glyph.width_at(scale) + scale.points(7.),
                height,
                radius: scale.points(7.),
                selected,
                dragging,
            }))
            .into()
    } else {
        Element::from(icon)
    };
    // The input layer owns arranging. The underlying button has no command,
    // even if a release reaches it after a normal button press.
    let face = crate::ui::bound::Bound::new(
        glyph,
        button(face)
            .width(width)
            .height(height)
            .padding(0)
            .on_press_maybe(None)
            .style(|theme, _| button::Style {
                text_color: ink(theme),
                ..Default::default()
            }),
    );
    if matches!(
        arrangement,
        Arrangement::Tool {
            dragging: false,
            ..
        }
    ) {
        hover(
            iced::widget::mouse_area(face).interaction(mouse::Interaction::Grab),
            crate::fl!("toolbar-customize-tool-tip"),
        )
    } else {
        Element::new(face)
    }
}

#[expect(clippy::too_many_arguments, reason = "Glyph layout separates tile width, hit area and visual state")]
fn reading_glyph<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: String,
    message: Option<M>,
    active: bool,
    width: f32,
    tail: f32,
    boxed: bool,
    scale: BarScale,
    held: bool,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let tile_height = if boxed {
        scale.points(28.) - 2.
    } else {
        scale.points(26.)
    };
    let tile_radius = if boxed {
        (scale.points(8.) - 1.).max(0.)
    } else {
        scale.points(7.)
    };
    let icon = container(glyph.image_at(scale))
        .padding(iced::Padding::default().right(tail))
        .center_x(Length::Fill)
        .center_y(tile_height);
    let tile = Tile {
        width: if boxed {
            width
        } else {
            glyph.width_at(scale) + scale.points(7.)
        },
        height: tile_height,
        radius: tile_radius,
        outset: None,
        ink: None,
        #[cfg(target_os = "macos")]
        heading: None,
        tail,
        active,
        enabled,
        held,
    };
    let content = iced::widget::stack![icon].push_under(Element::new(tile));
    let button = button(content)
        .width(width)
        .padding(0)
        .height(tile_height)
        .on_press_maybe(message)
        .style(move |theme, status| {
            // A freshly rebuilt iced button reports Disabled until its first update.
            let disabled = !enabled && status == button::Status::Disabled;
            button::Style {
                text_color: if disabled {
                    disabled_ink(theme)
                } else if active {
                    active_ink(theme)
                } else {
                    ink(theme)
                },
                border: iced::border::rounded(7),
                ..Default::default()
            }
        });
    crate::ui::drag_region::no_drag(hover(crate::ui::bound::Bound::new(glyph, button), label))
}

/// The icon determines the hit bounds; the painted tile may extend past them.
pub(crate) fn find_arrow<'a, M: Clone + 'a>(
    icon: Element<'a, M>,
    message: Option<M>,
    scale: BarScale,
) -> Element<'a, M> {
    let enabled = message.is_some();
    let tile = Tile {
        width: scale.points(21.),
        height: scale.points(20.),
        radius: scale.points(7.),
        outset: None,
        ink: None,
        #[cfg(target_os = "macos")]
        heading: None,
        tail: 0.,
        active: false,
        enabled,
        held: false,
    };
    button(iced::widget::stack![icon].push_under(Element::new(tile)))
        .padding(0)
        .on_press_maybe(message)
        .style(move |theme, _| button::Style {
            text_color: if enabled { ink(theme) } else { muted(theme) },
            ..Default::default()
        })
        .into()
}

/// Wraps a document title control so dragging it (`>= 6 pt`) initiates a
/// native file copy drag while clicking (`< 6 pt`) triggers the button as usual.
pub(crate) fn title_drag<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    on_drag: Option<M>,
) -> Element<'a, M> {
    Element::new(tile::TitleDrag::new(content, on_drag))
}

/// Paint under the filename without moving either line or the click target.
#[cfg(target_os = "macos")]
pub(crate) fn title_tile<'a, M: 'a>(
    heading: Element<'a, M>,
    active: bool,
    scale: BarScale,
    ink: HeadingInk,
) -> Element<'a, M> {
    let pointer = std::rc::Rc::new(std::cell::Cell::new(tile::TileState::default()));
    iced::widget::stack![heading, tile::heading_pointer(pointer.clone(), ink)]
        .push_under(Element::new(Tile {
            width: 0.,
            height: 0.,
            radius: if scale == BarScale::Standard { 6. } else { 7. },
            outset: Some(iced::Padding::from([3., 6.])),
            ink: Some(ink),
            heading: Some(pointer),
            tail: 0.,
            active,
            enabled: true,
            held: false,
        }))
        .into()
}

/// Paint a crisp input pill directly behind the focused page number digits
/// without shifting surrounding text horizontally or vertically.
#[cfg(target_os = "macos")]
pub(crate) fn page_input_pill<'a, M: 'a>(
    field: Element<'a, M>,
    focused: bool,
    left: f32,
    right: f32,
) -> Element<'a, M> {
    iced::widget::stack![field]
        .push_under(Element::new(tile::PagePill {
            focused,
            left,
            right,
        }))
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GhostColors {
    pub border: Color,
    pub back: Color,
    pub shadow: Color,
    pub blur: f32,
    pub accent: Color,
    pub ring: Color,
    pub count: Color,
}

pub(crate) fn drag_ghost_colors(theme: &Theme) -> GhostColors {
    let dark = theme.extended_palette().is_dark;
    GhostColors {
        border: tone(theme, 0x1c1e21, 0xffffff).scale_alpha(0.14),
        back: tone(theme, 0xffffff, 0x2b2d31),
        shadow: if dark {
            Color::BLACK.scale_alpha(0.55)
        } else {
            Color::BLACK.scale_alpha(0.18)
        },
        blur: if dark { 18. } else { 16. },
        accent: accent(theme),
        ring: crate::ui::Scheme::of(theme).chrome,
        count: tone(theme, 0xffffff, 0x1a1b1d),
    }
}

pub(crate) fn sidebar_row_style(t: &Theme, status: button::Status, current: bool) -> button::Style {
    let s = crate::ui::Scheme::of(t);
    let background = if current {
        Some(s.secondary_container.into())
    } else {
        match status {
            button::Status::Hovered => Some(s.hover.into()),
            button::Status::Pressed => Some(s.pressed.into()),
            _ => None,
        }
    };
    button::Style {
        background,
        text_color: s.on_surface,
        border: iced::border::rounded(8),
        ..Default::default()
    }
}

/// The fill and edge of the row a side list is at, in an outline or the
/// search results: those of the chosen file on Start (wish 272).
pub fn picked_row(t: &Theme) -> (Option<iced::Background>, iced::Border) {
    let s = crate::ui::Scheme::of(t);
    (
        Some(s.tool_sel.into()),
        iced::border::rounded(8)
            .width(1)
            .color(crate::ui::style::picked_outline(&s, s.chrome)),
    )
}

pub(crate) fn search_drop_surface(t: &Theme, scale: BarScale) -> container::Style {
    let dark = t.extended_palette().is_dark;
    paper(t)
        .color(ink(t))
        .border(
            iced::border::rounded(scale.points(8.) + 6.)
                .width(1.)
                .color(hairline(t)),
        )
        .shadow(iced::Shadow {
            color: if dark {
                Color::BLACK.scale_alpha(0.40)
            } else {
                Color::BLACK.scale_alpha(0.12)
            },
            offset: iced::Vector::new(0., 3.),
            blur_radius: if dark { 12. } else { 10. },
        })
}

pub fn choice_style(t: &Theme, status: button::Status, selected: bool) -> button::Style {
    use button::Status::*;
    let s = crate::ui::Scheme::of(t);
    button::Style {
        background: match (selected, status) {
            (true, Hovered) => Some(s.pressed.into()),
            (true, Pressed) => Some(s.pressed.into()),
            (true, _) => Some(s.tool_sel.into()),
            (false, Hovered) => Some(s.hover.into()),
            (false, Pressed) => Some(s.pressed.into()),
            (false, _) => None,
        },
        text_color: if status == button::Status::Disabled {
            s.disabled
        } else if selected {
            s.primary
        } else {
            s.on_surface_variant
        },
        border: iced::border::rounded(7),
        ..Default::default()
    }
}

pub fn menu_row_style(t: &Theme, status: button::Status, open: bool) -> button::Style {
    use button::Status::*;
    let s = crate::ui::Scheme::of(t);
    let fill = match status {
        Disabled => None,
        Pressed => Some(s.pressed),
        Hovered => Some(s.hover),
        Active if open => Some(s.hover),
        Active => None,
    };
    button::Style {
        background: fill.map(Into::into),
        text_color: if status == Disabled {
            s.disabled
        } else if fill.is_some() {
            s.on_surface
        } else {
            s.on_surface_variant
        },
        border: iced::border::rounded(6),
        ..Default::default()
    }
}

/// The 1-point edge of the chosen segment in dark mode: the hint colour
/// blended 70% over the segment well, at least 3:1 against the well. (The
/// chosen fill alone, a shade off the well, was 1.07:1 and vanished.)
pub fn chosen_segment_edge(t: &Theme) -> Color {
    let s = crate::ui::Scheme::of(t);
    let (hint, well) = (s.hint, s.surface_container_highest);
    let mix = |a: f32, b: f32| a * 0.7 + b * 0.3;
    Color::from_rgb(
        mix(hint.r, well.r),
        mix(hint.g, well.g),
        mix(hint.b, well.b),
    )
}

pub(crate) fn segment_style(t: &Theme, status: button::Status, chosen: bool) -> button::Style {
    use button::Status::*;
    let s = crate::ui::Scheme::of(t);
    let fill = match (chosen, status) {
        (true, Pressed) => Some(s.pressed),
        (true, _) if s.dark => Some(s.tool_sel),
        (true, _) => Some(s.menu),
        (false, Pressed) => Some(s.pressed),
        (false, Hovered) => Some(s.hover),
        (false, _) => None,
    };
    let style = button::Style {
        background: fill.map(Into::into),
        text_color: if chosen {
            s.primary
        } else if fill.is_some() {
            s.on_surface
        } else {
            s.on_surface_variant
        },
        border: if chosen && s.dark {
            iced::border::rounded(7).width(1).color(chosen_segment_edge(t))
        } else {
            iced::border::rounded(7)
        },
        shadow: if chosen {
            iced::Shadow {
                color: Color::BLACK.scale_alpha(if s.dark { 0.22 } else { 0.08 }),
                offset: iced::Vector::new(0., 1.),
                blur_radius: 2.,
            }
        } else {
            Default::default()
        },
        ..Default::default()
    };
    pill::resting(style, chosen)
}

pub fn menu_fill(t: &Theme) -> Color {
    crate::ui::Scheme::of(t).menu
}

/// The Rename popover is one card in every format: the menu surface
/// ([`menu_surface`], 12 pt corners), this padding, this gap between the
/// name field and the line under it, and this field outline.
pub const NAME_POPOVER_PADDING: f32 = 12.0;
pub const NAME_POPOVER_GAP: f32 = 8.0;
/// The editable name field's accent outline strength (55%).
pub const NAME_FIELD_BORDER_ALPHA: f32 = 0.55;

/// The Rename field's outline: the accent at 55% while it can be edited,
/// the faint search outline while the file is being renamed.
pub fn name_field_border(t: &Theme, editable: bool) -> Color {
    if editable {
        accent(t).scale_alpha(NAME_FIELD_BORDER_ALPHA)
    } else {
        search_outline(t)
    }
}

pub fn menu_surface(t: &Theme) -> container::Style {
    container::Style::default()
        .background(menu_fill(t))
        .color(ink(t))
        .border(iced::border::rounded(12).width(1).color(hairline(t)))
        .shadow(iced::Shadow {
            color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                0.45
            } else {
                0.14
            }),
            offset: iced::Vector::new(0., 4.),
            blur_radius: 12.,
        })
}

/// The photo and Markdown layouts have no drawn replacement. Match only
/// the shared glyphs and keep their established hit areas and overflow.
pub fn document_tool<'a, M: Clone + 'a>(
    icon: crate::ui::Icon,
    name: String,
    selected: bool,
    action: Option<M>,
) -> Element<'a, M> {
    use crate::ui::{Icon, component};
    #[cfg(target_os = "macos")]
    {
        let glyph = match icon {
            Icon::LeftPanelOpen | Icon::LeftPanelClose => Some(Glyph::Sidebar),
            Icon::FitPage => Some(Glyph::Page),
            Icon::RotateRight => Some(Glyph::Rotate),
            Icon::EditDocument => Some(Glyph::Pen),
            Icon::Info => Some(Glyph::Info),
            Icon::SmartToy => Some(Glyph::Assistant),
            _ => None,
        };
        if let Some(glyph) = glyph {
            return glyph_button(
                glyph,
                name,
                action,
                selected,
                component::TOOL_WIDTH - glyph.width(),
            );
        }
    }
    let tool = match action {
        Some(msg) if selected => component::toggle_tool(icon, name, true, msg),
        msg => component::tool(icon, name, msg),
    };
    crate::ui::drag_region::no_drag(tool)
}

pub fn document_toolbar<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    use crate::ui::component;
    #[cfg(target_os = "macos")]
    if !component::floating_bars_enabled() {
        // Keep the same 56-point viewport boundary on both document types.
        return container(
            container(content)
                .padding([0, 8])
                .width(Length::Fill)
                .height(46)
                .align_y(Center),
        )
        .width(Length::Fill)
        .height(component::TOOLBAR_HEIGHT)
        .style(paper)
        .into();
    }
    component::toolbar(content)
}

/// The Markdown find field keeps its match counter, movement commands and
/// editable input. It uses the PDF reader's field artwork and shortcut hint.
pub fn document_search<'a, M: Clone + 'a>(
    input: iced::widget::text_input::TextInput<'a, M>,
    trailing: Vec<Element<'a, M>>,
    width: f32,
    empty: bool,
) -> Element<'a, M> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = empty;
        crate::ui::component::search_bar(input, trailing, width)
    }
    #[cfg(target_os = "macos")]
    {
        let mut row = iced::widget::row![
            Glyph::Search.image(),
            input
                .size(11.5)
                .padding(0)
                .width(Length::Fill)
                .style(|theme, status| iced::widget::text_input::Style {
                    icon: field_hint(theme),
                    placeholder: field_hint(theme),
                    selection: accent(theme).scale_alpha(if theme.extended_palette().is_dark {
                        0.36
                    } else {
                        0.27
                    }),
                    ..crate::ui::style::bare_field(theme, status)
                })
        ]
        .align_y(Center)
        .spacing(5);
        if empty {
            if let Some(keys) = crate::shortcuts::label(crate::shortcuts::Action::Find) {
                row = row.push(text(keys).size(10.5));
            }
        } else {
            row = row.extend(trailing);
        }
        hover(
            container(row)
                .width(width)
                .height(28)
                .align_y(Center)
                .padding([0, 8])
                .clip(true)
                .style(|theme| {
                    container::Style::default()
                        .background(field(theme))
                        .color(field_hint(theme))
                        .border(
                            iced::border::rounded(8)
                                .width(1)
                                .color(search_outline(theme)),
                        )
                }),
            crate::fl!("markdown-search"),
        )
    }
}

/// The height of a window's tab row, drawn right under the bar.
pub const TAB_ROW_HEIGHT: f32 = 32.;

/// Shortens a filename while keeping a steady suffix and its extension.
pub fn fit_name(content: &str, fits: impl FnMut(&str) -> bool) -> String {
    fit_filename(content, fits)
}

/// In a compact file menu, keep the distinguishing part (a folder or
/// section) visible even when the name alone would fill the row.
pub fn file_label(name: &str, detail: Option<&str>, size: f32, room: f32) -> (String, bool) {
    let width = |s: &str| document::measure(s, size, crate::ui::font::TEXT).ceil() + 1.;
    let Some(detail) = detail.filter(|s| !s.is_empty()) else {
        let label = fit_name(name, |s| width(s) <= room);
        let shortened = label != name;
        return (label, shortened);
    };
    fit_name_and_detail(name, detail, room, width)
}

/// Fit a filename and its distinguishing caption in the row's own font.
pub fn fit_name_and_detail(
    name: &str,
    detail: &str,
    room: f32,
    width: impl Fn(&str) -> f32,
) -> (String, bool) {
    let full = format!("{name} — {detail}");
    if width(&full) <= room {
        return (full, false);
    }
    // Share the space when both parts are long. A short file name leaves
    // the rest to the folder or section.
    let budget = (room - width(name) - width(" — ")).max(room * 0.5);
    let caption = fit_name(detail, |s| width(s) <= budget);
    let suffix = format!(" — {caption}");
    let available = room - width(&suffix);
    let prefix = fit_name(name, |s| width(s) <= available);
    (format!("{prefix}{suffix}"), true)
}

/// A tab's name, shortened as a title is (wish #203): its first letter
/// stays, so tabs of similar files still say which is which.
pub fn fit_tab_name(content: &str, fits: impl FnMut(&str) -> bool) -> String {
    fit_filename(content, fits)
}

fn fit_filename(content: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;

    if fits(content) {
        return content.to_owned();
    }
    if !fits("…") {
        return String::new();
    }
    let boundaries: Vec<_> = content
        .grapheme_indices(true)
        .map(|(start, _)| start)
        .chain(std::iter::once(content.len()))
        .collect();
    let count = boundaries.len() - 1;
    let extension = content
        .rfind('.')
        .filter(|&dot| dot > 0 && dot + 1 < content.len())
        .and_then(|dot| boundaries.binary_search(&dot).ok())
        .map_or(0, |stem| count - stem);
    let stem_end = count - extension;
    let last_word = (0..stem_end)
        .rev()
        .find(|&i| {
            content[boundaries[i]..boundaries[i + 1]].chars().any(|c| {
                c.is_whitespace()
                    || matches!(c, '_' | '-' | '–' | '—' | '(' | '[' | '{' | ',' | ';')
            })
        })
        .map_or(stem_end, |i| stem_end - i - 1);
    let word = if (1..=12).contains(&last_word) {
        last_word
    } else {
        6
    };
    let floor = (extension + stem_end.min(3)).min(count.saturating_sub(1));
    let tail = (extension + word.max(stem_end.min(3))).min(count.saturating_sub(1));
    let elide = |head: usize, tail: usize| {
        let prefix = content[..boundaries[head]].trim_end();
        let suffix = content[boundaries[count - tail]..].trim_start();
        format!("{prefix}…{suffix}")
    };
    // Keep the name's first letter where it can stay, giving up stem
    // letters before the head ("L…t.pdf" rather than "…ort.pdf"), so a
    // shortened name still says which file it is. Narrower still, only the
    // shortest ending shows, so as the room grows the name changes in one
    // place at a time: "…t.pdf", "L…t.pdf", "L…rt.pdf", "L…ort.pdf".
    if floor > 0 && count >= 3 && !fits(&elide(1, floor)) {
        let least = (extension + 1).min(floor);
        for n in (least..floor).rev() {
            let headed = elide(1, n);
            if fits(&headed) {
                return headed;
            }
        }
        let bare = elide(0, least);
        return if fits(&bare) { bare } else { "…".into() };
    }
    let mut shown = elide(0, floor);
    if !fits(&shown) {
        return "…".into();
    }
    let tail = tail.min(count.saturating_sub(2));
    for n in floor..=tail {
        let next = elide(1, n);
        if !fits(&next) {
            return shown;
        }
        shown = next;
    }
    // The tail is now fixed. Find the longest head that fits without shaping
    // every prefix of a potentially long filename.
    if floor > tail {
        return shown;
    }
    let mut low = 1;
    let mut high = count - tail - 1;
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(&elide(middle, tail)) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    if low == 1 { shown } else { elide(low, tail) }
}

pub(crate) fn note_ghost_surface(theme: &Theme) -> container::Style {
    let mut style = menu_surface(theme);
    style.background = Some(menu_fill(theme).scale_alpha(0.94).into());
    style.shadow = iced::Shadow {
        color: Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
            0.45
        } else {
            0.14
        }),
        offset: iced::Vector::new(0., 4.),
        blur_radius: 12.,
    };
    style
}

#[cfg(test)]
mod find_marks_tests;

#[cfg(test)]
mod light_icon_tests {
    use super::*;

    /// A typical line thickness in points: the 30th percentile of the
    /// coverage summed across each separate stretch of ink, along every row
    /// and column of the 2x mask.
    #[cfg(target_os = "macos")]
    fn line(mask: &[u8]) -> f32 {
        let (w, h) = (mask[0] as usize, mask[1] as usize);
        let at = |x: usize, y: usize| mask[2 + y * w + x] as f32;
        let mut runs = vec![];
        let mut scan = |values: &mut dyn Iterator<Item = f32>| {
            let mut sum = 0.;
            for v in values.chain(std::iter::once(0.)) {
                if v > 10. {
                    sum += v;
                } else if sum > 0. {
                    runs.push(sum / 255.);
                    sum = 0.;
                }
            }
        };
        for y in 0..h {
            scan(&mut (0..w).map(|x| at(x, y)));
        }
        for x in 0..w {
            scan(&mut (0..h).map(|y| at(x, y)));
        }
        runs.retain(|&r| r > 0.8);
        runs.sort_by(f32::total_cmp);
        runs[runs.len() * 3 / 10] / 2.
    }

    #[cfg(target_os = "macos")]
    fn ink_box(mask: &[u8]) -> (usize, usize, usize) {
        let (w, h) = (mask[0] as usize, mask[1] as usize);
        let solid = |x: usize, y: usize| mask[2 + y * w + x] > 40;
        let rows: Vec<_> = (0..h).filter(|&y| (0..w).any(|x| solid(x, y))).collect();
        let cols: Vec<_> = (0..w).filter(|&x| (0..h).any(|y| solid(x, y))).collect();
        let (top, bottom) = (rows[0], *rows.last().unwrap());
        (
            bottom - top + 1,
            cols.last().unwrap() - cols[0] + 1,
            top + bottom,
        )
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn window_icons_are_lighter_at_round_fives_drawn_size() {
        // Round 5's line (points) and solid-ink box (2x pixels: height,
        // width, top + bottom row) for each enlarged icon.
        for (glyph, round_five_line, (height, width, centre)) in [
            (Glyph::Sidebar, 1.72, (33_usize, 41_usize, 68_usize)),
            (Glyph::Back, 2.23, (31, 18, 68)),
            (Glyph::Forward, 2.25, (32, 18, 69)),
            (Glyph::Search, 1.20, (28, 27, 69)),
            (Glyph::Assistant, 1.49, (39, 41, 66)),
            (Glyph::Width, 1.45, (35, 34, 70)),
            (Glyph::Page, 1.45, (35, 34, 70)),
            (Glyph::Rotate, 1.94, (39, 33, 64)),
            (Glyph::RotateLeft, 1.94, (39, 33, 64)),
            (Glyph::Pen, 2.42, (36, 36, 69)),
            (Glyph::Info, 1.59, (38, 38, 67)),
            (Glyph::Share, 1.48, (42, 34, 63)),
            (Glyph::Bookmark, 1.49, (42, 26, 67)),
            (Glyph::Undo, 1.74, (36, 36, 69)),
            (Glyph::Redo, 1.74, (36, 36, 69)),
        ] {
            let mask = glyph.mask(BarScale::Windowed).expect("window mask");
            let now = line(mask);
            assert!(
                now <= 0.85 * round_five_line,
                "{glyph:?}: {now} points, was {round_five_line}"
            );
            assert!(
                (0.90..=1.45).contains(&now)
                    || glyph == Glyph::Back
                    || glyph == Glyph::Forward
                    || glyph == Glyph::Pen,
                "{glyph:?}: {now} points"
            );
            let (h, w, c) = ink_box(mask);
            assert!(
                height.abs_diff(h) <= 3 && width.abs_diff(w) <= 3,
                "{glyph:?}: {h}x{w}, was {height}x{width}"
            );
            assert!(
                centre.abs_diff(c) <= 3,
                "{glyph:?}: centre {c}, was {centre}"
            );
        }
        // More keeps its three dots, smaller like Apple's light ellipsis.
        let (h, _, _) = ink_box(Glyph::More.mask(BarScale::Windowed).expect("More mask"));
        assert!(h < 9, "{h}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_two_zoom_symbols_share_their_neighbours_size_weight_and_centre() {
        for glyph in [Glyph::ZoomOut, Glyph::ZoomIn] {
            let mask = glyph.mask(BarScale::Windowed).expect("window mask");
            let (height, _, centre) = ink_box(mask);
            assert!(
                height.abs_diff(40) <= 2 && centre.abs_diff(67) <= 2,
                "{glyph:?}: ({height}, {centre}) drifted too far from (40, 67)"
            );
            assert!(
                (1.0..=1.55).contains(&line(mask)),
                "{glyph:?}: {} pt",
                line(mask)
            );
        }
    }

    fn relative_luminance(color: Color) -> f64 {
        let linear = |channel: f32| {
            let c = f64::from(channel);
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast_ratio(a: Color, b: Color) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn document_reading_text_and_controls_meet_the_design_contrast() {
        for dark in [false, true] {
            let theme = crate::ui::scheme::theme(
                "Reading".into(),
                Color::from_rgb8(184, 87, 59),
                dark,
                true,
            );
            let scheme = crate::ui::Scheme::of(&theme);
            let bar_bg = scheme.chrome;
            let page_bg = scheme.surface_container_low;
            let body = tone(&theme, 0x2e3238, 0xe1e3e8);
            let code = scheme.surface_container_highest;
            let well = field(&theme);
            let menu = menu_fill(&theme);
            let selected = document::selected(&theme);
            let selection = selection_fill(&theme);
            for (label, foreground, background) in [
                ("body", body, page_bg),
                ("heading", title(&theme), bar_bg),
                ("subtitle", paper_hint(&theme), bar_bg),
                ("outline", ink(&theme), bar_bg),
                ("selected outline", document::link(&theme), selected),
                ("link", document::link(&theme), page_bg),
                ("search", field_hint(&theme), well),
                ("code", body, code),
                ("code comments", field_hint(&theme), code),
                (
                    "primary cta",
                    cta_ink(&theme),
                    cta_fill(&theme, button::Status::Active),
                ),
                ("accent badge", scheme.on_primary, accent(&theme)),
                (
                    "current match",
                    search_match_ink(&theme),
                    search_match(&theme, true),
                ),
                ("other matches", body, search_match(&theme, false)),
                ("table header", title(&theme), well),
                ("menu item", ink(&theme), menu),
                ("menu labels", document::menu_hint(&theme), menu),
                ("stepper", title(&theme), well),
                ("selected number", title(&theme), selection),
            ] {
                let ratio = contrast_ratio(foreground, background);
                assert!(ratio >= 4.5, "{label}, dark={dark}: {ratio:.3}");
            }
        }
    }

    #[test]
    fn small_text_hints_sit_just_above_four_point_five_contrast_in_both_themes() {
        for dark in [false, true] {
            let theme = crate::ui::scheme::theme(
                "Reading".into(),
                Color::from_rgb8(184, 87, 59),
                dark,
                true,
            );
            let scheme = crate::ui::Scheme::of(&theme);
            let bar_bg = scheme.chrome;
            let field_bg = field(&theme);
            let paper_ratio = contrast_ratio(paper_hint(&theme), bar_bg);
            let field_ratio = contrast_ratio(field_hint(&theme), field_bg);
            assert!(
                paper_ratio >= 4.5,
                "dark={dark}: paper_hint contrast {paper_ratio:.3} should be >= 4.5"
            );
            assert!(
                field_ratio >= 4.5,
                "dark={dark}: field_hint contrast {field_ratio:.3} should be >= 4.5"
            );
            let expected_muted = if dark {
                Color::from_rgb8(0x65, 0x5e, 0x57)
            } else {
                Color::from_rgb8(0xa2, 0x99, 0x8e)
            };
            assert_eq!(muted(&theme), expected_muted);
        }
    }
}

#[cfg(test)]
mod fit_name_tests {
    use super::fit_name;

    /// Found by the wish 188 checker: with little room a name such as
    /// "Lab Report.pdf" was shortened to "…ort.pdf", losing its first
    /// letter. The first letter now stays, and stem letters go first.
    #[test]
    fn a_shortened_name_keeps_its_first_letter_where_it_fits() {
        let fits = |room: usize| move |text: &str| text.chars().count() <= room;
        assert_eq!(fit_name("Lab Report.pdf", fits(8)), "L…rt.pdf");
        assert_eq!(fit_name("Lab Report.pdf", fits(7)), "L…t.pdf");
        // Roomier, as before: the first letter and more of the end.
        assert_eq!(fit_name("Lab Report.pdf", fits(9)), "L…ort.pdf");
        // Narrower: the shortest ending alone, then the ellipsis alone.
        assert_eq!(fit_name("Lab Report.pdf", fits(6)), "…t.pdf");
        assert_eq!(fit_name("Lab Report.pdf", fits(1)), "…");
    }

    /// Wish #203: tab names kept a whole last word over the first letter,
    /// so five tabs could read "…Section.md", "…Lab.svg" and "…Diagram.svg".
    /// Done when: with five tabs open in a narrow window, every shortened
    /// tab name starts with its first letter, as the title does.
    #[test]
    fn a_shortened_tab_name_keeps_its_first_letter_like_the_title() {
        use super::fit_tab_name;
        for name in [
            "Week 14 Metabolism Section.md",
            "Week 14 Field Photo Lab.png",
            "Week 14 Cell Diagram Lab.svg",
        ] {
            let first = name.chars().next().unwrap();
            for room in 7..name.chars().count() {
                let fits = |text: &str| text.chars().count() <= room;
                let shown = fit_tab_name(name, fits);
                assert!(shown.starts_with(first), "{name} in {room}: {shown}");
                assert_eq!(shown, fit_name(name, fits), "tabs shorten as titles do");
            }
        }
    }
}
