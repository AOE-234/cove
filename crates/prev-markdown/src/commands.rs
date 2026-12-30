//! Find, scroll, keyboard shortcuts and input ownership.
use super::*;

impl MarkdownWindow {
    pub fn results_open(&self) -> bool {
        self.results.open
    }

    pub(super) fn find_scroll_id(&self) -> Id {
        if self.split_active && self.results.reference && !self.edit.active {
            self.split_scroll_id.clone()
        } else {
            self.scroll_id.clone()
        }
    }

    pub(super) fn search_source(&self) -> bool {
        self.edit.active && self.edit.pane != edit::EditPane::Preview
    }

    pub(super) fn match_count(&self) -> usize {
        if self.search_source() {
            self.results.lines.borrow().len()
        } else {
            self.found.get()
        }
    }

    pub(super) fn refresh_find(&mut self, select: bool) -> Task<Message> {
        self.results.generation += 1;
        // Only collapse a selection made by Find. Leave a manual selection alone.
        if self.query.trim().is_empty()
            && self.search_source()
            && let Some(hit) = self
                .current
                .and_then(|i| self.results.lines.get_mut().get(i))
            && self.edit.editor_mut().cursor() == hit.cursor()
        {
            use iced::widget::text_editor::{Action, Motion};
            self.edit.editor_mut().perform(Action::Move(Motion::Right));
        }
        self.results.lines.get_mut().clear();
        self.current = None;
        self.results.beside = None;
        if self.query.trim().is_empty() {
            return Task::none();
        }
        let closed = self.close_passage();
        if self.search_source() {
            self.current =
                self.results
                    .index_source(self.edit.editor_mut(), self.query.trim(), select);
            if !select {
                return closed;
            }
        }
        Task::batch([closed, self.reveal()])
    }

    pub(super) fn follow_results(&mut self, opening: bool) -> Task<Message> {
        let Some(i) = self.current.filter(|_| self.results.open) else {
            return Task::none();
        };
        self.results.list.follow(
            opening,
            (self.results.generation, 0, i, i as f32 * bar::results::ROW),
            0.,
            self.geometry.viewport,
        )
    }

    pub(super) fn choose_result(&mut self, index: usize) -> Task<Message> {
        if index >= self.match_count() {
            return Task::none();
        }
        if self.current != Some(index) {
            self.focused_at = Some(std::time::Instant::now());
        }
        self.current = Some(index);
        let closed = self.close_passage();
        Task::batch([closed, self.reveal()])
    }

    /// Moves to the next or previous match, going round at the ends.
    pub(super) fn step_match(&mut self, step: isize) -> Task<Message> {
        let found = self.match_count();
        if found == 0 {
            return Task::none();
        }
        let current = self.current.unwrap_or(0) as isize;
        self.choose_result((current + step).rem_euclid(found as isize) as usize)
    }

    /// Whether the current match is still drawing its focus in.
    pub fn find_focusing(&self, now: std::time::Instant) -> bool {
        self.current.is_some()
            && self.focused_at.is_some_and(|since| {
                now.saturating_duration_since(since) < bar::find_marks::FOCUS_TIME
            })
            && !crate::ui::motion::reduced()
    }

    /// Scrolls the current match into view, once the document is laid out
    /// with it marked.
    fn reveal(&mut self) -> Task<Message> {
        if self.search_source() {
            if let Some(hit) = self
                .current
                .and_then(|i| self.results.lines.get_mut().get(i))
            {
                self.edit.editor_mut().move_to(hit.cursor());
            }
            let page = self.follow_beside();
            return Task::batch([self.follow_results(false), page]);
        }
        let generation = self.results.generation;
        iced::advanced::widget::operate(find::Reveal::new(self.find_scroll_id(), self.current))
            .map(move |target| Message::Reveal(generation, target))
    }

    /// How far down the page is scrolled, for its tab to be shown at the
    /// same place in another window.
    pub fn scroll_place(&self) -> f32 {
        self.geometry.y
    }

    /// Re-measure and restore the top paragraph after a split changes width.
    pub fn preserve_reading_position(&self) -> Task<Message> {
        self.restore(self.geometry.anchor())
    }

    /// As if the page had been scrolled to `y`; for the app's tests.
    #[doc(hidden)]
    pub fn scrolled_to(&mut self, y: f32) {
        self.geometry.y = y;
    }

    /// Scrolls back to `y`, once the page is in another window.
    pub fn return_to(&self, y: f32) -> Task<Message> {
        self.to_y(y)
    }

