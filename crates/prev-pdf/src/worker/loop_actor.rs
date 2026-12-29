use super::*;

impl DocumentThread {
    pub(super) fn new(
        document: Box<dyn Document>,
        engine: Arc<dyn Engine>,
        path: PathBuf,
        expected_stamp: Option<FileStamp>,
        shared_stamp: Arc<Mutex<Option<FileStamp>>>,
    ) -> Self {
        *shared_stamp.lock().unwrap_or_else(|e| e.into_inner()) = expected_stamp;
        Self {
            stopped: document.was_repaired().then_some(WriteStop::Repaired),
            document,
            figures: Default::default(),
            engine,
            path,
            expected_stamp,
            shared_stamp,
            password: None,
            displays: HashMap::new(),
            recent: VecDeque::new(),
            searches: VecDeque::new(),
            contents: None,
            contents_turn: false,
            words: ReadWords::default(),
            waiting: VecDeque::new(),
            in_front: Arc::default(),
            revision: 0,
            typing_on_disk: false,
            redacted: None,
            page_order_lost: false,
        }
    }

    pub(super) fn info(&self) -> Result<DocumentInfo> {
        self.figures
            .shared
            .access
            .get_or_init(|| self.document.figure_access());
        let count = self.document.page_count()?;
        let page_sizes = self.document.page_sizes()?;
        Ok(DocumentInfo {
            repaired: self.stopped == Some(WriteStop::Repaired),
            has_form: self.document.has_form(),
            page_sizes,
            page_labels: (0..count)
                .map(|index| self.document.page_label(index))
                .collect(),
            title: self.document.title(),
            outline: Vec::new(),
        })
    }

    fn display(&mut self, page: usize) -> Result<Arc<dyn PageDisplay>> {
        if let Some(display) = self.displays.get(&page) {
            let display = Arc::clone(display);
            self.recent.retain(|recent| *recent != page);
            self.recent.push_back(page);
            return Ok(display);
        }
        let display = self.document.display(page)?;
        self.displays.insert(page, Arc::clone(&display));
        self.recent.push_back(page);
        while self.recent.len() > DISPLAY_CACHE_PAGES {
            if let Some(oldest) = self.recent.pop_front() {
                self.displays.remove(&oldest);
            }
        }
        Ok(display)
    }

    /// Drops what was kept of every page, which no longer holds. A search
    /// still reading an old page adds its words to the old list.
    pub(super) fn forget_pages(&mut self) {
        self.displays.clear();
        self.recent.clear();
        self.words = ReadWords::default();
        if let Some(contents) = &mut self.contents {
            contents.read.clear();
        }
    }

    fn markup(&self, page: usize) -> Result<PageMarkup> {
        let (annotations, fields) = self.document.marks_and_fields(page)?;
        Ok(PageMarkup {
            annotations: annotations?,
            fields,
        })
    }

    /// Applies `edit` and every edit to the same page queued behind it, then
    /// reads the page back once. An eraser sends one for each stroke it cuts.
    fn edit_burst(
        &mut self,
        page: usize,
        edit: Edit,
        reply: oneshot::Sender<Result<Edited>>,
        queue: &mpsc::Receiver<Request>,
    ) {
        let mut done = vec![(self.edit(page, edit), reply)];
        loop {
            self.waiting.extend(queue.try_iter());
            let same = |next: &mut Request| matches!(next, Request::Edit(at, ..) if *at == page);
            let Some(Request::Edit(_, edit, reply)) = self.waiting.pop_front_if(same) else {
                break;
            };
            done.push((self.edit(page, *edit), reply));
        }
        if let Some(last) = done
            .iter_mut()
            .rev()
            .find_map(|(result, _)| result.as_mut().ok())
        {
            last.snapshot = Some(self.display(page).and_then(|display| {
                self.markup(page)
                    .map(|markup| EditedPage { display, markup })
            }));
        }
        for (result, reply) in done {
            let _ = reply.send(result);
        }
    }

