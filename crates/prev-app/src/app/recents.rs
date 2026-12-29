use super::*;

impl Prev {
    /// The state of the start window `id`, if it is one.
    pub fn start_mut(&mut self, id: window::Id) -> Option<&mut start::Start> {
        match &mut self.windows.get_mut(&id)?.active_tab_mut().content {
            Content::Start(start) => Some(start),
            Content::Document(_) => None,
        }
    }

    /// Refreshes the recent files without waiting on the disk.
    pub fn refresh_recent_files(&mut self) -> Task<Message> {
        // One slow look at the disk at a time: a drive that does not answer
        // holds a thread, and more looks would hold more. This one is
        // made once that one ends.
        if self.recent_slow {
            self.recent_again = true;
            return Task::none();
        }
        // The list comes from AppKit here; the files are looked for on
        // disk on a thread of their own, which a file on a sleeping or
        // network drive can hold up, and the list fills when the look is
        // done: the interface never waits for the disk.
        let paths = prev::recents_macos::recent_paths();
        self.recent_reads += 1;
        let read = self.recent_reads;
        let (found, arrived) = iced::futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("prev-recent-files".into())
            .spawn(move || {
                let (files, _) =
                    prev::recents_macos::start_paths(paths.into_iter(), prev::recents_macos::KEPT);
                let _ = found.send(start::RecentFile::list(files));
            });
        if spawned.is_err() {
            return Task::none();
        }
        self.recent_slow = true;
        Task::perform(arrived, move |found| {
            Message::RecentFilesRead(read, found.ok())
        })
    }

    #[cfg(headless)]
    pub fn set_recent_files(&mut self, files: Vec<(PathBuf, std::fs::Metadata)>) -> Task<Message> {
        self.list_recent_files(start::RecentFile::list(files))
    }

    /// Lists `files` in the start windows, starts the previews of the rows
    /// shown, and fits the windows' smallest size to the new count.
    pub(super) fn list_recent_files(&mut self, files: Vec<start::RecentFile>) -> Task<Message> {
        let before = self.recent_files.len();
        self.recent_files = files;
        if !self.previews_on() {
            self.recent_files.iter_mut().for_each(|f| f.preview = None);
        }
        self.recents_changed(before)
    }

    /// Notes which files the document windows show; gives whether they
    /// changed.
    pub(super) fn note_open_files(&mut self) -> bool {
        let seen = self.documents_seen.iter().map(PathBuf::as_path);
        if shown_documents(&self.windows).eq(seen) {
            return false;
        }
        self.documents_seen = shown_documents(&self.windows)
            .map(Path::to_path_buf)
            .collect();
        self.documents_open.take();
        true
    }

    /// The files noted, by name and by where each leads.
    pub(super) fn open_files(&self) -> &std::collections::HashSet<PathBuf> {
        self.documents_open.get_or_init(|| {
            self.documents_seen
                .iter()
                .flat_map(|path| [prev_store::paths::canonical(path), path.clone()])
                .collect()
        })
    }

    /// Start hides pictures while a file is open. Discard the old identity
    /// before closing can uncover it, even between periodic disk probes.
    pub(super) fn invalidate_saved_picture(&mut self, path: &Path) {
        self.previews.forget(path);
        self.update_recent_keys(vec![(path.to_owned(), None)]);
    }

    /// A confirmed move invalidates the old preview and menu command in
    /// every reader, even if the Start screen has never been opened.
    pub(super) fn renamed_recent(&mut self, id: DocId, old: &Path, new: PathBuf) -> Task<Message> {
        if let Some(wait) = &mut self.share_wait
            && wait.doc == id
            && wait.path == old
        {
            wait.path = new.clone();
        }
        if (self.grading.as_ref()).is_some_and(|prefs| prefs.checked.contains(old)) {
            self.change_preferences(id, |prefs| {
                prefs.checked.remove(old);
                prefs.checked.insert(new.clone());
            });
        }
        if let Some(place) = self.places.get(old) {
            // First, so a place still waiting to be written under the new name wins.
            self.closing_places.insert(0, (new.clone(), place));
            self.submit_places();
        }
        self.previews.forget(old);
        self.recent_files.retain(|entry| entry.path != old);
        if let Some(metadata) = prev::recents_macos::note_rename(old, &new) {
            self.opened_recents(vec![start::RecentFile::new(
                new,
                &metadata,
                self.previews_on(),
            )])
        } else {
            self.broadcast_recent_files();
            self.refresh_recent_files()
        }
    }

