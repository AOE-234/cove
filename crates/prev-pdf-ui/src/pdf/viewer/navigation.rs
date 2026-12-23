use super::*;

impl PdfViewer {
    /// Runs a relayout while keeping the point at the top-left of the view
    /// (or the page start in single page modes) in place.
    pub(super) fn keep_position(&mut self, keep_left: bool) {
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        // A fit chosen by the reader fits the page in view in the new
        // space, as choosing it again there would.
        if self.fit_page.is_some() {
            self.fit_page = Some(self.current);
        }
        let in_top_margin = self.view.y < self.layout.top_margin();
        let anchor = self.layout.hit_nearest(self.view.x, self.view.y);
        self.relayout(self.current);
        if let Some((page, point)) = anchor {
            // Continuous and two-page views scroll through every page, so
            // they keep the point; a single page shows from its top.
            if self.mode != ViewMode::SinglePage {
                if let Some((x, y)) = self.layout.to_document(page, point) {
                    // hit_nearest clamps to paper. Keep the gutters at the edges.
                    self.scroll_to(
                        if keep_left { 0.0 } else { x },
                        if in_top_margin { self.view.y } else { y },
                    );
                }
            } else {
                self.scroll_to(0.0, 0.0);
            }
        }
    }

    /// Zooms to `zoom` with the point of the first page at `fraction` of
    /// its size in the middle of the view.
    pub(super) fn center_on(&mut self, zoom: f32, fraction: (f32, f32)) {
        let Some(size) = self.info.page_sizes.first().copied() else {
            return;
        };
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        self.fit = Fit::Zoom(zoom);
        self.relayout(self.current);
        let point = Point::new(fraction.0 * size.width, fraction.1 * size.height);
        if let Some((x, y)) = self.layout.to_document(0, point) {
            self.scroll_to(x - self.view.width / 2.0, y - self.view.height / 2.0);
        }
    }

