use super::*;

impl PdfViewer {
    /// Points per logical pixel at the current zoom.
    pub(super) fn points_per_pixel(&self) -> f32 {
        1.0 / layout::points_to_pixels(self.layout.zoom)
    }

    pub fn annotation(&self, page: usize, id: &str) -> Option<&Annotation> {
        self.markup
            .get(&page)?
            .annotations
            .iter()
            .find(|annotation| annotation.id == id)
    }

    pub fn selected_annotation(&self) -> Option<(usize, &Annotation)> {
        let (page, id) = self.edit.selected.as_ref()?;
        Some((*page, self.annotation(*page, id)?))
    }

    /// Whether the annotation being pressed on has moved far enough to
    /// count as a move rather than a click.
    pub(super) fn moving(&self) -> bool {
        match &self.edit.drag {
            Some(Drag::Move {
                from,
                current,
                handle,
                original,
                ..
            }) => self.moved_handle(original, *handle, *from, *current),
            _ => false,
        }
    }

    fn moved_handle(&self, original: &Annotation, handle: Handle, from: Point, to: Point) -> bool {
        if original.kind == Kind::FreeText && handle != Handle::Body {
            from != to
        } else {
            self.moved_from(from, to)
        }
    }

    /// Whether a mark pressed at `from` and dragged to `current`, both in
    /// points of the page, has gone far enough to move: `MOVE_SLOP` on
    /// screen at any zoom, and never less of the page than before.
    fn moved_from(&self, from: Point, current: Point) -> bool {
        let reach = (CLICK_DISTANCE / 2.0).max(MOVE_SLOP * self.points_per_pixel());
        (current.x - from.x).hypot(current.y - from.y) >= reach
    }

    pub(in crate::pdf) fn live_ink(&self) -> Option<(usize, &markup::LiveStroke, Style)> {
        let Drag::Stroke { page, ink, sketch } = self.edit.drag.as_ref()? else {
            return None;
        };
        let mut style = self.edit.pen_style();
        if *sketch {
            style.dashed = false;
        }
        Some((*page, ink, style))
    }

    /// The annotation being created or moved, as it would look now. A
    /// press that has not moved yet shows nothing new.
    pub fn preview(&self) -> Option<(usize, Annotation)> {
        if matches!(self.edit.drag, Some(Drag::Move { .. })) && !self.moving() {
            return None;
        }
        // A lifted annotation moves once its images are ready, so the
        // handles and the annotation go together.
        if let Some(Drag::Move {
            original, handle, ..
        }) = &self.edit.drag
            && (original.kind != Kind::FreeText || *handle == Handle::Body)
            && self
                .edit
                .lift
                .as_ref()
                .is_some_and(|lift| lift.id == original.id && lift.images.is_none())
        {
            return None;
        }
        match self.edit.drag.as_ref()? {
            // Freehand ink is borrowed by the canvas, never cloned for preview.
            Drag::Stroke { .. } => None,
            Drag::Create {
                page,
                creation: Creation::Shape(shape),
                start,
                current,
            } => {
                let (start, end) = self.constrained(*shape, *start, *current);
                Some((
                    *page,
                    markup::shape_annotation(*shape, start, end, self.edit.style),
                ))
            }
            Drag::Create {
                page,
                creation: Creation::TextBox,
                start,
                current,
            } => {
                let mut annotation =
                    Annotation::new("", Kind::Square, markup::normalized(*start, *current));
                annotation.style = Style {
                    color: Some(Rgb::new(0.4, 0.4, 0.4)),
                    line_width: 1.0,
                    dashed: true,
                    ..Style::default()
                };
                Some((*page, annotation))
            }
            Drag::Create {
                page,
                creation: Creation::Redact,
                start,
                current,
            } => Some((
                *page,
                redaction(
                    markup::normalized(*start, *current),
                    self.edit.tools.redact_fill,
                ),
            )),
            Drag::Create { .. } | Drag::Out { .. } | Drag::Area { .. } | Drag::Erase { .. } => None,
            Drag::Move {
                page,
                original,
                handle,
                from,
                current,
                ..
            } => Some((
                *page,
                self.dragged(*page, original, *handle, *from, *current),
            )),
        }
    }