    /// Keep the readers' Open submenus current even when Start is closed.
    /// A list already on its way may predate these opens. Let it finish,
    /// then use the existing one-at-a-time refresh to fill any older rows.
    pub(super) fn opened_recents(&mut self, opened: Vec<start::RecentFile>) -> Task<Message> {
        if opened.is_empty() {
            return Task::none();
        }
        let before = self.recent_files.len();
        for file in opened {
            self.recent_files.retain(|old| old.path != file.path);
            self.recent_files.insert(0, file);
            self.recent_files.truncate(prev::recents_macos::KEPT);
        }
        if self.recent_slow {
            self.recent_reads += 1;
            self.recent_again = true;
        }
        self.recents_changed(before)
    }

    fn recents_changed(&mut self, before: usize) -> Task<Message> {
        let arrived = before == 0 && !self.recent_files.is_empty();
        let kinds = &self.recent_files;
        for window in self.windows.values_mut() {
            if let Content::Start(start) = &mut window.active_tab_mut().content {
                if !kinds.is_empty() {
                    start.cleared_here = false;
                }
                if !start::kind_present(kinds, start.kind) {
                    start.kind = start::Kind::All;
                    start.selected = None;
                    start.picked.clear();
                }
                // A file no longer listed shows nowhere that it is picked.
                start
                    .picked
                    .retain(|path| kinds.iter().any(|file| file.path == *path));
            }
        }
        self.broadcast_recent_files();
        self.start_generation += 1;
        let changed = Task::batch([self.make_previews(), self.fit_start_min_sizes(before)]);
        if arrived {
            Task::batch([
                changed,
                Task::batch(
                    self.start_windows()
                        .into_iter()
                        .map(|id| self.focus_start(id, false)),
                ),
            ])
        } else {
            changed
        }
    }

    /// ⌘F on Start: the person asked for the filter, so besides focusing
    /// it and selecting its text, it shows its 2 pt ring.
    pub fn find_on_start(&mut self, id: window::Id) -> Task<Message> {
        if let Some(start) = self.start_mut(id) {
            start.search_engaged = true;
        }
        self.focus_start(id, true)
    }

