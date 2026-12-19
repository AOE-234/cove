use super::*;

impl PdfViewer {
    /// Copies the chosen area as a PNG image, through wl-copy, since the
    /// window's clipboard only carries text.
    /// What a press at `x`, `y` in document space would drag out: only an
    /// explicitly chosen Area crop box, never selected PDF text.
    pub(in crate::pdf::viewer) fn drag_out_at(&self, x: f32, y: f32) -> Option<Outgoing> {
        if self.edit.tool != Tool::Area {
            return None;
        }
        let (page, point) = self.layout.hit(x, y)?;
        if self.area_handle_at(x, y).is_some() {
            return None;
        }
        let (area_page, rect) = self.edit.area?;
        (area_page == page && rect.contains(point)).then_some(Outgoing::Area(page, rect))
    }

    /// The image annotation being moved by its body, with its page, as it
    /// was before the move.
    pub fn moving_image(&self) -> Option<(usize, &Annotation)> {
        match &self.edit.drag {
            Some(Drag::Move {
                page,
                original,
                handle: Handle::Body,
                ..
            }) if original.kind == Kind::Stamp
                && original.subject.as_deref() != Some("Loupe")
                && !markup::is_mask(original) =>
            {
                Some((*page, original))
            }
            _ => None,
        }
    }

    /// Ends a move without changing the annotation, which stays where it
    /// was.
    pub fn cancel_move(&mut self) {
        if matches!(self.edit.drag, Some(Drag::Move { .. })) {
            self.edit.drag = None;
            self.edit.lift = None;
            self.press = None;
        }
    }

    /// Removes a known annotation, including ones from the document-wide
    /// sidebar snapshot whose page is not loaded in the viewer.
    pub fn remove_annotation(&mut self, page: usize, id: &str) -> Task<PdfMessage> {
        if page >= self.page_count() || self.page_change_pending() {
            return Task::none();
        }
        use prev_chrome::undo::Label;
        let label = self
            .annotation(page, id)
            .map_or(Label::Step("delete-marks"), |a| {
                Label::Delete(crate::pdf::history::mark(a))
            });
        self.remove_id(page, id.to_owned(), label)
    }

    pub fn remove_annotations(&mut self, targets: Vec<(usize, String)>) -> Task<PdfMessage> {
        self.edit.history.begin_group();
        // The worker receives edits in this order; Undo reverses it so
        // retained annotation and popup positions can be restored.
        let task = Task::batch(
            targets
                .into_iter()
                .map(|(page, id)| self.remove_annotation(page, &id))
                .collect::<Vec<_>>(),
        );
        self.edit.history.end_group();
        task
    }

    /// Renders `annotation` on `page` alone, on transparency, at about
    /// print resolution and at most 4096 pixels on a side.
    pub fn render_annotation(
        &self,
        page: usize,
        annotation: &Annotation,
    ) -> impl std::future::Future<Output = Result<Bitmap, String>> + use<> {
        let rect = annotation.rect;
        let longest = rect.width().max(rect.height()).max(1.0);
        let scale = (300.0 / 72.0_f32)
            .max(self.render_scale() * 2.0)
            .min(4096.0 / longest);
        let pixels = PixelRect {
            x: (rect.x0 * scale).round() as i32,
            y: (rect.y0 * scale).round() as i32,
            width: (rect.width() * scale).round().max(1.0) as u32,
            height: (rect.height() * scale).round().max(1.0) as u32,
        };
        let receiver = self.handle.lift(page, annotation.id.clone());
        let pool = std::sync::Arc::clone(&self.pool);
        async move {
            let failed = || crate::fl!("markup-render-area-failed");
            let lifted = receiver
                .await
                .ok()
                .and_then(Result::ok)
                .ok_or_else(failed)?;
            match pool
                .render_portable(lifted.alone, scale, pixels, 1, Ticket::new())
                .await
            {
                Ok(Ok(bitmap)) => Ok(bitmap),
                _ => Err(failed()),
            }
        }
    }

    /// Renders `rect` of `page` at twice the screen's pixels.
    pub fn render_area(
        &self,
        page: usize,
        rect: Rect,
    ) -> Option<impl std::future::Future<Output = Result<Bitmap, String>> + use<>> {
        let display = self.displays.get(&page).cloned()?;
        let scale = layout::points_to_pixels(self.layout.zoom) * self.device_scale * 2.0;
        let area = PixelRect {
            x: (rect.x0 * scale).round() as i32,
            y: (rect.y0 * scale).round() as i32,
            width: (rect.width() * scale).round().max(1.0) as u32,
            height: (rect.height() * scale).round().max(1.0) as u32,
        };
        let receiver = self
            .pool
            .render_portable(display, scale, area, 2, Ticket::new());
        Some(async move {
            match receiver.await {
                Ok(Ok(bitmap)) => Ok(bitmap),
                _ => Err(crate::fl!("markup-render-area-failed")),
            }
        })
    }

    pub fn copy_area(&mut self) -> Option<Task<PdfMessage>> {
        let (page, rect) = self.edit.area?;
        let display = self.displays.get(&page).cloned()?;
        // Twice the screen's pixels, for a sharp copy.
        let scale = layout::points_to_pixels(self.layout.zoom) * self.device_scale * 2.0;
        let area = PixelRect {
            x: (rect.x0 * scale).round() as i32,
            y: (rect.y0 * scale).round() as i32,
            width: (rect.width() * scale).round().max(1.0) as u32,
            height: (rect.height() * scale).round().max(1.0) as u32,
        };
        let receiver = self
            .pool
            .render_portable(display, scale, area, 2, Ticket::new());
        Some(Task::perform(
            async move {
                let bitmap = match receiver.await {
                    Ok(Ok(bitmap)) => bitmap,
                    _ => return Err(crate::fl!("markup-render-area-failed")),
                };
                crate::bg::spawn(move || copy_png(&bitmap))
                    .await
                    .unwrap_or_else(|_| Err(crate::fl!("markup-copy-stopped")))
            },
            |result: Result<(), String>| PdfMessage::Editing(EditMessage::Copied(result.err())),
        ))
    }
}
