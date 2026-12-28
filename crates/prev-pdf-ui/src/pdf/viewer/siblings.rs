//! Mirror accepted document updates, never the event that initiated an edit.
//! Replaying a user action would write twice and might target a different page.
use super::*;
use prev_pdf::worker::{Edited, PageEdit, Restructured};

pub(in crate::pdf) enum SharedChange {
    Markup(u64, u64, Edited),
    Pages(PageEdit, Restructured),
    Figures(prev_pdf::sharpen::Enhancements, u64),
}

/// How far applying the redactions has come. `AfterSave` waits for the file to
/// hold every edit up to that one. `Half` stopped partway and is never to be
/// saved or shared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Redaction {
    #[default]
    Idle,
    AfterSave(u64),
    Half,
}

impl PdfViewer {
    pub(in crate::pdf) fn share_document(&mut self, owner: &Self) {
        debug_assert!(self.handle.same_document(&owner.handle));
        self.edit.history = owner.edit.history.clone();
        self.edits_sent = owner.edits_sent;
        self.enhancements.clone_from(&owner.enhancements);
        self.figure_edits = owner.figure_edits;
        self.epoch = owner.epoch;
        self.edits_shown.clone_from(&owner.edits_shown);
        self.markup.clone_from(&owner.markup);
        self.init_paper_mode(owner.paper_mode());
    }

    pub(in crate::pdf) fn changing_pages(&self) -> bool {
        self.page_changes_in_flight > 0
    }

    pub(in crate::pdf) fn show_shared_change(&mut self, change: &SharedChange) -> Task<PdfMessage> {
        match change {
            SharedChange::Markup(epoch, order, edit) => {
                // A pending paste or Ask must also expire when a sibling
                // changes what is on the page.
                self.edits_sent = self.edits_sent.max(*order);
                self.show_sibling_edit(*epoch, *order, edit.clone())
            }
            SharedChange::Pages(edit, result) => {
                self.show_sibling_pages(edit.clone(), result.clone())
            }
            SharedChange::Figures(enhancements, generation) => {
                self.figure_edits = *generation;
                self.display_enhancements(enhancements.clone())
            }
        }
    }
}
