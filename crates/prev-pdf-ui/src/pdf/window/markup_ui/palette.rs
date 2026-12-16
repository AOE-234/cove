use prev_pdf::annotation::Rgb;
use prev_store::settings::{CREAM_CORAL, GRADING_RED, SUN_YELLOW};

pub(super) type Swatches = [(Rgb, &'static str)];

/// Apple Notes / Apple PencilKit default 5-color ink palette (Light sRGB values).
pub(super) const INK: [(Rgb, &str); 5] = [
    (Rgb::from_rgb8(0x00, 0x00, 0x00), "Black"),
    (Rgb::from_rgb8(0x00, 0x7a, 0xff), "Blue"),
    (Rgb::from_rgb8(0x34, 0xc7, 0x59), "Green"),
    (Rgb::from_rgb8(0xff, 0xcc, 0x00), "Yellow"),
    (Rgb::from_channels(GRADING_RED), "Red"),
];

/// Apple Pencil highlighter tints (>= 13:1 with black text under Multiply).
pub(super) const HIGHLIGHTS: [(Rgb, &str); 5] = [
    (Rgb::from_channels(SUN_YELLOW), "Yellow"),
    (Rgb::from_rgb8(0xa4, 0xe6, 0xb4), "Green"),
    (Rgb::from_rgb8(0xa6, 0xd0, 0xff), "Blue"),
    (Rgb::from_rgb8(0xff, 0xc0, 0xbd), "Pink"),
    (Rgb::from_rgb8(0xff, 0xd5, 0x99), "Orange"),
];

/// Legible underline / strikethrough colors derived from Apple Pencil defaults.
pub(super) const LINES: [(Rgb, &str); 4] = [INK[4], INK[1], INK[2], INK[0]];

/// Legible text annotation colors (omits yellow-on-white for readability).
pub(super) const TEXT: [(Rgb, &str); 4] = [INK[0], INK[1], INK[4], INK[2]];

/// Cheerful note colors used identically in Light and Dark (>= 5:1 with #1C1E21 text).
pub(in crate::pdf) const NOTES: [(Rgb, &str); 6] = [
    (Rgb::from_channels(CREAM_CORAL), "Cove Coral"),
    (Rgb::from_rgb8(0xf7, 0xb5, 0x00), "Sunflower"),
    (Rgb::from_rgb8(0x2f, 0xb3, 0x6a), "Leaf"),
    (Rgb::from_rgb8(0x3b, 0x8f, 0xf0), "Sky Blue"),
    (Rgb::from_rgb8(0x9e, 0x78, 0xf2), "Violet"),
    (Rgb::from_rgb8(0xef, 0x5f, 0xa0), "Pink"),
];

/// High-contrast 1 pt page-icon border strokes for the 6 note colors (>= 4.1:1 on white).
pub(in crate::pdf) const NOTE_STROKES: [Rgb; 6] = [
    Rgb::from_rgb8(0xa0, 0x22, 0x01),
    Rgb::from_rgb8(0xa2, 0x75, 0x03),
    Rgb::from_rgb8(0x02, 0x6a, 0x38),
    Rgb::from_rgb8(0x00, 0x4e, 0x97),
    Rgb::from_rgb8(0x63, 0x37, 0xab),
    Rgb::from_rgb8(0xa2, 0x07, 0x5f),
];

/// Legacy v1 note RGBs so existing saved PDF annotations keep their exact
/// stored color while still matching their slot for UI selection and contrast.
const LEGACY_NOTES: [Rgb; 6] = [
    Rgb::from_rgb8(0xb8, 0x57, 0x3b),
    Rgb::from_rgb8(0xa0, 0x66, 0x0f),
    Rgb::from_rgb8(0x2f, 0x7d, 0x5b),
    Rgb::from_rgb8(0x2f, 0x5f, 0xbf),
    Rgb::from_rgb8(0x7a, 0x4f, 0xa3),
    Rgb::from_rgb8(0x4f, 0x4a, 0x45),
];

use iced::widget::{button, container, space};
use iced::{Color, Element};

use super::{Message, bar, to_color};

pub(in crate::pdf) fn dot<'a>(
    color: Rgb,
    selected: bool,
    diameter: f32,
    cell: f32,
    ring: f32,
    message: Message,
    label: String,
) -> Element<'a, Message> {
    color_cell(
        move |_| to_color(color),
        selected,
        diameter,
        cell,
        ring,
        false,
        message,
        label,
    )
}

pub(super) fn swatch_border(fill: Color, theme: &iced::Theme, radius: f32) -> iced::Border {
    let dark = theme.extended_palette().is_dark;
    let bg = bar::menu_fill(theme);
    let la = relative_luminance(fill);
    let lb = relative_luminance(bg);
    let contrast = (la.max(lb) + 0.05) / (la.min(lb) + 0.05);
    // Unselected color swatches have NO black/dark outline.
    // Only when a swatch would otherwise vanish into its menu
    // surface (pure-black dot on Espresso dark surface, or pure-white
    // fill on light surface) add a delicate surface-contrasting rim.
    let (width, color) = if dark && contrast < 2.2 {
        (1.0, Color::WHITE.scale_alpha(0.50))
    } else if !dark && contrast < 1.15 {
        (0.75, Color::BLACK.scale_alpha(0.14))
    } else {
        (0.0, Color::TRANSPARENT)
    };
    iced::border::rounded(radius).width(width).color(color)
}

