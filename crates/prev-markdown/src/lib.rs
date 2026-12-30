//! A window rendering a Markdown file, reloading when the file changes,
//! with a toolbar for the text size, search and the inspector like the
//! other windows have.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

mod beside;
mod chrome;
pub use chrome::tips_sheet;
mod code;
mod commands;
mod diagram;
pub mod edit;
mod editing;
mod find;
mod format;
mod front;
mod inline_math;
mod landing;
mod links;
mod navigation;
mod output;
mod paired_blocks;
mod passage;
mod pictures;
mod position;
mod revert;
pub mod rich;
mod tasks;
mod trouble;
mod update;
mod view;
mod viewer_blocks;

#[cfg(test)]
mod opening_tests;
#[cfg(test)]
mod reader_tests;

pub use pictures::Picture;
pub use revert::RevertMessage;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::futures::channel::{mpsc, oneshot};
use iced::widget::image::Handle;
use iced::widget::{Id, container, markdown, operation, rich_text, scrollable, text};
use iced::{Element, Fill, Padding, Task, Theme, padding};

use prev_chrome::filetype::{self, FileKind};
use prev_chrome::info;
use prev_chrome::shortcuts::{self, Action, Format};
use prev_chrome::ui::reading::{
    self as bar, PaperMode, document as chrome_style, laser, reading_scroll,
};
use prev_chrome::ui::resize::{Drag, Width};
use prev_chrome::ui::{self, Icon, component, style};
use prev_chrome::{ask, lookup_macos, share_macos};
use prev_chrome::{bg, dialog, drag, fl, memory_budget, picture_export, portal, print, saving};

