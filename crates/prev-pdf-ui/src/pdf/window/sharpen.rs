//! Keep figure changes ordered with markup. The worker owns the original
//! PDF resources and filters individual invocations on output.
use super::*;
use crate::pdf::context_macos::{ImageAction, ImageMenu};
use crate::ui::reading::sharpen as panel;
use prev_pdf::{
    engine::{Figure, PageDisplay},
    geometry::Point,
    sharpen::{Enhancement, Enhancements, ImageId, Settings},
    worker::Ticket,
};

/// The open Sharpen panel and what it works on.
pub(super) struct Open {
    page: usize,
    epoch: u64,
    pub(super) split: bool,
    /// One picture with every strip and mask that belongs to it, or all the
    /// pictures of the page.
    images: Vec<ImageId>,
    whole_page: bool,
    state: panel::State,
}

/// Every scanned page, one after another. They become one change at the end.
pub(super) struct Scans {
    /// Tells the answers of this run from those of one stopped before it.
    run: Ticket,
    epoch: u64,
    settings: Settings,
    page: usize,
    done: Enhancements,
    failed: usize,
}

#[derive(Debug, Clone)]
pub enum Step {
    Panel(panel::Event),
    WholePage,
    AllScans,
    StopScans,
    Restore,
    SaveCopy,
    Open(usize, Option<ImageId>, bool),
    /// A step that waited for its page to be read.
    Read(Box<Waiting>),
    Scanned(Ticket, Result<Vec<Enhancement>, String>),
}

#[derive(Debug, Clone)]
pub struct Waiting {
    ticket: Ticket,
    epoch: u64,
    page: usize,
    split: bool,
    display: Option<crate::pdf::viewer::SharedDisplay>,
    step: Step,
    _arrival: crate::pdf::arrivals::Arrival,
}

pub(super) const SHARPENED_NOTICE: &str = "Image sharpened. Press ⌘Z to undo.";
pub(super) const RESTORED_NOTICE: &str = "Original image restored.";
const SCANS_STOPPED_NOTICE: &str =
    "Cove stopped sharpening because the document was changing. No scanned pages were sharpened.";

/// The menu must be resolved for the page and view the user actually clicked,
/// even when that page's tiles have outlived the 48-page display cache.
#[derive(Debug, Clone)]
pub struct ContextPage {
    request: u64,
    guard: context_menu::Guard,
    at: (f32, f32),
    page: usize,
    point: Point,
    display: Option<crate::pdf::viewer::SharedDisplay>,
    text: Option<std::sync::Arc<prev_pdf::text::TextLayout>>,
}

/// The pictures of a page that is mostly picture, once they have been
/// restored. Empty for a page of text.
fn scanned(page: &dyn PageDisplay, settings: Settings) -> Result<Vec<Enhancement>, String> {
    let images = page.whole_figure(None).map_err(|e| e.describe())?;
    let size = page.size();
    if images.iter().map(|i| i.area()).sum::<f32>() < 0.6 * size.width * size.height {
        return Ok(Vec::new());
    }
    let edits: Vec<_> = (images.into_iter())
        .map(|image| Enhancement { image, settings })
        .collect();
    page.sharpened(&edits).map_err(|e| e.describe())?;
    Ok(edits)
}

impl PdfWindow {
    pub(super) fn request_context_page(
        &self,
        viewer: &PdfViewer,
        page: usize,
        at: (f32, f32),
        point: Point,
        split: bool,
    ) -> Option<Task<Message>> {
        // Text and display caches have different lifetimes. Reuse a warm
        // display, but don't resolve a click against a missing text index.
        let cached = viewer.image_display(page);
        let need_text = !viewer.texts.contains_key(&page)
            && viewer.edit.area.is_none()
            && viewer.edit.field.is_none()
            && viewer.edit.text.is_none();
        if cached.is_some() && !need_text {
            return None;
        }
        let mut click = ContextPage {
            request: self.menu_request,
            guard: context_menu::Guard::of(viewer, split),
            at,
            page,
            point,
            display: None,
            text: None,
        };
        let handle = viewer.handle.clone();
        Some(Task::perform(
            async move {
                let source = match cached {
                    Some(display) => Some(display),
                    None => flatten(handle.display(page).await).ok(),
                };
                if let Some(display) = source {
                    if need_text {
                        let source = display.clone();
                        click.text = spawn(move || source.shared_text().ok())
                            .await
                            .ok()
                            .flatten();
                    }
                    click.display = Some(crate::pdf::viewer::SharedDisplay(display));
                }
                Box::new(click)
            },
            Message::ContextPageReady,
        ))
    }

