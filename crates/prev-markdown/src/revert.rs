//! File ▸ Revert To for Markdown. The first save after a file is read keeps
//! what it held as a version, and going back to one keeps the current text the
//! same way. Both write only over the exact file that was read.
use super::*;
use edit::SaveOutcome;
use prev_store::atomic::FileIdentity;
use prev_store::versions::{Version, VersionStore};
use ui::reading::versions::{self, Sheet};

#[derive(Debug, Clone)]
pub enum RevertMessage {
    Open,
    Listed(Vec<Version>),
    Ask(Version),
    Cancel,
    Confirm,
    Done(SaveOutcome),
}

pub struct Reverting {
    sheet: Sheet,
    version: Option<Version>,
}

impl MarkdownWindow {
    pub fn can_revert(&self) -> bool {
        self.edit.disk_identity.is_some()
            && self.error.is_none()
            && self.edit_sheet_id().is_none()
            && self.chrome.name.is_none()
            && !self.export_open()
            && !self.edit.saving
            && !self.save_failed()
            && !self.file_edits.another_writer()
    }

    /// The versions Revert To's sheet shows, once listed.
    pub fn versions_shown(&self) -> Option<&[Version]> {
        self.edit.revert.as_ref()?.sheet.versions()
    }

    /// Typing is being saved so that a version can be put back after it.
    pub(super) fn saving_to_revert(&self) -> bool {
        matches!(&self.edit.revert, Some(revert) if revert.sheet == Sheet::Saving)
    }

    pub(super) fn revert_update(&mut self, message: RevertMessage) -> Task<Message> {
        if matches!(message, RevertMessage::Open) {
            if !self.can_revert() {
                return Task::none();
            }
            self.dismiss_sheets();
            self.overflow = false;
            self.edit.more = false;
            self.chrome.context = None;
            self.edit.revert = Some(Reverting {
                sheet: Sheet::Listing,
                version: None,
            });
            let path = self.path.clone();
            return Task::perform(
                crate::bg::spawn(move || {
                    VersionStore::default_location()
                        .map_or_else(Vec::new, |store| store.offered(&path))
                }),
                |versions| Message::Revert(RevertMessage::Listed(versions.unwrap_or_default())),
            );
        }
        if let RevertMessage::Done(outcome) = message {
            return self.reverted(outcome);
        }
        let Some(revert) = &mut self.edit.revert else {
            return Task::none();
        };
        match message {
            RevertMessage::Listed(versions) if revert.sheet == Sheet::Listing => {
                revert.sheet = Sheet::Choosing(versions);
            }
            RevertMessage::Ask(version) if revert.sheet.versions().is_some() => {
                revert.version = Some(version);
            }
            RevertMessage::Cancel if revert.sheet != Sheet::Reverting => {
                if revert.sheet.versions().is_none() || revert.version.take().is_none() {
                    self.edit.revert = None;
                }
            }
            RevertMessage::Confirm
                if revert.sheet.versions().is_some() && revert.version.is_some() =>
            {
                revert.sheet = Sheet::Saving;
                if !self.edit.is_dirty() {
                    return self.saved_to_revert();
                }
                let save = self.start_save();
                if !self.edit.saving {
                    self.edit.revert = None;
                }
                return save;
            }
            _ => {}
        }
        Task::none()
    }

    /// Puts the chosen version back once the file holds everything typed.
    pub(super) fn saved_to_revert(&mut self) -> Task<Message> {
        if !self.saving_to_revert() {
            return Task::none();
        }
        let chosen = self.edit.revert.take().and_then(|revert| revert.version);
        let (Some(version), Some(identity)) = (chosen, self.edit.disk_identity.clone()) else {
            return Task::none();
        };
        if !self.take_edit_access() {
            return Task::none();
        }
        self.edit.revert = Some(Reverting {
            sheet: Sheet::Reverting,
            version: None,
        });
        self.edit.saving = true;
        let (path, load) = (self.path.clone(), self.edit.load);
        let begun = path.clone();
        let saved = Arc::clone(&self.edit.saved_text);
        Task::perform(
            crate::bg::spawn(move || put_back(&path, &version, &identity, &saved)),
            move |outcome| {
                let outcome = outcome
                    .unwrap_or_else(|_| SaveOutcome::Failed(crate::fl!("image-reverting-stopped")));
                Message::Revert(RevertMessage::Done(outcome.begun_in(begun.clone(), load)))
            },
        )
    }

