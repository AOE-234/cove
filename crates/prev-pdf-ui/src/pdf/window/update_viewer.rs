use super::*;

fn autosave_after_idle(generation: u64) -> Task<Message> {
    Task::perform(
        crate::bg::delay(crate::autosave_delay(AUTOSAVE_DELAY)),
        move |_| Message::AutosaveDue(generation),
    )
}

impl PdfWindow {
    pub fn sync_locks(&mut self) {
        let locks = self.reading.locks;
        if let Some(viewer) = self.viewer_mut() {
            viewer.set_locks(locks);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.set_locks(locks);
        }
    }

    /// Lays the pages out for `change`, which chooses no other zoom, as
    /// Lock Zoom would hold it back like a zoom.
    pub(super) fn past_zoom_lock(
        &mut self,
        change: impl FnOnce(&mut Self) -> Task<Message>,
    ) -> Task<Message> {
        let locked = self.reading.locks.zoom;
        // Not `sync_locks`: locking anew would fix the zoom of the moment.
        let set = |window: &mut Self, zoom| {
            window.reading.locks.zoom = zoom;
            if let Some(viewer) = window.viewer_mut() {
                viewer.locks.zoom = zoom;
            }
            if let Some(split) = window.split_viewer.as_mut() {
                split.locks.zoom = zoom;
            }
        };
        set(self, false);
        let task = change(self);
        set(self, locked);
        task
    }

    pub(super) fn route_input(
        &mut self,
        mut message: PdfMessage,
        deliver: fn(&mut Self, PdfMessage) -> Task<Message>,
    ) -> Task<Message> {
        let locks = self.reading.locks;
        match &mut message {
            PdfMessage::Zoom(_) if locks.zoom => {
                return self
                    .reading
                    .update(crate::ui::reading::controls::Control::ZoomBlocked)
                    .map(Message::Reading);
            }
            PdfMessage::ScrollBy { dx, dy } => {
                let delta = locks.filter(*dx, *dy);
                if delta == (0., 0.) && delta != (*dx, *dy) {
                    return Task::none();
                }
                (*dx, *dy) = delta;
            }
            _ => {}
        }
        deliver(self, message)
    }

