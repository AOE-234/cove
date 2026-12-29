//! Start keeps at most 50 small pictures and gives the visible rows, a few at
//! a time, to workers. Every completion picks the next row from the current view.
use std::collections::{HashSet, VecDeque};
use std::fs::Metadata;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use iced::widget::image::Handle;
use prev::filetype;

pub mod quicklook;
pub mod render;
pub use render::thumbnail;

pub const MOST_WIDE: u32 = 344;
pub const MOST_HIGH: u32 = 244;
pub const KEPT: usize = 50;
/// Pictures made at once, so that one slow file does not hold up the rest.
pub const WORKERS: usize = 3;
const MOST_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
pub const MOST_SVG_BYTES: u64 = 16 * 1024 * 1024;
pub const RECHECK: Duration = Duration::from_secs(2);
pub type Cancel = Arc<AtomicBool>;

#[cfg(headless)]
thread_local! {
    pub static LOOKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub path: PathBuf,
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub revision: (u64, u64, i64, i64),
}

impl Key {
    /// Only use metadata the listing already obtained off the UI thread.
    pub fn of(path: &Path, metadata: &Metadata) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        {
            use std::os::darwin::fs::MetadataExt;
            // Never request a download for a cloud-only file (SF_DATALESS).
            if metadata.st_flags() & 0x4000_0000 != 0 {
                return None;
            }
        }
        (metadata.is_file() && metadata.len() > 0 && worth_trying(path, metadata.len())).then(
            || Self {
                path: path.to_owned(),
                len: metadata.len(),
                modified: metadata.modified().ok(),
                revision: (
                    metadata.dev(),
                    metadata.ino(),
                    metadata.ctime(),
                    metadata.ctime_nsec(),
                ),
            },
        )
    }

    pub fn now(path: &Path) -> Option<Self> {
        Self::of(path, &path.symlink_metadata().ok()?)
    }

    #[cfg(headless)]
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            len: 0,
            modified: None,
            revision: (0, 0, 0, 0),
        }
    }
}

pub fn worth_trying(path: &Path, len: u64) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => true,
        "svg" | "svgz" => len <= MOST_SVG_BYTES,
        ext if filetype::MARKDOWN_EXTENSIONS.contains(&ext) => len <= render::MOST_TEXT_BYTES,
        ext => filetype::EXTENSIONS.contains(&ext) && len <= MOST_IMAGE_BYTES,
    }
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub handle: Handle,
    pub pages: u32,
}

#[derive(Debug)]
pub struct Entry {
    key: Key,
    picture: Option<Picture>,
    attempts: u8,
    pub at: Instant,
}

#[derive(Debug, Default)]
pub struct Previews {
    pub entries: VecDeque<Entry>,
    visible: Vec<Key>,
    running: Vec<(Key, Cancel)>,
}

impl prev::memory_budget::Cache for Previews {
    fn inventory(&self, pictures: &mut prev::memory_budget::Inventory, _: bool) {
        for (rank, entry) in self.entries.iter().enumerate() {
            if let Some(pic) = &entry.picture {
                if self.visible.contains(&entry.key) {
                    pictures.keep(&pic.handle);
                } else {
                    pictures.add(
                        &pic.handle,
                        prev::memory_budget::Priority::Preview,
                        rank as u64,
                    );
                }
            }
        }
    }

    fn release(&mut self, victims: &HashSet<iced::advanced::image::Id>) {
        self.entries.retain(|entry| {
            entry
                .picture
                .as_ref()
                .is_none_or(|p| !victims.contains(&p.handle.id()))
        });
    }
}

impl Previews {
    pub fn get(&self, key: &Key) -> Option<&Picture> {
        self.entries
            .iter()
            .find(|e| e.key == *key)?
            .picture
            .as_ref()
    }

    /// A worker must compare the revision again before displaying this.
    pub(in crate::app) fn candidate(&self, path: &Path) -> Option<(Key, Picture)> {
        let entry = self.entries.iter().rev().find(|e| e.key.path == path)?;
        Some((entry.key.clone(), entry.picture.clone()?))
    }

    pub fn switch_off(&mut self) {
        self.entries.clear();
        let _ = self.want([]);
    }

    pub(in crate::app) fn forget(&mut self, path: &Path) {
        self.entries.retain(|e| e.key.path != path);
        for (key, stop) in &self.running {
            if key.path == path {
                stop.store(true, Ordering::Relaxed);
            }
        }
    }

    /// The rows in view now, and the first picture to make for them.
    pub fn want(&mut self, wanted: impl IntoIterator<Item = Key>) -> Option<(Key, Cancel)> {
        self.visible.clear();
        for key in wanted {
            if !self.visible.contains(&key) {
                self.visible.push(key);
                if self.visible.len() == KEPT {
                    break;
                }
            }
        }
        for (key, stop) in &self.running {
            if !self.visible.contains(key) {
                stop.store(true, Ordering::Relaxed);
            }
        }
        self.next()
    }

