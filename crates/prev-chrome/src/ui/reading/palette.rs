use super::*;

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
pub fn rule<'a, M: 'a>() -> container::Container<'a, M> {
    container(iced::widget::space())
        .width(iced::Fill)
        .height(1)
        .style(|t| container::Style::default().background(hairline(t)))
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
/// A sheet's main button.
pub fn cta_style(theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(cta_fill(theme, status).into()),
        text_color: cta_ink(theme),
        border: iced::border::rounded(8),
        ..Default::default()
    }
}
/// The outlined button beside it.
pub fn outlined_style(theme: &Theme, status: button::Status) -> button::Style {
    let s = crate::ui::Scheme::of(theme);
    let fill = match status {
        button::Status::Hovered => s.hover,
        button::Status::Pressed => s.pressed,
        _ => Color::TRANSPARENT,
    };
    button::Style {
        background: Some(fill.into()),
        text_color: s.on_surface,
        border: iced::border::rounded(8).width(1).color(s.outline),
        ..Default::default()
    }
}
pub fn selection_fill(theme: &Theme) -> Color {
    crate::ui::Scheme::of(theme).selection
}
/// Find's mark behind text in Markdown: warm sunlit honey for every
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

/// How Find marks matches on a PDF page. The marks lie over the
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
    /// themselves, at least 3:1 against both white and black pages.
    pub const RING: Color = Color::from_rgba(184.0 / 255.0, 58.0 / 255.0, 29.0 / 255.0, 0.95);
    pub const RING_WIDTH: f32 = 1.5;
    /// Its glow: Cove coral at 38%, blurred 10 pixels.
    pub const GLOW: Color = Color::from_rgba(224.0 / 255.0, 79.0 / 255.0, 46.0 / 255.0, 0.38);
    pub const GLOW_BLUR: f32 = 10.0;
    /// How far outside its place the ring starts when a match becomes
    /// current, and how long it takes to settle: the time the page glides
    /// to it.
    pub const FOCUS_REACH: f32 = 6.0;
    pub const FOCUS_TIME: Duration =
        Duration::from_millis((crate::ui::motion::Glide::PAGE * 1000.0) as u64);

    /// The mark around a line of matched text `line` (screen pixels): a tiny
    /// half-pixel horizontal cushion so the box never cuts into its own
    /// letters while staying clear of neighboring letters, flush
    /// vertically, with gently rounded corners.
    pub fn mark(line: Rectangle) -> (Rectangle, f32) {
        let pad_x = (line.width * 0.04).clamp(0.25, 0.75);
        let bounds = Rectangle {
            x: line.x - pad_x,
            y: line.y,
            width: line.width + 2.0 * pad_x,
            height: line.height,
        };
        let radius = (bounds.height * 0.20)
            .min(bounds.width * 0.35)
            .clamp(2.0, 5.0);
        (bounds, radius)
    }

    /// The settled bounds and corner radius for the current match's outer
    /// ring: sits outside `bounds` by `RING_WIDTH` (plus any focus-in reach)
    /// so the inward-drawn border frames the matched word without ever
    /// cutting into its letters.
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
        crate::ui::motion::eased(since, now, FOCUS_TIME.as_secs_f32())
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GhostColors {
    pub border: Color,
    pub back: Color,
    pub shadow: Color,
    pub blur: f32,
    pub accent: Color,
    pub ring: Color,
    pub count: Color,
}

pub fn drag_ghost_colors(theme: &Theme) -> GhostColors {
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

pub fn sidebar_row_style(t: &Theme, status: button::Status, current: bool) -> button::Style {
    let s = crate::ui::Scheme::of(t);
    let (background, border) = if current {
        picked_row(t)
    } else {
        let fill = match status {
            button::Status::Hovered => Some(s.hover.into()),
            button::Status::Pressed => Some(s.pressed.into()),
            _ => None,
        };
        (fill, iced::border::rounded(8))
    };
    button::Style {
        background,
        text_color: s.on_surface,
        border,
        ..Default::default()
    }
}

/// The fill and edge of the row a side list is at, in every sidebar: those of the chosen file on Start.
pub fn picked_row(t: &Theme) -> (Option<iced::Background>, iced::Border) {
    let s = crate::ui::Scheme::of(t);
    (
        Some(s.tool_sel.into()),
        iced::border::rounded(8)
            .width(1)
            .color(crate::ui::style::picked_outline(&s, s.chrome)),
    )
}

pub fn search_drop_surface(t: &Theme, scale: BarScale) -> container::Style {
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

pub fn segment_style(t: &Theme, status: button::Status, chosen: bool) -> button::Style {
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
            iced::border::rounded(7)
                .width(1)
                .color(chosen_segment_edge(t))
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
/// ([`menu_surface`], 12 pt corners), this padding and this field outline.
pub const NAME_POPOVER_PADDING: f32 = 9.0;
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
