use super::*;

impl PdfViewer {
    pub(super) fn place_stamp(
        &mut self,
        page: usize,
        image: Arc<Bitmap>,
        subject: String,
        contents: String,
        width: f32,
        at: Option<(f32, f32)>,
    ) -> Task<PdfMessage> {
        let size = self.info.page_sizes[page];
        let ratio = image.height as f32 / image.width.max(1) as f32;
        let width = width.min(size.width * 0.6).min(size.height * 0.6 / ratio);
        let rect = self.placed(page, width, width * ratio, at);
        let mut annotation = Annotation::new(new_id(), Kind::Stamp, rect);
        annotation.subject = Some(subject);
        annotation.contents = contents;
        self.edit.tool = Tool::Select;
        let content = StampContent::Image {
            image,
            round: false,
            border: None,
        };
        self.add(page, annotation, Some(content))
    }

    pub fn undo_state(&self) -> prev_chrome::undo::UndoState {
        if self.page_change_pending() || self.edit.typing_field() || self.edit.circle.is_some() {
            return Default::default();
        }
        if self.edit.text.is_some() {
            let typing = prev_chrome::undo::Label::Step("typing");
            return prev_chrome::undo::UndoState {
                undo: (!self.edit.open.undo.is_empty()).then_some(typing),
                redo: (!self.edit.open.redo.is_empty()).then_some(typing),
            };
        }
        self.edit.history.labels()
    }

    pub(in crate::pdf::viewer) fn editing(&mut self, message: EditMessage) -> Task<PdfMessage> {
        match message {
            EditMessage::Agent(edit) => match *edit {
                AgentEdit::Add { page, annotation } => self.add(page, annotation, None),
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
                } => self.add(page, annotation, Some(content)),
                AgentEdit::Field { page, field, value } => self.set_field(page, &field, value),
                AgentEdit::Pages(change) => self.change_pages(change),
                AgentEdit::MovePages { moving, to } => self.move_pages(&moving, to),
            },
            EditMessage::SetTool(tool) => {
                self.release_hand();
                self.edit.drag = None;
                let circle = self.finish_circle_erase();
                let commit = Task::batch([circle, self.commit_text(), self.commit_field()]);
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
                    self.refitted(page, &mut after, before.has_spare_height());
                }
                self.change(page, before, after, None, None)
            }
            EditMessage::ToolSetting(setting, activate) => self.set_tool_setting(setting, activate),
            EditMessage::Delete => {
                if self.edit.text.as_ref().is_some_and(|edit| edit.fresh) {
                    self.edit.text = None;
                    self.edit.open = OpenText::default();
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
                self.edit.open = OpenText::default();
                self.remove(page, annotation)
            }
            EditMessage::Deselect => {
                let circle = self.finish_circle_erase();
                let commit = self.commit_text();
                let field = self.commit_field();
                self.edit.selected = None;
                self.edit.area = None;
                self.edit.drag = None;
                self.edit.tool = Tool::Select;
                Task::batch([commit, field, circle])
            }
            EditMessage::Undo | EditMessage::Redo => {
                let redo = matches!(message, EditMessage::Redo);
                if !self.undo_state().available(redo) {
                    return Task::none();
                }
                if let Some(edit) = &mut self.edit.text {
                    self.search.cancel_pending_jump();
                    self.edit.open.replay(edit, redo);
                    return Task::none();
                }
                self.edit.selected = None;
                self.edit.field = None;
                self.edit.pending_tab = None;
                // Drop stale previews before applying the history step.
                self.edit.lift = None;
                self.edit.lift_kept = None;
                self.edit.pending_overlays.clear();
                let replay = if redo { Replay::Redo } else { Replay::Undo };
                let steps = self.edit.history.action(replay);
                Task::batch(
                    steps
                        .into_iter()
                        .map(|(step, entry)| self.send_step(step, entry, replay))
                        .collect::<Vec<_>>(),
                )
            }
            EditMessage::CustomSize(input) => {
                self.edit.open.menu = Some(TextMenu::Size(input));
                self.edit.open.hover = None;
                Task::none()
            }
            EditMessage::TextMenu(menu) => {
                self.edit.open.menu = menu;
                self.edit.open.hover = None;
                Task::none()
            }
            EditMessage::TextHover(choice) => {
                self.edit.open.hover = choice;
                Task::none()
            }
            EditMessage::ToggleWrap | EditMessage::BoxStyle(_) | EditMessage::TextRun(_) => {
                self.edit.open.menu = None;
                let Some((page, before)) = self.typing_box() else {
                    return Task::none();
                };
                self.search.cancel_pending_jump();
                let after = self.restyled(page, &before, &message);
                self.change_typing_box(before, after)
            }
            EditMessage::TextAction(action) => {
                self.edit.open.menu = None;
                if let Some(edit) = self.edit.text.as_mut()
                    && self.edit.open.perform(edit, action)
                {
                    self.search.cancel_pending_jump();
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
                    self.edit.open.colors_open = !self.edit.open.colors_open;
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
                    self.edit.open.colors_open = false;
                    let current = edit.annotation.style.color;
                    if current.unwrap_or(Rgb::CREAM_CORAL) != color {
                        let original = *self.edit.open.color_before.get_or_insert(current);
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
                    self.edit.open.title = text_editor::Content::with_text(&cleaned);
                    self.edit
                        .open
                        .title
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
                                    let cleaned = text
                                        .chars()
                                        .filter(|c| !matches!(c, '\r' | '\n'))
                                        .collect();
                                    Edit::Paste(Arc::new(cleaned))
                                }
                                other => other,
                            };
                            self.edit.open.title.perform(Action::Edit(change));
                            let raw = self.edit.open.title.text();
                            let body = raw.trim_end_matches('\n');
                            let clamped = clean_note_title(body);
                            if clamped != body {
                                self.edit.open.title = text_editor::Content::with_text(&clamped);
                                self.edit
                                    .open
                                    .title
                                    .perform(Action::Move(Motion::DocumentEnd));
                            }
                            edit.title = clamped;
                        }
                        other => {
                            self.edit.open.title.perform(other);
                        }
                    }
                }
                Task::none()
            }
            EditMessage::FieldInput(value) => {
                self.field_input(value);
                Task::none()
            }
            EditMessage::FieldAction(action) => {
                self.field_action(action);
                Task::none()
            }
            EditMessage::TabField(back) => self.tab_field(back),
            EditMessage::FoundField(token, target) => {
                if self.edit.pending_tab.as_ref() == Some(&token) {
                    self.edit.pending_tab = None;
                    if let Some(target) = target {
                        let (page, field) = *target;
                        return self.reveal_field(page, field);
                    }
                }
                Task::none()
            }
            EditMessage::StepChoice(back) => {
                self.step_choice(back);
                Task::none()
            }
            EditMessage::ToggleField => self.toggle_field(),
            EditMessage::CommitField => self.commit_field(),
            EditMessage::Choose(value) => self.choose_field(value),
            EditMessage::PlaceStamp { image, subject } => {
                let page = self.current.min(self.page_count().saturating_sub(1));
                self.place_stamp(page, image, subject, String::new(), SIGNATURE_WIDTH, None)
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
                    None => self.add(page, annotation, Some(content)),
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
