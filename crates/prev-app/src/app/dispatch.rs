use super::*;

impl Prev {
    pub fn update_inner(&mut self, message: Message) -> Task<Message> {
        // Recording takes precedence over Tab traversal, Escape, the Start
        // list and native menu commands, including events already queued.
        if let Some(owner) = self.shortcut_editor.active() {
            match &message {
                Message::Key(id, key, modifiers) if *id == owner => {
                    return self.record_shortcut(key.clone(), *modifiers);
                }
                Message::EscapeCaptured(id) if *id == owner => {
                    self.shortcut_editor.cancel();
                    return Task::none();
                }
                Message::External(External::Menu(_)) => return Task::none(),
                Message::WindowUnfocused(id)
                | Message::WindowClosed(id)
                | Message::CloseSettings(id)
                    if *id == owner =>
                {
                    self.shortcut_editor.cancel()
                }
                Message::SettingsTab(_) => self.shortcut_editor.cancel(),
                _ => {}
            }
        }
        // Even app-level document effects must be ignored once their tab is gone.
        match &message {
            Message::Pdf(doc, _) | Message::Image(doc, _) | Message::Markdown(doc, _)
                if self.tab(*doc).is_none() =>
            {
                return Task::none();
            }
            _ => {}
        }
        match &message {
            Message::Pdf(doc, pdf_window::Message::ToggleSplitView)
            | Message::Image(doc, image_window::Message::ToggleSplitView)
            | Message::Markdown(doc, markdown::Message::ToggleSplitView) => {
                if let Some(task) = self.show_split(*doc, None) {
                    return task;
                }
            }
            Message::Pdf(doc, pdf_window::Message::ToggleSplitOrientation(o))
            | Message::Markdown(doc, markdown::Message::ToggleSplitOrientation(o))
            | Message::Image(doc, image_window::Message::ToggleSplitOrientation(o)) => {
                if let Some(task) = self.toggle_orientation(*doc, *o) {
                    return task;
                }
            }
            Message::Pdf(doc, pdf_window::Message::SetSplitOrientation(o))
            | Message::Markdown(doc, markdown::Message::SetSplitOrientation(o))
            | Message::Image(doc, image_window::Message::SetSplitOrientation(o)) => {
                if let Some(task) = self.show_split(*doc, Some(*o)) {
                    return task;
                }
            }
            Message::Image(doc, image_window::Message::Side(side))
            | Message::Markdown(doc, markdown::Message::Side(side))
                if side.take::<Action>() == Some(Action::SwapSides) =>
            {
                return self.perform(*doc, Action::SwapSides);
            }
            _ => {}
        }
        match message {
            #[cfg(feature = "public-updates")]
            Message::Updates(event) | Message::External(External::Updates(event)) => {
                self.update_cove(event)
            }
            #[cfg(feature = "public-updates")]
            Message::Pdf(id, pdf_window::Message::Reading(ReadingControl::UpdateCove))
            | Message::Image(id, image_window::Message::Reading(ReadingControl::UpdateCove))
            | Message::Markdown(id, markdown::Message::Reading(ReadingControl::UpdateCove)) => {
                self.dismiss_reading_menu(id);
                self.update_cove(updates::Event::Act)
            }
            Message::NoticeExpired(id, notice) => {
                self.expire_notice(id, &notice);
                Task::none()
            }
            Message::StartView(id, view) => self.on_start_view(id, view),
            Message::StartMove(id, direction) => self.on_start_move(id, direction),
            Message::StartKind(id, kind) => self.on_start_kind(id, kind),
            Message::StartClearFilter(id) => {
                let Some(start) = self.start_mut(id) else {
                    return Task::none();
                };
                start.kind = start::Kind::All;
                start.query.clear();
                Task::batch([start.reset_selection(), start.focus()])
            }
            Message::StartHover(id, path, hovering) => {
                if let Some(start) = self.start_mut(id) {
                    start.hover(path, hovering);
                }
                Task::none()
            }
            Message::StartPointed(id, path) => {
                if let Some(start) = self.start_mut(id) {
                    start.pointed(path);
                }
                Task::none()
            }
            Message::StartDrag(id, data) => {
                if let Some(start) = self.start_mut(id) {
                    start.pressed = None;
                    start.drag_generation += 1;
                    if !cfg!(headless) && ui::reading::left_mouse_button_down() {
                        prev::drag::start(data, None, false);
                    }
                }
                Task::none()
            }
            Message::StartPress(id, path) => {
                if let Some(start) = self.start_mut(id) {
                    start.pressed = Some(path);
                }
                Task::none()
            }
            Message::StartPick(id, path, how) => self.on_start_pick(id, path, how),
            Message::StartLetGo(id) => {
                if let Some(start) = self.start_mut(id) {
                    start.let_go();
                }
                Task::none()
            }
            Message::StartClear(id) => {
                if self.start_mut(id).is_some() && prev::recents_macos::clear_with_confirmation() {
                    return self.clear_start_recents(Some(id));
                }
                let _ = id;
                Task::none()
            }
            Message::StartBarPressed(id) => iced::window::run(id, |window| {
                if let Ok(handle) = window.window_handle() {
                    prev::title_bar_macos::reading_bar_pressed(handle);
                }
            })
            .discard(),
            Message::StartContext(id, target, at) => self.on_start_context(id, target, at),
            Message::WindowMenu(id, pick) => self.window_menu_pick(id, pick),
            Message::WindowMenuEscape(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.menu_escaped = true;
                }
                self.window_menu_pick(id, None)
            }
            Message::StartPreview(key, job, picture) => {
                self.previews.finish(key, &job, picture);
                self.make_previews()
            }
            Message::PdfWatchTick => self.on_pdf_watch_tick(),
            Message::ThumbDragScrollTick => self.on_thumb_drag_scroll_tick(),
            Message::StartRecheck => self.on_start_recheck(),
            Message::StartRechecked(generation, windows, keys) => {
                self.on_start_rechecked(generation, windows, keys)
            }
            Message::StartViewport(id, height) => {
                if let Some(start) = self.start_mut(id) {
                    start.viewport = height;
                }
                Task::none()
            }
            Message::StartScrolled(id, scrolled) => {
                if let Some(start) = self.start_mut(id) {
                    start.scrolled = scrolled;
                }
                Task::none()
            }
            Message::StartQuery(id, query) => self.on_start_query(id, query),
            Message::StartSearchFocus(id, focused) => self.on_start_search_focus(id, focused),
            Message::StartSearchEngaged(id) => {
                if let Some(start) = self.start_mut(id) {
                    start.search_engaged = true;
                }
                Task::none()
            }
            Message::StartOpenSelected(id, query, kind, target) => {
                self.on_start_open_selected(id, query, kind, target)
            }
            Message::Key(_, Key::Named(keyboard::key::Named::Escape), _)
            | Message::EscapeCaptured(_)
                if self
                    .windows
                    .values()
                    .any(|w| w.file_split.is_some() || w.file_hover.is_some()) =>
            {
                for window in self.windows.values_mut() {
                    if window.file_split.is_some() || window.file_hover.is_some() {
                        window.clear_file_drag();
                    }
                }
                self.cancel_window_drop()
            }
            // Esc while a dragged window's cards are up.
            Message::Key(_, Key::Named(keyboard::key::Named::Escape), _)
            | Message::EscapeCaptured(_)
                if self
                    .window_drop
                    .as_ref()
                    .is_some_and(|drop| drop.armed.is_some()) =>
            {
                self.cancel_window_drop()
            }
            Message::EscapeCaptured(id) => self.on_escape_captured(id),
            Message::External(External::SystemQuitRequested) => self.system_quit_requested(),
            #[cfg(feature = "public-updates")]
            Message::External(External::OpenPaths(paths))
                if self.updates.restore.is_some() && self.session.checking() =>
            {
                self.updates.extra.extend(paths);
                Task::none()
            }
            Message::External(External::OpenPaths(paths)) => self.open_paths(paths),
            // AppKit's live submenus post their own commands. Recheck at
            // delivery because a sheet may now cover the original reader.
            Message::External(
                External::OpenRecentInNewTab(_)
                | External::OpenRecentInNewWindow(_)
                | External::OpenFinderInNewWindow,
            ) if !self.window_menu_state().enabled_for("open") => Task::none(),
            Message::External(External::OpenRecentInNewTab(path)) => {
                let target_win = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .or_else(|| self.windows.keys().next().copied());
                let from = target_win.map_or(OpenFrom::External, OpenFrom::NewTab);
                self.open_from(vec![path], from)
            }
            Message::External(External::OpenRecentInNewWindow(path)) => {
                self.open_from(vec![path], OpenFrom::NewWindow)
            }
            Message::External(External::OpenFinderInNewWindow) => {
                self.on_open_finder_in_new_window()
            }
            Message::FilesProbed(batch, ready, done) => self.folder_probe(batch, ready, done),
            Message::FolderFiles(doc, path, files) => {
                if let Some(d) = self.document_mut(doc)
                    && d.shown_path() == path
                    && let Some(f) = d.folder_mut()
                    && let Some(index) = files.iter().position(|p| *p == path)
                {
                    f.files = files;
                    f.current = index;
                    f.peek();
                }
                Task::none()
            }
            Message::FolderPicture(doc, result) => {
                if let Some(f) = self.document_mut(doc).and_then(Document::folder_mut)
                    && let Some(path) = f.loading.take()
                {
                    f.previews.insert(path, result);
                }
                Task::none()
            }
            Message::RecentFilesRead(read, found) => self.on_recent_files_read(read, found),
            Message::External(External::RecentsCleared) => self.clear_start_recents(None),
            Message::External(External::TrashAnswered(ticket, agreed, dont_ask)) => {
                self.trash_answered(ticket, agreed, dont_ask)
            }
            Message::External(External::Control(call)) => self.control(call),
            Message::External(External::SaveForShare) => self.save_for_share(),
            Message::External(External::Share(prev::share_macos::Event::Customize)) => {
                self.on_customize_share()
            }
            Message::OpenShareCustomizer(id) => {
                self.refresh_share_customizer_entries();
                if let Some(w) = self.windows.get_mut(&id) {
                    w.share_customizer_open = true;
                }
                Task::none()
            }
            Message::CloseShareCustomizer(id) => self.on_close_share_customizer(id),
            Message::ToggleShareEntry(entry_id, enabled) => {
                self.on_toggle_share_entry(entry_id, enabled)
            }
            Message::MoveShareEntry(entry_id, delta) => self.on_move_share_entry(entry_id, delta),
            Message::ReorderShare(from, to) => self.on_reorder_share(from, to),
            #[cfg(headless)]
            Message::ShareDragStart(entry_id) => self.on_share_drag_start(entry_id),
            #[cfg(headless)]
            Message::ShareDragMove(y) => self.on_share_drag_move(y),
            #[cfg(headless)]
            Message::ShareDragEnd => {
                if self.share_drag.take().is_some() {
                    self.save_settings();
                }
                Task::none()
            }
            Message::RestoreShareDefaults => self.on_restore_share_defaults(),
            Message::External(External::Share(prev::share_macos::Event::Notice { path, text })) => {
                if let Some(doc) = self.tab_showing(&path)
                    && let Some(tab) = self.tab_mut(doc)
                {
                    tab.notice = Some(text);
                }
                Task::none()
            }
            Message::PickShareApps => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title(prev::fl!("settings-share-picker"))
                        .set_directory("/Applications")
                        .add_filter("Applications", &["app"])
                        .pick_files()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|file| file.path().to_owned())
                        .collect()
                },
                Message::ShareAppsChosen,
            ),
            Message::ShareAppsChosen(chosen) => self.on_share_apps_chosen(chosen),
            Message::RemoveShareApp(path) => {
                prev::share_macos::invalidate_app_icon_cache(&path);
                let mut apps = self.settings.share_apps.clone();
                apps.retain(|app| app != &path);
                self.save_share_apps(apps);
                self.refresh_share_customizer_entries();
                Task::none()
            }
            Message::External(External::Assistant(id, heard)) => self.panel_heard(id, heard),
            Message::External(External::Menu(action)) => self.on_menu_command(action),
            Message::WindowUnfocused(id) => self.on_window_unfocused(id),
            Message::WindowFocused(id) => self.on_window_focused(id),
            Message::OpenChosen(result) => match result {
                Ok(paths) => self.open_paths_if_any(paths),
                Err(_) => Task::none(),
            },
            Message::External(External::Drag(event)) => self.handle_drag(event),
            Message::DragPreviewShot(ticket, shot) => self.preview_shot(ticket, shot),
            Message::DragPreviewReady(ticket, picture) => self.preview_ready(ticket, picture),
            Message::DragPreviewExpired(ticket) => {
                self.expire_preview(ticket);
                Task::none()
            }
            Message::WindowOpened(id) => self.on_window_opened(id),
            Message::Moved(id, at) => self.on_moved(id, at),
            Message::WindowDropTick(serial) => self.on_window_drop_tick(serial),
            Message::WindowDropShot(id, serial, shot) => self.window_drop_shot(id, serial, shot),
            Message::WindowDropPicture(id, serial, picture) => {
                self.window_drop_picture(id, serial, picture)
            }
            Message::MotionTick => self.motion_tick(),
            Message::MonitorSize(id, Some(monitor)) => self.on_monitor_size(id, monitor),
            Message::MonitorSize(_, None) => Task::none(),
            Message::ScaleFactor(id, scale) => self.on_scale_factor(id, scale),
            Message::Pdf(_, pdf_window::Message::ToggleFloatingBars)
            | Message::Image(_, image_window::Message::ToggleFloatingBars)
            | Message::Markdown(_, markdown::Message::ToggleFloatingBars) => {
                let enabled = !self.settings.auto_hide_toolbar;
                self.update(Message::AutoHideToolbarToggled(enabled))
            }
            Message::Pdf(id, pdf_window::Message::OpenSettings)
            | Message::Image(id, image_window::Message::OpenSettings)
            | Message::Markdown(id, markdown::Message::OpenSettings) => {
                self.dismiss_reading_menu(id);
                self.perform(id, Action::Settings)
            }
            Message::Pdf(id, pdf_window::Message::StartScreen)
            | Message::Image(id, image_window::Message::StartScreen)
            | Message::Markdown(id, markdown::Message::StartScreen) => {
                self.perform(id, Action::StartScreen)
            }
            Message::Pdf(id, pdf_window::Message::Open)
            | Message::Image(id, image_window::Message::Open)
            | Message::Markdown(id, markdown::Message::Open) => self.perform(id, Action::Open),
            Message::Pdf(id, pdf_window::Message::OpenFileRequest(request))
            | Message::Image(id, image_window::Message::OpenFileRequest(request))
            | Message::Markdown(id, markdown::Message::OpenFileRequest(request)) => {
                self.handle_open_file_request(id, request)
            }
            Message::Pdf(id, pdf_window::Message::ToggleFullscreen)
            | Message::Image(id, image_window::Message::ToggleFullscreen)
            | Message::Markdown(id, markdown::Message::ToggleFullscreen) => {
                self.perform(id, Action::ToggleFullscreen)
            }
            Message::Pdf(id, pdf_window::Message::CloseWindow)
            | Message::Image(id, image_window::Message::CloseWindow)
            | Message::Markdown(id, markdown::Message::CloseWindow) => {
                self.begin_tab_close(id, false)
            }
            Message::Pdf(id, pdf_window::Message::ToggleAssistant)
            | Message::Image(id, image_window::Message::ToggleAssistant)
            | Message::Markdown(id, markdown::Message::ToggleAssistant)
            | Message::ToggleAssistant(id) => {
                if !self.settings.uses_assistant_panel() {
                    return Task::none();
                }
                self.toggle_assistant(id)
            }
            Message::Assistant(id, message) => self.panel_update(id, message),
            Message::Models(models) => {
                self.models_loaded(models);
                Task::none()
            }
            Message::RestoreSession(enabled) => {
                self.set_session_enabled(enabled);
                Task::none()
            }
            Message::SessionChecked(ticket, files) => self.session_checked(ticket, files),
            Message::ReadingPlaceDue(doc, ticket) => {
                self.place_due(doc, ticket);
                Task::none()
            }
            Message::MarkupSettingsWritten(id) => self.markup_settings_written(id),
            Message::Nothing => Task::none(),
            Message::Strip(id, message) => self.strip_action(id, message),
            Message::Choose(ticket, choice) => self.choose(ticket, choice),
            Message::Pair(id, front, other, action) => self.pair_action(id, front, other, action),
            // The assistant's messages, back from the window's side.
            Message::Pdf(doc, pdf_window::Message::Side(outside))
            | Message::Image(doc, image_window::Message::Side(outside))
            | Message::Markdown(doc, markdown::Message::Side(outside)) => {
                if let Some(action) = outside.take::<ui::reading::folder::Action>() {
                    return self.folder_action(doc, action);
                }
                match outside.take::<Message>() {
                    Some(message) => self.update_inner(message),
                    None => Task::none(),
                }
            }
            Message::Markdown(id, markdown::Message::BarPressed)
            | Message::Image(id, image_window::Message::BarPressed) => self.non_pdf_bar_pressed(id),
            Message::Pdf(id, pdf_window::Message::ReadingBarPressed) => {
                self.on_reading_bar_pressed(id)
            }
            Message::Pdf(id, pdf_window::Message::Customize(pdf_window::Customize::Open)) => {
                self.on_customize_toolbar(id)
            }
            Message::Pdf(_, pdf_window::Message::ToolbarChanged(changed)) => {
                // A drag across rows or removing a favorite is one settings write.
                changed.store(&mut self.settings);
                self.save_settings_if_writable();
                let settings = self.settings.clone();
                self.for_each_pdf_mut(|_, pdf| pdf.set_toolbar_settings(&settings));
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::ReadingBarChanged(layout)) => {
                self.on_reading_bar_changed(layout)
            }
            Message::Pdf(_, pdf_window::Message::FullScreenBarChanged(layout)) => {
                self.on_full_screen_bar_changed(layout)
            }
            Message::Pdf(id, pdf_window::Message::AskReady(capture, result)) => {
                if !self.pdf_mut(id).is_some_and(|pdf| capture.current(pdf)) {
                    return Task::none();
                }
                self.deliver_ask(id, capture.destination, result)
            }
            Message::Markdown(id, markdown::Message::Ask(destination, revision)) => {
                let result = self
                    .markdown_mut(id)
                    .and_then(|md| md.take_ask_draft(revision))
                    .ok_or_else(|| "Select the text or block again to ask about it.".to_owned());
                self.deliver_ask(id, destination, result)
            }
            Message::Pdf(id, pdf_window::Message::OpenReadingAssistant)
            | Message::Markdown(id, markdown::Message::OpenReadingAssistant)
            | Message::Image(id, image_window::Message::OpenReadingAssistant) => {
                if self.settings.uses_assistant_panel() {
                    self.toggle_assistant(id)
                } else {
                    self.dismiss_reading_menu(id);
                    self.reading_assistant(id, false)
                }
            }
            Message::AssistantModeSelected(mode) => self.on_assistant_mode_selected(mode),
            Message::ClearReadingApp => {
                let previous = self.settings.reading_assistant_app.take();
                self.save_settings();
                if self.settings_error.is_some() {
                    self.settings.reading_assistant_app = previous;
                }
                Task::none()
            }
            Message::ChooseReadingApp(id) => self.reading_assistant(id, true),
            Message::ReadingAppChosen(id, choose_only, path) => {
                self.reading_app_chosen(id, choose_only, path)
            }
            Message::ReadingAppOpened(id, result) => {
                if let Err(error) = result
                    && let Some(tab) = self.tab_mut(id)
                {
                    tab.notice = Some(prev::fl!("reading-launch-error", error = error));
                }
                Task::none()
            }
            Message::Markdown(id, markdown::Message::Share) => {
                self.dismiss_reading_menu(id);
                self.non_pdf_share_menu(id)
            }
            Message::Image(id, image_window::Message::Share) => {
                self.dismiss_reading_menu(id);
                match self.images_mut(id).and_then(ImageWindow::prepare_share) {
                    Some(task) => task.map(move |message| Message::Image(id, message)),
                    None => self.non_pdf_share_menu(id),
                }
            }
            Message::Image(id, image_window::Message::SharePrepared(origin, result)) => {
                let Some((window, _)) = self.locate(id) else {
                    return Task::none();
                };
                let window = &self.windows[&window];
                let Some(surface) = window
                    .surface
                    .filter(|_| !window.settings_open && window.active_tab().id == id)
                else {
                    return Task::none();
                };
                if let Some(images) = self.images_mut(id) {
                    if images.still_showing_share(origin) {
                        match result {
                            Ok(copy) => prev::share_macos::present_photo_copy(
                                surface,
                                &copy.path,
                                copy.directory,
                            ),
                            Err(error) => {
                                if let Some(tab) = self.tab_mut(id) {
                                    tab.notice = Some(error);
                                }
                            }
                        }
                    } else if images.has_unsaved_metadata() {
                        images.show_unsaved_metadata_notice();
                    }
                }
                Task::none()
            }
            Message::Pdf(id, pdf_window::Message::ShowShareMenu) => self.on_show_share_menu(id),
            Message::Pdf(id, pdf_window::Message::SidebarContext(target, at)) => {
                self.on_sidebar_context(id, target, at)
            }
            Message::Pdf(
                id,
                context @ (pdf_window::Message::ContextMenu { .. }
                | pdf_window::Message::ContextPageReady(_)
                | pdf_window::Message::SplitImageContext { .. }),
            ) => self.on_pdf_context(id, context),
            Message::Pdf(id, pdf_window::Message::RenameSubmitted) => self.submit_rename(id),
            Message::Pdf(id, pdf_window::Message::Renamed(result)) => {
                self.finish_rename(id, result)
            }
            Message::Pdf(id, pdf_window::Message::PagesDragReady(pages, result)) => {
                let theme = self.theme.clone();
                self.with_pdf(id, |pdf| pdf.pages_drag_ready(pages, result, &theme))
            }
            Message::Pdf(
                doc,
                pdf_window::Message::Reading(ReadingControl::PaneSpeed(side, rate)),
            )
            | Message::Image(
                doc,
                image_window::Message::Reading(ReadingControl::PaneSpeed(side, rate)),
            )
            | Message::Markdown(
                doc,
                markdown::Message::Reading(ReadingControl::PaneSpeed(side, rate)),
            ) if self
                .locate(doc)
                .is_some_and(|(w, _)| self.windows[&w].comparison_state.is_some()) =>
            {
                if let Some((w, _)) = self.locate(doc) {
                    self.windows
                        .get_mut(&w)
                        .unwrap()
                        .set_pane_speed(doc, side, rate);
                }
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::Reading(control))
            | Message::Markdown(_, markdown::Message::Reading(control))
            | Message::Image(_, image_window::Message::Reading(control))
                if matches!(control, ReadingControl::Speed(_) | ReadingControl::Link(_)) =>
            {
                self.save_reading_control(control);
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::WidthMarginsChosen(choice)) => {
                self.update_inner(Message::WidthMargins(choice))
            }
            Message::Image(doc, image_window::Message::LinkScrolling)
            | Message::Markdown(doc, markdown::Message::LinkScrolling)
                if self
                    .locate(doc)
                    .is_some_and(|(w, _)| self.windows[&w].comparison_state.is_some()) =>
            {
                if let Some((w, _)) = self.locate(doc)
                    && !self.quit_in_progress()
                {
                    self.windows.get_mut(&w).unwrap().toggle_pair_link(doc);
                }
                Task::none()
            }
            Message::Pdf(doc, pdf_window::Message::WindowAction(Action::LinkScrolling)) => {
                self.on_link_scrolling(doc)
            }
            Message::Pdf(
                id,
                pdf_window::Message::WindowAction(
                    action @ (Action::CompareTabs | Action::SwapSides),
                ),
            ) => {
                if action == Action::SwapSides {
                    return self.perform(id, action);
                }
                // Comparing tabs opens a separate chooser.
                let close =
                    self.update_inner(Message::Pdf(id, pdf_window::Message::Overflow(None)));
                Task::batch([close, self.perform(id, action)])
            }
            Message::Pdf(
                _,
                pdf_window::Message::LaserPrefsChanged(color, tail, gravity, duration, size),
            ) => {
                self.save_and_broadcast_laser_prefs(color, tail, gravity, duration, size);
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::MarkupBarChanged(layout)) => {
                self.on_markup_bar_changed(layout)
            }
            Message::Pdf(_, pdf_window::Message::ColorPrefsChanged(prefs))
            | Message::Image(
                _,
                image_window::Message::Markup(_, pdf_window::Message::ColorPrefsChanged(prefs)),
            ) => {
                self.settings.recent_colors = prefs.recent_colors.clone();
                self.settings.custom_swatches = prefs.custom_swatches.clone();
                self.settings.palette_overrides = prefs.palette_overrides.clone();
                self.broadcast_color_prefs();
                self.save_markup_settings()
            }
            Message::Pdf(
                id,
                pdf_window::Message::Favorite(pdf_window::FavoriteEvent::Use(key)),
            ) => {
                // Publish the whole recipe in one step, before the next
                // slider change or another window can reuse stale defaults.
                let mut tools = self.settings.markup_tools.unwrap_or_default();
                let task = self.with_pdf(id, |pdf| pdf.use_favorite(key, &mut tools));
                Task::batch([task, self.save_and_broadcast_markup_tools(tools)])
            }
            Message::Pdf(id, message) => self.on_pdf_message(id, message),
            Message::Image(id, image_window::Message::AskTrash) => match self.locate(id) {
                Some((window, _)) if self.active(window) == Some(id) => {
                    self.trash_front(window, id)
                }
                _ => Task::none(),
            },
            Message::Image(id, message @ image_window::Message::ImageRenamed(index, ..)) => {
                self.on_image_renamed(id, message, index)
            }
            Message::Image(id, message) => self.on_image_message(id, message),
            Message::Markdown(id, markdown::Message::Renamed(from, result)) => {
                self.on_markdown_renamed(id, from, result)
            }
            Message::Markdown(id, message) => self.on_markdown_message(id, message),
            Message::SystemTheme(mode) => self.on_system_theme(mode),
            Message::SystemAccent(accent) => {
                self.system_accent =
                    accent.map(|(red, green, blue)| Color::from_rgb8(red, green, blue));
                self.refresh_theme();
                Task::none()
            }
            Message::Frame(now) => self.on_frame(now),
            Message::SurfaceKnown(id, surface) => self.on_surface_known(id, surface),
            Message::WindowClosed(id) => self.on_window_closed(id),
            Message::TitleBarMeasured(id, height) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.title_bar = height;
                }
                self.arrived(id)
            }
            Message::TitleBarDoubleClicked(id) => self.on_title_bar_double_clicked(id),
            Message::Resized(id, size) => self.on_resized(id, size),
            Message::ModeKnown(id, mode) => self.on_mode_known(id, mode),
            Message::PointerMoved(id, point) => self.on_pointer_moved(id, point),
            Message::FileDropped(id, path) => self.on_file_dropped(id, path),
            Message::DropDecodedTargeted(id, x, y, action, dropped, to_panel, target) => {
                self.drop_in_targeted(id, (x, y), action, dropped, to_panel, target)
            }
            Message::CloseRequested(id) => self.begin_close(id, None),
            Message::RetryDragCleanup => {
                self.drag_cleanup_queued = false;
                Task::none()
            }
            Message::FinalSaveDone => {
                self.pending_saves = self.pending_saves.saturating_sub(1);
                self.exit_if_done()
            }
            Message::ShareWaitOver(id, ticket) => self.on_share_wait_over(id, ticket),
            Message::ShareDiskChecked(id, ticket, edits, path, matches) => {
                self.on_share_disk_checked(id, ticket, edits, path, matches)
            }
            Message::CloseWaitOver(id, wait) => self.on_close_wait_over(id, wait),
            Message::SystemQuitReady(_) => Task::none(),
            Message::SystemQuitWaitOver(ticket) => self.on_system_quit_wait_over(ticket),
            Message::Key(id, ref key, modifiers)
                if let Some(window) = self.windows.get(&id)
                    && self.keyboard_layer(id, window) == KeyboardLayer::Reader
                    && !window
                        .active_tab()
                        .assistant
                        .as_ref()
                        .is_some_and(|p| p.open)
                    && let Some(doc) = self.active(id)
                    && let Some(command) = self
                        .pdf_mut(doc)
                        .and_then(|pdf| pdf.field_key(key, modifiers)) =>
            {
                self.with_pdf(doc, |pdf| pdf.update(command))
            }
            Message::Key(id, Key::Named(keyboard::key::Named::Tab), modifiers)
                if !modifiers.command() && !modifiers.alt() && !modifiers.control() =>
            {
                self.on_tab_key(id, modifiers)
            }
            Message::Key(id, key, modifiers) => self.on_key(id, key, modifiers),
            Message::StartArrowCaptured(id, key, modifiers) => {
                self.on_start_arrow_captured(id, key, modifiers)
            }
            Message::Modifiers(id, modifiers) => self.on_modifiers(id, modifiers),
            Message::StorageDraft(storage, text) => {
                self.storage_drafts[storage.index()] = text;
                self.storage_errors[storage.index()] = None;
                Task::none()
            }
            Message::MakeDefaultApp => {
                self.default_app = None;
                Task::perform(default_app::make_default(), Message::DefaultAppDone)
            }
            Message::DefaultAppDone(result) => {
                self.default_app = Some(result);
                refresh_default_app_status()
            }
            Message::DefaultAppStatus(status) => {
                self.default_app_status = status;
                Task::none()
            }
            Message::StorageApply(storage) => {
                let typed = PathBuf::from(self.storage_drafts[storage.index()].trim());
                self.set_storage(storage, typed);
                Task::none()
            }
            Message::StorageEdit(storage) => {
                self.storage_editing = Some(storage);
                iced::widget::operation::focus(settings_view::storage_input_id(storage))
            }
            Message::StorageChoose(storage) => self.on_storage_choose(storage),
            Message::StorageChosen(storage, Ok(Some(folder))) => {
                self.on_storage_chosen(storage, folder)
            }
            Message::StorageChosen(_, Ok(None)) => Task::none(),
            Message::StorageChosen(_, Err(error)) => {
                self.settings_error = Some(prev::fl!("app-file-dialog-failed", error = error));
                Task::none()
            }
            Message::AnimationsToggled(enabled) => {
                self.settings.animations = enabled;
                self.apply_motion();
                self.save_settings();
                Task::none()
            }
            Message::RecentPreviewsToggled(enabled) => {
                self.settings.show_recent_previews = enabled;
                if !self.settings_unreadable {
                    self.save_settings();
                }
                self.previews_switched()
            }
            Message::CloseSettings(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.settings_open = false;
                }
                self.storage_editing = None;
                if self.settings_tab == settings_view::SettingsTab::WhatsNew {
                    self.settings_tab = settings_view::SettingsTab::General;
                }
                self.focus_start(id, false)
            }
            Message::Pointer(id, inside) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.pointer_inside = inside;
                    window.active_tab_mut().set_pointer_inside(inside);
                }
                Task::none()
            }
            Message::AutoHideToolbarToggled(enabled) => self.on_auto_hide_toolbar_toggled(enabled),
            Message::MouseReleased(id) => self.on_mouse_released(id),
            Message::Perform(id, action) => self
                .active(id)
                .map_or_else(Task::none, |doc| self.perform(doc, action)),
            Message::StartOpen(window, path) => self.open_from(vec![path], OpenFrom::Start(window)),
            Message::StartOpenSeveral(window, how) => self.start_open_several(window, how),
            Message::StartOpenChoices(window, at) => self.start_open_choices(window, at),
            Message::DialogFinished(from, id, result) => match result {
                Ok(paths) => self.open_from(paths, from),
                Err(error) => {
                    if let Some(tab) = self.tab_mut(id) {
                        tab.notice = Some(prev::fl!("app-file-dialog-failed", error = error));
                    }
                    Task::none()
                }
            },
            Message::WidthMargins(choice) => self.on_width_margins(choice),
            Message::OpenInTabs(tabs) => {
                self.settings.open_in_tabs = tabs;
                self.save_settings();
                Task::none()
            }
            Message::OpenSeveralDefault(how) => {
                self.settings.open_several = how;
                self.save_settings();
                Task::none()
            }
            Message::DefaultPaper(paper) => {
                self.settings.default_paper = paper;
                self.save_settings();
                Task::none()
            }
            Message::PdfLayoutDefault(layout) => {
                self.settings.pdf_layout = layout;
                self.save_settings();
                Task::none()
            }
            Message::ShowStorageInFinder => {
                if let Some(folder) = self.storage_folder() {
                    #[cfg(headless)]
                    self.revealed.push(folder);
                    #[cfg(not(headless))]
                    prev::recents_macos::reveal(&folder);
                }
                Task::none()
            }
            Message::Combine(msg) => self.update_combine(msg),
            Message::LiveTextOcrToggled(enabled) => self.on_live_text_ocr_toggled(enabled),
            Message::AskBeforeTrashToggled(asks) => {
                self.settings.ask_before_trash = asks;
                self.save_settings();
                Task::none()
            }
            Message::SelectionPillToggled(enabled) => self.on_selection_pill_toggled(enabled),
            Message::AppearanceSelected(appearance) => {
                self.settings.appearance = appearance;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::LanguageSelected(tag) => self.on_language_selected(tag),
            Message::InputLanguageSelected(tag) => {
                self.settings.input_language = tag;
                self.apply_input_direction();
                self.save_settings();
                Task::none()
            }
            Message::KeyboardDirection(right_to_left) => {
                self.keyboard_rtl = right_to_left;
                self.apply_input_direction();
                Task::none()
            }
            Message::AnimationsEnabled(enabled) => {
                self.system_animations = enabled != Some(false);
                self.apply_motion();
                Task::none()
            }
            Message::DismissNotice(id) => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.notice = None;
                }
                Task::none()
            }
            Message::AccentSlotClicked(index, hex) => self.on_accent_slot_clicked(index, hex),
            Message::AccentPickerToggle => self.on_accent_picker_toggle(),
            Message::AccentPickerAction(action) => self.on_accent_picker_action(action),
            Message::AccentEyedropperPicked(picked) => self.on_accent_eyedropper_picked(picked),
            Message::ColorChoiceSelected(choice) => self.on_color_choice_selected(choice),
            Message::CoveToneSelected(tone) => {
                self.settings.cove_tone = tone;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::ModelSettings(message) => self.model_settings(message),
            Message::ShortcutEdit(id, edit) => self.edit_shortcut(id, edit),
            Message::External(External::RecordedKey(id, key, modifiers)) => {
                if self.shortcut_editor.active() == Some(id) {
                    self.record_shortcut(key, modifiers)
                } else {
                    Task::none()
                }
            }
            Message::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.assistant_tab_shown()
            }
            Message::EdgeSplitDelay(delay) => self.on_edge_split_delay(delay),
            Message::EdgeWake(id, generation) => self.on_edge_wake(id, generation),
            Message::ReadingDefault(control) => {
                self.save_reading_control(control);
                Task::none()
            }
            Message::MoreGeneralOptions(shown) => {
                self.more_general_options = shown;
                Task::none()
            }
            Message::MoreReadingOptions(shown) => {
                self.more_reading_options = shown;
                Task::none()
            }
            Message::OutsideControlToggled(enabled) => {
                self.settings.outside_control = enabled;
                if !enabled {
                    self.outside_control_off();
                }
                self.save_settings();
                Task::none()
            }
            Message::ForgetAgents => {
                self.settings.allowed_agents.clear();
                self.save_settings();
                Task::none()
            }
            Message::AgentAnswered(allow) => self.agent_answered(allow),
            Message::AgentPromptReady => Task::none(),
            Message::RunAnswered(id, allow) => self.run_answered(id, allow),
            Message::AskBeforeToggled(kind, asks) => {
                kind.set_asks(&mut self.settings.ask_before, asks);
                self.save_settings();
                Task::none()
            }
            Message::ToolAnswer(answer, result) => {
                answer.send(result);
                Task::none()
            }
            Message::ToolMarkup(id, route, answer, edits, output) => {
                self.agent_markup(id, route, &answer, edits, output)
            }
        }
    }
}
