//! One PDF document window: opening and unlocking, the toolbar, sidebar,
//! slideshow and printing around the page canvas.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::ui::dir::column;
use crate::{column, row};
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::{
    Id, container, image, mouse_area, operation, scrollable, space, text, text_input,
};
use iced::{Center, Color, Element, Fill, Length, Task};
use prev_pdf::engine::{Engine, LinkTarget, OutlineItem};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, DocumentInfo, FileStamp, Opened, RenderPool, flatten};
use prev_store::atomic::{self, FileIdentity};
use prev_store::bookmarks::{self, Bookmark, BookmarkStore};

use super::bench::{self, Bench, Step};
use super::canvas::PageCanvas;
use super::layout::{Area, Fit, Placement, ViewMode};
use super::viewer::editing::EditMessage;
use super::viewer::{PdfMessage, PdfViewer, Request, Zoom};

mod bookmarks_ui;
mod contents;
mod linked;
#[cfg(target_os = "macos")]
mod paired;
#[cfg(target_os = "macos")]
pub use paired::{Comparison, PaneAction};
mod drag_ui;
pub use drag_ui::{
    CardLook, DropTarget, Fade, JOIN_HINT, JOIN_LINE, JOIN_LINES, JOIN_TITLE, JOIN_TITLES,
    NEW_WINDOW_HINT, NEW_WINDOW_LINE, NEW_WINDOW_TITLE, PAGES_REVEAL_WIDTH, WindowCards,
    drop_card_bounds, join_card_bounds, join_card, join_overlay, new_window_overlay, redraws,
};
#[cfg(target_os = "macos")]
mod first_draw;
pub mod laser;
pub(super) mod markup_ui;
#[cfg(target_os = "macos")]
pub use markup_ui::arranging::Change as MarkupArrange;
pub use markup_ui::{ColorPalette, ColorPrefs, IMAGE_MARKUP_BAR_HEIGHT};
mod note_folders_ui;
#[cfg(target_os = "macos")]
mod page_editor;
mod pages_ui;
mod results;
#[cfg(target_os = "macos")]
mod sharpen;
#[cfg(target_os = "macos")]
pub mod ask;
#[cfg(all(test, target_os = "macos"))]
mod place_tests;
#[cfg(target_os = "macos")]
mod reading_bar;
#[cfg(target_os = "macos")]
pub use markup_ui::favorites::FavoriteEvent;
#[cfg(target_os = "macos")]
pub use reading_bar::arranging::ToolbarSettings;
mod sidebar_cards;
mod sidebar_clear;
mod siblings;
pub use siblings::TabChanges;
mod thumbnail_ghost;
#[cfg(target_os = "macos")]
use reading_bar::customize::Customizing;
#[cfg(target_os = "macos")]
pub use reading_bar::customize::{
    Customize, FullLayout as FullScreenBarLayout, Layout as ReadingBarLayout,
};
pub mod reading_scroll;
#[cfg(all(test, target_os = "macos"))]
mod save_tests;
#[cfg(target_os = "macos")]
mod tips;
use crate::i18n::Describe;
use crate::image::editor::spawn;
use crate::portal;
use crate::shortcuts::Action;
#[cfg(not(target_os = "macos"))]
use crate::ui::button;
use crate::ui::button::Kind;
use crate::ui::component::{self, Backdrop};
use crate::ui::resize::{self, Drag, Width};
use crate::ui::{self, Icon, Type, icon, style};
pub use markup_ui::{LoadedSignature, Menu, SignatureTab};
pub use pages_ui::{ExportMessage, PageAction};

const SIDEBAR_WIDTH: Width = Width::new(232.0, 216.0, 480.0);
/// Sidebar width not taken by a thumbnail: margins, frame and scrollbar.
const THUMBNAIL_INSET: f32 = 40.0;
const THUMBNAIL_SPACING: f32 = 41.0;
/// Space before the actual paper in each thumbnail row.
const THUMBNAIL_LEAD: f32 = 7.0;
const LINE_SCROLL: f32 = 48.0;
/// Quiet time after an edit before the document is written.
const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(1500);
/// How long Return in the name popover waits for saves/exports to settle before
/// reporting "Still saving. Try again in a moment.".
#[cfg(target_os = "macos")]
const RENAME_SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Decrements a PDF window's running-export counter when dropped.
pub struct ExportGuard(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for ExportGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn write_document(
    path: &Path,
    bytes: &[u8],
    keep_original: bool,
    figures: bool,
    expected: Option<&FileStamp>,
) -> Result<FileStamp, String> {
    let expected = expected.map(|stamp| FileIdentity {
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
    });
    if let Some(expected) = &expected {
        expected
            .require_at(path)
            .map_err(|error| error.to_string())?;
    }
    if keep_original && let Some(store) = prev_store::versions::VersionStore::default_location() {
        store
            .keep(path)
            .map_err(|error| crate::fl!("pdf-keep-original-failed", error = error.to_string()))?;
    }
    let saved = match expected.as_ref() {
        Some(stamp) if figures => atomic::write_pdf_revision(path, bytes, stamp),
        _ => atomic::write_if_unchanged(path, bytes, expected.as_ref()),
    }
        .map_err(|error| error.to_string())?;
    Ok(FileStamp {
        len: saved.len,
        #[cfg(unix)]
        dev: saved.dev,
        #[cfg(unix)]
        ino: saved.ino,
        #[cfg(unix)]
        mtime_sec: saved.mtime_sec,
        #[cfg(unix)]
        mtime_nsec: saved.mtime_nsec,
        #[cfg(not(unix))]
        modified: saved.modified,
    })
}

/// Wish 197: the banner when saving `path` failed with `error`. A failure
/// inside the PDF library (MuPDF's own words, such as "An FFI function
/// call returned a null ptr") is told in plain words, its own words going
/// to the log for whoever looks into it. A write refused because the file
/// is locked in Finder says so, without asking to unlock it: after a
/// failed save the window writes nothing more to the file, so unlocking
/// would not let it save, and the way to keep the changes is a copy. Any
/// other reason (the file changed by another app, the disk full) is named
/// as before.
fn save_failed_notice(path: &Path, error: &prev_pdf::engine::Error) -> String {
    match error {
        prev_pdf::engine::Error::Engine(detail) => {
            eprintln!(
                "Cove could not save {}: the PDF library said: {detail}",
                path.display()
            );
            crate::fl!("pdf-save-failed-internal")
        }
        prev_pdf::engine::Error::Write(detail) if crate::saving::locked_in_finder(path) => {
            eprintln!("Cove could not save {}: {detail}", path.display());
            crate::fl!("pdf-save-failed-locked")
        }
        other => crate::fl!("pdf-save-failed", error = other.describe()),
    }
}

/// `bytes` in a new file only the user can read, deleted when the path
/// is dropped.
fn private_copy(bytes: &[u8]) -> Result<tempfile::TempPath, String> {
    use std::io::Write;
    let mut file = tempfile::Builder::new()
        .prefix("prev-print-")
        .suffix(".pdf")
        .tempfile()
        .map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.flush().map_err(|error| error.to_string())?;
    Ok(file.into_temp_path())
}

fn engine() -> Arc<dyn Engine> {
    static ENGINE: OnceLock<Arc<dyn Engine>> = OnceLock::new();
    Arc::clone(ENGINE.get_or_init(|| Arc::new(MupdfEngine)))
}

fn render_pool() -> Arc<RenderPool> {
    static POOL: OnceLock<Arc<RenderPool>> = OnceLock::new();
    Arc::clone(POOL.get_or_init(|| RenderPool::new(render_threads())))
}

/// Threads that draw PDF pages. On a Mac, all of its cores but
/// [`RENDER_CORES_LEFT`], up to [`RENDER_THREADS_MAX`]: Apple Silicon's
/// second core group is fast too, and a full-screen page on a Retina
/// display is 35 to 60 tiles. Elsewhere, the engine's own choice.
#[cfg(target_os = "macos")]
fn render_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, |count| count.get().saturating_sub(RENDER_CORES_LEFT))
        .clamp(1, RENDER_THREADS_MAX)
}

#[cfg(not(target_os = "macos"))]
fn render_threads() -> usize {
    RenderPool::default_threads()
}

/// Cores left for the interface, the document threads and the system.
#[cfg(target_os = "macos")]
const RENDER_CORES_LEFT: usize = 4;
/// Chosen by measuring on an 18-core M5 Pro; see `crates/prev-speed`.
#[cfg(target_os = "macos")]
const RENDER_THREADS_MAX: usize = 14;

/// The smallest a document window gets: room for the PDF toolbar's
/// "More" button whole, with floating bars too, which keep a margin and a
/// padding on each side.
pub const MIN_WINDOW: iced::Size = iced::Size::new(420.0, 320.0);

/// The search field in the toolbar, and how much wider it grows when
/// there is room.
#[cfg(not(target_os = "macos"))]
const SEARCH_WIDTH: f32 = 200.0;
#[cfg(not(target_os = "macos"))]
const SEARCH_GROWTH: f32 = 160.0;
/// When the search field moves into "More", among the toolbar's slots.
#[cfg(not(target_os = "macos"))]
const SEARCH_SLOT_ORDER: u8 = 4;
/// Back and Forward move together after the other optional tools.
#[cfg(not(target_os = "macos"))]
const NAVIGATION_SLOT_ORDER: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Main,
    Markup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sidebar {
    Thumbnails,
    Contents,
    Notes,
    Bookmarks,
    Search,
}

enum State {
    Opening(DocumentHandle),
    Locked {
        handle: DocumentHandle,
        password: String,
        wrong: bool,
    },
    Ready(Box<PdfViewer>),
    Failed(String),
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone)]
pub enum ContextTarget {
    Bookmark(usize),
    Note(usize, String),
    Thumbnail(usize),
    Folder(u64),
    Toolbar,
    MarkupToolbar,
}

/// Filter category for the Highlights & Notes sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoteFilter {
    #[default]
    All,
    Highlights,
    NotesAndText,
    DrawingsAndShapes,
}

impl NoteFilter {
    pub const ALL: [Self; 4] = [
        Self::All,
        Self::Highlights,
        Self::NotesAndText,
        Self::DrawingsAndShapes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Markup",
            Self::Highlights => "Highlights",
            Self::NotesAndText => "Notes & Text",
            Self::DrawingsAndShapes => "Drawings & Shapes",
        }
    }

    pub fn matches(self, kind: &prev_pdf::annotation::Kind) -> bool {
        use prev_pdf::annotation::Kind;
        match self {
            Self::All => true,
            Self::Highlights => matches!(kind, Kind::Markup { .. }),
            Self::NotesAndText => matches!(kind, Kind::Note | Kind::FreeText),
            Self::DrawingsAndShapes => matches!(
                kind,
                Kind::Ink(_)
                    | Kind::Line { .. }
                    | Kind::Square
                    | Kind::Circle
                    | Kind::PolyLine(_)
                    | Kind::Polygon(_)
                    | Kind::Stamp
                    | Kind::Redact
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Reading(crate::ui::reading::controls::Control),
    Opened(Result<Opened, String>),
    PasswordChanged(String),
    SubmitPassword,
    Unlocked(Result<Option<DocumentInfo>, String>),
    Viewer(PdfMessage),
    PillHighlight,
    PillCopy,
    PillCopiedDone(u64),
    PillNote {
        page: usize,
        point: prev_pdf::geometry::Point,
    },
    #[cfg(target_os = "macos")]
    PillLookUp,
    #[cfg(target_os = "macos")]
    ContextMenu {
        x: f32,
        y: f32,
    },
    #[cfg(target_os = "macos")]
    SplitImageContext {
        x: f32,
        y: f32,
    },
    #[cfg(target_os = "macos")]
    ContextPageReady(Box<sharpen::ContextPage>),
    #[cfg(target_os = "macos")]
    FigureCopied(prev_pdf::worker::Ticket, u64, usize, Vec<prev_pdf::sharpen::Enhancement>, Result<crate::paste::FigureData,String>),
    #[cfg(target_os = "macos")]
    Sharpened(
        prev_pdf::worker::Ticket,
        u64,
        prev_pdf::sharpen::Enhancements,
        Result<(), String>,
    ),
    #[cfg(target_os = "macos")]
    EnhancedTarget(
        prev_pdf::worker::Ticket,
        u64,
        Result<Option<PathBuf>, String>,
    ),
    #[cfg(target_os = "macos")]
    AskReady(Box<ask::Capture>, Result<crate::ask::Draft, String>),
    #[cfg(target_os = "macos")]
    OpenContextMenu {
        capture: Option<Box<ask::Capture>>,
        surface: usize,
        x: f32,
        y: f32,
        word_only: bool,
    },
    #[cfg(target_os = "macos")]
    CopyNoteText(String),
    #[cfg(target_os = "macos")]
    RevealInFinder,
    #[cfg(target_os = "macos")]
    ShowShareMenu,
    #[cfg(target_os = "macos")]
    PastedOnPage(
        usize,
        prev_pdf::geometry::Point,
        u64,
        Result<crate::paste::Clip, String>,
    ),
    #[cfg(target_os = "macos")]
    OpenReadingAssistant,
    #[cfg(target_os = "macos")]
    ReadingBarPressed,
    #[cfg(target_os = "macos")]
    SidebarContext(ContextTarget),
    #[cfg(target_os = "macos")]
    Customize(Customize),
    #[cfg(target_os = "macos")]
    ToolbarChanged(Box<ToolbarSettings>),
    #[cfg(target_os = "macos")]
    Favorite(FavoriteEvent),
    #[cfg(target_os = "macos")]
    MainMarkupOption(prev_store::settings::MarkupItem, Menu, bool),
    #[cfg(target_os = "macos")]
    ToolbarMenu(Bar, Option<Menu>, bool),
    #[cfg(target_os = "macos")]
    ReadingBarChanged(ReadingBarLayout),
    #[cfg(target_os = "macos")]
    FullScreenBarChanged(FullScreenBarLayout),
    MarkupSettingChanged(super::viewer::editing::ToolSetting),
    ColorPrefsChanged(ColorPrefs),
    OpenColorPicker(ColorPalette, prev_pdf::annotation::Rgb),
    ColorPickerAction(crate::ui::color_picker::Action),
    ColorEyedropperPicked(Option<[u8; 3]>),
    MarkupSwatchClicked(ColorPalette, usize, prev_pdf::annotation::Rgb),
    #[cfg(target_os = "macos")]
    MarkupBarChanged(prev_store::settings::MarkupBar),
    #[cfg(target_os = "macos")]
    ArrangeMarkup(markup_ui::arranging::Change),
    #[cfg(target_os = "macos")]
    MarkupOption(prev_store::settings::MarkupItem, Menu, bool),
    #[cfg(target_os = "macos")]
    MarkupExtras(crate::ui::reading::cascade::Event<Menu>),
    #[cfg(target_os = "macos")]
    StripLaser,
    Laser(laser::Event),
    LaserPrefsChanged(
        [u8; 3],
        bool,
        bool,
        prev_store::settings::LaserTrailDuration,
        prev_store::settings::LaserSize,
    ),
    ToggleNoteFilter,
    SetNoteFilter(NoteFilter),
    /// Opens or closes the Notes sidebar's Markup Actions menu.
    NoteActions(bool),
    /// Opens or closes the Bookmarks sidebar's Bookmark Actions menu.
    BookmarkActions(bool),
    /// Bookmark Actions' first row: bookmarks (or un-bookmarks) the page on
    /// screen, exactly as the Bookmark shortcut does.
    BookmarkThisPage,
    #[cfg(target_os = "macos")]
    ReadingShortcut(Action),
    #[cfg(target_os = "macos")]
    ChooseReadingHand,
    /// The reading toolbar's Add Note button: turns the Note tool on without
    /// opening Markup, or turns it off when it is already on.
    ReadingAddNoteButton,
    /// Turns Add Note off and returns to the previous reading pointer.
    StopReadingNote,
    /// Escape pressed while editing a note card (commits or closes inline color
    /// strip, keeps Add Note on, and suppresses the paired
    /// `Message::EscapeCaptured` so the same keypress does nothing more).
    EscapeNoteEdit,
    #[cfg(target_os = "macos")]
    ToggleNamePopover,
    #[cfg(target_os = "macos")]
    CloseNamePopover,
    #[cfg(target_os = "macos")]
    NamePopoverAction(iced::widget::text_editor::Action),
    #[cfg(target_os = "macos")]
    RenameSubmitted,
    #[cfg(target_os = "macos")]
    RenameWaitOver(u64),
    #[cfg(target_os = "macos")]
    Renamed(Result<prev_pdf::worker::RenameMove, prev_pdf::engine::Error>),
    ShowSidebar(Option<Sidebar>),
    CloseResults,
    ResultsScrolled(Viewport),
    RailScrolled(Sidebar, f32),
    ThumbnailsScrolled(Viewport),
    #[cfg(target_os = "macos")]
    PageInputFocused,
    PageInputChanged(String),
    PageInputSubmitted,
    /// The page field lost focus without Return: cancel the edit.
    PageInputLeft,
    /// The search field gained or lost keyboard focus.
    SearchFocusChanged(bool),
    DismissSearchInput,
    SearchReturn {
        previous: bool,
    },
    #[cfg(target_os = "macos")]
    SearchDropdown(bool),
    #[cfg(target_os = "macos")]
    FoldFindField,
    #[cfg(target_os = "macos")]
    ClearSearch,
    #[cfg(target_os = "macos")]
    Tips(bool),
    ModeSelected(ModeChoice),
    ToggleBookmark(usize),
    ClearBookmarks,
    RenameBookmark(usize),
    BookmarkTitleChanged(String),
    SaveBookmarkTitle,
    BookmarkTitleLoaded(usize, u64, String),
    OutlineLoaded(u64, u64, Vec<OutlineItem>),
    ToggleOutline(Vec<usize>),
    BenchIdleDone,
    Print,
    /// A copy of the document as shown, edits included, written to a
    /// private file for printing; the file goes when the message does.
    PrintReady(Result<Arc<tempfile::TempPath>, String>),
    PrintFinished(Result<(), String>),
    OpenUriFinished(Result<(), String>),
    DismissNotice,
    SidebarResized(Drag),
    InspectorResized(Drag),
    AutosaveDue(u64),
    Saved(u64, u64, Result<(), String>),
    /// A save found nothing the file lacked, by the engine's account,
    /// and wrote nothing.
    SavedNothing(u64, u64),
    /// The answer to closing with edits prev could not write.
    Unsaved(UnsavedChoice),
    ToggleMarkupBar,
    Overflow(Option<Bar>),
    Menu(Option<Menu>),
    PinPageTools,
    LeavePageTools,
    Edit(EditMessage),
    NotesLoaded(u64, u64, prev_pdf::worker::DocumentAnnotations),
    NotesLoadFailed(u64, String),
    ShowAnnotation(usize, String),
    ToggleNoteExpanded(usize, String),
    ToggleNoteColorStrip(usize, String),
    CloseNoteColorStrip,
    SetNoteColor(usize, String, prev_pdf::annotation::Rgb),
    NoteColorReady {
        page: usize,
        id: String,
        color: prev_pdf::annotation::Rgb,
        ticket: u64,
        annotation: Option<Box<prev_pdf::annotation::Annotation>>,
    },
    OpenNoteCustomColor(usize, String, prev_pdf::annotation::Rgb),
    NoteCustomColorAction(crate::ui::color_picker::Action),
    DeleteNote(usize, String),
    ClearNotes,
    ConfirmClearNotes(u64, Result<prev_pdf::worker::DocumentAnnotations, String>),
    NewNoteFolder,
    ToggleNoteFolder(u64),
    RenameNoteFolder(u64),
    NoteFolderName(String),
    SaveNoteFolderName,
    DeleteNoteFolder(u64),
    MoveNote(usize, String, Option<u64>),
    NoteCardPressed(usize, String, iced::Point),
    NoteCardReleased(usize, String),
    NoteDragMoved(iced::Point),
    NoteFolderHovered(Option<u64>, bool),
    NoteDragReleased,
    FocusNoteTitle,
    FocusNoteBody,
    SubmitNoteTitle,
    EditSidebarNote(usize, String),
    SidebarNoteReady {
        page: usize,
        id: String,
        edit_count: u64,
        annotation: Option<Box<prev_pdf::annotation::Annotation>>,
    },
    SignaturesLoaded(Vec<LoadedSignature>),
    PlaceSignature(usize),
    RemoveSignature(usize),
    NewSignature,
    SignatureTab(SignatureTab),
    SignatureStroke(Vec<(f32, f32)>),
    ClearSignature,
    SignatureText(String),
    SignaturePenWidth(f32),
    SignatureInk([u8; 3]),
    SignatureDescription(String),
    ChooseSignatureImage,
    SignatureImageChosen(Result<Vec<PathBuf>, String>),
    SignatureImageMade(Result<Vec<u8>, String>),
    SaveSignature,
    SignatureSaved(Result<(), String>),
    CancelSignature,
    PageAction(PageAction),
    PagesCopied(usize, Result<Vec<u8>, String>),
    InsertChosen(Result<Vec<PathBuf>, String>),
    InsertRead(u64, Result<Vec<Vec<u8>>, String>),
    ThumbnailPressed(usize),
    ThumbnailsMoved(iced::Point),
    ThumbnailsViewportMoved(iced::Point),
    ThumbnailsLeft,
    /// The mouse button was let go anywhere in the window.
    ThumbnailsReleased,
    Export(ExportMessage),
    ConfirmRedactions(bool),
    RedactCountLoaded(
        u64,
        u64,
        u64,
        Result<prev_pdf::worker::DocumentAnnotations, String>,
    ),
    /// An image annotation let go over the sidebar, rendered: where among
    /// the pages it goes, its page and id, and whether it moves there.
    AnnotationRendered(
        Result<prev_pdf::engine::Bitmap, String>,
        usize,
        usize,
        String,
        bool,
    ),
    ApplyRedactions,
    ApplyConfirmedRedactions(u64),
    /// Turns floating, auto-hiding toolbars on or off; the app handles it.
    ToggleFloatingBars,
    /// Opens the settings window; the app handles it.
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
    /// A message from the app's panel in this window's side, which the
    /// app takes back.
    Side(crate::ui::Outside),
    ToggleInspector,
    MetadataLoaded(prev_pdf::engine::Metadata),
    /// What the clipboard held when Paste was pressed.
    Pasted(Result<crate::paste::Clip, String>),
    ImageStamp(usize, u64, Result<crate::paste::Clip, String>),
    /// Clipboard text, read without wl-clipboard.
    PastedText(Option<String>),
    /// An area dragged out of the document, rendered.
    AreaDragReady(Result<prev_pdf::engine::Bitmap, String>),
    /// Pages dragged out of the window, as a PDF.
    PagesDragReady(Vec<usize>, Result<drag_ui::PagesDragFile, String>),
    /// An image file dropped on a page, decoded, and where it goes.
    DroppedImage(Option<prev_pdf::engine::Bitmap>, Option<(f32, f32)>),
    /// Dragging the document title in the reading bar starts a native file drag.
    DragDocumentTitle,
    /// On-disk PDF watcher saw the file identity change.
    FileChangedOnDisk,
    /// Background reopen for automatic live reload finished.
    LiveReloadOpened(u64, Result<Opened, String>),
    /// Toggles same-document Split View in the current orientation.
    ToggleSplitView,
    LinkScrolling,
    /// Opens Split View in the chosen orientation, or closes it if already
    /// open in that exact orientation.
    ToggleSplitOrientation(prev_store::settings::SplitOrientation),
    /// Flips Split View between Side by Side (vertical) and Top & Bottom (horizontal).
    SetSplitOrientation(prev_store::settings::SplitOrientation),
    /// Messages belonging to the secondary Split View pane.
    SplitViewer(PdfMessage),
    /// Dragging the divider between primary and split panes.
    SplitResized(Drag),
    /// Edge-scroll tick while dragging a file over the sidebar.
    ThumbDragScrollTick,
    /// Cascading `Open File` submenu events inside the `…` (More) menu.
    OpenMenu(crate::ui::reading::open_menu::OpenMenuEvent),
    /// Emitted when the user picks a recent file or Finder from `…` -> `Open File`.
    OpenFileRequest(crate::ui::reading::open_menu::OpenRequest),
    /// A `…` ▸ Split View choice the app performs for the whole window:
    /// comparing two tabs side by side, or linking their scrolling.
    WindowAction(Action),
    /// `…` ▸ Page Layout ▸ Page Margins: the app saves it for every PDF.
    WidthMarginsChosen(prev_store::settings::WidthMargins),
}

/// Whether this tab can be shown beside another and is currently paired.
/// The app owns the pair; the `…` menu only shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pairing {
    pub available: bool,
    pub paired: bool,
}

/// Changes the app applies to the window itself, files it opens, or, for
/// an image's markup, a picture for the image window's sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    EnterFullscreen,
    LeaveFullscreen,
    Quit,
    Open(Vec<PathBuf>),
    ToSidebar(prev_pdf::engine::Bitmap),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeChoice(pub ViewMode);

/// What to do on closing a window whose edits prev could not write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    Cancel,
    Discard,
    Export,
}

