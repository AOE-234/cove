//! Resolve placement before adding any of an open request's tabs.
use super::*;
use iced::futures::{StreamExt, channel::oneshot, stream::FuturesUnordered};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Probed {
    order: usize,
    pub(super) path: PathBuf,
    pub(super) kind: Result<Option<FileKind>, String>,
    pub(super) metadata: Option<std::fs::Metadata>,
}

#[derive(Default)]
struct Group {
    target: Option<window::Id>,
    tabs: BTreeMap<usize, DocId>,
}

pub(super) struct Batch {
    from: OpenFrom,
    start: Option<window::Id>,
    strip: Option<window::Id>,
    reading: Group,
    viewer: Group,
    seen: std::collections::HashSet<PathBuf>,
    photo: Option<DocId>,
    photos: std::collections::BTreeSet<usize>,
    requested_count: usize,
    focused: bool,
    closed_start: bool,
    #[cfg(target_os = "macos")]
    proof: Option<preview_open::Opening>,
}

type Probe = fn(&Path) -> std::io::Result<Option<FileKind>>;

pub(super) fn probe_paths(
    paths: Vec<PathBuf>,
    detect: Probe,
) -> impl iced::futures::Stream<Item = (Vec<Probed>, bool)> + Send {
    let pending: FuturesUnordered<_> = paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            let (sender, receiver) = oneshot::channel();
            let requested = path.clone();
            let _ = std::thread::Builder::new()
                .name("prev-file-probe".into())
                .spawn(move || {
                    let canonical = prev_store::paths::canonical(&requested);
                    let kind = detect(&canonical).map_err(|error| error.to_string());
                    // Explicit pictures may spend the entire visit as
                    // thumbnails. Remember the revision here on the probe
                    // thread, never by looking up the filename again at quit.
                    // The Mac's Recent Files rows can use this same lookup.
                    let metadata = match kind {
                        Ok(Some(FileKind::Image(_) | FileKind::Svg)) => canonical.metadata().ok(),
                        #[cfg(target_os = "macos")]
                        Ok(Some(_)) => canonical.metadata().ok(),
                        _ => None,
                    };
                    let _ = sender.send(Probed {
                        order: index,
                        path: canonical,
                        kind,
                        metadata,
                    });
                });
            async move {
                receiver.await.unwrap_or_else(|_| Probed {
                    order: index,
                    path,
                    kind: Err("File probe stopped before identifying the file.".into()),
                    metadata: None,
                })
            }
        })
        .collect();

    iced::futures::stream::unfold(pending, |mut pending| async move {
        let first = pending.next().await?;
        let mut ready = vec![first];
        // Coalesce the usual local batch and open its first file in request
        // order. A slow probe only delays that file, never the rest of the batch.
        let deadline = futures_timer::Delay::new(Duration::from_millis(24));
        iced::futures::pin_mut!(deadline);
        while !pending.is_empty() {
            use iced::futures::future::{Either, select};
            match select(pending.next(), deadline.as_mut()).await {
                Either::Left((Some(next), _)) => ready.push(next),
                _ => break,
            }
        }
        ready.sort_unstable_by_key(|file| file.order);
        let done = pending.is_empty();
        Some(((ready, done), pending))
    })
}

#[derive(Debug, Clone, Copy)]
pub enum OpenFrom {
    External,
    Window(window::Id),
    Start(window::Id),
    NewTab(window::Id),
    NewWindow,
    /// A file explicitly dropped to open it as a tab, including the canvas
    /// Open in New Tab card. Ordinary Open commands still focus an owner.
    Strip(window::Id),
}

enum Incoming {
    File(PathBuf, Result<Option<FileKind>, String>),
    Photos(Vec<(usize, PathBuf, Source)>),
    Existing(DocId, PathBuf),
    AnotherView(DocId, PathBuf, FileKind),
}

impl Incoming {
    fn kind(&self) -> Kind {
        match self {
            Self::File(_, Ok(Some(FileKind::Pdf))) | Self::AnotherView(_, _, FileKind::Pdf) => Kind::Reading,
            Self::AnotherView(..) => Kind::Viewer,
            Self::File(_, Ok(Some(FileKind::Markdown))) | Self::Photos(_) => Kind::Viewer,
            _ => Kind::Single,
        }
    }
}

