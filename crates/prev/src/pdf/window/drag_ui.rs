//! Drag and drop in a document window: drops of pages, images, text and
//! files where they land, and drags of pages, selected text and areas out
//! to other windows and apps.

use std::path::PathBuf;
use std::sync::Arc;

use iced::Task;
use prev_pdf::engine::Bitmap;

use super::{Message, PdfWindow, State};
use crate::drag::{self, Action, Dropped};
use crate::image::editor::spawn;
use crate::pdf::viewer::editing::{EditMessage, Outgoing};
use crate::pdf::viewer::{PdfMessage, PdfViewer};

/// Pages this window is dragging out, until the drag ends.
#[derive(Debug, Clone)]
pub struct OutgoingPages {
    pages: Vec<usize>,
    /// Dropped back on this window, which moved or copied them itself.
    handled: bool,
}

/// A checked PDF written to a file that a file manager can copy.
#[derive(Debug, Clone)]
pub struct PagesDragFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl PdfWindow {
    /// `x`, `y` in the window as a point in document space, when over the
    /// page canvas.
    fn document_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let bounds = self.canvas_bounds.get();
        bounds
            .contains(iced::Point::new(x, y))
            .then_some((viewer.view.x + x - bounds.x, viewer.view.y + y - bounds.y))
    }

    /// Where among the pages a drop at window height `y` on the thumbnails
    /// goes.
    fn thumbnail_gap(&self, y: f32) -> Option<usize> {
        let bounds = self.thumbnails_bounds.get();
        self.drop_gap(y - bounds.y + self.thumbnails_view.0)
    }

    /// Whether `x`, `y` in the window is over the page canvas.
    pub fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.document_point(x, y).is_some()
    }

    /// Something is dragged over the window at `x`, `y`, or has left it
    /// (`None`): over the thumbnails, a line shows where it would go.
    pub fn drag_over(&mut self, at: Option<(f32, f32)>) {
        self.drop_hover = at
            .filter(|(x, y)| self.drops_on_pages(*x, *y) && !self.image_mode)
            .and_then(|(_, y)| self.thumbnail_gap(y));
    }

    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// a drop over the page goes among the pages, at the end, as a drop on
    /// the thumbnails would. Returns files it does not take, for the app
    /// to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>) {
        let (task, files, _) = self.drop_in_checked(x, y, dropped, action, to_panel);
        (task, files)
    }

    /// Takes a drop at `x`, `y` and reports whether the window accepted the
    /// payload (`false` when the drop was refused, such as while a rename is
    /// in flight, so a cross-window page Move never deletes the source page).
    pub fn drop_in_checked(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        self.drop_hover = None;
        if self.rename_in_progress() {
            return (Task::none(), Vec::new(), false);
        }
        if !matches!(self.state, State::Ready(_)) {
            return (Task::none(), dropped_files(dropped), false);
        }
        let on_pages = self.drops_on_pages(x, y) && !self.image_mode;
        let to_pages = on_pages || (to_panel && !self.image_mode);
        // Where among the pages it goes: the line on the thumbnails, else
        // the end.
        let gap = if on_pages {
            self.thumbnail_gap(y)
        } else {
            self.viewer().map(|viewer| viewer.page_count())
        };
        let at = self.document_point(x, y);
        match dropped {
            Dropped::Pages(_) if !self.image_mode && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Pages(bytes) if !self.image_mode => {
                let commit = self.commit_typing();
                let State::Ready(viewer) = &mut self.state else {
                    return (commit, Vec::new(), false);
                };
                let gap =
                    if to_pages { gap } else { None }.unwrap_or_else(|| viewer.insertion_point());
                // Pages of this window, dragged out and back: moved or
                // copied here.
                if let Some(outgoing) = self.outgoing_pages.as_mut() {
                    outgoing.handled = true;
                    if action == Action::Move {
                        let pages = outgoing.pages.clone();
                        let task = viewer.move_pages(&pages, gap);
                        return (
                            Task::batch([commit, self.viewer_task(task)]),
                            Vec::new(),
                            true,
                        );
                    }
                }
                let task = viewer.insert_document(gap, bytes);
                (
                    Task::batch([commit, self.viewer_task(task)]),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("drag-pages-need-document"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(_) if to_pages && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(image) if to_pages => {
                (self.insert_images_at(vec![image], gap), Vec::new(), true)
            }
            Dropped::Image(image) if self.markup_bar => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                    Arc::new(image),
                    at,
                ))),
                Vec::new(),
                true,
            ),
            Dropped::Image(_) => (Task::none(), Vec::new(), false),
            Dropped::Text(text) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, at))),
                Vec::new(),
                true,
            ),
            // PDFs and images go in among the pages; other files open as
            // usual.
            Dropped::Files(paths) if to_pages => {
                let (pages, others): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| becomes_pages(path));
                if pages.is_empty() {
                    return (Task::none(), others, true);
                }
                if self.page_commands_wait() {
                    self.notice = Some(crate::fl!("pages-insert-busy"));
                    return (Task::none(), others, false);
                }
                (self.insert_files_at(pages, gap), others, true)
            }
            // A photo dropped on the canvas is an edit only during markup.
            Dropped::Files(paths)
                if self.markup_bar
                    && paths.len() == 1
                    && at.is_some_and(|(x, y)| {
                        self.viewer()
                            .is_some_and(|viewer| viewer.layout.hit(x, y).is_some())
                    }) =>
            {
                let path = paths[0].clone();
                let Ok(Some(crate::filetype::FileKind::Image(format))) =
                    crate::filetype::detect_path(&path)
                else {
                    return (Task::none(), paths, true);
                };
                (
                    Task::perform(
                        spawn(move || {
                            std::fs::read(&path)
                                .ok()
                                .and_then(|bytes| crate::paste::decode(&bytes, format))
                        }),
                        move |result| Message::DroppedImage(result.ok().flatten(), at),
                    ),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Files(paths) => (Task::none(), paths, true),
            Dropped::Nothing => (Task::none(), Vec::new(), false),
        }
    }

    /// Tells an image's markup whether the pointer is over the image
    /// window's sidebar.
    pub fn set_pointer_over_outer_sidebar(&mut self, over: bool) {
        self.pointer_over_sidebar = over.then_some(0);
    }

    /// Whether an image annotation is being moved by its body.
    pub(super) fn moving_image(&self) -> bool {
        self.viewer()
            .is_some_and(|viewer| viewer.moving_image().is_some())
    }

    /// An image annotation moved over the sidebar shows the line where it
    /// would go; let go there, it becomes a page (or, in an image's markup,
    /// an image of the window) instead of moving on its page. Shift, or
    /// Command on macOS, moves it there. `None` leaves the message to the
    /// viewer. The page canvas does not see where the pointer is outside
    /// it, so the sidebar tracks that.
    pub(super) fn image_to_panel(&mut self, message: &PdfMessage) -> Option<Task<Message>> {
        if !matches!(message, PdfMessage::Release { .. }) || !self.moving_image() {
            return None;
        }
        self.drop_hover = None;
        let gap = self.pointer_over_sidebar?;
        let moving = self.modifiers.shift() || (cfg!(target_os = "macos") && self.modifiers.logo());
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let (page, annotation) = viewer
            .moving_image()
            .map(|(page, annotation)| (page, annotation.clone()))?;
        viewer.cancel_move();
        let render = viewer.render_annotation(page, &annotation);
        let id = annotation.id;
        Some(Task::perform(render, move |result| {
            Message::AnnotationRendered(result, gap, page, id.clone(), moving)
        }))
    }

    pub(super) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        page: usize,
        id: String,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let added = if self.image_mode {
            self.effects.push(super::Effect::ToSidebar(image));
            Task::none()
        } else {
            self.insert_images_at(vec![image], Some(gap))
        };
        if !moving {
            return added;
        }
        let Some(viewer) = self.viewer_mut() else {
            return added;
        };
        if viewer.annotation(page, &id).is_none() {
            return added;
        }
        let removed = viewer.remove_annotation(page, &id);
        Task::batch([added, self.viewer_task(removed)])
    }

    pub(super) fn dropped_image(
        &mut self,
        image: Option<Bitmap>,
        at: Option<(f32, f32)>,
    ) -> Task<Message> {
        match image {
            Some(image) => self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                Arc::new(image),
                at,
            ))),
            None => {
                self.notice = Some(crate::fl!("drag-image-unsupported"));
                Task::none()
            }
        }
    }

    /// Starts dragging selected text or an area out of the document.
    pub(super) fn drag_out(&mut self, out: Outgoing) -> Task<Message> {
        match out {
            Outgoing::Text(text) => {
                self.start_drag(drag::text_data(&text), None, false);
                Task::none()
            }
            Outgoing::Area(page, rect) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                match viewer.render_area(page, rect) {
                    Some(render) => Task::perform(render, Message::AreaDragReady),
                    None => Task::none(),
                }
            }
        }
    }

    pub(super) fn area_drag_ready(&mut self, result: Result<Bitmap, String>) -> Task<Message> {
        let bitmap = match result {
            Ok(bitmap) => bitmap,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-area-failed", error = error));
                return Task::none();
            }
        };
        let Some(png) = drag::png(&bitmap) else {
            return Task::none();
        };
        let icon = drag::icon(bitmap.width, bitmap.height, &bitmap.pixels);
        self.start_drag(vec![("image/png".to_owned(), png)], icon, false);
        Task::none()
    }

    pub(super) fn page_drag_name(&self, viewer: &PdfViewer, pages: &[usize]) -> String {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::fl!("drag-file-pages"));
        let labels: Vec<String> = pages.iter().map(|page| viewer.page_label(*page)).collect();
        let name = match labels.as_slice() {
            [one] => crate::fl!("drag-file-one-page", name = stem, page = one.as_str()),
            [first, .., last] if pages.windows(2).all(|pair| pair[0] + 1 == pair[1]) => crate::fl!(
                "drag-file-page-range",
                name = stem,
                first = first.as_str(),
                last = last.as_str()
            ),
            [_, _, ..] if labels.len() <= 4 => {
                crate::fl!(
                    "drag-file-page-list",
                    name = stem,
                    labels = labels.join(", ")
                )
            }
            [_, _, ..] => crate::fl!("drag-file-page-count", name = stem, count = labels.len()),
            [] => stem,
        };
        let name = name.replace(['\u{2068}', '\u{2069}'], "");
        format!("{name}.pdf")
    }

    /// The pages dragged out of the window are ready to go, as a PDF.
    pub fn pages_drag_ready(
        &mut self,
        pages: Vec<usize>,
        result: Result<PagesDragFile, String>,
        _theme: &iced::Theme,
    ) -> Task<Message> {
        let PagesDragFile { path, bytes } = match result {
            Ok(file) => file,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-pages-failed", error = error));
                return Task::none();
            }
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let data = vec![
            (crate::paste::PAGES_TYPE.to_owned(), bytes.clone()),
            (crate::dnd::URI_LIST_MIME.to_owned(), drag::uri_list(&path)),
            ("application/pdf".to_owned(), bytes),
        ];
        #[cfg(target_os = "macos")]
        let icon = pages.first().and_then(|&page| {
            let size = viewer.info.page_sizes.get(page)?;
            let previews: Vec<_> = pages
                .iter()
                .take(3)
                .map(|page| viewer.previews.get(page))
                .collect();
            Some(drag::page_icon(
                &previews,
                pages.len(),
                viewer.page_label(page),
                size.width / size.height.max(1.),
                _theme,
            ))
        });
        #[cfg(not(target_os = "macos"))]
        let icon = pages
            .first()
            .and_then(|page| viewer.previews.get(page))
            .and_then(drag::icon_from_handle);
        if self.start_drag(data, icon, true) {
            self.outgoing_pages = Some(OutgoingPages {
                pages,
                handled: false,
            });
        }
        Task::none()
    }

    fn start_drag(
        &mut self,
        data: Vec<(String, Vec<u8>)>,
        icon: Option<drag::Icon>,
        allow_move: bool,
    ) -> bool {
        let started = drag::start(data, icon, allow_move);
        if started {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("drag-start-failed"));
        }
        started
    }

    /// Whether this window started the drag under way; the app tells it
    /// how the drag ended.
    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    /// Prevents `drag_ended` from deleting the dragged pages when a
    /// destination window refused the drop.
    pub fn cancel_outgoing_move(&mut self) {
        if let Some(outgoing) = self.outgoing_pages.as_mut() {
            outgoing.handled = true;
        }
    }

    /// Records pages currently being dragged out of this window, for headless
    /// drag-and-drop tests where AppKit does not run the drag session.
    pub fn set_outgoing_pages(&mut self, pages: Vec<usize>) {
        self.outgoing_pages = Some(OutgoingPages {
            pages,
            handled: false,
        });
    }

    /// A drag this window started ended. Pages moved to another window or
    /// app are removed here.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        let Some(outgoing) = self.outgoing_pages.take() else {
            return Task::none();
        };
        if action != Some(Action::Move) || outgoing.handled || self.page_commands_wait() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &mut self.state else {
            return commit;
        };
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        Task::batch([commit, self.viewer_task(task)])
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "drag_tests.rs"]
mod tests;

/// Whether a file dropped among the pages goes in as pages: a PDF, or an
/// image as a page of its own.
fn becomes_pages(path: &std::path::Path) -> bool {
    matches!(
        crate::filetype::detect_path(path),
        Ok(Some(
            crate::filetype::FileKind::Pdf | crate::filetype::FileKind::Image(_)
        ))
    )
}

fn dropped_files(dropped: Dropped) -> Vec<PathBuf> {
    match dropped {
        Dropped::Files(paths) => paths,
        _ => Vec::new(),
    }
}
