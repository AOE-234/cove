use super::*;
use prev_store::note_folders::NoteFolderStore;

impl Prev {
    pub fn boot(paths: Vec<PathBuf>) -> (Self, Task<Message>) {
        let settings_path = settings::default_path();
        let legacy = settings::legacy_path();
        let loaded = settings_path
            .as_deref()
            .map(|path| Settings::load_or_create(path, legacy.as_deref()));
        let loaded_failed = matches!(loaded, Some(Err(_)));
        let (settings, settings_error) = match loaded {
            Some(Ok(settings)) => (settings, None),
            // There is a file, so this is no new download: Animations stay
            // as off as they are for a file that does not say.
            Some(Err(error)) => (
                Settings {
                    animations: false,
                    show_recent_previews: false,
                    ..Settings::default()
                },
                Some(prev::i18n::Describe::describe(&error)),
            ),
            None => (Settings::default(), None),
        };
        // Shortcuts the settings change, before the menu bar shows them.
        let key_problems = shortcuts::configure(&settings.keys);
        for problem in &key_problems {
            eprintln!("prev: {problem}");
        }
        let settings_error =
            settings_error.or_else(|| (!key_problems.is_empty()).then(|| key_problems.join("\n")));
        // Signatures, versions and bookmarks live where the settings say.
        let places = settings.locations();
        if let Some(first) = prev_store::paths::Locations::defaults() {
            // What fails is tried again at the next start.
            _ = NoteFolderStore::catch_up(&first.note_folders, &places.note_folders);
        }
        prev_store::paths::set_locations(places);
        prev::i18n::set_language(settings.chosen_language());
        let mut prev = Self::with_settings(settings, settings_path, settings_error);
        #[cfg(feature = "public-updates")]
        let timer = prev.updates.start();
        prev.places = prev_store::places::Places::new(prev_store::places::Places::default_path());
        prev.settings_unreadable = loaded_failed;
        let models = prev.load_models();
        #[cfg(headless)]
        ui::component::set_floating_bars_for_thread(prev.settings.auto_hide_toolbar);
        #[cfg(not(headless))]
        ui::component::set_floating_bars(prev.settings.auto_hide_toolbar);
        ui::shape::set_surface(prev.settings.corner_radius);
        prev.apply_motion();
        prev.apply_input_direction();
        let had_paths = !paths.is_empty();
        let task = prev.open_at_launch(paths, prev_store::paths::session_file());
        // File probes can run while AppKit builds the full menu. Start and
        // session restore already load Recents on their own paths.
        #[cfg(not(test))]
        prev::menu_macos::install();
        prev.refresh_theme();
        let recents_refresh = if had_paths {
            prev.refresh_recent_files()
        } else {
            Task::none()
        };
        let system = iced::system::theme().map(Message::SystemTheme);
        let motion = Task::perform(portal::animations_enabled(), Message::AnimationsEnabled);
        let defaults = Task::perform(default_app::move_old_defaults(), |()| Message::Nothing);
        (
            prev,
            Task::batch([
                task,
                recents_refresh,
                #[cfg(feature = "public-updates")]
                timer,
                system,
                motion,
                read_system_accent(),
                models,
                defaults,
            ]),
        )
    }

