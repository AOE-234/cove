use super::*;

impl PdfWindow {
    /// `x`, `y` in the window as a point in document space, when over the
    /// page canvas.
    pub(super) fn document_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let bounds = self.canvas_bounds.get();
        bounds
            .contains(iced::Point::new(x, y))
            .then_some((viewer.view.x + x - bounds.x, viewer.view.y + y - bounds.y))
    }

    /// Where among the pages a drop at window height `y` on the thumbnails
    /// goes.
    pub(in crate::pdf::window) fn thumbnail_gap_for(&self, y: f32) -> Option<usize> {
        let bounds = self.effective_thumbnails_bounds();
        self.drop_gap((y - bounds.y).clamp(0., bounds.height) + self.thumbnails_view.0)
    }

    pub(super) fn thumbnail_gap(&self, y: f32) -> Option<usize> {
        if self.thumb_drag_y.is_some_and(|last| (last - y).abs() <= 4.)
            && let Some(gap) = self.sidebar_drop_gap()
        {
            return Some(gap);
        }
        self.thumbnail_gap_for(y)
    }

    pub(in crate::pdf::window) fn clear_thumbnail_hover(&mut self) {
        self.drop_hover = None;
        self.thumb_drag_y = None;
        self.thumb_rows = None;
        self.thumb_scroll_target = None;
        self.thumb_scroll_hold = None;
    }

    /// The thumbnails viewport bounds, or an immediate estimate on the first
    /// frame after auto-opening the Pages sidebar during a drag.
    pub(in crate::pdf::window) fn effective_thumbnails_bounds(&self) -> iced::Rectangle {
        let probed = self.thumbnails_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let canvas = self.canvas_bounds.get();
        let top = if canvas.y > 0.0 {
            canvas.y + 38.0
        } else {
            92.0
        };
        let height = (canvas.height - 38.0).max(200.0);
        iced::Rectangle::new(
            iced::Point::new(0.0, top),
            iced::Size::new(self.sidebar_width.value.max(180.0), height),
        )
    }

    /// Whether `x`, `y` in the window is over the page canvas.
    pub fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.document_point(x, y).is_some()
    }

    /// The bounds are shared by the drop overlay and its hit testing.
    pub fn drop_area(&self) -> iced::Rectangle {
        self.canvas_bounds.get()
    }

    /// Something is dragged over the window at `x`, `y`, or has left it
    /// (`None`): over the thumbnails, a line shows where it would go; over
    /// the PDF canvas with files, the Two-Card Drop Overlay appears.
    pub fn drag_over(&mut self, at: Option<(f32, f32)>) {
        let _ = self.drag_over_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count: crate::dnd::dragging_file_count(),
                is_single_image: false,
            },
        );
    }

    /// Drag-hover update carrying per-surface payload info (file count and
    /// whether the drag is a single raster image). Returns an optional scroll
    /// task when hovering near the top/bottom edge of the Pages thumbnails.
    pub fn drag_over_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
    ) -> Task<Message> {
        self.drag_over_file(
            at,
            info,
            None,
            crate::dnd::sidebar_shortcut(self.modifiers),
            None,
        )
    }

    pub fn drag_over_file(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
        split_left: Option<iced::Rectangle>,
        control: bool,
        page_count: Option<usize>,
    ) -> Task<Message> {
        let Some((x, y)) = at else {
            self.clear_thumbnail_hover();
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            self.open_drop_card_bounds.set(iced::Rectangle::default());
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return Task::none();
        };
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            self.clear_thumbnail_hover();
            self.canvas_drop_hover = None;
            return Task::none();
        }
        // With split targets up, reserve only the corner above Split Left
        // for revealing Pages. An open sidebar keeps its own gap targets.
        let left_edge_min_y = self.canvas_bounds.get().y.max(54.0);
        if self.sidebar != Some(super::super::Sidebar::Thumbnails)
            && (0.0..=PAGES_REVEAL_WIDTH).contains(&x)
            && y >= left_edge_min_y
            && split_left.is_none_or(|rail| y < rail.y)
            && self.drop_cards.is_none_or(|cards| cards.add)
            && !(self.markup_bar && info.is_single_image)
        {
            self.drag_prev_sidebar.get_or_insert(self.sidebar);
            // The previous scrollable left its measured bounds behind
            // when the rail was closed. It will be rebuilt at the top.
            self.thumbnails_bounds.set(iced::Rectangle::default());
            self.thumbnails_view = (0., 0.);
            self.sidebar = Some(super::super::Sidebar::Thumbnails);
        }
        if self.drops_on_pages(x, y) && self.drop_cards.is_none_or(|cards| cards.add) {
            self.index_drag_rows();
            self.drop_hover = self.thumbnail_gap_for(y);
            self.canvas_drop_hover = None;
            self.drop_fade_in = None;
            self.drop_leaving = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            self.open_drop_card_bounds.set(iced::Rectangle::default());
            return self.track_thumbnail_edge(y);
        }
        self.clear_thumbnail_hover();
        self.update_canvas_drop_hover_with_info(Some((x, y)), info, control, page_count);
        Task::none()
    }

    pub(in crate::pdf::window) fn track_thumbnail_edge(&mut self, y: f32) -> Task<Message> {
        let previous = self.thumb_drag_y.replace(y);
        // Mouse events set the speed. The frame timer alone advances
        // it, so a moving pointer never scrolls faster than a still one.
        let speed = self.thumb_drag_scroll_delta(y, 0.);
        let old = previous.map_or(0., |pos| self.thumb_drag_scroll_delta(pos, 0.));
        if speed == 0. {
            self.thumb_scroll_target = None;
            self.thumb_scroll_hold = None;
        } else if self.thumb_scroll_hold.is_none() || old * speed <= 0. {
            self.thumb_scroll_target = None;
            self.thumb_scroll_hold = None;
            return self.auto_scroll_thumbnails_for_drag(y, Instant::now());
        }
        Task::none()
    }

    /// Velocity-proportional scroll step (in logical pt per 16 ms tick) when
    /// hovering inside the top or bottom edge band of the thumbnails list.
    pub(super) fn thumb_drag_scroll_delta(&self, y: f32, held: f32) -> f32 {
        let bounds = self.effective_thumbnails_bounds();
        let zone = THUMB_DRAG_SCROLL_ZONE.min(bounds.height * 0.25).max(1.);
        let top_edge = bounds.y + zone;
        let bottom_edge = bounds.y + bounds.height - zone;
        let step = |depth: f32| {
            let t = depth.clamp(0.0, 1.0).powf(1.4);
            // Ease in at the outer edge. Pulling back toward the middle
            // restores fine control even after a long hold.
            let u = (held / THUMB_DRAG_RAMP_SECONDS).clamp(0., 1.);
            let ramp = u * u * (3. - 2. * u);
            THUMB_DRAG_SCROLL_MIN_STEP
                + (THUMB_DRAG_SCROLL_INITIAL_STEP - THUMB_DRAG_SCROLL_MIN_STEP) * t
                + (THUMB_DRAG_SCROLL_MAX_STEP - THUMB_DRAG_SCROLL_INITIAL_STEP) * ramp * t * t
        };
        if y < top_edge {
            -step((top_edge - y) / zone)
        } else if y > bottom_edge {
            step((y - bottom_edge) / zone)
        } else {
            0.0
        }
    }

    pub(super) fn thumbnail_scroll_limit(&self) -> f32 {
        let height = self.effective_thumbnails_bounds().height;
        self.viewer().map_or(0., |viewer| {
            (self.gap_top(viewer.page_count()) + 3. - height).max(0.)
        })
    }

    pub fn wants_thumb_drag_scroll(&self) -> bool {
        let Some(y) = self.thumb_drag_y.filter(|_| {
            self.sidebar == Some(super::super::Sidebar::Thumbnails)
                && (self.reordering_thumbnails() || self.drop_hover.is_some())
        }) else {
            return false;
        };
        let velocity = self.thumb_drag_scroll_delta(y, 0.);
        let base = self.thumb_scroll_target.unwrap_or(self.thumbnails_view.0);
        velocity < 0. && base > 0. || velocity > 0. && base < self.thumbnail_scroll_limit()
    }

    pub fn tick_thumb_drag_scroll(&mut self) -> Task<Message> {
        if let Some(y) = self.thumb_drag_y.filter(|_| self.wants_thumb_drag_scroll()) {
            return self.auto_scroll_thumbnails_for_drag(y, Instant::now());
        }
        Task::none()
    }

    /// Integrate the elapsed time, bounding a late frame. Only an actual
    /// scroll report changes the offset used by the line and the release.
    pub(super) fn auto_scroll_thumbnails_for_drag(
        &mut self,
        y: f32,
        now: Instant,
    ) -> Task<Message> {
        let (start, elapsed) = match &self.thumb_scroll_hold {
            Some(hold) => (
                hold.start,
                now.saturating_duration_since(hold.last)
                    .as_secs_f32()
                    .clamp(0.001, 0.024),
            ),
            None => (now, THUMB_DRAG_STEP_SECONDS),
        };
        self.thumb_scroll_hold = Some(EdgeHold { start, last: now });
        let held = now.saturating_duration_since(start).as_secs_f32();
        let delta = self.thumb_drag_scroll_delta(y, held) * (elapsed / THUMB_DRAG_STEP_SECONDS);
        let base = self.thumb_scroll_target.unwrap_or(self.thumbnails_view.0);
        let next = (base + delta).clamp(0., self.thumbnail_scroll_limit());
        if next == base {
            return Task::none();
        }
        self.thumb_scroll_target = Some(next);
        iced::widget::operation::scroll_to(
            self.thumbnails_id.clone(),
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(next),
            },
        )
    }

    /// Tells an image's markup whether the pointer is over the image
    /// window's sidebar.
    pub fn set_pointer_over_outer_sidebar(&mut self, over: bool) {
        self.pointer_over_sidebar = over.then_some(0);
    }

    /// Whether an image annotation is being moved by its body.
    pub(in crate::pdf::window) fn moving_image(&self) -> bool {
        self.viewer()
            .is_some_and(|viewer| viewer.moving_image().is_some())
    }

    /// An image annotation moved over the sidebar shows the line where it
    /// would go; let go there, it becomes a page (or, in an image's markup,
    /// an image of the window) instead of moving on its page. Shift, or
    /// Command on macOS, moves it there. `None` leaves the message to the
    /// viewer. The page canvas does not see where the pointer is outside
    /// it, so the sidebar tracks that.
    pub(in crate::pdf::window) fn image_to_panel(
        &mut self,
        message: &PdfMessage,
    ) -> Option<Task<Message>> {
        if !matches!(message, PdfMessage::Release { .. }) || !self.moving_image() {
            return None;
        }
        self.drop_hover = None;
        let gap = self.pointer_over_sidebar?;
        let moving = self.modifiers.shift() || self.modifiers.logo();
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let (page, annotation) = viewer
            .moving_image()
            .map(|(page, annotation)| (page, annotation.clone()))?;
        viewer.cancel_move();
        let render = viewer.render_annotation(page, &annotation);
        let id = annotation.id;
        Some(Task::perform(render, move |result| {
            Message::AnnotationRendered(result, gap, page, id.clone(), moving)
        }))
    }

    pub(in crate::pdf::window) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        page: usize,
        id: String,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let added = if self.image_mode {
            self.effects.push(super::super::Effect::ToSidebar(image));
            Task::none()
        } else {
            self.insert_images_at(vec![image], Some(gap))
        };
        if !moving {
            return added;
        }
        let Some(viewer) = self.viewer_mut() else {
            return added;
        };
        if viewer.annotation(page, &id).is_none() {
            return added;
        }
        let removed = viewer.remove_annotation(page, &id);
        Task::batch([added, self.viewer_task(removed)])
    }

    pub(in crate::pdf::window) fn dropped_image(
        &mut self,
        image: Option<Bitmap>,
        at: Option<(f32, f32)>,
    ) -> Task<Message> {
        match image {
            Some(image) => self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                Arc::new(image),
                at,
            ))),
            None => {
                self.notice = Some(crate::fl!("drag-image-unsupported"));
                Task::none()
            }
        }
    }

    /// Starts dragging selected text or an area out of the document.
    pub(in crate::pdf::window) fn drag_out(&mut self, out: Outgoing) -> Task<Message> {
        match out {
            Outgoing::Text(text) => {
                self.start_drag(drag::text_data(&text), None, false);
                Task::none()
            }
            Outgoing::Area(page, rect) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                match viewer.render_area(page, rect) {
                    Some(render) => Task::perform(render, Message::AreaDragReady),
                    None => Task::none(),
                }
            }
        }
    }

    pub(in crate::pdf::window) fn area_drag_ready(
        &mut self,
        result: Result<Bitmap, String>,
    ) -> Task<Message> {
        let bitmap = match result {
            Ok(bitmap) => bitmap,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-area-failed", error = error));
                return Task::none();
            }
        };
        let Some(png) = drag::png(&bitmap) else {
            return Task::none();
        };
        let icon = drag::icon(bitmap.width, bitmap.height, &bitmap.pixels);
        self.start_drag(vec![("image/png".to_owned(), png)], icon, false);
        Task::none()
    }

    pub(in crate::pdf::window) fn page_drag_name(
        &self,
        viewer: &PdfViewer,
        pages: &[usize],
    ) -> String {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::fl!("drag-file-pages"));
        let labels: Vec<String> = pages.iter().map(|page| viewer.page_label(*page)).collect();
        let name = match labels.as_slice() {
            [one] => crate::fl!("drag-file-one-page", name = stem, page = one.as_str()),
            [first, .., last] if pages.windows(2).all(|pair| pair[0] + 1 == pair[1]) => crate::fl!(
                "drag-file-page-range",
                name = stem,
                first = first.as_str(),
                last = last.as_str()
            ),
            [_, _, ..] if labels.len() <= 4 => {
                crate::fl!(
                    "drag-file-page-list",
                    name = stem,
                    labels = labels.join(", ")
                )
            }
            [_, _, ..] => crate::fl!("drag-file-page-count", name = stem, count = labels.len()),
            [] => stem,
        };
        let name = name.replace(['\u{2068}', '\u{2069}'], "");
        format!("{name}.pdf")
    }

    /// The pages dragged out of the window are ready to go, as a PDF.
    pub fn pages_drag_ready(
        &mut self,
        pages: Vec<usize>,
        result: Result<PagesDragFile, String>,
        _theme: &iced::Theme,
    ) -> Task<Message> {
        let PagesDragFile { path, bytes, order } = match result {
            Ok(file) => file,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-pages-failed", error = error));
                return Task::none();
            }
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let data = vec![
            (crate::paste::PAGES_TYPE.to_owned(), bytes.clone()),
            (crate::dnd::URI_LIST_MIME.to_owned(), drag::uri_list(&path)),
            ("application/pdf".to_owned(), bytes),
        ];
        let icon = pages.first().and_then(|&page| {
            let size = viewer.info.page_sizes.get(page)?;
            let previews: Vec<_> = pages
                .iter()
                .take(3)
                .map(|page| viewer.previews.get(page))
                .collect();
            Some(drag::page_icon(
                &previews,
                pages.len(),
                viewer.page_label(page),
                size.width / size.height.max(1.),
                _theme,
            ))
        });
        if self.start_drag(data, icon, true) {
            *self.outgoing_pages.borrow_mut() = Some(OutgoingPages {
                pages,
                order,
                handled: false,
            });
        }
        Task::none()
    }

    pub(in crate::pdf::window) fn start_drag(
        &mut self,
        data: Vec<(String, Vec<u8>)>,
        icon: Option<drag::Icon>,
        allow_move: bool,
    ) -> bool {
        let started = drag::start(data, icon, allow_move);
        if started {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("drag-start-failed"));
        }
        started
    }

    /// Whether this window started the drag under way; the app tells it
    /// how the drag ended.
    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    pub fn outgoing_page_count(&self) -> Option<usize> {
        self.outgoing_pages
            .borrow()
            .as_ref()
            .map(|outgoing| outgoing.pages.len())
    }

    /// Prevents `drag_ended` from deleting the dragged pages when a
    /// destination window refused the drop.
    pub fn cancel_outgoing_move(&mut self) {
        if let Some(outgoing) = self.outgoing_pages.borrow_mut().as_mut() {
            outgoing.handled = true;
        }
    }

    /// Records pages currently being dragged out of this window, for headless
    /// drag-and-drop tests where AppKit does not run the drag session.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_outgoing_pages(&mut self, pages: Vec<usize>) {
        let order = PageOrder::of(self.viewer().expect("only an open document drags pages"));
        *self.outgoing_pages.borrow_mut() = Some(OutgoingPages {
            pages,
            order,
            handled: false,
        });
    }

    /// A drag this window started ended. Pages moved to another window or
    /// app are removed here.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        let Some(outgoing) = self.outgoing_pages.take() else {
            return Task::none();
        };
        if action != Some(Action::Move) || outgoing.handled {
            return Task::none();
        }
        if self.page_commands_wait() || !self.viewer().is_some_and(|v| outgoing.order.still_in(v)) {
            self.notice = Some(PAGES_KEPT.into());
            return Task::none();
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &mut self.state else {
            return commit;
        };
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        Task::batch([commit, self.viewer_task(task)])
    }
}
