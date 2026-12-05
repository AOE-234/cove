//! Small previews of recent files for the start window: the first page of
//! a PDF, or the image itself. Each is made by a separate, disposable
//! helper process (see `prev::preview_helper`), one at a time. The
//! helper verifies and decodes the same open file descriptor.
//!
//! A preview is kept under the identity of the file it was made from, and
//! shown for a row only while the row's file still has that identity, as
//! the start window looks again every few seconds. A row whose file a
//! document window shows keeps its tile.
//!
//! A pictured click carries the source fingerprint when the policy requires it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::Metadata;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use prev::filetype;
use prev::preview_helper::{self, Cancel, Identity, Outcome};

pub(in crate::app) use prev::preview_helper::{MOST_HIGH, MOST_WIDE};

/// The most previews made at once.
pub(in crate::app) const AT_ONCE: usize = 1;

/// How many previews are kept, for the life of the app.
const KEPT: usize = 64;

/// The most bytes of pixels the kept previews may hold together.
const KEPT_BYTES: usize = 4 * 1024 * 1024;

/// How long after a preview could not be made for a file, as it is, it is
/// tried again, if its row is still shown.
pub(in crate::app) const RETRY_AFTER: Duration = Duration::from_secs(30);

/// The most times a preview is tried for a file, as it is, while the app
/// runs: a file that keeps failing keeps its tile.
const MOST_TRIES: u8 = 3;

/// How many files' tries are counted; the oldest count is let go beyond.
const COUNTED: usize = 256;

/// How often a shown start window looks again at its rows' files.
pub(in crate::app) const RECHECK: Duration = Duration::from_secs(2);

#[cfg(test)]
thread_local! {
    /// How many times this thread asked this module to look at, open or
    /// preview a file: to show nothing here runs while previews are off.
    pub(in crate::app) static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts a look at the file system or a preview started from this
/// thread, in tests.
fn looked() {
    #[cfg(test)]
    LOOKS.with(|looks| looks.set(looks.get() + 1));
}

/// PDF extensions supported by the recent-file helper.
const PDF_EXTENSIONS: [&str; 1] = ["pdf"];

/// A file as it is: its path and the identity of the file there. A change
/// to its contents or details, or another file put in its place, gives it
/// another key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub path: PathBuf,
    pub(in crate::app) identity: Identity,
}

impl Key {
    /// Candidate identity from metadata the normal list already has. The
    /// helper validates the path and descriptor before supplying pixels.
    pub(in crate::app) fn of(path: &Path, metadata: &Metadata) -> Option<Self> {
        (metadata.is_file()
            && worth_trying(path, metadata.len())
            && preview_helper::is_local(metadata))
        .then(|| Self {
            path: path.to_owned(),
            identity: Identity::of(metadata),
        })
    }

    /// The key for the file now at `path`; looks at the file system.
    #[cfg(test)]
    pub(in crate::app) fn now(path: &Path) -> Option<Self> {
        looked();
        if std::fs::canonicalize(path).ok()? != path {
            return None;
        }
        let metadata = std::fs::metadata(path).ok()?;
        Self::of(path, &metadata)
    }

    /// A key for `path` as it is in no particular state, for pictures of
    /// the start window.
    #[cfg(test)]
    pub(in crate::app) fn at(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            identity: Identity {
                device: 0,
                inode: 0,
                len: 0,
                modified: (0, 0),
                changed: (0, 0),
            },
        }
    }
}

/// The lowercase extension of `path`.
fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Whether `path`'s extension is one a preview may be made for, at
/// `len` bytes: any PDF, or a supported raster image within the image decoder's budget.
pub(in crate::app) fn worth_trying(path: &Path, len: u64) -> bool {
    let extension = extension(path);
    PDF_EXTENSIONS.contains(&extension.as_str())
        || (len <= preview_helper::MOST_IMAGE_BYTES
            && filetype::EXTENSIONS.contains(&extension.as_str())
            && !matches!(extension.as_str(), "svg" | "svgz")
            && !filetype::MARKDOWN_EXTENSIONS.contains(&extension.as_str()))
}

/// What making a file's preview came to.
#[derive(Clone, Debug)]
pub(crate) enum Made {
    /// The preview of the file.
    Picture(Handle, preview_helper::Fingerprint),
    /// The file has no preview, as it is: it is of a kind not previewed,
    /// needs a password or is empty. It keeps its tile.
    Tile,
    /// Nothing is known: the helper failed, crashed or ran out of time or
    /// memory, the engine or decoder failed, or the file changed or could
    /// not be read. It keeps its tile, and is tried again after a while,
    /// up to [`MOST_TRIES`] times in all.
    Failed,
    /// No longer wanted, and stopped.
    Cancelled,
}