    pub fn overflow_shown(&self) -> bool {
        self.overflow
    }

    pub fn dismiss_overflow(&mut self) {
        self.overflow = false;
        self.chrome.context = None;
    }

    pub fn context_open(&self) -> bool {
        self.chrome.context.is_some()
    }

    pub fn tips_open(&self) -> bool {
        self.tips
    }

    /// Whether the search field is showing, and whether it has keyboard focus.
    pub fn search_state(&self) -> (bool, bool) {
        (self.chrome.search, self.chrome.search_focused)
    }

    pub fn set_modifiers(&mut self, modifiers: iced::keyboard::Modifiers) {
        self.chrome.modifiers = modifiers;
    }

    pub fn is_command_panning(&self) -> bool {
        prev_chrome::page_area::pan_command(self.chrome.modifiers)
    }

    pub fn has_selection(&self) -> bool {
        self.chrome.selection.is_some()
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.chrome.selection.as_ref().map(|s| s.text.as_str())
    }

    pub fn has_headings(&self) -> bool {
        self.headings().next().is_some()
    }

    /// Still reading the file, with nothing of it to show yet.
    pub fn opening(&self) -> bool {
        self.edit.disk_identity.is_none() && self.error.is_none()
    }

    /// The whole note as it stands, saved or not.
    pub fn shared_text(&self) -> std::sync::Arc<String> {
        std::sync::Arc::clone(self.edit.text())
    }

