//! A dragged picture gets its own canvas, not another pending pixel writer.
//! Link the precise item, including when it is not the active filmstrip image.
use super::*;

pub(super) const EDITED_IN_ANOTHER_TAB: &str = "Finish editing this photo in the other tab first.";

impl ImageWindow {
    /// A neighbor can finish decoding before a different tab saves it.
    /// Only discard speculative pixels. Never replace a visited editor.
    pub(super) fn invalidate_stale_neighbor(&mut self, index: usize) -> bool {
        let item = &mut self.items[index];
        if !item.visited
            && item
                .known_revision
                .as_ref()
                .is_some_and(|r| !r.matches(&item.path))
        {
            *item = Item::discovered(item.path.clone(), item.source);
            return true;
        }
        false
    }

    /// A prefetched neighbor only counts as open once it has been visited.
    /// Selection by keyboard, thumbnail and folder navigation all come here.
    pub fn take_first_visit(&mut self) -> Option<PathBuf> {
        let index = self.first_visit.take()?;
        Some(self.items[index].path.clone())
    }

    pub fn share_edits_with(&mut self, owner: &mut Self, path: &Path) -> bool {
        let Some(here) = self.index_of(path) else {
            return false;
        };
        if self
            .shared_files
            .get(&here)
            .is_some_and(|file| file.shared())
        {
            return true;
        }
        let Some(index) = owner.index_of(path) else {
            return false;
        };
        let busy = owner.item_busy(index);
        let access = owner.shared_files.entry(index).or_default();
        if busy {
            access.acquire();
        }
        self.shared_files.insert(here, access.another_view());
        true
    }

    fn item_busy(&self, index: usize) -> bool {
        self.item_is_marked(index)
            || self.pixel_edits_pending(index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || self.metadata_running > 0
            || (self.current == index && (self.cropping || self.has_unsaved_metadata()))
    }

    fn pixel_edits_pending(&self, index: usize) -> bool {
        self.saves_running.iter().any(|&(i, ..)| i == index)
            || self.pending_edits.iter().any(|(i, ..)| *i == index)
            || self
                .item_shown(index)
                .and_then(|s| s.editor.as_ref())
                .is_some_and(|e| !e.is_saved())
    }

    /// Edits anywhere in the filmstrip that a disk read would miss.
    /// Markup can be exported to a separate copy, leaving the original bare.
    pub fn edited_picture_paths(&self) -> impl Iterator<Item = &Path> {
        self.order.iter().filter_map(|&index| {
            let item = &self.items[index];
            (self.turned_svg(index)
                || self.pixel_edits_pending(index)
                || self.arrives_at(index)
                || item.markup.as_ref().is_some_and(Markup::has_content))
            .then_some(item.path.as_path())
        })
    }

    pub(super) fn take_edit_access(&mut self, index: usize) -> bool {
        if self
            .shared_files
            .get(&index)
            .is_none_or(|file| file.acquire())
        {
            true
        } else {
            self.notice = Some(EDITED_IN_ANOTHER_TAB.into());
            false
        }
    }

    pub fn sync_saved_photos(&mut self) -> Option<Task<Message>> {
        if self.shared_files.is_empty() {
            return None;
        }
        let mut reload = Vec::new();
        for (&index, access) in &self.shared_files {
            if !self.item_busy(index) {
                access.release();
            }
        }
        for (&index, access) in &mut self.shared_files {
            if access.update().is_some() {
                reload.push(index);
            }
        }
        if reload.is_empty() {
            return None;
        }
        let mut tasks = Vec::new();
        for index in reload {
            // Invalidate pre-save GPU and decoder replies, including hidden
            // neighbors. Read a fresh revision, never relabel stale pixels.
            let item = &mut self.items[index];
            let visited = item.visited;
            *item = Item::new(item.path.clone(), item.source);
            item.visited = visited;
            if self.current == index {
                self.last_shown = None;
                self.color = ColorAdjust::default();
                self.live_reload_generation = self.live_reload_generation.wrapping_add(1);
                self.live_reload_in_flight = None;
                self.selection = None;
                self.inspector = None;
                tasks.push(self.load_item_now(index));
                tasks.push(self.refresh_inspector());
            }
        }
        tasks.push(self.load_next());
        Some(Task::batch(tasks))
    }
}
