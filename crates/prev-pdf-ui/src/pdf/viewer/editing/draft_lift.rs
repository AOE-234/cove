use super::*;

impl PdfViewer {
    /// Renders the page without `annotation`, and `annotation` alone, over
    /// its area at the current zoom.
    pub(super) fn lift(&mut self, page: usize, annotation: &Annotation) -> Task<PdfMessage> {
        self.lift_inner(page, annotation, true)
    }

    /// Lightweight lift for Circle Eraser: renders ONLY the page background
    /// without `annotation` (skipping `alone` completely) and clips to the
    /// visible page region so large zoomed-in strokes never stall.
    pub(in crate::pdf::viewer) fn lift_background_only(
        &mut self,
        page: usize,
        annotation: &Annotation,
    ) -> Task<PdfMessage> {
        self.lift_inner(page, annotation, false)
    }

    fn lift_inner(
        &mut self,
        page: usize,
        annotation: &Annotation,
        render_alone: bool,
    ) -> Task<PdfMessage> {
        // The same annotation, unchanged, at the same zoom: its images are
        // still good.
        if render_alone
            && let Some(kept) = self.edit.lift_kept.take()
            && kept.circle.is_none()
            && kept.page == page
            && kept.id == annotation.id
            && kept.original == annotation.rect
            && kept.generation == self.generation(page)
            && kept.scale == self.render_scale()
            && kept
                .images
                .as_ref()
                .is_none_or(|(_, alone)| alone.is_some())
        {
            self.edit.lift = Some(kept);
            return Task::none();
        }
        let margin = lift_margin(annotation);
        let rect = annotation.rect;
        let mut area = Rect::new(
            rect.x0 - margin,
            rect.y0 - margin,
            rect.x1 + margin,
            rect.y1 + margin,
        );
        if !render_alone && let Some(visible) = self.visible_on_page(page, DRAFT_SLACK) {
            let clipped = Rect::new(
                area.x0.max(visible.x0),
                area.y0.max(visible.y0),
                area.x1.min(visible.x1),
                area.y1.min(visible.y1),
            );
            if clipped.width() > 0.0 && clipped.height() > 0.0 {
                area = clipped;
            }
        }
        self.edit.lift = Some(Lift {
            page,
            id: annotation.id.clone(),
            generation: self.generation(page),
            area,
            original: rect,
            scale: self.render_scale(),
            images: None,
            uploaded: None,
            placed: None,
            draft: None,
            drafting: false,
            drafted: false,
            reshaped: None,
            circle: None,
            source: None,
        });
        let scale = self.render_scale();
        let pixels = PixelRect {
            x: (area.x0 * scale).floor() as i32,
            y: (area.y0 * scale).floor() as i32,
            width: (area.width() * scale).ceil().max(1.0) as u32 + 1,
            height: (area.height() * scale).ceil().max(1.0) as u32 + 1,
        };
        // Drawn exactly over the pixels it was rendered from, so the page
        // and the lifted annotation line up when the page takes over.
        let area = Rect::new(
            pixels.x as f32 / scale,
            pixels.y as f32 / scale,
            (pixels.x + pixels.width as i32) as f32 / scale,
            (pixels.y + pixels.height as i32) as f32 / scale,
        );
        if let Some(lift) = self.edit.lift.as_mut() {
            lift.area = area;
        }
        let receiver = self.handle.lift(page, annotation.id.clone());
        let pool = std::sync::Arc::clone(&self.pool);
        let id = annotation.id.clone();
        let mode = self.paper_mode();
        let ink = paper::moving_ink(annotation, mode);
        let images = self.image_edits(page).to_vec();
        self.picture(
            None,
            async move {
                let lifted = receiver.await.ok()?.ok()?;
                let background = paper::screen_images(Arc::clone(&lifted.without), mode, &images);
                let without = pool.render(background, scale, pixels, 1, Ticket::new());
                let handle = |bitmap: Bitmap| {
                    ImageHandle::from_rgba(bitmap.width, bitmap.height, bitmap.pixels)
                };
                if render_alone {
                    let overlay = paper::for_ink(lifted.alone, ink);
                    let alone = pool.render(overlay, scale, pixels, 1, Ticket::new());
                    let (without, alone) = (without.await.ok()?.ok()?, alone.await.ok()?.ok()?);
                    Some((handle(without), Some(handle(alone)), Source(lifted.without)))
                } else {
                    let without = without.await.ok()?.ok()?;
                    Some((handle(without), None, Source(lifted.without)))
                }
            },
            move |images| PdfMessage::Editing(EditMessage::Lifted(id, images)),
        )
    }

