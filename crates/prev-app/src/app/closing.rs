use super::*;

mod discards;
mod share;

impl Prev {
    pub fn tab_badge(&self, id: DocId, active: DocId) -> tabs::Badge {
        let photo_failed = || {
            let content = self.tab(id).map(|tab| &tab.content);
            matches!(content, Some(Content::Document(Document { images: Some(images), .. }))
                if images.save_failed())
        };
        match self.save_state(id) {
            SaveState::Failed => tabs::Badge::Failed,
            // Others of its photos may still be written.
            SaveState::Owed if photo_failed() => tabs::Badge::Failed,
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
        self.save_edits(id, ImageWindow::flush)
    }

    /// Goes on saving for something that waits. A photo whose save failed
    /// meanwhile is not tried again each time.
    pub(super) fn keep_saving(&mut self, id: DocId) -> Task<Message> {
        self.save_edits(id, ImageWindow::flush_rest)
    }

    fn save_edits(
        &mut self,
        id: DocId,
        photos: fn(&mut ImageWindow) -> Task<image_window::Message>,
    ) -> Task<Message> {
        let pdf = self.with_pdf(id, PdfWindow::save_everything);
        let images = match self.images_mut(id) {
            Some(images) => photos(images).map(move |message| Message::Image(id, message)),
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
        self.close_next.clear();
        let scope = Scope::Window(id);
        if let Some(doc) = confirmed {
            window.confirmed_photo_closes.push(doc);
        } else {
            window.forget_discards(&self.closing);
        }
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        let discarded = window.confirmed_photo_closes.clone();
        self.close_prompts.retain(|_, pending| *pending != scope);
        if let Some(&doc) = docs
            .iter()
            .find(|doc| !discarded.contains(doc) && self.photo_close_prompt(**doc))
        {
            self.closing.retain(|_, wait| wait.scope != scope);
            self.close_prompts.insert(doc, scope);
            let asked = self.focus_doc(doc);
            self.remember_discard(confirmed);
            return asked;
        }
        let waits: Vec<_> = docs
            .into_iter()
            .map(|doc| self.wait_for_close(doc, scope))
            .collect();
        self.remember_discard(confirmed);
        Task::batch(waits)
    }

    fn remember_discard(&mut self, doc: Option<DocId>) {
        if let Some(images) = doc.and_then(|id| self.images_mut(id)) {
            images.confirm_quit_discard();
        }
    }

    fn ask_again(&mut self, docs: &[DocId], scope: Scope) -> Option<Task<Message>> {
        let doc = *docs.iter().find(|doc| self.quit_prompt(**doc))?;
        self.closing
            .retain(|kept, wait| wait.scope != scope || (scope == Scope::Tab && *kept != doc));
        self.close_prompts.insert(doc, scope);
        if let Some((id, _)) = self.locate(doc) {
            let window = self.windows.get_mut(&id).unwrap();
            window.confirmed_photo_closes.retain(|kept| *kept != doc);
        }
        Some(self.focus_doc(doc))
    }

    /// Closes tabs `docs`. Those that would ask first wait in line, so that
    /// one question shows at a time.
    pub(super) fn close_tabs(&mut self, docs: Vec<DocId>) -> Task<Message> {
        let (ask, rest): (Vec<_>, Vec<_>) = docs.into_iter().partition(|doc| self.would_ask(*doc));
        // One that asks already is shown again in its turn.
        self.close_prompts.retain(|doc, _| !ask.contains(doc));
        self.close_next = ask;
        Task::batch(rest.into_iter().map(|doc| self.begin_tab_close(doc, false)))
    }

    fn would_ask(&self, doc: DocId) -> bool {
        let Some(Content::Document(document)) = self.tab(doc).map(|tab| &tab.content) else {
            return false;
        };
        (document.images.as_ref()).is_some_and(|images| images.marks_at_risk())
            || (document.markdown.as_ref()).is_some_and(|md| md.has_unsaved_edits())
    }

    /// Goes on with the next tab in line once no tab asks.
    fn close_next_tab(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        while !self.close_next.is_empty()
            && !(self.close_prompts.values()).any(|scope| *scope == Scope::Tab)
        {
            let doc = self.close_next.remove(0);
            tasks.push(self.begin_tab_close(doc, false));
        }
        Task::batch(tasks)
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
        let wait = self.wait_for_close(doc, Scope::Tab);
        if confirmed {
            self.remember_discard(Some(doc));
        }
        wait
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
                    window.forget_discards(&self.closing);
                }
            }
            Some(Scope::Quit) => self.cancel_quit(),
            Some(Scope::Tab) => self.close_next.clear(),
            None => {}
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
        let next = self.close_next_tab();
        if self.closing.is_empty() && !self.quit_in_progress() {
            return next;
        }
        // Only leaving Cove waits for its lists to reach the disk
        // (`finish_quit` and `exit_if_done`), not each tab closed.
        self.submit_places();
        let mut tasks = vec![next];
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
                SaveState::Owed => tasks.push(self.keep_saving(doc)),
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
            let asked = self.ask_again(&[doc], Scope::Tab);
            tasks.push(asked.unwrap_or_else(|| self.remove_saved_tab(doc)));
        }
        for id in ready_windows {
            if self.windows[&id].tabs.iter().all(|tab| {
                self.closing
                    .get(&tab.id)
                    .is_some_and(|wait| wait.scope == Scope::Window(id))
                    && self.save_state(tab.id) == SaveState::Saved
            }) {
                let docs: Vec<_> = self.windows[&id].tabs.iter().map(|tab| tab.id).collect();
                if let Some(asked) = self.ask_again(&docs, Scope::Window(id)) {
                    tasks.push(asked);
                    continue;
                }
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
                        self.finish_quit();
                        tasks.push(self.trash_before_quit());
                        prev::recents_macos::drain();
                        self.reply_to_system_quit(true);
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
                prev::recents_macos::drain();
                self.quitting = false;
                tasks.push(quit());
            }
        }
        Task::batch(tasks)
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
        let stopped = self.closing.remove(&doc).map(|wait| wait.scope);
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.reset_late_close();
        }
        if let Some(scope @ Scope::Window(_)) = stopped {
            self.closing.retain(|_, wait| wait.scope != scope);
        }
        if stopped.is_some()
            && let Some((id, _)) = self.locate(doc)
        {
            let window = self.windows.get_mut(&id).unwrap();
            window.forget_discards(&self.closing);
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
        // Nothing asked for while leaving may open once Cove has left.
        self.open_batches.clear();
        self.held_probes.clear();
        true
    }

    pub(super) fn cancel_quit(&mut self) {
        self.pause_quit();
        self.forget_paused_restart();
        for doc in self.all_docs() {
            let prompting = self.close_prompts.get(&doc) == Some(&Scope::Quit);
            if let Some(pdf) = self.pdf_mut(doc) {
                pdf.reset_late_close();
            }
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
            self.updates.paused = std::mem::take(&mut self.updates.restart);
        }
        self.quitting = false;
        self.closing.clear();
        if self.system_terminating {
            self.reply_to_system_quit(false);
        }
    }

    /// The question that stopped a Quit has been answered. A Restart to
    /// Update it stopped goes on as one.
    pub(super) fn resume_quit(&mut self) -> Task<Message> {
        #[cfg(feature = "public-updates")]
        {
            self.updates.restart |= std::mem::take(&mut self.updates.paused);
        }
        self.begin_quit()
    }

    pub(super) fn forget_paused_restart(&mut self) {
        #[cfg(feature = "public-updates")]
        {
            self.updates.paused = false;
        }
    }

    pub(super) fn quit_wanted(&self) -> bool {
        self.quit_in_progress() || self.close_prompts.values().any(|s| *s == Scope::Quit)
    }

    fn reply_to_system_quit(&mut self, should_terminate: bool) {
        self.system_terminating = false;
        self.system_quit_check_queued = false;
        #[cfg(not(headless))]
        {
            if should_terminate {
                prev::pdf::ocr::finish_before_exit();
            }
            winit::platform::termination::reply(should_terminate);
        }
        #[cfg(headless)]
        self.system_quit_replies.push(should_terminate);
    }

    pub(super) fn system_quit_requested(&mut self) -> Task<Message> {
        // A native request received inside a blocking menu is already
        // vetoed by winit before Iced regains control of the event loop.
        #[cfg(not(headless))]
        if !winit::platform::termination::is_pending() {
            return Task::none();
        }
        if self.system_terminating {
            return Task::none();
        }
        #[cfg(feature = "public-updates")]
        {
            self.updates.restart = false;
        }
        self.forget_paused_restart();
        self.system_terminating = true;
        self.quitting = false;
        self.begin_quit()
    }

    /// Something an answer brought, or its refusal, may release a print, an
    /// export or a copy.
    pub(super) fn leave_once_arrived(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        self.for_each_pdf_mut(|id, pdf| {
            if let Some(left) = pdf.leave_once_arrived() {
                tasks.push(left.map(move |message| Message::Pdf(id, message)));
            }
        });
        Task::batch(tasks)
    }

    /// The document in front of window `id`, if it asks whether to go on
    /// without what has not arrived and the question has stood a moment.
    pub(super) fn late_question(&mut self, id: window::Id) -> Option<DocId> {
        let doc = self.active(id)?;
        let stands = self.keyboard_layer(id, self.windows.get(&id)?) == KeyboardLayer::Reader
            && (self.pdf_mut(doc).is_some_and(|pdf| pdf.late_stands())
                || self
                    .images_mut(doc)
                    .is_some_and(|images| images.late_stands()));
        stands.then_some(doc)
    }

    pub(super) fn close_wait_over(&mut self, id: DocId) -> Task<Message> {
        let scope = self.closing.get(&id).map(|wait| wait.scope);
        self.stop_closing(id);
        // What it waits for may never come, so closing without it is offered.
        if self.pdf_mut(id).is_some_and(PdfWindow::ask_late_close) {
            return self.focus_doc(id);
        }
        if self.images_mut(id).is_some_and(ImageWindow::ask_late_close) {
            let scope = scope.filter(|scope| *scope != Scope::Quit);
            self.close_prompts.insert(id, scope.unwrap_or(Scope::Tab));
            return self.focus_doc(id);
        }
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
        self.forget_paused_restart();
        self.begin_quit()
    }

    pub fn begin_quit(&mut self) -> Task<Message> {
        self.close_next.clear();
        let mut docs = self.all_docs();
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
        // A window going away has saved. Asked again, it would still be saving
        // when it is gone, and come back.
        docs.retain(|&doc| !self.leaves_saved(doc));
        Task::batch(
            docs.into_iter()
                .map(|doc| self.wait_for_close(doc, Scope::Quit))
                .chain([limit]),
        )
    }

    fn leaves_saved(&self, doc: DocId) -> bool {
        self.save_state(doc) == SaveState::Saved
            && (self.locate(doc)).is_some_and(|(id, _)| self.windows[&id].closing_native)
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
                quit()
            } else {
                // No windows remain. Use the same bounded retry as Quit.
                self.begin_quit()
            }
        } else {
            Task::none()
        }
    }
}

impl Document {
    pub(super) fn save_state(&self) -> SaveState {
        if let Some(pdf) = &self.pdf {
            return pdf.save_state();
        }
        if let Some(md) = &self.markdown {
            if md.is_saving() || md.rename_in_progress() || self.markdown_outputs > 0 {
                return SaveState::Saving;
            }
            return if !md.has_unsaved_edits() {
                SaveState::Saved
            } else if md.save_failed() {
                SaveState::Failed
            } else {
                SaveState::Owed
            };
        }
        self.images
            .as_ref()
            .map_or(SaveState::Saved, |images| images.save_state())
    }

    /// Whether the window shows anything its file does not hold.
    pub(super) fn has_unsaved_edits(&self) -> bool {
        self.save_state() != SaveState::Saved
            || (self.images.as_ref()).is_some_and(|images| images.has_unexported_markup())
    }

    pub(super) fn ask_unsaved(&mut self) {
        if let Some(pdf) = self.pdf.as_mut() {
            pdf.ask_unsaved();
        }
        if let Some(images) = self.images.as_mut() {
            images.ask_unsaved();
        }
        if let Some(md) = self.markdown.as_mut() {
            md.request_close();
        }
    }
}
