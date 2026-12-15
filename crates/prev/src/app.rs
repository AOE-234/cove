//! The iced application: one window per document, plus start and settings
//! windows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use iced::keyboard::{self, Key, Modifiers};
use iced::widget::{container, space, stack, text, toggler};
use iced::window::{self, settings::PlatformSpecific};
use iced::{Center, Color, Element, Event, Fill, Size, Subscription, Task, Theme, event};
use prev::default_app;
use prev::dnd::DragEvent;
use prev::filetype::{self, FileKind};
use prev::image::window::{self as image_window, ImageWindow, Source};
use prev::markdown::{self, MarkdownWindow};
use prev::pdf::window::{self as pdf_window, Effect, PdfWindow};
use prev::saving::SaveState;
use prev::shortcuts::{self, Action};
use prev::ui::button::{self, Kind as ButtonKind};
use prev::ui::component::Backdrop;
use prev::ui::dir::row;
use prev::ui::reading::controls::Control as ReadingControl;
use prev::ui::{Icon, Type, component, icon, style};
use prev::{column, row};
use prev::{dialog, omarchy, portal, ui};
use prev_store::settings::{self, Appearance, SYSTEM_LANGUAGE, Settings};
use raw_window_handle::RawWindowHandle;

use crate::External;

/// Give test documents the same spelling as paths returned by the open
/// worker, even when TMPDIR runs through /var or another directory link.
#[cfg(test)]
fn test_folder() -> tempfile::TempDir {
    test_folder_in(&std::env::temp_dir())
}

#[cfg(test)]
fn test_folder_in(parent: &Path) -> tempfile::TempDir {
    tempfile::tempdir_in(prev_store::paths::canonical(parent)).unwrap()
}

#[cfg(all(test, unix))]
#[test]
fn temporary_document_paths_match_the_open_worker_under_a_link() {
    let parent = test_folder();
    let link = parent.path().join("linked");
    let real = parent.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let dir = test_folder_in(&link);
    let file = dir.path().join("example.md");
    std::fs::write(&file, "Feedback").unwrap();
    assert_eq!(file, std::fs::canonicalize(&file).unwrap());
    assert!(file.starts_with(real) && !file.starts_with(link));
}

mod agents;
pub(crate) mod assistant;
#[cfg(all(test, target_os = "macos"))]
mod corpus_tests;
mod combine_ui;
#[cfg(all(test, target_os = "macos"))]
mod place_tests;
#[cfg(all(test, target_os = "macos"))]
mod premium_c_tests;
#[cfg(all(test, target_os = "macos"))]
mod property_tests;
#[cfg(target_os = "macos")]
mod preview_open;
mod previews_switch;
#[cfg(target_os = "macos")]
mod reading_assistant;
mod reading_places;
mod session;
#[cfg(all(test, unix))]
mod session_tests;
#[cfg(all(test, target_os = "macos"))]
mod rename_tests;
#[cfg(all(test, target_os = "macos"))]
mod svg_export_tests;
#[cfg(all(test, unix))]
mod save_tests;
#[cfg(all(test, unix))]
mod form_fields_tests;
#[cfg(all(test, target_os = "macos"))]
mod real_folder_tests;
mod settings_view;
mod shortcut_editor;
#[cfg(target_os = "macos")]
mod share_reorder;
#[path = "ui/tab_keep.rs"]
mod tab_keep;
mod tab_move;
#[cfg(target_os = "macos")]
mod paired;
mod window_drop;
mod window_motion;
mod drag_preview;
mod tab_open;
#[path = "ui/tabs.rs"]
mod tabs;
use tab_open::OpenFrom;
mod start;
mod tools;
#[cfg(target_os = "macos")]
mod trash;

// Iced's render-result filter runs before update, without access to Prev.
// Only a document drawn in a live window can scope a paced redraw.
#[cfg(target_os = "macos")]
thread_local! {
    static PACED_DOCS: std::cell::RefCell<BTreeMap<window::Id, (DocId, Option<DocId>)>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(target_os = "macos")]
fn remember_paced_doc(id: window::Id, doc: DocId, peer: Option<DocId>) {
    PACED_DOCS.with_borrow_mut(|docs| docs.insert(id, (doc, peer)));
}

#[cfg(target_os = "macos")]
fn forget_paced_window(id: window::Id) {
    PACED_DOCS.with_borrow_mut(|docs| docs.remove(&id));
}

#[cfg(target_os = "macos")]
pub(crate) fn paced_window(doc: DocId) -> Option<window::Id> {
    PACED_DOCS.with_borrow(|docs| {
        docs.iter()
            .find_map(|(&id, &(active, peer))| (active == doc || peer == Some(doc)).then_some(id))
    })
}

/// The app id desktops match windows and launchers by: prev.run
/// reversed. Inside the Flatpak it is the Flatpak's own, which takes three
/// parts and names the desktop entry the Flatpak exports.
#[cfg(target_os = "linux")]
fn app_id() -> String {
    match std::env::var("FLATPAK_ID") {
        Ok(id) if !id.is_empty() => id,
        _ if prev_store::paths::PRODUCTION => "run.prev".to_owned(),
        _ => "run.prev.Devel".to_owned(),
    }
}

/// Whether `key` is ⌘⌫ (or ⌘ Delete) or ⌘A: the Start list's own keys
/// (wish 173).
#[cfg(target_os = "macos")]
fn start_list_key(key: &Key, modifiers: Modifiers) -> bool {
    modifiers.command()
        && !modifiers.shift()
        && !modifiers.alt()
        && !modifiers.control()
        && match key.as_ref() {
            Key::Named(keyboard::key::Named::Backspace | keyboard::key::Named::Delete) => true,
            Key::Character(character) => character.eq_ignore_ascii_case("a"),
            _ => false,
        }
}

#[cfg(not(target_os = "macos"))]
fn start_list_key(_key: &Key, _modifiers: Modifiers) -> bool {
    false
}

fn pdf_file_identity(stamp: prev_pdf::worker::FileStamp) -> prev_store::atomic::FileIdentity {
    prev_store::atomic::FileIdentity {
        len: stamp.len,
        #[cfg(unix)]
        dev: stamp.dev,
        #[cfg(unix)]
        ino: stamp.ino,
        #[cfg(unix)]
        mtime_sec: stamp.mtime_sec,
        #[cfg(unix)]
        mtime_nsec: stamp.mtime_nsec,
        #[cfg(not(unix))]
        modified: stamp.modified,
    }
}

/// The tab in `windows` showing the file at `path`, if any:
/// as its document, as its in-flight rename destination, or among its images.
fn showing(windows: &BTreeMap<window::Id, Window>, path: &Path) -> Option<DocId> {
    showing_with_rename_match(windows, path, |target| target == path)
}

fn showing_with_rename_match(
    windows: &BTreeMap<window::Id, Window>,
    path: &Path,
    rename_matches: impl Fn(&Path) -> bool,
) -> Option<DocId> {
    tabs_showing(windows, path, rename_matches).next()
}

/// Every tab in `windows` showing the file at `path`, as [`showing`]
/// finds them: Move to Trash closes them all (wish 173).
#[cfg(target_os = "macos")]
fn all_showing(windows: &BTreeMap<window::Id, Window>, path: &Path) -> Vec<DocId> {
    tabs_showing(windows, path, |target| target == path).collect()
}

fn tabs_showing<'a>(
    windows: &'a BTreeMap<window::Id, Window>,
    path: &'a Path,
    rename_matches: impl Fn(&Path) -> bool + 'a,
) -> impl Iterator<Item = DocId> + 'a {
    let same = move |shown: &Path| {
        shown == path || prev_store::paths::canonical(shown) == prev_store::paths::canonical(path)
    };
    windows
        .values()
        .flat_map(|window| &window.tabs)
        .filter_map(move |tab| match &tab.content {
            Content::Document(document) if document.kind.is_ok() => {
                let matches = if let Some(images) = &document.images {
                    images.opened_paths().any(same)
                } else if let Some(markdown) = &document.markdown {
                    same(markdown.path())
                } else {
                    same(&document.path)
                        || document
                            .pdf
                            .as_deref()
                            .and_then(PdfWindow::pending_rename_target)
                            .is_some_and(&rename_matches)
                };
                matches.then_some(tab.id)
            }
            _ => None,
        })
}

/// The files the document windows of `windows` show, in window order.
#[cfg(target_os = "macos")]
fn shown_documents(windows: &BTreeMap<window::Id, Window>) -> impl Iterator<Item = &Path> {
    windows
        .values()
        .flat_map(|window| &window.tabs)
        .flat_map(|tab| {
            let (path, pending, images) = match &tab.content {
                Content::Document(document) if document.kind.is_ok() => {
                    if let Some(images) = document.images.as_deref() {
                        (None, None, Some(images))
                    } else if let Some(markdown) = document.markdown.as_deref() {
                        (Some(markdown.path()), None, None)
                    } else {
                        (
                            Some(document.path.as_path()),
                            document
                                .pdf
                                .as_deref()
                                .and_then(PdfWindow::pending_rename_target),
                            None,
                        )
                    }
                }
                _ => (None, None, None),
            };
            path.into_iter()
                .chain(pending)
                .chain(images.into_iter().flat_map(|images| images.opened_paths()))
        })
}

/// How long a notice shows before it goes away by itself.
const NOTICE_TIME: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a closing window, or quitting prev, waits for its edits to be
/// written before it stays open and says so.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

#[cfg(target_os = "macos")]
struct ShareWait {
    doc: DocId,
    requested_path: PathBuf,
    path: PathBuf,
    ticket: u64,
    checking_disk: bool,
}

#[cfg(all(test, target_os = "macos"))]
#[derive(Debug, Clone)]
pub(super) struct ShareDrag {
    pub entry_id: String,
    pub last_y: Option<f32>,
    pub accumulated_dy: f32,
}

pub struct Prev {
    session: session::Session,
    places: prev_store::places::Places,
    dirty_places: BTreeMap<DocId, reading_places::PendingPlace>,
    place_ticket: u64,
    open_batches: BTreeMap<u64, tab_open::Batch>,
    /// A drop during a slow first open waits for that exact reader.
    pending_pdf_views: Vec<(DocId, window::Id, PathBuf)>,
    has_linked_views: bool,
    open_batch_id: u64,
    /// How far tabs moved into a window that has yet to open were
    /// scrolled, put back once it has (wish 144).
    carried: BTreeMap<DocId, tab_move::Carry>,
    /// The picture of a carried tab's window under the pointer (wish 170).
    drag_preview: Option<drag_preview::DragPreview>,
    /// A Cove window, or a tab pulled out of one, dragged toward another
    /// window's pages (wish 172).
    window_drop: Option<window_drop::WindowDrop>,
    /// The window whose own tab, pulled out of its row, is over its page,
    /// which shows the Open in New Window card (wish 184).
    new_window_card: Option<window::Id>,
    /// The Open in New Tab card a dragged window brings up over another
    /// Markdown, photo or drawing window's page (wish 186).
    join_card: Option<window_drop::JoinCard>,
    /// A picture of the window moved by its top bar, to fly into the tab it
    /// becomes (wish 186).
    window_drop_picture: Option<(window::Id, drag_preview::Thumbnail)>,
    /// Windows fading or gliding and pictures flying, a step each frame
    /// (wish 186); how strongly each window Cove faded shows; and whether
    /// frames are coming.
    motions: Vec<window_motion::Motion>,
    window_alphas: BTreeMap<window::Id, f64>,
    motion_ticking: bool,
    preview_ticket: u64,
    /// The tab that started the drag under way, told how it ends.
    drag_origin: Option<DocId>,
    /// Wish 276: the document whose title is being handled now, while its
    /// message runs, so a drag it starts is known to carry the whole tab.
    title_press: Option<DocId>,
    /// Wish 276: the drag under way was started from a document's title, so
    /// it carries that whole document (not some of its pages, a picture or
    /// text), and another Cove window may take the tab itself into Split View.
    drag_whole: bool,
    #[cfg(target_os = "macos")]
    reading_app_picker: bool,
    #[cfg(all(test, target_os = "macos"))]
    share_drag: Option<ShareDrag>,
    #[cfg(target_os = "macos")]
    share_customizer_entries: Vec<prev::share_macos::ShareEntry>,
    /// Whether Ctrl (Control on macOS) is held, which puts drops in the
    /// window's sidebar: among a document's pages, or with an image
    /// window's images.
    control: bool,
    /// The modifier keys held, for ⌘-click and ⇧-click on the Start
    /// screen's files (wish 173).
    modifiers: Modifiers,
    windows: BTreeMap<window::Id, Window>,
    next_doc: u64,
    /// The recent files the start window lists, newest first.
    #[cfg(target_os = "macos")]
    recent_files: Vec<start::RecentFile>,
    /// Reads of the recent files started, so that only the latest is used.
    #[cfg(target_os = "macos")]
    recent_reads: u64,
    /// A read of the recent files is under way.
    #[cfg(target_os = "macos")]
    recent_slow: bool,
    /// The recent files were asked for again while that read was under way.
    #[cfg(target_os = "macos")]
    recent_again: bool,
    /// The recent files' previews, made and to be made.
    previews: start::preview::Previews,
    #[cfg(target_os = "macos")]
    previews_active: bool,
    #[cfg(target_os = "macos")]
    checking_clicks: BTreeMap<PathBuf, preview_open::Click>,
    #[cfg(target_os = "macos")]
    checked_open: Option<preview_open::Opening>,
    /// The size and place the next document window opens with: the Start
    /// window it replaces, so opening a file from Start keeps the frame.
    next_frame: Option<(Size, Option<iced::Point>)>,
    /// The files the document windows showed after the last update.
    #[cfg(target_os = "macos")]
    documents_seen: Vec<PathBuf>,
    /// PDF windows opened and closed as of the last update; when it
    /// changes, each window's share of tile memory may have shrunk.
    tile_shares_seen: usize,
    /// Counts each change to the start windows' list, or to which rows
    /// they show; a look at the rows' files started before is let go.
    #[cfg(target_os = "macos")]
    start_generation: u64,
    /// The rows each start window showed after the last update.
    #[cfg(target_os = "macos")]
    rows_seen: Vec<start::Rows>,
    /// Whether a look at the rows' files is under way; at most one is.
    #[cfg(target_os = "macos")]
    recheck_running: Option<prev::preview_helper::Cancel>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    settings_error: Option<String>,
    /// True when the settings file on disk failed to parse on startup and
    /// must not be overwritten by background reading-preference saves.
    settings_unreadable: bool,
    /// The Settings switch for previews of recent files, kept in a file of
    /// its own (see `previews_switch`) and never in the settings file.
    recent_previews: bool,
    /// That file, when prev has a folder for it.
    recent_previews_file: Option<PathBuf>,
    /// Why the last flip of that switch did not take, shown in Settings.
    recent_previews_error: Option<String>,
    /// The assistant's models, as the file the apps share has them.
    assistant_models: Vec<assistant::AssistantModel>,
    models_path: Option<PathBuf>,
    omarchy_dir: Option<PathBuf>,
    omarchy: Option<omarchy::Palette>,
    /// The desktop's, Windows' or macOS's accent color, when it has one.
    system_accent: Option<Color>,
    system_mode: iced::theme::Mode,
    theme: Theme,
    /// Documents still being written after their windows closed.
    pending_saves: usize,
    /// Tabs being saved for a window close or Quit.
    closing: BTreeMap<DocId, CloseWait>,
    close_prompts: BTreeMap<DocId, Scope>,
    close_waits: u64,
    /// Quit was chosen: prev ends once every window's edits are written.
    quitting: bool,
    /// AppKit asked to quit. Its request needs a reply even if a menu
    /// quit was already waiting for the same documents.
    system_terminating: bool,
    system_quit_ticket: u64,
    system_quit_check_queued: bool,
    #[cfg(all(test, target_os = "macos"))]
    system_quit_replies: Vec<bool>,
    /// The window whose edits File > Share is writing before it hands the
    /// file over, with the number of the wait.
    #[cfg(target_os = "macos")]
    share_wait: Option<ShareWait>,
    /// Move to Trash warnings shown and not yet answered, by number
    /// (wish 173).
    #[cfg(target_os = "macos")]
    trash_questions: BTreeMap<u64, trash::Question>,
    #[cfg(target_os = "macos")]
    trash_tickets: u64,
    /// Files the person agreed to move, waiting for their tabs to close.
    #[cfg(target_os = "macos")]
    trash_batches: Vec<trash::Batch>,
    /// The warnings' words, for tests, which cannot show the sheet.
    #[cfg(all(test, target_os = "macos"))]
    trash_asked: Vec<(String, String)>,
    /// The notes about files that stayed, for tests.
    #[cfg(all(test, target_os = "macos"))]
    trash_notes: Vec<(String, String)>,
    /// Where each file moved landed in the Trash, for tests to check and
    /// then clear away.
    #[cfg(all(test, target_os = "macos"))]
    trash_landed: Vec<PathBuf>,
    /// Whether the system allows animations (its reduced motion setting).
    system_animations: bool,
    /// Whether the keyboard layout in use types right to left, if the
    /// system says.
    keyboard_rtl: Option<bool>,
    /// The window that last had the focus, which menu bar items act on.
    focused: Option<window::Id>,
    focus_order: Vec<window::Id>,
    /// Agents waiting to be allowed to control prev, and the ones turned
    /// away.
    agents: agents::Agents,
    /// The Settings tab shown, kept for the next time Settings opens.
    settings_tab: settings_view::SettingsTab,
    shortcut_editor: shortcut_editor::Editor,
    /// Settings ▸ Reading shows its less common options.
    more_reading_options: bool,
    accent_picker: Option<ui::color_picker::State>,
    /// The model being added in Settings' Assistant tab.
    model_form: assistant::ModelForm,
    /// The notices each tab held after the last update, so new ones
    /// get their timer.
    notices_seen: BTreeMap<DocId, Vec<String>>,
    /// Storage paths as typed in the settings dialog, before applying.
    storage_drafts: [String; 3],
    /// Why a typed or chosen path was refused, per storage row.
    storage_errors: [Option<String>; 3],
    /// The storage row being typed into. The others show their path,
    /// shortened in the middle to fit, until clicked.
    storage_editing: Option<Storage>,
    /// How the last attempt to make prev the system's default app went.
    /// Not a setting: only the system's own setting changes.
    default_app: Option<Result<default_app::Outcome, default_app::Failure>>,
    /// How many of the file types prev opens now, as last read.
    default_app_status: Option<default_app::Status>,
    combine_dialog: Option<combine_ui::CombineDialog>,
    next_combine_id: u64,
}

/// The files and folders prev keeps, whose places the settings choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    Signatures,
    Versions,
    Bookmarks,
}

impl Storage {
    const ALL: [Storage; 3] = [Storage::Signatures, Storage::Versions, Storage::Bookmarks];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> String {
        match self {
            Storage::Signatures => prev::fl!("settings-storage-signatures"),
            Storage::Versions => prev::fl!("settings-storage-versions"),
            Storage::Bookmarks => prev::fl!("settings-storage-bookmarks"),
        }
    }

    /// The title of the dialog that chooses where to keep it.
    fn choose_title(self) -> String {
        match self {
            Storage::Signatures => prev::fl!("dialog-choose-signatures"),
            Storage::Versions => prev::fl!("dialog-choose-versions"),
            Storage::Bookmarks => prev::fl!("dialog-choose-bookmarks"),
        }
    }

    fn path(self, settings: &Settings) -> &std::path::Path {
        match self {
            Storage::Signatures => &settings.signatures,
            Storage::Versions => &settings.versions,
            Storage::Bookmarks => &settings.bookmarks,
        }
    }
}

/// Whether prev can keep `storage` at `path`: a full path to an existing
/// folder it can write in (for bookmarks, a file in one).
fn check_storage(storage: Storage, path: &std::path::Path) -> Result<(), String> {
    let shown = shown_path(path);
    if !path.is_absolute() {
        return Err(prev::fl!("settings-full-path"));
    }
    let folder = match storage {
        Storage::Bookmarks => {
            if path.is_dir() {
                return Err(prev::fl!("settings-path-is-folder", path = shown));
            }
            path.parent().unwrap_or(path)
        }
        _ => path,
    };
    if !folder.exists() {
        return Err(prev::fl!(
            "settings-folder-missing",
            path = shown_path(folder)
        ));
    }
    if !folder.is_dir() {
        return Err(prev::fl!(
            "settings-path-is-file",
            path = shown_path(folder)
        ));
    }
    // Writing a file is the only sure test of permission.
    match prev_store::atomic::probe_writable_dir(folder) {
        Ok(()) => Ok(()),
        Err(error) => Err(prev::fl!(
            "settings-cannot-write",
            path = shown_path(folder),
            error = error.to_string()
        )),
    }
}

/// The app icon for window systems that take it from the window (X11);
/// Wayland compositors use the desktop entry's.
fn window_icon() -> Option<window::Icon> {
    let png = include_bytes!("../assets/cove-window.png");
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height).ok()
}

/// Allow eligible Continuous PDF windows to carry their reading place.
const KEEP_PLACE: bool = true;

/// What [`ui::title_strip`] is told may be kept for `window`: nothing
/// while [`KEEP_PLACE`] is off.
fn may_keep(window: &Window) -> Option<u64> {
    if KEEP_PLACE {
        keep_scrolling(window)
    } else {
        None
    }
}

/// Whether `window`'s reading place may be kept when its title bar
/// appears or goes, as on going into full screen or out of it, and if so
/// what it shows, so that it is kept only if it showed the same the frame
/// before. A PDF has its own eligibility checks. Markdown keeps a live
/// link destination so Back and Forward record the right return address.
fn keep_scrolling(window: &Window) -> Option<u64> {
    let Content::Document(document) = &window.active_tab().content else {
        return None;
    };
    if let Some(pdf) = &document.pdf {
        return pdf.place_to_keep();
    }
    document.markdown.as_ref()?.link_place_to_keep()
}

/// A path as the settings dialog shows it, with `~` for the home folder.
fn shown_path(path: &std::path::Path) -> String {
    prev_store::paths::abbreviate_home(path)
        .to_string_lossy()
        .into_owned()
}

/// An open document, wherever it is shown. Never reused during a run.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(transparent)]
pub struct DocId(u64);

struct Tab {
    id: DocId,
    content: Content,
    notice: Option<String>,
    #[cfg(target_os = "macos")]
    preview_open: Option<preview_open::Opening>,
    #[cfg(target_os = "macos")]
    preview_notice: Option<String>,
    assistant: Option<assistant::Panel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Reading,
    Viewer,
    Single,
}

impl Kind {
    fn of(content: &Content) -> Self {
        match content {
            Content::Document(Document { pdf: Some(pdf), .. }) if !pdf.is_image_mode() => {
                Self::Reading
            }
            Content::Document(Document {
                images: Some(_), ..
            })
            | Content::Document(Document {
                markdown: Some(_), ..
            }) => Self::Viewer,
            // A restored inactive tab has a verified kind, but no viewer yet.
            Content::Document(Document {
                kind: Ok(Some(FileKind::Pdf)),
                pdf: None,
                ..
            }) => Self::Reading,
            Content::Document(Document {
                kind: Ok(Some(FileKind::Markdown | FileKind::Image(_) | FileKind::Svg)),
                pdf: None,
                ..
            }) => Self::Viewer,
            _ => Self::Single,
        }
    }
}

/// Only the front layer may take Tab. The reader may still have a
/// focused field underneath a dialog so it can resume in the same place.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyboardLayer {
    Reader,
    MarkdownPrompt,
    Settings,
    Share,
    Combine,
    Prompt,
}

/// What a window's own right-click menu was opened on (wish #281).
#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
enum WindowMenuTarget {
    Start(start::Target),
    Tab(DocId),
}

/// The commands of a Start file's or a tab's right-click menu.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowPick {
    Open,
    Reveal,
    Remove,
    Trash,
    CloseTab,
    CloseOtherTabs,
}

/// A Start file's or a tab's open right-click menu, at a window point.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
struct WindowMenu {
    at: iced::Point,
    target: WindowMenuTarget,
}

struct Window {
    tab_scope: iced::widget::Id,
    /// The open right-click menu over a Start file or a tab.
    #[cfg(target_os = "macos")]
    menu: Option<WindowMenu>,
    // A live window always has at least one tab, and active indexes it.
    tabs: Vec<Tab>,
    active: usize,
    #[cfg(target_os = "macos")]
    comparison_state: Option<paired::ComparisonState>,
    #[cfg(target_os = "macos")]
    companion_bounds: std::cell::Cell<iced::Rectangle>,
    #[cfg(target_os = "macos")]
    previous_pdf: Option<DocId>,
    kind: Kind,
    fullscreen: bool,
    /// The native surface pointer, used to match drag events to windows.
    surface: Option<usize>,
    #[cfg(target_os = "macos")]
    last_edited: Option<(usize, bool)>,
    #[cfg(target_os = "macos")]
    last_dnd_blocked: Option<(usize, bool)>,
    drag_hover: bool,
    drag_accepted: bool,
    // Local files and outgoing pages use explicit cards. Text and
    // markup stamps retain their own destinations.
    file_hover: Option<(DocId, iced::Point, usize)>,
    #[cfg(target_os = "macos")]
    drag_rails: bool,
    #[cfg(target_os = "macos")]
    file_split: Option<paired::Hold>,
    strip: tabs::Strip,
    closing_native: bool,
    confirmed_photo_closes: Vec<DocId>,
    device_scale: f32,
    pointer_inside: bool,
    native_open: bool,
    focus_on_open: bool,
    settings_open: bool,
    #[cfg(target_os = "macos")]
    share_customizer_open: bool,
    size: Size,
    /// Where the window sits on the screen, once known (only window
    /// geometry: a document opened from Start takes Start's place).
    position: Option<iced::Point>,
    /// Last ordinary frame before the display expanded into a full-screen space.
    windowed_frame: Option<(Size, Option<iced::Point>)>,
    /// The window took its frame from the Start window it replaced, so it
    /// is not shrunk to fit the monitor afterwards.
    kept_frame: bool,
    /// The height of the system title bar over the window's content.
    title_bar: f32,
}

impl Window {
    fn new(tab: Tab, size: Size) -> Self {
        Self {
            tab_scope: iced::widget::Id::unique(),
            #[cfg(target_os = "macos")]
            menu: None,
            kind: Kind::of(&tab.content),
            tabs: vec![tab],
            active: 0,
            #[cfg(target_os = "macos")]
            comparison_state: None,
            #[cfg(target_os = "macos")]
            companion_bounds: Default::default(),
            #[cfg(target_os = "macos")]
            previous_pdf: None,
            fullscreen: false,
            surface: None,
            #[cfg(target_os = "macos")]
            last_edited: None,
            #[cfg(target_os = "macos")]
            last_dnd_blocked: None,
            drag_hover: false,
            drag_accepted: false,
            file_hover: None,
            #[cfg(target_os = "macos")]
            drag_rails: false,
            #[cfg(target_os = "macos")]
            file_split: None,
            strip: tabs::Strip::default(),
            closing_native: false,
            confirmed_photo_closes: Vec::new(),
            device_scale: 1.0,
            pointer_inside: true,
            native_open: false,
            focus_on_open: false,
            settings_open: false,
            #[cfg(target_os = "macos")]
            share_customizer_open: false,
            size,
            position: None,
            windowed_frame: None,
            kept_frame: false,
            title_bar: 0.0,
        }
    }

    fn active_tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn active_markdown(&self) -> Option<&MarkdownWindow> {
        match &self.active_tab().content {
            Content::Document(doc) => doc.markdown.as_deref(),
            _ => None,
        }
    }

    fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    fn clear_file_drag(&mut self) {
        self.drag_hover = false;
        self.drag_accepted = false;
        self.file_hover = None;
        #[cfg(target_os = "macos")]
        {
            self.drag_rails = false;
            self.file_split = None;
            if let Some(paired::ComparisonState::Choosing(choice)) = &mut self.comparison_state {
                choice.hovering = false;
            }
        }
        // Switching tabs or opening Settings during the drag can hide the
        // receiving PDF. It must not keep a card or insertion line on return.
        for tab in &mut self.tabs {
            if let Content::Document(Document { pdf: Some(pdf), .. }) = &mut tab.content {
                pdf.drag_over(None);
            }
        }
    }

    // The same measured canvas places and hit-tests centre cards and
    // split targets, including when a sidebar takes part of the window.
    fn below_toolbar(&self) -> iced::Rectangle {
        let top = self.strip.bounds.get().map_or(self.title_bar, |r| r.y + r.height).max(54.);
        iced::Rectangle {
            x: 0., y: top, width: self.size.width, height: (self.size.height - top).max(0.),
        }
    }

    fn card_area(&self) -> iced::Rectangle {
        self.document_area().unwrap_or_else(|| self.below_toolbar())
    }

    fn document_area(&self) -> Option<iced::Rectangle> {
        let Content::Document(d) = &self.active_tab().content else { return None };
        let measured = if let Some(pdf) = &d.pdf {
            pdf.drop_area()
        } else if let Some(md) = &d.markdown {
            md.drop_area()
        } else {
            d.images.as_ref()?.drop_area()
        };
        measured.intersection(&self.below_toolbar())
    }

    fn card_bounds(&self) -> iced::Rectangle {
        let area = self.card_area();
        pdf_window::join_card_bounds(area.size()) + iced::Vector::new(area.x, area.y)
    }

    fn integrated_reading_bar(&self) -> bool {
        self.kind == Kind::Reading
            || matches!(self.active_tab().content, Content::Start(_))
            || (self.kind == Kind::Viewer
                && matches!(self.active_tab().content, Content::Document(_)))
    }

    fn show_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        for tab in &mut self.tabs {
            tab.set_fullscreen(fullscreen);
        }
    }
}

impl Tab {
    fn set_fullscreen(&mut self, fullscreen: bool) {
        if let Content::Document(document) = &mut self.content {
            if let Some(pdf) = document.pdf.as_mut() {
                pdf.set_fullscreen(fullscreen);
            }
            if let Some(images) = document.images.as_mut() {
                images.set_fullscreen(fullscreen);
            }
            if let Some(markdown) = document.markdown.as_mut() {
                markdown.set_fullscreen(fullscreen);
            }
        }
    }

    fn set_pointer_inside(&mut self, inside: bool) {
        if let Content::Document(document) = &mut self.content {
            if let Some(pdf) = document.pdf.as_mut() {
                pdf.set_pointer_inside(inside);
            }
            if let Some(images) = document.images.as_mut() {
                images.set_pointer_inside(inside);
            }
            if let Some(markdown) = document.markdown.as_mut() {
                markdown.set_pointer_inside(inside);
            }
        }
    }

    fn set_pdf_active(&mut self, active: bool) {
        if let Content::Document(document) = &mut self.content
            && let Some(pdf) = document.pdf.as_mut()
        {
            pdf.set_tab_active(active);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Tab,
    Window(window::Id),
    Quit,
}

struct CloseWait {
    ticket: u64,
    scope: Scope,
}

enum Content {
    Start(start::Start),
    Document(Document),
}

impl Content {
    fn title(&self) -> String {
        match self {
            Self::Document(document) => {
                let path = document.shown_path();
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            Self::Start(_) => "Cove".to_owned(),
        }
    }
}

struct Document {
    path: PathBuf,
    kind: Result<Option<FileKind>, String>,
    pdf: Option<Box<PdfWindow>>,
    images: Option<Box<ImageWindow>>,
    markdown: Option<Box<MarkdownWindow>>,
}

impl Document {
    /// A title or a probed format is not permission to act on a path.
    fn file_available(&self) -> bool {
        self.pdf.is_some()
            || self.markdown.is_some()
            || self
                .images
                .as_ref()
                .is_some_and(|images| images.current_file_available())
    }

    fn shown_path(&self) -> &Path {
        if let Some(images) = &self.images {
            images.current_path()
        } else if let Some(markdown) = &self.markdown {
            markdown.path()
        } else {
            &self.path
        }
    }
}

#[cfg(target_os = "macos")]
impl Content {
    fn share_path(&self, covered: bool) -> Option<&Path> {
        match self {
            Self::Document(doc) if !covered && doc.file_available() => Some(doc.shown_path()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    RestoreSession(bool),
    SessionChecked(u64, Vec<Option<FileKind>>),
    ReadingPlaceDue(DocId, u64),
    FilesProbed(u64, Vec<tab_open::Probed>, bool),
    External(External),
    Strip(window::Id, tabs::StripMessage),
    #[cfg(target_os = "macos")]
    Pair(window::Id, DocId, DocId, pdf_window::PaneAction),
    #[cfg(target_os = "macos")]
    Choose(paired::Ticket, paired::Choice),
    /// The window a carried tab came from, drawn for its picture (wish 170).
    DragPreviewShot(u64, window::Screenshot),
    /// That picture, shrunk and ready to show.
    DragPreviewReady(u64, Option<drag_preview::Thumbnail>),
    /// A picture that waited too long for its new window.
    DragPreviewExpired(u64),
    /// A window dragged toward another window's pages looks at the pointer
    /// again (wish 172).
    WindowDropTick(u64),
    /// The window moved by its top bar, drawn for the picture that flies
    /// into the tab it becomes, and that picture ready (wish 186).
    WindowDropShot(window::Id, u64, window::Screenshot),
    WindowDropPicture(window::Id, u64, Option<drag_preview::Thumbnail>),
    /// A frame for windows fading or gliding and pictures flying (wish 186).
    MotionTick,
    /// The recent files a slow read found, and which read it was.
    #[cfg(target_os = "macos")]
    RecentFilesRead(u64, Option<Vec<(PathBuf, std::fs::Metadata)>>),
    WindowOpened(window::Id),
    SurfaceKnown(window::Id, Option<usize>),
    #[cfg(target_os = "macos")]
    TitleBarMeasured(window::Id, f32),
    /// The user double-clicked prev's strip under a transparent title bar.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    TitleBarDoubleClicked(window::Id),
    WindowClosed(window::Id),
    /// The window manager or a shortcut asked to close a window.
    CloseRequested(window::Id),
    Resized(window::Id, Size),
    /// Where a window now sits on the screen.
    Moved(window::Id, Option<iced::Point>),
    /// Whether a window is full screen, asked after it resizes: the window
    /// manager can change it with its own keys.
    ModeKnown(window::Id, window::Mode),
    /// The size of the monitor a new window opened on, if known. Only
    /// asked for off Linux.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    MonitorSize(window::Id, Option<Size>),
    /// The pointer moved, reported while a drag may leave its window.
    PointerMoved(window::Id, iced::Point),
    /// A file dropped through the windowing system rather than prev's own
    /// drag and drop: on Windows and X11.
    FileDropped(window::Id, PathBuf),
    /// A notice has shown for NOTICE_TIME.
    NoticeExpired(DocId, String),
    /// The target captured on release and its asynchronously decoded payload.
    DropDecodedTargeted(
        DocId,
        f32,
        f32,
        prev::drag::Action,
        prev::drag::Dropped,
        bool,
        pdf_window::DropTarget,
    ),
    ScaleFactor(window::Id, f32),
    Frame(std::time::Instant),
    StartView(window::Id, prev_store::settings::StartView),
    StartKind(window::Id, start::Kind),
    StartMove(window::Id, start::Move),
    StartQuery(window::Id, String),
    /// The filter field gained or lost keyboard focus.
    StartSearchFocus(window::Id, bool),
    /// The person clicked into Start's filter or pressed ⌘F for it.
    StartSearchEngaged(window::Id),
    StartClearFilter(window::Id),
    StartHover(window::Id, PathBuf, bool),
    /// The pointer itself moved over a recent file (wish 277).
    StartPointed(window::Id, PathBuf),
    StartPress(window::Id, PathBuf),
    /// A ⌘-click or ⇧-click on a recent file picks it (wish 173).
    StartPick(window::Id, PathBuf, start::Pick),
    StartScrolled(window::Id, f32),
    StartViewport(window::Id, f32),
    StartOpenSelected(window::Id, String, start::Kind, start::Target),
    StartClear(window::Id),
    #[cfg(target_os = "macos")]
    StartBarPressed(window::Id),
    /// A right-click on a Start file, at a window point.
    #[cfg(target_os = "macos")]
    StartContext(window::Id, start::Target, iced::Point),
    /// A command chosen from a window's Start or tab menu, or `None` when
    /// the menu closes without one (wish #281).
    #[cfg(target_os = "macos")]
    WindowMenu(window::Id, Option<WindowPick>),
    /// What making a recent file's preview, off the update thread, came
    /// to: the key asked for, the key of the file it was made from, and
    /// what it made.
    StartPreview(
        start::preview::Key,
        prev::preview_helper::Cancel,
        Option<start::preview::Key>,
        start::preview::Made,
    ),
    /// Time to look again at the files of the rows the start windows show.
    StartRecheck,
    /// Periodic tick to check open PDFs for clean external on-disk replacements.
    /// Shared 600 ms file-watch ticker for open PDF, Photo, and SVG tabs.
    PdfWatchTick,
    /// Shared frame timer driving sidebar edge scrolling during a
    /// Finder/Desktop file drag over the PDF page thumbnails.
    ThumbDragScrollTick,
    /// What that look found: each file's key now, if it has one; for the
    /// list as it was at that generation, in those start windows.
    StartRechecked(
        u64,
        Vec<window::Id>,
        Vec<(PathBuf, Option<start::preview::Key>)>,
    ),
    /// A click on a row that shows a preview made for the file with this
    /// key; the file opens only if it is still that one.
    #[cfg(all(test, target_os = "macos"))]
    StartOpenShown(start::preview::Key, prev::preview_helper::Fingerprint),
    #[cfg(target_os = "macos")]
    StartOpenPicture(
        window::Id,
        start::preview::Key,
        prev::preview_helper::Fingerprint,
    ),
    #[cfg(target_os = "macos")]
    ClickChecked(
        start::preview::Key,
        prev::preview_helper::Fingerprint,
        Option<prev::preview_helper::Snapshot>,
    ),
    #[cfg(target_os = "macos")]
    OpenChecked(DocId, preview_open::Stage, bool),
    #[cfg(target_os = "macos")]
    OpenTimedOut(DocId),
    #[cfg(target_os = "macos")]
    DismissPreviewNotice(DocId),
    /// Escape, which a text field takes for itself; the start window's
    /// full list still closes with it.
    EscapeCaptured(window::Id),
    StartArrowCaptured(window::Id, Key, Modifiers),
    Pdf(DocId, pdf_window::Message),
    Image(DocId, image_window::Message),
    Markdown(DocId, markdown::Message),
    SystemTheme(iced::theme::Mode),
    Key(window::Id, Key, Modifiers),
    Modifiers(window::Id, Modifiers),
    MouseReleased(window::Id),
    /// The pointer entered (`true`) or left a window.
    Pointer(window::Id, bool),
    CloseSettings(window::Id),
    #[cfg(target_os = "macos")]
    PickShareApps,
    #[cfg(target_os = "macos")]
    ShareAppsChosen(Vec<PathBuf>),
    #[cfg(target_os = "macos")]
    RemoveShareApp(PathBuf),
    #[cfg(target_os = "macos")]
    OpenShareCustomizer(window::Id),
    #[cfg(target_os = "macos")]
    CloseShareCustomizer(window::Id),
    #[cfg(target_os = "macos")]
    ToggleShareEntry(String, bool),
    #[cfg(target_os = "macos")]
    MoveShareEntry(String, i8),
    #[cfg(target_os = "macos")]
    ReorderShare(usize, usize),
    #[cfg(all(test, target_os = "macos"))]
    ShareDragStart(String),
    #[cfg(all(test, target_os = "macos"))]
    ShareDragMove(f32),
    #[cfg(all(test, target_os = "macos"))]
    ShareDragEnd,
    #[cfg(target_os = "macos")]
    RestoreShareDefaults,
    #[cfg(not(target_os = "macos"))]
    CornerRadius(f32),
    #[cfg(not(target_os = "macos"))]
    OverlayTransparency(f32),
    AnimationsToggled(bool),
    /// The Settings switch for previews of recent files.
    RecentPreviewsToggled(bool),
    #[cfg(not(target_os = "macos"))]
    SliderReleased,
    StorageDraft(Storage, String),
    StorageApply(Storage),
    /// A storage row's shown path was clicked: type into it.
    StorageEdit(Storage),
    MakeDefaultApp,
    DefaultAppDone(Result<default_app::Outcome, default_app::Failure>),
    DefaultAppStatus(Option<default_app::Status>),
    StorageChoose(Storage),
    StorageChosen(Storage, Result<Option<PathBuf>, String>),
    AutoHideToolbarToggled(bool),
    Perform(window::Id, Action),
    DialogFinished(OpenFrom, DocId, Result<Vec<PathBuf>, String>),
    StartOpen(window::Id, PathBuf),
    AppearanceSelected(Appearance),
    OpenInTabs(bool),
    WidthMargins(settings::WidthMargins),
    Combine(combine_ui::CombineMessage),
    LiveTextOcrToggled(bool),
    SelectionPillToggled(bool),
    /// Settings: ask before moving files to the Trash, or not (wish 173).
    AskBeforeTrashToggled(bool),
    /// A language tag, or `system`.
    LanguageSelected(String),
    /// The input language's tag, or `system`.
    InputLanguageSelected(String),
    /// The keyboard layout changed direction.
    KeyboardDirection(Option<bool>),
    ColorChoiceSelected(settings::ColorChoice),
    CoveToneSelected(settings::CoveTone),
    OutsideControlToggled(bool),
    SettingsTab(settings_view::SettingsTab),
    ShortcutEdit(window::Id, shortcut_editor::Edit),
    /// Settings ▸ General, for new drags only.
    EdgeSplitDelay(settings::EdgeSplitDelay),
    #[cfg(target_os = "macos")]
    EdgeWake(window::Id, u64),
    /// Settings ▸ Reading: Scroll Speed or Linked Scrolling for every document.
    ReadingDefault(ReadingControl),
    /// Settings ▸ Reading: the laser's Edge Bounce.
    LaserGravityToggled(bool),
    /// Settings ▸ Reading: show or tuck away the less common options.
    MoreReadingOptions(bool),
    ModelSettings(assistant::ModelMessage),
    #[cfg(target_os = "macos")]
    ChooseReadingApp(DocId),
    #[cfg(target_os = "macos")]
    AssistantModeSelected(settings::AssistantMode),
    #[cfg(target_os = "macos")]
    ClearReadingApp,
    #[cfg(target_os = "macos")]
    ReadingAppChosen(DocId, bool, Option<PathBuf>),
    #[cfg(target_os = "macos")]
    ReadingAppOpened(DocId, Result<(), String>),
    /// Open or close a window's assistant panel.
    ToggleAssistant(DocId),
    Assistant(DocId, assistant::PanelMessage),
    /// The assistant's models, saved again by prev or another app.
    Models(Result<Vec<assistant::AssistantModel>, String>),
    /// A task finished with nothing to do.
    Nothing,
    /// Forget the agents allowed to control prev, so they are asked about
    /// again.
    ForgetAgents,
    /// The user allowed the agent asking to control prev, or not.
    AgentAnswered(bool),
    /// A new prompt's buttons now take clicks.
    AgentPromptReady,
    /// The user allowed the tool call waiting on a window, or not.
    RunAnswered(DocId, bool),
    /// Settings: ask before a tool of this kind runs, or not.
    AskBeforeToggled(tools::Kind, bool),
    /// A tool that waited on something answers.
    ToolAnswer(tools::Answer, Result<tools::Output, prev::control::Error>),
    /// point_at found the text to outline on a page, or not.
    ToolPoint(
        DocId,
        tools::Answer,
        usize,
        f32,
        Result<prev_pdf::geometry::Rect, prev::control::Error>,
    ),
    /// A tool waiting for an image's markup to open looks again.
    ToolDeferred(tools::Answer, &'static str, serde_json::Value, u32),
    /// apply_redactions counted the marks to apply, or found none.
    ToolRedact(DocId, tools::Answer, Result<usize, prev::control::Error>),
    /// replace_image saved the new image, or could not.
    ToolReplaced(
        DocId,
        tools::Answer,
        Result<(u32, u32), prev::control::Error>,
    ),
    /// A markup tool found the edits to make in a window, then answers.
    ToolMarkup(
        DocId,
        tools::Route,
        tools::Answer,
        Vec<prev::pdf::viewer::editing::AgentEdit>,
        tools::Output,
    ),
    AccentSlotClicked(usize, String),
    AccentPickerToggle,
    AccentPickerAction(ui::color_picker::Action),
    AccentEyedropperPicked(Option<[u8; 3]>),
    DismissNotice(DocId),
    AnimationsEnabled(Option<bool>),
    SystemAccent(Option<(u8, u8, u8)>),
    FinalSaveDone,
    /// A window waiting to close has waited CLOSE_WAIT for its edits to be
    /// written.
    CloseWaitOver(DocId, u64),
    /// Check again once Iced has applied its current batch of input.
    SystemQuitReady(u64),
    /// Bounds the whole AppKit request, including any later round of saves.
    #[cfg(target_os = "macos")]
    SystemQuitWaitOver(u64),
    /// File > Share has waited CLOSE_WAIT for a window's edits.
    #[cfg(target_os = "macos")]
    ShareWaitOver(DocId, u64),
    #[cfg(target_os = "macos")]
    ShareDiskChecked(DocId, u64, u64, PathBuf, bool),
    /// Window `id` got the keyboard focus.
    WindowFocused(window::Id),
    #[cfg(target_os = "macos")]
    WindowUnfocused(window::Id),
    /// Files chosen in an Open dialog shown with no window open.
    #[cfg(target_os = "macos")]
    OpenChosen(Result<Vec<PathBuf>, String>),
}

impl Prev {
    pub fn boot(paths: Vec<PathBuf>, omarchy_dir: Option<PathBuf>) -> (Self, Task<Message>) {
        let settings_path = settings::default_path();
        let legacy = settings::legacy_path();
        let loaded = settings_path
            .as_deref()
            .map(|path| Settings::load_or_create(path, legacy.as_deref()));
        let loaded_failed = matches!(loaded, Some(Err(_)));
        let (settings, settings_error) = match loaded {
            Some(Ok(settings)) => (settings, None),
            // There is a file, so this is no new download: Animations stay
            // as off as they are for a file that does not say (wish 272).
            Some(Err(error)) => (
                Settings {
                    animations: false,
                    ..Settings::default()
                },
                Some(prev::i18n::Describe::describe(&error)),
            ),
            None => (Settings::default(), None),
        };
        // Shortcuts the settings change, before the menu bar shows them.
        let key_problems = shortcuts::configure(&settings.keys);
        for problem in &key_problems {
            eprintln!("prev: {problem}");
        }
        let settings_error =
            settings_error.or_else(|| (!key_problems.is_empty()).then(|| key_problems.join("\n")));
        // Signatures, versions and bookmarks live where the settings say.
        prev_store::paths::set_locations(settings.locations());
        prev::i18n::set_language(settings.chosen_language());
        let mut prev = Self::with_settings(settings, settings_path, settings_error, omarchy_dir);
        prev.places = prev_store::places::Places::new(prev_store::places::Places::default_path());
        prev.settings_unreadable = loaded_failed;
        prev.load_previews_switch(previews_switch::default_path());
        let models = prev.load_models();
        #[cfg(test)]
        ui::component::set_floating_bars_for_thread(prev.settings.auto_hide_toolbar);
        #[cfg(not(test))]
        ui::component::set_floating_bars(prev.settings.auto_hide_toolbar);
        ui::shape::set_surface(prev.settings.corner_radius);
        ui::component::set_floating_transparency(prev.settings.overlay_transparency);
        prev.apply_motion();
        prev.apply_input_direction();
        #[cfg(target_os = "macos")]
        {
            prev::menu_macos::install();
            // Re-seed AppKit / File > Open Recent from durable recents.toml on launch
            // even when Cove opens directly into a document instead of the Start screen.
            let _ = prev::recents_macos::recent_paths();
        }
        prev.reload_omarchy();
        let had_paths = !paths.is_empty();
        let task = prev.open_at_launch(paths, prev_store::paths::session_file());
        #[cfg(target_os = "macos")]
        let recents_refresh = if had_paths {
            prev.refresh_recent_files()
        } else {
            Task::none()
        };
        #[cfg(not(target_os = "macos"))]
        let recents_refresh = {
            let _ = had_paths;
            Task::none()
        };
        let system = iced::system::theme().map(Message::SystemTheme);
        // The portal's own answer, in case it came after iced stopped
        // waiting for it.
        #[cfg(target_os = "linux")]
        let system = Task::batch([
            system,
            Task::perform(portal::color_scheme(), |mode| {
                mode.map_or(Message::Nothing, Message::SystemTheme)
            }),
        ]);
        let motion = Task::perform(portal::animations_enabled(), Message::AnimationsEnabled);
        let defaults = Task::perform(default_app::move_old_defaults(), |()| Message::Nothing);
        (
            prev,
            Task::batch([
                task,
                recents_refresh,
                system,
                motion,
                read_system_accent(),
                models,
                defaults,
            ]),
        )
    }

    /// prev with `settings`, before it loads anything, opens a window or
    /// sets up the menu bar.
    fn load_previews_switch(&mut self, path: Option<PathBuf>) {
        self.recent_previews = path.as_deref().is_some_and(previews_switch::is_on);
        self.recent_previews_file = path;
    }

    fn with_settings(
        settings: Settings,
        settings_path: Option<PathBuf>,
        settings_error: Option<String>,
        omarchy_dir: Option<PathBuf>,
    ) -> Self {
        let prev = Self {
            session: session::Session::default(),
            drag_origin: None,
            title_press: None,
            drag_whole: false,
            #[cfg(target_os = "macos")]
            reading_app_picker: false,
            #[cfg(all(test, target_os = "macos"))]
            share_drag: None,
            #[cfg(target_os = "macos")]
            share_customizer_entries: Vec::new(),
            control: false,
            modifiers: Modifiers::empty(),
            windows: BTreeMap::new(),
            next_doc: 0,
            #[cfg(target_os = "macos")]
            recent_files: Vec::new(),
            #[cfg(target_os = "macos")]
            recent_reads: 0,
            #[cfg(target_os = "macos")]
            recent_slow: false,
            #[cfg(target_os = "macos")]
            recent_again: false,
            previews: Default::default(),
            #[cfg(target_os = "macos")]
            previews_active: false,
            #[cfg(target_os = "macos")]
            checking_clicks: Default::default(),
            #[cfg(target_os = "macos")]
            checked_open: None,
            next_frame: None,
            #[cfg(target_os = "macos")]
            documents_seen: Vec::new(),
            tile_shares_seen: prev::pdf::tile_budget::changes(),
            #[cfg(target_os = "macos")]
            start_generation: 0,
            #[cfg(target_os = "macos")]
            rows_seen: Vec::new(),
            #[cfg(target_os = "macos")]
            recheck_running: None,
            places: Default::default(),
            dirty_places: BTreeMap::new(),
            place_ticket: 0,
            open_batches: BTreeMap::new(),
            pending_pdf_views: Vec::new(),
            has_linked_views: false,
            open_batch_id: 0,
            carried: BTreeMap::new(),
            drag_preview: None,
            window_drop: None,
            new_window_card: None,
            join_card: None,
            window_drop_picture: None,
            motions: Vec::new(),
            window_alphas: BTreeMap::new(),
            motion_ticking: false,
            preview_ticket: 0,
            settings_unreadable: settings_error.is_some(),
            settings,
            settings_path,
            settings_error,
            recent_previews: false,
            recent_previews_file: None,
            recent_previews_error: None,
            assistant_models: Vec::new(),
            models_path: ui::assistant::file(prev_store::paths::PRODUCTION),
            omarchy_dir,
            system_accent: None,
            omarchy: None,
            system_mode: iced::theme::Mode::None,
            theme: Theme::Light,
            pending_saves: 0,
            closing: BTreeMap::new(),
            close_prompts: BTreeMap::new(),
            close_waits: 0,
            quitting: false,
            system_terminating: false,
            system_quit_ticket: 0,
            system_quit_check_queued: false,
            #[cfg(all(test, target_os = "macos"))]
            system_quit_replies: Vec::new(),
            #[cfg(target_os = "macos")]
            share_wait: None,
            #[cfg(target_os = "macos")]
            trash_questions: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            trash_tickets: 0,
            #[cfg(target_os = "macos")]
            trash_batches: Vec::new(),
            #[cfg(all(test, target_os = "macos"))]
            trash_asked: Vec::new(),
            #[cfg(all(test, target_os = "macos"))]
            trash_notes: Vec::new(),
            #[cfg(all(test, target_os = "macos"))]
            trash_landed: Vec::new(),
            storage_drafts: Default::default(),
            storage_editing: None,
            storage_errors: Default::default(),
            default_app: None,
            default_app_status: None,
            combine_dialog: None,
            next_combine_id: 0,
            system_animations: true,
            keyboard_rtl: None,
            focused: None,
            focus_order: Vec::new(),
            agents: agents::Agents::default(),
            settings_tab: settings_view::SettingsTab::default(),
            shortcut_editor: shortcut_editor::Editor::default(),
            more_reading_options: false,
            accent_picker: None,
            model_form: assistant::ModelForm::default(),
            notices_seen: BTreeMap::new(),
        };
        // The first picture already moves, or does not, as the settings say.
        ui::motion::set_reduced(prev.motion_off());
        prev
    }

    fn reload_omarchy(&mut self) {
        self.omarchy = self.omarchy_dir.as_deref().and_then(omarchy::load);
        self.refresh_theme();
    }

    /// Rebuilds the M3 scheme after a setting, the system mode or the
    /// Omarchy theme changed.
    fn refresh_theme(&mut self) {
        let (seed, dark) = theme_choice(
            &self.settings,
            self.omarchy.as_ref(),
            self.system_accent,
            self.system_mode == iced::theme::Mode::Dark,
        );
        let cove = self.settings.color_choice() == settings::ColorChoice::Cove;
        let tone = match self.settings.cove_tone {
            settings::CoveTone::WarmCream => ui::scheme::CoveTone::WarmCream,
            settings::CoveTone::SoftStone => ui::scheme::CoveTone::SoftStone,
        };
        self.theme = ui::scheme::theme_with_tone("Cove".to_owned(), seed, dark, cove, tone);
    }

    #[cfg(test)]
    fn open_images(&mut self, files: Vec<(PathBuf, Source)>) -> Task<Message> {
        self.open_images_in(files, None).1
    }

    fn prepare_images(
        &mut self,
        files: Vec<(PathBuf, Source)>,
    ) -> (ImageWindow, Task<image_window::Message>) {
        // Two different openings may later visit the same folder neighbor.
        self.has_linked_views |= self.windows.values().flat_map(|w| &w.tabs).any(|tab| {
            matches!(&tab.content, Content::Document(d) if d.images.is_some())
        });
        let (mut images, loading) = ImageWindow::open(files);
        images.set_color_prefs(self.color_prefs());
        if let Some(tools) = self.settings.markup_tools {
            images.set_markup_tools(tools);
        }
        images.set_split_orientation_pref(self.settings.split_orientation);
        images.reading.speed = self.settings.scroll_speed;
        images.reading.mode = self.settings.linked_scroll_mode;
        images.set_laser_prefs(
            self.settings.laser_color,
            self.settings.laser_tail,
            self.settings.laser_gravity,
            self.settings.laser_trail_duration,
            self.settings.laser_size,
        );
        images.set_recent_files(self.recent_menu_entries());
        (images, loading)
    }

    fn open_images_in(
        &mut self,
        files: Vec<(PathBuf, Source)>,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        let path = files[0].0.clone();
        let (images, loading) = self.prepare_images(files);
        let (id, opened) = self.insert_document(
            Content::Document(Document {
                path,
                kind: Ok(None),
                pdf: None,
                images: Some(Box::new(images)),
                markdown: None,
            }),
            target,
        );
        (
            id,
            Task::batch([
                opened,
                loading.map(move |message| Message::Image(id, message)),
            ]),
        )
    }

    fn markdown_mut(&mut self, id: DocId) -> Option<&mut MarkdownWindow> {
        match &mut self.tab_mut(id)?.content {
            Content::Document(document) => document.markdown.as_deref_mut(),
            _ => None,
        }
    }

    fn images_mut(&mut self, id: DocId) -> Option<&mut ImageWindow> {
        match &mut self.tab_mut(id)?.content {
            Content::Document(document) => document.images.as_deref_mut(),
            _ => None,
        }
    }

    fn with_images(
        &mut self,
        id: DocId,
        run: impl FnOnce(&mut ImageWindow) -> Task<image_window::Message>,
    ) -> Task<Message> {
        let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) else {
            return Task::none();
        };
        match document.images.as_deref_mut() {
            Some(images) => {
                let task = run(images).map(move |message| Message::Image(id, message));
                if !images.paths().any(|path| path == document.path.as_path()) {
                    document.path = images.current_path().to_path_buf();
                }
                let started = images.take_drag_started();
                let closing = images.take_closing();
                if started {
                    self.drag_origin = Some(id);
                    self.drag_whole = self.title_press.take() == Some(id);
                }
                if closing {
                    Task::batch([
                        task,
                        match self.close_prompts.remove(&id) {
                            Some(Scope::Window(window)) => self.begin_close(window, Some(id)),
                            _ => self.begin_tab_close(id, true),
                        },
                    ])
                } else {
                    task
                }
            }
            None => Task::none(),
        }
    }

    /// How far window `id`'s file is from holding every edit it shows.
    fn save_state(&self, id: DocId) -> SaveState {
        let Some(Content::Document(document)) = self.tab(id).map(|tab| &tab.content) else {
            return SaveState::Saved;
        };
        if let Some(pdf) = &document.pdf {
            return pdf.save_state();
        }
        if let Some(md) = &document.markdown {
            if md.is_saving() {
                return SaveState::Saving;
            }
            return if !md.has_unsaved_edits() {
                SaveState::Saved
            } else if md.save_failed() {
                SaveState::Failed
            } else {
                SaveState::Owed
            };
        }
        document
            .images
            .as_ref()
            .map_or(SaveState::Saved, |images| images.save_state())
    }

    /// Asks window `id` to write every edit it holds now.
    fn start_saving(&mut self, id: DocId) -> Task<Message> {
        let pdf = self.with_pdf(id, PdfWindow::save_everything);
        let images = match self.images_mut(id) {
            Some(images) => images
                .flush()
                .map(move |message| Message::Image(id, message)),
            None => Task::none(),
        };
        let markdown = match self.markdown_mut(id) {
            Some(md) if md.has_unsaved_edits() && !md.is_saving() => md
                .update(markdown::Message::SaveEdit)
                .map(move |message| Message::Markdown(id, message)),
            _ => Task::none(),
        };
        Task::batch([pdf, images, markdown])
    }

    fn begin_close(&mut self, id: window::Id, confirmed: Option<DocId>) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        if window.closing_native || self.quitting || self.system_terminating {
            return Task::none();
        }
        let scope = Scope::Window(id);
        if let Some(doc) = confirmed {
            window.confirmed_photo_closes.push(doc);
        } else {
            window.confirmed_photo_closes.clear();
        }
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        let confirmed = window.confirmed_photo_closes.clone();
        self.close_prompts.retain(|_, pending| *pending != scope);
        if let Some(doc) = docs
            .iter()
            .copied()
            .find(|doc| !confirmed.contains(doc) && self.photo_close_prompt(*doc))
        {
            self.closing.retain(|_, wait| wait.scope != scope);
            self.close_prompts.insert(doc, scope);
            return self.focus_doc(doc);
        }
        self.windows
            .get_mut(&id)
            .unwrap()
            .confirmed_photo_closes
            .clear();
        Task::batch(docs.into_iter().map(|doc| self.wait_for_close(doc, scope)))
    }

    fn begin_tab_close(&mut self, doc: DocId, confirmed: bool) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = &self.windows[&id];
        if window.closing_native || self.quit_in_progress() || self.closing.contains_key(&doc) {
            return Task::none();
        }
        if window.tabs.len() == 1 {
            return self.begin_close(id, confirmed.then_some(doc));
        }
        if !confirmed && self.photo_close_prompt(doc) {
            self.close_prompts.insert(doc, Scope::Tab);
            return self.focus_doc(doc);
        }
        self.wait_for_close(doc, Scope::Tab)
    }

    fn remove_saved_tab(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, index)) = self.locate(doc) else {
            return Task::none();
        };
        if self.windows[&id].tabs.len() > 1 {
            self.remember_closed(id, Some(index));
            self.session.forget_tab(doc);
        }
        let window = self.windows.get_mut(&id).unwrap();
        self.closing.remove(&doc);
        if window.tabs.len() == 1 {
            window.closing_native = true;
            return window::close(id);
        }
        let changed = index == window.active;
        window.tabs.remove(index);
        window.strip.forget(doc);
        if index < window.active || (changed && index == window.tabs.len()) {
            window.active -= 1;
        }
        let active = window.active;
        window.tabs[active].set_pointer_inside(window.pointer_inside);
        window.tabs[active].set_pdf_active(true);
        window.strip.show_active();
        self.doc_gone(doc);
        self.close_prompts.remove(&doc);
        #[cfg(target_os = "macos")]
        if changed {
            return self.sync_title_bar(id, false);
        }
        Task::none()
    }

    fn photo_close_prompt(&mut self, doc: DocId) -> bool {
        self.images_mut(doc)
            .is_some_and(|images| !images.request_close())
            || self.markdown_mut(doc).is_some_and(|md| !md.request_close())
    }

    fn wait_for_close(&mut self, doc: DocId, scope: Scope) -> Task<Message> {
        #[cfg(target_os = "macos")]
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.cancel_customizing();
            pdf.cancel_name_popover_if_not_renaming();
        }
        if let Some(path) = self
            .pdf_mut(doc)
            .map(|pdf| pdf.path().to_path_buf())
            .or_else(|| self.markdown_mut(doc).map(|md| md.path().to_path_buf()))
        {
            self.flush_place(doc, &path);
        }
        let saving = self.start_saving(doc);
        self.close_waits += 1;
        let ticket = self.close_waits;
        self.closing.insert(doc, CloseWait { ticket, scope });
        let limit = Task::perform(
            prev::image::editor::delay(CLOSE_WAIT),
            move |_| Message::CloseWaitOver(doc, ticket),
        );
        Task::batch([saving, limit])
    }

    /// Recheck writes for each document, and close a native window only
    /// when every tab in its close request has saved.
    fn settle_closing(&mut self, confirm_system_quit: bool) -> Task<Message> {
        if confirm_system_quit {
            self.system_quit_check_queued = false;
        }
        if self.closing.is_empty() && !self.quit_in_progress() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        let mut ready_windows = std::collections::BTreeSet::new();
        let mut ready_tabs = Vec::new();
        let docs: Vec<_> = self.closing.keys().copied().collect();
        for doc in docs {
            let Some(scope) = self.closing.get(&doc).map(|wait| wait.scope) else {
                continue;
            };
            if self.tab(doc).is_none() {
                self.closing.remove(&doc);
                continue;
            }
            match self.save_state(doc) {
                SaveState::Saved => match scope {
                    Scope::Quit => {
                        self.closing.remove(&doc);
                    }
                    Scope::Window(id) => {
                        ready_windows.insert(id);
                    }
                    Scope::Tab => ready_tabs.push(doc),
                },
                SaveState::Owed => tasks.push(self.start_saving(doc)),
                SaveState::Saving => {}
                SaveState::Failed => {
                    let was_quitting = self.quit_in_progress();
                    self.stop_closing(doc);
                    self.ask_unsaved(doc);
                    tasks.push(self.focus_doc(doc));
                    if was_quitting {
                        return Task::batch(tasks);
                    }
                }
            }
        }
        for doc in ready_tabs {
            tasks.push(self.remove_saved_tab(doc));
        }
        for id in ready_windows {
            if self.windows[&id].tabs.iter().all(|tab| {
                self.closing
                    .get(&tab.id)
                    .is_some_and(|wait| wait.scope == Scope::Window(id))
                    && self.save_state(tab.id) == SaveState::Saved
            }) {
                self.closing
                    .retain(|_, wait| wait.scope != Scope::Window(id));
                self.windows.get_mut(&id).unwrap().closing_native = true;
                tasks.push(window::close(id));
            }
        }
        if self.quit_in_progress() && self.closing.is_empty() {
            // A tab that finished early may have received more input.
            let mut still_saving = Vec::new();
            for doc in self.all_docs() {
                if self.photo_close_prompt(doc) {
                    self.cancel_quit();
                    tasks.push(self.focus_doc(doc));
                    return Task::batch(tasks);
                }
                match self.save_state(doc) {
                    SaveState::Saved => {}
                    SaveState::Owed | SaveState::Saving => still_saving.push(doc),
                    SaveState::Failed => {
                        self.cancel_quit();
                        self.ask_unsaved(doc);
                        tasks.push(self.focus_doc(doc));
                        return Task::batch(tasks);
                    }
                }
            }
            if !still_saving.is_empty() {
                tasks.extend(
                    still_saving
                        .into_iter()
                        .map(|doc| self.wait_for_close(doc, Scope::Quit)),
                );
            } else if self.system_terminating {
                if self.pending_saves == 0 {
                    if confirm_system_quit {
                        #[cfg(target_os = "macos")]
                        tasks.push(self.trash_before_quit());
                        prev::drag::clean_up();
                        self.finish_session();
                        self.reply_to_system_quit(true);
                    } else if !self.system_quit_check_queued {
                        // A clean window can still have a text-input message
                        // behind the quit or save result in Iced's batch.
                        self.system_quit_check_queued = true;
                        tasks.push(Task::done(Message::SystemQuitReady(
                            self.system_quit_ticket,
                        )));
                    }
                }
            } else if self.pending_saves == 0 {
                // Files confirmed for the Trash as Cove quit move now,
                // their edits written.
                #[cfg(target_os = "macos")]
                tasks.push(self.trash_before_quit());
                self.finish_session();
                self.quitting = false;
                prev::drag::clean_up();
                tasks.push(quit());
            }
        }
        Task::batch(tasks)
    }

    /// File > Share chose a service for the front window's file: its
    /// edits are written first, text being typed included, and the file
    /// handed over once they are ([`Self::settle_share`]).
    #[cfg(target_os = "macos")]
    fn save_for_share(&mut self) -> Task<Message> {
        let pending = prev::share_macos::pending_path();
        let doc = pending.as_deref().map_or_else(
            || self.focused.and_then(|id| self.active(id)),
            |path| self.tab_showing(path),
        );
        let Some((id, path)) = doc.and_then(|id| {
            let shown = self.tab(id)?.content.share_path(false)?;
            let path = pending.as_deref().unwrap_or(shown);
            Some((id, path.to_path_buf()))
        }) else {
            prev::share_macos::drop_pending();
            return Task::none();
        };
        let saving = self.start_saving(id);
        self.close_waits += 1;
        let wait = self.close_waits;
        self.share_wait = Some(ShareWait {
            doc: id,
            requested_path: path.clone(),
            path,
            ticket: wait,
            checking_disk: false,
        });
        let limit = Task::perform(
            prev::image::editor::delay(CLOSE_WAIT),
            move |_| Message::ShareWaitOver(id, wait),
        );
        Task::batch([saving, limit])
    }

    /// Once the window File > Share waits for has written its edits, the
    /// file goes to the service chosen, if Share still permits it; if a
    /// write failed, nothing is shared and the window says why.
    #[cfg(target_os = "macos")]
    fn settle_share(&mut self) -> Task<Message> {
        let Some(wait) = &self.share_wait else {
            return Task::none();
        };
        let id = wait.doc;
        let ticket = wait.ticket;
        let checking_disk = wait.checking_disk;
        if self.tab(id).is_none() {
            self.share_wait = None;
            prev::share_macos::drop_pending();
            return Task::none();
        }
        match self.save_state(id) {
            SaveState::Saved => {
                if checking_disk {
                    return Task::none();
                }
                let path = wait.path.clone();
                if let Some(pdf) = self.pdf_mut(id) {
                    let Some(document) = pdf.document() else {
                        self.share_wait = None;
                        prev::share_macos::drop_pending();
                        return Task::none();
                    };
                    let check = document.disk_matches_opened();
                    let edits = pdf.edits();
                    self.share_wait.as_mut().unwrap().checking_disk = true;
                    return Task::perform(
                        async move { check.await.unwrap_or(false) },
                        move |matches| {
                            Message::ShareDiskChecked(id, ticket, edits, path.clone(), matches)
                        },
                    );
                }
                self.finish_share();
                Task::none()
            }
            SaveState::Owed => self.start_saving(id),
            SaveState::Saving => Task::none(),
            SaveState::Failed => {
                self.share_wait = None;
                prev::share_macos::drop_pending();
                Task::none()
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn finish_share(&mut self) {
        let Some(wait) = self.share_wait.take() else {
            return;
        };
        let permitted = self.tab(wait.doc).is_some_and(|tab| {
            let Content::Document(doc) = &tab.content else {
                return false;
            };
            if tab.content.share_path(false) != Some(wait.path.as_path()) {
                return false;
            }
            let status = match (&doc.pdf, &doc.images, &doc.markdown) {
                (Some(pdf), _, _) => pdf.share_status(),
                (_, Some(images), _) => images.share_status(),
                (_, _, Some(md)) => md.share_status(),
                _ => Default::default(),
            };
            status.permits(wait.path.is_file())
        });
        if permitted {
            prev::share_macos::share_pending(&wait.requested_path, &wait.path);
        } else {
            prev::share_macos::drop_pending();
        }
    }

    /// Window `id` asks whether to close without the edits it could not
    /// write.
    fn ask_unsaved(&mut self, id: DocId) {
        let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) else {
            return;
        };
        if let Some(pdf) = document.pdf.as_mut() {
            pdf.ask_unsaved();
        }
        if let Some(images) = document.images.as_mut() {
            images.ask_unsaved();
        }
        if let Some(md) = document.markdown.as_mut() {
            md.request_close();
        }
    }

    /// Window `id` stays open: it stops waiting to close, and a quit
    /// under way stops, leaving every window open.
    fn stop_closing(&mut self, doc: DocId) {
        if let Some(CloseWait {
            scope: Scope::Window(id),
            ..
        }) = self.closing.remove(&doc)
        {
            self.closing
                .retain(|_, wait| wait.scope != Scope::Window(id));
        }
        if self.quit_in_progress() {
            self.cancel_quit();
        }
    }

    fn quit_in_progress(&self) -> bool {
        self.quitting || self.system_terminating
    }

    fn cancel_quit(&mut self) {
        self.quitting = false;
        self.closing.clear();
        if self.system_terminating {
            self.reply_to_system_quit(false);
        }
    }

    fn reply_to_system_quit(&mut self, should_terminate: bool) {
        self.system_terminating = false;
        self.system_quit_check_queued = false;
        #[cfg(all(target_os = "macos", not(test)))]
        winit::platform::termination::reply(should_terminate);
        #[cfg(all(test, target_os = "macos"))]
        self.system_quit_replies.push(should_terminate);
        #[cfg(not(target_os = "macos"))]
        let _ = should_terminate;
    }

    #[cfg(target_os = "macos")]
    fn system_quit_requested(&mut self) -> Task<Message> {
        // A native request received inside a blocking menu is already
        // vetoed by winit before Iced regains control of the event loop.
        #[cfg(not(test))]
        if !winit::platform::termination::is_pending() {
            return Task::none();
        }
        if self.system_terminating {
            return Task::none();
        }
        self.system_terminating = true;
        self.quitting = false;
        self.close_waits += 1;
        let ticket = self.close_waits;
        self.system_quit_ticket = ticket;
        let saving = self.begin_quit();
        if !self.system_terminating {
            return saving;
        }
        let limit = Task::perform(
            prev::image::editor::delay(CLOSE_WAIT),
            move |_| Message::SystemQuitWaitOver(ticket),
        );
        Task::batch([saving, limit])
    }

    fn close_wait_over(&mut self, id: DocId) -> Task<Message> {
        self.stop_closing(id);
        if let Some(tab) = self.tab_mut(id) {
            tab.notice = Some(prev::fl!("app-still-saving"));
        }
        self.focus_doc(id)
    }

    /// Quit: windows with markup that would be lost ask first; otherwise
    /// every window's edits are written, and prev ends once they are.
    fn quit_when_saved(&mut self) -> Task<Message> {
        if self.system_terminating {
            return Task::none();
        }
        self.begin_quit()
    }

    fn begin_quit(&mut self) -> Task<Message> {
        let docs = self.all_docs();
        // Preserve the prompts on every photo window with unexported edits.
        let mut first = None;
        for &doc in &docs {
            if self.photo_close_prompt(doc) {
                self.close_prompts.insert(doc, Scope::Quit);
                first.get_or_insert(doc);
            }
        }
        if let Some(first) = first {
            self.cancel_quit();
            return self.focus_doc(first);
        }
        self.quitting = !self.system_terminating;
        Task::batch(
            docs.into_iter()
                .map(|doc| self.wait_for_close(doc, Scope::Quit)),
        )
    }

    #[cfg(test)]
    fn open_document(&mut self, path: PathBuf) -> Task<Message> {
        let path = prev_store::paths::canonical(&path);
        if let Some(id) = self.tab_showing(&path) {
            #[cfg(target_os = "macos")]
            if self.checked_open.take().is_some() {
                self.warn_preview(id);
            }
            return self.focus_doc(id);
        }
        let kind = filetype::detect_path(&path).map_err(|error| error.to_string());
        self.open_file_in(path, kind, None).1
    }

    fn prepare_pdf(&mut self, path: &Path) -> (PdfWindow, Task<pdf_window::Message>) {
        let (mut pdf, opening) = PdfWindow::open(path.to_path_buf());
        if self.places.enabled() {
            pdf.restore_reading_place(self.places.get_or_folder_zoom(path));
        }
        self.configure_pdf(&mut pdf);
        (pdf, opening)
    }

    fn configure_pdf(&self, pdf: &mut PdfWindow) {
        pdf.set_markup_tools(self.settings.markup_tools.unwrap_or_default());
        pdf.set_color_prefs(self.color_prefs());
        let _ = pdf.set_live_text_enabled(self.settings.live_text_ocr);
        pdf.set_selection_pill_enabled(self.settings.selection_pill);
        pdf.set_split_orientation_pref(self.settings.split_orientation);
        let _ = pdf.set_width_margins(self.settings.width_margins);
        pdf.reading.speed = self.settings.scroll_speed;
        pdf.reading.mode = self.settings.linked_scroll_mode;
        pdf.set_laser_prefs(
            self.settings.laser_color,
            self.settings.laser_tail,
            self.settings.laser_gravity,
            self.settings.laser_trail_duration,
            self.settings.laser_size,
        );
        pdf.set_recent_files(self.recent_menu_entries());
        #[cfg(target_os = "macos")]
        pdf.set_toolbar_settings(&self.settings);
    }

    fn prepare_markdown(&mut self, path: &Path) -> (MarkdownWindow, Task<markdown::Message>) {
        let (mut document, loading) = MarkdownWindow::open(path.to_path_buf());
        if self.places.enabled()
            && let Some(place) = self.places.get(path)
        {
            document.restore_outline(
                place.sidebar == Some(prev_store::places::SavedSidebar::Outline),
            );
        }
        document.set_reading_preferences(
            self.settings.markdown_text_size,
            self.settings.markdown_full_width,
        );
        document.set_selection_pill_enabled(self.settings.selection_pill);
        document.set_split_orientation_pref(self.settings.split_orientation);
        document.reading.speed = self.settings.scroll_speed;
        document.reading.mode = self.settings.linked_scroll_mode;
        document.set_laser_prefs(
            self.settings.laser_color,
            self.settings.laser_tail,
            self.settings.laser_gravity,
            self.settings.laser_trail_duration,
            self.settings.laser_size,
        );
        document.set_recent_files(self.recent_menu_entries());
        (document, loading)
    }

    fn open_file_in(
        &mut self,
        path: PathBuf,
        kind: Result<Option<FileKind>, String>,
        target: Option<window::Id>,
    ) -> (DocId, Task<Message>) {
        if matches!(kind, Ok(Some(FileKind::Pdf))) {
            let (pdf, opening) = self.prepare_pdf(&path);
            let (id, opened) = self.insert_document(
                Content::Document(Document {
                    path,
                    kind,
                    pdf: Some(Box::new(pdf)),
                    images: None,
                    markdown: None,
                }),
                target,
            );
            return (
                id,
                Task::batch([
                    opened,
                    opening.map(move |message| Message::Pdf(id, message)),
                ]),
            );
        }
        if matches!(kind, Ok(Some(FileKind::Markdown))) {
            let (document, loading) = self.prepare_markdown(&path);
            let (id, opened) = self.insert_document(
                Content::Document(Document {
                    path,
                    kind,
                    pdf: None,
                    images: None,
                    markdown: Some(Box::new(document)),
                }),
                target,
            );
            return (
                id,
                Task::batch([
                    opened,
                    loading.map(move |message| Message::Markdown(id, message)),
                ]),
            );
        }
        self.insert_document(
            Content::Document(Document {
                path,
                kind,
                pdf: None,
                images: None,
                markdown: None,
            }),
            target,
        )
    }

    fn pdf_mut(&mut self, id: DocId) -> Option<&mut PdfWindow> {
        match &mut self.tab_mut(id)?.content {
            Content::Document(document) => document.pdf.as_deref_mut(),
            _ => None,
        }
    }

    /// Runs a PDF window update and applies the window changes it asks for.
    fn with_pdf(
        &mut self,
        id: DocId,
        run: impl FnOnce(&mut PdfWindow) -> Task<pdf_window::Message>,
    ) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        let task = run(pdf).map(move |message| Message::Pdf(id, message));
        let place = pdf.take_reading_place_change();
        let started = pdf.take_drag_started();
        let effects = pdf.take_effects();
        if started {
            self.drag_origin = Some(id);
            self.drag_whole = self.title_press.take() == Some(id);
        }
        let effect_tasks: Vec<Task<Message>> = effects
            .into_iter()
            .map(|effect| match effect {
                Effect::EnterFullscreen => self.set_fullscreen(window, Some(true)),
                Effect::LeaveFullscreen => self.set_fullscreen(window, Some(false)),
                Effect::Quit if !self.system_terminating => quit(),
                Effect::Quit => Task::none(),
                Effect::Open(paths) => self.open_from(paths, OpenFrom::Window(window)),
                Effect::ToSidebar(_) => Task::none(),
            })
            .collect();
        let place = place.map_or_else(Task::none, |place| self.schedule_place(id, place));
        Task::batch([task, place].into_iter().chain(effect_tasks))
    }

    fn tab_showing(&self, path: &Path) -> Option<DocId> {
        showing_with_rename_match(&self.windows, path, |target| {
            target == path
                || prev_store::paths::canonical(target) == prev_store::paths::canonical(path)
        })
    }

    fn new_tab(&mut self, content: Content) -> Tab {
        let id = DocId(self.next_doc);
        self.next_doc = self
            .next_doc
            .checked_add(1)
            .expect("document IDs exhausted");
        Tab {
            id,
            content,
            notice: None,
            #[cfg(target_os = "macos")]
            preview_open: None,
            #[cfg(target_os = "macos")]
            preview_notice: None,
            assistant: None,
        }
    }

    fn locate(&self, doc: DocId) -> Option<(window::Id, usize)> {
        self.windows.iter().find_map(|(&id, window)| {
            window
                .tabs
                .iter()
                .position(|tab| tab.id == doc)
                .map(|index| (id, index))
        })
    }

    fn tab(&self, doc: DocId) -> Option<&Tab> {
        let (id, index) = self.locate(doc)?;
        Some(&self.windows[&id].tabs[index])
    }

    fn tab_mut(&mut self, doc: DocId) -> Option<&mut Tab> {
        let (id, index) = self.locate(doc)?;
        Some(&mut self.windows.get_mut(&id)?.tabs[index])
    }

    fn active(&self, id: window::Id) -> Option<DocId> {
        Some(self.windows.get(&id)?.active_tab().id)
    }

    #[cfg(test)]
    fn doc(&self, id: window::Id) -> DocId {
        self.active(id).expect("window has an active tab")
    }

    fn all_docs(&self) -> Vec<DocId> {
        self.windows
            .values()
            .flat_map(|window| &window.tabs)
            .map(|tab| tab.id)
            .collect()
    }

    fn strip_action(&mut self, id: window::Id, message: tabs::StripMessage) -> Task<Message> {
        use tabs::StripMessage;
        let doc = match &message {
            StripMessage::Select(doc)
            | StripMessage::Close(doc)
            | StripMessage::Context(doc, _)
            | StripMessage::PlusHover(doc)
            | StripMessage::PlusTogglePin(doc)
            | StripMessage::PlusClose(doc)
            | StripMessage::OpenRecent(doc, _)
            | StripMessage::OpenFinder(doc)
            | StripMessage::Scroll(doc, _)
            | StripMessage::DragOut { doc, .. }
            | StripMessage::Reorder { doc, .. }
            | StripMessage::Carry { doc, .. } => *doc,
        };
        if self.locate(doc).is_none_or(|(owner, _)| owner != id)
            || self.keyboard_layer(id, &self.windows[&id]) != KeyboardLayer::Reader
        {
            return Task::none();
        }
        match message {
            StripMessage::Select(_) => {
                let kept = self.windows.get_mut(&id).and_then(|window| {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                    window.strip.kept_scroll.take()
                });
                let task = self.select(id, doc);
                // A tab pressed wholly in view: the row stays where it
                // was, the tab under the pointer (wish 171).
                if let Some((pressed, scroll)) = kept
                    && pressed == doc
                    && let Some(window) = self.windows.get_mut(&id)
                {
                    window.strip.scroll = scroll;
                    window.strip.follow_active = false;
                }
                task
            }
            StripMessage::Close(_) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                }
                self.begin_tab_close(doc, false)
            }
            StripMessage::PlusHover(_) => {
                if let Some(window) = self.windows.get_mut(&id)
                    && window.active_tab().id == doc
                    && window.strip.plus_menu == tabs::PlusMenu::Closed
                {
                    window.strip.plus_menu = tabs::PlusMenu::Hover;
                }
                Task::none()
            }
            StripMessage::PlusTogglePin(_) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = match window.strip.plus_menu {
                        tabs::PlusMenu::Pinned => tabs::PlusMenu::Closed,
                        tabs::PlusMenu::Closed | tabs::PlusMenu::Hover => tabs::PlusMenu::Pinned,
                    };
                }
                Task::none()
            }
            StripMessage::PlusClose(_) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                }
                Task::none()
            }
            StripMessage::OpenRecent(_, path) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                }
                self.open_paths(vec![path])
            }
            StripMessage::OpenFinder(_) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.strip.plus_menu = tabs::PlusMenu::Closed;
                }
                self.perform(doc, Action::NewTab)
            }
            StripMessage::DragOut { from, to, .. } => self.drag_tab_out(id, doc, from, to),
            StripMessage::Reorder { to, .. } => self.reorder_tab(doc, to),
            StripMessage::Carry { at, grab, .. } => self.carry_tab(id, doc, at, grab),
            StripMessage::Scroll(_, offset) => {
                if self.active(id) == Some(doc) {
                    let strip = &mut self.windows.get_mut(&id).unwrap().strip;
                    strip.scroll = offset;
                    strip.follow_active = false;
                }
                Task::none()
            }
            StripMessage::Context(_, _at) => {
                #[cfg(target_os = "macos")]
                if let Some(window) = self.windows.get_mut(&id) {
                    window.menu = Some(WindowMenu {
                        at: _at,
                        target: WindowMenuTarget::Tab(doc),
                    });
                }
                Task::none()
            }
        }
    }

    /// The open Start or tab menu over `body`, drawn as the readers' are.
    #[cfg(target_os = "macos")]
    fn window_menu_view<'a>(
        &'a self,
        id: window::Id,
        window: &'a Window,
        body: Element<'a, Message>,
    ) -> Element<'a, Message> {
        use ui::reading::ContextRow;
        let item = |icon, label: String, hint: Option<String>, pick: Option<WindowPick>| ContextRow::Item {
            icon,
            label,
            hint: hint.unwrap_or_default(),
            message: pick.map(|pick| Message::WindowMenu(id, Some(pick))),
        };
        let rows = move || match window.menu.as_ref().map(|menu| &menu.target) {
            Some(WindowMenuTarget::Start(_)) => vec![
                item(Icon::FileOpen, prev::fl!("app-start-menu-open"), None, Some(WindowPick::Open)),
                item(
                    Icon::FolderOpen,
                    prev::fl!("app-start-menu-reveal"),
                    shortcuts::label(Action::RevealInFinder),
                    Some(WindowPick::Reveal),
                ),
                ContextRow::Divider,
                item(Icon::Remove, prev::fl!("app-start-menu-remove"), None, Some(WindowPick::Remove)),
                item(Icon::Delete, "Move to Trash".to_owned(), None, Some(WindowPick::Trash)),
            ],
            Some(WindowMenuTarget::Tab(doc)) => vec![
                item(
                    Icon::Close,
                    prev::fl!("menu-close-tab"),
                    shortcuts::label(Action::CloseWindow),
                    (!self.closing.contains_key(doc)).then_some(WindowPick::CloseTab),
                ),
                item(
                    Icon::Stacks,
                    prev::fl!("menu-close-other-tabs"),
                    None,
                    (window.tabs.len() > 1).then_some(WindowPick::CloseOtherTabs),
                ),
            ],
            None => Vec::new(),
        };
        ui::reading::context_menu(
            body,
            window.menu.as_ref().map(|menu| menu.at),
            rows,
            220.,
            Message::WindowMenu(id, None),
        )
    }

    /// Runs the command chosen from a window's Start or tab menu, which
    /// then closes, through the same steps as the keys and menu bar.
    #[cfg(target_os = "macos")]
    fn window_menu_pick(&mut self, id: window::Id, pick: Option<WindowPick>) -> Task<Message> {
        use prev::recents_macos;
        let Some(menu) = self.windows.get_mut(&id).and_then(|window| window.menu.take()) else {
            return Task::none();
        };
        let Some(pick) = pick else {
            return Task::none();
        };
        let window = &self.windows[&id];
        match menu.target {
            WindowMenuTarget::Start(target) => {
                if window.settings_open || !matches!(window.active_tab().content, Content::Start(_)) {
                    return Task::none();
                }
                match pick {
                    WindowPick::Open => self.update_inner(target.open(id)),
                    WindowPick::Reveal => {
                        recents_macos::reveal(&target.path);
                        Task::none()
                    }
                    WindowPick::Remove => self.forget_recents(&[target.path]),
                    WindowPick::Trash => self.trash_from_start(id, Some(target.path)),
                    WindowPick::CloseTab | WindowPick::CloseOtherTabs => Task::none(),
                }
            }
            WindowMenuTarget::Tab(doc) => {
                // Only a tab still in this window.
                if !window.tabs.iter().any(|tab| tab.id == doc) {
                    return Task::none();
                }
                match pick {
                    WindowPick::CloseTab if !self.closing.contains_key(&doc) => {
                        self.begin_tab_close(doc, false)
                    }
                    WindowPick::CloseOtherTabs => {
                        let others: Vec<_> = window
                            .tabs
                            .iter()
                            .filter(|tab| tab.id != doc)
                            .map(|tab| tab.id)
                            .collect();
                        Task::batch(others.into_iter().map(|doc| self.begin_tab_close(doc, false)))
                    }
                    _ => Task::none(),
                }
            }
        }
    }

    fn select(&mut self, id: window::Id, doc: DocId) -> Task<Message> {
        let Some((owner, index)) = self.locate(doc) else {
            return Task::none();
        };
        if owner != id || self.active(id) == Some(doc) {
            return Task::none();
        }
        let Some(old) = self.active(id) else {
            return Task::none();
        };
        let settle = self.settle_leaving(old);
        let window = self.windows.get_mut(&id).unwrap();
        window.active_tab_mut().set_pdf_active(false);
        window.strip.plus_menu = tabs::PlusMenu::Closed;
        window.active = index;
        #[cfg(target_os = "macos")]
        window.selected_in_pair(old);
        // Returning to a photo lets the user edit it again. Its earlier
        // permission to discard markup cannot cover those later edits.
        window
            .confirmed_photo_closes
            .retain(|confirmed| *confirmed != doc);
        let fullscreen = window.fullscreen;
        let inside = window.pointer_inside;
        let tab = window.active_tab_mut();
        tab.set_fullscreen(fullscreen);
        tab.set_pointer_inside(inside);
        tab.set_pdf_active(true);
        window.strip.show_active();
        #[cfg(target_os = "macos")]
        let chrome = self.sync_title_bar(id, false);
        #[cfg(not(target_os = "macos"))]
        let chrome = Task::none();
        Task::batch([settle, chrome])
    }

    /// Settles tab `doc` as it stops being shown, by a switch to another
    /// tab or a move to another window: text being typed in it (a grade in
    /// a form field, a note) goes into the document, which saves it as
    /// usual, and gestures and popovers under way end.
    fn settle_leaving(&mut self, doc: DocId) -> Task<Message> {
        let pdf = self.with_pdf(doc, |pdf| {
            #[cfg(target_os = "macos")]
            pdf.cancel_name_popover_if_not_renaming();
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
            pdf.cancel_thumbnail_drag();
            pdf.drag_over(None);
            #[cfg(target_os = "macos")]
            pdf.toolbar_focus_lost();
            let commit = pdf.commit_typing();
            // Leaving the document turns Add Note off.
            Task::batch([commit, pdf.end_note_tool()])
        });
        let photo = self.with_images(doc, ImageWindow::settle_tab);
        let markdown = self.update_markdown(doc, MarkdownWindow::leave_tab);
        Task::batch([pdf, photo, markdown])
    }

    fn focus_doc(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        // A duplicate open or a recovery prompt must be visible when
        // the window comes forward, even if Settings covered it.
        if self.shortcut_editor.active() == Some(id) {
            self.shortcut_editor.cancel();
        }
        self.windows.get_mut(&id).unwrap().settings_open = false;
        Task::batch([self.select(id, doc), tools::bring_forward(id)])
    }

    fn focus_opened_doc(&mut self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = self.windows.get_mut(&id).unwrap();
        if window.native_open {
            return self.focus_doc(doc);
        }
        window.focus_on_open = true;
        self.select(id, doc)
    }

    /// The state of the start window `id`, if it is one.
    fn start_mut(&mut self, id: window::Id) -> Option<&mut start::Start> {
        match &mut self.windows.get_mut(&id)?.active_tab_mut().content {
            Content::Start(start) => Some(start),
            Content::Document(_) => None,
        }
    }

    /// Refreshes the recent files without waiting on the disk.
    #[cfg(target_os = "macos")]
    fn refresh_recent_files(&mut self) -> Task<Message> {
        // One slow look at the disk at a time: a drive that does not answer
        // holds a thread, and more looks would hold more. This one is
        // made once that one ends.
        if self.recent_slow {
            self.recent_again = true;
            return Task::none();
        }
        // The list comes from AppKit here; the files are looked for on
        // disk on a thread of their own, which a file on a sleeping or
        // network drive can hold up, and the list fills when the look is
        // done: the interface never waits for the disk.
        let paths = prev::recents_macos::recent_paths();
        self.recent_reads += 1;
        let read = self.recent_reads;
        let (found, arrived) = iced::futures::channel::oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("prev-recent-files".into())
            .spawn(move || {
                let (files, _) =
                    prev::recents_macos::start_paths(paths.into_iter(), prev::recents_macos::KEPT);
                let _ = found.send(files);
            });
        if spawned.is_err() {
            return Task::none();
        }
        self.recent_slow = true;
        Task::perform(arrived, move |found| {
            Message::RecentFilesRead(read, found.ok())
        })
    }

    /// Lists `files` in the start windows, starts the previews of the rows
    /// shown, and fits the windows' smallest size to the new count.
    #[cfg(target_os = "macos")]
    fn set_recent_files(&mut self, files: Vec<(PathBuf, std::fs::Metadata)>) -> Task<Message> {
        let before = self.recent_files.len();
        let on = self.previews_on();
        self.recent_files = files
            .into_iter()
            .map(|(path, metadata)| start::RecentFile::new(path, &metadata, on))
            .collect();
        self.recents_changed(before)
    }

    /// A confirmed move invalidates the old preview and menu command in
    /// every reader, even if the Start screen has never been opened.
    #[cfg(target_os = "macos")]
    fn renamed_recent(&mut self, id: DocId, old: &Path, new: PathBuf) -> Task<Message> {
        if let Some(tab) = self.tab_mut(id)
            && matches!(&tab.content, Content::Document(doc) if doc.shown_path() == new)
        {
            tab.preview_open = None;
        }
        if let Some(wait) = &mut self.share_wait
            && wait.doc == id && wait.path == old
        {
            wait.path = new.clone();
        }
        self.previews.forget(old);
        self.checking_clicks.remove(old);
        self.recent_files.retain(|entry| entry.path != old);
        if let Some(metadata) = prev::recents_macos::note_rename(old, &new) {
            self.opened_recents(vec![start::RecentFile::new(
                new,
                &metadata,
                self.previews_on(),
            )])
        } else {
            self.broadcast_recent_files();
            self.refresh_recent_files()
        }
    }

    /// Keep the readers' Open submenus current even when Start is closed.
    /// A list already on its way may predate these opens. Let it finish,
    /// then use the existing one-at-a-time refresh to fill any older rows.
    #[cfg(target_os = "macos")]
    fn opened_recents(&mut self, opened: Vec<start::RecentFile>) -> Task<Message> {
        if opened.is_empty() {
            return Task::none();
        }
        let before = self.recent_files.len();
        for file in opened {
            self.recent_files.retain(|old| old.path != file.path);
            self.recent_files.insert(0, file);
            self.recent_files.truncate(prev::recents_macos::KEPT);
        }
        if self.recent_slow {
            self.recent_reads += 1;
            self.recent_again = true;
        }
        self.recents_changed(before)
    }

    #[cfg(target_os = "macos")]
    fn recents_changed(&mut self, before: usize) -> Task<Message> {
        if self.previews_on() {
            self.previews.retain_tiles(&self.recent_files);
        }
        let arrived = before == 0 && !self.recent_files.is_empty();
        let kinds = &self.recent_files;
        for window in self.windows.values_mut() {
            if let Content::Start(start) = &mut window.active_tab_mut().content {
                if !kinds.is_empty() {
                    start.cleared_here = false;
                }
                if !start::kind_present(kinds, start.kind) {
                    start.kind = start::Kind::All;
                    start.selected = None;
                    start.picked.clear();
                }
            }
        }
        self.broadcast_recent_files();
        self.start_generation += 1;
        let changed = Task::batch([self.make_previews(), self.fit_start_min_sizes(before)]);
        if arrived {
            Task::batch([
                changed,
                Task::batch(
                    self.start_windows()
                        .into_iter()
                        .map(|id| self.focus_start(id, false)),
                ),
            ])
        } else {
            changed
        }
    }

    /// ⌘F on Start: the person asked for the filter, so besides focusing
    /// it and selecting its text, it shows its 2 pt ring.
    fn find_on_start(&mut self, id: window::Id) -> Task<Message> {
        if let Some(start) = self.start_mut(id) {
            start.search_engaged = true;
        }
        self.focus_start(id, true)
    }

    fn focus_start(&self, id: window::Id, select_all: bool) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        if window.settings_open || self.recent().is_empty() {
            return Task::none();
        }
        let Content::Start(start) = &window.active_tab().content else {
            return Task::none();
        };
        if select_all {
            start
                .focus()
                .chain(iced::widget::operation::select_all(start.search.clone()))
        } else {
            start.focus()
        }
    }

    fn start_escape(&mut self, id: window::Id) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
        {
            return Task::none();
        }
        match &window.active_tab().content {
            // Escape lets go of files picked first (wish 173).
            Content::Start(start) if start.picked.len() > 1 => {
                let start = self.start_mut(id).unwrap();
                start.picked.clear();
                Task::none()
            }
            Content::Start(start) if !start.query.is_empty() => {
                self.update_inner(Message::StartQuery(id, String::new()))
            }
            Content::Start(start) if start.kind != start::Kind::All => {
                self.update_inner(Message::StartKind(id, start::Kind::All))
            }
            _ => Task::none(),
        }
    }

    #[cfg(target_os = "macos")]
    fn clear_start_recents(&mut self, origin: Option<window::Id>) -> Task<Message> {
        self.forget_reading_places();
        let interrupted = self.session.checking() && self.windows.is_empty();
        self.clear_session_history();
        self.recent_reads += 1;
        for (&id, window) in &mut self.windows {
            if let Content::Start(start) = &mut window.active_tab_mut().content {
                *start = start::Start {
                    cleared_here: origin == Some(id),
                    ..start::Start::default()
                };
            }
        }
        let clear = self.set_recent_files(Vec::new());
        if interrupted && self.open_batches.is_empty() && !self.quit_in_progress() {
            return Task::batch([clear, self.new_start_window()]);
        }
        clear
    }

    /// Whether the Settings switch for previews of recent files is on.
    /// Off, the start window's rows have no preview keys, nothing in the
    /// preview module runs, and a row opens its file at once.
    fn previews_on(&self) -> bool {
        self.recent_previews
    }

    /// Whether the start windows look at their rows' files every few
    /// seconds: while there is one and previews are on.
    fn rechecks_wanted(&self) -> bool {
        self.previews_on() && self.start_shown()
    }

    /// Applies the previews switch: off, any preview being made is
    /// stopped, those made are let go and the rows lose their keys; on,
    /// the recent files are read again, which gives the rows their keys
    /// and starts their previews.
    #[cfg(target_os = "macos")]
    fn previews_switched(&mut self) -> Task<Message> {
        if self.previews_on() {
            // Rows already listed in the start windows need only a background
            // check. Toggling the switch must not rescan AppKit's recent paths.
            return self.update_inner(Message::StartRecheck);
        }
        self.previews.switch_off();
        if let Some(cancel) = &self.recheck_running {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for file in &mut self.recent_files {
            file.preview = None;
        }
        self.broadcast_recent_files();
        self.start_generation += 1;
        Task::none()
    }

    /// Whether any window is a start window.
    fn start_shown(&self) -> bool {
        self.windows
            .values()
            .any(|window| matches!(window.active_tab().content, Content::Start(_)))
    }

    /// The paths of the rows the start windows show, each once.
    #[cfg(target_os = "macos")]
    fn shown_recent_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for rows in self.start_rows() {
            for file in start::shown_files(&self.recent_files, &rows) {
                if start::preview::worth_trying(&file.path, 0)
                    && showing(&self.windows, &file.path).is_none()
                    && !paths.contains(&file.path)
                {
                    paths.push(file.path.clone());
                }
            }
        }
        paths
    }

    /// The rows each start window shows, in window order.
    #[cfg(target_os = "macos")]
    fn start_rows(&self) -> Vec<start::Rows> {
        self.windows
            .iter()
            .filter_map(|(id, window)| match &window.active_tab().content {
                Content::Start(start) => Some(start::rows_of(
                    *id,
                    start,
                    window.size.width,
                    self.settings.start_view,
                )),
                Content::Document(_) => None,
            })
            .collect()
    }

    /// The start windows, in window order.
    fn start_windows(&self) -> Vec<window::Id> {
        self.windows
            .iter()
            .filter(|(_, window)| matches!(window.active_tab().content, Content::Start(_)))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Gives the recent files their keys as found now; gives whether any
    /// changed.
    #[cfg(target_os = "macos")]
    fn update_recent_keys(&mut self, keys: Vec<(PathBuf, Option<start::preview::Key>)>) -> bool {
        start::update_keys(&mut self.recent_files, keys)
    }

    /// Starts making the previews of the rows the start windows show, in
    /// their order, one at a time, each off the update thread; rows no
    /// longer shown are no longer waited for.
    #[cfg(target_os = "macos")]
    fn make_previews(&mut self) -> Task<Message> {
        if !self.previews_on() {
            let _ = self.previews.want(std::iter::empty());
            return Task::none();
        }
        let wanted: Vec<_> = self
            .start_rows()
            .iter()
            .flat_map(|rows| start::wanted_previews(&self.recent_files, rows))
            // A file a document window shows keeps its tile.
            .filter(|key| showing(&self.windows, &key.path).is_none())
            .collect();
        let started = self.previews.want(wanted);
        Task::batch(
            started
                .into_iter()
                .map(|(key, cancel)| preview_task(key, cancel)),
        )
    }

    /// Gives the start windows the smallest size for the current count of
    /// recent files, when it differs from the one for `before` files.
    #[cfg(target_os = "macos")]
    fn fit_start_min_sizes(&self, before: usize) -> Task<Message> {
        let min_size = start::min_size(self.recent_files.len());
        if min_size == start::min_size(before) {
            return Task::none();
        }
        Task::batch(
            self.windows
                .iter()
                .filter(|(_, window)| matches!(window.active_tab().content, Content::Start(_)))
                .map(|(id, window)| {
                    let set_min = window::set_min_size(*id, min_size);
                    if let Some(minimum) = min_size
                        && (window.size.width < minimum.width
                            || window.size.height < minimum.height)
                    {
                        set_min.chain(window::resize(
                            *id,
                            Size::new(
                                window.size.width.max(minimum.width),
                                window.size.height.max(minimum.height),
                            ),
                        ))
                    } else {
                        set_min
                    }
                }),
        )
    }

    fn open_window(&mut self, content: Content) -> Task<Message> {
        self.open_window_with_doc(content).1
    }

    fn dismiss_reading_menu(&mut self, doc: DocId) {
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.dismiss_overflow();
        }
        if let Some(markdown) = self.markdown_mut(doc) {
            markdown.dismiss_overflow();
        }
        if let Some(images) = self.images_mut(doc) {
            images.dismiss_overflow();
        }
    }

    /// Start Screen, from the File menu or a More menu: the same Start the
    /// New Empty Window route opens, shown in the current window's place
    /// (its size and position) with the document's window and tab kept
    /// behind it. A Start window is already there.
    fn start_screen(&mut self, doc: DocId, window_id: window::Id) -> Task<Message> {
        if self.start_mut(window_id).is_some() {
            return Task::none();
        }
        self.dismiss_reading_menu(doc);
        self.next_frame = self
            .windows
            .get(&window_id)
            .filter(|window| !window.fullscreen)
            .map(|window| (window.size, window.position));
        let opened = self.new_start_window();
        self.next_frame = None;
        opened
    }

    fn open_window_with_doc(&mut self, content: Content) -> (DocId, Task<Message>) {
        let (size, min_size) = window_sizes(&content, self.recent().len());
        let start = matches!(content, Content::Start(_));
        // A document opened from Start takes Start's frame, and Start Screen
        // takes the document window's; any other new Start window opens in
        // the middle of the screen.
        let frame = self.next_frame.take();
        let size = frame.map_or(size, |(kept, _)| kept);
        let position = match frame {
            Some((_, Some(at))) => window::Position::Specific(at),
            _ if start => window::Position::Centered,
            _ => window::Position::default(),
        };
        let tab = self.new_tab(content);
        let doc = tab.id;
        let mut window = Window::new(tab, size);
        window.kept_frame = frame.is_some();
        window.position = frame.and_then(|(_, at)| at);
        let platform = platform_settings();
        #[cfg(target_os = "macos")]
        let platform = PlatformSpecific {
            title_hidden: window.integrated_reading_bar(),
            ..platform
        };
        let (id, opened) = window::open(window::Settings {
            size,
            position,
            min_size,
            platform_specific: platform,
            // Windows with markup that would be lost ask first.
            exit_on_close_request: false,
            icon: window_icon(),
            ..window::Settings::default()
        });
        self.windows.insert(id, window);
        let opened = opened.map(Message::WindowOpened);
        #[cfg(target_os = "macos")]
        let opened = if let Some(proof) = self.checked_open.take() {
            Task::batch([opened, self.bind_preview_open(doc, proof)])
        } else {
            opened
        };
        (doc, opened)
    }

    #[cfg(target_os = "macos")]
    fn chrome_paint(&self) -> ([f32; 3], bool) {
        let chrome = ui::Scheme::of(&self.theme).chrome;
        let dark = self.theme.extended_palette().is_dark;
        ([chrome.r, chrome.g, chrome.b], dark)
    }

    #[cfg(target_os = "macos")]
    fn chrome_signature(&self) -> ([u8; 3], bool) {
        let ([r, g, b], dark) = self.chrome_paint();
        let to_u8 = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        ([to_u8(r), to_u8(g), to_u8(b)], dark)
    }

    #[cfg(target_os = "macos")]
    fn sync_all_window_chrome(&self) -> Task<Message> {
        let (rgb, dark) = self.chrome_paint();
        Task::batch(self.windows.keys().copied().map(move |id| {
            with_live_title_bar(id, move |handle| {
                prev::title_bar_macos::paint_chrome(handle, rgb, dark);
                Message::Nothing
            })
        }))
    }

    #[cfg(target_os = "macos")]
    fn sync_title_bar(&self, id: window::Id, measure: bool) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let align = window.integrated_reading_bar() && !window.fullscreen;
        let (rgb, dark) = self.chrome_paint();
        with_live_title_bar(id, move |handle| {
            prev::title_bar_macos::paint_chrome(handle, rgb, dark);
            if measure {
                prev::title_bar_macos::disallow_window_tabbing(handle);
            }
            if align {
                prev::title_bar_macos::align_reading_buttons(handle);
            }
            if measure {
                Message::TitleBarMeasured(id, prev::title_bar_macos::height(handle))
            } else {
                Message::Nothing
            }
        })
    }

    #[cfg(target_os = "macos")]
    fn customizing_window(&self) -> Option<window::Id> {
        self.windows
            .iter()
            .find_map(|(&id, window)| match &window.active_tab().content {
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.is_customizing() => {
                    Some(id)
                }
                _ => None,
            })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        #[cfg(target_os = "macos")]
        let before_chrome = self.chrome_signature();
        #[cfg(target_os = "macos")]
        let customizing = self.customizing_window();
        #[cfg(target_os = "macos")]
        let check = self.observe_preview_open(&message);
        let confirm_system_quit = matches!(
            &message, Message::SystemQuitReady(ticket)
                if self.system_terminating && *ticket == self.system_quit_ticket
        );
        // Cove's own save of a file the Move to Trash warning is asking
        // about (wish 177, F1): the warning then knows the file as written.
        #[cfg(target_os = "macos")]
        let saved_by_cove = match &message {
            Message::Pdf(doc, pdf_window::Message::Saved(_, _, Ok(()))) => Some(*doc),
            _ => None,
        };
        let mut message = message;
        let view = self.check_session_load(&mut message);
        let task = self.update_inner(message);
        let task = if let Some((doc, view)) = view {
            Task::batch([task, self.restore_session_view(doc, view)])
        } else {
            task
        };
        #[cfg(target_os = "macos")]
        if let Some(doc) = saved_by_cove {
            self.trash_question_saw_own_save(doc);
        }
        #[cfg(target_os = "macos")]
        let task = if self.chrome_signature() != before_chrome {
            Task::batch([task, self.sync_all_window_chrome()])
        } else {
            task
        };
        #[cfg(target_os = "macos")]
        let task = {
            let current = self.customizing_window();
            if current == customizing {
                task
            } else {
                let sync = |id, movable| {
                    with_live_title_bar(id, move |handle| {
                        prev::title_bar_macos::set_movable(handle, movable);
                        Message::Nothing
                    })
                };
                Task::batch(
                    customizing
                        .map(|id| sync(id, true))
                        .into_iter()
                        .chain(current.map(|id| sync(id, false)))
                        .chain(std::iter::once(task)),
                )
            }
        };
        // Windows waiting to close, or prev to quit, look again now that
        // something may have been written.
        let sync = self.sync_duplicate_tabs();
        let task = Task::batch([task, sync, self.settle_closing(confirm_system_quit)]);
        // Files waiting to go to the Trash, once their tabs have closed.
        #[cfg(target_os = "macos")]
        let task = Task::batch([task, self.settle_trash()]);
        #[cfg(target_os = "macos")]
        let task = Task::batch([task, self.settle_renames()]);
        #[cfg(target_os = "macos")]
        let task = if let Some(check) = check {
            Task::batch([task, check])
        } else {
            task
        };
        let task = self.wake_session_tabs(task);
        #[cfg(target_os = "macos")]
        for window in self.windows.values_mut().filter(|w| w.comparison_state.is_some()) {
            window.check_pair();
        }
        self.one_side_panel();
        // A PDF window opened or closed: the others, idle ones too, keep
        // to their new share of tile memory at once.
        let shares = prev::pdf::tile_budget::changes();
        if shares != self.tile_shares_seen {
            self.tile_shares_seen = shares;
            for window in self.windows.values_mut() {
                #[cfg(target_os = "macos")]
                if let Some(other) = window.pair().and_then(|p| p.other(window.active_tab().id))
                    && let Some(tab) = window.tabs.iter_mut().find(|tab| tab.id == other)
                    && let Content::Document(document) = &mut tab.content
                    && let Some(pdf) = document.pdf.as_mut()
                {
                    pdf.fit_tile_memory();
                }
                let tab = window.active_tab_mut();
                if let Content::Document(document) = &mut tab.content {
                    if let Some(pdf) = document.pdf.as_mut() {
                        pdf.fit_tile_memory();
                    }
                    // An image's Markup is a PDF viewer with its own share.
                    if let Some(images) = document.images.as_mut() {
                        images.fit_tile_memory();
                    }
                }
            }
        }
        // A file a document window opened or closed, or images it took or
        // let go: the previews wanted change, as its row keeps its tile
        // while a window shows it. So do they when a start window shows
        // other rows, or closes.
        #[cfg(target_os = "macos")]
        let task = {
            let seen = self.documents_seen.iter().map(PathBuf::as_path);
            let documents_changed = !shown_documents(&self.windows).eq(seen);
            if documents_changed {
                self.documents_seen = shown_documents(&self.windows)
                    .map(Path::to_path_buf)
                    .collect();
            }
            // A start window opened, closed, resized, scrolled or searched:
            // a look at its rows' files under way is let go, and the
            // previews wanted change.
            let rows = self.start_rows();
            let rows_changed = rows != self.rows_seen;
            if rows_changed {
                self.rows_seen = rows;
                self.broadcast_recent_files();
        self.start_generation += 1;
                if let Some(cancel) = &self.recheck_running {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            if documents_changed || rows_changed {
                Task::batch([task, self.make_previews()])
            } else {
                task
            }
        };
        // Without a start window, no preview is wanted: one being made is
        // stopped, and its helper with it.
        #[cfg(target_os = "macos")]
        if self.start_shown() {
            self.previews_active = true;
        } else if std::mem::take(&mut self.previews_active) {
            self.previews.clear_tiles();
            if let Some(cancel) = &self.recheck_running {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = self.previews.want(std::iter::empty());
        }
        #[cfg(target_os = "macos")]
        self.sync_pairing();
        #[cfg(target_os = "macos")]
        prev::menu_macos::sync_menu_state(self.menu_state());
        #[cfg(target_os = "macos")]
        prev::share_macos::set_prefs(
            &self.settings.share_apps,
            &self.settings.share_order,
            &self.settings.share_hidden,
        );
        #[cfg(target_os = "macos")]
        prev::share_macos::set_document(self.focused.and_then(|id| {
            let window = self.windows.get(&id)?;
            let Content::Document(document) = &window.active_tab().content else {
                return None;
            };
            let status = match (&document.pdf, &document.images, &document.markdown) {
                (Some(pdf), _, _) => pdf.share_status(),
                (_, Some(images), _) => images.share_status(),
                (_, _, Some(md)) => md.share_status(),
                _ => Default::default(),
            };
            Some((
                window.surface?,
                window
                    .active_tab()
                    .content
                    .share_path(self.keyboard_layer(id, window) != KeyboardLayer::Reader)?,
                status,
            ))
        }));
        #[cfg(target_os = "macos")]
        for window in self.windows.values_mut() {
            if let Some(surface) = window.surface {
                let blocked = matches!(
                    &window.active_tab().content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.rename_in_progress()
                );
                if window.last_dnd_blocked != Some((surface, blocked)) {
                    prev::dnd::set_surface_blocked(surface, blocked);
                    window.last_dnd_blocked = Some((surface, blocked));
                }
                let edited = matches!(
                    &window.active_tab().content,
                    Content::Document(Document { markdown: Some(md), .. }) if md.has_unsaved_edits()
                );
                if window.last_edited != Some((surface, edited)) {
                    prev::menu_macos::set_document_edited(surface, edited);
                    window.last_edited = Some((surface, edited));
                }
            }
        }
        // After the Share menu has the window's new status: a file waiting
        // for its edits goes to the service chosen once they are written.
        #[cfg(target_os = "macos")]
        let task = Task::batch([task, self.settle_share()]);
        Task::batch([task, self.time_notices()])
    }

    /// A window shows one panel on its right at a time: one of its own,
    /// such as the inspector, opened while the assistant was open, closes
    /// the assistant. Opening the assistant closes the window's own.
    fn one_side_panel(&mut self) {
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            let Content::Document(document) = &mut tab.content else {
                continue;
            };
            let Some(panel) = tab.assistant.as_mut().filter(|panel| panel.open) else {
                continue;
            };
            let own = document
                .pdf
                .as_ref()
                .is_some_and(|pdf| pdf.has_side_panel())
                || document
                    .images
                    .as_ref()
                    .is_some_and(|images| images.has_side_panel())
                || document
                    .markdown
                    .as_ref()
                    .is_some_and(|markdown| markdown.has_side_panel());
            if own {
                panel.open = false;
                if let Some(pdf) = document.pdf.as_mut() {
                    pdf.set_assistant_shown(false);
                }
                if let Some(images) = document.images.as_mut() {
                    images.set_assistant_shown(false);
                }
                if let Some(markdown) = document.markdown.as_mut() {
                    markdown.set_assistant_shown(false);
                }
            }
        }
    }

    /// Notices currently held by each tab.
    fn current_notices(&self) -> impl Iterator<Item = (DocId, impl Iterator<Item = &str>)> {
        self.windows
            .values()
            .flat_map(|window| &window.tabs)
            .filter_map(|tab| {
                let doc = match &tab.content {
                    Content::Document(d) => Some(d),
                    _ => None,
                };
                let mut notices = tab
                    .notice
                    .as_deref()
                    .into_iter()
                    .chain(doc.and_then(|d| d.pdf.as_ref()?.notice()))
                    .chain(doc.and_then(|d| d.markdown.as_ref()?.notice()))
                    .chain(
                        doc.and_then(|d| d.images.as_ref())
                            .into_iter()
                            .flat_map(|i| i.notice_iter()),
                    )
                    .peekable();
                notices.peek()?;
                Some((tab.id, notices))
            })
    }

    /// Notices that have just appeared go away after NOTICE_TIME, unless
    /// they have been replaced or dismissed by then.
    fn time_notices(&mut self) -> Task<Message> {
        let mut count = 0;
        if self.current_notices().all(|(id, notices)| {
            count += 1;
            self.notices_seen
                .get(&id)
                .is_some_and(|seen| notices.eq(seen.iter().map(String::as_str)))
        }) && count == self.notices_seen.len()
        {
            return Task::none();
        }
        let now: BTreeMap<_, Vec<_>> = self
            .current_notices()
            .map(|(id, notices)| (id, notices.map(str::to_owned).collect()))
            .collect();
        let mut timers = Vec::new();
        for (id, notices) in &now {
            let seen = self.notices_seen.get(id);
            for notice in notices {
                if seen.is_some_and(|seen| seen.contains(notice)) {
                    continue;
                }
                let (id, notice) = (*id, notice.clone());
                timers.push(Task::perform(
                    prev::image::editor::delay(NOTICE_TIME),
                    move |_| Message::NoticeExpired(id, notice.clone()),
                ));
            }
        }
        self.notices_seen = now;
        Task::batch(timers)
    }

    /// Clears `notice` from window `id`, wherever it still shows.
    fn expire_notice(&mut self, id: DocId, notice: &str) {
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.notice.as_deref() == Some(notice) {
            tab.notice = None;
        }
        if let Content::Document(document) = &mut tab.content {
            if let Some(pdf) = document.pdf.as_mut() {
                pdf.dismiss_notice(notice);
            }
            if let Some(markdown) = document.markdown.as_mut() {
                markdown.dismiss_notice(notice);
            }
            if let Some(images) = document.images.as_mut() {
                images.dismiss_notice(notice);
            }
        }
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        // Recording takes precedence over Tab traversal, Escape, the Start
        // list and native menu commands, including events already queued.
        if let Some(owner) = self.shortcut_editor.active() {
            match &message {
                Message::Key(id, key, modifiers) if *id == owner => return self.record_shortcut(key.clone(), *modifiers),
                Message::EscapeCaptured(id) if *id == owner => {
                    self.shortcut_editor.cancel();
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                Message::External(External::Menu(_)) => return Task::none(),
                Message::WindowUnfocused(id) | Message::WindowClosed(id) | Message::CloseSettings(id)
                    if *id == owner => self.shortcut_editor.cancel(),
                Message::SettingsTab(_) => self.shortcut_editor.cancel(),
                _ => {}
            }
        }
        // Even app-level document effects must be ignored once their tab is gone.
        match &message {
            Message::Pdf(doc, _) | Message::Image(doc, _) | Message::Markdown(doc, _)
                if self.tab(*doc).is_none() =>
            {
                return Task::none();
            }
            _ => {}
        }
        #[cfg(target_os = "macos")]
        match &message {
            Message::Pdf(doc, pdf_window::Message::ToggleSplitView)
            | Message::Image(doc, image_window::Message::ToggleSplitView)
            | Message::Markdown(doc, markdown::Message::ToggleSplitView) => {
                if let Some(task) = self.show_split(*doc, None) { return task; }
            }
            Message::Pdf(doc, pdf_window::Message::ToggleSplitOrientation(o))
            | Message::Markdown(doc, markdown::Message::ToggleSplitOrientation(o))
            | Message::Image(doc, image_window::Message::ToggleSplitOrientation(o)) => {
                if let Some(task) = self.toggle_orientation(*doc, *o) {
                    return task;
                }
            }
            Message::Pdf(doc, pdf_window::Message::SetSplitOrientation(o))
            | Message::Markdown(doc, markdown::Message::SetSplitOrientation(o))
            | Message::Image(doc, image_window::Message::SetSplitOrientation(o)) => {
                if let Some(task) = self.show_split(*doc, Some(*o)) {
                    return task;
                }
            }
            Message::Image(doc, image_window::Message::Side(side))
            | Message::Markdown(doc, markdown::Message::Side(side))
                if side.take::<Action>() == Some(Action::SwapSides) => {
                    return self.perform(*doc, Action::SwapSides);
                }
            _ => {}
        }
        match message {
            Message::NoticeExpired(id, notice) => {
                self.expire_notice(id, &notice);
                Task::none()
            }
            Message::StartView(id, view) => {
                if self.settings.start_view == view || self.start_mut(id).is_none() {
                    return Task::none();
                }
                self.settings.start_view = view;
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                let width = self.windows[&id].size.width;
                let Content::Start(start) = &self.windows[&id].active_tab().content else {
                    return Task::none();
                };
                let offset = start.selected_offset(self.recent(), view, width);
                self.scroll_start(id, offset)
            }
            Message::StartMove(id, direction) => {
                let Some(window) = self.windows.get(&id).filter(|window| !window.settings_open)
                else {
                    return Task::none();
                };
                let Content::Start(start) = &window.active_tab().content else {
                    return Task::none();
                };
                let Some((path, offset)) = start.movement(
                    self.recent(),
                    self.settings.start_view,
                    window.size.width,
                    direction,
                ) else {
                    return Task::none();
                };
                let start = self.start_mut(id).unwrap();
                // The arrow keys pick one file, as in Finder.
                start.picked = vec![path.clone()];
                start.selected = Some(path);
                self.scroll_start(id, offset)
            }
            Message::StartKind(id, kind) => {
                if !start::kind_present(self.recent(), kind) {
                    return Task::none();
                }
                let Some(start) = self.start_mut(id) else {
                    return Task::none();
                };
                start.kind = kind;
                start.reset_selection()
            }
            Message::StartClearFilter(id) => {
                let Some(start) = self.start_mut(id) else {
                    return Task::none();
                };
                start.kind = start::Kind::All;
                start.query.clear();
                Task::batch([start.reset_selection(), start.focus()])
            }
            Message::StartHover(id, path, hovering) => {
                if let Some(start) = self.start_mut(id) {
                    start.hover(path, hovering);
                }
                Task::none()
            }
            Message::StartPointed(id, path) => {
                if let Some(start) = self.start_mut(id) {
                    start.pointed(path);
                }
                Task::none()
            }
            Message::StartPress(id, path) => {
                if let Some(start) = self.start_mut(id) {
                    start.pressed = Some(path);
                }
                Task::none()
            }
            Message::StartPick(id, path, how) => {
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| window.settings_open)
                {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                {
                    let recent = std::mem::take(&mut self.recent_files);
                    if let Some(start) = self.start_mut(id) {
                        start.pick(&recent, &path, how);
                    }
                    self.recent_files = recent;
                }
                #[cfg(not(target_os = "macos"))]
                let _ = (id, path, how);
                Task::none()
            }
            Message::StartClear(id) => {
                #[cfg(target_os = "macos")]
                if self.start_mut(id).is_some() && prev::recents_macos::clear_with_confirmation() {
                    return self.clear_start_recents(Some(id));
                }
                let _ = id;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::StartBarPressed(id) => iced::window::run(id, |window| {
                if let Ok(handle) = window.window_handle() {
                    prev::title_bar_macos::reading_bar_pressed(handle);
                }
            })
            .discard(),
            #[cfg(target_os = "macos")]
            Message::StartContext(id, target, at) => {
                let Some(window) = self.windows.get_mut(&id).filter(|w| !w.settings_open) else {
                    return Task::none();
                };
                if !matches!(window.active_tab().content, Content::Start(_)) {
                    return Task::none();
                }
                window.menu = Some(WindowMenu {
                    at,
                    target: WindowMenuTarget::Start(target),
                });
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::WindowMenu(id, pick) => self.window_menu_pick(id, pick),
            Message::StartPreview(asked, job, of, made) => {
                // Kept only while a start window can show it.
                let open = self.start_shown() && self.previews_on();
                let next = self.previews.finish(asked, &job, of, made, open);
                let next = Task::batch(
                    next.into_iter()
                        .map(|(key, cancel)| preview_task(key, cancel)),
                );
                // One stopped while it was wanted again starts again.
                #[cfg(target_os = "macos")]
                let next = Task::batch([next, self.make_previews()]);
                next
            }
            Message::PdfWatchTick => {
                let mut tasks = Vec::new();
                let mut watched = Vec::new();
                let pdf_docs: Vec<DocId> = self
                    .windows
                    .values()
                    .flat_map(|window| window.tabs.iter())
                    .filter_map(|tab| match &tab.content {
                        Content::Document(Document { pdf: Some(pdf), .. })
                            if pdf.wants_live_watch() =>
                        {
                            if pdf.has_sibling_tabs() && let Some(handle) = pdf.document() {
                                if watched.iter().any(|other| handle.same_document(other)) {
                                    return None;
                                }
                                watched.push(handle.clone());
                            }
                            Some(tab.id)
                        }
                        _ => None,
                    })
                    .collect();
                for doc in pdf_docs {
                    tasks.push(
                        self.with_pdf(doc, |pdf| pdf.update(pdf_window::Message::FileChangedOnDisk)),
                    );
                }
                let image_docs: Vec<DocId> = self
                    .windows
                    .values()
                    .flat_map(|window| window.tabs.iter())
                    .filter_map(|tab| match &tab.content {
                        Content::Document(Document { images: Some(_), .. }) => Some(tab.id),
                        _ => None,
                    })
                    .collect();
                for doc in image_docs {
                    tasks.push(self.with_images(doc, |images| {
                        images.update(image_window::Message::FileChangedOnDisk)
                    }));
                }
                Task::batch(tasks)
            }
            Message::ThumbDragScrollTick => {
                let docs: Vec<DocId> = self
                    .windows
                    .values()
                    .filter_map(|window| match &window.active_tab().content {
                        Content::Document(Document { pdf: Some(pdf), .. })
                            if pdf.wants_thumb_drag_scroll() =>
                        {
                            Some(window.active_tab().id)
                        }
                        _ => None,
                    })
                    .collect();
                Task::batch(docs.into_iter().map(|doc| {
                    self.with_pdf(doc, |pdf| pdf.update(pdf_window::Message::ThumbDragScrollTick))
                }))
            }
            #[cfg(target_os = "macos")]
            Message::StartRecheck => {
                // A tick while a look is under way is let go: the next
                // tick looks again.
                if !self.previews_on() || self.recheck_running.is_some() {
                    return Task::none();
                }
                let paths = self.shown_recent_paths();
                if paths.is_empty() {
                    return Task::none();
                }
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.recheck_running = Some(cancel.clone());
                let (generation, windows) = (self.start_generation, self.start_windows());
                Task::perform(start::preview::recheck(paths, cancel), move |keys| {
                    Message::StartRechecked(generation, windows.clone(), keys)
                })
            }
            #[cfg(target_os = "macos")]
            Message::StartRechecked(generation, windows, keys) => {
                self.recheck_running = None;
                // Found for a list, or rows, or start windows no longer
                // shown: let go.
                let current =
                    generation == self.start_generation && windows == self.start_windows();
                if current && self.previews_on() {
                    self.update_recent_keys(keys);
                    self.make_previews()
                } else {
                    Task::none()
                }
            }
            Message::StartViewport(id, height) => {
                if let Some(start) = self.start_mut(id) {
                    start.viewport = height;
                }
                Task::none()
            }
            Message::StartScrolled(id, scrolled) => {
                if let Some(start) = self.start_mut(id) {
                    start.scrolled = scrolled;
                }
                Task::none()
            }
            #[cfg(all(test, target_os = "macos"))]
            Message::StartOpenShown(key, hash) => self.check_click(key, hash, None),
            #[cfg(target_os = "macos")]
            Message::StartOpenPicture(id, key, hash) => self.check_click(key, hash, Some(id)),
            #[cfg(target_os = "macos")]
            Message::ClickChecked(key, hash, snapshot) => self.clicked(key, hash, snapshot),
            #[cfg(target_os = "macos")]
            Message::OpenChecked(id, stage, ok) => {
                self.checked(id, stage, ok);
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::OpenTimedOut(id) => {
                if self
                    .tab(id)
                    .and_then(|tab| tab.preview_open.as_ref())
                    .is_some_and(|o| o.waiting_load)
                {
                    self.warn_preview(id)
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::DismissPreviewNotice(id) => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.preview_notice = None
                }
                Task::none()
            }
            #[cfg(not(target_os = "macos"))]
            Message::StartRecheck | Message::StartRechecked(..) => Task::none(),
            Message::StartQuery(id, query) => {
                let Some(start) = self.start_mut(id) else {
                    return Task::none();
                };
                start.search_engaged = true;
                // A Backspace (⌘⌫ included) in the empty filter changes
                // nothing, so the files picked stay picked (wish 173).
                if start.query == query {
                    return Task::none();
                }
                start.query = query;
                start.reset_selection()
            }
            Message::StartSearchFocus(id, focused) => {
                if let Some(start) = self.start_mut(id) {
                    start.search_focused = focused;
                    if !focused {
                        start.search_engaged = false;
                    }
                }
                Task::none()
            }
            Message::StartSearchEngaged(id) => {
                if let Some(start) = self.start_mut(id) {
                    start.search_engaged = true;
                }
                Task::none()
            }
            Message::StartOpenSelected(id, query, kind, target) => {
                let Some(window) = self.windows.get(&id).filter(|w| !w.settings_open) else {
                    return Task::none();
                };
                let Content::Start(start) = &window.active_tab().content else {
                    return Task::none();
                };
                if !start::still_selected(self.recent(), start, &query, kind, &target.path) {
                    return Task::none();
                }
                if target
                    .picture
                    .as_ref()
                    .is_some_and(|(key, _)| key.path != target.path)
                {
                    return Task::none();
                }
                self.update_inner(target.open(id))
            }
            #[cfg(target_os = "macos")]
            Message::Key(_, Key::Named(keyboard::key::Named::Escape), _)
            | Message::EscapeCaptured(_)
                if self.windows.values().any(|w| w.file_split.is_some() || w.file_hover.is_some()) =>
            {
                for window in self.windows.values_mut() {
                    if window.file_split.is_some() || window.file_hover.is_some() {
                        window.clear_file_drag();
                    }
                }
                self.cancel_window_drop()
            }
            // Esc while a dragged window's cards are up (wish 172).
            Message::Key(_, Key::Named(keyboard::key::Named::Escape), _)
            | Message::EscapeCaptured(_)
                if self
                    .window_drop
                    .as_ref()
                    .is_some_and(|drop| drop.armed.is_some()) =>
            {
                self.cancel_window_drop()
            }
            Message::EscapeCaptured(id) => {
                if let Some(window) = self.windows.get(&id)
                    && self.keyboard_layer(id, window) == KeyboardLayer::MarkdownPrompt
                {
                    return self.shortcut(window.active_tab().id, Action::Escape);
                }
                if self.windows.get(&id).is_some_and(|window| {
                    window.settings_open || {
                        #[cfg(target_os = "macos")]
                        {
                            window.share_customizer_open
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            false
                        }
                    }
                }) {
                    return Task::none();
                }
                let Some(doc) = self.active(id) else {
                    return Task::none();
                };
                if self.pdf_mut(doc).is_some_and(|pdf| {
                    pdf.take_escape_handled()
                        || pdf.cancel_redact_confirm()
                        || pdf.cancel_thumbnail_drag()
                        || pdf.cancel_note_gesture()
                        || pdf.cancel_bookmark_rename()
                }) {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                if let Some(viewer) = self.pdf_mut(doc).and_then(|pdf| pdf.viewer()) {
                    viewer.release_hand();
                }
                if !self.windows[&id].settings_open
                    && let Some(document) = self.markdown_mut(doc)
                {
                    if document.take_escape_handled() {
                        return Task::none();
                    }
                    if let Some(task) = document.shortcut(Action::Escape) {
                        return task.map(move |message| Message::Markdown(doc, message));
                    }
                }
                self.start_escape(id)
            }
            #[cfg(target_os = "macos")]
            Message::External(External::SystemQuitRequested) => self.system_quit_requested(),
            Message::External(External::OpenPaths(paths)) => self.open_paths(paths),
            #[cfg(target_os = "macos")]
            // AppKit's live submenus post their own commands. Recheck at
            // delivery because a sheet may now cover the original reader.
            Message::External(
                External::OpenRecentInNewTab(_)
                | External::OpenRecentInNewWindow(_)
                | External::OpenFinderInNewWindow,
            ) if !self.window_menu_state().enabled_for("open") => Task::none(),
            #[cfg(target_os = "macos")]
            Message::External(External::OpenRecentInNewTab(path)) => {
                let target_win = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .or_else(|| self.windows.keys().next().copied());
                let from = target_win.map_or(OpenFrom::External, OpenFrom::NewTab);
                self.open_from(vec![path], from)
            }
            #[cfg(target_os = "macos")]
            Message::External(External::OpenRecentInNewWindow(path)) => {
                self.open_from(vec![path], OpenFrom::NewWindow)
            }
            #[cfg(target_os = "macos")]
            Message::External(External::OpenFinderInNewWindow) => {
                let doc = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .and_then(|id| self.active(id))
                    .unwrap_or(DocId(0));
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(OpenFrom::NewWindow, doc, result)
                })
            }
            Message::FilesProbed(batch, ready, done) => self.opened_probes(batch, ready, done),
            #[cfg(target_os = "macos")]
            Message::RecentFilesRead(read, found) => {
                self.recent_slow = false;
                let again = std::mem::take(&mut self.recent_again);
                let listed = match found {
                    Some(files) if read == self.recent_reads => self.set_recent_files(files),
                    _ => Task::none(),
                };
                let more = if again {
                    self.refresh_recent_files()
                } else {
                    Task::none()
                };
                Task::batch([listed, more])
            }
            #[cfg(target_os = "macos")]
            Message::External(External::RecentsCleared) => self.clear_start_recents(None),
            #[cfg(target_os = "macos")]
            Message::External(External::TrashAnswered(ticket, agreed, dont_ask)) => {
                self.trash_answered(ticket, agreed, dont_ask)
            }
            Message::External(External::Control(call)) => self.control(call),
            #[cfg(target_os = "macos")]
            Message::External(External::SaveForShare) => self.save_for_share(),
            #[cfg(target_os = "macos")]
            Message::External(External::Share(prev::share_macos::Event::Customize)) => {
                let Some(window) = self.focused else {
                    return Task::none();
                };
                self.refresh_share_customizer_entries();
                if let Some(w) = self.windows.get_mut(&window) {
                    w.share_customizer_open = true;
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::OpenShareCustomizer(id) => {
                self.refresh_share_customizer_entries();
                if let Some(w) = self.windows.get_mut(&id) {
                    w.share_customizer_open = true;
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::CloseShareCustomizer(id) => {
                #[cfg(test)]
                {
                    self.share_drag = None;
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.share_customizer_open = false;
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ToggleShareEntry(entry_id, enabled) => {
                if enabled {
                    self.settings.share_hidden.retain(|id| id != &entry_id);
                } else if !self.settings.share_hidden.contains(&entry_id) {
                    self.settings.share_hidden.push(entry_id);
                }
                self.save_settings();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::MoveShareEntry(entry_id, delta) => {
                if self.share_customizer_entries.is_empty() {
                    self.refresh_share_customizer_entries();
                }
                if let Some(pos) = self
                    .share_customizer_entries
                    .iter()
                    .position(|e| e.id == entry_id)
                {
                    let target = (pos as isize + delta as isize)
                        .clamp(0, self.share_customizer_entries.len().saturating_sub(1) as isize)
                        as usize;
                    if target != pos {
                        let item = self.share_customizer_entries.remove(pos);
                        self.share_customizer_entries.insert(target, item);
                        self.settings.share_order = self
                            .share_customizer_entries
                            .iter()
                            .map(|e| e.id.clone())
                            .collect();
                        self.save_settings();
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ReorderShare(from, to) => {
                if self.share_customizer_entries.is_empty() {
                    self.refresh_share_customizer_entries();
                }
                let len = self.share_customizer_entries.len();
                if from < len && to < len && from != to {
                    let item = self.share_customizer_entries.remove(from);
                    self.share_customizer_entries.insert(to, item);
                    self.settings.share_order = self
                        .share_customizer_entries
                        .iter()
                        .map(|e| e.id.clone())
                        .collect();
                    self.save_settings();
                }
                Task::none()
            }
            #[cfg(all(test, target_os = "macos"))]
            Message::ShareDragStart(entry_id) => {
                if self.share_customizer_entries.is_empty() {
                    self.refresh_share_customizer_entries();
                }
                self.share_drag = Some(ShareDrag {
                    entry_id,
                    last_y: None,
                    accumulated_dy: 0.0,
                });
                Task::none()
            }
            #[cfg(all(test, target_os = "macos"))]
            Message::ShareDragMove(y) => {
                const ROW_PITCH: f32 = 44.0;
                const SWAP_THRESHOLD: f32 = 22.0;
                let Some(drag) = self.share_drag.as_mut() else {
                    return Task::none();
                };
                if let Some(prev_y) = drag.last_y.replace(y) {
                    drag.accumulated_dy += y - prev_y;
                }
                let mut steps: isize = 0;
                while drag.accumulated_dy >= SWAP_THRESHOLD {
                    drag.accumulated_dy -= ROW_PITCH;
                    steps += 1;
                }
                while drag.accumulated_dy <= -SWAP_THRESHOLD {
                    drag.accumulated_dy += ROW_PITCH;
                    steps -= 1;
                }
                if steps != 0 {
                    let entry_id = drag.entry_id.clone();
                    if self.share_customizer_entries.is_empty() {
                        self.refresh_share_customizer_entries();
                    }
                    if let Some(pos) = self
                        .share_customizer_entries
                        .iter()
                        .position(|e| e.id == entry_id)
                    {
                        let target = (pos as isize + steps)
                            .clamp(
                                0,
                                self.share_customizer_entries.len().saturating_sub(1) as isize,
                            )
                            as usize;
                        if target != pos {
                            let item = self.share_customizer_entries.remove(pos);
                            self.share_customizer_entries.insert(target, item);
                            self.settings.share_order = self
                                .share_customizer_entries
                                .iter()
                                .map(|e| e.id.clone())
                                .collect();
                        } else if let Some(drag) = self.share_drag.as_mut() {
                            drag.accumulated_dy = 0.0;
                        }
                    }
                }
                Task::none()
            }
            #[cfg(all(test, target_os = "macos"))]
            Message::ShareDragEnd => {
                if self.share_drag.take().is_some() {
                    self.save_settings();
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::RestoreShareDefaults => {
                #[cfg(test)]
                {
                    self.share_drag = None;
                }
                self.settings.share_order.clear();
                self.settings.share_hidden.clear();
                self.refresh_share_customizer_entries();
                self.save_settings();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::External(External::Share(prev::share_macos::Event::Notice { path, text })) => {
                if let Some(doc) = self.tab_showing(&path)
                    && let Some(tab) = self.tab_mut(doc)
                {
                    tab.notice = Some(text);
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::PickShareApps => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title(prev::fl!("settings-share-picker"))
                        .set_directory("/Applications")
                        .add_filter("Applications", &["app"])
                        .pick_files()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|file| file.path().to_owned())
                        .collect()
                },
                Message::ShareAppsChosen,
            ),
            #[cfg(target_os = "macos")]
            Message::ShareAppsChosen(chosen) => {
                let mut apps = self.settings.share_apps.clone();
                for app in chosen
                    .into_iter()
                    .filter_map(|path| path.canonicalize().ok())
                {
                    prev::share_macos::invalidate_app_icon_cache(&app);
                    if prev::share_macos::app_kind(&app) != prev::share_macos::AppKind::Missing
                        && !apps.iter().any(|stored| {
                            *stored == app
                                || stored
                                    .canonicalize()
                                    .as_ref()
                                    .is_ok_and(|stored| stored == &app)
                        })
                    {
                        apps.push(app);
                    }
                }
                self.save_share_apps(apps);
                self.refresh_share_customizer_entries();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::RemoveShareApp(path) => {
                prev::share_macos::invalidate_app_icon_cache(&path);
                let mut apps = self.settings.share_apps.clone();
                apps.retain(|app| app != &path);
                self.save_share_apps(apps);
                self.refresh_share_customizer_entries();
                Task::none()
            }
            Message::External(External::Assistant(id, heard)) => self.panel_heard(id, heard),
            #[cfg(target_os = "macos")]
            Message::External(External::Menu(action)) => {
                let target = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .or_else(|| self.windows.keys().next().copied())
                    .and_then(|id| self.active(id));
                match (target, action) {
                    (Some(id), action) => self.shortcut(id, action),
                    (None, Action::ReopenClosedTab) => self.reopen_closed(),
                    (None, Action::Quit) => self.quit_when_saved(),
                    (None, Action::NewWindow | Action::StartScreen) => self.new_start_window(),
                    (None, Action::Settings) => {
                        let opened = self.new_start_window();
                        let settings = self
                            .focused
                            .or_else(|| self.windows.keys().next().copied())
                            .and_then(|id| self.active(id))
                            .map_or_else(Task::none, |doc| self.perform(doc, Action::Settings));
                        Task::batch([opened, settings])
                    }
                    (None, Action::Open | Action::NewTab) => {
                        Task::perform(dialog::open_files(), Message::OpenChosen)
                    }
                    (None, Action::CombineFiles) => {
                        let opened = self.new_start_window();
                        let combine = self
                            .focused
                            .or_else(|| self.windows.keys().next().copied())
                            .map_or_else(Task::none, |id| self.open_combine_dialog(id));
                        Task::batch([opened, combine])
                    }
                    (None, _) => Task::none(),
                }
            }
            #[cfg(target_os = "macos")]
            Message::WindowUnfocused(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    if window.drag_accepted {
                        window.clear_file_drag();
                    } else {
                        window.file_split = None;
                    }
                }
                if let Some(start) = self.start_mut(id) {
                    start.pressed = None;
                }
                let Some(doc) = self.active(id) else {
                    return Task::none();
                };
                let mut tasks = Vec::new();
                if self
                    .window_drop
                    .as_ref()
                    .is_some_and(|d| d.source == id || d.armed == Some(id))
                {
                    tasks.push(self.cancel_window_drop());
                }
                if let Some(pdf) = self.pdf_mut(doc) {
                    if pdf.has_sibling_tabs() {
                        tasks.push(pdf.commit_typing().map(move |m| Message::Pdf(doc, m)));
                    }
                    pdf.dismiss_selection_pill();
                    pdf.toolbar_focus_lost();
                    pdf.cancel_thumbnail_drag();
                    pdf.cancel_note_gesture();
                    if let Some(viewer) = pdf.viewer() {
                        viewer.interrupt_hand_drag();
                    }
                    if pdf.viewer().is_some_and(|v| v.eraser_active()) {
                        tasks.push(
                            pdf.update(pdf_window::Message::Viewer(
                                prev::pdf::viewer::PdfMessage::CancelPress,
                            ))
                            .map(move |m| Message::Pdf(doc, m)),
                        );
                    }
                }
                if let Some(md) = self.markdown_mut(doc) {
                    md.set_modifiers(Modifiers::empty());
                    md.dismiss_selection_pill();
                }
                Task::batch(tasks)
            }
            Message::WindowFocused(id) => {
                #[cfg(target_os = "macos")]
                if let Some(previous) = self.focused.filter(|old| *old != id)
                    && let Some(doc) = self.active(previous)
                    && let Some(pdf) = self.pdf_mut(doc)
                {
                    pdf.toolbar_focus_lost();
                    if let Some(viewer) = pdf.viewer() {
                        viewer.interrupt_hand_drag();
                    }
                }
                self.focused = Some(id);
                self.focus_order.retain(|&window| window != id);
                self.focus_order.push(id);
                #[cfg(target_os = "macos")]
                let chrome = self.sync_title_bar(id, false);
                #[cfg(target_os = "macos")]
                let refreshed =
                    if self.windows.get(&id).is_some_and(|window| {
                        matches!(window.active_tab().content, Content::Start(_))
                    }) {
                        self.refresh_recent_files()
                    } else {
                        Task::none()
                    };
                #[cfg(target_os = "macos")]
                let refreshed = Task::batch([refreshed, chrome]);
                #[cfg(not(target_os = "macos"))]
                let refreshed = Task::none();
                let refreshed = Task::batch([refreshed, self.focus_start(id, false)]);
                // Back from the system's own dialogs or settings, where the
                // default app may have changed.
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| window.settings_open)
                {
                    Task::batch([refreshed, refresh_default_app_status()])
                } else {
                    refreshed
                }
            }
            #[cfg(target_os = "macos")]
            Message::OpenChosen(result) => match result {
                Ok(paths) => self.open_paths_if_any(paths),
                Err(_) => Task::none(),
            },
            Message::External(External::OmarchyThemeChanged) => {
                self.reload_omarchy();
                Task::none()
            }
            Message::External(External::Drag(event)) => self.handle_drag(event),
            Message::DragPreviewShot(ticket, shot) => self.preview_shot(ticket, shot),
            Message::DragPreviewReady(ticket, picture) => self.preview_ready(ticket, picture),
            Message::DragPreviewExpired(ticket) => {
                self.expire_preview(ticket);
                Task::none()
            }
            Message::WindowOpened(id) => {
                // A tab let go into a window of its own: its picture has
                // become that window.
                if self
                    .drag_preview
                    .as_ref()
                    .is_some_and(|preview| preview.awaiting_window)
                {
                    self.close_preview();
                }
                let Some(window) = self.windows.get_mut(&id) else {
                    return Task::none();
                };
                window.native_open = true;
                let focus = if std::mem::take(&mut window.focus_on_open) {
                    tools::bring_forward(id)
                } else {
                    Task::none()
                };
                Task::batch([
                    focus,
                    self.arrived(id),
                    self.focus_start(id, false),
                    window::run(id, |window| {
                        let surface = wayland_surface(window);
                        #[cfg(target_os = "macos")]
                        if let Some(handle) = surface {
                            prev::dnd::register(handle);
                        }
                        surface
                    })
                    .map(move |surface| Message::SurfaceKnown(id, surface)),
                    window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale)),
                    fit_to_monitor(id),
                    window::position(id).map(move |at| Message::Moved(id, at)),
                ])
            }
            Message::Moved(id, at) => {
                let mut before = None;
                if let Some(window) = self.windows.get_mut(&id)
                    && at.is_some()
                {
                    before = window.position.filter(|&before| Some(before) != at);
                    window.position = at;
                }
                // Moved by the reader, held by its top bar (wish 172).
                if before.is_some() {
                    self.window_moved(id, before)
                } else {
                    Task::none()
                }
            }
            Message::WindowDropTick(serial) => {
                if self
                    .window_drop
                    .as_ref()
                    .is_some_and(|d| d.serial == serial)
                {
                    self.window_drop_tick()
                } else {
                    Task::none()
                }
            }
            Message::WindowDropShot(id, serial, shot) => self.window_drop_shot(id, serial, shot),
            Message::WindowDropPicture(id, serial, picture) => {
                self.window_drop_picture(id, serial, picture)
            }
            Message::MotionTick => self.motion_tick(),
            Message::MonitorSize(id, Some(monitor)) => {
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                // A window that took the frame of the Start window it
                // replaced keeps it, even when that filled the screen.
                if window.kept_frame {
                    return Task::none();
                }
                // Room for the taskbar and window borders; Start takes at
                // most 80% of the screen.
                let room = if matches!(window.active_tab().content, Content::Start(_)) {
                    Size::new(monitor.width * 0.8, monitor.height * 0.8)
                } else {
                    Size::new(monitor.width * 0.9, monitor.height * 0.85)
                };
                if window.size.width <= room.width && window.size.height <= room.height {
                    return Task::none();
                }
                let size = Size::new(
                    window.size.width.min(room.width),
                    window.size.height.min(room.height),
                );
                let at = iced::Point::new(
                    (monitor.width - size.width) / 2.0,
                    (monitor.height - size.height) / 2.0,
                );
                Task::batch([window::resize(id, size), window::move_to(id, at)])
            }
            Message::MonitorSize(_, None) => Task::none(),
            Message::ScaleFactor(id, scale) => {
                let Some(window) = self.windows.get_mut(&id) else {
                    return Task::none();
                };
                window.device_scale = scale;
                let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
                ui::motion::set_scale_factor(scale);
                let mut tasks = Vec::new();
                #[cfg(target_os = "macos")]
                tasks.push(self.sync_title_bar(id, false));
                for doc in docs {
                    tasks.push(self.with_pdf(doc, |pdf| pdf.set_device_scale(scale)));
                    tasks.push(self.with_images(doc, |images| images.set_device_scale(scale)));
                }
                Task::batch(tasks)
            }
            Message::Pdf(_, pdf_window::Message::ToggleFloatingBars)
            | Message::Image(_, image_window::Message::ToggleFloatingBars)
            | Message::Markdown(_, markdown::Message::ToggleFloatingBars) => {
                let enabled = !self.settings.auto_hide_toolbar;
                self.update(Message::AutoHideToolbarToggled(enabled))
            }
            Message::Pdf(id, pdf_window::Message::OpenSettings)
            | Message::Image(id, image_window::Message::OpenSettings)
            | Message::Markdown(id, markdown::Message::OpenSettings) => {
                self.dismiss_reading_menu(id);
                self.perform(id, Action::Settings)
            }
            Message::Pdf(id, pdf_window::Message::StartScreen)
            | Message::Image(id, image_window::Message::StartScreen)
            | Message::Markdown(id, markdown::Message::StartScreen) => {
                self.perform(id, Action::StartScreen)
            }
            Message::Pdf(id, pdf_window::Message::Open)
            | Message::Image(id, image_window::Message::Open)
            | Message::Markdown(id, markdown::Message::Open) => self.perform(id, Action::Open),
            Message::Pdf(id, pdf_window::Message::OpenFileRequest(request))
            | Message::Image(id, image_window::Message::OpenFileRequest(request))
            | Message::Markdown(id, markdown::Message::OpenFileRequest(request)) => {
                self.handle_open_file_request(id, request)
            }
            Message::Pdf(id, pdf_window::Message::ToggleFullscreen)
            | Message::Image(id, image_window::Message::ToggleFullscreen)
            | Message::Markdown(id, markdown::Message::ToggleFullscreen) => {
                self.perform(id, Action::ToggleFullscreen)
            }
            Message::Pdf(id, pdf_window::Message::CloseWindow)
            | Message::Image(id, image_window::Message::CloseWindow)
            | Message::Markdown(id, markdown::Message::CloseWindow) => {
                self.begin_tab_close(id, false)
            }
            Message::Pdf(id, pdf_window::Message::ToggleAssistant)
            | Message::Image(id, image_window::Message::ToggleAssistant)
            | Message::Markdown(id, markdown::Message::ToggleAssistant)
            | Message::ToggleAssistant(id) => {
                if !self.settings.uses_assistant_panel() {
                    return Task::none();
                }
                self.toggle_assistant(id)
            }
            Message::Assistant(id, message) => self.panel_update(id, message),
            Message::Models(models) => {
                self.models_loaded(models);
                Task::none()
            }
            Message::RestoreSession(enabled) => {
                self.set_session_enabled(enabled);
                Task::none()
            }
            Message::SessionChecked(ticket, files) => self.session_checked(ticket, files),
            Message::ReadingPlaceDue(doc, ticket) => {
                self.place_due(doc, ticket);
                Task::none()
            }
            Message::Nothing => Task::none(),
            Message::Strip(id, message) => self.strip_action(id, message),
            #[cfg(target_os = "macos")]
            Message::Choose(ticket, choice) => self.choose(ticket, choice),
            #[cfg(target_os = "macos")]
            Message::Pair(id, front, other, action) => self.pair_action(id, front, other, action),
            // The assistant's messages, back from the window's side.
            Message::Pdf(_, pdf_window::Message::Side(outside))
            | Message::Image(_, image_window::Message::Side(outside))
            | Message::Markdown(_, markdown::Message::Side(outside)) => {
                match outside.take::<Message>() {
                    Some(message) => self.update_inner(message),
                    None => Task::none(),
                }
            }
            #[cfg(target_os = "macos")]
            Message::Markdown(id, markdown::Message::BarPressed)
            | Message::Image(id, image_window::Message::BarPressed) => self.non_pdf_bar_pressed(id),
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::ReadingBarPressed) => {
                let Some((window, _)) = self.locate(id) else {
                    return Task::none();
                };
                if self
                    .windows
                    .get(&window)
                    .is_some_and(|w| w.integrated_reading_bar() && !w.fullscreen)
                    && self.pdf_mut(id).is_some_and(|pdf| !pdf.is_customizing())
                {
                    with_live_title_bar(window, |handle| {
                        prev::title_bar_macos::reading_bar_pressed(handle);
                        Message::Nothing
                    })
                } else {
                    Task::none()
                }
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::Customize(pdf_window::Customize::Open)) => {
                for tab in self
                    .windows
                    .values_mut()
                    .flat_map(|window| &mut window.tabs)
                {
                    if tab.id != id
                        && let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        let _ =
                            pdf.update(pdf_window::Message::Customize(pdf_window::Customize::Done));
                    }
                }
                self.with_pdf(id, |pdf| {
                    pdf.update(pdf_window::Message::Customize(pdf_window::Customize::Open))
                })
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(_, pdf_window::Message::ToolbarChanged(changed)) => {
                // A drag across rows or removing a favorite is one settings write.
                changed.store(&mut self.settings);
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                for tab in self
                    .windows
                    .values_mut()
                    .flat_map(|window| &mut window.tabs)
                {
                    if let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.set_toolbar_settings(&self.settings);
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(_, pdf_window::Message::ReadingBarChanged(layout)) => {
                self.settings.reading_bar = layout.to_settings();
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                for tab in self
                    .windows
                    .values_mut()
                    .flat_map(|window| &mut window.tabs)
                {
                    if let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.set_reading_bar_layout(layout.clone());
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(_, pdf_window::Message::FullScreenBarChanged(layout)) => {
                self.settings.reading_bar_full_screen = layout.to_settings();
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                for tab in self
                    .windows
                    .values_mut()
                    .flat_map(|window| &mut window.tabs)
                {
                    if let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.set_full_screen_bar_layout(layout.clone());
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::AskReady(capture, result)) => {
                if !self.pdf_mut(id).is_some_and(|pdf| capture.current(pdf)) { return Task::none(); }
                self.deliver_ask(id, capture.destination, result)
            }
            #[cfg(target_os = "macos")]
            Message::Markdown(id, markdown::Message::Ask(destination, revision)) => {
                let result = self.markdown_mut(id).and_then(|md| md.take_ask_draft(revision))
                    .ok_or_else(|| "Select the text or block again to ask about it.".to_owned());
                self.deliver_ask(id, destination, result)
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::OpenReadingAssistant)
            | Message::Markdown(id, markdown::Message::OpenReadingAssistant)
            | Message::Image(id, image_window::Message::OpenReadingAssistant) => {
                if self.settings.uses_assistant_panel() {
                    self.toggle_assistant(id)
                } else {
                    self.dismiss_reading_menu(id);
                    self.reading_assistant(id, false)
                }
            }
            #[cfg(target_os = "macos")]
            Message::AssistantModeSelected(mode) => {
                let previous = self.settings.assistant_mode;
                self.settings.assistant_mode = mode;
                self.save_settings();
                if self.settings_error.is_some() {
                    self.settings.assistant_mode = previous;
                    return Task::none();
                }
                if self.settings.uses_assistant_panel() {
                    self.assistant_tab_shown()
                } else {
                    let open: Vec<_> = self
                        .windows
                        .values()
                        .flat_map(|window| &window.tabs)
                        .filter_map(|tab| {
                            tab.assistant
                                .as_ref()
                                .is_some_and(|p| p.open)
                                .then_some(tab.id)
                        })
                        .collect();
                    Task::batch(open.into_iter().map(|id| self.toggle_assistant(id)))
                }
            }
            #[cfg(target_os = "macos")]
            Message::ClearReadingApp => {
                let previous = self.settings.reading_assistant_app.take();
                self.save_settings();
                if self.settings_error.is_some() {
                    self.settings.reading_assistant_app = previous;
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ChooseReadingApp(id) => self.reading_assistant(id, true),
            #[cfg(target_os = "macos")]
            Message::ReadingAppChosen(id, choose_only, path) => {
                self.reading_app_chosen(id, choose_only, path)
            }
            #[cfg(target_os = "macos")]
            Message::ReadingAppOpened(id, result) => {
                if let Err(error) = result
                    && let Some(tab) = self.tab_mut(id)
                {
                    tab.notice = Some(prev::fl!("reading-launch-error", error = error));
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Markdown(id, markdown::Message::Share) => self.non_pdf_share_menu(id),
            #[cfg(target_os = "macos")]
            Message::Image(id, image_window::Message::Share) => {
                match self.images_mut(id).and_then(ImageWindow::prepare_share) {
                    Some(task) => task.map(move |message| Message::Image(id, message)),
                    None => self.non_pdf_share_menu(id),
                }
            }
            #[cfg(target_os = "macos")]
            Message::Image(id, image_window::Message::SharePrepared(origin, result)) => {
                let Some((window, _)) = self.locate(id) else {
                    return Task::none();
                };
                let window = &self.windows[&window];
                let Some(surface) = window
                    .surface
                    .filter(|_| !window.settings_open && window.active_tab().id == id)
                else {
                    return Task::none();
                };
                if let Some(images) = self.images_mut(id) {
                    if images.still_showing_share(origin) {
                        match result {
                            Ok(copy) => prev::share_macos::present_photo_copy(
                                surface,
                                &copy.path,
                                copy.directory,
                            ),
                            Err(error) => {
                                if let Some(tab) = self.tab_mut(id) {
                                    tab.notice = Some(error);
                                }
                            }
                        }
                    } else if images.has_unsaved_metadata() {
                        images.show_unsaved_metadata_notice();
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::ShowShareMenu) => {
                let surface = self.locate(id).and_then(|(window, _)| {
                    let window = &self.windows[&window];
                    (!window.settings_open && window.active_tab().id == id)
                        .then_some(window.surface)
                        .flatten()
                });
                if let Some(surface) = surface
                    && let Some(pdf) = self.pdf_mut(id)
                    && pdf.share_available()
                {
                    pdf.dismiss_overflow();
                    let bar = pdf.top_bar_height();
                    prev::menu_macos::present_share_menu(surface, Some(bar));
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::SidebarContext(target, at)) => {
                let Some((window, _)) = self.locate(id) else {
                    return Task::none();
                };
                let origin = &self.windows[&window];
                if origin.settings_open || origin.active_tab().id != id {
                    return Task::none();
                }
                self.with_pdf(id, |pdf| pdf.sidebar_context(target, at))
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(
                id,
                context @ (pdf_window::Message::ContextMenu { .. }
                | pdf_window::Message::ContextPageReady(_)
                | pdf_window::Message::SplitImageContext { .. }),
            ) => {
                // Only the shown tab of a window without Settings over it.
                if !self.locate(id).is_some_and(|(window, _)| {
                    let origin = &self.windows[&window];
                    !origin.settings_open && origin.active_tab().id == id
                }) {
                    return Task::none();
                }
                let destination = prev::ask::Destination::from_settings(&self.settings);
                self.with_pdf(id, |pdf| match context {
                    pdf_window::Message::ContextPageReady(click) => pdf.resume_context(*click, destination),
                    pdf_window::Message::ContextMenu { x, y } => pdf.context_menu(x, y, destination),
                    pdf_window::Message::SplitImageContext { x, y } => {
                        pdf.split_image_context(x, y, destination)
                    }
                    _ => Task::none(),
                })
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::RenameSubmitted) => self.submit_rename(id),
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::Renamed(result)) => {
                self.finish_rename(id, result)
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::PagesDragReady(pages, result)) => {
                let theme = self.theme.clone();
                self.with_pdf(id, |pdf| pdf.pages_drag_ready(pages, result, &theme))
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(
                doc,
                pdf_window::Message::Reading(ReadingControl::PaneSpeed(side, rate)),
            )
            | Message::Image(doc, image_window::Message::Reading(ReadingControl::PaneSpeed(side, rate)))
            | Message::Markdown(doc, markdown::Message::Reading(ReadingControl::PaneSpeed(side, rate)))
            if self.locate(doc).is_some_and(|(w, _)| self.windows[&w].comparison_state.is_some()) =>
            {
                if let Some((w, _)) = self.locate(doc) {
                    self.windows
                        .get_mut(&w)
                        .unwrap()
                        .set_pane_speed(doc, side, rate);
                }
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::Reading(control))
            | Message::Markdown(_, markdown::Message::Reading(control))
            | Message::Image(_, image_window::Message::Reading(control))
                if matches!(control, ReadingControl::Speed(_) | ReadingControl::Link(_)) =>
            {
                self.save_reading_control(control);
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::WidthMarginsChosen(choice)) => {
                self.update_inner(Message::WidthMargins(choice))
            }
            #[cfg(target_os = "macos")]
            Message::Image(doc, image_window::Message::LinkScrolling)
            | Message::Markdown(doc, markdown::Message::LinkScrolling)
                if self.locate(doc).is_some_and(|(w, _)| self.windows[&w].comparison_state.is_some()) =>
            {
                if let Some((w, _)) = self.locate(doc)
                    && !self.quit_in_progress()
                {
                    self.windows.get_mut(&w).unwrap().toggle_pair_link(doc);
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(doc, pdf_window::Message::WindowAction(Action::LinkScrolling)) => {
                if let Some((id, _)) = self.locate(doc)
                    && !self.quit_in_progress()
                    && self.pdf_mut(doc).is_some_and(|pdf| {
                        pdf.reading.split_options || pdf.reading.open_panel() == Some(prev::ui::reading::controls::Panel::Split)
                    })
                {
                    self.windows.get_mut(&id).unwrap().toggle_pair_link(doc);
                }
                Task::none()
            }
            Message::Pdf(
                id,
                pdf_window::Message::WindowAction(
                    action @ (Action::CompareTabs | Action::SwapSides),
                ),
            ) => {
                if action == Action::SwapSides {
                    return self.perform(id, action);
                }
                // Comparing tabs opens a separate chooser.
                let close =
                    self.update_inner(Message::Pdf(id, pdf_window::Message::Overflow(None)));
                Task::batch([close, self.perform(id, action)])
            }
            Message::Pdf(
                _,
                pdf_window::Message::LaserPrefsChanged(color, tail, gravity, duration, size),
            ) => {
                self.save_and_broadcast_laser_prefs(color, tail, gravity, duration, size);
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(_, pdf_window::Message::MarkupBarChanged(layout)) => {
                self.settings.markup_bar = (layout != Default::default()).then(|| layout.clone());
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                for tab in self
                    .windows
                    .values_mut()
                    .flat_map(|window| &mut window.tabs)
                {
                    if let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.set_markup_layout(layout.clone());
                    }
                }
                Task::none()
            }
            Message::Pdf(_, pdf_window::Message::ColorPrefsChanged(prefs))
            | Message::Image(
                _,
                image_window::Message::Markup(_, pdf_window::Message::ColorPrefsChanged(prefs)),
            ) => {
                self.settings.recent_colors = prefs.recent_colors.clone();
                self.settings.custom_swatches = prefs.custom_swatches.clone();
                self.settings.palette_overrides = prefs.palette_overrides.clone();
                if !self.settings_unreadable && self.settings_error.is_none() {
                    self.save_settings();
                }
                self.broadcast_color_prefs();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::Favorite(pdf_window::FavoriteEvent::Use(key))) => {
                // Publish the whole recipe in one step, before the next
                // slider change or another window can reuse stale defaults.
                let mut tools = self.settings.markup_tools.unwrap_or_default();
                let task = self.with_pdf(id, |pdf| pdf.use_favorite(key, &mut tools));
                self.save_and_broadcast_markup_tools(tools);
                task
            }
            Message::Pdf(_, pdf_window::Message::MarkupSettingChanged(setting))
            | Message::Image(
                _,
                image_window::Message::Markup(
                    _,
                    pdf_window::Message::MarkupSettingChanged(setting),
                ),
            ) => {
                let mut tools = self.settings.markup_tools.unwrap_or_default();
                setting.apply(&mut tools);
                self.save_and_broadcast_markup_tools(tools);
                Task::none()
            }
            Message::Pdf(id, message) => {
                self.title_press =
                    matches!(message, pdf_window::Message::DragDocumentTitle).then_some(id);
                if matches!(
                    message,
                    pdf_window::Message::SearchReturn { .. }
                        | pdf_window::Message::DismissSearchInput
                        | pdf_window::Message::Viewer(
                            prev::pdf::viewer::PdfMessage::SearchChanged(_)
                        )
                ) && !self.document_keyboard_available(id)
                {
                    return Task::none();
                }
                if self.system_terminating
                    && matches!(
                        message,
                        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel)
                    )
                {
                    self.stop_closing(id);
                }
                let new_split_orientation = match &message {
                    pdf_window::Message::SetSplitOrientation(o)
                    | pdf_window::Message::ToggleSplitOrientation(o) => Some(*o),
                    _ => None,
                };
                #[cfg(target_os = "macos")]
                let before = matches!(
                    &message,
                    pdf_window::Message::Viewer(
                        prev::pdf::viewer::PdfMessage::UserViewChanged(_)
                            | prev::pdf::viewer::PdfMessage::ScrollBy { .. }
                            | prev::pdf::viewer::PdfMessage::Pan { .. }
                    )
                )
                .then(|| self.linked_y(id))
                .flatten();
                let task = self.with_pdf(id, |pdf| pdf.update(message));
                #[cfg(target_os = "macos")]
                if let Some(before) = before {
                    return Task::batch([task, self.follow_scroll(id, before)]);
                }
                if let Some(orientation) = new_split_orientation {
                    self.save_and_broadcast_split_orientation(orientation);
                }
                task
            }
            #[cfg(target_os = "macos")]
            Message::Image(id, image_window::Message::AskTrash) => match self.locate(id) {
                Some((window, _)) if self.active(window) == Some(id) => {
                    self.trash_front(window, id)
                }
                _ => Task::none(),
            },
            #[cfg(target_os = "macos")]
            Message::Image(id, message @ image_window::Message::ImageRenamed(index, ..)) => {
                // The active photo can change during a move. Let the image
                // reader validate its load ticket and compare that same slot.
                let before = self.images_mut(id).and_then(|v| v.item_path(index)).map(Path::to_owned);
                let task = self.with_images(id, |images| images.update(message));
                if let Some(old) = before
                    && let Some(new) = self.images_mut(id).and_then(|v| v.item_path(index))
                    && new != old
                {
                    let new = new.to_owned();
                    return Task::batch([task, self.renamed_recent(id, &old, new)]);
                }
                task
            }
            Message::Image(id, message) => {
                self.title_press =
                    matches!(message, image_window::Message::DragTitle).then_some(id);
                if let image_window::Message::FilmstripEdit(index, _) = &message
                    && let Some(path) = self.images_mut(id).and_then(|im| im.item_path(*index)).map(Path::to_owned)
                {
                    self.join_photo_if_open(id, &path);
                }
                if matches!(
                    message,
                    image_window::Message::Close(
                        image_window::CloseChoice::Cancel | image_window::CloseChoice::Export
                    )
                ) && let Some(Scope::Window(window)) = self.close_prompts.remove(&id)
                    && let Some(window) = self.windows.get_mut(&window)
                {
                    window.confirmed_photo_closes.clear();
                }
                if self.system_terminating
                    && matches!(
                        message,
                        image_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel)
                            | image_window::Message::Close(image_window::CloseChoice::Cancel)
                    )
                {
                    self.stop_closing(id);
                }
                // An export with markup finishes as MarkupExported.
                if let image_window::Message::Exported(_, _, result)
                | image_window::Message::MarkupExported(_, _, _, result) = &message
                {
                    self.image_exported(id, result);
                }
                let new_split_orientation = match &message {
                    image_window::Message::SetSplitOrientation(o)
                    | image_window::Message::ToggleSplitOrientation(o) => Some(*o),
                    _ => None,
                };
                let laser_pref_change = matches!(
                    &message,
                    image_window::Message::Laser(
                        prev::pdf::window::laser::Event::SetColor(_)
                            | prev::pdf::window::laser::Event::SetTail(_)
                            | prev::pdf::window::laser::Event::SetGravity(_)
                            | prev::pdf::window::laser::Event::SetDuration(_)
                            | prev::pdf::window::laser::Event::SetSize(_),
                    )
                );
                let task = self.with_images(id, |images| images.update(message));
                if let Some(orientation) = new_split_orientation {
                    self.save_and_broadcast_split_orientation(orientation);
                }
                if laser_pref_change
                    && let Some(images) = self.images_mut(id)
                {
                    let (c, t, g, d, s) = (
                        images.laser.color,
                        images.laser.tail,
                        images.laser.gravity,
                        images.laser.duration,
                        images.laser.size,
                    );
                    self.save_and_broadcast_laser_prefs(c, t, g, d, s);
                }
                task
            }
            #[cfg(target_os = "macos")]
            Message::Markdown(id, markdown::Message::Renamed(from, result)) => {
                let moved = match &result {
                    prev_pdf::worker::RenameMove::Moved { path, .. } => Some(path.clone()),
                    _ => None,
                };
                let task = self.update_markdown(id, |md| {
                    md.update(markdown::Message::Renamed(from.clone(), result))
                });
                let refresh = moved.map_or_else(Task::none, |new| self.renamed_recent(id, &from, new));
                Task::batch([task, refresh])
            }
            Message::Markdown(id, message) => {
                self.title_press = matches!(message, markdown::Message::DragTitle).then_some(id);
                if matches!(
                    message,
                    markdown::Message::SearchReturn { .. } | markdown::Message::SearchChanged(_)
                ) && !self.document_keyboard_available(id)
                {
                    return Task::none();
                }
                if matches!(
                    message,
                    markdown::Message::LeaveDecision(markdown::LeaveChoice::Cancel)
                ) {
                    if let Some(Scope::Window(window)) = self.close_prompts.remove(&id)
                        && let Some(window) = self.windows.get_mut(&window)
                    {
                        window.confirmed_photo_closes.clear();
                    }
                    if self.system_terminating {
                        self.stop_closing(id);
                    }
                }
                let new_split_orientation = match &message {
                    markdown::Message::SetSplitOrientation(o)
                    | markdown::Message::ToggleSplitOrientation(o) => Some(*o),
                    _ => None,
                };
                let laser_pref_change = matches!(
                    &message,
                    markdown::Message::Laser(
                        prev::pdf::window::laser::Event::SetColor(_)
                            | prev::pdf::window::laser::Event::SetTail(_)
                            | prev::pdf::window::laser::Event::SetGravity(_)
                            | prev::pdf::window::laser::Event::SetDuration(_)
                            | prev::pdf::window::laser::Event::SetSize(_),
                    )
                );
                let task = self.update_markdown(id, |document| document.update(message));
                if let Some(orientation) = new_split_orientation {
                    self.save_and_broadcast_split_orientation(orientation);
                }
                if laser_pref_change
                    && let Some(doc) = self.markdown_mut(id)
                {
                    let (c, t, g, d, s) = (
                        doc.laser.color,
                        doc.laser.tail,
                        doc.laser.gravity,
                        doc.laser.duration,
                        doc.laser.size,
                    );
                    self.save_and_broadcast_laser_prefs(c, t, g, d, s);
                }
                let Some(document) = self.markdown_mut(id) else {
                    return task;
                };
                let outline_change = document.take_outline_change();
                let drag_started = document.take_drag_started();
                let path = document.path().to_path_buf();
                let mut paths = Vec::new();
                let mut close_confirmed = false;
                for effect in document.take_effects() {
                    match effect {
                        markdown::Effect::OpenPath(p) => paths.push(p),
                        markdown::Effect::CloseConfirmed => close_confirmed = true,
                    }
                }
                let place_save = if let Some(open) = outline_change {
                    self.schedule_place(
                        id,
                        prev_store::places::Place {
                            page: 0,
                            x: 0.0,
                            y: 0.0,
                            zoom: 1.0,
                            fit: None,
                            layout: prev_store::places::Layout::Continuous,
                            sidebar: open.then_some(prev_store::places::SavedSidebar::Outline),
                            sidebar_only: true,
                        },
                    )
                } else {
                    Task::none()
                };
                if drag_started {
                    self.drag_origin = Some(id);
                    self.drag_whole = self.title_press.take() == Some(id);
                }
                if let Some(tab) = self.tab_mut(id)
                    && let Content::Document(document) = &mut tab.content
                    && document.path != path
                {
                    document.path = path;
                }
                let opened = self.locate(id).map_or_else(Task::none, |(window, _)| {
                    self.open_from(paths, OpenFrom::Window(window))
                });
                let closing = if close_confirmed {
                    match self.close_prompts.remove(&id) {
                        Some(Scope::Quit) => self.begin_quit(),
                        Some(Scope::Window(window)) => self.begin_close(window, Some(id)),
                        _ => self.begin_tab_close(id, true),
                    }
                } else {
                    Task::none()
                };
                Task::batch([task, place_save, opened, closing])
            }
            Message::SystemTheme(mode) => {
                // iced reports no preference when the portal is slow to
                // answer at startup, which can come after the portal's own
                // light or dark: keep that.
                if mode == iced::theme::Mode::None && self.system_mode != iced::theme::Mode::None {
                    return Task::none();
                }
                self.system_mode = mode;
                self.refresh_theme();
                // A change of accent often comes with one of mode.
                read_system_accent()
            }
            Message::SystemAccent(accent) => {
                self.system_accent =
                    accent.map(|(red, green, blue)| Color::from_rgb8(red, green, blue));
                self.refresh_theme();
                Task::none()
            }
            Message::Frame(now) => {
                let ids: Vec<_> = self
                    .windows
                    .values()
                    .map(|window| window.active_tab().id)
                    .collect();
                for &id in &ids {
                    if let Some(md) = self.markdown_mut(id) {
                        md.prune_laser(now);
                    }
                    if let Some(images) = self.images_mut(id) {
                        images.prune_laser(now);
                    }
                }
                Task::batch(
                    ids.into_iter()
                        .map(|id| self.with_pdf(id, |pdf| pdf.bench_frame(now))),
                )
            }
            Message::SurfaceKnown(id, surface) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.surface = surface;
                }
                // Drops on Windows go to a target registered on each window;
                // on macOS each window registers the types it takes.
                #[cfg(windows)]
                if let Some(handle) = surface {
                    prev::dnd::register(handle);
                }
                #[cfg(target_os = "macos")]
                return self.sync_title_bar(id, true);
                #[cfg(not(target_os = "macos"))]
                Task::none()
            }
            Message::WindowClosed(id) => {
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| window.closing_native)
                {
                    self.remember_closed(id, None);
                }
                let Some(window) = self.windows.remove(&id) else {
                    return self.exit_if_done();
                };
                self.focus_order.retain(|&window| window != id);
                if self.focused == Some(id) {
                    self.focused = self.focus_order.last().copied();
                }
                prev_frame_timing::remove(id);
                #[cfg(target_os = "macos")]
                forget_paced_window(id);
                #[cfg(target_os = "macos")]
                if let Some(surface) = window.surface {
                    prev::dnd::set_surface_blocked(surface, false);
                }
                let mut saves = Vec::new();
                for tab in window.tabs {
                    self.session.forget_tab(tab.id);
                    self.doc_gone(tab.id);
                    self.carried.remove(&tab.id);
                    self.closing.remove(&tab.id);
                    self.close_prompts.remove(&tab.id);
                    if let Content::Document(Document {
                        pdf: Some(mut pdf), ..
                    }) = tab.content
                    {
                        if let Some(place) = pdf.take_pending_sidebar_place() {
                            self.dirty_places.remove(&tab.id);
                            if let Err(error) = self.places.remember(pdf.path(), place) {
                                eprintln!("Could not save PDF reading place: {error}");
                            }
                        } else {
                            self.flush_place(tab.id, pdf.path());
                        }
                        let Some(flush) = pdf.flush() else {
                            continue;
                        };
                        self.pending_saves += 1;
                        saves.push(flush.map(|_| Message::FinalSaveDone));
                    }
                }
                Task::batch(saves.into_iter().chain([self.exit_if_done()]))
            }
            #[cfg(target_os = "macos")]
            Message::TitleBarMeasured(id, height) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.title_bar = height;
                }
                self.arrived(id)
            }
            Message::TitleBarDoubleClicked(id) => {
                #[cfg(target_os = "macos")]
                return with_live_title_bar(id, |handle| {
                    prev::title_bar_macos::double_clicked(handle);
                    Message::Nothing
                });
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = id;
                    Task::none()
                }
            }
            Message::Resized(id, size) => {
                #[cfg(target_os = "macos")]
                if let Some(old_width) = self.windows.get(&id).map(|window| window.size.width)
                    && let Some(doc) = self.active(id)
                    && let Some(pdf) = self.pdf_mut(doc)
                {
                    if size.width < old_width {
                        pdf.toolbar_focus_lost();
                    }
                    pdf.resize_customizer(size.width);
                }
                if let Some(window) = self.windows.get_mut(&id) {
                    // The native full-screen control reports the new size
                    // before the async mode query tells us why it changed.
                    if !window.fullscreen {
                        window.windowed_frame = Some((window.size, window.position));
                    }
                    window.size = size;
                    window.strip.show_active();
                }
                Task::batch([
                    #[cfg(target_os = "macos")]
                    self.sync_title_bar(id, true),
                    window::mode(id).map(move |mode| Message::ModeKnown(id, mode)),
                ])
            }
            Message::ModeKnown(id, mode) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.show_fullscreen(mode == window::Mode::Fullscreen);
                }
                #[cfg(target_os = "macos")]
                return self.sync_title_bar(id, true);
                #[cfg(not(target_os = "macos"))]
                Task::none()
            }
            Message::PointerMoved(id, point) => {
                let Some(doc) = self.active(id) else {
                    return Task::none();
                };
                if let Some(images) = self.images_mut(doc) {
                    images.pointer_at(point);
                }
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let size = window.size;
                let outside =
                    point.x < 0.0 || point.y < 0.0 || point.x > size.width || point.y > size.height;
                self.with_pdf(doc, |pdf| {
                    if outside {
                        pdf.drag_pages_out()
                    } else {
                        pdf.thumbnail_drag_moved_in_window(point)
                    }
                })
            }
            Message::FileDropped(id, path) => {
                // No drop position comes with it; take the window's middle.
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let (x, y) = (window.size.width / 2.0, window.size.height / 2.0);
                if window.settings_open
                    || (window.strip.over.get() && window.strip.bounds.get().is_some())
                {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                if let Some(c) = window.choosing() {
                    return self.choose(c.ticket, paired::Choice::Files(Ok(vec![path])));
                }
                let doc = window.active_tab().id;
                let dropped = prev::drag::Dropped::Files(vec![path]);
                self.drop_in(doc, x, y, prev::drag::Action::Copy, dropped, self.control)
            }
            Message::DropDecodedTargeted(id, x, y, action, dropped, to_panel, target) => {
                self.drop_in_targeted(id, (x, y), action, dropped, to_panel, target)
            }
            Message::CloseRequested(id) => self.begin_close(id, None),
            Message::FinalSaveDone => {
                self.pending_saves = self.pending_saves.saturating_sub(1);
                self.exit_if_done()
            }
            #[cfg(target_os = "macos")]
            Message::ShareWaitOver(id, ticket) => {
                if let Some(wait) = &self.share_wait
                    && wait.doc == id
                    && wait.ticket == ticket
                {
                    self.share_wait = None;
                    prev::share_macos::drop_pending();
                    if let Some(tab) = self.tab_mut(id) {
                        tab.notice = Some(prev::fl!("app-share-still-saving"));
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ShareDiskChecked(id, ticket, edits, path, matches) => {
                if let Some(wait) = &mut self.share_wait
                    && wait.doc == id
                    && wait.ticket == ticket
                {
                    wait.checking_disk = false;
                    if wait.path == path
                        && self.save_state(id) == SaveState::Saved
                        && self.pdf_mut(id).is_some_and(|pdf| pdf.edits() == edits)
                    {
                        if matches {
                            self.finish_share();
                        } else {
                            self.share_wait = None;
                            prev::share_macos::drop_pending();
                        }
                    }
                }
                Task::none()
            }
            Message::CloseWaitOver(id, wait) => {
                if self
                    .closing
                    .get(&id)
                    .is_some_and(|closing| closing.ticket == wait)
                {
                    return self.close_wait_over(id);
                }
                Task::none()
            }
            Message::SystemQuitReady(_) => Task::none(),
            #[cfg(target_os = "macos")]
            Message::SystemQuitWaitOver(ticket) => {
                if self.system_terminating && self.system_quit_ticket == ticket {
                    if let Some(id) = self.closing.keys().next().copied() {
                        return self.close_wait_over(id);
                    }
                    self.cancel_quit();
                }
                Task::none()
            }
            Message::Key(id, Key::Named(keyboard::key::Named::Tab), modifiers)
                if !modifiers.command() && !modifiers.alt() && !modifiers.control() =>
            {
                use iced::advanced::widget::{operate, operation};
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let layer = self.keyboard_layer(id, window);
                let doc = window.active_tab().id;
                let scope = if layer == KeyboardLayer::Settings {
                    settings_view::settings_scroll_id(id)
                } else if layer == KeyboardLayer::MarkdownPrompt
                    && let Some(scope) = window.active_markdown().and_then(MarkdownWindow::edit_sheet_id)
                {
                    scope.clone()
                } else {
                    window.tab_scope.clone()
                };
                if layer == KeyboardLayer::Reader
                    && self.pdf_mut(doc).is_some_and(|pdf| pdf.editing_note())
                {
                    let focus = if modifiers.shift() {
                        pdf_window::Message::FocusNoteTitle
                    } else {
                        pdf_window::Message::FocusNoteBody
                    };
                    return self.with_pdf(doc, |pdf| pdf.update(focus));
                }
                if modifiers.shift() {
                    operate(operation::scope(scope, operation::focusable::focus_previous()))
                } else {
                    operate(operation::scope(scope, operation::focusable::focus_next()))
                }
            }
            Message::Key(id, key, modifiers) => {
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                if shortcuts::typing_key(&key, modifiers) && self.blocks_shortcut_input(id) {
                    return Task::none();
                }
                match self.keyboard_layer(id, window) {
                    KeyboardLayer::Reader => {}
                    KeyboardLayer::Settings => return self.settings_key(id, &key, modifiers),
                    _ => {
                        let doc = window.active_tab().id;
                        return shortcuts::lookup(&key, modifiers)
                            .map_or_else(Task::none, |action| self.shortcut(doc, action));
                    }
                }
                if let Some(task) = self.start_key(id, &key, modifiers) {
                    return task;
                }
                self.active(id)
                    .map_or_else(Task::none, |doc| self.document_key(doc, key, modifiers))
            }
            Message::StartArrowCaptured(id, key, modifiers) => {
                // ⌘⌫ and ⌘A the filter field took: for the list only while
                // the filter is empty, so they never both edit the filter
                // and pick or move files (wish 173).
                #[cfg(target_os = "macos")]
                if start_list_key(&key, modifiers) {
                    return self
                        .start_list_key(id, &key, true)
                        .unwrap_or_else(Task::none);
                }
                self.start_key(id, &key, modifiers)
                    .unwrap_or_else(Task::none)
            }
            Message::Modifiers(id, modifiers) => {
                let Some(doc) = self.active(id) else {
                    return Task::none();
                };
                // Shift, or Command on macOS, moves dropped pages instead of
                // copying them; Ctrl puts drops in the sidebar.
                self.control = prev::dnd::sidebar_shortcut(modifiers);
                self.modifiers = modifiers;
                prev::dnd::set_prefer_move(
                    modifiers.shift() || (cfg!(target_os = "macos") && modifiers.logo()),
                );
                if let Some(pdf) = self.pdf_mut(doc) {
                    pdf.set_modifiers(modifiers);
                }
                if let Some(images) = self.images_mut(doc) {
                    images.set_modifiers(modifiers);
                }
                // A key press and release can share a frame. Forward both in
                // order even when the article is covered or being edited.
                if let Some(md) = self.markdown_mut(doc) {
                    md.set_modifiers(modifiers);
                }
                Task::none()
            }
            Message::StorageDraft(storage, text) => {
                self.storage_drafts[storage.index()] = text;
                self.storage_errors[storage.index()] = None;
                Task::none()
            }
            Message::MakeDefaultApp => {
                self.default_app = None;
                Task::perform(default_app::make_default(), Message::DefaultAppDone)
            }
            Message::DefaultAppDone(result) => {
                self.default_app = Some(result);
                refresh_default_app_status()
            }
            Message::DefaultAppStatus(status) => {
                self.default_app_status = status;
                Task::none()
            }
            Message::StorageApply(storage) => {
                let typed = PathBuf::from(self.storage_drafts[storage.index()].trim());
                self.set_storage(storage, typed);
                Task::none()
            }
            Message::StorageEdit(storage) => {
                self.storage_editing = Some(storage);
                iced::widget::operation::focus(settings_view::storage_input_id(storage))
            }
            Message::StorageChoose(storage) => {
                let path = storage.path(&self.settings);
                let current = match storage {
                    Storage::Bookmarks => path.parent().map(std::path::Path::to_path_buf),
                    _ => Some(path.to_path_buf()),
                }
                .filter(|folder| folder.is_dir());
                Task::perform(
                    dialog::choose_folder(storage.choose_title(), current),
                    move |result| Message::StorageChosen(storage, result),
                )
            }
            Message::StorageChosen(storage, Ok(Some(folder))) => {
                let path = match storage {
                    // A folder for the bookmarks file keeps its name.
                    Storage::Bookmarks => folder.join(
                        self.settings
                            .bookmarks
                            .file_name()
                            .unwrap_or(std::ffi::OsStr::new("bookmarks.toml")),
                    ),
                    _ => folder,
                };
                self.set_storage(storage, path);
                Task::none()
            }
            Message::StorageChosen(_, Ok(None)) => Task::none(),
            Message::StorageChosen(_, Err(error)) => {
                self.settings_error = Some(prev::fl!("app-file-dialog-failed", error = error));
                Task::none()
            }
            Message::AnimationsToggled(enabled) => {
                self.settings.animations = enabled;
                self.apply_motion();
                self.save_settings();
                Task::none()
            }
            Message::RecentPreviewsToggled(enabled) => {
                let was = self.recent_previews;
                match &self.recent_previews_file {
                    Some(path) => match previews_switch::set(path, enabled) {
                        Ok(()) => {
                            self.recent_previews = enabled;
                            self.recent_previews_error = None;
                        }
                        // The switch shows what the file says, which the
                        // next launch will read, when that is known, and
                        // otherwise stays as it was; either way Settings
                        // says the choice was not saved.
                        Err(failed) => {
                            if let Some(now) = failed.now {
                                self.recent_previews = now;
                            }
                            self.recent_previews_error = Some(if failed.now.is_some() {
                                prev::fl!("settings-save-failed", error = failed.error.to_string())
                            } else {
                                prev::fl!(
                                    "settings-previews-unknown",
                                    error = failed.error.to_string()
                                )
                            });
                        }
                    },
                    None => {
                        self.recent_previews_error = Some(prev::fl!("settings-no-location"));
                    }
                }
                if self.recent_previews == was {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                let switched = self.previews_switched();
                #[cfg(not(target_os = "macos"))]
                let switched = Task::none();
                switched
            }
            #[cfg(not(target_os = "macos"))]
            Message::OverlayTransparency(percent) => {
                self.settings.overlay_transparency = percent;
                ui::component::set_floating_transparency(percent);
                Task::none()
            }
            #[cfg(not(target_os = "macos"))]
            Message::CornerRadius(radius) => {
                self.settings.corner_radius = radius;
                ui::shape::set_surface(radius);
                Task::none()
            }
            // Sliders save when let go, not on every step.
            #[cfg(not(target_os = "macos"))]
            Message::SliderReleased => {
                self.save_settings();
                Task::none()
            }
            Message::CloseSettings(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.settings_open = false;
                }
                self.storage_editing = None;
                self.focus_start(id, false)
            }
            Message::Pointer(id, inside) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.pointer_inside = inside;
                    window.active_tab_mut().set_pointer_inside(inside);
                }
                Task::none()
            }
            Message::AutoHideToolbarToggled(enabled) => {
                self.settings.auto_hide_toolbar = enabled;
                #[cfg(test)]
                ui::component::set_floating_bars_for_thread(enabled);
                #[cfg(not(test))]
                ui::component::set_floating_bars(enabled);
                self.save_settings();
                Task::none()
            }
            Message::MouseReleased(id) => {
                if let Some(start) = self.start_mut(id) {
                    start.pressed = None;
                }
                let Some(doc) = self.active(id) else {
                    return Task::none();
                };
                // A release may belong to a different window or be captured above the canvas.
                #[cfg(target_os = "macos")]
                for window in self.windows.values() {
                    if let Content::Document(doc) = &window.active_tab().content
                        && let Some(viewer) = doc.pdf.as_ref().and_then(|pdf| pdf.viewer())
                    {
                        viewer.interrupt_hand_drag();
                    }
                }
                let mut tasks = Vec::new();
                if self
                    .pdf_mut(doc)
                    .and_then(|pdf| pdf.viewer())
                    .is_some_and(|viewer| viewer.eraser_active())
                {
                    tasks.push(self.with_pdf(doc, |pdf| {
                        pdf.update(pdf_window::Message::Viewer(
                            prev::pdf::viewer::PdfMessage::CancelPress,
                        ))
                    }));
                }
                if self.pdf_mut(doc).is_some_and(|pdf| pdf.wants_release()) {
                    tasks.push(self.with_pdf(doc, |pdf| {
                        pdf.update(pdf_window::Message::ThumbnailsReleased)
                    }));
                }
                Task::batch(tasks)
            }
            Message::Perform(id, action) => self
                .active(id)
                .map_or_else(Task::none, |doc| self.perform(doc, action)),
            Message::StartOpen(window, path) => self.open_from(vec![path], OpenFrom::Start(window)),
            Message::DialogFinished(from, id, result) => match result {
                Ok(paths) => self.open_from(paths, from),
                Err(error) => {
                    if let Some(tab) = self.tab_mut(id) {
                        tab.notice = Some(prev::fl!("app-file-dialog-failed", error = error));
                    }
                    Task::none()
                }
            },
            Message::WidthMargins(choice) => {
                self.settings.width_margins = choice;
                self.save_settings();
                let mut tasks = Vec::new();
                for tab in self.windows.values_mut().flat_map(|w| &mut w.tabs) {
                    if let Content::Document(document) = &mut tab.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        let id = tab.id;
                        tasks.push(pdf.set_width_margins(choice).map(move |m| Message::Pdf(id, m)));
                    }
                }
                Task::batch(tasks)
            }
            Message::OpenInTabs(tabs) => {
                self.settings.open_in_tabs = tabs;
                self.save_settings();
                Task::none()
            }
            Message::Combine(msg) => self.update_combine(msg),
            Message::LiveTextOcrToggled(enabled) => {
                self.settings.live_text_ocr = enabled;
                self.save_settings();
                let mut tasks = Vec::new();
                for window in self.windows.values_mut() {
                    for tab in &mut window.tabs {
                        let doc_id = tab.id;
                        if let Content::Document(doc) = &mut tab.content
                            && let Some(pdf) = &mut doc.pdf
                        {
                            tasks.push(
                                pdf.set_live_text_enabled(enabled)
                                    .map(move |m| Message::Pdf(doc_id, m)),
                            );
                        }
                    }
                }
                Task::batch(tasks)
            }
            Message::AskBeforeTrashToggled(asks) => {
                self.settings.ask_before_trash = asks;
                self.save_settings();
                Task::none()
            }
            Message::SelectionPillToggled(enabled) => {
                self.settings.selection_pill = enabled;
                self.save_settings();
                for window in self.windows.values_mut() {
                    for tab in &mut window.tabs {
                        if let Content::Document(doc) = &mut tab.content {
                            if let Some(pdf) = &mut doc.pdf {
                                pdf.set_selection_pill_enabled(enabled);
                            }
                            if let Some(md) = &mut doc.markdown {
                                md.set_selection_pill_enabled(enabled);
                            }
                        }
                    }
                }
                Task::none()
            }
            Message::AppearanceSelected(appearance) => {
                self.settings.appearance = appearance;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::LanguageSelected(tag) => {
                self.settings.language = tag;
                prev::i18n::set_language(self.settings.chosen_language());
                #[cfg(target_os = "macos")]
                prev::menu_macos::install();
                // Without a keyboard layout, fields follow the interface.
                self.apply_input_direction();
                self.save_settings();
                Task::none()
            }
            Message::InputLanguageSelected(tag) => {
                self.settings.input_language = tag;
                self.apply_input_direction();
                self.save_settings();
                Task::none()
            }
            Message::KeyboardDirection(right_to_left) => {
                self.keyboard_rtl = right_to_left;
                self.apply_input_direction();
                Task::none()
            }
            Message::AnimationsEnabled(enabled) => {
                self.system_animations = enabled != Some(false);
                self.apply_motion();
                Task::none()
            }
            Message::DismissNotice(id) => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.notice = None;
                }
                Task::none()
            }
            Message::AccentSlotClicked(index, hex) => {
                if let Some(picker) = self.accent_picker.as_mut()
                    && picker.replace_mode
                {
                    let replacement = ui::color_picker::format_hex(picker.rgb());
                    self.settings
                        .palette_overrides
                        .entry("accent".to_owned())
                        .or_default()
                        .insert(index.to_string(), replacement.clone());
                    self.settings.accent_color = Some(replacement.clone());
                    push_recent_color(&mut self.settings.recent_colors, replacement);
                    picker.replace_mode = false;
                    self.save_settings();
                    self.refresh_theme();
                    return Task::none();
                }
                if let Some(picker) = self.accent_picker.as_mut()
                    && let Some(rgb) = ui::color_picker::parse_hex(&hex)
                {
                    picker.set_rgb(rgb);
                }
                self.settings.accent_color = Some(hex);
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::AccentPickerToggle => {
                if self.accent_picker.is_some() {
                    self.accent_picker = None;
                } else {
                    let c = chosen_accent(&self.settings);
                    let [r, g, b, _] = c.into_rgba8();
                    self.accent_picker = Some(ui::color_picker::State::from_rgb([r, g, b]));
                }
                Task::none()
            }
            Message::AccentPickerAction(action) => {
                let Some(picker) = self.accent_picker.as_mut() else {
                    return Task::none();
                };
                match picker.apply(action) {
                    ui::color_picker::Outcome::None => Task::none(),
                    ui::color_picker::Outcome::Preview(rgb) => {
                        let hex = ui::color_picker::format_hex(rgb);
                        self.settings.accent_color = Some(hex);
                        self.refresh_theme();
                        Task::none()
                    }
                    ui::color_picker::Outcome::Commit(rgb) => {
                        let hex = ui::color_picker::format_hex(rgb);
                        self.settings.accent_color = Some(hex.clone());
                        self.settings
                            .custom_swatches
                            .insert("accent".to_owned(), hex.clone());
                        push_recent_color(&mut self.settings.recent_colors, hex);
                        self.save_settings();
                        self.refresh_theme();
                        Task::none()
                    }
                    ui::color_picker::Outcome::StartEyedropper => {
                        #[cfg(target_os = "macos")]
                        {
                            let rx = prev::color_sampler_macos::start_sample();
                            Task::perform(
                                async move { rx.await.ok().flatten() },
                                Message::AccentEyedropperPicked,
                            )
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            Task::none()
                        }
                    }
                    ui::color_picker::Outcome::RestoreDefaults => {
                        self.settings.palette_overrides.remove("accent");
                        self.save_settings();
                        Task::none()
                    }
                }
            }
            Message::AccentEyedropperPicked(picked) => {
                if let Some(picker) = self.accent_picker.as_mut() {
                    picker.sampling = false;
                    if let Some(rgb) = picked {
                        picker.set_rgb(rgb);
                        let hex = ui::color_picker::format_hex(rgb);
                        self.settings.accent_color = Some(hex.clone());
                        self.settings
                            .custom_swatches
                            .insert("accent".to_owned(), hex.clone());
                        push_recent_color(&mut self.settings.recent_colors, hex);
                        self.save_settings();
                        self.refresh_theme();
                    }
                }
                Task::none()
            }
            Message::ColorChoiceSelected(choice) => {
                if choice != settings::ColorChoice::Custom {
                    self.accent_picker = None;
                }
                self.settings.set_color_choice(choice);
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::CoveToneSelected(tone) => {
                self.settings.cove_tone = tone;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::ModelSettings(message) => self.model_settings(message),
            Message::ShortcutEdit(id, edit) => self.edit_shortcut(id, edit),
            #[cfg(target_os = "macos")]
            Message::External(External::RecordedKey(id, key, modifiers)) => {
                if self.shortcut_editor.active() == Some(id) {
                    self.record_shortcut(key, modifiers)
                } else {
                    Task::none()
                }
            }
            Message::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.assistant_tab_shown()
            }
            Message::EdgeSplitDelay(delay) => {
                #[cfg(target_os = "macos")]
                if self.settings.edge_split_delay != delay {
                    for win in self.windows.values_mut() {
                        win.file_split = None;
                    }
                    if let Some(drop) = &mut self.window_drop
                        && matches!(drop.over, Some(window_drop::Over::Edge(..)))
                    {
                        drop.over = None;
                        drop.spot = None;
                        drop.chosen = false;
                    }
                }
                self.settings.edge_split_delay = delay;
                self.save_settings();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::EdgeWake(id, generation) => {
                if let Some(win) = self.windows.get_mut(&id) {
                    let task = win.wake_edge(id, generation);
                    // Wish 275: the spot a Finder file rests on has come up,
                    // so letting go there now opens it beside: the plus
                    // shows at once, before the next drag update.
                    if let Some(surface) = win.surface
                        && win.file_split.is_some_and(|hold| hold.shown() && hold.tab.is_none())
                        && prev::dnd::dragging_info_for(surface).file_count == 1
                    {
                        prev::dnd::set_surface_takes_drop(surface, true);
                    }
                    return task;
                }
                Task::none()
            }
            Message::ReadingDefault(control) => {
                self.save_reading_control(control);
                Task::none()
            }
            Message::LaserGravityToggled(gravity) => {
                let s = &self.settings;
                let (color, tail, duration, size) = (
                    s.laser_color,
                    s.laser_tail,
                    s.laser_trail_duration,
                    s.laser_size,
                );
                self.save_and_broadcast_laser_prefs(color, tail, gravity, duration, size);
                Task::none()
            }
            Message::MoreReadingOptions(shown) => {
                self.more_reading_options = shown;
                Task::none()
            }
            Message::OutsideControlToggled(enabled) => {
                self.settings.outside_control = enabled;
                if !enabled {
                    self.outside_control_off();
                }
                self.save_settings();
                Task::none()
            }
            Message::ForgetAgents => {
                self.settings.allowed_agents.clear();
                self.save_settings();
                Task::none()
            }
            Message::AgentAnswered(allow) => self.agent_answered(allow),
            Message::AgentPromptReady => Task::none(),
            Message::RunAnswered(id, allow) => self.run_answered(id, allow),
            Message::AskBeforeToggled(kind, asks) => {
                kind.set_asks(&mut self.settings.ask_before, asks);
                self.save_settings();
                Task::none()
            }
            Message::ToolAnswer(answer, result) => {
                answer.send(result);
                Task::none()
            }
            Message::ToolReplaced(id, answer, result) => self.image_replaced(id, &answer, result),
            Message::ToolRedact(id, answer, marks) => self.redact(id, &answer, marks),
            Message::ToolPoint(id, answer, page, seconds, rect) => {
                self.point(id, &answer, page, seconds, rect)
            }
            Message::ToolDeferred(answer, name, arguments, tries) => match tools::find(name) {
                Some(tool) => tool.start_after(self, arguments, answer, tries),
                None => Task::none(),
            },
            Message::ToolMarkup(id, route, answer, edits, output) => {
                self.agent_markup(id, route, &answer, edits, output)
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn submit_rename(&mut self, id: DocId) -> Task<Message> {
        let closing = self.closing.contains_key(&id) || self.quitting;
        let share_waiting = self
            .share_wait
            .as_ref()
            .is_some_and(|waiting| waiting.doc == id);
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        if !matches!(
            pdf.name_popover_phase(),
            Some(pdf_window::RenamePhase::Editing)
        ) {
            return Task::none();
        }
        if closing {
            return self.with_pdf(id, pdf_window::PdfWindow::close_name_popover);
        }
        if pdf.has_sibling_tabs() {
            pdf.set_name_popover_error("Close the other tabs for this PDF before renaming it.".into());
            return Task::none();
        }
        if pdf.save_failed() {
            pdf.set_name_popover_error(prev::fl!("rename-save-failed"));
            return Task::none();
        }
        if share_waiting {
            pdf.set_name_popover_error(prev::fl!("rename-share-wait"));
            return Task::none();
        }
        let typed = pdf.name_popover_text().unwrap_or_default();
        let old_path = pdf.path().to_path_buf();
        let current_name = old_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let new_name = match prev::rename::validate_name(&typed, &current_name) {
            Ok(prev::rename::NameChoice::Unchanged) => {
                return self.with_pdf(id, pdf_window::PdfWindow::close_name_popover);
            }
            Ok(prev::rename::NameChoice::Rename(name)) => name,
            Err(message) => {
                pdf.set_name_popover_error(message);
                return Task::none();
            }
        };
        let new_path = old_path.with_file_name(&new_name);
        if self.tab_showing(&new_path).is_some_and(|other| other != id) {
            if let Some(pdf) = self.pdf_mut(id) {
                pdf.set_name_popover_error(prev::fl!("rename-taken"));
            }
            return Task::none();
        }
        let saves_running = self.pdf_mut(id).is_some_and(|pdf| pdf.has_saves_running());
        if !saves_running
            && self
                .pdf_mut(id)
                .is_some_and(|pdf| !pdf.disk_identity_matches())
        {
            if let Some(pdf) = self.pdf_mut(id) {
                pdf.mark_rename_stopped(prev::fl!("rename-changed"));
            }
            return Task::none();
        }
        if saves_running {
            return self.with_pdf(id, move |pdf| pdf.wait_for_rename_settle(new_path));
        }
        // Commit any field or note being typed first.
        let commit = self.with_pdf(id, pdf_window::PdfWindow::commit_typing);
        let settled = self.pdf_mut(id).is_some_and(|pdf| pdf.is_settled());
        if settled {
            let rename = self.with_pdf(id, move |pdf| pdf.begin_rename(new_path));
            return Task::batch([commit, rename]);
        }
        // Not settled: trigger any owed save immediately and wait up to 10 s.
        let save = self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename);
        let wait = self.with_pdf(id, move |pdf| pdf.wait_for_rename_settle(new_path));
        Task::batch([commit, save, wait])
    }

    #[cfg(target_os = "macos")]
    fn settle_renames(&mut self) -> Task<Message> {
        let waiting: Vec<(DocId, PathBuf)> = self
            .windows
            .values()
            .flat_map(|window| &window.tabs)
            .filter_map(|tab| match &tab.content {
                Content::Document(Document { pdf: Some(pdf), .. }) => {
                    pdf.waiting_rename_target().map(|target| (tab.id, target))
                }
                _ => None,
            })
            .collect();
        if waiting.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for (id, target) in waiting {
            if self.closing.contains_key(&id) || self.quitting {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::close_name_popover));
                continue;
            }
            if self
                .share_wait
                .as_ref()
                .is_some_and(|waiting| waiting.doc == id)
            {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(prev::fl!("rename-share-wait"));
                }
                continue;
            }
            let Some(pdf) = self.pdf_mut(id) else {
                continue;
            };
            if pdf.save_failed() {
                pdf.set_name_popover_error(prev::fl!("rename-save-failed"));
                continue;
            }
            if pdf.has_saves_running() {
                continue;
            }
            if !pdf.disk_identity_matches() {
                pdf.mark_rename_stopped(prev::fl!("rename-changed"));
                continue;
            }
            if pdf.is_typing() {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::commit_typing));
                continue;
            }
            if pdf.is_settled() {
                if self.tab_showing(&target).is_some_and(|other| other != id) {
                    if let Some(pdf) = self.pdf_mut(id) {
                        pdf.set_name_popover_error(prev::fl!("rename-taken"));
                    }
                } else {
                    tasks.push(self.with_pdf(id, move |pdf| pdf.begin_rename(target)));
                }
            } else if pdf.needs_write_to_settle() {
                tasks.push(self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename));
            }
        }
        Task::batch(tasks)
    }

    #[cfg(target_os = "macos")]
    fn finish_rename(
        &mut self,
        id: DocId,
        result: Result<prev_pdf::worker::RenameMove, prev_pdf::engine::Error>,
    ) -> Task<Message> {
        use prev_pdf::engine::Error as PdfError;
        use prev_pdf::worker::RenameMove;

        match result {
            Ok(RenameMove::Moved {
                path: new_path,
                identity,
            }) => {
                let Some(tab) = self.tab_mut(id) else {
                    return Task::none();
                };
                let Content::Document(document) = &mut tab.content else {
                    return Task::none();
                };
                let Some(pdf) = document.pdf.as_mut() else {
                    return Task::none();
                };
                let old_path = pdf.path().to_path_buf();
                // Update window path, document record, and close popover in one turn.
                document.path = new_path.clone();
                let close_task = pdf
                    .apply_renamed_path(new_path.clone(), identity)
                    .map(move |message| Message::Pdf(id, message));

                // Relocate version history and bookmarks; keep the document rename
                // if a secondary store fails, showing a passing notice instead.
                let mut notices = Vec::new();
                if let Some(store) = prev_store::versions::VersionStore::default_location() {
                    let pending = pdf.load_version_cleanup(&store, &old_path);
                    if let Err(error) = store.relocate(&old_path, &new_path) {
                        pdf.note_unrelocated_version_path(old_path.clone());
                        notices.push(prev::fl!(
                            "rename-versions-failed",
                            error = error.to_string()
                        ));
                    }
                    let recorded = pending.and_then(|()| {
                        store.set_pending_cleanup(&new_path, pdf.unrelocated_version_paths())?;
                        store.set_pending_cleanup(&old_path, &[])
                    });
                    if let Err(error) = recorded {
                        notices.push(prev::fl!(
                            "rename-version-cleanup-not-recorded",
                            error = error.to_string()
                        ));
                    }
                } else {
                    pdf.note_unrelocated_version_path(old_path.clone());
                    notices.push(prev::fl!(
                        "rename-version-cleanup-not-recorded",
                        error = "version storage is unavailable"
                    ));
                }
                if let Some(store_path) = prev_store::bookmarks::default_path() {
                    let mut store = prev_store::bookmarks::BookmarkStore::load_from(&store_path);
                    if store.relocate(&old_path, &new_path)
                        && let Err(error) = store.save_to(&store_path)
                    {
                        notices.push(prev::fl!(
                            "rename-bookmarks-failed",
                            error = error.to_string()
                        ));
                    }
                }
                if let Some(path) = prev_store::note_folders::default_path() {
                    let moved = prev_store::note_folders::NoteFolderStore::load_from(&path)
                        .and_then(|mut store| {
                            if store.relocate(&old_path, &new_path) {
                                store.save_to(&path)?;
                            }
                            Ok(())
                        });
                    match moved {
                        Ok(()) => pdf.reload_note_folders(),
                        Err(error) => notices.push(prev::fl!(
                            "rename-note-folders-failed",
                            error = error.to_string()
                        )),
                    }
                }
                if !notices.is_empty() {
                    pdf.set_notice(notices.join(" "));
                }

                let save_owed = pdf
                    .write_owed_for_rename()
                    .map(move |message| Message::Pdf(id, message));

                let refresh = self.renamed_recent(id, &old_path, new_path);
                Task::batch([close_task, save_owed, refresh])
            }
            Ok(RenameMove::Stopped(message)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.mark_rename_stopped(message);
                }
                Task::none()
            }
            Ok(RenameMove::Refused(message)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(message);
                }
                self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename)
            }
            Err(PdfError::WritesStopped(_)) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.mark_save_failed_for_rename();
                }
                Task::none()
            }
            Err(_) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_name_popover_error(prev::fl!("rename-failed"));
                }
                self.with_pdf(id, pdf_window::PdfWindow::write_owed_for_rename)
            }
        }
    }

    fn exit_if_done(&self) -> Task<Message> {
        #[cfg(target_os = "macos")]
        let trashing = !self.trash_batches.is_empty();
        #[cfg(not(target_os = "macos"))]
        let trashing = false;
        if !self.quit_in_progress()
            && self.windows.is_empty()
            && self.pending_saves == 0
            && self.open_batches.is_empty()
            && !self.session.checking()
            && !trashing
        {
            prev::drag::clean_up();
            quit()
        } else {
            Task::none()
        }
    }

    fn handle_drag(&mut self, event: DragEvent) -> Task<Message> {
        // The window that started a drag learns how it ended.
        if let DragEvent::SourceEnded { action } = event {
            #[cfg(target_os = "macos")]
            for window in self.windows.values_mut() {
                if window.drag_accepted || window.file_split.is_some_and(|hold| hold.tab.is_none()) {
                    window.clear_file_drag();
                }
            }
            self.drag_whole = false;
            let Some(id) = self.drag_origin.take() else {
                return Task::none();
            };
            return self.with_pdf(id, |pdf| pdf.drag_ended(action));
        }
        let surface = match event {
            DragEvent::Entered { surface, .. }
            | DragEvent::Moved { surface, .. }
            | DragEvent::Left { surface }
            | DragEvent::Dropped { surface, .. } => surface,
            DragEvent::SourceEnded { .. } => return Task::none(),
        };
        self.handle_surface_drag(event, surface, prev::dnd::dragging_info_for(surface))
    }

    /// A title over its own window can show This Document Again, even in
    /// full screen. Only a different window needs permission to move the tab.
    fn carried_by_title(&self, id: window::Id, pages: bool) -> Option<DocId> {
        let doc = self.drag_origin.filter(|_| self.drag_whole && !pages)?;
        let (owner, _) = self.locate(doc)?;
        ((owner == id || self.can_move_tab(doc))
            && !self.window_busy(owner)
            && self.tab(doc).is_some_and(Tab::can_share_pane))
        .then_some(doc)
    }

    /// Whether `path`, as dropped, is the file document `doc` shows: the
    /// title drag's own file, not one swapped in since.
    fn carries_path(&self, doc: DocId, path: &Path) -> bool {
        let Some(Content::Document(d)) = self.tab(doc).map(|tab| &tab.content) else {
            return false;
        };
        let same = |a: &Path, b: &Path| {
            a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
        };
        same(d.shown_path(), path)
    }

    fn handle_surface_drag(
        &mut self,
        event: DragEvent,
        surface: usize,
        drag_info: prev::dnd::DragPayloadInfo,
    ) -> Task<Message> {
        let Some((&id, _)) = self
            .windows
            .iter()
            .find(|(_, window)| window.surface == Some(surface))
        else {
            if matches!(event, DragEvent::Left { .. } | DragEvent::Dropped { .. }) {
                prev::dnd::clear_surface_drag(surface);
            }
            // The receiver may have closed after the last hover.
            if matches!(event, DragEvent::Dropped { .. })
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        };
        // Native modifier state is sampled once per event. Synthetic drags
        // supply their own modifiers, independent of the user's keyboard.
        // During a native drag the cached key event can predate Command
        // joining Control for a screenshot. AppKit has the current chord.
        let to_panel = (cfg!(any(test, not(target_os = "macos"))) && self.control)
            || (!cfg!(test) && prev::dnd::control_held());
        // Cove's page payload has no Finder file count. It can only offer
        // insertion, never the file opener or a split.
        let pages = self.drag_origin
            .and_then(|origin| self.pdf_mut(origin))
            .and_then(|pdf| pdf.outgoing_page_count());
        // Both split spots and vacant panes let the chooser reuse the
        // original document, whether as another view or as a moved tab.
        let carried = self.carried_by_title(id, pages.is_some());
        #[cfg(target_os = "macos")]
        let may_split = self.settings.edge_split_delay.duration().is_some()
            && (self.drag_origin.is_none() || carried.is_some())
            && !to_panel
            && !self.window_busy(id)
            && !self.quit_in_progress();
        let window = self.windows.get_mut(&id).unwrap();
        if matches!(event, DragEvent::Left { .. } | DragEvent::Dropped { .. }) || window.settings_open {
            // Wish 275: no plus once the drag has gone, or over Settings.
            prev::dnd::set_surface_takes_drop(surface, false);
        }
        if matches!(event, DragEvent::Left { .. }) || window.settings_open {
            window.clear_file_drag();
            prev::dnd::clear_surface_drag(surface);
            if let Some(dialog) = self.combine_dialog.as_mut().filter(|d| d.window == Some(id)) {
                dialog.drag_hover = false;
            }
            if matches!(event, DragEvent::Dropped { .. })
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        let indicated = window.file_split.take();
        #[cfg(target_os = "macos")]
        if matches!(event, DragEvent::Moved { .. }) {
            window.file_split = indicated;
        }
        // When `File -> Combine Files…` is open on this window, drags feed
        // straight into the Combine list instead of the document behind it.
        if self
            .combine_dialog
            .as_ref()
            .is_some_and(|d| d.window == Some(id))
        {
            let dialog_id = self.combine_dialog.as_ref().unwrap().id;
            let busy = self.combine_dialog.as_ref().unwrap().is_busy();
            window.drag_hover = false;
            if let Content::Document(Document { pdf: Some(pdf), .. }) =
                &mut window.tabs[window.active].content
            {
                pdf.drag_over(None);
            }
            match event {
                DragEvent::Entered { accepted, .. } => {
                    window.drag_accepted = accepted;
                    // The Combine list takes a drop anywhere over it.
                    prev::dnd::set_surface_takes_drop(surface, accepted && !busy);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = accepted && !busy;
                    }
                    return Task::none();
                }
                DragEvent::Moved { .. } => {
                    prev::dnd::set_surface_takes_drop(surface, window.drag_accepted && !busy);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = window.drag_accepted && !busy;
                    }
                    return Task::none();
                }
                DragEvent::Left { .. } => unreachable!("handled before routing the drag"),
                DragEvent::Dropped {
                    mime, data, action, ..
                } => {
                    window.drag_accepted = false;
                    prev::dnd::clear_surface_drag(surface);
                    if let Some(dialog) = self.combine_dialog.as_mut() {
                        dialog.drag_hover = false;
                    }
                    if action == prev::drag::Action::Move
                        && let Some(origin) = self.drag_origin
                        && let Some(src) = self.pdf_mut(origin)
                    {
                        src.cancel_outgoing_move();
                    }
                    if !busy {
                        if mime == prev::dnd::URI_LIST_MIME {
                            let files: Vec<PathBuf> =
                                prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                                    .iter()
                                    .filter_map(|uri| dialog::file_uri_to_path(uri))
                                    .collect();
                            if !files.is_empty() {
                                return self.update_combine(
                                    combine_ui::CombineMessage::FilesPicked(dialog_id, Ok(files)),
                                );
                            }
                            return self.update_combine(combine_ui::CombineMessage::DropError(
                                dialog_id,
                                "Only PDF files and images can be combined.".to_owned(),
                            ));
                        } else if mime == "application/pdf" && !data.is_empty() {
                            return self.update_combine(combine_ui::CombineMessage::AddPdfBytes(
                                dialog_id, data,
                            ));
                        } else {
                            return self.update_combine(combine_ui::CombineMessage::DropError(
                                dialog_id,
                                "Only PDF files and images can be combined.".to_owned(),
                            ));
                        }
                    }
                    return Task::none();
                }
                DragEvent::SourceEnded { .. } => return Task::none(),
            }
        }
        let point = match &event {
            DragEvent::Entered { x, y, .. }
            | DragEvent::Moved { x, y, .. }
            | DragEvent::Dropped { x, y, .. } => Some(iced::Point::new(*x as f32, *y as f32)),
            _ => None,
        };
        let on_strip = point.is_some_and(|at| window.strip.contains(at));
        let doc = window.active_tab().id;
        let outside_start = matches!(window.active_tab().content, Content::Start(_))
            && point.is_some_and(|at| !start::inside_drop_ring(window.size, at));
        let hover_at = match &event {
            DragEvent::Entered { accepted: true, .. } => point,
            DragEvent::Moved { .. } if window.drag_accepted => point,
            _ => None,
        };
        let previous_hover = window.file_hover.take();
        if let Some(at) = hover_at
            && (drag_info.file_count > 0 || pages.is_some())
            && let Content::Document(d) = &window.active_tab().content
            && (d.pdf.as_ref().is_some_and(|pdf| !pdf.is_image_mode()
                && !(pdf.markup_bar_shown() && drag_info.is_single_image))
                || d.markdown.is_some()
                || d.images.as_ref().is_some_and(|image| !drag_info.is_single_image
                    || !image.drop_on_markup(at.x, at.y, to_panel)))
            && (pages.is_none() || d.pdf.is_some())
        {
            window.file_hover = Some((doc, at, drag_info.file_count));
        }
        #[cfg(target_os = "macos")]
        let split_left = {
            window.drag_rails = may_split && !on_strip && window.file_hover.is_some() && drag_info.file_count == 1;
            window.drag_rails.then(|| window.split_targets(drag_info.is_single_image))
                .flatten().map(|targets| targets[0].bounds())
        };
        #[cfg(not(target_os = "macos"))]
        let split_left = None;
        #[cfg(target_os = "macos")]
        let vacant = point.and_then(|at| window.vacant_at(at));
        #[cfg(target_os = "macos")]
        if let Some(paired::ComparisonState::Choosing(c)) = window.comparison_state.as_mut() {
            c.hovering = vacant.is_some() && match &event {
                DragEvent::Entered { accepted, .. } => *accepted,
                DragEvent::Moved { .. } => window.drag_accepted,
                _ => false,
            };
        }
        #[cfg(target_os = "macos")]
        let edge = (may_split && !on_strip)
        .then(|| window.file_edge(&event, drag_info))
        .flatten();
        #[cfg(target_os = "macos")]
        let wake = if matches!(event, DragEvent::Entered { .. } | DragEvent::Moved { .. }) {
            window.track_edge(id, edge, None, self.settings.edge_split_delay)
        } else {
            Task::none()
        };
        #[cfg(not(target_os = "macos"))]
        let wake = Task::none();
        // Wish 275: what letting go here would do, besides the PDF's own
        // spots, so macOS draws the green plus only where a drop adds or
        // opens: a split spot that has come up, a vacant side of Split
        // View, or the Open in New Tab card over another kind of page.
        let on_card = point.is_some_and(|at| window.card_bounds().contains(at));
        #[cfg(target_os = "macos")]
        let (split_takes, edge_blocks) = (
            window.file_split.is_some_and(|hold| hold.ready(edge, None, paired::edge_now()))
                && drag_info.file_count == 1,
            edge.is_some() || window.file_split.is_some(),
        );
        #[cfg(not(target_os = "macos"))]
        let (split_takes, edge_blocks) = (false, false);
        #[cfg(target_os = "macos")]
        let vacant_takes = vacant.is_some() && drag_info.file_count > 0;
        #[cfg(not(target_os = "macos"))]
        let vacant_takes = false;
        let file_hover = window.file_hover;
        let accepted_drag = window.drag_accepted;
        let pdf = match &mut window.tabs[window.active].content {
            Content::Document(Document { pdf: Some(pdf), .. }) => Some(pdf),
            _ => None,
        };
        let renaming = pdf.as_ref().is_some_and(|pdf| pdf.rename_in_progress());
        // An inactive sheet is activation-only. Never let a drop on it,
        // a pane title or the divider fall back to the active PDF's page.
        // Apply this before decoding, so a rejected Move keeps its source.
        #[cfg(target_os = "macos")]
        let outside_target = (edge.is_some() || indicated.is_some()) && matches!(event, DragEvent::Dropped { .. })
            || vacant.is_some()
            || window.comparison_state.is_some()
                && match &event {
                    DragEvent::Entered { x, y, .. }
                    | DragEvent::Moved { x, y, .. }
                    | DragEvent::Dropped { x, y, .. } => {
                        let (x, y) = (*x as f32, *y as f32);
                        !pdf.as_ref()
                            .is_some_and(|p| p.is_over_pages(x, y) || p.drops_on_pages(x, y))
                    }
                    _ => false,
                };
        #[cfg(not(target_os = "macos"))]
        let outside_target = false;
        let outside_window = match &event {
            DragEvent::Entered { x, y, .. }
            | DragEvent::Moved { x, y, .. }
            | DragEvent::Dropped { x, y, .. } => {
                !(0.0..=f64::from(window.size.width)).contains(x)
                    || !(0.0..=f64::from(window.size.height)).contains(y)
            }
            _ => false,
        };
        let blocked = renaming || on_strip || outside_start || outside_target || outside_window;
        // Wish 275: the same choices the release below makes, asked now.
        let takes = |accepted: bool, pdf: Option<&PdfWindow>, (x, y): (f32, f32)| {
            if !accepted || outside_window || on_strip || outside_start || renaming {
                return false;
            }
            if split_takes || vacant_takes {
                return true;
            }
            if blocked || edge_blocks {
                return false;
            }
            match pdf {
                Some(pdf) => {
                    let target = pdf.drop_target_now(x, y, to_panel);
                    target != pdf_window::DropTarget::Cancel
                        && !(file_hover.is_some() && target == pdf_window::DropTarget::Default)
                }
                None => file_hover.is_none_or(|(owner, at, _)| owner == doc && on_card && at == iced::Point::new(x, y)),
            }
        };
        match event {
            DragEvent::Entered { accepted, x, y, .. } => {
                window.drag_accepted = accepted;
                let hovering = accepted && !blocked;
                window.drag_hover = hovering;
                if let Some(pdf) = pdf {
                    let task = pdf.drag_over_file(
                        hovering.then_some((x as f32, y as f32)),
                        drag_info, split_left, to_panel, pages,
                    );
                    prev::dnd::set_surface_takes_drop(
                        surface,
                        takes(accepted, Some(&**pdf), (x as f32, y as f32)),
                    );
                    return Task::batch([
                        wake,
                        task.map(move |message| Message::Pdf(doc, message)),
                    ]);
                }
                prev::dnd::set_surface_takes_drop(surface, takes(accepted, None, (x as f32, y as f32)));
            }
            DragEvent::Left { .. } => unreachable!("handled before routing the drag"),
            DragEvent::Moved { x, y, .. } => {
                window.drag_hover = window.drag_accepted && !blocked;
                if let Some(pdf) = pdf {
                    let task = pdf.drag_over_file(
                        window.drag_hover.then_some((x as f32, y as f32)),
                        drag_info, split_left, to_panel, pages,
                    );
                    prev::dnd::set_surface_takes_drop(
                        surface,
                        takes(accepted_drag, Some(&**pdf), (x as f32, y as f32)),
                    );
                    return Task::batch([
                        wake,
                        task.map(move |message| Message::Pdf(doc, message)),
                    ]);
                }
                prev::dnd::set_surface_takes_drop(
                    surface,
                    takes(accepted_drag, None, (x as f32, y as f32)),
                );
            }
            DragEvent::Dropped {
                x,
                y,
                mime,
                data,
                action,
                ..
            } => {
                let stale_file = !window.drag_accepted && drag_info.file_count > 0 && mime == prev::dnd::URI_LIST_MIME;
                window.drag_accepted = false;
                window.drag_hover = false;
                let (x, y) = (x as f32, y as f32);
                use pdf_window::DropTarget;
                let drop_target = if !blocked && !stale_file {
                    if let Some(pdf) = pdf {
                        let target = pdf.take_drop_target(x, y, to_panel);
                        if previous_hover.is_some() && target == DropTarget::Default {
                            DropTarget::Cancel
                        } else {
                            target
                        }
                    } else if let Some((owner, at, _)) = previous_hover {
                        let card = window.card_bounds();
                        if owner == doc && card.contains(at) && card.contains(iced::Point::new(x, y)) {
                            DropTarget::OpenInNewTab
                        } else {
                            DropTarget::Cancel
                        }
                    } else {
                        DropTarget::Default
                    }
                } else {
                    if let Some(pdf) = pdf {
                        pdf.drag_over(None);
                    }
                    DropTarget::Cancel
                };
                prev::dnd::clear_surface_drag(surface);
                if drop_target == DropTarget::Cancel {
                    if action == prev::drag::Action::Move
                        && let Some(origin) = self.drag_origin
                        && let Some(src) = self.pdf_mut(origin)
                    {
                        src.cancel_outgoing_move();
                    }
                    if stale_file || on_strip || outside_window || outside_start {
                        return Task::none();
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(indicated) = indicated {
                        // A release over a different tab or an unannounced
                        // edge must never become an insert into another PDF.
                        if indicated.ready(edge, None, paired::edge_now())
                            && mime == prev::dnd::URI_LIST_MIME
                            && !renaming
                        {
                            let uris = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data));
                            if let [uri] = uris.as_slice()
                                && let Some(path) = dialog::file_uri_to_path(uri)
                            {
                                let item = match carried {
                                    Some(doc) if self.carries_path(doc, &path) => {
                                        paired::Choice::Tab(doc)
                                    }
                                    _ => paired::Choice::Files(Ok(vec![path])),
                                };
                                return self.open_on_side(id, indicated.edge, item);
                            }
                        }
                        return Task::none();
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(ticket) = vacant && mime == prev::dnd::URI_LIST_MIME && !renaming {
                        let paths: Vec<PathBuf> = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data)).iter()
                            .filter_map(|uri| dialog::file_uri_to_path(uri)).collect();
                        if let (Some(doc), [path]) = (carried, paths.as_slice())
                            && self.carries_path(doc, path)
                        {
                            return self.choose(ticket, paired::Choice::Tab(doc));
                        }
                        return self.choose(ticket, paired::Choice::Files(Ok(paths)));
                    }
                    return Task::none();
                }
                if drop_target == DropTarget::OpenInNewTab && mime == prev::dnd::URI_LIST_MIME {
                    let files = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                        .iter().filter_map(|uri| dialog::file_uri_to_path(uri)).collect();
                    return self.open_from(files, OpenFrom::Strip(id));
                }
                // Reserve the indicated gap while this page order still
                // applies. File I/O remains on the insertion worker. A URL
                // with no local path keeps the usual asynchronous decoder.
                if matches!(drop_target, pdf_window::DropTarget::PagesGap(_))
                    && mime == prev::dnd::URI_LIST_MIME
                {
                    let files: Vec<_> = prev::dnd::parse_uri_list(&String::from_utf8_lossy(&data))
                        .iter()
                        .filter_map(|uri| dialog::file_uri_to_path(uri))
                        .collect();
                    if !files.is_empty() {
                        return self.drop_in_targeted(
                            doc,
                            (x, y),
                            action,
                            prev::drag::Dropped::Files(files),
                            to_panel,
                            drop_target,
                        );
                    }
                }
                // The private page payload is already PDF bytes. Accept or
                // reject it before SourceEnded can remove its source pages.
                if mime == prev::paste::PAGES_TYPE || mime == "application/pdf" {
                    let dropped = prev::drag::decode(&mime, data);
                    return self.drop_in_targeted(
                        doc,
                        (x, y),
                        action,
                        dropped,
                        to_panel,
                        drop_target,
                    );
                }
                // Pictures joining an image window's images need files.
                let as_file = match &window.active_tab().content {
                    Content::Document(Document {
                        images: Some(images),
                        ..
                    }) => images.takes_files(x, to_panel),
                    _ => false,
                };
                return Task::perform(
                    prev::image::editor::spawn(move || {
                        if as_file {
                            prev::drag::decode_as_file(&mime, data)
                        } else {
                            prev::drag::decode(&mime, data)
                        }
                    }),
                    move |dropped| {
                        Message::DropDecodedTargeted(
                            doc,
                            x,
                            y,
                            action,
                            dropped.unwrap_or(prev::drag::Dropped::Nothing),
                            to_panel,
                            drop_target,
                        )
                    },
                );
            }
            DragEvent::SourceEnded { .. } => {}
        }
        wake
    }

    /// Hands a drop to the window it landed on, opening files it leaves.
    fn drop_in(
        &mut self,
        doc: DocId,
        x: f32,
        y: f32,
        action: prev::drag::Action,
        dropped: prev::drag::Dropped,
        to_panel: bool,
    ) -> Task<Message> {
        self.drop_in_targeted(
            doc,
            (x, y),
            action,
            dropped,
            to_panel,
            pdf_window::DropTarget::Default,
        )
    }

    fn drop_in_targeted(
        &mut self,
        doc: DocId,
        (x, y): (f32, f32),
        action: prev::drag::Action,
        dropped: prev::drag::Dropped,
        to_panel: bool,
        target: pdf_window::DropTarget,
    ) -> Task<Message> {
        let is_page_move =
            action == prev::drag::Action::Move && matches!(dropped, prev::drag::Dropped::Pages(_));
        let Some((id, _)) = self.locate(doc) else {
            if is_page_move
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        };
        if target == pdf_window::DropTarget::Cancel || self.windows[&id].settings_open {
            if is_page_move && let Some(origin) = self.drag_origin && let Some(src) = self.pdf_mut(origin) {
                src.cancel_outgoing_move();
            }
            return Task::none();
        }
        let from_here = self.drag_origin == Some(doc);
        // A file already in a filmstrip would otherwise be silently skipped
        // or added to a different gallery with an independent image editor.
        // Preserve a deliberate drop onto the active markup canvas.
        let mut duplicates = Vec::new();
        let mut dropped = dropped;
        if !from_here && let prev::drag::Dropped::Files(paths) = &mut dropped
            && let Some(Content::Document(Document { images: Some(images), .. })) =
                self.tab(doc).map(|t| &t.content)
        {
            // The explicit Open card and split edges have already been
            // routed. A markup or filmstrip drop must not open other files,
            // even if the drag's filename suggested a raster image.
            let markup = paths.len() == 1 && images.drop_on_markup(x, y, to_panel);
            paths.retain(|path| {
                if !markup && self.tab_showing(path).is_some() {
                    if matches!(filetype::detect_path(path), Ok(Some(FileKind::Image(_) | FileKind::Svg))) {
                        duplicates.push(path.clone());
                    }
                    false
                } else {
                    true
                }
            });
            if paths.is_empty() {
                return self.open_from(duplicates, OpenFrom::Strip(id));
            }
        }
        #[cfg(target_os = "macos")]
        let previews = self.previews_on();
        let (task, files, accepted) = match &mut self.tab_mut(doc).unwrap().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                let (task, files, accepted) =
                    pdf.drop_in_with_target(x, y, dropped, action, to_panel, target);
                (
                    task.map(move |message| Message::Pdf(doc, message)),
                    files,
                    accepted,
                )
            }
            // An image dragged out of the sidebar and let go over it again.
            Content::Document(Document {
                images: Some(_), ..
            }) if from_here && matches!(dropped, prev::drag::Dropped::Files(_)) => {
                (Task::none(), Vec::new(), true)
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => {
                let accepted = !matches!(dropped, prev::drag::Dropped::Pages(_));
                #[cfg(target_os = "macos")]
                let mut opened = Vec::new();
                let (task, _) = images.drop_in(x, y, dropped, action, to_panel, |_paths| {
                    #[cfg(target_os = "macos")]
                    for path in _paths {
                        if let Some(info) = prev::recents_macos::note(path) {
                            opened.push(start::RecentFile::new(path.clone(), &info, previews));
                        }
                    }
                });
                let task = task.map(move |message| Message::Image(doc, message));
                #[cfg(target_os = "macos")]
                let task = Task::batch([task, self.opened_recents(opened)]);
                (task, Vec::new(), accepted)
            }
            _ => match dropped {
                prev::drag::Dropped::Files(files) => (Task::none(), files, true),
                _ => (Task::none(), Vec::new(), false),
            },
        };
        if is_page_move
            && !accepted
            && let Some(origin) = self.drag_origin
            && let Some(src) = self.pdf_mut(origin)
        {
            src.cancel_outgoing_move();
        }
        // Updates that start drags or change windows run as usual.
        let after = self.with_pdf(doc, |_| Task::none());
        duplicates.extend(files);
        Task::batch([task, after, self.open_from(duplicates, OpenFrom::Strip(id))])
    }

    /// Answers a call on the control channel. The tools come in later;
    /// `ping` says which prev answers.
    fn open_paths_if_any(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            Task::none()
        } else {
            self.open_paths(paths)
        }
    }

    fn start_key(
        &mut self,
        id: window::Id,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<Task<Message>> {
        let window = self.windows.get(&id)?;
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
            || !matches!(window.active_tab().content, Content::Start(_))
        {
            return None;
        }
        if !shortcuts::typing_key(key, modifiers) && shortcuts::lookup(key, modifiers) == Some(Action::Find) {
            return Some(self.find_on_start(id));
        }
        #[cfg(target_os = "macos")]
        if start_list_key(key, modifiers) {
            return self.start_list_key(id, key, false);
        }
        if !modifiers.is_empty() {
            return None;
        }
        use keyboard::key::Named;
        let direction = match key {
            Key::Named(Named::Enter) => return Some(self.start_open_selected(id)),
            Key::Named(Named::ArrowUp) => start::Move::Up,
            Key::Named(Named::ArrowDown) => start::Move::Down,
            Key::Named(Named::ArrowLeft) => start::Move::Left,
            Key::Named(Named::ArrowRight) => start::Move::Right,
            _ => return None,
        };
        Some(self.update_inner(Message::StartMove(id, direction)))
    }

    /// ⌘⌫ moves the files picked to the Trash, after asking; ⌘A picks
    /// every file shown (wish 173). `captured` when the filter field took
    /// the key: then only while the filter is empty.
    #[cfg(target_os = "macos")]
    fn start_list_key(
        &mut self,
        id: window::Id,
        key: &Key,
        captured: bool,
    ) -> Option<Task<Message>> {
        let window = self.windows.get(&id)?;
        if window.settings_open
            || window
                .active_tab()
                .assistant
                .as_ref()
                .is_some_and(|panel| panel.open)
        {
            return None;
        }
        let Content::Start(start) = &window.active_tab().content else {
            return None;
        };
        if captured && !start.query.is_empty() {
            return None;
        }
        if matches!(
            key,
            Key::Named(keyboard::key::Named::Backspace | keyboard::key::Named::Delete)
        ) {
            return Some(self.trash_from_start(id, None));
        }
        let recent = std::mem::take(&mut self.recent_files);
        if let Some(start) = self.start_mut(id) {
            start.pick_all(&recent);
        }
        self.recent_files = recent;
        Some(Task::none())
    }

    fn scroll_start(&mut self, id: window::Id, y: f32) -> Task<Message> {
        let Some(start) = self.start_mut(id) else {
            return Task::none();
        };
        start.scrolled = y;
        iced::widget::operation::scroll_to(
            start.scroll.clone(),
            iced::widget::scrollable::AbsoluteOffset { x: 0.0, y },
        )
    }

    fn blocks_shortcut_input(&self, id: window::Id) -> bool {
        let Some(window) = self.windows.get(&id) else { return true; };
        let tab = window.active_tab();
        if self.keyboard_layer(id, window) != KeyboardLayer::Reader
            || tab.assistant.as_ref().is_some_and(|panel| panel.open) {
            return true;
        }
        let Content::Document(doc) = &tab.content else { return true; };
        doc.pdf.as_deref().is_some_and(PdfWindow::blocks_shortcut_input)
            || doc.images.as_deref().is_some_and(ImageWindow::blocks_shortcut_input)
            || doc.markdown.as_deref().is_some_and(MarkdownWindow::blocks_shortcut_input)
    }

    fn document_key(
        &mut self,
        id: DocId,
        key: Key,
        modifiers: keyboard::Modifiers,
    ) -> Task<Message> {
        let action = shortcuts::lookup(&key, modifiers);
        if let Some(action) = action.filter(|action| action.switches_tabs()) {
            return self.perform(id, action);
        }
        #[cfg(target_os = "macos")]
        if let Some(task) = self
            .pdf_mut(id)
            .and_then(|pdf| pdf.customize_key(&key, modifiers))
        {
            return task.map(move |message| Message::Pdf(id, message));
        }
        if self
            .locate(id)
            .is_some_and(|(window, _)| !self.windows[&window].settings_open)
            && let Some(task) = self
                .markdown_mut(id)
                .and_then(|m| m.scroll_key(&key, modifiers))
        {
            return task.map(move |message| Message::Markdown(id, message));
        }
        match action {
            Some(action) => self.shortcut(id, action),
            None => {
                if self
                    .locate(id)
                    .is_some_and(|(window, _)| self.windows[&window].settings_open)
                {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                let before = self.linked_y(id);
                let handled = self.pdf_mut(id).and_then(|pdf| pdf.key(&key, modifiers));
                if let Some(task) = handled {
                    let task = task.map(move |message| Message::Pdf(id, message));
                    #[cfg(target_os = "macos")]
                    let task = if let Some(before) = before {
                        Task::batch([task, self.follow_scroll(id, before)])
                    } else {
                        task
                    };
                    return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
                }
                self.images_mut(id)
                    .and_then(|images| images.key(&key, modifiers))
                    .map(|task| task.map(move |message| Message::Image(id, message)))
                    .unwrap_or_else(Task::none)
            }
        }
    }

    /// Runs `action` in window `id`, from its shortcut or a menu item: the
    /// window's document takes it first, then the app.
    fn shortcut(&mut self, id: DocId, action: Action) -> Task<Message> {
        let Some((window, _)) = self.locate(id) else {
            return Task::none();
        };
        // Menu commands arrive independently of widget focus. An ignored
        // key or a previously queued command must not edit a covered page.
        let layer = self.keyboard_layer(window, &self.windows[&window]);
        if !matches!(layer, KeyboardLayer::Reader | KeyboardLayer::Settings) {
            return match action {
                Action::Quit | Action::NewWindow => self.perform(id, action),
                Action::Escape | Action::CloseWindow => match layer {
                    KeyboardLayer::Prompt => self.answer_prompt(window, false).unwrap_or_else(Task::none),
                    KeyboardLayer::MarkdownPrompt => {
                        let front = &self.windows[&window];
                        let doc = front.active_tab().id;
                        let Some(md) = front.active_markdown() else {
                            return Task::none();
                        };
                        self.update_inner(Message::Markdown(doc, md.cancel_edit_sheet()))
                    }
                    KeyboardLayer::Combine => self.update_combine(combine_ui::CombineMessage::Close),
                    #[cfg(target_os = "macos")]
                    KeyboardLayer::Share => {
                        if let Some(w) = self.windows.get_mut(&window) {
                            w.share_customizer_open = false;
                        }
                        Task::none()
                    }
                    _ => Task::none(),
                },
                _ => Task::none(),
            };
        }
        if action.switches_tabs()
            || matches!(
                action,
                Action::NewWindow
                    | Action::NewTab
                    | Action::StartScreen
                    | Action::CloseWholeWindow
                    | Action::MergeAllWindows
                    | Action::CompareTabs
                    | Action::SwapSides
            )
        {
            return self.perform(id, action);
        }
        #[cfg(target_os = "macos")]
        if action == Action::MoveToTrash {
            return self.trash_front(window, id);
        }
        #[cfg(target_os = "macos")]
        if action == Action::Escape
            && !self
                .windows
                .get(&window)
                .is_some_and(|window| window.settings_open)
            && let Some(pdf) = self.pdf_mut(id)
            && pdf.is_customizing()
        {
            return pdf
                .shortcut(action)
                .unwrap_or_else(Task::none)
                .map(move |message| Message::Pdf(id, message));
        }
        #[cfg(target_os = "macos")]
        if action == Action::Escape
            && let Some(pdf) = self.pdf_mut(id)
            && !pdf.laser_active()
            && !pdf.menu_open()
            && let Some(viewer) = pdf.viewer()
        {
            viewer.release_hand();
        }
        if action == Action::Escape && layer == KeyboardLayer::Settings {
            return self.update(Message::CloseSettings(window));
        }
        if layer == KeyboardLayer::Settings {
            return match action {
                Action::Quit
                | Action::CloseWindow
                | Action::CloseWholeWindow
                | Action::NewWindow
                | Action::Open
                | Action::Settings => self.perform(id, action),
                _ => Task::none(),
            };
        }
        if action == Action::ReopenClosedTab {
            return self.reopen_closed();
        }
        if self.start_mut(window).is_some() {
            match action {
                Action::Escape => return self.start_escape(window),
                Action::Find => return self.find_on_start(window),
                _ => {}
            }
        }
        #[cfg(target_os = "macos")]
        if action == Action::ToggleSplitView && let Some(task) = self.show_split(id, None) {
            return task;
        }
        #[cfg(target_os = "macos")]
        if action == Action::Escape && let Some(c) = self.windows[&window].choosing().filter(|c| c.menu) {
            return self.choose(c.ticket, paired::Choice::ToggleMenu);
        }
        if let Action::SplitOrientation(orientation) = action {
            #[cfg(target_os = "macos")]
            if let Some(task) = self.toggle_orientation(id, orientation) {
                return task;
            }
            if self.pdf_mut(id).is_some_and(|pdf| !pdf.is_image_mode()) {
                return self.update_inner(Message::Pdf(
                    id,
                    pdf_window::Message::ToggleSplitOrientation(orientation),
                ));
            }
            if self.markdown_mut(id).is_some() {
                return self.update_inner(Message::Markdown(
                    id,
                    markdown::Message::ToggleSplitOrientation(orientation),
                ));
            }
            if self
                .images_mut(id)
                .is_some_and(|images| !images.is_marking_up())
            {
                return self.update_inner(Message::Image(
                    id,
                    image_window::Message::ToggleSplitOrientation(orientation),
                ));
            }
            return Task::none();
        }
        if let Action::Layout(prev::ui::reading::controls::Layout::Margins(choice)) = action {
            // A preference for every PDF, like Settings ▸ Reading.
            return self.update_inner(Message::WidthMargins(choice));
        }
        if let Action::Reading(control) = action {
            if self.pdf_mut(id).is_some() {
                return self.update_inner(Message::Pdf(id, pdf_window::Message::Reading(control)));
            }
            if self.markdown_mut(id).is_some() && control != ReadingControl::Horizontal {
                return self
                    .update_inner(Message::Markdown(id, markdown::Message::Reading(control)));
            }
            if self.images_mut(id).is_some() {
                return self
                    .update_inner(Message::Image(id, image_window::Message::Reading(control)));
            }
            return Task::none();
        }
        if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.shortcut(action)) {
            let task = task.map(move |message| Message::Pdf(id, message));
            return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
        }
        if let Some(document) = self.markdown_mut(id) {
            let before = document.reading_preferences();
            if let Some(task) = document.shortcut(action) {
                self.save_markdown_preferences(id, before);
                return task.map(move |message| Message::Markdown(id, message));
            }
        }
        match self
            .images_mut(id)
            .and_then(|images| images.shortcut(action))
        {
            Some(task) => task.map(move |message| Message::Image(id, message)),
            None => self.perform(id, action),
        }
    }

    fn perform(&mut self, id: DocId, action: Action) -> Task<Message> {
        let Some((window_id, _)) = self.locate(id) else {
            return Task::none();
        };
        match action {
            Action::Open | Action::NewTab => {
                let from = if self.start_mut(window_id).is_some() {
                    OpenFrom::Start(window_id)
                } else if action == Action::NewTab {
                    OpenFrom::NewTab(window_id)
                } else {
                    OpenFrom::Window(window_id)
                };
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(from, id, result)
                })
            }
            Action::CombineFiles => self.open_combine_dialog(window_id),
            Action::NewWindow => self.new_start_window(),
            Action::ReopenClosedTab => self.reopen_closed(),
            Action::StartScreen => self.start_screen(id, window_id),
            Action::CloseWindow => self.begin_tab_close(id, false),
            Action::CloseWholeWindow => self.begin_close(window_id, None),
            Action::MergeAllWindows => self.merge_all_windows(window_id),
            #[cfg(target_os = "macos")]
            Action::CompareTabs | Action::LinkScrolling | Action::SwapSides => {
                let window = &self.windows[&window_id];
                if window.active_tab().id != id {
                    return Task::none();
                }
                if let Some(c) = window.choosing() {
                    return match action {
                        Action::LinkScrolling => {
                            self.windows.get_mut(&window_id).unwrap().toggle_pair_link(id);
                            Task::none()
                        }
                        Action::SwapSides => self.choose(c.ticket, paired::Choice::Swap),
                        Action::CompareTabs => self.choose(c.ticket, paired::Choice::ToggleMenu),
                        _ => Task::none(),
                    };
                }
                if let Some(other) = window.pair().and_then(|p| p.other(id)) {
                    let action = if action == Action::SwapSides {
                        pdf_window::PaneAction::Swap
                    } else if action == Action::CompareTabs {
                        pdf_window::PaneAction::Done
                    } else {
                        pdf_window::PaneAction::Link
                    };
                    self.pair_action(window_id, id, other, action)
                } else if action == Action::CompareTabs {
                    self.compare(window_id, id, false)
                } else if action == Action::SwapSides {
                    self.position_reference(id, ui::reading::split::Reference::Swap)
                } else {
                    Task::none()
                }
            }
            Action::NextTab | Action::PreviousTab | Action::SelectTab(_) => {
                let window = &self.windows[&window_id];
                if window.settings_open {
                    return Task::none();
                }
                let count = window.tabs.len();
                let index = match action {
                    Action::NextTab => (window.active + 1) % count,
                    Action::PreviousTab => (window.active + count - 1) % count,
                    Action::SelectTab(number) => usize::from(number).wrapping_sub(1),
                    _ => unreachable!(),
                };
                window
                    .tabs
                    .get(index)
                    .map(|tab| tab.id)
                    .map_or_else(Task::none, |doc| self.select(window_id, doc))
            }
            Action::Quit => self.quit_when_saved(),
            Action::Settings => {
                self.reset_storage_drafts();
                if let Some(window) = self.windows.get_mut(&window_id) {
                    window.settings_open = true;
                    window.drag_hover = false;
                    if let Content::Document(Document { pdf: Some(pdf), .. }) =
                        &mut window.active_tab_mut().content
                    {
                        pdf.drag_over(None);
                    }
                }
                Task::batch([refresh_default_app_status(), self.assistant_tab_shown()])
            }
            Action::ToggleFullscreen => self.set_fullscreen(window_id, None),
            Action::Escape => self.set_fullscreen(window_id, Some(false)),
            _ => Task::none(),
        }
    }

    #[cfg(target_os = "macos")]
    fn menu_state(&self) -> prev::menu_macos::MenuState {
        let mut state = self.window_menu_state();
        if state.dialog_open {
            return state;
        }
        state.reopen_closed = self.can_reopen_closed();
        state.merge_windows = !state.settings_open && self.can_merge_windows();
        state.trash = self
            .focused
            .and_then(|id| self.windows.get(&id))
            .or_else(|| self.windows.values().next())
            .is_some_and(|window| self.can_trash_front(window));
        state
    }

    #[cfg(target_os = "macos")]
    fn window_menu_state(&self) -> prev::menu_macos::MenuState {
        use prev::menu_macos::MenuState;
        let Some((&id, window)) = self
            .focused
            .and_then(|id| self.windows.get_key_value(&id))
            .or_else(|| self.windows.iter().next())
        else {
            return MenuState::default();
        };
        let multiple_tabs = window.tabs.len() > 1;
        let layer = self.keyboard_layer(id, window);
        if layer != KeyboardLayer::Reader {
            return MenuState {
                has_window: true,
                multiple_tabs,
                settings_open: layer == KeyboardLayer::Settings,
                dialog_open: layer != KeyboardLayer::Settings,
                ..Default::default()
            };
        }
        match &window.active_tab().content {
            Content::Start(_) => MenuState {
                has_window: true,
                multiple_tabs,
                find: !self.recent().is_empty(),
                ..Default::default()
            },
            Content::Document(document) => {
                if let Some(pdf) = &document.pdf {
                    let ready = pdf.has_document();
                    let (undo, redo) = pdf.can_undo();
                    MenuState {
                        has_window: true,
                        multiple_tabs,
                        merge_windows: false,
                        reopen_closed: false,
                        settings_open: false,
                        dialog_open: false,
                        save: ready,
                        rename: ready,
                        reveal: true,
                        // Set for every window by `menu_state`.
                        trash: false,
                        export: ready,
                        print: pdf.can_print(),
                        undo,
                        redo,
                        find: ready,
                        find_steps: ready,
                        show_all_results: ready && !pdf.is_image_mode() && !pdf.in_slideshow(),
                        hide_sidebar: ready,
                        thumbnails: ready,
                        contents: ready,
                        notes: ready,
                        bookmarks: ready,
                        zoom: ready,
                        reading: pdf.reading,
                        horizontal: true,
                        inspector: ready,
                        slideshow: ready,
                        laser_pointer: ready,
                        split_view: ready,
                        paper: pdf.viewer().filter(|_| ready && !pdf.is_image_mode())
                            .map(|v| v.paper_mode()),
                        two_pages: pdf
                            .viewer()
                            .filter(|_| ready && !pdf.is_image_mode())
                            .map(|v| v.mode == prev::pdf::layout::ViewMode::TwoPages),
                        margins: (ready && !pdf.is_image_mode())
                            .then_some(self.settings.width_margins),
                        backdrop: None,
                        markdown_width: None,
                        hand: false,
                        markdown_linkable: false,
                        split_active: pdf.active_split(),
                        linked: pdf.active_split().is_some() && pdf.reading.linked.enabled,
                        delete_pages: ready && pdf.can_delete_pages(),
                        paste_pages: ready && pdf.can_paste_pages(),
                        redact: ready && pdf.can_apply_redactions(),
                        compare_tabs: ready && window.can_compare(),
                        paired: window.pair().is_some(),
                        customize_toolbar: pdf.can_customize_toolbar(),
                        history: ready,
                        pages: ready,
                        go_to_page: ready,
                        bookmark: ready,
                        markup: ready,
                        rotate: ready,
                        flip: false,
                        crop: pdf.can_crop(),
                        insert_pages: ready,
                        recognize_text: ready,
                        adjust_color: false,
                        tips: ready,
                    }
                } else if let Some(md) = &document.markdown {
                    let has_headings = md.has_headings();
                    let has_content = md.has_content();
                    MenuState {
                        has_window: true,
                        multiple_tabs,
                        // Save writes typing that isn't saved yet, and
                        // nothing otherwise.
                        save: md.has_unsaved_edits() && !md.is_saving(),
                        undo: md.can_undo(),
                        redo: md.can_redo(),
                        rename: true,
                        reveal: true,
                        export: has_content,
                        print: has_content,
                        find: true,
                        find_steps: true,
                        hide_sidebar: has_headings,
                        contents: has_headings,
                        zoom: true,
                        reading: md.reading,
                        markdown_width: Some(md.reading_preferences().1),
                        hand: md.pan_mode(),
                        split_view: true,
                        split_active: md.active_split(),
                        markdown_linkable: md.split_view_active() && !md.is_editing(),
                        linked: md.reading.linked.enabled && !md.is_editing(),
                        paper: (!md.is_editing()).then_some(md.paper),
                        laser_pointer: !md.is_editing(),
                        inspector: true,
                        tips: true,
                        ..Default::default()
                    }
                } else if let Some(images) = &document.images {
                    let svg = images.is_current_svg();
                    let ready = images.is_current_ready();
                    let edit = images.can_edit_without_markup();
                    let turn = images.can_rotate_or_flip();
                    let multi = images.has_multiple();
                    MenuState {
                        has_window: true,
                        multiple_tabs,
                        save: images.can_save_current(),
                        rename: images.current_file_available(),
                        reveal: images.current_file_available(),
                        export: ready,
                        print: ready,
                        undo: images.can_undo_current(),
                        redo: images.can_redo_current(),
                        hide_sidebar: multi,
                        thumbnails: multi,
                        zoom: ready,
                        reading: images.reading,
                        horizontal: true,
                        inspector: images.current_file_available(),
                        pages: multi,
                        markup: !svg && images.can_edit_current(),
                        rotate: turn,
                        flip: turn,
                        crop: !svg && edit,
                        adjust_color: !svg && edit,
                        backdrop: Some(images.backdrop()),
                        split_view: ready && !images.is_marking_up(),
                        split_active: images.active_split(),
                        linked: images.reading.linked.enabled,
                        laser_pointer: ready,
                        tips: true,
                        ..Default::default()
                    }
                } else {
                    MenuState {
                        has_window: true,
                        multiple_tabs,
                        ..Default::default()
                    }
                }
            }
        }
    }

    fn set_fullscreen(&mut self, id: window::Id, fullscreen: Option<bool>) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let fullscreen = fullscreen.unwrap_or(!window.fullscreen);
        if fullscreen == window.fullscreen {
            return Task::none();
        }
        if fullscreen {
            window.windowed_frame = Some((window.size, window.position));
        }
        window.show_fullscreen(fullscreen);
        window::set_mode(
            id,
            if fullscreen {
                window::Mode::Fullscreen
            } else {
                window::Mode::Windowed
            },
        )
    }

    #[cfg(target_os = "macos")]
    fn refresh_share_customizer_entries(&mut self) {
        self.share_customizer_entries = prev::share_macos::customizer_entries(
            &self.settings.share_apps,
            &self.settings.share_order,
        );
        for entry in &self.share_customizer_entries {
            if entry.present
                && let Some(path) = &entry.app_path
            {
                let _ = prev::share_macos::app_icon_handle(path);
            }
        }
    }

    fn recent_menu_entries(&self) -> Vec<(String, PathBuf)> {
        #[cfg(target_os = "macos")]
        {
            self.recent_files
                .iter()
                .take(7)
                .map(|file| {
                    let name = file
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| file.path.display().to_string());
                    (name, file.path.clone())
                })
                .collect()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Vec::new()
        }
    }

    #[cfg(target_os = "macos")]
    fn broadcast_recent_files(&mut self) {
        let entries = self.recent_menu_entries();
        for window in self.windows.values_mut() {
            for tab in &mut window.tabs {
                if let Content::Document(doc) = &mut tab.content {
                    if let Some(pdf) = doc.pdf.as_deref_mut() {
                        pdf.set_recent_files(entries.clone());
                    }
                    if let Some(md) = doc.markdown.as_deref_mut() {
                        md.set_recent_files(entries.clone());
                    }
                    if let Some(images) = doc.images.as_deref_mut() {
                        images.set_recent_files(entries.clone());
                    }
                }
            }
        }
    }

    fn handle_open_file_request(
        &mut self,
        id: DocId,
        request: prev::ui::reading::open_menu::OpenRequest,
    ) -> Task<Message> {
        use prev::ui::reading::open_menu::{OpenRequest, OpenTarget};
        if !self.document_keyboard_available(id) {
            return Task::none();
        }
        let window_id = self.locate(id).map(|(wid, _)| wid);
        match request {
            OpenRequest::Recent(OpenTarget::NewTab, path) => {
                let from = window_id.map_or(OpenFrom::External, OpenFrom::NewTab);
                self.open_from(vec![path], from)
            }
            OpenRequest::Recent(OpenTarget::NewWindow, path) => {
                self.open_from(vec![path], OpenFrom::NewWindow)
            }
            OpenRequest::Finder(OpenTarget::NewTab) => {
                let from = window_id.map_or(OpenFrom::External, OpenFrom::NewTab);
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(from, id, result)
                })
            }
            OpenRequest::Finder(OpenTarget::NewWindow) => {
                Task::perform(dialog::open_files(), move |result| {
                    Message::DialogFinished(OpenFrom::NewWindow, id, result)
                })
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn save_share_apps(&mut self, apps: Vec<PathBuf>) {
        if apps != self.settings.share_apps {
            let previous = std::mem::replace(&mut self.settings.share_apps, apps);
            self.save_settings();
            if self.settings_error.is_some() {
                self.settings.share_apps = previous;
            }
        }
    }

    fn update_markdown(
        &mut self,
        id: DocId,
        update: impl FnOnce(&mut MarkdownWindow) -> Task<markdown::Message>,
    ) -> Task<Message> {
        #[cfg(target_os = "macos")]
        let destination = prev::ask::Destination::from_settings(&self.settings);
        let Some(Content::Document(document)) = self.tab_mut(id).map(|tab| &mut tab.content) else {
            return Task::none();
        };
        let Some(markdown) = document.markdown.as_deref_mut() else {
            return Task::none();
        };
        #[cfg(target_os = "macos")]
        { markdown.ask_destination = destination; }
        let before = markdown.reading_preferences();
        let task = update(markdown);
        if document.path != markdown.path() {
            let path = markdown.path().to_owned();
            document.path.clone_from(&path);
            // Back or a link may return to a file still open in another tab.
            // Rejoin its writer before accepting further edits.
            let mut reader = document.markdown.take().unwrap();
            let canonical = prev_store::paths::canonical(&path);
            if let Some(owner) = self.windows.values().flat_map(|w| &w.tabs).find_map(|tab| {
                let Content::Document(d) = &tab.content else { return None };
                let other = d.markdown.as_deref()?;
                (prev_store::paths::canonical(other.path()) == canonical).then_some(other)
            }) {
                reader.share_edits_with(owner);
                self.has_linked_views = true;
            }
            if let Some(Content::Document(document)) = self.tab_mut(id).map(|t| &mut t.content) {
                document.markdown = Some(reader);
            }
        }
        self.save_markdown_preferences(id, before);
        task.map(move |message| Message::Markdown(id, message))
    }

    fn save_markdown_preferences(&mut self, id: DocId, before: (u8, bool)) {
        let Some((size, full)) = self
            .markdown_mut(id)
            .map(|window| window.reading_preferences())
        else {
            return;
        };
        if (size, full) == before {
            return;
        }
        if size != before.0 {
            self.settings.markdown_text_size = size;
        }
        if full != before.1 {
            self.settings.markdown_full_width = full;
        }
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
    }

    #[cfg(target_os = "macos")]
    fn non_pdf_bar_pressed(&self, doc: DocId) -> Task<Message> {
        let Some((id, _)) = self.locate(doc) else {
            return Task::none();
        };
        let window = &self.windows[&id];
        if window.active_tab().id != doc || window.fullscreen || window.settings_open {
            return Task::none();
        }
        with_live_title_bar(id, |handle| {
            prev::title_bar_macos::reading_bar_pressed(handle);
            Message::Nothing
        })
    }

    #[cfg(target_os = "macos")]
    fn non_pdf_share_menu(&self, doc: DocId) -> Task<Message> {
        if let Some((id, _)) = self.locate(doc) {
            let window = &self.windows[&id];
            if self.keyboard_layer(id, window) == KeyboardLayer::Reader
                && window.active_tab().id == doc
                && let Some(surface) = window.surface
                && window.active_tab().content.share_path(false).is_some()
            {
                prev::menu_macos::present_share_menu(
                    surface,
                    Some(prev::title_bar_macos::PDF_BAR_HEIGHT),
                );
            }
        }
        Task::none()
    }

    fn save_settings(&mut self) {
        self.settings_error = match &self.settings_path {
            Some(path) => self
                .settings
                .save_to(path)
                .err()
                .map(|error| prev::fl!("settings-save-failed", error = error.to_string())),
            None => Some(prev::fl!("settings-no-location")),
        };
        if self.settings_error.is_none() {
            self.settings_unreadable = false;
        }
    }

    pub fn title(&self, id: window::Id) -> String {
        // This copy is built by hand, not packaged, and would otherwise
        // show "(dev)" after every name. Its owner does not want the mark.
        self.base_title(id)
    }

    fn base_title(&self, id: window::Id) -> String {
        self.windows.get(&id).map_or_else(
            || "Cove".to_owned(),
            |window| window.active_tab().content.title(),
        )
    }

    pub fn theme(&self, _id: window::Id) -> Option<Theme> {
        Some(self.theme.clone())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // Watchers and save timers are tasks owned by the tabs. Their messages
        // carry DocIds even when a tab is outside the active view.
        let benchmarking = self.windows.values().any(|window| {
            match &window.active_tab().content {
                Content::Document(Document { pdf: Some(pdf), .. }) => pdf.wants_frames(),
                Content::Document(Document {
                    markdown: Some(md), ..
                }) => md.laser_wants_frames() || md.find_focusing(std::time::Instant::now()),
                Content::Document(Document {
                    images: Some(images),
                    ..
                }) => images.laser_wants_frames(),
                _ => false,
            }
        });
        let frames = if benchmarking {
            window::frames().map(Message::Frame)
        } else {
            Subscription::none()
        };
        // The start windows look again at their rows' files every few
        // seconds, only while there is one and previews are on.
        #[cfg(target_os = "macos")]
        let recheck = if self.rechecks_wanted() {
            Subscription::run(recheck_ticks).map(|()| Message::StartRecheck)
        } else {
            Subscription::none()
        };
        #[cfg(not(target_os = "macos"))]
        let recheck = Subscription::none();
        let pdf_watch = if self.windows.values().any(|window| {
            window.tabs.iter().any(|tab| {
                matches!(
                    &tab.content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_live_watch()
                ) || matches!(
                    &tab.content,
                    Content::Document(Document { images: Some(_), .. })
                )
            })
        }) {
            Subscription::run(pdf_watch_ticks).map(|()| Message::PdfWatchTick)
        } else {
            Subscription::none()
        };
        let thumb_drag_scroll = if self.windows.values().any(|window| {
            matches!(
                &window.active_tab().content,
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_thumb_drag_scroll()
            )
        }) {
            Subscription::run(thumb_drag_scroll_ticks).map(|()| Message::ThumbDragScrollTick)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            frames,
            recheck,
            pdf_watch,
            thumb_drag_scroll,
            iced::system::theme_changes().map(Message::SystemTheme),
            Subscription::run(portal::accent_changes).map(Message::SystemAccent),
            Subscription::run(crate::external_events).map(Message::External),
            Subscription::run(prev::input::keyboard_changes).map(Message::KeyboardDirection),
            match &self.models_path {
                Some(path) => Subscription::run_with(path.clone(), |path| {
                    ui::assistant::changes(path.clone())
                })
                .map(Message::Models),
                None => Subscription::none(),
            },
            window::close_events().map(Message::WindowClosed),
            window::close_requests().map(Message::CloseRequested),
            event::listen_with(|event, status, id| match (event, status) {
                (
                    Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                    event::Status::Ignored,
                ) => Some(Message::Key(id, key, modifiers)),
                (
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Named(keyboard::key::Named::Escape),
                        ..
                    }),
                    event::Status::Captured,
                ) => Some(Message::EscapeCaptured(id)),
                (
                    Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                    event::Status::Captured,
                ) if matches!(
                    &key,
                    Key::Named(
                        keyboard::key::Named::ArrowUp
                            | keyboard::key::Named::ArrowDown
                            | keyboard::key::Named::ArrowLeft
                            | keyboard::key::Named::ArrowRight
                    )
                ) || shortcuts::lookup(&key, modifiers) == Some(Action::Find)
                    || start_list_key(&key, modifiers) =>
                {
                    Some(Message::StartArrowCaptured(id, key, modifiers))
                }
                (Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), _) => {
                    Some(Message::Modifiers(id, modifiers))
                }
                (
                    Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
                    _,
                ) => Some(Message::MouseReleased(id)),
                (Event::Mouse(iced::mouse::Event::CursorEntered), _) => {
                    Some(Message::Pointer(id, true))
                }
                (Event::Mouse(iced::mouse::Event::CursorLeft), _) => {
                    Some(Message::Pointer(id, false))
                }
                (Event::Window(window::Event::Rescaled(scale)), _) => {
                    Some(Message::ScaleFactor(id, scale))
                }
                #[cfg(target_os = "macos")]
                (Event::Window(window::Event::Unfocused), _) => Some(Message::WindowUnfocused(id)),
                (Event::Window(window::Event::Focused), _) => Some(Message::WindowFocused(id)),
                (Event::Window(window::Event::Resized(size)), _) => {
                    Some(Message::Resized(id, size))
                }
                (Event::Window(window::Event::Moved(at)), _) => Some(Message::Moved(id, Some(at))),
                (Event::Window(window::Event::FileDropped(path)), _) => {
                    Some(Message::FileDropped(id, path))
                }
                (Event::Mouse(iced::mouse::Event::CursorMoved { position }), _)
                    if prev::drag::watching_pointer() =>
                {
                    Some(Message::PointerMoved(id, position))
                }
                _ => None,
            }),
        ])
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        let Some(window) = self.windows.get(&id) else {
            return text("").into();
        };
        let tab = window.active_tab();
        let doc = tab.id;
        #[cfg(target_os = "macos")]
        remember_paced_doc(id, doc, window.pair().and_then(|p| p.other(doc)));
        match &tab.content {
            Content::Document(doc) => {
                let pdf = doc.pdf.as_deref();
                prev_frame_timing::pacing_document(
                    id,
                    pdf.is_some()
                        || doc.images.is_some()
                        || doc.markdown.as_deref().is_some_and(|m| m.laser_active()),
                );
                prev_frame_timing::document(
                    id,
                    pdf.and_then(PdfWindow::viewer).map(|v| v.page_count()),
                    pdf.is_some_and(|p| {
                        p.sidebar() == Some(prev::pdf::window::Sidebar::Thumbnails)
                    }),
                    self.windows.len(),
                );
            }
            Content::Start(_) => prev_frame_timing::remove(id),
        }
        // The assistant goes in the window's side, under its bars, where
        // the inspector goes; the window carries its messages back.
        let side = move || {
            self.panel_view(doc)
                .map(|panel| panel.map(prev::ui::Outside::new))
        };
        let mut beside = None;
        let row = self.shows_tab_row(id);
        if !row
            || window.settings_open
            || !match &tab.content {
                Content::Document(document) => {
                    document
                        .pdf
                        .as_ref()
                        .is_some_and(|pdf| pdf.tab_strip_visible())
                        || document
                            .images
                            .as_ref()
                            .is_some_and(|images| images.tab_strip_visible())
                        || document
                            .markdown
                            .as_ref()
                            .is_some_and(|md| md.tab_strip_visible())
                }
                _ => false,
            }
        {
            window.strip.bounds.set(None);
        }
        #[cfg(target_os = "macos")]
        window.strip.defer_selection.set(
            window.choosing().is_some()
                || !window.fullscreen
                    && matches!(
                        &window.active_tab().content,
                        Content::Document(Document { pdf: Some(pdf), .. })
                            if pdf.sidebar() == Some(pdf_window::Sidebar::Thumbnails)
                    ),
        );
        let strip = row.then(|| {
            let mut pills: Vec<_> = window
                .tabs
                .iter()
                .map(|tab| tabs::Pill {
                    doc: tab.id,
                    name: tab.content.title(),
                    folder: None,
                    closing: self.closing.contains_key(&tab.id),
                    badge: match self.save_state(tab.id) {
                        SaveState::Failed => tabs::Badge::Failed,
                        SaveState::Owed | SaveState::Saving if tab.id != doc => tabs::Badge::Dirty,
                        _ => tabs::Badge::None,
                    },
                })
                .collect();
            tabs::distinguish(&mut pills, &window.tabs);
            let recents = if window.strip.plus_menu == tabs::PlusMenu::Closed {
                Vec::new()
            } else {
                self.recent_menu_entries()
            };
            // A tab's hover label would cover the Search drop-down that
            // opens just under the row.
            let drop_down = match &tab.content {
                Content::Document(Document { pdf: Some(pdf), .. }) => pdf.search_drop_down_open(),
                Content::Document(Document {
                    markdown: Some(markdown),
                    ..
                }) => markdown.search_drop_down_open(),
                _ => false,
            };
            tabs::view(
                &window.strip,
                pills,
                window.active,
                recents,
                (!window.fullscreen).then_some(window.size),
                !drop_down,
            )
                .map(move |message| prev::ui::Outside::new(Message::Strip(id, message)))
        });
        #[cfg(target_os = "macos")]
        let companion = self.companion(id);
        #[cfg(not(target_os = "macos"))]
        let companion = None;
        let body = match &tab.content {
            Content::Start(start) => {
                beside = self.panel_view(doc);
                with_close(id, self.start_view(id, start))
            }
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                // Under the reading bar on the Mac, beside the Inspector.
                let panel = side();
                pdf.view_with_comparison(
                    panel.map(|panel| panel.map(pdf_window::Message::Side)),
                    strip.map(|strip| strip.map(pdf_window::Message::Side)),
                    #[cfg(target_os = "macos")]
                    window.comparison(id),
                    #[cfg(not(target_os = "macos"))]
                    None,
                    companion,
                )
                .map(move |message| Message::Pdf(doc, message))
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images
                .view_with_companion(
                    side().map(|panel| panel.map(image_window::Message::Side)),
                    strip.map(|strip| strip.map(image_window::Message::Side)),
                    window.size.width,
                    companion,
                )
                .map(move |message| Message::Image(doc, message)),
            Content::Document(Document {
                markdown: Some(document),
                ..
            }) => document
                .view_with_companion(
                    &self.theme,
                    side().map(|panel| panel.map(markdown::Message::Side)),
                    strip.map(|strip| strip.map(markdown::Message::Side)),
                    window.size.width,
                    companion,
                )
                .map(move |message| Message::Markdown(doc, message)),
            Content::Document(document) => {
                // A pending or refused restore has no live reader, but its
                // tab strip must still support switching and closing.
                let body = if self.session.is_opening(doc) {
                    component::empty_state(
                        Icon::Draft,
                        prev::fl!("session-opening"),
                        tab.content.title(),
                    )
                } else {
                    document_view(document)
                };
                let body = match strip {
                    Some(strip) => column![
                        strip.map(|outside| outside.take::<Message>().unwrap_or(Message::Nothing)),
                        body
                    ]
                    .into(),
                    None => body,
                };
                with_close(id, body)
            }
        };
        // Layers over the window are always in the tree, empty when not
        // shown, so opening one keeps the state underneath, such as the
        // scroll position.
        let full = || Element::from(space().width(Fill).height(Fill));
        let notice = match &tab.notice {
            Some(notice) => component::snackbar(full(), notice, Message::DismissNotice(doc)),
            None => full(),
        };
        #[cfg(target_os = "macos")]
        let notice = if let Some(text) = &tab.preview_notice {
            component::snackbar(full(), text, Message::DismissPreviewNotice(doc))
        } else {
            notice
        };
        let card_layer = |content: Element<'static, Message>| {
            let area = window.card_area();
            container(container(content).width(area.width).height(area.height))
                .padding(iced::Padding::default().top(area.y).left(area.x))
                .width(Fill).height(Fill)
        };
        // Wish 273: the cards step aside while a split spot at an edge has
        // been chosen and fills half the window.
        #[cfg(target_os = "macos")]
        let aside = self.chosen_edge(id).is_some();
        #[cfg(not(target_os = "macos"))]
        let aside = false;
        if let Content::Document(Document { pdf: Some(pdf), .. }) = &tab.content {
            pdf.set_drop_cards_aside(aside);
        }
        let drop = if window.drag_hover && !window.settings_open {
            if matches!(tab.content, Content::Start(_)) {
                start::drop_ring(self.recent().is_empty())
            } else if let Some((owner, at, files)) = window.file_hover
                && owner == doc
                && matches!(&tab.content, Content::Document(d) if d.pdf.is_none())
            {
                let area = window.card_area();
                let lit = window.card_bounds().contains(at);
                let look = pdf_window::CardLook { lit, fill: 0., fade: pdf_window::Fade::shown() };
                card_layer(pdf_window::join_card(area.size(), files, look, true, Some(aside))).into()
            } else if window.file_hover.is_some() || matches!(
                &tab.content,
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.has_canvas_drop_overlay() || pdf.sidebar_drop_gap().is_some()
            ) {
                full()
            } else {
                drop_highlight()
            }
        } else {
            full()
        };
        #[cfg(target_os = "macos")]
        let rails = self.split_rails(id).unwrap_or_else(full);
        #[cfg(not(target_os = "macos"))]
        let rails = full();
        // Wish 184: a tab pulled out of its row over its own window's page
        // brings up the card saying letting go opens it in a new window,
        // over the window below its tab row.
        #[cfg(target_os = "macos")]
        let on_vacancy = window.strip.dragging().is_some_and(|drag| window.vacant_at(drag.at).is_some());
        #[cfg(not(target_os = "macos"))]
        let on_vacancy = false;
        let new_window = if self.new_window_card == Some(id)
            && window.strip.bounds.get().is_some() && !on_vacancy && !window.settings_open {
            let lit = window.strip.dragging().is_some_and(|drag| window.card_bounds().contains(drag.at));
            card_layer(pdf_window::new_window_overlay(window.card_area().size(), lit, aside)).into()
        } else { full() };
        let join = match self.join_card {
            Some(card) if card.window == id && !window.settings_open
                && (card.look.fade.now() > 0. || card.look.fade.until() > std::time::Instant::now()) =>
            {
                // On its way out it stays as it was, aside or not.
                let aside = (!card.look.fade.going()).then_some(aside);
                let content =
                    pdf_window::join_overlay(window.card_area().size(), card.tabs, card.look, aside);
                iced::widget::mouse_area(card_layer(content))
                    .interaction(iced::mouse::Interaction::Idle).into()
            }
            _ => full(),
        };
        let front = self.keyboard_layer(id, window);
        let dialog = |content| ui::fade::slot(content, ui::fade::Look::DIALOG);
        let settings = dialog(window.settings_open.then(|| {
            ui::bound::Bound::new((), self.settings_dialog(id))
                .block_keyboard(front != KeyboardLayer::Settings)
                .into()
        }));
        #[cfg(target_os = "macos")]
        let share_customizer = dialog(window.share_customizer_open.then(|| {
            ui::bound::Bound::new((), self.share_customizer_dialog(id))
                .block_keyboard(front != KeyboardLayer::Share)
                .into()
        }))
        .into();
        #[cfg(not(target_os = "macos"))]
        let share_customizer = full();
        let combine_layer = dialog(self.combine_dialog_view(id).map(|dialog| {
            ui::bound::Bound::new((), dialog)
                .block_keyboard(front != KeyboardLayer::Combine)
                .into()
        }))
        .into();
        // The panel keeps its side in every language, as the inspector does.
        let body = match beside {
            Some(panel) => iced::widget::row![body, panel].into(),
            None => body,
        };
        // Room for a transparent system title bar, in the chrome color, so
        // the bar shows prev's toolbar color behind its buttons and title.
        let body = Element::new(tab_keep::Kept {
            key: doc,
            live: window.tabs.iter().map(|tab| tab.id).collect(),
            content: body,
        });
        let keep = may_keep(window);
        let integrated = cfg!(target_os = "macos") && window.integrated_reading_bar();
        #[cfg(not(all(test, target_os = "macos")))]
        let body = ui::window_title_strip(
            window.title_bar,
            integrated,
            Message::TitleBarDoubleClicked(id),
            keep,
            body,
        );
        // The tests can show the window as the installed build did, to
        // compare.
        #[cfg(all(test, target_os = "macos"))]
        let body = place_tests::title_strip(
            window.title_bar,
            integrated,
            Message::TitleBarDoubleClicked(id),
            keep,
            body,
        );
        let prompt = self.agent_prompt(id);
        let modal_open = front != KeyboardLayer::Reader;
        let content_blocks_drag = match &window.active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.blocks_title_bar_drag(),
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images.blocks_title_bar_drag(),
            Content::Document(Document {
                markdown: Some(markdown),
                ..
            }) => markdown.blocks_title_bar_drag(),
            _ => false,
        };
        let bar_height = if integrated {
            #[cfg(target_os = "macos")]
            {
                prev::title_bar_macos::PDF_BAR_HEIGHT
            }
            #[cfg(not(target_os = "macos"))]
            {
                54.0
            }
        } else {
            window.title_bar.max(0.0)
        };
        let bar_draggable = cfg!(target_os = "macos")
            && bar_height > 0.0
            && !window.fullscreen
            && !modal_open
            && !content_blocks_drag;
        // A Start file's or a tab's right-click menu, over the window.
        #[cfg(target_os = "macos")]
        let body = self.window_menu_view(id, window, body);
        // Markdown renders its own sheet inside the reader. It blocks the
        // underlying editor itself so the sheet still sees Return and Space.
        let body = ui::bound::Bound::new((), body)
            .block_keyboard(modal_open && front != KeyboardLayer::MarkdownPrompt);
        // Iced sends each operation through all windows. Scope both the
        // count and the focus step to this window's topmost content.
        // Settings already has its own named scrolling region.
        let region = |layer, content| {
            if layer == front {
                container(content).id(window.tab_scope.clone()).into()
            } else {
                content
            }
        };
        let root = ui::smooth::smooth_for(doc.0, stack![
            region(KeyboardLayer::Reader, Element::from(body)),
            notice,
            drop,
            new_window,
            join,
            rails,
            settings,
            region(KeyboardLayer::Share, share_customizer),
            region(KeyboardLayer::Combine, combine_layer),
            region(KeyboardLayer::Prompt, dialog(prompt).into())
        ]);
        ui::drag_region::scope(bar_draggable, bar_height, root)
    }

    fn keyboard_layer(&self, id: window::Id, window: &Window) -> KeyboardLayer {
        if self.has_agent_prompt(id) {
            return KeyboardLayer::Prompt;
        }
        if self.combine_dialog.as_ref().is_some_and(|d| d.window == Some(id)) {
            return KeyboardLayer::Combine;
        }
        #[cfg(target_os = "macos")]
        if window.share_customizer_open {
            return KeyboardLayer::Share;
        }
        if window.settings_open {
            KeyboardLayer::Settings
        } else if window.active_markdown().and_then(MarkdownWindow::edit_sheet_id).is_some() {
            KeyboardLayer::MarkdownPrompt
        } else {
            KeyboardLayer::Reader
        }
    }

    fn document_keyboard_available(&self, doc: DocId) -> bool {
        self.locate(doc).is_some_and(|(id, _)| {
            let window = &self.windows[&id];
            window.active_tab().id == doc && self.keyboard_layer(id, window) == KeyboardLayer::Reader
        })
    }

    /// Window transitions are opt-in. The selected Laser follows the
    /// system's motion setting independently, like its fading tail.
    fn apply_motion(&self) {
        ui::motion::set_reduced(self.motion_off());
        pdf_window::laser::set_system_motion(self.system_animations);
    }

    fn reset_storage_drafts(&mut self) {
        for storage in Storage::ALL {
            self.storage_drafts[storage.index()] = shown_path(storage.path(&self.settings));
            self.storage_errors[storage.index()] = None;
        }
    }

    /// Keeps `storage` at `path` from now on, in the settings file too,
    /// once the place checks out; otherwise says why under its row.
    fn set_storage(&mut self, storage: Storage, path: PathBuf) {
        let path = prev_store::paths::expand_home(&path);
        let path = match storage {
            // A folder given for the bookmarks file gets the file inside it.
            Storage::Bookmarks if path.is_dir() => path.join("bookmarks.toml"),
            _ => path,
        };
        if let Err(problem) = check_storage(storage, &path) {
            self.storage_errors[storage.index()] = Some(problem);
            return;
        }
        match storage {
            Storage::Signatures => self.settings.signatures = path,
            Storage::Versions => self.settings.versions = path,
            Storage::Bookmarks => self.settings.bookmarks = path,
        }
        prev_store::paths::set_locations(self.settings.locations());
        self.save_settings();
        self.storage_errors[storage.index()] = None;
        self.storage_editing = None;
        self.reset_storage_drafts();
    }

    /// Where prev keeps its files. Each path can be typed, then applied
    /// with Enter or Apply, or chosen with the folder dialog.
    fn storage_view(&self) -> Element<'_, Message> {
        let mut rows = column![].spacing(12);
        for storage in Storage::ALL {
            let draft = &self.storage_drafts[storage.index()];
            let changed = *draft != shown_path(storage.path(&self.settings));
            // A path being typed, changed or refused stays a text field; any
            // other shows the whole path when it fits, else shortened in the
            // middle ("~/Library/…/prev-dev/signatures"), never cut mid-letter
            // at its end, with the full path on hover. A click types into it.
            let typing = changed
                || self.storage_editing == Some(storage)
                || self.storage_errors[storage.index()].is_some();
            let field: Element<'_, Message> = if typing {
                component::text_field(storage.label(), draft, Backdrop::ContainerHigh, move |input| {
                    input
                        .id(settings_view::storage_input_id(storage))
                        .on_input(move |text| Message::StorageDraft(storage, text))
                        .on_submit(Message::StorageApply(storage))
                })
            } else {
                settings_view::shown_storage_path(storage.label(), draft.clone(), storage)
            };
            let mut entry = prev::line![container(field).width(Fill),]
            .spacing(8)
            .align_y(Center);
            if changed {
                entry = entry.push(component::beside_field(
                    ui::button(ButtonKind::Filled, prev::fl!("settings-storage-apply"))
                        .on_press(Message::StorageApply(storage)),
                ));
            }
            entry = entry.push(component::beside_field(
                ui::button(ButtonKind::Tonal, prev::fl!("settings-storage-choose"))
                    .on_press(Message::StorageChoose(storage)),
            ));
            rows = rows.push(entry);
            if let Some(problem) = &self.storage_errors[storage.index()] {
                rows = rows.push(ui::aligned(
                    ui::styled(problem.as_str(), Type::BodySmall).style(style::error_text),
                ));
            }
        }
        let file = self
            .settings_path
            .as_deref()
            .map(shown_path)
            .unwrap_or_default();
        rows.push(
            ui::styled(
                prev::fl!("settings-storage-note", file = file),
                Type::BodySmall,
            )
            .style(style::on_surface_variant),
        )
        .into()
    }

    /// Settings as a dialog over window `id`. They apply to every window.
    /// The interface's language: the system's, or one prev has text for,
    /// each named in its own language.
    fn language_field(&self) -> Element<'_, Message> {
        let system = LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: prev::fl!(
                "settings-language-system",
                language = prev::i18n::system_language_name()
            ),
        };
        let mut choices = vec![system];
        choices.extend(
            prev::i18n::languages()
                .iter()
                .map(|(tag, name)| LanguageChoice {
                    tag: tag.clone(),
                    label: name.clone(),
                }),
        );
        // A language prev no longer has shows as following the system.
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.language)
            .unwrap_or(&choices[0])
            .clone();
        settings_view::edged_popup(
            ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
                Message::LanguageSelected(choice.tag)
            })
            .width(Fill),
        )
    }

    /// The language typed into text fields: the keyboard layout's, or one
    /// of the languages in `INPUT_LANGUAGES`, each named in itself.
    fn input_language_field(&self) -> Element<'_, Message> {
        let mut choices = vec![LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: prev::fl!("settings-input-language-system"),
        }];
        choices.extend(INPUT_LANGUAGES.iter().map(|(tag, name)| LanguageChoice {
            tag: (*tag).to_owned(),
            label: (*name).to_owned(),
        }));
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.input_language)
            .unwrap_or(&choices[0])
            .clone();
        settings_view::edged_popup(
            ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
                Message::InputLanguageSelected(choice.tag)
            })
            .width(Fill),
        )
    }

    /// Sets the side empty text fields start on: the chosen input
    /// language's, else the keyboard layout's, else the interface's.
    fn apply_input_direction(&self) {
        let right_to_left = match self.settings.chosen_input_language() {
            Some(tag) => prev::i18n::is_right_to_left(tag),
            None => self.keyboard_rtl.unwrap_or_else(prev::i18n::right_to_left),
        };
        ui::dir::set_input_right_to_left(right_to_left);
    }

    /// The button that makes prev the system's default app, and how the
    /// last try went. Windows lets only the user choose, in its Settings.
    fn default_app_view(&self) -> Element<'_, Message> {
        let (note, button) = if cfg!(windows) {
            (
                prev::fl!("settings-default-app-note-windows"),
                prev::fl!("settings-default-app-button-windows"),
            )
        } else if cfg!(target_os = "macos") {
            (
                prev::fl!("settings-default-app-note-macos"),
                prev::fl!("settings-default-app-button"),
            )
        } else {
            (
                prev::fl!("settings-default-app-note"),
                prev::fl!("settings-default-app-button"),
            )
        };
        let summary = self.default_app_status.map(|status| {
            prev::fl!(
                "settings-default-app-status",
                set = status.set,
                total = status.total
            )
        });
        let mut action = row![].spacing(12).align_y(Center);
        if let (Some(status), Some(summary)) = (self.default_app_status, &summary) {
            action = action.push(component::tip(status_dot(status), summary.clone()));
        }
        action =
            action.push(ui::button(ButtonKind::Tonal, button).on_press(Message::MakeDefaultApp));
        let mut rows = column![
            row![
                column![
                    ui::styled(prev::fl!("settings-default-app-label"), Type::BodyLarge),
                    ui::aligned(
                        ui::styled(note, Type::BodyMedium).style(style::on_surface_variant)
                    ),
                ]
                .spacing(2)
                .width(Fill),
                action,
            ]
            .spacing(16)
            .align_y(Center)
        ]
        .spacing(8);
        let problem = match &self.default_app {
            Some(Err(default_app::Failure::NoDesktopEntry)) => {
                Some(prev::fl!("settings-default-app-no-entry"))
            }
            Some(Err(default_app::Failure::NoBundle)) => {
                Some(prev::fl!("settings-default-app-no-bundle"))
            }
            Some(Err(default_app::Failure::Other(error))) => Some(prev::fl!(
                "settings-default-app-failed",
                error = error.as_str()
            )),
            _ => None,
        };
        if let Some(problem) = problem {
            rows = rows.push(ui::aligned(
                ui::styled(problem, Type::BodySmall).style(style::error_text),
            ));
        } else if let Some(summary) = summary {
            rows = rows.push(ui::aligned(
                ui::styled(summary, Type::BodySmall).style(style::on_surface_variant),
            ));
        }
        rows.into()
    }

    /// The switches that make prev ask before an agent's tool of each
    /// kind runs.
    fn ask_before_view(&self) -> Element<'_, Message> {
        // With outside control off, nothing asks: the switches show dimmed
        // and cannot be changed, and keep their stored values for when it
        // is turned on again.
        let enabled = self.settings.outside_control;
        let mut rows = column![ui::aligned(
            ui::styled(prev::fl!("settings-ask-before-note"), Type::BodyMedium)
                .style(style::on_surface_variant)
        )]
        .spacing(4);
        for kind in tools::Kind::ALL {
            let label = match kind {
                tools::Kind::Read => prev::fl!("settings-ask-reading"),
                tools::Kind::View => prev::fl!("settings-ask-viewing"),
                tools::Kind::Markup => prev::fl!("settings-ask-marking-up"),
                tools::Kind::Edit => prev::fl!("settings-ask-editing"),
                tools::Kind::Sign => prev::fl!("settings-ask-signing"),
                tools::Kind::Redact => prev::fl!("settings-ask-redacting"),
                tools::Kind::Export => prev::fl!("settings-ask-exporting"),
                tools::Kind::Print => prev::fl!("settings-ask-printing"),
            };
            rows = rows.push(
                row![
                    container(ui::styled(label, Type::BodyLarge).style(move |theme| {
                        iced::widget::text::Style {
                            color: (!enabled).then(|| ui::Scheme::of(theme).disabled),
                        }
                    }))
                    .width(Fill),
                    toggler(kind.asks(&self.settings.ask_before))
                        .on_toggle_maybe(
                            enabled.then_some(move |asks| Message::AskBeforeToggled(kind, asks)),
                        )
                        .size(28)
                        .style(style::switch),
                ]
                .spacing(16)
                .align_y(Center),
            );
        }
        rows.into()
    }

    /// The agents allowed to control prev, which Forget asks about again.
    fn allowed_agents_view(&self) -> Element<'_, Message> {
        if self.settings.allowed_agents.is_empty() {
            return space().into();
        }
        row![
            container(ui::aligned(
                ui::styled(
                    prev::fl!(
                        "settings-allowed-agents",
                        agents = self.settings.allowed_agents.join(", ")
                    ),
                    Type::BodyMedium
                )
                .style(style::on_surface_variant)
            ))
            .width(Fill),
            ui::button(ButtonKind::Text, prev::fl!("settings-forget-agents"))
                .on_press(Message::ForgetAgents),
        ]
        .spacing(16)
        .align_y(Center)
        .into()
    }
}

/// Reads again how many file types prev opens.
fn refresh_default_app_status() -> Task<Message> {
    Task::perform(default_app::status(), Message::DefaultAppStatus)
}

/// A dot for how many file types prev opens: red for none, amber for
/// some, green for all. The same in every theme, as traffic lights are.
fn status_dot(status: default_app::Status) -> Element<'static, Message> {
    let color = if status.set == 0 {
        Color::from_rgb8(0xd9, 0x30, 0x25)
    } else if status.set < status.total {
        Color::from_rgb8(0xf2, 0xa9, 0x00)
    } else {
        Color::from_rgb8(0x1e, 0x8e, 0x3e)
    };
    container(iced::widget::space().width(12).height(12))
        .style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(6),
            ..container::Style::default()
        })
        .into()
}

/// Languages for the input language setting, named in themselves. The
/// setting only sets the side an empty field starts on, so any language
/// can be offered, not only those prev has text for.
const INPUT_LANGUAGES: &[(&str, &str)] = &[
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ms", "Bahasa Melayu"),
    ("nb", "Norsk bokmål"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ps", "پښتو"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("sw", "Kiswahili"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
    ("yi", "ייִדיש"),
    ("zh", "中文"),
];

/// An entry of the Settings language list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LanguageChoice {
    tag: String,
    label: String,
}

impl std::fmt::Display for LanguageChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

/// Ends the app, stopping the clipboard worker first.
fn quit<T>() -> Task<T> {
    prev::dnd::shutdown_clipboard();
    iced::exit()
}

/// Colors offered for the scheme when the system accent is not used,
/// prev's blue first.
const ACCENT_SWATCHES: [Color; 11] = [
    ui::scheme::DEFAULT_SEED,
    Color::from_rgb8(0x00, 0x89, 0x7b),
    Color::from_rgb8(0x43, 0xa0, 0x47),
    Color::from_rgb8(0xf9, 0xa8, 0x25),
    Color::from_rgb8(0xf5, 0x7c, 0x00),
    Color::from_rgb8(0xe5, 0x39, 0x35),
    Color::from_rgb8(0xd8, 0x1b, 0x60),
    Color::from_rgb8(0x8e, 0x24, 0xaa),
    Color::from_rgb8(0x39, 0x49, 0xab),
    Color::from_rgb8(0x6d, 0x4c, 0x41),
    Color::from_rgb8(0x75, 0x75, 0x75),
];

/// The color picked in the settings, or prev's blue.
fn chosen_accent(settings: &Settings) -> Color {
    settings
        .accent_color
        .as_deref()
        .and_then(hex_to_color)
        .unwrap_or(ui::scheme::DEFAULT_SEED)
}

use ui::appearance::{color_to_hex, hex_to_color};

/// Prepends `hex` to the shared recent custom colors list (up to 8 entries, no duplicates).
fn push_recent_color(recent: &mut Vec<String>, hex: String) {
    recent.retain(|entry| !entry.eq_ignore_ascii_case(&hex));
    recent.insert(0, hex);
    recent.truncate(8);
}

impl Prev {
    fn color_prefs(&self) -> pdf_window::ColorPrefs {
        pdf_window::ColorPrefs {
            recent_colors: self.settings.recent_colors.clone(),
            custom_swatches: self.settings.custom_swatches.clone(),
            palette_overrides: self.settings.palette_overrides.clone(),
        }
    }

    fn broadcast_color_prefs(&mut self) {
        let prefs = self.color_prefs();
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content {
                if let Some(pdf) = &mut document.pdf {
                    pdf.set_color_prefs(prefs.clone());
                }
                if let Some(images) = &mut document.images {
                    images.set_color_prefs(prefs.clone());
                }
            }
        }
    }

    fn save_and_broadcast_markup_tools(&mut self, tools: settings::MarkupTools) {
        if self.settings.markup_tools.unwrap_or_default() == tools {
            return;
        }
        self.settings.markup_tools = Some(tools);
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
        for tab in self.windows.values_mut().flat_map(|window| &mut window.tabs) {
            if let Content::Document(document) = &mut tab.content {
                if let Some(pdf) = &mut document.pdf {
                    pdf.set_markup_tools(tools);
                }
                if let Some(images) = &mut document.images {
                    images.set_markup_tools(tools);
                }
            }
        }
    }

    fn save_reading_control(&mut self, control: ReadingControl) {
        match control {
            ReadingControl::Speed(speed) => self.settings.scroll_speed = speed,
            ReadingControl::Link(mode) if mode != self.settings.linked_scroll_mode => {
                self.settings.linked_scroll_mode = mode;
            }
            _ => return,
        }
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content {
                if let Some(pdf) = &mut document.pdf {
                    let _ = pdf.reading.update(control);
                }
                if let Some(md) = &mut document.markdown {
                    let _ = md.reading.update(control);
                }
                if let Some(images) = &mut document.images {
                    let _ = images.reading.update(control);
                    images.sync_reading();
                }
            }
        }
    }

    fn save_and_broadcast_laser_prefs(
        &mut self,
        color: [u8; 3],
        tail: bool,
        gravity: bool,
        duration: settings::LaserTrailDuration,
        size: settings::LaserSize,
    ) {
        self.settings.laser_color = color;
        self.settings.laser_tail = tail;
        self.settings.laser_gravity = gravity;
        self.settings.laser_trail_duration = duration;
        self.settings.laser_size = size;
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content {
                if let Some(pdf) = &mut document.pdf {
                    pdf.set_laser_prefs(color, tail, gravity, duration, size);
                }
                if let Some(md) = &mut document.markdown {
                    md.set_laser_prefs(color, tail, gravity, duration, size);
                }
                if let Some(images) = &mut document.images {
                    images.set_laser_prefs(color, tail, gravity, duration, size);
                }
            }
        }
    }

    fn save_and_broadcast_split_orientation(&mut self, orientation: settings::SplitOrientation) {
        self.settings.split_orientation = orientation;
        if !self.settings_unreadable && self.settings_error.is_none() {
            self.save_settings();
        }
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content {
                if let Some(pdf) = &mut document.pdf
                    && !pdf.split_view_active()
                {
                    pdf.set_split_orientation_pref(orientation);
                }
                if let Some(md) = &mut document.markdown
                    && !md.split_view_active()
                {
                    md.set_split_orientation_pref(orientation);
                }
                if let Some(images) = &mut document.images
                    && !images.split_view_active()
                {
                    images.set_split_orientation_pref(orientation);
                }
            }
        }
    }
}

/// A round button that picks `color` for the scheme, ringed when chosen.
fn accent_swatch<'a>(
    index: usize,
    color: Color,
    selected: bool,
    replace_target: bool,
) -> Element<'a, Message> {
    // Zero dark outline on unselected accent swatches (the reader Dec 6 rule);
    // crisp outer selection ring appears ONLY on the selected or target slot.
    let dot = container(space().width(20).height(20)).style(move |_theme: &Theme| {
        iced::widget::container::Style {
            background: Some(color.into()),
            border: iced::Border {
                radius: ui::shape::FULL.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    });
    let framed = container(dot).center(26).style(move |theme: &Theme| {
        let scheme = ui::Scheme::of(theme);
        iced::widget::container::Style {
            border: iced::Border {
                color: if replace_target {
                    scheme.primary
                } else if selected {
                    scheme.on_surface
                } else {
                    Color::TRANSPARENT
                },
                width: if replace_target || selected { 2.0 } else { 0.0 },
                radius: ui::shape::FULL.into(),
            },
            ..Default::default()
        }
    });
    let hex = color_to_hex(color);
    component::tip(
        button::custom(ButtonKind::Standard, framed)
            .size(button::Size::ExtraSmall)
            .width(32)
            .on_press(Message::AccentSlotClicked(index, hex.clone())),
        hex,
    )
}

/// Reads the system's accent color, for the scheme's seed.
fn read_system_accent() -> Task<Message> {
    Task::perform(portal::accent_color(), Message::SystemAccent)
}

/// The seed color and whether the scheme is dark. With the system accent
/// on, the Omarchy theme's accent is the seed, else the system's own, else
/// prev's; in "Follow system" the Omarchy theme's own mode wins over the
/// system's.
fn theme_choice(
    settings: &Settings,
    omarchy: Option<&omarchy::Palette>,
    system_accent: Option<Color>,
    system_dark: bool,
) -> (Color, bool) {
    let colors = settings.color_choice();
    let (seed, dark) = ui::appearance::choose(ui::appearance::Inputs {
        appearance: match settings.appearance {
            Appearance::System => ui::appearance::Appearance::System,
            Appearance::Light => ui::appearance::Appearance::Light,
            Appearance::Dark => ui::appearance::Appearance::Dark,
        },
        system_accent: colors == settings::ColorChoice::System,
        omarchy,
        system_accent_color: system_accent,
        system_dark,
        chosen_accent: chosen_accent(settings),
    });
    let seed = if colors == settings::ColorChoice::Cove {
        ui::scheme::COVE_SEED
    } else {
        seed
    };
    (seed, dark)
}

/// `content` with the close button in its top right corner, for a window
/// without a toolbar to end with it, where the window manager draws no
/// title bar.
fn with_close<'a>(id: window::Id, content: Element<'a, Message>) -> Element<'a, Message> {
    match prev::ui::close_window(Message::CloseRequested(id)) {
        Some(close) => stack![content, container(close).align_right(Fill).padding(8)].into(),
        None => content,
    }
}

fn document_view(document: &Document) -> Element<'_, Message> {
    let status = match &document.kind {
        Ok(Some(kind)) => prev::fl!("app-viewer-missing", kind = kind_name(*kind)),
        Ok(None) => prev::fl!("app-cannot-open"),
        Err(error) => prev::fl!("app-cannot-read", error = error.to_string()),
    };
    let name = document.path.file_name().map_or_else(
        || document.path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    container(component::empty_state(Icon::BrokenImage, name, status))
        .style(style::surface)
        .into()
}

fn drop_highlight<'a>() -> Element<'a, Message> {
    container(space())
        .width(Fill)
        .height(Fill)
        .style(style::drop_target)
        .into()
}

/// Asks for the monitor's size, to shrink a new window that would not fit
/// it. Linux compositors place and size windows themselves.
#[cfg(not(target_os = "linux"))]
fn fit_to_monitor(id: window::Id) -> Task<Message> {
    window::monitor_size(id).map(move |size| Message::MonitorSize(id, size))
}

#[cfg(target_os = "linux")]
fn fit_to_monitor(_id: window::Id) -> Task<Message> {
    Task::none()
}

/// On Linux, the app id desktops match windows and launchers by.
#[cfg(target_os = "linux")]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        application_id: app_id(),
        ..PlatformSpecific::default()
    }
}

/// On Windows, prev's own OLE drop target takes drops instead of winit's.
#[cfg(windows)]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        drag_and_drop: false,
        ..PlatformSpecific::default()
    }
}

/// On macOS, the title bar is transparent over prev's own chrome, which
/// runs up behind it; see `title_bar`.
#[cfg(target_os = "macos")]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        titlebar_transparent: true,
        fullsize_content_view: true,
        ..PlatformSpecific::default()
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific::default()
}

/// The runtime drops this callback if Close has already removed its window.
#[cfg(target_os = "macos")]
fn with_live_title_bar(
    id: window::Id,
    action: impl FnOnce(raw_window_handle::WindowHandle<'_>) -> Message + Send + 'static,
) -> Task<Message> {
    window::run(id, move |owner| match owner.window_handle() {
        Ok(handle) => action(handle),
        Err(_) => Message::Nothing,
    })
}

/// The window's `wl_surface` pointer on Wayland, or its HWND on Windows:
/// what drag events name the window by.
fn wayland_surface(window: &dyn window::Window) -> Option<usize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(handle) => Some(handle.surface.as_ptr() as usize),
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as usize),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as usize),
        _ => None,
    }
}

fn action_name(action: Action) -> String {
    match action {
        Action::Open => prev::fl!("action-open"),
        Action::Settings => prev::fl!("action-settings"),
        _ => String::new(),
    }
}

fn kind_name(kind: FileKind) -> String {
    match kind {
        FileKind::Pdf => prev::fl!("app-kind-pdf"),
        FileKind::Image(format) => {
            prev::fl!("app-kind-image", format = prev::i18n::format_name(format))
        }
        FileKind::Svg => prev::fl!("app-kind-svg"),
        FileKind::Markdown => prev::fl!("app-kind-markdown"),
    }
}

/// Makes the preview for `key` with a helper process, from a thread of
/// its own; `cancel` stops it.
fn preview_task(key: start::preview::Key, cancel: prev::preview_helper::Cancel) -> Task<Message> {
    Task::perform(
        start::preview::spawn(key.clone(), cancel.clone()),
        move |(of, made)| Message::StartPreview(key.clone(), cancel.clone(), of, made),
    )
}

/// Ticks every [`start::preview::RECHECK`] while subscribed, for the start
/// windows to look again at their rows' files.
#[cfg(target_os = "macos")]
fn recheck_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-start-ticks".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(start::preview::RECHECK);
                    // Ends once the subscription, and with it the
                    // receiver, is gone.
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}

fn pdf_watch_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-pdf-watch-ticks".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}

fn thumb_drag_scroll_ticks() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async |mut output| {
        use iced::futures::{SinkExt, StreamExt};
        let (sender, mut ticks) = iced::futures::channel::mpsc::channel(1);
        let _ = std::thread::Builder::new()
            .name("prev-thumb-drag-scroll".into())
            .spawn(move || {
                let mut sender = sender;
                loop {
                    std::thread::sleep(window_motion::FRAME);
                    if let Err(error) = sender.try_send(())
                        && error.is_disconnected()
                    {
                        break;
                    }
                }
            });
        while ticks.next().await.is_some() {
            if output.send(()).await.is_err() {
                break;
            }
        }
    })
}

/// The size a window with `content` opens at, and the smallest it gets,
/// with `recent` recent files for a start window.
fn window_sizes(content: &Content, recent: usize) -> (Size, Option<Size>) {
    match content {
        Content::Start(_) => (start::window_size(recent), start::min_size(recent)),
        Content::Document(_) => (Size::new(900.0, 700.0), Some(pdf_window::MIN_WINDOW)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Document windows keep room for their toolbars; start windows keep
    /// theirs as before.
    #[test]
    fn document_ids_are_unique_and_find_each_tab() {
        let mut app = Prev::with_settings(Settings::default(), None, None, None);
        let doc_content = |path: &str| {
            Content::Document(Document {
                path: PathBuf::from(path),
                kind: Ok(None),
                pdf: None,
                images: None,
                markdown: None,
            })
        };
        let (a, _) = app.open_window_with_doc(doc_content("first.pdf"));
        let (b, _) = app.open_window_with_doc(doc_content("second.pdf"));
        let (first, _) = app.locate(a).unwrap();
        let (second, _) = app.locate(b).unwrap();
        let background = app.windows.remove(&second).unwrap().tabs.pop().unwrap();
        app.windows.get_mut(&first).unwrap().tabs.push(background);
        assert_eq!(app.all_docs(), [a, b]);
        assert_eq!(app.active(first), Some(a));
        assert_eq!(app.locate(b), Some((first, 1)));
        assert_eq!(app.tab_showing(Path::new("second.pdf")), Some(b));

        let _ = app.update(Message::WindowClosed(first));
        let (c, _) = app.open_window_with_doc(doc_content("first.pdf"));
        assert_ne!(c, a);
        assert_ne!(c, b);
        assert_eq!(app.all_docs(), [c]);
        assert_eq!(app.locate(a), None);
        assert_eq!(app.tab_showing(Path::new("first.pdf")), Some(c));
        app.tab_mut(c).unwrap().notice = Some("new tab".into());
        let _ = app.update(Message::DismissNotice(a));
        assert_eq!(app.tab(c).unwrap().notice.as_deref(), Some("new tab"));
    }

    #[test]
    fn window_kind_follows_its_document_viewer() {
        let dir = crate::app::test_folder();
        let path = dir.path().join("fixture");
        let document = || Document {
            path: path.clone(),
            kind: Ok(None),
            pdf: None,
            images: None,
            markdown: None,
        };
        let kind = |document| Kind::of(&Content::Document(document));
        assert_eq!(Kind::of(&Content::Start(Default::default())), Kind::Single);
        assert_eq!(kind(document()), Kind::Single);
        let (pdf, _) = PdfWindow::open(path.clone());
        assert_eq!(
            kind(Document {
                pdf: Some(Box::new(pdf)),
                ..document()
            }),
            Kind::Reading
        );
        let (markup, _) = PdfWindow::open_image_markup(path.clone());
        assert_eq!(
            kind(Document {
                pdf: Some(Box::new(markup)),
                ..document()
            }),
            Kind::Single
        );
        let (markdown, _) = MarkdownWindow::open(path.clone());
        assert_eq!(
            kind(Document {
                markdown: Some(Box::new(markdown)),
                ..document()
            }),
            Kind::Viewer
        );
        let (images, _) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
        assert_eq!(
            kind(Document {
                images: Some(Box::new(images)),
                ..document()
            }),
            Kind::Viewer
        );
    }

    #[test]
    fn document_windows_have_a_smallest_size() {
        let document = Content::Document(Document {
            path: PathBuf::from("paper.pdf"),
            kind: Ok(Some(FileKind::Pdf)),
            pdf: None,
            images: None,
            markdown: None,
        });
        let (size, min) = window_sizes(&document, 3);
        let min = min.expect("a smallest size");
        assert!(min.width >= 400.0 && min.width <= size.width, "{min:?}");
        assert!(min.height <= size.height, "{min:?}");
        let start = Content::Start(Default::default());
        assert_eq!(
            window_sizes(&start, 0),
            (start::window_size(0), start::min_size(0))
        );
        assert_eq!(window_sizes(&start, 4).1, start::min_size(4));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn share_uses_the_document_or_selected_image_and_skips_settings() {
        let document = |path: &Path, kind, images| {
            Content::Document(Document {
                path: path.to_owned(),
                kind: Ok(kind),
                images,
                pdf: None,
                markdown: None,
            })
        };
        assert!(
            Content::Start(Default::default())
                .share_path(false)
                .is_none()
        );
        assert!(
            document(Path::new("unknown"), None, None)
                .share_path(false)
                .is_none()
        );
        for (kind, name) in [
            (FileKind::Pdf, "paper.pdf"),
            (FileKind::Markdown, "notes.md"),
        ] {
            let path = Path::new(name);
            let content = document(path, Some(kind), None);
            // A session placeholder only knows a name and a format. The
            // loaded cases are exercised through the real session driver.
            assert!(content.share_path(false).is_none());
            assert!(content.share_path(true).is_none());
        }

        let first = Path::new("first.svg");
        let second = Path::new("second.svg");
        let (mut images, _) = ImageWindow::open(vec![
            (first.into(), Source::Svg),
            (second.into(), Source::Svg),
        ]);
        let _ = images.update(image_window::Message::Select(1));
        let content = document(first, None, Some(Box::new(images)));
        assert_eq!(content.share_path(false), Some(second));
        assert!(content.share_path(true).is_none());
    }

    /// prev with previews of recent files on or off, without its menu bar,
    /// settings file or windows.
    #[cfg(target_os = "macos")]
    pub(super) fn bare(recent_previews: bool) -> Prev {
        let mut prev = Prev::with_settings(Settings::default(), None, None, None);
        prev.recent_previews = recent_previews;
        prev
    }

    /// Opens a start window in `prev`, as far as prev's own state goes.
    #[cfg(target_os = "macos")]
    fn start_window(prev: &mut Prev) -> window::Id {
        let id = window::Id::unique();
        let start = start::Start {
            viewport: 704.0,
            ..Default::default()
        };
        let tab = prev.new_tab(Content::Start(start));
        prev.windows
            .insert(id, Window::new(tab, Size::new(640.0, 900.0)));
        id
    }

    /// A PDF and a PNG to list as recent files, with what a look found
    /// about them.
    #[cfg(target_os = "macos")]
    fn recent_samples(dir: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
        let dir = std::fs::canonicalize(dir).unwrap();
        ["a.pdf", "b.png"]
            .into_iter()
            .map(|name| {
                let path = dir.join(name);
                std::fs::write(&path, b"not read").unwrap();
                let metadata = std::fs::metadata(&path).unwrap();
                (path, metadata)
            })
            .collect()
    }

    /// A slow read of the recent files fills the list only if no later
    /// read started, and the list was not cleared, in the meantime.
    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_latest_read_of_the_recent_files_is_used() {
        let dir = crate::app::test_folder();
        let mut prev = bare(false);
        prev.recent_reads = 2;
        let _ = prev.update(Message::RecentFilesRead(
            1,
            Some(recent_samples(dir.path())),
        ));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(2, None));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some(recent_samples(dir.path())),
        ));
        assert_eq!(prev.recent_files.len(), 2);
        let _ = prev.update(Message::External(External::RecentsCleared));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some(recent_samples(dir.path())),
        ));
        assert!(prev.recent_files.is_empty());
    }

    /// While a slow read of the recent files is under way no other starts,
    /// and a read for the compact view that ends after the full list is
    /// shown does not cut it short.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_slow_read_of_the_recent_files_is_not_repeated_until_it_finishes() {
        let dir = crate::app::test_folder();
        let mut prev = bare(false);
        prev.recent_slow = true;
        let reads = prev.recent_reads;
        let _ = prev.refresh_recent_files();
        assert_eq!(prev.recent_reads, reads);
        assert!(prev.recent_again);
        let _ = prev.update(Message::RecentFilesRead(
            reads,
            Some(recent_samples(dir.path())),
        ));
        // Complete this read before starting the one queued behind it.
        assert_eq!(prev.recent_files.len(), 2);
        assert!(!prev.recent_again);
        assert!(prev.recent_reads > reads);
    }

    /// The interface never waits for the recent files to be looked for on
    /// disk: the list fills when the look's message comes back.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_recent_files_are_looked_for_without_waiting() {
        use iced::futures::{StreamExt, executor::block_on};
        let mut prev = bare(false);
        let task = prev.refresh_recent_files();
        let read = prev.recent_reads;
        assert!(prev.recent_slow, "under way, not waited for");
        let mut stream = iced_runtime::task::into_stream(task).expect("a message to come");
        let message = loop {
            match block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => break message,
                Some(_) => {}
                None => panic!("no answer"),
            }
        };
        assert!(matches!(message, Message::RecentFilesRead(r, Some(_)) if r == read));
        let _ = prev.update(message);
        assert!(!prev.recent_slow);
    }

    #[cfg(target_os = "macos")]
    fn looks() -> usize {
        start::preview::LOOKS.with(|looks| looks.get())
    }

    /// With previews off, as they start: the rows have no preview keys, no
    /// preview, look or two-second check is started by listing the files,
    /// a tick, a search or the full list, and a row opens at once.
    #[cfg(target_os = "macos")]
    #[test]
    fn previews_off_start_nothing_in_the_preview_module() {
        let dir = crate::app::test_folder();
        let mut prev = bare(false);
        let id = start_window(&mut prev);
        let before = looks();
        let _ = prev.set_recent_files(recent_samples(dir.path()));
        assert!(prev.recent_files.iter().all(|file| file.preview.is_none()));
        assert!(!prev.rechecks_wanted());
        for message in [
            Message::StartRecheck,
            Message::StartQuery(id, "a".into()),
            Message::StartView(id, prev_store::settings::StartView::List),
            Message::StartQuery(id, String::new()),
            Message::StartView(id, prev_store::settings::StartView::Grid),
            Message::StartRechecked(0, vec![], vec![]),
        ] {
            let _ = prev.update(message);
        }
        assert_eq!(looks(), before, "the preview module ran");
        assert!(prev.previews.is_empty());
        assert!(prev.recent_files.iter().all(|file| file.preview.is_none()));
    }

    /// The same steps with previews on do reach the preview module, so the
    /// count above would see them; turning previews off then lets go of
    /// the rows' keys and stops the checks.
    #[cfg(target_os = "macos")]
    #[test]
    fn previews_on_reach_the_preview_module_until_turned_off() {
        let dir = crate::app::test_folder();
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        // Keys as a listing with previews on gives them, without starting
        // a helper.
        for (path, metadata) in recent_samples(dir.path()) {
            prev.recent_files.push(start::RecentFile {
                modified: None,
                preview: start::preview::Key::of(&path, &metadata),
                path,
            });
        }
        assert!(prev.recent_files.iter().all(|file| file.preview.is_some()));
        assert!(prev.rechecks_wanted());
        // The new start window's rows start their previews.
        let before = looks();
        let _ = prev.update(Message::Nothing);
        assert_eq!(looks(), before + 1);
        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before + 1);

        let switch = dir.path().join("recent-previews");
        std::fs::write(&switch, b"on\n").unwrap();
        prev.recent_previews_file = Some(switch.clone());
        let _ = prev.update(Message::RecentPreviewsToggled(false));
        assert!(!prev.recent_previews);
        assert_eq!(std::fs::read(&switch).unwrap(), b"off\n");
        assert!(!prev.rechecks_wanted());
        assert!(prev.recent_files.iter().all(|file| file.preview.is_none()));
        assert!(
            prev.previews
                .running()
                .iter()
                .all(|(_, cancelled)| *cancelled)
        );
        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before);
    }

    /// Flipping the previews switch writes or removes its own file and
    /// nothing else: the settings file keeps every byte, and saving other
    /// settings never writes the switch.
    #[test]
    fn the_previews_switch_lives_in_its_own_file() {
        let dir = crate::app::test_folder();
        let settings_path = dir.path().join("prev.toml");
        let switch = dir.path().join("recent-previews");
        let mut prev =
            Prev::with_settings(Settings::default(), Some(settings_path.clone()), None, None);
        prev.recent_previews_file = Some(switch.clone());
        prev.save_settings();
        let saved = std::fs::read(&settings_path).unwrap();
        assert!(!String::from_utf8_lossy(&saved).contains("previews"));

        let _ = prev.update(Message::RecentPreviewsToggled(true));
        let on = cfg!(target_os = "macos");
        assert_eq!(prev.recent_previews, on);
        if on {
            assert_eq!(std::fs::read(&switch).unwrap(), b"on\n");
            assert!(prev.recent_previews_error.is_none());
        }
        assert_eq!(std::fs::read(&settings_path).unwrap(), saved);

        // Saving another setting leaves the switch alone.
        let _ = prev.update(Message::AnimationsToggled(false));
        let after_other = std::fs::read(&settings_path).unwrap();
        assert!(!String::from_utf8_lossy(&after_other).contains("previews"));
        assert_eq!(prev.recent_previews, on);
        assert_eq!(switch.exists(), on);

        let _ = prev.update(Message::RecentPreviewsToggled(false));
        assert!(!prev.recent_previews);
        if on {
            assert_eq!(std::fs::read(&switch).unwrap(), b"off\n");
        } else {
            assert!(!switch.exists());
        }
        assert!(prev.recent_previews_error.is_none());
        assert_eq!(std::fs::read(&settings_path).unwrap(), after_other);
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        if on {
            assert_eq!(names, ["prev.toml", "recent-previews"]);
        } else {
            assert_eq!(names, ["prev.toml"]);
        }
    }

    /// When the switch's file cannot be written, the switch stays off and
    /// Settings says why; with no folder for it at all, the same.
    #[test]
    fn a_previews_switch_that_cannot_be_written_stays_off_and_says_so() {
        let dir = crate::app::test_folder();
        let switch = dir.path().join("recent-previews");
        std::fs::create_dir(&switch).unwrap();
        let mut prev = Prev::with_settings(Settings::default(), None, None, None);
        prev.recent_previews_file = Some(switch);
        let _ = prev.update(Message::RecentPreviewsToggled(true));
        assert!(!prev.recent_previews);
        if cfg!(target_os = "macos") {
            assert!(prev.recent_previews_error.is_some());
        }

        let mut prev = Prev::with_settings(Settings::default(), None, None, None);
        let _ = prev.update(Message::RecentPreviewsToggled(true));
        assert!(!prev.recent_previews);
        assert!(prev.recent_previews_error.is_some());
    }

    /// The reviewer's case (f579b0a, finding 5), through Settings: on, the
    /// folder made unreadable, then off. Off could not be saved, and it is
    /// not known what the next launch will read, so the switch stays on and
    /// Settings says so. With the folder readable again, the switch and
    /// the file agree; in a read-only folder the switch shows the file's
    /// on, also with the failure said.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_previews_switch_that_cannot_be_turned_off_says_so() {
        use std::os::unix::fs::PermissionsExt;
        for mode in [0o000, 0o555] {
            let dir = crate::app::test_folder();
            let folder = dir.path().join("config");
            std::fs::create_dir(&folder).unwrap();
            let switch = folder.join("recent-previews");
            let mut prev = bare(false);
            prev.recent_previews_file = Some(switch.clone());
            let _ = prev.update(Message::RecentPreviewsToggled(true));
            assert!(prev.recent_previews && prev.recent_previews_error.is_none());
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
            let _ = prev.update(Message::RecentPreviewsToggled(false));
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(prev.recent_previews, "folder {mode:o}: shown as off");
            assert!(prev.recent_previews_error.is_some(), "folder {mode:o}");
            assert_eq!(previews_switch::is_on(&switch), prev.recent_previews);
            let _ = prev.update(Message::RecentPreviewsToggled(false));
            assert!(!prev.recent_previews && prev.recent_previews_error.is_none());
            assert_eq!(std::fs::read(&switch).unwrap(), b"off\n");
        }
    }

    /// Settings files from before, modern and legacy, with a
    /// `recent-previews` key of every odd kind, load exactly as they do
    /// without it (the settings code is 2fb9840's, byte for byte), never
    /// turn the switch on, and a legacy file is left as it was.
    #[test]
    fn old_settings_files_with_a_previews_key_load_as_before() {
        const SEED: &str = r##"appearance = "dark"
language = "fr"
input-language = "he"
system-accent = false
accent-color = "#bb5533"
auto-hide-toolbar = true
corner-radius = 9.0
overlay-transparency = 44.0
animations = true
outside-control = false
allowed-agents = ["local"]
signatures = "/custom/signatures"
versions = "/custom/version-history"
bookmarks = "/custom/bookmarks.toml"
assistant-model = "local-model"

[keys]
export = "Ctrl+K"

[ask-before]
reading = false
viewing = true
marking-up = false
editing = false
signing = true
redacting = true
exporting = false
printing = true
"##;
        let expected = {
            let dir = crate::app::test_folder();
            let path = dir.path().join("prev.toml");
            std::fs::write(&path, SEED).unwrap();
            Settings::load_or_create(&path, None).unwrap()
        };
        assert!(!expected.outside_control);
        assert_eq!(expected.versions, Path::new("/custom/version-history"));
        let odd = [
            "true",
            "false",
            "\"on\"",
            "1",
            "0.5",
            "[true]",
            "{ on = true }",
            "{ \"$__toml_private_datetime\" = 1 }",
            "{ \"$__toml_private_datetime\" = \"1979-05-27T07:32:00Z\" }",
            "1979-05-27T07:32:00Z",
        ];
        for value in odd {
            let text = format!("recent-previews = {value}\n{SEED}");
            for legacy in [false, true] {
                let dir = crate::app::test_folder();
                let modern = dir.path().join("prev.toml");
                let old = dir.path().join("settings.toml");
                let written = if legacy { &old } else { &modern };
                std::fs::write(written, &text).unwrap();
                let loaded = Settings::load_or_create(&modern, Some(&old));
                // 2fb9840 itself refuses this one in prev.toml: its check
                // for keys missing from the file reads the file as a plain
                // table, which takes the key for a broken date. prev then
                // starts with the defaults and says so in Settings. No
                // prev ever wrote such a key; it is the reviewer's test.
                let refused = !legacy && value == "{ \"$__toml_private_datetime\" = 1 }";
                if refused {
                    assert!(loaded.is_err(), "{value}");
                } else {
                    assert_eq!(
                        loaded.as_ref().ok(),
                        Some(&expected),
                        "{value} legacy={legacy}"
                    );
                }
                if legacy {
                    assert_eq!(std::fs::read_to_string(&old).unwrap(), text);
                }
                let switch = dir.path().join("recent-previews");
                assert_eq!(
                    previews_switch::is_on(&switch),
                    cfg!(target_os = "macos"),
                    "{value}"
                );
                assert!(!switch.exists());
            }
        }
        // The key as a table at the end, too.
        let text = format!("{SEED}\n[recent-previews]\non = true\n");
        let dir = crate::app::test_folder();
        let path = dir.path().join("prev.toml");
        std::fs::write(&path, &text).unwrap();
        assert_eq!(Settings::load_or_create(&path, None).ok(), Some(expected));
    }

    /// The reviewer's case: a file is open in a window, then another file
    /// takes its place at its path. The row keeps its tile, as the window
    /// still shows the file it opened; no preview is made for it; a click
    /// brings that window forward without opening anything. Once the
    /// window closes, the row may show the new file's picture.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_open_in_a_window_keeps_its_tile_after_it_is_replaced() {
        let dir = crate::app::test_folder();
        let dir = std::fs::canonicalize(dir.path()).unwrap();
        let path = dir.join("student.png");
        std::fs::write(&path, b"first submission").unwrap();
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        let open = window::Id::unique();
        let tab = prev.new_tab(Content::Document(Document {
            path: path.clone(),
            kind: Ok(None),
            pdf: None,
            images: None,
            markdown: None,
        }));
        prev.windows
            .insert(open, Window::new(tab, Size::new(900.0, 700.0)));
        let before = looks();
        let _ = prev.set_recent_files(vec![(path.clone(), std::fs::metadata(&path).unwrap())]);
        assert!(prev.recent_files[0].preview.is_some());
        assert_eq!(looks(), before, "a preview was started for an open file");
        assert!(prev.previews.is_empty());

        // Another file is put in its place, as a save by another app does.
        let incoming = dir.join("incoming.png");
        std::fs::write(&incoming, b"another student's work").unwrap();
        std::fs::rename(&incoming, &path).unwrap();
        let replaced = start::preview::Key::now(&path).unwrap();
        assert_ne!(prev.recent_files[0].preview.as_ref(), Some(&replaced));
        let before = looks();
        let _ = prev.update(Message::StartRechecked(
            prev.start_generation,
            prev.start_windows(),
            vec![(path.clone(), Some(replaced.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&replaced));
        assert_eq!(looks(), before, "a preview was started for an open file");
        assert!(prev.previews.is_empty());

        // Even with the replacement's picture made, the row shows its tile.
        let _ = prev.previews.want([replaced.clone()]);
        let picture = iced::widget::image::Handle::from_rgba(1, 1, vec![244, 0, 0, 255]);
        let _ = prev.previews.made(
            replaced.clone(),
            Some(replaced.clone()),
            start::preview::Made::Picture(picture, None, 0),
            true,
        );
        assert!(prev.pictures().of(&prev.recent_files[0]).is_none());

        // A click brings the open window forward: no window opens and the
        // file is not looked at.
        let windows = prev.windows.len();
        let before = looks();
        let _ = prev.update(Message::External(External::OpenPaths(vec![path.clone()])));
        assert_eq!(prev.windows.len(), windows);
        assert_eq!(looks(), before);

        // Closed, the window no longer shows the file.
        prev.windows.remove(&open);
        let _ = prev.update(Message::Nothing);
        assert!(prev.pictures().of(&prev.recent_files[0]).is_some());
    }

    /// A one-pixel PNG.
    #[cfg(target_os = "macos")]
    const PIXEL: [u8; 70] = [
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// prev with previews on, a start window, and `path` listed with the
    /// key of the file there now, as its preview was made for.
    #[cfg(target_os = "macos")]
    fn listing(path: &Path) -> (Prev, start::preview::Key) {
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        let shown = start::preview::Key::now(path).unwrap();
        prev.recent_files.push(start::RecentFile {
            modified: None,
            path: path.to_owned(),
            preview: Some(shown.clone()),
        });
        (prev, shown)
    }

    #[cfg(target_os = "macos")]
    mod pictured_tests;

    /// prev with previews on, a start window, and the samples listed with
    /// their keys, settled: the window's first previews started.
    #[cfg(target_os = "macos")]
    fn settled(dir: &Path) -> (Prev, window::Id) {
        let mut prev = bare(true);
        let id = start_window(&mut prev);
        for (path, metadata) in recent_samples(dir) {
            prev.recent_files.push(start::RecentFile {
                modified: None,
                preview: start::preview::Key::of(&path, &metadata),
                path,
            });
        }
        let _ = prev.update(Message::Nothing);
        (prev, id)
    }

    /// At most one look at the rows' files is under way: ticks during it
    /// are let go. A look that finishes after the list, the rows shown or
    /// the start windows changed changes nothing, so an older look cannot
    /// put back a key the rows have moved on from.
    #[cfg(target_os = "macos")]
    #[test]
    fn looks_at_the_rows_are_one_at_a_time_and_let_go_when_out_of_date() {
        let dir = crate::app::test_folder();
        let (mut prev, id) = settled(dir.path());
        let pdf = prev.recent_files[0].path.clone();
        let old = prev.recent_files[0].preview.clone().unwrap();

        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        let _ = prev.update(Message::StartRecheck);
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before + 1, "ticks during a look started more");
        let (generation, windows) = (prev.start_generation, prev.start_windows());

        // The file changes, and the list is read again meanwhile.
        std::fs::write(&pdf, b"changed, and longer than before").unwrap();
        let listed = recent_samples(dir.path());
        let _ = prev.set_recent_files(listed);
        let new = prev.recent_files[0].preview.clone().unwrap();
        assert_ne!(new, old);
        // The look started before comes back with what it found then.
        let _ = prev.update(Message::StartRechecked(
            generation,
            windows,
            vec![(pdf.clone(), Some(old.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        // Done, the next tick looks again.
        let before = looks();
        let _ = prev.update(Message::StartRecheck);
        assert_eq!(looks(), before + 1);

        // Out of date as well once the search changed, or a start window
        // closed.
        let current = |prev: &Prev| (prev.start_generation, prev.start_windows());
        let (generation, windows) = current(&prev);
        let _ = prev.update(Message::StartView(
            id,
            prev_store::settings::StartView::List,
        ));
        let _ = prev.update(Message::StartQuery(id, "a".into()));
        let _ = prev.update(Message::StartRechecked(
            generation,
            windows,
            vec![(pdf.clone(), Some(old.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        let _ = prev.update(Message::StartRecheck);
        let other = start_window(&mut prev);
        let _ = prev.update(Message::Nothing);
        let (generation, windows) = current(&prev);
        prev.windows.remove(&other);
        let _ = prev.update(Message::StartRechecked(
            generation,
            windows,
            vec![(pdf.clone(), Some(old.clone()))],
        ));
        assert_eq!(prev.recent_files[0].preview.as_ref(), Some(&new));
        // Current, a look is taken.
        let (generation, windows) = current(&prev);
        let _ = prev.update(Message::StartRechecked(
            generation,
            windows,
            vec![(pdf.clone(), None)],
        ));
        assert_eq!(prev.recent_files[0].preview, None);
    }

    /// Closing one of two start windows stops the preview only the closed
    /// one wanted.
    #[cfg(target_os = "macos")]
    #[test]
    fn closing_any_start_window_changes_the_previews_wanted() {
        let dir = crate::app::test_folder();
        let mut prev = bare(true);
        // Room for one row only.
        let short = start_window(&mut prev);
        prev.settings.start_view = prev_store::settings::StartView::List;
        prev.start_mut(short).unwrap().viewport = 60.0;
        for (path, metadata) in recent_samples(dir.path()) {
            prev.recent_files.push(start::RecentFile {
                modified: None,
                preview: start::preview::Key::of(&path, &metadata),
                path,
            });
        }
        let pdf = prev.recent_files[0].preview.clone().unwrap();
        // The other shows only the PNG, found by a search.
        let searching = start_window(&mut prev);
        let _ = prev.update(Message::StartView(
            searching,
            prev_store::settings::StartView::List,
        ));
        let _ = prev.update(Message::StartQuery(searching, "b.png".into()));
        assert_eq!(prev.previews.running(), [(pdf.clone(), false)]);
        // One at a time: the PNG waits for the PDF.
        prev.windows.remove(&short);
        let _ = prev.update(Message::Nothing);
        assert_eq!(prev.previews.running(), [(pdf, true)]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn previews_default_on_and_the_explicit_off_choice_survives_relaunch() {
        let dir = crate::app::test_folder();
        let settings = dir.path().join("prev.toml");
        let switch = dir.path().join("recent-previews");
        let launch = || {
            let loaded = Settings::load_or_create(&settings, None).unwrap();
            let mut prev = Prev::with_settings(loaded, Some(settings.clone()), None, None);
            prev.load_previews_switch(Some(switch.clone()));
            prev
        };
        let mut prev = launch();
        assert!(prev.previews_on());
        let saved = std::fs::read(&settings).unwrap();
        let _ = prev.update(Message::RecentPreviewsToggled(false));
        assert!(!prev.previews_on());
        assert_eq!(std::fs::read(&switch).unwrap(), b"off\n");
        assert_eq!(std::fs::read(settings.clone()).unwrap(), saved);
        let mut prev = launch();
        assert!(!prev.previews_on());
        let _ = start_window(&mut prev);
        let before = looks();
        let _ = prev.set_recent_files(recent_samples(dir.path()));
        assert_eq!(looks(), before);
        assert!(prev.previews.is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn drop_anywhere_opens_a_second_pdf_tab_or_skips_the_document_under_settings() {
        use iced::futures::{StreamExt, executor::block_on};
        let dir = crate::app::test_folder();
        let first = dir.path().join("Original.pdf");
        let second = dir.path().join("Dropped.pdf");
        let bitmap = prev_pdf::engine::Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let bytes =
            prev_pdf::image_page_document(&bitmap, prev_pdf::geometry::Size::new(200.0, 300.0))
                .unwrap();
        std::fs::write(&first, &bytes).unwrap();
        std::fs::write(&second, &bytes).unwrap();
        for settings_open in [false, true] {
            let mut prev = bare(false);
            let (mut pdf, opening) = PdfWindow::open(first.clone());
            let mut opening = iced_runtime::task::into_stream(opening).unwrap();
            let Some(iced_runtime::Action::Output(loaded)) = block_on(opening.next()) else {
                panic!("PDF did not load")
            };
            let _ = pdf.update(loaded);
            assert!(pdf.viewer().is_some());
            let content = Content::Document(Document {
                path: first.clone(),
                kind: Ok(Some(FileKind::Pdf)),
                pdf: Some(Box::new(pdf)),
                images: None,
                markdown: None,
            });
            let tab = prev.new_tab(content);
            let old = tab.id;
            let id = window::Id::unique();
            let mut window = Window::new(tab, Size::new(780.0, 660.0));
            window.surface = Some(60);
            window.settings_open = settings_open;
            prev.windows.insert(id, window);
            let probe = if settings_open {
                // Even with Control held, the native file drop belongs to Settings.
                prev.control = true;
                let _ = prev.update(Message::External(External::Drag(DragEvent::Entered {
                    surface: 60,
                    x: 410.0,
                    y: 300.0,
                    accepted: true,
                })));
                let uri_list = format!("file://{}\r\n", second.to_string_lossy());
                prev.update(Message::External(External::Drag(DragEvent::Dropped {
                    surface: 60,
                    x: 410.0,
                    y: 300.0,
                    mime: prev::dnd::URI_LIST_MIME.into(),
                    data: uri_list.into_bytes(),
                    action: prev::drag::Action::Copy,
                })))
            } else {
                prev.update(Message::DropDecodedTargeted(
                    old,
                    410.0,
                    300.0,
                    prev::drag::Action::Copy,
                    prev::drag::Dropped::Files(vec![second.clone()]),
                    false,
                    prev::pdf::window::DropTarget::Default,
                ))
            };
            let _ = tab_open::finish_probes(&mut prev, probe);
            let target = std::fs::canonicalize(&second).unwrap();
            assert_eq!(prev.pdf_mut(old).unwrap().viewer().unwrap().page_count(), 1);
            assert_eq!(std::fs::read(&first).unwrap(), bytes);
            if settings_open {
                assert!(prev.tab_showing(&target).is_none());
                assert_eq!(prev.windows.len(), 1);
                assert_eq!(prev.windows[&id].tabs.len(), 1);
                assert!(prev.windows[&id].settings_open);
            } else {
                let dropped = prev.tab_showing(&target).expect("dropped PDF opened immediately");
                let (where_opened, _) = prev.locate(dropped).unwrap();
                assert_eq!(where_opened, id);
                assert_eq!(prev.windows[&id].tabs.len(), 2);
                assert!(prev.pdf_mut(dropped).unwrap().tab_strip_visible());
            }
        }
    }

    fn omarchy_dark() -> omarchy::Palette {
        let rgb = |red, green, blue| omarchy::Rgb { red, green, blue };
        omarchy::Palette {
            name: "hackerman".into(),
            mode: omarchy::Mode::Dark,
            background: rgb(0, 0, 0),
            foreground: rgb(255, 255, 255),
            accent: rgb(0x82, 0xfb, 0x9c),
            success: rgb(0, 255, 0),
            warning: rgb(255, 255, 0),
            danger: rgb(255, 0, 0),
        }
    }

    fn choice(
        appearance: Appearance,
        system_accent: bool,
        omarchy: Option<&omarchy::Palette>,
        system_dark: bool,
    ) -> (Color, bool) {
        theme_choice(
            &Settings {
                appearance,
                colors: system_accent.then_some(settings::ColorChoice::System),
                ..Settings::default()
            },
            omarchy,
            None,
            system_dark,
        )
    }

    #[test]
    fn follows_system_without_omarchy() {
        assert_eq!(
            choice(Appearance::System, true, None, true),
            (ui::scheme::DEFAULT_SEED, true)
        );
        assert_eq!(
            choice(Appearance::Light, true, None, true),
            (ui::scheme::DEFAULT_SEED, false)
        );
    }

    #[test]
    fn omarchy_accent_seeds_the_scheme() {
        let omarchy = omarchy_dark();
        let accent = Color::from_rgb8(0x82, 0xfb, 0x9c);
        assert_eq!(
            choice(Appearance::System, true, Some(&omarchy), false),
            (accent, true),
            "the Omarchy mode wins when following the system"
        );
        assert_eq!(
            choice(Appearance::Light, true, Some(&omarchy), true),
            (accent, false)
        );
    }

    #[test]
    fn system_accent_seeds_the_scheme_without_omarchy() {
        let accent = Color::from_rgb8(0x00, 0x78, 0xd4);
        let with = |on: bool, omarchy: Option<&omarchy::Palette>| {
            theme_choice(
                &Settings {
                    colors: on.then_some(settings::ColorChoice::System),
                    ..Settings::default()
                },
                omarchy,
                Some(accent),
                false,
            )
            .0
        };
        assert_eq!(with(true, None), accent);
        assert_eq!(with(false, None), ui::scheme::COVE_SEED);
        assert_eq!(
            with(true, Some(&omarchy_dark())),
            Color::from_rgb8(0x82, 0xfb, 0x9c),
            "the Omarchy accent comes first"
        );
    }

    #[test]
    fn picked_color_seeds_the_scheme_without_the_system_accent() {
        let red = Color::from_rgb8(0xe5, 0x39, 0x35);
        let settings = |system_accent: bool| Settings {
            colors: Some(if system_accent {
                settings::ColorChoice::System
            } else {
                settings::ColorChoice::Custom
            }),
            accent_color: Some("#E53935".into()),
            ..Settings::default()
        };
        let blue = Color::from_rgb8(0x00, 0x78, 0xd4);
        assert_eq!(
            theme_choice(&settings(false), None, Some(blue), false).0,
            red
        );
        assert_eq!(
            theme_choice(&settings(true), None, None, false).0,
            red,
            "no system accent"
        );
        assert_eq!(
            theme_choice(&settings(true), None, Some(blue), false).0,
            blue
        );
        assert_eq!(hex_to_color("#e53935"), Some(red));
        assert_eq!(color_to_hex(red), "#E53935");
        assert_eq!(hex_to_color("nope"), None);
    }

    #[test]
    fn omarchy_accent_can_be_turned_off() {
        let omarchy = omarchy_dark();
        assert_eq!(
            choice(Appearance::System, false, Some(&omarchy), false),
            (ui::scheme::COVE_SEED, false)
        );
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn storage_paths_must_exist_and_be_writable() {
        let dir = crate::app::test_folder();
        let folder = dir.path().join("signatures");
        assert!(
            check_storage(Storage::Signatures, &folder).is_err(),
            "missing folder"
        );
        std::fs::create_dir(&folder).unwrap();
        assert!(check_storage(Storage::Signatures, &folder).is_ok());
        assert!(check_storage(Storage::Signatures, std::path::Path::new("relative")).is_err());
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"").unwrap();
        assert!(check_storage(Storage::Versions, &file).is_err(), "a file");
        // Bookmarks are a file in an existing folder, new or not.
        assert!(check_storage(Storage::Bookmarks, &folder.join("bookmarks.toml")).is_ok());
        assert!(
            check_storage(Storage::Bookmarks, &folder).is_err(),
            "a folder"
        );
        assert!(
            check_storage(
                Storage::Bookmarks,
                &dir.path().join("missing/bookmarks.toml")
            )
            .is_err()
        );
        assert!(
            check_storage(Storage::Signatures, std::path::Path::new("/proc/prev-test")).is_err()
        );
        // Nothing is left behind by the write test.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
