use super::{column, *};

/// Room between the editor's frame and its text, in pixels: more than the
/// frame is wide, so the frame stays clear of the text.
const EDITOR_PAD: f32 = 3.0;

/// The spacing of a text box's lines, in sizes, as MuPDF lays them out.
const LINE_HEIGHT: f32 = 1.2;

/// Where MuPDF puts a plain text box's first baseline, in sizes below the
/// top of its text.
const MUPDF_PLAIN_BASELINE: f32 = 0.8;

/// The ascent of MuPDF's own Helvetica, URW's Nimbus Sans, in sizes: the
/// first baseline of the rich text it lays out as HTML.
const MUPDF_SANS_ASCENT: f32 = 0.729;

/// The system font a text box is typed in, matching the one the page is
/// drawn in, and its ascent in sizes: the editor puts its first baseline
/// that far below the top, with the rest of the line below it.
struct Face {
    font: iced::Font,
    ascent: f32,
}

/// The page fonts' look-alikes on macOS.
fn page_face(font: Font) -> Face {
    // Measured on macOS 26 against MuPDF's drawing: the editor's first
    // baseline falls 0.11 sizes above the fonts' ascents there.
    let (name, ascent) = match font {
        Font::Helvetica => ("Helvetica", 0.66),
        Font::Times => ("Times", 0.64),
        Font::Courier => ("Courier", 0.644),
    };
    Face {
        font: iced::Font::with_name(name),
        ascent,
    }
}

/// The height of the bar over a text box being typed in.
pub(super) const TEXT_RUN_BAR_HEIGHT: f32 = 40.0;
pub(super) const TEXT_RUN_BAR_MARGIN: f32 = 8.0;
const TEXT_RUN_BAR_GAP: f32 = 4.0;

/// Exact outer width of `text_run_bar()` so viewport clamping keeps every
/// color swatch (including the rightmost Red swatch) unclipped.
pub(super) fn text_run_bar_width() -> f32 {
    let swatches = 1 + SWATCHES.len();
    let items = 3 + swatches;
    8.0 + 2.0 * 40.0 + 9.0 + swatches as f32 * component::SWATCH_WIDTH + (items - 1) as f32 * 2.0
}

pub(super) fn text_run_bar_position(
    field_x: f32,
    field_y: f32,
    field_height: f32,
    viewport: iced::Size,
) -> (f32, f32) {
    let width = text_run_bar_width();
    let max_x = (viewport.width - width - TEXT_RUN_BAR_MARGIN).max(0.0);
    let min_x = TEXT_RUN_BAR_MARGIN.min(max_x);
    let x = field_x.clamp(min_x, max_x);
    let above = field_y - TEXT_RUN_BAR_HEIGHT - TEXT_RUN_BAR_GAP;
    let max_y = (viewport.height - TEXT_RUN_BAR_HEIGHT - TEXT_RUN_BAR_MARGIN).max(0.0);
    let y = if above >= TEXT_RUN_BAR_MARGIN {
        above.min(max_y)
    } else {
        let below = field_y + field_height + TEXT_RUN_BAR_GAP;
        if below <= max_y {
            below
        } else {
            above.clamp(0.0, max_y)
        }
    };
    (x, y)
}

