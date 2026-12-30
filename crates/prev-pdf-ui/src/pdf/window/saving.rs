use super::*;
use crate::pdf::viewer::Redaction;
use ui::reading::versions::Sheet;

fn write_document(
    path: &Path,
    bytes: &[u8],
    keep_original: bool,
    expected: Option<&FileStamp>,
) -> Result<FileStamp, String> {
    let expected = expected.copied().map(crate::saving::pdf_file_identity);
    if let Some(expected) = &expected {
        expected
            .require_at(path)
            .map_err(|error| crate::saving::save_error(path, error))?;
    }
    if keep_original && let Some(store) = prev_store::versions::VersionStore::default_location() {
        store
            .keep(path)
            .map_err(|error| crate::fl!("pdf-keep-original-failed", error = error.to_string()))?;
    }
    let saved = atomic::write_if_unchanged(path, bytes, expected.as_ref())
        .map_err(|error| crate::saving::save_error(path, error))?;
    if let Some(expected) = &expected {
        crate::saving::follow_versions(path, expected, &saved);
    }
    Ok(crate::saving::pdf_file_stamp(saved))
}

/// The banner when saving `path` failed with `error`. A failure
/// inside the PDF library (MuPDF's own words, such as "An FFI function
/// call returned a null ptr") is told in plain words, its own words going
/// to the log for whoever looks into it. A write refused because the file
/// is locked in Finder says so, without asking to unlock it: after a
/// failed save the window writes nothing more to the file, so unlocking
/// would not let it save, and the way to keep the changes is a copy. Any
/// other reason (the file changed by another app, the disk full) is named
/// as before.
pub(super) fn save_failed_notice(path: &Path, error: &prev_pdf::engine::Error) -> String {
    match error {
        prev_pdf::engine::Error::Engine(detail) => {
            eprintln!(
                "Cove could not save {}: the PDF library said: {detail}",
                path.display()
            );
            crate::fl!("pdf-save-failed-internal")
        }
        prev_pdf::engine::Error::Write(detail) if crate::saving::locked_in_finder(path) => {
            eprintln!("Cove could not save {}: {detail}", path.display());
            crate::fl!("pdf-save-failed-locked")
        }
        other => crate::fl!("pdf-save-failed", error = other.describe()),
    }
}

impl PdfWindow {
    /// Saves edits the autosave has not written yet, for a closing window,
    /// unless the reader chose to close without them.
    pub fn flush(&mut self) -> Option<Task<Message>> {
        if self.rename_in_progress() {
            return None;
        }
        let owed = self.save_generation > self.saved_generation
            || self.has_unsaved_in_flight_edits()
            || self.viewer().is_some_and(PdfViewer::figures_dirty);
        (!self.image_mode && !self.discarded && owed).then(|| {
            let generation = self.save_generation;
            self.write(generation, true)
        })
    }

    /// For a window about to close, or prev about to quit: text being
    /// typed in a note or field goes in as an edit, then the document
    /// thread writes all it holds, edits the window has not heard back
    /// about yet included, as it takes requests in order. With nothing
    /// to write it writes nothing.
    pub fn save_everything(&mut self) -> Task<Message> {
        if self.rename_in_progress() || self.half_redacted() {
            return Task::none();
        }
        let commit = self.commit_typing();
        // After a failed write the document thread writes the original no
        // more (a retry could leave it unreadable), so closing asks
        // instead; the text typed is in the document all the same, for
        // Export a Copy.
        if self.image_mode || self.discarded || self.save_failed {
            return commit;
        }
        if self.pending_note_colors > 0 && !self.closes_without {
            self.pending_save_after_note_colors = true;
            return commit;
        }
        let generation = self.save_generation;
        Task::batch([commit, self.write(generation, true)])
    }

    /// Save, as asked for: once the file could not be written it is written no
    /// more, so this offers the copy that keeps every edit instead of nothing.
    pub(super) fn save_or_export(&mut self) -> Task<Message> {
        if self.half_redacted() {
            self.show_half_redacted();
            return Task::none();
        }
        if self.save_failed && !self.image_mode && self.export_dialog.is_none() {
            let commit = self.commit_typing();
            return Task::batch([commit, self.unsaved_choice(UnsavedChoice::Export)]);
        }
        self.save_everything()
    }

