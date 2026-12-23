use super::*;

pub(super) fn file_identity(stamp: &FileStamp) -> FileIdentity {
    FileIdentity {
        len: stamp.len,
        dev: stamp.dev,
        ino: stamp.ino,
        mtime_sec: stamp.mtime_sec,
        mtime_nsec: stamp.mtime_nsec,
    }
}

fn write_document(
    path: &Path,
    bytes: &[u8],
    keep_original: bool,
    expected: Option<&FileStamp>,
) -> Result<FileStamp, String> {
    let expected = expected.map(file_identity);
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
    Ok(FileStamp {
        len: saved.len,
        dev: saved.dev,
        ino: saved.ino,
        mtime_sec: saved.mtime_sec,
        mtime_nsec: saved.mtime_nsec,
    })
}

/// The banner when saving `path` failed with `error`. A failure
/// inside the PDF library (MuPDF's own words, such as "An FFI function
/// call returned a null ptr") is told in plain words, its own words going
/// to the terminal Cove was started from, if any. A write refused because
/// the file is marked read-only says so, without asking to change that:
/// after a failed save the window writes nothing more to the file, so it
/// would not save, and the way to keep the changes is a copy. Any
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
        prev_pdf::engine::Error::Write(detail) if crate::saving::marked_read_only(path) => {
            eprintln!("Cove could not save {}: {detail}", path.display());
            crate::fl!("pdf-save-failed-locked")
        }
        other => crate::fl!("pdf-save-failed", error = other.describe()),
    }
}

/// Edits waiting for another program to let the file go.
pub(super) struct Held {
    /// The reader, or closing, asked for a save, which writes more than the
    /// window's own do (pictures sharpened on trial).
    explicit: bool,
    /// The next try is on its way.
    waiting: bool,
}

/// How long until the next try to write a file another program holds.
const HELD_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

fn save_held_later() -> Task<Message> {
    Task::perform(crate::bg::delay(HELD_RETRY), |_| Message::SaveHeldAgain)
}

