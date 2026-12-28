use super::{column, *};

fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding {
        top,
        right,
        bottom,
        left,
    }
}

fn wrapped_note<'a>(
    body: impl text::IntoFragment<'a>,
    ty: Type,
    is_error: bool,
) -> Element<'a, Message> {
    ui::aligned(
        ui::styled(body, ty)
            .style(if is_error {
                style::error_text
            } else {
                style::on_surface_variant
            })
            .wrapping(text::Wrapping::WordOrGlyph),
    )
}

impl Prev {
    pub(crate) fn panel_view(&self, id: DocId) -> Option<Element<'_, Message>> {
        let panel = self.tab(id)?.assistant.as_ref().filter(|p| p.open)?;
        let message = move |m: PanelMessage| Message::Assistant(id, m);
        let tool_btn = |glyph, label, msg| {
            component::tip(
                ui::icon_button(glyph)
                    .height(bar::PANEL_BUTTON)
                    .on_press_maybe(msg),
                label,
            )
        };
        let [top, end, bottom, start] = bar::PANEL_HEADER;
        let header = row![
            bar::panel_title(prev::fl!("assistant-title")),
            space::horizontal(),
            tool_btn(
                Icon::EditSquare,
                prev::fl!("assistant-new-chat"),
                (!panel.entries.is_empty()).then_some(message(PanelMessage::NewChat)),
            ),
            tool_btn(
                Icon::Close,
                prev::fl!("common-close"),
                Some(Message::ToggleAssistant(id))
            ),
        ]
        .spacing(20)
        .align_y(Center)
        .padding(ui::dir::padding(top, end, bottom, start));

        let has_models = !self.assistant_models.is_empty();
        let model_row: Element<'_, Message> = if !has_models {
            column![
                ui::aligned(
                    ui::styled(prev::fl!("assistant-add-model"), Type::BodyMedium)
                        .style(style::on_surface_variant)
                ),
                ui::button(Kind::Tonal, prev::fl!("assistant-open-settings"))
                    .on_press(message(PanelMessage::OpenSettings)),
            ]
            .spacing(8)
            .into()
        } else {
            self.model_menu(id, panel)
        };
        let model_row = container(model_row).padding(pad(0.0, 16.0, 16.0, 24.0));

        let mut entries = column![].spacing(12);
        for (index, entry) in panel.entries.iter().enumerate() {
            entries = entries.push(entry_view(entry, index, &self.theme, id));
        }
        let thinking = matches!(
            panel.entries.last(),
            Some(Entry::Reasoning { done: false, .. })
        );
        if panel.busy && !panel.running && !thinking {
            entries = entries.push(ui::aligned(
                ui::styled(prev::fl!("assistant-thinking"), Type::BodySmall)
                    .style(style::on_surface_variant),
            ));
        }
        let entries = component::scroll(container(entries).padding(pad(12.0, 24.0, 12.0, 24.0)))
            .anchor_bottom()
            .height(Fill);

        let (glyph, label, action) = if panel.busy {
            (
                Icon::Stop,
                prev::fl!("assistant-stop"),
                Some(message(PanelMessage::Stop)),
            )
        } else {
            (
                Icon::ArrowUpward,
                prev::fl!("assistant-send"),
                (!panel.input.trim().is_empty() && has_models && panel.switching.is_none())
                    .then_some(message(PanelMessage::Send)),
            )
        };
        let action = component::tip(
            ui::icon_button(glyph)
                .size(ui::button::Size::ExtraSmall)
                .on_press_maybe(action),
            label,
        );
        let field: Element<'_, Message> = if let Some(editor) = &panel.editor {
            let input = iced::widget::text_editor(editor)
                .id(panel.input_id.clone())
                .height(116.)
                .size(14)
                .padding(10)
                .wrapping(text::Wrapping::WordOrGlyph)
                .on_action(move |action| message(PanelMessage::DraftEdit(action)));
            row![input, action].spacing(6).align_y(Center).into()
        } else {
            component::prompt_bar(
                action,
                text_input(
                    prev::i18n::lasting(prev::fl!("assistant-ask")),
                    &panel.input,
                )
                .align_x(ui::dir::input_align(&panel.input))
                .id(panel.input_id.clone())
                .on_input(move |text| message(PanelMessage::Input(text)))
                .on_submit(message(PanelMessage::Send)),
                Fill,
            )
        };
        let input = container(field).padding(pad(8.0, 16.0, 8.0, 24.0));
        let sheet = container(column![header, entries, input, model_row])
            .width(panel.width.value)
            .height(Fill)
            .style(style::chrome);
        let sheet = resize::on_left_edge(sheet, move |drag| message(PanelMessage::Resized(drag)));
        Some(ui::text_field::note_typing(sheet, &panel.typing))
    }

    fn model_menu<'a>(&'a self, id: DocId, panel: &'a Panel) -> Element<'a, Message> {
        use prev::ui::dropdown::{self, Entry as Item};
        let message = move |m: PanelMessage| Message::Assistant(id, m);
        let models = &self.assistant_models;
        let chosen = self.panel_model(panel);
        let clashes = |m: &AssistantModel| {
            models
                .iter()
                .filter(|o| shown_name(o) == shown_name(m))
                .count()
                > 1
        };
        let mut groups: Vec<(&str, Option<&str>)> = Vec::new();
        for m in models {
            let g = (m.provider.as_str(), m.address.as_deref());
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        let mut items = Vec::new();
        for (provider, address) in groups {
            let members: Vec<_> = models
                .iter()
                .filter(|m| m.provider == provider && m.address.as_deref() == address)
                .collect();
            items.push(Item::heading(group_label(members[0])));
            for m in members {
                let label = if clashes(m) {
                    format!("{} ({})", shown_name(m), m.model)
                } else {
                    shown_name(m)
                };
                items.push(
                    Item::item(label, message(PanelMessage::Model(m.id.clone())))
                        .checked(chosen.is_some_and(|c| c.id == m.id)),
                );
            }
        }
        items.push(Item::divider());
        items.push(
            Item::item(
                prev::fl!("assistant-add-another"),
                message(PanelMessage::OpenSettings),
            )
            .icon(Icon::Settings),
        );
        dropdown::menu(chosen.map_or_else(String::new, shown_name), items)
            .detail(chosen.map_or_else(String::new, group_label))
            .text(Type::BodyLarge)
            .size(ui::button::Size::Medium)
            .width(Fill)
            .open(panel.menu_open, move |open| {
                Message::Assistant(id, PanelMessage::Menu(open))
            })
            .top_room(crate::app::settings_view::MENU_ROOM)
            .into()
    }
}