    /// prev with `settings`, before it loads anything, opens a window or
    /// sets up the menu bar.
    pub fn with_settings(
        settings: Settings,
        settings_path: Option<PathBuf>,
        settings_error: Option<String>,
    ) -> Self {
        let grading = folder::preferences();
        let prev = Self {
            #[cfg(feature = "public-updates")]
            updates: Default::default(),
            session: session::Session::default(),
            drag_origin: None,
            title_press: None,
            drag_whole: false,
            drag_gap: false,
            reading_app_picker: false,
            share_customizer_entries: Vec::new(),
            control: false,
            windows: BTreeMap::new(),
            next_doc: 0,
            recent_files: Vec::new(),
            recent_reads: 0,
            recent_slow: false,
            recent_again: false,
            previews: Default::default(),
            folder_write: preferences::Latest::new(
                grading.clone().unwrap_or_default(),
                folder::write,
            ),
            grading,
            folder_previews: Default::default(),
            folder_ahead: Default::default(),
            folder_steps: Default::default(),
            folder_holds: Default::default(),
            folder_tools: Default::default(),
            next_frame: None,
            documents_seen: Vec::new(),
            documents_open: Default::default(),
            tile_shares_seen: prev::pdf::tile_budget::changes(),
            picture_budget: Default::default(),
            start_generation: 0,
            rows_seen: Vec::new(),
            recheck_running: None,
            places: Default::default(),
            watched: Default::default(),
            dirty_places: BTreeMap::new(),
            place_ticket: 0,
            open_batches: BTreeMap::new(),
            pending_pdf_views: Vec::new(),
            has_linked_views: false,
            open_batch_id: 0,
            held_probes: Vec::new(),
            carried: BTreeMap::new(),
            drag_preview: None,
            window_drop: None,
            new_window_card: None,
            join_card: None,
            window_drop_picture: None,
            motions: Vec::new(),
            window_alphas: BTreeMap::new(),
            motion_ticking: false,
            preview_ticket: 0,
            settings_unreadable: settings_error.is_some(),
            settings_write: preferences::Latest::new(
                std::sync::Arc::new(settings.clone()),
                Settings::save_changes,
            ),
            settings,
            settings_path,
            folder_owner: None,
            closing_places: Vec::new(),
            settings_error,
            assistant_models: Vec::new(),
            models_path: prev_store::paths::config_dir()
                .and_then(|dir| ui::assistant::file(&dir, prev_store::paths::PRODUCTION)),
            models_stamp: None,
            system_accent: None,
            system_mode: iced::theme::Mode::None,
            theme: Theme::Light,
            pending_saves: BTreeMap::new(),
            drag_cleanup_queued: false,
            closing: BTreeMap::new(),
            close_prompts: BTreeMap::new(),
            close_next: Vec::new(),
            close_waits: 0,
            quitting: false,
            system_terminating: false,
            system_quit_ticket: 0,
            system_quit_check_queued: false,
            #[cfg(headless)]
            system_quit_replies: Vec::new(),
            share_wait: None,
            trash_questions: BTreeMap::new(),
            trash_tickets: 0,
            trash_batches: Vec::new(),
            #[cfg(headless)]
            trash_asked: Vec::new(),
            #[cfg(headless)]
            trash_notes: Vec::new(),
            #[cfg(headless)]
            trash_landed: Vec::new(),
            #[cfg(headless)]
            revealed: Vec::new(),
            storage_drafts: Default::default(),
            storage_editing: None,
            storage_errors: Default::default(),
            default_app: None,
            default_app_status: None,
            combine_dialog: None,
            next_combine_id: 0,
            system_animations: true,
            keyboard_rtl: None,
            focused: None,
            focus_order: Vec::new(),
            #[cfg(feature = "mcp")]
            agents: agents::Agents::default(),
            settings_tab: settings_view::SettingsTab::default(),
            shortcut_editor: shortcut_editor::Editor::default(),
            more_general_options: false,
            more_reading_options: false,
            accent_picker: None,
            model_form: assistant::ModelForm::default(),
            notices_seen: BTreeMap::new(),
        };
        // The first picture already moves, or does not, as the settings say.
        ui::motion::set_reduced(prev.motion_off());
        iced::widget::scrollable::set_touch_source(scroll_touch);
        winit::platform::scroll_touch::clear_buttons();
        iced::widget::scrollable::set_button_source(winit::platform::scroll_touch::button_down);
        prev
    }

    /// Rebuilds the M3 scheme after a setting or the system mode changed.
    pub fn refresh_theme(&mut self) {
        let (seed, dark) = theme_choice(
            &self.settings,
            self.system_accent,
            self.system_mode == iced::theme::Mode::Dark,
        );
        let cove = self.settings.color_choice() == settings::ColorChoice::Cove;
        let tone = match self.settings.cove_tone {
            settings::CoveTone::WarmCream => ui::scheme::CoveTone::WarmCream,
            settings::CoveTone::SoftStone => ui::scheme::CoveTone::SoftStone,
        };
        self.theme = ui::scheme::theme_with_tone("Cove".to_owned(), seed, dark, cove, tone);
    }