/// Bold, italic and colors for the selected text of the box being typed
/// in; a swatch without a color gives the text back the box's own.
fn text_run_bar<'a>() -> Element<'a, Message> {
    let change = |change| edit(EditMessage::TextRun(change));
    // Tooltips go above: below, they would cover the text.
    let tool = |glyph, label, message| {
        component::tip_above(ui::icon_button(glyph).on_press(message), label)
    };
    let mut bar = row![
        tool(
            Icon::FormatBold,
            crate::fl!("markup-text-bold"),
            change(RunChange::Bold)
        ),
        tool(
            Icon::FormatItalic,
            crate::fl!("markup-text-italic"),
            change(RunChange::Italic)
        ),
        component::toolbar_divider(),
        component::tip_above(
            component::swatch(None, false, change(RunChange::Color(None))),
            crate::fl!("markup-text-box-color"),
        ),
    ]
    .spacing(2)
    .align_y(Center);
    for (color, _) in SWATCHES.iter() {
        bar = bar.push(component::swatch(
            Some(to_color(*color)),
            false,
            change(RunChange::Color(Some(*color))),
        ));
    }
    container(bar)
        .height(TEXT_RUN_BAR_HEIGHT)
        .padding([0, 4])
        .align_y(Center)
        .style(|theme: &Theme| {
            let scheme = Scheme::of(theme);
            iced::widget::container::Style {
                background: Some(scheme.chrome.into()),
                border: iced::border::rounded(shape::LARGE),
                shadow: crate::ui::elevation::shadow(&scheme, 2),
                ..Default::default()
            }
        })
        .into()
}

