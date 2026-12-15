//! A window rendering a Markdown file, reloading when the file changes,
//! with a toolbar for the text size, search and the inspector like the
//! other windows have.

mod chrome;
mod code;
mod diagram;
pub mod edit;
pub(crate) mod find;
mod inline_math;
mod links;
mod position;
pub mod rich;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::futures::channel::{mpsc, oneshot};
use iced::widget::image::Handle;
use iced::widget::{
    Id, column, container, image, markdown, operation, rich_text, scrollable, text,
};
use iced::{Element, Fill, Padding, Task, Theme, padding};

use crate::filetype::{self, FileKind};
use crate::info;
use crate::shortcuts::Action;
use crate::ui::reading::{self as bar, document as chrome_style};
use crate::ui::resize::{Drag, Width};
use crate::ui::{self, Icon, component, style};
use crate::{dialog, portal, print};

const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Widest the text runs at the normal size; it grows with the text.
const MAX_WIDTH: f32 = 680.0;
const SIZES: &[u8] = &[10, 12, 13, 14, 15, 16, 18, 20, 24, 28, 32, 40];
const NORMAL_SIZE: u8 = 16;

fn step_size(size: u8, larger: bool) -> u8 {
    if larger {
        SIZES.iter().copied().find(|&step| step > size)
    } else {
        SIZES.iter().rev().copied().find(|&step| step < size)
    }
    .unwrap_or(size)
}

/// Sizes a document exports at, as (choice id, pixels per point).
const PICTURE_SIZES: &[(&str, f32)] = &[("1", 1.0), ("2", 2.0)];
/// The longest side a picture may have; WebP allows no more.
const PICTURE_SIDE: f32 = 16383.0;
/// The id of the document's pictures, by which a printout finds them,
/// so as not to cut one across two pages.
const PICTURE: Id = Id::new("markdown-picture");

#[derive(Debug, Clone)]
pub enum Message {
    Reading(crate::ui::reading::controls::Control),
    Loaded(LoadResult),
    FileLoaded(u64, PathBuf, LoadResult),
    FileChanged,
    LinkClicked(String),
    ImageLoaded(u64, String, Option<Picture>),
    UriOpened(Result<(), String>),
    DismissNotice,
    ZoomIn,
    ZoomOut,
    ActualSize,
    TextSizeBegin,
    TextSizeInput(String),
    TextSizeCommit,
    TextSizeCancel,
    More(bool),
    Outline,
    JumpTo(usize),
    Scrolled(scrollable::Viewport),
    SplitScrolled(scrollable::Viewport),
    LinkScrolling,
    Paper(crate::pdf::PaperMode),
    Measured(position::Geometry),
    Restore(position::Geometry, position::Anchor),
    FocusSearch,
    DismissSearch,
    /// The search field gained or lost keyboard focus.
    SearchFocusChanged(bool),
    Name(bool),
    #[cfg(target_os = "macos")]
    RenameInput(String),
    #[cfg(target_os = "macos")]
    Rename,
    #[cfg(target_os = "macos")]
    Renamed(PathBuf, prev_pdf::worker::RenameMove),
    #[cfg(target_os = "macos")]
    RevealFile,
    #[cfg(target_os = "macos")]
    Share,
    #[cfg(target_os = "macos")]
    BarPressed,
    CopySource,
    CopyBlock(String),
    HoverCode(Option<usize>),
    Copied(u64),
    Context(Option<iced::Point>),
    LinkContext(String),
    CodeContext(String),
    RichContext {
        source: String,
        kind: rich::RichKind,
        code_index: Option<usize>,
    },
    RichReady(u64, rich::RichKey, rich::RichOutput),
    ToggleMermaidSource(usize),
    LinkHovered(usize, Option<String>),
    CopyLink(String),
    TextSelected(Option<chrome::Selection>),
    RightClickWord {
        block: usize,
        offset: usize,
        plain: String,
    },
    SearchSelected,
    SearchWebSelected,
    CopySelected,
    PillCopy,
    PillCopiedDone(u64),
    TogglePan,
    SetPanMode(bool),
    PanBy(f32, f32),
    Back,
    Forward,
    HistoryMenu(Option<bool>),
    JumpHistory(bool, usize),
    ToggleEdit,
    SetEditPane(edit::EditPane),
    EditAction(iced::widget::text_editor::Action),
    SaveEdit,
    SaveFinished(edit::SaveOutcome),
    SaveAsCopy,
    SaveAsCopyChosen(Result<Option<PathBuf>, String>),
    SaveAsCopyFinished(edit::SaveCopyOutcome),
    ShowTheirVersion(bool),
    KeepEditing,
    DismissConflict,
    LeaveDecision(LeaveChoice),
    #[cfg(target_os = "macos")]
    LookUpSelected,
    #[cfg(target_os = "macos")]
    LookUpWord(String),
    Tips(bool),
    /// Lets the text fill the window instead of keeping to its reading
    /// width, or back.
    ToggleFullWidth,
    SearchChanged(String),
    NextMatch,
    PreviousMatch,
    SearchReturn {
        previous: bool,
    },
    /// How far to scroll to show the current match, if it is out of view.
    Reveal(Option<f32>),
    ToggleInspector,
    InspectorResized(Drag),
    /// Handled by the app, as in the other windows.
    ToggleFloatingBars,
    OpenSettings,
    /// The More menu's Start Screen row; the app shows Start.
    StartScreen,
    /// The toolbar's open button; the app shows the file dialog.
    Open,
    /// The toolbar's full screen and close buttons, where the window
    /// manager draws no title bar; the app handles them.
    ToggleFullscreen,
    CloseWindow,
    /// Open or close the assistant panel, which the app keeps.
    ToggleAssistant,
    #[cfg(target_os = "macos")]
    OpenReadingAssistant,
    #[cfg(target_os = "macos")]
    Ask(crate::ask::Destination, u64),
    /// A message from the app's panel in this window's side, which the
    /// app takes back.
    Side(crate::ui::Outside),
    /// Exporting the document as a picture: the dialog and its choices,
    /// the save dialog, and the result.
    Export,
    ExportFormat(&'static str),
    ExportQuality(&'static str),
    ExportSize(&'static str),
    ExportCancel,
    ExportChoose,
    ExportTarget(Result<Option<PathBuf>, String>),
    Exported(Result<PathBuf, String>),
    /// Opens or closes the export button's menu.
    ExportMenu(bool),
    /// Prints the document, and the result.
    Print,
    PrintFinished(Result<(), String>),
    /// Dragging the document title in the reading bar starts a native file drag.
    DragTitle,
    /// Toggles same-document Markdown Split View in the current orientation.
    ToggleSplitView,
    /// Opens Split View in the chosen orientation, or closes it if already
    /// open in that exact orientation.
    ToggleSplitOrientation(prev_store::settings::SplitOrientation),
    /// Switches Split View between Side by Side (vertical) and Top & Bottom (horizontal).
    SetSplitOrientation(prev_store::settings::SplitOrientation),
    /// Dragging the split-view divider.
    SplitResized(Drag),
    /// Reading-side Notability-style Laser Pointer events.
    Laser(crate::pdf::window::laser::Event),
    /// Cascading `Open File` submenu events inside the `…` (More) menu.
    OpenMenu(crate::ui::reading::open_menu::OpenMenuEvent),
    /// Emitted when the user picks a recent file or Finder from `…` -> `Open File`.
    OpenFileRequest(crate::ui::reading::open_menu::OpenRequest),
    /// Popover dismissed via an Escape keypress (suppresses the paired
    /// `Message::EscapeCaptured` so one Escape press only closes the popover).
    EscapeDismiss(Box<Message>),
}

/// The export choices, kept for the next export from the window.
#[derive(Debug, Clone)]
struct ExportChoice {
    format: String,
    quality: String,
    size: String,
    open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveChoice {
    Save,
    DontSave,
    Cancel,
}

#[derive(Debug, Clone)]
pub(super) struct HistoryEntry {
    pub path: PathBuf,
    pub heading: Option<String>,
    place: ReadingPlace,
}

/// Text can wrap differently by the time a reader comes back. A block
/// belongs only to the revision in which it was measured. The previous
/// distance remains the fallback for changed files and unmeasured views.
#[derive(Debug, Clone)]
enum ReadingPlace {
    // Until the new file is laid out, any measured distance belongs to
    // the file we just left. This also matters if Back arrives mid-load.
    Link(Option<String>),
    Measured {
        y: f32,
        passage: Option<(prev_store::atomic::FileIdentity, position::Anchor)>,
    },
}

/// Changes the app applies on the window's behalf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    OpenPath(PathBuf),
    CloseConfirmed,
}

pub struct MarkdownWindow {
    file_edits: crate::saving::SharedFile<(String, prev_store::atomic::FileIdentity)>,
    load_generation: u64,
    content_revision: u64,
    paper_theme: RefCell<Option<(iced::Color, Theme)>>,
    path: PathBuf,
    items: Vec<markdown::Item>,
    /// Words and lines in the file, for the inspector.
    counts: (usize, usize),
    error: Option<String>,
    images: HashMap<String, Picture>,
    images_requested: std::collections::HashSet<String>,
    rich: HashMap<rich::RichKey, rich::RichOutput>,
    rich_requested: std::collections::HashSet<rich::RichKey>,
    rich_show_source: std::collections::HashSet<usize>,
    notice: Option<String>,
    effects: Vec<Effect>,
    watching: Arc<AtomicBool>,
    font_size: u8,
    source: String,
    chrome: chrome::State,
    blocks: Vec<Id>,
    geometry: position::Geometry,
    query: String,
    current: Option<usize>,
    /// When the current match became current, for its focus animation.
    focused_at: Option<std::time::Instant>,
    /// Matches found when the document was last drawn.
    found: Cell<usize>,
    highlights: code::Highlights,
    inspector: bool,
    inspector_width: Width,
    /// The text fills the window rather than keeping to `MAX_WIDTH`.
    full_width: bool,
    /// Whether the app shows its assistant panel beside this window.
    assistant_shown: bool,
    #[cfg(target_os = "macos")]
    pub ask_destination: crate::ask::Destination,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    scroll_id: Id,
    search_id: Id,
    export: Option<ExportChoice>,
    export_menu: bool,
    /// The document's height at the normal text size, measured when the
    /// export dialog opens, for the size it shows.
    export_height: f32,
    /// The theme the window was last drawn in, which pictures are drawn in.
    theme: RefCell<Option<Theme>>,
    /// Matches counted while drawing a picture, which has none marked.
    picture_found: Cell<usize>,
    selection_pill_enabled: bool,
    pub(super) back: Vec<HistoryEntry>,
    pub(super) forward: Vec<HistoryEntry>,
    pending_place: Option<ReadingPlace>,
    drag_started: bool,
    pub(super) edit: edit::EditState,
    /// Reading-side Split View state (vertical side-by-side or horizontal top/bottom).
    split_active: bool,
    pub paper: crate::pdf::PaperMode,
    // (offset, travel) for each pane. Record the follower's new position
    // before dispatch so its next viewport notification cannot echo back.
    split_positions: [Option<(f32, f32)>; 2],
    pub reading: crate::ui::reading::controls::Reading,
    split_orientation: prev_store::settings::SplitOrientation,
    split_ratio: f32,
    split_drag_start: Option<f32>,
    split_scroll_id: Id,
    split_viewport_bounds: Cell<iced::Rectangle>,
    split_controls: ui::reading::split::Bounds,
    /// Whether the last drawn bar showed Search as a button with its
    /// drop-down open.
    search_drop_down: Cell<bool>,
    /// Where the page's scroll bar is, and the split pane's, for the Laser
    /// to leave them to the pointer (wish #151).
    doc_bars: crate::pdf::window::laser::NotedBars,
    split_bars: crate::pdf::window::laser::NotedBars,
    /// Reading-side Notability-style Laser Pointer state (never mutates file).
    pub laser: crate::pdf::window::laser::LaserState,
    open_menu: crate::ui::reading::open_menu::OpenMenuState,
    recent_files: Vec<(String, PathBuf)>,
    escape_handled: bool,
}

impl Drop for MarkdownWindow {
    fn drop(&mut self) {
        self.watching.store(false, Ordering::Relaxed);
    }
}

type LoadResult = Result<(String, prev_store::atomic::FileIdentity), String>;

fn read_revision(path: &Path) -> std::io::Result<(String, prev_store::atomic::FileIdentity)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let identity = prev_store::atomic::FileIdentity::from_metadata(&file.metadata()?);
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    identity.require_at(path)?;
    Ok((text, identity))
}

fn read(path: PathBuf) -> oneshot::Receiver<LoadResult> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(read_revision(&path).map_err(|error| error.to_string()));
    });
    receiver
}

fn file_signature(path: &Path) -> Option<prev_store::atomic::FileIdentity> {
    prev_store::atomic::FileIdentity::of_path(path).ok()
}

/// Polls the file on a thread and yields when it changes, until `watching`
/// is cleared.
fn watch(path: PathBuf, watching: Arc<AtomicBool>) -> mpsc::UnboundedReceiver<()> {
    let (sender, receiver) = mpsc::unbounded();
    std::thread::Builder::new()
        .name("prev-markdown-watch".into())
        .spawn(move || {
            let mut last = file_signature(&path);
            while watching.load(Ordering::Relaxed) {
                std::thread::sleep(POLL_INTERVAL);
                let current = file_signature(&path);
                if current != last {
                    last = current;
                    if sender.unbounded_send(()).is_err() {
                        break;
                    }
                }
            }
        })
        .expect("spawn markdown watcher");
    receiver
}

/// Image URLs anywhere in the document.
fn image_urls(items: &[markdown::Item], urls: &mut Vec<String>) {
    for item in items {
        match item {
            markdown::Item::Image { url, .. } => urls.push(url.clone()),
            markdown::Item::Quote(children) => image_urls(children, urls),
            markdown::Item::List { bullets, .. } => {
                for bullet in bullets {
                    let (markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. }) =
                        bullet;
                    image_urls(items, urls);
                }
            }
            _ => {}
        }
    }
}