    /// The lift's images and where to draw them on `page`: the page without
    /// the annotation over its old place, and the annotation where the
    /// pointer has it.
    pub fn lift_images(&self, page: usize) -> Option<(&ImageHandle, Rect, &ImageHandle, Rect)> {
        let lift = self
            .edit
            .lift
            .as_ref()
            .filter(|lift| lift.page == page && lift.circle.is_none())?;
        // A press is not a move until the pointer goes somewhere.
        if lift.placed.is_none() && !self.moving() {
            return None;
        }
        let (without, Some(alone)) = lift.images.as_ref()? else {
            return None;
        };
        let moved = match (&lift.placed, self.preview()) {
            (Some(placed), _) => *placed,
            (None, Some((_, moved))) if moved.id == lift.id => moved.rect,
            _ => self.annotation(page, &lift.id)?.rect,
        };
        let line = self
            .annotation(page, &lift.id)
            .is_some_and(|annotation| matches!(annotation.kind, Kind::Line { .. }));
        if self.reshaping() || lift.reshaped.is_some() {
            if let Some(draft) = &lift.draft {
                // A line shows where it was rendered: stretched between
                // other ends, its arrow heads would bend.
                let target = if line {
                    draft.area
                } else {
                    stretched(draft.shape.rect, draft.area, moved)
                };
                return Some((without, lift.area, &draft.image, target));
            }
            // As it was, until its first draft is ready.
            if line {
                return Some((without, lift.area, alone, lift.area));
            }
        }
        Some((
            without,
            lift.area,
            alone,
            stretched(lift.original, lift.area, moved),
        ))
    }

    /// Renders a loupe as it is now, from the page without it: what is
    /// under its middle, magnified, cut round with its border, as its stamp
    /// will show it. Made here, at the screen's resolution, rather than as
    /// a stamp, which would add an image to the document at every step.
    fn draft_loupe(
        &self,
        shaped: Annotation,
        source: Arc<dyn PageDisplay>,
        scale: f32,
    ) -> Task<PdfMessage> {
        let rect = shaped.rect;
        let center = rect.center();
        let magnified = scale * LOUPE_ZOOM;
        let (width, height) = (rect.width() / LOUPE_ZOOM, rect.height() / LOUPE_ZOOM);
        let pixels = PixelRect {
            x: ((center.x - width / 2.0) * magnified).round() as i32,
            y: ((center.y - height / 2.0) * magnified).round() as i32,
            width: (width * magnified).round().max(1.0) as u32,
            height: (height * magnified).round().max(1.0) as u32,
        };
        // The rendered area starts where rounding to whole pixels put it;
        // the image moves by as much, magnified, so what it shows sits
        // where the loupe's stamp will put it.
        let (left, top) = (
            rect.x0 + (pixels.x as f32 / magnified - (center.x - width / 2.0)) * LOUPE_ZOOM,
            rect.y0 + (pixels.y as f32 / magnified - (center.y - height / 2.0)) * LOUPE_ZOOM,
        );
        let area = Rect::new(
            left,
            top,
            left + pixels.width as f32 / scale,
            top + pixels.height as f32 / scale,
        );
        let border = LOUPE_BORDER_WIDTH * scale;
        let receiver = self
            .pool
            .render(source, magnified, pixels, 1, Ticket::new());
        self.current(
            async move {
                let mut bitmap = receiver.await.ok()?.ok()?;
                round_with_border(&mut bitmap, border, LOUPE_BORDER);
                Some(ImageHandle::from_rgba(
                    bitmap.width,
                    bitmap.height,
                    bitmap.pixels,
                ))
            },
            move |image| {
                PdfMessage::Editing(EditMessage::Drafted(Box::new(DraftRender {
                    shape: shaped,
                    area,
                    image,
                })))
            },
        )
    }

