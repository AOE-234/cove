//! Validate before creating any tabs, retain stable document IDs, and only
//! start a document worker for a tab when it is about to be shown.
use super::*;

fn same_file(a: &Reference, b: &Reference) -> bool {
    if a.path == b.path {
        return true;
    }
    (a.identity.dev, a.identity.ino) == (b.identity.dev, b.identity.ino)
}

fn compatible(view: View, kind: FileKind) -> bool {
    matches!(
        (view, kind),
        (View::Pdf { .. }, FileKind::Pdf)
            | (View::Markdown { .. }, FileKind::Markdown)
            | (View::Photos { .. }, FileKind::Image(_) | FileKind::Svg)
    )
}

impl Prev {
    fn session_owner(&self, file: &Reference) -> Option<DocId> {
        self.windows
            .values()
            .flat_map(|window| &window.tabs)
            .find_map(|tab| {
                let Content::Document(document) = &tab.content else {
                    return None;
                };
                if document.kind.is_err() {
                    return None;
                }
                (document.images.is_none() && document.shown_path() == file.path
                    || document
                        .images
                        .as_ref()
                        .is_some_and(|images| images.opened_paths().any(|p| p == file.path))
                    || document
                        .pdf
                        .as_ref()
                        .and_then(|pdf| pdf.pending_rename_target())
                        == Some(&file.path)
                    || self.snapshot_tab(tab).is_some_and(|saved| {
                        saved.files.iter().any(|other| same_file(file, other))
                    }))
                .then_some(tab.id)
            })
    }

