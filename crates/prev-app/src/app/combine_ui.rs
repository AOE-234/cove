//! The `File → Combine Files…` sheet: lets the user add PDFs and images, reorder
//! them (`↑`/`↓`), inspect page counts and file sizes, and save them into a
//! brand-new validated PDF without ever modifying or overwriting any source.

mod view;

use std::path::PathBuf;

use iced::widget::{column, container, mouse_area, opaque, row, space, text};
use iced::{Center, Element, Fill, Length, Task, window};
use prev::dialog;
use prev::pdf::combine::{self, CombineEntry, CombinedPdf};
use prev::ui::button::Kind;
use prev::ui::{self, Icon, Type, component, style};

use super::{Content, Document, Message, OpenFrom, Prev, tools};

#[derive(Debug, Clone)]
pub enum CombineMessage {
    AddFiles,
    FilesPicked(u64, Result<Vec<PathBuf>, String>),
    AddPdfBytes(u64, Vec<u8>),
    DropError(u64, String),
    Probed(u64, u64, Vec<CombineEntry>),
    MoveUp(usize),
    MoveDown(usize),
    Remove(usize),
    SaveChoose,
    SaveTarget(u64, Result<Option<PathBuf>, String>),
    Saved(u64, PathBuf, Result<CombinedPdf, String>),
    Close,
}

#[derive(Debug, Default)]
pub struct CombineDialog {
    pub id: u64,
    pub window: Option<window::Id>,
    pub entries: Vec<CombineEntry>,
    pub saving: bool,
    /// Monotonic sequence assigned to each accepted probe batch so out-of-order
    /// background completions still land in the exact order drops were accepted.
    pub next_probe_seq: u64,
    /// Accepted probe batches in acceptance order; each slot holds `None` until
    /// its background probe finishes, and leading completed slots drain in order.
    pub pending_probe_slots: Vec<(u64, Option<Vec<CombineEntry>>)>,
    /// Save destination chosen while probe batches are still in flight; started
    /// the instant all accepted additions finish probing in acceptance order.
    pub pending_save: Option<PathBuf>,
    /// Temporary files materialized from raw `application/pdf` drops without a
    /// file URL, cleaned up when this dialog closes or drops.
    pub temp_files: Vec<tempfile::TempPath>,
    pub drag_hover: bool,
    pub error: Option<String>,
}

impl CombineDialog {
    pub fn is_busy(&self) -> bool {
        self.saving || self.pending_save.is_some()
    }

    #[cfg(headless)]
    pub fn pending_probes_count(&self) -> usize {
        self.pending_probe_slots.len()
    }

    pub fn all_paths(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|e| e.path.clone()).collect()
    }

    pub fn total_pages(&self) -> usize {
        self.entries.iter().map(|e| e.pages.page_count()).sum()
    }

    pub fn valid_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.pages.is_combinable())
            .count()
    }
}

impl Prev {
    pub fn open_combine_dialog(&mut self, window_id: window::Id) -> Task<Message> {
        if self.combine_list().is_some() {
            return self.combine_files(window_id, Vec::new());
        }
        let mut initial_paths = Vec::new();
        if let Some(win) = self.windows.get(&window_id)
            && let Content::Document(document) = &win.active_tab().content
            && (document.pdf.is_some() || document.images.is_some())
        {
            initial_paths.push(document.shown_path().to_owned());
        }
        self.combine_files(window_id, initial_paths)
    }

    /// With no paths the sheet asks for files. A list that shows some already
    /// stays, takes these as well and comes forward.
    pub(super) fn combine_files(
        &mut self,
        window_id: window::Id,
        initial_paths: Vec<PathBuf>,
    ) -> Task<Message> {
        if self.combining() {
            return Task::none();
        }
        if let Some((window, id)) = self.combine_list() {
            let shown = tools::bring_forward(window);
            if initial_paths.is_empty() {
                return shown;
            }
            return Task::batch([shown, self.probe_combine_paths(id, initial_paths)]);
        }
        self.next_combine_id = self.next_combine_id.wrapping_add(1).max(1);
        let id = self.next_combine_id;
        self.combine_dialog = Some(CombineDialog {
            id,
            window: Some(window_id),
            next_probe_seq: 1,
            ..CombineDialog::default()
        });
        if initial_paths.is_empty() {
            Task::perform(dialog::open_files(), move |res| {
                Message::Combine(CombineMessage::FilesPicked(id, res))
            })
        } else {
            self.probe_combine_paths(id, initial_paths)
        }
    }

