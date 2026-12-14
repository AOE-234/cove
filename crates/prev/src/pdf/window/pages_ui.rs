//! Page editing in the window: the Pages menu, selecting and dragging
//! thumbnails, copying pages between windows, inserting files, applying
//! redactions and the export dialog.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::{column, row};
use iced::keyboard::Modifiers;
use iced::widget::{container, space};
use iced::{Center, Element, Fill, Point, Task};
use prev_pdf::annotation::Kind;
use prev_pdf::engine::{ExportOptions, PageDisplay, Reduce};
use prev_pdf::worker::flatten;

use super::drag_ui::PagesDragFile;
#[cfg(not(target_os = "macos"))]
use super::markup_ui::Menu;
use super::{Message, PdfWindow, State, THUMBNAIL_SPACING, thumbnail_height};
use crate::dialog;
use crate::i18n::Describe;
use crate::image::editor::spawn;
use crate::pdf::export::{self, Format};
use crate::pdf::viewer::{PdfMessage, PdfViewer, Pick};
use crate::ui::button::{self, Kind as ButtonKind};
use crate::ui::component::{self, Backdrop};
use crate::ui::dropdown::{self, Entry};
use crate::ui::{self, Icon, Type, style};

/// Pages copied with Ctrl+C, as a PDF, for pasting into any window.
static CLIPBOARD: Mutex<Option<(Arc<Vec<u8>>, usize)>> = Mutex::new(None);

pub(super) fn clipboard() -> Option<(Arc<Vec<u8>>, usize)> {
    CLIPBOARD.lock().ok()?.clone()
}

/// Whether pages were copied in this run of prev.
pub(super) fn has_copied_pages() -> bool {
    clipboard().is_some()
}

/// How far the pointer moves before a press on a thumbnail becomes a drag.
const DRAG_THRESHOLD: f32 = 8.0;
const REORDER_THRESHOLD: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAction {
    RotateLeft,
    RotateRight,
    Delete,
    InsertBlank,
    InsertFile,
    Copy,
    Paste,
    Crop,
    SelectAll,
    Export,
    /// Asks before applying redactions.
    Redact,
}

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
    id: u64,
    base_map: u64,
    gap: Option<usize>,
    ready: Option<Result<Vec<Vec<u8>>, String>>,
}

/// An insertion currently running on the PDF worker thread.
pub(super) struct ActiveInsert {
    id: u64,
    gap: usize,
    pages_before: usize,
    base_map: u64,
}

impl PdfWindow {
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    pub(super) fn viewer_mut(&mut self) -> Option<&mut PdfViewer> {
        match &mut self.state {
            State::Ready(viewer) => Some(viewer),
            _ => None,
        }
    }

    /// Gives back tile memory over the window's share.
    pub fn fit_tile_memory(&mut self) {
        if let Some(viewer) = self.viewer_mut() {
            viewer.fit_tile_memory();
        }
    }

    pub fn viewer(&self) -> Option<&PdfViewer> {
        match &self.state {
            State::Ready(viewer) => Some(viewer),
            _ => None,
        }
    }

    pub fn is_locked(&self) -> bool {
        matches!(self.state, State::Locked { .. })
    }

    /// The size for pages made from images inserted at `gap`: that
    /// of the page before it, else the first, else Letter.
    fn image_page_size_at(&self, gap: Option<usize>) -> prev_pdf::geometry::Size {
        let Some(viewer) = self.viewer() else {
            return prev_pdf::geometry::Size::new(612.0, 792.0);
        };
        let at = gap.unwrap_or_else(|| viewer.insertion_point());
        let sizes = &viewer.info.page_sizes;
        sizes
            .get(at.saturating_sub(1))
            .or(sizes.first())
            .copied()
            .unwrap_or(prev_pdf::geometry::Size::new(612.0, 792.0))
    }

    pub(super) fn page_commands_wait(&self) -> bool {
        self.viewer().is_some_and(PdfViewer::page_change_pending)
    }

    pub(super) fn page_action(&mut self, action: PageAction) -> Task<Message> {
        self.page_action_at(action, None)
    }

    pub(super) fn page_action_at(
        &mut self,
        action: PageAction,
        page: Option<usize>,
    ) -> Task<Message> {
        let changes_pages = matches!(
            action,
            PageAction::Delete
                | PageAction::InsertBlank
                | PageAction::Paste
                | PageAction::Crop
                | PageAction::RotateLeft
                | PageAction::RotateRight
        );
        // Extracting a page also uses the worker's page numbering. Copy and
        // mutations must all wait for the window to receive the new page map.
        if self.page_commands_wait() {
            return Task::none();
        }
        // The page worker will rebuild annotation positions. Settle the
        // draft before sending an action that can replace that page map.
        let commit =
            if changes_pages || matches!(action, PageAction::InsertFile | PageAction::Redact) {
                self.commit_typing()
            } else {
                Task::none()
            };
        if matches!(
            action,
            PageAction::InsertFile | PageAction::Export | PageAction::Redact
        ) {
            self.close_overflow();
        } else if self.overflow.is_none() {
            self.close_page_tools();
            self.menu = None;
        }
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        let task = match action {
            PageAction::RotateLeft => viewer.rotate_pages_at(-1, page),
            PageAction::RotateRight => viewer.rotate_pages_at(1, page),
            PageAction::Delete => viewer.remove_pages(),
            PageAction::InsertBlank => viewer.insert_blank_page(),
            PageAction::Crop => viewer.crop_to_area(),
            PageAction::SelectAll => {
                viewer.select_all_pages();
                self.pages_focus = true;
                self.search_focused = false;
                return commit;
            }
            PageAction::Paste => {
                let Some((bytes, _)) = clipboard() else {
                    self.notice = Some(crate::fl!("pages-no-copied"));
                    return commit;
                };
                let at = viewer.insertion_point();
                viewer.insert_document(at, bytes)
            }
            PageAction::Copy => {
                let pages = viewer.target_pages();
                let receiver = viewer.handle.extract(pages.clone());
                let count = pages.len();
                return Task::perform(receiver, move |result| {
                    Message::PagesCopied(count, flatten(result).map_err(|error| error.describe()))
                });
            }
            PageAction::InsertFile => {
                return Task::batch([
                    commit,
                    Task::perform(dialog::open_files(), Message::InsertChosen),
                ]);
            }
            PageAction::Export => {
                self.export_dialog = Some(ExportDialog {
                    format: Format::Pdf,
                    dpi: 150.0,
                    quality: 92,
                    selected_only: viewer.selected_pages.len() > 1,
                    reduce: false,
                    flatten: false,
                    encrypt: false,
                    password: String::new(),
                    confirm: String::new(),
                    error: None,
                });
                return commit;
            }
            PageAction::Redact => {
                return Task::batch([commit, self.request_redact_confirm()]);
            }
        };
        Task::batch([commit, self.viewer_task(task)])
    }

