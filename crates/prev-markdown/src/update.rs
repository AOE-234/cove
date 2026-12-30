//! Dispatch document, editing and reader messages.
use super::*;

const SAME_FILE_COPY_ERROR: &str =
    "Choose a different filename so the other program’s copy is not overwritten.";

impl MarkdownWindow {
    pub(super) fn reload_from_disk(&mut self) -> Task<Message> {
        self.load_generation += 1;
        let generation = self.load_generation;
        let expected_path = self.path.clone();
        Task::perform(read(self.path.clone()), move |result| {
            Message::FileLoaded(
                generation,
                expected_path,
                result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
            )
        })
    }

    fn crosses_file(&self, target: &Path) -> bool {
        prev_store::paths::canonical(target) != prev_store::paths::canonical(&self.path)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenReadingAssistant
            | Message::Ask(..)
            | Message::BarPressed
            | Message::OpenSettings
            | Message::StartScreen
            | Message::Side(_)
            | Message::OpenFileRequest(_)
            | Message::SaveAsCopyChosen(Ok(None))
            | Message::ExportTarget(Ok(None))
            | Message::Reveal(_, None)
            | Message::RevealBeside(_, None) => Task::none(),
            Message::FileLoaded(generation, path, result) => {
                if generation != self.load_generation {
                    return Task::none();
                }
                if prev_store::paths::canonical(&path) != prev_store::paths::canonical(&self.path) {
                    return Task::none();
                }
                self.update(Message::Loaded(result))
            }
            Message::Loaded(Ok((source, disk_id))) => {
                // A brief read failure is not a conflict once the exact revision is readable again.
                let agreed = self.edit.show_theirs == edit::ShowTheirs::Agreed;
                let same = self.edit.disk_identity.as_ref() == Some(&disk_id)
                    && *self.edit.saved_text == source
                    && !agreed;
                self.edit.external_change = !same;
                if self.edit.is_dirty() && !agreed {
                    if same {
                        // Nothing is left to choose between.
                        self.edit.show_theirs = edit::ShowTheirs::No;
                    }
                    return Task::none();
                }
                if same && *self.source == source && self.pending_place.is_none() {
                    return self.refresh_linked_images();
                }
                let anchor = self.geometry.anchor();
                let old = anchor.block.and_then(|(index, _)| self.item_key(index));
                self.content_revision += 1;
                let started = std::time::Instant::now();
                self.set_items(&source);
                // Tells the first letter whether the page is quick enough.
                self.edit.refreshed = Some((std::time::Instant::now(), started.elapsed()));
                // Arc<String> moves the read buffer intact, even for large files.
                let source = Arc::new(source);
                if !same {
                    self.edit
                        .reset_from_disk(Arc::clone(&source), Some(disk_id));
                    self.file_edits.release();
                }
                self.source = source;
                let seated = self.seat_passage();
                if self.search_source() {
                    let _ = self.refresh_find(false);
                }
                self.chrome.selection = None;
                self.chrome.hovered_link = None;
                let anchor = anchor.after_reload(old.as_deref(), |i| self.item_key(i));
                self.counts = (
                    self.source.split_whitespace().count(),
                    self.source.lines().count(),
                );
                self.error = None;
                self.highlights.clear();
                self.rich_show_source.clear();
                self.rich_requested.clear();
                self.rich_batch = Arc::new(());
                let mut urls = Vec::new();
                image_urls(&self.items, &mut urls);
                let wanted: std::collections::HashSet<_> = urls.iter().collect();
                self.images.retain(|k, _| wanted.contains(k));
                // A reload may change images, so load them all again.
                self.images_requested.clear();
                let rich_task = self.request_all_rich();
                let restore = if let Some(place) = self.pending_place.take() {
                    self.return_to_passage(place)
                } else {
                    self.restore(anchor)
                };
                Task::batch([seated, self.request_images(urls), rich_task, restore])
            }
            Message::Loaded(Err(error)) => {
                // A failed refresh must leave the last readable snapshot intact.
                // A switch to another file clears the identity and old text first.
                if self.edit.disk_identity.is_some() || self.edit.is_dirty() {
                    if self.edit.show_theirs == edit::ShowTheirs::Agreed {
                        self.edit.show_theirs = edit::ShowTheirs::No;
                        self.notice = Some(error);
                    }
                    self.edit.external_change = true;
                    return Task::none();
                }
                self.fail(error);
                Task::none()
            }
            Message::FileChanged => {
                if self.edit.saving {
                    return Task::none();
                }
                if self.edit.is_dirty() {
                    // Do not touch buffer; show banner under edit strip.
                    if file_signature(&self.path) != self.edit.disk_identity {
                        self.edit.external_change = true;
                    } else if self.edit.external_change {
                        return self.reload_from_disk();
                    }
                    return Task::none();
                }
                self.reload_from_disk()
            }
            Message::RichReady(generation, key, output) => {
                if generation != self.edit.load {
                    return Task::none();
                }
                if self.rich_requested.remove(&key) {
                    if let rich::RichOutput::Ready { picture, .. } = &output {
                        crate::memory_budget::incoming(picture.bytes());
                    }
                    if key.kind == rich::RichKind::Math {
                        self.rich
                            .retain(|old, _| old.kind != key.kind || old.source != key.source);
                    }
                    self.rich.insert(key, output);
                }
                Task::none()
            }
            Message::ToggleFront => self.toggle_front(),
            Message::RichEnded(batch) => {
                self.rich_ended(&batch);
                Task::none()
            }
            Message::ToggleMermaidSource(index) => {
                self.chrome.context = None;
                if !self.rich_show_source.remove(&index) {
                    self.rich_show_source.insert(index);
                }
                Task::none()
            }
            Message::WarmPicture(id) => self.warm_picture(id),
            Message::WarmedPicture(id, image) => {
                self.warmed_picture(id, image);
                Task::none()
            }
            Message::RichTheme(dark) => self.request_rich_for(dark),
            Message::ImageLoaded(generation, url, picture) => {
                if generation != self.edit.load {
                    return Task::none();
                }
                if !self.images_requested.contains(&url) {
                    return Task::none();
                }
                match picture {
                    Some(picture) => {
                        self.admit_picture(&picture);
                        self.images_failed.remove(&url);
                        self.images.insert(url, picture);
                    }
                    None => {
                        self.images.remove(&url);
                        self.images_failed.insert(url);
                    }
                }
                Task::none()
            }
            Message::LinkClicked(url) => {
                self.chrome.context = None;
                if let Some(fragment) = url.strip_prefix('#') {
                    return self.jump_to_anchor(fragment);
                }
                match local_target(&self.path, &url) {
                    Some(path) => {
                        let is_md = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            matches!(
                                e.to_ascii_lowercase().as_str(),
                                "md" | "markdown" | "mdown" | "mkd"
                            )
                        });
                        if is_md && !self.is_command_panning() {
                            let section = url.split_once('#').map(|(_, s)| s);
                            if let Some(fragment) = section
                                && path == self.path
                            {
                                return self.jump_to_anchor(fragment);
                            }
                            let follow = edit::PendingLeave::FollowLink {
                                path,
                                section: section.map(str::to_owned),
                            };
                            if self.has_unsaved_edits() {
                                self.edit.pending_leave = Some(follow);
                                return Task::none();
                            }
                            return self.perform_pending_leave(follow);
                        }
                        self.effects.push(Effect::OpenPath(path));
                        Task::none()
                    }

                    None => Task::perform(portal::open_uri(url), Message::UriOpened),
                }
            }
            Message::Back if self.results.open => self.update(Message::CloseResults),
            Message::Back => {
                if self.back.last().is_some_and(|t| self.crosses_file(&t.path))
                    && self.has_unsaved_edits()
                {
                    self.edit.pending_leave = Some(edit::PendingLeave::HistoryBack);
                    return Task::none();
                }
                self.execute_history_back()
            }
            Message::Forward => {
                let Some(target) = self.forward.last() else {
                    return Task::none();
                };
                if self.crosses_file(&target.path) && self.has_unsaved_edits() {
                    self.edit.pending_leave = Some(edit::PendingLeave::HistoryForward);
                    return Task::none();
                }
                self.execute_history_forward()
            }
            Message::JumpHistory(is_back, index) => {
                self.chrome.history_menu = None;
                let stack = if is_back { &self.back } else { &self.forward };
                let Some(target) = stack.get(index) else {
                    return Task::none();
                };
                if self.crosses_file(&target.path) && self.has_unsaved_edits() {
                    self.edit.pending_leave = Some(edit::PendingLeave::JumpHistory(is_back, index));
                    return Task::none();
                }
                self.execute_jump_history(is_back, index)
            }
            Message::PreviewDue => self.preview_due(),
            Message::ToggleEdit
            | Message::SetEditPane(_)
            | Message::EditAction(_)
            | Message::EditorPlaced(_)
            | Message::PagePlaced(..)
            | Message::PageStands(_)
            | Message::PageClicked(_)
            | Message::PassageAction(_)
            | Message::PassageShown(..)
            | Message::EndPassage
            | Message::Format(_)
            | Message::FormatMenu(_)
            | Message::ToggleTask { .. } => self.update_editing(message),
            Message::Revert(message) => self.revert_update(message),
            Message::Replay { redo } => self
                .shortcut(if redo { Action::Redo } else { Action::Undo })
                .unwrap_or_else(Task::none),
            Message::SaveEdit => {
                if !self.edit.is_dirty() {
                    return Task::none();
                }
                self.start_save()
            }
            Message::SaveFinished(edit::SaveOutcome::NotSaved { path, load, why }) => {
                if load == self.edit.load {
                    return self.update(Message::SaveFinished(*why));
                }
                // A late failure belongs to its original file.
                let error = match *why {
                    edit::SaveOutcome::Failed(error) => error,
                    edit::SaveOutcome::Locked => crate::fl!("markdown-save-failed-locked"),
                    _ => "another program changed it.".to_owned(),
                };
                let name = path.file_name().unwrap_or(path.as_os_str());
                self.notice = Some(crate::fl!(
                    "image-save-failed",
                    path = name.to_string_lossy().into_owned(),
                    error = error
                ));
                Task::none()
            }
            // Written to the file the window showed before, not this one.
            Message::SaveFinished(edit::SaveOutcome::Saved {
                load: Some(load), ..
            }) if load != self.edit.load => Task::none(),
            Message::SaveFinished(edit::SaveOutcome::Saved {
                saved_text,
                identity,
                ..
            }) => {
                self.edit.saving = false;
                // A read begun before this save holds an older text.
                self.load_generation += 1;
                // Clear only the matching failure notice.
                if let Some(failed) = self.edit.save_failed_notice.take()
                    && self.notice.as_ref() == Some(&failed)
                {
                    self.notice = None;
                }
                if self.file_edits.shared() {
                    self.file_edits
                        .publish((saved_text.clone(), identity.clone()));
                }
                self.edit.saved(saved_text, identity);
                self.edit.kept = true;
                self.release_if_clean();
                self.edit.external_change = false;
                self.edit.last_save_failed = false;
                self.edit.conflict_sheet = false;
                self.edit.show_theirs = edit::ShowTheirs::No;
                let preview =
                    Task::batch([self.sync_preview_from_buffer(), self.saved_to_revert()]);
                if self.edit.is_dirty() {
                    if self.edit.finish_leave_after_save {
                        return Task::batch([preview, self.start_save()]);
                    }
                    return preview;
                }
                self.edit.finish_leave_after_save = false;
                // A save begun before Close also settles it.
                if let Some(leave) = self.edit.pending_leave.take() {
                    let next = self.perform_pending_leave(leave);
                    return Task::batch([preview, next]);
                }
                preview
            }
            Message::SaveFinished(edit::SaveOutcome::ExternalConflict) => {
                self.edit.saving = false;
                self.edit.revert = None;
                self.edit.finish_leave_after_save = false;
                self.edit.external_change = true;
                self.edit.last_save_failed = true;
                self.edit.conflict_sheet = true;
                Task::none()
            }
            Message::SaveFinished(edit::SaveOutcome::Failed(error)) => {
                self.report_save_failure(error, true)
            }
            Message::SaveFinished(edit::SaveOutcome::Locked) => {
                self.report_save_failure(crate::fl!("markdown-save-failed-locked"), false)
            }
            Message::SaveAsCopy => {
                self.edit.conflict_sheet = false;
                let stem = self
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("document");
                let ext = self
                    .path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("md");
                let suggested = format!("{stem} copy.{ext}");
                Task::perform(
                    dialog::save_file(crate::fl!("file-save-copy"), suggested),
                    Message::SaveAsCopyChosen,
                )
            }
            Message::SaveAsCopyChosen(Ok(Some(target))) => {
                let target = prev_store::atomic::ExportTarget::capture(target);
                // Refuse the missing original name and any live alias.
                if *target == self.path || crate::saving::same_file(&target, &self.path) {
                    self.edit.conflict_sheet = true;
                    self.notice = Some(SAME_FILE_COPY_ERROR.to_owned());
                    return Task::none();
                }
                let text = Arc::clone(self.edit.text());
                let original = self.path.clone();
                Task::perform(
                    crate::bg::spawn(move || {
                        if crate::saving::same_file(&target, &original) {
                            return edit::SaveCopyOutcome::Failed(SAME_FILE_COPY_ERROR.to_owned());
                        }
                        let marked = edit::is_marked(&original);
                        let mark = if marked { edit::MARK } else { "" };
                        target
                            .write([mark, &text].concat().as_bytes())
                            .map(|()| edit::SaveCopyOutcome::Saved(target.into_path()))
                            .unwrap_or_else(|e| edit::SaveCopyOutcome::Failed(e.to_string()))
                    }),
                    |res| {
                        Message::SaveAsCopyFinished(res.unwrap_or_else(|_| {
                            edit::SaveCopyOutcome::Failed("Save interrupted".to_owned())
                        }))
                    },
                )
            }
            Message::SaveAsCopyChosen(Err(err)) => {
                self.notice = Some(err);
                Task::none()
            }
            Message::SaveAsCopyFinished(outcome) => {
                match outcome {
                    edit::SaveCopyOutcome::Saved(target) => {
                        self.notice = Some(format!("Saved copy to {}", target.display()));
                    }
                    edit::SaveCopyOutcome::Failed(err) => {
                        self.notice = Some(err);
                    }
                }
                Task::none()
            }
            Message::ShowTheirVersion(confirmed) => {
                if !confirmed && self.edit.is_dirty() {
                    self.edit.show_theirs = edit::ShowTheirs::Asking;
                    return Task::none();
                }
                self.edit.show_theirs = edit::ShowTheirs::Agreed;
                self.edit.conflict_sheet = false;
                self.edit.external_change = false;
                self.reload_from_disk()
            }
            Message::KeepEditing => {
                self.edit.external_change = false;
                self.edit.show_theirs = edit::ShowTheirs::No;
                Task::none()
            }
            Message::DismissConflict => {
                self.edit.conflict_sheet = false;
                self.edit.show_theirs = edit::ShowTheirs::No;
                Task::none()
            }
            Message::LeaveDecision(choice) => {
                let Some(pending) = self.edit.pending_leave.clone() else {
                    return Task::none();
                };
                match choice {
                    LeaveChoice::Cancel => {
                        self.edit.conflict_sheet = false;
                        self.edit.pending_leave = None;
                        self.edit.finish_leave_after_save = false;
                        Task::none()
                    }
                    LeaveChoice::DontSave => {
                        self.edit.pending_leave = None;
                        self.edit.finish_leave_after_save = false;
                        if matches!(pending, edit::PendingLeave::Close) {
                            self.edit.discarded_for_close = true;
                            self.edit.last_save_failed = false;
                            self.edit.external_change = false;
                        }
                        self.perform_pending_leave(pending)
                    }
                    LeaveChoice::Save => {
                        self.edit.finish_leave_after_save = true;
                        self.start_save()
                    }
                }
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::UriOpened(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::Paper(mode) => {
                self.paper = mode;
                self.request_all_rich()
            }
            Message::LinkScrolling => {
                if self.split_active && !self.edit.active {
                    self.reading.linked.enabled ^= true;
                }
                Task::none()
            }
            Message::SplitScrolled(viewport) => self.follow_split(1, viewport),
            Message::Reading(control) => self.shell.apply_reading(control).map(Message::Reading),
            Message::ContextTextSize(size) => self.set_font(size),
            Message::ZoomIn => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, true))
            }
            Message::ZoomOut => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, false))
            }
            Message::ToggleFullWidth if self.reading.locks.zoom => self.update(Message::Reading(
                crate::ui::reading::controls::Control::ZoomBlocked,
            )),
            Message::ToggleFullWidth => {
                let anchor = self.geometry.anchor();
                self.full_width = !self.full_width;
                self.restore(anchor)
            }
            Message::ActualSize => {
                self.chrome.context = None;
                self.set_font(NORMAL_SIZE)
            }
            Message::TextSizeBegin
            | Message::TextSizeInput(_)
            | Message::TextSizeCommit
            | Message::TextSizeCancel
            | Message::More(_)
            | Message::Outline
            | Message::JumpTo(_)
            | Message::Scrolled(_)
            | Message::Measured(_)
            | Message::Restore(_, _)
            | Message::FocusSearch
            | Message::DismissSearch
            | Message::SearchFocusChanged(_)
            | Message::Name(_)
            | Message::CopySource
            | Message::CopyBlock(_)
            | Message::HoverCode(_)
            | Message::Copied(_)
            | Message::PillContext
            | Message::Context(_)
            | Message::ContextDrill(_)
            | Message::LinkContext(_)
            | Message::CodeContext(_)
            | Message::RichContext { .. }
            | Message::LinkHovered(_, _)
            | Message::CopyLink(_)
            | Message::TextSelected(_)
            | Message::RightClickWord { .. }
            | Message::SearchSelected
            | Message::CopySelected
            | Message::PillCopy
            | Message::PillCopiedDone(_)
            | Message::SetPanMode(_)
            | Message::HistoryMenu(_)
            | Message::Tips(_)
            | Message::MoreTips(_) => self.update_chrome(message),
            Message::LookUpSelected => self.look_up_selected(),
            Message::LookUpWord(word) => self.look_up_word(&word),
            Message::SearchWebSelected => {
                self.chrome.context = None;
                let url = self
                    .chrome
                    .selection
                    .as_ref()
                    .and_then(|sel| crate::portal::web_search_url(&sel.text));
                match url {
                    Some(url) => Task::perform(portal::open_uri(url), Message::UriOpened),
                    None => Task::none(),
                }
            }
            Message::RenameInput(_)
            | Message::Rename
            | Message::Renamed(..)
            | Message::RevealFile => self.update_name(message),
            Message::Share => {
                self.chrome.context = None;
                self.overflow = false;
                Task::none()
            }
            Message::ShowResults => {
                self.results.open = true;
                let focus = if self.query.trim().is_empty() {
                    self.update(Message::FocusSearch)
                } else if self.search_drop_down_open() {
                    self.update(Message::FoldFind)
                } else {
                    Task::none()
                };
                Task::batch([focus, self.follow_results(true)])
            }
            Message::CloseResults => {
                self.results.open = false;
                self.restore(self.geometry.anchor())
            }
            Message::FoldFind => {
                self.chrome.search = false;
                self.chrome.search_focused = false;
                Task::none()
            }
            Message::ResultsScrolled(vp) => {
                self.results.list.scrolled(vp);
                Task::none()
            }
            Message::ChooseResult(generation, index) => {
                if !self.results.open || generation != self.results.generation {
                    return Task::none();
                }
                if self.chrome.narrow.get() {
                    self.results.open = false;
                }
                let reveal = self.choose_result(index);
                if self.search_source() {
                    Task::batch([reveal, operation::focus(self.edit.editor_id.clone())])
                } else {
                    reveal
                }
            }
            Message::SearchChanged(query) => {
                let cleared = !self.query.trim().is_empty() && query.trim().is_empty();
                self.query = query;
                self.matches.clear();
                if cleared {
                    self.results.open = false;
                }
                self.refresh_find(true)
            }
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::SearchReturn { previous } => {
                if self.search_accepts_return() {
                    self.step_match(if previous { -1 } else { 1 })
                } else {
                    Task::none()
                }
            }
            Message::RevealBeside(generation, Some(y)) => {
                if generation != self.results.generation {
                    return Task::none();
                }
                operation::scroll_to(
                    self.scroll_id.clone(),
                    scrollable::AbsoluteOffset { x: 0., y },
                )
            }
            Message::Reveal(generation, Some((index, y))) => {
                if generation != self.results.generation {
                    return Task::none();
                }
                if self.current != Some(index) {
                    self.focused_at = Some(std::time::Instant::now());
                }
                self.current = Some(index);
                Task::batch([
                    y.map_or_else(Task::none, |y| {
                        operation::scroll_to(
                            self.find_scroll_id(),
                            scrollable::AbsoluteOffset { x: 0., y },
                        )
                    }),
                    self.follow_results(false),
                ])
            }
            Message::ToggleInspector => {
                self.inspector = !self.inspector;
                Task::none()
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::Export => {
                self.dismiss_sheets();
                self.overflow = false;
                self.start_output(false)
            }
            Message::OutputReady {
                print,
                load,
                source,
                font_size,
                pictures,
            } => {
                let waited = |waiting: &Arc<String>| Arc::ptr_eq(waiting, &source);
                let waited = print && self.pending_print.as_ref().is_some_and(waited);
                if waited {
                    self.pending_print = None;
                }
                // A delayed job must never open a sheet or send a printout for
                // a different document or an earlier version of the text.
                if self.edit.load != load
                    || !Arc::ptr_eq(&source, &self.source)
                    || *self.edit.text() != source
                    || self.font_size != font_size
                {
                    if waited && self.edit.load == load {
                        self.notice = Some(crate::fl!("markdown-print-changed"));
                    }
                    return Task::none();
                }
                if print && !waited {
                    return Task::none();
                }
                let Some(pictures) = pictures else {
                    self.notice = Some(crate::fl!("markdown-draw-failed"));
                    return Task::none();
                };
                for (key, output) in pictures {
                    if let rich::RichOutput::Ready { picture, .. } = &output {
                        crate::memory_budget::incoming(picture.bytes());
                    }
                    self.rich_requested.remove(&key);
                    self.rich.insert(key, output);
                }
                self.finish_output(print)
            }
            Message::ExportFormat(value) => {
                if let Some(choice) = &mut self.export {
                    choice.format = value.to_owned();
                }
                Task::none()
            }
            Message::ExportQuality(value) => {
                if let Some(choice) = &mut self.export {
                    choice.quality = value.to_owned();
                }
                Task::none()
            }
            Message::ExportSize(value) => {
                if let Some(choice) = &mut self.export {
                    choice.size = value.to_owned();
                }
                Task::none()
            }
            Message::ExportCancel => {
                if let Some(choice) = &mut self.export {
                    choice.open = false;
                }
                Task::none()
            }
            Message::ExportChoose => {
                let Some(choice) = &mut self.export else {
                    return Task::none();
                };
                choice.open = false;
                let name = crate::picture_export::export_name(&self.path, &choice.format);
                Task::perform(
                    dialog::save_file(crate::fl!("export-title"), name),
                    Message::ExportTarget,
                )
            }
            Message::ExportTarget(Ok(Some(target))) => self.export_to(target),
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(result) => {
                self.notice = Some(match result {
                    Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
                    Err(error) => error,
                });
                Task::none()
            }
            Message::Print => {
                self.overflow = false;
                self.chrome.context = None;
                self.start_output(true)
            }
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::DragTitle => {
                if self.chrome.name.is_none() && self.path.exists() {
                    let whole = self.file_gap().is_none();
                    if crate::drag::start_file(&self.path, None, whole) {
                        self.drag_started = true;
                    } else {
                        self.notice = Some(crate::fl!("drag-start-failed"));
                    }
                }
                Task::none()
            }
            Message::ToggleSplitView => {
                self.chrome.context = None;
                if self.edit.active {
                    let next = if self.edit.pane == edit::EditPane::Split {
                        edit::EditPane::Source
                    } else {
                        edit::EditPane::Split
                    };
                    return self.update(Message::SetEditPane(next));
                }
                self.split_active = !self.split_active;
                if !self.split_active {
                    self.reading.linked = Default::default();
                    self.split_positions = [None; 2];
                    self.results.reference = false;
                    self.reading.pane = Default::default();
                    self.split_drag_start = None;
                }
                Task::none()
            }
            Message::ToggleSplitOrientation(orientation) => {
                if self.split_on() && self.split_orientation == orientation {
                    return self.update(Message::ToggleSplitView);
                }
                self.chrome.context = None;
                self.split_orientation = orientation;
                if self.edit.active {
                    return self.update(Message::SetEditPane(edit::EditPane::Split));
                }
                self.split_active = true;
                Task::none()
            }
            Message::SetSplitOrientation(orientation) => {
                self.split_orientation = orientation;
                Task::none()
            }
            Message::SplitResized(drag) => {
                self.shell
                    .resize_split(drag, self.split_viewport_bounds.get().size());
                Task::none()
            }
            Message::Laser(event) => {
                self.chrome.context = None;
                use ui::reading::shell::LaserMode;
                let mode = if self.edit.active {
                    LaserMode::Editing
                } else {
                    LaserMode::Reading
                };
                self.shell.apply_laser(event, mode);
                Task::none()
            }
            Message::EscapeDismiss(inner) => {
                self.escape_handled = true;
                self.update(*inner)
            }
            Message::OpenMenu(event) => {
                if let Some(request) = self.shell.apply_open_menu(event) {
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
        }
    }
}
