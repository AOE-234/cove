//! What a view does to its bookmarks, always applied to what stands in the
//! file then: another window or Cove, or a switch in Settings to a list that
//! is already there, may have changed it.
use super::*;
use std::collections::HashMap;

/// Bookmarks on pages out of the document, by the change that took them out.
/// They return when that very change is undone, never by position.
type Detached = HashMap<u64, Vec<Bookmark>>;

/// The one bookmark list of all views of a document.
#[derive(Default)]
pub(super) struct Bookmarks {
    pub(super) rows: Vec<Bookmark>,
    pub(super) titles: HashMap<usize, prev_pdf::worker::Ticket>,
    /// As the file had them last.
    filed: Vec<Bookmark>,
    detached: Detached,
    /// What the file does not have yet, in order.
    steps: Vec<Step>,
}

pub(super) enum Step {
    /// The pages took new numbers. The file follows once the PDF is written,
    /// which the save of this generation does.
    Pages {
        saved_by: Option<u64>,
        change: u64,
        new_of: HashMap<usize, usize>,
    },
    Add(Bookmark),
    Remove(Vec<usize>),
    /// The page, its title, and whether only an empty one is filled in.
    Title(usize, String, bool),
}

impl Step {
    fn apply(&self, rows: &mut Vec<Bookmark>, detached: &mut Detached) {
        match self {
            Step::Pages { change, new_of, .. } => {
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
                rows.extend(detached.remove(change).unwrap_or_default());
                if !removed.is_empty() {
                    detached.insert(*change, removed);
                }
            }
            Step::Add(new) => {
                if !rows.iter().any(|b| b.page == new.page) {
                    rows.push(new.clone());
                }
            }
            Step::Remove(pages) => rows.retain(|b| !pages.contains(&b.page)),
            Step::Title(page, title, only_empty) => {
                let row = rows.iter_mut().find(|b| b.page == *page);
                if let Some(row) = row.filter(|row| !only_empty || row.title.is_empty()) {
                    row.title.clone_from(title);
                }
            }
        }
        rows.sort_by_key(|bookmark| bookmark.page);
    }
}

impl Bookmarks {
    fn show(&mut self, pages: usize) {
        let mut rows = self.filed.clone();
        let mut detached = self.detached.clone();
        for step in &self.steps {
            step.apply(&mut rows, &mut detached);
        }
        rows.retain(|bookmark| bookmark.page < pages);
        self.rows = rows;
    }
}

impl PdfWindow {
    /// Reads the bookmarks and note folders anew, after Settings chose
    /// another place for them.
    pub fn reload_lists(&mut self) {
        // A name being typed belongs to the list left behind.
        self.editing_bookmark = None;
        self.cancel_note_gesture();
        self.reload_note_folders();
        self.bookmarks.borrow_mut().filed.clear();
        if self.viewer().is_some() {
            self.read_bookmarks(self.shown_pages());
        }
    }

    /// Those of the folder used before are no longer offered.
    pub fn forget_signatures(&mut self) {
        self.signatures.clear();
        self.menu.take_if(|menu| *menu == Menu::Signatures);
    }

    fn shown_pages(&self) -> usize {
        self.viewer().map_or(usize::MAX, PdfViewer::page_count)
    }

    /// Takes over what the file says about this document. If it cannot be
    /// read, what it said before stays.
    pub(super) fn read_bookmarks(&mut self, pages: usize) {
        let Some(path) = bookmarks::default_path() else {
            return;
        };
        let read = BookmarkStore::read_for_update(&path);
        let mut state = self.bookmarks.borrow_mut();
        if let Ok(store) = &read {
            state.filed = store.get(&self.path).to_vec();
        }
        state.show(pages);
        drop(state);
        if let Err(error) = read
            && self.notice.is_none()
        {
            self.tell_about_bookmarks(crate::fl!(
                "pdf-bookmarks-read-failed",
                error = error.to_string()
            ));
        }
    }

