//! Independent views of a single open document. No secondary open of the
//! original path, and no replay of an edit, undo operation or disk write.
use super::super::{
    history::History,
    viewer::{Redaction, SharedChange},
};
use super::*;

pub struct TabChanges {
    handle: DocumentHandle,
    viewer: prev_pdf::worker::Ticket,
    changes: Vec<SharedChange>,
    bookmarks: std::rc::Rc<std::cell::RefCell<bookmark_changes::Bookmarks>>,
    edited: u64,
    saved: u64,
    original_kept: bool,
    failed: bool,
    half_redacted: bool,
    saving: bool,
    blocks_reload: bool,
    changing_pages: bool,
    drafting: bool,
    unsent: bool,
    reload: Option<(DocumentHandle, DocumentInfo, History)>,
}

impl PdfWindow {
    /// Still reading the file, with nothing of it to show yet.
    pub fn opening(&self) -> bool {
        matches!(self.state, State::Opening(_))
    }

    /// Whether there is a page to look at, or a message in its place.
    pub fn pictured(&self) -> bool {
        match &self.state {
            State::Opening(_) => false,
            State::Ready(viewer) => viewer.pictured(),
            State::Locked { .. } | State::Failed(_) => true,
        }
    }

    pub fn awaiting_first_view(&self) -> bool {
        matches!(self.state, State::Opening(_) | State::Locked { .. })
            || self.live_reload_pending.is_some()
    }

    pub fn has_sibling_tabs(&self) -> bool {
        self.viewer().is_some_and(|v| v.edit.history.shared())
    }

    /// A draft belongs to its editor. Other views show the unsaved marker,
    /// but closing a different tab must not wait for the reader to finish typing.
    pub fn has_sibling_draft(&self) -> bool {
        self.has_sibling_tabs() && self.viewer().is_some_and(|v| v.peer_drafting)
    }

    /// Whether another tab holds something the document was not even sent. A
    /// copy asked for now would lack it; edits on their way go in before one.
    pub fn sibling_holds_edits(&self) -> bool {
        self.has_sibling_tabs() && self.viewer().is_some_and(|v| v.peer_unsent)
    }

    /// The new tab gets fresh widget IDs, search, sidebar and navigation.
    /// Its initial place is the one the reader is looking at.
    pub fn duplicate_tab(&self) -> Option<(Self, Task<Message>)> {
        let owner = self.viewer()?;
        if self.image_mode || self.rename_in_progress() || self.live_reload_pending.is_some() {
            return None;
        }
        let mut other = Self::with_handle(self.path.clone(), owner.handle.clone());
        other.bookmarks = self.bookmarks.clone();
        other.outgoing_pages = self.outgoing_pages.clone();
        other.markup_tools = self.markup_tools;
        other.live_text_enabled = self.live_text_enabled;
        other.width_margins = self.width_margins;
        other.save_generation = self.save_generation;
        other.saved_generation = self.saved_generation;
        other.save_failed = self.save_failed;
        other.original_kept = self.original_kept;
        other.lasting_notice.clone_from(&self.lasting_notice);
        other
            .unrelocated_version_paths
            .clone_from(&self.unrelocated_version_paths);
        other.sidebar = self.sidebar;
        other.note_folders.clone_from(&self.note_folders);
        let ready = other.ready_in_tab(owner.info.clone(), Some(owner));
        if self.half_redacted() {
            other.viewer_mut()?.redaction = Redaction::Half;
        }
        let place = other
            .viewer_mut()?
            .start_reference(owner)
            .map(Message::Viewer);
        Some((other, Task::batch([ready, place])))
    }

