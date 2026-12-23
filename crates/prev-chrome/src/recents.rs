//! Recent files. Cove keeps the list itself; Windows is told of each file too,
//! for the list under Cove's taskbar icon.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use crate::recents_common::*;

thread_local! {
    static OPEN_ENABLED: Cell<bool> = const { Cell::new(true) };
    /// The files noted since prev started, newest first.
    static LIVE: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static MIRROR: RefCell<Option<prev_store::recents::Mirror>> = const { RefCell::new(None) };
}

pub fn set_open_enabled(enabled: bool) {
    OPEN_ENABLED.set(enabled);
}

pub fn open_enabled() -> bool {
    OPEN_ENABLED.get()
}

/// Adds `path` to the top of prev's recent files, unless it is a file of
/// the moment: in the temporary folder, or one prev wrote for a drag.
pub fn note(path: &Path) -> Option<Metadata> {
    let metadata = path.metadata().ok()?;
    note_probed_file(path, &metadata).then_some(metadata)
}

/// Only call after the originating reader accepted a completed move.
pub fn note_rename(previous: &Path, path: &Path) -> Option<Metadata> {
    let metadata = path.metadata().ok()?;
    if !note_native(path, &metadata, Some(previous)) {
        return None;
    }
    note_batch(vec![path.to_owned()], Some(previous.to_owned()));
    Some(metadata)
}

/// Set by `main()` as the real app starts; never by a test, so test runs
/// leave the reader's own list alone.
static DURABLE_STORE_ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable_durable_store() {
    DURABLE_STORE_ENABLED.store(true, Ordering::Release);
}

fn with_mirror<T>(apply: impl FnOnce(&mut prev_store::recents::Mirror) -> T) -> Option<T> {
    if cfg!(test) || !DURABLE_STORE_ENABLED.load(Ordering::Acquire) {
        return None;
    }
    MIRROR.with_borrow_mut(|slot| {
        Some(apply(slot.get_or_insert_with(|| {
            prev_store::recents::Mirror::new(prev_store::recents::Recents::new(
                prev_store::recents::Recents::default_path(),
            ))
        })))
    })
}

/// Whether the file belongs in the reader's Recents.
pub fn note_probed_file(path: &Path, metadata: &Metadata) -> bool {
    if !note_native(path, metadata, None) {
        return false;
    }
    note_batch(vec![path.to_owned()], None);
    true
}

pub fn drain() {
    MIRROR.with_borrow_mut(|slot| {
        if let Some(mirror) = slot {
            mirror.drain()
        }
    });
}

pub fn note_batch(paths: Vec<PathBuf>, previous: Option<PathBuf>) {
    if !paths.is_empty() {
        with_mirror(|mirror| mirror.note(paths, previous));
    }
}

/// Notes a file without writing the list, for a batch that reaches disk
/// together.
pub fn note_native(path: &Path, metadata: &Metadata, previous: Option<&Path>) -> bool {
    if !metadata.is_file() || is_disposable(path) {
        return false;
    }
    LIVE.with_borrow_mut(|live| {
        live.retain(|known| known != path && Some(known.as_path()) != previous);
        live.insert(0, path.to_owned());
        live.truncate(KEPT);
    });
    if DURABLE_STORE_ENABLED.load(Ordering::Acquire) {
        let path = path.to_owned();
        // Windows may look at the file, which can be on a slow server.
        crate::bg::start(move || prev_windows::shell::note_recent(&path));
    }
    true
}

pub fn remove(path: &Path) {
    if with_mirror(|mirror| mirror.remove(path.to_owned())).is_some() {
        let path = path.to_owned();
        crate::bg::start(move || prev_windows::shell::forget_recent(Some(&path)));
    }
    LIVE.with_borrow_mut(|live| live.retain(|known| known != path));
}

pub fn reveal(path: &Path) {
    let path = path.to_owned();
    crate::bg::start(move || {
        let _ = prev_windows::shell::reveal(&path);
    });
}

pub fn clear() {
    if with_mirror(|mirror| mirror.clear()).is_some() {
        crate::bg::start(|| prev_windows::shell::forget_recent(None));
    }
    LIVE.take();
}

pub fn clear_with_confirmation() -> bool {
    let question = prev_windows::dialog::Question {
        title: crate::fl!("app-start-clear-title"),
        body: crate::fl!("app-start-clear-body"),
        buttons: vec![
            crate::fl!("app-start-clear-confirm"),
            crate::fl!("common-cancel"),
        ],
        // Enter is Cancel's, so nothing is cleared out of habit.
        default: 1,
        cancels: true,
        warning: true,
        ..Default::default()
    };
    let answer = prev_windows::dialog::ask(prev_windows::window::in_use(), &question);
    let cleared = answer.is_some_and(|answer| answer.button == 0);
    if cleared {
        clear();
    }
    cleared
}

