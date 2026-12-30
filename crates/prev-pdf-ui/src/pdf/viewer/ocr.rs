use super::*;

use std::collections::hash_map::Entry;
use std::sync::{OnceLock, Weak};

/// A recognized page's letters, kept as long as its layout. Native text has
/// its own index on the document's worker.
#[derive(Default)]
pub(super) struct IndexedWords {
    text: Weak<TextLayout>,
    letters: Arc<OnceLock<String>>,
}

/// A page Apple's reader is reading, or that waits for its turn there.
pub(in crate::pdf) struct Reading {
    pub(in crate::pdf) wanted: Ticket,
    /// By a person: scrolling past does not give it up.
    pub(super) asked: bool,
}

#[derive(Debug, Clone)]
pub struct CachedHit {
    page: usize,
    patch: bool,
    text: Arc<TextLayout>,
    hits: Vec<Hit>,
}

type Unsearched = (usize, bool, Arc<TextLayout>, Arc<OnceLock<String>>);

/// Searches the recognized pages out of view, off the main thread.
pub(super) fn search_later(
    mut later: Vec<Unsearched>,
    query: &str,
    ticket: &Ticket,
) -> Vec<CachedHit> {
    let needle = prev_pdf::find::letters(query.chars());
    later.sort_unstable_by_key(|(page, patch, ..)| (*page, *patch));
    later
        .into_iter()
        .take_while(|_| !ticket.is_cancelled())
        .filter(|(.., text, letters)| letters.get_or_init(|| text.letters()).contains(&needle))
        .map(|(page, patch, text, _)| CachedHit {
            page,
            patch,
            hits: text.search(query),
            text,
        })
        .filter(|found| !found.hits.is_empty())
        .collect()
}

impl PdfViewer {
    /// Matches recognized pages in view at once, and gives back the others.
    pub(super) fn search_visible_ocr(&mut self, query: &str) -> Vec<Unsearched> {
        let visible = self.layout.visible_pages(&self.view);
        let (mut now, mut later) = (Vec::new(), Vec::new());
        self.ocr_index
            .retain(|_, index| index.text.strong_count() != 0);
        let pages = self
            .ocr_pages
            .iter()
            .filter_map(|&p| Some((p, false, self.texts.get(&p)?)))
            .chain(self.ocr_patches.iter().map(|(&p, text)| (p, true, text)));
        for (page, patch, text) in pages {
            if visible.contains(&page) || page == self.search.origin_page {
                now.push(CachedHit {
                    page,
                    patch,
                    text: text.clone(),
                    hits: text.search(query),
                });
                continue;
            }
            let index = self.ocr_index.entry((page, patch)).or_default();
            let weak = Arc::downgrade(text);
            if !index.text.ptr_eq(&weak) {
                *index = IndexedWords {
                    text: weak,
                    ..Default::default()
                };
            }
            later.push((page, patch, text.clone(), index.letters.clone()));
        }
        for found in now {
            self.append_cached(found);
        }
        later
    }

    pub(super) fn append_cached(&mut self, found: CachedHit) {
        let CachedHit { page, patch, .. } = found;
        let kept = if patch {
            &self.ocr_patches
        } else {
            &self.texts
        };
        if !kept
            .get(&page)
            .is_some_and(|text| Arc::ptr_eq(text, &found.text))
        {
            return;
        }
        if patch {
            self.append_patch_matches(page, found.hits);
        } else if self.ocr_pages.contains(&page) && !self.search.matched_pages.contains(&page) {
            self.append_recognized_matches(page, found.hits);
        }
    }

    pub(super) fn cancel_text_requests(&mut self) {
        for (_, ticket) in self.texts_requested.drain() {
            ticket.cancel();
        }
    }

    /// Gives up the turns of the pages waiting for Apple's reader, which every
    /// window shares. The pages are read again when next in view.
    pub(super) fn cancel_readings(&mut self) {
        for (page, reading) in self.ocr_in_flight.drain() {
            reading.wanted.cancel();
            self.ocr_attempted.remove(&page);
        }
    }

    pub(super) fn cancel_text(&mut self, page: usize) {
        if let Some(ticket) = self.texts_requested.remove(&page) {
            ticket.cancel();
        }
    }

    pub(super) fn request_text(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
    ) -> Task<PdfMessage> {
        if self.zooming.is_some()
            || self.texts.contains_key(&page)
            || self.texts_requested.contains_key(&page)
        {
            return Task::none();
        }
        let ticket = Ticket::new();
        self.texts_requested.insert(page, ticket.clone());
        let read_from = SharedDisplay(Arc::clone(display));
        let receiver = background_pool().text(Arc::clone(display), TEXT_PRIORITY, ticket.clone());
        self.current(receiver, move |result| {
            PdfMessage::TextReady(
                page,
                read_from,
                result.ok().and_then(Result::ok),
                Some(ticket),
            )
        })
    }

