use super::*;

impl PdfViewer {
    pub(in crate::pdf::viewer) fn editing(&mut self, message: EditMessage) -> Task<PdfMessage> {
        match message {
            EditMessage::Agent(edit) => match *edit {
                AgentEdit::Add { page, annotation } => self.add(page, annotation, None, false),
                AgentEdit::Change {
                    page,
                    before,
                    after,
                } => self.change(page, *before, *after, None, None),
                AgentEdit::Remove { page, annotation } => self.remove(page, annotation),
                AgentEdit::AddStamp {
                    page,
                    annotation,
                    content,
                } => self.add(page, annotation, Some(content), false),
                AgentEdit::Field { page, field, value } => self.set_field(page, &field, value),
                AgentEdit::Pages(change) => self.change_pages(change),
                AgentEdit::MovePages { moving, to } => self.move_pages(&moving, to),
            },
            EditMessage::SetTool(tool) => {
                self.release_hand();
                self.edit.drag = None;
                let circle = self.finish_circle_erase();
                let commit = Task::batch([circle, self.commit_text()]);
                self.edit.favorite_text = None;
                self.edit.tool = tool;
                if let Tool::Highlight(style) = tool {
                    let setting = ToolSetting::HighlightStyle(style);
                    let mut tools = self.edit.tools;
                    setting.apply(&mut tools);
                    if tools != self.edit.tools {
                        self.edit.set_tools(tools);
                        self.requests.push(Request::MarkupSettingChanged(setting));
                    }
                }
                if let Tool::Highlight(style) = tool
                    && self.selection().is_some()
                {
                    // Highlighting a selection applies right away while keeping
                    // the chosen highlight tool sticky for further passes.
                    return Task::batch([commit, self.highlight_selection(style)]);
                }
                if tool == Tool::Redact && self.selection().is_some() {
                    return Task::batch([commit, self.redact_selection()]);
                }
                if tool != Tool::Select {
                    self.edit.selected = None;
                }
                if tool != Tool::Area {
                    self.edit.area = None;
                }
                commit
            }
            EditMessage::Style(change) => {
                if !self.edit.image_mode {
                    let setting = match change {
                        StyleChange::TextColor(color) => Some(ToolSetting::TextColor(color)),
                        StyleChange::Font(font) => Some(ToolSetting::TextFont(font)),
                        StyleChange::FontSize(size) => Some(ToolSetting::TextSize(size)),
                        _ => None,
                    };
                    if let Some(setting) = setting {
                        return self.set_tool_setting(setting, false);
                    }
                }
                if change.is_text() {
                    change.apply(&mut self.edit.text_style);
                } else {
                    change.apply(&mut self.edit.style);
                }
                let Some((page, before)) = self
                    .selected_annotation()
                    .map(|(page, annotation)| (page, annotation.clone()))
                else {
                    return Task::none();
                };
                if before.kind == Kind::Stamp {
                    return Task::none();
                }
                let mut after = before.clone();
                change.apply(&mut after.style);
                if after.kind == Kind::FreeText {
                    after.rect = fit_text(&after);
                }
                self.change(page, before, after, None, None)
            }
            EditMessage::ToolSetting(setting, activate) => self.set_tool_setting(setting, activate),
            EditMessage::Delete => {
                if self.edit.text.as_ref().is_some_and(|edit| {
                    (edit.fresh && edit.annotation.kind == Kind::Note) || edit.unwritten_box
                }) {
                    self.edit.text = None;
                    self.edit.text_clean_snapshot = None;
                    self.edit.selected = None;
                    return Task::none();
                }
                let Some((page, annotation)) = self
                    .selected_annotation()
                    .map(|(page, annotation)| (page, annotation.clone()))
                else {
                    return Task::none();
                };
                self.edit.selected = None;
                self.edit.text = None;
                self.edit.text_clean_snapshot = None;
                self.remove(page, annotation)
            }
            EditMessage::Deselect => {
                let circle = self.finish_circle_erase();
                let commit = self.commit_text();
                let field = self.commit_field();
                self.edit.selected = None;
                self.edit.area = None;
                self.edit.choice = None;
                self.edit.drag = None;
                self.edit.tool = Tool::Select;
                Task::batch([commit, field, circle])
            }
            EditMessage::Undo | EditMessage::Redo
                if self.page_change_pending()
                    || self.edit.text.is_some()
                    || self.edit.field.is_some()
                    || self.edit.circle.is_some() =>
            {
                Task::none()
            }
            EditMessage::Undo | EditMessage::Redo => {
                self.edit.selected = None;
                // Drop any in-flight move/circle lifts or pending stroke
                // overlays immediately so Undo/Redo never flashes stale frames.
                self.edit.lift = None;
                self.edit.lift_kept = None;
                self.edit.pending_overlays.clear();
                let (steps, replay) = if matches!(message, EditMessage::Undo) {
                    (self.edit.history.undo_action(), Replay::Undo)
                } else {
                    (self.edit.history.redo_action(), Replay::Redo)
                };
                Task::batch(
                    steps
                        .into_iter()
                        .map(|(step, entry)| self.send_step(step, entry, replay))
                        .collect::<Vec<_>>(),
                )
            }
            EditMessage::TextAction(action) => {
                if let Some(edit) = self.edit.text.as_mut() {
                    let edits = action.is_edit();
                    edit.content.perform(action);
                    if edits {
                        // Typing can resume after Next, without a new canvas press.
                        self.search.cancel_pending_jump();
                        self.edit.text_clean_snapshot = None;
                        edit.runs = prev_pdf::rich::retext(&edit.runs, &edit.content.text());
                    }
                }
                Task::none()
            }
            EditMessage::TextRun(change) => {
                if let Some(edit) = self.edit.text.as_mut()
                    && let Some(range) = crate::pdf::rich_editor::selection(&edit.content)
                {
                    self.search.cancel_pending_jump();
                    self.edit.text_clean_snapshot = None;
                    edit.runs =
                        prev_pdf::rich::restyle(&edit.runs, &edit.content.text(), range, change);
                }
                Task::none()
            }
            EditMessage::CommitText => self.commit_text(),
            EditMessage::FinishCircleErase => self.finish_circle_erase(),
            EditMessage::ToggleNoteColors => {
                if self
                    .edit
                    .text
                    .as_ref()
                    .is_some_and(|edit| edit.annotation.kind == Kind::Note)
                {
                    self.edit.note_colors_open = !self.edit.note_colors_open;
                }
                Task::none()
            }
            EditMessage::NoteColor(color) => {
                if let Some(edit) = self
                    .edit
                    .text
                    .as_mut()
                    .filter(|edit| edit.annotation.kind == Kind::Note)
                {
                    self.edit.note_colors_open = false;
                    let current = edit.annotation.style.color;
                    if current.unwrap_or(Rgb::CREAM_CORAL) != color {
                        let original = *self.edit.note_color_before.get_or_insert(current);
                        edit.annotation.style.color =
                            if original.unwrap_or(Rgb::CREAM_CORAL) == color {
                                original
                            } else {
                                Some(color)
                            };
                    }
                }
                Task::none()
            }
            EditMessage::SetNoteColor { page, id, color } => {
                if let Some(before) = self.annotation(page, &id).cloned() {
                    self.set_note_color_loaded(page, before, color)
                } else {
                    Task::none()
                }
            }
            EditMessage::NoteTitle(title) => {
                if let Some(edit) = self
                    .edit
                    .text
                    .as_mut()
                    .filter(|edit| edit.annotation.kind == Kind::Note)
                {
                    let cleaned = clean_note_title(&title);
                    edit.title = cleaned.clone();
                    self.edit.note_title_content = text_editor::Content::with_text(&cleaned);
                    self.edit
                        .note_title_content
                        .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
                }
                Task::none()
            }
            EditMessage::NoteTitleAction(action) => {
                if let Some(edit) = self
                    .edit
                    .text
                    .as_mut()
                    .filter(|edit| edit.annotation.kind == Kind::Note)
                {
                    use iced::widget::text_editor::{Action, Edit, Motion};
                    match action {
                        Action::Edit(Edit::Enter)
                        | Action::Edit(Edit::Insert('\r' | '\n' | '\t')) => {}
                        Action::Edit(change) => {
                            self.search.cancel_pending_jump();
                            let change = match change {
                                Edit::Paste(text) => {
                                    let cleaned = text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
                                    Edit::Paste(Arc::new(cleaned))
                                }
                                other => other,
                            };
                            self.edit.note_title_content.perform(Action::Edit(change));
                            let raw = self.edit.note_title_content.text();
                            let body = raw.trim_end_matches('\n');
                            let clamped = clean_note_title(body);
                            if clamped != body {
                                self.edit.note_title_content =
                                    text_editor::Content::with_text(&clamped);
                                self.edit
                                    .note_title_content
                                    .perform(Action::Move(Motion::DocumentEnd));
                            }
                            edit.title = clamped;
                        }
                        other => {
                            self.edit.note_title_content.perform(other);
                        }
                    }
                }
                Task::none()
            }
            EditMessage::FieldInput(value) => {
                if let Some(edit) = self.edit.field.as_mut() {
                    self.search.cancel_pending_jump();
                    edit.value = value;
                }
                Task::none()
            }
            EditMessage::CommitField => self.commit_field(),
            EditMessage::Choose(value) => {
                let Some((page, field)) = self.edit.choice.take() else {
                    return Task::none();
                };
                self.set_field(page, &field, value)
            }
            EditMessage::CloseChoice => {
                self.edit.choice = None;
                Task::none()
            }
            EditMessage::PlaceStamp { image, subject } => {
                let page = self.current.min(self.page_count().saturating_sub(1));
                let size = self.info.page_sizes[page];
                let width = SIGNATURE_WIDTH.min(size.width * 0.6);
                let height = width * image.height as f32 / image.width.max(1) as f32;
                let rect = self.placed(page, width, height, None);
                let mut annotation = Annotation::new(new_id(), Kind::Stamp, rect);
                annotation.subject = Some(subject);
                self.edit.tool = Tool::Select;
                let content = StampContent::Image {
                    image,
                    round: false,
                    border: None,
                };
                self.add(page, annotation, Some(content), false)
            }
            EditMessage::PasteImage(image, at) => self.paste_image(image, at, None),
            EditMessage::PasteText(text, at) => self.paste_text(text, at, None),
            EditMessage::CreateContextText { page, point, note } => {
                self.open_context_text(page, point, note);
                Task::none()
            }
            EditMessage::PasteOnPage { page, point, clip } => {
                if page >= self.page_count() || self.page_change_pending() {
                    return Task::none();
                }
                match *clip {
                    crate::paste::Clip::Image(image) => {
                        self.paste_image(Arc::new(image), None, Some((page, point)))
                    }
                    crate::paste::Clip::Text(text) => {
                        self.paste_text(text, None, Some((page, point)))
                    }
                    _ => Task::none(),
                }
            }
            EditMessage::LoupeRendered(render) => {
                let LoupeRender {
                    page,
                    annotation,
                    before,
                    image,
                } = *render;
                let Some(image) = image else {
                    return Task::none();
                };
                let content = StampContent::Image {
                    image,
                    round: true,
                    border: Some((LOUPE_BORDER, LOUPE_BORDER_WIDTH)),
                };
                match before {
                    None => self.add(page, annotation, Some(content), false),
                    Some(before) => self.change(page, before, annotation, None, Some(content)),
                }
            }
            EditMessage::Lifted(id, images) => {
                let Some((without, alone, source)) = images else {
                    return self.editing(EditMessage::LiftUploaded(id, None));
                };
                for lift in [&mut self.edit.lift, &mut self.edit.lift_kept]
                    .into_iter()
                    .flatten()
                    .filter(|lift| lift.id == id)
                {
                    lift.source = Some(source.clone());
                }
                // Upload to the GPU before showing so the first frame has the
                // texture ready; circle-erase skips the unused `alone` bitmap.
                let upload =
                    |handle: ImageHandle| iced_runtime::image::allocate(handle).map(Result::ok);
                match alone {
                    Some(alone) => upload(without).then(move |without| {
                        let id = id.clone();
                        upload(alone.clone()).map(move |alone| {
                            let pair = without.clone().zip(alone).map(|(w, a)| (w, Some(a)));
                            PdfMessage::Editing(EditMessage::LiftUploaded(id.clone(), pair))
                        })
                    }),
                    None => upload(without).map(move |without| {
                        PdfMessage::Editing(EditMessage::LiftUploaded(
                            id.clone(),
                            without.map(|w| (w, None)),
                        ))
                    }),
                }
            }
            EditMessage::LiftUploaded(id, uploaded) => {
                // They may arrive after the click that asked for them.
                for slot in [&mut self.edit.lift, &mut self.edit.lift_kept] {
                    match slot.as_mut() {
                        Some(lift) if lift.id == id && lift.images.is_none() => match uploaded {
                            Some((without, alone)) => {
                                lift.images = Some((
                                    without.handle().clone(),
                                    alone.as_ref().map(|a| a.handle().clone()),
                                ));
                                lift.uploaded = Some((without, alone));
                                break;
                            }
                            None => *slot = None,
                        },
                        _ => {}
                    }
                }
                Task::none()
            }
            EditMessage::Drafted(render) => {
                let Some(image) = render.image.clone() else {
                    return self.editing(EditMessage::DraftUploaded(render, None));
                };
                // On the GPU before it replaces the last one, so no frame
                // goes without.
                iced_runtime::image::allocate(image).map(move |uploaded| {
                    PdfMessage::Editing(EditMessage::DraftUploaded(render.clone(), uploaded.ok()))
                })
            }
            EditMessage::DraftUploaded(render, uploaded) => {
                let Some(lift) = self
                    .edit
                    .lift
                    .as_mut()
                    .filter(|lift| lift.id == render.shape.id)
                else {
                    return Task::none();
                };
                lift.drafting = false;
                if uploaded.is_none() && lift.circle.is_some() {
                    // The next pointer change can ask again. Do not spin if
                    // the renderer cannot allocate this image.
                    return Task::none();
                }
                if let Some(uploaded) = uploaded {
                    let render = *render;
                    lift.draft = Some(Draft {
                        image: uploaded.handle().clone(),
                        _uploaded: uploaded,
                        shape: render.shape,
                        area: render.area,
                    });
                }
                // The pointer may have gone on while this one rendered.
                self.request_draft()
            }
            EditMessage::Copied(error) => {
                if let Some(error) = error {
                    self.requests.push(Request::Notice(crate::fl!(
                        "markup-copy-area-failed",
                        error = error
                    )));
                }
                Task::none()
            }
        }
    }
}
