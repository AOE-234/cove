//! The recent files' rules, whatever system keeps the list: how many there
//! are, which files belong, and what a menu calls them. The system's part
//! is in `recents`.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub enum Event {
    OpenInNewTab(PathBuf),
    OpenInNewWindow(PathBuf),
    OpenExplorerInNewWindow,
    Cleared,
}

type Handler = Box<dyn Fn(Event) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// How many recent files prev keeps, for the start window's
/// full list.
pub const KEPT: usize = 50;

/// How many of the newest File > Open Recent lists, as many as the
/// system's own default.
pub const MENU_LIMIT: usize = 10;

/// Calls `handler` when a recent file is chosen or the list is cleared.
pub fn set_handler(handler: impl Fn(Event) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
}

/// The first `wanted` of `paths` that are files, up to [`KEPT`], with
/// their metadata, and whether the look stopped there with paths still
/// unchecked. Every path is looked at in order until enough are found,
/// however many before them are missing: the controller's list is bounded
/// by its own limit.
pub fn start_paths(
    paths: impl Iterator<Item = PathBuf>,
    wanted: usize,
) -> (Vec<(PathBuf, Metadata)>, bool) {
    let wanted = wanted.min(KEPT);
    let mut found = Vec::new();
    let mut paths = paths.peekable();
    while found.len() < wanted {
        let Some(path) = paths.next() else {
            return (found, false);
        };
        if let Ok(metadata) = std::fs::metadata(&path)
            && metadata.is_file()
        {
            found.push((path, metadata));
        }
    }
    let more = paths.peek().is_some();
    (found, more)
}

/// The newest [`MENU_LIMIT`] of `entries`, which come newest first, for
/// File > Open Recent.
pub(crate) fn menu_entries<T>(entries: impl Iterator<Item = T>) -> Vec<T> {
    entries.take(MENU_LIMIT).collect()
}

pub(crate) fn is_disposable(path: &Path) -> bool {
    [std::env::temp_dir(), crate::drag::drag_folder()]
        .into_iter()
        .any(|folder| path.starts_with(prev_store::paths::canonical(&folder)))
}

/// What the menu calls each file: its name, with as many of its folders as
/// tell it from others of the same name, nearest first.
pub(crate) fn titles(paths: &[PathBuf]) -> Vec<String> {
    use crate::ui::reading::open_menu::distinguishing_folder;
    paths
        .iter()
        .map(|path| {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            match distinguishing_folder(path, paths.iter().map(PathBuf::as_path)) {
                Some(folder) => format!("{file} — {folder}"),
                None => file.into_owned(),
            }
        })
        .collect()
}

