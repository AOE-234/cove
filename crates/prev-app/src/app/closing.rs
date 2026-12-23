use super::*;
#[cfg(not(headless))]
use prev_windows::session as termination;

impl Prev {
    pub fn tab_badge(&self, id: DocId, active: DocId) -> tabs::Badge {
        match self.save_state(id) {
            SaveState::Failed => tabs::Badge::Failed,
            SaveState::Owed | SaveState::Saving if id != active => tabs::Badge::Dirty,
            SaveState::Saved
                if id != active
                    && self.tab(id).is_some_and(|tab| {
                        matches!(&tab.content, Content::Document(Document { pdf: Some(pdf), .. })
                    if pdf.has_sibling_draft())
                    }) =>
            {
                tabs::Badge::Dirty
            }
            _ => tabs::Badge::None,
        }
    }

    /// How far the file is from holding every edit this tab shows.
    pub fn save_state(&self, id: DocId) -> SaveState {
        match self.tab(id).map(|tab| &tab.content) {
            Some(Content::Document(document)) => document.save_state(),
            _ => SaveState::Saved,
        }
    }

    /// Asks window `id` to write every edit it holds now.
    pub fn start_saving(&mut self, id: DocId) -> Task<Message> {
        let pdf = self.with_pdf(id, PdfWindow::save_everything);
        let images = match self.images_mut(id) {
            Some(images) => images
                .flush()
                .map(move |message| Message::Image(id, message)),
            None => Task::none(),
        };
        let markdown = match self.markdown_mut(id) {
            Some(md) if md.has_unsaved_edits() && !md.is_saving() => md
                .update(markdown::Message::SaveEdit)
                .map(move |message| Message::Markdown(id, message)),
            _ => Task::none(),
        };
        Task::batch([pdf, images, markdown])
    }