impl PdfWindow {
    /// Editors floating over the page: a text box or note being typed, a
    /// form field being filled in, or a drop-down's choices.
    pub(in crate::pdf::window) fn page_editors<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Option<Element<'a, Message>> {
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        let to_view = |page: usize, point: prev_pdf::geometry::Point| {
            let (x, y) = viewer.layout.to_document(page, point)?;
            Some((x - viewer.view.x, y - viewer.view.y))
        };
        let placed = |element: Element<'a, Message>, (x, y): (f32, f32)| -> Element<'a, Message> {
            pin(element)
                .x(x.max(0.0))
                .y(y.max(0.0))
                .width(Fill)
                .height(Fill)
                .into()
        };
        if let Some(edit) = &viewer.edit.text {
            let annotation = &edit.annotation;
            if annotation.kind == Kind::Note {
                let page_visible = viewer
                    .layout
                    .visible_pages(&viewer.view)
                    .contains(&edit.page);
                let origin = if page_visible {
                    to_view(
                        edit.page,
                        prev_pdf::geometry::Point::new(annotation.rect.x0, annotation.rect.y0),
                    )
                } else {
                    None
                };
                let editor_id = self.text_editor_id.clone();
                let title_id = self.note_title_id.clone();
                return Some(
                    responsive(move |size| {
                        let colors_open = viewer.edit.note_colors_open;
                        let editor = text_editor(&edit.content)
                            .id(editor_id.clone())
                            .on_action(|action| Message::Edit(EditMessage::TextAction(action)))
                            .key_binding(|press| note_editor_key(press, false));
                        let card_height = NOTE_CARD_HEIGHT + if colors_open { 26.0 } else { 0.0 };
                        let (x, y) = if let Some(origin) = origin {
                            let beside = origin.0
                                + annotation.rect.width().min(crate::pdf::markup::NOTE_SIZE)
                                    * scale
                                + 8.0;
                            let x = if beside + NOTE_CARD_WIDTH <= size.width {
                                beside
                            } else {
                                (origin.0 - NOTE_CARD_WIDTH - 8.0).max(0.0)
                            };
                            let y = origin.1.clamp(0.0, (size.height - card_height).max(0.0));
                            (x, y)
                        } else {
                            // Editing an off-screen note from the sidebar: anchor right
                            // beside the sidebar edge without scrolling the reading page.
                            (12.0, 16.0_f32.min((size.height - card_height).max(0.0)))
                        };
                        mouse_area(placed(
                            opaque(note_card(
                                editor,
                                &viewer.edit.note_title_content,
                                title_id.clone(),
                                annotation.style.color.unwrap_or(Rgb::CREAM_CORAL),
                                colors_open,
                            )),
                            (x, y),
                        ))
                        .on_press(Message::Edit(EditMessage::CommitText))
                        .into()
                    })
                    .into(),
                );
            }
            let origin = to_view(
                edit.page,
                prev_pdf::geometry::Point::new(annotation.rect.x0, annotation.rect.y0),
            )?;
            let face = page_face(annotation.style.font);
            let font = face.font;
            let text_color = to_color(annotation.style.text_color);
            // The editor's text sits where the page draws it: inside
            // twice the border, as MuPDF insets it, with its lines 1.2
            // sizes apart and its first baseline where MuPDF's falls.
            let size = annotation.style.font_size * scale;
            let border = if annotation.style.color.is_some() {
                annotation.style.line_width
            } else {
                0.0
            };
            let inset = 2.0 * border * scale;
            // Rich text is laid out as HTML, which places its first
            // line as the editor does, by the font's ascent; plain
            // text at a fixed 0.8 sizes. (Measured: the box and its
            // editor then fall within a pixel of each other.)
            let page_baseline = if prev_pdf::rich::is_styled(&edit.runs) {
                MUPDF_SANS_ASCENT
            } else {
                MUPDF_PLAIN_BASELINE
            };
            let drop = (page_baseline - face.ascent) * size;
            let field_width =
                (annotation.rect.width() * scale - 2.0 * inset).max(0.0) + 2.0 * EDITOR_PAD;
            let field_height =
                (annotation.rect.height() * scale).max(size * LINE_HEIGHT + 2.0 * EDITOR_PAD);
            let field_pos = (
                origin.0 + inset - EDITOR_PAD,
                origin.1 + inset - EDITOR_PAD + drop,
            );
            let editor_id = self.text_editor_id.clone();
            return Some(
                responsive(move |viewport| {
                    let lines = crate::pdf::rich_editor::Lines::new(&edit.runs, font);
                    let editor = text_editor(&edit.content)
                        .id(editor_id.clone())
                        .on_action(|action| Message::Edit(EditMessage::TextAction(action)))
                        .key_binding(|press| {
                            // Ctrl+B and Ctrl+I style the selection, as in a
                            // word processor; other keys do what they always do.
                            let change = match press.key.as_ref() {
                                iced::keyboard::Key::Character("b")
                                    if press.modifiers.command() =>
                                {
                                    Some(RunChange::Bold)
                                }
                                iced::keyboard::Key::Character("i")
                                    if press.modifiers.command() =>
                                {
                                    Some(RunChange::Italic)
                                }
                                _ => None,
                            };
                            match change {
                                Some(change) => Some(iced::widget::text_editor::Binding::Custom(
                                    Message::Edit(EditMessage::TextRun(change)),
                                )),
                                None => iced::widget::text_editor::Binding::from_key_press(press),
                            }
                        })
                        .highlight_with::<crate::pdf::rich_editor::RunHighlighter>(
                            lines,
                            crate::pdf::rich_editor::format,
                        );
                    let field = container(
                        editor
                            .font(font)
                            .size(size)
                            .line_height(iced::widget::text::LineHeight::Relative(LINE_HEIGHT))
                            .padding(EDITOR_PAD)
                            .height(Length::Shrink)
                            .style(move |theme: &Theme, _status| {
                                let scheme = Scheme::of(theme);
                                iced::widget::text_editor::Style {
                                    background: Color::WHITE.into(),
                                    border: iced::Border {
                                        color: scheme.primary,
                                        width: 2.0,
                                        radius: 2.0.into(),
                                    },
                                    placeholder: scheme.outline,
                                    value: text_color,
                                    selection: crate::ui::faded(scheme.primary, 0.3),
                                }
                            }),
                    )
                    .width(field_width);
                    let bar_pos =
                        text_run_bar_position(field_pos.0, field_pos.1, field_height, viewport);
                    stack![
                        placed(field.into(), field_pos),
                        placed(text_run_bar(), bar_pos),
                    ]
                    .into()
                })
                .into(),
            );
        }
        if let Some(edit) = &viewer.edit.field {
            let field = &edit.field;
            let origin = to_view(
                edit.page,
                prev_pdf::geometry::Point::new(field.rect.x0, field.rect.y0),
            )?;
            let size = if field.font_size > 0.0 {
                field.font_size
            } else {
                (field.rect.height() * 0.65).clamp(8.0, 14.0)
            };
            let secure = matches!(field.kind, FieldKind::Text { password: true, .. });
            let input = text_input("", &edit.value)
                .id(self.field_input_id.clone())
                .on_input(|value| Message::Edit(EditMessage::FieldInput(value)))
                .on_submit(Message::Edit(EditMessage::CommitField))
                .secure(secure)
                .size(size * scale)
                .padding([0.0, 2.0 * scale])
                .width(field.rect.width() * scale)
                .style(|theme: &Theme, _| {
                    let scheme = Scheme::of(theme);
                    iced::widget::text_input::Style {
                        background: Color::WHITE.into(),
                        border: iced::Border {
                            color: scheme.primary,
                            width: 2.0,
                            radius: 2.0.into(),
                        },
                        icon: scheme.on_surface_variant,
                        placeholder: scheme.outline,
                        value: Color::BLACK,
                        selection: crate::ui::faded(scheme.primary, 0.3),
                    }
                });
            let input = container(input)
                .height(field.rect.height() * scale)
                .align_y(Center);
            return Some(placed(input.into(), origin));
        }
        if let Some((page, field)) = &viewer.edit.choice {
            let FieldKind::Choice { options, .. } = &field.kind else {
                return None;
            };
            let origin = to_view(
                *page,
                prev_pdf::geometry::Point::new(field.rect.x0, field.rect.y1),
            )?;
            let menu = dropdown::surface(
                options
                    .iter()
                    .map(|option| {
                        Entry::item(
                            option.as_str(),
                            Message::Edit(EditMessage::Choose(option.clone())),
                        )
                        .checked(field.value == *option)
                    })
                    .collect(),
                (field.rect.width() * scale).max(160.0),
            );
            return Some(placed(menu, (origin.0, origin.1 + 2.0)));
        }
        None
    }
}