#[cfg(feature = "test-support")]
thread_local! {pub static RECENT_READS: Cell<usize> = const { Cell::new(0) };}

/// The recent files, newest first: those noted since prev started, then
/// those it kept before.
pub fn recent_paths() -> Vec<PathBuf> {
    #[cfg(feature = "test-support")]
    RECENT_READS.set(RECENT_READS.get() + 1);
    let live = LIVE.with_borrow(Clone::clone);
    match with_mirror(|mirror| mirror.list().to_vec()) {
        Some(kept) => prev_store::recents::Recents::merge_with_live(live, kept),
        None => live,
    }
}

/// The recent files still on disk, newest first, up to `wanted`, each with
/// what the look found about it, and whether there may be more.
pub fn recent_files(wanted: usize) -> (Vec<(PathBuf, Metadata)>, bool) {
    start_paths(recent_paths().into_iter(), wanted)
}

/// What the last look at each file found, and when.
///
/// A server that has gone can keep Windows waiting for half a minute, so each
/// drive and server is asked on one thread of its own, one file after
/// another, and no window waits for it.
#[derive(Default)]
struct Looks {
    found: HashMap<PathBuf, (bool, Instant)>,
    /// The drives being asked: the files still to come, and who hears once
    /// that drive has answered for all of them.
    asking: HashMap<OsString, (Vec<PathBuf>, Vec<Sender<()>>)>,
}

fn looks() -> MutexGuard<'static, Looks> {
    static LOOKS: LazyLock<Mutex<Looks>> = LazyLock::new(Mutex::default);
    LOOKS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn look_at(path: &Path, done: Option<&Sender<()>>) {
    let drive = path.iter().next().unwrap_or_default().to_owned();
    {
        let mut looks = looks();
        let asked = looks.asking.contains_key(&drive);
        let (paths, tell) = looks.asking.entry(drive.clone()).or_default();
        if !paths.iter().any(|known| known == path) {
            paths.push(path.to_owned());
        }
        tell.extend(done.cloned());
        if asked {
            return;
        }
    }
    crate::bg::start(move || {
        loop {
            let next = {
                let mut looks = looks();
                let next = looks.asking.get_mut(&drive).and_then(|(all, _)| all.pop());
                if next.is_none() {
                    looks.asking.remove(&drive);
                }
                next
            };
            let Some(path) = next else { return };
            let there = path.is_file();
            looks().found.insert(path, (there, Instant::now()));
        }
    });
}

/// Whether the last look found no file at `path`. Another look starts when
/// that was a while ago, for whoever asks next: a window being drawn asks this
/// of every file it lists.
pub(crate) fn gone(path: &Path) -> bool {
    const A_WHILE: Duration = Duration::from_secs(2);
    let found = looks().found.get(path).copied();
    if found.is_none_or(|(_, when)| when.elapsed() > A_WHILE) {
        look_at(path, None);
    }
    found.is_some_and(|(there, _)| !there)
}

/// What File > Open in New Window and Open in New Tab list now: up to
/// [`MENU_LIMIT`] files still there, each with what to call it. This PC's own
/// disks get a moment to answer. Of a stick or a server the menu says what was
/// known before.
pub fn menu_files() -> Vec<(PathBuf, String)> {
    const MOMENT: Duration = Duration::from_millis(40);
    let paths = recent_paths();
    let (done, all_done) = channel();
    for path in &paths {
        look_at(path, prev_windows::files::own_disk(path).then_some(&done));
    }
    drop(done);
    // Ends as soon as the last of those disks has answered.
    let _ = all_done.recv_timeout(MOMENT);
    let files = {
        let looks = looks();
        let there = |path: &PathBuf| looks.found.get(path).is_none_or(|(there, _)| *there);
        menu_entries(paths.into_iter().filter(there))
    };
    let titles = titles(&files);
    files.into_iter().zip(titles).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_went_leaves_the_menu_and_is_said_to_be_gone() {
        let folder = tempfile::tempdir().unwrap();
        let [kept, went] = ["Quiz 1.pdf", "Quiz 2.pdf"].map(|name| folder.path().join(name));
        std::fs::write(&kept, "").unwrap();
        LIVE.set(vec![went.clone(), kept.clone()]);
        // Nothing is called gone before it was looked at.
        assert!(!gone(&went));
        // A busy PC can take longer to answer than a menu waits.
        let soon = |so: &dyn Fn() -> bool| {
            (0..500).any(|_| {
                std::thread::sleep(Duration::from_millis(20));
                so()
            })
        };
        assert!(soon(
            &|| menu_files() == [(kept.clone(), "Quiz 1.pdf".to_owned())]
        ));
        assert!(gone(&went) && !gone(&kept));
        // A server that does not exist holds nobody up.
        let start = Instant::now();
        for _ in 0..100 {
            gone(Path::new(r"\\cove-has-no-such-server\share\Quiz.pdf"));
        }
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
