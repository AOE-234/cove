//! Undo and redo for annotation, form and page edits. Changes are undone
//! strictly in order, so the page numbers each one holds are right again
//! by the time it is undone.

use prev_chrome::undo::{Label, UndoState};
use std::sync::Arc;

use prev_pdf::annotation::{Annotation, Removed, StampContent};
use prev_pdf::engine::{CropBox, RemovedPage};
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::pages;
use prev_pdf::worker::{Edit, PageEdit, PageOutcome, RemovalToken};

/// A change to the document's pages, with what undoing it needs.
#[derive(Debug, Clone)]
pub enum PageChange {
    Rotated {
        pages: Vec<usize>,
        quarter_turns: i32,
    },
    Reordered(Vec<usize>),
    Removed {
        pages: Vec<usize>,
        /// Set once the document thread has the pages, to put them back.
        removed: Option<Vec<(usize, RemovedPage)>>,
    },
    Inserted {
        at: usize,
        /// Set once the pages are in.
        count: usize,
        source: Insertion,
        /// Set once undone, to put the very same pages back on redo.
        removed: Option<Vec<(usize, RemovedPage)>>,
    },
    Cropped {
        pages: Vec<usize>,
        rect: Rect,
        /// The crop boxes the pages had, once cropped.
        before: Option<Vec<(usize, CropBox)>>,
    },
}

/// Where inserted pages come from.
#[derive(Debug, Clone)]
pub enum Insertion {
    Blank(Size),
    Document(Arc<Vec<u8>>),
}

impl PageChange {
    /// The edit that makes this change (again).
    pub fn forward(&self) -> PageEdit {
        match self {
            PageChange::Rotated {
                pages,
                quarter_turns,
            } => PageEdit::Rotate {
                pages: pages.clone(),
                quarter_turns: *quarter_turns,
            },
            PageChange::Reordered(order) => PageEdit::Reorder(order.clone()),
            PageChange::Removed { pages, .. } => PageEdit::Remove(pages.clone()),
            PageChange::Inserted {
                removed: Some(removed),
                ..
            } => PageEdit::Restore(removed.clone()),
            PageChange::Inserted { at, source, .. } => match source {
                Insertion::Blank(size) => PageEdit::InsertBlank {
                    at: *at,
                    size: *size,
                },
                Insertion::Document(bytes) => PageEdit::Insert {
                    at: *at,
                    bytes: Arc::clone(bytes),
                },
            },
            PageChange::Cropped { pages, rect, .. } => PageEdit::Crop {
                pages: pages.clone(),
                rect: *rect,
            },
        }
    }

    /// The edit that takes this change back, if the document thread has
    /// answered with what that needs.
    pub fn backward(&self) -> Option<PageEdit> {
        Some(match self {
            PageChange::Rotated {
                pages,
                quarter_turns,
            } => PageEdit::Rotate {
                pages: pages.clone(),
                quarter_turns: -*quarter_turns,
            },
            PageChange::Reordered(order) => PageEdit::Reorder(pages::inverse(order)),
            PageChange::Removed { removed, .. } => PageEdit::Restore(removed.clone()?),
            PageChange::Inserted { at, count, .. } if *count > 0 => {
                PageEdit::Remove((*at..at + count).collect())
            }
            PageChange::Inserted { .. } => return None,
            PageChange::Cropped { before, .. } => PageEdit::SetCrop(before.clone()?),
        })
    }

    /// Keeps what the document thread answered, for undoing or redoing.
    fn set_outcome(&mut self, outcome: &PageOutcome) {
        match (self, outcome) {
            (PageChange::Removed { removed, .. }, PageOutcome::Removed(pages))
            | (PageChange::Inserted { removed, .. }, PageOutcome::Removed(pages)) => {
                *removed = Some(pages.clone())
            }
            (PageChange::Inserted { count, .. }, PageOutcome::Inserted { count: added, .. }) => {
                *count = *added
            }
            // Undoing a crop answers with the crop it replaced, which is
            // the crop to redo; only the first answer is kept.
            (PageChange::Cropped { before, .. }, PageOutcome::Cropped(crops))
                if before.is_none() =>
            {
                *before = Some(crops.clone())
            }
            _ => {}
        }
    }
}

