use super::*;

impl ImageWindow {
    /// Gives back tile memory over its share in each image's Markup.
    pub fn fit_tile_memory(&mut self) {
        for item in &mut self.items {
            if let Some(markup) = item.markup.as_mut() {
                markup.window.fit_tile_memory();
            }
        }
    }

    /// Whether prev's own decode of the photo shown is in.
    pub(in super::super) fn decoded(&self) -> bool {
        self.item_decoded(self.current)
    }

    pub(in super::super) fn item_decoded(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| matches!(item.state, ItemState::Loaded(_)))
    }

    pub(super) fn item_shown(&self, index: usize) -> Option<&Shown> {
        match &self.items.get(index)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub(in super::super) fn item_is_early_preview(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.early.is_some() && !matches!(item.state, ItemState::Loaded(_)))
    }

    pub(in super::super) fn item_is_svg(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| matches!(item.source, Source::Svg))
    }

    pub(in super::super) fn item_is_marked(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.markup.is_some() || item.markup_starting)
    }

    /// Whether the photo at `index` can be edited: decoded, editable raster
    /// format, not waiting behind a rename or restore.
    pub(in super::super) fn item_editable(&self, index: usize) -> bool {
        if self.chrome.rename_target.is_some() {
            return false;
        }
        !self.item_is_early_preview(index)
            && self.restoring.is_none_or(|(i, _)| i != index)
            && self.item_shown(index).is_some_and(Shown::is_editable)
    }

    pub(in super::super) fn has_unsaved_pixel_edits(&self) -> bool {
        self.unsaved_rendering().next().is_some() || !self.pending_edits.is_empty()
    }

    /// Whether the image shown can be edited: not an SVG drawing or an
    /// animation.
    pub(super) fn editable(&self) -> bool {
        self.item_editable(self.current)
    }

    /// Whether the current photo can be edited right now (full decode loaded,
    /// editable raster format, and not waiting behind an early preview).
    pub fn can_edit_current(&self) -> bool {
        !self.is_early_preview() && self.editable()
    }

    pub fn can_mark_up(&self) -> bool {
        self.can_edit_current()
            || (self.is_svg()
                && self.decoded()
                && self.chrome.rename_target.is_none()
                && self.restoring.is_none())
    }

    /// Where a zoomed photo is scrolled to, for its tab to be shown at the
    /// same place in another window; a fitted photo has none.
    pub fn scroll_place(&self) -> Option<(f32, f32)> {
        (self.fit != Fit::Fit).then_some((self.view.0, self.view.1))
    }

    /// Scrolls back to `(x, y)`, once the photo is in another window.
    pub fn return_to(&self, x: f32, y: f32) -> Task<Message> {
        operation::scroll_to(
            self.canvas_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(x),
                y: Some(y),
            },
        )
    }

    pub fn overflow_shown(&self) -> bool {
        self.overflow
    }

    pub fn dismiss_overflow(&mut self) {
        let _ = self.update(Message::CloseOverflow);
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
    }

    pub fn is_current_svg(&self) -> bool {
        self.is_svg()
    }

    pub fn has_multiple(&self) -> bool {
        self.order.len() > 1
    }

    /// Whether the photo at `index` is fully decoded, has no pending, unsaved,
    /// or unexported pixel, markup, or metadata edits, and still matches the
    /// exact on-disk file identity recorded when Cove decoded it.
    pub(in super::super) fn item_matches_clean_disk_file(&self, index: usize) -> bool {
        !self.item_is_marked(index)
            && !self.turned_svg(index)
            && self.item_clean_under_markup(index)
    }

    /// As [`Self::item_matches_clean_disk_file`], leaving out any markup
    /// over the photo: the photo file itself is as Cove read it.
    pub(super) fn item_clean_under_markup(&self, index: usize) -> bool {
        let Some(item) = self.items.get(index) else {
            return false;
        };
        if !self.item_decoded(index) || self.item_changing(index) {
            return false;
        }
        // Any edit not saved back into `item.path` — even an unwritable format
        // (e.g. GIF) already exported to a separate file — means the pixels on
        // screen no longer match `item.path` on disk.
        if let ItemState::Loaded(shown) = &item.state
            && let Some(editor) = shown.editor.as_ref()
            && !editor.is_saved()
        {
            return false;
        }
        item.known_revision
            .as_ref()
            .is_some_and(|rev| rev.matches(&item.path))
    }

    /// Whether the photo at `index` has markup drawn on it that is not
    /// exported, which moving it to the Trash would lose (Mark up
    /// merely open, with nothing drawn, is not).
    pub(in super::super) fn item_has_drawn_markup(&self, index: usize) -> bool {
        self.items
            .get(index)
            .and_then(|item| item.markup.as_ref())
            .is_some_and(Markup::unexported)
    }

    /// The photo Move to Trash would move now: the one shown.
    pub fn trash_target(&self) -> Option<PathBuf> {
        let index = self.current;
        if self.order.is_empty() || !self.order.contains(&index) {
            return None;
        }
        self.items
            .get(index)
            .filter(|item| !item.awaiting_restore)
            .map(|item| item.path.clone())
    }

    /// Says why the photo shown can't go to the Trash as it is, before Cove
    /// asks: true when it can't. Its markup is exported to a
    /// copy or discarded, which only the person can choose.
    pub fn explain_trash_refusal(&mut self) -> bool {
        let refusal = self.edits_before_trash(self.current);
        let refused = refusal.is_some();
        if refused {
            self.notice = refusal;
        }
        refused
    }

    /// Edits here, on their way or in another tab that the photo must not
    /// leave behind.
    fn edits_before_trash(&self, index: usize) -> Option<String> {
        if self.item_has_drawn_markup(index) {
            return Some(MARKUP_BEFORE_TRASH.into());
        }
        if self.arrives_at(index) {
            return Some(crate::fl!("image-mark-arriving"));
        }
        let another_tab = self.shared_files.get(&index);
        another_tab
            .is_some_and(|file| file.another_writer())
            .then(|| siblings::EDITED_IN_ANOTHER_TAB.into())
    }

    pub(super) fn trash_current(&mut self) -> Task<Message> {
        let index = self.current;
        if self.order.is_empty()
            || index >= self.items.len()
            || self.chrome.name.is_some()
            || self.sheet_open()
            || self.cropping
            || self.is_early_preview()
        {
            return Task::none();
        }
        if let Some(refusal) = self.edits_before_trash(index) {
            self.notice = Some(refusal);
            return Task::none();
        }
        // Markup still being set up: the photo moves once it is ready, or
        // once Mark up is closed.
        if self.items[index].markup_starting {
            return Task::none();
        }
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        if !self.item_decoded(index) {
            self.notice =
                Some("Wait for this photo to finish loading before moving it to Trash.".into());
            return Task::none();
        }
        // Mark up open with nothing drawn, or with everything exported, loses
        // nothing: the photo itself is what counts.
        if !self.item_clean_under_markup(index) {
            let changed_on_disk = self.items[index]
                .known_revision
                .as_ref()
                .is_none_or(|rev| rev.on_disk(&self.items[index].path) == OnDisk::Changed);
            self.notice = Some(if changed_on_disk {
                "This file changed on disk, so Cove did not move it to Trash.".into()
            } else {
                "Finish saving or exporting edits before moving this photo to Trash.".into()
            });
            return Task::none();
        }
        let path = self.items[index].path.clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("photo")
            .to_owned();
        let expected = self.items[index]
            .known_revision
            .as_ref()
            .and_then(editor::Revision::snapshot);
        let trashed_url = match trash_file(&path, expected.as_ref()) {
            Ok(url) => url,
            Err(error) => {
                self.notice = Some(format!("Couldn’t move “{name}” to the Trash: {error}"));
                return Task::none();
            }
        };
        #[cfg(test)]
        {
            self.last_trashed_path = trashed_url;
        }
        #[cfg(not(test))]
        let _ = trashed_url;
        let pos = self.order.iter().position(|&i| i == index).unwrap_or(0);
        self.order.retain(|&i| i != index);
        // Gone from the window, so it no longer claims the file: put back
        // from the Trash, the file opens afresh (`opened_paths`).
        self.items[index].visited = false;
        self.items[index].state = ItemState::Waiting;
        self.items[index].thumbnail = None;
        self.items[index].fitted = None;
        self.items[index].markup = None;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        self.overflow = false;
        self.inspector = None;
        self.selection = None;
        self.selecting = false;
        self.last_shown = None;
        if self.order.is_empty() {
            self.closing = true;
            return Task::none();
        }
        let next = self.order[pos.min(self.order.len() - 1)];
        let task = self.select(next);
        self.notice = Some(format!("Moved “{name}” to the Trash"));
        task
    }

    pub fn can_save_current(&self) -> bool {
        (self.edited() && self.can_mark_up())
            || self.has_unsaved_pixel_edits()
            || self.has_unsaved_metadata()
    }

    pub fn undo_state(&self) -> prev_chrome::undo::UndoState {
        use prev_chrome::undo::UndoState;
        if let Some(markup) = self.markup() {
            return markup.window.undo_state();
        }
        if self.can_edit_without_markup()
            && !self
                .shared_files
                .get(&self.current)
                .is_some_and(|file| file.another_writer())
            && let Some(editor) = self.shown().and_then(|s| s.editor.as_ref())
        {
            let n = editor.stack.operations().len();
            return UndoState {
                undo: editor.labels.get(n.wrapping_sub(1)).copied(),
                redo: editor.labels.get(n).copied(),
            };
        }
        UndoState::default()
    }

    pub fn is_current_ready(&self) -> bool {
        self.shown().is_some() || self.is_early_preview()
    }

    /// Still decoding the photo, with nothing of it to show yet.
    pub fn opening(&self) -> bool {
        self.items
            .get(self.current)
            .is_some_and(|item| matches!(item.state, ItemState::Waiting | ItemState::Loading))
            && !self.is_early_preview()
    }

    /// Only turns and flips can wait for full pixels. Their target and
    /// operation are independent of the current selection and view.
    pub(super) fn can_queue_turn(&self, index: usize) -> bool {
        if self.chrome.rename_target.is_some() {
            return false;
        }
        let item = &self.items[index];
        matches!(item.state, ItemState::Waiting | ItemState::Loading)
            && !item.awaiting_restore
            && !item.reloading_after_revert
            && !self.item_is_svg(index)
            && !self.item_is_marked(index)
            && self.restoring.is_none_or(|(i, _)| i != index)
            && item.visited
    }

    pub fn can_rotate(&self) -> bool {
        self.can_rotate_or_flip() || (self.is_svg() && self.can_mark_up() && !self.marked())
    }

    pub(super) fn turned_svg(&self, index: usize) -> bool {
        self.item_shown(index)
            .is_some_and(|s| s.image.svg.is_some() && s.pending_turns != 0)
    }

    pub fn can_rotate_or_flip(&self) -> bool {
        self.can_edit_without_markup() || self.can_queue_turn(self.current)
    }

    pub fn can_edit_without_markup(&self) -> bool {
        self.can_edit_current() && !self.marked()
    }

    pub fn blocks_shortcut_input(&self) -> bool {
        self.chrome.search.focused
            || self.blocks_title_bar_drag()
            || self.cropping
            || matches!(self.panel, Some(Panel::Inspector | Panel::AdjustSize))
            || self
                .markup()
                .is_some_and(|m| m.window.blocks_shortcut_input())
    }

    pub fn hand_active(&self) -> bool {
        self.markup()
            .map_or(self.chrome.hand && !self.selecting, |m| {
                m.window.viewer().is_some_and(|v| v.hand_active())
            })
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if self.sheet_open() {
            if action != Action::Escape {
                return (!action.is_window_action()).then(Task::none);
            }
            if let Some(closed) = self.escape_sheet() {
                return Some(closed);
            }
        }
        if let Action::Tool(tool) = action {
            if !tool.photo() {
                return None;
            }
            let index = self.current;
            if !self.marked() {
                let opening = self.toggle_markup();
                if self.items[index].markup_starting {
                    self.items[index].on_open = Some(dnd::OnOpen::Tool(action));
                }
                return Some(opening);
            }
            if markup::preparing(&self.items[index]) {
                self.items[index].on_open = Some(dnd::OnOpen::Tool(action));
                return Some(Task::none());
            }
        }
        if matches!(action, Action::Undo | Action::Redo) {
            return Some(self.update(if action == Action::Redo {
                Message::Redo
            } else {
                Message::Undo
            }));
        }
        match action {
            Action::Find => return Some(self.update(Message::FocusSearch)),
            Action::FindNext | Action::FindPrevious => {
                return Some(self.update(Message::StepMatch {
                    previous: action == Action::FindPrevious,
                }));
            }
            Action::Escape
                if (self.chrome.search.field.is_some() || !self.chrome.search.query.is_empty())
                    && !self.modal_blocks_key()
                    && (self.chrome.search.focused || !self.tool_or_panel_open()) =>
            {
                return Some(self.dismiss_search());
            }
            _ => {}
        }
        if action == Action::ShowMarkup {
            return Some(self.update(Message::ToggleMarkup));
        }
        // File commands act on the image with its marks, never the temporary PDF.
        if action == Action::Save {
            return Some(self.update(Message::Save));
        }
        if action == Action::RevertTo {
            return Some(self.update(Message::RevertTo));
        }
        if action == Action::Print {
            return Some(self.print());
        }
        if action == Action::Paste {
            if let Some(files) = crate::paste::copied_files() {
                return Some(Task::done(Message::PasteFiles(files)));
            }
            if self.markup().is_none_or(|m| m.window.viewer().is_none()) {
                return Some(self.mark_once_open(dnd::Waiting::Paste));
            }
        }
        if self.marked() && !action.zooms() {
            let index = self.current;
            if let Some(markup) = self.items[index].markup.as_mut()
                && let Some(task) = markup.window.shortcut(action)
            {
                markup.window.take_effects();
                return Some(task.map(markup::wrap(index)));
            }
        }
        let task = match action {
            Action::Pointer(hand) if !self.marked() && !self.cropping => {
                self.laser.deactivate();
                if matches!(
                    self.items[self.current].on_open,
                    Some(dnd::OnOpen::Carry(_))
                ) {
                    self.items[self.current].on_open = None;
                }
                self.chrome.hand = hand;
                self.selecting = false;
                self.selection = None;
                Task::none()
            }
            Action::Copy => self.update(Message::CopyImage),
            Action::Rename => self.update(Message::Named(true)),
            Action::RevealInFinder => self.update(Message::RevealFile),
            Action::Tips => self.update(Message::Tips(true)),
            Action::LinkScrolling if self.split_view_active() => {
                self.update(Message::LinkScrolling)
            }
            Action::ToggleSplitView if !self.marked() => self.update(Message::ToggleSplitView),
            Action::LaserPointer => self.update(Message::Laser(laser::Event::Toggle)),
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize => self.update(Message::ActualSize),
            Action::ZoomToFit => self.update(Message::FitToWindow),
            Action::FitWidth => self.update(Message::FitWidth),
            Action::HideSidebar => self.hide_filmstrip(),
            Action::Thumbnails => self.show_filmstrip(),
            Action::NextPage => self.step_photo(1),
            Action::PreviousPage => self.step_photo(-1),
            Action::FirstPage | Action::LastPage => {
                let end = if action == Action::FirstPage {
                    self.order.first()
                } else {
                    self.order.last()
                };
                // Empty once the last photo has gone to the Trash.
                end.copied()
                    .map_or_else(Task::none, |index| self.select(index))
            }
            Action::RotateLeft => self.update(Message::Edit(Edit::RotateLeft)),
            Action::RotateRight => self.update(Message::Edit(Edit::RotateRight)),
            Action::Crop => self.update(Message::StartCrop),
            // Photos have the same backdrops as SVGs, so the same key.
            Action::CycleBackdrop(reverse) => {
                self.cycle_backdrop(reverse);
                Task::none()
            }
            Action::PixelGrid if self.is_svg() => self.update(Message::TogglePixelGrid),
            Action::CanvasBackdrop(choice) => self.update(Message::Backdrop(choice)),
            Action::ResizeImage if self.can_edit_without_markup() => {
                self.update(Message::TogglePanel(Panel::AdjustSize))
            }
            Action::FlipHorizontal if self.can_rotate_or_flip() => {
                self.update(Message::Edit(Edit::FlipHorizontal))
            }
            Action::FlipVertical if self.can_rotate_or_flip() => {
                self.update(Message::Edit(Edit::FlipVertical))
            }
            Action::AdjustColor => self.update(Message::TogglePanel(Panel::AdjustColor)),
            Action::Sharpen => self.update(Message::OpenSharpen),
            Action::Inspector => self.update(Message::TogglePanel(Panel::Inspector)),
            Action::Export => self.export(),
            Action::Escape => return self.escape_shortcut(),
            _ => return None,
        };
        Some(task)
    }

    /// Closes the sheet drawn in front. The Mac's own save window takes its
    /// Escape itself.
    fn escape_sheet(&mut self) -> Option<Task<Message>> {
        let cancel = if self.close_prompt {
            Message::Close(CloseChoice::Cancel)
        } else if self.unsaved_prompt {
            // As from its button: the app also hears that closing stopped.
            let cancel = Message::Unsaved(pdf_window::UnsavedChoice::Cancel);
            return Some(Task::done(cancel));
        } else if self.pending_export.take().is_some() {
            return Some(Task::none());
        } else if self.export_dialog_open() {
            Message::ExportCancel
        } else if self.reverting() {
            Message::CancelRevert
        } else if self.tips {
            Message::Tips(false)
        } else {
            return None;
        };
        Some(self.update(cancel))
    }

    fn escape_shortcut(&mut self) -> Option<Task<Message>> {
        if self.chrome.name.is_some() {
            return Some(self.update(Message::Named(false)));
        } else if self.reading.split_options {
            self.reading.split_options = false;
        } else if self.laser.options_open {
            return Some(self.update(Message::Laser(laser::Event::CloseOptions)));
        } else if self.laser.active {
            return Some(self.update(Message::Laser(laser::Event::SetActive(false))));
        } else if self.overflow {
            return Some(self.update(Message::CloseOverflow));
        } else if self.chrome.narrow.get() && self.filmstrip_shown() {
            self.chrome.filmstrip_overlay = false;
        } else if self.cropping {
            return Some(self.update(Message::CancelCrop));
        } else if self.selection.is_some() || self.selecting {
            self.selection = None;
            self.selecting = false;
        } else if self.panel.is_some() {
            self.panel = None;
        } else if self.chrome.hand {
            self.chrome.hand = false;
        } else {
            return None;
        }
        Some(Task::none())
    }

    /// Escape leaves these before it clears a search made earlier.
    fn tool_or_panel_open(&self) -> bool {
        self.cropping || self.laser.active || self.laser.options_open || self.panel.is_some()
    }

    /// Whether a sheet asks for an answer first. Every reader of what is
    /// open asks here, so that a new sheet stops them all.
    pub(super) fn sheet_open(&self) -> bool {
        self.close_prompt
            || self.unsaved_prompt
            || self.pending_export.is_some()
            || self.export_dialog_open()
            || self.export_picker_open > 0
            || self.reverting()
            || self.tips
    }

    pub(super) fn modal_blocks_key(&self) -> bool {
        self.sheet_open()
            || self.chrome.name.is_some()
            || self.overflow
            || self.reading.split_options
    }

    /// Arrow keys step through the images; Delete removes selected markup.
    pub fn key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if self.chrome.search.focused || self.sheet_open() {
            return None;
        }
        let index = self.current;
        if let Some(markup) = self.items[index].markup.as_mut()
            && let Some(task) = markup.window.key(key, modifiers)
        {
            return Some(task.map(markup::wrap(index)));
        }
        let plain_command = modifiers.command() && !modifiers.shift() && !modifiers.alt();
        if plain_command
            && matches!(key.as_ref(), Key::Named(Named::Backspace | Named::Delete))
            && !self.modal_blocks_key()
            && !self.cropping
            && self.panel != Some(Panel::Inspector)
        {
            if self.markup_shown() {
                if !self.explain_trash_refusal() {
                    self.notice =
                        Some("Close Mark up first, or choose File > Move to Trash.".into());
                }
                return Some(Task::none());
            }
            return Some(Task::done(Message::AskTrash));
        }
        if modifiers.control() || modifiers.alt() || modifiers.logo() || self.modal_blocks_key() {
            return None;
        }
        match key.as_ref() {
            Key::Named(Named::Enter) if self.cropping => Some(self.update(Message::ApplyCrop)),
            Key::Named(Named::ArrowRight | Named::PageDown) => Some(self.step_photo(1)),
            Key::Named(Named::ArrowLeft | Named::PageUp) => Some(self.step_photo(-1)),
            Key::Named(key @ (Named::ArrowDown | Named::ArrowUp | Named::Space)) => {
                let page = matches!(key, Named::Space);
                let down = if page {
                    !modifiers.shift()
                } else {
                    matches!(key, Named::ArrowDown)
                };
                if self
                    .placement()
                    .is_some_and(|p| p.content.1 > self.view.3 + 1.0)
                {
                    if self.reading.locks.vertical {
                        return Some(Task::none());
                    }
                    let step = if page { self.view.3 * 0.9 } else { 64. };
                    Some(operation::scroll_by(
                        self.canvas_id.clone(),
                        scrollable::AbsoluteOffset {
                            x: 0.0,
                            y: if down { step } else { -step },
                        },
                    ))
                } else if page {
                    Some(Task::none())
                } else {
                    Some(self.step_photo(if down { 1 } else { -1 }))
                }
            }
            Key::Named(Named::Home) if self.order.len() > 1 => Some(self.select(self.order[0])),
            Key::Named(Named::End) if self.order.len() > 1 => {
                Some(self.select(*self.order.last().unwrap()))
            }
            _ => None,
        }
    }
}
