use super::*;

impl PdfWindow {
    /// Allow a little vertical overshoot while still over the rail. Keep
    /// the toolbar and the middle of the sidebar tabs out of the target.
    pub fn drops_on_pages(&self, x: f32, y: f32) -> bool {
        self.pages_drop_hit()(x, y)
    }

    pub fn pages_drop_hit(&self) -> impl Fn(f32, f32) -> bool + use<> {
        let bounds = (self.sidebar == Some(super::super::Sidebar::Thumbnails)
            && matches!(self.state, State::Ready(_))
            && !self.image_mode)
            .then(|| self.effective_thumbnails_bounds());
        move |x, y| {
            let Some(area) = bounds else { return false };
            const OVERSHOOT: f32 = 12.;
            let over_rail = (area.x..=area.x + area.width).contains(&x);
            let beside_rail = ((area.x - 4.).max(0.)..=area.x + area.width + 4.).contains(&x);
            if (area.y..=area.y + area.height).contains(&y) {
                beside_rail
            } else {
                over_rail
                    && ((area.y - OVERSHOOT).max(0.)..=area.y + area.height + OVERSHOOT)
                        .contains(&y)
            }
        }
    }

    pub fn sidebar_drop_gap(&self) -> Option<usize> {
        self.dragging_gap()
            .filter(|_| self.sidebar == Some(super::super::Sidebar::Thumbnails))
    }

    pub(in crate::pdf::window) fn index_drag_rows(&mut self) {
        if self.drag_rows().is_none() {
            self.thumb_rows = self
                .viewer()
                .map(|v| ThumbnailRows::new(v, self.thumbnail_width()));
        }
    }

    fn drag_rows(&self) -> Option<&ThumbnailRows> {
        let viewer = self.viewer()?;
        self.thumb_rows.as_ref().filter(|r| {
            r.map == viewer.page_map()
                && r.width == self.thumbnail_width()
                && r.centres.len() == viewer.page_count()
        })
    }

    pub(in crate::pdf::window) fn gap_top(&self, gap: usize) -> f32 {
        if let Some(y) = self.drag_rows().and_then(|rows| rows.tops.get(gap)) {
            return *y;
        }
        let width = self.thumbnail_width();
        self.viewer().map_or(0., |viewer| {
            viewer
                .info
                .page_sizes
                .iter()
                .take(gap)
                .map(|size| thumbnail_height(size, width) + THUMBNAIL_SPACING)
                .sum()
        })
    }