/// A step to send to the document thread.
#[derive(Debug, Clone)]
pub enum Step {
    Annotation(usize, Box<Edit>),
    Pages(PageEdit),
    Figures(prev_pdf::sharpen::Enhancements),
}

#[derive(Debug, Clone)]
pub enum Change {
    Added {
        page: usize,
        annotation: Annotation,
        content: Option<StampContent>,
        /// Set once undone, to put back the very same annotation on redo.
        removed: Option<Removed>,
    },
    Removed {
        page: usize,
        id: String,
        removed: RemovalToken,
    },
    Updated {
        page: usize,
        before: Box<Annotation>,
        after: Box<Annotation>,
        content_before: Option<StampContent>,
        content_after: Option<StampContent>,
    },
    Field {
        page: usize,
        id: i32,
        before: String,
        after: String,
    },
    Pages(PageChange),
    Figures {
        before: prev_pdf::sharpen::Enhancements,
        after: prev_pdf::sharpen::Enhancements,
    },
}

impl Change {
    /// The step that makes this change (again).
    fn redo_step(&mut self) -> Step {
        match self {
            Change::Figures { after, .. } => Step::Figures(after.clone()),
            Change::Pages(change) => Step::Pages(change.forward()),
            Change::Removed { page, id, removed } => {
                // Give each removal its own slot, even when several history
                // commands are queued before their replies come back.
                *removed = RemovalToken::default();
                Step::Annotation(
                    *page,
                    Box::new(Edit::RemoveForUndo(id.clone(), removed.clone())),
                )
            }
            Change::Added { page, .. }
            | Change::Updated { page, .. }
            | Change::Field { page, .. } => Step::Annotation(*page, Box::new(self.forward())),
        }
    }

    pub fn backward_step(&self) -> Option<Step> {
        match self {
            Change::Figures { before, .. } => Some(Step::Figures(before.clone())),
            Change::Pages(change) => change.backward().map(Step::Pages),
            Change::Added { page, .. }
            | Change::Removed { page, .. }
            | Change::Updated { page, .. }
            | Change::Field { page, .. } => {
                Some(Step::Annotation(*page, Box::new(self.backward())))
            }
        }
    }

    /// The edit that makes this change (again).
    fn forward(&self) -> Edit {
        match self {
            Change::Added {
                removed: Some(removed),
                ..
            } => Edit::Restore(removed.clone()),
            Change::Added {
                annotation,
                content,
                ..
            } => Edit::Add(annotation.clone(), content.clone()),
            Change::Updated {
                after,
                content_after,
                ..
            } => Edit::Update((**after).clone(), content_after.clone()),
            Change::Field { id, after, .. } => Edit::SetField {
                id: *id,
                value: after.clone(),
            },
            Change::Figures { .. } | Change::Pages(_) | Change::Removed { .. } => {
                unreachable!("handled in redo_step")
            }
        }
    }

    /// The edit that takes this change back.
    pub fn backward(&self) -> Edit {
        match self {
            Change::Added { annotation, .. } => Edit::Remove(annotation.id.clone()),
            Change::Removed { removed, .. } => Edit::RestoreAfterRemoval(removed.clone()),
            Change::Updated {
                before,
                content_before,
                ..
            } => Edit::Update((**before).clone(), content_before.clone()),
            Change::Field { id, before, .. } => Edit::SetField {
                id: *id,
                value: before.clone(),
            },
            Change::Figures { .. } | Change::Pages(_) => {
                unreachable!("page changes have page edits")
            }
        }
    }

    /// Keeps the object removed by undoing an addition, to reuse on redo.
    fn set_removed(&mut self, token: Removed) {
        if let Change::Added { removed, .. } = self {
            *removed = Some(token);
        }
    }
}

/// History belongs to the open document. Separate views must undo the
/// last real change, even when that change was made in a different tab.
#[derive(Debug, Default, Clone)]
pub struct History(std::rc::Rc<std::cell::RefCell<Changes>>);

#[derive(Debug, Default)]
struct Changes {
    /// Only bookmarks on pages currently out of the document. Their
    /// titles return with that particular undo or redo, never by position.
    detached: std::collections::HashMap<u64, Vec<prev_store::bookmarks::Bookmark>>,
    done: Vec<(Entry, Change)>,
    undone: Vec<(Entry, Change)>,
    next: u64,
    last_edit: u64,
    group: Option<u64>,
}

