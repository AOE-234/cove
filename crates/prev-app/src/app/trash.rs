//! Moving files to the Recycle Bin from Cove: the files picked on the
//! Start screen, or the open file from File > Move to Recycle Bin.
//!
//! The order keeps the person's work safe:
//! 1. Cove asks first (unless the setting says not to), naming the files.
//! 2. Each tab showing a chosen file closes the way Ctrl+W closes it: edits
//!    typed, marked or filled in are written first. A tab that cannot
//!    write them stays open, and its file stays where it is.
//! 3. Only when no tab shows the file, and no write is still under way, is
//!    it moved (Restore in the bin puts it back), and only if it is still
//!    the file the person was asked about.
//! 4. Files moved leave the recent files; any that stayed are named, with
//!    why, in one note.

use prev_store::atomic::FileIdentity;
use prev_store::trash::Refusal;

use super::*;

/// The most file names the warning lists before "and N more".
const NAMES_LISTED: usize = 5;

/// A warning waiting for the person's answer.
#[derive(Debug, Clone)]
pub struct Question {
    /// Each file, as it was when the person was asked.
    files: Vec<(PathBuf, Option<FileIdentity>)>,
    /// A photo window's own Move to Recycle Bin, for the photo it shows: it then
    /// moves on to the next photo instead of closing.
    photo: Option<DocId>,
}

/// One file the person agreed to move, waiting for its tabs to close.
#[derive(Debug)]
struct Waiting {
    path: PathBuf,
    /// The file as the person was asked about it, or as Cove has written it
    /// since. Without this nothing moves.
    identity: Option<FileIdentity>,
}

/// Files moved together: one answer, one note about any that stayed.
#[derive(Debug, Default)]
pub struct Batch {
    waiting: Vec<Waiting>,
    moved: Vec<PathBuf>,
    stayed: Vec<(PathBuf, String)>,
}

/// The file's name as the warning and the note show it.
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// The warning's words for `files`; `open` when a tab shows one of them.
pub fn warning(files: &[PathBuf], open: bool) -> (String, String) {
    let title = match files {
        [one] => format!("Move “{}” to the Recycle Bin?", name_of(one)),
        _ => format!("Move {} files to the Recycle Bin?", files.len()),
    };
    let mut detail = String::new();
    if files.len() > 1 {
        let listed = if files.len() > NAMES_LISTED {
            NAMES_LISTED - 1
        } else {
            files.len()
        };
        for path in &files[..listed] {
            detail.push_str(&name_of(path));
            detail.push('\n');
        }
        if listed < files.len() {
            detail.push_str(&format!("and {} more\n", files.len() - listed));
        }
        detail.push('\n');
    }
    if open {
        detail.push_str(if files.len() == 1 {
            "Cove will save and close it first. "
        } else {
            "Cove will save and close any open files first. "
        });
    }
    detail.push_str(if files.len() == 1 {
        "You can restore it from the Recycle Bin."
    } else {
        "You can restore them from the Recycle Bin."
    });
    (title, detail)
}

/// The note's words for files that stayed where they were.
pub(super) fn stayed_note(stayed: &[(PathBuf, String)]) -> (String, String) {
    let title = match stayed {
        [(one, _)] => format!("“{}” wasn’t moved to the Recycle Bin", name_of(one)),
        _ => format!("{} files weren’t moved to the Recycle Bin", stayed.len()),
    };
    let detail = stayed
        .iter()
        .map(|(path, why)| format!("{}: {why}", name_of(path)))
        .collect::<Vec<_>>()
        .join("\n");
    (title, detail)
}

fn refusal_words(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Missing => "It’s no longer there.".into(),
        Refusal::Replaced => "Another app changed it, so Cove left it where it is.".into(),
        Refusal::Failed(reason) => reason.clone(),
    }
}

