//! The iced application: one window per document, plus start and settings
//! windows. The integration drivers exercise the same message loop, with
//! access to internal state through this unpublished crate.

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
use prev::{dialog, portal, ui};
use prev_store::settings::{self, Appearance, SYSTEM_LANGUAGE, Settings};
use raw_window_handle::RawWindowHandle;

use crate::External;

pub mod agents;
pub mod assistant;
pub mod combine_ui;
pub mod drag_preview;
pub mod paired;
pub mod reading_assistant;
pub mod reading_places;
pub mod session;
pub mod settings_view;
pub mod shortcut_editor;
pub mod tab_move;
pub mod tab_open;
#[cfg(feature = "public-updates")]
pub mod updates;
pub mod window_drop;
pub mod window_motion;
use prev::ui::{tab_keep, tabs};
use tab_open::OpenFrom;
pub use tabs::DocId;
pub mod start;
pub mod tools;
pub mod trash;

mod boot;
mod closing;
mod dispatch;
mod documents;
mod folder;
mod menu_state;
mod preferences;
mod recents;
mod rename;
mod state;
mod surface_drag;
mod update;
mod update_documents;
mod update_external;
mod update_settings;
mod update_start;
mod update_windows;
mod view;

#[path = "app/shortcuts.rs"]
mod shortcut_actions;

use preferences::refresh_default_app_status;
use state::KeyboardLayer;
use state::WindowMenuTarget;
pub use state::{CloseWait, Content, Document, Kind, Message, Scope, Tab, Window};
pub use state::{WindowMenu, WindowPick};