    pub fn has_content(&self) -> bool {
        !self.items.is_empty()
            || ((self.edit.active || self.edit.is_dirty())
                && !self.edit.current_text().trim().is_empty())
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if self.edit_sheet_id().is_some() {
            return Some(Task::none());
        }
        if self.reading.locks.zoom && action.zooms() {
            return Some(self.update(Message::Reading(bar::controls::Control::ZoomBlocked)));
        }
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            Action::FitWidth => self.update(Message::ToggleFullWidth),
            // The search so far chosen, so typing replaces it.
            Action::ShowAllResults => self.update(Message::ShowResults),
            Action::Find => self.update(Message::FocusSearch),
            Action::Copy if self.chrome.selection.is_some() => self.update(Message::CopySelected),
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::HideSidebar if self.results.open => self.update(Message::CloseResults),
            Action::HideSidebar => self.hide_outline(),
            Action::Contents if self.has_headings() => self.update(Message::Outline),
            Action::Back => self.update(Message::Back),
            Action::Forward => self.update(Message::Forward),
            Action::EditMarkdown => self.update(Message::ToggleEdit),
            Action::Format(format) if self.formatting() => self.update(Message::Format(format)),
            Action::RevertTo if self.can_revert() => {
                self.update(Message::Revert(revert::RevertMessage::Open))
            }
            Action::Save if self.edit.active || self.edit.is_dirty() => {
                self.update(Message::SaveEdit)
            }
            Action::Undo | Action::Redo if self.edit.active => {
                if !self.take_edit_access() {
                    return Some(Task::none());
                }
                let redo = action == Action::Redo;
                if !self.undo_state().available(redo) {
                    self.release_if_clean();
                    return None;
                }
                self.edit.replay(redo);
                self.rewritten()
            }
            Action::Inspector => self.update(Message::ToggleInspector),
            Action::Rename => self.update(Message::Name(true)),
            Action::RevealInFinder => self.update(Message::RevealFile),
            Action::Tips => self.update(Message::Tips(true)),
            Action::ToggleSplitView => self.update(Message::ToggleSplitView),
            Action::Paper(mode) => self.update(Message::Paper(mode)),
            Action::LinkScrolling if self.split_active => self.update(Message::LinkScrolling),
            Action::Pointer(hand) => self.update(Message::SetPanMode(hand)),
            Action::ReadingWidth(full) if full != self.full_width => {
                self.update(Message::ToggleFullWidth)
            }
            Action::LaserPointer if !self.edit.active => {
                self.update(Message::Laser(laser::Event::Toggle))
            }
            Action::Export => self.update(Message::Export),
            Action::Print => self.update(Message::Print),
            Action::Escape => return self.escape_shortcut(),
            _ => return None,
        };
        Some(task)
    }

    fn escape_shortcut(&mut self) -> Option<Task<Message>> {
        // Frontmost popovers/sheets dismiss one step per Escape press.
        if self.reading.split_options {
            self.reading.split_options = false;
        } else if self.laser.options_open {
            return Some(self.update(Message::Laser(laser::Event::CloseOptions)));
        } else if self.laser.active {
            return Some(self.update(Message::Laser(laser::Event::SetActive(false))));
        } else if self.tips {
            return Some(self.update(Message::Tips(false)));
        } else if self.export_open() {
            return Some(self.update(Message::ExportCancel));
        } else if self.results.open || self.chrome.search_focused {
            return Some(self.update(Message::DismissSearch));
        } else if self.selection_pill_visible() {
            self.chrome.pill_dismissed = true;
        } else if self.chrome.selection.is_some() {
            self.chrome.selection = None;
        } else if self.edit.passage.is_some() {
            return Some(self.end_passage());
        } else if self.inspector {
            self.inspector = false;
        } else if self.chrome.font_draft.is_some() {
            return Some(self.update(Message::TextSizeCancel));
        } else if self.chrome.outline_overlay {
            return Some(self.update(Message::Outline));
        } else if self.chrome.search || !self.query.is_empty() {
            return Some(self.update(Message::DismissSearch));
        } else {
            return None;
        }
        Some(Task::none())
    }

    pub(super) fn request_images(&mut self, urls: Vec<String>) -> Task<Message> {
        use iced::futures::{StreamExt, stream};
        let generation = self.edit.load;
        let requests: Vec<_> = urls
            .into_iter()
            .filter(|url| {
                local_reference(url).is_some() && self.images_requested.insert(url.clone())
            })
            .collect();
        let document = Arc::new(self.path.clone());
        // Keep the first pictures ready for the initial page. Later ones
        // need only a snapshot and layout until the sensor approaches.
        let jobs = stream::iter(requests.into_iter().enumerate())
            .map(move |(i, url)| {
                let document = Arc::clone(&document);
                crate::bg::spawn(move || {
                    let picture =
                        picture_path(&document, &url).and_then(|path| load_image(path, i >= 2));
                    Message::ImageLoaded(generation, url, picture)
                })
            })
            .buffer_unordered(2)
            .filter_map(|result| iced::futures::future::ready(result.ok()));
        Task::run(jobs, |message| message)
    }

    /// Looks at the files of the pictures again: at those on the page, which
    /// may have changed, and at those that could not be read before.
    pub fn refresh_linked_images(&mut self) -> Task<Message> {
        use iced::futures::{StreamExt, stream};
        let generation = self.edit.load;
        let paths = self
            .images
            .iter()
            .filter_map(|(url, picture)| Some((url.clone(), Some(picture.revision.clone()?))))
            .collect::<Vec<_>>();
        let failed = std::mem::take(&mut self.images_failed);
        let failed = failed
            .into_iter()
            .filter(|url| self.images_requested.contains(url) && !self.images.contains_key(url));
        let paths: Vec<_> = paths
            .into_iter()
            .chain(failed.map(|url| (url, None)))
            .collect();
        if paths.is_empty() {
            return Task::none();
        }
        let document = Arc::new(self.path.clone());
        let changes = stream::iter(paths)
            .map(move |(url, revision)| {
                let document = Arc::clone(&document);
                crate::bg::spawn(move || {
                    let path = picture_path(&document, &url);
                    if let (Some(path), Some(revision)) = (&path, &revision)
                        && revision.require_at(path).is_ok()
                    {
                        return None;
                    }
                    Some(Message::ImageLoaded(
                        generation,
                        url,
                        path.and_then(|path| load_image(path, true)),
                    ))
                })
            })
            .buffer_unordered(2)
            .filter_map(|result| iced::futures::future::ready(result.ok().flatten()));
        Task::run(changes, |message| message)
    }

    pub fn tab_strip_visible(&self) -> bool {
        true
    }

    /// True while a modal sheet, export dialog, or popover owns pointer input
    /// and the top bar must not initiate window moves.
    pub fn blocks_title_bar_drag(&self) -> bool {
        self.blocks_split_command(false)
    }

    /// A choice in the open Split View group may adjust its own panes.
    /// Every other sheet, prompt and menu still blocks the change.
    pub fn blocks_split_command(&self, from_split: bool) -> bool {
        if self.reading.split_options && !from_split {
            return true;
        }
        self.laser.options_open
            || (self.overflow
                && !(from_split
                    && self.reading.open_panel()
                        == Some(crate::ui::reading::controls::Panel::Split)))
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.edit_sheet_id().is_some()
            || self.tips
            || self.export_open()
    }
}

#[cfg(test)]
mod tests;
