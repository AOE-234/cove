//! One PDF document window: opening and unlocking, the toolbar, sidebar,
//! slideshow and printing around the page canvas.

mod context;
mod lifecycle;
mod rename;
mod revert;
mod saving;
mod shortcuts;
mod sidebar;
mod split_view;
mod state;
mod trouble;
mod update_commands;
mod update_viewer;
mod view;

use context::note_copy_text;
#[cfg(test)]
use saving::save_failed_notice;
use sidebar::thumbnail_height;
use update_commands::unfocus_widget;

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

use super::PaperMode;
use super::canvas::PageCanvas;
use super::layout::{Area, Fit, Placement, ViewMode};
use super::viewer::editing::EditMessage;
use super::viewer::{LivePlace, PdfMessage, PdfViewer, Request, Zoom};

mod bookmark_changes;
mod bookmarks_ui;
mod contents;
mod context_menu;
mod linked;
mod paired;
pub use paired::{Comparison, PaneAction};
mod drag_ui;
pub use drag_ui::{
    ADD_TITLE, CardLook, DropPlace, DropTarget, Fade, JOIN_HINT, JOIN_LINE, JOIN_LINES, JOIN_TITLE,
    JOIN_TITLES, MenuPlace, NEW_WINDOW_HINT, NEW_WINDOW_LINE, NEW_WINDOW_TITLE, OutgoingPages,
    PAGES_REVEAL_WIDTH, PastePlace, SidebarStamp, WindowCards, drop_card_bounds, join_card,
    join_card_bounds, join_overlay, new_window_overlay,
};
mod laser_ui;
mod leaving;
use crate::ui::reading::frame::SIDEBAR_DIVIDER;
pub use crate::ui::reading::laser;
use crate::ui::reading::reading_scroll;
pub use leaving::DocumentCopy;
pub(super) mod markup_ui;
pub use markup_ui::{ColorPalette, ColorPrefs, IMAGE_MARKUP_BAR_HEIGHT};
pub mod ask;
#[cfg(test)]
mod highlight_replay_tests;
mod note_folders_ui;
mod note_rows;
mod page_editor;
mod pages_ui;
#[cfg(test)]
mod place_tests;
mod reading_bar;
mod results;
mod sharpen;
pub use markup_ui::favorites::FavoriteEvent;
pub use reading_bar::arranging::ToolbarSettings;
pub use reading_bar::wide_bar_fits;
mod siblings;
mod sidebar_cards;
mod sidebar_clear;
pub use siblings::TabChanges;
mod thumbnail_ghost;
use reading_bar::customize::Customizing;
pub use reading_bar::customize::{
    Customize, FullLayout as FullScreenBarLayout, Layout as ReadingBarLayout,
};
#[cfg(test)]
mod page_safety_tests;
#[cfg(test)]
mod save_tests;
mod tips;
use crate::bg::spawn;
use crate::i18n::Describe;
use crate::portal;
use crate::shortcuts::Action;
use crate::ui::button::Kind;
use crate::ui::component::{self, Backdrop};
pub use crate::ui::reading::actions::PageAction;
use crate::ui::resize::{self, Drag, Width};
use crate::ui::{self, Icon, Type, icon, style};
pub use markup_ui::{LoadedSignature, Menu, SignatureTab};
pub use pages_ui::ExportMessage;
pub use tips::sheet as tips_sheet;

const SIDEBAR_WIDTH: Width = Width::new(232.0, 216.0, 480.0);
/// Space each side of the thumbnail list.
const THUMBNAIL_MARGIN: f32 = 16.0;
/// Sidebar width not taken by a thumbnail: the divider, the list's margins
/// and the selection ring's frame. The scroll bar floats over the list and
/// takes none. Any less squeezes a thumbnail narrower than its height,
/// with bands above and below its page.
const THUMBNAIL_INSET: f32 = SIDEBAR_DIVIDER + 2.0 * THUMBNAIL_MARGIN + 2.0 * style::THUMBNAIL_RING;
const THUMBNAIL_SPACING: f32 = 41.0;
/// Space before the actual paper in each thumbnail row.
const THUMBNAIL_LEAD: f32 = 7.0;
const LINE_SCROLL: f32 = 48.0;
/// Quiet time after an edit before the document is written.
const AUTOSAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(1500);
/// How long Return in the name popover waits for saves/exports to settle before
/// reporting "Still saving. Try again in a moment.".
const RENAME_SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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
fn render_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(2, |count| count.get().saturating_sub(RENDER_CORES_LEFT))
        .clamp(1, RENDER_THREADS_MAX)
}