fn group_label(model: &AssistantModel) -> String {
    let Some(provider) = super::super::provider_of(&model.provider) else {
        return model.provider.clone();
    };
    let label = super::super::provider_label(provider);
    if provider.needs_key() {
        return label;
    }
    match model.address.as_deref().map(host_of) {
        Some(host) if !is_local(host) => {
            prev::fl!(
                "assistant-group-remote",
                provider = label,
                host = host.to_owned()
            )
        }
        _ => prev::fl!("assistant-group-local", provider = label),
    }
}

fn entry_view<'a>(
    entry: &'a Entry,
    index: usize,
    theme: &'a iced::Theme,
    id: DocId,
) -> Element<'a, Message> {
    match entry {
        Entry::Reasoning {
            text: thought,
            done,
            open,
        } => {
            let label = if *done {
                prev::fl!("assistant-thoughts")
            } else {
                prev::fl!("assistant-thinking")
            };
            let shown = *open || !*done;
            let header = ui::button::custom(
                Kind::Row,
                row![
                    ui::icon(
                        if shown {
                            Icon::ExpandLess
                        } else {
                            Icon::ExpandMore
                        },
                        16.0
                    )
                    .style(style::on_surface_variant),
                    ui::styled(label, Type::LabelMedium).style(style::on_surface_variant),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .height(28.0)
            .on_press(Message::Assistant(id, PanelMessage::ToggleReasoning(index)));
            let mut lines = column![header].spacing(4);
            if shown {
                let text = if *done {
                    thought.as_str()
                } else {
                    tail(thought, 600)
                };
                lines = lines.push(
                    container(
                        ui::styled(text.trim(), Type::BodySmall)
                            .style(style::on_surface_variant)
                            .wrapping(text::Wrapping::WordOrGlyph),
                    )
                    .padding(pad(0.0, 0.0, 0.0, 22.0)),
                );
            }
            lines.into()
        }
        Entry::User(said) => container(
            container(
                ui::styled(said.as_str(), Type::BodyMedium).wrapping(text::Wrapping::WordOrGlyph),
            )
            .padding([8, 12])
            .style(bubble),
        )
        .width(Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .into(),
        Entry::Reply(reply) => markdown::view(reply.items(), markdown_settings(theme))
            .map(move |uri| Message::Assistant(id, PanelMessage::Link(uri))),
        Entry::Tool {
            title,
            state,
            picture,
            ..
        } => {
            let (glyph, note) = match state {
                ToolState::Waiting => (Icon::Circle, None),
                ToolState::Running => (Icon::Circle, Some(prev::fl!("assistant-running"))),
                ToolState::Done => (Icon::Check, None),
                ToolState::Failed(why) => (Icon::Error, Some(why.clone())),
            };
            let failed = matches!(state, ToolState::Failed(_));
            let mut line = column![
                row![
                    ui::icon(glyph, 16.0).style(if failed {
                        style::error_text
                    } else {
                        style::on_surface_variant
                    }),
                    ui::aligned(
                        ui::styled(title.as_str(), Type::LabelLarge)
                            .style(style::on_surface_variant)
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            ]
            .spacing(6);
            if let Some(note) = note {
                line = line.push(wrapped_note(note, Type::BodySmall, failed));
            }
            if let Some(picture) = picture {
                line = line.push(
                    image(picture.clone())
                        .width(Length::Shrink)
                        .height(Length::Shrink)
                        .content_fit(iced::ContentFit::ScaleDown),
                );
            }
            container(line).max_width(PICTURE_WIDTH + 24.0).into()
        }
        Entry::Note(note) => wrapped_note(note.as_str(), Type::BodySmall, false),
        Entry::Problem(problem) => wrapped_note(problem.as_str(), Type::BodyMedium, true),
    }
}

fn bubble(theme: &iced::Theme) -> container::Style {
    let scheme = ui::Scheme::of(theme);
    container::Style {
        background: Some(scheme.surface_container_highest.into()),
        text_color: Some(scheme.on_surface),
        border: iced::border::rounded(ui::shape::LARGE),
        ..container::Style::default()
    }
}

fn markdown_settings(theme: &iced::Theme) -> markdown::Settings {
    let scheme = ui::Scheme::of(theme);
    let style = markdown::Style {
        font: ui::font::TEXT,
        inline_code_highlight: iced::advanced::text::Highlight {
            background: scheme.surface_container_highest.into(),
            border: iced::border::rounded(ui::shape::EXTRA_SMALL),
        },
        inline_code_color: scheme.on_surface,
        link_color: scheme.primary,
        ..markdown::Style::from(theme)
    };
    markdown::Settings::with_text_size(14.0, style)
}
