use super::*;

impl PdfViewer {
    pub fn update(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        let previous = self.view;
        let page_count = self.page_count();
        let retry_steps = self.search.pending_steps != 0
            && matches!(
                &message,
                PdfMessage::SearchEvent(
                    _,
                    SearchEvent::Matches { .. }
                        | SearchEvent::Progress { .. }
                        | SearchEvent::Finished
                ) | PdfMessage::SearchOcrPage { .. }
                    | PdfMessage::SearchOcrPatch { .. }
                    | PdfMessage::SearchOcrFinished(_)
                    | PdfMessage::Fresh(..)
            );
        let may_focus = retry_steps
            || (self.search.select_first
                && self.search.current.is_none()
                && !self.search.matches.is_empty()
                && matches!(
                    &message,
                    PdfMessage::SearchEvent(_, SearchEvent::Progress { .. })
                ));
        let reading_input = !self.edit.image_mode
            && (may_focus
                || matches!(
                    &message,
                    PdfMessage::UserViewChanged(_)
                        | PdfMessage::Zoom(_)
                        | PdfMessage::SetMode(_)
                        | PdfMessage::GoTo { .. }
                        | PdfMessage::Show { .. }
                        | PdfMessage::Back
                        | PdfMessage::Forward
                        | PdfMessage::FollowLink(_)
                        | PdfMessage::OpenPeek
                        | PdfMessage::Release { .. }
                        | PdfMessage::NextPage
                        | PdfMessage::PreviousPage
                        | PdfMessage::ScrollBy { .. }
                        | PdfMessage::ChooseMatch { .. }
                        | PdfMessage::NextMatch
                        | PdfMessage::PreviousMatch
                        | PdfMessage::SearchEvent(_, SearchEvent::Matches { .. })
                ));
        let before_place = reading_input.then(|| self.reading_place()).flatten();
        let restoring = self.place_to_restore.is_some();
        let reply = matches!(message, PdfMessage::Fresh(..));
        let mut task = self.handle_message(message);
        // Nothing covers the old words but a picture of the page without
        // them. One that failed waits for something else to happen.
        if !reply && self.edit.text.is_some() {
            task = Task::batch([task, self.typing_background()]);
        }
        if retry_steps && self.search.pending_steps != 0 {
            task = Task::batch([task, self.step_match(0)]);
        }
        self.settle_across();
        let cause = std::mem::take(&mut self.page_cause);
        self.settle_page(cause, previous);
        if reading_input && !restoring {
            let place = self.reading_place();
            if place != before_place {
                self.reading_place_change = place;
            }
        }
        if self.page_count() < page_count {
            self.prune_history_after_removal();
        }
        task
    }

