//! A folder step uses the standard open probe and the same save barrier as
//! Close. The old tab stays live until both are ready, and stays on screen
//! until the next file has something to show.
use super::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ui::reading::folder::{Action as Pick, Mode, Preferences};

/// A step's source tab, out of the window but still drawn there while the
/// file that replaced it opens, so the window never flashes "Opening…".
pub(super) struct Hold {
    old: Tab,
    next: DocId,
    to: PathBuf,
    index: usize,
    since: Instant,
}

/// The longest the source stays on screen; past it, a slow file shows its
/// own progress.
const HOLD: Duration = Duration::from_millis(700);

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

fn decode(bytes: &[u8]) -> Option<Preferences> {
    #[derive(serde::Deserialize)]
    struct Saved {
        hide_bar: Option<bool>,
        show_bottom_bar: Option<bool>,
        #[serde(flatten)]
        prefs: Preferences,
    }
    let Saved {
        hide_bar,
        show_bottom_bar,
        mut prefs,
    } = serde_json::from_slice(bytes).ok()?;
    if hide_bar == Some(true) || show_bottom_bar == Some(false) {
        prefs.mode = Mode::Off;
    }
    Some(prefs)
}

pub(super) fn preferences() -> Option<Arc<Preferences>> {
    let path = store()?;
    match prev_store::paths::read_regular(&path, 16 * 1024 * 1024) {
        Ok(bytes) => decode(&bytes).map(Arc::new),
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
                    let moved = folder.prefs.edge != next.edge;
                    let changed = moved || folder.prefs.mode != next.mode;
                    folder.prefs = next.clone();
                    if changed {
                        folder.context &= next.mode != Mode::Off;
                        folder.panel &= next.mode != Mode::Off && !moved;
                        folder.peek();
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

    pub(super) fn folder_saved(&mut self, path: PathBuf) {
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
            Key::Named(Named::Escape) if folder.context => Pick::Context(false),
            Key::Named(Named::Escape) if folder.panel => Pick::Panel,
            Key::Named(direction @ (Named::ArrowLeft | Named::ArrowRight))
                if modifiers == Modifiers::ALT || (folder.panel && modifiers.is_empty()) =>
            {
                let path = folder.neighbor(*direction == Named::ArrowRight).cloned();
                let doc = tab.id;
                self.document_mut(doc)?.folder_mut()?.peek();
                return Some(
                    path.map_or_else(Task::none, |path| self.folder_action(doc, Pick::Go(path))),
                );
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
        let size = self.windows[&id].size;
        let Some(d) = self.document_mut(doc) else {
            return Task::none();
        };
        let from = d.shown_path().to_owned();
        let Some(f) = d.folder_mut() else {
            return Task::none();
        };
        let span = f.span(size);
        match action {
            Pick::Go(path) => {
                let Some(index) = f.files.iter().position(|p| *p == path) else {
                    return Task::none();
                };
                if d.folder_blocked() {
                    return Task::none();
                }
                // The source can stay visible when the destination is already open.
                let close = if d.pdf.is_some() {
                    Message::Pdf(doc, pdf_window::Message::CloseNamePopover)
                } else if d.images.is_some() {
                    Message::Image(doc, image_window::Message::Named(false))
                } else {
                    Message::Markdown(doc, markdown::Message::Name(false))
                };
                let dismiss = self.update_inner(close);
                if from == path || self.folder_steps.contains_key(&doc) {
                    return dismiss;
                }
                let probe = self.open_from(vec![path.clone()], OpenFrom::Folder(id));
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
                return Task::batch([dismiss, probe]);
            }
            Pick::Drag(path) => {
                if f.files.contains(&path)
                    && !cfg!(headless)
                    && ui::reading::left_mouse_button_down()
                {
                    prev::drag::start(prev::drag::file_data(&path), None, false);
                }
            }
            Pick::Expand => self.change_preferences(doc, |p| p.expanded = !p.expanded),
            Pick::Options => {
                f.choosing = None;
                self.change_preferences(doc, |p| p.options = !p.options);
            }
            Pick::Context(open) => f.context = open,
            Pick::Choose(choice) => f.choosing = choice,
            Pick::Panel => {
                f.panel = !f.panel;
                f.center(span);
            }
            Pick::ClosePanel => f.panel = false,
            Pick::List(list) => self.change_preferences(doc, |p| p.list = list),
            Pick::Scroll(delta) => f.scroll(delta, span),
            Pick::Bar(mode) => {
                if mode == Mode::Off {
                    f.context = false;
                }
                f.choosing = None;
                self.change_preferences(doc, |p| p.mode = mode);
            }
            Pick::Edge(edge) => {
                f.choosing = None;
                self.change_preferences(doc, |p| p.edge = edge);
            }
            Pick::Sidebar => self.change_preferences(doc, |p| p.sidebar = !p.sidebar),
            Pick::Checkmarks => self.change_preferences(doc, |p| p.checkmarks = !p.checkmarks),
            Pick::Skip => self.change_preferences(doc, |p| p.skip = p.checkmarks && !p.skip),
            Pick::Tick(path) => {
                if f.prefs.checkmarks && f.files.contains(&path) {
                    self.change_preferences(doc, |p| {
                        if !p.checked.remove(&path) {
                            p.checked.insert(path);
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
                    // An existing tab or filmstrip can take focus. Never remove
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
                    let old = window.tabs.swap_remove(slot);
                    window.active = slot;
                    window.strip.forget(doc);
                    window.strip.show_active();
                    if let Content::Document(d) = &old.content
                        && d.folder().is_some()
                        && let Content::Document(new) = &mut window.active_tab_mut().content
                        && let Some(target) = new.folder_mut()
                    {
                        // Not a folder of its own to scan: the source's comes over.
                        target.scanned = Some(step.to.clone());
                        let mut tool = if let Some(pdf) = &d.pdf {
                            pdf.step_tool()
                        } else if let Some(images) = &d.images {
                            images.step_tool()
                        } else {
                            pdf_window::StepTool::pointer(
                                d.markdown.as_ref().is_some_and(|md| md.pan_mode()),
                            )
                        };
                        // Markdown has no markup: the tool from before it comes
                        // back on the next file that has it, unless Hand was
                        // chosen meanwhile.
                        if d.pdf.is_some() || d.images.is_some() {
                            self.folder_tools.insert(id, tool);
                        } else if tool.hand {
                            self.folder_tools.remove(&id);
                        } else if let Some(kept) = self.folder_tools.get(&id) {
                            tool = *kept;
                        }
                        if let Some(pdf) = &mut new.pdf {
                            tasks.push(pdf.carry_tool(tool).map(move |m| Message::Pdf(next, m)));
                        } else if let Some(images) = &mut new.images {
                            tasks.push(
                                images
                                    .carry_tool(tool)
                                    .map(move |m| Message::Image(next, m)),
                            );
                        } else if let Some(md) = &mut new.markdown {
                            tasks.push(
                                md.update(markdown::Message::SetPanMode(tool.hand))
                                    .map(move |m| Message::Markdown(next, m)),
                            );
                        }
                    }
                    self.folder_holds.insert(
                        id,
                        Hold {
                            old,
                            next,
                            to: step.to,
                            index: step.index,
                            since: Instant::now(),
                        },
                    );
                    tasks.push(Task::perform(prev::bg::delay(HOLD), |_| Message::Nothing));
                    continue;
                }
            }
            self.folder_steps.insert(doc, step);
        }
        Task::batch(tasks)
    }

    /// The source tab a step still shows in `id`, while its replacement opens.
    pub(super) fn folder_hold(&self, id: window::Id) -> Option<&Tab> {
        let hold = self.folder_holds.get(&id)?;
        (self.windows.get(&id)?.active_tab().id == hold.next).then_some(&hold.old)
    }

    /// Hand the folder over and show the next file once it has something to
    /// show, has failed, or has taken too long. A closed or switched-away tab
    /// simply drops its source.
    fn release_folder_holds(&mut self) {
        let ids: Vec<_> = self.folder_holds.keys().copied().collect();
        for id in ids {
            let hold = &self.folder_holds[&id];
            let next = hold.next;
            let live = self.folder_hold(id).is_some();
            let opening = self.tab(next).is_some_and(|tab| {
                let Content::Document(d) = &tab.content else {
                    return false;
                };
                d.pdf.as_ref().is_some_and(|p| p.opening())
                    || d.images.as_ref().is_some_and(|i| i.opening())
                    || d.markdown.as_ref().is_some_and(|m| m.opening())
            });
            if live && opening && hold.since.elapsed() < HOLD {
                continue;
            }
            let Hold {
                mut old, to, index, ..
            } = self.folder_holds.remove(&id).unwrap();
            let window = self.windows.get_mut(&id);
            if live
                && let Some(window) = window
                && let Content::Document(d) = &mut old.content
                && let Some(folder) = d.folder_mut()
            {
                let size = window.size;
                if let Content::Document(new) = &mut window.active_tab_mut().content
                    && let Some(target) = new.folder_mut()
                {
                    *target = std::mem::take(folder);
                    target.context = false;
                    target.peek();
                    target.loading = None;
                    target.scanned = Some(to);
                    target.current = index;
                    target.center(target.span(size));
                }
            }
            self.doc_gone(old.id);
        }
    }

    pub(super) fn sync_folders(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        if !self.folder_steps.is_empty() {
            tasks.push(self.settle_folder_steps());
        }
        if !self.folder_holds.is_empty() {
            self.release_folder_holds();
        }
        for window in self.windows.values_mut() {
            let size = window.size;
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
            if let Some(pdf) = d.pdf.as_mut() {
                pdf.sync_folder_margin();
            }
            let Some(f) = d.folder_mut() else { continue };
            if !f.panel || f.prefs.list {
                f.previews.clear();
                continue;
            }
            if f.loading.is_some() || f.files.len() < 2 {
                continue;
            }
            let span = f.span(size);
            f.scroll(0., span);
            let range = f.visible(span);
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

#[test]
fn folder_settings_keep_legacy_marks_and_respect_a_disabled_bar() {
    let old =
        decode(br#"{"hide_bar":true,"track":true,"skip":true,"graded":["/work/a.pdf"]}"#).unwrap();
    assert_eq!(old.mode, Mode::Off);
    assert!(old.checkmarks && old.skip && old.checked.contains(Path::new("/work/a.pdf")));
    for (json, expected) in [
        (r#"{"show_bottom_bar":false}"#, Mode::Off),
        (r#"{"show_bottom_bar":true}"#, Mode::AutoHide),
        (r#"{"hide_bar":false}"#, Mode::AutoHide),
        ("{}", Mode::AutoHide),
    ] {
        let prefs = decode(json.as_bytes()).unwrap();
        assert_eq!(prefs.mode, expected);
        assert_eq!(prefs.edge, ui::reading::folder::Edge::Bottom);
        assert!(!prefs.expanded && !prefs.options && !prefs.checkmarks && !prefs.skip);
    }
    assert!(decode(br#"{"mode":"bad"}"#).is_none());
}
