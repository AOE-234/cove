//! Recent files on macOS, as Preview keeps them. Each file prev opens is
//! noted with the shared document controller, which keeps the list that
//! the Dock shows when prev's icon is right-clicked; choosing one there
//! reaches prev as Finder's opens do, through the application delegate.
//! File > Open Recent shows the newest of the same list. AppKit fills that
//! menu itself only in apps whose menus come from a nib, so here a
//! delegate fills it each time it opens.
//!
//! The controller keeps as many files as `NSRecentDocumentsLimit` says,
//! which it reads when it is first made: System Settings' "Recent
//! documents" when set there, ten otherwise. prev registers [`KEPT`] as
//! its own default before that, so the start window can list more; a
//! value set in System Settings still wins. Each read of the list cuts
//! the stored list to the limit in force, so every use goes through
//! [`controller`].

#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once};

use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSButton, NSDocumentController, NSEvent,
    NSEventMask, NSMenu, NSMenuDelegate, NSMenuItem, NSWorkspace,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSSize, NSString, NSURL, NSUserDefaults};

use crate::menu_macos::native::{file_menu, file_url, menu_item, show_image};

pub enum Event {
    OpenInNewTab(PathBuf),
    OpenInNewWindow(PathBuf),
    OpenFinderInNewWindow,
    Cleared,
}

type Handler = Box<dyn Fn(Event) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

