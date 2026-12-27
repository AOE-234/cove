//! Drag and drop in an image window: dropped images join the window,
//! dropped pictures and text go on the markup, and images in the sidebar
//! drag out to other windows and apps as their files.

use std::path::PathBuf;

use iced::{Point, Task};

use super::{ImageWindow, Item, ItemState, Message, Source};
use crate::drag::{self, Action, Dropped};
use crate::filetype::{self, FileKind};
use crate::pdf::window::{self as pdf_window, SidebarStamp};

/// How far the pointer moves on a sidebar image before it drags.
const DRAG_THRESHOLD: f32 = 6.0;

/// A press on an image in the sidebar, which may become a drag.
#[derive(Debug, Clone, Copy)]
pub struct SidebarPress {
    index: usize,
    start: Option<Point>,
}

/// What to do once the markup opens.
#[derive(Debug, Clone)]
pub enum OnOpen {
    Tool(crate::shortcuts::Action),
    Carry(crate::pdf::window::StepTool),
    Paste,
    Drop(f32, f32, Dropped),
}

impl ImageWindow {
    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// or on the sidebar, images join the window wherever they land.
    /// Reports pictures added to the window for Recents. Returns the files
    /// it does not take, for the app to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
        opened: impl FnOnce(&[PathBuf]),
    ) -> (Task<Message>, Vec<PathBuf>) {
        let index = self.current;
        let onto_markup = self.drop_on_markup(x, y, to_panel);
        match dropped {
            // With the markup bar open, one image file dropped on the
            // picture goes on the markup; otherwise images join the window.
            Dropped::Files(paths) if !(onto_markup && paths.len() == 1) => {
                let (images, others): (Vec<_>, Vec<_>) = paths
                    .into_iter()
                    .map(|path| prev_store::paths::canonical(&path))
                    .partition(|path| image_source(path).is_some());
                opened(&images);
                (self.add_images(images), others)
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("image-drop-pages"));
                (Task::none(), Vec::new())
            }
            Dropped::Nothing => (Task::none(), Vec::new()),
            // Not before prev's own decode of the photo is in.
            _ if !self.decoded() => (Task::none(), Vec::new()),
            dropped => match self.items[index].markup.as_mut() {
                Some(markup) => {
                    let (task, files) = markup.window.drop_in(x, y, dropped, action, false);
                    (task.map(super::markup::wrap(index)), files)
                }
                None => {
                    // The markup opens first, then takes the drop.
                    let task = self.toggle_markup();
                    let item = &mut self.items[index];
                    if item.markup_starting {
                        item.on_open = Some(OnOpen::Drop(x, y, dropped));
                    }
                    (task, Vec::new())
                }
            },
        }
    }

    /// The pointer is at `point` while an image annotation is moved on the
    /// markup, which may be let go over the sidebar.
    pub fn pointer_at(&mut self, point: Point) {
        self.pointer_over_sidebar = self.drops_on_sidebar(point.x);
    }

    /// Whether a drop at `x` lands on the sidebar.
    pub fn drops_on_sidebar(&self, x: f32) -> bool {
        self.filmstrip_shown() && x <= super::SIDEBAR_WIDTH
    }

    /// Whether the photo sidebar shows: beside the photo, or over it in a
    /// narrow window.
    pub(super) fn filmstrip_shown(&self) -> bool {
        let open = if self.chrome.narrow.get() {
            self.chrome.filmstrip_overlay
        } else {
            self.sidebar
        };
        open && self.order.len() > 1
    }

    pub fn drop_on_markup(&self, x: f32, y: f32, to_panel: bool) -> bool {
        !to_panel
            && !self.drops_on_sidebar(x)
            && self.markup().is_some_and(|markup| {
                markup.window.markup_bar_shown() && markup.window.is_over_pages(x, y)
            })
    }

    /// Whether pictures dropped at `x` must come as files, saved first if
    /// they have none: they join the window rather than going on the
    /// markup.
    pub fn takes_files(&self, x: f32, to_panel: bool) -> bool {
        to_panel || self.drops_on_sidebar(x)
    }

    /// Adds `paths` to the window after its images, skipping those it has,
    /// and shows the first.
    pub fn add_images(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        let first = self.items.len();
        for path in paths {
            if self.order.iter().any(|&at| self.items[at].path == path) {
                continue;
            }
            let Some(source) = image_source(&path) else {
                continue;
            };
            self.order.push(self.items.len());
            self.items.push(Item::new(path, source));
        }
        if self.items.len() == first {
            return Task::none();
        }
        self.sidebar = true;
        self.select(first)
    }

    /// A picture from the markup, saved, joins the images; or could not be.
    /// The stamp it came from goes only once it has.
    pub(super) fn picture_saved(
        &mut self,
        path: Option<PathBuf>,
        index: usize,
        source: Option<Box<SidebarStamp>>,
    ) -> Task<Message> {
        let Some(path) = path else {
            self.notice = Some(crate::fl!("image-picture-save-failed"));
            return Task::none();
        };
        let before = self.items.len();
        let added = self.add_images(vec![path]);
        let Some(source) = source.filter(|_| self.items.len() > before) else {
            return added;
        };
        let removed = self.markup_message(index, pdf_window::Message::SidebarSaved(source));
        Task::batch([added, removed])
    }

    pub(super) fn sidebar_pressed(&mut self, index: usize) -> Task<Message> {
        self.sidebar_press = Some(SidebarPress { index, start: None });
        self.select(index)
    }

    /// The pointer moved over the sidebar: past a small move, a pressed
    /// image drags out as its file.
    pub(super) fn sidebar_moved(&mut self, point: Point) {
        let Some(press) = self.sidebar_press.as_mut() else {
            return;
        };
        let start = *press.start.get_or_insert(point);
        if (point.x - start.x).abs() + (point.y - start.y).abs() < DRAG_THRESHOLD {
            return;
        }
        let index = press.index;
        self.sidebar_press = None;
        if self
            .items
            .get(index)
            .is_none_or(|item| item.awaiting_restore || !item.path.exists())
        {
            return;
        }
        match self.item_gap(index) {
            None => self.start_file_drag(index, true),
            Some(gap) => self.notice = Some(gap.text()),
        }
    }

    /// Whether anything is being done to the photo at `index`, or failed, that
    /// its file may not hold.
    pub(super) fn item_changing(&self, index: usize) -> bool {
        self.saves_running.iter().any(|&(i, ..)| i == index)
            || self.pending_edits.iter().any(|(i, _, _)| *i == index)
            || self.restoring.is_some_and(|(i, _)| i == index)
            || self.chrome.rename_target.is_some_and(|(i, _)| i == index)
            || self.items.get(index).is_some_and(|item| item.save_failed)
            || index == self.current && (self.has_unsaved_metadata() || self.metadata_running > 0)
    }

    /// Drags the file of the photo at `index`: anywhere when it is `whole`,
    /// else only within Cove, which takes the open photo itself.
    pub(super) fn start_file_drag(&mut self, index: usize, whole: bool) {
        let item = &self.items[index];
        let icon = item.thumbnail.as_ref().and_then(drag::icon_from_handle);
        if drag::start_file(&item.path, icon, whole) {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("image-drag-failed"));
        }
    }

    pub(super) fn sidebar_released(&mut self) {
        self.sidebar_press = None;
    }

    /// Whether this window started the drag under way.
    pub fn take_drag_started(&mut self) -> bool {
        let mut started = std::mem::take(&mut self.drag_started);
        for markup in self
            .items
            .iter_mut()
            .filter_map(|item| item.markup.as_mut())
        {
            started |= markup.window.take_drag_started();
        }
        started
    }
}

