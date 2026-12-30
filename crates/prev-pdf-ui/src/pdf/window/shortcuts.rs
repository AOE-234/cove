use super::*;

impl PdfWindow {
    pub fn step_tool(&self) -> StepTool {
        self.viewer().map_or_else(
            || self.pending_tool.unwrap_or(StepTool::pointer(false)),
            |viewer| StepTool {
                hand: viewer.hand_active(),
                markup: self.markup_bar,
                tool: viewer.edit.tool,
            },
        )
    }

    pub fn carry_tool(&mut self, choice: StepTool) -> Task<Message> {
        if self.viewer().is_none() {
            self.pending_tool = Some(choice);
            return Task::none();
        }
        let bar = if choice.markup {
            self.ensure_markup_bar_open()
        } else {
            Task::none()
        };
        let tool = if choice.hand {
            self.tool_shortcut(Action::Pointer(true))
                .unwrap_or_else(Task::none)
        } else {
            self.update(Message::Edit(EditMessage::SetTool(choice.tool)))
        };
        Task::batch([bar, tool])
    }

    /// Handles a shortcut meant for this window. Returns `None` for actions
    /// that it does not handle.
    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if action == Action::Escape && (self.cancel_thumbnail_drag() || self.cancel_note_gesture())
        {
            return Some(Task::none());
        }
        if self.editing_bookmark.is_some() {
            return match action {
                Action::Escape => {
                    self.cancel_bookmark_rename();
                    Some(Task::none())
                }
                Action::HideSidebar
                | Action::Thumbnails
                | Action::Contents
                | Action::NotesSidebar
                | Action::BookmarksSidebar
                | Action::Open
                | Action::CloseWindow
                | Action::Quit
                | Action::Settings => self.dispatch_shortcut(action),
                _ => Some(Task::none()),
            };
        }
        if self.tips {
            match action {
                Action::FirstPage => return self.tips_key(&Key::Named(Named::Home)),
                Action::LastPage => return self.tips_key(&Key::Named(Named::End)),
                Action::Escape => {}
                _ if action.is_window_action() => {}
                _ => return Some(Task::none()),
            }
        }
        if self.is_customizing() {
            if action == Action::Escape {
                if self.markup_customizing.take().is_none()
                    && let Some(state) = &mut self.customizing
                    && state.escape()
                {
                    self.customizing = None;
                }
                return Some(Task::none());
            }
            if let Some(binding) = crate::shortcuts::binding(action)
                && !binding.command()
                && !binding.shift()
                && !binding.alt()
                && let Some(named) = binding.named()
                && let Some(task) = self.customize_key(&Key::Named(named), Modifiers::empty())
            {
                return Some(task);
            }
            return (!action.is_window_action()).then(Task::none);
        }
        if self.redact_confirm.is_some() || self.redact_confirm_pending.is_some() {
            return match action {
                Action::Escape => {
                    self.clear_redact_confirm();
                    Some(Task::none())
                }
                _ if action.is_window_action() => None,
                _ => Some(Task::none()),
            };
        }
        if self.revert.is_some() {
            return match action {
                Action::Escape => Some(self.update(Message::Revert(RevertMessage::Cancel))),
                _ if action.is_window_action() => None,
                _ => Some(Task::none()),
            };
        }
        let edit = matches!(
            action,
            Action::Undo
                | Action::Redo
                | Action::Paste
                | Action::Page(_)
                | Action::InsertPagesFromFile
                | Action::InsertBlankPage
                | Action::RotateLeft
                | Action::RotateRight
                | Action::Crop
        );
        let naming = self.page_input.is_some()
            || self.editing_note_folder.is_some()
            || self.name_popover.is_some();
        if naming && (edit || matches!(action, Action::ToggleBookmark | Action::Sharpen)) {
            return Some(Task::none());
        }
        if self.sheet_open() && action != Action::Escape && (edit || self.name_popover.is_none()) {
            return (!action.is_window_action()).then(Task::none);
        }
        self.dispatch_shortcut(action)
    }

    fn dispatch_shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if matches!(action, Action::Pointer(_) | Action::Tool(_)) {
            return self.tool_shortcut(action);
        }
        // Marking up an image, the image window handles everything but
        // editing the markup.
        if self.image_mode
            && !matches!(
                action,
                Action::Undo
                    | Action::Redo
                    | Action::Paste
                    | Action::Escape
                    | Action::ShowMarkup
                    | Action::ZoomIn
                    | Action::ZoomOut
                    | Action::ActualSize
                    | Action::ZoomToFit
                    | Action::FitWidth
            )
        {
            return None;
        }
        let search_dropdown_shown = self.search_dropdown_shown();
        let can_customize = self.can_customize_toolbar();
        let pill_visible = self.selection_pill_geometry().is_some();
        let thumbnail_focus = self.thumbnail_focus();
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let task = match action {
            Action::Escape => return self.escape_shortcut(pill_visible, search_dropdown_shown),
            Action::Copy if thumbnail_focus => self.page_action(PageAction::Copy),
            Action::Paste => self.paste(),
            Action::Page(action) => self.page_action(action),
            Action::InsertPagesFromFile => self.page_action(PageAction::InsertFile),
            Action::InsertBlankPage => self.page_action(PageAction::InsertBlank),
            Action::SelectAll if thumbnail_focus => self.page_action(PageAction::SelectAll),
            Action::RotateLeft => self.page_action(PageAction::RotateLeft),
            Action::RotateRight => self.page_action(PageAction::RotateRight),
            Action::Crop => self.page_action(PageAction::Crop),
            Action::Export => self.page_action(PageAction::Export),
            Action::RecognizeText => {
                let page = viewer.current;
                self.viewer_update(PdfMessage::RecognizePageText(page))
            }
            Action::Sharpen if self.slideshow.is_none() => self.sharpen_page(),
            Action::Save => self.save_or_export(),
            Action::Rename => self.update(Message::ToggleNamePopover),
            Action::RevealInFinder => self.update(Message::RevealInFinder),
            Action::RevertTo => self.update(Message::Revert(RevertMessage::Open)),
            Action::CustomizeToolbar if can_customize => {
                self.update(Message::Customize(Customize::Open))
            }
            Action::Tips if !self.image_mode => self.update(Message::Tips(true)),
            Action::Inspector => self.toggle_inspector(),
            Action::Copy => {
                let split = self
                    .split_viewer
                    .as_deref_mut()
                    .filter(|split| self.copy_from_split && split.selection().is_some());
                match split {
                    Some(split) => split.copy_selection().map(Message::SplitViewer),
                    None => match viewer.copy_area() {
                        Some(task) => task.map(Message::Viewer),
                        None => viewer.copy_selection().map(Message::Viewer),
                    },
                }
            }
            Action::SelectAll => {
                self.copy_from_split = false;
                viewer.select_all();
                Task::none()
            }
            Action::Find => {
                if self.search_compact.get() || self.rename_in_progress() {
                    return Some(self.search_dropdown(true));
                }
                self.focus_search()
            }
            Action::ShowAllResults if self.slideshow.is_none() => self.show_results(),
            Action::FindNext => self.viewer_update(PdfMessage::NextMatch),
            Action::FindPrevious => self.viewer_update(PdfMessage::PreviousMatch),
            Action::ZoomIn => self.zoom_pointed(Zoom::In),
            Action::ZoomOut => self.zoom_pointed(Zoom::Out),
            Action::ActualSize => self.zoom_pointed(Zoom::ActualSize),
            Action::ZoomToFit => self.zoom_pointed(Zoom::FitPage),
            Action::FitWidth => self.zoom_pointed(Zoom::FitWidth),
            Action::HideSidebar => self.update(Message::ShowSidebar(None)),
            Action::Thumbnails => self.update(Message::ShowSidebar(Some(Sidebar::Thumbnails))),
            Action::Contents => self.update(Message::ShowSidebar(Some(Sidebar::Contents))),
            Action::BookmarksSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Bookmarks))),
            Action::NotesSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Notes))),
            Action::ShowMarkup => self.update(Message::ToggleMarkupBar),
            Action::Undo => self.update(Message::Edit(EditMessage::Undo)),
            Action::Redo => self.update(Message::Edit(EditMessage::Redo)),
            Action::ToggleBookmark => {
                let page = viewer.current;
                self.update(Message::ToggleBookmark(page))
            }
            Action::GoToPage => {
                self.search_focused = false;
                self.page_input = Some(String::new());
                self.page_input_from = Some((viewer.current, viewer.view));
                Task::batch([
                    operation::focus(self.page_input_id.clone()),
                    operation::select_all(self.page_input_id.clone()),
                ])
            }
            Action::NextPage => self.viewer_update(PdfMessage::NextPage),
            Action::PreviousPage => self.viewer_update(PdfMessage::PreviousPage),
            Action::Back => self.viewer_update(PdfMessage::Back),
            Action::Forward => self.viewer_update(PdfMessage::Forward),
            Action::FirstPage => self.viewer_update(PdfMessage::GoTo {
                page: 0,
                point: None,
            }),
            Action::LastPage => {
                let last = viewer.page_count().saturating_sub(1);
                self.viewer_update(PdfMessage::GoTo {
                    page: last,
                    point: None,
                })
            }
            Action::Print => self.update(Message::Print),
            Action::Slideshow => self.toggle_slideshow(),
            Action::Paper(mode) if !self.image_mode => self.set_paper(mode),
            Action::Layout(layout) if !self.image_mode => {
                use crate::ui::reading::controls::Layout;
                match layout {
                    Layout::OnePage => {
                        self.update(Message::ModeSelected(ModeChoice(ViewMode::Continuous)))
                    }
                    Layout::TwoPages => {
                        self.update(Message::ModeSelected(ModeChoice(ViewMode::TwoPages)))
                    }
                    Layout::Margins(choice) => Task::done(Message::WidthMarginsChosen(choice)),
                }
            }
            Action::LinkScrolling if self.split_viewer.is_some() => {
                self.update(Message::LinkScrolling)
            }
            Action::ToggleSplitView if !self.image_mode => self.update(Message::ToggleSplitView),
            Action::LaserPointer if !self.image_mode => {
                self.update(Message::Laser(laser::Event::Toggle))
            }
            _ => return None,
        };
        Some(task)
    }

    fn escape_shortcut(
        &mut self,
        pill_visible: bool,
        search_dropdown_shown: bool,
    ) -> Option<Task<Message>> {
        if self.late.is_some() {
            return Some(self.answer_late(false));
        }
        if self.canvas_drop_hover.is_some() || self.drop_hover.is_some() {
            self.drag_over(None);
            return Some(Task::none());
        }
        if pill_visible {
            self.pill_dismissed = true;
            return Some(Task::none());
        }
        if self.export_dialog.take().is_some() {
            return Some(Task::none());
        }
        if self.unsaved_prompt {
            return Some(self.unsaved_choice(UnsavedChoice::Cancel));
        }
        if self.name_popover.is_some() {
            return Some(self.update(Message::CloseNamePopover));
        }
        if std::mem::take(&mut self.shell.reading.split_options) {
            return Some(Task::none());
        }
        if self.shell.laser.options_open {
            return Some(self.update(Message::Laser(laser::Event::CloseOptions)));
        }
        if self.slideshow.is_some() {
            return Some(self.toggle_slideshow());
        }
        if self.signature_dialog.is_some() {
            return Some(self.update(Message::CancelSignature));
        }
        if self.shell.overflow.is_some() {
            return Some(self.update(Message::Overflow(None)));
        }
        if self.viewer().is_some_and(|v| v.edit.open.colors_open) {
            return Some(self.update(Message::Edit(EditMessage::ToggleNoteColors)));
        }
        if self.menu.is_some() {
            return Some(self.update(Message::Menu(None)));
        }
        if self.shell.tips {
            return Some(self.show_tips(false));
        }
        if search_dropdown_shown || self.sidebar == Some(Sidebar::Search) || self.search_focused {
            return Some(self.update(Message::DismissSearchInput));
        }
        if self.shell.laser.active {
            return Some(self.update(Message::Laser(laser::Event::SetActive(false))));
        }
        if self.viewer().is_some_and(|v| v.edit.open.menu.is_some()) {
            return Some(self.update(Message::Edit(EditMessage::TextMenu(None))));
        }
        let has_edit = self.viewer().is_some_and(|v| {
            v.edit.text.is_some()
                || v.edit.field.is_some()
                || v.edit.pending_tab.is_some()
                || v.edit.selected.is_some()
                || v.edit.tool != super::super::markup::Tool::Select
        });
        if has_edit {
            // With a note card open, Escape finishes only that card and
            // Add Note stays on; the next Escape turns it off.
            if self
                .viewer()
                .is_some_and(|v| v.edit.tool == super::super::markup::Tool::Note)
                && self.editing_note()
            {
                return Some(self.update(Message::Edit(EditMessage::CommitText)));
            }
            let return_ptr = self.note_return_pointer.take();
            let task = self.update(Message::Edit(EditMessage::Deselect));
            if let Some(prev) = return_ptr
                && let Some(viewer) = self.viewer()
            {
                viewer.reading_pointer.set(prev);
            }
            return Some(task);
        }
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        if viewer.hand_active() {
            viewer.release_hand();
            return Some(Task::none());
        }
        if !viewer.search.query.is_empty() {
            return Some(self.update(Message::DismissSearchInput));
        }
        viewer.replace_selection(None)?;
        Some(Task::none())
    }

    pub(super) fn search_accepts_keys(&self) -> bool {
        self.menu.is_none()
            && self.overflow.is_none()
            && self.page_input.is_none()
            && self.editing_bookmark.is_none()
            && self.editing_note_folder.is_none()
            && !self.is_typing_pdf_edit()
            && !self.sheet_open()
            && self.slideshow.is_none()
            && !self.is_customizing()
            && !self.tips
            && self
                .viewer()
                .is_some_and(|viewer| !viewer.edit.open.colors_open)
    }

    pub(super) fn search_keys(&self) -> ui::text_field::SearchKeys<Message> {
        ui::text_field::SearchKeys {
            next: Message::SearchReturn { previous: false },
            previous: Message::SearchReturn { previous: true },
            dismiss: Message::DismissSearchInput,
            enabled: self.search_accepts_keys(),
        }
    }

    fn focus_search(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        self.search_focused = true;
        self.pages_focus = false;
        viewer.clear_page_selection();
        Task::batch([
            operation::focus(self.search_id.clone()),
            operation::select_all(self.search_id.clone()),
        ])
    }

    /// Whether the narrow bar's Search drop-down shows, so the tab row
    /// holds back its hover labels, which would cover it (verdict note on
    /// earlier layouts).
    pub fn search_drop_down_open(&self) -> bool {
        self.search_dropdown_shown()
    }

    pub(super) fn search_dropdown_shown(&self) -> bool {
        self.search_compact.get() && (self.search_open.get() || self.search_focused)
    }

    pub(super) fn search_dropdown(&mut self, open: bool) -> Task<Message> {
        if open {
            if self.rename_in_progress() || self.customizing.is_some() || self.tips {
                return Task::none();
            }
            self.close_overflow();
            self.close_tool_menu();
            self.name_popover = None;
            self.search_open.set(true);
            self.focus_search()
        } else {
            self.search_open.set(false);
            if std::mem::take(&mut self.search_focused) {
                unfocus_widget(self.search_id.clone())
            } else {
                Task::none()
            }
        }
    }

    fn thumbnail_focus(&self) -> bool {
        self.pages_focus && self.sidebar == Some(Sidebar::Thumbnails)
    }

    /// Pastes the latest thing copied, whatever tool is chosen: an image
    /// or text onto the current page, or pages copied in Cove after the
    /// selected page. Pages copied before something else are Paste Pages'
    /// alone, so they never end up in another student's file by surprise.
    pub(super) fn paste(&mut self) -> Task<Message> {
        if self.paste_waits() {
            return Task::none();
        }
        if let Some(files) = crate::paste::copied_files()
            && let Some(viewer) = self.viewer()
            && let Some((page, point)) = viewer.middle_shown()
        {
            let place = drag_ui::MenuPlace::on(viewer, page, point);
            return Task::done(Message::PasteFiles(files, place, None));
        }
        let Some(place) = self.paste_place() else {
            return Task::none();
        };
        self.read_markup_clipboard(|clip| Message::Pasted(place, clip))
    }

    fn paste_waits(&mut self) -> bool {
        let waits = self.page_commands_wait();
        if waits {
            self.notice = Some(crate::pdf::viewer::editing::PAGES_CHANGING.into());
        }
        waits
    }

    /// Where something pasted now would go.
    pub fn paste_place(&self) -> Option<PastePlace> {
        let viewer = self.viewer()?;
        let (page, point) = viewer.middle_shown()?;
        Some(PastePlace {
            mark: drag_ui::ImageDrop::on(viewer, page, point),
            gap: viewer.insertion_point(),
        })
    }

    /// Pastes a picture already read, in the middle of what shows.
    pub fn paste_picture(&mut self, picture: prev_pdf::engine::Bitmap) -> Task<Message> {
        let Some(place) = self.paste_place() else {
            return Task::none();
        };
        self.pasted(place, Ok(crate::paste::Clip::Image(picture)))
    }

    /// `then` takes along what the paste belongs to, so that nothing of it is
    /// left behind to count as still arriving.
    pub(super) fn read_markup_clipboard(
        &mut self,
        then: impl FnOnce(Result<crate::paste::Clip, String>) -> Message + Send + 'static,
    ) -> Task<Message> {
        if let Some(viewer) = self.viewer_mut() {
            viewer.search.cancel_pending_jump();
        }
        Task::perform(spawn(crate::paste::read), move |result| {
            then(result.unwrap_or_else(|_| Err(crate::fl!("pdf-pasting-stopped"))))
        })
    }

    /// The page a paste begun at `place` belongs on, or a notice that it can
    /// no longer be told.
    fn paste_spot(&mut self, place: &PastePlace) -> Option<(usize, prev_pdf::geometry::Point)> {
        if self.paste_waits() {
            return None;
        }
        let holds = self
            .viewer()
            .is_some_and(|viewer| place.mark.order.still_in(viewer));
        if !holds {
            self.notice = Some(crate::fl!("pdf-paste-refused"));
        }
        holds.then_some((place.mark.page, place.mark.point))
    }

    pub(super) fn pasted(
        &mut self,
        place: PastePlace,
        result: Result<crate::paste::Clip, String>,
    ) -> Task<Message> {
        let Some(spot) = self.paste_spot(&place) else {
            return Task::none();
        };
        use crate::paste::Clip;
        match result {
            Ok(Clip::Image(image)) => self.viewer_update(PdfMessage::Editing(
                EditMessage::PasteImage(Arc::new(image), Some(spot)),
            )),
            Ok(Clip::Text(text)) => self.viewer_update(PdfMessage::Editing(
                EditMessage::PasteText(text, Some(spot)),
            )),
            Ok(Clip::Pages) if !self.image_mode && pages_ui::has_copied_pages() => {
                self.page_action_at(PageAction::Paste, Some(place.gap))
            }
            Ok(_) => {
                self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                Task::none()
            }
            // Text still comes through iced.
            Err(_) => {
                let mut place = Some(place);
                iced::clipboard::read().then(move |text| {
                    place.take().map_or_else(Task::none, |place| {
                        Task::done(Message::PastedText(place, text))
                    })
                })
            }
        }
    }

    pub(super) fn text_pasted(
        &mut self,
        place: &PastePlace,
        text: Option<String>,
    ) -> Task<Message> {
        let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
            self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
            return Task::none();
        };
        let Some(spot) = self.paste_spot(place) else {
            return Task::none();
        };
        self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(
            text,
            Some(spot),
        )))
    }

    fn toggle_slideshow(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        let (mode, fit) = match self.slideshow.take() {
            Some((mode, fit)) => {
                viewer.placement = if self.image_mode {
                    Placement::Centered
                } else {
                    Placement::reading(self.width_margins)
                };
                self.effects.push(Effect::LeaveFullscreen);
                (mode, fit)
            }
            None => {
                viewer.placement = Placement::Centered;
                viewer
                    .reading_pointer
                    .set(super::super::viewer::ReadingPointer::Hidden);
                self.slideshow = Some((viewer.mode, viewer.fit));
                self.effects.push(Effect::EnterFullscreen);
                (ViewMode::SinglePage, Fit::Page)
            }
        };
        self.past_zoom_lock(|window| {
            let mode = window.viewer_update(PdfMessage::SetMode(mode));
            let zoom = match fit {
                Fit::Width => Zoom::FitWidth,
                Fit::Page => Zoom::FitPage,
                Fit::Zoom(zoom) => Zoom::By {
                    factor: window.viewer().map_or(1.0, |v| zoom / v.layout.zoom),
                    anchor: (0.0, 0.0),
                },
            };
            Task::batch([mode, window.viewer_update(PdfMessage::Zoom(zoom))])
        })
    }

    /// Navigation and deletion keys.
    pub fn customize_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if self.markup_customizing.is_some() {
            return None;
        }
        let state = self.customizing.as_ref()?;
        if matches!(key.as_ref(), Key::Named(Named::Enter)) && !self.is_typing() {
            return Some(self.customize(Customize::Done));
        }
        if modifiers.shift() && key.as_ref() == Key::Named(Named::Tab) {
            return Some(self.customize(Customize::BackTab));
        }
        state
            .takes_key(key)
            .then(|| self.customize(Customize::Key(key.clone())))
    }

    /// Turns Add Note on without opening the Markup bar. It stays on, one
    /// note per page click, until it is turned off.
    pub(super) fn activate_reading_note(&mut self) -> Task<Message> {
        self.laser.deactivate();
        self.close_tool_palette();
        self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(
            super::super::markup::Tool::Note,
        )))
    }

    /// Turns Add Note off if it is on, as when the window moves to another
    /// document or the Laser takes over.
    pub fn end_note_tool(&mut self) -> Task<Message> {
        if self
            .viewer()
            .is_some_and(|v| v.edit.tool == super::super::markup::Tool::Note)
        {
            self.stop_reading_note()
        } else {
            Task::none()
        }
    }

    /// Leaves Add Note and restores the previous reading pointer.
    pub(super) fn stop_reading_note(&mut self) -> Task<Message> {
        self.close_tool_palette();
        let return_ptr = self.note_return_pointer.take();
        let task = self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(
            super::super::markup::Tool::Select,
        )));
        if let Some(prev) = return_ptr
            && let Some(viewer) = self.viewer()
        {
            viewer.reading_pointer.set(prev);
        }
        task
    }

    fn ensure_markup_bar_open(&mut self) -> Task<Message> {
        if self.markup_bar {
            Task::none()
        } else {
            self.update(Message::ToggleMarkupBar)
        }
    }

    /// The app checks this before sending on any printable key, even one
    /// rebound to a window command like New Tab.
    pub fn blocks_shortcut_input(&self) -> bool {
        self.blocks_folder_keys() || self.viewer().is_none()
    }

    pub(super) fn menu_or_sheet_open(&self) -> bool {
        self.is_customizing()
            || self.tips
            || self.sheet_open()
            || self.search_dropdown_shown()
            || self.editing_bookmark.is_some()
            || self.search_focused
            || self.page_input.is_some()
            || self.editing_note_folder.is_some()
            || self.color_picker.is_some()
            || self.sidebar_menu_open()
            || self.menu.is_some()
            || self.overflow.is_some()
            || self.laser.options_open
            || self.reading.split_options
            || self.viewer().is_some_and(|v| v.edit.open.colors_open)
    }

    /// Only the menus of the tab that shows: one left open in a closed
    /// sidebar comes back with it, and takes no keys until then.
    fn sidebar_menu_open(&self) -> bool {
        self.slideshow.is_none()
            && match self.sidebar {
                Some(Sidebar::Notes) => {
                    self.note_filter_open
                        || self.note_actions_open
                        || self.note_color_strip.is_some()
                        || self.note_custom_picker.is_some()
                }
                Some(Sidebar::Bookmarks) => self.bookmark_actions_open,
                _ => false,
            }
    }

    pub fn field_key(&self, key: &Key, modifiers: Modifiers) -> Option<Message> {
        use prev_pdf::annotation::FieldKind;
        let viewer = self.viewer()?;
        if !matches!(key, Key::Named(_))
            || self.menu_or_sheet_open()
            || self.image_mode
            || self.slideshow.is_some()
            || viewer.edit.text.is_some()
            || viewer.page_change_pending()
            || viewer.page_count() == 0
        {
            return None;
        }
        if *key == Key::Named(Named::Tab)
            && (modifiers.is_empty() || modifiers == Modifiers::SHIFT)
            && (viewer.info.has_form || viewer.edit.field.is_some())
            && !self.thumbnail_focus()
            && viewer.edit.tool == super::super::markup::Tool::Select
        {
            return Some(Message::Edit(EditMessage::TabField(modifiers.shift())));
        }
        if !modifiers.is_empty() {
            return None;
        }
        let edit = viewer.edit.field.as_ref()?;
        let command = match (key.as_ref(), &edit.field.kind) {
            (Key::Named(Named::Escape), _) => EditMessage::CommitField,
            (
                Key::Named(Named::Space),
                FieldKind::Checkbox
                | FieldKind::Radio
                | FieldKind::Choice {
                    editable: false, ..
                },
            ) => EditMessage::ToggleField,
            (Key::Named(n @ (Named::ArrowDown | Named::ArrowUp)), FieldKind::Choice { .. }) => {
                EditMessage::StepChoice(n == Named::ArrowUp)
            }
            (Key::Named(Named::Enter), FieldKind::Choice { .. }) => EditMessage::CommitField,
            _ => return None,
        };
        Some(Message::Edit(command))
    }

    fn tool_shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        use super::super::markup::Tool;
        use super::super::viewer::editing::ToolSetting;
        use crate::shortcuts::ToolKey;
        use prev_pdf::annotation::TextMarkup;
        use prev_store::settings::EraserMode;
        let choosing = matches!(action, Action::Pointer(_))
            && self.overflow == Some(Bar::Main)
            && !self.is_typing_pdf_edit();
        if (self.blocks_shortcut_input() && !choosing) || self.slideshow.is_some() {
            return Some(Task::none());
        }
        match action {
            Action::Pointer(false) => {
                self.laser.deactivate();
                if let Some(viewer) = self.viewer() {
                    viewer.release_hand();
                }
                Some(self.update(Message::Edit(EditMessage::SetTool(Tool::Select))))
            }
            Action::Pointer(true) => {
                self.laser.deactivate();
                let select_task = if self.viewer().is_some_and(|v| v.edit.tool != Tool::Select) {
                    self.update(Message::Edit(EditMessage::SetTool(Tool::Select)))
                } else {
                    self.close_tool_menu();
                    Task::none()
                };
                if let Some(viewer) = self.viewer() {
                    viewer
                        .reading_pointer
                        .set(super::super::viewer::ReadingPointer::KeyHand);
                }
                Some(select_task)
            }
            Action::Tool(ToolKey::Note) if !self.image_mode => Some(if self.markup_bar {
                self.update(Message::Edit(EditMessage::SetTool(Tool::Note)))
            } else {
                self.activate_reading_note()
            }),
            Action::Tool(tool) if !self.image_mode || tool.photo() => {
                self.laser.deactivate();
                let open = self.ensure_markup_bar_open();
                let message = match tool {
                    ToolKey::Eraser | ToolKey::StrokeEraser => {
                        let mode = if tool == ToolKey::Eraser {
                            EraserMode::Circle
                        } else {
                            EraserMode::Object
                        };
                        Message::Edit(EditMessage::ToolSetting(
                            ToolSetting::EraserMode(mode),
                            true,
                        ))
                    }
                    ToolKey::Signature => Message::Menu(Some(Menu::Signatures)),
                    ToolKey::Stamp => {
                        let viewer = self.viewer()?;
                        let (page, point) = viewer.middle_shown()?;
                        let at = drag_ui::ImageDrop::on(viewer, page, point);
                        let edits = viewer.edits_sent();
                        let stamp = self.read_markup_clipboard(move |result| {
                            Message::ImageStamp(at, edits, result)
                        });
                        return Some(Task::batch([open, stamp]));
                    }
                    _ => Message::Edit(EditMessage::SetTool(match tool {
                        ToolKey::Pen => Tool::Draw,
                        ToolKey::Highlight => Tool::Highlight(TextMarkup::Highlight),
                        ToolKey::Underline => Tool::Highlight(TextMarkup::Underline),
                        ToolKey::Strike => Tool::Highlight(TextMarkup::StrikeOut),
                        ToolKey::Squiggly => Tool::Highlight(TextMarkup::Squiggly),
                        ToolKey::Text => Tool::TextBox,
                        ToolKey::Shape => Tool::Shape(self.last_shape),
                        ToolKey::Draw(shape) => Tool::Shape(shape),
                        ToolKey::Redact => Tool::Redact,
                        ToolKey::Area => Tool::Area,
                        _ => unreachable!(),
                    })),
                };
                Some(Task::batch([open, self.update(message)]))
            }
            _ => None,
        }
    }

    pub fn key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        use prev_store::settings::{CircleSize, EraserMode};
        if self.editing_note()
            && key.as_ref() == Key::Named(Named::Enter)
            && modifiers == Modifiers::LOGO
        {
            return Some(self.update(Message::Edit(EditMessage::CommitText)));
        }
        if self.editing_bookmark.is_some() {
            return Some(Task::none());
        }
        if self.tips {
            return self.tips_key(key);
        }
        if let Some(task) = self.customize_key(key, modifiers) {
            return Some(task);
        }
        if self.is_customizing() {
            return Some(Task::none());
        }
        let (has_selected, no_text, is_circle_eraser, eraser_size, view_mode, view_height) = {
            let State::Ready(viewer) = &self.state else {
                return None;
            };
            (
                viewer.edit.selected.is_some(),
                viewer.edit.text.is_none(),
                viewer.edit.tool == super::super::markup::Tool::Eraser
                    && viewer.edit.tools.eraser_mode == EraserMode::Circle,
                viewer.edit.tools.eraser_size,
                viewer.mode,
                viewer.view.height,
            )
        };
        if self.name_popover.is_some() {
            return Some(Task::none());
        }
        if self.blocks_shortcut_input() {
            return None;
        }
        let deletes = matches!(key.as_ref(), Key::Named(Named::Delete | Named::Backspace));
        let page_command = modifiers.logo() && !modifiers.control();
        if deletes
            && page_command
            && !modifiers.alt()
            && !modifiers.shift()
            && self.thumbnail_focus()
        {
            return Some(self.page_action(PageAction::Delete));
        }
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if deletes && !modifiers.shift() && has_selected && no_text {
            return Some(self.update(Message::Edit(EditMessage::Delete)));
        }
        if !modifiers.shift()
            && is_circle_eraser
            && let Key::Character(bracket @ ("[" | "]")) = key.as_ref()
        {
            let next = match (bracket, eraser_size) {
                ("[", CircleSize::Large) | ("]", CircleSize::Small) => CircleSize::Medium,
                ("[", _) => CircleSize::Small,
                _ => CircleSize::Large,
            };
            return Some(self.update(Message::Edit(EditMessage::ToolSetting(
                super::super::viewer::editing::ToolSetting::EraserSize(next),
                false,
            ))));
        }
        if self.image_mode {
            return None;
        }
        let paged = self.slideshow.is_some() || view_mode != ViewMode::Continuous;
        let page_height = view_height * 0.9;
        let scroll = |dx, dy| PdfMessage::ScrollBy { dx, dy };
        let message = match key.as_ref() {
            Key::Named(Named::ArrowDown) if paged && self.slideshow.is_some() => {
                PdfMessage::NextPage
            }
            Key::Named(Named::ArrowUp) if paged && self.slideshow.is_some() => {
                PdfMessage::PreviousPage
            }
            Key::Named(Named::ArrowRight | Named::PageDown) if paged => PdfMessage::NextPage,
            Key::Named(Named::ArrowLeft | Named::PageUp) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::Space) if paged => {
                if modifiers.shift() {
                    PdfMessage::PreviousPage
                } else {
                    PdfMessage::NextPage
                }
            }
            Key::Named(Named::ArrowDown) => scroll(0.0, LINE_SCROLL),
            Key::Named(Named::ArrowUp) => scroll(0.0, -LINE_SCROLL),
            Key::Named(Named::ArrowRight) => scroll(LINE_SCROLL, 0.0),
            Key::Named(Named::ArrowLeft) => scroll(-LINE_SCROLL, 0.0),
            Key::Named(Named::PageDown) => scroll(0.0, page_height),
            Key::Named(Named::PageUp) => scroll(0.0, -page_height),
            Key::Named(Named::Space) => scroll(
                0.0,
                if modifiers.shift() {
                    -page_height
                } else {
                    page_height
                },
            ),
            _ => return None,
        };
        Some(self.viewer_update(message))
    }
}

#[cfg(test)]
mod modal_key_tests;