    pub(super) fn viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        self.route_input(message, Self::viewer_update_allowed)
    }

    fn viewer_update_allowed(&mut self, message: PdfMessage) -> Task<Message> {
        if let Some(task) = self.image_to_panel(&message) {
            return task;
        }
        // The page canvas does not see the pointer over the image window's
        // sidebar, so while an image annotation moves on an image's markup
        // the app reports where the pointer is.
        if self.image_mode
            && matches!(
                message,
                PdfMessage::Drag { .. } | PdfMessage::Release { .. }
            )
        {
            crate::drag::watch_pointer(
                matches!(message, PdfMessage::Drag { .. }) && self.moving_image(),
            );
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        if matches!(message, PdfMessage::Press { .. }) {
            if viewer.page_change_pending() {
                return Task::none();
            }
            self.pages_focus = false;
            self.search_focused = false;
            self.copy_from_split = false;
        }
        let inserted = match &message {
            PdfMessage::Restructured(_, Ok(change)) => match &change.outcome {
                prev_pdf::worker::PageOutcome::Inserted { at, count: 1 } => Some(*at),
                _ => None,
            },
            _ => None,
        };
        let answered = match &message {
            PdfMessage::Edited(_, Ok(edited)) => Some(edited.revision),
            PdfMessage::Restructured(_, Ok(change)) => Some(change.revision),
            _ => None,
        };
        let in_file = self.save_generation == self.saved_generation
            && answered.is_some_and(|revision| viewer.handle.file_holds(revision));
        let page_before = viewer.current;
        let view_before = viewer.view;
        let text_before = viewer.edit.text.is_some();
        let box_press = matches!(message, PdfMessage::Press { .. });
        let field_before = viewer.edit.field.as_ref().map(|field| field.field.id);
        let (tool_before, pointer_before) = (viewer.edit.tool, viewer.reading_pointer.get());
        let open_results = self.sidebar.is_some_and(|s| s != Sidebar::Search)
            && !self.image_mode
            && self.slideshow.is_none()
            && viewer.search.query.trim().is_empty()
            && matches!(&message, PdfMessage::SearchChanged(q) if !q.trim().is_empty());
        let before_edit = viewer.edits_sent();
        let before_figures = viewer.figure_edits();
        let was_searching =
            self.sidebar == Some(Sidebar::Search) && !viewer.search.query.trim().is_empty();
        let patch = match &message {
            PdfMessage::Edited(_, Ok(edit))
                if before_edit
                    .checked_sub(1)
                    .is_some_and(|n| self.notes_current_at == Some(n))
                    && viewer.pending_edit_count() == 1
                    && !viewer.page_change_pending()
                    && !viewer.edit.history.shared() =>
            {
                Some((edit.page, viewer.generation(edit.page)))
            }
            _ => None,
        };
        // IME preedit stays in the widget. Only an accepted input action
        // schedules a write, and the delayed message carries no draft text.
        let typing = match &message {
            PdfMessage::Editing(
                EditMessage::TextAction(a)
                | EditMessage::FieldAction(a)
                | EditMessage::NoteTitleAction(a),
            ) => a.is_edit(),
            PdfMessage::Editing(
                EditMessage::FieldInput(_) | EditMessage::Undo | EditMessage::Redo,
            ) => true,
            _ => false,
        };
        let pasted_missing = match &message {
            PdfMessage::Editing(EditMessage::PasteText(text, _)) => prev_pdf::missing_symbol(text),
            PdfMessage::Editing(EditMessage::PasteOnPage { clip, .. }) => matches!(&**clip,
                crate::paste::Clip::Text(text) if prev_pdf::missing_symbol(text)),
            _ => false,
        };
        let task = viewer.update(message).map(Message::Viewer);
        if !self.warned_missing_symbol && (pasted_missing || typing && viewer.missing_symbol()) {
            self.warned_missing_symbol = true;
            self.shell.notice = Some(crate::fl!("markup-missing-symbol"));
        }
        let task = if typing
            && !self.image_mode
            && (viewer.edit.text.is_some() || viewer.edit.typing_field())
        {
            self.save_generation += 1;
            Task::batch([task, autosave_after_idle(self.save_generation)])
        } else {
            task
        };
        // The viewer advances the generation only for an accepted snapshot.
        let changed_page = patch
            .and_then(|(page, previous)| (viewer.generation(page) == previous + 1).then_some(page));
        let figures_changed = viewer.figure_edits() != before_figures;
        let task = if let Some(split) = self.split_viewer.as_mut()
            && before_edit != viewer.edits_sent()
            && split.enhancements != viewer.enhancements
        {
            Task::batch([
                task,
                split
                    .set_enhancements(viewer.enhancements.clone())
                    .map(Message::SplitViewer),
            ])
        } else {
            task
        };
        if figures_changed {
            // Undo is the latest word about the pictures, not a choice before it.
            self.next_sharpening = None;
        }
        if figures_changed
            && matches!(
                self.shell.notice.as_deref(),
                Some(sharpen::SHARPENED_NOTICE | sharpen::RESTORED_NOTICE)
            )
        {
            self.shell.notice = None;
        }
        let cleared = was_searching && viewer.search.query.trim().is_empty();
        // Every tool change passes here, so the Hand that Add Note replaces is
        // remembered once and forgotten as soon as another tool is in use.
        if viewer.edit.tool != super::super::markup::Tool::Note {
            self.note_return_pointer = None;
        } else if tool_before != super::super::markup::Tool::Note {
            use super::super::viewer::ReadingPointer;
            self.note_return_pointer = matches!(
                pointer_before,
                ReadingPointer::Hand | ReadingPointer::KeyHand
            )
            .then_some(pointer_before);
        }
        if self.sidebar_place == SidebarPlace::AwaitingResize
            && viewer.view.width != view_before.width
        {
            self.sidebar_place = SidebarPlace::Dirty;
        }
        let mut focus = Vec::new();
        if (!text_before || (box_press && viewer.dragged_handle().is_some()))
            && viewer.edit.text.is_some()
        {
            focus.push(operation::focus(self.text_editor_id.clone()));
        }
        let field_after = viewer.edit.field.as_ref().map(|field| field.field.id);
        if field_after.is_some() && field_after != field_before {
            focus.push(operation::focus(self.field_input_id.clone()));
            focus.push(operation::select_all(self.field_input_id.clone()));
        }
        if !focus.is_empty() {
            self.search_focused = false;
        }
        let task = Task::batch(std::iter::once(task).chain(focus));
        let had_selection = !viewer.selected_pages.is_empty();
        // Moving elsewhere in the document leaves the chosen pages behind.
        if viewer.current != page_before && !viewer.selected_pages.contains(&viewer.current) {
            viewer.clear_page_selection();
        }
        if had_selection && viewer.selected_pages.is_empty() {
            viewer.selection_cleared();
        }
        let requests = viewer.take_requests();
        // Page edits decide separately whether to follow their landing page.
        let follow = if viewer.current == page_before
            || requests
                .iter()
                .any(|request| matches!(request, Request::PagesChanged { .. }))
        {
            Task::none()
        } else {
            self.follow_thumbnail()
        };
        let performed: Vec<Task<Message>> = requests
            .into_iter()
            .map(|request| self.perform_request_with_page(request, changed_page))
            .collect();
        if in_file && self.save_generation > self.saved_generation {
            self.acknowledge_save(self.saved_generation + 1, self.edits_covered_by_save);
        }
        let next_insert = self.after_viewer_update(inserted);
        let results = if open_results
            && self
                .viewer()
                .is_some_and(|v| !v.search.query.trim().is_empty())
        {
            self.handle(Message::ShowSidebar(Some(Sidebar::Search)))
        } else if cleared {
            self.close_results()
        } else {
            self.follow_results(false)
        };
        Task::batch(
            std::iter::once(task)
                .chain(performed)
                .chain([follow, next_insert, results]),
        )
    }

    pub(super) fn thumbnail_width(&self) -> f32 {
        (self.sidebar_width.value - THUMBNAIL_INSET).max(1.0)
    }

    /// Scrolls the thumbnail list so the current page's thumbnail is in view.
    pub(super) fn follow_thumbnail(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some()
            || self.thumb_drag_y.is_some()
            || self.thumbnail_drag.is_some()
        {
            return Task::none();
        }
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let heights = viewer
            .info
            .page_sizes
            .iter()
            .map(|size| thumbnail_height(size, self.thumbnail_width()) + THUMBNAIL_SPACING);
        let top: f32 = heights.clone().take(viewer.current).sum();
        let height = heights.clone().nth(viewer.current).unwrap_or(0.0);
        let (offset, visible) = self.thumbnails_view;
        if visible <= 0.0 || (top >= offset && top + height <= offset + visible) {
            return Task::none();
        }
        let target = (top - (visible - height) / 2.0).max(0.0);
        self.thumbnails_view.0 = target;
        operation::scroll_to(
            self.thumbnails_id.clone(),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    pub(super) fn perform_request(&mut self, request: Request) -> Task<Message> {
        self.perform_request_with_page(request, None)
    }

    fn perform_request_with_page(
        &mut self,
        request: Request,
        changed_page: Option<usize>,
    ) -> Task<Message> {
        match request {
            Request::ScrollTo { x, y } => operation::scroll_to(
                self.canvas_id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(x),
                    y: Some(y),
                },
            ),
            Request::MarkupSettingChanged(setting) => {
                // Close can arrive before a queued task, so adopt it now.
                setting.apply(&mut self.markup_tools);
                Task::none()
            }
            Request::OpenUri(uri) => Task::perform(portal::open_uri(uri), Message::OpenUriFinished),
            Request::Changed => {
                let notes = self.notes_after_edit(changed_page);
                if self.image_mode {
                    self.save_generation += 1;
                    return notes;
                }
                let notes = Task::batch([notes, self.recount_redactions()]);
                let split_sync = self.sync_split_viewer();
                self.save_generation += 1;
                Task::batch([notes, split_sync, autosave_after_idle(self.save_generation)])
            }
            Request::Notice(notice) => {
                self.notice = Some(notice);
                Task::none()
            }
            Request::HalfRedacted => {
                self.show_half_redacted();
                Task::none()
            }
            Request::RedactionsApplied(count) if self.image_mode => {
                self.notice = Some(crate::fl!("pages-redactions-applied", count = count));
                Task::none()
            }
            Request::RedactionsApplied(count) => {
                // Only a completed removal makes the old versions unsafe.
                // Never let the new save put the original back among them.
                self.original_kept = true;
                let warning = self.forget_versions();
                if let Some(warning) = warning {
                    self.pending_redaction_notice = None;
                    self.notice = Some(warning);
                } else if !self.save_failed && !self.discarded && !self.rename_in_progress() {
                    self.pending_redaction_notice = Some((
                        self.save_generation,
                        crate::fl!("pages-redactions-applied", count = count),
                    ));
                }
                if self.discarded {
                    return Task::none();
                }
                self.write(self.save_generation, false)
            }
            Request::DragOut(out) => self.drag_out(out),
            Request::PagesChanged {
                reindex,
                follow_thumbnail,
                reload_outline,
            } => {
                self.end_outdated_drag();
                let mut titles = Task::none();
                if let Some((entry, new_of)) = reindex {
                    self.latest_note_color = std::mem::take(&mut self.latest_note_color)
                        .into_iter()
                        .filter_map(|((page, id), pick)| Some(((*new_of.get(&page)?, id), pick)))
                        .collect();
                    self.reorder_bookmarks(entry, &new_of);
                    if entry.is_some() {
                        titles = self.ask_waiting_titles();
                    }
                    self.renumber_notes(&new_of);
                    self.renumber_exports(&new_of);
                }
                for (_, reread) in self.latest_note_color.values_mut() {
                    *reread = true;
                }
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let outline = if reload_outline {
                    let viewer_generation = self.viewer_generation;
                    let epoch = viewer.page_map();
                    Task::perform(viewer.handle.outline(), move |result| {
                        Message::OutlineLoaded(
                            viewer_generation,
                            epoch,
                            flatten(result).unwrap_or_default(),
                        )
                    })
                } else {
                    Task::none()
                };
                let (offset, height) = self.thumbnails_view;
                let split_sync = self.sync_split_viewer();
                Task::batch([
                    outline,
                    titles,
                    split_sync,
                    self.thumbnails_for(offset, height),
                    if follow_thumbnail {
                        self.follow_thumbnail()
                    } else {
                        Task::none()
                    },
                ])
            }
        }
    }
}
