use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, Row, button, stack};
use iced::{Point, Rectangle, Renderer};
use prev_store::settings::{CircleSize, EraserMode, RedactFill};

use super::{palette, *};
use crate::pdf::viewer::editing::Editing;

pub(super) const PEN_WIDTHS: [f32; 3] = [1.0, 2.0, 4.0];
pub(super) const TEXT_SIZES: [f32; 5] = [10.0, 12.0, 14.0, 18.0, 24.0];
pub(super) const STYLES: [TextMarkup; 4] = [
    TextMarkup::Highlight,
    TextMarkup::Underline,
    TextMarkup::StrikeOut,
    TextMarkup::Squiggly,
];
pub(super) const MODES: [EraserMode; 2] = [EraserMode::Object, EraserMode::Circle];
pub(super) const REDACT_FILLS: [RedactFill; 3] =
    [RedactFill::Black, RedactFill::Charcoal, RedactFill::White];

pub(super) fn setting(setting: ToolSetting, activate: bool) -> Message {
    edit(EditMessage::ToolSetting(setting, activate))
}

pub(super) fn heading<'a>(label: String, size: f32) -> Element<'a, Message> {
    text(label)
        .size(size)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        })
        .into()
}

fn section<'a>(label: String, values: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Column::new()
        .spacing(8)
        .push(heading(label, 11.0))
        .push(values)
        .into()
}

fn hint<'a>(label: String) -> Element<'a, Message> {
    text(label)
        .size(10.5)
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        })
        .into()
}

pub(super) fn pen_width_name(index: usize) -> String {
    match index {
        0 => crate::fl!("markup-pen-fine"),
        1 => crate::fl!("markup-pen-medium"),
        _ => crate::fl!("markup-pen-bold"),
    }
}

pub(super) fn eraser_name(mode: EraserMode) -> String {
    match mode {
        EraserMode::Object => crate::fl!("markup-eraser-object"),
        EraserMode::Circle => crate::fl!("markup-eraser-circle"),
    }
}

fn eraser_hint(mode: EraserMode) -> String {
    match mode {
        EraserMode::Object => crate::fl!("markup-eraser-object-hint"),
        EraserMode::Circle => crate::fl!("markup-eraser-circle-hint"),
    }
}

pub(super) fn redact_swatch(fill: RedactFill) -> (Rgb, String) {
    match fill {
        RedactFill::Black => (Rgb::BLACK, crate::fl!("markup-redact-black")),
        RedactFill::Charcoal => (
            Rgb::from_rgb8(43, 43, 43),
            crate::fl!("markup-redact-charcoal"),
        ),
        RedactFill::White => (Rgb::WHITE, crate::fl!("markup-redact-white")),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Width(f32),
    Ring(f32),
    Mode(EraserMode),
    Caret,
}

impl Glyph {
    pub(super) fn view<'a>(self, selected: bool, width: f32, height: f32) -> Element<'a, Message> {
        iced::widget::canvas(Drawing {
            glyph: self,
            selected,
            corner: false,
        })
        .width(width)
        .height(height)
        .into()
    }
}

pub(super) fn corner_caret<'a>(
    face: Element<'a, Message>,
    selected: bool,
    width: f32,
    open: Message,
) -> Element<'a, Message> {
    let activate = button(space().width(12).height(10))
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(open);
    stack![
        face,
        iced::widget::canvas(Drawing {
            glyph: Glyph::Caret,
            selected,
            corner: true
        })
        .width(Fill)
        .height(Fill),
        pin(activate)
            .x(width - 12.0)
            .y(18.0)
            .width(Fill)
            .height(Fill)
    ]
    .into()
}

struct Drawing {
    glyph: Glyph,
    selected: bool,
    corner: bool,
}

