//! Resolve placement before adding any of an open request's tabs.
pub(super) mod named;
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

pub struct Batch {
    from: OpenFrom,
    start: Option<window::Id>,
    explicit: Option<window::Id>,
    // Only a request for separate windows still groups by format.
    prefer_tabs: bool,
    mixed_pictures: bool,
    primary: Group,
    viewer: Group,
    seen: std::collections::HashSet<PathBuf>,
    photo: Option<DocId>,
    photos: std::collections::BTreeSet<usize>,
    requested_count: usize,
    focused: bool,
    closed_start: bool,
    /// Compare the displayed revision with the normal open probe, without rereading the file.
    start_picture: Option<start::preview::Key>,
    /// Several recent files opened together from Start, and how.
    several: Option<settings::OpenSeveral>,
    /// The Split View host window and the files in it, by list order.
    split: (Option<window::Id>, BTreeMap<usize, DocId>),
    /// Files no longer where Start last saw them, by name: skipped.
    missing: Vec<String>,
    first_doc: Option<DocId>,
    /// A message for the first tab opened, once it is there.
    pub(super) notice: Option<String>,
}

impl Batch {
    fn separate_photos(&self) -> bool {
        self.apart() || self.mixed_pictures || self.explicit.is_some() && self.requested_count > 1
    }

    /// Each file on its own: in a window of its own, or a pane of the split.
    fn apart(&self) -> bool {
        matches!(
            self.several,
            Some(settings::OpenSeveral::SplitView | settings::OpenSeveral::SeparateWindows)
        )
    }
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
                    let mut canonical = prev_store::paths::canonical(&requested);
                    let kind = if canonical.is_dir() {
                        folder::files(&canonical).and_then(|paths| {
                            canonical = paths.into_iter().next().ok_or_else(|| {
                                std::io::Error::other("No supported files in this folder.")
                            })?;
                            detect(&canonical)
                        })
                    } else {
                        detect(&canonical)
                    }
                    .map_err(|error| error.to_string());
                    let kind = named::or_by_name(kind, &canonical);
                    // Explicit pictures may spend the entire visit as
                    // thumbnails. Remember the revision here on the probe
                    // thread, never by looking up the filename again at quit.
                    // The Mac's Recent Files rows can use this same lookup.
                    let metadata = match kind {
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
    /// Reuse an open file, or stage a replacement tab in this window.
    Folder(window::Id),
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
            Self::File(_, Ok(Some(FileKind::Pdf))) | Self::AnotherView(_, _, FileKind::Pdf) => {
                Kind::Reading
            }
            Self::AnotherView(..) => Kind::Viewer,
            Self::File(_, Ok(Some(FileKind::Markdown))) | Self::Photos(_) => Kind::Viewer,
            _ => Kind::Single,
        }
    }
}

