use super::*;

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
    /// A picture of this size as it was opened, in the window's own bytes.
    Opened((u32, u32), Bytes),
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
        let draw = |(width, height): (u32, u32), pixels: &[u8]| match max_side {
            Some(side) if side < width.max(height) => {
                editor::shrunk((width, height), pixels, side, Duration::ZERO)
                    .ok_or_else(|| "the image's pixels are incomplete".to_owned())
            }
            _ => Ok(Frame {
                width,
                height,
                pixels: pixels.to_vec(),
                delay: Duration::ZERO,
            }),
        };
        match self {
            Pixels::Svg(svg) => {
                let (width, height) = svg.size();
                let scale = max_side.map_or(1.0, |side| (side as f32 / width.max(height)).min(1.0));
                svg.render(scale).map_err(|error| error.describe())
            }
            Pixels::Edits(draw, _) => {
                let draw = draw
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
                    .ok_or("the edits were drawn already")?;
                Pixels::Raster(Arc::new(draw())).draw(max_side)
            }
            Pixels::Raster(frame) => draw((frame.width, frame.height), &frame.pixels),
            Pixels::Opened(size, pixels) => draw(*size, pixels),
        }
    }
}

/// A picture on its way to the clipboard.
#[derive(Debug, Clone)]
pub struct Copying {
    /// The photo's file, while it holds just what is copied.
    pub(super) path: Option<PathBuf>,
    pub(super) turn: crate::paste::CopyTurn,
    pub(super) _under_way: crate::pdf::arrivals::Arrival,
}

/// What to do about markup that would be lost by closing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    Cancel,
    Discard,
    Export,
}

