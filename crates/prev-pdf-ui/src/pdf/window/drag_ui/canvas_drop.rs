use super::*;

impl PdfWindow {
    /// Snapshots the active drop target synchronously when a drop is released,
    /// before async file decoding runs, and clears transient hover visuals.
    pub fn take_drop_target(&mut self, x: f32, y: f32, to_panel: bool) -> DropTarget {
        let over_sidebar = self.drops_on_pages(x, y);
        let at_gap = self
            .sidebar_drop_gap()
            .filter(|&gap| over_sidebar && self.thumbnail_gap(y) == Some(gap));
        self.clear_thumbnail_hover();
        let overlay_hover = self.canvas_drop_hover.take();
        let open_card = self.open_card_rect(self.drop_cards.unwrap_or(WindowCards::BOTH));
        self.open_drop_card_bounds.set(iced::Rectangle::default());
        let add_card =
            self.add_card_for(overlay_hover.is_some_and(|hover| hover.page_count.is_some()));
        self.add_drop_card_bounds.set(iced::Rectangle::default());
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return DropTarget::Default;
        }
        if let Some(gap) = at_gap {
            // Keep the auto-opened Pages sidebar visible so the user immediately
            // sees the newly inserted pages in place.
            self.drag_prev_sidebar = None;
            return DropTarget::PagesGap(gap);
        }
        if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        if over_sidebar {
            return DropTarget::Cancel;
        }
        let control_add = crate::dnd::sidebar_shortcut(self.modifiers)
            && overlay_hover.is_some_and(|hover| hover.card == Some(CanvasDropCard::AddToThisPdf));
        if (to_panel || control_add) && self.is_over_pages(x, y) {
            return DropTarget::AddToThisPdf;
        }
        if let Some(hover) = overlay_hover {
            let point = iced::Point::new(x, y);
            return match hover.card {
                Some(CanvasDropCard::AddToThisPdf) if add_card.contains(point) => {
                    DropTarget::AddToThisPdf
                }
                Some(CanvasDropCard::OpenInNewTab) if open_card.contains(point) => {
                    DropTarget::OpenInNewTab
                }
                _ => DropTarget::Cancel,
            };
        }
        DropTarget::Default
    }

    /// What letting go at `(x, y)` would do now, as
    /// [`Self::take_drop_target`] would answer, without clearing anything:
    /// so macOS shows the green plus only where a drop adds or opens.
    pub fn drop_target_now(&self, x: f32, y: f32, to_panel: bool) -> DropTarget {
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            return DropTarget::Default;
        }
        let over_sidebar = self.drops_on_pages(x, y);
        if let Some(gap) = self.sidebar_drop_gap()
            && over_sidebar
            && self.thumbnail_gap(y) == Some(gap)
        {
            return DropTarget::PagesGap(gap);
        }
        if over_sidebar {
            return DropTarget::Cancel;
        }
        let overlay_hover = self.canvas_drop_hover;
        let control_add = crate::dnd::sidebar_shortcut(self.modifiers)
            && overlay_hover.is_some_and(|hover| hover.card == Some(CanvasDropCard::AddToThisPdf));
        if (to_panel || control_add) && self.is_over_pages(x, y) {
            return DropTarget::AddToThisPdf;
        }
        if let Some(hover) = overlay_hover {
            let point = iced::Point::new(x, y);
            let open_card = self.open_card_rect(self.drop_cards.unwrap_or(WindowCards::BOTH));
            let add_card = self.add_card_for(hover.page_count.is_some());
            return match hover.card {
                Some(CanvasDropCard::AddToThisPdf) if add_card.contains(point) => {
                    DropTarget::AddToThisPdf
                }
                Some(CanvasDropCard::OpenInNewTab) if open_card.contains(point) => {
                    DropTarget::OpenInNewTab
                }
                _ => DropTarget::Cancel,
            };
        }
        DropTarget::Default
    }

    /// Whether the cards step aside, as a split spot at the
    /// canvas's edge is chosen and fills half of it.
    pub fn set_drop_cards_aside(&self, aside: bool) {
        self.drop_cards_aside.set(aside);
    }

    /// Whether the Two-Card Drop Overlay is currently showing over the canvas.
    pub fn has_canvas_drop_overlay(&self) -> bool {
        self.canvas_drop_hover.is_some()
    }

    /// Drives the Two-Card Drop Overlay hover state (used both by live OS drags
    /// and deterministic tests / visual previews).
    #[cfg(test)]
    pub fn set_canvas_drop_preview(&mut self, at: Option<(f32, f32)>, file_count: usize) {
        self.drop_hover = None;
        self.update_canvas_drop_hover_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count,
                is_single_image: false,
            },
            crate::dnd::sidebar_shortcut(self.modifiers),
            None,
        );
    }

    // A page drag offers just one card, centred in the same space as
    // the usual pair. Use its drawn bounds once layout has run.
    fn add_card_for(&self, pages: bool) -> iced::Rectangle {
        let probed = self.add_drop_card_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let (add, open) = drop_card_bounds(self.canvas_bounds.get());
        if !pages {
            return add;
        }
        iced::Rectangle {
            x: (add.x + open.x) * 0.5,
            y: (add.y + open.y) * 0.5,
            ..add
        }
    }

    pub(super) fn update_canvas_drop_hover_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
        control: bool,
        page_count: Option<usize>,
    ) {
        let Some((x, y)) = at else {
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            return;
        };
        if (info.file_count == 0 && page_count.is_none())
            || self.image_mode
            || (self.markup_bar && info.is_single_image)
            || self.rename_in_progress()
            || !matches!(self.state, State::Ready(_))
        {
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            return;
        }
        let canvas = self.canvas_bounds.get();
        if !canvas.contains(iced::Point::new(x, y)) {
            self.canvas_drop_hover = None;
            return;
        }
        let cards = if page_count.is_some() {
            WindowCards::ADD_ONLY
        } else {
            self.drop_cards
                .unwrap_or(WindowCards::files(info.file_count))
        };
        let point = iced::Point::new(x, y);
        let control = self.drop_cards.is_none() && control;
        let card =
            if cards.add && (self.add_card_for(page_count.is_some()).contains(point) || control) {
                Some(CanvasDropCard::AddToThisPdf)
            } else if cards.tabs > 0 && self.open_card_rect(cards).contains(point) {
                Some(CanvasDropCard::OpenInNewTab)
            } else {
                None
            };
        self.canvas_drop_hover = Some(CanvasDropHover {
            card,
            file_count: info.file_count,
            page_count,
        });
    }

    /// A Cove window, or a tab pulled out of one, is
    /// over this window at `x`, `y`, or has left (`None`). The cards it
    /// brings (`cards`) fade in at once, the Pages sidebar opens at the
    /// left edge as for a file. Only cards wait for a deliberate pause;
    /// the sidebar shows its insertion line immediately. A card's
    /// `settle` (0 to 1) controls its accent as it becomes chosen.
    pub fn window_drag_over(
        &mut self,
        at: Option<(f32, f32)>,
        cards: WindowCards,
        chosen: bool,
        settle: f32,
    ) -> Task<Message> {
        self.window_drag_with_rails(at, cards, chosen, settle, None)
    }

    pub fn window_drag_with_rails(
        &mut self,
        at: Option<(f32, f32)>,
        cards: WindowCards,
        chosen: bool,
        settle: f32,
        split_left: Option<iced::Rectangle>,
    ) -> Task<Message> {
        let shown = self.canvas_drop_hover.filter(|_| self.drop_cards.is_some());
        let cards_before = self.drop_cards;
        self.drop_cards = at.map(|_| cards);
        self.drop_pointer = at;
        self.drop_unchosen = at.is_some() && !chosen;
        self.drop_settle = if at.is_some() {
            settle.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let task = self.drag_over_file(
            at,
            crate::dnd::DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
            split_left,
            false,
            None,
        );
        if self.sidebar_drop_gap().is_some() {
            // A narrow, labelled gap is already an explicit destination.
            // Remove the cards, even if they were mid-fade on the last frame.
            self.drop_unchosen = false;
            self.drop_settle = 1.;
            return task;
        }
        let now = std::time::Instant::now();
        match (shown, self.canvas_drop_hover) {
            // They came up: they fade in, gently growing into place.
            (None, Some(_)) => {
                self.drop_leaving = None;
                self.drop_fade_in = Some(Fade::new(now, 0.0, 1.0, Fade::IN));
            }
            // They went: they fade out where they were.
            (Some(hover), None) => {
                let from = self.drop_fade_in.map_or(1.0, |fade| fade.at(now));
                self.drop_leaving =
                    Some((hover, cards_before, Fade::new(now, from, 0.0, Fade::OUT)));
                self.drop_fade_in = None;
            }
            _ => {}
        }
        if at.is_none() {
            self.open_drop_card_bounds.set(iced::Rectangle::default());
        }
        task
    }

    /// What a Cove window over this window at `x`, `y` would land
    /// on now, with the cards it brought up: a gap among the pages in the
    /// Pages sidebar, or a card. Nothing changes; the app watches how long
    /// the pointer stays on one before it counts as chosen.
    pub fn window_drop_spot(&self, x: f32, y: f32) -> Option<DropTarget> {
        let cards = self.drop_cards?;
        if !matches!(self.state, State::Ready(_)) || self.image_mode {
            return None;
        }
        if cards.add && self.drops_on_pages(x, y) {
            return self.thumbnail_gap(y).map(DropTarget::PagesGap);
        }
        self.canvas_drop_hover?;
        let point = iced::Point::new(x, y);
        if cards.add && self.add_card_for(false).contains(point) {
            return Some(DropTarget::AddToThisPdf);
        }
        (cards.tabs > 0 && self.open_card_rect(cards).contains(point))
            .then_some(DropTarget::OpenInNewTab)
    }

    /// Where the Open in New Tab card is drawn for `cards`: beside Add to
    /// This PDF, or alone in the middle.
    fn open_card_rect(&self, cards: WindowCards) -> iced::Rectangle {
        let canvas = self.canvas_bounds.get();
        if cards.add || cards.blocked.is_some() {
            return drop_card_bounds(canvas).1;
        }
        let probed = self.open_drop_card_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let card = join_card_bounds(canvas.size());
        card + iced::Vector::new(canvas.x, canvas.y)
    }

    /// Lays the page canvas out at `bounds`, as drawing the window does:
    /// for the app's headless tests, which draw nothing.
    #[doc(hidden)]
    pub fn lay_out_canvas(&self, bounds: iced::Rectangle) {
        self.canvas_bounds.set(bounds);
    }

    /// Where a Cove window let go at `x`, `y` lands: on a card
    /// the overlay shows, or on a gap among the pages in the Pages sidebar,
    /// once the pointer has moved since they came up. Anywhere else, or
    /// before, `None`: the window was only moved. The cards go.
    pub fn window_drop_target(&mut self, x: f32, y: f32) -> Option<DropTarget> {
        let chosen = !std::mem::take(&mut self.drop_unchosen);
        let cards = self.drop_cards.unwrap_or(WindowCards::BOTH);
        let shown = chosen && self.canvas_drop_hover.is_some();
        let point = iced::Point::new(x, y);
        let over_add = shown && cards.add && self.add_card_for(false).contains(point);
        let over_open = shown && cards.tabs > 0 && self.open_card_rect(cards).contains(point);
        let on_pages = chosen && cards.add && self.drops_on_pages(x, y);
        let opened_sidebar = self.drag_prev_sidebar;
        let target = self.take_drop_target(x, y, false);
        // The cards go where they are, fading out.
        if let Some(hover) = self
            .canvas_drop_hover
            .or(self.drop_leaving.map(|(hover, ..)| hover))
        {
            let now = std::time::Instant::now();
            let from = self.drop_fade_in.map_or(1.0, |fade| fade.at(now));
            self.drop_leaving = Some((hover, Some(cards), Fade::new(now, from, 0.0, Fade::OUT)));
        }
        self.drop_cards = None;
        self.drop_pointer = None;
        self.drop_fade_in = None;
        self.drop_settle = 0.0;
        let target = match target {
            DropTarget::PagesGap(gap) if on_pages => Some(DropTarget::PagesGap(gap)),
            _ if over_add => Some(DropTarget::AddToThisPdf),
            _ if over_open => Some(DropTarget::OpenInNewTab),
            _ => None,
        };
        // Only moved: a Pages sidebar the drag opened closes again.
        if target.is_none()
            && let Some(sidebar) = opened_sidebar
        {
            self.sidebar = sidebar;
        }
        target
    }

    /// Pages of another Cove window are on their way here, as a
    /// dropped file's are once read: their place is kept at the gap `target` names or at the end. They arrive
    /// as [`Message::InsertRead`] with the id returned, and go in by the
    /// same steps, one ⌘Z undoing them. No id when pages cannot go in now.
    pub fn begin_window_insert(&mut self, target: DropTarget) -> (Task<Message>, Option<u64>) {
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            return (Task::none(), None);
        }
        if self.page_commands_wait() {
            self.notice = Some(crate::fl!("pages-insert-busy"));
            return (Task::none(), None);
        }
        let gap = match target {
            DropTarget::PagesGap(gap) => Some(gap),
            _ => self.viewer().map(PdfViewer::page_count),
        };
        let Some(map) = self.insertion_map() else {
            return (Task::none(), None);
        };
        (Task::none(), Some(self.queue_pending_insert(map, gap)))
    }

    /// This whole document as a PDF with every edit accepted in it, for its
    /// pages to be copied into another window. Typing is
    /// committed first; the worker takes it before writing, and validates
    /// the PDF it writes. The drop's pages never go into this document's
    /// file; only its own committed typing is saved to it, by the usual
    /// autosave, as when switching tabs.
    #[expect(
        clippy::type_complexity,
        reason = "Return immediate UI work separately from the deferred PDF bytes"
    )]
    pub fn export_document(
        &mut self,
    ) -> (
        Task<Message>,
        Option<
            std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send>>,
        >,
    ) {
        if self.image_mode || self.page_commands_wait() {
            return (Task::none(), None);
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer() else {
            return (commit, None);
        };
        let (send, bytes) = iced::futures::channel::oneshot::channel();
        let receiver = viewer.handle.export(
            prev_pdf::engine::ExportOptions::default(),
            Box::new(move |written| {
                let _ = send.send(written.to_vec());
                Ok(())
            }),
        );
        let ready = async move {
            prev_pdf::worker::flatten(receiver.await)
                .map_err(|error| crate::i18n::Describe::describe(&error))?;
            bytes.await.map_err(|_| crate::fl!("pages-export-stopped"))
        };
        (commit, Some(Box::pin(ready)))
    }

    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// a drop over the page goes among the pages, at the end, as a drop on
    /// the thumbnails would. Returns files it does not take, for the app
    /// to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>) {
        let (task, files, _) = self.drop_in_checked(x, y, dropped, action, to_panel);
        (task, files)
    }

    /// Takes a drop at `x`, `y` and reports whether the window accepted the
    /// payload (`false` when the drop was refused, such as while a rename is
    /// in flight, so a cross-window page Move never deletes the source page).
    pub fn drop_in_checked(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        self.drop_in_with_target(x, y, dropped, action, to_panel, DropTarget::Default)
    }

    /// Takes a drop at `x`, `y` using an optional pre-resolved [`DropTarget`]
    /// captured synchronously at drop time (before async payload decoding).
    pub fn drop_in_with_target(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
        target: DropTarget,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        let target = if target == DropTarget::Default
            && (self.canvas_drop_hover.is_some() || matches!(dropped, Dropped::Pages(_)))
        {
            self.take_drop_target(x, y, to_panel)
        } else {
            target
        };
        // Page moves must have a confirmed destination before committing
        // typing or changing either document. Never use the current page.
        let rejected_pages = matches!(dropped, Dropped::Pages(_))
            && !matches!(target, DropTarget::PagesGap(_) | DropTarget::AddToThisPdf);
        if target == DropTarget::Cancel || rejected_pages {
            self.drag_over(None);
            if rejected_pages {
                self.cancel_outgoing_move();
            }
            return (Task::none(), Vec::new(), false);
        }
        self.drop_hover = None;
        self.canvas_drop_hover = None;
        self.add_drop_card_bounds.set(iced::Rectangle::default());
        if self.rename_in_progress() {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), Vec::new(), false);
        }
        if !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), dropped_files(dropped), false);
        }
        let add_card_targeted = target == DropTarget::AddToThisPdf;
        let explicit_open_tab = target == DropTarget::OpenInNewTab;
        let on_pages_gap = match target {
            DropTarget::PagesGap(gap) if !self.image_mode => Some(gap),
            DropTarget::Default if self.drops_on_pages(x, y) && !self.image_mode => {
                self.thumbnail_gap(y)
            }
            _ => None,
        };
        let on_pages = on_pages_gap.is_some();
        if on_pages {
            self.drag_prev_sidebar = None;
        } else if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        let to_pages = !explicit_open_tab
            && (on_pages
                || (to_panel && !self.image_mode)
                || (add_card_targeted && !self.image_mode));
        // Where among the pages it goes: the line on the thumbnails, else
        // the end.
        let gap = if let Some(gap) = on_pages_gap {
            Some(gap)
        } else {
            self.viewer().map(|viewer| viewer.page_count())
        };
        let at = self.document_point(x, y);
        match dropped {
            Dropped::Pages(_) if !self.image_mode && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Pages(bytes) if !self.image_mode => {
                let commit = self.commit_typing();
                let State::Ready(viewer) = &mut self.state else {
                    return (commit, Vec::new(), false);
                };
                let gap = on_pages_gap.unwrap_or_else(|| viewer.page_count());
                // Pages of this window, dragged out and back: moved or
                // copied here.
                if let Some(outgoing) = self.outgoing_pages.as_mut() {
                    outgoing.handled = true;
                    if action == Action::Move {
                        let pages = outgoing.pages.clone();
                        let task = viewer.move_pages(&pages, gap);
                        return (
                            Task::batch([commit, self.viewer_task(task)]),
                            Vec::new(),
                            true,
                        );
                    }
                }
                let task = viewer.insert_document(gap, bytes);
                (
                    Task::batch([commit, self.viewer_task(task)]),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("drag-pages-need-document"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(_) if to_pages && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(image) if to_pages => {
                let commit = self.commit_typing();
                let insert = self.insert_images_at(vec![image], gap);
                (Task::batch([commit, insert]), Vec::new(), true)
            }
            Dropped::Image(image) if self.markup_bar => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                    Arc::new(image),
                    at,
                ))),
                Vec::new(),
                true,
            ),
            Dropped::Image(_) => (Task::none(), Vec::new(), false),
            Dropped::Text(text) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, at))),
                Vec::new(),
                true,
            ),
            // PDFs and images go in among the pages; other files open as
            // usual.
            Dropped::Files(paths) if to_pages => {
                let (pages, others): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| becomes_pages(path));
                if pages.is_empty() {
                    return (Task::none(), others, true);
                }
                if self.page_commands_wait() {
                    self.notice = Some(crate::fl!("pages-insert-busy"));
                    return (Task::none(), others, false);
                }
                let commit = self.commit_typing();
                let insert = self.insert_files_at(pages, gap);
                (Task::batch([commit, insert]), others, true)
            }
            // A photo dropped on the canvas is an edit only during markup
            // (and never when the user explicitly chose Open in New Tab).
            Dropped::Files(paths)
                if !explicit_open_tab
                    && self.markup_bar
                    && paths.len() == 1
                    && at.is_some_and(|(x, y)| {
                        self.viewer()
                            .is_some_and(|viewer| viewer.layout.hit(x, y).is_some())
                    }) =>
            {
                let path = paths[0].clone();
                let Ok(Some(crate::filetype::FileKind::Image(format))) =
                    crate::filetype::detect_path(&path)
                else {
                    return (Task::none(), paths, true);
                };
                (
                    Task::perform(
                        spawn(move || {
                            std::fs::read(&path)
                                .ok()
                                .and_then(|bytes| crate::paste::decode(&bytes, format))
                        }),
                        move |result| Message::DroppedImage(result.ok().flatten(), at),
                    ),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Files(paths) => (Task::none(), paths, true),
            Dropped::Nothing => (Task::none(), Vec::new(), false),
        }
    }
}

/// Whether a file dropped among the pages goes in as pages: a PDF, or an
/// image as a page of its own.
fn becomes_pages(path: &std::path::Path) -> bool {
    matches!(
        crate::filetype::detect_path(path),
        Ok(Some(
            crate::filetype::FileKind::Pdf
                | crate::filetype::FileKind::Image(_)
                | crate::filetype::FileKind::Svg
        ))
    )
}

fn dropped_files(dropped: Dropped) -> Vec<PathBuf> {
    match dropped {
        Dropped::Files(paths) => paths,
        _ => Vec::new(),
    }
}
