use super::*;

fn caption(description: &str, keywords: &str) -> (Option<String>, Vec<String>) {
    let description = Some(description.trim().to_owned()).filter(|text| !text.is_empty());
    let keywords = keywords
        .split(',')
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    (description, keywords)
}

impl ImageWindow {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.dispatch(message);
        let task = if self.chrome.versions.is_some() {
            Task::batch([task, self.list_versions()])
        } else {
            task
        };
        if self.chrome.search.field.is_some() || !self.chrome.search.query.is_empty() {
            Task::batch([task, self.refresh_search()])
        } else {
            task
        }
    }

    fn dispatch(&mut self, message: Message) -> Task<Message> {
        // An image arrival can bring several frames and shared handles.
        // Inventory actual owners on these infrequent events, never on
        // pointer movement or a routine scrolling tick.
        if matches!(&message, Message::Early(_, _, true, _)) {
            crate::memory_budget::incoming((THUMBNAIL_SIZE * THUMBNAIL_SIZE * 4) as usize);
        } else if matches!(
            &message,
            Message::Loaded(..)
                | Message::Early(..)
                | Message::FittedReady(..)
                | Message::LevelAllocated(..)
                | Message::LevelRefused(..)
                | Message::SvgAllocated(..)
                | Message::SvgTileAllocated(..)
                | Message::PreviewAllocated(..)
                | Message::FullRendered(..)
                | Message::FullAllocated(..)
        ) {
            crate::memory_budget::incoming(crate::memory_budget::total());
        }
        // File-based commands need a verified item. Keep navigation, close,
        // and completions for other pictures in the same window working.
        let target = match &message {
            Message::Named(true)
            | Message::DragTitle
            | Message::TogglePanel(Panel::Inspector)
            | Message::TrashCurrent
            | Message::RevealFile
            | Message::ImageRename => Some(self.current),
            Message::FilmstripContext(Some((index, _)))
            | Message::FilmstripEdit(index, _)
            | Message::FilmstripCopyImage(index)
            | Message::FilmstripReveal(index) => Some(*index),
            _ => None,
        };
        if target
            .and_then(|i| self.items.get(i))
            .is_some_and(|item| item.awaiting_restore)
        {
            return Task::none();
        }
        match message {
            Message::FocusSearch => self.focus_search(),
            Message::SearchFocus(focused) => {
                self.chrome.search.focused = focused;
                Task::none()
            }
            Message::SearchChanged(query) => self.search_changed(query),
            Message::StepMatch { previous } => self.step_match(previous),
            Message::FoldSearch => {
                self.fold_search();
                Task::none()
            }
            Message::DismissSearch => self.dismiss_search(),
            Message::Recognized(index, load, generation, result) => {
                self.recognized((index, load, generation), result)
            }
            Message::OpenReadingAssistant
            | Message::OpenSettings
            | Message::StartScreen
            | Message::Side(_)
            | Message::AskTrash
            | Message::OpenFileRequest(_)
            | Message::SharePrepared(..)
            | Message::BarPressed
            | Message::ExportTarget(Ok(None)) => Task::none(),
            Message::Loaded(index, load, result) => self.on_loaded(index, load, result),
            Message::EarlyAllocated(index, load, allocation) => {
                if let Some(item) = self.items.get_mut(index)
                    && item.load == load
                    && matches!(item.state, ItemState::Loading)
                    && !item.awaiting_restore
                    && let Some(allocation) = allocation
                {
                    crate::memory_budget::incoming(crate::memory_budget::size(allocation.handle()));
                    item.early = Some(early::Early::uploaded(allocation));
                }
                Task::none()
            }
            Message::Early(index, load, only_thumbnail, image) => {
                // No preview can establish which revision was decoded.
                let image = image.filter(|_| {
                    self.items
                        .get(index)
                        .is_some_and(|item| !item.awaiting_restore)
                });
                self.early_arrived(index, load, only_thumbnail, image)
            }
            Message::FolderDiscovered(generation, siblings) => {
                self.on_folder_discovered(generation, siblings)
            }
            Message::FilmstripRow(index, visible) => {
                if visible {
                    self.filmstrip_rows.insert(index);
                    self.thumbnail_used
                        .insert(index, crate::memory_budget::touch());
                    if self
                        .items
                        .get(index)
                        .is_some_and(|item| item.thumbnail.is_none())
                    {
                        return self.load_next();
                    }
                } else {
                    self.filmstrip_rows.remove(&index);
                }
                Task::none()
            }
            Message::FittedReady(index, load, target_px, payload) => {
                self.on_fitted_ready(index, load, target_px, payload)
            }
            Message::FittedAllocated(index, load, target_px, allocation) => {
                if let Some(item) = self.items.get_mut(index)
                    && item.load == load
                    && let Some(fitted) = item.fitted.as_mut()
                    && fitted.target_px == target_px
                {
                    fitted.allocation = allocation;
                }
                Task::none()
            }
            Message::LevelReady(index, load, generation, level, handle) => {
                self.on_level_ready(index, load, generation, level, handle)
            }
            Message::LevelRefused(index, load, generation, level, handle) => {
                if !self.is_current_version(index, load, generation) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index) {
                    shown.levels_pending.remove(&level);
                    // Drawn from memory instead, so the screen is not left
                    // with a coarser copy or the thumbnail.
                    if shown.reduced.as_ref().is_none_or(|(kept, _)| level < *kept) {
                        shown.reduced = Some((level, handle));
                    }
                }
                Task::none()
            }
            Message::LevelAllocated(index, load, generation, level, allocation) => {
                if !self.is_current_version(index, load, generation) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index) {
                    shown.levels_pending.remove(&level);
                    if let Some(allocation) = allocation {
                        shown.levels.insert(level, allocation);
                    }
                }
                if index == self.current {
                    self.keep_display_levels();
                }
                Task::none()
            }
            Message::SvgRendered(index, load, req, scale, handle) => {
                if self
                    .loaded_shown_mut(index, load)
                    .is_none_or(|s| s.svg_req != req)
                {
                    return Task::none();
                }
                match handle {
                    Some(handle) => allocate(handle, move |allocation| {
                        Message::SvgAllocated(index, load, req, scale, allocation)
                    }),
                    None => self.update(Message::SvgAllocated(index, load, req, scale, None)),
                }
            }
            Message::SvgAllocated(index, load, req, scale, allocation) => {
                let Some(shown) = self.loaded_shown_mut(index, load) else {
                    return Task::none();
                };
                if shown.svg_req == req {
                    shown.render_pending = None;
                    // A failed draw or GPU upload cannot improve by immediately
                    // scheduling the same request again. Keep the thumbnail.
                    let Some(allocation) = allocation else {
                        return Task::none();
                    };
                    shown.render = Some((scale, allocation));
                }
                self.schedule()
            }
            Message::SvgTileRendered(
                index,
                load,
                split,
                req,
                scale,
                origin_px,
                size_px,
                handle,
            ) => {
                if self
                    .loaded_shown_mut(index, load)
                    .is_none_or(|s| s.svg_tile_req[usize::from(split)] != req)
                {
                    return Task::none();
                }
                match handle {
                    Ok(handle) => allocate(handle, move |allocation| {
                        Message::SvgTileAllocated(
                            index, load, split, req, scale, origin_px, size_px, allocation,
                        )
                    }),
                    Err(error) => {
                        if self.current == index && self.notice.is_none() {
                            self.notice = Some(error);
                        }
                        self.update(Message::SvgTileAllocated(
                            index, load, split, req, scale, origin_px, size_px, None,
                        ))
                    }
                }
            }
            Message::SvgTileAllocated(
                index,
                load,
                split,
                req,
                scale,
                origin_px,
                size_px,
                allocation,
            ) => {
                let Some(shown) = self.loaded_shown_mut(index, load) else {
                    return Task::none();
                };
                let slot = usize::from(split);
                if shown.svg_tile_req[slot] == req {
                    shown.svg_tile_pending[slot] = None;
                    // Leave the overview in place until the viewport changes.
                    let Some(allocation) = allocation else {
                        return Task::none();
                    };
                    shown.svg_tile[slot] = Some(SvgTile {
                        scale,
                        origin_px,
                        size_px,
                        allocation,
                    });
                }
                self.schedule()
            }
            Message::TogglePixelGrid => {
                self.chrome.pixel_grid = !self.chrome.pixel_grid;
                Task::none()
            }
            Message::QuickExportSvg2x => self.on_quick_export_svg2x(),
            Message::ExportCustomWidth(raw) => {
                self.set_export_dimension(raw, true);
                Task::none()
            }
            Message::ExportCustomHeight(raw) => {
                self.set_export_dimension(raw, false);
                Task::none()
            }
            msg @ (Message::ExportToggleLock
            | Message::ExportBackground(_)
            | Message::ExportQuality(_)
            | Message::ExportSize(_)
            | Message::ExportCancel) => {
                if let Some(choice) = &mut self.export_choice {
                    match msg {
                        Message::ExportToggleLock => choice.lock_aspect = !choice.lock_aspect,
                        Message::ExportBackground(bg) => {
                            choice.background = editor::SvgBackground::from_id(bg);
                            choice.auto_black = false;
                        }
                        Message::ExportQuality(q) => choice.quality = q.to_owned(),
                        Message::ExportSize(s) => choice.size = s.to_owned(),
                        Message::ExportCancel => choice.open = false,
                        _ => {}
                    }
                }
                Task::none()
            }
            Message::Reading(control) => self.reading_control(control),
            Message::ContextZoom(_)
            | Message::ZoomIn
            | Message::ZoomOut
            | Message::FitToWindow
            | Message::FitWidth
            | Message::ActualSize
            | Message::ZoomTo(_)
            | Message::Canvas(CanvasEvent::ZoomBy { .. })
            | Message::SplitCanvas(CanvasEvent::ZoomBy { .. })
                if self.reading.locks.zoom =>
            {
                self.reading_control(crate::ui::reading::controls::Control::Blocked)
            }
            Message::Canvas(CanvasEvent::Pan { dx, dy })
            | Message::SplitCanvas(CanvasEvent::Pan { dx, dy })
                if self.reading.locks.filter(dx, dy) != (dx, dy) =>
            {
                let (dx, dy) = self.reading.locks.filter(dx, dy);
                let notice = self.reading_control(crate::ui::reading::controls::Control::Blocked);
                if (dx, dy) == (0., 0.) {
                    return notice;
                }
                let event = CanvasEvent::Pan { dx, dy };
                let pan = if matches!(message, Message::SplitCanvas(_)) {
                    self.split_canvas_event(event)
                } else {
                    self.canvas_event(event)
                };
                Task::batch([notice, pan])
            }
            Message::Canvas(event) => self.canvas_event(event),
            Message::Select(index) => self.select(index),
            Message::ToggleSidebar => {
                if self.chrome.narrow.get() {
                    self.chrome.filmstrip_overlay = !self.chrome.filmstrip_overlay;
                } else {
                    self.sidebar = !self.sidebar;
                }
                self.load_next()
            }
            Message::ContextZoom(zoom) => self.apply_zoom(zoom),
            Message::ZoomIn | Message::ZoomOut | Message::FitToWindow | Message::ActualSize => {
                self.chrome.context = None;
                self.apply_zoom(match message {
                    Message::ZoomIn => Zoom::In,
                    Message::ZoomOut => Zoom::Out,
                    Message::ActualSize => Zoom::ActualSize,
                    _ => Zoom::FitPage,
                })
            }
            Message::FitWidth if self.marked() => {
                self.chrome.context = None;
                self.apply_zoom(Zoom::FitWidth)
            }
            Message::ZoomTo(zoom) if self.marked() => {
                self.markup_zoom_to(zoom).unwrap_or_else(Task::none)
            }
            Message::ZoomTo(zoom) => self.zoom_to(zoom, None),
            Message::FitWidth => self.refit(Fit::Width, None),
            Message::ToggleMarkup => {
                self.chrome.context = None;
                self.cancel_crop();
                self.toggle_markup()
            }
            Message::Undo | Message::Redo => {
                let redo = matches!(message, Message::Redo);
                if !self.undo_state().available(redo) {
                    return Task::none();
                }
                self.with_markup(|pdf, _| {
                    pdf.shortcut(if redo { Action::Redo } else { Action::Undo })
                        .unwrap_or_else(Task::none)
                })
                .unwrap_or_else(|| self.edit(if redo { Edit::Redo } else { Edit::Undo }))
            }
            Message::MarkupMade(index, scale, result) => self.markup_made(index, scale, result),
            Message::MarkupSlow(index) => self.markup_is_slow(index),
            Message::MarkupShown(index) => self.show_markup(index),
            Message::Markup(index, message) => self.markup_message(index, message),
            Message::MarkupExported(index, edits, generation, result) => {
                self.markup_exported(index, edits, generation, result)
            }
            Message::Close(choice) => self.close_choice(choice),
            Message::Unsaved(choice) => {
                self.unsaved_prompt = false;
                match choice {
                    pdf_window::UnsavedChoice::Cancel => Task::none(),
                    pdf_window::UnsavedChoice::Discard => {
                        self.discarded = true;
                        self.closing = true;
                        Task::none()
                    }
                    pdf_window::UnsavedChoice::Export => {
                        let first = self
                            .unsaved()
                            .next()
                            .map(|(index, _, _)| index)
                            .or_else(|| self.unwritable_edits());
                        match first {
                            Some(index) => Task::batch([self.select(index), self.export()]),
                            None => Task::none(),
                        }
                    }
                }
            }
            Message::SidebarPressed(index) => self.sidebar_pressed(index),
            Message::SidebarMoved(point) => {
                self.sidebar_moved(point);
                Task::none()
            }
            Message::SidebarReleased => {
                self.sidebar_released();
                Task::none()
            }
            Message::DragTitle => {
                if self.chrome.name.is_none()
                    && let Some(item) = self.items.get(self.current)
                    && item.path.exists()
                {
                    if !self.item_matches_clean_disk_file(self.current) {
                        self.notice = Some(
                            "Finish saving edits or wait for this photo to load before dragging its file."
                                .into(),
                        );
                    } else {
                        let icon = item
                            .thumbnail
                            .as_ref()
                            .and_then(crate::drag::icon_from_handle);
                        if crate::drag::start(crate::drag::file_data(&item.path), icon, false) {
                            self.drag_started = true;
                        } else {
                            self.notice = Some(crate::fl!("image-drag-failed"));
                        }
                    }
                }
                Task::none()
            }
            Message::TrashCurrent => self.trash_current(),
            Message::TrashIfCurrent(path) => {
                if self.trash_target().as_deref() == Some(path.as_path()) {
                    self.trash_current()
                } else {
                    Task::none()
                }
            }
            Message::PictureSaved(path, index, source) => self.picture_saved(path, index, source),
            Message::LinkScrolling => {
                if self.split_view_active() {
                    self.reading.linked.enabled ^= true;
                }
                Task::none()
            }
            Message::ToggleSplitView => self.toggle_split_view(),
            Message::ToggleSplitOrientation(orientation) => {
                if self.split_view_active() && self.split_orientation == orientation {
                    self.toggle_split_view()
                } else {
                    self.open_split_view(orientation)
                }
            }
            Message::SetSplitOrientation(orientation) => {
                self.split_orientation = orientation;
                Task::none()
            }
            Message::SplitResized(drag) => {
                self.shell
                    .resize_split(drag, self.split_bounds.get().size());
                Task::none()
            }
            Message::SplitCanvas(event) => self.split_canvas_event(event),
            Message::Laser(event) => {
                self.chrome.context = None;
                self.shell
                    .apply_laser(event, ui::reading::shell::LaserMode::Reading);
                Task::none()
            }
            Message::OpenMenu(event) => {
                if let Some(request) = self.shell.apply_open_menu(event) {
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
            Message::FileChangedOnDisk => self.check_disk_change(),
            Message::LiveReloaded(index, generation, result) => {
                self.finish_live_reload(index, generation, result)
            }
            Message::Edit(edit) => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.edit(edit)
            }
            Message::PreviewRendered(index, load, generation, handle) => {
                self.on_preview_rendered(index, load, generation, handle)
            }
            Message::FrameAllocated(index, load, number, allocation) => {
                if let Some(shown) = self.loaded_shown_mut(index, load) {
                    shown.frames_pending.remove(&number);
                    if let Some(allocation) = allocation {
                        shown.frame_allocations.insert(number, allocation);
                    }
                }
                Task::none()
            }
            Message::PreviewAllocated(index, load, generation, allocation) => {
                if let Some(shown) = self.loaded_shown_mut(index, load)
                    && let Some(allocation) = allocation
                    && shown
                        .editor
                        .as_ref()
                        .is_some_and(|e| e.generation == generation)
                    && shown.preview.as_ref().is_none_or(|(g, _)| generation > *g)
                {
                    shown.pending_turns = 0;
                    shown.preview = Some((generation, allocation));
                }
                Task::none()
            }
            Message::FullRendered(index, load, generation, frame, thumbnail, handle) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                // Kept and saved at once; shown once on the GPU, which a
                // window out of sight may not get to soon.
                let saving = self.full_kept(index, generation, &frame, thumbnail);
                if self
                    .item_shown(index)
                    .is_none_or(|shown| shown.kept_generation != generation)
                {
                    // Newer edits are on their way: this one is never shown.
                    return saving;
                }
                let shown = allocate(handle.clone(), move |allocation| {
                    Message::FullAllocated(
                        index,
                        load,
                        generation,
                        frame.clone(),
                        handle.clone(),
                        allocation,
                    )
                });
                Task::batch([saving, shown])
            }
            Message::FullAllocated(index, load, generation, frame, handle, allocation) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                self.full_rendered(index, generation, frame, handle, allocation)
            }
            Message::AutosaveDue(index, generation) => self.autosave(index, generation),
            Message::Saved(index, generation, result) => self.on_saved(index, generation, result),
            Message::TogglePanel(panel) => self.on_toggle_panel(panel),
            Message::StartCrop
            | Message::TogglePlayback
            | Message::ApplyCrop
            | Message::CancelCrop
            | Message::Backdrop(_)
            | Message::Named(_)
            | Message::Tips(_)
            | Message::Pointer(_)
            | Message::MoreTips(_)
            | Message::CopyImage
            | Message::Copied(_, _)
            | Message::CopySvg
            | Message::Save
            | Message::Context(_)
            | Message::ContextDrill(_)
            | Message::FilmstripContext(_)
            | Message::FilmstripCopyImage(_)
            | Message::FilmstripEdit(_, _)
            | Message::AskRevert(_)
            | Message::CancelRevert => self.update_chrome(message),
            Message::ImageNamed(_)
            | Message::ImageRename
            | Message::ImageRenamed(_, _, _)
            | Message::RevealFile
            | Message::FilmstripReveal(_) => self.update_name(message),
            Message::Share => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.overflow = false;
                Task::none()
            }
            Message::ToggleSelecting => {
                if !self.selecting && !self.editable() {
                    return Task::none();
                }
                self.selecting = !self.selecting;
                if !self.selecting {
                    self.selection = None;
                }
                Task::none()
            }
            Message::SizeWidth(value) => {
                self.set_size_input(value, true);
                Task::none()
            }
            Message::SizeHeight(value) => {
                self.set_size_input(value, false);
                Task::none()
            }
            Message::KeepProportions(keep) => {
                self.keep_proportions = keep;
                Task::none()
            }
            Message::InspectorLoaded(index, details, writable_xmp, versions) => {
                if index == self.current
                    && !self.has_unsaved_metadata()
                    && self.metadata_running == 0
                {
                    self.inspector = Some(Inspector {
                        saving: None,
                        save_failed: false,
                        index,
                        keywords: details.keywords.join(", "),
                        description: details.description.clone().unwrap_or_default(),
                        details,
                        writable_xmp,
                        versions,
                    });
                }
                Task::none()
            }
            msg @ (Message::KeywordsChanged(_) | Message::DescriptionChanged(_)) => {
                if self.take_edit_access(self.current)
                    && let Some(inspector) = &mut self.inspector
                {
                    inspector.save_failed = false;
                    match msg {
                        Message::KeywordsChanged(v) => inspector.keywords = v,
                        Message::DescriptionChanged(v) => inspector.description = v,
                        _ => {}
                    }
                }
                Task::none()
            }
            Message::SaveMetadata if self.metadata_running > 0 => Task::none(),
            Message::SaveMetadata => {
                let Some(inspector) = self
                    .inspector
                    .as_ref()
                    .filter(|inspector| inspector.index == self.current && inspector.writable_xmp)
                else {
                    return Task::none();
                };
                let (description, keywords) = caption(&inspector.description, &inspector.keywords);
                let submitted = (inspector.description.clone(), inspector.keywords.clone());
                let task = self.metadata_edit(move |bytes| {
                    metadata::set_description_and_keywords(bytes, description.as_deref(), &keywords)
                        .map_err(|error| error.describe())
                });
                if let Some(i) = &mut self.inspector {
                    i.save_failed = self.metadata_running == 0;
                    i.saving = (!i.save_failed).then_some(submitted);
                }
                task
            }
            Message::RemoveLocation if self.metadata_running > 0 => Task::none(),
            Message::RemoveLocation => self.metadata_edit(|bytes| {
                metadata::remove_location(bytes).map_err(|error| error.describe())
            }),
            Message::MetadataSaved(load, result) => {
                self.metadata_running = self.metadata_running.saturating_sub(1);
                if let Some(i) = &mut self.inspector
                    && self.items[i.index].load == load
                    && let Some((description, keywords)) = i.saving.take()
                {
                    i.save_failed = result.is_err();
                    if result.is_ok() {
                        // Acknowledge only what was submitted, preserving later typing.
                        (i.details.description, i.details.keywords) =
                            caption(&description, &keywords);
                        if i.description == description {
                            i.description = i.details.description.clone().unwrap_or_default();
                        }
                        if i.keywords == keywords {
                            i.keywords = i.details.keywords.join(", ");
                        }
                    }
                }
                match result {
                    Ok(()) => {
                        if let Some(index) = self.items.iter().position(|item| item.load == load) {
                            self.items[index].metadata_revision += 1;
                            if let Some(file) = self.shared_files.get_mut(&index) {
                                file.publish(());
                            }
                        }
                    }
                    Err(error) => {
                        self.notice = Some(error);
                    }
                }
                self.refresh_inspector()
            }
            Message::RevertTo => self.show_versions(),
            Message::VersionsListed(load, versions) => {
                use reading::versions::Sheet;
                if self.chrome.versions == Some(Sheet::Listing)
                    && self.items[self.current].load == load
                {
                    self.chrome.versions = Some(Sheet::Choosing(versions));
                }
                Task::none()
            }
            Message::Revert(version) => {
                self.chrome.revert = None;
                let task = self.revert_version(version);
                if let Some(sheet) = &mut self.chrome.versions
                    && self.restoring.is_some()
                {
                    *sheet = reading::versions::Sheet::Reverting;
                }
                task
            }
            Message::VersionRestored(index, load, result) => {
                self.on_version_restored(index, load, result)
            }
            Message::Reverted(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                    return Task::none();
                }
                // Reload from disk and start editing afresh.
                self.items[self.current].state = ItemState::Waiting;
                self.items[self.current].reloading_after_revert = true;
                self.items[self.current].early = None;
                self.selection = None;
                Task::batch([self.load_next(), self.refresh_inspector()])
            }
            Message::ToggleOverflow => {
                self.reading.close_panel();
                self.chrome.name = None;
                self.chrome.context = None;
                self.chrome.clear_more_tools();
                self.overflow = !self.overflow;
                self.open_menu.close();
                Task::none()
            }
            Message::Print => {
                self.overflow = false;
                self.chrome.context = None;
                self.print()
            }
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::CloseOverflow => {
                self.chrome.clear_more_tools();
                self.overflow = false;
                self.open_menu.close();
                Task::none()
            }
            Message::PanelResized(drag) => {
                self.panel_width.drag_left_edge(drag);
                Task::none()
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::Export => {
                self.overflow = false;
                self.chrome.context = None;
                self.export()
            }
            Message::ExportTargetFor(index, load, result) => {
                self.export_picker_open = self.export_picker_open.saturating_sub(1);
                if index != self.current || self.items[index].load != load {
                    return Task::none();
                }
                self.update(Message::ExportTarget(result))
            }
            Message::ExportTarget(Ok(Some(chosen))) => self.on_export_target(chosen),
            Message::ExportFormat(format) => self.on_export_format(format),
            Message::ExportChoose => {
                if let Some(choice) = &mut self.export_choice {
                    choice.open = false;
                }
                self.open_export_dialog(None, None)
            }
            Message::ExportAsIs => match self.pending_export.take() {
                Some(pending) => self.run_export(pending),
                None => Task::none(),
            },
            Message::ExportChooseAgain => match self.pending_export.take() {
                Some(pending) => self.open_export_dialog(
                    pending
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                    pending.path.parent().map(Path::to_path_buf),
                ),
                None => Task::none(),
            },
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(index, generation, result) => {
                self.exports_running = self.exports_running.saturating_sub(1);
                self.exported(index, generation, result);
                Task::none()
            }
        }
    }

    fn loaded_shown_mut(&mut self, index: usize, load: u64) -> Option<&mut Shown> {
        let item = self.items.get_mut(index).filter(|i| i.load == load)?;
        match &mut item.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    fn set_export_dimension(&mut self, raw: String, is_width: bool) {
        let clean: String = raw.chars().filter(|c| c.is_ascii_digit()).take(5).collect();
        let ratio = self.shown().and_then(|s| s.image.svg.as_ref()).map(|svg| {
            let (w, h) = svg.size();
            let (num, den) = if is_width { (h, w) } else { (w, h) };
            if den > 0.0 { num / den } else { 1.0 }
        });
        if let Some(choice) = &mut self.export_choice {
            let (primary, other) = if is_width {
                (&mut choice.custom_width, &mut choice.custom_height)
            } else {
                (&mut choice.custom_height, &mut choice.custom_width)
            };
            *primary = clean.clone();
            if choice.lock_aspect
                && let (Ok(v), Some(r)) = (clean.parse::<u32>(), ratio)
                && v > 0
            {
                *other = ((v as f32 * r).round().max(1.0) as u32).to_string();
            }
        }
    }

    fn set_size_input(&mut self, value: String, is_width: bool) {
        if is_width {
            self.size_input.0 = value.clone();
        } else {
            self.size_input.1 = value.clone();
        }
        if self.keep_proportions
            && let (Ok(parsed), Some(size)) =
                (value.trim().parse::<u32>(), self.items[self.current].size)
        {
            if is_width {
                self.size_input.1 = editor::proportional(size, Some(parsed), None).1.to_string();
            } else {
                self.size_input.0 = editor::proportional(size, None, Some(parsed)).0.to_string();
            }
        }
    }
}