    pub(in crate::app) fn session_checked(
        &mut self,
        ticket: u64,
        files: Vec<Option<FileKind>>,
    ) -> Task<Message> {
        if ticket != self.session.ticket {
            return Task::none();
        }
        let Some((request, _)) = self.session.pending.take() else {
            return Task::none();
        };
        let launch = matches!(request.intent, Intent::Launch);
        if self.quit_in_progress()
            || (launch && (!self.windows.is_empty() || !self.open_batches.is_empty()))
        {
            return Task::none();
        }
        // A rejected image can reappear via a different tab's folder scan.
        // Only restrict the directories that could rediscover it. Use the
        // scanner's own name check and the paths already resolved at open.
        let restricted: BTreeSet<PathBuf> = request
            .files()
            .enumerate()
            .filter(|(i, (_, view))| {
                !matches!(files.get(*i), Some(Some(kind)) if compatible(*view, *kind))
            })
            .filter_map(|(_, (file, _))| {
                image_window::image_source_by_extension(&file.path)?;
                Some(file.path.parent()?.to_owned())
            })
            .collect();
        let mut remaining = files.into_iter();
        let mut tasks = vec![];
        let mut front = None;
        let mut skipped = false;
        let mut seen = Vec::new();
        for group in request.windows {
            let mut tabs: Vec<Ready> = Vec::new();
            let mut active = 0;
            let mut existing_selection = None;
            for (index, mut tab) in group.tabs.into_iter().enumerate() {
                if let View::Photos { listed_only, .. } = &mut tab.view {
                    // Preserve the restriction before pruning, including when
                    // this tab stays asleep until the next quit or close.
                    *listed_only |= match tab.files.as_slice() {
                        [file] => file
                            .path
                            .parent()
                            .is_none_or(|dir| restricted.contains(dir)),
                        _ => true,
                    };
                }
                let mut kinds = Vec::new();
                let mut current = None;
                let mut kept = Vec::new();
                for (i, mut file) in tab.files.into_iter().enumerate() {
                    let Some(kind) = remaining
                        .next()
                        .flatten()
                        .filter(|kind| compatible(tab.view, *kind))
                    else {
                        skipped = true;
                        continue;
                    };
                    if let Ok(found) = FileIdentity::of_path(&file.path)
                        && file.identity.is_but_for_the_drive(&found)
                    {
                        file.identity = found;
                    }
                    if seen.iter().any(|other| same_file(&file, other)) {
                        if i == tab.current && index == group.active {
                            // A second name for the selected document should
                            // select the surviving tab, even in another group.
                            if let Some(slot) = tabs.iter().position(|ready| {
                                ready.tab.files.iter().any(|other| same_file(&file, other))
                            }) {
                                active = slot;
                            } else {
                                existing_selection = self.session_owner(&file);
                            }
                        }
                        continue;
                    }
                    if !launch && let Some(existing) = self.session_owner(&file) {
                        if i == tab.current && index == group.active {
                            existing_selection = Some(existing);
                        }
                        continue;
                    }
                    if i == tab.current {
                        current = Some(kept.len());
                    }
                    seen.push(file.clone());
                    kept.push(file);
                    kinds.push(kind);
                }
                if kept.is_empty() {
                    continue;
                }
                if current.is_none()
                    && let View::Photos { zoomed, .. } = &mut tab.view
                {
                    // The selected photo is unavailable. A surviving photo
                    // should open fitted, without inheriting its neighbor's view.
                    *zoomed = None;
                }
                tab.current = current.unwrap_or(0);
                tab.files = kept;
                if index <= group.active {
                    active = tabs.len();
                }
                tabs.push(Ready { tab, kinds });
            }
            if tabs.is_empty() {
                front = existing_selection.or(front);
                continue;
            }
            let slot = match request.intent {
                Intent::Reopen(slot) => slot,
                Intent::Launch => None,
            };
            let mut target = slot
                .map(|(id, _)| id)
                .filter(|&id| self.tab_window(id).is_some());
            if target.is_none() {
                self.next_frame = group.frame.map(displays::fit);
            }
            let mut selected = None;
            for (index, ready) in tabs.into_iter().enumerate() {
                let current = ready.tab.current;
                let content = Content::Document(Document::new(
                    ready.tab.files[current].path.clone(),
                    Ok(Some(ready.kinds[current])),
                ));
                let (doc, opened) = self.insert_document(content, target);
                tasks.push(opened);
                self.session.sleeping.insert(doc, ready);
                target = self.locate(doc).map(|(id, _)| id);
                if let Some((id, index)) = slot
                    && let Some((home, from)) = self.locate(doc)
                    && home == id
                {
                    self.windows.get_mut(&id).unwrap().move_tab(from, index);
                }
                if index == active {
                    selected = Some(doc);
                }
            }
            self.next_frame = None;
            if let (Some(id), Some(doc)) = (target, selected) {
                tasks.push(self.select(id, doc));
                front = existing_selection.or(Some(doc));
            }
        }
        #[cfg(feature = "public-updates")]
        if launch && self.updates.restore.is_some() {
            self.updates.opening = true;
            if !self.updates.extra.is_empty() {
                let extra = std::mem::take(&mut self.updates.extra);
                tasks.push(self.open_paths(extra));
            }
        }
        if let Some(doc) = front {
            tasks.push(self.focus_opened_doc(doc));
            if launch {
                tasks.push(self.refresh_recent_files());
            }
        } else if launch || (self.windows.is_empty() && self.open_batches.is_empty()) {
            tasks.push(self.new_start_window());
        }
        if skipped {
            let target = front
                .or_else(|| self.front_doc())
                .or_else(|| self.windows.values().next().map(|w| w.active_tab().id));
            if let Some(tab) = target.and_then(|id| self.tab_mut(id)) {
                tab.notice = Some(prev::fl!("session-file-unavailable"));
            }
        }
        Task::batch(tasks)
    }

    pub(in crate::app) fn wake_session_tabs(&mut self, task: Task<Message>) -> Task<Message> {
        if self.session.sleeping.is_empty() || self.quit_in_progress() {
            return task;
        }
        let docs = self
            .windows
            .values()
            .filter(|window| !window.closing_native)
            .map(|window| window.active_tab().id)
            .filter(|id| self.session.sleeping.contains_key(id))
            .collect::<Vec<_>>();
        if docs.is_empty() {
            return task;
        }
        Task::batch(
            std::iter::once(task).chain(docs.into_iter().map(|doc| self.wake_session_tab(doc))),
        )
    }

