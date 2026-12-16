use super::*;

impl Prev {
    pub(super) fn on_storage_choose(&mut self, storage: Storage) -> Task<Message> {
        let path = storage.path(&self.settings);
        let current = match storage {
            Storage::Bookmarks => path.parent().map(std::path::Path::to_path_buf),
            _ => Some(path.to_path_buf()),
        }
        .filter(|folder| folder.is_dir());
        Task::perform(
            dialog::choose_folder(storage.choose_title(), current),
            move |result| Message::StorageChosen(storage, result),
        )
    }

    pub(super) fn on_storage_chosen(&mut self, storage: Storage, folder: PathBuf) -> Task<Message> {
        let path = match storage {
            // A folder for the bookmarks file keeps its name.
            Storage::Bookmarks => folder.join(
                self.settings
                    .bookmarks
                    .file_name()
                    .unwrap_or(std::ffi::OsStr::new("bookmarks.toml")),
            ),
            _ => folder,
        };
        self.set_storage(storage, path);
        Task::none()
    }

    pub(super) fn on_auto_hide_toolbar_toggled(&mut self, enabled: bool) -> Task<Message> {
        self.settings.auto_hide_toolbar = enabled;
        #[cfg(headless)]
        ui::component::set_floating_bars_for_thread(enabled);
        #[cfg(not(headless))]
        ui::component::set_floating_bars(enabled);
        self.save_settings();
        Task::none()
    }

    pub(super) fn on_mouse_released(&mut self, id: window::Id) -> Task<Message> {
        if let Some(start) = self.start_mut(id) {
            start.pressed = None;
        }
        let Some(doc) = self.active(id) else {
            return Task::none();
        };
        // A release may belong to a different window or be captured above the canvas.
        for window in self.windows.values() {
            if let Content::Document(doc) = &window.active_tab().content
                && let Some(viewer) = doc.pdf.as_ref().and_then(|pdf| pdf.viewer())
            {
                viewer.interrupt_hand_drag();
            }
        }
        let mut tasks = Vec::new();
        if self
            .pdf_mut(doc)
            .and_then(|pdf| pdf.viewer())
            .is_some_and(|viewer| viewer.eraser_active())
        {
            tasks.push(self.with_pdf(doc, |pdf| {
                pdf.update(pdf_window::Message::Viewer(
                    prev::pdf::viewer::PdfMessage::CancelPress,
                ))
            }));
        }
        if self.pdf_mut(doc).is_some_and(|pdf| pdf.wants_release()) {
            tasks.push(self.with_pdf(doc, |pdf| {
                pdf.update(pdf_window::Message::ThumbnailsReleased)
            }));
        }
        Task::batch(tasks)
    }

    pub(super) fn on_width_margins(&mut self, choice: settings::WidthMargins) -> Task<Message> {
        self.settings.width_margins = choice;
        self.save_settings();
        let mut tasks = Vec::new();
        self.for_each_pdf_mut(|id, pdf| {
            tasks.push(
                pdf.set_width_margins(choice)
                    .map(move |m| Message::Pdf(id, m)),
            );
        });
        Task::batch(tasks)
    }

    pub(super) fn on_live_text_ocr_toggled(&mut self, enabled: bool) -> Task<Message> {
        self.settings.live_text_ocr = enabled;
        self.save_settings();
        let mut tasks = Vec::new();
        self.for_each_pdf_mut(|id, pdf| {
            tasks.push(
                pdf.set_live_text_enabled(enabled)
                    .map(move |m| Message::Pdf(id, m)),
            );
        });
        Task::batch(tasks)
    }

    pub(super) fn on_selection_pill_toggled(&mut self, enabled: bool) -> Task<Message> {
        self.settings.selection_pill = enabled;
        self.save_settings();
        self.for_each_doc_mut(|doc| doc.set_selection_pill_enabled(enabled));
        Task::none()
    }

    pub(super) fn on_language_selected(&mut self, tag: String) -> Task<Message> {
        self.settings.language = tag;
        prev::i18n::set_language(self.settings.chosen_language());
        prev::menu_macos::install();
        // Without a keyboard layout, fields follow the interface.
        self.apply_input_direction();
        self.save_settings();
        Task::none()
    }

    pub(super) fn on_accent_slot_clicked(&mut self, index: usize, hex: String) -> Task<Message> {
        if let Some(picker) = self.accent_picker.as_mut()
            && picker.replace_mode
        {
            let replacement = ui::color_picker::format_hex(picker.rgb());
            self.settings
                .palette_overrides
                .entry("accent".to_owned())
                .or_default()
                .insert(index.to_string(), replacement.clone());
            self.settings.accent_color = Some(replacement.clone());
            push_recent_color(&mut self.settings.recent_colors, replacement);
            picker.replace_mode = false;
            self.save_settings();
            self.refresh_theme();
            return Task::none();
        }
        if let Some(picker) = self.accent_picker.as_mut()
            && let Some(rgb) = ui::color_picker::parse_hex(&hex)
        {
            picker.set_rgb(rgb);
        }
        self.settings.accent_color = Some(hex);
        self.save_settings();
        self.refresh_theme();
        Task::none()
    }

