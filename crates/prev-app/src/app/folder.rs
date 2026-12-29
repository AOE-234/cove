//! A folder step uses the standard open probe and the same save barrier as
//! Close. The old tab stays live until both are ready, and stays on screen
//! until the next file has something to show.
pub(super) mod ahead;
pub(super) mod hold;
mod key;
mod notice;
use super::*;
use prev_store::paths::folder_choices_file;
use std::sync::Arc;
use ui::reading::folder::{Action as Pick, Mode, Preferences};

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
            &a.file_name().unwrap_or_default().to_string_lossy(),
            &b.file_name().unwrap_or_default().to_string_lossy(),
        )
    });
    Ok(paths)
}

fn decode(bytes: &[u8]) -> Option<Preferences> {
    #[derive(serde::Deserialize)]
    struct Saved {
        hide_bar: Option<bool>,
        #[serde(flatten)]
        prefs: Preferences,
    }
    let Saved {
        hide_bar,
        mut prefs,
    } = serde_json::from_slice(bytes).ok()?;
    if hide_bar == Some(true) {
        prefs.mode = Mode::Off;
    }
    Some(prefs)
}

pub(super) fn preferences() -> Option<Arc<Preferences>> {
    let path = folder_choices_file()?;
    match prev_store::paths::read_regular(&path, 16 * 1024 * 1024) {
        Ok(bytes) => decode(&bytes).map(Arc::new),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
        Err(_) => None,
    }
}

