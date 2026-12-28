use super::*;

impl PdfWindow {
    /// Whether the keyboard is in a field of the window's own, not the page.
    pub fn typing_in_own_field(&self) -> bool {
        self.search_focused
            || self.page_input.is_some()
            || self.editing_bookmark.is_some()
            || self.editing_note_folder.is_some()
            || self.name_popover.is_some()
    }

    pub fn rename_in_progress(&self) -> bool {
        self.name_popover
            .as_ref()
            .is_some_and(|p| matches!(p.phase, RenamePhase::Renaming { .. }))
    }

    /// Destination path reserved while a rename is in flight on the document
    /// thread; cleared once the rename completes or fails.
    pub fn pending_rename_target(&self) -> Option<&Path> {
        match self.name_popover.as_ref().map(|p| &p.phase) {
            Some(RenamePhase::Renaming { target }) => Some(target.as_path()),
            _ => None,
        }
    }

    pub fn name_popover_open(&self) -> bool {
        self.name_popover.is_some()
    }

    pub fn name_popover_phase(&self) -> Option<&RenamePhase> {
        self.name_popover.as_ref().map(|p| &p.phase)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn name_popover_error(&self) -> Option<&str> {
        self.name_popover.as_ref().and_then(|p| p.error.as_deref())
    }

    pub fn name_popover_text(&self) -> Option<String> {
        self.name_popover.as_ref().map(|p| p.draft().to_owned())
    }

    pub fn validated_rename_target(&self) -> Result<Option<PathBuf>, String> {
        self.name_popover
            .as_ref()
            .map_or(Ok(None), |name| name.target(&self.path))
    }

    pub fn open_name_popover_with_text(&mut self, text: &str) -> Task<Message> {
        self.close_overflow();
        self.close_tool_menu();
        self.name_popover = Some(RenameController::named(text));
        Task::batch([
            self.search_dropdown(false),
            crate::ui::reading::document::focus_name_stem(self.name_popover_id.clone(), text),
        ])
    }

    /// Whether the window is settled for a rename: no live typing, no edits in
    /// flight, no unsaved edits, no writes or exports running, and no earlier
    /// save failure.
    pub fn is_settled(&self) -> bool {
        let Some(viewer) = self.viewer() else {
            return false;
        };
        !self.image_mode
            && !self.save_failed
            && !self.is_typing()
            && !viewer.has_edits_in_flight()
            && !viewer.circle_edit_owed()
            && !self.edits_arriving()
            && !viewer.figures_dirty()
            && self.save_generation == self.saved_generation
            && self.saves_running == 0
            && !self.has_exports_running()
    }

    pub fn needs_write_to_settle(&self) -> bool {
        let Some(viewer) = self.viewer() else {
            return false;
        };
        !self.image_mode
            && !self.save_failed
            && !self.rename_in_progress()
            && self.saves_running == 0
            && !viewer.has_edits_in_flight()
            && (self.save_generation > self.saved_generation || viewer.figures_dirty())
    }

    pub fn write_owed_for_rename(&mut self) -> Task<Message> {
        if !self.needs_write_to_settle() {
            return Task::none();
        }
        // An ordinary save leaves sharpened pictures out.
        let pictures = self.viewer().is_some_and(PdfViewer::figures_dirty);
        self.write(self.save_generation, pictures)
    }

    pub fn set_name_popover_error(&mut self, error: String) {
        if let Some(popover) = self.name_popover.as_mut() {
            popover.refuse(error);
        }
    }

    pub fn close_name_popover(&mut self) -> Task<Message> {
        self.name_popover = None;
        unfocus_widget(self.name_popover_id.clone())
    }

    pub fn cancel_name_popover_if_not_renaming(&mut self) {
        if !self.rename_in_progress() {
            self.name_popover = None;
        }
    }

    pub fn wait_for_rename_settle(&mut self, target: PathBuf) -> Task<Message> {
        let Some(popover) = self.name_popover.as_mut() else {
            return Task::none();
        };
        self.rename_waits += 1;
        let wait_id = self.rename_waits;
        popover.transition(RenamePhase::WaitingToSettle { target, wait_id });
        Task::perform(crate::bg::delay(RENAME_SETTLE_TIMEOUT), move |()| {
            Message::RenameWaitOver(wait_id)
        })
    }

    pub fn waiting_rename_target(&self) -> Option<PathBuf> {
        match self.name_popover.as_ref().map(|p| &p.phase) {
            Some(RenamePhase::WaitingToSettle { target, .. }) => Some(target.clone()),
            _ => None,
        }
    }

    pub fn begin_rename(&mut self, new_path: PathBuf) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        if let Some(popover) = self.name_popover.as_mut() {
            popover.transition(RenamePhase::Renaming {
                target: new_path.clone(),
            });
        }
        let receiver = viewer.handle.rename(Box::new(move |old_path, expected| {
            crate::rename_macos::rename_file(old_path, &new_path, expected)
        }));
        Task::perform(receiver, |result| Message::Renamed(flatten(result)))
    }

    pub fn has_saves_running(&self) -> bool {
        self.saves_running > 0
    }

    /// Checks whether the file on disk at `self.path` still exists, is not a
    /// symbolic link, and matches the identity last recorded by the document
    /// thread on open, save, or rename.
    pub fn disk_identity_matches(&self) -> bool {
        let Some(expected) = self.last_known_stamp else {
            return false;
        };
        let Ok(meta) = std::fs::symlink_metadata(&self.path) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        prev_pdf::worker::FileStamp::from_metadata(&meta) == expected
    }

    pub fn apply_renamed_path(
        &mut self,
        new_path: PathBuf,
        identity: Option<prev_pdf::worker::FileStamp>,
    ) -> Task<Message> {
        self.path = new_path;
        self.last_known_stamp = identity;
        self.close_name_popover()
    }

    pub fn mark_rename_stopped(&mut self, message: String) {
        if let State::Ready(viewer) = &self.state {
            viewer.handle.stop_writes();
        }
        self.save_failed = true;
        self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
        self.set_name_popover_error(message);
    }

    pub fn mark_save_failed_for_rename(&mut self) {
        if self.half_redacted() {
            self.show_half_redacted();
        } else {
            self.save_failed = true;
            self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
        }
        self.set_name_popover_error(crate::fl!("rename-save-failed"));
    }
}