    /// `annotation` dragged by `handle` from `from` to `current`, kept on
    /// its page: a move stops at the page's edges, and a handle goes no
    /// farther than them.
    pub(super) fn dragged(
        &self,
        page: usize,
        annotation: &Annotation,
        handle: Handle,
        from: Point,
        current: Point,
    ) -> Annotation {
        let current = match self.info.page_sizes.get(page) {
            Some(size) => {
                // Bounds that cannot hold the annotation leave it be.
                let between = |value: f32, low: f32, high: f32| {
                    if low <= high {
                        value.clamp(low, high)
                    } else {
                        value
                    }
                };
                match handle {
                    Handle::Body => {
                        let rect = match annotation.kind {
                            Kind::FreeText => annotation.snug_text(),
                            _ => annotation.rect,
                        };
                        Point::new(
                            from.x + between(current.x - from.x, -rect.x0, size.width - rect.x1),
                            from.y + between(current.y - from.y, -rect.y0, size.height - rect.y1),
                        )
                    }
                    Handle::Edge { x, y } if annotation.kind == Kind::FreeText => {
                        // The outline is outside the box. Clamp the edge
                        // itself so it can reach either page boundary.
                        let at = markup::handle_point(annotation.snug_text(), x, y);
                        Point::new(
                            from.x + (current.x - from.x).clamp(-at.x, size.width - at.x),
                            from.y + (current.y - from.y).clamp(-at.y, size.height - at.y),
                        )
                    }
                    _ => Point::new(
                        current.x.clamp(0.0, size.width),
                        current.y.clamp(0.0, size.height),
                    ),
                }
            }
            None => current,
        };
        match handle {
            Handle::Edge { x, y } if annotation.kind == Kind::FreeText => {
                let by = (current.x - from.x, current.y - from.y);
                self.resized_text(page, annotation, (x, y), by)
            }
            _ => markup::dragged(annotation, handle, from, current, self.shift),
        }
    }

    /// The page of the annotation being dragged.
    pub(super) fn drag_page(&self) -> usize {
        match &self.edit.drag {
            Some(Drag::Move { page, .. }) => *page,
            _ => 0,
        }
    }

    /// Shift keeps boxes square and lines at 45 degree steps.
    fn constrained(&self, shape: Shape, start: Point, current: Point) -> (Point, Point) {
        if !self.shift {
            return (start, current);
        }
        let (dx, dy) = (current.x - start.x, current.y - start.y);
        if shape.is_line() {
            let angle = dy.atan2(dx);
            let step = std::f32::consts::FRAC_PI_4;
            let snapped = (angle / step).round() * step;
            let length = dx.hypot(dy);
            return (
                start,
                Point::new(
                    start.x + length * snapped.cos(),
                    start.y + length * snapped.sin(),
                ),
            );
        }
        let side = dx.abs().max(dy.abs());
        (
            start,
            Point::new(start.x + side * dx.signum(), start.y + side * dy.signum()),
        )
    }

    pub(super) fn page_point(&self, page: usize, x: f32, y: f32) -> Point {
        self.layout.to_page(page, x, y).unwrap_or_default()
    }

    fn field_at(&self, page: usize, point: Point) -> Option<&Field> {
        self.markup
            .get(&page)?
            .fields
            .iter()
            .find(|field| field.rect.contains(point) && field.fillable())
    }

    pub(in crate::pdf::viewer) fn pending_erase(&self, page: usize, id: &str) -> bool {
        self.edit
            .pending_annotations
            .values()
            .any(|(p, pending)| *p == page && pending == id)
    }

    /// Annotations on `page` currently queued for deletion/update on the PDF
    /// worker so Object Eraser can give immediate 0 ms visual feedback.
    pub fn pending_erase_annotations(&self, page: usize) -> impl Iterator<Item = &Annotation> {
        self.markup.get(&page).into_iter().flat_map(move |data| {
            data.annotations
                .iter()
                .filter(move |annotation| self.pending_erase(page, &annotation.id))
        })
    }