    pub(in crate::app) fn wake_session_tab(&mut self, doc: DocId) -> Task<Message> {
        if self.locate(doc).is_none() {
            return Task::none();
        }
        let Some(Ready { tab, kinds }) = self.session.sleeping.remove(&doc) else {
            return Task::none();
        };
        let path = &tab.files[tab.current].path;
        let (reader, loading) = match tab.view {
            View::Pdf { place } => {
                let (mut pdf, loading) = self.prepare_pdf(path);
                if place.is_some() {
                    pdf.restore_reading_place(place);
                }
                (
                    Reader::Pdf(Box::new(pdf)),
                    loading.map(move |msg| Message::Pdf(doc, msg)),
                )
            }
            View::Markdown {
                size,
                full_width,
                outline,
                ..
            } => {
                let (mut md, loading) = self.prepare_markdown(path);
                md.restore_outline(outline);
                md.set_reading_preferences(size, full_width);
                (
                    Reader::Markdown(Box::new(md)),
                    loading.map(move |msg| Message::Markdown(doc, msg)),
                )
            }
            View::Photos { listed_only, .. } => {
                self.session.photos.insert(
                    doc,
                    tab.files
                        .iter()
                        .map(|file| {
                            (
                                file.path.clone(),
                                Photo {
                                    identity: file.identity.clone(),
                                    restoring: true,
                                },
                            )
                        })
                        .collect(),
                );
                let files = tab
                    .files
                    .iter()
                    .zip(kinds)
                    .map(|(file, kind)| {
                        let source = match kind {
                            FileKind::Image(format) => Source::Raster(format),
                            FileKind::Svg => Source::Svg,
                            _ => unreachable!("verified photo format"),
                        };
                        (file.path.clone(), source)
                    })
                    .collect();
                let (mut images, loading) = self.prepare_images(files);
                images.begin_session_restore();
                let select = images.update(image_window::Message::Select(tab.current));
                // The session owns the zoom and position. Only the filmstrip
                // comes from the reading place of the selected picture.
                if self.places.enabled()
                    && let Some(place) = self.places.get(path)
                {
                    images.restore_filmstrip(place);
                }
                let discover = if listed_only {
                    Task::none()
                } else {
                    images.discover_folder()
                };
                let scale =
                    self.attach_reader(doc, |document| document.images = Some(Box::new(images)));
                let resize = self.with_images(doc, |images| images.set_device_scale(scale));
                let load = Task::batch([loading, select, discover])
                    .map(move |msg| Message::Image(doc, msg));
                (Reader::Photos, Task::batch([load, resize]))
            }
        };
        self.session.opening.insert(doc, Opening { tab, reader });
        loading
    }

    fn attach_reader(&mut self, doc: DocId, attach: impl FnOnce(&mut Document)) -> f32 {
        let (id, index) = self.locate(doc).expect("a live session tab");
        let window = self.windows.get_mut(&id).unwrap();
        let active = index == window.active;
        let active = active || window.pair().is_some_and(|pair| pair.other(doc).is_some());
        let current = &mut window.tabs[index];
        let Content::Document(document) = &mut current.content else {
            unreachable!("session tabs are documents");
        };
        attach(document);
        current.set_fullscreen(window.fullscreen);
        current.set_pointer_inside(window.pointer_inside);
        current.set_pdf_active(active);
        window.device_scale
    }

