//! A folder step uses the standard open probe and the same save barrier as
//! Close. The old tab stays live until both are ready.
use super::*;
use std::sync::Arc;
use ui::reading::folder::{Action as Pick, Folder, Preferences};

pub(super) struct Step {
    batch: u64,
    window: window::Id,
    from: PathBuf,
    to: PathBuf,
    index: usize,
    ready: Option<tab_open::Probed>,
}

pub(super) fn files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    use std::os::darwin::fs::MetadataExt;
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(ext) = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
        else {
            continue;
        };
        if !(filetype::EXTENSIONS.contains(&ext.as_str())
            || filetype::MARKDOWN_EXTENSIONS.contains(&ext.as_str())
            || image_window::image_source_by_extension(&path).is_some())
            || entry.file_name().as_encoded_bytes().starts_with(b".")
        {
            continue;
        }
        if let Ok(info) = entry.metadata()
            && info.is_file()
            && info.st_flags() & 0x8000 == 0
        {
            paths.push(path);
        }
    }
    paths.sort_by(|a, b| {
        image_window::compare_names(
            &a.file_name().unwrap().to_string_lossy(),
            &b.file_name().unwrap().to_string_lossy(),
        )
    });
    Ok(paths)
}

fn store() -> Option<PathBuf> {
    Some(prev_store::paths::state_dir()?.join("folder-grading.json"))
}

pub(super) fn preferences() -> Option<Arc<Preferences>> {
    let path = store()?;
    match prev_store::paths::read_regular(&path, 16 * 1024 * 1024) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok().map(Arc::new),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
        Err(_) => None,
    }
}

impl Prev {
    fn change_preferences(&mut self, doc: DocId, edit: impl FnOnce(&mut Preferences)) {
        let saved = self
            .grading
            .as_ref()
            .zip(store())
            .and_then(|(prefs, path)| {
                let mut next = (**prefs).clone();
                edit(&mut next);
                let bytes = serde_json::to_vec(&next).ok()?;
                std::fs::create_dir_all(path.parent()?).ok()?;
                prev_store::atomic::write(&path, &bytes).ok()?;
                Some(Arc::new(next))
            });
        if let Some(next) = saved {
            self.for_each_doc_mut(|d| {
                if let Some(folder) = d.folder_mut() {
                    folder.prefs = next.clone();
                    if next.hide_bar {
                        folder.panel = false;
                    }
                }
            });
            self.grading = Some(next);
        } else if let Some(tab) = self.tab_mut(doc) {
            tab.notice = Some(
                "Cove couldn’t save folder options or checkmarks. The previous list is unchanged."
                    .into(),
            );
        }
    }

    pub(super) fn folder_saved(&mut self, doc: DocId, path: PathBuf) {
        if self
            .grading
            .as_ref()
            .is_some_and(|p| p.track && !p.graded.contains(&path))
        {
            self.change_preferences(doc, |p| {
                p.graded.insert(path.clone());
            });
        }
        self.for_each_doc_mut(|d| {
            if let Some(folder) = d.folder_mut() {
                folder.previews.remove(&path);
            }
        });
    }

