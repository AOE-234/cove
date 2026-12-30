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
use iced::widget::{Id, container, operation, slider, space};
use iced::{Center, Element, Fill, Padding, Task};
use prev_image::ImageFormat;
use prev_image::apple::DisplayProfile;
use prev_image::decode::{Frame, decode_owned};
use prev_image::edit::{ColorAdjust, Operation};
use prev_image::encode::SaveFormat;
use prev_image::metadata::{self, Details};
use prev_image::svg::Svg;
use prev_store::versions::{Version, VersionStore};

use super::canvas::{CanvasEvent, ImageCanvas, Selection, SvgTileDraw};
use super::editor::{self, Editor, OnDisk};
use super::view::{self, Fit, Placement, ZOOM_STEP};
use crate::bg::spawn;
use crate::dialog;
use crate::i18n::Describe;
use crate::pdf::viewer::{PdfMessage, Zoom};
use crate::pdf::window::{self as pdf_window, PdfWindow};
use crate::shortcuts::Action;
use crate::ui::button::Kind;
use crate::ui::component::{self, Backdrop};
use crate::ui::reading::{self as reading, document as reader, laser};
use crate::ui::resize::{Drag, Width};
use crate::ui::{self, Icon, Type, icon, style};

mod chrome;
pub use chrome::tips_sheet;
mod dnd;
pub use dnd::DropPhoto;
mod early;
mod folder;
mod gap;
pub(super) mod half;
mod marked;
mod markup;
mod siblings;

pub use crate::ui::reading::actions::CanvasBackdrop;
pub use folder::{compare_names, image_source_by_extension};
pub use gap::Gap;

mod cache;
mod commands;
mod dispatch;
mod export;
mod loading;
mod panels;
mod saving;
mod schedule;
mod search;
mod session;
mod sharpen;
mod split;
mod types;
mod update_edit;
mod update_nav;

#[path = "window/view.rs"]
mod window_view;

pub use cache::prepare;
use cache::*;
pub use types::{CloseChoice, Edit, MarksExported, Message, Panel, Pixels, ShownImage, Source};
#[cfg(test)]
use window_view::{meta_label, meta_value};

const THUMBNAIL_SIZE: u32 = 480;
const SIDEBAR_WIDTH: f32 = 132.;
/// Keep small full decodes near the current image. For a large still, an
/// uploaded fitted copy is enough until the reader actually selects it.
const KEEP_AROUND: usize = 1;
const LARGE_STILL: u64 = 8 * 1024 * 1024;
const THUMBNAILS_AROUND: usize = 40;
/// Neighbors kept ready as screen-fitted GPU textures in the travel direction
/// (`2 ahead, 1 behind`) for single-frame, zero-blur arrow-key switching.
const FITTED_AHEAD: usize = 2;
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

/// A decoded image, ready to show.
#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub width: u32,
    pub height: u32,
    /// Raster frames with their delays; empty for SVG.
    frames: Vec<(Handle, Duration)>,
    /// Original colour numbers for editing and writing. Display handles
    /// share these bytes unless the source uses a wide RGB profile.
    full: Option<Bytes>,
    profile: Option<DisplayProfile>,
    svg: Option<Svg>,
    /// First page drawn while preparing the selected drawing. Consumed
    /// when scheduling its first GPU upload.
    opening_svg: Option<(f32, Handle)>,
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
    copy_only: Option<prev_image::decode::CopyOnly>,
    revision: Option<editor::Revision>,
}

impl LoadedImage {
    fn copy_warning(&self) -> Option<String> {
        use prev_image::decode::CopyOnly;
        Some(match self.copy_only? {
            CopyOnly::MultiPage => crate::fl!("image-tiff-page-only"),
            CopyOnly::DeepColour => crate::fl!("image-depth-copy"),
            CopyOnly::Layers => crate::fl!("image-layers-copy"),
            CopyOnly::Notes => crate::fl!("image-notes-copy"),
        })
    }