#[cfg(headless)]
pub fn finish_probes(app: &mut Prev, task: Task<Message>) -> Task<Message> {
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
    pub fn open_paths(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            return self.new_start_window();
        }
        self.open_from(paths, OpenFrom::External)
    }

    pub(super) fn new_start_window(&mut self) -> Task<Message> {
        self.session.cancel_launch();
        let refreshed = self.refresh_recent_files();
        Task::batch([
            refreshed,
            self.open_window(Content::Start(start::Start::default())),
        ])
    }

    pub(super) fn tab_window(&self, id: window::Id) -> Option<&Window> {
        self.windows.get(&id).filter(|window| {
            window.accepts_tabs()
                && self.keyboard_layer(id, window).reading()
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

    fn recent_tab_target(&self) -> Option<window::Id> {
        self.focus_order
            .iter()
            .rev()
            .copied()
            .chain(self.windows.keys().rev().copied())
            .find(|&id| self.tab_window(id).is_some())
    }

    pub fn open_from(&mut self, paths: Vec<PathBuf>, from: OpenFrom) -> Task<Message> {
        self.open_with_probe(paths, from, filetype::detect_path)
    }

    pub fn open_with_probe(
        &mut self,
        paths: Vec<PathBuf>,
        from: OpenFrom,
        detect: Probe,
    ) -> Task<Message> {
        self.open_batch(paths, from, detect, None, None)
    }

    /// Opens the recent files picked on Start `id` together.
    /// Split View takes exactly two files; with any other count they open
    /// in tabs.
    pub fn open_several(
        &mut self,
        paths: Vec<PathBuf>,
        id: window::Id,
        how: settings::OpenSeveral,
        detect: Probe,
    ) -> Task<Message> {
        let how = match how {
            settings::OpenSeveral::SplitView if paths.len() != 2 => settings::OpenSeveral::Tabs,
            how => how,
        };
        self.open_batch(paths, OpenFrom::Start(id), detect, Some(how), None)
    }

    pub(super) fn open_batch(
        &mut self,
        paths: Vec<PathBuf>,
        from: OpenFrom,
        detect: Probe,
        several: Option<settings::OpenSeveral>,
        notice: Option<String>,
    ) -> Task<Message> {
        let source = match from {
            OpenFrom::Window(id)
            | OpenFrom::Folder(id)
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
        let explicit = match from {
            OpenFrom::Strip(id) | OpenFrom::NewTab(id) => Some(id),
            _ => None,
        };
        if paths.is_empty() {
            return Task::none();
        }
        if !self.quit_in_progress() {
            self.session.cancel_launch();
        }
        let prefer_tabs = match several {
            Some(how) => how == settings::OpenSeveral::Tabs,
            None => match from {
                OpenFrom::NewWindow => false,
                OpenFrom::NewTab(_) | OpenFrom::Strip(_) | OpenFrom::Folder(_) => true,
                _ => self.settings.open_in_tabs,
            },
        };
        let target = if prefer_tabs {
            source
                .filter(|&id| self.tab_window(id).is_some())
                .or_else(|| self.recent_tab_target())
        } else {
            None
        };
        self.open_batch_id += 1;
        let id = self.open_batch_id;
        let requested_count = paths.len();
        self.open_batches.insert(
            id,
            Batch {
                from,
                start,
                explicit,
                prefer_tabs,
                // A selection of just photos still opens as a filmstrip.
                mixed_pictures: prefer_tabs
                    && requested_count > 1
                    && paths.iter().any(|p| {
                        !matches!(
                            image_window::image_source_by_extension(p),
                            Some(Source::Raster(_))
                        )
                    }),
                primary: Group {
                    target,
                    ..Group::default()
                },
                viewer: Group::default(),
                seen: Default::default(),
                photo: None,
                photos: Default::default(),
                requested_count,
                focused: false,
                closed_start: false,
                start_picture: match (&from, paths.as_slice()) {
                    (OpenFrom::Start(_), [path]) => self
                        .recent()
                        .iter()
                        .find(|file| file.path == *path)
                        .and_then(|file| self.pictures().of(file))
                        .map(|(key, _)| key.clone()),
                    _ => None,
                },
                several,
                split: Default::default(),
                missing: Vec::new(),
                first_doc: None,
                notice,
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
        if self.quit_in_progress() || !self.held_probes.is_empty() {
            self.held_probes.push((id, ready, done));
            return Task::none();
        }
        let Some(mut batch) = self.open_batches.remove(&id) else {
            return Task::none();
        };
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

    /// Cove stays open after all: shows what was asked for meanwhile.
    pub(super) fn open_held_probes(&mut self) -> Task<Message> {
        if self.held_probes.is_empty() || self.quit_wanted() {
            return Task::none();
        }
        self.session.cancel_launch();
        let held = std::mem::take(&mut self.held_probes);
        Task::batch(
            held.into_iter()
                .map(|(id, ready, done)| self.opened_probes(id, ready, done)),
        )
    }

    fn open_probed(&mut self, batch: &mut Batch, ready: Vec<Probed>) -> Task<Message> {
        // Two Finder requests can both start probing before the first window exists.
        if batch.prefer_tabs && batch.primary.target.is_none() {
            batch.primary.target = self.recent_tab_target();
        }
        let mut entries = Vec::new();
        let mut photo_slot = None;
        let mut photo_revisions = BTreeMap::new();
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
            if batch.several.is_some() && kind.is_err() && !path.exists() {
                batch.missing.push(trash::name_of(&path));
                continue;
            }
            if let Some(shown) = batch.start_picture.take()
                && metadata
                    .as_ref()
                    .and_then(|m| start::preview::Key::of(&path, m))
                    .as_ref()
                    != Some(&shown)
            {
                self.previews.forget(&shown.path);
                if let Some(window) = batch.start.and_then(|id| self.windows.get_mut(&id))
                    && matches!(window.active_tab().content, Content::Start(_))
                {
                    window.active_tab_mut().notice = Some(prev::fl!("app-preview-stale"));
                }
                return self.update_inner(Message::StartRecheck);
            }
            // The probe already resolved aliases and the on-disk spelling.
            let existing =
                showing(&self.windows, &path).or_else(|| self.session.sleeping_owner(&path));
            if let Some(info) = &metadata
                && prev::recents_macos::note_native(&path, info, None)
            {
                recents.push(start::RecentFile::new(
                    path.clone(),
                    info,
                    self.previews_on(),
                ));
            }
            if let Some(doc) = existing {
                if let Some(target) = batch.explicit
                    && !self.closing.contains_key(&doc)
                    && matches!(kind, Ok(Some(FileKind::Pdf)))
                    && self
                        .pdf_mut(doc)
                        .is_some_and(|pdf| pdf.path() == path && pdf.awaiting_first_view())
                {
                    self.pending_pdf_views.push((doc, target, path.clone()));
                }
                if batch.explicit.is_some()
                    && !self.closing.contains_key(&doc)
                    && let Some((id, _)) = self.locate(doc)
                    && self.tab_window(id).is_some()
                    && let Ok(Some(kind)) = kind
                    && let Some(Tab {
                        content: Content::Document(d),
                        ..
                    }) = self.tab(doc)
                    && match kind {
                        FileKind::Pdf => d.pdf.as_ref().is_some_and(|pdf| {
                            pdf.path() == path
                                && !pdf.rename_in_progress()
                                && !pdf.awaiting_first_view()
                                && pdf.viewer().is_some()
                        }),
                        FileKind::Markdown => {
                            d.markdown.as_ref().is_some_and(|md| md.path() == path)
                        }
                        FileKind::Image(_) | FileKind::Svg => d
                            .images
                            .as_ref()
                            .is_some_and(|im| im.index_of(&path).is_some()),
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
                if batch.separate_photos() {
                    entries.push((order, Incoming::Photos(vec![(order, path, source)])));
                    continue;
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
        prev::recents_macos::note_batch(recents.iter().map(|r| r.path.clone()).collect(), None);
        if entries.is_empty() {
            self.name_missing(batch);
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
        let separate_photos = batch.separate_photos();
        let (split, apart) = (
            batch.several == Some(settings::OpenSeveral::SplitView),
            batch.apart(),
        );
        let (mut split_host, mut split_docs) = std::mem::take(&mut batch.split);
        for (order, entry) in entries {
            let group = match entry.kind() {
                Kind::Single => None,
                Kind::Viewer if !batch.prefer_tabs => Some(&mut batch.viewer),
                _ => Some(&mut batch.primary),
            };
            if let Incoming::Existing(doc, path) = entry {
                // Finder can ask for an already open document while a
                // decision is pending on a different tab. Bring the question
                // forward without changing the tab, image or document owner.
                if let Some((id, _)) = self.locate(doc)
                    && let layer = self.keyboard_layer(id, &self.windows[&id])
                    && !(layer.reading() || layer == KeyboardLayer::Settings)
                {
                    if first.is_none() && !batch.focused {
                        batch.focused = true;
                        tasks.push(tools::bring_forward(id));
                    }
                    continue;
                }
                if split {
                    split_docs.insert(order, doc);
                    split_host = split_host.or_else(|| {
                        self.locate(doc)
                            .map(|(window, _)| window)
                            .filter(|&window| self.tab_window(window).is_some())
                    });
                }
                tasks.push(self.wake_session_tab(doc));
                // `Select` takes the item number, not the place in the
                // folder's sorted order (`paths()`); mixing them showed the
                // folder's other picture.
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
            let target = if let Some(id) = batch.explicit {
                Some(id)
            } else if split {
                split_host
            } else if apart {
                None
            } else {
                group
                    .as_ref()
                    .and_then(|group| group.target)
                    .filter(|&id| self.tab_window(id).is_some())
            };
            let windows_before = self.windows.len();
            let (doc, task) = match entry {
                Incoming::File(path, kind) => self.open_file_in(path, kind, target),
                Incoming::AnotherView(owner, path, FileKind::Pdf) => {
                    let Some((mut pdf, ready)) =
                        self.pdf_mut(owner).and_then(|pdf| pdf.duplicate_tab())
                    else {
                        tasks.push(self.focus_doc(owner));
                        continue;
                    };
                    self.configure_pdf(&mut pdf);
                    self.place_reader(
                        Document {
                            pdf: Some(Box::new(pdf)),
                            ..Document::new(path, Ok(Some(FileKind::Pdf)))
                        },
                        target,
                        ready,
                        Message::Pdf,
                    )
                }
                Incoming::AnotherView(owner, path, FileKind::Markdown) => {
                    let (mut md, loading) = self.prepare_markdown(&path);
                    let Some(original) = self.markdown_mut(owner) else {
                        continue;
                    };
                    md.share_edits_with(original);
                    self.place_reader(
                        Document {
                            markdown: Some(Box::new(md)),
                            ..Document::new(path, Ok(Some(FileKind::Markdown)))
                        },
                        target,
                        loading,
                        Message::Markdown,
                    )
                }
                Incoming::AnotherView(owner, path, kind) => {
                    let source = match kind {
                        FileKind::Image(format) => Source::Raster(format),
                        FileKind::Svg => Source::Svg,
                        _ => unreachable!(),
                    };
                    let (mut images, loading) = self.prepare_images(vec![(path.clone(), source)]);
                    if !self
                        .images_mut(owner)
                        .is_some_and(|original| images.share_edits_with(original, &path))
                    {
                        tasks.push(self.focus_doc(owner));
                        continue;
                    }
                    self.place_reader(
                        Document {
                            images: Some(Box::new(images)),
                            ..Document::new(path, Ok(None))
                        },
                        target,
                        loading,
                        Message::Image,
                    )
                }
                Incoming::Photos(files) if separate_photos => {
                    let revisions = files
                        .iter()
                        .filter_map(|(_, path, _)| {
                            Some((path.clone(), photo_revisions.remove(path)?))
                        })
                        .collect::<BTreeMap<_, _>>();
                    let files = files.into_iter().map(|(_, path, source)| (path, source));
                    let (doc, task) = self.open_images_in(files.collect(), target);
                    if !revisions.is_empty() {
                        self.session.probed_photos(doc, revisions);
                    }
                    (doc, task)
                }
                Incoming::Photos(files) => {
                    if let Some(doc) = batch.photo
                        && self
                            .locate(doc)
                            .is_some_and(|(id, _)| self.tab_window(id).is_some())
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
            if split {
                split_docs.insert(order, doc);
                if split_host.is_none() {
                    split_host = self.locate(doc).map(|(window, _)| window);
                }
            }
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
        if let [(_, &first), (_, &second)] = split_docs.iter().collect::<Vec<_>>()[..] {
            split_docs.clear();
            tasks.push(self.pair_opened(first, second));
        }
        batch.split = (split_host, split_docs);
        if let Some((doc, existing)) = first.filter(|_| !batch.focused) {
            batch.focused = true;
            if let Some(notice) = batch.notice.take()
                && let Some(tab) = self.tab_mut(doc)
            {
                tab.notice.get_or_insert(notice);
            }
            let focus = if existing {
                self.focus_doc(doc)
            } else {
                self.focus_opened_doc(doc)
            };
            tasks.push(focus);
        }
        self.next_frame = None;
        if first.is_some() && !batch.closed_start {
            let start = batch.start;
            if start.is_some() || matches!(batch.from, OpenFrom::External) && opened_window {
                batch.closed_start = true;
                // While the file was read, a tab may have been dropped on
                // Start, or a list of files to combine begun over it.
                let combining = self.combine_dialog.as_ref().and_then(|d| d.window);
                tasks.extend(
                    self.start_windows()
                        .into_iter()
                        .filter(|&id| start.is_none_or(|start| start == id))
                        .filter(|&id| combining != Some(id))
                        .map(window::close),
                );
            }
        }
        batch.first_doc = batch.first_doc.or(first.map(|(doc, _)| doc));
        self.name_missing(batch);
        tasks.push(self.opened_recents(recents));
        Task::batch(tasks)
    }

    /// Names the files a Start open skipped: on the first file opened, or
    /// on Start when none opened.
    fn name_missing(&mut self, batch: &Batch) {
        if batch.missing.is_empty() {
            return;
        }
        let names = batch
            .missing
            .iter()
            .map(|name| format!("“{name}”"))
            .collect::<Vec<_>>()
            .join(", ");
        let notice = prev::fl!(
            "app-start-open-missing",
            names = names,
            count = batch.missing.len()
        );
        let tab = match batch.first_doc {
            Some(doc) => self.tab_mut(doc),
            None => batch
                .start
                .and_then(|id| self.windows.get_mut(&id))
                .filter(|window| matches!(window.active_tab().content, Content::Start(_)))
                .map(Window::active_tab_mut),
        };
        if let Some(tab) = tab {
            tab.notice = Some(notice);
        }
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
            let Content::Document(document) = &mut tab.content else {
                continue;
            };
            let Some(images) = document.images.as_deref_mut() else {
                continue;
            };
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
            if self.quit_in_progress()
                || self.closing.contains_key(&owner)
                || !self.windows.contains_key(&target)
            {
                continue;
            }
            let Some(pdf) = self.pdf_mut(owner).filter(|p| p.path() == path) else {
                continue;
            };
            if pdf.awaiting_first_view() {
                self.pending_pdf_views.push((owner, target, path));
            } else if pdf.viewer().is_some() {
                tasks.push(self.open_from(vec![path], OpenFrom::Strip(target)));
            }
        }
        let mut copies = Vec::new();
        let mut visits = Vec::new();
        for tab in self.windows.values_mut().flat_map(|w| &mut w.tabs) {
            let Content::Document(d) = &mut tab.content else {
                continue;
            };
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
            self.for_each_pdf_mut(|id, pdf| {
                tasks.push(
                    pdf.sync_tab_changes(&copies)
                        .map(move |m| Message::Pdf(id, m)),
                );
            });
        }
        Task::batch(tasks)
    }

    pub(super) fn insert_document(
        &mut self,
        content: Content,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        if let Some(id) = target
            && Kind::of(&content) != Kind::Single
            && self.tab_window(id).is_some()
        {
            self.insert_tab(content, id)
        } else {
            self.open_window_with_doc(content)
        }
    }

    /// The caller has validated the destination, including an explicit cross-format split.
    pub(super) fn insert_tab(
        &mut self,
        content: Content,
        id: window::Id,
    ) -> (DocId, Task<Message>) {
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
        (doc, scaled)
    }
}
