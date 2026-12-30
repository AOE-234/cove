//! Page editing in the viewer: the sidebar's page selection, page edits
//! sent to the document thread, and keeping every cache in step when page
//! numbers change.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use iced::Task;
use prev_pdf::engine::{Error, WriteStop};
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::pages;
use prev_pdf::worker::{PageEdit, PageOutcome, Restructured, flatten};

use super::editing::EditMessage;
use super::turning::{rotate_preview_handle, turned};
use super::{PdfMessage, PdfViewer, Redaction, Request, TileKey};
use crate::i18n::Describe;
use crate::pdf::history::{Change, Entry, Insertion, PageChange, Replay};

/// Page selection after a thumbnail click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Only this page, as a plain click.
    Only,
    /// Adds or removes this page, as Ctrl+click.
    Toggle,
    /// Every page from the last one picked, as Shift+click.
    Extend,
}

/// What to do once a page edit is back from the document thread.
#[derive(Debug, Clone)]
pub struct PagesSent {
    edit: PageEdit,
    /// Where the change went in the history; `None` for edits that are not
    /// undone, such as applying redactions.
    entry: Option<Entry>,
    replay: Option<Replay>,
    /// Pages to select afterwards, in the new numbering.
    select: Option<Vec<usize>>,
}

/// Where each page was before an edit, by its index after it: `None` for
/// pages the edit added.
fn slots(edit: &PageEdit, outcome: &PageOutcome, count: usize) -> Vec<Option<usize>> {
    let mut slots: Vec<Option<usize>> = (0..count).map(Some).collect();
    match edit {
        PageEdit::Remove(removed) => slots.retain(|page| !removed.contains(&page.unwrap_or(0))),
        PageEdit::Restore(restored) => {
            for (at, _) in restored {
                slots.insert((*at).min(slots.len()), None);
            }
        }
        PageEdit::Reorder(order) => slots = order.iter().copied().map(Some).collect(),
        PageEdit::InsertBlank { at, .. } | PageEdit::Insert { at, .. } => {
            let added = match outcome {
                PageOutcome::Inserted { count, .. } => *count,
                _ => 0,
            };
            let at = (*at).min(slots.len());
            slots.splice(at..at, std::iter::repeat_n(None, added));
        }
        PageEdit::Rotate { .. }
        | PageEdit::Crop { .. }
        | PageEdit::SetCrop(_)
        | PageEdit::ApplyRedactions => {}
    }
    slots
}

/// Pages, by their number before the edit, whose look it changed.
fn changed(edit: &PageEdit, count: usize) -> Vec<usize> {
    match edit {
        PageEdit::Rotate { pages, .. } | PageEdit::Crop { pages, .. } => pages.clone(),
        PageEdit::SetCrop(crops) => crops.iter().map(|(page, _)| *page).collect(),
        PageEdit::ApplyRedactions => (0..count).collect(),
        _ => Vec::new(),
    }
}

impl PdfViewer {
    /// The pages a page edit applies to: those selected in the sidebar,
    /// or the current page.
    pub fn target_pages(&self) -> Vec<usize> {
        if self.selected_pages.is_empty() {
            vec![self.current]
        } else {
            self.selected_pages.iter().copied().collect()
        }
    }

    pub fn pick_page(&mut self, page: usize, pick: Pick) {
        if page >= self.page_count() {
            return;
        }
        self.search.cancel_pending_jump();
        self.pinned_page = None;
        self.result_highlights.clear();
        let from = match pick {
            Pick::Only | Pick::Toggle => page,
            Pick::Extend => self
                .page_anchor
                .filter(|page| self.selected_pages.contains(page))
                .unwrap_or(self.current),
        };
        self.page_anchor = Some(from);
        match pick {
            Pick::Only => {
                self.selected_pages.clear();
                self.selected_pages.insert(page);
            }
            Pick::Toggle => {
                if !self.selected_pages.remove(&page) {
                    self.selected_pages.insert(page);
                }
                if self.selected_pages.is_empty() {
                    self.selected_pages.insert(page);
                }
            }
            Pick::Extend => {
                let (first, last) = (from.min(page), from.max(page));
                self.selected_pages.extend(first..=last);
            }
        }
    }