    /// Asks for the annotation being reshaped to be rendered as it is now,
    /// unless a render is under way or the last one already shows it.
    pub(in crate::pdf::viewer) fn request_draft(&mut self) -> Task<PdfMessage> {
        let shaped = match &self.edit.drag {
            Some(Drag::Move {
                original,
                handle,
                from,
                current,
                ..
            }) if redrawn(original, *handle) => {
                if !self.moving() {
                    return Task::none();
                }
                self.dragged(self.drag_page(), original, *handle, *from, *current)
            }
            _ => match self.edit.lift.as_ref().and_then(|lift| {
                if let Some(circle) = &lift.circle {
                    return circle
                        .after
                        .as_ref()
                        .filter(|a| matches!(a.kind, Kind::Markup { .. }))
                        .cloned();
                }
                lift.reshaped.clone()
            }) {
                Some(reshaped) => reshaped,
                None => return Task::none(),
            },
        };
        let scale = self.render_scale();
        let visible = self
            .edit
            .lift
            .as_ref()
            .and_then(|lift| self.visible_on_page(lift.page, DRAFT_SLACK));
        let Some(lift) = self.edit.lift.as_mut().filter(|lift| lift.id == shaped.id) else {
            return Task::none();
        };
        if lift.drafting
            || lift
                .draft
                .as_ref()
                .is_some_and(|draft| draft.shape == shaped)
        {
            return Task::none();
        }
        if is_loupe(&shaped) {
            let Some(Source(source)) = lift.source.clone() else {
                return Task::none();
            };
            lift.drafting = true;
            return self.draft_loupe(shaped, source, scale);
        }
        lift.drafting = true;
        let fresh = !lift.drafted;
        lift.drafted = true;
        let page = lift.page;
        let margin = draft_margin(&shaped);
        let rect = shaped.rect;
        let mut wanted = Rect::new(
            rect.x0 - margin,
            rect.y0 - margin,
            rect.x1 + margin,
            rect.y1 + margin,
        );
        if lift.circle.is_some() {
            // Also cover the parts that vanished, even if the outermost line
            // was removed and the surviving annotation is much smaller.
            wanted = lift.area;
        }
        // Only what can be seen, and a little more for the pointer to go
        // on into: a large annotation zoomed in would otherwise render
        // and upload far more than the screen at every step.
        if let Some(visible) = visible {
            wanted = Rect::new(
                wanted.x0.max(visible.x0),
                wanted.y0.max(visible.y0),
                wanted.x1.min(visible.x1),
                wanted.y1.min(visible.y1),
            );
            if wanted.width() <= 0.0 || wanted.height() <= 0.0 {
                lift.drafting = false;
                lift.drafted = !fresh;
                return Task::none();
            }
        }
        let pixels = PixelRect {
            x: (wanted.x0 * scale).floor() as i32,
            y: (wanted.y0 * scale).floor() as i32,
            width: (wanted.width() * scale).ceil().max(1.0) as u32 + 1,
            height: (wanted.height() * scale).ceil().max(1.0) as u32 + 1,
        };
        let area = Rect::new(
            pixels.x as f32 / scale,
            pixels.y as f32 / scale,
            (pixels.x + pixels.width as i32) as f32 / scale,
            (pixels.y + pixels.height as i32) as f32 / scale,
        );
        let receiver = self.handle.draft(page, shaped.clone(), fresh);
        let pool = std::sync::Arc::clone(&self.pool);
        let mode = self.paper_mode();
        let ink = paper::moving_ink(&shaped, mode);
        let images = self.image_edits(page).to_vec();
        let opaque = matches!(shaped.kind, Kind::Markup { .. });
        self.picture(
            None,
            async move {
                let display = receiver.await.ok()?.ok()?;
                let display = if opaque {
                    paper::screen_images(display, mode, &images)
                } else {
                    paper::for_ink(display, ink)
                };
                let bitmap = pool
                    .render(display, scale, pixels, 1, Ticket::new())
                    .await
                    .ok()?
                    .ok()?;
                Some(ImageHandle::from_rgba(
                    bitmap.width,
                    bitmap.height,
                    bitmap.pixels,
                ))
            },
            move |image| {
                PdfMessage::Editing(EditMessage::Drafted(Box::new(DraftRender {
                    shape: shaped,
                    area,
                    image,
                })))
            },
        )
    }