/// Decodes valid UTF-8 `%XX` escapes in a local Markdown path reference,
/// leaving literal `%` characters that are not valid hex pairs untouched.
/// Rejects embedded NUL bytes and invalid UTF-8 sequences.
fn percent_decode_path(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            let byte = (hi << 4) | lo;
            if byte == 0 {
                return None;
            }
            decoded.push(byte);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Resolves a link or image reference against the document's folder.
/// Web and other scheme URLs return `None`.
fn local_target(document: &Path, reference: &str) -> Option<PathBuf> {
    let reference = reference.split('#').next()?;
    if reference.is_empty() {
        return None;
    }
    if let Some(raw) = reference.strip_prefix("file://") {
        let decoded = percent_decode_path(raw)?;
        let raw_path = PathBuf::from(raw);
        let decoded_path = PathBuf::from(&decoded);
        return Some(if decoded != raw && raw_path.exists() && !decoded_path.exists() {
            raw_path
        } else {
            decoded_path
        });
    }
    if reference.contains("://") || reference.starts_with("mailto:") {
        return None;
    }
    let decoded = percent_decode_path(reference)?;
    let base = document.parent().unwrap_or(Path::new("."));
    let raw_path = base.join(reference);
    let decoded_path = base.join(&decoded);
    Some(if decoded != reference && raw_path.exists() && !decoded_path.exists() {
        raw_path
    } else {
        decoded_path
    })
}

/// A picture in the document and the width it is drawn at, in pixels at
/// the normal text size.
#[derive(Debug, Clone)]
pub struct Picture {
    handle: Handle,
    width: f32,
}

fn load_image(path: PathBuf) -> Option<Picture> {
    match filetype::detect_path(&path).ok()?? {
        FileKind::Image(format) => {
            let decoded = prev_image::decode::decode_file(&path, format).ok()?;
            let frame = decoded.frames.into_iter().next()?;
            Some(Picture {
                width: frame.width as f32,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        FileKind::Svg => {
            // Drawn twice as sharp as its own size, for high density screens.
            let svg = prev_image::svg::Svg::parse_file(&path).ok()?;
            let frame = svg.render(2.0).ok()?;
            Some(Picture {
                width: svg.size().0,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        _ => None,
    }
}

impl MarkdownWindow {
    /// The notice showing, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Clears the notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
    }

    /// Shows the assistant button pressed, or not.
    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.inspector
    }

    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the
        // inspector's place.
        if shown {
            self.inspector = false;
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector
    }

    /// The words and lines in the file.
    pub fn counts(&self) -> (usize, usize) {
        self.counts
    }

    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        let watching = Arc::new(AtomicBool::new(true));
        let window = Self {
            file_edits: Default::default(),
            path: path.clone(),
            items: Vec::new(),
            counts: (0, 0),
            error: None,
            images: HashMap::new(),
            load_generation: 0,
            content_revision: 0,
            paper_theme: RefCell::new(None),
            images_requested: Default::default(),
            rich: HashMap::new(),
            rich_requested: Default::default(),
            rich_show_source: Default::default(),
            notice: None,
            effects: Vec::new(),
            watching: Arc::clone(&watching),
            font_size: NORMAL_SIZE,
            source: String::new(),
            chrome: chrome::State::default(),
            blocks: Vec::new(),
            geometry: position::Geometry::default(),
            query: String::new(),
            current: None,
            focused_at: None,
            found: Cell::new(0),
            highlights: code::Highlights::default(),
            inspector: false,
            inspector_width: component::SIDE_SHEET_RESIZE,
            full_width: false,
            assistant_shown: false,
            #[cfg(target_os = "macos")]
            ask_destination: Default::default(),
            fullscreen: false,
            scroll_id: Id::unique(),
            search_id: Id::unique(),
            export: None,
            export_menu: false,
            export_height: 0.0,
            theme: RefCell::new(None),
            picture_found: Cell::new(0),
            selection_pill_enabled: true,
            back: Vec::new(),
            forward: Vec::new(),
            pending_place: None,
            drag_started: false,
            edit: edit::EditState::default(),
            split_active: false,
            paper: crate::pdf::PaperMode::Original,
            split_positions: [None; 2],
            reading: Default::default(),
            split_orientation: prev_store::settings::SplitOrientation::default(),
            split_ratio: 0.5,
            split_drag_start: None,
            split_scroll_id: Id::unique(),
            split_viewport_bounds: Cell::default(),
            split_controls: Default::default(),
            search_drop_down: Cell::default(),
            doc_bars: Default::default(),
            split_bars: Default::default(),
            laser: crate::pdf::window::laser::LaserState::default(),
            open_menu: crate::ui::reading::open_menu::OpenMenuState::default(),
            recent_files: Vec::new(),
            escape_handled: false,
        };
        let initial = path.clone();
        let load = Task::perform(read(path.clone()), move |result| {
            Message::FileLoaded(
                0,
                initial,
                result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
            )
        });
        let changes = Task::run(watch(path, watching), |()| Message::FileChanged);
        (window, Task::batch([load, changes]))
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    pub fn take_escape_handled(&mut self) -> bool {
        std::mem::take(&mut self.escape_handled)
    }

    pub fn set_pointer_inside(&mut self, _inside: bool) {}

    pub fn position_reference(&mut self, action: ui::reading::split::Reference) -> Task<Message> {
        if self.edit.active {
            return Task::none();
        }
        let Some(orientation) = action.apply(
            self.split_active,
            &mut self.reading,
            &mut self.split_ratio,
            self.split_orientation,
        ) else {
            return Task::none();
        };
        self.split_drag_start = None;
        self.split_active = true;
        self.update(Message::SetSplitOrientation(orientation))
    }

    pub fn active_split(&self) -> Option<prev_store::settings::SplitOrientation> {
        self.reading
            .comparison
            .or_else(|| self.split_on().then(|| self.split_orientation()))
    }

    pub fn split_view_active(&self) -> bool {
        self.split_active
    }

    pub fn split_orientation(&self) -> prev_store::settings::SplitOrientation {
        self.split_orientation
    }

    pub fn set_split_orientation_pref(
        &mut self,
        orientation: prev_store::settings::SplitOrientation,
    ) {
        self.split_orientation = orientation;
    }

    pub fn set_recent_files(&mut self, recents: Vec<(String, PathBuf)>) {
        self.recent_files = recents;
    }

    /// Restores the remembered per-file outline sidebar state (Wish #130).
    pub fn restore_outline(&mut self, open: bool) {
        self.chrome.outline = open;
        self.chrome.outline_dirty = false;
    }

    /// No text, editing state or history goes into a saved session.
    pub fn session_file(&self) -> Option<(&prev_store::atomic::FileIdentity, bool)> {
        Some((self.edit.disk_identity.as_ref()?, self.chrome.outline))
    }

    pub fn take_outline_change(&mut self) -> Option<bool> {
        std::mem::take(&mut self.chrome.outline_dirty).then_some(self.chrome.outline)
    }

    pub fn forget_reading_place(&mut self) {
        self.chrome.outline_dirty = false;
    }

    pub fn set_laser_prefs(
        &mut self,
        color: [u8; 3],
        tail: bool,
        gravity: bool,
        duration: prev_store::settings::LaserTrailDuration,
        size: prev_store::settings::LaserSize,
    ) {
        self.laser.color = color;
        self.laser.tail = tail;
        self.laser.gravity = gravity;
        self.laser.duration = duration;
        self.laser.size = size;
        if !tail {
            self.laser.clear_trail();
        }
    }

    pub fn laser_active(&self) -> bool {
        self.laser.active && !self.edit.active
    }

    pub fn laser_wants_frames(&self) -> bool {
        !self.edit.active && self.laser.wants_frames()
    }

    pub fn prune_laser(&mut self, now: std::time::Instant) {
        self.laser.prune(now);
    }

    pub fn dismiss_selection_pill(&mut self) {
        self.chrome.pill_dismissed = true;
    }

    pub fn set_selection_pill_enabled(&mut self, enabled: bool) {
        self.selection_pill_enabled = enabled;
    }

    pub fn set_reading_preferences(&mut self, size: u8, full: bool) {
        self.font_size = size.clamp(10, 40);
        self.full_width = full;
    }

    pub fn reading_preferences(&self) -> (u8, bool) {
        (self.font_size, self.full_width)
    }

    pub fn leave_tab(&mut self) -> Task<Message> {
        self.set_modifiers(iced::keyboard::Modifiers::empty());
        self.chrome.more = false;
        self.chrome.name = None;
        self.chrome.search = false;
        self.chrome.outline_overlay = false;
        self.set_font(self.chrome.valid_size(self.font_size))
    }

    /// Whether Search's drop-down shows under a narrow bar, so the tab row
    /// holds back its hover labels, which would cover it.
    pub fn search_drop_down_open(&self) -> bool {
        self.chrome.search && self.search_drop_down.get()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn share_edits_with(&mut self, owner: &Self) {
        debug_assert_eq!(prev_store::paths::canonical(&self.path), prev_store::paths::canonical(&owner.path));
        if owner.has_unsaved_edits() || owner.is_saving() {
            owner.file_edits.acquire();
        }
        self.file_edits = owner.file_edits.another_view();
    }

    pub fn sync_saved_text(&mut self) -> Option<Task<Message>> {
        let saved = self.file_edits.update()?;
        // A read started before this commit can no longer supply the buffer.
        self.load_generation += 1;
        Some(self.update(Message::Loaded(Ok(saved))))
    }

    fn take_edit_access(&mut self) -> bool {
        if self.file_edits.acquire() {
            true
        } else {
            self.notice = Some("Save or finish editing this file in the other tab first.".into());
            false
        }
    }

    fn release_if_clean(&self) {
        if !self.edit.saving && (!self.file_edits.shared() || !self.edit.is_dirty()) {
            self.file_edits.release();
        }
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.edit.is_dirty() && !self.edit.discarded_for_close
    }

    pub fn is_saving(&self) -> bool {
        self.edit.saving
    }

    pub fn save_failed(&self) -> bool {
        self.edit.last_save_failed || self.edit.external_change
    }

    #[cfg(target_os = "macos")]
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        if self.edit.external_change || self.edit.last_save_failed || self.file_edits.another_writer() {
            return crate::share_macos::ShareStatus {
                draft: true,
                ..Default::default()
            };
        }
        if self.edit.saving || self.has_unsaved_edits() {
            return crate::share_macos::ShareStatus {
                edited: 1,
                saved: 0,
                draft: false,
                stale: false,
            };
        }
        crate::share_macos::ShareStatus {
            stale: self.edit.disk_identity.is_none()
                || file_signature(&self.path) != self.edit.disk_identity,
            ..Default::default()
        }
    }

    /// Limit keyboard navigation to the save question in this document.
    pub fn edit_sheet_id(&self) -> Option<&Id> {
        (self.edit.confirm_show_theirs || self.edit.conflict_sheet || self.edit.pending_leave.is_some())
            .then_some(&self.edit.sheet_id)
    }

    /// A conflict can cover a pending close. Dismiss only the front question.
    pub fn cancel_edit_sheet(&self) -> Message {
        if self.edit.confirm_show_theirs || self.edit.conflict_sheet {
            Message::DismissConflict
        } else {
            Message::LeaveDecision(LeaveChoice::Cancel)
        }
    }

    pub fn is_editing(&self) -> bool {
        self.edit.active
    }

    /// Whether Undo would take back an edit now, as `Action::Undo` does.
    pub fn can_undo(&self) -> bool {
        self.edit.active && self.edit.can_undo()
    }

    /// Whether Redo would put back an undone edit now.
    pub fn can_redo(&self) -> bool {
        self.edit.active && self.edit.can_redo()
    }

    /// Called by `app.rs` on Close/Quit: returns `true` if the document can
    /// close immediately, or `false` after opening the 3-button Save sheet.
    pub fn request_close(&mut self) -> bool {
        if !self.has_unsaved_edits() {
            return true;
        }
        self.edit.pending_leave = Some(edit::PendingLeave::Close);
        false
    }

    pub(super) fn current_heading_title(&self) -> Option<String> {
        let current = self.geometry.y + self.geometry.viewport * 0.25;
        let headings: Vec<_> = self.headings().collect();
        headings
            .iter()
            .rev()
            .find(|(i, _, _)| {
                self.geometry
                    .blocks
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|(top, _)| top <= current)
            })
            .or_else(|| headings.first())
            .map(|(_, _, title)| title.clone())
    }

    fn can_go_back(&self) -> bool {
        !self.back.is_empty() || self.geometry.y >= 0.5
    }

    /// Only the same loaded reader can keep a link trip across full screen.
    /// A local link can replace the file without changing the enclosing tab.
    pub fn link_place_to_keep(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        if self.back.is_empty() && self.forward.is_empty()
            || self.is_editing()
            || self.split_active
            || self.error.is_some()
        {
            return None;
        }
        let mut identity = std::hash::DefaultHasher::new();
        self.scroll_id.hash(&mut identity);
        self.blocks.first()?.hash(&mut identity);
        self.path.hash(&mut identity);
        Some(identity.finish())
    }

    fn remember(stops: &mut Vec<HistoryEntry>, entry: HistoryEntry) {
        if stops.last().is_some_and(|last| {
            last.path == entry.path
                && match (&last.place, &entry.place) {
                    (ReadingPlace::Measured { y: a, .. }, ReadingPlace::Measured { y: b, .. }) => {
                        (a - b).abs() < 4.
                    }
                    (ReadingPlace::Link(a), ReadingPlace::Link(b)) => a == b,
                    _ => false,
                }
        }) {
            return;
        }
        if stops.len() >= 50 {
            stops.remove(0);
        }
        stops.push(entry);
    }

    pub(super) fn push_history(&mut self) {
        let entry = self.current_history_entry();
        Self::remember(&mut self.back, entry);
        self.forward.clear();
    }

    fn current_history_entry(&self) -> HistoryEntry {
        if let Some(place) = &self.pending_place {
            return HistoryEntry {
                path: self.path.clone(),
                heading: match place {
                    ReadingPlace::Link(section) => section.clone(),
                    ReadingPlace::Measured { .. } => None,
                },
                place: place.clone(),
            };
        }
        let passage = self.rendered_revision().and_then(|revision| {
            let anchor = self.geometry.anchor();
            (self.geometry.y > 0. && anchor.block.is_some()).then(|| (revision.clone(), anchor))
        });
        HistoryEntry {
            path: self.path.clone(),
            heading: self.current_heading_title().filter(|title| !title.trim().is_empty()),
            place: ReadingPlace::Measured {
                y: self.geometry.y,
                passage,
            },
        }
    }

    fn rendered_revision(&self) -> Option<&prev_store::atomic::FileIdentity> {
        // Use the text already rendered. Reading the editor buffer here
        // would allocate a copy of the entire document on every jump.
        let revision = self.edit.disk_identity.as_ref()?;
        (self.source == self.edit.saved_text).then_some(revision)
    }

    fn return_to_passage(&self, place: ReadingPlace) -> Task<Message> {
        match place {
            ReadingPlace::Link(section) => {
                match section.as_deref().and_then(|s| self.heading_index(s)) {
                    Some(block) => self.show_linked_heading(block),
                    None => self.to_y(0.),
                }
            }
            ReadingPlace::Measured { y, passage } => {
                if let Some((revision, anchor)) = passage
                    && self.rendered_revision() == Some(&revision)
                    && !self.blocks.is_empty()
                {
                    return self.restore(anchor);
                }
                self.to_y(y)
            }
        }
    }

    fn navigate_to_entry(&mut self, entry: HistoryEntry) -> Task<Message> {
        self.chrome.history_menu = None;
        self.chrome.context = None;
        if prev_store::paths::canonical(&entry.path) == prev_store::paths::canonical(&self.path) {
            return self.return_to_passage(entry.place);
        }
        self.switch_file(entry.path, entry.place)
    }

    fn switch_file(&mut self, path: PathBuf, place: ReadingPlace) -> Task<Message> {
        self.file_edits = Default::default();
        self.watching.store(false, Ordering::Relaxed);
        self.watching = Arc::new(AtomicBool::new(true));
        self.path = path.clone();
        self.pending_place = Some(place);
        self.chrome.name = None;
        self.chrome.selection = None;
        self.chrome.hovered_link = None;
        // Clear the departing document's parsed items, source, and export state
        // immediately so a missing or unreadable destination can never export
        // or show the previous document's content.
        self.source.clear();
        self.items.clear();
        self.blocks.clear();
        self.counts = (0, 0);
        self.highlights.clear();
        self.rich.clear();
        self.rich_requested.clear();
        self.rich_show_source.clear();
        self.images.clear();
        self.images_requested.clear();
        self.export = None;
        self.error = None;
        self.edit.active = false;
        self.edit.reset_from_disk("", None);
        self.edit.pending_leave = None;
        self.edit.finish_leave_after_save = false;
        self.edit.discarded_for_close = false;
        self.load_generation += 1;
        let generation = self.load_generation;
        let expected_path = path.clone();
        let load = Task::perform(read(path.clone()), move |result| {
            Message::FileLoaded(
                generation,
                expected_path,
                result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
            )
        });
        let changes = Task::run(watch(path, Arc::clone(&self.watching)), |()| {
            Message::FileChanged
        });
        Task::batch([load, changes])
    }

    fn execute_history_back(&mut self) -> Task<Message> {
        if !self.can_go_back() {
            return Task::none();
        }
        let here = self.current_history_entry();
        Self::remember(&mut self.forward, here);
        match self.back.pop() {
            Some(target) => self.navigate_to_entry(target),
            None => self.to_y(0.),
        }
    }

    fn execute_history_forward(&mut self) -> Task<Message> {
        let Some(target) = self.forward.pop() else {
            return Task::none();
        };
        let here = self.current_history_entry();
        Self::remember(&mut self.back, here);
        self.navigate_to_entry(target)
    }

    fn execute_jump_history(&mut self, is_back: bool, index: usize) -> Task<Message> {
        self.chrome.history_menu = None;
        let here = self.current_history_entry();
        if is_back {
            if index >= self.back.len() {
                return Task::none();
            }
            let target = self.back.remove(index);
            let tail: Vec<_> = self.back.drain(index..).collect();
            self.forward.push(here);
            for entry in tail.into_iter().rev() {
                self.forward.push(entry);
            }
            self.navigate_to_entry(target)
        } else {
            if index >= self.forward.len() {
                return Task::none();
            }
            let target = self.forward.remove(index);
            let tail: Vec<_> = self.forward.drain(index..).collect();
            self.back.push(here);
            for entry in tail.into_iter().rev() {
                self.back.push(entry);
            }
            self.navigate_to_entry(target)
        }
    }

    fn perform_pending_leave(&mut self, leave: edit::PendingLeave) -> Task<Message> {
        match leave {
            edit::PendingLeave::Close => {
                self.effects.push(Effect::CloseConfirmed);
                Task::none()
            }
            edit::PendingLeave::FollowLink { path, section } => {
                self.push_history();
                self.switch_file(path, ReadingPlace::Link(section))
            }
            edit::PendingLeave::HistoryBack => self.execute_history_back(),
            edit::PendingLeave::HistoryForward => self.execute_history_forward(),
            edit::PendingLeave::JumpHistory(is_back, index) => {
                self.execute_jump_history(is_back, index)
            }
        }
    }

    fn sync_preview_from_buffer(&mut self) -> Task<Message> {
        let text = self.edit.current_text();
        self.content_revision += 1;
        self.items = markdown::parse(&inline_math::prepare(&text)).collect();
        self.blocks.resize_with(self.items.len(), Id::unique);
        self.source = text;
        self.counts = (
            self.source.split_whitespace().count(),
            self.source.lines().count(),
        );
        self.highlights.clear();
        self.request_all_rich()
    }

    fn start_save(&mut self) -> Task<Message> {
        if self.edit.saving || !self.take_edit_access() {
            return Task::none();
        }
        let text = self.edit.current_text();
        let path = self.path.clone();
        let identity = self.edit.disk_identity.clone();
        let expected_saved = self.edit.saved_text.clone();
        self.edit.saving = true;
        self.edit.last_save_failed = false;
        self.edit.conflict_sheet = false;
        self.edit.confirm_show_theirs = false;
        Task::perform(
            crate::image::editor::spawn(move || {
                edit::atomic_save_markdown(&path, &text, identity.as_ref(), &expected_saved)
            }),
            |res| {
                Message::SaveFinished(
                    res.unwrap_or_else(|_| {
                        edit::SaveOutcome::Failed("Save interrupted".to_owned())
                    }),
                )
            },
        )
    }

    fn heading_index(&self, fragment: &str) -> Option<usize> {
        let wanted = edit::slugify_heading(fragment);
        if wanted.is_empty() {
            return None;
        }
        self.headings()
            .find(|(_, _, title)| edit::slugify_heading(title) == wanted)
            .map(|(idx, _, _)| idx)
    }

    fn jump_to_anchor(&mut self, fragment: &str) -> Task<Message> {
        if let Some(idx) = self.heading_index(fragment) {
            self.update(Message::JumpTo(idx))
        } else {
            Task::none()
        }
    }

    pub fn pan_mode(&self) -> bool {
        self.chrome.pan_mode
    }

    fn zoom(&self) -> f32 {
        f32::from(self.font_size) / f32::from(NORMAL_SIZE)
    }

    fn set_font(&mut self, size: u8) -> Task<Message> {
        self.chrome.font_draft = None;
        if self.font_size == size {
            return Task::none();
        }
        if self.reading.locks.zoom {
            return self.update(Message::Reading(
                crate::ui::reading::controls::Control::Blocked,
            ));
        }
        let anchor = self.geometry.anchor();
        self.font_size = size;
        let rich_task = self.request_all_rich();
        let restore = self.restore(anchor);
        Task::batch([rich_task, restore])
    }

    fn current_dark(&self) -> bool {
        self.theme
            .borrow()
            .as_ref()
            .is_some_and(|theme| ui::Scheme::of(theme).dark)
    }

    fn request_all_rich(&mut self) -> Task<Message> {
        let dark = self.current_dark();
        let mut keys = Vec::new();
        // Queue active theme first so visible diagrams & math appear right away,
        // then queue the opposite theme so Light/Dark switches have zero flicker.
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        rich::collect_keys(&self.items, !dark, self.font_size, &mut keys);
        let wanted: std::collections::HashSet<_> = keys.iter().collect();
        self.rich.retain(|k, _| wanted.contains(k));
        self.rich_requested.retain(|k| wanted.contains(k));
        let pending: Vec<rich::RichKey> = keys
            .into_iter()
            .filter(|key| !self.rich.contains_key(key) && self.rich_requested.insert(key.clone()))
            .collect();
        if pending.is_empty() {
            return Task::none();
        }
        let (sender, receiver) = mpsc::unbounded();
        let _ = std::thread::Builder::new()
            .name("prev-markdown-rich".into())
            .spawn(move || {
                for key in pending {
                    let output = rich::render_rich(&key);
                    if sender.unbounded_send((key, output)).is_err() {
                        break;
                    }
                }
            });
        let generation = self.load_generation;
        Task::run(receiver, move |(key, output)| {
            Message::RichReady(generation, key, output)
        })
    }

    /// Synchronously renders any diagrams or display equations not yet cached
    /// for `dark` and the current font size (used by Print and Export).
    fn missing_rich_sync(&self, dark: bool) -> HashMap<rich::RichKey, rich::RichOutput> {
        let mut keys = Vec::new();
        rich::collect_keys(&self.items, dark, self.font_size, &mut keys);
        let mut extra = HashMap::new();
        for key in keys {
            if !self.rich.contains_key(&key) && !extra.contains_key(&key) {
                let output = rich::render_rich(&key);
                extra.insert(key, output);
            }
        }
        extra
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            #[cfg(target_os = "macos")]
            Message::OpenReadingAssistant | Message::Ask(..) => Task::none(),
            Message::FileLoaded(generation, path, result) => {
                if generation != self.load_generation {
                    return Task::none();
                }
                if prev_store::paths::canonical(&path) != prev_store::paths::canonical(&self.path) {
                    return Task::none();
                }
                self.update(Message::Loaded(result))
            }
            Message::Loaded(Ok((source, disk_id))) => {
                let preserve_unsaved = self.edit.is_dirty() && !self.edit.confirm_show_theirs;
                if preserve_unsaved {
                    // File changed on disk while the reader has unsaved edits: NEVER overwrite buffer!
                    self.edit.external_change = true;
                    return Task::none();
                }
                let anchor = self.geometry.anchor();
                let old = anchor.block.and_then(|(index, _)| self.item_key(index));
                self.content_revision += 1;
                self.items = markdown::parse(&inline_math::prepare(&source)).collect();
                self.blocks.resize_with(self.items.len(), Id::unique);
                self.edit.reset_from_disk(&source, Some(disk_id));
                self.file_edits.release();
                self.source = source;
                self.chrome.selection = None;
                self.chrome.hovered_link = None;
                let anchor = anchor.after_reload(old.as_deref(), |i| self.item_key(i));
                self.counts = (
                    self.source.split_whitespace().count(),
                    self.source.lines().count(),
                );
                self.error = None;
                self.highlights.clear();
                self.rich_show_source.clear();
                self.rich_requested.clear();
                let mut urls = Vec::new();
                image_urls(&self.items, &mut urls);
                let wanted: std::collections::HashSet<_> = urls.iter().collect();
                self.images.retain(|k, _| wanted.contains(k));
                // A reload may change images, so load them all again.
                self.images_requested.clear();
                let rich_task = self.request_all_rich();
                let restore = if let Some(place) = self.pending_place.take() {
                    self.return_to_passage(place)
                } else {
                    self.restore(anchor)
                };
                Task::batch(
                    urls.into_iter()
                        .map(|url| self.request_image(url))
                        .chain([rich_task, restore]),
                )
            }
            Message::Loaded(Err(error)) => {
                if self.edit.is_dirty() {
                    // Never erase unsaved edits when a background reload or disk
                    // read fails; flag the external change so the user can save
                    // or save a copy instead.
                    if self.edit.confirm_show_theirs {
                        self.edit.confirm_show_theirs = false;
                        self.notice = Some(error);
                    }
                    self.edit.external_change = true;
                    return Task::none();
                }
                self.source.clear();
                self.items.clear();
                self.blocks.clear();
                self.images.clear();
                self.images_requested.clear();
                self.rich.clear();
                self.rich_requested.clear();
                self.rich_show_source.clear();
                self.counts = (0, 0);
                self.highlights.clear();
                self.export = None;
                self.edit.active = false;
                self.edit.reset_from_disk("", None);
                self.error = Some(error);
                Task::none()
            }
            Message::FileChanged => {
                if self.edit.saving {
                    return Task::none();
                }
                if self.edit.is_dirty() {
                    // Do not touch buffer; show banner under edit strip (Opus Spec §4.5).
                    if file_signature(&self.path) != self.edit.disk_identity {
                        self.edit.external_change = true;
                    }
                    return Task::none();
                }
                self.load_generation += 1;
                let generation = self.load_generation;
                let expected_path = self.path.clone();
                Task::perform(read(self.path.clone()), move |result| {
                    Message::FileLoaded(
                        generation,
                        expected_path,
                        result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
                    )
                })
            }
            Message::RichReady(generation, key, output) => {
                if generation != self.load_generation {
                    return Task::none();
                }
                if self.rich_requested.remove(&key) {
                    self.rich.insert(key, output);
                }
                Task::none()
            }
            Message::ToggleMermaidSource(index) => {
                self.chrome.context = None;
                if !self.rich_show_source.remove(&index) {
                    self.rich_show_source.insert(index);
                }
                Task::none()
            }
            Message::ImageLoaded(generation, url, picture) => {
                if generation != self.load_generation {
                    return Task::none();
                }
                if !self.images_requested.contains(&url) {
                    return Task::none();
                }
                match picture {
                    Some(picture) => {
                        self.images.insert(url, picture);
                    }
                    None => {
                        self.images.remove(&url);
                    }
                }
                Task::none()
            }
            Message::LinkClicked(url) => {
                self.chrome.context = None;
                if let Some(fragment) = url.strip_prefix('#') {
                    return self.jump_to_anchor(fragment);
                }
                match local_target(&self.path, &url) {
                    Some(path) => {
                        let is_md = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            matches!(
                                e.to_ascii_lowercase().as_str(),
                                "md" | "markdown" | "mdown" | "mkd"
                            )
                        });
                        if is_md && !self.is_command_panning() {
                            let section = url.split_once('#').map(|(_, s)| s);
                            if let Some(fragment) = section
                                && path == self.path
                            {
                                return self.jump_to_anchor(fragment);
                            }
                            let follow = edit::PendingLeave::FollowLink {
                                path,
                                section: section.map(str::to_owned),
                            };
                            if self.has_unsaved_edits() {
                                self.edit.pending_leave = Some(follow);
                                return Task::none();
                            }
                            return self.perform_pending_leave(follow);
                        }
                        self.effects.push(Effect::OpenPath(path));
                        Task::none()
                    }
                    None if url.starts_with('#') => Task::none(),
                    None => Task::perform(portal::open_uri(url), Message::UriOpened),
                }
            }
            Message::Back => {
                let Some(target) = self.back.last() else {
                    // Returning to the beginning stays inside this document.
                    return self.execute_history_back();
                };
                let crosses_file = prev_store::paths::canonical(&target.path)
                    != prev_store::paths::canonical(&self.path);
                if crosses_file && self.has_unsaved_edits() {
                    self.edit.pending_leave = Some(edit::PendingLeave::HistoryBack);
                    return Task::none();
                }
                self.execute_history_back()
            }
            Message::Forward => {
                let Some(target) = self.forward.last() else {
                    return Task::none();
                };
                let crosses_file = prev_store::paths::canonical(&target.path)
                    != prev_store::paths::canonical(&self.path);
                if crosses_file && self.has_unsaved_edits() {
                    self.edit.pending_leave = Some(edit::PendingLeave::HistoryForward);
                    return Task::none();
                }
                self.execute_history_forward()
            }
            Message::JumpHistory(is_back, index) => {
                self.chrome.history_menu = None;
                let target_path = if is_back {
                    self.back.get(index).map(|e| &e.path)
                } else {
                    self.forward.get(index).map(|e| &e.path)
                };
                let Some(target_path) = target_path else {
                    return Task::none();
                };
                let crosses_file = prev_store::paths::canonical(target_path)
                    != prev_store::paths::canonical(&self.path);
                if crosses_file && self.has_unsaved_edits() {
                    self.edit.pending_leave = Some(edit::PendingLeave::JumpHistory(is_back, index));
                    return Task::none();
                }
                self.execute_jump_history(is_back, index)
            }
            Message::ToggleEdit => {
                self.chrome.context = None;
                if self.edit.active {
                    self.edit.active = false;
                    self.release_if_clean();
                    return self.sync_preview_from_buffer();
                }
                if !self.take_edit_access() {
                    return Task::none();
                }
                self.release_if_clean();
                self.edit.active = true;
                self.laser.deactivate();
                self.chrome.pan_mode = false;
                operation::focus(self.edit.editor_id.clone())
            }
            Message::SetEditPane(pane) => {
                self.edit.pane = pane;
                if pane != edit::EditPane::Source {
                    return self.sync_preview_from_buffer();
                }
                operation::focus(self.edit.editor_id.clone())
            }
            // A queued editor event from the previous view can arrive
            // after the question has appeared, just like a menu shortcut.
            Message::EditAction(_) if self.edit_sheet_id().is_some() => Task::none(),
            Message::EditAction(action) => {
                if action.is_edit() && !self.take_edit_access() {
                    return Task::none();
                }
                let changed = self.edit.perform(action);
                if changed {
                    self.release_if_clean();
                }
                if changed && self.edit.pane == edit::EditPane::Split {
                    return self.sync_preview_from_buffer();
                }
                Task::none()
            }
            Message::SaveEdit => {
                if !self.edit.is_dirty() {
                    return Task::none();
                }
                self.start_save()
            }
            Message::SaveFinished(outcome) => {
                self.edit.saving = false;
                match outcome {
                    edit::SaveOutcome::Saved {
                        saved_text,
                        identity,
                    } => {
                        // The save went through: a failed save's notice,
                        // still showing, no longer holds (wish 208).
                        if let Some(failed) = self.edit.save_failed_notice.take()
                            && self.notice.as_ref() == Some(&failed)
                        {
                            self.notice = None;
                        }
                        if self.file_edits.shared() {
                            self.file_edits.publish((saved_text.clone(), identity.clone()));
                        }
                        self.edit.saved_text = saved_text;
                        self.edit.disk_identity = Some(identity);
                        self.release_if_clean();
                        self.edit.external_change = false;
                        self.edit.last_save_failed = false;
                        self.edit.conflict_sheet = false;
                        self.edit.confirm_show_theirs = false;
                        let preview = self.sync_preview_from_buffer();
                        if self.edit.finish_leave_after_save {
                            if self.edit.is_dirty() {
                                return Task::batch([preview, self.start_save()]);
                            }
                            self.edit.finish_leave_after_save = false;
                            if let Some(leave) = self.edit.pending_leave.take() {
                                let next = self.perform_pending_leave(leave);
                                return Task::batch([preview, next]);
                            }
                        }
                        preview
                    }
                    edit::SaveOutcome::ExternalConflict => {
                        self.edit.finish_leave_after_save = false;
                        self.edit.external_change = true;
                        self.edit.last_save_failed = true;
                        self.edit.conflict_sheet = true;
                        Task::none()
                    }
                    edit::SaveOutcome::Failed(error) => {
                        self.edit.finish_leave_after_save = false;
                        self.edit.last_save_failed = true;
                        self.edit.save_failed_notice = Some(error.clone());
                        self.notice = Some(error);
                        Task::none()
                    }
                }
            }
            Message::SaveAsCopy => {
                self.edit.conflict_sheet = false;
                let stem = self
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("document");
                let ext = self
                    .path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("md");
                let suggested = format!("{stem} copy.{ext}");
                Task::perform(
                    dialog::save_file(crate::fl!("file-save-copy"), suggested),
                    Message::SaveAsCopyChosen,
                )
            }
            Message::SaveAsCopyChosen(Ok(Some(target))) => {
                // Never allow a conflict-recovery copy to overwrite the original
                // file or any alias/symlink pointing to it.
                if crate::saving::same_file(&target, &self.path) {
                    self.edit.conflict_sheet = true;
                    self.notice = Some(
                        "Choose a different filename so the other program’s copy is not overwritten."
                            .to_owned(),
                    );
                    return Task::none();
                }
                let text = self.edit.current_text();
                let original = self.path.clone();
                Task::perform(
                    crate::image::editor::spawn(move || {
                        if crate::saving::same_file(&target, &original) {
                            return edit::SaveCopyOutcome::Failed(
                                "Choose a different filename so the other program’s copy is not overwritten."
                                    .to_owned(),
                            );
                        }
                        prev_store::atomic::write_checked(&target, text.as_bytes())
                            .map(|()| edit::SaveCopyOutcome::Saved(target))
                            .unwrap_or_else(|e| edit::SaveCopyOutcome::Failed(e.to_string()))
                    }),
                    |res| {
                        Message::SaveAsCopyFinished(res.unwrap_or_else(|_| {
                            edit::SaveCopyOutcome::Failed("Save interrupted".to_owned())
                        }))
                    },
                )
            }
            Message::SaveAsCopyChosen(Ok(None)) => Task::none(),
            Message::SaveAsCopyChosen(Err(err)) => {
                self.notice = Some(err);
                Task::none()
            }
            Message::SaveAsCopyFinished(outcome) => {
                match outcome {
                    edit::SaveCopyOutcome::Saved(target) => {
                        self.notice = Some(format!("Saved copy to {}", target.display()));
                    }
                    edit::SaveCopyOutcome::Cancelled => {}
                    edit::SaveCopyOutcome::Failed(err) => {
                        self.notice = Some(err);
                    }
                }
                Task::none()
            }
            Message::ShowTheirVersion(confirmed) => {
                if !confirmed && self.edit.is_dirty() {
                    self.edit.confirm_show_theirs = true;
                    return Task::none();
                }
                self.edit.confirm_show_theirs = true;
                self.edit.conflict_sheet = false;
                self.edit.external_change = false;
                self.load_generation += 1;
                let generation = self.load_generation;
                let expected_path = self.path.clone();
                Task::perform(read(self.path.clone()), move |result| {
                    Message::FileLoaded(
                        generation,
                        expected_path,
                        result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
                    )
                })
            }
            Message::KeepEditing => {
                self.edit.external_change = false;
                self.edit.confirm_show_theirs = false;
                Task::none()
            }
            Message::DismissConflict => {
                self.edit.conflict_sheet = false;
                self.edit.confirm_show_theirs = false;
                Task::none()
            }
            Message::LeaveDecision(choice) => {
                let Some(pending) = self.edit.pending_leave.clone() else {
                    return Task::none();
                };
                match choice {
                    LeaveChoice::Cancel => {
                        self.edit.pending_leave = None;
                        self.edit.finish_leave_after_save = false;
                        Task::none()
                    }
                    LeaveChoice::DontSave => {
                        self.edit.pending_leave = None;
                        self.edit.finish_leave_after_save = false;
                        if matches!(pending, edit::PendingLeave::Close) {
                            self.edit.discarded_for_close = true;
                            self.edit.last_save_failed = false;
                            self.edit.external_change = false;
                        }
                        self.perform_pending_leave(pending)
                    }
                    LeaveChoice::Save => {
                        self.edit.finish_leave_after_save = true;
                        self.start_save()
                    }
                }
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::UriOpened(result) => {
                self.notice = result.err();
                Task::none()
            }
            Message::Paper(mode) => {
                self.paper = mode;
                Task::none()
            }
            Message::LinkScrolling => {
                if self.split_active && !self.edit.active {
                    self.reading.linked.enabled ^= true;
                }
                Task::none()
            }
            Message::SplitScrolled(viewport) => self.follow_split(1, viewport),
            Message::Reading(control) => {
                if control.opens_panel() {
                    self.open_menu.close();
                }
                self.reading.update(control).map(Message::Reading)
            }
            Message::ZoomIn => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, true))
            }
            Message::ZoomOut => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, false))
            }
            Message::ToggleFullWidth => {
                let anchor = self.geometry.anchor();
                self.full_width = !self.full_width;
                self.restore(anchor)
            }
            Message::ActualSize => {
                self.chrome.context = None;
                self.set_font(NORMAL_SIZE)
            }
            Message::TextSizeBegin
            | Message::TextSizeInput(_)
            | Message::TextSizeCommit
            | Message::TextSizeCancel
            | Message::More(_)
            | Message::Outline
            | Message::JumpTo(_)
            | Message::Scrolled(_)
            | Message::Measured(_)
            | Message::Restore(_, _)
            | Message::FocusSearch
            | Message::DismissSearch
            | Message::SearchFocusChanged(_)
            | Message::Name(_)
            | Message::CopySource
            | Message::CopyBlock(_)
            | Message::HoverCode(_)
            | Message::Copied(_)
            | Message::Context(_)
            | Message::LinkContext(_)
            | Message::CodeContext(_)
            | Message::RichContext { .. }
            | Message::LinkHovered(_, _)
            | Message::CopyLink(_)
            | Message::TextSelected(_)
            | Message::RightClickWord { .. }
            | Message::SearchSelected
            | Message::CopySelected
            | Message::PillCopy
            | Message::PillCopiedDone(_)
            | Message::TogglePan
            | Message::SetPanMode(_)
            | Message::PanBy(_, _)
            | Message::HistoryMenu(_)
            | Message::Tips(_) => self.update_chrome(message),
            #[cfg(target_os = "macos")]
            Message::LookUpSelected => self.look_up_selected(),
            #[cfg(target_os = "macos")]
            Message::LookUpWord(word) => self.look_up_word(&word),
            Message::SearchWebSelected => {
                self.chrome.context = None;
                let url = self
                    .chrome
                    .selection
                    .as_ref()
                    .and_then(|sel| crate::portal::web_search_url(&sel.text));
                match url {
                    Some(url) => Task::perform(portal::open_uri(url), Message::UriOpened),
                    None => Task::none(),
                }
            }
            #[cfg(target_os = "macos")]
            Message::RenameInput(_)
            | Message::Rename
            | Message::Renamed(..)
            | Message::RevealFile => self.update_name(message),
            #[cfg(target_os = "macos")]
            Message::Share => {
                self.chrome.context = None;
                self.chrome.more = false;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::BarPressed => Task::none(),
            Message::SearchChanged(query) => {
                let current = (!query.trim().is_empty()).then_some(0);
                // Typing more of a word keeps the first match where it was;
                // only a match that newly becomes current draws its focus.
                if current.is_some() && self.current.is_none() {
                    self.focused_at = Some(std::time::Instant::now());
                }
                self.current = current;
                self.query = query;
                self.reveal()
            }
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::SearchReturn { previous } => {
                if self.search_accepts_return() {
                    self.step_match(if previous { -1 } else { 1 })
                } else {
                    Task::none()
                }
            }
            Message::Reveal(Some(y)) => operation::scroll_to(
                self.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: 0.0, y },
            ),
            Message::Reveal(None) => Task::none(),
            Message::ToggleInspector => {
                self.inspector = !self.inspector;
                Task::none()
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::StartScreen
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow
            | Message::ToggleAssistant
            | Message::Side(_) => Task::none(),
            Message::Export => {
                self.chrome.more = false;
                if self.edit.is_dirty() || self.edit.active {
                    let _ = self.sync_preview_from_buffer();
                }
                if !self.has_content() {
                    return Task::none();
                }
                self.export_height = self.measure().unwrap_or(0.0);
                let choice = self.export.get_or_insert_with(|| ExportChoice {
                    format: "png".to_owned(),
                    quality: crate::image::editor::DEFAULT_QUALITY_CHOICE.to_owned(),
                    size: PICTURE_SIZES[1].0.to_owned(),
                    open: false,
                });
                choice.open = true;
                Task::none()
            }
            Message::ExportFormat(format) => {
                if let Some(choice) = &mut self.export {
                    choice.format = format.to_owned();
                }
                Task::none()
            }
            Message::ExportQuality(quality) => {
                if let Some(choice) = &mut self.export {
                    choice.quality = quality.to_owned();
                }
                Task::none()
            }
            Message::ExportSize(size) => {
                if let Some(choice) = &mut self.export {
                    choice.size = size.to_owned();
                }
                Task::none()
            }
            Message::ExportCancel => {
                if let Some(choice) = &mut self.export {
                    choice.open = false;
                }
                Task::none()
            }
            Message::ExportChoose => {
                let Some(choice) = &mut self.export else {
                    return Task::none();
                };
                choice.open = false;
                let name = crate::image::editor::export_name(&self.path, &choice.format);
                Task::perform(
                    dialog::save_file(crate::fl!("export-title"), name),
                    Message::ExportTarget,
                )
            }
            Message::ExportTarget(Ok(Some(target))) => self.export_to(target),
            Message::ExportTarget(Ok(None)) => Task::none(),
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(result) => {
                self.notice = Some(match result {
                    Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
                    Err(error) => error,
                });
                Task::none()
            }
            Message::ExportMenu(open) => {
                self.export_menu = open;
                Task::none()
            }
            Message::Print => {
                self.chrome.more = false;
                self.chrome.context = None;
                self.print()
            }
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::DragTitle => {
                if self.chrome.name.is_none() && self.path.exists() {
                    let disk_mismatch = self
                        .edit
                        .disk_identity
                        .as_ref()
                        .is_some_and(|id| file_signature(&self.path).as_ref() != Some(id));
                    if self.has_unsaved_edits()
                        || self.is_saving()
                        || self.save_failed()
                        || disk_mismatch
                    {
                        self.notice =
                            Some("Save your edits before dragging this file.".into());
                    } else if crate::drag::start(crate::drag::file_data(&self.path), None, false) {
                        self.drag_started = true;
                    } else {
                        self.notice = Some(crate::fl!("drag-start-failed"));
                    }
                }
                Task::none()
            }
            Message::ToggleSplitView => {
                self.chrome.context = None;
                if self.edit.active {
                    let next = if self.edit.pane == edit::EditPane::Split {
                        edit::EditPane::Source
                    } else {
                        edit::EditPane::Split
                    };
                    return self.update(Message::SetEditPane(next));
                }
                self.split_active = !self.split_active;
                if !self.split_active {
                    self.reading.linked = Default::default();
                    self.split_positions = [None; 2];
                    self.reading.pane = Default::default();
                    self.split_drag_start = None;
                }
                Task::none()
            }
            Message::ToggleSplitOrientation(orientation) => {
                if self.split_on() && self.split_orientation == orientation {
                    return self.update(Message::ToggleSplitView);
                }
                self.chrome.context = None;
                self.split_orientation = orientation;
                if self.edit.active {
                    return self.update(Message::SetEditPane(edit::EditPane::Split));
                }
                self.split_active = true;
                Task::none()
            }
            Message::SetSplitOrientation(orientation) => {
                self.split_orientation = orientation;
                Task::none()
            }
            Message::SplitResized(drag) => {
                match drag {
                    Drag::Started => {
                        self.split_drag_start = Some(self.split_ratio);
                    }
                    Drag::Moved(delta) => {
                        let start = self.split_drag_start.unwrap_or(self.split_ratio);
                        let bounds = self.split_viewport_bounds.get();
                        let total = match self.split_orientation {
                            prev_store::settings::SplitOrientation::Vertical => {
                                bounds.width.max(400.0)
                            }
                            prev_store::settings::SplitOrientation::Horizontal => {
                                bounds.height.max(300.0)
                            }
                        };
                        self.split_ratio = (start + delta / total).clamp(0.25, 0.75);
                    }
                    Drag::Ended => {
                        self.split_drag_start = None;
                    }
                }
                Task::none()
            }
            Message::Laser(event) => {
                self.open_menu.close();
                self.chrome.context = None;
                if self.edit.active
                    && matches!(
                        event,
                        crate::pdf::window::laser::Event::Toggle
                            | crate::pdf::window::laser::Event::Button
                            | crate::pdf::window::laser::Event::SetActive(true)
                    )
                {
                    return Task::none();
                }
                self.laser.apply(event);
                Task::none()
            }
            Message::EscapeDismiss(inner) => {
                self.escape_handled = true;
                self.update(*inner)
            }
            Message::OpenMenu(event) => {
                if event.opens_root() {
                    self.reading.close_panel();
                }
                if let Some(request) = self.open_menu.apply(event) {
                    self.chrome.more = false;
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
            Message::OpenFileRequest(_) => Task::none(),
        }
    }

    /// Moves to the next or previous match, going round at the ends.
    fn step_match(&mut self, step: isize) -> Task<Message> {
        let found = self.found.get();
        if found == 0 {
            return Task::none();
        }
        let current = self.current.unwrap_or(0) as isize;
        let next = Some((current + step).rem_euclid(found as isize) as usize);
        if next != self.current {
            self.focused_at = Some(std::time::Instant::now());
        }
        self.current = next;
        self.reveal()
    }

    /// Whether the current match is still drawing its focus in.
    pub fn find_focusing(&self, now: std::time::Instant) -> bool {
        self.current.is_some()
            && self.focused_at.is_some_and(|since| {
                now.saturating_duration_since(since) < bar::find_marks::FOCUS_TIME
            })
            && !crate::ui::motion::reduced()
    }

    /// Scrolls the current match into view, once the document is laid out
    /// with it marked.
    fn reveal(&self) -> Task<Message> {
        if self.current.is_none() {
            return Task::none();
        }
        iced::advanced::widget::operate(find::Reveal::new(self.scroll_id.clone()))
            .map(Message::Reveal)
    }

    /// How far down the page is scrolled, for its tab to be shown at the
    /// same place in another window (wish 144).
    pub fn scroll_place(&self) -> f32 {
        self.geometry.y
    }

    /// Re-measure and restore the top paragraph after a split changes width.
    pub fn preserve_reading_position(&self) -> Task<Message> {
        self.restore(self.geometry.anchor())
    }

    /// As if the page had been scrolled to `y`; for the app's tests.
    #[doc(hidden)]
    pub fn scrolled_to(&mut self, y: f32) {
        self.geometry.y = y;
    }

    /// Scrolls back to `y`, once the page is in another window.
    pub fn return_to(&self, y: f32) -> Task<Message> {
        self.to_y(y)
    }

    pub fn overflow_shown(&self) -> bool {
        self.chrome.more
    }

    pub fn dismiss_overflow(&mut self) {
        self.chrome.more = false;
        self.chrome.context = None;
    }

    pub fn context_open(&self) -> bool {
        self.chrome.context.is_some()
    }

    pub fn tips_open(&self) -> bool {
        self.chrome.tips
    }

    /// Whether the search field is showing, and whether it has keyboard focus.
    pub fn search_state(&self) -> (bool, bool) {
        (self.chrome.search, self.chrome.search_focused)
    }

    pub fn set_modifiers(&mut self, modifiers: iced::keyboard::Modifiers) {
        self.chrome.modifiers = modifiers;
    }

    pub fn is_command_panning(&self) -> bool {
        // Leave Control-Command (Look Up) and Option-Command shortcuts alone.
        let keys = self.chrome.modifiers;
        keys.command() && !keys.control() && !keys.alt()
    }

    pub fn has_selection(&self) -> bool {
        self.chrome.selection.is_some()
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.chrome.selection.as_ref().map(|s| s.text.as_str())
    }

    pub fn has_headings(&self) -> bool {
        self.headings().next().is_some()
    }

    pub fn has_content(&self) -> bool {
        !self.items.is_empty()
            || ((self.edit.active || self.edit.is_dirty())
                && !self.edit.current_text().trim().is_empty())
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if self.edit_sheet_id().is_some() {
            return Some(Task::none());
        }
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            Action::FitWidth => self.update(Message::ToggleFullWidth),
            // The search so far chosen, so typing replaces it.
            Action::Find => self.update(Message::FocusSearch),
            Action::Copy if self.chrome.selection.is_some() => self.update(Message::CopySelected),
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::HideSidebar => self.hide_outline(),
            Action::Contents if self.has_headings() => self.update(Message::Outline),
            Action::Back => self.update(Message::Back),
            Action::Forward => self.update(Message::Forward),
            Action::EditMarkdown => self.update(Message::ToggleEdit),
            Action::Save if self.edit.active || self.edit.is_dirty() => {
                self.update(Message::SaveEdit)
            }
            Action::Undo if self.edit.active && self.edit.can_undo() => {
                if !self.take_edit_access() {
                    return Some(Task::none());
                }
                self.edit.undo();
                self.release_if_clean();
                if self.edit.pane == edit::EditPane::Split {
                    self.sync_preview_from_buffer()
                } else {
                    Task::none()
                }
            }
            Action::Redo if self.edit.active && self.edit.can_redo() => {
                if !self.take_edit_access() {
                    return Some(Task::none());
                }
                self.edit.redo();
                self.release_if_clean();
                if self.edit.pane == edit::EditPane::Split {
                    self.sync_preview_from_buffer()
                } else {
                    Task::none()
                }
            }
            Action::Inspector => self.update(Message::ToggleInspector),
            #[cfg(target_os = "macos")]
            Action::Rename => self.update(Message::Name(true)),
            #[cfg(target_os = "macos")]
            Action::RevealInFinder => self.update(Message::RevealFile),
            Action::Tips => self.update(Message::Tips(true)),
            Action::ToggleSplitView => self.update(Message::ToggleSplitView),
            Action::Paper(mode) => self.update(Message::Paper(mode)),
            Action::LinkScrolling if self.split_active => self.update(Message::LinkScrolling),
            Action::Pointer(hand) => self.update(Message::SetPanMode(hand)),
            Action::ReadingWidth(full) if full != self.full_width => {
                self.update(Message::ToggleFullWidth)
            }
            Action::LaserPointer if !self.edit.active => {
                self.update(Message::Laser(crate::pdf::window::laser::Event::Toggle))
            }
            Action::Export => self.update(Message::Export),
            Action::Print => self.update(Message::Print),
            // Frontmost popovers/sheets dismiss one step per Escape press.
            Action::Escape if self.reading.split_options => {
                self.reading.split_options = false;
                Task::none()
            }
            Action::Escape if self.laser.options_open => self.update(Message::Laser(
                crate::pdf::window::laser::Event::CloseOptions,
            )),
            Action::Escape if self.laser.active => self.update(Message::Laser(
                crate::pdf::window::laser::Event::SetActive(false),
            )),
            Action::Escape if self.chrome.tips => self.update(Message::Tips(false)),
            Action::Escape if self.export_open() => self.update(Message::ExportCancel),
            Action::Escape if self.selection_pill_visible() => {
                self.chrome.pill_dismissed = true;
                Task::none()
            }
            Action::Escape if self.chrome.selection.is_some() => {
                self.chrome.selection = None;
                Task::none()
            }
            Action::Escape if self.inspector => {
                self.inspector = false;
                Task::none()
            }
            Action::Escape if self.chrome.font_draft.is_some() => {
                self.update(Message::TextSizeCancel)
            }
            Action::Escape if self.chrome.outline_overlay => self.update(Message::Outline),
            Action::Escape if self.chrome.search || !self.query.is_empty() => {
                self.update(Message::DismissSearch)
            }
            _ => return None,
        };
        Some(task)
    }

    fn request_image(&mut self, url: String) -> Task<Message> {
        if !self.images_requested.insert(url.clone()) {
            return Task::none();
        }
        let Some(path) = local_target(&self.path, &url) else {
            return Task::none();
        };
        let (sender, receiver) = oneshot::channel();
        std::thread::spawn(move || {
            let _ = sender.send(load_image(path));
        });
        let generation = self.load_generation;
        Task::perform(receiver, move |picture| {
            Message::ImageLoaded(generation, url, picture.ok().flatten())
        })
    }

    pub fn tab_strip_visible(&self) -> bool {
        true
    }

    /// True while a modal sheet, export dialog, or popover owns pointer input
    /// and the top bar must not initiate window moves.
    pub fn blocks_title_bar_drag(&self) -> bool {
        self.blocks_split_command(false)
    }

    /// A choice in the open Split View group may adjust its own panes.
    /// Every other sheet, prompt and menu still blocks the change.
    pub fn blocks_split_command(&self, from_split: bool) -> bool {
        if self.reading.split_options && !from_split {
            return true;
        }
        self.laser.options_open
            || (self.chrome.more && !(from_split && self.reading.open_panel() == Some(crate::ui::reading::controls::Panel::Split)))
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.edit_sheet_id().is_some()
            || self.chrome.tips
            || self.export_open()
    }

    pub fn view(&self, theme: &Theme) -> Element<'_, Message> {
        self.view_with(theme, None, None, 1040.)
    }

    pub fn view_with<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        self.view_with_companion(theme, side, strip, width, None)
    }

    pub fn view_with_companion<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let overlay_open = self.reading.split_options || self.laser.options_open
            || self.chrome.more
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.edit_sheet_id().is_some()
            || self.chrome.tips;
        component::with_tooltips_suppressed(overlay_open, || {
            self.view_with_inner(theme, side, strip, width, companion)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let inspector_width = self.inspector_width.value.min(width * 0.55);
        let body_width = if self.inspector {
            width - inspector_width
        } else {
            width
        };
        // The alternate paper is scoped to the reading panes. Keep chrome,
        // the source editor, exported pictures and print on the app theme.
        *self.theme.borrow_mut() = Some(theme.clone());
        let paper_theme =
            (self.paper != crate::pdf::PaperMode::Original).then(|| self.paper_theme(theme));
        let page_theme = paper_theme.as_ref().unwrap_or(theme);
        let reading_body: Element<'_, Message> = match &self.error {
            Some(error) => container(component::empty_state(
                Icon::Error,
                crate::fl!("markdown-read-failed"),
                error.as_str(),
            ))
            .width(Fill)
            .height(Fill)
            .style(bar::paper)
            .into(),
            None if self.split_active => {
                let width = self.reading_page_width(body_width);
                let (primary, secondary) =
                    if self.split_orientation == prev_store::settings::SplitOrientation::Vertical {
                        let usable = (width - ui::resize::HANDLE_WIDTH).max(0.);
                        self.reading.pane.order(
                            (usable * self.split_ratio).max(220.),
                            (usable * (1. - self.split_ratio)).max(220.),
                        )
                    } else {
                        (width, width)
                    };
                let split_pane = self.split_controls.view(
                    [
                        self.document(page_theme, primary),
                        self.split_document(page_theme, secondary),
                    ],
                    self.reading.pane,
                    self.split_orientation,
                    self.split_ratio,
                    Message::SplitResized,
                    None,
                );
                ui::probe::probe(split_pane, &self.split_viewport_bounds)
            }
            None => self.document(page_theme, companion.as_ref().map_or(body_width, |c| c.primary_width(body_width))),
        };
        #[cfg(target_os = "macos")]
        let reading_body = ui::probe::probe(reading_body, &self.split_viewport_bounds);
        #[cfg(target_os = "macos")]
        let reading_body: Element<'_, Message> = ui::bound::Bound::new((), reading_body)
            .observe(move |event, cursor, bounds| {
                // AppKit emits a synthetic Command-wheel only where pinch is
                // armed. Route a locked pinch to the notice, even over Laser.
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { .. })
                ) {
                    winit::platform::pinch::set_zooms(
                        self.reading.locks.zoom && cursor.is_over(bounds),
                    );
                }
                None
            })
            .into();
        let reading_body: Element<'_, Message> = match paper_theme {
            Some(theme) => iced::widget::themer(Some(theme), reading_body).into(),
            None => reading_body,
        };
        let laser_paused = self.reading.split_options || self.laser.options_open
            || self.chrome.more
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.chrome.tips
            || self.export_open();
        let reading_body: Element<'_, Message> = if self.laser.active && !self.edit.active {
            let bars = if self.active_split().is_some() {
                Vec::new()
            } else {
                crate::pdf::window::laser::bars(&[&self.doc_bars])
            };
            let stacked: Element<'_, Message> = iced::widget::stack![
                reading_body,
                crate::pdf::window::laser::overlay_with_pinch_zoom(
                    &self.laser,
                    laser_paused,
                    self.reading.locks.zoom,
                    bars.clone(),
                    self.split_active.then_some(&self.split_controls),
                )
                    .map(Message::Laser),
            ]
            .width(Fill)
            .height(Fill)
            .into();
            let bars = if laser_paused { Vec::new() } else { bars };
            crate::pdf::window::laser::veil(
                stacked,
                !laser_paused,
                bars,
                &self.laser,
                self.split_active.then_some(&self.split_controls),
            )
        } else {
            reading_body
        };
        let reading_body = match companion {
            Some(c) => c.view(reading_body, Message::Side),
            None => reading_body,
        };
        let around = u8::from(self.inspector) << 1 | u8::from(side.is_some()) << 2;
        let body = self.with_outline(reading_body, body_width, around);
        let bar = self.toolbar(width, strip.is_some());
        let mut window = iced::widget::column![bar];
        if let Some(strip) = strip {
            window = window.push(strip);
        }
        if self.edit.active {
            window = window.push(self.edit_strip(width));
        }
        if self.edit.external_change {
            window = window.push(self.external_change_banner());
        }
        let body: Element<'_, Message> = if self.edit.active {
            self.edit_body(theme, body_width)
        } else {
            body
        };
        let mut contents = iced::widget::row![body].height(Fill);
        let inspector = self.inspector.then(|| {
            chrome_style::sheet(
                crate::fl!("markdown-inspector"),
                self.inspector_view(),
                inspector_width,
                Message::ToggleInspector,
                Message::InspectorResized,
            )
        });
        contents = contents
            .push(ui::fade::slot(inspector, ui::fade::Look::FROM_RIGHT).settled())
            .push(ui::fade::slot(side, ui::fade::Look::FROM_RIGHT).settled());
        let page = container(window.push(contents))
            .width(Fill)
            .height(Fill)
            .style(bar::paper);
        let page: Element<'_, Message> = match &self.notice {
            Some(notice) => component::snackbar(page, notice, Message::DismissNotice),
            None => page.into(),
        };
        let page = self.with_edit_sheets(page);
        let full = || Element::from(iced::widget::space().width(Fill).height(Fill));
        let tips = self.chrome.tips.then(|| self.with_tips(full()));
        let export = self
            .export
            .as_ref()
            .filter(|choice| choice.open)
            .map(|choice| self.export_dialog(full(), choice));
        iced::widget::stack![
            page,
            ui::fade::slot(tips, ui::fade::Look::DIALOG),
            ui::fade::slot(export, ui::fade::Look::DIALOG),
        ]
        .into()
    }

    pub fn export_open(&self) -> bool {
        self.export.as_ref().is_some_and(|choice| choice.open)
    }

    fn export_dialog<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let (width, height) = self.picture_size(picture_scale(&choice.size));
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                sizes: Some(ui::export::Sizes {
                    options: PICTURE_SIZES,
                    chosen: &choice.size,
                    note: crate::fl!(
                        "markdown-export-size",
                        width = (width as u32),
                        height = (height as u32)
                    ),
                }),
                svg: None,
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    /// The picture's size in pixels at `scale`, scaled down to the longest
    /// side a picture may have.
    fn picture_size(&self, scale: f32) -> (f32, f32) {
        let scale = fitting_scale(self.export_height, scale);
        (
            (MAX_WIDTH * self.zoom() * scale).round(),
            (self.export_height * scale).round(),
        )
    }

    /// The document as the picture draws it: the page at its full width
    /// on the page color, without matches marked.
    fn picture_page<'a>(
        &'a self,
        theme: &Theme,
        extra_rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    ) -> Element<'a, Message> {
        container(self.rendered_with(
            theme,
            "",
            &self.picture_found,
            MAX_WIDTH * self.zoom() - 80.,
            Some(extra_rich),
        ))
        .width(MAX_WIDTH * self.zoom())
        .padding([32, 40])
        .style(style::surface)
        .into()
    }

    /// How tall the picture is, in points.
    fn measure(&self) -> Option<f32> {
        let theme = self.theme.borrow().clone()?;
        let dark = ui::Scheme::of(&theme).dark;
        let extra = self.missing_rich_sync(dark);
        let renderer = picture_renderer()?;
        let mut page = self.picture_page(&theme, &extra);
        Some(laid_out_height(
            &mut page,
            &renderer,
            MAX_WIDTH * self.zoom(),
        ))
    }

    /// Prints the document, drawn on pages of paper.
    fn print(&mut self) -> Task<Message> {
        if self.edit.is_dirty() || self.edit.active {
            let _ = self.sync_preview_from_buffer();
        }
        if self.items.is_empty() {
            return Task::none();
        }
        match self.printout() {
            Ok((printout, title)) => Task::perform(printout.print(title), Message::PrintFinished),
            Err(error) => {
                self.notice = Some(error);
                Task::none()
            }
        }
    }

    /// The document drawn on pages of paper, with the name the print
    /// queue shows.
    pub fn printout(&self) -> Result<(print::Printout, String), String> {
        let title = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((self.draw_printout()?, title))
    }

    /// The document as printed: `width` pixels wide on the paper's white,
    /// without matches marked.
    fn print_page<'a>(
        &'a self,
        theme: &Theme,
        width: f32,
        extra_rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    ) -> Element<'a, Message> {
        container(self.rendered_with(theme, "", &self.picture_found, width, Some(extra_rich)))
            .width(width)
            .into()
    }

    /// The document drawn on pages within the paper's margins, a page at
    /// a time, each ending between lines. It is drawn light, in the
    /// window's accent, whatever the window's theme.
    fn draw_printout(&self) -> Result<print::Printout, String> {
        use iced::advanced::Renderer as _;
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let scheme = ui::Scheme::of(&theme);
        let theme = if scheme.dark {
            ui::scheme::theme("prev".to_owned(), scheme.primary, false, true)
        } else {
            theme
        };
        let scheme = ui::Scheme::of(&theme);
        let extra = self.missing_rich_sync(false);
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let paper = print::paper();
        let width = (paper.width - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL;
        let height = laid_out_height(
            &mut self.print_page(&theme, width, &extra),
            &renderer,
            width,
        );
        let scale = print::DOTS_PER_PIXEL;
        let dots_wide = (width * scale).round() as u32;
        let row_bytes = dots_wide as usize * 4;
        let total = (height * scale).ceil() as usize;
        let page_rows = ((paper.height - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL * scale)
            .floor() as usize;
        // How far down a page's top may start, past blank rows.
        let lead_room = page_rows / 8;
        // Pages end at gaps two pixels tall or more, as between lines.
        let gap = (2.0 * scale).round() as usize;
        let mut ui = iced_runtime::UserInterface::build(
            self.print_page(&theme, width, &extra),
            iced::Size::new(width, height),
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let style = iced::advanced::renderer::Style {
            text_color: scheme.on_surface,
        };
        let mut found = Pictures(Vec::new());
        ui.operate(&renderer, &mut found);
        // In rows of dots; one taller than a page is cut wherever it must.
        let pictures: Vec<std::ops::Range<usize>> = found
            .0
            .iter()
            .map(|&(above, below)| {
                (above * scale).floor() as usize..(below * scale).ceil() as usize
            })
            .filter(|picture| picture.len() <= page_rows)
            .collect();
        let printout = print::Printout::new();
        let mut top = 0;
        while top < total {
            let rows = (page_rows + lead_room).min(total - top);
            // A page starts past blank rows, up to a picture's top.
            let to_picture = pictures
                .iter()
                .filter(|picture| picture.end > top)
                .map(|picture| picture.start.saturating_sub(top))
                .min()
                .unwrap_or(rows);
            renderer.with_translation(iced::Vector::new(0.0, -(top as f32) / scale), |renderer| {
                ui.draw(renderer, &theme, &style, iced::mouse::Cursor::Unavailable);
            });
            let pixels = renderer.screenshot(
                iced::Size::new(dots_wide, rows as u32),
                scale,
                iced::Color::WHITE,
            );
            let lead = print::plain_rows(
                &pixels,
                dots_wide as usize,
                lead_room.min(rows).min(to_picture),
            );
            let left = total - top - lead;
            if left == 0 {
                break;
            }
            let end = if left <= page_rows {
                left
            } else {
                let start = top + lead;
                let on_page: Vec<std::ops::Range<usize>> = pictures
                    .iter()
                    .filter(|picture| picture.end > start && picture.start < start + page_rows)
                    .map(|picture| picture.start.saturating_sub(start)..picture.end - start)
                    .collect();
                print::page_end(
                    &pixels[lead * row_bytes..],
                    dots_wide as usize,
                    page_rows,
                    gap,
                    &on_page,
                )
            };
            let picture = prev_pdf::engine::Bitmap {
                width: dots_wide,
                height: end as u32,
                pixels: pixels[lead * row_bytes..(lead + end) * row_bytes].to_vec(),
            };
            let page_top = paper.height - print::MARGIN;
            let tall = end as f32 / scale * print::POINTS_PER_PIXEL;
            printout.add(print::Page {
                picture,
                size: paper,
                place: prev_pdf::geometry::Rect::new(
                    print::MARGIN,
                    page_top - tall,
                    paper.width - print::MARGIN,
                    page_top,
                ),
            });
            top += lead + end;
        }
        // Text is drawn from paragraphs the interface owns, so it lives
        // until the last page is taken.
        drop(ui);
        Ok(printout)
    }

    /// Draws the document into a picture and saves it at `target`.
    fn export_to(&mut self, target: PathBuf) -> Task<Message> {
        // Never allow a raster image export to overwrite the editable Markdown source.
        let same_path =
            prev_store::paths::canonical(&target) == prev_store::paths::canonical(&self.path);
        let same_id = prev_store::atomic::FileIdentity::of_path(&target)
            .ok()
            .zip(prev_store::atomic::FileIdentity::of_path(&self.path).ok())
            .is_some_and(|(a, b)| a == b);
        if same_path || same_id {
            self.notice = Some(
                "Choose a different file name so your Markdown file is not replaced by an image."
                    .to_owned(),
            );
            return Task::none();
        }
        let Some(choice) = self.export.clone() else {
            return Task::none();
        };
        let Some(format) = crate::image::editor::format_for_choice(&choice.format, &choice.quality)
        else {
            return Task::none();
        };
        if self.edit.is_dirty() || self.edit.active {
            let _ = self.sync_preview_from_buffer();
        }
        let frame = match self.draw_picture(picture_scale(&choice.size)) {
            Ok(frame) => frame,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let original = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || {
                crate::image::editor::export(&original, &frame, &target, format).map(|()| target)
            }),
            |result| {
                Message::Exported(result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))))
            },
        )
    }

    fn draw_picture(&self, scale: f32) -> Result<prev_image::decode::Frame, String> {
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let dark = ui::Scheme::of(&theme).dark;
        let extra = self.missing_rich_sync(dark);
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let width = MAX_WIDTH * self.zoom();
        let height = laid_out_height(&mut self.picture_page(&theme, &extra), &renderer, width);
        let scale = fitting_scale(height, scale);
        let bounds = iced::Size::new(width, height);
        let mut ui = iced_runtime::UserInterface::build(
            self.picture_page(&theme, &extra),
            bounds,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let scheme = ui::Scheme::of(&theme);
        ui.draw(
            &mut renderer,
            &theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let size = iced::Size::new(
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        );
        // Text is drawn from paragraphs the interface owns, so it must still
        // be alive when the picture is taken.
        let pixels = renderer.screenshot(size, scale, scheme.surface);
        drop(ui);
        Ok(prev_image::decode::Frame {
            width: size.width,
            height: size.height,
            pixels,
            delay: Duration::ZERO,
        })
    }

    /// The rendered document, with the matches of `query` marked.
    fn rendered<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a Cell<usize>,
        width: f32,
    ) -> Element<'a, Message> {
        self.rendered_with(theme, query, found, width, None)
    }

    fn rendered_with<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a Cell<usize>,
        width: f32,
        extra_rich: Option<&'a HashMap<rich::RichKey, rich::RichOutput>>,
    ) -> Element<'a, Message> {
        let scheme = ui::Scheme::of(theme);
        let interactive = std::ptr::eq(found, &self.found);
        let viewer = Viewer {
            images: &self.images,
            rich: &self.rich,
            extra_rich,
            rich_show_source: &self.rich_show_source,
            finder: find::Finder::new(
                query,
                self.current,
                found,
                find::Look::new(
                    theme,
                    bar::find_marks::focus(
                        self.focused_at,
                        std::time::Instant::now(),
                        crate::ui::motion::reduced(),
                    ),
                ),
            ),
            highlights: &self.highlights,
            dark: scheme.dark,
            font_size: self.font_size,
            zoom: self.zoom(),
            foreground: reading_text(theme),
            title: bar::title(theme),
            table_width: width,
            table_header: false,
            match_ink: bar::search_match_ink(theme),
            code_hover: interactive.then_some(self.chrome.hover_code).flatten(),
            copied: interactive && self.chrome.copied_code,
            code_index: std::rc::Rc::new(Cell::new(0)),
            text_index: std::rc::Rc::new(Cell::new(0)),
            selected: interactive
                .then_some(self.chrome.selection.as_ref())
                .flatten(),
            hovered_link: interactive
                .then_some(self.chrome.hovered_link.as_ref())
                .flatten(),
            selection_fill: bar::selection_fill(theme),
            interactive,
        };
        let preferences = settings(theme, f32::from(self.font_size));
        if std::ptr::eq(found, &self.found) {
            column(
                self.items
                    .iter()
                    .zip(&self.blocks)
                    .enumerate()
                    .map(|(i, (item, id))| {
                        let block = if query.is_empty()
                            && let markdown::Item::Paragraph(text) = item
                        {
                            // Reserve the same selection index on cache hits and misses.
                            // Search counts matches while building, so live queries bypass the cache.
                            let index = viewer.next_text_block();
                            let key = (
                                id,
                                self.content_revision,
                                index,
                                width.to_bits(),
                                self.font_size,
                                self.paper,
                                [
                                    viewer.foreground.into_rgba8(),
                                    viewer.selection_fill.into_rgba8(),
                                    theme.palette().primary.into_rgba8(),
                                    code_fill(theme).into_rgba8(),
                                    chrome_style::link(theme).into_rgba8(),
                                ],
                                viewer
                                    .selected
                                    .filter(|s| s.block == index)
                                    .map(|s| s.range.clone()),
                                viewer.hovered_link.filter(|(at, _)| *at == index),
                            );
                            let mut paragraph = viewer.nested();
                            paragraph.text_index = std::rc::Rc::new(Cell::new(index));
                            iced::widget::lazy(key, move |_| -> Element<'static, Message> {
                                paragraph.text_index.set(index);
                                paragraph.text(
                                    &text.spans(preferences.style),
                                    preferences.text_size,
                                    None,
                                )
                            })
                            .into()
                        } else {
                            markdown::item(&viewer, preferences, item, i)
                        };
                        container(block).id(id.clone()).width(Fill).into()
                    }),
            )
            .spacing(preferences.spacing.0)
            .into()
        } else {
            markdown::view_with(&self.items, preferences, &viewer)
        }
    }

    fn paper_theme(&self, theme: &Theme) -> Theme {
        let seed = ui::Scheme::of(theme).primary;
        if let Some((known, paper)) = self.paper_theme.borrow().as_ref()
            && *known == seed
        {
            return paper.clone();
        }
        let paper = ui::scheme::theme("Reading".into(), seed, true, true);
        self.paper_theme.replace(Some((seed, paper.clone())));
        paper
    }

    fn page_style(&self, theme: &Theme) -> container::Style {
        paper_style(self.paper, theme)
    }
    fn follow_split(&mut self, source: usize, viewport: scrollable::Viewport) -> Task<Message> {
        if !self.split_active || self.edit.active {
            return Task::none();
        }
        let y = viewport.absolute_offset().y;
        let extent = (viewport.content_bounds().height - viewport.bounds().height).max(0.);
        let Some((before, old_extent)) = self.split_positions[source].replace((y, extent)) else {
            return Task::none();
        };
        let other = 1 - source;
        let Some((offset, travel)) = self.split_positions[other] else {
            return Task::none();
        };
        if viewport.direct_gesture().is_some()
            || !self.reading.linked.enabled
            || self.reading.locks.vertical
            || extent != old_extent
            || extent <= 0.
        {
            return Task::none();
        }
        let scale = match self.reading.mode {
            prev_store::settings::LinkedScrollMode::EqualDistance => 1.,
            prev_store::settings::LinkedScrollMode::MatchPagePosition => travel / extent,
        };
        let side = if source == 0 {
            self.reading.pane
        } else {
            self.reading.pane.other()
        };
        let target =
            (offset + (y - before) * scale * self.reading.linked.ratio(side)).clamp(0., travel);
        if (target - offset).abs() < 0.001 {
            return Task::none();
        }
        self.split_positions[other] = Some((target, travel));
        let id = if other == 0 {
            &self.scroll_id
        } else {
            &self.split_scroll_id
        };
        operation::scroll_to(id.clone(), scrollable::AbsoluteOffset { x: 0., y: target })
    }

    pub fn drop_area(&self) -> iced::Rectangle {
        self.split_viewport_bounds.get()
    }

    pub fn comparison_canvas(&self, theme: &Theme, width: f32) -> Element<'_, Message> {
        if let Some(error) = &self.error {
            return container(text(error.as_str())).center(Fill).into();
        }
        if self.paper == crate::pdf::PaperMode::Original {
            return self.document(theme, width);
        }
        let paper = self.paper_theme(theme);
        let page = self.document(&paper, width);
        iced::widget::themer(Some(paper), page).into()
    }

    fn document(&self, theme: &Theme, viewport_width: f32) -> Element<'_, Message> {
        let zoom = self.zoom();
        let side = if viewport_width < 600. { 24. } else { 40. };
        let available = (self.reading_page_width(viewport_width) - 2. * side).max(160.);
        let width = if self.full_width {
            available
        } else {
            available.min(MAX_WIDTH * zoom)
        };
        let document = self.rendered(theme, &self.query, &self.found, width);
        // Focused reading keeps its column width but sits in the middle of
        // the space beside the contents list, with equal margins left and
        // right; when there is no spare room it starts at `side` as before.
        let page = container(container(document).max_width(width).width(Fill))
            .center_x(Fill)
            .padding(Padding {
                top: 28.,
                right: side,
                bottom: 32.,
                left: side,
            });
        #[cfg(target_os = "macos")]
        let scroll_view = crate::ui::renew::Carried::new(
                self.reading
                    .configure(
                        crate::pdf::window::reading_scroll::page(container(page).center_x(Fill)),
                        Message::Reading,
                    )
                    .split_page(self.active_split().is_some())
                    .id(self.scroll_id.clone())
                    .initial_offset(scrollable::AbsoluteOffset {
                        x: 0.,
                        y: self.geometry.y,
                    })
                    .on_scroll(Message::Scrolled)
                    .width(Fill)
                    .height(Fill),
            );
        #[cfg(target_os = "macos")]
        let scroll_view: Element<'_, Message> = if self.active_split().is_some() {
            scroll_view.into()
        } else {
            crate::pdf::window::reading_scroll::decorate(
                scroll_view,
                crate::pdf::window::reading_scroll::Kind::Page,
            )
        };
        #[cfg(not(target_os = "macos"))]
        let scroll_view: Element<'_, Message> = self
            .reading
            .configure(
                component::scroll(container(page).center_x(Fill)),
                Message::Reading,
            )
            .id(self.scroll_id.clone())
            .initial_offset(scrollable::AbsoluteOffset {
                x: 0.,
                y: self.geometry.y,
            })
            .on_scroll(Message::Scrolled)
            .width(Fill)
            .height(Fill)
            .into();
        let scroll_view = crate::pdf::window::laser::note_bars(
            scroll_view,
            crate::pdf::window::laser::READING,
            &self.doc_bars,
        );
        let article = container(links::pan_surface(
            scroll_view,
            self.chrome.pan_mode,
            self.is_command_panning(),
            Message::PanBy,
        ))
        .style(move |t| self.page_style(t));
        let base = self.with_context(article.into());
        // Always keep a stable Stack root so showing/hiding the selection pill
        // never replaces the root widget type or resets Rich text drag state.
        let page_width = self.reading_page_width(viewport_width);
        let pill = self
            .markdown_pill_overlay(page_width, column_left(page_width, side, width), width)
            .unwrap_or_else(|| iced::widget::space().width(0).height(0).into());
        iced::widget::stack![base, pill].into()
    }

    fn split_document(&self, theme: &Theme, pane_width: f32) -> Element<'_, Message> {
        let zoom = self.zoom();
        let side = if pane_width < 520. { 20. } else { 32. };
        let available = (pane_width - 2. * side).max(160.);
        let width = if self.full_width {
            available
        } else {
            available.min(MAX_WIDTH * zoom)
        };
        let document = self.rendered(theme, "", &self.picture_found, width);
        let page = container(container(document).max_width(width).width(Fill)).padding(Padding {
            top: 28.,
            right: side,
            bottom: 32.,
            left: side,
        });
        #[cfg(target_os = "macos")]
        let split_scroll: Element<'_, Message> =
            self.reading
                .reference()
                .configure(
                    crate::pdf::window::reading_scroll::page(container(page).center_x(Fill)),
                    Message::Reading,
                )
                .split_page(true)
                .id(self.split_scroll_id.clone())
                .initial_offset(scrollable::AbsoluteOffset {
                    x: 0.,
                    y: self.split_positions[1].map_or(0., |p| p.0),
                })
                .on_scroll(Message::SplitScrolled)
                .width(Fill)
                .height(Fill).into();
        #[cfg(not(target_os = "macos"))]
        let split_scroll: Element<'_, Message> = self
            .reading
            .reference()
            .configure(
                component::scroll(container(page).center_x(Fill)),
                Message::Reading,
            )
            .id(self.split_scroll_id.clone())
            .initial_offset(scrollable::AbsoluteOffset {
                x: 0.,
                y: self.split_positions[1].map_or(0., |p| p.0),
            })
            .on_scroll(Message::SplitScrolled)
            .width(Fill)
            .height(Fill)
            .into();
        let split_scroll = crate::pdf::window::laser::note_bars(
            split_scroll,
            crate::pdf::window::laser::READING,
            &self.split_bars,
        );
        let article = container(split_scroll)
            .width(Fill)
            .height(Fill)
            .style(move |t| self.page_style(t));
        article.into()
    }

    fn inspector_view(&self) -> Element<'_, Message> {
        let (words, lines) = self.counts;
        info::sections_view(vec![
            (crate::fl!("markdown-file"), info::file_facts(&self.path)),
            (
                crate::fl!("markdown-document"),
                vec![
                    (crate::fl!("markdown-words"), words.to_string()),
                    (crate::fl!("markdown-lines"), lines.to_string()),
                    (
                        crate::fl!("reading-characters"),
                        self.source.chars().count().to_string(),
                    ),
                    (
                        crate::fl!("reading-headings"),
                        self.items
                            .iter()
                            .filter(|item| matches!(item, markdown::Item::Heading(..)))
                            .count()
                            .to_string(),
                    ),
                    (
                        crate::fl!("markdown-pictures"),
                        self.images_requested.len().to_string(),
                    ),
                ],
            ),
        ])
    }
}

