use super::*;

impl DocumentThread {
    pub(super) fn new(
        document: Box<dyn Document>,
        engine: Arc<dyn Engine>,
        path: PathBuf,
        expected_stamp: Option<FileStamp>,
        shared_stamp: Arc<Mutex<Option<FileStamp>>>,
    ) -> Self {
        *shared_stamp
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = expected_stamp;
        Self {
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
            edited: false,
            stopped: None,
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

    fn markup(&self, page: usize) -> Result<PageMarkup> {
        Ok(PageMarkup {
            annotations: self.document.annotations(page)?,
            fields: self.document.fields(page)?,
        })
    }

    fn edit(&mut self, page: usize, edit: Edit) -> Result<Edited> {
        let mut removed = None;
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
            Edit::SetField { id, value } => self.document.set_field(page, *id, value)?,
        }
        self.displays.remove(&page);
        self.recent.retain(|recent| *recent != page);
        let snapshot = self.display(page).and_then(|display| {
            Ok(EditedPage {
                display,
                markup: self.markup(page)?,
            })
        });
        // Radio groups and checkboxes can have widgets on other pages.
        // Keep ordinary text entry local. If the snapshot failed, play safe.
        if let Edit::SetField { id, .. } = edit {
            use crate::annotation::FieldKind;
            let field = snapshot
                .as_ref()
                .ok()
                .and_then(|saved| saved.markup.fields.iter().find(|field| field.id == id));
            if field.is_none_or(|f| matches!(f.kind, FieldKind::Radio | FieldKind::Checkbox)) {
                self.displays.retain(|&other, _| other == page);
                self.recent.retain(|&other| other == page);
            }
        }
        Ok(Edited {
            page,
            snapshot,
            removed,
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
                            self.stopped = Some(WriteStop::Failed);
                            return Err(Error::WritesStopped(WriteStop::Failed));
                        }
                    }
                    return Err(error);
                }
            }
        }
        Ok(completed)
    }

    fn page_edit(&mut self, edit: PageEdit) -> Result<Restructured> {
        // Page numbers change, so nothing cached by number holds.
        self.displays.clear();
        self.recent.clear();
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
            PageEdit::ApplyRedactions => PageOutcome::Redacted(self.document.apply_redactions()?),
        };
        self.figures.remap(mapping, &outcome);
        Ok(Restructured {
            figures: self.figures.active.clone(),
            info: self.info()?,
            outcome,
        })
    }

    pub(super) fn run(&mut self, requests: mpsc::Receiver<Request>) {
        loop {
            // Serve requests first; search one page whenever the queue is idle.
            let request = if !self.searches.is_empty() {
                match requests.recv_timeout(Duration::ZERO) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match requests.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                }
            };
            match request {
                Some(request) => self.handle(request),
                None => self.search_next_page(),
            }
        }
    }

    fn handle(&mut self, request: Request) {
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
                let _ = reply.send(self.document.outline());
            }
            Request::Markup(page, reply) => {
                let _ = reply.send(self.markup(page));
            }
            Request::AllAnnotations(reply) => {
                let result = self.document.page_count().and_then(|count| {
                    let mut pages = Vec::new();
                    for page in 0..count {
                        let annotations = self.document.annotations(page)?;
                        if !annotations.is_empty() {
                            pages.push((page, annotations));
                        }
                    }
                    Ok(pages)
                });
                let _ = reply.send(result);
            }
            Request::Edit(page, edit, reply) => {
                self.edited = true;
                let _ = reply.send(self.edit(page, *edit));
            }
            Request::Figures(revision, map) => {
                self.figures.revision = revision;
                self.figures.active = map;
            }
            Request::Save(write, explicit, reply) => {
                let _ = reply.send(self.save(write, explicit));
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
                self.edited = true;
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
                    needle,
                    ticket,
                    events,
                    pages: (origin..total).chain((0..origin).rev()),
                    searched: 0,
                    total,
                });
            }
        }
    }

    fn search_next_page(&mut self) {
        let Some(mut search) = self.searches.pop_front() else {
            return;
        };
        if search.ticket.is_cancelled()
            || search.events.is_closed()
            || search.view.as_ref().is_some_and(Ticket::is_cancelled)
        {
            return;
        }
        let Some(page) = search.pages.next() else {
            let _ = search.events.unbounded_send(SearchEvent::Finished);
            return;
        };
        search.searched += 1;
        // Remember the page the reader asked about. A long background
        // sweep may fill free slots but must not push reading pages out.
        let display = if search.searched == 1 || self.displays.len() < DISPLAY_CACHE_PAGES {
            self.display(page)
        } else if let Some(cached) = self.displays.get(&page) {
            Ok(Arc::clone(cached))
        } else {
            self.document.display(page)
        };
        let hits = display
            .as_ref()
            .ok()
            .and_then(|display| display.search(&search.needle).ok())
            .unwrap_or_default();
        let matched = !hits.is_empty();
        if matched {
            let _ = search
                .events
                .unbounded_send(SearchEvent::Matches { page, hits });
        }
        if display.is_ok_and(|display| display.needs_reading(matched).unwrap_or(false)) {
            let _ = search
                .events
                .unbounded_send(SearchEvent::NeedsReading { page });
        }
        let _ = search.events.unbounded_send(SearchEvent::Progress {
            searched: search.searched,
            total: search.total,
        });
        self.searches.push_back(search);
    }
}