    fn handle_message(&mut self, message: PdfMessage) -> Task<PdfMessage> {
        // Arrow keys and edge scrolling move a little and often; they and
        // the hand are followed as they go. Page Down is a step.
        if let PdfMessage::ScrollBy { dy, .. } = &message
            && dy.abs() > 0.5 * self.view.height
        {
            self.moved(PageMove::Stepped);
        } else if matches!(
            &message,
            PdfMessage::UserViewChanged(_)
                | PdfMessage::ScrollBy { .. }
                | PdfMessage::EdgeScroll
                | PdfMessage::Press { .. }
                | PdfMessage::Zoom(Zoom::By { .. })
        ) {
            self.moved(PageMove::Still);
        }
        match message {
            PdfMessage::CanvasView(mut view) => {
                // A wheel delta and its redraw may be delivered in one batch.
                // Keep any precise axis the scroller has already reported.
                let drawn = self.view.drawn();
                if drawn.x == view.x {
                    view.x = self.view.x;
                }
                if drawn.y == view.y {
                    view.y = self.view.y;
                }
                if self.is_stale_pre_scroll(&view) {
                    return Task::none();
                }
                self.handle_message(PdfMessage::ViewChanged(view))
            }
            PdfMessage::UserViewChanged(mut view) => {
                if self.locks.horizontal {
                    view.x = self.view.x;
                }
                if self.locks.vertical {
                    view.y = self.view.y;
                }
                self.search.cancel_pending_jump();
                self.pending_scroll_to = None;
                self.zoom_anchor = None;
                self.apply_view_changed(view)
            }
            PdfMessage::ViewChanged(view) => {
                if std::mem::take(&mut self.returning) {
                    // The scroll it stood for went to a page out of sight.
                    self.pending_scroll_to = None;
                    if self.place_to_restore.is_none() {
                        return self.returned(view);
                    }
                }
                if self.is_stale_pre_scroll(&view) {
                    return Task::none();
                }
                self.apply_view_changed(view)
            }
            PdfMessage::DeviceScale(scale) => {
                self.device_scale = scale;
                self.schedule()
            }
            PdfMessage::DisplayReady(page, display) => {
                let Some(SharedDisplay(display)) = display else {
                    self.displays_requested.remove(&page);
                    self.thumbnails_waiting.remove(&page);
                    self.copy_failed(page);
                    return Task::none();
                };
                // A page an edit has replaced meanwhile keeps the edited
                // look: this parse is of the page before it.
                self.displays_requested.remove(&page);
                let display = Arc::clone(self.displays.entry(page).or_insert(display));
                self.touch_display(page);
                let copy_text = if self
                    .pending_uses
                    .iter()
                    .any(|(copy, _)| copy.pages().contains(&page))
                {
                    self.request_text(page, &display)
                } else {
                    Task::none()
                };
                let thumbnail = if self.thumbnails_waiting.remove(&page) {
                    // One no longer shown is drawn after what is in view.
                    let shown = self.thumbnail_pages.contains(&page);
                    let priority = if shown { 12 } else { TEXT_PRIORITY - 1 };
                    self.request_preview(page, &display, priority)
                } else {
                    Task::none()
                };
                let peek = if self
                    .peek
                    .as_ref()
                    .is_some_and(|peek| peek.page == page && peek.image.is_none())
                {
                    self.render_peek(&display)
                } else {
                    Task::none()
                };
                let manual_ocr = if self.ocr_manual_waiting.remove(&page) {
                    self.request_ocr(page, &display, true)
                } else {
                    Task::none()
                };
                Task::batch([copy_text, thumbnail, peek, manual_ocr, self.schedule()])
            }
            PdfMessage::OverviewsReady(ready) => self.overviews_ready(ready),
            // A preview of the page from before an edit does not replace
            // the edited one, nor count as it.
            PdfMessage::PreviewReady(page, generation, _)
                if generation != self.generation(page) =>
            {
                Task::none()
            }
            PdfMessage::PreviewReady(page, generation, handle) => {
                self.previews_requested.remove(&page);
                if let Some(handle) = handle {
                    crate::memory_budget::incoming(crate::memory_budget::size(&handle));
                    self.previews.insert(page, handle);
                    self.trim_page_caches();
                    self.previews_stale.remove(&page);
                }
                // Its tiles waited for this answer, even for a failure.
                if !self.screen_edits(page).is_empty()
                    && self.sharpened.insert(page, generation) != Some(generation)
                {
                    return self.schedule();
                }
                Task::none()
            }
            PdfMessage::TileReady(key, ticket, result) => {
                self.tile_ready(key, &ticket, result);
                Task::none()
            }
            PdfMessage::TextReady(page, read_from, text, ticket) => {
                // A cancelled worker can still deliver an answer, including
                // a failure, after the same page has been requested again.
                let asked = ticket.is_some();
                if let Some(ticket) = ticket {
                    if !self
                        .texts_requested
                        .get(&page)
                        .is_some_and(|t| t.is(&ticket))
                    {
                        return Task::none();
                    }
                    self.texts_requested.remove(&page);
                }
                self.text_ready(page, &read_from, text, asked)
            }
            PdfMessage::OcrReady {
                page,
                read_from,
                result,
                manual,
                ticket,
            } => self.ocr_ready(page, &read_from, result, manual, &ticket),
            PdfMessage::RecognizePageText(page) => self.recognize_page_text(page),
            PdfMessage::UseNativePageText(page) => self.use_native_page_text(page),
            PdfMessage::SearchOcrPage {
                generation,
                page,
                text,
                matches,
                scanned,
                total,
            } => {
                self.search_ocr_page(generation, page, text, matches, scanned, total);
                Task::none()
            }
            PdfMessage::SearchOcrPatch {
                generation,
                page,
                read_from,
                patch,
                matches,
                scanned,
                total,
            } => {
                // The pages are as they were when it was read (see `Fresh`).
                // Read for this search, it counts, even when the window
                // holds another parse of the page than the reader did (a
                // turn of another page makes the reader parse every page
                // again). Read for an earlier search, it counts if it is of
                // the very page the window shows.
                let current_display = generation == self.search.generation
                    || self
                        .displays
                        .get(&page)
                        .is_none_or(|d| Arc::ptr_eq(d, &read_from.0));
                if generation == self.search.generation {
                    self.search.ocr_scanning = Some((scanned, total));
                }
                if current_display {
                    // Kept for the page as it still is, so no later search
                    // reads it again: its words must count for the search
                    // running now, even when the reading was started by an
                    // earlier one (a turn of another page runs Find again
                    // while a slow reading is on its way).
                    let matches = if generation == self.search.generation {
                        matches
                    } else if self.search.query.trim().is_empty() {
                        Vec::new()
                    } else {
                        patch.search(&self.search.query)
                    };
                    self.ocr_attempted.insert(page);
                    if generation == self.search.generation {
                        self.search.ocr_done.insert(page);
                    }
                    self.ocr_patches.insert(page, patch);
                    self.append_patch_matches(page, matches);
                    self.select_first_when_settled();
                }
                Task::none()
            }
            PdfMessage::SearchOcrSkipped {
                generation,
                page,
                failed,
            } => {
                if generation == self.search.generation
                    && let Some((done, _)) = &mut self.search.ocr_scanning
                {
                    self.search.ocr_done.insert(page);
                    if failed {
                        self.search.unread.push(page);
                    }
                    *done = self.search.ocr_done.len();
                }
                Task::none()
            }
            PdfMessage::SearchOcrFinished(generation) => {
                if generation == self.search.generation {
                    self.search.ocr_scanning = None;
                    self.select_first_when_settled();
                    self.settle_resume();
                    if let Some(warning) = self.search.unread_warning() {
                        self.requests.push(Request::Notice(warning));
                    }
                }
                Task::none()
            }
            PdfMessage::LinksReady(page, links) => {
                self.links.insert(page, links);
                Task::none()
            }
            PdfMessage::Zoom(_) if self.locks.zoom => Task::none(),
            PdfMessage::Zoom(zoom) => self.zoom(zoom),
            PdfMessage::ZoomStill => self.zoom_still(),
            PdfMessage::SetMode(mode) => {
                self.zoom_anchor = None;
                self.mode = mode;
                self.keep_position(false);
                self.schedule()
            }
            PdfMessage::GoTo { page, point } => {
                self.zoom_anchor = None;
                self.jump(page, point)
            }
            PdfMessage::Peek { x, y } => self.start_peek(x, y),
            PdfMessage::PeekReady(generation, image) => {
                if let Some(peek) = &mut self.peek
                    && peek.generation == generation
                {
                    match image {
                        Some(image) => {
                            crate::memory_budget::incoming(crate::memory_budget::size(&image));
                            peek.image = Some(image);
                        }
                        None => self.peek = None,
                    }
                }
                Task::none()
            }
            PdfMessage::OpenPeek => match self.peek.take() {
                Some(peek) => self.follow_page_link(peek.page, peek.point),
                None => Task::none(),
            },
            PdfMessage::Unpeek => {
                self.peek = None;
                Task::none()
            }
            PdfMessage::Back => self.travel(true),
            PdfMessage::Forward => self.travel(false),
            PdfMessage::Show { page, point, fit } => self.show(page, point, fit),
            PdfMessage::NextPage => self.step_page(1),
            PdfMessage::PreviousPage => self.step_page(-1),
            PdfMessage::ScrollBy { dx, dy } => {
                self.search.cancel_pending_jump();
                self.zoom_anchor = None;
                self.pending_scroll_to = None;
                let (dx, dy) = self.locks.filter(dx, dy);
                self.scroll_by(dx, dy);
                self.schedule()
            }
            PdfMessage::CancelPress => {
                self.press = None;
                self.pressed_link = None;
                self.edge = None;
                self.edit.drag = None;
                self.finish_circle_erase()
            }
            PdfMessage::FollowLink(target) => self.follow_link(target),
            PdfMessage::Press { x, y, clicks, link } => {
                self.search.cancel_pending_jump();
                self.zoom_anchor = None;
                self.press(x, y, clicks, link)
            }
            PdfMessage::Drag { x, y } => {
                if let Some(task) = self.erase_drag(x, y) {
                    return task;
                }
                self.drag(x, y);
                self.edge = self.edge_scrolls().then_some((x, y));
                Task::batch([self.request_draft(), self.start_edge_scroll()])
            }
            PdfMessage::EdgeScroll => {
                self.edge_ticking = false;
                self.edge_scroll()
            }
            PdfMessage::Release { x, y } => {
                self.edge = None;
                self.release(x, y)
            }
            PdfMessage::Shift(shift) => {
                self.shift = shift;
                self.request_draft()
            }
            PdfMessage::Command(command) => {
                self.command = command;
                Task::none()
            }
            PdfMessage::Panning(panning) => {
                self.panning = panning;
                Task::none()
            }
            PdfMessage::MarkupReady(page, markup) => {
                match markup {
                    // A page an edit has changed meanwhile keeps the notes
                    // and fields the edit gave it: this read is of the page
                    // before it.
                    Some(markup) => {
                        self.markup.entry(page).or_insert_with(|| markup.into());
                    }
                    None => {
                        self.markup_requested.remove(&page);
                    }
                }
                Task::none()
            }
            PdfMessage::Edited(sent, result) => self.edited(sent, result),
            PdfMessage::Editing(message) => self.editing(message),
            PdfMessage::SearchChanged(query) => self.start_search(query, true),
            PdfMessage::CachedHits(generation, hits) => {
                if generation == self.search.generation {
                    for hit in hits {
                        self.append_cached(hit);
                    }
                }
                Task::none()
            }
            PdfMessage::SearchEvent(generation, event) => self.search_event(generation, event),
            PdfMessage::ChooseMatch {
                generation,
                page,
                hit,
            } => {
                if generation != self.search.generation || self.page_change_pending() {
                    return Task::none();
                }
                let Some(index) = self
                    .search
                    .page_range(page)
                    .find(|&i| self.search.matches[i].1.quads == hit.quads)
                else {
                    return Task::none();
                };
                let preview = self.search.preview;
                self.search.cancel_pending_jump();
                self.search.preview = preview;
                self.select_match(index);
                self.search.preview = None;
                self.schedule()
            }
            PdfMessage::NextMatch => self.step_match(1),
            PdfMessage::PreviousMatch => self.step_match(-1),
            PdfMessage::Fresh(revision, message)
                if revision.alive.is(&self.alive)
                    && revision.pages == self.epoch
                    && revision.read.is_none_or(|(p, order)| {
                        self.edits_shown.get(&p).copied().unwrap_or_default() == order
                    })
                    && revision
                        .pictures
                        .as_ref()
                        .is_none_or(|ticket| ticket.is(&self.pictures)) =>
            {
                // The picture of a moving mark has a second asynchronous
                // step. A late allocation must not attach to the next move
                // of the same mark after a change of paper.
                use editing::EditMessage::{Drafted, Lifted};
                if revision.pictures.is_some()
                    && matches!(*message, PdfMessage::Editing(Lifted(..) | Drafted(..)))
                {
                    self.handle_message(*message)
                        .map(move |reply| PdfMessage::Fresh(revision.clone(), Box::new(reply)))
                } else {
                    self.handle_message(*message)
                }
            }
            PdfMessage::Fresh(revision, message) => {
                if let PdfMessage::Editing(editing::EditMessage::LoupeRendered(render)) = *message
                    && revision.alive.is(&self.alive)
                {
                    self.loupe_missed(*render);
                }
                Task::none()
            }
            PdfMessage::Restructured(sent, result) => {
                self.zoom_anchor = None;
                self.restructured(sent, result)
            }
        }
    }

