use super::*;

impl PdfViewer {
    pub(super) fn open_new_note(&mut self, page: usize, rect: Rect) {
        let mut annotation = Annotation::new(new_id(), Kind::Note, rect);
        annotation.style.color = Some(self.edit.note_color());
        annotation.subject = Some("Note".into());
        self.open_text(page, &annotation);
        if let Some(edit) = &mut self.edit.text {
            edit.fresh = true;
        }
    }

    pub(super) fn open_context_text(&mut self, page: usize, point: Point, note: bool) {
        if page >= self.page_count() || self.page_change_pending() {
            return;
        }
        // The page menu bypasses the normal document press. Keep the new editor in view.
        self.search.cancel_pending_jump();
        if note {
            self.open_new_note(page, centered(point, markup::NOTE_SIZE, markup::NOTE_SIZE));
        } else {
            let style = self.edit.text_style;
            let rect = Rect::new(
                point.x,
                point.y,
                point.x + 200.,
                point.y + style.font_size * 1.4 + 8.,
            );
            let mut annotation = Annotation::new(new_id(), Kind::FreeText, rect);
            annotation.style = style;
            annotation.subject = Some("Text Box".into());
            self.open_text(page, &annotation);
            if let Some(edit) = &mut self.edit.text {
                edit.fresh = true;
                edit.unwritten_box = true;
            }
        }
    }