    /// Queue live photo markup before rendering. Count all outstanding edits,
    /// including any already queued by closing the markup bar.
    pub fn commit_markup_typing(&mut self) -> (Task<Message>, u64) {
        if !matches!(self.state, State::Ready(_)) {
            return (Task::none(), 0);
        }
        let text = self.viewer_update(PdfMessage::Editing(EditMessage::CommitText));
        let field = self.viewer_update(PdfMessage::Editing(EditMessage::CommitField));
        let pending = self.viewer().map_or(0, PdfViewer::pending_edit_count);
        (Task::batch([text, field]), pending)
    }

    pub fn commit_typing(&mut self) -> Task<Message> {
        if self.image_mode || !matches!(self.state, State::Ready(_)) {
            return Task::none();
        }
        Task::batch([
            self.viewer_update(PdfMessage::Editing(EditMessage::FinishCircleErase)),
            self.viewer_update(PdfMessage::Editing(EditMessage::CommitText)),
            self.viewer_update(PdfMessage::Editing(EditMessage::CommitField)),
        ])
    }

    /// Applies the redactions once the file holds every edit made before
    /// them. If they stop partway nothing more is written, and with a save
    /// that failed the edits and the versions kept are all the reader has.
    pub(super) fn save_and_redact(&mut self) -> Task<Message> {
        if self.redacting_refused() {
            return Task::none();
        }
        let commit = self.commit_typing();
        if let Some(viewer) = self.viewer_mut() {
            viewer.redaction = Redaction::AfterSave(viewer.edits_sent());
        }
        Task::batch([commit, self.redact_once_saved()])
    }

    /// Runs what waits for the file to hold every edit, after each message.
    pub(super) fn once_saved(&mut self, task: Task<Message>) -> Task<Message> {
        if self.revert.is_none() && !matches!(self.redaction(), Redaction::AfterSave(_)) {
            return task;
        }
        Task::batch([task, self.revert_once_saved(), self.redact_once_saved()])
    }

    pub(super) fn redact_once_saved(&mut self) -> Task<Message> {
        use crate::saving::SaveState;
        let Redaction::AfterSave(edits) = self.redaction() else {
            return Task::none();
        };
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        let changed = viewer.edits_sent() != edits || viewer.circle_edit_owed();
        if changed && viewer.has_edits_in_flight() {
            return Task::none();
        }
        viewer.redaction = Redaction::Idle;
        let refuses =
            viewer.figures_dirty() || viewer.edit.text.is_some() || viewer.edit.field.is_some();
        if self.redacting_refused() {
            return Task::none();
        }
        if changed {
            return self.request_redact_confirm();
        }
        let state = self.write_state(self.save_failed);
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        if !refuses && state != SaveState::Saved {
            if state == SaveState::Failed {
                return Task::none();
            }
            viewer.redaction = Redaction::AfterSave(edits);
            if state == SaveState::Owed {
                return self.write(self.save_generation, false);
            }
            return Task::none();
        }
        let task = viewer.apply_redactions();
        self.viewer_task(task)
    }

    /// Marks still on their way would be left out of the question and the
    /// file, and dropped once the others are applied.
    pub(super) fn redact_question_refused(&mut self) -> bool {
        let waits = self.arriving() || self.page_commands_wait() || self.rename_in_progress();
        if waits {
            self.notice = Some(crate::fl!("pages-redact-wait"));
        }
        waits
    }

    fn redacting_refused(&mut self) -> bool {
        if self.half_redacted() {
            self.show_half_redacted();
        } else if self.save_failed {
            self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
        } else if self.discarded
            || self.rename_in_progress()
            || self.live_reload_pending.is_some()
            || self.arriving()
        {
            self.notice = Some(crate::fl!("pages-redact-wait"));
        } else {
            return false;
        }
        true
    }

    fn redaction(&self) -> Redaction {
        self.viewer()
            .map_or(Redaction::Idle, |viewer| viewer.redaction)
    }

    /// Whether the window holds a PDF with only some redactions made. The file
    /// has every edit from before them, so closing loses nothing.
    pub fn half_redacted(&self) -> bool {
        self.redaction() == Redaction::Half
    }

    pub(super) fn show_half_redacted(&mut self) {
        self.save_failed = false;
        self.unsaved_prompt = false;
        self.notice = None;
        self.lasting_notice = Some(crate::fl!("pdf-half-redacted"));
    }

