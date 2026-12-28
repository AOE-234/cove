use super::*;

impl Prev {
    /// `insert` puts the dragged pages in another PDF. Theirs gives them up
    /// only when they are there.
    pub(super) fn move_pages_once_in(&mut self, insert: Task<Message>) -> Task<Message> {
        use prev::pdf::viewer::PdfMessage;
        let Some((from, pages)) = self
            .drag_origin
            .and_then(|from| Some((from, self.pdf_mut(from)?.pages_leaving()?)))
        else {
            return insert;
        };
        insert.then(move |message| {
            let answer = match &message {
                Message::Pdf(
                    _,
                    pdf_window::Message::Viewer(PdfMessage::Restructured(_, result)),
                ) => Some(Message::PagesArrived(from, pages.clone(), result.is_ok())),
                _ => None,
            };
            Task::batch(
                [Some(message), answer]
                    .into_iter()
                    .flatten()
                    .map(Task::done),
            )
        })
    }

    pub(super) fn cancel_page_move(&mut self, moving: bool) {
        if moving
            && let Some(origin) = self.drag_origin
            && let Some(src) = self.pdf_mut(origin)
        {
            src.cancel_outgoing_move();
        }
    }
}
