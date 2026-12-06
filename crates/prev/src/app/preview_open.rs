//! Only a pictured activation creates these tasks. The ordinary open message
//! owns window creation; its synchronous dispatch hands the proof to that ID.
use super::*;
use iced::futures::{
    channel::oneshot,
    future::{Either, select},
};
use prev::preview_helper::{Fingerprint, Snapshot, TIMEOUT};
use start::preview::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Loaded,
    Drawn,
}

pub(super) struct Click {
    key: Key,
    hash: Fingerprint,
    from: OpenFrom,
}

pub(super) struct Opening {
    path: PathBuf,
    before: Snapshot,
    pub(super) waiting_load: bool,
    loaded_ok: bool,
    drawn_ok: bool,
    waiting_password: bool,
}

// Scheduling seam: the headless app tests decide exactly when a check
// completes. Filesystem and helper protocol tests run the production child.
#[cfg(test)]
type PendingCheck = (PathBuf, bool, oneshot::Sender<Option<Snapshot>>);

#[cfg(test)]
thread_local! {
    pub(super) static CHECKS: std::cell::RefCell<Vec<PendingCheck>> = Default::default();
}

fn snapshot(
    path: PathBuf,
    chain: bool,
) -> impl std::future::Future<Output = Option<Snapshot>> + Send {
    let (tx, rx) = oneshot::channel();
    #[cfg(test)]
    CHECKS.with_borrow_mut(|checks| checks.push((path, chain, tx)));
    #[cfg(not(test))]
    let _ = std::thread::Builder::new()
        .name("prev-preview-check".into())
        .spawn(move || {
            let value = std::env::current_exe()
                .ok()
                .and_then(|program| prev::preview_helper::snapshot_at(&program, &path, chain));
            let _ = tx.send(value);
        });
    bounded_reply(rx, futures_timer::Delay::new(TIMEOUT))
}

async fn bounded_reply(
    rx: oneshot::Receiver<Option<Snapshot>>,
    deadline: impl std::future::Future<Output = ()> + Unpin,
) -> Option<Snapshot> {
    // Report failure on time even if the kernel is still finishing a
    // blocked child's termination. Its supervisor remains responsible for reaping.
    match select(rx, deadline).await {
        Either::Left((answer, _)) => answer.ok().flatten(),
        Either::Right(_) => None,
    }
}

impl Prev {
    pub(super) fn check_click(
        &mut self,
        key: Key,
        hash: Fingerprint,
        window: Option<window::Id>,
    ) -> Task<Message> {
        if !self.previews_on()
            || self.previews.tile_revealed(&key.path)
            || !self.recent_files.iter().any(|file| file.path == key.path)
            || self.checking_clicks.contains_key(&key.path)
        {
            return Task::none();
        }
        let from = window.map_or(OpenFrom::External, OpenFrom::Start);
        if self.tab_showing(&key.path).is_some() {
            return self.open_from(vec![key.path], from);
        }
        self.checking_clicks.insert(
            key.path.clone(),
            Click {
                key: key.clone(),
                hash,
                from,
            },
        );
        Task::perform(snapshot(key.path.clone(), true), move |s| {
            Message::ClickChecked(key.clone(), hash, s)
        })
    }

    pub(super) fn clicked(
        &mut self,
        key: Key,
        hash: Fingerprint,
        found: Option<Snapshot>,
    ) -> Task<Message> {
        let Some(click) = self
            .checking_clicks
            .get(&key.path)
            .filter(|click| click.key == key && click.hash == hash)
        else {
            return Task::none();
        };
        let from = click.from;
        self.checking_clicks.remove(&key.path);
        let Some(before) = found.filter(|s| s.file == key.identity && s.hash == hash) else {
            if !self.previews_on() {
                for w in self
                    .windows
                    .values_mut()
                    .filter(|w| matches!(w.active_tab().content, Content::Start(_)))
                {
                    w.active_tab_mut().notice = Some(prev::fl!("app-preview-stale"));
                }
                return Task::none();
            }
            self.start_generation += 1;
            self.previews.reveal_tile(key.path.clone());
            // Discard the old list identity and get a fresh one before regeneration.
            self.update_recent_keys(vec![(key.path, None)]);
            return self.update_inner(Message::StartRecheck);
        };
        self.checked_open = Some(Opening {
            path: key.path.clone(),
            before,
            waiting_load: true,
            loaded_ok: false,
            drawn_ok: false,
            waiting_password: false,
        });
        let task = self.open_from(vec![key.path], from);
        debug_assert!(self.checked_open.is_none());
        task
    }

