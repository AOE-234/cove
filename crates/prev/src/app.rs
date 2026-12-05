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
use prev::ui::button::{self, Kind};
use prev::ui::component::Backdrop;
use prev::ui::dir::row;
use prev::ui::{Icon, Type, component, icon, style};
use prev::{column, row};
use prev::{dialog, omarchy, portal, ui};
use prev_store::settings::{self, Appearance, SYSTEM_LANGUAGE, Settings};
use raw_window_handle::RawWindowHandle;

use crate::External;

mod agents;
pub(crate) mod assistant;
#[cfg(all(test, target_os = "macos"))]
mod place_tests;
#[cfg(target_os = "macos")]
mod preview_open;
mod previews_switch;
#[cfg(target_os = "macos")]
mod reading_assistant;
#[cfg(all(test, target_os = "macos"))]
mod rename_tests;
#[cfg(all(test, unix))]
mod save_tests;
mod settings_view;
mod start;
mod tools;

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

/// The document window of `windows` showing the file at `path`, if any:
/// as its document, as its in-flight rename destination, or among its images.
fn showing(windows: &BTreeMap<window::Id, Window>, path: &Path) -> Option<window::Id> {
    windows
        .iter()
        .find_map(|(id, window)| match &window.content {
            Content::Document(document)
                if document.path == path
                    || document
                        .pdf
                        .as_deref()
                        .and_then(PdfWindow::pending_rename_target)
                        .is_some_and(|target| {
                            target == path
                                || prev_store::paths::canonical(target)
                                    == prev_store::paths::canonical(path)
                        })
                    || document
                        .images
                        .as_ref()
                        .is_some_and(|images| images.paths().any(|shown| shown == path)) =>
            {
                Some(*id)
            }
            _ => None,
        })
}

/// The files the document windows of `windows` show, in window order.
#[cfg(target_os = "macos")]
fn shown_documents(windows: &BTreeMap<window::Id, Window>) -> impl Iterator<Item = &Path> {
    windows.values().flat_map(|window| {
        let (path, pending, images) = match &window.content {
            Content::Document(document) => (
                Some(document.path.as_path()),
                document
                    .pdf
                    .as_deref()
                    .and_then(PdfWindow::pending_rename_target),
                document.images.as_deref(),
            ),
            Content::Start(_) => (None, None, None),
        };
        path.into_iter()
            .chain(pending)
            .chain(images.into_iter().flat_map(|images| images.paths()))
    })
}

/// How long a notice shows before it goes away by itself.
const NOTICE_TIME: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a closing window, or quitting prev, waits for its edits to be
/// written before it stays open and says so.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

#[cfg(target_os = "macos")]
struct ShareWait {
    window: window::Id,
    ticket: u64,
    checking_disk: bool,
}

