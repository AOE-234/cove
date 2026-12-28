use super::*;

/// Something the reader made that its file will not get, as it stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Unkept {
    /// Edits of the photo at this index, up to this generation.
    Picture(usize, u64),
    /// Edits chosen before the photo at this index turned out not to open.
    Unopened(usize),
    /// The description and keywords typed for the current photo.
    Details(String, String),
}

impl ImageWindow {
    /// The current image's size with every edit made so far, before the
    /// edits are drawn.
    pub fn edited_size(&self) -> Option<(u32, u32)> {
        let item = self.items.get(self.current)?;
        item.size
            .or_else(|| self.shown_image().map(|image| (image.width, image.height)))
    }

    /// Exports the current image, with its edits and any markup, to
    /// `path` in `format`; an SVG drawing is drawn at `scale` pixels a
    /// point. The window answers with [`Message::Exported`].
    pub fn export_to(
        &mut self,
        path: PathBuf,
        format: SaveFormat,
        choice: &str,
        scale: Option<f32>,
    ) -> Task<Message> {
        self.run_export(PendingExport {
            path: prev_store::atomic::ExportTarget::capture(path),
            format,
            format_choice: choice.to_owned(),
            scale,
            exact_size: None,
            svg_background: None,
        })
    }

    /// The colour adjustments of the current image, as its sliders show.
    pub fn color(&self) -> ColorAdjust {
        self.color
    }

    /// The format the current image is saved in, when prev can save it
    /// in place.
    pub fn save_format(&self) -> Option<SaveFormat> {
        match (self.items.get(self.current)?.source, self.shown()) {
            (Source::Raster(format), Some(shown)) => shown.image.saves_as(format),
            (Source::Raster(format), None) => SaveFormat::for_saving(format, false),
            (Source::Svg, _) => None,
        }
    }

    pub fn has_unsaved_metadata(&self) -> bool {
        self.inspector.as_ref().is_some_and(|i| {
            i.index == self.current
                && (i.description != i.details.description.as_deref().unwrap_or_default()
                    || i.keywords != i.details.keywords.join(", "))
        })
    }

    /// Whether the Inspector's fields take typing: not for a file that cannot
    /// hold it, though words typed already stay to be copied or changed.
    pub(super) fn details_take_typing(&self) -> bool {
        self.inspector.as_ref().is_some_and(|i| i.writable_xmp) || self.has_unsaved_metadata()
    }

    pub fn show_unsaved_metadata_notice(&mut self) {
        self.notice = Some(crate::fl!("reading-save-metadata-first"));
    }

