//! One ordered queue per catalog. Only the worker waits for another Cove
//! process. A barrier finishes every accepted change, including after an error.
use std::path::{Path, PathBuf};
use std::{io, sync::mpsc, thread};

/// On rename, clear stale entries under the new name even when the old
/// document has no entry. Return whether the catalog needs writing.
pub(crate) fn relocate<T>(
    entries: &mut Vec<T>,
    old: &Path,
    new: &Path,
    path: impl Fn(&mut T) -> &mut PathBuf,
) -> bool {
    if old == new {
        return false;
    }
    let before = entries.len();
    let mut moved = false;
    entries.retain_mut(|entry| {
        let current = path(entry);
        if current == new {
            return false;
        }
        if !moved && current == old {
            *current = new.to_owned();
            moved = true;
        }
        true
    });
    moved || entries.len() != before
}

type Job = Box<dyn FnOnce() -> io::Result<()> + Send>;

#[derive(Default)]
pub(crate) struct Writer(Option<Worker>);
struct Worker {
    send: mpsc::Sender<Job>,
    job: thread::JoinHandle<io::Result<()>>,
}

impl Writer {
    pub fn push(
        &mut self,
        job: impl FnOnce() -> io::Result<()> + Send + 'static,
    ) -> io::Result<()> {
        if self.0.is_none() {
            let (send, receive) = mpsc::channel::<Job>();
            let worker = thread::Builder::new()
                .name("cove-catalog".into())
                .spawn(move || {
                    let mut outcome = Ok(());
                    for write in receive {
                        if let Err(error) = write() {
                            eprintln!("Cove couldn't save a catalog: {error}");
                            outcome = Err(error);
                        }
                    }
                    outcome
                })?;
            self.0 = Some(Worker { send, job: worker });
        }
        self.0
            .as_ref()
            .unwrap()
            .send
            .send(Box::new(job))
            .map_err(|_| io::Error::other("catalog writer stopped"))
    }

    pub fn drain(&mut self) -> io::Result<()> {
        let Some(Worker { send, job }) = self.0.take() else {
            return Ok(());
        };
        drop(send);
        job.join()
            .unwrap_or_else(|_| Err(io::Error::other("catalog writer stopped")))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.drain();
    }
}
