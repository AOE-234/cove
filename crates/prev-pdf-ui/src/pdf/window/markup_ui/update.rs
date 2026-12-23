use super::*;
use crate::ui::color_picker::Outcome as PickerOutcome;

fn start_eyedropper() -> Task<Message> {
    let rx = crate::color_sampler_macos::start_sample();
    Task::perform(
        async move { rx.await.ok().flatten() },
        Message::ColorEyedropperPicked,
    )
}

fn signature_store_task(
    stopped_msg: fn() -> String,
    op: impl FnOnce(SignatureStore) -> Result<(), String> + Send + 'static,
) -> Task<Message> {
    Task::perform(
        spawn(move || {
            let store = SignatureStore::default_location()
                .ok_or_else(|| crate::fl!("signature-no-data-folder"))?;
            op(store)
        }),
        move |result| Message::SignatureSaved(result.unwrap_or_else(|_| Err(stopped_msg()))),
    )
}

impl PdfWindow {
    fn apply_palette_color(&mut self, palette: ColorPalette, color: Rgb) -> Task<Message> {
        let setting = match palette {
            ColorPalette::Pen => ToolSetting::PenColor(color),
            ColorPalette::Highlight => ToolSetting::HighlightColor(TextMarkup::Highlight, color),
            ColorPalette::Line => {
                let style = self
                    .viewer()
                    .map(|v| v.edit.highlight_style())
                    .filter(|s| *s != TextMarkup::Highlight)
                    .unwrap_or(TextMarkup::Underline);
                ToolSetting::HighlightColor(style, color)
            }
            ColorPalette::Text => ToolSetting::TextColor(color),
            ColorPalette::Note => ToolSetting::NoteColor(color),
        };
        self.viewer_update(PdfMessage::Editing(EditMessage::ToolSetting(
            setting, false,
        )))
    }