impl Made {
    fn from(outcome: Outcome, hash: preview_helper::Fingerprint) -> Self {
        match outcome {
            Outcome::Picture {
                width,
                height,
                pixels,
            } => Self::Picture(Handle::from_rgba(width, height, pixels), hash),
            Outcome::Failed | Outcome::TooLarge => Self::Failed,
            Outcome::Unsupported | Outcome::Password | Outcome::Empty => Self::Tile,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) struct Picture {
    pub handle: Handle,
    pub hash: preview_helper::Fingerprint,
}

/// The previews made, the one being made and those waiting their turn.
#[derive(Debug, Default)]
pub(in crate::app) struct Previews {
    revealed: HashSet<PathBuf>,
    /// Each file's preview, or none when it has none.
    made: HashMap<Key, Option<Picture>>,
    /// The keys of `made`, oldest first.
    order: VecDeque<Key>,
    /// The bytes of pixels `made` holds.
    bytes: usize,
    /// When making each of these failed; not tried again until
    /// [`RETRY_AFTER`] has passed.
    failed: HashMap<Key, Instant>,
    waiting: VecDeque<Key>,
    /// Those being made, each with what stops its helper.
    running: HashMap<Key, Cancel>,
    /// How many times each file's preview was started, the oldest count
    /// first.
    tries: HashMap<Key, u8>,
    counted: VecDeque<Key>,
}

impl Previews {
    /// Discard the session's pictures and queue, but a cancelled worker owns
    /// its slot until the worker has actually finished and reaped its child.
    pub(in crate::app) fn switch_off(&mut self) {
        for cancel in self.running.values() {
            cancel.store(true, Ordering::Relaxed);
        }
        *self = Self {
            running: std::mem::take(&mut self.running),
            ..Self::default()
        };
    }

    pub(in crate::app) fn finish(
        &mut self,
        asked: Key,
        job: &Cancel,
        of: Option<Key>,
        made: Made,
        keep: bool,
    ) -> Vec<(Key, Cancel)> {
        if !self
            .running
            .get(&asked)
            .is_some_and(|running| Arc::ptr_eq(running, job))
        {
            return Vec::new();
        }
        let made = if job.load(Ordering::Relaxed) {
            Made::Cancelled
        } else {
            made
        };
        self.made_at(asked, of, made, keep, Instant::now())
    }

    /// The preview made for `key`, if there is one.
    pub(in crate::app) fn get(&self, key: &Key) -> Option<&Picture> {
        if self.tile_revealed(&key.path) {
            return None;
        }
        self.made.get(key)?.as_ref()
    }

    pub(in crate::app) fn reveal_tile(&mut self, path: PathBuf) {
        // Keep the next deliberate activation a tile click. A new picture
        // can already be prepared for the next visit to the start window.
        self.order.retain(|key| key.path != path);
        self.made.retain(|key, value| {
            if key.path != path {
                return true;
            }
            self.bytes -= value.as_ref().map_or(0, |v| pixel_bytes(&v.handle));
            false
        });
        self.failed.retain(|k, _| k.path != path);
        self.tries.retain(|k, _| k.path != path);
        self.counted.retain(|k| k.path != path);
        self.revealed.insert(path);
    }

    /// Drop every cached, queued, running, and revealed entry for a file that
    /// no longer lives at `path` (for example after a rename).
    pub(in crate::app) fn forget(&mut self, path: &Path) {
        self.order.retain(|key| key.path != path);
        self.made.retain(|key, value| {
            if key.path != path {
                return true;
            }
            self.bytes -= value.as_ref().map_or(0, |v| pixel_bytes(&v.handle));
            false
        });
        self.failed.retain(|k, _| k.path != path);
        self.tries.retain(|k, _| k.path != path);
        self.counted.retain(|k| k.path != path);
        self.waiting.retain(|k| k.path != path);
        for (key, cancel) in &self.running {
            if key.path == path {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        self.revealed.remove(path);
    }

    pub(in crate::app) fn tile_revealed(&self, path: &Path) -> bool {
        self.revealed.contains(path)
    }

    pub(in crate::app) fn clear_tiles(&mut self) {
        self.revealed.clear();
    }

    pub(in crate::app) fn retain_tiles(&mut self, recent: &[super::RecentFile]) {
        self.revealed
            .retain(|path| recent.iter().any(|file| file.path == *path));
    }

    /// Whether nothing is made, being made or waiting.
    #[cfg(test)]
    pub(in crate::app) fn is_empty(&self) -> bool {
        self.made.is_empty() && self.running.is_empty() && self.waiting.is_empty()
    }

    /// The previews being made, each with whether it was told to stop.
    #[cfg(test)]
    pub(in crate::app) fn running(&self) -> Vec<(Key, bool)> {
        self.running
            .iter()
            .map(|(key, cancel)| (key.clone(), cancel.load(Ordering::Relaxed)))
            .collect()
    }

    /// Makes `wanted`, in order, the previews to make, in place of those
    /// waiting before, and stops one being made that is no longer wanted;
    /// gives the ones to start now, each with what stops it.
    pub(in crate::app) fn want(
        &mut self,
        wanted: impl IntoIterator<Item = Key>,
    ) -> Vec<(Key, Cancel)> {
        self.want_at(wanted, Instant::now())
    }

    fn want_at(
        &mut self,
        wanted: impl IntoIterator<Item = Key>,
        now: Instant,
    ) -> Vec<(Key, Cancel)> {
        self.failed
            .retain(|_, when| now.saturating_duration_since(*when) < RETRY_AFTER);
        self.waiting.clear();
        let wanted: Vec<Key> = wanted.into_iter().collect();
        for (key, cancel) in &self.running {
            if !wanted.contains(key) {
                cancel.store(true, Ordering::Relaxed);
            }
        }
        for key in wanted {
            if !self.made.contains_key(&key)
                && !self.running.contains_key(&key)
                && !self.failed.contains_key(&key)
                && !self.waiting.contains(&key)
                && self.tries.get(&key).is_none_or(|tries| *tries < MOST_TRIES)
            {
                self.waiting.push_back(key);
            }
        }
        self.start()
    }

    /// Notes what making `asked`'s preview came to, from the file with the
    /// key `of` (none if it could not be opened), keeping it if `keep`;
    /// when not, as no start window shows it, those waiting are dropped
    /// too. Gives the previews to start next.
    #[cfg(test)]
    pub(in crate::app) fn made(
        &mut self,
        asked: Key,
        of: Option<Key>,
        made: Made,
        keep: bool,
    ) -> Vec<(Key, Cancel)> {
        self.made_at(asked, of, made, keep, Instant::now())
    }

    fn made_at(
        &mut self,
        asked: Key,
        of: Option<Key>,
        made: Made,
        keep: bool,
        now: Instant,
    ) -> Vec<(Key, Cancel)> {
        self.running.remove(&asked);
        // Stopped as no longer wanted: not a try.
        if matches!(made, Made::Cancelled)
            && let Some(tries) = self.tries.get_mut(&asked)
        {
            *tries = tries.saturating_sub(1);
        }
        if !keep {
            self.waiting.clear();
            for cancel in self.running.values() {
                cancel.store(true, Ordering::Relaxed);
            }
            return Vec::new();
        }
        // Made from a file other than the one asked for, which changed in
        // the meantime: kept for that file, which the rows show once they
        // look again; the one asked for is tried again after a while.
        if let Some(of) = &of
            && *of != asked
            && !matches!(made, Made::Failed | Made::Cancelled)
        {
            self.failed.insert(asked.clone(), now);
        }
        let key = of.unwrap_or(asked);
        match made {
            Made::Picture(handle, hash) => {
                // Only a preview no larger than its slot is kept.
                let small = pixel_size(&handle)
                    .is_some_and(|(width, height)| width <= MOST_WIDE && height <= MOST_HIGH);
                self.keep(key, small.then_some(Picture { handle, hash }));
            }
            Made::Tile => self.keep(key, None),
            Made::Failed => {
                self.failed.insert(key, now);
            }
            Made::Cancelled => {}
        }
        self.start()
    }

    /// Keeps `preview` for `key`, letting the oldest go while there are
    /// more than [`KEPT`] or their pixels take more than [`KEPT_BYTES`].
    fn keep(&mut self, key: Key, preview: Option<Picture>) {
        self.failed.remove(&key);
        self.bytes += preview.as_ref().map_or(0, |v| pixel_bytes(&v.handle));
        match self.made.insert(key.clone(), preview) {
            Some(old) => self.bytes -= old.as_ref().map_or(0, |v| pixel_bytes(&v.handle)),
            None => self.order.push_back(key),
        }
        while self.order.len() > KEPT || self.bytes > KEPT_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(Some(old)) = self.made.remove(&oldest) {
                self.bytes -= pixel_bytes(&old.handle);
            }
        }
    }

    /// Counts a try for `key`, letting the oldest count go beyond
    /// [`COUNTED`].
    fn tried(&mut self, key: &Key) {
        match self.tries.get_mut(key) {
            Some(tries) => *tries = tries.saturating_add(1),
            None => {
                self.tries.insert(key.clone(), 1);
                self.counted.push_back(key.clone());
            }
        }
        while self.counted.len() > COUNTED {
            if let Some(oldest) = self.counted.pop_front() {
                self.tries.remove(&oldest);
            }
        }
    }

    fn start(&mut self) -> Vec<(Key, Cancel)> {
        let mut started = Vec::new();
        while self.running.len() < AT_ONCE {
            let Some(key) = self.waiting.pop_front() else {
                break;
            };
            let cancel: Cancel = Arc::new(AtomicBool::new(false));
            self.running.insert(key.clone(), Arc::clone(&cancel));
            self.tried(&key);
            started.push((key, cancel));
        }
        started
    }
}

/// The size in pixels of a preview's handle.
fn pixel_size(handle: &Handle) -> Option<(u32, u32)> {
    match handle {
        Handle::Rgba { width, height, .. } => Some((*width, *height)),
        _ => None,
    }
}

/// The bytes of pixels a preview's handle holds.
fn pixel_bytes(handle: &Handle) -> usize {
    match handle {
        Handle::Rgba { pixels, .. } => pixels.len(),
        _ => 0,
    }
}

/// Makes the preview for `key` with a helper process, from a thread of
/// its own; gives the key of the file it was made from and what it came
/// to.
pub(in crate::app) fn spawn(
    key: Key,
    cancel: Cancel,
) -> impl Future<Output = (Option<Key>, Made)> + Send + 'static {
    looked();
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let _ = std::thread::Builder::new()
        .name("prev-start-preview".into())
        .spawn(move || {
            #[cfg(all(target_os = "macos", not(test)))]
            let outcome = std::env::current_exe()
                .ok()
                .and_then(|program| {
                    preview_helper::certified_picture(&program, &key.path, key.identity, &cancel)
                        .ok()
                })
                .unwrap_or((Outcome::Failed, None));
            #[cfg(any(not(target_os = "macos"), test))]
            let outcome = (Outcome::Failed, None);
            let made = if cancel.load(Ordering::Relaxed) {
                Made::Cancelled
            } else {
                Made::from(outcome.0, outcome.1)
            };
            let made = (Some(key), made);
            let _ = sender.send(made);
        });
    async move { receiver.await.unwrap_or((None, Made::Failed)) }
}

/// The keys of the files now at `paths`, looked at in order: for a start
/// window's rows, off the update thread.
pub(in crate::app) fn recheck(
    paths: Vec<PathBuf>,
    cancel: Cancel,
) -> impl Future<Output = Vec<(PathBuf, Option<Key>)>> + Send + 'static {
    looked();
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    let _ = std::thread::Builder::new()
        .name("prev-start-recheck".into())
        .spawn(move || {
            #[cfg(all(target_os = "macos", not(test)))]
            let keys = {
                let ids = std::env::current_exe()
                    .ok()
                    .map(|program| preview_helper::inspect_paths(&program, &paths, &cancel))
                    .unwrap_or_else(|| vec![None; paths.len()]);
                paths
                    .into_iter()
                    .zip(ids)
                    .map(|(path, id)| {
                        let key = id
                            .filter(|id| worth_trying(&path, id.len))
                            .map(|identity| Key {
                                path: path.clone(),
                                identity,
                            });
                        (path, key)
                    })
                    .collect()
            };
            #[cfg(test)]
            let keys = paths
                .into_iter()
                .map(|path| {
                    let key = (!cancel.load(Ordering::Relaxed)
                        && preview_helper::refuse_downloads())
                    .then(|| Key::now(&path))
                    .flatten();
                    (path, key)
                })
                .collect();
            #[cfg(all(not(target_os = "macos"), not(test)))]
            let keys = {
                let _ = (paths, cancel);
                Vec::new()
            };
            let _ = sender.send(keys);
        });
    async move { receiver.await.unwrap_or_default() }
}

/// The preview of the file at `path` made in this process, without a
/// helper, as the helper makes it: for pictures of the start window.
#[cfg(test)]
pub(in crate::app) fn render_here(path: &Path) -> Made {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Made::Failed;
    };
    Made::from(
        preview_helper::render_from(path, &mut file, &extension(path)),
        None,
    )
}

#[cfg(test)]
mod tests;
