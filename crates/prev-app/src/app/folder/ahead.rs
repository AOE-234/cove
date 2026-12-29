//! The photo the next step in the same direction leads to, read ahead so that
//! the step finds it ready (a PDF opens in a few milliseconds by itself). It
//! is read only: no tab, no entry among the
//! recent files, no mark and no save until the step has opened it, and only
//! if its file is still the one that was read.
use super::*;
use image_window::FittedPayload;
use std::sync::Weak;
use std::time::Duration;

/// How long a file has been in front before the next one is read.
const PAUSE: Duration = Duration::from_millis(200);
/// Larger files are read when they are opened.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
pub(in crate::app) struct Ahead {
    ticket: u64,
    /// The file in front, and the one that comes next.
    next: Option<(DocId, PathBuf)>,
    state: State,
    /// Ends with the wish for the file: its reading stops at the next step.
    wanted: Arc<()>,
    /// For the reader being made right now.
    pub(in crate::app) opening: Option<FittedPayload>,
    #[cfg(headless)]
    used: usize,
}

#[derive(Default)]
enum State {
    /// Nothing is read, or no more.
    #[default]
    Rest,
    Pause,
    Due,
    Reading,
    Ready(FittedPayload),
}

impl prev::memory_budget::Cache for Ahead {
    fn inventory(&self, pictures: &mut prev::memory_budget::Inventory, _: bool) {
        if let State::Ready(photo) = &self.state {
            pictures.add(photo.handle(), prev::memory_budget::Priority::Prefetch, 0);
        }
    }

    fn release(&mut self, victims: &std::collections::HashSet<iced::advanced::image::Id>) {
        if let State::Ready(photo) = &self.state
            && victims.contains(&photo.handle().id())
        {
            self.state = State::Rest;
        }
    }
}

impl Ahead {
    /// When memory is short, until the next step.
    pub(in crate::app) fn let_go(&mut self) {
        self.state = State::Rest;
        self.wanted = Arc::default();
    }
}

async fn read(path: PathBuf, wanted: Weak<()>) -> Option<FittedPayload> {
    let photo = prev::bg::spawn(move || {
        // Never a file that would have to be downloaded first.
        let key = start::preview::Key::now(&path)?;
        if key.len > MOST_BYTES || wanted.strong_count() == 0 {
            return None;
        }
        match filetype::detect_path(&path).ok()?? {
            FileKind::Image(format) => image_window::prepare(&path, format),
            _ => None,
        }
    });
    photo.await.ok()?
}

impl Prev {
    /// The document in front and the file the next step in the direction of
    /// the last one leads to.
    fn next_in_folder(&self) -> Option<(window::Id, DocId, &PathBuf)> {
        let only = || (self.windows.len() == 1).then(|| self.windows.keys().next().copied());
        let id = self.focused.or_else(|| only().flatten())?;
        let tab = self.windows.get(&id)?.active_tab();
        let Content::Document(document) = &tab.content else {
            return None;
        };
        let folder = document.folder()?;
        Some((id, tab.id, folder.neighbor(folder.travel?)?))
    }

    /// Whether the file in front needs nothing more, and nothing else is on
    /// its way.
    fn calm(&self, id: window::Id, doc: DocId) -> bool {
        self.folder_hold(id).is_none()
            && self.open_batches.is_empty()
            && self.closing.is_empty()
            && !self.quit_in_progress()
            && self.save_state(doc) == SaveState::Saved
            && matches!(self.tab(doc).map(|tab| &tab.content), Some(Content::Document(d)) if self.drawn(d))
    }

    pub(super) fn sync_ahead(&mut self) -> Task<Message> {
        // A step under way may be about to use what is ready.
        if !self.folder_steps.is_empty() {
            return Task::none();
        }
        let Some((id, doc, path)) = self.next_in_folder() else {
            if self.folder_ahead.next.take().is_some() {
                self.folder_ahead.let_go();
            }
            return Task::none();
        };
        let same = |(front, next): &(DocId, PathBuf)| *front == doc && next == path;
        if !self.folder_ahead.next.as_ref().is_some_and(same) {
            let next = Some((doc, path.clone()));
            let ahead = &mut self.folder_ahead;
            ahead.let_go();
            ahead.next = next;
            ahead.ticket += 1;
            ahead.state = State::Pause;
            let ticket = ahead.ticket;
            return Task::perform(prev::bg::delay(PAUSE), move |()| {
                Message::FolderAhead(ticket, None)
            });
        }
        if !matches!(self.folder_ahead.state, State::Due) || !self.calm(id, doc) {
            return Task::none();
        }
        let path = path.clone();
        self.folder_ahead.state = State::Rest;
        // Only photos, and not those the photo reader reads beside its own.
        let photo = image_window::image_source_by_extension(&path).is_some();
        let beside = self.images_mut(doc).is_some_and(|i| i.folder_browsing());
        if !photo || beside || showing(&self.windows, &path).is_some() {
            return Task::none();
        }
        self.folder_ahead.state = State::Reading;
        let ticket = self.folder_ahead.ticket;
        let wanted = Arc::downgrade(&self.folder_ahead.wanted);
        Task::perform(read(path, wanted), move |ready| {
            Message::FolderAhead(ticket, Some(ready))
        })
    }

    pub(in crate::app) fn on_folder_ahead(
        &mut self,
        ticket: u64,
        read: Option<Option<FittedPayload>>,
    ) {
        let ahead = &mut self.folder_ahead;
        if ahead.ticket != ticket {
            return;
        }
        ahead.state = match (&ahead.state, read) {
            (State::Pause, None) => State::Due,
            (State::Reading, Some(Some(ready))) => {
                prev::memory_budget::incoming(prev::memory_budget::size(ready.handle()));
                State::Ready(ready)
            }
            (State::Reading, Some(None)) => State::Rest,
            _ => return,
        };
    }

    /// What was read ahead of `file`, just looked at for the step from `doc`.
    pub(super) fn take_ahead(
        &mut self,
        doc: DocId,
        file: &tab_open::Probed,
    ) -> Option<FittedPayload> {
        let info = file.metadata.as_ref()?;
        let beside = self.images_mut(doc).and_then(|i| i.prepared(&file.path));
        let ready = match beside {
            Some(photo) => photo,
            None => {
                let ahead = &mut self.folder_ahead;
                (ahead.next.as_ref()).filter(|(_, next)| *next == file.path)?;
                match std::mem::take(&mut ahead.state) {
                    State::Ready(ready) => ready,
                    _ => return None,
                }
            }
        };
        let ready = Some(ready).filter(|ready| ready.is_of(info))?;
        #[cfg(headless)]
        {
            self.folder_ahead.used += 1;
        }
        Some(ready)
    }

    /// The file read ahead and waiting, and how many steps used one.
    #[cfg(headless)]
    pub fn read_ahead(&self) -> (Option<&Path>, usize) {
        let ahead = &self.folder_ahead;
        let ready = matches!(ahead.state, State::Ready(_)).then_some(ahead.next.as_ref());
        (ready.flatten().map(|(_, path)| path.as_path()), ahead.used)
    }
}
