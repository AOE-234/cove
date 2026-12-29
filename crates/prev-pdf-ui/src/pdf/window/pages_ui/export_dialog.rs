use super::{column, *};
use crate::pdf::window::leaving::Leaving;

impl ExportDialog {
    fn password_error(&self) -> Option<String> {
        if self.format != Format::Pdf || !self.encrypt {
            None
        } else if self.password.is_empty() {
            Some(crate::fl!("pages-export-no-password"))
        } else {
            (self.password != self.confirm).then(|| crate::fl!("pages-export-password-mismatch"))
        }
    }
}

impl PdfWindow {
    pub(in crate::pdf::window) fn export_update(
        &mut self,
        message: ExportMessage,
    ) -> Task<Message> {
        let message = match message {
            ExportMessage::Done(result) => {
                self.exports_running = self.exports_running.saturating_sub(1);
                self.notice = Some(
                    result.unwrap_or_else(|error| crate::fl!("pages-export-failed", error = error)),
                );
                return Task::none();
            }
            message => message,
        };
        let Some(export) = self.export_dialog.as_mut() else {
            return Task::none();
        };
        match message {
            ExportMessage::Format(format) => export.format = format,
            ExportMessage::Dpi(dpi) => export.dpi = dpi,
            ExportMessage::Quality(quality) => export.quality = quality,
            ExportMessage::SelectedOnly(selected) => export.selected_only = selected,
            ExportMessage::Reduce(reduce) => export.reduce = reduce,
            // One or the other: marks drawn into the pages could not be left out.
            ExportMessage::Flatten(on) => {
                export.marks = if on { Marks::Flatten } else { Marks::Keep };
            }
            ExportMessage::Clean(on) => {
                export.marks = if on { Marks::Remove } else { Marks::Keep };
            }
            ExportMessage::Encrypt(encrypt) => export.encrypt = encrypt,
            ExportMessage::Password(password) => export.password = password,
            ExportMessage::Confirm(confirm) => export.confirm = confirm,
            ExportMessage::Cancel => self.export_dialog = None,
            ExportMessage::Choose => {
                export.error = export.password_error();
                if export.error.is_some() {
                    return Task::none();
                }
                let stem = self
                    .path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| crate::fl!("pages-export-untitled"));
                let stem = match export.marks {
                    Marks::Remove if export.format == Format::Pdf => {
                        crate::fl!("pages-export-clean-file-name", name = stem)
                    }
                    _ if export.format == Format::Pdf && !export.selected_only => {
                        crate::fl!("pages-export-file-name", name = stem)
                    }
                    _ => stem,
                };
                // Without the direction marks right to left languages
                // place around values, which would end up in the name.
                let stem = stem.replace(['\u{2068}', '\u{2069}'], "");
                let name = format!("{stem}.{}", export.format.extension());
                return Task::perform(
                    dialog::save_file(crate::fl!("pages-export-title"), name),
                    |result| Message::Export(ExportMessage::Target(result)),
                );
            }
            ExportMessage::Target(Ok(Some(target))) => {
                // The dialog and its choices stay up when the export cannot go ahead.
                let same = crate::saving::same_file(&target, &self.path) || target == self.path;
                // The password can be edited while the Save panel is open.
                export.error = if same {
                    Some(crate::fl!("pages-export-same-file"))
                } else {
                    export.password_error()
                };
                if export.error.is_none() {
                    return self.run_export(target);
                }
            }
            ExportMessage::Target(Ok(None)) => {}
            ExportMessage::Target(Err(error)) => {
                export.error = Some(crate::fl!("pdf-file-dialog-failed", error = error));
            }
            ExportMessage::Done(_) => {}
        }
        Task::none()
    }

    fn run_export(&mut self, target: PathBuf) -> Task<Message> {
        let Some(export) = self.export_dialog.take() else {
            return Task::none();
        };
        let target = prev_store::atomic::ExportTarget::capture(target);
        self.leave(Leaving::Export(Box::new(export), target))
    }

    /// Follows the pages chosen for an export to their new places. One with
    /// none of them left is given up.
    pub(in crate::pdf::window) fn renumber_exports(
        &mut self,
        new_of: &std::collections::HashMap<usize, usize>,
    ) {
        let shown = self.viewer().map(PdfViewer::target_pages);
        let mut lost = false;
        let mut follow = |export: &mut ExportDialog| {
            export.pages.retain_mut(|page| {
                let new = new_of.get(page);
                *page = new.copied().unwrap_or_default();
                new.is_some()
            });
            export.pages.sort_unstable();
            if export.pages.is_empty() && !export.selected_only {
                export.pages = shown.clone().unwrap_or_default();
            }
            lost |= export.pages.is_empty();
            !export.pages.is_empty()
        };
        self.leaving.retain_mut(|way| match way {
            Leaving::Export(export, _) => follow(export),
            Leaving::Print | Leaving::Copy(..) => true,
        });
        self.export_dialog.take_if(|export| !follow(export));
        if lost {
            self.notice = Some(crate::fl!("pages-export-pages-gone"));
        }
    }

    pub(in crate::pdf::window) fn run_export_with(
        &mut self,
        export: ExportDialog,
        target: prev_store::atomic::ExportTarget,
    ) -> Task<Message> {
        if *target == self.path || crate::saving::same_file(&target, &self.path) {
            self.notice = Some(crate::fl!("pages-export-same-file"));
            return Task::none();
        }
        // Like Print, flatten the in-memory edits, or leave them out, without
        // forcing a write to the editable original. Its normal autosave
        // remains independent.
        let save = if export.format == Format::Pdf && export.marks != Marks::Keep {
            self.commit_typing()
        } else {
            self.save_everything()
        };
        let original = self.path.clone();
        let State::Ready(viewer) = &self.state else {
            return save;
        };
        let pages = if export.selected_only {
            export.pages.clone()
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
                marks: export.marks,
            };
            let destination = target;
            self.exports_running += 1;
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
            let exported = Task::perform(receiver, move |result| {
                Message::Export(ExportMessage::Done(
                    flatten(result)
                        .map(|()| crate::fl!("pages-export-done", name = name.as_str()))
                        .map_err(|error| error.describe()),
                ))
            });
            return Task::batch([save, exported]);
        }
        let displays: Vec<_> = pages
            .iter()
            .map(|page| {
                (
                    *page + 1,
                    viewer.handle.display(*page),
                    viewer.image_edits(*page).to_vec(),
                )
            })
            .collect();
        let (format, dpi, quality) = (export.format, export.dpi, export.quality);
        self.exports_running += 1;
        let exported = Task::perform(
            async move {
                let mut rendered: Vec<Arc<dyn PageDisplay>> = Vec::new();
                for (number, display, edits) in displays {
                    let page = flatten(display.await).map_err(|error| error.describe())?;
                    if export::too_large(&page, format, dpi) {
                        return Err(crate::fl!(
                            "pages-export-page-too-large",
                            page = number,
                            dpi = (dpi.round() as i64)
                        ));
                    }
                    rendered.push(if edits.is_empty() {
                        page
                    } else {
                        page.sharpened(&edits).map_err(|error| error.describe())?
                    });
                }
                spawn(move || export::write_images(&target, &rendered, format, dpi, quality))
                    .await
                    .unwrap_or_else(|_| Err(crate::fl!("pages-export-stopped")))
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
        let selected = export.pages.len();
        let pages_label = crate::fl!("pages-export-selected-only", count = selected);
        let overlay = iced::widget::responsive(move |bounds| {
            let send = |message: ExportMessage| Message::Export(message);
            let options = |compact: bool| {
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
                        crate::ui::toggle(checked)
                            .size(20)
                            .on_toggle(move |value| send(message(value))),
                    ]
                    .spacing(12)
                    .align_y(iced::Center)
                };

                let mut options = column![
                    component::section(crate::fl!("pages-export-format")),
                    formats,
                ]
                .spacing(if compact { 6 } else { 12 })
                .width(Fill);
                if (export.marks == Marks::Flatten || export.format != Format::Pdf)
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
                    for (marks, label, detail, message) in [
                        (
                            Marks::Remove,
                            crate::fl!("pages-export-without-marks"),
                            crate::fl!("pages-export-without-marks-detail"),
                            ExportMessage::Clean as fn(bool) -> ExportMessage,
                        ),
                        (
                            Marks::Flatten,
                            crate::fl!("pages-export-flatten"),
                            crate::fl!("pages-export-flatten-detail"),
                            ExportMessage::Flatten,
                        ),
                    ] {
                        let on = export.marks == marks;
                        options = options.push(check(label, on, message));
                        if on {
                            options = options.push(ui::aligned(
                                ui::styled(detail, Type::BodySmall)
                                    .style(style::on_surface_variant),
                            ));
                        }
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
                                input.secure(true).on_input(|value| {
                                    Message::Export(ExportMessage::Password(value))
                                })
                            },
                        ));
                        options = options.push(component::text_field(
                            crate::i18n::lasting(crate::fl!("pages-export-verify-password")),
                            &export.confirm,
                            Backdrop::ContainerHigh,
                            |input| {
                                input
                                    .secure(true)
                                    .on_input(|value| {
                                        Message::Export(ExportMessage::Confirm(value))
                                    })
                                    .on_submit(send(ExportMessage::Choose))
                            },
                        ));
                    }
                } else {
                    options =
                        options.push(component::section(crate::fl!("pages-export-resolution")));
                    options = options.push(switch::switch(export::RESOLUTIONS.map(|dpi| {
                        choice(
                            crate::fl!("pages-export-dpi", dpi = (dpi.round() as i64)),
                            export.dpi == dpi,
                            send(ExportMessage::Dpi(dpi)),
                        )
                    })));
                    if export.format == Format::Jpeg {
                        options =
                            options.push(component::section(crate::fl!("pages-export-quality")));
                        options = options.push(switch::switch(
                            export::qualities().into_iter().map(|(label, quality)| {
                                choice(
                                    label,
                                    export.quality == quality,
                                    send(ExportMessage::Quality(quality)),
                                )
                            }),
                        ));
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

                options
            };
            ui::export::card(
                bounds,
                crate::fl!("pages-export-title"),
                options,
                send(ExportMessage::Cancel),
                (
                    crate::fl!("pages-export-choose"),
                    Some(send(ExportMessage::Choose)),
                ),
            )
        });
        iced::widget::stack![base, iced::widget::opaque(overlay)].into()
    }
}
