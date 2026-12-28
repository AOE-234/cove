use super::*;

impl Prev {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        use prev::image::canvas::CanvasEvent as Image;
        use prev::pdf::viewer::PdfMessage as Pdf;
        let local = match &message {
            Message::Pdf(
                doc,
                pdf_window::Message::Viewer(m) | pdf_window::Message::SplitViewer(m),
            ) => {
                let mut result = m;
                while let Pdf::Fresh(_, inner) = result {
                    result = inner;
                }
                matches!(
                    result,
                    Pdf::TileReady(..)
                        | Pdf::PreviewReady(..)
                        | Pdf::DisplayReady(..)
                        | Pdf::ViewChanged(_)
                        | Pdf::UserViewChanged(_)
                        | Pdf::CanvasView(_)
                        | Pdf::Panning(_)
                        | Pdf::Zoom(_)
                        | Pdf::ZoomStill
                )
                .then_some(*doc)
            }
            Message::Image(
                doc,
                image_window::Message::Canvas(Image::ViewChanged { .. } | Image::ZoomBy { .. })
                | image_window::Message::SplitCanvas(
                    Image::ViewChanged { .. } | Image::ZoomBy { .. },
                ),
            )
            | Message::Markdown(
                doc,
                markdown::Message::Scrolled(_) | markdown::Message::SplitScrolled(_),
            ) => Some(*doc),
            _ => None,
        };
        let before_chrome = self.chrome_signature();