/// A change in the history, by number: what its edit answers goes to it,
/// wherever it is by then, as later changes may be made before the answer
/// comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    label: Label,
    number: u64,
    group: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub enum Replay {
    Undo,
    Redo,
}

pub(in crate::pdf) fn mark(a: &Annotation) -> &'static str {
    use prev_pdf::annotation::{Kind, TextMarkup};
    match &a.kind {
        Kind::Note => "note",
        Kind::FreeText => "text-box",
        Kind::Markup { style, .. } => match style {
            TextMarkup::Highlight => "highlight",
            TextMarkup::Underline => "underline",
            TextMarkup::StrikeOut => "strikethrough",
            TextMarkup::Squiggly => "squiggly",
        },
        Kind::Ink(_) => "drawing",
        Kind::Line { .. } => "line",
        Kind::Stamp if a.subject.as_deref() == Some("Signature") => "signature",
        Kind::Stamp => "stamp",
        Kind::Redact => "redaction",
        _ => "shape",
    }
}

impl History {
    pub(in crate::pdf) fn shared(&self) -> bool {
        std::rc::Rc::strong_count(&self.0) > 1
    }

    /// One ordering for replies to edits made by any of the views.
    pub(in crate::pdf) fn next_edit(&self) -> u64 {
        self.0.borrow().last_edit + 1
    }

    pub(in crate::pdf) fn number_edit(&self) -> u64 {
        let mut log = self.0.borrow_mut();
        log.last_edit += 1;
        log.last_edit
    }

    /// Rewind only the failed step. Grouped edits can answer out of order,
    /// and a later command may already have moved or cleared this entry.
    pub fn failed(&mut self, entry: Entry, replay: Option<Replay>) {
        let Some(replay) = replay else {
            return self.discard(entry);
        };
        let mut log = self.0.borrow_mut();
        let Changes { done, undone, .. } = &mut *log;
        let (from, to) = match replay {
            Replay::Undo => (undone, done),
            Replay::Redo => (done, undone),
        };
        if let Some(index) = from.iter().position(|(found, _)| *found == entry) {
            let at = to.partition_point(|(found, _)| match replay {
                Replay::Undo => found.number < entry.number,
                _ => found.number > entry.number,
            });
            to.insert(at, from.remove(index));
        }
    }

    pub fn record(&mut self, change: Change) -> Entry {
        let label = match &change {
            Change::Added { annotation, .. } => Label::Add(mark(annotation)),
            Change::Updated { before, after, .. } => {
                let (a, b) = (before.rect, after.rect);
                if a != b && before.translated(b.x0 - a.x0, b.y0 - a.y0) == **after {
                    Label::Step("move")
                } else {
                    Label::Edit(mark(after))
                }
            }
            Change::Field { .. } => Label::Step("form-entry"),
            Change::Figures { .. } => Label::Step("sharpen-images"),
            Change::Pages(page) => Label::Step(match page {
                PageChange::Rotated { .. } => "rotate-pages",
                PageChange::Reordered(_) => "move-pages",
                PageChange::Removed { .. } => "delete-pages",
                PageChange::Inserted { .. } => "insert-pages",
                PageChange::Cropped { .. } => "crop-pages",
            }),
            Change::Removed { .. } => Label::Step("delete-marks"),
        };
        self.record_as(label, change)
    }

    pub(in crate::pdf) fn record_as(&mut self, label: Label, change: Change) -> Entry {
        let mut log = self.0.borrow_mut();
        let entry = Entry {
            label: match label {
                Label::Delete(_) if log.group.is_some() => Label::Step("delete-marks"),
                _ => label,
            },
            number: log.next,
            group: log.group,
        };
        log.next += 1;
        log.done.push((entry, change));
        let Changes {
            undone, detached, ..
        } = &mut *log;
        for (obsolete, _) in undone.drain(..) {
            detached.remove(&obsolete.number);
        }
        entry
    }

    pub fn begin_group(&mut self) {
        let mut log = self.0.borrow_mut();
        log.group = Some(log.next);
    }