    /// Runs a viewer task and handles the requests it left.
    pub(super) fn viewer_task(&mut self, task: Task<PdfMessage>) -> Task<Message> {
        let task = task.map(Message::Viewer);
        Task::batch([
            task,
            self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy: 0.0 }),
        ])
    }

    pub(super) fn pages_copied(&mut self, count: usize, result: Result<Vec<u8>, String>) {
        match result {
            Ok(bytes) => {
                if let Ok(mut clipboard) = CLIPBOARD.lock() {
                    *clipboard = Some((Arc::new(bytes), count));
                }
                // Pages are now the latest thing copied, ahead of any text
                // or image on the clipboard.
                if !prev_store::paths::ISOLATED_FOR_TESTS {
                    std::thread::spawn(crate::paste::mark_pages);
                }
                self.notice = Some(crate::fl!("pages-copied", count = count));
            }
            Err(error) => self.notice = Some(crate::fl!("pages-copy-failed", error = error)),
        }
    }

    /// Reads chosen PDFs, and images as pages of their own, to insert after
    /// the current selected pages without stealing a pending drop's marker.
    pub fn insert_files(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        let gap = self.viewer().map(PdfViewer::insertion_point);
        self.insert_files_at(paths, gap)
    }

    /// Reads dropped PDFs and images to insert at a dedicated `gap`.
    pub(super) fn insert_files_at(
        &mut self,
        paths: Vec<PathBuf>,
        gap: Option<usize>,
    ) -> Task<Message> {
        let Some(map) = self.insertion_map() else {
            return Task::none();
        };
        if paths.is_empty() {
            return Task::none();
        }
        let id = self.queue_pending_insert(map, gap);
        let size = self.image_page_size_at(gap);
        Task::perform(
            spawn(move || {
                // Combine all inputs off-thread into ONE validated PDF so multi-file
                // insertion into an open PDF is all-or-nothing atomic (failing cleanly
                // if any selected file is missing, unreadable, or password-protected)
                // and reverts in a single ⌘Z Undo step.
                let combined = crate::pdf::combine::combine_paths(&paths, size)?;
                if !combined.skipped_locked.is_empty() {
                    return Err(format!(
                        "{} is password-protected; unlock or remove it before inserting",
                        combined.skipped_locked.join(", ")
                    ));
                }
                Ok(vec![combined.bytes])
            }),
            move |result| {
                Message::InsertRead(
                    id,
                    result.unwrap_or_else(|_| Err(crate::fl!("pages-reading-stopped"))),
                )
            },
        )
    }

    /// Inserts `images` as pages of their own at a dedicated `gap`.
    pub(super) fn insert_images_at(
        &mut self,
        images: Vec<prev_pdf::engine::Bitmap>,
        gap: Option<usize>,
    ) -> Task<Message> {
        let Some(map) = self.insertion_map() else {
            return Task::none();
        };
        let id = self.queue_pending_insert(map, gap);
        let size = self.image_page_size_at(gap);
        Task::perform(
            spawn(move || {
                images
                    .iter()
                    .map(|image| image_page(image, size))
                    .collect::<Result<Vec<_>, String>>()
            }),
            move |result| {
                Message::InsertRead(
                    id,
                    result.unwrap_or_else(|_| Err(crate::fl!("pages-reading-stopped"))),
                )
            },
        )
    }

    pub(super) fn queue_pending_insert(&mut self, base_map: u64, gap: Option<usize>) -> u64 {
        let id = self.next_insert_id;
        self.next_insert_id = self.next_insert_id.wrapping_add(1).max(1);
        self.insert_at = gap;
        self.pending_inserts.push(PendingInsert {
            id,
            base_map,
            gap,
            ready: None,
        });
        id
    }

    pub(super) fn insertion_map(&mut self) -> Option<u64> {
        if self.page_commands_wait() {
            return None;
        }
        self.viewer().map(PdfViewer::page_map)
    }

    pub fn cancel_pending_insert(&mut self, id: u64) {
        self.pending_inserts.retain(|pending| pending.id != id);
        if self.pending_inserts.is_empty() {
            self.insert_at = None;
        }
    }

    pub(super) fn insert_read(
        &mut self,
        id: u64,
        result: Result<Vec<Vec<u8>>, String>,
    ) -> Task<Message> {
        let Some(pending) = self
            .pending_inserts
            .iter_mut()
            .find(|pending| pending.id == id)
        else {
            return Task::none();
        };
        pending.ready = Some(result);
        self.drain_pending_inserts()
    }

    /// Reconciles queued insertion gaps after a worker page change finishes,
    /// then starts the next ready insertion if any.
    pub(super) fn after_viewer_update(&mut self) -> Task<Message> {
        let Some((pending_change, new_count, new_map)) = self.viewer().map(|viewer| {
            (
                viewer.page_change_pending(),
                viewer.page_count(),
                viewer.page_map(),
            )
        }) else {
            return Task::none();
        };
        if pending_change {
            return Task::none();
        }
        if let Some(active) = self.active_insert.take() {
            let delta = new_count.saturating_sub(active.pages_before);
            for pending in &mut self.pending_inserts {
                if pending.base_map == active.base_map {
                    if let Some(gap) = pending.gap.as_mut()
                        && (*gap > active.gap || (*gap == active.gap && pending.id > active.id))
                    {
                        *gap += delta;
                    }
                    pending.base_map = new_map;
                }
            }
        }
        self.drain_pending_inserts()
    }

    fn drain_pending_inserts(&mut self) -> Task<Message> {
        if self.rename_in_progress()
            || self.active_insert.is_some()
            || self.viewer().is_none_or(PdfViewer::page_change_pending)
        {
            return Task::none();
        }
        let current_map = self.viewer().unwrap().page_map();
        let before_len = self.pending_inserts.len();
        self.pending_inserts
            .retain(|pending| pending.ready.is_none() || pending.base_map == current_map);
        if self.pending_inserts.len() < before_len {
            self.notice = Some(crate::fl!("pages-insert-cancelled"));
        }
        while let Some(pos) = self
            .pending_inserts
            .iter()
            .position(|pending| pending.ready.is_some())
        {
            let pending = self.pending_inserts.remove(pos);
            if self.pending_inserts.is_empty() {
                self.insert_at = None;
            }
            let result = pending.ready.expect("checked ready");
            let documents = match result {
                Ok(documents) => {
                    self.insert_failed = false;
                    documents
                }
                Err(error) => {
                    self.notice = Some(crate::fl!("pages-read-failed", error = error));
                    self.insert_failed = true;
                    continue;
                }
            };
            let commit = self.commit_typing();
            let (pages_before, at, base_map, task) = {
                let viewer = self.viewer_mut().unwrap();
                let pages_before = viewer.page_count();
                let at = pending
                    .gap
                    .map_or_else(|| viewer.insertion_point(), |gap| gap.min(pages_before));
                let base_map = viewer.page_map();
                let task = viewer.insert_documents(at, documents);
                (pages_before, at, base_map, task)
            };
            self.active_insert = Some(ActiveInsert {
                id: pending.id,
                gap: at,
                pages_before,
                base_map,
            });
            return Task::batch([commit, self.viewer_task(task)]);
        }
        Task::none()
    }

    /// Allow a little vertical overshoot while still over the rail. Keep
    /// the toolbar and the middle of the sidebar tabs out of the target.
    pub fn drops_on_pages(&self, x: f32, y: f32) -> bool {
        if self.sidebar != Some(super::Sidebar::Thumbnails)
            || !matches!(self.state, State::Ready(_))
            || self.image_mode
        {
            return false;
        }
        let area = self.effective_thumbnails_bounds();
        const OVERSHOOT: f32 = 12.;
        let over_rail = (area.x..=area.x + area.width).contains(&x);
        let beside_rail = ((area.x - 4.).max(0.)..=area.x + area.width + 4.).contains(&x);
        if (area.y..=area.y + area.height).contains(&y) {
            beside_rail
        } else {
            over_rail && ((area.y - OVERSHOOT).max(0.)..=area.y + area.height + OVERSHOOT).contains(&y)
        }
    }

    pub fn sidebar_drop_gap(&self) -> Option<usize> {
        self.dragging_gap()
            .filter(|_| self.sidebar == Some(super::Sidebar::Thumbnails))
    }

    pub(super) fn index_drag_rows(&mut self) {
        if self.drag_rows().is_none() {
            self.thumb_rows = self
                .viewer()
                .map(|v| ThumbnailRows::new(v, self.thumbnail_width()));
        }
    }

    fn drag_rows(&self) -> Option<&ThumbnailRows> {
        let viewer = self.viewer()?;
        self.thumb_rows.as_ref().filter(|r| {
            r.map == viewer.page_map()
                && r.width == self.thumbnail_width()
                && r.centres.len() == viewer.page_count()
        })
    }

    pub(super) fn gap_top(&self, gap: usize) -> f32 {
        if let Some(y) = self.drag_rows().and_then(|rows| rows.tops.get(gap)) {
            return *y;
        }
        let width = self.thumbnail_width();
        self.viewer().map_or(0., |viewer| {
            viewer
                .info
                .page_sizes
                .iter()
                .take(gap)
                .map(|size| thumbnail_height(size, width) + THUMBNAIL_SPACING)
                .sum()
        })
    }

    // Thumbnails.

    pub(super) fn thumbnail_pressed(&mut self, page: usize) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        let modifiers = self.modifiers;
        self.pages_focus = true;
        self.search_focused = false;
        let Some(viewer) = self.viewer_mut() else {
            return Task::none();
        };
        let already_selected = viewer.selected_pages.contains(&page);
        let mut select_on_release = None;
        if modifiers.command() {
            if already_selected {
                select_on_release = Some((page, Pick::Toggle));
            } else {
                viewer.pick_page(page, Pick::Toggle);
            }
        } else if modifiers.shift() {
            viewer.pick_page(page, Pick::Extend);
        } else if already_selected {
            select_on_release = Some((page, Pick::Only));
        } else {
            viewer.pick_page(page, Pick::Only);
        }
        let pages = viewer.target_pages();
        self.thumbnail_drag = Some(ThumbnailDrag {
            pages: if pages.contains(&page) {
                pages
            } else {
                vec![page]
            },
            start: self.thumbnail_viewport_pointer,
            current: self.thumbnail_pointer.unwrap_or_default(),
            started: None,
            reordering: false,
            within_sidebar: true,
            select_on_release,
        });
        if modifiers.shift() || modifiers.command() {
            return Task::none();
        }
        self.viewer_update(PdfMessage::GoTo { page, point: None })
    }

    pub(super) fn thumbnails_moved(&mut self, point: Point) {
        self.thumbnail_pointer = Some(point);
        if let Some(drag) = self.thumbnail_drag.as_mut() {
            drag.current = point;
        }
    }

    pub(super) fn thumbnails_viewport_moved(&mut self, point: Point) -> Task<Message> {
        self.thumbnail_viewport_pointer = Some(point);
        let Some(drag) = self.thumbnail_drag.as_mut() else {
            return Task::none();
        };
        let start = *drag.start.get_or_insert(point);
        // A sideways drag may be taking pages out without reordering them.
        let dx = (point.x - start.x).abs();
        let dy = (point.y - start.y).abs();
        drag.reordering |= dy >= REORDER_THRESHOLD && dy > dx * 1.25;
        if drag.started.is_none() && point.distance(start) > DRAG_THRESHOLD {
            drag.started = Some(std::time::Instant::now());
            // Leaving the window takes the pages to other windows and apps.
            crate::drag::watch_pointer(true);
        }
        let area = self.effective_thumbnails_bounds();
        self.thumbnail_drag_moved_in_window(Point::new(area.x + point.x, area.y + point.y))
    }

    // The window keeps reporting positions after the pointer crosses an
    // end of the scrollable. Both event paths may see the same move.
    pub fn thumbnail_drag_moved_in_window(&mut self, point: Point) -> Task<Message> {
        if !self.reordering_thumbnails() {
            return Task::none();
        }
        let area = self.effective_thumbnails_bounds();
        let inside = self.drops_on_pages(point.x, point.y)
            && (area.x..=area.x + area.width).contains(&point.x);
        if !inside {
            self.leave_thumbnail_rail();
            return Task::none();
        }
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.within_sidebar = true;
        }
        self.index_drag_rows();
        self.update_reorder_position(point.y);
        self.track_thumbnail_edge(point.y)
    }

    pub(super) fn leave_thumbnail_rail(&mut self) {
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.within_sidebar = false;
            self.clear_thumbnail_hover();
        }
    }

    pub(super) fn update_reorder_position(&mut self, y: f32) {
        let area = self.effective_thumbnails_bounds();
        if let Some(drag) = &mut self.thumbnail_drag {
            drag.current.y = (y - area.y).clamp(0., area.height) + self.thumbnails_view.0;
        }
    }

    /// The pointer left the window while dragging thumbnails: the drag
    /// goes on as one other windows and apps can take, carrying the pages
    /// as a PDF.
    pub fn drag_pages_out(&mut self) -> Task<Message> {
        crate::drag::watch_pointer(false);
        let Some(drag) = self
            .thumbnail_drag
            .take()
            .filter(|drag| drag.started.is_some())
        else {
            return Task::none();
        };
        self.clear_thumbnail_hover();
        if self.page_commands_wait() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let pages = drag.pages;
        let Some(viewer) = self.viewer() else {
            return commit;
        };
        let name = self.page_drag_name(viewer, &pages);
        let (send_file, file) = iced::futures::channel::oneshot::channel();
        // The worker takes the edits above first and validates the exported
        // PDF before calling the writer.
        let receiver = viewer.handle.export(
            ExportOptions {
                pages: Some(pages.clone()),
                ..Default::default()
            },
            Box::new(move |bytes| {
                let path =
                    crate::drag::temp_file(&name, bytes).map_err(|error| error.to_string())?;
                let _ = send_file.send(PagesDragFile {
                    path,
                    bytes: bytes.to_vec(),
                });
                Ok(())
            }),
        );
        let prepare = Task::perform(
            async move {
                flatten(receiver.await).map_err(|error| error.describe())?;
                file.await.map_err(|_| crate::fl!("pages-export-stopped"))
            },
            move |result| Message::PagesDragReady(pages, result),
        );
        Task::batch([commit, prepare])
    }

    pub(super) fn thumbnails_released(&mut self) -> Task<Message> {
        crate::drag::watch_pointer(false);
        let Some(drag) = self.thumbnail_drag.take() else {
            return Task::none();
        };
        let gap = self.reorder_gap(&drag);
        self.clear_thumbnail_hover();
        if self.page_commands_wait() {
            return Task::none();
        }
        match gap {
            Some(gap) => {
                let commit = self.commit_typing();
                let Some(viewer) = self.viewer_mut() else {
                    return commit;
                };
                let task = viewer.move_pages(&drag.pages, gap);
                Task::batch([commit, self.viewer_task(task)])
            }
            None => {
                let Some(viewer) = self.viewer_mut() else {
                    return Task::none();
                };
                if drag.started.is_none()
                    && let Some((page, pick)) = drag.select_on_release
                {
                    viewer.pick_page(page, pick);
                }
                // A simple click can now bring a partly visible page fully
                // into view. Never move the list beneath a held button.
                if drag.started.is_none() && !self.modifiers.command() && !self.modifiers.shift() {
                    return self.follow_thumbnail();
                }
                Task::none()
            }
        }
    }

    /// The gap between thumbnails nearest to height `y` in the list: the
    /// page a drop there goes in front of.
    pub(super) fn drop_gap(&self, y: f32) -> Option<usize> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        if let Some(rows) = self.drag_rows() {
            return Some(rows.at(y, self.drop_hover));
        }
        let width = self.thumbnail_width();
        let mut top = 0.0;
        for (page, size) in viewer.info.page_sizes.iter().enumerate() {
            let height = thumbnail_height(size, width) + THUMBNAIL_SPACING;
            if y < top + super::THUMBNAIL_LEAD + (height - THUMBNAIL_SPACING) / 2.0 {
                return Some(page);
            }
            top += height;
        }
        Some(viewer.page_count())
    }

    /// The gap a drag would drop into now, for drawing the marker.
    pub(super) fn dragging_gap(&self) -> Option<usize> {
        match self
            .thumbnail_drag
            .as_ref()
            .filter(|drag| drag.started.is_some())
        {
            Some(drag) => self.reorder_gap(drag),
            // Something dragged in from another window or app.
            None => self.drop_hover,
        }
    }

    fn reorder_gap(&self, drag: &ThumbnailDrag) -> Option<usize> {
        if !drag.reordering || !drag.within_sidebar {
            return None;
        }
        self.drop_gap(drag.current.y)
            .filter(|&gap| !is_noop_move(&drag.pages, gap))
    }

    pub(super) fn reordering_thumbnails(&self) -> bool {
        self.thumbnail_drag
            .as_ref()
            .is_some_and(|drag| drag.reordering)
    }

    pub fn cancel_thumbnail_drag(&mut self) -> bool {
        if self.thumbnail_drag.take().is_none() {
            return false;
        }
        self.clear_thumbnail_hover();
        crate::drag::watch_pointer(false);
        true
    }

    pub(super) fn thumbnail_ghost<'a>(&self) -> Option<Element<'a, Message>> {
        self.thumbnail_drag.as_ref().and_then(|drag| {
            let started = drag.started?;
            let page = *drag.pages.first()?;
            let viewer = self.viewer()?;
            let size = viewer.info.page_sizes.get(page)?;
            Some(
                super::thumbnail_ghost::ThumbnailGhost {
                    started,
                    count: drag.pages.len(),
                    ratio: size.width / size.height.max(1.),
                    preview: viewer.previews.get(&page).cloned(),
                    label: viewer.page_label(page),
                }
                .layer(),
            )
        })
    }

    pub(super) fn is_dragged(&self, page: usize) -> bool {
        self.thumbnail_drag
            .as_ref()
            .is_some_and(|drag| drag.started.is_some() && drag.pages.contains(&page))
    }

    // The Pages menu.

    #[cfg(not(target_os = "macos"))]
    pub(super) fn pages_menu<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let items = self.page_entries(viewer);
        let menu = dropdown::icon_menu(Icon::Stacks, items);
        menu.size(button::Size::Small)
            .tip(crate::fl!("pages-menu"))
            .open(self.menu == Some(Menu::Pages), |open| {
                Message::Menu(open.then_some(Menu::Pages))
            })
            .into()
    }

    /// The Pages menu's commands, shared by the toolbar's drop-down and the
    /// reading bar's Page tools row so both send the same page actions.
    pub(super) fn page_entries(&self, viewer: &PdfViewer) -> Vec<dropdown::Entry<Message>> {
        let count = viewer.target_pages().len();
        let item = |glyph: Icon, label: String, action: PageAction| {
            Entry::item(label, Message::PageAction(action)).icon(glyph)
        };
        let mut items = vec![
            #[cfg(target_os = "macos")]
            item(
                Icon::RotateLeft,
                crate::fl!("menu-rotate-left"),
                PageAction::RotateLeft,
            ),
            #[cfg(target_os = "macos")]
            item(
                Icon::RotateRight,
                crate::fl!("menu-rotate-right"),
                PageAction::RotateRight,
            ),
            item(
                Icon::NoteAdd,
                crate::fl!("pages-insert-blank"),
                PageAction::InsertBlank,
            ),
            item(
                Icon::FileOpen,
                crate::fl!("pages-insert-file"),
                PageAction::InsertFile,
            ),
            item(
                Icon::ContentCopy,
                crate::fl!("pages-copy", count = count),
                PageAction::Copy,
            ),
        ];
        if let Some((_, pages)) = clipboard() {
            items.push(item(
                Icon::ContentPaste,
                crate::fl!("pages-paste", count = pages),
                PageAction::Paste,
            ));
        }
        #[cfg(target_os = "macos")]
        if !has_copied_pages() {
            items.push(item(
                Icon::ContentPaste,
                "Paste Pages".into(),
                PageAction::Paste,
            ));
        }
        items.push(item(
            Icon::SelectAll,
            crate::fl!("pages-select-all"),
            PageAction::SelectAll,
        ));
        items.push(item(
            Icon::Delete,
            crate::fl!("pdf-context-delete-pages", count = count),
            PageAction::Delete,
        ));
        if cfg!(target_os = "macos") || viewer.edit.area.is_some() {
            items.push(item(Icon::Crop, crate::fl!("pages-crop"), PageAction::Crop));
        }
        #[cfg(target_os = "macos")]
        items.push(
            Entry::item(
                "Recognize Text",
                Message::ReadingShortcut(crate::shortcuts::Action::RecognizeText),
            )
            .icon(Icon::TextFields),
        );
        if cfg!(target_os = "macos") || self.redaction_count() > 0 {
            items.push(item(
                Icon::RemoveSelection,
                crate::fl!("pages-apply-redactions"),
                PageAction::Redact,
            ));
        }
        items
    }

    /// Redaction marks waiting to be applied, from the notes list, which
    /// holds every page's annotations.
    pub(super) fn redaction_count(&self) -> usize {
        self.notes
            .iter()
            .flat_map(|(_, annotations)| annotations)
            .filter(|annotation| annotation.kind == Kind::Redact)
            .count()
    }

    /// Deletes stored versions for the current path and every earlier path
    /// whose version history failed to relocate on rename. Retains any path
    /// whose cleanup still fails and returns an honest warning if any failed.
    pub(super) fn forget_versions(&mut self) -> Option<String> {
        let Some(store) = prev_store::versions::VersionStore::default_location() else {
            if !self.unrelocated_version_paths.is_empty() {
                return Some(crate::fl!(
                    "pages-forget-versions-failed",
                    error = "version storage is unavailable"
                ));
            }
            return None;
        };
        let path = self.path.clone();
        let mut first_error = self.load_version_cleanup(&store, &path).err();
        let earlier = &self.unrelocated_version_paths;
        for location in std::iter::once(&path).chain(earlier.iter().filter(|old| **old != path)) {
            if let Err(error) = store.forget_after_rename(location, earlier) {
                first_error.get_or_insert(error);
            }
        }
        if first_error.is_none() {
            first_error = store.set_pending_cleanup(&path, &[]).err();
            if first_error.is_none() {
                self.unrelocated_version_paths.clear();
            }
        }
        first_error
            .map(|error| crate::fl!("pages-forget-versions-failed", error = error.to_string()))
    }

    pub(super) fn clear_redact_confirm(&mut self) {
        self.redact_confirm = None;
        self.redact_confirm_pending = None;
        self.redact_confirm_ticket = self.redact_confirm_ticket.wrapping_add(1);
    }

    pub fn cancel_redact_confirm(&mut self) -> bool {
        if self.redact_confirm.is_some() || self.redact_confirm_pending.is_some() {
            self.clear_redact_confirm();
            true
        } else {
            false
        }
    }

    pub(super) fn apply_confirmed_redactions(&mut self, ticket: u64) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        let Some((confirmed_ticket, count, confirmed_edits)) = self.redact_confirm else {
            // The confirmation was already cleared (e.g., by an invalidating
            // edit, Cancel or Escape); ignore any stale queued Apply click.
            return Task::none();
        };
        if confirmed_ticket != ticket || count == 0 {
            return Task::none();
        }
        self.clear_redact_confirm();
        if self.viewer().is_some_and(|viewer| {
            viewer.edits_sent() != confirmed_edits || viewer.has_edits_in_flight()
        }) {
            return self.request_redact_confirm();
        }
        self.apply_redactions()
    }

    pub(super) fn apply_redactions(&mut self) -> Task<Message> {
        if self.page_commands_wait() {
            return Task::none();
        }
        self.clear_redact_confirm();
        // The original must not survive as a version either.
        self.original_kept = true;
        self.redaction_version_warning = self.forget_versions();
        if let Some(warning) = &self.redaction_version_warning {
            self.notice = Some(warning.clone());
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer_mut() else {
            return commit;
        };
        let task = viewer.apply_redactions();
        Task::batch([commit, self.viewer_task(task)])
    }

    pub(super) fn request_redact_confirm(&mut self) -> Task<Message> {
        // The ⋯ menu that offered it closes behind the question (wish 183).
        self.close_overflow();
        if self.page_commands_wait() || self.rename_in_progress() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let (edits, cached_current, snapshot) = {
            let Some(viewer) = self.viewer() else {
                return commit;
            };
            let edits = viewer.edits_sent();
            let cached_current =
                !viewer.has_edits_in_flight() && self.notes_current_at == Some(edits);
            let snapshot = (!cached_current).then(|| viewer.handle.all_annotations());
            (edits, cached_current, snapshot)
        };
        self.clear_redact_confirm();
        let ticket = self.redact_confirm_ticket;
        if cached_current {
            let count = self.redaction_count();
            if count > 0 {
                self.redact_confirm = Some((ticket, count, edits));
            } else {
                self.notice = Some(crate::fl!("pages-no-redactions"));
            }
            return commit;
        }
        self.redact_confirm_pending = Some(ticket);
        let generation = self.viewer_generation;
        let snapshot = snapshot.expect("snapshot requested when annotations are not current");
        Task::batch([
            commit,
            Task::perform(snapshot, move |result| {
                Message::RedactCountLoaded(
                    ticket,
                    generation,
                    edits,
                    flatten(result).map_err(|error| error.describe()),
                )
            }),
        ])
    }

    pub(super) fn redact_count_loaded(
        &mut self,
        ticket: u64,
        generation: u64,
        edits: u64,
        result: Result<prev_pdf::worker::DocumentAnnotations, String>,
    ) -> Task<Message> {
        if self.redact_confirm_pending != Some(ticket)
            || ticket != self.redact_confirm_ticket
            || generation != self.viewer_generation
            || self.rename_in_progress()
            || self.page_commands_wait()
        {
            return Task::none();
        }
        self.redact_confirm_pending = None;
        match result {
            Ok(notes) => {
                if !self
                    .viewer()
                    .is_some_and(|viewer| viewer.edits_sent() == edits)
                {
                    return Task::none();
                }
                self.notes_current_at = Some(edits);
                self.expanded_notes.retain(|(page, id)| {
                    notes.iter().any(|(index, annotations)| {
                        index == page && annotations.iter().any(|note| &note.id == id)
                    })
                });
                self.notes = notes;
                let count = self.redaction_count();
                if count > 0 {
                    self.redact_confirm = Some((ticket, count, edits));
                } else {
                    self.redact_confirm = None;
                    self.notice = Some(crate::fl!("pages-no-redactions"));
                }
            }
            Err(error) => {
                self.notice = Some(error);
            }
        }
        Task::none()
    }

    pub(super) fn redact_dialog<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        let Some((ticket, count, _)) = self.redact_confirm else {
            return base;
        };
        component::dialog(
            base,
            Some(Icon::RemoveSelection),
            crate::fl!("pages-redact-title"),
            crate::fl!("pages-redact-body", count = count),
            vec![
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .on_press(Message::ConfirmRedactions(false))
                    .into(),
                ui::button(ButtonKind::Filled, crate::fl!("pages-redact-apply"))
                    .on_press(Message::ApplyConfirmedRedactions(ticket))
                    .into(),
            ],
        )
    }

    // Export.

    pub(super) fn export_update(&mut self, message: ExportMessage) -> Task<Message> {
        let Some(export) = self.export_dialog.as_mut() else {
            if let ExportMessage::Done(result) = message {
                self.notice = Some(match result {
                    Ok(done) => done,
                    Err(error) => crate::fl!("pages-export-failed", error = error),
                });
            }
            return Task::none();
        };
        match message {
            ExportMessage::Format(format) => export.format = format,
            ExportMessage::Dpi(dpi) => export.dpi = dpi,
            ExportMessage::Quality(quality) => export.quality = quality,
            ExportMessage::SelectedOnly(selected) => export.selected_only = selected,
            ExportMessage::Reduce(reduce) => export.reduce = reduce,
            ExportMessage::Flatten(flatten) => export.flatten = flatten,
            ExportMessage::Encrypt(encrypt) => export.encrypt = encrypt,
            ExportMessage::Password(password) => export.password = password,
            ExportMessage::Confirm(confirm) => export.confirm = confirm,
            ExportMessage::Cancel => self.export_dialog = None,
            ExportMessage::Choose => {
                if export.format == Format::Pdf && export.encrypt {
                    if export.password.is_empty() {
                        export.error = Some(crate::fl!("pages-export-no-password"));
                        return Task::none();
                    }
                    if export.password != export.confirm {
                        export.error = Some(crate::fl!("pages-export-password-mismatch"));
                        return Task::none();
                    }
                }
                export.error = None;
                let stem = self
                    .path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| crate::fl!("pages-export-untitled"));
                let stem = if export.format == Format::Pdf && !export.selected_only {
                    // Without the direction marks right to left languages
                    // place around values, which would end up in the name.
                    crate::fl!("pages-export-file-name", name = stem)
                        .replace(['\u{2068}', '\u{2069}'], "")
                } else {
                    stem
                };
                let name = format!("{stem}.{}", export.format.extension());
                return Task::perform(
                    dialog::save_file(crate::fl!("pages-export-title"), name),
                    |result| Message::Export(ExportMessage::Target(result)),
                );
            }
            ExportMessage::Target(Ok(Some(target))) => return self.run_export(target),
            ExportMessage::Target(Ok(None)) => {}
            ExportMessage::Target(Err(error)) => {
                export.error = Some(crate::fl!("pdf-file-dialog-failed", error = error));
            }
            ExportMessage::Done(result) => {
                self.notice = Some(match result {
                    Ok(done) => done,
                    Err(error) => crate::fl!("pages-export-failed", error = error),
                });
            }
        }
        Task::none()
    }

    fn run_export(&mut self, target: PathBuf) -> Task<Message> {
        let Some(export) = self.export_dialog.take() else {
            return Task::none();
        };
        if target == self.path {
            self.notice = Some(crate::fl!("pages-export-same-file"));
            return Task::none();
        }
        if self.pending_note_colors > 0 {
            self.pending_exports_after_note_colors
                .push((export, target));
            return self.save_everything();
        }
        self.run_export_with(export, target)
    }

    pub(super) fn run_export_with(
        &mut self,
        export: ExportDialog,
        target: PathBuf,
    ) -> Task<Message> {
        if target == self.path {
            self.notice = Some(crate::fl!("pages-export-same-file"));
            return Task::none();
        }
        // Edits the file lacks go in first: the document thread takes the
        // save before the export, so the file and the copy both hold them.
        // Text being typed goes into the document even when the file is
        // not written, so the copy holds it.
        let save = self.save_everything();
        let original = self.path.clone();
        let State::Ready(viewer) = &self.state else {
            return save;
        };
        let pages = if export.selected_only {
            viewer.target_pages()
        } else {
            (0..viewer.page_count()).collect()
        };
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.notice = Some(crate::fl!("pages-export-exporting", name = name.as_str()));
        if export.format == Format::Pdf {
            if !export.selected_only {
                self.exported_unwritten = true;
            }
            let options = ExportOptions {
                password: export.encrypt.then(|| export.password.clone()),
                reduce: export.reduce.then_some(Reduce::DEFAULT),
                pages: export.selected_only.then_some(pages),
                flatten: export.flatten,
            };
            let destination = target.clone();
            let export_guard = self.start_export();
            let receiver = viewer.handle.export(
                options,
                Box::new(move |bytes| {
                    // The open file by another name (a link, or another
                    // name for its folder) is still the open file.
                    if crate::saving::same_file(&destination, &original) {
                        return Err(crate::fl!("pages-export-same-file"));
                    }
                    prev_store::atomic::write_checked(&destination, bytes)
                        .map_err(|error| error.to_string())
                }),
            );
            let exported = Task::perform(
                async move {
                    let result = receiver.await;
                    drop(export_guard);
                    result
                },
                move |result| {
                    Message::Export(ExportMessage::Done(
                        flatten(result)
                            .map(|()| crate::fl!("pages-export-done", name = name.as_str()))
                            .map_err(|error| error.describe()),
                    ))
                },
            );
            return Task::batch([save, exported]);
        }
        let displays: Vec<_> = pages
            .iter()
            .map(|page| viewer.handle.display(*page))
            .collect();
        let (format, dpi, quality) = (export.format, export.dpi, export.quality);
        let export_guard = self.start_export();
        let exported = Task::perform(
            async move {
                let mut rendered: Vec<Arc<dyn PageDisplay>> = Vec::new();
                for display in displays {
                    rendered.push(flatten(display.await).map_err(|error| error.describe())?);
                }
                let result =
                    spawn(move || export::write_images(&target, &rendered, format, dpi, quality))
                        .await
                        .unwrap_or_else(|_| Err(crate::fl!("pages-export-stopped")));
                drop(export_guard);
                result
            },
            move |result| {
                Message::Export(ExportMessage::Done(result.map(
                    |written| match written.len() {
                        1 => crate::fl!("pages-export-done", name = name.as_str()),
                        count => crate::fl!("pages-export-done-images", count = count),
                    },
                )))
            },
        );
        Task::batch([save, exported])
    }

    pub(super) fn export_dialog_view<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(export) = &self.export_dialog else {
            return base;
        };
        let State::Ready(viewer) = &self.state else {
            return base;
        };
        let selected = viewer.target_pages().len();
        let pages_label = crate::fl!("pages-export-selected-only", count = selected);
        let overlay = iced::widget::responsive(move |bounds| {
            let send = |message: ExportMessage| Message::Export(message);
            let compact = bounds.height < 480.0 || bounds.width < 520.0;
            // On macOS, keep the card cleanly below the entire 54 pt reading
            // bar and traffic lights so the bar is never sliced in half
            // (wish #210).
            let top_inset: f32 = if cfg!(target_os = "macos") {
                if compact { 54.0 + 8.0 } else { 54.0 + 16.0 }
            } else if compact {
                10.0
            } else {
                24.0
            };
            let bottom_inset: f32 = if compact { 10.0 } else { 24.0 };
            let side_inset: f32 = if compact { 12.0 } else { 24.0 };
            let pad_v: f32 = if compact { 12.0 } else { 24.0 };
            let pad_h: f32 = if compact { 14.0 } else { 24.0 };
            let gap: f32 = if compact { 8.0 } else { 12.0 };
            let inner_gap: f32 = if compact { 6.0 } else { 12.0 };
            let title_style = if compact {
                Type::TitleMedium
            } else {
                Type::HeadlineSmall
            };
            let action_btn_size = if compact {
                button::Size::ExtraSmall
            } else {
                button::Size::Small
            };
            let body_width = (bounds.width - 2.0 * side_inset - 2.0 * pad_h).clamp(240.0, 440.0);
            let available_card_h = (bounds.height - top_inset - bottom_inset).max(160.0);
            // Reserve room for card vertical padding, title, both gaps, and
            // the full-height Cancel / Export… action row so the buttons can
            // never be squeezed when the window is short or options expand.
            let title_h = if compact { 24.0 } else { 34.0 };
            let action_h = action_btn_size.height();
            let max_options_h =
                (available_card_h - (pad_v * 2.0 + gap * 2.0 + title_h + action_h)).max(60.0);

            let formats = component::connected(
                Format::ALL
                    .iter()
                    .map(|format| {
                        ui::button(ButtonKind::Tonal, format.label())
                            .size(button::Size::ExtraSmall)
                            .selected(export.format == *format)
                            .on_press(send(ExportMessage::Format(*format)))
                    })
                    .collect(),
            );
            let check = |label: String, checked: bool, message: fn(bool) -> ExportMessage| {
                iced::widget::checkbox(checked)
                    .label(label)
                    .on_toggle(move |value| send(message(value)))
                    .style(style::checkbox)
            };

            let mut options = column![
                component::section(crate::fl!("pages-export-format")),
                formats,
            ]
            .spacing(inner_gap)
            .width(Fill);
            if export.format == Format::Pdf {
                options = options.push(check(
                    crate::fl!("pages-export-reduce"),
                    export.reduce,
                    ExportMessage::Reduce,
                ));
                options = options.push(check(
                    crate::fl!("pages-export-flatten"),
                    export.flatten,
                    ExportMessage::Flatten,
                ));
                if export.flatten {
                    options = options.push(ui::aligned(
                        ui::styled(crate::fl!("pages-export-flatten-detail"), Type::BodySmall)
                            .style(style::on_surface_variant),
                    ));
                }
                options = options.push(check(
                    crate::fl!("pages-export-encrypt"),
                    export.encrypt,
                    ExportMessage::Encrypt,
                ));
                if export.encrypt {
                    options = options.push(component::text_field(
                        crate::i18n::lasting(crate::fl!("pages-export-password")),
                        &export.password,
                        Backdrop::ContainerHigh,
                        |input| {
                            input
                                .secure(true)
                                .on_input(|value| Message::Export(ExportMessage::Password(value)))
                        },
                    ));
                    options = options.push(component::text_field(
                        crate::i18n::lasting(crate::fl!("pages-export-verify-password")),
                        &export.confirm,
                        Backdrop::ContainerHigh,
                        |input| {
                            input
                                .secure(true)
                                .on_input(|value| Message::Export(ExportMessage::Confirm(value)))
                                .on_submit(send(ExportMessage::Choose))
                        },
                    ));
                }
            } else {
                options = options.push(component::section(crate::fl!("pages-export-resolution")));
                options = options.push(component::connected(
                    export::RESOLUTIONS
                        .iter()
                        .map(|dpi| {
                            ui::button(
                                ButtonKind::Tonal,
                                crate::fl!("pages-export-dpi", dpi = (dpi.round() as i64)),
                            )
                            .size(button::Size::ExtraSmall)
                            .selected(export.dpi == *dpi)
                            .on_press(send(ExportMessage::Dpi(*dpi)))
                        })
                        .collect(),
                ));
                if export.format == Format::Jpeg {
                    options = options.push(component::section(crate::fl!("pages-export-quality")));
                    options = options.push(component::connected(
                        export::qualities()
                            .into_iter()
                            .map(|(label, quality)| {
                                ui::button(ButtonKind::Tonal, label)
                                    .size(button::Size::ExtraSmall)
                                    .selected(export.quality == quality)
                                    .on_press(send(ExportMessage::Quality(quality)))
                            })
                            .collect(),
                    ));
                }
                let note = if export.format.is_multipage() {
                    crate::fl!("pages-export-one-file")
                } else {
                    crate::fl!("pages-export-file-per-page")
                };
                options = options.push(ui::aligned(
                    ui::styled(note, Type::BodySmall).style(style::on_surface_variant),
                ));
            }
            options = options.push(
                iced::widget::checkbox(export.selected_only)
                    .label(pages_label.clone())
                    .on_toggle(move |value| send(ExportMessage::SelectedOnly(value)))
                    .style(style::checkbox),
            );
            if let Some(error) = &export.error {
                options = options.push(ui::aligned(
                    ui::styled(error.as_str(), Type::BodyMedium).style(style::error_text),
                ));
            }

            let actions = row![
                space::horizontal(),
                ui::button(ButtonKind::Text, crate::fl!("common-cancel"))
                    .size(action_btn_size)
                    .on_press(send(ExportMessage::Cancel)),
                ui::button(ButtonKind::Filled, crate::fl!("pages-export-choose"))
                    .size(action_btn_size)
                    .on_press(send(ExportMessage::Choose)),
            ]
            .spacing(8)
            .align_y(Center);

            let options_box = container(
                component::scroll(options)
                    .width(Fill)
                    .height(iced::Length::Shrink),
            )
            .max_height(max_options_h)
            .width(Fill);

            let body = column![
                ui::styled(crate::fl!("pages-export-title"), title_style),
                options_box,
                actions,
            ]
            .spacing(gap)
            .width(body_width);

            let card = container(body).padding([pad_v, pad_h]).style(style::dialog);
            container(ui::enter::grow(card))
                .center(Fill)
                .padding(iced::Padding {
                    top: top_inset,
                    right: side_inset,
                    bottom: bottom_inset,
                    left: side_inset,
                })
                .style(style::scrim)
                .into()
        });
        iced::widget::stack![base, iced::widget::opaque(overlay)].into()
    }
}