    pub(super) fn folder_key(
        &mut self,
        id: window::Id,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<Task<Message>> {
        use keyboard::key::Named;
        let window = self.windows.get(&id)?;
        let tab = window.active_tab();
        let Content::Document(d) = &tab.content else {
            return None;
        };
        let folder = d.folder()?;
        if folder.files.len() < 2 || self.blocks_shortcut_input(id) {
            return None;
        }
        let action = match key {
            Key::Named(Named::Escape) if folder.panel => Pick::Panel,
            Key::Named(direction @ (Named::ArrowLeft | Named::ArrowRight))
                if modifiers == Modifiers::ALT || (folder.panel && modifiers.is_empty()) =>
            {
                let Some(path) = folder.neighbor(*direction == Named::ArrowRight) else {
                    return Some(Task::none());
                };
                Pick::Go(path.clone())
            }
            _ => return None,
        };
        Some(self.folder_action(tab.id, action))
    }

    pub(super) fn folder_action(&mut self, doc: DocId, action: Pick) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        if self.active(id) != Some(doc)
            || self.tab_window(id).is_none()
            || self.closing.contains_key(&doc)
            || self.quit_in_progress()
        {
            return Task::none();
        }
        let width = self.windows[&id].size.width;
        let Some(d) = self.document_mut(doc) else {
            return Task::none();
        };
        let from = d.shown_path().to_owned();
        let Some(f) = d.folder_mut() else {
            return Task::none();
        };
        let width = panel_width(width, f);
        match action {
            Pick::Go(path) => {
                let Some(index) = f.files.iter().position(|p| *p == path) else {
                    return Task::none();
                };
                if from == path || self.folder_steps.contains_key(&doc) {
                    return Task::none();
                }
                let probe = self.open_from(vec![path.clone()], OpenFrom::NewTab(id));
                self.folder_steps.insert(
                    doc,
                    Step {
                        batch: self.open_batch_id,
                        window: id,
                        from,
                        to: path,
                        index,
                        ready: None,
                    },
                );
                return probe;
            }
            Pick::Drag(path) => {
                if f.files.contains(&path)
                    && !cfg!(headless)
                    && ui::reading::left_mouse_button_down()
                {
                    prev::drag::start(prev::drag::file_data(&path), None, false);
                }
            }
            Pick::Options => f.options = !f.options,
            Pick::Panel => {
                f.panel = !f.panel;
                f.center(width);
            }
            Pick::List(list) => f.list = list,
            Pick::Scroll(delta) => f.scroll(delta, width),
            Pick::Bar => self.change_preferences(doc, |p| p.hide_bar = !p.hide_bar),
            Pick::Sidebar => self.change_preferences(doc, |p| p.sidebar = !p.sidebar),
            Pick::Track => self.change_preferences(doc, |p| {
                p.track = !p.track;
                p.skip = false;
            }),
            Pick::Skip => self.change_preferences(doc, |p| p.skip = p.track && !p.skip),
            Pick::Tick(path) => {
                if f.prefs.track && f.files.contains(&path) {
                    self.change_preferences(doc, |p| {
                        if !p.graded.remove(&path) {
                            p.graded.insert(path);
                        }
                    });
                }
            }
        }
        Task::none()
    }

    pub(super) fn folder_probe(
        &mut self,
        batch: u64,
        ready: Vec<tab_open::Probed>,
        done: bool,
    ) -> Task<Message> {
        if let Some(step) = self.folder_steps.values_mut().find(|s| s.batch == batch) {
            step.ready = ready.into_iter().next();
            Task::none()
        } else {
            self.opened_probes(batch, ready, done)
        }
    }

    // A pending selection belongs to the same live reader and file. A
    // concurrent tab switch, rename, close or recovery decision cancels it.
    fn folder_slot(&self, doc: DocId, step: &Step) -> Option<usize> {
        let window = self.tab_window(step.window)?;
        let tab = window.active_tab();
        let Content::Document(d) = &tab.content else {
            return None;
        };
        (tab.id == doc
            && !self.closing.contains_key(&doc)
            && !self.close_prompts.contains_key(&doc)
            && !self.quit_in_progress()
            && self.share_wait.as_ref().is_none_or(|s| s.doc != doc)
            && !d.folder_blocked()
            && d.shown_path() == step.from
            && d.folder()?.files.get(step.index) == Some(&step.to))
        .then_some(window.active)
    }