    /// Snapshot all tabs before distributing changes. In particular a save
    /// reply cannot be counted twice as the result of our own write.
    pub fn take_tab_changes(&mut self) -> Option<TabChanges> {
        if !self.has_sibling_tabs() && self.reloaded_from.is_none() {
            return None;
        }
        let drafting = self.is_typing_pdf_edit()
            || self
                .viewer()
                .is_some_and(|v| v.circle_edit_owed() || v.dragging_mark() || v.mark_waits())
            || self.pending_note_colors > 0
            || self.active_insert.is_some()
            || !self.pending_inserts.is_empty();
        let blocks_reload = self.has_pending_edits_for_live_reload()
            || self.live_reload_deferred_by_operation()
            || self.saves_running > 0
            || self.live_reload_pending.is_some();
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let reload = self
            .reloaded_from
            .take()
            .map(|previous| (previous, viewer.info.clone(), viewer.edit.history.clone()));
        Some(TabChanges {
            handle: viewer.handle.clone(),
            viewer: viewer.alive.clone(),
            changes: std::mem::take(&mut viewer.shared_changes),
            bookmarks: self.bookmarks.clone(),
            edited: self.save_generation,
            saved: self.saved_generation,
            original_kept: self.original_kept,
            failed: self.save_failed,
            half_redacted: viewer.redaction == Redaction::Half,
            saving: self.saves_running > 0 || viewer.has_edits_in_flight(),
            blocks_reload,
            changing_pages: viewer.changing_pages(),
            drafting: drafting || viewer.has_edits_in_flight(),
            unsent: drafting,
            reload,
        })
    }

    pub fn sync_tab_changes(&mut self, changes: &[TabChanges]) -> Task<Message> {
        if !self.has_sibling_tabs() && changes.iter().all(|c| c.reload.is_none()) {
            return Task::none();
        }
        let mut tasks = Vec::new();
        let mut refresh = false;
        self.peer_saving = false;
        self.peer_blocks_reload = false;
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        viewer.peer_changing_pages = false;
        viewer.peer_drafting = false;
        viewer.peer_unsent = false;
        for peer in changes {
            let State::Ready(viewer) = &mut self.state else {
                break;
            };
            if viewer.alive.is(&peer.viewer) {
                continue;
            }
            if let Some((previous, info, history)) = &peer.reload
                && previous.same_document(&viewer.handle)
            {
                // One checked reload for the entire family. Preserve each
                // tab's place, and keep sharing the new worker and history.
                let place = LiveReloadPlace {
                    at: viewer.live_place(),
                    reverted: false,
                    file: None,
                };
                self.live_reload_generation = self.live_reload_generation.wrapping_add(1);
                let generation = self.live_reload_generation;
                self.live_reload_pending = Some((generation, peer.handle.clone(), place));
                self.peer_blocks_reload = false;
                tasks.push(self.finish_live_reload(generation, Ok(Opened::Ready(info.clone()))));
                self.reloaded_from = None;
                if let Some(new) = self.viewer_mut()
                    && new.handle.same_document(&peer.handle)
                {
                    new.edit.history = history.clone();
                    self.bookmarks = peer.bookmarks.clone();
                }
                continue;
            }
            if !viewer.handle.same_document(&peer.handle) {
                continue;
            }
            viewer.peer_changing_pages |= peer.changing_pages;
            viewer.peer_drafting |= peer.drafting;
            viewer.peer_unsent |= peer.unsent;
            self.peer_saving |= peer.saving;
            self.peer_blocks_reload |= peer.blocks_reload;
            self.save_generation = self.save_generation.max(peer.edited);
            self.saved_generation = self.saved_generation.max(peer.saved);
            self.original_kept |= peer.original_kept;
            let news = peer.half_redacted && viewer.redaction != Redaction::Half;
            if peer.half_redacted {
                viewer.redaction = Redaction::Half;
            } else if peer.failed && !self.save_failed && viewer.redaction != Redaction::Half {
                self.save_failed = true;
                self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
            }
            self.last_known_stamp = viewer.handle.last_stamp();
            for change in &peer.changes {
                tasks.push(viewer.show_shared_change(change).map(Message::Viewer));
                refresh = true;
            }
            if news {
                self.show_half_redacted();
            }
        }
        if refresh {
            tasks.push(self.recount_redactions());
            let requests = self.viewer_mut().unwrap().take_requests();
            tasks.extend(
                requests
                    .into_iter()
                    .map(|request| self.perform_request(request)),
            );
            tasks.push(self.sync_split_viewer());
            tasks.push(self.load_notes());
        }
        tasks.push(self.redact_once_saved());
        Task::batch(tasks)
    }
}
