use iced::widget::{Row, button, container, space, text};
use prev_store::settings::MarkupItem as Item;

use super::marking_row::Mark;
use super::options::{self, Glyph, choice, setting};
use super::{palette, *};

pub(super) fn label(item: Item) -> String {
    if let Some(mark) = Mark::from_item(item) {
        return mark.label();
    }
    match item {
        Item::QuickColors => crate::fl!("markup-quick-colors"),
        Item::PenColor => crate::fl!("markup-pin-pen-color"),
        Item::PenThickness => crate::fl!("markup-pin-pen-thickness"),
        Item::EraserMode => crate::fl!("markup-pin-eraser-mode"),
        Item::HighlightColor => crate::fl!("markup-pin-highlight-color"),
        Item::HighlightStyle => crate::fl!("markup-pin-highlight-style"),
        Item::TextColor => crate::fl!("markup-pin-text-color"),
        Item::TextSize => crate::fl!("markup-pin-text-size"),
        Item::NoteColor => crate::fl!("markup-note-color"),
        Item::RedactFill => crate::fl!("markup-pin-redact-fill"),
        _ => unreachable!("markup bar item"),
    }
}

pub(super) fn width(item: Item, compact: bool) -> f32 {
    if compact {
        return 65.0;
    }
    match item {
        Item::PenColor | Item::HighlightColor | Item::TextColor | Item::NoteColor => 135.0,
        Item::PenThickness => 103.0,
        Item::EraserMode => 79.0,
        Item::HighlightStyle => 127.0,
        Item::TextSize => 101.0,
        Item::RedactFill => 97.0,
        _ => unreachable!("pinned setting"),
    }
}

fn value_tip(item: Item, value: impl Into<String>) -> String {
    crate::fl!(
        "markup-setting-value",
        setting = label(item),
        value = value.into()
    )
}

