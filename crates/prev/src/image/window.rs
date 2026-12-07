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

const THUMBNAIL_SIZE: u32 = 480;
const SIDEBAR_WIDTH: Width = Width::new(132., 132., 132.);
/// Space around a sidebar thumbnail: list padding and the frame.
const KEEP_AROUND: usize = 1;
/// Neighbors kept ready as screen-fitted GPU textures in the travel direction
/// (`3 ahead, 1 behind`) for single-frame, zero-blur arrow-key switching.
const FITTED_AHEAD: usize = 3;
const FITTED_BEHIND: usize = 1;
const MAX_CONCURRENT_FITTED: usize = 2;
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
    /// Its place among the window's images, from 0.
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
    thumbnail: Handle,
    /// A downscaled copy made from `full` with the decode, and its level.
    reduced: Option<(u32, Handle)>,
    transparent: bool,
    revision: Option<editor::Revision>,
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
    svg_tile: Option<SvgTile>,
    svg_tile_req: u64,
    svg_tile_pending: bool,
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
    fn new(image: LoadedImage) -> Self {
        Self {
            image,
            levels: HashMap::new(),
            levels_pending: HashSet::new(),
            render: None,
            render_pending: None,
            svg_req: 0,
            svg_tile: None,
            svg_tile_req: 0,
            svg_tile_pending: false,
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
    /// Explicitly opened or visited by the user (unvisited folder siblings
    /// stay out of already-open lookups and session restore).
    visited: bool,
}

/// A number for a new load of an image, never used before.
fn next_load() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LOADS: AtomicU64 = AtomicU64::new(1);
    LOADS.fetch_add(1, Ordering::Relaxed)
}

/// Markup over an image: the PDF tools on a page made of it. Markup lives
/// only as long as the window; exporting draws it into the pixels.
struct Markup {
    window: Box<PdfWindow>,
    /// The PDF made of the image, deleted once open.
    file: PathBuf,
    /// Image pixels per page point.
    scale: f32,
    /// The markup's edit count when it was last exported.
    exported: u64,
    /// Number of marked-up exports currently in flight to disk.
    exporting: usize,
}

impl Markup {
    /// Whether there are annotations, live typed edits, or an in-flight
    /// export that is not yet confirmed on disk.
    fn unexported(&self) -> bool {
        self.exporting > 0
            || (self.window.has_annotations() && self.window.edits() != self.exported)
            || self.window.is_typing()
    }
}

