//! A window showing one image, or several with a thumbnail sidebar, with
//! Preview's editing tools.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::{column, row};
use bytes::Bytes;
use iced::advanced::image::Allocation;
use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::image::Handle;
use iced::widget::scrollable::{self, Direction};
use iced::widget::{
    Id, container, mouse_area, operation, scrollable as scroll, slider, space, toggler,
};
use iced::{Center, Element, Fill, Padding, Task};
use prev_image::ImageFormat;
use prev_image::decode::{Frame, decode_file};
use prev_image::edit::{ColorAdjust, Operation};
use prev_image::encode::SaveFormat;
use prev_image::metadata::{self, Details};
use prev_image::svg::Svg;
use prev_store::versions::{self, Version, VersionStore};

use super::canvas::{CanvasEvent, ImageCanvas, Selection, SvgTileDraw};
use super::editor::{self, Editor, spawn};
use super::view::{self, Fit, Placement, ZOOM_STEP};
use crate::dialog;
use crate::i18n::Describe;
use crate::pdf::viewer::editing::EditMessage;
use crate::pdf::viewer::{PdfMessage, Zoom};
use crate::pdf::window::{self as pdf_window, PdfWindow};
use crate::shortcuts::Action;
use crate::ui::button::Kind;
use crate::ui::component::{self, Backdrop};
use crate::ui::reading::{self as reading, document as reader};
use crate::ui::resize::{Drag, Width};
use crate::ui::{self, Icon, Type, icon, style};

mod chrome;
mod dnd;
mod early;
mod folder;
mod markup;
mod siblings;

pub use chrome::Backdrop as CanvasBackdrop;
pub use folder::image_source_by_extension;

const THUMBNAIL_SIZE: u32 = 480;
const SIDEBAR_WIDTH: Width = Width::new(132., 132., 132.);
/// Space around a sidebar thumbnail: list padding and the frame.
const KEEP_AROUND: usize = 1;
/// Neighbors kept ready as screen-fitted GPU textures in the travel direction
/// (`3 ahead, 1 behind`) for single-frame, zero-blur arrow-key switching.
const FITTED_AHEAD: usize = 3;
const FITTED_BEHIND: usize = 1;
const MAX_CONCURRENT_FITTED: usize = 2;
const MAX_THUMBNAILS: usize = 6;
/// Animation frames kept on the GPU ahead of the one showing. iced draws
/// nothing the first time it meets an image, so a frame shows only once it
/// is uploaded; uploading every frame of a long animation would take too
/// much memory.
const FRAMES_AHEAD: usize = 4;
/// Quiet time after an edit before it is written to disk.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(1200);
/// The longest side, in pixels, an SVG drawing is drawn at to print.
const PRINTED_SVG_SIDE: f32 = 8192.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Raster(ImageFormat),
    Svg,
}

/// The image a window shows, as agents read it.
pub struct ShownImage {
    /// Its place in the window's "1 of N" order, from 0, the numbering
    /// `index_at` takes.
    pub index: usize,
    pub count: usize,
    pub width: u32,
    pub height: u32,
    /// Frames of an animation, 1 for a still image.
    pub frames: usize,
    pub pixels: Pixels,
}

/// An image's pixels, ready to draw at any size.
#[derive(Clone)]
pub enum Pixels {
    /// The first frame, with the window's edits.
    Raster(Arc<Frame>),
    /// Edits still being drawn: the work that draws them, once, and the
    /// size they come out at.
    Edits(Arc<std::sync::Mutex<Option<DrawEdits>>>, (u32, u32)),
    Svg(Svg),
}

/// Draws an image with its edits.
type DrawEdits = Box<dyn FnOnce() -> Frame + Send>;

impl Pixels {
    /// The pixels, scaled down to fit `max_side` if they are larger.
    /// Slow: call it off the interface thread.
    pub fn draw(&self, max_side: Option<u32>) -> Result<Frame, String> {
        let fit = |width: f32, height: f32| {
            max_side.map_or(1.0, |side| (side as f32 / width.max(height)).min(1.0))
        };
        match self {
            Pixels::Svg(svg) => {
                let (width, height) = svg.size();
                svg.render(fit(width, height))
                    .map_err(|error| error.describe())
            }
            Pixels::Edits(draw, _) => {
                let draw = draw
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
                    .ok_or("the edits were drawn already")?;
                Pixels::Raster(Arc::new(draw())).draw(max_side)
            }
            Pixels::Raster(frame) => {
                let scale = fit(frame.width as f32, frame.height as f32);
                if scale >= 1.0 {
                    return Ok(Frame::clone(frame));
                }
                let image =
                    ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels.clone())
                        .ok_or("the image's pixels are incomplete")?;
                let width = ((frame.width as f32 * scale).round() as u32).max(1);
                let height = ((frame.height as f32 * scale).round() as u32).max(1);
                let small = ::image::imageops::resize(
                    &image,
                    width,
                    height,
                    ::image::imageops::FilterType::Triangle,
                );
                Ok(Frame {
                    width,
                    height,
                    pixels: small.into_raw(),
                    delay: Duration::ZERO,
                })
            }
        }
    }
}

/// A decoded image, ready to show.
#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub width: u32,
    pub height: u32,
    /// Raster frames with their delays; empty for SVG.
    frames: Vec<(Handle, Duration)>,
    /// First frame pixels, for editing and making downscaled copies.
    full: Option<Bytes>,
    svg: Option<Svg>,
    /// Exact UTF-8 source captured at load time for `Copy SVG Source`, so
    /// copying never reads a later on-disk replacement.
    svg_source: Option<Arc<String>>,
    /// Perceived brightness (`0.0..=1.0`) of an SVG's ink for automatic
    /// backdrop contrast and JPEG matte choice.
    svg_ink_luminance: Option<f32>,
    /// The SVG covers its own canvas with an opaque background.
    svg_paints_background: bool,
    thumbnail: Handle,
    /// A downscaled copy made from `full` with the decode, and its level.
    reduced: Option<(u32, Handle)>,
    transparent: bool,
    revision: Option<editor::Revision>,
}

impl LoadedImage {
    pub fn session_identity(&self) -> Option<prev_store::atomic::FileIdentity> {
        self.revision.as_ref()?.snapshot()
    }
}

enum ItemState {
    Waiting,
    Loading,
    Loaded(Box<Shown>),
    Failed(String),
}

/// A viewport-cropped Retina SVG tile held on the GPU.
struct SvgTile {
    scale: f32,
    origin_px: (i32, i32),
    size_px: (u32, u32),
    allocation: Allocation,
}

struct Shown {
    image: LoadedImage,
    /// Downscaled copies by divisor, held on the GPU.
    levels: HashMap<u32, Allocation>,
    levels_pending: HashSet<u32>,
    /// Tier-1 whole-artboard SVG render and the scale it was made at.
    render: Option<(f32, Allocation)>,
    render_pending: Option<f32>,
    /// Monotonic request counter so stale SVG base renders never overwrite newer ones.
    svg_req: u64,
    /// Tier-2 viewport-cropped Retina SVG tile for crisp deep zoom.
    svg_tile: [Option<SvgTile>; 2],
    svg_tile_req: [u64; 2],
    svg_tile_pending: [bool; 2],
    editor: Option<Editor>,
    /// Latest quick preview of the edits and its generation.
    preview: Option<(u64, Allocation)>,
    /// Keeps the edited full image on the GPU while it is shown.
    full_allocation: Option<Allocation>,
    preview_running: bool,
    preview_wanted: bool,
    /// Generation of the edits shown in `image`.
    shown_generation: u64,
    /// Animation frames on the GPU, by frame number, and those on their way.
    frame_allocations: HashMap<usize, Allocation>,
    frames_pending: HashSet<usize>,
    /// The full-size edited image, for saving and exporting.
    edited: Option<Arc<Frame>>,
    /// Generation of the edits in `edited`.
    kept_generation: u64,
    /// A validated copy for formats the app cannot save in place.
    exported_generation: u64,
    /// A downscaled copy made from the decode's own pixels with it, and
    /// its level, shown until that level is on the GPU.
    reduced: Option<(u32, Handle)>,
    /// Generation of the edits a full-size render was started for and
    /// has not come back from.
    full_rendering: Option<u64>,
}

impl Shown {
    fn discard_svg_tile(&mut self, slot: usize) {
        self.svg_tile[slot] = None;
        if std::mem::take(&mut self.svg_tile_pending[slot]) {
            self.svg_tile_req[slot] = self.svg_tile_req[slot].wrapping_add(1);
        }
    }

    fn new(image: LoadedImage) -> Self {
        Self {
            image,
            levels: HashMap::new(),
            levels_pending: HashSet::new(),
            render: None,
            render_pending: None,
            svg_req: 0,
            svg_tile: [None, None],
            svg_tile_req: [0; 2],
            svg_tile_pending: [false; 2],
            editor: None,
            preview: None,
            full_allocation: None,
            preview_running: false,
            preview_wanted: false,
            shown_generation: 0,
            edited: None,
            kept_generation: 0,
            exported_generation: 0,
            full_rendering: None,
            frame_allocations: HashMap::new(),
            frames_pending: HashSet::new(),
            reduced: None,
        }
    }

    fn is_editable(&self) -> bool {
        self.image.svg.is_none() && self.image.frames.len() == 1 && self.image.full.is_some()
    }

    /// The image as currently edited, or the original.
    fn current_frame(&self) -> Option<Arc<Frame>> {
        if let Some(edited) = &self.edited {
            return Some(Arc::clone(edited));
        }
        let full = self.image.full.as_ref()?;
        Some(Arc::new(Frame {
            width: self.image.width,
            height: self.image.height,
            pixels: full.to_vec(),
            delay: Duration::ZERO,
        }))
    }

    /// The image with every edit made so far, for export and print: the
    /// full-size image drawn for the latest edit or, while that is still
    /// being drawn, a job that draws it from the edits.
    fn latest_frame(&self) -> Option<LatestFrame> {
        if let Some(editor) = self
            .editor
            .as_ref()
            .filter(|editor| editor.generation != self.kept_generation)
        {
            return Some(LatestFrame::Draw(Box::new(editor.render_full())));
        }
        self.current_frame().map(LatestFrame::Drawn)
    }
}

/// An image for export or print: drawn already, or drawn when needed.
enum LatestFrame {
    Drawn(Arc<Frame>),
    Draw(Box<dyn FnOnce() -> Frame + Send>),
}

impl LatestFrame {
    /// The image, drawn now if need be; off the interface's thread.
    fn draw(self) -> Arc<Frame> {
        match self {
            LatestFrame::Drawn(frame) => frame,
            LatestFrame::Draw(job) => Arc::new(job()),
        }
    }
}

/// A screen-sized copy of a neighbor photo, pre-decoded and uploaded to the
/// GPU ahead of arrow-key navigation so swapping takes a single frame with
/// zero blurry redraw delay.
struct Fitted {
    handle: Handle,
    allocation: Option<Allocation>,
    target_px: u32,
    revision: Option<editor::Revision>,
}

/// Decoded fitted-neighbor payload returned from a background worker.
#[derive(Debug, Clone)]
pub struct FittedPayload {
    handle: Handle,
    thumbnail: Option<Handle>,
    size: (u32, u32),
    revision: Option<editor::Revision>,
}

struct Item {
    path: PathBuf,
    source: Source,
    state: ItemState,
    thumbnail: Option<Handle>,
    size: Option<(u32, u32)>,
    markup: Option<Markup>,
    /// The markup's page is being made.
    markup_starting: bool,
    /// Making the markup has taken longer than [`markup::SLOW`], so the bar
    /// says the photo is being prepared.
    markup_slow: bool,
    /// What to do once the markup opens.
    on_open: Option<dnd::OnOpen>,
    /// The Mac photo engine's copy, shown while the image decodes.
    early: Option<early::Early>,
    /// Screen-fitted pre-decoded copy and GPU allocation for instant flipping.
    fitted: Option<Fitted>,
    /// Load id and file identity for which fitted neighbor prefetch failed, so
    /// corrupt neighbors are not retried in a tight loop while replaced files
    /// recover automatically.
    fitted_failed: Option<(u64, Option<prev_store::atomic::FileIdentity>)>,
    /// The photo engine was asked for this image's thumbnail.
    early_tried: bool,
    /// The thumbnail is the photo engine's, not yet prev's own.
    thumbnail_early: bool,
    /// The latest load of this image; results of older ones are dropped.
    load: u64,
    /// Counts saved metadata edits and version restores for Share validation.
    metadata_revision: u64,
    /// Last verified disk revision for this item, used when reloading an
    /// unloaded thumbnail for a bound filmstrip edit.
    known_revision: Option<editor::Revision>,
    /// The last pixel save for this photo failed.
    save_failed: bool,
    /// A restored entry is a label only until its own decode is verified.
    /// Leave it blocked on failure, even when a neighbor loaded successfully.
    awaiting_restore: bool,
    /// A revert replaced the file. Wait for its new pixels before accepting edits.
    reloading_after_revert: bool,
    /// Explicitly opened or visited by the user (unvisited folder siblings
    /// stay out of already-open lookups and session restore); cleared when
    /// the picture is moved to Trash.
    visited: bool,
}

/// A number for a new load of an image, never used before.
fn next_load() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LOADS: AtomicU64 = AtomicU64::new(1);
    LOADS.fetch_add(1, Ordering::Relaxed)
}

// Messages are cloneable. Only one delivery takes ownership of the temporary file.
type PendingMarkupFile = Arc<std::sync::Mutex<Option<tempfile::TempPath>>>;

/// Markup over an image: the PDF tools on a page made of it. Markup lives
/// only as long as the window; exporting draws it into the pixels.
struct Markup {
    window: Box<PdfWindow>,
    /// The PDF made of the image, deleted once open.
    file: Option<tempfile::TempPath>,
    /// Image pixels per page point.
    scale: f32,
    /// The markup's edit count when it was last exported.
    exported: u64,
    /// Number of marked-up exports currently in flight to disk.
    exporting: usize,
}

impl Markup {
    fn has_content(&self) -> bool {
        self.window.has_annotations()
            || self.window.has_unsaved_in_flight_edits()
            || self.window.is_typing()
    }

    /// Whether there are annotations, live typed edits, or an in-flight
    /// export that is not yet confirmed on disk.
    fn unexported(&self) -> bool {
        self.exporting > 0
            || (self.window.has_annotations() && self.window.edits() != self.exported)
            || self.window.has_unsaved_in_flight_edits()
            || self.window.is_typing()
    }
}

/// What to do about markup that would be lost by closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    Cancel,
    Discard,
    Export,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    AdjustColor,
    AdjustSize,
    Inspector,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    Sharpen,
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
    Crop,
    Undo,
    Redo,
    /// A slider moved: preview only.
    Color(ColorAdjust),
    /// A slider was released: render in full.
    ColorCommitted,
    ResetColor,
    ApplySize,
    /// An edit an agent asks for, made as the toolbar makes its own.
    Apply(Operation),
}

#[derive(Debug, Clone)]
pub enum Message {
    Reading(crate::ui::reading::controls::Control),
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
    #[cfg(target_os = "macos")]
    OpenReadingAssistant,
    /// A message from the app's panel in this window's side, which the
    /// app takes back.
    Side(crate::ui::Outside),
    /// An image decoded, for its load (see [`next_load`]).
    Loaded(usize, u64, Result<LoadedImage, String>),
    /// The Mac photo engine's copy of an image, for its load: its
    /// thumbnail alone, or a screen-sized copy to show while it decodes.
    Early(usize, u64, bool, Option<early::EarlyImage>),
    /// Sibling images discovered asynchronously in a single photo's folder.
    FolderDiscovered(u64, Option<Vec<(PathBuf, Source)>>),
    /// A neighbor's screen-fitted copy finished decoding off-thread.
    FittedReady(usize, u64, u32, Option<FittedPayload>),
    /// A neighbor's screen-fitted copy finished uploading to the GPU.
    FittedAllocated(usize, u64, u32, Option<Allocation>),
    /// A downscaled copy, for its load and edit generation, and its level.
    LevelReady(usize, u64, u64, u32, Option<Handle>),
    LevelAllocated(usize, u64, u64, u32, Option<Allocation>),
    /// A downscaled copy the GPU had no room for, kept to draw as it is.
    LevelRefused(usize, u64, u64, u32, Handle),
    SvgRendered(usize, u64, u64, f32, Option<Handle>),
    SvgAllocated(usize, u64, u64, f32, Option<Allocation>),
    SvgTileRendered(
        usize,
        u64,
        bool,
        u64,
        f32,
        (i32, i32),
        (u32, u32),
        Result<Handle, String>,
    ),
    SvgTileAllocated(
        usize,
        u64,
        bool,
        u64,
        f32,
        (i32, i32),
        (u32, u32),
        Option<Allocation>,
    ),
    TogglePixelGrid,
    QuickExportSvg2x,
    ExportCustomWidth(String),
    ExportCustomHeight(String),
    ExportToggleLock,
    ExportBackground(&'static str),
    Canvas(CanvasEvent),
    Select(usize),
    ToggleSidebar,
    ZoomIn,
    ZoomOut,
    ActualSize,
    FitToWindow,
    /// Fill the window's width, as an agent asks; the toolbar has no
    /// button for it.
    FitWidth,
    /// A zoom, where 1.0 is actual size.
    ZoomTo(f32),
    /// Export the current image to a file, as an agent asks: the path,
    /// format, format choice and, for SVG drawings, scale.
    Exporting(PathBuf, SaveFormat, String, Option<f32>),
    Edit(Edit),
    PreviewRendered(usize, u64, u64, Option<Handle>),
    PreviewAllocated(usize, u64, u64, Option<Allocation>),
    FullRendered(usize, u64, u64, Arc<Frame>, Handle),
    FullAllocated(usize, u64, u64, Arc<Frame>, Option<Allocation>),
    /// An animation frame of an image is on the GPU.
    FrameAllocated(usize, u64, usize, Option<Allocation>),
    AutosaveDue(usize, u64),
    Saved(usize, u64, Result<(), String>),
    TogglePanel(Panel),
    ToggleSelecting,
    StartCrop,
    TogglePlayback,
    ApplyCrop,
    CancelCrop,
    Backdrop(chrome::Backdrop),
    Named(bool),
    #[cfg(target_os = "macos")]
    ImageNamed(String),
    #[cfg(target_os = "macos")]
    ImageRename,
    #[cfg(target_os = "macos")]
    ImageRenamed(usize, u64, prev_pdf::worker::RenameMove),
    #[cfg(target_os = "macos")]
    RevealFile,
    #[cfg(target_os = "macos")]
    Share,
    #[cfg(target_os = "macos")]
    SharePrepared(chrome::ShareOrigin, Result<chrome::ShareCopy, String>),
    #[cfg(target_os = "macos")]
    BarPressed,
    Tips(bool),
    CopyImage,
    Copied(Option<PathBuf>, Result<Frame, String>),
    CopySvg,
    DragTitle,
    TrashCurrent,
    /// ⌘⌫ on a photo: the app asks first, as the setting says, and then
    /// sends `TrashIfCurrent` (wish 173).
    AskTrash,
    /// Moves the photo shown to the Trash if it is still the file at this
    /// path: the one the person was asked about.
    TrashIfCurrent(PathBuf),
    Save,
    Context(Option<iced::Point>),
    FilmstripContext(Option<(usize, iced::Point)>),
    #[cfg(target_os = "macos")]
    FilmstripReveal(usize),
    FilmstripCopyImage(usize),
    FilmstripEdit(usize, Edit),
    AskRevert(Version),
    CancelRevert,
    SizeWidth(String),
    SizeHeight(String),
    KeepProportions(bool),
    InspectorLoaded(usize, Details, bool, Vec<Version>),
    KeywordsChanged(String),
    DescriptionChanged(String),
    SaveMetadata,
    RemoveLocation,
    MetadataSaved(u64, Result<(), String>),
    Revert(Version),
    Reverted(Result<(), String>),
    VersionRestored(usize, u64, Result<(), String>),
    Export,
    /// Choices in prev's export dialog, before the save dialog.
    ExportFormat(&'static str),
    ExportQuality(&'static str),
    ExportSize(&'static str),
    ExportChoose,
    ExportCancel,
    ExportAsIs,
    ExportChooseAgain,
    ExportTarget(Result<Option<dialog::SavedWithMenus>, String>),
    ExportTargetFor(usize, u64, Result<Option<dialog::SavedWithMenus>, String>),
    Exported(usize, Option<u64>, Result<PathBuf, String>),
    /// Opens or closes the export button's menu.
    ExportMenu(bool),
    /// Prints the image shown, as export would write it, and the result.
    Print,
    PrintFinished(Result<(), String>),
    DismissNotice,
    SidebarResized(Drag),
    PanelResized(Drag),
    ToggleOverflow,
    CloseOverflow,
    ToggleMarkup,
    /// Undoes the latest image edit, or markup change while there is markup.
    Undo,
    Redo,
    MarkupMade(usize, f32, Result<PendingMarkupFile, String>),
    /// [`markup::SLOW`] after Markup was turned on for the image at this
    /// index: if it is still being prepared, the bar says so.
    MarkupSlow(usize),
    Markup(usize, pdf_window::Message),
    MarkupExported(usize, u64, Option<u64>, Result<PathBuf, String>),
    Close(CloseChoice),
    /// The answer to closing with edits prev could not write.
    Unsaved(pdf_window::UnsavedChoice),
    SidebarPressed(usize),
    SidebarMoved(iced::Point),
    SidebarReleased,
    /// A picture from the markup was saved to join the images.
    PictureSaved(Option<PathBuf>),
    /// Toggles same-document Photo/SVG Split View in the current orientation.
    ToggleSplitView,
    LinkScrolling,
    /// Opens Split View in the chosen orientation, or closes it if already
    /// open in that exact orientation.
    ToggleSplitOrientation(prev_store::settings::SplitOrientation),
    /// Switches Split View between Side by Side (vertical) and Top & Bottom (horizontal).
    SetSplitOrientation(prev_store::settings::SplitOrientation),
    /// Dragging the divider between primary and split reference panes.
    SplitResized(Drag),
    /// Canvas events from the read-only Split View reference pane.
    SplitCanvas(CanvasEvent),
    /// Reading-side Notability-style Laser Pointer events (never mutates file).
    Laser(pdf_window::laser::Event),
    /// Periodic disk-change check for automatic live reload of clean Photos/SVGs.
    FileChangedOnDisk,
    /// Background reload for live file-watch completed.
    LiveReloaded(usize, u64, Result<LoadedImage, String>),
    /// Cascading `Open File` submenu events inside the `…` (More) menu.
    OpenMenu(crate::ui::reading::open_menu::OpenMenuEvent),
    /// Emitted when the user picks a recent file or Finder from `…` -> `Open File`.
    OpenFileRequest(crate::ui::reading::open_menu::OpenRequest),
}

/// Read-only secondary viewport for same-document Photo/SVG Split View.
struct SplitImagePane {
    fit: Fit,
    view: (f32, f32, f32, f32),
    scroll_id: Id,
}

impl SplitImagePane {
    fn placement(&self, size: (f32, f32)) -> Placement {
        let viewport = (self.view.2, self.view.3);
        let fit = if self.fit == Fit::Fit {
            ((viewport.0 - 48.).max(1.), (viewport.1 - 48.).max(1.))
        } else {
            viewport
        };
        view::place(size, view::resolve_zoom(self.fit, size, fit), viewport)
    }

    fn new(width: f32, height: f32) -> Self {
        Self {
            fit: Fit::Fit,
            view: (0.0, 0.0, width.max(160.0), height.max(160.0)),
            scroll_id: Id::unique(),
        }
    }
}

/// An export waiting for the user to confirm a name whose extension does
/// not match the chosen format.
/// What prev's export dialog asks: the format, the JPEG quality and, for
/// SVG drawings, the size.
#[derive(Debug, Clone)]
struct ExportChoice {
    format: String,
    quality: String,
    size: String,
    custom_width: String,
    custom_height: String,
    lock_aspect: bool,
    background: editor::SvgBackground,
    auto_black: bool,
    open: bool,
}

struct PendingExport {
    path: PathBuf,
    format: SaveFormat,
    format_choice: String,
    /// For SVG drawings: how many pixels per point of the drawing.
    scale: Option<f32>,
    /// For SVG Custom exports: exact target pixel dimensions.
    exact_size: Option<(u32, u32)>,
    /// For SVG exports: explicit background fill (or Transparent).
    svg_background: Option<editor::SvgBackground>,
}

/// Inspector contents for the current image.
struct Inspector {
    index: usize,
    details: Details,
    writable_xmp: bool,
    versions: Vec<Version>,
    keywords: String,
    description: String,
}

pub struct ImageWindow {
    items: Vec<Item>,
    shared_files: std::collections::BTreeMap<usize, crate::saving::SharedFile<()>>,
    first_visit: Option<usize>,
    order: Vec<usize>,
    current: usize,
    sidebar: bool,
    sidebar_width: Width,
    /// The toolbar's "More" menu is open.
    overflow_open: bool,
    export_menu: bool,
    /// Whether the pointer is over the window, for floating toolbars.
    pointer_inside: bool,
    fit: Fit,
    view: (f32, f32, f32, f32),
    device_scale: f32,
    canvas_id: Id,
    sidebar_id: Id,
    /// Where the picture's scroll bars are, and the split pane's, for the
    /// Laser to leave them to the pointer (wish #151).
    canvas_bars: pdf_window::laser::NotedBars,
    split_bars: pdf_window::laser::NotedBars,
    frame: usize,
    next_frame: Option<Instant>,
    panel: Option<Panel>,
    panel_width: Width,
    selecting: bool,
    cropping: bool,
    chrome: chrome::State,
    selection: Option<Selection>,
    color: ColorAdjust,
    size_input: (String, String),
    keep_proportions: bool,
    inspector: Option<Inspector>,
    /// Whether the app shows its assistant panel beside this window.
    assistant_shown: bool,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    pending_export: Option<PendingExport>,
    /// The export choices, kept for the next export from this window, and
    /// whether their dialog is showing.
    export_choice: Option<ExportChoice>,
    notice: Option<String>,
    /// Asking whether to close with markup not exported.
    close_prompt: bool,
    /// The window should close; the app does it.
    closing: bool,
    /// Pixel saves under way, with the exact operations handed to each writer.
    saves_running: Vec<(usize, u64, Vec<Operation>)>,
    /// Edits bound to the photo and disk revision at the time of the press.
    pending_edits: Vec<(usize, Edit, prev_store::atomic::FileIdentity)>,
    /// Metadata writes under way.
    metadata_running: usize,
    restoring: Option<(usize, u64)>,
    /// The notice a failed pixel save showed together with that photo's path,
    /// taken down only when that same photo saves cleanly (wish 208).
    save_failed_notice: Option<(PathBuf, String)>,
    /// The window is closing or prev quitting: edits are written as soon
    /// as their full-size image is drawn, without the autosave's wait.
    flushing: bool,
    /// Asking whether to close without the edits prev could not write.
    unsaved_prompt: bool,
    /// The reader chose to close without them.
    discarded: bool,
    /// A press on a sidebar image, which may drag it out.
    sidebar_press: Option<dnd::SidebarPress>,
    /// A drag started since the app last asked.
    drag_started: bool,
    /// Whether the pointer is over the sidebar, where an image annotation
    /// moved on the markup can be let go to join the images.
    pointer_over_sidebar: bool,
    /// Whether this window populated siblings by single-photo folder discovery.
    folder_browsing: bool,
    /// Generation counter for cancelling stale folder discovery replies.
    folder_discovery: u64,
    /// Last navigation direction (`1` forward, `-1` backward) for prefetch bias.
    travel_dir: isize,
    /// Neighbor indices currently decoding a screen-fitted copy off-thread.
    fitted_loading: HashSet<usize>,
    /// Thumbnail jobs do not occupy the full-image decoder's slot.
    thumbnail_loading: HashMap<usize, u64>,
    /// Last sharp frame drawn, held briefly across a cold arrow step so the
    /// canvas never flashes blank while a skipped-to photo decodes.
    last_shown: Option<(Handle, (u32, u32))>,
    /// Shared markup color picker preferences synced from app settings.
    color_prefs: pdf_window::ColorPrefs,
    /// Shared markup tool preferences synced from app settings.
    markup_tools: prev_store::settings::MarkupTools,
    /// Pending programmatic `scroll_to` from a zoom step `(from, to)` so stale
    /// pre-scroll viewport reports never rewind `self.view` during rapid ticks.
    pending_scroll_to: Option<((f32, f32), (f32, f32))>,
    /// Locked image fraction under the pointer `(screen_anchor, fraction)` so
    /// multi-tick zooming across fit bounds never drifts away from the cursor.
    zoom_anchor: Option<((f32, f32), (f32, f32))>,
    /// Exact Trash path returned by macOS `trashItemAtURL`, recorded only in
    /// unit tests so tests clean up exclusively their own temporary file.
    #[cfg(test)]
    last_trashed_path: Option<PathBuf>,
    /// Optional read-only secondary reference pane for Photo/SVG Split View.
    split_pane: Option<SplitImagePane>,
    pub reading: crate::ui::reading::controls::Reading,
    split_orientation: prev_store::settings::SplitOrientation,
    split_ratio: f32,
    split_drag_start: Option<f32>,
    split_bounds: std::cell::Cell<iced::Rectangle>,
    split_controls: ui::reading::split::Bounds,
    /// Reading-side Notability-style Laser Pointer state (never mutates file).
    pub laser: pdf_window::laser::LaserState,
    /// Monotonic counter guarding background live-reload replies against stale swaps.
    live_reload_generation: u64,
    live_reload_in_flight: bool,
    /// Number of open native Save dialogs spawned by Export, so background
    /// file-watch reloads never invalidate the item's load id before Save lands.
    export_picker_open: usize,
    /// Number of in-flight raster/SVG exports writing from this window.
    exports_running: usize,
    open_menu: crate::ui::reading::open_menu::OpenMenuState,
    recent_files: Vec<(String, PathBuf)>,
}

/// Uploads `handle` to the GPU, then yields the allocation that keeps it
/// there, so swapping it in draws immediately instead of a blank frame.
fn allocate(
    handle: Handle,
    done: impl Fn(Option<Allocation>) -> Message + Send + 'static,
) -> Task<Message> {
    iced_runtime::image::allocate(handle).map(move |result| done(result.ok()))
}

fn rgba_handle(width: u32, height: u32, pixels: Bytes) -> Handle {
    Handle::from_rgba(width, height, pixels)
}

// Keep the decoded Frame API used by automation. Both the GPU handle and
// the editor borrow the same immutable RGBA storage through its Arc.
struct SharedPixels(Arc<Frame>);

impl AsRef<[u8]> for SharedPixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.pixels
    }
}

fn frame_handle(frame: &Frame) -> Handle {
    rgba_handle(frame.width, frame.height, Bytes::from(frame.pixels.clone()))
}

fn decode_fitted_neighbor(
    path: &Path,
    format: ImageFormat,
    target_px: u32,
) -> Option<FittedPayload> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let identity = prev_store::atomic::FileIdentity::from_metadata(&file.metadata().ok()?);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    identity.require_at(path).ok()?;
    let revision = Some(editor::Revision::new(identity));

    #[cfg(target_os = "macos")]
    if prev_image::apple::handles(format) {
        let bytes = Arc::new(bytes);
        let copy = prev_image::apple::copy(&bytes, |(w, h)| w.max(h).min(target_px))?;
        let (handle, thumb) = photo_handles(copy.frame);
        return Some(FittedPayload {
            handle,
            thumbnail: Some(thumb),
            size: copy.size,
            revision,
        });
    }

    let decoded = prev_image::decode::decode(&bytes, format).ok()?;
    if decoded.frames.len() != 1 {
        return None;
    }
    let frame = &decoded.frames[0];
    let size = (frame.width, frame.height);
    let thumb = thumbnail_of(frame);
    let max_side = frame.width.max(frame.height).max(1);
    let handle = if max_side > target_px {
        let scale = target_px as f32 / max_side as f32;
        let w = ((frame.width as f32 * scale).round() as u32).max(1);
        let h = ((frame.height as f32 * scale).round() as u32).max(1);
        let buf = ::image::ImageBuffer::<::image::Rgba<u8>, &[u8]>::from_raw(
            frame.width,
            frame.height,
            frame.pixels.as_slice(),
        )?;
        let resized =
            ::image::imageops::resize(&buf, w, h, ::image::imageops::FilterType::Triangle);
        rgba_handle(resized.width(), resized.height(), resized.into_raw().into())
    } else {
        frame_handle(frame)
    };
    Some(FittedPayload {
        handle,
        thumbnail: Some(thumb),
        size,
        revision,
    })
}

fn load(path: &Path, source: Source) -> Result<LoadedImage, String> {
    match source {
        Source::Svg => {
            use std::io::Read;
            let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
            let identity = prev_store::atomic::FileIdentity::from_metadata(
                &file.metadata().map_err(|error| error.to_string())?,
            );
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            identity
                .require_at(path)
                .map_err(|error| error.to_string())?;
            let svg = Svg::parse(&bytes, path.parent()).map_err(|error| error.describe())?;
            let svg_source = (bytes.len() <= 8 * 1024 * 1024)
                .then(|| String::from_utf8(bytes).ok())
                .flatten()
                .map(Arc::new);
            let (width, height) = svg.size();
            let scale = THUMBNAIL_SIZE as f32 / width.max(height).max(1.0);
            let thumbnail = svg.render(scale).map_err(|error| error.describe())?;
            // The brightness stays whole: export reads it to pick a JPEG
            // background that keeps see-through shapes visible. Only the
            // viewer backdrop also weighs whether the drawing paints its own
            // opaque background (see `ImageWindow::backdrop`).
            let ink = svg.ink();
            let svg_paints_background = ink.is_some_and(|ink| ink.paints_own_background());
            let svg_ink_luminance = ink.map(|ink| ink.luminance);
            Ok(LoadedImage {
                width: width.round().max(1.0) as u32,
                height: height.round().max(1.0) as u32,
                frames: Vec::new(),
                full: None,
                thumbnail: rgba_handle(thumbnail.width, thumbnail.height, thumbnail.pixels.into()),
                svg: Some(svg),
                svg_source,
                svg_ink_luminance,
                svg_paints_background,
                reduced: None,
                transparent: true,
                revision: Some(editor::Revision::new(identity)),
            })
        }
        Source::Raster(format) => {
            let identity = prev_store::atomic::FileIdentity::of_path(path)
                .map_err(|error| error.to_string())?;
            let decoded = decode_file(path, format).map_err(|error| error.describe())?;
            identity
                .require_at(path)
                .map_err(|error| error.to_string())?;
            let mut loaded = loaded_raster(decoded);
            loaded.revision = Some(editor::Revision::new(identity));
            Ok(loaded)
        }
    }
}

/// A decoded raster image, ready to show.
fn loaded_raster(decoded: prev_image::decode::Decoded) -> LoadedImage {
    let (width, height) = (decoded.width(), decoded.height());
    let transparent = decoded.frames[0]
        .pixels
        .iter()
        .skip(3)
        .step_by(4)
        .any(|alpha| *alpha < 255);
    let thumbnail = thumbnail_of(&decoded.frames[0]);
    let mut full = None;
    let frames = decoded
        .frames
        .into_iter()
        .map(|frame| {
            let pixels = Bytes::from(frame.pixels);
            full.get_or_insert_with(|| pixels.clone());
            (rgba_handle(frame.width, frame.height, pixels), frame.delay)
        })
        .collect();
    LoadedImage {
        width,
        height,
        frames,
        full,
        svg: None,
        svg_source: None,
        svg_ink_luminance: None,
        svg_paints_background: false,
        thumbnail,
        reduced: None,
        transparent,
        revision: None,
    }
}

/// Transfer ImageIO's pixels directly. A thumbnail-sized frame can serve
/// both roles with the same handle and no second buffer.
#[cfg(target_os = "macos")]
fn photo_handles(frame: Frame) -> (Handle, Handle) {
    let thumb = (frame.width.max(frame.height) > THUMBNAIL_SIZE).then(|| thumbnail_of(&frame));
    let handle = rgba_handle(frame.width, frame.height, frame.pixels.into());
    let thumb = thumb.unwrap_or_else(|| handle.clone());
    (handle, thumb)
}

fn thumbnail_of(frame: &Frame) -> Handle {
    // Read in place: copying a 48-megapixel photo's pixels first costs
    // about 190 MB and time, for the same thumbnail.
    let Some(buffer) = ::image::ImageBuffer::<::image::Rgba<u8>, &[u8]>::from_raw(
        frame.width,
        frame.height,
        frame.pixels.as_slice(),
    ) else {
        return rgba_handle(1, 1, Bytes::from_static(&[0, 0, 0, 0]));
    };
    let scale = THUMBNAIL_SIZE as f32 / frame.width.max(frame.height).max(1) as f32;
    let small = if scale < 1.0 {
        ::image::imageops::thumbnail(
            &buffer,
            ((frame.width as f32 * scale).round() as u32).max(1),
            ((frame.height as f32 * scale).round() as u32).max(1),
        )
    } else {
        ::image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels.clone())
            .unwrap_or_default()
    };
    rgba_handle(small.width(), small.height(), small.into_raw().into())
}

