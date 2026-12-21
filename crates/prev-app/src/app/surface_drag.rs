use super::*;

/// Native modifier state is sampled at each use. Synthetic drags supply
/// their own modifiers, independent of the user's keyboard. During a native
/// drag the cached key event can predate Command joining Control for a
/// screenshot. AppKit has the current chord.
fn sidebar_held(control: bool) -> bool {
    if cfg!(headless) {
        control
    } else {
        prev::dnd::control_held()
    }
}

impl Window {
    /// Snapshot what AppKit can hit during the next Finder update. The queued
    /// event still chooses and validates the actual destination on release.
    pub(super) fn track_file_badge(
        &self,
        surface: usize,
        available: bool,
        delay: settings::EdgeSplitDelay,
        control: bool,
    ) {
        let size = self.size;
        let strip = self.strip.bounds.get();
        let vacant = self.choosing().map(|_| self.companion_bounds.get());
        let paired = self.comparison_state.is_some();
        let may_join = available && self.accepts_tabs();
        let instant = delay == settings::EdgeSplitDelay::Instant;
        let edges = (available && delay.duration().is_some())
            .then(|| self.split_targets(false))
            .flatten();
        let held = self.file_split.map(|hold| hold.edge);
        let card = self.card_bounds();
        let Content::Document(document) = &self.active_tab().content else {
            prev::dnd::set_file_badge(surface, move |at, _| start::inside_drop_ring(size, at));
            return;
        };
        let markup = document
            .pdf
            .as_ref()
            .is_some_and(|pdf| pdf.markup_bar_shown());
        let pdf = document.pdf.as_ref().map(|pdf| {
            let canvas = pdf.drop_area();
            let (add, open) = pdf_window::drop_card_bounds(canvas);
            let pages = pdf.pages_drop_hit();
            let ready = pdf.viewer().is_some() && !pdf.rename_in_progress();
            move |at: iced::Point, stamp: bool| {
                ready
                    && (pages(at.x, at.y)
                        || canvas.contains(at) && (stamp || add.contains(at) || open.contains(at)))
            }
        });
        let image = document
            .images
            .as_ref()
            .filter(|photo| photo.markup_ready_shown())
            .map(|photo| photo.drop_area());
        prev::dnd::set_file_badge(surface, move |at, info| {
            if !(0.0..=size.width).contains(&at.x) || !(0.0..=size.height).contains(&at.y) {
                return false;
            }
            if strip.is_some_and(|bar| bar.contains(at)) {
                return may_join;
            }
            if vacant.is_some_and(|pane| pane.contains(at)) {
                return true;
            }
            let to_panel = sidebar_held(control);
            let stamp = info.is_single_image && markup;
            if info.file_count > 0
                && !stamp
                && !to_panel
                && let Some(edge) = edges.and_then(|edges| edges.into_iter().find(|e| e.takes(at)))
            {
                return instant || (held == Some(edge) && prev::dnd::surface_takes_drop(surface));
            }
            match &pdf {
                Some(hit) => hit(at, stamp || to_panel),
                None => {
                    !paired
                        && (card.contains(at)
                            || !to_panel
                                && info.is_single_image
                                && image.is_some_and(|area| area.contains(at)))
                }
            }
        });
    }
}

impl Prev {
    pub fn handle_drag(&mut self, event: DragEvent) -> Task<Message> {
        // The window that started a drag learns how it ended.
        if let DragEvent::SourceEnded { action } = event {
            for window in self.windows.values_mut() {
                if window.drag_accepted || window.file_split.is_some_and(|hold| hold.tab.is_none())
                {
                    window.clear_file_drag();
                }
            }
            self.drag_whole = false;
            let Some(id) = self.drag_origin.take() else {
                return Task::none();
            };
            return self.with_pdf(id, |pdf| pdf.drag_ended(action));
        }
        let surface = match event {
            DragEvent::Entered { surface, .. }
            | DragEvent::Moved { surface, .. }
            | DragEvent::Left { surface }
            | DragEvent::Dropped { surface, .. } => surface,
            DragEvent::SourceEnded { .. } => return Task::none(),
        };
        self.handle_surface_drag(event, surface, prev::dnd::dragging_info_for(surface))
    }