    pub fn open_window(&mut self, content: Content) -> Task<Message> {
        self.open_window_with_doc(content).1
    }

    pub(super) fn dismiss_reading_menu(&mut self, doc: DocId) {
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.dismiss_overflow();
        }
        if let Some(markdown) = self.markdown_mut(doc) {
            markdown.dismiss_overflow();
        }
        if let Some(images) = self.images_mut(doc) {
            images.dismiss_overflow();
        }
    }

    /// Start Screen, from the File menu or a More menu: the same Start the
    /// New Empty Window route opens, shown in the current window's place
    /// (its size and position) with the document's window and tab kept
    /// behind it. A Start window is already there.
    pub(super) fn start_screen(&mut self, doc: DocId, window_id: window::Id) -> Task<Message> {
        if self.start_mut(window_id).is_some() {
            return Task::none();
        }
        self.dismiss_reading_menu(doc);
        self.next_frame = self
            .windows
            .get(&window_id)
            .filter(|window| !window.fullscreen)
            .map(|window| (window.size, window.position));
        let opened = self.new_start_window();
        self.next_frame = None;
        opened
    }

    pub fn open_window_with_doc(&mut self, content: Content) -> (DocId, Task<Message>) {
        let tab = self.new_tab(content);
        (tab.id, self.open_window_with_tab(tab))
    }

    pub(super) fn open_window_with_tab(&mut self, tab: Tab) -> Task<Message> {
        let (size, min_size) = window_sizes(&tab.content, self.recent().len());
        let start = matches!(tab.content, Content::Start(_));
        // An explicit session or Start frame wins. Only the first window
        // otherwise uses the last position, including a Finder launch.
        let frame = self.next_frame.take().or_else(|| {
            if self.windows.is_empty() {
                self.session.store.last_frame().map(session::displays::fit)
            } else {
                None
            }
        });
        let size = frame.map_or(size, |(kept, _)| kept);
        let position = match frame {
            Some((_, Some(at))) => window::Position::Specific(at),
            _ if start => window::Position::Centered,
            _ => window::Position::default(),
        };
        let mut window = Window::new(tab, size);
        window.kept_frame = frame.is_some();
        window.position = frame.and_then(|(_, at)| at);
        let platform = platform_settings();
        let platform = PlatformSpecific {
            title_hidden: window.integrated_reading_bar(),
            ..platform
        };
        let (id, opened) = window::open(window::Settings {
            size,
            position,
            min_size,
            platform_specific: platform,
            // Windows with markup that would be lost ask first.
            exit_on_close_request: false,
            ..window::Settings::default()
        });
        self.windows.insert(id, window);
        opened.map(Message::WindowOpened)
    }

    fn chrome_paint(&self) -> ([f32; 3], bool) {
        let chrome = ui::Scheme::of(&self.theme).chrome;
        let dark = self.theme.extended_palette().is_dark;
        ([chrome.r, chrome.g, chrome.b], dark)
    }

    pub(super) fn chrome_signature(&self) -> ([u8; 3], bool) {
        let ([r, g, b], dark) = self.chrome_paint();
        let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        ([to_u8(r), to_u8(g), to_u8(b)], dark)
    }

    pub(super) fn sync_all_window_chrome(&self) -> Task<Message> {
        let (rgb, dark) = self.chrome_paint();
        Task::batch(self.windows.keys().copied().map(move |id| {
            with_live_title_bar(id, move |handle| {
                prev::title_bar_macos::paint_chrome(handle, rgb, dark);
                Message::Nothing
            })
        }))
    }

    pub(super) fn sync_title_bar(&self, id: window::Id, measure: bool) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let align = window.integrated_reading_bar() && !window.fullscreen;
        let (rgb, dark) = self.chrome_paint();
        with_live_title_bar(id, move |handle| {
            prev::title_bar_macos::paint_chrome(handle, rgb, dark);
            if measure {
                prev::title_bar_macos::disallow_window_tabbing(handle);
            }
            if align {
                prev::title_bar_macos::align_reading_buttons(handle);
            }
            if measure {
                Message::TitleBarMeasured(id, prev::title_bar_macos::height(handle))
            } else {
                Message::Nothing
            }
        })
    }

    pub fn customizing_window(&self) -> Option<window::Id> {
        self.windows
            .iter()
            .find_map(|(&id, window)| match &window.active_tab().content {
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.is_customizing() => {
                    Some(id)
                }
                _ => None,
            })
    }

    pub(super) fn fit_pictures(&mut self, pressure: bool) -> Task<Message> {
        let count = pressure || self.picture_budget.due();
        let mut tasks = Vec::new();
        let mut caches: Vec<(&mut dyn prev::memory_budget::Cache, bool)> = Vec::new();
        if count {
            caches.push((&mut self.previews, true));
            caches.push((&mut self.folder_previews, false));
            if pressure {
                self.folder_ahead.let_go();
            }
            caches.push((&mut self.folder_ahead, false));
        }
        for window in self.windows.values_mut() {
            let paired = window.pair().and_then(|p| p.other(window.active_tab().id));
            for (i, tab) in window.tabs.iter_mut().enumerate() {
                let active = i == window.active || paired == Some(tab.id);
                if count && let Some(panel) = tab.assistant.as_mut() {
                    caches.push((panel, active));
                }
                if let Content::Document(document) = &mut tab.content {
                    if count && let Some(pdf) = document.pdf.as_deref_mut() {
                        caches.push((pdf, active));
                    }
                    if let Some(images) = document.images.as_deref_mut() {
                        if active && let Some(resume) = images.resume_picture() {
                            let doc = tab.id;
                            tasks.push(resume.map(move |message| Message::Image(doc, message)));
                        }
                        if count {
                            caches.push((images, active));
                        }
                    }
                    if count && let Some(markdown) = document.markdown.as_deref_mut() {
                        caches.push((markdown, active));
                    }
                }
            }
        }
        if pressure {
            self.picture_budget.pressure(&mut caches);
        } else if count {
            self.picture_budget.fit(&mut caches);
        }
        Task::batch(tasks)
    }
}