fn downscale(pixels: &Bytes, width: u32, height: u32, divisor: u32) -> Option<Handle> {
    let buffer =
        ::image::ImageBuffer::<::image::Rgba<u8>, &[u8]>::from_raw(width, height, pixels.as_ref())?;
    let small = ::image::imageops::resize(
        &buffer,
        (width / divisor).max(1),
        (height / divisor).max(1),
        ::image::imageops::FilterType::Triangle,
    );
    Some(rgba_handle(
        small.width(),
        small.height(),
        small.into_raw().into(),
    ))
}

/// Between the details in the toolbar.
fn format_bytes(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => crate::fl!(
            "image-size-kb",
            size = format!("{:.0}", bytes as f64 / 1000.0)
        ),
        _ => crate::fl!(
            "image-size-mb",
            size = format!("{:.1}", bytes as f64 / 1_000_000.0)
        ),
    }
}

/// Why a photo with markup open stays where it is when asked to move to
/// the Trash.
const MARKUP_BEFORE_TRASH: &str =
    "Export or discard this photo’s markup before moving it to the Trash.";

impl ImageWindow {
    /// The notices showing: the window's, then its current markup's.
    pub fn notices(&self) -> Vec<&str> {
        self.notice_iter().collect()
    }

    pub fn notice_iter(&self) -> impl Iterator<Item = &str> {
        let markup = self.markup().and_then(|markup| markup.window.notice());
        self.notice.as_deref().into_iter().chain(markup)
    }