    pub fn focus_start(&self, id: window::Id, select_all: bool) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        if window.settings_open || self.recent().is_empty() {
            return Task::none();
        }
        let Content::Start(start) = &window.active_tab().content else {
            return Task::none();
        };
        if select_all {
            start
                .focus()
                .chain(iced::widget::operation::select_all(start.search.clone()))
        } else {
            start.focus()
        }
    }

    pub(super) fn start_escape(&mut self, id: window::Id) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
        {
            return Task::none();
        }
        match &window.active_tab().content {
            // Escape lets go of files picked first.
            Content::Start(start) if start.picking() => {
                self.start_mut(id).unwrap().let_go();
                Task::none()
            }
            Content::Start(start) if !start.query.is_empty() => {
                self.update_inner(Message::StartQuery(id, String::new()))
            }
            Content::Start(start) if start.kind != start::Kind::All => {
                self.update_inner(Message::StartKind(id, start::Kind::All))
            }
            _ => Task::none(),
        }
    }

    pub fn clear_start_recents(&mut self, origin: Option<window::Id>) -> Task<Message> {
        self.forget_reading_places();
        let interrupted = self.session.checking() && self.windows.is_empty();
        self.clear_session_history();
        self.recent_reads += 1;
        for (&id, window) in &mut self.windows {
            if let Content::Start(start) = &mut window.active_tab_mut().content {
                *start = start::Start {
                    cleared_here: origin == Some(id),
                    ..start::Start::default()
                };
            }
        }
        let clear = self.list_recent_files(Vec::new());
        if interrupted && self.open_batches.is_empty() && !self.quit_in_progress() {
            return Task::batch([clear, self.new_start_window()]);
        }
        clear
    }

    /// Whether the Settings switch for previews of recent files is on.
    /// Off, the start window's rows have no preview keys, nothing in the
    /// preview module runs, and a row opens its file at once.
    pub fn previews_on(&self) -> bool {
        self.settings.show_recent_previews
    }

    /// Whether the start windows look at their rows' files every few
    /// seconds: while there is one and previews are on.
    pub fn rechecks_wanted(&self) -> bool {
        self.previews_on() && self.start_shown()
    }

    /// Applies the previews switch: off, any preview being made is
    /// stopped, those made are let go and the rows lose their keys; on,
    /// the recent files are read again, which gives the rows their keys
    /// and starts their previews.
    pub(super) fn previews_switched(&mut self) -> Task<Message> {
        if self.previews_on() {
            // Rows already listed in the start windows need only a background
            // check. Toggling the switch must not rescan AppKit's recent paths.
            return self.update_inner(Message::StartRecheck);
        }
        self.previews.switch_off();
        if let Some(cancel) = &self.recheck_running {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for file in &mut self.recent_files {
            file.preview = None;
        }
        self.broadcast_recent_files();
        self.start_generation += 1;
        Task::none()
    }

    /// Whether any window is a start window.
    pub fn start_shown(&self) -> bool {
        self.windows
            .values()
            .any(|window| matches!(window.active_tab().content, Content::Start(_)))
    }

    /// The paths of the rows the start windows show, each once.
    pub(super) fn shown_recent_paths(&self) -> Vec<PathBuf> {
        let open = self.open_files();
        let mut paths: Vec<PathBuf> = Vec::new();
        for rows in self.start_rows() {
            for file in start::shown_files(&self.recent_files, &rows) {
                if start::preview::worth_trying(&file.path, 0)
                    && !file.is_in(open)
                    && !paths.contains(&file.path)
                {
                    paths.push(file.path.clone());
                }
            }
        }
        paths
    }

    /// The rows each start window shows, in window order.
    pub(super) fn start_rows(&self) -> Vec<start::Rows> {
        self.windows
            .iter()
            .filter_map(|(id, window)| match &window.active_tab().content {
                Content::Start(start) => Some(start::rows_of(
                    *id,
                    start,
                    window.size.width,
                    self.settings.start_view,
                )),
                Content::Document(_) => None,
            })
            .collect()
    }

    /// The start windows, in window order.
    pub fn start_windows(&self) -> Vec<window::Id> {
        self.windows
            .iter()
            .filter(|(_, window)| matches!(window.active_tab().content, Content::Start(_)))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Gives the recent files their keys as found now; gives whether any
    /// changed.
    pub(super) fn update_recent_keys(
        &mut self,
        keys: Vec<(PathBuf, Option<start::preview::Key>)>,
    ) -> bool {
        start::update_keys(&mut self.recent_files, keys)
    }

    /// Starts making the previews of the rows the start windows show, in
    /// their order, a few at a time, each off the update thread; rows no
    /// longer shown are no longer waited for.
    pub(super) fn make_previews(&mut self) -> Task<Message> {
        if !self.previews_on() {
            let _ = self.previews.want(std::iter::empty());
            return Task::none();
        }
        self.note_open_files();
        let open = self.open_files();
        let wanted: Vec<_> = self
            .start_rows()
            .iter()
            .flat_map(|rows| start::wanted_previews(self.recent(), rows, open))
            .collect();
        let first = self.previews.want(wanted);
        let others = std::iter::from_fn(|| self.previews.next());
        Task::batch(first.into_iter().chain(others).map(|(key, cancel)| {
            Task::perform(
                start::preview::spawn(key.clone(), cancel.clone()),
                move |picture| Message::StartPreview(key.clone(), cancel.clone(), picture),
            )
        }))
    }

    /// Gives the start windows the smallest size for the current count of
    /// recent files, when it differs from the one for `before` files.
    pub(super) fn fit_start_min_sizes(&self, before: usize) -> Task<Message> {
        let minimum = start::min_size(self.recent_files.len());
        if minimum == start::min_size(before) {
            return Task::none();
        }
        Task::batch(
            self.windows
                .iter()
                .filter(|(_, window)| matches!(window.active_tab().content, Content::Start(_)))
                .map(|(id, window)| {
                    let set_min = window::set_min_size(*id, Some(minimum));
                    if window.size.width < minimum.width || window.size.height < minimum.height {
                        set_min.chain(window::resize(
                            *id,
                            Size::new(
                                window.size.width.max(minimum.width),
                                window.size.height.max(minimum.height),
                            ),
                        ))
                    } else {
                        set_min
                    }
                }),
        )
    }
}
