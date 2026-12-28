use super::*;

impl PdfWindow {
    /// Whether this window is an ordinary ready PDF eligible for on-disk live reload polling.
    pub fn wants_live_watch(&self) -> bool {
        !self.image_mode && matches!(self.state, State::Ready(_))
    }

    pub(in crate::pdf::window) fn has_pending_edits_for_live_reload(&self) -> bool {
        self.save_generation > self.saved_generation
            || self.viewer().is_some_and(PdfViewer::figures_dirty)
            || self.save_failed
            || self.insert_failed
            || self.has_unsaved_in_flight_edits()
            || self.is_typing_pdf_edit()
            || self.pending_note_colors > 0
            || self.viewer().is_some_and(PdfViewer::circle_edit_owed)
    }

    pub(in crate::pdf::window) fn live_reload_deferred_by_operation(&self) -> bool {
        self.export_dialog.is_some()
            || self.revert.is_some()
            || self.redact_confirm.is_some()
            || self.unsaved_prompt
            || self.signature_dialog.is_some()
            || self.has_exports_running()
            || self.edits_arriving()
            || self.thumbnail_drag.is_some()
            || self
                .viewer()
                .is_some_and(|viewer| viewer.dragging_mark() || viewer.circle_erasing())
    }
}
