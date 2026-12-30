use super::*;
use crate::pdf::viewer::{TextSelection, TextUse};

pub(in crate::pdf) const PAGES_CHANGING: &str =
    "Wait for the page change to finish, then try again.";

impl PdfViewer {
    /// Whether an edit must wait, telling the reader so. Marks name their
    /// page by number, and a page change still on its way to the document may
    /// give that number to another page.
    pub(super) fn marks_wait(&mut self) -> bool {
        let wait = self.page_change_pending();
        if wait {
            self.tell_pages_changing();
        }
        wait
    }

    pub(in crate::pdf::viewer) fn tell_pages_changing(&mut self) {
        self.requests.push(Request::Notice(PAGES_CHANGING.into()));
    }

    /// Marks the selected text for redaction, one mark per line.
    pub fn redact_selection(&mut self) -> Task<PdfMessage> {
        match self.selection() {
            Some(selection) if !self.marks_wait() => self.use_text((selection, TextUse::Redact)),
            Some(_) | None => Task::none(),
        }
    }

    pub(in crate::pdf::viewer) fn redact_text(
        &mut self,
        selection: TextSelection,
    ) -> Task<PdfMessage> {
        if self.marks_wait() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        self.edit.history.begin_group();
        for page in selection.pages() {
            let (Some(range), Some(text)) = (
                self.page_selection_in(selection, page),
                self.texts.get(&page),
            ) else {
                continue;
            };
            for rect in text.highlight(range) {
                tasks.push(self.add(page, redaction(rect, self.edit.tools.redact_fill), None));
            }
        }
        self.edit.history.end_group();
        self.drop_selection(selection);
        Task::batch(tasks)
    }

    /// Turns the text selection into highlight, underline or strikethrough
    /// annotations, one per page.
    pub fn highlight_selection(&mut self, style: TextMarkup) -> Task<PdfMessage> {
        match self.selection() {
            Some(selection) if !self.marks_wait() => {
                self.use_text((selection, TextUse::Mark(style)))
            }
            Some(_) | None => Task::none(),
        }
    }

    fn drop_selection(&mut self, marked: TextSelection) {
        if self.selection() == Some(marked) {
            self.replace_selection(None);
        }
    }

    pub(in crate::pdf::viewer) fn highlight_text(
        &mut self,
        selection: TextSelection,
        style: TextMarkup,
    ) -> Task<PdfMessage> {
        if self.marks_wait() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        self.edit.history.begin_group();
        for page in selection.pages() {
            let Some((text, range, quads)) = self.quads_in(selection, page) else {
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
        self.edit.history.end_group();
        self.drop_selection(selection);
        Task::batch(tasks)
    }
}