    fn can_erase(&self, annotation: &Annotation) -> bool {
        match annotation.kind {
            Kind::FreeText => self.edit.tools.erase_text_boxes,
            Kind::Markup { .. } => self.edit.image_mode || self.edit.tools.erase_highlights,
            _ => true,
        }
    }

    pub fn eraser_at(&self, x: f32, y: f32) -> Option<(usize, &Annotation)> {
        let (page, point) = self.layout.hit(x, y)?;
        self.markup
            .get(&page)?
            .erased_by(point, point, markup::HIT_SLOP * self.points_per_pixel())
            .rev()
            .find(|annotation| {
                self.can_erase(annotation) && !self.pending_erase(page, &annotation.id)
            })
            .map(|annotation| (page, annotation))
    }

    fn erase(&mut self, page: usize, id: String) -> Task<PdfMessage> {
        self.remove_id(page, id, prev_chrome::undo::Label::Step("erase"))
    }

    fn erase_segment(&mut self, a: Point, b: Point) -> Task<PdfMessage> {
        let visible = Rect::new(
            self.view.x,
            self.view.y,
            self.view.right(),
            self.view.bottom(),
        );
        let Some((a, b)) = markup::clip_segment(visible, a, b) else {
            return Task::none();
        };
        if a == b {
            return Task::none();
        }
        let slop = markup::HIT_SLOP * self.points_per_pixel();
        let mut hits = Vec::new();
        for page in self.layout.visible_pages(&self.view) {
            let Some(data) = self.markup.get(&page) else {
                continue;
            };
            let size = self.info.page_sizes[page];
            let Some((a, b)) = markup::clip_segment(
                Rect::new(0.0, 0.0, size.width, size.height),
                self.page_point(page, a.x, a.y),
                self.page_point(page, b.x, b.y),
            ) else {
                continue;
            };
            hits.extend(
                data.erased_by(a, b, slop)
                    .filter(|note| self.can_erase(note) && !self.pending_erase(page, &note.id))
                    .map(|note| (page, note.id.clone())),
            );
        }
        Task::batch(hits.into_iter().map(|(page, id)| self.erase(page, id)))
    }

