use super::*;

pub(super) struct BoxSnapshot {
    text: String,
    title: String,
    cursor: text_editor::Cursor,
    runs: Vec<prev_pdf::annotation::TextRun>,
    annotation: Annotation,
    tall: bool,
    clean: bool,
    steps: usize,
}

impl OpenText {
    fn snapshot(&self, edit: &TextEdit) -> BoxSnapshot {
        BoxSnapshot {
            text: edit.content.text(),
            title: edit.title.clone(),
            cursor: edit.content.cursor(),
            runs: edit.runs.clone(),
            annotation: edit.annotation.clone(),
            tall: self.tall,
            clean: self.clean.is_some(),
            steps: self.active_steps,
        }
    }

    fn record(&mut self, before: BoxSnapshot) {
        self.steps.truncate(self.active_steps);
        self.redo.clear();
        self.typing = None;
        self.undo.push(before);
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    /// Performs `change` in the words or the title as an undo step of its
    /// own, or as more of the word being typed there. Returns whether it
    /// changed anything.
    fn typed(
        &mut self,
        edit: &mut TextEdit,
        change: text_editor::Edit,
        in_title: bool,
        perform: impl FnOnce(&mut Self, &mut TextEdit, text_editor::Action),
    ) -> bool {
        use std::time::{Duration, Instant};
        use text_editor::Edit;

        let last = self.typing.take();
        let now = Instant::now();
        let insert = matches!(change, Edit::Insert(_));
        let word = matches!(change, Edit::Insert(c) if !c.is_whitespace());
        let goes_on = insert
            && last.is_some_and(|(at, title)| {
                title == in_title && now.duration_since(at) < Duration::from_secs(1)
            });
        let before = (!goes_on).then(|| self.snapshot(edit));
        perform(self, edit, text_editor::Action::Edit(change));
        if let Some(before) = before {
            if before.text == edit.content.text() && before.title == edit.title {
                return false;
            }
            self.record(before);
        }
        self.typing = word.then_some((now, in_title));
        true
    }

    pub(super) fn perform_title(&mut self, edit: &mut TextEdit, change: text_editor::Edit) {
        self.typed(edit, change, true, |open, edit, action| {
            open.title.perform(action);
            let raw = open.title.text();
            let body = raw.trim_end_matches('\n');
            edit.title = clean_note_title(body);
            if edit.title != body {
                open.show_title(&edit.title);
            }
        });
    }

    fn show_title(&mut self, title: &str) {
        self.title = text_editor::Content::with_text(title);
        self.title
            .perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    }

    pub(super) fn choose_note_color(&mut self, edit: &mut TextEdit, color: Rgb) {
        self.colors_open = false;
        let current = edit.annotation.style.color;
        if current.unwrap_or(Rgb::CREAM_CORAL) == color {
            return;
        }
        self.record(self.snapshot(edit));
        let original = *self.color_before.get_or_insert(current);
        edit.annotation.style.color = if original.unwrap_or(Rgb::CREAM_CORAL) == color {
            original
        } else {
            Some(color)
        };
    }

    pub(super) fn perform(&mut self, edit: &mut TextEdit, action: text_editor::Action) -> bool {
        let text_editor::Action::Edit(change) = action else {
            self.typing = None;
            edit.content.perform(action);
            return false;
        };
        if !self.typed(edit, change, false, |_, edit, action| {
            edit.content.perform(action);
        }) {
            return false;
        }
        let text = edit.content.text();
        self.clean = None;
        edit.runs = prev_pdf::rich::retext(&edit.runs, &text);
        true
    }

    pub(super) fn replay(&mut self, edit: &mut TextEdit, redo: bool) {
        let current = self.snapshot(edit);
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(saved) = from.pop() {
            to.push(current);
            self.typing = None;
            self.menu = None;
            self.hover = None;
            edit.content = text_editor::Content::with_text(&saved.text);
            edit.content.move_to(saved.cursor);
            if edit.title != saved.title {
                self.show_title(&saved.title);
                edit.title = saved.title;
            }
            edit.runs = saved.runs;
            edit.annotation = saved.annotation;
            self.tall = saved.tall;
            self.clean = saved.clean.then_some(saved.text);
            self.active_steps = saved.steps;
        }
    }
}

impl PdfViewer {
    pub(super) fn open_new_note(&mut self, page: usize, rect: Rect) {
        let mut annotation = Annotation::new(new_id(), Kind::Note, rect);
        annotation.style.color = Some(self.edit.note_color());
        annotation.subject = Some("Note".into());
        self.open_fresh(page, &annotation);
    }

