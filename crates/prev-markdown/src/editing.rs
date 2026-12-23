//! Preview and save the current buffer, navigate anchors and render rich content.
use super::*;

impl MarkdownWindow {
    pub(super) fn sync_preview_from_buffer(&mut self) -> Task<Message> {
        if Arc::ptr_eq(&self.source, self.edit.text()) {
            return Task::none();
        }
        self.source = Arc::clone(self.edit.text());
        self.content_revision += 1;
        self.items = markdown::parse(&inline_math::prepare(&self.source)).collect();
        self.blocks.resize_with(self.items.len(), Id::unique);
        self.index_paragraphs();
        self.counts = (
            self.source.split_whitespace().count(),
            self.source.lines().count(),
        );
        let mut urls = Vec::new();
        image_urls(&self.items, &mut urls);
        let wanted: std::collections::HashSet<_> = urls.iter().collect();
        self.images.retain(|k, _| wanted.contains(k));
        self.images_requested.retain(|k| wanted.contains(k));
        Task::batch([self.request_images(urls), self.request_all_rich()])
    }

    pub(super) fn start_save(&mut self) -> Task<Message> {
        if self.edit.saving || !self.take_edit_access() {
            return Task::none();
        }
        let text = Arc::clone(self.edit.text());
        let path = self.path.clone();
        let (begun, load) = (path.clone(), self.edit.load);
        let identity = self.edit.disk_identity.clone();
        let expected_saved = self.edit.saved_text.clone();
        self.edit.typing = None;
        self.edit.saving = true;
        self.edit.last_save_failed = false;
        self.edit.conflict_sheet = false;
        self.edit.confirm_show_theirs = false;
        Task::perform(
            crate::bg::spawn(move || {
                edit::atomic_save_markdown(&path, &text, identity.as_ref(), &expected_saved)
            }),
            move |res| {
                let outcome = res
                    .unwrap_or_else(|_| edit::SaveOutcome::Failed("Save interrupted".to_owned()));
                Message::SaveFinished(outcome.begun_in(begun.clone(), load))
            },
        )
    }

    pub(super) fn heading_index(&self, fragment: &str) -> Option<usize> {
        let wanted = edit::slugify_heading(fragment);
        if wanted.is_empty() {
            return None;
        }
        self.headings()
            .find(|(_, _, title)| edit::slugify_heading(title) == wanted)
            .map(|(idx, _, _)| idx)
    }

    pub(super) fn jump_to_anchor(&mut self, fragment: &str) -> Task<Message> {
        if let Some(idx) = self.heading_index(fragment) {
            self.update(Message::JumpTo(idx))
        } else {
            Task::none()
        }
    }

    pub fn pan_mode(&self) -> bool {
        self.chrome.pan_mode
    }

    pub(super) fn zoom(&self) -> f32 {
        f32::from(self.font_size) / f32::from(NORMAL_SIZE)
    }

    pub(super) fn set_font(&mut self, size: u8) -> Task<Message> {
        self.chrome.font_draft = None;
        if self.font_size == size {
            return Task::none();
        }
        if self.reading.locks.zoom {
            return self.update(Message::Reading(
                crate::ui::reading::controls::Control::Blocked,
            ));
        }
        let anchor = self.geometry.anchor();
        self.font_size = size;
        let rich_task = self.request_all_rich();
        let restore = self.restore(anchor);
        Task::batch([rich_task, restore])
    }

    fn current_dark(&self) -> bool {
        // Night and Hearth both scope a dark theme to the reading panes.
        // Reflow can request new diagrams without changing the page sensor.
        self.paper != PaperMode::Original
            || self
                .theme
                .borrow()
                .as_ref()
                .is_some_and(|theme| ui::Scheme::of(theme).dark)
    }

    pub(super) fn request_all_rich(&mut self) -> Task<Message> {
        self.request_rich_for(self.current_dark())
    }

    pub(super) fn request_rich_for(&mut self, dark: bool) -> Task<Message> {
        let mut keys = Vec::new();
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        let wanted: std::collections::HashSet<_> = keys.iter().collect();
        // Keep one earlier size while the replacement equation is drawing.
        let missing_math: std::collections::HashSet<_> = keys
            .iter()
            .filter(|key| key.kind == rich::RichKind::Math && !self.rich.contains_key(*key))
            .map(|key| key.source.as_str())
            .collect();
        self.rich.retain(|key, output| {
            wanted.contains(key)
                || key.kind == rich::RichKind::Math
                    && key.dark == dark
                    && matches!(output, rich::RichOutput::Ready { .. })
                    && missing_math.contains(key.source.as_str())
        });
        let mut requested = std::collections::HashSet::new();
        let pending: Vec<_> = keys
            .into_iter()
            .filter(|key| !self.rich.contains_key(key) && requested.insert(key.clone()))
            .collect();
        if requested == self.rich_requested {
            return Task::none();
        }
        self.rich_requested = requested;
        self.rich_batch = Arc::new(());
        if pending.is_empty() {
            return Task::none();
        }
        let batch = Arc::downgrade(&self.rich_batch);
        let (sender, receiver) = mpsc::unbounded();
        let _ = std::thread::Builder::new()
            .name("prev-markdown-rich".into())
            .spawn(move || {
                for key in pending {
                    if batch.strong_count() == 0 {
                        break;
                    }
                    let output = rich::render_rich(&key);
                    if sender.unbounded_send((key, output)).is_err() {
                        break;
                    }
                }
            });
        let generation = self.edit.load;
        Task::run(receiver, move |(key, output)| {
            Message::RichReady(generation, key, output)
        })
    }

    pub(super) fn missing_rich(&self, dark: bool) -> std::collections::HashSet<rich::RichKey> {
        let mut keys = Vec::new();
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        keys.into_iter()
            .filter(|key| !self.rich.contains_key(key))
            .collect()
    }

    // Synchronous callers (including an offscreen renderer without an
    // event loop) still need a complete output even on the first frame.
    pub(super) fn missing_rich_sync(&self, dark: bool) -> HashMap<rich::RichKey, rich::RichOutput> {
        rich::render_all(self.missing_rich(dark))
    }
}
