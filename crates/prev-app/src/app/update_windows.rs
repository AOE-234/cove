use super::*;

impl Prev {
    pub(super) fn on_window_unfocused(&mut self, id: window::Id) -> Task<Message> {
        if let Some(window) = self.windows.get_mut(&id) {
            if window.drag_accepted {
                window.clear_file_drag();
            } else {
                window.file_split = None;
            }
        }
        if let Some(start) = self.start_mut(id) {
            start.pressed = None;
        }
        let Some(doc) = self.active(id) else {
            return Task::none();
        };
        if self.focused == Some(id) {
            self.modifiers = Modifiers::empty();
            self.control = false;
            prev::dnd::set_prefer_move(false);
        }
        if let Some(images) = self.images_mut(doc) {
            images.set_modifiers(Modifiers::empty());
        }
        let mut tasks = Vec::new();
        if self
            .window_drop
            .as_ref()
            .is_some_and(|d| d.source == id || d.armed == Some(id))
        {
            tasks.push(self.cancel_window_drop());
        }
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.set_modifiers(Modifiers::empty());
            if pdf.has_sibling_tabs() {
                tasks.push(pdf.commit_typing().map(move |m| Message::Pdf(doc, m)));
            }
            pdf.dismiss_selection_pill();
            pdf.toolbar_focus_lost();
            pdf.cancel_thumbnail_drag();
            pdf.cancel_note_gesture();
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
            if pdf.viewer().is_some_and(|v| v.eraser_active()) {
                tasks.push(
                    pdf.update(pdf_window::Message::Viewer(
                        prev::pdf::viewer::PdfMessage::CancelPress,
                    ))
                    .map(move |m| Message::Pdf(doc, m)),
                );
            }
        }
        if let Some(md) = self.markdown_mut(doc) {
            md.set_modifiers(Modifiers::empty());
            md.dismiss_selection_pill();
        }
        Task::batch(tasks)
    }

    pub(super) fn on_window_focused(&mut self, id: window::Id) -> Task<Message> {
        if let Some(previous) = self.focused.filter(|old| *old != id)
            && let Some(doc) = self.active(previous)
            && let Some(pdf) = self.pdf_mut(doc)
        {
            pdf.toolbar_focus_lost();
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
        }
        self.focused = Some(id);
        self.focus_order.retain(|&window| window != id);
        self.focus_order.push(id);
        let chrome = self.sync_title_bar(id, false);
        let refreshed = if self
            .windows
            .get(&id)
            .is_some_and(|window| matches!(window.active_tab().content, Content::Start(_)))
        {
            self.refresh_recent_files()
        } else {
            Task::none()
        };
        let refreshed = Task::batch([refreshed, chrome]);
        let refreshed = Task::batch([refreshed, self.focus_start(id, false)]);
        // Back from the system's own dialogs or settings, where the
        // default app may have changed.
        if self
            .windows
            .get(&id)
            .is_some_and(|window| window.settings_open)
        {
            Task::batch([refreshed, refresh_default_app_status()])
        } else {
            refreshed
        }
    }

    pub(super) fn on_window_opened(&mut self, id: window::Id) -> Task<Message> {
        // A tab let go into a window of its own: its picture has
        // become that window.
        if self
            .drag_preview
            .as_ref()
            .is_some_and(|preview| preview.awaiting_window)
        {
            self.close_preview();
        }
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        window.native_open = true;
        let focus = if std::mem::take(&mut window.focus_on_open) {
            tools::bring_forward(id)
        } else {
            Task::none()
        };
        Task::batch([
            focus,
            self.arrived(id),
            self.focus_start(id, false),
            window::run(id, |window| {
                let surface = native_view(window);
                if let Some(handle) = surface {
                    prev::dnd::register(handle);
                }
                surface
            })
            .map(move |surface| Message::SurfaceKnown(id, surface)),
            window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale)),
            fit_to_monitor(id),
            window::position(id).map(move |at| Message::Moved(id, at)),
        ])
    }

    pub(super) fn on_moved(&mut self, id: window::Id, at: Option<iced::Point>) -> Task<Message> {
        let mut before = None;
        if let Some(window) = self.windows.get_mut(&id)
            && at.is_some()
        {
            before = window.position.filter(|&before| Some(before) != at);
            window.position = at;
        }
        // Moved by the user, held by its top bar.
        if before.is_some() {
            self.window_moved(id, before)
        } else {
            Task::none()
        }
    }

    pub(super) fn on_window_drop_tick(&mut self, serial: u64) -> Task<Message> {
        if self
            .window_drop
            .as_ref()
            .is_some_and(|d| d.serial == serial)
        {
            self.window_drop_tick()
        } else {
            Task::none()
        }
    }

    pub(super) fn on_monitor_size(&mut self, id: window::Id, monitor: Size) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        // A window that took the frame of the Start window it
        // replaced keeps it, even when that filled the screen.
        if window.kept_frame {
            return Task::none();
        }
        // Leave room for the Dock and menu bar. Start takes at most 80%.
        let room = if matches!(window.active_tab().content, Content::Start(_)) {
            Size::new(monitor.width * 0.8, monitor.height * 0.8)
        } else {
            Size::new(monitor.width * 0.9, monitor.height * 0.85)
        };
        if window.size.width <= room.width && window.size.height <= room.height {
            return Task::none();
        }
        let size = Size::new(
            window.size.width.min(room.width),
            window.size.height.min(room.height),
        );
        let at = iced::Point::new(
            (monitor.width - size.width) / 2.0,
            (monitor.height - size.height) / 2.0,
        );
        Task::batch([window::resize(id, size), window::move_to(id, at)])
    }

    pub(super) fn on_scale_factor(&mut self, id: window::Id, scale: f32) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        window.device_scale = scale;
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        ui::motion::set_scale_factor(scale);
        let mut tasks = Vec::new();
        tasks.push(self.sync_title_bar(id, false));
        for doc in docs {
            tasks.push(self.with_pdf(doc, |pdf| pdf.set_device_scale(scale)));
            tasks.push(self.with_images(doc, |images| images.set_device_scale(scale)));
        }
        Task::batch(tasks)
    }

    pub(super) fn on_system_theme(&mut self, mode: iced::theme::Mode) -> Task<Message> {
        // iced can report no preference at startup, after the system's
        // own light or dark is already known: keep that.
        if mode == iced::theme::Mode::None && self.system_mode != iced::theme::Mode::None {
            return Task::none();
        }
        self.system_mode = mode;
        self.refresh_theme();
        // A change of accent often comes with one of mode.
        read_system_accent()
    }

    pub(super) fn on_frame(&mut self, now: std::time::Instant) -> Task<Message> {
        let ids: Vec<_> = self
            .windows
            .values()
            .map(|window| window.active_tab().id)
            .collect();
        for id in ids {
            if let Some(md) = self.markdown_mut(id) {
                md.prune_laser(now);
            }
            if let Some(images) = self.images_mut(id) {
                images.prune_laser(now);
            }
            if let Some(pdf) = self.pdf_mut(id) {
                pdf.prune_laser(now);
            }
        }
        Task::none()
    }

    pub(super) fn on_surface_known(
        &mut self,
        id: window::Id,
        surface: Option<usize>,
    ) -> Task<Message> {
        if let Some(window) = self.windows.get_mut(&id) {
            window.surface = surface;
        }
        self.sync_title_bar(id, true)
    }

    pub(super) fn on_window_closed(&mut self, id: window::Id) -> Task<Message> {
        if self
            .windows
            .get(&id)
            .is_some_and(|window| window.closing_native)
        {
            self.remember_closed(id, None);
        }
        let Some(window) = self.windows.remove(&id) else {
            return self.exit_if_done();
        };
        self.combine_dialog
            .take_if(|dialog| dialog.window == Some(id) && !dialog.is_busy());
        if self.windows.is_empty() && !self.quit_in_progress() {
            let _ = self.remember_frame(&window);
        }
        self.focus_order.retain(|&window| window != id);
        if self.focused == Some(id) {
            self.focused = self.focus_order.last().copied();
        }
        prev_frame_timing::remove(id);
        forget_paced_window(id);
        if let Some(surface) = window.surface {
            prev::dnd::clear_file_badge(surface);
            prev::dnd::set_surface_blocked(surface, false);
        }
        let mut saves = Vec::new();
        for mut tab in window.tabs {
            self.session.forget_tab(tab.id);
            self.doc_gone(tab.id);
            self.carried.remove(&tab.id);
            self.closing.remove(&tab.id);
            self.close_prompts.remove(&tab.id);
            let doc = tab.id;
            if let Some(pdf) = tab.pdf_mut() {
                if let Some(place) = pdf.take_pending_sidebar_place() {
                    self.dirty_places.remove(&doc);
                    self.closing_places.push((pdf.path().to_owned(), place));
                } else {
                    self.stage_place(doc, pdf.path());
                }
                // A native close can arrive without CloseRequested. A field
                // still being typed has not reached the document thread yet.
                let state = pdf.save_state();
                if state == SaveState::Saved {
                    continue;
                }
                if state != SaveState::Owed || pdf.viewer().is_some_and(|v| v.page_change_pending())
                {
                    saves.push(self.recover_closed_tab(tab));
                    continue;
                }
                saves.push(pdf.commit_typing().map(move |m| Message::Pdf(doc, m)));
                let Some(write) = pdf.flush().filter(|task| task.units() > 0) else {
                    saves.push(self.recover_closed_tab(tab));
                    continue;
                };
                self.invalidate_saved_picture(pdf.path());
                self.pending_saves.insert(doc, tab);
                saves.push(write.map(move |reply| Message::FinalSaveDone(doc, reply)));
            } else if !window.closing_native
                && let Content::Document(document) = &tab.content
                && (document.save_state() != SaveState::Saved
                    || document
                        .images
                        .as_ref()
                        .is_some_and(|images| images.has_unexported_markup()))
            {
                // A requested close already asked about discarding markup.
                // An unexpected native close never gave the reader that choice.
                saves.push(self.recover_closed_tab(tab));
            }
        }
        self.submit_places();
        Task::batch(saves.into_iter().chain([self.exit_if_done()]))
    }

    pub(super) fn final_save_done(
        &mut self,
        doc: DocId,
        reply: pdf_window::Message,
    ) -> Task<Message> {
        let Some(mut tab) = self.pending_saves.remove(&doc) else {
            return Task::none();
        };
        if matches!(
            reply,
            pdf_window::Message::Saved(_, _, Ok(())) | pdf_window::Message::SavedNothing(..)
        ) {
            return self.exit_if_done();
        }
        let Some(pdf) = tab.pdf_mut() else {
            return self.recover_closed_tab(tab);
        };
        let failed = pdf.update(reply).map(move |m| Message::Pdf(doc, m));
        Task::batch([self.recover_closed_tab(tab), failed])
    }

    fn recover_closed_tab(&mut self, mut tab: Tab) -> Task<Message> {
        self.stop_closing(tab.id);
        tab.set_fullscreen(false);
        tab.set_pointer_inside(true);
        tab.set_pdf_active(true);
        let doc = tab.id;
        let opened = self.open_window_with_tab(tab);
        if self.save_state(doc) == SaveState::Failed {
            self.ask_unsaved(doc);
        }
        opened
    }

    pub(super) fn on_title_bar_double_clicked(&mut self, id: window::Id) -> Task<Message> {
        with_live_title_bar(id, |handle| {
            prev::title_bar_macos::double_clicked(handle);
            Message::Nothing
        })
    }

    pub(super) fn on_resized(&mut self, id: window::Id, size: Size) -> Task<Message> {
        if let Some(old_width) = self.windows.get(&id).map(|window| window.size.width)
            && let Some(doc) = self.active(id)
            && let Some(pdf) = self.pdf_mut(doc)
        {
            if size.width < old_width {
                pdf.toolbar_focus_lost();
            }
            pdf.resize_customizer(size.width);
        }
        if let Some(window) = self.windows.get_mut(&id) {
            // Several resizes can arrive before the native full-screen
            // transition is confirmed. Keep the frame before the first.
            if !window.fullscreen {
                window
                    .windowed_frame
                    .get_or_insert((window.size, window.position));
            }
            window.size = size;
            window.strip.show_active();
        }
        Task::batch([
            self.sync_title_bar(id, true),
            window::mode(id).map(move |mode| Message::ModeKnown(id, mode)),
        ])
    }

    pub(super) fn on_mode_known(&mut self, id: window::Id, mode: window::Mode) -> Task<Message> {
        if let Some(window) = self.windows.get_mut(&id) {
            if mode == window::Mode::Windowed {
                window.windowed_frame = None;
            }
            window.show_fullscreen(mode == window::Mode::Fullscreen);
        }
        self.sync_title_bar(id, true)
    }

    pub(super) fn on_pointer_moved(&mut self, id: window::Id, point: iced::Point) -> Task<Message> {
        let Some(doc) = self.active(id) else {
            return Task::none();
        };
        if let Some(images) = self.images_mut(doc) {
            images.pointer_at(point);
        }
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let size = window.size;
        let outside =
            point.x < 0.0 || point.y < 0.0 || point.x > size.width || point.y > size.height;
        self.with_pdf(doc, |pdf| {
            if outside {
                pdf.drag_pages_out()
            } else {
                pdf.thumbnail_drag_moved_in_window(point)
            }
        })
    }

    pub(super) fn on_file_dropped(&mut self, id: window::Id, path: PathBuf) -> Task<Message> {
        // No drop position comes with it; take the window's middle.
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let (x, y) = (window.size.width / 2.0, window.size.height / 2.0);
        if window.settings_open || (window.strip.over.get() && window.strip.bounds.get().is_some())
        {
            return Task::none();
        }
        if let Some(c) = window.choosing() {
            return self.choose(c.ticket, paired::Choice::Files(Ok(vec![path])));
        }
        let doc = window.active_tab().id;
        let dropped = prev::drag::Dropped::Files(vec![path]);
        self.drop_in(doc, x, y, prev::drag::Action::Copy, dropped, self.control)
    }

    pub(super) fn on_share_wait_over(&mut self, id: DocId, ticket: u64) -> Task<Message> {
        if let Some(wait) = &self.share_wait
            && wait.doc == id
            && wait.ticket == ticket
        {
            self.share_wait = None;
            prev::share_macos::drop_pending();
            if let Some(tab) = self.tab_mut(id) {
                tab.notice = Some(prev::fl!("app-share-still-saving"));
            }
        }
        Task::none()
    }

    pub(super) fn on_share_disk_checked(
        &mut self,
        id: DocId,
        ticket: u64,
        edits: u64,
        path: PathBuf,
        matches: bool,
    ) -> Task<Message> {
        if let Some(wait) = &mut self.share_wait
            && wait.doc == id
            && wait.ticket == ticket
        {
            wait.checking_disk = false;
            if wait.path == path
                && self.save_state(id) == SaveState::Saved
                && self.pdf_mut(id).is_some_and(|pdf| pdf.edits() == edits)
            {
                if matches {
                    self.finish_share();
                } else {
                    self.share_wait = None;
                    prev::share_macos::drop_pending();
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_close_wait_over(&mut self, id: DocId, wait: u64) -> Task<Message> {
        if self
            .closing
            .get(&id)
            .is_some_and(|closing| closing.ticket == wait)
        {
            return self.close_wait_over(id);
        }
        Task::none()
    }

    pub(super) fn on_system_quit_wait_over(&mut self, ticket: u64) -> Task<Message> {
        if self.quit_in_progress() && self.system_quit_ticket == ticket {
            if let Some(id) = self.closing.keys().next().copied() {
                return self.close_wait_over(id);
            }
            self.cancel_quit();
        }
        Task::none()
    }

    pub(super) fn on_tab_key(&mut self, id: window::Id, modifiers: Modifiers) -> Task<Message> {
        use iced::advanced::widget::{operate, operation};
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let layer = self.keyboard_layer(id, window);
        let doc = window.active_tab().id;
        let scope = if layer == KeyboardLayer::Settings {
            settings_view::settings_scroll_id(id)
        } else if layer == KeyboardLayer::MarkdownPrompt
            && let Some(scope) = window
                .active_markdown()
                .and_then(MarkdownWindow::edit_sheet_id)
        {
            scope.clone()
        } else {
            window.tab_scope.clone()
        };
        if layer == KeyboardLayer::Reader && self.pdf_mut(doc).is_some_and(|pdf| pdf.editing_note())
        {
            let focus = if modifiers.shift() {
                pdf_window::Message::FocusNoteTitle
            } else {
                pdf_window::Message::FocusNoteBody
            };
            return self.with_pdf(doc, |pdf| pdf.update(focus));
        }
        if modifiers.shift() {
            operate(operation::scope(
                scope,
                operation::focusable::focus_previous(),
            ))
        } else {
            operate(operation::scope(scope, operation::focusable::focus_next()))
        }
    }

    pub(super) fn on_key(
        &mut self,
        id: window::Id,
        key: Key,
        modifiers: Modifiers,
    ) -> Task<Message> {
        if shortcuts::typing_key(&key, modifiers) && self.blocks_shortcut_input(id) {
            return Task::none();
        }
        if let Some(task) = self.folder_key(id, &key, modifiers) {
            return task;
        }
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        match self.keyboard_layer(id, window) {
            KeyboardLayer::Reader => {}
            KeyboardLayer::Settings => return self.settings_key(id, &key, modifiers),
            _ => {
                let doc = window.active_tab().id;
                return shortcuts::lookup(&key, modifiers)
                    .map_or_else(Task::none, |action| self.shortcut(doc, action));
            }
        }
        if let Some(task) = self.start_key(id, &key, modifiers) {
            return task;
        }
        self.active(id)
            .map_or_else(Task::none, |doc| self.document_key(doc, key, modifiers))
    }

    pub(super) fn on_start_arrow_captured(
        &mut self,
        id: window::Id,
        key: Key,
        modifiers: Modifiers,
    ) -> Task<Message> {
        // ⌘⌫ and ⌘A the filter field took: for the list only while
        // the filter is empty, so they never both edit the filter
        // and pick or move files.
        if start_list_key(&key, modifiers) {
            return self
                .start_list_key(id, &key, true)
                .unwrap_or_else(Task::none);
        }
        self.start_key(id, &key, modifiers)
            .unwrap_or_else(Task::none)
    }

    pub(super) fn on_modifiers(&mut self, id: window::Id, modifiers: Modifiers) -> Task<Message> {
        let Some(doc) = self.active(id) else {
            return Task::none();
        };
        // Shift, or Command on macOS, moves dropped pages instead of
        // copying them; Ctrl puts drops in the sidebar.
        self.control = prev::dnd::sidebar_shortcut(modifiers);
        self.modifiers = modifiers;
        prev::dnd::set_prefer_move(modifiers.shift() || modifiers.logo());
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.set_modifiers(modifiers);
        }
        if let Some(images) = self.images_mut(doc) {
            images.set_modifiers(modifiers);
        }
        // A key press and release can share a frame. Forward both in
        // order even when the article is covered or being edited.
        if let Some(md) = self.markdown_mut(doc) {
            md.set_modifiers(modifiers);
        }
        Task::none()
    }

    pub(super) fn set_fullscreen(
        &mut self,
        id: window::Id,
        fullscreen: Option<bool>,
    ) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let fullscreen = fullscreen.unwrap_or(!window.fullscreen);
        if fullscreen == window.fullscreen {
            return Task::none();
        }
        if fullscreen {
            window.windowed_frame = Some((window.size, window.position));
        }
        window.show_fullscreen(fullscreen);
        window::set_mode(
            id,
            if fullscreen {
                window::Mode::Fullscreen
            } else {
                window::Mode::Windowed
            },
        )
    }
}
