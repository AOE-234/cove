use super::*;

impl Prev {
    pub(super) fn on_open_finder_in_new_window(&mut self) -> Task<Message> {
        let doc = self
            .focused
            .filter(|id| self.windows.contains_key(id))
            .and_then(|id| self.active(id))
            .unwrap_or(DocId(0));
        Task::perform(dialog::open_files(), move |result| {
            Message::DialogFinished(OpenFrom::NewWindow, doc, result)
        })
    }

    pub(super) fn on_recent_files_read(
        &mut self,
        read: u64,
        found: Option<Vec<(PathBuf, std::fs::Metadata)>>,
    ) -> Task<Message> {
        self.recent_slow = false;
        let again = std::mem::take(&mut self.recent_again);
        let listed = match found {
            Some(files) if read == self.recent_reads => self.set_recent_files(files),
            _ => Task::none(),
        };
        let more = if again {
            self.refresh_recent_files()
        } else {
            Task::none()
        };
        Task::batch([listed, more])
    }

    pub(super) fn on_customize_share(&mut self) -> Task<Message> {
        let Some(window) = self.focused else {
            return Task::none();
        };
        self.refresh_share_customizer_entries();
        if let Some(w) = self.windows.get_mut(&window) {
            w.share_customizer_open = true;
        }
        Task::none()
    }

    pub(super) fn on_close_share_customizer(&mut self, id: window::Id) -> Task<Message> {
        #[cfg(headless)]
        {
            self.share_drag = None;
        }
        if let Some(w) = self.windows.get_mut(&id) {
            w.share_customizer_open = false;
        }
        Task::none()
    }

    pub(super) fn on_toggle_share_entry(
        &mut self,
        entry_id: String,
        enabled: bool,
    ) -> Task<Message> {
        if enabled {
            self.settings.share_hidden.retain(|id| id != &entry_id);
        } else if !self.settings.share_hidden.contains(&entry_id) {
            self.settings.share_hidden.push(entry_id);
        }
        self.save_settings();
        Task::none()
    }

    pub(super) fn on_move_share_entry(&mut self, entry_id: String, delta: i8) -> Task<Message> {
        if self.share_customizer_entries.is_empty() {
            self.refresh_share_customizer_entries();
        }
        if let Some(pos) = self
            .share_customizer_entries
            .iter()
            .position(|e| e.id == entry_id)
        {
            let target = (pos as isize + delta as isize).clamp(
                0,
                self.share_customizer_entries.len().saturating_sub(1) as isize,
            ) as usize;
            if target != pos {
                let item = self.share_customizer_entries.remove(pos);
                self.share_customizer_entries.insert(target, item);
                self.settings.share_order = self
                    .share_customizer_entries
                    .iter()
                    .map(|e| e.id.clone())
                    .collect();
                self.save_settings();
            }
        }
        Task::none()
    }

    pub(super) fn on_reorder_share(&mut self, from: usize, to: usize) -> Task<Message> {
        if self.share_customizer_entries.is_empty() {
            self.refresh_share_customizer_entries();
        }
        let len = self.share_customizer_entries.len();
        if from < len && to < len && from != to {
            let item = self.share_customizer_entries.remove(from);
            self.share_customizer_entries.insert(to, item);
            self.settings.share_order = self
                .share_customizer_entries
                .iter()
                .map(|e| e.id.clone())
                .collect();
            self.save_settings();
        }
        Task::none()
    }

    #[cfg(headless)]
    pub(super) fn on_share_drag_start(&mut self, entry_id: String) -> Task<Message> {
        if self.share_customizer_entries.is_empty() {
            self.refresh_share_customizer_entries();
        }
        self.share_drag = Some(ShareDrag {
            entry_id,
            last_y: None,
            accumulated_dy: 0.0,
        });
        Task::none()
    }