    /// Commits any live typing/form entry and snapshots the open document's
    /// full in-memory PDF bytes (including all unsaved grades and edits) for
    /// `File → Combine Files…`, once nothing is on its way into it.
    pub fn snapshot_for_combine(&mut self) -> Option<(Task<Message>, DocumentCopy)> {
        if self.image_mode || self.viewer().is_none_or(|v| v.page_count() == 0) {
            return None;
        }
        Some(self.leaving_copy(|handle| {
            let copy = handle.print_copy();
            Box::pin(async move { flatten(copy.await).map_err(|error| error.describe()) })
        }))
    }

    /// How far the file is from holding every edit the window shows.
    pub fn save_state(&self) -> crate::saving::SaveState {
        if self.has_exports_running() {
            return crate::saving::SaveState::Saving;
        }
        self.write_state(self.save_failed || self.insert_failed)
    }

    /// Why the file is not all this window shows, and what to do about it.
    /// `None` when dragging the file takes everything along.
    pub fn file_gap(&self) -> Option<String> {
        use crate::saving::SaveState;
        if self.half_redacted() {
            return Some(crate::fl!("pdf-half-redacted"));
        }
        match self.write_state(self.save_failed) {
            SaveState::Failed => Some(crate::fl!(
                "drag-pdf-save-failed",
                save = crate::drag::how_to_save()
            )),
            // A save from here leaves out words being typed in another tab.
            _ if self.has_sibling_draft() => Some(crate::fl!("drag-editing-elsewhere")),
            SaveState::Saving | SaveState::Owed => Some(crate::fl!("drag-saving")),
            SaveState::Saved => (matches!(self.state, State::Ready(_))
                && !self.disk_identity_matches())
            .then(|| crate::fl!("drag-changed-outside")),
        }
    }

    /// Writes what the file still lacks at once, text being typed included,
    /// so that waiting for it is never waiting for nothing.
    pub(super) fn save_owed(&mut self) -> Task<Message> {
        if self.write_state(self.save_failed) != crate::saving::SaveState::Owed {
            return Task::none();
        }
        self.save_everything()
    }

    fn write_state(&self, failed: bool) -> crate::saving::SaveState {
        use crate::saving::SaveState;
        let State::Ready(viewer) = &self.state else {
            return SaveState::Saved;
        };
        if self.image_mode || self.discarded || viewer.redaction == Redaction::Half {
            return SaveState::Saved;
        }
        if self.rename_in_progress()
            || self.saves_running > 0
            || viewer.page_change_pending()
            || (self.has_sibling_tabs() && (self.peer_saving || viewer.has_edits_in_flight()))
            || (self.arriving() && !self.closes_without)
        {
            return SaveState::Saving;
        }
        // Edits owed are asked of the document thread first, which knows
        // of those the window has not heard back about.
        if failed {
            return SaveState::Failed;
        }
        if self.save_generation > self.saved_generation
            || viewer.figures_dirty()
            || viewer.circle_edit_owed()
            || self.has_unsaved_in_flight_edits()
        {
            return SaveState::Owed;
        }
        // All else is in the file, and trying these again changes nothing.
        if viewer.edit.words_refused() {
            return SaveState::Failed;
        }
        if viewer.edit.text.is_some() || viewer.edit.field_changed() {
            return SaveState::Owed;
        }
        SaveState::Saved
    }

    /// Prints a copy of the whole document as the window shows it, made
    /// by the document thread once every edit asked of it is in, text
    /// being typed included, with its layers shown and hidden as on
    /// screen. Never the file itself: it may lack edits not yet written.
    /// Printing writes nothing to the file.
    pub(super) fn print(&mut self) -> Task<Message> {
        self.close_overflow();
        // Pressed again before the panel is up: one press, one panel.
        let waits = |way: &leaving::Leaving| matches!(way, leaving::Leaving::Print);
        if self.printing.any() || self.leaving.iter().any(waits) {
            return Task::none();
        }
        self.leave(leaving::Leaving::Print)
    }