/// `bytes` in a new file only the user can read, deleted when the path
/// is dropped.
fn private_copy(bytes: &[u8]) -> Result<tempfile::TempPath, String> {
    use std::io::Write;
    let mut file = tempfile::Builder::new()
        .prefix("prev-print-")
        .suffix(".pdf")
        .tempfile()
        .map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.flush().map_err(|error| error.to_string())?;
    Ok(file.into_temp_path())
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
        if self.rename_in_progress() {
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
        if self.pending_note_colors > 0 {
            self.pending_save_after_note_colors = true;
            return commit;
        }
        let generation = self.save_generation;
        Task::batch([commit, self.write(generation, true)])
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

    /// Commits any live typing/form entry and snapshots the open document's
    /// full in-memory PDF bytes (including all unsaved grades and edits) for
    /// `File → Combine Files…`.
    pub fn snapshot_for_combine(&mut self) -> Option<(Task<Message>, CombineSnapshot)> {
        if self.image_mode {
            return None;
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        if viewer.page_count() == 0 {
            return None;
        }
        let receiver = viewer.handle.print_copy();
        let fut =
            Box::pin(async move { flatten(receiver.await).map_err(|error| error.describe()) });
        Some((commit, fut))
    }

    /// How far the file is from holding every edit the window shows.
    pub fn save_state(&self) -> crate::saving::SaveState {
        use crate::saving::SaveState;
        if self.has_exports_running() {
            return SaveState::Saving;
        }
        let State::Ready(viewer) = &self.state else {
            return SaveState::Saved;
        };
        if self.image_mode || self.discarded {
            return SaveState::Saved;
        }
        if self.rename_in_progress()
            || self.saves_running > 0
            || (self.has_sibling_tabs() && (self.peer_saving || viewer.has_edits_in_flight()))
            || self.pending_note_colors > 0
            || !self.pending_inserts.is_empty()
            || self.active_insert.is_some()
        {
            return SaveState::Saving;
        }
        // Edits owed are asked of the document thread first, which knows
        // of those the window has not heard back about.
        if self.save_failed || self.insert_failed {
            return SaveState::Failed;
        }
        let typing =
            viewer.edit.text.is_some() || viewer.edit.field_changed() || viewer.circle_edit_owed();
        if self.save_generation > self.saved_generation
            || viewer.figures_dirty()
            || typing
            || self.has_unsaved_in_flight_edits()
        {
            // Nothing is lost while another program holds the file, but
            // closing must ask rather than wait for it.
            return match self.held {
                Some(_) => SaveState::Failed,
                None => SaveState::Owed,
            };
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
        let commit = self.commit_typing();
        if self.pending_note_colors > 0 {
            self.pending_print_after_note_colors = true;
            return commit;
        }
        let State::Ready(viewer) = &self.state else {
            return commit;
        };
        if viewer.page_count() == 0 {
            return commit;
        }
        let receiver = viewer.handle.print_copy();
        let copy = Task::perform(
            async move {
                let bytes = flatten(receiver.await)
                    .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
                spawn(move || {
                    private_copy(&bytes)
                        .map(Arc::new)
                        .map_err(|error| crate::fl!("print-failed", error = error))
                })
                .await
                .unwrap_or_else(|_| Err(crate::fl!("print-stopped")))
            },
            Message::PrintReady,
        );
        Task::batch([commit, copy])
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
        component::unsaved_dialog(
            base,
            crate::fl!("pdf-unsaved-failed"),
            Message::Unsaved(UnsavedChoice::Cancel),
            Message::Unsaved(UnsavedChoice::Discard),
            Message::Unsaved(UnsavedChoice::Export),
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
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        // After a failed write the document thread writes the file no
        // more.
        if self.save_failed {
            return Task::none();
        }
        let path = self.path.clone();
        let named = self.path.clone();
        let keep_original = !self.original_kept;
        let covered = viewer.edits_sent();
        self.remember_bookmark_order();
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
                    Ok(Err(prev_pdf::engine::Error::Held)) => None,
                    Ok(result) => Some(result.map_err(|error| save_failed_notice(&named, &error))),
                    Err(_) => Some(Err(crate::fl!(
                        "pdf-save-failed",
                        error = crate::fl!("pdf-document-closed")
                    ))),
                }
            },
            move |result| match result {
                None => Message::SaveHeld(explicit),
                Some(Ok(())) if !wrote.load(std::sync::atomic::Ordering::SeqCst) => {
                    Message::SavedNothing(generation, covered)
                }
                Some(result) => Message::Saved(generation, covered, result),
            },
        )
    }

    /// Another program has the file open. The document thread found so
    /// before it made anything, so the save is simply tried again, until it
    /// goes in or the reader closes without it.
    pub(super) fn save_held(&mut self, explicit: bool) -> Task<Message> {
        self.saves_running = self.saves_running.saturating_sub(1);
        if self.save_failed || self.discarded {
            return Task::none();
        }
        let first = self.held.is_none();
        let held = self.held.get_or_insert(Held {
            explicit,
            waiting: false,
        });
        held.explicit |= explicit;
        let waiting = std::mem::replace(&mut held.waiting, true);
        if first {
            self.lasting_notice = Some(crate::fl!("pdf-save-held"));
        }
        if waiting {
            return Task::none();
        }
        save_held_later()
    }

    pub(super) fn save_held_again(&mut self) -> Task<Message> {
        let Some(held) = &mut self.held else {
            return Task::none();
        };
        held.waiting = false;
        let explicit = held.explicit;
        // A save under way answers for this one too.
        if self.save_failed || self.discarded || self.saves_running > 0 {
            return Task::none();
        }
        let write = self.write(self.save_generation, explicit);
        if self.saves_running == 0
            && let Some(held) = &mut self.held
        {
            // Being renamed or read again: no time to write.
            held.waiting = true;
            return save_held_later();
        }
        write
    }

    /// A save got past the program that held the file.
    pub(super) fn let_go(&mut self) {
        if self.held.take().is_some() {
            self.lasting_notice = None;
            self.unsaved_prompt = false;
        }
    }
}
