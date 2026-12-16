use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Row, button, container, text};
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
    if docked {
        (base - 24.0).max(52.0)
    } else {
        base
    }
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

fn pen_readout(label: String) -> iced::widget::Text<'static> {
    text(label).size(10.5).font(medium()).style(title_style)
}

fn choice_tile<'a>(
    face: impl Into<Element<'a, Message>>,
    chosen: bool,
    tint_ink: bool,
) -> Element<'a, Message> {
    container(face)
        .center(20.0)
        .style(move |theme: &Theme| {
            let mut st = container::Style::default()
                .background(if chosen {
                    bar::document::selected(theme)
                } else {
                    Color::TRANSPARENT
                })
                .border(iced::border::rounded(5.0));
            if tint_ink {
                st = st.color(if chosen {
                    bar::active_ink(theme)
                } else {
                    bar::ink(theme)
                });
            }
            st
        })
        .into()
}

fn capsule_frame<'a>(
    inner: impl Into<Element<'a, Message>>,
    item: Item,
    compact: bool,
    docked: bool,
    filled: bool,
) -> iced::widget::Container<'a, Message> {
    container(inner)
        .padding(
            iced::Padding::default()
                .left(if docked { 2 } else { 3 })
                .right(4),
        )
        .width(width(item, compact, docked))
        .height(28.0)
        .align_y(Center)
        .style(move |theme| {
            let mut st = outline(theme, 8.0, !docked);
            if filled {
                st = st
                    .background(if docked {
                        Color::TRANSPARENT
                    } else {
                        bar::menu_fill(theme)
                    })
                    .color(bar::ink(theme));
            }
            st
        })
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
                || crate::ui::color_picker::format_hex(current.channels()),
                |(_, name)| (*name).into(),
            );
            values = values.push(palette::dot(
                current,
                false,
                14.,
                20.,
                1.5,
                toggle.clone(),
                value_tip(item, name),
            ));
        } else {
            for (name, color) in swatches {
                values = values.push(palette::dot(
                    color,
                    current.channels() == color.channels(),
                    14.,
                    20.,
                    1.5,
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
        let pick_msg = |ts| {
            if compact {
                toggle.clone()
            } else {
                setting(ts, true)
            }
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
                            container(pen_readout(formatted))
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
                        values = values.push(segment(
                            Glyph::Mode(mode).view(chosen, 14., 16.),
                            chosen && !compact,
                            pick_msg(ToolSetting::EraserMode(mode)),
                            options::eraser_name(mode),
                        ));
                    }
                }
            }
            Item::HighlightStyle => {
                for style in options::STYLES {
                    let chosen = viewer.edit.highlight_style() == style;
                    if !compact || chosen {
                        let (name, _) = markup_label(style);
                        values = values.push(segment(
                            options::markup_style_face(style, chosen && !compact, 14.0),
                            chosen && !compact,
                            pick_msg(ToolSetting::HighlightStyle(style)),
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
                    let lower = options::TEXT_SIZES
                        .iter()
                        .copied()
                        .rev()
                        .find(|size| *size < current);
                    let upper = options::TEXT_SIZES
                        .iter()
                        .copied()
                        .find(|size| *size > current);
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
                    let chosen = tools.redact_fill == fill;
                    if !compact || chosen {
                        let (rgb, name) = options::redact_swatch(fill);
                        values = values.push(palette::color_cell(
                            move |_| to_color(rgb),
                            chosen && !compact,
                            14.0,
                            20.0,
                            1.5,
                            true,
                            pick_msg(ToolSetting::RedactFill(fill)),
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
        iced::widget::row![hairline_v(16.0), values]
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
    let face = capsule_frame(inner, item, compact, docked, false);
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
        let cy = bounds.height / 2.0;
        let thumb_r = 6.0;
        let x0 = thumb_r;
        let x1 = (bounds.width - thumb_r).max(x0 + 4.0);
        let thumb_x = x0 + (x1 - x0) * self.ratio.clamp(0.0, 1.0);
        let bar_rect =
            |w| Path::rounded_rectangle(Point::new(x0, cy - 2.0), Size::new(w, 4.0), 2.0.into());
        frame.fill(&bar_rect(x1 - x0), s.outline);
        frame.fill(&bar_rect((thumb_x - x0).max(2.0)), bar::accent(theme));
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
    capsule_frame(sample, item, compact, docked, true).into()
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
    let lead = if docked {
        hairline_v(16.0)
    } else {
        badge(owner, false, 20.0)
    };
    let mut row = Row::new().spacing(4).align_y(Center).push(lead);
    if let Some((swatches, current)) = color_choices(window, item, viewer) {
        if compact {
            return row.push(container(palette::static_dot(current, false, 14.0)).center(20.0));
        }
        let dots = Row::with_children(swatches.into_iter().map(|(_, color)| {
            container(palette::static_dot(
                color,
                color.channels() == current.channels(),
                14.0,
            ))
            .center(20.0)
            .into()
        }))
        .spacing(2)
        .align_y(Center);
        return row.push(dots);
    }
    let tools = viewer.edit.tools;
    match item {
        Item::PenThickness if compact => {
            row = row.push(Glyph::Width(tools.pen_width).view(false, 14.0, 16.0));
        }
        Item::PenThickness => {
            let ratio = f32::from(options::slider_pos_for_width(tools.pen_width)) / 1000.0;
            row = row
                .push(
                    iced::widget::canvas(SliderPreview { ratio })
                        .width(72.0)
                        .height(16.0),
                )
                .push(
                    container(pen_readout(options::format_pt(tools.pen_width)))
                        .width(34.0)
                        .align_x(iced::alignment::Horizontal::Right),
                );
        }
        Item::EraserMode if compact => {
            row = row.push(Glyph::Mode(tools.eraser_mode).view(false, 14.0, 16.0));
        }
        Item::EraserMode => {
            let segs = Row::with_children(options::MODES.into_iter().map(|mode| {
                let chosen = mode == tools.eraser_mode;
                choice_tile(Glyph::Mode(mode).view(chosen, 14.0, 16.0), chosen, false)
            }))
            .spacing(4)
            .align_y(Center);
            row = row.push(segs);
        }
        Item::HighlightStyle if compact => {
            row = row.push(options::markup_style_face(
                viewer.edit.highlight_style(),
                false,
                13.0,
            ));
        }
        Item::HighlightStyle => {
            let segs = Row::with_children(options::STYLES.into_iter().map(|style| {
                let chosen = viewer.edit.highlight_style() == style;
                choice_tile(
                    options::markup_style_face(style, chosen, 13.0),
                    chosen,
                    true,
                )
            }))
            .spacing(2)
            .align_y(Center);
            row = row.push(segs);
        }
        Item::TextSize if compact => {
            row = row.push(text(format!("{}", tools.text_size)).size(10.5));
        }
        Item::TextSize => {
            row = row
                .push(container(text("−").size(11)).center(18.0))
                .push(container(text(format!("{}", tools.text_size)).size(10.5)).center_x(26.0))
                .push(container(text("+").size(11)).center(18.0));
        }
        Item::RedactFill if compact => {
            let (rgb, _) = options::redact_swatch(tools.redact_fill);
            row = row.push(options::redact_sample(rgb));
        }
        Item::RedactFill => {
            let squares = Row::with_children(options::REDACT_FILLS.into_iter().map(|fill| {
                let (rgb, _) = options::redact_swatch(fill);
                palette::static_square(rgb, fill == tools.redact_fill)
            }))
            .spacing(4)
            .align_y(Center);
            row = row.push(squares);
        }
        _ => unreachable!("pinned setting"),
    }
    row
}
