impl Prev {
    fn share_settings(&self, id: window::Id) -> Element<'_, Message> {
        let row_body = row![
            column![
                iced::widget::text(prev::fl!("settings-share-menu"))
                    .size(13.5)
                    .style(|theme| iced::widget::text::Style {
                        color: Some(ui::Scheme::of(theme).on_surface),
                    }),
                iced::widget::text(prev::fl!("settings-share-note"))
                    .size(12)
                    .style(style::on_surface_variant),
            ]
            .spacing(2)
            .width(Fill),
            ui::button(Kind::Tonal, prev::fl!("settings-share-customize"))
                .on_press(Message::OpenShareCustomizer(id)),
        ]
        .spacing(12)
        .align_y(Center);
        container(row_body)
            .width(Fill)
            .into()
    }

    pub(super) fn share_customizer_dialog(&self, id: window::Id) -> Element<'_, Message> {
        use iced::widget::{button, mouse_area, opaque, text, toggler};
        use prev::share_macos::{AppKind, customizer_entries};
        use prev::ui::reading as bar;

        let fallback;
        let entries = if !self.share_customizer_entries.is_empty() {
            self.share_customizer_entries.as_slice()
        } else {
            fallback = customizer_entries(&self.settings.share_apps, &self.settings.share_order);
            fallback.as_slice()
        };
        let count = entries.len();
        let mut rows = column![].spacing(4).padding([8, 20]);
        for (idx, entry) in entries.iter().enumerate() {
            let enabled = !self.settings.share_hidden.iter().any(|h| h == &entry.id);
            let icon_el: Element<'_, Message> = if let Some(path) = &entry.app_path {
                if entry.present
                    && let Some(handle) = prev::share_macos::app_icon_handle(path)
                {
                    iced::widget::image(handle).width(20).height(20).into()
                } else {
                    ui::icon::icon(Icon::BrokenImage, 20)
                        .style(style::on_surface_variant)
                        .into()
                }
            } else {
                let sf = entry.sf_symbol.unwrap_or("square.and.arrow.up");
                container(bar::sf_symbol(
                    sf,
                    Icon::OpenInNew,
                    15.0,
                    20,
                    false,
                    bar::SymbolTint::Ink,
                ))
                .center_x(20)
                .center_y(20)
                .into()
            };
            let detail = match entry.kind {
                Some(AppKind::Web) => Some(prev::fl!("settings-share-web-short")),
                Some(AppKind::Browser) => Some(prev::fl!("settings-share-browser")),
                Some(AppKind::Missing) => Some(prev::fl!("settings-share-missing")),
                _ => None,
            };
            let mut label_col = column![text(entry.label.clone()).size(14).style(|theme| {
                text::Style {
                    color: Some(ui::Scheme::of(theme).on_surface),
                }
            })]
            .width(Fill);
            if let Some(detail) = detail {
                label_col = label_col.push(text(detail).size(12).style(if entry.present {
                    style::on_surface_variant
                } else {
                    style::error_text
                }));
            }
            let body: Element<'_, Message> = row![icon_el, label_col]
                .spacing(8)
                .align_y(Center)
                .width(Fill)
                .into();

            let move_button = |symbol, icon, tip: &str, target: Option<usize>| {
                let tint = if target.is_some() {
                    bar::SymbolTint::Ink
                } else {
                    bar::SymbolTint::Disabled
                };
                bar::hover(
                    button(container(bar::sf_symbol(symbol, icon, 12.0, 16, true, tint)).center(28))
                        .padding(0)
                        .style(|theme, status| bar::choice_style(theme, status, false))
                        .on_press_maybe(target.map(|to| {
                            // Fallback rows are rebuilt on receipt. Find them by ID
                            // instead of assuming their positions stayed the same.
                            if self.share_customizer_entries.is_empty() {
                                Message::MoveShareEntry(
                                    entry.id.clone(),
                                    if to < idx { -1 } else { 1 },
                                )
                            } else {
                                Message::ReorderShare(idx, to)
                            }
                        })),
                    tip.to_owned(),
                )
            };
            let mut ctrl_row = row![
                move_button("arrow.up", Icon::ExpandLess, "Move up", idx.checked_sub(1)),
                move_button(
                    "arrow.down",
                    Icon::ExpandMore,
                    "Move down",
                    (idx + 1 < count).then_some(idx + 1),
                ),
            ]
            .spacing(6)
            .align_y(Center);
            if let Some(app_path) = &entry.app_path {
                let remove_btn = bar::hover(
                    button(
                        container(bar::sf_symbol(
                            "minus.circle",
                            Icon::Close,
                            15.0,
                            20,
                            false,
                            bar::SymbolTint::Hint,
                        ))
                        .center_x(24)
                        .center_y(24),
                    )
                    .width(24)
                    .height(24)
                    .padding(0)
                    .style(|theme, status| bar::choice_style(theme, status, false))
                    .on_press(Message::RemoveShareApp(app_path.clone())),
                    prev::fl!("share-remove-app"),
                );
                ctrl_row = ctrl_row.push(remove_btn);
            } else {
                ctrl_row = ctrl_row.push(space().width(24));
            }
            let entry_id_for_toggle = entry.id.clone();
            let switch = toggler(enabled)
                .size(20)
                .on_toggle(move |on| Message::ToggleShareEntry(entry_id_for_toggle.clone(), on))
                .style(|theme, status| {
                    let s = ui::Scheme::of(theme);
                    let is_toggled = matches!(
                        status,
                        toggler::Status::Active { is_toggled: true }
                            | toggler::Status::Hovered { is_toggled: true }
                    );
                    toggler::Style {
                        background: if is_toggled {
                            s.filled.into()
                        } else {
                            s.tool_sel.into()
                        },
                        background_border_width: if is_toggled { 0.0 } else { 1.0 },
                        background_border_color: s.outline,
                        foreground: iced::Color::WHITE.into(),
                        foreground_border_width: 0.0,
                        foreground_border_color: iced::Color::TRANSPARENT,
                        border_radius: Some(10.0.into()),
                        padding_ratio: 0.12,
                        text_color: None,
                    }
                });
            ctrl_row = ctrl_row.push(switch);
            rows = rows.push(
                row![body, ctrl_row]
                    .spacing(6)
                    .align_y(Center)
                    .padding([6, 0]),
            );
        }

        let header = column![
            text(prev::fl!("share-customize-title"))
                .size(17)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .style(|theme| text::Style {
                    color: Some(ui::Scheme::of(theme).on_surface),
                }),
            text(prev::fl!("share-customize-hint"))
                .size(12.5)
                .style(style::on_surface_variant),
        ]
        .spacing(4);

        let add_btn = button(
            container(
                row![
                    bar::sf_symbol("plus", Icon::Add, 13.0, 16, true, bar::SymbolTint::Ink),
                    text(prev::fl!("share-add-app")).size(13),
                ]
                .spacing(6)
                .align_y(Center),
            )
            .center_y(32),
        )
        .height(32)
        .padding([0, 12])
        .on_press(Message::PickShareApps)
        .style(|theme, status| {
            let s = ui::Scheme::of(theme);
            let bg = match status {
                button::Status::Hovered => s.hover,
                button::Status::Pressed => s.pressed,
                _ => iced::Color::TRANSPARENT,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: s.on_surface,
                border: iced::border::rounded(8).width(1).color(s.outline),
                ..button::Style::default()
            }
        });

        let restore_btn =
            button(container(text(prev::fl!("share-restore")).size(12.5)).center_y(32))
                .height(32)
                .padding([0, 10])
                .on_press(Message::RestoreShareDefaults)
                .style(|theme, status| {
                    let s = ui::Scheme::of(theme);
                    let bg = match status {
                        button::Status::Hovered => s.hover,
                        button::Status::Pressed => s.pressed,
                        _ => iced::Color::TRANSPARENT,
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: s.hint,
                        border: iced::border::rounded(8),
                        ..button::Style::default()
                    }
                });

        let done_btn = button(
            container(text(prev::fl!("toolbar-done")).size(13).font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..ui::font::TEXT
            }))
            .center_y(32),
        )
        .height(32)
        .padding([0, 16])
        .on_press(Message::CloseShareCustomizer(id))
        .style(|theme, status| {
            let s = ui::Scheme::of(theme);
            let bg = match status {
                button::Status::Hovered => s.filled_hover,
                button::Status::Pressed => s.filled_pressed,
                _ => s.filled,
            };
            button::Style {
                background: Some(bg.into()),
                text_color: s.on_filled,
                border: iced::border::rounded(8),
                ..button::Style::default()
            }
        });

        let footer = container(
            row![add_btn, space::horizontal(), restore_btn, done_btn]
                .spacing(8)
                .align_y(Center),
        )
        .height(52)
        .align_y(Center);

        let divider = || {
            container(space()).width(Fill).height(1).style(|theme| {
                container::Style::default().background(ui::Scheme::of(theme).outline_variant)
            })
        };

        let list_body = component::scroll(rows);
        let sheet = container(
            column![
                container(header).padding([18, 20]),
                divider(),
                list_body,
                divider(),
                container(footer).padding([0, 20]),
            ]
            .width(440),
        )
        .width(440)
        .max_height(560)
        .style(|theme| {
            let s = ui::Scheme::of(theme);
            container::Style::default()
                .background(s.menu)
                .border(iced::border::rounded(14).width(1).color(s.outline_variant))
                .shadow(iced::Shadow {
                    color: iced::Color::from_rgba8(0, 0, 0, if s.dark { 0.45 } else { 0.22 }),
                    offset: iced::Vector::new(0.0, 12.0),
                    blur_radius: 32.0,
                })
        });

        mouse_area(
            container(opaque(sheet))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill)
                .style(|theme| {
                    let dark = ui::Scheme::of(theme).dark;
                    container::Style::default().background(iced::Color::from_rgba8(
                        0,
                        0,
                        0,
                        if dark { 0.45 } else { 0.25 },
                    ))
                }),
        )
        .on_press(Message::CloseShareCustomizer(id))
        .into()
    }
}
