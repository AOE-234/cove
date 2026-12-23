use super::*;

impl PdfWindow {
    /// Whether Share can be offered. The bar asks on every redraw, and a
    /// server that has gone away takes seconds to say so: a file there counts
    /// as present, and sharing it looks again.
    pub fn share_available(&self) -> bool {
        let status = self.share_status();
        let exists = !prev_windows::files::own_disk(&self.path) || self.path.is_file();
        status.permits(exists) || status.waits_for_save(exists)
    }

    pub fn can_print(&self) -> bool {
        !self.rename_in_progress() && self.viewer().is_some_and(|v| v.page_count() > 0)
    }

    pub fn context_menu(
        &mut self,
        x: f32,
        y: f32,
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        self.pill_dismissed = true;
        self.menu_request = self.menu_request.wrapping_add(1);
        self.close_context_menu();

        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !viewer.view.contains(x, y) || viewer.page_change_pending() || self.rename_in_progress()
        {
            return Task::none();
        }
        let Some((page, point)) = viewer.layout.hit(x, y) else {
            return Task::none();
        };
        if viewer.selection().is_none()
            && let Some((_, annotation)) = viewer.eraser_at(x, y)
            && annotation.kind.is_editable()
        {
            let id = annotation.id.clone();
            let annotation = annotation.clone();
            let edit = &mut self.viewer_mut().unwrap().edit;
            if edit.text.is_none() {
                edit.selected = Some((page, id));
            }
            self.open_page_note_menu(page, (x, y), &annotation);
            return Task::none();
        }

        if !self.image_mode
            && let Some(load) = self.request_context_page(viewer, page, (x, y), point, false)
        {
            return load;
        }
        self.ready_context_menu((x, y), (page, point), destination)
    }

    pub(super) fn ready_context_menu(
        &mut self,
        (x, y): (f32, f32),
        (page, point): (usize, prev_pdf::geometry::Point),
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        let image = if self.image_mode {
            None
        } else {
            Self::image_menu(self.viewer().unwrap(), page, point)
        };
        let figure = image.map(|(figure, _)| figure);
        let word_only = ask::Capture::resolve_word(self.viewer_mut().unwrap(), x, y, figure);
        let capture = if self.image_mode {
            None
        } else {
            ask::Capture::new(self.viewer().unwrap(), page, figure, false, destination)
                .map(Box::new)
        };
        self.open_page_menu(x, y, word_only, capture, image);
        Task::none()
    }

    pub(super) fn toolbar_context_available(&self) -> bool {
        !self.is_customizing() && (!self.fullscreen || self.bars_shown())
    }

    pub(super) fn markup_toolbar_context_available(&self) -> bool {
        !self.is_customizing() && !self.image_mode && (!self.fullscreen || self.bars_shown())
    }

    pub(super) fn toolbar_context<'a>(
        &self,
        content: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if self.toolbar_context_available() {
            super::super::context::area(content, ContextTarget::Toolbar)
        } else {
            content
        }
    }

    pub(super) fn markup_toolbar_context<'a>(
        &self,
        content: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if self.markup_toolbar_context_available() {
            super::super::context::area(content, ContextTarget::MarkupToolbar)
        } else {
            content
        }
    }
}

pub(super) fn note_copy_text(annotation: &prev_pdf::annotation::Annotation) -> Option<String> {
    let title = crate::pdf::viewer::editing::note_title(annotation).trim();
    let contents = annotation.contents.trim();
    match (title.is_empty(), contents.is_empty()) {
        (true, true) => None,
        (false, true) => Some(title.to_owned()),
        (true, false) => Some(contents.to_owned()),
        (false, false) => Some(format!("{title}\n{contents}")),
    }
}
