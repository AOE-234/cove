use super::*;

impl Prev {
    pub fn menu_state(&self) -> prev::menu_macos::MenuState {
        let mut state = self.window_menu_state();
        let front = self
            .focused
            .and_then(|id| self.windows.get(&id))
            .or_else(|| self.windows.values().next());
        state.fullscreen = front.is_some_and(|window| window.fullscreen);
        if state.dialog_open {
            return state;
        }
        if front.is_some_and(|window| window.active_tab().typing_in_own_field()) {
            state.edits = Default::default();
        }
        state.reopen_closed = self.can_reopen_closed();
        state.merge_windows = !state.settings_open && self.can_merge_windows();
        state.trash = front.is_some_and(|window| self.can_trash_front(window));
        state
    }

    pub(super) fn window_menu_state(&self) -> prev::menu_macos::MenuState {
        use prev::menu_macos::{FolderSwitches, MenuState};
        let Some((&id, window)) = self
            .focused
            .and_then(|id| self.windows.get_key_value(&id))
            .or_else(|| self.windows.iter().next())
        else {
            return MenuState::default();
        };
        let multiple_tabs = window.tabs.len() > 1;
        let layer = self.keyboard_layer(id, window);
        if !layer.reading() {
            return MenuState {
                has_window: true,
                multiple_tabs,
                settings_open: layer == KeyboardLayer::Settings,
                dialog_open: layer != KeyboardLayer::Settings,
                ..Default::default()
            };
        }
        match &window.active_tab().content {
            Content::Start(_) => MenuState {
                has_window: true,
                multiple_tabs,
                find: !self.recent().is_empty(),
                ..Default::default()
            },
            Content::Document(document) => {
                let peer = window
                    .zoom_peer(window.active_tab().id)
                    .map(Tab::zoom_state);
                let peer_zoom = peer.map(|zoom| zoom.is_some());
                let text_box = |v: &prev::pdf::viewer::PdfViewer| {
                    let typing = v.edit.text.as_ref();
                    typing
                        .is_some_and(|t| t.annotation.kind == prev_pdf::annotation::Kind::FreeText)
                };
                let reading = |mut own: ui::reading::controls::Reading| {
                    if let Some(peer) = peer {
                        own.locks.zoom = peer.is_some_and(|zoom| zoom.locked);
                    }
                    own
                };
                let folder_bar = document.folder().map(|f| f.prefs.mode);
                let folder_edge = document.folder().map(|f| f.prefs.edge);
                let folder_switches = document.folder().map(|f| FolderSwitches {
                    sidebar: f.prefs.sidebar,
                    checkmarks: f.prefs.checkmarks,
                    skip: f.prefs.skip,
                });
                let folder_steps = [false, true]
                    .map(|on| document.folder().is_some_and(|f| f.neighbor(on).is_some()));
                if let Some(pdf) = &document.pdf {
                    let ready = pdf.has_document();
                    let sidebars = ready && !pdf.in_slideshow();
                    MenuState {
                        has_window: true,
                        fullscreen: false,
                        folder_bar,
                        folder_edge,
                        folder_switches,
                        folder_steps,
                        multiple_tabs,
                        merge_windows: false,
                        reopen_closed: false,
                        settings_open: false,
                        dialog_open: false,
                        save: ready,
                        rename: ready,
                        reveal: true,
                        revert_to: pdf.can_revert(),
                        // Set for every window by `menu_state`.
                        trash: false,
                        export: ready,
                        export_image: false,
                        print: pdf.can_print(),
                        edits: pdf.undo_state(),
                        find: ready,
                        find_steps: ready,
                        show_all_results: sidebars && !pdf.is_image_mode(),
                        hide_sidebar: sidebars && pdf.sidebar().is_some(),
                        thumbnails: sidebars,
                        contents: sidebars,
                        notes: sidebars,
                        bookmarks: sidebars,
                        zoom: ready,
                        peer_zoom,
                        reading: reading(pdf.reading),
                        horizontal: true,
                        inspector: ready,
                        slideshow: ready,
                        laser_pointer: ready,
                        split_view: ready,
                        paper: pdf
                            .viewer()
                            .filter(|_| ready && !pdf.is_image_mode())
                            .map(|v| v.paper_mode()),
                        two_pages: pdf
                            .viewer()
                            .filter(|_| ready && !pdf.is_image_mode())
                            .map(|v| v.mode == prev::pdf::layout::ViewMode::TwoPages),
                        margins: (ready && !pdf.is_image_mode())
                            .then_some(self.settings.width_margins),
                        backdrop: None,
                        markdown_width: None,
                        formatting: pdf.viewer().is_some_and(text_box),
                        hand: pdf.viewer().is_some_and(|v| v.hand_active()),
                        active_tool: pdf.viewer().and_then(|v| v.active_markup_tool()),
                        markdown_linkable: false,
                        split_active: pdf.active_split(),
                        linked: pdf.active_split().is_some() && pdf.reading.linked.enabled,
                        delete_pages: ready && pdf.can_delete_pages(),
                        target_pages: pdf.viewer().map_or(0, |v| v.target_pages().len()),
                        paste_pages: ready && pdf.can_paste_pages(),
                        redact: ready && pdf.can_apply_redactions(),
                        customize_toolbar: pdf.can_customize_toolbar(),
                        history: ready,
                        pages: ready,
                        go_to_page: ready,
                        bookmark: ready,
                        bookmarked: !pdf.is_image_mode()
                            && pdf.viewer().is_some_and(|viewer| {
                                pdf.bookmarks().iter().any(|b| b.page == viewer.current)
                            }),
                        markup: ready,
                        rotate: ready,
                        flip: false,
                        crop: pdf.can_crop(),
                        insert_pages: ready,
                        recognize_text: ready,
                        adjust_color: false,
                        tips: ready,
                    }
                } else if let Some(md) = &document.markdown {
                    let has_content = md.has_content();
                    MenuState {
                        has_window: true,
                        folder_bar,
                        folder_edge,
                        folder_switches,
                        folder_steps,
                        multiple_tabs,
                        // Save writes typing that isn't saved yet, and
                        // nothing otherwise.
                        save: md.has_unsaved_edits() && !md.is_saving(),
                        edits: md.undo_state(),
                        rename: true,
                        reveal: true,
                        export: has_content,
                        export_image: true,
                        print: has_content,
                        find: true,
                        find_steps: true,
                        show_all_results: true,
                        hide_sidebar: md.sidebar_shown(),
                        contents: md.has_headings() && !md.is_editing(),
                        zoom: true,
                        peer_zoom,
                        reading: reading(md.reading),
                        markdown_width: Some(md.reading_preferences().1),
                        formatting: md.formatting(),
                        revert_to: md.can_revert(),
                        hand: md.pan_mode(),
                        history: has_content,
                        split_view: true,
                        split_active: md.active_split(),
                        markdown_linkable: md.split_view_active() && !md.is_editing(),
                        linked: md.reading.linked.enabled && !md.is_editing(),
                        paper: (!md.is_editing()).then_some(md.paper),
                        laser_pointer: !md.is_editing(),
                        inspector: true,
                        tips: true,
                        ..Default::default()
                    }
                } else if let Some(images) = &document.images {
                    let svg = images.is_current_svg();
                    let ready = images.is_current_ready();
                    let edit = images.can_edit_without_markup();
                    let turn = images.can_rotate_or_flip();
                    let multi = images.has_multiple();
                    MenuState {
                        has_window: true,
                        folder_bar,
                        folder_edge,
                        folder_switches,
                        folder_steps,
                        multiple_tabs,
                        find: ready,
                        find_steps: ready,
                        save: images.can_save_current(),
                        rename: images.current_file_available(),
                        reveal: images.current_file_available(),
                        revert_to: ready && !svg,
                        export: ready,
                        export_image: svg,
                        print: ready,
                        edits: images.undo_state(),
                        hide_sidebar: images.filmstrip_shown(),
                        thumbnails: multi,
                        zoom: ready,
                        peer_zoom,
                        reading: reading(images.reading),
                        horizontal: true,
                        inspector: images.current_file_available(),
                        pages: multi,
                        hand: images.hand_active(),
                        active_tool: images
                            .agent_markup()
                            .and_then(|(_, viewer, _)| viewer?.active_markup_tool()),
                        formatting: images
                            .agent_markup()
                            .and_then(|(_, viewer, _)| viewer)
                            .is_some_and(text_box),
                        markup: images.can_mark_up(),
                        rotate: images.can_rotate(),
                        flip: turn,
                        crop: !svg && edit,
                        adjust_color: !svg && edit,
                        backdrop: Some(images.backdrop()),
                        split_view: ready,
                        split_active: images.active_split(),
                        linked: images.reading.linked.enabled,
                        laser_pointer: ready,
                        tips: true,
                        ..Default::default()
                    }
                } else {
                    MenuState {
                        has_window: true,
                        folder_bar,
                        folder_edge,
                        folder_switches,
                        folder_steps,
                        multiple_tabs,
                        ..Default::default()
                    }
                }
            }
        }
    }

