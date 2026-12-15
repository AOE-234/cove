//! Page editing in the viewer: the sidebar's page selection, page edits
//! sent to the document thread, and keeping every cache in step when page
//! numbers change.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use iced::Task;
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::pages;
use prev_pdf::worker::{PageEdit, PageOutcome, Restructured};

use super::{PdfMessage, PdfViewer, Request, TileKey};
use crate::i18n::Describe;
use crate::pdf::history::{Change, Entry, Insertion, PageChange, Replay};

/// How a click on a thumbnail changes the page selection.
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
                let from = self.current;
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

    pub fn page_change_pending(&self) -> bool {
        self.page_changes_in_flight > 0 || (self.edit.history.shared() && self.peer_changing_pages)
    }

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

    pub(in crate::pdf) fn page_map(&self) -> u64 {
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
        self.edit.area = None;
        self.change_pages(PageChange::Cropped {
            pages,
            rect,
            before: None,
        })
    }

    /// Applies every redaction mark for good. The history is cleared: what
    /// was removed cannot come back.
    pub fn apply_redactions(&mut self) -> Task<PdfMessage> {
        if self.page_change_pending() {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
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
        self.edit.history.clear();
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
        if self.edit.history.shared() && (self.peer_drafting || self.peer_changing_pages) {
            if let Some(entry) = entry {
                self.edit.history.failed(entry, replay);
            }
            self.requests.push(Request::Notice(
                "Finish the edit in the other tab before changing pages.".into(),
            ));
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if self.sharpening.is_some() {
            if let Some(entry) = entry {
                self.edit.history.failed(entry, replay);
            }
            self.requests.push(Request::Notice(
                "Wait for image sharpening to finish before editing pages.".into(),
            ));
            return Task::none();
        }
        self.edits_sent = self.edit.history.number_edit();
        self.edits_in_flight += 1;
        self.page_changes_in_flight += 1;
        let receiver = self.handle.pages(edit.clone());
        let sent = PagesSent {
            edit,
            entry,
            replay,
            select,
        };
        Task::perform(receiver, move |result| {
            let result = match result {
                Ok(Ok(restructured)) => Ok(restructured),
                Ok(Err(error)) => Err(error.describe()),
                Err(_) => Err(crate::fl!("pdf-document-closed")),
            };
            PdfMessage::Restructured(sent.clone(), result)
        })
    }

    pub(super) fn restructured(
        &mut self,
        sent: PagesSent,
        result: Result<Restructured, String>,
    ) -> Task<PdfMessage> {
        self.page_changes_in_flight = self.page_changes_in_flight.saturating_sub(1);
        self.edits_in_flight = self.edits_in_flight.saturating_sub(1);
        let restructured = match result {
            Ok(restructured) => restructured,
            Err(error) => {
                if let Some(entry) = sent.entry {
                    self.edit.history.failed(entry, sent.replay);
                }
                self.requests.push(Request::Notice(crate::fl!(
                    "pages-change-failed",
                    error = error
                )));
                return Task::none();
            }
        };
        if let Some(entry) = sent.entry {
            self.edit.history.page_outcome(entry, &restructured.outcome);
        }
        if self.edit.history.shared() {
            self.shared_changes.push(super::SharedChange::Pages(
                sent.edit.clone(), restructured.clone(),
            ));
        }
        self.show_pages(sent, restructured, false)
    }

    pub(super) fn show_sibling_pages(&mut self, edit: PageEdit, result: Restructured) -> Task<PdfMessage> {
        let sent = PagesSent { edit, entry: None, replay: None, select: None };
        self.show_pages(sent, result, true)
    }

    fn show_pages(&mut self, sent: PagesSent, restructured: Restructured, sibling: bool) -> Task<PdfMessage> {
        let redacted_count = match restructured.outcome {
            PageOutcome::Redacted(0) => {
                if !sibling {
                    self.requests
                        .push(Request::Notice(crate::fl!("pages-no-redactions")));
                }
                None
            }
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
        let rotate_anchor = if is_rotate {
            self.layout
                .hit_nearest(view_center.0, view_center.1)
                .map(|(page, point)| {
                    let old_size = self.info.page_sizes[page];
                    let fx = (point.x / old_size.width.max(1.0)).clamp(0.0, 1.0);
                    let fy = (point.y / old_size.height.max(1.0)).clamp(0.0, 1.0);
                    (page, fx, fy)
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
        let rotated_standins: Vec<(usize, iced::widget::image::Handle)> = match &sent.edit {
            PageEdit::Rotate {
                pages,
                quarter_turns,
            } => pages
                .iter()
                .filter_map(|&page| {
                    self.rotate_cached_standin(page, *quarter_turns)
                        .map(|rotated| (page, rotated))
                })
                .collect(),
            _ => Vec::new(),
        };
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
        let field_commit = pending_field
            .and_then(|edit| new_of.get(&edit.page).map(|&page| (page, edit)))
            .map_or_else(Task::none, |(page, edit)| {
                self.set_field(page, &edit.field, edit.value)
            });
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
            } => super::PageMove::Turned {
                pages: pages.clone(),
                quarter_turns: *quarter_turns,
            },
            _ => super::PageMove::Still,
        };
        self.relayout(page);
        let follow = match follow {
            // Show the pages that moved or turned.
            Some(page) => self.go_to(page, None),
            // Otherwise keep the reading position smoothly in view.
            None => {
                if let Some((old_page, fx, fy)) = rotate_anchor
                    && let Some(&new_page) = new_of.get(&old_page)
                    && self.mode == super::ViewMode::Continuous
                {
                    let size = self.info.page_sizes[new_page];
                    let target = prev_pdf::geometry::Point::new(
                        (fx * size.width).clamp(0.0, size.width),
                        (fy * size.height).clamp(0.0, size.height),
                    );
                    if let Some((dx, dy)) = self.layout.to_document(new_page, target) {
                        self.scroll_to(dx - self.view.width / 2.0, dy - self.view.height / 2.0);
                    }
                } else if let Some((page, point)) = anchor
                    && let Some(page) = new_of.get(&page)
                {
                    self.keep_in_view(*page, point);
                } else if self.mode == super::ViewMode::Continuous && self.selected_pages.is_empty()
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
        self.requests.push(Request::PagesChanged {
            follow_thumbnail: !sibling && !matches!(sent.edit, PageEdit::Reorder(_) | PageEdit::Rotate { .. }),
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
        if self.mode != super::ViewMode::Continuous {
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
        fn moved<T>(map: &mut HashMap<usize, T>, keep: impl Fn(&usize) -> Option<usize>) {
            *map = std::mem::take(map)
                .into_iter()
                .filter_map(|(old, value)| Some((keep(&old)?, value)))
                .collect();
        }
        // Follow unchanged pages through a reorder or insertion. Discard
        // stale transforms after a crop, rotation or redaction.
        self.enhancements = std::mem::take(&mut self.enhancements)
            .into_iter()
            .filter_map(|(old, value)| Some((keep(&old)?, value)))
            .collect();
        moved(&mut self.displays, keep);
        moved(&mut self.display_use, keep);
        self.thumbnail_pages.clear();
        moved(&mut self.previews, keep);
        moved(&mut self.texts, keep);
        moved(&mut self.native_texts, keep);
        moved(&mut self.ocr_patches, keep);
        moved(&mut self.links, keep);
        self.ocr_pages = std::mem::take(&mut self.ocr_pages)
            .into_iter()
            .filter_map(|old| keep(&old))
            .collect();
        self.ocr_attempted = std::mem::take(&mut self.ocr_attempted)
            .into_iter()
            .filter_map(|old| keep(&old))
            .collect();
        self.ocr_forced_native = std::mem::take(&mut self.ocr_forced_native)
            .into_iter()
            .filter_map(|old| keep(&old))
            .collect();
        // How slow a page is to draw goes with the page.
        moved(&mut self.tile_costs, |old| new_of.get(old).copied());
        moved(&mut self.edits_shown, |old| new_of.get(old).copied());
        // Generations carry on for changed pages too, so their tiles never
        // reuse a key.
        moved(&mut self.generations, |old| new_of.get(old).copied());
        moved(&mut self.geometry_generations, |old| {
            new_of.get(old).copied()
        });
        for page in changed.iter().filter_map(|old| new_of.get(old)) {
            let next_gen = {
                let entry = self.generations.entry(*page).or_insert(0);
                *entry += 2;
                *entry
            };
            self.geometry_generations.insert(*page, next_gen);
        }
        moved(&mut self.markup, keep);
        self.edit.pending_overlays.clear();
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
        self.serial_in_flight.clear();
        self.ahead_in_flight.clear();
        self.displays_requested.clear();
        self.previews_requested.clear();
        self.previews_stale.clear();
        self.thumbnails_waiting.clear();
        self.cancel_text_requests();
        self.ocr_in_flight.clear();
        self.ocr_manual_waiting.clear();
        self.links_requested.clear();
        self.markup_requested.clear();
        self.pending_copy = None;
        self.selection = None;
        self.edit.selected = None;
        self.edit.area = None;
        self.edit.drag = None;
        self.edit.lift = None;
        self.edit.forget_kept_lift();
        self.edit.text = None;
        self.edit.field = None;
        self.edit.choice = None;
        self.selected_pages = self
            .selected_pages
            .iter()
            .filter_map(|old| new_of.get(old).copied())
            .collect::<BTreeSet<usize>>();
        new_of
    }

    /// Builds an immediate rotated stand-in for `page` from a sharp cached tile
    /// when a single tile covers the whole page (avoiding the blurry 200 px
    /// preview flash on rotation), falling back to rotating the cached preview.
    fn rotate_cached_standin(
        &self,
        page: usize,
        quarter_turns: i32,
    ) -> Option<iced::widget::image::Handle> {
        let size = self.info.page_sizes.get(page)?;
        let scale = self.render_scale();
        let (expected_w, expected_h) = prev_pdf::engine::page_pixels(*size, scale);
        let page_gen = self.generation(page);
        let sk = super::scale_key(scale);
        let full_tile =
            self.tiles
                .range(super::page_tiles(page))
                .find_map(|(key, (handle, _, _))| {
                    if key.page != page
                        || key.generation != page_gen
                        || key.scale != sk
                        || key.x != 0
                        || key.y != 0
                    {
                        return None;
                    }
                    let iced::widget::image::Handle::Rgba { width, height, .. } = handle else {
                        return None;
                    };
                    (*width + 2 >= expected_w && *height + 2 >= expected_h).then_some(handle)
                });
        if let Some(tile) = full_tile
            && let Some(rotated) = rotate_preview_handle_capped(tile, quarter_turns, 1200)
        {
            return Some(rotated);
        }
        let preview = self.previews.get(&page)?;
        rotate_preview_handle(preview, quarter_turns)
    }
}

/// Rotates an RGBA image handle by `quarter_turns` (clockwise), downsampling
/// uniformly by an integer stride when its longest edge exceeds `max_edge` so
/// crisp stand-ins rotate in ~1 ms without allocating multi-megabyte buffers.
fn rotate_preview_handle_capped(
    handle: &iced::widget::image::Handle,
    quarter_turns: i32,
    max_edge: usize,
) -> Option<iced::widget::image::Handle> {
    let iced::widget::image::Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = handle
    else {
        return None;
    };
    let (w, h) = (*width as usize, *height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return None;
    }
    let longest = w.max(h);
    let stride = if longest > max_edge && max_edge > 0 {
        longest.div_ceil(max_edge)
    } else {
        1
    };
    if stride == 1 {
        return rotate_preview_handle(handle, quarter_turns);
    }
    let turns = quarter_turns.rem_euclid(4);
    let sw = w.div_ceil(stride);
    let sh = h.div_ceil(stride);
    let (out_w, out_h) = if turns % 2 == 1 { (sh, sw) } else { (sw, sh) };
    let src = pixels.as_ref();
    let mut dst = vec![0u8; out_w * out_h * 4];
    for sy in 0..sh {
        let y = (sy * stride).min(h - 1);
        for sx in 0..sw {
            let x = (sx * stride).min(w - 1);
            let (nx, ny) = match turns {
                0 => (sx, sy),
                1 => (sh - 1 - sy, sx),
                2 => (sw - 1 - sx, sh - 1 - sy),
                3 => (sy, sw - 1 - sx),
                _ => unreachable!(),
            };
            let s = (y * w + x) * 4;
            let d = (ny * out_w + nx) * 4;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    Some(iced::widget::image::Handle::from_rgba(
        out_w as u32,
        out_h as u32,
        dst,
    ))
}

/// Rotates an in-memory RGBA thumbnail preview by `quarter_turns` (clockwise)
/// so the sidebar shows the rotated page immediately with no white blank flash
/// while MuPDF renders the fresh high-res preview.
/// Where `rect` on a page of `size` lies after turning the page clockwise
/// by `quarter_turns`, as the page previews turn.
fn turned(rect: Rect, size: Size, quarter_turns: i32) -> Rect {
    let (w, h) = (size.width, size.height);
    match quarter_turns.rem_euclid(4) {
        1 => Rect::new(h - rect.y1, rect.x0, h - rect.y0, rect.x1),
        2 => Rect::new(w - rect.x1, h - rect.y1, w - rect.x0, h - rect.y0),
        3 => Rect::new(rect.y0, w - rect.x1, rect.y1, w - rect.x0),
        _ => rect,
    }
}

fn rotate_preview_handle(
    handle: &iced::widget::image::Handle,
    quarter_turns: i32,
) -> Option<iced::widget::image::Handle> {
    let turns = quarter_turns.rem_euclid(4);
    if turns == 0 {
        return Some(handle.clone());
    }
    let iced::widget::image::Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = handle
    else {
        return None;
    };
    let (w, h) = (*width as usize, *height as usize);
    if w == 0 || h == 0 || pixels.len() < w * h * 4 {
        return None;
    }
    let src = pixels.as_ref();
    let (out_w, out_h) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut dst = vec![0u8; out_w * out_h * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match turns {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => unreachable!(),
            };
            let s = (y * w + x) * 4;
            let d = (ny * out_w + nx) * 4;
            dst[d..d + 4].copy_from_slice(&src[s..s + 4]);
        }
    }
    Some(iced::widget::image::Handle::from_rgba(
        out_w as u32,
        out_h as u32,
        dst,
    ))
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