    /// Always recheck the file for a share, drag, or other file action.
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        let mut status = self.held_share_status();
        status.stale |= self.file_on_disk() != OnDisk::Same;
        status
    }

    pub(super) fn file_on_disk(&self) -> OnDisk {
        let revision = self.shown().and_then(|shown| shown.image.revision.as_ref());
        revision.map_or(OnDisk::Same, |revision| {
            revision.on_disk(self.current_path())
        })
    }

    /// Why the file cannot be renamed or handed on now.
    pub(super) fn file_refusal(&self) -> Option<String> {
        match self.file_on_disk() {
            OnDisk::Busy => Some(crate::fl!("rename-still-saving")),
            OnDisk::Same if !self.held_share_status().stale => None,
            _ => Some(crate::fl!("rename-changed")),
        }
    }

    /// For repainting menus only. A transfer must call share_status.
    pub fn held_share_status(&self) -> crate::share_macos::ShareStatus {
        // Until decode confirms the file and its editability, Share cannot
        // promise to write these edits or offer the original without them.
        if self.pending_edits.iter().any(|(i, ..)| *i == self.current)
            || self
                .shared_files
                .get(&self.current)
                .is_some_and(|file| file.another_writer())
        {
            return crate::share_macos::ShareStatus {
                draft: true,
                ..Default::default()
            };
        }
        let editor = self.shown().and_then(|s| s.editor.as_ref());
        crate::share_macos::ShareStatus {
            edited: editor.map_or(0, |e| e.generation),
            saved: editor.map_or(0, |e| {
                if e.is_saved() && !self.saves_running.iter().any(|&(i, ..)| i == self.current) {
                    e.generation
                } else {
                    e.saved_generation
                }
            }),
            draft: self.turned_svg(self.current)
                || self.has_unsaved_metadata()
                || self.arrives_at(self.current)
                || self.markup().is_some_and(|markup| {
                    // Markup counts as missing from the file even once
                    // exported, as the export may have gone to another file.
                    markup.has_content()
                }),
            stale: !self.current_file_available(),
        }
    }

    /// The images whose edits the file lacks and prev can write in place,
    /// with their edits' generation and whether their full-size image is
    /// drawn for it. Edits to a format prev cannot write are left out, as
    /// before: the reader was told at the edit to export them.
    pub(super) fn unsaved(&self) -> impl Iterator<Item = (usize, u64, bool)> + '_ {
        self.unsaved_rendering()
            .map(|(index, generation, drawn, _)| (index, generation, drawn))
    }

    /// The same, with whether a full-size render for those edits is under
    /// way, or next: a colour changed with the keyboard shows only a preview, and
    /// nothing draws the full-size image until something asks.
    pub(super) fn unsaved_rendering(&self) -> impl Iterator<Item = (usize, u64, bool, bool)> + '_ {
        self.items.iter().enumerate().filter_map(|(index, item)| {
            let Source::Raster(format) = item.source else {
                return None;
            };
            let ItemState::Loaded(shown) = &item.state else {
                return None;
            };
            let editor = shown.editor.as_ref().filter(|editor| !editor.is_saved())?;
            shown.image.saves_as(format)?;
            Some((
                index,
                editor.generation,
                shown.kept_generation == editor.generation,
                shown
                    .full_rendering
                    .is_some_and(|drawing| drawing == editor.generation || shown.full_wanted),
            ))
        })
    }

    /// How far the files are from holding every edit the window shows. A
    /// photo that could not be opened has lost the edits queued for it.
    pub fn save_state(&self) -> crate::saving::SaveState {
        use crate::saving::SaveState;
        if self.chrome.rename_target.is_some()
            || self.exports_running > 0
            || !self.saves_running.is_empty()
            || self.metadata_running > 0
            || !self.pending_edits.is_empty()
            || (self.arriving() && !self.closes_without)
        {
            return SaveState::Saving;
        }
        // One that failed never answers for the others: they are written first.
        let unkept = self.unkept();
        let mut state = match self.typed_details() {
            Some(typed) if !unkept.contains(&typed) => SaveState::Owed,
            _ => SaveState::Saved,
        };
        for (index, _, drawn, rendering) in self.unsaved_rendering() {
            if self.items[index].save_failed {
                continue;
            }
            if drawn || !rendering {
                // Written, or drawn full size then written, when flushed.
                state = SaveState::Owed;
            } else if state == SaveState::Saved {
                // Its full-size image is being drawn, then written at once.
                state = SaveState::Saving;
            }
        }
        if state == SaveState::Saved && self.save_failed() {
            return SaveState::Failed;
        }
        if state == SaveState::Saved && self.copies.any() {
            return SaveState::Saving;
        }
        state
    }

    /// Whether an edit could not be written, and closing without it was not
    /// chosen.
    pub fn save_failed(&self) -> bool {
        self.unkept()
            .iter()
            .any(|lost| !self.discarded.contains(lost))
    }

    /// The edits the last try could not write, and those prev cannot write.
    pub(super) fn unkept(&self) -> Vec<Unkept> {
        let photos = self.items.iter().enumerate().filter_map(|(index, item)| {
            let shown = match &item.state {
                ItemState::Failed(_) => return item.save_failed.then_some(Unkept::Unopened(index)),
                ItemState::Loaded(shown) => shown,
                _ => return None,
            };
            let Source::Raster(format) = item.source else {
                return None;
            };
            let editor = shown.editor.as_ref().filter(|editor| !editor.is_saved())?;
            let lost = if shown.image.saves_as(format).is_some() {
                item.save_failed
            } else {
                shown.exported_generation < editor.generation
            };
            lost.then_some(Unkept::Picture(index, editor.generation))
        });
        let details = self.typed_details().filter(|_| {
            self.inspector
                .as_ref()
                .is_some_and(|i| i.save_failed || !i.writable_xmp)
        });
        photos.chain(details).collect()
    }

    fn typed_details(&self) -> Option<Unkept> {
        let inspector = self
            .inspector
            .as_ref()
            .filter(|_| self.has_unsaved_metadata())?;
        Some(Unkept::Details(
            inspector.description.clone(),
            inspector.keywords.clone(),
        ))
    }

    /// For a window about to close, or prev about to quit: writes every
    /// edit now, and those still being drawn as soon as they are. A photo
    /// whose save failed is tried again.
    pub fn flush(&mut self) -> Task<Message> {
        self.write_edits(true)
    }

    /// Goes on with a [`Self::flush`] that still waits, without trying a
    /// photo that failed again each time.
    pub fn flush_rest(&mut self) -> Task<Message> {
        self.write_edits(false)
    }

    fn write_edits(&mut self, retry: bool) -> Task<Message> {
        let unsaved: Vec<(usize, u64, bool, bool)> = self
            .unsaved_rendering()
            .filter(|&(index, generation, ..)| {
                (retry || !self.items[index].save_failed)
                    && !self.discarded.contains(&Unkept::Picture(index, generation))
            })
            .collect();
        // Written through, so the next edit waits the autosave's time.
        self.flushing = !unsaved.is_empty() || !self.pending_edits.is_empty();
        let mut tasks = Vec::new();
        // Write the caption after pixel edits, so the last write includes
        // both. Another photo that cannot be saved does not hold it back.
        let first = !self.pending_edits.is_empty()
            || !self.saves_running.is_empty()
            || self.metadata_running > 0
            || unsaved
                .iter()
                .any(|&(index, ..)| index == self.current || !self.items[index].save_failed);
        let typed = self.typed_details();
        if typed.is_some_and(|typed| !self.discarded.contains(&typed))
            && let Some(inspector) = &mut self.inspector
            && (retry || !inspector.save_failed)
        {
            inspector.save_failed = false;
            if !first {
                tasks.push(self.update(Message::SaveMetadata));
            }
        }
        for (index, generation, drawn, rendering) in unsaved {
            if drawn {
                tasks.push(self.autosave(index, generation));
                continue;
            }
            // Drawn full size, then written at once as flushing.
            self.items[index].save_failed = false;
            if !rendering {
                tasks.push(self.render_full(index));
            }
        }
        let reload_targets: Vec<usize> = self
            .pending_edits
            .iter()
            .map(|(index, _, _)| *index)
            .collect();
        for index in reload_targets {
            tasks.push(self.load_item_now(index));
        }
        Task::batch(tasks)
    }

    /// Asks whether to close without the edits prev could not write,
    /// offering to export a copy that holds them.
    pub fn settle_tab(&mut self) -> Task<Message> {
        self.fold_search();
        self.cancel_crop();
        self.overflow = false;
        self.settle_edits()
    }

    pub(super) fn settle_edits(&mut self) -> Task<Message> {
        self.chrome.name = None;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        self.chrome.filmstrip_overlay = false;
        self.with_markup(|pdf, _| {
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
            pdf.commit_markup_typing().0
        })
        .unwrap_or_else(Task::none)
    }

    /// One sheet at a time: Export, Revert and Cove Tips make way for the next.
    pub fn dismiss_sheets(&mut self) {
        self.tips = false;
        self.tips_more = false;
        self.chrome.revert = None;
        self.chrome.versions = None;
        if let Some(choice) = &mut self.export_choice {
            choice.open = false;
        }
    }

    pub fn ask_unsaved(&mut self) {
        self.dismiss_sheets();
        // The question names everything again.
        self.discarded.clear();
        self.unsaved_prompt = true;
    }

    pub(super) fn unsaved_choice(&mut self, choice: pdf_window::UnsavedChoice) -> Task<Message> {
        self.unsaved_prompt = false;
        match choice {
            pdf_window::UnsavedChoice::Cancel => Task::none(),
            pdf_window::UnsavedChoice::Discard => {
                self.discarded = self.unkept();
                self.closing = true;
                Task::none()
            }
            pdf_window::UnsavedChoice::Export => {
                let index = *self.unkept_pictures().first().unwrap_or(&self.current);
                let select = self.select(index);
                if self.current != index {
                    return select;
                }
                Task::batch([select, self.export()])
            }
        }
    }

    fn unkept_pictures(&self) -> Vec<usize> {
        self.unkept()
            .into_iter()
            .filter_map(|lost| match lost {
                Unkept::Picture(index, _) => Some(index),
                _ => None,
            })
            .collect()
    }

    /// Names everything closing would drop, and nothing else.
    pub(super) fn unsaved_words(&self) -> String {
        let name = |index: usize| {
            let path = &self.items[index].path;
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        let pictures = self.unkept_pictures();
        let mut words = Vec::new();
        match pictures[..] {
            [] => {}
            [index] if index == self.current => words.push(
                self.shown()
                    .and_then(|shown| shown.image.copy_warning())
                    .unwrap_or_else(|| crate::fl!("image-unsaved-failed")),
            ),
            [index] => words.push(crate::fl!("image-unsaved-named", name = name(index))),
            [index, ref others @ ..] => words.push(crate::fl!(
                "image-unsaved-several",
                name = name(index),
                count = others.len()
            )),
        }
        for lost in self.unkept() {
            match lost {
                Unkept::Picture(..) => {}
                Unkept::Unopened(index) => {
                    words.push(crate::fl!("image-unsaved-unopened", name = name(index)));
                }
                Unkept::Details(..) => words.push(crate::fl!("image-unsaved-details")),
            }
        }
        if words.is_empty() {
            return crate::fl!("image-unsaved-failed");
        }
        words.join(" ")
    }

    /// Export is offered only for a picture: a copy would not hold a typed
    /// description, and a photo that did not open has nothing to copy.
    pub(super) fn unsaved_exports(&self) -> bool {
        !self.unkept_pictures().is_empty() || self.unkept().is_empty()
    }

    pub(super) fn unsaved_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        component::unsaved_dialog(
            base,
            self.unsaved_words(),
            Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
            Message::Unsaved(pdf_window::UnsavedChoice::Discard),
            self.unsaved_exports()
                .then_some(Message::Unsaved(pdf_window::UnsavedChoice::Export)),
        )
    }
}