    pub(in crate::pdf::window) fn thumbnail_pressed(&mut self, page: usize) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        let modifiers = self.modifiers;
        self.pages_focus = true;
        self.search_focused = false;
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        let already_selected = viewer.selected_pages.contains(&page);
        let mut select_on_release = None;
        if modifiers.command() {
            if already_selected {
                select_on_release = Some((page, Pick::Toggle));
            } else {
                viewer.pick_page(page, Pick::Toggle);
            }
        } else if modifiers.shift() {
            viewer.pick_page(page, Pick::Extend);
        } else if already_selected {
            select_on_release = Some((page, Pick::Only));
        } else {
            viewer.pick_page(page, Pick::Only);
        }
        let pages = viewer.target_pages();
        let order = PageOrder::of(viewer);
        self.thumbnail_drag = Some(ThumbnailDrag {
            order,
            pages: if pages.contains(&page) {
                pages
            } else {
                vec![page]
            },
            start: self.thumbnail_viewport_pointer,
            current: self.thumbnail_pointer.unwrap_or_default(),
            started: None,
            reordering: false,
            within_sidebar: true,
            select_on_release,
        });
        if modifiers.shift() || modifiers.command() {
            return Task::none();
        }
        self.viewer_update(PdfMessage::GoTo { page, point: None })
    }

    pub(in crate::pdf::window) fn thumbnails_moved(&mut self, point: Point) {
        self.thumbnail_pointer = Some(point);
        if let Some(drag) = self.thumbnail_drag.as_mut() {
            drag.current = point;
        }
    }

    pub(in crate::pdf::window) fn thumbnails_viewport_moved(
        &mut self,
        point: Point,
    ) -> Task<Message> {
        self.thumbnail_viewport_pointer = Some(point);
        let Some(drag) = self.thumbnail_drag.as_mut() else {
            return Task::none();
        };
        let start = *drag.start.get_or_insert(point);
        // A sideways drag may be taking pages out without reordering them.
        let dx = (point.x - start.x).abs();
        let dy = (point.y - start.y).abs();
        drag.reordering |= dy >= REORDER_THRESHOLD && dy > dx * 1.25;
        if drag.started.is_none() && point.distance(start) > DRAG_THRESHOLD {
            drag.started = Some(std::time::Instant::now());
            // Leaving the window takes the pages to other windows and apps.
            crate::drag::watch_pointer(true);
        }
        let area = self.effective_thumbnails_bounds();
        self.thumbnail_drag_moved_in_window(Point::new(area.x + point.x, area.y + point.y))
    }

    // The window keeps reporting positions after the pointer crosses an
    // end of the scrollable. Both event paths may see the same move.
    pub fn thumbnail_drag_moved_in_window(&mut self, point: Point) -> Task<Message> {
        if !self.reordering_thumbnails() {
            return Task::none();
        }
        let area = self.effective_thumbnails_bounds();
        let inside = self.drops_on_pages(point.x, point.y)
            && (area.x..=area.x + area.width).contains(&point.x);
        if !inside {
            self.leave_thumbnail_rail();
            return Task::none();
        }
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.within_sidebar = true;
        }
        self.index_drag_rows();
        self.update_reorder_position(point.y);
        self.track_thumbnail_edge(point.y)
    }

    pub(in crate::pdf::window) fn leave_thumbnail_rail(&mut self) {
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.within_sidebar = false;
            self.clear_thumbnail_hover();
        }
    }

    pub(in crate::pdf::window) fn update_reorder_position(&mut self, y: f32) {
        let area = self.effective_thumbnails_bounds();
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.current.y = (y - area.y).clamp(0., area.height) + self.thumbnails_view.0;
        }
    }

    /// The pointer left the window while dragging thumbnails: the drag
    /// goes on as one other windows and apps can take, carrying the pages
    /// as a PDF.
    pub fn drag_pages_out(&mut self) -> Task<Message> {
        crate::drag::watch_pointer(false);
        let Some(drag) = self
            .thumbnail_drag
            .take()
            .filter(|drag| drag.started.is_some())
        else {
            return Task::none();
        };
        self.clear_thumbnail_hover();
        if self.half_redacted() {
            self.show_half_redacted();
            return Task::none();
        }
        if !self.drag_holds(&drag) || self.others_typing() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let pages = drag.pages;
        let Some(viewer) = self.viewer() else {
            return commit;
        };
        let name = self.page_drag_name(viewer, &pages);
        let order = PageOrder::of(viewer);
        let ticket = self.drag_ticket;
        let (send_file, file) = iced::futures::channel::oneshot::channel();
        // The worker takes the edits above first and validates the exported
        // PDF before calling the writer.
        let receiver = viewer.handle.export(
            ExportOptions {
                pages: Some(pages.clone()),
                ..Default::default()
            },
            Box::new(move |bytes| {
                let path =
                    crate::drag::temp_file(&name, bytes).map_err(|error| error.to_string())?;
                let _ = send_file.send(PagesDragFile {
                    path,
                    bytes: bytes.to_vec(),
                    order,
                    ticket,
                });
                Ok(())
            }),
        );
        let prepare = Task::perform(
            async move {
                flatten(receiver.await).map_err(|error| error.describe())?;
                file.await.map_err(|_| crate::fl!("pages-export-stopped"))
            },
            move |result| Message::PagesDragReady(pages, result),
        );
        Task::batch([commit, prepare])
    }

    pub(in crate::pdf::window) fn thumbnails_released(&mut self) -> Task<Message> {
        crate::drag::watch_pointer(false);
        let Some(drag) = self.thumbnail_drag.take() else {
            return Task::none();
        };
        let gap = self.reorder_gap(&drag);
        self.clear_thumbnail_hover();
        if !self.drag_holds(&drag) {
            return Task::none();
        }
        match gap {
            Some(gap) => {
                let commit = self.commit_typing();
                let Some(viewer) = self.viewer_mut() else {
                    return commit;
                };
                let task = viewer.move_pages(&drag.pages, gap);
                Task::batch([commit, self.viewer_task(task)])
            }
            None => {
                let Some(viewer) = self.viewer_mut() else {
                    return Task::none();
                };
                if drag.started.is_none()
                    && let Some((page, pick)) = drag.select_on_release
                {
                    viewer.pick_page(page, pick);
                }
                // A simple click can now bring a partly visible page fully
                // into view. Never move the list beneath a held button.
                if drag.started.is_none() && !self.modifiers.command() && !self.modifiers.shift() {
                    return self.follow_thumbnail();
                }
                Task::none()
            }
        }
    }

    /// Whether the page numbers of `drag` still name the pages it picked up.
    fn drag_holds(&mut self, drag: &ThumbnailDrag) -> bool {
        let holds = !self.page_commands_wait()
            && self
                .viewer()
                .is_some_and(|viewer| drag.order.still_in(viewer));
        if !holds && drag.started.is_some() {
            self.notice = Some(PAGES_NOT_MOVED.into());
        }
        holds
    }

    /// The pages changed under a held button. The drag would show and take
    /// whichever pages have its numbers now.
    pub(in crate::pdf::window) fn end_outdated_drag(&mut self) {
        if let Some(drag) = self.thumbnail_drag.take() {
            self.clear_thumbnail_hover();
            crate::drag::watch_pointer(false);
            self.drag_holds(&drag);
        }
    }

    /// The gap between thumbnails nearest to height `y` in the list: the
    /// page a drop there goes in front of.
    pub(in crate::pdf::window) fn drop_gap(&self, y: f32) -> Option<usize> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        if let Some(rows) = self.drag_rows() {
            return Some(rows.at(y, self.drop_hover));
        }
        let width = self.thumbnail_width();
        let mut top = 0.0;
        for (page, size) in viewer.info.page_sizes.iter().enumerate() {
            let height = thumbnail_height(size, width) + THUMBNAIL_SPACING;
            if y < top + super::super::THUMBNAIL_LEAD + (height - THUMBNAIL_SPACING) / 2.0 {
                return Some(page);
            }
            top += height;
        }
        Some(viewer.page_count())
    }

    /// The gap a drag would drop into now, for drawing the marker.
    pub(in crate::pdf::window) fn dragging_gap(&self) -> Option<usize> {
        match self
            .thumbnail_drag
            .as_ref()
            .filter(|drag| drag.started.is_some())
        {
            Some(drag) => self.reorder_gap(drag),
            // Something dragged in from another window or app.
            None => self.drop_hover,
        }
    }

    fn reorder_gap(&self, drag: &ThumbnailDrag) -> Option<usize> {
        if !drag.reordering || !drag.within_sidebar {
            return None;
        }
        self.drop_gap(drag.current.y)
            .filter(|&gap| !is_noop_move(&drag.pages, gap))
    }

    pub(in crate::pdf::window) fn reordering_thumbnails(&self) -> bool {
        self.thumbnail_drag
            .as_ref()
            .is_some_and(|drag| drag.reordering)
    }

    pub fn cancel_thumbnail_drag(&mut self) -> bool {
        if self.thumbnail_drag.take().is_none() {
            return false;
        }
        self.clear_thumbnail_hover();
        crate::drag::watch_pointer(false);
        true
    }

    pub(in crate::pdf::window) fn thumbnail_ghost<'a>(&self) -> Option<Element<'a, Message>> {
        self.thumbnail_drag.as_ref().and_then(|drag| {
            let started = drag.started?;
            let page = *drag.pages.first()?;
            let viewer = self.viewer()?;
            let size = viewer.info.page_sizes.get(page)?;
            Some(
                super::super::thumbnail_ghost::ThumbnailGhost {
                    started,
                    count: drag.pages.len(),
                    ratio: size.width / size.height.max(1.),
                    preview: viewer.previews.get(&page).cloned(),
                    label: viewer.page_label(page),
                }
                .layer(),
            )
        })
    }

    pub(in crate::pdf::window) fn is_dragged(&self, page: usize) -> bool {
        self.thumbnail_drag
            .as_ref()
            .is_some_and(|drag| drag.started.is_some() && drag.pages.contains(&page))
    }
}