    pub(in crate::pdf::viewer) fn erase_drag(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<Task<PdfMessage>> {
        if self.edit.circle.is_some() {
            return Some(self.circle_segment(Point::new(x, y)));
        }
        let Some(Drag::Erase { last }) = self.edit.drag.as_mut() else {
            return None;
        };
        let point = Point::new(x, y);
        let previous = std::mem::replace(last, point);
        Some(self.erase_segment(previous, point))
    }

    /// The frame drawn around the box being typed in.
    pub fn typing_frame(&self, text: &Annotation) -> Rect {
        markup::text_frame(text, self.points_per_pixel())
    }

    pub(in crate::pdf) fn typing_handle(
        &self,
        x: f32,
        y: f32,
    ) -> Option<(usize, Annotation, Handle, Point)> {
        let (page, draft) = self.typing_box()?;
        let point = self.page_point(page, x, y);
        let edge = markup::hit_side(self.typing_frame(&draft), point, self.points_per_pixel())?;
        Some((page, draft, edge, point))
    }

    /// Handles a press for the markup tools, annotations and form fields.
    /// `None` leaves it to text selection.
    pub(in crate::pdf::viewer) fn editing_press(
        &mut self,
        x: f32,
        y: f32,
        clicks: u8,
    ) -> Option<Task<PdfMessage>> {
        let mut tasks = Vec::new();
        if let Some((page, draft, handle, from)) = self.typing_handle(x, y) {
            self.edit.drag = Some(Drag::Move {
                page,
                original: Box::new(draft),
                handle,
                from,
                current: from,
                opens: false,
            });
            return Some(Task::none());
        }
        if self.edit.text.is_some() {
            tasks.push(self.commit_text());
        }
        if self.edit.field.is_some() {
            tasks.push(self.commit_field());
        }
        self.edit.pending_tab = None;
        let hit = self.layout.hit(x, y);
        let create = |creation| {
            hit.map(|(page, point)| Drag::Create {
                page,
                creation,
                start: point,
                current: point,
            })
        };
        match self.edit.tool {
            Tool::Eraser => {
                self.edit.selected = None;
                let point = Point::new(x, y);
                if let Some(radius) = self.circle_eraser_radius() {
                    tasks.push(self.finish_circle_erase());
                    self.edit.circle =
                        Some(CircleSwipe::new(point, radius * self.points_per_pixel()));
                    tasks.push(self.circle_segment(point));
                    return Some(Task::batch(tasks));
                }
                self.edit.drag = Some(Drag::Erase {
                    last: Point::new(x, y),
                });
                if let Some((page, annotation)) = self.eraser_at(x, y) {
                    tasks.push(self.erase(page, annotation.id.clone()));
                }
                return Some(Task::batch(tasks));
            }
            Tool::Draw | Tool::Sketch => {
                self.edit.selected = None;
                self.edit.drag = hit.map(|(page, point)| Drag::Stroke {
                    page,
                    ink: markup::LiveStroke::new(point),
                    sketch: self.edit.tool == Tool::Sketch,
                });
                return Some(Task::batch(tasks));
            }
            Tool::Stamp(stamp) => {
                self.edit.drag = create(Creation::Stamp(stamp));
                return Some(Task::batch(tasks));
            }
            Tool::Shape(shape) => {
                self.edit.selected = None;
                self.edit.drag = create(Creation::Shape(shape));
                return Some(Task::batch(tasks));
            }
            Tool::TextBox => {
                // A box made earlier is typed in where it is clicked, as a
                // note is with its tool, and moved or reshaped by a drag,
                // rather than covered by a new one.
                let held = self
                    .text_box_at(x, y)
                    .map(|(page, text, handle, point)| (page, text.clone(), handle, point));
                match held {
                    Some((page, text, handle, point)) => {
                        self.edit.selected = Some((page, text.id.clone()));
                        tasks.push(self.start_move(page, text, handle, point));
                        if let Some(Drag::Move { opens, .. }) = &mut self.edit.drag {
                            *opens = handle == Handle::Body;
                        }
                    }
                    None => {
                        self.edit.selected = None;
                        self.edit.drag = create(Creation::TextBox);
                    }
                }
                return Some(Task::batch(tasks));
            }
            Tool::Note => {
                // Clicking an existing sticky note while Note tool is active selects
                // and opens it instead of creating a duplicate on top.
                if let Some((page, point)) = hit {
                    let slop = markup::HIT_SLOP * self.points_per_pixel().max(1.0);
                    if let Some(existing) = self.markup.get(&page).and_then(|markup| {
                        markup
                            .hit(point, slop)
                            .filter(|annotation| annotation.kind == Kind::Note)
                            .cloned()
                    }) {
                        self.edit.selected = Some((page, existing.id.clone()));
                        self.open_text(page, &existing);
                        return Some(Task::batch(tasks));
                    }
                }
                self.edit.selected = None;
                self.edit.drag = create(Creation::Note);
                return Some(Task::batch(tasks));
            }
            Tool::Area => {
                self.edit.selected = None;
                self.edit.drag = match self.area_handle_at(x, y) {
                    Some((page, original, handle, from)) => Some(Drag::Area {
                        page,
                        original,
                        handle,
                        from,
                    }),
                    None => {
                        self.edit.area = None;
                        create(Creation::Area)
                    }
                };
                return Some(Task::batch(tasks));
            }
            Tool::Highlight(_) => {
                self.edit.selected = None;
                tasks.push(self.text_press(x, y, clicks));
                return Some(Task::batch(tasks));
            }
            Tool::Redact => {
                let held = self
                    .redaction_at(x, y)
                    .map(|(page, mark, handle, point)| (page, mark.clone(), handle, point));
                match held {
                    Some((page, mark, handle, point)) => {
                        self.edit.selected = Some((page, mark.id.clone()));
                        tasks.push(self.start_move(page, mark, handle, point));
                    }
                    None => {
                        self.edit.selected = None;
                        self.edit.drag = create(Creation::Redact);
                    }
                }
                return Some(Task::batch(tasks));
            }
            Tool::Select => {}
        }

        let per_pixel = self.points_per_pixel();
        if let Some((page, annotation)) = self
            .selected_annotation()
            .map(|(page, annotation)| (page, annotation.clone()))
        {
            let point = self.page_point(page, x, y);
            if let Some(handle) = markup::hit_handle(&annotation, point, per_pixel) {
                if clicks >= 2 && self.open_text_at(page, &annotation, point) {
                    return Some(Task::batch(tasks));
                }
                let opens = annotation.kind == Kind::FreeText && handle == Handle::Body;
                tasks.push(self.start_move(page, annotation, handle, point));
                if let Some(Drag::Move { opens: click, .. }) = &mut self.edit.drag {
                    *click |= opens;
                }
                return Some(Task::batch(tasks));
            }
        }
        if let Some((page, point)) = hit {
            let slop = markup::HIT_SLOP * per_pixel.max(1.0);
            let found = self
                .markup
                .get(&page)
                .and_then(|markup| markup.hit(point, slop).cloned());
            if let Some(annotation) = found {
                self.edit.selected = Some((page, annotation.id.clone()));
                // A note moves when dragged, and opens when clicked, once
                // it is let go without moving.
                let opens = clicks >= 2 && annotation.kind == Kind::FreeText;
                if opens {
                    self.open_text_at(page, &annotation, point);
                } else {
                    tasks.push(self.start_move(page, annotation, Handle::Body, point));
                }
                return Some(Task::batch(tasks));
            }
            if let Some(field) = self.field_at(page, point).cloned() {
                self.edit.selected = None;
                tasks.push(self.press_field(page, field));
                return Some(Task::batch(tasks));
            }
            if !self.is_over_text(x, y)
                && let Some(mask) = self
                    .markup
                    .get(&page)
                    .and_then(|markup| markup::hit_mask(&markup.annotations, point))
            {
                self.edit.selected = Some((page, mask.id.clone()));
                return Some(Task::batch(tasks));
            }
        }
        self.edit.selected = None;
        if tasks.is_empty() {
            None
        } else {
            tasks.push(self.text_press(x, y, clicks));
            Some(Task::batch(tasks))
        }
    }

    fn start_move(
        &mut self,
        page: usize,
        annotation: Annotation,
        handle: Handle,
        point: Point,
    ) -> Task<PdfMessage> {
        let allowed = match handle {
            Handle::Body => markup::movable(&annotation),
            Handle::Edge { .. } => markup::resizable(&annotation),
            Handle::LineStart | Handle::LineEnd => true,
        };
        if !allowed {
            return Task::none();
        }
        // Masks cover the page.
        let lifts = annotation.kind.is_editable() && !markup::is_mask(&annotation);
        let task = if lifts {
            self.lift(page, &annotation)
        } else {
            Task::none()
        };
        self.edit.drag = Some(Drag::Move {
            page,
            opens: annotation.kind == Kind::Note,
            original: Box::new(annotation),
            handle,
            from: point,
            current: point,
        });
        task
    }

    /// Whether a handle that reshapes the selected annotation is being
    /// dragged, rather than the annotation moved whole.
    pub(super) fn reshaping(&self) -> bool {
        matches!(
            &self.edit.drag,
            Some(Drag::Move { handle, original, .. }) if redrawn(original, *handle)
        ) && self.moving()
    }

    /// Whether a drag that draws, makes or moves an annotation is under
    /// way, which scrolls the view at its edge.
    pub(in crate::pdf::viewer) fn edge_scrolls(&self) -> bool {
        match &self.edit.drag {
            Some(Drag::Stroke { .. } | Drag::Create { .. } | Drag::Area { .. }) => true,
            Some(Drag::Move { .. }) => self.moving(),
            Some(Drag::Out { .. } | Drag::Erase { .. }) | None => false,
        }
    }

    /// Whether a drag is making, moving or reshaping a mark or the chosen
    /// area, which it goes on doing while the pointer is out of the window.
    pub fn shaping_mark(&self) -> bool {
        matches!(
            self.edit.drag,
            Some(Drag::Create { .. } | Drag::Move { .. } | Drag::Area { .. })
        )
    }

    /// The handle being dragged, so the pointer keeps its shape all the
    /// way, wherever it goes.
    pub fn dragged_handle(&self) -> Option<Handle> {
        match &self.edit.drag {
            Some(Drag::Move { handle, .. } | Drag::Area { handle, .. }) => Some(*handle),
            _ => None,
        }
    }

    /// The area to outline, and whether it shows its handles: the chosen
    /// one, or one being drawn.
    pub fn shown_area(&self) -> Option<(usize, Rect, bool)> {
        if let Some((page, rect)) = self.edit.area {
            return Some((page, rect, true));
        }
        match &self.edit.drag {
            Some(Drag::Create {
                page,
                creation: Creation::Area,
                start,
                current,
            }) => Some((*page, markup::normalized(*start, *current), false)),
            _ => None,
        }
    }

    /// The handle of the chosen area under `x`, `y` in document space,
    /// with the area's page, the area and the point on the page.
    pub fn area_handle_at(&self, x: f32, y: f32) -> Option<(usize, Rect, Handle, Point)> {
        let (page, rect) = self.edit.area?;
        let point = self.layout.to_page(page, x, y)?;
        let handle = markup::HANDLE_PIXELS * self.points_per_pixel();
        markup::hit_edge(rect, point, handle).map(|edge| (page, rect, edge, point))
    }

    /// The redaction mark a press with the redaction tool at `x`, `y` in
    /// document space takes hold of.
    pub fn redaction_at(&self, x: f32, y: f32) -> Option<(usize, &Annotation, Handle, Point)> {
        self.held_at(x, y, &Kind::Redact)
    }

    /// The text box a press with the text tool at `x`, `y` in document
    /// space takes hold of.
    pub fn text_box_at(&self, x: f32, y: f32) -> Option<(usize, &Annotation, Handle, Point)> {
        self.held_at(x, y, &Kind::FreeText)
    }

    /// The mark of `kind` a press with its own tool takes hold of, as the
    /// select tool would: a handle of the selected mark, or any mark's body.
    /// With the mark come its page, the part pressed and the point on the
    /// page.
    fn held_at(&self, x: f32, y: f32, kind: &Kind) -> Option<(usize, &Annotation, Handle, Point)> {
        let per_pixel = self.points_per_pixel();
        if let Some((page, mark)) = self.selected_annotation()
            && mark.kind == *kind
            && let Some(point) = self.layout.to_page(page, x, y)
            && let Some(handle) = markup::hit_handle(mark, point, per_pixel)
        {
            return Some((page, mark, handle, point));
        }
        let (page, point) = self.layout.hit(x, y)?;
        let slop = markup::HIT_SLOP * per_pixel.max(1.0);
        let mark = self.markup.get(&page)?.hit(point, slop)?;
        (mark.kind == *kind).then_some((page, mark, Handle::Body, point))
    }

    /// The chosen area as of `original` with `handle` dragged from `from`
    /// to `to`, which stays on the page.
    fn reshaped_area(
        &self,
        page: usize,
        original: Rect,
        handle: Handle,
        from: Point,
        to: Point,
    ) -> Rect {
        let Handle::Edge { x, y } = handle else {
            return original;
        };
        let to = match self.info.page_sizes.get(page) {
            Some(size) => Point::new(to.x.clamp(0.0, size.width), to.y.clamp(0.0, size.height)),
            None => to,
        };
        markup::resized(original, x, y, to.x - from.x, to.y - from.y, self.shift)
    }

    /// The part of `page` in view, in page points, with `slack` logical
    /// pixels more on each side.
    pub(super) fn visible_on_page(&self, page: usize, slack: f32) -> Option<Rect> {
        let view = &self.view;
        let start = self.layout.to_page(page, view.x - slack, view.y - slack)?;
        let end = self.layout.to_page(
            page,
            view.x + view.width + slack,
            view.y + view.height + slack,
        )?;
        Some(Rect::new(start.x, start.y, end.x, end.y))
    }

    pub(in crate::pdf::viewer) fn editing_drag(&mut self, x: f32, y: f32) -> bool {
        let Some(drag) = self.edit.drag.as_mut() else {
            return false;
        };
        if let Drag::Area {
            page,
            original,
            handle,
            from,
        } = *drag
        {
            if let Some(to) = self.layout.to_page(page, x, y) {
                self.edit.area = Some((page, self.reshaped_area(page, original, handle, from, to)));
            }
            return true;
        }
        let page = match drag {
            Drag::Stroke { page, .. } | Drag::Create { page, .. } | Drag::Move { page, .. } => {
                *page
            }
            Drag::Area { .. } | Drag::Erase { .. } => return true,
            Drag::Out { start, out } => {
                // Past a small move, the drag leaves for other windows.
                if (x - start.0).abs() + (y - start.1).abs() > 4.0 {
                    let out = out.clone();
                    self.edit.drag = None;
                    self.press = None;
                    self.requests.push(Request::DragOut(out));
                }
                return true;
            }
        };
        // A page no longer laid out, as after Page Down in a single page
        // view, has no such point: the drag stays where it was.
        let Some(point) = self.layout.to_page(page, x, y) else {
            return true;
        };
        match drag {
            Drag::Stroke { ink, .. } => ink.push(point),
            Drag::Create { current, .. } | Drag::Move { current, .. } => *current = point,
            Drag::Out { .. } | Drag::Area { .. } | Drag::Erase { .. } => {}
        }
        true
    }

    pub(in crate::pdf::viewer) fn editing_release(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<Task<PdfMessage>> {
        if self.edit.circle.is_some() {
            let sweep = self.circle_segment(Point::new(x, y));
            return Some(Task::batch([sweep, self.finish_circle_erase()]));
        }
        let Some(drag) = self.edit.drag.take() else {
            if self.edit.tool == Tool::Eraser {
                return Some(Task::none());
            }
            if let Tool::Highlight(style) = self.edit.tool {
                self.press = None;
                return Some(self.highlight_selection(style));
            }
            return None;
        };
        let task = match drag {
            // A click on the selection: it goes, as any click clears it.
            Drag::Out {
                out: Outgoing::Text(_),
                ..
            } => {
                self.press = None;
                self.replace_selection(None);
                Task::none()
            }
            Drag::Out { .. } | Drag::Area { .. } => Task::none(),
            Drag::Erase { last } => self.erase_segment(last, Point::new(x, y)),
            Drag::Stroke {
                page,
                mut ink,
                sketch,
            } => {
                if let Some(end) = self.layout.to_page(page, x, y) {
                    ink.push(end);
                }
                self.add(page, ink.finish(sketch, self.edit.pen_style()), None)
            }
            Drag::Create {
                page,
                creation,
                start,
                current,
            } => self.create(page, creation, start, current),
            Drag::Move {
                page,
                original,
                handle,
                from,
                current,
                opens,
            } => {
                let moved = self.dragged(page, &original, handle, from, current);
                let unmoved = !self.moved_handle(&original, handle, from, current);
                // Keys can arrive while the button is down. Reshape the words as they are now.
                if let Some((_, draft)) = self.typing_box().filter(|(_, d)| d.id == original.id) {
                    if unmoved {
                        return Some(Task::none());
                    }
                    let reshaped = self.dragged(page, &draft, handle, from, current);
                    return Some(self.change_typing_box(draft, reshaped));
                }
                match self.edit.lift.as_mut() {
                    // Keep showing it where it went until the page is drawn
                    // anew.
                    Some(lift) if !unmoved && lift.id == original.id => {
                        lift.placed = Some(moved.rect);
                        if redrawn(&original, handle) {
                            lift.reshaped = Some(moved.clone());
                        }
                    }
                    // A click: keep the images for a drag that may follow.
                    Some(lift) if unmoved && lift.id == original.id => {
                        self.edit.lift_kept = self.edit.lift.take();
                    }
                    _ => self.edit.lift = None,
                }
                // The selection handles show the new place at once, not the
                // old one until the document thread answers.
                if !unmoved
                    && let Some(annotation) = self.markup.get_mut(&page).and_then(|markup| {
                        markup
                            .annotations
                            .iter_mut()
                            .find(|annotation| annotation.id == moved.id)
                    })
                {
                    *annotation = moved.clone();
                }
                // Its final shape, should the pointer have moved on since
                // the last draft.
                let draft = self.request_draft();
                if unmoved {
                    if opens && self.edit.text.is_none() {
                        self.open_text_at(page, &original, from);
                    }
                    Task::none()
                } else if is_loupe(&original) {
                    // From the page without the loupe, which the page
                    // shown still has where it was.
                    let source = self
                        .edit
                        .lift
                        .as_ref()
                        .and_then(|lift| lift.source.clone())
                        .map(|Source(source)| source);
                    Task::batch([
                        draft,
                        self.render_loupe(page, moved, Some(*original), source),
                    ])
                } else {
                    Task::batch([draft, self.change(page, *original, moved, None, None)])
                }
            }
        };
        if !self.edit.tool.is_sticky() {
            self.edit.tool = Tool::Select;
        }
        Some(task)
    }

    fn create(
        &mut self,
        page: usize,
        creation: Creation,
        start: Point,
        current: Point,
    ) -> Task<PdfMessage> {
        let dragged = (current.x - start.x).hypot(current.y - start.y) >= CLICK_DISTANCE;
        match creation {
            Creation::Stamp(stamp) => {
                use markup::QuickStamp;
                let (ink, height) = match stamp {
                    QuickStamp::Check => ([0x2e, 0x7d, 0x32], 28.),
                    QuickStamp::Cross => ([0xc6, 0x28, 0x28], 28.),
                    QuickStamp::Date => (crate::pdf::signature::INK, 18.),
                };
                let text = stamp.text();
                let Some(image) = crate::ui::reading::symbols_macos::stamp_text(&text, ink) else {
                    self.requests
                        .push(Request::Notice(crate::fl!("stamp-failed")));
                    return Task::none();
                };
                let width = height * image.width as f32 / image.height as f32;
                let at = self.layout.to_document(page, start);
                self.place_stamp(page, Arc::new(image), "Stamp".into(), text, width, at)
            }
            Creation::Shape(shape) => {
                let (start, end) = if dragged {
                    self.constrained(shape, start, current)
                } else if shape.is_line() {
                    (start, Point::new(start.x + markup::DEFAULT_SHAPE, start.y))
                } else {
                    let half = markup::DEFAULT_SHAPE / 2.0;
                    (
                        Point::new(start.x - half, start.y - half),
                        Point::new(start.x + half, start.y + half),
                    )
                };
                let mut annotation = markup::shape_annotation(shape, start, end, self.edit.style);
                match shape {
                    Shape::Loupe => self.render_loupe(page, annotation, None, None),
                    Shape::Mask => {
                        let hole = annotation.rect;
                        let size = self.info.page_sizes[page];
                        annotation.rect = Rect::new(0.0, 0.0, size.width, size.height);
                        let content = StampContent::Mask {
                            hole,
                            round: false,
                            opacity: 0.55,
                        };
                        self.add(page, annotation, Some(content))
                    }
                    _ => self.add(page, annotation, None),
                }
            }
            Creation::TextBox => {
                self.open_new_box(page, start, dragged.then_some(current));
                self.edit.prefill_favorite();
                Task::none()
            }
            Creation::Area => {
                if dragged {
                    self.edit.area = Some((page, markup::normalized(start, current)));
                }
                Task::none()
            }
            Creation::Redact => {
                if !dragged {
                    return Task::none();
                }
                let annotation = redaction(
                    markup::normalized(start, current),
                    self.edit.tools.redact_fill,
                );
                self.add(page, annotation, None)
            }
            Creation::Note => {
                let size = markup::NOTE_SIZE;
                let rect = self.placed(page, size, size, self.layout.to_document(page, start));
                self.open_new_note(page, rect);
                self.edit.prefill_favorite();
                Task::none()
            }
        }
    }
}