/// Crisp reading text balanced for long sessions on both Light and Dark paper.
fn reading_text(theme: &Theme) -> iced::Color {
    bar::tone(theme, 0x2e3238, 0xe1e3e8)
}

/// Where the reading column starts inside a page `page_width` wide with
/// `side` margins: in the middle of the room left over, so both margins match.
pub(crate) fn column_left(page_width: f32, side: f32, column_width: f32) -> f32 {
    side + ((page_width - 2. * side - column_width) / 2.).max(0.)
}

/// Reading background for code examples, inline and fenced: the theme's own
/// warm field, the same family as the table header beside it.
fn code_fill(theme: &Theme) -> iced::Color {
    bar::field(theme)
}

/// Text in code without a language-specific highlight.
fn code_text(theme: &Theme) -> iced::Color {
    bar::tone(theme, 0x2e3238, 0xe1e3e8)
}

fn settings(theme: &Theme, size: f32) -> markdown::Settings {
    let style = markdown::Style {
        font: ui::font::TEXT,
        inline_code_highlight: iced::advanced::text::Highlight {
            background: code_fill(theme).into(),
            border: iced::border::rounded(4),
        },
        inline_code_color: code_text(theme),
        link_color: chrome_style::link(theme),
        ..markdown::Style::from(theme)
    };
    let zoom = size / 16.;
    let base = iced::Pixels(size);
    markdown::Settings {
        text_size: base,
        h1_size: iced::Pixels(30. * zoom),
        h2_size: iced::Pixels(22. * zoom),
        h3_size: iced::Pixels(17. * zoom),
        h4_size: base,
        h5_size: base,
        h6_size: base,
        code_size: iced::Pixels(13.5 * zoom),
        spacing: iced::Pixels(12. * zoom),
        style,
    }
}

