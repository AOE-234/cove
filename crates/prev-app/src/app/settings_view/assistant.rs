use super::{column, *};

fn styled_note(text: String, ty: Type, error: bool) -> Element<'static, Message> {
    ui::aligned(ui::styled(text, ty).style(if error {
        style::error_text
    } else {
        style::on_surface_variant
    }))
}

fn field_row<'a>(
    label: String,
    value: &'a str,
    configure: impl FnOnce(iced::widget::TextInput<'a, Message>) -> iced::widget::TextInput<'a, Message>,
    button: Element<'a, Message>,
) -> Element<'a, Message> {
    row![
        container(component::text_field(
            label,
            value,
            Backdrop::ContainerHigh,
            configure
        ))
        .width(Fill),
        component::beside_field(button),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

fn action_row<'a>(
    body: Element<'a, Message>,
    button_label: String,
    msg: Message,
) -> Element<'a, Message> {
    row![
        container(body).width(Fill),
        ui::button(Kind::Text, button_label).on_press(msg),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

impl Prev {
    pub(super) fn agent_settings(&self) -> iced::widget::Column<'_, Message> {
        column![
            switch_row(
                prev::fl!("settings-allow-outside-control"),
                prev::fl!("settings-allow-outside-control-note"),
                self.settings.outside_control,
                Message::OutsideControlToggled,
            ),
            self.allowed_agents_view(),
            self.ask_before_view(),
        ]
        .spacing(12)
    }

    pub(super) fn assistant_settings(&self, _id: window::Id) -> iced::widget::Column<'_, Message> {
        {
            let choice = |label, detail, mode| {
                assistant_choice(label, detail, self.settings.assistant_mode == mode, mode)
            };
            let modes = column![
                styled_note(
                    prev::fl!("settings-assistant-lead"),
                    Type::BodyMedium,
                    false
                ),
                choice(
                    prev::fl!("settings-assistant-panel"),
                    prev::fl!("settings-assistant-panel-detail"),
                    AssistantMode::SidePanel,
                ),
                choice(
                    prev::fl!("settings-assistant-external"),
                    prev::fl!("settings-assistant-external-detail"),
                    AssistantMode::ExternalApp,
                ),
            ]
            .spacing(8);
            let section = if self.settings.uses_assistant_panel() {
                self.assistant_models_settings()
            } else {
                let app = self.settings.reading_assistant_app.as_ref();
                let chosen = app
                    .and_then(|p| p.file_stem())
                    .and_then(|n| n.to_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| prev::fl!("reading-no-app"));
                let mut picker = row![
                    ui::styled(chosen, Type::BodyMedium),
                    space::horizontal(),
                    ui::button(Kind::Text, prev::fl!("settings-assistant-choose"))
                        .on_press_maybe(self.active(_id).map(Message::ChooseReadingApp)),
                ]
                .align_y(Center);
                if app.is_some() {
                    picker = picker.push(
                        ui::button(Kind::Text, prev::fl!("settings-assistant-clear"))
                            .on_press(Message::ClearReadingApp),
                    );
                }
                column![picker]
            };
            column![modes, section].spacing(12)
        }
    }

    fn assistant_models_settings(&self) -> iced::widget::Column<'_, Message> {
        use super::super::assistant::{
            ContextSize, Found, ModelMessage, ProviderChoice, choice_of, context_sizes,
            provider_label, shown_name,
        };
        let send = Message::ModelSettings;
        let note = |t| styled_note(t, Type::BodyMedium, false);
        let small = |t| styled_note(t, Type::BodySmall, false);
        let context_menu = |size: u32, on_pick: Box<dyn Fn(ContextSize) -> Message>| {
            ui::dropdown::pick(context_sizes(), Some(ContextSize(size)), on_pick)
                .size(ui::button::Size::ExtraSmall)
        };
        let mut models = column![note(prev::fl!("settings-assistant-note"))].spacing(8);
        if self.assistant_models.is_empty() {
            models = models.push(note(prev::fl!("settings-assistant-none")));
        }
        for model in &self.assistant_models {
            let used = self.settings.assistant_model.as_deref() == Some(model.id.as_str());
            let choice = choice_of(model);
            let provider = choice
                .as_ref()
                .map_or_else(|| model.provider.clone(), |c| provider_label(c.provider));
            let detail = match &model.address {
                Some(addr) => format!("{provider} · {addr}"),
                None => provider,
            };
            let context: Element<'_, Message> = match &choice {
                Some(c) if c.provider.sets_context() => {
                    let id = model.id.clone();
                    component::tip(
                        context_menu(
                            model.context.unwrap_or(prev_assist::DEFAULT_CONTEXT),
                            Box::new(move |size| send(ModelMessage::Context(id.clone(), size))),
                        ),
                        prev::fl!("settings-assistant-context"),
                    )
                }
                _ => space().into(),
            };
            let action: Element<'_, Message> = if used {
                ui::styled(prev::fl!("settings-assistant-in-use"), Type::LabelLarge)
                    .style(style::on_surface_variant)
                    .into()
            } else {
                ui::button(Kind::Text, prev::fl!("settings-assistant-use"))
                    .on_press(send(ModelMessage::Use(model.id.clone())))
                    .into()
            };
            let action = container(action)
                .width(72)
                .align_x(iced::alignment::Horizontal::Center);
            models = models.push(
                row![
                    column![
                        ui::styled(shown_name(model), Type::BodyLarge),
                        ui::styled(detail, Type::BodyMedium).style(style::on_surface_variant),
                    ]
                    .spacing(2)
                    .width(Fill),
                    context,
                    action,
                    component::tip(
                        ui::icon_button(Icon::Delete)
                            .on_press(send(ModelMessage::Remove(model.id.clone()))),
                        prev::fl!("settings-assistant-remove")
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }

        let form = &self.model_form;
        let provider = form.provider;
        let label = provider_label(provider);
        let provider_menu = ui::dropdown::pick(
            prev_assist::Provider::ALL.map(ProviderChoice),
            Some(ProviderChoice(provider)),
            |choice| Message::ModelSettings(ModelMessage::Provider(choice)),
        )
        .width(Fill);
        let mut add = column![
            component::section(prev::fl!("settings-assistant-add")),
            provider_menu,
        ]
        .spacing(12);

        if provider.needs_key() {
            if form.asks_for_key() {
                add = add.push(field_row(
                    prev::fl!("settings-assistant-key"),
                    &form.key,
                    |input| {
                        input
                            .secure(true)
                            .on_input(move |key| send(ModelMessage::Key(key)))
                            .on_submit(send(ModelMessage::UseKey))
                    },
                    ui::button(Kind::Filled, prev::fl!("settings-assistant-use-key"))
                        .on_press(send(ModelMessage::UseKey))
                        .into(),
                ));
                if let Some(page) = prev_assist::key_page(provider) {
                    add = add.push(action_row(
                        small(prev::fl!(
                            "settings-assistant-key-where",
                            provider = label.clone()
                        )),
                        prev::fl!("settings-assistant-get-key"),
                        send(ModelMessage::OpenLink(page)),
                    ));
                }
            } else if form.key_kept == Some(true) {
                add = add.push(action_row(
                    note(prev::fl!(
                        "settings-assistant-key-kept",
                        provider = label.clone()
                    )),
                    prev::fl!("settings-assistant-change-key"),
                    send(ModelMessage::ChangeKey),
                ));
            }
        } else {
            let found = matches!(form.found, Found::Models(..) | Found::Looking);
            let field_shown = !(found && form.address.is_empty()) || form.other_address;
            let server: Element<'_, Message> = match &form.found {
                Found::Models(Some(address), _) => {
                    let display = address
                        .split_once("://")
                        .map_or(address.as_str(), |(_, rest)| rest)
                        .to_owned();
                    let mut line = row![
                        container(small(prev::fl!(
                            "settings-assistant-found-at",
                            provider = label.clone(),
                            address = display
                        )))
                        .width(Fill),
                    ]
                    .spacing(8)
                    .align_y(Center);
                    if !field_shown {
                        line = line
                            .push(
                                ui::button(
                                    Kind::Text,
                                    prev::fl!("settings-assistant-other-address"),
                                )
                                .on_press(send(ModelMessage::OtherAddress)),
                            )
                            .push(
                                ui::button(Kind::Text, prev::fl!("settings-assistant-look-again"))
                                    .on_press(send(ModelMessage::Search)),
                            );
                    }
                    line.into()
                }
                Found::NoServer => {
                    let mut lines = column![note(prev::fl!(
                        "settings-assistant-no-server",
                        provider = label.clone()
                    ))]
                    .spacing(8);
                    if let Some(page) = prev_assist::server_page(provider) {
                        lines = lines.push(
                            ui::button(
                                Kind::Tonal,
                                prev::fl!(
                                    "settings-assistant-get-server",
                                    provider = label.clone()
                                ),
                            )
                            .on_press(send(ModelMessage::OpenLink(page))),
                        );
                    }
                    lines.into()
                }
                _ => space().into(),
            };
            add = add.push(server);
            if field_shown {
                add = add.push(field_row(
                    prev::fl!(
                        "settings-assistant-address",
                        example = provider.default_address().unwrap_or_default()
                    ),
                    &form.address,
                    |input| {
                        input
                            .on_input(move |addr| send(ModelMessage::Address(addr)))
                            .on_submit(send(ModelMessage::Search))
                    },
                    ui::button(Kind::Text, prev::fl!("settings-assistant-look-again"))
                        .on_press_maybe(
                            (!matches!(form.found, Found::Looking))
                                .then_some(send(ModelMessage::Search)),
                        )
                        .into(),
                ));
            }
        }
        if provider.sets_context() && matches!(form.found, Found::Models(..)) {
            add = add.push(
                column![
                    row![
                        container(ui::aligned(ui::styled(
                            prev::fl!("settings-assistant-context"),
                            Type::BodyLarge
                        )))
                        .width(Fill),
                        context_menu(
                            form.context,
                            Box::new(move |size| send(ModelMessage::FormContext(size))),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Center),
                    small(prev::fl!("settings-assistant-context-note")),
                ]
                .spacing(4),
            );
        }

        match &form.found {
            Found::Looking => add = add.push(note(prev::fl!("settings-assistant-looking"))),
            Found::Failed(problem) => {
                add = add.push(styled_note(problem.clone(), Type::BodyMedium, true));
            }
            Found::Models(address, found) => {
                if found.is_empty() {
                    add = add.push(note(prev::fl!(
                        "settings-assistant-found-none",
                        provider = label.clone()
                    )));
                }
                for info in found {
                    let bare = info.id.strip_suffix(":latest").unwrap_or(&info.id);
                    let added = self.assistant_models.iter().any(|m| {
                        m.model.strip_suffix(":latest").unwrap_or(&m.model) == bare
                            && choice_of(m).is_some_and(|c| c.provider == provider)
                            && (m.address == *address
                                || m.address.is_none()
                                    && address.as_deref() == provider.default_address())
                    });
                    let mut tags = Vec::new();
                    if info.recommended {
                        tags.push(prev::fl!("settings-assistant-recommended"));
                    }
                    match info.tools {
                        Some(false) => tags.push(prev::fl!("settings-assistant-no-tools")),
                        Some(true) if !provider.needs_key() => {
                            tags.push(prev::fl!("settings-assistant-uses-tools"));
                        }
                        _ => {}
                    }
                    if info.vision == Some(true) && !provider.needs_key() {
                        tags.push(prev::fl!("settings-assistant-sees"));
                    }
                    let detail = if tags.is_empty() {
                        info.id.clone()
                    } else {
                        format!("{} · {}", info.id, tags.join(" · "))
                    };
                    let usable = info.tools != Some(false);
                    let button: Element<'_, Message> = if added {
                        ui::styled(prev::fl!("settings-assistant-added-tag"), Type::LabelLarge)
                            .style(style::on_surface_variant)
                            .into()
                    } else if form.adding.as_deref() == Some(info.id.as_str()) {
                        ui::styled(prev::fl!("settings-assistant-trying"), Type::LabelLarge)
                            .style(style::on_surface_variant)
                            .into()
                    } else {
                        ui::button(Kind::Tonal, prev::fl!("settings-assistant-add-button"))
                            .on_press_maybe(
                                (usable && form.adding.is_none())
                                    .then(|| send(ModelMessage::Add(info.id.clone()))),
                            )
                            .into()
                    };
                    let name = ui::styled(info.name.clone(), Type::BodyLarge);
                    let name = if usable {
                        name
                    } else {
                        name.style(style::on_surface_variant)
                    };
                    add = add.push(
                        row![column![name, small(detail)].spacing(2).width(Fill), button]
                            .spacing(8)
                            .align_y(Center),
                    );
                    if let Some((_, why, help)) =
                        form.failed.as_ref().filter(|(id, ..)| *id == info.id)
                    {
                        let body = ui::aligned(
                            ui::styled(why.clone(), Type::BodySmall)
                                .style(style::error_text)
                                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                        );
                        add = add.push(if let Some(page) = help {
                            action_row(
                                body,
                                prev::fl!("settings-assistant-fix-it"),
                                send(ModelMessage::OpenLink(page)),
                            )
                        } else {
                            row![container(body).width(Fill)]
                                .spacing(8)
                                .align_y(Center)
                                .into()
                        });
                    }
                }
            }
            Found::Nothing | Found::NoServer => {}
        }

        let reachable = match &form.found {
            Found::Models(..) => true,
            Found::NoServer | Found::Looking => false,
            Found::Nothing | Found::Failed(_) => {
                !provider.needs_key() || form.key_kept == Some(true)
            }
        };
        if reachable {
            add = add.push(field_row(
                prev::fl!(
                    "settings-assistant-model",
                    example = prev_assist::example_model(provider)
                ),
                &form.typed,
                |input| {
                    input
                        .on_input(move |name| send(ModelMessage::Typed(name)))
                        .on_submit(send(ModelMessage::Add(form.typed.clone())))
                },
                ui::button(Kind::Text, prev::fl!("settings-assistant-add-button"))
                    .on_press_maybe(
                        (!form.typed.trim().is_empty() && form.adding.is_none())
                            .then(|| send(ModelMessage::Add(form.typed.clone()))),
                    )
                    .into(),
            ));
        }
        match &form.status {
            Some(Ok(done)) => add = add.push(note(done.clone())),
            Some(Err(problem)) => {
                add = add.push(styled_note(problem.clone(), Type::BodyMedium, true))
            }
            None => {}
        }
        column![models, add].spacing(20)
    }
}