/// Pages are in increasing order. A contiguous run stays put when dropped
/// at either end of the run or in any gap within it.
fn is_noop_move(pages: &[usize], gap: usize) -> bool {
    let Some((&first, &last)) = pages.first().zip(pages.last()) else {
        return true;
    };
    pages.len() - 1 == last - first && (first..=last + 1).contains(&gap)
}

/// Float a single line over the list. No row moves or rebuilds when it changes.
pub(in crate::pdf::window) fn drop_indicator_overlay<'a>(
    target_y: Option<f32>,
    width: f32,
) -> Element<'a, Message> {
    struct Overlay {
        target_y: Option<f32>,
        width: f32,
    }

    impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for Overlay {
        crate::delegate_widget!(fill);

        fn draw(
            &self,
            _: &iced::advanced::widget::Tree,
            renderer: &mut iced::Renderer,
            theme: &iced::Theme,
            _: &iced::advanced::renderer::Style,
            layout: iced::advanced::Layout<'_>,
            _: iced::mouse::Cursor,
            viewport: &iced::Rectangle,
        ) {
            use iced::advanced::Renderer as _;
            let Some(y_offset) = self.target_y else {
                return;
            };
            let bounds = layout.bounds();
            let Some(clip) = bounds.intersection(viewport) else {
                return;
            };
            if clip.height < 10. || clip.width < 20. {
                return;
            }
            // A partially visible sheet can have its chosen gap just
            // outside the viewport. Leave its line pinned at that edge.
            let y = (bounds.y + y_offset + 1.5).clamp(clip.y + 5., clip.y + clip.height - 5.);
            let width = (self.width + 10.).min(clip.width - 16.);
            let left = bounds.center_x() - width * 0.5;
            let line = iced::Rectangle::new(Point::new(left, y - 1.5), iced::Size::new(width, 3.));
            let accent = ui::reading::accent(theme);
            renderer.with_layer(clip, |renderer| {
                renderer.fill_quad(
                    iced::advanced::renderer::Quad {
                        bounds: line,
                        border: iced::border::rounded(1.5),
                        shadow: iced::Shadow {
                            color: accent.scale_alpha(0.42),
                            offset: iced::Vector::ZERO,
                            blur_radius: 6.,
                        },
                        ..Default::default()
                    },
                    accent,
                );
                for x in [left, left + width] {
                    renderer.fill_quad(
                        iced::advanced::renderer::Quad {
                            bounds: iced::Rectangle::new(
                                Point::new(x - 3.5, y - 3.5),
                                iced::Size::new(7., 7.),
                            ),
                            border: iced::border::rounded(3.5),
                            ..Default::default()
                        },
                        accent,
                    );
                }
            });
        }
    }

    Element::new(Overlay { target_y, width })
}
