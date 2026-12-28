use super::*;

impl PdfViewer {
    pub fn selection(&self) -> Option<TextSelection> {
        self.selection.get()
    }

    pub(in crate::pdf) fn replace_selection(
        &mut self,
        value: Option<TextSelection>,
    ) -> Option<TextSelection> {
        self.selection.replace(value)
    }

    pub(super) fn press(
        &mut self,
        x: f32,
        y: f32,
        clicks: u8,
        link: Option<LinkTarget>,
    ) -> Task<PdfMessage> {
        self.press = None;
        self.edit.nothing_chosen = false;
        self.pressed_link = link;
        // Pressing inside an explicit Area crop box starts dragging it out as
        // an image; dragging over selected text always begins a normal text
        // selection rather than turning selected text into a dropped textbox.
        if clicks == 1
            && self.edit.tool == super::super::markup::Tool::Area
            && self.edit.text.is_none()
            && let Some(out) = self.drag_out_at(x, y)
        {
            self.edit.drag = Some(editing::Drag::Out { start: (x, y), out });
            return Task::none();
        }
        if !self.read_only
            && let Some(task) = self.editing_press(x, y, clicks)
        {
            return task;
        }
        self.text_press(x, y, clicks)
    }

    pub(super) fn text_press(&mut self, x: f32, y: f32, clicks: u8) -> Task<PdfMessage> {
        self.press = Some((x, y));
        self.dragged.set(false);
        let Some(anchor) = self.layout.hit_nearest(x, y) else {
            return Task::none();
        };
        let granularity = match clicks {
            2 => Granularity::Word,
            3.. => Granularity::Line,
            _ => Granularity::Character,
        };
        self.replace_selection(Some(TextSelection {
            anchor,
            focus: anchor,
            granularity,
        }));
        Task::none()
    }

    /// Whether something else than the bare page would take a press.
    fn claims_press(&self) -> bool {
        let edit = &self.edit;
        edit.tool != super::super::markup::Tool::Select
            || edit.text.is_some()
            || edit.field.is_some()
            || edit.drag.is_some()
            || self.hand_active()
            || self.page_change_pending()
            || self.peek.is_some()
    }

    /// Whether a press here opens a field for words or a choice, as it does
    /// at once on a page not in use. A tick box there only brings the page
    /// into use: that press would change an answer.
    pub fn opens_field(&self, x: f32, y: f32) -> bool {
        use prev_pdf::annotation::FieldKind::{Checkbox, Radio};
        let slop = super::super::markup::HIT_SLOP * self.points_per_pixel().max(1.0);
        !self.read_only
            && !self.claims_press()
            && self.layout.hit(x, y).is_some_and(|(page, at)| {
                (self.markup.get(&page)).is_some_and(|marks| marks.hit(at, slop).is_none())
                    && self
                        .field_at(page, at)
                        .is_some_and(|field| !matches!(field.kind, Checkbox | Radio))
            })
    }

    /// Whether a press here can only begin selecting text. A page that is
    /// not in use takes such a press at once, while one that a tool, mark,
    /// form field or open box would claim only brings the page into use.
    pub fn starts_text_drag(&self, x: f32, y: f32) -> bool {
        use super::super::markup;
        let page = self.layout.hit_nearest(x, y).map(|(page, _)| page);
        let Some(page) = page.filter(|_| !self.claims_press()) else {
            return false;
        };
        let Some(marks) = self.markup.get(&page) else {
            return false;
        };
        let per_pixel = self.points_per_pixel();
        let on_chosen = self.selected_annotation().is_some_and(|(page, mark)| {
            self.layout
                .to_page(page, x, y)
                .is_some_and(|at| markup::hit_handle(mark, at, per_pixel).is_some())
        });
        let on_object = self.layout.hit(x, y).is_some_and(|(_, at)| {
            marks
                .hit(at, markup::HIT_SLOP * per_pixel.max(1.0))
                .is_some()
                || marks.fields.iter().any(|field| field.rect.contains(at))
                || (!self.is_over_text(x, y) && markup::hit_mask(&marks.annotations, at).is_some())
        });
        !on_chosen && !on_object
    }

    pub(super) fn drag(&mut self, x: f32, y: f32) {
        if !self.read_only && self.editing_drag(x, y) {
            return;
        }
        self.drag_selection(x, y);
    }

    /// Only a delivered highlighter press can use a redraw alone. Shape
    /// edits, edge scrolls and the press and release keep their normal tasks.
    pub(in crate::pdf) fn drag_highlight(&self, x: f32, y: f32) -> bool {
        if !matches!(self.edit.tool, super::super::markup::Tool::Highlight(_))
            || self.read_only
            || self.edit.image_mode
            || self.edit.drag.is_some()
            || self.press.is_none()
            || self.selection().is_none()
        {
            return false;
        }
        self.drag_selection(x, y);
        true
    }

