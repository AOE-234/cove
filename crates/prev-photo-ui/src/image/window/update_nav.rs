use super::*;

impl ImageWindow {
    pub(super) fn apply_zoom(&mut self, zoom: Zoom) -> Task<Message> {
        if self.split_pointed() {
            return self.zoom_split(zoom);
        }
        if self.marked() {
            if zoom == Zoom::ActualSize {
                return self.markup_zoom_to(1.0).unwrap_or_else(Task::none);
            }
            return self
                .with_markup(|window, _| {
                    window.update(pdf_window::Message::Viewer(PdfMessage::Zoom(zoom)))
                })
                .unwrap_or_else(Task::none);
        }
        match zoom {
            Zoom::In => self.zoom_to(self.zoom() * ZOOM_STEP, None),
            Zoom::Out => self.zoom_to(self.zoom() / ZOOM_STEP, None),
            Zoom::ActualSize => self.zoom_to(1.0, None),
            Zoom::FitPage => {
                self.fit = Fit::Fit;
                self.pending_scroll_to = None;
                self.zoom_anchor = None;
                self.schedule()
            }
            Zoom::FitWidth => self.refit(Fit::Width, None),
            Zoom::To(value) => self.zoom_to(value, None),
            Zoom::By { factor, anchor } => self.zoom_to(self.zoom() * factor, Some(anchor)),
        }
    }

    pub fn view_rect(&self) -> (f32, f32, f32, f32) {
        self.view
    }

    pub fn zoom(&self) -> f32 {
        self.placement().map_or(1.0, |placement| placement.zoom)
    }

    pub(super) fn select(&mut self, index: usize) -> Task<Message> {
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        // A picture moved to Trash keeps its item but has left the window;
        // choosing it again would leave nothing to show.
        if index >= self.items.len()
            || index == self.current
            || self.photo_position_of(index).is_none()
        {
            return Task::none();
        }
        if self.has_unsaved_metadata() {
            return self.save_then_select(index);
        }
        // Hold the outgoing sharp frame across a cold step so rapid flipping
        // never flashes blank before the new photo's first frame arrives.
        if let Some(handle) = self.display_handle()
            && let Some((w, h)) = self.items[self.current].size
        {
            let item = &self.items[self.current];
            let resident = self
                .last_shown
                .as_ref()
                .is_some_and(|(h, _)| h.id() == handle.id())
                || item
                    .fitted
                    .as_ref()
                    .and_then(|f| f.allocation.as_ref())
                    .is_some_and(|a| a.handle().id() == handle.id())
                || item.early.as_ref().is_some_and(|e| e.resident(handle))
                || self.shown().is_some_and(|s| {
                    s.levels
                        .values()
                        .chain(s.full_allocation.iter())
                        .any(|a| a.handle().id() == handle.id())
                });
            let fallback = if resident || crate::memory_budget::size(handle) < 2 * 1024 * 1024 {
                handle
            } else {
                // A second rapid step can overtake the current upload too.
                // This item's own 480px row fits the synchronous upload path.
                item.thumbnail.as_ref().unwrap_or(handle)
            };
            let finer = self.finer() as u32;
            self.last_shown = Some((fallback.clone(), (w / finer, h / finer)));
        }
        self.thumbnail_used
            .insert(index, crate::memory_budget::touch());
        self.prefetch_limited = false;
        self.keep_return_picture();
        let tool = self.step_tool();
        let commit = self.settle_tab();
        // Empty markup pages pin the full photo in memory. Retain all edits
        // (including undo history), typing and exports when stepping away.
        if self.markup().is_some_and(|m| {
            m.window.viewer().is_some()
                && m.window.edits() == 0
                && !m.has_content()
                && m.exporting == 0
        }) {
            self.items[self.current].markup = None;
        }
        self.dismiss_sheets();
        self.pending_export = None;
        // Another picture has its own format, size and backdrop.
        self.export_choice = None;
        self.inspector = None;
        if self.panel != Some(Panel::Inspector) || self.items[index].awaiting_restore {
            self.panel = None;
        }
        // The search field and its highlights belong to the previous photo.
        self.chrome.search = Default::default();
        self.current = index;
        if let Some(shown) = self.shown_mut(index) {
            shown.stepping = true;
        }
        if !self.items[index].visited {
            self.invalidate_stale_neighbor(index);
            self.first_visit = Some(index);
        }
        self.items[index].visited = true;
        // Revalidate prefetched copy against disk in case another app replaced it.
        if let Some(fitted) = &self.items[index].fitted
            && fitted
                .revision
                .as_ref()
                .is_some_and(|rev| !rev.matches(&self.items[index].path))
        {
            self.items[index].fitted = None;
            if matches!(self.items[index].state, ItemState::Waiting) {
                self.items[index].size = None;
            }
        }
        self.fit = Fit::Fit;
        self.pending_scroll_to = None;
        self.zoom_anchor = None;
        let reset_view = self.scroll_canvas_to(0., 0.);
        if let Some(pane) = &mut self.split_pane {
            *pane = SplitImagePane::new(pane.view.2, pane.view.3);
        }
        let frames = self.restart_animation();
        // Sidebar entries share one height, so scrolling proportionally keeps
        // the current one fully in view.
        let fraction =
            self.photo_position() as f32 / (self.order.len().saturating_sub(1)).max(1) as f32;
        let follow = operation::snap_to(
            self.sidebar_id.clone(),
            scrollable::RelativeOffset {
                x: 0.0,
                y: fraction,
            },
        );
        Task::batch([
            commit,
            self.carry_tool(tool),
            reset_view,
            self.load_next(),
            self.schedule(),
            follow,
            self.refresh_inspector(),
            frames,
        ])
    }

