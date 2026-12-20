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
    if rounded.fract().abs() < 0.001 {
        format!("{} pt", rounded as i32)
    } else if (rounded * 10.0).fract().abs() < 0.01 {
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
    slider(0..=1000u16, slider_pos_for_width(width), move |next| {
        setting(ToolSetting::PenWidth(width_for_slider_pos(next)), activate)
    })
    .step(1u16)
    .width(track_width)
    .height(thumb_diameter.max(16.0))
    .style(move |theme, status| {
        let active_rail = bar::accent(theme);
        let hovered = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
        slider::Style {
            rail: slider::Rail {
                backgrounds: (active_rail.into(), Scheme::of(theme).outline.into()),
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
        frame.stroke(
            &Path::line(Point::new(5.0, cy), Point::new(bounds.width - 5.0, cy)),
            Stroke::default()
                .with_color(to_color(self.color))
                .with_width(self.width.clamp(0.75, 8.0))
                .with_line_cap(canvas::LineCap::Round),
        );
        vec![frame.into_geometry()]
    }
}

fn stroke_preview<'a>(color: Rgb, width: f32) -> Element<'a, Message> {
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

pub(super) fn setting(setting: ToolSetting, activate: bool) -> Message {
    edit(EditMessage::ToolSetting(setting, activate))
}

pub(super) fn heading<'a>(label: String, size: f32) -> Element<'a, Message> {
    text(label)
        .size(size)
        .font(semibold())
        .style(hint_style)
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
    text(label).size(10.5).style(hint_style).into()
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

pub(super) fn redact_sample(rgb: Rgb) -> Element<'static, Message> {
    container(space())
        .width(12)
        .height(12)
        .style(move |theme| {
            container::Style::default()
                .background(to_color(rgb))
                .border(
                    iced::border::rounded(3)
                        .width(1)
                        .color(bar::ink(theme).scale_alpha(0.3)),
                )
        })
        .into()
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
        })
        .width(width)
        .height(height)
        .into()
    }
}

struct Drawing {
    glyph: Glyph,
    selected: bool,
}

impl canvas::Program<Message> for Drawing {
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
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let ink = if self.selected {
            bar::active_ink(theme)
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

/// Shared swatch row + custom dot + spectrum picker + expandable picker card,
/// used by both tool option popovers and the Notes sidebar color strip.
pub(super) struct SwatchStrip<'a> {
    pub palette: ColorPalette,
    pub swatches: &'static palette::Swatches,
    pub current: Rgb,
    pub note: bool,
    pub diameter: f32,
    pub cell: f32,
    pub ring: f32,
    pub spacing: f32,
    pub divider: bool,
    pub spectrum_inner: f32,
    pub allow_replace: bool,
    pub picker: Option<&'a crate::ui::color_picker::State>,
    pub open_picker: Message,
    pub picker_action: fn(crate::ui::color_picker::Action) -> Message,
}

pub(super) fn color_strip<'a>(
    window: &'a PdfWindow,
    spec: SwatchStrip<'a>,
    on_pick: impl Fn(usize, Rgb) -> Message,
) -> Column<'a, Message> {
    let replace_mode = spec.allow_replace && spec.picker.is_some_and(|p| p.replace_mode);
    let mut row = Row::with_children(spec.swatches.iter().enumerate().map(
        |(index, &(default_color, name))| {
            let color = window
                .color_prefs
                .resolved(spec.palette, index, default_color);
            let selected = (spec.picker.is_none() || !spec.allow_replace)
                && (spec.current.channels() == color.channels()
                    || (spec.note
                        && palette::note_index(spec.current).is_some_and(|i| i == index)
                        && color.channels() == default_color.channels()));
            palette::dot(
                color,
                selected || replace_mode,
                spec.diameter,
                spec.cell,
                spec.ring,
                on_pick(index, color),
                name.into(),
            )
        },
    ))
    .align_y(Center)
    .spacing(spec.spacing);

    if spec.divider {
        row = row
            .push(space().width(2))
            .push(hairline_v(16.0))
            .push(space().width(2));
    }
    let custom = window.color_prefs.custom(spec.palette);
    if let Some(custom_rgb) = custom {
        row = row.push(palette::dot(
            custom_rgb,
            spec.current.channels() == custom_rgb.channels(),
            spec.diameter,
            spec.cell,
            spec.ring,
            on_pick(usize::MAX, custom_rgb),
            crate::ui::color_picker::format_hex(custom_rgb.channels()),
        ));
    }
    row = row.push(crate::ui::color_picker::spectrum_slot(
        custom.map(Rgb::channels),
        spec.picker.is_some(),
        spec.cell,
        spec.spectrum_inner,
        spec.open_picker,
    ));

    let mut grid = Column::new().spacing(8).push(row);
    if let Some(state) = spec.picker {
        let has_overrides = spec.allow_replace
            && window
                .color_prefs
                .palette_overrides
                .get(spec.palette.key())
                .is_some_and(|m| !m.is_empty());
        grid = grid.push(crate::ui::color_picker::popover_card(
            state,
            &window.color_prefs.recent_colors,
            has_overrides,
            spec.allow_replace,
            spec.picker_action,
        ));
    }
    grid
}