impl ModeChoice {
    #[cfg(not(target_os = "macos"))]
    fn label(self) -> String {
        match self.0 {
            ViewMode::Continuous => crate::fl!("pdf-view-continuous"),
            ViewMode::SinglePage => crate::fl!("pdf-view-single-page"),
            ViewMode::TwoPages => crate::fl!("pdf-view-two-pages"),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn icon(self) -> Icon {
        match self.0 {
            ViewMode::Continuous => Icon::ViewDay,
            ViewMode::SinglePage => Icon::Draft,
            ViewMode::TwoPages => Icon::TwoPager,
        }
    }
}

/// The page layouts the non-Mac toolbar offers; on a Mac they live in
/// `…` ▸ Page Layout.
#[cfg(not(target_os = "macos"))]
const MODES: [ModeChoice; 2] = [
    ModeChoice(ViewMode::Continuous),
    ModeChoice(ViewMode::TwoPages),
];

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenamePhase {
    Editing,
    WaitingToSettle { target: PathBuf, wait_id: u64 },
    Renaming { target: PathBuf },
}

#[cfg(target_os = "macos")]
pub struct NamePopoverState {
    pub content: iced::widget::text_editor::Content,
    pub phase: RenamePhase,
    pub error: Option<String>,
}

fn sidebar_to_saved(sidebar: Option<Sidebar>) -> Option<prev_store::places::SavedSidebar> {
    use prev_store::places::SavedSidebar;
    Some(match sidebar? {
        Sidebar::Search => return None,
        Sidebar::Thumbnails => SavedSidebar::Thumbnails,
        Sidebar::Contents => SavedSidebar::Contents,
        Sidebar::Bookmarks => SavedSidebar::Bookmarks,
        Sidebar::Notes => SavedSidebar::Notes,
    })
}

fn saved_to_sidebar(saved: Option<prev_store::places::SavedSidebar>) -> Option<Sidebar> {
    use prev_store::places::SavedSidebar;
    match saved? {
        SavedSidebar::Thumbnails => Some(Sidebar::Thumbnails),
        SavedSidebar::Contents => Some(Sidebar::Contents),
        SavedSidebar::Bookmarks => Some(Sidebar::Bookmarks),
        SavedSidebar::Notes => Some(Sidebar::Notes),
        SavedSidebar::Outline => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum SidebarPlace {
    #[default]
    Clean,
    /// Opening or closing the sidebar changes the canvas width on the next
    /// layout pass; wait for that resize so Fit Width / Fit Page zoom is saved
    /// from the resized view rather than the stale pre-resize width.
    AwaitingResize,
    Dirty,
}

pub struct PdfWindow {
    restore_place: Option<prev_store::places::Place>,
    sidebar_place: SidebarPlace,
    pub path: PathBuf,
    state: State,
    sidebar: Option<Sidebar>,
    sidebar_width: Width,
    results: results::Results,
    canvas_id: Id,
    #[cfg(target_os = "macos")]
    first_draw: first_draw::FirstDraw,
    search_id: Id,
    search_focused: bool,
    #[cfg(target_os = "macos")]
    search_compact: std::cell::Cell<bool>,
    #[cfg(target_os = "macos")]
    search_open: std::cell::Cell<bool>,
    #[cfg(target_os = "macos")]
    tips: bool,
    #[cfg(target_os = "macos")]
    tips_body_height: std::cell::Cell<f32>,
    #[cfg(target_os = "macos")]
    reading_bar: ReadingBarLayout,
    #[cfg(target_os = "macos")]
    full_screen_bar: FullScreenBarLayout,
    #[cfg(target_os = "macos")]
    customizing: Option<Customizing>,
    #[cfg(target_os = "macos")]
    markup_layout: prev_store::settings::MarkupBar,
    #[cfg(target_os = "macos")]
    /// The favorite editor is a subview of Customize Toolbar.
    markup_customizing: Option<markup_ui::favorites::Draft>,
    #[cfg(target_os = "macos")]
    toolbar_favorites: Vec<prev_store::settings::Favorite>,
    #[cfg(target_os = "macos")]
    feedback_favorite: Option<u32>,
    #[cfg(target_os = "macos")]
    strip_laser_options: bool,
    #[cfg(target_os = "macos")]
    main_markup_anchor: bool,
    #[cfg(target_os = "macos")]
    markup_option_anchor: Option<prev_store::settings::MarkupItem>,
    #[cfg(target_os = "macos")]
    markup_option_in_more: bool,
    #[cfg(target_os = "macos")]
    markup_extras: crate::ui::reading::cascade::Cascade<Menu>,
    laser: laser::LaserState,
    /// Set when an Escape keypress is handled directly by a widget binding
    /// (such as committing a note edit), so the paired `Message::EscapeCaptured`
    /// from the same physical keypress does not fire a second Escape action.
    escape_handled: bool,
    /// The Hand that the Note tool replaced, to bring back when it is turned
    /// off. `None` while any other tool is in use.
    #[cfg(target_os = "macos")]
    note_return_pointer: Option<super::viewer::ReadingPointer>,
    /// Most recently chosen shape for the `S` tool letter (defaults to Rectangle).
    last_shape: super::markup::Shape,
    thumbnails_id: Id,
    /// Scroll offset and height of the thumbnail list.
    thumbnails_view: (f32, f32),
    page_input_id: Id,
    page_input: Option<String>,
    /// The page and view when the current page-number edit began. Moving
    /// away from them by any route abandons the edit.
    page_input_from: Option<(usize, super::layout::Area)>,
    /// View mode and fit to restore after a slideshow.
    slideshow: Option<(ViewMode, Fit)>,
    device_scale: f32,
    tab_active: bool,
    bookmarks: Vec<Bookmark>,
    editing_bookmark: Option<(usize, String)>,
    expanded_notes: std::collections::HashSet<(usize, String)>,
    note_filter: NoteFilter,
    note_filter_open: bool,
    /// The Notes sidebar's Markup Actions menu (New Folder…, Delete All…).
    note_actions_open: bool,
    /// The Bookmarks sidebar's Bookmark Actions menu.
    bookmark_actions_open: bool,
    note_color_strip: Option<(usize, String)>,
    note_custom_picker: Option<(usize, String, crate::ui::color_picker::State)>,
    notes_current_at: Option<u64>,
    note_folders: Vec<prev_store::note_folders::NoteFolder>,
    editing_note_folder: Option<(u64, String)>,
    note_folder_input_id: Id,
    note_drag: Option<note_folders_ui::NoteDrag>,
    bookmark_input_id: Id,
    bookmark_title_request: u64,
    pending_bookmark_titles: std::collections::HashMap<usize, u64>,
    viewer_generation: u64,
    outline_loaded: bool,
    outline_revision: u64,
    collapsed_outline: std::collections::HashSet<Vec<usize>>,
    bench: Option<Bench>,
    notice: Option<String>,
    effects: Vec<Effect>,
    save_generation: u64,
    saved_generation: u64,
    /// Latest `viewer.edits_sent()` count already covered by a completed save
    /// queued behind those edits on the document thread.
    edits_covered_by_save: u64,
    /// A whole-document PDF export (no page selection; plain, password,
    /// flattened or reduced) has been asked for in this window, after
    /// which the file may never receive later edits intact. Set once and
    /// never cleared; only File > Share reads it.
    exported_unwritten: bool,
    original_kept: bool,
    /// Previous file paths whose version history could not be relocated on
    /// rename, kept so redaction still forgets them once storage recovers.
    unrelocated_version_paths: Vec<PathBuf>,
    /// Honest warning from a failed version cleanup during redaction, kept so
    /// the redaction-applied notice does not hide it.
    redaction_version_warning: Option<String>,
    /// Notice held until the validated redacted PDF is actually written on disk.
    pending_redaction_notice: Option<(u64, String)>,
    /// On-disk identity recorded when the document opened and refreshed after
    /// each successful save or rename.
    last_known_stamp: Option<prev_pdf::worker::FileStamp>,
    /// Saves asked of the document thread whose answer has not come.
    saves_running: usize,
    /// Whole-document or image exports currently in flight for this window.
    exports_running: Arc<std::sync::atomic::AtomicUsize>,
    /// The last save failed and none has written the file since, so the
    /// document may hold edits the file lacks even when the engine finds
    /// nothing more to write.
    save_failed: bool,
    /// Set when an accepted page/file insertion failed to read so a pending
    /// Close asks the reader instead of silently closing over the error.
    insert_failed: bool,
    /// Asking whether to close without the edits prev could not write.
    unsaved_prompt: bool,
    /// The reader chose to close without them.
    discarded: bool,
    /// A notice that stays until dismissed: a save failed, so nothing
    /// more is written to the file.
    lasting_notice: Option<String>,
    markup_bar: bool,
    /// Wish #195: whether the window's tab row shows under the reading bar
    /// as drawn last, so Search keeps its match count off that row.
    tab_row: std::cell::Cell<bool>,
    menu: Option<Menu>,
    /// The toolbar whose "More" menu is open.
    overflow: Option<Bar>,
    page_tools_pinned: bool,
    open_menu: crate::ui::reading::open_menu::OpenMenuState,
    /// Set by the app after each change; read by `…` ▸ Split View.
    pub pairing: Pairing,
    recent_files: Vec<(String, PathBuf)>,
    #[cfg(target_os = "macos")]
    name_popover_id: Id,
    #[cfg(target_os = "macos")]
    name_popover: Option<NamePopoverState>,
    #[cfg(target_os = "macos")]
    expanded_bar_shown: std::cell::Cell<bool>,
    #[cfg(target_os = "macos")]
    rename_waits: u64,
    signatures: Vec<LoadedSignature>,
    signature_dialog: Option<markup_ui::SignatureDialog>,
    notes: Vec<(usize, Vec<prev_pdf::annotation::Annotation>)>,
    /// Unloaded-page sidebar note color changes accepted by Cove and waiting
    /// for their annotation fetch before the worker mutation queues.
    pending_note_colors: usize,
    /// Monotonic ticket for sidebar note color selections so rapid re-picks
    /// coalesce and the final chosen color always wins.
    note_color_ticket: u64,
    /// Latest accepted color ticket per `(page, annotation_id)`.
    latest_note_color: std::collections::HashMap<(usize, String), (u64, prev_pdf::annotation::Rgb)>,
    /// Flush save requested while unloaded-page note color changes were pending.
    pending_save_after_note_colors: bool,
    /// Print requested while unloaded-page note color changes were pending.
    pending_print_after_note_colors: bool,
    /// Exports requested while unloaded-page note color changes were pending.
    pending_exports_after_note_colors: Vec<(pages_ui::ExportDialog, PathBuf)>,
    text_editor_id: Id,
    note_title_id: Id,
    field_input_id: Id,
    modifiers: Modifiers,
    thumbnail_drag: Option<pages_ui::ThumbnailDrag>,
    thumbnail_pointer: Option<iced::Point>,
    thumbnail_viewport_pointer: Option<iced::Point>,
    /// Whether the page thumbnails were clicked last, so Delete, Ctrl+C
    /// and Ctrl+A act on pages.
    pages_focus: bool,
    export_dialog: Option<pages_ui::ExportDialog>,
    redact_confirm: Option<(u64, usize, u64)>,
    redact_confirm_pending: Option<u64>,
    redact_confirm_ticket: u64,
    /// PDFs dropped on the page, waiting for the answer to whether they
    /// join this document or open on their own.
    /// Where among the pages the pointer is over the thumbnails, while it
    /// is; or, for an image's markup, `Some` while it is over the image
    /// window's sidebar.
    pointer_over_sidebar: Option<usize>,
    /// Whether the pointer is over the window, for floating toolbars.
    pointer_inside: bool,
    /// The inspector panel, with the document information once loaded.
    inspector: Option<Option<prev_pdf::engine::Metadata>>,
    inspector_width: Width,
    /// Whether the app shows its assistant panel beside this window.
    assistant_shown: bool,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    /// Marking up an image: the document is a page made from the image,
    /// never saved, shown inside the image window with the markup bar.
    image_mode: bool,
    markup_tools: prev_store::settings::MarkupTools,
    color_prefs: ColorPrefs,
    color_picker: Option<(ColorPalette, crate::ui::color_picker::State)>,
    /// For image markup: the zoom and point to show first, handed to the
    /// viewer once the document is open.
    start_view: Option<(f32, (f32, f32))>,
    /// Where the page canvas and the page thumbnails were drawn, for
    /// placing drops.
    canvas_bounds: std::cell::Cell<iced::Rectangle>,
    thumbnails_bounds: std::cell::Cell<iced::Rectangle>,
    /// Where the page's scroll bars are, and the split pane's, for the Laser
    /// to leave them to the pointer (wish #151).
    canvas_bars: laser::NotedBars,
    split_bars: laser::NotedBars,
    /// Pages being dragged out of the window.
    outgoing_pages: Option<drag_ui::OutgoingPages>,
    /// A drag started since the app last asked.
    drag_started: bool,
    /// Where the next inserted pages go, instead of after the selection.
    insert_at: Option<usize>,
    /// Monotonic id for accepted file/image page-insertion requests.
    next_insert_id: u64,
    /// Accepted file/image drops waiting to finish reading or waiting their turn.
    pending_inserts: Vec<pages_ui::PendingInsert>,
    /// Currently executing worker insertion dispatched from `pending_inserts`.
    active_insert: Option<pages_ui::ActiveInsert>,
    /// Where among the thumbnails something dragged over them would go.
    drop_hover: Option<usize>,
    thumb_rows: Option<pages_ui::ThumbnailRows>,
    /// Last pointer y over the thumbnails during a drag, so edge scrolling and
    /// release always agree with the displayed insertion marker.
    thumb_drag_y: Option<f32>,
    /// Queued edge-scroll target offset while waiting for `ThumbnailsScrolled`
    /// to confirm the rendered scroll position.
    thumb_scroll_target: Option<f32>,
    /// Last integrated edge-scroll tick. Pointer motion sets direction only.
    last_thumb_scroll_at: Option<std::time::Instant>,
    /// Sidebar state before a drag over the left edge temporarily opened
    /// `Sidebar::Thumbnails`, restored if the drag leaves or cancels.
    drag_prev_sidebar: Option<Option<Sidebar>>,
    /// Active file drag hovering over the PDF canvas (Two-Card Drop Overlay).
    canvas_drop_hover: Option<drag_ui::CanvasDropHover>,
    /// Measured rectangle of the rendered left ("Add to This PDF") drop card.
    add_drop_card_bounds: std::cell::Cell<iced::Rectangle>,
    /// Measured rectangle of the Open in New Tab card when it shows alone
    /// (wish 186: a window of several PDFs).
    open_drop_card_bounds: std::cell::Cell<iced::Rectangle>,
    /// The cards a Cove window over the pages brings up (wishes 172, 186);
    /// `None` for files from Finder, which bring both.
    drop_cards: Option<drag_ui::WindowCards>,
    /// Where that window's pointer is over this one.
    drop_pointer: Option<(f32, f32)>,
    /// Cards a Cove window brought up, the pointer yet to settle on one
    /// (wishes 172, 186): none is chosen, and letting go only moves it.
    drop_unchosen: bool,
    /// How far the pointer has come to rest on the card under it, 0 to 1
    /// (wish 186): the card comes up in the accent as it does.
    drop_settle: f32,
    /// How the cards a Cove window brought up came in, and how the last
    /// ones go (wish 186).
    drop_fade_in: Option<drag_ui::Fade>,
    drop_leaving: Option<(drag_ui::CanvasDropHover, Option<drag_ui::WindowCards>, drag_ui::Fade)>,
    live_text_enabled: bool,
    selection_pill_enabled: bool,
    pill_dismissed: bool,
    #[cfg(target_os = "macos")]
    menu_request: u64,
    pill_copied: bool,
    pill_copy_ticket: u64,
    /// Monotonic id guarding in-flight live reloads against stale replies.
    live_reload_generation: u64,
    /// Pending background reload handle and saved reading position.
    live_reload_pending: Option<(u64, DocumentHandle, LiveReloadPlace)>,
    /// Another tab is editing, saving, reloading, or waiting on an operation
    /// that must still refer to this version of the file.
    peer_blocks_reload: bool,
    peer_saving: bool,
    reloaded_from: Option<DocumentHandle>,
    /// Optional secondary pane showing the same PDF at an independent page/zoom.
    split_viewer: Option<Box<PdfViewer>>,
    split_canvas_id: Id,
    split_canvas_bounds: std::cell::Cell<iced::Rectangle>,
    width_margins: prev_store::settings::WidthMargins,
    pub reading: crate::ui::reading::controls::Reading,
    split_orientation: prev_store::settings::SplitOrientation,
    split_ratio: f32,
    split_drag_start: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
struct LiveReloadPlace {
    mode: ViewMode,
    fit: Fit,
    page: usize,
    view: Area,
}

fn file_stamp_on_disk(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() {
        return None;
    }
    Some(FileStamp::from_metadata(&meta))
}

/// What an image window shows of a PDF window marking up its image.
pub struct MarkupParts<'a> {
    pub canvas: Element<'a, Message>,
    pub bar: Option<Element<'a, Message>>,
    /// Dialogs and notices, over the whole window.
    pub overlay: Element<'a, Message>,
}

type CombineSnapshot =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send>>;

impl PdfWindow {
    /// When the reading place may be kept as the title bar appears or goes
    /// (going into full screen or out of it), what is shown, to be kept
    /// only if the same was shown the frame before; `None` when the window
    /// is to start afresh at the top, as the installed build always did.
    ///
    /// Kept only in the one case where, after the viewer's own resize (it
    /// keeps the point at the top-left corner of its last recorded view on
    /// the page nearest it, `hit_nearest`), a page is certainly in view and
    /// the page counter, which Continuous takes from the pages in view, is
    /// one of them. All of these, read from the viewer as it is:
    ///
    /// - a document open, not in a slideshow, no zoom still being centred,
    ///   and a view recorded;
    /// - Continuous;
    /// - no page picked in the sidebar;
    /// - every page laid out, all of the same width (half a pixel);
    /// - the view not scrolled sideways (half a pixel);
    /// - the view's top at least a pixel short of the furthest the pages
    ///   can be scrolled at its height, so that the scroller cannot hold a
    ///   larger offset than the one shown;
    /// - the view's top at least a pixel above the bottom of the page the
    ///   resize keeps its place on.
    ///
    /// What is shown is the open document (a new one, read again from
    /// disk, is another), its latest edit, and its pages and their sizes
    /// and labels.
    pub fn place_to_keep(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        if self.in_slideshow() {
            return None;
        }
        let viewer = self.viewer()?;
        if !viewer.can_keep_place() {
            return None;
        }
        let mut shown = std::hash::DefaultHasher::new();
        // A document opened or read again is a new viewer, made while the
        // one before still exists, so at another address.
        (viewer as *const PdfViewer as usize).hash(&mut shown);
        self.save_generation.hash(&mut shown);
        for size in &viewer.info.page_sizes {
            (size.width.to_bits(), size.height.to_bits()).hash(&mut shown);
        }
        viewer.info.page_labels.hash(&mut shown);
        Some(shown.finish())
    }

    /// The notice showing, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The notice the window shows: a passing one, or else the one that
    /// stays until dismissed.
    pub fn shown_notice(&self) -> Option<&str> {
        self.notice.as_deref().or(self.lasting_notice.as_deref())
    }

    /// Clears the notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
    }

    /// Resolves just after page zero first draws pixels in its document canvas.
    #[cfg(target_os = "macos")]
    pub fn observe_first_page(&self) -> iced::futures::channel::oneshot::Receiver<()> {
        self.first_draw.watch()
    }

    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        let (handle, opened) = DocumentHandle::open(engine(), path.clone());
        let window = Self::with_handle(path, handle);
        let task = Task::perform(opened, |result| {
            Message::Opened(flatten(result).map_err(|error| error.describe()))
        });
        (window, task)
    }

    fn with_handle(path: PathBuf, handle: DocumentHandle) -> Self {
        Self {
            lasting_notice: None,
            path,
            state: State::Opening(handle),
            sidebar: None,
            sidebar_width: SIDEBAR_WIDTH,
            results: results::Results::default(),
            canvas_id: Id::unique(),
            #[cfg(target_os = "macos")]
            first_draw: Default::default(),
            restore_place: None,
            sidebar_place: SidebarPlace::Clean,
            search_id: Id::unique(),
            search_focused: false,
            #[cfg(target_os = "macos")]
            search_compact: false.into(),
            #[cfg(target_os = "macos")]
            search_open: false.into(),
            #[cfg(target_os = "macos")]
            tips: false,
            #[cfg(target_os = "macos")]
            tips_body_height: std::cell::Cell::default(),
            #[cfg(target_os = "macos")]
            reading_bar: ReadingBarLayout::standard(),
            #[cfg(target_os = "macos")]
            full_screen_bar: FullScreenBarLayout::standard(),
            #[cfg(target_os = "macos")]
            customizing: None,
            #[cfg(target_os = "macos")]
            markup_layout: Default::default(),
            #[cfg(target_os = "macos")]
            markup_customizing: None,
            #[cfg(target_os = "macos")]
            toolbar_favorites: Vec::new(),
            #[cfg(target_os = "macos")]
            feedback_favorite: None,
            #[cfg(target_os = "macos")]
            strip_laser_options: false,
            #[cfg(target_os = "macos")]
            main_markup_anchor: false,
            #[cfg(target_os = "macos")]
            markup_option_anchor: None,
            #[cfg(target_os = "macos")]
            markup_option_in_more: false,
            #[cfg(target_os = "macos")]
            markup_extras: Default::default(),
            laser: laser::LaserState::default(),
            escape_handled: false,
            #[cfg(target_os = "macos")]
            note_return_pointer: None,
            last_shape: super::markup::Shape::Rectangle,
            thumbnails_id: Id::unique(),
            thumbnails_view: (0.0, 600.0),
            page_input_id: Id::unique(),
            page_input: None,
            page_input_from: None,
            slideshow: None,
            device_scale: 1.0,
            tab_active: true,
            bookmarks: Vec::new(),
            editing_bookmark: None,
            expanded_notes: Default::default(),
            note_filter: NoteFilter::All,
            note_filter_open: false,
            note_actions_open: false,
            bookmark_actions_open: false,
            note_color_strip: None,
            note_custom_picker: None,
            notes_current_at: None,
            note_folders: Vec::new(),
            editing_note_folder: None,
            note_folder_input_id: Id::unique(),
            note_drag: None,
            bookmark_input_id: Id::unique(),
            bookmark_title_request: 0,
            pending_bookmark_titles: Default::default(),
            viewer_generation: 0,
            outline_loaded: false,
            outline_revision: 0,
            collapsed_outline: Default::default(),
            bench: Bench::from_env(),
            notice: None,
            effects: Vec::new(),
            save_generation: 0,
            saved_generation: 0,
            edits_covered_by_save: 0,
            exported_unwritten: false,
            original_kept: false,
            unrelocated_version_paths: Vec::new(),
            redaction_version_warning: None,
            pending_redaction_notice: None,
            last_known_stamp: None,
            saves_running: 0,
            exports_running: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            save_failed: false,
            insert_failed: false,
            unsaved_prompt: false,
            discarded: false,
            markup_bar: false,
            tab_row: std::cell::Cell::new(false),
            menu: None,
            overflow: None,
            page_tools_pinned: false,
            open_menu: crate::ui::reading::open_menu::OpenMenuState::default(),
            pairing: Pairing::default(),
            recent_files: Vec::new(),
            #[cfg(target_os = "macos")]
            name_popover_id: Id::unique(),
            #[cfg(target_os = "macos")]
            name_popover: None,
            #[cfg(target_os = "macos")]
            expanded_bar_shown: std::cell::Cell::new(false),
            #[cfg(target_os = "macos")]
            rename_waits: 0,
            signatures: Vec::new(),
            signature_dialog: None,
            notes: Vec::new(),
            pending_note_colors: 0,
            note_color_ticket: 0,
            latest_note_color: std::collections::HashMap::new(),
            pending_save_after_note_colors: false,
            pending_print_after_note_colors: false,
            pending_exports_after_note_colors: Vec::new(),
            text_editor_id: Id::unique(),
            note_title_id: Id::unique(),
            field_input_id: Id::unique(),
            modifiers: Modifiers::default(),
            thumbnail_drag: None,
            thumbnail_pointer: None,
            thumbnail_viewport_pointer: None,
            pages_focus: false,
            export_dialog: None,
            redact_confirm: None,
            redact_confirm_pending: None,
            redact_confirm_ticket: 0,
            pointer_over_sidebar: None,
            pointer_inside: true,
            inspector: None,
            inspector_width: component::SIDE_SHEET_RESIZE,
            assistant_shown: false,
            fullscreen: false,
            image_mode: false,
            markup_tools: prev_store::settings::MarkupTools::default(),
            color_prefs: ColorPrefs::default(),
            color_picker: None,
            start_view: None,
            canvas_bounds: std::cell::Cell::default(),
            thumbnails_bounds: std::cell::Cell::default(),
            canvas_bars: Default::default(),
            split_bars: Default::default(),
            outgoing_pages: None,
            drag_started: false,
            insert_at: None,
            next_insert_id: 1,
            pending_inserts: Vec::new(),
            active_insert: None,
            drop_hover: None,
            thumb_rows: None,
            thumb_drag_y: None,
            thumb_scroll_target: None,
            last_thumb_scroll_at: None,
            drag_prev_sidebar: None,
            canvas_drop_hover: None,
            add_drop_card_bounds: std::cell::Cell::default(),
            open_drop_card_bounds: std::cell::Cell::default(),
            drop_cards: None,
            drop_pointer: None,
            drop_unchosen: false,
            drop_settle: 0.0,
            drop_fade_in: None,
            drop_leaving: None,
            live_text_enabled: true,
            selection_pill_enabled: true,
            pill_dismissed: false,
            #[cfg(target_os = "macos")]
            menu_request: 0,
            pill_copied: false,
            pill_copy_ticket: 0,
            live_reload_generation: 0,
            live_reload_pending: None,
            peer_blocks_reload: false,
            peer_saving: false,
            reloaded_from: None,
            split_viewer: None,
            split_canvas_id: Id::unique(),
            split_canvas_bounds: std::cell::Cell::default(),
            width_margins: Default::default(),
            reading: Default::default(),
            split_orientation: prev_store::settings::SplitOrientation::default(),
            split_ratio: 0.5,
            split_drag_start: None,
        }
    }

    /// A window for marking up an image, from `path`, a PDF made of it
    /// with `prev_pdf::image_document`. It shows one page fitted to the
    /// view with the markup bar, and never writes the file.
    pub fn set_live_text_enabled(&mut self, enabled: bool) -> Task<Message> {
        self.live_text_enabled = enabled;
        let primary = if let Some(viewer) = self.viewer_mut() {
            viewer.set_live_text_enabled(enabled).map(Message::Viewer)
        } else {
            Task::none()
        };
        let split = if let Some(split) = self.split_viewer.as_mut() {
            split
                .set_live_text_enabled(enabled)
                .map(Message::SplitViewer)
        } else {
            Task::none()
        };
        Task::batch([primary, split])
    }

    pub fn set_selection_pill_enabled(&mut self, enabled: bool) {
        self.selection_pill_enabled = enabled;
    }

    pub fn dismiss_selection_pill(&mut self) {
        self.pill_dismissed = true;
    }

    fn selection_pill_visible(&self) -> bool {
        if !self.selection_pill_enabled
            || self.pill_dismissed
            || self.image_mode
            || self.canvas_drop_hover.is_some()
            || self.page_commands_wait()
            || self.rename_in_progress()
            || self.menu.is_some()
            || self.overflow.is_some()
        {
            return false;
        }
        let Some(viewer) = self.viewer() else {
            return false;
        };
        viewer.selection_made_by_mouse()
            && !viewer.is_dragging_selection()
            && viewer.edit.tool == super::markup::Tool::Select
            && viewer.edit.text.is_none()
            && viewer.edit.field.is_none()
            && viewer.selection_pill_geometry().is_some()
    }

    fn selection_pill_overlay<'a>(&'a self, viewer: &'a PdfViewer) -> Option<Element<'a, Message>> {
        use crate::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};
        if !self.selection_pill_visible() {
            return None;
        }
        let geom = viewer.selection_pill_geometry()?;
        let hl = self.markup_tools.highlight_color;
        let hl_color = iced::Color::from_rgb8(hl[0], hl[1], hl[2]);
        let mut actions = vec![
            PillAction {
                glyph: PillGlyph::HighlightDot(hl_color),
                tip: "Highlight".to_owned(),
                on_press: Message::PillHighlight,
            },
            PillAction {
                glyph: if self.pill_copied {
                    PillGlyph::CopiedCheck
                } else {
                    PillGlyph::Icon(Icon::ContentCopy)
                },
                tip: "Copy ⌘C".to_owned(),
                on_press: Message::PillCopy,
            },
            PillAction {
                glyph: PillGlyph::Icon(Icon::StickyNote),
                tip: "Add Note".to_owned(),
                on_press: Message::PillNote {
                    page: geom.page,
                    point: geom.note_anchor,
                },
            },
        ];
        #[cfg(target_os = "macos")]
        actions.push(PillAction {
            glyph: PillGlyph::Icon(Icon::Search),
            tip: "Look Up ⌃⌘D".to_owned(),
            on_press: Message::PillLookUp,
        });

        let placement = selection_pill::place(PlacementInput {
            first_line: geom.first_line,
            last_line: geom.last_line,
            viewport: geom.viewport,
            column_right: geom.column_right,
            margin_edge: geom.margin_edge,
            button_count: actions.len(),
            pointer: geom.pointer,
        });
        #[cfg(target_os = "macos")]
        let right_click = Some(Message::ContextMenu {
            x: geom.context_doc.0,
            y: geom.context_doc.1,
        });
        #[cfg(not(target_os = "macos"))]
        let right_click = None;
        Some(selection_pill::overlay(
            placement,
            actions,
            self.modifiers.shift(),
            right_click,
        ))
    }

    pub fn open_image_markup(path: PathBuf) -> (Self, Task<Message>) {
        let (mut window, task) = Self::open(path);
        window.image_mode = true;
        window.markup_bar = true;
        (window, task)
    }

    /// Shows the page at `zoom` with the point at `fraction` of its size in
    /// the middle, instead of fitting it, once the document is open.
    pub fn start_at(&mut self, zoom: f32, fraction: (f32, f32)) {
        self.start_view = Some((zoom, fraction));
    }

    /// The zoom and the point of the page in the middle of the view, as
    /// fractions of its size, unless the page is fitted to the view.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        match &self.state {
            State::Ready(viewer) => viewer.zoomed_center(),
            _ => None,
        }
    }

    /// Whether the page has any annotations.
    pub fn has_annotations(&self) -> bool {
        match &self.state {
            State::Ready(viewer) => viewer
                .markup
                .values()
                .any(|markup| !markup.annotations.is_empty()),
            _ => false,
        }
    }

    /// The sidebar tab shown, if the sidebar is open.
    pub fn sidebar(&self) -> Option<Sidebar> {
        self.sidebar
    }

    /// Shows the assistant button pressed, or not.
    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the
        // inspector's place.
        if shown {
            self.inspector = None;
        }
    }

    #[cfg(target_os = "macos")]
    pub fn reading_bar_layout(&self) -> &ReadingBarLayout {
        &self.reading_bar
    }

    #[cfg(target_os = "macos")]
    pub fn set_reading_bar_layout(&mut self, layout: ReadingBarLayout) {
        self.reading_bar = layout;
    }

    #[cfg(target_os = "macos")]
    pub fn full_screen_bar_layout(&self) -> &FullScreenBarLayout {
        &self.full_screen_bar
    }

    #[cfg(target_os = "macos")]
    pub fn set_full_screen_bar_layout(&mut self, layout: FullScreenBarLayout) {
        self.full_screen_bar = layout;
    }

    #[cfg(target_os = "macos")]
    pub fn is_customizing(&self) -> bool {
        self.customizing.is_some() || self.markup_customizing.is_some()
    }

    /// True while a modal sheet, dialog, popover, or toolbar customizer owns
    /// pointer interaction and the top bar must not initiate window moves.
    pub fn blocks_title_bar_drag(&self) -> bool {
        self.blocks_split_command(false)
    }

    /// A choice in the open Split View group may adjust its own panes.
    /// Every other sheet, prompt and menu still blocks the change.
    pub fn blocks_split_command(&self, from_split: bool) -> bool {
        if self.reading.split_options && !from_split {
            return true;
        }
        #[cfg(target_os = "macos")]
        let customizing_or_tips = self.is_customizing() || self.tips;
        #[cfg(not(target_os = "macos"))]
        let customizing_or_tips = false;
        customizing_or_tips
            || self.unsaved_prompt
            || self.signature_dialog.is_some()
            || self.redact_confirm.is_some()
            || self.export_dialog.is_some()
            || self.laser.options_open
            || self.name_popover.is_some()
            || (self.overflow.is_some() && !(from_split && self.reading.open_panel() == Some(crate::ui::reading::controls::Panel::Split)))
            || self.search_dropdown_shown()
    }

    #[cfg(target_os = "macos")]
    pub fn can_delete_pages(&self) -> bool {
        self.viewer()
            .is_some_and(|v| v.selected_pages.len().max(1) < v.page_count())
    }

    pub fn can_paste_pages(&self) -> bool {
        pages_ui::has_copied_pages()
    }

    pub fn can_apply_redactions(&self) -> bool {
        self.notes
            .iter()
            .flat_map(|(_, annotations)| annotations)
            .any(|a| a.kind == prev_pdf::annotation::Kind::Redact)
    }

    #[cfg(target_os = "macos")]
    pub fn can_crop(&self) -> bool {
        !self.image_mode && self.viewer().is_some_and(|v| v.edit.area.is_some())
    }

    #[cfg(target_os = "macos")]
    pub fn can_customize_toolbar(&self) -> bool {
        !self.image_mode && matches!(self.state, State::Ready(_)) && !self.rename_in_progress()
    }

    #[cfg(target_os = "macos")]
    pub fn can_print(&self) -> bool {
        self.print_available()
    }

    #[cfg(target_os = "macos")]
    pub fn has_document(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    #[cfg(target_os = "macos")]
    pub fn cancel_customizing(&mut self) {
        self.customizing = None;
        self.markup_customizing = None;
    }

    #[cfg(target_os = "macos")]
    pub fn set_markup_layout(&mut self, layout: prev_store::settings::MarkupBar) {
        self.markup_layout = layout;
    }

    pub fn tab_strip_visible(&self) -> bool {
        self.slideshow.is_none()
            && (!matches!(self.state, State::Ready(_))
                || !component::floating_bars_enabled()
                || self.bars_shown())
    }

    pub fn set_tab_active(&mut self, active: bool) {
        self.tab_active = active;
        if !active {
            self.laser.clear_trail();
        }
        if let Some(viewer) = self.viewer_mut() {
            viewer.set_tab_active(active);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.set_tab_active(active);
        }
    }

    pub fn set_recent_files(&mut self, recents: Vec<(String, PathBuf)>) {
        self.recent_files = recents;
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

    pub fn laser_duration(&self) -> prev_store::settings::LaserTrailDuration {
        self.laser.duration
    }

    pub fn laser_size(&self) -> prev_store::settings::LaserSize {
        self.laser.size
    }

    pub fn laser_active(&self) -> bool {
        self.laser.active
    }

    pub fn laser_color(&self) -> [u8; 3] {
        self.laser.color
    }

    pub fn laser_tail(&self) -> bool {
        self.laser.tail
    }

    pub fn canvas_id(&self) -> Id {
        self.canvas_id.clone()
    }

    pub fn laser_trail_len(&self) -> usize {
        self.laser.trail_len()
    }

    pub fn set_laser_demo_trail(&mut self, points: Vec<iced::Point>) {
        if !self.image_mode {
            self.laser.set_demo_trail(points);
        }
    }

    pub fn set_laser_demo_dot(&mut self, pos: iced::Point, wake_points: Vec<iced::Point>) {
        if !self.image_mode {
            self.laser.set_demo_dot(pos, wake_points);
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        if self.fullscreen != fullscreen {
            #[cfg(target_os = "macos")]
            self.cancel_customizing();
            self.search_focused = false;
        }
        self.fullscreen = fullscreen;
    }

    pub fn search_focused(&self) -> bool {
        self.search_focused
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector.is_some()
    }

    /// The document, once open.
    pub fn document(&self) -> Option<&DocumentHandle> {
        match &self.state {
            State::Ready(viewer) => Some(&viewer.handle),
            _ => None,
        }
    }

    /// Counts changes to the document, to tell whether any came after a
    /// point in time.
    pub fn edits(&self) -> u64 {
        self.save_generation + self.viewer().map_or(0, PdfViewer::figure_edits)
    }

    /// Whether an edit has been queued on the document thread whose reply has
    /// not returned yet and which no completed save has covered yet.
    pub fn has_unsaved_in_flight_edits(&self) -> bool {
        self.viewer().is_some_and(|viewer| {
            viewer.has_edits_in_flight() && viewer.edits_sent() > self.edits_covered_by_save
        })
    }

    #[cfg(target_os = "macos")]
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        // Text being typed and unacknowledged edits queued on the document
        // thread both wait for a write before Share hands the file over.
        let typing =
            self.is_typing_pdf_edit() || self.viewer().is_some_and(PdfViewer::circle_edit_owed);
        let in_flight = self.has_unsaved_in_flight_edits();
        crate::share_macos::ShareStatus {
            edited: self.save_generation
                + u64::from(self.viewer().is_some_and(PdfViewer::figures_dirty))
                + u64::from(typing)
                + u64::from(in_flight)
                + self.pending_note_colors as u64,
            saved: self.saved_generation,
            draft: self.rename_in_progress()
                || self.viewer().is_some_and(|v| v.edit.history.shared() && v.peer_drafting),
            stale: self.exported_unwritten,
        }
    }

    pub fn take_escape_handled(&mut self) -> bool {
        std::mem::take(&mut self.escape_handled)
    }

    pub fn cancel_bookmark_rename(&mut self) -> bool {
        self.editing_bookmark.take().is_some()
    }

    /// Whether a text field is editing a bookmark, note or form.
    pub fn is_typing(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.markup_customizing.is_some() {
            return true;
        }
        self.editing_bookmark.is_some() || self.is_typing_pdf_edit()
    }

    pub fn editing_note(&self) -> bool {
        self.viewer()
            .and_then(|viewer| viewer.edit.text.as_ref())
            .is_some_and(|edit| edit.annotation.kind == prev_pdf::annotation::Kind::Note)
    }

    pub(crate) fn is_typing_pdf_edit(&self) -> bool {
        self.viewer()
            .is_some_and(|v| v.edit.text.is_some() || v.edit.field.is_some())
    }

    /// The file the window shows.
    pub fn restore_reading_place(&mut self, place: Option<prev_store::places::Place>) {
        self.restore_place = place;
    }

    /// Snapshot without consuming the ordinary reading-place or sidebar change.
    pub fn session_place(&self) -> Option<prev_store::places::Place> {
        let Some(viewer) = self.viewer() else {
            return self.restore_place;
        };
        let mut place = viewer.place_to_restore.or_else(|| viewer.current_reading_place())?;
        place.sidebar = sidebar_to_saved(self.permanent_sidebar());
        Some(place)
    }

    /// The worker has opened the file, but its first reply is still pending.
    pub fn opening_stamp(&self) -> Option<prev_pdf::worker::FileStamp> {
        match &self.state {
            State::Opening(handle) => handle.last_stamp(),
            _ => None,
        }
    }

    pub fn take_reading_place_change(&mut self) -> Option<prev_store::places::Place> {
        let saved_sidebar = sidebar_to_saved(self.permanent_sidebar());
        let sidebar_dirty = self.sidebar_place == SidebarPlace::Dirty;
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        if sidebar_dirty {
            self.sidebar_place = SidebarPlace::Clean;
        }
        let mut place = viewer.take_reading_place_change().or_else(|| {
            sidebar_dirty
                .then(|| viewer.current_reading_place())
                .flatten()
        })?;
        place.sidebar = saved_sidebar;
        Some(place)
    }

    /// Fallback for closing a window before a pending sidebar resize frame
    /// arrives so the user's sidebar toggle is still remembered.
    pub fn take_pending_sidebar_place(&mut self) -> Option<prev_store::places::Place> {
        if self.sidebar_place == SidebarPlace::Clean {
            return None;
        }
        let saved_sidebar = sidebar_to_saved(self.permanent_sidebar());
        let viewer = self.viewer()?;
        let mut place = viewer.current_reading_place()?;
        self.sidebar_place = SidebarPlace::Clean;
        place.sidebar = saved_sidebar;
        Some(place)
    }

    /// Before its tab moves to another window: the document goes back to
    /// the place it shows now once it is laid out there (wish 144).
    pub fn carry_place(&mut self) {
        // Clicking another pane's header can move the release to a different tab.
        self.release_laser_controls();
        if let Some(viewer) = self.viewer_mut() {
            viewer.carry_place();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn forget_reading_place(&mut self) {
        self.restore_place = None;
        self.sidebar_place = SidebarPlace::Clean;
        if let Some(viewer) = self.viewer_mut() {
            viewer.place_to_restore = None;
            viewer.take_reading_place_change();
        }
    }

    /// The file as Cove last opened, reloaded or wrote it.
    pub fn file_stamp(&self) -> Option<prev_pdf::worker::FileStamp> {
        self.last_known_stamp
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Notes, for File > Share, that a whole-document PDF export is being
    /// asked for: Share stays off for this window until it closes.
    pub fn note_whole_export(&mut self) {
        self.exported_unwritten = true;
    }

    /// Marks an export as running until the returned guard is dropped.
    pub fn start_export(&self) -> ExportGuard {
        self.exports_running
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ExportGuard(Arc::clone(&self.exports_running))
    }

    pub fn has_exports_running(&self) -> bool {
        self.exports_running
            .load(std::sync::atomic::Ordering::SeqCst)
            > 0
    }

    pub fn save_failed(&self) -> bool {
        self.save_failed
    }

    pub fn set_notice(&mut self, notice: String) {
        self.notice = Some(notice);
    }

    /// Remembers an earlier file path whose version history could not be
    /// relocated on rename, so a later redaction still erases its backups.
    pub fn note_unrelocated_version_path(&mut self, path: PathBuf) {
        if !self.unrelocated_version_paths.contains(&path) {
            self.unrelocated_version_paths.push(path);
        }
    }

    pub fn load_version_cleanup(
        &mut self,
        store: &prev_store::versions::VersionStore,
        document: &Path,
    ) -> std::io::Result<()> {
        for path in store.pending_cleanup(document)? {
            self.note_unrelocated_version_path(path);
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub fn unrelocated_version_paths(&self) -> &[PathBuf] {
        &self.unrelocated_version_paths
    }

    /// The zoom, in view pixels per page point.
    pub fn zoom(&self) -> Option<f32> {
        match &self.state {
            State::Ready(viewer) => Some(viewer.layout.zoom),
            _ => None,
        }
    }

    /// Whether an edit can be undone, and redone.
    pub fn can_undo(&self) -> (bool, bool) {
        match &self.state {
            State::Ready(viewer) => (
                viewer.edit.history.can_undo(),
                viewer.edit.history.can_redo(),
            ),
            _ => (false, false),
        }
    }

    /// Whether the page is fitted to the view.
    pub fn fits_page(&self) -> bool {
        matches!(&self.state, State::Ready(viewer) if viewer.fit == Fit::Page)
    }

    /// Zooms to `zoom` around the middle of the view.
    pub fn zoom_to(&mut self, zoom: f32) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let factor = zoom / viewer.layout.zoom.max(1e-3);
        let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
        self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
    }

    /// One device pixel along the bar's lower edge, spanning only the
    /// visible page width(s) scrolled beneath the bar so the side paper
    /// margins flow seamlessly into the bar. Hidden while a page's top edge
    /// is at or below the bar; faded in over the next eight points.
    #[cfg(target_os = "macos")]
    fn scrolled_edge<'a>(&self, viewer: &PdfViewer) -> Element<'a, Message> {
        let scale = self.device_scale.max(1.);
        let thickness = 1. / scale;
        let view_w = viewer.view.width.max(0.);
        let drawn_x = viewer.view.x.round();
        let mut spans: Vec<(f32, f32, f32)> = viewer
            .layout
            .pages
            .iter()
            .flatten()
            .filter_map(|page| {
                if page.y >= viewer.view.y || page.bottom() <= viewer.view.y {
                    return None;
                }
                let shown = ((viewer.view.y - page.y) / 8.).clamp(0., 1.);
                if shown <= 0. {
                    return None;
                }
                let x = ((page.x - drawn_x) * scale).round() / scale;
                let width = (page.width * scale - 0.01).ceil().max(0.) / scale;
                let left = x.clamp(0., view_w);
                let right = (x + width).clamp(0., view_w);
                (right > left).then_some((left, right, shown))
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut row = iced::widget::Row::new().height(thickness);
        let mut cursor = 0.0_f32;
        for (left, right, shown) in spans {
            let start = left.max(cursor);
            if right <= start {
                continue;
            }
            if start > cursor {
                row = row.push(space().width(start - cursor).height(thickness));
            }
            row = row.push(
                container(space())
                    .width(right - start)
                    .height(thickness)
                    .style(move |theme| {
                        container::Style::default()
                            .background(ui::reading::scrolled_edge(theme, shown))
                    }),
            );
            cursor = right;
        }
        row.width(Fill).into()
    }

    /// Whether a ⋯ menu is open.
    pub fn overflow_shown(&self) -> bool {
        self.overflow.is_some()
    }

    #[cfg(target_os = "macos")]
    pub fn dismiss_overflow(&mut self) {
        self.close_overflow();
    }

    // The overflow of a customized toolbar may include a marking tool
    // alongside reading groups. They share the column to the left.
    fn close_overflow_tool(&mut self) {
        #[cfg(target_os = "macos")]
        if self.markup_option_in_more {
            self.menu = None;
            self.markup_option_in_more = false;
            self.markup_option_anchor = None;
            self.color_picker = None;
        }
    }

    fn close_overflow(&mut self) {
        #[cfg(target_os = "macos")]
        self.markup_extras.close();
        self.overflow = None;
        self.color_picker = None;
        self.close_overflow_tool();
        self.close_page_tools();
    }

    // Laser and Add Note change the active tool, not the pinned Page
    // Tools flyout beside More. Standalone tool menus still yield.
    fn close_tool_palette(&mut self) {
        if self.overflow != Some(Bar::Main) || self.menu != Some(Menu::Pages) {
            self.menu = None;
        }
        self.color_picker = None;
    }

    fn close_page_tools(&mut self) {
        if self.menu == Some(Menu::Pages) {
            self.menu = None;
        }
        self.page_tools_pinned = false;
    }

    pub fn markup_bar_shown(&self) -> bool {
        self.markup_bar
    }

    /// What the reading bar's page field shows: the number being typed,
    /// or else the current page.
    pub fn page_field_text(&self) -> Option<String> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        Some(
            self.page_input
                .clone()
                .unwrap_or_else(|| viewer.page_label(viewer.current)),
        )
    }

    /// The canvas, markup bar and dialogs, for an image window to place.
    pub fn markup_parts(&self) -> Option<MarkupParts<'_>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let full = || Element::from(space().width(Fill).height(Fill));
        let overlay = if self.signature_dialog.is_some() {
            self.signature_dialog_view(full())
        } else if let Some(notice) = &self.notice {
            component::snackbar_above_bar(full(), notice, Message::DismissNotice, self.markup_bar)
        } else {
            space().into()
        };
        Some(MarkupParts {
            canvas: self.canvas(viewer, None),
            bar: self.markup_bar.then(|| self.markup_toolbar(viewer)),
            overlay,
        })
    }

    /// Whether menus or dialogs opened from the markup bar are open, so a
    /// floating bar stays.
    pub fn holds_bars(&self) -> bool {
        #[cfg(target_os = "macos")]
        let popover = self.name_popover.is_some();
        #[cfg(not(target_os = "macos"))]
        let popover = false;
        self.menu.is_some() || self.overflow.is_some() || self.signature_dialog.is_some() || popover
    }

    #[cfg(target_os = "macos")]
    pub fn rename_in_progress(&self) -> bool {
        self.name_popover
            .as_ref()
            .is_some_and(|p| matches!(p.phase, RenamePhase::Renaming { .. }))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn rename_in_progress(&self) -> bool {
        false
    }

    /// Destination path reserved while a rename is in flight on the document
    /// thread; cleared once the rename completes or fails.
    #[cfg(target_os = "macos")]
    pub fn pending_rename_target(&self) -> Option<&Path> {
        match self.name_popover.as_ref().map(|p| &p.phase) {
            Some(RenamePhase::Renaming { target }) => Some(target.as_path()),
            _ => None,
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn pending_rename_target(&self) -> Option<&Path> {
        None
    }

    #[cfg(target_os = "macos")]
    pub fn name_popover_open(&self) -> bool {
        self.name_popover.is_some()
    }

    #[cfg(target_os = "macos")]
    pub fn name_popover_phase(&self) -> Option<&RenamePhase> {
        self.name_popover.as_ref().map(|p| &p.phase)
    }

    #[cfg(target_os = "macos")]
    pub fn name_popover_error(&self) -> Option<&str> {
        self.name_popover.as_ref().and_then(|p| p.error.as_deref())
    }

    #[cfg(target_os = "macos")]
    pub fn name_popover_text(&self) -> Option<String> {
        self.name_popover.as_ref().map(|p| p.content.text())
    }

    #[cfg(target_os = "macos")]
    pub fn name_popover_selection(&self) -> Option<String> {
        self.name_popover
            .as_ref()
            .and_then(|p| p.content.selection())
    }

    #[cfg(target_os = "macos")]
    pub fn open_name_popover_with_text(&mut self, text: &str) -> Task<Message> {
        self.close_overflow();
        self.menu = None;
        let mut content = iced::widget::text_editor::Content::with_text(text);
        let stem_end = crate::rename::stem_end_bytes(text);
        content.move_to(iced::widget::text_editor::Cursor {
            position: iced::widget::text_editor::Position {
                line: 0,
                column: stem_end,
            },
            selection: Some(iced::widget::text_editor::Position { line: 0, column: 0 }),
        });
        self.name_popover = Some(NamePopoverState {
            content,
            phase: RenamePhase::Editing,
            error: None,
        });
        Task::batch([
            self.search_dropdown(false),
            operation::focus(self.name_popover_id.clone()),
        ])
    }

    /// Whether the window is settled for a rename: no live typing, no edits in
    /// flight, no unsaved edits, no writes or exports running, and no earlier
    /// save failure.
    #[cfg(target_os = "macos")]
    pub fn is_settled(&self) -> bool {
        let Some(viewer) = self.viewer() else {
            return false;
        };
        !self.image_mode
            && !self.save_failed
            && !self.is_typing()
            && !viewer.has_edits_in_flight()
            && !viewer.figures_dirty()
            && self.save_generation == self.saved_generation
            && self.saves_running == 0
            && !self.has_exports_running()
    }

    #[cfg(target_os = "macos")]
    pub fn needs_write_to_settle(&self) -> bool {
        let Some(viewer) = self.viewer() else {
            return false;
        };
        !self.image_mode
            && !self.save_failed
            && !self.rename_in_progress()
            && self.saves_running == 0
            && !viewer.has_edits_in_flight()
            && self.save_generation > self.saved_generation
    }

    #[cfg(target_os = "macos")]
    pub fn write_owed_for_rename(&mut self) -> Task<Message> {
        if !self.needs_write_to_settle() {
            return Task::none();
        }
        let generation = self.save_generation;
        self.write(generation, false)
    }

    #[cfg(target_os = "macos")]
    pub fn set_name_popover_error(&mut self, error: String) {
        if let Some(popover) = self.name_popover.as_mut() {
            popover.phase = RenamePhase::Editing;
            popover.error = Some(error);
        }
    }

    #[cfg(target_os = "macos")]
    pub fn close_name_popover(&mut self) -> Task<Message> {
        self.name_popover = None;
        unfocus_widget(self.name_popover_id.clone())
    }

    #[cfg(target_os = "macos")]
    pub fn cancel_name_popover_if_not_renaming(&mut self) {
        if !self.rename_in_progress() {
            self.name_popover = None;
        }
    }

    #[cfg(target_os = "macos")]
    pub fn wait_for_rename_settle(&mut self, target: PathBuf) -> Task<Message> {
        let Some(popover) = self.name_popover.as_mut() else {
            return Task::none();
        };
        self.rename_waits += 1;
        let wait_id = self.rename_waits;
        popover.phase = RenamePhase::WaitingToSettle { target, wait_id };
        popover.error = None;
        Task::perform(
            spawn(|| std::thread::sleep(RENAME_SETTLE_TIMEOUT)),
            move |_| Message::RenameWaitOver(wait_id),
        )
    }

    #[cfg(target_os = "macos")]
    pub fn waiting_rename_target(&self) -> Option<PathBuf> {
        match self.name_popover.as_ref().map(|p| &p.phase) {
            Some(RenamePhase::WaitingToSettle { target, .. }) => Some(target.clone()),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn begin_rename(&mut self, new_path: PathBuf) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        if let Some(popover) = self.name_popover.as_mut() {
            popover.phase = RenamePhase::Renaming {
                target: new_path.clone(),
            };
            popover.error = None;
        }
        let receiver = viewer.handle.rename(Box::new(move |old_path, expected| {
            crate::rename_macos::rename_file(old_path, &new_path, expected)
        }));
        Task::perform(receiver, |result| Message::Renamed(flatten(result)))
    }

    #[cfg(target_os = "macos")]
    pub fn has_saves_running(&self) -> bool {
        self.saves_running > 0
    }

    /// Checks whether the file on disk at `self.path` still exists, is not a
    /// symbolic link, and matches the identity last recorded by the document
    /// thread on open, save, or rename.
    #[cfg(target_os = "macos")]
    pub fn disk_identity_matches(&self) -> bool {
        let Some(expected) = self.last_known_stamp else {
            return false;
        };
        let Ok(meta) = std::fs::symlink_metadata(&self.path) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        prev_pdf::worker::FileStamp::from_metadata(&meta) == expected
    }

    #[cfg(target_os = "macos")]
    pub fn apply_renamed_path(
        &mut self,
        new_path: PathBuf,
        identity: Option<prev_pdf::worker::FileStamp>,
    ) -> Task<Message> {
        self.path = new_path;
        self.last_known_stamp = identity;
        self.close_name_popover()
    }

    #[cfg(target_os = "macos")]
    pub fn mark_rename_stopped(&mut self, message: String) {
        if let State::Ready(viewer) = &self.state {
            viewer.handle.stop_writes();
        }
        self.save_failed = true;
        self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
        self.set_name_popover_error(message);
    }

    #[cfg(target_os = "macos")]
    pub fn mark_save_failed_for_rename(&mut self) {
        self.save_failed = true;
        self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
        self.set_name_popover_error(crate::fl!("rename-save-failed"));
    }

    pub fn title(&self) -> Option<String> {
        match &self.state {
            State::Ready(viewer) => viewer.info.title.clone(),
            _ => None,
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
        if !inside {
            self.note_drag = None;
            self.leave_thumbnail_rail();
        }
    }

    /// Whether floating toolbars show: while the pointer is over the
    /// window, or something opened from them is still open.
    fn bars_shown(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.customizing.is_some() || self.markup_customizing.is_some() {
            return true;
        }
        self.pointer_inside
            || self.reading.split_options
            || self.laser.active
            || self.laser.options_open
            || self.menu.is_some()
            || self.overflow.is_some()
            || self.export_dialog.is_some()
            || self.redact_confirm.is_some()
            || self.signature_dialog.is_some()
            || self.unsaved_prompt
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some() || self.laser.options_open || self.reading.split_options
    }

    /// Whether thumbnails are being pressed or dragged, so the app sends
    /// the button's release wherever it happens.
    pub fn wants_release(&self) -> bool {
        self.thumbnail_drag.is_some() || self.note_drag.is_some()
    }

    pub fn in_slideshow(&self) -> bool {
        self.slideshow.is_some()
    }

    /// Whether a benchmark or fading laser trail wants a message on every frame.
    pub fn wants_frames(&self) -> bool {
        self.bench.as_ref().is_some_and(Bench::is_driving) || self.laser.wants_frames()
    }

    pub fn bench_frame(&mut self, now: std::time::Instant) -> Task<Message> {
        self.laser.prune(now);
        let Some(step) = self.bench.as_mut().and_then(|bench| bench.frame(now)) else {
            return Task::none();
        };
        match step {
            Step::ScrollBy(dy) => self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy }),
            Step::Zoom(factor) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
                self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
            }
            Step::Finish => {
                if let (Some(bench), State::Ready(viewer)) = (&self.bench, &self.state) {
                    let latencies: Vec<_> = viewer.tile_latencies.iter().copied().collect();
                    eprintln!("{}", bench.report(&latencies));
                }
                self.effects.push(Effect::Quit);
                Task::none()
            }
        }
    }

    pub fn set_device_scale(&mut self, scale: f32) -> Task<Message> {
        self.device_scale = scale;
        let primary = self.viewer_update(PdfMessage::DeviceScale(scale));
        let split = self.split_viewer_update(PdfMessage::DeviceScale(scale));
        Task::batch([primary, split])
    }

    pub fn active_split(&self) -> Option<prev_store::settings::SplitOrientation> {
        self.reading
            .comparison
            .or_else(|| self.split_view_active().then(|| self.split_orientation()))
    }

    pub fn split_view_active(&self) -> bool {
        self.split_viewer.is_some()
    }

    pub fn split_orientation(&self) -> prev_store::settings::SplitOrientation {
        self.split_orientation
    }

    pub fn set_width_margins(&mut self, margins: prev_store::settings::WidthMargins) -> Task<Message> {
        if self.image_mode || self.width_margins == margins {
            return Task::none();
        }
        self.width_margins = margins;
        let change = |viewer: &mut PdfViewer| {
            if viewer.placement == Placement::Centered {
                return None;
            }
            viewer.placement = Placement::reading(margins);
            Some(PdfMessage::Zoom(match viewer.fit {
                Fit::Width => Zoom::FitWidth,
                Fit::Page => Zoom::FitPage,
                Fit::Zoom(z) => Zoom::To(z),
            }))
        };
        let main = self.viewer_mut().and_then(change);
        let split = self.split_viewer.as_deref_mut().and_then(change);
        Task::batch([
            main.map_or_else(Task::none, |msg| self.viewer_update(msg)),
            split.map_or_else(Task::none, |msg| self.split_viewer_update(msg)),
        ])
    }

    pub fn set_split_orientation_pref(
        &mut self,
        orientation: prev_store::settings::SplitOrientation,
    ) {
        self.split_orientation = orientation;
    }

    /// Whether this window is an ordinary ready PDF eligible for on-disk live reload polling.
    pub fn wants_live_watch(&self) -> bool {
        !self.image_mode && matches!(self.state, State::Ready(_))
    }

    fn has_pending_edits_for_live_reload(&self) -> bool {
        self.save_generation > self.saved_generation
            || self.viewer().is_some_and(PdfViewer::figures_dirty)
            || self.save_failed
            || self.insert_failed
            || self.has_unsaved_in_flight_edits()
            || self.is_typing_pdf_edit()
            || self.pending_note_colors > 0
            || self.viewer().is_some_and(PdfViewer::circle_edit_owed)
    }

    fn live_reload_deferred_by_operation(&self) -> bool {
        self.export_dialog.is_some()
            || self.redact_confirm.is_some()
            || self.unsaved_prompt
            || self.signature_dialog.is_some()
            || self.exports_running.load(std::sync::atomic::Ordering::Relaxed) > 0
            || self.active_insert.is_some()
            || !self.pending_inserts.is_empty()
    }

    fn handle_file_changed_on_disk(&mut self) -> Task<Message> {
        if self.image_mode || self.saves_running > 0 || self.live_reload_deferred_by_operation() {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if self.rename_in_progress() {
            return Task::none();
        }
        let disk_stamp = file_stamp_on_disk(&self.path);
        if disk_stamp.is_none() || disk_stamp == self.last_known_stamp {
            return Task::none();
        }
        if self.has_pending_edits_for_live_reload() || self.peer_blocks_reload && self.has_sibling_tabs() {
            self.notice = Some(crate::fl!("pdf-live-reload-dirty"));
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let place = LiveReloadPlace {
            mode: viewer.mode,
            fit: viewer.fit,
            page: viewer.current,
            view: viewer.view,
        };
        self.live_reload_generation = self.live_reload_generation.wrapping_add(1);
        let generation = self.live_reload_generation;
        let (handle, opened) = DocumentHandle::open(engine(), self.path.clone());
        self.live_reload_pending = Some((generation, handle, place));
        Task::perform(opened, move |result| {
            Message::LiveReloadOpened(
                generation,
                flatten(result).map_err(|error| error.describe()),
            )
        })
    }

    fn finish_live_reload(
        &mut self,
        generation: u64,
        result: Result<Opened, String>,
    ) -> Task<Message> {
        let Some((pending_gen, handle, place)) = self.live_reload_pending.take() else {
            return Task::none();
        };
        if pending_gen != generation || generation != self.live_reload_generation {
            return Task::none();
        }
        if self.saves_running > 0 || self.live_reload_deferred_by_operation() {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if self.rename_in_progress() {
            return Task::none();
        }
        if self.has_pending_edits_for_live_reload() || self.peer_blocks_reload && self.has_sibling_tabs() {
            self.notice = Some(crate::fl!("pdf-live-reload-dirty"));
            return Task::none();
        }
        let Ok(Opened::Ready(info)) = result else {
            // Keep the current valid document on screen if the external writer
            // was mid-write or produced an unreadable file.
            return Task::none();
        };
        if info.page_sizes.is_empty() {
            return Task::none();
        }
        if self.has_sibling_tabs() {
            self.reloaded_from = self.document().cloned();
        }
        self.last_known_stamp = handle.last_stamp();
        let dirty_notice = crate::fl!("pdf-live-reload-dirty");
        if self.notice.as_deref() == Some(dirty_notice.as_str()) {
            self.notice = None;
        }
        self.viewer_generation += 1;
        let viewer_generation = self.viewer_generation;
        self.outline_loaded = false;
        self.notes_current_at = None;
        self.notes.clear();
        self.clear_redact_confirm();
        let outline = handle.outline();
        let pool = render_pool();
        let paper = self.viewer().map(PdfViewer::paper_mode).unwrap_or_default();
        let mut viewer = PdfViewer::new(handle.clone(), info.clone(), Arc::clone(&pool));
        viewer.init_paper_mode(paper);
        viewer.placement = Placement::reading(self.width_margins);
        viewer.edit.image_mode = self.image_mode;
        viewer.edit.set_tools(self.markup_tools);
        viewer.live_text_enabled = self.live_text_enabled;
        viewer.set_tab_active(self.tab_active);
        viewer.device_scale = self.device_scale;
        let restore_primary =
            viewer.restore_live_place(place.mode, place.fit, place.page, place.view);
        let primary_requests = viewer.take_requests();
        viewer.set_locks(self.reading.locks);
        self.state = State::Ready(Box::new(viewer));
        let primary_scrolls: Vec<Task<Message>> = primary_requests
            .into_iter()
            .map(|req| self.perform_request(req))
            .collect();

        let split_task = if let Some((s_mode, s_fit, s_page, s_view)) = self
            .split_viewer
            .as_ref()
            .map(|split| (split.mode, split.fit, split.current, split.view))
        {
            let mut split = PdfViewer::new(handle, info, pool);
            split.init_paper_mode(paper);
            split.placement = Placement::reading(self.width_margins);
            split.read_only = true;
            split.live_text_enabled = self.live_text_enabled;
            split.set_tab_active(self.tab_active);
            split.device_scale = self.device_scale;
            let restore_split = split.restore_live_place(s_mode, s_fit, s_page, s_view);
            let split_requests = split.take_requests();
            split.set_locks(self.reading.locks);
            self.split_viewer = Some(Box::new(split));
            let split_scrolls: Vec<Task<Message>> = split_requests
                .into_iter()
                .map(|req| self.perform_split_request(req))
                .collect();
            Task::batch(
                std::iter::once(restore_split.map(Message::SplitViewer)).chain(split_scrolls),
            )
        } else {
            if !self.pairing.paired {
                self.reading.linked = Default::default();
                self.reading.pane = Default::default();
            }
            Task::none()
        };

        let outline = Task::perform(outline, move |result| {
            Message::OutlineLoaded(viewer_generation, 0, flatten(result).unwrap_or_default())
        });
        let (offset, height) = self.thumbnails_view;
        Task::batch(
            [
                restore_primary.map(Message::Viewer),
                split_task,
                outline,
                self.thumbnails_for(offset, height),
                self.load_notes(),
            ]
            .into_iter()
            .chain(primary_scrolls),
        )
    }

    pub fn position_reference(&mut self, action: ui::reading::split::Reference) -> Task<Message> {
        let Some(orientation) = action.apply(
            self.split_viewer.is_some(),
            &mut self.reading,
            &mut self.split_ratio,
            self.split_orientation,
        ) else {
            return Task::none();
        };
        self.split_drag_start = None;
        self.open_split_view(orientation)
    }

    fn open_split_view(
        &mut self,
        orientation: prev_store::settings::SplitOrientation,
    ) -> Task<Message> {
        if self.image_mode || self.slideshow.is_some() {
            return Task::none();
        }
        self.menu = None;
        self.split_orientation = orientation;
        self.carry_place();
        if let Some(split) = self.split_viewer.as_mut() {
            split.carry_place();
            // The real panes report their measured size after layout.
            // Adding their old heights or widths guesses the wrong zoom.
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let mut split = PdfViewer::new(
            viewer.handle.clone(),
            viewer.info.clone(),
            viewer.render_pool(),
        );
        split.init_paper_mode(viewer.paper_mode());
        split.enhancements = viewer.enhancements.clone();
        split.placement = Placement::reading(self.width_margins);
        split.read_only = true;
        split.live_text_enabled = self.live_text_enabled;
        split.set_tab_active(self.tab_active);
        split.device_scale = self.device_scale;
        let restore = split.start_reference(viewer);
        split.set_locks(self.reading.locks);
        self.split_viewer = Some(Box::new(split));
        restore.map(Message::SplitViewer)
    }

    /// One paper choice per PDF, including its optional second view.
    fn set_paper(&mut self, mode: super::PaperMode) -> Task<Message> {
        let Some(viewer) = self.viewer_mut() else { return Task::none() };
        if viewer.paper_mode() == mode {
            return Task::none();
        }
        let main = viewer.set_paper_mode(mode).map(Message::Viewer);
        let split = self.split_viewer.as_mut().map_or_else(Task::none, |split| {
            split.set_paper_mode(mode).map(Message::SplitViewer)
        });
        let (offset, height) = self.thumbnails_view;
        Task::batch([main, split, self.thumbnails_for(offset, height)])
    }

    fn toggle_split_view(&mut self) -> Task<Message> {
        if self.image_mode || self.slideshow.is_some() {
            return Task::none();
        }
        self.menu = None;
        if self.split_viewer.is_some() {
            self.carry_place();
            self.split_viewer = None;
            self.reading.linked = Default::default();
            self.reading.pane = Default::default();
            self.split_drag_start = None;
            return Task::none();
        }
        self.open_split_view(self.split_orientation)
    }

    fn split_viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        self.route_input(message, Self::split_viewer_update_allowed)
    }

    fn split_viewer_update_allowed(&mut self, message: PdfMessage) -> Task<Message> {
        let Some(split) = self.split_viewer.as_mut() else {
            return Task::none();
        };
        if matches!(message, PdfMessage::Editing(_)) {
            return Task::none();
        }
        let task = split.update(message).map(Message::SplitViewer);
        let requests = split.take_requests();
        let performed: Vec<Task<Message>> = requests
            .into_iter()
            .map(|req| self.perform_split_request(req))
            .collect();
        Task::batch(std::iter::once(task).chain(performed))
    }

    fn perform_split_request(&mut self, request: Request) -> Task<Message> {
        match request {
            Request::ScrollTo { x, y } => operation::scroll_to(
                self.split_canvas_id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(x),
                    y: Some(y),
                },
            ),
            Request::OpenUri(uri) => Task::perform(portal::open_uri(uri), Message::OpenUriFinished),
            Request::Notice(notice) => {
                self.notice = Some(notice);
                Task::none()
            }
            Request::RedactionsApplied(count) if self.image_mode => {
                self.notice = Some(crate::fl!("pages-redactions-applied", count = count));
                Task::none()
            }
            Request::RedactionsApplied(count) => {
                if self.save_failed || self.discarded || self.rename_in_progress() {
                    return Task::none();
                }
                let generation = self.save_generation;
                self.pending_redaction_notice =
                    Some((generation, crate::fl!("pages-redactions-applied", count = count)));
                self.write(generation, false)
            }
            // Belt-and-suspenders: split_viewer is read_only, but if any change
            // notification ever surfaced, never discard autosave tracking.
            Request::Changed => self.perform_request(Request::Changed),
            _ => Task::none(),
        }
    }

    fn sync_split_viewer(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let info = viewer.info.clone();
        if let Some(split) = self.split_viewer.as_mut() {
            split.enhancements = viewer.enhancements.clone();
            split.sync_external_mutation(info).map(Message::SplitViewer)
        } else {
            Task::none()
        }
    }

    #[cfg(target_os = "macos")]
    pub fn share_available(&self) -> bool {
        let status = self.share_status();
        let exists = self.path.is_file();
        status.permits(exists) || status.waits_for_save(exists)
    }

    fn print_available(&self) -> bool {
        !self.exported_unwritten
            && !self.rename_in_progress()
            && self.viewer().is_some_and(|v| v.page_count() > 0)
    }

    #[cfg(target_os = "macos")]
    fn lookup_window_point(
        &self,
        viewer: &PdfViewer,
        doc: (f32, f32),
        height: f32,
    ) -> ((f64, f64), f64) {
        let canvas = self.canvas_bounds.get();
        let raw_x = canvas.x + doc.0 - viewer.view.x;
        let raw_y = canvas.y + doc.1 - viewer.view.y;
        let (x, y) = if canvas.width > 24.0 && canvas.height > 32.0 {
            (
                raw_x.clamp(canvas.x + 12.0, canvas.x + canvas.width - 12.0),
                raw_y.clamp(canvas.y + 18.0, canvas.y + canvas.height - 12.0),
            )
        } else {
            (raw_x.max(0.0), raw_y.max(0.0))
        };
        let font_size = f64::from((height / 1.2).clamp(10.0, 36.0));
        ((f64::from(x), f64::from(y)), font_size)
    }

    #[cfg(target_os = "macos")]
    pub fn context_menu(&mut self, surface: usize, x: f32, y: f32, destination: crate::ask::Destination) -> Task<Message> {
        use super::context_macos::{self, MenuPick};
        self.pill_dismissed = true;
        self.menu_request = self.menu_request.wrapping_add(1);

        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !viewer.view.contains(x, y) || viewer.page_change_pending() || self.rename_in_progress()
        {
            return Task::none();
        }
        let Some((page, point)) = viewer.layout.hit(x, y) else {
            return Task::none();
        };
        if viewer.selection.is_none()
            && let Some((_, annotation)) = viewer.eraser_at(x, y)
            && annotation.kind.is_editable()
        {
            let id = annotation.id.clone();
            let kind = annotation.kind.clone();
            let copy_text = note_copy_text(annotation);
            let annotation_snapshot = annotation.clone();
            let edit = &mut self.viewer_mut().unwrap().edit;
            if edit.text.is_none() {
                edit.selected = Some((page, id.clone()));
            }
            let menu_entries = if kind == prev_pdf::annotation::Kind::Note {
                context_macos::page_note_entries(&annotation_snapshot, copy_text.is_some())
            } else {
                context_macos::annotation_entries(&kind)
            };
            return match context_macos::show(surface, &menu_entries) {
                Some(MenuPick::EditNote) => self.edit_page_note(page, &id),
                Some(MenuPick::SetNoteColor(index)) => {
                    if let Some(&(default_color, _)) = markup_ui::palette::NOTES.get(index) {
                        let color = self.color_prefs.resolved(
                            markup_ui::ColorPalette::Note,
                            index,
                            default_color,
                        );
                        self.update(Message::SetNoteColor(page, id, color))
                    } else {
                        Task::none()
                    }
                }
                Some(MenuPick::CustomNoteColor) => {
                    let initial = annotation_snapshot.style.color.unwrap_or(
                        prev_pdf::annotation::Rgb::from_channels(prev_store::settings::CREAM_CORAL),
                    );
                    let show = self.update(Message::ShowSidebar(Some(Sidebar::Notes)));
                    Task::batch([
                        show,
                        self.update(Message::OpenNoteCustomColor(page, id, initial)),
                    ])
                }
                Some(MenuPick::CopyNote) => copy_text
                    .map(|text| self.update(Message::CopyNoteText(text)))
                    .unwrap_or_else(Task::none),
                Some(MenuPick::ApplyRedactions) => self.page_action(PageAction::Redact),
                Some(MenuPick::DeleteNote) => self.update(Message::DeleteNote(page, id)),
                _ => Task::none(),
            };
        }

        if !self.image_mode
            && let Some(load) = self.request_context_page(viewer, page, (x, y), point, false)
        {
            return load;
        }
        self.ready_context_menu(surface, (x, y), (page, point), destination)
    }

    #[cfg(target_os = "macos")]
    fn ready_context_menu(
        &mut self,
        surface: usize,
        (x, y): (f32, f32),
        (page, point): (usize, prev_pdf::geometry::Point),
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        let word_only = ask::Capture::resolve_word(self.viewer_mut().unwrap(), x, y);
        let capture = if self.image_mode {
            None
        } else {
            ask::Capture::new(self.viewer().unwrap(), page, point, false, destination).map(Box::new)
        };
        if word_only {
            #[cfg(not(test))]
            {
                return Task::perform(
                    spawn(|| std::thread::sleep(std::time::Duration::from_millis(16))),
                    move |_| Message::OpenContextMenu {
                        capture,
                        surface,
                        x,
                        y,
                        word_only: true,
                    },
                );
            }
            #[cfg(test)]
            {
                return self.run_context_menu(surface, x, y, true, capture);
            }
        }

        self.run_context_menu(surface, x, y, false, capture)
    }

    #[cfg(target_os = "macos")]
    fn run_context_menu(
        &mut self,
        surface: usize,
        x: f32,
        y: f32,
        word_only: bool,
        capture: Option<Box<ask::Capture>>,
    ) -> Task<Message> {
        use super::context_macos::{self, Command, PageMenuActions};
        use prev_pdf::annotation::TextMarkup;
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !viewer.view.contains(x, y) || viewer.page_change_pending() || self.rename_in_progress()
        {
            return Task::none();
        }
        let Some((page, point)) = viewer.layout.hit(x, y) else {
            return Task::none();
        };
        let link = viewer.link_at(x, y);
        let copy_link = matches!(&link, Some(prev_pdf::engine::LinkTarget::Uri(_)));
        if capture.as_ref().is_some_and(|c| !c.matches_menu(self)) {
            return Task::none();
        }
        let image = if self.image_mode {
            None
        } else {
            capture.as_deref().and_then(ask::Capture::figure)
                .map(|id| Self::menu_for_image(viewer, page, id))
                .or_else(|| Self::image_menu(viewer, page, point))
        };
        let actions = PageMenuActions {
            ask: capture.as_ref().map(|c| c.destination.label()),
            image: image.as_ref().map(|(_, menu)| *menu),
            paste: !self.image_mode && crate::paste::can_paste_markup(),
            bookmarked: self.bookmarks.iter().any(|b| b.page == page),
            image_mode: self.image_mode,
            ocr_active: viewer.is_page_ocr(page),
            has_native_text: viewer.page_has_native_text(page),
            share: self.share_available(),
            print: self.print_available(),
        };
        let lookup_anchor = viewer
            .selection_lookup_anchor()
            .map(|(_, origin, h)| self.lookup_window_point(viewer, origin, h));
        let message = match context_macos::choose(
            surface,
            viewer,
            link.is_some(),
            copy_link,
            actions,
            word_only,
            lookup_anchor,
        ) {
            Some(Command::Ask) => return capture.map_or_else(Task::none, |c| c.prepare(self)),
            Some(Command::Image(action)) => {
                let Some((id, _)) = image else {
                    return Task::none();
                };
                return self.image_action(page, id, action, false);
            }
            Some(Command::Copy) => {
                return self
                    .viewer_mut()
                    .unwrap()
                    .copy_selection()
                    .map(Message::Viewer);
            }
            Some(Command::CopyArea) => {
                return self
                    .viewer_mut()
                    .unwrap()
                    .copy_area()
                    .map_or_else(Task::none, |task| task.map(Message::Viewer));
            }
            Some(Command::CropSelection) => return self.page_action(PageAction::Crop),
            Some(command @ (Command::Highlight | Command::Underline | Command::Strikethrough)) => {
                let style = match command {
                    Command::Underline => TextMarkup::Underline,
                    Command::Strikethrough => TextMarkup::StrikeOut,
                    _ => TextMarkup::Highlight,
                };
                let commit = self.commit_typing();
                let task = self.viewer_mut().unwrap().highlight_selection(style);
                return Task::batch([commit, self.viewer_task(task)]);
            }
            Some(Command::OpenLink) => match link {
                Some(target) => PdfMessage::FollowLink(target),
                None => return Task::none(),
            },
            Some(Command::CopyLink) => {
                return match link {
                    Some(prev_pdf::engine::LinkTarget::Uri(url)) => iced::clipboard::write(url),
                    _ => Task::none(),
                };
            }
            Some(command @ (Command::AddNote | Command::AddText)) => {
                PdfMessage::Editing(EditMessage::CreateContextText {
                    page,
                    point,
                    note: command == Command::AddNote,
                })
            }
            Some(Command::Paste) => {
                let commit = self.commit_typing();
                let edit_count = self.viewer().unwrap().edits_sent();
                return Task::batch([
                    commit,
                    self.read_markup_clipboard()
                        .map(move |result| Message::PastedOnPage(page, point, edit_count, result)),
                ]);
            }
            Some(Command::Bookmark | Command::RemoveBookmark) => {
                return self.toggle_bookmark(page);
            }
            Some(command @ (Command::RotateLeft | Command::RotateRight)) => {
                let action = if command == Command::RotateLeft {
                    PageAction::RotateLeft
                } else {
                    PageAction::RotateRight
                };
                return self.page_action_at(action, Some(page));
            }
            Some(Command::RecognizeText | Command::RerecognizeText) => {
                PdfMessage::RecognizePageText(page)
            }
            Some(Command::UseNativeText) => PdfMessage::UseNativePageText(page),
            Some(Command::Back) => PdfMessage::Back,
            Some(Command::Forward) => PdfMessage::Forward,
            Some(Command::ZoomIn) => PdfMessage::Zoom(Zoom::In),
            Some(Command::ZoomOut) => PdfMessage::Zoom(Zoom::Out),
            Some(Command::ActualSize) => PdfMessage::Zoom(Zoom::ActualSize),
            Some(Command::ZoomFit) => PdfMessage::Zoom(Zoom::FitPage),
            Some(Command::Share) => return Task::done(Message::ShowShareMenu),
            Some(Command::Print) => {
                return self.update(Message::ReadingShortcut(Action::Print));
            }
            Some(Command::SearchWeb) => {
                let query = self
                    .viewer()
                    .and_then(|viewer| viewer.selected_text())
                    .and_then(|text| crate::portal::web_search_url(&text));
                return match query {
                    Some(url) => Task::perform(crate::portal::open_uri(url), Message::OpenUriFinished),
                    None => Task::none(),
                };
            }
            Some(Command::LookUp) | None => return Task::none(),
        };
        if matches!(
            message,
            PdfMessage::Editing(EditMessage::CreateContextText { .. })
        ) {
            let commit = self.commit_typing();
            return Task::batch([commit, self.viewer_update(message)]);
        }
        self.viewer_update(message)
    }

    #[cfg(target_os = "macos")]
    pub fn sidebar_context(&mut self, surface: usize, target: ContextTarget) -> Option<Message> {
        use super::context_macos::{self as context, Command, MenuPick};
        if self.rename_in_progress() {
            return None;
        }
        match target {
            ContextTarget::Bookmark(page) => {
                self.bookmarks
                    .iter()
                    .any(|bookmark| bookmark.page == page)
                    .then_some(())?;
                match context::show(surface, &context::bookmark_entries())? {
                    MenuPick::RenameBookmark => Some(Message::RenameBookmark(page)),
                    MenuPick::DeleteBookmark => Some(Message::ToggleBookmark(page)),
                    _ => None,
                }
            }
            ContextTarget::Note(page, id) => {
                let (_, notes) = self.notes.iter().find(|(number, _)| *number == page)?;
                let annotation = notes.iter().find(|note| note.id == id)?;
                let label = self.viewer()?.page_label(page);
                let copy_text = note_copy_text(annotation);
                let current_color = annotation.style.color;
                let mut items =
                    context::note_entries(&label, &annotation.kind, copy_text.is_some());
                if annotation.kind == prev_pdf::annotation::Kind::Note {
                    let insert_at = items
                        .iter()
                        .position(|e| {
                            matches!(
                                e,
                                context::MenuEntry::Item {
                                    id: MenuPick::EditNote,
                                    ..
                                }
                            )
                        })
                        .map_or(items.len(), |i| i + 1);
                    items.insert(insert_at, context::note_color_submenu(current_color));
                }
                self.note_folder_menu(annotation, &mut items);
                items.extend([
                    context::MenuEntry::Divider,
                    context::delete_entry(&annotation.kind),
                ]);
                match context::show(surface, &items)? {
                    MenuPick::GoToNote => Some(Message::ShowAnnotation(page, id)),
                    MenuPick::EditNote => Some(Message::EditSidebarNote(page, id)),
                    MenuPick::SetNoteColor(index) => {
                        let &(default_color, _) = markup_ui::palette::NOTES.get(index)?;
                        let color = self.color_prefs.resolved(
                            markup_ui::ColorPalette::Note,
                            index,
                            default_color,
                        );
                        Some(Message::SetNoteColor(page, id, color))
                    }
                    MenuPick::CustomNoteColor => {
                        let initial =
                            current_color.unwrap_or(prev_pdf::annotation::Rgb::from_channels(
                                prev_store::settings::CREAM_CORAL,
                            ));
                        Some(Message::OpenNoteCustomColor(page, id, initial))
                    }
                    MenuPick::CopyNote => copy_text.map(Message::CopyNoteText),
                    MenuPick::DeleteNote => Some(Message::DeleteNote(page, id)),
                    MenuPick::MoveNote(folder) => Some(Message::MoveNote(page, id, folder)),
                    _ => None,
                }
            }
            ContextTarget::Thumbnail(page) => {
                if self.image_mode || self.sidebar != Some(Sidebar::Thumbnails) {
                    return None;
                }
                let viewer = self.viewer_mut()?;
                if viewer.page_change_pending() || page >= viewer.page_count() {
                    return None;
                }
                if !viewer.selected_pages.contains(&page) {
                    viewer.pick_page(page, super::viewer::Pick::Only);
                }
                let count = viewer.selected_pages.len();
                let can_delete = count < viewer.page_count();
                self.pages_focus = true;
                self.search_focused = false;
                let bookmarked = self.bookmarks.iter().any(|b| b.page == page);
                let paste_pages = pages_ui::clipboard().map(|(_, pages)| pages);
                match context::show(
                    surface,
                    &context::thumbnail_entries(bookmarked, count, can_delete, paste_pages),
                )? {
                    MenuPick::Page(Command::RotateLeft) => {
                        Some(Message::PageAction(PageAction::RotateLeft))
                    }
                    MenuPick::Page(Command::RotateRight) => {
                        Some(Message::PageAction(PageAction::RotateRight))
                    }
                    MenuPick::Page(Command::Bookmark) => Some(Message::ToggleBookmark(page)),
                    MenuPick::CopyPages => Some(Message::PageAction(PageAction::Copy)),
                    MenuPick::PastePages => Some(Message::PageAction(PageAction::Paste)),
                    MenuPick::InsertBlank => Some(Message::PageAction(PageAction::InsertBlank)),
                    MenuPick::InsertFile => Some(Message::PageAction(PageAction::InsertFile)),
                    MenuPick::ExportPages => Some(Message::PageAction(PageAction::Export)),
                    MenuPick::DeletePages => Some(Message::PageAction(PageAction::Delete)),
                    _ => None,
                }
            }
            ContextTarget::Folder(id) => self.folder_context(surface, id),
            ContextTarget::Toolbar => {
                if !self.toolbar_context_available() {
                    return None;
                }
                (context::show(surface, &context::toolbar_entries())
                    == Some(MenuPick::CustomizeToolbar))
                .then_some(Message::Customize(Customize::Open))
            }
            ContextTarget::MarkupToolbar => {
                if !self.markup_toolbar_context_available() {
                    return None;
                }
                (context::show(surface, &context::toolbar_entries())
                    == Some(MenuPick::CustomizeToolbar))
                .then_some(Message::Customize(Customize::Open))
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn toolbar_context_available(&self) -> bool {
        !self.is_customizing() && (!self.fullscreen || self.bars_shown())
    }

    #[cfg(target_os = "macos")]
    fn markup_toolbar_context_available(&self) -> bool {
        !self.is_customizing() && !self.image_mode && (!self.fullscreen || self.bars_shown())
    }

    #[cfg(target_os = "macos")]
    fn toolbar_context<'a>(&self, content: Element<'a, Message>) -> Element<'a, Message> {
        if self.toolbar_context_available() {
            super::context_macos::area(
                content,
                self.modifiers,
                Message::SidebarContext(ContextTarget::Toolbar),
            )
        } else {
            content
        }
    }

    #[cfg(target_os = "macos")]
    fn markup_toolbar_context<'a>(&self, content: Element<'a, Message>) -> Element<'a, Message> {
        if self.markup_toolbar_context_available() {
            super::context_macos::area(
                content,
                self.modifiers,
                Message::SidebarContext(ContextTarget::MarkupToolbar),
            )
        } else {
            content
        }
    }
}

#[cfg(target_os = "macos")]
fn note_copy_text(annotation: &prev_pdf::annotation::Annotation) -> Option<String> {
    let title = crate::pdf::viewer::editing::note_title(annotation).trim();
    let contents = annotation.contents.trim();
    match (title.is_empty(), contents.is_empty()) {
        (true, true) => None,
        (false, true) => Some(title.to_owned()),
        (true, false) => Some(contents.to_owned()),
        (false, false) => Some(format!("{title}\n{contents}")),
    }
}

impl PdfWindow {
    pub(crate) fn sync_locks(&mut self) {
        let locks = self.reading.locks;
        if let Some(viewer) = self.viewer_mut() {
            viewer.set_locks(locks);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.set_locks(locks);
        }
    }

    fn route_input(
        &mut self,
        mut message: PdfMessage,
        deliver: fn(&mut Self, PdfMessage) -> Task<Message>,
    ) -> Task<Message> {
        let locks = self.reading.locks;
        let mut partial = false;
        match &mut message {
            PdfMessage::Zoom(_) if locks.zoom => {}
            PdfMessage::Pan { dx, dy } | PdfMessage::ScrollBy { dx, dy } => {
                let delta = locks.filter(*dx, *dy);
                if delta == (*dx, *dy) {
                    return deliver(self, message);
                }
                (*dx, *dy) = delta;
                partial = delta != (0., 0.);
            }
            _ => return deliver(self, message),
        }
        let notice = self
            .reading
            .update(crate::ui::reading::controls::Control::Blocked)
            .map(Message::Reading);
        if partial {
            Task::batch([notice, deliver(self, message)])
        } else {
            notice
        }
    }

    fn viewer_update(&mut self, message: PdfMessage) -> Task<Message> {
        self.route_input(message, Self::viewer_update_allowed)
    }

    fn viewer_update_allowed(&mut self, message: PdfMessage) -> Task<Message> {
        if let Some(task) = self.image_to_panel(&message) {
            return task;
        }
        if self.image_mode
            && let PdfMessage::Pan { dx, dy } = message
        {
            return operation::scroll_by(
                self.canvas_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            );
        }
        // The page canvas does not see the pointer over the image window's
        // sidebar, so while an image annotation moves on an image's markup
        // the app reports where the pointer is.
        if self.image_mode
            && matches!(
                message,
                PdfMessage::Drag { .. } | PdfMessage::Release { .. }
            )
        {
            crate::drag::watch_pointer(
                matches!(message, PdfMessage::Drag { .. }) && self.moving_image(),
            );
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        if matches!(message, PdfMessage::Press { .. }) {
            if viewer.page_change_pending() {
                return Task::none();
            }
            self.pages_focus = false;
            self.search_focused = false;
        }
        let is_redacted = matches!(
            &message,
            PdfMessage::Restructured(
                _,
                Ok(prev_pdf::worker::Restructured {
                    outcome: prev_pdf::worker::PageOutcome::Redacted(_),
                    ..
                })
            )
        );
        let page_before = viewer.current;
        let view_before = viewer.view;
        let text_before = viewer.edit.text.is_some();
        let field_before = viewer.edit.field.as_ref().map(|field| field.field.id);
        #[cfg(target_os = "macos")]
        let (tool_before, pointer_before) = (viewer.edit.tool, viewer.reading_pointer.get());
        let open_results = self.sidebar.is_some_and(|s| s != Sidebar::Search)
            && !self.image_mode && self.slideshow.is_none()
            && viewer.search.query.trim().is_empty()
            && matches!(&message, PdfMessage::SearchChanged(q) if !q.trim().is_empty());
        let before_edit = viewer.edits_sent();
        let before_figures = viewer.figure_edits();
        let was_searching = self.sidebar == Some(Sidebar::Search) && !viewer.search.query.trim().is_empty();
        let task = viewer.update(message).map(Message::Viewer);
        let figures_changed = viewer.figure_edits() != before_figures;
        let task = if let Some(split) = self.split_viewer.as_mut()
            && before_edit != viewer.edits_sent() && split.enhancements != viewer.enhancements
        {
            Task::batch([task, split.set_enhancements(viewer.enhancements.clone()).map(Message::SplitViewer)])
        } else { task };
        if figures_changed
            && matches!(
                self.notice.as_deref(),
                Some(sharpen::SHARPENED_NOTICE | sharpen::RESTORED_NOTICE)
            )
        {
            self.notice = None;
        }
        let cleared = was_searching && viewer.search.query.trim().is_empty();
        // Every tool change passes here, so the Hand that Add Note replaces is
        // remembered once and forgotten as soon as another tool is in use.
        #[cfg(target_os = "macos")]
        if viewer.edit.tool != super::markup::Tool::Note {
            self.note_return_pointer = None;
        } else if tool_before != super::markup::Tool::Note {
            use super::viewer::ReadingPointer;
            self.note_return_pointer = matches!(
                pointer_before,
                ReadingPointer::Hand | ReadingPointer::KeyHand
            )
            .then_some(pointer_before);
        }
        if self.sidebar_place == SidebarPlace::AwaitingResize
            && viewer.view.width != view_before.width
        {
            self.sidebar_place = SidebarPlace::Dirty;
        }
        let mut focus = Vec::new();
        if !text_before && viewer.edit.text.is_some() {
            focus.push(operation::focus(self.text_editor_id.clone()));
        }
        let field_after = viewer.edit.field.as_ref().map(|field| field.field.id);
        if field_after.is_some() && field_after != field_before {
            focus.push(operation::focus(self.field_input_id.clone()));
            focus.push(operation::select_all(self.field_input_id.clone()));
        }
        if !focus.is_empty() {
            self.search_focused = false;
        }
        let task = Task::batch(std::iter::once(task).chain(focus));
        let had_selection = !viewer.selected_pages.is_empty();
        // Moving elsewhere in the document leaves the chosen pages behind.
        if viewer.current != page_before && !viewer.selected_pages.contains(&viewer.current) {
            viewer.clear_page_selection();
        }
        if had_selection && viewer.selected_pages.is_empty() {
            viewer.selection_cleared();
        }
        let requests = viewer.take_requests();
        // Page edits decide separately whether to follow their landing page.
        let follow = if viewer.current == page_before
            || requests
                .iter()
                .any(|request| matches!(request, Request::PagesChanged { .. }))
        {
            Task::none()
        } else {
            self.follow_thumbnail()
        };
        let performed: Vec<Task<Message>> = requests
            .into_iter()
            .map(|request| self.perform_request(request))
            .collect();
        if is_redacted {
            let warning = self
                .forget_versions()
                .or_else(|| self.redaction_version_warning.take());
            if let Some(warning) = warning {
                self.pending_redaction_notice = None;
                self.notice = Some(warning);
            }
        }
        let next_insert = self.after_viewer_update();
        let results = if open_results && self.viewer().is_some_and(|v| !v.search.query.trim().is_empty()) {
            self.handle(Message::ShowSidebar(Some(Sidebar::Search)))
        } else if cleared {
            self.close_results()
        } else {
            self.follow_results(false)
        };
        Task::batch(
            std::iter::once(task)
                .chain(performed)
                .chain([follow, next_insert, results]),
        )
    }

    fn thumbnail_width(&self) -> f32 {
        (self.sidebar_width.value - THUMBNAIL_INSET).max(1.0)
    }

    /// Scrolls the thumbnail list so the current page's thumbnail is in view.
    fn follow_thumbnail(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some()
            || self.thumb_drag_y.is_some()
            || self.thumbnail_drag.is_some()
        {
            return Task::none();
        }
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let heights = viewer
            .info
            .page_sizes
            .iter()
            .map(|size| thumbnail_height(size, self.thumbnail_width()) + THUMBNAIL_SPACING);
        let top: f32 = heights.clone().take(viewer.current).sum();
        let height = heights.clone().nth(viewer.current).unwrap_or(0.0);
        let (offset, visible) = self.thumbnails_view;
        if visible <= 0.0 || (top >= offset && top + height <= offset + visible) {
            return Task::none();
        }
        let target = (top - (visible - height) / 2.0).max(0.0);
        self.thumbnails_view.0 = target;
        operation::scroll_to(
            self.thumbnails_id.clone(),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    fn perform_request(&mut self, request: Request) -> Task<Message> {
        match request {
            Request::ScrollTo { x, y } => operation::scroll_to(
                self.canvas_id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(x),
                    y: Some(y),
                },
            ),
            Request::MarkupSettingChanged(setting) => {
                Task::done(Message::MarkupSettingChanged(setting))
            }
            Request::OpenUri(uri) => Task::perform(portal::open_uri(uri), Message::OpenUriFinished),
            Request::Changed if self.image_mode => {
                self.clear_redact_confirm();
                self.save_generation += 1;
                self.load_notes()
            }
            Request::Changed => {
                self.clear_redact_confirm();
                let notes = self.load_notes();
                let split_sync = self.sync_split_viewer();
                self.save_generation += 1;
                let generation = self.save_generation;
                let delay = crate::autosave_delay(AUTOSAVE_DELAY);
                Task::batch([
                    notes,
                    split_sync,
                    Task::perform(spawn(move || std::thread::sleep(delay)), move |_| {
                        Message::AutosaveDue(generation)
                    }),
                ])
            }
            Request::Notice(notice) => {
                self.notice = Some(notice);
                Task::none()
            }
            Request::RedactionsApplied(count) if self.image_mode => {
                self.notice = Some(crate::fl!("pages-redactions-applied", count = count));
                Task::none()
            }
            Request::RedactionsApplied(count) => {
                if self.save_failed || self.discarded || self.rename_in_progress() {
                    return Task::none();
                }
                let generation = self.save_generation;
                self.pending_redaction_notice =
                    Some((generation, crate::fl!("pages-redactions-applied", count = count)));
                self.write(generation, false)
            }
            Request::DragOut(out) => self.drag_out(out),
            Request::PagesChanged {
                follow_thumbnail,
                reload_outline,
            } => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let outline = if reload_outline {
                    let viewer_generation = self.viewer_generation;
                    let epoch = viewer.page_map();
                    Task::perform(viewer.handle.outline(), move |result| {
                        Message::OutlineLoaded(
                            viewer_generation, epoch,
                            flatten(result).unwrap_or_default(),
                        )
                    })
                } else {
                    Task::none()
                };
                let (offset, height) = self.thumbnails_view;
                let split_sync = self.sync_split_viewer();
                Task::batch([
                    outline,
                    split_sync,
                    self.thumbnails_for(offset, height),
                    if follow_thumbnail {
                        self.follow_thumbnail()
                    } else {
                        Task::none()
                    },
                ])
            }
        }
    }

    pub fn set_markup_tools(&mut self, tools: prev_store::settings::MarkupTools) {
        self.markup_tools = tools;
        if let State::Ready(viewer) = &mut self.state {
            viewer.edit.set_tools(tools);
        }
    }

    pub fn set_color_prefs(&mut self, prefs: ColorPrefs) {
        self.color_prefs = prefs;
    }

    pub fn is_image_mode(&self) -> bool {
        self.image_mode
    }

    /// Saves edits the autosave has not written yet, for a closing window,
    /// unless the reader chose to close without them.
    pub fn flush(&mut self) -> Option<Task<Message>> {
        if self.rename_in_progress() {
            return None;
        }
        let owed =
            self.save_generation > self.saved_generation || self.has_unsaved_in_flight_edits() || self.viewer().is_some_and(PdfViewer::figures_dirty);
        (!self.image_mode && !self.discarded && owed).then(|| {
            let generation = self.save_generation;
            self.write(generation, true)
        })
    }

    /// For a window about to close, or prev about to quit: text being
    /// typed in a note or field goes in as an edit, then the document
    /// thread writes all it holds, edits the window has not heard back
    /// about yet included, as it takes requests in order. With nothing
    /// to write it writes nothing.
    pub fn save_everything(&mut self) -> Task<Message> {
        if self.rename_in_progress() {
            return Task::none();
        }
        let commit = self.commit_typing();
        // After a failed write the document thread writes the original no
        // more (a retry could leave it unreadable), so closing asks
        // instead; the text typed is in the document all the same, for
        // Export a Copy.
        if self.image_mode || self.discarded || self.save_failed {
            return commit;
        }
        if self.pending_note_colors > 0 {
            self.pending_save_after_note_colors = true;
            return commit;
        }
        let generation = self.save_generation;
        Task::batch([commit, self.write(generation, true)])
    }

    /// Queue live photo markup before rendering. Count all outstanding edits,
    /// including any already queued by closing the markup bar.
    pub fn commit_markup_typing(&mut self) -> (Task<Message>, u64) {
        if !matches!(self.state, State::Ready(_)) {
            return (Task::none(), 0);
        }
        let text = self.viewer_update(PdfMessage::Editing(EditMessage::CommitText));
        let field = self.viewer_update(PdfMessage::Editing(EditMessage::CommitField));
        let pending = self.viewer().map_or(0, PdfViewer::pending_edit_count);
        (Task::batch([text, field]), pending)
    }

    pub fn commit_typing(&mut self) -> Task<Message> {
        if self.image_mode || !matches!(self.state, State::Ready(_)) {
            return Task::none();
        }
        Task::batch([
            self.viewer_update(PdfMessage::Editing(EditMessage::FinishCircleErase)),
            self.viewer_update(PdfMessage::Editing(EditMessage::CommitText)),
            self.viewer_update(PdfMessage::Editing(EditMessage::CommitField)),
        ])
    }

    /// Commits any live typing/form entry and snapshots the open document's
    /// full in-memory PDF bytes (including all unsaved grades and edits) for
    /// `File → Combine Files…`.
    pub fn snapshot_for_combine(&mut self) -> Option<(Task<Message>, CombineSnapshot)> {
        if self.image_mode {
            return None;
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        if viewer.page_count() == 0 {
            return None;
        }
        let receiver = viewer.handle.print_copy();
        let fut =
            Box::pin(async move { flatten(receiver.await).map_err(|error| error.describe()) });
        Some((commit, fut))
    }

    /// How far the file is from holding every edit the window shows.
    pub fn save_state(&self) -> crate::saving::SaveState {
        use crate::saving::SaveState;
        let State::Ready(viewer) = &self.state else {
            return SaveState::Saved;
        };
        if self.image_mode || self.discarded {
            return SaveState::Saved;
        }
        if self.rename_in_progress()
            || self.saves_running > 0
            || (self.has_sibling_tabs() && (self.peer_saving || viewer.has_edits_in_flight()))
            || self.pending_note_colors > 0
            || !self.pending_inserts.is_empty()
            || self.active_insert.is_some()
        {
            return SaveState::Saving;
        }
        // Edits owed are asked of the document thread first, which knows
        // of those the window has not heard back about.
        if self.save_failed || self.insert_failed {
            return SaveState::Failed;
        }
        let typing =
            viewer.edit.text.is_some() || viewer.edit.field.is_some() || viewer.circle_edit_owed();
        if self.save_generation > self.saved_generation
            || viewer.figures_dirty()
            || typing
            || self.has_unsaved_in_flight_edits()
        {
            return SaveState::Owed;
        }
        SaveState::Saved
    }

    /// Prints a copy of the whole document as the window shows it, made
    /// by the document thread once every edit asked of it is in, text
    /// being typed included, with its layers shown and hidden as on
    /// screen. Never the file itself: it may lack edits not yet written.
    /// Printing writes nothing to the file.
    fn print(&mut self) -> Task<Message> {
        self.close_overflow();
        let commit = self.commit_typing();
        if self.pending_note_colors > 0 {
            self.pending_print_after_note_colors = true;
            return commit;
        }
        let State::Ready(viewer) = &self.state else {
            return commit;
        };
        if viewer.page_count() == 0 {
            return commit;
        }
        let receiver = viewer.handle.print_copy();
        let copy = Task::perform(
            async move {
                let bytes = flatten(receiver.await)
                    .map_err(|error| crate::fl!("print-failed", error = error.describe()))?;
                spawn(move || {
                    private_copy(&bytes)
                        .map(Arc::new)
                        .map_err(|error| crate::fl!("print-failed", error = error))
                })
                .await
                .unwrap_or_else(|_| Err(crate::fl!("print-stopped")))
            },
            Message::PrintReady,
        );
        Task::batch([commit, copy])
    }

    /// Asks whether to close without the edits prev could not write,
    /// offering to export a copy that holds them.
    pub fn ask_unsaved(&mut self) {
        self.unsaved_prompt = true;
    }

    fn unsaved_choice(&mut self, choice: UnsavedChoice) -> Task<Message> {
        self.unsaved_prompt = false;
        match choice {
            UnsavedChoice::Cancel => Task::none(),
            UnsavedChoice::Discard => {
                self.discarded = true;
                Task::done(Message::CloseWindow)
            }
            UnsavedChoice::Export => {
                let task = self.page_action(PageAction::Export);
                // Everything the window holds, whatever pages are selected.
                if let Some(export) = self.export_dialog.as_mut() {
                    export.selected_only = false;
                }
                task
            }
        }
    }

    fn unsaved_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        component::unsaved_dialog(
            base,
            crate::fl!("pdf-unsaved-failed"),
            Message::Unsaved(UnsavedChoice::Cancel),
            Message::Unsaved(UnsavedChoice::Discard),
            Message::Unsaved(UnsavedChoice::Export),
        )
    }

    /// Writes the document with its edits in place, keeping the original
    /// as a version the first time.
    fn autosave(&mut self, generation: u64) -> Task<Message> {
        if self.rename_in_progress() || generation != self.save_generation {
            return Task::none();
        }
        self.write(generation, false)
    }

    /// Asks the document thread to write the document if it has changes,
    /// answering whether it wrote.
    fn write(&mut self, generation: u64, explicit: bool) -> Task<Message> {
        if self.rename_in_progress() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        // After a failed write the document thread writes the file no
        // more.
        if self.save_failed {
            return Task::none();
        }
        let path = self.path.clone();
        let named = self.path.clone();
        let keep_original = !self.original_kept;
        let covered = viewer.edits_sent();
        let wrote = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let written = Arc::clone(&wrote);
        let figures = viewer.figures_dirty() || !viewer.enhancements.is_empty();
        let writer: prev_pdf::worker::GuardedWriter = Box::new(move |bytes, expected| {
            let saved = write_document(&path, bytes, keep_original, figures, expected)?;
            written.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(Some(saved))
        });
        let receiver = if explicit { viewer.handle.save_guarded(writer) } else { viewer.handle.save_markup(writer) };
        self.saves_running += 1;
        Task::perform(
            async move {
                match receiver.await {
                    Ok(result) => result.map_err(|error| save_failed_notice(&named, &error)),
                    Err(_) => Err(crate::fl!(
                        "pdf-save-failed",
                        error = crate::fl!("pdf-document-closed")
                    )),
                }
            },
            move |result| match result {
                Ok(()) if !wrote.load(std::sync::atomic::Ordering::SeqCst) => {
                    Message::SavedNothing(generation, covered)
                }
                result => Message::Saved(generation, covered, result),
            },
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let reference = self.reference_input(&message);
        let task = self.handle(message);
        let task = if let Some(input) = reference {
            Task::batch([task, self.follow_reference(input)])
        } else {
            task
        };
        match self.abandon_page_edit() {
            Some(cancel) => Task::batch([task, cancel]),
            None => task,
        }
    }

    /// An unfinished page number is dropped, without going anywhere, once
    /// the page or view moves by any route. The field then shows the
    /// current page again and gives the keyboard back to the document.
    fn abandon_page_edit(&mut self) -> Option<Task<Message>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let started = self.page_input_from?;
        if self.page_input.is_none() {
            self.page_input_from = None;
            return None;
        }
        if started == (viewer.current, viewer.view) {
            return None;
        }
        self.page_input = None;
        self.page_input_from = None;
        Some(unfocus_widget(self.page_input_id.clone()))
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Reading(control) => {
                if control.opens_panel() {
                    self.close_overflow_tool();
                    self.close_page_tools();
                    self.open_menu.close();
                }
                let task = self.reading.update(control);
                self.sync_locks();
                task.map(Message::Reading)
            }
            Message::MarkupSettingChanged(_) | Message::ColorPrefsChanged(_) => Task::none(),
            Message::OpenColorPicker(_, _)
            | Message::ColorPickerAction(_)
            | Message::ColorEyedropperPicked(_)
            | Message::MarkupSwatchClicked(_, _, _) => self.markup_update(message),
            #[cfg(target_os = "macos")]
            Message::FigureCopied(ticket, epoch, page, edits, result) => {
                if self.tab_active && self.viewer().is_some_and(|v|
                    ticket.is(&v.alive) && epoch == v.page_map() && !v.page_change_pending() && v.image_edits(page) == edits)
                {
                    self.notice = Some(match result.and_then(|data| crate::paste::copy_figure(&data)) {
                        Ok(()) => "Image copied.".into(),
                        Err(error) => error,
                    });
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Sharpened(ticket, epoch, changes, result) => {
                self.finish_sharpen(ticket, epoch, changes, result)
            }
            #[cfg(target_os = "macos")]
            Message::EnhancedTarget(ticket, epoch, target) => {
                self.enhanced_target(ticket, epoch, target)
            }
            #[cfg(target_os = "macos")]
            Message::OpenContextMenu {
                capture,
                surface,
                x,
                y,
                word_only,
            } => self.run_context_menu(surface, x, y, word_only, capture),
            #[cfg(target_os = "macos")]
            Message::AskReady(..)
            | Message::ContextPageReady(_)
            | Message::ContextMenu { .. }
            | Message::SplitImageContext { .. }
            | Message::SidebarContext(_)
            | Message::ShowShareMenu
            | Message::OpenReadingAssistant
            | Message::ReadingBarPressed
            | Message::ToolbarChanged(_)
            | Message::ReadingBarChanged(_)
            | Message::FullScreenBarChanged(_)
            | Message::RenameSubmitted
            | Message::Renamed(_) => Task::none(), // The app handles native views, toolbar persistence, and rename orchestration.
            #[cfg(target_os = "macos")]
            Message::CopyNoteText(text) => iced::clipboard::write(text),
            #[cfg(target_os = "macos")]
            Message::RevealInFinder => {
                if !self.rename_in_progress() {
                    self.name_popover = None;
                    crate::recents_macos::reveal(&self.path);
                    return unfocus_widget(self.name_popover_id.clone());
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Customize(event) => self.customize(event),
            #[cfg(target_os = "macos")]
            Message::ArrangeMarkup(event) => self.customize(match event {
                MarkupArrange::Open => Customize::Open,
                MarkupArrange::Done => Customize::Done,
            }),
            #[cfg(target_os = "macos")]
            Message::Favorite(event) => self.favorite_event(event),
            #[cfg(target_os = "macos")]
            Message::MainMarkupOption(..) | Message::ToolbarMenu(..) => self.markup_update(message),
            #[cfg(target_os = "macos")]
            Message::MarkupBarChanged(_) => Task::none(),
            #[cfg(target_os = "macos")]
            Message::MarkupOption(..) | Message::MarkupExtras(_) => self.markup_update(message),
            #[cfg(target_os = "macos")]
            Message::StripLaser => {
                let task = self.handle(Message::Laser(laser::Event::Button));
                self.strip_laser_options = self.laser.options_open;
                task
            }
            Message::Laser(event) => {
                if self.image_mode {
                    return Task::none();
                }
                let laser_was_on = self.laser.active;
                let task = match event {
                    laser::Event::Toggle => {
                        let next = !self.laser.active;
                        if next {
                            self.close_tool_palette();
                            self.laser.active = true;
                            self.laser.options_open = false;
                        } else {
                            self.laser.deactivate();
                        }
                        Task::none()
                    }
                    laser::Event::Button => {
                        #[cfg(target_os = "macos")]
                        {
                            self.strip_laser_options = false;
                        }
                        if self.laser.active {
                            let next = !self.laser.options_open;
                            if next {
                                self.close_overflow();
                                self.menu = None;
                                self.color_picker = None;
                            }
                            self.laser.options_open = next;
                        } else {
                            self.close_overflow();
                            self.menu = None;
                            self.color_picker = None;
                            self.laser.active = true;
                            self.laser.options_open = false;
                        }
                        Task::none()
                    }
                    laser::Event::CloseOptions => {
                        self.laser.options_open = false;
                        Task::none()
                    }
                    laser::Event::SetActive(active) => {
                        if active {
                            self.close_overflow();
                            self.menu = None;
                            self.color_picker = None;
                            self.laser.active = true;
                            self.laser.options_open = false;
                        } else {
                            self.laser.deactivate();
                        }
                        Task::none()
                    }
                    laser::Event::SetColor(_)
                    | laser::Event::SetTail(_)
                    | laser::Event::SetGravity(_)
                    | laser::Event::SetDuration(_)
                    | laser::Event::SetSize(_) => {
                        self.laser.apply(event);
                        Task::done(Message::LaserPrefsChanged(
                            self.laser.color,
                            self.laser.tail,
                            self.laser.gravity,
                            self.laser.duration,
                            self.laser.size,
                        ))
                    }
                    laser::Event::Press(_) | laser::Event::Move(_)
                    | laser::Event::Release | laser::Event::Leave => {
                        self.laser.apply(event);
                        Task::none()
                    }
                };
                // Turning the Laser on is choosing another pointer.
                if !laser_was_on && self.laser.active {
                    return Task::batch([task, self.end_note_tool()]);
                }
                task
            }
            Message::LaserPrefsChanged(_, _, _, _, _) => Task::none(),
            Message::ToggleNoteFilter => {
                self.note_filter_open = !self.note_filter_open;
                self.note_actions_open = false;
                Task::none()
            }
            Message::NoteActions(open) => {
                self.note_actions_open = open;
                self.note_filter_open = false;
                Task::none()
            }
            Message::BookmarkActions(open) => {
                self.bookmark_actions_open = open;
                Task::none()
            }
            Message::BookmarkThisPage => {
                self.bookmark_actions_open = false;
                match self.viewer() {
                    Some(viewer) => {
                        let page = viewer.current;
                        self.toggle_bookmark(page)
                    }
                    None => Task::none(),
                }
            }
            Message::SetNoteFilter(filter) => {
                self.note_filter = filter;
                self.note_filter_open = false;
                Task::none()
            }
            Message::EscapeNoteEdit => {
                self.escape_handled = true;
                let action = if self
                    .viewer()
                    .is_some_and(|viewer| viewer.edit.note_colors_open)
                {
                    EditMessage::ToggleNoteColors
                } else {
                    EditMessage::CommitText
                };
                self.update(Message::Edit(action))
            }
            #[cfg(target_os = "macos")]
            Message::ToggleNamePopover => {
                if self.image_mode
                    || self.customizing.is_some()
                    || self.tips
                    || !matches!(self.state, State::Ready(_))
                {
                    return Task::none();
                }
                if self.rename_in_progress() {
                    return Task::none();
                }
                if self.name_popover.is_some() {
                    self.name_popover = None;
                    return unfocus_widget(self.name_popover_id.clone());
                }
                let name = self
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.open_name_popover_with_text(&name)
            }
            #[cfg(target_os = "macos")]
            Message::CloseNamePopover => {
                if self.rename_in_progress() {
                    return Task::none();
                }
                self.name_popover = None;
                unfocus_widget(self.name_popover_id.clone())
            }
            #[cfg(target_os = "macos")]
            Message::NamePopoverAction(action) => {
                use iced::widget::text_editor::{Action as EditorAction, Edit};
                let Some(popover) = self.name_popover.as_mut() else {
                    return Task::none();
                };
                if !matches!(popover.phase, RenamePhase::Editing) {
                    return Task::none();
                }
                match action {
                    EditorAction::Edit(Edit::Enter)
                    | EditorAction::Edit(Edit::Insert('\r' | '\n' | '\t')) => {}
                    EditorAction::Edit(Edit::Paste(text)) => {
                        let cleaned: String = text
                            .chars()
                            .filter(|&c| !matches!(c, '\r' | '\n'))
                            .collect();
                        popover
                            .content
                            .perform(EditorAction::Edit(Edit::Paste(Arc::new(cleaned))));
                        popover.error = None;
                    }
                    EditorAction::Edit(edit) => {
                        popover.content.perform(EditorAction::Edit(edit));
                        popover.error = None;
                    }
                    other => popover.content.perform(other),
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::RenameWaitOver(wait_id) => {
                if let Some(popover) = self.name_popover.as_mut()
                    && matches!(
                        popover.phase,
                        RenamePhase::WaitingToSettle {
                            wait_id: active,
                            ..
                        } if active == wait_id
                    )
                {
                    popover.phase = RenamePhase::Editing;
                    popover.error = Some(crate::fl!("rename-still-saving"));
                    return operation::focus(self.name_popover_id.clone());
                }
                Task::none()
            }
            Message::Opened(Ok(Opened::Ready(info))) => self.ready(info),
            Message::Opened(Ok(Opened::NeedsPassword)) => {
                if let State::Opening(handle) = &self.state {
                    self.last_known_stamp = handle.last_stamp();
                    self.state = State::Locked {
                        handle: handle.clone(),
                        password: String::new(),
                        wrong: false,
                    };
                }
                Task::none()
            }
            Message::Opened(Err(error)) => {
                self.state = State::Failed(error);
                Task::none()
            }
            Message::PasswordChanged(value) => {
                if let State::Locked { password, .. } = &mut self.state {
                    *password = value;
                }
                Task::none()
            }
            Message::SubmitPassword => match &self.state {
                State::Locked {
                    handle, password, ..
                } => {
                    let receiver = handle.authenticate(password.clone());
                    Task::perform(receiver, |result| {
                        Message::Unlocked(flatten(result).map_err(|error| error.describe()))
                    })
                }
                _ => Task::none(),
            },
            Message::Unlocked(Ok(Some(info))) => self.ready(info),
            Message::Unlocked(Ok(None)) => {
                if let State::Locked {
                    wrong, password, ..
                } = &mut self.state
                {
                    *wrong = true;
                    password.clear();
                }
                Task::none()
            }
            Message::Unlocked(Err(error)) => {
                self.state = State::Failed(error);
                Task::none()
            }
            Message::Viewer(message) => {
                match &message {
                    PdfMessage::Release { .. } => {
                        self.pill_dismissed = false;
                        self.pill_copied = false;
                    }
                    PdfMessage::UserViewChanged(_) | PdfMessage::Zoom(_) => {
                        self.pill_dismissed = true;
                    }
                    _ => {}
                }
                self.viewer_update(message)
            }
            Message::PillHighlight => {
                self.pill_dismissed = true;
                self.pill_copied = false;
                let commit = self.commit_typing();
                let Some(viewer) = self.viewer_mut() else {
                    return commit;
                };
                let task = viewer.highlight_selection(prev_pdf::annotation::TextMarkup::Highlight);
                Task::batch([commit, self.viewer_task(task)])
            }
            Message::PillCopy => {
                if self.viewer().is_none() {
                    return Task::none();
                }
                self.pill_copied = true;
                self.pill_copy_ticket = self.pill_copy_ticket.wrapping_add(1);
                let ticket = self.pill_copy_ticket;
                let copy = self
                    .viewer_mut()
                    .unwrap()
                    .copy_selection()
                    .map(Message::Viewer);
                let hide = Task::perform(
                    spawn(|| std::thread::sleep(std::time::Duration::from_millis(600))),
                    move |_| Message::PillCopiedDone(ticket),
                );
                Task::batch([copy, hide])
            }
            Message::PillCopiedDone(ticket) => {
                if self.pill_copy_ticket == ticket {
                    self.pill_copied = false;
                    self.pill_dismissed = true;
                }
                Task::none()
            }
            Message::PillNote { page, point } => {
                self.pill_dismissed = true;
                self.pill_copied = false;
                let commit = self.commit_typing();
                let create =
                    self.viewer_update(PdfMessage::Editing(EditMessage::CreateContextText {
                        page,
                        point,
                        note: true,
                    }));
                Task::batch([commit, create])
            }
            #[cfg(target_os = "macos")]
            Message::PillLookUp => {
                self.pill_dismissed = true;
                self.pill_copied = false;
                if let Some(viewer) = self.viewer() {
                    if let Some((text, origin, height)) = viewer.selection_lookup_anchor() {
                        let (at, size) = self.lookup_window_point(viewer, origin, height);
                        crate::lookup_macos::show(&text, at, size);
                    } else if let Some(text) = viewer.selected_text()
                        && let Some(at) = crate::lookup_macos::pointer_in_key_window()
                    {
                        crate::lookup_macos::show(&text, at, 14.0);
                    }
                }
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::ChooseReadingHand => {
                let Some((ptr, tool)) = self
                    .viewer()
                    .map(|v| (v.reading_pointer.get(), v.edit.tool))
                else {
                    return Task::none();
                };
                if !self.expanded_bar_shown.get() || ptr == super::viewer::ReadingPointer::Hidden {
                    return Task::none();
                }
                self.laser.deactivate();
                let task = if tool != super::markup::Tool::Select {
                    self.update(Message::Edit(EditMessage::SetTool(
                        super::markup::Tool::Select,
                    )))
                } else {
                    Task::none()
                };
                if let Some(viewer) = self.viewer() {
                    viewer
                        .reading_pointer
                        .set(super::viewer::ReadingPointer::Hand);
                }
                task
            }
            Message::ReadingAddNoteButton => {
                if self.image_mode {
                    return Task::none();
                }
                if self
                    .viewer()
                    .is_some_and(|v| v.edit.tool == super::markup::Tool::Note)
                {
                    self.stop_reading_note()
                } else {
                    self.activate_reading_note()
                }
            }
            Message::StopReadingNote => self.stop_reading_note(),
            Message::ReadingShortcut(action) => self.shortcut(action).unwrap_or_else(Task::none),
            Message::CloseResults => self.close_results(),
            Message::RailScrolled(which, y) => {
                if self.sidebar == Some(which) {
                    self.results.rail_y = y;
                }
                Task::none()
            }
            Message::ResultsScrolled(viewport) => {
                self.results.scrolled(viewport);
                Task::none()
            }
            Message::ShowSidebar(sidebar) => {
                if sidebar != Some(Sidebar::Thumbnails) {
                    self.pages_focus = false;
                    if let Some(viewer) = self.viewer_mut() {
                        viewer.clear_page_selection();
                    }
                }
                if sidebar == Some(Sidebar::Search) && self.sidebar != sidebar {
                    self.results.previous = self.sidebar;
                }
                self.cancel_note_gesture();
                if sidebar == Some(Sidebar::Notes) {
                    self.reload_note_folders();
                }
                if sidebar != Some(Sidebar::Bookmarks) {
                    self.editing_bookmark = None;
                }
                if sidebar != self.sidebar && !self.image_mode {
                    let width_changes = sidebar.is_some() != self.sidebar.is_some();
                    let in_fit = self
                        .viewer()
                        .is_some_and(|v| !matches!(v.fit, super::layout::Fit::Zoom(_)));
                    self.sidebar_place =
                        if (width_changes && in_fit)
                            || self.sidebar_place == SidebarPlace::AwaitingResize
                        {
                            SidebarPlace::AwaitingResize
                        } else {
                            SidebarPlace::Dirty
                        };
                }
                self.cancel_thumbnail_drag();
                self.clear_thumbnail_hover();
                let restoring = self.sidebar == Some(Sidebar::Search)
                    && sidebar.is_some() && sidebar == self.results.previous;
                self.sidebar = sidebar;
                if sidebar == Some(Sidebar::Search) {
                    return self.follow_results(true);
                }
                if restoring {
                    let (id, y) = if sidebar == Some(Sidebar::Thumbnails) {
                        (self.thumbnails_id.clone(), self.thumbnails_view.0)
                    } else {
                        (self.results.rail.clone(), self.results.rail_y)
                    };
                    return Task::batch([
                        operation::scroll_to(id, scrollable::AbsoluteOffset { x: None, y: Some(y) }),
                        self.thumbnails_for(self.thumbnails_view.0, self.thumbnails_view.1),
                        self.load_notes(),
                    ]);
                }
                self.results.rail_y = 0.;
                self.thumbnails_view = (0.0, self.thumbnails_view.1);
                Task::batch([
                    self.thumbnails_for(0.0, 1000.0),
                    self.follow_thumbnail(),
                    self.load_notes(),
                ])
            }
            Message::ThumbnailsScrolled(viewport) => {
                let offset = viewport.absolute_offset().y;
                self.thumbnails_view = (offset, viewport.bounds().height);
                self.thumb_scroll_target = None;
                if let Some(y) = self.thumb_drag_y {
                    if self.reordering_thumbnails() {
                        self.update_reorder_position(y);
                    } else if self.drop_hover.is_some() {
                        self.drop_hover = self.thumbnail_gap_for(y);
                    }
                }
                self.thumbnails_for(offset, viewport.bounds().height)
            }
            #[cfg(target_os = "macos")]
            Message::PageInputFocused => {
                if self.page_input.is_none()
                    && let State::Ready(viewer) = &self.state
                {
                    self.page_input = Some(viewer.page_label(viewer.current));
                    self.page_input_from = Some((viewer.current, viewer.view));
                }
                operation::focus(self.page_input_id.clone())
                    .chain(operation::select_all(self.page_input_id.clone()))
            }
            Message::PageInputChanged(value) => {
                if self.page_input.is_none()
                    && let State::Ready(viewer) = &self.state
                {
                    self.page_input_from = Some((viewer.current, viewer.view));
                }
                self.page_input = Some(value);
                Task::none()
            }
            Message::PageInputLeft => {
                self.page_input = None;
                self.page_input_from = None;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::FoldFindField => self.search_dropdown(false),
            #[cfg(target_os = "macos")]
            Message::SearchDropdown(open) => {
                let task = self.search_dropdown(open);
                if open {
                    task
                } else {
                    Task::batch([task, self.close_results()])
                }
            }
            #[cfg(target_os = "macos")]
            Message::ClearSearch => Task::batch([
                self.viewer_update(PdfMessage::SearchChanged(String::new())),
                operation::focus(self.search_id.clone()),
            ]),
            #[cfg(target_os = "macos")]
            Message::Tips(open) => self.show_tips(open),
            Message::DismissSearchInput => {
                #[cfg(target_os = "macos")]
                self.search_open.set(false);
                self.search_focused = false;
                self.close_results()
            }
            Message::SearchReturn { previous } => {
                if !self.search_accepts_keys() {
                    return Task::none();
                }
                self.viewer_update(if previous {
                    PdfMessage::PreviousMatch
                } else {
                    PdfMessage::NextMatch
                })
            }
            Message::SearchFocusChanged(focused) => {
                self.search_focused = focused;
                if focused {
                    self.pages_focus = false;
                    if let State::Ready(viewer) = &mut self.state {
                        viewer.clear_page_selection();
                    }
                }
                Task::none()
            }
            Message::PageInputSubmitted => {
                let input = self.page_input.take().unwrap_or_default();
                self.page_input_from = None;
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let go_to = match resolve_page(&input, viewer) {
                    Some(page) => self.viewer_update(PdfMessage::GoTo { page, point: None }),
                    None => Task::none(),
                };
                // Hand the keyboard back to the document only if the page field
                // is still the focused widget, without disturbing Search or other fields.
                let unfocus = unfocus_widget(self.page_input_id.clone());
                Task::batch([go_to, unfocus])
            }
            Message::ModeSelected(ModeChoice(mode)) => {
                self.viewer_update(PdfMessage::SetMode(mode))
            }
            Message::BenchIdleDone => {
                let Some(bench) = &mut self.bench else {
                    return Task::none();
                };
                bench.idle_finished();
                // Any change starts the redraws that drive the run.
                self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy: 1.0 })
            }
            Message::ToggleOutline(path) => {
                if !self.collapsed_outline.remove(&path) {
                    self.collapsed_outline.insert(path);
                }
                self.outline_revision += 1;
                Task::none()
            }
            Message::OutlineLoaded(generation, epoch, outline) => {
                if generation != self.viewer_generation || self.viewer().is_none_or(|v| v.page_map() != epoch) {
                    return Task::none();
                }
                self.collapsed_outline.clear();
                self.outline_loaded = true;
                self.outline_revision += 1;
                if let State::Ready(viewer) = &mut self.state {
                    // Never force the Contents sidebar open on new files (Wish #130);
                    // per-file remembered sidebar state is restored in `ready()`.
                    viewer.search.replace_outline(&outline);
                    viewer.info.outline = outline;
                }
                self.follow_results(false)
            }
            Message::NotesLoadFailed(generation, error) => {
                if generation != self.viewer_generation {
                    return Task::none();
                }
                self.notice = Some(error);
                Task::none()
            }
            Message::ClearBookmarks => {
                self.bookmark_actions_open = false;
                self.clear_bookmarks()
            }
            Message::ClearNotes => {
                self.note_actions_open = false;
                self.clear_notes()
            }
            Message::ConfirmClearNotes(edits, Ok(notes)) => self.confirm_clear_notes(edits, notes),
            Message::ConfirmClearNotes(_, Err(error)) => {
                self.notice = Some(error);
                Task::none()
            }
            Message::NewNoteFolder if self.note_actions_open => {
                self.note_actions_open = false;
                self.handle(Message::NewNoteFolder)
            }
            Message::NewNoteFolder
            | Message::ToggleNoteFolder(_)
            | Message::RenameNoteFolder(_)
            | Message::NoteFolderName(_)
            | Message::SaveNoteFolderName
            | Message::DeleteNoteFolder(_)
            | Message::MoveNote(..)
            | Message::NoteCardPressed(..)
            | Message::NoteCardReleased(..)
            | Message::NoteDragMoved(_)
            | Message::NoteFolderHovered(..)
            | Message::NoteDragReleased => self.note_folder_update(message),
            Message::ToggleBookmark(page) => self.toggle_bookmark(page),
            Message::RenameBookmark(page) => self.edit_bookmark(page),
            Message::BookmarkTitleChanged(title) => {
                if let Some((_, draft)) = &mut self.editing_bookmark {
                    *draft = title;
                }
                Task::none()
            }
            Message::SaveBookmarkTitle => {
                if let Some((page, title)) = self.editing_bookmark.take() {
                    self.pending_bookmark_titles.remove(&page);
                    self.rename_bookmark(page, title.trim(), false);
                }
                Task::none()
            }
            Message::BookmarkTitleLoaded(page, request, title) => {
                if self.pending_bookmark_titles.get(&page) == Some(&request) {
                    self.pending_bookmark_titles.remove(&page);
                    self.rename_bookmark(page, &title, true);
                }
                Task::none()
            }
            Message::Print if !self.print_available() => Task::none(),
            Message::Print => self.print(),
            Message::PrintReady(Ok(file)) => {
                let title = self
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Task::perform(
                    async move {
                        let printed = portal::print(file.to_path_buf(), title).await;
                        // The copy is deleted once printing is done with it.
                        drop(file);
                        printed
                    },
                    Message::PrintFinished,
                )
            }
            Message::PrintReady(Err(error)) => {
                self.notice = Some(error);
                Task::none()
            }
            Message::AutosaveDue(generation) => self.autosave(generation),
            #[cfg(target_os = "macos")]
            Message::PastedOnPage(page, point, edits, result) => {
                if self.rename_in_progress()
                    || !self.viewer().is_some_and(|v| {
                        v.edits_sent() == edits
                            && !v.page_change_pending()
                            && page < v.page_count()
                            && v.edit.text.is_none()
                            && v.edit.field.is_none()
                    })
                {
                    return Task::none();
                }
                match result {
                    Ok(clip @ (crate::paste::Clip::Image(_) | crate::paste::Clip::Text(_))) => self
                        .viewer_update(PdfMessage::Editing(EditMessage::PasteOnPage {
                            page,
                            point,
                            clip: Box::new(clip),
                        })),
                    _ => {
                        self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                        Task::none()
                    }
                }
            }
            Message::ImageStamp(page, edits, result) => {
                // A stamp never pastes text or pages, even if the clipboard
                // changed. Abandon it if the target moved while reading.
                if self.blocks_shortcut_input() || self.page_commands_wait()
                    || !self.viewer().is_some_and(|v| v.current == page && v.edits_sent() == edits && !v.page_change_pending()) {
                    return Task::none();
                }
                if let Ok(crate::paste::Clip::Image(image)) = result {
                    self.pasted(Ok(crate::paste::Clip::Image(image)))
                } else {
                    self.notice = Some("Copy an image first to paste it as a stamp.".into());
                    Task::none()
                }
            }
            Message::Pasted(result) => self.pasted(result),
            Message::AreaDragReady(result) => self.area_drag_ready(result),
            Message::PagesDragReady(pages, result) => {
                self.pages_drag_ready(pages, result, &iced::Theme::Light)
            }
            Message::DroppedImage(image, at) => self.dropped_image(image, at),
            Message::PastedText(Some(text)) if !text.trim().is_empty() => {
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, None)))
            }
            Message::PastedText(_) => {
                self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                Task::none()
            }
            Message::Saved(generation, covered, result) => {
                self.saves_running = self.saves_running.saturating_sub(1);
                match result {
                    Ok(()) => {
                        self.original_kept = true;
                        self.save_failed = false;
                        self.saved_generation = self.saved_generation.max(generation);
                        self.edits_covered_by_save = self.edits_covered_by_save.max(covered);
                        if let Some(handle) = self.document() {
                            self.last_known_stamp = handle.last_stamp();
                        }
                        if let Some((_, notice)) = self
                            .pending_redaction_notice
                            .take_if(|(target, _)| generation >= *target)
                        {
                            self.notice = Some(notice);
                        }
                    }
                    Err(notice) => {
                        // Already worded for the banner (wish 197). A save
                        // asked for before an earlier one failed is turned
                        // away for that failure, so the banner shown keeps
                        // the earlier, more specific reason, such as a file
                        // locked in Finder.
                        self.pending_redaction_notice = None;
                        if !self.save_failed || self.notice.is_none() {
                            self.notice = Some(notice);
                        }
                        self.save_failed = true;
                        // Stays once the passing notice goes: nothing more
                        // is written to the file from here.
                        self.lasting_notice = Some(crate::fl!("pdf-save-stopped"));
                    }
                }
                Task::none()
            }
            Message::SavedNothing(generation, covered) => {
                self.saves_running = self.saves_running.saturating_sub(1);
                if self.save_failed {
                    // The failed write's edits are only in the window.
                    self.pending_redaction_notice = None;
                    self.notice = Some(crate::fl!("pdf-save-unwritten"));
                } else {
                    self.saved_generation = self.saved_generation.max(generation);
                    self.edits_covered_by_save = self.edits_covered_by_save.max(covered);
                    if let Some((_, notice)) = self
                        .pending_redaction_notice
                        .take_if(|(target, _)| generation >= *target)
                    {
                        self.notice = Some(notice);
                    }
                }
                Task::none()
            }
            Message::SidebarResized(drag) => {
                self.sidebar_width.drag(drag);
                if drag != Drag::Ended {
                    return Task::none();
                }
                // Thumbnail heights follow the width, so the list moved.
                let (offset, height) = self.thumbnails_view;
                Task::batch([self.follow_thumbnail(), self.thumbnails_for(offset, height)])
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::DismissNotice => {
                if self.notice.take().is_none() {
                    self.lasting_notice = None;
                }
                self.insert_failed = false;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::Menu(Some(Menu::Pages)) if self.overflow == Some(Bar::Main) => {
                self.close_overflow_tool();
                self.reading.close_panel();
                self.open_menu.close();
                self.menu = Some(Menu::Pages);
                if self.notes_current_at != self.viewer().map(PdfViewer::edits_sent) {
                    self.load_notes()
                } else {
                    Task::none()
                }
            }
            Message::PinPageTools => {
                if self.overflow == Some(Bar::Main) {
                    self.close_overflow_tool();
                    self.reading.close_panel();
                    if self.page_tools_pinned {
                        self.close_page_tools();
                    } else {
                        self.open_menu.close();
                        self.menu = Some(Menu::Pages);
                        self.page_tools_pinned = true;
                        if self.notes_current_at != self.viewer().map(PdfViewer::edits_sent) {
                            return self.load_notes();
                        }
                    }
                }
                Task::none()
            }
            Message::LeavePageTools => {
                if !self.page_tools_pinned {
                    self.close_page_tools();
                }
                Task::none()
            }
            Message::OpenMenu(event) => {
                if !matches!(
                    event,
                    crate::ui::reading::open_menu::OpenMenuEvent::LeaveRoot
                        | crate::ui::reading::open_menu::OpenMenuEvent::LeaveTarget(_)
                ) {
                    self.close_overflow_tool();
                    self.reading.close_panel();
                    self.close_page_tools();
                }
                if let Some(request) = self.open_menu.apply(event) {
                    self.overflow = None;
                    self.close_page_tools();
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
            Message::OpenFileRequest(_) => Task::none(),
            // The app performs these for the whole window.
            Message::WindowAction(_) | Message::WidthMarginsChosen(_) => Task::none(),
            Message::Overflow(bar) => {
                #[cfg(target_os = "macos")]
                self.markup_extras.close();
                self.reading.close_panel();
                self.close_page_tools();
                self.open_menu.close();
                self.overflow = bar;
                self.color_picker = None;
                self.close_overflow_tool();
                #[cfg(target_os = "macos")]
                if bar.is_some() {
                    self.cancel_name_popover_if_not_renaming();
                    return self.search_dropdown(false);
                }
                Task::none()
            }
            Message::Edit(_)
                if self.rename_in_progress()
                    || self.redact_confirm.is_some()
                    || self.redact_confirm_pending.is_some() =>
            {
                Task::none()
            }
            Message::ToggleMarkupBar
            | Message::Menu(_)
            | Message::Edit(_)
            | Message::NotesLoaded(..)
            | Message::ShowAnnotation(..)
            | Message::ToggleNoteExpanded(..)
            | Message::ToggleNoteColorStrip(..)
            | Message::CloseNoteColorStrip
            | Message::SetNoteColor(..)
            | Message::NoteColorReady { .. }
            | Message::OpenNoteCustomColor(..)
            | Message::NoteCustomColorAction(_)
            | Message::DeleteNote(..)
            | Message::FocusNoteBody
            | Message::FocusNoteTitle
            | Message::SubmitNoteTitle
            | Message::EditSidebarNote(..)
            | Message::SidebarNoteReady { .. }
            | Message::SignaturesLoaded(_)
            | Message::PlaceSignature(_)
            | Message::RemoveSignature(_)
            | Message::NewSignature
            | Message::SignatureTab(_)
            | Message::SignatureStroke(_)
            | Message::ClearSignature
            | Message::SignatureText(_)
            | Message::SignaturePenWidth(_)
            | Message::SignatureInk(_)
            | Message::SignatureDescription(_)
            | Message::ChooseSignatureImage
            | Message::SignatureImageChosen(_)
            | Message::SignatureImageMade(_)
            | Message::SaveSignature
            | Message::SignatureSaved(_)
            | Message::CancelSignature => self.markup_update(message),
            Message::PageAction(_) if self.rename_in_progress() => Task::none(),
            Message::PageAction(action) => self.page_action(action),
            Message::PagesCopied(count, result) => {
                self.pages_copied(count, result);
                Task::none()
            }
            Message::InsertChosen(_) if self.rename_in_progress() => Task::none(),
            Message::InsertChosen(Ok(paths)) => self.insert_files(paths),
            Message::InsertChosen(Err(error)) => {
                self.notice = Some(crate::fl!("pdf-file-dialog-failed", error = error));
                Task::none()
            }
            Message::InsertRead(id, _) if self.rename_in_progress() => {
                self.cancel_pending_insert(id);
                self.notice = Some(crate::fl!("pages-insert-cancelled"));
                Task::none()
            }
            Message::InsertRead(id, result) => self.insert_read(id, result),
            Message::ThumbnailPressed(page) => self.thumbnail_pressed(page),
            Message::ThumbnailsMoved(point) => {
                self.thumbnails_moved(point);
                self.pointer_over_sidebar = self.drop_gap(point.y);
                if self.moving_image() {
                    self.drop_hover = self.pointer_over_sidebar;
                }
                Task::none()
            }
            Message::ThumbnailsViewportMoved(point) => self.thumbnails_viewport_moved(point),
            Message::ThumbnailsLeft => {
                self.thumbnail_pointer = None;
                self.thumbnail_viewport_pointer = None;
                self.pointer_over_sidebar = None;
                if self.moving_image() {
                    self.drop_hover = None;
                }
                Task::none()
            }
            Message::ThumbnailsReleased => {
                if self.note_drag.is_some() {
                    self.note_folder_update(Message::NoteDragReleased)
                } else {
                    self.thumbnails_released()
                }
            }
            Message::Export(message)
                if self.rename_in_progress() && !matches!(message, ExportMessage::Done(_)) =>
            {
                Task::none()
            }
            Message::Export(message) => self.export_update(message),
            Message::ConfirmRedactions(true) => self.request_redact_confirm(),
            Message::ConfirmRedactions(false) => {
                self.clear_redact_confirm();
                Task::none()
            }
            Message::RedactCountLoaded(ticket, generation, edits, result) => {
                self.redact_count_loaded(ticket, generation, edits, result)
            }
            Message::ApplyRedactions if self.rename_in_progress() => Task::none(),
            Message::ApplyRedactions => self.apply_redactions(),
            Message::ApplyConfirmedRedactions(_) if self.rename_in_progress() => Task::none(),
            Message::ApplyConfirmedRedactions(ticket) => self.apply_confirmed_redactions(ticket),
            Message::Unsaved(choice) => self.unsaved_choice(choice),
            Message::AnnotationRendered(result, gap, page, id, moving) => {
                self.annotation_rendered(result, gap, page, id, moving)
            }
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::StartScreen
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow
            | Message::ToggleAssistant
            | Message::Side(_) => Task::none(),
            Message::ToggleInspector => self.toggle_inspector(),
            Message::MetadataLoaded(metadata) => {
                if let Some(inspector) = self.inspector.as_mut() {
                    *inspector = Some(metadata);
                }
                Task::none()
            }
            Message::PrintFinished(result) | Message::OpenUriFinished(result) => {
                self.notice = result.err();
                Task::none()
            }
            Message::DragDocumentTitle => {
                if !self.image_mode && self.path.exists() {
                    #[cfg(target_os = "macos")]
                    let blocked = self.rename_in_progress() || self.name_popover.is_some();
                    #[cfg(not(target_os = "macos"))]
                    let blocked = false;
                    if !blocked {
                        #[cfg(target_os = "macos")]
                        let matches_disk = self.disk_identity_matches();
                        #[cfg(not(target_os = "macos"))]
                        let matches_disk = true;
                        if self.has_pending_edits_for_live_reload()
                            || self.saves_running > 0
                            || self.exported_unwritten
                            || !matches_disk
                        {
                            self.notice = Some(
                                "Finish saving edits before dragging this file.".into(),
                            );
                        } else {
                            let _ =
                                self.start_drag(crate::drag::file_data(&self.path), None, false);
                        }
                    }
                }
                Task::none()
            }
            Message::FileChangedOnDisk => self.handle_file_changed_on_disk(),
            Message::LiveReloadOpened(generation, result) => {
                self.finish_live_reload(generation, result)
            }
            Message::LinkScrolling => {
                if self.split_view_active() {
                    self.reading.linked.enabled ^= true;
                }
                Task::none()
            }
            Message::ToggleSplitView => self.toggle_split_view(),
            Message::ToggleSplitOrientation(orientation) => {
                if self.split_view_active() && self.split_orientation == orientation {
                    self.toggle_split_view()
                } else {
                    self.open_split_view(orientation)
                }
            }
            Message::SetSplitOrientation(orientation) => {
                if self.split_viewer.is_some() {
                    self.open_split_view(orientation)
                } else {
                    self.split_orientation = orientation;
                    Task::none()
                }
            }
            Message::SplitViewer(message) => self.split_viewer_update(message),
            Message::SplitResized(drag) => {
                match drag {
                    Drag::Started => {
                        self.split_drag_start = Some(self.split_ratio);
                    }
                    Drag::Moved(delta) => {
                        let start = self.split_drag_start.unwrap_or(self.split_ratio);
                        let total = match self.split_orientation {
                            prev_store::settings::SplitOrientation::Vertical => {
                                (self.canvas_bounds.get().width
                                    + self.split_canvas_bounds.get().width)
                                    .max(400.0)
                            }
                            prev_store::settings::SplitOrientation::Horizontal => {
                                (self.canvas_bounds.get().height
                                    + self.split_canvas_bounds.get().height)
                                    .max(300.0)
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
            Message::ThumbDragScrollTick => self.tick_thumb_drag_scroll(),
        }
    }

    fn ready(&mut self, info: DocumentInfo) -> Task<Message> {
        self.ready_in_tab(info, None)
    }

    fn ready_in_tab(&mut self, info: DocumentInfo, owner: Option<&PdfViewer>) -> Task<Message> {
        let handle = match &self.state {
            State::Opening(handle) | State::Locked { handle, .. } => handle.clone(),
            _ => return Task::none(),
        };
        self.last_known_stamp = handle.last_stamp();
        if info.page_sizes.is_empty() {
            self.state = State::Failed(crate::fl!("pdf-no-pages"));
            return Task::none();
        }
        self.pending_bookmark_titles.clear();
        self.editing_bookmark = None;
        if let Some(store) = bookmarks::default_path() {
            self.bookmarks = BookmarkStore::load_from(&store).get(&self.path).to_vec();
        }
        if let Some(store) = prev_store::versions::VersionStore::default_location()
            && let Err(error) = self.load_version_cleanup(&store, &self.path.clone())
        {
            self.notice = Some(crate::fl!(
                "pages-forget-versions-failed",
                error = error.to_string()
            ));
        }
        self.viewer_generation += 1;
        let viewer_generation = self.viewer_generation;
        self.outline_loaded = false;
        self.notes_current_at = None;
        self.notes.clear();
        self.clear_redact_confirm();
        let outline = handle.outline();
        let mut viewer = PdfViewer::new(handle, info, render_pool());
        if let Some(owner) = owner {
            viewer.share_document(owner);
        }
        let page_map = viewer.page_map();
        let restored_sidebar = self
            .restore_place
            .as_ref()
            .and_then(|place| saved_to_sidebar(place.sidebar));
        viewer.place_to_restore = self.restore_place.take();
        if !self.image_mode && self.sidebar.is_none() {
            self.sidebar = restored_sidebar;
            if self.sidebar == Some(Sidebar::Notes) {
                self.reload_note_folders();
            }
        }
        viewer.placement = Placement::reading(self.width_margins);
        viewer.edit.image_mode = self.image_mode;
        viewer.edit.set_tools(self.markup_tools);
        viewer.live_text_enabled = self.live_text_enabled;
        viewer.set_tab_active(self.tab_active);
        viewer.set_locks(self.reading.locks);
        self.state = State::Ready(Box::new(viewer));
        let outline = Task::perform(outline, move |result| {
            Message::OutlineLoaded(viewer_generation, page_map, flatten(result).unwrap_or_default())
        });
        let scale = self.device_scale;
        let bench = match &mut self.bench {
            Some(bench) => {
                bench.start_idle();
                Task::perform(async { std::thread::sleep(bench::IDLE) }, |()| {
                    Message::BenchIdleDone
                })
            }
            None => Task::none(),
        };
        let image = if self.image_mode {
            if let State::Ready(viewer) = &mut self.state {
                viewer.placement = Placement::Centered;
            }
            let task = Task::batch([
                self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            ]);
            if let State::Ready(viewer) = &mut self.state {
                viewer.pending_view = self.start_view.take();
            }
            task
        } else {
            Task::none()
        };
        let load_notes = if self.sidebar == Some(Sidebar::Notes) {
            self.load_notes()
        } else {
            Task::none()
        };
        Task::batch([
            self.viewer_update(PdfMessage::DeviceScale(scale)),
            self.thumbnails_for(0.0, 1000.0),
            load_notes,
            outline,
            bench,
            image,
        ])
    }

    fn thumbnails_for(&mut self, offset: f32, height: f32) -> Task<Message> {
        if self.sidebar != Some(Sidebar::Thumbnails) {
            return Task::none();
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        let width = (self.sidebar_width.value - THUMBNAIL_INSET).max(1.0);
        let sizes = &viewer.info.page_sizes;
        let mut y = 0.0;
        let mut pages = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            let item_height = thumbnail_height(size, width) + THUMBNAIL_SPACING;
            if y + item_height >= offset - 200.0 && y <= offset + height + 200.0 {
                pages.push(index);
            }
            y += item_height;
            if y > offset + height + 200.0 {
                break;
            }
        }
        viewer.request_thumbnails(pages).map(Message::Viewer)
    }

    /// Handles a shortcut meant for this window. Returns `None` for actions
    /// that it does not handle.
    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if action == Action::Escape && (self.cancel_thumbnail_drag() || self.cancel_note_gesture())
        {
            return Some(Task::none());
        }
        if self.editing_bookmark.is_some() {
            match action {
                Action::Escape => {
                    self.cancel_bookmark_rename();
                    return Some(Task::none());
                }
                Action::HideSidebar
                | Action::Thumbnails
                | Action::Contents
                | Action::NotesSidebar
                | Action::BookmarksSidebar
                | Action::Open
                | Action::CloseWindow
                | Action::Quit
                | Action::Settings => {}
                _ => return Some(Task::none()),
            }
        }
        #[cfg(target_os = "macos")]
        {
            if self.tips {
                match action {
                    Action::FirstPage => return self.tips_key(&Key::Named(Named::Home)),
                    Action::LastPage => return self.tips_key(&Key::Named(Named::End)),
                    Action::Open
                    | Action::CloseWindow
                    | Action::Quit
                    | Action::Settings
                    | Action::ToggleFullscreen
                    | Action::Escape => {}
                    _ => return Some(Task::none()),
                }
            }
            if self.customizing.is_some() {
                if action == Action::Escape {
                    if self.markup_customizing.take().is_none()
                        && let Some(state) = &mut self.customizing
                        && state.escape()
                    {
                        self.customizing = None;
                    }
                    return Some(Task::none());
                }
                if let Some(binding) = crate::shortcuts::binding(action)
                    && !binding.command()
                    && !binding.shift()
                    && !binding.alt()
                    && let Some(named) = binding.named()
                    && let Some(task) = self.customize_key(&Key::Named(named), Modifiers::empty())
                {
                    return Some(task);
                }
                return match action {
                    Action::Open
                    | Action::CloseWindow
                    | Action::Quit
                    | Action::Settings
                    | Action::ToggleFullscreen => None,
                    _ => Some(Task::none()),
                };
            }
        }
        if self.redact_confirm.is_some() || self.redact_confirm_pending.is_some() {
            return match action {
                Action::Escape => {
                    self.clear_redact_confirm();
                    Some(Task::none())
                }
                Action::Open
                | Action::CloseWindow
                | Action::Quit
                | Action::Settings
                | Action::ToggleFullscreen => None,
                _ => Some(Task::none()),
            };
        }
        if matches!(action, Action::Pointer(_) | Action::Tool(_)) {
            return self.tool_shortcut(action);
        }
        // Marking up an image, the image window handles everything but
        // editing the markup.
        if self.image_mode
            && !matches!(
                action,
                Action::Undo
                    | Action::Redo
                    | Action::Paste
                    | Action::Escape
                    | Action::ShowMarkup
                    | Action::ZoomIn
                    | Action::ZoomOut
                    | Action::ActualSize
                    | Action::ZoomToFit
                    | Action::FitWidth
            )
        {
            return None;
        }
        #[cfg(target_os = "macos")]
        let search_dropdown_shown = self.search_dropdown_shown();
        #[cfg(target_os = "macos")]
        let can_customize = self.can_customize_toolbar();
        let pill_visible = self.selection_pill_visible();
        let thumbnail_focus = self.thumbnail_focus();
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let task = match action {
            Action::Copy if thumbnail_focus => self.page_action(PageAction::Copy),
            Action::Paste => self.paste(),
            Action::Page(action) => self.page_action(action),
            Action::InsertPagesFromFile => self.page_action(PageAction::InsertFile),
            Action::InsertBlankPage => self.page_action(PageAction::InsertBlank),
            Action::SelectAll if thumbnail_focus => self.page_action(PageAction::SelectAll),
            Action::RotateLeft => self.page_action(PageAction::RotateLeft),
            Action::RotateRight => self.page_action(PageAction::RotateRight),
            Action::Crop => self.page_action(PageAction::Crop),
            Action::RecognizeText => {
                let page = viewer.current;
                self.viewer_update(PdfMessage::RecognizePageText(page))
            }
            Action::Save => self.save_everything(),
            #[cfg(target_os = "macos")]
            Action::Rename => self.update(Message::ToggleNamePopover),
            #[cfg(target_os = "macos")]
            Action::RevealInFinder => self.update(Message::RevealInFinder),
            #[cfg(target_os = "macos")]
            Action::CustomizeToolbar if can_customize => {
                self.update(Message::Customize(Customize::Open))
            }
            #[cfg(target_os = "macos")]
            Action::Tips if !self.image_mode => self.update(Message::Tips(true)),
            Action::Export => self.page_action(PageAction::Export),
            Action::Inspector => self.toggle_inspector(),
            Action::Escape if self.canvas_drop_hover.is_some() || self.drop_hover.is_some() => {
                self.drag_over(None);
                Task::none()
            }
            Action::Escape if pill_visible => {
                self.pill_dismissed = true;
                Task::none()
            }
            Action::Escape if self.export_dialog.is_some() => {
                self.export_dialog = None;
                Task::none()
            }
            Action::Escape if self.unsaved_prompt => {
                self.unsaved_prompt = false;
                Task::none()
            }
            Action::Escape if self.redact_confirm.is_some() => {
                self.clear_redact_confirm();
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Action::Escape if self.name_popover.is_some() => self.update(Message::CloseNamePopover),
            Action::Copy => match viewer.copy_area() {
                Some(task) => task.map(Message::Viewer),
                None => viewer.copy_selection().map(Message::Viewer),
            },
            Action::SelectAll => {
                viewer.select_all();
                Task::none()
            }
            // The search so far chosen, so typing replaces it.
            Action::Find => {
                #[cfg(target_os = "macos")]
                if self.search_compact.get() || self.rename_in_progress() {
                    return Some(self.search_dropdown(true));
                }
                self.focus_search()
            }
            Action::ShowAllResults if self.slideshow.is_none() => self.show_results(),
            Action::FindNext => self.viewer_update(PdfMessage::NextMatch),
            Action::FindPrevious => self.viewer_update(PdfMessage::PreviousMatch),
            Action::ZoomIn => self.viewer_update(PdfMessage::Zoom(Zoom::In)),
            Action::ZoomOut => self.viewer_update(PdfMessage::Zoom(Zoom::Out)),
            Action::ActualSize => self.viewer_update(PdfMessage::Zoom(Zoom::ActualSize)),
            Action::ZoomToFit => self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
            Action::FitWidth => self.viewer_update(PdfMessage::Zoom(Zoom::FitWidth)),
            Action::HideSidebar => self.update(Message::ShowSidebar(None)),
            Action::Thumbnails => self.update(Message::ShowSidebar(Some(Sidebar::Thumbnails))),
            Action::Contents => self.update(Message::ShowSidebar(Some(Sidebar::Contents))),
            Action::BookmarksSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Bookmarks))),
            Action::NotesSidebar => self.update(Message::ShowSidebar(Some(Sidebar::Notes))),
            Action::ShowMarkup => self.update(Message::ToggleMarkupBar),
            // The editor owns history while its grade or form value is still a draft.
            Action::Undo | Action::Redo
                if viewer.edit.text.is_some() || viewer.edit.field.is_some() =>
            {
                Task::none()
            }
            Action::Undo if viewer.edit.history.can_undo() => {
                self.update(Message::Edit(EditMessage::Undo))
            }
            Action::Redo if viewer.edit.history.can_redo() => {
                self.update(Message::Edit(EditMessage::Redo))
            }
            Action::ToggleBookmark => {
                let page = viewer.current;
                self.update(Message::ToggleBookmark(page))
            }
            Action::GoToPage => {
                self.search_focused = false;
                self.page_input = Some(String::new());
                self.page_input_from = Some((viewer.current, viewer.view));
                Task::batch([
                    operation::focus(self.page_input_id.clone()),
                    operation::select_all(self.page_input_id.clone()),
                ])
            }
            Action::NextPage => self.viewer_update(PdfMessage::NextPage),
            Action::PreviousPage => self.viewer_update(PdfMessage::PreviousPage),
            Action::Back => self.viewer_update(PdfMessage::Back),
            Action::Forward => self.viewer_update(PdfMessage::Forward),
            Action::FirstPage => self.viewer_update(PdfMessage::GoTo {
                page: 0,
                point: None,
            }),
            Action::LastPage => {
                let last = viewer.page_count() - 1;
                self.viewer_update(PdfMessage::GoTo {
                    page: last,
                    point: None,
                })
            }
            Action::Print => self.update(Message::Print),
            Action::Slideshow => self.toggle_slideshow(),
            Action::Paper(mode) if !self.image_mode => self.set_paper(mode),
            Action::Layout(layout) if !self.image_mode => {
                use crate::ui::reading::controls::Layout;
                match layout {
                    Layout::OnePage => {
                        self.update(Message::ModeSelected(ModeChoice(ViewMode::Continuous)))
                    }
                    Layout::TwoPages => {
                        self.update(Message::ModeSelected(ModeChoice(ViewMode::TwoPages)))
                    }
                    Layout::Margins(choice) => Task::done(Message::WidthMarginsChosen(choice)),
                }
            }
            Action::LinkScrolling if self.split_viewer.is_some() => {
                self.update(Message::LinkScrolling)
            }
            Action::ToggleSplitView if !self.image_mode => self.update(Message::ToggleSplitView),
            Action::LaserPointer if !self.image_mode => {
                self.update(Message::Laser(laser::Event::Toggle))
            }
            Action::Escape if self.reading.split_options => {
                self.reading.split_options = false;
                Task::none()
            }
            Action::Escape if self.laser.options_open => {
                self.update(Message::Laser(laser::Event::CloseOptions))
            }
            Action::Escape if self.slideshow.is_some() => self.toggle_slideshow(),
            Action::Escape if self.signature_dialog.is_some() => {
                self.update(Message::CancelSignature)
            }
            Action::Escape if self.overflow.is_some() => self.update(Message::Overflow(None)),
            Action::Escape if viewer.edit.note_colors_open => {
                self.update(Message::Edit(EditMessage::ToggleNoteColors))
            }
            Action::Escape if self.menu.is_some() => self.update(Message::Menu(None)),
            #[cfg(target_os = "macos")]
            Action::Escape if self.tips => self.show_tips(false),
            #[cfg(target_os = "macos")]
            Action::Escape if search_dropdown_shown => self.update(Message::SearchDropdown(false)),
            Action::Escape if self.sidebar == Some(Sidebar::Search) => {
                self.search_focused = false;
                Task::batch([self.close_results(), unfocus_widget(self.search_id.clone())])
            }
            Action::Escape if self.laser.active => {
                self.update(Message::Laser(laser::Event::SetActive(false)))
            }
            Action::Escape
                if viewer.edit.text.is_some()
                    || viewer.edit.field.is_some()
                    || viewer.edit.choice.is_some()
                    || viewer.edit.selected.is_some()
                    || viewer.edit.tool != super::markup::Tool::Select =>
            {
                // With a note card open, Escape finishes only that card and
                // Add Note stays on; the next Escape turns it off.
                if viewer.edit.tool == super::markup::Tool::Note && self.editing_note() {
                    return Some(self.update(Message::Edit(EditMessage::CommitText)));
                }
                #[cfg(target_os = "macos")]
                let return_ptr = self.note_return_pointer.take();
                let task = self.update(Message::Edit(EditMessage::Deselect));
                #[cfg(target_os = "macos")]
                if let Some(prev) = return_ptr
                    && let Some(viewer) = self.viewer()
                {
                    viewer.reading_pointer.set(prev);
                }
                task
            }
            Action::Escape => {
                #[cfg(target_os = "macos")]
                if viewer.hand_active() {
                    viewer.release_hand();
                    return Some(Task::none());
                }
                if self.search_focused {
                    self.search_focused = false;
                    return Some(Task::none());
                }
                viewer.selection.take()?;
                Task::none()
            }
            _ => return None,
        };
        Some(task)
    }

    fn search_accepts_keys(&self) -> bool {
        let available = self.menu.is_none()
            && self.overflow.is_none()
            && self.page_input.is_none()
            && self.editing_bookmark.is_none()
            && self.editing_note_folder.is_none()
            && !self.is_typing_pdf_edit()
            && self.signature_dialog.is_none()
            && self.export_dialog.is_none()
            && self.redact_confirm.is_none()
            && !self.unsaved_prompt
            && self.slideshow.is_none()
            && self.viewer().is_some_and(|viewer| {
                viewer.edit.field.is_none()
                    && viewer.edit.choice.is_none()
                    && !viewer.edit.note_colors_open
            });
        #[cfg(target_os = "macos")]
        let available = available
            && self.name_popover.is_none()
            && self.customizing.is_none()
            && self.markup_customizing.is_none()
            && !self.tips;
        available
    }

    fn search_keys(&self) -> ui::text_field::SearchKeys<Message> {
        ui::text_field::SearchKeys {
            next: Message::SearchReturn { previous: false },
            previous: Message::SearchReturn { previous: true },
            dismiss: Some(Message::DismissSearchInput),
            enabled: self.search_accepts_keys(),
        }
    }

    fn focus_search(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        self.search_focused = true;
        self.pages_focus = false;
        viewer.clear_page_selection();
        Task::batch([
            operation::focus(self.search_id.clone()),
            operation::select_all(self.search_id.clone()),
        ])
    }

    /// Whether the narrow bar's Search drop-down shows, so the tab row
    /// holds back its hover labels, which would cover it (verdict note on
    /// 8c15d49a).
    pub fn search_drop_down_open(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.search_dropdown_shown()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    #[cfg(target_os = "macos")]
    fn search_dropdown_shown(&self) -> bool {
        self.search_compact.get() && (self.search_open.get() || self.search_focused)
    }

    #[cfg(target_os = "macos")]
    fn search_dropdown(&mut self, open: bool) -> Task<Message> {
        if open {
            if self.rename_in_progress() || self.customizing.is_some() || self.tips {
                return Task::none();
            }
            self.close_overflow();
            self.menu = None;
            self.name_popover = None;
            self.search_open.set(true);
            self.focus_search()
        } else {
            self.search_open.set(false);
            if std::mem::take(&mut self.search_focused) {
                unfocus_widget(self.search_id.clone())
            } else {
                Task::none()
            }
        }
    }

    fn thumbnail_focus(&self) -> bool {
        self.pages_focus && self.sidebar == Some(Sidebar::Thumbnails)
    }

    /// Pastes what the clipboard holds, whatever tool is chosen: an image
    /// or text onto the current page, or pages copied in prev after the
    /// selected page. Pages go first once their thumbnails were clicked.
    fn paste(&mut self) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        if self.thumbnail_focus() && !self.image_mode && pages_ui::has_copied_pages() {
            return self.page_action(PageAction::Paste);
        }
        self.read_markup_clipboard().map(Message::Pasted)
    }

    fn read_markup_clipboard(&mut self) -> Task<Result<crate::paste::Clip, String>> {
        // Keep the paste destination in view while the clipboard is read.
        if let Some(viewer) = self.viewer_mut() {
            viewer.search.cancel_pending_jump();
        }
        Task::perform(spawn(crate::paste::read), |result| {
            result.unwrap_or_else(|_| Err(crate::fl!("pdf-pasting-stopped")))
        })
    }

    fn pasted(&mut self, result: Result<crate::paste::Clip, String>) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        use crate::paste::Clip;
        match result {
            Ok(Clip::Image(image)) => self.viewer_update(PdfMessage::Editing(
                EditMessage::PasteImage(Arc::new(image), None),
            )),
            Ok(Clip::Text(text)) => {
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, None)))
            }
            Ok(Clip::Pages | Clip::Nothing) if !self.image_mode && pages_ui::has_copied_pages() => {
                self.page_action(PageAction::Paste)
            }
            Ok(_) => {
                self.notice = Some(crate::fl!("pdf-nothing-to-paste"));
                Task::none()
            }
            // Without wl-clipboard, text still comes through iced.
            Err(_) => iced::clipboard::read().map(Message::PastedText),
        }
    }

    fn toggle_slideshow(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        match self.slideshow.take() {
            Some((mode, fit)) => {
                viewer.placement = if self.image_mode {
                    Placement::Centered
                } else {
                    Placement::reading(self.width_margins)
                };
                self.effects.push(Effect::LeaveFullscreen);
                let zoom = match fit {
                    Fit::Width => Zoom::FitWidth,
                    Fit::Page => Zoom::FitPage,
                    Fit::Zoom(zoom) => Zoom::By {
                        factor: zoom / viewer.layout.zoom,
                        anchor: (0.0, 0.0),
                    },
                };
                Task::batch([
                    self.viewer_update(PdfMessage::SetMode(mode)),
                    self.viewer_update(PdfMessage::Zoom(zoom)),
                ])
            }
            None => {
                viewer.placement = Placement::Centered;
                #[cfg(target_os = "macos")]
                viewer
                    .reading_pointer
                    .set(super::viewer::ReadingPointer::Hidden);
                self.slideshow = Some((viewer.mode, viewer.fit));
                self.effects.push(Effect::EnterFullscreen);
                Task::batch([
                    self.viewer_update(PdfMessage::SetMode(ViewMode::SinglePage)),
                    self.viewer_update(PdfMessage::Zoom(Zoom::FitPage)),
                ])
            }
        }
    }

    /// Navigation and deletion keys.
    #[cfg(target_os = "macos")]
    pub fn customize_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if self.markup_customizing.is_some() {
            // The editor owns text, arrows, delete, Tab and Return.
            return None;
        }
        let state = self.customizing.as_ref()?;
        if matches!(key.as_ref(), Key::Named(Named::Enter)) && !self.is_typing() {
            return Some(self.customize(Customize::Done));
        }
        if modifiers.shift() && key.as_ref() == Key::Named(Named::Tab) {
            return Some(self.customize(Customize::BackTab));
        }
        state
            .takes_key(key)
            .then(|| self.customize(Customize::Key(key.clone())))
    }

    /// Turns Add Note on without opening the Markup bar. It stays on, one
    /// note per page click, until it is turned off.
    fn activate_reading_note(&mut self) -> Task<Message> {
        self.laser.deactivate();
        self.close_tool_palette();
        self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(
            super::markup::Tool::Note,
        )))
    }

    /// Turns Add Note off if it is on, as when the window moves to another
    /// document or the Laser takes over.
    pub fn end_note_tool(&mut self) -> Task<Message> {
        if self
            .viewer()
            .is_some_and(|v| v.edit.tool == super::markup::Tool::Note)
        {
            self.stop_reading_note()
        } else {
            Task::none()
        }
    }

    /// Leaves Add Note and restores the previous reading pointer.
    fn stop_reading_note(&mut self) -> Task<Message> {
        self.close_tool_palette();
        #[cfg(target_os = "macos")]
        let return_ptr = self.note_return_pointer.take();
        let task = self.viewer_update(PdfMessage::Editing(EditMessage::SetTool(
            super::markup::Tool::Select,
        )));
        #[cfg(target_os = "macos")]
        if let Some(prev) = return_ptr
            && let Some(viewer) = self.viewer()
        {
            viewer.reading_pointer.set(prev);
        }
        task
    }

    fn ensure_markup_bar_open(&mut self) -> Task<Message> {
        if self.markup_bar {
            return Task::none();
        }
        self.update(Message::ToggleMarkupBar)
    }

    /// The app checks this before dispatching any printable key, even if
    /// it was rebound to a window command such as New Tab.
    pub fn blocks_shortcut_input(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.is_customizing() || self.tips || self.name_popover.is_some() || self.search_dropdown_shown() {
            return true;
        }
        self.is_typing() || self.search_focused || self.page_input.is_some()
            || self.editing_note_folder.is_some() || self.signature_dialog.is_some()
            || self.export_dialog.is_some() || self.redact_confirm.is_some() || self.unsaved_prompt
            || self.color_picker.is_some() || self.note_custom_picker.is_some()
            || self.menu.is_some() || self.overflow.is_some() || self.laser.options_open || self.reading.split_options
            || self.viewer().is_none_or(|v| v.edit.choice.is_some() || v.edit.note_colors_open)
    }

    fn tool_shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        use crate::shortcuts::ToolKey;
        use prev_store::settings::EraserMode;
        use super::markup::Tool;
        use super::viewer::editing::ToolSetting;
        use prev_pdf::annotation::TextMarkup;
        if self.blocks_shortcut_input() || self.slideshow.is_some() {
            return Some(Task::none());
        }
        match action {
            Action::Pointer(false) => {
                self.laser.deactivate();
                #[cfg(target_os = "macos")]
                if let Some(viewer) = self.viewer() {
                    viewer.release_hand();
                }
                Some(self.update(Message::Edit(EditMessage::SetTool(Tool::Select))))
            }
            Action::Pointer(true) if !self.image_mode => {
                self.laser.deactivate();
                let select_task = if self
                    .viewer()
                    .is_some_and(|v| v.edit.tool != Tool::Select)
                {
                    self.update(Message::Edit(EditMessage::SetTool(Tool::Select)))
                } else {
                    self.menu = None;
                    Task::none()
                };
                #[cfg(target_os = "macos")]
                if let Some(viewer) = self.viewer() {
                    viewer
                        .reading_pointer
                        .set(super::viewer::ReadingPointer::KeyHand);
                }
                Some(select_task)
            }
            Action::Tool(ToolKey::Note) if !self.image_mode => {
                if self.markup_bar {
                    Some(self.update(Message::Edit(EditMessage::SetTool(Tool::Note))))
                } else {
                    Some(self.activate_reading_note())
                }
            }
            Action::Tool(tool) if !self.image_mode || tool.photo() => {
                self.laser.deactivate();
                let open = self.ensure_markup_bar_open();
                let message = match tool {
                    ToolKey::Eraser | ToolKey::StrokeEraser => {
                        let mode = if tool == ToolKey::Eraser { EraserMode::Circle } else { EraserMode::Object };
                        Message::Edit(EditMessage::ToolSetting(ToolSetting::EraserMode(mode), true))
                    }
                    ToolKey::Signature => Message::Menu(Some(Menu::Signatures)),
                    ToolKey::Stamp => {
                        let viewer = self.viewer()?;
                        let (page, edits) = (viewer.current, viewer.edits_sent());
                        let stamp = self.read_markup_clipboard().map(move |result| Message::ImageStamp(page, edits, result));
                        return Some(Task::batch([open, stamp]));
                    }
                    _ => Message::Edit(EditMessage::SetTool(match tool {
                        ToolKey::Pen => Tool::Draw,
                        ToolKey::Highlight => Tool::Highlight(TextMarkup::Highlight),
                        ToolKey::Underline => Tool::Highlight(TextMarkup::Underline),
                        ToolKey::Strike => Tool::Highlight(TextMarkup::StrikeOut),
                        ToolKey::Squiggly => Tool::Highlight(TextMarkup::Squiggly),
                        ToolKey::Text => Tool::TextBox,
                        ToolKey::Shape => Tool::Shape(self.last_shape),
                        ToolKey::Draw(shape) => Tool::Shape(shape),
                        ToolKey::Redact => Tool::Redact,
                        ToolKey::Area => Tool::Area,
                        _ => unreachable!(),
                    })),
                };
                Some(Task::batch([open, self.update(message)]))
            }
            _ => None,
        }
    }

    pub fn key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if self.editing_note()
            && key.as_ref() == Key::Named(Named::Enter)
            && modifiers == Modifiers::LOGO
        {
            return Some(self.update(Message::Edit(EditMessage::CommitText)));
        }
        if self.editing_bookmark.is_some() {
            return Some(Task::none());
        }
        #[cfg(target_os = "macos")]
        if self.tips {
            return self.tips_key(key);
        }
        #[cfg(target_os = "macos")]
        if let Some(task) = self.customize_key(key, modifiers) {
            return Some(task);
        }
        #[cfg(target_os = "macos")]
        if self.is_customizing() {
            return Some(Task::none());
        }
        let (
            has_selected,
            no_text,
            is_circle_eraser,
            eraser_size,
            view_mode,
            view_height,
        ) = {
            let State::Ready(viewer) = &self.state else {
                return None;
            };
            (
                viewer.edit.selected.is_some(),
                viewer.edit.text.is_none(),
                viewer.edit.tool == super::markup::Tool::Eraser
                    && viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Circle,
                viewer.edit.tools.eraser_size,
                viewer.mode,
                viewer.view.height,
            )
        };
        #[cfg(target_os = "macos")]
        if self.name_popover.is_some() {
            return Some(Task::none());
        }
        let deletes = matches!(key.as_ref(), Key::Named(Named::Delete | Named::Backspace));
        let page_command = if cfg!(target_os = "macos") {
            modifiers.logo() && !modifiers.control()
        } else {
            modifiers.control() && !modifiers.logo()
        };
        if deletes
            && page_command
            && !modifiers.alt()
            && !modifiers.shift()
            && self.pages_focus
            && self.sidebar == Some(Sidebar::Thumbnails)
        {
            return Some(self.page_action(PageAction::Delete));
        }
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if deletes && !modifiers.shift() && has_selected && no_text {
            return Some(self.update(Message::Edit(EditMessage::Delete)));
        }
        if !modifiers.shift() && !self.blocks_shortcut_input() && is_circle_eraser {
            match key.as_ref() {
                Key::Character("[") => {
                    let next = match eraser_size {
                        prev_store::settings::CircleSize::Large => {
                            prev_store::settings::CircleSize::Medium
                        }
                        _ => prev_store::settings::CircleSize::Small,
                    };
                    return Some(self.update(Message::Edit(EditMessage::ToolSetting(
                        super::viewer::editing::ToolSetting::EraserSize(next),
                        false,
                    ))));
                }
                Key::Character("]") => {
                    let next = match eraser_size {
                        prev_store::settings::CircleSize::Small => {
                            prev_store::settings::CircleSize::Medium
                        }
                        _ => prev_store::settings::CircleSize::Large,
                    };
                    return Some(self.update(Message::Edit(EditMessage::ToolSetting(
                        super::viewer::editing::ToolSetting::EraserSize(next),
                        false,
                    ))));
                }
                _ => {}
            }
        }
        if self.image_mode {
            return None;
        }
        let paged = self.slideshow.is_some() || view_mode != ViewMode::Continuous;
        let page_height = view_height * 0.9;
        let message = match key.as_ref() {
            Key::Named(Named::ArrowDown) if paged && self.slideshow.is_some() => {
                PdfMessage::NextPage
            }
            Key::Named(Named::ArrowUp) if paged && self.slideshow.is_some() => {
                PdfMessage::PreviousPage
            }
            Key::Named(Named::ArrowRight) if paged => PdfMessage::NextPage,
            Key::Named(Named::ArrowLeft) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::PageDown) if paged => PdfMessage::NextPage,
            Key::Named(Named::PageUp) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::Space) if paged && !modifiers.shift() => PdfMessage::NextPage,
            Key::Named(Named::Space) if paged => PdfMessage::PreviousPage,
            Key::Named(Named::ArrowDown) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: LINE_SCROLL,
            },
            Key::Named(Named::ArrowUp) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -LINE_SCROLL,
            },
            Key::Named(Named::ArrowRight) => PdfMessage::ScrollBy {
                dx: LINE_SCROLL,
                dy: 0.0,
            },
            Key::Named(Named::ArrowLeft) => PdfMessage::ScrollBy {
                dx: -LINE_SCROLL,
                dy: 0.0,
            },
            Key::Named(Named::PageDown) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: page_height,
            },
            Key::Named(Named::PageUp) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -page_height,
            },
            Key::Named(Named::Space) if modifiers.shift() => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: -page_height,
            },
            Key::Named(Named::Space) => PdfMessage::ScrollBy {
                dx: 0.0,
                dy: page_height,
            },
            _ => return None,
        };
        Some(self.viewer_update(message))
    }

    /// The height of the reading bar at the window's top, in points.
    /// Whether the last bar drawn was the wide full-screen arrangement, with
    /// its own tools, rather than the ordinary bar.
    pub fn wide_full_screen_bar(&self) -> bool {
        self.expanded_bar_shown.get()
    }

    pub fn top_bar_height(&self) -> f32 {
        self.reading_bar_height()
    }

    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.inspector.is_some()
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.view_with(None, None)
    }

    /// The window, with `side` in the place of a panel on the right: the
    /// window's whole height, beside the bars, as the inspector is.
    pub fn view_with<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        self.view_with_comparison(side, strip, None, None)
    }

    pub fn view_with_comparison<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        #[cfg(target_os = "macos")] comparison: Option<Comparison<'a>>,
        #[cfg(not(target_os = "macos"))] comparison: Option<()>,
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let overlay_open = self.reading.split_options || self.laser.options_open
            || self.menu.is_some()
            || self.overflow.is_some()
            || self.name_popover.is_some()
            || self.signature_dialog.is_some()
            || self.customizing.is_some()
            || self.markup_customizing.is_some()
            || self.note_color_strip.is_some();
        component::with_tooltips_suppressed(overlay_open, || self.view_with_inner(side, strip, comparison, companion))
    }

    fn view_with_inner<'a>(
        &'a self,
        mut side: Option<Element<'a, Message>>,
        mut strip: Option<Element<'a, Message>>,
        #[cfg(target_os = "macos")] comparison: Option<Comparison<'a>>,
        #[cfg(not(target_os = "macos"))] _comparison: Option<()>,
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        self.tab_row.set(strip.is_some());
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let body: Element<'_, Message> = match &self.state {
            State::Opening(_) => {
                component::empty_state(Icon::Draft, crate::fl!("pdf-opening"), name)
            }
            State::Failed(error) => {
                component::empty_state(Icon::Error, crate::fl!("pdf-open-failed"), error.as_str())
            }
            State::Locked {
                password, wrong, ..
            } => self.password_view(name, password, *wrong),
            State::Ready(viewer) if self.slideshow.is_some() => iced::widget::stack![
                self.canvas(viewer, Some(Color::BLACK)),
                self.laser_overlay(),
            ]
            .width(Fill)
            .height(Fill)
            .into(),
            State::Ready(viewer) => {
                // Hidden parts leave an empty slot, so the canvas keeps its
                // place in the widget tree, and with it the scroll position.
                let (sidebar, handle_overlay): (Element<'_, Message>, Element<'_, Message>) =
                    match self.sidebar {
                        Some(sidebar) => {
                            let divider = container(space()).width(1).height(Fill).style(|t| {
                                container::Style::default().background(ui::reading::hairline(t))
                            });
                            let panel = iced::widget::row![
                                container(self.sidebar_view(viewer, sidebar))
                                    .clip(true)
                                    .width(Fill)
                                    .height(Fill)
                                    .style(style::chrome),
                                divider,
                            ]
                            .width(self.sidebar_width.value)
                            .height(Fill);
                            let straddle_x = (self.sidebar_width.value - 4.0).max(0.0);
                            let handle = container(resize::handle(Message::SidebarResized))
                                .padding(iced::Padding::default().left(straddle_x))
                                .width(Fill)
                                .height(Fill);
                            (ui::enter::from_left(panel), handle.into())
                        }
                        None => (space().into(), space().into()),
                    };
                let markup = self.markup_bar.then(|| self.markup_toolbar(viewer));
                #[cfg(target_os = "macos")]
                let markup = markup.map(|bar| self.markup_toolbar_context(bar));
                // The Inspector sits under the reading bar, beside the page,
                // as the left sidebar does, so the bar keeps its full width.
                #[cfg(target_os = "macos")]
                let inspector: Element<'_, Message> = match &self.inspector {
                    Some(metadata) => self.inspector_view(viewer, metadata.as_ref()),
                    None => space().into(),
                };
                // The Assistant goes there too, after the Inspector, as it
                // does under the Markdown and Photo bars.
                #[cfg(target_os = "macos")]
                let assistant: Element<'_, Message> = side.take().unwrap_or_else(|| space().into());
                #[cfg(target_os = "macos")]
                let bars: Element<'_, Message> = {
                    let has_tabs = strip.is_some();
                    let floating_top = has_tabs && component::floating_bars_enabled();
                    // Keep the page at its exact scroll position. The unified
                    // customizer covers the tab strip and page below this row.
                    let top = iced::widget::column![
                        self.toolbar_context(self.toolbar(viewer)),
                        strip.take().unwrap_or_else(|| space().into()),
                    ];
                    let (top, floating): (Element<'_, Message>, Element<'_, Message>) =
                        if floating_top {
                            let floating = if self.bars_shown() {
                                ui::enter::enter(top, ui::enter::From::Offset(0.0, -1.0)).into()
                            } else {
                                space().into()
                            };
                            (space().into(), floating)
                        } else {
                            (top.into(), space().into())
                        };
                    let secondary_strip: Element<'_, Message> =
                        markup.unwrap_or_else(|| space().into());
                    let peer = comparison.as_ref().map(|c| c.peer);
                    let primary_pane = iced::widget::stack![
                        self.canvas_with_peer(viewer, None, peer, self.laser_on_page()),
                        if has_tabs {
                            space().into()
                        } else {
                            self.scrolled_edge(viewer)
                        },
                    ]
                    .width(Fill)
                    .height(Fill);
                    let split_area: Element<'_, Message> = if let Some(pair) = comparison {
                        pair.view(self, primary_pane.into())
                    } else if let Some(split) = self.split_viewer.as_deref() {
                        let (first, second) = self
                            .reading
                            .pane
                            .order(primary_pane.into(), self.split_canvas_pane(split));
                        ui::reading::split::panes(
                            first,
                            second,
                            self.split_orientation,
                            self.split_ratio,
                            None,
                            Message::SplitResized,
                        )
                    } else {
                        primary_pane.into()
                    };
                    let reading_viewport: Element<'_, Message> =
                        iced::widget::stack![split_area, self.page_laser_overlay(peer),]
                            .width(Fill)
                            .height(Fill)
                            .into();
                    // The page canvas hides the pointer for the Laser; over
                    // a scroll bar it shows (wish #151).
                    let reading_viewport = laser::veil(
                        reading_viewport,
                        false,
                        self.laser_bars(peer),
                        &self.laser,
                        None,
                    );
                    let reading_viewport = match companion {
                        Some(pane) => pane.view(reading_viewport, Message::Side),
                        None => reading_viewport,
                    };
                    let content_and_markup = iced::widget::stack![
                        iced::widget::column![
                            secondary_strip,
                            container(iced::widget::stack![
                                iced::widget::row![sidebar, reading_viewport, inspector, assistant],
                                handle_overlay,
                            ])
                            .height(Fill)
                            .width(Fill)
                            .style(ui::reading::paper),
                        ],
                        space(),
                    ]
                    .width(Fill)
                    .height(Fill);
                    iced::widget::stack![
                        iced::widget::column![top, content_and_markup],
                        floating,
                        self.arrange_layer(viewer)
                    ]
                    .into()
                };
                #[cfg(not(target_os = "macos"))]
                let bars = {
                    let (top, bottom) = (
                        component::floating_room(true),
                        component::floating_room(self.markup_bar),
                    );
                    // The panels keep their sides in every language.
                    let content = iced::widget::stack![
                        iced::widget::row![
                            component::between_bars(sidebar, top, bottom),
                            iced::widget::stack![self.canvas(viewer, None), self.laser_overlay()]
                                .width(Fill)
                                .height(Fill),
                        ],
                        component::between_bars(handle_overlay, top, bottom),
                    ];
                    component::window_bars(
                        iced::widget::column![
                            self.toolbar(viewer),
                            strip.take().unwrap_or_else(|| space().into())
                        ]
                        .into(),
                        markup,
                        content.into(),
                        self.bars_shown(),
                    )
                };
                // Elsewhere the panels on the right run the window's whole
                // height, and the bars end where they begin. Last, so opening
                // one leaves the canvas where it is in the widget tree.
                let mut window = iced::widget::row![bars].height(Fill);
                #[cfg(not(target_os = "macos"))]
                if let Some(metadata) = &self.inspector {
                    window = window.push(self.inspector_view(viewer, metadata.as_ref()));
                }
                if let Some(side) = side.take() {
                    window = window.push(side);
                }
                window.into()
            }
        };
        #[cfg(target_os = "macos")]
        let body = if !self.fullscreen && !matches!(self.state, State::Ready(_)) {
            let title = container(self.reading_title_surface())
                .width(Fill)
                .height(self.reading_bar_height())
                .style(ui::reading::paper);
            iced::widget::column![title, strip.take().unwrap_or_else(|| space().into()), body,]
                .into()
        } else {
            body
        };
        let body = if self.slideshow.is_none()
            && let Some(strip) = strip
        {
            iced::widget::column![strip, body].into()
        } else {
            body
        };
        let body = container(body)
            .width(Fill)
            .height(Fill)
            .style(style::surface);
        // Stacks take their size from the first layer.
        let full = || Element::from(space().width(Fill).height(Fill));
        // Layers over the document are always in the tree, empty when not
        // shown, so opening one keeps the scroll position underneath.
        let notice: Element<'_, Message> = match self.shown_notice() {
            Some(notice) => component::snackbar_above_bar(
                full(),
                notice,
                Message::DismissNotice,
                self.markup_bar,
            ),
            None => space().into(),
        };
        let dialog = if self.unsaved_prompt {
            Some(self.unsaved_dialog(full()))
        } else if self.signature_dialog.is_some() {
            Some(self.signature_dialog_view(full()))
        } else if self.redact_confirm.is_some() {
            Some(self.redact_dialog(full()))
        } else if self.export_dialog.is_some() {
            Some(self.export_dialog_view(full()))
        } else {
            #[cfg(target_os = "macos")]
            if self.tips {
                return iced::widget::stack![body, notice, self.tips_view(full())].into();
            }
            None
        };
        let ghost = if dialog.is_none() {
            self.thumbnail_ghost()
        } else {
            None
        };
        let note_drag = dialog.is_none().then(|| self.note_drag_layer()).flatten();
        let stack = iced::widget::stack![body, notice, dialog.unwrap_or_else(|| space().into())];
        if let Some(ghost) = ghost.or(note_drag) {
            stack.push(ghost).into()
        } else {
            stack.into()
        }
    }

    fn password_view<'a>(
        &'a self,
        name: String,
        password: &'a str,
        wrong: bool,
    ) -> Element<'a, Message> {
        let mut content = column![
            icon::icon(Icon::Lock, 48).style(style::on_surface_variant),
            ui::styled(
                crate::fl!("pdf-password-protected", name = name),
                Type::TitleLarge
            ),
            container(component::text_field(
                crate::i18n::lasting(crate::fl!("pdf-password")),
                password,
                Backdrop::Surface,
                |input| input
                    .secure(true)
                    .on_input(Message::PasswordChanged)
                    .on_submit(Message::SubmitPassword),
            ))
            .width(320),
        ]
        .spacing(16)
        .align_x(Center);
        if wrong {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("pdf-password-wrong"), Type::BodyMedium)
                    .style(style::error_text),
            ));
        }
        content = content.push(
            ui::button(Kind::Filled, crate::fl!("pdf-unlock")).on_press(Message::SubmitPassword),
        );
        container(content).center(Fill).into()
    }

    fn split_canvas_pane<'a>(&'a self, split: &'a PdfViewer) -> Element<'a, Message> {
        let mut canvas =
            PageCanvas::new(split, Message::SplitViewer, true).laser_active(self.laser_on_page());
        #[cfg(target_os = "macos")]
        {
            canvas.on_context = Some(|x, y| Message::SplitImageContext { x, y });
        }
        canvas.wheel_speed = self.reading.reference().wheel_speed();
        let scrollbar = component::thin_scrollbar();
        let scroll = self
            .reading
            .reference()
            .configure(scrollable(canvas), Message::Reading)
            .split_page(true)
            .id(self.split_canvas_id.clone())
            .initial_offset(scrollable::AbsoluteOffset {
                x: split.view.x,
                y: split.view.y,
            })
            .direction(Direction::Both {
                vertical: scrollbar,
                horizontal: scrollbar,
            })
            .style(style::scrollbar)
            .width(Fill)
            .height(Fill);
        #[cfg(target_os = "macos")]
        let scroll = scroll
            .direction(Direction::Both {
                vertical: reading_scroll::Kind::Page.native(),
                horizontal: scrollbar,
            })
            .style(|theme, status| {
                let mut s = style::scrollbar(theme, status);
                s.container = ui::reading::paper(theme);
                reading_scroll::transparent(&mut s);
                s
            });
        let input = std::rc::Rc::new(std::cell::Cell::new(false));
        let from_input = input.clone();
        let scroll = scroll.on_scroll(move |viewport| {
            let offset = viewport.absolute_offset();
            let bounds = viewport.bounds();
            let view = Area {
                x: offset.x,
                y: offset.y,
                width: bounds.width,
                height: bounds.height,
            };
            Message::SplitViewer(if from_input.get() && viewport.direct_gesture().is_none() {
                PdfMessage::UserViewChanged(view)
            } else {
                PdfMessage::ViewChanged(view)
            })
        });
        let scroll = ui::bound::Bound::new((), scroll).observe(move |event, _, _| {
            input.set(matches!(
                event,
                iced::Event::Mouse(_) | iced::Event::Touch(_)
            ));
            None
        });
        #[cfg(target_os = "macos")]
        let scroll: Element<'_, Message> = scroll.into();
        let scroll = laser::note_bars(scroll, laser::READING, &self.split_bars);
        ui::probe::probe(scroll, &self.split_canvas_bounds)
    }

    fn canvas<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
    ) -> Element<'a, Message> {
        self.canvas_with_peer(viewer, backdrop, None, self.laser_on_page())
    }

    fn canvas_with_peer<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
        _peer: Option<&'a PdfWindow>,
        laser_active: bool,
    ) -> Element<'a, Message> {
        let mut canvas = PageCanvas::new(viewer, Message::Viewer, !self.image_mode)
            .laser_active(laser_active);
        #[cfg(target_os = "macos")]
        if !self.image_mode {
            canvas.on_context = Some(|x, y| Message::ContextMenu { x, y });
            canvas.pinch_peer = _peer.map(|p| &p.canvas_bounds);
        }
        canvas.wheel_speed = self.reading.wheel_speed();
        if let Some(color) = backdrop {
            canvas = canvas.backdrop(color);
        }
        let scrollbar = if backdrop.is_some() {
            Scrollbar::hidden()
        } else {
            component::thin_scrollbar()
        };
        #[cfg(target_os = "macos")]
        let canvas = self.first_draw.observe(canvas, viewer);
        let scroll = self
            .reading
            .configure(scrollable(canvas), Message::Reading)
            .id(self.canvas_id.clone())
            // Prime a split or an explicit handoff before its first
            // viewport report. Full-screen title changes must still use
            // the eligibility checks in place_to_keep. Copying arbitrary
            // stale offsets there can leave no paper under a page command.
            .initial_offset(
                if viewer.place_to_restore.is_some()
                    || self.reading.comparison.is_some()
                    || self.split_view_active()
                {
                    scrollable::AbsoluteOffset {
                        x: viewer.view.x,
                        y: viewer.view.y,
                    }
                } else {
                    scrollable::AbsoluteOffset::default()
                },
            )
            .direction(Direction::Both {
                vertical: scrollbar,
                horizontal: scrollbar,
            })
            .style(style::scrollbar)
            .width(Fill)
            .height(Fill);
        #[cfg(target_os = "macos")]
        let scroll = if backdrop.is_none() && !self.image_mode {
            scroll
                .direction(Direction::Both {
                    vertical: reading_scroll::Kind::Page.native(),
                    horizontal: scrollbar,
                })
                .style(|theme, status| {
                    let mut s = style::scrollbar(theme, status);
                    s.container = ui::reading::paper(theme);
                    reading_scroll::transparent(&mut s);
                    s
                })
        } else {
            scroll
        };
        let from_input = std::rc::Rc::new(std::cell::Cell::new(false));
        let scroll = if self.image_mode {
            scroll
        } else {
            let from_input = std::rc::Rc::clone(&from_input);
            scroll.on_scroll(move |viewport| {
                let offset = viewport.absolute_offset();
                let bounds = viewport.bounds();
                let view = Area {
                    x: offset.x,
                    y: offset.y,
                    width: bounds.width,
                    height: bounds.height,
                };
                Message::Viewer(if from_input.get() && viewport.direct_gesture().is_none() {
                    PdfMessage::UserViewChanged(view)
                } else {
                    PdfMessage::ViewChanged(view)
                })
            })
        };
        // The one scroller whose place full screen may keep.
        let scroll = ui::renew::Carried::new(
            scroll.split_page(self.active_split().is_some() && backdrop.is_none()),
        );
        if backdrop.is_some() {
            return scroll.into();
        }
        #[cfg(target_os = "macos")]
        let scroll = if !self.image_mode && self.active_split().is_none() {
            reading_scroll::decorate(scroll, reading_scroll::Kind::Page)
        } else {
            scroll.into()
        };
        let scroll = laser::note_bars(scroll, laser::READING, &self.canvas_bars);
        let scroll = ui::bound::Bound::new((), scroll).observe(move |event, _, _| {
            // Viewport reports also accompany layout and scroll-to operations.
            // Only reports emitted while handling direct scroll input are user moves.
            from_input.set(matches!(
                event,
                iced::Event::Mouse(_) | iced::Event::Touch(_)
            ));
            None
        });
        let scroll = ui::probe::probe(scroll, &self.canvas_bounds);
        let editors = self.page_editors(viewer);
        #[cfg(target_os = "macos")]
        if !self.image_mode
            && let Some(editor) = editors
        {
            let gestures = iced::widget::canvas(super::context_macos::EditorMenu {
                viewer,
                modifiers: self.modifiers,
            })
            .width(Fill)
            .height(Fill);
            if let Some(overlay) = self.drop_overlay() {
                return iced::widget::stack![
                    scroll,
                    page_editor::hand_aware(editor, viewer),
                    gestures,
                    overlay
                ]
                .into();
            }
            return iced::widget::stack![scroll, page_editor::hand_aware(editor, viewer), gestures]
                .into();
        }
        let editors = editors.unwrap_or_else(|| space().into());
        if let Some(overlay) = self.drop_overlay() {
            return iced::widget::stack![scroll, editors, overlay].into();
        }
        if let Some(pill) = self.selection_pill_overlay(viewer) {
            return iced::widget::stack![scroll, editors, pill].into();
        }
        iced::widget::stack![scroll, editors].into()
    }

    /// The toolbar, with groups that do not fit the window's width in a
    /// "More" menu at its end.
    #[cfg(not(target_os = "macos"))]
    fn toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let suppress = component::tooltips_suppressed();
        component::toolbar(iced::widget::responsive(move |size| {
            component::with_tooltips_suppressed(suppress, || self.toolbar_at(viewer, size.width))
        }))
    }

    #[cfg(not(target_os = "macos"))]
    fn toolbar_at<'a>(&'a self, viewer: &'a PdfViewer, width: f32) -> Element<'a, Message> {
        let _fixed = ui::dir::fixed();
        let sidebar_toggle = component::toggle_tool(
            if self.sidebar.is_some() {
                Icon::LeftPanelClose
            } else {
                Icon::LeftPanelOpen
            },
            crate::fl!("pdf-sidebar"),
            self.sidebar.is_some(),
            Message::ShowSidebar(match self.sidebar {
                Some(_) => None,
                None => Some(Sidebar::Thumbnails),
            }),
        );
        let page_label = viewer.page_label(viewer.current);
        let page_box = container(
            text_input("", self.page_input.as_deref().unwrap_or(&page_label))
                .id(self.page_input_id.clone())
                .on_input(Message::PageInputChanged)
                .on_submit(Message::PageInputSubmitted)
                .style(style::outlined_field)
                .align_x(Center)
                .padding([6, 4])
                .width(52),
        );
        let pages_label = crate::fl!("pdf-page-of", count = viewer.page_count());
        let pages_width = ui::font::measure(&pages_label, Type::BodyMedium).ceil();
        let pages = ui::styled(pages_label, Type::BodyMedium).style(style::on_surface_variant);
        let zoom = |glyph: Icon, label: String, zoom: Zoom| {
            component::tool(glyph, label, Some(Message::Viewer(PdfMessage::Zoom(zoom))))
        };
        let percent = ui::styled(
            crate::fl!(
                "pdf-zoom-percent",
                percent = ((viewer.layout.zoom * 100.0).round() as i64)
            ),
            Type::LabelLarge,
        )
        .width(48)
        .align_x(Center);
        let fit = |glyph: Icon, label: String, selected: bool, zoom: Zoom| {
            component::tip(
                ui::icon_button(glyph)
                    .selected(selected)
                    .on_press(Message::Viewer(PdfMessage::Zoom(zoom))),
                label,
            )
        };
        let actual_size = matches!(viewer.fit, Fit::Zoom(zoom) if (zoom - 1.0).abs() < 1e-3);
        let modes = component::connected_with_tips(
            MODES
                .iter()
                .map(|mode| {
                    (
                        ui::icon_button(mode.icon())
                            .kind(Kind::Tonal)
                            .size(button::Size::ExtraSmall)
                            .selected(viewer.mode == mode.0)
                            .on_press(Message::ModeSelected(*mode)),
                        Some(mode.label().into()),
                    )
                })
                .collect(),
        );

        let search = &viewer.search;
        let matches = if search.query.trim().is_empty() {
            String::new()
        } else {
            reading_bar::search_status(search)
        };
        let has_matches = !search.matches.is_empty();
        let search_bar = |width: f32| {
            let input = text_input(
                crate::i18n::lasting(crate::fl!("pdf-search")),
                &search.query,
            )
            .align_x(crate::ui::dir::input_align(&search.query))
            .id(self.search_id.clone())
            .style(style::bare_field)
            .padding([0, 4])
            .size(Type::BodyLarge.size())
            .font(Type::BodyLarge.font(false))
            .placeholder_align(crate::ui::dir::horizontal_start());
            let input = ui::text_field::search(
                input,
                !search.query.is_empty(),
                |query| Message::Viewer(PdfMessage::SearchChanged(query)),
                Some((self.search_focused, Message::SearchFocusChanged)),
                self.search_keys(),
            );
            let glyph = icon::icon(Icon::Search, 20).style(style::on_surface_variant);
            let content = row![
                glyph,
                input,
                ui::styled(matches, Type::LabelMedium)
                    .style(style::on_surface_variant)
                    .wrapping(text::Wrapping::None)
                    .into(),
                ui::icon_button(Icon::KeyboardArrowUp)
                    .size(button::Size::ExtraSmall)
                    .on_press_maybe(
                        has_matches.then_some(Message::Viewer(PdfMessage::PreviousMatch)),
                    )
                    .into(),
                ui::icon_button(Icon::KeyboardArrowDown)
                    .size(button::Size::ExtraSmall)
                    .on_press_maybe(has_matches.then_some(Message::Viewer(PdfMessage::NextMatch)),)
                    .into(),
            ]
            .spacing(4)
            .align_y(Center)
            .padding(crate::ui::dir::padding(0., 4., 0., 12.));
            container(content)
                .height(40)
                .width(width)
                .align_y(Center)
                .style(|theme| {
                    let scheme = ui::Scheme::of(theme);
                    container::Style::default()
                        .background(scheme.surface_container_highest)
                        .border(iced::border::rounded(ui::shape::FULL))
                        .color(scheme.on_surface)
                })
                .into()
        };

        use component::{DIVIDER_WIDTH, TOOL_WIDTH};
        // Each slot: its content, its width, and when it moves into "More".
        let mut slots: Vec<(Element<'a, Message>, f32, Option<u8>)> = vec![
            (
                row![
                    component::group([ui::open_file(Message::Open), sidebar_toggle]),
                    component::toolbar_divider()
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
                TOOL_WIDTH * 2.0 + 4.0 + DIVIDER_WIDTH + 8.0,
                None,
            ),
            // The navigation pair gets text labels when it moves into More.
            (
                space().into(),
                TOOL_WIDTH * 2.0 + 4.0,
                Some(NAVIGATION_SLOT_ORDER),
            ),
            (
                row![
                    {
                        // "Page 1 of 9" reads in the interface's direction:
                        // the page box is on the right in right to left
                        // languages.
                        let _reading = ui::dir::reading();
                        row![page_box, pages].spacing(8).align_y(Center)
                    },
                    component::toolbar_divider()
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
                52.0 + pages_width + DIVIDER_WIDTH + 16.0,
                None,
            ),
            (
                component::group([
                    zoom(Icon::ZoomOut, crate::fl!("pdf-zoom-out"), Zoom::Out),
                    percent.into(),
                    zoom(Icon::ZoomIn, crate::fl!("pdf-zoom-in"), Zoom::In),
                ]),
                TOOL_WIDTH * 2.0 + 48.0 + 8.0,
                Some(3),
            ),
            (
                component::group([
                    fit(
                        Icon::FitPage,
                        crate::fl!("pdf-fit-page"),
                        viewer.fit == Fit::Page,
                        Zoom::FitPage,
                    ),
                    fit(
                        Icon::FitWidth,
                        crate::fl!("pdf-fit-width"),
                        viewer.fit == Fit::Width,
                        Zoom::FitWidth,
                    ),
                    fit(
                        Icon::OneToOne,
                        crate::fl!("pdf-actual-size"),
                        actual_size,
                        Zoom::ActualSize,
                    ),
                ]),
                TOOL_WIDTH * 3.0 + 8.0,
                Some(1),
            ),
            (modes, 3.0 * 32.0 + 4.0, Some(0)),
        ];
        // Undo and redo, unless the markup bar shows its own; their room
        // stays, so the bar does not shift as the markup bar comes and goes.
        let undo: Element<'a, Message> = if self.markup_bar {
            space().width(TOOL_WIDTH * 2.0 + 4.0).into()
        } else {
            let history = &viewer.edit.history;
            component::group([
                component::tool(
                    Icon::Undo,
                    crate::fl!("pdf-undo"),
                    history
                        .can_undo()
                        .then_some(Message::ReadingShortcut(Action::Undo)),
                ),
                component::tool(
                    Icon::Redo,
                    crate::fl!("pdf-redo"),
                    history
                        .can_redo()
                        .then_some(Message::ReadingShortcut(Action::Redo)),
                ),
            ])
        };
        let page_tools = slots.len();
        slots.extend([
            (
                component::group([
                    component::tool(
                        Icon::RotateLeft,
                        crate::fl!("pdf-rotate-left"),
                        Some(Message::PageAction(PageAction::RotateLeft)),
                    ),
                    component::tool(
                        Icon::RotateRight,
                        crate::fl!("pdf-rotate-right"),
                        Some(Message::PageAction(PageAction::RotateRight)),
                    ),
                    self.pages_menu(viewer),
                ]),
                TOOL_WIDTH * 3.0 + 8.0,
                Some(2),
            ),
            (
                component::group([
                    component::toggle_tool(
                        Icon::Info,
                        crate::fl!("pdf-inspector"),
                        self.inspector.is_some(),
                        Message::ToggleInspector,
                    ),
                    component::toggle_tool(
                        Icon::SmartToy,
                        crate::fl!("assistant-title"),
                        self.assistant_shown,
                        Message::ToggleAssistant,
                    ),
                    component::toggle_tool(
                        Icon::EditDocument,
                        crate::fl!("pdf-markup"),
                        self.markup_bar,
                        Message::ToggleMarkupBar,
                    ),
                ]),
                DIVIDER_WIDTH + TOOL_WIDTH * 3.0 + 16.0,
                Some(8),
            ),
            // Made once the room left over is known.
            (space().into(), SEARCH_WIDTH, Some(SEARCH_SLOT_ORDER)),
            (
                ui::export::menu(
                    crate::fl!("pdf-export"),
                    Some(Message::PageAction(PageAction::Export)),
                    self.print_available().then_some(Message::Print),
                    self.menu == Some(Menu::Export),
                    |open| Message::Menu(open.then_some(Menu::Export)),
                ),
                component::TOOL_WIDTH,
                Some(5),
            ),
            (undo, TOOL_WIDTH * 2.0 + 4.0, None),
            (
                component::group([
                    component::floating_bars_toggle(Message::ToggleFloatingBars),
                    component::tool(
                        Icon::Settings,
                        crate::fl!("pdf-settings"),
                        Some(Message::OpenSettings),
                    ),
                ]),
                TOOL_WIDTH * 2.0 + 4.0,
                Some(7),
            ),
        ]);
        // The window's own buttons end the bar, after More.
        let window_buttons = ui::window_buttons(
            self.fullscreen,
            Message::ToggleFullscreen,
            Message::CloseWindow,
        );
        let width = width
            - window_buttons
                .as_ref()
                .map_or(0.0, |_| ui::WINDOW_BUTTONS_WIDTH + component::TOOLBAR_GAP);
        let widths: Vec<(f32, Option<u8>)> = slots
            .iter()
            .map(|(_, width, order)| (*width, *order))
            .collect();
        let shown = component::fitting_slots(width, &widths);
        // The search field takes room the other slots leave, so a query
        // shows beside its match count.
        let used: f32 = widths
            .iter()
            .zip(&shown)
            .filter(|(_, shown)| **shown)
            .map(|((width, _), _)| width + component::TOOLBAR_GAP)
            .sum();
        let more = if shown.contains(&false) {
            TOOL_WIDTH + component::TOOLBAR_GAP
        } else {
            0.0
        };
        let search_width = SEARCH_WIDTH + (width - used - more).clamp(0.0, SEARCH_GROWTH);
        if let Some(slot) = slots
            .iter_mut()
            .find(|(_, _, order)| *order == Some(SEARCH_SLOT_ORDER))
        {
            slot.0 = search_bar(search_width);
        }
        // The right side: page tools, then the panels, set apart from the
        // page tools while both are shown.
        let page_tools_shown = shown[page_tools];
        let mut bar = crate::line![].spacing(8).align_y(Center);
        let mut hidden = Vec::new();
        for (index, ((element, _, order), shown)) in slots.into_iter().zip(shown).enumerate() {
            let element = if order == Some(NAVIGATION_SLOT_ORDER) {
                navigation_tools(viewer, !shown)
            } else {
                element
            };
            // Page tools, the markup button and search bar sit on the right.
            if index == page_tools {
                bar = bar.push(space::horizontal());
            }
            if index == page_tools + 1 && page_tools_shown {
                bar = bar.push(component::toolbar_divider());
            }
            if shown {
                bar = bar.push(element);
            } else {
                hidden.push(element);
            }
        }
        if !hidden.is_empty() {
            let open = self.overflow == Some(Bar::Main);
            bar = bar.push(component::overflow(
                hidden,
                open,
                Message::Overflow((!open).then_some(Bar::Main)),
                Message::Overflow(None),
            ));
        }
        if let Some(buttons) = window_buttons {
            bar = bar.push(buttons);
        }
        // The bar fills the toolbar's height; keep the buttons in its middle.
        container(bar).height(Fill).align_y(Center).into()
    }

    fn toggle_inspector(&mut self) -> Task<Message> {
        if self.inspector.take().is_some() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        self.inspector = Some(None);
        Task::perform(viewer.handle.metadata(), |result| {
            Message::MetadataLoaded(result.unwrap_or_default())
        })
    }

    /// Everything about the document: the file, its information entries,
    /// and its pages.
    fn inspector_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        metadata: Option<&'a prev_pdf::engine::Metadata>,
    ) -> Element<'a, Message> {
        use crate::info::{self, Fact};
        let fact = |label: String, value: String| -> Fact { (label, value) };
        let mut document = Vec::new();
        if let Some(metadata) = metadata {
            document.extend([
                fact(crate::fl!("pdf-inspector-title"), metadata.title.clone()),
                fact(crate::fl!("pdf-inspector-author"), metadata.author.clone()),
                fact(
                    crate::fl!("pdf-inspector-subject"),
                    metadata.subject.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-keywords"),
                    metadata.keywords.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-created"),
                    info::pdf_date(&metadata.created),
                ),
                fact(
                    crate::fl!("pdf-inspector-modified"),
                    info::pdf_date(&metadata.modified),
                ),
                fact(
                    crate::fl!("pdf-inspector-application"),
                    metadata.creator.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-producer"),
                    metadata.producer.clone(),
                ),
                fact(crate::fl!("pdf-inspector-version"), metadata.format.clone()),
                fact(
                    crate::fl!("pdf-inspector-security"),
                    match metadata.encryption.as_str() {
                        "" | "None" => crate::fl!("pdf-inspector-not-encrypted"),
                        other => crate::fl!("pdf-inspector-encrypted", method = other),
                    },
                ),
            ]);
        }
        let count = viewer.page_count();
        let mut pages = vec![fact(
            crate::fl!("pdf-inspector-pages"),
            crate::fl!("pdf-inspector-page-count", count = count),
        )];
        if let Some(size) = viewer.info.page_sizes.get(viewer.current) {
            let millimetres = |points: f32| points / 72.0 * 25.4;
            pages.push(fact(
                crate::fl!("pdf-inspector-page-size"),
                crate::fl!(
                    "pdf-inspector-page-size-value",
                    width_mm = format!("{:.0}", millimetres(size.width)),
                    height_mm = format!("{:.0}", millimetres(size.height)),
                    width_in = format!("{:.2}", size.width / 72.0),
                    height_in = format!("{:.2}", size.height / 72.0)
                ),
            ));
        }
        let width = self.inspector_width.value;
        let content: Element<'a, Message> = if metadata.is_none() {
            ui::styled(crate::fl!("pdf-loading"), Type::BodyMedium)
                .style(style::on_surface_variant)
                .into()
        } else {
            // The file's name and folder stay on one line each, shortened
            // in the middle, with the whole of either on hover.
            let room = width - 2. * INSPECTOR_PAD - info::FACT_LABEL_WIDTH - info::FACT_GAP;
            iced::widget::column![
                info::file_facts_one_line(
                    crate::i18n::lasting(crate::fl!("pdf-inspector-file")),
                    &self.path,
                    room,
                ),
                info::sections_view(vec![
                    (
                        crate::i18n::lasting(crate::fl!("pdf-inspector-document")),
                        document,
                    ),
                    (
                        crate::i18n::lasting(crate::fl!("pdf-inspector-pages")),
                        pages,
                    ),
                ]),
            ]
            .spacing(6)
            .into()
        };
        inspector_sheet(content, width)
    }

    fn sidebar_scroll<'a>(
        &self,
        scroll: iced::widget::Scrollable<'a, Message>,
    ) -> Element<'a, Message> {
        let scroll = match self.sidebar {
            Some(which @ (Sidebar::Contents | Sidebar::Notes | Sidebar::Bookmarks)) =>
                scroll.id(self.results.rail.clone()).on_scroll(move |vp|
                    Message::RailScrolled(which, vp.absolute_offset().y)),
            _ => scroll,
        };
        #[cfg(target_os = "macos")]
        if !self.image_mode {
            let scroll = scroll
                .direction(Direction::Vertical(reading_scroll::Kind::Sidebar.native()))
                .style(|theme, status| {
                    let mut style = style::scrollbar(theme, status);
                    reading_scroll::transparent(&mut style);
                    style
                });
            return reading_scroll::decorate(scroll, reading_scroll::Kind::Sidebar);
        }
        scroll.into()
    }

    fn sidebar_view<'a>(&'a self, viewer: &'a PdfViewer, sidebar: Sidebar) -> Element<'a, Message> {
        let tab = |label: &'a str, glyph: Icon, which: Sidebar| component::Tab {
            label,
            icon: Some(glyph),
            selected: sidebar == which,
            on_press: Message::ShowSidebar(Some(which)),
        };
        let tabs = component::tabs(vec![
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-pages")),
                Icon::GridView,
                Sidebar::Thumbnails,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-contents")),
                Icon::Toc,
                Sidebar::Contents,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-notes")),
                Icon::StickyNote,
                Sidebar::Notes,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-bookmarks")),
                Icon::Bookmarks,
                Sidebar::Bookmarks,
            ),
        ]);
        let list: Element<'a, Message> = match sidebar {
            Sidebar::Search => return self.search_results(viewer),
            Sidebar::Thumbnails => {
                let gap = self.dragging_gap();
                let count = viewer.page_count();
                let width = self.thumbnail_width();
                // Preserve the full scroll range and the exact page positions,
                // including rows with differing aspect ratios.
                let (offset, height) = self.thumbnails_view;
                let mut y = 0.;
                let mut top = 0.;
                let mut bottom = 0.;
                let mut rows = Vec::new();
                for (page, &size) in viewer.info.page_sizes.iter().enumerate() {
                    let h = thumbnail_height(&size, width) + THUMBNAIL_SPACING;
                    if y + h < offset - 200. {
                        top += h;
                    } else if y > offset + height + 200. {
                        bottom += h;
                    } else {
                        let dragged = self.is_dragged(page);
                        let key = (
                            page,
                            width.to_bits(),
                            size.width.to_bits(),
                            size.height.to_bits(),
                            viewer.previews.get(&page).map(|handle| handle.id()),
                            viewer.page_label(page),
                            viewer.paper_mode(),
                            viewer.current == page,
                            (
                                viewer.selected_pages.is_empty(),
                                viewer.selected_pages.contains(&page),
                                viewer.result_highlights.contains(&page),
                            ),
                            dragged,
                            ui::dir::rtl(),
                        );
                        let row = iced::widget::lazy(key, move |_| {
                            thumbnail(viewer, page, size, width, dragged)
                        });
                        // Keep Control-click outside the cached row. It sees
                        // modifier changes even while the row stays mounted.
                        #[cfg(target_os = "macos")]
                        let row = super::context_macos::area(
                            row.into(),
                            self.modifiers,
                            Message::SidebarContext(ContextTarget::Thumbnail(page)),
                        );
                        rows.push(Element::from(row));
                    }
                    y += h;
                }
                let list = column![space().height(top)]
                    .extend(rows)
                    .push(space().width(width).height(bottom + 3.))
                    .spacing(0)
                    .width(Fill)
                    .align_x(Center);
                let list = mouse_area(container(list).width(Fill).padding([0, 16]))
                    .on_move(Message::ThumbnailsMoved);
                let scroll_area: Element<'_, Message> = mouse_area(ui::probe::probe(
                    self.sidebar_scroll(
                        component::scroll(list)
                            .on_scroll(Message::ThumbnailsScrolled)
                            .id(self.thumbnails_id.clone())
                            .height(Fill),
                    ),
                    &self.thumbnails_bounds,
                ))
                .on_move(Message::ThumbnailsViewportMoved)
                .on_exit(Message::ThumbnailsLeft)
                .interaction(if self.reordering_thumbnails() {
                    iced::mouse::Interaction::Grabbing
                } else {
                    iced::mouse::Interaction::None
                })
                .into();
                // Draw the gap without invalidating the cached thumbnail rows.
                let gap_y = gap.map(|g| self.gap_top(g) - self.thumbnails_view.0);
                let drop_indicator = pages_ui::drop_indicator_overlay(gap_y, width);
                // Float the insertion cue pill over the scroll area WITHOUT
                // shifting `scroll_area` or altering its widget tree slot (zero
                // scroll jump on drag enter). Dock it at top or bottom away
                // from the pointer so it never obscures the hovered gap.
                let drop_cue: Element<'_, Message> = if let Some(drop_gap) = self.drop_hover {
                    let cue = if drop_gap == 0 {
                        "Before page 1".to_owned()
                    } else if drop_gap >= count {
                        format!("After page {count}")
                    } else {
                        format!(
                            "Between pages {} and {}",
                            viewer.page_label(drop_gap - 1),
                            viewer.page_label(drop_gap)
                        )
                    };
                    let banner =
                        container(text(cue).size(11.5).font(ui::reading::name_font()).style(
                            |theme| text::Style {
                                color: Some(ui::reading::accent(theme)),
                            },
                        ))
                        .padding([5, 11])
                        .style(|theme| {
                            let dark = ui::Scheme::of(theme).dark;
                            let bg = if dark {
                                Color::from_rgb8(0x35, 0x29, 0x27)
                            } else {
                                Color::from_rgb8(0xFD, 0xF3, 0xF0)
                            };
                            container::Style {
                                background: Some(bg.into()),
                                border: iced::border::rounded(14)
                                    .width(1.0)
                                    .color(ui::reading::accent(theme)),
                                shadow: iced::Shadow {
                                    color: Color::BLACK.scale_alpha(if dark { 0.35 } else { 0.12 }),
                                    offset: iced::Vector::new(0.0, 2.0),
                                    blur_radius: 8.0,
                                },
                                ..container::Style::default()
                            }
                        });
                    let bounds = self.effective_thumbnails_bounds();
                    let pointer_in_top_half = self
                        .thumb_drag_y
                        .is_some_and(|y| y < bounds.y + bounds.height * 0.5);
                    container(banner)
                        .width(Fill)
                        .height(Fill)
                        .padding([8, 10])
                        .align_x(Center)
                        .align_y(if pointer_in_top_half {
                            iced::Bottom
                        } else {
                            iced::Top
                        })
                        .into()
                } else {
                    space().into()
                };
                iced::widget::stack![scroll_area, drop_indicator, drop_cue]
                    .width(Fill)
                    .height(Fill)
                    .into()
            }
            Sidebar::Contents if !self.outline_loaded => {
                component::empty_state(Icon::Toc, crate::fl!("pdf-loading"), "")
            }
            Sidebar::Contents if viewer.info.outline.is_empty() => component::empty_state(
                Icon::Toc,
                crate::fl!("pdf-no-outline"),
                crate::fl!("pdf-no-outline-detail"),
            ),
            Sidebar::Notes => self.notes_view(viewer),
            Sidebar::Bookmarks if self.bookmarks.is_empty() => component::empty_state(
                Icon::Bookmarks,
                crate::fl!("pdf-no-bookmarks"),
                match crate::shortcuts::label(Action::ToggleBookmark) {
                    Some(keys) => crate::fl!("pdf-no-bookmarks-detail", keys = keys),
                    None => crate::fl!("pdf-no-bookmarks-detail-unbound"),
                },
            ),
            Sidebar::Bookmarks => self.bookmarks_view(viewer),
            Sidebar::Contents => {
                let width = self.sidebar_width.value;
                let size = ui::Type::LabelLarge.size().0 - 1.;
                let contents = iced::widget::lazy(
                    (
                        self.viewer_generation,
                        self.outline_revision,
                        viewer.current,
                        &self.path,
                        ui::dir::rtl(),
                        width.to_bits(),
                        size.to_bits(),
                        self.device_scale.to_bits(),
                    ),
                    move |_| contents::list(self, viewer, width, size),
                );
                self.sidebar_scroll(component::scroll(contents).height(Fill))
            }
        };
        column![tabs, list].into()
    }
}