    /// Marks the selected text for redaction, one mark per line.
    pub fn redact_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection() else {
            return Task::none();
        };
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let mut tasks = Vec::new();
        for page in first..=last {
            let (Some(range), Some(text)) = (self.page_selection(page), self.texts.get(&page))
            else {
                continue;
            };
            for rect in text.highlight(range) {
                tasks.push(self.add(
                    page,
                    redaction(rect, self.edit.tools.redact_fill),
                    None,
                    false,
                ));
            }
        }
        self.replace_selection(None);
        Task::batch(tasks)
    }

    /// Turns the text selection into highlight, underline or strikethrough
    /// annotations, one per page.
    pub fn highlight_selection(&mut self, style: TextMarkup) -> Task<PdfMessage> {
        let Some(selection) = self.selection() else {
            return Task::none();
        };
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let mut tasks = Vec::new();
        for page in first..=last {
            let Some((text, range, quads)) = self.selection_with_quads(page) else {
                continue;
            };
            if quads.is_empty() {
                continue;
            }
            let rect = quads
                .iter()
                .map(Quad::bounds)
                .reduce(|a, b| a.union(&b))
                .unwrap_or_default();
            let mut annotation = Annotation::new(new_id(), Kind::Markup { style, quads }, rect);
            annotation.style.color = Some(self.edit.highlight_color(style));
            annotation.contents = text.text(&range);
            annotation.subject = Some(
                match style {
                    TextMarkup::Highlight => "Highlight",
                    TextMarkup::Underline => "Underline",
                    TextMarkup::StrikeOut => "Strikethrough",
                    TextMarkup::Squiggly => "Squiggly",
                }
                .into(),
            );
            tasks.push(self.add(page, annotation, None, false));
        }
        self.replace_selection(None);
        Task::batch(tasks)
    }

    pub(super) fn press_field(&mut self, page: usize, field: Field) -> Task<PdfMessage> {
        match &field.kind {
            FieldKind::Text { .. } => {
                self.edit.field = Some(FieldEdit {
                    page,
                    value: field.value.clone(),
                    field,
                });
                Task::none()
            }
            FieldKind::Checkbox => {
                let value = if field.is_on() {
                    "Off".to_owned()
                } else {
                    field.on_value.clone().unwrap_or_else(|| "Yes".into())
                };
                self.set_field(page, &field, value)
            }
            FieldKind::Radio => match field.on_value.clone() {
                Some(value) if !field.is_on() => self.set_field(page, &field, value),
                _ => Task::none(),
            },
            FieldKind::Choice { .. } => {
                self.edit.choice = Some((page, field));
                Task::none()
            }
            FieldKind::Signature | FieldKind::Button => Task::none(),
        }
    }

    pub(in crate::pdf::viewer) fn set_field(
        &mut self,
        page: usize,
        field: &Field,
        value: String,
    ) -> Task<PdfMessage> {
        if value == field.value {
            return Task::none();
        }
        let entry = self.edit.history.record(Change::Field {
            page,
            id: field.id,
            before: field.value.clone(),
            after: value.clone(),
        });
        self.send(
            page,
            Edit::SetField {
                id: field.id,
                value,
            },
            Sent {
                entry: Some(entry),
                ..Sent::plain(self)
            },
        )
    }

    pub(super) fn commit_field(&mut self) -> Task<PdfMessage> {
        let Some(edit) = self.edit.field.take() else {
            return Task::none();
        };
        self.set_field(edit.page, &edit.field, edit.value)
    }

    /// Opens the text of a note or text box for typing. Returns whether
    /// the annotation has text to edit.
    /// Immediately applies a new colour to a single note annotation as one
    /// undoable document edit (keeping contents, title and position intact).
    pub(in crate::pdf) fn set_note_color_loaded(
        &mut self,
        page: usize,
        before: Annotation,
        color: Rgb,
    ) -> Task<PdfMessage> {
        if before.kind != Kind::Note {
            return Task::none();
        }
        if let Some(edit) = self
            .edit
            .text
            .as_mut()
            .filter(|e| e.page == page && e.annotation.id == before.id)
        {
            edit.annotation.style.color = Some(color);
        }
        if before.style.color == Some(color) {
            return Task::none();
        }
        let mut after = before.clone();
        after.style.color = Some(color);
        self.change(page, before, after, None, None)
    }

    pub(in crate::pdf) fn open_text(&mut self, page: usize, annotation: &Annotation) -> bool {
        if !matches!(annotation.kind, Kind::FreeText | Kind::Note) {
            return false;
        }
        let content = text_editor::Content::with_text(&annotation.contents);
        let title = note_title(annotation).to_owned();
        self.edit.note_title_content = text_editor::Content::with_text(&title);
        self.edit.note_colors_open = false;
        self.edit.note_color_before = None;
        self.edit
            .note_title_content
            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
        self.edit.text_clean_snapshot = Some(content.text());
        self.edit.selected = Some((page, annotation.id.clone()));
        self.edit.text = Some(TextEdit {
            page,
            annotation: annotation.clone(),
            content,
            runs: annotation.runs.clone(),
            fresh: false,
            title,
            unwritten_box: false,
        });
        true
    }

    pub(super) fn commit_text(&mut self) -> Task<PdfMessage> {
        let clean_snapshot = self.edit.text_clean_snapshot.take();
        self.edit.note_colors_open = false;
        let original_color = self.edit.note_color_before.take();
        let Some(edit) = self.edit.text.take() else {
            return Task::none();
        };
        let chosen_color = edit.annotation.style.color;
        let color_changed = original_color.is_some_and(|before| before != chosen_color);
        let title = edit.title.trim();
        let body = edit.content.text();
        let title_changed =
            edit.annotation.kind == Kind::Note && title != note_title(&edit.annotation);
        if !edit.fresh
            && !color_changed
            && !title_changed
            && clean_snapshot.as_deref() == Some(body.as_str())
            && edit.runs == edit.annotation.runs
        {
            return Task::none();
        }
        let text = body.trim_end_matches('\n').to_owned();
        let content_changed = clean_snapshot.as_deref() != Some(body.as_str());
        let mut before = edit.annotation;
        if let Some(color) = original_color {
            before.style.color = color;
        }
        let subject = || {
            if before.kind == Kind::Note && (title_changed || content_changed) {
                Some(if title.is_empty() { "Note" } else { title }.to_owned())
            } else {
                before.subject.clone()
            }
        };
        if (edit.fresh && before.kind == Kind::Note) || edit.unwritten_box {
            // Only a finished note reaches the document and its undo history.
            self.edit.selected = None;
            if text.trim().is_empty() && title.is_empty() {
                return Task::none();
            }
            let subject = subject();
            let mut note = before;
            note.subject = subject;
            note.contents = text;
            note.style.color = chosen_color;
            note.runs = prev_pdf::rich::retext(&edit.runs, &note.contents);
            if !prev_pdf::rich::is_styled(&note.runs) {
                note.runs.clear();
            }
            if edit.unwritten_box {
                note.rect = fit_text(&note);
            }
            return self.add(edit.page, note, None, false);
        }
        if text.trim().is_empty() && before.kind == Kind::FreeText {
            // Empty text boxes go away, as in Preview.
            self.edit.selected = None;
            return self.remove(edit.page, before);
        }
        // The editor kept the runs in step; the trimmed end goes from
        // them as from the text.
        let runs = if content_changed {
            let runs = prev_pdf::rich::retext(&edit.runs, &text);
            if prev_pdf::rich::is_styled(&runs) {
                runs
            } else {
                Vec::new()
            }
        } else {
            before.runs.clone()
        };
        if !color_changed && !title_changed && text == before.contents && runs == before.runs {
            return Task::none();
        }
        let mut after = before.clone();
        after.runs = runs;
        after.subject = subject();
        after.style.color = chosen_color;
        // A title-only edit must leave legacy PDF contents byte-for-byte as read.
        if content_changed {
            after.contents = text;
        }
        if after.kind == Kind::FreeText {
            after.rect = fit_text(&after);
        }
        self.change(edit.page, before, after, None, None)
    }

    /// The page something pasted at `at`, in document space, goes on: the
    /// one nearest it, or the current page.
    fn paste_page(&self, at: Option<(f32, f32)>) -> usize {
        at.and_then(|(x, y)| self.layout.hit_nearest(x, y))
            .map_or(self.current, |(page, _)| page)
            .min(self.page_count().saturating_sub(1))
    }

    /// A `width` by `height` rect on `page` centered on `at`, in document
    /// space, or in the middle of what is visible, kept on the page.
    pub(super) fn placed(&self, page: usize, width: f32, height: f32, at: Option<(f32, f32)>) -> Rect {
        let size = self.info.page_sizes[page];
        let (x, y) = at.unwrap_or((
            self.view.x + self.view.width / 2.0,
            self.view.y + self.view.height / 2.0,
        ));
        let center = self
            .layout
            .to_page(page, x, y)
            .unwrap_or(Point::new(size.width / 2.0, size.height / 2.0));
        let x = center
            .x
            .clamp(width / 2.0, (size.width - width / 2.0).max(width / 2.0));
        let y = center
            .y
            .clamp(height / 2.0, (size.height - height / 2.0).max(height / 2.0));
        Rect::new(
            x - width / 2.0,
            y - height / 2.0,
            x + width / 2.0,
            y + height / 2.0,
        )
    }

    /// Pasted annotations from the context menu have an explicit page and
    /// page-space anchor. Ordinary keyboard Paste keeps its existing layout.
    pub(super) fn paste_image(
        &mut self,
        image: Arc<Bitmap>,
        at: Option<(f32, f32)>,
        exact: Option<(usize, Point)>,
    ) -> Task<PdfMessage> {
        let page = exact.map_or_else(|| self.paste_page(at), |(page, _)| page);
        let size = self.info.page_sizes[page];
        let (width, height) = (image.width as f32 * 0.75, image.height as f32 * 0.75);
        let fit = (size.width * 0.8 / width.max(1.0))
            .min(size.height * 0.8 / height.max(1.0))
            .min(1.0);
        let (width, height) = (width * fit, height * fit);
        let rect = exact.map_or_else(
            || self.placed(page, width, height, at),
            |(_, point)| centered(point, width, height),
        );
        let mut annotation = Annotation::new(new_id(), Kind::Stamp, rect);
        annotation.subject = Some("Image".into());
        self.edit.tool = Tool::Select;
        let content = StampContent::Image {
            image,
            round: false,
            border: None,
        };
        self.add(page, annotation, Some(content), false)
    }

    pub(super) fn paste_text(
        &mut self,
        text: String,
        at: Option<(f32, f32)>,
        exact: Option<(usize, Point)>,
    ) -> Task<PdfMessage> {
        let page = exact.map_or_else(|| self.paste_page(at), |(page, _)| page);
        let mut annotation = Annotation::new(new_id(), Kind::FreeText, Rect::default());
        annotation.style = self.edit.text_style;
        annotation.subject = Some("Text Box".into());
        annotation.contents = text.replace("\r\n", "\n").trim_end().to_owned();
        let fitted = fit_text(&annotation);
        let size = self.info.page_sizes[page];
        let width = fitted.width().min(size.width * 0.9);
        let height = fitted.height().min(size.height * 0.9);
        annotation.rect = exact.map_or_else(
            || self.placed(page, width, height, at),
            |(_, point)| centered(point, width, height),
        );
        self.edit.tool = Tool::Select;
        self.add(page, annotation, None, false)
    }
}