fn colors<'a>(
    window: &'a PdfWindow,
    palette_id: ColorPalette,
    swatches: &'static palette::Swatches,
    current: Rgb,
    note: bool,
) -> Element<'a, Message> {
    let picker = window
        .color_picker
        .as_ref()
        .filter(|(open, _)| *open == palette_id)
        .map(|(_, state)| state);
    color_strip(
        window,
        SwatchStrip {
            palette: palette_id,
            swatches,
            current,
            note,
            diameter: 18.0,
            cell: 26.0,
            ring: 2.0,
            spacing: 4.0,
            divider: true,
            spectrum_inner: 20.0,
            allow_replace: true,
            picker,
            open_picker: Message::OpenColorPicker(palette_id, current),
            picker_action: Message::ColorPickerAction,
        },
        |index, color| Message::MarkupSwatchClicked(palette_id, index, color),
    )
    .into()
}

pub(in crate::pdf::window) fn popover<'a>(
    window: &'a PdfWindow,
    menu: Menu,
    editing: &Editing,
) -> Element<'a, Message> {
    let mut panel = Column::new().spacing(14);
    let color_section = |palette_id, swatches, current, note| {
        section(
            crate::fl!("markup-section-color"),
            colors(window, palette_id, swatches, current, note),
        )
    };
    match menu {
        Menu::PenOptions => {
            let pen = editing.pen_style();
            let pen_color = pen.color.unwrap_or(Rgb::BLACK);
            let expanded = window
                .color_picker
                .as_ref()
                .is_some_and(|(open, _)| *open == ColorPalette::Pen);
            let (track_w, preset_w) = if expanded {
                (190.0, 86.0)
            } else {
                (134.0, 68.0)
            };
            let slider_row = Row::new()
                .align_y(Center)
                .spacing(8)
                .push(stroke_preview(pen_color, pen.line_width))
                .push(pen_thickness_slider(pen.line_width, track_w, 16.0, false))
                .push(
                    container(
                        text(format_pt(pen.line_width))
                            .size(11)
                            .font(medium())
                            .style(title_style),
                    )
                    .width(42.0)
                    .align_x(iced::alignment::Horizontal::Right),
                );
            let presets =
                Row::with_children(PEN_WIDTHS.into_iter().enumerate().map(|(index, width)| {
                    bar::hover(
                        choice(
                            text(pen_width_name(index)).size(10.5),
                            preset_w,
                            24.0,
                            (width - pen.line_width).abs() < 0.05,
                            setting(ToolSetting::PenWidth(width), false),
                        ),
                        format_pt(width),
                    )
                }))
                .spacing(6);
            panel = panel
                .push(color_section(
                    ColorPalette::Pen,
                    &palette::INK,
                    pen_color,
                    false,
                ))
                .push(section(
                    crate::fl!("markup-section-thickness"),
                    Column::new().spacing(6).push(slider_row).push(presets),
                ));
        }
        Menu::HighlightOptions => {
            let style = editing.highlight_style();
            let palette_id = if style == TextMarkup::Highlight {
                ColorPalette::Highlight
            } else {
                ColorPalette::Line
            };
            let icons = STYLES.into_iter().map(|kind| {
                use crate::shortcuts::ToolKey;
                let key = match kind {
                    TextMarkup::Highlight => ToolKey::Highlight,
                    TextMarkup::Underline => ToolKey::Underline,
                    TextMarkup::StrikeOut => ToolKey::Strike,
                    TextMarkup::Squiggly => ToolKey::Squiggly,
                };
                let chosen = style == kind;
                bar::hover(
                    choice(
                        markup_style_face(kind, chosen, 16.0),
                        44.0,
                        30.0,
                        chosen,
                        setting(ToolSetting::HighlightStyle(kind), false),
                    ),
                    crate::shortcuts::hint(markup_label(kind).0, Action::Tool(key)),
                )
            });
            panel = panel
                .push(section(
                    crate::fl!("markup-section-style"),
                    Row::with_children(icons).spacing(4),
                ))
                .push(color_section(
                    palette_id,
                    display_palette(style),
                    editing.highlight_color(style),
                    false,
                ));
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
                .push(color_section(
                    ColorPalette::Text,
                    &palette::TEXT,
                    style.text_color,
                    false,
                ))
                .push(section(
                    crate::fl!("markup-section-size"),
                    Row::with_children(sizes).spacing(4),
                ));
        }
        Menu::NoteOptions => {
            panel = panel
                .push(color_section(
                    ColorPalette::Note,
                    &palette::NOTES,
                    editing.note_color(),
                    true,
                ))
                .push(hint(crate::fl!("markup-note-color-hint")));
        }
        Menu::EraserOptions => {
            let tools = editing.tools;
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
                            .style(hint_style),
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
                    container::Style::default()
                        .background(Scheme::of(theme).tab_well)
                        .border(iced::border::rounded(8))
                });
                eraser = eraser.push(section(crate::fl!("markup-section-size"), well));
            }
            let option = |label: String, hint: String, enabled, change: fn(bool) -> ToolSetting| {
                let switch = Row::new()
                    .spacing(10)
                    .align_y(Center)
                    .push(text(label).size(13.0).width(Fill))
                    .push(
                        iced::widget::toggler(enabled)
                            .size(20)
                            .style(style::switch)
                            .on_toggle(move |on| setting(change(on), false)),
                    );
                Column::new()
                    .spacing(2)
                    .padding([0, 8])
                    .push(switch)
                    .push(text(hint).size(11.0).style(hint_style))
            };
            if !window.image_mode {
                eraser = eraser.push(hairline_h(hairline)).push(option(
                    crate::fl!("markup-erase-highlights"),
                    crate::fl!("markup-erase-highlights-hint"),
                    tools.erase_highlights,
                    ToolSetting::EraseHighlights,
                ));
            }
            eraser = eraser.push(hairline_h(hairline)).push(option(
                crate::fl!("markup-erase-text-boxes"),
                crate::fl!("markup-erase-text-boxes-hint"),
                tools.erase_text_boxes,
                ToolSetting::EraseTextBoxes,
            ));
            panel = panel.push(eraser);
        }
        Menu::RedactOptions => {
            let fills = REDACT_FILLS.into_iter().map(|fill| {
                let (rgb, name) = redact_swatch(fill);
                choice(
                    iced::widget::row![redact_sample(rgb), text(name).size(10)]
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