/// The Inspector's padding on each side of its content.
const INSPECTOR_PAD: f32 = 24.0;
/// The Inspector's title size, in points, set semibold.
pub const INSPECTOR_TITLE_SIZE: f32 = 15.0;
/// The Inspector's close button, in points on each side.
pub const INSPECTOR_CLOSE_SIZE: f32 = 24.0;

/// The PDF Inspector panel: a compact title row (15-point semibold title and
/// a 24-point close button) over its scrolling facts, in the chrome colour,
/// with a left edge that drags to resize it. It sits below the reading bar,
/// beside the page, as the left sidebar does.
fn inspector_sheet<'a>(content: Element<'a, Message>, width: f32) -> Element<'a, Message> {
    let close = iced::widget::button(
        container(ui::reading::sf_symbol(
            "xmark",
            Icon::Close,
            12.0,
            14,
            false,
            ui::reading::SymbolTint::Ink,
        ))
        .center(INSPECTOR_CLOSE_SIZE),
    )
    .width(INSPECTOR_CLOSE_SIZE)
    .height(INSPECTOR_CLOSE_SIZE)
    .padding(0)
    .on_press(Message::ToggleInspector)
    .style(|theme, status| ui::reading::menu_row_style(theme, status, false));
    let close = ui::reading::hover(close, ui::labels::get().close);
    let header = iced::widget::row![
        text(crate::i18n::lasting(crate::fl!("pdf-inspector")))
            .size(INSPECTOR_TITLE_SIZE)
            .font(ui::reading::name_font())
            .wrapping(text::Wrapping::None),
        space::horizontal(),
        close,
    ]
    .align_y(Center)
    .padding(iced::Padding {
        top: 10.0,
        right: 12.0,
        bottom: 4.0,
        left: INSPECTOR_PAD,
    });
    let sheet = container(
        iced::widget::column![header].push(
            component::scroll(container(content).padding(iced::Padding {
                top: 4.0,
                right: INSPECTOR_PAD,
                bottom: INSPECTOR_PAD,
                left: INSPECTOR_PAD,
            }))
            .height(Fill),
        ),
    )
    .width(width)
    .height(Fill)
    .style(style::chrome);
    ui::enter::from_right(ui::resize::on_left_edge(sheet, Message::InspectorResized))
}