    pub(super) fn on_accent_picker_toggle(&mut self) -> Task<Message> {
        if self.accent_picker.is_some() {
            self.accent_picker = None;
        } else {
            let c = chosen_accent(&self.settings);
            let [r, g, b, _] = c.into_rgba8();
            self.accent_picker = Some(ui::color_picker::State::from_rgb([r, g, b]));
        }
        Task::none()
    }

    pub(super) fn on_accent_picker_action(
        &mut self,
        action: ui::color_picker::Action,
    ) -> Task<Message> {
        let Some(picker) = self.accent_picker.as_mut() else {
            return Task::none();
        };
        match picker.apply(action) {
            ui::color_picker::Outcome::None => Task::none(),
            ui::color_picker::Outcome::Preview(rgb) => {
                let hex = ui::color_picker::format_hex(rgb);
                self.settings.accent_color = Some(hex);
                self.refresh_theme();
                Task::none()
            }
            ui::color_picker::Outcome::Commit(rgb) => {
                let hex = ui::color_picker::format_hex(rgb);
                self.settings.accent_color = Some(hex.clone());
                self.settings
                    .custom_swatches
                    .insert("accent".to_owned(), hex.clone());
                push_recent_color(&mut self.settings.recent_colors, hex);
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            ui::color_picker::Outcome::StartEyedropper => {
                let rx = prev::color_sampler_macos::start_sample();
                Task::perform(
                    async move { rx.await.ok().flatten() },
                    Message::AccentEyedropperPicked,
                )
            }
            ui::color_picker::Outcome::RestoreDefaults => {
                self.settings.palette_overrides.remove("accent");
                self.save_settings();
                Task::none()
            }
        }
    }

    pub(super) fn on_accent_eyedropper_picked(&mut self, picked: Option<[u8; 3]>) -> Task<Message> {
        if let Some(picker) = self.accent_picker.as_mut() {
            picker.sampling = false;
            if let Some(rgb) = picked {
                picker.set_rgb(rgb);
                let hex = ui::color_picker::format_hex(rgb);
                self.settings.accent_color = Some(hex.clone());
                self.settings
                    .custom_swatches
                    .insert("accent".to_owned(), hex.clone());
                push_recent_color(&mut self.settings.recent_colors, hex);
                self.save_settings();
                self.refresh_theme();
            }
        }
        Task::none()
    }

    pub(super) fn on_color_choice_selected(
        &mut self,
        choice: settings::ColorChoice,
    ) -> Task<Message> {
        if choice != settings::ColorChoice::Custom {
            self.accent_picker = None;
        }
        self.settings.set_color_choice(choice);
        self.save_settings();
        self.refresh_theme();
        Task::none()
    }

    pub(super) fn on_edge_split_delay(&mut self, delay: settings::EdgeSplitDelay) -> Task<Message> {
        if self.settings.edge_split_delay != delay {
            for win in self.windows.values_mut() {
                win.file_split = None;
            }
            if let Some(drop) = &mut self.window_drop
                && matches!(drop.over, Some(window_drop::Over::Edge(..)))
            {
                drop.over = None;
                drop.spot = None;
                drop.chosen = false;
            }
        }
        self.settings.edge_split_delay = delay;
        self.save_settings();
        Task::none()
    }

    pub(super) fn on_edge_wake(&mut self, id: window::Id, generation: u64) -> Task<Message> {
        if let Some(win) = self.windows.get_mut(&id) {
            let task = win.wake_edge(id, generation);
            // The spot a Finder file rests on has come up,
            // so letting go there now opens it beside: the plus
            // shows at once, before the next drag update.
            if let Some(surface) = win.surface
                && win
                    .file_split
                    .is_some_and(|hold| hold.shown() && hold.tab.is_none())
                && prev::dnd::dragging_info_for(surface).file_count == 1
            {
                prev::dnd::set_surface_takes_drop(surface, true);
            }
            return task;
        }
        Task::none()
    }

    pub(super) fn on_laser_gravity_toggled(&mut self, gravity: bool) -> Task<Message> {
        let s = &self.settings;
        let (color, tail, duration, size) = (
            s.laser_color,
            s.laser_tail,
            s.laser_trail_duration,
            s.laser_size,
        );
        self.save_and_broadcast_laser_prefs(color, tail, gravity, duration, size);
        Task::none()
    }
}