    /// Clears the window's or its markup's notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
        for markup in self
            .items
            .iter_mut()
            .filter_map(|item| item.markup.as_mut())
        {
            markup.window.dismiss_notice(text);
        }
    }

    pub fn open(files: Vec<(PathBuf, Source)>) -> (Self, Task<Message>) {
        let sidebar = files.len() > 1;
        let order = (0..files.len()).collect();
        let items = files
            .into_iter()
            .map(|(path, source)| Item::new(path, source))
            .collect();
        let mut window = Self {
            items,
            shared_files: Default::default(),
            first_visit: None,
            order,
            current: 0,
            sidebar,
            sidebar_width: SIDEBAR_WIDTH,
            overflow_open: false,
            export_menu: false,
            pointer_inside: true,
            fit: Fit::Fit,
            view: (0.0, 0.0, 900.0, 700.0),
            device_scale: 1.0,
            canvas_id: Id::unique(),
            sidebar_id: Id::unique(),
            canvas_bars: Default::default(),
            split_bars: Default::default(),
            frame: 0,
            next_frame: None,
            panel: None,
            panel_width: component::SIDE_SHEET_RESIZE,
            selecting: false,
            cropping: false,
            chrome: chrome::State::default(),
            selection: None,
            color: ColorAdjust::default(),
            size_input: (String::new(), String::new()),
            keep_proportions: true,
            inspector: None,
            assistant_shown: false,
            fullscreen: false,
            pending_export: None,
            export_choice: None,
            notice: None,
            close_prompt: false,
            closing: false,
            saves_running: Vec::new(),
            pending_edits: Vec::new(),
            metadata_running: 0,
            restoring: None,
            save_failed_notice: None,
            flushing: false,
            unsaved_prompt: false,
            discarded: false,
            sidebar_press: None,
            drag_started: false,
            pointer_over_sidebar: false,
            folder_browsing: false,
            folder_discovery: 0,
            travel_dir: 1,
            fitted_loading: HashSet::new(),
            thumbnail_loading: HashMap::new(),
            last_shown: None,
            color_prefs: pdf_window::ColorPrefs::default(),
            markup_tools: prev_store::settings::MarkupTools::default(),
            pending_scroll_to: None,
            zoom_anchor: None,
            #[cfg(test)]
            last_trashed_path: None,
            split_pane: None,
            reading: Default::default(),
            split_orientation: prev_store::settings::SplitOrientation::default(),
            split_ratio: 0.5,
            split_drag_start: None,
            split_bounds: std::cell::Cell::default(),
            split_controls: Default::default(),
            laser: pdf_window::laser::LaserState::default(),
            live_reload_generation: 0,
            live_reload_in_flight: false,
            export_picker_open: 0,
            exports_running: 0,
            open_menu: crate::ui::reading::open_menu::OpenMenuState::default(),
            recent_files: Vec::new(),
        };
        let task = window.load_next();
        (window, task)
    }

    /// Asynchronously discovers sibling images in the opened photo's folder
    /// without delaying first paint. Only called for single-photo opens.
    pub fn discover_folder(&mut self) -> Task<Message> {
        if self.items.len() != 1 {
            return Task::none();
        }
        self.folder_discovery = self.folder_discovery.wrapping_add(1).max(1);
        let generation = self.folder_discovery;
        let path = self.items[0].path.clone();
        let source = self.items[0].source;
        Task::perform(
            spawn(move || folder::discover_siblings(&path, source)),
            move |result| Message::FolderDiscovered(generation, result.ok().flatten()),
        )
    }

    /// A single-photo open can browse again even if the listing is still
    /// pending, or this directory had no other photos at the time.
    pub fn folder_discovery_requested(&self) -> bool {
        self.folder_discovery != 0
    }

    /// Whether this window is browsing a folder discovered from a single open.
    pub fn folder_browsing(&self) -> bool {
        self.folder_browsing
    }

    pub fn active_split(&self) -> Option<prev_store::settings::SplitOrientation> {
        self.reading
            .comparison
            .or_else(|| self.split_view_active().then(|| self.split_orientation()))
    }

    pub fn split_view_active(&self) -> bool {
        self.split_pane.is_some()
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
        self.laser.active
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
        self.unsaved_prompt
            || self.close_prompt
            || self.export_choice.is_some()
            || self.export_menu
            || (self.overflow_open && !(from_split && self.reading.open_panel() == Some(crate::ui::reading::controls::Panel::Split)))
            || self.laser.options_open
            || self.chrome.name.is_some()
            || self.chrome.revert.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self.markup().is_some_and(|m| m.window.blocks_title_bar_drag())
    }

    pub fn laser_wants_frames(&self) -> bool {
        self.laser.wants_frames()
    }

    pub fn prune_laser(&mut self, now: Instant) {
        self.laser.prune(now);
    }

    /// Whether the current Photo/SVG can safely reload from disk without
    /// discarding any user edit, pending save/metadata change, or active dialog.
    pub(super) fn can_live_reload_current(&self) -> bool {
        let index = self.current;
        let Some(item) = self.items.get(index) else {
            return false;
        };
        if !self.item_decoded(index)
            || self.item_is_early_preview(index)
            || self.item_is_marked(index)
            || self.saves_running.iter().any(|&(i, ..)| i == index)
            || self.pending_edits.iter().any(|(i, _, _)| *i == index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || item.save_failed
            || self.has_unsaved_metadata()
            || self.metadata_running > 0
            || self.cropping
            || self.export_dialog_open()
            || self.export_picker_open > 0
            || self.exports_running > 0
            || self.pending_export.is_some()
            || self.chrome.name.is_some()
            || self.chrome.revert.is_some()
            || self.close_prompt
            || self.unsaved_prompt
        {
            return false;
        }
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return false;
        }
        if let ItemState::Loaded(shown) = &item.state
            && let Some(editor) = shown.editor.as_ref()
            && !editor.is_saved()
        {
            return false;
        }
        true
    }

    fn check_disk_change(&mut self) -> Task<Message> {
        if self.live_reload_in_flight || !self.can_live_reload_current() {
            return Task::none();
        }
        let index = self.current;
        let item = &self.items[index];
        let changed = item
            .known_revision
            .as_ref()
            .is_some_and(|rev| !rev.matches(&item.path));
        if !changed || !item.path.is_file() {
            return Task::none();
        }
        self.live_reload_generation = self.live_reload_generation.wrapping_add(1).max(1);
        let generation = self.live_reload_generation;
        self.live_reload_in_flight = true;
        let (path, source) = (item.path.clone(), item.source);
        Task::perform(spawn(move || load(&path, source)), move |result| {
            Message::LiveReloaded(
                index,
                generation,
                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
            )
        })
    }

    fn finish_live_reload(
        &mut self,
        index: usize,
        generation: u64,
        result: Result<LoadedImage, String>,
    ) -> Task<Message> {
        if generation != self.live_reload_generation {
            return Task::none();
        }
        self.live_reload_in_flight = false;
        if index != self.current || !self.can_live_reload_current() {
            return Task::none();
        }
        let Ok(mut image) = result else {
            return Task::none();
        };
        let mut reduced = Task::none();
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        item.thumbnail = Some(image.thumbnail.clone());
        item.thumbnail_early = false;
        item.size = Some((image.width, image.height));
        item.known_revision = image.revision.clone();
        let load_id = next_load();
        item.load = load_id;
        item.fitted = None;
        item.fitted_failed = None;
        self.last_shown = None;
        let copy = image.reduced.take();
        let mut shown = Box::new(Shown::new(image));
        if let Some((level, handle)) = copy {
            shown.reduced = Some((level, handle.clone()));
            shown.levels_pending.insert(level);
            reduced = allocate(handle, move |allocation| {
                Message::LevelAllocated(index, load_id, 0, level, allocation)
            });
        }
        item.state = ItemState::Loaded(shown);
        item.early = None;
        self.frame = 0;
        self.next_frame = None;
        Task::batch([reduced, self.schedule(), self.restart_animation()])
    }

    pub fn position_reference(&mut self, action: ui::reading::split::Reference) -> Task<Message> {
        let Some(orientation) = action.apply(
            self.split_pane.is_some(),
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
        self.chrome.context = None;
        self.split_orientation = orientation;
        if self.split_pane.is_none() {
            let w = match orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    (self.view.2 * self.reading.pane.other().share(self.split_ratio)).max(160.0)
                }
                prev_store::settings::SplitOrientation::Horizontal => self.view.2.max(160.0),
            };
            let h = match orientation {
                prev_store::settings::SplitOrientation::Vertical => self.view.3.max(160.0),
                prev_store::settings::SplitOrientation::Horizontal => {
                    (self.view.3 * self.reading.pane.other().share(self.split_ratio)).max(160.0)
                }
            };
            let mut pane = SplitImagePane::new(w, h);
            if self.reading.locks.zoom {
                pane.fit = Fit::Zoom(self.zoom());
            }
            self.split_pane = Some(pane);
        }
        self.schedule()
    }

    fn toggle_split_view(&mut self) -> Task<Message> {
        self.chrome.context = None;
        if self.split_pane.is_some() {
            self.split_pane = None;
            self.reading.linked = Default::default();
            self.reading.pane = Default::default();
            self.split_drag_start = None;
            return self.schedule();
        }
        self.open_split_view(self.split_orientation)
    }

    fn split_canvas_event(&mut self, event: CanvasEvent) -> Task<Message> {
        let Some((w, h)) = self
            .items
            .get(self.current)
            .and_then(|item| item.size)
            .or_else(|| self.last_shown.as_ref().map(|(_, s)| *s))
        else {
            return Task::none();
        };
        let size = (w as f32, h as f32);
        let Some(pane) = self.split_pane.as_mut() else {
            return Task::none();
        };
        match event {
            CanvasEvent::ViewChanged {
                x,
                y,
                width,
                height,
            } => {
                pane.view = (x, y, width, height);
                self.schedule()
            }
            CanvasEvent::ZoomBy { factor, anchor } => {
                let current_zoom = pane.placement(size).zoom;
                let next_zoom = (current_zoom * factor).clamp(view::MIN_ZOOM, view::MAX_ZOOM);
                let old_place = view::place(size, current_zoom, (pane.view.2, pane.view.3));
                let new_place = view::place(size, next_zoom, (pane.view.2, pane.view.3));
                let frac = view::image_fraction(
                    &old_place,
                    pane.view.0 + anchor.0,
                    pane.view.1 + anchor.1,
                );
                pane.fit = Fit::Zoom(next_zoom);
                let content_pt = view::fraction_to_content(&new_place, frac);
                let max_x = (new_place.content.0 - pane.view.2).max(0.0);
                let max_y = (new_place.content.1 - pane.view.3).max(0.0);
                let target_x = (content_pt.0 - anchor.0).clamp(0.0, max_x);
                let target_y = (content_pt.1 - anchor.1).clamp(0.0, max_y);
                pane.view.0 = target_x;
                pane.view.1 = target_y;
                let scroll = operation::scroll_to(
                    pane.scroll_id.clone(),
                    scrollable::AbsoluteOffset {
                        x: Some(target_x),
                        y: Some(target_y),
                    },
                );
                Task::batch([scroll, self.schedule()])
            }
            CanvasEvent::Pan { dx, dy } => operation::scroll_by(
                pane.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            ),
            CanvasEvent::Selection(_) | CanvasEvent::Tick(_) => Task::none(),
        }
    }

    /// Paths explicitly opened or visited by the user, excluding unvisited
    /// folder-discovered siblings so speculative neighbors stay out of
    /// already-open lookups and session restore, and pictures moved to Trash.
    pub fn opened_paths(&self) -> impl Iterator<Item = &Path> {
        self.items
            .iter()
            .filter(|item| {
                item.visited
                    && !(item.awaiting_restore && matches!(item.state, ItemState::Failed(_)))
            })
            .map(|item| item.path.as_path())
    }

    pub fn begin_session_restore(&mut self) {
        for item in &mut self.items {
            item.awaiting_restore = true;
        }
    }

    pub fn is_current_load(&self, index: usize, load: u64) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.load == load && matches!(item.state, ItemState::Loading))
    }

    pub fn current_file_available(&self) -> bool {
        !self.items[self.current].awaiting_restore
    }

    /// Only visited pictures with a known revision, in filmstrip order.
    pub fn session_files(&self) -> impl Iterator<Item = (&Path, prev_store::atomic::FileIdentity)> {
        self.order.iter().filter_map(|&index| {
            let item = &self.items[index];
            if !item.visited {
                return None;
            }
            Some((item.path.as_path(), item.known_revision.as_ref()?.snapshot()?))
        })
    }

    pub fn restore_session_view(&mut self, zoom: f32, x: f32, y: f32) -> Task<Message> {
        self.fit = Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        self.view.0 = x;
        self.view.1 = y;
        Task::batch([self.return_to(x, y), self.schedule()])
    }

    /// Adds another file from the same open request without moving any index
    /// already held by a decoder, editor or save task.
    pub fn add_photo(&mut self, position: usize, path: PathBuf, source: Source) -> Task<Message> {
        self.order.insert(position, self.items.len());
        self.items.push(Item::new(path, source));
        if self.items.len() == 2 {
            self.sidebar = true;
        }
        self.load_next()
    }

    /// Has the filmstrip accepted a thumbnail for this item?
    pub fn has_thumbnail(&self, index: usize) -> bool {
        self.items.get(index).is_some_and(|item| item.thumbnail.is_some())
    }

    fn photo_position_of(&self, target: usize) -> Option<usize> {
        self.order.iter().position(|&index| index == target)
    }

    fn photo_position(&self) -> usize {
        self.photo_position_of(self.current).unwrap()
    }

    fn step_photo(&mut self, step: isize) -> Task<Message> {
        if step != 0 {
            self.travel_dir = step.signum();
        }
        let position = self
            .photo_position()
            .saturating_add_signed(step)
            .min(self.order.len() - 1);
        self.select(self.order[position])
    }

    /// The paths in the order the window shows them (its "1 of N" order),
    /// which after folder discovery is not the order of `Message::Select`'s
    /// item numbers: use `index_of` or `index_at` to get one of those.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.order.iter().map(|&index| self.items[index].path.as_path())
    }

    /// The item number `Message::Select` takes for `path`, matched by its
    /// spelling first, then by the file it names. Only pictures still in
    /// the window count: one moved to Trash keeps its item but is gone.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        let live = || self.order.iter().copied();
        live()
            .find(|&index| self.items[index].path == path)
            .or_else(|| {
                let file = prev_store::paths::canonical(path);
                live().find(|&index| prev_store::paths::canonical(&self.items[index].path) == file)
            })
    }

    /// The item number `Message::Select` takes for the picture shown at
    /// `position` (0 is "1 of N").
    pub fn index_at(&self, position: usize) -> Option<usize> {
        self.order.get(position).copied()
    }

    /// The path of item number `index`, as `Message::Loaded` numbers items.
    pub fn item_path(&self, index: usize) -> Option<&Path> {
        self.items.get(index).map(|item| item.path.as_path())
    }

    /// The image shown, for agents: where it is in the window, its size,
    /// and its pixels as edited so far; `None` while it loads.
    pub fn shown_image(&self) -> Option<ShownImage> {
        let shown = self.shown()?;
        // Edits not yet drawn in full are drawn from the editor, so a
        // picture taken right after an edit shows it.
        let pending = shown
            .editor
            .as_ref()
            .filter(|editor| editor.generation != shown.kept_generation);
        let pixels = match (&shown.image.svg, pending) {
            (Some(svg), _) => Pixels::Svg(svg.clone()),
            (None, Some(editor)) => Pixels::Edits(
                Arc::new(std::sync::Mutex::new(Some(Box::new(editor.render_full())))),
                editor.output_size(),
            ),
            (None, None) => Pixels::Raster(shown.current_frame()?),
        };
        let (width, height) = match &pixels {
            Pixels::Raster(frame) => (frame.width, frame.height),
            Pixels::Edits(_, size) => *size,
            Pixels::Svg(_) => (shown.image.width, shown.image.height),
        };
        Some(ShownImage {
            index: self.photo_position_of(self.current)?,
            count: self.order.len(),
            width,
            height,
            frames: shown.image.frames.len().max(1),
            pixels,
        })
    }

    /// Shows the assistant button pressed, or not.
    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the place
        // of the inspector or Adjust Color.
        if shown {
            self.panel = None;
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// The panel shown beside the image, if any.
    pub fn panel(&self) -> Option<Panel> {
        self.panel
    }

    pub fn sidebar_shown(&self) -> bool {
        self.sidebar
    }

    /// The current image's size with every edit made so far, before the
    /// edits are drawn.
    pub fn edited_size(&self) -> Option<(u32, u32)> {
        let item = self.items.get(self.current)?;
        item.size
            .or_else(|| self.shown_image().map(|image| (image.width, image.height)))
    }

    /// Exports the current image, with its edits and any markup, to
    /// `path` in `format`; an SVG drawing is drawn at `scale` pixels a
    /// point. The window answers with [`Message::Exported`].
    pub fn export_to(
        &mut self,
        path: PathBuf,
        format: SaveFormat,
        choice: &str,
        scale: Option<f32>,
    ) -> Task<Message> {
        self.run_export(PendingExport {
            path,
            format,
            format_choice: choice.to_owned(),
            scale,
            exact_size: None,
            svg_background: None,
        })
    }

    /// The colour adjustments of the current image, as its sliders show.
    pub fn color(&self) -> ColorAdjust {
        self.color
    }

    /// The format the current image is saved in, when prev can save it
    /// in place.
    pub fn save_format(&self) -> Option<SaveFormat> {
        match self.items.get(self.current)?.source {
            Source::Raster(format) => SaveFormat::for_saving(format, false),
            Source::Svg => None,
        }
    }

    pub fn has_unsaved_metadata(&self) -> bool {
        self.inspector.as_ref().is_some_and(|i| {
            i.index == self.current
                && (i.description != i.details.description.as_deref().unwrap_or_default()
                    || i.keywords != i.details.keywords.join(", "))
        })
    }

    #[cfg(target_os = "macos")]
    pub fn show_unsaved_metadata_notice(&mut self) {
        self.notice = Some(crate::fl!("reading-save-metadata-first"));
    }

    #[cfg(target_os = "macos")]
    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        // Until decode confirms the file and its editability, Share cannot
        // promise to write these edits or offer the original without them.
        if self.pending_edits.iter().any(|(i, ..)| *i == self.current)
            || self.shared_files.get(&self.current).is_some_and(|file| file.another_writer())
        {
            return crate::share_macos::ShareStatus { draft: true, ..Default::default() };
        }
        let editor = self.shown().and_then(|s| s.editor.as_ref());
        crate::share_macos::ShareStatus {
            edited: editor.map_or(0, |e| e.generation),
            saved: editor.map_or(0, |e| {
                if e.is_saved() && !self.saves_running.iter().any(|&(i, ..)| i == self.current) {
                    e.generation
                } else {
                    e.saved_generation
                }
            }),
            draft: self.has_unsaved_metadata()
                || self.markup().is_some_and(|markup| {
                    // Markup counts as missing from the file even once
                    // exported, as the export may have gone to another file.
                    markup.has_content()
                }),
            stale: !self.current_file_available()
                || self
                    .shown()
                    .and_then(|shown| shown.image.revision.as_ref())
                    .is_some_and(|revision| !revision.matches(self.current_path())),
        }
    }

    /// The images whose edits the file lacks and prev can write in place,
    /// with their edits' generation and whether their full-size image is
    /// drawn for it. Edits to a format prev cannot write are left out, as
    /// before: the reader was told at the edit to export them.
    fn unsaved(&self) -> impl Iterator<Item = (usize, u64, bool)> + '_ {
        self.unsaved_rendering()
            .map(|(index, generation, drawn, _)| (index, generation, drawn))
    }

    /// The same, with whether a full-size render for those edits is under
    /// way: a colour changed with the keyboard shows only a preview, and
    /// nothing draws the full-size image until something asks.
    fn unsaved_rendering(&self) -> impl Iterator<Item = (usize, u64, bool, bool)> + '_ {
        self.items.iter().enumerate().filter_map(|(index, item)| {
            let Source::Raster(format) = item.source else {
                return None;
            };
            let ItemState::Loaded(shown) = &item.state else {
                return None;
            };
            let editor = shown.editor.as_ref().filter(|editor| !editor.is_saved())?;
            SaveFormat::for_saving(format, false)?;
            Some((
                index,
                editor.generation,
                shown.kept_generation == editor.generation,
                shown.full_rendering == Some(editor.generation),
            ))
        })
    }

    /// How far the files are from holding every edit the window shows.
    pub fn save_state(&self) -> crate::saving::SaveState {
        use crate::saving::SaveState;
        if !self.saves_running.is_empty()
            || self.metadata_running > 0
            || !self.pending_edits.is_empty()
        {
            return SaveState::Saving;
        }
        if self.discarded {
            return SaveState::Saved;
        }
        if self.unwritable_edits().is_some() {
            return SaveState::Failed;
        }
        let mut state = SaveState::Saved;
        for (index, _, drawn, rendering) in self.unsaved_rendering() {
            if self.items[index].save_failed {
                return SaveState::Failed;
            }
            state = if drawn || !rendering {
                // Written, or drawn full size then written, when flushed.
                SaveState::Owed
            } else {
                // Its full-size image is being drawn, then written at once.
                SaveState::Saving
            };
        }
        state
    }

    fn unwritable_edits(&self) -> Option<usize> {
        self.items.iter().position(|item| {
            let (Source::Raster(format), ItemState::Loaded(shown)) = (item.source, &item.state)
            else {
                return false;
            };
            SaveFormat::for_saving(format, false).is_none()
                && shown.editor.as_ref().is_some_and(|editor| {
                    !editor.is_saved() && shown.exported_generation < editor.generation
                })
        })
    }

    /// For a window about to close, or prev about to quit: writes every
    /// edit now, and those still being drawn as soon as they are.
    pub fn flush(&mut self) -> Task<Message> {
        if self.discarded {
            return Task::none();
        }
        let unsaved: Vec<(usize, u64, bool, bool)> = self.unsaved_rendering().collect();
        // Written through, so the next edit waits the autosave's time.
        self.flushing = !unsaved.is_empty() || !self.pending_edits.is_empty();
        let mut tasks = Vec::new();
        for (index, generation, drawn, rendering) in unsaved {
            if drawn {
                tasks.push(self.autosave(index, generation));
            } else if !rendering {
                // Drawn full size, then written at once as flushing.
                tasks.push(self.render_full(index));
            }
        }
        let reload_targets: Vec<usize> = self
            .pending_edits
            .iter()
            .map(|(index, _, _)| *index)
            .collect();
        for index in reload_targets {
            tasks.push(self.load_item_now(index));
        }
        Task::batch(tasks)
    }

    /// Asks whether to close without the edits prev could not write,
    /// offering to export a copy that holds them.
    pub fn settle_tab(&mut self) -> Task<Message> {
        self.cancel_crop();
        self.overflow_open = false;
        self.settle_edits()
    }

    fn settle_edits(&mut self) -> Task<Message> {
        self.chrome.name = None;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        self.chrome.filmstrip_overlay = false;
        self.with_markup(|pdf, _| {
            if let Some(viewer) = pdf.viewer() {
                viewer.interrupt_hand_drag();
            }
            pdf.commit_markup_typing().0
        })
        .unwrap_or_else(Task::none)
    }

    pub fn ask_unsaved(&mut self) {
        self.unsaved_prompt = true;
    }

    fn unsaved_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        component::unsaved_dialog(
            base,
            crate::fl!("image-unsaved-failed"),
            Message::Unsaved(pdf_window::UnsavedChoice::Cancel),
            Message::Unsaved(pdf_window::UnsavedChoice::Discard),
            Message::Unsaved(pdf_window::UnsavedChoice::Export),
        )
    }

    pub fn current_path(&self) -> &Path {
        &self.items[self.current].path
    }

    pub fn set_device_scale(&mut self, scale: f32) -> Task<Message> {
        self.device_scale = scale;
        Task::batch([self.schedule(), self.markup_device_scale(scale)])
    }

    fn shown(&self) -> Option<&Shown> {
        match &self.items.get(self.current)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    fn shown_mut(&mut self, index: usize) -> Option<&mut Shown> {
        match &mut self.items.get_mut(index)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub fn placement(&self) -> Option<Placement> {
        let item = self.items.get(self.current)?;
        let (width, height) = item
            .size
            .or_else(|| self.last_shown.as_ref().map(|(_, size)| *size))?;
        let image = (width as f32, height as f32);
        let viewport = (self.view.2, self.view.3);
        let zoom_view = if self.fit == Fit::Fit {
            ((viewport.0 - 48.).max(1.), (viewport.1 - 48.).max(1.))
        } else {
            viewport
        };
        let zoom = if matches!(item.source, Source::Svg) && self.fit == Fit::Fit {
            let window_fit = (zoom_view.0 / image.0.max(1.0)).min(zoom_view.1 / image.1.max(1.0));
            let long_side = image.0.max(image.1);
            let target = if long_side <= 128.0 {
                let integer_fit = window_fit.floor().max(1.0);
                (256.0 / long_side).floor().min(integer_fit).max(1.0)
            } else {
                window_fit
            };
            target.clamp(view::MIN_ZOOM, view::MAX_ZOOM)
        } else {
            view::resolve_zoom(self.fit, image, zoom_view)
        };
        Some(view::place(image, zoom, viewport))
    }

    /// Screen-fitted pixel target for neighbor prefetching.
    fn fitted_target_px(&self) -> u32 {
        let view_max = self.view.2.max(self.view.3) * self.device_scale;
        #[cfg(target_os = "macos")]
        let target = {
            let display_max = prev_image::apple::main_display_pixels()
                .map_or(0.0, |(w, h)| (w.max(h) as f32).min(3840.0));
            if view_max >= 200.0 {
                view_max
            } else {
                display_max.max(1600.0)
            }
        };
        #[cfg(not(target_os = "macos"))]
        let target = if view_max >= 200.0 { view_max } else { 1600.0 };
        target.round().clamp(512.0, 3840.0) as u32
    }

    /// Neighbor positions in direction-biased priority order: 3 ahead, 1 behind.
    fn fitted_neighbors(&self) -> Vec<usize> {
        let len = self.order.len();
        if len <= 1 {
            return Vec::new();
        }
        let current = self.photo_position();
        let dir = if self.travel_dir < 0 { -1isize } else { 1isize };
        let mut offsets = Vec::with_capacity(FITTED_AHEAD + FITTED_BEHIND);
        offsets.push(dir);
        offsets.push(-dir);
        for step in 2..=(FITTED_AHEAD as isize) {
            offsets.push(dir * step);
        }
        let mut result = Vec::new();
        for offset in offsets {
            let pos = current as isize + offset;
            if pos >= 0 && (pos as usize) < len {
                let index = self.order[pos as usize];
                if !result.contains(&index) {
                    result.push(index);
                }
            }
        }
        result
    }

    /// Pre-decodes and uploads screen-fitted GPU textures for neighbors ahead
    /// and behind in the direction of travel so arrow-key switches draw crisp
    /// on the very first frame.
    fn prefetch_fitted(&mut self) -> Task<Message> {
        if self.order.len() <= 1 {
            return Task::none();
        }
        let neighbors = self.fitted_neighbors();
        let target_px = self.fitted_target_px();
        let current = self.current;
        for (index, item) in self.items.iter_mut().enumerate() {
            if index != current && !neighbors.contains(&index) {
                item.fitted = None;
            }
        }
        let mut tasks = Vec::new();
        for index in neighbors {
            if self.fitted_loading.len() >= MAX_CONCURRENT_FITTED {
                break;
            }
            if self.fitted_loading.contains(&index) {
                continue;
            }
            let item = &self.items[index];
            let Source::Raster(format) = item.source else {
                continue;
            };
            // Don't clobber edited or already-loaded items, and don't spin on
            // a neighbor whose fitted decode already failed for this exact file.
            let unchanged_failure =
                item.fitted_failed
                    .as_ref()
                    .is_some_and(|(failed_load, failed_id)| {
                        *failed_load == item.load
                            && *failed_id
                                == prev_store::atomic::FileIdentity::of_path(&item.path).ok()
                    });
            if matches!(item.state, ItemState::Loaded(_) | ItemState::Failed(_))
                || unchanged_failure
                || markup::keeps(item)
            {
                continue;
            }
            let fresh = item
                .fitted
                .as_ref()
                .is_some_and(|fitted| fitted.target_px.abs_diff(target_px) <= 128);
            if fresh {
                continue;
            }
            self.fitted_loading.insert(index);
            let load = item.load;
            let path = item.path.clone();
            tasks.push(Task::perform(
                spawn(move || decode_fitted_neighbor(&path, format, target_px)),
                move |result| Message::FittedReady(index, load, target_px, result.ok().flatten()),
            ));
        }
        Task::batch(tasks)
    }

    /// Loads the current image first, then nearby photos and (when the
    /// filmstrip is open) sidebar thumbnails, dropping full images far from
    /// the current one unless they are being edited.
    fn load_next(&mut self) -> Task<Message> {
        if self.order.is_empty() {
            return Task::none();
        }
        let prefetch = self.prefetch_fitted();
        if self
            .items
            .iter()
            .any(|item| matches!(item.state, ItemState::Loading))
        {
            return prefetch;
        }
        let current = self.photo_position();
        let dir = if self.travel_dir < 0 { -1isize } else { 1isize };
        let show_filmstrip = !self.folder_browsing || self.sidebar || self.chrome.filmstrip_overlay;
        // Use positions in the current filmstrip order, not decoder indices.
        let outward = (1..self.order.len()).flat_map(move |step| {
            let offset = dir * step as isize;
            [current.checked_add_signed(offset), current.checked_add_signed(-offset)]
                .into_iter()
                .flatten()
        });
        let next = std::iter::once(current)
            .chain(outward.clone().take_while(|p| p.abs_diff(current) <= KEEP_AROUND))
            .filter_map(|position| self.order.get(position).copied())
            .find(|&index| matches!(self.items[index].state, ItemState::Waiting));
        for (position, &index) in self.order.iter().enumerate() {
            let item = &mut self.items[index];
            let editing = matches!(&item.state, ItemState::Loaded(shown) if shown.editor.is_some())
                || markup::keeps(item)
                || self
                    .chrome
                    .filmstrip_context
                    .is_some_and(|(target, _)| target == index)
                || self
                    .pending_edits
                    .iter()
                    .any(|(target, _, _)| *target == index);
            if position.abs_diff(current) > KEEP_AROUND
                && matches!(item.state, ItemState::Loaded(_))
                && !editing
            {
                item.state = ItemState::Waiting;
            }
        }
        let Some(index) = next else {
            if !show_filmstrip {
                return prefetch;
            }
            let mut tasks = vec![prefetch];
            for position in outward {
                if self.thumbnail_loading.len() >= MAX_THUMBNAILS {
                    break;
                }
                let Some(&index) = self.order.get(position) else {
                    continue;
                };
                let item = &self.items[index];
                if item.thumbnail.is_some()
                    || !matches!(item.state, ItemState::Waiting)
                    || self.thumbnail_loading.contains_key(&index)
                    || self.fitted_loading.contains(&index)
                {
                    continue;
                }
                if let Some(task) = self.start_thumbnail(index) {
                    tasks.push(task);
                } else {
                    // Other formats and failed thumbnails still use the
                    // single full decoder, one photo at a time.
                    tasks.push(self.load_item_now(index));
                    break;
                }
            }
            return Task::batch(tasks);
        };
        let item = &mut self.items[index];
        item.state = ItemState::Loading;
        let this_load = next_load();
        item.load = this_load;
        // The photo engine's copy from an earlier load, of a file since
        // reverted or reloaded, never shows under this one.
        item.early = None;
        // The one shown is read once for both the photo engine's
        // screen-sized copy, shown while the full decode runs, and prev's
        // own decode.
        if index == self.current
            && let Some(task) = self.start_current(index, this_load)
        {
            return Task::batch([prefetch, task]);
        }
        let item = &self.items[index];
        let (path, source) = (item.path.clone(), item.source);
        let decode = Task::perform(spawn(move || load(&path, source)), move |result| {
            Message::Loaded(
                index,
                this_load,
                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
            )
        });
        Task::batch([prefetch, decode])
    }

    pub(super) fn load_item_now(&mut self, index: usize) -> Task<Message> {
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        if !matches!(item.state, ItemState::Waiting) {
            return Task::none();
        }
        item.state = ItemState::Loading;
        let this_load = next_load();
        item.load = this_load;
        item.early = None;
        let (path, source) = (item.path.clone(), item.source);
        Task::perform(spawn(move || load(&path, source)), move |result| {
            Message::Loaded(
                index,
                this_load,
                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
            )
        })
    }

    pub fn sync_reading(&mut self) {
        for item in &mut self.items {
            if let Some(markup) = &mut item.markup {
                markup.window.reading = self.reading;
                markup.window.sync_locks();
            }
        }
    }

    fn reading_control(&mut self, control: crate::ui::reading::controls::Control) -> Task<Message> {
        let before = self.reading.locks;
        if control.opens_panel() {
            self.open_menu.close();
        }
        let task = self.reading.update(control);
        if !before.zoom && self.reading.locks.zoom {
            self.fit = Fit::Zoom(self.zoom());
            if let Some(pane) = self.split_pane.as_mut()
                && let Some((w, h)) = self.items[self.current].size
            {
                let viewport = if pane.fit == Fit::Fit {
                    ((pane.view.2 - 48.).max(1.), (pane.view.3 - 48.).max(1.))
                } else {
                    (pane.view.2, pane.view.3)
                };
                pane.fit = Fit::Zoom(view::resolve_zoom(pane.fit, (w as f32, h as f32), viewport));
            }
        }
        if self.reading.locks != before {
            self.sync_reading();
        }
        task.map(Message::Reading)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        // File-based commands need a verified item. Keep navigation, close,
        // and completions for other pictures in the same window working.
        let target = match &message {
            Message::Named(true)
            | Message::DragTitle
            | Message::TogglePanel(Panel::Inspector)
            | Message::TrashCurrent => Some(self.current),
            Message::FilmstripContext(Some((index, _)))
            | Message::FilmstripEdit(index, _)
            | Message::FilmstripCopyImage(index) => Some(*index),
            #[cfg(target_os = "macos")]
            Message::RevealFile | Message::ImageRename => Some(self.current),
            #[cfg(target_os = "macos")]
            Message::FilmstripReveal(index) => Some(*index),
            _ => None,
        };
        if target
            .and_then(|i| self.items.get(i))
            .is_some_and(|item| item.awaiting_restore)
        {
            return Task::none();
        }
        match message {
            #[cfg(target_os = "macos")]
            Message::OpenReadingAssistant => Task::none(),
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::StartScreen
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow
            | Message::ToggleAssistant
            | Message::Side(_) => Task::none(),
            Message::Loaded(index, load, result) => {
                let has_pending_edit = self
                    .pending_edits
                    .iter()
                    .any(|(target, _, _)| *target == index);
                let near = has_pending_edit
                    || self.photo_position_of(index).is_some_and(|position| {
                        position.abs_diff(self.photo_position()) <= KEEP_AROUND
                    });
                let Some(item) = self.items.get_mut(index) else {
                    return Task::none();
                };
                if item.load != load
                    || (item.awaiting_restore && !matches!(item.state, ItemState::Loading))
                {
                    return Task::none();
                }
                let mut reduced = Task::none();
                let state = match result {
                    Ok(mut image) => {
                        item.awaiting_restore = false;
                        item.reloading_after_revert = false;
                        item.thumbnail = Some(image.thumbnail.clone());
                        item.thumbnail_early = false;
                        item.size = Some((image.width, image.height));
                        item.known_revision = image.revision.clone();
                        if near {
                            let copy = image.reduced.take();
                            let mut shown = Box::new(Shown::new(image));
                            if let Some((level, handle)) = copy {
                                shown.reduced = Some((level, handle.clone()));
                                shown.levels_pending.insert(level);
                                reduced = allocate(handle, move |allocation| {
                                    Message::LevelAllocated(index, load, 0, level, allocation)
                                });
                            }
                            ItemState::Loaded(shown)
                        } else {
                            ItemState::Waiting
                        }
                    }
                    Err(error) => {
                        // A thumbnail from the photo engine is not kept for
                        // a file prev cannot open.
                        if item.thumbnail_early {
                            item.thumbnail = None;
                            item.size = None;
                            item.thumbnail_early = false;
                        }
                        ItemState::Failed(error)
                    }
                };
                let item = &mut self.items[index];
                item.state = state;
                item.early = None;
                let mut pending_tasks = Vec::new();
                if has_pending_edit {
                    let mut queued = Vec::new();
                    self.pending_edits.retain(|entry| {
                        if entry.0 == index {
                            queued.push((entry.1, entry.2.clone()));
                            false
                        } else {
                            true
                        }
                    });
                    if let Some(shown) = self.item_shown(index) {
                        // Never relabel stale pixels with a newer file's revision.
                        let decoded = shown.image.session_identity();
                        for (edit, expected) in queued {
                            let path = &self.items[index].path;
                            if decoded.as_ref() != Some(&expected)
                                || expected.require_at(path).is_err()
                            {
                                self.photo_changed(index);
                                continue;
                            }
                            pending_tasks.push(self.edit_at(index, edit));
                        }
                    } else {
                        self.items[index].save_failed = true;
                    }
                    if self.pending_edits.is_empty() && self.unsaved().next().is_none() {
                        self.flushing = false;
                    }
                }
                let frames = if index == self.current {
                    self.last_shown = None;
                    self.restart_animation()
                } else {
                    Task::none()
                };
                Task::batch(
                    [reduced, self.schedule(), self.load_next(), frames]
                        .into_iter()
                        .chain(pending_tasks),
                )
            }
            Message::Early(index, load, only_thumbnail, image) => {
                // No preview can establish which revision was decoded.
                let image = image.filter(|_| {
                    self.items
                        .get(index)
                        .is_some_and(|item| !item.awaiting_restore)
                });
                self.early_arrived(index, load, only_thumbnail, image)
            }
            Message::FolderDiscovered(generation, siblings) => {
                if generation != self.folder_discovery || self.items.len() != 1 {
                    return Task::none();
                }
                let Some(siblings) = siblings else {
                    return Task::none();
                };
                let current_path = self.items[self.current].path.clone();
                let current_pos = siblings
                    .iter()
                    .position(|(p, _)| *p == current_path)
                    .or_else(|| {
                        let canon = std::fs::canonicalize(&current_path).ok()?;
                        siblings.iter().position(|(p, _)| {
                            std::fs::canonicalize(p).ok().as_ref() == Some(&canon)
                        })
                    });
                let Some(current_pos) = current_pos else {
                    return Task::none();
                };
                let mut new_order = Vec::with_capacity(siblings.len());
                for (pos, (path, source)) in siblings.into_iter().enumerate() {
                    if pos == current_pos {
                        new_order.push(self.current);
                    } else {
                        let idx = self.items.len();
                        self.items.push(Item::discovered(path, source));
                        new_order.push(idx);
                    }
                }
                self.order = new_order;
                self.folder_browsing = true;
                self.load_next()
            }
            Message::FittedReady(index, load, target_px, payload) => {
                self.fitted_loading.remove(&index);
                let payload = payload.filter(|_| {
                    self.items
                        .get(index)
                        .is_some_and(|item| !item.awaiting_restore)
                });
                let Some(payload) = payload else {
                    if let Some(item) = self.items.get_mut(index)
                        && item.load == load
                    {
                        item.fitted_failed = Some((
                            load,
                            prev_store::atomic::FileIdentity::of_path(&item.path).ok(),
                        ));
                    }
                    return self.load_next();
                };
                let still_near = index == self.current || self.fitted_neighbors().contains(&index);
                let Some(item) = self.items.get_mut(index) else {
                    return self.load_next();
                };
                if !still_near
                    || item.load != load
                    || matches!(item.state, ItemState::Loaded(ref s) if s.editor.is_some())
                    || markup::keeps(item)
                {
                    return self.load_next();
                }
                if item.size.is_none() {
                    item.size = Some(payload.size);
                }
                if item.thumbnail.is_none()
                    && let Some(thumb) = payload.thumbnail
                {
                    item.thumbnail = Some(thumb);
                    item.thumbnail_early = true;
                    item.early_tried = true;
                }
                let handle = payload.handle;
                item.fitted = Some(Fitted {
                    handle: handle.clone(),
                    allocation: None,
                    target_px,
                    revision: payload.revision,
                });
                let upload = allocate(handle, move |allocation| {
                    Message::FittedAllocated(index, load, target_px, allocation)
                });
                Task::batch([upload, self.prefetch_fitted()])
            }
            Message::FittedAllocated(index, load, target_px, allocation) => {
                if let Some(item) = self.items.get_mut(index)
                    && item.load == load
                    && let Some(fitted) = item.fitted.as_mut()
                    && fitted.target_px == target_px
                {
                    fitted.allocation = allocation;
                }
                Task::none()
            }
            Message::LevelReady(index, load, generation, level, handle) => {
                if !self.is_current_version(index, load, generation) {
                    return Task::none();
                }
                match handle {
                    Some(handle) => {
                        let fallback = handle.clone();
                        allocate(handle, move |allocation| match allocation {
                            Some(_) => {
                                Message::LevelAllocated(index, load, generation, level, allocation)
                            }
                            None => Message::LevelRefused(
                                index,
                                load,
                                generation,
                                level,
                                fallback.clone(),
                            ),
                        })
                    }
                    None => self.update(Message::LevelAllocated(
                        index, load, generation, level, None,
                    )),
                }
            }
            Message::LevelRefused(index, load, generation, level, handle) => {
                if !self.is_current_version(index, load, generation) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index) {
                    shown.levels_pending.remove(&level);
                    // Drawn from memory instead, so the screen is not left
                    // with a coarser copy or the thumbnail.
                    if shown.reduced.as_ref().is_none_or(|(kept, _)| level < *kept) {
                        shown.reduced = Some((level, handle));
                    }
                }
                Task::none()
            }
            Message::LevelAllocated(index, load, generation, level, allocation) => {
                if !self.is_current_version(index, load, generation) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index) {
                    shown.levels_pending.remove(&level);
                    if let Some(allocation) = allocation {
                        shown.levels.insert(level, allocation);
                    }
                }
                Task::none()
            }
            Message::SvgRendered(index, load, req, scale, handle) => {
                if self.items.get(index).is_none_or(|i| i.load != load)
                    || self.shown_mut(index).is_none_or(|s| s.svg_req != req)
                {
                    return Task::none();
                }
                match handle {
                    Some(handle) => allocate(handle, move |allocation| {
                        Message::SvgAllocated(index, load, req, scale, allocation)
                    }),
                    None => self.update(Message::SvgAllocated(index, load, req, scale, None)),
                }
            }
            Message::SvgAllocated(index, load, req, scale, allocation) => {
                if self.items.get(index).is_none_or(|i| i.load != load) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index)
                    && shown.svg_req == req
                {
                    shown.render_pending = None;
                    // A failed draw or GPU upload cannot improve by immediately
                    // scheduling the same request again. Keep the thumbnail.
                    let Some(allocation) = allocation else {
                        return Task::none();
                    };
                    shown.render = Some((scale, allocation));
                }
                self.schedule()
            }
            Message::SvgTileRendered(
                index,
                load,
                split,
                req,
                scale,
                origin_px,
                size_px,
                handle,
            ) => {
                if self.items.get(index).is_none_or(|i| i.load != load)
                    || self
                        .shown_mut(index)
                        .is_none_or(|s| s.svg_tile_req[usize::from(split)] != req)
                {
                    return Task::none();
                }
                match handle {
                    Ok(handle) => allocate(handle, move |allocation| {
                        Message::SvgTileAllocated(
                            index, load, split, req, scale, origin_px, size_px, allocation,
                        )
                    }),
                    Err(error) => {
                        if self.current == index && self.notice.is_none() {
                            self.notice = Some(error);
                        }
                        self.update(Message::SvgTileAllocated(
                            index, load, split, req, scale, origin_px, size_px, None,
                        ))
                    }
                }
            }
            Message::SvgTileAllocated(
                index,
                load,
                split,
                req,
                scale,
                origin_px,
                size_px,
                allocation,
            ) => {
                if self.items.get(index).is_none_or(|i| i.load != load) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index)
                    && shown.svg_tile_req[usize::from(split)] == req
                {
                    shown.svg_tile_pending[usize::from(split)] = false;
                    // Leave the overview in place until the viewport changes.
                    let Some(allocation) = allocation else {
                        return Task::none();
                    };
                    shown.svg_tile[usize::from(split)] = Some(SvgTile {
                        scale,
                        origin_px,
                        size_px,
                        allocation,
                    });
                }
                self.schedule()
            }
            Message::TogglePixelGrid => {
                self.chrome.pixel_grid = !self.chrome.pixel_grid;
                Task::none()
            }
            Message::QuickExportSvg2x => {
                self.chrome.context = None;
                self.overflow_open = false;
                if !self.is_svg() || self.shown().is_none() {
                    return Task::none();
                }
                let choice = self.export_choice.get_or_insert_with(|| ExportChoice {
                    format: "png".to_owned(),
                    quality: editor::DEFAULT_QUALITY_CHOICE.to_owned(),
                    size: "2".to_owned(),
                    custom_width: String::new(),
                    custom_height: String::new(),
                    lock_aspect: true,
                    background: editor::SvgBackground::Transparent,
                    auto_black: false,
                    open: false,
                });
                choice.format = "png".to_owned();
                choice.size = "2".to_owned();
                choice.background = editor::SvgBackground::Transparent;
                choice.auto_black = false;
                choice.open = false;
                self.open_export_dialog(None, None)
            }
            Message::ExportCustomWidth(raw) => {
                let clean: String = raw.chars().filter(|c| c.is_ascii_digit()).take(5).collect();
                let ratio = self.shown().and_then(|s| s.image.svg.as_ref()).map(|svg| {
                    let (w, h) = svg.size();
                    if w > 0.0 { h / w } else { 1.0 }
                });
                if let Some(choice) = &mut self.export_choice {
                    choice.custom_width = clean.clone();
                    if choice.lock_aspect
                        && let (Ok(w), Some(r)) = (clean.parse::<u32>(), ratio)
                        && w > 0
                    {
                        choice.custom_height = ((w as f32 * r).round().max(1.0) as u32).to_string();
                    }
                }
                Task::none()
            }
            Message::ExportCustomHeight(raw) => {
                let clean: String = raw.chars().filter(|c| c.is_ascii_digit()).take(5).collect();
                let ratio = self.shown().and_then(|s| s.image.svg.as_ref()).map(|svg| {
                    let (w, h) = svg.size();
                    if h > 0.0 { w / h } else { 1.0 }
                });
                if let Some(choice) = &mut self.export_choice {
                    choice.custom_height = clean.clone();
                    if choice.lock_aspect
                        && let (Ok(h), Some(r)) = (clean.parse::<u32>(), ratio)
                        && h > 0
                    {
                        choice.custom_width = ((h as f32 * r).round().max(1.0) as u32).to_string();
                    }
                }
                Task::none()
            }
            Message::ExportToggleLock => {
                if let Some(choice) = &mut self.export_choice {
                    choice.lock_aspect = !choice.lock_aspect;
                }
                Task::none()
            }
            Message::ExportBackground(bg) => {
                if let Some(choice) = &mut self.export_choice {
                    choice.background = editor::SvgBackground::from_id(bg);
                    choice.auto_black = false;
                }
                Task::none()
            }
            Message::Reading(control) => self.reading_control(control),
            Message::ZoomIn
            | Message::ZoomOut
            | Message::FitToWindow
            | Message::FitWidth
            | Message::ActualSize
            | Message::ZoomTo(_)
            | Message::Canvas(CanvasEvent::ZoomBy { .. })
            | Message::SplitCanvas(CanvasEvent::ZoomBy { .. })
                if self.reading.locks.zoom =>
            {
                self.reading_control(crate::ui::reading::controls::Control::Blocked)
            }
            Message::Canvas(CanvasEvent::Pan { dx, dy })
            | Message::SplitCanvas(CanvasEvent::Pan { dx, dy })
                if self.reading.locks.filter(dx, dy) != (dx, dy) =>
            {
                let (dx, dy) = self.reading.locks.filter(dx, dy);
                let notice = self.reading_control(crate::ui::reading::controls::Control::Blocked);
                if (dx, dy) == (0., 0.) {
                    return notice;
                }
                let event = CanvasEvent::Pan { dx, dy };
                let pan = if matches!(message, Message::SplitCanvas(_)) {
                    self.split_canvas_event(event)
                } else {
                    self.canvas_event(event)
                };
                Task::batch([notice, pan])
            }
            Message::Canvas(event) => self.canvas_event(event),
            Message::Select(index) => self.select(index),
            Message::ToggleSidebar => {
                if self.chrome.narrow.get() {
                    self.chrome.filmstrip_overlay = !self.chrome.filmstrip_overlay;
                } else {
                    self.sidebar = !self.sidebar;
                }
                self.load_next()
            }
            Message::ZoomIn | Message::ZoomOut | Message::FitToWindow | Message::FitWidth
                if self.marked() =>
            {
                self.chrome.context = None;
                let zoom = match message {
                    Message::ZoomIn => Zoom::In,
                    Message::ZoomOut => Zoom::Out,
                    Message::FitWidth => Zoom::FitWidth,
                    _ => Zoom::FitPage,
                };
                self.with_markup(|window, _| {
                    window.update(pdf_window::Message::Viewer(PdfMessage::Zoom(zoom)))
                })
                .unwrap_or_else(Task::none)
            }
            Message::ActualSize if self.marked() => {
                self.chrome.context = None;
                self.markup_zoom_to(1.0).unwrap_or_else(Task::none)
            }
            Message::ZoomTo(zoom) if self.marked() => {
                self.markup_zoom_to(zoom).unwrap_or_else(Task::none)
            }
            Message::ZoomIn => {
                self.chrome.context = None;
                self.zoom_to(self.zoom() * ZOOM_STEP, None)
            }
            Message::ZoomOut => {
                self.chrome.context = None;
                self.zoom_to(self.zoom() / ZOOM_STEP, None)
            }
            Message::ActualSize => {
                self.chrome.context = None;
                self.zoom_to(1.0, None)
            }
            Message::ZoomTo(zoom) => self.zoom_to(zoom, None),
            Message::FitWidth => self.refit(Fit::Width, None),
            Message::Exporting(path, format, choice, scale) => {
                self.export_to(path, format, &choice, scale)
            }
            Message::FitToWindow => {
                self.chrome.context = None;
                self.fit = Fit::Fit;
                self.pending_scroll_to = None;
                self.zoom_anchor = None;
                self.schedule()
            }
            Message::ToggleMarkup => {
                self.chrome.context = None;
                self.cancel_crop();
                self.toggle_markup()
            }
            Message::Undo | Message::Redo => {
                let redo = matches!(message, Message::Redo);
                match self.with_markup(|window, _| {
                    window.update(pdf_window::Message::Edit(if redo {
                        EditMessage::Redo
                    } else {
                        EditMessage::Undo
                    }))
                }) {
                    Some(task) => task,
                    None => self.edit(if redo { Edit::Redo } else { Edit::Undo }),
                }
            }
            Message::MarkupMade(index, scale, result) => self.markup_made(index, scale, result),
            Message::MarkupSlow(index) => {
                if let Some(item) = self.items.get_mut(index)
                    && markup::preparing(item)
                {
                    item.markup_slow = true;
                }
                Task::none()
            }
            Message::Markup(index, message) => self.markup_message(index, message),
            Message::MarkupExported(index, edits, generation, result) => {
                self.markup_exported(index, edits, generation, result)
            }
            Message::Close(choice) => self.close_choice(choice),
            Message::Unsaved(choice) => {
                self.unsaved_prompt = false;
                match choice {
                    pdf_window::UnsavedChoice::Cancel => Task::none(),
                    pdf_window::UnsavedChoice::Discard => {
                        self.discarded = true;
                        self.closing = true;
                        Task::none()
                    }
                    pdf_window::UnsavedChoice::Export => {
                        let first = self
                            .unsaved()
                            .next()
                            .map(|(index, _, _)| index)
                            .or_else(|| self.unwritable_edits());
                        match first {
                            Some(index) => Task::batch([self.select(index), self.export()]),
                            None => Task::none(),
                        }
                    }
                }
            }
            Message::SidebarPressed(index) => self.sidebar_pressed(index),
            Message::SidebarMoved(point) => {
                self.sidebar_moved(point);
                Task::none()
            }
            Message::SidebarReleased => {
                self.sidebar_released();
                Task::none()
            }
            Message::DragTitle => {
                if self.chrome.name.is_none()
                    && let Some(item) = self.items.get(self.current)
                    && item.path.exists()
                {
                    if !self.item_matches_clean_disk_file(self.current) {
                        self.notice = Some(
                            "Finish saving edits or wait for this photo to load before dragging its file."
                                .into(),
                        );
                    } else {
                        let icon = item.thumbnail.as_ref().and_then(crate::drag::icon_from_handle);
                        if crate::drag::start(crate::drag::file_data(&item.path), icon, false) {
                            self.drag_started = true;
                        } else {
                            self.notice = Some(crate::fl!("image-drag-failed"));
                        }
                    }
                }
                Task::none()
            }
            Message::TrashCurrent => self.trash_current(),
            // The app answers it; reaching the window means no app took it.
            Message::AskTrash => Task::none(),
            Message::TrashIfCurrent(path) => {
                if self.trash_target().as_deref() == Some(path.as_path()) {
                    self.trash_current()
                } else {
                    Task::none()
                }
            }
            Message::PictureSaved(path) => self.picture_saved(path),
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
                        let bounds = self.split_bounds.get();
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
            Message::SplitCanvas(event) => self.split_canvas_event(event),
            Message::Laser(event) => {
                self.open_menu.close();
                self.chrome.context = None;
                self.laser.apply(event);
                Task::none()
            }
            Message::OpenMenu(event) => {
                if event.opens_root() {
                    self.reading.close_panel();
                }
                if let Some(request) = self.open_menu.apply(event) {
                    self.overflow_open = false;
                    return Task::done(Message::OpenFileRequest(request));
                }
                Task::none()
            }
            Message::OpenFileRequest(_) => Task::none(),
            Message::FileChangedOnDisk => self.check_disk_change(),
            Message::LiveReloaded(index, generation, result) => {
                self.finish_live_reload(index, generation, result)
            }
            Message::Edit(edit) => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.edit(edit)
            }
            Message::PreviewRendered(index, load, generation, handle) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                let Some(shown) = self.shown_mut(index) else {
                    return Task::none();
                };
                shown.preview_running = false;
                let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
                let wanted = std::mem::take(&mut shown.preview_wanted);
                let show = if generation == latest
                    && let Some(handle) = handle
                {
                    allocate(handle, move |allocation| {
                        Message::PreviewAllocated(index, load, generation, allocation)
                    })
                } else {
                    Task::none()
                };
                let next = if wanted {
                    self.render_preview(index)
                } else {
                    Task::none()
                };
                Task::batch([show, next])
            }
            Message::FrameAllocated(index, load, number, allocation) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                let Some(shown) = self.shown_mut(index) else {
                    return Task::none();
                };
                shown.frames_pending.remove(&number);
                if let Some(allocation) = allocation {
                    shown.frame_allocations.insert(number, allocation);
                }
                Task::none()
            }
            Message::PreviewAllocated(index, load, generation, allocation) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                let Some(shown) = self.shown_mut(index) else {
                    return Task::none();
                };
                let newer = shown
                    .preview
                    .as_ref()
                    .is_none_or(|(shown_generation, _)| generation > *shown_generation);
                if let (true, Some(allocation)) = (newer, allocation) {
                    shown.preview = Some((generation, allocation));
                }
                Task::none()
            }
            Message::FullRendered(index, load, generation, frame, thumbnail) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                // Kept and saved at once; shown once on the GPU, which a
                // window out of sight may not get to soon.
                let saving = self.full_kept(index, generation, &frame, thumbnail);
                let handle = rgba_handle(
                    frame.width,
                    frame.height,
                    Bytes::from_owner(SharedPixels(frame.clone())),
                );
                let shown = allocate(handle, move |allocation| {
                    Message::FullAllocated(index, load, generation, frame.clone(), allocation)
                });
                Task::batch([saving, shown])
            }
            Message::FullAllocated(index, load, generation, frame, allocation) => {
                if self.items.get(index).is_none_or(|item| item.load != load) {
                    return Task::none();
                }
                self.full_rendered(index, generation, frame, allocation)
            }
            Message::AutosaveDue(index, generation) => self.autosave(index, generation),
            Message::Saved(index, generation, result) => {
                let operations = self
                    .saves_running
                    .iter()
                    .position(|&(i, g, _)| (i, g) == (index, generation))
                    .map(|at| self.saves_running.remove(at).2);
                if let Some(item) = self.items.get_mut(index) {
                    item.save_failed = result.is_err();
                }
                match result {
                    Ok(()) => {
                        if operations.is_some() && let Some(file) = self.shared_files.get_mut(&index) {
                            file.publish(());
                        }
                        let mut photo_saved = true;
                        if let Some(editor) = self
                            .shown_mut(index)
                            .and_then(|shown| shown.editor.as_mut())
                        {
                            editor.saved(generation, operations);
                            photo_saved = editor.is_saved();
                        }
                        // Only take down the failed-save notice when the photo
                        // that failed has now saved cleanly through its latest
                        // edit, never when a different photo saves (wish 208).
                        if photo_saved
                            && let Some(item) = self.items.get(index)
                            && self
                                .save_failed_notice
                                .as_ref()
                                .is_some_and(|(failed_path, _)| *failed_path == item.path)
                            && let Some((_, failed)) = self.save_failed_notice.take()
                            && self.notice.as_ref() == Some(&failed)
                        {
                            self.notice = None;
                        }
                        // Written through: later edits wait the autosave's
                        // time again, as File > Share leaves the window open.
                        if self.unsaved().next().is_none()
                            && self.pending_edits.is_empty()
                        {
                            self.flushing = false;
                        }
                        let refresh = self.refresh_inspector();
                        let later = self.shown_mut(index).and_then(|shown| {
                            let editor = shown.editor.as_ref()?;
                            (!editor.is_saved()
                                && shown
                                    .edited
                                    .as_ref()
                                    .is_some_and(|_| shown.kept_generation == editor.generation))
                            .then_some(editor.generation)
                        });
                        let save = later
                            .map_or_else(Task::none, |generation| self.autosave(index, generation));
                        return Task::batch([refresh, save]);
                    }
                    Err(error) => {
                        self.save_failed_notice = self
                            .items
                            .get(index)
                            .map(|item| (item.path.clone(), error.clone()));
                        self.notice = Some(error);
                    }
                }
                Task::none()
            }
            Message::TogglePanel(panel) => {
                let edits = matches!(panel, Panel::AdjustSize | Panel::AdjustColor);
                if edits && self.panel != Some(panel) && !self.editable() {
                    return Task::none();
                }
                self.panel = if self.panel == Some(panel) {
                    None
                } else {
                    Some(panel)
                };
                match self.panel {
                    Some(Panel::AdjustColor) => {
                        self.color = self
                            .shown()
                            .and_then(|shown| shown.editor.as_ref())
                            .map_or_else(ColorAdjust::default, |editor| {
                                editor.stack.current_color()
                            });
                        Task::none()
                    }
                    Some(Panel::AdjustSize) => {
                        let (width, height) = self.items[self.current].size.unwrap_or((0, 0));
                        self.size_input = (width.to_string(), height.to_string());
                        Task::none()
                    }
                    Some(Panel::Inspector) => self.refresh_inspector(),
                    None => Task::none(),
                }
            }
            Message::StartCrop
            | Message::TogglePlayback
            | Message::ApplyCrop
            | Message::CancelCrop
            | Message::Backdrop(_)
            | Message::Named(_)
            | Message::Tips(_)
            | Message::CopyImage
            | Message::Copied(_, _)
            | Message::CopySvg
            | Message::Save
            | Message::Context(_)
            | Message::FilmstripContext(_)
            | Message::FilmstripCopyImage(_)
            | Message::FilmstripEdit(_, _)
            | Message::AskRevert(_)
            | Message::CancelRevert => self.update_chrome(message),
            #[cfg(target_os = "macos")]
            Message::ImageNamed(_)
            | Message::ImageRename
            | Message::ImageRenamed(_, _, _)
            | Message::RevealFile
            | Message::FilmstripReveal(_) => self.update_name(message),
            #[cfg(target_os = "macos")]
            Message::Share => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.overflow_open = false;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::SharePrepared(..) | Message::BarPressed => Task::none(),
            Message::ToggleSelecting => {
                if !self.selecting && !self.editable() {
                    return Task::none();
                }
                self.selecting = !self.selecting;
                if !self.selecting {
                    self.selection = None;
                }
                Task::none()
            }
            Message::SizeWidth(value) => {
                self.size_input.0 = value.clone();
                if self.keep_proportions
                    && let (Ok(width), Some(size)) =
                        (value.trim().parse::<u32>(), self.items[self.current].size)
                {
                    self.size_input.1 = editor::proportional(size, Some(width), None).1.to_string();
                }
                Task::none()
            }
            Message::SizeHeight(value) => {
                self.size_input.1 = value.clone();
                if self.keep_proportions
                    && let (Ok(height), Some(size)) =
                        (value.trim().parse::<u32>(), self.items[self.current].size)
                {
                    self.size_input.0 =
                        editor::proportional(size, None, Some(height)).0.to_string();
                }
                Task::none()
            }
            Message::KeepProportions(keep) => {
                self.keep_proportions = keep;
                Task::none()
            }
            Message::InspectorLoaded(index, details, writable_xmp, versions) => {
                if index == self.current {
                    self.inspector = Some(Inspector {
                        index,
                        keywords: details.keywords.join(", "),
                        description: details.description.clone().unwrap_or_default(),
                        details,
                        writable_xmp,
                        versions,
                    });
                }
                Task::none()
            }
            Message::KeywordsChanged(value) => {
                if !self.take_edit_access(self.current) { return Task::none(); }
                if let Some(inspector) = &mut self.inspector {
                    inspector.keywords = value;
                }
                Task::none()
            }
            Message::DescriptionChanged(value) => {
                if !self.take_edit_access(self.current) { return Task::none(); }
                if let Some(inspector) = &mut self.inspector {
                    inspector.description = value;
                }
                Task::none()
            }
            Message::SaveMetadata => {
                let Some(inspector) = self
                    .inspector
                    .as_ref()
                    .filter(|inspector| inspector.index == self.current && inspector.writable_xmp)
                else {
                    return Task::none();
                };
                let keywords: Vec<String> = inspector
                    .keywords
                    .split(',')
                    .map(|keyword| keyword.trim().to_owned())
                    .filter(|keyword| !keyword.is_empty())
                    .collect();
                let description =
                    Some(inspector.description.trim().to_owned()).filter(|text| !text.is_empty());
                self.metadata_edit(move |bytes| {
                    metadata::set_description_and_keywords(bytes, description.as_deref(), &keywords)
                        .map_err(|error| error.describe())
                })
            }
            Message::RemoveLocation => self.metadata_edit(|bytes| {
                metadata::remove_location(bytes).map_err(|error| error.describe())
            }),
            Message::MetadataSaved(load, result) => {
                self.metadata_running = self.metadata_running.saturating_sub(1);
                match result {
                    Ok(()) => {
                        if let Some(index) = self.items.iter().position(|item| item.load == load) {
                            self.items[index].metadata_revision += 1;
                            if let Some(file) = self.shared_files.get_mut(&index) {
                                file.publish(());
                            }
                        }
                    }
                    Err(error) => {
                        self.notice = Some(error);
                    }
                }
                self.refresh_inspector()
            }
            Message::Revert(version) => {
                self.chrome.revert = None;
                self.revert_version(version)
            }
            Message::VersionRestored(index, load, result) => {
                if self.restoring != Some((index, load)) {
                    return Task::none();
                }
                self.restoring = None;
                self.metadata_running = self.metadata_running.saturating_sub(1);
                if let Err(error) = result {
                    self.notice = Some(error);
                    return Task::none();
                }
                if let Some(item) = self.items.get_mut(index).filter(|item| item.load == load) {
                    item.metadata_revision += 1;
                    if let Some(file) = self.shared_files.get_mut(&index) {
                        file.publish(());
                    }
                    item.state = ItemState::Waiting;
                    item.reloading_after_revert = true;
                    item.early = None;
                    if index == self.current {
                        self.cancel_crop();
                    }
                }
                Task::batch([self.load_next(), self.refresh_inspector()])
            }
            Message::Reverted(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                    return Task::none();
                }
                // Reload from disk and start editing afresh.
                self.items[self.current].state = ItemState::Waiting;
                self.items[self.current].reloading_after_revert = true;
                self.items[self.current].early = None;
                self.selection = None;
                Task::batch([self.load_next(), self.refresh_inspector()])
            }
            Message::ToggleOverflow => {
                self.reading.close_panel();
                self.chrome.name = None;
                self.chrome.context = None;
                self.overflow_open = !self.overflow_open;
                self.open_menu.close();
                Task::none()
            }
            Message::ExportMenu(open) => {
                self.export_menu = open;
                Task::none()
            }
            Message::Print => {
                self.overflow_open = false;
                self.chrome.context = None;
                self.print()
            }
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
            Message::CloseOverflow => {
                self.overflow_open = false;
                self.open_menu.close();
                Task::none()
            }
            Message::SidebarResized(drag) => {
                self.sidebar_width.drag(drag);
                Task::none()
            }
            Message::PanelResized(drag) => {
                self.panel_width.drag_left_edge(drag);
                Task::none()
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::Export => {
                self.overflow_open = false;
                self.export()
            }
            Message::ExportTargetFor(index, load, result) => {
                self.export_picker_open = self.export_picker_open.saturating_sub(1);
                if index != self.current || self.items[index].load != load {
                    return Task::none();
                }
                self.update(Message::ExportTarget(result))
            }
            Message::ExportTarget(Ok(Some((chosen, _)))) => {
                let Some(choice) = self.export_choice.clone() else {
                    return Task::none();
                };
                let format_choice = choice.format;
                let quality_choice = choice.quality;
                let Some(format) = editor::format_for_choice(&format_choice, &quality_choice)
                else {
                    return Task::none();
                };
                let svg = matches!(self.items[self.current].source, Source::Svg);
                if svg {
                    let original = &self.items[self.current].path;
                    if prev_store::paths::canonical(&chosen)
                        == prev_store::paths::canonical(original)
                        || crate::saving::same_file(&chosen, original)
                    {
                        self.notice = Some(
                            "Choose a different file name so your SVG file is not replaced by an image."
                                .to_owned(),
                        );
                        return Task::none();
                    }
                }
                let (scale, exact_size, svg_background) = if svg {
                    let bg = if format_choice == "jpeg"
                        && choice.background == editor::SvgBackground::Transparent
                    {
                        editor::SvgBackground::White
                    } else {
                        choice.background
                    };
                    if choice.size == "custom" {
                        let w = choice.custom_width.parse::<u32>().ok().unwrap_or(0);
                        let h = choice.custom_height.parse::<u32>().ok().unwrap_or(0);
                        (None, Some((w, h)), Some(bg))
                    } else {
                        (
                            Some(editor::svg_scale_for_choice(&choice.size)),
                            None,
                            Some(bg),
                        )
                    }
                } else {
                    (None, None, None)
                };
                let pending = PendingExport {
                    path: chosen,
                    format,
                    format_choice,
                    scale,
                    exact_size,
                    svg_background,
                };
                if editor::extension_matches(&pending.path, format) {
                    return self.run_export(pending);
                }
                // Ask before saving under a name that does not fit the format.
                self.pending_export = Some(pending);
                Task::none()
            }
            Message::ExportFormat(format) => {
                let is_svg = self.is_svg();
                let light_svg = self
                    .shown()
                    .and_then(|s| s.image.svg_ink_luminance)
                    .is_some_and(|lum| lum > 0.80);
                if let Some(choice) = &mut self.export_choice {
                    choice.format = format.to_owned();
                    if is_svg {
                        if format == "jpeg"
                            && choice.background == editor::SvgBackground::Transparent
                        {
                            if light_svg {
                                choice.background = editor::SvgBackground::Black;
                                choice.auto_black = true;
                            } else {
                                choice.background = editor::SvgBackground::White;
                                choice.auto_black = false;
                            }
                        } else if format != "jpeg" && choice.auto_black {
                            choice.background = editor::SvgBackground::Transparent;
                            choice.auto_black = false;
                        }
                    }
                }
                Task::none()
            }
            Message::ExportQuality(quality) => {
                if let Some(choice) = &mut self.export_choice {
                    choice.quality = quality.to_owned();
                }
                Task::none()
            }
            Message::ExportSize(size) => {
                if let Some(choice) = &mut self.export_choice {
                    choice.size = size.to_owned();
                }
                Task::none()
            }
            Message::ExportCancel => {
                if let Some(choice) = &mut self.export_choice {
                    choice.open = false;
                }
                Task::none()
            }
            Message::ExportChoose => {
                if let Some(choice) = &mut self.export_choice {
                    choice.open = false;
                }
                self.open_export_dialog(None, None)
            }
            Message::ExportAsIs => match self.pending_export.take() {
                Some(pending) => self.run_export(pending),
                None => Task::none(),
            },
            Message::ExportChooseAgain => match self.pending_export.take() {
                Some(pending) => self.open_export_dialog(
                    pending
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                    pending.path.parent().map(Path::to_path_buf),
                ),
                None => Task::none(),
            },
            Message::ExportTarget(Ok(None)) => Task::none(),
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(index, generation, result) => {
                self.exports_running = self.exports_running.saturating_sub(1);
                self.exported(index, generation, result);
                Task::none()
            }
        }
    }

    pub fn view_rect(&self) -> (f32, f32, f32, f32) {
        self.view
    }

    pub fn zoom(&self) -> f32 {
        self.placement().map_or(1.0, |placement| placement.zoom)
    }

    fn select(&mut self, index: usize) -> Task<Message> {
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        // A picture moved to Trash keeps its item but has left the window;
        // choosing it again would leave nothing to show.
        if index >= self.items.len()
            || index == self.current
            || self.photo_position_of(index).is_none()
        {
            return Task::none();
        }
        // Hold the outgoing sharp frame across a cold step so rapid flipping
        // never flashes blank before the new photo's first frame arrives.
        if let Some(handle) = self.display_handle().cloned()
            && let Some(size) = self.items[self.current].size
        {
            self.last_shown = Some((handle, size));
        }
        let commit = self.settle_tab();
        self.chrome.revert = None;
        self.pending_export = None;
        if let Some(choice) = &mut self.export_choice {
            choice.open = false;
        }
        self.inspector = None;
        if self.panel != Some(Panel::Inspector) || self.items[index].awaiting_restore {
            self.panel = None;
        }
        self.current = index;
        if !self.items[index].visited {
            self.invalidate_stale_neighbor(index);
            self.first_visit = Some(index);
        }
        self.items[index].visited = true;
        // Revalidate prefetched copy against disk in case another app replaced it.
        if let Some(fitted) = &self.items[index].fitted
            && fitted
                .revision
                .as_ref()
                .is_some_and(|rev| !rev.matches(&self.items[index].path))
        {
            self.items[index].fitted = None;
            if matches!(self.items[index].state, ItemState::Waiting) {
                self.items[index].size = None;
            }
        }
        // Preserve user zoom across folder browsing instead of resetting to Fit.
        self.pending_scroll_to = None;
        self.zoom_anchor = None;
        let clamp_view = if self.fit != Fit::Fit {
            if let Some(placement) = self.placement() {
                let x = self
                    .view
                    .0
                    .clamp(0.0, (placement.content.0 - self.view.2).max(0.0));
                let y = self
                    .view
                    .1
                    .clamp(0.0, (placement.content.1 - self.view.3).max(0.0));
                self.view.0 = x;
                self.view.1 = y;
                operation::scroll_to(
                    self.canvas_id.clone(),
                    scrollable::AbsoluteOffset {
                        x: Some(x),
                        y: Some(y),
                    },
                )
            } else {
                self.view.0 = 0.0;
                self.view.1 = 0.0;
                operation::scroll_to(
                    self.canvas_id.clone(),
                    scrollable::AbsoluteOffset {
                        x: Some(0.0),
                        y: Some(0.0),
                    },
                )
            }
        } else {
            Task::none()
        };
        let frames = self.restart_animation();
        // Sidebar entries share one height, so scrolling proportionally keeps
        // the current one fully in view.
        let fraction = self.photo_position() as f32 / (self.order.len().saturating_sub(1)).max(1) as f32;
        let follow = operation::snap_to(
            self.sidebar_id.clone(),
            scrollable::RelativeOffset {
                x: 0.0,
                y: fraction,
            },
        );
        Task::batch([
            commit,
            clamp_view,
            self.load_next(),
            self.schedule(),
            follow,
            self.refresh_inspector(),
            frames,
        ])
    }

    fn restart_animation(&mut self) -> Task<Message> {
        self.frame = 0;
        self.chrome.playing = None;
        self.next_frame = self
            .shown()
            .filter(|shown| shown.image.frames.len() > 1)
            .map(|shown| Instant::now() + shown.image.frames[0].1);
        self.upload_frames()
    }

    /// Uploads the frames from the one showing to FRAMES_AHEAD after it,
    /// and lets go of the others.
    fn upload_frames(&mut self) -> Task<Message> {
        let (index, frame) = (self.current, self.frame);
        let load = self.items[index].load;
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let count = shown.image.frames.len();
        if count < 2 {
            return Task::none();
        }
        let wanted: Vec<usize> = (0..=FRAMES_AHEAD.min(count - 1))
            .map(|ahead| (frame + ahead) % count)
            .collect();
        shown
            .frame_allocations
            .retain(|number, _| wanted.contains(number));
        let tasks: Vec<Task<Message>> = wanted
            .into_iter()
            .filter(|number| {
                !shown.frame_allocations.contains_key(number)
                    && shown.frames_pending.insert(*number)
            })
            .map(|number| {
                let handle = shown.image.frames[number].0.clone();
                allocate(handle, move |allocation| {
                    Message::FrameAllocated(index, load, number, allocation)
                })
            })
            .collect();
        Task::batch(tasks)
    }

    fn canvas_event(&mut self, event: CanvasEvent) -> Task<Message> {
        match event {
            CanvasEvent::ViewChanged {
                x,
                y,
                width,
                height,
            } => {
                if let Some((from, to)) = self.pending_scroll_to {
                    let resized = (width, height) != (self.view.2, self.view.3);
                    if !resized {
                        let at_target = (x - to.0).abs() <= 1.5 && (y - to.1).abs() <= 1.5;
                        let at_old = (x - from.0).abs() <= 1.5 && (y - from.1).abs() <= 1.5;
                        if at_target {
                            self.pending_scroll_to = None;
                        } else if at_old
                            && ((from.0 - to.0).abs() > 1.5 || (from.1 - to.1).abs() > 1.5)
                        {
                            return Task::none();
                        } else {
                            self.pending_scroll_to = None;
                            self.zoom_anchor = None;
                        }
                    } else {
                        self.pending_scroll_to = None;
                        self.zoom_anchor = None;
                    }
                } else if (x - self.view.0).abs() > 0.5
                    || (y - self.view.1).abs() > 0.5
                    || (width, height) != (self.view.2, self.view.3)
                {
                    self.zoom_anchor = None;
                }
                self.view = (x, y, width, height);
                self.schedule()
            }
            CanvasEvent::ZoomBy { factor, anchor } => {
                self.zoom_to(self.zoom() * factor, Some(anchor))
            }
            CanvasEvent::Pan { dx, dy } => {
                self.pending_scroll_to = None;
                self.zoom_anchor = None;
                operation::scroll_by(
                    self.canvas_id.clone(),
                    scrollable::AbsoluteOffset { x: dx, y: dy },
                )
            }
            CanvasEvent::Selection(selection) => {
                self.selection = selection;
                Task::none()
            }
            CanvasEvent::Tick(now) => {
                let Some(shown) = self.shown() else {
                    return Task::none();
                };
                let frames = shown.image.frames.len();
                if frames < 2 {
                    return Task::none();
                }
                let next = (self.frame + 1) % frames;
                // A frame not yet on the GPU would draw as nothing; keep the
                // one showing until it is.
                if !shown.frame_allocations.contains_key(&next) {
                    return self.upload_frames();
                }
                let delay = shown.image.frames[next].1;
                self.frame = next;
                let due = self.next_frame.map_or(now, |due| due + delay);
                // Skip ahead rather than race if we fell behind.
                self.next_frame = Some(if due < now { now + delay } else { due });
                self.upload_frames()
            }
        }
    }

    /// Zooms keeping the image point under `anchor` (view coordinates, the
    /// view centre by default) in place.
    fn zoom_to(&mut self, zoom: f32, anchor: Option<(f32, f32)>) -> Task<Message> {
        self.refit(
            Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM)),
            anchor,
        )
    }

    /// Changes the fit as `zoom_to` does, keeping the point under `anchor`.
    fn refit(&mut self, fit: Fit, anchor: Option<(f32, f32)>) -> Task<Message> {
        let Some(before) = self.placement() else {
            return Task::none();
        };
        let pointer_zoom = anchor.is_some();
        let anchor_pt = anchor.unwrap_or((self.view.2 / 2.0, self.view.3 / 2.0));
        let fraction = if pointer_zoom {
            match self.zoom_anchor {
                Some((prev_anchor, locked))
                    if (prev_anchor.0 - anchor_pt.0).hypot(prev_anchor.1 - anchor_pt.1) <= 2.5 =>
                {
                    locked
                }
                _ => {
                    let sampled = view::image_fraction_unclamped(
                        &before,
                        self.view.0 + anchor_pt.0,
                        self.view.1 + anchor_pt.1,
                    );
                    self.zoom_anchor = Some((anchor_pt, sampled));
                    sampled
                }
            }
        } else {
            self.zoom_anchor = None;
            view::image_fraction_unclamped(
                &before,
                self.view.0 + anchor_pt.0,
                self.view.1 + anchor_pt.1,
            )
        };
        let from_origin = self
            .pending_scroll_to
            .map_or((self.view.0, self.view.1), |(from, _)| from);
        self.fit = fit;
        let Some(after) = self.placement() else {
            return Task::none();
        };
        let (x, y) = view::fraction_to_content(&after, fraction);
        let target_x = (x - anchor_pt.0).clamp(0.0, (after.content.0 - self.view.2).max(0.0));
        let target_y = (y - anchor_pt.1).clamp(0.0, (after.content.1 - self.view.3).max(0.0));
        self.view.0 = target_x;
        self.view.1 = target_y;
        if pointer_zoom {
            self.pending_scroll_to = Some((from_origin, (target_x, target_y)));
        } else {
            self.pending_scroll_to = None;
        }
        let offset = scrollable::AbsoluteOffset {
            x: Some(target_x),
            y: Some(target_y),
        };
        Task::batch([
            operation::scroll_to(self.canvas_id.clone(), offset),
            self.schedule(),
        ])
    }

    /// The zoom and the point of the image in the middle of the view, as
    /// fractions of its size, unless the image is fitted to the window.
    fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        if self.fit == Fit::Fit {
            return None;
        }
        let placement = self.placement()?;
        let fraction = view::image_fraction(
            &placement,
            self.view.0 + self.view.2 / 2.0,
            self.view.1 + self.view.3 / 2.0,
        );
        Some((placement.zoom, fraction))
    }

    /// Shows the image at `zoom` with the point at `fraction` of its size in
    /// the middle of the view, or fitted to the window without one.
    fn show_centered(&mut self, center: Option<(f32, (f32, f32))>) -> Task<Message> {
        let Some((zoom, fraction)) = center else {
            self.fit = Fit::Fit;
            self.pending_scroll_to = None;
            self.zoom_anchor = None;
            return self.schedule();
        };
        self.fit = Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        let Some(placement) = self.placement() else {
            return self.schedule();
        };
        let (x, y) = view::fraction_to_content(&placement, fraction);
        let x = (x - self.view.2 / 2.0).clamp(0.0, (placement.content.0 - self.view.2).max(0.0));
        let y = (y - self.view.3 / 2.0).clamp(0.0, (placement.content.1 - self.view.3).max(0.0));
        self.view.0 = x;
        self.view.1 = y;
        let offset = scrollable::AbsoluteOffset {
            x: Some(x),
            y: Some(y),
        };
        Task::batch([
            operation::scroll_to(self.canvas_id.clone(), offset),
            self.schedule(),
        ])
    }

    /// Makes the downscaled copy or SVG render the current view needs.
    fn schedule(&mut self) -> Task<Message> {
        let Some(placement) = self.placement() else {
            return Task::none();
        };
        let index = self.current;
        let load = self.items[index].load;
        let device_scale = self.device_scale;
        let view = self.view;
        let secondary = self.split_pane.as_ref().and_then(|pane| {
            let (width, height) = self.items[index].size?;
            Some((pane.placement((width as f32, height as f32)), pane.view))
        });
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if let Some(svg) = shown.image.svg.clone() {
            let wanted = placement.zoom.max(secondary.map_or(0., |(p, _)| p.zoom)) * device_scale;
            let (svg_w, svg_h) = svg.size();
            // Tier-1 whole-artboard base texture capped at 4 MP / 2048 px a side.
            let max_base_px: f64 = 4.0 * 1024.0 * 1024.0;
            let base_cap_area = (max_base_px
                / (f64::from(svg_w.max(1.0)) * f64::from(svg_h.max(1.0))))
            .sqrt() as f32;
            let base_cap_side = 2048.0 / svg_w.max(svg_h).max(1.0);
            let base_wanted = svg.effective_scale(wanted.min(base_cap_area).min(base_cap_side));
            let base_current = shown
                .render_pending
                .or_else(|| shown.render.as_ref().map(|(scale, _)| *scale));
            let mut tasks = Vec::new();
            if base_current
                .is_none_or(|scale| (scale - base_wanted).abs() / base_wanted.max(0.001) > 0.05)
            {
                shown.svg_req = shown.svg_req.wrapping_add(1).max(1);
                let req = shown.svg_req;
                shown.render_pending = Some(base_wanted);
                let svg = svg.clone();
                tasks.push(Task::perform(
                    spawn(move || svg.render(base_wanted)),
                    move |result| {
                        let handle = result
                            .ok()
                            .and_then(Result::ok)
                            .map(|frame| frame_handle(&frame));
                        Message::SvgRendered(index, load, req, base_wanted, handle)
                    },
                ));
            }
            // Tier-2 viewport-cropped Retina tile whenever zoomed deeper than Tier-1.
            if secondary.is_none() {
                shown.discard_svg_tile(1);
            }
            for (split, (placement, view)) in std::iter::once((false, (placement, view)))
                .chain(secondary.map(|pane| (true, pane)))
            {
                let wanted = placement.zoom * device_scale;
                if wanted > base_wanted * 1.05 {
                    let img = placement.image;
                    let vis_x0 = view.0.max(img.x);
                    let vis_y0 = view.1.max(img.y);
                    let vis_x1 = (view.0 + view.2).min(img.x + img.width);
                    let vis_y1 = (view.1 + view.3).min(img.y + img.height);
                    if vis_x1 > vis_x0 && vis_y1 > vis_y0 {
                        let art_w = (svg_w * wanted).ceil().max(1.0) as i32;
                        let art_h = (svg_h * wanted).ceil().max(1.0) as i32;
                        let raw_x0 = ((vis_x0 - img.x) * device_scale).floor() as i32;
                        let raw_y0 = ((vis_y0 - img.y) * device_scale).floor() as i32;
                        let raw_x1 = ((vis_x1 - img.x) * device_scale).ceil() as i32;
                        let raw_y1 = ((vis_y1 - img.y) * device_scale).ceil() as i32;
                        let pad_x = ((raw_x1 - raw_x0) as f32 * 0.125).ceil() as i32;
                        let pad_y = ((raw_y1 - raw_y0) as f32 * 0.125).ceil() as i32;
                        let ox = (raw_x0 - pad_x).clamp(0, art_w.saturating_sub(1));
                        let oy = (raw_y0 - pad_y).clamp(0, art_h.saturating_sub(1));
                        // An enormous SVG can reach i32::MAX at the far edge.
                        // Clip the extra margin before it can overflow.
                        let ex = raw_x1.saturating_add(pad_x).clamp(ox + 1, art_w);
                        let ey = raw_y1.saturating_add(pad_y).clamp(oy + 1, art_h);
                        let tw = (ex - ox) as u32;
                        let th = (ey - oy) as u32;
                        let covers = shown.svg_tile[usize::from(split)]
                            .as_ref()
                            .is_some_and(|t| {
                                (t.scale - wanted).abs() / wanted.max(0.001) <= 0.05
                                    && t.origin_px.0 <= raw_x0
                                    && t.origin_px.1 <= raw_y0
                                    && t.origin_px.0 + t.size_px.0 as i32 >= raw_x1
                                    && t.origin_px.1 + t.size_px.1 as i32 >= raw_y1
                            });
                        if !covers
                            && !shown.svg_tile_pending[usize::from(split)]
                            && u64::from(tw) * u64::from(th) <= prev_image::svg::MAX_REGION_PIXELS
                        {
                            shown.svg_tile_req[usize::from(split)] = shown.svg_tile_req
                                [usize::from(split)]
                            .wrapping_add(1)
                            .max(1);
                            let req = shown.svg_tile_req[usize::from(split)];
                            shown.svg_tile_pending[usize::from(split)] = true;
                            let svg = svg.clone();
                            tasks.push(Task::perform(
                                spawn(move || svg.render_region(wanted, ox, oy, tw, th)),
                                move |result| {
                                    let handle = result
                                        .map_err(|_| crate::fl!("image-rendering-stopped"))
                                        .and_then(|result| {
                                            result.map_err(|e| match e {
                                                prev_image::decode::DecodeError::Invalid(
                                                    detail,
                                                ) => detail,
                                                other => other.describe(),
                                            })
                                        })
                                        .map(|frame| frame_handle(&frame));
                                    Message::SvgTileRendered(
                                        index,
                                        load,
                                        split,
                                        req,
                                        wanted,
                                        (ox, oy),
                                        (tw, th),
                                        handle,
                                    )
                                },
                            ));
                        }
                    }
                } else {
                    shown.discard_svg_tile(usize::from(split));
                }
            }
            return Task::batch(tasks);
        }
        if shown.image.frames.len() != 1 {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for placement in std::iter::once(placement).chain(secondary.map(|(p, _)| p)) {
            let level = view::downscale_level(shown.image.width, placement.image.width * device_scale);
            if level == 1 || shown.levels.contains_key(&level) || !shown.levels_pending.insert(level) {
                continue;
            }
            let Some(full) = shown.image.full.clone() else {
                break;
            };
            let (width, height) = (shown.image.width, shown.image.height);
            let generation = shown.shown_generation;
            tasks.push(Task::perform(
                spawn(move || downscale(&full, width, height, level)),
                move |result| {
                    Message::LevelReady(index, load, generation, level, result.ok().flatten())
                },
            ));
        }
        Task::batch(tasks)
    }

    /// Whether a result made for `load` of image `index`, from its pixels
    /// at edit `generation`, is still for what the image holds.
    fn is_current_version(&self, index: usize, load: u64, generation: u64) -> bool {
        let Some(item) = self.items.get(index) else {
            return false;
        };
        let ItemState::Loaded(shown) = &item.state else {
            return false;
        };
        item.load == load && shown.shown_generation == generation
    }

    /// The handle to draw: a newer edit preview, the animation frame, the
    /// best downscaled copy, the SVG render, or the full image.
    fn display_handle(&self) -> Option<&Handle> {
        self.display_handle_at(self.placement())
    }

    fn display_handle_at(&self, placement: Option<Placement>) -> Option<&Handle> {
        let item = &self.items[self.current];
        let Some(shown) = self.shown() else {
            return item
                .fitted
                .as_ref()
                .map(|fitted| {
                    fitted
                        .allocation
                        .as_ref()
                        .map_or(&fitted.handle, Allocation::handle)
                })
                .or_else(|| self.early_handle())
                .or_else(|| self.last_shown.as_ref().map(|(handle, _)| handle));
        };
        if let Some((generation, allocation)) = &shown.preview
            && *generation > shown.shown_generation
        {
            return Some(allocation.handle());
        }
        if shown.image.svg.is_some() {
            return shown
                .render
                .as_ref()
                .map(|(_, allocation)| allocation.handle())
                .or(Some(&shown.image.thumbnail));
        }
        if shown.image.frames.len() > 1 {
            return shown.image.frames.get(self.frame).map(|(handle, _)| handle);
        }
        let placement = placement?;
        let level =
            view::downscale_level(shown.image.width, placement.image.width * self.device_scale);
        shown
            .levels
            .get(&level)
            .map(Allocation::handle)
            .or_else(|| {
                // Prefer a pre-uploaded screen-fitted GPU allocation over a
                // blurry 480 px thumbnail when the item hasn't been edited.
                let unedited = shown.editor.is_none() && shown.shown_generation == 0;
                let fitted_gpu = (unedited && self.split_pane.is_none())
                    .then_some(item.fitted.as_ref())
                    .flatten()
                    .and_then(|fitted| fitted.allocation.as_ref())
                    .map(Allocation::handle);
                let reduced = shown
                    .reduced
                    .as_ref()
                    .filter(|(reduced, _)| *reduced <= level)
                    .map(|(_, handle)| handle);
                let full_on_gpu = shown.full_allocation.is_some();
                reduced.or(fitted_gpu).or_else(|| {
                    (early::in_play(item.source) && level > 1 && !full_on_gpu)
                        .then_some(item.thumbnail.as_ref())
                        .flatten()
                })
            })
            .or_else(|| shown.image.frames.first().map(|(handle, _)| handle))
    }

    // Editing.

    fn edit(&mut self, edit: Edit) -> Task<Message> {
        self.edit_at(self.current, edit)
    }

    fn photo_changed(&mut self, index: usize) {
        // No pixels were edited. Leave live reload free to show the new file.
        self.notice = Some(crate::fl!(
            "image-save-failed",
            path = self.items[index].path.display().to_string(),
            error = "the file changed on disk"
        ));
    }

    pub(super) fn edit_at(&mut self, index: usize, edit: Edit) -> Task<Message> {
        let is_current = index == self.current;
        if index >= self.items.len() || !self.take_edit_access(index) {
            return Task::none();
        }
        if matches!(
            edit,
            Edit::RotateLeft | Edit::RotateRight | Edit::FlipHorizontal | Edit::FlipVertical
        ) && !self.item_decoded(index)
        {
            if !self.can_queue_turn(index) {
                return Task::none();
            }
            let item = &self.items[index];
            let Ok(identity) = prev_store::atomic::FileIdentity::of_path(&item.path) else {
                self.photo_changed(index);
                return Task::none();
            };
            // A fitted preview or an earlier full decode may already identify
            // the picture the reader saw. Refuse a replacement in its place.
            if item
                .known_revision
                .iter()
                .chain(item.fitted.as_ref().and_then(|fitted| fitted.revision.as_ref()))
                .any(|revision| revision.snapshot().as_ref() != Some(&identity))
            {
                self.photo_changed(index);
                return Task::none();
            }
            self.pending_edits.push((index, edit, identity));
            return self.load_item_now(index);
        }
        if is_current {
            match edit {
                Edit::Color(adjust) => self.color = adjust,
                Edit::ResetColor => self.color = ColorAdjust::default(),
                _ => {}
            }
        }
        if self.item_is_marked(index) {
            self.notice = Some(crate::fl!("image-marked-no-edit"));
            return Task::none();
        }
        if !self.item_editable(index) {
            if is_current {
                self.cancel_crop();
            }
            return Task::none();
        }
        // Drop any pre-edit fitted neighbor copy so edited pixels always win.
        self.items[index].fitted = None;
        if is_current {
            self.last_shown = None;
        }
        let selection = if is_current { self.selection } else { None };
        let size_input = self.size_input.clone();
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if !shown.is_editable() {
            self.notice = Some(crate::fl!("image-cannot-edit"));
            return Task::none();
        }
        if shown.editor.is_none() {
            let full = shown
                .image
                .full
                .clone()
                .expect("editable images have pixels");
            let frame = Frame {
                width: shown.image.width,
                height: shown.image.height,
                pixels: full.to_vec(),
                delay: Duration::ZERO,
            };
            shown.editor = Some(Editor::new(frame));
        }
        let editor = shown.editor.as_mut().expect("editor was just created");
        let size = editor.output_size();
        let changed = match edit {
            Edit::RotateLeft => editor.change(|stack| {
                stack.push(Operation::Rotate(3));
                true
            }),
            Edit::RotateRight => editor.change(|stack| {
                stack.push(Operation::Rotate(1));
                true
            }),
            Edit::FlipHorizontal => editor.change(|stack| {
                stack.push(Operation::FlipHorizontal);
                true
            }),
            Edit::FlipVertical => editor.change(|stack| {
                stack.push(Operation::FlipVertical);
                true
            }),
            Edit::Crop => {
                match selection.and_then(|selection| editor::selection_to_crop(selection, size)) {
                    Some(crop) => editor.change(|stack| {
                        stack.push(Operation::Crop(crop));
                        true
                    }),
                    None => {
                        self.notice = Some(crate::fl!("image-crop-needs-selection"));
                        return Task::none();
                    }
                }
            }
            Edit::Undo => editor.change(|stack| stack.undo()),
            Edit::Redo => editor.change(|stack| stack.redo()),
            Edit::Color(adjust) => {
                let changed = editor.change(|stack| {
                    if stack.current_color() == adjust {
                        return false;
                    }
                    stack.set_color(adjust);
                    true
                });
                // Sliders only preview; the full render waits for release.
                return if changed {
                    self.render_preview(index)
                } else {
                    Task::none()
                };
            }
            Edit::Sharpen => editor.change(|stack| stack.sharpen()),
            Edit::ColorCommitted => true,
            Edit::Apply(Operation::Color(adjust)) => editor.change(|stack| {
                if stack.current_color() == adjust {
                    return false;
                }
                stack.set_color(adjust);
                true
            }),
            Edit::Apply(operation) => editor.change(|stack| {
                stack.push(operation);
                true
            }),
            Edit::ResetColor => editor.change(|stack| {
                if stack.current_color().is_identity() {
                    return false;
                }
                stack.set_color(ColorAdjust::default());
                true
            }),
            Edit::ApplySize => {
                let parsed = (
                    size_input.0.trim().parse::<u32>(),
                    size_input.1.trim().parse::<u32>(),
                );
                let (Ok(width), Ok(height)) = parsed else {
                    self.notice = Some(crate::fl!("image-size-needed"));
                    return Task::none();
                };
                if (width, height) == size
                    || width == 0
                    || height == 0
                    || width > 65_535
                    || height > 65_535
                {
                    return Task::none();
                }
                editor.change(|stack| {
                    stack.push(Operation::Resize { width, height });
                    true
                })
            }
        };
        if !changed {
            return Task::none();
        }
        let output = editor.output_size();
        self.items[index].size = Some(output);
        if is_current
            && matches!(
                edit,
                Edit::Crop
                    | Edit::RotateLeft
                    | Edit::RotateRight
                    | Edit::Undo
                    | Edit::Redo
                    | Edit::Apply(_)
            )
        {
            self.selection = None;
            self.selecting = false;
        }
        if is_current
            && matches!(
                edit,
                Edit::Undo | Edit::Redo | Edit::Sharpen | Edit::Apply(Operation::Color(_))
            )
        {
            self.color = self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .map_or_else(ColorAdjust::default, |editor| editor.stack.current_color());
        }
        Task::batch([
            self.render_preview(index),
            self.render_full(index),
            if is_current {
                self.schedule()
            } else {
                Task::none()
            },
        ])
    }

    fn render_preview(&mut self, index: usize) -> Task<Message> {
        let Some(load) = self.items.get(index).map(|i| i.load) else {
            return Task::none();
        };
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let Some(editor) = &shown.editor else {
            return Task::none();
        };
        if shown.preview_running {
            shown.preview_wanted = true;
            return Task::none();
        }
        shown.preview_running = true;
        let generation = editor.generation;
        let job = editor.render_preview();
        Task::perform(spawn(move || frame_handle(&job())), move |result| {
            Message::PreviewRendered(index, load, generation, result.ok())
        })
    }

    fn render_full(&mut self, index: usize) -> Task<Message> {
        let Some(load) = self.items.get(index).map(|i| i.load) else {
            return Task::none();
        };
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let Some(editor) = shown.editor.as_ref() else {
            return Task::none();
        };
        let generation = editor.generation;
        let job = editor.render_full();
        shown.full_rendering = Some(generation);
        Task::perform(
            spawn(move || {
                let frame = Arc::new(job());
                let thumbnail = thumbnail_of(&frame);
                (frame, thumbnail)
            }),
            move |result| match result {
                Ok((frame, thumbnail)) => {
                    Message::FullRendered(index, load, generation, frame, thumbnail)
                }
                Err(_) => Message::Saved(
                    index,
                    generation,
                    Err(crate::fl!("image-rendering-stopped")),
                ),
            },
        )
    }

    /// Keeps a finished full-size render as the edited image, which the
    /// autosave writes.
    fn full_kept(
        &mut self,
        index: usize,
        generation: u64,
        frame: &Arc<Frame>,
        thumbnail: Handle,
    ) -> Task<Message> {
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if shown.full_rendering == Some(generation) {
            shown.full_rendering = None;
        }
        let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
        if generation != latest {
            return Task::none();
        }
        shown.edited = Some(Arc::clone(frame));
        shown.kept_generation = generation;
        self.items[index].thumbnail = Some(thumbnail);
        self.items[index].size = Some((frame.width, frame.height));
        if self.flushing {
            return self.autosave(index, generation);
        }
        Task::perform(
            crate::image::editor::delay(crate::autosave_delay(AUTOSAVE_DELAY)),
            move |_| Message::AutosaveDue(index, generation),
        )
    }

    /// Swaps in a finished full-size render once it is on the GPU, so the
    /// view never shows a frame without an image.
    fn full_rendered(
        &mut self,
        index: usize,
        generation: u64,
        frame: Arc<Frame>,
        allocation: Option<Allocation>,
    ) -> Task<Message> {
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
        if generation != latest {
            return Task::none();
        }
        let pixels = Bytes::from_owner(SharedPixels(frame.clone()));
        let handle = allocation.as_ref().map_or_else(
            || rgba_handle(frame.width, frame.height, pixels.clone()),
            |allocation| allocation.handle().clone(),
        );
        shown.full_allocation = allocation;
        shown.image.width = frame.width;
        shown.image.height = frame.height;
        shown.image.frames = vec![(handle, Duration::ZERO)];
        shown.image.full = Some(pixels);
        shown.levels.clear();
        shown.levels_pending.clear();
        shown.reduced = None;
        shown.shown_generation = generation;
        self.schedule()
    }

    fn autosave(&mut self, index: usize, generation: u64) -> Task<Message> {
        let Some(item) = self.items.get(index) else {
            return Task::none();
        };
        let path = item.path.clone();
        let Source::Raster(format) = item.source else {
            return Task::none();
        };
        let ItemState::Loaded(shown) = &item.state else {
            return Task::none();
        };
        let (Some(editor), Some(frame)) = (&shown.editor, &shown.edited) else {
            return Task::none();
        };
        if editor.generation != generation
            || editor.is_saved()
            || self
                .saves_running
                .iter()
                .any(|(running, ..)| *running == index)
        {
            return Task::none();
        }
        let Some(save_format) = SaveFormat::for_saving(format, false) else {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.notice = Some(match crate::shortcuts::label(Action::Export) {
                Some(keys) => crate::fl!("image-cannot-save-format", name = name, keys = keys),
                None => crate::fl!("image-cannot-save-format-unbound", name = name),
            });
            return Task::none();
        };
        let Some(revision) = shown.image.revision.clone() else {
            return Task::none();
        };
        if self.shared_files.get(&index).is_some_and(|file| !file.acquire()) {
            return Task::none();
        }
        let keep_original = !editor.original_kept;
        let frame = Arc::clone(frame);
        self.saves_running
            .push((index, generation, editor.stack.operations().to_vec()));
        Task::perform(
            spawn(move || {
                editor::save_revision(&revision, &path, &frame, save_format, keep_original)
            }),
            move |result| {
                Message::Saved(
                    index,
                    generation,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-saving-stopped"))),
                )
            },
        )
    }

    fn metadata_edit(
        &mut self,
        edit: impl FnOnce(Vec<u8>) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Task<Message> {
        if !self.take_edit_access(self.current) {
            return Task::none();
        }
        if self
            .restoring
            .is_some_and(|(index, _)| index == self.current)
        {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        let index = self.current;
        let load = self.items[index].load;
        let path = self.items[index].path.clone();
        let Some(revision) = self.shown().and_then(|shown| shown.image.revision.clone()) else {
            return Task::none();
        };
        let keep_original = self
            .shown()
            .and_then(|shown| shown.editor.as_ref())
            .is_none_or(|editor| !editor.original_kept);
        // Closing and quitting wait for it.
        self.metadata_running += 1;
        Task::perform(
            spawn(move || revision.write(&path, keep_original, edit)),
            move |result| {
                Message::MetadataSaved(
                    load,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-saving-stopped"))),
                )
            },
        )
    }

    fn revert_version(&mut self, version: Version) -> Task<Message> {
        if !self.can_revert() || !self.take_edit_access(self.current) {
            return Task::none();
        }
        let index = self.current;
        let item = &self.items[index];
        let load = item.load;
        let path = item.path.clone();
        let Some(revision) = self.shown().and_then(|shown| shown.image.revision.clone()) else {
            return Task::none();
        };
        self.restoring = Some((index, load));
        self.metadata_running += 1;
        Task::perform(
            spawn(move || {
                let store = VersionStore::default_location()
                    .ok_or_else(|| crate::fl!("image-no-version-store"))?;
                let bytes = store.contents(&path, &version).map_err(|error| {
                    crate::fl!("image-revert-failed", error = error.to_string())
                })?;
                revision.write(&path, true, |_| Ok(bytes))
            }),
            move |result| {
                Message::VersionRestored(
                    index,
                    load,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-reverting-stopped"))),
                )
            },
        )
    }

    fn refresh_inspector(&mut self) -> Task<Message> {
        if self.panel != Some(Panel::Inspector) {
            return Task::none();
        }
        let index = self.current;
        let path = self.items[index].path.clone();
        Task::perform(
            spawn(move || {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let versions = VersionStore::default_location()
                    .map(|store| store.list(&path))
                    .unwrap_or_default();
                (
                    metadata::read(&bytes),
                    metadata::supports_xmp(&bytes),
                    versions,
                )
            }),
            move |result| {
                let (details, writable, versions) = result.unwrap_or_default();
                Message::InspectorLoaded(index, details, writable, versions)
            },
        )
    }

    fn export(&mut self) -> Task<Message> {
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let format = match self.items[self.current].source {
            Source::Svg => "png",
            Source::Raster(_) if !shown.is_editable() => {
                self.notice = Some(crate::fl!("image-cannot-export-animation"));
                return Task::none();
            }
            Source::Raster(format) => editor::default_format_choice(format, false),
        };
        let (has_svg, default_size, custom_w, custom_h) =
            if let Some(svg) = shown.image.svg.as_ref() {
                let (w, h) = svg.size();
                (
                    true,
                    "2",
                    ((w * 2.0).ceil().max(1.0) as u32).to_string(),
                    ((h * 2.0).ceil().max(1.0) as u32).to_string(),
                )
            } else {
                (false, editor::SVG_SIZES[0].0, String::new(), String::new())
            };
        let choice = self.export_choice.get_or_insert_with(|| ExportChoice {
            format: format.to_owned(),
            quality: editor::DEFAULT_QUALITY_CHOICE.to_owned(),
            size: default_size.to_owned(),
            custom_width: custom_w.clone(),
            custom_height: custom_h.clone(),
            lock_aspect: true,
            background: editor::SvgBackground::Transparent,
            auto_black: false,
            open: false,
        });
        if has_svg && (choice.custom_width.is_empty() || choice.custom_height.is_empty()) {
            choice.custom_width = custom_w;
            choice.custom_height = custom_h;
        }
        choice.open = true;
        Task::none()
    }

    /// Opens the save dialog, suggesting a name with the chosen format's
    /// extension, or `name` in `folder` when choosing again.
    fn open_export_dialog(
        &mut self,
        name: Option<String>,
        folder: Option<PathBuf>,
    ) -> Task<Message> {
        let format = self
            .export_choice
            .as_ref()
            .map_or("png", |choice| choice.format.as_str());
        let name = name.unwrap_or_else(|| {
            if self.is_svg()
                && let Some(choice) = &self.export_choice
            {
                let custom = if choice.size == "custom" {
                    choice
                        .custom_width
                        .parse::<u32>()
                        .ok()
                        .zip(choice.custom_height.parse::<u32>().ok())
                } else {
                    None
                };
                editor::svg_export_name(
                    &self.items[self.current].path,
                    format,
                    &choice.size,
                    custom,
                )
            } else {
                editor::export_name(&self.items[self.current].path, format)
            }
        });
        let index = self.current;
        let load = self.items[index].load;
        self.export_picker_open += 1;
        // Cancel any in-flight live reload so it cannot race with the native
        // save picker and replace `item.load` before Save returns.
        if self.live_reload_in_flight {
            self.live_reload_generation = self.live_reload_generation.wrapping_add(1).max(1);
            self.live_reload_in_flight = false;
        }
        Task::perform(
            dialog::save_file_with_menus(crate::fl!("export-title"), name, folder, Vec::new()),
            move |result| Message::ExportTargetFor(index, load, result),
        )
    }

    fn run_export(&mut self, pending: PendingExport) -> Task<Message> {
        let index = self.current;
        if let Some(svg) = self.shown().and_then(|shown| shown.image.svg.clone()) {
            let original = self.items[index].path.clone();
            let PendingExport {
                path,
                format,
                scale,
                exact_size,
                svg_background,
                ..
            } = pending;
            if prev_store::paths::canonical(&path) == prev_store::paths::canonical(&original)
                || crate::saving::same_file(&path, &original)
            {
                let err =
                    "Choose a different file name so your SVG file is not replaced by an image."
                        .to_owned();
                self.notice = Some(err.clone());
                self.exports_running += 1;
                return Task::done(Message::Exported(index, None, Err(err)));
            }
            let bg = svg_background.unwrap_or(editor::SvgBackground::Transparent);
            self.exports_running += 1;
            return Task::perform(
                spawn(move || {
                    let (w, h) = match exact_size {
                        Some((w, h)) => (w, h),
                        None => {
                            let s = svg.effective_scale(scale.unwrap_or(1.0));
                            let (sw, sh) = svg.size();
                            (
                                (sw * s).ceil().max(1.0) as u32,
                                (sh * s).ceil().max(1.0) as u32,
                            )
                        }
                    };
                    let bg_rgb = bg.rgb();
                    let frame = svg
                        .render_exact(w, h, bg_rgb)
                        .map_err(|error| error.describe())?;
                    let matte = bg_rgb.unwrap_or([255, 255, 255]);
                    editor::export_with_matte(&original, &frame, &path, format, matte)
                        .map(|()| path)
                }),
                move |result| {
                    Message::Exported(
                        index,
                        None,
                        result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))),
                    )
                },
            );
        }
        // With the latest edit, even one whose full-size image is still
        // being drawn.
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        let Some(frame) = shown.latest_frame() else {
            return Task::none();
        };
        let generation = shown.editor.as_ref().map(|editor| editor.generation);
        let revision = shown.image.revision.clone();
        if self.markup().is_some_and(Markup::has_content) {
            return self
                .export_marked(pending, frame, generation)
                .unwrap_or_else(Task::none);
        }
        let original = self.items[index].path.clone();
        let PendingExport { path, format, .. } = pending;
        self.exports_running += 1;
        Task::perform(
            spawn(move || {
                let frame = frame.draw();
                editor::export_revision(&original, &frame, &path, format, revision.as_ref())
                    .map(|()| path)
            }),
            move |result| {
                Message::Exported(
                    index,
                    generation,
                    result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))),
                )
            },
        )
    }

    fn exported(&mut self, index: usize, generation: Option<u64>, result: Result<PathBuf, String>) {
        if let Ok(path) = &result
            && let Some(generation) = generation
            && let Some(item) = self.items.get_mut(index)
            && let ItemState::Loaded(shown) = &mut item.state
            && let Some(editor) = &mut shown.editor
        {
            shown.exported_generation = shown.exported_generation.max(generation);
            if crate::saving::same_file(path, &item.path) {
                editor.saved(generation, None);
                item.save_failed = false;
                if self.unsaved().next().is_none() {
                    self.flushing = false;
                }
            }
        }
        self.notice = Some(match result {
            Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
            Err(error) => error,
        });
    }

    /// Prints the image shown as export would write it, with its edits
    /// and any markup; an animation prints the frame shown.
    fn print(&mut self) -> Task<Message> {
        let commit = self
            .with_markup(|window, _| window.commit_markup_typing().0)
            .unwrap_or_else(Task::none);
        let Some((page, title)) = self.printed_page() else {
            return commit;
        };
        let print = Task::perform(
            async move { crate::print::print_page(page.await?, title).await },
            Message::PrintFinished,
        );
        Task::batch([commit, print])
    }

    /// The image shown as a printed page, as export would write it, with
    /// its edits and any markup, and for an animation the frame shown;
    /// with the name the print queue shows.
    pub fn printed_page(
        &self,
    ) -> Option<(
        iced::futures::future::BoxFuture<'static, Result<crate::print::Page, String>>,
        String,
    )> {
        use iced::futures::FutureExt;
        let shown = self.shown()?;
        let title = self.items[self.current]
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(svg) = shown.image.svg.clone() {
            let (width, height) = svg.size();
            // Fine enough for paper, short of a picture too large to draw.
            let scale =
                crate::print::DOTS_PER_PIXEL.min(PRINTED_SVG_SIDE / width.max(height).max(1.0));
            let drawn = spawn(move || svg.render(scale).map_err(|error| error.describe()));
            let page = async move {
                let frame = drawn
                    .await
                    .unwrap_or_else(|_| Err(crate::fl!("print-stopped")))?;
                Ok(crate::print::picture_page(frame, width, height))
            };
            return Some((page.boxed(), title));
        }
        let frame = self.printed_frame()?;
        let marked = self.marked_frame(self.current, frame, crate::fl!("print-stopped"));
        let page = async move {
            let frame = marked.await?;
            let (width, height) = (frame.width as f32, frame.height as f32);
            Ok(crate::print::picture_page(frame, width, height))
        };
        Some((page.boxed(), title))
    }

    /// The image shown, with every edit, even one whose full-size image
    /// is still being drawn; for an animation, the frame shown.
    fn printed_frame(&self) -> Option<LatestFrame> {
        self.printed_frame_at(self.current)
    }

    fn printed_frame_at(&self, index: usize) -> Option<LatestFrame> {
        let shown = self.item_shown(index)?;
        let frame_index = if index == self.current { self.frame } else { 0 };
        if shown.image.frames.len() > 1
            && let Some((
                Handle::Rgba {
                    width,
                    height,
                    pixels,
                    ..
                },
                _,
            )) = shown.image.frames.get(frame_index)
        {
            return Some(LatestFrame::Drawn(Arc::new(Frame {
                width: *width,
                height: *height,
                pixels: pixels.to_vec(),
                delay: Duration::ZERO,
            })));
        }
        shown.latest_frame()
    }

    /// Gives back tile memory over its share in each image's Markup.
    pub fn fit_tile_memory(&mut self) {
        for item in &mut self.items {
            if let Some(markup) = item.markup.as_mut() {
                markup.window.fit_tile_memory();
            }
        }
    }

    /// Whether prev's own decode of the photo shown is in.
    pub(super) fn decoded(&self) -> bool {
        self.item_decoded(self.current)
    }

    pub(super) fn item_decoded(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| matches!(item.state, ItemState::Loaded(_)))
    }

    fn item_shown(&self, index: usize) -> Option<&Shown> {
        match &self.items.get(index)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub(super) fn item_is_early_preview(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.early.is_some() && !matches!(item.state, ItemState::Loaded(_)))
    }

    pub(super) fn item_is_svg(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| matches!(item.source, Source::Svg))
    }

    pub(super) fn item_is_marked(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.markup.is_some() || item.markup_starting)
    }

    /// Whether the photo at `index` can be edited: decoded, editable raster
    /// format, not waiting behind a rename or restore.
    pub(super) fn item_editable(&self, index: usize) -> bool {
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return false;
        }
        !self.item_is_early_preview(index)
            && self.restoring.is_none_or(|(i, _)| i != index)
            && self.item_shown(index).is_some_and(Shown::is_editable)
    }

    pub(super) fn has_unsaved_pixel_edits(&self) -> bool {
        self.unsaved_rendering().next().is_some() || !self.pending_edits.is_empty()
    }

    /// Whether the image shown can be edited: not an SVG drawing or an
    /// animation.
    fn editable(&self) -> bool {
        self.item_editable(self.current)
    }

    /// Whether the current photo can be edited right now (full decode loaded,
    /// editable raster format, and not waiting behind an early preview).
    pub fn can_edit_current(&self) -> bool {
        !self.is_early_preview() && self.editable()
    }

    /// Where a zoomed photo is scrolled to, for its tab to be shown at the
    /// same place in another window (wish 144); a fitted photo has none.
    pub fn scroll_place(&self) -> Option<(f32, f32)> {
        (self.fit != Fit::Fit).then_some((self.view.0, self.view.1))
    }

    /// Scrolls back to `(x, y)`, once the photo is in another window.
    pub fn return_to(&self, x: f32, y: f32) -> Task<Message> {
        operation::scroll_to(
            self.canvas_id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(x),
                y: Some(y),
            },
        )
    }

    pub fn overflow_shown(&self) -> bool {
        self.overflow_open
    }

    pub fn dismiss_overflow(&mut self) {
        self.overflow_open = false;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
    }

    pub fn is_current_svg(&self) -> bool {
        self.is_svg()
    }

    pub fn has_multiple(&self) -> bool {
        self.order.len() > 1
    }

    /// Whether the photo at `index` is fully decoded, has no pending, unsaved,
    /// or unexported pixel, markup, or metadata edits, and still matches the
    /// exact on-disk file identity recorded when Cove decoded it.
    pub(super) fn item_matches_clean_disk_file(&self, index: usize) -> bool {
        !self.item_is_marked(index) && self.item_clean_under_markup(index)
    }

    /// As [`Self::item_matches_clean_disk_file`], leaving out any markup
    /// over the photo: the photo file itself is as Cove read it.
    fn item_clean_under_markup(&self, index: usize) -> bool {
        let Some(item) = self.items.get(index) else {
            return false;
        };
        if !self.item_decoded(index)
            || self.item_is_early_preview(index)
            || self.saves_running.iter().any(|&(i, ..)| i == index)
            || self.pending_edits.iter().any(|(i, _, _)| *i == index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || item.save_failed
        {
            return false;
        }
        // Any edit not saved back into `item.path` — even an unwritable format
        // (e.g. GIF) already exported to a separate file — means the pixels on
        // screen no longer match `item.path` on disk.
        if let ItemState::Loaded(shown) = &item.state
            && let Some(editor) = shown.editor.as_ref()
            && !editor.is_saved()
        {
            return false;
        }
        if index == self.current && (self.has_unsaved_metadata() || self.metadata_running > 0) {
            return false;
        }
        item.known_revision
            .as_ref()
            .is_some_and(|rev| rev.matches(&item.path))
    }

    /// Whether the photo at `index` has markup drawn on it that is not
    /// exported, which moving it to the Trash would lose (wish 183: Mark up
    /// merely open, with nothing drawn, is not).
    pub(super) fn item_has_drawn_markup(&self, index: usize) -> bool {
        self.items
            .get(index)
            .and_then(|item| item.markup.as_ref())
            .is_some_and(Markup::unexported)
    }

    /// The photo Move to Trash would move now: the one shown.
    pub fn trash_target(&self) -> Option<PathBuf> {
        let index = self.current;
        if self.order.is_empty() || !self.order.contains(&index) {
            return None;
        }
        self.items
            .get(index)
            .filter(|item| !item.awaiting_restore)
            .map(|item| item.path.clone())
    }

    /// Says why the photo shown can't go to the Trash as it is, before Cove
    /// asks: true when it can't (wish 177). Its markup is exported to a
    /// copy or discarded, which only the person can choose.
    pub fn explain_trash_refusal(&mut self) -> bool {
        if self.item_has_drawn_markup(self.current) {
            self.notice = Some(MARKUP_BEFORE_TRASH.into());
            return true;
        }
        false
    }

    fn trash_current(&mut self) -> Task<Message> {
        let index = self.current;
        if self.order.is_empty()
            || index >= self.items.len()
            || self.chrome.name.is_some()
            || self.export_dialog_open()
            || self.chrome.revert.is_some()
            || self.close_prompt
            || self.cropping
            || self.is_early_preview()
        {
            return Task::none();
        }
        if self.item_has_drawn_markup(index) {
            self.notice = Some(MARKUP_BEFORE_TRASH.into());
            return Task::none();
        }
        // Markup still being set up: the photo moves once it is ready, or
        // once Mark up is closed (wish 183).
        if self.items[index].markup_starting {
            return Task::none();
        }
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return Task::none();
        }
        if !self.item_decoded(index) {
            self.notice = Some("Wait for this photo to finish loading before moving it to Trash.".into());
            return Task::none();
        }
        // Mark up open with nothing drawn, or with everything exported, loses
        // nothing: the photo itself is what counts (wish 183).
        if !self.item_clean_under_markup(index) {
            let changed_on_disk = self.items[index]
                .known_revision
                .as_ref()
                .is_none_or(|rev| !rev.matches(&self.items[index].path));
            self.notice = Some(if changed_on_disk {
                "This file changed on disk, so Cove did not move it to Trash.".into()
            } else {
                "Finish saving or exporting edits before moving this photo to Trash.".into()
            });
            return Task::none();
        }
        let path = self.items[index].path.clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("photo")
            .to_owned();
        let expected = self.items[index]
            .known_revision
            .as_ref()
            .and_then(editor::Revision::snapshot);
        let trashed_url = match trash_file(&path, expected.as_ref()) {
            Ok(url) => url,
            Err(error) => {
                self.notice = Some(format!("Couldn’t move “{name}” to the Trash: {error}"));
                return Task::none();
            }
        };
        #[cfg(test)]
        {
            self.last_trashed_path = trashed_url;
        }
        #[cfg(not(test))]
        let _ = trashed_url;
        let pos = self
            .order
            .iter()
            .position(|&i| i == index)
            .unwrap_or(0);
        self.order.retain(|&i| i != index);
        // Gone from the window, so it no longer claims the file: put back
        // from the Trash, the file opens afresh (`opened_paths`).
        self.items[index].visited = false;
        self.items[index].state = ItemState::Waiting;
        self.items[index].thumbnail = None;
        self.items[index].fitted = None;
        self.items[index].markup = None;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
        self.overflow_open = false;
        self.inspector = None;
        self.selection = None;
        self.selecting = false;
        self.last_shown = None;
        if self.order.is_empty() {
            self.closing = true;
            return Task::none();
        }
        let next = self.order[pos.min(self.order.len() - 1)];
        let task = self.select(next);
        self.notice = Some(format!("Moved “{name}” to the Trash"));
        task
    }

    pub fn can_save_current(&self) -> bool {
        (self.edited() && self.can_edit_current()) || self.has_unsaved_pixel_edits()
    }

    pub fn can_undo_current(&self) -> bool {
        if let Some(markup) = self.markup() {
            return markup.window.can_undo().0;
        }
        self.can_edit_current()
            && self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .is_some_and(|editor| editor.stack.can_undo())
    }

    pub fn can_redo_current(&self) -> bool {
        if let Some(markup) = self.markup() {
            return markup.window.can_undo().1;
        }
        self.can_edit_current()
            && self
                .shown()
                .and_then(|shown| shown.editor.as_ref())
                .is_some_and(|editor| editor.stack.can_redo())
    }

    pub fn is_current_ready(&self) -> bool {
        self.shown().is_some() || self.is_early_preview()
    }

    /// Only turns and flips can wait for full pixels. Their target and
    /// operation are independent of the current selection and view.
    fn can_queue_turn(&self, index: usize) -> bool {
        #[cfg(target_os = "macos")]
        if self.chrome.rename_target.is_some() {
            return false;
        }
        let item = &self.items[index];
        matches!(item.state, ItemState::Waiting | ItemState::Loading)
            && !item.awaiting_restore
            && !item.reloading_after_revert
            && !self.item_is_svg(index)
            && !self.item_is_marked(index)
            && self.restoring.is_none_or(|(i, _)| i != index)
            && item.visited
    }

    pub fn can_rotate_or_flip(&self) -> bool {
        self.can_edit_without_markup() || self.can_queue_turn(self.current)
    }

    pub fn can_edit_without_markup(&self) -> bool {
        self.can_edit_current() && !self.marked()
    }

    pub fn blocks_shortcut_input(&self) -> bool {
        self.blocks_title_bar_drag() || self.chrome.tips || self.cropping
            || matches!(self.panel, Some(Panel::Inspector | Panel::AdjustSize)) || self.export_dialog_open()
            || self.markup().is_some_and(|m| m.window.blocks_shortcut_input())
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        if let Action::Tool(tool) = action {
            if !tool.photo() || self.is_svg() { return None; }
            let index = self.current;
            if !self.marked() {
                let opening = self.toggle_markup();
                if self.items[index].markup_starting {
                    self.items[index].on_open = Some(dnd::OnOpen::Tool(action));
                }
                return Some(opening);
            }
            // A tool change must never replace a pending paste or drop.
            if markup::preparing(&self.items[index]) {
                let pending = &mut self.items[index].on_open;
                if matches!(pending, None | Some(dnd::OnOpen::Tool(_))) {
                    *pending = Some(dnd::OnOpen::Tool(action));
                }
                return Some(Task::none());
            }
        }
        if action == Action::Escape && self.close_prompt {
            return Some(self.close_choice(CloseChoice::Cancel));
        }
        if action == Action::ShowMarkup {
            return Some(self.update(Message::ToggleMarkup));
        }
        // The image prints with its markup, not the markup's page.
        if action == Action::Print {
            return Some(self.print());
        }
        if action == Action::Paste && self.items[self.current].markup.is_none() {
            return Some(self.paste_into_new_markup());
        }
        if action == Action::ActualSize && self.marked() {
            return self.markup_zoom_to(1.0);
        }
        if self.marked() {
            let index = self.current;
            if let Some(markup) = self.items[index].markup.as_mut()
                && let Some(task) = markup.window.shortcut(action)
            {
                markup.window.take_effects();
                return Some(task.map(markup::wrap(index)));
            }
            // Undo and redo belong to the markup while there is some.
            if matches!(action, Action::Undo | Action::Redo) {
                return Some(Task::none());
            }
        }
        let task = match action {
            Action::Copy => self.update(Message::CopyImage),
            Action::Save => self.update(Message::Save),
            #[cfg(target_os = "macos")]
            Action::Rename => self.update(Message::Named(true)),
            #[cfg(target_os = "macos")]
            Action::RevealInFinder => self.update(Message::RevealFile),
            Action::Tips => self.update(Message::Tips(true)),
            Action::LinkScrolling if self.split_view_active() => self.update(Message::LinkScrolling),
            Action::ToggleSplitView if !self.marked() => self.update(Message::ToggleSplitView),
            Action::LaserPointer => {
                self.update(Message::Laser(pdf_window::laser::Event::Toggle))
            }
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize => self.update(Message::ActualSize),
            Action::ZoomToFit | Action::FitWidth => self.update(Message::FitToWindow),
            Action::HideSidebar => {
                self.sidebar = false;
                Task::none()
            }
            Action::Thumbnails => {
                self.sidebar = true;
                self.load_next()
            }
            Action::NextPage => self.step_photo(1),
            Action::PreviousPage => self.step_photo(-1),
            Action::FirstPage => self.select(self.order[0]),
            Action::LastPage => self.select(self.order[self.order.len() - 1]),
            Action::RotateLeft => self.edit(Edit::RotateLeft),
            Action::RotateRight => self.edit(Edit::RotateRight),
            Action::Crop => self.update(Message::StartCrop),
            Action::Undo => self.edit(Edit::Undo),
            Action::Redo => self.edit(Edit::Redo),
            Action::CycleBackdrop(reverse) if self.is_svg() => {
                self.cycle_backdrop(reverse);
                Task::none()
            }
            Action::PixelGrid if self.is_svg() => self.update(Message::TogglePixelGrid),
            Action::CanvasBackdrop(choice) => self.update(Message::Backdrop(choice)),
            Action::ResizeImage if self.can_edit_without_markup() => {
                self.update(Message::TogglePanel(Panel::AdjustSize))
            }
            Action::FlipHorizontal if self.can_rotate_or_flip() => {
                self.update(Message::Edit(Edit::FlipHorizontal))
            }
            Action::FlipVertical if self.can_rotate_or_flip() => {
                self.update(Message::Edit(Edit::FlipVertical))
            }
            Action::AdjustColor => self.update(Message::TogglePanel(Panel::AdjustColor)),
            Action::Inspector => self.update(Message::TogglePanel(Panel::Inspector)),
            Action::Export => self.export(),
            Action::Escape if self.reading.split_options => {
                self.reading.split_options = false;
                Task::none()
            }
            Action::Escape if self.laser.options_open => {
                self.update(Message::Laser(pdf_window::laser::Event::CloseOptions))
            }
            Action::Escape if self.laser.active => {
                self.update(Message::Laser(pdf_window::laser::Event::SetActive(false)))
            }
            Action::Escape if self.export_dialog_open() => self.update(Message::ExportCancel),
            Action::Escape if self.overflow_open => {
                self.overflow_open = false;
                Task::none()
            }
            Action::Escape if self.chrome.revert.is_some() => self.update(Message::CancelRevert),
            Action::Escape if self.chrome.tips => self.update(Message::Tips(false)),
            Action::Escape if self.cropping => self.update(Message::CancelCrop),
            Action::Escape if self.selection.is_some() || self.selecting => {
                self.selection = None;
                self.selecting = false;
                Task::none()
            }
            Action::Escape if self.panel.is_some() => {
                self.panel = None;
                Task::none()
            }
            _ => return None,
        };
        Some(task)
    }

    /// Arrow keys step through the images; Delete removes selected markup.
    pub fn key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        let index = self.current;
        if let Some(markup) = self.items[index].markup.as_mut()
            && let Some(task) = markup.window.key(key, modifiers)
        {
            return Some(task.map(markup::wrap(index)));
        }
        if modifiers.command()
            && !modifiers.shift()
            && !modifiers.alt()
            && matches!(key.as_ref(), Key::Character("s" | "S"))
        {
            return Some(self.update(Message::Save));
        }
        if modifiers.command()
            && !modifiers.shift()
            && !modifiers.alt()
            && matches!(key.as_ref(), Key::Named(Named::Backspace | Named::Delete))
            && !self.export_dialog_open()
            && self.chrome.name.is_none()
            && self.chrome.revert.is_none()
            && !self.chrome.tips
            && !self.overflow_open
            && !self.reading.split_options
            && !self.close_prompt
            && !self.cropping
            && self.panel != Some(Panel::Inspector)
        {
            // With markup drawn this says why the photo stays, as File >
            // Move to Trash does (wish 183); the markup's own ⌘⌫ (deleting
            // what is picked) has already had the key above.
            return Some(Task::done(Message::AskTrash));
        }
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if self.export_dialog_open()
            || self.chrome.name.is_some()
            || self.chrome.revert.is_some()
            || self.chrome.tips
            || self.overflow_open
            || self.reading.split_options
            || self.close_prompt
        {
            return None;
        }
        match key.as_ref() {
            Key::Named(Named::Enter) if self.cropping => Some(self.update(Message::ApplyCrop)),
            Key::Named(Named::ArrowRight | Named::PageDown) => Some(self.step_photo(1)),
            Key::Named(Named::ArrowLeft | Named::PageUp) => Some(self.step_photo(-1)),
            Key::Named(Named::ArrowDown) => {
                if self
                    .placement()
                    .is_some_and(|p| p.content.1 > self.view.3 + 1.0)
                {
                    if self.reading.locks.vertical {
                        return Some(
                            self.reading_control(crate::ui::reading::controls::Control::Blocked),
                        );
                    }
                    Some(operation::scroll_by(
                        self.canvas_id.clone(),
                        scrollable::AbsoluteOffset { x: 0.0, y: 64.0 },
                    ))
                } else {
                    Some(self.step_photo(1))
                }
            }
            Key::Named(Named::ArrowUp) => {
                if self
                    .placement()
                    .is_some_and(|p| p.content.1 > self.view.3 + 1.0)
                {
                    if self.reading.locks.vertical {
                        return Some(
                            self.reading_control(crate::ui::reading::controls::Control::Blocked),
                        );
                    }
                    Some(operation::scroll_by(
                        self.canvas_id.clone(),
                        scrollable::AbsoluteOffset { x: 0.0, y: -64.0 },
                    ))
                } else {
                    Some(self.step_photo(-1))
                }
            }
            Key::Named(Named::Home) if self.order.len() > 1 => Some(self.select(self.order[0])),
            Key::Named(Named::End) if self.order.len() > 1 => {
                Some(self.select(*self.order.last().unwrap()))
            }
            _ => None,
        }
    }

    // Views.

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
        self.markup_pointer(inside);
    }

    pub fn comparison_canvas(&self) -> Element<'_, Message> {
        match &self.items[self.current].state {
            ItemState::Failed(error) => component::empty_state(
                Icon::BrokenImage,
                crate::fl!("image-open-failed"),
                error.as_str(),
            ),
            _ => match self.placement() {
                Some(placement) => pdf_window::laser::note_bars(
                    self.reading
                        .configure(
                            scroll(
                                ImageCanvas::new(
                                    self.display_handle(),
                                    placement,
                                    self.next_frame,
                                    Message::Canvas,
                                )
                                .lock_zoom(self.reading.locks.zoom)
                                .svg(self.is_svg())
                                .svg_tile(self.shown().and_then(|s| s.svg_tile[0].as_ref()).map(
                                    |t| SvgTileDraw {
                                        handle: t.allocation.handle(),
                                        origin_px: t.origin_px,
                                        size_px: t.size_px,
                                        tile_scale: t.scale,
                                    },
                                ))
                                .pixel_grid(self.chrome.pixel_grid)
                                .selection(
                                    self.selecting && self.editable(),
                                    self.selection.filter(|_| self.editable()),
                                )
                                .shadow(
                                    !self.transparent()
                                        && self.backdrop() != chrome::Backdrop::Check,
                                )
                                .cropping(self.cropping)
                                .device_scale(self.device_scale),
                            ),
                            Message::Reading,
                        )
                        .split_page(self.active_split().is_some())
                        .id(self.canvas_id.clone())
                        .initial_offset(scrollable::AbsoluteOffset {
                            x: self.view.0,
                            y: self.view.1,
                        })
                        .direction(Direction::Both {
                            vertical: component::thin_scrollbar(),
                            horizontal: component::thin_scrollbar(),
                        })
                        .style(style::scrollbar)
                        .width(Fill)
                        .height(Fill),
                    pdf_window::laser::THIN,
                    &self.canvas_bars,
                ),
                None => component::empty_state(Icon::Image, crate::fl!("image-opening"), ""),
            },
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.view_with(None, None, 1040.)
    }

    /// The window, with `side` in the place of a panel on the right: the
    /// window's whole height, beside the bars, as the inspector is.
    pub fn view_with<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        self.view_with_companion(side, strip, width, None)
    }

    pub fn view_with_companion<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let overlay_open = self.reading.split_options || self.laser.options_open
            || self.overflow_open
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self.chrome.tips;
        component::with_tooltips_suppressed(overlay_open, || {
            self.view_with_inner(side, strip, width, companion)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        self.chrome.narrow.set(width < 640.);
        let index = self.current;
        if let Some(parts) = self.markup_parts() {
            let wrap = markup::wrap(index);
            let bar = parts.bar.map(|bar| bar.map(wrap.clone()));
            return self.frame_view(
                parts.canvas.map(wrap.clone()),
                bar,
                parts.overlay.map(wrap),
                side,
                strip,
                None,
            );
        }
        // While a large photo is still being made ready for Markup, its bar
        // shows a spinner and "Preparing photo…" where the tools will be.
        let preparing = self.markup_preparing_shown().then(markup::preparing_bar);
        let primary_canvas = self.comparison_canvas();
        let canvas: Element<'_, Message> = if let Some(pane) = self.split_pane.as_ref()
            && let Some((w, h)) = self
                .items
                .get(self.current)
                .and_then(|item| item.size)
                .or_else(|| self.last_shown.as_ref().map(|(_, s)| *s))
        {
            let size = (w as f32, h as f32);
            let split_placement = pane.placement(size);
            let split_scroll: Element<'_, Message> = pdf_window::laser::note_bars(
                self.reading.reference()
                    .configure(
                        scroll(
                            ImageCanvas::new(
                                self.display_handle_at(Some(split_placement)),
                                split_placement,
                                self.next_frame,
                                Message::SplitCanvas,
                            )
                            .lock_zoom(self.reading.locks.zoom)
                            .svg(self.is_svg())
                            .svg_tile(self.shown().and_then(|s| s.svg_tile[1].as_ref()).map(|t| {
                                SvgTileDraw {
                                    handle: t.allocation.handle(),
                                    origin_px: t.origin_px,
                                    size_px: t.size_px,
                                    tile_scale: t.scale,
                                }
                            }))
                            .pixel_grid(self.chrome.pixel_grid)
                            .shadow(
                                !self.transparent() && self.backdrop() != chrome::Backdrop::Check,
                            )
                            .device_scale(self.device_scale),
                        ),
                        Message::Reading,
                    )
                    .split_page(true)
                    .id(pane.scroll_id.clone())
                    .initial_offset(scrollable::AbsoluteOffset {
                        x: pane.view.0,
                        y: pane.view.1,
                    })
                    .direction(Direction::Both {
                        vertical: component::thin_scrollbar(),
                        horizontal: component::thin_scrollbar(),
                    })
                    .style(style::scrollbar)
                    .width(Fill)
                    .height(Fill),
                pdf_window::laser::THIN,
                &self.split_bars,
            );
            let split_layout = self.split_controls.view(
                [primary_canvas, split_scroll],
                self.reading.pane,
                self.split_orientation,
                self.split_ratio,
                Message::SplitResized,
                self.reading.linked.enabled.then_some(ui::reading::split::ScrollLink {
                    scroll: self.reading.linked,
                    mode: self.reading.mode,
                }),
            );
            ui::probe::probe(split_layout, &self.split_bounds)
        } else {
            primary_canvas
        };
        self.frame_view(canvas, preparing, space().into(), side, strip, companion)
    }

    pub fn drop_area(&self) -> iced::Rectangle {
        self.split_bounds.get()
    }

    pub fn tab_strip_visible(&self) -> bool {
        true
    }

    /// The window around `canvas`: bars, sidebar, panel, notices and
    /// dialogs, with `overlay` on top.
    fn frame_view<'a>(
        &'a self,
        canvas: Element<'a, Message>,
        markup_bar: Option<Element<'a, Message>>,
        overlay: Element<'a, Message>,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let bottom = markup_bar.is_some();
        let canvas = ui::probe::probe(self.with_canvas_chrome(canvas), &self.split_bounds);
        let mut content = iced::widget::Row::new().height(Fill);
        let filmstrip =
            (self.sidebar && self.order.len() > 1 && !self.chrome.narrow.get()).then(|| {
                container(self.sidebar_view())
                    .clip(true)
                    .width(self.sidebar_width.value)
                    .height(Fill)
                    .style(ui::reading::paper)
                    .into()
            });
        // The photo moves over as these come and go.
        let panels = u8::from(filmstrip.is_some())
            | u8::from(self.panel.is_some()) << 1
            | u8::from(side.is_some()) << 2
            | u8::from(bottom) << 3;
        content = content.push(ui::fade::slot(filmstrip, ui::fade::Look::FROM_LEFT).settled());
        let canvas =
            if self.chrome.narrow.get() && self.chrome.filmstrip_overlay && self.order.len() > 1 {
                iced::widget::stack![
                    mouse_area(canvas).on_press(Message::ToggleSidebar),
                    container(self.sidebar_view())
                        .width(132)
                        .height(Fill)
                        .style(ui::reading::menu_surface),
                ]
                .into()
            } else {
                canvas
            };
        let laser_paused = self.reading.split_options || self.laser.options_open
            || self.overflow_open
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self.chrome.tips
            || self.export_dialog_open()
            || self.pending_export.is_some()
            || self.close_prompt
            || self.unsaved_prompt;
        let canvas = if self.laser.active {
            let bars = if self.active_split().is_some() {
                Vec::new()
            } else {
                pdf_window::laser::bars(&[&self.canvas_bars])
            };
            let stacked: Element<'_, Message> = iced::widget::stack![
                canvas,
                pdf_window::laser::overlay_with_pinch_zoom(
                    &self.laser,
                    laser_paused,
                    true,
                    bars.clone(),
                    self.split_pane.as_ref().map(|_| &self.split_controls)
                )
                .map(Message::Laser),
            ]
            .width(Fill)
            .height(Fill)
            .into();
            let bars = if laser_paused { Vec::new() } else { bars };
            pdf_window::laser::veil(
                stacked,
                !laser_paused,
                bars,
                &self.laser,
                self.split_pane.as_ref().map(|_| &self.split_controls),
            )
        } else {
            canvas
        };
        let canvas = match companion {
            Some(c) => c.view(canvas, Message::Side),
            None => canvas,
        };
        let backdrop = self.backdrop();
        content = content.push(
            ui::follow::follow(canvas, panels)
                .subject(self.photo_shown())
                .backdrop(move |theme| {
                    container::Style::default().background(backdrop.color(theme))
                }),
        );
        let mut window = iced::widget::column![self.toolbar()];
        if let Some(strip) = strip {
            window = window.push(strip);
        }
        window = window.push(ui::fade::slot(markup_bar, ui::fade::Look::FROM_ABOVE).settled());
        let panel = self.panel.map(|panel| {
            Element::new(ui::bound::Bound::new(
                (self.current, self.items[self.current].load),
                self.panel_view(panel),
            ))
        });
        content = content
            .push(ui::fade::slot(panel, ui::fade::Look::FROM_RIGHT).settled())
            .push(ui::fade::slot(side, ui::fade::Look::FROM_RIGHT).settled());
        let page = container(window.push(content))
            .width(Fill)
            .height(Fill)
            .style(ui::reading::paper);
        let page: Element<'_, Message> = match self.notice.as_ref() {
            Some(notice) => {
                component::snackbar_above_bar(page, notice, Message::DismissNotice, bottom)
            }
            None => page.into(),
        };
        let full = || Element::from(space().width(Fill).height(Fill));
        let dialog = |dialog| ui::fade::slot(dialog, ui::fade::Look::DIALOG);
        let pending = self
            .pending_export
            .as_ref()
            .map(|pending| self.export_prompt(full(), pending));
        let export = self
            .export_choice
            .as_ref()
            .filter(|choice| choice.open)
            .map(|choice| self.export_dialog_view(full(), choice));
        let close = if self.close_prompt {
            Some(self.close_prompt_view(full()))
        } else {
            self.unsaved_prompt.then(|| self.unsaved_dialog(full()))
        };
        let reading = (self.chrome.revert.is_some() || self.chrome.tips)
            .then(|| self.with_reading_dialog(full()));
        iced::widget::stack![
            page,
            dialog(pending),
            dialog(export),
            dialog(close),
            dialog(reading),
            overlay
        ]
        .into()
    }

    /// Where the photo shows in its part of the window.
    fn photo_shown(&self) -> Option<iced::Rectangle> {
        if self.split_pane.is_some() || self.markup_parts().is_some() {
            return None;
        }
        let image = self.placement()?.image;
        Some(iced::Rectangle {
            x: image.x - self.view.0,
            y: image.y - self.view.1,
            width: image.width,
            height: image.height,
        })
    }

    fn export_dialog_open(&self) -> bool {
        self.export_choice
            .as_ref()
            .is_some_and(|choice| choice.open)
    }

    /// prev's export dialog: the format, the JPEG quality and, for SVG
    /// drawings, the size.
    fn export_dialog_view<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let svg_ref = self.shown().and_then(|shown| shown.image.svg.as_ref());
        let mut limit_warning: Option<&'static str> = None;
        let mut can_choose = true;
        let sizes = svg_ref.map(|svg| {
            let (width, height) = svg.size();
            let note = if choice.size == "custom" {
                let w = choice.custom_width.parse::<u32>().ok().unwrap_or(0);
                let h = choice.custom_height.parse::<u32>().ok().unwrap_or(0);
                if w == 0 || h == 0 {
                    can_choose = false;
                    "Enter width and height in pixels.".to_owned()
                } else if w > prev_image::svg::MAX_EXPORT_SIDE
                    || h > prev_image::svg::MAX_EXPORT_SIDE
                {
                    can_choose = false;
                    limit_warning = Some("Up to 8192 px per side.");
                    format!("{w} × {h} px")
                } else if u64::from(w) * u64::from(h) > 64 * 1024 * 1024 {
                    can_choose = false;
                    limit_warning = Some("Up to 64 megapixels total.");
                    format!("{w} × {h} px")
                } else if !choice.lock_aspect {
                    let s = (w as f32 / width.max(1.0)).min(h as f32 / height.max(1.0));
                    let dw = (width * s).round().max(1.0) as u32;
                    let dh = (height * s).round().max(1.0) as u32;
                    format!("Drawing {dw} × {dh} px, centred in {w} × {h} px")
                } else {
                    format!("{w} × {h} px")
                }
            } else {
                let scale = svg.effective_scale(editor::svg_scale_for_choice(&choice.size));
                let pw = (width * scale).ceil().max(1.0) as u32;
                let ph = (height * scale).ceil().max(1.0) as u32;
                if pw > prev_image::svg::MAX_EXPORT_SIDE || ph > prev_image::svg::MAX_EXPORT_SIDE {
                    can_choose = false;
                    limit_warning = Some("Up to 8192 px per side.");
                }
                crate::fl!("export-size-pixels", width = pw, height = ph)
            };
            ui::export::Sizes {
                options: editor::SVG_SIZES,
                chosen: &choice.size,
                note,
            }
        });
        let svg_opts = svg_ref.map(|_| ui::export::SvgOptions {
            custom_width: &choice.custom_width,
            custom_height: &choice.custom_height,
            lock_aspect: choice.lock_aspect,
            background: choice.background,
            auto_black_note: choice.auto_black,
            limit_warning,
            can_choose,
            on_custom_width: Message::ExportCustomWidth,
            on_custom_height: Message::ExportCustomHeight,
            on_toggle_lock: Message::ExportToggleLock,
            on_background: Message::ExportBackground,
        });
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                sizes,
                svg: svg_opts,
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    fn export_prompt<'a>(
        &'a self,
        page: Element<'a, Message>,
        pending: &'a PendingExport,
    ) -> Element<'a, Message> {
        let name = pending
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let format = editor::format_label(&pending.format_choice);
        let body = match pending.path.extension() {
            Some(extension) => crate::fl!(
                "image-name-mismatch",
                name = name,
                format = format,
                extension = extension.to_string_lossy().into_owned()
            ),
            None => crate::fl!(
                "image-name-mismatch-no-extension",
                name = name,
                format = format
            ),
        };
        component::dialog(
            page,
            Some(Icon::Warning),
            crate::fl!("image-name-mismatch-title"),
            body,
            vec![
                ui::button(Kind::Text, crate::fl!("image-choose-again"))
                    .on_press(Message::ExportChooseAgain)
                    .into(),
                ui::button(Kind::Text, crate::fl!("image-save-as-is"))
                    .on_press(Message::ExportAsIs)
                    .into(),
            ],
        )
    }

    /// The toolbar, with groups that do not fit the window's width in a
    /// "More" menu at its end.
    fn panel_view(&self, panel: Panel) -> Element<'_, Message> {
        let (title, content) = match panel {
            Panel::AdjustColor => (crate::fl!("image-adjust-color"), self.color_panel()),
            Panel::AdjustSize => (crate::fl!("image-adjust-size"), self.size_panel()),
            Panel::Inspector => (crate::fl!("image-inspector"), self.inspector_panel()),
        };
        reader::sheet(
            title,
            content,
            self.panel_width.value,
            Message::TogglePanel(panel),
            Message::PanelResized,
        )
    }

    fn color_panel(&self) -> Element<'_, Message> {
        let adjust = self.color;
        let control = |label: String,
                       range: std::ops::RangeInclusive<f32>,
                       value: f32,
                       set: fn(ColorAdjust, f32) -> ColorAdjust| {
            let backdrop = move |theme: &iced::Theme, status| {
                let mut appearance = style::slider(reading::field(theme))(theme, status);
                appearance.rail.backgrounds =
                    (reading::accent(theme).into(), reading::field(theme).into());
                appearance.handle.border_color = reading::accent(theme);
                appearance
            };
            column![
                row![
                    ui::aligned(ui::styled(label, Type::BodyMedium)),
                    ui::styled(format!("{value:+.2}"), Type::LabelMedium)
                        .style(style::on_surface_variant),
                ],
                slider(range, value, move |value| Message::Edit(Edit::Color(set(
                    adjust, value
                ))))
                .step(0.01_f32)
                .height(style::SLIDER_HEIGHT)
                .style(backdrop)
                .on_release(Message::Edit(Edit::ColorCommitted)),
            ]
            .spacing(0)
        };
        column![
            control(
                crate::fl!("image-exposure"),
                -2.0..=2.0,
                adjust.exposure,
                |a, v| { ColorAdjust { exposure: v, ..a } }
            ),
            control(
                crate::fl!("image-contrast"),
                -1.0..=1.0,
                adjust.contrast,
                |a, v| { ColorAdjust { contrast: v, ..a } }
            ),
            control(
                crate::fl!("image-saturation"),
                0.0..=2.0,
                adjust.saturation,
                |a, v| { ColorAdjust { saturation: v, ..a } }
            ),
            control(
                crate::fl!("image-temperature"),
                -1.0..=1.0,
                adjust.temperature,
                |a, v| {
                    ColorAdjust {
                        temperature: v,
                        ..a
                    }
                }
            ),
            control(crate::fl!("image-tint"), -1.0..=1.0, adjust.tint, |a, v| {
                ColorAdjust { tint: v, ..a }
            }),
            control(
                crate::fl!("image-sepia"),
                0.0..=1.0,
                adjust.sepia,
                |a, v| ColorAdjust { sepia: v, ..a }
            ),
            control(
                crate::fl!("image-sharpness"),
                0.0..=1.0,
                adjust.sharpness,
                |a, v| { ColorAdjust { sharpness: v, ..a } }
            ),
            component::section(crate::fl!("image-levels")),
            control(
                crate::fl!("image-black-point"),
                0.0..=0.9,
                adjust.black,
                |a, v| ColorAdjust {
                    black: v.min(a.white - 0.05),
                    ..a
                }
            ),
            // A log scale centres the default gamma of 1: one third to three.
            control(
                crate::fl!("image-midtones"),
                -1.0..=1.0,
                adjust.gamma.ln() / 3f32.ln(),
                |a, v| ColorAdjust {
                    gamma: 3f32.powf(v),
                    ..a
                },
            ),
            control(
                crate::fl!("image-white-point"),
                0.1..=1.0,
                adjust.white,
                |a, v| ColorAdjust {
                    white: v.max(a.black + 0.05),
                    ..a
                }
            ),
            container(
                ui::with_icon(
                    Kind::Outlined,
                    Icon::ResetAll,
                    crate::fl!("image-reset-all")
                )
                .on_press(Message::Edit(Edit::ResetColor))
            )
            .padding(Padding {
                top: 12.0,
                ..Padding::ZERO
            }),
        ]
        .spacing(4)
        .into()
    }

    fn size_panel(&self) -> Element<'_, Message> {
        let current = self.items[self.current].size.unwrap_or((0, 0));
        column![
            ui::styled(
                crate::fl!("image-current-size", width = current.0, height = current.1),
                Type::BodyMedium
            )
            .style(style::on_surface_variant),
            component::text_field(
                crate::fl!("image-width"),
                &self.size_input.0,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::SizeWidth),
            ),
            component::text_field(
                crate::fl!("image-height"),
                &self.size_input.1,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::SizeHeight),
            ),
            row![
                ui::aligned(ui::styled(
                    crate::fl!("image-scale-proportionally"),
                    Type::BodyLarge
                )),
                toggler(self.keep_proportions)
                    .on_toggle(Message::KeepProportions)
                    .size(28)
                    .style(style::switch),
            ]
            .align_y(Center),
            ui::button(Kind::Filled, crate::fl!("image-resize"))
                .on_press(Message::Edit(Edit::ApplySize)),
        ]
        .spacing(16)
        .into()
    }

    fn inspector_panel(&self) -> Element<'_, Message> {
        let Some(inspector) = self
            .inspector
            .as_ref()
            .filter(|inspector| inspector.index == self.current)
        else {
            return ui::styled(crate::fl!("image-inspector-loading"), Type::BodyMedium)
                .style(style::on_surface_variant)
                .into();
        };
        // The file first, as Preview's inspector shows it.
        let item = &self.items[self.current];
        let mut file = crate::info::file_facts(&item.path);
        file.push((
            crate::fl!("image-format"),
            match item.source {
                Source::Raster(format) => crate::i18n::format_name(format),
                Source::Svg => "SVG".to_owned(),
            },
        ));
        if let Some((width, height)) = item.size {
            file.push((
                crate::fl!("image-dimensions-label"),
                crate::fl!("image-pixels", width = width, height = height),
            ));
        }
        let mut content = column![reader::menu_label(crate::fl!("image-file"))].spacing(6);
        for (label, value) in file
            .into_iter()
            .filter(|(_, value)| !value.trim().is_empty())
        {
            content = content.push(reader::fact(label, value));
        }
        let mut section = None;
        for field in &inspector.details.fields {
            if section != Some(field.section) {
                section = Some(field.section);
                content = content.push(reader::menu_label(meta_section(field.section)));
            }
            content = content.push(reader::fact(
                meta_label(field.label),
                meta_value(&field.value),
            ));
        }
        if inspector.details.fields.is_empty() {
            content = content.push(
                ui::styled(crate::fl!("image-no-camera"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            );
        }
        content = content.push(reader::menu_label(crate::fl!("image-location")));
        content = match inspector.details.location {
            Some((latitude, longitude)) => content
                .push(
                    row![
                        icon::icon(Icon::LocationOn, 20).style(style::on_surface_variant),
                        ui::styled(format!("{latitude:.5}, {longitude:.5}"), Type::BodyMedium),
                    ]
                    .spacing(8)
                    .align_y(Center),
                )
                .push(
                    ui::with_icon(
                        Kind::Outlined,
                        Icon::LocationOff,
                        crate::fl!("image-remove-location"),
                    )
                    .on_press(Message::RemoveLocation),
                ),
            None => content.push(
                ui::styled(crate::fl!("image-no-location"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            ),
        };
        content = content
            .push(reader::menu_label(crate::fl!("image-keywords-description")))
            .push(component::text_field(
                crate::fl!("image-keywords-hint"),
                &inspector.keywords,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::KeywordsChanged),
            ))
            .push(component::text_field(
                crate::fl!("image-description"),
                &inspector.description,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::DescriptionChanged),
            ))
            .push(
                container(
                    ui::button(Kind::Tonal, crate::fl!("common-save"))
                        .on_press_maybe(inspector.writable_xmp.then_some(Message::SaveMetadata)),
                )
                .padding(Padding {
                    top: 4.0,
                    ..Padding::ZERO
                }),
            );
        if !inspector.writable_xmp {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("image-keywords-unsupported"), Type::BodySmall)
                    .style(style::on_surface_variant),
            ));
        }
        content = content.push(reader::menu_label(crate::fl!("image-revert-to")));
        if inspector.versions.is_empty() {
            content = content.push(
                ui::styled(crate::fl!("image-no-versions"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            );
        }
        for version in &inspector.versions {
            content = content.push(
                row![
                    icon::icon(Icon::History, 20).style(style::on_surface_variant),
                    column![
                        ui::styled(versions::describe_age(version.saved_at), Type::BodyMedium),
                        ui::styled(format_bytes(version.size), Type::BodySmall)
                            .style(style::on_surface_variant),
                    ]
                    .width(Fill),
                    ui::button(Kind::Text, crate::fl!("image-revert"))
                        .on_press(Message::AskRevert(version.clone())),
                ]
                .spacing(12)
                .align_y(Center),
            );
        }
        content.into()
    }
}

