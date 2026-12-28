use super::{column, *};
use crate::pdf::live_text::{self, LINE_HEIGHT, page_face};

/// Space for the caret at the right edge of a line.
const EDITOR_PAD: f32 = 2.0;

mod text_bar;
pub(super) use text_bar::*;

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
                        let colors_open = viewer.edit.open.colors_open;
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
                                &viewer.edit.open.title,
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
            // The bar stays by the box as it is, whatever the pointer tries.
            let (_, kept) = viewer.typing_box()?;
            let preview = viewer.preview_style(edit.page, &kept);
            let annotation = preview.as_ref().unwrap_or(&kept);
            let corner = |rect: prev_pdf::geometry::Rect| {
                to_view(edit.page, prev_pdf::geometry::Point::new(rect.x0, rect.y0))
            };
            let origin = corner(annotation.rect)?;
            let card = viewer.typing_frame(&kept);
            let card_at = corner(card)?;
            let font = page_face(annotation.style.font).font;
            let paper = viewer.paper_mode();
            let text_color = live_text::ink(annotation.style.text_color, paper);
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
            let drop = live_text::drop(annotation) * size;
            let wrapping = if annotation.style.wrap_width.is_some()
                && annotation.rect.width() < viewer.info.page_sizes[edit.page].width
            {
                text::Wrapping::None
            } else {
                text::Wrapping::WordOrGlyph
            };
            // The editor ends with the card, so the grip there is free, while
            // its words still wrap at the width of the box.
            let field_end =
                EDITOR_PAD - (annotation.rect.width() - annotation.snug_text().width()) * scale;
            let field_width =
                (annotation.rect.width() * scale - 2.0 * inset).max(0.0) + EDITOR_PAD + field_end;
            let field_height =
                (annotation.rect.height() * scale - 2. * inset).max(size * LINE_HEIGHT);
            let field_pos = (origin.0 + inset - EDITOR_PAD, origin.1 + inset + drop);
            let editor_id = self.text_editor_id.clone();
            return Some(
                responsive(move |viewport| {
                    let annotation = preview.as_ref().unwrap_or(&kept);
                    // A box taller than the window scrolls inside the editor.
                    let room = if card_at.1 < TEXT_RUN_BAR_HEIGHT + text_bar::GAP {
                        (viewport.height
                            - card_at.1.max(0.)
                            - TEXT_RUN_BAR_HEIGHT
                            - text_bar::GAP
                            - TEXT_RUN_BAR_MARGIN)
                            .max(0.)
                    } else {
                        f32::INFINITY
                    };
                    let around = (card.height() - kept.rect.height()) * scale;
                    let field_height = field_height.min((room - around).max(0.));
                    let card_height = (card.height() * scale).min(room);
                    let lines = crate::pdf::rich_editor::Lines::new(&annotation.runs, font, paper);
                    let editor = text_editor(&edit.content)
                        .id(editor_id.clone())
                        .on_action(|action| Message::Edit(EditMessage::TextAction(action)))
                        .key_binding(|press| {
                            use iced::keyboard::Key;
                            use iced::widget::text_editor::Binding;
                            // Command-B and Command-I style the selection, as
                            // in a word processor.
                            let change = match press.key.as_ref() {
                                Key::Character("b") if press.modifiers.command() => RunChange::Bold,
                                Key::Character("i") if press.modifiers.command() => {
                                    RunChange::Italic
                                }
                                _ => return Binding::from_key_press(press),
                            };
                            Some(Binding::Custom(Message::Edit(EditMessage::TextRun(change))))
                        })
                        .highlight_with::<crate::pdf::rich_editor::RunHighlighter>(
                            lines,
                            crate::pdf::rich_editor::format,
                        );
                    let field = container(
                        editor
                            .font(font)
                            .size(size)
                            .wrapping(wrapping)
                            .line_height(text::LineHeight::Relative(LINE_HEIGHT))
                            .padding(iced::Padding {
                                top: 0.,
                                right: field_end,
                                bottom: 0.,
                                left: EDITOR_PAD,
                            })
                            .height(field_height)
                            .style(move |theme: &Theme, _status| {
                                let scheme = Scheme::of(theme);
                                iced::widget::text_editor::Style {
                                    background: Color::TRANSPARENT.into(),
                                    border: iced::Border::default(),
                                    placeholder: scheme.outline,
                                    value: text_color,
                                    // By the paper, which is white in the dark theme too.
                                    selection: if paper == crate::pdf::PaperMode::Original {
                                        Color::from_rgb8(0xff, 0xd0, 0xc4)
                                    } else {
                                        scheme.primary.scale_alpha(0.4)
                                    },
                                }
                            }),
                    )
                    .width(field_width);
                    // Keep the editor mounted for keyboard focus, at its real
                    // position even when the top of the page scrolls away.
                    let field = pin(field)
                        .x(field_pos.0)
                        .y(field_pos.1)
                        .width(Fill)
                        .height(Fill);
                    let mut layers = stack![field];
                    if card_at.1 + card.height() * scale <= 0.
                        || card_at.1 >= viewport.height
                        || card_at.0 + card.width() * scale <= 0.
                        || card_at.0 >= viewport.width
                    {
                        return container(layers).clip(true).into();
                    }
                    let bar = text_bar::Bar::new(viewer, &kept, viewport);
                    let at = text_run_bar_position(
                        card_at.0 + card.width() * scale / 2.,
                        card_at.1,
                        card_height,
                        bar.width,
                        viewport,
                    );
                    layers = layers.push(placed(bar.controls(), at));
                    if let Some(menu) = &viewer.edit.open.menu {
                        let (choices, at) = bar.choices(menu, at, card_at.1, card_height);
                        layers = layers.push(placed(choices, at));
                    }
                    container(layers).clip(true).into()
                })
                .into(),
            );
        }
        // A field stays at its real place, and keeps the keyboard, when it is
        // scrolled partly or wholly out of view.
        let on_page = |element: Element<'a, Message>, (x, y): (f32, f32)| {
            pin(element).x(x).y(y).width(Fill).height(Fill)
        };
        let edit = viewer.edit.field.as_ref()?;
        let field = &edit.field;
        if matches!(field.kind, FieldKind::Checkbox | FieldKind::Radio) {
            return None;
        }
        let origin = to_view(
            edit.page,
            prev_pdf::geometry::Point::new(field.rect.x0, field.rect.y0),
        )?;
        let size = viewer.edit.field_size * scale;
        let face = page_face(field.font);
        let width = field.rect.width() * scale;
        let height = field.rect.height() * scale;
        let pad = field.padding * scale;
        let paper = viewer.paper_color().into();
        let ink = live_text::ink(Rgb::BLACK, viewer.paper_mode());
        let border = |theme: &Theme| iced::Border {
            color: Scheme::of(theme).primary,
            width: 2.0,
            radius: 2.0.into(),
        };
        if matches!(
            field.kind,
            FieldKind::Text {
                multiline: true,
                password: false
            }
        ) {
            let input = text_editor(&viewer.edit.field_content)
                .id(self.field_input_id.clone())
                .on_action(|action| Message::Edit(EditMessage::FieldAction(action)))
                .font(face.font)
                .size(size)
                .line_height(text::LineHeight::Relative(1.116))
                .wrapping(text::Wrapping::Word)
                .width(width)
                .height(height)
                .padding(iced::Padding {
                    top: pad + size * (1.322 - face.baseline),
                    bottom: 0.,
                    left: pad,
                    right: pad,
                })
                .style(move |theme: &Theme, _| text_editor::Style {
                    background: paper,
                    border: border(theme),
                    value: ink,
                    ..note_editor_style(theme, text_editor::Status::Active)
                });
            return Some(container(on_page(input.into(), origin)).clip(true).into());
        }
        let label = if !viewer.edit.choice_open
            && matches!(field.kind, FieldKind::Choice { editable: true, .. })
        {
            &edit.value
        } else {
            field.label(&edit.value)
        };
        let input = if matches!(
            field.kind,
            FieldKind::Choice {
                editable: false,
                ..
            }
        ) {
            container(text(label).font(face.font).size(size).color(ink))
                .style(move |theme| iced::widget::container::Style {
                    background: Some(paper),
                    border: border(theme),
                    ..Default::default()
                })
                .padding([0., pad])
                .width(width)
                .height(height)
                .align_y(Center)
                .into()
        } else {
            let top = ((height - size) / 2.).max(0.);
            text_input("", label)
                .id(self.field_input_id.clone())
                .on_input(|value| Message::Edit(EditMessage::FieldInput(value)))
                .on_submit(Message::Edit(EditMessage::CommitField))
                .secure(matches!(field.kind, FieldKind::Text { password: true, .. }))
                .font(face.font)
                .size(size)
                .line_height(text::LineHeight::Relative(1.))
                .padding([top, pad])
                .width(width)
                .style(move |theme: &Theme, _| {
                    let scheme = Scheme::of(theme);
                    iced::widget::text_input::Style {
                        background: paper,
                        border: border(theme),
                        icon: scheme.on_surface_variant,
                        placeholder: scheme.outline,
                        value: ink,
                        selection: crate::ui::faded(scheme.primary, 0.3),
                    }
                })
                .into()
        };
        let mut layers = stack![on_page(input, origin)];
        let in_view = origin.0 + width > 0.
            && origin.0 < viewer.view.width
            && origin.1 + height > 0.
            && origin.1 < viewer.view.height;
        if viewer.edit.choice_open
            && in_view
            && let FieldKind::Choice { options, .. } = &field.kind
        {
            let menu = dropdown::surface(
                options
                    .iter()
                    .map(|option| {
                        Entry::item(
                            option.label.as_str(),
                            Message::Edit(EditMessage::Choose(option.value.clone())),
                        )
                        .checked(edit.value == option.value)
                    })
                    .collect(),
                width.max(160.0),
            );
            let below = origin.1 + height + 2.;
            let x = origin.0.min(viewer.view.width - width.max(160.));
            layers = if viewer.view.height - below < 104. && origin.1 > 104. {
                layers.push(placed(
                    container(menu).align_bottom(origin.1 - 2.).into(),
                    (x, 0.),
                ))
            } else {
                layers.push(placed(menu, (x, below)))
            };
        }
        Some(container(layers).clip(true).into())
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
