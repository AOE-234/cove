//! Colors picked for notes in the sidebar, including notes on pages that are
//! not loaded, whose annotation the PDF worker has to read first.
use super::notes_sidebar::fetch_page_annotation;
use super::*;

impl PdfWindow {
    /// Shows the color in the sidebar at once. A note on a page not loaded
    /// counts as pending until `NoteColorReady`, so Close, Quit, Export, Print
    /// and Share wait for it.
    pub(super) fn apply_note_color(
        &mut self,
        page: usize,
        id: String,
        color: Rgb,
    ) -> Task<Message> {
        if !self.can_edit_page_note(page) {
            return Task::none();
        }
        if let Some((_, notes)) = self.notes.iter_mut().find(|(p, _)| *p == page)
            && let Some(note) = notes.iter_mut().find(|n| n.id == id)
        {
            note.style.color = Some(color);
        }
        if self
            .viewer()
            .and_then(|viewer| viewer.annotation(page, &id))
            .is_some()
        {
            self.latest_note_color.remove(&(page, id.clone()));
            return self.viewer_update(PdfMessage::Editing(EditMessage::SetNoteColor {
                page,
                id,
                color,
            }));
        }
        self.note_color_ticket = self.note_color_ticket.wrapping_add(1);
        let ticket = self.note_color_ticket;
        self.latest_note_color
            .insert((page, id.clone()), (ticket, false));
        self.pending_note_colors += 1;
        self.read_note_for_color(page, id, color, ticket)
    }

    /// Only outstanding picks are kept. The page follows reorders, and a later
    /// pick replaces the earlier ticket. While a page change or a rename is in
    /// hand, and once after a page change, the note is read again: the worker
    /// answers after the work ahead of it.
    pub(super) fn note_color_ready(
        &mut self,
        id: String,
        color: Rgb,
        ticket: u64,
        annotation: Option<Box<Annotation>>,
    ) -> Task<Message> {
        let target =
            self.latest_note_color
                .iter_mut()
                .find_map(|((page, name), (latest, reread))| {
                    (ticket == *latest && *name == id).then(|| (*page, std::mem::take(reread)))
                });
        if let Some((page, reread)) = target
            && let Some(viewer) = self.viewer()
            && (reread || viewer.page_change_pending() || self.rename_in_progress())
        {
            return self.read_note_for_color(page, id, color, ticket);
        }
        self.pending_note_colors = self.pending_note_colors.saturating_sub(1);
        let target = target.map(|(page, _)| page);
        let mut tasks = Vec::new();
        if let Some(page) = target {
            self.latest_note_color.remove(&(page, id.clone()));
        }
        if let Some(page) = target.filter(|&page| self.can_edit_page_note(page)) {
            if self
                .viewer()
                .and_then(|v| v.annotation(page, &id))
                .is_some()
            {
                tasks.push(
                    self.viewer_update(PdfMessage::Editing(EditMessage::SetNoteColor {
                        page,
                        id,
                        color,
                    })),
                );
            } else if let Some(annotation) = annotation
                && annotation.id == id
            {
                let task =
                    self.viewer_mut()
                        .unwrap()
                        .set_note_color_loaded(page, *annotation, color);
                tasks.push(self.viewer_task(task));
            }
        }
        if self.pending_note_colors == 0 {
            if std::mem::take(&mut self.pending_save_after_note_colors) {
                tasks.push(self.save_everything());
            }
            for (export, target) in std::mem::take(&mut self.pending_exports_after_note_colors) {
                tasks.push(self.run_export_with(export, target));
            }
            if std::mem::take(&mut self.pending_print_after_note_colors) {
                tasks.push(self.print());
            }
        }
        Task::batch(tasks)
    }

    fn read_note_for_color(
        &self,
        page: usize,
        id: String,
        color: Rgb,
        ticket: u64,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let task_id = id.clone();
        fetch_page_annotation(viewer, page, id, move |annotation| {
            Message::NoteColorReady {
                id: task_id,
                color,
                ticket,
                annotation,
            }
        })
    }
}