    /// A typed description or keywords live only in the Inspector, which goes
    /// with the photo. Stay until they are in the file.
    fn save_then_select(&mut self, index: usize) -> Task<Message> {
        let task = self.update(Message::SaveMetadata);
        // With nothing being written, it cannot be: typing stays, and so does
        // the photo it belongs to.
        if self.metadata_running == 0 {
            self.notice.get_or_insert_with(|| {
                "Cove can’t save this photo’s description or keywords. Copy or undo them before moving to another photo.".into()
            });
            return task;
        }
        self.select_after_save = Some((index, false));
        task
    }

    /// Export opens for this photo alone, so only once it is the one that
    /// shows, however often a description still being typed puts that off.
    pub(super) fn select_to_export(&mut self, index: usize) -> Task<Message> {
        let select = self.select(index);
        if self.current == index {
            return Task::batch([select, self.export()]);
        }
        if let Some((next, export)) = &mut self.select_after_save {
            *export = *next == index;
        }
        select
    }

    pub(super) fn restart_animation(&mut self) -> Task<Message> {
        self.frame = 0;
        self.chrome.playing = None;
        self.next_frame = self
            .shown()
            .filter(|shown| shown.image.frames.len() > 1)
            .map(|shown| Instant::now() + shown.image.frames[0].1);
        self.upload_frames()
    }

    /// Uploads the frames from the one showing to FRAMES_AHEAD after it,
    /// and lets go of the others.
    fn upload_frames(&mut self) -> Task<Message> {
        let (index, frame) = (self.current, self.frame);
        let load = self.items[index].load;
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let count = shown.image.frames.len();
        if count < 2 {
            return Task::none();
        }
        let wanted: Vec<usize> = (0..=FRAMES_AHEAD.min(count - 1))
            .map(|ahead| (frame + ahead) % count)
            .collect();
        shown
            .frame_allocations
            .retain(|number, _| wanted.contains(number));
        let tasks: Vec<Task<Message>> = wanted
            .into_iter()
            .filter(|number| {
                !shown.frame_allocations.contains_key(number)
                    && shown.frames_pending.insert(*number)
            })
            .map(|number| {
                let handle = shown.image.frames[number].0.clone();
                allocate(handle, move |allocation| {
                    Message::FrameAllocated(index, load, number, allocation)
                })
            })
            .collect();
        Task::batch(tasks)
    }

    pub(super) fn canvas_event(&mut self, event: CanvasEvent) -> Task<Message> {
        match event {
            CanvasEvent::ViewChanged {
                x,
                y,
                width,
                height,
            } => {
                if let Some((from, to)) = self.pending_scroll_to {
                    let resized = (width, height) != (self.view.2, self.view.3);
                    if !resized {
                        let at_target = (x - to.0).abs() <= 1.5 && (y - to.1).abs() <= 1.5;
                        let at_old = (x - from.0).abs() <= 1.5 && (y - from.1).abs() <= 1.5;
                        if at_target {
                            self.pending_scroll_to = None;
                        } else if at_old
                            && ((from.0 - to.0).abs() > 1.5 || (from.1 - to.1).abs() > 1.5)
                        {
                            return Task::none();
                        } else {
                            self.pending_scroll_to = None;
                            self.zoom_anchor = None;
                        }
                    } else {
                        self.pending_scroll_to = None;
                        self.zoom_anchor = None;
                    }
                } else if (x - self.view.0).abs() > 0.5
                    || (y - self.view.1).abs() > 0.5
                    || (width, height) != (self.view.2, self.view.3)
                {
                    self.zoom_anchor = None;
                }
                self.view = (x, y, width, height);
                self.schedule()
            }
            CanvasEvent::ZoomBy { factor, anchor } => {
                self.zoom_to(self.zoom() * factor, Some(anchor))
            }
            CanvasEvent::Selection(selection) => {
                self.selection = selection;
                Task::none()
            }
            CanvasEvent::Tick(now) => {
                let Some(shown) = self.shown() else {
                    return Task::none();
                };
                let frames = shown.image.frames.len();
                if frames < 2 {
                    return Task::none();
                }
                let next = (self.frame + 1) % frames;
                // A frame not yet on the GPU would draw as nothing; keep the
                // one showing until it is.
                if !shown.frame_allocations.contains_key(&next) {
                    return self.upload_frames();
                }
                let delay = shown.image.frames[next].1;
                self.frame = next;
                let due = self.next_frame.map_or(now, |due| due + delay);
                // Skip ahead rather than race if we fell behind.
                self.next_frame = Some(if due < now { now + delay } else { due });
                self.upload_frames()
            }
        }
    }

