use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, Row, button, slider};
use iced::{Point, Rectangle, Renderer};
use prev_store::settings::{CircleSize, EraserMode, RedactFill};

use super::{palette, *};
use crate::pdf::viewer::editing::Editing;

pub(super) const PEN_WIDTHS: [f32; 3] = [1.0, 2.0, 4.0];
pub(super) const PEN_MIN: f32 = 0.5;
pub(super) const PEN_MAX: f32 = 8.0;
pub(super) const TEXT_SIZES: [f32; 5] = [10.0, 12.0, 14.0, 18.0, 24.0];

/// Non-linear mapping giving finer travel at small pen widths:
/// `w = 0.5 + 7.5 * t^2`, `t in [0, 1]`, quantized to 0.25 pt steps
/// with gentle snapping near Fine (1), Medium (2), and Bold (4).
pub(super) fn slider_pos_for_width(width: f32) -> u16 {
    let clamped = width.clamp(PEN_MIN, PEN_MAX);
    let t = ((clamped - PEN_MIN) / (PEN_MAX - PEN_MIN)).sqrt();
    (t * 1000.0).round().clamp(0.0, 1000.0) as u16
}

pub(super) fn width_for_slider_pos(pos: u16) -> f32 {
    let t = (f32::from(pos) / 1000.0).clamp(0.0, 1.0);
    let raw = PEN_MIN + (PEN_MAX - PEN_MIN) * t * t;
    let snapped = (raw * 4.0).round() / 4.0;
    for preset in PEN_WIDTHS {
        if (snapped - preset).abs() <= 0.15 {
            return preset;
        }
    }
    snapped.clamp(PEN_MIN, PEN_MAX)
}

pub(super) fn format_pt(width: f32) -> String {
    let rounded = (width * 4.0).round() / 4.0;
    if (rounded.fract()).abs() < 0.001 {
        format!("{} pt", rounded as i32)
    } else if ((rounded * 10.0).fract()).abs() < 0.01 {
        format!("{rounded:.1} pt")
    } else {
        format!("{rounded:.2} pt")
    }
}

pub(super) fn pen_thickness_slider<'a>(
    width: f32,
    track_width: f32,
    thumb_diameter: f32,
    activate: bool,
) -> Element<'a, Message> {
    let pos = slider_pos_for_width(width);
    slider(0..=1000u16, pos, move |next| {
        setting(ToolSetting::PenWidth(width_for_slider_pos(next)), activate)
    })
    .step(1u16)
    .width(track_width)
    .height(thumb_diameter.max(16.0))
    .style(move |theme, status| {
        let s = Scheme::of(theme);
        let active_rail = bar::accent(theme);
        let inactive_rail = s.outline;
        let hovered = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
        slider::Style {
            rail: slider::Rail {
                backgrounds: (active_rail.into(), inactive_rail.into()),
                width: 4.0,
                border: iced::border::rounded(2.0),
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle {
                    radius: thumb_diameter / 2.0,
                },
                background: Color::WHITE.into(),
                border_width: 1.5,
                border_color: if hovered {
                    active_rail
                } else if theme.extended_palette().is_dark {
                    Color::WHITE.scale_alpha(0.60)
                } else {
                    Color::BLACK.scale_alpha(0.56)
                },
            },
        }
    })
    .into()
}

struct StrokeSample {
    color: Rgb,
    width: f32,
}

impl canvas::Program<Message> for StrokeSample {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let cy = bounds.height / 2.0;
        let pad = 5.0;
        frame.stroke(
            &Path::line(Point::new(pad, cy), Point::new(bounds.width - pad, cy)),
            Stroke::default()
                .with_color(to_color(self.color))
                .with_width(self.width.clamp(0.75, 8.0))
                .with_line_cap(canvas::LineCap::Round),
        );
        vec![frame.into_geometry()]
    }
}

pub(super) fn stroke_preview<'a>(color: Rgb, width: f32) -> Element<'a, Message> {
    container(
        iced::widget::canvas(StrokeSample { color, width })
            .width(26.0)
            .height(26.0),
    )
    .center(28.0)
    .style(|theme| {
        container::Style::default()
            .background(bar::field(theme))
            .border(iced::border::rounded(8.0))
    })
    .into()
}
pub(super) const STYLES: [TextMarkup; 4] = [
    TextMarkup::Highlight,
    TextMarkup::Underline,
    TextMarkup::StrikeOut,
    TextMarkup::Squiggly,
];
pub(super) const MODES: [EraserMode; 2] = [EraserMode::Circle, EraserMode::Object];
/// Eraser Options: each eraser is a 42-point row with a 16-point icon.
pub(super) const ERASER_ROW: f32 = 42.0;
const ERASER_ICON: f32 = 16.0;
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
    Mode(EraserMode),
    Squiggly,
}