/// The inspector's heading for a group of the camera's fields.
fn meta_section(section: metadata::Section) -> String {
    use metadata::Section;
    match section {
        Section::Camera => crate::fl!("image-meta-camera"),
        Section::Exposure => crate::fl!("image-meta-exposure"),
        Section::Image => crate::fl!("image-meta-image"),
    }
}

fn meta_label(label: metadata::Label) -> String {
    use metadata::Label;
    match label {
        Label::Make => crate::fl!("image-meta-make"),
        Label::Model => crate::fl!("image-meta-model"),
        Label::Lens => crate::fl!("image-meta-lens"),
        Label::ExposureTime => crate::fl!("image-meta-exposure-time"),
        Label::FNumber => crate::fl!("image-meta-f-number"),
        Label::Iso => crate::fl!("image-meta-iso"),
        Label::FocalLength => crate::fl!("image-meta-focal-length"),
        Label::ExposureBias => crate::fl!("image-meta-exposure-bias"),
        Label::Flash => crate::fl!("image-meta-flash"),
        Label::DateTaken => crate::fl!("image-meta-date-taken"),
        Label::Orientation => crate::fl!("image-meta-orientation"),
        Label::ColorSpace => crate::fl!("image-meta-color-space"),
        Label::Software => crate::fl!("image-meta-software"),
        Label::Artist => crate::fl!("image-meta-artist"),
        Label::Copyright => crate::fl!("image-meta-copyright"),
    }
}