thread_local! {
    // Set alongside the other native menu items. AppKit rebuilds the two
    // submenus on demand, after the regular menu state was applied.
    static OPEN_ENABLED: Cell<bool> = const { Cell::new(true) };
    /// Delegates for File > Open in New Window and File > Open in New Tab;
    /// each NSMenu holds its delegate weakly.
    static DELEGATES: RefCell<Vec<Retained<RecentMenu>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn set_open_enabled(enabled: bool) {
    OPEN_ENABLED.set(enabled);
}

/// How many recent files prev asks AppKit to keep, for the start window's
/// full list.
pub const KEPT: usize = 50;

/// How many of the newest File > Open Recent lists, as many as the
/// system's own default.
pub const MENU_LIMIT: usize = 10;

/// The shared document controller, made only after prev's limit for
/// recent files is registered.
fn controller(mtm: MainThreadMarker) -> Retained<NSDocumentController> {
    static LIMIT: Once = Once::new();
    LIMIT.call_once(register_limit);
    NSDocumentController::sharedDocumentController(mtm)
}

/// Registers [`KEPT`] as prev's `NSRecentDocumentsLimit`. Registered
/// defaults live in memory only and give way to any value set in a
/// defaults domain, such as the one System Settings writes.
fn register_limit() {
    let key = NSString::from_str("NSRecentDocumentsLimit");
    let limit = NSNumber::new_usize(KEPT);
    let value: &AnyObject = &limit;
    let defaults = NSDictionary::from_slices(&[&*key], &[value]);
    // SAFETY: the dictionary maps a string key to a property list number.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

/// Calls `handler` when a recent file is chosen or the list is cleared.
pub fn set_handler(handler: impl Fn(Event) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
}

/// Adds `path` to the top of prev's recent files, unless it is a file of
/// the moment: in the temporary folder, or one prev wrote for a drag.
/// Call it on the main thread, where iced runs.
pub fn note(path: &Path) -> Option<Metadata> {
    let metadata = path.metadata().ok()?;
    note_probed_file(path, &metadata).then_some(metadata)
}

/// Only call after the originating reader accepted a completed move.
pub fn note_rename(previous: &Path, path: &Path) -> Option<Metadata> {
    let metadata = path.metadata().ok()?;
    record(path, &metadata, Some(previous)).then_some(metadata)
}

/// Enabled by `main()` once the real Cove application is launching so the
/// durable `recents.toml` mirror is available during `Prev::boot`, before
/// `event_loop.run_app()` enters `NSApplication::run()` and flips
/// `isRunning()` to true (wish 178). Never enabled by unit or integration tests.
static DURABLE_STORE_ENABLED: AtomicBool = AtomicBool::new(false);

/// Allows the live Cove process to read and write its durable `recents.toml`
/// mirror starting at launch, before AppKit's run loop begins.
pub fn enable_durable_store() {
    DURABLE_STORE_ENABLED.store(true, Ordering::Release);
}

fn durable_store_active(app_running: bool, app_enabled: bool) -> bool {
    app_running || app_enabled
}

/// Persistent mirror of recent files inside Application Support so ad-hoc
/// re-signed macOS updates never wipe the user's Recents list. Disabled in
/// tests (where neither `enable_durable_store()` nor a live `NSApplication`
/// runloop is active) so test runs never touch the user's real Application
/// Support data.
fn store() -> Option<prev_store::recents::Recents> {
    if cfg!(test) {
        return None;
    }
    let mtm = MainThreadMarker::new()?;
    let running = objc2_app_kit::NSApplication::sharedApplication(mtm).isRunning();
    let enabled = DURABLE_STORE_ENABLED.load(Ordering::Acquire);
    if !durable_store_active(running, enabled) {
        return None;
    }
    Some(prev_store::recents::Recents::new(
        prev_store::recents::Recents::default_path(),
    ))
}

/// Whether the file belongs in the reader's Recents. Use the same decision
/// for the Mac menu and the durable list when running on the app thread.
pub fn note_probed_file(path: &Path, metadata: &Metadata) -> bool {
    record(path, metadata, None)
}

fn record(path: &Path, metadata: &Metadata, previous: Option<&Path>) -> bool {
    if !metadata.is_file() || is_disposable(path) {
        return false;
    }
    if let Some(mtm) = MainThreadMarker::new() {
        if let Some(store) = store() {
            let _ = store.note_replacing(path, previous);
        }
        if let Some(old) = previous {
            remove_native(mtm, old);
        }
        if let Some(url) = file_url(path) {
            controller(mtm).noteNewRecentDocumentURL(&url);
        }
    }
    true
}

fn kept_oldest_first<T>(
    urls: impl DoubleEndedIterator<Item = (PathBuf, T)>,
    removed: &Path,
) -> Vec<T> {
    urls.rev()
        .filter_map(|(path, url)| (path != removed).then_some(url))
        .collect()
}

pub fn remove(path: &Path) {
    if let Some(store) = store() {
        let _ = store.remove(path);
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    remove_native(mtm, path);
}

fn remove_native(mtm: MainThreadMarker, path: &Path) {
    let controller = controller(mtm);
    let urls = controller.recentDocumentURLs();
    let keep = kept_oldest_first(
        urls.to_vec().into_iter().map(|url| (url_path(&url), url)),
        path,
    );
    // The file coordinator usually updated the Mac list already.
    if keep.len() == urls.len() {
        return;
    }
    // Re-note the original URLs, including entries on unavailable volumes.
    unsafe { controller.clearRecentDocuments(None) };
    for url in keep {
        controller.noteNewRecentDocumentURL(&url);
    }
}

pub fn reveal(path: &Path) {
    if let Some(url) = file_url(path) {
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }
}

fn clear(mtm: MainThreadMarker) {
    if let Some(store) = store() {
        let _ = store.clear();
    }
    // The sender is optional for this action.
    unsafe { controller(mtm).clearRecentDocuments(None) };
}

pub fn clear_with_confirmation() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let (alert, cancel) = clear_question(mtm);
    let _escape = EscapeCancels::new(&cancel);
    if alert.runModal() != NSAlertFirstButtonReturn {
        return false;
    }
    clear(mtm);
    true
}

/// The Escape key's code.
const ESCAPE: u16 = 53;

/// While it lives, Escape presses `cancel`. A warning's Cancel button
/// holds Return as its key, as the default button, and a button holds one
/// key, so Escape is watched for here (wish 176).
pub struct EscapeCancels(Option<Retained<AnyObject>>);

impl EscapeCancels {
    /// Use only while an app-modal warning is up: every Escape the app
    /// is given then belongs to it.
    pub fn new(cancel: &NSButton) -> Self {
        let cancel: Retained<NSButton> = cancel.into();
        let escape = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit hands the monitor a live event on the main thread.
            if unsafe { event.as_ref() }.keyCode() == ESCAPE {
                // SAFETY: a click on the warning's own Cancel button, with
                // no sender, on the main thread.
                unsafe { cancel.performClick(None) };
                return std::ptr::null_mut();
            }
            event.as_ptr()
        });
        // SAFETY: the block returns the event it was given or null, as
        // AppKit requires; the monitor is removed on drop.
        Self(unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &escape)
        })
    }
}

impl Drop for EscapeCancels {
    fn drop(&mut self) {
        if let Some(watching) = self.0.take() {
            // SAFETY: the object is the monitor AppKit gave in `new`.
            unsafe { NSEvent::removeMonitor(&watching) };
        }
    }
}