fn picture_scale(choice: &str) -> f32 {
    PICTURE_SIZES
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or(1.0, |(.., scale)| *scale)
}

/// `scale`, or less, so a picture `height` points tall fits the longest
/// side a picture may have.
fn fitting_scale(height: f32, scale: f32) -> f32 {
    if height * scale > PICTURE_SIDE {
        PICTURE_SIDE / height
    } else {
        scale
    }
}

/// Where the document's pictures are, as their tops and bottoms.
struct Pictures(Vec<(f32, f32)>);

impl iced::advanced::widget::Operation for Pictures {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
        if id == Some(&PICTURE) {
            self.0.push((bounds.y, bounds.y + bounds.height));
        }
    }
}

/// How tall `page` is, laid out `width` wide.
fn laid_out_height(page: &mut Element<'_, Message>, renderer: &iced::Renderer, width: f32) -> f32 {
    let mut tree = iced::advanced::widget::Tree::new(&*page);
    let node = page.as_widget_mut().layout(
        &mut tree,
        renderer,
        &iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(width, f32::INFINITY),
        ),
    );
    node.size().height.ceil()
}

/// A renderer that draws on the CPU, into pictures rather than a window.
fn picture_renderer() -> Option<iced::Renderer> {
    use iced::advanced::renderer::Headless;
    iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
}

