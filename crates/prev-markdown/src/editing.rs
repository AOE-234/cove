//! Edit, preview and save the current buffer, navigate anchors and render rich content.
use super::*;

impl MarkdownWindow {
    /// Limit keyboard navigation to the save question in this document.
    pub fn edit_sheet_id(&self) -> Option<&Id> {
        (self.edit.show_theirs != edit::ShowTheirs::No
            || self.edit.conflict_sheet
            || self.edit.pending_leave.is_some()
            || self.edit.revert.is_some())
        .then_some(&self.edit.sheet_id)
    }

    /// A conflict can cover a pending close. Dismiss only the front question.
    pub fn cancel_edit_sheet(&self) -> Message {
        if self.edit.show_theirs != edit::ShowTheirs::No || self.edit.conflict_sheet {
            Message::DismissConflict
        } else if self.edit.revert.is_some() {
            Message::Revert(revert::RevertMessage::Cancel)
        } else {
            Message::LeaveDecision(LeaveChoice::Cancel)
        }
    }

    pub fn is_editing(&self) -> bool {
        self.edit.active
    }

    /// Whether the keyboard is in a field of the window's own, not the note.
    pub fn typing_in_own_field(&self) -> bool {
        self.chrome.search_focused
            || self.chrome.name.is_some()
            || (self.chrome.font_draft.is_some() && self.typing_in_panel.get())
    }

    pub fn undo_state(&self) -> prev_chrome::undo::UndoState {
        use prev_chrome::undo::{Label, UndoState};
        if !self.edit.active || self.edit_sheet_id().is_some() || self.file_edits.another_writer() {
            return UndoState::default();
        }
        UndoState {
            undo: self.edit.next_step(false).map(Label::Step),
            redo: self.edit.next_step(true).map(Label::Step),
        }
    }

    pub fn reset_quit_discard(&mut self) {
        self.edit.discarded_for_close = false;
    }

    /// Whether the document can close now. If not, the Save sheet asks.
    pub fn request_close(&mut self) -> bool {
        if !self.has_unsaved_edits() || self.saving_to_revert() {
            return true;
        }
        self.dismiss_sheets();
        self.edit.revert = None;
        self.edit.pending_leave = Some(edit::PendingLeave::Close);
        false
    }

    /// Whether Markdown is showing for the formatting bar to work on.
    pub fn formatting(&self) -> bool {
        (self.search_source() || self.edit.places()) && self.edit_sheet_id().is_none()
    }

    /// Like a menu shortcut, an editor event queued before a question appeared
    /// can arrive after it, and then changes nothing.
    pub(super) fn update_editing(&mut self, message: Message) -> Task<Message> {
        match message {
            // Not read, or not yet: there is no text to edit.
            Message::ToggleEdit if !self.edit.active && self.edit.disk_identity.is_none() => {
                Task::none()
            }
            Message::ToggleEdit => {
                self.edit.typing = None;
                self.edit.more = false;
                self.chrome.context = None;
                if self.edit.active {
                    return self.switch_pane(|window| {
                        window.edit.active = false;
                        window.release_if_clean();
                    });
                }
                if !self.take_edit_access() {
                    return Task::none();
                }
                self.release_if_clean();
                self.edit.editor_mut();
                self.laser.deactivate();
                self.chrome.pan_mode = false;
                let shown = self.switch_pane(|window| window.edit.active = true);
                Task::batch([self.focus_editor(), shown])
            }
            Message::SetEditPane(pane) => {
                self.edit.more = false;
                let shown = self.switch_pane(|window| window.edit.pane = pane);
                if pane == edit::EditPane::Preview {
                    shown
                } else {
                    Task::batch([self.focus_editor(), shown])
                }
            }
            Message::EditAction(_) if self.edit_sheet_id().is_some() => Task::none(),
            Message::EditAction(action) => {
                if action.is_edit() && !self.take_edit_access() {
                    return Task::none();
                }
                self.edit.placing = None;
                // Copy takes what was selected last.
                if !matches!(action, iced::widget::text_editor::Action::Scroll { .. }) {
                    self.chrome.selection = None;
                }
                if self.edit.perform(action) {
                    self.rewritten()
                } else {
                    Task::none()
                }
            }
            Message::PageClicked(click) => self.page_clicked(click),
            Message::PassageAction(action) => self.passage_action(action),
            Message::PassageShown(shown, click) => self.passage_shown(shown, click),
            Message::EndPassage => self.end_passage(),
            Message::EditorPlaced(mark) => self.editor_placed(mark),
            Message::PagePlaced(geometry, mark) => self.page_placed(geometry, mark),
            Message::PageStands(mark) => {
                self.page_stands(mark);
                Task::none()
            }
            Message::FormatMenu(open) => {
                self.edit.more = open && self.formatting();
                Task::none()
            }
            Message::Format(format) => {
                if matches!(format, Format::Link | Format::Divider) {
                    self.edit.more = false;
                }
                if !self.formatting() || !self.take_edit_access() {
                    return Task::none();
                }
                let selection = self.edit.selected();
                if let Some((text, selection)) = format::apply(self.edit.text(), selection, format)
                {
                    self.edit.rewrite(text, selection, "formatting");
                }
                Task::batch([self.rewritten(), self.focus_editor()])
            }
            Message::ToggleTask { index, done } => {
                if !self.edit.active
                    || self.edit_sheet_id().is_some()
                    || (self.edit.passage.is_none() && self.source != *self.edit.text())
                    || !self.take_edit_access()
                {
                    return Task::none();
                }
                // The box was pressed on the page as it shows.
                let ticked = format::tick(&self.source, index, done);
                let text = ticked.and_then(|text| self.with_passage(text));
                let closed = self.end_passage();
                if let Some(text) = text {
                    self.edit.rewrite(text, self.edit.selected(), "checkbox");
                }
                Task::batch([closed, self.rewritten()])
            }
            _ => unreachable!(),
        }
    }