fn meta_value(value: &metadata::Value) -> String {
    use metadata::{ColorSpace, FlashMode, Value};
    let yes = |on: bool| if on { "yes" } else { "no" };
    match value {
        Value::Text(text) => text.clone(),
        Value::Seconds(value) => crate::fl!("image-meta-seconds", value = value.as_str()),
        Value::Millimeters(value) => crate::fl!("image-meta-millimeters", value = value.as_str()),
        Value::Ev(value) => crate::fl!("image-meta-ev", value = value.as_str()),
        Value::Orientation(value) => {
            let value = *value;
            crate::fl!("image-meta-orientation-value", value = value)
        }
        Value::Flash {
            fired,
            mode,
            red_eye,
        } => {
            let mode = match mode {
                FlashMode::On => "on",
                FlashMode::Off => "off",
                FlashMode::Auto => "auto",
                FlashMode::Unknown => "unknown",
            };
            crate::fl!(
                "image-meta-flash-value",
                fired = yes(*fired),
                mode = mode,
                redeye = yes(*red_eye)
            )
        }
        Value::ColorSpace(space) => {
            let (space, code) = match space {
                ColorSpace::Srgb => ("srgb", 1),
                ColorSpace::AdobeRgb => ("adobe", 2),
                ColorSpace::Uncalibrated => ("uncalibrated", 0xffff),
                ColorSpace::Other(code) => ("other", *code),
            };
            crate::fl!("image-meta-color-space-value", space = space, code = code)
        }
    }
}