    /// The format that can replace the file without losing any of it.
    fn saves_as(&self, format: prev_image::ImageFormat) -> Option<SaveFormat> {
        match self.copy_only {
            Some(_) => None,
            None => SaveFormat::for_saving(format, false),
        }
    }

    pub fn session_identity(&self) -> Option<prev_store::atomic::FileIdentity> {
        self.revision.as_ref()?.snapshot()
    }
}

enum ItemState {
    Waiting,
    Loading,
    Loaded(Box<Shown>),
    Failed(ui::reading::folder::Trouble),
}

/// A viewport-cropped Retina SVG tile held on the GPU.
struct SvgTile {
    scale: f32,
    origin_px: (i32, i32),
    size_px: (u32, u32),
    allocation: Allocation,
}

/// A worker holds only a weak reference, so replacing or closing the
/// viewport cancels the old render at its next strip.
struct PendingTile {
    scale: f32,
    bounds: iced::Rectangle,
    live: Arc<()>,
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
    svg_tile_pending: [Option<PendingTile>; 2],
    editor: Option<Editor>,
    /// Quarter turns to draw on the resident image until its replacement is ready.
    pending_turns: u8,
    /// Signed total for the canvases. Replacing resident pixels never starts a new turn.
    turns: i32,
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
    /// A large photo selected from another photo waits for a confirmed
    /// upload before replacing the frame shown during the step.
    stepping: bool,
    /// Generation of the edits a full-size render was started for and
    /// has not come back from. There is only ever one under way.
    full_rendering: Option<u64>,
    /// Newer edits wait for that render to end, to be drawn in one go.
    full_wanted: bool,
}

impl Shown {
    fn turn_by(&mut self, quarters: u8) {
        self.pending_turns = (self.pending_turns + quarters) % 4;
        self.turns = self.turns.wrapping_add(if quarters == 3 {
            -1
        } else {
            i32::from(quarters)
        });
    }

    fn discard_svg_tile(&mut self, slot: usize) {
        self.svg_tile[slot] = None;
        if self.svg_tile_pending[slot].take().is_some() {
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
            svg_tile_pending: [None, None],
            editor: None,
            pending_turns: 0,
            turns: 0,
            preview: None,
            full_allocation: None,
            preview_running: false,
            preview_wanted: false,
            shown_generation: 0,
            edited: None,
            kept_generation: 0,
            exported_generation: 0,
            full_rendering: None,
            full_wanted: false,
            frame_allocations: HashMap::new(),
            frames_pending: HashSet::new(),
            reduced: None,
            stepping: false,
        }
    }

    fn is_editable(&self) -> bool {
        self.image.svg.is_none() && self.image.frames.len() == 1 && self.image.full.is_some()
    }

    /// The image as currently edited, or the original, sharing its bytes:
    /// copying a whole photo here would hold the window up.
    fn current_pixels(&self) -> Option<Pixels> {
        if let Some(edited) = &self.edited {
            return Some(Pixels::Raster(Arc::clone(edited)));
        }
        let size = (self.image.width, self.image.height);
        Some(Pixels::Opened(size, self.image.full.clone()?))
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
        self.current_pixels().map(LatestFrame::Drawn)
    }
}

/// An image for export or print: drawn already, or drawn when needed.
enum LatestFrame {
    Svg {
        svg: Svg,
        size: (u32, u32),
        background: Option<[u8; 3]>,
    },
    Drawn(Pixels),
    Draw(Box<dyn FnOnce() -> Frame + Send>),
}

impl LatestFrame {
    fn svg(svg: Svg, scale: f32, exact: Option<(u32, u32)>, background: Option<[u8; 3]>) -> Self {
        let size = exact.unwrap_or_else(|| {
            let scale = svg.effective_scale(scale);
            let (w, h) = svg.size();
            (
                (w * scale).ceil().max(1.) as u32,
                (h * scale).ceil().max(1.) as u32,
            )
        });
        Self::Svg {
            svg,
            size,
            background,
        }
    }

