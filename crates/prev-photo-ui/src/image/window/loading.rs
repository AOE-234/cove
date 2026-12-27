use super::*;

fn queue_reduced(
    index: usize,
    load: u64,
    shown: &mut Shown,
    copy: Option<(u32, Handle)>,
) -> Task<Message> {
    let Some((level, handle)) = copy else {
        return Task::none();
    };
    shown.reduced = Some((level, handle.clone()));
    shown.levels_pending.insert(level);
    allocate(handle, move |allocation| {
        Message::LevelAllocated(index, load, 0, level, allocation)
    })
}

impl ImageWindow {
    /// The notices showing: the window's, then its current markup's.
    pub fn notices(&self) -> Vec<&str> {
        self.notice_iter().collect()
    }

    pub fn notice_iter(&self) -> impl Iterator<Item = &str> {
        let markup = self.markup().and_then(|markup| markup.window.notice());
        self.notice.as_deref().into_iter().chain(markup)
    }

    /// Clears the window's or its markup's notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        self.shell.dismiss_notice(text);
        for markup in self
            .items
            .iter_mut()
            .filter_map(|item| item.markup.as_mut())
        {
            markup.window.dismiss_notice(text);
        }
    }

    pub fn open(files: Vec<(PathBuf, Source)>) -> (Self, Task<Message>) {
        let sidebar = files.len() > 1;
        let order = (0..files.len()).collect();
        let items = files
            .into_iter()
            .map(|(path, source)| Item::new(path, source))
            .collect();
        let mut window = Self {
            shell: Default::default(),
            items,
            shared_files: Default::default(),
            first_visit: None,
            order,
            current: 0,
            sidebar,
            pointer_inside: true,
            fit: Fit::Fit,
            view: (0.0, 0.0, 900.0, 700.0),
            device_scale: 1.0,
            canvas_id: Id::unique(),
            sidebar_id: Id::unique(),
            frame: 0,
            next_frame: None,
            panel: None,
            panel_width: component::SIDE_SHEET_RESIZE,
            selecting: false,
            cropping: false,
            chrome: chrome::State::default(),
            selection: None,
            color: ColorAdjust::default(),
            size_input: (String::new(), String::new()),
            keep_proportions: true,
            inspector: None,
            pending_export: None,
            export_choice: None,
            close_prompt: false,
            closing: false,
            saves_running: Vec::new(),
            pending_edits: Vec::new(),
            metadata_running: 0,
            restoring: None,
            save_failed_notice: None,
            flushing: false,
            unsaved_prompt: false,
            discarded: false,
            sidebar_press: None,
            drag_started: false,
            pointer_over_sidebar: false,
            folder_browsing: false,
            folder_discovery: 0,
            travel_dir: 1,
            fitted_loading: HashSet::new(),
            thumbnail_loading: HashMap::new(),
            filmstrip_rows: Default::default(),
            thumbnail_used: HashMap::new(),
            prefetch_limited: false,
            resume_detail: false,
            last_shown: None,
            color_prefs: pdf_window::ColorPrefs::default(),
            markup_tools: prev_store::settings::MarkupTools::default(),
            pending_scroll_to: None,
            forgotten_view_size: None,
            zoom_anchor: None,
            #[cfg(test)]
            last_trashed_path: None,
            split_pane: None,
            split_bounds: std::cell::Cell::default(),
            live_reload_generation: 0,
            live_reload_in_flight: false,
            export_picker_open: 0,
            exports_running: 0,
            select_after_save: None,
        };
        let task = window.load_next();
        (window, task)
    }

    /// Asynchronously discovers sibling images in the opened photo's folder
    /// without delaying first paint. Only called for single-photo opens.
    pub fn discover_folder(&mut self) -> Task<Message> {
        if self.items.len() != 1 {
            return Task::none();
        }
        self.folder_discovery = self.folder_discovery.wrapping_add(1).max(1);
        let generation = self.folder_discovery;
        let path = self.items[0].path.clone();
        let source = self.items[0].source;
        Task::perform(
            spawn(move || folder::discover_siblings(&path, source)),
            move |result| Message::FolderDiscovered(generation, result.ok().flatten()),
        )
    }

    /// A single-photo open can browse again even if the listing is still
    /// pending, or this directory had no other photos at the time.
    pub fn folder_discovery_requested(&self) -> bool {
        self.folder_discovery != 0
    }

    /// Whether this window is browsing a folder discovered from a single open.
    pub fn folder_browsing(&self) -> bool {
        self.folder_browsing
    }

    pub fn split_view_active(&self) -> bool {
        self.split_pane.is_some()
    }

    pub fn laser_active(&self) -> bool {
        self.laser.active
    }

    /// True while a modal sheet, export dialog, or popover owns pointer input
    /// and the top bar must not initiate window moves.
    pub fn blocks_title_bar_drag(&self) -> bool {
        self.blocks_split_command(false)
    }

    /// A choice in the open Split View group may adjust its own panes.
    /// Every other sheet, prompt and menu still blocks the change.
    pub fn blocks_split_command(&self, from_split: bool) -> bool {
        if self.reading.split_options && !from_split {
            return true;
        }
        self.unsaved_prompt
            || self.close_prompt
            || self.export_dialog_open()
            || self.pending_export.is_some()
            || self.export_picker_open > 0
            || (self.overflow
                && !(from_split
                    && self.reading.open_panel()
                        == Some(crate::ui::reading::controls::Panel::Split)))
            || self.laser.options_open
            || self.chrome.name.is_some()
            || self.chrome.rename_target.is_some()
            || self.reverting()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self
                .markup()
                .is_some_and(|m| m.window.blocks_title_bar_drag())
    }

    /// A live reload must preserve edits, saves and open dialogs.
    pub(in super::super) fn can_live_reload_current(&self) -> bool {
        let index = self.current;
        let Some(item) = self.items.get(index) else {
            return false;
        };
        if !self.item_decoded(index)
            || self.item_is_early_preview(index)
            || self.turned_svg(index)
            || self.item_is_marked(index)
            || self.saves_running.iter().any(|&(i, ..)| i == index)
            || self.pending_edits.iter().any(|(i, _, _)| *i == index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || item.save_failed
            || self.has_unsaved_metadata()
            || self.metadata_running > 0
            || self.cropping
            || self.export_dialog_open()
            || self.export_picker_open > 0
            || self.exports_running > 0
            || self.pending_export.is_some()
            || self.chrome.name.is_some()
            || self.reverting()
            || self.close_prompt
            || self.unsaved_prompt
        {
            return false;
        }
        if let ItemState::Loaded(shown) = &item.state
            && let Some(editor) = shown.editor.as_ref()
            && !editor.is_saved()
        {
            return false;
        }
        true
    }

    pub fn watched_file(&self) -> Option<(PathBuf, Option<prev_store::atomic::FileIdentity>)> {
        let item = self.items.get(self.current)?;
        Some((item.path.clone(), item.known_revision.as_ref()?.snapshot()))
    }

    pub(super) fn check_disk_change(&mut self) -> Task<Message> {
        if self.live_reload_in_flight || !self.can_live_reload_current() {
            return Task::none();
        }
        let index = self.current;
        let item = &self.items[index];
        let changed = item
            .known_revision
            .as_ref()
            .is_some_and(|rev| !rev.matches(&item.path));
        if !changed || !item.path.is_file() {
            return Task::none();
        }
        self.live_reload_generation = self.live_reload_generation.wrapping_add(1).max(1);
        let generation = self.live_reload_generation;
        self.live_reload_in_flight = true;
        let (path, source) = (item.path.clone(), item.source);
        Task::perform(spawn(move || load(&path, source)), move |result| {
            Message::LiveReloaded(
                index,
                generation,
                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
            )
        })
    }

    pub(super) fn finish_live_reload(
        &mut self,
        index: usize,
        generation: u64,
        result: Result<LoadedImage, String>,
    ) -> Task<Message> {
        if generation != self.live_reload_generation {
            return Task::none();
        }
        self.live_reload_in_flight = false;
        if index != self.current || !self.can_live_reload_current() {
            return Task::none();
        }
        let Ok(mut image) = result else {
            return Task::none();
        };
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        item.thumbnail = Some(image.thumbnail.clone());
        item.thumbnail_early = false;
        item.size = Some((image.width, image.height));
        item.known_revision = image.revision.clone();
        let load_id = next_load();
        item.load = load_id;
        item.fitted = None;
        item.fitted_failed = None;
        self.last_shown = None;
        // These describe the file as it was.
        self.selection = None;
        self.inspector = None;
        self.color = ColorAdjust::default();
        let copy = image.reduced.take();
        let mut shown = Box::new(Shown::new(image));
        let reduced = queue_reduced(index, load_id, &mut shown, copy);
        item.state = ItemState::Loaded(shown);
        item.early = None;
        self.frame = 0;
        self.next_frame = None;
        Task::batch([
            reduced,
            self.schedule(),
            self.restart_animation(),
            self.refresh_inspector(),
        ])
    }

    pub(super) fn on_loaded(
        &mut self,
        index: usize,
        load: u64,
        result: Result<LoadedImage, String>,
    ) -> Task<Message> {
        let has_pending_edit = self
            .pending_edits
            .iter()
            .any(|(target, _, _)| *target == index);
        let near = has_pending_edit
            || self
                .photo_position_of(index)
                .is_some_and(|position| position.abs_diff(self.photo_position()) <= KEEP_AROUND);
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        if item.load != load || (item.awaiting_restore && !matches!(item.state, ItemState::Loading))
        {
            return Task::none();
        }
        let mut reduced = Task::none();
        let state = match result {
            Ok(mut image) => {
                if index != self.current {
                    image.opening_svg = None;
                }
                item.awaiting_restore = false;
                item.reloading_after_revert = false;
                item.thumbnail = Some(image.thumbnail.clone());
                item.thumbnail_early = false;
                item.size = Some((image.width, image.height));
                item.known_revision = image.revision.clone();
                if near {
                    let copy = image.reduced.take();
                    let mut shown = Box::new(Shown::new(image));
                    shown.stepping = index == self.current && self.last_shown.is_some();
                    // Bridge only with a confirmed copy of this same load.
                    // As with a fitted neighbor, the first precise upload
                    // replaces it without changing editing or export pixels.
                    if shown.stepping
                        && copy.is_some()
                        && item.fitted.as_ref().is_none_or(|f| f.allocation.is_none())
                        && let Some(early) = item.early.take()
                        && let Some(allocation) = early.allocation
                    {
                        item.fitted = Some(Fitted {
                            target_px: allocation.size().width.max(allocation.size().height),
                            handle: early.handle,
                            allocation: Some(allocation),
                            revision: shown.image.revision.clone(),
                        });
                    }
                    reduced = queue_reduced(index, load, &mut shown, copy);
                    ItemState::Loaded(shown)
                } else {
                    ItemState::Waiting
                }
            }
            Err(error) => {
                // A thumbnail from the photo engine is not kept for
                // a file prev cannot open.
                if item.thumbnail_early {
                    item.thumbnail = None;
                    item.size = None;
                    item.thumbnail_early = false;
                }
                item.failed(error)
            }
        };
        let item = &mut self.items[index];
        item.state = state;
        item.early = None;
        let mut pending_tasks = Vec::new();
        if has_pending_edit {
            let mut queued = Vec::new();
            self.pending_edits.retain(|entry| {
                if entry.0 == index {
                    queued.push((entry.1, entry.2.clone()));
                    false
                } else {
                    true
                }
            });
            if let Some(shown) = self.item_shown(index) {
                // Never relabel stale pixels with a newer file's revision.
                let decoded = shown.image.session_identity();
                for (edit, expected) in queued {
                    let path = &self.items[index].path;
                    if decoded.as_ref() != Some(&expected) || expected.require_at(path).is_err() {
                        self.photo_changed(index);
                        continue;
                    }
                    pending_tasks.push(self.edit_at(index, edit));
                }
            } else {
                self.items[index].save_failed = true;
            }
            if self.pending_edits.is_empty() && self.unsaved().next().is_none() {
                self.flushing = false;
            }
        }
        let frames = if index == self.current {
            self.last_shown = None;
            if let Some(dnd::OnOpen::Carry(tool)) = self.items[index].on_open {
                self.items[index].on_open = None;
                if self.decoded() {
                    pending_tasks.push(self.carry_tool(tool));
                }
            }
            self.restart_animation()
        } else {
            Task::none()
        };
        Task::batch(
            [reduced, self.schedule(), self.load_next(), frames]
                .into_iter()
                .chain(pending_tasks),
        )
    }

    pub(super) fn on_folder_discovered(
        &mut self,
        generation: u64,
        siblings: Option<Vec<(PathBuf, Source)>>,
    ) -> Task<Message> {
        if generation != self.folder_discovery || self.items.len() != 1 {
            return Task::none();
        }
        let Some(siblings) = siblings else {
            return Task::none();
        };
        let current_path = self.items[self.current].path.clone();
        let current_pos = siblings
            .iter()
            .position(|(p, _)| *p == current_path)
            .or_else(|| {
                let canon = std::fs::canonicalize(&current_path).ok()?;
                siblings
                    .iter()
                    .position(|(p, _)| std::fs::canonicalize(p).ok().as_ref() == Some(&canon))
            });
        let Some(current_pos) = current_pos else {
            return Task::none();
        };
        let mut new_order = Vec::with_capacity(siblings.len());
        for (pos, (path, source)) in siblings.into_iter().enumerate() {
            if pos == current_pos {
                new_order.push(self.current);
            } else {
                let idx = self.items.len();
                self.items.push(Item::discovered(path, source));
                new_order.push(idx);
            }
        }
        self.order = new_order;
        self.folder_browsing = true;
        self.load_next()
    }

    pub(super) fn on_fitted_ready(
        &mut self,
        index: usize,
        load: u64,
        target_px: u32,
        payload: Option<FittedPayload>,
    ) -> Task<Message> {
        self.fitted_loading.remove(&index);
        let payload = payload.filter(|_| {
            self.items
                .get(index)
                .is_some_and(|item| !item.awaiting_restore)
        });
        let Some(payload) = payload else {
            if let Some(item) = self.items.get_mut(index)
                && item.load == load
            {
                item.fitted_failed = Some((
                    load,
                    prev_store::atomic::FileIdentity::of_path(&item.path).ok(),
                ));
            }
            return self.load_next();
        };
        let still_near = index == self.current || self.fitted_neighbors().contains(&index);
        let Some(item) = self.items.get_mut(index) else {
            return self.load_next();
        };
        if !still_near
            || item.load != load
            || matches!(item.state, ItemState::Loaded(ref s) if s.editor.is_some())
            || markup::keeps(item)
        {
            return self.load_next();
        }
        if item.size.is_none() {
            item.size = Some(payload.size);
        }
        if item.thumbnail.is_none()
            && let Some(thumb) = payload.thumbnail
        {
            item.thumbnail = Some(thumb);
            item.thumbnail_early = true;
            item.early_tried = true;
        }
        let handle = payload.handle;
        item.fitted = Some(Fitted {
            handle: handle.clone(),
            allocation: None,
            target_px,
            revision: payload.revision,
        });
        let upload = allocate(handle, move |allocation| {
            Message::FittedAllocated(index, load, target_px, allocation)
        });
        Task::batch([upload, self.load_next()])
    }

    pub(super) fn on_level_ready(
        &mut self,
        index: usize,
        load: u64,
        generation: u64,
        level: u32,
        handle: Option<Handle>,
    ) -> Task<Message> {
        if !self.is_current_version(index, load, generation) {
            return Task::none();
        }
        match handle {
            Some(handle) => {
                let fallback = handle.clone();
                allocate(handle, move |allocation| match allocation {
                    Some(_) => Message::LevelAllocated(index, load, generation, level, allocation),
                    None => Message::LevelRefused(index, load, generation, level, fallback.clone()),
                })
            }
            None => self.update(Message::LevelAllocated(
                index, load, generation, level, None,
            )),
        }
    }
}