/// Moves `path` to the system Trash safely (never permanently unlinking),
/// through prev-store's one Trash step (wish 173). Returns the resulting
/// Trash path when reported by macOS.
fn trash_file(
    path: &Path,
    expected: Option<&prev_store::atomic::FileIdentity>,
) -> Result<Option<PathBuf>, String> {
    let expected = expected.ok_or("The photo’s revision could not be verified.")?;
    prev_store::trash::move_to_trash(path, Some(expected)).map_err(|refusal| refusal.to_string())
}

#[cfg(test)]
mod meta_tests {
    use prev_image::metadata::{ColorSpace, FlashMode, Label, Value};

    use super::{meta_label, meta_value};

    #[test]
    fn words_camera_values() {
        assert_eq!(meta_label(Label::ExposureTime), "Exposure time");
        assert_eq!(meta_value(&Value::Seconds("1/200".into())), "1/200 s");
        assert_eq!(meta_value(&Value::Orientation(6)), "Rotated 90° clockwise");
        assert_eq!(meta_value(&Value::Orientation(9)), "Unknown (9)");
        let flash = |fired, mode, red_eye| {
            meta_value(&Value::Flash {
                fired,
                mode,
                red_eye,
            })
        };
        assert_eq!(flash(true, FlashMode::Auto, false), "Fired, auto");
        assert_eq!(flash(false, FlashMode::Unknown, false), "Did not fire");
        assert_eq!(
            flash(true, FlashMode::On, true),
            "Fired, forced on, red-eye reduction"
        );
        assert_eq!(meta_value(&Value::ColorSpace(ColorSpace::Srgb)), "sRGB");
        assert_eq!(
            meta_value(&Value::ColorSpace(ColorSpace::Other(7))),
            "Other (7)"
        );
    }