    fn settle_folder_steps(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for (doc, mut step) in std::mem::take(&mut self.folder_steps) {
            let id = step.window;
            let Some(slot) = self.folder_slot(doc, &step) else {
                self.open_batches.remove(&step.batch);
                continue;
            };
            if self
                .images_mut(doc)
                .is_some_and(|i| i.has_unexported_markup())
            {
                self.open_batches.remove(&step.batch);
                self.tab_mut(doc).unwrap().notice =
                    Some("Export the marked-up photo before moving to another file.".into());
                continue;
            }
            match self.save_state(doc) {
                SaveState::Failed => {
                    self.open_batches.remove(&step.batch);
                    self.tab_mut(doc).unwrap().notice =
                        Some("Couldn’t save edits. Save a copy before moving on.".into());
                    continue;
                }
                SaveState::Owed => tasks.push(self.start_saving(doc)),
                SaveState::Saving => {}
                SaveState::Saved => {
                    let Some(file) = step.ready.take() else {
                        self.folder_steps.insert(doc, step);
                        continue;
                    };
                    if file.path != step.to
                        || !matches!(file.kind, Ok(Some(_)))
                        || !file.metadata.as_ref().is_some_and(|m| m.is_file())
                    {
                        self.open_batches.remove(&step.batch);
                        self.tab_mut(doc).unwrap().notice = Some(
                            "Cove couldn’t open that file. Check that it’s still in the folder."
                                .into(),
                        );
                        continue;
                    }
                    let next = DocId(self.next_doc);
                    tasks.push(self.opened_probes(step.batch, vec![file], true));
                    // A busy existing owner can refuse a duplicate view. Never remove
                    // the source unless a fresh destination exists in this window.
                    if self.active(id) != Some(next)
                        || self.windows[&id].tabs.last().is_none_or(|t| t.id != next)
                        || self.save_state(doc) != SaveState::Saved
                    {
                        continue;
                    }
                    self.flush_place(doc, &step.from);
                    self.session.forget_tab(doc);
                    let window = self.windows.get_mut(&id).unwrap();
                    let width = window.size.width;
                    let mut old = window.tabs.swap_remove(slot);
                    window.active = slot;
                    window.strip.forget(doc);
                    window.strip.show_active();
                    if let Content::Document(d) = &mut old.content
                        && let Some(folder) = d.folder_mut()
                        && let Content::Document(new) = &mut window.active_tab_mut().content
                        && let Some(target) = new.folder_mut()
                    {
                        *target = std::mem::take(folder);
                        target.options = false;
                        target.loading = None;
                        target.scanned = Some(step.to.clone());
                        target.current = step.index;
                        target.center(panel_width(width, target));
                    }
                    self.doc_gone(doc);
                    continue;
                }
            }
            self.folder_steps.insert(doc, step);
        }
        Task::batch(tasks)
    }

    pub(super) fn sync_folders(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        if !self.folder_steps.is_empty() {
            tasks.push(self.settle_folder_steps());
        }
        for window in self.windows.values_mut() {
            let width = window.size.width;
            let tab = window.active_tab_mut();
            let doc = tab.id;
            let Content::Document(d) = &mut tab.content else {
                continue;
            };
            if d.folder()
                .is_some_and(|f| f.scanned.as_deref() != Some(d.shown_path()))
            {
                let path = d.shown_path().to_owned();
                let f = d.folder_mut().unwrap();
                f.scanned = Some(path.clone());
                f.files = Default::default();
                if let Some(prefs) = &self.grading {
                    f.prefs = prefs.clone();
                }
                tasks.push(Task::perform(
                    prev::bg::spawn(move || {
                        let mut found = path
                            .parent()
                            .and_then(|dir| files(dir).ok())
                            .unwrap_or_default();
                        if !found.contains(&path) {
                            found.push(path.clone());
                        }
                        (path, found)
                    }),
                    move |result| match result {
                        Ok((path, paths)) => Message::FolderFiles(doc, path, paths.into()),
                        Err(_) => Message::Nothing,
                    },
                ));
            }
            let Some(f) = d.folder_mut() else { continue };
            if !f.panel || f.list {
                f.previews.clear();
                continue;
            }
            if f.loading.is_some() || f.files.len() < 2 {
                continue;
            }
            let width = panel_width(width, f);
            f.scroll(0., width);
            let range = f.visible(width);
            f.previews
                .retain(|path, _| f.files[range.clone()].contains(path));
            if let Some(path) = f.files[range]
                .iter()
                .find(|p| !f.previews.contains_key(*p))
                .cloned()
            {
                f.loading = Some(path.clone());
                tasks.push(Task::perform(
                    prev::bg::spawn(move || start::preview::thumbnail(&path).map(|p| p.handle)),
                    move |result| Message::FolderPicture(doc, result.ok().flatten()),
                ));
            }
        }
        Task::batch(tasks)
    }
}

fn panel_width(width: f32, f: &Folder) -> f32 {
    let actual = f.bounds.get().width;
    let canvas = if actual > 0. {
        actual
    } else if f.prefs.sidebar {
        width - 196.
    } else {
        width
    };
    (canvas - 36.).max(1.)
}
