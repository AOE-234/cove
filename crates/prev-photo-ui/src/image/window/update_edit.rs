use super::*;

impl ImageWindow {
    pub(super) fn on_preview_rendered(
        &mut self,
        index: usize,
        load: u64,
        generation: u64,
        handle: Option<Handle>,
    ) -> Task<Message> {
        if self.items.get(index).is_none_or(|item| item.load != load) {
            return Task::none();
        }
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        shown.preview_running = false;
        let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
        let wanted = std::mem::take(&mut shown.preview_wanted);
        let show = if generation == latest
            && let Some(handle) = handle
        {
            allocate(handle, move |allocation| {
                Message::PreviewAllocated(index, load, generation, allocation)
            })
        } else {
            Task::none()
        };
        let next = if wanted {
            self.render_preview(index)
        } else {
            Task::none()
        };
        Task::batch([show, next])
    }

    pub(super) fn on_saved(
        &mut self,
        index: usize,
        generation: u64,
        result: Result<(), String>,
    ) -> Task<Message> {
        let operations = self
            .saves_running
            .iter()
            .position(|&(i, g, _)| (i, g) == (index, generation))
            .map(|at| self.saves_running.remove(at).2);
        if let Some(item) = self.items.get_mut(index) {
            item.save_failed = result.is_err();
        }
        match result {
            Ok(()) => {
                if operations.is_some()
                    && let Some(file) = self.shared_files.get_mut(&index)
                {
                    file.publish(());
                }
                let mut photo_saved = true;
                if let Some(editor) = self
                    .shown_mut(index)
                    .and_then(|shown| shown.editor.as_mut())
                {
                    editor.saved(generation, operations);
                    photo_saved = editor.is_saved();
                }
                // Only take down the failed-save notice when the photo
                // that failed has now saved cleanly through its latest
                // edit, never when a different photo saves.
                if photo_saved
                    && let Some(item) = self.items.get(index)
                    && self
                        .save_failed_notice
                        .as_ref()
                        .is_some_and(|(failed_path, _)| *failed_path == item.path)
                    && let Some((_, failed)) = self.save_failed_notice.take()
                    && self.notice.as_ref() == Some(&failed)
                {
                    self.notice = None;
                }
                // Written through: later edits wait the autosave's
                // time again, as File > Share leaves the window open.
                if self.unsaved().next().is_none() && self.pending_edits.is_empty() {
                    self.flushing = false;
                }
                let refresh = self.refresh_inspector();
                let later = self.shown_mut(index).and_then(|shown| {
                    let editor = shown.editor.as_ref()?;
                    (!editor.is_saved()
                        && shown
                            .edited
                            .as_ref()
                            .is_some_and(|_| shown.kept_generation == editor.generation))
                    .then_some(editor.generation)
                });
                let save =
                    later.map_or_else(Task::none, |generation| self.autosave(index, generation));
                Task::batch([refresh, save])
            }
            Err(error) => {
                self.save_failed_notice = self
                    .items
                    .get(index)
                    .map(|item| (item.path.clone(), error.clone()));
                self.notice = Some(error);
                // A full-size drawing that stopped reports here too.
                self.full_ended(index, generation)
            }
        }
    }

    pub(super) fn on_version_restored(
        &mut self,
        index: usize,
        load: u64,
        result: Result<(), String>,
    ) -> Task<Message> {
        if self.restoring != Some((index, load)) {
            return Task::none();
        }
        self.restoring = None;
        self.select_after_save = None;
        self.chrome.versions = None;
        self.metadata_running = self.metadata_running.saturating_sub(1);
        if let Err(error) = result {
            self.notice = Some(error);
            return Task::none();
        }
        if let Some(item) = self.items.get_mut(index).filter(|item| item.load == load) {
            item.metadata_revision += 1;
            if let Some(file) = self.shared_files.get_mut(&index) {
                file.publish(());
            }
            item.reload_after_revert();
            if index == self.current {
                self.last_shown = None;
                self.color = ColorAdjust::default();
                self.cancel_crop();
            }
        }
        Task::batch([self.load_next(), self.refresh_inspector()])
    }