const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Widest the text runs at the normal size; it grows with the text.
const MAX_WIDTH: f32 = 680.0;
use prev_chrome::page_area::markdown::{NORMAL_SIZE, SIZES};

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
    WarmPicture(Id),
    WarmedPicture(Id, Option<Handle>),
    RichTheme(bool),
    UriOpened(Result<(), String>),
    DismissNotice,
    ZoomIn,
    ZoomOut,
    ActualSize,
    ContextTextSize(u8),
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
    Paper(PaperMode),
    Measured(position::Geometry),
    Restore(position::Geometry, position::Anchor),
    FocusSearch,
    DismissSearch,
    /// The search field gained or lost keyboard focus.
    SearchFocusChanged(bool),
    Name(bool),
    RenameInput(String),
    Rename,
    /// With what to say when the kept versions could not go along.
    Renamed(
        PathBuf,
        prev_chrome::rename_macos::RenameMove,
        Option<String>,
    ),
    RevealFile,
    Share,
    BarPressed,
    CopySource,
    CopyBlock(String),
    HoverCode(Option<usize>),
    Copied(u64),
    Context(Option<iced::Point>),
    PillContext,
    PreviewDue,
    /// Shows or hides the submenu beside the right-click menu.
    ContextDrill(bool),
    LinkContext(String),
    CodeContext(String),
    RichContext {
        source: String,
        kind: rich::RichKind,
        code_index: Option<usize>,
    },
    RichReady(u64, rich::RichKey, rich::RichOutput),
    RichEnded(std::sync::Weak<()>),
    ToggleFront,
    OutputReady {
        print: bool,
        load: u64,
        source: Arc<String>,
        font_size: u8,
        pictures: Option<HashMap<rich::RichKey, rich::RichOutput>>,
    },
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
    SetPanMode(bool),
    Back,
    Forward,
    HistoryMenu(Option<bool>),
    JumpHistory(bool, usize),
    ToggleEdit,
    SetEditPane(edit::EditPane),
    EditAction(iced::widget::text_editor::Action),
    EditorPlaced(landing::Mark),
    PagePlaced(position::Geometry, landing::Mark),
    PageStands(landing::Mark),
    /// A click on the page while its Preview is edited.
    PageClicked(passage::Click),
    PassageAction(iced::widget::text_editor::Action),
    /// Where the open passage was laid out, and the click that opened it.
    PassageShown(passage::Shown, Option<f32>),
    EndPassage,
    Format(Format),
    FormatMenu(bool),
    ToggleTask {
        index: usize,
        done: bool,
    },
    Revert(RevertMessage),
    SaveEdit,
    /// Undo or Redo chosen from the `…` menu: the same step as ⌘Z or ⇧⌘Z.
    Replay {
        redo: bool,
    },
    SaveFinished(edit::SaveOutcome),
    SaveAsCopy,
    SaveAsCopyChosen(Result<Option<PathBuf>, String>),
    SaveAsCopyFinished(edit::SaveCopyOutcome),
    ShowTheirVersion(bool),
    KeepEditing,
    DismissConflict,
    LeaveDecision(LeaveChoice),
    LookUpSelected,
    LookUpWord(String),
    Tips(bool),
    MoreTips(bool),
    /// Lets the text fill the window instead of keeping to its reading
    /// width, or back.
    ToggleFullWidth,
    SearchChanged(String),
    ShowResults,
    CloseResults,
    FoldFind,
    ResultsScrolled(scrollable::Viewport),
    ChooseResult(u64, usize),
    NextMatch,
    PreviousMatch,
    SearchReturn {
        previous: bool,
    },
    /// How far to scroll to show the current match, if it is out of view.
    Reveal(u64, find::Target),
    /// How far to scroll the page beside the editor to the current match.
    RevealBeside(u64, Option<f32>),
    ToggleInspector,
    InspectorResized(Drag),
    OpenSettings,
    /// The More menu's Start Screen row; the app shows Start.
    StartScreen,
    OpenReadingAssistant,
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
    /// Switches the Split View orientation.
    SetSplitOrientation(prev_store::settings::SplitOrientation),
    /// Dragging the split-view divider.
    SplitResized(Drag),
    /// Reading-side Notability-style Laser Pointer events.
    Laser(laser::Event),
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
struct HistoryEntry {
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
    shell: crate::ui::reading::shell::ReaderShell,
    file_edits: crate::saving::SharedFile<(String, prev_store::atomic::FileIdentity)>,
    load_generation: u64,
    content_revision: u64,
    matches: find::Index,
    text_hashes: viewer_blocks::TextHashes,
    paper_theme: RefCell<Option<(iced::Color, Theme)>>,
    path: PathBuf,
    items: Vec<markdown::Item>,
    front: front::Front,
    /// Words and lines in the file, for the inspector.
    counts: (usize, usize),
    error: Option<ui::reading::folder::Trouble>,
    images: HashMap<String, Picture>,
    images_requested: std::collections::HashSet<String>,
    /// Those that could not be read, to look for again.
    images_failed: std::collections::HashSet<String>,
    pending_picture: Option<(Arc<String>, ExportChoice, prev_store::atomic::ExportTarget)>,
    /// The text that is printed once its pictures and diagrams are there.
    pending_print: Option<Arc<String>>,
    /// Shared with a print until its panel is closed.
    printing: Arc<()>,
    rich: HashMap<rich::RichKey, rich::RichOutput>,
    rich_requested: std::collections::HashSet<rich::RichKey>,
    rich_batch: Arc<()>,
    rich_show_source: std::collections::HashSet<usize>,
    effects: Vec<Effect>,
    watching: Arc<AtomicBool>,
    font_size: u8,
    source: Arc<String>,
    chrome: chrome::State,
    blocks: Vec<Id>,
    /// Tells the blocks apart by their words (see `paired_blocks`).
    block_keys: Arc<[u64]>,
    geometry: position::Geometry,
    /// The layout `geometry`'s blocks were last measured in.
    measured: Option<position::Layout>,
    query: String,
    current: Option<usize>,
    /// When the current match became current, for its focus animation.
    focused_at: Option<std::time::Instant>,
    /// Matches found when the document was last drawn.
    found: Cell<usize>,
    results: find::Results,
    highlights: code::Highlights,
    inspector: bool,
    inspector_width: Width,
    /// The text fills the window rather than keeping to `MAX_WIDTH`.
    full_width: bool,
    pub ask_destination: crate::ask::Destination,
    scroll_id: Id,
    search_id: Id,
    export: Option<ExportChoice>,
    /// The document's height at the normal text size, measured when the
    /// export dialog opens, for the size it shows.
    export_height: f32,
    /// The theme the window was last drawn in, which pictures are drawn in.
    theme: RefCell<Option<Theme>>,
    /// Matches counted while drawing a picture, which has none marked.
    picture_found: Cell<usize>,
    selection_pill_enabled: bool,
    back: Vec<HistoryEntry>,
    forward: Vec<HistoryEntry>,
    pending_place: Option<ReadingPlace>,
    /// A size typed for the note beside this one, which the app hands over.
    size_beside: Option<u8>,
    drag_started: bool,
    edit: edit::EditState,
    /// Reading-side Split View state (vertical side-by-side or horizontal top/bottom).
    split_active: bool,
    pub paper: PaperMode,
    // (offset, travel) for each pane. Record the follower's new position
    // before dispatch so its next viewport notification cannot echo back.
    split_positions: [Option<(f32, f32)>; 2],
    split_scroll_id: Id,
    split_viewport_bounds: Cell<iced::Rectangle>,
    /// Whether the last drawn bar showed Search as a button with its
    /// drop-down open.
    search_drop_down: Cell<bool>,
    escape_handled: bool,
}

