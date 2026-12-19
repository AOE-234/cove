use super::*;

impl Prev {
    pub(super) fn on_start_view(
        &mut self,
        id: window::Id,
        view: prev_store::settings::StartView,
    ) -> Task<Message> {
        if self.settings.start_view == view || self.start_mut(id).is_none() {
            return Task::none();
        }
        self.settings.start_view = view;
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
        let width = self.windows[&id].size.width;
        let Content::Start(start) = &self.windows[&id].active_tab().content else {
            return Task::none();
        };
        let offset = start.selected_offset(self.recent(), view, width);
        self.scroll_start(id, offset)
    }

    pub(super) fn on_start_move(
        &mut self,
        id: window::Id,
        direction: start::Move,
    ) -> Task<Message> {
        let Some(window) = self.windows.get(&id).filter(|window| !window.settings_open) else {
            return Task::none();
        };
        let Content::Start(start) = &window.active_tab().content else {
            return Task::none();
        };
        let Some((path, offset)) = start.movement(
            self.recent(),
            self.settings.start_view,
            window.size.width,
            direction,
        ) else {
            return Task::none();
        };
        let start = self.start_mut(id).unwrap();
        // The arrow keys pick one file, as in Finder, without showing the
        // selection circles.
        start.picked = vec![path.clone()];
        start.by_arrow = true;
        start.selected = Some(path);
        self.scroll_start(id, offset)
    }

    pub(super) fn on_start_kind(&mut self, id: window::Id, kind: start::Kind) -> Task<Message> {
        if !start::kind_present(self.recent(), kind) {
            return Task::none();
        }
        let Some(start) = self.start_mut(id) else {
            return Task::none();
        };
        start.kind = kind;
        start.reset_selection()
    }

    pub(super) fn on_start_pick(
        &mut self,
        id: window::Id,
        path: PathBuf,
        how: start::Pick,
    ) -> Task<Message> {
        if self
            .windows
            .get(&id)
            .is_some_and(|window| window.settings_open)
        {
            return Task::none();
        }
        {
            let recent = std::mem::take(&mut self.recent_files);
            if let Some(start) = self.start_mut(id) {
                start.pick(&recent, &path, how);
            }
            self.recent_files = recent;
        }
        Task::none()
    }

