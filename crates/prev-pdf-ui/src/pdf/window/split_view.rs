use super::*;

impl PdfWindow {
    pub fn split_view_active(&self) -> bool {
        self.split_viewer.is_some()
    }

    pub fn set_width_margins(
        &mut self,
        margins: prev_store::settings::WidthMargins,
    ) -> Task<Message> {
        if self.image_mode || self.width_margins == margins {
            return Task::none();
        }
        self.width_margins = margins;
        let change = |viewer: &mut PdfViewer| {
            if viewer.placement == Placement::Centered {
                return None;
            }
            viewer.placement = Placement::reading(margins);
            Some(PdfMessage::Zoom(match viewer.fit {
                Fit::Width => Zoom::FitWidth,
                Fit::Page => Zoom::FitPage,
                Fit::Zoom(z) => Zoom::To(z),
            }))
        };
        let main = self.viewer_mut().and_then(change);
        let split = self.split_viewer.as_deref_mut().and_then(change);
        self.past_zoom_lock(|window| {
            Task::batch([
                main.map_or_else(Task::none, |msg| window.viewer_update(msg)),
                split.map_or_else(Task::none, |msg| window.split_viewer_update(msg)),
            ])
        })
    }

    pub fn position_reference(&mut self, action: ui::reading::split::Reference) -> Task<Message> {
        let Some(orientation) = self
            .shell
            .position_reference(action, self.split_viewer.is_some())
        else {
            return Task::none();
        };
        self.open_split_view(orientation)
    }

    pub(super) fn open_split_view(
        &mut self,
        orientation: prev_store::settings::SplitOrientation,
    ) -> Task<Message> {
        if self.image_mode || self.slideshow.is_some() {
            return Task::none();
        }
        self.close_tool_menu();
        self.split_orientation = orientation;
        self.carry_place();
        if let Some(split) = self.split_viewer.as_mut() {
            split.carry_place();
            // The real panes report their measured size after layout.
            // Adding their old heights or widths guesses the wrong zoom.
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let mut split = PdfViewer::new(
            viewer.handle.clone(),
            viewer.info.clone(),
            viewer.render_pool(),
        );
        split.init_paper_mode(viewer.paper_mode());
        split.enhancements = viewer.enhancements.clone();
        split.placement = Placement::reading(self.width_margins);
        split.read_only = true;
        split.live_text_enabled = self.live_text_enabled;
        split.set_tab_active(self.tab_active);
        split.device_scale = self.device_scale;
        let restore = split.start_reference(viewer);
        split.set_locks(self.reading.locks);
        self.split_viewer = Some(Box::new(split));
        restore.map(Message::SplitViewer)
    }

    /// One paper choice per PDF, including its optional second view.
    pub(super) fn set_paper(&mut self, mode: super::super::PaperMode) -> Task<Message> {
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        if viewer.paper_mode() == mode {
            return Task::none();
        }
        let main = viewer.set_paper_mode(mode).map(Message::Viewer);
        let split = self.split_viewer.as_mut().map_or_else(Task::none, |split| {
            split.set_paper_mode(mode).map(Message::SplitViewer)
        });
        let (offset, height) = self.thumbnails_view;
        Task::batch([main, split, self.thumbnails_for(offset, height)])
    }

    pub(super) fn toggle_split_view(&mut self) -> Task<Message> {
        if self.image_mode || self.slideshow.is_some() {
            return Task::none();
        }
        self.close_tool_menu();
        if self.split_viewer.is_some() {
            self.carry_place();
            self.split_viewer = None;
            // Its picture is no longer on screen.
            if self.sharpen.as_ref().is_some_and(|open| open.split) {
                self.close_overflow();
            }
            self.reading.linked = Default::default();
            self.reading.pane = Default::default();
            self.split_drag_start = None;
            return Task::none();
        }
        self.open_split_view(self.split_orientation)
    }

    fn pointed_reference(&self) -> Option<&PdfViewer> {
        self.split_viewer
            .as_deref()
            .filter(|_| self.split_controls.pointed.page() == Some(self.reading.pane.other()))
    }

    pub fn zoom_state(&self, viewer: &PdfViewer) -> ui::reading::shell::ZoomState {
        let viewer = self.pointed_reference().unwrap_or(viewer);
        ui::reading::shell::ZoomState {
            locked: self.reading.locks.zoom,
            selected: match viewer.fit {
                Fit::Width => Some(Action::FitWidth),
                Fit::Page => Some(Action::ZoomToFit),
                Fit::Zoom(1.) => Some(Action::ActualSize),
                _ => None,
            },
            percent: (viewer.layout.zoom * 100.).round() as u32,
            text_size: None,
        }
    }

    pub(super) fn bar_zoom(&self, viewer: &PdfViewer) -> ui::reading::shell::ZoomState {
        self.peer_zoom
            .get()
            .unwrap_or_else(|| self.zoom_state(viewer))
    }

    /// Zooms the page the reader points at, either view of a split document.
    pub(super) fn zoom_pointed(&mut self, zoom: Zoom) -> Task<Message> {
        let second = self.pointed_reference().is_some();
        let zoom = PdfMessage::Zoom(zoom);
        if second {
            self.split_viewer_update(zoom)
        } else {
            self.viewer_update(zoom)
        }
    }

    pub(super) fn split_viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        self.route_input(message, Self::split_viewer_update_allowed)
    }

    fn split_viewer_update_allowed(&mut self, message: PdfMessage) -> Task<Message> {
        if self.split_viewer.is_none() || matches!(message, PdfMessage::Editing(_)) {
            return Task::none();
        }
        let left = if matches!(message, PdfMessage::Press { .. }) {
            self.copy_from_split = true;
            self.choose_nothing();
            self.viewer_update(PdfMessage::Editing(EditMessage::CommitField))
        } else {
            Task::none()
        };
        let Some(split) = self.split_viewer.as_mut() else {
            return left;
        };
        let task = split.update(message).map(Message::SplitViewer);
        let requests = split.take_requests();
        let performed: Vec<Task<Message>> = requests
            .into_iter()
            .map(|req| self.perform_split_request(req))
            .collect();
        Task::batch([left, task].into_iter().chain(performed))
    }

    pub(super) fn perform_split_request(&mut self, request: Request) -> Task<Message> {
        match request {
            Request::ScrollTo { x, y } => operation::scroll_to(
                self.split_canvas_id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(x),
                    y: Some(y),
                },
            ),
            Request::OpenUri(uri) => Task::perform(portal::open_uri(uri), Message::OpenUriFinished),
            // The second pane is read-only, but a change it reported would
            // still have to be saved.
            Request::Notice(_) | Request::RedactionsApplied(_) | Request::Changed => {
                self.perform_request(request)
            }
            _ => Task::none(),
        }
    }

    pub(super) fn sync_split_viewer(&mut self) -> Task<Message> {
        match (&self.state, &mut self.split_viewer) {
            (State::Ready(viewer), Some(split)) if self.live_reload_pending.is_none() => split
                .sync_external_mutation(viewer)
                .map(Message::SplitViewer),
            _ => Task::none(),
        }
    }
}