crate::ui::reading::shell::reader_shell!(MarkdownWindow, bool, split_on);

impl Drop for MarkdownWindow {
    fn drop(&mut self) {
        self.watching.store(false, Ordering::Relaxed);
    }
}

type LoadResult = Result<(String, prev_store::atomic::FileIdentity), String>;

/// The text without the mark it may begin with: shown, that would hide the
/// first heading. A save puts it back.
fn read_revision(path: &Path) -> std::io::Result<(String, prev_store::atomic::FileIdentity)> {
    /// Far more than anyone writes, and as much as can be laid out.
    const MOST: u64 = 64 * 1024 * 1024;
    let identity = prev_store::atomic::FileIdentity::of_path(path)?;
    let bytes = prev_store::paths::read_regular(path, MOST)?;
    let mut text = String::from_utf8(bytes).map_err(std::io::Error::other)?;
    if text.starts_with(edit::MARK) {
        text.drain(..edit::MARK.len());
    }
    identity.require_at(path)?;
    Ok((text, identity))
}

fn read(path: PathBuf) -> oneshot::Receiver<LoadResult> {
    let (sender, receiver) = oneshot::channel();
    let _ = std::thread::Builder::new().spawn(move || {
        let _ = sender.send(read_revision(&path).map_err(|error| error.to_string()));
    });
    receiver
}

fn file_signature(path: &Path) -> Option<prev_store::atomic::FileIdentity> {
    prev_store::atomic::FileIdentity::of_path(path).ok()
}

