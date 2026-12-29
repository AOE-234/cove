//! What leaves the document, by Print, Export, Combine or a copy into another
//! window, waits for what is still on its way into it. The wait ends when
//! that arrives, or with a question, never silently.
use super::*;
use iced::futures::channel::oneshot;
use std::time::Instant;

/// How long a print or an export waits before Cove asks whether to go on
/// without what is missing.
const PATIENCE: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(test) { 50 } else { 5000 });

pub type DocumentCopy = std::pin::Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;
type AskCopy = fn(&DocumentHandle) -> DocumentCopy;

pub(super) enum Leaving {
    Print,
    Export(
        Box<pages_ui::ExportDialog>,
        prev_store::atomic::ExportTarget,
    ),
    /// Asks the document thread for a copy, for whoever holds the other end.
    Copy(AskCopy, oneshot::Sender<DocumentCopy>),
}

/// What going on without the missing thing would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Late {
    Leave,
    Close,
}

impl PdfWindow {
    fn leaving_waits(&self, way: &Leaving) -> bool {
        self.arriving() || self.pages_hold(way)
    }

    /// An export names pages by number, and the document may already hold a
    /// page change this window has not heard of. The others take it all, but
    /// for an Undo or Redo that waits for the pages.
    fn pages_hold(&self, way: &Leaving) -> bool {
        self.page_commands_wait()
            && (matches!(way, Leaving::Export(..))
                || (self.viewer()).is_some_and(|viewer| viewer.edit.pressed_early.is_some()))
    }

    pub(super) fn leave(&mut self, way: Leaving) -> Task<Message> {
        let commit = self.commit_typing();
        if !self.leaving_waits(&way) {
            return Task::batch([commit, self.leave_now(way)]);
        }
        if !matches!(way, Leaving::Copy(..)) {
            self.notice = Some(crate::fl!("arrival-wait"));
        }
        self.leaving.push(way);
        let late = Task::perform(crate::bg::delay(PATIENCE), |()| Message::ArrivalLate);
        Task::batch([commit, late])
    }

    /// Words being typed in another tab of this file are not in the document
    /// yet, and only that tab can put them in. Says so, as Share does.
    pub(super) fn others_typing(&mut self) -> bool {
        let typing = self.sibling_holds_edits();
        if typing {
            self.notice = Some(crate::fl!("pdf-editing-elsewhere"));
        }
        typing
    }

    fn leave_now(&mut self, way: Leaving) -> Task<Message> {
        if self.sibling_holds_edits() {
            match way {
                Leaving::Print => _ = self.others_typing(),
                // The choices made stay up, to try again.
                Leaving::Export(mut export, _) => {
                    export.error = Some(crate::fl!("pdf-editing-elsewhere"));
                    self.export_dialog = Some(*export);
                }
                // Whoever asked is told, there.
                Leaving::Copy(_, send) => {
                    let refused = std::future::ready(Err(crate::fl!("pdf-editing-elsewhere")));
                    let _ = send.send(Box::pin(refused));
                }
            }
            return Task::none();
        }
        match way {
            Leaving::Print => self.print_copy(),
            Leaving::Export(export, target) => self.run_export_with(*export, target),
            Leaving::Copy(ask, send) => {
                if let Some(viewer) = self.viewer() {
                    let _ = send.send(ask(&viewer.handle));
                }
                Task::none()
            }
        }
    }

    /// A copy of the document made by `ask` once nothing is on its way.
    pub(super) fn leaving_copy(&mut self, ask: AskCopy) -> (Task<Message>, DocumentCopy) {
        let (send, asked) = oneshot::channel();
        let leave = self.leave(Leaving::Copy(ask, send));
        let copy = async move {
            match asked.await {
                Ok(copy) => copy.await,
                Err(_) => Err(crate::fl!("pages-redact-wait")),
            }
        };
        (leave, Box::pin(copy))
    }

    /// Goes on with what waited, after each message.
    pub fn leave_once_arrived(&mut self) -> Option<Task<Message>> {
        if !self.arriving() {
            self.closes_without = false;
            if matches!(self.late.take(), Some((Late::Close, _))) {
                let left = self.go_on();
                return Some(Task::batch([left, Task::done(Message::CloseWindow)]));
            }
        }
        let goes = (self.leaving.iter()).any(|way| !self.leaving_waits(way));
        goes.then(|| self.go_on())
    }

    /// What need not wait goes on now.
    fn go_on(&mut self) -> Task<Message> {
        let (still, now): (Vec<_>, Vec<_>) = std::mem::take(&mut self.leaving)
            .into_iter()
            .partition(|way| self.pages_hold(way));
        self.leaving = still;
        if now.is_empty() {
            return Task::none();
        }
        if self.leaving.is_empty() && self.notice == Some(crate::fl!("arrival-wait")) {
            self.notice = None;
        }
        let mut tasks = vec![self.commit_typing()];
        tasks.extend(now.into_iter().map(|way| self.leave_now(way)));
        Task::batch(tasks)
    }

    pub(super) fn arrival_late(&mut self) -> Task<Message> {
        // Nobody may be looking at this window: whoever asked is told.
        self.leaving.retain(|way| !matches!(way, Leaving::Copy(..)));
        // A page change alone always ends, so nothing is asked about it.
        if self.late.is_none() && !self.leaving.is_empty() && self.arriving() {
            self.late = Some((Late::Leave, Instant::now()));
        }
        Task::none()
    }

    /// The window has waited to close for as long as it may. Whether what it
    /// lacks is still on its way, so that Cove asks.
    pub fn ask_late_close(&mut self) -> bool {
        let asks = self.arriving();
        if asks {
            self.late = Some((Late::Close, Instant::now()));
        }
        asks
    }

    /// Whether the question has stood long enough to be read.
    pub fn late_stands(&self) -> bool {
        (self.late).is_some_and(|(_, asked)| asked.elapsed() >= component::STANDS)
    }

    /// The closing was called off, and Close Anyway with it.
    pub fn reset_late_close(&mut self) {
        self.closes_without = false;
    }

    pub(super) fn answer_late(&mut self, go_on: bool) -> Task<Message> {
        if go_on && !self.late_stands() {
            return Task::none();
        }
        let Some((late, _)) = self.late.take() else {
            return Task::none();
        };
        if !go_on {
            self.leaving.clear();
            self.notice = None;
            return Task::none();
        }
        let left = self.go_on();
        if late == Late::Leave {
            return left;
        }
        self.closes_without = true;
        Task::batch([left, Task::done(Message::CloseWindow)])
    }

    pub(super) fn late_dialog<'a>(
        &self,
        late: Late,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let go_on = match late {
            Late::Leave => crate::fl!("arrival-go-on"),
            Late::Close => crate::fl!("image-close-anyway"),
        };
        component::late_question(base, go_on, Message::AnswerLate)
    }
}