    pub(super) fn edit(&mut self, edit: Edit) -> Task<Message> {
        self.edit_at(self.current, edit)
    }

    pub(super) fn photo_changed(&mut self, index: usize) {
        // No pixels were edited. Leave live reload free to show the new file.
        self.notice = Some(self.changed_words(index));
    }

    fn changed_words(&self, index: usize) -> String {
        crate::fl!(
            "image-save-failed",
            path = self.items[index].path.display().to_string(),
            error = "the file changed on disk"
        )
    }

    pub(in super::super) fn edit_at(&mut self, index: usize, edit: Edit) -> Task<Message> {
        let is_current = index == self.current;
        if is_current
            && self.item_is_svg(index)
            && matches!(edit, Edit::RotateLeft | Edit::RotateRight)
        {
            if !self.can_rotate() {
                return Task::none();
            }
            let center = self.zoomed_center();
            let turns = if matches!(edit, Edit::RotateRight) {
                1
            } else {
                3
            };
            let Some(shown) = self.shown_mut(index) else {
                return Task::none();
            };
            shown.turn_by(turns);
            shown.image.svg = shown
                .image
                .svg
                .as_ref()
                .map(|svg| svg.with_turns(shown.pending_turns));
            std::mem::swap(&mut shown.image.width, &mut shown.image.height);
            shown.shown_generation += 1;
            for slot in 0..2 {
                shown.discard_svg_tile(slot);
            }
            self.items[index].size = Some((shown.image.width, shown.image.height));
            return self.after_turn(turns, center);
        }
        if index >= self.items.len() || !self.take_edit_access(index) {
            return Task::none();
        }
        if matches!(
            edit,
            Edit::RotateLeft | Edit::RotateRight | Edit::FlipHorizontal | Edit::FlipVertical
        ) && !self.item_decoded(index)
        {
            if !self.can_queue_turn(index) {
                return Task::none();
            }
            let item = &self.items[index];
            let Ok(identity) = prev_store::atomic::FileIdentity::of_path(&item.path) else {
                self.photo_changed(index);
                return Task::none();
            };
            // A fitted preview or an earlier full decode may already identify
            // the picture the reader saw. Refuse a replacement in its place.
            if item
                .known_revision
                .iter()
                .chain(
                    item.fitted
                        .as_ref()
                        .and_then(|fitted| fitted.revision.as_ref()),
                )
                .any(|revision| revision.snapshot().as_ref() != Some(&identity))
            {
                self.photo_changed(index);
                return Task::none();
            }
            self.pending_edits.push((index, edit, identity));
            return self.load_item_now(index);
        }
        if self.item_is_marked(index) {
            self.notice = Some(crate::fl!("image-marked-no-edit"));
            return Task::none();
        }
        if !self.item_editable(index) {
            if is_current {
                self.cancel_crop();
            }
            // A queued turn can predate the discovery that this is an animation.
            if self
                .item_shown(index)
                .is_some_and(|shown| shown.image.frames.len() > 1)
            {
                self.notice = Some(crate::fl!("image-cannot-edit"));
            }
            return Task::none();
        }
        if is_current {
            match edit {
                Edit::Color(adjust) => self.color = adjust,
                Edit::ResetColor => self.color = ColorAdjust::default(),
                _ => {}
            }
        }
        // Drop any pre-edit fitted neighbor copy so edited pixels always win.
        self.items[index].fitted = None;
        if is_current {
            self.last_shown = None;
        }
        let finer = self.finer();
        let selection = if is_current { self.selection } else { None };
        let center = is_current.then(|| self.zoomed_center()).flatten();
        let size_input = self.size_input.clone();
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if shown.editor.is_none() {
            let full = shown
                .image
                .full
                .clone()
                .expect("editable images have pixels");
            shown.editor = Some(Editor::from_pixels(
                (shown.image.width, shown.image.height),
                full,
                Duration::ZERO,
            ));
        }
        let editor = shown.editor.as_mut().expect("editor was just created");
        let size = editor.output_size();
        let push = |editor: &mut Editor, op| {
            editor.change(|stack| {
                stack.push(op);
                true
            })
        };
        let set_color = |editor: &mut Editor, adjust| {
            editor.change(|stack| {
                if stack.current_color() == adjust {
                    return false;
                }
                stack.set_color(adjust);
                true
            })
        };
        let previous = editor.stack.operations().last().copied();
        let changed = match edit {
            Edit::RotateLeft => push(editor, Operation::Rotate(3)),
            Edit::RotateRight => push(editor, Operation::Rotate(1)),
            Edit::FlipHorizontal => push(editor, Operation::FlipHorizontal),
            Edit::FlipVertical => push(editor, Operation::FlipVertical),
            Edit::Crop => {
                match selection.and_then(|selection| editor::selection_to_crop(selection, size)) {
                    Some(crop) => push(editor, Operation::Crop(crop)),
                    None => {
                        self.notice = Some(crate::fl!("image-crop-needs-selection"));
                        return Task::none();
                    }
                }
            }
            Edit::Undo => editor.change(|stack| stack.undo()),
            Edit::Redo => editor.change(|stack| stack.redo()),
            Edit::Sharpen(settings) => editor.change(|stack| stack.sharpen(settings)),
            Edit::ColorCommitted => true,
            Edit::Color(adjust) | Edit::Apply(Operation::Color(adjust)) => {
                set_color(editor, adjust)
            }
            Edit::Apply(operation) => push(editor, operation),
            Edit::ResetColor => set_color(editor, ColorAdjust::default()),
            Edit::ApplySize => {
                let parsed = (
                    size_input.0.trim().parse::<u32>(),
                    size_input.1.trim().parse::<u32>(),
                );
                let (Ok(width), Ok(height)) = parsed else {
                    self.notice = Some(crate::fl!("image-size-needed"));
                    return Task::none();
                };
                if (width, height) == size
                    || width == 0
                    || height == 0
                    || width > 65_535
                    || height > 65_535
                {
                    return Task::none();
                }
                if !prev_image::decode::frame_fits(width, height) {
                    self.notice = Some(crate::fl!("error-image-too-large"));
                    return Task::none();
                }
                push(editor, Operation::Resize { width, height })
            }
        };
        if !changed {
            return Task::none();
        }
        // Show what was chosen, not the picture as it was.
        if let Some(open) = &mut self.chrome.sharpen {
            open.state.before = false;
        }
        let shown = self.shown_mut(index).expect("just edited");
        let editor = shown.editor.as_mut().expect("just edited");
        if !matches!(edit, Edit::Undo | Edit::Redo | Edit::ColorCommitted) {
            let ops = editor.stack.operations();
            let name = match ops.last().expect("changed image operation") {
                Operation::Rotate(_) => "rotate",
                Operation::FlipHorizontal | Operation::FlipVertical => "flip",
                Operation::Crop(_) => "crop",
                Operation::Resize { .. } => "resize",
                Operation::Sharpen(_) => "sharpen",
                Operation::Color(_) => "adjust-color",
            };
            editor.labels.truncate(ops.len() - 1);
            editor.labels.push(prev_chrome::undo::Label::Step(name));
        }
        if matches!(edit, Edit::Color(_)) {
            return self.render_preview(index);
        }
        let turns = match (edit, previous, editor.stack.operations().last()) {
            (Edit::Undo, Some(Operation::Rotate(n)), _) => (4 - n % 4) % 4,
            (
                Edit::RotateLeft | Edit::RotateRight | Edit::Redo | Edit::Apply(_),
                _,
                Some(Operation::Rotate(n)),
            ) => *n % 4,
            _ => 0,
        };
        let output = editor.output_size();
        let wants_preview = editor.wants_preview();
        shown.turn_by(turns);
        self.items[index].size = Some(output);
        if is_current {
            if output != size {
                self.refresh_size_input();
            }
            // Finer pixels, the same photo: it stays as large as it was.
            let grown = self.finer() / finer;
            let split = self.split_pane.as_mut().map(|pane| &mut pane.fit);
            for fit in std::iter::once(&mut self.fit).chain(split) {
                if let Fit::Zoom(zoom) = fit {
                    *zoom /= grown;
                }
            }
        }
        if is_current
            && matches!(
                edit,
                Edit::Crop
                    | Edit::RotateLeft
                    | Edit::RotateRight
                    | Edit::Undo
                    | Edit::Redo
                    | Edit::Apply(_)
            )
        {
            self.selection = None;
            self.selecting = false;
        }
        if is_current
            && matches!(
                edit,
                Edit::Undo | Edit::Redo | Edit::Apply(Operation::Color(_))
            )
        {
            self.color = self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .map_or_else(ColorAdjust::default, |editor| editor.stack.current_color());
        }
        let view = if !is_current {
            Task::none()
        } else {
            self.after_turn(turns, center)
        };
        // A turn can draw the resident pixels directly, without a smaller preview.
        let preview = if turns == 0 && wants_preview {
            self.render_preview(index)
        } else {
            Task::none()
        };
        Task::batch([preview, self.render_full(index), view])
    }