    /// Zooms keeping the image point under `anchor` (view coordinates, the
    /// view centre by default) in place.
    pub(super) fn zoom_to(&mut self, zoom: f32, anchor: Option<(f32, f32)>) -> Task<Message> {
        self.refit(
            Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM)),
            anchor,
        )
    }

    /// Changes the fit as `zoom_to` does, keeping the point under `anchor`.
    pub(super) fn refit(&mut self, fit: Fit, anchor: Option<(f32, f32)>) -> Task<Message> {
        let Some(before) = self.placement() else {
            return Task::none();
        };
        let pointer_zoom = anchor.is_some();
        let anchor_pt = anchor.unwrap_or((self.view.2 / 2.0, self.view.3 / 2.0));
        let locked = self.zoom_anchor.filter(|(prev, _)| {
            pointer_zoom && (prev.0 - anchor_pt.0).hypot(prev.1 - anchor_pt.1) <= 2.5
        });
        let fraction = view::zoom_fraction(
            &before,
            self.view,
            anchor_pt,
            locked.map(|(_, point)| point),
        );
        self.zoom_anchor = anchor.map(|at| (at, fraction));
        let from_origin = self
            .pending_scroll_to
            .map_or((self.view.0, self.view.1), |(from, _)| from);
        self.fit = fit;
        let Some(after) = self.placement() else {
            return Task::none();
        };
        let (x, y) = view::fraction_to_content(&after, fraction);
        let target_x = (x - anchor_pt.0).clamp(0.0, (after.content.0 - self.view.2).max(0.0));
        let target_y = (y - anchor_pt.1).clamp(0.0, (after.content.1 - self.view.3).max(0.0));
        self.pending_scroll_to = pointer_zoom.then_some((from_origin, (target_x, target_y)));
        Task::batch([self.scroll_canvas_to(target_x, target_y), self.schedule()])
    }

    fn scroll_canvas_to(&mut self, x: f32, y: f32) -> Task<Message> {
        self.view.0 = x;
        self.view.1 = y;
        operation::scroll_to(
            self.canvas_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(x),
                y: Some(y),
            },
        )
    }

    /// The zoom and the point of the image in the middle of the view, as
    /// fractions of its size, unless the image is fitted to the window.
    pub(super) fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        if self.fit == Fit::Fit {
            return None;
        }
        let placement = self.placement()?;
        let fraction = view::image_fraction(
            &placement,
            self.view.0 + self.view.2 / 2.0,
            self.view.1 + self.view.3 / 2.0,
        );
        Some((placement.zoom, fraction))
    }

    /// Shows the image at `zoom` with the point at `fraction` of its size in
    /// the middle of the view, or fitted to the window without one.
    pub(super) fn show_centered(&mut self, center: Option<(f32, (f32, f32))>) -> Task<Message> {
        let Some((zoom, fraction)) = center else {
            self.fit = Fit::Fit;
            self.pending_scroll_to = None;
            self.zoom_anchor = None;
            return self.schedule();
        };
        self.fit = Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        self.center_photo(fraction)
    }

    pub(super) fn center_photo(&mut self, fraction: (f32, f32)) -> Task<Message> {
        let Some(placement) = self.placement() else {
            return self.schedule();
        };
        let (x, y) = view::fraction_to_content(&placement, fraction);
        let x = (x - self.view.2 / 2.0).clamp(0.0, (placement.content.0 - self.view.2).max(0.0));
        let y = (y - self.view.3 / 2.0).clamp(0.0, (placement.content.1 - self.view.3).max(0.0));
        Task::batch([self.scroll_canvas_to(x, y), self.schedule()])
    }
}