/// The marks an export holds: whose, and how many edits were in the page
/// and sent to it once those under way had landed.
#[derive(Debug, Clone, Copy)]
pub struct MarksExported {
    pub(super) markup: u64,
    pub(super) edits: u64,
    pub(super) sent: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    AdjustColor,
    AdjustSize,
    Inspector,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Edit {
    /// Sharpen this way, or not at all.
    Sharpen(Option<prev_image::edit::Sharpen>),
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
    FocusSearch,
    SearchFocus(bool),
    SearchChanged(String),
    StepMatch {
        previous: bool,
    },
    DismissSearch,
    FoldSearch,
    Recognized(
        usize,
        u64,
        u64,
        Result<Arc<prev_pdf::text::TextLayout>, String>,
    ),
    Reading(crate::ui::reading::controls::Control),
    /// Opens the settings window; the app handles it.
    OpenSettings,
    /// The More menu's Start Screen row; the app shows Start.
    StartScreen,
    /// Paste with files copied in Finder; the app offers what to do.
    PasteFiles(crate::paste::CopiedFiles),
    /// A copied picture file, read, to paste onto the photo it was meant for.
    PastePicture(super::DropPhoto, prev_pdf::engine::Bitmap),
    OpenReadingAssistant,
    /// A message from the app's panel in this window's side, which the
    /// app takes back.
    Side(crate::ui::Outside),
    /// An image decoded, for its load (see [`next_load`]).
    Loaded(usize, u64, Result<LoadedImage, String>),
    /// The Mac photo engine's copy of an image, for its load: its
    /// thumbnail alone, or a screen-sized copy to show while it decodes.
    Early(usize, u64, bool, Option<early::EarlyImage>),
    /// An early copy for an arrow step may replace the previous frame now.
    EarlyAllocated(usize, u64, Option<Allocation>),
    /// Sibling images discovered asynchronously in a single photo's folder.
    FolderDiscovered(u64, Option<Vec<(PathBuf, Source)>>),
    /// A row has entered or left the filmstrip's prefetch margin.
    FilmstripRow(usize, bool),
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
    ContextZoom(Zoom),
    FitToWindow,
    /// Fill the window's width, as an agent asks; the toolbar has no
    /// button for it.
    FitWidth,
    /// A zoom, where 1.0 is actual size.
    ZoomTo(f32),
    Edit(Edit),
    PreviewRendered(usize, u64, u64, Option<Handle>),
    PreviewAllocated(usize, u64, u64, Option<Allocation>),
    FullRendered(usize, u64, u64, Arc<Frame>, Handle, Handle),
    FullAllocated(usize, u64, u64, Arc<Frame>, Handle, Option<Allocation>),
    /// An animation frame of an image is on the GPU.
    FrameAllocated(usize, u64, usize, Option<Allocation>),
    AutosaveDue(usize, u64),
    Saved(usize, u64, Result<(), String>),
    /// The full-size drawing of an edit that a newer one overtook.
    FullStopped(usize, u64, u64),
    /// The full-size drawing of an edit broke off, for its load.
    FullFailed(usize, u64, u64, String),
    TogglePanel(Panel),
    OpenSharpen,
    Sharpen(crate::ui::reading::sharpen::Event),
    /// Compare's picture: for which photo, load and edit.
    OriginalDrawn((usize, u64, u64), u32, Option<Allocation>),
    /// Cursor (`false`) or Hand (`true`), from ⋯ ▸ Image Display.
    Pointer(bool),
    ToggleSelecting,
    StartCrop,
    TogglePlayback,
    ApplyCrop,
    CancelCrop,
    Backdrop(chrome::Backdrop),
    Named(bool),
    ImageNamed(String),
    ImageRename,
    /// With what to say when the kept versions could not go along.
    ImageRenamed(usize, u64, prev_pdf::worker::RenameMove, Option<String>),
    RevealFile,
    Share,
    SharePrepared(chrome::ShareOrigin, Result<chrome::ShareCopy, String>),
    BarPressed,
    Tips(bool),
    MoreTips(bool),
    CopyImage,
    Copied(Copying, Result<Arc<[u8]>, String>),
    CopySvg,
    DragTitle,
    TrashCurrent,
    /// ⌘⌫ on a photo: the app asks first, as the setting says, and then
    /// sends `TrashIfCurrent`.
    AskTrash,
    /// Moves the photo shown to the Trash if it is still the file at this
    /// path: the one the person was asked about.
    TrashIfCurrent(PathBuf),
    Save,
    Context(Option<iced::Point>),
    /// Shows or hides the submenu beside the right-click menu.
    ContextDrill(bool),
    FilmstripContext(Option<(usize, iced::Point)>),
    FilmstripReveal(usize),
    FilmstripCopyImage(usize),
    FilmstripEdit(usize, Edit),
    /// File ▸ Revert To.
    RevertTo,
    VersionsListed(u64, Vec<Version>),
    AskRevert(Version),
    CancelRevert,
    SizeWidth(String),
    SizeHeight(String),
    KeepProportions(bool),
    InspectorLoaded(usize, Details, bool, Vec<Version>),
    /// The same, read from the file of this load.
    InspectorRead(usize, u64, Details, bool, Vec<Version>),
    KeywordsChanged(String),
    DescriptionChanged(String),
    SaveMetadata,
    RemoveLocation,
    MetadataSaved(u64, Result<(), String>),
    Revert(Version),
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
    ExportTarget(Result<Option<PathBuf>, String>),
    ExportTargetFor(usize, u64, Result<Option<PathBuf>, String>),
    Exported(usize, Option<u64>, Result<PathBuf, String>),
    /// Prints the image shown, as export would write it, and the result.
    Print,
    PrintFinished(Result<(), String>),
    DismissNotice,
    PanelResized(Drag),
    ToggleOverflow,
    CloseOverflow,
    ToggleMarkup,
    /// Undoes the latest image edit, or markup change while there is markup.
    Undo,
    Redo,
    /// The markup's page, made for the image at this index as of this load.
    MarkupMade(usize, u64, f32, Result<PendingMarkupFile, String>),
    /// [`markup::SLOW`] after Markup was turned on for the image at this
    /// index: if it is still being prepared, the bar says so.
    MarkupSlow(usize),
    MarkupShown(usize),
    Markup(usize, pdf_window::Message),
    MarkupExported(usize, MarksExported, Option<u64>, Result<PathBuf, String>),
    Close(CloseChoice),
    /// The answer to closing with edits prev could not write.
    Unsaved(pdf_window::UnsavedChoice),
    SidebarPressed(usize),
    SidebarMoved(iced::Point),
    SidebarReleased,
    /// A picture from the markup was saved to join the images.
    PictureSaved(
        Option<PathBuf>,
        usize,
        Option<Box<pdf_window::SidebarStamp>>,
    ),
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
    Laser(laser::Event),
    /// Periodic disk-change check for automatic live reload of clean Photos/SVGs.
    FileChangedOnDisk,
    /// Background reload for live file-watch completed.
    LiveReloaded(usize, u64, Result<LoadedImage, String>),
    /// Cascading `Open File` submenu events inside the `…` (More) menu.
    OpenMenu(crate::ui::reading::open_menu::OpenMenuEvent),
    /// Emitted when the user picks a recent file or Finder from `…` -> `Open File`.
    OpenFileRequest(crate::ui::reading::open_menu::OpenRequest),
    /// As [`pdf_window::Message::OpenDropped`].
    OpenDropped(Vec<PathBuf>, crate::pdf::arrivals::Arrival),
}