/// How an image file is shown, or `None` for files that are not images.
fn image_source(path: &std::path::Path) -> Option<Source> {
    match filetype::detect_path(path) {
        Ok(Some(FileKind::Image(format))) => Some(Source::Raster(format)),
        Ok(Some(FileKind::Svg)) => Some(Source::Svg),
        _ => None,
    }
}

impl Item {
    pub(super) fn failed(&self, error: String) -> ItemState {
        ItemState::Failed(crate::ui::reading::folder::Trouble::new(
            &self.path,
            crate::fl!("image-open-failed"),
            error,
        ))
    }

    pub(super) fn new(path: PathBuf, source: Source) -> Self {
        Self::with_visited(path, source, true)
    }

    pub(super) fn discovered(path: PathBuf, source: Source) -> Self {
        Self::with_visited(path, source, false)
    }

    /// The file holds another version now. What was made from the old picture
    /// and is still on its way carries the old load number.
    pub(super) fn reload_after_revert(&mut self) {
        self.state = ItemState::Waiting;
        self.load = super::next_load();
        self.reloading_after_revert = true;
        self.early = None;
        self.fitted = None;
        self.fitted_failed = None;
        self.markup_starting = false;
        self.on_open = None;
    }

    fn with_visited(path: PathBuf, source: Source, visited: bool) -> Self {
        Item {
            path,
            source,
            state: ItemState::Waiting,
            thumbnail: None,
            size: None,
            markup: None,
            markup_starting: false,
            markup_slow: false,
            on_open: None,
            early: None,
            fitted: None,
            fitted_failed: None,
            early_tried: false,
            thumbnail_early: false,
            load: 0,
            metadata_revision: 0,
            known_revision: None,
            save_failed: false,
            awaiting_restore: false,
            reloading_after_revert: false,
            visited,
        }
    }
}

#[cfg(test)]
mod tests;
