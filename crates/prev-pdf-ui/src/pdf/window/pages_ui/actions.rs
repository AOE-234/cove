use super::*;

impl PdfWindow {
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    pub(in crate::pdf::window) fn viewer_mut(&mut self) -> Option<&mut PdfViewer> {
        match &mut self.state {
            State::Ready(viewer) => Some(viewer),
            _ => None,
        }
    }

    /// Gives back tile memory over the window's share.
    pub fn fit_tile_memory(&mut self) {
        if let Some(viewer) = self.viewer_mut() {
            viewer.fit_tile_memory();
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.fit_tile_memory();
        }
    }

    pub fn viewer(&self) -> Option<&PdfViewer> {
        match &self.state {
            State::Ready(viewer) => Some(viewer),
            _ => None,
        }
    }

    pub fn is_locked(&self) -> bool {
        matches!(self.state, State::Locked { .. })
    }

    /// The size for pages made from images inserted at `gap`: that
    /// of the page before it, else the first, else Letter.
    fn image_page_size_at(&self, gap: Option<usize>) -> prev_pdf::geometry::Size {
        let Some(viewer) = self.viewer() else {
            return prev_pdf::geometry::Size::new(612.0, 792.0);
        };
        let at = gap.unwrap_or_else(|| viewer.insertion_point());
        let sizes = &viewer.info.page_sizes;
        sizes
            .get(at.saturating_sub(1))
            .or(sizes.first())
            .copied()
            .unwrap_or(prev_pdf::geometry::Size::new(612.0, 792.0))
    }

    pub(in crate::pdf::window) fn page_commands_wait(&self) -> bool {
        self.viewer().is_some_and(PdfViewer::page_change_pending)
    }

    pub(in crate::pdf::window) fn page_action(&mut self, action: PageAction) -> Task<Message> {
        self.page_action_at(action, None)
    }

    pub(in crate::pdf::window) fn page_action_at(
        &mut self,
        action: PageAction,
        page: Option<usize>,
    ) -> Task<Message> {
        let changes_pages = matches!(
            action,
            PageAction::Delete
                | PageAction::InsertBlank
                | PageAction::Paste
                | PageAction::Crop
                | PageAction::RotateLeft
                | PageAction::RotateRight
        );
        // Extracting a page also uses the worker's page numbering. Copy and
        // mutations must all wait for the window to receive the new page map.
        if self.page_commands_wait() {
            return Task::none();
        }
        // The page worker will rebuild annotation positions. Settle the
        // draft before sending an action that can replace that page map.
        let commit = if changes_pages
            || matches!(
                action,
                PageAction::InsertFile | PageAction::Redact | PageAction::Copy
            ) {
            self.commit_typing()
        } else {
            Task::none()
        };
        if matches!(
            action,
            PageAction::InsertFile
                | PageAction::Export
                | PageAction::ExportFlattened
                | PageAction::Redact
        ) {
            self.close_overflow();
        } else if self.overflow.is_none() {
            self.close_page_tools();
            self.menu = None;
        }
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        let task = match action {
            PageAction::RotateLeft => viewer.rotate_pages_at(-1, page),
            PageAction::RotateRight => viewer.rotate_pages_at(1, page),
            PageAction::Delete => viewer.remove_pages(),
            PageAction::InsertBlank => viewer.insert_blank_page(),
            PageAction::Crop => viewer.crop_to_area(),
            PageAction::SelectAll => {
                viewer.select_all_pages();
                self.pages_focus = true;
                self.search_focused = false;
                return commit;
            }
            PageAction::Paste => {
                let Some((bytes, _)) = clipboard() else {
                    self.notice = Some(crate::fl!("pages-no-copied"));
                    return commit;
                };
                let at = viewer.insertion_point();
                viewer.insert_document(at, bytes)
            }
            PageAction::Copy => {
                let pages = viewer.target_pages();
                let receiver = viewer.handle.extract(pages.clone());
                let count = pages.len();
                return Task::batch([
                    commit,
                    Task::perform(receiver, move |result| {
                        Message::PagesCopied(
                            count,
                            flatten(result).map_err(|error| error.describe()),
                        )
                    }),
                ]);
            }
            PageAction::InsertFile => {
                return Task::batch([
                    commit,
                    Task::perform(dialog::open_files(), Message::InsertChosen),
                ]);
            }
            PageAction::Export | PageAction::ExportFlattened => {
                let edits = viewer.edits_sent();
                self.export_dialog = Some(ExportDialog {
                    format: Format::Pdf,
                    dpi: 150.0,
                    quality: 92,
                    selected_only: action == PageAction::Export && viewer.selected_pages.len() > 1,
                    reduce: false,
                    flatten: action == PageAction::ExportFlattened,
                    encrypt: false,
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                });
                return if self.notes_current_at != Some(edits) {
                    Task::batch([commit, self.load_notes()])
                } else {
                    commit
                };
            }
            PageAction::Redact => {
                return Task::batch([commit, self.request_redact_confirm()]);
            }
        };
        Task::batch([commit, self.viewer_task(task)])
    }