pub struct Prev {
    /// The window that started the drag under way, told how it ends.
    drag_origin: Option<window::Id>,
    #[cfg(target_os = "macos")]
    reading_app_picker: bool,
    /// Whether Ctrl (Control on macOS) is held, which puts drops in the
    /// window's sidebar: among a document's pages, or with an image
    /// window's images.
    control: bool,
    windows: BTreeMap<window::Id, Window>,
    /// The recent files the start window lists, newest first.
    #[cfg(target_os = "macos")]
    recent_files: Vec<start::RecentFile>,
    /// Whether the last read of the recent files stopped with enough for
    /// the compact view, so the full list reads them again.
    #[cfg(target_os = "macos")]
    recent_cut: bool,
    /// Reads of the recent files started, so that only the latest is used.
    #[cfg(target_os = "macos")]
    recent_reads: u64,
    /// A read of the recent files under way, and how many files it looks
    /// for; no other starts until it ends.
    #[cfg(target_os = "macos")]
    recent_slow: Option<usize>,
    /// The recent files were asked for again while that read was under way.
    #[cfg(target_os = "macos")]
    recent_again: bool,
    /// The recent files' previews, made and to be made.
    previews: start::preview::Previews,
    #[cfg(target_os = "macos")]
    checking_clicks: BTreeMap<PathBuf, (start::preview::Key, prev::preview_helper::Fingerprint)>,
    #[cfg(target_os = "macos")]
    checked_open: Option<preview_open::Opening>,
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
    /// Windows that close once their edits are written, with the number
    /// of the wait, which its time limit names.
    closing: BTreeMap<window::Id, u64>,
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
    /// Whether the system allows animations (its reduced motion setting).
    system_animations: bool,
    /// Whether the keyboard layout in use types right to left, if the
    /// system says.
    keyboard_rtl: Option<bool>,
    /// The window that last had the focus, which menu bar items act on.
    focused: Option<window::Id>,
    /// Agents waiting to be allowed to control prev, and the ones turned
    /// away.
    agents: agents::Agents,
    /// The Settings tab shown, kept for the next time Settings opens.
    settings_tab: settings_view::SettingsTab,
    /// The model being added in Settings' Assistant tab.
    model_form: assistant::ModelForm,
    /// The notices each window showed after the last update, so new ones
    /// get their timer.
    notices_seen: BTreeMap<window::Id, Vec<String>>,
    /// Storage paths as typed in the settings dialog, before applying.
    storage_drafts: [String; 3],
    /// Why a typed or chosen path was refused, per storage row.
    storage_errors: [Option<String>; 3],
    /// How the last attempt to make prev the system's default app went.
    /// Not a setting: only the system's own setting changes.
    default_app: Option<Result<default_app::Outcome, default_app::Failure>>,
    /// How many of the file types prev opens now, as last read.
    default_app_status: Option<default_app::Status>,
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
    let probe = folder.join(format!(".prev-write-test-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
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
/// before. Only a PDF's, in the one case [`PdfWindow::place_to_keep`]
/// allows; every other window starts afresh at the top, as the installed
/// build always did.
fn keep_scrolling(window: &Window) -> Option<u64> {
    let Content::Document(Document { pdf: Some(pdf), .. }) = &window.content else {
        return None;
    };
    pdf.place_to_keep()
}

/// A path as the settings dialog shows it, with `~` for the home folder.
fn shown_path(path: &std::path::Path) -> String {
    prev_store::paths::abbreviate_home(path)
        .to_string_lossy()
        .into_owned()
}

struct Window {
    content: Content,
    fullscreen: bool,
    notice: Option<String>,
    #[cfg(target_os = "macos")]
    preview_open: Option<preview_open::Opening>,
    #[cfg(target_os = "macos")]
    preview_notice: Option<String>,
    /// The `wl_surface`, window or content view pointer, used to match
    /// drag events to windows.
    surface: Option<usize>,
    drag_hover: bool,
    /// The settings dialog, shown over this window.
    settings_open: bool,
    /// The window's size, for telling when the pointer leaves it.
    size: Size,
    /// The assistant panel, when open, with the window's chat.
    assistant: Option<assistant::Panel>,
    /// The height of the system title bar over the window's content, which
    /// prev leaves room for in its chrome color: on macOS, where the bar is
    /// transparent; zero elsewhere and in full screen.
    title_bar: f32,
}

impl Window {
    /// A window showing `content` at `size`, as it opens.
    fn new(content: Content, size: Size) -> Self {
        Self {
            content,
            fullscreen: false,
            notice: None,
            #[cfg(target_os = "macos")]
            preview_open: None,
            #[cfg(target_os = "macos")]
            preview_notice: None,
            surface: None,
            drag_hover: false,
            settings_open: false,
            size,
            assistant: None,
            title_bar: 0.0,
        }
    }

    #[cfg(target_os = "macos")]
    fn pdf_chrome(&self) -> bool {
        matches!(
            self.content,
            Content::Document(Document { pdf: Some(_), .. })
        )
    }

    /// Notes whether the window is full screen, for its toolbar's button.
    fn show_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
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
}

enum Content {
    Start(start::Start),
    Document(Document),
}

struct Document {
    path: PathBuf,
    kind: Result<Option<FileKind>, String>,
    pdf: Option<Box<PdfWindow>>,
    images: Option<Box<ImageWindow>>,
    markdown: Option<Box<MarkdownWindow>>,
}

impl Document {
    fn shown_path(&self) -> &Path {
        self.images
            .as_ref()
            .map_or(&self.path, |images| images.current_path())
    }
}

#[cfg(target_os = "macos")]
impl Content {
    fn share_path(&self, settings_open: bool) -> Option<&Path> {
        match self {
            Self::Document(doc)
                if !settings_open
                    && (doc.images.is_some()
                        || matches!(doc.kind, Ok(Some(FileKind::Pdf | FileKind::Markdown)))) =>
            {
                Some(doc.shown_path())
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    External(External),
    /// The recent files a slow read found, and which read it was.
    #[cfg(target_os = "macos")]
    #[allow(clippy::type_complexity)]
    RecentFilesRead(u64, Option<(Vec<(PathBuf, std::fs::Metadata)>, bool)>),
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
    NoticeExpired(window::Id, String),
    /// A drop was read: where it landed, what it brought, and whether Ctrl
    /// sent it to the sidebar.
    DropDecoded(
        window::Id,
        f32,
        f32,
        prev::drag::Action,
        prev::drag::Dropped,
        bool,
    ),
    ScaleFactor(window::Id, f32),
    Frame(std::time::Instant),
    /// A start window's full list of recent files opens (`true`) or
    /// closes.
    StartAll(window::Id, bool),
    /// The search typed in a start window's full list.
    StartQuery(window::Id, String),
    /// The start window's full list was scrolled to this far down.
    StartScrolled(window::Id, f32),
    StartViewport(window::Id, f32),
    /// Return in that search, with the search and the first file found
    /// as the window showed them, and the key of the preview it showed for
    /// it, if any; it opens that file if the window still shows the same.
    StartOpenFirst(
        window::Id,
        String,
        PathBuf,
        Option<(start::preview::Key, prev::preview_helper::Fingerprint)>,
    ),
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
    /// What that look found: each file's key now, if it has one; for the
    /// list as it was at that generation, in those start windows.
    StartRechecked(
        u64,
        Vec<window::Id>,
        Vec<(PathBuf, Option<start::preview::Key>)>,
    ),
    /// A click on a row that shows a preview made for the file with this
    /// key; the file opens only if it is still that one.
    StartOpenShown(start::preview::Key, prev::preview_helper::Fingerprint),
    #[cfg(target_os = "macos")]
    ClickChecked(
        start::preview::Key,
        prev::preview_helper::Fingerprint,
        Option<prev::preview_helper::Snapshot>,
    ),
    #[cfg(target_os = "macos")]
    OpenChecked(window::Id, preview_open::Stage, bool),
    #[cfg(target_os = "macos")]
    OpenTimedOut(window::Id),
    #[cfg(target_os = "macos")]
    DismissPreviewNotice(window::Id),
    /// Escape, which a text field takes for itself; the start window's
    /// full list still closes with it.
    EscapeCaptured(window::Id),
    Pdf(window::Id, pdf_window::Message),
    Image(window::Id, image_window::Message),
    Markdown(window::Id, markdown::Message),
    SystemTheme(iced::theme::Mode),
    Key(window::Id, Key, Modifiers),
    Modifiers(window::Id, Modifiers),
    MouseReleased(window::Id),
    /// The pointer entered (`true`) or left a window.
    Pointer(window::Id, bool),
    CloseSettings(window::Id),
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
    MakeDefaultApp,
    DefaultAppDone(Result<default_app::Outcome, default_app::Failure>),
    DefaultAppStatus(Option<default_app::Status>),
    StorageChoose(Storage),
    StorageChosen(Storage, Result<Option<PathBuf>, String>),
    AutoHideToolbarToggled(bool),
    Perform(window::Id, Action),
    DialogFinished(window::Id, Result<Vec<PathBuf>, String>),
    AppearanceSelected(Appearance),
    /// A language tag, or `system`.
    LanguageSelected(String),
    /// The input language's tag, or `system`.
    InputLanguageSelected(String),
    /// The keyboard layout changed direction.
    KeyboardDirection(Option<bool>),
    SystemAccentToggled(bool),
    OutsideControlToggled(bool),
    SettingsTab(settings_view::SettingsTab),
    ModelSettings(assistant::ModelMessage),
    #[cfg(target_os = "macos")]
    ChooseReadingApp(window::Id),
    #[cfg(target_os = "macos")]
    AssistantModeSelected(settings::AssistantMode),
    #[cfg(target_os = "macos")]
    ClearReadingApp,
    #[cfg(target_os = "macos")]
    ReadingAppChosen(window::Id, bool, Option<PathBuf>),
    #[cfg(target_os = "macos")]
    ReadingAppOpened(window::Id, Result<(), String>),
    /// Open or close a window's assistant panel.
    ToggleAssistant(window::Id),
    Assistant(window::Id, assistant::PanelMessage),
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
    RunAnswered(window::Id, bool),
    /// Settings: ask before a tool of this kind runs, or not.
    AskBeforeToggled(tools::Kind, bool),
    /// A tool that waited on something answers.
    ToolAnswer(tools::Answer, Result<tools::Output, prev::control::Error>),
    /// point_at found the text to outline on a page, or not.
    ToolPoint(
        window::Id,
        tools::Answer,
        usize,
        f32,
        Result<prev_pdf::geometry::Rect, prev::control::Error>,
    ),
    /// A tool waiting for an image's markup to open looks again.
    ToolDeferred(tools::Answer, &'static str, serde_json::Value, u32),
    /// apply_redactions counted the marks to apply, or found none.
    ToolRedact(
        window::Id,
        tools::Answer,
        Result<usize, prev::control::Error>,
    ),
    /// replace_image saved the new image, or could not.
    ToolReplaced(
        window::Id,
        tools::Answer,
        Result<(u32, u32), prev::control::Error>,
    ),
    /// A markup tool found the edits to make in a window, then answers.
    ToolMarkup(
        window::Id,
        tools::Route,
        tools::Answer,
        Vec<prev::pdf::viewer::editing::AgentEdit>,
        tools::Output,
    ),
    /// A color picked for the scheme, as "#RRGGBB".
    AccentPicked(String),
    DismissNotice(window::Id),
    AnimationsEnabled(Option<bool>),
    SystemAccent(Option<(u8, u8, u8)>),
    FinalSaveDone,
    /// A window waiting to close has waited CLOSE_WAIT for its edits to be
    /// written.
    CloseWaitOver(window::Id, u64),
    /// Check again once Iced has applied its current batch of input.
    SystemQuitReady(u64),
    /// Bounds the whole AppKit request, including any later round of saves.
    #[cfg(target_os = "macos")]
    SystemQuitWaitOver(u64),
    /// File > Share has waited CLOSE_WAIT for a window's edits.
    #[cfg(target_os = "macos")]
    ShareWaitOver(u64),
    #[cfg(target_os = "macos")]
    ShareDiskChecked(u64, u64, bool),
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
        let (settings, settings_error) = match loaded {
            Some(Ok(settings)) => (settings, None),
            Some(Err(error)) => (
                Settings::default(),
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
        // Only read here: the file is written when the switch is flipped.
        prev.recent_previews_file = previews_switch::default_path();
        prev.recent_previews = prev
            .recent_previews_file
            .as_deref()
            .is_some_and(previews_switch::is_on);
        let models = prev.load_models();
        ui::component::set_floating_bars(prev.settings.auto_hide_toolbar);
        ui::shape::set_surface(prev.settings.corner_radius);
        ui::component::set_floating_transparency(prev.settings.overlay_transparency);
        prev.apply_motion();
        prev.apply_input_direction();
        #[cfg(target_os = "macos")]
        prev::menu_macos::install();
        prev.reload_omarchy();
        let task = prev.open_paths(paths);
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
            Task::batch([task, system, motion, read_system_accent(), models, defaults]),
        )
    }

    /// prev with `settings`, before it loads anything, opens a window or
    /// sets up the menu bar.
    fn with_settings(
        settings: Settings,
        settings_path: Option<PathBuf>,
        settings_error: Option<String>,
        omarchy_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            drag_origin: None,
            #[cfg(target_os = "macos")]
            reading_app_picker: false,
            control: false,
            windows: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            recent_files: Vec::new(),
            #[cfg(target_os = "macos")]
            recent_cut: false,
            #[cfg(target_os = "macos")]
            recent_reads: 0,
            #[cfg(target_os = "macos")]
            recent_slow: None,
            #[cfg(target_os = "macos")]
            recent_again: false,
            previews: Default::default(),
            #[cfg(target_os = "macos")]
            checking_clicks: Default::default(),
            #[cfg(target_os = "macos")]
            checked_open: None,
            #[cfg(target_os = "macos")]
            documents_seen: Vec::new(),
            tile_shares_seen: prev::pdf::tile_budget::changes(),
            #[cfg(target_os = "macos")]
            start_generation: 0,
            #[cfg(target_os = "macos")]
            rows_seen: Vec::new(),
            #[cfg(target_os = "macos")]
            recheck_running: None,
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
            close_waits: 0,
            quitting: false,
            system_terminating: false,
            system_quit_ticket: 0,
            system_quit_check_queued: false,
            #[cfg(all(test, target_os = "macos"))]
            system_quit_replies: Vec::new(),
            #[cfg(target_os = "macos")]
            share_wait: None,
            storage_drafts: Default::default(),
            storage_errors: Default::default(),
            default_app: None,
            default_app_status: None,
            system_animations: true,
            keyboard_rtl: None,
            focused: None,
            agents: agents::Agents::default(),
            settings_tab: settings_view::SettingsTab::default(),
            model_form: assistant::ModelForm::default(),
            notices_seen: BTreeMap::new(),
        }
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
        let name = match (&self.omarchy, self.settings.system_accent) {
            (Some(palette), true) => format!("prev ({})", palette.name),
            _ => "Cove".to_owned(),
        };
        self.theme = ui::scheme::theme(name, seed, dark);
    }

    /// Opens a window per path; an empty list opens a start window.
    fn open_paths(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            #[cfg(target_os = "macos")]
            let refreshed = self.refresh_recent_files();
            #[cfg(not(target_os = "macos"))]
            let refreshed = Task::none();
            return Task::batch([
                refreshed,
                self.open_window(Content::Start(start::Start::default())),
            ]);
        }
        let start_windows: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, window)| matches!(window.content, Content::Start(_)))
            .map(|(id, _)| *id)
            .collect();
        let mut tasks = Vec::new();
        let mut images = Vec::new();
        for path in paths {
            let path = prev_store::paths::canonical(&path);
            if let Some(id) = self.window_showing(&path) {
                #[cfg(target_os = "macos")]
                if self.checked_open.take().is_some() {
                    self.warn_preview(id);
                }
                // Opened again, a file goes to the top of the recent ones,
                // as in Preview, and an image among others is shown.
                #[cfg(target_os = "macos")]
                prev::recents_macos::note(&path);
                tasks.push(tools::bring_forward(id));
                let index = self
                    .images_mut(id)
                    .and_then(|images| images.paths().position(|shown| shown == path));
                if let Some(index) = index {
                    tasks.push(self.with_images(id, |images| {
                        images.update(image_window::Message::Select(index))
                    }));
                }
                continue;
            }
            let kind = filetype::detect_path(&path);
            // Only files prev can show go among the recent ones.
            #[cfg(target_os = "macos")]
            if matches!(kind, Ok(Some(_))) {
                prev::recents_macos::note(&path);
            }
            match kind {
                Ok(Some(FileKind::Image(format))) => images.push((path, Source::Raster(format))),
                Ok(Some(FileKind::Svg)) => images.push((path, Source::Svg)),
                _ => tasks.push(self.open_document(path)),
            }
        }
        // Images opened together share one window, as in Preview.
        if !images.is_empty() {
            tasks.push(self.open_images(images));
        }
        tasks.extend(start_windows.into_iter().map(window::close));
        Task::batch(tasks)
    }

    fn open_images(&mut self, files: Vec<(PathBuf, Source)>) -> Task<Message> {
        let path = files[0].0.clone();
        let (images, loading) = ImageWindow::open(files);
        let (id, opened) = self.open_window_with_id(Content::Document(Document {
            path,
            kind: Ok(None),
            pdf: None,
            images: Some(Box::new(images)),
            markdown: None,
        }));
        Task::batch([
            opened,
            loading.map(move |message| Message::Image(id, message)),
        ])
    }

    fn markdown_mut(&mut self, id: window::Id) -> Option<&mut MarkdownWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.markdown.as_deref_mut(),
            _ => None,
        }
    }

    fn images_mut(&mut self, id: window::Id) -> Option<&mut ImageWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.images.as_deref_mut(),
            _ => None,
        }
    }

    fn with_images(
        &mut self,
        id: window::Id,
        run: impl FnOnce(&mut ImageWindow) -> Task<image_window::Message>,
    ) -> Task<Message> {
        match self.images_mut(id) {
            Some(images) => {
                let task = run(images).map(move |message| Message::Image(id, message));
                let started = images.take_drag_started();
                let closing = images.take_closing();
                if started {
                    self.drag_origin = Some(id);
                }
                if closing {
                    Task::batch([task, self.begin_close(id)])
                } else {
                    task
                }
            }
            None => Task::none(),
        }
    }

    /// How far window `id`'s file is from holding every edit it shows.
    fn save_state(&self, id: window::Id) -> SaveState {
        let Some(Content::Document(document)) = self.windows.get(&id).map(|w| &w.content) else {
            return SaveState::Saved;
        };
        if let Some(pdf) = &document.pdf {
            return pdf.save_state();
        }
        document
            .images
            .as_ref()
            .map_or(SaveState::Saved, |images| images.save_state())
    }

    /// Asks window `id` to write every edit it holds now.
    fn start_saving(&mut self, id: window::Id) -> Task<Message> {
        let pdf = self.with_pdf(id, PdfWindow::save_everything);
        let images = match self.images_mut(id) {
            Some(images) => images
                .flush()
                .map(move |message| Message::Image(id, message)),
            None => Task::none(),
        };
        Task::batch([pdf, images])
    }

    /// Closes window `id` once its edits are written; until then it
    /// stays, and if a write fails it stays open with the error shown.
    fn begin_close(&mut self, id: window::Id) -> Task<Message> {
        if !self.windows.contains_key(&id) {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if let Some(pdf) = self.pdf_mut(id) {
            pdf.cancel_customizing();
            pdf.cancel_name_popover_if_not_renaming();
        }
        let saving = self.start_saving(id);
        self.close_waits += 1;
        let wait = self.close_waits;
        self.closing.insert(id, wait);
        let limit = Task::perform(
            prev::image::editor::spawn(|| std::thread::sleep(CLOSE_WAIT)),
            move |_| Message::CloseWaitOver(id, wait),
        );
        Task::batch([saving, limit])
    }

    /// Closes the windows whose edits are now written, asks again of
    /// those with edits still owed, and keeps open those whose write
    /// failed. Once quitting and every window is written, prev ends.
    fn settle_closing(&mut self, confirm_system_quit: bool) -> Task<Message> {
        if confirm_system_quit {
            self.system_quit_check_queued = false;
        }
        if self.closing.is_empty() && !self.quit_in_progress() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        let ids: Vec<window::Id> = self.closing.keys().copied().collect();
        for id in ids {
            if !self.windows.contains_key(&id) {
                self.closing.remove(&id);
                continue;
            }
            match self.save_state(id) {
                SaveState::Saved => {
                    self.closing.remove(&id);
                    if !self.quit_in_progress() {
                        tasks.push(window::close(id));
                    }
                }
                SaveState::Owed => tasks.push(self.start_saving(id)),
                SaveState::Saving => {}
                SaveState::Failed => {
                    // The window shows why, and asks whether to close
                    // without the edits or export a copy; nothing closes
                    // on its own.
                    let was_quitting = self.quit_in_progress();
                    self.stop_closing(id);
                    self.ask_unsaved(id);
                    tasks.push(window::gain_focus(id));
                    if was_quitting {
                        return Task::batch(tasks);
                    }
                }
            }
        }
        if self.quit_in_progress() && self.closing.is_empty() {
            // A window that finished early could have taken another edit
            // while Quit was still waiting for a different window.
            let mut still_saving = Vec::new();
            let ids: Vec<_> = self.windows.keys().copied().collect();
            for id in ids {
                if self
                    .images_mut(id)
                    .is_some_and(|images| !images.request_close())
                {
                    self.cancel_quit();
                    tasks.push(window::gain_focus(id));
                    return Task::batch(tasks);
                }
                match self.save_state(id) {
                    SaveState::Saved => {}
                    SaveState::Owed | SaveState::Saving => still_saving.push(id),
                    SaveState::Failed => {
                        self.cancel_quit();
                        self.ask_unsaved(id);
                        tasks.push(window::gain_focus(id));
                        return Task::batch(tasks);
                    }
                }
            }
            if !still_saving.is_empty() {
                tasks.extend(still_saving.into_iter().map(|id| self.begin_close(id)));
            } else if self.system_terminating {
                if self.pending_saves == 0 {
                    if confirm_system_quit {
                        prev::drag::clean_up();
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
            } else {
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
        let Some(id) = self.focused.filter(|id| self.windows.contains_key(id)) else {
            prev::share_macos::drop_pending();
            return Task::none();
        };
        let saving = self.start_saving(id);
        self.close_waits += 1;
        let wait = self.close_waits;
        self.share_wait = Some(ShareWait {
            window: id,
            ticket: wait,
            checking_disk: false,
        });
        let limit = Task::perform(
            prev::image::editor::spawn(|| std::thread::sleep(CLOSE_WAIT)),
            move |_| Message::ShareWaitOver(wait),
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
        let id = wait.window;
        let ticket = wait.ticket;
        let checking_disk = wait.checking_disk;
        if !self.windows.contains_key(&id) {
            self.share_wait = None;
            prev::share_macos::drop_pending();
            return Task::none();
        }
        match self.save_state(id) {
            SaveState::Saved => {
                if checking_disk {
                    return Task::none();
                }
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
                        move |matches| Message::ShareDiskChecked(ticket, edits, matches),
                    );
                }
                self.share_wait = None;
                prev::share_macos::share_pending();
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

    /// Window `id` asks whether to close without the edits it could not
    /// write.
    fn ask_unsaved(&mut self, id: window::Id) {
        let Some(Content::Document(document)) =
            self.windows.get_mut(&id).map(|window| &mut window.content)
        else {
            return;
        };
        if let Some(pdf) = document.pdf.as_mut() {
            pdf.ask_unsaved();
        }
        if let Some(images) = document.images.as_mut() {
            images.ask_unsaved();
        }
    }

    /// Window `id` stays open: it stops waiting to close, and a quit
    /// under way stops, leaving every window open.
    fn stop_closing(&mut self, id: window::Id) {
        self.closing.remove(&id);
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
            prev::image::editor::spawn(|| std::thread::sleep(CLOSE_WAIT)),
            move |_| Message::SystemQuitWaitOver(ticket),
        );
        Task::batch([saving, limit])
    }

    fn close_wait_over(&mut self, id: window::Id) -> Task<Message> {
        self.stop_closing(id);
        if let Some(window) = self.windows.get_mut(&id) {
            window.notice = Some(prev::fl!("app-still-saving"));
        }
        window::gain_focus(id)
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
        let ids: Vec<window::Id> = self.windows.keys().copied().collect();
        let asking: Vec<window::Id> = ids
            .iter()
            .copied()
            .filter(|id| {
                self.images_mut(*id)
                    .is_some_and(|images| !images.request_close())
            })
            .collect();
        if let Some(first) = asking.first() {
            if self.system_terminating {
                self.cancel_quit();
            }
            return window::gain_focus(*first);
        }
        self.quitting = !self.system_terminating;
        Task::batch(
            ids.into_iter()
                .map(|id| self.begin_close(id))
                .collect::<Vec<_>>(),
        )
    }

    fn open_document(&mut self, path: PathBuf) -> Task<Message> {
        let path = prev_store::paths::canonical(&path);
        if let Some(id) = self.window_showing(&path) {
            #[cfg(target_os = "macos")]
            if self.checked_open.take().is_some() {
                self.warn_preview(id);
            }
            return window::gain_focus(id);
        }
        let kind = filetype::detect_path(&path).map_err(|error| error.to_string());
        if matches!(kind, Ok(Some(FileKind::Pdf))) {
            let (pdf, opening) = PdfWindow::open(path.clone());
            #[cfg(target_os = "macos")]
            let pdf = {
                let mut pdf = pdf;
                pdf.set_reading_bar_layout(pdf_window::ReadingBarLayout::from_settings(
                    self.settings.reading_bar.as_ref(),
                ));
                pdf
            };
            let (id, opened) = self.open_window_with_id(Content::Document(Document {
                path,
                kind,
                pdf: Some(Box::new(pdf)),
                images: None,
                markdown: None,
            }));
            return Task::batch([
                opened,
                opening.map(move |message| Message::Pdf(id, message)),
            ]);
        }
        if matches!(kind, Ok(Some(FileKind::Markdown))) {
            let (document, loading) = MarkdownWindow::open(path.clone());
            let (id, opened) = self.open_window_with_id(Content::Document(Document {
                path,
                kind,
                pdf: None,
                images: None,
                markdown: Some(Box::new(document)),
            }));
            return Task::batch([
                opened,
                loading.map(move |message| Message::Markdown(id, message)),
            ]);
        }
        self.open_window(Content::Document(Document {
            path,
            kind,
            pdf: None,
            images: None,
            markdown: None,
        }))
    }

    fn pdf_mut(&mut self, id: window::Id) -> Option<&mut PdfWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.pdf.as_deref_mut(),
            _ => None,
        }
    }

    /// Runs a PDF window update and applies the window changes it asks for.
    fn with_pdf(
        &mut self,
        id: window::Id,
        run: impl FnOnce(&mut PdfWindow) -> Task<pdf_window::Message>,
    ) -> Task<Message> {
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        let task = run(pdf).map(move |message| Message::Pdf(id, message));
        let started = pdf.take_drag_started();
        let effects = pdf.take_effects();
        if started {
            self.drag_origin = Some(id);
        }
        let effect_tasks: Vec<Task<Message>> = effects
            .into_iter()
            .map(|effect| match effect {
                Effect::EnterFullscreen => self.set_fullscreen(id, Some(true)),
                Effect::LeaveFullscreen => self.set_fullscreen(id, Some(false)),
                Effect::Quit if !self.system_terminating => quit(),
                Effect::Quit => Task::none(),
                Effect::Open(paths) => self.open_paths_if_any(paths),
                Effect::ToSidebar(_) => Task::none(),
            })
            .collect();
        Task::batch(std::iter::once(task).chain(effect_tasks))
    }

    fn window_showing(&self, path: &Path) -> Option<window::Id> {
        showing(&self.windows, path)
    }

    /// The state of the start window `id`, if it is one.
    fn start_mut(&mut self, id: window::Id) -> Option<&mut start::Start> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Start(start) => Some(start),
            Content::Document(_) => None,
        }
    }

    /// Reads the recent files again: as many as the compact view needs, or
    /// all of them while a start window shows its full list.
    #[cfg(target_os = "macos")]
    fn refresh_recent_files(&mut self) -> Task<Message> {
        // One slow look at the disk at a time: a drive that does not answer
        // holds a thread, and more looks would hold more. This one is
        // made once that one ends.
        if self.recent_slow.is_some() {
            self.recent_again = true;
            return Task::none();
        }
        let wanted = if self.full_list_shown() {
            prev::recents_macos::KEPT
        } else {
            start::COMPACT_ROWS + 1
        };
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
                let _ = found.send(prev::recents_macos::start_paths(paths.into_iter(), wanted));
            });
        if spawned.is_err() {
            return Task::none();
        }
        self.recent_slow = Some(wanted);
        Task::perform(arrived, move |found| {
            Message::RecentFilesRead(read, found.ok())
        })
    }

    /// Lists `files` in the start windows, starts the previews of the rows
    /// shown, and fits the windows' smallest size to the new count.
    #[cfg(target_os = "macos")]
    fn set_recent_files(
        &mut self,
        files: Vec<(PathBuf, std::fs::Metadata)>,
        cut: bool,
    ) -> Task<Message> {
        let before = self.recent_files.len();
        let on = self.previews_on();
        self.recent_files = files
            .into_iter()
            .map(|(path, metadata)| start::RecentFile {
                preview: on
                    .then(|| start::preview::Key::of(&path, &metadata))
                    .flatten(),
                path,
            })
            .collect();
        if on {
            self.previews.retain_tiles(&self.recent_files);
        }
        self.recent_cut = cut;
        self.start_generation += 1;
        Task::batch([self.make_previews(), self.fit_start_min_sizes(before)])
    }

    /// Whether a start window shows its full list.
    #[cfg(target_os = "macos")]
    fn full_list_shown(&self) -> bool {
        self.windows
            .values()
            .any(|window| matches!(&window.content, Content::Start(start) if start.all))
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
        for window in self.windows.values_mut() {
            if let Content::Start(start) = &mut window.content {
                start.viewport = 0.0;
            }
        }
        if let Some(cancel) = &self.recheck_running {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        for file in &mut self.recent_files {
            file.preview = None;
        }
        self.start_generation += 1;
        Task::none()
    }

    /// Whether any window is a start window.
    fn start_shown(&self) -> bool {
        self.windows
            .values()
            .any(|window| matches!(window.content, Content::Start(_)))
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
            .filter_map(|(id, window)| match &window.content {
                Content::Start(start) => Some(start::rows_of(
                    *id,
                    start,
                    window.size.height - window.title_bar,
                    self.recent_files.len(),
                )),
                Content::Document(_) => None,
            })
            .collect()
    }

    /// The start windows, in window order.
    #[cfg(target_os = "macos")]
    fn start_windows(&self) -> Vec<window::Id> {
        self.windows
            .iter()
            .filter(|(_, window)| matches!(window.content, Content::Start(_)))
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
                .filter(|(_, window)| matches!(window.content, Content::Start(_)))
                .map(|(id, _)| window::set_min_size(*id, min_size)),
        )
    }

    fn open_window(&mut self, content: Content) -> Task<Message> {
        self.open_window_with_id(content).1
    }

    fn open_window_with_id(&mut self, content: Content) -> (window::Id, Task<Message>) {
        let (size, min_size) = window_sizes(&content, self.recent().len());
        let platform = platform_settings();
        #[cfg(target_os = "macos")]
        let platform = PlatformSpecific {
            title_hidden: matches!(&content, Content::Document(Document { pdf: Some(_), .. })),
            ..platform
        };
        let (id, opened) = window::open(window::Settings {
            size,
            min_size,
            platform_specific: platform,
            // Windows with markup that would be lost ask first.
            exit_on_close_request: false,
            icon: window_icon(),
            ..window::Settings::default()
        });
        self.windows.insert(id, Window::new(content, size));
        let opened = opened.map(Message::WindowOpened);
        #[cfg(target_os = "macos")]
        let opened = if let Some(proof) = self.checked_open.take() {
            Task::batch([opened, self.bind_preview_open(id, proof)])
        } else {
            opened
        };
        (id, opened)
    }

    #[cfg(target_os = "macos")]
    fn sync_title_bar(&self, id: window::Id, measure: bool) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let align = window.pdf_chrome() && !window.fullscreen;
        if !measure && !align {
            return Task::none();
        }
        with_live_title_bar(id, move |handle| {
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
            .find_map(|(&id, window)| match &window.content {
                Content::Document(Document { pdf: Some(pdf), .. }) if pdf.is_customizing() => {
                    Some(id)
                }
                _ => None,
            })
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        #[cfg(target_os = "macos")]
        let customizing = self.customizing_window();
        #[cfg(target_os = "macos")]
        let check = self.observe_preview_open(&message);
        let confirm_system_quit = matches!(
            &message, Message::SystemQuitReady(ticket)
                if self.system_terminating && *ticket == self.system_quit_ticket
        );
        let task = self.update_inner(message);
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
        let task = Task::batch([task, self.settle_closing(confirm_system_quit)]);
        #[cfg(target_os = "macos")]
        let task = Task::batch([task, self.settle_renames()]);
        #[cfg(target_os = "macos")]
        let task = if let Some(check) = check {
            Task::batch([task, check])
        } else {
            task
        };
        self.one_side_panel();
        // A PDF window opened or closed: the others, idle ones too, keep
        // to their new share of tile memory at once.
        let shares = prev::pdf::tile_budget::changes();
        if shares != self.tile_shares_seen {
            self.tile_shares_seen = shares;
            for window in self.windows.values_mut() {
                if let Content::Document(document) = &mut window.content {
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
        if !self.start_shown() {
            self.previews.clear_tiles();
            if let Some(cancel) = &self.recheck_running {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let _ = self.previews.want(std::iter::empty());
        }
        #[cfg(target_os = "macos")]
        prev::share_macos::set_document(self.focused.and_then(|id| {
            let window = self.windows.get(&id)?;
            let Content::Document(document) = &window.content else {
                return None;
            };
            let status = match (&document.pdf, &document.images) {
                (Some(pdf), _) => pdf.share_status(),
                (_, Some(images)) => images.share_status(),
                _ => Default::default(),
            };
            Some((
                window.surface?,
                window.content.share_path(window.settings_open)?,
                status,
            ))
        }));
        #[cfg(target_os = "macos")]
        for window in self.windows.values() {
            if let Some(surface) = window.surface {
                let blocked = matches!(
                    &window.content,
                    Content::Document(Document { pdf: Some(pdf), .. }) if pdf.rename_in_progress()
                );
                prev::dnd::set_surface_blocked(surface, blocked);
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
        for window in self.windows.values_mut() {
            let Content::Document(document) = &mut window.content else {
                continue;
            };
            let Some(panel) = window.assistant.as_mut().filter(|panel| panel.open) else {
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

    /// Every window's notices, as they show now.
    fn notices(&self) -> BTreeMap<window::Id, Vec<String>> {
        self.windows
            .iter()
            .map(|(id, window)| {
                let mut notices: Vec<String> = window.notice.iter().cloned().collect();
                if let Content::Document(document) = &window.content {
                    notices.extend(
                        document
                            .pdf
                            .as_ref()
                            .and_then(|pdf| pdf.notice())
                            .map(str::to_owned),
                    );
                    notices.extend(
                        document
                            .markdown
                            .as_ref()
                            .and_then(|markdown| markdown.notice())
                            .map(str::to_owned),
                    );
                    if let Some(images) = &document.images {
                        notices.extend(images.notices().into_iter().map(str::to_owned));
                    }
                }
                (*id, notices)
            })
            .collect()
    }

    /// Notices that have just appeared go away after NOTICE_TIME, unless
    /// they have been replaced or dismissed by then.
    fn time_notices(&mut self) -> Task<Message> {
        let now = self.notices();
        let mut timers = Vec::new();
        for (id, notices) in &now {
            let seen = self.notices_seen.get(id);
            for notice in notices {
                if seen.is_some_and(|seen| seen.contains(notice)) {
                    continue;
                }
                let (id, notice) = (*id, notice.clone());
                timers.push(Task::perform(
                    prev::image::editor::spawn(|| std::thread::sleep(NOTICE_TIME)),
                    move |_| Message::NoticeExpired(id, notice.clone()),
                ));
            }
        }
        self.notices_seen = now;
        Task::batch(timers)
    }

    /// Clears `notice` from window `id`, wherever it still shows.
    fn expire_notice(&mut self, id: window::Id, notice: &str) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        if window.notice.as_deref() == Some(notice) {
            window.notice = None;
        }
        if let Content::Document(document) = &mut window.content {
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
        match message {
            Message::NoticeExpired(id, notice) => {
                self.expire_notice(id, &notice);
                Task::none()
            }
            Message::StartAll(id, all) => {
                let Some(start) = self.start_mut(id) else {
                    return Task::none();
                };
                let shown = start.show_all(all);
                // The full list reads the rest of the recent files and
                // looks up their icons.
                #[cfg(target_os = "macos")]
                if all {
                    let refreshed = if self.recent_cut {
                        self.refresh_recent_files()
                    } else {
                        self.make_previews()
                    };
                    return Task::batch([shown, refreshed]);
                }
                // Back: only the compact view's rows are shown.
                #[cfg(target_os = "macos")]
                let shown = Task::batch([shown, self.make_previews()]);
                shown
            }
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
                if self.previews_on()
                    && let Some(start) = self.start_mut(id)
                    && start.all
                {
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
            #[cfg(target_os = "macos")]
            Message::StartOpenShown(key, hash) => self.check_click(key, hash),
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
                    .windows
                    .get(&id)
                    .and_then(|w| w.preview_open.as_ref())
                    .is_some_and(|o| o.waiting_load)
                {
                    self.warn_preview(id)
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::DismissPreviewNotice(id) => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.preview_notice = None
                }
                Task::none()
            }
            #[cfg(not(target_os = "macos"))]
            Message::StartRecheck | Message::StartRechecked(..) | Message::StartOpenShown(..) => {
                Task::none()
            }
            Message::StartQuery(id, query) => {
                if let Some(start) = self.start_mut(id) {
                    start.query = query;
                }
                // Only the rows the search finds are shown.
                #[cfg(target_os = "macos")]
                let wanted = self.make_previews();
                #[cfg(not(target_os = "macos"))]
                let wanted = Task::none();
                wanted
            }
            Message::StartOpenFirst(id, query, path, shown) => {
                let Some(Window {
                    content: Content::Start(start),
                    ..
                }) = self.windows.get(&id)
                else {
                    return Task::none();
                };
                if !start::still_first(self.recent(), start, &query, &path) {
                    return Task::none();
                }
                // A file shown with its preview opens only if it is still
                // the file the preview was made from.
                match shown {
                    Some((key, hash)) if key.path == path => {
                        self.update_inner(Message::StartOpenShown(key, hash))
                    }
                    Some(_) => Task::none(),
                    None => self.open_paths(vec![path]),
                }
            }
            Message::EscapeCaptured(id) => {
                if self
                    .pdf_mut(id)
                    .is_some_and(PdfWindow::cancel_bookmark_rename)
                {
                    return Task::none();
                }
                #[cfg(target_os = "macos")]
                if let Some(viewer) = self.pdf_mut(id).and_then(|pdf| pdf.viewer()) {
                    viewer.release_hand();
                }
                // Only the list's own search: Settings and the assistant
                // have fields of their own over or beside it.
                let over = self.windows.get(&id).is_some_and(|window| {
                    window.settings_open
                        || window.assistant.as_ref().is_some_and(|panel| panel.open)
                });
                match self.start_mut(id) {
                    Some(start) if start.all && !over => {
                        let back = start.show_all(false);
                        // Only the compact view's rows are shown.
                        #[cfg(target_os = "macos")]
                        let back = Task::batch([back, self.make_previews()]);
                        back
                    }
                    _ => Task::none(),
                }
            }
            #[cfg(target_os = "macos")]
            Message::External(External::SystemQuitRequested) => self.system_quit_requested(),
            Message::External(External::OpenPaths(paths)) => self.open_paths(paths),
            #[cfg(target_os = "macos")]
            Message::RecentFilesRead(read, found) => {
                let wanted = self.recent_slow.take();
                let again = std::mem::take(&mut self.recent_again);
                // A read for the compact view, once the full list shows,
                // would cut it short: read again for the full list instead.
                let short = wanted.is_some_and(|wanted| wanted < prev::recents_macos::KEPT)
                    && self.full_list_shown();
                let listed = match found {
                    Some((files, cut)) if read == self.recent_reads && !short => {
                        self.set_recent_files(files, cut)
                    }
                    _ => Task::none(),
                };
                let more = if again || short {
                    self.refresh_recent_files()
                } else {
                    Task::none()
                };
                Task::batch([listed, more])
            }
            #[cfg(target_os = "macos")]
            Message::External(External::RecentsCleared) => {
                // A read still on its way is of the list before.
                self.recent_reads += 1;
                for window in self.windows.values_mut() {
                    if let Content::Start(start) = &mut window.content {
                        *start = start::Start::default();
                    }
                }
                self.set_recent_files(Vec::new(), false)
            }
            Message::External(External::Control(call)) => self.control(call),
            #[cfg(target_os = "macos")]
            Message::External(External::SaveForShare) => self.save_for_share(),
            Message::External(External::Assistant(id, heard)) => self.panel_heard(id, heard),
            #[cfg(target_os = "macos")]
            Message::External(External::Menu(action)) => {
                let target = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .or_else(|| self.windows.keys().next().copied());
                match (target, action) {
                    (Some(id), action) => self.shortcut(id, action),
                    (None, Action::Quit) => self.quit_when_saved(),
                    (None, Action::Open) => {
                        Task::perform(dialog::open_files(), Message::OpenChosen)
                    }
                    (None, _) => Task::none(),
                }
            }
            #[cfg(target_os = "macos")]
            Message::WindowUnfocused(id) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.cancel_customizing();
                    if let Some(viewer) = pdf.viewer() {
                        viewer.interrupt_hand_drag();
                    }
                }
                Task::none()
            }
            Message::WindowFocused(id) => {
                #[cfg(target_os = "macos")]
                if let Some(previous) = self.focused.filter(|old| *old != id)
                    && let Some(pdf) = self.pdf_mut(previous)
                {
                    pdf.cancel_customizing();
                    if let Some(viewer) = pdf.viewer() {
                        viewer.interrupt_hand_drag();
                    }
                }
                self.focused = Some(id);
                #[cfg(target_os = "macos")]
                let chrome = self.sync_title_bar(id, false);
                #[cfg(target_os = "macos")]
                let refreshed = if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| matches!(window.content, Content::Start(_)))
                {
                    self.refresh_recent_files()
                } else {
                    Task::none()
                };
                #[cfg(target_os = "macos")]
                let refreshed = Task::batch([refreshed, chrome]);
                #[cfg(not(target_os = "macos"))]
                let refreshed = Task::none();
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
            Message::WindowOpened(id) => Task::batch([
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
            ]),
            Message::MonitorSize(id, Some(monitor)) => {
                // Room for the taskbar and window borders.
                let room = Size::new(monitor.width * 0.9, monitor.height * 0.85);
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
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
                // Sliding bars and sheets step by whole pixels of it.
                ui::motion::set_scale_factor(scale);
                Task::batch([
                    #[cfg(target_os = "macos")]
                    self.sync_title_bar(id, false),
                    self.with_pdf(id, |pdf| pdf.set_device_scale(scale)),
                    self.with_images(id, |images| images.set_device_scale(scale)),
                ])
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
                self.perform(id, Action::Settings)
            }
            Message::Pdf(id, pdf_window::Message::Open)
            | Message::Image(id, image_window::Message::Open)
            | Message::Markdown(id, markdown::Message::Open) => self.perform(id, Action::Open),
            Message::Pdf(id, pdf_window::Message::ToggleFullscreen)
            | Message::Image(id, image_window::Message::ToggleFullscreen)
            | Message::Markdown(id, markdown::Message::ToggleFullscreen) => {
                self.set_fullscreen(id, None)
            }
            Message::Pdf(id, pdf_window::Message::CloseWindow)
            | Message::Image(id, image_window::Message::CloseWindow)
            | Message::Markdown(id, markdown::Message::CloseWindow) => {
                self.update(Message::CloseRequested(id))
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
            Message::Nothing => Task::none(),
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
            Message::Pdf(id, pdf_window::Message::ReadingBarPressed) => {
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|w| w.pdf_chrome() && !w.fullscreen)
                    && self.pdf_mut(id).is_some_and(|pdf| !pdf.is_customizing())
                {
                    with_live_title_bar(id, |handle| {
                        prev::title_bar_macos::reading_bar_pressed(handle);
                        Message::Nothing
                    })
                } else {
                    Task::none()
                }
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::Customize(pdf_window::Customize::Open)) => {
                for (other, window) in &mut self.windows {
                    if *other != id
                        && let Content::Document(document) = &mut window.content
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
            Message::Pdf(_, pdf_window::Message::ReadingBarChanged(layout)) => {
                self.settings.reading_bar = layout.to_settings();
                self.save_settings();
                for window in self.windows.values_mut() {
                    if let Content::Document(document) = &mut window.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.set_reading_bar_layout(layout.clone());
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::OpenReadingAssistant)
            | Message::Markdown(id, markdown::Message::OpenReadingAssistant)
            | Message::Image(id, image_window::Message::OpenReadingAssistant) => {
                if let Some(window) = self.windows.get_mut(&id)
                    && let Content::Document(document) = &mut window.content
                    && let Some(pdf) = &mut document.pdf
                {
                    pdf.dismiss_overflow();
                }
                if self.settings.uses_assistant_panel() {
                    self.toggle_assistant(id)
                } else {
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
                        .iter()
                        .filter_map(|(&id, window)| {
                            window
                                .assistant
                                .as_ref()
                                .is_some_and(|p| p.open)
                                .then_some(id)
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
                    && let Some(window) = self.windows.get_mut(&id)
                {
                    window.notice = Some(prev::fl!("reading-launch-error", error = error));
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::ShowShareMenu) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    if let Content::Document(document) = &mut window.content
                        && let Some(pdf) = &mut document.pdf
                    {
                        pdf.dismiss_overflow();
                    }
                    if let Some(surface) = window.surface {
                        prev::menu_macos::present_share_menu(surface);
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::ContextMenu { x, y }) => {
                let Some(surface) = self.windows.get(&id).and_then(|w| w.surface) else {
                    return Task::none();
                };
                self.with_pdf(id, |pdf| pdf.context_menu(surface, x, y))
            }
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::RenameSubmitted) => self.submit_rename(id),
            #[cfg(target_os = "macos")]
            Message::Pdf(id, pdf_window::Message::Renamed(result)) => {
                self.finish_rename(id, result)
            }
            Message::Pdf(id, message) => {
                if self.system_terminating
                    && matches!(
                        message,
                        pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Cancel)
                    )
                {
                    self.stop_closing(id);
                }
                self.with_pdf(id, |pdf| pdf.update(message))
            }
            Message::Image(id, message) => {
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
                self.with_images(id, |images| images.update(message))
            }
            Message::Markdown(id, message) => {
                let Some(document) = self.markdown_mut(id) else {
                    return Task::none();
                };
                let task = document
                    .update(message)
                    .map(move |message| Message::Markdown(id, message));
                let paths: Vec<PathBuf> = document
                    .take_effects()
                    .into_iter()
                    .map(|markdown::Effect::OpenPath(path)| path)
                    .collect();
                Task::batch([task, self.open_paths_if_any(paths)])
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
                let ids: Vec<window::Id> = self.windows.keys().copied().collect();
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
                self.closing.remove(&id);
                self.window_gone(id);
                let removed = self.windows.remove(&id);
                #[cfg(target_os = "macos")]
                if let Some(surface) = removed.as_ref().and_then(|window| window.surface) {
                    prev::dnd::set_surface_blocked(surface, false);
                }
                let flush = removed.and_then(|window| match window.content {
                    Content::Document(Document {
                        pdf: Some(mut pdf), ..
                    }) => pdf.flush(),
                    _ => None,
                });
                if let Some(flush) = flush {
                    // Finish writing edits before the last window's exit.
                    self.pending_saves += 1;
                    return flush.map(|_| Message::FinalSaveDone);
                }
                self.exit_if_done()
            }
            #[cfg(target_os = "macos")]
            Message::TitleBarMeasured(id, height) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.title_bar = height;
                }
                Task::none()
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
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| size.width < window.size.width)
                    && let Some(pdf) = self.pdf_mut(id)
                {
                    pdf.cancel_customizing();
                }
                if let Some(window) = self.windows.get_mut(&id) {
                    window.size = size;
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
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.thumbnail_drag_moved_in_window(point.x);
                }
                if let Some(images) = self.images_mut(id) {
                    images.pointer_at(point);
                }
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let size = window.size;
                let outside =
                    point.x < 0.0 || point.y < 0.0 || point.x > size.width || point.y > size.height;
                if !outside {
                    return Task::none();
                }
                self.with_pdf(id, |pdf| pdf.drag_pages_out())
            }
            Message::FileDropped(id, path) => {
                // No drop position comes with it; take the window's middle.
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let (x, y) = (window.size.width / 2.0, window.size.height / 2.0);
                let dropped = prev::drag::Dropped::Files(vec![path]);
                self.drop_in(id, x, y, prev::drag::Action::Copy, dropped, self.control)
            }
            Message::DropDecoded(id, x, y, action, dropped, to_panel) => {
                self.drop_in(id, x, y, action, dropped, to_panel)
            }
            Message::CloseRequested(id) => {
                if self
                    .images_mut(id)
                    .is_some_and(|images| !images.request_close())
                {
                    if self.system_terminating {
                        self.stop_closing(id);
                        return window::gain_focus(id);
                    }
                    return Task::none();
                }
                self.begin_close(id)
            }
            Message::FinalSaveDone => {
                self.pending_saves = self.pending_saves.saturating_sub(1);
                self.exit_if_done()
            }
            #[cfg(target_os = "macos")]
            Message::ShareWaitOver(ticket) => {
                if let Some(wait) = &self.share_wait
                    && wait.ticket == ticket
                {
                    let id = wait.window;
                    self.share_wait = None;
                    prev::share_macos::drop_pending();
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.notice = Some(prev::fl!("app-share-still-saving"));
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ShareDiskChecked(ticket, edits, matches) => {
                if let Some(wait) = &mut self.share_wait
                    && wait.ticket == ticket
                {
                    let id = wait.window;
                    wait.checking_disk = false;
                    if self.save_state(id) == SaveState::Saved
                        && self.pdf_mut(id).is_some_and(|pdf| pdf.edits() == edits)
                    {
                        self.share_wait = None;
                        if matches {
                            prev::share_macos::share_pending();
                        } else {
                            prev::share_macos::drop_pending();
                        }
                    }
                }
                Task::none()
            }
            Message::CloseWaitOver(id, wait) => {
                if self.closing.get(&id) == Some(&wait) {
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
            Message::Key(_, Key::Named(keyboard::key::Named::Tab), modifiers)
                if !modifiers.command() && !modifiers.alt() =>
            {
                if modifiers.shift() {
                    iced::widget::operation::focus_previous()
                } else {
                    iced::widget::operation::focus_next()
                }
            }
            Message::Key(id, key, modifiers) => self.document_key(id, key, modifiers),
            Message::Modifiers(id, modifiers) => {
                // Shift, or Command on macOS, moves dropped pages instead of
                // copying them; Ctrl puts drops in the sidebar.
                self.control = modifiers.control();
                prev::dnd::set_prefer_move(
                    modifiers.shift() || (cfg!(target_os = "macos") && modifiers.logo()),
                );
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_modifiers(modifiers);
                }
                if let Some(images) = self.images_mut(id) {
                    images.set_modifiers(modifiers);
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
                Task::none()
            }
            Message::Pointer(id, inside) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_pointer_inside(inside);
                }
                if let Some(images) = self.images_mut(id) {
                    images.set_pointer_inside(inside);
                }
                if let Some(document) = self.markdown_mut(id) {
                    document.set_pointer_inside(inside);
                }
                Task::none()
            }
            Message::AutoHideToolbarToggled(enabled) => {
                self.settings.auto_hide_toolbar = enabled;
                ui::component::set_floating_bars(enabled);
                self.save_settings();
                Task::none()
            }
            Message::MouseReleased(id) => {
                // A release may belong to a different window or be captured above the canvas.
                #[cfg(target_os = "macos")]
                for window in self.windows.values() {
                    if let Content::Document(doc) = &window.content
                        && let Some(viewer) = doc.pdf.as_ref().and_then(|pdf| pdf.viewer())
                    {
                        viewer.interrupt_hand_drag();
                    }
                }
                match self.pdf_mut(id) {
                    Some(pdf) if pdf.wants_release() => self.with_pdf(id, |pdf| {
                        pdf.update(pdf_window::Message::ThumbnailsReleased)
                    }),
                    _ => Task::none(),
                }
            }
            Message::Perform(id, action) => self.perform(id, action),
            Message::DialogFinished(id, result) => match result {
                Ok(paths) => self.open_paths_if_any(paths),
                Err(error) => {
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.notice = Some(prev::fl!("app-file-dialog-failed", error = error));
                    }
                    Task::none()
                }
            },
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
                if let Some(window) = self.windows.get_mut(&id) {
                    window.notice = None;
                }
                Task::none()
            }
            Message::AccentPicked(hex) => {
                self.settings.accent_color = Some(hex);
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::SystemAccentToggled(enabled) => {
                self.settings.system_accent = enabled;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::ModelSettings(message) => self.model_settings(message),
            Message::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.assistant_tab_shown()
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
    fn submit_rename(&mut self, id: window::Id) -> Task<Message> {
        let closing = self.closing.contains_key(&id) || self.quitting;
        let share_waiting = self
            .share_wait
            .as_ref()
            .is_some_and(|waiting| waiting.window == id);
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
        if self
            .window_showing(&new_path)
            .is_some_and(|other| other != id)
        {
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
        let waiting: Vec<(window::Id, PathBuf)> = self
            .windows
            .iter()
            .filter_map(|(&id, window)| match &window.content {
                Content::Document(Document { pdf: Some(pdf), .. }) => {
                    pdf.waiting_rename_target().map(|target| (id, target))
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
                .is_some_and(|waiting| waiting.window == id)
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
                if self
                    .window_showing(&target)
                    .is_some_and(|other| other != id)
                {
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
        id: window::Id,
        result: Result<prev_pdf::worker::RenameMove, prev_pdf::engine::Error>,
    ) -> Task<Message> {
        use prev_pdf::engine::Error as PdfError;
        use prev_pdf::worker::RenameMove;

        match result {
            Ok(RenameMove::Moved {
                path: new_path,
                identity,
            }) => {
                let Some(window) = self.windows.get_mut(&id) else {
                    return Task::none();
                };
                let Content::Document(document) = &mut window.content else {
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
                if !notices.is_empty() {
                    pdf.set_notice(notices.join(" "));
                }

                let save_owed = pdf
                    .write_owed_for_rename()
                    .map(move |message| Message::Pdf(id, message));

                // Clear stale Start-window caches for old_path and note new_path
                // in macOS recent files.
                window.preview_open = None;
                prev::recents_macos::note(&new_path);
                self.previews.forget(&old_path);
                self.checking_clicks.remove(&old_path);
                self.recent_files.retain(|entry| entry.path != old_path);
                let refresh = if self.start_shown() {
                    self.refresh_recent_files()
                } else {
                    Task::none()
                };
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
        if !self.system_terminating && self.windows.is_empty() && self.pending_saves == 0 {
            prev::drag::clean_up();
            quit()
        } else {
            Task::none()
        }
    }

    fn handle_drag(&mut self, event: DragEvent) -> Task<Message> {
        // The window that started a drag learns how it ended.
        if let DragEvent::SourceEnded { action } = event {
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
        let Some((&id, window)) = self
            .windows
            .iter_mut()
            .find(|(_, window)| window.surface == Some(surface))
        else {
            return Task::none();
        };
        let pdf = match &mut window.content {
            Content::Document(Document { pdf: Some(pdf), .. }) => Some(pdf),
            _ => None,
        };
        let renaming = pdf.as_ref().is_some_and(|pdf| pdf.rename_in_progress());
        match event {
            DragEvent::Entered { accepted, x, y, .. } => {
                let accepted = accepted && !renaming;
                window.drag_hover = accepted;
                if let Some(pdf) = pdf {
                    pdf.drag_over(accepted.then_some((x as f32, y as f32)));
                }
            }
            DragEvent::Left { .. } => {
                window.drag_hover = false;
                if let Some(pdf) = pdf {
                    pdf.drag_over(None);
                }
            }
            DragEvent::Moved { x, y, .. } => {
                if renaming {
                    window.drag_hover = false;
                    if let Some(pdf) = pdf {
                        pdf.drag_over(None);
                    }
                } else if let Some(pdf) = pdf
                    && window.drag_hover
                {
                    pdf.drag_over(Some((x as f32, y as f32)));
                }
            }
            DragEvent::Dropped {
                x,
                y,
                mime,
                data,
                action,
                ..
            } => {
                window.drag_hover = false;
                if renaming {
                    if action == prev::drag::Action::Move
                        && let Some(origin) = self.drag_origin
                        && let Some(src) = self.pdf_mut(origin)
                    {
                        src.cancel_outgoing_move();
                    }
                    return Task::none();
                }
                let (x, y) = (x as f32, y as f32);
                let to_panel = self.control || prev::dnd::control_held();
                // Pictures joining an image window's images need files.
                let as_file = match &window.content {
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
                        Message::DropDecoded(
                            id,
                            x,
                            y,
                            action,
                            dropped.unwrap_or(prev::drag::Dropped::Nothing),
                            to_panel,
                        )
                    },
                );
            }
            DragEvent::SourceEnded { .. } => {}
        }
        Task::none()
    }

    /// Hands a drop to the window it landed on, opening files it leaves.
    fn drop_in(
        &mut self,
        id: window::Id,
        x: f32,
        y: f32,
        action: prev::drag::Action,
        dropped: prev::drag::Dropped,
        to_panel: bool,
    ) -> Task<Message> {
        let is_page_move =
            action == prev::drag::Action::Move && matches!(dropped, prev::drag::Dropped::Pages(_));
        let from_here = self.drag_origin == Some(id);
        let Some(window) = self.windows.get_mut(&id) else {
            if is_page_move
                && let Some(origin) = self.drag_origin
                && let Some(src) = self.pdf_mut(origin)
            {
                src.cancel_outgoing_move();
            }
            return Task::none();
        };
        let (task, files, accepted) = match &mut window.content {
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                let (task, files, accepted) = pdf.drop_in_checked(x, y, dropped, action, to_panel);
                (
                    task.map(move |message| Message::Pdf(id, message)),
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
                let (task, files) = images.drop_in(x, y, dropped, action, to_panel);
                (
                    task.map(move |message| Message::Image(id, message)),
                    files,
                    accepted,
                )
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
        let after = self.with_pdf(id, |_| Task::none());
        Task::batch([task, after, self.open_paths_if_any(files)])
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

    fn document_key(
        &mut self,
        id: window::Id,
        key: Key,
        modifiers: keyboard::Modifiers,
    ) -> Task<Message> {
        #[cfg(target_os = "macos")]
        if let Some(task) = self
            .pdf_mut(id)
            .and_then(|pdf| pdf.customize_key(&key, modifiers))
        {
            return task.map(move |message| Message::Pdf(id, message));
        }
        match shortcuts::lookup(&key, modifiers) {
            Some(action) => self.shortcut(id, action),
            None => {
                let handled = self.pdf_mut(id).and_then(|pdf| pdf.key(&key, modifiers));
                if let Some(task) = handled {
                    let task = task.map(move |message| Message::Pdf(id, message));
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
    fn shortcut(&mut self, id: window::Id, action: Action) -> Task<Message> {
        #[cfg(target_os = "macos")]
        if action == Action::Escape
            && !self
                .windows
                .get(&id)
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
            && let Some(viewer) = self.pdf_mut(id).and_then(|pdf| pdf.viewer())
        {
            viewer.release_hand();
        }
        #[cfg(target_os = "macos")]
        if action == Action::Escape
            && let Some(task) = self.answer_prompt(id, false)
        {
            return task;
        }
        if action == Action::Escape
            && self
                .windows
                .get(&id)
                .is_some_and(|window| window.settings_open)
        {
            return self.update(Message::CloseSettings(id));
        }
        if action == Action::Escape
            && let Some(start) = self.start_mut(id)
            && start.all
        {
            return start.show_all(false);
        }
        if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.shortcut(action)) {
            let task = task.map(move |message| Message::Pdf(id, message));
            return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
        }
        if let Some(task) = self
            .markdown_mut(id)
            .and_then(|document| document.shortcut(action))
        {
            return task.map(move |message| Message::Markdown(id, message));
        }
        match self
            .images_mut(id)
            .and_then(|images| images.shortcut(action))
        {
            Some(task) => task.map(move |message| Message::Image(id, message)),
            None => self.perform(id, action),
        }
    }

    fn perform(&mut self, id: window::Id, action: Action) -> Task<Message> {
        match action {
            Action::Open => Task::perform(dialog::open_files(), move |result| {
                Message::DialogFinished(id, result)
            }),
            Action::CloseWindow => self.update(Message::CloseRequested(id)),
            Action::Quit => self.quit_when_saved(),
            Action::Settings => {
                self.reset_storage_drafts();
                if let Some(window) = self.windows.get_mut(&id) {
                    window.settings_open = true;
                }
                Task::batch([refresh_default_app_status(), self.assistant_tab_shown()])
            }
            Action::ToggleFullscreen => self.set_fullscreen(id, None),
            Action::Escape => self.set_fullscreen(id, Some(false)),
            _ => Task::none(),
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

    fn save_settings(&mut self) {
        self.settings_error = match &self.settings_path {
            Some(path) => self
                .settings
                .save_to(path)
                .err()
                .map(|error| prev::fl!("settings-save-failed", error = error.to_string())),
            None => Some(prev::fl!("settings-no-location")),
        };
    }

    pub fn title(&self, id: window::Id) -> String {
        // This copy is built by hand, not packaged, and would otherwise
        // show "(dev)" after every name. Its owner does not want the mark.
        self.base_title(id)
    }

    fn base_title(&self, id: window::Id) -> String {
        match self.windows.get(&id).map(|window| &window.content) {
            Some(Content::Document(document)) => {
                let path = document.shown_path();
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            _ => "Cove".to_owned(),
        }
    }

    pub fn theme(&self, _id: window::Id) -> Option<Theme> {
        Some(self.theme.clone())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let benchmarking = self.windows.values().any(|window| {
            matches!(&window.content, Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_frames())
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
        Subscription::batch([
            frames,
            recheck,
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
        match &window.content {
            Content::Document(doc) => {
                let pdf = doc.pdf.as_deref();
                prev_frame_timing::pacing_document(id, pdf.is_some() || doc.images.is_some());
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
        // The assistant goes in the window's side, its whole height beside
        // the bars, where the inspector goes; the window carries its
        // messages back.
        let side = move || {
            self.panel_view(id)
                .map(|panel| panel.map(prev::ui::Outside::new))
        };
        let mut beside = None;
        let body = match &window.content {
            Content::Start(start) => {
                beside = self.panel_view(id);
                with_close(id, self.start_view(id, start))
            }
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                #[cfg(target_os = "macos")]
                let panel = window
                    .assistant
                    .as_ref()
                    .filter(|panel| panel.open)
                    .map(|_| ui::reading::beside_pdf_bar(window.fullscreen, move || side().into()));
                #[cfg(not(target_os = "macos"))]
                let panel = side();
                pdf.view_with(panel.map(|panel| panel.map(pdf_window::Message::Side)))
                    .map(move |message| Message::Pdf(id, message))
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images
                .view_with(side().map(|panel| panel.map(image_window::Message::Side)))
                .map(move |message| Message::Image(id, message)),
            Content::Document(Document {
                markdown: Some(document),
                ..
            }) => document
                .view_with(
                    &self.theme,
                    side().map(|panel| panel.map(markdown::Message::Side)),
                )
                .map(move |message| Message::Markdown(id, message)),
            Content::Document(document) => with_close(id, document_view(document)),
        };
        // Layers over the window are always in the tree, empty when not
        // shown, so opening one keeps the state underneath, such as the
        // scroll position.
        let full = || Element::from(space().width(Fill).height(Fill));
        let notice = match &window.notice {
            Some(notice) => component::snackbar(full(), notice, Message::DismissNotice(id)),
            None => full(),
        };
        #[cfg(target_os = "macos")]
        let notice = if let Some(text) = &window.preview_notice {
            component::snackbar(full(), text, Message::DismissPreviewNotice(id))
        } else {
            notice
        };
        let drop = if window.drag_hover {
            drop_highlight()
        } else {
            full()
        };
        let settings = if window.settings_open {
            self.settings_dialog(id)
        } else {
            full()
        };
        // The panel keeps its side in every language, as the inspector does.
        let body = match beside {
            Some(panel) => iced::widget::row![body, panel].into(),
            None => body,
        };
        // Room for a transparent system title bar, in the chrome color, so
        // the bar shows prev's toolbar color behind its buttons and title.
        let keep = may_keep(window);
        #[cfg(target_os = "macos")]
        let integrated = window.pdf_chrome();
        #[cfg(not(target_os = "macos"))]
        let integrated = false;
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
        let prompt = self.agent_prompt(id).unwrap_or_else(full);
        ui::smooth::smooth(stack![body, notice, drop, settings, prompt])
    }

    /// Motion is on only when both the settings and the system allow it.
    fn apply_motion(&self) {
        ui::motion::set_reduced(!self.settings.animations || !self.system_animations);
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
        self.reset_storage_drafts();
    }

    /// Where prev keeps its files. Each path can be typed, then applied
    /// with Enter or Apply, or chosen with the folder dialog.
    fn storage_view(&self) -> Element<'_, Message> {
        let mut rows = column![].spacing(12);
        for storage in Storage::ALL {
            let draft = &self.storage_drafts[storage.index()];
            let changed = *draft != shown_path(storage.path(&self.settings));
            let mut entry = prev::line![
                container(component::text_field(
                    storage.label(),
                    draft,
                    Backdrop::ContainerHigh,
                    move |input| {
                        input
                            .on_input(move |text| Message::StorageDraft(storage, text))
                            .on_submit(Message::StorageApply(storage))
                    },
                ))
                .width(Fill),
            ]
            .spacing(8)
            .align_y(Center);
            if changed {
                entry = entry.push(component::beside_field(
                    ui::button(Kind::Filled, prev::fl!("settings-storage-apply"))
                        .on_press(Message::StorageApply(storage)),
                ));
            }
            entry = entry.push(component::beside_field(
                ui::button(Kind::Tonal, prev::fl!("settings-storage-choose"))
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
        ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
            Message::LanguageSelected(choice.tag)
        })
        .width(Fill)
        .into()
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
        ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
            Message::InputLanguageSelected(choice.tag)
        })
        .width(Fill)
        .into()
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
        action = action.push(ui::button(Kind::Tonal, button).on_press(Message::MakeDefaultApp));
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
                    container(ui::styled(label, Type::BodyLarge)).width(Fill),
                    toggler(kind.asks(&self.settings.ask_before))
                        .on_toggle(move |asks| Message::AskBeforeToggled(kind, asks))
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
            ui::button(Kind::Text, prev::fl!("settings-forget-agents"))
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

/// A round button that picks `color` for the scheme, ringed when chosen.
fn accent_swatch<'a>(color: Color, selected: bool) -> Element<'a, Message> {
    let dot = container(space().width(24).height(24)).style(move |theme: &Theme| {
        let scheme = ui::Scheme::of(theme);
        iced::widget::container::Style {
            background: Some(color.into()),
            border: iced::Border {
                color: if selected {
                    scheme.on_surface
                } else {
                    scheme.outline_variant
                },
                width: if selected { 3.0 } else { 1.0 },
                radius: ui::shape::FULL.into(),
            },
            ..Default::default()
        }
    });
    let hex = color_to_hex(color);
    component::tip(
        button::custom(Kind::Standard, dot)
            .size(button::Size::ExtraSmall)
            .width(36)
            .on_press(Message::AccentPicked(hex.clone())),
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
    ui::appearance::choose(ui::appearance::Inputs {
        appearance: match settings.appearance {
            Appearance::System => ui::appearance::Appearance::System,
            Appearance::Light => ui::appearance::Appearance::Light,
            Appearance::Dark => ui::appearance::Appearance::Dark,
        },
        system_accent: settings.system_accent,
        omarchy,
        system_accent_color: system_accent,
        system_dark,
        chosen_accent: chosen_accent(settings),
    })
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
        assert_eq!(window_sizes(&start, 0), (start::window_size(0), None));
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
            assert_eq!(content.share_path(false), Some(path));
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
    fn bare(recent_previews: bool) -> Prev {
        let mut prev = Prev::with_settings(Settings::default(), None, None, None);
        prev.recent_previews = recent_previews;
        prev
    }

    /// Opens a start window in `prev`, as far as prev's own state goes.
    #[cfg(target_os = "macos")]
    fn start_window(prev: &mut Prev) -> window::Id {
        let id = window::Id::unique();
        prev.windows.insert(
            id,
            Window::new(Content::Start(Default::default()), Size::new(640.0, 900.0)),
        );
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
        let dir = tempfile::tempdir().unwrap();
        let mut prev = bare(false);
        prev.recent_reads = 2;
        let _ = prev.update(Message::RecentFilesRead(
            1,
            Some((recent_samples(dir.path()), false)),
        ));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(2, None));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some((recent_samples(dir.path()), true)),
        ));
        assert_eq!(prev.recent_files.len(), 2);
        assert!(prev.recent_cut);
        let _ = prev.update(Message::External(External::RecentsCleared));
        assert!(prev.recent_files.is_empty());
        let _ = prev.update(Message::RecentFilesRead(
            2,
            Some((recent_samples(dir.path()), false)),
        ));
        assert!(prev.recent_files.is_empty());
    }

    /// While a slow read of the recent files is under way no other starts,
    /// and a read for the compact view that ends after the full list is
    /// shown does not cut it short.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_slow_read_of_the_recent_files_is_not_repeated_or_cut_short() {
        let dir = tempfile::tempdir().unwrap();
        let mut prev = bare(false);
        prev.recent_slow = Some(start::COMPACT_ROWS + 1);
        let reads = prev.recent_reads;
        let _ = prev.refresh_recent_files();
        assert_eq!(prev.recent_reads, reads);
        assert!(prev.recent_again);
        let id = start_window(&mut prev);
        if let Some(start) = prev.start_mut(id) {
            start.all = true;
        }
        let _ = prev.update(Message::RecentFilesRead(
            reads,
            Some((recent_samples(dir.path()), true)),
        ));
        // Not listed; read again, for the full list.
        assert!(prev.recent_files.is_empty());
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
        assert!(prev.recent_slow.is_some(), "under way, not waited for");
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
        assert!(prev.recent_slow.is_none());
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
        let dir = tempfile::tempdir().unwrap();
        let mut prev = bare(false);
        let id = start_window(&mut prev);
        let before = looks();
        let _ = prev.set_recent_files(recent_samples(dir.path()), false);
        assert!(prev.recent_files.iter().all(|file| file.preview.is_none()));
        assert!(!prev.rechecks_wanted());
        for message in [
            Message::StartRecheck,
            Message::StartQuery(id, "a".into()),
            Message::StartAll(id, true),
            Message::StartQuery(id, String::new()),
            Message::StartAll(id, false),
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
        let dir = tempfile::tempdir().unwrap();
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        // Keys as a listing with previews on gives them, without starting
        // a helper.
        for (path, metadata) in recent_samples(dir.path()) {
            prev.recent_files.push(start::RecentFile {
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
        assert!(!switch.exists());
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
        let dir = tempfile::tempdir().unwrap();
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
        assert!(!switch.exists());
        assert!(prev.recent_previews_error.is_none());
        assert_eq!(std::fs::read(&settings_path).unwrap(), after_other);
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["prev.toml"]);
    }

    /// When the switch's file cannot be written, the switch stays off and
    /// Settings says why; with no folder for it at all, the same.
    #[test]
    fn a_previews_switch_that_cannot_be_written_stays_off_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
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
            let dir = tempfile::tempdir().unwrap();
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
            assert!(!switch.exists());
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
            let dir = tempfile::tempdir().unwrap();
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
                let dir = tempfile::tempdir().unwrap();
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
                assert!(!previews_switch::is_on(&switch), "{value}");
                assert!(!switch.exists());
            }
        }
        // The key as a table at the end, too.
        let text = format!("{SEED}\n[recent-previews]\non = true\n");
        let dir = tempfile::tempdir().unwrap();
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
        let dir = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(dir.path()).unwrap();
        let path = dir.join("student.png");
        std::fs::write(&path, b"first submission").unwrap();
        let mut prev = bare(true);
        let _ = start_window(&mut prev);
        let open = window::Id::unique();
        prev.windows.insert(
            open,
            Window::new(
                Content::Document(Document {
                    path: path.clone(),
                    kind: Ok(None),
                    pdf: None,
                    images: None,
                    markdown: None,
                }),
                Size::new(900.0, 700.0),
            ),
        );
        let before = looks();
        let _ = prev.set_recent_files(
            vec![(path.clone(), std::fs::metadata(&path).unwrap())],
            false,
        );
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
            start::preview::Made::Picture(picture, None),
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
        let dir = tempfile::tempdir().unwrap();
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
        let _ = prev.set_recent_files(listed, false);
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
        let _ = prev.update(Message::StartAll(id, true));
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
        let dir = tempfile::tempdir().unwrap();
        let mut prev = bare(true);
        // Room for one row only.
        let short = start_window(&mut prev);
        prev.windows.get_mut(&short).unwrap().size.height = 100.0;
        for (path, metadata) in recent_samples(dir.path()) {
            prev.recent_files.push(start::RecentFile {
                preview: start::preview::Key::of(&path, &metadata),
                path,
            });
        }
        let pdf = prev.recent_files[0].preview.clone().unwrap();
        // The other shows only the PNG, found by a search.
        let searching = start_window(&mut prev);
        let _ = prev.update(Message::StartAll(searching, true));
        let _ = prev.update(Message::StartQuery(searching, "b.png".into()));
        assert_eq!(prev.previews.running(), [(pdf.clone(), false)]);
        // One at a time: the PNG waits for the PDF.
        prev.windows.remove(&short);
        let _ = prev.update(Message::Nothing);
        assert_eq!(prev.previews.running(), [(pdf, true)]);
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
                system_accent,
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
                    system_accent: on,
                    ..Settings::default()
                },
                omarchy,
                Some(accent),
                false,
            )
            .0
        };
        assert_eq!(with(true, None), accent);
        assert_eq!(with(false, None), ui::scheme::DEFAULT_SEED);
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
            system_accent,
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
            (ui::scheme::DEFAULT_SEED, false)
        );
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn storage_paths_must_exist_and_be_writable() {
        let dir = tempfile::tempdir().unwrap();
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