    /// The zoom, and the point of the first page in the middle of the view
    /// as fractions of its size, when the zoom is not a fit.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        if !matches!(self.fit, Fit::Zoom(_)) {
            return None;
        }
        let size = self.info.page_sizes.first()?;
        let (page, point) = self.layout.hit_nearest(
            self.view.x + self.view.width / 2.0,
            self.view.y + self.view.height / 2.0,
        )?;
        (page == 0).then(|| {
            (
                self.layout.zoom,
                (
                    point.x / size.width.max(1.0),
                    point.y / size.height.max(1.0),
                ),
            )
        })
    }

    /// How far to scroll for one step while a drag has the pointer at `x`,
    /// `y`: nothing inside the view, more the farther past its edge.
    pub(super) fn edge_velocity(&self, x: f32, y: f32) -> (f32, f32) {
        let axis = |position: f32, start: f32, length: f32| {
            let (low, high) = (start + EDGE_ZONE, start + length - EDGE_ZONE);
            if position < low {
                -((low - position) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else if position > high {
                ((position - high) * EDGE_SPEED).min(EDGE_STEP_MAX)
            } else {
                0.0
            }
        };
        self.locks.filter(
            axis(x, self.view.x, self.view.width),
            axis(y, self.view.y, self.view.height),
        )
    }

    /// Starts scrolling when a drag has the pointer at the view's edge.
    pub(super) fn start_edge_scroll(&mut self) -> Task<PdfMessage> {
        let Some((x, y)) = self.edge else {
            return Task::none();
        };
        if self.edge_ticking.is_some() || self.edge_velocity(x, y) == (0.0, 0.0) {
            return Task::none();
        }
        self.edge_ticking = Some(Instant::now());
        Task::perform(crate::bg::delay(EDGE_TICK), |()| PdfMessage::EdgeScroll)
    }

    /// One step of scrolling at the edge: the view moves, and the drag
    /// with it, as if the pointer had moved over the page by as much.
    pub(super) fn edge_scroll(&mut self) -> Task<PdfMessage> {
        let steps = self.edge_ticking.take().map_or(1.0, |since| {
            (since.elapsed().as_secs_f32() / EDGE_TICK.as_secs_f32()).clamp(1.0, 4.0)
        });
        let Some((x, y)) = self.edge.filter(|_| self.edge_scrolls()) else {
            self.edge = None;
            return Task::none();
        };
        let (dx, dy) = self.edge_velocity(x, y);
        let before = (self.view.x, self.view.y);
        self.scroll_by(dx * steps, dy * steps);
        let (moved_x, moved_y) = (self.view.x - before.0, self.view.y - before.1);
        if moved_x == 0.0 && moved_y == 0.0 {
            return Task::none();
        }
        let point = (x + moved_x, y + moved_y);
        self.edge = Some(point);
        self.drag(point.0, point.1);
        Task::batch([
            self.schedule(),
            self.request_draft(),
            self.start_edge_scroll(),
        ])
    }

    pub(super) fn clamped_view(&self, x: f32, y: f32) -> Area {
        Area {
            x: x.clamp(0.0, (self.layout.content.width - self.view.width).max(0.0)),
            y: y.clamp(
                0.0,
                (self.layout.content.height - self.view.height).max(0.0),
            ),
            ..self.view
        }
    }

    /// Scrolls to `x`, `y` in the layout as it is, after centring the
    /// pages for the rows the view will reach there.
    pub(super) fn scroll_to(&mut self, x: f32, y: f32) {
        let top = self.clamped_view(self.view.x, y).y;
        let shown = self.layout.shown(&Area {
            y: top,
            ..self.view
        });
        let moved = self.layout.centre_across(Some(shown));
        self.across_scroll = None;
        self.view = self.clamped_view(x + moved, y);
        self.requests.push(Request::ScrollTo {
            x: self.view.x,
            y: self.view.y,
        });
    }

    pub(super) fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll_to(self.view.x + dx, self.view.y + dy);
    }

    /// The counter itself retains an explicit destination until a real
    /// scroll or a relayout that leaves too little of the page visible.
    pub(super) fn settle_page(&mut self, cause: PageChangeCause, previous: Area) {
        let view = self.clamped_view(self.view.x, self.view.y).drawn();
        let previous = previous.drawn();
        if let Some(page) = self.pinned_page {
            let scrolled = view != previous && matches!(cause, PageChangeCause::Neither);
            let visible = self
                .layout
                .page_area(page)
                .is_some_and(|area| area.intersects(&view));
            if visible
                && (!scrolled
                    || self.layout.current_page(&previous) == self.layout.current_page(&view))
            {
                self.current = page;
                return;
            }
            self.pinned_page = None;
            if let Some(best) = self.layout.current_page(&view) {
                self.current = best;
            }
        }
        if self.mode == ViewMode::SinglePage {
            return;
        }
        if !self.selected_pages.is_empty() {
            // An explicit jump owns its landing. Re-evaluate the selection
            // when the reader actually moves, including keyboard and edge scrolls.
            let stayed = view == previous || matches!(cause, PageChangeCause::Navigated(_));
            let selected_in_view = self
                .layout
                .page_area(self.current)
                .is_some_and(|area| area.intersects(&view));
            if stayed && (self.selected_pages.len() > 1 || selected_in_view) {
                return;
            }
            let Some(&page) = self.layout.visible_pages(&view).first() else {
                return;
            };
            if self.selected_pages.contains(&page) {
                self.current = page;
                return;
            }
            self.clear_page_selection();
        }
        let preferred = match cause {
            PageChangeCause::Navigated(page) => Some(page),
            PageChangeCause::Relaid(previous_page) => previous_page,
            PageChangeCause::Neither if view == previous => Some(self.current),
            PageChangeCause::Neither => None,
        };
        let meaningful = |page| {
            self.layout
                .page_area(page)
                .is_some_and(|area| area.meaningfully_visible(&view))
        };
        if let Some(page) = preferred
            .filter(|&page| meaningful(page))
            .or_else(|| self.layout.current_page(&view))
        {
            self.current = page;
        }
        debug_assert!(
            meaningful(self.current)
                || self
                    .layout
                    .current_page(&view)
                    .is_none_or(|best| best == self.current)
        );
    }

    pub(in crate::pdf) fn clear_page_selection(&mut self) {
        self.selected_pages.clear();
        self.result_highlights.clear();
    }

    pub(in crate::pdf) fn selection_cleared(&mut self) {
        self.settle_page(PageChangeCause::Relaid(Some(self.current)), self.view);
    }

    /// Single pages and spreads retain the installed assistant's ranking.
    pub fn assistant_page(&self) -> usize {
        if self.mode == ViewMode::Continuous {
            self.current
        } else {
            self.layout
                .visible_pages(&self.view)
                .first()
                .copied()
                .unwrap_or(self.current)
        }
    }

    fn navigate_to(&mut self, page: usize) {
        self.search.cancel_pending_jump();
        self.pinned_page = None;
        self.page_cause = PageChangeCause::Navigated(page);
        self.current = page;
    }

    pub(super) fn zoom(&mut self, zoom: Zoom) -> Task<PdfMessage> {
        self.wheel_zoom_queued.set(false);
        self.page_cause = PageChangeCause::Relaid(Some(self.current));
        self.scrolled_at = None;
        let previous = scale_key(self.render_scale());
        let timer = if matches!(zoom, Zoom::By { .. }) {
            let rested = match self.zooming {
                Some((_, rested)) => rested,
                None => previous,
            };
            // A pinch supersedes both the old scroll direction and every
            // speculative tile queued for that scroll. Cancel before layout.
            for key in self.ahead_in_flight.drain() {
                if let Some(ticket) = self.tiles_in_flight.remove(&key) {
                    ticket.cancel();
                }
            }
            self.zooming = Some((Instant::now(), rested));
            self.zoom_timer(ZOOM_STILL)
        } else {
            self.zooming = None;
            self.zoom_anchor = None;
            Task::none()
        };
        let center = (self.view.width / 2.0, self.view.height / 2.0);
        let pointer_zoom = matches!(zoom, Zoom::By { .. });
        if !pointer_zoom {
            self.moved(PageMove::Stepped);
        }
        let (fit, anchor) = match zoom {
            Zoom::In => (Fit::Zoom(self.layout.zoom * ZOOM_STEP), center),
            Zoom::Out => (Fit::Zoom(self.layout.zoom / ZOOM_STEP), center),
            Zoom::ActualSize => (Fit::Zoom(1.0), center),
            Zoom::FitWidth => (Fit::Width, center),
            Zoom::FitPage => (Fit::Page, center),
            Zoom::By { factor, anchor } => (Fit::Zoom(self.layout.zoom * factor), anchor),
            Zoom::To(zoom) => (Fit::Zoom(zoom), center),
        };
        let held = self.zoom_anchor.take().filter(|&(prev_anchor, page, _)| {
            pointer_zoom
                && (prev_anchor.0 - anchor.0).hypot(prev_anchor.1 - anchor.1) <= 2.5
                && page < self.page_count()
        });
        let before = match held {
            Some((_, page, point)) => Some((page, point)),
            None => self
                .layout
                .anchor_nearest(self.view.x + anchor.0, self.view.y + anchor.1),
        };
        let fitted = (self.fits_across(), self.fits_down());
        let zoomed_from = self.layout.zoom;
        let from_origin = self
            .pending_scroll_to
            .map_or((self.view.x, self.view.y), |(from, _)| from);
        self.fit = fit;
        // Fit Width and Fit Page fit the page in view: the one
        // the page number names, across the middle of the reading space.
        if matches!(fit, Fit::Width | Fit::Page) {
            self.fit_page = Some(self.current);
        }
        self.relayout(self.current);
        if let Some((page, point)) = before {
            let point = self.past_fitting(page, point, anchor, fitted, zoomed_from);
            if let Some((x, y)) = self.layout.to_document(page, point) {
                let wanted = (x - anchor.0, y - anchor.1);
                self.scroll_to(wanted.0, wanted.1);
                if pointer_zoom {
                    self.pending_scroll_to = Some((from_origin, (self.view.x, self.view.y)));
                    let point = self.still_under(page, point, anchor, wanted);
                    self.zoom_anchor = Some((anchor, page, point));
                }
            }
        }
        if !pointer_zoom {
            self.trim_zoom_levels(previous);
        }
        Task::batch([self.schedule(), timer])
    }

    /// Whether the pages fit across the view, so they sit centred in it.
    pub(super) fn fits_across(&self) -> bool {
        self.layout.content.width <= self.view.width + FITS_SLACK
    }

    /// Whether the pages fit down the view, so it cannot scroll down.
    pub(super) fn fits_down(&self) -> bool {
        self.layout.content.height <= self.view.height + FITS_SLACK
    }

    /// Pages that fit across the view stay centred as they zoom,
    /// and follow the pointer only once they no longer fit. A step that
    /// takes them from fitting to not fitting therefore zooms around the
    /// point that was under the pointer at the zoom where they just filled
    /// the view, as if the step had been split there. So the page leaves the
    /// centre with no jump, and wherever the steps of a pinch fall, it ends
    /// in the same place. The same holds down the view, for pages short
    /// enough to fit it.
    ///
    /// Across, what counts is the rows the view reaches down to
    /// after the step, as only they set how wide the pages' column is. So
    /// in a book of narrow pages with a few wide ones, the narrow pages stay
    /// centred until they fill the view themselves. If the step brings into
    /// view a page that was already too wide at the zoom before it, as
    /// zooming out can, the view centres it over the pages that fitted, as
    /// scrolling to it does. This centres the pages' column for that view.
    fn past_fitting(
        &mut self,
        page: usize,
        mut point: Point,
        anchor: (f32, f32),
        fitted: (bool, bool),
        zoomed_from: f32,
    ) -> Point {
        let viewport = size_of(&self.view);
        let filling = |viewer: &Self, zoom: f32, shown: Option<std::ops::Range<usize>>| {
            let mut layout = layout::layout_for(
                viewer.placement,
                viewer.mode,
                &viewer.info.page_sizes,
                viewer.current,
                zoom,
                viewport,
            );
            layout.centre_across(shown);
            layout
                .page_area(page)
                .map(|area| (area, layout::points_to_pixels(zoom)))
        };
        // While pages fit, the view sits at the start of that axis.
        if fitted.1
            && !self.fits_down()
            && let Some(zoom) = layout::fits_down_until(
                self.placement,
                self.mode,
                &self.info.page_sizes,
                self.current,
                viewport,
            )
            && let Some((area, scale)) = filling(self, zoom, None)
        {
            point.y = (anchor.1 - area.y) / scale;
        }
        // Down first: where the view lands down the pages decides which
        // rows it shows, and so how wide their column is.
        let Some((_, y)) = self.layout.to_document(page, point) else {
            return point;
        };
        let top = self.clamped_view(self.view.x, y - anchor.1).y;
        let shown = Some(self.layout.shown(&Area {
            y: top,
            ..self.view
        }));
        self.layout.centre_across(shown.clone());
        if fitted.0
            && !self.fits_across()
            && let Some(zoom) = layout::fits_across_until(
                self.placement,
                self.mode,
                &self.info.page_sizes,
                self.current,
                viewport.width,
                shown.clone(),
            )
        {
            if zoomed_from <= zoom * 1.001 {
                if let Some((area, scale)) = filling(self, zoom, shown) {
                    point.x = (anchor.0 - area.x) / scale;
                }
            } else if let Some(area) = self.layout.page_area(page) {
                let middle = (self.layout.content.width - self.view.width) / 2.0;
                let scale = layout::points_to_pixels(self.layout.zoom);
                point.x = (middle + anchor.0 - area.x) / scale;
            }
        }
        point
    }

    /// The point of `page` the next step of a pinch zooms around: `point`,
    /// unless the view could not scroll to keep it under the pointer, as
    /// when the pages fit or the view is at an edge. Then it is the point
    /// that is under the pointer now, so the pinch goes on from where the
    /// page is rather than catching up with a point the pointer left.
    fn still_under(
        &self,
        page: usize,
        point: Point,
        anchor: (f32, f32),
        wanted: (f32, f32),
    ) -> Point {
        let Some(area) = self.layout.page_area(page) else {
            return point;
        };
        let scale = layout::points_to_pixels(self.layout.zoom);
        let under = |view: f32, anchor: f32, start: f32, held: f32, wanted: f32| {
            if (view - wanted).abs() > FITS_SLACK {
                (view + anchor - start) / scale
            } else {
                held
            }
        };
        Point::new(
            under(self.view.x, anchor.0, area.x, point.x, wanted.0),
            under(self.view.y, anchor.1, area.y, point.y, wanted.1),
        )
    }

    /// Sends [`PdfMessage::ZoomStill`] after `wait`, unless one is already
    /// on its way.
    fn zoom_timer(&mut self, wait: Duration) -> Task<PdfMessage> {
        if self.zoom_timer {
            return Task::none();
        }
        self.zoom_timer = true;
        Task::perform(crate::bg::delay(wait), |()| PdfMessage::ZoomStill)
    }

    /// Resume speculative work after the last zoom tick.
    pub(super) fn zoom_still(&mut self) -> Task<PdfMessage> {
        self.zoom_timer = false;
        let Some((moved, rested)) = self.zooming else {
            return Task::none();
        };
        let still = moved.elapsed();
        if still < ZOOM_STILL {
            return self.zoom_timer(ZOOM_STILL - still);
        }
        self.zooming = None;
        self.zoom_anchor = None;
        self.trim_zoom_levels(rested);
        self.schedule()
    }

    fn trim_zoom_levels(&mut self, rested: u32) {
        let scale = scale_key(self.render_scale());
        // Keep the widest coverage across successive zooms, and the previous
        // view under the new tiles until they arrive.
        let base = self.tiles.keys().map(|k| k.scale).min();
        let visible = self.layout.visible_pages(&self.view);
        let mut freed = 0;
        self.tiles.retain(|key, (_, bytes, _)| {
            let keep = key.scale == scale
                || Some(key.scale) == base
                || (key.scale == rested && visible.contains(&key.page));
            if !keep {
                freed += *bytes;
            }
            keep
        });
        self.tile_bytes -= freed;
    }

    pub(super) fn go_to(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if self.mode != ViewMode::Continuous {
            self.relayout(self.current);
        }
        let mut point = point.unwrap_or_default();
        if self.placement != layout::Placement::Centered {
            // A link to the bottom edge must leave its own page visible.
            let last = self.info.page_sizes[page].height
                - 1.0 / layout::points_to_pixels(self.layout.zoom);
            point.y = point.y.min(last.max(0.0));
        }
        if let Some((x, y)) = self.layout.to_document(page, point) {
            // Across, only as far as needed to show the target: an outline
            // entry's left edge leaves a page already in view where it is.
            let in_view = x >= self.view.x && x <= self.view.x + self.view.width;
            let x = if point.x > 0.0 && !in_view {
                x - layout::MARGIN
            } else {
                self.view.x
            };
            // Keep the outer margin above the first row, but land directly on
            // later pages so a jump never shows or targets the preceding sheet.
            let first_row = page == 0
                || self.mode == ViewMode::SinglePage
                || (self.mode == ViewMode::TwoPages && page == 1);
            self.scroll_to(
                x,
                if first_row {
                    y - self.layout.top_margin()
                } else {
                    y
                },
            );
        }
        self.schedule()
    }

    pub(super) fn show(&mut self, page: usize, point: Point, fit: Option<Fit>) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if let Some(fit) = fit.filter(|_| !self.locks.zoom) {
            self.fit = fit;
            if matches!(fit, Fit::Width | Fit::Page) {
                self.fit_page = Some(page);
            }
        }
        self.relayout(page);
        if let Some((x, y)) = self.layout.to_document(page, point) {
            self.scroll_to(x - self.view.width / 2.0, y - self.view.height / 2.0);
        }
        self.schedule()
    }

    /// Scrolls `rect` of `page` into view when it is not.
    pub(super) fn reveal(&mut self, page: usize, rect: Rect) {
        if self.mode != ViewMode::Continuous && self.current != page {
            self.current = page;
            self.relayout(self.current);
        }
        self.pinned_page = None;
        let corner = |x, y| self.layout.to_document(page, Point::new(x, y));
        let (Some(top_left), Some(bottom_right)) =
            (corner(rect.x0, rect.y0), corner(rect.x1, rect.y1))
        else {
            return;
        };
        if self.mode == ViewMode::Continuous && self.selected_pages.is_empty() {
            self.page_cause = PageChangeCause::Navigated(page);
        }
        let visible = self.view.contains(top_left.0, top_left.1)
            && self.view.contains(bottom_right.0, bottom_right.1);
        if !visible {
            self.moved(PageMove::Stepped);
            let middle = (
                (top_left.0 + bottom_right.0) / 2.0,
                (top_left.1 + bottom_right.1) / 2.0,
            );
            self.scroll_to(
                middle.0 - self.view.width / 2.0,
                middle.1 - self.view.height / 2.0,
            );
        }
    }

    /// Peeks at where the link at a document-space point goes, if it goes
    /// to a page of this document.
    pub(super) fn start_peek(&mut self, x: f32, y: f32) -> Task<PdfMessage> {
        let Some(LinkTarget::Page { index, point }) = self.link_at(x, y) else {
            return Task::none();
        };
        if index >= self.page_count() {
            return Task::none();
        }
        self.peeks += 1;
        self.peek = Some(Peek {
            page: index,
            point,
            anchor: (x, y),
            size: (0.0, 0.0),
            image: None,
            generation: self.peeks,
        });
        match self.displays.get(&index).cloned() {
            Some(display) => self.render_peek(&display),
            None => self.ensure_display(index),
        }
    }

    /// Renders the peek's slice, sharp at the screen's scale.
    pub(super) fn render_peek(&mut self, display: &Arc<dyn PageDisplay>) -> Task<PdfMessage> {
        let size = display.size();
        let device_scale = self.device_scale;
        let Some(peek) = &mut self.peek else {
            return Task::none();
        };
        let depth = PEEK_DEPTH.min(size.height);
        let target = peek.point.map_or(0.0, |point| point.y);
        let top = (target - 12.0).clamp(0.0, (size.height - depth).max(0.0));
        let scale = PEEK_WIDTH * device_scale / size.width.max(1.0);
        let (width, height) = prev_pdf::engine::page_pixels(size, scale);
        let y = (top * scale).floor() as u32;
        let area = PixelRect {
            x: 0,
            y: y as i32,
            width,
            height: ((depth * scale).ceil() as u32).min(height.saturating_sub(y)),
        };
        peek.size = (size.width, area.height as f32 / scale);
        let generation = peek.generation;
        let display = paper::screen_images(
            Arc::clone(display),
            self.paper_mode,
            self.enhancements.get(&peek.page).map_or(&[], Vec::as_slice),
        );
        let receiver = self
            .pool
            .render(display, scale, area, 0, self.pictures.clone());
        self.picture(None, receiver, move |result| {
            PdfMessage::PeekReady(
                generation,
                result
                    .ok()
                    .and_then(Result::ok)
                    .map(|bitmap| to_handle(bitmap).0),
            )
        })
    }

    pub(in crate::pdf) fn take_reading_place_change(
        &mut self,
    ) -> Option<prev_store::places::Place> {
        self.reading_place_change.take()
    }

    pub(in crate::pdf) fn current_reading_place(&self) -> Option<prev_store::places::Place> {
        self.reading_place()
    }

    /// The document is about to be shown in another window, whose scroller
    /// starts at the top: once laid out there, it goes back to the page,
    /// zoom and point it shows now, as a document reopened at its reading
    /// place does.
    pub(in crate::pdf) fn carry_place(&mut self) {
        if self.place_to_restore.is_none()
            && self.view.height > 0.
            && self.view.width > 0.
            && let Some(place) = self.reading_place()
        {
            self.place_to_restore = Some(place);
            self.carried_fit = Some((self.fit, self.fit_page));
        }
    }

    /// The chooser already occupies the other pane. Start in the owner's
    /// coordinates and let the new scroller report its actual size.
    pub(in crate::pdf) fn start_reference(&mut self, owner: &Self) -> Task<PdfMessage> {
        self.epoch = owner.epoch;
        self.edits_shown.clone_from(&owner.edits_shown);
        self.mode = owner.mode;
        self.fit = owner.fit;
        self.fit_page = owner.fit_page;
        self.current = owner.current;
        self.view = owner.view;
        self.relayout(self.current);
        self.place_to_restore = owner.reading_place();
        self.carried_fit = Some((self.fit, self.fit_page));
        self.schedule()
    }

    pub(super) fn reading_place(&self) -> Option<prev_store::places::Place> {
        use prev_store::places::{Layout, Place, SavedFit};
        let (page, point) = self.here()?;
        Some(Place {
            page,
            x: point.x,
            y: point.y,
            zoom: self.layout.zoom,
            fit: Some(match self.fit {
                Fit::Width => SavedFit::Width,
                Fit::Page => SavedFit::Page,
                Fit::Zoom(_) => SavedFit::Fixed,
            }),
            layout: match self.mode {
                ViewMode::Continuous => Layout::Continuous,
                ViewMode::SinglePage => Layout::SinglePage,
                ViewMode::TwoPages => Layout::TwoPages,
            },
            sidebar: None,
            filmstrip: false,
            sidebar_only: false,
        })
    }

    pub(super) fn restore_place(&mut self, place: prev_store::places::Place) {
        use prev_store::places::Layout;
        self.mode = match place.layout {
            Layout::Continuous => ViewMode::Continuous,
            Layout::SinglePage => ViewMode::SinglePage,
            Layout::TwoPages => ViewMode::TwoPages,
        };
        // Fit only once at the measured pane size. Fitting after a
        // provisional fixed-zoom layout clamps points in the page gap
        // and emits a second, conflicting scroll operation.
        let carried = self.carried_fit.take();
        if let Some((fit, page)) = carried {
            self.fit = fit;
            self.fit_page = page;
        } else if !self.locks.zoom {
            use prev_store::places::SavedFit;
            self.fit = match place.fit {
                Some(SavedFit::Width) => Fit::Width,
                Some(SavedFit::Page) => Fit::Page,
                // Old places stored only a number. Recover an exact width fit
                // at this size, leaving actual size and other zooms alone.
                None if place.zoom != 1.0
                    && place.zoom
                        == layout::zoom_for(
                            self.placement,
                            Fit::Width,
                            self.mode,
                            &self.info.page_sizes,
                            place.page,
                            Some(place.page),
                            size_of(&self.view),
                        ) =>
                {
                    Fit::Width
                }
                _ => Fit::Zoom(place.zoom.clamp(layout::MIN_ZOOM, layout::MAX_ZOOM)),
            };
            self.fit_page = (!matches!(self.fit, Fit::Zoom(_))).then_some(place.page);
        }
        self.relayout(place.page);
        if let Some((x, y)) = self
            .layout
            .to_document(place.page, Point::new(place.x, place.y))
        {
            if carried.is_some() {
                // Changing the layout is not a page command. Preserve an
                // explicit page selection and the current page counter.
                self.page_cause = PageChangeCause::Relaid(Some(place.page));
                self.pinned_page = Some(place.page);
                self.current = place.page;
            } else {
                self.pin_destination(place.page);
            }
            // A saved point above page one is in the top gutter.
            // Changing the pane width must not scale that gap with the paper.
            let y = if place.page == 0 && place.y < 0.0 {
                self.layout.top_margin() + place.y * layout::points_to_pixels(place.zoom)
            } else {
                y
            };
            self.scroll_to(x, y);
        }
    }

    /// Where the view is: the current page, and the point of it at the
    /// view's top left corner, in page points, which may lie in the gap
    /// above it.
    pub(super) fn here(&self) -> Option<(usize, Point)> {
        let point = self
            .layout
            .to_page(self.current, self.view.x, self.view.y)?;
        Some((self.current, point))
    }

    /// Goes to `point` of `page`, remembering where the view was, for Back.
    pub(super) fn jump(&mut self, page: usize, point: Option<Point>) -> Task<PdfMessage> {
        let before = self.view.drawn();
        let origin = self.here();
        let task = self.go_to(page, point);
        // A link back to the very same line is not a new branch. In
        // particular it must not erase an existing Forward destination.
        if let Some(here) = origin
            && (self.current != here.0 || self.view.drawn() != before)
        {
            self.record_jump(here);
        }
        task
    }

    pub(super) fn record_jump(&mut self, here: (usize, Point)) {
        Self::remember(&mut self.back, here);
        self.forward.clear();
    }

    fn remember(stack: &mut Vec<(usize, Point)>, stop: (usize, Point)) {
        if stack.last() == Some(&stop) {
            return;
        }
        if stack.len() >= HISTORY {
            stack.remove(0);
        }
        stack.push(stop);
    }

    pub(in crate::pdf) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
            || (!self.edit.image_mode
                && self.page_count() > 0
                && (self.current != 0 || self.view.y >= 0.5 || self.view.x >= 0.5))
    }

    pub(in crate::pdf) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Back through actual stops first. With none left, the beginning is
    /// one more reversible destination, even after an ordinary scroll.
    pub(super) fn travel(&mut self, back: bool) -> Task<PdfMessage> {
        if back && !self.can_go_back() || !back && !self.can_go_forward() {
            return Task::none();
        }
        let here = self.here();
        let (from, to) = if back {
            (&mut self.back, &mut self.forward)
        } else {
            (&mut self.forward, &mut self.back)
        };
        let destination = from.pop();
        if let Some(here) = here {
            Self::remember(to, here);
        }
        let page = destination.map_or(0, |(page, _)| page);
        self.zoom_anchor = None;
        self.navigate_to(page);
        self.moved(PageMove::Stepped);
        if self.mode != ViewMode::Continuous {
            self.relayout(self.current);
        }
        match destination {
            Some((_, point)) => {
                if let Some((x, y)) = self.layout.to_document(page, point) {
                    self.scroll_to(x, y);
                }
            }
            None => self.scroll_to(0., 0.),
        }
        self.schedule()
    }

    pub(super) fn step_page(&mut self, step: i64) -> Task<PdfMessage> {
        // Two pages steps a pair at a time, from its left page.
        let current = self.current as i64;
        let target = match self.mode {
            ViewMode::TwoPages => current - current % 2 + step * 2,
            _ => current + step,
        };
        let target = target.clamp(0, (self.page_count() as i64 - 1).max(0)) as usize;
        // Page keys are direct input too. Anticipate the next step in
        // that direction, instead of treating a page turn as a cold open.
        if target != self.current {
            self.scrolled_at = Some(Instant::now());
            self.scroll_speed = step as f32 * AHEAD_SPEED * (AHEAD_MOST - AHEAD_LEAST);
            self.horizontal_speed = 0.;
        }
        self.go_to(target, None)
    }
}