#[expect(
    clippy::too_many_arguments,
    reason = "A colour cell binds the swatch, selection state and pointer actions"
)]
pub(super) fn color_cell<'a>(
    paint: impl Fn(&iced::Theme) -> Color + 'static + Copy,
    selected: bool,
    diameter: f32,
    cell: f32,
    ring: f32,
    square: bool,
    message: Message,
    label: String,
) -> Element<'a, Message> {
    let sample = container(space())
        .width(diameter)
        .height(diameter)
        .style(move |theme| {
            let fill = paint(theme);
            let radius = if square { 3.0 } else { diameter / 2.0 };
            container::Style::default()
                .background(fill)
                .border(swatch_border(fill, theme, radius))
        });
    let value = button(container(sample).center(cell))
        .width(cell)
        .height(cell)
        .padding(0)
        .on_press(message)
        .style(move |theme, status| {
            let mut style = bar::choice_style(theme, status, false);
            if selected {
                style.border = iced::border::rounded(if square { 5.0 } else { cell / 2.0 })
                    .width(ring)
                    .color(bar::title(theme));
            }
            style
        });
    bar::hover(value, label)
}

pub(super) fn static_dot(color: Rgb, chosen: bool, diameter: f32) -> Element<'static, Message> {
    let fill = to_color(color);
    let inner =
        container(space())
            .width(diameter)
            .height(diameter)
            .style(move |theme: &iced::Theme| {
                container::Style::default()
                    .background(fill)
                    .border(swatch_border(fill, theme, diameter / 2.0))
            });
    if chosen {
        let cell = diameter + 5.0;
        container(inner)
            .center(cell)
            .style(move |theme: &iced::Theme| {
                container::Style::default().border(
                    iced::border::rounded(cell / 2.0)
                        .width(1.5)
                        .color(bar::title(theme)),
                )
            })
            .into()
    } else {
        inner.into()
    }
}

pub(super) fn static_square(color: Rgb, chosen: bool) -> Element<'static, Message> {
    let fill = to_color(color);
    let inner = container(space())
        .width(13)
        .height(13)
        .style(move |t: &iced::Theme| {
            let dark = t.extended_palette().is_dark;
            let la = relative_luminance(fill);
            let lb = relative_luminance(bar::menu_fill(t));
            let contrast = (la.max(lb) + 0.05) / (la.min(lb) + 0.05);
            let border = if !chosen && dark && contrast < 2.2 {
                iced::border::rounded(3.0)
                    .width(1.0)
                    .color(Color::WHITE.scale_alpha(0.50))
            } else if !chosen && !dark && contrast < 1.15 {
                iced::border::rounded(3.0)
                    .width(0.85)
                    .color(bar::ink(t).scale_alpha(0.24))
            } else {
                iced::border::rounded(3.0)
            };
            container::Style::default().background(fill).border(border)
        });
    let face: Element<'static, Message> = if chosen {
        container(inner)
            .padding(1.5)
            .style(|t| {
                container::Style::default()
                    .background(bar::menu_fill(t))
                    .border(iced::border::rounded(4.5).width(1.75).color(bar::title(t)))
            })
            .into()
    } else {
        inner.into()
    };
    container(face).center(20.0).into()
}

pub(in crate::pdf) fn note_dot(color: Rgb, _theme: &iced::Theme) -> Color {
    to_color(color)
}

pub(in crate::pdf) fn note_index(color: Rgb) -> Option<usize> {
    NOTES
        .iter()
        .position(|(value, _)| value.channels() == color.channels())
        .or_else(|| {
            LEGACY_NOTES
                .iter()
                .position(|value| value.channels() == color.channels())
        })
}

pub(in crate::pdf) fn note_page_stroke(color: Rgb) -> Rgb {
    if let Some(index) = note_index(color) {
        NOTE_STROKES[index]
    } else {
        Rgb::new(
            (color.red * 0.62).clamp(0.0, 1.0),
            (color.green * 0.62).clamp(0.0, 1.0),
            (color.blue * 0.62).clamp(0.0, 1.0),
        )
    }
}

fn relative_luminance(c: Color) -> f64 {
    let lin = |x: f32| {
        let x = f64::from(x.clamp(0.0, 1.0));
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

pub(super) fn note_button_ink(color: Rgb, _theme: &iced::Theme) -> Color {
    let fill = to_color(color);
    let dark_ink = Color::from_rgb8(0x1C, 0x1E, 0x21);
    let lf = relative_luminance(fill);
    let cr_dark = (lf + 0.05) / (relative_luminance(dark_ink) + 0.05);
    let cr_white = (1.0 + 0.05) / (lf + 0.05);
    if cr_dark >= cr_white {
        dark_ink
    } else {
        Color::WHITE
    }
}

pub(super) fn note_button(color: Rgb, _theme: &iced::Theme, status: button::Status) -> Color {
    let fill = to_color(color);
    let (l, c, h) = crate::ui::scheme::oklab_lch(fill);
    match status {
        button::Status::Hovered => crate::ui::scheme::lch_color((l - 0.015).max(0.0), c, h),
        button::Status::Pressed => crate::ui::scheme::lch_color((l - 0.030).max(0.0), c, h),
        _ => fill,
    }
}