impl Prev {
    /// File > Move to Recycle Bin in window `window`, whose active tab is `doc`.
    pub fn trash_front(&mut self, window: window::Id, doc: DocId) -> Task<Message> {
        if self
            .windows
            .get(&window)
            .is_none_or(|window| window.settings_open)
        {
            return Task::none();
        }
        if self.start_mut(window).is_some() {
            return self.trash_from_start(window, None);
        }
        if let Some(images) = self.images_mut(doc) {
            // A photo that can't move as it is says why, without asking.
            if images.trash_target().is_some() && images.explain_trash_refusal() {
                return Task::none();
            }
        }
        if let Some(path) = self
            .images_mut(doc)
            .and_then(|images| images.trash_target())
        {
            return self.ask_to_trash(window, vec![path], Some(doc));
        }
        let Some(path) = self
            .tab(doc)
            .and_then(|tab| tab.content.share_path(false))
            .map(Path::to_path_buf)
        else {
            return Task::none();
        };
        self.ask_to_trash(window, vec![path], None)
    }

    /// Whether File > Move to Recycle Bin has something to move in the front
    /// window.
    pub fn can_trash_front(&self, window: &Window) -> bool {
        if window.settings_open {
            return false;
        }
        match &window.active_tab().content {
            Content::Start(start) => !start.picked_shown(self.recent()).is_empty(),
            Content::Document(document) => {
                if let Some(images) = &document.images {
                    images.trash_target().is_some()
                } else {
                    window.active_tab().content.share_path(false).is_some()
                }
            }
        }
    }

    /// Move to Recycle Bin on the Start screen: for `clicked`'s file when it was
    /// right-clicked, or the files picked. A right-click on a file that is
    /// not picked acts on that file alone, as in File Explorer.
    pub fn trash_from_start(
        &mut self,
        window: window::Id,
        clicked: Option<PathBuf>,
    ) -> Task<Message> {
        let recent = self.recent();
        let Some(Content::Start(start)) = self
            .windows
            .get(&window)
            .filter(|window| !window.settings_open)
            .map(|window| &window.active_tab().content)
        else {
            return Task::none();
        };
        let picked = start.picked_shown(recent);
        let files = match clicked {
            Some(path) if !picked.contains(&path) => {
                let start = self.start_mut(window).unwrap();
                start.picked = vec![path.clone()];
                start.selected = Some(path.clone());
                vec![path]
            }
            _ => picked,
        };
        self.ask_to_trash(window, files, None)
    }

    /// Asks about moving `paths` to the Recycle Bin, unless the setting says not
    /// to ask, and moves them once the person agrees.
    pub fn ask_to_trash(
        &mut self,
        window: window::Id,
        mut paths: Vec<PathBuf>,
        photo: Option<DocId>,
    ) -> Task<Message> {
        let mut seen = std::collections::BTreeSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        if paths.is_empty() {
            return Task::none();
        }
        let question = Question {
            files: paths
                .iter()
                .map(|path| (path.clone(), prev_store::trash::identity(path)))
                .collect(),
            photo,
        };
        // Use the same snapshot for this check and the eventual move.
        // A password prompt (or a delayed file watcher) can still show the
        // old file after something else has taken its place.
        for (path, observed) in &question.files {
            let changed = all_showing(&self.windows, path).into_iter().any(|doc| {
                let known = self.tab(doc).and_then(|tab| match &tab.content {
                    Content::Document(shown) => shown.known_file(path),
                    _ => None,
                });
                known.is_some_and(|known| Some(&known) != observed.as_ref())
            });
            if changed {
                self.trash_batches.push(Batch {
                    stayed: vec![(path.clone(), refusal_words(&Refusal::Replaced))],
                    ..Batch::default()
                });
                return Task::none();
            }
        }
        if !self.settings.ask_before_trash {
            return self.begin_trash(question);
        }
        let open = photo.is_none()
            && paths
                .iter()
                .any(|path| showing(&self.windows, path).is_some());
        let (title, detail) = warning(&paths, open);
        self.trash_tickets += 1;
        let ticket = self.trash_tickets;
        self.trash_questions.insert(ticket, question);
        #[cfg(headless)]
        {
            let _ = window;
            self.trash_asked.push((title, detail));
            Task::none()
        }
        #[cfg(not(headless))]
        {
            let words = prev::recycle_bin::Question {
                title,
                detail,
                confirm: "Move to Recycle Bin".to_owned(),
                cancel: prev::fl!("common-cancel"),
                dont_ask: Some("Don’t ask again".into()),
                risky: true,
            };
            with_live_title_bar(window, move |handle| {
                let answer = move |agreed, dont_ask| {
                    crate::post(External::TrashAnswered(ticket, agreed, dont_ask))
                };
                if prev::recycle_bin::ask(handle, &words, answer) {
                    Message::Nothing
                } else {
                    // No window to ask on: nothing moves.
                    Message::External(External::TrashAnswered(ticket, false, false))
                }
            })
        }
    }