    fn drag_selection(&self, x: f32, y: f32) {
        if let Some((press_x, press_y)) = self.press
            && (x - press_x).abs() + (y - press_y).abs() > 3.0
        {
            self.dragged.set(true);
        }
        // Only a press that began a selection extends it; one that went
        // on to drag the selection out does not.
        if self.press.is_none() {
            return;
        }
        if let (Some(mut selection), Some(focus)) =
            (self.selection(), self.layout.hit_nearest(x, y))
        {
            selection.focus = focus;
            if selection.granularity != Granularity::Character && self.dragged.get() {
                selection.granularity = Granularity::Character;
            }
            self.selection.set(Some(selection));
        }
    }

    pub(super) fn release(&mut self, x: f32, y: f32) -> Task<PdfMessage> {
        if !self.read_only
            && let Some(task) = self.editing_release(x, y)
        {
            return task;
        }
        let was_click = self.press.is_some() && !self.dragged.get();
        let pressed_link = self.pressed_link.take();
        self.press = None;
        if let Some(selection) = self.selection()
            && selection.granularity == Granularity::Character
            && was_click
        {
            self.replace_selection(None);
        }
        if self.selection().is_some() {
            self.selection_by_mouse = true;
            self.selection_release_doc = Some((x, y));
        } else {
            self.selection_by_mouse = false;
            self.selection_release_doc = None;
        }
        if was_click
            && let Some(target) = pressed_link
            && self.link_at(x, y).as_ref() == Some(&target)
        {
            return self.follow_link(target);
        }
        Task::none()
    }

    pub(super) fn pin_destination(&mut self, page: usize) {
        self.clear_page_selection();
        self.pinned_page = Some(page);
        self.page_cause = PageChangeCause::Navigated(page);
        self.current = page;
    }

    pub(super) fn follow_page_link(
        &mut self,
        page: usize,
        point: Option<Point>,
    ) -> Task<PdfMessage> {
        let task = self.jump(page, point);
        if page < self.page_count() {
            self.pin_destination(page);
        }
        task
    }

    pub(super) fn follow_link(&mut self, target: LinkTarget) -> Task<PdfMessage> {
        match target {
            LinkTarget::Page { index, point } => self.follow_page_link(index, point),
            LinkTarget::Uri(uri) => {
                self.requests.push(Request::OpenUri(uri));
                Task::none()
            }
        }
    }

    pub fn link_at(&self, x: f32, y: f32) -> Option<LinkTarget> {
        let (page, point) = self.layout.hit(x, y)?;
        self.links
            .get(&page)?
            .iter()
            .find(|link| link.bounds.contains(point))
            .map(|link| link.target.clone())
    }

    pub fn is_over_text(&self, x: f32, y: f32) -> bool {
        self.layout.hit(x, y).is_some_and(|(page, point)| {
            self.texts
                .get(&page)
                .is_some_and(|text| text.is_over_text(point))
        })
    }

    pub fn is_dragging_selection(&self) -> bool {
        self.press.is_some()
    }

    /// Viewport-local geometry of the current mouse-made selection for
    /// placing the floating selection pill (margin rail or horizontal fallback).
    pub fn selection_pill_geometry(&self) -> Option<SelectionPillGeometry> {
        let selection = self.selection()?;
        if !self.selection_by_mouse || self.press.is_some() {
            return None;
        }
        let view = self.view;
        let viewport = iced::Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(view.width.max(1.0), view.height.max(1.0)),
        );

        let mut first_line: Option<(usize, iced::Rectangle, Point)> = None;
        let mut last_line: Option<iced::Rectangle> = None;
        let mut has_non_space = false;

        for page in selection.pages() {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            if !has_non_space && !layout_text.text(&range).trim().is_empty() {
                has_non_space = true;
            }
            // A long selection's other pages have no line in the view.
            if !self.layout.page_area(page).is_some_and(|area| {
                area.y + area.height >= view.y && area.y <= view.y + view.height
            }) {
                continue;
            }
            for rect in layout_text.highlight(&range) {
                let (Some((x0, y0)), Some((x1, y1))) = (
                    self.layout.to_document(page, Point::new(rect.x0, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y1)),
                ) else {
                    continue;
                };
                let vx0 = x0 - view.x;
                let vy0 = y0 - view.y;
                let vx1 = x1 - view.x;
                let vy1 = y1 - view.y;
                let line_rect = iced::Rectangle::new(
                    iced::Point::new(vx0.min(vx1), vy0.min(vy1)),
                    iced::Size::new((vx1 - vx0).abs().max(1.0), (vy1 - vy0).abs().max(1.0)),
                );
                // Only consider lines at least partially visible in the viewport.
                if line_rect.y + line_rect.height < 0.0 || line_rect.y > viewport.height {
                    continue;
                }
                if first_line.is_none() {
                    first_line = Some((page, line_rect, Point::new(rect.x1, rect.y0)));
                }
                last_line = Some(line_rect);
            }
        }