/// Where the scroll being handled comes from, as macOS said, so documents
/// stretch at their ends under the fingers but not under a wheel.
fn scroll_touch() -> iced::widget::scrollable::Touch {
    use iced::widget::scrollable::Touch;
    use winit::platform::scroll_touch::Touch as Mac;
    match winit::platform::scroll_touch::touch() {
        Mac::Wheel => Touch::Wheel,
        Mac::Fingers => Touch::Fingers,
        Mac::Coasting => Touch::Coasting,
        Mac::Lifted => Touch::Lifted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assistant_reads_only_the_test_builds_shared_settings() {
        use prev_store::paths;
        let mut app = Prev::with_settings(Settings::default(), None, None);
        let dir = paths::config_dir().unwrap();
        let root = dir.parent().unwrap();
        assert!(root.starts_with(std::env::temp_dir()));
        let name = if paths::PRODUCTION {
            "assistant.toml"
        } else {
            "assistant-dev.toml"
        };
        let expected = root.join("scramble").join(name);
        assert_eq!(app.models_path.as_ref(), Some(&expected));
        std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
        std::fs::write(
            expected,
            "[[models]]\nid='isolated'\nprovider='ollama'\nmodel='sample'\n",
        )
        .unwrap();
        let _ = app.load_models();
        assert_eq!(app.assistant_models[0].id, "isolated");
    }

    #[test]
    fn assistant_keeps_the_installed_and_development_filenames() {
        let root = std::path::Path::new("/var/tmp/example/Library/Application Support");
        assert_eq!(
            ui::assistant::file(&root.join("prev"), true),
            Some(root.join("scramble/assistant.toml"))
        );
        assert_eq!(
            ui::assistant::file(&root.join("prev-dev"), false),
            Some(root.join("scramble/assistant-dev.toml"))
        );
    }
}

/// Where the lists are kept is one for all tests of a process: those that read
/// it from the settings, or move the lists, take turns and start afresh.
#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "Remove only the lists in the tests' own folder"
)]
fn lists_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|poison| poison.into_inner());
    let first = prev_store::paths::Locations::defaults().unwrap();
    let settings = settings::default_path().unwrap();
    for file in [&settings, &first.bookmarks, &first.note_folders] {
        let _ = std::fs::remove_file(file);
    }
    prev_store::paths::set_locations(first);
    turn
}

