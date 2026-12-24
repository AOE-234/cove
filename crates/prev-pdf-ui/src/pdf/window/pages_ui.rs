//! Page editing in the window: the Pages menu, selecting and dragging
//! thumbnails, copying pages between windows, inserting files, applying
//! redactions and the export dialog.

mod actions;
mod drop_indicator;
mod export_dialog;

pub(super) use drop_indicator::drop_indicator_overlay;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::{column, row};
use iced::keyboard::Modifiers;
use iced::widget::container;
use iced::{Element, Fill, Point, Task};
use prev_pdf::engine::{ExportOptions, PageDisplay, Reduce};
use prev_pdf::worker::flatten;

use super::drag_ui::{PageOrder, PagesDragFile, SidebarStamp};
use super::{Message, PdfWindow, State, THUMBNAIL_SPACING, thumbnail_height};
use crate::bg::spawn;
use crate::dialog;
use crate::i18n::Describe;
use crate::pdf::export::{self, Format};
use crate::pdf::viewer::{PdfMessage, PdfViewer, Pick};
use crate::ui::button::Kind as ButtonKind;
use crate::ui::component::{self, Backdrop};
use crate::ui::reading::actions::PageAction;
use crate::ui::reading::switch::{self, choice};
use crate::ui::{self, Icon, Type, style};

/// Pages copied with Ctrl+C, as a PDF, for pasting into any window.
static CLIPBOARD: Mutex<Option<(Arc<Vec<u8>>, usize)>> = Mutex::new(None);

pub(super) fn clipboard() -> Option<(Arc<Vec<u8>>, usize)> {
    CLIPBOARD.lock().ok()?.clone()
}

/// Keeps copied pages to paste and marks the system's clipboard, so they are
/// the latest thing copied, ahead of any text or image there. Pages it could
/// not mark are not kept: Paste would go on giving what was copied before.
fn keep_copied(bytes: Vec<u8>, count: usize) -> Result<Arc<Vec<u8>>, String> {
    let keep = |pages| {
        let mut kept = CLIPBOARD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *kept, pages)
    };
    let bytes = Arc::new(bytes);
    // First, so that the mark never stands for the pages copied before.
    let before = keep(Some((bytes.clone(), count)));
    if !prev_store::paths::ISOLATED_FOR_TESTS
        && let Err(error) = crate::paste::mark_pages()
    {
        keep(before);
        return Err(error);
    }
    Ok(bytes)
}

/// Whether pages were copied since Cove started.
pub(super) fn has_copied_pages() -> bool {
    clipboard().is_some()
}

/// How far the pointer moves before a press on a thumbnail becomes a drag.
const DRAG_THRESHOLD: f32 = 8.0;
const REORDER_THRESHOLD: f32 = 18.0;

/// A press on a thumbnail, which may turn into a drag.
#[derive(Debug, Clone)]
pub struct ThumbnailDrag {
    pages: Vec<usize>,
    /// Pointer position in the fixed sidebar viewport where the press began,
    /// once known. Keeping this outside the scrolling list prevents automatic
    /// scrolling under a stationary cursor from looking like a drag.
    start: Option<Point>,
    /// Latest pointer position inside the scrolling thumbnail list, used to
    /// locate the drop gap during a deliberate vertical reorder.
    current: Point,
    started: Option<std::time::Instant>,
    reordering: bool,
    within_sidebar: bool,
    /// A press that would remove pages from the selection waits for a
    /// click to finish, so a drag carries the whole selection.
    select_on_release: Option<(usize, Pick)>,
}

#[derive(Debug, Clone)]
pub struct ExportDialog {
    format: Format,
    dpi: f32,
    quality: u8,
    /// Only the pages selected in the sidebar.
    pub(super) selected_only: bool,
    reduce: bool,
    /// Annotations and form fields drawn into the pages for good.
    flatten: bool,
    encrypt: bool,
    password: String,
    confirm: String,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ExportMessage {
    Format(Format),
    Dpi(f32),
    Quality(u8),
    SelectedOnly(bool),
    Reduce(bool),
    Flatten(bool),
    Encrypt(bool),
    Password(String),
    Confirm(String),
    Cancel,
    Choose,
    Target(Result<Option<PathBuf>, String>),
    Done(Result<String, String>),
}

/// Positions of the gaps and paper centres in the scrolling thumbnail
/// column. The label below each sheet belongs to the gap after it.
pub(super) struct ThumbnailRows {
    map: u64,
    width: f32,
    tops: Vec<f32>,
    centres: Vec<f32>,
}

impl ThumbnailRows {
    fn new(viewer: &PdfViewer, width: f32) -> Self {
        let mut tops = Vec::with_capacity(viewer.page_count() + 1);
        let mut centres = Vec::with_capacity(viewer.page_count());
        let mut top = 0.;
        for size in &viewer.info.page_sizes {
            let height = thumbnail_height(size, width);
            tops.push(top);
            centres.push(top + super::THUMBNAIL_LEAD + height * 0.5);
            top += height + THUMBNAIL_SPACING;
        }
        tops.push(top);
        Self {
            map: viewer.page_map(),
            width,
            tops,
            centres,
        }
    }

    /// A three-point buffer either side of a decision keeps a steady
    /// pointer from flipping the line as the scroller rounds its position.
    fn at(&self, y: f32, previous: Option<usize>) -> usize {
        let gap = self.centres.partition_point(|mid| *mid <= y);
        if let Some(last) = previous
            && last.abs_diff(gap) == 1
            && self
                .centres
                .get(last.min(gap))
                .is_some_and(|c| (*c - y).abs() < 3.)
        {
            return last;
        }
        gap
    }
}

/// A single accepted file/image page-insertion request with its own target gap.
pub(super) struct PendingInsert {
    source: Option<Box<SidebarStamp>>,
    id: u64,
    base_map: u64,
    gap: Option<usize>,
    ready: Option<Result<Vec<Vec<u8>>, String>>,
}

/// An insertion currently running on the PDF worker thread.
pub(super) struct ActiveInsert {
    source: Option<Box<SidebarStamp>>,
    id: u64,
    gap: usize,
    pages_before: usize,
    base_map: u64,
}

impl crate::memory_budget::Cache for PdfWindow {
    fn inventory(&self, pictures: &mut crate::memory_budget::Inventory, active: bool) {
        if let Some(viewer) = self.viewer() {
            viewer.inventory(pictures, active);
        }
        if let Some(split) = self.split_viewer.as_ref() {
            split.inventory(pictures, active);
        }
    }

    fn release(&mut self, victims: &std::collections::HashSet<iced::advanced::image::Id>) {
        if let Some(viewer) = self.viewer_mut() {
            viewer.release(victims);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.release(victims);
        }
    }
}