    fn edit(&mut self, page: usize, edit: Edit) -> Result<Edited> {
        self.require_page_order()?;
        let mut removed = None;
        let mut other_pages = Vec::new();
        match &edit {
            Edit::Add(annotation, content) => {
                self.document
                    .add_annotation(page, annotation, content.as_ref())?
            }
            Edit::Update(annotation, content) => {
                self.document
                    .update_annotation(page, annotation, content.as_ref())?
            }
            Edit::Remove(id) => removed = Some(self.document.remove_annotation(page, id)?),
            Edit::Restore(removed) => self.document.restore_annotation(page, removed)?,
            Edit::RemoveForUndo(id, token) => {
                let object = self.document.remove_annotation(page, id)?;
                let _ = token.set(object.clone());
                removed = Some(object);
            }
            Edit::RestoreAfterRemoval(token) => {
                let object = token.get().ok_or_else(|| {
                    Error::Engine(
                        "the annotation could not be restored because removal failed".into(),
                    )
                })?;
                self.document.restore_annotation(page, object)?;
            }
            Edit::SetField { id, value } => {
                other_pages = self.document.set_field(page, *id, value)?
            }
        }
        other_pages.retain(|&p| p != page);
        self.displays
            .retain(|p, _| *p != page && !other_pages.contains(p));
        self.recent.retain(|p| self.displays.contains_key(p));
        let words = words::lock(&self.words).after(page, &other_pages);
        self.words = words;
        Ok(Edited {
            other_pages,
            page,
            snapshot: None,
            removed,
            revision: self.changed(),
        })
    }