    // Check the actual worker reply as well as the launch probe. In
    // particular, a dormant tab may be selected hours after its preflight.
    pub(in crate::app) fn check_session_load(
        &mut self,
        message: &mut Message,
    ) -> Option<(DocId, View)> {
        if let Message::Markdown(id, markdown::Message::Restore(geometry, anchor)) = message
            && let Some(y) = self.session.markdown_scroll.remove(id)
        {
            // Rebase the first layout on the saved position. Scrolling before
            // this reply loses to the empty document's original top anchor.
            geometry.y = y.clamp(0.0, geometry.extent.max(0.0));
            *anchor = geometry.anchor();
        }
        if self.session.opening.is_empty() && self.session.photos.is_empty() {
            return None;
        }
        let (doc, actual) = match message {
            Message::Pdf(id, pdf_window::Message::Opened(result)) => {
                let opening = self.session.opening.get(id)?;
                let Reader::Pdf(pdf) = &opening.reader else {
                    return None;
                };
                let file = &opening.tab.files[0];
                (
                    *id,
                    result.is_ok()
                        && pdf.opening_stamp().map(pdf_file_identity).as_ref()
                            == Some(&file.identity)
                        && file.identity.require_at(&file.path).is_ok(),
                )
            }
            Message::Markdown(
                id,
                markdown::Message::Loaded(result) | markdown::Message::FileLoaded(0, _, result),
            ) => {
                let opening = self.session.opening.get(id)?;
                let Reader::Markdown(_) = &opening.reader else {
                    return None;
                };
                let file = &opening.tab.files[0];
                (
                    *id,
                    result
                        .as_ref()
                        .is_ok_and(|(_, identity)| identity == &file.identity)
                        && file.identity.require_at(&file.path).is_ok(),
                )
            }
            Message::Image(id, image_window::Message::Loaded(index, load, result)) => {
                let images = self.images_mut(*id)?;
                if !images.is_current_load(*index, *load) {
                    return None;
                }
                let path = images.item_path(*index)?.to_owned();
                let pending = self.session.photos.get_mut(id)?;
                let file = pending.remove(&path)?;
                if pending.is_empty() {
                    self.session.photos.remove(id);
                }
                if !file.restoring {
                    return None;
                }
                if let Ok(image) = result
                    && (image.session_identity().as_ref() != Some(&file.identity)
                        || file.identity.require_at(&path).is_err())
                {
                    *result = Err(prev::fl!("session-file-unavailable"));
                }
                if *index != self.session.opening.get(id)?.tab.current {
                    return None;
                }
                let selected = self.images_mut(*id)?.current_path() == path;
                (*id, result.is_ok() && selected)
            }
            _ => return None,
        };
        let Opening { tab, reader } = self.session.opening.remove(&doc)?;
        if matches!(reader, Reader::Photos) {
            return actual.then_some((doc, tab.view));
        }
        if !actual {
            // Drop the reader (including the Markdown watcher). Keep a
            // closable error tab, never a handle to the new occupant.
            if let Content::Document(document) = &mut self.tab_mut(doc)?.content {
                document.kind = Err(prev::fl!("session-file-unavailable"));
            }
            *message = Message::Nothing;
            return None;
        }
        let scale = self.attach_reader(doc, |document| match reader {
            Reader::Pdf(pdf) => document.pdf = Some(pdf),
            Reader::Markdown(md) => document.markdown = Some(md),
            Reader::Photos => unreachable!(),
        });
        if let Some(pdf) = self.pdf_mut(doc) {
            // Before Opened there is no canvas to update. Use the current
            // window's scale for the very first layout.
            let _ = pdf.set_device_scale(scale);
        }
        Some((doc, tab.view))
    }

    pub(in crate::app) fn restore_session_view(&mut self, doc: DocId, view: View) -> Task<Message> {
        match view {
            View::Markdown { y, .. } if y > 0.0 => {
                self.session.markdown_scroll.insert(doc, y);
                Task::none()
            }
            View::Photos {
                zoomed: Some([zoom, x, y]),
                ..
            } => self.with_images(doc, |images| images.restore_session_view(zoom, x, y)),
            _ => Task::none(),
        }
    }
}