    /// Takes in a page's text, if read from the page as it now shows:
    /// text read from a page since edited is not kept, whatever order the
    /// replies came in. An edit ends the request for its page's text, so the
    /// answer to one still `asked` for counts, even if the parsed page was
    /// let go meanwhile: a long Copy reads more pages than are held.
    pub(super) fn text_ready(
        &mut self,
        page: usize,
        read_from: &SharedDisplay,
        text: Option<Arc<TextLayout>>,
        asked: bool,
    ) -> Task<PdfMessage> {
        let shown = asked
            || self
                .displays
                .get(&page)
                .is_some_and(|display| Arc::ptr_eq(display, &read_from.0));
        if !shown {
            // Read from the page before an edit: a Copy waiting for it asks
            // again for the edited page's text.
            return self.use_waiting_text();
        }
        match text {
            Some(text) => {
                let looks_scanned = crate::pdf::ocr::looks_scanned(&text);
                self.native_texts.insert(page, Arc::clone(&text));
                // Keep manual OCR text if the user already recognized this page.
                if !self.ocr_pages.contains(&page) {
                    self.texts.insert(page, text);
                }
                let ocr_task = if looks_scanned
                    && self.live_text_enabled
                    && !self.ocr_forced_native.contains(&page)
                    && !self.ocr_attempted.contains(&page)
                    && self.is_near_visible(page)
                {
                    let display = Arc::clone(&read_from.0);
                    self.request_ocr(page, &display, false)
                } else {
                    Task::none()
                };
                return Task::batch([ocr_task, self.use_waiting_text()]);
            }
            None => {
                // The page as it shows could not be read: asking again
                // would fail again.
                self.copy_failed(page);
            }
        }
        self.use_waiting_text()
    }

    pub fn set_live_text_enabled(&mut self, enabled: bool) -> Task<PdfMessage> {
        if self.live_text_enabled == enabled {
            return Task::none();
        }
        self.live_text_enabled = enabled;
        if enabled {
            return self.schedule();
        }
        for reading in self.ocr_in_flight.values().filter(|reading| !reading.asked) {
            reading.wanted.cancel();
        }
        Task::none()
    }

    pub fn is_page_ocr(&self, page: usize) -> bool {
        self.ocr_pages.contains(&page)
    }

    pub fn page_has_native_text(&self, page: usize) -> bool {
        self.native_texts
            .get(&page)
            .is_some_and(|layout| !layout.is_empty())
    }

    pub(super) fn is_near_visible(&self, page: usize) -> bool {
        let visible = self.layout.visible_pages(&self.view);
        if visible.is_empty() {
            return page == self.current;
        }
        let first = visible.iter().copied().min().unwrap_or(self.current);
        let last = visible.iter().copied().max().unwrap_or(self.current);
        page >= first.saturating_sub(1) && page <= last + 1
    }

    pub(super) fn should_auto_ocr(&self, page: usize) -> bool {
        self.live_text_enabled
            && !self.ocr_forced_native.contains(&page)
            && !self.ocr_attempted.contains(&page)
            && !self.ocr_pages.contains(&page)
            && self
                .native_texts
                .get(&page)
                .is_some_and(|text| crate::pdf::ocr::looks_scanned(text))
    }

    pub(super) fn request_ocr(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
        manual: bool,
    ) -> Task<PdfMessage> {
        if let Some(reading) = self.ocr_in_flight.get_mut(&page) {
            // A person's wish keeps the reading, or follows one given up.
            if manual {
                if reading.wanted.is_cancelled() {
                    self.ocr_manual_waiting.insert(page);
                } else {
                    reading.asked = true;
                }
            }
            return Task::none();
        }
        if self.zooming.is_some() || self.ocr_in_flight.len() >= 2 {
            if manual {
                self.ocr_manual_waiting.insert(page);
            }
            return Task::none();
        }
        if !manual && self.ocr_attempted.contains(&page) {
            return Task::none();
        }
        let wanted = Ticket::new();
        let reading = Reading {
            wanted: wanted.clone(),
            asked: manual,
        };
        self.ocr_in_flight.insert(page, reading);
        self.ocr_attempted.insert(page);
        let ticket = wanted.clone();
        let read_from = SharedDisplay(Arc::clone(display));
        let display_for_thread = Arc::clone(display);
        let (sender, receiver) = iced::futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new()
            .name(format!("prev-pdf-ocr-{page}"))
            .spawn(move || {
                let page = &*display_for_thread;
                if let Some(result) = crate::pdf::ocr::recognize_wanted_page(page, &wanted) {
                    let _ = sender.send(result.map(Arc::new));
                }
            });
        self.current(receiver, move |result| PdfMessage::OcrReady {
            page,
            read_from,
            result: result.unwrap_or_else(|_| Err("Text recognition was stopped".to_owned())),
            manual,
            ticket,
        })
    }