    pub(super) fn on_start_context(
        &mut self,
        id: window::Id,
        target: start::Target,
        at: iced::Point,
    ) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id).filter(|w| !w.settings_open) else {
            return Task::none();
        };
        if !matches!(window.active_tab().content, Content::Start(_)) {
            return Task::none();
        }
        window.menu = Some(WindowMenu {
            at,
            target: WindowMenuTarget::Start(target),
        });
        Task::none()
    }

    pub(super) fn on_pdf_watch_tick(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        let mut watched = Vec::new();
        let pdf_docs: Vec<DocId> = self
            .windows
            .values()
            .flat_map(|window| window.tabs.iter())
            .filter_map(|tab| match &tab.content {
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_live_watch() => {
                    if pdf.has_sibling_tabs()
                        && let Some(handle) = pdf.document()
                    {
                        if watched.iter().any(|other| handle.same_document(other)) {
                            return None;
                        }
                        watched.push(handle.clone());
                    }
                    Some(tab.id)
                }
                _ => None,
            })
            .collect();
        for doc in pdf_docs {
            tasks.push(self.with_pdf(doc, |pdf| {
                pdf.update(pdf_window::Message::FileChangedOnDisk)
            }));
        }
        let image_docs: Vec<DocId> = self
            .windows
            .values()
            .flat_map(|window| window.tabs.iter())
            .filter_map(|tab| match &tab.content {
                Content::Document(Document {
                    images: Some(_), ..
                }) => Some(tab.id),
                _ => None,
            })
            .collect();
        for doc in image_docs {
            tasks.push(self.with_images(doc, |images| {
                images.update(image_window::Message::FileChangedOnDisk)
            }));
        }
        Task::batch(tasks)
    }

    pub(super) fn on_thumb_drag_scroll_tick(&mut self) -> Task<Message> {
        let docs: Vec<DocId> = self
            .windows
            .values()
            .filter_map(|window| match &window.active_tab().content {
                Content::Document(Document { pdf: Some(pdf), .. })
                    if pdf.wants_thumb_drag_scroll() =>
                {
                    Some(window.active_tab().id)
                }
                _ => None,
            })
            .collect();
        Task::batch(docs.into_iter().map(|doc| {
            self.with_pdf(doc, |pdf| {
                pdf.update(pdf_window::Message::ThumbDragScrollTick)
            })
        }))
    }

    pub(super) fn on_start_recheck(&mut self) -> Task<Message> {
        // A tick while a look is under way is let go: the next
        // tick looks again.
        if !self.previews_on() || self.recheck_running.is_some() {
            return Task::none();
        }
        let paths = self.shown_recent_paths();
        if paths.is_empty() {
            return Task::none();
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.recheck_running = Some(cancel.clone());
        let (generation, windows) = (self.start_generation, self.start_windows());
        Task::perform(start::preview::recheck(paths, cancel), move |keys| {
            Message::StartRechecked(generation, windows.clone(), keys)
        })
    }

    pub(super) fn on_start_rechecked(
        &mut self,
        generation: u64,
        windows: Vec<window::Id>,
        keys: Vec<(PathBuf, Option<start::preview::Key>)>,
    ) -> Task<Message> {
        self.recheck_running = None;
        // Found for a list, or rows, or start windows no longer
        // shown: let go.
        let current = generation == self.start_generation && windows == self.start_windows();
        if current && self.previews_on() {
            self.update_recent_keys(keys);
            self.make_previews()
        } else {
            Task::none()
        }
    }

    pub(super) fn on_start_query(&mut self, id: window::Id, query: String) -> Task<Message> {
        let Some(start) = self.start_mut(id) else {
            return Task::none();
        };
        start.search_engaged = true;
        // A Backspace (⌘⌫ included) in the empty filter changes
        // nothing, so the files picked stay picked.
        if start.query == query {
            return Task::none();
        }
        start.query = query;
        start.reset_selection()
    }

    pub(super) fn on_start_search_focus(&mut self, id: window::Id, focused: bool) -> Task<Message> {
        if let Some(start) = self.start_mut(id) {
            start.search_focused = focused;
            if !focused {
                start.search_engaged = false;
            }
        }
        Task::none()
    }

    pub(super) fn on_start_open_selected(
        &mut self,
        id: window::Id,
        query: String,
        kind: start::Kind,
        target: start::Target,
    ) -> Task<Message> {
        let Some(window) = self.windows.get(&id).filter(|w| !w.settings_open) else {
            return Task::none();
        };
        let Content::Start(start) = &window.active_tab().content else {
            return Task::none();
        };
        // Return in the search box opens every picked file, as Return elsewhere does.
        if start.picked_shown(self.recent()).len() > 1 {
            return self.start_open_several(id, None);
        }
        if !start::still_selected(self.recent(), start, &query, kind, &target.path) {
            return Task::none();
        }
        self.update_inner(target.open(id))
    }

    pub(super) fn on_escape_captured(&mut self, id: window::Id) -> Task<Message> {
        // The Escape that closed a Start or tab menu does nothing else.
        if self
            .windows
            .get_mut(&id)
            .is_some_and(|window| std::mem::take(&mut window.menu_escaped))
        {
            return Task::none();
        }
        if let Some(window) = self.windows.get(&id)
            && self.keyboard_layer(id, window) == KeyboardLayer::MarkdownPrompt
        {
            return self.shortcut(window.active_tab().id, Action::Escape);
        }
        if self
            .windows
            .get(&id)
            .is_some_and(|window| window.settings_open || window.share_customizer_open)
        {
            return Task::none();
        }
        let Some(doc) = self.active(id) else {
            return Task::none();
        };
        if self.pdf_mut(doc).is_some_and(|pdf| {
            pdf.take_escape_handled()
                || pdf.cancel_redact_confirm()
                || pdf.cancel_thumbnail_drag()
                || pdf.cancel_note_gesture()
                || pdf.cancel_bookmark_rename()
        }) {
            return Task::none();
        }
        if self.document_keyboard_available(doc)
            && let Some(command) = self.pdf_mut(doc).and_then(|pdf| {
                pdf.field_key(
                    &Key::Named(keyboard::key::Named::Escape),
                    Modifiers::empty(),
                )
            })
        {
            return self.with_pdf(doc, |pdf| pdf.update(command));
        }
        if let Some(viewer) = self.pdf_mut(doc).and_then(|pdf| pdf.viewer()) {
            viewer.release_hand();
        }
        if !self.windows[&id].settings_open
            && let Some(document) = self.markdown_mut(doc)
        {
            if document.take_escape_handled() {
                return Task::none();
            }
            if let Some(task) = document.shortcut(Action::Escape) {
                return task.map(move |message| Message::Markdown(doc, message));
            }
        }
        self.start_escape(id)
    }
}