pub(super) fn write(
    path: &Path,
    previous: &Preferences,
    next: &Preferences,
) -> std::io::Result<()> {
    let _guard = prev_store::catalog_lock(path)?;
    let mut merged = next.clone();
    match prev_store::paths::read_regular(path, 16 * 1024 * 1024) {
        Ok(bytes) => {
            let disk = decode(&bytes)
                .ok_or_else(|| std::io::Error::other("invalid folder preferences"))?;
            merged.checked = disk.checked;
            for p in previous.checked.difference(&next.checked) {
                merged.checked.remove(p);
            }
            merged
                .checked
                .extend(next.checked.difference(&previous.checked).cloned());
            macro_rules! preserve {
                ($($field:ident),*) => {
                    $(if next.$field == previous.$field {
                        merged.$field = disk.$field;
                    })*
                };
            }
            preserve!(
                mode, edge, expanded, options, list, sidebar, checkmarks, skip
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let bytes = serde_json::to_vec(&merged)?;
    prev_store::atomic::write(path, &bytes)
}

impl Prev {
    pub(super) fn folder_failed(&mut self, error: std::io::Error) {
        eprintln!("Could not save folder choices: {error}");
        if let Some(doc) = self.folder_owner
            && let Some(tab) = self.tab_mut(doc)
        {
            tab.notice = Some("Cove couldn’t save folder options or checkmarks.".into());
        }
    }
    pub(super) fn drain_folder(&mut self) -> bool {
        let saved = self.folder_write.drain();
        saved.map_err(|error| self.folder_failed(error)).is_ok()
    }

    pub(super) fn change_preferences(&mut self, doc: DocId, edit: impl FnOnce(&mut Preferences)) {
        self.folder_owner = Some(doc);
        let Some((prefs, path)) = self.grading.as_ref().zip(folder_choices_file()) else {
            return self.folder_failed(std::io::Error::other("folder settings unavailable"));
        };
        let mut next = (**prefs).clone();
        edit(&mut next);
        let marking = next.checked != prefs.checked;
        let next = Arc::new(next);
        self.folder_write.queue(path, next.clone());
        // A checkmark is acknowledged only after the durable replacement.
        if marking && !self.drain_folder() {
            return;
        }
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
    }

    pub(super) fn folder_saved(&mut self, path: PathBuf) {
        self.folder_previews.forget(&path);
        self.for_each_doc_mut(|d| {
            if let Some(folder) = d.folder_mut() {
                folder.previews.remove(&path);
                if let Some(valid) = folder.loading.get_mut(&path) {
                    *valid = false;
                }
            }
        });
    }

    pub(super) fn folder_action(&mut self, doc: DocId, action: Pick) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let leaves = |p: &Pick| {
            matches!(
                p,
                Pick::Go(_) | Pick::Step(_) | Pick::Panel | Pick::Context(false)
            )
        };
        if self.folder_hold(id).is_some() && !leaves(&action) {
            return Task::none();
        }
        if self.active(id) != Some(doc)
            || self.tab_window(id).is_none()
            || self.closing.contains_key(&doc)
            || self.quit_in_progress()
        {
            return Task::none();
        }
        let size = self.windows[&id].size;
        let heading = self.folder_steps.get(&doc).map(|step| step.index);
        let Some(d) = self.document_mut(doc) else {
            return Task::none();
        };
        let from = d.shown_path().to_owned();
        let Some(f) = d.folder_mut() else {
            return Task::none();
        };
        let span = f.span(size);
        match action {
            Pick::Step(forward) => {
                f.peek();
                // A press during a step goes on from where that one leads.
                return f
                    .neighbor_of(heading.unwrap_or(f.current), forward)
                    .cloned()
                    .map_or_else(Task::none, |path| self.folder_action(doc, Pick::Go(path)));
            }
            Pick::Reveal => {
                #[cfg(headless)]
                self.revealed.push(from);
                #[cfg(not(headless))]
                prev::recents_macos::reveal(&from);
            }
            Pick::Details => f.details = !f.details,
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
                if heading == Some(index) {
                    return dismiss;
                }
                // The last press counts. The file on screen stays, and is
                // saved, until that one's file takes its place.
                if let Some(step) = self.folder_steps.remove(&doc) {
                    self.open_batches.remove(&step.batch);
                }
                if from == path {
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
            if let Some(marked) = self.images_mut(doc).filter(|i| i.has_unexported_markup()) {
                let notice = if marked.is_current_svg() {
                    prev::fl!("folder-marked-svg")
                } else {
                    prev::fl!("folder-marked-photo")
                };
                self.open_batches.remove(&step.batch);
                self.tab_mut(doc).unwrap().notice = Some(notice);
                continue;
            }
            match self.save_state(doc) {
                SaveState::Failed => {
                    self.open_batches.remove(&step.batch);
                    self.tab_mut(doc).unwrap().notice =
                        Some("Couldn’t save edits. Save a copy before moving on.".into());
                    continue;
                }
                SaveState::Owed => tasks.push(self.keep_saving(doc)),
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
                    self.folder_ahead.opening = self.take_ahead(doc, &file);
                    tasks.push(self.opened_probes(step.batch, vec![file], true));
                    self.folder_ahead.opening = None;
                    // An existing tab or filmstrip can take focus. Never remove
                    // the source unless a fresh destination exists in this window.
                    if self.active(id) != Some(next)
                        || self.windows[&id].tabs.last().is_none_or(|t| t.id != next)
                        || self.save_state(doc) != SaveState::Saved
                    {
                        continue;
                    }
                    self.queue_place(doc, &step.from);
                    self.session.forget_tab(doc);
                    let window = self.windows.get_mut(&id).unwrap();
                    let old = window.tabs.swap_remove(slot);
                    window.active = slot;
                    window.strip.forget(doc);
                    window.strip.show_active();
                    let size = window.size;
                    if let Content::Document(d) = &old.content
                        && let Some(folder) = d.folder()
                        && let Content::Document(new) = &mut window.active_tab_mut().content
                        && let Some(target) = new.folder_mut()
                    {
                        // Not a folder of its own to scan: the source's comes
                        // over, and can be stepped on from at once.
                        *target = folder.clone();
                        target.scanned = Some(step.to.clone());
                        target.current = step.index;
                        target.travel = Some(step.index > folder.current);
                        target.context = false;
                        target.details = false;
                        target.loading.clear();
                        target.peek();
                        target.center(target.span(size));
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
                    tasks.push(self.hold_left(id, old, next));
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
        tasks.push(self.sync_holds());
        tasks.push(self.sync_ahead());
        for (id, window) in &mut self.windows {
            let size = window.size;
            let tab = window.active_tab_mut();
            let doc = tab.id;
            let Content::Document(d) = &mut tab.content else {
                continue;
            };
            if let Some(folder) = d.folder_mut() {
                folder.heading = self.folder_steps.get(&doc).map(|step| step.index);
                let leads = folder.heading.unwrap_or(folder.current);
                self.folder_holds.heading(*id, doc, leads);
            }
            if d.folder()
                .is_some_and(|f| f.scanned.as_deref() != Some(d.shown_path()))
            {
                let path = d.shown_path().to_owned();
                let f = d.folder_mut().unwrap();
                if f.files.get(f.current) != Some(&path) {
                    f.files = Default::default();
                }
                f.scanned = Some(path.clone());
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
            if !f.panel || f.prefs.list || f.files.len() < 2 {
                f.previews.clear();
                for valid in f.loading.values_mut() {
                    *valid = false;
                }
                continue;
            }
            let span = f.span(size);
            f.scroll(0., span);
            let visible = &f.files[f.visible(span)];
            f.previews.retain(|path, _| visible.contains(path));
            // Two workers overlap independent reads without starting a decoder
            // for every card. A cached thumbnail is never an open document.
            for path in visible {
                if f.loading.len() >= 2 {
                    break;
                }
                if f.previews.contains_key(path) || f.loading.contains_key(path) {
                    continue;
                }
                f.loading.insert(path.clone(), true);
                let cached = self.folder_previews.candidate(path);
                let file = path.clone();
                let path = path.clone();
                tasks.push(Task::perform(
                    prev::bg::spawn(move || {
                        let key = start::preview::Key::now(&file)?;
                        if let Some((old, picture)) = cached
                            && key == old
                        {
                            return Some((key, picture));
                        }
                        let picture = start::preview::thumbnail(&file)?;
                        (start::preview::Key::now(&file)? == key).then_some((key, picture))
                    }),
                    move |result| Message::FolderPicture(doc, path.clone(), result.ok().flatten()),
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

#[test]
fn a_second_copy_changing_options_keeps_the_first_copys_checkmarks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("folder-grading.json");
    let before = Preferences::default();
    let mut a = before.clone();
    let mut b = before.clone();
    a.checked.insert("submission.pdf".into());
    b.options = true;
    write(&path, &before, &a).unwrap();
    write(&path, &before, &b).unwrap();
    let read = decode(&std::fs::read(path).unwrap()).unwrap();
    assert!(read.options);
    assert_eq!(read.checked, a.checked);
}
