use super::*;

impl Prev {
    pub(super) fn start_key(
        &mut self,
        id: window::Id,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<Task<Message>> {
        let window = self.windows.get(&id)?;
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
            || !matches!(window.active_tab().content, Content::Start(_))
        {
            return None;
        }
        if !shortcuts::typing_key(key, modifiers)
            && shortcuts::lookup(key, modifiers) == Some(Action::Find)
        {
            return Some(self.find_on_start(id));
        }
        if start_list_key(key, modifiers) {
            return self.start_list_key(id, key, false);
        }
        if !modifiers.is_empty() {
            return None;
        }
        use keyboard::key::Named;
        let direction = match key {
            Key::Named(Named::Enter) => return Some(self.start_open_selected(id)),
            Key::Named(Named::ArrowUp) => start::Move::Up,
            Key::Named(Named::ArrowDown) => start::Move::Down,
            Key::Named(Named::ArrowLeft) => start::Move::Left,
            Key::Named(Named::ArrowRight) => start::Move::Right,
            _ => return None,
        };
        Some(self.update_inner(Message::StartMove(id, direction)))
    }

    /// ⌘⌫ moves the files picked to the Trash, after asking; ⌘A picks
    /// every file shown. `captured` when the filter field took
    /// the key: then only while the filter is empty.
    pub(super) fn start_list_key(
        &mut self,
        id: window::Id,
        key: &Key,
        captured: bool,
    ) -> Option<Task<Message>> {
        let window = self.windows.get(&id)?;
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
        {
            return None;
        }
        let Content::Start(start) = &window.active_tab().content else {
            return None;
        };
        if captured && !start.query.is_empty() {
            return None;
        }
        if matches!(
            key,
            Key::Named(keyboard::key::Named::Backspace | keyboard::key::Named::Delete)
        ) {
            return Some(self.trash_from_start(id, None));
        }
        let recent = std::mem::take(&mut self.recent_files);
        if let Some(start) = self.start_mut(id) {
            start.pick_all(&recent);
        }
        self.recent_files = recent;
        Some(Task::none())
    }

    pub(super) fn scroll_start(&mut self, id: window::Id, y: f32) -> Task<Message> {
        let Some(start) = self.start_mut(id) else {
            return Task::none();
        };
        start.scrolled = y;
        iced::widget::operation::scroll_to(
            start.scroll.clone(),
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }

    pub fn blocks_shortcut_input(&self, id: window::Id) -> bool {
        let assistant = |w: &Window| w.active_tab().assistant.as_ref().is_some_and(|p| p.open);
        self.windows.get(&id).is_none_or(assistant)
            || self.document_blocks(id, Document::blocks_shortcut_input)
    }

    pub(super) fn document_blocks(&self, id: window::Id, blocks: fn(&Document) -> bool) -> bool {
        let Some(window) = self.windows.get(&id) else {
            return true;
        };
        let Content::Document(doc) = &window.active_tab().content else {
            return true;
        };
        self.keyboard_layer(id, window) != KeyboardLayer::Reader || blocks(doc)
    }

    pub fn document_key(
        &mut self,
        id: DocId,
        key: Key,
        modifiers: keyboard::Modifiers,
    ) -> Task<Message> {
        let editing = self.markdown_mut(id).is_some_and(|md| md.formatting());
        let lookup = if editing {
            shortcuts::lookup_editing
        } else {
            shortcuts::lookup
        };
        let action = lookup(&key, modifiers);
        if let Some(action) = action.filter(|action| action.switches_tabs()) {
            return self.perform(id, action);
        }
        if let Some(task) = self
            .pdf_mut(id)
            .and_then(|pdf| pdf.customize_key(&key, modifiers))
        {
            return task.map(move |message| Message::Pdf(id, message));
        }
        if self
            .locate(id)
            .is_some_and(|(window, _)| !self.windows[&window].settings_open)
            && let Some(task) = self
                .markdown_mut(id)
                .and_then(|m| m.scroll_key(&key, modifiers))
        {
            return task.map(move |message| Message::Markdown(id, message));
        }
        match action {
            Some(action) => self.shortcut(id, action),
            None => {
                if self
                    .locate(id)
                    .is_some_and(|(window, _)| self.windows[&window].settings_open)
                {
                    return Task::none();
                }
                let before = self.linked_y(id);
                let handled = self.pdf_mut(id).and_then(|pdf| pdf.key(&key, modifiers));
                if let Some(task) = handled {
                    let task = task.map(move |message| Message::Pdf(id, message));
                    let task = if let Some(before) = before {
                        Task::batch([task, self.follow_scroll(id, before)])
                    } else {
                        task
                    };
                    return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
                }
                self.image_input(id, |images| images.key(&key, modifiers))
                    .unwrap_or_else(Task::none)
            }
        }
    }

    /// Runs `action` in window `id`, from its shortcut or a menu item: the
    /// window's document takes it first, then the app.
    pub fn shortcut(&mut self, id: DocId, action: Action) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        // Menu commands arrive independently of widget focus. An ignored
        // key or a previously queued command must not edit a covered page.
        let layer = self.keyboard_layer(window, &self.windows[&window]);
        if !(layer.reading() || layer == KeyboardLayer::Settings) {
            return match action {
                Action::Quit | Action::NewWindow => self.perform(id, action),
                Action::Escape | Action::CloseWindow => match layer {
                    KeyboardLayer::Prompt => {
                        self.answer_prompt(window, false).unwrap_or_else(Task::none)
                    }
                    KeyboardLayer::MarkdownPrompt => {
                        let front = &self.windows[&window];
                        let doc = front.active_tab().id;
                        let Some(md) = front.active_markdown() else {
                            return Task::none();
                        };
                        self.update_inner(Message::Markdown(doc, md.cancel_edit_sheet()))
                    }
                    KeyboardLayer::Combine => {
                        self.update_combine(combine_ui::CombineMessage::Close)
                    }
                    KeyboardLayer::Share => {
                        if let Some(w) = self.windows.get_mut(&window) {
                            w.share_customizer_open = false;
                        }
                        Task::none()
                    }
                    _ => Task::none(),
                },
                _ => Task::none(),
            };
        }
        if action.switches_tabs()
            || matches!(
                action,
                Action::NewWindow
                    | Action::NewTab
                    | Action::StartScreen
                    | Action::CloseWholeWindow
                    | Action::MergeAllWindows
                    | Action::CompareTabs
                    | Action::SwapSides
            )
        {
            return self.perform(id, action);
        }
        if !layer.allows(action) {
            return Task::none();
        }
        if action == Action::MoveToTrash {
            return self.trash_front(window, id);
        }
        if action == Action::Escape
            && !self
                .windows
                .get(&window)
                .is_some_and(|window| window.settings_open)
            && let Some(pdf) = self.pdf_mut(id)
            && pdf.is_customizing()
        {
            return pdf
                .shortcut(action)
                .unwrap_or_else(Task::none)
                .map(move |message| Message::Pdf(id, message));
        }
        if action == Action::Escape
            && let Some(pdf) = self.pdf_mut(id)
            && !pdf.laser_active()
            && !pdf.menu_open()
            && let Some(viewer) = pdf.viewer()
        {
            viewer.release_hand();
        }
        if action == Action::Escape && layer == KeyboardLayer::Settings {
            return self.update(Message::CloseSettings(window));
        }
        if layer == KeyboardLayer::Settings {
            return match action {
                Action::Quit
                | Action::CloseWindow
                | Action::CloseWholeWindow
                | Action::NewWindow
                | Action::Open
                | Action::Settings => self.perform(id, action),
                _ => Task::none(),
            };
        }
        if let Action::FolderBar(mode) = action {
            return self.folder_action(id, ui::reading::folder::Action::Bar(mode));
        }
        if let Action::FolderEdge(edge) = action {
            return self.folder_action(id, ui::reading::folder::Action::Edge(edge));
        }
        let switch = match action {
            Action::FolderSidebar => Some(ui::reading::folder::Action::Sidebar),
            Action::FolderCheckmarks => Some(ui::reading::folder::Action::Checkmarks),
            Action::FolderSkip => Some(ui::reading::folder::Action::Skip),
            Action::NextFile => Some(ui::reading::folder::Action::Step(true)),
            Action::PreviousFile => Some(ui::reading::folder::Action::Step(false)),
            _ => None,
        };
        if let Some(switch) = switch {
            return self.folder_action(id, switch);
        }
        if action == Action::ReopenClosedTab {
            return self.reopen_closed();
        }
        if self.start_mut(window).is_some() {
            match action {
                Action::Escape => return self.start_escape(window),
                Action::Find => return self.find_on_start(window),
                _ => {}
            }
        }
        if action == Action::ToggleSplitView
            && let Some(task) = self.show_split(id, None)
        {
            return task;
        }
        if action == Action::Escape
            && let Some(c) = self.windows[&window].choosing().filter(|c| c.menu)
        {
            return self.choose(c.ticket, paired::Choice::ToggleMenu);
        }
        if let Action::SplitOrientation(orientation) = action {
            if let Some(task) = self.toggle_orientation(id, orientation) {
                return task;
            }
            if self.pdf_mut(id).is_some_and(|pdf| !pdf.is_image_mode()) {
                return self.update_inner(Message::Pdf(
                    id,
                    pdf_window::Message::ToggleSplitOrientation(orientation),
                ));
            }
            if self.markdown_mut(id).is_some() {
                return self.update_inner(Message::Markdown(
                    id,
                    markdown::Message::ToggleSplitOrientation(orientation),
                ));
            }
            if self
                .images_mut(id)
                .is_some_and(|images| !images.is_marking_up())
            {
                return self.update_inner(Message::Image(
                    id,
                    image_window::Message::ToggleSplitOrientation(orientation),
                ));
            }
            return Task::none();
        }
        if let Action::Layout(prev::ui::reading::controls::Layout::Margins(choice)) = action {
            // A preference for every PDF, like Settings ▸ Reading.
            return self.update_inner(Message::WidthMargins(choice));
        }
        if let Action::Reading(control) = action {
            // Lock Zoom, like zooming, means the page pointed at.
            let peer = self.windows[&window].zoom_peer(id);
            let peer = peer.filter(|_| control == ReadingControl::Zoom);
            let id = peer.map_or(id, |tab| tab.id);
            if self.pdf_mut(id).is_some() {
                return self.update_inner(Message::Pdf(id, pdf_window::Message::Reading(control)));
            }
            if self.markdown_mut(id).is_some() && control != ReadingControl::Horizontal {
                return self
                    .update_inner(Message::Markdown(id, markdown::Message::Reading(control)));
            }
            if self.images_mut(id).is_some() {
                return self
                    .update_inner(Message::Image(id, image_window::Message::Reading(control)));
            }
            return Task::none();
        }
        match (self.zoom_beside(id, action)).or_else(|| self.reader_shortcut(id, action)) {
            Some(task) => task,
            None if action == Action::Save => Task::none(),
            None => self.perform(id, action),
        }
    }

    pub(super) fn reader_shortcut(&mut self, id: DocId, action: Action) -> Option<Task<Message>> {
        if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.shortcut(action)) {
            let task = task.map(move |message| Message::Pdf(id, message));
            return Some(Task::batch([task, self.with_pdf(id, |_| Task::none())]));
        }
        if let Some(document) = self.markdown_mut(id) {
            let before = document.reading_preferences();
            if let Some(task) = document.shortcut(action) {
                self.save_markdown_preferences(id, before);
                return Some(task.map(move |message| Message::Markdown(id, message)));
            }
        }
        if action == Action::Escape
            && self.close_prompts.contains_key(&id)
            && self.images_mut(id).is_some()
        {
            return Some(self.on_image_message(
                id,
                image_window::Message::Close(image_window::CloseChoice::Cancel),
            ));
        }
        self.image_input(id, |images| images.shortcut(action))
    }