impl canvas::Program<Message> for Drawing {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        if self.corner && !(self.selected || cursor.is_over(bounds)) {
            return Vec::new();
        }
        let mut frame = Frame::new(renderer, bounds.size());
        let center = if self.corner {
            Point::new(bounds.width - 4.5, bounds.height - 5.5)
        } else {
            Point::new(bounds.width / 2.0, bounds.height / 2.0)
        };
        let ink = if self.selected {
            bar::active_ink(theme)
        } else if self.corner {
            bar::ink(theme).scale_alpha(0.6)
        } else {
            bar::ink(theme)
        };
        let at = |x, y| Point::new(center.x + x, center.y + y);
        let stroke = Stroke::default()
            .with_color(ink)
            .with_line_cap(canvas::LineCap::Round);
        match self.glyph {
            Glyph::Width(width) => frame.stroke(
                &Path::line(at(-6.5, 0.0), at(6.5, 0.0)),
                stroke.with_width(width.min(3.5)),
            ),
            Glyph::Ring(diameter) => frame.stroke(&Path::circle(center, diameter / 2.0), stroke),
            Glyph::Caret => {
                let (width, height) = if self.corner { (2.5, 1.5) } else { (4.0, 2.5) };
                frame.stroke(
                    &Path::new(|path| {
                        path.move_to(at(-width, -height));
                        path.line_to(at(0.0, height));
                        path.line_to(at(width, -height));
                    }),
                    stroke.with_width(if self.corner { 1.0 } else { 1.6 }),
                );
            }
            Glyph::Mode(EraserMode::Object) => frame.stroke(
                &Path::new(|path| {
                    path.move_to(at(-5.5, 2.0));
                    path.bezier_curve_to(at(-3.0, -5.5), at(-2.5, -4.0), at(-1.5, 1.0));
                    path.bezier_curve_to(at(-0.5, 5.0), at(1.8, -5.0), at(3.0, -2.7));
                    path.quadratic_curve_to(at(4.0, -2.8), at(5.2, 1.1));
                }),
                stroke.with_width(1.25),
            ),
            Glyph::Mode(EraserMode::Circle) => frame.stroke(
                &Path::circle(center, 5.0),
                Stroke {
                    line_dash: canvas::LineDash {
                        segments: &[1.1, 2.0],
                        offset: 0,
                    },
                    ..stroke.with_width(1.15)
                },
            ),
        }
        vec![frame.into_geometry()]
    }
}

pub(super) fn choice<'a>(
    face: impl Into<Element<'a, Message>>,
    width: f32,
    height: f32,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    button(container(face).center_x(width).center_y(height))
        .width(width)
        .height(height)
        .padding(0)
        .style(move |theme, status| bar::choice_style(theme, status, selected))
        .on_press(message)
        .into()
}

pub(super) fn display_palette(style: TextMarkup) -> &'static palette::Swatches {
    if style == TextMarkup::Highlight {
        &palette::HIGHLIGHTS
    } else {
        &palette::LINES
    }
}

fn colors<'a>(
    swatches: &palette::Swatches,
    current: Rgb,
    columns: usize,
    note: bool,
    make: impl Fn(Rgb) -> ToolSetting,
) -> Element<'a, Message> {
    let mut grid = Column::new().spacing(4);
    for colors in swatches.chunks(columns) {
        let mut row = Row::new()
            .align_y(Center)
            .spacing(if columns == 5 { 12 } else { 4 });
        for &(color, name) in colors {
            let dot = if note {
                palette::color_cell(
                    move |theme| palette::note_dot(color, theme),
                    current == color,
                    20.0,
                    28.0,
                    2.0,
                    false,
                    setting(make(color), false),
                    name.into(),
                )
            } else {
                palette::dot(
                    color,
                    current == color,
                    20.0,
                    28.0,
                    2.0,
                    setting(make(color), false),
                    name.into(),
                )
            };
            row = row.push(dot);
        }
        grid = grid.push(row);
    }
    grid.into()
}

