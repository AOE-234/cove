use super::*;

mod reload;

impl PdfWindow {
    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        Self::open_with_engine(path, engine())
    }

    fn open_with_engine(path: PathBuf, engine: Arc<dyn Engine>) -> (Self, Task<Message>) {
        let (handle, opened) = DocumentHandle::open(engine, path.clone());
        let window = Self::with_handle(path, handle);
        let task = Task::perform(opened, |result| {
            Message::Opened(flatten(result).map_err(|error| error.describe()))
        });
        (window, task)
    }

    pub(super) fn with_handle(path: PathBuf, handle: DocumentHandle) -> Self {
        Self {
            shell: Default::default(),
            lasting_notice: None,
            warned_missing_symbol: false,
            path,
            state: State::Opening(handle),
            sidebar: None,
            sidebar_width: SIDEBAR_WIDTH,
            results: results::Results::default(),
            canvas_id: Id::unique(),
            restore_place: None,
            pending_tool: None,
            fresh_paper: PaperMode::Original,
            fresh_layout: ViewMode::Continuous,
            sidebar_place: SidebarPlace::Clean,
            search_id: Id::unique(),
            search_focused: false,
            search_compact: false.into(),
            search_open: false.into(),
            tips_body_height: std::cell::Cell::default(),
            reading_bar: ReadingBarLayout::standard(),
            full_screen_bar: FullScreenBarLayout::standard(),
            customizing: None,
            markup_layout: Default::default(),
            markup_customizing: None,
            toolbar_favorites: Vec::new(),
            feedback_favorite: None,
            strip_laser_options: false,
            main_markup_anchor: false,
            markup_option_anchor: None,
            markup_option_in_more: false,
            markup_extras: Default::default(),
            sharpen: None,
            next_sharpening: None,
            scans: None,
            escape_handled: false,
            note_return_pointer: None,
            last_shape: super::super::markup::Shape::Rectangle,
            thumbnails_id: Id::unique(),
            thumbnails_view: (0.0, 600.0),
            page_input_id: Id::unique(),
            page_input: None,
            page_input_from: None,
            slideshow: None,
            device_scale: 1.0,
            tab_active: true,
            bookmarks: Default::default(),
            editing_bookmark: None,
            expanded_notes: Default::default(),
            note_filter: NoteFilter::All,
            note_filter_open: false,
            note_actions_open: false,
            bookmark_actions_open: false,
            note_color_strip: None,
            note_custom_picker: None,
            notes_current_at: None,
            redaction_marks: 0,
            note_folders: Vec::new(),
            editing_note_folder: None,
            note_folder_input_id: Id::unique(),
            note_drag: None,
            bookmark_input_id: Id::unique(),
            viewer_generation: 0,
            outline_loaded: false,
            outline_revision: 0,
            collapsed_outline: Default::default(),
            contents_fits: Default::default(),
            effects: Vec::new(),
            save_generation: 0,
            saved_generation: 0,
            edits_covered_by_save: 0,
            original_kept: false,
            revert: None,
            revert_to: None,
            unrelocated_version_paths: Vec::new(),
            pending_redaction_notice: None,
            last_known_stamp: None,
            saves_running: 0,
            exports_running: 0,
            printing: Default::default(),
            save_failed: false,
            insert_failed: false,
            unsaved_prompt: false,
            discarded: false,
            markup_bar: false,
            tab_row: std::cell::Cell::new(false),
            menu: None,
            page_tools_pinned: false,
            pairing: Pairing::default(),
            name_popover_id: Id::unique(),
            name_popover: None,
            expanded_bar_shown: std::cell::Cell::new(false),
            more_tools: Default::default(),
            rename_waits: 0,
            signatures: Vec::new(),
            signature_dialog: None,
            notes: Vec::new(),
            pending_note_colors: 0,
            note_color_ticket: 0,
            latest_note_color: std::collections::HashMap::new(),
            pending_save_after_note_colors: false,
            leaving: Vec::new(),
            late: None,
            closes_without: false,
            text_editor_id: Id::unique(),
            note_title_id: Id::unique(),
            field_input_id: Id::unique(),
            modifiers: Modifiers::default(),
            thumbnail_drag: None,
            thumbnail_pointer: None,
            thumbnail_viewport_pointer: None,
            pages_focus: false,
            export_dialog: None,
            redact_confirm: None,
            redact_confirm_pending: None,
            redact_confirm_ticket: 0,
            pointer_over_sidebar: None,
            pointer_inside: true,
            inspector: None,
            inspector_width: component::SIDE_SHEET_RESIZE,
            image_mode: false,
            markup_tools: prev_store::settings::MarkupTools::default(),
            color_prefs: ColorPrefs::default(),
            color_picker: None,
            start_view: None,
            canvas_bounds: std::cell::Cell::default(),
            thumbnails_bounds: std::cell::Cell::default(),
            outgoing_pages: Default::default(),
            pages_leaving: 0,
            drag_started: false,
            drag_ticket: 0,
            next_insert_id: 1,
            pending_inserts: Vec::new(),
            active_insert: None,
            drop_hover: None,
            thumb_rows: None,
            thumb_drag_y: None,
            thumb_scroll_target: None,
            thumb_scroll_hold: None,
            drag_prev_sidebar: None,
            canvas_drop_hover: None,
            add_drop_card_bounds: std::cell::Cell::default(),
            open_drop_card_bounds: std::cell::Cell::default(),
            drop_cards: None,
            drop_refused: None,
            drop_pointer: None,
            drop_unchosen: false,
            drop_settle: 0.0,
            drop_fade_in: None,
            drop_leaving: None,
            drop_cards_aside: std::cell::Cell::new(false),
            live_text_enabled: crate::pdf::ocr::BY_ITSELF,
            selection_pill_enabled: true,
            pill_dismissed: false,
            menu_request: 0,
            context: None,
            pill_copied: false,
            pill_copy_ticket: 0,
            live_reload_generation: 0,
            live_reload_pending: None,
            live_reload_refused: None,
            live_reload_told: None,
            peer_blocks_reload: false,
            peer_saving: false,
            reloaded_from: None,
            split_viewer: None,
            copy_from_split: false,
            split_canvas_id: Id::unique(),
            split_canvas_bounds: std::cell::Cell::default(),
            width_margins: Default::default(),
        }
    }

    pub fn open_image_markup(
        path: PathBuf,
        screen: Option<prev_pdf::mupdf_engine::ScreenColours>,
    ) -> (Self, Task<Message>) {
        let engine = prev_pdf::mupdf_engine::PhotoEngine(screen);
        let (mut window, task) = Self::open_with_engine(path, Arc::new(engine));
        window.image_mode = true;
        window.markup_bar = true;
        (window, task)
    }

    pub(super) fn handle_file_changed_on_disk(&mut self) -> Task<Message> {
        if self.image_mode || self.saves_running > 0 || self.live_reload_deferred_by_operation() {
            return Task::none();
        }
        if self.rename_in_progress() {
            return Task::none();
        }
        let disk_stamp = file_stamp_on_disk(&self.path);
        if disk_stamp.is_none()
            || disk_stamp == self.last_known_stamp
            || disk_stamp == self.live_reload_refused
        {
            return Task::none();
        }
        if self.has_pending_edits_for_live_reload()
            || self.peer_blocks_reload && self.has_sibling_tabs()
        {
            self.tell_changed_on_disk(disk_stamp);
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let place = LiveReloadPlace {
            at: viewer.live_place(),
            reverted: false,
            file: disk_stamp,
        };
        self.live_reload_generation = self.live_reload_generation.wrapping_add(1);
        let generation = self.live_reload_generation;
        let (handle, opened) = DocumentHandle::open(engine(), self.path.clone());
        self.live_reload_pending = Some((generation, handle, place));
        Task::perform(opened, move |result| {
            Message::LiveReloadOpened(
                generation,
                flatten(result).map_err(|error| error.describe()),
            )
        })
    }

    /// Says once for each change of the file that it waits for the edits here.
    /// The file is looked at twice a second, and what the notice covers may
    /// say that nothing can be saved.
    fn tell_changed_on_disk(&mut self, file: Option<FileStamp>) {
        if self.live_reload_told != file {
            self.live_reload_told = file;
            self.notice = Some(crate::fl!("pdf-live-reload-dirty"));
        }
    }

    pub(super) fn finish_live_reload(
        &mut self,
        generation: u64,
        result: Result<Opened, String>,
    ) -> Task<Message> {
        let Some((pending_gen, handle, place)) = self.live_reload_pending.take() else {
            return Task::none();
        };
        if pending_gen != generation || generation != self.live_reload_generation {
            return Task::none();
        }
        if self.saves_running > 0 || self.live_reload_deferred_by_operation() {
            return Task::none();
        }
        if self.rename_in_progress() {
            return Task::none();
        }
        if self.has_pending_edits_for_live_reload()
            || self.peer_blocks_reload && self.has_sibling_tabs()
        {
            self.tell_changed_on_disk(place.file);
            return Task::none();
        }
        if place.reverted && matches!(result, Ok(Opened::NeedsPassword)) {
            self.lock_reverted(handle);
            return Task::none();
        }
        // Keep the current valid document on screen if the external writer
        // was mid-write or produced an unreadable file.
        let info = match result {
            Ok(Opened::Ready(info)) if !info.repaired && !info.page_sizes.is_empty() => info,
            _ => {
                self.live_reload_refused = place.file;
                return Task::none();
            }
        };
        self.live_reload_refused = None;
        self.live_reload_told = None;
        if self.has_sibling_tabs() {
            self.reloaded_from = self.document().cloned();
        }
        self.last_known_stamp = handle.last_stamp();
        let dirty_notice = crate::fl!("pdf-live-reload-dirty");
        if self.notice.as_deref() == Some(dirty_notice.as_str()) {
            self.notice = None;
        }
        self.forget_shown_document();
        let viewer_generation = self.viewer_generation;
        let sent_before = self.viewer().map_or(0, PdfViewer::edits_sent);
        self.bookmarks
            .borrow_mut()
            .rows
            .retain(|b| b.page < info.page_sizes.len());
        let outline = handle.outline();
        let pool = render_pool();
        let paper = self.viewer().map(PdfViewer::paper_mode).unwrap_or_default();
        let mut viewer = PdfViewer::new(handle.clone(), info.clone(), Arc::clone(&pool));
        if let Some(shown) = self.viewer() {
            viewer.edit.tool = shown.edit.tool;
            viewer.reading_pointer.set(shown.reading_pointer.get());
        }
        viewer.edit.history.number_edits_after(sent_before);
        viewer.init_paper_mode(paper);
        viewer.placement = Placement::reading(self.width_margins);
        viewer.edit.image_mode = self.image_mode;
        viewer.edit.set_tools(self.markup_tools);
        viewer.live_text_enabled = self.live_text_enabled;
        viewer.set_tab_active(self.tab_active);
        viewer.device_scale = self.device_scale;
        let restore_primary = viewer.restore_live_place(place.at);
        let primary_requests = viewer.take_requests();
        viewer.set_locks(self.reading.locks);
        self.state = State::Ready(Box::new(viewer));
        let primary_scrolls: Vec<Task<Message>> = primary_requests
            .into_iter()
            .map(|req| self.perform_request(req))
            .collect();

        let split_at = self.split_viewer.as_ref().map(|split| split.live_place());
        let split_task = if let Some(split_at) = split_at {
            let mut split = PdfViewer::new(handle, info, pool);
            split.init_paper_mode(paper);
            split.placement = Placement::reading(self.width_margins);
            split.read_only = true;
            split.live_text_enabled = self.live_text_enabled;
            split.set_tab_active(self.tab_active);
            split.device_scale = self.device_scale;
            let restore_split = split.restore_live_place(split_at);
            let split_requests = split.take_requests();
            split.set_locks(self.reading.locks);
            self.split_viewer = Some(Box::new(split));
            let split_scrolls: Vec<Task<Message>> = split_requests
                .into_iter()
                .map(|req| self.perform_split_request(req))
                .collect();
            Task::batch(
                std::iter::once(restore_split.map(Message::SplitViewer)).chain(split_scrolls),
            )
        } else {
            if !self.pairing.paired {
                self.reading.linked = Default::default();
                self.reading.pane = Default::default();
            }
            Task::none()
        };

        let outline = Task::perform(outline, move |result| {
            Message::OutlineLoaded(viewer_generation, 0, flatten(result).unwrap_or_default())
        });
        let (offset, height) = self.thumbnails_view;
        Task::batch(
            [
                restore_primary.map(Message::Viewer),
                split_task,
                outline,
                self.thumbnails_for(offset, height),
                self.load_notes(),
                self.reload_inspector(),
            ]
            .into_iter()
            .chain(primary_scrolls),
        )
    }

    pub(super) fn ready(&mut self, info: DocumentInfo) -> Task<Message> {
        self.ready_in_tab(info, None)
    }

    pub(super) fn ready_in_tab(
        &mut self,
        info: DocumentInfo,
        owner: Option<&PdfViewer>,
    ) -> Task<Message> {
        let handle = match &self.state {
            State::Opening(handle) | State::Locked { handle, .. } => handle.clone(),
            _ => return Task::none(),
        };
        self.last_known_stamp = handle.last_stamp();
        if info.page_sizes.is_empty() {
            self.fail(crate::fl!("pdf-no-pages"));
            return Task::none();
        }
        if info.repaired {
            self.notice = Some(crate::fl!("pdf-repaired-copy"));
        }
        if owner.is_none() {
            self.bookmarks = Default::default();
            if let Some(store) = bookmarks::default_path() {
                match BookmarkStore::read_for_update(&store) {
                    Ok(store) => self.show_bookmarks(&store, info.page_sizes.len()),
                    Err(error) => {
                        self.bookmarks.borrow_mut().unread = true;
                        self.notice.get_or_insert_with(|| {
                            crate::fl!("pdf-bookmarks-read-failed", error = error.to_string())
                        });
                    }
                }
            }
        }
        if let Some(store) = prev_store::versions::VersionStore::default_location()
            && let Err(error) = self.load_version_cleanup(&store, &self.path.clone())
        {
            self.notice = Some(crate::fl!(
                "pages-forget-versions-failed",
                error = error.to_string()
            ));
        }
        self.forget_shown_document();
        let viewer_generation = self.viewer_generation;
        let outline = handle.outline();
        let mut viewer = PdfViewer::new(handle, info, render_pool());
        match owner {
            Some(owner) => viewer.share_document(owner),
            None => {
                let history = &viewer.edit.history;
                history.number_edits_after(self.edits_covered_by_save);
            }
        }
        let page_map = viewer.page_map();
        let restored_sidebar = self
            .restore_place
            .as_ref()
            .and_then(|place| saved_to_sidebar(place.sidebar));
        viewer.place_to_restore = self.restore_place.take();
        if !self.image_mode && self.sidebar.is_none() {
            self.sidebar = restored_sidebar;
            if self.sidebar == Some(Sidebar::Notes) {
                self.reload_note_folders();
            }
        }
        viewer.placement = Placement::reading(self.width_margins);
        viewer.edit.image_mode = self.image_mode;
        if owner.is_none() && !self.image_mode {
            viewer.init_paper_mode(self.fresh_paper);
            if viewer.place_to_restore.is_none() {
                viewer.start_in(self.fresh_layout);
            }
        }
        viewer.edit.set_tools(self.markup_tools);
        viewer.live_text_enabled = self.live_text_enabled;
        viewer.set_tab_active(self.tab_active);
        viewer.set_locks(self.reading.locks);
        self.state = State::Ready(Box::new(viewer));
        let outline = Task::perform(outline, move |result| {
            Message::OutlineLoaded(
                viewer_generation,
                page_map,
                flatten(result).unwrap_or_default(),
            )
        });
        let scale = self.device_scale;
        let image = if self.image_mode {
            if let State::Ready(viewer) = &mut self.state {
                viewer.placement = Placement::Centered;
            }
            let task = Task::batch([
                self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            ]);
            if let State::Ready(viewer) = &mut self.state {
                viewer.pending_view = self.start_view.take();
            }
            task
        } else {
            Task::none()
        };
        let load_notes = if self.sidebar == Some(Sidebar::Notes) {
            self.load_notes()
        } else {
            Task::none()
        };
        Task::batch([
            self.viewer_update(PdfMessage::DeviceScale(scale)),
            self.thumbnails_for(0.0, 1000.0),
            load_notes,
            outline,
            image,
            self.pending_tool
                .take()
                .map_or_else(Task::none, |tool| self.carry_tool(tool)),
        ])
    }

    pub(super) fn thumbnails_for(&mut self, offset: f32, height: f32) -> Task<Message> {
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let width = self.thumbnail_width();
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        let sizes = &viewer.info.page_sizes;
        let mut y = 0.0;
        let mut pages = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            let item_height = thumbnail_height(size, width) + THUMBNAIL_SPACING;
            if y + item_height >= offset - 200.0 && y <= offset + height + 200.0 {
                pages.push(index);
            }
            y += item_height;
            if y > offset + height + 200.0 {
                break;
            }
        }
        viewer.request_thumbnails(pages).map(Message::Viewer)
    }
}