    /// Runs a viewer task and handles the requests it left.
    pub(in crate::pdf::window) fn viewer_task(&mut self, task: Task<PdfMessage>) -> Task<Message> {
        let task = task.map(Message::Viewer);
        Task::batch([
            task,
            self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy: 0.0 }),
        ])
    }

    pub(in crate::pdf::window) fn pages_copied(
        &mut self,
        count: usize,
        result: Result<Vec<u8>, String>,
    ) {
        match result {
            Ok(bytes) => {
                if let Ok(mut clipboard) = CLIPBOARD.lock() {
                    *clipboard = Some((Arc::new(bytes), count));
                }
                // Pages are now the latest thing copied, ahead of any text
                // or image on the clipboard.
                if !prev_store::paths::ISOLATED_FOR_TESTS {
                    std::thread::spawn(crate::paste::mark_pages);
                }
                self.notice = Some(crate::fl!("pages-copied", count = count));
            }
            Err(error) => self.notice = Some(crate::fl!("pages-copy-failed", error = error)),
        }
    }

    /// Reads chosen PDFs, and images as pages of their own, to insert after
    /// the current selected pages without stealing a pending drop's marker.
    pub fn insert_files(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        let gap = self.viewer().map(PdfViewer::insertion_point);
        self.insert_files_at(paths, gap)
    }

    fn spawn_insert(
        &mut self,
        gap: Option<usize>,
        build: impl FnOnce(prev_pdf::geometry::Size) -> Result<Vec<Vec<u8>>, String> + Send + 'static,
    ) -> Task<Message> {
        let Some(map) = self.insertion_map() else {
            return Task::none();
        };
        let id = self.queue_pending_insert(map, gap);
        let size = self.image_page_size_at(gap);
        Task::perform(spawn(move || build(size)), move |result| {
            Message::InsertRead(
                id,
                result.unwrap_or_else(|_| Err(crate::fl!("pages-reading-stopped"))),
            )
        })
    }

    /// Reads dropped PDFs and images to insert at a dedicated `gap`.
    pub(in crate::pdf::window) fn insert_files_at(
        &mut self,
        paths: Vec<PathBuf>,
        gap: Option<usize>,
    ) -> Task<Message> {
        if paths.is_empty() {
            return Task::none();
        }
        self.spawn_insert(gap, move |size| {
            // Combine all inputs off-thread into ONE validated PDF so multi-file
            // insertion into an open PDF is all-or-nothing atomic (failing cleanly
            // if any selected file is missing, unreadable, or password-protected)
            // and reverts in a single ⌘Z Undo step.
            let combined = crate::pdf::combine::combine_paths(&paths, size)?;
            if !combined.skipped_locked.is_empty() {
                return Err(format!(
                    "{} is password-protected; unlock or remove it before inserting",
                    combined.skipped_locked.join(", ")
                ));
            }
            Ok(vec![combined.bytes])
        })
    }

    /// Inserts `images` as pages of their own at a dedicated `gap`.
    pub(in crate::pdf::window) fn insert_images_at(
        &mut self,
        images: Vec<prev_pdf::engine::Bitmap>,
        gap: Option<usize>,
    ) -> Task<Message> {
        self.spawn_insert(gap, move |size| {
            images.iter().map(|image| image_page(image, size)).collect()
        })
    }

    pub(in crate::pdf::window) fn queue_pending_insert(
        &mut self,
        base_map: u64,
        gap: Option<usize>,
    ) -> u64 {
        let id = self.next_insert_id;
        self.next_insert_id = self.next_insert_id.wrapping_add(1).max(1);
        self.insert_at = gap;
        self.pending_inserts.push(PendingInsert {
            id,
            base_map,
            gap,
            ready: None,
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
        if self.pending_inserts.is_empty() {
            self.insert_at = None;
        }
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
    pub(in crate::pdf::window) fn after_viewer_update(&mut self) -> Task<Message> {
        let Some((pending_change, new_count, new_map)) = self.viewer().map(|viewer| {
            (
                viewer.page_change_pending(),
                viewer.page_count(),
                viewer.page_map(),
            )
        }) else {
            return Task::none();
        };
        if pending_change {
            return Task::none();
        }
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
        }
        self.drain_pending_inserts()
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
            if self.pending_inserts.is_empty() {
                self.insert_at = None;
            }
            let result = pending.ready.expect("checked ready");
            let documents = match result {
                Ok(documents) => {
                    self.insert_failed = false;
                    documents
                }
                Err(error) => {
                    self.notice = Some(crate::fl!("pages-read-failed", error = error));
                    self.insert_failed = true;
                    continue;
                }
            };
            let commit = self.commit_typing();
            let (pages_before, at, base_map, task) = {
                let viewer = self.viewer_mut().unwrap();
                let pages_before = viewer.page_count();
                let at = pending
                    .gap
                    .map_or_else(|| viewer.insertion_point(), |gap| gap.min(pages_before));
                let base_map = viewer.page_map();
                let task = viewer.insert_documents(at, documents);
                (pages_before, at, base_map, task)
            };
            self.active_insert = Some(ActiveInsert {
                id: pending.id,
                gap: at,
                pages_before,
                base_map,
            });
            return Task::batch([commit, self.viewer_task(task)]);
        }
        Task::none()
    }

    /// The Pages menu's commands, used by the reading bar's Page tools row.
    pub(in crate::pdf::window) fn page_entries(
        &self,
        viewer: &PdfViewer,
    ) -> Vec<dropdown::Entry<Message>> {
        let count = viewer.target_pages().len();
        let item = |glyph: Icon, label: String, action: PageAction| {
            Entry::item(label, Message::PageAction(action)).icon(glyph)
        };
        let paste_label = match clipboard() {
            Some((_, pages)) => crate::fl!("pages-paste", count = pages),
            None => "Paste Pages".into(),
        };
        vec![
            item(
                Icon::RotateLeft,
                crate::fl!("menu-rotate-left"),
                PageAction::RotateLeft,
            ),
            item(
                Icon::RotateRight,
                crate::fl!("menu-rotate-right"),
                PageAction::RotateRight,
            ),
            item(
                Icon::NoteAdd,
                crate::fl!("pages-insert-blank"),
                PageAction::InsertBlank,
            ),
            item(
                Icon::FileOpen,
                crate::fl!("pages-insert-file"),
                PageAction::InsertFile,
            ),
            item(
                Icon::ContentCopy,
                crate::fl!("pages-copy", count = count),
                PageAction::Copy,
            ),
            item(Icon::ContentPaste, paste_label, PageAction::Paste),
            item(
                Icon::SelectAll,
                crate::fl!("pages-select-all"),
                PageAction::SelectAll,
            ),
            item(
                Icon::Delete,
                crate::fl!("pdf-context-delete-pages", count = count),
                PageAction::Delete,
            ),
            item(Icon::Crop, crate::fl!("pages-crop"), PageAction::Crop),
            Entry::item(
                "Recognize Text",
                Message::ReadingShortcut(crate::shortcuts::Action::RecognizeText),
            )
            .icon(Icon::TextFields),
            item(
                Icon::RemoveSelection,
                crate::fl!("pages-apply-redactions"),
                PageAction::Redact,
            ),
            item(
                Icon::FileExport,
                crate::fl!("pages-export-flattened"),
                PageAction::ExportFlattened,
            ),
        ]
    }

    /// Redaction marks waiting to be applied, counted with the notes list.
    pub(in crate::pdf::window) fn redaction_count(&self) -> usize {
        self.redaction_marks
    }

    /// Deletes stored versions for the current path and every earlier path
    /// whose version history failed to relocate on rename. Retains any path
    /// whose cleanup still fails and returns an honest warning if any failed.
    pub(in crate::pdf::window) fn forget_versions(&mut self) -> Option<String> {
        let Some(store) = prev_store::versions::VersionStore::default_location() else {
            if !self.unrelocated_version_paths.is_empty() {
                return Some(crate::fl!(
                    "pages-forget-versions-failed",
                    error = "version storage is unavailable"
                ));
            }
            return None;
        };
        let path = self.path.clone();
        let mut first_error = self.load_version_cleanup(&store, &path).err();
        let earlier = &self.unrelocated_version_paths;
        let mut own_remain = false;
        for location in std::iter::once(&path).chain(earlier.iter().filter(|old| **old != path)) {
            if let Err(error) = store.forget_after_rename(location, earlier) {
                own_remain |= *location == path;
                first_error.get_or_insert(error);
            }
        }
        if own_remain {
            // On record until they are gone, so Revert To never offers them.
            self.note_unrelocated_version_path(path.clone());
        }
        if first_error.is_some() {
            let _ = store.set_pending_cleanup(&path, &self.unrelocated_version_paths);
        } else {
            first_error = store.set_pending_cleanup(&path, &[]).err();
            if first_error.is_none() {
                self.unrelocated_version_paths.clear();
            }
        }
        first_error
            .map(|error| crate::fl!("pages-forget-versions-failed", error = error.to_string()))
    }

    pub(in crate::pdf::window) fn clear_redact_confirm(&mut self) {
        self.redact_confirm = None;
        self.redact_confirm_pending = None;
        self.redact_confirm_ticket = self.redact_confirm_ticket.wrapping_add(1);
    }

    pub fn cancel_redact_confirm(&mut self) -> bool {
        if self.redact_confirm.is_some() || self.redact_confirm_pending.is_some() {
            self.clear_redact_confirm();
            true
        } else {
            false
        }
    }

    pub(in crate::pdf::window) fn apply_confirmed_redactions(
        &mut self,
        ticket: u64,
    ) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        let Some((confirmed_ticket, count, confirmed_edits)) = self.redact_confirm else {
            // The confirmation was already cleared (e.g., by an invalidating
            // edit, Cancel or Escape); ignore any stale queued Apply click.
            return Task::none();
        };
        if confirmed_ticket != ticket || count == 0 {
            return Task::none();
        }
        self.clear_redact_confirm();
        if self.viewer().is_some_and(|viewer| {
            viewer.edits_sent() != confirmed_edits || viewer.has_edits_in_flight()
        }) {
            return self.request_redact_confirm();
        }
        self.apply_redactions()
    }

    pub(in crate::pdf::window) fn apply_redactions(&mut self) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        self.clear_redact_confirm();
        // The original must not survive as a version either.
        self.original_kept = true;
        self.redaction_version_warning = self.forget_versions();
        if let Some(warning) = &self.redaction_version_warning {
            self.notice = Some(warning.clone());
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        let task = viewer.apply_redactions();
        Task::batch([commit, self.viewer_task(task)])
    }

    fn set_redact_confirm(&mut self, ticket: u64, edits: u64) {
        let count = self.redaction_count();
        if count > 0 {
            self.redact_confirm = Some((ticket, count, edits));
        } else {
            self.redact_confirm = None;
            self.notice = Some(crate::fl!("pages-no-redactions"));
        }
    }

    pub(in crate::pdf::window) fn request_redact_confirm(&mut self) -> Task<Message> {
        // The ⋯ menu that offered it closes behind the question.
        self.close_overflow();
        if self.page_commands_wait() || self.rename_in_progress() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let (edits, cached_current, snapshot) = {
            let Some(viewer) = self.viewer() else {
                return commit;
            };
            let edits = viewer.edits_sent();
            let cached_current =
                !viewer.has_edits_in_flight() && self.notes_current_at == Some(edits);
            let snapshot = (!cached_current).then(|| viewer.handle.all_annotations());
            (edits, cached_current, snapshot)
        };
        self.clear_redact_confirm();
        let ticket = self.redact_confirm_ticket;
        if cached_current {
            self.set_redact_confirm(ticket, edits);
            return commit;
        }
        self.redact_confirm_pending = Some(ticket);
        let generation = self.viewer_generation;
        let snapshot = snapshot.expect("snapshot requested when annotations are not current");
        Task::batch([
            commit,
            Task::perform(snapshot, move |result| {
                Message::RedactCountLoaded(
                    ticket,
                    generation,
                    edits,
                    flatten(result).map_err(|error| error.describe()),
                )
            }),
        ])
    }

    pub(in crate::pdf::window) fn redact_count_loaded(
        &mut self,
        ticket: u64,
        generation: u64,
        edits: u64,
        result: Result<prev_pdf::worker::DocumentAnnotations, String>,
    ) -> Task<Message> {
        if self.redact_confirm_pending != Some(ticket)
            || ticket != self.redact_confirm_ticket
            || generation != self.viewer_generation
            || self.rename_in_progress()
            || self.page_commands_wait()
        {
            return Task::none();
        }
        self.redact_confirm_pending = None;
        match result {
            Ok(notes) => {
                if !self
                    .viewer()
                    .is_some_and(|viewer| viewer.edits_sent() == edits)
                {
                    return Task::none();
                }
                self.replace_notes(edits, notes);
                self.set_redact_confirm(ticket, edits);
            }
            Err(error) => {
                self.notice = Some(error);
            }
        }
        Task::none()
    }

    pub(in crate::pdf::window) fn redact_dialog<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some((ticket, count, _)) = self.redact_confirm else {
            return base;
        };
        component::dialog(
            base,
            Some(Icon::RemoveSelection),
            crate::fl!("pages-redact-title"),
            crate::fl!("pages-redact-body", count = count),
            vec![
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .on_press(Message::ConfirmRedactions(false))
                    .into(),
                ui::button(ButtonKind::Filled, crate::fl!("pages-redact-apply"))
                    .on_press(Message::ApplyConfirmedRedactions(ticket))
                    .into(),
            ],
        )
    }
}

/// A one-page PDF of `image` fitted on a page of `size`.
fn image_page(
    image: &prev_pdf::engine::Bitmap,
    size: prev_pdf::geometry::Size,
) -> Result<Vec<u8>, String> {
    prev_pdf::image_page_document(image, size).map_err(|error| error.describe())
}