#[cfg(test)]
mod export_block_tests {
    use super::*;

    #[test]
    fn cancelling_export_stops_blocking_title_bar_split_and_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([20, 40, 60, 255]))
            .save(&path)
            .unwrap();
        let source = Source::Raster(prev_image::ImageFormat::Png);
        let (mut win, _) = ImageWindow::open(vec![(path.clone(), source)]);
        let _ = win.update(Message::Loaded(0, win.items[0].load, load(&path, source)));

        assert!(!win.blocks_title_bar_drag());
        assert!(!win.blocks_split_command(false));
        assert!(!win.blocks_shortcut_input());

        let _ = win.update(Message::Export);
        assert!(win.blocks_title_bar_drag());
        assert!(win.blocks_split_command(false));
        assert!(win.blocks_shortcut_input());

        let _ = win.update(Message::ExportCancel);
        assert!(!win.blocks_title_bar_drag());
        assert!(!win.blocks_split_command(false));
        assert!(!win.blocks_shortcut_input());

        let _ = win.update(Message::Export);
        let _ = win.update(Message::ExportChoose);
        assert!(win.blocks_title_bar_drag());
        assert!(win.blocks_split_command(false));
        assert!(win.blocks_shortcut_input());

        let load_id = win.items[0].load;
        let _ = win.update(Message::ExportTargetFor(0, load_id, Ok(None)));
        assert!(!win.blocks_title_bar_drag());
        assert!(!win.blocks_split_command(false));
        assert!(!win.blocks_shortcut_input());
    }
}