    pub(super) fn recognize_page_text(&mut self, page: usize) -> Task<PdfMessage> {
        if page >= self.page_count() {
            return Task::none();
        }
        self.ocr_forced_native.remove(&page);
        self.ocr_attempted.remove(&page);
        self.ocr_wordless.remove(&page);
        if let Some(display) = self.displays.get(&page).cloned() {
            self.request_ocr(page, &display, true)
        } else {
            self.ocr_manual_waiting.insert(page);
            self.ensure_display(page)
        }
    }

    pub(super) fn use_native_page_text(&mut self, page: usize) -> Task<PdfMessage> {
        self.ocr_forced_native.insert(page);
        self.ocr_pages.remove(&page);
        if let Some(native) = self.native_texts.get(&page).cloned() {
            self.texts.insert(page, native);
        } else {
            self.texts.remove(&page);
            self.cancel_text(page);
        }
        if self
            .selection()
            .is_some_and(|sel| sel.anchor.0 == page || sel.focus.0 == page)
        {
            self.replace_selection(None);
        }
        self.schedule()
    }

    /// Page `page` as a person had it read, with `text` for the answer.
    #[cfg(test)]
    pub(in crate::pdf) fn recognized(
        &mut self,
        page: usize,
        text: Arc<TextLayout>,
    ) -> Task<PdfMessage> {
        let (ticket, asked) = (Ticket::new(), true);
        let wanted = ticket.clone();
        self.ocr_in_flight.insert(page, Reading { wanted, asked });
        self.update(PdfMessage::OcrReady {
            page,
            read_from: SharedDisplay(Arc::clone(&self.displays[&page])),
            result: Ok(text),
            manual: true,
            ticket,
        })
    }

    pub(super) fn ocr_ready(
        &mut self,
        page: usize,
        read_from: &SharedDisplay,
        result: Result<Arc<TextLayout>, String>,
        manual: bool,
        ticket: &Ticket,
    ) -> Task<PdfMessage> {
        let (given_up, asked) = match self.ocr_in_flight.entry(page) {
            Entry::Occupied(reading) if reading.get().wanted.is(ticket) => {
                let reading = reading.remove();
                (reading.wanted.is_cancelled(), reading.asked)
            }
            // The page changed since, and may be read anew by now.
            _ => return self.schedule(),
        };
        let shown = self
            .displays
            .get(&page)
            .is_some_and(|display| Arc::ptr_eq(display, &read_from.0));
        // One given up is read when the page is in view again.
        let unwanted = !asked && !self.live_text_enabled;
        if !shown
            || unwanted
            || self.ocr_forced_native.contains(&page)
            || (given_up && result.is_err())
        {
            self.ocr_attempted.remove(&page);
            return self.schedule();
        }
        match result {
            Ok(text) => {
                if text.is_empty() {
                    self.ocr_wordless.insert(page);
                    if manual {
                        self.requests.push(Request::Notice(format!(
                            "No text found on page {}",
                            page + 1
                        )));
                    }
                } else {
                    if !self.native_texts.contains_key(&page)
                        && let Some(existing) = self.texts.get(&page).cloned()
                    {
                        self.native_texts.insert(page, existing);
                    }
                    self.texts.insert(page, Arc::clone(&text));
                    self.ocr_pages.insert(page);
                    if self
                        .selection()
                        .is_some_and(|sel| sel.anchor.0 == page || sel.focus.0 == page)
                    {
                        self.replace_selection(None);
                    }
                    if !self.search.query.trim().is_empty()
                        && !self.search.matched_pages.contains(&page)
                    {
                        let matches = text.search(&self.search.query);
                        if !matches.is_empty() {
                            self.append_recognized_matches(page, matches);
                        }
                    }
                }
            }
            Err(error) => {
                if manual {
                    self.requests.push(Request::Notice(error));
                }
            }
        }
        let uses = self.use_waiting_text();
        Task::batch([uses, self.schedule()])
    }
}