    pub fn resume_context(
        &mut self,
        click: ContextPage,
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        if click.request != self.menu_request || !self.menu_holds(Some(&click.guard)) {
            return Task::none();
        }
        let (x, y) = click.at;
        let page = click.page;
        let Some(viewer) = (if click.guard.split {
            self.split_viewer.as_deref_mut()
        } else {
            self.viewer_mut()
        }) else {
            return Task::none();
        };
        if viewer.layout.hit(x, y) != Some((page, click.point)) {
            return Task::none();
        }
        let Some(display) = click.display else {
            self.notice = Some("Couldn’t read this page. Try again.".into());
            return Task::none();
        };
        let loaded = if viewer.image_display(page).is_none() {
            viewer.update(PdfMessage::DisplayReady(page, Some(display.clone())))
        } else {
            Task::none()
        };
        let text = if click.text.is_some() && !viewer.texts.contains_key(&page) {
            viewer.update(PdfMessage::TextReady(page, display, click.text, None))
        } else {
            Task::none()
        };
        // The app has rechecked the active window. Finish this click exactly
        // once, even when a malformed text layer only allows a figure menu.
        let hit = (page, click.point);
        let context = if click.guard.split {
            self.ready_split_context(click.at, hit, destination)
        } else {
            self.ready_context_menu(click.at, hit, destination)
        };
        Task::batch([
            context,
            Task::batch([loaded, text]).map(if click.guard.split {
                Message::SplitViewer
            } else {
                Message::Viewer
            }),
        ])
    }

    pub(super) fn image_menu(
        viewer: &PdfViewer,
        page: usize,
        point: Point,
    ) -> Option<(Figure, ImageMenu)> {
        let text = viewer
            .native_texts
            .get(&page)
            .or_else(|| viewer.texts.get(&page));
        let figure = viewer
            .image_display(page)?
            .figure_at(point, text.map(AsRef::as_ref))?;
        let Figure::Image(id) = figure else {
            return Some((figure, ImageMenu::default()));
        };
        let menu = ImageMenu {
            picture: true,
            sharpened: viewer.image_edits(page).iter().any(|e| e.image == id),
            multiple: viewer.enhancements.values().flatten().nth(1).is_some(),
        };
        Some((figure, menu))
    }

    pub fn split_image_context(
        &mut self,
        x: f32,
        y: f32,
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        self.menu_request = self.menu_request.wrapping_add(1);
        let Some(viewer) = self.split_viewer.as_ref() else {
            return Task::none();
        };
        if self.image_mode
            || self.rename_in_progress()
            || !viewer.view.contains(x, y)
            || self.viewer().is_none_or(|v| v.page_change_pending())
        {
            return Task::none();
        }
        let Some((page, point)) = viewer.layout.hit_nearest(x, y) else {
            return Task::none();
        };
        if let Some(load) = self.request_context_page(viewer, page, (x, y), point, true) {
            return load;
        }
        self.ready_split_context((x, y), (page, point), destination)
    }

    fn ready_split_context(
        &mut self,
        (x, y): (f32, f32),
        (page, point): (usize, Point),
        destination: crate::ask::Destination,
    ) -> Task<Message> {
        self.close_context_menu();
        let viewer = self.split_viewer.as_deref_mut().unwrap();
        let image = Self::image_menu(viewer, page, point);
        let figure = image.map(|(figure, _)| figure);
        ask::Capture::resolve_word(viewer, x, y, figure);
        let capture = ask::Capture::new(viewer, page, figure, true, destination)
            .map(|c| Box::new(c.bind_primary(self)));
        self.open_split_menu((x, y), page, capture, image);
        Task::none()
    }

    fn pane_viewer(&self, split: bool) -> Option<&PdfViewer> {
        if split {
            self.split_viewer.as_deref()
        } else {
            self.viewer()
        }
    }