    /// Draw off the interface thread, using the requested output dimensions.
    fn draw(self) -> Result<Arc<Frame>, String> {
        match self {
            LatestFrame::Svg {
                svg,
                size: (w, h),
                background,
            } => svg
                .render_exact(w, h, background)
                .map(Arc::new)
                .map_err(|e| e.describe()),
            LatestFrame::Drawn(Pixels::Raster(frame)) => Ok(frame),
            LatestFrame::Drawn(pixels) => pixels.draw(None).map(Arc::new),
            LatestFrame::Draw(job) => Ok(Arc::new(job())),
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
    /// The tool to take up once the markup opens.
    on_open: Option<dnd::OnOpen>,
    waiting: Vec<dnd::Waiting>,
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

// Messages are cloneable. Only one delivery takes the temporary file.
type PendingMarkupFile = Arc<std::sync::Mutex<Option<tempfile::TempPath>>>;

/// Markup over an image: the PDF tools on a page made of it. Markup lives
/// only as long as the window; exporting draws it into the pixels.
struct Markup {
    /// Never used by another markup, also not one on the same photo.
    id: u64,
    window: Box<PdfWindow>,
    /// The PDF made of the image, deleted once open.
    file: Option<tempfile::TempPath>,
    /// Image pixels per page point.
    scale: f32,
    /// The markup's edit count when it was last exported.
    exported: u64,
    discarded_for_quit: Option<(u64, bool)>,
    /// Marked-up exports in flight to disk.
    exporting: usize,
    shown: bool,
    made: Instant,
}

impl Markup {
    fn may_have_notes(&self) -> bool {
        self.window.editing_note() || self.window.viewer().is_some_and(|v| v.has_note_markup())
    }

    fn has_content(&self) -> bool {
        self.window.has_annotations()
            || self.window.has_unsaved_in_flight_edits()
            || self.window.is_typing()
            || self.window.arriving()
    }

    /// Whether there are annotations, live typed edits, or an in-flight
    /// export that is not yet confirmed on disk.
    fn unexported(&self) -> bool {
        self.exporting > 0
            || (self.window.has_annotations() && self.window.edits() != self.exported)
            || self.window.has_unsaved_in_flight_edits()
            || self.window.is_typing()
    }

    /// Marks closing would lose. A running export is waited for, and asked
    /// about once it has ended.
    fn at_risk(&self) -> bool {
        self.exporting == 0 && self.unexported()
    }

    fn edits_sent(&self) -> u64 {
        self.window
            .viewer()
            .map_or(0, crate::pdf::viewer::PdfViewer::edits_sent)
    }
}

/// Read-only secondary viewport for same-document Photo/SVG Split View.
struct SplitImagePane {
    fit: Fit,
    view: (f32, f32, f32, f32),
    scroll_id: Id,
}

impl SplitImagePane {
    fn new(width: f32, height: f32) -> Self {
        Self {
            fit: Fit::Fit,
            view: (0.0, 0.0, width.max(160.0), height.max(160.0)),
            scroll_id: Id::unique(),
        }
    }
}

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
    /// Another file has the photo's name, or none has. Asked when the window
    /// opens, not at every redraw.
    replaced: bool,
}

/// An export waiting for the user to confirm a name whose extension does
/// not match the chosen format.
struct PendingExport {
    path: prev_store::atomic::ExportTarget,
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
    saving: Option<(String, String)>,
    save_failed: bool,
}

pub struct ImageWindow {
    shell: crate::ui::reading::shell::ReaderShell,
    items: Vec<Item>,
    shared_files: std::collections::BTreeMap<usize, crate::saving::SharedFile<()>>,
    first_visit: Option<usize>,
    order: Vec<usize>,
    current: usize,
    sidebar: bool,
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
    /// Where Ask in the right-click menu goes, for its name.
    pub ask_destination: crate::ask::Destination,
    selection: Option<Selection>,
    color: ColorAdjust,
    size_input: (String, String),
    keep_proportions: bool,
    inspector: Option<Inspector>,
    pending_export: Option<PendingExport>,
    /// The export choices, kept for the next export from this window, and
    /// whether their dialog is showing.
    export_choice: Option<ExportChoice>,
    /// Asking whether to close with markup not exported.
    close_prompt: bool,
    /// Since when it asks because something has not arrived.
    late_asked: Option<Instant>,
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
    /// taken down only when that same photo saves cleanly.
    save_failed_notice: Option<(PathBuf, String)>,
    /// The window is closing or prev quitting: edits are written as soon
    /// as their full-size image is drawn, without the autosave's wait.
    flushing: bool,
    /// Asking whether to close without the edits prev could not write.
    unsaved_prompt: bool,
    /// What the reader chose to close without.
    discarded: Vec<saving::Unkept>,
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
    filmstrip_rows: std::collections::BTreeSet<usize>,
    thumbnail_used: HashMap<usize, u64>,
    /// Do not immediately request an evicted speculative picture again.
    prefetch_limited: bool,
    resume_detail: bool,
    /// Last sharp frame drawn, held briefly across a cold arrow step so the
    /// canvas never flashes blank while a skipped-to photo decodes.
    last_shown: Option<(Handle, (u32, u32))>,
    /// Shared markup color picker preferences synced from app settings.
    color_prefs: pdf_window::ColorPrefs,
    /// Shared markup tool preferences synced from app settings.
    markup_tools: prev_store::settings::MarkupTools,
    /// Whether the words of a photo in Markup are read without being asked.
    pub live_text_enabled: bool,
    /// Ignore stale scroll reports during zoom.
    pending_scroll_to: Option<((f32, f32), (f32, f32))>,
    forgotten_view_size: Option<(f32, f32)>,
    /// Image fraction under the pointer across zoom ticks.
    zoom_anchor: Option<((f32, f32), (f32, f32))>,
    /// Exact Trash path returned by macOS `trashItemAtURL`, recorded only in
    /// unit tests so tests clean up exclusively their own temporary file.
    #[cfg(test)]
    last_trashed_path: Option<PathBuf>,
    /// Optional read-only secondary reference pane for Photo/SVG Split View.
    split_pane: Option<SplitImagePane>,
    split_bounds: std::cell::Cell<iced::Rectangle>,
    /// Monotonic counter guarding background live-reload replies against stale swaps.
    live_reload_generation: u64,
    live_reload_in_flight: Option<prev_store::atomic::FileIdentity>,
    live_reload_refused: Option<(usize, prev_store::atomic::FileIdentity)>,
    /// Number of open native Save dialogs spawned by Export, so background
    /// file-watch reloads never invalidate the item's load id before Save lands.
    export_picker_open: usize,
    /// Number of in-flight raster/SVG exports writing from this window.
    exports_running: usize,
    /// A print, from its press until its panel is closed.
    printing: crate::pdf::arrivals::Arrivals,
    /// Drops let go on a photo and still being read.
    arrivals: crate::pdf::arrivals::Arrivals,
    /// Copies still being made for the clipboard. Closing and quitting wait.
    copies: crate::pdf::arrivals::Arrivals,
    /// Closing goes on without what is still on its way.
    closes_without: bool,
    /// The photo to show once this one's description and keywords are saved,
    /// and whether to export it then.
    select_after_save: Option<(usize, bool)>,
}

crate::ui::reading::shell::reader_shell!(ImageWindow, bool, split_view_active);

/// Why a photo with markup open is not moved to the Trash.
const MARKUP_BEFORE_TRASH: &str =
    "Export or discard this file’s markup before moving it to the Trash.";

/// Moves `path` to the system Trash safely (never permanently unlinking),
/// through prev-store's one Trash step. Returns the resulting
/// Trash path when reported by macOS.
fn trash_file(
    path: &Path,
    expected: Option<&prev_store::atomic::FileIdentity>,
) -> Result<Option<PathBuf>, String> {
    let expected = expected.ok_or("The photo’s revision could not be verified.")?;
    prev_store::trash::move_to_trash(path, Some(expected)).map_err(|refusal| refusal.to_string())
}

#[cfg(test)]
#[path = "window/tests.rs"]
mod meta_tests;
#[cfg(test)]
mod opening_snapshot_tests;
#[cfg(test)]
mod svg_backdrop_tests;