    pub(super) fn bind_preview_open(&mut self, id: DocId, mut opening: Opening) -> Task<Message> {
        let w = self.tab_mut(id).expect("window just created");
        if let Content::Document(d) = &w.content
            && (d.images.is_some() || d.pdf.is_some())
            && d.path == opening.path
        {
            opening.drawn_ok = d.images.is_some();
            w.preview_open = Some(opening);
            Task::perform(futures_timer::Delay::new(TIMEOUT), move |()| {
                Message::OpenTimedOut(id)
            })
        } else {
            self.warn_preview(id);
            Task::none()
        }
    }

    pub(super) fn warn_preview(&mut self, id: DocId) {
        if let Some(w) = self.tab_mut(id) {
            w.preview_open = None;
            w.preview_notice = Some(prev::fl!("app-changed-while-opening"));
        }
    }

    pub(super) fn checked(&mut self, id: DocId, stage: Stage, ok: bool) {
        let Some(w) = self.tab_mut(id) else {
            return;
        };
        let Some(o) = w.preview_open.as_mut() else {
            return;
        };
        if !ok {
            self.warn_preview(id);
            return;
        }
        match stage {
            Stage::Loaded => o.loaded_ok = true,
            Stage::Drawn => o.drawn_ok = true,
        }
        if o.loaded_ok && o.drawn_ok {
            w.preview_open = None
        }
    }

    pub(super) fn observe_preview_open(&mut self, message: &Message) -> Option<Task<Message>> {
        use prev_pdf::worker::Opened;
        let (id, pass, ok, unlock) = match message {
            Message::Pdf(id, pdf_window::Message::Opened(result)) => (
                *id,
                matches!(result, Ok(Opened::NeedsPassword)),
                result.is_ok(),
                false,
            ),
            Message::Pdf(id, pdf_window::Message::Unlocked(Ok(Some(_)))) => {
                (*id, false, true, true)
            }
            Message::Pdf(id, pdf_window::Message::Unlocked(Err(_))) => (*id, false, false, true),
            Message::Image(id, image_window::Message::Loaded(0, _, result)) => {
                (*id, false, result.is_ok(), false)
            }
            _ => return None,
        };
        let w = self.tab_mut(id)?;
        let opening = w.preview_open.as_mut()?;
        if unlock {
            if !opening.waiting_password {
                return None;
            }
            opening.waiting_password = false;
        } else {
            if !opening.waiting_load {
                return None;
            }
            opening.waiting_load = false;
            opening.waiting_password = pass;
        }
        let still_loading_image = match message {
            Message::Image(_, image_window::Message::Loaded(index, _, _)) => {
                matches!(&w.content,Content::Document(d) if d.images.as_ref().and_then(|images|images.paths().nth(*index))==Some(opening.path.as_path()))
            }
            _ => true,
        };
        if !ok || !still_loading_image {
            self.warn_preview(id);
            return None;
        }
        let path = opening.path.clone();
        let before = opening.before.clone();
        let mut tasks = Vec::new();
        if !unlock {
            let expected = before.clone();
            tasks.push(Task::perform(snapshot(path.clone(), true), move |found| {
                Message::OpenChecked(id, Stage::Loaded, found.as_ref() == Some(&expected))
            }));
        }
        if !pass
            && let Content::Document(d) = &w.content
            && let Some(pdf) = &d.pdf
        {
            let draw = pdf.observe_first_page();
            tasks.push(Task::perform(
                async move {
                    match select(draw, futures_timer::Delay::new(TIMEOUT)).await {
                        Either::Left((Ok(()), _)) => snapshot(path, false)
                            .await
                            .is_some_and(|s| s.file == before.file && s.hash == before.hash),
                        _ => false,
                    }
                },
                move |ok| Message::OpenChecked(id, Stage::Drawn, ok),
            ));
        }
        Some(Task::batch(tasks))
    }
}

#[cfg(test)]
#[test]
fn a_storage_timeout_finishes_even_while_the_worker_is_reaping() {
    let (sender, receiver) = oneshot::channel();
    assert!(
        iced::futures::executor::block_on(bounded_reply(receiver, std::future::ready(())))
            .is_none()
    );
    assert!(sender.is_canceled());
}