    pub fn resume_group(&mut self, group: u64) {
        self.0.borrow_mut().group = Some(group);
    }

    pub fn end_group(&mut self) {
        self.0.borrow_mut().group = None;
    }

    pub fn action(&mut self, replay: Replay) -> Vec<(Step, Entry)> {
        let mut steps = Vec::new();
        loop {
            let next = match replay {
                Replay::Undo => self.undo(),
                Replay::Redo => self.redo(),
            };
            let Some((step, entry)) = next else { break };
            steps.push((step, entry));
            let Some(group) = entry.group else { break };
            let log = self.0.borrow();
            let stack = match replay {
                Replay::Undo => &log.done,
                Replay::Redo => &log.undone,
            };
            if stack.last().is_none_or(|(e, _)| e.group != Some(group)) {
                break;
            }
        }
        steps
    }

    pub fn retains_note(&self, id: &str) -> bool {
        let log = self.0.borrow();
        log.done
            .iter()
            .chain(&log.undone)
            .any(|(_, change)| match change {
                Change::Removed { id: removed, .. } => removed == id,
                Change::Added { annotation, .. } => annotation.id == id,
                _ => false,
            })
    }

    pub fn is_done(&self, entry: Entry) -> bool {
        self.0.borrow().done.iter().any(|(id, _)| *id == entry)
    }

    pub fn recorded(&self) -> u64 {
        self.0.borrow().next
    }

    pub fn labels(&self) -> UndoState {
        let log = self.0.borrow();
        UndoState {
            undo: log.done.last().map(|(entry, _)| entry.label),
            redo: log.undone.last().map(|(entry, _)| entry.label),
        }
    }

    /// The step to send to undo the last change, and the change. A page
    /// change still waiting for the document thread cannot be undone yet.
    pub fn undo(&mut self) -> Option<(Step, Entry)> {
        let mut log = self.0.borrow_mut();
        let step = log.done.last()?.1.backward_step()?;
        let (entry, change) = log.done.pop()?;
        log.undone.push((entry, change));
        Some((step, entry))
    }

    pub fn redo(&mut self) -> Option<(Step, Entry)> {
        let mut log = self.0.borrow_mut();
        let (entry, mut change) = log.undone.pop()?;
        let step = change.redo_step();
        log.done.push((entry, change));
        Some((step, entry))
    }
}

impl Changes {
    fn change(&mut self, entry: Entry) -> Option<&mut Change> {
        self.done
            .iter_mut()
            .chain(self.undone.iter_mut())
            .find(|(found, _)| *found == entry)
            .map(|(_, change)| change)
    }
}

impl History {
    pub(in crate::pdf) fn remap_bookmarks(
        &self,
        entry: Entry,
        new_of: &std::collections::HashMap<usize, usize>,
        rows: &mut Vec<prev_store::bookmarks::Bookmark>,
    ) {
        let mut log = self.0.borrow_mut();
        let mut removed = Vec::new();
        rows.retain_mut(|bookmark| {
            if let Some(&new) = new_of.get(&bookmark.page) {
                bookmark.page = new;
                true
            } else {
                removed.push(bookmark.clone());
                false
            }
        });
        if let Some(restored) = log.detached.remove(&entry.number) {
            rows.extend(restored);
        }
        if !removed.is_empty() && log.change(entry).is_some() {
            log.detached.insert(entry.number, removed);
        }
        rows.sort_by_key(|bookmark| bookmark.page);
    }

    /// Stores what a page edit answered on its change.
    pub fn page_outcome(&mut self, entry: Entry, outcome: &PageOutcome) {
        if let Some(Change::Pages(change)) = self.0.borrow_mut().change(entry) {
            change.set_outcome(outcome);
        }
    }

    /// Drops a change whose edit failed.
    pub fn discard(&mut self, entry: Entry) {
        let mut log = self.0.borrow_mut();
        log.detached.remove(&entry.number);
        log.done.retain(|(found, _)| *found != entry);
        log.undone.retain(|(found, _)| *found != entry);
    }

    /// Forgets everything, after a change that cannot be undone.
    pub fn clear(&mut self) {
        let mut log = self.0.borrow_mut();
        log.detached.clear();
        log.done.clear();
        log.undone.clear();
    }