impl Drop for Markup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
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
    /// Turns floating, auto-hiding toolbars on or off; the app handles it.
    ToggleFloatingBars,
    /// Opens the settings window; the app handles it.
    OpenSettings,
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
    SvgTileRendered(usize, u64, u64, f32, (i32, i32), (u32, u32), Option<Handle>),
    SvgTileAllocated(
        usize,
        u64,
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
    PreviewRendered(usize, u64, Handle),
    PreviewAllocated(usize, u64, Option<Allocation>),
    FullRendered(usize, u64, Arc<Frame>),
    FullAllocated(usize, u64, Arc<Frame>, Option<Allocation>),
    /// An animation frame of an image is on the GPU.
    FrameAllocated(usize, usize, Option<Allocation>),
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
    Copied(Result<Frame, String>),
    CopySvg,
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
    MarkupMade(usize, f32, Result<PathBuf, String>),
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
    /// Pixel saves under way: the image and the edits' generation.
    saves_running: Vec<(usize, u64)>,
    /// Bound filmstrip edits waiting for an unloaded target photo to finish
    /// reloading its verified file before applying.
    pending_filmstrip_edits: Vec<(usize, Edit, Option<editor::Revision>)>,
    /// Metadata writes under way.
    metadata_running: usize,
    restoring: Option<(usize, u64)>,
    /// The last pixel save failed, and none has succeeded since.
    save_failed: bool,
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
        let thumb = thumbnail_of(&copy.frame);
        let handle = frame_handle(&copy.frame);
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
            let svg_ink_luminance = svg.average_ink_luminance();
            Ok(LoadedImage {
                width: width.round().max(1.0) as u32,
                height: height.round().max(1.0) as u32,
                frames: Vec::new(),
                full: None,
                thumbnail: rgba_handle(thumbnail.width, thumbnail.height, thumbnail.pixels.into()),
                svg: Some(svg),
                svg_source,
                svg_ink_luminance,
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
        thumbnail,
        reduced: None,
        transparent,
        revision: None,
    }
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

impl ImageWindow {
    /// The notices showing: the window's, then its current markup's.
    pub fn notices(&self) -> Vec<&str> {
        let markup = self.markup().and_then(|markup| markup.window.notice());
        self.notice.as_deref().into_iter().chain(markup).collect()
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
            pending_filmstrip_edits: Vec::new(),
            metadata_running: 0,
            restoring: None,
            save_failed: false,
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
            last_shown: None,
            color_prefs: pdf_window::ColorPrefs::default(),
            markup_tools: prev_store::settings::MarkupTools::default(),
            pending_scroll_to: None,
            zoom_anchor: None,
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

    /// Whether this window is browsing a folder discovered from a single open.
    pub fn folder_browsing(&self) -> bool {
        self.folder_browsing
    }

    /// Paths explicitly opened or visited by the user, excluding unvisited
    /// folder-discovered siblings so speculative neighbors stay out of
    /// already-open lookups and session restore.
    pub fn opened_paths(&self) -> impl Iterator<Item = &Path> {
        self.items
            .iter()
            .filter(|item| item.visited)
            .map(|item| item.path.as_path())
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

    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.items.iter().map(|item| item.path.as_path())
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
            index: self.current,
            count: self.items.len(),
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
        let editor = self.shown().and_then(|s| s.editor.as_ref());
        crate::share_macos::ShareStatus {
            edited: editor.map_or(0, |e| e.generation),
            saved: editor.map_or(0, |e| e.saved_generation),
            draft: self.has_unsaved_metadata()
                || self.markup().is_some_and(|markup| {
                    // Markup counts as missing from the file even once
                    // exported, as the export may have gone to another file.
                    markup.window.has_annotations() || markup.window.is_typing()
                }),
            stale: self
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
            || !self.pending_filmstrip_edits.is_empty()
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
        for (_, _, drawn, rendering) in self.unsaved_rendering() {
            if self.save_failed {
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
        self.flushing = !unsaved.is_empty() || !self.pending_filmstrip_edits.is_empty();
        let mut tasks = Vec::new();
        for (index, generation, drawn, rendering) in unsaved {
            if drawn {
                if !self.saves_running.contains(&(index, generation)) {
                    tasks.push(self.autosave(index, generation));
                }
            } else if !rendering {
                // Drawn full size, then written at once as flushing.
                tasks.push(self.render_full(index));
            }
        }
        let reload_targets: Vec<usize> = self
            .pending_filmstrip_edits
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
        component::dialog(
            base,
            Some(crate::ui::Icon::Warning),
            crate::fl!("pdf-unsaved-title"),
            crate::fl!("image-unsaved-failed"),
            vec![
                crate::ui::button(Kind::Text, crate::fl!("common-cancel"))
                    .on_press(Message::Unsaved(pdf_window::UnsavedChoice::Cancel))
                    .into(),
                crate::ui::button(Kind::Text, crate::fl!("pdf-unsaved-discard"))
                    .on_press(Message::Unsaved(pdf_window::UnsavedChoice::Discard))
                    .into(),
                crate::ui::button(Kind::Filled, crate::fl!("pdf-unsaved-export"))
                    .on_press(Message::Unsaved(pdf_window::UnsavedChoice::Export))
                    .into(),
            ],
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
        if self.items.len() <= 1 {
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
        let next = std::iter::once(current)
            .chain((1..=KEEP_AROUND).flat_map(|step| {
                let s = step as isize;
                [(current as isize + dir * s), (current as isize - dir * s)]
                    .into_iter()
                    .filter(|&p| p >= 0)
                    .map(|p| p as usize)
            }))
            .filter_map(|position| self.order.get(position).map(|&index| (position, index)))
            .find(|&(_, index)| matches!(self.items[index].state, ItemState::Waiting))
            .or_else(|| {
                show_filmstrip.then(|| {
                    self.order.iter().copied().enumerate().find(|&(_, index)| {
                        let item = &self.items[index];
                        item.thumbnail.is_none() && matches!(item.state, ItemState::Waiting)
                    })
                })?
            });
        for (position, &index) in self.order.iter().enumerate() {
            let item = &mut self.items[index];
            let editing = matches!(&item.state, ItemState::Loaded(shown) if shown.editor.is_some())
                || markup::keeps(item)
                || self
                    .chrome
                    .filmstrip_context
                    .is_some_and(|(target, _)| target == index)
                || self
                    .pending_filmstrip_edits
                    .iter()
                    .any(|(target, _, _)| *target == index);
            if position.abs_diff(current) > KEEP_AROUND
                && matches!(item.state, ItemState::Loaded(_))
                && !editing
            {
                item.state = ItemState::Waiting;
            }
        }
        let Some((position, index)) = next else {
            return prefetch;
        };
        // Photos away from the one shown are only wanted for their
        // thumbnails, which the Mac's photo engine makes without a full
        // decode.
        if position.abs_diff(current) > KEEP_AROUND
            && let Some(task) = self.start_early(index, true)
        {
            return Task::batch([prefetch, task]);
        }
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

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            #[cfg(target_os = "macos")]
            Message::OpenReadingAssistant => Task::none(),
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow
            | Message::ToggleAssistant
            | Message::Side(_) => Task::none(),
            Message::Loaded(index, load, result) => {
                let has_pending_edit = self
                    .pending_filmstrip_edits
                    .iter()
                    .any(|(target, _, _)| *target == index);
                let near = has_pending_edit
                    || self.photo_position_of(index).is_some_and(|position| {
                        position.abs_diff(self.photo_position()) <= KEEP_AROUND
                    });
                let Some(item) = self.items.get_mut(index) else {
                    return Task::none();
                };
                if item.load != load {
                    return Task::none();
                }
                let mut reduced = Task::none();
                let state = match result {
                    Ok(mut image) => {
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
                    self.pending_filmstrip_edits.retain(|entry| {
                        if entry.0 == index {
                            queued.push((entry.1, entry.2.clone()));
                            false
                        } else {
                            true
                        }
                    });
                    if matches!(self.items[index].state, ItemState::Loaded(_)) {
                        for (pending_edit, expected_revision) in queued {
                            let path = self.items[index].path.clone();
                            if expected_revision
                                .as_ref()
                                .is_some_and(|revision| !revision.matches(&path))
                            {
                                self.save_failed = true;
                                self.notice = Some(crate::fl!(
                                    "image-save-failed",
                                    path = path.display().to_string(),
                                    error = "the file changed on disk"
                                ));
                                continue;
                            }
                            if let Some(expected) = expected_revision
                                && let Some(shown) = self.shown_mut(index)
                            {
                                shown.image.revision = Some(expected);
                            }
                            pending_tasks.push(self.edit_at(index, pending_edit));
                        }
                    } else {
                        self.save_failed = true;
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
                let Some(payload) = payload else {
                    if let Some(item) = self.items.get_mut(index)
                        && item.load == load
                    {
                        item.fitted_failed = Some((
                            load,
                            prev_store::atomic::FileIdentity::of_path(&item.path).ok(),
                        ));
                    }
                    return self.prefetch_fitted();
                };
                let still_near = index == self.current || self.fitted_neighbors().contains(&index);
                let Some(item) = self.items.get_mut(index) else {
                    return self.prefetch_fitted();
                };
                if !still_near
                    || item.load != load
                    || matches!(item.state, ItemState::Loaded(ref s) if s.editor.is_some())
                    || markup::keeps(item)
                {
                    return self.prefetch_fitted();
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
                    if let Some(allocation) = allocation {
                        shown.render = Some((scale, allocation));
                    }
                }
                self.schedule()
            }
            Message::SvgTileRendered(index, load, req, scale, origin_px, size_px, handle) => {
                if self.items.get(index).is_none_or(|i| i.load != load)
                    || self.shown_mut(index).is_none_or(|s| s.svg_tile_req != req)
                {
                    return Task::none();
                }
                match handle {
                    Some(handle) => allocate(handle, move |allocation| {
                        Message::SvgTileAllocated(
                            index, load, req, scale, origin_px, size_px, allocation,
                        )
                    }),
                    None => self.update(Message::SvgTileAllocated(
                        index, load, req, scale, origin_px, size_px, None,
                    )),
                }
            }
            Message::SvgTileAllocated(index, load, req, scale, origin_px, size_px, allocation) => {
                if self.items.get(index).is_none_or(|i| i.load != load) {
                    return Task::none();
                }
                if let Some(shown) = self.shown_mut(index)
                    && shown.svg_tile_req == req
                {
                    shown.svg_tile_pending = false;
                    if let Some(allocation) = allocation {
                        shown.svg_tile = Some(SvgTile {
                            scale,
                            origin_px,
                            size_px,
                            allocation,
                        });
                    }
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
            Message::PictureSaved(path) => self.picture_saved(path),
            Message::Edit(edit) => {
                self.chrome.context = None;
                self.chrome.filmstrip_context = None;
                self.edit(edit)
            }
            Message::PreviewRendered(index, generation, handle) => {
                let Some(shown) = self.shown_mut(index) else {
                    return Task::none();
                };
                shown.preview_running = false;
                let latest = shown.editor.as_ref().map_or(0, |editor| editor.generation);
                let wanted = std::mem::take(&mut shown.preview_wanted);
                let show = if generation == latest {
                    allocate(handle, move |allocation| {
                        Message::PreviewAllocated(index, generation, allocation)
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
            Message::FrameAllocated(index, number, allocation) => {
                let Some(shown) = self.shown_mut(index) else {
                    return Task::none();
                };
                shown.frames_pending.remove(&number);
                if let Some(allocation) = allocation {
                    shown.frame_allocations.insert(number, allocation);
                }
                Task::none()
            }
            Message::PreviewAllocated(index, generation, allocation) => {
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
            Message::FullRendered(index, generation, frame) => {
                // Kept and saved at once; shown once on the GPU, which a
                // window out of sight may not get to soon.
                let saving = self.full_kept(index, generation, &frame);
                let handle = frame_handle(&frame);
                let shown = allocate(handle, move |allocation| {
                    Message::FullAllocated(index, generation, frame.clone(), allocation)
                });
                Task::batch([saving, shown])
            }
            Message::FullAllocated(index, generation, frame, allocation) => {
                self.full_rendered(index, generation, frame, allocation)
            }
            Message::AutosaveDue(index, generation) => self.autosave(index, generation),
            Message::Saved(index, generation, result) => {
                if let Some(at) = self
                    .saves_running
                    .iter()
                    .position(|running| *running == (index, generation))
                {
                    self.saves_running.remove(at);
                }
                self.save_failed = result.is_err();
                match result {
                    Ok(()) => {
                        if let Some(editor) = self
                            .shown_mut(index)
                            .and_then(|shown| shown.editor.as_mut())
                        {
                            editor.saved_generation = editor.saved_generation.max(generation);
                            editor.original_kept = true;
                        }
                        // Written through: later edits wait the autosave's
                        // time again, as File > Share leaves the window open.
                        if self.unsaved().next().is_none()
                            && self.pending_filmstrip_edits.is_empty()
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
                    Err(error) => self.notice = Some(error),
                }
                Task::none()
            }
            Message::TogglePanel(panel) => {
                let edits = matches!(panel, Panel::AdjustSize | Panel::AdjustColor);
                if edits && self.panel != Some(panel) && !self.editable() {
                    return Task::none();
                }
                self.overflow_open = false;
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
            | Message::Copied(_)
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
                if let Some(inspector) = &mut self.inspector {
                    inspector.keywords = value;
                }
                Task::none()
            }
            Message::DescriptionChanged(value) => {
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
                        if let Some(item) = self.items.iter_mut().find(|item| item.load == load) {
                            item.metadata_revision += 1;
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
                    item.state = ItemState::Waiting;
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
                self.items[self.current].early = None;
                self.selection = None;
                Task::batch([self.load_next(), self.refresh_inspector()])
            }
            Message::ToggleOverflow => {
                self.chrome.name = None;
                self.chrome.context = None;
                self.overflow_open = !self.overflow_open;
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
        if index >= self.items.len() || index == self.current {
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
        if self.panel != Some(Panel::Inspector) {
            self.panel = None;
        }
        self.current = index;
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
        self.fit = Fit::Fit;
        self.pending_scroll_to = None;
        self.zoom_anchor = None;
        let frames = self.restart_animation();
        // Sidebar entries share one height, so scrolling proportionally keeps
        // the current one fully in view.
        let fraction = self.photo_position() as f32 / (self.items.len() - 1).max(1) as f32;
        let follow = operation::snap_to(
            self.sidebar_id.clone(),
            scrollable::RelativeOffset {
                x: 0.0,
                y: fraction,
            },
        );
        Task::batch([
            commit,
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
                    Message::FrameAllocated(index, number, allocation)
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
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if let Some(svg) = &shown.image.svg {
            let wanted = placement.zoom * device_scale;
            let (svg_w, svg_h) = svg.size();
            // Tier-1 whole-artboard base texture capped at 4 MP / 2048 px a side.
            let max_base_px: f64 = 4.0 * 1024.0 * 1024.0;
            let base_cap_area = (max_base_px
                / (f64::from(svg_w.max(1.0)) * f64::from(svg_h.max(1.0))))
            .sqrt() as f32;
            let base_cap_side = 2048.0 / svg_w.max(svg_h).max(1.0);
            let base_wanted = svg.effective_scale(wanted.min(base_cap_area).min(base_cap_side));
            let base_current = shown
                .render
                .as_ref()
                .map(|(scale, _)| *scale)
                .or(shown.render_pending);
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
                    let ex = (raw_x1 + pad_x).clamp(ox + 1, art_w);
                    let ey = (raw_y1 + pad_y).clamp(oy + 1, art_h);
                    let tw = (ex - ox) as u32;
                    let th = (ey - oy) as u32;
                    let covers = shown.svg_tile.as_ref().is_some_and(|t| {
                        (t.scale - wanted).abs() / wanted.max(0.001) <= 0.05
                            && t.origin_px.0 <= raw_x0
                            && t.origin_px.1 <= raw_y0
                            && t.origin_px.0 + t.size_px.0 as i32 >= raw_x1
                            && t.origin_px.1 + t.size_px.1 as i32 >= raw_y1
                    });
                    if !covers
                        && !shown.svg_tile_pending
                        && u64::from(tw) * u64::from(th) <= prev_image::svg::MAX_REGION_PIXELS
                    {
                        shown.svg_tile_req = shown.svg_tile_req.wrapping_add(1).max(1);
                        let req = shown.svg_tile_req;
                        shown.svg_tile_pending = true;
                        let svg = svg.clone();
                        tasks.push(Task::perform(
                            spawn(move || svg.render_region(wanted, ox, oy, tw, th)),
                            move |result| {
                                let handle = result
                                    .ok()
                                    .and_then(Result::ok)
                                    .map(|frame| frame_handle(&frame));
                                Message::SvgTileRendered(
                                    index,
                                    load,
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
                shown.svg_tile = None;
                shown.svg_tile_pending = false;
            }
            return Task::batch(tasks);
        }
        if shown.image.frames.len() != 1 {
            return Task::none();
        }
        let level = view::downscale_level(shown.image.width, placement.image.width * device_scale);
        if level == 1 || shown.levels.contains_key(&level) || !shown.levels_pending.insert(level) {
            return Task::none();
        }
        let Some(full) = shown.image.full.clone() else {
            return Task::none();
        };
        let (width, height) = (shown.image.width, shown.image.height);
        let generation = shown.shown_generation;
        let load = self.items[index].load;
        Task::perform(
            spawn(move || downscale(&full, width, height, level)),
            move |result| {
                Message::LevelReady(index, load, generation, level, result.ok().flatten())
            },
        )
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
        let placement = self.placement()?;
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
                let fitted_gpu = unedited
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

    pub(super) fn edit_at(&mut self, index: usize, edit: Edit) -> Task<Message> {
        let is_current = index == self.current;
        if index >= self.items.len() {
            return Task::none();
        }
        // Until prev's own decode of the photo is in, only the photo
        // engine's copy of it may show: nothing turns or flips that, and
        // nothing is kept to do later.
        if matches!(
            edit,
            Edit::RotateLeft | Edit::RotateRight | Edit::FlipHorizontal | Edit::FlipVertical
        ) && !self.item_decoded(index)
        {
            return Task::none();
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
                Edit::Undo | Edit::Redo | Edit::Apply(Operation::Color(_))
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
        Task::perform(
            spawn(move || frame_handle(&job())),
            move |result| match result {
                Ok(handle) => Message::PreviewRendered(index, generation, handle),
                Err(_) => Message::PreviewRendered(index, 0, Handle::from_rgba(1, 1, vec![0; 4])),
            },
        )
    }

    fn render_full(&mut self, index: usize) -> Task<Message> {
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        let Some(editor) = shown.editor.as_ref() else {
            return Task::none();
        };
        let generation = editor.generation;
        let job = editor.render_full();
        shown.full_rendering = Some(generation);
        Task::perform(spawn(move || Arc::new(job())), move |result| match result {
            Ok(frame) => Message::FullRendered(index, generation, frame),
            Err(_) => Message::Saved(
                index,
                generation,
                Err(crate::fl!("image-rendering-stopped")),
            ),
        })
    }

    /// Keeps a finished full-size render as the edited image, which the
    /// autosave writes.
    fn full_kept(&mut self, index: usize, generation: u64, frame: &Arc<Frame>) -> Task<Message> {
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
        self.items[index].thumbnail = Some(thumbnail_of(frame));
        self.items[index].size = Some((frame.width, frame.height));
        if self.flushing {
            return self.autosave(index, generation);
        }
        Task::perform(
            spawn(move || std::thread::sleep(AUTOSAVE_DELAY)),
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
        let pixels = Bytes::from(frame.pixels.clone());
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
                .any(|(running, _)| *running == index)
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
        let keep_original = !editor.original_kept;
        let frame = Arc::clone(frame);
        self.saves_running.push((index, generation));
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
        if !self.can_revert() {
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
                return Task::done(Message::Exported(index, None, Err(err)));
            }
            let bg = svg_background.unwrap_or(editor::SvgBackground::Transparent);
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
        if self
            .markup()
            .is_some_and(|markup| markup.window.has_annotations() || markup.window.is_typing())
        {
            return self
                .export_marked(pending, frame, generation)
                .unwrap_or_else(Task::none);
        }
        let original = self.items[index].path.clone();
        let PendingExport { path, format, .. } = pending;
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
                editor.saved_generation = editor.saved_generation.max(generation);
                editor.original_kept = true;
                if self.unsaved().next().is_none() {
                    self.save_failed = false;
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
        let Some((page, title)) = self.printed_page() else {
            return Task::none();
        };
        Task::perform(
            async move { crate::print::print_page(page.await?, title).await },
            Message::PrintFinished,
        )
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

    /// Whether prev's own decode of the photo shown is in. Before it, at
    /// most the Mac photo engine's copy shows, and Rotate, flip and Markup
    /// do nothing, by any route.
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
        self.unsaved_rendering().next().is_some() || !self.pending_filmstrip_edits.is_empty()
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

    pub fn dismiss_overflow(&mut self) {
        self.overflow_open = false;
        self.chrome.context = None;
        self.chrome.filmstrip_context = None;
    }

    pub fn is_current_svg(&self) -> bool {
        self.is_svg()
    }

    pub fn has_multiple(&self) -> bool {
        self.items.len() > 1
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

    pub fn can_edit_without_markup(&self) -> bool {
        self.can_edit_current() && !self.marked()
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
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
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize => self.update(Message::ActualSize),
            Action::ZoomToFit => self.update(Message::FitToWindow),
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
            Action::AdjustColor => self.update(Message::TogglePanel(Panel::AdjustColor)),
            Action::Inspector => self.update(Message::TogglePanel(Panel::Inspector)),
            Action::Export => self.export(),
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
        if modifiers.control() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        if self.export_dialog_open()
            || self.chrome.name.is_some()
            || self.chrome.revert.is_some()
            || self.chrome.tips
            || self.overflow_open
            || self.close_prompt
        {
            return None;
        }
        match key.as_ref() {
            Key::Named(Named::Enter) if self.cropping => Some(self.update(Message::ApplyCrop)),
            Key::Character(ch)
                if self.is_svg() && ch.eq_ignore_ascii_case("b") && !self.cropping =>
            {
                self.cycle_backdrop(modifiers.shift());
                Some(Task::none())
            }
            Key::Character(ch)
                if self.is_svg()
                    && ch.eq_ignore_ascii_case("g")
                    && !modifiers.shift()
                    && !self.cropping =>
            {
                Some(self.update(Message::TogglePixelGrid))
            }
            Key::Named(Named::ArrowRight | Named::PageDown) => Some(self.step_photo(1)),
            Key::Named(Named::ArrowLeft | Named::PageUp) => Some(self.step_photo(-1)),
            Key::Named(Named::ArrowDown) => {
                if self
                    .placement()
                    .is_some_and(|p| p.content.1 > self.view.3 + 1.0)
                {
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
        let overlay_open = self.overflow_open
            || self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self.chrome.tips;
        component::with_tooltips_suppressed(overlay_open, || {
            self.view_with_inner(side, strip, width)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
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
            );
        }
        let canvas: Element<'_, Message> =
            match &self.items[self.current].state {
                ItemState::Failed(error) => component::empty_state(
                    Icon::BrokenImage,
                    crate::fl!("image-open-failed"),
                    error.as_str(),
                ),
                _ => match self.placement() {
                    Some(placement) => scroll(
                        ImageCanvas::new(
                            self.display_handle(),
                            placement,
                            self.next_frame,
                            Message::Canvas,
                        )
                        .svg(self.is_svg())
                        .svg_tile(self.shown().and_then(|s| s.svg_tile.as_ref()).map(|t| {
                            SvgTileDraw {
                                handle: t.allocation.handle(),
                                origin_px: t.origin_px,
                                size_px: t.size_px,
                                tile_scale: t.scale,
                            }
                        }))
                        .pixel_grid(self.chrome.pixel_grid)
                        .selection(
                            self.selecting && self.editable(),
                            self.selection.filter(|_| self.editable()),
                        )
                        .shadow(!self.transparent() && self.backdrop() != chrome::Backdrop::Check)
                        .cropping(self.cropping)
                        .device_scale(self.device_scale),
                    )
                    .id(self.canvas_id.clone())
                    .direction(Direction::Both {
                        vertical: component::thin_scrollbar(),
                        horizontal: component::thin_scrollbar(),
                    })
                    .style(style::scrollbar)
                    .width(Fill)
                    .height(Fill)
                    .into(),
                    None => component::empty_state(Icon::Image, crate::fl!("image-opening"), ""),
                },
            };
        self.frame_view(canvas, None, space().into(), side, strip)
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
    ) -> Element<'a, Message> {
        let bottom = markup_bar.is_some();
        let canvas = self.with_canvas_chrome(canvas);
        let mut content = iced::widget::Row::new().height(Fill);
        if self.sidebar && self.items.len() > 1 && !self.chrome.narrow.get() {
            content = content.push(
                container(self.sidebar_view())
                    .clip(true)
                    .width(self.sidebar_width.value)
                    .height(Fill)
                    .style(ui::reading::paper),
            );
        }
        let canvas =
            if self.chrome.narrow.get() && self.chrome.filmstrip_overlay && self.items.len() > 1 {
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
        content = content.push(canvas);
        let mut window = iced::widget::column![self.toolbar()];
        if let Some(strip) = strip {
            window = window.push(strip);
        }
        if let Some(markup_bar) = markup_bar {
            window = window.push(markup_bar);
        }
        if let Some(panel) = self.panel {
            content = content.push(Element::new(ui::bound::Bound::new(
                (self.current, self.items[self.current].load),
                self.panel_view(panel),
            )));
        }
        if let Some(side) = side {
            content = content.push(side);
        }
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
        let page = match &self.pending_export {
            Some(pending) => self.export_prompt(page, pending),
            None => page,
        };
        let page = match self.export_choice.as_ref().filter(|choice| choice.open) {
            Some(choice) => self.export_dialog_view(page, choice),
            None => page,
        };
        let page = if self.close_prompt {
            self.close_prompt_view(page)
        } else if self.unsaved_prompt {
            self.unsaved_dialog(page)
        } else {
            page
        };
        let page = self.with_reading_dialog(page);
        iced::widget::stack![page, overlay].into()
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
}
