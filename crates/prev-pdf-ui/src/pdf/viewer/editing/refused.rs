//! Words the document refused, such as a letter no PDF can hold, go back into
//! the box they were typed in, as nothing else has them.
use super::*;

pub(super) enum Typed {
    Field(FieldEdit),
    Text(Box<TextEdit>, Option<Option<Rgb>>),
}

impl Editing {
    fn words(&self) -> Option<(String, String)> {
        let field = self.field.as_ref().filter(|_| self.typing_field());
        let field = field.map(|edit| (edit.value.clone(), String::new()));
        let text = self.text.as_ref();
        field.or_else(|| text.map(|edit| (edit.content.text(), edit.title.clone())))
    }

    /// Whether the open box holds the very words that were refused.
    pub(in crate::pdf) fn words_refused(&self) -> bool {
        self.refused.is_some() && self.refused == self.words()
    }
}

impl PdfViewer {
    pub(super) fn commit_text(&mut self) -> Task<PdfMessage> {
        let color = self.edit.open.color_before;
        let typed = self.edit.text.clone();
        let typed = typed.map(|edit| Typed::Text(Box::new(edit), color));
        self.remembering(typed, Self::finish_text)
    }

    pub(super) fn commit_field(&mut self) -> Task<PdfMessage> {
        let typed = self.edit.field.clone();
        let typed = typed.filter(|_| self.edit.typing_field()).map(Typed::Field);
        self.remembering(typed, Self::finish_field)
    }

    /// Keeps `typed` until the document has answered what `finish` sends.
    fn remembering(
        &mut self,
        typed: Option<Typed>,
        finish: impl FnOnce(&mut Self) -> Task<PdfMessage>,
    ) -> Task<PdfMessage> {
        let before = self.edits_sent;
        let task = finish(self);
        if let Some(typed) = typed
            && self.edits_sent != before
        {
            self.edit.typed.insert(self.edits_sent, typed);
        }
        task
    }

    /// Opens the box again, unless another is open by now or the pages are no
    /// longer those it was on.
    pub(super) fn give_back(&mut self, typed: Typed, epoch: u64) {
        let busy = self.edit.text.is_some() || self.edit.field.is_some();
        if busy || epoch != self.epoch || self.page_change_pending() {
            return;
        }
        match typed {
            Typed::Field(FieldEdit { page, field, value }) => {
                let size = field.text_size(&value);
                self.focus_field(page, field);
                self.edit.field_size = size;
                self.edit.choice_open = false;
                self.edit.field_content = text_editor::Content::with_text(&value);
                if let Some(edit) = &mut self.edit.field {
                    edit.value = value;
                }
            }
            Typed::Text(edit, color) => {
                self.open_text(edit.page, &edit.annotation);
                self.edit.open.show_title(&edit.title);
                self.edit.open.color_before = color;
                self.edit.open.clean = None;
                self.edit.text = Some(*edit);
            }
        }
        self.edit.refused = self.edit.words();
    }
}