/// Cores left for the interface, the document threads and the system.
const RENDER_CORES_LEFT: usize = 4;
/// Chosen by measuring on a recent Apple Silicon Mac; see `crates/prev-speed`.
const RENDER_THREADS_MAX: usize = 14;

/// The smallest a document window gets: room for the PDF toolbar's
/// "More" button whole, with floating bars too, which keep a margin and a
/// padding on each side.
pub const MIN_WINDOW: iced::Size = iced::Size::new(420.0, 320.0);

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
    Failed(ui::reading::folder::Trouble),
}

#[derive(Debug, Clone)]
pub enum RevertMessage {
    Open,
    Listed(Vec<prev_store::versions::Version>),
    Ask(prev_store::versions::Version),
    /// Back out of the question, then of the list.
    Cancel,
    Confirm,
    Done(Result<(), String>),
}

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
    PillLookUp,
    ContextMenu {
        x: f32,
        y: f32,
    },
    SplitImageContext {
        x: f32,
        y: f32,
    },
    ContextPageReady(Box<sharpen::ContextPage>),
    FigureCopied(
        prev_pdf::worker::Ticket,
        u64,
        usize,
        Vec<prev_pdf::sharpen::Enhancement>,
        Result<crate::paste::FigureData, String>,
    ),
    Sharpened(
        prev_pdf::worker::Ticket,
        u64,
        prev_pdf::sharpen::Enhancements,
        Result<(), String>,
    ),
    Sharpen(sharpen::Step),
    EnhancedTarget(
        prev_pdf::worker::Ticket,
        u64,
        Result<Option<PathBuf>, String>,
    ),
    AskReady(Box<ask::Capture>, Result<crate::ask::Draft, String>),
    /// A command chosen from the open right-click menu.
    ContextPick(super::context_macos::MenuPick),
    /// The right-click menu closes without a command.
    ContextClose,
    /// A flyout's departure can close only the row that opened it.
    ContextDrill {
        index: usize,
        open: bool,
    },
    CopyNoteText(String),
    RevealInFinder,
    /// File ▸ Revert To.
    Revert(RevertMessage),
    ShowShareMenu,
    PastedOnPage(drag_ui::ImageDrop, u64, Result<crate::paste::Clip, String>),
    OpenReadingAssistant,
    ReadingBarPressed,
    /// A right-click on a sidebar row, a bookmark, a folder or a toolbar,
    /// at a window point.
    SidebarContext(ContextTarget, iced::Point),
    Customize(Customize),
    ToolbarChanged(Box<ToolbarSettings>),
    Favorite(FavoriteEvent),
    MainMarkupOption(prev_store::settings::MarkupItem, Menu, bool),
    ToolbarMenu(Bar, Option<Menu>, bool),
    ReadingBarChanged(ReadingBarLayout),
    ColorPrefsChanged(ColorPrefs),
    OpenColorPicker(ColorPalette, prev_pdf::annotation::Rgb),
    ColorPickerAction(crate::ui::color_picker::Action),
    ColorEyedropperPicked(Option<[u8; 3]>),
    MarkupSwatchClicked(ColorPalette, usize, prev_pdf::annotation::Rgb),
    MarkupOption(prev_store::settings::MarkupItem, Menu, bool),
    MarkupExtras(crate::ui::reading::cascade::Event<Menu>),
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
    ReadingShortcut(Action),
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
    ToggleNamePopover,
    CloseNamePopover,
    NamePopoverInput(String),
    RenameSubmitted,
    RenameWaitOver(u64),
    Renamed(Result<prev_pdf::worker::RenameMove, prev_pdf::engine::Error>),
    ShowSidebar(Option<Sidebar>),
    CloseResults,
    ResultsScrolled(Viewport),
    RailScrolled(Sidebar, f32),
    ThumbnailsScrolled(Viewport),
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
    SearchDropdown(bool),
    FoldFindField,
    ClearSearch,
    Tips(bool),
    MoreTips(bool),
    ModeSelected(ModeChoice),
    ToggleBookmark(usize),
    ClearBookmarks,
    RenameBookmark(usize),
    BookmarkTitleChanged(String),
    SaveBookmarkTitle,
    BookmarkTitleLoaded(usize, prev_pdf::worker::Ticket, String),
    OutlineLoaded(u64, u64, Vec<OutlineItem>),
    ToggleOutline(Vec<usize>),
    Print,
    /// A copy of the document as shown, edits included, written to a
    /// private file for printing; the file goes when the message does.
    PrintReady(
        Result<Arc<tempfile::TempPath>, String>,
        super::arrivals::Arrival,
    ),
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
        id: String,
        color: prev_pdf::annotation::Rgb,
        ticket: u64,
        annotation: Option<Box<prev_pdf::annotation::Annotation>>,
    },
    OpenNoteCustomColor(usize, String, prev_pdf::annotation::Rgb),
    NoteCustomColorAction(crate::ui::color_picker::Action),
    DeleteNote(usize, String),
    ClearNotes,
    ConfirmClearNotes(
        u64,
        u64,
        Result<prev_pdf::worker::DocumentAnnotations, String>,
    ),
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
    PagesCopied(usize, Result<Arc<Vec<u8>>, String>),
    InsertChosen(Result<Vec<PathBuf>, String>),
    InsertRead(u64, Result<Vec<Vec<u8>>, String>),
    /// None of the files dropped at the gap kept under this number has pages,
    /// or no gap could be kept for those that do.
    NothingToInsert(Option<u64>),
    /// Dropped files that do not go in here, for the app to open.
    OpenDropped(Vec<PathBuf>, crate::pdf::arrivals::Arrival),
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
    AnnotationRendered(
        Result<prev_pdf::engine::Bitmap, String>,
        usize,
        Box<SidebarStamp>,
        bool,
        super::arrivals::Arrival,
    ),
    SidebarSaved(Box<SidebarStamp>),
    ApplyRedactions,
    ApplyConfirmedRedactions(u64),
    /// Opens the settings window; the app handles it.
    OpenSettings,
    /// The More menu's Start Screen row; the app shows Start.
    StartScreen,
    /// Closing after a save; the app handles it.
    CloseWindow,
    /// What waits for something on its way has waited long enough to ask.
    ArrivalLate,
    /// Go on without it, or stop what waits.
    AnswerLate(bool),
    /// A message from the app's panel in this window's side, which the
    /// app takes back.
    Side(crate::ui::Outside),
    ToggleInspector,
    MetadataLoaded(u64, prev_pdf::engine::Metadata),
    /// What the clipboard held, and where Paste was pressed.
    Pasted(drag_ui::PastePlace, Result<crate::paste::Clip, String>),
    /// Paste with files copied in Finder: where a picture would go, and
    /// where a right-click was. The app offers what to do with them.
    PasteFiles(
        crate::paste::CopiedFiles,
        drag_ui::MenuPlace,
        Option<iced::Point>,
    ),
    ImageStamp(drag_ui::ImageDrop, u64, Result<crate::paste::Clip, String>),
    /// Text read from the clipboard.
    PastedText(drag_ui::PastePlace, Option<String>),
    /// An area dragged out of the document, rendered and packed.
    AreaDragReady(u64, Result<drag_ui::AreaPicture, String>),
    /// Pages dragged out of the window, as a PDF.
    PagesDragReady(Vec<usize>, Result<drag_ui::PagesDragFile, String>),
    /// An image file dropped on a page, decoded, and where it goes.
    DroppedImage(Option<prev_pdf::engine::Bitmap>, drag_ui::ImageDrop),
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
#[derive(Debug, Clone)]
pub enum Effect {
    EnterFullscreen,
    LeaveFullscreen,
    ToSidebar(prev_pdf::engine::Bitmap, Option<Box<SidebarStamp>>),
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

use crate::ui::reading::rename::RenameController;
pub use crate::ui::reading::rename::RenamePhase;

pub(super) fn search_status(search: &crate::pdf::viewer::SearchState) -> String {
    // Running Find again after a page edit: keep showing the match that
    // was current until it is back.
    if let Some((current, total)) = search.held_count() {
        return crate::fl!("pdf-search-match", current = current, total = total);
    }
    let total = search.matches.len();
    let current = search.current.map_or(0, |i| i + 1);
    if let Some((done, pages)) = search.ocr_scanning {
        if total == 0 {
            if done == 0 {
                // Still waiting for the first page's picture to be read.
                return crate::fl!("pdf-searching");
            }
            // "Searching page 3 of 12…": says which scanned page is being
            // read, so it is never taken for a match count like "3 of 12".
            return crate::fl!("pdf-searching-page", page = done, pages = pages);
        }
        return crate::fl!("pdf-search-match-more", current = current, total = total);
    }
    let unread = search.unread.len();
    match (total, search.finished) {
        (0, true) if unread == 1 => "Couldn’t read 1 page".into(),
        (0, true) if unread > 1 => format!("Couldn’t read {unread} pages"),
        (0, true) => crate::fl!("reading-no-matches"),
        (0, false) => crate::fl!("pdf-searching"),
        // A page that could not be read may hold more of them.
        (_, true) if unread == 0 => {
            crate::fl!("pdf-search-match", current = current, total = total)
        }
        _ => crate::fl!("pdf-search-match-more", current = current, total = total),
    }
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

/// A folder step carries a tool, never a selection, draft or clipboard action.
#[derive(Clone, Copy, Debug)]
pub struct StepTool {
    pub hand: bool,
    pub markup: bool,
    pub tool: super::markup::Tool,
}

impl StepTool {
    pub fn pointer(hand: bool) -> Self {
        Self {
            hand,
            markup: false,
            tool: super::markup::Tool::Select,
        }
    }
}

pub struct PdfWindow {
    pending_tool: Option<StepTool>,
    shell: crate::ui::reading::shell::ReaderShell<Option<Bar>>,
    restore_place: Option<prev_store::places::Place>,
    /// Settings → Reading's Default Paper and PDF Page Layout, for a file
    /// opened fresh.
    fresh_paper: PaperMode,
    fresh_layout: ViewMode,
    sidebar_place: SidebarPlace,
    pub path: PathBuf,
    state: State,
    sidebar: Option<Sidebar>,
    sidebar_width: Width,
    results: results::Results,
    canvas_id: Id,
    search_id: Id,
    search_focused: bool,
    search_compact: std::cell::Cell<bool>,
    search_open: std::cell::Cell<bool>,
    tips_body_height: std::cell::Cell<f32>,
    reading_bar: ReadingBarLayout,
    full_screen_bar: FullScreenBarLayout,
    customizing: Option<Customizing>,
    markup_layout: prev_store::settings::MarkupBar,
    /// The favorite editor is a subview of Customize Toolbar.
    markup_customizing: Option<markup_ui::favorites::Draft>,
    toolbar_favorites: Vec<prev_store::settings::Favorite>,
    feedback_favorite: Option<u32>,
    strip_laser_options: bool,
    main_markup_anchor: bool,
    markup_option_anchor: Option<prev_store::settings::MarkupItem>,
    markup_option_in_more: bool,
    markup_extras: crate::ui::reading::cascade::Cascade<Menu>,
    /// The Sharpen panel takes the place of the open ⋯ menu.
    sharpen: Option<sharpen::Open>,
    /// The page, pictures, pane and strength chosen while the last choice was
    /// still being checked.
    next_sharpening: Option<(
        usize,
        Vec<prev_pdf::sharpen::ImageId>,
        bool,
        prev_pdf::sharpen::Settings,
    )>,
    /// Sharpening every scanned page, one after another.
    scans: Option<sharpen::Scans>,
    /// Set when an Escape keypress is handled directly by a widget binding
    /// (such as committing a note edit), so the paired `Message::EscapeCaptured`
    /// from the same physical keypress does not fire a second Escape action.
    escape_handled: bool,
    /// The Hand that the Note tool replaced, to bring back when it is turned
    /// off. `None` while any other tool is in use.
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
    bookmarks: std::rc::Rc<std::cell::RefCell<bookmark_changes::Bookmarks>>,
    /// The last notice about them, which the next change that is kept ends.
    bookmarks_told: Option<String>,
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
    redaction_marks: usize,
    note_folders: Vec<prev_store::note_folders::NoteFolder>,
    editing_note_folder: Option<(u64, String)>,
    note_folder_input_id: Id,
    note_drag: Option<note_folders_ui::NoteDrag>,
    bookmark_input_id: Id,
    viewer_generation: u64,
    outline_loaded: bool,
    outline_revision: u64,
    collapsed_outline: std::collections::HashSet<Vec<usize>>,
    contents_fits: contents::Fits,
    effects: Vec<Effect>,
    save_generation: u64,
    saved_generation: u64,
    /// Latest `viewer.edits_sent()` count already covered by a completed save
    /// queued behind those edits on the document thread.
    edits_covered_by_save: u64,
    original_kept: bool,
    /// File ▸ Revert To's sheet, and the version it asks about.
    revert: Option<ui::reading::versions::Sheet>,
    revert_to: Option<prev_store::versions::Version>,
    /// Previous file paths whose version history could not be relocated on
    /// rename, kept so redaction still forgets them once storage recovers.
    unrelocated_version_paths: Vec<PathBuf>,
    /// Notice held until the validated redacted PDF is actually written on disk.
    pending_redaction_notice: Option<(u64, String)>,
    /// On-disk identity recorded when the document opened and refreshed after
    /// each successful save or rename.
    last_known_stamp: Option<prev_pdf::worker::FileStamp>,
    /// Saves asked of the document thread whose answer has not come.
    saves_running: usize,
    /// Exports whose result the window has yet to receive.
    exports_running: usize,
    /// Print copies being made, until the print panel has them.
    printing: super::arrivals::Arrivals,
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
    warned_missing_symbol: bool,
    markup_bar: bool,
    /// Whether the window's tab row shows under the reading bar
    /// as drawn last, so Search keeps its match count off that row.
    tab_row: std::cell::Cell<bool>,
    menu: Option<Menu>,
    page_tools_pinned: bool,
    /// Set by the app after each change; read by `…` ▸ Split View.
    pub pairing: Pairing,
    name_popover_id: Id,
    name_popover: Option<RenameController>,
    expanded_bar_shown: std::cell::Cell<bool>,
    more_tools: reading_bar::MoreTools,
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
    /// Latest accepted color ticket per `(page, annotation_id)`, and whether
    /// a page change since then calls for reading the note again.
    latest_note_color: std::collections::HashMap<(usize, String), (u64, bool)>,
    /// Flush save requested while unloaded-page note color changes were pending.
    pending_save_after_note_colors: bool,
    /// Prints, exports and copies waiting for something on its way.
    leaving: Vec<leaving::Leaving>,
    /// The question whether to go on without it, and since when it stands.
    late: Option<(leaving::Late, std::time::Instant)>,
    /// The answer for closing. Everything else is still written first.
    closes_without: bool,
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
    /// Where among the pages the pointer is over the thumbnails, while it
    /// is; or, for an image's markup, `Some` while it is over the image
    /// window's sidebar.
    pointer_over_sidebar: Option<usize>,
    /// Whether the pointer is over the window, for floating toolbars.
    pointer_inside: bool,
    /// The inspector panel, with the document information once loaded.
    inspector: Option<Option<prev_pdf::engine::Metadata>>,
    inspector_width: Width,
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
    /// Pages being dragged out of any view of this document, shared by them all.
    outgoing_pages: std::rc::Rc<std::cell::RefCell<Option<drag_ui::OutgoingPages>>>,
    pages_leaving: usize,
    /// A drag started since the app last asked.
    drag_started: bool,
    /// The drag out being prepared. A release makes it out of date.
    drag_ticket: u64,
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
    /// One continuous hold at the same edge of the Pages sidebar.
    thumb_scroll_hold: Option<drag_ui::EdgeHold>,
    /// Sidebar state before a drag over the left edge temporarily opened
    /// `Sidebar::Thumbnails`, restored if the drag leaves or cancels.
    drag_prev_sidebar: Option<Option<Sidebar>>,
    /// Active file drag hovering over the PDF canvas (Two-Card Drop Overlay).
    canvas_drop_hover: Option<drag_ui::CanvasDropHover>,
    /// Measured rectangle of the rendered left ("Add to This PDF") drop card.
    add_drop_card_bounds: std::cell::Cell<iced::Rectangle>,
    /// Measured rectangle of the Open in New Tab card when it shows alone
    /// (a window of several PDFs).
    open_drop_card_bounds: std::cell::Cell<iced::Rectangle>,
    /// The cards a Cove window over the pages brings up;
    /// `None` for files from Finder, which bring both.
    drop_cards: Option<drag_ui::WindowCards>,
    /// Why the file dragged over cannot be added here, in a few words.
    drop_refused: Option<&'static str>,
    /// Where that window's pointer is over this one.
    drop_pointer: Option<(f32, f32)>,
    /// Cards a Cove window brought up, the pointer yet to settle on one
    ///: none is chosen, and letting go only moves it.
    drop_unchosen: bool,
    /// How far the pointer has come to rest on the card under it, 0 to 1
    ///: the card comes up in the accent as it does.
    drop_settle: f32,
    /// How the cards a Cove window brought up came in, and how the last
    /// ones go.
    drop_fade_in: Option<drag_ui::Fade>,
    drop_leaving: Option<(
        drag_ui::CanvasDropHover,
        Option<drag_ui::WindowCards>,
        drag_ui::Fade,
    )>,
    /// Whether they step aside for a split spot.
    drop_cards_aside: std::cell::Cell<bool>,
    live_text_enabled: bool,
    selection_pill_enabled: bool,
    pill_dismissed: bool,
    menu_request: u64,
    /// The open right-click menu.
    context: Option<Box<context_menu::OpenMenu>>,
    pill_copied: bool,
    pill_copy_ticket: u64,
    /// Monotonic id guarding in-flight live reloads against stale replies.
    live_reload_generation: u64,
    /// Pending background reload handle and saved reading position.
    live_reload_pending: Option<(u64, DocumentHandle, LiveReloadPlace)>,
    /// A changed file that could not be shown. It is not opened again until
    /// it changes once more.
    live_reload_refused: Option<FileStamp>,
    /// The change of the file a notice was last shown for.
    live_reload_told: Option<FileStamp>,
    /// Another tab is editing, saving, reloading, or waiting on an operation
    /// that must still refer to this version of the file.
    peer_blocks_reload: bool,
    peer_saving: bool,
    reloaded_from: Option<DocumentHandle>,
    /// Optional secondary pane showing the same PDF at an independent page/zoom.
    split_viewer: Option<Box<PdfViewer>>,
    copy_from_split: bool,
    split_canvas_id: Id,
    split_canvas_bounds: std::cell::Cell<iced::Rectangle>,
    width_margins: prev_store::settings::WidthMargins,
}

crate::ui::reading::shell::reader_shell!(PdfWindow, Option<Bar>, split_view_active);

#[derive(Debug, Clone, Copy)]
struct LiveReloadPlace {
    at: LivePlace,
    /// Cove itself put the new file there, for Revert To.
    reverted: bool,
    /// The file as it was when its opening began.
    file: Option<FileStamp>,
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

#[cfg(test)]
pub(super) mod tests;