    #[cfg(headless)]
    pub(super) fn on_share_drag_move(&mut self, y: f32) -> Task<Message> {
        const ROW_PITCH: f32 = 44.0;
        const SWAP_THRESHOLD: f32 = 22.0;
        let Some(drag) = self.share_drag.as_mut() else {
            return Task::none();
        };
        if let Some(prev_y) = drag.last_y.replace(y) {
            drag.accumulated_dy += y - prev_y;
        }
        let mut steps: isize = 0;
        while drag.accumulated_dy >= SWAP_THRESHOLD {
            drag.accumulated_dy -= ROW_PITCH;
            steps += 1;
        }
        while drag.accumulated_dy <= -SWAP_THRESHOLD {
            drag.accumulated_dy += ROW_PITCH;
            steps -= 1;
        }
        if steps != 0 {
            let entry_id = drag.entry_id.clone();
            if self.share_customizer_entries.is_empty() {
                self.refresh_share_customizer_entries();
            }
            if let Some(pos) = self
                .share_customizer_entries
                .iter()
                .position(|e| e.id == entry_id)
            {
                let target = (pos as isize + steps).clamp(
                    0,
                    self.share_customizer_entries.len().saturating_sub(1) as isize,
                ) as usize;
                if target != pos {
                    let item = self.share_customizer_entries.remove(pos);
                    self.share_customizer_entries.insert(target, item);
                    self.settings.share_order = self
                        .share_customizer_entries
                        .iter()
                        .map(|e| e.id.clone())
                        .collect();
                } else if let Some(drag) = self.share_drag.as_mut() {
                    drag.accumulated_dy = 0.0;
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_restore_share_defaults(&mut self) -> Task<Message> {
        #[cfg(headless)]
        {
            self.share_drag = None;
        }
        self.settings.share_order.clear();
        self.settings.share_hidden.clear();
        self.refresh_share_customizer_entries();
        self.save_settings();
        Task::none()
    }

    pub(super) fn on_share_apps_chosen(&mut self, chosen: Vec<PathBuf>) -> Task<Message> {
        let mut apps = self.settings.share_apps.clone();
        for app in chosen
            .into_iter()
            .filter_map(|path| path.canonicalize().ok())
        {
            prev::share_macos::invalidate_app_icon_cache(&app);
            if prev::share_macos::app_kind(&app) != prev::share_macos::AppKind::Missing
                && !apps.iter().any(|stored| {
                    *stored == app
                        || stored
                            .canonicalize()
                            .as_ref()
                            .is_ok_and(|stored| stored == &app)
                })
            {
                apps.push(app);
            }
        }
        self.save_share_apps(apps);
        self.refresh_share_customizer_entries();
        Task::none()
    }

    pub(super) fn on_menu_command(&mut self, action: Action) -> Task<Message> {
        let target = self
            .focused
            .filter(|id| self.windows.contains_key(id))
            .or_else(|| self.windows.keys().next().copied())
            .and_then(|id| self.active(id));
        match (target, action) {
            (Some(id), action) => self.shortcut(id, action),
            (None, Action::ReopenClosedTab) => self.reopen_closed(),
            (None, Action::Quit) => self.quit_when_saved(),
            (None, Action::NewWindow | Action::StartScreen) => self.new_start_window(),
            (None, Action::Settings) => {
                let opened = self.new_start_window();
                let settings = self
                    .focused
                    .or_else(|| self.windows.keys().next().copied())
                    .and_then(|id| self.active(id))
                    .map_or_else(Task::none, |doc| self.perform(doc, Action::Settings));
                Task::batch([opened, settings])
            }
            (None, Action::Open | Action::OpenFolder | Action::NewTab) => Task::perform(
                dialog::open_selection(action == Action::OpenFolder),
                Message::OpenChosen,
            ),
            (None, Action::CombineFiles) => {
                let opened = self.new_start_window();
                let combine = self
                    .focused
                    .or_else(|| self.windows.keys().next().copied())
                    .map_or_else(Task::none, |id| self.open_combine_dialog(id));
                Task::batch([opened, combine])
            }
            (None, _) => Task::none(),
        }
    }
}