#[cfg(test)]
pub(super) fn finish_probes(app: &mut Prev, task: Task<Message>) -> Task<Message> {
    use iced::futures::executor::block_on;
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        return Task::none();
    };
    let mut result = Vec::new();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message @ Message::FilesProbed(..)) = action {
            result.push(app.update(message));
        }
    }
    Task::batch(result)
}

impl Prev {
    pub(super) fn open_paths(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            return self.new_start_window();
        }
        self.open_from(paths, OpenFrom::External)
    }

    pub(super) fn new_start_window(&mut self) -> Task<Message> {
        self.session.cancel_launch();
        #[cfg(target_os = "macos")]
        let refreshed = self.refresh_recent_files();
        #[cfg(not(target_os = "macos"))]
        let refreshed = Task::none();
        Task::batch([
            refreshed,
            self.open_window(Content::Start(start::Start::default())),
        ])
    }

    pub(super) fn tab_target(&self, id: window::Id, kind: Kind) -> bool {
        self.windows.get(&id).is_some_and(|window| {
            window.kind == kind
                && self.keyboard_layer(id, window) == KeyboardLayer::Reader
                && !window.closing_native
                && !self
                    .close_prompts
                    .values()
                    .any(|scope| *scope == Scope::Window(id))
                && !window.tabs.iter().any(|tab| {
                    self.closing
                        .get(&tab.id)
                        .is_some_and(|wait| matches!(wait.scope, Scope::Window(_) | Scope::Quit))
                })
        })
    }

    fn recent_tab_target(&self, kind: Kind) -> Option<window::Id> {
        self.focus_order
            .iter()
            .rev()
            .copied()
            .chain(self.windows.keys().rev().copied())
            .find(|&id| self.tab_target(id, kind))
    }

    pub(super) fn open_from(&mut self, paths: Vec<PathBuf>, from: OpenFrom) -> Task<Message> {
        self.open_with_probe(paths, from, filetype::detect_path)
    }

    pub(super) fn open_with_probe(
        &mut self,
        paths: Vec<PathBuf>,
        from: OpenFrom,
        detect: Probe,
    ) -> Task<Message> {
        let source = match from {
            OpenFrom::Window(id)
            | OpenFrom::NewTab(id)
            | OpenFrom::Strip(id)
            | OpenFrom::Start(id) => Some(id),
            OpenFrom::External | OpenFrom::NewWindow => None,
        };
        let start = match from {
            OpenFrom::Start(id) => Some(id),
            _ => source.filter(|&id| {
                self.windows
                    .get(&id)
                    .is_some_and(|window| matches!(window.active_tab().content, Content::Start(_)))
            }),
        };
        let strip = match from {
            OpenFrom::Strip(id) => Some(id),
            _ => None,
        };
        if self.quit_in_progress() || paths.is_empty() {
            return Task::none();
        }
        self.session.cancel_launch();
        let prefer_tabs = !matches!(from, OpenFrom::NewWindow)
            && (self.settings.open_in_tabs || matches!(from, OpenFrom::NewTab(_)));
        let target = |kind| {
            if let Some(id) = strip {
                return self.tab_target(id, kind).then_some(id);
            }
            if start.is_some() || !prefer_tabs {
                return None;
            }
            source
                .filter(|&id| self.tab_target(id, kind))
                .or_else(|| self.recent_tab_target(kind))
        };
        let (reading, viewer) = (target(Kind::Reading), target(Kind::Viewer));
        self.open_batch_id += 1;
        let id = self.open_batch_id;
        let requested_count = paths.len();
        self.open_batches.insert(
            id,
            Batch {
                from,
                start,
                strip,
                reading: Group {
                    target: reading,
                    ..Group::default()
                },
                viewer: Group {
                    target: viewer,
                    ..Group::default()
                },
                seen: Default::default(),
                photo: None,
                photos: Default::default(),
                requested_count,
                focused: false,
                closed_start: false,
                #[cfg(target_os = "macos")]
                proof: self.checked_open.take(),
            },
        );
        Task::run(probe_paths(paths, detect), move |(ready, done)| {
            Message::FilesProbed(id, ready, done)
        })
    }

    pub(super) fn opened_probes(
        &mut self,
        id: u64,
        ready: Vec<Probed>,
        done: bool,
    ) -> Task<Message> {
        let Some(mut batch) = self.open_batches.remove(&id) else {
            return Task::none();
        };
        if self.quit_in_progress() {
            return Task::none();
        }
        let opened = self.open_probed(&mut batch, ready);
        let discover = if done
            && batch.requested_count == 1
            && batch.photos.len() == 1
            && let Some(doc) = batch.photo
        {
            self.with_images(doc, ImageWindow::discover_folder)
        } else {
            Task::none()
        };
        if !done {
            self.open_batches.insert(id, batch);
        }
        Task::batch([opened, discover, self.exit_if_done()])
    }

    fn open_probed(&mut self, batch: &mut Batch, ready: Vec<Probed>) -> Task<Message> {
        let mut entries = Vec::new();
        let mut photo_slot = None;
        let mut photo_revisions = BTreeMap::new();
        #[cfg(target_os = "macos")]
        let mut recents = Vec::new();
        for Probed {
            order,
            path,
            kind,
            metadata,
        } in ready
        {
            if !batch.seen.insert(path.clone()) {
                continue;
            }
            // The probe already resolved aliases and the on-disk spelling.
            let existing =
                showing(&self.windows, &path).or_else(|| self.session.sleeping_owner(&path));
            let window_kind = existing.and_then(|doc| self.locate(doc)).map_or_else(
                || match kind {
                    Ok(Some(FileKind::Pdf)) => Kind::Reading,
                    Ok(Some(FileKind::Image(_) | FileKind::Svg | FileKind::Markdown)) => {
                        Kind::Viewer
                    }
                    _ => Kind::Single,
                },
                |(id, _)| self.windows[&id].kind,
            );
            if batch
                .strip
                .is_some_and(|id| window_kind == Kind::Single || !self.tab_target(id, window_kind))
            {
                // A file whose window kind doesn't belong in the dropped tab strip
                // (e.g. a PDF dropped onto a Markdown/Photo tab strip) still opens
                // in its own matching window instead of being silently dropped.
                match window_kind {
                    Kind::Reading => batch.reading.target = self.recent_tab_target(Kind::Reading),
                    Kind::Viewer => batch.viewer.target = self.recent_tab_target(Kind::Viewer),
                    Kind::Single => {}
                }
            }
            #[cfg(target_os = "macos")]
            if let Some(info) = &metadata
                && prev::recents_macos::note_probed_file(&path, info)
            {
                recents.push(start::RecentFile::new(
                    path.clone(),
                    info,
                    self.previews_on(),
                ));
            }
            if let Some(doc) = existing {
                if let Some(target) = batch.strip
                    && !self.closing.contains_key(&doc)
                    && matches!(kind, Ok(Some(FileKind::Pdf)))
                    && self.pdf_mut(doc).is_some_and(|pdf| pdf.path() == path && pdf.awaiting_first_view())
                {
                    self.pending_pdf_views.push((doc, target, path.clone()));
                }
                if batch.strip.is_some()
                    && !self.closing.contains_key(&doc)
                    && let Some((id, _)) = self.locate(doc)
                    && self.tab_target(id, window_kind)
                    && let Ok(Some(kind)) = kind
                    && let Some(Tab { content: Content::Document(d), .. }) = self.tab(doc)
                    && match kind {
                        FileKind::Pdf => d.pdf.as_ref().is_some_and(|pdf| {
                            pdf.path() == path && !pdf.rename_in_progress()
                                && !pdf.awaiting_first_view() && pdf.viewer().is_some()
                        }),
                        FileKind::Markdown => d.markdown.as_ref().is_some_and(|md| md.path() == path),
                        FileKind::Image(_) | FileKind::Svg => d.images.as_ref().is_some_and(|im| im.index_of(&path).is_some()),
                    }
                {
                    self.has_linked_views = true;
                    entries.push((order, Incoming::AnotherView(doc, path, kind)));
                    continue;
                }
                entries.push((order, Incoming::Existing(doc, path)));
                continue;
            }
            let photo = match kind {
                Ok(Some(FileKind::Image(format))) => Some(Source::Raster(format)),
                Ok(Some(FileKind::Svg)) => Some(Source::Svg),
                _ => None,
            };
            if let Some(source) = photo {
                if let Some(info) = &metadata {
                    photo_revisions.insert(
                        path.clone(),
                        prev_store::atomic::FileIdentity::from_metadata(info),
                    );
                }
                let index = *photo_slot.get_or_insert_with(|| {
                    entries.push((order, Incoming::Photos(Vec::new())));
                    entries.len() - 1
                });
                if let (_, Incoming::Photos(files)) = &mut entries[index] {
                    files.push((order, path, source));
                }
            } else {
                entries.push((order, Incoming::File(path, kind)));
            }
        }
        if entries.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        let mut first = None;
        let mut opened_window = false;
        // Window geometry only: the first window opened in place of the Start
        // window takes its size and place (see `open_window_with_doc`).
        self.next_frame = batch
            .start
            .filter(|_| !batch.closed_start)
            .and_then(|id| self.windows.get(&id))
            .filter(|window| !window.fullscreen)
            .map(|window| (window.size, window.position));
        for (order, entry) in entries {
            let group = match entry.kind() {
                Kind::Reading => Some(&mut batch.reading),
                Kind::Viewer => Some(&mut batch.viewer),
                Kind::Single => None,
            };
            #[cfg(target_os = "macos")]
            {
                self.checked_open = batch.proof.take();
            }
            if let Incoming::Existing(doc, path) = entry {
                // Finder can ask for an already open document while a
                // decision is pending on a different tab. Bring the question
                // forward without changing the tab, image or document owner.
                if let Some((id, _)) = self.locate(doc)
                    && !matches!(
                        self.keyboard_layer(id, &self.windows[&id]),
                        KeyboardLayer::Reader | KeyboardLayer::Settings
                    )
                {
                    #[cfg(target_os = "macos")]
                    {
                        self.checked_open = None;
                    }
                    if first.is_none() && !batch.focused {
                        batch.focused = true;
                        tasks.push(tools::bring_forward(id));
                    }
                    continue;
                }
                tasks.push(self.wake_session_tab(doc));
                #[cfg(target_os = "macos")]
                if self.checked_open.take().is_some() {
                    self.warn_preview(doc);
                }
                // `Select` takes the item number, not the place in the
                // folder's sorted order (`paths()`); mixing them showed the
                // folder's other picture (wish 148).
                let index = self
                    .images_mut(doc)
                    .and_then(|images| images.index_of(&path));
                if let Some(index) = index {
                    tasks.push(self.with_images(doc, |images| {
                        images.update(image_window::Message::Select(index))
                    }));
                }
                first.get_or_insert((doc, true));
                continue;
            }
            let target = group.as_ref().and_then(|group| group.target);
            let windows_before = self.windows.len();
            let (doc, task) = match entry {
                Incoming::File(path, kind) => self.open_file_in(path, kind, target),
                Incoming::AnotherView(owner, path, FileKind::Pdf) => {
                    let Some((mut pdf, ready)) = self.pdf_mut(owner).and_then(|pdf| pdf.duplicate_tab()) else {
                        tasks.push(self.focus_doc(owner));
                        continue;
                    };
                    self.configure_pdf(&mut pdf);
                    let (doc, inserted) = self.insert_document(
                        Content::Document(Document {
                            path, kind: Ok(Some(FileKind::Pdf)), pdf: Some(Box::new(pdf)),
                            images: None, markdown: None,
                        }), target,
                    );
                    (doc, Task::batch([inserted, ready.map(move |m| Message::Pdf(doc, m))]))
                }
                Incoming::AnotherView(owner, path, FileKind::Markdown) => {
                    let (mut md, loading) = self.prepare_markdown(&path);
                    let Some(original) = self.markdown_mut(owner) else { continue };
                    md.share_edits_with(original);
                    let (doc, inserted) = self.insert_document(
                        Content::Document(Document {
                            path, kind: Ok(Some(FileKind::Markdown)), pdf: None,
                            images: None, markdown: Some(Box::new(md)),
                        }), target,
                    );
                    (doc, Task::batch([inserted, loading.map(move |m| Message::Markdown(doc, m))]))
                }
                Incoming::AnotherView(owner, path, kind) => {
                    let source = match kind {
                        FileKind::Image(format) => Source::Raster(format),
                        FileKind::Svg => Source::Svg,
                        _ => unreachable!(),
                    };
                    let (mut images, loading) = self.prepare_images(vec![(path.clone(),source)]);
                    if !self.images_mut(owner).is_some_and(|original| images.share_edits_with(original, &path)) {
                        tasks.push(self.focus_doc(owner));
                        continue;
                    }
                    let (doc, inserted) = self.insert_document(
                        Content::Document(Document {
                            path, kind: Ok(None), pdf: None,
                            images: Some(Box::new(images)), markdown: None,
                        }), target,
                    );
                    (doc, Task::batch([inserted, loading.map(move |m| Message::Image(doc, m))]))
                }
                Incoming::Photos(files) => {
                    if let Some(doc) = batch.photo
                        && self
                            .locate(doc)
                            .is_some_and(|(id, _)| self.tab_target(id, Kind::Viewer))
                        && !self.closing.contains_key(&doc)
                    {
                        for (position, path, source) in files {
                            let insertion = batch.photos.range(..position).count();
                            batch.photos.insert(position);
                            tasks.push(self.with_images(doc, |images| {
                                images.add_photo(insertion, path, source)
                            }));
                        }
                        let group = group.expect("photos have a viewer group");
                        group.tabs.retain(|_, other| *other != doc);
                        let earliest = *batch.photos.first().unwrap();
                        self.order_opened_tab(group, earliest, doc);
                        continue;
                    }
                    batch.photos.clear();
                    let files = files
                        .into_iter()
                        .map(|(position, path, source)| {
                            batch.photos.insert(position);
                            (path, source)
                        })
                        .collect();
                    let (doc, task) = self.open_images_in(files, target);
                    batch.photo = Some(doc);
                    (doc, task)
                }
                Incoming::Existing(..) => unreachable!(),
            };
            opened_window |= self.windows.len() > windows_before;
            tasks.push(task);
            first.get_or_insert((doc, false));
            if let Some(group) = group {
                let first_group = group.tabs.is_empty();
                self.order_opened_tab(group, order, doc);
                if let Some((window, _)) = self.locate(doc) {
                    group.target = Some(window);
                    if first_group {
                        tasks.push(self.select(window, doc));
                    }
                }
            }
        }
        if let Some(doc) = batch.photo
            && !photo_revisions.is_empty()
        {
            self.session.probed_photos(doc, photo_revisions);
        }
        if let Some((doc, existing)) = first.filter(|_| !batch.focused) {
            batch.focused = true;
            let focus = if existing {
                self.focus_doc(doc)
            } else {
                self.focus_opened_doc(doc)
            };
            tasks.push(focus);
        }
        self.next_frame = None;
        if first.is_some() && !batch.closed_start {
            if let Some(id) = batch.start {
                batch.closed_start = true;
                tasks.push(window::close(id));
            } else if matches!(batch.from, OpenFrom::External) && opened_window {
                batch.closed_start = true;
                tasks.extend(self.start_windows().into_iter().map(window::close));
            }
        }
        #[cfg(target_os = "macos")]
        tasks.push(self.opened_recents(recents));
        Task::batch(tasks)
    }

    fn order_opened_tab(&mut self, group: &mut Group, order: usize, doc: DocId) {
        group.tabs.insert(order, doc);
        let Some((id, index)) = self.locate(doc) else {
            return;
        };
        let next = group
            .tabs
            .range((std::ops::Bound::Excluded(order), std::ops::Bound::Unbounded))
            .find_map(|(_, &other)| {
                let (window, index) = self.locate(other)?;
                (window == id).then_some(index)
            });
        let previous = group.tabs.range(..order).rev().find_map(|(_, &other)| {
            let (window, index) = self.locate(other)?;
            (window == id).then_some(index)
        });
        let target = next.or_else(|| previous.map(|index| index + 1));
        if let Some(target) = target {
            let window = self.windows.get_mut(&id).unwrap();
            let active = window.active_tab().id;
            let tab = window.tabs.remove(index);
            window
                .tabs
                .insert(target - usize::from(index < target), tab);
            window.active = window.tabs.iter().position(|tab| tab.id == active).unwrap();
            window.strip.show_active();
        }
    }

    /// A folder may have prefetched this picture before another tab opened
    /// it. Join just the visited item, without registering the whole folder.
    pub(super) fn join_photo_if_open(&mut self, doc: DocId, path: &Path) {
        let mut reader = None;
        let mut owner = None;
        for tab in self.windows.values_mut().flat_map(|w| &mut w.tabs) {
            let Content::Document(document) = &mut tab.content else { continue };
            let Some(images) = document.images.as_deref_mut() else { continue };
            if tab.id == doc {
                reader = Some(images);
            } else if images.opened_paths().any(|shown| shown == path) {
                owner = Some(images);
            }
            if reader.is_some() && owner.is_some() {
                break;
            }
        }
        if let (Some(reader), Some(owner)) = (reader, owner) {
            self.has_linked_views |= reader.share_edits_with(owner, path);
        }
    }

    /// Publish worker acknowledgements before an edited tab can close,
    /// including when its sibling has been torn out to another window.
    pub(super) fn sync_duplicate_tabs(&mut self) -> Task<Message> {
        if !self.has_linked_views && self.pending_pdf_views.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for (owner, target, path) in std::mem::take(&mut self.pending_pdf_views) {
            if self.quit_in_progress() || self.closing.contains_key(&owner) || !self.windows.contains_key(&target) {
                continue;
            }
            let Some(pdf) = self.pdf_mut(owner).filter(|p| p.path() == path) else { continue };
            if pdf.awaiting_first_view() {
                self.pending_pdf_views.push((owner, target, path));
            } else if pdf.viewer().is_some() {
                tasks.push(self.open_from(vec![path], OpenFrom::Strip(target)));
            }
        }
        let mut copies = Vec::new();
        let mut visits = Vec::new();
        for tab in self.windows.values_mut().flat_map(|w| &mut w.tabs) {
            let Content::Document(d) = &mut tab.content else { continue };
            let id = tab.id;
            if let Some(pdf) = &mut d.pdf {
                copies.extend(pdf.take_tab_changes());
            } else if let Some(task) = d.markdown.as_mut().and_then(|m| m.sync_saved_text()) {
                tasks.push(task.map(move |m| Message::Markdown(id, m)));
            } else if let Some(images) = &mut d.images {
                if let Some(path) = images.take_first_visit() {
                    visits.push((id, path));
                }
                if let Some(task) = images.sync_saved_photos() {
                    tasks.push(task.map(move |m| Message::Image(id, m)));
                }
            }
        }
        for (id, path) in visits {
            self.join_photo_if_open(id, &path);
        }
        if !copies.is_empty() {
            for tab in self.windows.values_mut().flat_map(|w| &mut w.tabs) {
                let Content::Document(d) = &mut tab.content else { continue };
                if let Some(pdf) = &mut d.pdf {
                    let id = tab.id;
                    tasks.push(pdf.sync_tab_changes(&copies).map(move |m| Message::Pdf(id, m)));
                }
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn insert_document(
        &mut self,
        content: Content,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        let Some(id) = target.filter(|&id| self.tab_target(id, Kind::of(&content))) else {
            return self.open_window_with_doc(content);
        };
        self.insert_tab(content, id)
    }

    /// The caller has validated the destination, including an explicit cross-format split.
    pub(super) fn insert_tab(&mut self, content: Content, id: window::Id) -> (DocId, Task<Message>) {
        let mut tab = self.new_tab(content);
        let doc = tab.id;
        let window = self.windows.get_mut(&id).unwrap();
        tab.set_fullscreen(window.fullscreen);
        tab.set_pointer_inside(window.pointer_inside);
        tab.set_pdf_active(false);
        window.tabs.push(tab);
        if window.tabs.len() == 2 {
            window.strip.reveal();
        }
        let scale = window.device_scale;
        let scaled = Task::batch([
            self.with_pdf(doc, |pdf| pdf.set_device_scale(scale)),
            self.with_images(doc, |images| images.set_device_scale(scale)),
        ]);
        #[cfg(target_os = "macos")]
        if let Some(proof) = self.checked_open.take() {
            return (
                doc,
                Task::batch([scaled, self.bind_preview_open(doc, proof)]),
            );
        }
        (doc, scaled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::save_tests::Driver;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(target_os = "macos")]
    #[test]
    fn dropping_a_picture_into_an_open_viewer_updates_the_same_recent_files_list() {
        let files = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let [first, second] = ["First.svg", "Second.svg"].map(|name| {
            let path = files.path().join(name);
            std::fs::write(
                &path,
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="9"/></svg>"#,
            )
            .unwrap();
            path.canonicalize().unwrap()
        });
        let mut driver = Driver::new();
        let task = driver.prev.open_paths(vec![first.clone()]);
        driver.add(task);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        let doc = driver.prev.tab_showing(&first).unwrap();
        let _ = driver.prev.drop_in(
            doc,
            20.,
            100.,
            prev::drag::Action::Copy,
            prev::drag::Dropped::Files(vec![second.clone()]),
            true,
        );
        assert_eq!(
            driver.prev.recent_menu_entries(),
            [("Second.svg".into(), second), ("First.svg".into(), first)]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reader_recents_follow_opens_without_a_start_window_or_a_second_disk_scan() {
        // The system temp and drag folders are intentionally absent from Recents.
        // These two scratch documents stand in for ordinary Finder files.
        let files = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let transient = tempfile::tempdir().unwrap();
        let write = |file: PathBuf| {
            std::fs::write(&file, b"# Reading\n").unwrap();
            file.canonicalize().unwrap()
        };
        let first = write(files.path().join("First.md"));
        let second = write(files.path().join("Second.md"));
        let disposable = write(transient.path().join("Drag.md"));
        let mut driver = Driver::new();
        let open = |driver: &mut Driver, file: &Path| {
            let task = driver.prev.open_paths(vec![file.to_owned()]);
            driver.add(task);
            assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
            assert!(!driver.prev.start_shown());
        };
        let paths = |driver: &Driver| {
            driver
                .prev
                .recent_menu_entries()
                .into_iter()
                .map(|(_, p)| p)
                .collect::<Vec<_>>()
        };
        let pending = driver.prev.recent_reads;
        driver.prev.recent_slow = true;
        open(&mut driver, &first);
        assert_eq!(paths(&driver), std::slice::from_ref(&first));
        open(&mut driver, &second);
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        let _ = driver
            .prev
            .update(Message::RecentFilesRead(pending, Some(vec![])));
        assert_eq!(paths(&driver), [second.clone(), first.clone()]);
        open(&mut driver, &first);
        open(&mut driver, &disposable);
        assert_eq!(paths(&driver), [first, second]);
    }

    static RELEASE_SLOW: AtomicBool = AtomicBool::new(false);

    fn gated(path: &Path) -> std::io::Result<Option<FileKind>> {
        if path.ends_with("slow.pdf") {
            let started = std::time::Instant::now();
            while !RELEASE_SLOW.load(Ordering::Acquire)
                && started.elapsed() < Duration::from_secs(4)
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        filetype::detect_path(path)
    }

    /// Wish 148: a photo and a drawing from one folder, opened one after the
    /// other and then again, each as Finder or a path hands them over. The
    /// drawing sorts first, so the folder's "1 of 2" order differs from the
    /// order the photo's tab loaded them in.
    #[test]
    fn opening_a_picture_again_shows_that_picture_not_its_folder_neighbour() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("Red photo.png");
        let drawing = dir.path().join("Blue drawing.svg");
        let pixel = image::RgbImage::from_pixel(8, 6, image::Rgb([220, 30, 30]));
        pixel.save(&photo).unwrap();
        std::fs::write(
            &drawing,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="6"><rect width="8" height="6" fill="#1e50dc"/></svg>"##,
        )
        .unwrap();
        let [photo, drawing] = [photo, drawing].map(|path| std::fs::canonicalize(path).unwrap());
        let mut driver = Driver::new();
        let open = |driver: &mut Driver, path: &Path| {
            let task = driver.prev.open_paths(vec![path.to_path_buf()]);
            driver.add(task);
            assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        };
        let shown = |driver: &Driver| {
            // Both pictures open as tabs of one window, as Cove's default does.
            assert_eq!(driver.prev.windows.len(), 1);
            let window = *driver.prev.windows.keys().next().unwrap();
            let images = driver.images(window).expect("the window shows a picture");
            (
                driver.prev.title(window),
                images.current_path().to_path_buf(),
            )
        };

        open(&mut driver, &photo);
        assert!(
            driver.run_until(Duration::from_secs(5), |d| {
                d.prev
                    .windows
                    .keys()
                    .next()
                    .and_then(|&window| d.images(window))
                    .is_some_and(|images| images.folder_browsing() && images.paths().count() == 2)
            }),
            "the photo's tab found its folder neighbour"
        );
        for path in [&drawing, &photo, &drawing, &photo] {
            open(&mut driver, path);
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert_eq!(
                shown(&driver),
                (name, path.clone()),
                "asked for {}",
                path.display()
            );
        }
    }

    /// Wish 148, round 2: the number an agent reads for the shown picture is
    /// its "N of M" place, the numbering "go to image N" takes.
    #[test]
    fn the_shown_picture_number_is_its_place_in_the_folder_order() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("Red photo.png");
        let first = dir.path().join("Blue drawing.png");
        for path in [&photo, &first] {
            image::RgbImage::new(8, 6).save(path).unwrap();
        }
        let mut driver = Driver::new();
        let task = driver.prev.open_paths(vec![photo.clone()]);
        driver.add(task);
        let ready = |d: &Driver| {
            d.prev
                .windows
                .keys()
                .next()
                .and_then(|&id| d.images(id))
                .is_some_and(|images| images.folder_browsing() && images.shown_image().is_some())
        };
        assert!(driver.run_until(Duration::from_secs(10), ready));
        let window = *driver.prev.windows.keys().next().unwrap();
        let images = driver.images(window).unwrap();
        assert!(images.current_path().ends_with("Red photo.png"));
        let shown = images.shown_image().unwrap();
        assert_eq!(
            (shown.index, shown.count),
            (1, 2),
            "Red photo.png is 2 of 2"
        );
        assert_eq!(
            images.index_at(shown.index),
            images.index_of(images.current_path())
        );
    }

    #[test]
    fn a_stalled_probe_does_not_stop_fast_files_or_ui_updates_and_tabs_keep_request_order() {
        let dir = tempfile::tempdir().unwrap();
        let slow = dir.path().join("slow.pdf");
        let fast = dir.path().join("fast.pdf");
        let later = dir.path().join("later.pdf");
        let alias = dir.path().join("alias.pdf");
        for file in [&slow, &fast, &later] {
            let pixel = prev_pdf::engine::Bitmap {
                width: 1,
                height: 1,
                pixels: vec![255; 4],
            };
            std::fs::write(
                file,
                prev_pdf::image_page_document(&pixel, prev_pdf::geometry::Size::new(200., 300.))
                    .unwrap(),
            )
            .unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&fast, &alias).unwrap();
        #[cfg(not(unix))]
        let alias = fast.clone();
        let [slow, fast, later] =
            [slow, fast, later].map(|path| std::fs::canonicalize(path).unwrap());
        let mut driver = Driver::new();
        let task = driver.prev.open_with_probe(
            vec![slow.clone(), fast.clone(), later.clone(), alias],
            OpenFrom::External,
            gated,
        );
        driver.add(task);
        assert!(driver.prev.windows.is_empty());
        driver.send(Message::OpenInTabs(false));
        assert!(
            !driver.prev.settings.open_in_tabs,
            "the application could not process input during the probe"
        );
        assert!(driver.run_until(Duration::from_secs(3), |d| {
            d.prev.tab_showing(&fast).is_some() && d.prev.tab_showing(&later).is_some()
        }));
        assert!(driver.prev.tab_showing(&slow).is_none());
        let fast_doc = driver.prev.tab_showing(&fast).unwrap();
        let later_doc = driver.prev.tab_showing(&later).unwrap();
        let (window, _) = driver.prev.locate(fast_doc).unwrap();
        assert_eq!(driver.prev.active(window), Some(fast_doc));
        RELEASE_SLOW.store(true, Ordering::Release);
        assert!(driver.run_until(Duration::from_secs(5), |d| d.prev.open_batches.is_empty()));
        let slow_doc = driver.prev.tab_showing(&slow).unwrap();
        assert_eq!(driver.prev.windows.len(), 1);
        assert_eq!(
            driver.prev.windows[&window]
                .tabs
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<_>>(),
            [slow_doc, fast_doc, later_doc]
        );
        assert_eq!(
            driver.prev.active(window),
            Some(fast_doc),
            "the late probe stole keyboard focus"
        );
    }
}