/// The Clear Recents warning, not yet shown, and its Cancel button.
pub fn clear_question(mtm: MainThreadMarker) -> (Retained<NSAlert>, Retained<NSButton>) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&crate::fl!("app-start-clear-title")));
    alert.setInformativeText(&NSString::from_str(&crate::fl!("app-start-clear-body")));
    let accept =
        alert.addButtonWithTitle(&NSString::from_str(&crate::fl!("app-start-clear-confirm")));
    accept.setHasDestructiveAction(true);
    accept.setKeyEquivalent(&NSString::from_str(""));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(&crate::fl!("common-cancel")));
    cancel.setKeyEquivalent(&NSString::from_str("\r"));
    // Return is Cancel's key, as the default button, so nothing is
    // cleared by pressing Return out of habit. With Return set, AppKit no
    // longer gives Cancel Escape too; [`EscapeCancels`] does that.
    alert.window().setDefaultButtonCell(
        cancel
            .cell()
            .and_then(|cell| cell.downcast().ok())
            .as_deref(),
    );
    (alert, cancel)
}

#[derive(Clone, Copy)]
pub enum StartMenu {
    Open,
    Reveal,
    Remove,
    /// Move to Trash, for the files picked or the one clicked (wish 173).
    Trash,
}

const CONTEXT_PREFIX: &str = "prev-start-context-";

thread_local! {
    static PICKED: Cell<Option<StartMenu>> = const { Cell::new(None) };
}

pub(crate) fn handle_context_event(id: &str) -> bool {
    let pick = match id.strip_prefix(CONTEXT_PREFIX) {
        Some("open") => StartMenu::Open,
        Some("reveal") => StartMenu::Reveal,
        Some("remove") => StartMenu::Remove,
        Some("trash") => StartMenu::Trash,
        _ => return false,
    };
    PICKED.set(Some(pick));
    true
}

pub fn context_menu(surface: usize) -> Option<StartMenu> {
    let view = NSApplication::sharedApplication(MainThreadMarker::new()?)
        .keyWindow()?
        .contentView()?;
    if Retained::as_ptr(&view) as usize != surface {
        return None;
    }
    let menu = Menu::new();
    for (name, label) in [
        ("open", crate::fl!("app-start-menu-open")),
        ("reveal", crate::fl!("app-start-menu-reveal")),
        ("remove", crate::fl!("app-start-menu-remove")),
        ("trash", "Move to Trash".to_owned()),
    ] {
        if matches!(name, "remove" | "trash") {
            menu.append(&PredefinedMenuItem::separator()).ok()?;
        }
        menu.append(&MenuItem::with_id(
            format!("{CONTEXT_PREFIX}{name}"),
            label.replace('&', "&&"),
            true,
            None,
        ))
        .ok()?;
    }
    PICKED.set(None);
    // This retained view belongs to the key window on the main thread.
    unsafe { menu.show_context_menu_for_nsview(Retained::as_ptr(&view).cast(), None) };
    PICKED.take()
}

/// The recent files, newest first, combining AppKit's live list with Cove's
/// persistent Application Support mirror so ad-hoc re-signed updates never wipe
/// Recents. When entries are restored from disk, they are quietly re-noted into
/// AppKit so the Dock menu and File > Open Recent populate immediately too.
pub fn recent_paths() -> Vec<PathBuf> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let ctrl = controller(mtm);
    let live: Vec<PathBuf> = ctrl
        .recentDocumentURLs()
        .iter()
        .map(|url| url_path(&url))
        .collect();
    let Some(store) = store() else {
        return live;
    };
    let persisted = store.list();
    let had_live_only = live
        .iter()
        .any(|p| !is_disposable(p) && p.is_file() && !persisted.contains(p));
    let (merged, restored) = prev_store::recents::Recents::merge_with_live(live, persisted);
    // Backfill pre-upgrade AppKit live entries into recents.toml on first launch
    // so the very next re-signed update preserves them too.
    if had_live_only {
        for path in merged.iter().rev() {
            if !is_disposable(path) && path.is_file() {
                let _ = store.note(path);
            }
        }
    }
    if !restored.is_empty() {
        static RESEEDED: Once = Once::new();
        RESEEDED.call_once(|| {
            // Re-note oldest first so newest stays at the top of AppKit's list.
            for path in merged.iter().rev() {
                if path.is_file()
                    && let Some(url) = file_url(path)
                {
                    ctrl.noteNewRecentDocumentURL(&url);
                }
            }
        });
    }
    merged
}