    /// A title over its own window can show This Document Again, even in
    /// full screen. Only a different window needs permission to move the tab.
    pub fn carried_by_title(&self, id: window::Id, pages: bool) -> Option<DocId> {
        let doc = self.drag_origin.filter(|_| self.drag_whole && !pages)?;
        let (owner, _) = self.locate(doc)?;
        ((owner == id || self.can_move_tab(doc))
            && !self.window_busy(owner)
            && self.tab(doc).is_some_and(Tab::can_share_pane))
        .then_some(doc)
    }

    /// Whether `path`, as dropped, is the file document `doc` shows: the
    /// title drag's own file, not one swapped in since.
    fn carries_path(&self, doc: DocId, path: &Path) -> bool {
        let Some(Content::Document(d)) = self.tab(doc).map(|tab| &tab.content) else {
            return false;
        };
        let same = |a: &Path, b: &Path| {
            a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
        };
        same(d.shown_path(), path)
    }

    pub fn handle_surface_drag(
        &mut self,
        event: DragEvent,
        surface: usize,
        drag_info: prev::dnd::DragPayloadInfo,
    ) -> Task<Message> {
        let Some((&id, _)) = self
            .windows
            .iter()
            .find(|(_, window)| window.surface == Some(surface))
        else {
            if matches!(event, DragEvent::Left { .. } | DragEvent::Dropped { .. }) {
                prev::dnd::clear_surface_drag(surface);
            }
            // The receiver may have closed after the last hover.
            if matches!(event, DragEvent::Dropped { .. })
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        };
        let to_panel = sidebar_held(self.control);
        // Cove's page payload has no Finder file count. It can only offer
        // insertion, never the file opener or a split.
        let pages = self
            .drag_origin
            .and_then(|origin| self.pdf_mut(origin))
            .and_then(|pdf| pdf.outgoing_page_count());
        // Both split spots and vacant panes let the chooser reuse the
        // original document, whether as another view or as a moved tab.
        let carried = self.carried_by_title(id, pages.is_some());
        let available = !self.window_busy(id) && !self.quit_in_progress();
        let may_split = available
            && self.settings.edge_split_delay.duration().is_some()
            && (self.drag_origin.is_none() || carried.is_some())
            && !to_panel;
        let window = self.windows.get_mut(&id).unwrap();
        if matches!(event, DragEvent::Left { .. } | DragEvent::Dropped { .. })
            || window.settings_open
        {
            // No plus once the drag has gone, or over Settings.
            prev::dnd::set_surface_takes_drop(surface, false);
        }
        if matches!(event, DragEvent::Left { .. }) || window.settings_open {
            window.clear_file_drag();
            prev::dnd::clear_surface_drag(surface);
            if let Some(dialog) = self
                .combine_dialog
                .as_mut()
                .filter(|d| d.window == Some(id))
            {
                dialog.drag_hover = false;
            }
            if matches!(event, DragEvent::Dropped { .. })
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        }
        let indicated = window.file_split.take();
        if matches!(event, DragEvent::Moved { .. }) {
            window.file_split = indicated;
        }
        // When `File -> Combine Files…` is open on this window, drags feed
        // straight into the Combine list instead of the document behind it.
        if self
            .combine_dialog
            .as_ref()
            .is_some_and(|d| d.window == Some(id))
        {
            let dialog_id = self.combine_dialog.as_ref().unwrap().id;
            let busy = self.combine_dialog.as_ref().unwrap().is_busy();
            window.drag_hover = false;
            if let Content::Document(Document { pdf: Some(pdf), .. }) =
                &mut window.tabs[window.active].content
            {
                pdf.drag_over(None);
            }
            match event {
                DragEvent::Entered { accepted, .. } => {
                    window.drag_accepted = accepted;
                    // The Combine list takes a drop anywhere over it.
                    prev::dnd::set_surface_takes_drop(surface, accepted && !busy);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = accepted && !busy;
                    }
                    return Task::none();
                }
                DragEvent::Moved { .. } => {
                    prev::dnd::set_surface_takes_drop(surface, window.drag_accepted && !busy);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = window.drag_accepted && !busy;
                    }
                    return Task::none();
                }
                DragEvent::Left { .. } => unreachable!("handled before routing the drag"),
                DragEvent::Dropped {
                    mime, data, action, ..
                } => {
                    window.drag_accepted = false;
                    prev::dnd::clear_surface_drag(surface);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = false;
                    }
                    if action == prev::drag::Action::Move
                        && let Some(origin) = self.drag_origin
                        && let Some(src) = self.pdf_mut(origin)
                    {
                        src.cancel_outgoing_move();
                    }
                    if !busy {
                        if mime == prev::dnd::URI_LIST_MIME {
                            let files: Vec<PathBuf> =
                                prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                                    .iter()
                                    .filter_map(|uri| dialog::file_uri_to_path(uri))
                                    .collect();
                            if !files.is_empty() {
                                return self.update_combine(
                                    combine_ui::CombineMessage::FilesPicked(dialog_id, Ok(files)),
                                );
                            }
                            return self.update_combine(combine_ui::CombineMessage::DropError(
                                dialog_id,
                                "Only PDF files and images can be combined.".to_owned(),
                            ));
                        } else if mime == "application/pdf" && !data.is_empty() {
                            return self.update_combine(combine_ui::CombineMessage::AddPdfBytes(
                                dialog_id, data,
                            ));
                        } else {
                            return self.update_combine(combine_ui::CombineMessage::DropError(
                                dialog_id,
                                "Only PDF files and images can be combined.".to_owned(),
                            ));
                        }
                    }
                    return Task::none();
                }
                DragEvent::SourceEnded { .. } => return Task::none(),
            }
        }
        let point = match &event {
            DragEvent::Entered { x, y, .. }
            | DragEvent::Moved { x, y, .. }
            | DragEvent::Dropped { x, y, .. } => Some(iced::Point::new(*x as f32, *y as f32)),
            _ => None,
        };
        let on_strip = point.is_some_and(|at| window.strip.contains(at));
        let strip_takes = on_strip
            && available
            && window.accepts_tabs()
            && self.drag_origin.is_none()
            && drag_info.file_count > 0;
        let doc = window.active_tab().id;
        let outside_start = matches!(window.active_tab().content, Content::Start(_))
            && point.is_some_and(|at| !start::inside_drop_ring(window.size, at));
        let hover_at = match &event {
            DragEvent::Entered { accepted: true, .. } => point,
            DragEvent::Moved { .. } if window.drag_accepted => point,
            _ => None,
        };
        let previous_hover = window.file_hover.take();
        if let Some(at) = hover_at
            && (drag_info.file_count > 0 || pages.is_some())
            && let Content::Document(d) = &window.active_tab().content
            && (strip_takes
                || d.pdf.as_ref().is_some_and(|pdf| {
                    !pdf.is_image_mode() && !(pdf.markup_bar_shown() && drag_info.is_single_image)
                })
                || d.markdown.is_some()
                || d.images.as_ref().is_some_and(|image| {
                    !drag_info.is_single_image || !image.drop_on_markup(at.x, at.y, to_panel)
                }))
            && (pages.is_none() || d.pdf.is_some())
        {
            window.file_hover = Some((doc, at, drag_info.file_count));
        }
        let split_left = {
            window.drag_rails =
                may_split && !on_strip && window.file_hover.is_some() && drag_info.file_count > 0;
            window
                .drag_rails
                .then(|| window.split_targets(drag_info.is_single_image))
                .flatten()
                .map(|targets| targets[0].bounds())
        };
        let vacant = point.and_then(|at| window.vacant_at(at));
        if let Some(paired::ComparisonState::Choosing(c)) = window.comparison_state.as_mut() {
            c.hovering = vacant.is_some()
                && match &event {
                    DragEvent::Entered { accepted, .. } => *accepted,
                    DragEvent::Moved { .. } => window.drag_accepted,
                    _ => false,
                };
        }
        let edge = (may_split && !on_strip)
            .then(|| window.file_edge(&event, drag_info))
            .flatten();
        let wake = if matches!(event, DragEvent::Entered { .. } | DragEvent::Moved { .. }) {
            window.track_edge(id, edge, None, self.settings.edge_split_delay)
        } else {
            Task::none()
        };
        // What letting go here would do, besides the PDF's own
        // spots, so macOS draws the green plus only where a drop adds or
        // opens: a split spot that has come up, a vacant side of Split
        // View, or the Open in New Tab card over another kind of page.
        let on_card = point.is_some_and(|at| window.card_bounds().contains(at));
        let (split_takes, edge_blocks) = (
            window
                .file_split
                .is_some_and(|hold| hold.ready(edge, None, paired::edge_now()))
                && drag_info.file_count > 0,
            edge.is_some() || window.file_split.is_some(),
        );
        let vacant_takes = vacant.is_some() && drag_info.file_count > 0;
        let file_hover = window.file_hover;
        let mut pdf = match &mut window.tabs[window.active].content {
            Content::Document(Document { pdf: Some(pdf), .. }) => Some(pdf.as_mut()),
            _ => None,
        };
        let renaming = pdf.as_ref().is_some_and(|pdf| pdf.rename_in_progress());
        // An inactive sheet is activation-only. Never let a drop on it,
        // a pane title or the divider fall back to the active PDF's page.
        // Apply this before decoding, so a rejected Move keeps its source.
        let outside_target = (edge.is_some() || indicated.is_some())
            && matches!(event, DragEvent::Dropped { .. })
            || vacant.is_some()
            || window.comparison_state.is_some()
                && match &event {
                    DragEvent::Entered { x, y, .. }
                    | DragEvent::Moved { x, y, .. }
                    | DragEvent::Dropped { x, y, .. } => {
                        let (x, y) = (*x as f32, *y as f32);
                        !pdf.as_ref()
                            .is_some_and(|p| p.is_over_pages(x, y) || p.drops_on_pages(x, y))
                    }
                    _ => false,
                };
        let outside_window = match &event {
            DragEvent::Entered { x, y, .. }
            | DragEvent::Moved { x, y, .. }
            | DragEvent::Dropped { x, y, .. } => {
                !(0.0..=f64::from(window.size.width)).contains(x)
                    || !(0.0..=f64::from(window.size.height)).contains(y)
            }
            _ => false,
        };
        let blocked = renaming || on_strip || outside_start || outside_target || outside_window;
        // The same choices the release below makes, asked now.
        let takes = |accepted: bool, pdf: Option<&PdfWindow>, (x, y): (f32, f32)| {
            if !accepted || outside_window || outside_start || renaming {
                return false;
            }
            if on_strip {
                return strip_takes;
            }
            if split_takes || vacant_takes {
                return true;
            }
            if blocked || edge_blocks {
                return false;
            }
            match pdf {
                Some(pdf) => {
                    let target = pdf.drop_target_now(x, y, to_panel);
                    target != pdf_window::DropTarget::Cancel
                        && !(file_hover.is_some() && target == pdf_window::DropTarget::Default)
                }
                None => file_hover.is_none_or(|(owner, at, _)| {
                    owner == doc && on_card && at == iced::Point::new(x, y)
                }),
            }
        };
        match event {
            DragEvent::Entered { x, y, .. } | DragEvent::Moved { x, y, .. } => {
                let at = (x as f32, y as f32);
                window.drag_accepted = hover_at.is_some();
                window.drag_hover = window.drag_accepted && !blocked;
                let task = pdf.as_deref_mut().map(|pdf| {
                    pdf.drag_over_file(
                        window.drag_hover.then_some(at),
                        drag_info,
                        split_left,
                        to_panel,
                        pages,
                    )
                    .map(move |message| Message::Pdf(doc, message))
                });
                prev::dnd::set_surface_takes_drop(
                    surface,
                    takes(window.drag_accepted, pdf.as_deref(), at),
                );
                return Task::batch([Some(wake), task].into_iter().flatten());
            }
            DragEvent::Left { .. } => unreachable!("handled before routing the drag"),
            DragEvent::Dropped {
                x,
                y,
                mime,
                data,
                action,
                ..
            } => {
                let stale_file = !window.drag_accepted
                    && drag_info.file_count > 0
                    && mime == prev::dnd::URI_LIST_MIME;
                window.drag_accepted = false;
                window.drag_hover = false;
                let (x, y) = (x as f32, y as f32);
                use pdf_window::DropTarget;
                let drop_target = if !blocked && !stale_file {
                    if let Some(pdf) = pdf {
                        let target = pdf.take_drop_target(x, y, to_panel);
                        if previous_hover.is_some() && target == DropTarget::Default {
                            DropTarget::Cancel
                        } else {
                            target
                        }
                    } else if let Some((owner, at, _)) = previous_hover {
                        let card = window.card_bounds();
                        if owner == doc
                            && card.contains(at)
                            && card.contains(iced::Point::new(x, y))
                        {
                            DropTarget::OpenInNewTab
                        } else {
                            DropTarget::Cancel
                        }
                    } else {
                        DropTarget::Default
                    }
                } else {
                    if let Some(pdf) = pdf {
                        pdf.drag_over(None);
                    }
                    if strip_takes
                        && !stale_file
                        && !outside_window
                        && !renaming
                        && mime == prev::dnd::URI_LIST_MIME
                    {
                        DropTarget::OpenInNewTab
                    } else {
                        DropTarget::Cancel
                    }
                };
                prev::dnd::clear_surface_drag(surface);
                if drop_target == DropTarget::Cancel {
                    if action == prev::drag::Action::Move
                        && let Some(origin) = self.drag_origin
                        && let Some(src) = self.pdf_mut(origin)
                    {
                        src.cancel_outgoing_move();
                    }
                    if stale_file || on_strip || outside_window || outside_start {
                        return Task::none();
                    }
                    if let Some(indicated) = indicated {
                        // A release over a different tab or an unannounced
                        // edge must never become an insert into another PDF.
                        if indicated.ready(edge, None, paired::edge_now())
                            && mime == prev::dnd::URI_LIST_MIME
                            && !renaming
                        {
                            let uris = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data));
                            if let Some(paths) = uris
                                .iter()
                                .map(|uri| dialog::file_uri_to_path(uri))
                                .collect::<Option<Vec<_>>>()
                                && !paths.is_empty()
                            {
                                let item = match (carried, paths.as_slice()) {
                                    (Some(doc), [path]) if self.carries_path(doc, path) => {
                                        paired::Choice::Tab(doc)
                                    }
                                    _ => paired::Choice::Files(Ok(paths)),
                                };
                                return self.open_on_side(id, indicated.edge, item);
                            }
                        }
                        return Task::none();
                    }
                    if let Some(ticket) = vacant
                        && mime == prev::dnd::URI_LIST_MIME
                        && !renaming
                    {
                        let paths: Vec<PathBuf> =
                            prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                                .iter()
                                .filter_map(|uri| dialog::file_uri_to_path(uri))
                                .collect();
                        if let (Some(doc), [path]) = (carried, paths.as_slice())
                            && self.carries_path(doc, path)
                        {
                            return self.choose(ticket, paired::Choice::Tab(doc));
                        }
                        return self.choose(ticket, paired::Choice::Files(Ok(paths)));
                    }
                    return Task::none();
                }
                if drop_target == DropTarget::OpenInNewTab && mime == prev::dnd::URI_LIST_MIME {
                    let files = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                        .iter()
                        .filter_map(|uri| dialog::file_uri_to_path(uri))
                        .collect();
                    return self.open_from(files, OpenFrom::Strip(id));
                }
                // Reserve the indicated gap while this page order still
                // applies. File I/O remains on the insertion worker. A URL
                // with no local path keeps the usual asynchronous decoder.
                if matches!(drop_target, pdf_window::DropTarget::PagesGap(_))
                    && mime == prev::dnd::URI_LIST_MIME
                {
                    let files: Vec<_> = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                        .iter()
                        .filter_map(|uri| dialog::file_uri_to_path(uri))
                        .collect();
                    if !files.is_empty() {
                        return self.drop_in_targeted(
                            doc,
                            (x, y),
                            action,
                            prev::drag::Dropped::Files(files),
                            to_panel,
                            drop_target,
                        );
                    }
                }
                // The private page payload is already PDF bytes. Accept or
                // reject it before SourceEnded can remove its source pages.
                if mime == prev::paste::PAGES_TYPE || mime == "application/pdf" {
                    let dropped = prev::drag::decode(&mime, data);
                    return self.drop_in_targeted(
                        doc,
                        (x, y),
                        action,
                        dropped,
                        to_panel,
                        drop_target,
                    );
                }
                // Pictures joining an image window's images need files.
                let as_file = match &window.active_tab().content {
                    Content::Document(Document {
                        images: Some(images),
                        ..
                    }) => images.takes_files(x, to_panel),
                    _ => false,
                };
                return Task::perform(
                    prev::bg::spawn(move || {
                        if as_file {
                            prev::drag::decode_as_file(&mime, data)
                        } else {
                            prev::drag::decode(&mime, data)
                        }
                    }),
                    move |dropped| {
                        Message::DropDecodedTargeted(
                            doc,
                            x,
                            y,
                            action,
                            dropped.unwrap_or(prev::drag::Dropped::Nothing),
                            to_panel,
                            drop_target,
                        )
                    },
                );
            }
            DragEvent::SourceEnded { .. } => {}
        }
        wake
    }

    /// Hands a drop to the window it landed on, opening files it leaves.
    pub fn drop_in(
        &mut self,
        doc: DocId,
        x: f32,
        y: f32,
        action: prev::drag::Action,
        dropped: prev::drag::Dropped,
        to_panel: bool,
    ) -> Task<Message> {
        self.drop_in_targeted(
            doc,
            (x, y),
            action,
            dropped,
            to_panel,
            pdf_window::DropTarget::Default,
        )
    }

    pub fn drop_in_targeted(
        &mut self,
        doc: DocId,
        (x, y): (f32, f32),
        action: prev::drag::Action,
        dropped: prev::drag::Dropped,
        to_panel: bool,
        target: pdf_window::DropTarget,
    ) -> Task<Message> {
        let is_page_move =
            action == prev::drag::Action::Move && matches!(dropped, prev::drag::Dropped::Pages(_));
        let Some((id, _)) = self.locate(doc) else {
            if is_page_move
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        };
        if target == pdf_window::DropTarget::Cancel || self.windows[&id].settings_open {
            if is_page_move
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        }
        let from_here = self.drag_origin == Some(doc);
        // A file already in a filmstrip would otherwise be silently skipped
        // or added to a different gallery with an independent image editor.
        // Preserve a deliberate drop onto the active markup canvas.
        let mut duplicates = Vec::new();
        let mut dropped = dropped;
        if !from_here
            && let prev::drag::Dropped::Files(paths) = &mut dropped
            && let Some(Content::Document(Document {
                images: Some(images),
                ..
            })) = self.tab(doc).map(|t| &t.content)
        {
            // Let markup handle a single drop before routing any leftover files.
            let markup = paths.len() == 1 && images.drop_on_markup(x, y, to_panel);
            paths.retain(|path| {
                if !markup && self.tab_showing(path).is_some() {
                    duplicates.push(path.clone());
                    false
                } else {
                    true
                }
            });
            if paths.is_empty() {
                return self.open_from(duplicates, OpenFrom::Strip(id));
            }
        }
        let previews = self.previews_on();
        let (task, files, accepted) = match &mut self.tab_mut(doc).unwrap().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                let (task, files, accepted) =
                    pdf.drop_in_with_target(x, y, dropped, action, to_panel, target);
                (
                    task.map(move |message| Message::Pdf(doc, message)),
                    files,
                    accepted,
                )
            }
            // An image dragged out of the sidebar and let go over it again.
            Content::Document(Document {
                images: Some(_), ..
            }) if from_here && matches!(dropped, prev::drag::Dropped::Files(_)) => {
                (Task::none(), Vec::new(), true)
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => {
                let accepted = !matches!(dropped, prev::drag::Dropped::Pages(_));
                let mut opened = Vec::new();
                let (task, others) = images.drop_in(x, y, dropped, action, to_panel, |paths| {
                    for path in paths {
                        if let Some(info) = prev::recents_macos::note(path) {
                            opened.push(start::RecentFile::new(path.clone(), &info, previews));
                        }
                    }
                });
                let task = task.map(move |message| Message::Image(doc, message));
                let task = Task::batch([task, self.opened_recents(opened)]);
                (task, others, accepted)
            }
            _ => match dropped {
                prev::drag::Dropped::Files(files) => (Task::none(), files, true),
                _ => (Task::none(), Vec::new(), false),
            },
        };
        if is_page_move
            && !accepted
            && let Some(origin) = self.drag_origin
            && let Some(src) = self.pdf_mut(origin)
        {
            src.cancel_outgoing_move();
        }
        // Updates that start drags or change windows run as usual.
        let after = self.with_pdf(doc, |_| Task::none());
        duplicates.extend(files);
        Task::batch([task, after, self.open_from(duplicates, OpenFrom::Strip(id))])
    }

    /// Answers a call on the control channel. The tools come in later;
    /// `ping` says which prev answers.
    pub(super) fn open_paths_if_any(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            Task::none()
        } else {
            self.open_paths(paths)
        }
    }
}