/// History buttons share the shortcuts' messages and show their current bindings.
#[cfg(not(target_os = "macos"))]
fn navigation_tools(viewer: &PdfViewer, in_menu: bool) -> Element<'static, Message> {
    let buttons = [
        (
            Icon::ChevronLeft,
            crate::fl!("menu-back"),
            Action::Back,
            viewer.can_go_back(),
            PdfMessage::Back,
        ),
        (
            Icon::ChevronRight,
            crate::fl!("menu-forward"),
            Action::Forward,
            viewer.can_go_forward(),
            PdfMessage::Forward,
        ),
    ]
    .into_iter()
    .map(|(icon, name, action, available, travel)| {
        let tip = match crate::shortcuts::label(action) {
            Some(keys) => format!("{name}  \u{2066}{keys}\u{2069}"),
            None => name.clone(),
        };
        let message = available.then_some(Message::Viewer(travel));
        if in_menu {
            component::tip(
                ui::with_icon(Kind::Row, icon, name).on_press_maybe(message),
                tip,
            )
        } else {
            component::tool(icon, tip, message)
        }
    });
    if in_menu {
        let _reading = ui::dir::reading();
        column(buttons).into()
    } else {
        component::group(buttons)
    }
}

fn thumbnail_height(size: &prev_pdf::geometry::Size, width: f32) -> f32 {
    width * size.height / size.width.max(1.0)
}