pub(super) fn popover<'a>(menu: Menu, editing: &Editing) -> Element<'a, Message> {
    let mut panel = Column::new().spacing(14);
    let color_section = |values| section(crate::fl!("markup-section-color"), values);
    match menu {
        Menu::PenOptions => {
            let pen = editing.pen_style();
            let widths = PEN_WIDTHS.into_iter().enumerate().map(|(index, width)| {
                let chosen = width == pen.line_width;
                let pill_width = [54.0, 72.0, 54.0][index];
                let face = iced::widget::row![
                    Glyph::Width(width).view(chosen, 14.0, 14.0),
                    text(pen_width_name(index)).size(11)
                ]
                .spacing(6)
                .align_y(Center);
                bar::hover(
                    choice(
                        face,
                        pill_width,
                        30.0,
                        chosen,
                        setting(ToolSetting::PenWidth(width), false),
                    ),
                    crate::fl!("markup-points", size = width),
                )
            });
            panel = panel
                .push(color_section(colors(
                    &palette::INK,
                    pen.color.unwrap_or(Rgb::BLACK),
                    5,
                    false,
                    ToolSetting::PenColor,
                )))
                .push(section(
                    crate::fl!("markup-section-thickness"),
                    Row::with_children(widths).spacing(4),
                ));
        }
        Menu::HighlightOptions => {
            let style = editing.highlight_style();
            let icons = STYLES.into_iter().map(|kind| {
                let (name, glyph) = markup_label(kind);
                bar::hover(
                    choice(
                        icon::icon(glyph, 16),
                        44.0,
                        30.0,
                        style == kind,
                        setting(ToolSetting::HighlightStyle(kind), false),
                    ),
                    name,
                )
            });
            panel = panel
                .push(section(
                    crate::fl!("markup-section-style"),
                    Row::with_children(icons).spacing(4),
                ))
                .push(color_section(colors(
                    display_palette(style),
                    editing.highlight_color(style),
                    6,
                    false,
                    |color| ToolSetting::HighlightColor(style, color),
                )));
        }
        Menu::TextOptions => {
            let style = editing.text_style;
            let sizes = TEXT_SIZES.into_iter().map(|size| {
                bar::hover(
                    choice(
                        text(format!("{size}")).size(11),
                        34.4,
                        30.0,
                        style.font_size == size,
                        setting(ToolSetting::TextSize(size), false),
                    ),
                    crate::fl!("markup-points", size = size),
                )
            });
            panel = panel
                .push(color_section(colors(
                    &palette::INK,
                    style.text_color,
                    5,
                    false,
                    ToolSetting::TextColor,
                )))
                .push(section(
                    crate::fl!("markup-section-size"),
                    Row::with_children(sizes).spacing(4),
                ));
        }
        Menu::NoteOptions => {
            panel = panel
                .push(color_section(colors(
                    &palette::NOTES,
                    editing.note_color(),
                    6,
                    true,
                    ToolSetting::NoteColor,
                )))
                .push(hint(crate::fl!("markup-note-color-hint")));
        }
        Menu::EraserOptions => {
            let tools = editing.tools;
            let modes = MODES.into_iter().map(|mode| {
                let chosen = mode == tools.eraser_mode;
                let face = iced::widget::column![
                    Glyph::Mode(mode).view(chosen, 14.0, 14.0),
                    text(eraser_name(mode)).size(11)
                ]
                .spacing(3)
                .align_x(Center);
                bar::hover(
                    choice(
                        face,
                        92.0,
                        44.0,
                        chosen,
                        setting(ToolSetting::EraserMode(mode), false),
                    ),
                    eraser_hint(mode),
                )
            });
            panel = panel.push(section(
                crate::fl!("markup-section-eraser"),
                Column::new()
                    .spacing(8)
                    .push(Row::with_children(modes).spacing(4))
                    .push(hint(eraser_hint(tools.eraser_mode))),
            ));
            if tools.eraser_mode == EraserMode::Circle {
                let sizes = [
                    (
                        CircleSize::Small,
                        6.0,
                        54.0,
                        crate::fl!("markup-eraser-small"),
                    ),
                    (
                        CircleSize::Medium,
                        10.0,
                        72.0,
                        crate::fl!("markup-eraser-medium"),
                    ),
                    (
                        CircleSize::Large,
                        16.0,
                        54.0,
                        crate::fl!("markup-eraser-large"),
                    ),
                ]
                .into_iter()
                .map(|(size, glyph, pill_width, name)| {
                    let chosen = size == tools.eraser_size;
                    let face = iced::widget::row![
                        Glyph::Ring(glyph).view(chosen, glyph, 18.0),
                        text(name).size(11)
                    ]
                    .spacing(6)
                    .align_y(Center);
                    choice(
                        face,
                        pill_width,
                        30.0,
                        chosen,
                        setting(ToolSetting::EraserSize(size), false),
                    )
                });
                panel = panel.push(section(
                    crate::fl!("markup-section-size"),
                    Row::with_children(sizes).spacing(4),
                ));
            }
        }
        Menu::RedactOptions => {
            let fills = REDACT_FILLS.into_iter().map(|fill| {
                let (rgb, name) = redact_swatch(fill);
                let sample = container(space()).width(12).height(12).style(move |theme| {
                    container::Style::default()
                        .background(to_color(rgb))
                        .border(
                            iced::border::rounded(3)
                                .width(1)
                                .color(bar::ink(theme).scale_alpha(0.3)),
                        )
                });
                choice(
                    iced::widget::row![sample, text(name).size(10)]
                        .spacing(3)
                        .align_y(Center),
                    60.0,
                    30.0,
                    editing.tools.redact_fill == fill,
                    setting(ToolSetting::RedactFill(fill), false),
                )
            });
            panel = panel
                .push(section(
                    crate::fl!("markup-section-redact-fill"),
                    Row::with_children(fills).spacing(4),
                ))
                .push(hint(crate::fl!("markup-redact-fill-hint")));
        }
        _ => unreachable!("tool options only"),
    }
    container(panel)
        .width(216)
        .padding(14)
        .style(|theme| {
            let mut style = bar::menu_surface(theme);
            style.border.color = hairline(theme);
            style.shadow.offset.y = 6.0;
            style.shadow.blur_radius = 18.0;
            style
        })
        .into()
}

pub(super) fn hairline(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.18
    } else {
        0.14
    })
}