        let customizing = self.customizing_window();
        let confirm_system_quit = matches!(
            &message, Message::SystemQuitReady(ticket)
                if self.quit_in_progress() && *ticket == self.system_quit_ticket
        );
        // Cove's own save of a file the Move to Trash warning is asking
        // about: the warning then knows the file as written.
        let as_written = |pdf: &mut PdfWindow| {
            let stamp = pdf.document()?.last_stamp()?;
            Some((pdf.path().to_owned(), pdf_file_identity(stamp)))
        };
        let written = match &message {
            Message::Pdf(doc, pdf_window::Message::Saved(_, _, Ok(()))) => {
                self.pdf_mut(*doc).and_then(as_written)
            }
            Message::FinalSaveDone(doc, pdf_window::Message::Saved(_, _, Ok(()))) => self
                .pending_saves
                .get_mut(doc)
                .and_then(Tab::pdf_mut)
                .and_then(as_written),
            Message::Markdown(
                doc,
                markdown::Message::SaveFinished(markdown::edit::SaveOutcome::Saved {
                    identity,
                    ..
                }),
            ) => self
                .markdown_mut(*doc)
                .map(|md| (md.path().to_owned(), identity.clone())),
            Message::Image(doc, image_window::Message::Saved(index, _, Ok(()))) => self
                .images_mut(*doc)
                .and_then(|images| images.item_path(*index).map(Path::to_owned))
                .and_then(|path| {
                    let identity = self.images_mut(*doc)?.file_identity(&path)?;
                    Some((path, identity))
                }),
            Message::Image(doc, image_window::Message::MetadataSaved(_, Ok(()))) => {
                self.images_mut(*doc).and_then(|images| {
                    let path = images.current_path().to_owned();
                    Some((path.clone(), images.file_identity(&path)?))
                })
            }
            _ => None,
        };
        if let Some((path, identity)) = written {
            self.trash_saw_save(&path, identity);
        }
        let saved = match &message {
            Message::Pdf(doc, pdf_window::Message::Saved(_, _, Ok(()))) => {
                self.pdf_mut(*doc).map(|pdf| pdf.path().to_owned())
            }
            Message::Image(doc, image_window::Message::Saved(index, _, Ok(()))) => self
                .images_mut(*doc)
                .and_then(|images| images.item_path(*index).map(|p| p.to_owned())),
            Message::Markdown(
                doc,
                markdown::Message::SaveFinished(markdown::edit::SaveOutcome::Saved { .. }),
            ) => self.markdown_mut(*doc).map(|m| m.path().to_owned()),
            _ => None,
        };
        if let Some(path) = saved {
            if self.previews_on() {
                self.invalidate_saved_picture(&path);
            }
            self.folder_saved(path);
        }
        let export_error = match &message {
            Message::Pdf(
                doc,
                pdf_window::Message::Export(pdf_window::ExportMessage::Done(Err(_))),
            )
            | Message::Image(
                doc,
                image_window::Message::Exported(_, _, Err(_))
                | image_window::Message::MarkupExported(_, _, _, Err(_)),
            )
            | Message::Markdown(
                doc,
                markdown::Message::Exported(Err(_))
                | markdown::Message::SaveAsCopyFinished(markdown::edit::SaveCopyOutcome::Failed(_)),
            ) if self.closing.contains_key(doc) || self.quit_wanted() => Some(*doc),
            _ => None,
        };
        let mut message = message;
        let view = self.check_session_load(&mut message);
        let task = self.update_inner(message);
        let task = if let Some(doc) = export_error {
            self.stop_closing(doc);
            if self.quit_wanted() {
                self.cancel_quit();
            }
            Task::batch([task, self.focus_doc(doc)])
        } else {
            task
        };
        let task = if let Some((doc, view)) = view {
            Task::batch([task, self.restore_session_view(doc, view)])
        } else {
            task
        };
        let task = if self.chrome_signature() != before_chrome {
            Task::batch([task, self.sync_all_window_chrome()])
        } else {
            task
        };
        let task = {
            let current = self.customizing_window();
            if current == customizing {
                task
            } else {
                let sync = |id, movable| {
                    with_live_title_bar(id, move |handle| {
                        prev::title_bar_macos::set_movable(handle, movable);
                        Message::Nothing
                    })
                };
                Task::batch(
                    customizing
                        .map(|id| sync(id, true))
                        .into_iter()
                        .chain(current.map(|id| sync(id, false)))
                        .chain(std::iter::once(task)),
                )
            }
        };
        // Windows waiting to close, or prev to quit, look again now that
        // something may have been written.
        let sync = self.sync_duplicate_tabs();
        let left = self.leave_once_arrived();
        let task = Task::batch([task, sync, left, self.settle_closing(confirm_system_quit)]);
        let task = Task::batch([task, self.open_held_probes()]);
        // Files waiting to go to the Trash, once their tabs have closed.
        let task = Task::batch([task, self.settle_trash()]);
        let task = Task::batch([task, self.settle_renames()]);
        let task = Task::batch([task, self.sync_folders()]);
        let task = self.wake_session_tabs(task);
        self.close_paste_menus(true);
        for window in self
            .windows
            .values_mut()
            .filter(|w| w.comparison_state.is_some())
        {
            window.check_pair();
        }
        self.one_side_panel();
        // A PDF window opened or closed: the others, idle ones too, keep
        // to their new share of tile memory at once.
        let shares = prev::pdf::tile_budget::changes();
        if shares != self.tile_shares_seen {
            self.tile_shares_seen = shares;
            for window in self.windows.values_mut() {
                if let Some(other) = window.pair().and_then(|p| p.other(window.active_tab().id))
                    && let Some(tab) = window.tabs.iter_mut().find(|tab| tab.id == other)
                    && let Content::Document(document) = &mut tab.content
                    && let Some(pdf) = document.pdf.as_mut()
                {
                    pdf.fit_tile_memory();
                }
                let tab = window.active_tab_mut();
                if let Content::Document(document) = &mut tab.content {
                    if let Some(pdf) = document.pdf.as_mut() {
                        pdf.fit_tile_memory();
                    }
                    // An image's Markup is a PDF viewer with its own share.
                    if let Some(images) = document.images.as_mut() {
                        images.fit_tile_memory();
                    }
                }
            }
        }
        // A file a document window opened or closed, or images it took or
        // let go: the previews wanted change, as its row keeps its tile
        // while a window shows it. So do they when a start window shows
        // other rows, or closes.
        let task = {
            let documents_changed = self.note_open_files();
            // A start window opened, closed, resized, scrolled or searched:
            // a look at its rows' files under way is let go, and the
            // previews wanted change.
            let rows = self.start_rows();
            let rows_changed = rows != self.rows_seen;
            if rows_changed {
                self.rows_seen = rows;
                self.broadcast_recent_files();
                self.start_generation += 1;
                if let Some(cancel) = &self.recheck_running {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            if documents_changed || rows_changed {
                Task::batch([task, self.make_previews()])
            } else {
                task
            }
        };
        self.sync_pairing();
        let task = Task::batch([task, self.fit_pictures(false)]);
        let menu = self.menu_state();
        prev::menu_macos::sync_menu_state(menu);
        #[cfg(feature = "public-updates")]
        self.sync_updates(menu.dialog_open);
        prev::share_macos::set_prefs(
            &self.settings.share_apps,
            &self.settings.share_order,
            &self.settings.share_hidden,
        );
        prev::share_macos::set_document(self.focused.and_then(|id| {
            let window = self.windows.get(&id)?;
            let Content::Document(document) = &window.active_tab().content else {
                return None;
            };
            Some((
                window.surface?,
                window
                    .active_tab()
                    .content
                    .share_path(self.keyboard_layer(id, window) != KeyboardLayer::Reader)?,
                document.held_share_status(),
            ))
        }));
        for window in self.windows.values_mut() {
            if let Some(surface) = window.surface {
                let blocked = matches!(
                    &window.active_tab().content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.rename_in_progress()
                );
                if window.last_dnd_blocked != Some((surface, blocked)) {
                    prev::dnd::set_surface_blocked(surface, blocked);
                    window.last_dnd_blocked = Some((surface, blocked));
                }
                let edited = matches!(
                    &window.active_tab().content,
                    Content::Document(document) if document.has_unsaved_edits()
                );
                if window.last_edited != Some((surface, edited)) {
                    prev::menu_macos::set_document_edited(surface, edited);
                    window.last_edited = Some((surface, edited));
                }
            }
        }
        // After the Share menu has the window's new status: a file waiting
        // for its edits goes to the service chosen once they are written.
        let task = Task::batch([task, self.settle_share()]);
        if let Some(doc) = local
            && let Some((window, _)) = self.locate(doc)
            && self.chrome_signature() == before_chrome
        {
            prev_frame_timing::scope_document(window);
        }
        Task::batch([task, self.time_notices(), self.write_preferences()])
    }

    /// A window shows one panel on its right at a time: one of its own,
    /// such as the inspector, opened while the assistant was open, closes
    /// the assistant. Opening the assistant closes the window's own.
    fn one_side_panel(&mut self) {
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            let Content::Document(document) = &mut tab.content else {
                continue;
            };
            let Some(panel) = tab.assistant.as_mut().filter(|panel| panel.open) else {
                continue;
            };
            if document.has_side_panel() {
                panel.open = false;
                document.set_assistant_shown(false);
            }
        }
    }