    /// The mark a change of one made, before and after it.
    pub fn updated(&mut self, entry: Entry) -> Option<(usize, Annotation, Annotation)> {
        match self.0.borrow_mut().change(entry)? {
            Change::Updated {
                page,
                before,
                after,
                ..
            } => Some((*page, (**before).clone(), (**after).clone())),
            _ => None,
        }
    }

    /// Stores a removal token on its change.
    pub fn removed(&mut self, entry: Entry, token: Removed) {
        if let Some(change) = self.0.borrow_mut().change(entry) {
            change.set_removed(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::annotation::Kind;
    use prev_pdf::geometry::Rect;

    fn square() -> Annotation {
        Annotation::new("a", Kind::Square, Rect::new(0.0, 0.0, 10.0, 10.0))
    }

    #[test]
    fn undo_and_redo_walk_the_changes() {
        let mut history = History::default();
        history.record(Change::Added {
            page: 2,
            annotation: square(),
            content: None,
            removed: None,
        });
        assert!(history.labels().undo.is_some() && history.labels().redo.is_none());
        let Some((Step::Annotation(page, edit), _)) = history.undo() else {
            panic!("no annotation step");
        };
        assert_eq!(page, 2);
        assert!(matches!(*edit, Edit::Remove(ref id) if id == "a"));
        let Some((Step::Annotation(_, edit), _)) = history.redo() else {
            panic!("no annotation step");
        };
        assert!(matches!(*edit, Edit::Add(..)), "no token yet, so add again");
        assert!(history.labels().undo.is_some() && history.labels().redo.is_none());
    }

    #[test]
    fn new_changes_clear_redo() {
        let mut history = History::default();
        let field = |value: &str| Change::Field {
            page: 0,
            id: 7,
            before: String::new(),
            after: value.into(),
        };
        history.record(field("one"));
        history.undo();
        assert!(history.labels().redo.is_some());
        history.record(field("two"));
        assert!(history.labels().redo.is_none());
    }

    #[test]
    fn failed_undo_and_redo_leave_the_same_step_available_to_retry() {
        let mut history = History::default();
        let entry = history.record(Change::Field {
            page: 0,
            id: 7,
            before: "B".into(),
            after: "A".into(),
        });
        history.undo().unwrap();
        history.failed(entry, Some(Replay::Undo));
        assert!(history.labels().redo.is_none());
        assert_eq!(history.undo().unwrap().1, entry);
        history.redo().unwrap();
        history.failed(entry, Some(Replay::Redo));
        assert!(history.labels().undo.is_none());
        assert_eq!(history.redo().unwrap().1, entry);
    }

    #[test]
    fn page_changes_wait_for_their_outcome() {
        let mut history = History::default();
        let entry = history.record(Change::Pages(PageChange::Removed {
            pages: vec![1],
            removed: None,
        }));
        assert!(history.undo().is_none(), "nothing to put back yet");
        history.page_outcome(entry, &PageOutcome::Removed(Vec::new()));
        assert!(matches!(
            history.undo(),
            Some((Step::Pages(PageEdit::Restore(_)), _))
        ));
        assert!(matches!(
            history.redo(),
            Some((Step::Pages(PageEdit::Remove(ref pages)), _)) if pages == &[1]
        ));
    }

    #[test]
    fn answers_go_to_their_change_after_later_ones() {
        let mut history = History::default();
        let inserted = history.record(Change::Pages(PageChange::Inserted {
            at: 1,
            count: 0,
            source: Insertion::Blank(prev_pdf::geometry::Size::new(612.0, 792.0)),
            removed: None,
        }));
        // A second change before the insert's answer comes.
        let rotated = history.record(Change::Pages(PageChange::Rotated {
            pages: vec![0],
            quarter_turns: 1,
        }));
        history.page_outcome(inserted, &PageOutcome::Inserted { at: 1, count: 1 });
        history.page_outcome(rotated, &PageOutcome::Done);
        assert!(matches!(
            history.undo(),
            Some((Step::Pages(PageEdit::Rotate { .. }), _))
        ));
        assert!(matches!(
            history.undo(),
            Some((Step::Pages(PageEdit::Remove(ref pages)), _)) if pages == &[1]
        ));
    }
}
