//! File ▸ Revert To: puts a version Cove kept back in the PDF's file.
use super::*;
use crate::saving::SaveState;
use prev_store::versions::{Version, VersionStore};
use ui::reading::versions::{self, Sheet};

impl PdfWindow {
    /// Drops the lists and open menus that belong to the document shown.
    pub(super) fn forget_shown_document(&mut self) {
        self.viewer_generation += 1;
        if self.half_redacted() {
            self.lasting_notice = None;
        }
        self.outline_loaded = false;
        self.forget_sharpening();
        self.notes_current_at = None;
        self.notes.clear();
        self.redaction_marks = 0;
        self.clear_redact_confirm();
        self.editing_bookmark = None;
        self.context = None;
        self.note_color_strip = None;
        self.note_custom_picker = None;
    }

    /// The version put back asks for its password, as the file did when opened.
    pub(super) fn lock_reverted(&mut self, handle: DocumentHandle) {
        self.last_known_stamp = handle.last_stamp();
        self.forget_shown_document();
        if self.split_viewer.take().is_some() && !self.pairing.paired {
            self.reading.linked = Default::default();
            self.reading.pane = Default::default();
        }
        self.split_drag_start = None;
        self.state = State::Locked {
            handle,
            password: String::new(),
            wrong: false,
        };
    }

    pub fn can_revert(&self) -> bool {
        !self.image_mode
            && matches!(self.state, State::Ready(_))
            && !self.rename_in_progress()
            && !self.page_commands_wait()
            && self.live_reload_pending.is_none()
            && !self.save_failed
            && !self.half_redacted()
            && !self.discarded
            && self.revert.is_none()
    }

    /// Whether edits are dropped while a sheet or a rename waits for its end.
    pub fn refuses_edits(&self) -> bool {
        self.rename_in_progress()
            || self.redact_confirm.is_some()
            || self.redact_confirm_pending.is_some()
            || self.revert.is_some()
    }

    /// The versions Revert To's sheet shows, once listed.
    pub fn versions_shown(&self) -> Option<&[Version]> {
        self.revert.as_ref()?.versions()
    }

    pub(super) fn revert_update(&mut self, message: RevertMessage) -> Task<Message> {
        match message {
            RevertMessage::Open => {
                if !self.can_revert() {
                    return Task::none();
                }
                self.close_overflow();
                self.revert = Some(Sheet::Saving);
                self.save_everything()
            }
            RevertMessage::Listed(versions) => {
                if self.revert == Some(Sheet::Listing) {
                    self.revert = Some(Sheet::Choosing(versions));
                }
                Task::none()
            }
            RevertMessage::Ask(version) => {
                if matches!(self.revert, Some(Sheet::Choosing(_))) {
                    self.revert_to = Some(version);
                }
                Task::none()
            }
            RevertMessage::Cancel => {
                let asking = self.revert_to.take().is_some();
                let waiting = self.revert == Some(Sheet::Saving);
                if (!asking || waiting) && self.revert != Some(Sheet::Reverting) {
                    self.revert = None;
                }
                Task::none()
            }
            RevertMessage::Confirm => {
                if self.revert_to.is_none() {
                    return Task::none();
                }
                // The save after a pause may still be running.
                self.revert = Some(Sheet::Saving);
                self.revert_once_saved()
            }
            RevertMessage::Done(result) => {
                self.saves_running = self.saves_running.saturating_sub(1);
                self.revert = None;
                if let Err(notice) = result {
                    self.notice = Some(notice);
                    return Task::none();
                }
                let reload = self.handle_file_changed_on_disk();
                if let Some((_, _, place)) = &mut self.live_reload_pending {
                    place.reverted = true;
                }
                reload
            }
        }
    }

    /// Lists the versions, or puts the one confirmed back, once the file holds
    /// every edit. Gives up when a save failed, which a notice already says.
    pub(super) fn revert_once_saved(&mut self) -> Task<Message> {
        if self.revert != Some(Sheet::Saving) {
            return Task::none();
        }
        match self.save_state() {
            SaveState::Saved => {}
            SaveState::Failed => {
                self.revert = None;
                self.revert_to = None;
                return Task::none();
            }
            // An edit the document answered only after the save was asked for.
            SaveState::Owed => return self.flush().unwrap_or_else(Task::none),
            SaveState::Saving => return Task::none(),
        }
        if let Some(version) = self.revert_to.take() {
            return self.revert_to_version(version);
        }
        self.revert = Some(Sheet::Listing);
        let path = self.path.clone();
        Task::perform(
            spawn(move || {
                VersionStore::default_location().map_or_else(Vec::new, |store| store.offered(&path))
            }),
            |versions| Message::Revert(RevertMessage::Listed(versions.unwrap_or_default())),
        )
    }

    fn revert_to_version(&mut self, version: Version) -> Task<Message> {
        // Another tab of this PDF can still be typing.
        if self.peer_blocks_reload && self.has_sibling_tabs() {
            self.revert = None;
            self.notice = Some(crate::fl!("pdf-revert-unsaved"));
            return Task::none();
        }
        let Some(stamp) = self.last_known_stamp else {
            self.revert = None;
            self.notice = Some(crate::fl!("image-reverting-stopped"));
            return Task::none();
        };
        self.revert = Some(Sheet::Reverting);
        // Closing and quitting wait for it, as for a save.
        self.saves_running += 1;
        let path = self.path.clone();
        Task::perform(
            spawn(move || put_back(&path, &version, crate::saving::pdf_file_identity(stamp))),
            |result| {
                Message::Revert(RevertMessage::Done(
                    result.unwrap_or_else(|_| Err(crate::fl!("image-reverting-stopped"))),
                ))
            },
        )
    }

    pub(super) fn revert_dialog<'a>(
        &'a self,
        base: Element<'a, Message>,
        sheet: &'a Sheet,
    ) -> Element<'a, Message> {
        let cancel = Message::Revert(RevertMessage::Cancel);
        if self.revert_to.is_some() && *sheet != Sheet::Saving {
            let revert = Message::Revert(RevertMessage::Confirm);
            versions::confirm(base, cancel, Some(revert))
        } else {
            let ask = |version| Message::Revert(RevertMessage::Ask(version));
            versions::sheet(base, sheet, ask, cancel)
        }
    }
}

/// Replaces the file `expected` at `path` with `version`, keeping it as a
/// version first.
fn put_back(path: &Path, version: &Version, expected: FileIdentity) -> Result<(), String> {
    let store =
        VersionStore::default_location().ok_or_else(|| crate::fl!("image-no-version-store"))?;
    let failed = |error: String| crate::fl!("image-revert-failed", error = error);
    let bytes = store
        .offered_contents(path, version)
        .map_err(|error| failed(error.to_string()))?;
    let document = engine()
        .open_bytes(&bytes)
        .map_err(|error| failed(error.describe()))?;
    if document.was_repaired() {
        return Err(failed(crate::fl!("pdf-open-failed")));
    }
    crate::saving::picture::Revision::new(expected).write(path, true, None, |_| Ok(bytes))
}

#[cfg(test)]
mod tests;