    fn reverted(&mut self, outcome: SaveOutcome) -> Task<Message> {
        let now = self.edit.load;
        match outcome {
            SaveOutcome::Saved {
                ref saved_text,
                load: Some(load),
                ..
            } if load == now => {
                self.edit.revert = None;
                let selection = self.edit.selected();
                self.edit.rewrite(saved_text.clone(), selection, "revert");
                let page = self.keep_passage();
                Task::batch([page, self.update(Message::SaveFinished(outcome))])
            }
            SaveOutcome::NotSaved { load, why, .. } if load == now => {
                self.edit.revert = None;
                self.edit.saving = false;
                self.release_if_clean();
                let refused = match *why {
                    SaveOutcome::Failed(error) => Some(error),
                    SaveOutcome::Locked => Some(crate::fl!("markdown-save-failed-locked")),
                    _ => None,
                };
                if refused.is_some() {
                    self.notice = refused;
                    return Task::none();
                }
                self.notice = Some(crate::fl!("rename-changed"));
                self.reload_from_disk()
            }
            earlier => self.update(Message::SaveFinished(earlier)),
        }
    }

    pub(super) fn revert_sheet<'a>(&'a self, revert: &'a Reverting) -> Element<'a, Message> {
        let base = bar::frame::full_layer();
        let cancel = Message::Revert(RevertMessage::Cancel);
        let sheet = if revert.version.is_some() && revert.sheet.versions().is_some() {
            versions::confirm(base, cancel, Some(Message::Revert(RevertMessage::Confirm)))
        } else {
            let ask = |version| Message::Revert(RevertMessage::Ask(version));
            versions::sheet(base, &revert.sheet, ask, cancel)
        };
        container(sheet).id(self.edit.sheet_id.clone()).into()
    }
}

/// Saves as [`edit::atomic_save_markdown`] does, first keeping what the file
/// holds as a version when `keep`.
pub(super) fn save_keeping(
    path: &Path,
    contents: &str,
    marked: Option<bool>,
    identity: Option<&FileIdentity>,
    saved: &str,
    keep: bool,
) -> SaveOutcome {
    if keep
        && identity.is_some_and(|identity| identity.require_at(path).is_ok())
        && let Err(error) = keep_current(path)
    {
        return SaveOutcome::Failed(crate::fl!(
            "image-keep-original-failed",
            error = error.to_string()
        ));
    }
    let outcome = edit::save_marked(path, contents, marked, identity, saved);
    if let (Some(before), SaveOutcome::Saved { identity, .. }) = (identity, &outcome) {
        saving::follow_versions(path, before, identity);
    }
    outcome
}

fn keep_current(path: &Path) -> std::io::Result<()> {
    let Some(store) = VersionStore::default_location() else {
        return Ok(());
    };
    let kept = store.offered(path).first().is_some_and(|newest| {
        store
            .offered_contents(path, newest)
            .is_ok_and(|contents| std::fs::read(path).is_ok_and(|held| held == contents))
    });
    if kept {
        return Ok(());
    }
    store.keep(path).map(drop)
}

fn put_back(path: &Path, version: &Version, identity: &FileIdentity, saved: &str) -> SaveOutcome {
    if let Err(error) = identity.require_at(path) {
        return match error.kind() {
            std::io::ErrorKind::AlreadyExists => SaveOutcome::ExternalConflict,
            _ => SaveOutcome::Failed(saving::save_error(path, error)),
        };
    }
    let Some(store) = VersionStore::default_location() else {
        return SaveOutcome::Failed(crate::fl!("image-no-version-store"));
    };
    let text = store
        .offered_contents(path, version)
        .and_then(|bytes| String::from_utf8(bytes).map_err(std::io::Error::other));
    match text {
        Ok(text) => {
            let plain = text.strip_prefix(edit::MARK);
            save_keeping(
                path,
                plain.unwrap_or(&text),
                Some(plain.is_some()),
                Some(identity),
                saved,
                true,
            )
        }
        Err(error) => {
            SaveOutcome::Failed(crate::fl!("image-revert-failed", error = error.to_string()))
        }
    }
}