    /// The file `message` says Cove has just written, as that save left it.
    fn just_saved(&mut self, message: &Message) -> Option<(PathBuf, FileIdentity)> {
        use markdown::edit::SaveOutcome;
        match message {
            Message::Pdf(doc, pdf_window::Message::Saved(_, _, Ok(()))) => {
                let pdf = self.pdf_mut(*doc)?;
                let stamp = pdf.document()?.last_stamp()?;
                Some((pdf.path().to_owned(), pdf_file_identity(stamp)))
            }
            Message::Markdown(
                doc,
                markdown::Message::SaveFinished(SaveOutcome::Saved { identity, .. }),
            ) => {
                let path = self.markdown_mut(*doc)?.path().to_owned();
                Some((path, identity.clone()))
            }
            Message::Image(doc, message) => self.images_mut(*doc)?.just_saved(message),
            Message::FinalSaveDone(doc, pdf_window::Message::Saved(_, _, Ok(()))) => {
                let pdf = self.pending_saves.get_mut(doc)?.pdf_mut()?;
                let stamp = pdf.document()?.last_stamp()?;
                Some((pdf.path().to_owned(), pdf_file_identity(stamp)))
            }
            _ => None,
        }
    }

    /// A file waiting to be moved, or still being asked about, is from now
    /// on the one Cove itself has just written, so its own saves do not
    /// count as another app's change. Those saves refuse a file another app
    /// replaced, and one replaced after them still stays where it is.
    pub(super) fn trash_follows_own_save(&mut self, message: &Message) {
        if self.trash_questions.is_empty() && self.trash_batches.is_empty() {
            return;
        }
        let Some((saved, written)) = self.just_saved(message) else {
            return;
        };
        let place = prev_store::paths::canonical(&saved);
        let asked = self.trash_questions.values_mut();
        let asked = asked.flat_map(|question| &mut question.files);
        let asked = asked.map(|(path, identity)| (&*path, identity));
        let agreed = self.trash_batches.iter_mut();
        let agreed = agreed.flat_map(|batch| &mut batch.waiting);
        let agreed = agreed.map(|file| (&file.path, &mut file.identity));
        for (path, identity) in asked.chain(agreed) {
            if identity.is_some() && (*path == saved || prev_store::paths::canonical(path) == place)
            {
                *identity = Some(written.clone());
            }
        }
    }

    /// The person answered warning `ticket`: Move to Recycle Bin or Cancel, and
    /// whether they ticked "Don't ask again". Cancel changes nothing, the
    /// setting included.
    pub fn trash_answered(&mut self, ticket: u64, agreed: bool, dont_ask: bool) -> Task<Message> {
        let Some(question) = self.trash_questions.remove(&ticket) else {
            return Task::none();
        };
        if !agreed {
            return Task::none();
        }
        if dont_ask && self.settings.ask_before_trash {
            self.settings.ask_before_trash = false;
            self.save_settings();
        }
        self.begin_trash(question)
    }

    /// Closes the tabs showing the files, writing their edits, and moves
    /// the files once they are closed ([`Self::settle_trash`]).
    fn begin_trash(&mut self, question: Question) -> Task<Message> {
        if let Some(doc) = question.photo {
            let Some((path, _)) = question.files.into_iter().next() else {
                return Task::none();
            };
            let task = self.update_inner(Message::Image(
                doc,
                image_window::Message::TrashIfCurrent(path.clone()),
            ));
            if !path.exists() {
                return Task::batch([task, self.forget_recents(&[path])]);
            }
            return task;
        }
        let mut tasks = Vec::new();
        let mut batch = Batch::default();
        for (path, identity) in question.files {
            let docs = all_showing(&self.windows, &path);
            batch.waiting.push(Waiting { path, identity });
            for doc in docs {
                // The person agreed to move the file: typing in a Markdown
                // file is saved into it without asking again. A photo's
                // markup still asks, as it is exported to a copy or lost.
                let save_without_asking = self.markdown_mut(doc).is_some();
                tasks.push(self.begin_tab_close(doc, save_without_asking));
            }
        }
        self.trash_batches.push(batch);
        Task::batch(tasks)
    }

