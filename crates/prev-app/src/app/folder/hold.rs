//! What a window still shows while the file that comes next gets ready out of
//! sight, so there is never a blank page or "Opening…" between them. Nothing
//! typed, clicked or chosen meanwhile reaches the file nobody can see yet.
use super::*;
use std::time::Instant;
use ui::tab_keep::LONGEST;

#[derive(Default)]
pub(in crate::app) struct Holds {
    waiting: BTreeMap<window::Id, Hold>,
    on_screen: BTreeMap<window::Id, DocId>,
    #[cfg(headless)]
    no_screen: bool,
}

struct Hold {
    shown: Shown,
    next: DocId,
    since: Instant,
}

enum Shown {
    Left(Box<Tab>),
    Tab(DocId),
}

impl Holds {
    /// The arrows on the page that stands in for `next` go by where that
    /// leads.
    pub(super) fn heading(&mut self, id: window::Id, next: DocId, leads: usize) {
        if let Some(hold) = self.waiting.get_mut(&id)
            && hold.next == next
            && let Shown::Left(tab) = &mut hold.shown
            && let Content::Document(left) = &mut tab.content
            && let Some(folder) = left.folder_mut()
        {
            folder.heading = Some(leads);
        }
    }
}

impl KeyboardLayer {
    /// The reader is in front, even if its page only stands in for a file
    /// that has not shown yet.
    pub(in crate::app) fn reading(self) -> bool {
        matches!(self, Self::Reader | Self::Held)
    }

    /// Nothing may act on a file that has not shown yet, but what leaves it
    /// works at once.
    pub(in crate::app) fn allows(self, action: Action) -> bool {
        self != Self::Held
            || matches!(
                action,
                Action::NextFile
                    | Action::PreviousFile
                    | Action::CloseWindow
                    | Action::Open
                    | Action::Quit
            )
    }
}

impl Document {
    fn opening(&self) -> bool {
        self.pdf.as_ref().is_some_and(|p| p.opening())
            || self.images.as_ref().is_some_and(|i| i.opening())
            || self.markdown.as_ref().is_some_and(|m| m.opening())
    }

    /// Whether there is something to look at: a page that is drawn, or a
    /// message in its place.
    pub(super) fn pictured(&self) -> bool {
        !self.opening() && self.pdf.as_ref().is_none_or(|p| p.pictured())
    }
}

impl Prev {
    /// The tab window `id` still shows, while the active one gets ready.
    pub fn folder_hold(&self, id: window::Id) -> Option<&Tab> {
        let hold = self.folder_holds.waiting.get(&id)?;
        let window = self.windows.get(&id)?;
        if window.active_tab().id != hold.next {
            return None;
        }
        match &hold.shown {
            Shown::Left(tab) => Some(tab),
            Shown::Tab(doc) => {
                let tab = window.tabs.iter().find(|tab| tab.id == *doc);
                tab.filter(|_| !window.has_companion(*doc))
            }
        }
    }

    /// For a test that draws nothing: a file that is open counts as shown.
    #[cfg(headless)]
    pub fn without_a_screen(&mut self) {
        self.folder_holds.no_screen = true;
    }

    pub(super) fn drawn(&self, document: &Document) -> bool {
        #[cfg(headless)]
        if self.folder_holds.no_screen {
            return !document.opening();
        }
        document.pictured()
    }

    fn hold(&mut self, id: window::Id, shown: Shown, next: DocId) -> Task<Message> {
        let since = Instant::now();
        let hold = Hold { shown, next, since };
        self.folder_holds.waiting.insert(id, hold);
        Task::perform(prev::bg::delay(LONGEST), |_| Message::Nothing)
    }

    /// Keeps the tab a step took out of window `id` in sight until `next` is
    /// ready. After a step on from a file that never showed, that is still
    /// the one before it.
    pub(super) fn hold_left(&mut self, id: window::Id, left: Tab, next: DocId) -> Task<Message> {
        let shown = match self.folder_holds.waiting.remove(&id) {
            Some(hold) if hold.next == left.id => {
                self.doc_gone(left.id);
                hold.shown
            }
            _ => Shown::Left(Box::new(left)),
        };
        self.hold(id, shown, next)
    }

    /// Shows each file that is drawn, has failed or has taken too long, and
    /// looks through its folder again for changes made during the step. Keeps
    /// the tab that was in front when one with nothing to show yet has come
    /// before it, however it was opened, unless another page is beside that.
    pub(super) fn sync_holds(&mut self) -> Task<Message> {
        for id in self
            .folder_holds
            .waiting
            .keys()
            .copied()
            .collect::<Vec<_>>()
        {
            self.release_hold(id);
        }
        let mut tasks = Vec::new();
        for id in self.windows.keys().copied().collect::<Vec<_>>() {
            if self.folder_hold(id).is_some() {
                continue;
            }
            let window = &self.windows[&id];
            let tab = window.active_tab();
            let next = tab.id;
            let shown = &mut self.folder_holds.on_screen;
            let before = *shown.entry(id).or_insert(next);
            let page = |tab: &Tab| tab.id == before && matches!(tab.content, Content::Document(_));
            if before != next
                && !window.has_companion(before)
                && matches!(&tab.content, Content::Document(d) if d.opening())
                && window.tabs.iter().any(page)
            {
                tasks.push(self.hold(id, Shown::Tab(before), next));
            } else {
                shown.insert(id, next);
            }
        }
        let windows = &self.windows;
        let shown = &mut self.folder_holds.on_screen;
        shown.retain(|id, _| windows.contains_key(id));
        Task::batch(tasks)
    }

    fn release_hold(&mut self, id: window::Id) {
        let hold = &self.folder_holds.waiting[&id];
        let blank = |tab: &Tab| matches!(&tab.content, Content::Document(d) if !self.drawn(d));
        if self.folder_hold(id).is_some()
            && hold.since.elapsed() < LONGEST
            && self.tab(hold.next).is_some_and(blank)
        {
            return;
        }
        let Hold { shown, next, .. } = self.folder_holds.waiting.remove(&id).unwrap();
        if self.active(id) == Some(next) {
            // In sight from here on, even if it is still opening.
            self.folder_holds.on_screen.insert(id, next);
        }
        if let Shown::Left(old) = shown {
            self.doc_gone(old.id);
            if let Some(folder) = self.document_mut(next).and_then(Document::folder_mut) {
                folder.scanned = None;
            }
        }
    }
}

/// What still works on a page that only stands in for tab `next`: looking at
/// it, the row of tabs, the page beside it, and stepping on to another file.
pub(in crate::app) fn while_held(next: DocId, message: Message) -> Message {
    let (Message::Pdf(_, pdf_window::Message::Side(outside))
    | Message::Image(_, image_window::Message::Side(outside))
    | Message::Markdown(_, markdown::Message::Side(outside))) = &message
    else {
        return message.view_only();
    };
    if matches!(outside.take(), Some(Pick::Go(_) | Pick::Step(_))) {
        return Message::Pdf(next, pdf_window::Message::Side(outside.clone()));
    }
    outside.take().map_or(Message::Nothing, Message::view_only)
}