    /// Opens one that is not in the document yet.
    fn open_fresh(&mut self, page: usize, annotation: &Annotation) {
        self.open_text(page, annotation);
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
            self.open_new_box(page, point, None);
        }
    }

    /// A new text box from `start` to `end`, or as wide as one starts out.
    pub(super) fn open_new_box(&mut self, page: usize, start: Point, end: Option<Point>) {
        let end = end.unwrap_or(Point::new(start.x + prev_pdf::NEW_TEXT_WIDTH, start.y));
        let mut annotation = self.new_text(markup::normalized(start, end));
        annotation.rect = annotation.fitted_text(self.info.page_sizes[page]);
        self.open_fresh(page, &annotation);
    }

    fn new_text(&self, rect: Rect) -> Annotation {
        let mut annotation = Annotation::new(new_id(), Kind::FreeText, rect);
        annotation.style = self.edit.text_style;
        annotation.subject = Some("Text Box".into());
        annotation
    }

    /// Whether an edit must wait, telling the reader so. Marks name their
    /// page by number, and a page change still on its way to the document may
    /// give that number to another page.
    pub(super) fn marks_wait(&mut self) -> bool {
        let wait = self.page_change_pending();
        if wait {
            self.requests.push(Request::Notice(
                "Wait for the page change to finish, then try again.".into(),
            ));
        }
        wait
    }