    /// Whether `view` is a stale pre-scroll report arriving before an
    /// in-flight zoom `Request::ScrollTo` has been applied by the scroller.
    fn is_stale_pre_scroll(&mut self, view: &Area) -> bool {
        let Some((_, to)) = self.pending_scroll_to else {
            return false;
        };
        let at_target = (view.width, view.height) == (self.view.width, self.view.height)
            && (view.x - to.0).abs() <= 1.5
            && (view.y - to.1).abs() <= 1.5;
        if !at_target && self.has_stale_canvas_view(view) {
            return true;
        }
        self.pending_scroll_to = None;
        if !at_target {
            // A resize, an explicit scroll or a test fixture.
            self.zoom_anchor = None;
        }
        false
    }

    /// The scroller's first report since the tab shows again. Where it missed
    /// a scroll, the page goes back to the place every command acts on.
    fn returned(&mut self, mut view: Area) -> Task<PdfMessage> {
        if (view.x - self.view.x).abs() <= 1.5 && (view.y - self.view.y).abs() <= 1.5 {
            (view.x, view.y) = (self.view.x, self.view.y);
            if view == self.view {
                // What lies ahead was given up when the tab was left.
                return self.schedule();
            }
        } else {
            self.carry_place();
        }
        self.apply_view_changed(view)
    }