fn color_choices(item: Item, viewer: &PdfViewer) -> Option<([(&'static str, Rgb); 4], Rgb)> {
    let tools = &viewer.edit;
    let selected = viewer
        .selected_annotation()
        .map(|(_, annotation)| annotation);
    let style = tools.highlight_style();
    let selected_color = |matches: fn(&Kind) -> bool, default| {
        selected
            .filter(|annotation| tools.tool == Tool::Select && matches(&annotation.kind))
            .and_then(|annotation| annotation.style.color)
            .unwrap_or(default)
    };
    let (colors, rgb) = match item {
        Item::PenColor => (
            [
                palette::INK[0],
                palette::INK[4],
                palette::INK[3],
                palette::INK[8],
            ],
            selected_color(
                |kind| matches!(kind, Kind::Ink(_)),
                Rgb::from_channels(tools.tools.pen_color),
            ),
        ),
        Item::HighlightColor => (
            if style == TextMarkup::Highlight {
                [
                    palette::HIGHLIGHTS[0],
                    palette::HIGHLIGHTS[1],
                    palette::HIGHLIGHTS[2],
                    palette::HIGHLIGHTS[3],
                ]
            } else {
                [
                    palette::LINES[0],
                    palette::LINES[3],
                    palette::LINES[2],
                    palette::LINES[5],
                ]
            },
            selected_color(
                |kind| matches!(kind, Kind::Markup { .. }),
                tools.highlight_color(style),
            ),
        ),
        Item::TextColor => (
            [
                palette::INK[8],
                palette::INK[0],
                palette::INK[4],
                palette::INK[3],
            ],
            selected
                .filter(|annotation| {
                    tools.tool == Tool::Select && annotation.kind == Kind::FreeText
                })
                .map_or(tools.text_style.text_color, |annotation| {
                    annotation.style.text_color
                }),
        ),
        Item::NoteColor => (
            [
                palette::NOTES[0],
                palette::NOTES[1],
                palette::NOTES[2],
                palette::NOTES[3],
            ],
            selected_color(|kind| kind == &Kind::Note, tools.note_color()),
        ),
        _ => return None,
    };
    Some((colors.map(|(color, name)| (name, color)), rgb))
}

fn color_setting(item: Item, viewer: &PdfViewer, rgb: Rgb) -> ToolSetting {
    match item {
        Item::PenColor => ToolSetting::PenColor(rgb),
        Item::HighlightColor => ToolSetting::HighlightColor(viewer.edit.highlight_style(), rgb),
        Item::TextColor => ToolSetting::TextColor(rgb),
        Item::NoteColor => ToolSetting::NoteColor(rgb),
        _ => unreachable!("pinned color setting"),
    }
}

pub(super) fn capsule<'a>(
    window: &PdfWindow,
    viewer: &PdfViewer,
    item: Item,
    compact: bool,
    docked: bool,
    overflow: bool,
) -> Element<'a, Message> {
    let owner = Mark::from_item(item.parent().unwrap()).unwrap();
    let menu = owner.options().unwrap();
    let active = owner.active(viewer);
    let open = window.menu == Some(menu)
        && window.markup_option_anchor == Some(item)
        && window.markup_option_in_more == overflow;
    let toggle = Message::MarkupOption(item, menu, overflow);
    let badge = badge(owner, active, 22.0);
    let badge = bar::hover(badge, label(item));
    let caret = || {
        choice(
            Glyph::Caret.view(open, 10.0, 16.0),
            10.0,
            22.0,
            false,
            toggle.clone(),
        )
    };
    let mut values = Row::new().align_y(Center).spacing(2);
    let tools = viewer.edit.tools;
    if let Some((swatches, current)) = color_choices(item, viewer) {
        let note = item == Item::NoteColor;
        let swatch_dot = |color: Rgb, selected: bool, message: Message, tip: String| {
            if note {
                palette::color_cell(
                    move |theme| palette::note_dot(color, theme),
                    selected,
                    14.,
                    20.,
                    1.5,
                    false,
                    message,
                    tip,
                )
            } else {
                palette::dot(color, selected, 14., 20., 1.5, message, tip)
            }
        };
        if compact {
            let name = [
                palette::INK.as_slice(),
                options::display_palette(viewer.edit.highlight_style()),
                palette::NOTES.as_slice(),
            ]
            .into_iter()
            .flatten()
            .find(|(color, _)| *color == current)
            .map_or_else(
                || {
                    let [r, g, b] = current.channels();
                    format!("#{r:02X}{g:02X}{b:02X}")
                },
                |(_, name)| (*name).into(),
            );
            values = values.push(swatch_dot(
                current,
                false,
                toggle.clone(),
                value_tip(item, name),
            ));
        } else {
            for (name, color) in swatches {
                values = values.push(swatch_dot(
                    color,
                    current == color,
                    setting(color_setting(item, viewer, color), true),
                    value_tip(item, name),
                ));
            }
        }
        values = values.push(caret());
    } else {
        let segment = |face, chosen, message, tip| {
            bar::hover(
                choice(
                    face,
                    if compact { 20.0 } else { 22.0 },
                    22.0,
                    chosen,
                    message,
                ),
                value_tip(item, tip),
            )
        };
        match item {
            Item::PenThickness => {
                for (index, val) in options::PEN_WIDTHS.into_iter().enumerate() {
                    let chosen = val == tools.pen_width;
                    if !compact || chosen {
                        let msg = if compact {
                            toggle.clone()
                        } else {
                            setting(ToolSetting::PenWidth(val), true)
                        };
                        values = values.push(segment(
                            Glyph::Width(val).view(chosen, 14.0, 16.0),
                            chosen && !compact,
                            msg,
                            options::pen_width_name(index),
                        ));
                    }
                }
                if compact && !options::PEN_WIDTHS.contains(&tools.pen_width) {
                    values = values.push(segment(
                        Glyph::Width(tools.pen_width).view(active, 14., 16.),
                        false,
                        toggle.clone(),
                        crate::fl!("markup-points", size = tools.pen_width),
                    ));
                }
            }
            Item::EraserMode => {
                for mode in options::MODES {
                    let chosen = tools.eraser_mode == mode;
                    if !compact || chosen {
                        let msg = if compact {
                            toggle.clone()
                        } else {
                            setting(ToolSetting::EraserMode(mode), true)
                        };
                        values = values.push(segment(
                            Glyph::Mode(mode).view(chosen, 14., 16.),
                            chosen && !compact,
                            msg,
                            options::eraser_name(mode),
                        ));
                    }
                }
            }
            Item::HighlightStyle => {
                for style in options::STYLES {
                    let (name, glyph) = markup_label(style);
                    let chosen = viewer.edit.highlight_style() == style;
                    if !compact || chosen {
                        let msg = if compact {
                            toggle.clone()
                        } else {
                            setting(ToolSetting::HighlightStyle(style), true)
                        };
                        values = values.push(segment(
                            icon::icon(glyph, 14).into(),
                            chosen && !compact,
                            msg,
                            name,
                        ));
                    }
                }
            }
            Item::TextSize => {
                let current = tools.text_size;
                let text_value = text(format!("{current}")).size(11);
                let tip = crate::fl!("markup-points", size = current);
                if compact {
                    values = values.push(segment(text_value.into(), false, toggle.clone(), tip));
                } else {
                    let sizes = options::TEXT_SIZES;
                    let lower = sizes.iter().copied().rev().find(|size| *size < current);
                    let upper = sizes.iter().copied().find(|size| *size > current);
                    let step = |glyph, size: Option<f32>, label| {
                        bar::hover(
                            button(container(text(glyph).size(12)).center(20))
                                .padding(0)
                                .style(move |t, s| bar::choice_style(t, s, false))
                                .on_press_maybe(
                                    size.map(|val| setting(ToolSetting::TextSize(val), true)),
                                ),
                            label,
                        )
                    };
                    values = values
                        .push(step("−", lower, crate::fl!("markup-text-size-smaller")))
                        .push(bar::hover(
                            container(text_value).center_x(28).center_y(22),
                            value_tip(item, tip),
                        ))
                        .push(step("+", upper, crate::fl!("markup-text-size-larger")));
                }
            }
            Item::RedactFill => {
                for fill in options::REDACT_FILLS {
                    let (rgb, name) = options::redact_swatch(fill);
                    let chosen = tools.redact_fill == fill;
                    if !compact || chosen {
                        let msg = if compact {
                            toggle.clone()
                        } else {
                            setting(ToolSetting::RedactFill(fill), true)
                        };
                        values = values.push(palette::color_cell(
                            move |_| to_color(rgb),
                            chosen && !compact,
                            14.0,
                            20.0,
                            1.5,
                            true,
                            msg,
                            value_tip(item, name),
                        ));
                    }
                }
            }
            _ => unreachable!("pinned setting"),
        }
        if compact {
            values = values.push(caret());
        }
    }
    let face = container(iced::widget::row![badge, values].align_y(Center).spacing(4))
        .padding(iced::Padding::default().left(3).right(4))
        .width(width(item, compact))
        .height(28)
        .align_y(Center)
        .style(move |theme| outline(theme, 8.0, !docked));
    if compact || color_choices(item, viewer).is_some() {
        ui::popover::popover(
            face,
            open.then(|| options::popover(menu, &viewer.edit)),
            Message::Menu(None),
        )
        .into()
    } else {
        face.into()
    }
}