    pub(super) fn image_action(
        &mut self,
        page: usize,
        figure: Figure,
        action: ImageAction,
        split: bool,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if viewer.page_change_pending() || self.image_mode || self.rename_in_progress() {
            return Task::none();
        }
        if viewer.sharpening.is_some() {
            self.notice = Some("Still sharpening the image. Try again in a moment.".into());
            return Task::none();
        }
        let epoch = viewer.page_map();
        let ticket = viewer.alive.clone();
        let (copy, editable) = viewer.handle.figure_access();
        if action == ImageAction::CopyImage {
            if !copy {
                self.notice = Some("This PDF doesn’t allow copying images.".into());
                return Task::none();
            }
            let cached = self.pane_viewer(split).and_then(|v| v.image_display(page));
            let handle = viewer.handle.clone();
            let edits = viewer.image_edits(page).to_vec();
            let render_edits = edits.clone();
            return Task::perform(
                async move {
                    let source = match cached {
                        Some(source) => source,
                        None => flatten(handle.display(page).await).map_err(|e| e.describe())?,
                    };
                    spawn(move || {
                        let bitmap = figure
                            .pixels(&*source, &render_edits)
                            .map_err(|e| e.describe())?;
                        crate::paste::FigureData::encode(bitmap)
                    })
                    .await
                    .unwrap_or_else(|_| Err("Couldn’t copy this image.".into()))
                },
                move |result| Message::FigureCopied(ticket, epoch, page, edits, result),
            );
        }
        let Figure::Image(id) = figure else {
            return Task::none();
        };
        match action {
            ImageAction::CopyImage => unreachable!(),
            ImageAction::Sharpen => self.open_sharpen(page, Some(id), split),
            ImageAction::Restore => {
                let images = self.whole_figure(page, Some(id), split);
                self.settle_images(page, &images, split, None)
            }
            ImageAction::Clear => {
                if !editable {
                    return self.refuse_figures();
                }
                self.apply_figures(Enhancements::new(), None, RESTORED_NOTICE.into())
            }
            ImageAction::Save => self.save_enhanced_copy(),
        }
    }

    fn refuse_figures(&mut self) -> Task<Message> {
        self.notice = Some("Cove can’t safely change images in a signed or encrypted PDF.".into());
        Task::none()
    }