    /// Marks the selected text for redaction, one mark per line.
    pub fn redact_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection() else {
            return Task::none();
        };
        if self.marks_wait() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for page in selection.pages() {
            let (Some(range), Some(text)) = (self.page_selection(page), self.texts.get(&page))
            else {
                continue;
            };
            for rect in text.highlight(range) {
                tasks.push(self.add(page, redaction(rect, self.edit.tools.redact_fill), None));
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
        if self.marks_wait() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for page in selection.pages() {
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
            tasks.push(self.add(page, annotation, None));
        }
        self.replace_selection(None);
        Task::batch(tasks)
    }

    pub(super) fn press_field(&mut self, page: usize, field: Field) -> Task<PdfMessage> {
        let activate = matches!(field.kind, FieldKind::Checkbox | FieldKind::Radio);
        self.focus_field(page, field);
        if activate {
            self.toggle_field()
        } else {
            Task::none()
        }
    }

    pub(in crate::pdf::viewer) fn set_field(
        &mut self,
        page: usize,
        field: &Field,
        value: String,
    ) -> Task<PdfMessage> {
        if field.read_only || value == field.value {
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
        self.edit.pending_tab = None;
        let Some(edit) = self.edit.field.take() else {
            return Task::none();
        };
        self.edit.last_field = Some((edit.page, edit.field.id));
        self.set_field(edit.page, &edit.field, edit.value)
    }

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

    /// Opens the text of a note or text box for typing. Returns whether
    /// the annotation has text to edit.
    pub(in crate::pdf) fn open_text(&mut self, page: usize, annotation: &Annotation) -> bool {
        if !matches!(annotation.kind, Kind::FreeText | Kind::Note) {
            return false;
        }
        let content = text_editor::Content::with_text(&annotation.contents);
        let title = note_title(annotation).to_owned();
        self.edit.open = OpenText {
            tall: annotation.kind == Kind::FreeText && annotation.has_spare_height(),
            clean: Some(content.text()),
            ..Default::default()
        };
        self.edit.open.show_title(&title);
        self.edit.selected = Some((page, annotation.id.clone()));
        self.edit.text = Some(TextEdit {
            page,
            annotation: annotation.clone(),
            content,
            runs: annotation.runs.clone(),
            fresh: false,
            title,
        });
        true
    }

    /// Opens the text of `annotation` with the caret where a text box was
    /// clicked.
    pub(super) fn open_text_at(
        &mut self,
        page: usize,
        annotation: &Annotation,
        point: Point,
    ) -> bool {
        let opened = self.open_text(page, annotation);
        if let Some(edit) = self.edit.text.as_mut()
            && annotation.kind == Kind::FreeText
        {
            let before = &annotation.contents[..caret_at(annotation, point)];
            let line = before.matches('\n').count();
            let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1);
            let length = edit.content.line(line).map_or(0, |line| line.text.len());
            edit.content.move_to(text_editor::Cursor {
                position: text_editor::Position {
                    line,
                    column: column.min(length),
                },
                selection: None,
            });
        }
        opened
    }

    /// The text box `text` with its side or corner at `x`, `y` moved `by` so
    /// much. While it is typed in its words keep their size, and it is never
    /// shorter than they are. Once it is only chosen, they grow and shrink to
    /// fill it.
    pub(super) fn resized_text(
        &self,
        page: usize,
        text: &Annotation,
        (x, y): (i8, i8),
        by: (f32, f32),
    ) -> Annotation {
        /// The stretch of a drag, in pixels, over which the words of a box
        /// with room to spare come to fill it, rather than jump there.
        const FILL: f32 = 40.;
        let mut after = text.clone();
        if by == (0., 0.) {
            return after;
        }
        let size = self.info.page_sizes[page];
        let typing = self.edit.text.is_some();
        // Until its width is chosen, a box being typed in follows its words.
        let sideways = x != 0 && by.0 != 0.;
        let mut from = if sideways || !typing {
            text.snug_text()
        } else {
            text.rect
        };
        if !typing {
            // Other programs save boxes shorter than Cove needs.
            from.y1 = from.y1.max(from.y0 + text.fitted_text(size).height());
        }
        after.rect = markup::resized(from, x, y, by.0, by.1, self.shift);
        if !typing {
            let per_pixel = self.points_per_pixel();
            let was = text.style.font_size;
            let (above, below) = markup::text_room(text, was, per_pixel);
            // The frame stays where it is put while the words change size.
            let within = |rect: Rect, at: f32| {
                let (over, under) = markup::text_room(text, at, per_pixel);
                Rect::new(
                    rect.x0,
                    (rect.y0 - above + over).max(0.),
                    rect.x1,
                    (rect.y1 + below - under).min(size.height),
                )
            };
            let target = after.rect;
            let full = text.filling_size(|at| within(target, at));
            let filled = (was / text.filling_size(|at| within(from, at))).min(1.);
            let left = 1. - (by.0.hypot(by.1) / (FILL * per_pixel)).min(1.);
            let now = full * (1. + (filled - 1.) * left);
            after.style.font_size = (now * 100.).floor() / 100.;
            after.rect = within(target, after.style.font_size);
        }
        if sideways || !typing {
            after.keep_text_width();
            if let Some(width) = &mut after.style.wrap_width {
                *width = after.rect.width();
            }
        }
        // What it grows for its words, it grows away from the pointer's side.
        let target = after.rect;
        after.rect = after.fitted_text(size);
        if x < 0 {
            let width = after.rect.width();
            after.rect.x0 = (target.x1 - width).max(0.);
            after.rect.x1 = after.rect.x0 + width;
        }
        if y < 0 {
            let height = after.rect.height();
            after.rect.y0 = (target.y1 - height).max(0.);
            after.rect.y1 = after.rect.y0 + height;
        }
        after
    }

    /// The rect of `text` for its words as they are now: as tall as they
    /// are, unless it was made taller.
    pub(super) fn refitted(&self, page: usize, text: &mut Annotation, tall: bool) {
        if !tall {
            text.rect.y1 = text.rect.y0;
        }
        text.rect = text.fitted_text(self.info.page_sizes[page]);
    }

    pub(in crate::pdf) fn typing_box(&self) -> Option<(usize, Annotation)> {
        let edit = self
            .edit
            .text
            .as_ref()
            .filter(|e| e.annotation.kind == Kind::FreeText)?;
        let mut draft = edit.annotation.clone();
        let mut tall = self.edit.open.tall;
        if let Some((_, preview)) = self.preview()
            && preview.id == draft.id
        {
            draft = preview;
            tall = true;
        }
        draft.contents = edit.content.text();
        draft.runs.clone_from(&edit.runs);
        self.refitted(edit.page, &mut draft, tall);
        Some((edit.page, draft))
    }

    /// The box as it is drawn: with the choice under the pointer, if any.
    pub fn shown_box(&self) -> Option<(usize, Annotation)> {
        let (page, draft) = self.typing_box()?;
        Some((page, self.preview_style(page, &draft).unwrap_or(draft)))
    }

    pub(in crate::pdf) fn preview_style(
        &self,
        page: usize,
        draft: &Annotation,
    ) -> Option<Annotation> {
        self.edit.open.menu.as_ref()?;
        let choice = self.edit.open.hover.as_ref()?;
        Some(self.restyled(page, draft, choice))
    }

    /// `draft` with a `BoxStyle`, `TextRun` or `ToggleWrap` made to it.
    pub(super) fn restyled(
        &self,
        page: usize,
        draft: &Annotation,
        choice: &EditMessage,
    ) -> Annotation {
        let mut after = draft.clone();
        let mut tall = self.edit.open.tall;
        match *choice {
            EditMessage::BoxStyle(change) => change.apply(&mut after.style),
            EditMessage::TextRun(change) => {
                let selected = self
                    .edit
                    .text
                    .as_ref()
                    .and_then(|edit| crate::pdf::rich_editor::selection(&edit.content));
                // With nothing selected, a choice is for the whole box.
                let (range, change) = match (selected, change) {
                    (Some(range), change) => (range, change),
                    (None, prev_pdf::rich::RunChange::Color(Some(color))) => {
                        after.style.text_color = color;
                        (
                            0..draft.contents.len(),
                            prev_pdf::rich::RunChange::Color(None),
                        )
                    }
                    (None, change) => (0..draft.contents.len(), change),
                };
                after.runs = styled(prev_pdf::rich::restyle(
                    &draft.runs,
                    &draft.contents,
                    range,
                    change,
                ));
            }
            _ => {
                if let Some(width) = after.style.wrap_width.take() {
                    after.rect.x1 = after.rect.x0 + width;
                } else {
                    after.style.wrap_width = Some(after.rect.width());
                }
                tall = false;
            }
        }
        self.refitted(page, &mut after, tall);
        after
    }

    pub(super) fn change_typing_box(
        &mut self,
        before: Annotation,
        after: Annotation,
    ) -> Task<PdfMessage> {
        let Some(edit) = self.edit.text.as_mut() else {
            return Task::none();
        };
        if before == after {
            return Task::none();
        }
        self.edit.open.record(self.edit.open.snapshot(edit));
        let steps = &mut self.edit.open.steps;
        if steps.is_empty() && !edit.fresh {
            steps.push(edit.annotation.clone());
        }
        if !before.contents.is_empty() && steps.last() != Some(&before) {
            steps.push(before);
        }
        if !after.contents.is_empty() {
            steps.push(after.clone());
        }
        self.edit.open.active_steps = steps.len();
        self.edit.open.tall = after.has_spare_height();
        edit.runs.clone_from(&after.runs);
        edit.annotation = after;
        self.edit.open.clean = None;
        Task::none()
    }

    // Only the editor paints its intermediate states. Sending them to the
    // page mid-gesture would leave old words outside a narrower box.
    fn commit_box(&mut self, edit: TextEdit, open: OpenText, body: String) -> Task<PdfMessage> {
        let mut steps = open.steps;
        steps.truncate(open.active_steps);
        let page = edit.page;
        if !edit.fresh && steps.is_empty() {
            steps.push(edit.annotation.clone());
        }
        if body.trim().is_empty() {
            self.drop_typed_lift(&edit.annotation);
            self.edit.selected = None;
            return if edit.fresh {
                Task::none()
            } else {
                self.remove(page, steps.remove(0))
            };
        }
        let mut last = edit.annotation;
        last.contents = body;
        last.runs = styled(edit.runs);
        self.refitted(page, &mut last, open.tall);
        // Until the page shows it, over the page without what it was.
        let generation = self.generation(page);
        if let Some(lift) = self.edit.lift.as_mut().filter(|lift| lift.id == last.id) {
            lift.generation = generation;
            lift.placed = Some(last.rect);
            lift.reshaped = Some(last.clone());
        }
        if steps.last() != Some(&last) {
            steps.push(last);
        }
        // Only the final box goes to the PDF. Undo still visits each
        // gesture, including any typing between two formatting changes.
        let mut sent = Sent::plain(self);
        if edit.fresh {
            self.edit.selected = None;
            sent.box_entries
                .push(self.edit.history.record(Change::Added {
                    page,
                    annotation: steps[0].clone(),
                    content: None,
                    removed: None,
                }));
        }
        for pair in steps.windows(2) {
            sent.box_entries
                .push(self.edit.history.record(Change::Updated {
                    page,
                    before: Box::new(pair[0].clone()),
                    after: Box::new(pair[1].clone()),
                    content_before: None,
                    content_after: None,
                }));
        }
        sent.entry = sent.box_entries.pop();
        if sent.entry.is_none() {
            // Nothing changed after all, so no new page is on its way.
            self.drop_typed_lift(&steps[0]);
            return Task::none();
        }
        let last = steps.pop().expect("the completed box");
        let write = if edit.fresh {
            Edit::Add(last, None)
        } else {
            Edit::Update(last, None)
        };
        self.send(page, write, sent)
    }

    /// Shows the page itself again where `text` was being typed.
    fn drop_typed_lift(&mut self, text: &Annotation) {
        self.edit
            .lift
            .take_if(|lift| lift.id == text.id && text.kind == Kind::FreeText);
    }

    pub(in crate::pdf) fn missing_symbol(&self) -> bool {
        if let Some(field) = &self.edit.field {
            return prev_pdf::missing_symbol(&field.value);
        }
        self.edit.text.as_ref().is_some_and(|edit| {
            edit.annotation.kind == Kind::FreeText && prev_pdf::missing_symbol(&edit.content.text())
        })
    }

    pub(in crate::pdf) fn typing_snapshot(&self) -> Option<(usize, Edit)> {
        if let Some(field) = &self.edit.field {
            return self.edit.field_changed().then(|| {
                (
                    field.page,
                    Edit::SetField {
                        id: field.field.id,
                        value: field.value.clone(),
                    },
                )
            });
        }
        let edit = self.edit.text.as_ref()?;
        let mut mark = edit.annotation.clone();
        let body = edit.content.text();
        if mark.kind == Kind::FreeText {
            if body.trim().is_empty() {
                return (!edit.fresh).then_some((edit.page, Edit::Remove(mark.id)));
            }
            mark.contents = body;
            mark.runs = styled(edit.runs.clone());
            self.refitted(edit.page, &mut mark, self.edit.open.tall);
        } else {
            let title = edit.title.trim();
            if edit.fresh && body.trim().is_empty() && title.is_empty() {
                return None;
            }
            if self.edit.open.clean.as_deref() != Some(body.as_str()) {
                mark.contents = body.trim_end_matches('\n').to_owned();
                mark.runs = styled(prev_pdf::rich::retext(&edit.runs, &mark.contents));
            }
            if title != note_title(&mark) {
                mark.subject = Some(if title.is_empty() { "Note" } else { title }.to_owned());
            }
        }
        Some((
            edit.page,
            if edit.fresh {
                Edit::Add(mark, None)
            } else {
                Edit::Update(mark, None)
            },
        ))
    }

    pub(super) fn commit_text(&mut self) -> Task<PdfMessage> {
        let open = std::mem::take(&mut self.edit.open);
        let Some(edit) = self.edit.text.take() else {
            return Task::none();
        };
        let chosen_color = edit.annotation.style.color;
        let color_changed = open
            .color_before
            .is_some_and(|before| before != chosen_color);
        let title = edit.title.trim();
        let body = edit.content.text();
        let title_changed =
            edit.annotation.kind == Kind::Note && title != note_title(&edit.annotation);
        let content_changed = open.clean.as_deref() != Some(body.as_str());
        if !edit.fresh
            && !color_changed
            && !title_changed
            && !content_changed
            && edit.runs == edit.annotation.runs
        {
            self.drop_typed_lift(&edit.annotation);
            return Task::none();
        }
        if edit.annotation.kind == Kind::FreeText {
            return self.commit_box(edit, open, body);
        }
        let mut before = edit.annotation;
        let mut after = before.clone();
        if let Some(color) = open.color_before {
            before.style.color = color;
        }
        // A title-only edit must leave legacy PDF contents byte-for-byte as read.
        if content_changed {
            after.contents = body.trim_end_matches('\n').to_owned();
            // The editor kept the runs in step; the trimmed end goes from
            // them as from the text.
            after.runs = styled(prev_pdf::rich::retext(&edit.runs, &after.contents));
        }
        if !edit.fresh && !title_changed && after == before {
            return Task::none();
        }
        if title_changed || content_changed {
            after.subject = Some(if title.is_empty() { "Note" } else { title }.to_owned());
        }
        if edit.fresh {
            // Only a finished note reaches the document and its undo history.
            self.edit.selected = None;
            if after.contents.trim().is_empty() && title.is_empty() {
                return Task::none();
            }
            return self.add(edit.page, after, None);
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
    pub(super) fn placed(
        &self,
        page: usize,
        width: f32,
        height: f32,
        at: Option<(f32, f32)>,
    ) -> Rect {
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
        self.add(page, annotation, Some(content))
    }

    pub(super) fn paste_text(
        &mut self,
        text: String,
        at: Option<(f32, f32)>,
        exact: Option<(usize, Point)>,
    ) -> Task<PdfMessage> {
        let page = exact.map_or_else(|| self.paste_page(at), |(page, _)| page);
        let mut annotation = self.new_text(Rect::default());
        annotation.contents = text.replace("\r\n", "\n").trim_end().to_owned();
        let fitted = annotation.fitted_text(self.info.page_sizes[page]);
        let size = self.info.page_sizes[page];
        let width = fitted.width().min(size.width * 0.9);
        let height = fitted.height().min(size.height * 0.9);
        annotation.rect = exact.map_or_else(
            || self.placed(page, width, height, at),
            |(_, point)| centered(point, width, height),
        );
        annotation.rect = annotation.fitted_text(size);
        self.edit.tool = Tool::Select;
        self.add(page, annotation, None)
    }
}

/// `runs`, or none where the box's own style says it all.
fn styled(runs: Vec<prev_pdf::annotation::TextRun>) -> Vec<prev_pdf::annotation::TextRun> {
    if prev_pdf::rich::is_styled(&runs) {
        runs
    } else {
        Vec::new()
    }
}

/// Where in the words of `text` a click at `point` puts the caret, in bytes.
fn caret_at(text: &Annotation, point: Point) -> usize {
    let letters = text.placed_text();
    let row =
        (point.y - text.rect.y0) / (crate::pdf::live_text::LINE_HEIGHT * text.style.font_size);
    let mut row = letters
        .iter()
        .skip_while(|l| l.row < row.max(0.) as usize)
        .take_while(|l| l.row == row.max(0.) as usize)
        .peekable();
    if row.peek().is_none() {
        return text.contents.len();
    }
    let x = point.x - text.rect.x0;
    let mut end = text.contents.len();
    for letter in row {
        if x < letter.x + letter.width / 2. || matches!(letter.letter, '\n' | '\r') {
            return letter.at;
        }
        end = letter.at + letter.letter.len_utf8();
    }
    end
}