    /// Notices currently held by each tab.
    fn current_notices(&self) -> impl Iterator<Item = (DocId, impl Iterator<Item = &str>)> {
        self.windows
            .values()
            .flat_map(|window| &window.tabs)
            .filter_map(|tab| {
                let doc = match &tab.content {
                    Content::Document(d) => Some(d),
                    _ => None,
                };
                let mut notices = tab
                    .notice
                    .as_deref()
                    .into_iter()
                    .chain(doc.and_then(Document::zoom_notice))
                    .chain(doc.and_then(|d| d.pdf.as_ref()?.notice()))
                    .chain(doc.and_then(|d| d.markdown.as_ref()?.notice()))
                    .chain(
                        doc.and_then(|d| d.images.as_ref())
                            .into_iter()
                            .flat_map(|i| i.notice_iter()),
                    )
                    .peekable();
                notices.peek()?;
                Some((tab.id, notices))
            })
    }

    /// Notices that have just appeared go away after NOTICE_TIME, unless
    /// they have been replaced or dismissed by then.
    pub fn time_notices(&mut self) -> Task<Message> {
        let mut count = 0;
        if self.current_notices().all(|(id, notices)| {
            count += 1;
            self.notices_seen
                .get(&id)
                .is_some_and(|seen| notices.eq(seen.iter().map(String::as_str)))
        }) && count == self.notices_seen.len()
        {
            return Task::none();
        }
        let now: BTreeMap<_, Vec<_>> = self
            .current_notices()
            .map(|(id, notices)| (id, notices.map(str::to_owned).collect()))
            .collect();
        let mut timers = Vec::new();
        for (id, notices) in &now {
            let seen = self.notices_seen.get(id);
            for notice in notices {
                if seen.is_some_and(|seen| seen.contains(notice)) {
                    continue;
                }
                let (id, notice) = (*id, notice.clone());
                timers.push(Task::perform(prev::bg::delay(NOTICE_TIME), move |_| {
                    Message::NoticeExpired(id, notice.clone())
                }));
            }
        }
        self.notices_seen = now;
        Task::batch(timers)
    }

    /// Clears `notice` from window `id`, wherever it still shows.
    pub fn expire_notice(&mut self, id: DocId, notice: &str) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.notice.as_deref() == Some(notice) {
            tab.notice = None;
        }
        if let Content::Document(document) = &mut tab.content {
            if document.zoom_notice() == Some(notice)
                && let Some(reading) = document.reading_mut()
            {
                reading.zoom_notice = false;
            }
            document.dismiss_notice(notice);
        }
    }

    pub(super) fn record_shortcut_event(&mut self, message: &Message) -> Option<Task<Message>> {
        if let Some(owner) = self.shortcut_editor.active() {
            match message {
                Message::Key(id, key, modifiers) if *id == owner => {
                    return Some(self.record_shortcut(key.clone(), *modifiers));
                }
                Message::EscapeCaptured(id) if *id == owner => {
                    self.shortcut_editor.cancel();
                    return Some(Task::none());
                }
                Message::External(External::Menu(_)) => return Some(Task::none()),
                Message::WindowUnfocused(id)
                | Message::WindowClosed(id)
                | Message::CloseSettings(id)
                    if *id == owner =>
                {
                    self.shortcut_editor.cancel()
                }
                Message::SettingsTab(_) => self.shortcut_editor.cancel(),
                _ => {}
            }
        }
        None
    }
}