    /// The pages are other ones now, so no change made before can be undone.
    pub(super) fn bookmarks_of_reloaded_file(&mut self) {
        self.bookmarks.borrow_mut().detached.clear();
        self.read_bookmarks(self.shown_pages());
        let bookmarks = self.bookmarks.borrow();
        let gone = |(page, _): &mut (usize, String)| {
            !bookmarks.rows.iter().any(|bookmark| bookmark.page == *page)
        };
        self.editing_bookmark.take_if(gone);
    }

    /// Makes one change, in the file at once unless its page numbers wait
    /// for a write of the PDF. One that cannot be kept is not shown.
    pub(super) fn change_bookmarks(&mut self, path: &Path, step: Step) -> bool {
        self.bookmarks.borrow_mut().steps.push(step);
        let written = self.write_bookmarks(path);
        if written {
            // What it has to say about anything else stays.
            let told = self.bookmarks_told.take();
            self.shell
                .notice
                .take_if(|notice| told.as_ref() == Some(notice));
        } else {
            self.bookmarks.borrow_mut().steps.pop();
        }
        written
    }

    /// Applies every step whose page numbers the PDF on disk has.
    fn write_bookmarks(&mut self, path: &Path) -> bool {
        let pages = self.shown_pages();
        let mut state = self.bookmarks.borrow_mut();
        let waits = |step: &Step| {
            matches!(
                step,
                Step::Pages {
                    saved_by: Some(_),
                    ..
                }
            )
        };
        let due = state.steps.iter().position(waits);
        let due = due.unwrap_or(state.steps.len());
        let written = if due == 0 {
            Ok(())
        } else {
            prev_store::catalog_lock(path).and_then(|_lock| {
                let mut store = BookmarkStore::read_for_update(path)?;
                let mut rows = store.get(&self.path).to_vec();
                let mut detached = state.detached.clone();
                for step in &state.steps[..due] {
                    step.apply(&mut rows, &mut detached);
                }
                if store.get(&self.path) != rows {
                    store.replace(&self.path, &rows);
                    store.save_to(path)?;
                }
                state.steps.drain(..due);
                (state.filed, state.detached) = (rows, detached);
                Ok(())
            })
        };
        if written.is_ok() {
            state.show(pages);
        }
        drop(state);
        if let Err(error) = written {
            self.tell_about_bookmarks(crate::fl!(
                "pdf-bookmarks-save-failed",
                error = error.to_string()
            ));
            return false;
        }
        true
    }

    fn tell_about_bookmarks(&mut self, told: String) {
        self.notice = Some(told.clone());
        self.bookmarks_told = Some(told);
    }

    pub(super) fn reorder_bookmarks(
        &mut self,
        entry: Option<crate::pdf::history::Entry>,
        new_of: &HashMap<usize, usize>,
    ) {
        self.editing_bookmark = self
            .editing_bookmark
            .take()
            .and_then(|(old, title)| new_of.get(&old).map(|&new| (new, title)));
        let Some(entry) = entry else {
            return;
        };
        let pages = self.shown_pages();
        let mut state = self.bookmarks.borrow_mut();
        // What is still being read for a title goes with its page.
        state.titles = std::mem::take(&mut state.titles)
            .into_iter()
            .filter_map(|(old, request)| Some((*new_of.get(&old)?, request)))
            .collect();
        state.steps.push(Step::Pages {
            saved_by: Some(self.save_generation),
            change: entry.number(),
            new_of: new_of.clone(),
        });
        state.show(pages);
    }

    /// The PDF is written up to `generation`, and with it the page numbers of
    /// the changes until then. One the file did not take is tried again.
    pub(super) fn saved_bookmark_order(&mut self, generation: u64) {
        let mut due = false;
        for step in &mut self.bookmarks.borrow_mut().steps {
            if let Step::Pages { saved_by, .. } = step {
                saved_by.take_if(|by| *by <= generation);
                due |= saved_by.is_none();
            }
        }
        if due && let Some(path) = bookmarks::default_path() {
            self.write_bookmarks(&path);
        }
    }
}