    pub(super) fn print_copy(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if viewer.page_count() == 0 {
            return Task::none();
        }
        let receiver = viewer.handle.print_copy();
        let printing = self.printing.begin();
        Task::perform(
            async move {
                let bytes = flatten(receiver.await)
                    .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
                spawn(move || {
                    crate::print::private_copy(&bytes)
                        .map(Arc::new)
                        .map_err(|error| crate::fl!("print-failed", error = error.to_string()))
                })
                .await
                .unwrap_or_else(|_| Err(crate::fl!("print-stopped")))
            },
            move |copy| Message::PrintReady(copy, printing),
        )
    }

    /// Asks whether to close without the edits prev could not write,
    /// offering to export a copy that holds them.
    pub fn ask_unsaved(&mut self) {
        self.unsaved_prompt = true;
    }

    pub(super) fn unsaved_choice(&mut self, choice: UnsavedChoice) -> Task<Message> {
        self.unsaved_prompt = false;
        match choice {
            UnsavedChoice::Cancel if self.insert_failed && !self.save_failed => {
                self.handle(Message::DismissNotice)
            }
            UnsavedChoice::Cancel => Task::none(),
            UnsavedChoice::Discard => {
                self.discarded = true;
                Task::done(Message::CloseWindow)
            }
            UnsavedChoice::Export => {
                let task = self.page_action(PageAction::Export);
                // Everything the window holds, whatever pages are selected.
                if let Some(export) = self.export_dialog.as_mut() {
                    export.selected_only = false;
                }
                task
            }
        }
    }

    pub(super) fn unsaved_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        if self.insert_failed && !self.save_failed {
            return component::dialog(
                base,
                None,
                "Pages couldn’t be inserted",
                "Cove couldn’t read the file you chose. Check the file and try again.",
                vec![
                    ui::button(Kind::Filled, "OK")
                        .on_press(Message::Unsaved(UnsavedChoice::Cancel))
                        .into(),
                ],
            );
        }
        // A copy would lack words the document refused, too.
        let only_words =
            !self.save_failed && (self.viewer()).is_some_and(|viewer| viewer.edit.words_refused());
        component::unsaved_dialog(
            base,
            if only_words {
                crate::fl!("pdf-unsaved-words")
            } else {
                crate::fl!("pdf-unsaved-failed")
            },
            Message::Unsaved(UnsavedChoice::Cancel),
            Message::Unsaved(UnsavedChoice::Discard),
            (!only_words).then_some(Message::Unsaved(UnsavedChoice::Export)),
        )
    }

    /// Writes the document with its edits in place, keeping the original
    /// as a version the first time.
    pub(super) fn autosave(&mut self, generation: u64) -> Task<Message> {
        if self.rename_in_progress() || generation != self.save_generation {
            return Task::none();
        }
        self.write(generation, false)
    }

    /// Asks the document thread to write the document if it has changes,
    /// answering whether it wrote.
    pub(super) fn write(&mut self, generation: u64, explicit: bool) -> Task<Message> {
        if self.rename_in_progress() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        // The file holds every edit before an older version is put back.
        if self.live_reload_pending.is_some() || self.revert == Some(Sheet::Reverting) {
            return Task::none();
        }
        // After a failed write the document thread writes the file no
        // more.
        if self.save_failed || self.half_redacted() {
            return Task::none();
        }
        let path = self.path.clone();
        let named = self.path.clone();
        let keep_original = !self.original_kept;
        let covered = viewer.edits_sent();
        let wrote = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let written = Arc::clone(&wrote);
        let writer: prev_pdf::worker::GuardedWriter = Box::new(move |bytes, expected| {
            let saved = write_document(&path, bytes, keep_original, expected)?;
            written.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(Some(saved))
        });
        let receiver = if explicit {
            viewer.handle.save_guarded(writer)
        } else {
            viewer.handle.save_markup(writer, viewer.typing_snapshot())
        };
        self.saves_running += 1;
        Task::perform(
            async move {
                match receiver.await {
                    Ok(result) => result.map_err(|error| save_failed_notice(&named, &error)),
                    Err(_) => Err(crate::fl!(
                        "pdf-save-failed",
                        error = crate::fl!("pdf-document-closed")
                    )),
                }
            },
            move |result| match result {
                Ok(()) if !wrote.load(std::sync::atomic::Ordering::SeqCst) => {
                    Message::SavedNothing(generation, covered)
                }
                result => Message::Saved(generation, covered, result),
            },
        )
    }
}
