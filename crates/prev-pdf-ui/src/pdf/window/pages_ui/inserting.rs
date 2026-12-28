use super::*;

/// A single accepted file/image page-insertion request with its own target gap.
pub(in crate::pdf::window) struct PendingInsert {
    source: Option<Box<SidebarStamp>>,
    id: u64,
    base_map: u64,
    pub(in crate::pdf::window) gap: Option<usize>,
    ready: Option<Result<Vec<Vec<u8>>, String>>,
}

/// An insertion currently running on the PDF worker thread.
pub(in crate::pdf::window) struct ActiveInsert {
    source: Option<Box<SidebarStamp>>,
    id: u64,
    gap: usize,
    pages_before: usize,
    base_map: u64,
}

impl PdfWindow {
    pub(in crate::pdf::window) fn insert_sidebar_image(
        &mut self,
        image: prev_pdf::engine::Bitmap,
        gap: usize,
        source: Option<Box<SidebarStamp>>,
    ) -> Task<Message> {
        let before = self.pending_inserts.len();
        let task = self.insert_images_at(vec![image], Some(gap));
        if let Some(pending) = self.pending_inserts.get_mut(before) {
            pending.source = source;
        }
        task
    }

    pub(in crate::pdf::window) fn queue_pending_insert(
        &mut self,
        base_map: u64,
        gap: Option<usize>,
    ) -> u64 {
        let id = self.next_insert_id;
        self.next_insert_id = self.next_insert_id.wrapping_add(1).max(1);
        self.pending_inserts.push(PendingInsert {
            id,
            base_map,
            gap,
            ready: None,
            source: None,
        });
        id
    }

    pub(in crate::pdf::window) fn insertion_map(&mut self) -> Option<u64> {
        if self.page_commands_wait() {
            return None;
        }
        self.viewer().map(PdfViewer::page_map)
    }

    pub fn cancel_pending_insert(&mut self, id: u64) {
        self.pending_inserts.retain(|pending| pending.id != id);
    }

    pub(in crate::pdf::window) fn insert_read(
        &mut self,
        id: u64,
        result: Result<Vec<Vec<u8>>, String>,
    ) -> Task<Message> {
        let Some(pending) = self
            .pending_inserts
            .iter_mut()
            .find(|pending| pending.id == id)
        else {
            return Task::none();
        };
        pending.ready = Some(result);
        self.drain_pending_inserts()
    }

    /// Reconciles queued insertion gaps after a worker page change finishes,
    /// then starts the next ready insertion if any.
    pub(in crate::pdf::window) fn after_viewer_update(
        &mut self,
        inserted: Option<usize>,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer().filter(|v| !v.page_change_pending()) else {
            return Task::none();
        };
        let (new_count, new_map) = (viewer.page_count(), viewer.page_map());
        let mut moved = None;
        if let Some(active) = self.active_insert.take() {
            let delta = new_count.saturating_sub(active.pages_before);
            for pending in &mut self.pending_inserts {
                if pending.base_map == active.base_map {
                    if let Some(gap) = pending.gap.as_mut()
                        && (*gap > active.gap || (*gap == active.gap && pending.id > active.id))
                    {
                        *gap += delta;
                    }
                    pending.base_map = new_map;
                }
            }
            if inserted == Some(active.gap)
                && let Some(mut source) = active.source
            {
                source.inserted(active.gap);
                moved = Some(source);
            }
        }
        // Finishing a move starts the next insertion too, so those waiting
        // must know their new places by now.
        let moved = moved.map_or_else(Task::none, |source| self.finish_sidebar_move(&source));
        Task::batch([moved, self.drain_pending_inserts()])
    }

    fn drain_pending_inserts(&mut self) -> Task<Message> {
        if self.rename_in_progress()
            || self.active_insert.is_some()
            || self.viewer().is_none_or(PdfViewer::page_change_pending)
        {
            return Task::none();
        }
        let current_map = self.viewer().unwrap().page_map();
        let before_len = self.pending_inserts.len();
        self.pending_inserts
            .retain(|pending| pending.ready.is_none() || pending.base_map == current_map);
        if self.pending_inserts.len() < before_len {
            self.notice = Some(crate::fl!("pages-insert-cancelled"));
        }
        while let Some(pos) = self
            .pending_inserts
            .iter()
            .position(|pending| pending.ready.is_some())
        {
            let pending = self.pending_inserts.remove(pos);
            if pending
                .source
                .as_ref()
                .is_some_and(|source| !source.matches(self.viewer().unwrap()))
            {
                self.notice = Some(crate::fl!("pages-insert-cancelled"));
                continue;
            }
            let result = pending.ready.expect("checked ready");
            let documents = match result {
                Ok(documents) => documents,
                Err(error) => {
                    self.notice = Some(crate::fl!("pages-read-failed", error = error));
                    self.insert_failed = true;
                    continue;
                }
            };
            // Committing comes back through here. With none waiting, it cannot
            // start another insertion in place of this one.
            let waiting = std::mem::take(&mut self.pending_inserts);
            let commit = self.commit_typing();
            self.pending_inserts = waiting;
            let viewer = self.viewer_mut().unwrap();
            let pages_before = viewer.page_count();
            let at = pending
                .gap
                .map_or_else(|| viewer.insertion_point(), |gap| gap.min(pages_before));
            let base_map = viewer.page_map();
            let task = viewer.insert_documents(at, documents);
            self.active_insert = Some(ActiveInsert {
                id: pending.id,
                source: pending.source,
                gap: at,
                pages_before,
                base_map,
            });
            return Task::batch([commit, self.viewer_task(task)]);
        }
        Task::none()
    }
}