pub(super) fn markup_style_face(
    style: TextMarkup,
    selected: bool,
    size: f32,
) -> Element<'static, Message> {
    if style == TextMarkup::Squiggly {
        Glyph::Squiggly.view(selected, size, size)
    } else {
        icon::icon(markup_icon(style), size as u32).into()
    }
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
            Glyph::Squiggly => {
                // Distinct "U" glyph above a crisp wavy squiggle underline
                frame.stroke(
                    &Path::new(|path| {
                        path.move_to(at(-3.2, -4.6));
                        path.line_to(at(-3.2, -0.4));
                        path.quadratic_curve_to(at(-3.2, 2.0), at(0.0, 2.0));
                        path.quadratic_curve_to(at(3.2, 2.0), at(3.2, -0.4));
                        path.line_to(at(3.2, -4.6));
                    }),
                    stroke.with_width(1.35),
                );
                frame.stroke(
                    &Path::new(|path| {
                        path.move_to(at(-5.2, 4.6));
                        path.quadratic_curve_to(at(-3.5, 3.0), at(-1.8, 4.6));
                        path.quadratic_curve_to(at(0.0, 6.2), at(1.8, 4.6));
                        path.quadratic_curve_to(at(3.5, 3.0), at(5.2, 4.6));
                    }),
                    stroke.with_width(1.2),
                );
            }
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

pub(in crate::pdf::window) fn colors<'a>(
    window: &'a PdfWindow,
    palette_id: super::ColorPalette,
    swatches: &palette::Swatches,
    current: Rgb,
    columns: usize,
    note: bool,
) -> Element<'a, Message> {
    let picker_open = window
        .color_picker
        .as_ref()
        .filter(|(open, _)| *open == palette_id)
        .map(|(_, state)| state);
    let replace_mode = picker_open.is_some_and(|p| p.replace_mode);

    let cells: Vec<Element<'a, Message>> = swatches
        .iter()
        .enumerate()
        .map(|(index, &(default_color, name))| {
            let color = window
                .color_prefs
                .resolved(palette_id, index, default_color);
            let selected = picker_open.is_none()
                && (current.channels() == color.channels()
                    || (note
                        && palette::note_index(current).is_some_and(|i| i == index)
                        && color.channels() == default_color.channels()));
            let ring_color_override = replace_mode;

            if note {
                palette::color_cell(
                    move |theme| palette::note_dot(color, theme),
                    selected || ring_color_override,
                    18.0,
                    26.0,
                    2.0,
                    false,
                    Message::MarkupSwatchClicked(palette_id, index, color),
                    name.into(),
                )
            } else {
                palette::dot(
                    color,
                    selected || ring_color_override,
                    18.0,
                    26.0,
                    2.0,
                    Message::MarkupSwatchClicked(palette_id, index, color),
                    name.into(),
                )
            }
        })
        .collect();

    let mut row = Row::new().align_y(Center).spacing(4);
    for cell in cells {
        row = row.push(cell);
    }
    row = row
        .push(space().width(2))
        .push(
            container(space())
                .width(1)
                .height(16)
                .style(|theme| container::Style::default().background(hairline(theme))),
        )
        .push(space().width(2));
    if let Some(custom) = window.color_prefs.custom(palette_id) {
        let selected = current.channels() == custom.channels();
        let hex = crate::ui::color_picker::format_hex(custom.channels());
        row = row.push(palette::dot(
            custom,
            selected,
            18.0,
            26.0,
            2.0,
            Message::MarkupSwatchClicked(palette_id, usize::MAX, custom),
            hex,
        ));
    }
    let custom_dot = window.color_prefs.custom(palette_id).map(Rgb::channels);
    row = row.push(crate::ui::color_picker::spectrum_slot(
        custom_dot,
        picker_open.is_some(),
        26.0,
        20.0,
        Message::OpenColorPicker(palette_id, current),
    ));

    let _ = columns;
    let mut grid = Column::new().spacing(8).push(row);

    if let Some(state) = picker_open {
        let has_overrides = window
            .color_prefs
            .palette_overrides
            .get(palette_id.key())
            .is_some_and(|m| !m.is_empty());
        grid = grid.push(crate::ui::color_picker::popover_card(
            state,
            &window.color_prefs.recent_colors,
            has_overrides,
            true,
            Message::ColorPickerAction,
        ));
    }

    grid.into()
}

