//! History, file changes and restoring the reading position.
use super::*;

impl MarkdownWindow {
    pub(super) fn current_heading_title(&self) -> Option<String> {
        let current = self.geometry.y + self.geometry.viewport * 0.25;
        let headings: Vec<_> = self.headings().collect();
        headings
            .iter()
            .rev()
            .find(|(i, _, _)| {
                self.geometry
                    .blocks
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|(top, _)| top <= current)
            })
            .or_else(|| headings.first())
            .map(|(_, _, title)| title.clone())
    }

    /// The originating link already recorded the previous page. Measure
    /// the new note without adding its beginning as another history stop.
    pub(super) fn show_linked_heading(&self, block: usize) -> Task<Message> {
        self.measure_geometry().map(move |mut geometry| {
            geometry.y = geometry.heading_y(block).unwrap_or(0.);
            let anchor = geometry.anchor();
            Message::Restore(geometry, anchor)
        })
    }

    pub(super) fn can_go_back(&self) -> bool {
        !self.back.is_empty() || self.geometry.y >= 0.5
    }

    /// Only the same loaded reader can keep a link trip across full screen.
    /// A local link can replace the file without changing the enclosing tab.
    pub fn link_place_to_keep(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        if self.back.is_empty() && self.forward.is_empty()
            || self.is_editing()
            || self.split_active
            || self.error.is_some()
        {
            return None;
        }
        let mut identity = std::hash::DefaultHasher::new();
        self.scroll_id.hash(&mut identity);
        self.blocks.first()?.hash(&mut identity);
        self.path.hash(&mut identity);
        Some(identity.finish())
    }

    fn remember(stops: &mut Vec<HistoryEntry>, entry: HistoryEntry) {
        if stops.last().is_some_and(|last| {
            last.path == entry.path
                && match (&last.place, &entry.place) {
                    (ReadingPlace::Measured { y: a, .. }, ReadingPlace::Measured { y: b, .. }) => {
                        (a - b).abs() < 4.
                    }
                    (ReadingPlace::Link(a), ReadingPlace::Link(b)) => a == b,
                    _ => false,
                }
        }) {
            return;
        }
        if stops.len() >= 50 {
            stops.remove(0);
        }
        stops.push(entry);
    }

    pub(super) fn push_history(&mut self) {
        let entry = self.current_history_entry();
        Self::remember(&mut self.back, entry);
        self.forward.clear();
    }

    fn current_history_entry(&self) -> HistoryEntry {
        if let Some(place) = &self.pending_place {
            return HistoryEntry {
                path: self.path.clone(),
                heading: match place {
                    ReadingPlace::Link(section) => section.clone(),
                    ReadingPlace::Measured { .. } => None,
                },
                place: place.clone(),
            };
        }
        let passage = self.rendered_revision().and_then(|revision| {
            let anchor = self.geometry.anchor();
            (self.geometry.y > 0. && anchor.block.is_some()).then(|| (revision.clone(), anchor))
        });
        HistoryEntry {
            path: self.path.clone(),
            heading: self
                .current_heading_title()
                .filter(|title| !title.trim().is_empty()),
            place: ReadingPlace::Measured {
                y: self.geometry.y,
                passage,
            },
        }
    }

    fn rendered_revision(&self) -> Option<&prev_store::atomic::FileIdentity> {
        // Use the text already rendered. Reading the editor buffer here
        // would allocate a copy of the entire document on every jump.
        let revision = self.edit.disk_identity.as_ref()?;
        (self.source == self.edit.saved_text).then_some(revision)
    }

    pub(super) fn return_to_passage(&self, place: ReadingPlace) -> Task<Message> {
        match place {
            ReadingPlace::Link(section) => {
                match section.as_deref().and_then(|s| self.heading_index(s)) {
                    Some(block) => self.show_linked_heading(block),
                    None => self.to_y(0.),
                }
            }
            ReadingPlace::Measured { y, passage } => {
                if let Some((revision, anchor)) = passage
                    && self.rendered_revision() == Some(&revision)
                    && !self.blocks.is_empty()
                {
                    return self.restore(anchor);
                }
                self.to_y(y)
            }
        }
    }

    fn navigate_to_entry(&mut self, entry: HistoryEntry) -> Task<Message> {
        self.chrome.history_menu = None;
        self.chrome.context = None;
        if prev_store::paths::canonical(&entry.path) == prev_store::paths::canonical(&self.path) {
            return self.return_to_passage(entry.place);
        }
        self.switch_file(entry.path, entry.place)
    }

    pub(super) fn switch_file(&mut self, path: PathBuf, place: ReadingPlace) -> Task<Message> {
        self.file_edits = Default::default();
        self.watching.store(false, Ordering::Relaxed);
        self.watching = Arc::new(AtomicBool::new(true));
        self.path = path.clone();
        self.pending_place = Some(place);
        self.chrome.name = None;
        self.chrome.selection = None;
        self.chrome.hovered_link = None;
        // Clear the departing document's parsed items, source, and export state
        // immediately so a missing or unreadable destination can never export
        // or show the previous document's content.
        self.source = Arc::default();
        self.items.clear();
        self.front = Default::default();
        self.blocks.clear();
        self.counts = (0, 0);
        self.highlights.clear();
        self.rich.clear();
        self.rich_requested.clear();
        self.rich_batch = Arc::new(());
        self.rich_show_source.clear();
        self.images.clear();
        self.images_requested.clear();
        self.images_failed.clear();
        self.pending_picture = None;
        self.pending_print = None;
        self.export = None;
        self.error = None;
        self.edit.active = false;
        self.edit.reset_from_disk(Arc::clone(&self.source), None);
        self.edit.pending_leave = None;
        self.edit.finish_leave_after_save = false;
        self.edit.discarded_for_close = false;
        self.load_generation += 1;
        let generation = self.load_generation;
        let expected_path = path.clone();
        let load = Task::perform(read(path), move |result| {
            Message::FileLoaded(
                generation,
                expected_path,
                result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
            )
        });
        let changes = self.watch_changes();
        Task::batch([load, changes])
    }

    pub(super) fn execute_history_back(&mut self) -> Task<Message> {
        if !self.can_go_back() {
            return Task::none();
        }
        let here = self.current_history_entry();
        Self::remember(&mut self.forward, here);
        match self.back.pop() {
            Some(target) => self.navigate_to_entry(target),
            None => self.to_y(0.),
        }
    }

    pub(super) fn execute_history_forward(&mut self) -> Task<Message> {
        let Some(target) = self.forward.pop() else {
            return Task::none();
        };
        let here = self.current_history_entry();
        Self::remember(&mut self.back, here);
        self.navigate_to_entry(target)
    }

    pub(super) fn execute_jump_history(&mut self, is_back: bool, index: usize) -> Task<Message> {
        self.chrome.history_menu = None;
        let here = self.current_history_entry();
        if is_back {
            if index >= self.back.len() {
                return Task::none();
            }
            let target = self.back.remove(index);
            let tail: Vec<_> = self.back.drain(index..).collect();
            self.forward.push(here);
            for entry in tail.into_iter().rev() {
                self.forward.push(entry);
            }
            self.navigate_to_entry(target)
        } else {
            if index >= self.forward.len() {
                return Task::none();
            }
            let target = self.forward.remove(index);
            let tail: Vec<_> = self.forward.drain(index..).collect();
            self.back.push(here);
            for entry in tail.into_iter().rev() {
                self.back.push(entry);
            }
            self.navigate_to_entry(target)
        }
    }

    pub(super) fn perform_pending_leave(&mut self, leave: edit::PendingLeave) -> Task<Message> {
        match leave {
            edit::PendingLeave::Close => {
                self.effects.push(Effect::CloseConfirmed);
                Task::none()
            }
            edit::PendingLeave::FollowLink { path, section } => {
                self.push_history();
                self.switch_file(path, ReadingPlace::Link(section))
            }
            edit::PendingLeave::HistoryBack => self.execute_history_back(),
            edit::PendingLeave::HistoryForward => self.execute_history_forward(),
            edit::PendingLeave::JumpHistory(is_back, index) => {
                self.execute_jump_history(is_back, index)
            }
        }
    }
}