    /// The window that shows a Combine list with files in it, and its number.
    fn combine_list(&self) -> Option<(window::Id, u64)> {
        let id = self.combine_dialog.as_ref()?.id;
        let listed = |window: &window::Id| self.combine_list_on(*window);
        let window = self.windows.keys().copied().find(listed)?;
        Some((window, id))
    }

    /// Whether window `id` shows a Combine list with files in it.
    pub(super) fn combine_list_on(&self, id: window::Id) -> bool {
        self.combine_dialog.as_ref().is_some_and(|dialog| {
            dialog.window == Some(id)
                && !(dialog.entries.is_empty() && dialog.pending_probe_slots.is_empty())
        })
    }

    fn probe_combine_paths(&mut self, id: u64, paths: Vec<PathBuf>) -> Task<Message> {
        let Some(dialog) = self.combine_mut(id) else {
            return Task::none();
        };
        let seq = dialog.next_probe_seq;
        dialog.next_probe_seq = seq.wrapping_add(1).max(1);
        dialog.pending_probe_slots.push((seq, None));
        Task::perform(
            prev::bg::spawn(move || {
                paths
                    .into_iter()
                    .map(combine::probe_entry)
                    .collect::<Vec<_>>()
            }),
            move |result| {
                Message::Combine(CombineMessage::Probed(id, seq, result.unwrap_or_default()))
            },
        )
    }

    /// The Combine sheet, if it is still the one numbered `id`.
    fn combine_mut(&mut self, id: u64) -> Option<&mut CombineDialog> {
        self.combine_dialog
            .as_mut()
            .filter(|dialog| dialog.id == id)
    }

    fn begin_combine_save(&mut self, id: u64, mut target: PathBuf) -> Task<Message> {
        if !target
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            target.add_extension("pdf");
        }
        let (all_listed, combinable) = {
            let dialog = self.combine_dialog.as_mut();
            let Some(dialog) = dialog.filter(|d| d.id == id && !d.saving) else {
                return Task::none();
            };
            let all_listed = dialog.all_paths();
            if combine::overwrites_input(&target, &all_listed) {
                dialog.error = Some(
                    "Choose a new file name so none of your original files are overwritten."
                        .to_owned(),
                );
                return Task::none();
            }
            if target.exists() {
                dialog.error = Some(
                    "A file already exists at that name. Choose a new file name so no existing document is overwritten."
                        .to_owned(),
                );
                return Task::none();
            }
            if !dialog.pending_probe_slots.is_empty() {
                // Files just added are still being read; it saves after them.
                dialog.pending_save = Some(target);
                dialog.error = None;
                return Task::none();
            }
            let combinable: Vec<CombineEntry> = dialog
                .entries
                .iter()
                .filter(|e| e.pages.is_combinable())
                .cloned()
                .collect();
            if combinable.is_empty() {
                dialog.error = Some("Add at least one PDF or image before saving.".to_owned());
                return Task::none();
            }
            // Check pictures before committing any open PDF edits. Unlike PDFs,
            // pictures enter the job only through their files on disk.
            for tab in self.windows.values().flat_map(|win| &win.tabs) {
                if let Content::Document(Document {
                    images: Some(images),
                    ..
                }) = &tab.content
                    && let Some(entry) = images.edited_picture_paths().find_map(|path| {
                        combinable.iter().find(|entry| {
                            path == entry.path || prev::saving::same_file(path, &entry.path)
                        })
                    })
                {
                    dialog.error = Some(format!(
                        "Save edits to {} first. If you saved a copy, add that copy instead.",
                        entry.name
                    ));
                    return Task::none();
                }
            }
            dialog.saving = true;
            dialog.pending_save = None;
            dialog.error = None;
            (all_listed, combinable)
        };

        // Capture any open PDF tabs from memory (after committing typed
        // form entries and notes) so unsaved grades always reach the
        // combined PDF, while closed files verify their recorded disk
        // identity before reading.
        enum PendingSource {
            File {
                path: PathBuf,
                expected_identity: Option<prev_store::atomic::FileIdentity>,
            },
            OpenPdf {
                name: String,
                snapshot: std::pin::Pin<
                    Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send>,
                >,
            },
        }