    #[test]
    fn photo_context_sharpen_is_undoable_and_redoable() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([150, 160, 170, 255]))
            .save(&path)
            .unwrap();
        let source = Source::Raster(prev_image::ImageFormat::Png);
        let (mut win, _) = ImageWindow::open(vec![(path.clone(), source)]);
        let _ = win.update(Message::Loaded(0, win.items[0].load, load(&path, source)));
        let _ = win.update(Message::Edit(Edit::Sharpen));
        assert_eq!(win.color.sharpness, 0.5);
        assert!(!win.item_matches_clean_disk_file(0));
        let _ = win.update(Message::Edit(Edit::Undo));
        assert_eq!(win.color.sharpness, 0.);
        assert!(!win.edited());
        assert!(win.item_matches_clean_disk_file(0));
        assert!(
            win.shown()
                .unwrap()
                .editor
                .as_ref()
                .unwrap()
                .stack
                .is_empty()
        );
        let _ = win.update(Message::Edit(Edit::Redo));
        assert_eq!(win.color.sharpness, 0.5);
    }

    #[test]
    fn a_photo_save_failure_does_not_follow_the_selection_or_clear_on_a_neighbors_save() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let source = Source::Raster(prev_image::ImageFormat::Png);
        let paths = ["first.png", "second.png"].map(|name| dir.path().join(name));
        let (mut window, _) = ImageWindow::open(
            paths
                .iter()
                .map(|p| {
                    image::RgbaImage::new(40, 20).save(p).unwrap();
                    (p.clone(), source)
                })
                .collect(),
        );
        for (index, path) in paths.iter().enumerate() {
            let _ = window.update(Message::Loaded(
                index,
                window.items[index].load,
                load(path, source),
            ));
        }
        let _ = window.update(Message::Edit(Edit::RotateRight));
        let _ = window.update(Message::Saved(0, 1, Err("locked".into())));
        let _ = window.select(1);
        assert!(window.can_live_reload_current());
        assert!(window.item_clean_under_markup(1));
        let _ = window.update(Message::Saved(1, 1, Ok(())));
        assert_eq!(window.save_state(), crate::saving::SaveState::Failed);
    }

    #[test]
    fn trash_refuses_a_replacement_after_the_photo_was_checked() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        std::fs::write(&path, b"first").unwrap();
        let identity = prev_store::atomic::FileIdentity::of_path(&path).unwrap();
        prev_store::atomic::write(&path, b"replacement").unwrap();
        assert!(trash_file(&path, Some(&identity)).is_err());
        assert!(trash_file(&path, None).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"replacement");
    }

    #[test]
    fn photo_folder_navigation_preserves_zoom_and_trash_respects_safety_guards() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let make_png = |name: &str, rgba: [u8; 4]| {
            let p = dir.path().join(name);
            let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
            img.save(&p).unwrap();
            p
        };
        let p1 = make_png("cove-unit-a.png", [255, 0, 0, 255]);
        let p2 = make_png("cove-unit-b.png", [0, 255, 0, 255]);
        let (mut win, _) = ImageWindow::open(vec![
            (p1.clone(), Source::Raster(prev_image::ImageFormat::Png)),
            (p2.clone(), Source::Raster(prev_image::ImageFormat::Png)),
        ]);
        win.fit = Fit::Zoom(1.75);
        let _ = win.select(1);
        assert_eq!(win.current, 1);
        assert_eq!(
            win.fit,
            Fit::Zoom(1.75),
            "folder browsing must preserve explicit user zoom"
        );

        // 1. Unloaded photo MUST refuse Trash (never act on previous last_shown frame).
        let _ = win.update(Message::TrashCurrent);
        assert!(p2.exists(), "unloaded photo must not be trashed");
        assert_eq!(win.order.len(), 2);

        // Decode p2 cleanly so it is live on screen with verified disk revision.
        let decoded = load(&p2, Source::Raster(prev_image::ImageFormat::Png));
        let _ = win.update(Message::Loaded(1, win.items[1].load, decoded));
        assert!(win.item_matches_clean_disk_file(1));

        // 2. Unsaved metadata caption (even with Inspector panel closed!) MUST block Trash & file URL.
        win.panel = None;
        win.inspector = Some(Inspector {
            index: 1,
            details: Details::default(),
            writable_xmp: true,
            versions: Vec::new(),
            keywords: String::new(),
            description: "Unsaved student caption".into(),
        });
        assert!(!win.item_matches_clean_disk_file(1));
        let _ = win.update(Message::TrashCurrent);
        assert!(p2.exists(), "unsaved caption must block Trash");
        win.inspector = None;

        // 3. Unexported GIF rotation (unwritable format) MUST block Trash & file URL.
        let gif_path = dir.path().join("cove-unit.gif");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 40, 60, 255]))
            .save(&gif_path)
            .unwrap();
        let (mut gif_win, _) = ImageWindow::open(vec![(
            gif_path.clone(),
            Source::Raster(prev_image::ImageFormat::Gif),
        )]);
        let loaded_gif = load(&gif_path, Source::Raster(prev_image::ImageFormat::Gif));
        let _ = gif_win.update(Message::Loaded(0, gif_win.items[0].load, loaded_gif));
        assert!(gif_win.item_matches_clean_disk_file(0));
        let _ = gif_win.update(Message::Edit(Edit::RotateRight));
        assert!(
            !gif_win.item_matches_clean_disk_file(0),
            "unexported GIF rotation must block Trash and file-url copy"
        );
        let _ = gif_win.update(Message::TrashCurrent);
        assert!(gif_path.exists(), "unexported GIF edit must not be trashed");

        // 3b. Exporting that rotated GIF to a separate PNG still leaves the
        // original GIF unrotated on disk — Copy Image, Title Drag, and Trash
        // must still refuse to hand off or delete the mismatched original.
        let generation = gif_win
            .item_shown(0)
            .and_then(|s| s.editor.as_ref())
            .map(|e| e.generation);
        let exported_png = dir.path().join("cove-unit-exported.png");
        gif_win.exported(0, generation, Ok(exported_png));
        assert!(
            !gif_win.item_matches_clean_disk_file(0),
            "GIF exported to another path must still NOT match the original disk file"
        );
        let _ = gif_win.update(Message::TrashCurrent);
        assert!(
            gif_path.exists(),
            "original GIF must not be trashed while edited pixels are shown"
        );

        // 4. External file replacement MUST block Trash & file URL copy.
        let replacement = make_png("cove-unit-b-replacement.png", [0, 0, 255, 255]);
        std::fs::rename(&replacement, &p2).unwrap();
        assert!(
            !win.item_matches_clean_disk_file(1),
            "replaced file must fail clean-disk check"
        );
        let _ = win.update(Message::TrashCurrent);
        assert!(p2.exists(), "replaced file must never be trashed");

        // 5. Re-decode verified clean file -> Trash moves ONLY this exact file safely,
        // and cleanup deletes ONLY the exact URL returned by NSFileManager.
        #[cfg(target_os = "macos")]
        {
            let fresh = load(&p2, Source::Raster(prev_image::ImageFormat::Png));
            let _ = win.update(Message::Loaded(1, win.items[1].load, fresh));
            assert!(win.item_matches_clean_disk_file(1));
            let _ = win.update(Message::TrashCurrent);
            assert!(!p2.exists(), "verified clean photo must move to Trash");
            assert_eq!(win.order.len(), 1);
            assert_eq!(win.current, 0);
            assert!(!win.has_multiple());
            let exact_trashed = win
                .last_trashed_path
                .take()
                .expect("macOS trashItemAtURL must return the exact trashed URL");
            assert!(exact_trashed.exists(), "exact trashed file must exist in Trash");
            std::fs::remove_file(&exact_trashed).unwrap();
        }
    }

    /// Wish 148, round 2: a picture moved to Trash and put back at its old
    /// path is no longer this tab's, so opening it again opens it afresh
    /// instead of selecting the gone item.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_picture_put_back_from_trash_is_no_longer_claimed_by_its_old_tab() {
        use super::*;
        let dir = tempfile::tempdir().unwrap();
        let source = Source::Raster(prev_image::ImageFormat::Png);
        let gone = dir.path().join("Gone.png");
        let kept = dir.path().join("Kept.png");
        for path in [&gone, &kept] {
            image::RgbImage::from_pixel(4, 3, image::Rgb([90, 50, 70]))
                .save(path)
                .unwrap();
        }
        let (mut win, _) = ImageWindow::open(vec![(gone.clone(), source), (kept.clone(), source)]);
        let _ = win.update(Message::Loaded(0, win.items[0].load, load(&gone, source)));
        assert_eq!(win.index_of(&gone), Some(0));
        let _ = win.update(Message::TrashCurrent);
        let trashed = win.last_trashed_path.take().expect("moved to Trash");
        assert_eq!(win.notice.as_deref(), Some("Moved “Gone.png” to the Trash"));
        std::fs::rename(&trashed, &gone).unwrap();

        assert!(!win.opened_paths().any(|path| path == gone));
        assert_eq!(win.index_of(&gone), None);
        assert_eq!(win.current_path(), kept);
        assert_eq!(win.paths().collect::<Vec<_>>(), [kept.as_path()]);
        // Choosing the gone item directly is refused, not a crash.
        let _ = win.update(Message::Select(0));
        assert_eq!(win.current_path(), kept);
        let shown = win.shown_image();
        assert!(shown.is_none_or(|image| image.index == 0 && image.count == 1));

        // The other route: a neighbour renamed to the gone picture's name.
        std::fs::remove_file(&gone).unwrap();
        std::fs::rename(&kept, &gone).unwrap();
        assert!(!win.opened_paths().any(|path| path == gone));
        assert_eq!(win.index_of(&gone), None);
    }

    #[test]
    fn photo_and_svg_split_view_laser_and_live_file_watch_reload_safety() {
        use super::*;
        use prev_store::settings::{LaserTrailDuration, SplitOrientation};
        let dir = tempfile::tempdir().unwrap();

        // 1. Raster PNG: Split View (Vertical + Horizontal + resize + independent zoom),
        //    Laser Pointer (toggle, Trail/Dot, duration, Escape, zero edit dirtying),
        //    and Live File-Watch Reload (clean reloads, dirty/dialog strictly blocked).
        let png_path = dir.path().join("sample-photo.png");
        image::RgbaImage::from_pixel(32, 24, image::Rgba([180, 90, 60, 255]))
            .save(&png_path)
            .unwrap();
        let (mut win, _) = ImageWindow::open(vec![(
            png_path.clone(),
            Source::Raster(prev_image::ImageFormat::Png),
        )]);
        let loaded = load(&png_path, Source::Raster(prev_image::ImageFormat::Png));
        let _ = win.update(Message::Loaded(0, win.items[0].load, loaded));
        assert_eq!(win.items[0].size, Some((32, 24)));

        // Split View Vertical -> Horizontal -> resize -> independent split zoom -> close
        assert!(!win.split_view_active());
        let _ = win.update(Message::ToggleSplitOrientation(SplitOrientation::Vertical));
        assert!(win.split_view_active());
        assert_eq!(win.split_orientation(), SplitOrientation::Vertical);
        let _ = win.update(Message::SetSplitOrientation(SplitOrientation::Horizontal));
        assert_eq!(win.split_orientation(), SplitOrientation::Horizontal);
        win.split_bounds.set(iced::Rectangle::new(
            iced::Point::ORIGIN,
            iced::Size::new(800.0, 600.0),
        ));
        let _ = win.update(Message::SplitResized(Drag::Started));
        let _ = win.update(Message::SplitResized(Drag::Moved(60.0)));
        let _ = win.update(Message::SplitResized(Drag::Ended));
        assert!((win.split_ratio - 0.6).abs() < 0.01);
        let _ = win.update(Message::SplitCanvas(CanvasEvent::ZoomBy {
            factor: 2.0,
            anchor: (100.0, 100.0),
        }));
        assert!(matches!(win.split_pane.as_ref().unwrap().fit, Fit::Zoom(_)));
        let _ = win.update(Message::ToggleSplitOrientation(SplitOrientation::Horizontal));
        assert!(!win.split_view_active(), "choosing this layout again closes it");
        let _ = win.update(Message::ToggleSplitView);
        assert!(win.split_view_active());
        let _ = win.update(Message::ToggleSplitView);
        assert!(!win.split_view_active());

        // Laser Pointer works cleanly without marking the photo edited
        assert!(!win.laser_active());
        let _ = win.shortcut(Action::LaserPointer);
        assert!(win.laser_active());
        let _ = win.update(Message::Laser(pdf_window::laser::Event::SetDuration(
            LaserTrailDuration::Long,
        )));
        assert_eq!(win.laser.duration, LaserTrailDuration::Long);
        assert!(!win.edited(), "Laser Pointer must never dirty a photo");
        let _ = win.shortcut(Action::Escape);
        assert!(!win.laser_active());

        // Clean external replacement triggers live reload and updates dimensions cleanly
        let replacement = dir.path().join("sample-photo-v2.png");
        image::RgbaImage::from_pixel(64, 40, image::Rgba([40, 120, 180, 255]))
            .save(&replacement)
            .unwrap();
        std::fs::rename(&replacement, &png_path).unwrap();
        assert!(win.can_live_reload_current());
        let reload_task = win.update(Message::FileChangedOnDisk);
        assert!(win.live_reload_in_flight);
        drop(reload_task);
        let previous_load = win.items[0].load;
        let old_handle = Handle::from_rgba(1, 1, vec![0; 4]);
        win.last_shown = Some((old_handle.clone(), (1, 1)));
        win.items[0].fitted_failed = Some((previous_load, None));
        win.items[0].fitted = Some(Fitted {
            handle: old_handle,
            allocation: None,
            target_px: 1,
            revision: None,
        });
        let reloaded = load(&png_path, Source::Raster(prev_image::ImageFormat::Png));
        let _ = win.update(Message::LiveReloaded(0, win.live_reload_generation, reloaded));
        assert!(!win.live_reload_in_flight);
        assert_eq!(win.items[0].size, Some((64, 40)));
        assert!(
            win.last_shown.is_none()
                && win.items[0].fitted.is_none()
                && win.items[0].fitted_failed.is_none()
        );
        win.shown_mut(0).unwrap().preview_running = true;
        win.shown_mut(0).unwrap().frames_pending.insert(3);
        let _ = win.update(Message::PreviewRendered(0, previous_load, 0, None));
        let _ = win.update(Message::FrameAllocated(0, previous_load, 3, None));
        let old = Arc::new(Frame {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
            delay: Duration::ZERO,
        });
        let _ = win.update(Message::FullRendered(
            0,
            previous_load,
            0,
            old.clone(),
            frame_handle(&old),
        ));
        let _ = win.update(Message::FullAllocated(0, previous_load, 0, old, None));
        assert!(win.shown().unwrap().preview_running);
        assert!(win.shown().unwrap().frames_pending.contains(&3));
        assert_eq!(win.shown().unwrap().image.width, 64);
        assert!(win.shown().unwrap().edited.is_none());
        let failed = win.update(Message::PreviewRendered(0, win.items[0].load, 0, None));
        assert!(!win.shown().unwrap().preview_running);
        if let Some(mut stream) = iced_runtime::task::into_stream(failed) {
            use iced::futures::StreamExt;
            assert!(iced::futures::executor::block_on(stream.next()).is_none());
        }

        // Dirty rotation or crop mode or Export dialog strictly blocks live reload
        let _ = win.update(Message::Edit(Edit::RotateRight));
        assert!(
            !win.can_live_reload_current(),
            "dirty pixel edit must strictly block live file-watch reload"
        );

        // 2. Vector SVG: Split View, Laser Pointer, Clean Live Reload, and Disk Mismatch Safety
        let svg_path = dir.path().join("diagram.svg");
        std::fs::write(
            &svg_path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect width="120" height="80" fill="#c45334"/></svg>"##,
        )
        .unwrap();
        let (mut svg_win, _) = ImageWindow::open(vec![(svg_path.clone(), Source::Svg)]);
        let svg_loaded = load(&svg_path, Source::Svg);
        let _ = svg_win.update(Message::Loaded(0, svg_win.items[0].load, svg_loaded));
        assert!(svg_win.is_svg());
        assert!(svg_win.item_matches_clean_disk_file(0));
        let _ = svg_win.update(Message::ToggleSplitOrientation(SplitOrientation::Horizontal));
        assert!(svg_win.split_view_active());
        assert_eq!(svg_win.split_orientation(), SplitOrientation::Horizontal);
        let _ = svg_win.split_canvas_event(CanvasEvent::ViewChanged {
            x: 0.,
            y: 0.,
            width: 400.,
            height: 300.,
        });
        let before = svg_win.shown().unwrap().render_pending.unwrap();
        let _ = svg_win.split_canvas_event(CanvasEvent::ZoomBy {
            factor: 8.,
            anchor: (100., 80.),
        });
        assert!(svg_win.shown().unwrap().render_pending.unwrap() > before);
        let _ = svg_win.shortcut(Action::LaserPointer);
        assert!(svg_win.laser_active());

        // Replace SVG on disk -> live reload updates dimensions seamlessly
        let svg_v2 = dir.path().join("diagram-v2.svg");
        std::fs::write(
            &svg_v2,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160"><circle cx="120" cy="80" r="60" fill="#2a5865"/></svg>"##,
        )
        .unwrap();
        std::fs::rename(&svg_v2, &svg_path).unwrap();
        assert!(!svg_win.item_matches_clean_disk_file(0));
        assert!(svg_win.can_live_reload_current());
        let _ = svg_win.update(Message::FileChangedOnDisk);
        assert!(svg_win.live_reload_in_flight);
        let svg_reloaded = load(&svg_path, Source::Svg);
        let _ = svg_win.update(Message::LiveReloaded(
            0,
            svg_win.live_reload_generation,
            svg_reloaded,
        ));
        assert_eq!(svg_win.items[0].size, Some((240, 160)));
        assert!(svg_win.item_matches_clean_disk_file(0));

        // 3. Opening the native Export picker must defer background live reload
        //    so a disk replacement while Save is open cannot invalidate `item.load`
        //    and silently drop the accepted ExportTargetFor response.
        let load_before_export = svg_win.items[0].load;
        let _ = svg_win.update(Message::Export);
        assert!(svg_win.export_dialog_open());
        let _ = svg_win.update(Message::ExportChoose);
        assert_eq!(svg_win.export_picker_open, 1);
        assert!(
            !svg_win.can_live_reload_current(),
            "open native Export save picker must defer live reload"
        );
        let svg_v3 = dir.path().join("diagram-v3.svg");
        std::fs::write(
            &svg_v3,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200"><rect width="300" height="200" fill="#222222"/></svg>"##,
        )
        .unwrap();
        std::fs::rename(&svg_v3, &svg_path).unwrap();
        let _ = svg_win.update(Message::FileChangedOnDisk);
        assert!(
            !svg_win.live_reload_in_flight,
            "watch tick must not start live reload while native Export picker is open"
        );
        assert_eq!(svg_win.items[0].load, load_before_export);
        let out_png = dir.path().join("exported-from-svg.png");
        let export_task = svg_win.update(Message::ExportTargetFor(
            0,
            load_before_export,
            Ok(Some((out_png, Vec::new()))),
        ));
        assert_eq!(svg_win.export_picker_open, 0);
        assert_eq!(
            svg_win.exports_running, 1,
            "accepted Save from native picker must start the export task"
        );
        assert!(
            !svg_win.can_live_reload_current(),
            "in-flight export must keep deferring live reload until completion"
        );
        drop(export_task);
        let _ = svg_win.update(Message::Exported(
            0,
            None,
            Ok(dir.path().join("exported-from-svg.png")),
        ));
        assert_eq!(svg_win.exports_running, 0);
        assert!(
            svg_win.can_live_reload_current(),
            "live reload must resume cleanly once Export finishes"
        );
    }
}