    /// Whether tab `doc` is on its way to closing: saving, asking about
    /// its edits, or its window closing.
    fn tab_closing(&self, doc: DocId) -> bool {
        self.closing.contains_key(&doc)
            || self.close_prompts.contains_key(&doc)
            || self
                .locate(doc)
                .is_some_and(|(window, _)| self.windows[&window].closing_native)
    }

    /// Moves each waiting file whose tabs have all closed, and gives up on
    /// those whose tab stayed open; after any update.
    pub(super) fn settle_trash(&mut self) -> Task<Message> {
        self.settle_trash_now(false)
    }

    /// Cove is about to quit with every edit written. Tabs close only as
    /// it quits, so the files still waiting for them move now, and any
    /// that can't are named in the note.
    pub(super) fn trash_before_quit(&mut self) -> Task<Message> {
        self.settle_trash_now(true)
    }

    fn settle_trash_now(&mut self, quitting: bool) -> Task<Message> {
        if self.trash_batches.is_empty() {
            return Task::none();
        }
        let mut batches = std::mem::take(&mut self.trash_batches);
        let mut tasks = Vec::new();
        for batch in &mut batches {
            let mut still = Vec::new();
            for file in std::mem::take(&mut batch.waiting) {
                let docs = all_showing(&self.windows, &file.path);
                let written = quitting
                    && docs
                        .iter()
                        .all(|doc| self.save_state(*doc) == SaveState::Saved);
                if !docs.is_empty() && !written {
                    if quitting {
                        batch
                            .stayed
                            .push((file.path, "Cove quit before its edits were saved.".into()));
                    } else if docs.iter().all(|doc| self.tab_closing(*doc)) {
                        still.push(file);
                    } else {
                        batch.stayed.push((
                            file.path,
                            "It’s still open in Cove because edits couldn’t be saved or closing was canceled."
                                .into(),
                        ));
                    }
                    continue;
                }
                // A closed PDF may still be writing its last edits.
                if !self.pending_saves.is_empty() && !quitting {
                    still.push(file);
                    continue;
                }
                match prev_store::trash::move_to_trash(&file.path, file.identity.as_ref()) {
                    Ok(_landed) => {
                        #[cfg(headless)]
                        self.trash_landed.extend(_landed);
                        batch.moved.push(file.path);
                    }
                    Err(refusal) => batch.stayed.push((file.path, refusal_words(&refusal))),
                }
            }
            batch.waiting = still;
        }
        let (done, waiting): (Vec<_>, Vec<_>) = batches
            .into_iter()
            .partition(|batch| batch.waiting.is_empty());
        self.trash_batches = waiting;
        for batch in done {
            if !batch.moved.is_empty() {
                tasks.push(self.forget_recents(&batch.moved));
            }
            if !batch.stayed.is_empty() {
                let (title, detail) = stayed_note(&batch.stayed);
                self.tell(&title, &detail);
            }
        }
        if self.trash_batches.is_empty() && !quitting {
            tasks.push(self.exit_if_done());
        }
        Task::batch(tasks)
    }

    /// Says something no window is there to say, and waits for OK.
    pub(super) fn tell(&mut self, title: &str, detail: &str) {
        #[cfg(headless)]
        self.trash_notes.push((title.into(), detail.into()));
        #[cfg(not(headless))]
        prev::recycle_bin::tell(title, detail, "OK");
    }

    /// Takes `paths` out of the recent files, as Remove from Recents does.
    pub(super) fn forget_recents(&mut self, paths: &[PathBuf]) -> Task<Message> {
        for path in paths {
            prev::recents::remove(path);
            self.previews.forget(path);
            for window in self.windows.values_mut() {
                for tab in &mut window.tabs {
                    if let Content::Start(start) = &mut tab.content {
                        start.picked.retain(|picked| picked != path);
                        if start.selected.as_ref() == Some(path) {
                            start.selected = None;
                        }
                    }
                }
            }
        }
        self.recent_reads += 1;
        let before = self.recent_files.len();
        self.recent_files.retain(|file| !paths.contains(&file.path));
        self.broadcast_recent_files();
        self.start_generation += 1;
        Task::batch([
            self.fit_start_min_sizes(before),
            self.make_previews(),
            self.refresh_recent_files(),
        ])
    }
}
