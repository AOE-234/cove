use super::*;

impl PdfViewer {
    // Selection and links.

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

    pub fn selection_made_by_mouse(&self) -> bool {
        self.selection().is_some() && self.selection_by_mouse
    }

    /// Viewport-local geometry of the current mouse-made selection for
    /// placing the floating selection pill (margin rail or horizontal fallback).
    pub fn selection_pill_geometry(&self) -> Option<SelectionPillGeometry> {
        let selection = self.selection()?;
        if !self.selection_by_mouse || self.press.is_some() {
            return None;
        }
        let first_page = selection.anchor.0.min(selection.focus.0);
        let last_page = selection.anchor.0.max(selection.focus.0);
        let view = self.view;
        let viewport = iced::Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(view.width.max(1.0), view.height.max(1.0)),
        );

        let mut first_line: Option<(usize, iced::Rectangle, Point)> = None;
        let mut last_line: Option<iced::Rectangle> = None;
        let mut has_non_space = false;

        for page in first_page..=last_page {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            if !has_non_space && !layout_text.text(&range).trim().is_empty() {
                has_non_space = true;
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
        let c0 = self
            .layout
            .to_document(page, Point::new(bounds.x0, bounds.y0))?;
        let c1 = self
            .layout
            .to_document(page, Point::new(bounds.x1, bounds.y0))?;
        let c2 = self
            .layout
            .to_document(page, Point::new(bounds.x1, bounds.y1))?;
        let c3 = self
            .layout
            .to_document(page, Point::new(bounds.x0, bounds.y1))?;
        let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
        let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
        let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
        let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
        let span_x = (max_x - min_x).max(1.0);
        let span_y = (max_y - min_y).max(1.0);
        let layout_vertical = (c1.1 - c0.1).abs() > (c1.0 - c0.0).abs();
        let vertical = line_vertical ^ layout_vertical;
        if vertical {
            Some((word, (min_x, min_y + span_y * 0.5), span_x.max(8.0)))
        } else {
            Some((word, (min_x, max_y - span_y * 0.2), span_y))
        }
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
        let first_page = selection.anchor.0.min(selection.focus.0);
        let last_page = selection.anchor.0.max(selection.focus.0);
        let mut fallback: Option<((f32, f32), f32)> = None;
        for page in first_page..=last_page {
            let Some(range) = self.page_selection(page) else {
                continue;
            };
            let Some(layout_text) = self.texts.get(&page) else {
                continue;
            };
            for rect in layout_text.highlight(range) {
                let corners = [
                    self.layout.to_document(page, Point::new(rect.x0, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y0)),
                    self.layout.to_document(page, Point::new(rect.x1, rect.y1)),
                    self.layout.to_document(page, Point::new(rect.x0, rect.y1)),
                ];
                let (Some(c0), Some(c1), Some(c2), Some(c3)) =
                    (corners[0], corners[1], corners[2], corners[3])
                else {
                    continue;
                };
                let min_x = c0.0.min(c1.0).min(c2.0).min(c3.0);
                let max_x = c0.0.max(c1.0).max(c2.0).max(c3.0);
                let min_y = c0.1.min(c1.1).min(c2.1).min(c3.1);
                let max_y = c0.1.max(c1.1).max(c2.1).max(c3.1);
                let span_x = (max_x - min_x).max(1.0);
                let span_y = (max_y - min_y).max(1.0);
                let (origin, h) = if span_y > span_x * 1.5 {
                    // Quarter-rotated vertical line: anchor at the word's midpoint
                    // with its actual cross-axis font height rather than word length.
                    ((min_x, min_y + span_y * 0.5), span_x.max(8.0))
                } else {
                    let h = span_y.max(8.0);
                    ((min_x, max_y - h * 0.2), h)
                };
                let visible = max_y >= self.view.y && min_y <= self.view.y + self.view.height;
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
        let selection = self.selection()?;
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
    fn page_selection_in(&self, selection: TextSelection, page: usize) -> Option<Selection> {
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

    /// Copies the selection, loading text for pages not yet seen.
    pub fn copy_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection() else {
            return Task::none();
        };
        self.copy_text(selection)
    }

    /// Copies the text of `selection`, as selected when Copy was asked
    /// for, once every page of it has its text, asking again for any read
    /// no longer on its way.
    pub(super) fn copy_text(&mut self, selection: TextSelection) -> Task<PdfMessage> {
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let missing: Vec<usize> = (first..=last)
            .filter(|page| !self.texts.contains_key(page))
            .collect();
        if !missing.is_empty() {
            self.pending_copy = Some(selection);
            let mut tasks = Vec::new();
            for page in missing {
                match self.displays.get(&page).cloned() {
                    Some(display) => tasks.push(self.request_text(page, &display)),
                    // Its text is requested when it arrives, see `DisplayReady`.
                    None => tasks.push(self.ensure_display(page)),
                }
            }
            return Task::batch(tasks);
        }
        self.pending_copy = None;
        match self.selected_text_in(selection) {
            Some(text) => iced::clipboard::write(text),
            None => Task::none(),
        }
    }

    /// Gives up a Copy waiting for `page`, which could not be read, and
    /// says so: nothing is copied rather than the selection without it.
    pub(super) fn copy_failed(&mut self, page: usize) {
        let Some(selection) = self.pending_copy else {
            return;
        };
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        if (first..=last).contains(&page) {
            self.pending_copy = None;
            self.requests.push(Request::Notice(crate::fl!(
                "pdf-copy-text-failed",
                page = self.page_label(page)
            )));
        }
    }

    /// The selected text, from the pages whose text is loaded.
    pub fn selected_text(&self) -> Option<String> {
        self.selected_text_in(self.selection()?)
    }

    fn selected_text_in(&self, selection: TextSelection) -> Option<String> {
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let text: Vec<String> = (first..=last)
            .filter_map(|page| {
                Some(
                    self.texts
                        .get(&page)?
                        .text(self.page_selection_in(selection, page)?),
                )
            })
            .collect();
        (!text.is_empty()).then(|| text.join("\n"))
    }
}