    fn after_turn(&mut self, turns: u8, center: Option<(f32, (f32, f32))>) -> Task<Message> {
        if turns != 0 && !self.chrome.search.hits.is_empty() {
            self.chrome.search.after_turn = Some(self.chrome.search.current);
        }
        if turns != 0
            && let Some((_, (x, y))) = center
        {
            self.zoom_anchor = None;
            self.pending_scroll_to = None;
            let fraction = match turns {
                1 => (1. - y, x),
                2 => (1. - x, 1. - y),
                _ => (y, 1. - x),
            };
            self.center_photo(fraction)
        } else {
            self.schedule()
        }
    }

    pub(super) fn render_preview(&mut self, index: usize) -> Task<Message> {
        let Some(load) = self.items.get(index).map(|i| i.load) else {
            return Task::none();
        };
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let Some(editor) = &shown.editor else {
            return Task::none();
        };
        if shown.preview_running {
            shown.preview_wanted = true;
            return Task::none();
        }
        shown.preview_running = true;
        let generation = editor.generation;
        let job = editor.render_preview();
        let profile = shown.image.profile.clone();
        Task::perform(
            spawn(move || {
                let frame = job()?;
                Some(into_frame_handle(
                    profile.and_then(|p| p.convert(&frame)).unwrap_or(frame),
                ))
            }),
            move |result| Message::PreviewRendered(index, load, generation, result.ok().flatten()),
        )
    }