const NOTE_CARD_WIDTH: f32 = 320.0;
const NOTE_CARD_HEIGHT: f32 = 196.0;

fn note_editor_key(
    press: text_editor::KeyPress,
    is_title: bool,
) -> Option<text_editor::Binding<Message>> {
    use iced::keyboard::{Key, Modifiers, key::Named};
    use text_editor::{Binding, Status};
    if matches!(press.status, Status::Focused { .. }) {
        if press.modifiers == Modifiers::LOGO && press.key == Key::Named(Named::Enter) {
            return Some(Binding::Custom(edit(EditMessage::CommitText)));
        }
        if press.modifiers.is_empty() && press.key == Key::Named(Named::Escape) {
            return Some(Binding::Custom(Message::EscapeNoteEdit));
        }
        if is_title {
            if press.modifiers.is_empty()
                && matches!(press.key, Key::Named(Named::Enter | Named::Tab))
            {
                return Some(Binding::Custom(Message::SubmitNoteTitle));
            }
            if press.modifiers == Modifiers::SHIFT && press.key == Key::Named(Named::Tab) {
                return Some(Binding::Sequence(Vec::new()));
            }
        } else if press.modifiers == Modifiers::SHIFT && press.key == Key::Named(Named::Tab) {
            return Some(Binding::Custom(Message::FocusNoteTitle));
        }
    }
    Binding::from_key_press(press)
}

fn note_editor_style(theme: &Theme, _: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Color::TRANSPARENT.into(),
        border: iced::Border::default(),
        placeholder: bar::field_hint(theme),
        value: bar::title(theme),
        selection: bar::accent(theme).scale_alpha(0.22),
    }
}