        let mut commit_tasks: Vec<Task<Message>> = Vec::new();
        let mut pending_sources: Vec<PendingSource> = Vec::with_capacity(combinable.len());
        for entry in combinable {
            let entry_canon = prev_store::paths::canonical(&entry.path);
            // The tab in front first, but one that waits for words being typed
            // in another tab of its file after that one, which has them.
            let mut docs: Vec<_> = self
                .front_doc()
                .into_iter()
                .chain(self.all_docs())
                .collect();
            docs.sort_by_key(|doc| {
                self.pdf_mut(*doc)
                    .is_some_and(|pdf| pdf.sibling_holds_edits())
            });
            let open_snapshot = docs.into_iter().find_map(|doc| {
                let Document {
                    path,
                    pdf: Some(pdf),
                    ..
                } = self.document_mut(doc)?
                else {
                    return None;
                };
                if prev_store::paths::canonical(path) != entry_canon
                    && !prev::saving::same_file(path, &entry.path)
                {
                    return None;
                }
                let (commit, snapshot) = pdf.snapshot_for_combine()?;
                commit_tasks.push(commit.map(move |m| Message::Pdf(doc, m)));
                Some(snapshot)
            });
            match open_snapshot {
                Some(snapshot) => pending_sources.push(PendingSource::OpenPdf {
                    name: entry.name,
                    snapshot,
                }),
                None => pending_sources.push(PendingSource::File {
                    path: entry.path,
                    expected_identity: entry.identity,
                }),
            }
        }

