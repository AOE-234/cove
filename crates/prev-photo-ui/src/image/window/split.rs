use super::*;

impl ImageWindow {
    pub fn position_reference(&mut self, action: ui::reading::split::Reference) -> Task<Message> {
        let Some(orientation) = self
            .shell
            .position_reference(action, self.split_pane.is_some())
        else {
            return Task::none();
        };
        self.open_split_view(orientation)
    }

    pub(super) fn open_split_view(
        &mut self,
        orientation: prev_store::settings::SplitOrientation,
    ) -> Task<Message> {
        self.chrome.context = None;
        self.split_orientation = orientation;
        if self.split_pane.is_none() {
            let w = match orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    (self.view.2 * self.reading.pane.other().share(self.split_ratio)).max(160.0)
                }
                prev_store::settings::SplitOrientation::Horizontal => self.view.2.max(160.0),
            };
            let h = match orientation {
                prev_store::settings::SplitOrientation::Vertical => self.view.3.max(160.0),
                prev_store::settings::SplitOrientation::Horizontal => {
                    (self.view.3 * self.reading.pane.other().share(self.split_ratio)).max(160.0)
                }
            };
            let mut pane = SplitImagePane::new(w, h);
            if self.reading.locks.zoom {
                pane.fit = Fit::Zoom(self.zoom());
            }
            self.split_pane = Some(pane);
        }
        self.schedule()
    }

    pub(super) fn toggle_split_view(&mut self) -> Task<Message> {
        self.chrome.context = None;
        if self.split_pane.is_some() {
            self.split_pane = None;
            self.reading.linked = Default::default();
            self.reading.pane = Default::default();
            self.split_drag_start = None;
            return self.schedule();
        }
        self.open_split_view(self.split_orientation)
    }

    pub(super) fn split_canvas_event(&mut self, event: CanvasEvent) -> Task<Message> {
        let Some(pane) = self.split_pane.as_mut() else {
            return Task::none();
        };
        match event {
            CanvasEvent::ViewChanged {
                x,
                y,
                width,
                height,
            } => {
                pane.view = (x, y, width, height);
                self.schedule()
            }
            CanvasEvent::ZoomBy { factor, anchor } => self.zoom_split(Zoom::By { factor, anchor }),
            CanvasEvent::Pan { dx, dy } => operation::scroll_by(
                pane.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            ),
            CanvasEvent::Selection(_) | CanvasEvent::Tick(_) => Task::none(),
        }
    }

    /// Whether zooming means the second view of this photo.
    pub(super) fn split_pointed(&self) -> bool {
        self.split_pane.is_some()
            && self.split_controls.pointed.page() == Some(self.reading.pane.other())
    }

    pub(super) fn zoom_split(&mut self, zoom: Zoom) -> Task<Message> {
        let (Some(before), Some(pane)) = (self.split_placement(), self.split_pane.as_mut()) else {
            return Task::none();
        };
        let to = |zoom: f32| Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        let middle = (pane.view.2 / 2., pane.view.3 / 2.);
        let (fit, anchor) = match zoom {
            Zoom::In => (to(before.zoom * ZOOM_STEP), middle),
            Zoom::Out => (to(before.zoom / ZOOM_STEP), middle),
            Zoom::ActualSize => (to(1.), middle),
            Zoom::To(zoom) => (to(zoom), middle),
            Zoom::By { factor, anchor } => (to(before.zoom * factor), anchor),
            Zoom::FitPage => (Fit::Fit, middle),
            Zoom::FitWidth => (Fit::Width, middle),
        };
        let fraction = view::zoom_fraction(&before, pane.view, anchor, None);
        pane.fit = fit;
        let (Some(after), Some(pane)) = (self.split_placement(), self.split_pane.as_mut()) else {
            return Task::none();
        };
        let (x, y) = view::fraction_to_content(&after, fraction);
        let within = |at: f32, content: f32, shown: f32| at.clamp(0., (content - shown).max(0.));
        pane.view.0 = within(x - anchor.0, after.content.0, pane.view.2);
        pane.view.1 = within(y - anchor.1, after.content.1, pane.view.3);
        let scroll = operation::scroll_to(
            pane.scroll_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(pane.view.0),
                y: Some(pane.view.1),
            },
        );
        Task::batch([scroll, self.schedule()])
    }

    pub fn sync_reading(&mut self) {
        for item in &mut self.items {
            if let Some(markup) = &mut item.markup {
                markup.window.reading = self.shell.reading;
                markup.window.reading.split_options = false;
                markup.window.sync_locks();
            }
        }
    }

    pub(super) fn reading_control(
        &mut self,
        control: crate::ui::reading::controls::Control,
    ) -> Task<Message> {
        let before = self.reading.locks;
        let task = self.shell.apply_reading(control);
        if !before.zoom && self.reading.locks.zoom {
            self.fit = Fit::Zoom(self.zoom());
            let split = self.split_placement();
            if let (Some(pane), Some(split)) = (&mut self.split_pane, split) {
                pane.fit = Fit::Zoom(split.zoom);
            }
        }
        if self.reading.locks != before {
            self.sync_reading();
        }
        task.map(Message::Reading)
    }
}

impl ImageWindow {
    pub fn zoom_state(&self) -> reading::shell::ZoomState {
        let (fit, zoom) = if self.split_pointed()
            && let Some(pane) = &self.split_pane
        {
            (pane.fit, self.split_placement().map_or(1., |p| p.zoom))
        } else if let Some(markup) = self.markup()
            && let Some(viewer) = markup.window.viewer()
        {
            let mut state = markup.window.zoom_state(viewer);
            let scale = prev_pdf::engine::zoom_to_scale(viewer.layout.zoom) / markup.scale;
            state.percent = (scale * 100.).round() as u32;
            state.locked = self.reading.locks.zoom;
            return state;
        } else {
            (self.fit, self.zoom())
        };
        reading::shell::ZoomState {
            locked: self.reading.locks.zoom,
            selected: match fit {
                Fit::Width => Some(Action::FitWidth),
                Fit::Fit => Some(Action::ZoomToFit),
                Fit::Zoom(1.) => Some(Action::ActualSize),
                _ => None,
            },
            percent: (zoom * 100.).round() as u32,
            text_size: None,
        }
    }

    pub(super) fn bar_zoom(&self) -> reading::shell::ZoomState {
        self.peer_zoom.get().unwrap_or_else(|| self.zoom_state())
    }

    pub fn picture_id(&self) -> u64 {
        self.items[self.current].load
    }
}