    /// Draws the edits at full size, for saving. Only one drawing runs at a
    /// time: edits made meanwhile are drawn together once it ends.
    pub(super) fn render_full(&mut self, index: usize) -> Task<Message> {
        let Some(load) = self.items.get(index).map(|i| i.load) else {
            return Task::none();
        };
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let Some(editor) = shown.editor.as_ref() else {
            return Task::none();
        };
        let generation = editor.generation;
        if let Some(drawing) = shown.full_rendering {
            shown.full_wanted = drawing != generation;
            return Task::none();
        }
        let job = editor.render_latest();
        let profile = shown.image.profile.clone();
        shown.full_rendering = Some(generation);
        Task::perform(
            spawn(move || {
                let frame = Arc::new(job()?);
                let display = profile.and_then(|p| p.convert(&frame));
                let thumbnail = thumbnail_of(display.as_ref().unwrap_or(&frame));
                let handle = display.map_or_else(
                    || {
                        rgba_handle(
                            frame.width,
                            frame.height,
                            Bytes::from_owner(SharedPixels(frame.clone())),
                        )
                    },
                    into_frame_handle,
                );
                Some((frame, thumbnail, handle))
            }),
            move |result| match result {
                Ok(Some((frame, thumbnail, handle))) => {
                    Message::FullRendered(index, load, generation, frame, thumbnail, handle)
                }
                Ok(None) => Message::FullStopped(index, load, generation),
                Err(_) => Message::FullFailed(
                    index,
                    load,
                    generation,
                    crate::fl!("image-rendering-stopped"),
                ),
            },
        )
    }

