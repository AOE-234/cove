use super::*;

impl PdfViewer {
    /// Resident CPU tile payload and its current share of the process budget.
    pub fn tile_memory(&self) -> (usize, usize) {
        (self.tile_bytes, super::super::tile_budget::per_window())
    }

    /// Whether any edit or page edit is still in flight on the document thread.
    pub fn has_edits_in_flight(&self) -> bool {
        self.edits_in_flight > 0
    }

    /// A pen stroke waiting for the writer is safe to flatten. A just-placed
    /// note can still be waiting for its first page snapshot.
    pub fn has_note_markup(&self) -> bool {
        use prev_pdf::annotation::Kind;
        self.edit
            .pending_overlays
            .iter()
            .any(|o| o.annotation.kind == Kind::Note)
            || self
                .markup
                .values()
                .any(|page| page.annotations.iter().any(|a| a.kind == Kind::Note))
    }

    pub(in crate::pdf) fn pending_edit_count(&self) -> u64 {
        self.edits_in_flight as u64
    }

    /// Total edit and page-edit requests dispatched to the document thread so
    /// far, in FIFO channel order.
    pub fn edits_sent(&self) -> u64 {
        self.edits_sent
    }

    /// Number of in-place image-enhancement mutations applied to this viewer.
    pub fn figure_edits(&self) -> u64 {
        self.figure_edits
    }

    /// Shared render pool, so a split-view pane shares workers with the primary
    /// viewer instead of spawning a second pool.
    pub fn render_pool(&self) -> Arc<RenderPool> {
        Arc::clone(&self.pool)
    }

    /// The reference pane follows edits, but only page operations change its layout.
    pub fn sync_external_mutation(&mut self, owner: &Self) -> Task<PdfMessage> {
        if self.epoch == owner.epoch {
            for (&page, &order) in &owner.edits_shown {
                self.invalidate_page(page, order);
            }
            return if self.enhancements == owner.enhancements {
                self.schedule()
            } else {
                self.display_enhancements(owner.enhancements.clone())
            };
        }
        self.epoch = owner.epoch;
        self.enhancements.clone_from(&owner.enhancements);
        self.thumbnails_waiting.clear();
        self.edits_shown.clone_from(&owner.edits_shown);
        self.info.clone_from(&owner.info);
        self.clear_pictures();
        self.cancel_text_requests();
        self.displays.clear();
        self.display_use.clear();
        self.markup.clear();
        self.thumbnail_pages.clear();
        if self.info.page_sizes.is_empty() {
            return Task::none();
        }
        self.current = self.current.min(self.page_count() - 1);
        for page in 0..self.page_count() {
            *self.generations.entry(page).or_default() += 1;
        }
        self.relayout(self.current);
        self.view = self.clamped_view(self.view.x, self.view.y);
        self.settle_across();
        self.schedule()
    }

    /// Restores view mode, fit, page, and clamped scroll offset seamlessly
    /// after an automatic on-disk PDF reload.
    pub fn restore_live_place(
        &mut self,
        mode: ViewMode,
        fit: Fit,
        page: usize,
        view: Area,
    ) -> Task<PdfMessage> {
        self.mode = mode;
        self.fit = fit;
        let last = self.info.page_sizes.len().saturating_sub(1);
        let clamped_page = page.min(last);
        self.current = clamped_page;
        if view.width > 1.0 && view.height > 1.0 {
            self.view.width = view.width;
            self.view.height = view.height;
        }
        self.relayout(clamped_page);
        let max_x = (self.layout.content.width - self.view.width).max(0.0);
        let max_y = (self.layout.content.height - self.view.height).max(0.0);
        let (x, y) = if clamped_page != page {
            self.layout
                .page_area(clamped_page)
                .map(|area| (area.x.clamp(0.0, max_x), area.y.clamp(0.0, max_y)))
                .unwrap_or((0.0, 0.0))
        } else {
            (view.x.clamp(0.0, max_x), view.y.clamp(0.0, max_y))
        };
        let from_origin = (self.view.x, self.view.y);
        self.view.x = x;
        self.view.y = y;
        self.pending_scroll_to = Some((from_origin, (x, y)));
        self.requests.push(Request::ScrollTo { x, y });
        self.settle_across();
        self.schedule()
    }

