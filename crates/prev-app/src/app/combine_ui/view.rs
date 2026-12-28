use super::{column, row, *};

impl Prev {
    pub(in crate::app) fn combine_dialog_view(
        &self,
        id: window::Id,
    ) -> Option<Element<'_, Message>> {
        let dialog = self.combine_dialog.as_ref()?;
        if dialog.window != Some(id) {
            return None;
        }
        let valid_files = dialog.valid_count();
        let total_pages = dialog.total_pages();
        let count_len = dialog.entries.len();

        let header = row![
            column![
                ui::styled("Combine Files into a New PDF", Type::HeadlineSmall),
                text(if dialog.drag_hover {
                    "Drop PDFs or images anywhere here to add them to this list."
                } else {
                    "Your original files stay untouched. Drag files here, or reorder and remove below."
                })
                .size(12.5)
                .style(if dialog.drag_hover {
                    style::primary_text
                } else {
                    style::on_surface_variant
                }),
            ]
            .spacing(2)
            .width(Fill),
            component::tip(
                ui::icon_button(Icon::Close).on_press_maybe(
                    (!dialog.is_busy()).then_some(Message::Combine(CombineMessage::Close)),
                ),
                prev::fl!("common-close"),
            ),
        ]
        .align_y(Center)
        .spacing(8);

        let list: Element<'_, Message> = if dialog.entries.is_empty() {
            container(
                column![
                    ui::icon(Icon::NoteAdd, 30),
                    text("Add PDFs or images to combine into one PDF").size(14),
                    ui::with_icon(Kind::Tonal, Icon::Add, "Add Files…")
                        .on_press(Message::Combine(CombineMessage::AddFiles)),
                ]
                .spacing(10)
                .align_x(Center),
            )
            .width(Fill)
            .height(Fill)
            .center(Fill)
            .into()
        } else {
            let rows = column(dialog.entries.iter().enumerate().map(|(idx, entry)| {
                let is_error = !entry.pages.is_combinable();
                let detail = format!(
                    "{} · {}",
                    entry.pages.label(),
                    combine::format_size(entry.size_bytes)
                );
                let move_btn =
                    |glyph: Icon, tip: &'static str, enabled: bool, msg: CombineMessage| {
                        component::tip(
                            ui::icon_button(glyph)
                                .on_press_maybe(enabled.then_some(Message::Combine(msg))),
                            tip,
                        )
                    };
                container(
                    row![
                        text(format!("{}.", idx + 1))
                            .size(12.5)
                            .width(24)
                            .style(style::on_surface_variant),
                        column![
                            text(entry.name.as_str()).size(13.5),
                            text(detail).size(11.5).style(move |theme| text::Style {
                                color: Some(if is_error {
                                    ui::Scheme::of(theme).error
                                } else {
                                    ui::Scheme::of(theme).on_surface_variant
                                }),
                            }),
                        ]
                        .spacing(1)
                        .width(Fill),
                        move_btn(
                            Icon::KeyboardArrowUp,
                            "Move Up",
                            !dialog.is_busy() && idx > 0,
                            CombineMessage::MoveUp(idx),
                        ),
                        move_btn(
                            Icon::KeyboardArrowDown,
                            "Move Down",
                            !dialog.is_busy() && idx + 1 < count_len,
                            CombineMessage::MoveDown(idx),
                        ),
                        move_btn(
                            Icon::Close,
                            "Remove",
                            !dialog.is_busy(),
                            CombineMessage::Remove(idx),
                        ),
                    ]
                    .spacing(4)
                    .align_y(Center),
                )
                .padding([8, 10])
                .width(Fill)
                .style(|theme| {
                    let scheme = ui::Scheme::of(theme);
                    container::Style::default()
                        .background(scheme.surface_container_low)
                        .border(
                            iced::border::rounded(8)
                                .width(1)
                                .color(scheme.outline_variant),
                        )
                })
                .into()
            }))
            .spacing(6);
            component::scroll_beside(rows)
                .height(Fill)
                .width(Fill)
                .into()
        };

        let summary = if valid_files == 0 {
            String::new()
        } else {
            let f = if valid_files == 1 { "file" } else { "files" };
            let p = if total_pages == 1 { "page" } else { "pages" };
            format!("{valid_files} {f} · {total_pages} {p}")
        };

        let mut footer_col = column![].spacing(8);
        if let Some(error) = &dialog.error {
            footer_col = footer_col.push(text(error.as_str()).size(12.5).style(style::error_text));
        }
        let save_label = if dialog.is_busy() {
            "Combining…"
        } else {
            "Save Combined PDF…"
        };
        let mut save_btn = ui::button(Kind::Filled, save_label);
        if !dialog.is_busy() && (valid_files > 0 || !dialog.pending_probe_slots.is_empty()) {
            save_btn = save_btn.on_press(Message::Combine(CombineMessage::SaveChoose));
        }
        let mut add_btn = ui::with_icon(Kind::Tonal, Icon::Add, "Add Files…");
        if !dialog.is_busy() {
            add_btn = add_btn.on_press(Message::Combine(CombineMessage::AddFiles));
        }
        let mut cancel_btn = ui::button(Kind::Text, prev::fl!("common-cancel"));
        if !dialog.is_busy() {
            cancel_btn = cancel_btn.on_press(Message::Combine(CombineMessage::Close));
        }
        footer_col = footer_col.push(
            row![
                add_btn,
                space().width(Fill),
                text(summary).size(12.5).style(style::on_surface_variant),
                space().width(8),
                cancel_btn,
                save_btn,
            ]
            .spacing(8)
            .align_y(Center),
        );

        let drag_hover = dialog.drag_hover;
        let card = container(
            column![
                header,
                component::section("Files in Order"),
                container(list).height(Fill).width(Fill),
                footer_col,
            ]
            .spacing(12)
            .height(Fill),
        )
        .padding(22)
        .width(Length::Fixed(600.0))
        .height(Length::Fixed(440.0))
        .style(move |theme| {
            let mut s = style::dialog(theme);
            if drag_hover {
                s.border.width = 2.0;
                s.border.color = ui::reading::accent(theme);
            }
            s
        });

        Some(
            mouse_area(
                container(opaque(card))
                    .padding(24)
                    .center(Fill)
                    .style(style::scrim),
            )
            .on_press(Message::Combine(CombineMessage::Close))
            .into(),
        )
    }
}