    /// A full-size drawing ended, finished or not. Edits that waited for it
    /// are drawn next, so none is ever left out of the file.
    pub(super) fn full_ended(&mut self, index: usize, generation: u64) -> Task<Message> {
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if shown.full_rendering != Some(generation) {
            return Task::none();
        }
        shown.full_rendering = None;
        if std::mem::take(&mut shown.full_wanted) {
            self.render_full(index)
        } else {
            Task::none()
        }
    }

    /// Keeps a finished full-size render as the edited image, which the
    /// autosave writes.
    pub(super) fn full_kept(
        &mut self,
        index: usize,
        generation: u64,
        frame: &Arc<Frame>,
        thumbnail: Handle,
    ) -> Task<Message> {
        let next = self.full_ended(index, generation);
        let Some(shown) = self.shown_mut(index) else {
            return next;
        };
        let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
        if generation != latest {
            return next;
        }
        shown.edited = Some(Arc::clone(frame));
        shown.kept_generation = generation;
        self.items[index].thumbnail = Some(thumbnail);
        self.items[index].size = Some((frame.width, frame.height));
        if self.flushing {
            return self.autosave(index, generation);
        }
        Task::perform(
            crate::bg::delay(crate::autosave_delay(AUTOSAVE_DELAY)),
            move |_| Message::AutosaveDue(index, generation),
        )
    }

    /// Swaps in a finished full-size render once it is on the GPU, so the
    /// view never shows a frame without an image.
    pub(super) fn full_rendered(
        &mut self,
        index: usize,
        generation: u64,
        frame: Arc<Frame>,
        handle: Handle,
        allocation: Option<Allocation>,
    ) -> Task<Message> {
        let item = &mut self.items[index];
        let ItemState::Loaded(shown) = &mut item.state else {
            return Task::none();
        };
        let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
        if generation != latest {
            return Task::none();
        }
        if let Some(thumbnail) = &item.thumbnail {
            shown.image.thumbnail = thumbnail.clone();
        }
        let pixels = Bytes::from_owner(SharedPixels(frame.clone()));
        let handle = allocation
            .as_ref()
            .map_or(handle, |allocation| allocation.handle().clone());
        shown.full_allocation = allocation;
        shown.image.width = frame.width;
        shown.image.height = frame.height;
        shown.image.frames = vec![(handle, Duration::ZERO)];
        shown.image.full = Some(pixels);
        shown.levels.clear();
        shown.levels_pending.clear();
        shown.reduced = None;
        shown.pending_turns = 0;
        shown.shown_generation = generation;
        self.schedule()
    }

    pub(super) fn autosave(&mut self, index: usize, generation: u64) -> Task<Message> {
        let Some(item) = self.items.get(index) else {
            return Task::none();
        };
        let path = item.path.clone();
        let Source::Raster(format) = item.source else {
            return Task::none();
        };
        let ItemState::Loaded(shown) = &item.state else {
            return Task::none();
        };
        let (Some(editor), Some(frame)) = (&shown.editor, &shown.edited) else {
            return Task::none();
        };
        if editor.generation != generation
            || editor.is_saved()
            || self
                .saves_running
                .iter()
                .any(|(running, ..)| *running == index)
        {
            return Task::none();
        }
        if let Some(warning) = shown.image.copy_warning() {
            self.notice = Some(warning);
            return Task::none();
        }
        let Some(save_format) = SaveFormat::for_saving(format, false) else {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.notice = Some(match crate::shortcuts::label(Action::Export) {
                Some(keys) => crate::fl!("image-cannot-save-format", name = name, keys = keys),
                None => crate::fl!("image-cannot-save-format-unbound", name = name),
            });
            return Task::none();
        };
        // A save that cannot start has failed: closing then asks.
        let Some(revision) = shown.image.revision.clone() else {
            let changed = self.changed_words(index);
            return self.on_saved(index, generation, Err(changed));
        };
        if self
            .shared_files
            .get(&index)
            .is_some_and(|file| !file.acquire())
        {
            let elsewhere = siblings::EDITED_IN_ANOTHER_TAB.into();
            return self.on_saved(index, generation, Err(elsewhere));
        }
        let keep_original = !editor.original_kept;
        let frame = Arc::clone(frame);
        self.saves_running
            .push((index, generation, editor.stack.operations().to_vec()));
        Task::perform(
            spawn(move || {
                editor::save_revision(&revision, &path, &frame, save_format, keep_original)
            }),
            move |result| {
                Message::Saved(
                    index,
                    generation,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-saving-stopped"))),
                )
            },
        )
    }