pub(in crate::pdf::window) fn popover<'a>(
    window: &'a PdfWindow,
    menu: Menu,
    editing: &Editing,
) -> Element<'a, Message> {
    let mut panel = Column::new().spacing(14);
    let color_section = |values| section(crate::fl!("markup-section-color"), values);
    match menu {
        Menu::PenOptions => {
            let pen = editing.pen_style();
            let pen_color = pen.color.unwrap_or(Rgb::BLACK);
            let expanded = window
                .color_picker
                .as_ref()
                .is_some_and(|(open, _)| *open == super::ColorPalette::Pen);
            let track_w = if expanded { 190.0 } else { 134.0 };
            let preset_w = if expanded { 86.0 } else { 68.0 };
            let slider_row = Row::new()
                .align_y(Center)
                .spacing(8)
                .push(stroke_preview(pen_color, pen.line_width))
                .push(pen_thickness_slider(pen.line_width, track_w, 16.0, false))
                .push(
                    container(
                        text(format_pt(pen.line_width))
                            .size(11)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..ui::font::TEXT
                            })
                            .style(|t| text::Style {
                                color: Some(bar::title(t)),
                            }),
                    )
                    .width(42.0)
                    .align_x(iced::alignment::Horizontal::Right),
                );
            let presets =
                Row::with_children(PEN_WIDTHS.into_iter().enumerate().map(|(index, width)| {
                    let chosen = (width - pen.line_width).abs() < 0.05;
                    bar::hover(
                        choice(
                            text(pen_width_name(index)).size(10.5),
                            preset_w,
                            24.0,
                            chosen,
                            setting(ToolSetting::PenWidth(width), false),
                        ),
                        format_pt(width),
                    )
                }))
                .spacing(6);
            panel = panel
                .push(color_section(colors(
                    window,
                    super::ColorPalette::Pen,
                    &palette::INK,
                    pen_color,
                    6,
                    false,
                )))
                .push(section(
                    crate::fl!("markup-section-thickness"),
                    Column::new().spacing(6).push(slider_row).push(presets),
                ));
        }
        Menu::HighlightOptions => {
            let style = editing.highlight_style();
            let palette_id = if style == TextMarkup::Highlight {
                super::ColorPalette::Highlight
            } else {
                super::ColorPalette::Line
            };
            let icons = STYLES.into_iter().map(|kind| {
                let (name, _) = markup_label(kind);
                use crate::shortcuts::{Action, ToolKey};
                let name = crate::shortcuts::hint(name, Action::Tool(match kind {
                    TextMarkup::Highlight => ToolKey::Highlight,
                    TextMarkup::Underline => ToolKey::Underline,
                    TextMarkup::StrikeOut => ToolKey::Strike,
                    TextMarkup::Squiggly => ToolKey::Squiggly,
                }));
                let chosen = style == kind;
                bar::hover(
                    choice(
                        markup_style_face(kind, chosen, 16.0),
                        44.0,
                        30.0,
                        chosen,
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
                    window,
                    palette_id,
                    display_palette(style),
                    editing.highlight_color(style),
                    4,
                    false,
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
                    window,
                    super::ColorPalette::Text,
                    &palette::TEXT,
                    style.text_color,
                    6,
                    false,
                )))
                .push(section(
                    crate::fl!("markup-section-size"),
                    Row::with_children(sizes).spacing(4),
                ));
        }
        Menu::NoteOptions => {
            panel = panel
                .push(color_section(colors(
                    window,
                    super::ColorPalette::Note,
                    &palette::NOTES,
                    editing.note_color(),
                    4,
                    true,
                )))
                .push(hint(crate::fl!("markup-note-color-hint")));
        }
        Menu::EraserOptions => {
            let tools = editing.tools;
            // Two flat rows, each naming its eraser, with a check on the
            // chosen one (no tinted tile to tell apart from the card).
            let modes = MODES.into_iter().map(|mode| {
                let chosen = mode == tools.eraser_mode;
                let tint = if chosen {
                    bar::SymbolTint::Active
                } else {
                    bar::SymbolTint::Ink
                };
                let glyph = match mode {
                    EraserMode::Circle => bar::sf_symbol(
                        "eraser",
                        Icon::Delete,
                        f64::from(ERASER_ICON),
                        ERASER_ICON as usize,
                        false,
                        tint,
                    ),
                    EraserMode::Object => {
                        bar::stroke_eraser_icon(f64::from(ERASER_ICON), ERASER_ICON as usize, tint)
                    }
                };
                let words = Column::new()
                    .spacing(1)
                    .push(
                        text(eraser_name(mode))
                            .size(13.0)
                            .wrapping(text::Wrapping::None),
                    )
                    .push(
                        text(eraser_hint(mode))
                            .size(11.0)
                            .wrapping(text::Wrapping::None)
                            .style(|theme| text::Style {
                                color: Some(bar::paper_hint(theme)),
                            }),
                    );
                let check: Element<'_, Message> = if chosen {
                    ui::icon(Icon::Check, 14.0)
                        .style(|theme| text::Style {
                            color: Some(bar::active_ink(theme)),
                        })
                        .into()
                } else {
                    space().width(14.0).into()
                };
                button(
                    Row::new()
                        .spacing(10)
                        .align_y(Center)
                        .push(container(glyph).center_x(ERASER_ICON).center_y(ERASER_ICON))
                        .push(words.width(Fill))
                        .push(check)
                        .height(Fill),
                )
                .width(Fill)
                .height(ERASER_ROW)
                .padding([0, 8])
                .on_press(setting(ToolSetting::EraserMode(mode), false))
                .style(|theme, status| bar::menu_row_style(theme, status, false))
                .into()
            });
            let mut eraser = Column::new()
                .spacing(10)
                .push(Column::with_children(modes).spacing(2));
            if tools.eraser_mode == EraserMode::Circle {
                let sizes = [
                    (
                        CircleSize::Small,
                        6.0,
                        format!("{} — 12 pt  [", crate::fl!("markup-eraser-small")),
                    ),
                    (
                        CircleSize::Medium,
                        10.0,
                        format!("{} — 24 pt", crate::fl!("markup-eraser-medium")),
                    ),
                    (
                        CircleSize::Large,
                        16.0,
                        format!("{} — 44 pt  ]", crate::fl!("markup-eraser-large")),
                    ),
                ]
                .into_iter()
                .map(|(size, diameter, tip)| {
                    let chosen = size == tools.eraser_size;
                    let dot =
                        container(space())
                            .width(diameter)
                            .height(diameter)
                            .style(move |theme| {
                                container::Style::default()
                                    .background(if chosen {
                                        bar::active_ink(theme)
                                    } else {
                                        bar::ink(theme)
                                    })
                                    .border(iced::border::rounded(diameter / 2.0))
                            });
                    bar::hover(
                        button(container(dot).center_x(Fill).center_y(Fill))
                            .width(Fill)
                            .height(36.0)
                            .padding(0)
                            .on_press(setting(ToolSetting::EraserSize(size), false))
                            .style(move |theme, status| bar::segment_style(theme, status, chosen)),
                        tip,
                    )
                });
                let well = container(bar::pill::track(
                    Row::with_children(sizes).spacing(2),
                    3,
                    [CircleSize::Small, CircleSize::Medium, CircleSize::Large]
                        .iter()
                        .position(|&size| size == tools.eraser_size),
                ))
                    .width(Fill)
                    .padding(2)
                    .style(|theme| {
                        let s = Scheme::of(theme);
                        container::Style::default()
                            .background(s.tab_well)
                            .border(iced::border::rounded(8))
                    });
                eraser = eraser.push(section(crate::fl!("markup-section-size"), well));
            }
            if !window.image_mode {
                // One switch, below a divider. It also stops the Stroke
                // Eraser removing highlights, so the wording covers both.
                let switch = Row::new()
                    .spacing(10)
                    .align_y(Center)
                    .push(
                        text(crate::fl!("markup-erase-highlights"))
                            .size(13.0)
                            .width(Fill),
                    )
                    .push(
                        iced::widget::toggler(tools.erase_highlights)
                            .size(20)
                            .style(style::switch)
                            .on_toggle(|on| setting(ToolSetting::EraseHighlights(on), false)),
                    );
                eraser = eraser
                    .push(
                        container(space().width(Fill).height(1))
                            .style(|theme| container::Style::default().background(hairline(theme))),
                    )
                    .push(
                        Column::new().spacing(2).padding([0, 8]).push(switch).push(
                            text(crate::fl!("markup-erase-highlights-hint"))
                                .size(11.0)
                                .style(|theme| text::Style {
                                    color: Some(bar::paper_hint(theme)),
                                }),
                        ),
                    );
            }
            panel = panel.push(eraser);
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
    let card_width = if window.color_picker.is_some() {
        292.0
    } else if matches!(
        menu,
        Menu::EraserOptions | Menu::PenOptions | Menu::HighlightOptions | Menu::NoteOptions
    ) {
        248.0
    } else {
        228.0
    };
    let card_padding = if menu == Menu::EraserOptions { 12 } else { 14 };
    if window.markup_option_in_more {
        // An expanded color picker can be taller than a small window.
        // Keep the whole palette in the same scroller as the other flyouts.
        return bar::document::menu_padded(panel, card_width, card_padding as f32);
    }
    container(panel)
        .width(card_width)
        .padding(card_padding)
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