// Iced's render-result filter runs before update, without access to Prev.
// Only a document drawn in a live window can scope a paced redraw.
thread_local! {
    static PACED_DOCS: std::cell::RefCell<BTreeMap<window::Id, (DocId, Option<DocId>)>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

fn remember_paced_doc(id: window::Id, doc: DocId, peer: Option<DocId>) {
    PACED_DOCS.with_borrow_mut(|docs| docs.insert(id, (doc, peer)));
}

fn forget_paced_window(id: window::Id) {
    PACED_DOCS.with_borrow_mut(|docs| docs.remove(&id));
}

pub fn paced_window(doc: DocId) -> Option<window::Id> {
    PACED_DOCS.with_borrow(|docs| {
        docs.iter()
            .find_map(|(&id, &(active, peer))| (active == doc || peer == Some(doc)).then_some(id))
    })
}

/// The app id desktops match windows and launchers by: prev.run
/// Whether `key` is ⌘⌫ (or ⌘ Delete) or ⌘A: the Start list's own keys
///.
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

fn pdf_file_identity(stamp: prev_pdf::worker::FileStamp) -> prev_store::atomic::FileIdentity {
    prev_store::atomic::FileIdentity {
        len: stamp.len,
        dev: stamp.dev,
        ino: stamp.ino,
        mtime_sec: stamp.mtime_sec,
        mtime_nsec: stamp.mtime_nsec,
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
/// finds them: Move to Trash closes them all.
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

pub struct ShareWait {
    pub doc: DocId,
    requested_path: PathBuf,
    pub path: PathBuf,
    ticket: u64,
    checking_disk: bool,
}

#[cfg(headless)]
#[derive(Debug, Clone)]
pub struct ShareDrag {
    pub entry_id: String,
    pub last_y: Option<f32>,
    pub accumulated_dy: f32,
}

pub struct Prev {
    #[cfg(feature = "public-updates")]
    pub updates: updates::Updates,
    pub session: session::Session,
    pub places: prev_store::places::Places,
    pub dirty_places: BTreeMap<DocId, reading_places::PendingPlace>,
    place_ticket: u64,
    pub open_batches: BTreeMap<u64, tab_open::Batch>,
    /// A drop during a slow first open waits for that exact reader.
    pub pending_pdf_views: Vec<(DocId, window::Id, PathBuf)>,
    has_linked_views: bool,
    open_batch_id: u64,
    /// How far tabs moved into a window that has yet to open were
    /// scrolled, put back once it has.
    pub carried: BTreeMap<DocId, tab_move::Carry>,
    /// The picture of a carried tab's window under the pointer.
    pub drag_preview: Option<drag_preview::DragPreview>,
    /// A Cove window, or a tab pulled out of one, dragged toward another
    /// window's pages.
    pub window_drop: Option<window_drop::WindowDrop>,
    /// The window whose own tab, pulled out of its row, is over its page,
    /// which shows the Open in New Window card.
    pub new_window_card: Option<window::Id>,
    /// The Open in New Tab card a dragged window brings up over another
    /// Markdown, photo or drawing window's page.
    pub join_card: Option<window_drop::JoinCard>,
    /// A picture of the window moved by its top bar, to fly into the tab it
    /// becomes.
    pub window_drop_picture: Option<(window::Id, drag_preview::Thumbnail)>,
    /// Windows fading or gliding and pictures flying, a step each frame
    ///; how strongly each window Cove faded shows; and whether
    /// frames are coming.
    pub motions: Vec<window_motion::Motion>,
    pub window_alphas: BTreeMap<window::Id, f64>,
    motion_ticking: bool,
    preview_ticket: u64,
    /// The tab that started the drag under way, told how it ends.
    pub drag_origin: Option<DocId>,
    /// The document whose title is being handled now, while its
    /// message runs, so a drag it starts is known to carry the whole tab.
    pub title_press: Option<DocId>,
    /// The drag under way was started from a document's title, so
    /// it carries that whole document (not some of its pages, a picture or
    /// text), and another Cove window may take the tab itself into Split View.
    pub drag_whole: bool,
    pub reading_app_picker: bool,
    #[cfg(headless)]
    share_drag: Option<ShareDrag>,
    pub share_customizer_entries: Vec<prev::share_macos::ShareEntry>,
    /// Whether Ctrl (Control on macOS) is held, which puts drops in the
    /// window's sidebar: among a document's pages, or with an image
    /// window's images.
    pub control: bool,
    /// The modifier keys held, for ⌘-click and ⇧-click on the Start
    /// screen's files.
    modifiers: Modifiers,
    pub windows: BTreeMap<window::Id, Window>,
    next_doc: u64,
    /// The recent files the start window lists, newest first.
    pub recent_files: Vec<start::RecentFile>,
    /// Reads of the recent files started, so that only the latest is used.
    pub recent_reads: u64,
    /// A read of the recent files is under way.
    pub recent_slow: bool,
    /// The recent files were asked for again while that read was under way.
    pub recent_again: bool,
    /// The recent files' previews, made and to be made.
    pub previews: start::preview::Previews,
    grading: Option<std::sync::Arc<ui::reading::folder::Preferences>>,
    folder_steps: BTreeMap<DocId, folder::Step>,
    folder_holds: BTreeMap<window::Id, folder::Hold>,
    /// The tool in hand before a folder step reached a file without markup.
    folder_tools: BTreeMap<window::Id, pdf_window::StepTool>,
    /// The size and place the next document window opens with: the Start
    /// window it replaces, so opening a file from Start keeps the frame.
    pub next_frame: Option<(Size, Option<iced::Point>)>,
    /// The files the document windows showed after the last update.
    documents_seen: Vec<PathBuf>,
    /// PDF windows opened and closed as of the last update; when it
    /// changes, each window's share of tile memory may have shrunk.
    tile_shares_seen: usize,
    picture_budget: prev::memory_budget::Budget,
    /// Counts each change to the start windows' list, or to which rows
    /// they show; a look at the rows' files started before is let go.
    pub start_generation: u64,
    /// The rows each start window showed after the last update.
    rows_seen: Vec<start::Rows>,
    /// Whether a look at the rows' files is under way; at most one is.
    pub recheck_running: Option<start::preview::Cancel>,
    pub settings: Settings,
    pub settings_path: Option<PathBuf>,
    pub settings_error: Option<String>,
    markup_write: Option<preferences::MarkupWrite>,
    /// True when the settings file on disk failed to parse on startup and
    /// must not be overwritten by background reading-preference saves.
    settings_unreadable: bool,
    /// The assistant's models, as the file the apps share has them.
    assistant_models: Vec<assistant::AssistantModel>,
    models_path: Option<PathBuf>,
    /// macOS's accent color, when it has one.
    pub system_accent: Option<Color>,
    system_mode: iced::theme::Mode,
    pub theme: Theme,
    /// Documents still being written after their windows closed.
    pub pending_saves: usize,
    drag_cleanup_queued: bool,
    /// Tabs being saved for a window close or Quit.
    pub closing: BTreeMap<DocId, CloseWait>,
    pub close_prompts: BTreeMap<DocId, Scope>,
    close_waits: u64,
    /// Quit was chosen: prev ends once every window's edits are written.
    pub quitting: bool,
    /// AppKit asked to quit. Its request needs a reply even if a menu
    /// quit was already waiting for the same documents.
    pub system_terminating: bool,
    pub system_quit_ticket: u64,
    system_quit_check_queued: bool,
    #[cfg(headless)]
    pub system_quit_replies: Vec<bool>,
    /// The window whose edits File > Share is writing before it hands the
    /// file over, with the number of the wait.
    pub share_wait: Option<ShareWait>,
    /// Move to Trash warnings shown and not yet answered, by number
    ///.
    pub trash_questions: BTreeMap<u64, trash::Question>,
    pub trash_tickets: u64,
    /// Files the person agreed to move, waiting for their tabs to close.
    pub trash_batches: Vec<trash::Batch>,
    /// The warnings' words, for tests, which cannot show the sheet.
    #[cfg(headless)]
    pub trash_asked: Vec<(String, String)>,
    /// The notes about files that stayed, for tests.
    #[cfg(headless)]
    pub trash_notes: Vec<(String, String)>,
    /// Where each file moved landed in the Trash, for tests to check and
    /// then clear away.
    #[cfg(headless)]
    pub trash_landed: Vec<PathBuf>,
    /// The folders Show in Finder would have shown, for tests, which must
    /// not open Finder.
    #[cfg(headless)]
    pub revealed: Vec<PathBuf>,
    /// Whether the system allows animations (its reduced motion setting).
    pub system_animations: bool,
    /// Whether the keyboard layout in use types right to left, if the
    /// system says.
    keyboard_rtl: Option<bool>,
    /// The window that last had the focus, which menu bar items act on.
    pub focused: Option<window::Id>,
    focus_order: Vec<window::Id>,
    /// Agents waiting to be allowed to control prev, and the ones turned
    /// away.
    #[cfg(feature = "mcp")]
    agents: agents::Agents,
    /// The Settings tab shown, kept for the next time Settings opens.
    pub settings_tab: settings_view::SettingsTab,
    pub shortcut_editor: shortcut_editor::Editor,
    /// Settings ▸ General shows its rarely needed options.
    pub more_general_options: bool,
    /// Settings ▸ Reading shows its rarely needed options.
    pub more_reading_options: bool,
    accent_picker: Option<ui::color_picker::State>,
    /// The model being added in Settings' Assistant tab.
    pub model_form: assistant::ModelForm,
    /// The notices each tab held after the last update, so new ones
    /// get their timer.
    pub notices_seen: BTreeMap<DocId, Vec<String>>,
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
    pub combine_dialog: Option<combine_ui::CombineDialog>,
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
pub fn check_storage(storage: Storage, path: &std::path::Path) -> Result<(), String> {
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
    let png = include_bytes!("../../prev/assets/cove-window.png");
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height).ok()
}

/// Allow eligible Continuous PDF windows to carry their reading place.
pub const KEEP_PLACE: bool = true;

/// What [`ui::title_strip`] is told may be kept for `window`: nothing
/// while [`KEEP_PLACE`] is off.
pub fn may_keep(window: &Window) -> Option<u64> {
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
pub fn keep_scrolling(window: &Window) -> Option<u64> {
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

/// Ends the app.
fn quit<T>() -> Task<T> {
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

/// A round button that picks `color` for the scheme, ringed when chosen.
fn accent_swatch<'a>(
    index: usize,
    color: Color,
    selected: bool,
    replace_target: bool,
) -> Element<'a, Message> {
    // Zero dark outline on unselected accent swatches;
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
pub fn theme_choice(
    settings: &Settings,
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

/// Asks for the monitor's size, to shrink a new window that would not fit it.
fn fit_to_monitor(id: window::Id) -> Task<Message> {
    window::monitor_size(id).map(move |size| Message::MonitorSize(id, size))
}

/// On macOS, the title bar is transparent over prev's own chrome, which
/// runs up behind it; see `title_bar`.
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        titlebar_transparent: true,
        fullsize_content_view: true,
        ..PlatformSpecific::default()
    }
}

/// The runtime drops this callback if Close has already removed its window.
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

/// The size a window with `content` opens at, and the smallest it gets,
/// with `recent` recent files for a start window.
pub fn window_sizes(content: &Content, recent: usize) -> (Size, Option<Size>) {
    match content {
        Content::Start(_) => (start::window_size(recent), start::min_size(recent)),
        Content::Document(_) => (Size::new(900.0, 700.0), Some(pdf_window::MIN_WINDOW)),
    }
}