struct Viewer<'a> {
    images: &'a HashMap<String, Picture>,
    rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    extra_rich: Option<&'a HashMap<rich::RichKey, rich::RichOutput>>,
    rich_show_source: &'a std::collections::HashSet<usize>,
    finder: find::Finder<'a>,
    highlights: &'a code::Highlights,
    dark: bool,
    font_size: u8,
    zoom: f32,
    foreground: iced::Color,
    title: iced::Color,
    table_width: f32,
    table_header: bool,
    match_ink: iced::Color,
    code_index: std::rc::Rc<Cell<usize>>,
    text_index: std::rc::Rc<Cell<usize>>,
    selected: Option<&'a chrome::Selection>,
    hovered_link: Option<&'a (usize, String)>,
    selection_fill: iced::Color,
    code_hover: Option<usize>,
    copied: bool,
    interactive: bool,
}

impl<'a> Viewer<'a> {
    fn nested(&self) -> Viewer<'a> {
        Viewer {
            images: self.images,
            rich: self.rich,
            extra_rich: self.extra_rich,
            rich_show_source: self.rich_show_source,
            finder: self.finder.clone(),
            highlights: self.highlights,
            dark: self.dark,
            font_size: self.font_size,
            zoom: self.zoom,
            foreground: self.foreground,
            title: self.title,
            table_width: self.table_width,
            table_header: self.table_header,
            match_ink: self.match_ink,
            code_index: self.code_index.clone(),
            text_index: self.text_index.clone(),
            selected: self.selected,
            hovered_link: self.hovered_link,
            selection_fill: self.selection_fill,
            code_hover: self.code_hover,
            copied: self.copied,
            interactive: self.interactive,
        }
    }

    fn lookup_rich(&self, key: &rich::RichKey) -> Option<&'a rich::RichOutput> {
        self.rich
            .get(key)
            .or_else(|| self.extra_rich.and_then(|map| map.get(key)))
    }

    fn render_code_surface(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
    ) -> Element<'a, Message> {
        let font = settings.style.code_block_font;
        let lines = self.highlights.lines(language, code, self.dark);
        let lines = column(lines.iter().map(|line| {
            let (mut spans, current) = self.finder.mark(line);
            for span in &mut spans {
                if self.finder.current_highlight(span) {
                    span.color = Some(self.match_ink);
                }
            }
            let text = rich_text(spans)
                .font(font)
                .size(settings.code_size)
                .line_height(text::LineHeight::Relative(1.6))
                .style(|theme| iced::widget::text::Style {
                    color: Some(code_text(theme)),
                })
                .on_link_click(Message::LinkClicked);
            if current {
                find::current(text)
            } else {
                text.into()
            }
        }));
        // Code keeps its own line breaks, so long lines are never wrapped:
        // they scroll sideways inside the block, under a thin bar that sits in
        // the block's bottom padding and shows whenever a line runs past.
        container(
            scrollable(container(lines).padding([13, 16]))
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default()
                        .width(5)
                        .scroller_width(5)
                        .margin(3),
                ))
                .style(ui::style::scrollbar),
        )
        .width(Fill)
        .style(|theme| {
            container::Style::default()
                .background(code_fill(theme))
                .border(
                    iced::border::rounded(10)
                        .width(1)
                        .color(chrome_style::content_rule(theme)),
                )
        })
        .into()
    }

    fn copy_pill<'b>(&self, payload: String) -> Element<'b, Message> {
        use iced::widget::{button, row};
        let label = if self.copied {
            crate::fl!("reading-copied")
        } else {
            crate::fl!("reading-copy")
        };
        let btn = button(
            container(
                row![ui::icon(Icon::ContentCopy, 13), text(label).size(11.5)]
                    .align_y(iced::Center)
                    .spacing(4),
            )
            .center_y(24),
        )
        .height(24)
        .padding([0, 9])
        .on_press(Message::CopyBlock(payload))
        .style(|theme, status| {
            let menu = bar::menu_surface(theme);
            let row_style = bar::menu_row_style(theme, status, false);
            button::Style {
                background: row_style.background.or(menu.background),
                border: iced::border::rounded(7).width(1).color(menu.border.color),
                ..row_style
            }
        });
        bar::hover(btn, crate::fl!("reading-copy"))
    }

    fn next_text_block(&self) -> usize {
        let block = self.text_index.get();
        self.text_index.set(block + 1);
        block
    }

    fn mermaid_block(
        &self,
        settings: markdown::Settings,
        code: &'a str,
        index: usize,
    ) -> Element<'a, Message> {
        use iced::widget::{button, mouse_area, row, space, stack};
        // Reserve a slot even while drawing, and while showing the source.
        // Later paragraphs must keep their identity as the diagram loads.
        let block = self.next_text_block();
        let showing_source = self.interactive && self.rich_show_source.contains(&index);
        let mut is_current = false;
        let card: Element<'a, Message> = if showing_source {
            self.render_code_surface(settings, Some("mermaid"), code)
        } else {
            let (has_match, current) = self.finder.count_block(code);
            is_current = current;
            let key = rich::RichKey::mermaid(code, self.dark);
            match self.lookup_rich(&key) {
                Some(rich::RichOutput::Ready { picture, height, labels }) => {
                    let avail = (self.table_width - 40.0).max(160.0);
                    let natural_w = picture.width * self.zoom;
                    let natural_h = height * self.zoom;
                    let scroll = self.interactive && natural_w * 0.75 > avail;
                    let (w, h) = if scroll {
                        (natural_w * 0.75, natural_h * 0.75)
                    } else {
                        let width = natural_w.min(avail);
                        (width, natural_h * (width / natural_w.max(1.0)))
                    };
                    let mut content: Element<'a, Message> = image(picture.handle.clone())
                        .width(w)
                        .height(h)
                        .content_fit(iced::ContentFit::Contain)
                        .into();
                    if self.interactive && let Some(labels) = labels {
                        content = diagram::selectable(
                            content, labels, block, self.selected, picture.handle.id(),
                        );
                    }
                    let diagram = container(content).id(PICTURE);
                    let body: Element<'a, Message> = if scroll {
                        scrollable(diagram)
                            .direction(scrollable::Direction::Horizontal(
                                scrollable::Scrollbar::default().width(6).scroller_width(6),
                            ))
                            .width(Fill)
                            .into()
                    } else {
                        diagram.center_x(Fill).into()
                    };
                    container(body)
                        .width(Fill)
                        .padding([20, 20])
                        .style(move |theme| {
                            let border_color = if has_match {
                                bar::search_match(theme, current)
                            } else {
                                chrome_style::content_rule(theme)
                            };
                            container::Style::default()
                                .background(crate::ui::Scheme::of(theme).chrome)
                                .border(
                                    iced::border::rounded(10)
                                        .width(if has_match { 2.0 } else { 1.0 })
                                        .color(border_color),
                                )
                        })
                        .into()
                }
                Some(rich::RichOutput::Failed(err)) => {
                    let banner = container(
                        row![
                            ui::icon(Icon::Error, 14),
                            text(format!("Could not draw diagram — {err}")).size(12.5)
                        ]
                        .spacing(6)
                        .align_y(iced::Center),
                    )
                    .padding([8, 12])
                    .width(Fill)
                    .style(|theme| {
                        container::Style::default()
                            .color(bar::field_hint(theme))
                            .background(crate::ui::Scheme::of(theme).chrome)
                            .border(
                                iced::border::rounded(8)
                                    .width(1)
                                    .color(chrome_style::content_rule(theme)),
                            )
                    });
                    column![
                        banner,
                        self.render_code_surface(settings, Some("mermaid"), code)
                    ]
                    .spacing(4)
                    .into()
                }
                None => container(text("Drawing diagram…").size(12.5))
                    .width(Fill)
                    .padding([22, 20])
                    .center_x(Fill)
                    .style(|theme| {
                        container::Style::default()
                            .color(bar::field_hint(theme))
                            .background(crate::ui::Scheme::of(theme).chrome)
                            .border(
                                iced::border::rounded(10)
                                    .width(1)
                                    .color(chrome_style::content_rule(theme)),
                            )
                    })
                    .into(),
            }
        };

        let card = if is_current {
            find::current(card)
        } else {
            card
        };
        if !self.interactive {
            return card;
        }
        let controls: Element<'a, Message> = if self.code_hover == Some(index) {
            let toggle_label = if showing_source { "Diagram" } else { "Source" };
            let toggle_tip = if showing_source {
                "View rendered diagram".to_owned()
            } else {
                "View Mermaid source".to_owned()
            };
            let toggle = bar::hover(
                button(container(text(toggle_label).size(11.5)).center_y(24))
                    .height(24)
                    .padding([0, 9])
                    .on_press(Message::ToggleMermaidSource(index))
                    .style(|theme, status| {
                        let menu = bar::menu_surface(theme);
                        let row_style = bar::menu_row_style(theme, status, false);
                        button::Style {
                            background: row_style.background.or(menu.background),
                            border: iced::border::rounded(7).width(1).color(menu.border.color),
                            ..row_style
                        }
                    }),
                toggle_tip,
            );
            row![
                space().width(Fill),
                toggle,
                space().width(6),
                self.copy_pill(code.to_owned()),
                space().width(8)
            ]
            .padding(padding::top(8))
            .into()
        } else {
            space().into()
        };
        mouse_area(stack![card, controls])
            .on_enter(Message::HoverCode(Some(index)))
            .on_exit(Message::HoverCode(None))
            .on_right_press(Message::RichContext {
                source: code.to_owned(),
                kind: rich::RichKind::Mermaid,
                code_index: Some(index),
            })
            .into()
    }

    fn render_display_math(&self, source: &'a str) -> Element<'a, Message> {
        use iced::widget::{mouse_area, row};
        let (has_match, current) = self.finder.count_block(source);
        let key = rich::RichKey::math(source, self.dark, self.font_size);
        let content: Element<'a, Message> = match self.lookup_rich(&key) {
            Some(rich::RichOutput::Ready { picture, height, .. }) => {
                let avail = self.table_width.max(160.0);
                let inner: Element<'a, Message> = if !self.interactive && picture.width > avail {
                    let draw_w = avail;
                    let draw_h = height * (draw_w / picture.width.max(1.0));
                    container(
                        image(picture.handle.clone())
                            .width(draw_w)
                            .height(draw_h)
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .id(PICTURE)
                    .center_x(Fill)
                    .into()
                } else if picture.width <= avail {
                    container(
                        image(picture.handle.clone())
                            .width(picture.width)
                            .height(*height)
                            .content_fit(iced::ContentFit::Contain),
                    )
                    .id(PICTURE)
                    .center_x(Fill)
                    .into()
                } else {
                    scrollable(
                        container(
                            image(picture.handle.clone())
                                .width(picture.width)
                                .height(*height)
                                .content_fit(iced::ContentFit::Contain),
                        )
                        .id(PICTURE)
                        .padding([0, 4]),
                    )
                    .direction(scrollable::Direction::Horizontal(
                        scrollable::Scrollbar::default().width(6).scroller_width(6),
                    ))
                    .width(Fill)
                    .into()
                };
                container(inner)
                    .width(Fill)
                    .padding([8, 4])
                    .style(move |theme| {
                        if has_match {
                            container::Style::default().border(
                                iced::border::rounded(6)
                                    .width(2.0)
                                    .color(bar::search_match(theme, current)),
                            )
                        } else {
                            container::Style::default()
                        }
                    })
                    .into()
            }
            Some(rich::RichOutput::Failed(err)) => container(
                column![
                    text(source.trim())
                        .font(iced::Font::MONOSPACE)
                        .size(13.5 * self.zoom),
                    row![text(format!("Math syntax: {err}")).size(11.5)]
                ]
                .spacing(4),
            )
            .width(Fill)
            .padding([10, 14])
            .style(|theme| {
                container::Style::default()
                    .color(bar::field_hint(theme))
                    .background(code_fill(theme))
                    .border(
                        iced::border::rounded(8)
                            .width(1)
                            .color(chrome_style::content_rule(theme)),
                    )
            })
            .into(),
            None => container(
                text(source.trim())
                    .font(iced::Font::MONOSPACE)
                    .size(13.5 * self.zoom),
            )
            .width(Fill)
            .center_x(Fill)
            .padding([8, 4])
            .style(|theme| container::Style::default().color(bar::field_hint(theme)))
            .into(),
        };
        let content = if current {
            find::current(content)
        } else {
            content
        };
        if !self.interactive {
            return content;
        }
        mouse_area(content)
            .on_right_press(Message::RichContext {
                source: source.to_owned(),
                kind: rich::RichKind::Math,
                code_index: None,
            })
            .into()
    }

    /// Text with its matches marked, wrapped so the current match can be
    /// scrolled to.
    fn text<'b>(
        &self,
        spans: &[text::Span<'static, markdown::Uri>],
        size: iced::Pixels,
        weight: Option<iced::font::Weight>,
    ) -> Element<'b, Message> {
        let (mut spans, current) = self.finder.mark(spans);
        let block = self.next_text_block();
        let mut has_links = false;
        for span in &mut spans {
            has_links |= span.link.is_some();
            if self.finder.current_highlight(span) {
                span.color = Some(self.match_ink);
            } else if span.color.is_none() {
                span.color = Some(self.foreground);
            }
            if let Some(weight) = weight {
                let font = span.font.unwrap_or(ui::font::TEXT);
                span.font = Some(iced::Font { weight, ..font });
            }
        }
        let plain: String = if self.interactive {
            spans.iter().map(|span| span.text.as_ref()).collect()
        } else {
            String::new()
        };
        if let Some(selected) = self.selected.filter(|selected| selected.block == block) {
            spans = chrome::highlight_selection(spans, &selected.range, self.selection_fill);
        }
        let text = rich_text(spans)
            .size(size)
            .line_height(text::LineHeight::Relative(1.6))
            .on_link_click(Message::LinkClicked);
        let hovered = self.hovered_link.filter(|(i, _)| *i == block);
        let text = if self.interactive {
            let text = text
                .on_link_context(Message::LinkContext)
                .on_link_hover(hovered.is_some(), move |link| {
                    Message::LinkHovered(block, link)
                });
            #[cfg(target_os = "macos")]
            let text = {
                let word_at = plain.clone();
                text.on_text_hit(chrome::lookup_event, move |offset| {
                    Message::LookUpWord(chrome::word_at(&word_at, offset).to_owned())
                })
            };
            let right_plain = plain.clone();
            let text = text.on_right_text_hit(move |offset| Message::RightClickWord {
                block,
                offset,
                plain: right_plain.clone(),
            });
            text.on_selection(move |range| {
                Message::TextSelected(
                    plain
                        .get(range.clone())
                        .filter(|text| !text.is_empty())
                        .map(|text| chrome::Selection {
                            block,
                            range,
                            text: text.to_owned(),
                        }),
                )
            })
        } else {
            text
        };
        let text = links::pointing(text);
        let text = if self.interactive && has_links {
            // Keep the text at the same place in the widget tree. A hover can
            // arrive with mouse-down; wrapping the text then loses the press
            // before mouse-up. The passive hint never handles the click.
            let layer = iced::widget::stack![text];
            match hovered {
                Some((_, url)) => layer.push(link_hover_tooltip(url)),
                None => layer,
            }
            .into()
        } else {
            text
        };
        if current { find::current(text) } else { text }
    }
}