/// Tells the app what was chosen.
pub fn emit(event: Event) {
    if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
        handler(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`start_paths`]' paths, without their metadata.
    fn paths_of(paths: impl Iterator<Item = PathBuf>, wanted: usize) -> (Vec<PathBuf>, bool) {
        let (found, more) = start_paths(paths, wanted);
        (found.into_iter().map(|(path, _)| path).collect(), more)
    }

    #[test]
    fn start_rows_skip_missing_files_and_folders_and_keep_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = (0..KEPT + 2)
            .map(|i| dir.path().join(format!("{i}.pdf")))
            .collect();
        for file in &files {
            std::fs::write(file, []).unwrap();
        }
        let entries = [dir.path().join("missing"), dir.path().to_owned()]
            .into_iter()
            .chain(files.iter().cloned());
        // Fifty, whatever the constant says.
        assert_eq!(KEPT, 50);
        assert_eq!(paths_of(entries, usize::MAX), (files[..50].to_vec(), true));
        assert_eq!(
            paths_of(files[..12].iter().cloned(), KEPT),
            (files[..12].to_vec(), false)
        );
    }

    /// Paths `paths` gives, counting each one taken.
    fn counted(
        paths: Vec<PathBuf>,
        taken: &std::cell::Cell<usize>,
    ) -> impl Iterator<Item = PathBuf> {
        paths
            .into_iter()
            .inspect(move |_| taken.set(taken.get() + 1))
    }

    #[test]
    fn a_read_of_the_list_stops_once_it_has_what_it_needs() {
        let dir = tempfile::tempdir().unwrap();
        let files: Vec<_> = (0..20)
            .map(|i| dir.path().join(format!("{i}.pdf")))
            .collect();
        for file in &files {
            std::fs::write(file, []).unwrap();
        }
        let taken = std::cell::Cell::new(0);
        assert_eq!(
            paths_of(counted(files.clone(), &taken), 6),
            (files[..6].to_vec(), true)
        );
        // Six checked, and one more seen, unchecked, to tell there are more.
        assert_eq!(taken.get(), 7);
        // Exactly as many as wanted, and no more: the list is whole.
        assert_eq!(
            paths_of(files[..6].iter().cloned(), 6),
            (files[..6].to_vec(), false)
        );
    }

    /// However many missing entries come first, a file after them is
    /// found: the whole list is looked at, in order.
    #[test]
    fn a_read_of_the_list_finds_a_file_after_any_number_of_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("present.pdf");
        std::fs::write(&present, []).unwrap();
        let gone = |count: usize| -> Vec<PathBuf> {
            (0..count)
                .map(|i| dir.path().join(format!("gone {i}.pdf")))
                .collect()
        };
        for missing in [60, 200, 250, 5_000] {
            let mut paths = gone(missing);
            paths.push(present.clone());
            let taken = std::cell::Cell::new(0);
            assert_eq!(
                paths_of(counted(paths, &taken), KEPT),
                (vec![present.clone()], false),
                "{missing}"
            );
            assert_eq!(taken.get(), missing + 1);
        }
        // For the compact view, the look still stops once it has found
        // what it needs.
        let mut paths = gone(250);
        paths.push(present.clone());
        paths.extend(gone(10));
        let taken = std::cell::Cell::new(0);
        assert_eq!(paths_of(counted(paths, &taken), 1), (vec![present], true));
        assert_eq!(taken.get(), 252);
    }

    #[test]
    fn the_menu_lists_the_newest_ten_of_the_kept_files() {
        let kept: Vec<usize> = (0..KEPT).collect();
        assert_eq!(menu_entries(kept.iter().copied()), kept[..10]);
        assert_eq!(menu_entries(kept[..3].iter().copied()), kept[..3]);
        assert_eq!(
            paths_of(std::iter::empty(), KEPT),
            (Vec::<PathBuf>::new(), false)
        );
    }

    fn titled(paths: &[&str]) -> Vec<String> {
        titles(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    #[test]
    fn names_alone_when_they_differ() {
        assert_eq!(
            titled(&[r"C:\a\one.pdf", r"C:\b\two.pdf"]),
            ["one.pdf", "two.pdf"]
        );
    }

    #[test]
    fn same_names_show_their_folders() {
        assert_eq!(
            titled(&[
                r"C:\a\Week 2\report.pdf",
                r"C:\a\Week 3\report.pdf",
                r"D:\x.png"
            ]),
            ["report.pdf — Week 2", "report.pdf — Week 3", "x.png"]
        );
    }

    #[test]
    fn same_folders_show_more_of_the_path() {
        assert_eq!(
            titled(&[
                r"\\files\ClientA\Scans\report.pdf",
                r"C:\ClientB\Scans\report.pdf"
            ]),
            [
                "report.pdf — Scans ‹ ClientA",
                "report.pdf — Scans ‹ ClientB"
            ]
        );
        assert_eq!(
            titled(&[r"C:\Scans\report.pdf", r"D:\Scans\report.pdf"]),
            ["report.pdf — Scans ‹ C:", "report.pdf — Scans ‹ D:"]
        );
        assert_eq!(
            titled(&[r"C:\report.pdf", r"\\files\Lab\report.pdf"]),
            ["report.pdf — C:", "report.pdf — Lab"]
        );
        assert_eq!(
            titled(&[r"\\one\Lab\report.pdf", r"\\two\Lab\report.pdf"]),
            ["report.pdf — Lab ‹ one", "report.pdf — Lab ‹ two"]
        );
    }
}
