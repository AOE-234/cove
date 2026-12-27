use super::*;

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

    pub fn show_unsaved_metadata_notice(&mut self) {
        self.notice = Some(crate::fl!("reading-save-metadata-first"));
    }

    /// Always recheck the file for a share, drag, or other file action.
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        let mut status = self.held_share_status();
        status.stale |= self
            .shown()
            .and_then(|shown| shown.image.revision.as_ref())
            .is_some_and(|revision| !revision.matches(self.current_path()));
        status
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
        if self.exports_running > 0
            || self
                .items
                .iter()
                .any(|item| item.markup.as_ref().is_some_and(|m| m.exporting > 0))
            || !self.saves_running.is_empty()
            || self.metadata_running > 0
            || !self.pending_edits.is_empty()
        {
            return SaveState::Saving;
        }
        if self.discarded {
            return SaveState::Saved;
        }
        if self.unwritable_edits().is_some()
            || self
                .items
                .iter()
                .any(|item| item.save_failed && matches!(item.state, ItemState::Failed(_)))
        {
            return SaveState::Failed;
        }
        let mut state = if self.has_unsaved_metadata() {
            if self
                .inspector
                .as_ref()
                .is_some_and(|i| i.save_failed || !i.writable_xmp)
            {
                return SaveState::Failed;
            }
            SaveState::Owed
        } else {
            SaveState::Saved
        };
        for (index, _, drawn, rendering) in self.unsaved_rendering() {
            if self.items[index].save_failed {
                return SaveState::Failed;
            }
            if drawn || !rendering {
                // Written, or drawn full size then written, when flushed.
                state = SaveState::Owed;
            } else if state == SaveState::Saved {
                // Its full-size image is being drawn, then written at once.
                state = SaveState::Saving;
            }
        }
        state
    }

    pub(super) fn unwritable_edits(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            let (Source::Raster(format), ItemState::Loaded(shown)) = (item.source, &item.state)
            else {
                return false;
            };
            shown.image.saves_as(format).is_none()
                && shown.editor.as_ref().is_some_and(|editor| {
                    !editor.is_saved() && shown.exported_generation < editor.generation
                })
        })
    }

    /// For a window about to close, or prev about to quit: writes every
    /// edit now, and those still being drawn as soon as they are.
    pub fn flush(&mut self) -> Task<Message> {
        if self.discarded {
            return Task::none();
        }
        let unsaved: Vec<(usize, u64, bool, bool)> = self.unsaved_rendering().collect();
        // Written through, so the next edit waits the autosave's time.
        self.flushing = !unsaved.is_empty() || !self.pending_edits.is_empty();
        let mut tasks = Vec::new();
        // Write the caption after pixel edits, so the last write includes both.
        if !self.flushing
            && self.saves_running.is_empty()
            && self.metadata_running == 0
            && self.has_unsaved_metadata()
        {
            tasks.push(self.update(Message::SaveMetadata));
        }
        for (index, generation, drawn, rendering) in unsaved {
            if drawn {
                tasks.push(self.autosave(index, generation));
            } else if !rendering {
                // Drawn full size, then written at once as flushing.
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
        self.unsaved_prompt = true;
    }

    pub(super) fn unsaved_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        component::unsaved_dialog(
            base,
            self.shown()
                .and_then(|s| s.image.copy_warning())
                .unwrap_or_else(|| crate::fl!("image-unsaved-failed")),
            Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
            Message::Unsaved(pdf_window::UnsavedChoice::Discard),
            Message::Unsaved(pdf_window::UnsavedChoice::Export),
        )
    }
}
