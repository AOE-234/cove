use super::*;

impl Prev {
    pub(super) fn on_reading_bar_pressed(&mut self, id: DocId) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        if self
            .windows
            .get(&window)
            .is_some_and(|w| w.integrated_reading_bar() && !w.fullscreen)
            && self.pdf_mut(id).is_some_and(|pdf| !pdf.is_customizing())
        {
            with_live_title_bar(window, |handle| {
                prev::title_bar_macos::reading_bar_pressed(handle);
                Message::Nothing
            })
        } else {
            Task::none()
        }
    }

    pub(super) fn on_customize_toolbar(&mut self, id: DocId) -> Task<Message> {
        self.for_each_pdf_mut(|tab_id, pdf| {
            if tab_id != id {
                let _ = pdf.update(pdf_window::Message::Customize(pdf_window::Customize::Done));
            }
        });
        self.with_pdf(id, |pdf| {
            pdf.update(pdf_window::Message::Customize(pdf_window::Customize::Open))
        })
    }

    pub(super) fn on_reading_bar_changed(
        &mut self,
        layout: pdf_window::ReadingBarLayout,
    ) -> Task<Message> {
        self.settings.reading_bar = layout.to_settings();
        self.save_settings_if_writable();
        self.for_each_pdf_mut(|_, pdf| pdf.set_reading_bar_layout(layout.clone()));
        Task::none()
    }

    pub(super) fn on_full_screen_bar_changed(
        &mut self,
        layout: pdf_window::FullScreenBarLayout,
    ) -> Task<Message> {
        self.settings.reading_bar_full_screen = layout.to_settings();
        self.save_settings_if_writable();
        self.for_each_pdf_mut(|_, pdf| pdf.set_full_screen_bar_layout(layout.clone()));
        Task::none()
    }

    pub(super) fn on_assistant_mode_selected(
        &mut self,
        mode: settings::AssistantMode,
    ) -> Task<Message> {
        let previous = self.settings.assistant_mode;
        self.settings.assistant_mode = mode;
        self.save_settings();
        if self.settings_error.is_some() {
            self.settings.assistant_mode = previous;
            return Task::none();
        }
        if self.settings.uses_assistant_panel() {
            self.assistant_tab_shown()
        } else {
            let open: Vec<_> = self
                .windows
                .values()
                .flat_map(|window| &window.tabs)
                .filter_map(|tab| {
                    tab.assistant
                        .as_ref()
                        .is_some_and(|p| p.open)
                        .then_some(tab.id)
                })
                .collect();
            Task::batch(open.into_iter().map(|id| self.toggle_assistant(id)))
        }
    }

    pub(super) fn on_show_share_menu(&mut self, id: DocId) -> Task<Message> {
        let surface = self.locate(id).and_then(|(window, _)| {
            let window = &self.windows[&window];
            (!window.settings_open && window.active_tab().id == id)
                .then_some(window.surface)
                .flatten()
        });
        if let Some(surface) = surface
            && let Some(pdf) = self.pdf_mut(id)
            && pdf.share_available()
        {
            pdf.dismiss_overflow();
            let bar = pdf.top_bar_height();
            prev::menu_macos::present_share_menu(surface, Some(bar));
        }
        Task::none()
    }

    pub(super) fn on_sidebar_context(
        &mut self,
        id: DocId,
        target: pdf_window::ContextTarget,
        at: iced::Point,
    ) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        let origin = &self.windows[&window];
        if origin.settings_open || origin.active_tab().id != id {
            return Task::none();
        }
        self.with_pdf(id, |pdf| pdf.sidebar_context(target, at))
    }

    pub(super) fn on_pdf_context(
        &mut self,
        id: DocId,
        context: pdf_window::Message,
    ) -> Task<Message> {
        // Only the shown tab of a window without Settings over it.
        if !self.locate(id).is_some_and(|(window, _)| {
            let origin = &self.windows[&window];
            !origin.settings_open && origin.active_tab().id == id
        }) {
            return Task::none();
        }
        let destination = prev::ask::Destination::from_settings(&self.settings);
        self.with_pdf(id, |pdf| match context {
            pdf_window::Message::ContextPageReady(click) => pdf.resume_context(*click, destination),
            pdf_window::Message::ContextMenu { x, y } => pdf.context_menu(x, y, destination),
            pdf_window::Message::SplitImageContext { x, y } => {
                pdf.split_image_context(x, y, destination)
            }
            _ => Task::none(),
        })
    }

    pub(super) fn on_link_scrolling(&mut self, doc: DocId) -> Task<Message> {
        if let Some((id, _)) = self.locate(doc)
            && !self.quit_in_progress()
            && self.pdf_mut(doc).is_some_and(|pdf| {
                pdf.reading.split_options
                    || pdf.reading.open_panel() == Some(prev::ui::reading::controls::Panel::Split)
            })
        {
            self.windows.get_mut(&id).unwrap().toggle_pair_link(doc);
        }
        Task::none()
    }

    pub(super) fn on_markup_bar_changed(&mut self, layout: settings::MarkupBar) -> Task<Message> {
        self.settings.markup_bar = (layout != Default::default()).then(|| layout.clone());
        self.save_settings_if_writable();
        self.for_each_pdf_mut(|_, pdf| pdf.set_markup_layout(layout.clone()));
        Task::none()
    }

    pub(super) fn on_pdf_message(
        &mut self,
        id: DocId,
        message: pdf_window::Message,
    ) -> Task<Message> {
        self.title_press = matches!(message, pdf_window::Message::DragDocumentTitle).then_some(id);
        if matches!(
            message,
            pdf_window::Message::SearchReturn { .. }
                | pdf_window::Message::DismissSearchInput
                | pdf_window::Message::Viewer(prev::pdf::viewer::PdfMessage::SearchChanged(_))
        ) && !self.document_keyboard_available(id)
        {
            return Task::none();
        }
        if self.system_terminating
            && matches!(
                message,
                pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel)
            )
        {
            self.stop_closing(id);
        }
        let new_split_orientation = match &message {
            pdf_window::Message::SetSplitOrientation(o)
            | pdf_window::Message::ToggleSplitOrientation(o) => Some(*o),
            _ => None,
        };
        let before = matches!(
            &message,
            pdf_window::Message::Viewer(
                prev::pdf::viewer::PdfMessage::UserViewChanged(_)
                    | prev::pdf::viewer::PdfMessage::ScrollBy { .. }
                    | prev::pdf::viewer::PdfMessage::Pan { .. }
            )
        )
        .then(|| self.linked_y(id))
        .flatten();
        let task = self.with_pdf(id, |pdf| pdf.update(message));
        if let Some(before) = before {
            return Task::batch([task, self.follow_scroll(id, before)]);
        }
        if let Some(orientation) = new_split_orientation {
            self.save_and_broadcast_split_orientation(orientation);
        }
        task
    }

    pub(super) fn on_image_renamed(
        &mut self,
        id: DocId,
        message: image_window::Message,
        index: usize,
    ) -> Task<Message> {
        // The active photo can change during a move. Let the image
        // reader validate its load ticket and compare that same slot.
        let before = self
            .images_mut(id)
            .and_then(|v| v.item_path(index))
            .map(Path::to_owned);
        let task = self.with_images(id, |images| images.update(message));
        if let Some(old) = before
            && let Some(new) = self.images_mut(id).and_then(|v| v.item_path(index))
            && new != old
        {
            let new = new.to_owned();
            return Task::batch([task, self.renamed_recent(id, &old, new)]);
        }
        task
    }

    pub(super) fn on_image_message(
        &mut self,
        id: DocId,
        message: image_window::Message,
    ) -> Task<Message> {
        self.title_press = matches!(message, image_window::Message::DragTitle).then_some(id);
        if let image_window::Message::FilmstripEdit(index, _) = &message
            && let Some(path) = self
                .images_mut(id)
                .and_then(|im| im.item_path(*index))
                .map(Path::to_owned)
        {
            self.join_photo_if_open(id, &path);
        }
        if matches!(
            message,
            image_window::Message::Close(
                image_window::CloseChoice::Cancel | image_window::CloseChoice::Export
            )
        ) && let Some(Scope::Window(window)) = self.close_prompts.remove(&id)
            && let Some(window) = self.windows.get_mut(&window)
        {
            window.confirmed_photo_closes.clear();
        }
        if self.system_terminating
            && matches!(
                message,
                image_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel)
                    | image_window::Message::Close(image_window::CloseChoice::Cancel)
            )
        {
            self.stop_closing(id);
        }
        let new_split_orientation = match &message {
            image_window::Message::SetSplitOrientation(o)
            | image_window::Message::ToggleSplitOrientation(o) => Some(*o),
            _ => None,
        };
        let laser_pref_change = matches!(
            &message,
            image_window::Message::Laser(event) if is_laser_pref_event(event)
        );
        let task = self.with_images(id, |images| images.update(message));
        if let Some(orientation) = new_split_orientation {
            self.save_and_broadcast_split_orientation(orientation);
        }
        if laser_pref_change
            && let Some(laser) = self.images_mut(id).map(|images| {
                (
                    images.laser.color,
                    images.laser.tail,
                    images.laser.gravity,
                    images.laser.duration,
                    images.laser.size,
                )
            })
        {
            self.save_and_broadcast_laser_prefs(laser.0, laser.1, laser.2, laser.3, laser.4);
        }
        task
    }

    pub(super) fn on_markdown_renamed(
        &mut self,
        id: DocId,
        from: PathBuf,
        result: prev_pdf::worker::RenameMove,
    ) -> Task<Message> {
        let moved = match &result {
            prev_pdf::worker::RenameMove::Moved { path, .. } => Some(path.clone()),
            _ => None,
        };
        let task = self.update_markdown(id, |md| {
            md.update(markdown::Message::Renamed(from.clone(), result))
        });
        let refresh = moved.map_or_else(Task::none, |new| self.renamed_recent(id, &from, new));
        Task::batch([task, refresh])
    }

    pub(super) fn on_markdown_message(
        &mut self,
        id: DocId,
        message: markdown::Message,
    ) -> Task<Message> {
        self.title_press = matches!(message, markdown::Message::DragTitle).then_some(id);
        if matches!(
            message,
            markdown::Message::SearchReturn { .. } | markdown::Message::SearchChanged(_)
        ) && !self.document_keyboard_available(id)
        {
            return Task::none();
        }
        if matches!(
            message,
            markdown::Message::LeaveDecision(markdown::LeaveChoice::Cancel)
        ) {
            if let Some(Scope::Window(window)) = self.close_prompts.remove(&id)
                && let Some(window) = self.windows.get_mut(&window)
            {
                window.confirmed_photo_closes.clear();
            }
            if self.system_terminating {
                self.stop_closing(id);
            }
        }
        let new_split_orientation = match &message {
            markdown::Message::SetSplitOrientation(o)
            | markdown::Message::ToggleSplitOrientation(o) => Some(*o),
            _ => None,
        };
        let laser_pref_change = matches!(
            &message,
            markdown::Message::Laser(event) if is_laser_pref_event(event)
        );
        let task = self.update_markdown(id, |document| document.update(message));
        if let Some(orientation) = new_split_orientation {
            self.save_and_broadcast_split_orientation(orientation);
        }
        if laser_pref_change
            && let Some(laser) = self.markdown_mut(id).map(|doc| {
                (
                    doc.laser.color,
                    doc.laser.tail,
                    doc.laser.gravity,
                    doc.laser.duration,
                    doc.laser.size,
                )
            })
        {
            self.save_and_broadcast_laser_prefs(laser.0, laser.1, laser.2, laser.3, laser.4);
        }
        let Some(document) = self.markdown_mut(id) else {
            return task;
        };
        let outline_change = document.take_outline_change();
        let drag_started = document.take_drag_started();
        let path = document.path().to_path_buf();
        let mut paths = Vec::new();
        let mut close_confirmed = false;
        for effect in document.take_effects() {
            match effect {
                markdown::Effect::OpenPath(p) => paths.push(p),
                markdown::Effect::CloseConfirmed => close_confirmed = true,
            }
        }
        let place_save = if let Some(open) = outline_change {
            self.schedule_place(
                id,
                prev_store::places::Place {
                    page: 0,
                    x: 0.0,
                    y: 0.0,
                    zoom: 1.0,
                    fit: None,
                    layout: prev_store::places::Layout::Continuous,
                    sidebar: open.then_some(prev_store::places::SavedSidebar::Outline),
                    sidebar_only: true,
                },
            )
        } else {
            Task::none()
        };
        if drag_started {
            self.drag_origin = Some(id);
            self.drag_whole = self.title_press.take() == Some(id);
        }
        if let Some(tab) = self.tab_mut(id)
            && let Content::Document(document) = &mut tab.content
            && document.path != path
        {
            document.path = path;
        }
        let opened = self.locate(id).map_or_else(Task::none, |(window, _)| {
            self.open_from(paths, OpenFrom::Window(window))
        });
        let closing = if close_confirmed {
            match self.close_prompts.remove(&id) {
                Some(Scope::Quit) => self.begin_quit(),
                Some(Scope::Window(window)) => self.begin_close(window, Some(id)),
                _ => self.begin_tab_close(id, true),
            }
        } else {
            Task::none()
        };
        Task::batch([task, place_save, opened, closing])
    }
}

fn is_laser_pref_event(event: &prev::pdf::window::laser::Event) -> bool {
    matches!(
        event,
        prev::pdf::window::laser::Event::SetColor(_)
            | prev::pdf::window::laser::Event::SetTail(_)
            | prev::pdf::window::laser::Event::SetGravity(_)
            | prev::pdf::window::laser::Event::SetDuration(_)
            | prev::pdf::window::laser::Event::SetSize(_)
    )
}