    fn image_input(
        &mut self,
        id: DocId,
        run: impl FnOnce(&mut ImageWindow) -> Option<Task<image_window::Message>>,
    ) -> Option<Task<Message>> {
        let images = self.images_mut(id)?;
        let index = images.current_index();
        let place = images.reading_place();
        let task = run(images)?.map(move |message| Message::Image(id, message));
        Some(self.photo_place_change(id, index, place, task))
    }

    pub fn perform(&mut self, id: DocId, action: Action) -> Task<Message> {
        let Some((window_id, _)) = self.locate(id) else {
            return Task::none();
        };
        match action {
            Action::Open | Action::OpenFolder | Action::NewTab => {
                let from = if self.start_mut(window_id).is_some() {
                    OpenFrom::Start(window_id)
                } else if action == Action::NewTab {
                    OpenFrom::NewTab(window_id)
                } else {
                    OpenFrom::Window(window_id)
                };
                Task::perform(
                    dialog::open_selection(action == Action::OpenFolder),
                    move |result| Message::DialogFinished(from, id, result),
                )
            }
            Action::CombineFiles => self.open_combine_dialog(window_id),
            Action::NewWindow => self.new_start_window(),
            Action::ReopenClosedTab => self.reopen_closed(),
            Action::StartScreen => self.start_screen(id, window_id),
            Action::CloseWindow => self.begin_tab_close(id, false),
            Action::CloseWholeWindow => self.begin_close(window_id, None),
            Action::MergeAllWindows => self.merge_all_windows(window_id),
            Action::CompareTabs | Action::LinkScrolling | Action::SwapSides => {
                let window = &self.windows[&window_id];
                if window.active_tab().id != id {
                    return Task::none();
                }
                if let Some(c) = window.choosing() {
                    return match action {
                        Action::LinkScrolling => {
                            self.windows
                                .get_mut(&window_id)
                                .unwrap()
                                .toggle_pair_link(id);
                            Task::none()
                        }
                        Action::SwapSides => self.choose(c.ticket, paired::Choice::Swap),
                        Action::CompareTabs => self.choose(c.ticket, paired::Choice::ToggleMenu),
                        _ => Task::none(),
                    };
                }
                if let Some(other) = window.pair().and_then(|p| p.other(id)) {
                    let action = if action == Action::SwapSides {
                        pdf_window::PaneAction::Swap
                    } else if action == Action::CompareTabs {
                        pdf_window::PaneAction::Done
                    } else {
                        pdf_window::PaneAction::Link
                    };
                    self.pair_action(window_id, id, other, action)
                } else if action == Action::CompareTabs {
                    self.compare(window_id, id, false)
                } else if action == Action::SwapSides {
                    self.position_reference(id, ui::reading::split::Reference::Swap)
                } else {
                    Task::none()
                }
            }
            Action::NextTab | Action::PreviousTab | Action::SelectTab(_) => {
                let window = &self.windows[&window_id];
                if window.settings_open {
                    return Task::none();
                }
                let count = window.tabs.len();
                let index = match action {
                    Action::NextTab => (window.active + 1) % count,
                    Action::PreviousTab => (window.active + count - 1) % count,
                    Action::SelectTab(number) => {
                        window.row_place(usize::from(number).wrapping_sub(1))
                    }
                    _ => unreachable!(),
                };
                window
                    .tabs
                    .get(index)
                    .map(|tab| tab.id)
                    .map_or_else(Task::none, |doc| self.select(window_id, doc))
            }
            Action::Quit => self.quit_when_saved(),
            Action::Settings => {
                self.reset_storage_drafts();
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.settings_open = true;
                    window.drag_hover = false;
                    if let Content::Document(Document { pdf: Some(pdf), .. }) =
                        &mut window.active_tab_mut().content
                    {
                        pdf.drag_over(None);
                    }
                }
                Task::batch([refresh_default_app_status(), self.assistant_tab_shown()])
            }
            Action::Save => self.reader_shortcut(id, action).unwrap_or_else(Task::none),
            Action::ToggleFullscreen => self.set_fullscreen(window_id, None),
            Action::Escape => self.set_fullscreen(window_id, Some(false)),
            _ => Task::none(),
        }
    }
}