fn thumbnail(
    viewer: &PdfViewer,
    page: usize,
    size: prev_pdf::geometry::Size,
    width: f32,
    dragged: bool,
) -> Element<'static, Message> {
    let height = thumbnail_height(&size, width);
    let paper = viewer.paper_color();
    let current = page == viewer.current;
    let selected = if viewer.selected_pages.is_empty() {
        current
    } else {
        viewer.selected_pages.contains(&page) || viewer.result_highlights.contains(&page)
    };
    let outlined = !selected && !dragged;
    let inset = if outlined { 1.0 } else { 0.0 };
    let inner_width = (width - inset * 2.0).max(1.0);
    let inner_height = (height - inset * 2.0).max(1.0);
    let inner_radius = (style::THUMBNAIL_RADIUS - inset).max(0.0);
    let picture: Element<'static, Message> = match viewer.previews.get(&page) {
        Some(handle) => image(handle.clone())
            .width(inner_width)
            .height(inner_height)
            .border_radius(inner_radius)
            .opacity(if dragged { 0.45_f32 } else { 1.0 })
            .into(),
        None => container(space::horizontal())
            .width(inner_width)
            .height(inner_height)
            .style(move |_| container::Style {
                background: Some(
                    paper
                        .scale_alpha(if dragged { 0.45 } else { 1.0 })
                        .into(),
                ),
                border: iced::border::rounded(inner_radius),
                ..container::Style::default()
            })
            .into(),
    };
    let picture: Element<'static, Message> = if outlined {
        container(picture)
            .width(width)
            .height(height)
            .padding(1)
            .style(move |theme: &iced::Theme| {
                let border = if theme.extended_palette().is_dark {
                    iced::border::rounded(style::THUMBNAIL_RADIUS)
                } else {
                    iced::border::rounded(style::THUMBNAIL_RADIUS)
                        .width(1.0)
                        .color(ui::reading::hairline(theme))
                };
                container::Style {
                    background: Some(paper.into()),
                    border,
                    ..container::Style::default()
                }
            })
            .into()
    } else {
        picture
    };
    let framed =
        container(picture)
            .padding(style::THUMBNAIL_RING)
            .style(move |theme: &iced::Theme| {
                if dragged {
                    container::Style::default().border(
                        iced::border::rounded(style::THUMBNAIL_RADIUS + style::THUMBNAIL_RING)
                            .width(1.5)
                            .color(ui::reading::accent(theme).scale_alpha(0.45)),
                    )
                } else {
                    style::thumbnail(theme, selected)
                }
            });
    let label = ui::styled(viewer.page_label(page), Type::LabelMedium);
    let label = if current {
        label.style(style::primary_text)
    } else {
        label.style(style::on_surface_variant)
    };
    column![
        space().width(width).height(THUMBNAIL_LEAD - 4.),
        mouse_area(column![framed, label].align_x(Center).spacing(4))
            .on_press(Message::ThumbnailPressed(page)),
    ]
    .align_x(Center)
    .spacing(4)
    .height(Length::Fixed(height + THUMBNAIL_SPACING))
    .into()
}