/// Pages are in increasing order. A contiguous run stays put when dropped
/// at either end of the run or in any gap within it.
fn is_noop_move(pages: &[usize], gap: usize) -> bool {
    let Some((&first, &last)) = pages.first().zip(pages.last()) else {
        return true;
    };
    pages.len() - 1 == last - first && (first..=last + 1).contains(&gap)
}

/// Float a single line over the list. No row moves or rebuilds when it changes.
pub(super) fn drop_indicator_overlay<'a>(
    target_y: Option<f32>,
    width: f32,
) -> Element<'a, Message> {
    struct Overlay {
        target_y: Option<f32>,
        width: f32,
    }

    impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for Overlay {
        fn size(&self) -> iced::Size<iced::Length> {
            iced::Size::new(iced::Length::Fill, iced::Length::Fill)
        }

        fn layout(
            &mut self,
            _: &mut iced::advanced::widget::Tree,
            _: &iced::Renderer,
            limits: &iced::advanced::layout::Limits,
        ) -> iced::advanced::layout::Node {
            iced::advanced::layout::Node::new(limits.max())
        }

        fn draw(
            &self,
            _: &iced::advanced::widget::Tree,
            renderer: &mut iced::Renderer,
            theme: &iced::Theme,
            _: &iced::advanced::renderer::Style,
            layout: iced::advanced::Layout<'_>,
            _: iced::mouse::Cursor,
            viewport: &iced::Rectangle,
        ) {
            use iced::advanced::Renderer as _;
            let Some(y_offset) = self.target_y else {
                return;
            };
            let bounds = layout.bounds();
            let Some(clip) = bounds.intersection(viewport) else {
                return;
            };
            if clip.height < 10. || clip.width < 20. {
                return;
            }
            // A partially visible sheet can have its chosen gap just
            // outside the viewport. Leave its line pinned at that edge.
            let y = (bounds.y + y_offset + 1.5).clamp(clip.y + 5., clip.y + clip.height - 5.);
            let width = (self.width + 10.).min(clip.width - 16.);
            let left = bounds.center_x() - width * 0.5;
            let line = iced::Rectangle::new(Point::new(left, y - 1.5), iced::Size::new(width, 3.));
            let accent = ui::reading::accent(theme);
            renderer.with_layer(clip, |renderer| {
                renderer.fill_quad(
                    iced::advanced::renderer::Quad {
                        bounds: line,
                        border: iced::border::rounded(1.5),
                        shadow: iced::Shadow {
                            color: accent.scale_alpha(0.42),
                            offset: iced::Vector::ZERO,
                            blur_radius: 6.,
                        },
                        ..Default::default()
                    },
                    accent,
                );
                for x in [left, left + width] {
                    renderer.fill_quad(
                        iced::advanced::renderer::Quad {
                            bounds: iced::Rectangle::new(
                                Point::new(x - 3.5, y - 3.5),
                                iced::Size::new(7., 7.),
                            ),
                            border: iced::border::rounded(3.5),
                            ..Default::default()
                        },
                        accent,
                    );
                }
            });
        }

        fn mouse_interaction(
            &self,
            _: &iced::advanced::widget::Tree,
            _: iced::advanced::Layout<'_>,
            _: iced::mouse::Cursor,
            _: &iced::Rectangle,
            _: &iced::Renderer,
        ) -> iced::mouse::Interaction {
            iced::mouse::Interaction::None
        }
    }

    Element::new(Overlay { target_y, width })
}

/// A one-page PDF of `image` fitted on a page of `size`.
fn image_page(
    image: &prev_pdf::engine::Bitmap,
    size: prev_pdf::geometry::Size,
) -> Result<Vec<u8>, String> {
    prev_pdf::image_page_document(image, size).map_err(|error| error.describe())
}