    pub(super) fn metadata_edit(
        &mut self,
        edit: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Task<Message> {
        if !self.take_edit_access(self.current) {
            return Task::none();
        }
        if self
            .restoring
            .is_some_and(|(index, _)| index == self.current)
        {
            return Task::none();
        }
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        let index = self.current;
        let load = self.items[index].load;
        let path = self.items[index].path.clone();
        let Some(revision) = self.shown().and_then(|shown| shown.image.revision.clone()) else {
            return Task::none();
        };
        let keep_original = self
            .shown()
            .and_then(|shown| shown.editor.as_ref())
            .is_none_or(|editor| !editor.original_kept);
        // Closing and quitting wait for it.
        self.metadata_running += 1;
        Task::perform(
            spawn(move || revision.write(&path, keep_original, None, edit)),
            move |result| {
                Message::MetadataSaved(
                    load,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-saving-stopped"))),
                )
            },
        )
    }

    pub(super) fn revert_version(&mut self, version: Version) -> Task<Message> {
        if !self.can_revert() || !self.take_edit_access(self.current) {
            return Task::none();
        }
        let index = self.current;
        let item = &self.items[index];
        let load = item.load;
        let path = item.path.clone();
        let Some(revision) = self.shown().and_then(|shown| shown.image.revision.clone()) else {
            return Task::none();
        };
        self.restoring = Some((index, load));
        self.metadata_running += 1;
        Task::perform(
            spawn(move || {
                let store = VersionStore::default_location()
                    .ok_or_else(|| crate::fl!("image-no-version-store"))?;
                let bytes = store.offered_contents(&path, &version).map_err(|error| {
                    crate::fl!("image-revert-failed", error = error.to_string())
                })?;
                revision.write(&path, true, None, |_| Ok(bytes))
            }),
            move |result| {
                Message::VersionRestored(
                    index,
                    load,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-reverting-stopped"))),
                )
            },
        )
    }

    pub(super) fn refresh_inspector(&mut self) -> Task<Message> {
        if self.panel != Some(Panel::Inspector) {
            return Task::none();
        }
        let index = self.current;
        // Nothing is known of a photo that is still loading. It asks again
        // when it is there.
        if matches!(
            self.items[index].state,
            ItemState::Waiting | ItemState::Loading
        ) {
            return Task::none();
        }
        let (path, load) = (self.items[index].path.clone(), self.items[index].load);
        let revision = self.shown().and_then(|s| s.image.revision.clone());
        Task::perform(
            spawn(move || {
                let bytes = revision.and_then(|r| r.read(&path)).unwrap_or_default();
                let versions = VersionStore::default_location()
                    .map(|store| store.offered(&path))
                    .unwrap_or_default();
                (
                    metadata::read(&bytes),
                    metadata::supports_xmp(bytes),
                    versions,
                )
            }),
            move |result| {
                let (details, writable, versions) =
                    result.unwrap_or_else(|_| (metadata::read(&[]), false, Vec::new()));
                Message::InspectorRead(index, load, details, writable, versions)
            },
        )
    }
}