    fn focus_editor(&self) -> Task<Message> {
        let passage = self.edit.passage.as_ref().map(|passage| &passage.id);
        operation::focus(passage.unwrap_or(&self.edit.editor_id).clone())
    }

    /// Draws the edited words on the page, with the same passage at its top.
    pub(super) fn keep_passage(&mut self) -> Task<Message> {
        let anchor = self.geometry.anchor();
        let old = anchor.block.and_then(|(index, _)| self.item_key(index));
        let drawn = self.sync_preview_from_buffer();
        if !self.query.trim().is_empty() {
            return drawn;
        }
        let anchor = anchor.after_reload(old.as_deref(), |i| self.item_key(i));
        Task::batch([drawn, self.restore(anchor)])
    }

    /// Brings Find, the other tabs and the page up to date with an edit.
    pub(super) fn rewritten(&mut self) -> Task<Message> {
        if self.pending_picture.take().is_some() {
            self.notice = Some("The text changed. Export again to include your edits.".into());
        }
        if self.search_source() {
            let _ = self.refresh_find(false);
        }
        self.release_if_clean();
        match self.edit_pane(self.edit.pane_width.get()).0 {
            edit::EditPane::Source => Task::none(),
            edit::EditPane::Split if self.edit.preview_pending => Task::none(),
            edit::EditPane::Split if self.edit.refresh_at_once() => self.sync_preview_from_buffer(),
            edit::EditPane::Split => {
                self.edit.preview_pending = true;
                Task::perform(crate::bg::delay(edit::TYPING_PAUSE), |()| {
                    Message::PreviewDue
                })
            }
            // The page takes it in when the passage is closed.
            edit::EditPane::Preview if self.edit.passage.is_some() => self.show_passage(None),
            edit::EditPane::Preview => {
                Task::batch([self.sync_preview_from_buffer(), self.refresh_find(false)])
            }
        }
    }

    pub(super) fn preview_due(&mut self) -> Task<Message> {
        self.edit.preview_pending = false;
        if self.edit.active && self.edit_pane(self.edit.pane_width.get()).0 == edit::EditPane::Split
        {
            self.sync_preview_from_buffer()
        } else {
            Task::none()
        }
    }

    pub(crate) fn pointed_layout(&self) -> (u8, bool) {
        self.peer_zoom
            .get()
            .map_or((self.font_size, self.full_width), |peer| {
                (
                    peer.text_size.unwrap_or(self.font_size),
                    peer.selected == Some(Action::FitWidth),
                )
            })
    }

