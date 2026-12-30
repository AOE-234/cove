use super::*;

fn next(fields: &[Field], after: Option<i32>, back: bool) -> Option<&Field> {
    let pos = after.and_then(|id| fields.iter().position(|f| f.id == id));
    if back {
        fields[..pos.unwrap_or(fields.len())]
            .iter()
            .rev()
            .find(|f| f.fillable())
    } else {
        fields[pos.map_or(0, |i| i + 1)..]
            .iter()
            .find(|f| f.fillable())
    }
}

impl FieldEdit {
    /// An entry already over the form's limit may still be shortened.
    fn accepts(&self, value: &str) -> bool {
        self.field.max_len.is_none_or(|max| {
            let length = value.chars().count();
            length <= max || length < self.value.chars().count()
        })
    }
}

impl Editing {
    /// Whether the focused field takes words. A tick box or round button
    /// keeps the keyboard after a click, without holding a draft.
    pub(in crate::pdf) fn typing_field(&self) -> bool {
        self.field
            .as_ref()
            .is_some_and(|edit| !matches!(edit.field.kind, FieldKind::Checkbox | FieldKind::Radio))
    }

    pub(in crate::pdf) fn field_changed(&self) -> bool {
        self.field
            .as_ref()
            .is_some_and(|edit| edit.field.value != edit.value)
    }
}

impl PdfViewer {
    /// Returns whether it is open. During a page change it is not: an answer
    /// that is being redacted could come back with it.
    pub(in crate::pdf) fn focus_field(&mut self, page: usize, mut field: Field) -> bool {
        if self.marks_wait() {
            return false;
        }
        // A quick Shift-Tab can arrive before the last edit's page snapshot.
        if let Some((_, value)) = self.edit.pending_fields.get(&field.owner) {
            field.value.clone_from(value);
        }
        self.search.cancel_pending_jump();
        self.edit.selected = None;
        self.edit.choice_open = matches!(field.kind, FieldKind::Choice { .. });
        if matches!(
            field.kind,
            FieldKind::Text {
                multiline: true,
                password: false
            }
        ) {
            // Other apps break lines with a bare carriage return.
            let lines = field.value.replace("\r\n", "\n").replace('\r', "\n");
            self.edit.field_content = text_editor::Content::with_text(&lines);
            // At the end, so the next key adds to the comment and never replaces it.
            self.edit
                .field_content
                .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        }
        let value = field.value.clone();
        self.edit.field_size = field.text_size(field.label(&value));
        self.edit.field = Some(FieldEdit { page, field, value });
        true
    }

    pub(super) fn reveal_field(&mut self, page: usize, field: Field) -> Task<PdfMessage> {
        self.reveal(page, field.rect);
        self.focus_field(page, field);
        self.schedule()
    }

    pub(super) fn tab_field(&mut self, back: bool) -> Task<PdfMessage> {
        if self.edit.nothing_chosen {
            return Task::none();
        }
        let open = self.edit.field.is_some();
        let commit = self.commit_field();
        // Saving or Esc leaves the field. Carry on from there.
        let (page, after) = self
            .edit
            .last_field
            .filter(|(page, _)| open || *page == self.current)
            .map_or((self.current, None), |(page, id)| (page, Some(id)));
        let count = self.page_count();
        if count == 0 {
            return commit;
        }
        let mut pages = (0..=count).map(move |offset| {
            let p = if back {
                (page + count - offset) % count
            } else {
                (page + offset) % count
            };
            (p, if offset == 0 { after } else { None })
        });
        while let Some((p, from)) = pages.next() {
            if let Some(markup) = self.markup.get(&p) {
                if let Some(field) = next(&markup.fields, from, back) {
                    return Task::batch([commit, self.reveal_field(p, field.clone())]);
                }
            } else {
                // Scan beyond the pages already in view on the document worker.
                let handle = self.handle.clone();
                let token = iced::widget::Id::unique();
                self.edit.pending_tab = Some(token.clone());
                let scan = self.current(
                    async move {
                        for (page, after) in std::iter::once((p, from)).chain(pages) {
                            let Ok(markup) = handle.markup(page).await.ok()? else {
                                continue;
                            };
                            if let Some(field) = next(&markup.fields, after, back) {
                                return Some(Box::new((page, field.clone())));
                            }
                        }
                        None
                    },
                    move |target| PdfMessage::Editing(EditMessage::FoundField(token, target)),
                );
                return Task::batch([commit, scan]);
            }
        }
        commit
    }