    fn apply_picker_outcome(
        &mut self,
        palette: ColorPalette,
        outcome: PickerOutcome,
        allow_restore: bool,
        apply_rgb: impl FnOnce(&mut Self, Rgb) -> Task<Message>,
    ) -> Task<Message> {
        match outcome {
            PickerOutcome::None => Task::none(),
            PickerOutcome::Preview(rgb) => apply_rgb(self, Rgb::from_channels(rgb)),
            PickerOutcome::Commit(rgb) => {
                let apply = apply_rgb(self, Rgb::from_channels(rgb));
                self.commit_custom_swatch(palette, rgb, apply)
            }
            PickerOutcome::StartEyedropper => start_eyedropper(),
            PickerOutcome::RestoreDefaults if allow_restore => {
                self.color_prefs.palette_overrides.remove(palette.key());
                Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()))
            }
            PickerOutcome::RestoreDefaults => Task::none(),
        }
    }

    fn commit_custom_swatch(
        &mut self,
        palette: ColorPalette,
        rgb: [u8; 3],
        apply: Task<Message>,
    ) -> Task<Message> {
        let hex = crate::ui::color_picker::format_hex(rgb);
        self.color_prefs
            .custom_swatches
            .insert(palette.key().to_owned(), hex.clone());
        self.color_prefs.push_recent(hex);
        let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
        Task::batch([apply, sync])
    }

    fn toggle_menu(&mut self, menu: Option<Menu>) -> Task<Message> {
        self.page_tools_pinned = false;
        self.menu = if self.menu == menu { None } else { menu };
        self.color_picker = None;
        if self.menu == Some(Menu::Signatures) {
            return load_signatures();
        }
        Task::none()
    }

    fn close_other_groups(&mut self) {
        self.markup_extras.close();
        self.close_page_tools();
        self.reading.close_panel();
        self.open_menu.close();
    }

    pub(in crate::pdf::window) fn markup_update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToolbarMenu(row, menu, overflow) => {
                self.close_other_groups();
                if self.main_markup_anchor != (row == Bar::Main)
                    || self.markup_option_in_more != overflow
                {
                    self.menu = None;
                }
                self.main_markup_anchor = row == Bar::Main;
                self.markup_option_in_more = overflow && menu.is_some();
                self.markup_option_anchor = None;
                self.toggle_menu(menu)
            }
            Message::MarkupOption(item, menu, in_more)
            | Message::MainMarkupOption(item, menu, in_more) => {
                self.close_other_groups();
                let main = matches!(message, Message::MainMarkupOption(..));
                let toggled = self.main_markup_anchor == main
                    && self.menu == Some(menu)
                    && self.markup_option_anchor == Some(item)
                    && self.markup_option_in_more == in_more;
                if !in_more {
                    self.close_overflow();
                }
                self.menu = (!toggled).then_some(menu);
                self.main_markup_anchor = main;
                self.markup_option_anchor = (!toggled).then_some(item);
                self.markup_option_in_more = in_more && !toggled;
                self.color_picker = None;
                if toggled {
                    return Task::none();
                }
                let target_tool = self
                    .viewer()
                    .and_then(|v| marking_row::Mark::from_item(item).and_then(|mark| mark.tool(v)));
                if let Some(tool) = target_tool
                    && self.viewer().is_some_and(|v| v.edit.tool != tool)
                {
                    return self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(tool)));
                }
                Task::none()
            }
            Message::MarkupExtras(event) => {
                if self.overflow == Some(Bar::Markup) {
                    self.markup_extras.update(event);
                    if self.markup_extras.is_open() {
                        self.close_overflow_tool();
                    }
                }
                Task::none()
            }
            Message::ToggleMarkupBar => {
                self.cancel_customizing();
                if self.overflow == Some(Bar::Markup) {
                    self.close_overflow();
                }
                self.markup_bar = !self.markup_bar;
                if self.strip_laser_options {
                    self.laser.options_open = false;
                    self.strip_laser_options = false;
                }
                if !self.page_tools_pinned {
                    self.menu = None;
                }
                if self.markup_bar {
                    let signatures = if self.signatures.is_empty() {
                        load_signatures()
                    } else {
                        Task::none()
                    };
                    // The bar offers to apply redaction marks.
                    return Task::batch([signatures, self.load_notes()]);
                }
                self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(Tool::Select)))
            }
            Message::Menu(menu) => {
                if matches!(menu, Some(Menu::Shapes | Menu::Signatures)) {
                    return self.markup_update(Message::ToolbarMenu(Bar::Markup, menu, false));
                }
                self.toggle_menu(menu)
            }
            Message::OpenColorPicker(palette, initial) => {
                self.color_picker = if self
                    .color_picker
                    .as_ref()
                    .is_some_and(|(open, _)| *open == palette)
                {
                    None
                } else {
                    Some((
                        palette,
                        crate::ui::color_picker::State::from_rgb(initial.channels()),
                    ))
                };
                Task::none()
            }
            Message::MarkupSwatchClicked(palette, index, rgb) => {
                if let Some((open_palette, picker)) = self.color_picker.as_mut()
                    && *open_palette == palette
                {
                    if picker.replace_mode {
                        let picked = picker.rgb();
                        let hex = crate::ui::color_picker::format_hex(picked);
                        self.color_prefs
                            .palette_overrides
                            .entry(palette.key().to_owned())
                            .or_default()
                            .insert(index.to_string(), hex.clone());
                        self.color_prefs.push_recent(hex);
                        picker.replace_mode = false;
                        let apply = self.apply_palette_color(palette, Rgb::from_channels(picked));
                        let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                        return Task::batch([apply, sync]);
                    }
                    picker.set_rgb(rgb.channels());
                }
                self.apply_palette_color(palette, rgb)
            }
            Message::ColorPickerAction(action) => {
                let Some((palette, picker)) = self.color_picker.as_mut() else {
                    return Task::none();
                };
                let (palette, outcome) = (*palette, picker.apply(action));
                self.apply_picker_outcome(palette, outcome, true, |w, c| {
                    w.apply_palette_color(palette, c)
                })
            }
            Message::ColorEyedropperPicked(picked) => {
                let finish = |picker: &mut crate::ui::color_picker::State| {
                    picker.sampling = false;
                    if let Some(rgb) = picked {
                        picker.set_rgb(rgb);
                    }
                    picked.map_or(PickerOutcome::None, PickerOutcome::Commit)
                };
                if let Some((palette, picker)) = self.color_picker.as_mut() {
                    let (palette, outcome) = (*palette, finish(picker));
                    return self.apply_picker_outcome(palette, outcome, false, |w, c| {
                        w.apply_palette_color(palette, c)
                    });
                }
                if let Some((page, id, picker)) = self.note_custom_picker.as_mut() {
                    let (page, id, outcome) = (*page, id.clone(), finish(picker));
                    return self.apply_picker_outcome(
                        ColorPalette::Note,
                        outcome,
                        false,
                        |w, c| w.apply_note_color(page, id, c),
                    );
                }
                Task::none()
            }
            Message::Edit(message) => {
                if let EditMessage::SetTool(tool) = message {
                    self.laser.deactivate();
                    if let Tool::Shape(shape) = tool {
                        self.last_shape = shape;
                    }
                }
                // A stamp needs the page clear for the next click.
                if matches!(
                    message,
                    EditMessage::SetTool(_) | EditMessage::Delete | EditMessage::PlaceStamp { .. }
                ) && (self.overflow.is_none()
                    || matches!(message, EditMessage::SetTool(Tool::Stamp(_))))
                {
                    self.close_overflow();
                    self.menu = None;
                }
                let refocus = matches!(
                    message,
                    EditMessage::TextMenu(_)
                        | EditMessage::TextRun(_)
                        | EditMessage::BoxStyle(_)
                        | EditMessage::ToggleWrap
                );
                let task = self.viewer_update(PdfMessage::Editing(message));
                if refocus {
                    Task::batch([task, operation::focus(self.text_editor_id.clone())])
                } else {
                    task
                }
            }
            Message::NotesLoaded(generation, edits, notes) => {
                if generation != self.viewer_generation
                    || !self
                        .viewer()
                        .is_some_and(|viewer| viewer.edits_sent() == edits)
                {
                    return Task::none();
                }
                self.replace_notes(edits, notes);
                Task::none()
            }
            Message::ShowAnnotation(page, id) => self.show_annotation(page, &id),
            Message::DeleteNote(page, id) => self.delete_note(page, id),
            Message::FocusNoteTitle => operation::focus(self.note_title_id.clone()),
            Message::FocusNoteBody => operation::focus(self.text_editor_id.clone()),
            Message::SubmitNoteTitle if self.modifiers.logo() => {
                self.viewer_update(PdfMessage::Editing(EditMessage::CommitText))
            }
            Message::SubmitNoteTitle => operation::focus(self.text_editor_id.clone()),
            Message::ToggleNoteExpanded(page, id) => {
                let key = (page, id);
                if self.modifiers.command() {
                    if !self.expanded_notes.remove(&key) {
                        self.expanded_notes.insert(key);
                    }
                } else if self.modifiers.shift() {
                    let ordered: Vec<(usize, String)> = self
                        .notes
                        .iter()
                        .flat_map(|(p, notes)| {
                            notes
                                .iter()
                                .filter(|a| Self::note_in_sidebar(a))
                                .map(move |n| (*p, n.id.clone()))
                        })
                        .collect();
                    let target_idx = ordered.iter().position(|entry| entry == &key);
                    let anchor_idx = ordered
                        .iter()
                        .position(|entry| self.expanded_notes.contains(entry));
                    self.expanded_notes.clear();
                    if let (Some(a), Some(b)) = (anchor_idx, target_idx) {
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        self.expanded_notes.extend(ordered[lo..=hi].iter().cloned());
                    } else {
                        self.expanded_notes.insert(key);
                    }
                } else {
                    let was_only =
                        self.expanded_notes.len() == 1 && self.expanded_notes.contains(&key);
                    self.expanded_notes.clear();
                    if !was_only {
                        self.expanded_notes.insert(key.clone());
                    }
                    if let Some(viewer) = self.viewer_mut()
                        && viewer.edit.selected.as_ref().is_some_and(|sel| sel != &key)
                    {
                        viewer.edit.selected = None;
                    }
                }
                Task::none()
            }
            Message::ToggleNoteColorStrip(page, id) => {
                let key = (page, id);
                self.note_color_strip =
                    (self.note_color_strip.as_ref() != Some(&key)).then_some(key);
                self.note_custom_picker = None;
                Task::none()
            }
            Message::CloseNoteColorStrip => {
                self.note_color_strip = None;
                self.note_custom_picker = None;
                Task::none()
            }
            Message::SetNoteColor(page, id, color) => {
                self.note_color_strip = None;
                self.note_custom_picker = None;
                self.color_prefs
                    .push_recent(crate::ui::color_picker::format_hex(color.channels()));
                let apply = self.apply_note_color(page, id, color);
                let sync = Task::done(Message::ColorPrefsChanged(self.color_prefs.clone()));
                Task::batch([apply, sync])
            }
            Message::NoteColorReady {
                id,
                color,
                ticket,
                annotation,
            } => {
                self.pending_note_colors = self.pending_note_colors.saturating_sub(1);
                // Only outstanding picks are kept. The page follows reorders
                // and a later pick replaces the earlier ticket.
                let target = self
                    .latest_note_color
                    .iter()
                    .find_map(|((page, name), &latest)| {
                        (ticket == latest && *name == id).then_some(*page)
                    });
                let mut tasks = Vec::new();
                if let Some(page) = target {
                    self.latest_note_color.remove(&(page, id.clone()));
                }
                if let Some(page) = target.filter(|&page| self.can_edit_page_note(page)) {
                    if self
                        .viewer()
                        .and_then(|v| v.annotation(page, &id))
                        .is_some()
                    {
                        tasks.push(self.viewer_update(PdfMessage::Editing(
                            EditMessage::SetNoteColor { page, id, color },
                        )));
                    } else if let Some(annotation) = annotation
                        && annotation.id == id
                    {
                        let task = self.viewer_mut().unwrap().set_note_color_loaded(
                            page,
                            *annotation,
                            color,
                        );
                        tasks.push(self.viewer_task(task));
                    }
                }
                if self.pending_note_colors == 0 {
                    if std::mem::take(&mut self.pending_save_after_note_colors) {
                        tasks.push(self.save_everything());
                    }
                    for (export, target) in
                        std::mem::take(&mut self.pending_exports_after_note_colors)
                    {
                        tasks.push(self.run_export_with(export, target));
                    }
                    if std::mem::take(&mut self.pending_print_after_note_colors) {
                        tasks.push(self.print());
                    }
                }
                Task::batch(tasks)
            }
            Message::OpenNoteCustomColor(page, id, initial) => {
                self.note_color_strip = Some((page, id.clone()));
                self.note_custom_picker = Some((
                    page,
                    id,
                    crate::ui::color_picker::State::from_rgb(initial.channels()),
                ));
                Task::none()
            }
            Message::NoteCustomColorAction(action) => {
                let Some((page, id, picker)) = self.note_custom_picker.as_mut() else {
                    return Task::none();
                };
                let (page, id, outcome) = (*page, id.clone(), picker.apply(action));
                self.apply_picker_outcome(ColorPalette::Note, outcome, false, |w, c| {
                    w.apply_note_color(page, id, c)
                })
            }
            Message::EditSidebarNote(page, id) => self.edit_sidebar_note(page, id),
            Message::SidebarNoteReady {
                page,
                id,
                edit_count,
                annotation,
            } => {
                if self.tab_active
                    && let Some(viewer) = self.viewer_mut()
                    && viewer.edits_sent() == edit_count
                    && viewer
                        .edit
                        .selected
                        .as_ref()
                        .is_some_and(|(selected, key)| *selected == page && key == &id)
                    && viewer.edit.text.is_none()
                    && viewer.edit.field.is_none()
                    && let Some(annotation) = annotation
                {
                    viewer.open_text(page, &annotation);
                    return operation::focus(self.text_editor_id.clone());
                }
                Task::none()
            }
            Message::SignaturesLoaded(signatures) => {
                self.signatures = signatures;
                Task::none()
            }
            Message::PlaceSignature(index) => {
                let Some(loaded) = self.signatures.get(index) else {
                    return Task::none();
                };
                let image = Arc::clone(&loaded.bitmap);
                self.menu = None;
                self.viewer_update(PdfMessage::Editing(EditMessage::PlaceStamp {
                    image,
                    // Saved in the file, so it stays in English.
                    subject: "Signature".into(),
                }))
            }
            Message::RemoveSignature(index) => {
                let Some(loaded) = self.signatures.get(index).cloned() else {
                    return Task::none();
                };
                signature_store_task(
                    || crate::fl!("signature-removing-stopped"),
                    move |store| {
                        store
                            .remove(&loaded.signature)
                            .map_err(|error| error.to_string())
                    },
                )
            }
            Message::NewSignature => {
                self.menu = None;
                self.signature_dialog = Some(SignatureDialog {
                    tab: SignatureTab::Draw,
                    strokes: Vec::new(),
                    typed: String::new(),
                    image: None,
                    description: String::new(),
                    error: None,
                    saving: false,
                    pen_width: signature::PEN_WIDTH,
                    ink: signature::INK,
                    text: DialogText::new(),
                });
                Task::none()
            }
            Message::SignatureTab(_)
            | Message::SignatureStroke(_)
            | Message::ClearSignature
            | Message::SignatureText(_)
            | Message::SignaturePenWidth(_)
            | Message::SignatureInk(_)
            | Message::SignatureDescription(_)
            | Message::SignatureImageMade(_) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    match message {
                        Message::SignatureTab(tab) => {
                            dialog.tab = tab;
                            dialog.error = None;
                        }
                        Message::SignatureStroke(stroke) => dialog.strokes.push(stroke),
                        Message::ClearSignature => match dialog.tab {
                            SignatureTab::Draw => dialog.strokes.clear(),
                            SignatureTab::Type => dialog.typed.clear(),
                            SignatureTab::Image => dialog.image = None,
                        },
                        Message::SignatureText(text) => dialog.typed = text,
                        Message::SignaturePenWidth(width) => dialog.pen_width = width,
                        Message::SignatureInk(ink) => dialog.ink = ink,
                        Message::SignatureDescription(text) => dialog.description = text,
                        Message::SignatureImageMade(Ok(png)) => {
                            let handle = ImageHandle::from_bytes(png.clone());
                            dialog.image = Some((png, handle));
                            dialog.error = None;
                        }
                        Message::SignatureImageMade(Err(error)) => dialog.error = Some(error),
                        _ => unreachable!(),
                    }
                }
                Task::none()
            }
            Message::ChooseSignatureImage => {
                Task::perform(dialog::open_files(), Message::SignatureImageChosen)
            }
            Message::SignatureImageChosen(Ok(paths)) => {
                let Some(path) = paths.into_iter().next() else {
                    return Task::none();
                };
                Task::perform(
                    spawn(move || {
                        let format = match crate::filetype::detect_path(&path) {
                            Ok(Some(crate::filetype::FileKind::Image(format))) => format,
                            _ => return Err(crate::fl!("signature-not-an-image")),
                        };
                        let decoded = prev_image::decode::decode_file(&path, format)
                            .map_err(|error| error.describe())?;
                        let frame = decoded
                            .frames
                            .into_iter()
                            .next()
                            .ok_or_else(|| crate::fl!("signature-no-frames"))?;
                        let bitmap = Bitmap {
                            width: frame.width,
                            height: frame.height,
                            pixels: frame.pixels.to_vec(),
                        };
                        signature::from_image(&bitmap)
                            .ok_or_else(|| crate::fl!("signature-not-found"))
                    }),
                    |result| {
                        Message::SignatureImageMade(
                            result.unwrap_or_else(|_| Err(crate::fl!("signature-reading-stopped"))),
                        )
                    },
                )
            }
            Message::SignatureImageChosen(Err(error)) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.error = Some(error);
                }
                Task::none()
            }
            Message::SaveSignature => {
                let Some(dialog) = self.signature_dialog.as_mut() else {
                    return Task::none();
                };
                let png = match dialog.tab {
                    SignatureTab::Draw => {
                        signature::from_strokes(&dialog.strokes, dialog.pen_width, dialog.ink)
                    }
                    SignatureTab::Type => signature::from_text(&dialog.typed, dialog.ink),
                    SignatureTab::Image => dialog.image.as_ref().map(|(png, _)| png.clone()),
                };
                let Some(png) = png else {
                    dialog.error = Some(crate::fl!("signature-sign-first"));
                    return Task::none();
                };
                let description = match dialog.description.trim() {
                    "" if dialog.tab == SignatureTab::Type => dialog.typed.trim().to_owned(),
                    "" => crate::fl!(
                        "signature-default-name",
                        number = (self.signatures.len() + 1)
                    ),
                    description => description.to_owned(),
                };
                dialog.saving = true;
                signature_store_task(
                    || crate::fl!("signature-saving-stopped"),
                    move |store| {
                        store
                            .add(&description, &png)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    },
                )
            }
            Message::SignatureSaved(Ok(())) => {
                let placing = self.signature_dialog.take().is_some();
                let reload = load_signatures();
                if placing {
                    // Show the library with the new signature to place.
                    self.markup_bar = true;
                    self.menu = Some(Menu::Signatures);
                }
                reload
            }
            Message::SignatureSaved(Err(error)) => {
                match self.signature_dialog.as_mut() {
                    Some(dialog) => {
                        dialog.saving = false;
                        dialog.error = Some(error);
                    }
                    None => {
                        self.notice = Some(crate::fl!("signature-change-failed", error = error))
                    }
                }
                Task::none()
            }
            Message::CancelSignature => {
                self.signature_dialog = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }
}