    fn save_enhanced_copy(&mut self) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let (ticket, epoch) = (viewer.alive.clone(), viewer.page_map());
        let stem = self.path.file_stem().unwrap_or_default().to_string_lossy();
        Task::perform(
            crate::dialog::save_file("Save Enhanced Copy".into(), format!("{stem} Enhanced.pdf")),
            move |target| Message::EnhancedTarget(ticket, epoch, target),
        )
    }

    /// The images that are sharpened together with `figure`, or everything
    /// on the page. Empty if there is nothing to sharpen.
    fn whole_figure(&self, page: usize, figure: Option<ImageId>, split: bool) -> Vec<ImageId> {
        self.pane_viewer(split)
            .and_then(|v| v.image_display(page))
            .and_then(|display| display.whole_figure(figure).ok())
            .unwrap_or_default()
    }

    /// Reads `page` and then takes `step`, or nothing if the page is here.
    /// Until then nobody can tell whether it has pictures.
    fn read_first(&self, page: usize, split: bool, step: Step) -> Option<Task<Message>> {
        let viewer = self.pane_viewer(split)?;
        if viewer.image_display(page).is_some() {
            return None;
        }
        let handle = viewer.handle.clone();
        let mut waiting = Box::new(Waiting {
            ticket: viewer.alive.clone(),
            epoch: viewer.page_map(),
            page,
            split,
            display: None,
            step,
            _arrival: self.viewer()?.edit.history.arrival(),
        });
        Some(Task::perform(
            async move {
                let display = flatten(handle.display(page).await).ok();
                waiting.display = display.map(crate::pdf::viewer::SharedDisplay);
                waiting
            },
            |waiting| Message::Sharpen(Step::Read(waiting)),
        ))
    }

    fn page_read(&mut self, waiting: Waiting) -> Task<Message> {
        let (page, split) = (waiting.page, waiting.split);
        let viewer = if split {
            self.split_viewer.as_deref_mut()
        } else {
            self.viewer_mut()
        };
        let Some(viewer) =
            viewer.filter(|v| waiting.ticket.is(&v.alive) && v.page_map() == waiting.epoch)
        else {
            return Task::none();
        };
        if waiting.display.is_none() {
            self.notice = Some("Couldn’t read this page. Try again.".into());
            return Task::none();
        }
        let read = viewer
            .update(PdfMessage::DisplayReady(page, waiting.display))
            .map(if split {
                Message::SplitViewer
            } else {
                Message::Viewer
            });
        let about_it = |open: &Open| (open.page, open.split) == (page, split);
        let wanted =
            matches!(waiting.step, Step::Open(..)) || self.open_panel().is_some_and(about_it);
        if !wanted {
            return read;
        }
        Task::batch([read, self.sharpen_step(waiting.step)])
    }

    /// ⋯, the menu bar and the shortcut mean the page in view.
    pub(super) fn sharpen_page(&mut self) -> Task<Message> {
        let page = self.viewer().map_or(0, |viewer| viewer.current);
        self.open_sharpen(page, None, false)
    }

    /// Sharpen at once, the way that suits the picture, and offer the rest.
    fn open_sharpen(&mut self, page: usize, figure: Option<ImageId>, split: bool) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if viewer.page_change_pending() || self.image_mode || self.rename_in_progress() {
            return Task::none();
        }
        if !viewer.handle.figure_access().1 {
            return self.refuse_figures();
        }
        let epoch = viewer.page_map();
        if let Some(read) = self.read_first(page, split, Step::Open(page, figure, split)) {
            return read;
        }
        let images = self.whole_figure(page, figure, split);
        if images.is_empty() {
            self.notice = Some("There is no picture on this page to sharpen.".into());
            return Task::none();
        }
        let close = self.update(Message::Overflow(Some(Bar::Main)));
        self.close_tool_menu();
        let fresh = self.sharpening_of(page, &images).is_none();
        self.sharpen = Some(Open {
            page,
            epoch,
            split,
            images,
            whole_page: figure.is_none(),
            state: panel::State::default(),
        });
        if fresh {
            Task::batch([close, self.choose_sharpening(Settings::default())])
        } else {
            close
        }
    }

    /// The panel, if it is open and still about the page it was opened for.
    fn open_panel(&self) -> Option<&Open> {
        let epoch = self.viewer()?.page_map();
        (self.sharpen.as_ref()).filter(|o| self.overflow == Some(Bar::Main) && o.epoch == epoch)
    }

    fn sharpening_of(&self, page: usize, images: &[ImageId]) -> Option<Settings> {
        (self.viewer()?.image_edits(page).iter())
            .find(|e| images.contains(&e.image))
            .map(|e| e.settings)
    }

    /// The strength the panel shows: the one still waiting, or the one in use.
    fn shown_sharpening(&self, open: &Open) -> Option<Settings> {
        (self.next_sharpening.as_ref())
            .filter(|(page, images, ..)| (page, images) == (&open.page, &open.images))
            .map(|(.., next)| *next)
            .or_else(|| self.sharpening_of(open.page, &open.images))
    }

    fn choose_sharpening(&mut self, settings: Settings) -> Task<Message> {
        let busy = self.viewer().is_some_and(|v| v.sharpening.is_some());
        let Some(open) = &mut self.sharpen else {
            return Task::none();
        };
        // Show what was chosen, not the picture as it was.
        open.state.before = false;
        if busy {
            self.next_sharpening = Some((open.page, open.images.clone(), open.split, settings));
            return Task::none();
        }
        let (page, images, split) = (open.page, open.images.clone(), open.split);
        self.settle_images(page, &images, split, Some(settings))
    }

    /// Sharpen these images this way, or not at all, as one change.
    fn settle_images(
        &mut self,
        page: usize,
        images: &[ImageId],
        split: bool,
        settings: Option<Settings>,
    ) -> Task<Message> {
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !viewer.handle.figure_access().1 {
            return self.refuse_figures();
        }
        let mut changes = viewer.enhancements.clone();
        let edits = changes.entry(page).or_default();
        edits.retain(|e| !images.contains(&e.image));
        let Some(settings) = settings else {
            if edits.is_empty() {
                changes.remove(&page);
            }
            // A strength still waiting would sharpen them again.
            if let Some((on, waiting, ..)) = &mut self.next_sharpening
                && *on == page
            {
                waiting.retain(|image| !images.contains(image));
                if waiting.is_empty() {
                    self.next_sharpening = None;
                }
            }
            return self.apply_figures(changes, None, RESTORED_NOTICE.into());
        };
        let Some(source) = self.pane_viewer(split).and_then(|v| v.image_display(page)) else {
            return Task::none();
        };
        edits.extend(images.iter().map(|&image| Enhancement { image, settings }));
        edits.sort_by_key(|e| e.image.ordinal());
        let requested = edits.clone();
        let check = spawn(move || {
            (source.sharpened(&requested).map(|_| ())).map_err(|error| error.describe())
        });
        self.apply_figures(changes, Some(check), SHARPENED_NOTICE.into())
    }

    pub(super) fn sharpen_step(&mut self, step: Step) -> Task<Message> {
        let busy = self.viewer().is_none_or(PdfViewer::page_change_pending);
        let always = matches!(
            step,
            Step::StopScans | Step::Scanned(..) | Step::Panel(panel::Event::Close)
        );
        if busy && !always {
            return Task::none();
        }
        match step {
            Step::Panel(panel::Event::Close) => self.update(Message::Overflow(None)),
            Step::Panel(panel::Event::Choose(settings)) => self.choose_sharpening(settings),
            Step::Panel(panel::Event::More(more)) => {
                if let Some(open) = &mut self.sharpen {
                    open.state.more = more;
                }
                Task::none()
            }
            Step::Panel(panel::Event::Before(before)) => {
                if let Some(open) = &mut self.sharpen {
                    open.state.before = before;
                }
                Task::none()
            }
            Step::WholePage => {
                let Some(open) = self.open_panel() else {
                    return Task::none();
                };
                let (page, split) = (open.page, open.split);
                let settings = self.shown_sharpening(open).unwrap_or_default();
                if let Some(read) = self.read_first(page, split, Step::WholePage) {
                    return read;
                }
                let images = self.whole_figure(page, None, split);
                if let Some(open) = &mut self.sharpen {
                    (open.images, open.whole_page) = (images, true);
                }
                self.choose_sharpening(settings)
            }
            Step::Restore => {
                let Some(open) = self.open_panel() else {
                    return Task::none();
                };
                let (page, images, split) = (open.page, open.images.clone(), open.split);
                self.settle_images(page, &images, split, None)
            }
            Step::SaveCopy => self.save_enhanced_copy(),
            Step::Open(page, figure, split) => self.open_sharpen(page, figure, split),
            Step::Read(waiting) => self.page_read(*waiting),
            Step::AllScans => {
                let settings = (self.open_panel())
                    .and_then(|open| self.shown_sharpening(open))
                    .unwrap_or_default();
                let Some(viewer) = self.viewer() else {
                    return Task::none();
                };
                self.scans = Some(Scans {
                    run: Ticket::new(),
                    epoch: viewer.page_map(),
                    settings,
                    page: 0,
                    done: Enhancements::new(),
                    failed: 0,
                });
                self.next_scan()
            }
            Step::StopScans => {
                self.scans = None;
                Task::none()
            }
            Step::Scanned(run, result) => {
                let pages = self.viewer().map(PdfViewer::page_map);
                let Some(scans) = self.scans.as_mut().filter(|s| run.is(&s.run)) else {
                    return Task::none();
                };
                if busy || pages != Some(scans.epoch) {
                    self.stop_scans();
                    return Task::none();
                }
                match result {
                    Ok(edits) if edits.is_empty() => {}
                    Ok(edits) => drop(scans.done.insert(scans.page, edits)),
                    Err(_) => scans.failed += 1,
                }
                scans.page += 1;
                self.next_scan()
            }
        }
    }

    /// The pages are no longer the ones this run began with.
    fn stop_scans(&mut self) {
        if self.scans.take().is_some() {
            self.notice = Some(SCANS_STOPPED_NOTICE.into());
        }
    }

    /// Another file or version takes the place of the one the panel is about.
    pub(super) fn forget_sharpening(&mut self) {
        self.next_sharpening = None;
        self.stop_scans();
        if self.sharpen.is_some() {
            self.close_overflow();
        }
    }

    /// Restore the next scanned page, or apply them all once each is done.
    /// Pages the reader has sharpened already keep their own settings.
    fn next_scan(&mut self) -> Task<Message> {
        let (Some(scans), State::Ready(viewer)) = (&mut self.scans, &self.state) else {
            return Task::none();
        };
        while viewer.enhancements.contains_key(&scans.page) {
            scans.page += 1;
        }
        let (page, settings) = (scans.page, scans.settings);
        if page < viewer.page_count() {
            let (run, handle) = (scans.run.clone(), viewer.handle.clone());
            return Task::perform(
                async move {
                    let display = flatten(handle.display(page).await).map_err(|e| e.describe())?;
                    spawn(move || scanned(&*display, settings))
                        .await
                        .unwrap_or_else(|_| Err("The image could not be processed.".into()))
                },
                move |result| Message::Sharpen(Step::Scanned(run, result)),
            );
        }
        let scans = self.scans.take().expect("checked above");
        let count = scans.done.len();
        let pages = |n: usize| {
            if n == 1 {
                "1 page".into()
            } else {
                format!("{n} pages")
            }
        };
        let failed = match scans.failed {
            0 => String::new(),
            n => format!("Cove couldn’t sharpen {}.", pages(n)),
        };
        if count == 0 {
            self.notice = Some(if failed.is_empty() {
                "There are no other scanned pages to sharpen.".into()
            } else {
                failed
            });
            return Task::none();
        }
        let mut changes = viewer.enhancements.clone();
        for (page, edits) in scans.done {
            changes.entry(page).or_insert(edits);
        }
        let notice = format!("Sharpened {}. Press ⌘Z to undo. {failed}", pages(count));
        let notice = notice.trim_end().to_owned();
        self.apply_figures(changes, None, notice)
    }

    /// Draw the pictures as they were while Compare asks for it, and only
    /// while its panel is open, however that was closed.
    pub(super) fn sync_compare(&mut self) -> Option<Task<Message>> {
        let before = self.open_panel().is_some_and(|open| open.state.before);
        let viewer = self.viewer_mut()?;
        if viewer.comparing == before {
            return None;
        }
        let first = viewer.compare(before).map(Message::Viewer);
        let second = (self.split_viewer.as_mut())
            .map_or_else(Task::none, |v| v.compare(before).map(Message::SplitViewer));
        Some(Task::batch([first, second]))
    }

    /// The panel in the place of the ⋯ menu, if it is open.
    pub(super) fn sharpen_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Option<Element<'a, Message>> {
        let open = self.open_panel()?;
        let settings = self.sharpening_of(open.page, &open.images);
        let command = |icon, label, help, step: Option<Step>| panel::Command {
            icon,
            label,
            help,
            message: step.map(Message::Sharpen),
        };
        let mut commands = Vec::new();
        if !open.whole_page {
            commands.push(command(
                Icon::FitPage,
                "Sharpen Whole Page",
                "Sharpen every picture on this page the same way.",
                Some(Step::WholePage),
            ));
        }
        let busy = match &self.scans {
            Some(scans) => {
                commands.push(command(
                    Icon::Stop,
                    "Stop Sharpening",
                    "Leave every other page as it is.",
                    Some(Step::StopScans),
                ));
                let page = (scans.page + 1).min(viewer.page_count());
                Some(format!("Page {page} of {}…", viewer.page_count()))
            }
            None => {
                if viewer.page_count() > 1 {
                    commands.push(command(
                        Icon::Stacks,
                        "Sharpen All Scanned Pages",
                        "Sharpen each page that is a scan. One Undo takes it all back.",
                        Some(Step::AllScans),
                    ));
                }
                viewer.sharpening.is_some().then(|| "Sharpening…".into())
            }
        };
        commands.push(command(
            Icon::History,
            panel::RESTORE,
            "Go back to the picture as it was.",
            settings.map(|_| Step::Restore),
        ));
        commands.push(command(
            Icon::FileExport,
            "Save Enhanced Copy…",
            "Save the sharpened pictures in a new PDF. This one stays as it is.",
            (!viewer.enhancements.is_empty()).then_some(Step::SaveCopy),
        ));
        let view = panel::Panel {
            settings: self.shown_sharpening(open),
            state: open.state,
            busy,
            commands,
        };
        Some(view.view(|event| Message::Sharpen(Step::Panel(event))))
    }

    pub(super) fn finish_sharpen(
        &mut self,
        ticket: Ticket,
        epoch: u64,
        changes: Enhancements,
        result: Result<(), String>,
    ) -> Task<Message> {
        if !self.viewer().is_some_and(|v| ticket.is(&v.alive)) {
            return Task::none();
        }
        // Used now or never: later it could meet other pages.
        let next = self.next_sharpening.take();
        let viewer = self.viewer_mut().unwrap();
        let Some(entry) = viewer.checked_figure() else {
            return Task::none();
        };
        if epoch != viewer.page_map() || viewer.page_change_pending() {
            return Task::none();
        }
        if let Err(error) = result {
            let active = viewer.edit.history.is_done(entry);
            viewer.edit.history.discard(entry);
            self.notice = Some(format!("Couldn’t sharpen this image. {error}"));
            return if active {
                self.show_figures(changes)
            } else {
                Task::none()
            };
        }
        match next {
            Some((page, images, split, settings)) => {
                self.settle_images(page, &images, split, Some(settings))
            }
            None => Task::none(),
        }
    }

    /// Record the change and show it. `check` finishes the work and can still
    /// find that it is impossible.
    fn apply_figures(
        &mut self,
        changes: Enhancements,
        check: Option<iced::futures::channel::oneshot::Receiver<Result<(), String>>>,
        notice: String,
    ) -> Task<Message> {
        let viewer = self.viewer_mut().unwrap();
        if viewer.enhancements == changes {
            return Task::none();
        }
        let before = viewer.enhancements.clone();
        let entry = viewer
            .edit
            .history
            .record(crate::pdf::history::Change::Figures {
                before: before.clone(),
                after: changes.clone(),
            });
        let check = check.map_or_else(Task::none, |check| {
            viewer.checking_figure(entry);
            let (ticket, epoch) = (viewer.alive.clone(), viewer.page_map());
            Task::perform(check, move |result| {
                let result =
                    result.unwrap_or_else(|_| Err("The image could not be processed.".into()));
                Message::Sharpened(ticket, epoch, before, result)
            })
        });
        self.notice = Some(notice);
        Task::batch([check, self.show_figures(changes)])
    }

    fn show_figures(&mut self, changes: Enhancements) -> Task<Message> {
        let primary = self
            .viewer_mut()
            .unwrap()
            .set_enhancements(changes.clone())
            .map(Message::Viewer);
        let secondary = self
            .split_viewer
            .as_mut()
            .map_or_else(Task::none, |viewer| {
                viewer.set_enhancements(changes).map(Message::SplitViewer)
            });
        Task::batch([primary, secondary])
    }

    pub(super) fn enhanced_target(
        &mut self,
        ticket: Ticket,
        epoch: u64,
        target: Result<Option<PathBuf>, String>,
    ) -> Task<Message> {
        let target = match target {
            Ok(Some(path)) => path,
            Ok(None) => return Task::none(),
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        if !ticket.is(&viewer.alive)
            || epoch != viewer.page_map()
            || viewer.page_change_pending()
            || self.rename_in_progress()
            || viewer.sharpening.is_some()
            || viewer.enhancements.is_empty()
            || self.arriving()
        {
            self.notice =
                Some("The document changed. Please choose Save Enhanced Copy again.".into());
            return Task::none();
        }
        if target == self.path
            || crate::saving::same_file(&target, &self.path)
            || target.try_exists().unwrap_or(true)
        {
            self.notice = Some(
                "Choose a new filename. An enhanced copy can’t replace an existing file.".into(),
            );
            return Task::none();
        }
        let edits = viewer.enhancements.clone();
        let handle = viewer.handle.clone();
        if self.others_typing() {
            return Task::none();
        }
        let name = target
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        // Commit active typing into the FIFO ahead of the snapshot. Never
        // call save_everything here: that would also write the original.
        let commit = self.commit_typing();
        self.exports_running += 1;
        let receiver = handle.enhanced_copy(
            edits,
            Box::new(move |bytes, validate| {
                atomic::write_validated_new(&target, bytes, |staged| {
                    validate(staged).map_err(|e| std::io::Error::other(e.describe()))
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
            }),
        );
        self.notice = Some("Saving enhanced copy…".into());
        let done = Task::perform(receiver, move |result| {
            Message::Export(ExportMessage::Done(
                flatten(result)
                    .map(|()| format!("Saved {name}"))
                    .map_err(|e| e.describe()),
            ))
        });
        Task::batch([commit, done])
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod copy_tests;