    pub fn select_all_pages(&mut self) {
        self.search.cancel_pending_jump();
        self.pinned_page = None;
        self.result_highlights.clear();
        self.selected_pages = (0..self.page_count()).collect();
    }

    /// Records a page change and makes it.
    pub fn change_pages(&mut self, change: PageChange) -> Task<PdfMessage> {
        let select = match &change {
            PageChange::Rotated { pages, .. } | PageChange::Cropped { pages, .. } => {
                Some(pages.clone())
            }
            _ => None,
        };
        self.record_page_change(change, select)
    }

    fn record_page_change(
        &mut self,
        change: PageChange,
        select: Option<Vec<usize>>,
    ) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        let erase = self.finish_circle_erase();
        let edit = change.forward();
        let entry = self.edit.history.record(Change::Pages(change));
        Task::batch([erase, self.send_pages(edit, Some(entry), select, None)])
    }

    /// A mark still under the pointer names its page by number, so the
    /// pages must hold still until it is let go.
    pub fn dragging_mark(&self) -> bool {
        use super::editing::Drag;
        !matches!(self.edit.drag, None | Some(Drag::Out { .. }))
    }

    pub fn page_change_pending(&self) -> bool {
        self.page_changes_in_flight > 0 || (self.edit.history.shared() && self.peer_changing_pages)
    }

    #[cfg(test)]
    pub fn rotate_pages(&mut self, quarter_turns: i32) -> Task<PdfMessage> {
        self.rotate_pages_at(quarter_turns, None)
    }

    pub(in crate::pdf) fn rotate_pages_at(
        &mut self,
        quarter_turns: i32,
        page: Option<usize>,
    ) -> Task<PdfMessage> {
        let pages = page.map_or_else(|| self.target_pages(), |page| vec![page]);
        let change = PageChange::Rotated {
            pages,
            quarter_turns,
        };
        if page.is_some() {
            // A click on a PDF page does not move the thumbnail selection.
            self.record_page_change(change, None)
        } else {
            self.change_pages(change)
        }
    }

    pub fn remove_pages(&mut self) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        let pages = self.target_pages();
        if pages.len() >= self.page_count() {
            self.requests
                .push(Request::Notice(crate::fl!("pages-at-least-one")));
            return Task::none();
        }
        self.change_pages(PageChange::Removed {
            pages,
            removed: None,
        })
    }

    /// Moves `moving` to the gap before page `to` (`page_count` for the
    /// end).
    pub fn move_pages(&mut self, moving: &[usize], to: usize) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        let order = pages::moved_order(self.page_count(), moving, to);
        if pages::is_identity(&order) {
            return Task::none();
        }
        let erase = self.finish_circle_erase();
        let went = pages::inverse(&order);
        let mut select: Vec<usize> = moving
            .iter()
            .filter_map(|page| went.get(*page))
            .copied()
            .collect();
        select.sort_unstable();
        let entry = self
            .edit
            .history
            .record(Change::Pages(PageChange::Reordered(order.clone())));
        Task::batch([
            erase,
            self.send_pages(PageEdit::Reorder(order), Some(entry), Some(select), None),
        ])
    }

    /// Where new pages go: after the selected or current page.
    pub fn insertion_point(&self) -> usize {
        self.target_pages().last().map_or(0, |page| page + 1)
    }

    /// Adds an empty page the size of the current one after it.
    pub fn insert_blank_page(&mut self) -> Task<PdfMessage> {
        let size = self
            .info
            .page_sizes
            .get(self.current)
            .copied()
            .unwrap_or(Size::new(612.0, 792.0));
        let at = self.insertion_point();
        self.change_pages(PageChange::Inserted {
            at,
            count: 0,
            source: Insertion::Blank(size),
            removed: None,
        })
    }

    /// Inserts the pages of a PDF at `at`.
    pub fn insert_document(&mut self, at: usize, bytes: Arc<Vec<u8>>) -> Task<PdfMessage> {
        self.change_pages(PageChange::Inserted {
            at: at.min(self.page_count()),
            count: 0,
            source: Insertion::Document(bytes),
            removed: None,
        })
    }

    /// A single insert command can contain several documents at one gap.
    pub(in crate::pdf) fn insert_documents(
        &mut self,
        at: usize,
        documents: Vec<Vec<u8>>,
    ) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        let at = at.min(self.page_count());
        let erase = self.finish_circle_erase();
        // The worker applies insertions at the same gap in reverse order.
        let tasks: Vec<_> = documents
            .into_iter()
            .rev()
            .map(|bytes| {
                let change = PageChange::Inserted {
                    at,
                    count: 0,
                    source: Insertion::Document(Arc::new(bytes)),
                    removed: None,
                };
                let edit = change.forward();
                let entry = self.edit.history.record(Change::Pages(change));
                self.send_pages(edit, Some(entry), None, None)
            })
            .collect();
        Task::batch(std::iter::once(erase).chain(tasks))
    }

    /// Goes up with every page change, so a page number kept from before one
    /// can be told apart.
    pub fn page_map(&self) -> u64 {
        self.epoch
    }

    /// Crops to the rectangular selection: every selected page when the
    /// selection's page is one of them, otherwise that page.
    pub fn crop_to_area(&mut self) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        let Some((page, rect)) = self.edit.area else {
            self.requests
                .push(Request::Notice(crate::fl!("pages-crop-needs-area")));
            return Task::none();
        };
        let pages = if self.selected_pages.contains(&page) {
            self.target_pages()
        } else {
            vec![page]
        };
        let task = self.change_pages(PageChange::Cropped {
            pages,
            rect,
            before: None,
        });
        if self.page_changes_in_flight != 0 {
            self.edit.area = None;
        }
        task
    }

    /// Applies every redaction mark for good. Once it is done the history is
    /// cleared: what was removed cannot come back.
    pub fn apply_redactions(&mut self) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        if self.sharpening.is_some() {
            self.requests.push(Request::Notice(
                "Wait for image sharpening to finish before redacting.".into(),
            ));
            return Task::none();
        }
        if !self.enhancements.is_empty() || self.figures_dirty() {
            self.requests.push(Request::Notice(
                "Restore the original images and save before redacting.".into(),
            ));
            return Task::none();
        }
        let erase = self.finish_circle_erase();
        Task::batch([
            erase,
            self.send_pages(PageEdit::ApplyRedactions, None, None, None),
        ])
    }

    pub(super) fn undo_pages(
        &mut self,
        edit: PageEdit,
        entry: Entry,
        replay: Replay,
    ) -> Task<PdfMessage> {
        self.send_pages(edit, Some(entry), None, Some(replay))
    }

    fn send_pages(
        &mut self,
        edit: PageEdit,
        entry: Option<Entry>,
        select: Option<Vec<usize>>,
        replay: Option<Replay>,
    ) -> Task<PdfMessage> {
        let block = if self.edit.text.is_some() || self.edit.field.is_some() {
            Some("Finish typing before changing pages.")
        } else if self.dragging_mark() {
            Some("Finish moving or drawing the mark before changing pages.")
        } else if self.edit.history.shared() && (self.peer_drafting || self.peer_changing_pages) {
            Some("Finish the edit in the other tab before changing pages.")
        } else if self.sharpening.is_some() {
            Some("Wait for image sharpening to finish before editing pages.")
        } else {
            None
        };
        if let Some(notice) = block {
            if let Some(entry) = entry {
                self.edit.history.failed(entry, replay);
            }
            self.requests.push(Request::Notice(notice.into()));
            return Task::none();
        }
        self.edits_sent = self.edit.history.number_edit();
        self.edits_in_flight += 1;
        self.page_changes_in_flight += 1;
        #[cfg(test)]
        crate::pdf::window::tests::trace_step(|| crate::pdf::history::Step::Pages(edit.clone()));
        let receiver = self.handle.pages(edit.clone());
        let sent = PagesSent {
            edit,
            entry,
            replay,
            select,
        };
        Task::perform(receiver, move |result| {
            PdfMessage::Restructured(sent.clone(), flatten(result))
        })
    }

    pub(super) fn restructured(
        &mut self,
        sent: PagesSent,
        result: Result<Restructured, Error>,
    ) -> Task<PdfMessage> {
        self.page_changes_in_flight = self.page_changes_in_flight.saturating_sub(1);
        self.edits_in_flight = self.edits_in_flight.saturating_sub(1);
        let pressed = if self.page_changes_in_flight == 0 || result.is_err() {
            self.edit.pressed_early.take()
        } else {
            None
        };
        let restructured = match result {
            Ok(restructured) => restructured,
            Err(error) => {
                if let Some(entry) = sent.entry {
                    self.edit.history.failed(entry, sent.replay);
                }
                if error == Error::WritesStopped(WriteStop::HalfRedacted) {
                    self.redaction = Redaction::Half;
                    self.requests.push(Request::HalfRedacted);
                    return Task::none();
                }
                let mut said = error.describe();
                if error == Error::WritesStopped(WriteStop::Failed) && !self.enhancements.is_empty()
                {
                    said += " A recovery copy will leave out image sharpening because the page order is uncertain.";
                }
                self.requests.push(Request::Notice(crate::fl!(
                    "pages-change-failed",
                    error = said
                )));
                return Task::none();
            }
        };
        if let Some(entry) = sent.entry {
            self.edit.history.page_outcome(entry, &restructured.outcome);
        }
        if matches!(restructured.outcome, PageOutcome::Redacted(0)) {
            self.requests
                .push(Request::Notice(crate::fl!("pages-no-redactions")));
            return Task::none();
        }
        if matches!(restructured.outcome, PageOutcome::Redacted(_)) {
            self.edit.history.clear();
        }
        if self.edit.history.shared() {
            self.shared_changes.push(super::SharedChange::Pages(
                sent.edit.clone(),
                restructured.clone(),
            ));
        }
        let shown = self.show_pages(sent, restructured, false);
        let Some(redo) = pressed else {
            return shown;
        };
        let press = if redo {
            EditMessage::Redo
        } else {
            EditMessage::Undo
        };
        Task::batch([shown, self.editing(press)])
    }

    pub(super) fn show_sibling_pages(
        &mut self,
        edit: PageEdit,
        result: Restructured,
    ) -> Task<PdfMessage> {
        let sent = PagesSent {
            edit,
            entry: None,
            replay: None,
            select: None,
        };
        self.show_pages(sent, result, true)
    }

    fn show_pages(
        &mut self,
        sent: PagesSent,
        restructured: Restructured,
        sibling: bool,
    ) -> Task<PdfMessage> {
        let redacted_count = match restructured.outcome {
            PageOutcome::Redacted(count) if !sibling => Some(count),
            _ => None,
        };
        let count = self.page_count();
        let is_rotate = matches!(sent.edit, PageEdit::Rotate { .. });
        let had_selection = !self.selected_pages.is_empty();
        let view_center = (
            self.view.x + self.view.width / 2.0,
            self.view.y + self.view.height / 2.0,
        );
        let anchor = self.layout.hit_nearest(self.view.x, self.view.y);
        let rotate_anchor = if let PageEdit::Rotate {
            pages,
            quarter_turns,
        } = &sent.edit
        {
            self.layout
                .hit_nearest(view_center.0, view_center.1)
                .map(|(page, mut point)| {
                    if pages.contains(&page) {
                        let size = self.info.page_sizes[page];
                        let r = turned(
                            Rect::new(point.x, point.y, point.x, point.y),
                            size,
                            *quarter_turns,
                        );
                        point = prev_pdf::geometry::Point::new(r.x0, r.y0);
                    }
                    (page, point)
                })
        } else {
            None
        };
        let rotated_visible = match &sent.edit {
            PageEdit::Rotate { pages, .. } => {
                let visible = self.layout.visible_pages(&self.view);
                pages.iter().any(|page| visible.contains(page))
            }
            _ => false,
        };
        let slots = slots(&sent.edit, &restructured.outcome, count);
        let changed: HashSet<usize> = changed(&sent.edit, count).into_iter().collect();
        let pending_field = self.edit.field.take();
        // Only the visible tiles follow a turn. Keep their original keys,
        // below the new geometry generation, so ordinary draws cannot use them.
        let mut turn_tiles = Vec::new();
        let mut sources = HashMap::new();
        let mut rotated_standins = Vec::new();
        if let PageEdit::Rotate {
            pages,
            quarter_turns,
        } = &sent.edit
        {
            for page in self
                .layout
                .visible_pages(&self.view)
                .into_iter()
                .filter(|p| pages.contains(p))
            {
                // A second press can beat the first replacement raster. Carry
                // the original tiles through with their accumulated angle.
                let previous: Vec<_> = self.turned_tiles(page).map(|(k, _, q)| (k, q)).collect();
                let keys = if let Some(&(key, turns)) = previous.first()
                    && !self.page_tiles_ready(page)
                {
                    sources.insert(
                        page,
                        (key.generation, (turns + quarter_turns).rem_euclid(4)),
                    );
                    previous.into_iter().map(|(k, _)| k).collect::<Vec<_>>()
                } else if let Some(area) = self.layout.page_area(page) {
                    sources.insert(page, (self.generation(page), *quarter_turns));
                    super::layout::visible_tiles(&area, &self.view, self.device_scale)
                        .iter()
                        .map(|tile| self.tile_key(page, tile))
                        .collect()
                } else {
                    continue;
                };
                for key in keys {
                    if let Some(entry) = self.tiles.remove(&key) {
                        turn_tiles.push((key, entry));
                    }
                }
                if let Some(turned) = self
                    .page_preview(page)
                    .and_then(|p| rotate_preview_handle(p, *quarter_turns))
                {
                    rotated_standins.push((page, turned));
                }
            }
        }
        // The current Find match, to keep through the edit.
        let was_current = self.search.current.map(|index| {
            let (page, ref hit) = self.search.matches[index];
            let rank = index - self.search.page_range(page).start;
            let size = self.info.page_sizes.get(page).copied();
            let shown = (index + 1, self.search.matches.len());
            (page, hit.bounds(), size, rank, shown)
        });
        // Words read from the picture of a turned page turn with it, so
        // they need not be read again.
        let turned_patches: Vec<(usize, Arc<prev_pdf::text::TextLayout>)> = match &sent.edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => pages
                .iter()
                .filter_map(|&page| {
                    let patch = self.ocr_patches.get(&page)?;
                    let size = *self.info.page_sizes.get(page)?;
                    let mut patch = prev_pdf::text::TextLayout::clone(patch);
                    patch.turn(size, *quarter_turns);
                    Some((page, Arc::new(patch)))
                })
                .collect(),
            _ => Vec::new(),
        };
        let new_of = self.remap(&slots, &changed);
        for (key, entry) in turn_tiles {
            self.tile_bytes += entry.1;
            self.tiles.insert(key, entry);
        }
        for (old_page, patch) in turned_patches {
            if let Some(&page) = new_of.get(&old_page) {
                self.ocr_patches.insert(page, patch);
            }
        }
        let resume = was_current.and_then(|(old_page, bounds, size, rank, shown)| {
            let page = *new_of.get(&old_page)?;
            let bounds = match &sent.edit {
                PageEdit::Rotate {
                    pages,
                    quarter_turns,
                } if pages.contains(&old_page) => {
                    size.map(|size| turned(bounds, size, *quarter_turns))
                }
                // Cropping and redacting move or remove words.
                _ if changed.contains(&old_page) => None,
                _ => Some(bounds),
            };
            Some(super::Resume {
                page,
                bounds,
                rank,
                shown,
            })
        });
        for (old_page, rotated) in rotated_standins {
            if let Some(&new_page) = new_of.get(&old_page) {
                self.previews.insert(new_page, rotated);
                self.previews_stale.insert(new_page);
            }
        }
        // What it held may be what was redacted, and Undo would bring it back.
        let redacted = matches!(sent.edit, PageEdit::ApplyRedactions);
        let field_commit = match pending_field {
            Some(edit) => match new_of.get(&edit.page) {
                Some(&page) if !redacted => self.set_field(page, &edit.field, edit.value),
                _ => {
                    if edit.value != edit.field.value {
                        self.tell_pages_changing();
                    }
                    Task::none()
                }
            },
            None => Task::none(),
        };
        self.enhancements = restructured.figures;
        self.info = restructured.info;
        let mut follow = if is_rotate && rotated_visible {
            None
        } else {
            sent.select
                .as_ref()
                .and_then(|pages| pages.first().copied())
        };
        self.pinned_page = None;
        self.result_highlights.clear();
        self.selected_pages = match sent.select {
            Some(pages) => {
                let pages = pages.into_iter().collect();
                if is_rotate && !had_selection {
                    // Rotating the current page from the toolbar or shortcut
                    // should not flash a phantom thumbnail selection ring.
                    BTreeSet::new()
                } else if self.selected_pages == pages {
                    pages // Keep an existing thumbnail selection.
                } else {
                    self.result_highlights = pages;
                    follow.into_iter().collect()
                }
            }
            None if sibling => std::mem::take(&mut self.selected_pages),
            None => {
                let added: Vec<usize> = slots
                    .iter()
                    .enumerate()
                    .filter(|(_, slot)| slot.is_none())
                    .map(|(page, _)| page)
                    .collect();
                if added.is_empty() || matches!(sent.edit, PageEdit::ApplyRedactions) {
                    std::mem::take(&mut self.selected_pages)
                } else {
                    // Highlight everything that came in. Only the landing page is a target.
                    follow = added.first().copied();
                    self.result_highlights = added.into_iter().collect();
                    follow.into_iter().collect()
                }
            }
        };
        let count = self.page_count();
        self.selected_pages.retain(|page| *page < count);
        let previous = new_of.get(&self.current).copied();
        let page = self
            .selected_pages
            .first()
            .copied()
            .or(previous)
            .unwrap_or_else(|| self.current.min(count.saturating_sub(1)));
        if self.mode != super::ViewMode::Continuous || !self.selected_pages.is_empty() {
            self.current = page;
        }
        self.page_cause = super::PageChangeCause::Relaid(previous);
        let turn = match &sent.edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => {
                for &page in pages {
                    let total = self.page_turns.entry(page).or_default();
                    *total = total.wrapping_add(*quarter_turns);
                }
                super::PageMove::Turned { tiles: sources }
            }
            _ => {
                self.page_turns.clear();
                super::PageMove::Still
            }
        };
        self.relayout(page);
        let follow = match follow {
            // Show the pages that moved or turned.
            Some(page) => self.go_to(page, None),
            // Otherwise keep the reading position smoothly in view.
            None => {
                if let Some((old_page, target)) = rotate_anchor
                    && let Some(&new_page) = new_of.get(&old_page)
                    && let Some((dx, dy)) = self.layout.to_document(new_page, target)
                {
                    self.scroll_to(dx - self.view.width / 2.0, dy - self.view.height / 2.0);
                } else if let Some((page, point)) = anchor
                    && let Some(page) = new_of.get(&page)
                {
                    self.keep_in_view(*page, point);
                } else if self.mode != super::ViewMode::SinglePage && self.selected_pages.is_empty()
                {
                    // The anchor was removed. The scroller keeps its offset
                    // up to the new end without needing a scroll command.
                    self.view = self.clamped_view(self.view.x, self.view.y);
                }
                Task::none()
            }
        };
        // Last, as following the pages counts as a step of its own.
        self.moved(turn);
        if !sibling {
            self.requests.push(Request::Changed);
            if let Some(count) = redacted_count {
                self.requests.push(Request::RedactionsApplied(count));
            }
        }
        let reordered = matches!(
            sent.edit,
            PageEdit::Reorder(_)
                | PageEdit::Remove(_)
                | PageEdit::Restore(_)
                | PageEdit::InsertBlank { .. }
                | PageEdit::Insert { .. }
        );
        self.requests.push(Request::PagesChanged {
            reindex: reordered.then_some((sent.entry, new_of)),
            follow_thumbnail: !sibling
                && !matches!(sent.edit, PageEdit::Reorder(_) | PageEdit::Rotate { .. }),
            reload_outline: true,
        });
        let search = if self.search.query.trim().is_empty() {
            Task::none()
        } else {
            self.restart_search(self.search.query.clone(), false, resume)
        };
        Task::batch([field_commit, follow, search, self.schedule()])
    }

    /// Compare history stops with the final counter in the new numbering.
    pub(super) fn prune_history_after_removal(&mut self) {
        let here = self.here();
        for stops in [&mut self.back, &mut self.forward] {
            stops.dedup();
            if here.is_some() && stops.last() == here.as_ref() {
                stops.pop();
            }
        }
    }

    fn keep_in_view(&mut self, page: usize, point: prev_pdf::geometry::Point) {
        if self.mode == super::ViewMode::SinglePage {
            self.scroll_to(0.0, 0.0);
            return;
        }
        let size = self.info.page_sizes[page];
        let point =
            prev_pdf::geometry::Point::new(point.x.min(size.width), point.y.min(size.height));
        if let Some((x, y)) = self.layout.to_document(page, point) {
            self.scroll_to(x, y);
        }
    }

    /// Moves what is cached for each page to its new number and drops what
    /// no longer shows the page as it is. `slots` holds each new page's
    /// old number; `changed` are old numbers of pages that look different.
    pub(super) fn remap(
        &mut self,
        slots: &[Option<usize>],
        changed: &HashSet<usize>,
    ) -> HashMap<usize, usize> {
        self.epoch += 1;
        let mut new_of: HashMap<usize, usize> = HashMap::new();
        for (new, old) in slots.iter().enumerate() {
            if let Some(old) = old {
                new_of.insert(*old, new);
            }
        }
        for stack in [&mut self.back, &mut self.forward] {
            stack.retain_mut(|(page, _)| {
                let Some(&new) = new_of.get(page) else {
                    return false;
                };
                *page = new;
                true
            });
        }
        let keep = |old: &usize| -> Option<usize> {
            (!changed.contains(old))
                .then(|| new_of.get(old).copied())
                .flatten()
        };
        fn moved<T, M: Default + IntoIterator<Item = (usize, T)> + FromIterator<(usize, T)>>(
            map: &mut M,
            keep: impl Fn(&usize) -> Option<usize>,
        ) {
            *map = std::mem::take(map)
                .into_iter()
                .filter_map(|(old, value)| Some((keep(&old)?, value)))
                .collect();
        }
        fn moved_set(set: &mut HashSet<usize>, keep: impl Fn(&usize) -> Option<usize>) {
            *set = std::mem::take(set)
                .into_iter()
                .filter_map(|old| keep(&old))
                .collect();
        }
        // Follow unchanged pages through a reorder or insertion. Discard
        // stale transforms after a crop, rotation or redaction.
        moved(&mut self.enhancements, keep);
        moved(&mut self.displays, keep);
        moved(&mut self.display_use, keep);
        self.thumbnail_pages.clear();
        moved(&mut self.previews, keep);
        self.overviews = Default::default();
        moved(&mut self.texts, keep);
        moved(&mut self.native_texts, keep);
        moved(&mut self.ocr_patches, keep);
        moved(&mut self.links, keep);
        self.cancel_readings();
        moved_set(&mut self.ocr_pages, keep);
        moved_set(&mut self.ocr_attempted, keep);
        moved_set(&mut self.ocr_wordless, keep);
        moved_set(&mut self.ocr_forced_native, keep);
        // Its tile generations go with the page.
        let follow = |old: &usize| new_of.get(old).copied();
        moved(&mut self.edits_shown, follow);
        moved(&mut self.generations, follow);
        moved(&mut self.geometry_generations, follow);
        for page in changed.iter().filter_map(|old| new_of.get(old)) {
            let entry = self.generations.entry(*page).or_insert(0);
            *entry += 2;
            self.geometry_generations.insert(*page, *entry);
        }
        moved(&mut self.markup, keep);
        self.edit.pending_overlays.clear();
        self.edit.sent_marks.clear();
        self.edit.last_paint = None;
        self.edit.preview_tiles = None;
        let mut tile_bytes = 0;
        self.tiles = std::mem::take(&mut self.tiles)
            .into_iter()
            .filter_map(|(key, entry)| {
                let page = keep(&key.page)?;
                tile_bytes += entry.1;
                Some((TileKey { page, ..key }, entry))
            })
            .collect();
        self.tile_bytes = tile_bytes;
        for (ticket, _) in self.tiles_in_flight.values() {
            ticket.cancel();
        }
        self.tiles_in_flight.clear();
        self.ahead_in_flight.clear();
        self.displays_requested.clear();
        self.previews_requested.clear();
        self.previews_stale.clear();
        self.thumbnails_waiting.clear();
        self.cancel_text_requests();
        self.ocr_manual_waiting.clear();
        self.links_requested.clear();
        self.markup_requested.clear();
        if self.mark_waits() {
            self.tell_pages_changing();
        }
        self.pending_uses.clear();
        self.replace_selection(None);
        self.edit.selected = None;
        self.edit.area = None;
        self.edit.drag = None;
        self.edit.lift = None;
        self.edit.forget_kept_lift();
        // A draft can open in another tab before the two tabs synchronize.
        // Keep its text and typing history with the page, never its old number.
        if let Some(edit) = &mut self.edit.text {
            if let Some(page) = keep(&edit.page) {
                edit.page = page;
            } else {
                if self.typing_snapshot().is_some() {
                    self.tell_pages_changing();
                }
                self.edit.text = None;
                self.edit.open = Default::default();
            }
        }
        self.edit.field = None;
        self.edit.pending_tab = None;
        self.edit.last_field = self
            .edit
            .last_field
            .and_then(|(p, id)| Some((keep(&p)?, id)));
        self.selected_pages = self
            .selected_pages
            .iter()
            .filter_map(|old| new_of.get(old).copied())
            .collect::<BTreeSet<usize>>();
        self.page_anchor = self.page_anchor.as_ref().and_then(follow);
        self.fit_page = self.fit_page.as_ref().and_then(follow);
        new_of
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_each_edit() {
        let removed = slots(&PageEdit::Remove(vec![1, 3]), &PageOutcome::Done, 5);
        assert_eq!(removed, [Some(0), Some(2), Some(4)]);
        let inserted = slots(
            &PageEdit::InsertBlank {
                at: 1,
                size: Size::new(1.0, 1.0),
            },
            &PageOutcome::Inserted { at: 1, count: 2 },
            3,
        );
        assert_eq!(inserted, [Some(0), None, None, Some(1), Some(2)]);
        let order = pages::moved_order(3, &[2], 0);
        let reordered = slots(&PageEdit::Reorder(order), &PageOutcome::Done, 3);
        assert_eq!(reordered, [Some(2), Some(0), Some(1)]);
    }

    #[test]
    fn rotate_preview_handle_rotates_dimensions_and_pixels() {
        // 2x1 RGBA: left red, right blue.
        let handle =
            iced::widget::image::Handle::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        let cw = rotate_preview_handle(&handle, 1).expect("90 deg CW");
        let iced::widget::image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = cw
        else {
            panic!("expected RGBA handle");
        };
        assert_eq!((width, height), (1, 2));
        // (0,0) -> (0,0) red, (1,0) -> (0,1) blue
        assert_eq!(&pixels[0..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[4..8], &[0, 0, 255, 255]);
    }
}