/// Polls the file on a thread and yields when it changes, until `watching`
/// is cleared.
fn watch(path: PathBuf, watching: Arc<AtomicBool>) -> std::io::Result<mpsc::UnboundedReceiver<()>> {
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
        })?;
    Ok(receiver)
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
            markdown::Item::Table { columns, rows } => {
                for column in columns {
                    image_urls(&column.header, urls);
                }
                for cell in rows.iter().flat_map(|row| row.cells()) {
                    image_urls(cell, urls);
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

// Reject remote pictures before queuing any file work for them.
fn local_reference(reference: &str) -> Option<&str> {
    let path = reference.split(['?', '#']).next()?;
    (!path.is_empty()
        && !path.starts_with("mailto:")
        && (!path.contains("://") || path.starts_with("file://")))
    .then_some(path)
}

/// Resolves a link or image reference against the document's folder.
fn local_target(document: &Path, reference: &str) -> Option<PathBuf> {
    let reference = local_reference(reference)?;
    if let Some(raw) = reference.strip_prefix("file://") {
        let decoded = percent_decode_path(raw)?;
        let raw_path = PathBuf::from(raw);
        let decoded_path = PathBuf::from(&decoded);
        return Some(
            if decoded != raw && raw_path.exists() && !decoded_path.exists() {
                raw_path
            } else {
                decoded_path
            },
        );
    }
    let decoded = percent_decode_path(reference)?;
    let base = document.parent().unwrap_or(Path::new("."));
    let raw_path = base.join(reference);
    let decoded_path = base.join(&decoded);
    Some(
        if decoded != reference && raw_path.exists() && !decoded_path.exists() {
            raw_path
        } else {
            decoded_path
        },
    )
}

// Image links load automatically. Resolve both paths on the worker, including
// symlinks and encoded parent components, before reading any picture data.
fn picture_path(document: &Path, url: &str) -> Option<PathBuf> {
    let folder = document.parent()?.join(".").canonicalize().ok()?;
    let path = local_target(document, url)?.canonicalize().ok()?;
    path.starts_with(folder).then_some(path)
}

fn load_image(path: PathBuf, defer: bool) -> Option<Picture> {
    use pictures::Source;
    let revision = file_signature(&path)?;
    if revision.len > 128 << 20 {
        return None;
    }
    let source = match filetype::detect_path(&path).ok()?? {
        FileKind::Image(format) => {
            Source::Raster(Arc::new(revision.read_current(&path).ok()?), format)
        }
        FileKind::Svg => Source::Vector(
            prev_image::svg::Svg::parse(&revision.read_current(&path).ok()?).ok()?,
            2.,
        ),
        _ => return None,
    };
    revision.require_at(&path).ok()?;
    let mut picture = if defer
        && let Source::Raster(bytes, format) = &source
        && let Some(size) = prev_image::decode::still_size(bytes, *format)
    {
        Picture::deferred(source, size)
    } else {
        let frame = source.render()?;
        let width = match &source {
            Source::Raster(..) => frame.width as f32,
            Source::Vector(svg, _) => svg.size().0,
        };
        Picture::new(source, frame, width)
    };
    picture.revision = Some(revision);
    Some(picture)
}

impl MarkdownWindow {
    /// Bytes of decoded pictures held by this window.
    #[cfg(test)]
    fn picture_bytes(&self) -> usize {
        let images: usize = self.images.values().map(Picture::bytes).sum();
        let rich = self.rich.values().map(|output| match output {
            rich::RichOutput::Ready { picture, .. } => picture.bytes(),
            _ => 0,
        });
        images + rich.sum::<usize>()
    }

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

    fn watch_changes(&mut self) -> Task<Message> {
        match watch(self.path.clone(), Arc::clone(&self.watching)) {
            Ok(changes) => Task::run(changes, |()| Message::FileChanged),
            Err(_) => {
                self.notice.get_or_insert_with(|| {
                    "Cove couldn’t watch this file. Reopen it to see changes from other apps."
                        .into()
                });
                Task::none()
            }
        }
    }

    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        let mut window = Self {
            shell: Default::default(),
            file_edits: Default::default(),
            path: path.clone(),
            items: Vec::new(),
            front: Default::default(),
            counts: (0, 0),
            error: None,
            images: HashMap::new(),
            load_generation: 0,
            content_revision: 0,
            matches: Default::default(),
            text_hashes: Default::default(),
            paper_theme: RefCell::new(None),
            images_requested: Default::default(),
            images_failed: Default::default(),
            pending_picture: None,
            pending_print: None,
            printing: Arc::new(()),
            rich: HashMap::new(),
            rich_requested: Default::default(),
            rich_batch: Arc::new(()),
            rich_show_source: Default::default(),
            effects: Vec::new(),
            watching: Arc::new(AtomicBool::new(true)),
            font_size: NORMAL_SIZE,
            source: Arc::default(),
            chrome: chrome::State::default(),
            blocks: Vec::new(),
            block_keys: Arc::default(),
            geometry: position::Geometry::default(),
            measured: None,
            query: String::new(),
            current: None,
            focused_at: None,
            found: Cell::new(0),
            results: Default::default(),
            highlights: Default::default(),
            inspector: false,
            inspector_width: component::SIDE_SHEET_RESIZE,
            full_width: false,
            ask_destination: Default::default(),
            scroll_id: Id::unique(),
            search_id: Id::unique(),
            export: None,
            export_height: 0.0,
            theme: RefCell::new(None),
            picture_found: Cell::new(0),
            selection_pill_enabled: true,
            back: Vec::new(),
            forward: Vec::new(),
            pending_place: None,
            size_beside: None,
            drag_started: false,
            edit: edit::EditState::default(),
            split_active: false,
            paper: PaperMode::Original,
            split_positions: [None; 2],
            split_scroll_id: Id::unique(),
            split_viewport_bounds: Cell::default(),
            search_drop_down: Cell::default(),
            escape_handled: false,
        };
        let initial = path.clone();
        let load = Task::perform(read(path), move |result| {
            Message::FileLoaded(
                0,
                initial,
                result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
            )
        });
        let changes = window.watch_changes();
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
        let Some(orientation) = self.shell.position_reference(action, self.split_active) else {
            return Task::none();
        };
        self.split_active = true;
        self.update(Message::SetSplitOrientation(orientation))
    }

    pub fn notice(&self) -> Option<&str> {
        self.shell.notice()
    }

    pub fn dismiss_notice(&mut self, text: &str) {
        self.shell.dismiss_notice(text);
    }

    pub fn split_view_active(&self) -> bool {
        self.split_active
    }

    /// Restores the remembered per-file outline sidebar state.
    pub fn restore_outline(&mut self, open: bool) {
        self.chrome.outline = open;
        self.chrome.outline_dirty = false;
    }

    /// The revision loaded or last saved by this reader, even before the
    /// watcher has noticed a replacement at the same path.
    pub fn file_identity(&self) -> Option<&prev_store::atomic::FileIdentity> {
        self.edit.disk_identity.as_ref()
    }

    /// No text, editing state or history goes into a saved session.
    pub fn session_file(&self) -> Option<(&prev_store::atomic::FileIdentity, bool)> {
        Some((self.file_identity()?, self.chrome.outline))
    }

    pub fn take_outline_change(&mut self) -> Option<bool> {
        std::mem::take(&mut self.chrome.outline_dirty).then_some(self.chrome.outline)
    }

    pub fn forget_reading_place(&mut self) {
        self.chrome.outline_dirty = false;
    }

    pub fn laser_active(&self) -> bool {
        self.laser.active && !self.edit.active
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
        self.overflow = false;
        self.edit.more = false;
        self.chrome.name = None;
        self.chrome.search = false;
        self.chrome.search_focused = false;
        self.chrome.outline_overlay = false;
        self.commit_text_size()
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
        debug_assert_eq!(
            prev_store::paths::canonical(&self.path),
            prev_store::paths::canonical(&owner.path)
        );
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

    /// Why the file is not all this window shows, and what to do about it.
    /// `None` when dragging the file takes everything along.
    pub fn file_gap(&self) -> Option<String> {
        if self.is_saving() {
            return Some(crate::fl!("drag-saving"));
        }
        if self.has_unsaved_edits() {
            let save = crate::drag::how_to_save();
            return Some(crate::fl!("drag-markdown-unsaved", save = save));
        }
        let stale = |id| file_signature(&self.path).as_ref() != Some(id);
        (self.edit.external_change || self.edit.disk_identity.as_ref().is_some_and(stale))
            .then(|| crate::fl!("drag-changed-outside"))
    }

    pub fn is_saving(&self) -> bool {
        self.edit.saving
    }

    pub fn save_failed(&self) -> bool {
        self.edit.last_save_failed || self.edit.external_change
    }

    /// Confirm the file identity again at the time of sharing.
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        let mut status = self.held_share_status();
        if status.permits(true) {
            status.stale = file_signature(&self.path) != self.edit.disk_identity;
        }
        status
    }

    /// For repainting menus only. A transfer must call share_status.
    pub fn held_share_status(&self) -> crate::share_macos::ShareStatus {
        if self.edit.external_change
            || self.edit.last_save_failed
            || self.file_edits.another_writer()
        {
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
            stale: self.edit.disk_identity.is_none(),
            ..Default::default()
        }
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

/// The page's own colours on `paper`.
fn paper_style(paper: PaperMode, theme: &Theme) -> container::Style {
    if paper == PaperMode::Original {
        return bar::reading_page(theme).color(reading_text(theme));
    }
    let [r, g, b, _] = paper.page();
    container::Style::default()
        .background(iced::Color::from_rgb8(r, g, b))
        .color(reading_text(theme))
}