    /// Undo completed operations in reverse order if a later page rejects
    /// the command (for example, a crop outside a smaller page).
    fn page_batch<T, U>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        apply: impl Fn(&mut dyn Document, T) -> Result<U>,
        rollback: impl Fn(&mut dyn Document, &U) -> Result<()>,
    ) -> Result<Vec<U>> {
        let mut completed = Vec::new();
        for item in items {
            match apply(self.document.as_mut(), item) {
                Ok(undo) => completed.push(undo),
                Err(error) => {
                    for undo in completed.iter().rev() {
                        if rollback(self.document.as_mut(), undo).is_err() {
                            return Err(self.lose_page_order());
                        }
                    }
                    return Err(error);
                }
            }
        }
        Ok(completed)
    }

    /// After a page change that fails, the window has the pages it had. Nothing
    /// more is written if the document's are not those, as the next mark would
    /// land on another, or if it is half redacted and would look finished.
    fn page_edit(&mut self, edit: PageEdit) -> Result<Restructured> {
        self.require_page_order()?;
        if let (PageEdit::ApplyRedactions, Some(stop)) = (&edit, self.stopped) {
            return Err(Error::WritesStopped(stop));
        }
        let before = self.document.page_count()?;
        match self.change_pages(edit) {
            Err(Error::WritesStopped(stop)) => Err(self.stop_edits(stop)),
            Err(_) if self.document.page_count() != Ok(before) => Err(self.lose_page_order()),
            result => result,
        }
    }

    fn change_pages(&mut self, edit: PageEdit) -> Result<Restructured> {
        // Page numbers change, so nothing cached by number holds.
        self.forget_pages();
        for search in self.searches.drain(..) {
            search.ticket.cancel();
        }
        let mapping = self.figures.prepare(self.document.as_ref(), &edit)?;
        let outcome = match edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => {
                let turns = quarter_turns.rem_euclid(4);
                self.page_batch(
                    pages,
                    |doc, page| doc.rotate_page(page, turns).map(|()| page),
                    |doc, &page| doc.rotate_page(page, -turns),
                )?;
                PageOutcome::Done
            }
            PageEdit::Remove(mut pages) => {
                pages.sort_unstable();
                pages.dedup();
                if pages.len() >= self.document.page_count()? {
                    return Err(Error::Engine("a document needs at least one page".into()));
                }
                let mut removed = self.page_batch(
                    pages.into_iter().rev(),
                    |doc, page| doc.remove_page(page).map(|removed| (page, removed)),
                    |doc, (page, removed)| doc.restore_page(*page, removed),
                )?;
                removed.reverse();
                PageOutcome::Removed(removed)
            }
            PageEdit::Restore(pages) => {
                self.page_batch(
                    pages,
                    |doc, (at, page)| doc.restore_page(at, &page).map(|()| at),
                    |doc, &at| doc.remove_page(at).map(|_| ()),
                )?;
                PageOutcome::Done
            }
            PageEdit::Reorder(order) => {
                let mut sorted = order.clone();
                sorted.sort_unstable();
                if order.len() != self.document.page_count()? || !crate::pages::is_identity(&sorted)
                {
                    return Err(Error::Engine(
                        "the page order does not match the document".into(),
                    ));
                }
                self.page_batch(
                    crate::pages::moves(&order),
                    |doc, (from, to)| doc.move_page(from, to).map(|()| (to, from)),
                    |doc, &(from, to)| doc.move_page(from, to),
                )?;
                PageOutcome::Done
            }
            PageEdit::InsertBlank { at, size } => {
                self.document.insert_blank_page(at, size)?;
                PageOutcome::Inserted { at, count: 1 }
            }
            PageEdit::Insert { at, bytes } => {
                let count = self.document.insert_document(at, &bytes)?;
                PageOutcome::Inserted { at, count }
            }
            PageEdit::Crop { pages, rect } => {
                let before = self.page_batch(
                    pages,
                    |doc, page| doc.crop_page(page, rect).map(|crop| (page, crop)),
                    |doc, (page, crop)| doc.set_crop_box(*page, crop).map(|_| ()),
                )?;
                PageOutcome::Cropped(before)
            }
            PageEdit::SetCrop(crops) => {
                let before = self.page_batch(
                    crops,
                    |doc, (page, crop)| doc.set_crop_box(page, &crop).map(|old| (page, old)),
                    |doc, (page, crop)| doc.set_crop_box(*page, crop).map(|_| ()),
                )?;
                PageOutcome::Cropped(before)
            }
            PageEdit::ApplyRedactions => PageOutcome::Redacted(self.redact()?),
        };
        // The edit succeeded. If the window cannot learn the new order,
        // even a matching page count no longer makes a save safe.
        self.figures
            .remap(self.document.as_ref(), mapping, &outcome);
        let info = self.info().map_err(|_| self.lose_page_order())?;
        Ok(Restructured {
            figures: self.figures.active.clone(),
            info,
            outcome,
            revision: self.changed(),
        })
    }

    pub(super) fn run(&mut self, requests: mpsc::Receiver<Request>) {
        loop {
            // Serve requests first; move a search on whenever the queue is
            // idle, Find and the contents by turns.
            self.waiting.extend(requests.try_iter());
            if let Some(request) = self.next_request() {
                self.handle(request, &requests);
                continue;
            }
            let request = match self.search_wait() {
                Some(wait) => requests.recv_timeout(wait),
                None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match request {
                Ok(request) => self.waiting.push_back(request),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => self.advance(),
            }
        }
    }

    /// The next step of Find or of the search for contents. With both under
    /// way neither waits for the other's end.
    pub(super) fn advance(&mut self) {
        let contents = self.contents.is_some() && self.contents_turn;
        self.contents_turn = !contents && !self.searches.is_empty();
        if self.contents_turn {
            self.advance_search();
        } else {
            self.advance_contents();
        }
    }

    /// The oldest request, unless a page in front is asked for behind others
    /// that are only read. Nothing passes an edit or a save.
    fn next_request(&mut self) -> Option<Request> {
        let in_front = self.in_front.lock().unwrap_or_else(|e| e.into_inner());
        let read = self.waiting.iter().map_while(|request| match request {
            Request::Display(page, _) | Request::Links(page, _) | Request::Markup(page, _) => {
                Some(*page)
            }
            _ => None,
        });
        let first = read
            .enumerate()
            .filter_map(|(at, page)| Some((in_front.iter().position(|&p| p == page)?, at)))
            .min();
        self.waiting.remove(first.map_or(0, |(_, at)| at))
    }

    /// How long the next step of a search waits for a request, if one is
    /// under way.
    fn search_wait(&self) -> Option<Duration> {
        let first_page_due =
            |contents: &ContentsSearch| contents.read.is_empty() && self.displays.is_empty();
        match &self.contents {
            _ if !self.searches.is_empty() => Some(Duration::ZERO),
            Some(contents) if first_page_due(contents) => Some(FIRST_PAGE_WAIT),
            Some(_) => Some(Duration::ZERO),
            None => None,
        }
    }

    /// Looks for the contents on one more page, and answers once they are
    /// known.
    fn advance_contents(&mut self) {
        let Some(mut contents) = self.contents.take() else {
            return;
        };
        contents.asked.retain(|reply| !reply.is_canceled());
        if contents.asked.is_empty() {
            return;
        }
        let outline = match self.document.outline_step(&mut contents.read) {
            Ok(None) => {
                self.contents = Some(contents);
                return;
            }
            Ok(Some(outline)) => Ok(outline),
            Err(error) => Err(error),
        };
        for reply in contents.asked {
            let _ = reply.send(outline.clone());
        }
    }

    pub(super) fn handle(&mut self, request: Request, queue: &mpsc::Receiver<Request>) {
        match request {
            Request::Authenticate(password, reply) => {
                let result = if self.document.authenticate(&password) {
                    self.password = Some(password);
                    self.info().map(Some)
                } else {
                    Ok(None)
                };
                let _ = reply.send(result);
            }
            Request::Display(page, reply) => {
                let _ = reply.send(self.display(page));
            }
            Request::Links(page, reply) => {
                let _ = reply.send(self.document.links(page));
            }
            Request::Outline(reply) => {
                let contents = self.contents.get_or_insert_with(|| ContentsSearch {
                    read: Vec::new(),
                    asked: Vec::new(),
                });
                contents.asked.push(reply);
            }
            Request::Markup(page, reply) => {
                let _ = reply.send(self.markup(page));
            }
            Request::AllAnnotations(reply) => {
                let result = self.document.page_count().map(|count| {
                    let mut pages = Vec::new();
                    for page in 0..count {
                        let annotations = self.document.annotations(page).unwrap_or_default();
                        if !annotations.is_empty() {
                            pages.push((page, annotations));
                        }
                    }
                    pages
                });
                let _ = reply.send(result);
            }
            Request::Edit(page, edit, reply) => {
                self.edit_burst(page, *edit, reply, queue);
            }
            Request::Figures(revision, map) => {
                self.figures.revision = revision;
                self.figures.active = map;
            }
            Request::Save(write, explicit, typing, reply) => {
                let _ = reply.send(self.save(write, explicit, typing));
            }
            Request::Rename(move_file, reply) => {
                let _ = reply.send(self.rename(move_file));
            }
            Request::StopWrites => {
                self.stopped.get_or_insert(WriteStop::Failed);
            }
            Request::DiskMatchesOpened(reply) => {
                let _ = reply.send(FileStamp::of_path(&self.path).ok() == self.expected_stamp);
            }
            Request::Pages(edit, reply) => {
                let _ = reply.send(self.page_edit(edit));
            }
            Request::Metadata(reply) => {
                let _ = reply.send(self.document.metadata());
            }
            Request::Lift(page, id, reply) => {
                let _ = reply.send(self.document.lift_annotation(page, &id));
            }
            Request::Draft(page, annotation, fresh, reply) => {
                let _ = reply.send(self.document.draft_annotation(page, &annotation, fresh));
            }
            Request::AnnotationLayer(page, reply) => {
                let _ = reply.send(self.document.annotation_layer(page));
            }
            Request::Extract(pages, reply) => {
                let _ = reply.send(self.extract_visible(&pages));
            }
            Request::Export(options, write, reply) => {
                let _ = reply.send(self.export(&options, write));
            }
            Request::EnhancedCopy(edits, write, reply) => {
                let _ = reply.send(self.enhanced_copy(edits, write));
            }
            Request::PrintCopy(reply) => {
                let _ = reply.send(self.print_copy());
            }
            Request::Search {
                view,
                origin,
                needle,
                ticket,
                events,
            } => {
                self.searches.retain(|s| {
                    let same = match (&s.view, &view) {
                        (None, None) => true,
                        (Some(a), Some(b)) => a.is(b),
                        _ => false,
                    };
                    if same {
                        s.ticket.cancel();
                    }
                    !s.ticket.is_cancelled() && !s.events.is_closed()
                });
                let total = self.document.page_count().unwrap_or(0);
                let origin = origin.min(total.saturating_sub(1));
                self.searches.push_back(ActiveSearch {
                    view,
                    letters: crate::find::letters(needle.chars()),
                    needle,
                    ticket,
                    events,
                    pages: (origin..total).chain((0..origin).rev()),
                    ahead: VecDeque::new(),
                    searched: 0,
                    total,
                });
            }
        }
    }

    /// Opens one more page for the search workers or, with enough of them
    /// waiting, takes the next page's result. Pages are reported in order.
    fn advance_search(&mut self) {
        let Some(mut search) = self.searches.pop_front() else {
            return;
        };
        if search.ticket.is_cancelled()
            || search.events.is_closed()
            || search.view.as_ref().is_some_and(Ticket::is_cancelled)
        {
            return;
        }
        let room = search.ahead.len() < SEARCH_AHEAD;
        if let Some(page) = room.then(|| search.pages.next()).flatten() {
            // Remember the page the reader asked about. A long background
            // sweep may fill free slots but must not push reading pages out.
            let first = search.searched == 0 && search.ahead.is_empty();
            let (sender, found) = mpsc::channel();
            search.ahead.push_back(found);
            let read = words::lock(&self.words).get(page);
            let passed = |words: &&Arc<PageWords>| !words.letters.contains(&search.letters);
            if let Some(words) = read.as_ref().filter(passed) {
                let _ = sender.send(Found {
                    page,
                    hits: Vec::new(),
                    needs_reading: words.needs_reading,
                });
            } else {
                let kept = read.as_ref().and_then(|words| words.text.clone());
                let text: Box<dyn FnOnce() -> Result<Arc<TextLayout>> + Send> = match kept {
                    Some(text) => Box::new(|| Ok(text)),
                    None => {
                        let display = if first || self.displays.len() < DISPLAY_CACHE_PAGES {
                            self.display(page)
                        } else if let Some(cached) = self.displays.get(&page) {
                            Ok(Arc::clone(cached))
                        } else {
                            self.document.display(page)
                        };
                        Box::new(|| display?.shared_text())
                    }
                };
                let needle = search.needle.clone();
                let words = read.is_none().then(|| Arc::clone(&self.words));
                drop(search_pool().submit(0, search.ticket.clone(), move || {
                    let Ok(text) = text() else {
                        let _ = sender.send(Found {
                            page,
                            hits: Vec::new(),
                            needs_reading: false,
                        });
                        return;
                    };
                    let hits = text.search(&needle);
                    let _ = sender.send(Found {
                        page,
                        needs_reading: text.needs_reading(!hits.is_empty()),
                        hits,
                    });
                    if let Some(words) = words {
                        let read = PageWords::read(text);
                        words::lock(&words).insert(page, read);
                    }
                }));
            }
        } else if let Some(next) = search.ahead.pop_front() {
            // An edit or a page to show goes ahead of a slow page.
            match next.recv_timeout(SEARCH_WAIT) {
                Ok(found) => search.report(found),
                Err(RecvTimeoutError::Timeout) => search.ahead.push_front(next),
                Err(RecvTimeoutError::Disconnected) => {}
            }
        } else {
            let _ = search.events.unbounded_send(SearchEvent::Finished);
            return;
        }
        while let Some(found) = search.ahead.front().and_then(|next| next.try_recv().ok()) {
            search.ahead.pop_front();
            search.report(found);
        }
        self.searches.push_back(search);
    }
}

impl ActiveSearch {
    fn report(&mut self, found: Found) {
        self.searched += 1;
        let page = found.page;
        if !found.hits.is_empty() {
            let _ = self.events.unbounded_send(SearchEvent::Matches {
                page,
                hits: found.hits,
            });
        }
        if found.needs_reading {
            let _ = self
                .events
                .unbounded_send(SearchEvent::NeedsReading { page });
        }
        let _ = self.events.unbounded_send(SearchEvent::Progress {
            searched: self.searched,
            total: self.total,
        });
    }
}
