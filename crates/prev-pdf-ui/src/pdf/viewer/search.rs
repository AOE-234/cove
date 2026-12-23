use super::*;

/// Searches pages already read, in the order given. A long scan is shared
/// between the cores, so typing in Find never holds the window up.
fn search_pages(pages: &[(usize, Arc<TextLayout>)], query: &str) -> Vec<(usize, Vec<Hit>)> {
    const PAGES_EACH: usize = 16;
    let search = |pages: &[(usize, Arc<TextLayout>)]| -> Vec<_> {
        let hits = |(page, text): &(usize, Arc<TextLayout>)| (*page, text.search(query));
        pages.iter().map(hits).collect()
    };
    if pages.len() <= PAGES_EACH {
        return search(pages);
    }
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let each = pages.len().div_ceil(cores).max(PAGES_EACH);
    std::thread::scope(|scope| {
        let parts: Vec<_> = pages
            .chunks(each)
            .map(|part| scope.spawn(|| search(part)))
            .collect();
        let found = parts.into_iter().map(|part| part.join());
        found
            .flat_map(|part| part.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    })
}

impl PdfViewer {
    pub(super) fn start_search(&mut self, query: String, select_first: bool) -> Task<PdfMessage> {
        self.restart_search(query, select_first, None)
    }

    /// Runs Find again, after a page edit, keeping `resume` as the current
    /// match once its page's matches arrive.
    pub(in crate::pdf) fn restart_search(
        &mut self,
        query: String,
        select_first: bool,
        resume: Option<Resume>,
    ) -> Task<PdfMessage> {
        if let Some(ticket) = self.search.ticket.take() {
            ticket.cancel();
        }
        let generation = self.search.generation + 1;
        let origin_page = self.current.min(self.page_count().saturating_sub(1));
        self.search = SearchState {
            query: query.clone(),
            preview: self
                .search
                .preview
                .filter(|_| select_first && !query.trim().is_empty()),
            sections: sections::Sections::new(&self.info.outline),
            select_first,
            origin_page,
            generation,
            focused_at: self.search.focused_at,
            focused_place: self.search.focused_place,
            resume,
            ..SearchState::default()
        };
        if query.trim().is_empty() {
            return Task::none();
        }
        // Match already-recognized OCR pages immediately so scanned pages
        // currently on screen respond with zero latency.
        let mut recognized: Vec<_> = self
            .ocr_pages
            .iter()
            .filter_map(|page| Some((*page, self.texts.get(page)?.clone())))
            .collect();
        recognized.sort_unstable_by_key(|(page, _)| *page);
        for (page, hits) in search_pages(&recognized, &query) {
            self.append_recognized_matches(page, hits);
        }
        let mut patches: Vec<_> = self
            .ocr_patches
            .iter()
            .map(|(page, patch)| (*page, patch.clone()))
            .collect();
        patches.sort_unstable_by_key(|(page, _)| *page);
        for (page, hits) in search_pages(&patches, &query) {
            self.append_patch_matches(page, hits);
        }
        let ticket = Ticket::new();
        self.search.ticket = Some(ticket.clone());
        let events =
            self.handle
                .search_in_view(Some(self.alive.clone()), origin_page, query, ticket);
        Task::run(events, move |event| {
            PdfMessage::SearchEvent(generation, event)
        })
    }

    // Provenance belongs to the hit. A page with cached OCR can still
    // yield a native word the recognition missed.
    pub(super) fn append_recognized_matches(&mut self, page: usize, mut hits: Vec<Hit>) {
        for hit in &mut hits {
            hit.from_ocr = true;
        }
        self.append_search_matches(page, hits);
    }

    pub(super) fn append_search_matches(&mut self, page: usize, hits: Vec<Hit>) {
        if hits.is_empty() {
            return;
        }
        self.search.matched_pages.insert(page);
        self.search.insert_hits(page, hits);
        self.search.refresh_sections(page);
        self.select_first_when_settled();
        if self.search.patched.contains(&page) {
            self.order_page_matches(page);
        }
        self.resume_match(page, false);
    }

    /// Adds matches read from the picture of `page` where its own letters
    /// are unreadable, beside the page's other matches, in reading order.
    pub(super) fn append_patch_matches(&mut self, page: usize, hits: Vec<Hit>) {
        let existing = self.search.matches.range(self.search.page_range(page));
        let fresh: Vec<Hit> = hits
            .into_iter()
            .map(|hit| Hit {
                from_ocr: true,
                ..hit
            })
            .filter(|hit| !existing.clone().any(|(_, found)| found.same_place(hit)))
            .collect();
        if fresh.is_empty() {
            return;
        }
        self.search.patched.insert(page);
        self.search.insert_hits(page, fresh);
        self.order_page_matches(page);
        self.resume_match(page, false);
        self.select_first_when_settled();
    }

    /// First known word from the origin forward, otherwise the first
    /// word on the nearest earlier page. Called with at least one match.
    fn first_known_match(&self) -> usize {
        let origin = self.search.origin_page;
        let forward = self
            .search
            .matches
            .partition_point(|(page, _)| *page < origin);
        if forward < self.search.matches.len() {
            forward
        } else {
            let nearest = self.search.matches[forward - 1].0;
            self.search.matches.partition_point(|(p, _)| *p < nearest)
        }
    }

    /// Cached matches may arrive ahead of the native search. Wait only
    /// for native coverage in search order (origin forward, then backward).
    /// Later OCR inserts words around the selection without moving it.
    pub(super) fn select_first_when_settled(&mut self) {
        if !self.search.select_first
            || self.search.current.is_some()
            || self.search.matches.is_empty()
        {
            return;
        }
        let index = self.first_known_match();
        let (page, ref hit) = self.search.matches[index];
        let preceding = if page >= self.search.origin_page {
            page - self.search.origin_page
        } else {
            self.page_count() - 1 - page
        };
        // A native Matches event already covers its own page. Cached OCR
        // may precede that event, so wait for native progress on its page too.
        let required = preceding + usize::from(hit.from_ocr);
        if self.search.finished || self.search.searched >= required {
            let before = self.view;
            let previous = self.layout.page_area(page);
            self.select_match(index);
            if self.view != before || previous != self.layout.page_area(page) {
                self.search.preview = self.here();
            }
        }
    }

    /// Puts `page`'s matches top to bottom, then left to right, keeping
    /// the current match current.
    fn order_page_matches(&mut self, page: usize) {
        let std::ops::Range { start, end } = self.search.page_range(page);
        let current = self
            .search
            .current
            .filter(|index| (start..end).contains(index))
            .map(|index| self.search.matches[index].1.bounds());
        // As the page reads when level: a turned page keeps its order, and
        // so its numbering, however it is turned.
        let turns = self
            .ocr_patches
            .get(&page)
            .or_else(|| self.native_texts.get(&page))
            .or_else(|| self.texts.get(&page))
            .map_or(0, |text| text.quarter_turns_to_level());
        let row = |hit: &Hit| {
            let bounds = hit.bounds();
            let (x, y) = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
            let (across, down) = match turns.rem_euclid(4) {
                1 => (-y, x),
                2 => (-x, -y),
                3 => (y, -x),
                _ => (x, y),
            };
            ((down / 6.0).floor() as i64, (across * 8.0) as i64)
        };
        self.search.matches.make_contiguous()[start..end].sort_by_key(|(_, hit)| row(hit));
        self.search.refresh_sections(page);
        if let Some(bounds) = current {
            self.search.current = (start..end)
                .find(|&index| self.search.matches[index].1.bounds() == bounds)
                .or(self.search.current);
        }
    }

    /// Picks the match that was current before a page edit again, once
    /// its page's matches (`found`) are in, without moving the view or
    /// drawing its focus again.
    fn resume_match(&mut self, page: usize, settle: bool) {
        let Some(resume) = self.search.resume else {
            return;
        };
        if resume.page != page || self.search.current.is_some() {
            return;
        }
        let std::ops::Range { start, end } = self.search.page_range(page);
        if start == end {
            return;
        }
        let pick = match resume.bounds {
            Some(was) => {
                let distance = |index: usize| {
                    let now = self.search.matches[index].1.bounds();
                    let dx = (now.x0 + now.x1 - was.x0 - was.x1) / 2.0;
                    let dy = (now.y0 + now.y1 - was.y0 - was.y1) / 2.0;
                    (dx * dx + dy * dy).sqrt()
                };
                let nearest = (start..end).min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
                // The word itself is where it was turned to; until it comes
                // in (words read from the picture can come later), wait.
                let close = (was.width().min(was.height()) / 2.0).max(4.0);
                nearest.filter(|&index| settle || distance(index) <= close)
            }
            None => Some(start + resume.rank.min(end - start - 1)),
        };
        let Some(pick) = pick else {
            return;
        };
        self.search.resume = None;
        // The same word: its focus is not drawn again, but if the turn
        // carried it out of sight, the view goes to it.
        let now = self.search.matches[pick].1.bounds();
        self.search.focused_place = Some((page, now.x0, now.y0));
        self.select_match(pick);
    }

    /// Once every match is in: take the nearest match to the one that was
    /// current before a page edit, or show the honest count if its page
    /// has none left.
    pub(super) fn settle_resume(&mut self) {
        if let Some(resume) = self.search.resume {
            self.resume_match(resume.page, true);
        }
        self.search.resume = None;
    }

    pub(super) fn search_event(&mut self, generation: u64, event: SearchEvent) -> Task<PdfMessage> {
        if generation != self.search.generation {
            return Task::none();
        }
        match event {
            SearchEvent::Matches { page, hits } => {
                if !self.search.matched_pages.contains(&page) {
                    self.append_search_matches(page, hits);
                }
                Task::none()
            }
            SearchEvent::NeedsReading { page } => {
                self.search.to_read.push(page);
                Task::none()
            }
            SearchEvent::Progress { searched, .. } => {
                self.search.searched = searched;
                self.select_first_when_settled();
                Task::none()
            }
            SearchEvent::Finished => {
                self.search.finished = true;
                let reading = self.start_search_ocr(generation);
                self.select_first_when_settled();
                // Unless pictures are still being read, every match is in.
                if self.search.ocr_scanning.is_none() {
                    self.settle_resume();
                }
                reading
            }
        }
    }

    fn start_search_ocr(&mut self, generation: u64) -> Task<PdfMessage> {
        if !self.live_text_enabled || self.search.query.trim().is_empty() {
            return Task::none();
        }
        let Some(ticket) = self.search.ticket.clone() else {
            return Task::none();
        };
        // NeedsReading arrives in the worker's search order. Keep that
        // order and consider only the pages it actually flagged.
        let candidates: Vec<usize> = self
            .search
            .to_read
            .iter()
            .copied()
            .filter(|page| {
                !self.ocr_pages.contains(page)
                    && !self.ocr_forced_native.contains(page)
                    && !self.ocr_patches.contains_key(page)
            })
            .collect();
        if candidates.is_empty() {
            return Task::none();
        }
        let total = candidates.len();
        // From now until the last page is read the count may still grow,
        // so the counter says so ("1 of 3+") from the start.
        self.search.ocr_scanning = Some((0, total));
        let query = self.search.query.clone();
        let handle = self.handle.clone();
        let alive = self.alive.clone();
        let last_read = self.last_read.clone();
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        let worker = std::thread::Builder::new()
            .name("prev-pdf-search-ocr".into())
            .spawn(move || {
                let cancelled = || ticket.is_cancelled() || alive.is_cancelled();
                for (i, page) in candidates.into_iter().enumerate() {
                    if cancelled() {
                        break;
                    }
                    // Every candidate reports one outcome: its words, that it
                    // needed no reading, or that reading it failed.
                    let read = || {
                        let display = prev_pdf::worker::flatten(iced::futures::executor::block_on(
                            handle.display(page),
                        ))
                        .map_err(|error| error.to_string())?;
                        let native = display.shared_text().map_err(|error| error.to_string())?;
                        let scan = native.looks_scanned();
                        if !scan && !native.has_unreadable() {
                            return Ok(None);
                        }
                        let recognised = {
                            let mut last = last_read
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if cancelled() {
                                return Ok(None);
                            }
                            match &*last {
                                Some((of, text)) if Arc::ptr_eq(of, &display) => text.clone(),
                                _ => {
                                    let text = crate::pdf::ocr::recognize_page(&*display)?;
                                    let text = Arc::new(text);
                                    *last = Some((display.clone(), text.clone()));
                                    text
                                }
                            }
                        };
                        let scanned = i + 1;
                        Ok::<_, String>(Some(if scan {
                            PdfMessage::SearchOcrPage {
                                generation,
                                page,
                                matches: recognised.search(&query),
                                text: recognised,
                                scanned,
                                total,
                            }
                        } else {
                            // Keep only words where the file's letters are unreadable.
                            let patch = crate::pdf::ocr::unreadable_patch(&native, &recognised);
                            PdfMessage::SearchOcrPatch {
                                generation,
                                page,
                                read_from: SharedDisplay(display),
                                matches: patch.search(&query),
                                patch: Arc::new(patch),
                                scanned,
                                total,
                            }
                        }))
                    };
                    let words = read();
                    let failed = words.is_err();
                    let msg = words
                        .ok()
                        .flatten()
                        .unwrap_or(PdfMessage::SearchOcrSkipped {
                            generation,
                            page,
                            failed,
                        });
                    if cancelled() || sender.unbounded_send(msg).is_err() {
                        break;
                    }
                }
                let _ = sender.unbounded_send(PdfMessage::SearchOcrFinished(generation));
            });
        if worker.is_err() {
            self.search.ocr_scanning = None;
            return Task::none();
        }
        // A reading that lands after the pages were turned, moved or
        // removed is of a page as it no longer is (or no longer numbered
        // so): it is dropped, and the page is read again.
        let epoch = self.epoch;
        let lifetime = self.alive.clone();
        Task::run(receiver, move |msg| {
            PdfMessage::Fresh(
                Revision {
                    alive: lifetime.clone(),
                    pages: epoch,
                    pictures: None,
                    read: None,
                },
                Box::new(msg),
            )
        })
    }

    pub(super) fn search_ocr_page(
        &mut self,
        generation: u64,
        page: usize,
        text: Arc<TextLayout>,
        matches: Vec<Hit>,
        scanned: usize,
        total: usize,
    ) {
        if generation != self.search.generation {
            return;
        }
        self.search.ocr_scanning = Some((scanned, total));
        self.ocr_attempted.insert(page);
        self.search.ocr_done.insert(page);
        // Read for this search, after the last change to the pages (see
        // `Fresh`): it is of the page as it is, whichever parse of the page
        // the window holds.
        if self.ocr_forced_native.contains(&page) {
            return;
        }
        if !text.is_empty() {
            if !self.native_texts.contains_key(&page)
                && let Some(existing) = self.texts.get(&page).cloned()
            {
                self.native_texts.insert(page, existing);
            }
            self.texts.insert(page, text);
            self.ocr_pages.insert(page);
        }
        if !matches.is_empty() && !self.search.matched_pages.contains(&page) {
            self.append_recognized_matches(page, matches);
        } else {
            self.select_first_when_settled();
        }
    }

    /// Enter in Find, with nothing found, tries the pages it could not read.
    fn read_unread_again(&mut self) -> Task<PdfMessage> {
        if self.search.ocr_scanning.is_some() || self.search.unread.is_empty() {
            return Task::none();
        }
        self.search.to_read = std::mem::take(&mut self.search.unread);
        self.search.ocr_done.clear();
        self.start_search_ocr(self.search.generation)
    }

    pub(super) fn step_match(&mut self, step: i64) -> Task<PdfMessage> {
        let count = self.search.matches.len() as i64;
        if count == 0 {
            return self.read_unread_again();
        }
        self.search.pending_steps += step;
        // After a page edit, step relative to the word being restored.
        if self.search.current.is_none() && self.search.resume.is_some() {
            return Task::none();
        }
        let mut moved = false;
        while self.search.pending_steps != 0 {
            let direction = self.search.pending_steps.signum();
            let next = if let Some(current) = self.search.current {
                let target = current as i64 + direction;
                // Step to any known neighbor immediately. Only wrapping
                // needs both ends of the native search to have arrived.
                if !(0..count).contains(&target)
                    && self.search.ticket.is_some()
                    && !self.search.finished
                    && self.search.searched < self.page_count()
                {
                    break;
                }
                target.rem_euclid(count) as usize
            } else if direction < 0 {
                self.search.matches.len() - 1
            } else if self.search.select_first {
                self.first_known_match()
            } else {
                0
            };
            self.search.preview = None;
            self.search.pending_steps -= direction;
            self.select_match(next);
            moved = true;
        }
        if moved { self.schedule() } else { Task::none() }
    }

    pub(super) fn select_match(&mut self, index: usize) {
        self.search.current = Some(index);
        let (page, ref hit) = self.search.matches[index];
        let bounds = hit.bounds();
        let place = (page, bounds.x0, bounds.y0);
        let moved = self.search.focused_place.is_none_or(|(at, x, y)| {
            at != page || (x - place.1).abs() > 0.5 || (y - place.2).abs() > 0.5
        });
        if moved {
            self.search.focused_at = Some(std::time::Instant::now());
            self.search.focused_place = Some(place);
        }
        let here = self.here();
        let continuing = self.search.preview.take().is_some_and(|p| Some(p) == here);
        let corner = |layout: &layout::Layout, x, y| layout.to_document(page, Point::new(x, y));
        if corner(&self.layout, bounds.x0, bounds.y0)
            .zip(corner(&self.layout, bounds.x1, bounds.y1))
            .is_some_and(|((x0, y0), (x1, y1))| {
                self.view.contains(x0, y0) && self.view.contains(x1, y1)
            })
        {
            // Pinning a visible word on the other facing page does not
            // move the view and must not branch away from Forward.
            self.pin_destination(page);
            if continuing {
                self.search.preview = self.here();
            }
            return;
        }

        let before = self.view;
        let previous_arrangement = self.layout.page_area(page);
        if self.mode != ViewMode::Continuous && self.current != page {
            self.current = page;
            self.relayout(page);
        }
        let Some((x, y)) = corner(&self.layout, bounds.x0, bounds.y0) else {
            return;
        };
        self.pin_destination(page);
        // A vertical jump shouldn't pan a visible word sideways. For a
        // genuinely enlarged page move only as far as the match needs.
        let right = corner(&self.layout, bounds.x1, bounds.y1).map_or(x, |p| p.0);
        let inset = layout::MARGIN.min(((self.view.width - (right - x)) / 2.).max(0.));
        let left = self
            .view
            .x
            .clamp((right + inset - self.view.width).min(x - inset), x - inset);
        self.scroll_to(left, y - self.view.height / 3.0);
        if !continuing
            && (before != self.view || previous_arrangement != self.layout.page_area(page))
            && let Some(here) = here
        {
            self.record_jump(here);
        }
    }

    /// Whether the current match is still drawing its focus in.
    pub fn match_focusing(&self, now: std::time::Instant) -> bool {
        self.search.current.is_some()
            && self.search.focused_at.is_some_and(|since| {
                now.saturating_duration_since(since) < crate::ui::reading::find_marks::FOCUS_TIME
            })
            && !crate::ui::motion::reduced()
    }

    /// The boxes of the search matches on `page` (one per line a match
    /// spans), with whether each belongs to the current match.
    pub fn page_matches(&self, page: usize) -> impl Iterator<Item = (Rect, bool)> + '_ {
        let range = self.search.page_range(page);
        let start = range.start;
        self.search
            .matches
            .range(range)
            .enumerate()
            .flat_map(move |(offset, (_, hit))| {
                let current = self.search.current == Some(start + offset);
                hit.quads.iter().map(move |quad| (quad.bounds(), current))
            })
    }
}