    pub(super) fn refresh_share_customizer_entries(&mut self) {
        self.share_customizer_entries = prev::share_macos::customizer_entries(
            &self.settings.share_apps,
            &self.settings.share_order,
        );
        for entry in &self.share_customizer_entries {
            match &entry.app_path {
                Some(path) if entry.present => {
                    let _ = prev::share_macos::app_icon_handle(path);
                }
                Some(_) => {}
                None => {
                    let _ = prev::share_macos::service_icon_handle(&entry.id);
                }
            }
        }
    }

    pub fn recent_menu_entries(&self) -> Vec<(String, PathBuf)> {
        self.recent_files
            .iter()
            .take(7)
            .map(|file| {
                let name = file
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file.path.display().to_string());
                (name, file.path.clone())
            })
            .collect()
    }

    pub(super) fn broadcast_recent_files(&mut self) {
        let entries = self.recent_menu_entries();
        self.for_each_doc_mut(|doc| doc.set_recent_files(entries.clone()));
    }

    pub(super) fn handle_open_file_request(
        &mut self,
        id: DocId,
        request: prev::ui::reading::open_menu::OpenRequest,
    ) -> Task<Message> {
        use prev::ui::reading::open_menu::{OpenRequest, OpenTarget};
        if !self.document_keyboard_available(id) {
            return Task::none();
        }
        let window_id = self.locate(id).map(|(wid, _)| wid);
        match request {
            OpenRequest::Recent(OpenTarget::NewTab, path) => {
                let from = window_id.map_or(OpenFrom::External, OpenFrom::NewTab);
                self.open_from(vec![path], from)
            }
            OpenRequest::Recent(OpenTarget::NewWindow, path) => {
                self.open_from(vec![path], OpenFrom::NewWindow)
            }
            OpenRequest::Finder(OpenTarget::NewTab) => {
                let from = window_id.map_or(OpenFrom::External, OpenFrom::NewTab);
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(from, id, result)
                })
            }
            OpenRequest::Finder(OpenTarget::NewWindow) => {
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(OpenFrom::NewWindow, id, result)
                })
            }
        }
    }

    pub(super) fn save_share_apps(&mut self, apps: Vec<PathBuf>) {
        if apps != self.settings.share_apps {
            let previous = std::mem::replace(&mut self.settings.share_apps, apps);
            self.save_checked_settings();
            if self.settings_error.is_some() {
                self.settings.share_apps = previous;
            }
        }
    }

    pub(super) fn non_pdf_bar_pressed(&self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = &self.windows[&id];
        if window.active_tab().id != doc || window.fullscreen || window.settings_open {
            return Task::none();
        }
        with_live_title_bar(id, |handle| {
            prev::title_bar_macos::reading_bar_pressed(handle);
            Message::Nothing
        })
    }

    /// Offers the photo's file, or a copy once one with its marks is made.
    pub(super) fn share_photo(&mut self, doc: DocId) -> Task<Message> {
        match (self.images_mut(doc)).and_then(prev::image::window::ImageWindow::prepare_share) {
            Some(task) => task.map(move |message| Message::Image(doc, message)),
            None => self.non_pdf_share_menu(doc),
        }
    }

    pub(super) fn non_pdf_share_menu(&self, doc: DocId) -> Task<Message> {
        if let Some((id, _)) = self.locate(doc) {
            let window = &self.windows[&id];
            if self.keyboard_layer(id, window) == KeyboardLayer::Reader
                && window.active_tab().id == doc
                && let Some(surface) = window.surface
                && window.active_tab().content.share_path(false).is_some()
            {
                prev::menu_macos::present_share_menu(
                    surface,
                    Some(prev::title_bar_macos::PDF_BAR_HEIGHT),
                );
            }
        }
        Task::none()
    }
}