    pub(super) fn field_input(&mut self, value: String) {
        let Some(edit) = &mut self.edit.field else {
            return;
        };
        if !matches!(
            edit.field.kind,
            FieldKind::Text { .. } | FieldKind::Choice { editable: true, .. }
        ) || !edit.accepts(&value)
        {
            return;
        }
        self.search.cancel_pending_jump();
        self.edit.choice_open = false;
        self.edit.field_size = edit.field.text_size(&value);
        edit.value = value;
    }

    pub(super) fn field_action(&mut self, action: text_editor::Action) {
        let Some(edit) = &self.edit.field else {
            return;
        };
        let changed = action.is_edit();
        let content = &mut self.edit.field_content;
        let cursor = content.cursor();
        content.perform(action);
        if changed {
            let value = content.text();
            if edit.accepts(&value) {
                self.field_input(value);
            } else {
                *content = text_editor::Content::with_text(&edit.value);
                content.move_to(cursor);
            }
        }
    }

    pub(super) fn toggle_field(&mut self) -> Task<PdfMessage> {
        let Some(edit) = &self.edit.field else {
            return Task::none();
        };
        let value = match edit.field.kind {
            FieldKind::Choice { .. } => {
                self.edit.choice_open = !self.edit.choice_open;
                return Task::none();
            }
            FieldKind::Checkbox if edit.field.is_on() => "Off".to_owned(),
            FieldKind::Checkbox => edit.field.on_value.clone().unwrap_or_else(|| "Yes".into()),
            FieldKind::Radio => {
                let Some(on) = edit.field.on_value.clone() else {
                    return Task::none();
                };
                on
            }
            _ => return Task::none(),
        };
        let mut edit = self.edit.field.take().unwrap();
        let task = self.set_field(edit.page, &edit.field, value.clone());
        edit.field.value.clone_from(&value);
        edit.value = value;
        self.edit.field = Some(edit);
        task
    }

    /// After a failed change, the open tick box, button or choice holds what
    /// the page has, or a later change still on its way. Typed words stay.
    pub(super) fn reread_field(&mut self, owner: i32) {
        let Some(edit) = self.edit.field.as_mut().filter(|edit| {
            edit.field.owner == owner && !matches!(edit.field.kind, FieldKind::Text { .. })
        }) else {
            return;
        };
        let sent = self.edit.pending_fields.get(&owner).map(|(_, value)| value);
        let shown = self.markup.get(&edit.page).and_then(|markup| {
            let field = markup.fields.iter().find(|field| field.id == edit.field.id);
            field.map(|field| &field.value)
        });
        let Some(value) = sent.or(shown) else {
            return;
        };
        if edit.value == edit.field.value {
            edit.value.clone_from(value);
            self.edit.field_size = edit.field.text_size(edit.field.label(value));
        }
        edit.field.value.clone_from(value);
    }

    pub(super) fn step_choice(&mut self, back: bool) {
        let Some(edit) = self.edit.field.as_mut() else {
            return;
        };
        let FieldKind::Choice { options, .. } = &edit.field.kind else {
            return;
        };
        if options.is_empty() {
            return;
        }
        let current = options.iter().position(|o| o.value == edit.value);
        let last = options.len() - 1;
        let index = if back {
            current.map_or(last, |i| i.saturating_sub(1))
        } else {
            current.map_or(0, |i| (i + 1).min(last))
        };
        edit.value.clone_from(&options[index].value);
        self.edit.field_size = edit.field.text_size(&options[index].label);
        self.edit.choice_open = true;
    }

    pub(super) fn choose_field(&mut self, value: String) -> Task<PdfMessage> {
        let Some(edit) = self.edit.field.as_mut() else {
            return Task::none();
        };
        if !matches!(edit.field.kind, FieldKind::Choice { .. }) {
            return Task::none();
        }
        edit.value = value;
        self.commit_field()
    }
}
