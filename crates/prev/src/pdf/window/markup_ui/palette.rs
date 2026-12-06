use prev_pdf::annotation::Rgb;
use prev_store::settings::{CREAM_CORAL, GRADING_RED, SUN_YELLOW};

pub(super) type Swatches = [(Rgb, &'static str)];

pub(super) const INK: [(Rgb, &str); 10] = [
    (Rgb::from_channels(GRADING_RED), "Grading Red"),
    (Rgb::from_channels(CREAM_CORAL), "Cream Coral"),
    (Rgb::from_rgb8(0xa0, 0x66, 0x0f), "Amber Gold"),
    (Rgb::from_rgb8(0x18, 0x79, 0x4e), "Emerald Green"),
    (Rgb::from_rgb8(0x1f, 0x5f, 0xd1), "Cobalt Blue"),
    (Rgb::from_rgb8(0x6e, 0x3f, 0xb0), "Plum Violet"),
    (Rgb::from_rgb8(0xc2, 0x18, 0x5b), "Rose"),
    (Rgb::from_rgb8(0x57, 0x53, 0x4e), "Graphite"),
    (Rgb::BLACK, "Crisp Black"),
    (Rgb::WHITE, "Paper White"),
];

pub(super) const HIGHLIGHTS: [(Rgb, &str); 6] = [
    (Rgb::from_channels(SUN_YELLOW), "Sun Yellow"),
    (Rgb::from_rgb8(0xa8, 0xe6, 0xa1), "Mint"),
    (Rgb::from_rgb8(0xa8, 0xd4, 0xff), "Sky"),
    (Rgb::from_rgb8(0xff, 0xb3, 0xd1), "Blossom"),
    (Rgb::from_rgb8(0xd4, 0xc2, 0xff), "Lavender"),
    (Rgb::from_rgb8(0xff, 0xc4, 0xa8), "Peach"),
];

pub(super) const LINES: [(Rgb, &str); 6] = [INK[0], INK[1], INK[3], INK[4], INK[5], INK[8]];

pub(super) const NOTES: [(Rgb, &str); 6] = [
    INK[1],
    INK[2],
    (Rgb::from_rgb8(0x2f, 0x7d, 0x5b), "Emerald Green"),
    (Rgb::from_rgb8(0x2f, 0x5f, 0xbf), "Cobalt Blue"),
    (Rgb::from_rgb8(0x7a, 0x4f, 0xa3), "Plum Violet"),
    (Rgb::from_rgb8(0x4f, 0x4a, 0x45), "Graphite"),
];

use iced::widget::{button, container, space};
use iced::{Color, Element};

use super::{Message, bar, to_color};

pub(super) fn dot<'a>(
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

#[allow(clippy::too_many_arguments)]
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
            container::Style::default().background(paint(theme)).border(
                iced::border::rounded(if square { 3.0 } else { diameter / 2.0 })
                    .width(1.0)
                    .color(if theme.extended_palette().is_dark {
                        Color::WHITE.scale_alpha(0.30)
                    } else {
                        Color::BLACK.scale_alpha(0.12)
                    }),
            )
        });
    let value = button(container(sample).center(cell))
        .width(cell)
        .height(cell)
        .padding(0)
        .on_press(message)
        .style(move |theme, status| {
            let mut style = bar::choice_style(theme, status, false);
            if selected {
                let fill = paint(theme);
                style.border = iced::border::rounded(if square { 5.0 } else { cell / 2.0 })
                    .width(ring)
                    .color(if fill == Color::WHITE {
                        bar::ink(theme)
                    } else {
                        fill
                    });
            }
            style
        });
    bar::hover(value, label)
}

const DARK_NOTES: [u32; 6] = [0xe8805f, 0xe0a84a, 0x6bc49a, 0x8aabf2, 0xb99ae2, 0xc2b9b0];

pub(in crate::pdf) fn note_dot(color: Rgb, theme: &iced::Theme) -> Color {
    if !theme.extended_palette().is_dark {
        return to_color(color);
    }
    note_index(color).map_or_else(
        || mix(to_color(color), 1.0, 0.25),
        |index| bar::tone(theme, DARK_NOTES[index], DARK_NOTES[index]),
    )
}

pub(super) fn note_button(color: Rgb, theme: &iced::Theme, status: button::Status) -> Color {
    let Some(index @ 1..) = note_index(color) else {
        return match status {
            button::Status::Hovered => bar::tone(theme, 0xa94c33, 0xf0947a),
            button::Status::Pressed => bar::tone(theme, 0x943e28, 0xd67354),
            _ => bar::accent(theme),
        };
    };
    let fill = note_dot(NOTES[index].0, theme);
    let target = if theme.extended_palette().is_dark {
        1.0
    } else {
        0.0
    };
    match status {
        button::Status::Hovered => mix(fill, target, 0.08),
        button::Status::Pressed => mix(fill, target, 0.16),
        _ => fill,
    }
}

fn note_index(color: Rgb) -> Option<usize> {
    NOTES
        .iter()
        .position(|(value, _)| value.channels() == color.channels())
}

fn mix(color: Color, target: f32, amount: f32) -> Color {
    let blend = |channel| channel * (1.0 - amount) + target * amount;
    Color::from_rgb(blend(color.r), blend(color.g), blend(color.b))
}