/// Unfocus only the named widget if it is still focused when the operation
/// runs, so a delayed focus cleanup never clears Search or another field.
fn unfocus_widget(target: Id) -> Task<Message> {
    struct Unfocus(Id);

    impl<T> iced::advanced::widget::Operation<T> for Unfocus {
        fn focusable(
            &mut self,
            id: Option<&Id>,
            _bounds: iced::Rectangle,
            state: &mut dyn iced::advanced::widget::operation::Focusable,
        ) {
            if id == Some(&self.0) && state.is_focused() {
                state.unfocus();
            }
        }

        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<T>),
        ) {
            operate(self);
        }
    }

    iced::advanced::widget::operate(Unfocus(target))
}

/// A page label or 1-based page number to a page index.
fn resolve_page(input: &str, viewer: &PdfViewer) -> Option<usize> {
    let input = input.trim();
    if let Some(page) = viewer
        .info
        .page_labels
        .iter()
        .position(|label| label.as_deref() == Some(input))
    {
        return Some(page);
    }
    let number: usize = input.parse().ok()?;
    (1..=viewer.page_count())
        .contains(&number)
        .then(|| number - 1)
}

#[cfg(all(test, target_os = "macos"))]
pub(super) mod tests {
    use super::*;
    use crate::pdf::viewer::fixture;
    pub(super) fn test_output<T>(task: iced::Task<T>) -> T {
        use iced::futures::{StreamExt, executor::block_on};
        let mut stream = iced_runtime::task::into_stream(task).expect("expected a task");
        match block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => message,
            _ => panic!("expected a window message"),
        }
    }
    use prev_pdf::{engine::Bitmap, geometry::Size};

    #[test]
    fn share_uses_pdf_and_image_save_acknowledgements() {
        let dir = tempfile::tempdir().unwrap();
        let (mut pdf, _) = PdfWindow::open(dir.path().join("paper.pdf"));
        assert!(pdf.share_status().permits(true));
        assert!(!pdf.share_status().permits(false));
        // Acknowledged redactions use this same Changed request. Enqueuing
        // a write and receiving a write error both leave its generation unpaid.
        let _ = pdf.perform_request(Request::Changed);
        assert!(!pdf.share_status().permits(true));
        let _ = pdf.update(Message::Saved(1, 0, Err("write failed".into())));
        assert!(!pdf.share_status().permits(true));
        let _ = pdf.update(Message::Saved(1, 0, Ok(())));
        assert!(pdf.share_status().permits(true));
    }

    #[test]
    fn redaction_notice_waits_for_saved_disk_write_and_never_fires_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let (mut pdf, _) = PdfWindow::open(dir.path().join("redact.pdf"));
        let _ = pdf.perform_request(Request::Changed);
        let _ = pdf.perform_request(Request::RedactionsApplied(1));
        assert!(
            pdf.notice.is_none(),
            "Applied redaction notice must wait until the validated save lands on disk"
        );
        // A save failure must clear the pending notice and show the error instead.
        let _ = pdf.update(Message::Saved(1, 0, Err("disk full".into())));
        assert_eq!(pdf.notice.as_deref(), Some("disk full"));
        assert!(pdf.pending_redaction_notice.is_none());

        // Reset save_failed and test the success path: notice appears only on Ok(()).
        pdf.save_failed = false;
        pdf.notice = None;
        let _ = pdf.perform_request(Request::Changed);
        let _ = pdf.perform_request(Request::RedactionsApplied(2));
        assert!(pdf.notice.is_none());
        let _ = pdf.update(Message::Saved(2, 0, Ok(())));
        assert_eq!(
            pdf.notice.as_deref(),
            Some(crate::fl!("pages-redactions-applied", count = 2).as_str())
        );
    }

    #[test]
    fn reopened_pdf_redaction_confirm_loads_actual_mark_count_when_notes_unloaded() {
        use prev_pdf::annotation::{Annotation, Kind};
        use prev_pdf::geometry::Rect;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reopened-redact.pdf");
        write_n_page_pdf(&path, 1);

        // Save a PDF containing one real /Redact annotation, then reopen it fresh.
        {
            let mut doc = MupdfEngine.open(&path).unwrap();
            let redaction = Annotation::new(
                "saved-redact-1",
                Kind::Redact,
                Rect::new(20.0, 20.0, 120.0, 60.0),
            );
            doc.add_annotation(0, &redaction, None).unwrap();
            let saved = doc.save().unwrap();
            std::fs::write(&path, saved).unwrap();
        }

        let (mut pdf, open_task) = PdfWindow::open(path.clone());
        for message in all_outputs(open_task) {
            let _ = pdf.update(message);
        }
        assert!(
            pdf.notes.is_empty() && pdf.notes_current_at.is_none(),
            "Notes sidebar and Markup bar are closed on reopen, so self.notes starts empty"
        );

        // Right-clicking a visible redaction mark triggers PageAction::Redact.
        let confirm_task = pdf.update(Message::PageAction(PageAction::Redact));
        assert!(
            pdf.redact_confirm.is_none(),
            "Confirmation must wait for the actual annotation count instead of showing 0 marks"
        );
        assert!(pdf.redact_confirm_pending.is_some());
        for message in all_outputs(confirm_task) {
            let _ = pdf.update(message);
        }
        assert_eq!(
            pdf.redact_confirm.map(|(_, count, _)| count),
            Some(1),
            "Reopened PDF confirmation must report the 1 saved redaction mark"
        );
        assert_eq!(pdf.redaction_count(), 1);
        assert!(!crate::fl!("pages-redact-body", count = 1).contains("0 marks"));

        // Pressing Undo (Cmd+Z) or sending Message::Edit while the confirmation
        // is open must be blocked so the mark count cannot change behind the dialog.
        assert!(pdf.shortcut(Action::Undo).is_some());
        assert_eq!(
            pdf.redact_confirm.map(|(_, count, _)| count),
            Some(1),
            "Undo shortcut must stay blocked while redaction confirmation is open"
        );
        let _ = pdf.update(Message::Edit(EditMessage::Undo));
        assert_eq!(pdf.redact_confirm.map(|(_, count, _)| count), Some(1));

        // A queued UI Apply click arriving after the confirmation was cleared
        // (e.g., by an invalidating edit or Cancel) must be ignored completely:
        // no version deletion, no redaction dispatch, no dialog reopen.
        let (stale_ticket, _, _) = pdf.redact_confirm.unwrap();
        let _ = pdf.perform_request(Request::Changed);
        assert!(pdf.redact_confirm.is_none());
        let queued_apply = pdf.update(Message::ApplyConfirmedRedactions(stale_ticket));
        assert!(all_outputs(queued_apply).is_empty());
        assert!(
            !pdf.original_kept,
            "Queued Apply after confirmation invalidation must never delete versions or redact"
        );
        assert!(pdf.redact_confirm.is_none());

        // Pressing Escape while a count request is in flight cancels it cleanly.
        pdf.notes_current_at = None;
        let pending_task = pdf.update(Message::PageAction(PageAction::Redact));
        assert!(pdf.redact_confirm_pending.is_some());
        let _ = pdf.shortcut(Action::Escape);
        assert!(pdf.redact_confirm_pending.is_none());
        for message in all_outputs(pending_task) {
            let _ = pdf.update(message);
        }
        assert!(
            pdf.redact_confirm.is_none(),
            "Cancelled count request must not reopen the confirmation dialog"
        );

        // A stale count response for an older generation must never reopen the dialog.
        let old_gen = pdf.viewer_generation.saturating_sub(1);
        let ticket = pdf.redact_confirm_ticket;
        let _ = pdf.update(Message::RedactCountLoaded(
            ticket,
            old_gen,
            0,
            Ok(pdf.notes.clone()),
        ));
        assert!(pdf.redact_confirm.is_none());

        // Defense in depth: if edits ever changed after confirmation opened, Apply
        // refuses to redact the drifted state and refreshes the confirmation instead.
        let stale_edits = pdf.viewer().unwrap().edits_sent() + 1;
        let current_ticket = pdf.redact_confirm_ticket;
        pdf.redact_confirm = Some((current_ticket, 1, stale_edits));
        let apply_task = pdf.update(Message::ApplyConfirmedRedactions(current_ticket));
        assert!(
            !pdf.original_kept,
            "Apply must not erase versions or redact when confirmed edit count drifted"
        );
        for message in all_outputs(apply_task) {
            let _ = pdf.update(message);
        }
        assert_eq!(
            pdf.redact_confirm.map(|(_, count, _)| count),
            Some(1),
            "Stale Apply must refresh the confirmation count instead of applying"
        );

        // A PDF with zero redaction marks never opens an irreversible Apply dialog.
        let empty_path = dir.path().join("no-redactions.pdf");
        write_n_page_pdf(&empty_path, 1);
        let (mut plain, plain_open) = PdfWindow::open(empty_path);
        for message in all_outputs(plain_open) {
            let _ = plain.update(message);
        }
        let plain_task = plain.update(Message::PageAction(PageAction::Redact));
        for message in all_outputs(plain_task) {
            let _ = plain.update(message);
        }
        assert!(plain.redact_confirm.is_none());
        assert_eq!(
            plain.notice.as_deref(),
            Some(crate::fl!("pages-no-redactions").as_str())
        );
    }

    #[test]
    fn share_uses_image_save_acknowledgements() {
        use crate::image::window::{Edit, ImageWindow, Message as ImageMessage, Source};
        let dir = tempfile::tempdir().unwrap();

        let path = dir.path().join("image.png");
        ::image::RgbaImage::new(2, 3).save(&path).unwrap();
        let (mut image, load) =
            ImageWindow::open(vec![(path, Source::Raster(prev_image::ImageFormat::Png))]);
        let _ = image.update(test_output(load));
        assert!(image.share_status().permits(true));
        assert!(!image.share_status().permits(false));
        let _ = image.update(ImageMessage::Edit(Edit::RotateRight));
        assert!(!image.share_status().permits(true));
        let _ = image.update(ImageMessage::Saved(0, 1, Err("write failed".into())));
        assert!(!image.share_status().permits(true));
        let _ = image.update(ImageMessage::Saved(0, 1, Ok(())));
        assert!(image.share_status().permits(true));
    }

    /// Every message `task` gives, each task run to its end.
    pub(super) fn all_outputs<T: 'static>(task: iced::Task<T>) -> Vec<T> {
        use iced::futures::{StreamExt, executor::block_on};
        let Some(stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        block_on(stream.collect::<Vec<_>>())
            .into_iter()
            .filter_map(|action| match action {
                iced_runtime::Action::Output(message) => Some(message),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn share_stays_off_while_an_image_shows_markup() {
        use crate::image::window::{ImageWindow, Message as ImageMessage, Source};
        use crate::pdf::viewer::editing::AgentEdit;
        use prev_pdf::annotation::{Annotation, Kind, new_id};
        use prev_pdf::geometry::Rect;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("graded.png");
        ::image::RgbaImage::from_pixel(100, 150, ::image::Rgba([255; 4]))
            .save(&path)
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let (mut image, load) = ImageWindow::open(vec![(
            path.clone(),
            Source::Raster(prev_image::ImageFormat::Png),
        )]);
        for message in all_outputs(load) {
            let _ = image.update(message);
        }
        for message in all_outputs(image.update(ImageMessage::ToggleMarkup)) {
            for message in all_outputs(image.update(message)) {
                let _ = image.update(message);
            }
        }
        // Open markup with nothing on it holds nothing the file lacks.
        assert!(image.markup_shown());
        assert!(image.share_status().permits(true));
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(10., 10., 35., 35.));
        note.contents = "Grade B".into();
        let add = Message::Edit(EditMessage::Agent(Box::new(AgentEdit::Add {
            page: 0,
            annotation: note,
        })));
        for message in all_outputs(image.update(ImageMessage::Markup(0, add))) {
            let _ = image.update(message);
        }
        assert!(!image.share_status().permits(true));
        // The image's file is as it was, and closing asks about the markup.
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!image.request_close());
    }

    fn open_fixture(bytes: Vec<u8>) -> (tempfile::TempDir, PdfWindow) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.pdf");
        std::fs::write(&path, bytes).unwrap();
        let (mut pdf, task) = PdfWindow::open(path);
        let _ = pdf.update(test_output(task));
        (dir, pdf)
    }

    #[test]
    fn context_search_switches_once_and_restores_the_same_rail() {
        let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
        let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
        pdf.thumbnails_view = (417., 240.);
        pdf.search_focused = true;
        let width = pdf.sidebar_width.value;
        let query = |s: &str| Message::Viewer(PdfMessage::SearchChanged(s.into()));
        let _ = pdf.update(query("  "));
        assert_eq!(pdf.sidebar, Some(Sidebar::Thumbnails));
        let _ = pdf.update(query("a"));
        assert_eq!(pdf.sidebar, Some(Sidebar::Search));
        assert_eq!(pdf.sidebar_width.value, width);
        assert!(pdf.search_focused);
        let _ = pdf.update(Message::CloseResults);
        assert_eq!(pdf.thumbnails_view, (417., 240.));
        let _ = pdf.update(query("ab"));
        assert_eq!(pdf.sidebar, Some(Sidebar::Thumbnails));
        let _ = pdf.update(query(""));
        let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Contents)));
        pdf.results.rail_y = 122.;
        let _ = pdf.shortcut(Action::ShowAllResults);
        assert_eq!(pdf.sidebar, Some(Sidebar::Search));
        let _ = pdf.update(Message::CloseResults);
        assert_eq!(pdf.sidebar, Some(Sidebar::Contents));
        assert_eq!(pdf.results.rail_y, 122.);
    }

    #[test]
    fn undoing_and_redoing_a_page_move_keeps_the_thumbnail_view() {
        let mut objects = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
        let kids = (3..15)
            .map(|n| format!("{n} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count 12 >>").into_bytes());
        objects.extend((3..15).map(|n| {
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 {}] >>",
                77 + n
            )
            .into_bytes()
        }));
        let (_dir, mut pdf) = open_fixture(fixture::assemble_pdf(&objects));
        let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
        let view = (800.0, 500.0);
        pdf.thumbnails_view = view;
        let original = pdf.viewer().unwrap().info.page_sizes.clone();
        let epoch = pdf.viewer().unwrap().page_map();
        let heading = OutlineItem {
            title: "Old heading".into(),
            target: Some(prev_pdf::engine::LinkTarget::Page { index: 10, point: None }),
            children: vec![],
        };
        let _ = pdf.update(Message::OutlineLoaded(pdf.viewer_generation, epoch, vec![heading.clone()]));
        let moved = test_output(pdf.viewer_mut().unwrap().move_pages(&[10], 12));
        let _ = pdf.update(Message::Viewer(moved));
        assert_ne!(pdf.viewer().unwrap().page_map(), epoch);
        let _ = pdf.update(Message::OutlineLoaded(pdf.viewer_generation, epoch, vec![heading]));
        assert!(pdf.viewer().unwrap().info.outline.is_empty());
        assert_ne!(pdf.viewer().unwrap().info.page_sizes, original);
        let after_move = pdf.thumbnails_view;

        // The document is on page one while the reader looks down the sidebar.
        let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
            page: 0,
            point: None,
        }));
        pdf.thumbnails_view = view;
        let undo = test_output(pdf.shortcut(Action::Undo).unwrap());
        let thumbnails = all_outputs(pdf.update(undo));
        assert_eq!(pdf.viewer().unwrap().current, 0);
        assert_eq!(pdf.viewer().unwrap().info.page_sizes, original);
        assert_eq!(pdf.thumbnails_view, view, "Undo followed page one");
        assert_eq!(after_move, view, "the move followed the selected page");
        assert!(
            thumbnails.iter().any(|message| matches!(
                message,
                Message::Viewer(PdfMessage::Fresh(_, message))
                    if matches!(message.as_ref(), PdfMessage::DisplayReady(7.., Some(_)))
            )),
            "the sidebar did not refresh where it was scrolled"
        );

        let redo = test_output(pdf.shortcut(Action::Redo).unwrap());
        let _ = pdf.update(redo);
        assert_eq!(pdf.thumbnails_view, view);
        assert_ne!(pdf.viewer().unwrap().info.page_sizes, original);

        let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
            page: 11,
            point: None,
        }));
        assert!(pdf.thumbnails_view.0 > view.0, "a page jump still follows");
    }

    // On macOS, the generic markup bar with its own history buttons is
    // used by image markup. Build that toolbar without opening a window.
    fn markup_bar_button(pdf: &PdfWindow, action: Action) -> Message {
        use iced::advanced::{clipboard, renderer::Headless};
        use iced::futures::executor::block_on;
        use iced::{Event, Point, Size, mouse};
        use iced_runtime::user_interface::UserInterface;
        let mut renderer = block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let size = Size::new(1100.0, markup_ui::MARKUP_BAR_HEIGHT);
        let mut toolbar = UserInterface::build(
            pdf.markup_toolbar(pdf.viewer().unwrap()),
            size,
            Default::default(),
            &mut renderer,
        );
        let from_right = if action == Action::Undo { 72.0 } else { 28.0 };
        let center = Point::new(size.width - from_right, size.height / 2.0);
        let mut messages = vec![];
        let _ = toolbar.update(
            &[
                Event::Mouse(mouse::Event::CursorMoved { position: center }),
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
            mouse::Cursor::Available(center),
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert!(
            matches!(messages.as_slice(), [Message::ReadingShortcut(found)] if *found == action),
            "{messages:?}"
        );
        messages.pop().unwrap()
    }

    fn draft_survives_document_undo_and_redo(form: bool) {
        use crate::pdf::viewer::editing::{AgentEdit, FieldEdit, TextEdit};
        use iced::advanced::text::editor::{Action as TextAction, Edit as TextChange};
        use iced::futures::executor::block_on;
        use prev_pdf::annotation::{Annotation, Kind};
        use prev_pdf::geometry::Rect;

        let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
        let mut earlier = Annotation::new("earlier", Kind::Note, Rect::new(20., 20., 50., 50.));
        earlier.contents = "Earlier grade".into();
        let draft = Annotation::new("draft", Kind::Note, Rect::new(80., 20., 110., 50.));
        let expendable = Annotation::new("redo", Kind::Note, Rect::new(140., 20., 170., 50.));
        for annotation in [earlier, draft.clone(), expendable] {
            let task = pdf.update(Message::Edit(EditMessage::Agent(Box::new(
                AgentEdit::Add {
                    page: 0,
                    annotation,
                },
            ))));
            deliver(&mut pdf, all_outputs(task));
        }
        let undo = pdf.shortcut(Action::Undo).unwrap();
        deliver(&mut pdf, all_outputs(undo));
        let get_markup = |handle: &DocumentHandle| flatten(block_on(handle.markup(0))).unwrap();
        let field = || {
            get_markup(pdf.document().unwrap())
                .fields
                .into_iter()
                .find(|field| field.name == "name")
                .unwrap()
        };
        let typing = if form {
            let field = field();
            pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
                page: 0,
                value: field.value.clone(),
                field,
            });
            EditMessage::FieldInput("Typed grade".into())
        } else {
            pdf.viewer_mut().unwrap().edit.text = Some(TextEdit {
                page: 0,
                annotation: draft,
                content: iced::widget::text_editor::Content::new(),
                runs: vec![],
                fresh: true,
                title: String::new(),
                unwritten_box: false,
            });
            EditMessage::TextAction(TextAction::Edit(TextChange::Paste(Arc::new(
                "Typed grade".into(),
            ))))
        };
        let _ = pdf.update(Message::Edit(typing));
        // The input guard also covers ignored events, e.g. a dead key
        // or a freshly focused editor that has not received its first key.
        assert!(pdf.blocks_shortcut_input());
        let before = pdf.viewer().unwrap().edit.tool;
        let _ = pdf.shortcut(Action::Tool(crate::shortcuts::ToolKey::Pen)).unwrap();
        assert_eq!(pdf.viewer().unwrap().edit.tool, before);

        let key = Key::Character("z".into());
        for (action, modifiers) in [
            (Action::Undo, Modifiers::LOGO),
            (Action::Redo, Modifiers::LOGO | Modifiers::SHIFT),
        ] {
            // The reading bar and More use this dispatch. Native Undo and
            // Redo resolve the shortcut and then call the same handler.
            let _ = pdf.update(Message::ReadingShortcut(action));
            let keyboard = crate::shortcuts::lookup(&key, modifiers).unwrap();
            assert_eq!(keyboard, action);
            let _ = pdf.shortcut(keyboard).unwrap();

            pdf.image_mode = true;
            let markup = markup_bar_button(&pdf, action);
            let _ = pdf.update(markup);
            pdf.image_mode = false;

            assert_eq!(pdf.viewer().unwrap().edit.field.is_some(), form);
            assert_eq!(pdf.viewer().unwrap().edit.text.is_some(), !form);
        }
        let direct = if form {
            EditMessage::Redo
        } else {
            EditMessage::Undo
        };
        let task = pdf.update(Message::Edit(direct));
        deliver(&mut pdf, all_outputs(task));
        let close = pdf.save_everything();
        let results = all_outputs(close);
        assert!(
            results
                .iter()
                .any(|message| matches!(message, Message::Saved(_, _, Ok(()))))
        );
        let (reopened, ready) = DocumentHandle::open(engine(), pdf.path.clone());
        assert!(matches!(
            flatten(block_on(ready)).unwrap(),
            Opened::Ready(_)
        ));
        let markup = get_markup(&reopened);
        assert!(
            markup
                .annotations
                .iter()
                .any(|a| a.id == "earlier" && a.contents == "Earlier grade")
        );
        assert!(!markup.annotations.iter().any(|a| a.id == "redo"));
        if form {
            assert!(
                markup
                    .fields
                    .iter()
                    .any(|field| field.name == "name" && field.value == "Typed grade")
            );
        } else {
            assert!(
                markup
                    .annotations
                    .iter()
                    .any(|a| a.id == "draft" && a.contents == "Typed grade")
            );
        }
    }

    #[test]
    fn shortcut_styles_select_the_named_tool_after_another_style() {
        use crate::shortcuts::ToolKey;
        use crate::pdf::markup::{Shape, Tool};
        use prev_pdf::annotation::TextMarkup;
        let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
        for (key, tool) in [
            (ToolKey::Underline, Tool::Highlight(TextMarkup::Underline)),
            (ToolKey::Strike, Tool::Highlight(TextMarkup::StrikeOut)),
            (ToolKey::Highlight, Tool::Highlight(TextMarkup::Highlight)),
            (ToolKey::Draw(Shape::Arrow), Tool::Shape(Shape::Arrow)),
            (ToolKey::Draw(Shape::Line), Tool::Shape(Shape::Line)),
            (ToolKey::Draw(Shape::Rectangle), Tool::Shape(Shape::Rectangle)),
            (ToolKey::Redact, Tool::Redact),
        ] {
            let _ = pdf.shortcut(Action::Tool(key)).unwrap();
            assert_eq!(pdf.viewer().unwrap().edit.tool, tool);
        }
    }

    #[test]
    fn shortcut_stamp_rejects_text_or_a_moved_target() {
        let (_dir, mut pdf) = open_fixture(fixture::form_fixture());
        let edits = pdf.viewer().unwrap().edits_sent();
        let _ = pdf.update(Message::ImageStamp(0, edits, Ok(crate::paste::Clip::Text("grade".into()))));
        let image = || Ok(crate::paste::Clip::Image(prev_pdf::engine::Bitmap {
            width: 2, height: 2, pixels: vec![255; 16],
        }));
        let _ = pdf.update(Message::ImageStamp(1, edits, image()));
        let _ = pdf.update(Message::ImageStamp(0, edits + 1, image()));
        assert_eq!(pdf.viewer().unwrap().edits_sent(), edits);
        let _ = pdf.update(Message::ImageStamp(0, edits, image()));
        assert!(pdf.viewer().unwrap().edits_sent() > edits);
    }

    #[test]
    fn typing_a_note_survives_document_undo() {
        draft_survives_document_undo_and_redo(false);
    }

    #[test]
    fn typing_a_form_value_survives_document_redo() {
        draft_survives_document_undo_and_redo(true);
    }

    /// Asks `pdf` for an export to `name` in `dir` with the dialog's
    /// `choices`, and runs it, giving the messages it ends with, not yet
    /// delivered.
    fn export_with(
        pdf: &mut PdfWindow,
        dir: &tempfile::TempDir,
        choices: &[ExportMessage],
        name: &str,
    ) -> Vec<Message> {
        let _ = pdf.update(Message::PageAction(PageAction::Export));
        for choice in choices {
            let _ = pdf.update(Message::Export(choice.clone()));
        }
        let target = dir.path().join(name);
        all_outputs(pdf.update(Message::Export(ExportMessage::Target(Ok(Some(target))))))
    }

    fn deliver(pdf: &mut PdfWindow, messages: Vec<Message>) {
        for message in messages {
            let _ = pdf.update(message);
        }
    }

    /// Once a whole-document PDF export has been asked for, File > Share
    /// stays off for the window until it closes, whatever kind of export
    /// it was and whether or not anything was unwritten; an export of
    /// selected pages leaves Share as it was.
    #[test]
    fn share_stays_off_after_any_whole_export_is_asked_for() {
        let password = [
            ExportMessage::Encrypt(true),
            ExportMessage::Password("pass".into()),
            ExportMessage::Confirm("pass".into()),
        ];
        let cases: [(&str, Vec<ExportMessage>, bool); 5] = [
            ("plain", vec![], false),
            ("password", password.to_vec(), false),
            ("flatten", vec![ExportMessage::Flatten(true)], false),
            ("reduce", vec![ExportMessage::Reduce(true)], false),
            (
                "selected pages",
                vec![ExportMessage::SelectedOnly(true)],
                true,
            ),
        ];
        for (name, choices, shareable) in cases {
            let (dir, mut pdf) = open_test_pdf();
            // Never exported: Share is on.
            assert!(pdf.share_status().permits(true), "{name}");
            // Every edit written: the generations are equal throughout.
            let _ = pdf.perform_request(Request::Changed);
            let _ = pdf.update(Message::Saved(1, 0, Ok(())));
            assert!(pdf.share_status().permits(true), "{name}");
            let done = export_with(&mut pdf, &dir, &choices, "out.pdf");
            assert_eq!(pdf.share_status().permits(true), shareable, "{name}");
            assert!(dir.path().join("out.pdf").is_file(), "{name}");
            deliver(&mut pdf, done);
            let status = pdf.share_status();
            assert_eq!((status.edited, status.saved), (1, 1), "{name}");
            assert_eq!(status.permits(true), shareable, "{name}");
            // Later edits, saves and exports never turn it back on.
            let _ = pdf.perform_request(Request::Changed);
            let _ = pdf.update(Message::Saved(2, 0, Ok(())));
            let done = export_with(
                &mut pdf,
                &dir,
                &[ExportMessage::SelectedOnly(true)],
                "pages.pdf",
            );
            deliver(&mut pdf, done);
            assert_eq!(pdf.share_status().permits(true), shareable, "{name}");
        }
    }

    /// A whole export that fails to write still keeps Share off: it was
    /// asked for, and the engine may have touched the open document.
    #[test]
    fn share_stays_off_after_a_whole_export_that_failed() {
        let (dir, mut pdf) = open_test_pdf();
        let missing = dir.path().join("missing-folder");
        let _ = pdf.update(Message::PageAction(PageAction::Export));
        let done = all_outputs(pdf.update(Message::Export(ExportMessage::Target(Ok(Some(
            missing.join("out.pdf"),
        ))))));
        assert!(!missing.exists());
        assert!(
            done.iter()
                .any(|message| matches!(message, Message::Export(ExportMessage::Done(Err(_))))),
            "the export should report failing"
        );
        deliver(&mut pdf, done);
        assert!(!pdf.share_status().permits(true));
        // The automation tool notes its whole exports the same way.
        let (_dir, mut pdf) = open_test_pdf();
        pdf.note_whole_export();
        assert!(!pdf.share_status().permits(true));
        let _ = pdf.perform_request(Request::Changed);
        let _ = pdf.update(Message::Saved(1, 0, Ok(())));
        assert!(!pdf.share_status().permits(true));
    }

    pub(in crate::pdf) fn open_test_pdf() -> (tempfile::TempDir, PdfWindow) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("page.pdf");
        let bitmap = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        std::fs::write(
            &path,
            prev_pdf::image_page_document(&bitmap, Size::new(200.0, 300.0)).unwrap(),
        )
        .unwrap();
        let (mut pdf, open) = PdfWindow::open(path);
        let _ = pdf.update(test_output(open));
        (dir, pdf)
    }

    pub(in crate::pdf) fn test_viewer(pdf: PdfWindow) -> Box<PdfViewer> {
        let State::Ready(viewer) = pdf.state else {
            panic!("expected a ready PDF")
        };
        viewer
    }

    #[test]
    fn secondary_press_reaches_the_page_menu_with_and_without_an_editor() {
        use crate::pdf::viewer::editing::{FieldEdit, TextEdit};
        use iced::advanced::{
            Layout, Shell, clipboard, layout::Limits, renderer::Headless, widget::Tree,
        };
        use iced::{Event, keyboard, mouse};
        use prev_pdf::annotation::{Annotation, Field, FieldKind, Kind};
        use prev_pdf::geometry::{Point, Rect};
        let (_dir, mut pdf) = open_test_pdf();
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ))
        .unwrap();
        let rect = Rect::new(40., 40., 150., 80.);
        for editor in ["page", "field", "note"] {
            let viewer = pdf.viewer_mut().unwrap();
            viewer.edit.field = None;
            viewer.edit.text = None;
            let point = if editor == "field" {
                viewer.edit.field = Some(FieldEdit {
                    page: 0,
                    value: "Student grade".into(),
                    field: Field {
                        id: 1,
                        name: "Test".into(),
                        kind: FieldKind::Text {
                            multiline: false,
                            password: false,
                        },
                        rect,
                        value: "Student grade".into(),
                        on_value: None,
                        read_only: false,
                        font_size: 12.0,
                    },
                });
                Point::new(100., 60.)
            } else if editor == "note" {
                let mut annotation =
                    Annotation::new("note", Kind::Note, Rect::new(10., 10., 25., 25.));
                annotation.contents = "Grade".into();
                viewer.edit.text = Some(TextEdit {
                    page: 0,
                    annotation,
                    content: iced::widget::text_editor::Content::with_text("Grade"),
                    runs: vec![],
                    fresh: false,
                    title: String::new(),
                    unwritten_box: false,
                });
                Point::new(70., 50.)
            } else {
                Point::new(100., 60.)
            };
            let viewer = pdf.viewer().unwrap();
            let (x, y) = viewer.layout.to_document(0, point).unwrap();
            let cursor =
                mouse::Cursor::Available(iced::Point::new(x - viewer.view.x, y - viewer.view.y));
            for (button, mods) in [
                (mouse::Button::Right, keyboard::Modifiers::empty()),
                (mouse::Button::Left, keyboard::Modifiers::CTRL),
            ] {
                let mut body = pdf.canvas(viewer, None);
                let mut tree = Tree::new(&body);
                let size = iced::Size::new(700., 600.);
                let node =
                    body.as_widget_mut()
                        .layout(&mut tree, &renderer, &Limits::new(size, size));
                let mut messages = vec![];
                for event in [
                    Event::Keyboard(keyboard::Event::ModifiersChanged(mods)),
                    Event::Mouse(mouse::Event::ButtonPressed(button)),
                ] {
                    body.as_widget_mut().update(
                        &mut tree,
                        &event,
                        Layout::new(&node),
                        cursor,
                        &renderer,
                        &mut clipboard::Null,
                        &mut Shell::new(&mut messages),
                        &iced::Rectangle::with_size(size),
                    );
                }
                assert_eq!(
                    messages
                        .iter()
                        .filter(|m| matches!(m, Message::ContextMenu { .. }))
                        .count(),
                    1,
                    "{editor} {button:?}: {messages:?}"
                );
                assert!(!messages.iter().any(|m| matches!(
                    m,
                    Message::Viewer(PdfMessage::Press { .. } | PdfMessage::Panning(true))
                        | Message::Edit(_)
                )));
            }
        }
    }

    #[test]
    fn find_chooses_the_search_so_far() {
        use iced::advanced::{clipboard, renderer::Headless};
        use iced::futures::{StreamExt, executor::block_on};
        use iced::{Event, keyboard, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};
        let (_dir, mut pdf) = open_test_pdf();
        let _ = pdf.update(Message::Viewer(PdfMessage::SearchChanged("glucose".into())));
        let mut renderer = block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let task = pdf.shortcut(Action::Find).unwrap();
        let mut ui = UserInterface::build(
            pdf.view(),
            iced::Size::new(1200.0, 700.0),
            Cache::default(),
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
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyX),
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
            messages.iter().any(|message| matches!(
                message,
                Message::Viewer(PdfMessage::SearchChanged(query)) if query == "x"
            )),
            "{messages:?}"
        );
    }

    #[test]
    fn more_keeps_its_button_width_in_a_narrow_toolbar() {
        use iced::advanced::{layout::Limits, renderer::Headless, widget::Tree};
        let (_dir, pdf) = open_test_pdf();
        let State::Ready(viewer) = &pdf.state else {
            panic!("expected an open PDF")
        };
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        // The narrowest toolbar a window gets: at its smallest, with
        // floating bars, 16 points of margin and 12 of padding each side.
        let narrowest = MIN_WINDOW.width - 2.0 * (component::FLOATING_MARGIN + 12.0);
        for width in [550.0, 500.0, narrowest] {
            let mut toolbar = pdf.toolbar_at(viewer, width);
            let mut tree = Tree::new(&toolbar);
            let layout = toolbar.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(iced::Size::ZERO, iced::Size::new(width, 56.0)),
            );
            #[cfg(target_os = "macos")]
            let controls = &layout.children()[1]; // the row above the drag surface
            #[cfg(not(target_os = "macos"))]
            let controls = &layout;
            let more = controls.children()[0].children().last().unwrap();
            assert!(
                more.size().width >= component::TOOL_WIDTH,
                "More measured {} points at {width}",
                more.size().width
            );
        }
    }

    #[test]
    fn hidden_thumbnails_cannot_select_copy_rotate_or_delete_other_pages() {
        use iced::futures::executor::block_on;
        for sidebar in [None, Some(Sidebar::Notes)] {
            for action in [PageAction::RotateRight, PageAction::Delete] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("pages.pdf");
                write_n_page_pdf(&path, 4);
                let (mut pdf, open) = PdfWindow::open(path);
                let _ = pdf.update(test_output(open));
                let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
                pdf.viewer_mut().unwrap().selected_pages.extend([0, 1, 2]);
                pdf.pages_focus = true;
                let _ = pdf.update(Message::ShowSidebar(sidebar));
                assert!(!pdf.pages_focus);
                assert!(pdf.viewer().unwrap().selected_pages.is_empty());
                // Even a delayed focus event cannot route shortcuts to hidden pages.
                pdf.pages_focus = true;
                assert!(
                    iced_runtime::task::into_stream(pdf.shortcut(Action::Copy).unwrap()).is_none()
                );
                let _ = pdf.shortcut(Action::SelectAll);
                assert_eq!(pdf.viewer().unwrap().target_pages(), vec![0]);
                let _ = pdf.page_action(action);
                let copy =
                    prev_pdf::worker::flatten(block_on(pdf.viewer().unwrap().handle.print_copy()))
                        .unwrap();
                let doc = MupdfEngine.open_bytes(&copy).unwrap();
                if matches!(action, PageAction::Delete) {
                    assert_eq!(doc.page_count().unwrap(), 3);
                } else {
                    assert_eq!(doc.page_size(0).unwrap(), Size::new(300., 200.));
                    assert_eq!(doc.page_size(1).unwrap(), Size::new(200., 300.));
                }
            }
        }
    }

    fn write_n_page_pdf(path: &Path, pages: usize) {
        let bitmap = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut bytes = prev_pdf::image_page_document(&bitmap, Size::new(200.0, 300.0)).unwrap();
        if pages > 1 {
            let mut doc = MupdfEngine.open_bytes(&bytes).unwrap();
            for at in 1..pages {
                doc.insert_blank_page(at, Size::new(200.0, 300.0)).unwrap();
            }
            bytes = doc.save().unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn editing_an_existing_grade_supersedes_a_waiting_find_step() {
        use crate::pdf::viewer::find_tests::with_recognition_pending;
        use iced::widget::text_editor;
        use prev_pdf::annotation::{Annotation, Kind};
        use prev_pdf::geometry::Rect;

        for (kind, sidebar) in [(Kind::FreeText, false), (Kind::Note, false), (Kind::Note, true)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("notes.pdf");
            write_n_page_pdf(&path, 3);
            let (mut pdf, open) = PdfWindow::open(path);
            let _ = pdf.update(test_output(open));
            let viewer = pdf.viewer_mut().unwrap();
            let _ = viewer.update(PdfMessage::SetMode(crate::pdf::layout::ViewMode::SinglePage));
            let generation = with_recognition_pending(viewer, 0, 1);
            let _ = viewer.update(PdfMessage::NextMatch);
            assert_eq!(viewer.current, 0);
            let before = viewer.view;
            let mut grade = Annotation::new("grade", kind, Rect::new(40., 40., 150., 80.));
            grade.contents = "Grade".into();
            viewer.markup.entry(0).or_default().annotations.push(grade);

            if sidebar {
                let _ = pdf.update(Message::EditSidebarNote(0, "grade".into()));
            } else {
                let _ = pdf.edit_page_note(0, "grade");
            }
            let action = text_editor::Action::Edit(text_editor::Edit::Insert('9'));
            let _ = pdf.update(Message::Edit(EditMessage::TextAction(action)));
            let viewer = pdf.viewer_mut().unwrap();
            let typed = viewer.edit.text.as_ref().unwrap().content.text();
            assert!(typed.contains('9'));
            let _ = viewer.update(PdfMessage::SearchOcrFinished(generation));
            assert_eq!(viewer.current, 0, "a delayed result hid the editor, sidebar={sidebar}");
            assert_eq!(viewer.view, before);
            let edit = viewer.edit.text.as_ref().unwrap();
            assert_eq!(edit.page, 0);
            assert_eq!(edit.annotation.id, "grade");
            assert_eq!(edit.content.text(), typed);
            let _ = viewer.update(PdfMessage::Editing(EditMessage::CommitText));
            let _ = viewer.update(PdfMessage::NextMatch);
            assert_eq!(viewer.current, 1);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn resuming_typing_after_next_keeps_the_grade_in_view() {
        use crate::pdf::viewer::{editing::FieldEdit, find_tests::with_recognition_pending};
        use iced::widget::text_editor;

        let mut doc = MupdfEngine.open_bytes(&fixture::form_fixture()).unwrap();
        for at in 1..=2 {
            doc.insert_blank_page(at, Size::new(600., 800.)).unwrap();
        }
        let bytes = doc.save().unwrap();
        for input in ["body", "title", "title paste", "field", "format", "cursor only"] {
            let (_dir, mut pdf) = open_fixture(bytes.clone());
            let viewer = pdf.viewer_mut().unwrap();
            let _ = viewer.update(PdfMessage::SetMode(crate::pdf::layout::ViewMode::SinglePage));
            let generation = with_recognition_pending(viewer, 0, 1);
            if input == "field" {
                let markup = flatten(iced::futures::executor::block_on(viewer.handle.markup(0))).unwrap();
                let field = markup.fields.into_iter().find(|f| f.name == "name").unwrap();
                viewer.edit.field = Some(FieldEdit { page: 0, value: field.value.clone(), field });
            } else {
                let _ = pdf.update(Message::Edit(EditMessage::CreateContextText {
                    page: 0,
                    point: prev_pdf::geometry::Point::new(100., 140.),
                    note: input.starts_with("title"),
                }));
            }
            if input == "format" {
                for action in [
                    text_editor::Action::Edit(text_editor::Edit::Insert('9')),
                    text_editor::Action::SelectAll,
                ] {
                    let _ = pdf.update(Message::Edit(EditMessage::TextAction(action)));
                }
            }
            let _ = pdf.shortcut(Action::FindNext).unwrap();
            assert_eq!(pdf.viewer().unwrap().current, 0);
            let insert = text_editor::Action::Edit(text_editor::Edit::Insert('9'));
            let edit = match input {
                "format" => EditMessage::TextRun(prev_pdf::rich::RunChange::Bold),
                "body" => EditMessage::TextAction(insert),
                "title" => EditMessage::NoteTitleAction(insert),
                "title paste" => EditMessage::NoteTitleAction(text_editor::Action::Edit(
                    text_editor::Edit::Paste(Arc::new("9\r\n".repeat(130))),
                )),
                "field" => EditMessage::FieldInput("9".into()),
                _ => EditMessage::TextAction(text_editor::Action::Move(text_editor::Motion::Left)),
            };
            let _ = pdf.update(Message::Edit(edit));
            let _ = pdf.update(Message::Viewer(PdfMessage::SearchOcrFinished(generation)));
            let viewer = pdf.viewer().unwrap();
            if input == "cursor only" {
                assert_eq!(viewer.current, 1, "an explicit Next still works");
                continue;
            }
            match input {
                "format" => assert!(viewer.edit.text.as_ref().unwrap().runs.iter().any(|r| r.text == "9" && r.bold)),
                "body" => assert!(viewer.edit.text.as_ref().unwrap().content.text().contains('9')),
                "title" => assert!(viewer.edit.text.as_ref().unwrap().title.contains('9')),
                "title paste" => assert_eq!(viewer.edit.text.as_ref().unwrap().title, "9".repeat(120)),
                _ => assert_eq!(viewer.edit.field.as_ref().unwrap().value, "9"),
            }
            assert_eq!(viewer.current, 0, "Find hid the active {input}");
            let _ = pdf.shortcut(Action::FindNext).unwrap();
            assert_eq!(pdf.viewer().unwrap().current, 1);
        }
    }

    #[test]
    fn pdf_live_reload_reloads_clean_external_replacement_preserving_page_and_zoom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.pdf");
        write_n_page_pdf(&path, 3);
        let (mut pdf, open) = PdfWindow::open(path.clone());
        let _ = pdf.update(test_output(open));
        assert_eq!(pdf.viewer().unwrap().page_count(), 3);

        // Move to page 2 (index 1) at explicit zoom 1.35.
        let _ = pdf.viewer_update(PdfMessage::GoTo {
            page: 1,
            point: None,
        });
        let _ = pdf.viewer_update(PdfMessage::Zoom(Zoom::To(1.35)));
        assert_eq!(pdf.viewer().unwrap().current, 1);
        assert_eq!(pdf.viewer().unwrap().fit, Fit::Zoom(1.35));

        // External program atomically replaces the PDF with a 4-page build.
        let tmp = dir.path().join("live-new.pdf");
        write_n_page_pdf(&tmp, 4);
        std::fs::rename(&tmp, &path).unwrap();

        let reload_task = pdf.update(Message::FileChangedOnDisk);
        let opened_msg = test_output(reload_task);
        let _ = pdf.update(opened_msg);

        let viewer = pdf.viewer().unwrap();
        assert_eq!(viewer.page_count(), 4);
        assert_eq!(viewer.current, 1);
        assert_eq!(viewer.fit, Fit::Zoom(1.35));
        assert!(pdf.disk_identity_matches());
    }

    #[test]
    fn reload_respects_a_closed_split_and_rejects_old_outline_and_notes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live.pdf");
        write_n_page_pdf(&path, 3);
        let (mut pdf, open) = PdfWindow::open(path.clone());
        let _ = pdf.update(test_output(open));
        let old = pdf.viewer_generation;
        let _ = pdf.shortcut(Action::ToggleSplitView);
        let replacement = dir.path().join("replacement.pdf");
        write_n_page_pdf(&replacement, 4);
        std::fs::rename(replacement, path).unwrap();
        let reload = test_output(pdf.update(Message::FileChangedOnDisk));
        let _ = pdf.shortcut(Action::ToggleSplitView);
        assert!(!pdf.split_view_active());
        pdf.pairing.paired = true;
        pdf.reading.linked.enabled = true;
        pdf.reading.pane = crate::ui::reading::controls::Pane::Second;
        let _ = pdf.update(reload);
        assert_eq!(pdf.viewer().unwrap().page_count(), 4);
        assert!(!pdf.split_view_active());
        assert!(pdf.reading.linked.enabled);
        assert_eq!(pdf.reading.pane, crate::ui::reading::controls::Pane::Second);
        let _ = pdf.update(Message::OutlineLoaded(old, 0, vec![]));
        let _ = pdf.update(Message::NotesLoaded(old, 0, vec![]));
        assert!(!pdf.outline_loaded);
        assert_eq!(pdf.notes_current_at, None);
        let _ = pdf.update(Message::OutlineLoaded(pdf.viewer_generation, 0, vec![]));
        let _ = pdf.update(Message::NotesLoaded(pdf.viewer_generation, 0, vec![]));
        assert!(pdf.outline_loaded);
        assert_eq!(pdf.notes_current_at, Some(0));
    }

    #[test]
    fn pdf_live_reload_protects_unsaved_edits_when_file_replaced_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dirty.pdf");
        write_n_page_pdf(&path, 2);
        let (mut pdf, open) = PdfWindow::open(path.clone());
        let _ = pdf.update(test_output(open));
        assert_eq!(pdf.viewer().unwrap().page_count(), 2);

        // Simulate an un-saved edit queued in this window.
        pdf.save_generation += 1;

        let tmp = dir.path().join("dirty-new.pdf");
        write_n_page_pdf(&tmp, 4);
        std::fs::rename(&tmp, &path).unwrap();

        let _ = pdf.update(Message::FileChangedOnDisk);
        assert!(pdf.live_reload_pending.is_none());
        assert_eq!(pdf.viewer().unwrap().page_count(), 2);
        assert!(
            pdf.shown_notice()
                .is_some_and(|n| n.contains("changed on disk")),
            "expected non-destructive dirty notice, got {:?}",
            pdf.shown_notice()
        );
    }

    #[test]
    fn pdf_split_view_scrolls_independently_and_toggles_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.pdf");
        write_n_page_pdf(&path, 3);
        let (mut pdf, open) = PdfWindow::open(path);
        let _ = pdf.update(test_output(open));
        assert!(!pdf.split_view_active());

        let _ = pdf.shortcut(Action::ToggleSplitView);
        assert!(pdf.split_view_active());
        assert!(
            pdf.split_viewer.as_ref().unwrap().read_only,
            "Split View reference pane must be read_only to prevent unsaved form mutations"
        );
        assert_eq!(pdf.viewer().unwrap().current, 0);
        assert_eq!(pdf.split_viewer.as_ref().unwrap().current, 0);

        let _ = pdf.update(Message::SplitViewer(PdfMessage::GoTo {
            page: 2,
            point: None,
        }));
        assert_eq!(pdf.viewer().unwrap().current, 0);
        assert_eq!(pdf.split_viewer.as_ref().unwrap().current, 2);

        // Live reload MUST defer while Export dialog is open (preserving thumbnail selection).
        let _ = pdf.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
        pdf.viewer_mut().unwrap().selected_pages.insert(1);
        let _ = pdf.page_action(PageAction::Export);
        assert!(pdf.export_dialog.is_some());
        let tmp = dir.path().join("split-new.pdf");
        write_n_page_pdf(&tmp, 5);
        std::fs::rename(&tmp, &pdf.path).unwrap();
        let _ = pdf.update(Message::FileChangedOnDisk);
        assert!(
            pdf.live_reload_pending.is_none(),
            "live reload must defer while Export dialog is open"
        );
        assert_eq!(pdf.viewer().unwrap().page_count(), 3);
        assert!(pdf.viewer().unwrap().selected_pages.contains(&1));

        // Dirty or externally replaced PDF MUST refuse Title Drag rather than hand off a stale file.
        let _ = pdf.update(Message::DragDocumentTitle);
        assert!(!pdf.take_drag_started());
        assert!(
            pdf.shown_notice()
                .is_some_and(|n| n.contains("Finish saving edits")),
            "expected stale-file drag notice, got {:?}",
            pdf.shown_notice()
        );

        let _ = pdf.shortcut(Action::ToggleSplitView);
        assert!(!pdf.split_view_active());
    }

    #[test]
    fn note_filter_matches_each_annotation_category() {
        use prev_pdf::annotation::{Kind, TextMarkup};

        let hl = Kind::Markup {
            style: TextMarkup::Highlight,
            quads: Vec::new(),
        };
        let note = Kind::Note;
        let text = Kind::FreeText;
        let ink = Kind::Ink(Vec::new());

        assert!(NoteFilter::All.matches(&hl) && NoteFilter::All.matches(&ink));
        assert!(NoteFilter::Highlights.matches(&hl) && !NoteFilter::Highlights.matches(&note));
        assert!(
            NoteFilter::NotesAndText.matches(&note)
                && NoteFilter::NotesAndText.matches(&text)
                && !NoteFilter::NotesAndText.matches(&hl)
        );
        assert!(
            NoteFilter::DrawingsAndShapes.matches(&ink)
                && !NoteFilter::DrawingsAndShapes.matches(&note)
        );
    }
}