#[cfg(test)]
mod svg_backdrop_tests {
    use super::*;

    fn opened(dir: &Path, name: &str, svg: &[u8]) -> ImageWindow {
        let path = dir.join(name);
        std::fs::write(&path, svg).unwrap();
        let (mut win, _) = ImageWindow::open(vec![(path.clone(), Source::Svg)]);
        let loaded = load(&path, Source::Svg);
        let _ = win.update(Message::Loaded(0, win.items[0].load, loaded));
        win
    }

    /// Premium C8 decides only the viewer backdrop: a drawing with its own
    /// opaque page (even a light one) sits on the window's background, light
    /// marks on a clear canvas sit on dark. The ink brightness that export
    /// reads to pick a JPEG background stays whole either way.
    #[test]
    fn own_page_rule_sets_the_viewer_backdrop_and_keeps_brightness_for_export() {
        let dir = tempfile::tempdir().unwrap();
        let cream = opened(
            dir.path(),
            "cream.svg",
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><rect width="100" height="100" fill="#faf3e3"/><path d="M10 50 H90" stroke="#3a3a3a" stroke-width="2"/></svg>"##,
        );
        assert_eq!(cream.backdrop(), chrome::Backdrop::Warm);
        let marks = opened(
            dir.path(),
            "marks.svg",
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><circle cx="50" cy="50" r="20" fill="#ffffff"/></svg>"##,
        );
        assert_eq!(marks.backdrop(), chrome::Backdrop::Dark);
        let cutout = opened(
            dir.path(),
            "cutout.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path fill="white" fill-rule="evenodd" d="M0 0h100v100H0z M26 46h48v8H26z"/></svg>"#,
        );
        assert_eq!(cutout.backdrop(), chrome::Backdrop::Warm);
        let image = &cutout.shown().unwrap().image;
        assert!(image.svg_paints_background);
        assert!(image.svg_ink_luminance.is_some_and(|lum| lum > 0.80));
    }
}