        if !has_non_space {
            return None;
        }
        let (page, first_rect, note_anchor) = first_line?;
        let last_rect = last_line.unwrap_or(first_rect);
        let page_area = self.layout.page_area(page)?;
        let page_right = (page_area.x + page_area.width) - view.x;

        // Right-most text character on this page defines the text column edge C.
        let column_right = self
            .texts
            .get(&page)
            .and_then(|t| {
                t.lines
                    .iter()
                    .map(|line| line.bounds.x1)
                    .reduce(f32::max)
                    .and_then(|max_x| self.layout.to_document(page, Point::new(max_x, 0.0)))
                    .map(|(doc_x, _)| doc_x - view.x)
            })
            .unwrap_or(first_rect.x + first_rect.width);

        let pointer = self
            .selection_release_doc
            .map(|(dx, dy)| iced::Point::new(dx - view.x, dy - view.y));
        let context_doc = (
            first_rect.x + view.x + first_rect.width * 0.5,
            first_rect.y + view.y + first_rect.height * 0.5,
        );

        Some(SelectionPillGeometry {
            first_line: first_rect,
            last_line: last_rect,
            viewport,
            column_right,
            margin_edge: page_right,
            page,
            note_anchor,
            pointer,
            context_doc,
        })
    }

    /// The word under a document-space point, for Look Up: its text, the
    /// start of its baseline (or midpoint for vertical 90°/270° lines) in
    /// document space, and its font height there.
    pub fn word_at(&self, x: f32, y: f32) -> Option<(String, (f32, f32), f32)> {
        let (page, point) = self.layout.hit(x, y)?;
        let (word, bounds, line_vertical) = self.texts.get(&page)?.word_rect_at(point)?;
        let (area, turned) = self.on_screen(page, bounds)?;
        let (span_x, span_y) = (area.width().max(1.0), area.height().max(1.0));
        if line_vertical ^ turned {
            Some((word, (area.x0, area.y0 + span_y * 0.5), span_x.max(8.0)))
        } else {
            Some((word, (area.x0, area.y1 - span_y * 0.2), span_y))
        }
    }

    /// Where `rect` of `page` is in document space, and whether the page's
    /// own top edge runs up or down there.
    fn on_screen(&self, page: usize, rect: Rect) -> Option<(Rect, bool)> {
        let corner = |x, y| self.layout.to_document(page, Point::new(x, y));
        let (a, b) = (corner(rect.x0, rect.y0)?, corner(rect.x1, rect.y0)?);
        let (c, d) = (corner(rect.x1, rect.y1)?, corner(rect.x0, rect.y1)?);
        let area = Rect::new(
            a.0.min(b.0).min(c.0).min(d.0),
            a.1.min(b.1).min(c.1).min(d.1),
            a.0.max(b.0).max(c.0).max(d.0),
            a.1.max(b.1).max(c.1).max(d.1),
        );
        Some((area, (b.1 - a.1).abs() > (b.0 - a.0).abs()))
    }

    /// Whether the current text selection already covers the document-space point `(x, y)`.
    pub fn selection_contains(&self, x: f32, y: f32) -> bool {
        let Some((page, point)) = self.layout.hit(x, y) else {
            return false;
        };
        let Some(range) = self.page_selection(page) else {
            return false;
        };
        let Some(layout_text) = self.texts.get(&page) else {
            return false;
        };
        layout_text.highlight(range).into_iter().any(|rect| {
            point.x >= rect.x0 - 2.0
                && point.x <= rect.x1 + 2.0
                && point.y >= rect.y0 - 2.0
                && point.y <= rect.y1 + 2.0
        })
    }

    /// Selects and highlights the single word under document-space point `(x, y)`
    /// (used when right-clicking a word so its word-specific menu appears).
    pub fn select_word_at(&mut self, x: f32, y: f32) -> Option<String> {
        let (page, point) = self.layout.hit(x, y)?;
        let (word, _) = self.texts.get(&page)?.word_at(point)?;
        if word.trim().is_empty() {
            return None;
        }
        self.replace_selection(Some(TextSelection {
            anchor: (page, point),
            focus: (page, point),
            granularity: Granularity::Word,
        }));
        self.selection_by_mouse = false;
        self.selection_release_doc = None;
        Some(word)
    }

    /// Anchor for macOS Look Up on the current selection: its text, the start of
    /// the first visible selected line's baseline in document space, and its
    /// height there.
    pub fn selection_lookup_anchor(&self) -> Option<(String, (f32, f32), f32)> {
        let selection = self.selection()?;
        let text = self.selected_text()?;
        if text.trim().is_empty() {
            return None;
        }
        let mut fallback: Option<((f32, f32), f32)> = None;
        for page in selection.pages() {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            for rect in layout_text.highlight(range) {
                let Some((area, _)) = self.on_screen(page, rect) else {
                    continue;
                };
                let (span_x, span_y) = (area.width().max(1.0), area.height().max(1.0));
                let (origin, h) = if span_y > span_x * 1.5 {
                    // Quarter-rotated vertical line: anchor at the word's midpoint
                    // with its actual cross-axis font height rather than word length.
                    ((area.x0, area.y0 + span_y * 0.5), span_x.max(8.0))
                } else {
                    let h = span_y.max(8.0);
                    ((area.x0, area.y1 - h * 0.2), h)
                };
                let visible = area.y1 >= self.view.y && area.y0 <= self.view.y + self.view.height;
                if visible {
                    return Some((text, origin, h));
                }
                fallback.get_or_insert((origin, h));
            }
        }
        fallback.map(|(origin, h)| (text, origin, h))
    }

    /// The selected range on `page`, if the selection covers it.
    pub fn page_selection(&self, page: usize) -> Option<Selection> {
        self.page_selection_in(self.selection()?, page)
    }

    /// Drawing and release use exactly the same line geometry. A drag
    /// spanning several pages must not rebuild a one-page cache in a loop.
    pub(in crate::pdf) fn selection_with_quads(
        &self,
        page: usize,
    ) -> Option<(&TextLayout, Selection, Vec<Quad>)> {
        self.quads_in(self.selection()?, page)
    }

    pub(super) fn quads_in(
        &self,
        selection: TextSelection,
        page: usize,
    ) -> Option<(&TextLayout, Selection, Vec<Quad>)> {
        let text = self.texts.get(&page)?;
        let mut cache = self.selection_cache.borrow_mut();
        let range = Self::selection_on_layout(selection, page, text, &mut cache)?;
        let quads = if selection.anchor.0 == selection.focus.0 {
            cache.highlight_quads(text, &range)
        } else {
            text.highlight_quads(&range)
        };
        Some((text, range, quads))
    }

    /// The part of `selection` on `page`, from its text.
    pub(super) fn page_selection_in(
        &self,
        selection: TextSelection,
        page: usize,
    ) -> Option<Selection> {
        Self::selection_on_layout(
            selection,
            page,
            self.texts.get(&page)?,
            &mut self.selection_cache.borrow_mut(),
        )
    }

    pub(in crate::pdf) fn selection_on_layout(
        selection: TextSelection,
        page: usize,
        text: &Arc<TextLayout>,
        cache: &mut prev_pdf::text::SelectionCache,
    ) -> Option<Selection> {
        if selection.anchor.0 == selection.focus.0 {
            if page != selection.anchor.0 {
                return None;
            }
            let same_point = selection.anchor.1 == selection.focus.1;
            let range = match selection.granularity {
                Granularity::Word if same_point => text.select_word(selection.anchor.1)?,
                Granularity::Line if same_point => text.select_line(selection.anchor.1)?,
                _ => cache.select(text, selection.anchor.1, selection.focus.1)?,
            };
            return (!range.is_empty()).then_some(range);
        }
        let (start, end) = if selection.anchor.0 < selection.focus.0 {
            (selection.anchor, selection.focus)
        } else {
            (selection.focus, selection.anchor)
        };
        if page < start.0 || page > end.0 {
            return None;
        }
        let all = text.select_all()?;
        let range = if page == start.0 {
            Selection::range(text.caret_at(start.1)?, all.end)
        } else if page == end.0 {
            Selection::range(all.start, text.caret_at(end.1)?)
        } else {
            all
        };
        (!range.is_empty()).then_some(range)
    }

    pub fn select_all(&mut self) {
        let last = self.page_count().saturating_sub(1);
        let end = self
            .info
            .page_sizes
            .get(last)
            .map_or(Point::default(), |size| Point::new(size.width, size.height));
        self.replace_selection(Some(TextSelection {
            anchor: (0, Point::default()),
            focus: (last, end),
            granularity: Granularity::Character,
        }));
        self.selection_by_mouse = false;
        self.selection_release_doc = None;
    }
}