    pub(super) fn sync_preview_from_buffer(&mut self) -> Task<Message> {
        if Arc::ptr_eq(&self.source, self.edit.text()) {
            return Task::none();
        }
        let started = Instant::now();
        self.source = Arc::clone(self.edit.text());
        self.content_revision += 1;
        self.set_items(&Arc::clone(&self.source));
        let seated = self.seat_passage();
        self.counts = (
            self.source.split_whitespace().count(),
            self.source.lines().count(),
        );
        let mut urls = Vec::new();
        image_urls(&self.items, &mut urls);
        let wanted: std::collections::HashSet<_> = urls.iter().collect();
        self.images.retain(|k, _| wanted.contains(k));
        self.images_requested.retain(|k| wanted.contains(k));
        let drawn = Task::batch([seated, self.request_images(urls), self.request_all_rich()]);
        self.edit.refreshed = Some((Instant::now(), started.elapsed()));
        drawn
    }

    pub(super) fn report_save_failure(&mut self, error: String, offer_copy: bool) -> Task<Message> {
        self.edit.saving = false;
        self.edit.revert = None;
        self.edit.finish_leave_after_save = false;
        self.edit.last_save_failed = true;
        self.edit.conflict_sheet = offer_copy;
        if offer_copy {
            self.edit.external_change = false;
        }
        self.edit.save_failed_notice = Some(error.clone());
        self.notice = Some(error);
        Task::none()
    }

    pub(super) fn start_save(&mut self) -> Task<Message> {
        if self.edit.saving || !self.take_edit_access() {
            return Task::none();
        }
        let text = Arc::clone(self.edit.text());
        let path = self.path.clone();
        let (begun, load) = (path.clone(), self.edit.load);
        let identity = self.edit.disk_identity.clone();
        let expected_saved = self.edit.saved_text.clone();
        let keep = !self.edit.kept;
        self.edit.typing = None;
        self.edit.saving = true;
        self.edit.last_save_failed = false;
        self.edit.conflict_sheet = false;
        self.edit.show_theirs = edit::ShowTheirs::No;
        Task::perform(
            crate::bg::spawn(move || {
                revert::save_keeping(&path, &text, None, identity.as_ref(), &expected_saved, keep)
            }),
            move |res| {
                let outcome = res
                    .unwrap_or_else(|_| edit::SaveOutcome::Failed("Save interrupted".to_owned()));
                Message::SaveFinished(outcome.begun_in(begun.clone(), load))
            },
        )
    }

    pub(super) fn heading_index(&self, fragment: &str) -> Option<usize> {
        let wanted = edit::slugify_heading(fragment);
        if wanted.is_empty() {
            return None;
        }
        self.headings()
            .find(|(_, _, title)| edit::slugify_heading(title) == wanted)
            .map(|(idx, _, _)| idx)
    }

    pub(super) fn jump_to_anchor(&mut self, fragment: &str) -> Task<Message> {
        if let Some(idx) = self.heading_index(fragment) {
            self.update(Message::JumpTo(idx))
        } else {
            Task::none()
        }
    }

    pub fn pan_mode(&self) -> bool {
        self.chrome.pan_mode
    }

    pub(super) fn zoom_step(&self, higher: bool) -> (Option<Message>, String) {
        let peer = self.peer_zoom.get();
        let (message, action, name) = if higher {
            (
                Message::ZoomIn,
                Action::ZoomIn,
                crate::fl!("reading-larger-text"),
            )
        } else {
            (
                Message::ZoomOut,
                Action::ZoomOut,
                crate::fl!("reading-smaller-text"),
            )
        };
        let size = peer.map_or(Some(self.font_size), |p| p.text_size);
        let enabled = size.is_none_or(|v| step_size(v, higher) != v);
        let tip = if size.is_some() {
            chrome_style::zoom_hint(name, action)
        } else {
            chrome_style::zoom_tip(action)
        };
        (enabled.then_some(message), tip)
    }

    pub(super) fn zoom(&self) -> f32 {
        f32::from(self.font_size) / f32::from(NORMAL_SIZE)
    }

    /// Gives the size typed to the note its box was opened for.
    pub(super) fn commit_text_size(&mut self) -> Task<Message> {
        let Some(shown) = self.chrome.font_beside.take() else {
            return self.set_font(self.chrome.valid_size(self.font_size));
        };
        let size = self.chrome.valid_size(shown);
        self.chrome.font_draft = None;
        self.size_beside = (size != shown).then_some(size);
        Task::none()
    }