    pub fn new(handle: DocumentHandle, info: DocumentInfo, pool: Arc<RenderPool>) -> Self {
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        };
        let fit = Fit::Width;
        let zoom = layout::resolve_zoom(
            fit,
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            size_of(&view),
        );
        let layout = layout::layout(
            ViewMode::Continuous,
            &info.page_sizes,
            0,
            zoom,
            size_of(&view),
        );
        Self {
            handle,
            info,
            pool,
            mode: ViewMode::Continuous,
            fit,
            locks: Default::default(),
            layout,
            folder_margin: 0.,
            placement: layout::Placement::Reading,
            view,
            page_cause: PageChangeCause::Neither,
            pinned_page: None,
            result_highlights: Default::default(),
            device_scale: 1.0,
            current: 0,
            displays: HashMap::new(),
            display_use: HashMap::new(),
            thumbnail_pages: HashSet::new(),
            enhancements: Default::default(),
            sharpening: None,
            displays_requested: HashSet::new(),
            paper_mode: PaperMode::Original,
            pictures: Ticket::new(),
            previews: HashMap::new(),
            overviews: Default::default(),
            previews_requested: HashMap::new(),
            previews_stale: HashSet::new(),
            thumbnails_waiting: HashSet::new(),
            tiles: Default::default(),
            drawn_pictures: Default::default(),
            tile_bytes: 0,
            tile_share: Some(super::super::tile_budget::Share::new()),
            #[cfg(test)]
            test_share: None,
            tiles_in_flight: HashMap::new(),
            serial_in_flight: HashSet::new(),
            ahead_in_flight: HashSet::new(),
            scroll_speed: 0.0,
            horizontal_speed: 0.0,
            scrolled_at: None,
            tile_costs: HashMap::new(),
            edits_sent: 0,
            shared_changes: Vec::new(),
            peer_changing_pages: false,
            peer_drafting: false,
            figure_edits: 0,
            edits_shown: HashMap::new(),
            edits_in_flight: 0,
            alive: Ticket::new(),
            slow_pages: false,
            zooming: None,
            zoom_timer: false,
            tile_latencies: VecDeque::new(),
            use_clock: 0,
            texts: HashMap::new(),
            selection_cache: Default::default(),
            texts_requested: HashMap::new(),
            live_text_enabled: true,
            native_texts: HashMap::new(),
            ocr_pages: HashSet::new(),
            ocr_attempted: HashSet::new(),
            ocr_in_flight: HashSet::new(),
            ocr_forced_native: HashSet::new(),
            ocr_patches: HashMap::new(),
            ocr_manual_waiting: HashSet::new(),
            links: HashMap::new(),
            links_requested: HashSet::new(),
            back: Vec::new(),
            forward: Vec::new(),
            peek: None,
            peeks: 0,
            selection: Default::default(),
            selection_by_mouse: false,
            selection_release_doc: None,
            press: None,
            pressed_link: None,
            dragged: Default::default(),
            pending_copy: None,
            place_to_restore: None,
            carried_fit: None,
            reading_place_change: None,
            pending_view: None,
            edge: None,
            edge_ticking: false,
            search: SearchState::default(),
            requests: Vec::new(),
            markup: HashMap::new(),
            markup_requested: HashSet::new(),
            generations: HashMap::new(),
            geometry_generations: HashMap::new(),
            edit: Editing::default(),
            shift: false,
            command: false,
            wheel_zoom_queued: std::cell::Cell::new(false),
            pending_scroll_to: None,
            zoom_anchor: None,
            across_scroll: None,
            fit_page: None,
            reading_pointer: std::cell::Cell::new(ReadingPointer::Hidden),
            hand_drag: std::cell::Cell::new(HandDrag::Idle),
            panning: false,
            epoch: 0,
            page_changes_in_flight: 0,
            selected_pages: std::collections::BTreeSet::new(),
            pointed: None,
            read_only: false,
            page_moves: 0,
            page_turns: HashMap::new(),
            page_move: PageMove::Still,
        }
    }

    /// Runs `future` and makes its result a message, dropped if the page
    /// numbers change before it arrives.
    pub(super) fn current<T: Send + 'static>(
        &self,
        future: impl std::future::Future<Output = T> + Send + 'static,
        message: impl FnOnce(T) -> PdfMessage + Send + 'static,
    ) -> Task<PdfMessage> {
        let revision = Revision {
            alive: self.alive.clone(),
            pages: self.epoch,
            pictures: None,
            read: None,
        };
        Task::perform(future, move |result| {
            PdfMessage::Fresh(revision, Box::new(message(result)))
        })
    }

    pub(super) fn picture<T: Send + 'static>(
        &self,
        read: Option<usize>,
        future: impl std::future::Future<Output = T> + Send + 'static,
        message: impl FnOnce(T) -> PdfMessage + Send + 'static,
    ) -> Task<PdfMessage> {
        let revision = Revision {
            alive: self.alive.clone(),
            pages: self.epoch,
            pictures: Some(self.pictures.clone()),
            read: read.map(|p| (p, self.edits_shown.get(&p).copied().unwrap_or_default())),
        };
        Task::perform(future, move |result| {
            PdfMessage::Fresh(revision, Box::new(message(result)))
        })
    }

    pub(in crate::pdf) fn image_display(&self, page: usize) -> Option<Arc<dyn PageDisplay>> {
        self.displays.get(&page).cloned()
    }

    pub(in crate::pdf) fn image_edits(&self, page: usize) -> &[prev_pdf::sharpen::Enhancement] {
        self.enhancements.get(&page).map_or(&[], Vec::as_slice)
    }

    pub(in crate::pdf) fn checking_figure(&mut self, entry: super::super::history::Entry) {
        self.sharpening = Some(entry);
        self.edits_in_flight += 1;
    }

    pub(in crate::pdf) fn checked_figure(&mut self) -> Option<super::super::history::Entry> {
        let entry = self.sharpening.take()?;
        self.edits_in_flight -= 1;
        Some(entry)
    }

    pub(in crate::pdf) fn figures_dirty(&self) -> bool {
        self.handle.figures_dirty(&self.enhancements)
    }

    pub(in crate::pdf) fn set_enhancements(
        &mut self,
        next: prev_pdf::sharpen::Enhancements,
    ) -> Task<PdfMessage> {
        if !self.read_only {
            self.edits_sent = self.edit.history.number_edit();
            self.figure_edits += 1;
            self.handle.set_figures(next.clone());
            if self.edit.history.shared() {
                self.shared_changes
                    .push(SharedChange::Figures(next.clone(), self.figure_edits));
            }
        }
        self.display_enhancements(next)
    }

    pub(super) fn display_enhancements(
        &mut self,
        next: prev_pdf::sharpen::Enhancements,
    ) -> Task<PdfMessage> {
        let changed: HashSet<_> = self
            .enhancements
            .keys()
            .chain(next.keys())
            .copied()
            .filter(|page| self.enhancements.get(page) != next.get(page))
            .collect();
        self.enhancements = next;
        self.edit.forget_kept_lift();
        let mut tasks = Vec::new();
        for page in changed {
            *self.generations.entry(page).or_default() += 1;
            if let Some(display) = self.displays.get(&page).cloned() {
                self.previews_stale.insert(page);
                tasks.push(self.request_preview(page, &display, 2));
                if self.peek.as_ref().is_some_and(|peek| peek.page == page) {
                    tasks.push(self.render_peek(&display));
                }
            } else {
                self.previews.remove(&page);
            }
        }
        tasks.push(self.schedule());
        Task::batch(tasks)
    }

    pub fn paper_mode(&self) -> PaperMode {
        self.paper_mode
    }

    pub fn paper_color(&self) -> iced::Color {
        let [r, g, b, _] = self.paper_mode.page();
        iced::Color::from_rgb8(r, g, b)
    }

    /// Lay a freshly opened file out in `mode` before anything is drawn.
    pub(in crate::pdf) fn start_in(&mut self, mode: ViewMode) {
        // Phone scans sometimes use pixel dimensions as PDF points.
        // On a first open, show the whole oversized sheet.
        let oversized = matches!(self.info.page_sizes.as_slice(), [page] if page.width.max(page.height) >= 4000.);
        if oversized {
            self.fit = Fit::Page;
        }
        if self.mode != mode || oversized {
            self.mode = mode;
            self.relayout(0);
        }
    }

    /// Inherit the choice before scheduling a fresh split or reloaded page.
    pub fn init_paper_mode(&mut self, mode: PaperMode) {
        debug_assert!(self.previews_requested.is_empty() && self.tiles_in_flight.is_empty());
        if !self.edit.image_mode {
            self.paper_mode = mode;
        }
    }

    fn clear_pictures(&mut self) {
        self.displays_requested.clear();
        self.markup_requested.clear();
        self.pictures.cancel();
        self.pictures = Ticket::new();
        for (_, (ticket, _)) in self.tiles_in_flight.drain() {
            ticket.cancel();
        }
        self.serial_in_flight.clear();
        self.ahead_in_flight.clear();
        self.tiles.clear();
        self.tile_bytes = 0;
        self.previews.clear();
        self.overviews = Default::default();
        self.previews_requested.clear();
        self.previews_stale.clear();
    }

    /// Replace only cached pictures. Do not advance page or edit generations,
    /// discard a pending edit, restart Find, or invalidate an OCR request.
    pub fn set_paper_mode(&mut self, mode: PaperMode) -> Task<PdfMessage> {
        if self.paper_mode == mode || self.edit.image_mode {
            return Task::none();
        }
        self.paper_mode = mode;
        self.clear_pictures();
        self.edit.forget_kept_lift();
        // A placed mark's move has already been sent to the document.
        // Its temporary patch must not cover the freshly chosen paper, nor
        // the one behind words being typed, which is made again.
        if self
            .edit
            .lift
            .as_ref()
            .is_some_and(|lift| lift.placed.is_some() || self.edit.text.is_some())
        {
            self.edit.lift = None;
        }
        let peek = self.peek.as_mut().and_then(|peek| {
            peek.image = None;
            self.displays.get(&peek.page).cloned()
        });
        let peek = peek.map_or_else(Task::none, |display| self.render_peek(&display));
        Task::batch([peek, self.schedule()])
    }

    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn command(&self) -> bool {
        self.command
    }

    pub fn hand_active(&self) -> bool {
        {
            matches!(
                self.reading_pointer.get(),
                ReadingPointer::Hand | ReadingPointer::KeyHand
            )
        }
    }

    pub fn release_hand(&self) {
        if self.hand_active() {
            self.reading_pointer.set(ReadingPointer::Select);
        }
    }

    pub fn interrupt_hand_drag(&self) {
        if self.hand_drag.get() == HandDrag::Held {
            self.hand_drag.set(HandDrag::Interrupted);
        }
    }

    /// Notes that the pages moved by a command, or by hand.
    pub(super) fn moved(&mut self, how: PageMove) {
        // Nothing to tell a canvas that is already still.
        if how == PageMove::Still && self.page_move == PageMove::Still {
            return;
        }
        self.page_moves = self.page_moves.wrapping_add(1);
        self.page_move = how;
    }

    pub(in crate::pdf) fn page_moves(&self) -> u64 {
        self.page_moves
    }

    pub(in crate::pdf) fn last_page_move(&self) -> &PageMove {
        &self.page_move
    }

    /// Whether the pages must show exactly where they are: while something
    /// on one is typed in, held or drawn, or the page itself is.
    pub(in crate::pdf) fn holds_still(&self) -> bool {
        self.edit.text.is_some()
            || self.edit.field.is_some()
            || self.edit.image_mode
            || self.panning
            || self.press.is_some()
            || self.zooming.is_some()
            || self.live_ink().is_some()
            || self.dragged_handle().is_some()
            || self.place_to_restore.is_some()
    }

    pub fn panning(&self) -> bool {
        self.panning
    }

    pub fn page_count(&self) -> usize {
        self.info.page_sizes.len()
    }

    /// Requests collected since the last call.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn page_label(&self, page: usize) -> String {
        self.info
            .page_labels
            .get(page)
            .cloned()
            .flatten()
            .unwrap_or_else(|| (page + 1).to_string())
    }

    /// Only a settled vertical reading position can be carried across
    /// title strips. Resizing such a view should keep its left margin too.
    ///
    /// Pages of any widths, and a view zoomed in or scrolled sideways,
    /// may carry it, as long as every page lies across the view sideways
    /// by at least half of its own width or of the view's, whichever is
    /// less: wherever the reader goes up or down from there, there is
    /// paper in view, never a stretch of empty margin beside the pages.
    pub(in crate::pdf) fn can_keep_place(&self) -> bool {
        let view = self.view;
        let layout = &self.layout;
        self.mode == ViewMode::Continuous
            && self.pending_view.is_none()
            && self.selected_pages.is_empty()
            && view.width > 0.0
            && view.height > 0.0
            && view.y <= layout.content.height - view.height - 1.0
            && layout.pages.iter().all(|page| {
                page.is_some_and(|page| {
                    let across = page.right().min(view.right()) - page.x.max(view.x);
                    across >= 0.5 * page.width.min(view.width)
                })
            })
            && layout
                .hit_nearest(view.x, view.y)
                .and_then(|(page, _)| layout.page_area(page))
                .is_some_and(|page| page.bottom() - view.y >= 1.0)
    }

    pub(in crate::pdf) fn set_folder_margin(&mut self, margin: f32) {
        if self.folder_margin != margin {
            self.folder_margin = margin;
            self.layout.set_bottom_margin(self.view.height, margin);
        }
    }

    pub(super) fn relayout(&mut self, page: usize) {
        let viewport = size_of(&self.view);
        let fitted = match self.mode {
            ViewMode::SinglePage => None,
            ViewMode::Continuous | ViewMode::TwoPages => self.fit_page,
        };
        let zoom = layout::zoom_for(
            self.placement,
            self.fit,
            self.mode,
            &self.info.page_sizes,
            page,
            fitted,
            viewport,
        );
        self.layout = layout::layout_for(
            self.placement,
            self.mode,
            &self.info.page_sizes,
            page,
            zoom,
            viewport,
        );
        if self.folder_margin > 0. {
            self.layout
                .set_bottom_margin(viewport.height, self.folder_margin);
        }
        // The pages the view reaches now. A scroll that follows centres
        // them again for where it goes: see `scroll_to`.
        let shown = self.layout.shown(&self.view);
        self.layout.centre_across(Some(shown));
    }

    /// Keeps the pages' column as wide as the widest row the
    /// view reaches down to, as it scrolls up and down, and moves the view
    /// sideways with the pages, so they stay where they were on screen.
    /// Narrow pages centred in the view stay centred as a wide page comes
    /// into view, and the wide page is centred over them; once it leaves,
    /// the view cannot scroll sideways and they are centred.
    pub(super) fn settle_across(&mut self) {
        let shown = self.layout.shown(&self.view);
        let moved = self.layout.centre_across(Some(shown));
        if moved == 0.0 {
            return;
        }
        let stale = self.view.x;
        self.view = self.clamped_view(self.view.x + moved, self.view.y);
        self.requests.push(Request::ScrollTo {
            x: self.view.x,
            y: self.view.y,
        });
        if let Some((from, _)) = self.pending_scroll_to {
            self.pending_scroll_to = Some((from, (self.view.x, self.view.y)));
        } else {
            self.across_scroll = Some((stale, self.view.x));
        }
    }

    pub fn set_locks(&mut self, locks: crate::ui::reading::controls::ViewLocks) {
        if locks.zoom && !self.locks.zoom {
            self.fit = Fit::Zoom(self.layout.zoom);
            self.fit_page = None;
            self.carried_fit = None;
            self.wheel_zoom_queued.set(false);
        }
        self.locks = locks;
    }
}
