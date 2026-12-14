use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Row, button, container, space, text};
use iced::{Point, Rectangle, Renderer, Size};
use prev_store::settings::MarkupItem as Item;

use super::marking_row::Mark;
use super::options::{self, Glyph, choice, setting};
use super::{ColorPalette, palette, *};

pub(in crate::pdf::window) fn label(item: Item) -> String {
    if let Some(mark) = Mark::from_item(item) {
        return mark.label();
    }
    match item {
        Item::Reading(_) => super::super::reading_bar::customize::Item::from_strip(item).label(),
        Item::Favorite(_) => crate::fl!("toolbar-favorites"),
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

/// Markup tools are clean arrowless pills (the reader Dec 6 rule): click when active
/// or double-click when inactive to open options.
pub(super) fn has_split(_item: Item) -> bool {
    false
}

pub(super) fn tool_pill_width(item: Item, named: bool) -> f32 {
    if matches!(item, Item::Favorite(_)) {
        return if named { 124. } else { 40. };
    }
    if named {
        (34.0 + ui::font::measure(&label(item), Type::LabelSmall)).ceil()
    } else {
        34.0
    }
}

pub(super) fn width(item: Item, compact: bool, docked: bool) -> f32 {
    if compact {
        return if docked { 30.0 } else { 52.0 };
    }
    let base: f32 = match item {
        Item::PenColor | Item::HighlightColor => 142.0,
        Item::PenThickness => 148.0,
        Item::NoteColor => 164.0,
        Item::TextColor => 122.0,
        Item::EraserMode => 79.0,
        Item::HighlightStyle => 127.0,
        Item::TextSize => 101.0,
        Item::RedactFill => 104.0,
        _ => unreachable!("pinned setting"),
    };
    if docked { (base - 24.0).max(52.0) } else { base }
}

fn value_tip(item: Item, value: impl Into<String>) -> String {
    crate::fl!(
        "markup-setting-value",
        setting = label(item),
        value = value.into()
    )
}

fn color_choices(
    window: &PdfWindow,
    item: Item,
    viewer: &PdfViewer,
) -> Option<(Vec<(&'static str, Rgb)>, Rgb)> {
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
    let resolve = |palette_id: ColorPalette, swatches: &[(Rgb, &'static str)]| {
        swatches
            .iter()
            .enumerate()
            .map(|(index, &(default_color, name))| {
                (
                    name,
                    window
                        .color_prefs
                        .resolved(palette_id, index, default_color),
                )
            })
            .collect::<Vec<_>>()
    };
    let (colors, rgb) = match item {
        Item::PenColor => (
            resolve(ColorPalette::Pen, &palette::INK),
            selected_color(
                |kind| matches!(kind, Kind::Ink(_)),
                Rgb::from_channels(tools.tools.pen_color),
            ),
        ),
        Item::HighlightColor => {
            let (palette_id, swatches): (ColorPalette, &[(Rgb, &'static str)]) =
                if style == TextMarkup::Highlight {
                    (ColorPalette::Highlight, &palette::HIGHLIGHTS)
                } else {
                    (ColorPalette::Line, &palette::LINES)
                };
            (
                resolve(palette_id, swatches),
                selected_color(
                    |kind| matches!(kind, Kind::Markup { .. }),
                    tools.highlight_color(style),
                ),
            )
        }
        Item::TextColor => (
            resolve(ColorPalette::Text, &palette::TEXT),
            selected
                .filter(|annotation| {
                    tools.tool == Tool::Select && annotation.kind == Kind::FreeText
                })
                .map_or(tools.text_style.text_color, |annotation| {
                    annotation.style.text_color
                }),
        ),
        Item::NoteColor => (
            resolve(ColorPalette::Note, &palette::NOTES),
            selected_color(|kind| kind == &Kind::Note, tools.note_color()),
        ),
        _ => return None,
    };
    Some((colors, rgb))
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
    window: &'a PdfWindow,
    viewer: &PdfViewer,
    item: Item,
    compact: bool,
    docked: bool,
    overflow: bool,
    main: bool,
) -> Element<'a, Message> {
    let owner = Mark::from_item(item.parent().unwrap()).unwrap();
    let menu = owner.options().unwrap();
    let active = owner.active(viewer);
    let open = window.menu == Some(menu)
        && window.markup_option_anchor == Some(item)
        && window.markup_option_in_more == overflow
        && window.main_markup_anchor == main;
    let toggle = if main {
        Message::MainMarkupOption(item, menu, overflow)
    } else {
        Message::MarkupOption(item, menu, overflow)
    };
    let mut values = Row::new().align_y(Center).spacing(2);
    let tools = viewer.edit.tools;
    let is_color = color_choices(window, item, viewer);
    let has_popover = compact || item == Item::PenThickness || is_color.is_some();
    if let Some((swatches, current)) = is_color {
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
                palette::TEXT.as_slice(),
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
                    current.channels() == color.channels(),
                    setting(color_setting(item, viewer, color), true),
                    value_tip(item, name),
                ));
            }
        }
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
                let formatted = options::format_pt(tools.pen_width);
                let tip = crate::fl!("markup-pen-thickness-value", size = formatted.clone());
                if compact {
                    values = values.push(segment(
                        Glyph::Width(tools.pen_width).view(active, 14., 16.),
                        false,
                        toggle.clone(),
                        formatted,
                    ));
                } else {
                    let readout = bar::hover(
                        button(
                            container(
                                text(formatted)
                                    .size(10.5)
                                    .font(iced::Font {
                                        weight: iced::font::Weight::Medium,
                                        ..ui::font::TEXT
                                    })
                                    .style(|t| text::Style {
                                        color: Some(bar::title(t)),
                                    }),
                            )
                            .width(34.0)
                            .height(22.0)
                            .align_x(iced::alignment::Horizontal::Right)
                            .align_y(Center),
                        )
                        .padding([0, 2])
                        .style(move |t, s| bar::choice_style(t, s, open))
                        .on_press(toggle.clone()),
                        tip.clone(),
                    );
                    values = values
                        .spacing(4)
                        .push(bar::hover(
                            options::pen_thickness_slider(tools.pen_width, 72.0, 14.0, true),
                            tip,
                        ))
                        .push(readout);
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
                    let (name, _) = markup_label(style);
                    let chosen = viewer.edit.highlight_style() == style;
                    if !compact || chosen {
                        let msg = if compact {
                            toggle.clone()
                        } else {
                            setting(ToolSetting::HighlightStyle(style), true)
                        };
                        values = values.push(segment(
                            options::markup_style_face(style, chosen && !compact, 14.0),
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
    }
    // When docked beside its parent tool, omit the redundant duplicate parent
    // badge and fuse smoothly behind a clean 1 pt vertical hairline divider.
    let inner: Element<'a, Message> = if docked {
        let divider = container(space())
            .width(1.0)
            .height(16.0)
            .style(|theme| container::Style::default().background(options::hairline(theme)));
        iced::widget::row![divider, values]
            .align_y(Center)
            .spacing(5)
            .into()
    } else {
        let lead = if has_popover {
            bar::hover(
                button(badge(owner, active, 22.0))
                    .padding(0)
                    .style(|_, _| button::Style::default())
                    .on_press(toggle),
                label(item),
            )
        } else {
            bar::hover(badge(owner, active, 22.0), label(item))
        };
        iced::widget::row![lead, values]
            .align_y(Center)
            .spacing(4)
            .into()
    };
    let face = container(inner)
        .padding(iced::Padding::default().left(if docked { 2 } else { 3 }).right(4))
        .width(width(item, compact, docked))
        .height(28)
        .align_y(Center)
        .style(move |theme| outline(theme, 8.0, !docked));
    if has_popover {
        super::marking_row::attached_tool(
            face,
            open.then(|| options::popover(window, menu, &viewer.edit)),
            overflow,
        )
    } else {
        face.into()
    }
}

pub(super) fn badge<'a>(mark: Mark, active: bool, size: f32) -> Element<'a, Message> {
    container(container(mark.glyph().image()).max_width(12).max_height(12))
        .center(size)
        .style(move |theme: &Theme| {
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

/// Non-interactive 1:1 miniature thickness slider visual for Customize Markup cards
/// and strip previews so the real lever is recognizable immediately.
struct SliderPreview {
    ratio: f32,
}

impl canvas::Program<Message> for SliderPreview {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let s = Scheme::of(theme);
        let accent = bar::accent(theme);
        let cy = bounds.height / 2.0;
        let thumb_r = 6.0;
        let x0 = thumb_r;
        let x1 = (bounds.width - thumb_r).max(x0 + 4.0);
        let thumb_x = x0 + (x1 - x0) * self.ratio.clamp(0.0, 1.0);

        let rail = Path::rounded_rectangle(
            Point::new(x0, cy - 2.0),
            Size::new(x1 - x0, 4.0),
            2.0.into(),
        );
        frame.fill(&rail, s.outline);

        let active = Path::rounded_rectangle(
            Point::new(x0, cy - 2.0),
            Size::new((thumb_x - x0).max(2.0), 4.0),
            2.0.into(),
        );
        frame.fill(&active, accent);

        let thumb = Path::circle(Point::new(thumb_x, cy), thumb_r);
        frame.fill(&thumb, Color::WHITE);
        frame.stroke(
            &thumb,
            Stroke::default()
                .with_color(Color::BLACK.scale_alpha(0.24))
                .with_width(0.8),
        );
        vec![frame.into_geometry()]
    }
}

fn srgb_luminance(c: Color) -> f64 {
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

fn static_swatch_dot(color: Rgb, chosen: bool, diameter: f32) -> Element<'static, Message> {
    let radius = diameter / 2.0;
    let fill = to_color(color);
    let inner = container(space())
        .width(diameter)
        .height(diameter)
        .style(move |theme: &Theme| {
            let dark = theme.extended_palette().is_dark;
            let bg = bar::menu_fill(theme);
            let la = srgb_luminance(fill);
            let lb = srgb_luminance(bg);
            let contrast = (la.max(lb) + 0.05) / (la.min(lb) + 0.05);
            // Zero black/dark outlines on unselected color swatches (the reader Dec 6 rule).
            let (width, ring) = if dark && contrast < 2.2 {
                (1.0, Color::WHITE.scale_alpha(0.50))
            } else if !dark && contrast < 1.15 {
                (0.75, Color::BLACK.scale_alpha(0.14))
            } else {
                (0.0, Color::TRANSPARENT)
            };
            container::Style::default()
                .background(fill)
                .border(iced::border::rounded(radius).width(width).color(ring))
        });
    if chosen {
        let cell = diameter + 5.0;
        container(inner)
            .center(cell)
            .style(move |theme: &Theme| {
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

/// Real 1:1 non-interactive face of a tool pill (matching the live markup strip).
pub(super) fn tool_face(
    item: Item,
    viewer: &PdfViewer,
    named: bool,
    width: f32,
) -> Element<'static, Message> {
    let mark = Mark::from_item(item).unwrap();
    let mut inner = Row::new()
        .align_y(Center)
        .spacing(5)
        .push(mark.glyph_for(viewer).image());
    if named {
        inner = inner.push(
            text(mark.label())
                .size(11)
                .wrapping(text::Wrapping::None)
                .style(|theme| text::Style {
                    color: Some(bar::ink(theme)),
                }),
        );
    }
    if has_split(item) {
        let main_w = (width - 14.0).max(28.0);
        let left = container(inner)
            .width(main_w)
            .height(30.0)
            .center_x(main_w)
            .center_y(30.0)
            .style(|theme| {
                container::Style::default()
                    .background(bar::menu_fill(theme))
                    .color(bar::ink(theme))
                    .border(iced::Border {
                        radius: iced::border::Radius {
                            top_left: 8.0,
                            top_right: 2.0,
                            bottom_right: 2.0,
                            bottom_left: 8.0,
                        },
                        ..Default::default()
                    })
            });
        let chevron = bar::sf_symbol(
            "chevron.down",
            Icon::ExpandMore,
            8.5,
            11,
            true,
            bar::SymbolTint::AlphaInk(0.62),
        );
        let right = container(chevron)
            .width(13.0)
            .height(30.0)
            .center_x(13.0)
            .center_y(30.0)
            .style(|theme| {
                container::Style::default()
                    .background(bar::menu_fill(theme))
                    .border(iced::Border {
                        radius: iced::border::Radius {
                            top_left: 2.0,
                            top_right: 8.0,
                            bottom_right: 8.0,
                            bottom_left: 2.0,
                        },
                        ..Default::default()
                    })
            });
        let pill = Row::new().align_y(Center).spacing(1).push(left).push(right);
        container(pill)
            .width(width)
            .height(30.0)
            .style(|theme| {
                container::Style::default()
                    .background(options::hairline(theme))
                    .border(
                        iced::border::rounded(8.0)
                            .width(1.0)
                            .color(options::hairline(theme)),
                    )
            })
            .into()
    } else {
        container(inner)
            .width(width)
            .height(30.0)
            .center_x(width)
            .center_y(30.0)
            .style(|theme| {
                container::Style::default()
                    .background(bar::menu_fill(theme))
                    .color(bar::ink(theme))
                    .border(
                        iced::border::rounded(8.0)
                            .width(1.0)
                            .color(options::hairline(theme)),
                    )
            })
            .into()
    }
}

/// Real 1:1 non-interactive face of a pinned setting capsule.
pub(super) fn setting_face(
    window: &PdfWindow,
    viewer: &PdfViewer,
    item: Item,
    compact: bool,
    docked: bool,
) -> Element<'static, Message> {
    let owner = Mark::from_item(item.parent().unwrap()).unwrap();
    let sample = setting_sample_row(window, item, viewer, owner, compact, docked);
    container(sample)
        .padding(iced::Padding::default().left(if docked { 2 } else { 3 }).right(4))
        .width(width(item, compact, docked))
        .height(28.0)
        .align_y(Center)
        .style(move |theme| {
            container::Style::default()
                .background(if docked {
                    Color::TRANSPARENT
                } else {
                    bar::menu_fill(theme)
                })
                .color(bar::ink(theme))
                .border(
                    iced::border::rounded(8.0)
                        .width(if docked { 0.0 } else { 1.0 })
                        .color(options::hairline(theme)),
                )
        })
        .into()
}

/// Face rendered inside each customizing-strip slot so tools keep their clean
/// arrowless look and docked settings fuse smoothly beside their parent tool.
pub(in crate::pdf::window) fn strip_preview(
    window: &PdfWindow,
    item: Item,
    viewer: &PdfViewer,
    named: bool,
    compact: bool,
    docked: bool,
    slot_width: f32,
) -> Element<'static, Message> {
    if let Item::Favorite(id) = item {
        return window.favorite_face(id, named, slot_width);
    }
    if let Item::Reading(_) = item {
        let tool = super::super::reading_bar::customize::Item::from_strip(item);
        let mut face = Row::new()
            .align_y(Center)
            .spacing(4)
            .push(tool.glyph().image());
        if named {
            face = face.push(text(tool.label()).size(11.).wrapping(text::Wrapping::None));
        }
        return container(face)
            .center_x(slot_width)
            .center_y(30.)
            .style(|theme| container::Style::default().color(bar::ink(theme)))
            .into();
    }
    if item.parent().is_some() {
        setting_face(window, viewer, item, compact, docked)
    } else {
        tool_face(item, viewer, named, slot_width)
    }
}

/// Real 1:1 face rendered inside Customize Markup catalog cards.
pub(super) fn card_face(
    window: &PdfWindow,
    item: Item,
    viewer: &PdfViewer,
) -> Element<'static, Message> {
    if item.parent().is_some() {
        setting_face(window, viewer, item, false, false)
    } else {
        tool_face(item, viewer, true, tool_pill_width(item, true))
    }
}

fn setting_sample_row(
    window: &PdfWindow,
    item: Item,
    viewer: &PdfViewer,
    owner: Mark,
    compact: bool,
    docked: bool,
) -> Row<'static, Message> {
    let mut row = Row::new().spacing(4).align_y(Center);
    if docked {
        row = row.push(
            container(space())
                .width(1.0)
                .height(16.0)
                .style(|theme| container::Style::default().background(options::hairline(theme))),
        );
    } else {
        row = row.push(badge(owner, false, 20.0));
    }
    if let Some((swatches, current)) = color_choices(window, item, viewer) {
        if compact {
            row = row.push(container(static_swatch_dot(current, false, 14.0)).center(20.0));
        } else {
            let mut dots = Row::new().spacing(2).align_y(Center);
            for (_, color) in swatches {
                dots = dots.push(
                    container(static_swatch_dot(
                        color,
                        color.channels() == current.channels(),
                        14.0,
                    ))
                    .center(20.0),
                );
            }
            row = row.push(dots);
        }
        return row;
    }
    let tools = viewer.edit.tools;
    match item {
        Item::PenThickness => {
            if compact {
                row = row.push(Glyph::Width(tools.pen_width).view(false, 14.0, 16.0));
            } else {
                let ratio = f32::from(options::slider_pos_for_width(tools.pen_width)) / 1000.0;
                row = row
                    .push(
                        iced::widget::canvas(SliderPreview { ratio })
                            .width(72.0)
                            .height(16.0),
                    )
                    .push(
                        container(
                            text(options::format_pt(tools.pen_width))
                                .size(10.5)
                                .font(iced::Font {
                                    weight: iced::font::Weight::Medium,
                                    ..ui::font::TEXT
                                })
                                .style(|t| text::Style {
                                    color: Some(bar::title(t)),
                                }),
                        )
                        .width(34.0)
                        .align_x(iced::alignment::Horizontal::Right),
                    );
            }
        }
        Item::EraserMode => {
            if compact {
                row = row.push(Glyph::Mode(tools.eraser_mode).view(false, 14.0, 16.0));
            } else {
                let mut segs = Row::new().spacing(4).align_y(Center);
                for mode in options::MODES {
                    let chosen = mode == tools.eraser_mode;
                    segs = segs.push(
                        container(Glyph::Mode(mode).view(chosen, 14.0, 16.0))
                            .center(20.0)
                            .style(move |theme: &Theme| {
                                container::Style::default()
                                    .background(if chosen {
                                        bar::document::selected(theme)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .border(iced::border::rounded(5.0))
                            }),
                    );
                }
                row = row.push(segs);
            }
        }
        Item::HighlightStyle => {
            if compact {
                row = row.push(options::markup_style_face(
                    viewer.edit.highlight_style(),
                    false,
                    13.0,
                ));
            } else {
                let mut segs = Row::new().spacing(2).align_y(Center);
                for style in options::STYLES {
                    let chosen = viewer.edit.highlight_style() == style;
                    segs = segs.push(
                        container(options::markup_style_face(style, chosen, 13.0))
                            .center(20.0)
                            .style(move |theme: &Theme| {
                                container::Style::default()
                                    .background(if chosen {
                                        bar::document::selected(theme)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .color(if chosen {
                                        bar::active_ink(theme)
                                    } else {
                                        bar::ink(theme)
                                    })
                                    .border(iced::border::rounded(5.0))
                            }),
                    );
                }
                row = row.push(segs);
            }
        }
        Item::TextSize => {
            if compact {
                row = row.push(text(format!("{}", tools.text_size)).size(10.5));
            } else {
                row = row
                    .push(container(text("−").size(11)).center(18.0))
                    .push(container(text(format!("{}", tools.text_size)).size(10.5)).center_x(26.0))
                    .push(container(text("+").size(11)).center(18.0));
            }
        }
        Item::RedactFill => {
            if compact {
                let (rgb, _) = options::redact_swatch(tools.redact_fill);
                row = row.push(container(space()).width(12).height(12).style(move |t| {
                    container::Style::default()
                        .background(to_color(rgb))
                        .border(
                            iced::border::rounded(3.0)
                                .width(1.0)
                                .color(bar::ink(t).scale_alpha(0.3)),
                        )
                }));
            } else {
                let mut squares = Row::new().spacing(4).align_y(Center);
                for fill in options::REDACT_FILLS {
                    let (rgb, _) = options::redact_swatch(fill);
                    let chosen = fill == tools.redact_fill;
                    let fill_color = to_color(rgb);
                    let inner = container(space()).width(13).height(13).style(move |t: &Theme| {
                        let dark = t.extended_palette().is_dark;
                        let bg = bar::menu_fill(t);
                        let la = srgb_luminance(fill_color);
                        let lb = srgb_luminance(bg);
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
                        container::Style::default()
                            .background(fill_color)
                            .border(border)
                    });
                    let cell: Element<'static, Message> = if chosen {
                        container(
                            container(inner)
                                .padding(1.5)
                                .style(|t| {
                                    container::Style::default()
                                        .background(bar::menu_fill(t))
                                        .border(
                                            iced::border::rounded(4.5)
                                                .width(1.75)
                                                .color(bar::title(t)),
                                        )
                                }),
                        )
                        .center(20.0)
                        .into()
                    } else {
                        container(inner).center(20.0).into()
                    };
                    squares = squares.push(cell);
                }
                row = row.push(squares);
            }
        }
        _ => unreachable!("pinned setting"),
    }
    row
}