    pub fn begin_close(&mut self, id: window::Id, confirmed: Option<DocId>) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        if window.closing_native || self.quitting || self.system_terminating {
            return Task::none();
        }
        let scope = Scope::Window(id);
        if let Some(doc) = confirmed {
            window.confirmed_photo_closes.push(doc);
        } else {
            window.confirmed_photo_closes.clear();
        }
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        let confirmed = window.confirmed_photo_closes.clone();
        self.close_prompts.retain(|_, pending| *pending != scope);
        if let Some(doc) = docs
            .iter()
            .copied()
            .find(|doc| !confirmed.contains(doc) && self.photo_close_prompt(*doc))
        {
            self.closing.retain(|_, wait| wait.scope != scope);
            self.close_prompts.insert(doc, scope);
            return self.focus_doc(doc);
        }
        self.windows
            .get_mut(&id)
            .unwrap()
            .confirmed_photo_closes
            .clear();
        Task::batch(docs.into_iter().map(|doc| self.wait_for_close(doc, scope)))
    }

    pub(super) fn begin_tab_close(&mut self, doc: DocId, confirmed: bool) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = &self.windows[&id];
        if window.closing_native || self.quit_in_progress() || self.closing.contains_key(&doc) {
            return Task::none();
        }
        if window.tabs.len() == 1 {
            return self.begin_close(id, confirmed.then_some(doc));
        }
        if !confirmed && self.photo_close_prompt(doc) {
            self.close_prompts.insert(doc, Scope::Tab);
            return self.focus_doc(doc);
        }
        self.wait_for_close(doc, Scope::Tab)
    }

    fn remove_saved_tab(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, index)) = self.locate(doc) else {
            return Task::none();
        };
        if self.windows[&id].tabs.len() > 1 {
            self.remember_closed(id, Some(index));
            self.session.forget_tab(doc);
        }
        let window = self.windows.get_mut(&id).unwrap();
        self.closing.remove(&doc);
        if window.tabs.len() == 1 {
            window.closing_native = true;
            return window::close(id);
        }
        let changed = index == window.active;
        window.tabs.remove(index);
        window.strip.forget(doc);
        if index < window.active || (changed && index == window.tabs.len()) {
            window.active -= 1;
        }
        let active = window.active;
        window.tabs[active].set_pointer_inside(window.pointer_inside);
        window.tabs[active].set_pdf_active(true);
        window.strip.show_active();
        self.doc_gone(doc);
        self.close_prompts.remove(&doc);
        if changed {
            return self.sync_title_bar(id, false);
        }
        Task::none()
    }

    fn photo_close_prompt(&mut self, doc: DocId) -> bool {
        self.images_mut(doc)
            .is_some_and(|images| !images.request_close())
            || self.markdown_mut(doc).is_some_and(|md| !md.request_close())
    }

    fn quit_prompt(&mut self, doc: DocId) -> bool {
        self.images_mut(doc)
            .is_some_and(|images| !images.request_quit())
            || self.markdown_mut(doc).is_some_and(|md| !md.request_close())
    }

    pub(super) fn cancel_close_prompt(&mut self, doc: DocId) {
        match self.close_prompts.remove(&doc) {
            Some(Scope::Window(id)) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.confirmed_photo_closes.clear();
                }
            }
            Some(Scope::Quit) => self.cancel_quit(),
            _ => {}
        }
    }

    pub(super) fn combining(&self) -> bool {
        self.combine_dialog
            .as_ref()
            .is_some_and(combine_ui::CombineDialog::is_busy)
    }

    fn wait_for_close(&mut self, doc: DocId, scope: Scope) -> Task<Message> {
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.cancel_customizing();
            pdf.cancel_name_popover_if_not_renaming();
        }
        if let Some(path) = self.place_path(doc) {
            self.stage_place(doc, &path);
        }
        let saving = self.start_saving(doc);
        self.close_waits += 1;
        let ticket = self.close_waits;
        self.closing.insert(doc, CloseWait { ticket, scope });
        let limit = Task::perform(prev::bg::delay(CLOSE_WAIT), move |_| {
            Message::CloseWaitOver(doc, ticket)
        });
        Task::batch([saving, limit])
    }

    /// Recheck writes for each document, and close a native window only
    /// when every tab in its close request has saved.
    pub(super) fn settle_closing(&mut self, confirm_system_quit: bool) -> Task<Message> {
        if confirm_system_quit {
            self.system_quit_check_queued = false;
        }
        if self.closing.is_empty() && !self.quit_in_progress() {
            return Task::none();
        }
        // Only leaving Cove waits for its lists to reach the disk
        // (`finish_quit` and `exit_if_done`), not each tab closed.
        self.submit_places();
        let mut tasks = Vec::new();
        let mut ready_windows = std::collections::BTreeSet::new();
        let mut ready_tabs = Vec::new();
        let docs: Vec<_> = self.closing.keys().copied().collect();
        for doc in docs {
            let Some(scope) = self.closing.get(&doc).map(|wait| wait.scope) else {
                continue;
            };
            if self.tab(doc).is_none() {
                self.closing.remove(&doc);
                continue;
            }
            match self.save_state(doc) {
                SaveState::Saved => match scope {
                    Scope::Quit => {
                        self.closing.remove(&doc);
                    }
                    Scope::Window(id) => {
                        ready_windows.insert(id);
                    }
                    Scope::Tab => ready_tabs.push(doc),
                },
                SaveState::Owed => tasks.push(self.start_saving(doc)),
                SaveState::Saving => {}
                SaveState::Failed => {
                    let was_quitting = self.quit_in_progress();
                    self.stop_closing(doc);
                    self.ask_unsaved(doc);
                    tasks.push(self.focus_doc(doc));
                    if was_quitting {
                        return Task::batch(tasks);
                    }
                }
            }
        }
        for doc in ready_tabs {
            tasks.push(self.remove_saved_tab(doc));
        }
        for id in ready_windows {
            if self.windows[&id].tabs.iter().all(|tab| {
                self.closing
                    .get(&tab.id)
                    .is_some_and(|wait| wait.scope == Scope::Window(id))
                    && self.save_state(tab.id) == SaveState::Saved
            }) {
                self.closing
                    .retain(|_, wait| wait.scope != Scope::Window(id));
                self.windows.get_mut(&id).unwrap().closing_native = true;
                tasks.push(window::close(id));
            }
        }
        if self.quit_in_progress() && self.closing.is_empty() && !self.combining() {
            // A tab that finished early may have received more input.
            let mut still_saving = Vec::new();
            for doc in self.all_docs() {
                if self.quit_prompt(doc) {
                    self.close_prompts.insert(doc, Scope::Quit);
                    self.pause_quit();
                    tasks.push(self.focus_doc(doc));
                    return Task::batch(tasks);
                }
                match self.save_state(doc) {
                    SaveState::Saved => {}
                    SaveState::Owed | SaveState::Saving => still_saving.push(doc),
                    SaveState::Failed => {
                        self.cancel_quit();
                        self.ask_unsaved(doc);
                        tasks.push(self.focus_doc(doc));
                        return Task::batch(tasks);
                    }
                }
            }
            if !still_saving.is_empty() {
                tasks.extend(
                    still_saving
                        .into_iter()
                        .map(|doc| self.wait_for_close(doc, Scope::Quit)),
                );
            } else if self.pending_saves.is_empty()
                && (!self.system_terminating || confirm_system_quit)
                && !prev::drag::clean_up()
            {
                // Never wait on a document worker on the event thread.
                // Recheck all edits on wake. The whole-Quit timer still applies.
                if !self.drag_cleanup_queued {
                    self.drag_cleanup_queued = true;
                    tasks.push(Task::perform(
                        prev::bg::delay(std::time::Duration::from_millis(50)),
                        |_| Message::RetryDragCleanup,
                    ));
                }
            } else if self.system_terminating {
                if self.pending_saves.is_empty() {
                    if confirm_system_quit {
                        tasks.push(self.trash_before_quit());
                        self.finish_quit();
                        self.reply_to_system_quit(true);
                        // Windows goes on once Cove has closed.
                        tasks.push(iced::exit());
                    } else {
                        self.queue_quit_check(&mut tasks);
                    }
                }
            } else if self.pending_saves.is_empty() {
                // Include late input queued just behind the save result before handing off.
                #[cfg(feature = "public-updates")]
                if !confirm_system_quit && matches!(self.updates.state, updates::State::Ready(..)) {
                    self.queue_quit_check(&mut tasks);
                    return Task::batch(tasks);
                }
                if !self.finish_quit() {
                    return Task::batch(tasks);
                }
                tasks.push(self.trash_before_quit());
                prev::recents::drain();
                self.quitting = false;
                tasks.push(iced::exit());
            }
        }
        Task::batch(tasks)
    }

    /// File > Share chose a service for the front window's file: its
    /// edits are written first, text being typed included, and the file
    /// handed over once they are ([`Self::settle_share`]). `pending` is the
    /// file the menu was opened on.
    pub fn save_for_share(&mut self, pending: Option<PathBuf>) -> Task<Message> {
        let doc = pending
            .as_deref()
            .map_or_else(|| self.front_doc(), |path| self.front_tab_showing(path));
        let Some((id, path)) = doc.and_then(|id| {
            let shown = self.tab(id)?.content.share_path(false)?;
            let path = pending.as_deref().unwrap_or(shown);
            Some((id, path.to_path_buf()))
        }) else {
            prev::share::drop_pending();
            return Task::none();
        };
        let saving = self.start_saving(id);
        self.close_waits += 1;
        let wait = self.close_waits;
        self.share_wait = Some(ShareWait {
            doc: id,
            requested_path: path.clone(),
            path,
            ticket: wait,
            checking_disk: false,
        });
        let limit = Task::perform(prev::bg::delay(CLOSE_WAIT), move |_| {
            Message::ShareWaitOver(id, wait)
        });
        Task::batch([saving, limit])
    }

    /// Once the window File > Share waits for has written its edits, the
    /// file goes to the service chosen, if Share still permits it; if a
    /// write failed, nothing is shared and the window says why.
    pub(super) fn settle_share(&mut self) -> Task<Message> {
        let Some(wait) = &self.share_wait else {
            return Task::none();
        };
        let id = wait.doc;
        let ticket = wait.ticket;
        let checking_disk = wait.checking_disk;
        if self.tab(id).is_none() {
            self.share_wait = None;
            prev::share::drop_pending();
            return Task::none();
        }
        match self.save_state(id) {
            SaveState::Saved => {
                if checking_disk {
                    return Task::none();
                }
                let path = wait.path.clone();
                if let Some(pdf) = self.pdf_mut(id) {
                    let Some(document) = pdf.document() else {
                        self.share_wait = None;
                        prev::share::drop_pending();
                        return Task::none();
                    };
                    let check = document.disk_matches_opened();
                    let edits = pdf.edits();
                    self.share_wait.as_mut().unwrap().checking_disk = true;
                    return Task::perform(
                        async move { check.await.unwrap_or(false) },
                        move |matches| {
                            Message::ShareDiskChecked(id, ticket, edits, path.clone(), matches)
                        },
                    );
                }
                self.finish_share();
                Task::none()
            }
            SaveState::Owed => self.start_saving(id),
            SaveState::Saving => Task::none(),
            SaveState::Failed => {
                self.share_wait = None;
                prev::share::drop_pending();
                Task::none()
            }
        }
    }

    pub(super) fn finish_share(&mut self) {
        let Some(wait) = self.share_wait.take() else {
            return;
        };
        let known = self.tab(wait.doc).and_then(|tab| {
            let Content::Document(doc) = &tab.content else {
                return None;
            };
            let shown = tab.content.share_path(false) == Some(wait.path.as_path());
            if !shown || !doc.share_status().permits(wait.path.is_file()) {
                return None;
            }
            // A file this tab has read nothing of yet is taken as it is.
            doc.known_file(&wait.path)
                .or_else(|| prev_store::trash::identity(&wait.path))
        });
        if let Some(known) = known {
            prev::share::share_pending(&wait.requested_path, &wait.path, &known);
        } else {
            prev::share::drop_pending();
        }
    }

    /// Window `id` asks whether to close without the edits it could not
    /// write.
    pub fn ask_unsaved(&mut self, id: DocId) {
        if let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) {
            document.ask_unsaved();
        }
    }

    /// Window `id` stays open: it stops waiting to close, and a quit
    /// under way stops, leaving every window open.
    pub fn stop_closing(&mut self, doc: DocId) {
        if let Some(CloseWait {
            scope: Scope::Window(id),
            ..
        }) = self.closing.remove(&doc)
        {
            self.closing
                .retain(|_, wait| wait.scope != Scope::Window(id));
        }
        if self.quit_in_progress() {
            self.cancel_quit();
        }
    }

    pub fn quit_in_progress(&self) -> bool {
        self.quitting || self.system_terminating
    }

    /// A clean window can still have a text-input message behind the quit
    /// or save result in Iced's batch, so recheck once after it.
    fn queue_quit_check(&mut self, tasks: &mut Vec<Task<Message>>) {
        if !self.system_quit_check_queued {
            self.system_quit_check_queued = true;
            tasks.push(Task::done(Message::SystemQuitReady(
                self.system_quit_ticket,
            )));
        }
    }

    fn finish_quit(&mut self) -> bool {
        // A tab may have moved while another document finished saving.
        for doc in self.dirty_places.keys().copied().collect::<Vec<_>>() {
            if let Some(path) = self.place_path(doc) {
                self.stage_place(doc, &path);
            }
        }
        self.drain_preferences();
        let result = self.finish_session();
        #[cfg(feature = "public-updates")]
        let result = result.and_then(|()| self.updates.accepted());
        if result.is_err() {
            #[cfg(feature = "public-updates")]
            if self.updates.restart && !self.system_terminating {
                if let Some(path) = self.updates.restart_path() {
                    let _ = prev_store::session::restart::restored(&path);
                }
                self.cancel_quit();
                self.updates.problem =
                    Some("Couldn’t prepare your windows for restart. Cove stayed open.");
                self.settings_tab = settings_view::SettingsTab::General;
                if let Some(window) = self.windows.values_mut().next() {
                    window.settings_open = true;
                }
                return false;
            }
            eprintln!("Cove could not save the window layout or prepare the update.");
        }
        true
    }

    pub(super) fn cancel_quit(&mut self) {
        self.pause_quit();
        for doc in self.all_docs() {
            let prompting = self.close_prompts.get(&doc) == Some(&Scope::Quit);
            if let Some(images) = self.images_mut(doc) {
                images.reset_quit_discard();
                if prompting {
                    let _ = images.update(image_window::Message::Close(
                        image_window::CloseChoice::Cancel,
                    ));
                }
            }
            if let Some(md) = self.markdown_mut(doc) {
                md.reset_quit_discard();
                if prompting {
                    let _ = md.update(markdown::Message::LeaveDecision(
                        markdown::LeaveChoice::Cancel,
                    ));
                }
            }
        }
        self.close_prompts.retain(|_, scope| *scope != Scope::Quit);
    }

    fn pause_quit(&mut self) {
        #[cfg(feature = "public-updates")]
        {
            self.updates.restart = false;
        }
        self.quitting = false;
        self.closing.clear();
        if self.system_terminating {
            self.reply_to_system_quit(false);
        }
    }

    fn reply_to_system_quit(&mut self, should_terminate: bool) {
        self.system_terminating = false;
        self.system_quit_check_queued = false;
        #[cfg(not(headless))]
        termination::reply(should_terminate);
        #[cfg(headless)]
        self.system_quit_replies.push(should_terminate);
    }

    pub(super) fn system_quit_requested(&mut self) -> Task<Message> {
        // Windows was told "not yet". Answered since, it waits no more.
        #[cfg(not(headless))]
        if !termination::is_pending() {
            return Task::none();
        }
        if self.system_terminating {
            return Task::none();
        }
        #[cfg(feature = "public-updates")]
        {
            self.updates.restart = false;
        }
        self.system_terminating = true;
        self.quitting = false;
        self.begin_quit()
    }

    pub(super) fn close_wait_over(&mut self, id: DocId) -> Task<Message> {
        self.stop_closing(id);
        if let Some(tab) = self.tab_mut(id) {
            tab.notice = Some(prev::fl!("app-still-saving"));
        }
        self.focus_doc(id)
    }

    /// Quit: windows with markup that would be lost ask first; otherwise
    /// every window's edits are written, and prev ends once they are.
    pub(super) fn quit_when_saved(&mut self) -> Task<Message> {
        if self.system_terminating {
            return Task::none();
        }
        self.begin_quit()
    }

    pub fn begin_quit(&mut self) -> Task<Message> {
        let docs = self.all_docs();
        // Preserve the prompts on every photo window with unexported edits.
        let mut first = None;
        for &doc in &docs {
            if self.quit_prompt(doc) {
                self.close_prompts.insert(doc, Scope::Quit);
                first.get_or_insert(doc);
            }
        }
        if let Some(first) = first {
            self.pause_quit();
            return self.focus_doc(first);
        }
        self.quitting = !self.system_terminating;
        // A closed window may have a final write but no remaining tab
        // timer. Cancel only this Quit attempt, never the outstanding write.
        self.close_waits += 1;
        let ticket = self.close_waits;
        self.system_quit_check_queued = false;
        self.system_quit_ticket = ticket;
        let limit = Task::perform(prev::bg::delay(CLOSE_WAIT), move |_| {
            Message::SystemQuitWaitOver(ticket)
        });
        Task::batch(
            docs.into_iter()
                .map(|doc| self.wait_for_close(doc, Scope::Quit))
                .chain([limit]),
        )
    }

    pub(super) fn exit_if_done(&mut self) -> Task<Message> {
        let trashing = !self.trash_batches.is_empty();
        if !self.quit_in_progress()
            && self.windows.is_empty()
            && self.pending_saves.is_empty()
            && self.open_batches.is_empty()
            && !self.session.checking()
            && !trashing
        {
            self.drain_preferences();
            if !self.combining() && prev::drag::clean_up() {
                iced::exit()
            } else {
                // No windows remain. Use the same bounded retry as Quit.
                self.begin_quit()
            }
        } else {
            Task::none()
        }
    }
}
