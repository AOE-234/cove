use super::*;

/// What selected text is wanted for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum TextUse {
    Copy,
    Mark(prev_pdf::annotation::TextMarkup),
    Redact,
}

impl PdfViewer {
    /// Whether words chosen for a mark still wait for their pages to be read.
    pub(in crate::pdf) fn mark_waits(&self) -> bool {
        (self.pending_uses.iter()).any(|(_, using)| *using != TextUse::Copy)
    }

    /// Whether something begun here, such as a paste, is not an edit yet.
    pub(in crate::pdf) fn arriving(&self) -> bool {
        self.edit.history.arriving() || self.mark_waits()
    }

    /// Tries what waits for text again, in the order it was asked for.
    pub(in crate::pdf::viewer) fn use_waiting_text(&mut self) -> Task<PdfMessage> {
        let waiting = self.pending_uses.clone();
        Task::batch(waiting.into_iter().map(|wanted| self.use_text(wanted)))
    }

    /// Copies the selection, loading text for pages not yet seen.
    pub fn copy_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection() else {
            return Task::none();
        };
        self.use_text((selection, TextUse::Copy))
    }

    /// Copies or marks the text of the selection, as selected when that was
    /// asked for, once every page of it has its text, asking again for any
    /// read no longer on its way.
    pub(in crate::pdf::viewer) fn use_text(
        &mut self,
        wanted: (TextSelection, TextUse),
    ) -> Task<PdfMessage> {
        let (selection, using) = wanted;
        let missing: Vec<usize> = selection
            .pages()
            .filter(|page| !self.texts.contains_key(page))
            .collect();
        if !missing.is_empty() {
            if !self.pending_uses.contains(&wanted) {
                self.stop_waiting(wanted);
                self.pending_uses.push(wanted);
            }
            let mut tasks = Vec::new();
            for page in missing {
                // Its words are on their way, whether or not it is still held.
                if self.texts_requested.contains_key(&page) {
                    continue;
                }
                match self.displays.get(&page).cloned() {
                    Some(display) => tasks.push(self.request_text(page, &display)),
                    None => tasks.push(self.ensure_display(page)),
                }
            }
            return Task::batch(tasks);
        }
        let task = match using {
            TextUse::Copy => self
                .selected_text_in(selection)
                .map_or_else(Task::none, iced::clipboard::write),
            TextUse::Mark(style) => self.highlight_text(selection, style),
            TextUse::Redact => self.redact_text(selection),
        };
        self.stop_waiting(wanted);
        task
    }

    /// Only the latest Copy counts. Every mark does.
    fn stop_waiting(&mut self, wanted: (TextSelection, TextUse)) {
        self.pending_uses.retain(|waiting| {
            *waiting != wanted && (waiting.1, wanted.1) != (TextUse::Copy, TextUse::Copy)
        });
    }

    /// Gives up what was waiting for the text of `page`, which could not be
    /// read, and says so: nothing is copied or marked rather than the
    /// selection without that page.
    pub(in crate::pdf::viewer) fn copy_failed(&mut self, page: usize) {
        let (missed, waiting) = std::mem::take(&mut self.pending_uses)
            .into_iter()
            .partition::<Vec<_>, _>(|(selection, _)| selection.pages().contains(&page));
        self.pending_uses = waiting;
        if missed.is_empty() {
            return;
        }
        let page = self.page_label(page);
        let marks = missed.iter().any(|(_, using)| *using != TextUse::Copy);
        self.requests.push(Request::Notice(if marks {
            format!("Could not read the text of page {page}, so nothing was marked")
        } else {
            crate::fl!("pdf-copy-text-failed", page = page)
        }));
    }

    /// The selected text, from the pages whose text is loaded.
    pub fn selected_text(&self) -> Option<String> {
        self.selected_text_in(self.selection()?)
    }

    fn selected_text_in(&self, selection: TextSelection) -> Option<String> {
        let text: Vec<String> = selection
            .pages()
            .filter_map(|page| {
                Some(
                    self.texts
                        .get(&page)?
                        .text(self.page_selection_in(selection, page)?),
                )
            })
            .collect();
        (!text.is_empty()).then(|| text.join("\n"))
    }
}