    pub fn pending_overlays(&self, page: usize) -> impl Iterator<Item = &Annotation> {
        self.pending_paint(page).map(|o| &o.annotation)
    }

    pub(in crate::pdf) fn pending_paint(
        &self,
        page: usize,
    ) -> impl Iterator<Item = &PendingOverlay> {
        self.edit.pending_overlays.iter().filter(move |o| {
            o.page == page
                && !self
                    .placed_lift(page, &o.annotation.id)
                    .is_some_and(|lift| lift.images.is_some())
        })
    }

    /// The let-go move of mark `id`, which paints its own background and draft.
    pub(super) fn placed_lift(&self, page: usize, id: &str) -> Option<&Lift> {
        self.edit
            .lift
            .as_ref()
            .filter(|l| l.page == page && l.id == id && l.placed.is_some())
    }

    /// Drops pending vector overlays once the updated page tiles for their
    /// committed generation have finished rendering.
    pub(in crate::pdf::viewer) fn settle_pending_overlays(&mut self) {
        if self.edit.pending_overlays.is_empty() {
            return;
        }
        let mut ready_pages: Vec<usize> = self
            .edit
            .pending_overlays
            .iter()
            .filter_map(|overlay| overlay.min_generation.map(|_| overlay.page))
            .collect();
        ready_pages.sort_unstable();
        ready_pages.dedup();
        let ready: std::collections::HashSet<usize> = ready_pages
            .into_iter()
            .filter(|&page| self.page_tiles_ready(page))
            .collect();
        let generations = &self.generations;
        self.edit.pending_overlays.retain(|overlay| {
            let Some(min_gen) = overlay.min_generation else {
                return true;
            };
            let current_gen = generations.get(&overlay.page).copied().unwrap_or(0);
            !(current_gen >= min_gen && ready.contains(&overlay.page))
        });
    }

    /// Ends the lift once the page shows the annotation in its new place.
    pub(in crate::pdf::viewer) fn settle_lift(&mut self) {
        if let Some(preview) = &self.edit.preview_tiles
            && self.generation(preview.page) > preview.source + 1
            && self.page_tiles_ready(preview.page)
        {
            self.edit.preview_tiles = None;
        }
        self.settle_pending_overlays();
        let Some(lift) = &self.edit.lift else {
            return;
        };
        if lift.placed.is_none() {
            return;
        }
        let page = lift.page;
        let circle_acknowledged = lift.circle.as_ref().is_none_or(|paint| {
            paint
                .order
                .is_some_and(|order| self.edits_shown.get(&page).copied().unwrap_or(0) >= order)
        });
        if circle_acknowledged
            && self.generation(page) > lift.generation
            && self.page_tiles_ready(page)
        {
            self.edit.lift = None;
        }
    }

    pub(super) fn render_loupe(
        &mut self,
        page: usize,
        annotation: Annotation,
        before: Option<Annotation>,
        source: Option<Arc<dyn PageDisplay>>,
    ) -> Task<PdfMessage> {
        let Some(display) = source.or_else(|| self.displays.get(&page).cloned()) else {
            return Task::none();
        };
        let rect = annotation.rect;
        let center = rect.center();
        let (width, height) = (rect.width() / LOUPE_ZOOM, rect.height() / LOUPE_ZOOM);
        let scale = LOUPE_RESOLUTION * LOUPE_ZOOM;
        let area = PixelRect {
            x: ((center.x - width / 2.0) * scale).round() as i32,
            y: ((center.y - height / 2.0) * scale).round() as i32,
            width: (width * scale).round().max(1.0) as u32,
            height: (height * scale).round().max(1.0) as u32,
        };
        // The magnified pixels are saved into the file: the page's own colours.
        let receiver = self
            .pool
            .render_portable(display, scale, area, 2, Ticket::new());
        self.current(receiver, move |result| {
            PdfMessage::Editing(EditMessage::LoupeRendered(Box::new(LoupeRender {
                page,
                annotation: annotation.clone(),
                before: before.clone(),
                image: result.ok().and_then(Result::ok).map(Arc::new),
            })))
        })
    }
}