impl<'a> markdown::Viewer<'a, Message> for Viewer<'a> {
    fn on_link_click(url: markdown::Uri) -> Message {
        Message::LinkClicked(url)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        text: &'a markdown::Text,
        index: usize,
    ) -> Element<'a, Message> {
        use markdown::HeadingLevel::{H1, H2, H3, H4, H5, H6};
        let size = match level {
            H1 => settings.h1_size,
            H2 => settings.h2_size,
            H3 => settings.h3_size,
            H4 => settings.h4_size,
            H5 => settings.h5_size,
            H6 => settings.h6_size,
        };
        let (top, bottom, weight) = match level {
            H1 => (0., 12., iced::font::Weight::Bold),
            H2 => (22., 8., iced::font::Weight::Semibold),
            _ => (18., 6., iced::font::Weight::Semibold),
        };
        let top = if index == 0 {
            0.
        } else {
            (top * self.zoom - settings.spacing.0).max(0.)
        };
        let heading = Self {
            foreground: self.title,
            ..self.nested()
        };
        container(heading.text(&text.spans(settings.style), size, Some(weight)))
            .padding(
                iced::Padding::default()
                    .top(top)
                    .bottom((bottom * self.zoom - settings.spacing.0).max(0.)),
            )
            .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        text: &markdown::Text,
    ) -> Element<'a, Message> {
        self.text(
            &text.spans(settings.style),
            settings.text_size,
            self.table_header.then_some(iced::font::Weight::Semibold),
        )
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        use iced::widget::{mouse_area, row, space, stack};
        let index = self.code_index.get();
        self.code_index.set(index + 1);
        if rich::is_mermaid_lang(language) {
            return self.mermaid_block(settings, code, index);
        }
        if rich::is_math_fence(language, code) {
            return self.render_display_math(code);
        }
        let content = self.render_code_surface(settings, language, code);
        if !self.interactive {
            return content;
        }
        let copy: Element<'a, Message> = if self.code_hover == Some(index) {
            row![
                space().width(Fill),
                self.copy_pill(code.to_owned()),
                space().width(8)
            ]
            .padding(padding::top(8))
            .into()
        } else {
            space().into()
        };
        mouse_area(stack![content, copy])
            .on_enter(Message::HoverCode(Some(index)))
            .on_exit(Message::HoverCode(None))
            .on_right_press(Message::CodeContext(code.to_owned()))
            .into()
    }

    fn display_math(&self, _settings: markdown::Settings, source: &'a str) -> Element<'a, Message> {
        self.render_display_math(source)
    }

    fn quote(
        &self,
        settings: markdown::Settings,
        contents: &'a [markdown::Item],
    ) -> Element<'a, Message> {
        let quote = Self {
            foreground: bar::ink(if self.dark {
                &Theme::Dark
            } else {
                &Theme::Light
            }),
            ..self.nested()
        };
        iced::widget::stack![
            container(markdown::items(&quote, settings, contents)).padding(padding::left(19)),
            container(iced::widget::space().height(Fill))
                .width(3)
                .style(|theme| container::Style::default()
                    .background(bar::accent(theme))
                    .border(iced::border::rounded(1.5))),
        ]
        .into()
    }

    fn unordered_list(
        &self,
        settings: markdown::Settings,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, Message> {
        column(bullets.iter().map(|bullet| {
            let marker: Element<'a, Message> = match bullet {
                markdown::Bullet::Point { .. } => text("•").size(settings.text_size).into(),
                markdown::Bullet::Task { done, .. } => {
                    let done = *done;
                    let mark: Element<'a, Message> = if done {
                        ui::icon(Icon::Check, 12).into()
                    } else {
                        iced::widget::space().into()
                    };
                    container(container(mark).center(16).style(move |theme| {
                        let style = container::Style::default().border(iced::border::rounded(4.5));
                        if done {
                            style
                                .background(bar::accent(theme))
                                .color(chrome_style::on_accent(theme))
                        } else {
                            style.border(
                                style
                                    .border
                                    .width(1.5)
                                    .color(bar::ink(theme).scale_alpha(0.6)),
                            )
                        }
                    }))
                    .padding(padding::top(5. * self.zoom))
                    .into()
                }
            };
            let (markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. }) = bullet;
            iced::widget::row![marker, markdown::items(self, settings, items)]
                .spacing(10)
                .into()
        }))
        .spacing(5. * self.zoom)
        .into()
    }

    fn rule(&self, _: markdown::Settings) -> Element<'a, Message> {
        container(chrome_style::divider()).padding([12, 0]).into()
    }

    fn table(
        &self,
        settings: markdown::Settings,
        columns: &'a [markdown::Column],
        rows: &'a [markdown::Row],
    ) -> Element<'a, Message> {
        use iced::widget::table;
        let settings = markdown::Settings {
            text_size: iced::Pixels(15. * self.zoom),
            ..settings
        };
        let table = table(
            columns.iter().enumerate().map(|(i, column)| {
                let headings = Self {
                    foreground: self.title,
                    table_header: true,
                    ..self.nested()
                };
                let header = markdown::items(&headings, settings, &column.header);
                let viewer = self.nested();
                table::column(header, move |row: &'a markdown::Row| {
                    row.cells().get(i).map_or_else(
                        || text("").into(),
                        |cells| markdown::items(&viewer, settings, cells),
                    )
                })
                .width(if column.alignment == markdown::Alignment::Right {
                    iced::Length::Shrink
                } else if i == 0 {
                    iced::Length::FillPortion(3)
                } else {
                    iced::Length::FillPortion(4)
                })
                .align_x(match column.alignment {
                    markdown::Alignment::Center => iced::alignment::Horizontal::Center,
                    markdown::Alignment::Right => iced::alignment::Horizontal::Right,
                    _ => iced::alignment::Horizontal::Left,
                })
            }),
            rows,
        )
        .width(Fill)
        .padding_x(12)
        .padding_y(7)
        .separator_x(0)
        .separator_y(1)
        .style(|theme| table::Style {
            header: Some(bar::field(theme).into()),
            separator_x: iced::Color::TRANSPARENT.into(),
            separator_y: chrome_style::content_rule(theme).into(),
        });
        let min_width = columns.len() as f32 * 86.;
        if min_width <= self.table_width {
            return container(table).width(Fill).into();
        }
        scrollable(container(table).width(min_width).padding(Padding {
            top: 0.,
            right: 0.,
            bottom: 8.,
            left: 0.,
        }))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new()
                .width(6)
                .scroller_width(6)
                .spacing(0),
        ))
        .style(|theme, status| {
            let mut style = ui::style::scrollbar(theme, status);
            let active = matches!(
                status,
                scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. }
            );
            if !active {
                style.horizontal_rail.background = None;
                style.horizontal_rail.scroller.background = iced::Color::TRANSPARENT.into();
            }
            style
        })
        .into()
    }

    fn image(
        &self,
        settings: markdown::Settings,
        url: &'a markdown::Uri,
        _title: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, Message> {
        match self.images.get(url) {
            // At its own size, grown with the text, and no wider than the
            // page.
            Some(picture) => container(
                image(picture.handle.clone())
                    .content_fit(iced::ContentFit::ScaleDown)
                    .width(Fill),
            )
            .id(PICTURE)
            .max_width(picture.width * self.zoom)
            .into(),
            None => {
                container(rich_text(alt.spans(settings.style)).on_link_click(Message::LinkClicked))
                    .padding(settings.spacing.0)
                    .into()
            }
        }
    }
}