/// Computes the existing files to show in `File > Open Recent`, newest first,
/// skipping moved or deleted files cleanly while keeping surviving entries.
pub fn open_recent_menu_paths(live: Vec<PathBuf>, persisted: Vec<PathBuf>) -> Vec<PathBuf> {
    let (merged, _) = prev_store::recents::Recents::merge_with_live(live, persisted);
    menu_entries(merged.into_iter().filter(|path| path.is_file()))
}

/// The recent files still on disk, newest first, combining AppKit and Cove's
/// durable store, each with what the look found about it: up to `wanted` of
/// them, and whether there may be more.
pub fn recent_files(wanted: usize) -> (Vec<(PathBuf, Metadata)>, bool) {
    start_paths(recent_paths().into_iter(), wanted)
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
fn menu_entries<T>(entries: impl Iterator<Item = T>) -> Vec<T> {
    entries.take(MENU_LIMIT).collect()
}

fn is_disposable(path: &Path) -> bool {
    [std::env::temp_dir(), crate::drag::drag_folder()]
        .into_iter()
        .any(|folder| path.starts_with(std::fs::canonicalize(&folder).unwrap_or(folder)))
}

/// The path of the file `url` names, from its bytes.
fn url_path(url: &NSURL) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a file URL's path, NUL-terminated, valid while `url` lives.
    let bytes = unsafe { std::ffi::CStr::from_ptr(url.fileSystemRepresentation().as_ptr()) };
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes.to_bytes()))
}

/// What the menu calls each file: its name, with as many of its folders
/// as tell it from others of the same name, nearest first, as Preview's
/// menu does.
fn titles(paths: &[PathBuf]) -> Vec<String> {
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

struct RecentMenuIvars {
    new_window: bool,
    open_finder_label: String,
    clear_label: String,
    preserved_item: Option<Retained<NSMenuItem>>,
}

define_class!(
    /// Fills File > Open in New Window and File > Open in New Tab hover submenus
    /// with recent files plus Open from Finder… as each submenu opens.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PrevRecentMenu"]
    #[ivars = RecentMenuIvars]
    struct RecentMenu;

    unsafe impl NSObjectProtocol for RecentMenu {}

    unsafe impl NSMenuDelegate for RecentMenu {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill(menu);
        }
    }

    impl RecentMenu {
        #[unsafe(method(openRecent:))]
        fn open_recent(&self, item: &NSMenuItem) {
            let Some(object) = item.representedObject() else {
                return;
            };
            let Ok(url) = object.downcast::<NSURL>() else {
                return;
            };
            let path = url_path(&url);
            let event = if self.ivars().new_window {
                Event::OpenInNewWindow(path)
            } else {
                Event::OpenInNewTab(path)
            };
            if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
                handler(event);
            }
        }

        #[unsafe(method(openFinderInNewWindow:))]
        fn open_finder_in_new_window(&self, _item: &NSMenuItem) {
            if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
                handler(Event::OpenFinderInNewWindow);
            }
        }

        #[unsafe(method(clearRecent:))]
        fn clear_recent(&self, _item: &NSMenuItem) {
            clear(self.mtm());
            if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
                handler(Event::Cleared);
            }
        }
    }
);

