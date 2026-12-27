use super::*;

impl PdfWindow {
    pub fn share_available(&self) -> bool {
        let status = self.share_status();
        let exists = self.path.is_file();
        status.permits(exists) || status.waits_for_save(exists)
    }

    pub(super) fn print_available(&self) -> bool {
        !self.rename_in_progress() && self.viewer().is_some_and(|v| v.page_count() > 0)
    }

    pub(super) fn lookup_window_point(
        &self,
        viewer: &PdfViewer,
        doc: (f32, f32),
        height: f32,
    ) -> ((f64, f64), f64) {
        let split = (self.split_viewer.as_deref()).is_some_and(|split| std::ptr::eq(split, viewer));
        let canvas = if split {
            self.split_canvas_bounds.get()
        } else {
            self.canvas_bounds.get()
        };
        let raw_x = canvas.x + doc.0 - viewer.view.x;
        let raw_y = canvas.y + doc.1 - viewer.view.y;
        let (x, y) = if canvas.width > 24.0 && canvas.height > 32.0 {
            (
                raw_x.clamp(canvas.x + 12.0, canvas.x + canvas.width - 12.0),
                raw_y.clamp(canvas.y + 18.0, canvas.y + canvas.height - 12.0),
            )
        } else {
            (raw_x.max(0.0), raw_y.max(0.0))
        };
        let font_size = f64::from((height / 1.2).clamp(10.0, 36.0));
        ((f64::from(x), f64::from(y)), font_size)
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
        // Beside a page, the menu is that page's, as in Preview.
        let Some((page, point)) = viewer.layout.hit_nearest(x, y) else {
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
            super::super::context_macos::area(content, self.modifiers, ContextTarget::Toolbar)
        } else {
            content
        }
    }

    pub(super) fn markup_toolbar_context<'a>(
        &self,
        content: Element<'a, Message>,
    ) -> Element<'a, Message> {
        if self.markup_toolbar_context_available() {
            super::super::context_macos::area(content, self.modifiers, ContextTarget::MarkupToolbar)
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