#[test]
fn single_startup_recent_read() {
    let _turn = lists_turn();
    let (prev, _) = Prev::boot(vec!["example.pdf".into()]);
    assert_eq!(prev::recents_macos::RECENT_READS.get(), 1);
    assert_eq!(prev.open_batches.len(), 1);
}

/// Bookmarks moved in Settings before the note folders followed, and moved
/// once more now.
#[test]
fn note_folders_are_found_wherever_the_bookmarks_moved() {
    use prev_store::note_folders::{self, NoteFolder};
    let _turn = lists_turn();
    let first = prev_store::paths::Locations::defaults().unwrap();
    let document = Path::new("/docs/graded.pdf");
    let folder = NoteFolder {
        id: 1,
        name: "Needs a second look".into(),
        collapsed: false,
        notes: vec!["note-a".into()],
    };
    let mut store = NoteFolderStore::default();
    store.replace(document, vec![folder.clone()]);
    store.save_to(&first.note_folders).unwrap();
    let [cloud, desk] = ["cloud", "office"].map(|name| {
        let place = first.bookmarks.with_file_name(name);
        std::fs::create_dir_all(&place).unwrap();
        place
    });
    let settings = Settings {
        bookmarks: cloud.join("bookmarks.toml"),
        ..Settings::default()
    };
    settings
        .save_to(&settings::default_path().unwrap())
        .unwrap();

    let found = |place: &Path| {
        let path = note_folders::default_path().unwrap();
        assert_eq!(path.parent(), Some(place));
        let store = NoteFolderStore::load_from(&path).unwrap();
        store.get(document).to_vec()
    };
    let (mut prev, _) = Prev::boot(Vec::new());
    assert_eq!(found(&cloud), std::slice::from_ref(&folder));
    prev.set_storage(Storage::Bookmarks, desk.clone());
    assert_eq!(found(&desk), [folder]);
}

/// Moved in Settings, then started again: the bookmarks are there, the old
/// file is whole, and a file already at a place counts as it is.
#[test]
fn bookmarks_come_along_to_another_place() {
    use prev_store::bookmarks::{BookmarkStore, default_path};
    let _turn = lists_turn();
    let first = prev_store::paths::Locations::defaults().unwrap().bookmarks;
    let document = Path::new("/docs/graded.pdf");
    let mut store = BookmarkStore::default();
    store.toggle(document, 4, "Essay");
    store.save_to(&first).unwrap();
    let before = std::fs::read(&first).unwrap();
    let [desk, taken, shut] = ["desk", "taken", "shut"].map(|name| {
        let place = first.with_file_name(name);
        std::fs::create_dir_all(&place).unwrap();
        place
    });
    let none = BookmarkStore::default();
    none.save_to(&taken.join("bookmarks.toml")).unwrap();
    let titles = || {
        let store = BookmarkStore::load_from(&default_path().unwrap());
        store
            .get(document)
            .iter()
            .map(|b| b.title.clone())
            .collect::<Vec<_>>()
    };

    let (mut prev, _) = Prev::boot(Vec::new());
    // Not readable: said under the row, and nothing moves.
    let mode = |mode| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&first, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o000);
    prev.set_storage(Storage::Bookmarks, shut.clone());
    let error = std::fs::read(&first).unwrap_err().to_string();
    mode(0o600);
    let path = shown_path(&shut.join("bookmarks.toml"));
    let said = prev::fl!("settings-bookmarks-move-failed", path = path, error = error);
    assert_eq!(prev.storage_errors[Storage::Bookmarks.index()], Some(said));
    assert_eq!(default_path().unwrap(), first);
    assert!(!shut.join("bookmarks.toml").exists());

    prev.set_storage(Storage::Bookmarks, desk.clone());
    drop(prev);
    let (mut prev, _) = Prev::boot(Vec::new());
    assert_eq!(default_path().unwrap(), desk.join("bookmarks.toml"));
    assert_eq!(titles(), ["Essay"]);
    assert_eq!(std::fs::read(&first).unwrap(), before);

    prev.set_storage(Storage::Bookmarks, taken.clone());
    assert_eq!(default_path().unwrap(), taken.join("bookmarks.toml"));
    assert!(titles().is_empty());
}
