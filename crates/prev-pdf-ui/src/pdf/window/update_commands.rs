use super::*;

impl PdfWindow {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let reference = self.reference_input(&message);
        let task = self.handle(message);
        let task = match self.sync_compare() {
            Some(redraw) => Task::batch([task, redraw]),
            None => task,
        };
        let task = self.once_saved(task);
        let task = match self.leave_once_arrived() {
            Some(left) => Task::batch([task, left]),
            None => task,
        };
        let task = match reference {
            Some(input) => Task::batch([task, self.follow_reference(input)]),
            None => task,
        };
        match self.abandon_page_edit() {
            Some(cancel) => Task::batch([task, cancel]),
            None => task,
        }
    }

    /// An unfinished page number is dropped, without going anywhere, once
    /// the page or view moves by any route. The field then shows the
    /// current page again and gives the keyboard back to the document.
    fn abandon_page_edit(&mut self) -> Option<Task<Message>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let started = self.page_input_from?;
        if self.page_input.is_none() {
            self.page_input_from = None;
            return None;
        }
        if started == (viewer.current, viewer.view) {
            return None;
        }
        self.page_input = None;
        self.page_input_from = None;
        Some(unfocus_widget(self.page_input_id.clone()))
    }

    fn dismiss_pill(&mut self) {
        self.pill_dismissed = true;
        self.pill_copied = false;
    }

    pub(super) fn acknowledge_save(&mut self, generation: u64, covered: u64) {
        self.saved_bookmark_order(generation);
        self.saved_generation = self.saved_generation.max(generation);
        self.edits_covered_by_save = self.edits_covered_by_save.max(covered);
        if let Some((_, notice)) = self
            .pending_redaction_notice
            .take_if(|(target, _)| generation >= *target)
        {
            self.notice = Some(notice);
        }
    }

    fn open_page_tools_menu(&mut self, pin: bool) -> Task<Message> {
        self.open_menu.close();
        self.menu = Some(Menu::Pages);
        if pin {
            self.page_tools_pinned = true;
        }
        if self.notes_current_at != self.viewer().map(PdfViewer::edits_sent) {
            self.load_notes()
        } else {
            Task::none()
        }
    }

    pub(super) fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            // Handled by the app for native views, persistence, rename, or window chrome.
            Message::ColorPrefsChanged(_)
            | Message::AskReady(..)
            | Message::ContextPageReady(_)
            | Message::ContextMenu { .. }
            | Message::SplitImageContext { .. }
            | Message::SidebarContext(..)
            | Message::ShowShareMenu
            | Message::OpenReadingAssistant
            | Message::ReadingBarPressed
            | Message::ToolbarChanged(_)
            | Message::ReadingBarChanged(_)
            | Message::RenameSubmitted
            | Message::Renamed(_)
            | Message::LaserPrefsChanged(_, _, _, _, _)
            | Message::OpenFileRequest(_)
            | Message::OpenDropped(..)
            | Message::WindowAction(_)
            | Message::WidthMarginsChosen(_)
            | Message::OpenSettings
            | Message::StartScreen
            | Message::PasteFiles(..)
            | Message::CloseWindow
            | Message::Side(_) => Task::none(),

            Message::Reading(control) => {
                if control.opens_panel() {
                    self.close_overflow_tool();
                    self.close_page_tools();
                }
                let task = self.shell.apply_reading(control);
                self.sync_locks();
                task.map(Message::Reading)
            }
            Message::FigureCopied(ticket, epoch, page, edits, result) => {
                if self.tab_active
                    && self.viewer().is_some_and(|v| {
                        ticket.is(&v.alive)
                            && epoch == v.page_map()
                            && !v.page_change_pending()
                            && v.image_edits(page) == edits
                    })
                {
                    self.notice = Some(
                        match result.and_then(|data| crate::paste::copy_figure(&data)) {
                            Ok(()) => "Image copied.".into(),
                            Err(error) => error,
                        },
                    );
                }
                Task::none()
            }
            Message::Sharpened(ticket, epoch, changes, result) => {
                self.finish_sharpen(ticket, epoch, changes, result)
            }
            Message::Sharpen(step) => self.sharpen_step(step),
            Message::EnhancedTarget(ticket, epoch, target) => {
                self.enhanced_target(ticket, epoch, target)
            }
            Message::ContextPick(pick) => self.context_pick(pick),
            Message::ContextClose => {
                self.close_context_menu();
                Task::none()
            }
            Message::ContextDrill { index, open } => {
                self.drill_context_menu(index, open);
                Task::none()
            }
            Message::CopyNoteText(text) => iced::clipboard::write(text),
            Message::RevealInFinder => {
                if !self.rename_in_progress() {
                    RenameController::reveal(&mut self.name_popover, &self.path);
                    return unfocus_widget(self.name_popover_id.clone());
                }
                Task::none()
            }
            Message::Customize(event) => self.customize(event),
            Message::Favorite(event) => self.favorite_event(event),
            Message::StripLaser => {
                let task = self.handle(Message::Laser(laser::Event::Button));
                self.strip_laser_options = self.laser.options_open;
                task
            }
            Message::Laser(event) => {
                if self.image_mode {
                    return Task::none();
                }
                use laser::Event::{Button, SetActive, Toggle};
                let was_on = self.laser.active;
                if event == Button {
                    self.strip_laser_options = false;
                }
                if event == Toggle && !was_on {
                    self.close_tool_palette();
                } else if event == SetActive(true)
                    || (event == Button && (!was_on || !self.laser.options_open))
                {
                    self.close_overflow();
                    self.close_tool_menu();
                }
                if self
                    .shell
                    .apply_laser(event, ui::reading::shell::LaserMode::MarkupBar)
                {
                    let l = &self.laser;
                    return Task::done(Message::LaserPrefsChanged(
                        l.color, l.tail, l.gravity, l.duration, l.size,
                    ));
                }
                if !was_on && self.laser.active {
                    return self.end_note_tool();
                }
                Task::none()
            }
            Message::ToggleNoteFilter => {
                self.note_filter_open = !self.note_filter_open;
                self.note_actions_open = false;
                Task::none()
            }
            Message::NoteActions(open) => {
                self.note_actions_open = open;
                self.note_filter_open = false;
                Task::none()
            }
            Message::BookmarkActions(open) => {
                self.bookmark_actions_open = open;
                Task::none()
            }
            Message::BookmarkThisPage => {
                self.bookmark_actions_open = false;
                self.viewer()
                    .map(|v| v.current)
                    .map_or_else(Task::none, |page| self.toggle_bookmark(page))
            }
            Message::SetNoteFilter(filter) => {
                self.note_filter = filter;
                self.note_filter_open = false;
                Task::none()
            }
            Message::EscapeNoteEdit => {
                self.escape_handled = true;
                let action = if self.viewer().is_some_and(|v| v.edit.open.colors_open) {
                    EditMessage::ToggleNoteColors
                } else {
                    EditMessage::CommitText
                };
                self.update(Message::Edit(action))
            }
            Message::ToggleNamePopover => {
                if self.image_mode
                    || self.customizing.is_some()
                    || self.tips
                    || self.rename_in_progress()
                    || !matches!(self.state, State::Ready(_))
                {
                    return Task::none();
                }
                // A Folder Options pop-up never reopens with the menu.
                self.folder.choosing = None;
                if self.name_popover.is_some() {
                    self.name_popover = None;
                    return unfocus_widget(self.name_popover_id.clone());
                }
                let name = self
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.open_name_popover_with_text(&name)
            }
            Message::CloseNamePopover => {
                if self.rename_in_progress() {
                    return Task::none();
                }
                self.name_popover = None;
                self.folder.choosing = None;
                unfocus_widget(self.name_popover_id.clone())
            }
            Message::NamePopoverInput(value) => {
                RenameController::input(&mut self.name_popover, value);
                Task::none()
            }
            Message::RenameWaitOver(wait_id) => {
                if let Some(popover) = self.name_popover.as_mut()
                    && matches!(
                        popover.phase,
                        RenamePhase::WaitingToSettle { wait_id: active, .. } if active == wait_id
                    )
                {
                    popover.refuse(crate::fl!("rename-still-saving"));
                    return operation::focus(self.name_popover_id.clone());
                }
                Task::none()
            }
            Message::Opened(Ok(Opened::Ready(info))) | Message::Unlocked(Ok(Some(info))) => {
                self.ready(info)
            }
            Message::Opened(Ok(Opened::NeedsPassword)) => {
                if let State::Opening(handle) = &self.state {
                    self.last_known_stamp = handle.last_stamp();
                    self.state = State::Locked {
                        handle: handle.clone(),
                        password: String::new(),
                        wrong: false,
                    };
                }
                Task::none()
            }
            Message::Opened(Err(error)) | Message::Unlocked(Err(error)) => {
                self.fail(error);
                Task::none()
            }
            Message::PasswordChanged(value) => {
                if let State::Locked { password, .. } = &mut self.state {
                    *password = value;
                }
                Task::none()
            }
            Message::SubmitPassword => match &self.state {
                State::Locked {
                    handle, password, ..
                } => Task::perform(handle.authenticate(password.clone()), |result| {
                    Message::Unlocked(flatten(result).map_err(|error| error.describe()))
                }),
                _ => Task::none(),
            },
            Message::Unlocked(Ok(None)) => {
                if let State::Locked {
                    wrong, password, ..
                } = &mut self.state
                {
                    *wrong = true;
                    password.clear();
                }
                Task::none()
            }
            Message::Viewer(message) => {
                match &message {
                    PdfMessage::Release { .. } => {
                        self.pill_dismissed = false;
                        self.pill_copied = false;
                    }
                    PdfMessage::UserViewChanged(_) | PdfMessage::Zoom(_) => {
                        self.pill_dismissed = true;
                    }
                    _ => {}
                }
                if self.context_open() {
                    self.context_viewer_update(message)
                } else {
                    self.viewer_update(message)
                }
            }
            Message::PillHighlight => {
                self.dismiss_pill();
                let commit = self.commit_typing();
                let Some(viewer) = self.viewer_mut() else {
                    return commit;
                };
                let task = viewer.highlight_selection(prev_pdf::annotation::TextMarkup::Highlight);
                Task::batch([commit, self.viewer_task(task)])
            }
            Message::PillCopy => {
                if self.viewer().is_none() {
                    return Task::none();
                }
                self.pill_copied = true;
                self.pill_copy_ticket = self.pill_copy_ticket.wrapping_add(1);
                let ticket = self.pill_copy_ticket;
                let copy = self
                    .viewer_mut()
                    .unwrap()
                    .copy_selection()
                    .map(Message::Viewer);
                let hide = Task::perform(
                    crate::bg::delay(std::time::Duration::from_millis(600)),
                    move |()| Message::PillCopiedDone(ticket),
                );
                Task::batch([copy, hide])
            }
            Message::PillCopiedDone(ticket) => {
                if self.pill_copy_ticket == ticket {
                    self.dismiss_pill();
                }
                Task::none()
            }
            Message::PillNote { page, point } => {
                self.dismiss_pill();
                let commit = self.commit_typing();
                let create =
                    self.viewer_update(PdfMessage::Editing(EditMessage::CreateContextText {
                        page,
                        point,
                        note: true,
                    }));
                Task::batch([commit, create])
            }
            Message::PillLookUp => {
                self.dismiss_pill();
                if let Some(viewer) = self.viewer() {
                    if let Some((text, origin, height)) = viewer.selection_lookup_anchor() {
                        let (at, size) = self.lookup_window_point(viewer, origin, height);
                        crate::lookup_macos::show(&text, at, size);
                    } else if let Some(text) = viewer.selected_text()
                        && let Some(at) = crate::lookup_macos::pointer_in_key_window()
                    {
                        crate::lookup_macos::show(&text, at, 14.0);
                    }
                }
                Task::none()
            }
            Message::ChooseReadingHand => {
                let Some((ptr, tool)) = self
                    .viewer()
                    .map(|v| (v.reading_pointer.get(), v.edit.tool))
                else {
                    return Task::none();
                };
                use super::super::viewer::ReadingPointer;
                // The Mark up row offers Hand at every width, the bar above
                // it only in full screen.
                let hand = if self.markup_bar {
                    ReadingPointer::KeyHand
                } else if self.expanded_bar_shown.get() && ptr != ReadingPointer::Hidden {
                    ReadingPointer::Hand
                } else {
                    return Task::none();
                };
                self.laser.deactivate();
                let task = if tool != super::super::markup::Tool::Select {
                    self.update(Message::Edit(EditMessage::SetTool(
                        super::super::markup::Tool::Select,
                    )))
                } else {
                    Task::none()
                };
                if let Some(viewer) = self.viewer() {
                    viewer.reading_pointer.set(hand);
                }
                task
            }
            Message::ReadingAddNoteButton => {
                if self.image_mode {
                    return Task::none();
                }
                if self
                    .viewer()
                    .is_some_and(|v| v.edit.tool == super::super::markup::Tool::Note)
                {
                    self.stop_reading_note()
                } else {
                    self.activate_reading_note()
                }
            }
            Message::StopReadingNote => self.stop_reading_note(),
            Message::ReadingShortcut(action) => self.shortcut(action).unwrap_or_else(Task::none),
            Message::CloseResults => self.close_results(),
            Message::RailScrolled(which, y) => {
                if self.sidebar == Some(which) {
                    self.results.rail_y = y;
                }
                Task::none()
            }
            Message::ResultsScrolled(viewport) => {
                self.results.list.scrolled(viewport);
                Task::none()
            }
            Message::ShowSidebar(sidebar) => self.show_sidebar(sidebar),
            Message::ThumbnailsScrolled(viewport) => {
                let offset = viewport.absolute_offset().y;
                self.thumbnails_view = (offset, viewport.bounds().height);
                self.thumb_scroll_target = None;
                if let Some(y) = self.thumb_drag_y {
                    if self.reordering_thumbnails() {
                        self.update_reorder_position(y);
                    } else if self.drop_hover.is_some() {
                        self.drop_hover = self.thumbnail_gap_for(y);
                    }
                }
                self.thumbnails_for(offset, viewport.bounds().height)
            }
            Message::PageInputFocused => {
                if self.page_input.is_none()
                    && let State::Ready(viewer) = &self.state
                {
                    self.page_input = Some(viewer.page_label(viewer.current));
                    self.page_input_from = Some((viewer.current, viewer.view));
                }
                operation::focus(self.page_input_id.clone())
                    .chain(operation::select_all(self.page_input_id.clone()))
            }
            Message::PageInputChanged(value) => {
                if self.page_input.is_none()
                    && let State::Ready(viewer) = &self.state
                {
                    self.page_input_from = Some((viewer.current, viewer.view));
                }
                self.page_input = Some(value);
                Task::none()
            }
            Message::PageInputLeft => {
                self.page_input = None;
                self.page_input_from = None;
                Task::none()
            }
            Message::FoldFindField => self.search_dropdown(false),
            Message::SearchDropdown(open) => {
                let task = self.search_dropdown(open);
                if open {
                    task
                } else {
                    Task::batch([task, self.close_results()])
                }
            }
            Message::ClearSearch => Task::batch([
                self.viewer_update(PdfMessage::SearchChanged(String::new())),
                operation::focus(self.search_id.clone()),
            ]),
            Message::Tips(open) => self.show_tips(open),
            Message::MoreTips(more) => {
                self.tips_more = more;
                Task::none()
            }
            Message::DismissSearchInput => Task::batch([
                self.search_dropdown(false),
                self.viewer_update(PdfMessage::SearchChanged(String::new())),
                self.close_results(),
            ]),
            Message::SearchReturn { previous } => {
                if !self.search_accepts_keys() {
                    return Task::none();
                }
                self.viewer_update(if previous {
                    PdfMessage::PreviousMatch
                } else {
                    PdfMessage::NextMatch
                })
            }
            Message::SearchFocusChanged(focused) => {
                self.search_focused = focused;
                if focused {
                    self.pages_focus = false;
                    if let State::Ready(viewer) = &mut self.state {
                        viewer.clear_page_selection();
                    }
                }
                Task::none()
            }
            Message::PageInputSubmitted => {
                let input = self.page_input.take().unwrap_or_default();
                self.page_input_from = None;
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let go_to = match resolve_page(&input, viewer) {
                    Some(page) => self.viewer_update(PdfMessage::GoTo { page, point: None }),
                    None => Task::none(),
                };
                Task::batch([go_to, unfocus_widget(self.page_input_id.clone())])
            }
            Message::ModeSelected(ModeChoice(mode)) => {
                self.viewer_update(PdfMessage::SetMode(mode))
            }
            Message::ToggleOutline(path) => {
                if !self.collapsed_outline.remove(&path) {
                    self.collapsed_outline.insert(path);
                }
                self.outline_revision += 1;
                Task::none()
            }
            Message::OutlineLoaded(generation, epoch, outline) => {
                if generation != self.viewer_generation
                    || self.viewer().is_none_or(|v| v.page_map() != epoch)
                {
                    return Task::none();
                }
                self.collapsed_outline.clear();
                self.outline_loaded = true;
                self.outline_revision += 1;
                if let State::Ready(viewer) = &mut self.state {
                    viewer.search.replace_outline(&outline);
                    viewer.info.outline = outline;
                }
                self.follow_results(false)
            }
            Message::NotesLoadFailed(generation, error) => {
                if generation == self.viewer_generation {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::ClearBookmarks => {
                self.bookmark_actions_open = false;
                self.clear_bookmarks()
            }
            Message::ClearNotes => {
                self.note_actions_open = false;
                self.clear_notes()
            }
            Message::ConfirmClearNotes(generation, edits, Ok(notes)) => {
                self.confirm_clear_notes(generation, edits, notes)
            }
            Message::ConfirmClearNotes(_, _, Err(error)) => {
                self.notice = Some(error);
                Task::none()
            }
            Message::NewNoteFolder if self.note_actions_open => {
                self.note_actions_open = false;
                self.handle(Message::NewNoteFolder)
            }
            Message::NewNoteFolder
            | Message::ToggleNoteFolder(_)
            | Message::RenameNoteFolder(_)
            | Message::NoteFolderName(_)
            | Message::SaveNoteFolderName
            | Message::DeleteNoteFolder(_)
            | Message::MoveNote(..)
            | Message::NoteCardPressed(..)
            | Message::NoteCardReleased(..)
            | Message::NoteDragMoved(_)
            | Message::NoteFolderHovered(..)
            | Message::NoteDragReleased => self.note_folder_update(message),
            Message::ToggleBookmark(page) => self.toggle_bookmark(page),
            Message::RenameBookmark(page) => self.edit_bookmark(page),
            Message::BookmarkTitleChanged(title) => {
                if let Some((_, draft)) = &mut self.editing_bookmark {
                    *draft = title;
                }
                Task::none()
            }
            Message::SaveBookmarkTitle => {
                if let Some((page, title)) = self.editing_bookmark.take() {
                    self.bookmarks.borrow_mut().titles.remove(&page);
                    self.rename_bookmark(page, title.trim(), false);
                }
                Task::none()
            }
            Message::BookmarkTitleLoaded(page, request, title) => {
                self.bookmark_title_read(page, &request, &title)
            }
            Message::Print if !self.print_available() => Task::none(),
            Message::Print => self.print(),
            Message::PrintReady(Ok(file), _printing) => {
                let title = self
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Task::perform(
                    async move {
                        let printed = portal::print(file.to_path_buf(), title).await;
                        drop(file);
                        printed
                    },
                    Message::PrintFinished,
                )
            }
            Message::AutosaveDue(generation) => self.autosave(generation),
            Message::PastedOnPage(at, edits, result) => {
                if self.rename_in_progress()
                    || !self.viewer().is_some_and(|v| {
                        at.order.still_in(v)
                            && v.edits_sent() == edits
                            && !v.page_change_pending()
                            && v.edit.text.is_none()
                            && v.edit.field.is_none()
                    })
                {
                    self.notice = Some(crate::fl!("pdf-paste-refused"));
                    return Task::none();
                }
                let drag_ui::ImageDrop { page, point, .. } = at;
                match result {
                    Ok(clip @ (crate::paste::Clip::Image(_) | crate::paste::Clip::Text(_))) => self
                        .viewer_update(PdfMessage::Editing(EditMessage::PasteOnPage {
                            page,
                            point,
                            clip: Box::new(clip),
                        })),
                    _ => {
                        self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                        Task::none()
                    }
                }
            }
            Message::ImageStamp(at, edits, result) => {
                if self.blocks_shortcut_input()
                    || self.page_commands_wait()
                    || !self.viewer().is_some_and(|v| {
                        at.order.still_in(v) && v.current == at.page && v.edits_sent() == edits
                    })
                {
                    self.notice = Some(crate::fl!("pdf-paste-refused"));
                    return Task::none();
                }
                if let Ok(crate::paste::Clip::Image(image)) = result
                    && let Some(place) = self.paste_place()
                {
                    self.pasted(place, Ok(crate::paste::Clip::Image(image)))
                } else {
                    self.notice = Some("Copy an image first to paste it as a stamp.".into());
                    Task::none()
                }
            }
            Message::Pasted(place, result) => self.pasted(place, result),
            Message::AreaDragReady(ticket, result) => self.area_drag_ready(ticket, result),
            Message::PagesDragReady(pages, result) => {
                self.pages_drag_ready(pages, result, &iced::Theme::Light)
            }
            Message::DroppedImage(image, at) => self.dropped_image(image, at),
            Message::PastedText(place, text) => self.text_pasted(&place, text),
            Message::Saved(generation, covered, result) => {
                self.saves_running = self.saves_running.saturating_sub(1);
                match result {
                    Ok(()) => {
                        self.original_kept = true;
                        // A failure told meanwhile holds: nothing more is
                        // written after it.
                        self.acknowledge_save(generation, covered);
                        if let Some(handle) = self.document() {
                            self.last_known_stamp = handle.last_stamp();
                        }
                    }
                    Err(_) if self.half_redacted() => {}
                    Err(notice) => {
                        self.pending_redaction_notice = None;
                        if !self.save_failed || self.notice.is_none() {
                            self.notice = Some(notice);
                        }
                        self.save_failed = true;
                        self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
                    }
                }
                Task::none()
            }
            Message::SavedNothing(generation, covered) => {
                self.saves_running = self.saves_running.saturating_sub(1);
                if self.save_failed {
                    self.pending_redaction_notice = None;
                    self.notice = Some(crate::fl!("pdf-save-unwritten"));
                } else {
                    self.acknowledge_save(generation, covered);
                }
                Task::none()
            }
            Message::SidebarResized(drag) => {
                self.sidebar_width.drag(drag);
                if drag != Drag::Ended {
                    return Task::none();
                }
                let (offset, height) = self.thumbnails_view;
                Task::batch([self.follow_thumbnail(), self.thumbnails_for(offset, height)])
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::DismissNotice => {
                if self.notice.take().is_none() {
                    self.lasting_notice = None;
                }
                self.insert_failed = false;
                Task::none()
            }
            Message::Menu(Some(Menu::Pages)) if self.overflow == Some(Bar::Main) => {
                self.close_overflow_tool();
                self.reading.close_panel();
                self.open_page_tools_menu(false)
            }
            Message::PinPageTools => {
                if self.overflow == Some(Bar::Main) {
                    self.close_overflow_tool();
                    self.reading.close_panel();
                    if self.page_tools_pinned {
                        self.close_page_tools();
                    } else {
                        return self.open_page_tools_menu(true);
                    }
                }
                Task::none()
            }
            Message::LeavePageTools => {
                if !self.page_tools_pinned {
                    self.close_page_tools();
                }
                Task::none()
            }
            Message::OpenMenu(event) => {
                use crate::ui::reading::open_menu::OpenMenuEvent;
                if !matches!(
                    event,
                    OpenMenuEvent::LeaveRoot | OpenMenuEvent::LeaveTarget(_)
                ) {
                    self.close_overflow_tool();
                    self.reading.close_panel();
                    self.close_page_tools();
                }
                if let Some(request) = self.shell.apply_open_menu(event) {
                    self.close_page_tools();
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
            Message::Overflow(bar) => {
                self.markup_extras.close();
                self.sharpen = None;
                self.reading.close_panel();
                self.close_page_tools();
                self.open_menu.close();
                if self.overflow != bar {
                    self.more_tools.clear();
                }
                self.overflow = bar;
                self.color_picker = None;
                self.close_overflow_tool();
                if bar.is_some() {
                    self.cancel_name_popover_if_not_renaming();
                    return self.search_dropdown(false);
                }
                Task::none()
            }
            Message::Edit(_) if self.refuses_edits() => Task::none(),
            Message::OpenColorPicker(..)
            | Message::ColorPickerAction(_)
            | Message::ColorEyedropperPicked(_)
            | Message::MarkupSwatchClicked(..)
            | Message::MainMarkupOption(..)
            | Message::ToolbarMenu(..)
            | Message::MarkupOption(..)
            | Message::MarkupExtras(_)
            | Message::ToggleMarkupBar
            | Message::Menu(_)
            | Message::Edit(_)
            | Message::NotesLoaded(..)
            | Message::ShowAnnotation(..)
            | Message::ToggleNoteExpanded(..)
            | Message::ToggleNoteColorStrip(..)
            | Message::CloseNoteColorStrip
            | Message::SetNoteColor(..)
            | Message::NoteColorReady { .. }
            | Message::OpenNoteCustomColor(..)
            | Message::NoteCustomColorAction(_)
            | Message::DeleteNote(..)
            | Message::FocusNoteBody
            | Message::FocusNoteTitle
            | Message::SubmitNoteTitle
            | Message::EditSidebarNote(..)
            | Message::SidebarNoteReady { .. }
            | Message::SignaturesLoaded(_)
            | Message::PlaceSignature(_)
            | Message::RemoveSignature(_)
            | Message::NewSignature
            | Message::SignatureTab(_)
            | Message::SignatureStroke(_)
            | Message::ClearSignature
            | Message::SignatureText(_)
            | Message::SignaturePenWidth(_)
            | Message::SignatureInk(_)
            | Message::SignatureDescription(_)
            | Message::ChooseSignatureImage
            | Message::SignatureImageChosen(_)
            | Message::SignatureImageMade(_)
            | Message::SaveSignature
            | Message::SignatureSaved(_)
            | Message::CancelSignature => self.markup_update(message),
            Message::InsertChosen(_) if self.rename_in_progress() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                Task::none()
            }
            Message::PageAction(_)
            | Message::ApplyRedactions
            | Message::ApplyConfirmedRedactions(_)
                if self.rename_in_progress() =>
            {
                Task::none()
            }
            Message::PageAction(action) => self.page_action(action),
            Message::PagesCopied(count, result) => {
                self.pages_copied(count, result);
                Task::none()
            }
            Message::InsertChosen(Ok(paths)) => self.insert_files(paths),
            Message::InsertChosen(Err(error)) => {
                self.notice = Some(crate::fl!("pdf-file-dialog-failed", error = error));
                Task::none()
            }
            Message::InsertRead(id, _) if self.rename_in_progress() => {
                self.cancel_pending_insert(id);
                self.notice = Some(crate::fl!("pages-insert-busy"));
                Task::none()
            }
            Message::InsertRead(id, result) => self.insert_read(id, result),
            Message::NothingToInsert(kept) => {
                match kept {
                    Some(id) => self.cancel_pending_insert(id),
                    None => self.notice = Some(crate::fl!("pages-insert-busy")),
                }
                Task::none()
            }
            Message::ThumbnailPressed(page) => self.thumbnail_pressed(page),
            Message::ThumbnailsMoved(point) => {
                self.thumbnails_moved(point);
                self.pointer_over_sidebar = self.drop_gap(point.y);
                if self.moving_image() {
                    self.drop_hover = self.pointer_over_sidebar;
                }
                Task::none()
            }
            Message::ThumbnailsViewportMoved(point) => self.thumbnails_viewport_moved(point),
            Message::ThumbnailsLeft => {
                self.thumbnail_pointer = None;
                self.thumbnail_viewport_pointer = None;
                self.pointer_over_sidebar = None;
                if self.moving_image() {
                    self.drop_hover = None;
                }
                Task::none()
            }
            Message::ThumbnailsReleased => {
                if self.note_drag.is_some() {
                    self.note_folder_update(Message::NoteDragReleased)
                } else {
                    self.thumbnails_released()
                }
            }
            Message::Export(message)
                if self.rename_in_progress() && !matches!(message, ExportMessage::Done(_)) =>
            {
                Task::none()
            }
            Message::Export(message) => self.export_update(message),
            Message::ConfirmRedactions(true) => self.request_redact_confirm(),
            Message::ConfirmRedactions(false) => {
                self.clear_redact_confirm();
                Task::none()
            }
            Message::RedactCountLoaded(ticket, generation, edits, result) => {
                self.redact_count_loaded(ticket, generation, edits, result)
            }
            Message::ApplyRedactions => self.apply_redactions(),
            Message::ApplyConfirmedRedactions(ticket) => self.apply_confirmed_redactions(ticket),
            Message::Revert(message) => self.revert_update(message),
            Message::Unsaved(choice) => self.unsaved_choice(choice),
            Message::ArrivalLate => self.arrival_late(),
            Message::AnswerLate(go_on) => self.answer_late(go_on),
            Message::AnnotationRendered(result, gap, source, moving, _arrival) => {
                self.annotation_rendered(result, gap, source, moving)
            }
            Message::SidebarSaved(source) => self.finish_sidebar_move(&source),
            Message::ToggleInspector => self.toggle_inspector(),
            Message::MetadataLoaded(generation, metadata) => {
                if generation == self.viewer_generation
                    && let Some(inspector) = self.inspector.as_mut()
                {
                    *inspector = Some(metadata);
                }
                Task::none()
            }
            Message::PrintReady(Err(error), _printing) => {
                self.update(Message::PrintFinished(Err(error)))
            }
            Message::PrintFinished(Err(error)) | Message::OpenUriFinished(Err(error)) => {
                if !self.save_failed && !self.insert_failed && self.lasting_notice.is_none() {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::PrintFinished(Ok(())) | Message::OpenUriFinished(Ok(())) => Task::none(),
            Message::DragDocumentTitle => {
                if !self.image_mode
                    && self.path.exists()
                    && !self.rename_in_progress()
                    && self.name_popover.is_none()
                {
                    let whole = self.file_gap().is_none();
                    let started = crate::drag::start_file(&self.path, None, whole);
                    self.note_drag_started(started);
                    return self.save_owed();
                }
                Task::none()
            }
            Message::FileChangedOnDisk => self.handle_file_changed_on_disk(),
            Message::LiveReloadOpened(generation, result) => {
                self.finish_live_reload(generation, result)
            }
            Message::LinkScrolling => {
                if self.split_view_active() {
                    self.reading.linked.enabled ^= true;
                }
                Task::none()
            }
            Message::ToggleSplitView => self.toggle_split_view(),
            Message::ToggleSplitOrientation(orientation) => {
                if self.split_view_active() && self.split_orientation == orientation {
                    self.toggle_split_view()
                } else {
                    self.open_split_view(orientation)
                }
            }
            Message::SetSplitOrientation(orientation) => {
                if self.split_viewer.is_some() {
                    self.open_split_view(orientation)
                } else {
                    self.split_orientation = orientation;
                    Task::none()
                }
            }
            Message::SplitViewer(message) => self.split_viewer_update(message),
            Message::SplitResized(drag) => {
                let main = self.canvas_bounds.get();
                let other = self.split_canvas_bounds.get();
                self.shell.resize_split(
                    drag,
                    iced::Size::new(main.width + other.width, main.height + other.height),
                );
                Task::none()
            }
            Message::ThumbDragScrollTick => self.tick_thumb_drag_scroll(),
        }
    }

    fn show_sidebar(&mut self, sidebar: Option<Sidebar>) -> Task<Message> {
        if sidebar != Some(Sidebar::Thumbnails) {
            self.pages_focus = false;
            if let Some(viewer) = self.viewer_mut() {
                viewer.clear_page_selection();
            }
        }
        if sidebar == Some(Sidebar::Search) && self.sidebar != sidebar {
            self.results.previous = self.sidebar;
        }
        self.cancel_note_gesture();
        if sidebar == Some(Sidebar::Notes) {
            self.reload_note_folders();
        }
        if sidebar != Some(Sidebar::Bookmarks) {
            self.editing_bookmark = None;
        }
        if sidebar != self.sidebar && !self.image_mode {
            let width_changes = sidebar.is_some() != self.sidebar.is_some();
            let in_fit = self
                .viewer()
                .is_some_and(|v| !matches!(v.fit, super::super::layout::Fit::Zoom(_)));
            self.sidebar_place = if (width_changes && in_fit)
                || self.sidebar_place == SidebarPlace::AwaitingResize
            {
                SidebarPlace::AwaitingResize
            } else {
                SidebarPlace::Dirty
            };
        }
        self.cancel_thumbnail_drag();
        self.clear_thumbnail_hover();
        let restoring = self.sidebar == Some(Sidebar::Search)
            && sidebar.is_some()
            && sidebar == self.results.previous;
        self.sidebar = sidebar;
        if sidebar == Some(Sidebar::Search) {
            return self.follow_results(true);
        }
        if restoring {
            let (id, y) = if sidebar == Some(Sidebar::Thumbnails) {
                (self.thumbnails_id.clone(), self.thumbnails_view.0)
            } else {
                (self.results.rail.clone(), self.results.rail_y)
            };
            return Task::batch([
                operation::scroll_to(
                    id,
                    scrollable::AbsoluteOffset {
                        x: None,
                        y: Some(y),
                    },
                ),
                self.thumbnails_for(self.thumbnails_view.0, self.thumbnails_view.1),
                self.load_notes(),
            ]);
        }
        self.results.rail_y = 0.;
        self.thumbnails_view = (0.0, self.thumbnails_view.1);
        Task::batch([
            self.thumbnails_for(0.0, 1000.0),
            self.follow_thumbnail(),
            self.load_notes(),
        ])
    }
}

/// Unfocus only the named widget if it is still focused when the operation
/// runs, so a delayed focus cleanup never clears Search or another field.
pub(super) fn unfocus_widget(target: Id) -> Task<Message> {
    struct Unfocus(Id);

    impl<T> iced::advanced::widget::Operation<T> for Unfocus {
        fn focusable(
            &mut self,
            id: Option<&Id>,
            _bounds: iced::Rectangle,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
        ) {
            if id == Some(&self.0) && state.is_focused() {
                state.unfocus();
            }
        }

        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<T>),
        ) {
            operate(self);
        }
    }

    iced::advanced::widget::operate(Unfocus(target))
}

/// A page label or 1-based page number to a page index.
fn resolve_page(input: &str, viewer: &PdfViewer) -> Option<usize> {
    let input = input.trim();
    if let Some(page) = viewer
        .info
        .page_labels
        .iter()
        .position(|label| label.as_deref() == Some(input))
    {
        return Some(page);
    }
    let number: usize = input.parse().ok()?;
    (1..=viewer.page_count())
        .contains(&number)
        .then(|| number - 1)
}