/// Subtle non-invasive hover tooltip for Markdown links (Opus Spec §4.4):
/// external links (`http://`, `https://`, `mailto:`) show a tiny 9 pt `↗` arrow
/// in `primary` inside the overlay tooltip (zero text reflow!) + clean domain +
/// middle-truncated monospace path. Long local names wrap inside the card.
fn link_hover_tooltip<'a>(url: &str) -> Element<'a, Message> {
    use iced::widget::{column, container, row, text, tooltip};

    let lower = url.to_ascii_lowercase();
    let is_web = lower.starts_with("http://") || lower.starts_with("https://");
    let is_mail = lower.starts_with("mailto:");

    let card: Element<'a, Message> =
        if is_web || is_mail {
            let lead_label = if is_mail {
                crate::fl!("link-opens-mail")
            } else {
                crate::fl!("link-opens-browser")
            };
            let (domain, path_part) = if is_mail {
                let addr = url.get(7..).unwrap_or("").split('?').next().unwrap_or("");
                (addr.to_owned(), String::new())
            } else {
                let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
                let (host, rest) = match after_scheme.find('/') {
                    Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
                    None => (after_scheme, ""),
                };
                let clean_host = host
                    .strip_prefix("www.")
                    .or_else(|| host.strip_prefix("WWW."))
                    .unwrap_or(host);
                let clean_path = if rest == "/" { "" } else { rest };
                (clean_host.to_owned(), middle_truncate(clean_path, 44))
            };
            let mut lines = column![
                row![
                    text(lead_label).size(11).style(|t| text::Style {
                        color: Some(bar::paper_hint(t)),
                    }),
                    bar::sf_symbol(
                        "arrow.up.right",
                        Icon::OpenInNew,
                        9.0,
                        11,
                        true,
                        bar::SymbolTint::Active,
                    ),
                ]
                .spacing(4)
                .align_y(iced::Center),
                text(domain)
                    .size(12.5)
                    .font(iced::Font {
                        weight: iced::font::Weight::Semibold,
                        ..ui::font::TEXT
                    })
                    .style(|t| text::Style {
                        color: Some(bar::title(t)),
                    }),
            ]
            .spacing(2);
            if !path_part.is_empty() {
                lines = lines.push(text(path_part).size(11).font(iced::Font::MONOSPACE).style(
                    |t| text::Style {
                        color: Some(bar::ink(t)),
                    },
                ));
            }
            container(lines)
                .max_width(320)
                .padding([8, 10])
                .style(bar::menu_surface)
                .into()
        } else {
            let hint = if let Some(anchor) = url.strip_prefix('#') {
                let target = anchor.replace('-', " ");
                crate::fl!("link-go-to", target = target)
            } else {
                let file = Path::new(url.split('#').next().unwrap_or(url))
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(url);
                crate::fl!("link-open-file", file = file)
            };
            container(
                text(hint)
                    .size(11.5)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .style(|t| text::Style {
                        color: Some(bar::title(t)),
                    }),
            )
            .max_width(320)
            .padding([6, 10])
            .style(bar::menu_surface)
            .into()
        };

    let target = iced::widget::space().width(Fill).height(Fill);
    // It waits as long as every other hover help, so a pointer crossing
    // a paragraph never flashes a card.
    tooltip(target, card, tooltip::Position::FollowCursor)
        .gap(8)
        .delay(bar::TIP_DELAY)
        .into()
}

