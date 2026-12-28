use super::*;

impl Prev {
    #[cfg(headless)]
    pub fn open_images(&mut self, files: Vec<(PathBuf, Source)>) -> Task<Message> {
        self.open_images_in(files, None).1
    }

    pub(super) fn prepare_images(
        &mut self,
        files: Vec<(PathBuf, Source)>,
    ) -> (ImageWindow, Task<image_window::Message>) {
        // Two different openings may later visit the same folder neighbor.
        self.has_linked_views |= self
            .windows
            .values()
            .flat_map(|w| &w.tabs)
            .any(|tab| matches!(&tab.content, Content::Document(d) if d.images.is_some()));
        let (mut images, loading) = ImageWindow::open(files);
        images.set_color_prefs(self.color_prefs());
        if let Some(tools) = self.settings.markup_tools {
            images.set_markup_tools(tools);
        }
        self.apply_shell_prefs(&mut images);
        (images, loading)
    }

    pub(super) fn place_reader<M: Send + 'static>(
        &mut self,
        document: Document,
        target: Option<window::Id>,
        loading: Task<M>,
        wrap: fn(DocId, M) -> Message,
    ) -> (DocId, Task<Message>) {
        let (id, opened) = self.insert_document(Content::Document(document), target);
        (
            id,
            Task::batch([opened, loading.map(move |message| wrap(id, message))]),
        )
    }

    pub fn open_images_in(
        &mut self,
        files: Vec<(PathBuf, Source)>,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        let path = files[0].0.clone();
        let (mut images, loading) = self.prepare_images(files);
        if self.places.enabled()
            && let Some(place) = self.places.get(&path)
        {
            images.restore_reading_place(place);
        }
        self.place_reader(
            Document {
                images: Some(Box::new(images)),
                ..Document::new(path, Ok(None))
            },
            target,
            loading,
            Message::Image,
        )
    }

    pub(super) fn document_mut(&mut self, id: DocId) -> Option<&mut Document> {
        match &mut self.tab_mut(id)?.content {
            Content::Document(document) => Some(document),
            _ => None,
        }
    }

    pub fn markdown_mut(&mut self, id: DocId) -> Option<&mut MarkdownWindow> {
        self.document_mut(id)?.markdown.as_deref_mut()
    }

    pub fn images_mut(&mut self, id: DocId) -> Option<&mut ImageWindow> {
        self.document_mut(id)?.images.as_deref_mut()
    }

    pub fn with_images(
        &mut self,
        id: DocId,
        run: impl FnOnce(&mut ImageWindow) -> Task<image_window::Message>,
    ) -> Task<Message> {
        let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) else {
            return Task::none();
        };
        match document.images.as_deref_mut() {
            Some(images) => {
                let before = images.markup_tools();
                let index = images.current_index();
                let place = images.reading_place();
                let task = run(images).map(move |message| Message::Image(id, message));
                let tools = images.markup_tools();
                if !images.paths().any(|path| path == document.path.as_path()) {
                    document.path = images.current_path().to_path_buf();
                }
                let started = images.take_drag_started();
                let closing = images.take_closing();
                let task = self.photo_place_change(id, index, place, task);
                let task = if tools != before {
                    Task::batch([task, self.save_and_broadcast_markup_tools(tools)])
                } else {
                    task
                };
                self.follow_drag(id, started);
                if closing {
                    Task::batch([
                        task,
                        match self.close_prompts.remove(&id) {
                            Some(Scope::Quit) => {
                                self.images_mut(id).unwrap().confirm_quit_discard();
                                self.resume_quit()
                            }
                            Some(Scope::Window(window)) => self.begin_close(window, Some(id)),
                            _ => self.begin_tab_close(id, true),
                        },
                    ])
                } else {
                    task
                }
            }
            None => Task::none(),
        }
    }

    #[cfg(headless)]
    pub fn open_document(&mut self, path: PathBuf) -> Task<Message> {
        let path = prev_store::paths::canonical(&path);
        if let Some(id) = self.tab_showing(&path) {
            return self.focus_doc(id);
        }
        let kind = tab_open::named::detect(&path);
        self.open_file_in(path, kind, None).1
    }

    pub(super) fn prepare_pdf(&mut self, path: &Path) -> (PdfWindow, Task<pdf_window::Message>) {
        let (mut pdf, opening) = PdfWindow::open(path.to_path_buf());
        if self.places.enabled() {
            pdf.restore_reading_place(self.places.get_or_folder_zoom(path));
        }
        self.configure_pdf(&mut pdf);
        (pdf, opening)
    }

    pub(super) fn configure_pdf(&self, pdf: &mut PdfWindow) {
        pdf.set_markup_tools(self.settings.markup_tools.unwrap_or_default());
        pdf.set_color_prefs(self.color_prefs());
        let _ = pdf.set_live_text_enabled(self.settings.live_text_ocr);
        pdf.set_selection_pill_enabled(self.settings.selection_pill);
        let _ = pdf.set_width_margins(self.settings.width_margins);
        pdf.set_fresh_defaults(
            self.fresh_paper(),
            match self.settings.pdf_layout {
                settings::PdfLayout::OnePage => prev::pdf::layout::ViewMode::Continuous,
                settings::PdfLayout::TwoPages => prev::pdf::layout::ViewMode::TwoPages,
            },
        );
        self.apply_shell_prefs(pdf);
        pdf.set_toolbar_settings(&self.settings);
    }

    pub(super) fn prepare_markdown(
        &mut self,
        path: &Path,
    ) -> (MarkdownWindow, Task<markdown::Message>) {
        let (mut document, loading) = MarkdownWindow::open(path.to_path_buf());
        if self.places.enabled()
            && let Some(place) = self.places.get(path)
        {
            document
                .restore_outline(place.sidebar == Some(prev_store::places::SavedSidebar::Outline));
        }
        document.set_reading_preferences(
            self.settings.markdown_text_size,
            self.settings.markdown_full_width,
        );
        document.set_selection_pill_enabled(self.settings.selection_pill);
        document.paper = self.fresh_paper();
        self.apply_shell_prefs(&mut document);
        (document, loading)
    }

    /// Settings → Reading's Default Paper.
    fn fresh_paper(&self) -> prev::pdf::PaperMode {
        use prev::pdf::PaperMode;
        match self.settings.default_paper {
            settings::DefaultPaper::Original => PaperMode::Original,
            settings::DefaultPaper::Night => PaperMode::Night,
            settings::DefaultPaper::Hearth => PaperMode::Hearth,
        }
    }

    pub fn open_file_in(
        &mut self,
        path: PathBuf,
        kind: Result<Option<FileKind>, String>,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        if matches!(kind, Ok(Some(FileKind::Pdf))) {
            let (pdf, opening) = self.prepare_pdf(&path);
            return self.place_reader(
                Document {
                    pdf: Some(Box::new(pdf)),
                    ..Document::new(path, kind)
                },
                target,
                opening,
                Message::Pdf,
            );
        }
        if matches!(kind, Ok(Some(FileKind::Markdown))) {
            let (document, loading) = self.prepare_markdown(&path);
            return self.place_reader(
                Document {
                    markdown: Some(Box::new(document)),
                    ..Document::new(path, kind)
                },
                target,
                loading,
                Message::Markdown,
            );
        }
        self.insert_document(Content::Document(Document::new(path, kind)), target)
    }

    pub fn pdf_mut(&mut self, id: DocId) -> Option<&mut PdfWindow> {
        self.tab_mut(id)?.pdf_mut()
    }

    /// Runs a PDF window update and applies the window changes it asks for.
    pub fn with_pdf(
        &mut self,
        id: DocId,
        run: impl FnOnce(&mut PdfWindow) -> Task<pdf_window::Message>,
    ) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        let before = pdf.markup_tools();
        let task = run(pdf).map(move |message| Message::Pdf(id, message));
        let tools = pdf.markup_tools();
        let place = pdf.take_reading_place_change();
        let started = pdf.take_drag_started();
        let effects = pdf.take_effects();
        let task = if tools != before {
            Task::batch([task, self.save_and_broadcast_markup_tools(tools)])
        } else {
            task
        };
        self.follow_drag(id, started);
        let effect_tasks: Vec<_> = effects
            .into_iter()
            .map(|effect| match effect {
                Effect::EnterFullscreen => self.set_fullscreen(window, Some(true)),
                Effect::LeaveFullscreen => self.set_fullscreen(window, Some(false)),
                Effect::ToSidebar(..) => Task::none(),
            })
            .collect();
        let place = place.map_or_else(Task::none, |place| self.schedule_place(id, place));
        Task::batch([task, place].into_iter().chain(effect_tasks))
    }

    pub fn tab_showing(&self, path: &Path) -> Option<DocId> {
        self.tabs_showing_or_renaming(path).next()
    }

    /// As [`Self::tab_showing`], but the tab in front when it shows the file
    /// too: of a file's tabs, only that one can hold text still being typed.
    pub fn front_tab_showing(&self, path: &Path) -> Option<DocId> {
        let front = self.front_doc();
        self.tabs_showing_or_renaming(path)
            .find(|&doc| Some(doc) == front)
            .or_else(|| self.tab_showing(path))
    }

    pub(super) fn front_doc(&self) -> Option<DocId> {
        self.focused.and_then(|id| self.active(id))
    }

    fn tabs_showing_or_renaming<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = DocId> + 'a {
        tabs_showing(&self.windows, path, move |target| {
            target == path
                || prev_store::paths::canonical(target) == prev_store::paths::canonical(path)
        })
    }

    pub fn new_tab(&mut self, content: Content) -> Tab {
        let id = DocId(self.next_doc);
        self.next_doc = self
            .next_doc
            .checked_add(1)
            .expect("document IDs exhausted");
        Tab {
            id,
            content,
            notice: None,
            assistant: None,
        }
    }

    pub fn locate(&self, doc: DocId) -> Option<(window::Id, usize)> {
        self.windows.iter().find_map(|(&id, window)| {
            window
                .tabs
                .iter()
                .position(|tab| tab.id == doc)
                .map(|index| (id, index))
        })
    }

    pub fn tab(&self, doc: DocId) -> Option<&Tab> {
        let (id, index) = self.locate(doc)?;
        Some(&self.windows[&id].tabs[index])
    }

    pub fn tab_mut(&mut self, doc: DocId) -> Option<&mut Tab> {
        let (id, index) = self.locate(doc)?;
        Some(&mut self.windows.get_mut(&id)?.tabs[index])
    }

    pub fn active(&self, id: window::Id) -> Option<DocId> {
        Some(self.windows.get(&id)?.active_tab().id)
    }

    #[cfg(headless)]
    pub fn doc(&self, id: window::Id) -> DocId {
        self.active(id).expect("window has an active tab")
    }

    pub fn all_docs(&self) -> Vec<DocId> {
        self.windows
            .values()
            .flat_map(|window| &window.tabs)
            .map(|tab| tab.id)
            .collect()
    }

    pub(super) fn strip_action(
        &mut self,
        id: window::Id,
        message: tabs::StripMessage,
    ) -> Task<Message> {
        use tabs::StripMessage;
        let doc = match &message {
            StripMessage::Select(doc)
            | StripMessage::Close(doc)
            | StripMessage::Context(doc, _)
            | StripMessage::PlusHover(doc)
            | StripMessage::PlusTogglePin(doc)
            | StripMessage::PlusClose(doc)
            | StripMessage::OpenRecent(doc, _)
            | StripMessage::OpenFinder(doc)
            | StripMessage::Scroll(doc, _)
            | StripMessage::DragOut { doc, .. }
            | StripMessage::Reorder { doc, .. }
            | StripMessage::Carry { doc, .. } => *doc,
        };
        if self.locate(doc).is_none_or(|(owner, _)| owner != id)
            || !self.keyboard_layer(id, &self.windows[&id]).reading()
        {
            return Task::none();
        }
        match message {
            StripMessage::Select(_) => {
                let kept = self.windows.get_mut(&id).and_then(|window| {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                    window.strip.kept_scroll.take()
                });
                let task = self.select(id, doc);
                // A tab pressed wholly in view: the row stays where it
                // was, the tab under the pointer.
                if let Some((pressed, scroll)) = kept
                    && pressed == doc
                    && let Some(window) = self.windows.get_mut(&id)
                    // Unless its page took an end of the row, and it with it.
                    && window.page_mark(doc).is_none()
                {
                    window.strip.scroll = scroll;
                    window.strip.follow_active = false;
                }
                task
            }
            StripMessage::Close(_) => {
                self.close_plus_menu(id);
                self.begin_tab_close(doc, false)
            }
            StripMessage::PlusHover(_) => {
                if let Some(window) = self.windows.get_mut(&id)
                    && window.active_tab().id == doc
                    && window.strip.plus_menu == tabs::PlusMenu::Closed
                {
                    window.strip.plus_menu = tabs::PlusMenu::Hover;
                }
                Task::none()
            }
            StripMessage::PlusTogglePin(_) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = match window.strip.plus_menu {
                        tabs::PlusMenu::Pinned => tabs::PlusMenu::Closed,
                        tabs::PlusMenu::Closed | tabs::PlusMenu::Hover => tabs::PlusMenu::Pinned,
                    };
                }
                Task::none()
            }
            StripMessage::PlusClose(_) => {
                self.close_plus_menu(id);
                Task::none()
            }
            StripMessage::OpenRecent(_, path) => {
                self.close_plus_menu(id);
                self.open_from(vec![path], OpenFrom::NewTab(id))
            }
            StripMessage::OpenFinder(_) => {
                self.close_plus_menu(id);
                self.perform(doc, Action::NewTab)
            }
            StripMessage::DragOut { from, to, .. } => self.drag_tab_out(id, doc, from, to),
            StripMessage::Reorder { to, .. } => self.reorder_tab(doc, to),
            StripMessage::Carry { at, grab, .. } => self.carry_tab(id, doc, at, grab),
            StripMessage::Scroll(_, offset) => {
                if self.active(id) == Some(doc) {
                    let strip = &mut self.windows.get_mut(&id).unwrap().strip;
                    strip.scroll = offset;
                    strip.follow_active = false;
                }
                Task::none()
            }
            StripMessage::Context(_, at) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.menu = Some(WindowMenu {
                        at,
                        target: WindowMenuTarget::Tab(doc),
                    });
                }
                Task::none()
            }
        }
    }

    fn close_plus_menu(&mut self, id: window::Id) {
        if let Some(window) = self.windows.get_mut(&id) {
            window.strip.plus_menu = tabs::PlusMenu::Closed;
        }
    }

    /// The open Start or tab menu over `body`, drawn as the readers' are.
    pub(super) fn window_menu_view<'a>(
        &'a self,
        id: window::Id,
        window: &'a Window,
        body: Element<'a, Message>,
    ) -> Element<'a, Message> {
        use ui::reading::ContextRow;
        if let Some(WindowMenu {
            at,
            target: WindowMenuTarget::Files(menu),
        }) = &window.menu
        {
            return self.paste_menu(id, body, *at, menu);
        }
        let item = |icon, label: String, hint: Option<String>, pick: Option<WindowPick>| {
            ContextRow::Item {
                icon,
                label,
                hint: hint.unwrap_or_default(),
                message: pick.map(|pick| Message::WindowMenu(id, Some(pick))),
            }
        };
        // The ways to open the files picked on Start together,
        // the saved one marked with the Return key that also uses it.
        let several = move |count: usize, verb: bool| {
            use settings::OpenSeveral::{SeparateWindows, SplitView, Tabs};
            [
                (
                    Icon::Stacks,
                    Tabs,
                    if verb {
                        prev::fl!("app-start-menu-open-tabs")
                    } else {
                        prev::fl!("app-start-open-in-tabs")
                    },
                ),
                (
                    Icon::TwoPager,
                    SplitView,
                    if verb {
                        prev::fl!("app-start-menu-open-split")
                    } else {
                        prev::fl!("app-start-open-in-split")
                    },
                ),
                (
                    Icon::OpenInNew,
                    SeparateWindows,
                    if verb {
                        prev::fl!("app-start-menu-open-windows")
                    } else {
                        prev::fl!("app-start-open-in-windows")
                    },
                ),
            ]
            .map(|(icon, how, label)| {
                item(
                    icon,
                    label,
                    (how == self.settings.open_several).then(|| "↩".to_owned()),
                    (how != SplitView || count == 2).then_some(WindowPick::OpenSeveral(how)),
                )
            })
            .into_iter()
            .collect::<Vec<_>>()
        };
        let picked = self.start_several(id).unwrap_or_default();
        let rows = move || match window.menu.as_ref().map(|menu| &menu.target) {
            Some(WindowMenuTarget::StartSeveral) => several(picked.len(), false),
            Some(WindowMenuTarget::Start(target)) => {
                let open = if picked.contains(&target.path) {
                    several(picked.len(), true)
                } else {
                    vec![item(
                        Icon::FileOpen,
                        prev::fl!("app-start-menu-open"),
                        None,
                        Some(WindowPick::Open),
                    )]
                };
                open.into_iter()
                    .chain([
                        item(
                            Icon::FolderOpen,
                            prev::fl!("app-start-menu-reveal"),
                            shortcuts::label(Action::RevealInFinder),
                            Some(WindowPick::Reveal),
                        ),
                        ContextRow::Divider,
                        item(
                            Icon::Remove,
                            prev::fl!("app-start-menu-remove"),
                            None,
                            Some(WindowPick::Remove),
                        ),
                        item(
                            Icon::Delete,
                            "Move to Trash".to_owned(),
                            None,
                            Some(WindowPick::Trash),
                        ),
                    ])
                    .collect()
            }
            Some(WindowMenuTarget::Tab(doc)) => {
                let mut rows = vec![
                    item(
                        Icon::Close,
                        prev::fl!("menu-close-tab"),
                        shortcuts::label(Action::CloseWindow),
                        (!self.closing.contains_key(doc)).then_some(WindowPick::CloseTab),
                    ),
                    item(
                        Icon::Stacks,
                        prev::fl!("menu-close-other-tabs"),
                        None,
                        (window.tabs.len() > 1).then_some(WindowPick::CloseOtherTabs),
                    ),
                ];
                // A tab showing a file, as a file on Start has it; a Start
                // tab has no file to show.
                let document = window
                    .tabs
                    .iter()
                    .find(|tab| tab.id == *doc)
                    .filter(|tab| matches!(tab.content, Content::Document(_)));
                if document.is_some() {
                    rows.extend([
                        ContextRow::Divider,
                        item(
                            Icon::FolderOpen,
                            prev::fl!("menu-reveal"),
                            shortcuts::label(Action::RevealInFinder),
                            self.tab_file(id, *doc).map(|_| WindowPick::Reveal),
                        ),
                    ]);
                }
                rows
            }
            Some(WindowMenuTarget::Files(_)) | None => Vec::new(),
        };
        ui::reading::context_menu_escape(
            body,
            window.menu.as_ref().map(|menu| menu.at),
            rows,
            220.,
            Message::WindowMenu(id, None),
            Message::WindowMenuEscape(id),
        )
    }

    /// The file tab `doc` of window `id` shows, for its menu's Show in
    /// Finder: the right-clicked tab's own file, in front or not.
    pub fn tab_file(&self, id: window::Id, doc: DocId) -> Option<&Path> {
        self.windows
            .get(&id)?
            .tabs
            .iter()
            .find(|tab| tab.id == doc)?
            .content
            .share_path(false)
    }

    /// Runs the command chosen from a window's Start or tab menu, which
    /// then closes, through the same steps as the keys and menu bar.
    pub(super) fn window_menu_pick(
        &mut self,
        id: window::Id,
        pick: Option<WindowPick>,
    ) -> Task<Message> {
        use prev::recents_macos;
        let Some(menu) = self
            .windows
            .get_mut(&id)
            .and_then(|window| window.menu.take())
        else {
            return Task::none();
        };
        let Some(pick) = pick else {
            return Task::none();
        };
        let window = &self.windows[&id];
        match menu.target {
            WindowMenuTarget::Files(menu) => self.paste_pick(menu, pick),
            WindowMenuTarget::Start(target) => {
                if window.settings_open || !matches!(window.active_tab().content, Content::Start(_))
                {
                    return Task::none();
                }
                match pick {
                    WindowPick::Open => self.update_inner(target.open(id)),
                    WindowPick::OpenSeveral(how) => self.start_open_several(id, Some(how)),
                    WindowPick::Reveal => {
                        recents_macos::reveal(&target.path);
                        Task::none()
                    }
                    WindowPick::Remove => self.forget_recents(&[target.path]),
                    WindowPick::Trash => self.trash_from_start(id, Some(target.path)),
                    WindowPick::CloseTab
                    | WindowPick::CloseOtherTabs
                    | WindowPick::Paste
                    | WindowPick::NewWindow
                    | WindowPick::AddPages
                    | WindowPick::Combine => Task::none(),
                }
            }
            WindowMenuTarget::StartSeveral => match pick {
                WindowPick::OpenSeveral(how) => self.start_open_several(id, Some(how)),
                _ => Task::none(),
            },
            WindowMenuTarget::Tab(doc) => {
                if !window.tabs.iter().any(|tab| tab.id == doc) {
                    return Task::none();
                }
                match pick {
                    WindowPick::CloseTab if !self.closing.contains_key(&doc) => {
                        self.begin_tab_close(doc, false)
                    }
                    WindowPick::CloseOtherTabs => {
                        let others: Vec<_> = window
                            .tabs
                            .iter()
                            .filter(|tab| tab.id != doc)
                            .map(|tab| tab.id)
                            .collect();
                        Task::batch(
                            others
                                .into_iter()
                                .map(|doc| self.begin_tab_close(doc, false)),
                        )
                    }
                    WindowPick::Reveal => {
                        if let Some(path) = self.tab_file(id, doc) {
                            recents_macos::reveal(path);
                        }
                        Task::none()
                    }
                    _ => Task::none(),
                }
            }
        }
    }

    pub fn select(&mut self, id: window::Id, doc: DocId) -> Task<Message> {
        let Some((owner, index)) = self.locate(doc) else {
            return Task::none();
        };
        if owner != id || self.active(id) == Some(doc) {
            return Task::none();
        }
        let Some(old) = self.active(id) else {
            return Task::none();
        };
        let settle = self.settle_leaving(old);
        let window = self.windows.get_mut(&id).unwrap();
        window.active_tab_mut().set_pdf_active(false);
        window.strip.plus_menu = tabs::PlusMenu::Closed;
        window.active = index;
        window.selected_in_pair(old);
        // Returning to a photo invalidates its earlier discard.
        window
            .confirmed_photo_closes
            .retain(|confirmed| *confirmed != doc);
        let fullscreen = window.fullscreen;
        let inside = window.pointer_inside;
        let tab = window.active_tab_mut();
        tab.set_fullscreen(fullscreen);
        tab.set_pointer_inside(inside);
        tab.set_pdf_active(true);
        window.strip.show_active();
        let chrome = self.sync_title_bar(id, false);
        Task::batch([settle, chrome])
    }

    /// Settles tab `doc` as it stops being shown, by a switch to another
    /// tab or a move to another window: text being typed in it (a grade in
    /// a form field, a note) goes into the document, which saves it as
    /// usual, and gestures and popovers under way end.
    pub fn settle_leaving(&mut self, doc: DocId) -> Task<Message> {
        let pdf = self.with_pdf(doc, |pdf| {
            pdf.cancel_name_popover_if_not_renaming();
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
            pdf.cancel_thumbnail_drag();
            pdf.drag_over(None);
            pdf.toolbar_focus_lost();
            let commit = pdf.commit_typing();
            // Leaving the document turns Add Note off.
            Task::batch([commit, pdf.end_note_tool()])
        });
        let photo = self.with_images(doc, ImageWindow::settle_tab);
        let markdown = self.update_markdown(doc, MarkdownWindow::leave_tab);
        Task::batch([pdf, photo, markdown])
    }

    pub(super) fn focus_doc(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        // A duplicate open or a recovery prompt must be visible when
        // the window comes forward, even if Settings covered it.
        if self.shortcut_editor.active() == Some(id) {
            self.shortcut_editor.cancel();
        }
        self.windows.get_mut(&id).unwrap().settings_open = false;
        Task::batch([self.select(id, doc), tools::bring_forward(id)])
    }

    pub(super) fn focus_opened_doc(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = self.windows.get_mut(&id).unwrap();
        if window.native_open {
            return self.focus_doc(doc);
        }
        window.focus_on_open = true;
        self.select(id, doc)
    }

    pub(super) fn update_markdown(
        &mut self,
        id: DocId,
        update: impl FnOnce(&mut MarkdownWindow) -> Task<markdown::Message>,
    ) -> Task<Message> {
        let destination = prev::ask::Destination::from_settings(&self.settings);
        let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) else {
            return Task::none();
        };
        let Some(markdown) = document.markdown.as_deref_mut() else {
            return Task::none();
        };
        markdown.ask_destination = destination;
        let before = markdown.reading_preferences();
        let task = update(markdown);
        if document.path != markdown.path() {
            let path = markdown.path().to_owned();
            let left = std::mem::replace(&mut document.path, path.clone());
            // Back or a link may return to a file still open in another tab.
            // Rejoin its writer before accepting further edits.
            let mut reader = document.markdown.take().unwrap();
            let canonical = prev_store::paths::canonical(&path);
            if let Some(owner) = self.windows.values().flat_map(|w| &w.tabs).find_map(|tab| {
                let Content::Document(d) = &tab.content else {
                    return None;
                };
                let other = d.markdown.as_deref()?;
                (prev_store::paths::canonical(other.path()) == canonical).then_some(other)
            }) {
                reader.share_edits_with(owner);
                self.has_linked_views = true;
            }
            if let Some(Content::Document(document)) = self.tab_mut(id).map(|t| &mut t.content) {
                document.markdown = Some(reader);
            }
            // A place still waiting to be written belongs to the note left.
            self.queue_place(id, &left);
        }
        self.save_markdown_preferences(id, before);
        let task = task.map(move |message| Message::Markdown(id, message));
        match self.hand_over_size(id) {
            Some(beside) => Task::batch([task, beside]),
            None => task,
        }
    }

    pub(super) fn save_markdown_preferences(&mut self, id: DocId, before: (u8, bool)) {
        let Some((size, full)) = self
            .markdown_mut(id)
            .map(|window| window.reading_preferences())
        else {
            return;
        };
        if (size, full) == before {
            return;
        }
        if size != before.0 {
            self.settings.markdown_text_size = size;
        }
        if full != before.1 {
            self.settings.markdown_full_width = full;
        }
        self.save_settings_if_writable();
    }
}