pub(super) fn badge<'a>(mark: Mark, active: bool, size: f32) -> Element<'a, Message> {
    container(container(mark.glyph().image()).max_width(12).max_height(12))
        .center(size)
        .style(move |theme| {
            container::Style::default()
                .background(if active {
                    bar::document::selected(theme)
                } else {
                    bar::field(theme)
                })
                .color(if active {
                    bar::active_ink(theme)
                } else {
                    bar::ink(theme)
                })
                .border(iced::border::rounded(6))
        })
        .into()
}

pub(super) fn outline(theme: &Theme, radius: f32, visible: bool) -> container::Style {
    container::Style::default().border(
        iced::border::rounded(radius)
            .width(if visible { 1.0 } else { 0.0 })
            .color(options::hairline(theme)),
    )
}

pub(super) fn preview(item: Item, viewer: &PdfViewer) -> Element<'static, Message> {
    let Some(owner) = item.parent().and_then(Mark::from_item) else {
        return Mark::from_item(item).map_or_else(
            || icon::icon(Icon::Circle, 18).into(),
            |mark| mark.glyph().image(),
        );
    };
    let sample: Element<'_, Message> = if let Some((_, current)) = color_choices(item, viewer) {
        container(space())
            .width(11)
            .height(11)
            .style(move |_| {
                container::Style::default()
                    .background(to_color(current))
                    .border(iced::border::rounded(6))
            })
            .into()
    } else {
        let tools = viewer.edit.tools;
        match item {
            Item::PenThickness => Glyph::Width(tools.pen_width).view(false, 12., 14.),
            Item::EraserMode => Glyph::Mode(tools.eraser_mode).view(false, 12., 14.),
            Item::HighlightStyle => {
                icon::icon(markup_icon(viewer.edit.highlight_style()), 12).into()
            }
            Item::TextSize => text(format!("{}", tools.text_size)).size(10).into(),
            Item::RedactFill => {
                let (rgb, _) = options::redact_swatch(tools.redact_fill);
                container(space())
                    .width(11)
                    .height(11)
                    .style(move |_| {
                        container::Style::default()
                            .background(to_color(rgb))
                            .border(iced::border::rounded(3))
                    })
                    .into()
            }
            _ => unreachable!("pinned setting"),
        }
    };
    container(
        iced::widget::row![
            badge(owner, owner.active(viewer), 18.),
            sample,
            Glyph::Caret.view(false, 8., 12.)
        ]
        .spacing(3)
        .align_y(Center),
    )
    .padding([2, 3])
    .style(|theme| outline(theme, 7., true))
    .into()
}
