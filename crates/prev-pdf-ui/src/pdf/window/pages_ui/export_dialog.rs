use super::{column, *};

impl PdfWindow {
    pub(in crate::pdf::window) fn export_update(
        &mut self,
        message: ExportMessage,
    ) -> Task<Message> {
        let Some(export) = self.export_dialog.as_mut() else {
            if let ExportMessage::Done(result) = message {
                self.notice = Some(match result {
                    Ok(done) => done,
                    Err(error) => crate::fl!("pages-export-failed", error = error),
                });
            }
            return Task::none();
        };
        match message {
            ExportMessage::Format(format) => export.format = format,
            ExportMessage::Dpi(dpi) => export.dpi = dpi,
            ExportMessage::Quality(quality) => export.quality = quality,
            ExportMessage::SelectedOnly(selected) => export.selected_only = selected,
            ExportMessage::Reduce(reduce) => export.reduce = reduce,
            ExportMessage::Flatten(flatten) => export.flatten = flatten,
            ExportMessage::Encrypt(encrypt) => export.encrypt = encrypt,
            ExportMessage::Password(password) => export.password = password,
            ExportMessage::Confirm(confirm) => export.confirm = confirm,
            ExportMessage::Cancel => self.export_dialog = None,
            ExportMessage::Choose => {
                if export.format == Format::Pdf && export.encrypt {
                    if export.password.is_empty() {
                        export.error = Some(crate::fl!("pages-export-no-password"));
                        return Task::none();
                    }
                    if export.password != export.confirm {
                        export.error = Some(crate::fl!("pages-export-password-mismatch"));
                        return Task::none();
                    }
                }
                export.error = None;
                let stem = self
                    .path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| crate::fl!("pages-export-untitled"));
                let stem = if export.format == Format::Pdf && !export.selected_only {
                    // Without the direction marks right to left languages
                    // place around values, which would end up in the name.
                    crate::fl!("pages-export-file-name", name = stem)
                        .replace(['\u{2068}', '\u{2069}'], "")
                } else {
                    stem
                };
                let name = format!("{stem}.{}", export.format.extension());
                return Task::perform(
                    dialog::save_file(crate::fl!("pages-export-title"), name),
                    |result| Message::Export(ExportMessage::Target(result)),
                );
            }
            ExportMessage::Target(Ok(Some(target))) => return self.run_export(target),
            ExportMessage::Target(Ok(None)) => {}
            ExportMessage::Target(Err(error)) => {
                export.error = Some(crate::fl!("pdf-file-dialog-failed", error = error));
            }
            ExportMessage::Done(result) => {
                self.notice = Some(match result {
                    Ok(done) => done,
                    Err(error) => crate::fl!("pages-export-failed", error = error),
                });
            }
        }
        Task::none()
    }

    fn run_export(&mut self, target: PathBuf) -> Task<Message> {
        let Some(export) = self.export_dialog.take() else {
            return Task::none();
        };
        if target == self.path {
            self.notice = Some(crate::fl!("pages-export-same-file"));
            return Task::none();
        }
        let target = prev_store::atomic::ExportTarget::capture(target);
        if self.pending_note_colors > 0 {
            self.pending_exports_after_note_colors
                .push((export, target));
            return self.commit_typing();
        }
        self.run_export_with(export, target)
    }

    pub(in crate::pdf::window) fn run_export_with(
        &mut self,
        export: ExportDialog,
        target: prev_store::atomic::ExportTarget,
    ) -> Task<Message> {
        if *target == self.path {
            self.notice = Some(crate::fl!("pages-export-same-file"));
            return Task::none();
        }
        // Like Print, flatten the in-memory edits without forcing a write
        // to the editable original. Its normal autosave remains independent.
        let save = if export.format == Format::Pdf && export.flatten {
            self.commit_typing()
        } else {
            self.save_everything()
        };
        let original = self.path.clone();
        let State::Ready(viewer) = &self.state else {
            return save;
        };
        let pages = if export.selected_only {
            viewer.target_pages()
        } else {
            (0..viewer.page_count()).collect()
        };
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.shell.notice = Some(crate::fl!("pages-export-exporting", name = name.as_str()));
        if export.format == Format::Pdf {
            let options = ExportOptions {
                password: export.encrypt.then(|| export.password.clone()),
                reduce: export.reduce.then_some(Reduce::DEFAULT),
                pages: export.selected_only.then_some(pages),
                flatten: export.flatten,
            };
            let destination = target;
            let export_guard = self.start_export();
            let receiver = viewer.handle.export(
                options,
                Box::new(move |bytes| {
                    // The open file by another name (a link, or another
                    // name for its folder) is still the open file.
                    if crate::saving::same_file(&destination, &original) {
                        return Err(crate::fl!("pages-export-same-file"));
                    }
                    destination.write(bytes).map_err(|error| error.to_string())
                }),
            );
            let exported = Task::perform(
                async move {
                    let result = receiver.await;
                    drop(export_guard);
                    result
                },
                move |result| {
                    Message::Export(ExportMessage::Done(
                        flatten(result)
                            .map(|()| crate::fl!("pages-export-done", name = name.as_str()))
                            .map_err(|error| error.describe()),
                    ))
                },
            );
            return Task::batch([save, exported]);
        }
        let displays: Vec<_> = pages
            .iter()
            .map(|page| {
                (
                    viewer.handle.display(*page),
                    viewer.image_edits(*page).to_vec(),
                )
            })
            .collect();
        let (format, dpi, quality) = (export.format, export.dpi, export.quality);
        let export_guard = self.start_export();
        let exported = Task::perform(
            async move {
                let mut rendered: Vec<Arc<dyn PageDisplay>> = Vec::new();
                for (display, edits) in displays {
                    let page = flatten(display.await).map_err(|error| error.describe())?;
                    rendered.push(if edits.is_empty() {
                        page
                    } else {
                        page.sharpened(&edits).map_err(|error| error.describe())?
                    });
                }
                let result =
                    spawn(move || export::write_images(&target, &rendered, format, dpi, quality))
                        .await
                        .unwrap_or_else(|_| Err(crate::fl!("pages-export-stopped")));
                drop(export_guard);
                result
            },
            move |result| {
                Message::Export(ExportMessage::Done(result.map(
                    |written| match written.len() {
                        1 => crate::fl!("pages-export-done", name = name.as_str()),
                        count => crate::fl!("pages-export-done-images", count = count),
                    },
                )))
            },
        );
        Task::batch([save, exported])
    }

    pub(in crate::pdf::window) fn export_dialog_view<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(export) = &self.export_dialog else {
            return base;
        };
        let State::Ready(viewer) = &self.state else {
            return base;
        };
        let selected = viewer.target_pages().len();
        let pages_label = crate::fl!("pages-export-selected-only", count = selected);
        let overlay = iced::widget::responsive(move |bounds| {
            let send = |message: ExportMessage| Message::Export(message);
            let compact = bounds.height < 480.0 || bounds.width < 520.0;
            // On macOS, keep the card cleanly below the entire 54 pt reading
            // bar and traffic lights so the bar is never sliced in half
            //.
            let top_inset: f32 = if compact { 54.0 + 8.0 } else { 54.0 + 16.0 };
            let bottom_inset: f32 = if compact { 10.0 } else { 24.0 };
            let side_inset: f32 = if compact { 12.0 } else { 24.0 };
            let pad_v: f32 = if compact { 12.0 } else { 24.0 };
            let pad_h: f32 = if compact { 14.0 } else { 24.0 };
            let gap: f32 = if compact { 8.0 } else { 12.0 };
            let inner_gap: f32 = if compact { 6.0 } else { 12.0 };
            let title_style = if compact {
                Type::TitleMedium
            } else {
                Type::HeadlineSmall
            };
            let action_btn_size = if compact {
                button::Size::ExtraSmall
            } else {
                button::Size::Small
            };
            let body_width = (bounds.width - 2.0 * side_inset - 2.0 * pad_h).clamp(240.0, 440.0);
            let available_card_h = (bounds.height - top_inset - bottom_inset).max(160.0);
            // Reserve room for card vertical padding, title, both gaps, and
            // the full-height Cancel / Export… action row so the buttons can
            // never be squeezed when the window is short or options expand.
            let title_h = if compact { 24.0 } else { 34.0 };
            let action_h = action_btn_size.height();
            let max_options_h =
                (available_card_h - (pad_v * 2.0 + gap * 2.0 + title_h + action_h)).max(60.0);

            let formats = switch::switch(Format::ALL.map(|format| {
                choice(
                    format.label(),
                    export.format == format,
                    send(ExportMessage::Format(format)),
                )
            }));
            // On/off is Settings' switch here too.
            let check = |label: String, checked: bool, message: fn(bool) -> ExportMessage| {
                row![
                    container(ui::aligned(ui::styled(label, Type::BodyMedium))).width(Fill),
                    iced::widget::toggler(checked)
                        .size(20)
                        .style(style::switch)
                        .on_toggle(move |value| send(message(value))),
                ]
                .spacing(12)
                .align_y(iced::Center)
            };

            let mut options = column![
                component::section(crate::fl!("pages-export-format")),
                formats,
            ]
            .spacing(inner_gap)
            .width(Fill);
            if (export.flatten || export.format != Format::Pdf)
                && (self.editing_note()
                    || self.notes_current_at != Some(viewer.edits_sent())
                    || viewer.has_note_markup()
                    || self.notes.iter().any(|(_, marks)| {
                        marks
                            .iter()
                            .any(|a| a.kind == prev_pdf::annotation::Kind::Note)
                    }))
            {
                options = options.push(ui::aligned(
                    ui::styled(crate::fl!("pages-export-note-icons"), Type::BodySmall)
                        .style(style::on_surface_variant),
                ));
            }
            if export.format == Format::Pdf {
                options = options.push(check(
                    crate::fl!("pages-export-reduce"),
                    export.reduce,
                    ExportMessage::Reduce,
                ));
                options = options.push(check(
                    crate::fl!("pages-export-flatten"),
                    export.flatten,
                    ExportMessage::Flatten,
                ));
                if export.flatten {
                    options = options.push(ui::aligned(
                        ui::styled(crate::fl!("pages-export-flatten-detail"), Type::BodySmall)
                            .style(style::on_surface_variant),
                    ));
                }
                options = options.push(check(
                    crate::fl!("pages-export-encrypt"),
                    export.encrypt,
                    ExportMessage::Encrypt,
                ));
                if export.encrypt {
                    options = options.push(component::text_field(
                        crate::i18n::lasting(crate::fl!("pages-export-password")),
                        &export.password,
                        Backdrop::ContainerHigh,
                        |input| {
                            input
                                .secure(true)
                                .on_input(|value| Message::Export(ExportMessage::Password(value)))
                        },
                    ));
                    options = options.push(component::text_field(
                        crate::i18n::lasting(crate::fl!("pages-export-verify-password")),
                        &export.confirm,
                        Backdrop::ContainerHigh,
                        |input| {
                            input
                                .secure(true)
                                .on_input(|value| Message::Export(ExportMessage::Confirm(value)))
                                .on_submit(send(ExportMessage::Choose))
                        },
                    ));
                }
            } else {
                options = options.push(component::section(crate::fl!("pages-export-resolution")));
                options = options.push(switch::switch(export::RESOLUTIONS.map(|dpi| {
                    choice(
                        crate::fl!("pages-export-dpi", dpi = (dpi.round() as i64)),
                        export.dpi == dpi,
                        send(ExportMessage::Dpi(dpi)),
                    )
                })));
                if export.format == Format::Jpeg {
                    options = options.push(component::section(crate::fl!("pages-export-quality")));
                    options = options.push(switch::switch(export::qualities().into_iter().map(
                        |(label, quality)| {
                            choice(
                                label,
                                export.quality == quality,
                                send(ExportMessage::Quality(quality)),
                            )
                        },
                    )));
                }
                let note = if export.format.is_multipage() {
                    crate::fl!("pages-export-one-file")
                } else {
                    crate::fl!("pages-export-file-per-page")
                };
                options = options.push(ui::aligned(
                    ui::styled(note, Type::BodySmall).style(style::on_surface_variant),
                ));
            }
            options = options.push(check(
                pages_label.clone(),
                export.selected_only,
                ExportMessage::SelectedOnly,
            ));
            if let Some(error) = &export.error {
                options = options.push(ui::aligned(
                    ui::styled(error.as_str(), Type::BodyMedium).style(style::error_text),
                ));
            }

            let actions = row![
                space::horizontal(),
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .size(action_btn_size)
                    .on_press(send(ExportMessage::Cancel)),
                ui::button(ButtonKind::Filled, crate::fl!("pages-export-choose"))
                    .size(action_btn_size)
                    .on_press(send(ExportMessage::Choose)),
            ]
            .spacing(8)
            .align_y(Center);

            let options_box = container(
                component::scroll(options)
                    .width(Fill)
                    .height(iced::Length::Shrink),
            )
            .max_height(max_options_h)
            .width(Fill);

            let body = column![
                ui::styled(crate::fl!("pages-export-title"), title_style),
                options_box,
                actions,
            ]
            .spacing(gap)
            .width(body_width);

            let card = container(body).padding([pad_v, pad_h]).style(style::dialog);
            container(card)
                .center(Fill)
                .padding(iced::Padding {
                    top: top_inset,
                    right: side_inset,
                    bottom: bottom_inset,
                    left: side_inset,
                })
                .style(style::scrim)
                .into()
        });
        iced::widget::stack![base, iced::widget::opaque(overlay)].into()
    }
}
