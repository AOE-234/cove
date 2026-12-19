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
        let Some((w, h)) = self
            .items
            .get(self.current)
            .and_then(|item| item.size)
            .or_else(|| self.last_shown.as_ref().map(|(_, s)| *s))
        else {
            return Task::none();
        };
        let size = (w as f32, h as f32);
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
            CanvasEvent::ZoomBy { factor, anchor } => {
                let current_zoom = pane.placement(size).zoom;
                let next_zoom = (current_zoom * factor).clamp(view::MIN_ZOOM, view::MAX_ZOOM);
                let old_place = view::place(size, current_zoom, (pane.view.2, pane.view.3));
                let new_place = view::place(size, next_zoom, (pane.view.2, pane.view.3));
                let frac = view::image_fraction(
                    &old_place,
                    pane.view.0 + anchor.0,
                    pane.view.1 + anchor.1,
                );
                pane.fit = Fit::Zoom(next_zoom);
                let content_pt = view::fraction_to_content(&new_place, frac);
                let max_x = (new_place.content.0 - pane.view.2).max(0.0);
                let max_y = (new_place.content.1 - pane.view.3).max(0.0);
                let target_x = (content_pt.0 - anchor.0).clamp(0.0, max_x);
                let target_y = (content_pt.1 - anchor.1).clamp(0.0, max_y);
                pane.view.0 = target_x;
                pane.view.1 = target_y;
                let scroll = operation::scroll_to(
                    pane.scroll_id.clone(),
                    scrollable::AbsoluteOffset {
                        x: Some(target_x),
                        y: Some(target_y),
                    },
                );
                Task::batch([scroll, self.schedule()])
            }
            CanvasEvent::Pan { dx, dy } => operation::scroll_by(
                pane.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            ),
            CanvasEvent::Selection(_) | CanvasEvent::Tick(_) => Task::none(),
        }
    }

    pub fn sync_reading(&mut self) {
        for item in &mut self.items {
            if let Some(markup) = &mut item.markup {
                markup.window.reading = self.shell.reading;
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
            if let Some(pane) = self.split_pane.as_mut()
                && let Some((w, h)) = self.items[self.current].size
            {
                let viewport = if pane.fit == Fit::Fit {
                    ((pane.view.2 - 48.).max(1.), (pane.view.3 - 48.).max(1.))
                } else {
                    (pane.view.2, pane.view.3)
                };
                pane.fit = Fit::Zoom(view::resolve_zoom(pane.fit, (w as f32, h as f32), viewport));
            }
        }
        if self.reading.locks != before {
            self.sync_reading();
        }
        task.map(Message::Reading)
    }
}