fn note_palette_row(
    color: Rgb,
    diameter: f32,
    cell: f32,
    by_channels: bool,
) -> Element<'static, Message> {
    iced::widget::Row::with_children(palette::NOTES.into_iter().map(move |(rgb, name)| {
        let selected = if by_channels {
            color.channels() == rgb.channels()
        } else {
            color == rgb
        };
        palette::dot(
            rgb,
            selected,
            diameter,
            cell,
            1.5,
            edit(EditMessage::NoteColor(rgb)),
            name.into(),
        )
    }))
    .spacing(2)
    .align_y(Center)
    .into()
}

fn note_card<'a>(
    editor: iced::widget::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message>,
    title_content: &'a text_editor::Content,
    title_id: Id,
    color: Rgb,
    colors_open: bool,
) -> Element<'a, Message> {
    use iced::widget::button as action;
    let dot = palette::dot(
        color,
        colors_open,
        10.0,
        22.0,
        1.5,
        edit(EditMessage::ToggleNoteColors),
        crate::fl!("markup-note-color"),
    );
    let delete = action(container(icon::icon(Icon::Delete, 14)).center(22))
        .padding(0)
        .on_press(edit(EditMessage::Delete))
        .style(|theme, status| action::Style {
            text_color: if matches!(status, action::Status::Hovered | action::Status::Pressed) {
                Scheme::of(theme).error
            } else {
                bar::paper_hint(theme)
            },
            ..Default::default()
        });
    let done = action(container(text(crate::fl!("markup-note-done")).size(12)).center_y(26))
        .height(26)
        .padding([0, 12])
        .on_press(edit(EditMessage::CommitText))
        .style(move |theme, status| action::Style {
            background: Some(palette::note_button(color, theme, status).into()),
            text_color: palette::note_button_ink(color, theme),
            border: iced::border::rounded(7),
            ..Default::default()
        });
    let title_editor = text_editor(title_content)
        .id(title_id)
        .size(13)
        .line_height(text::LineHeight::Absolute(iced::Pixels(18.0)))
        .font(bar::name_font())
        .padding(0)
        .height(Length::Shrink)
        .max_height(54.0)
        .wrapping(text::Wrapping::WordOrGlyph)
        .placeholder(crate::fl!("markup-note-title-placeholder"))
        .on_action(|action| edit(EditMessage::NoteTitleAction(action)))
        .key_binding(|press| note_editor_key(press, true))
        .style(note_editor_style);
    let header = container(
        row![
            dot,
            space().width(6),
            container(title_editor)
                .width(Fill)
                .padding(iced::Padding::default().top(2)),
            space().width(4),
            component::tip(delete, note_delete_label(&Kind::Note)),
        ]
        .align_y(iced::Top),
    )
    .style(|_| container::Style::default());
    let divider = hairline_h(|theme| bar::ink(theme).scale_alpha(0.10));
    let footer = container(
        row![
            note_palette_row(color, 14.0, 20.0, true),
            space::horizontal(),
            text(crate::fl!("markup-note-save-hint"))
                .size(10.5)
                .style(hint_style),
            space().width(6),
            done,
        ]
        .align_y(Center),
    )
    .height(36)
    .align_y(Center)
    .padding(iced::Padding::default().top(4));
    let mut content = column![header];
    if colors_open {
        content = content.push(
            container(note_palette_row(color, 18.0, 24.0, false))
                .padding(iced::Padding::default().top(2)),
        );
    }
    container(
        content
            .push(
                editor
                    .height(116)
                    .size(13)
                    .padding([4, 0])
                    .placeholder(crate::fl!("markup-note-placeholder"))
                    .style(note_editor_style),
            )
            .push(divider)
            .push(footer),
    )
    .padding([10, 12])
    .width(NOTE_CARD_WIDTH)
    .style(|theme: &Theme| container::Style {
        background: Some(bar::menu_fill(theme).into()),
        border: iced::border::rounded(12)
            .width(1)
            .color(bar::hairline(theme)),
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if theme.extended_palette().is_dark {
                0.45
            } else {
                0.14
            }),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    })
    .into()
}
