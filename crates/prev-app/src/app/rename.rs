use super::*;

impl Prev {
    pub(super) fn submit_rename(&mut self, id: DocId) -> Task<Message> {
        let closing = self.closing.contains_key(&id) || self.quit_in_progress();
        let share_waiting = self
            .share_wait
            .as_ref()
            .is_some_and(|waiting| waiting.doc == id);
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        if !matches!(
            pdf.name_popover_phase(),
            Some(pdf_window::RenamePhase::Editing)
        ) {
            return Task::none();
        }
        if closing {
            return self.with_pdf(id, pdf_window::PdfWindow::close_name_popover);
        }
        if pdf.has_sibling_tabs() {
            pdf.set_name_popover_error(
                "Close the other tabs for this PDF before renaming it.".into(),
            );
            return Task::none();
        }
        if pdf.save_failed() {
            pdf.set_name_popover_error(prev::fl!("rename-save-failed"));
            return Task::none();
        }
        if share_waiting {
            pdf.set_name_popover_error(prev::fl!("rename-share-wait"));
            return Task::none();
        }
        let new_path = match pdf.validated_rename_target() {
            Ok(None) => return self.with_pdf(id, pdf_window::PdfWindow::close_name_popover),
            Ok(Some(path)) => path,
            Err(message) => {
                pdf.set_name_popover_error(message);
                return Task::none();
            }
        };
        if self.tab_showing(&new_path).is_some_and(|other| other != id) {
            if let Some(pdf) = self.pdf_mut(id) {
                pdf.set_name_popover_error(prev::fl!("rename-taken"));
            }
            return Task::none();
        }
        let saves_running = self.pdf_mut(id).is_some_and(|pdf| pdf.has_saves_running());
        if !saves_running
            && self
                .pdf_mut(id)
                .is_some_and(|pdf| !pdf.disk_identity_matches())
        {
            if let Some(pdf) = self.pdf_mut(id) {
                pdf.mark_rename_stopped(prev::fl!("rename-changed"));
            }
            return Task::none();
        }
        if saves_running {
            return self.with_pdf(id, move |pdf| pdf.wait_for_rename_settle(new_path));
        }
        // Commit any field or note being typed first.
        let commit = self.with_pdf(id, pdf_window::PdfWindow::commit_typing);
        let settled = self.pdf_mut(id).is_some_and(|pdf| pdf.is_settled());
        if settled {
            let rename = self.with_pdf(id, move |pdf| pdf.begin_rename(new_path));
            return Task::batch([commit, rename]);
        }
        // Not settled: trigger any owed save immediately and wait up to 10 s.
        let save = self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename);
        let wait = self.with_pdf(id, move |pdf| pdf.wait_for_rename_settle(new_path));
        Task::batch([commit, save, wait])
    }

    pub(super) fn settle_renames(&mut self) -> Task<Message> {
        let waiting: Vec<(DocId, PathBuf)> = self
            .windows
            .values()
            .flat_map(|window| &window.tabs)
            .filter_map(|tab| match &tab.content {
                Content::Document(Document { pdf: Some(pdf), .. }) => {
                    pdf.waiting_rename_target().map(|target| (tab.id, target))
                }
                _ => None,
            })
            .collect();
        if waiting.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for (id, target) in waiting {
            if self.closing.contains_key(&id) || self.quit_in_progress() {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::close_name_popover));
                continue;
            }
            if self
                .share_wait
                .as_ref()
                .is_some_and(|waiting| waiting.doc == id)
            {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(prev::fl!("rename-share-wait"));
                }
                continue;
            }
            let Some(pdf) = self.pdf_mut(id) else {
                continue;
            };
            if pdf.save_failed() {
                pdf.set_name_popover_error(prev::fl!("rename-save-failed"));
                continue;
            }
            if pdf.has_saves_running() {
                continue;
            }
            if !pdf.disk_identity_matches() {
                pdf.mark_rename_stopped(prev::fl!("rename-changed"));
                continue;
            }
            if pdf.is_typing() {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::commit_typing));
                continue;
            }
            if pdf.is_settled() {
                if self.tab_showing(&target).is_some_and(|other| other != id) {
                    if let Some(pdf) = self.pdf_mut(id) {
                        pdf.set_name_popover_error(prev::fl!("rename-taken"));
                    }
                } else {
                    tasks.push(self.with_pdf(id, move |pdf| pdf.begin_rename(target)));
                }
            } else if pdf.needs_write_to_settle() {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename));
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn finish_rename(
        &mut self,
        id: DocId,
        result: Result<prev_pdf::worker::RenameMove, prev_pdf::engine::Error>,
    ) -> Task<Message> {
        use prev_pdf::engine::Error as PdfError;
        use prev_pdf::worker::RenameMove;

        match result {
            Ok(RenameMove::Moved {
                path: new_path,
                identity,
            }) => {
                let Some(tab) = self.tab_mut(id) else {
                    return Task::none();
                };
                let Content::Document(document) = &mut tab.content else {
                    return Task::none();
                };
                let Some(pdf) = document.pdf.as_mut() else {
                    return Task::none();
                };
                let old_path = pdf.path().to_path_buf();
                // Update window path, document record, and close popover in one turn.
                document.path = new_path.clone();
                let close_task = pdf
                    .apply_renamed_path(new_path.clone(), identity)
                    .map(move |message| Message::Pdf(id, message));

                // Relocate version history and bookmarks; keep the document rename
                // if a secondary store fails, showing a passing notice instead.
                let mut notices = Vec::new();
                if let Some(store) = prev_store::versions::VersionStore::default_location() {
                    let pending = pdf.load_version_cleanup(&store, &old_path);
                    if let Err(error) = store.relocate(&old_path, &new_path) {
                        pdf.note_unrelocated_version_path(old_path.clone());
                        notices.push(prev::fl!(
                            "rename-versions-failed",
                            error = error.to_string()
                        ));
                    }
                    let recorded = pending.and_then(|()| {
                        store.set_pending_cleanup(&new_path, pdf.unrelocated_version_paths())?;
                        store.set_pending_cleanup(&old_path, &[])
                    });
                    if let Err(error) = recorded {
                        notices.push(prev::fl!(
                            "rename-version-cleanup-not-recorded",
                            error = error.to_string()
                        ));
                    }
                } else {
                    pdf.note_unrelocated_version_path(old_path.clone());
                    notices.push(prev::fl!(
                        "rename-version-cleanup-not-recorded",
                        error = "version storage is unavailable"
                    ));
                }
                if let Some(store_path) = prev_store::bookmarks::default_path() {
                    let moved = prev_store::catalog_lock(&store_path).and_then(|_lock| {
                        let mut store =
                            prev_store::bookmarks::BookmarkStore::read_for_update(&store_path)?;
                        if store.relocate(&old_path, &new_path) {
                            store.save_to(&store_path)?;
                        }
                        Ok(())
                    });
                    if let Err(error) = moved {
                        notices.push(prev::fl!(
                            "rename-bookmarks-failed",
                            error = error.to_string()
                        ));
                    }
                }
                if let Some(path) = prev_store::note_folders::default_path() {
                    let moved = prev_store::catalog_lock(&path).and_then(|_lock| {
                        let mut store =
                            prev_store::note_folders::NoteFolderStore::load_from(&path)?;
                        if store.relocate(&old_path, &new_path) {
                            store.save_to(&path)?;
                        }
                        Ok(())
                    });
                    match moved {
                        Ok(()) => pdf.reload_note_folders(),
                        Err(error) => notices.push(prev::fl!(
                            "rename-note-folders-failed",
                            error = error.to_string()
                        )),
                    }
                }
                if !notices.is_empty() {
                    pdf.set_notice(notices.join(" "));
                }

                let save_owed = pdf
                    .write_owed_for_rename()
                    .map(move |message| Message::Pdf(id, message));

                let refresh = self.renamed_recent(id, &old_path, new_path);
                Task::batch([close_task, save_owed, refresh])
            }
            Ok(RenameMove::Recovery(path)) => {
                let message = prev_chrome::alerts_macos::recovery_notice(&path);
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.mark_rename_stopped(message);
                }
                Task::none()
            }
            Ok(RenameMove::Stopped(message)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.mark_rename_stopped(message);
                }
                Task::none()
            }
            Ok(RenameMove::Refused(message)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(message);
                }
                self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename)
            }
            Err(PdfError::WritesStopped(_)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.mark_save_failed_for_rename();
                }
                Task::none()
            }
            Err(_) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(prev::fl!("rename-failed"));
                }
                self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename)
            }
        }
    }
}