        // Combine Files always creates a brand-new PDF (`expected_target: None`)
        // so a filename with `.pdf` appended or a file created concurrently
        // by another program can never be silently overwritten.
        let save_path = target.clone();
        let combine_task = Task::perform(
            async move {
                let mut sources = Vec::with_capacity(pending_sources.len());
                for item in pending_sources {
                    match item {
                        PendingSource::File {
                            path,
                            expected_identity,
                        } => sources.push(combine::CombineSource::File {
                            path,
                            expected_identity,
                        }),
                        PendingSource::OpenPdf { name, snapshot } => {
                            let bytes = snapshot.await.map_err(|e| format!("{name}: {e}"))?;
                            sources.push(combine::CombineSource::Memory { name, bytes });
                        }
                    }
                }
                prev::bg::spawn(move || {
                    combine::combine_sources_to_file(&sources, &all_listed, &target, None)
                })
                .await
                .unwrap_or_else(|_| Err("Combining stopped".to_owned()))
            },
            move |result| Message::Combine(CombineMessage::Saved(id, save_path, result)),
        );
        Task::batch(
            commit_tasks
                .into_iter()
                .chain(std::iter::once(combine_task)),
        )
    }

    pub(super) fn update_combine(&mut self, message: CombineMessage) -> Task<Message> {
        match message {
            CombineMessage::Close => {
                if !self.combining() {
                    self.combine_dialog = None;
                }
            }
            CombineMessage::AddFiles => {
                if let Some(dialog) = self.combine_dialog.as_ref().filter(|d| !d.is_busy()) {
                    let id = dialog.id;
                    return Task::perform(dialog::open_files(), move |res| {
                        Message::Combine(CombineMessage::FilesPicked(id, res))
                    });
                }
            }
            CombineMessage::FilesPicked(id, Ok(paths)) => {
                if let Some(dialog) = self.combine_mut(id).filter(|d| !d.is_busy())
                    && !paths.is_empty()
                {
                    dialog.error = None;
                    return self.probe_combine_paths(id, paths);
                }
            }
            CombineMessage::FilesPicked(id, Err(error))
            | CombineMessage::SaveTarget(id, Err(error)) => {
                if let Some(dialog) = self.combine_mut(id) {
                    dialog.error = Some(error);
                }
            }
            CombineMessage::AddPdfBytes(id, bytes) => {
                let Some(dialog) = self.combine_mut(id).filter(|d| !d.is_busy()) else {
                    return Task::none();
                };
                let seq = dialog.temp_files.len() + 1;
                let suffix = if seq == 1 {
                    "-Dropped PDF.pdf".to_owned()
                } else {
                    format!("-Dropped PDF {seq}.pdf")
                };
                use std::io::Write;
                let temp = tempfile::Builder::new()
                    .prefix("cove-combine-")
                    .suffix(&suffix)
                    .tempfile()
                    .and_then(|mut file| {
                        file.write_all(&bytes)?;
                        Ok(file.into_temp_path())
                    });
                match temp {
                    Ok(temp) => {
                        let path = temp.to_path_buf();
                        dialog.temp_files.push(temp);
                        dialog.error = None;
                        return self.probe_combine_paths(id, vec![path]);
                    }
                    Err(err) => dialog.error = Some(format!("Could not read dropped PDF: {err}")),
                }
            }
            CombineMessage::DropError(id, error) => {
                if let Some(dialog) = self.combine_mut(id).filter(|d| !d.is_busy()) {
                    dialog.error = Some(error);
                }
            }
            CombineMessage::Probed(id, seq, entries) => {
                let Some(dialog) = self.combine_mut(id) else {
                    return Task::none();
                };
                if let Some(slot) = dialog
                    .pending_probe_slots
                    .iter_mut()
                    .find(|(slot_seq, _)| *slot_seq == seq)
                {
                    slot.1 = Some(entries);
                }
                // Drain completed batches strictly in the order they were accepted.
                while dialog
                    .pending_probe_slots
                    .first()
                    .is_some_and(|(_, ready)| ready.is_some())
                {
                    let (_, ready) = dialog.pending_probe_slots.remove(0);
                    if !dialog.saving
                        && let Some(batch) = ready
                    {
                        dialog.entries.extend(batch);
                    }
                }
                if dialog.pending_probe_slots.is_empty()
                    && !dialog.saving
                    && let Some(target) = dialog.pending_save.take()
                {
                    let saving = self.begin_combine_save(id, target);
                    let refused = |d: &mut CombineDialog| !d.is_busy() && d.error.is_some();
                    if self.combine_mut(id).is_some_and(refused) {
                        return self.show_combine_problem();
                    }
                    return saving;
                }
            }
            CombineMessage::MoveUp(idx) => self.swap_combined(idx.wrapping_sub(1), idx),
            CombineMessage::MoveDown(idx) => self.swap_combined(idx, idx + 1),
            CombineMessage::Remove(idx) => {
                if let Some(dialog) = self.combine_dialog.as_mut()
                    && !dialog.is_busy()
                    && idx < dialog.entries.len()
                {
                    dialog.entries.remove(idx);
                    dialog.error = None;
                }
            }
            CombineMessage::SaveChoose => {
                if let Some(dialog) = self.combine_dialog.as_mut()
                    && !dialog.is_busy()
                    && (dialog.valid_count() > 0 || !dialog.pending_probe_slots.is_empty())
                {
                    let id = dialog.id;
                    dialog.error = None;
                    let ask = dialog::save_file(
                        "Save Combined PDF".to_owned(),
                        "Combined.pdf".to_owned(),
                    );
                    return Task::perform(ask, move |res| {
                        Message::Combine(CombineMessage::SaveTarget(id, res))
                    });
                }
            }
            CombineMessage::SaveTarget(id, Ok(Some(target))) => {
                if !self.combining() {
                    return self.begin_combine_save(id, target);
                }
            }
            CombineMessage::SaveTarget(_, Ok(None)) => {}
            CombineMessage::Saved(id, path, Ok(mut combined)) => {
                let Some(dialog) = self.combine_dialog.take_if(|dialog| dialog.id == id) else {
                    return Task::none();
                };
                // The sheet filters known locked files before the worker sees them.
                combined.skipped_locked.extend(
                    dialog
                        .entries
                        .into_iter()
                        .filter(|e| e.pages == combine::EntryKind::LockedPdf)
                        .map(|e| e.name),
                );
                let from = dialog.window.map_or(OpenFrom::External, OpenFrom::NewTab);
                let notice = (!combined.skipped_locked.is_empty()).then(|| {
                    format!(
                        "Combined {} pages (skipped password-protected: {})",
                        combined.total_pages,
                        combined.skipped_locked.join(", ")
                    )
                });
                if notice.is_some() && self.quit_in_progress() {
                    // Leaving now would hide that a file is missing from it.
                    self.cancel_quit();
                }
                return self.open_batch(
                    vec![path],
                    from,
                    prev::filetype::detect_path,
                    None,
                    notice,
                );
            }
            CombineMessage::Saved(id, _, Err(error)) => {
                if let Some(dialog) = self.combine_mut(id) {
                    dialog.saving = false;
                    dialog.pending_save = None;
                    dialog.error = Some(error);
                    return self.show_combine_problem();
                }
            }
        }
        Task::none()
    }

    /// Leaving now would hide that there is no combined file.
    fn show_combine_problem(&mut self) -> Task<Message> {
        if self.quit_in_progress() {
            self.cancel_quit();
        }
        let gone = |id: window::Id| !self.windows.contains_key(&id);
        if !(self.combine_dialog.as_ref()).is_some_and(|d| d.window.is_some_and(gone)) {
            return Task::none();
        }
        let front = self.focused.filter(|id| !gone(*id));
        let front = front.or_else(|| self.windows.keys().next().copied());
        let shown = match front {
            Some(id) => tools::bring_forward(id),
            None => self.new_start_window(),
        };
        let window = front.or_else(|| self.windows.keys().next().copied());
        self.combine_dialog.as_mut().unwrap().window = window;
        shown
    }

    fn swap_combined(&mut self, a: usize, b: usize) {
        if let Some(dialog) = self.combine_dialog.as_mut()
            && !dialog.is_busy()
            && a.max(b) < dialog.entries.len()
        {
            dialog.entries.swap(a, b);
        }
    }
}