impl RecentMenu {
    /// Lists the newest [`MENU_LIMIT`] recent files (with file icons and folder
    /// disambiguation), followed by Open from Finder… (plus New Empty Window ⌘N
    /// in the New Window submenu) and Clear Menu.
    fn fill(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let enabled = OPEN_ENABLED.get();
        let merged = recent_paths();
        let paths: Vec<(Retained<NSURL>, PathBuf)> = menu_entries(
            merged
                .into_iter()
                .filter(|path| path.is_file())
                .filter_map(|path| file_url(&path).map(|url| (url, path))),
        );
        let titles = titles(
            &paths
                .iter()
                .map(|(_, path)| path.clone())
                .collect::<Vec<_>>(),
        );
        let workspace = NSWorkspace::sharedWorkspace();
        for ((url, _), title) in paths.iter().zip(&titles) {
            let item = menu_item(mtm, title, Some(sel!(openRecent:)));
            item.setEnabled(enabled);
            unsafe { item.setTarget(Some(self)) };
            unsafe { item.setRepresentedObject(Some(url)) };
            let Some(name) = url.path() else {
                continue;
            };
            let icon = workspace.iconForFile(&name);
            icon.setSize(NSSize::new(16.0, 16.0));
            item.setImage(Some(&icon));
            show_image(&item);
            menu.addItem(&item);
        }
        if !paths.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        if self.ivars().new_window {
            let finder = menu_item(
                mtm,
                &self.ivars().open_finder_label,
                Some(sel!(openFinderInNewWindow:)),
            );
            finder.setEnabled(enabled);
            unsafe { finder.setTarget(Some(self)) };
            menu.addItem(&finder);
        }
        if let Some(preserved) = &self.ivars().preserved_item {
            menu.addItem(preserved);
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let has_recents = !paths.is_empty();
        let action = has_recents.then_some(sel!(clearRecent:));
        let clear = menu_item(mtm, &self.ivars().clear_label, action);
        if action.is_some() {
            unsafe { clear.setTarget(Some(self)) };
        }
        // muda disables autoenablesItems on submenus, so explicitly disable
        // Clear Menu whenever the displayed recents list is empty.
        clear.setEnabled(has_recents);
        menu.addItem(&clear);
    }
}

/// Attaches live Recents + Open from Finder… delegates to File > Open in New Window
/// and File > Open in New Tab, replacing the redundant standalone Open Recent menu.
pub fn install_open_submenus(
    new_window_title: &str,
    new_tab_title: &str,
    open_finder: &str,
    clear: &str,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(file) = file_menu(mtm) else {
        return;
    };
    let mut installed = Vec::with_capacity(2);
    for (title, new_window) in [(new_window_title, true), (new_tab_title, false)] {
        let Some(submenu) = file
            .itemWithTitle(&NSString::from_str(title))
            .and_then(|item| item.submenu())
        else {
            continue;
        };
        let preserved_item = (submenu.numberOfItems() > 0)
            .then(|| submenu.itemAtIndex(0))
            .flatten();
        let delegate: Retained<RecentMenu> = {
            let this = RecentMenu::alloc(mtm).set_ivars(RecentMenuIvars {
                new_window,
                open_finder_label: open_finder.to_owned(),
                clear_label: clear.to_owned(),
                preserved_item,
            });
            unsafe { msg_send![super(this), init] }
        };
        submenu.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        delegate.fill(&submenu);
        installed.push(delegate);
    }
    DELEGATES.with(|slot| *slot.borrow_mut() = installed);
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
            titled(&["/a/one.pdf", "/b/two.pdf"]),
            ["one.pdf", "two.pdf"]
        );
    }

    #[test]
    fn same_names_show_their_folders() {
        assert_eq!(
            titled(&["/a/Week 2/report.pdf", "/a/Week 3/report.pdf", "/c/x.png"]),
            ["report.pdf — Week 2", "report.pdf — Week 3", "x.png"]
        );
    }

    #[test]
    fn same_folders_show_more_of_the_path() {
        assert_eq!(
            titled(&["/ClientA/Scans/report.pdf", "/ClientB/Scans/report.pdf"]),
            [
                "report.pdf — Scans ‹ ClientA",
                "report.pdf — Scans ‹ ClientB"
            ]
        );
    }
}

#[cfg(test)]
#[test]
fn removing_a_recent_keeps_the_other_urls_in_oldest_first_order() {
    let paths = [
        "/new.pdf",
        "/chosen.pdf",
        "/Volumes/Unplugged/old.pdf",
        "/oldest.pdf",
    ];
    let urls = paths.into_iter().map(|path| (PathBuf::from(path), path));
    assert_eq!(
        kept_oldest_first(urls, Path::new("/chosen.pdf")),
        [paths[3], paths[2], paths[0]]
    );
}

/// Wish 178: during `Prev::boot`, `NSApplication::isRunning()` is still false
/// until `event_loop.run_app()` starts. Once `main()` enables the durable
/// store, the first launch load must read `recents.toml` immediately rather
/// than waiting for a later window focus or resize, while tests with neither
/// flag stay isolated from Application Support.
#[cfg(test)]
#[test]
fn durable_recents_load_during_boot_before_app_runloop_starts() {
    assert!(!durable_store_active(false, false));
    assert!(durable_store_active(false, true));
    assert!(durable_store_active(true, false));

    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = (0..8)
        .map(|i| {
            let p = dir.path().join(format!("Student {i}.pdf"));
            std::fs::write(&p, b"%PDF-1.4\n").unwrap();
            p
        })
        .collect();
    let recents = prev_store::recents::Recents::new(Some(dir.path().join("recents.toml")));
    for file in files.iter().rev() {
        recents.note(file).unwrap();
    }
    // Simulate AppKit holding only 6 of the 8 entries while recents.toml holds all 8.
    let live = files[..6].to_vec();
    let (merged, restored) = prev_store::recents::Recents::merge_with_live(live, recents.list());
    assert_eq!(merged, files);
    assert_eq!(restored, files[6..]);
}