fn assistant_choice<'a>(
    label: String,
    detail: String,
    selected: bool,
    mode: AssistantMode,
) -> Element<'a, Message> {
    use iced::widget::button::{self, Status};
    use iced::{Color, border};
    use prev::ui::Scheme;

    let radio = container(container(space().width(6).height(6)).style(move |theme| {
        container::Style::default()
            .background(if selected {
                Scheme::of(theme).on_primary
            } else {
                Color::TRANSPARENT
            })
            .border(border::rounded(3))
    }))
    .center(18)
    .style(move |theme| {
        let scheme = Scheme::of(theme);
        container::Style::default()
            .background(if selected {
                scheme.primary
            } else {
                Color::TRANSPARENT
            })
            .border(border::rounded(9).width(1.5).color(if selected {
                scheme.primary
            } else {
                scheme.outline
            }))
    });
    let description = column![
        ui::styled(label, Type::TitleSmall),
        ui::styled(detail, Type::BodySmall).style(style::on_surface_variant),
    ]
    .width(Fill);
    iced::widget::button(row![radio, description].spacing(10).align_y(Center))
        .width(Fill)
        .padding([10, 14])
        .on_press(Message::AssistantModeSelected(mode))
        .style(move |theme, status| {
            let scheme = Scheme::of(theme);
            button::Style {
                text_color: scheme.on_surface,
                background: if selected {
                    Some(scheme.primary_container.into())
                } else if matches!(status, Status::Hovered | Status::Pressed) {
                    Some(scheme.surface_container_high.into())
                } else {
                    None
                },
                border: border::rounded(12)
                    .width(if selected { 1.5 } else { 1. })
                    .color(if selected {
                        scheme.primary
                    } else {
                        scheme.outline_variant
                    }),
                ..Default::default()
            }
        })
        .into()
}
