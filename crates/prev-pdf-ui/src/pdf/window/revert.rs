//! File ▸ Revert To: puts a version Cove kept back in the PDF's file.
use super::*;
use crate::saving::SaveState;
use prev_store::versions::{Version, VersionStore};
use ui::reading::versions::{self, Sheet};

impl PdfWindow {
    pub fn can_revert(&self) -> bool {
        !self.image_mode
            && matches!(self.state, State::Ready(_))
            && !self.rename_in_progress()
            && !self.page_commands_wait()
            && self.live_reload_pending.is_none()
            && !self.save_failed
            && !self.discarded
            && self.revert.is_none()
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
                if self.revert_to.take().is_none() && self.revert != Some(Sheet::Reverting) {
                    self.revert = None;
                }
                Task::none()
            }
            RevertMessage::Confirm => self.revert_to_version(),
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

    /// Lists the versions once the file holds every edit, or gives up when
    /// a save failed, which a notice already says.
    pub(super) fn list_versions(&mut self) -> Task<Message> {
        if self.revert != Some(Sheet::Saving) {
            return Task::none();
        }
        match self.save_state() {
            SaveState::Saved => {}
            SaveState::Failed => {
                self.revert = None;
                return Task::none();
            }
            // An edit the document answered only after the save was asked for.
            SaveState::Owed => return self.flush().unwrap_or_else(Task::none),
            SaveState::Saving => return Task::none(),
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

    fn revert_to_version(&mut self) -> Task<Message> {
        let Some(version) = self.revert_to.take() else {
            return Task::none();
        };
        // Another tab of this PDF can still be typing.
        if self.save_state() != SaveState::Saved
            || self.peer_blocks_reload && self.has_sibling_tabs()
        {
            self.revert = None;
            self.notice = Some(crate::fl!("pdf-revert-unsaved"));
            return Task::none();
        }
        let Some(stamp) = self.last_known_stamp else {
            return Task::none();
        };
        self.revert = Some(Sheet::Reverting);
        // Closing and quitting wait for it, as for a save.
        self.saves_running += 1;
        let path = self.path.clone();
        Task::perform(
            spawn(move || put_back(&path, &version, saving::file_identity(&stamp))),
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
        if self.revert_to.is_some() {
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
    // One that opens only once mended may lack pages or marks.
    if document.was_repaired() {
        return Err(failed(crate::fl!("pdf-open-failed")));
    }
    crate::saving::picture::Revision::new(expected).write(path, true, None, |_| Ok(bytes))
}

#[cfg(test)]
mod tests;