    /// One more picture to make, while there is a worker for it.
    #[allow(
        clippy::should_implement_trait,
        reason = "Gives out waiting work; not something to loop over"
    )]
    pub fn next(&mut self) -> Option<(Key, Cancel)> {
        // Even a cancelled worker owns its slot until it returns.
        if self.running.len() >= WORKERS {
            return None;
        }
        let key = self.visible.iter().find(|key| {
            !self.running.iter().any(|(running, _)| running == *key)
                && self
                    .entries
                    .iter()
                    .find(|e| e.key == **key)
                    .is_none_or(|e| {
                        e.picture.is_none()
                            && e.attempts < 3
                            && e.at.elapsed() >= Duration::from_secs(30)
                    })
        })?;
        let job = (key.clone(), Cancel::default());
        self.running.push(job.clone());
        Some(job)
    }

    pub fn finish(&mut self, key: Key, job: &Cancel, picture: Option<Picture>) {
        let ended = |(k, current): &(Key, Cancel)| k == &key && Arc::ptr_eq(current, job);
        if let Some(at) = self.running.iter().position(ended) {
            self.running.remove(at);
            if !job.load(Ordering::Relaxed) && self.visible.contains(&key) {
                self.insert(key, picture);
            }
        }
    }

    pub fn insert(&mut self, key: Key, picture: Option<Picture>) {
        let picture = picture.filter(|p| {
            matches!(&p.handle, Handle::Rgba { width, height, pixels, .. }
                if (1..=MOST_WIDE).contains(width) && (1..=MOST_HIGH).contains(height)
                    && pixels.len() == (width * height * 4) as usize)
        });
        if let Some(Picture {
            handle: Handle::Rgba { pixels, .. },
            ..
        }) = &picture
        {
            prev::memory_budget::incoming(pixels.len());
        }
        let old = self
            .entries
            .iter()
            .position(|e| e.key == key)
            .and_then(|i| self.entries.remove(i));
        let attempts = old.map_or(1, |e| e.attempts.saturating_add(1));
        if self.entries.len() == KEPT {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry {
            key,
            picture,
            attempts,
            at: Instant::now(),
        });
    }

    #[cfg(headless)]
    pub fn running(&self) -> Vec<(Key, bool)> {
        self.running
            .iter()
            .map(|(key, stop)| (key.clone(), stop.load(Ordering::Relaxed)))
            .collect()
    }

    #[cfg(headless)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.running.is_empty()
    }
}

fn worker<T: Default + Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = T> + Send {
    #[cfg(headless)]
    LOOKS.with(|looks| looks.set(looks.get() + 1));
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let _ = std::thread::Builder::new()
        .name("prev-start-preview".into())
        .stack_size(prev_pdf::worker::WORKER_STACK)
        .spawn(move || {
            let _ = tx.send(work());
        });
    async move { rx.await.unwrap_or_default() }
}

pub(in crate::app) fn spawn(
    key: Key,
    stop: Cancel,
) -> impl Future<Output = Option<Picture>> + Send {
    worker(move || {
        if stop.load(Ordering::Relaxed) || Key::now(&key.path).as_ref() != Some(&key) {
            return None;
        }
        #[cfg(not(headless))]
        let native = quicklook::request(&key.path, &stop);
        #[cfg(headless)]
        let native = None;
        let picture = native.or_else(|| {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            thumbnail(&key.path)
        })?;
        (Key::now(&key.path).as_ref() == Some(&key)).then_some(picture)
    })
}

pub fn recheck(
    paths: Vec<PathBuf>,
    stop: Cancel,
) -> impl Future<Output = Vec<(PathBuf, Option<Key>)>> + Send {
    worker(move || {
        paths
            .into_iter()
            .take_while(|_| !stop.load(Ordering::Relaxed))
            .map(|path| {
                let key = Key::now(&path);
                (path, key)
            })
            .collect()
    })
}

#[test]
#[allow(unsafe_code, reason = "Asks macOS how large a thread's stack is")]
fn a_preview_has_as_much_stack_as_an_open_document() {
    // SAFETY: asks macOS about the thread that runs it.
    let stack = || unsafe { libc::pthread_get_stacksize_np(libc::pthread_self()) };
    let preview = iced::futures::executor::block_on(worker(stack));
    assert!(preview >= 16 << 20, "{preview}");
    let folder = iced::futures::executor::block_on(prev::bg::spawn(stack)).unwrap();
    assert!(folder >= 16 << 20, "{folder}");
}
