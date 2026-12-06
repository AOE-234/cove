//! Resolve placement before adding any of an open request's tabs.
use super::*;

#[derive(Debug, Clone, Copy)]
pub enum OpenFrom {
    External,
    Window(window::Id),
    Start(window::Id),
    NewTab(window::Id),
    Strip(window::Id),
}

enum Incoming {
    File(PathBuf, Result<Option<FileKind>, String>),
    Photos(Vec<(PathBuf, Source)>),
    Existing(DocId, PathBuf),
}

impl Incoming {
    fn kind(&self) -> Kind {
        match self {
            Self::File(_, Ok(Some(FileKind::Pdf))) => Kind::Reading,
            Self::File(_, Ok(Some(FileKind::Markdown))) | Self::Photos(_) => Kind::Viewer,
            _ => Kind::Single,
        }
    }
}

impl Prev {
    pub(super) fn open_paths(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            return self.new_start_window();
        }
        self.open_from(paths, OpenFrom::External)
    }

    pub(super) fn new_start_window(&mut self) -> Task<Message> {
        #[cfg(target_os = "macos")]
        let refreshed = self.refresh_recent_files();
        #[cfg(not(target_os = "macos"))]
        let refreshed = Task::none();
        Task::batch([
            refreshed,
            self.open_window(Content::Start(start::Start::default())),
        ])
    }

    fn tab_target(&self, id: window::Id, kind: Kind) -> bool {
        self.windows.get(&id).is_some_and(|window| {
            window.kind == kind
                && !window.settings_open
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
        let source = match from {
            OpenFrom::Window(id)
            | OpenFrom::NewTab(id)
            | OpenFrom::Strip(id)
            | OpenFrom::Start(id) => Some(id),
            OpenFrom::External => None,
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
        if self.quit_in_progress() || (strip.is_some() && paths.is_empty()) {
            return Task::none();
        }
        let prefer_tabs = self.settings.open_in_tabs || matches!(from, OpenFrom::NewTab(_));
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
        // Each compatible group uses its original target, even if opening a
        // duplicate changes which window comes forward during the request.
        let mut reading = (target(Kind::Reading), None);
        let mut viewer = (target(Kind::Viewer), None);
        let mut entries = Vec::new();
        let mut photo_slot = None;
        let mut seen = std::collections::HashSet::new();
        for path in paths {
            let path = prev_store::paths::canonical(&path);
            if !seen.insert(path.clone()) {
                continue;
            }
            let kind = filetype::detect_path(&path).map_err(|error| error.to_string());
            let existing = self.tab_showing(&path);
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
            if strip
                .is_some_and(|id| window_kind == Kind::Single || !self.tab_target(id, window_kind))
            {
                continue;
            }
            #[cfg(target_os = "macos")]
            if matches!(kind, Ok(Some(_))) {
                prev::recents_macos::note(&path);
            }
            if let Some(doc) = existing {
                entries.push(Incoming::Existing(doc, path));
                continue;
            }
            let photo = match kind {
                Ok(Some(FileKind::Image(format))) => Some(Source::Raster(format)),
                Ok(Some(FileKind::Svg)) => Some(Source::Svg),
                _ => None,
            };
            if let Some(source) = photo {
                let index = *photo_slot.get_or_insert_with(|| {
                    entries.push(Incoming::Photos(Vec::new()));
                    entries.len() - 1
                });
                if let Incoming::Photos(files) = &mut entries[index] {
                    files.push((path, source));
                }
            } else {
                entries.push(Incoming::File(path, kind));
            }
        }
        if entries.is_empty() {
            return Task::none();
        }
        let windows_before = self.windows.len();
        let mut tasks = Vec::new();
        let mut first = None;
        for entry in entries {
            let group = match entry.kind() {
                Kind::Reading => Some(&mut reading),
                Kind::Viewer => Some(&mut viewer),
                Kind::Single => None,
            };
            if let Incoming::Existing(doc, path) = entry {
                #[cfg(target_os = "macos")]
                if self.checked_open.take().is_some() {
                    self.warn_preview(doc);
                }
                let index = self
                    .images_mut(doc)
                    .and_then(|images| images.paths().position(|shown| shown == path));
                if let Some(index) = index {
                    tasks.push(self.with_images(doc, |images| {
                        images.update(image_window::Message::Select(index))
                    }));
                }
                first.get_or_insert((doc, true));
                continue;
            }
            let target = group.as_ref().and_then(|group| group.0);
            let (doc, task) = match entry {
                Incoming::File(path, kind) => self.open_file_in(path, kind, target),
                Incoming::Photos(files) => self.open_images_in(files, target),
                Incoming::Existing(..) => unreachable!(),
            };
            tasks.push(task);
            first.get_or_insert((doc, false));
            if let Some(group) = group {
                group.1.get_or_insert(doc);
                if group.0.is_none() {
                    group.0 = self.locate(doc).map(|(window, _)| window);
                }
            }
        }
        for (_, doc) in [reading, viewer] {
            if let Some(doc) = doc
                && let Some((window, _)) = self.locate(doc)
            {
                tasks.push(self.select(window, doc));
            }
        }
        if let Some((doc, existing)) = first {
            let focus = if existing {
                self.focus_doc(doc)
            } else {
                self.focus_opened_doc(doc)
            };
            let opening = Task::batch(tasks);
            let close_start = if let Some(id) = start {
                window::close(id)
            } else if matches!(from, OpenFrom::External) && self.windows.len() > windows_before {
                Task::batch(self.start_windows().into_iter().map(window::close))
            } else {
                Task::none()
            };
            Task::batch([opening, focus, close_start])
        } else {
            Task::batch(tasks)
        }
    }

    pub(super) fn insert_document(
        &mut self,
        content: Content,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        let Some(id) = target.filter(|&id| self.tab_target(id, Kind::of(&content))) else {
            return self.open_window_with_doc(content);
        };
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