    pub fn take_size_beside(&mut self) -> Option<u8> {
        self.size_beside.take()
    }

    pub(super) fn set_font(&mut self, size: u8) -> Task<Message> {
        self.chrome.font_draft = None;
        self.chrome.font_beside = None;
        if self.font_size == size {
            return Task::none();
        }
        if self.reading.locks.zoom {
            return self.update(Message::Reading(
                crate::ui::reading::controls::Control::ZoomBlocked,
            ));
        }
        let anchor = self.geometry.anchor();
        if self.pending_picture.take().is_some() {
            self.notice =
                Some("The text size changed. Export again to include the new size.".into());
        }
        self.font_size = size;
        let rich_task = self.request_all_rich();
        let restore = self.restore(anchor);
        Task::batch([rich_task, restore])
    }

    fn current_dark(&self) -> bool {
        // Night and Hearth both scope a dark theme to the reading panes.
        // Reflow can request new diagrams without changing the page sensor.
        self.paper != PaperMode::Original
            || self
                .theme
                .borrow()
                .as_ref()
                .is_some_and(|theme| ui::Scheme::of(theme).dark)
    }

    pub(super) fn request_all_rich(&mut self) -> Task<Message> {
        self.request_rich_for(self.current_dark())
    }

    pub(super) fn request_rich_for(&mut self, dark: bool) -> Task<Message> {
        let mut keys = Vec::new();
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        let wanted: std::collections::HashSet<_> = keys.iter().collect();
        // Keep one earlier size while the replacement equation is drawing.
        let missing_math: std::collections::HashSet<_> = keys
            .iter()
            .filter(|key| key.kind == rich::RichKind::Math && !self.rich.contains_key(*key))
            .map(|key| key.source.as_str())
            .collect();
        self.rich.retain(|key, output| {
            wanted.contains(key)
                || key.kind == rich::RichKind::Math
                    && key.dark == dark
                    && matches!(output, rich::RichOutput::Ready { .. })
                    && missing_math.contains(key.source.as_str())
        });
        let mut requested = std::collections::HashSet::new();
        let pending: Vec<_> = keys
            .into_iter()
            .filter(|key| !self.rich.contains_key(key) && requested.insert(key.clone()))
            .collect();
        if requested == self.rich_requested {
            return Task::none();
        }
        self.rich_requested = requested;
        self.rich_batch = Arc::new(());
        if pending.is_empty() {
            return Task::none();
        }
        let batch = Arc::downgrade(&self.rich_batch);
        let ended = Message::RichEnded(batch.clone());
        let (sender, receiver) = mpsc::unbounded();
        let _ = std::thread::Builder::new()
            .name("prev-markdown-rich".into())
            // As much as `bg::spawn` gives the same work for an export.
            .stack_size(16 << 20)
            .spawn(move || {
                for key in pending {
                    if batch.strong_count() == 0 {
                        break;
                    }
                    let output = rich::render_rich(&key);
                    if sender.unbounded_send((key, output)).is_err() {
                        break;
                    }
                }
            });
        let generation = self.edit.load;
        Task::run(receiver, move |(key, output)| {
            Message::RichReady(generation, key, output)
        })
        .chain(Task::done(ended))
    }

    /// The thread is done with its pictures. What still waits for one after
    /// that would wait for ever.
    pub(super) fn rich_ended(&mut self, batch: &std::sync::Weak<()>) {
        if std::sync::Weak::ptr_eq(batch, &Arc::downgrade(&self.rich_batch)) {
            for key in self.rich_requested.drain() {
                self.rich
                    .insert(key, rich::RichOutput::Failed(rich::NOT_DRAWN.to_owned()));
            }
        }
    }

    pub(super) fn missing_rich(&self, dark: bool) -> std::collections::HashSet<rich::RichKey> {
        let mut keys = Vec::new();
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        keys.into_iter()
            .filter(|key| !self.rich.contains_key(key))
            .collect()
    }

    // Synchronous callers (including an offscreen renderer without an
    // event loop) still need a complete output even on the first frame.
    pub(super) fn missing_rich_sync(&self, dark: bool) -> HashMap<rich::RichKey, rich::RichOutput> {
        rich::render_all(self.missing_rich(dark))
    }
}