fn middle_truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return s.to_owned();
    }
    let keep_left = (max_chars - 1) / 2;
    let keep_right = max_chars - 1 - keep_left;
    let left: String = chars[..keep_left].iter().collect();
    let right: String = chars[chars.len() - keep_right..].iter().collect();
    format!("{left}…{right}")
}

/// The page's own colours on `paper`.
fn paper_style(paper: crate::pdf::PaperMode, theme: &Theme) -> container::Style {
    if paper == crate::pdf::PaperMode::Original {
        return bar::reading_page(theme).color(reading_text(theme));
    }
    let [r, g, b, _] = paper.page();
    container::Style::default()
        .background(iced::Color::from_rgb8(r, g, b))
        .color(reading_text(theme))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{Key, Modifiers};

    #[test]
    fn returning_to_the_same_path_rejects_prior_file_image_and_math_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "first").unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let stale = read_revision(&path).unwrap();
        let _ = window.switch_file(dir.path().join("other.md"), ReadingPlace::Link(None));
        let _ = window.switch_file(path.clone(), ReadingPlace::Link(None));
        let _ = window.update(Message::FileLoaded(0, path.clone(), Ok(stale)));
        let picture = Picture {
            width: 2.,
            handle: Handle::from_rgba(2, 1, vec![0; 8]),
        };
        let _ = window.update(Message::ImageLoaded(0, "diagram.png".into(), Some(picture)));
        let _ = window.update(Message::RichReady(
            0,
            rich::RichKey::math("x", false, 16),
            rich::RichOutput::Failed("old".into()),
        ));
        assert!(window.source.is_empty() && window.images.is_empty() && window.rich.is_empty());
        let generation = window.load_generation;
        let _ = window.update(Message::FileChanged);
        let _ = window.update(Message::FileLoaded(
            generation,
            path.clone(),
            Ok(read_revision(&path).unwrap()),
        ));
        assert!(window.source.is_empty());
        let _ = window.update(Message::FileLoaded(
            window.load_generation,
            path.clone(),
            Ok(read_revision(&path).unwrap()),
        ));
        assert_eq!(window.source, "first");
    }

    #[test]
    fn a_load_reply_keeps_the_revision_read_even_after_an_identical_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "original").unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let loaded = iced::futures::executor::block_on(read(path.clone()))
            .unwrap()
            .unwrap();
        let expected = loaded.1.clone();
        prev_store::atomic::write(&path, b"original").unwrap();
        let _ = window.update(Message::FileLoaded(
            window.load_generation,
            path.clone(),
            Ok(loaded),
        ));
        assert_eq!(window.edit.disk_identity.as_ref(), Some(&expected));
        assert!(matches!(
            edit::atomic_save_markdown(
                &path,
                "changed",
                window.edit.disk_identity.as_ref(),
                "original"
            ),
            edit::SaveOutcome::ExternalConflict
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn share_checks_disk_before_the_watcher_reports_a_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "first").unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let _ = window.update(Message::Loaded(Ok(read_revision(&path).unwrap())));
        assert!(window.share_status().permits(true));
        prev_store::atomic::write(&path, b"other student").unwrap();
        assert!(!window.share_status().permits(true));
        assert!(window.share_status().stale);
    }

    #[test]
    fn leaving_during_a_save_writes_the_latest_buffer_before_following_a_link() {
        use iced::futures::{StreamExt, executor::block_on};
        use iced::widget::text_editor::Content;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("first.md");
        let next = dir.path().join("second.md");
        std::fs::write(&path, "initial").unwrap();
        std::fs::write(&next, "next").unwrap();
        let (mut window, _) = MarkdownWindow::open(path.clone());
        let _ = window.update(Message::Loaded(Ok(read_revision(&path).unwrap())));
        window.edit.content = Content::with_text("grade A");
        let first = window.start_save();
        window.edit.content = Content::with_text("grade A+");
        window.edit.pending_leave = Some(edit::PendingLeave::FollowLink {
            path: next.clone(),
            section: None,
        });
        let _ = window.update(Message::LeaveDecision(LeaveChoice::Save));
        let reply = |task| {
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg @ Message::SaveFinished(_)) = action {
                    return msg;
                }
            }
            panic!("missing save response")
        };
        let second = window.update(reply(first));
        assert_eq!(window.path(), path);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "grade A");
        assert!(window.edit.finish_leave_after_save && window.edit.pending_leave.is_some());
        let _ = window.update(reply(second));
        assert_eq!(window.path(), next);
        assert_eq!(std::fs::read_to_string(path).unwrap(), "grade A+");
        assert_eq!(std::fs::read_to_string(next).unwrap(), "next");
    }

    #[test]
    fn local_targets_resolve_against_the_document() {
        let document = Path::new("/notes/readme.md");
        assert_eq!(
            local_target(document, "images/a.png"),
            Some(PathBuf::from("/notes/images/a.png"))
        );
        assert_eq!(
            local_target(document, "other.md#section"),
            Some(PathBuf::from("/notes/other.md"))
        );
        assert_eq!(
            local_target(document, "file:///tmp/x.md"),
            Some(PathBuf::from("/tmp/x.md"))
        );
        assert_eq!(
            local_target(document, "Linked%20Note.md"),
            Some(PathBuf::from("/notes/Linked Note.md"))
        );
        assert_eq!(
            local_target(document, "Linked%20Note.md#section"),
            Some(PathBuf::from("/notes/Linked Note.md"))
        );
        assert_eq!(
            local_target(document, "caf%C3%A9%20notes.md"),
            Some(PathBuf::from("/notes/café notes.md"))
        );
        assert_eq!(
            local_target(document, "file:///tmp/my%20note.md"),
            Some(PathBuf::from("/tmp/my note.md"))
        );
        assert_eq!(
            local_target(document, "100%25.md"),
            Some(PathBuf::from("/notes/100%.md"))
        );
        assert_eq!(local_target(document, "bad%00.md"), None);
        assert_eq!(local_target(document, "https://example.org/a.png"), None);
        assert_eq!(local_target(document, "mailto:someone@example.org"), None);
        assert_eq!(local_target(document, "#heading"), None);
        // Literal fallback when a file is genuinely named with `%20`.
        let dir = tempfile::tempdir().unwrap();
        let doc_file = dir.path().join("index.md");
        let literal = dir.path().join("Raw%20Name.md");
        std::fs::write(&literal, "literal").unwrap();
        assert_eq!(local_target(&doc_file, "Raw%20Name.md"), Some(literal));
    }

    #[test]
    fn tall_pictures_scale_down_to_fit() {
        assert_eq!(fitting_scale(1000.0, 2.0), 2.0);
        assert_eq!(fitting_scale(16383.0, 2.0), 1.0);
        assert!(fitting_scale(40000.0, 1.0) * 40000.0 <= PICTURE_SIDE);
    }

    #[test]
    fn finds_nested_images() {
        let source = "![one](a.png)\n\n> ![two](b.png)\n\n- item\n\n  ![three](c.svg)\n";
        let items: Vec<markdown::Item> = markdown::parse(source).collect();
        let mut urls = Vec::new();
        image_urls(&items, &mut urls);
        assert_eq!(urls, ["a.png", "b.png", "c.svg"]);
    }

    #[test]
    fn links_show_the_pointing_hand() {
        use iced::advanced::clipboard;
        use iced::{Event, Point, Size, mouse};
        use iced_runtime::user_interface::{self, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("links.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok((
            "[a link to somewhere](https://example.org) and plain text after it\n".into(),
            file_signature(window.path()).unwrap(),
        ))));
        let mut renderer = picture_renderer().unwrap();
        let theme = Theme::Light;
        let size = Size::new(800.0, 400.0);
        let mut ui = UserInterface::build(
            window.document(&theme, 800.),
            size,
            user_interface::Cache::default(),
            &mut renderer,
        );
        // The pointer sweeps over the top of the page, where the text is.
        let mut seen = Vec::new();
        let mut messages = Vec::new();
        for y in (0..240).step_by(3) {
            for x in (0..800).step_by(10) {
                let position = Point::new(x as f32, y as f32);
                let (state, _) = ui.update(
                    &[Event::Mouse(mouse::Event::CursorMoved { position })],
                    mouse::Cursor::Available(position),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                if let user_interface::State::Updated {
                    mouse_interaction, ..
                } = state
                {
                    seen.push(mouse_interaction);
                }
            }
        }
        assert!(seen.contains(&mouse::Interaction::Alias), "{seen:?}");
        assert!(messages.iter().any(|message| {
            matches!(message, Message::LinkHovered(_, Some(url)) if url == "https://example.org")
        }));
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::LinkHovered(_, None)))
        );
        assert!(
            seen.contains(&mouse::Interaction::Text) || seen.contains(&mouse::Interaction::None)
        );
        assert!(!seen.contains(&mouse::Interaction::Pointer));
    }

    #[test]
    fn find_chooses_the_search_so_far() {
        use iced::advanced::clipboard;
        use iced::futures::{StreamExt, executor::block_on};
        use iced::keyboard::{self, key};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{self, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok((
            "Some notes about insulin.\n".into(),
            file_signature(window.path()).unwrap(),
        ))));
        let _ = window.update(Message::SearchChanged("glucose".into()));
        let mut renderer = picture_renderer().unwrap();
        let theme = Theme::Light;
        let task = window.shortcut(Action::Find).unwrap();
        let mut ui = UserInterface::build(
            window.view(&theme),
            Size::new(900.0, 600.0),
            user_interface::Cache::default(),
            &mut renderer,
        );
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Widget(mut operation) = action {
                ui.operate(&renderer, operation.as_mut());
                let _ = operation.finish();
            }
        }
        let typed = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("x".into()),
            modified_key: Key::Character("x".into()),
            physical_key: key::Physical::Code(key::Code::KeyX),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: Some("x".into()),
            repeat: false,
        });
        let mut messages = Vec::new();
        let _ = ui.update(
            &[typed],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::SearchChanged(query) if query == "x")),
            "{messages:?}"
        );
    }
    #[test]
    fn markdown_shift_return_uses_the_focused_search_field_in_both_directions() {
        use iced::advanced::clipboard;
        use iced::futures::{StreamExt, executor::block_on};
        use iced::keyboard::{self, key};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok((
            "Alpha here.\n\nAlpha there.\n".into(),
            file_signature(window.path()).unwrap(),
        ))));
        let _ = window.update(Message::SearchChanged("alpha".into()));
        let focus = window.shortcut(Action::Find).unwrap();
        let mut renderer = picture_renderer().unwrap();
        let mut ui = UserInterface::build(
            window.view(&Theme::Light),
            Size::new(900., 600.),
            Cache::default(),
            &mut renderer,
        );
        let mut stream = iced_runtime::task::into_stream(focus).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Widget(mut operation) = action {
                ui.operate(&renderer, operation.as_mut());
                let _ = operation.finish();
            }
        }
        let enter = |modifiers| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key::Named::Enter),
                modified_key: Key::Named(key::Named::Enter),
                physical_key: key::Physical::Code(key::Code::Enter),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            })
        };
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                enter(Modifiers::SHIFT),
                enter(Modifiers::SHIFT | Modifiers::ALT),
                enter(Modifiers::empty()),
            ],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert!(
            matches!(
                messages.as_slice(),
                [
                    Message::SearchReturn { previous: true },
                    Message::SearchReturn { previous: false },
                    Message::SearchReturn { previous: false }
                ]
            ),
            "{messages:?}"
        );
        drop(ui);
        assert_eq!(window.found.get(), 2);
        let _ = window.update(messages.remove(0));
        assert_eq!(window.current, Some(1));
        let _ = window.update(messages.remove(0));
        assert_eq!(window.current, Some(0));
    }

    #[test]
    fn currency_and_env_vars_stay_literal_while_inline_math_renders() {
        let style = settings(&Theme::Light, 16.).style;
        let plain_text = |md: &str| -> String {
            markdown::parse(md)
                .filter_map(|item| match item {
                    markdown::Item::Paragraph(t) => Some(
                        t.spans(style)
                            .iter()
                            .map(|s| s.text.as_ref())
                            .collect::<String>(),
                    ),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        // Opus's 8 currency & env-var guard cases must remain literal text.
        assert_eq!(plain_text("It costs $5 and $10."), "It costs $5 and $10.");
        assert_eq!(plain_text("Price: $5–$10."), "Price: $5–$10.");
        assert_eq!(
            plain_text("Between $5.00/$10.00 today."),
            "Between $5.00/$10.00 today."
        );
        assert_eq!(
            plain_text(r"Escaped \$5 stays literal."),
            "Escaped $5 stays literal."
        );
        assert_eq!(
            plain_text("Spaced $ x $ stays literal."),
            "Spaced $ x $ stays literal."
        );
        assert_eq!(plain_text("Code `$x$` stays code."), "Code $x$ stays code.");
        assert_eq!(
            plain_text("Check $HOME and $PATH first."),
            "Check $HOME and $PATH first."
        );
        assert_eq!(plain_text("About US$5 and CA$10."), "About US$5 and CA$10.");

        // Genuine inline math converts cleanly into Unicode typography.
        assert_eq!(plain_text(r"Angle $\alpha + \beta$."), "Angle α + β.");
        assert_eq!(plain_text(r"Energy $E = mc^2$."), "Energy E = mc².");
        assert_eq!(plain_text(r"Term $a_i$ and $x_0$."), "Term aᵢ and x₀.");
    }

    #[test]
    fn find_and_export_include_mermaid_and_display_math() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("study.md");
        let source = "# Notes\n\n```mermaid\nflowchart LR\n  Start[Intake] --> Finish[Graded]\n```\n\n$$\n\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$\n";
        std::fs::write(&path, source).unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok((
            source.to_owned(),
            file_signature(window.path()).unwrap(),
        ))));
        *window.theme.borrow_mut() = Some(Theme::Light);

        // Pre-populate sync render (just like Print / Export does) and verify no errors.
        let extra = window.missing_rich_sync(false);
        assert_eq!(extra.len(), 2, "expected 1 mermaid + 1 display math block");
        for output in extra.values() {
            assert!(
                matches!(output, rich::RichOutput::Ready { .. }),
                "expected ready output, got {output:?}"
            );
        }

        // Export & Print succeed with Mermaid + Display Math rendered synchronously.
        let frame = window.draw_picture(1.0).expect("export picture");
        assert!(frame.width > 100 && frame.height > 100);
        let (_printout, title) = window.printout().expect("printout");
        assert_eq!(title, "study.md");

        // Find matches source inside Mermaid and Display Math blocks.
        let _ = window.update(Message::SearchChanged("Intake".into()));
        let _ = window.document(&Theme::Light, 800.0);
        assert_eq!(window.found.get(), 1);

        let _ = window.update(Message::SearchChanged("sqrt".into()));
        let _ = window.document(&Theme::Light, 800.0);
        assert_eq!(window.found.get(), 1);
    }
}