    pub(in crate::pdf) fn has_stale_canvas_view(&self, view: &Area) -> bool {
        let Some((from, to)) = self.pending_scroll_to else {
            return false;
        };
        (view.width, view.height) == (self.view.width, self.view.height)
            && (view.x - from.0).abs() <= 1.5
            && (view.y - from.1).abs() <= 1.5
            && ((from.0 - to.0).abs() > 1.5 || (from.1 - to.1).abs() > 1.5)
    }

    fn apply_view_changed(&mut self, mut view: Area) -> Task<PdfMessage> {
        // Reports queued before the scroller took the move `settle_across`
        // asked for still carry the x from before it.
        if let Some((stale, asked)) = self.across_scroll {
            if (view.x - stale).abs() <= 0.5 && (view.x - asked).abs() > 0.5 {
                view.x = asked;
            } else {
                self.across_scroll = None;
            }
        }
        if let Some(place) = self.place_to_restore.take()
            && place.page < self.page_count()
        {
            self.view = view;
            self.restore_place(place);
            // The canvas and scrollable can both have queued their
            // pre-layout offsets. Acknowledge the new position before
            // accepting the old one again, just as after a zoom.
            self.pending_scroll_to = Some(((view.x, view.y), (self.view.x, self.view.y)));
            return self.schedule();
        }
        self.carried_fit = None;
        let resized = (view.width, view.height) != (self.view.width, self.view.height);
        let keep_left = resized && view.x == 0.0 && self.can_keep_place();
        self.note_scroll(&view, resized);
        self.view = view;
        if let Some((zoom, fraction)) = self.pending_view.take() {
            self.center_on(zoom, fraction);
            return self.schedule();
        }
        if resized {
            self.zoom_anchor = None;
            self.keep_position(keep_left);
        }
        self.schedule()
    }
}
