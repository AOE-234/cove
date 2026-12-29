//! Markup on images: the PDF markup tools over a page made of the image,
//! kept while the window is open and drawn into the pixels on export.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::{Element, Task};
use prev_image::decode::Frame;
use prev_pdf::engine::zoom_to_scale;
use prev_pdf::geometry::PixelRect;
use prev_pdf::worker::flatten;

use super::dnd::{OnOpen, Waiting};
use super::{
    CloseChoice, ImageWindow, ItemState, LatestFrame, MarksExported, Markup, Message,
    PendingExport, Source,
};
use crate::bg::spawn;
use crate::i18n::Describe;
use crate::image::editor;
use crate::pdf::window::{self as pdf_window, PdfWindow};
use crate::shortcuts::Action;
use crate::ui::button::Kind;
use crate::ui::{self, Icon, component};

/// How long Markup may take to get a photo ready before the bar says it is
/// preparing it. Quicker ones open without the notice flashing up.
pub const SLOW: std::time::Duration = std::time::Duration::from_millis(150);

/// Whether `item`'s markup is on its way but not ready: its page is being
/// made, or made and still opening.
pub(super) fn preparing(item: &super::Item) -> bool {
    item.markup_starting
        || item
            .markup
            .as_ref()
            .is_some_and(|markup| markup.window.viewer().is_none())
}

/// The bar shown in the markup bar's place while a photo is being prepared:
/// a small spinner and "Preparing photo…" in the secondary text colour.
pub(super) fn preparing_bar<'a>() -> Element<'a, Message> {
    use crate::ui::reading as bar;
    use iced::widget::{container, row, text};
    container(
        row![
            crate::ui::spinner::spinner(14., bar::ink),
            text(crate::fl!("image-markup-preparing"))
                .size(12)
                .wrapping(text::Wrapping::None)
                .style(|theme| text::Style {
                    color: Some(bar::ink(theme)),
                }),
        ]
        .spacing(8)
        .align_y(iced::Center),
    )
    .width(iced::Fill)
    .height(pdf_window::IMAGE_MARKUP_BAR_HEIGHT)
    .padding(iced::Padding::default().left(16))
    .align_y(iced::Center)
    .style(bar::paper)
    .into()
}

/// Wraps a markup window's message for the image window, passing on the
/// ones the app handles.
pub(super) fn wrap(index: usize) -> impl Fn(pdf_window::Message) -> Message + Clone {
    move |message| match message {
        pdf_window::Message::OpenSettings => Message::OpenSettings,
        pdf_window::Message::PasteFiles(files, ..) => Message::PasteFiles(files),
        pdf_window::Message::OpenDropped(files, held) => Message::OpenDropped(files, held),
        pdf_window::Message::Reading(control) => Message::Reading(control),
        message => Message::Markup(index, message),
    }
}

impl super::Item {
    /// Whether something for this photo's markup is not a mark yet.
    pub(super) fn arriving(&self) -> bool {
        (!self.waiting.is_empty() && preparing(self))
            || (self.markup.as_ref()).is_some_and(|markup| markup.window.arriving())
    }
}

impl ImageWindow {
    pub(super) fn arriving(&self) -> bool {
        self.arrivals.any() || self.items.iter().any(super::Item::arriving)
    }

    pub(super) fn arrives_at(&self, index: usize) -> bool {
        self.items[index].arriving() || (index == self.current && self.arrivals.any())
    }

    /// Whether a picture of photo `index` would lack something on its way to
    /// it. A notice says so.
    pub(super) fn refuses_picture(&mut self, index: usize) -> bool {
        let refused = self.arrives_at(index);
        if refused {
            self.notice = Some(crate::fl!("image-mark-arriving"));
        }
        refused
    }

    /// The window has waited to close for as long as it may. Whether
    /// something is still on its way, so that Cove asks: about marks that
    /// closing would lose first.
    pub fn ask_late_close(&mut self) -> bool {
        let asks = self.ask_late();
        if self.marks_at_risk() {
            self.late_asked = None;
        }
        asks
    }

    pub fn marks_at_risk(&self) -> bool {
        let mut markups = self.items.iter().flat_map(|item| &item.markup);
        markups.any(Markup::at_risk)
    }

    fn ask_late(&mut self) -> bool {
        let asks = self.arriving();
        if asks {
            self.dismiss_sheets();
            self.close_prompt = true;
            self.late_asked = Some(Instant::now());
        }
        asks
    }

    /// Whether the question about what has not arrived can be answered, or
    /// `None` when it does not show.
    fn late_question(&self) -> Option<bool> {
        let asked = self.late_asked.filter(|_| self.close_prompt)?;
        Some(asked.elapsed() >= component::STANDS)
    }

    /// Whether the question that shows names what has not arrived, not marks.
    pub(super) fn names_late(&self) -> bool {
        !self.marks_at_risk() || (self.late_asked.is_some() && self.arriving())
    }

    pub fn late_stands(&self) -> bool {
        self.late_question() == Some(true)
    }

    pub fn step_tool(&self) -> pdf_window::StepTool {
        if let Some(OnOpen::Carry(tool)) = self.items[self.current].on_open {
            return tool;
        }
        self.markup().map_or_else(
            || pdf_window::StepTool::pointer(self.hand_active()),
            |m| m.window.step_tool(),
        )
    }

    pub fn carry_tool(&mut self, mut choice: pdf_window::StepTool) -> Task<Message> {
        use crate::pdf::markup::Tool;
        self.chrome.hand = choice.hand;
        // A PDF-only tool falls back to Cursor, chosen in the open bar.
        if matches!(choice.tool, Tool::Highlight(_) | Tool::Note | Tool::Redact) {
            choice.tool = Tool::Select;
        }
        let index = self.current;
        if matches!(self.items[index].on_open, Some(OnOpen::Carry(_))) {
            self.items[index].on_open = None;
        }
        if let Some(task) = self.with_markup(|pdf, _| pdf.carry_tool(choice)) {
            return task;
        }
        if !choice.markup || self.items[index].on_open.is_some() {
            return Task::none();
        }
        if !self.decoded() || self.items[index].markup_starting {
            self.items[index].on_open = Some(OnOpen::Carry(choice));
            return Task::none();
        }
        if !self.can_mark_up() {
            return Task::none();
        }
        let task = self.toggle_markup();
        if self.items[index].markup_starting {
            self.items[index].on_open = Some(OnOpen::Carry(choice));
        }
        task
    }

    pub(super) fn markup(&self) -> Option<&Markup> {
        self.items.get(self.current)?.markup.as_ref()
    }

    /// The current image's markup, for agents: its index, viewer once
    /// open, and image pixels per page point.
    pub fn agent_markup(&self) -> Option<(usize, Option<&crate::pdf::viewer::PdfViewer>, f32)> {
        let markup = self.markup()?;
        Some((self.current, markup.window.viewer(), markup.scale))
    }

    /// No key acts on a mark chosen before this page came into use.
    pub fn choose_nothing(&mut self) {
        let item = self.items.get_mut(self.current);
        if let Some(markup) = item.and_then(|item| item.markup.as_mut()) {
            markup.window.choose_nothing();
        }
    }

    /// Whether the current image's markup bar shows, or will once open.
    pub fn markup_shown(&self) -> bool {
        self.items.get(self.current).is_some_and(|item| {
            item.markup_starting
                || item
                    .markup
                    .as_ref()
                    .is_some_and(|markup| markup.window.markup_bar_shown())
        })
    }

    /// Whether the current image's Markup is on and ready, so the Pen looks
    /// active; while the photo is still being prepared it does not.
    pub fn markup_ready_shown(&self) -> bool {
        self.items.get(self.current).is_some_and(|item| {
            !preparing(item)
                && item
                    .markup
                    .as_ref()
                    .is_some_and(|markup| markup.window.markup_bar_shown())
        })
    }

    /// Whether the bar says the current photo is being prepared for Markup:
    /// only once that has taken longer than [`SLOW`].
    pub fn markup_preparing_shown(&self) -> bool {
        self.items
            .get(self.current)
            .is_some_and(|item| item.markup_slow && preparing(item))
    }

    /// Whether the photo shown has its markup open, or on its way.
    pub fn is_marking_up(&self) -> bool {
        self.marked()
    }

    /// Whether the current image is shown with its markup, or will be.
    pub(super) fn marked(&self) -> bool {
        self.items
            .get(self.current)
            .is_some_and(|item| item.markup.is_some() || item.markup_starting)
    }

    /// Runs `run` on the current image's markup window.
    pub(super) fn with_markup(
        &mut self,
        run: impl FnOnce(&mut PdfWindow, f32) -> Task<pdf_window::Message>,
    ) -> Option<Task<Message>> {
        let index = self.current;
        let markup = self.items.get_mut(index)?.markup.as_mut()?;
        let task = run(&mut markup.window, markup.scale);
        // Markup windows never go full screen.
        markup.window.take_effects();
        Some(task.map(wrap(index)))
    }

    /// Opens the markup bar, making the markup the first time; closing the
    /// bar of markup without annotations returns to the plain image.
    pub(super) fn toggle_markup(&mut self) -> Task<Message> {
        let index = self.current;
        if !self.take_edit_access(index) {
            return Task::none();
        }
        if self.items[index].markup_starting {
            return Task::none();
        }
        // Not before prev's own decode of the photo is in.
        if !self.decoded() {
            return Task::none();
        }
        let waits = !self.items[index].waiting.is_empty();
        if let Some(markup) = self.items[index].markup.as_mut() {
            let task = markup
                .window
                .update(pdf_window::Message::ToggleMarkupBar)
                .map(wrap(index));
            if !waits && !markup.window.markup_bar_shown() && !markup.has_content() {
                // Back to the plain image, as large and at the same spot
                // as the markup showed it.
                let scale = markup.scale;
                let center = markup
                    .window
                    .zoomed_center()
                    .map(|(zoom, fraction)| (zoom_to_scale(zoom) / scale, fraction));
                self.items[index].markup = None;
                return self.show_centered(center);
            }
            return task;
        }
        let Some(shown) = self.shown() else {
            return Task::none();
        };
        if !self.can_mark_up() {
            self.notice = Some(crate::fl!("image-cannot-mark-up"));
            return Task::none();
        }
        if shown
            .editor
            .as_ref()
            .is_some_and(|editor| editor.generation != shown.shown_generation)
        {
            self.notice = Some(crate::fl!("image-mark-up-wait"));
            return Task::none();
        }
        // Keep page points tied to the drawing, independent of preview and export resolution.
        let (scale, make) = if let Some(svg) = shown.image.svg.clone() {
            let scale = editor::markup_scale(shown.image.width, shown.image.height);
            let (w, h) = svg.size();
            let preview = LatestFrame::svg(svg, 2f32.min(4096. / w.max(h)), None, None);
            (
                scale,
                spawn(move || {
                    let frame = preview.draw()?;
                    editor::markup_document_at_size(
                        (frame.width, frame.height),
                        &frame.pixels,
                        prev_pdf::geometry::Size::new(w / scale, h / scale),
                    )
                }),
            )
        } else if let Some(pixels) = shown.image.full.clone() {
            // The newest edits are in: checked above.
            let size = (shown.image.width, shown.image.height);
            (
                editor::markup_scale(size.0, size.1),
                spawn(move || editor::markup_document(size, &pixels)),
            )
        } else {
            return Task::none();
        };
        let load = self.items[index].load;
        self.items[index].markup_starting = true;
        self.items[index].markup_slow = false;
        self.selecting = false;
        self.selection = None;
        Task::batch([
            Task::perform(make, move |result| {
                Message::MarkupMade(
                    index,
                    load,
                    scale,
                    result
                        .unwrap_or_else(|_| Err(crate::fl!("image-markup-stopped")))
                        .map(|file| Arc::new(std::sync::Mutex::new(Some(file)))),
                )
            }),
            // Display only: after SLOW, say the photo is being prepared if
            // it still is. The making of the page is not changed.
            Task::perform(crate::bg::delay(SLOW), move |_| Message::MarkupSlow(index)),
        ])
    }

    /// A paste or a drop on an image whose markup is not open: starts the
    /// markup unless it is on its way, and goes on it once it is open.
    pub(super) fn mark_once_open(&mut self, mark: Waiting) -> Task<Message> {
        let index = self.current;
        // Not before prev's own decode of the photo is in.
        if !self.decoded() {
            self.notice = Some(crate::fl!("image-mark-wait"));
            return Task::none();
        }
        let task = if preparing(&self.items[index]) {
            Task::none()
        } else {
            self.toggle_markup()
        };
        if preparing(&self.items[index]) {
            self.items[index].waiting.push(mark);
        }
        task
    }

    pub(super) fn markup_made(
        &mut self,
        index: usize,
        load: u64,
        scale: f32,
        result: Result<super::PendingMarkupFile, String>,
    ) -> Task<Message> {
        // A page made of the picture as it was before a revert.
        if self.items.get(index).is_none_or(|item| item.load != load) {
            return Task::none();
        }
        // The markup opens as large and at the same spot as the image,
        // unless the image is fitted to the window. PDF zooms count points
        // at 96 dpi.
        let start = (index == self.current)
            .then(|| self.zoomed_center())
            .flatten()
            .map(|(zoom, fraction)| (zoom * scale / zoom_to_scale(1.0), fraction));
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        item.markup_starting = false;
        if result.is_err() {
            item.on_open = None;
            item.waiting.clear();
        }
        if index != self.current && matches!(item.on_open, Some(OnOpen::Carry(_))) {
            item.on_open = None;
            if item.waiting.is_empty() {
                return Task::none();
            }
        }
        let file = match result {
            Ok(file) => {
                let Some(path) = file.lock().unwrap_or_else(|err| err.into_inner()).take() else {
                    return Task::none();
                };
                path
            }
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        // The page keeps the photo's own colours for the Magnifier and
        // Copy; only its screen tiles are matched to the display.
        let screen = self
            .item_shown(index)
            .and_then(|shown| shown.image.profile.clone())
            .map(|profile| -> prev_pdf::mupdf_engine::ScreenColours {
                Arc::new(move |rgb, width, height| profile.convert_rgb(rgb, width, height))
            });
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        let (mut window, opening) = PdfWindow::open_image_markup(file.to_path_buf(), screen);
        window.reading = self.shell.reading;
        window.set_color_prefs(self.color_prefs.clone());
        window.set_markup_tools(self.markup_tools);
        // Nothing is open in it yet to be read.
        let _ = window.set_live_text_enabled(self.live_text_enabled);
        if let Some((zoom, fraction)) = start {
            window.start_at(zoom, fraction);
        }
        let device = window.set_device_scale(self.device_scale);
        window.set_pointer_inside(self.pointer_inside);
        item.markup = Some(Markup {
            id: super::next_load(),
            window: Box::new(window),
            file: Some(file),
            scale,
            exported: 0,
            discarded_for_quit: None,
            exporting: 0,
            shown: false,
            made: Instant::now(),
        });
        Task::batch([
            Task::batch([opening, device]).map(wrap(index)),
            Self::wait_for_markup(index),
        ])
    }

    pub(super) fn markup_message(
        &mut self,
        index: usize,
        message: pdf_window::Message,
    ) -> Task<Message> {
        let over_sidebar = self.pointer_over_sidebar;
        let Some(markup) = self
            .items
            .get_mut(index)
            .and_then(|item| item.markup.as_mut())
        else {
            return Task::none();
        };
        let opened = matches!(message, pdf_window::Message::Opened(_));
        markup.window.set_pointer_over_outer_sidebar(over_sidebar);
        let mut task = markup.window.update(message);
        self.markup_tools = markup.window.markup_tools();
        markup.shown |= markup.takes_over();
        // MuPDF keeps the file open, so it can go now; nothing is left
        // behind however the app ends.
        if opened {
            markup.file = None;
            let item = &mut self.items[index];
            let (on_open, waiting) = (item.on_open.take(), std::mem::take(&mut item.waiting));
            if let Some(markup) = item.markup.as_mut() {
                let window = &mut markup.window;
                let missed = window.viewer().is_none() && !waiting.is_empty();
                let tool = on_open.and_then(|on_open| match on_open {
                    OnOpen::Tool(action) => window.shortcut(action),
                    OnOpen::Carry(tool) => Some(window.carry_tool(tool)),
                });
                let marks = waiting.into_iter().filter_map(|mark| match mark {
                    Waiting::Paste => window.shortcut(Action::Paste),
                    Waiting::Picture(picture) => Some(window.paste_picture(picture)),
                    Waiting::Drop(x, y, dropped) => {
                        let copy = crate::drag::Action::Copy;
                        Some(window.drop_in(x, y, dropped, copy, false).0)
                    }
                });
                task = Task::batch(
                    [task]
                        .into_iter()
                        .chain(tool)
                        .chain(marks.collect::<Vec<_>>()),
                );
                if missed {
                    self.notice = Some(crate::fl!("image-mark-failed"));
                }
            }
        }
        let effects = self.items[index]
            .markup
            .as_mut()
            .map(|markup| markup.window.take_effects())
            .unwrap_or_default();
        let task = task.map(wrap(index));
        // An image annotation let go over the sidebar joins the images.
        let saved = effects.into_iter().filter_map(|effect| match effect {
            pdf_window::Effect::ToSidebar(picture, source) => Some(Task::perform(
                spawn(move || crate::drag::save_picture(&crate::fl!("drag-file-image"), &picture)),
                move |path| Message::PictureSaved(path.ok().flatten(), index, source.clone()),
            )),
            _ => None,
        });
        Task::batch(std::iter::once(task).chain(saved))
    }

    /// Passes the keys held to the markup, where Shift moves annotations.
    pub fn set_modifiers(&mut self, modifiers: iced::keyboard::Modifiers) {
        for markup in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            markup.window.set_modifiers(modifiers);
        }
    }

    /// A field took the Escape that would have put the Hand away.
    pub fn release_hand(&mut self) {
        self.chrome.hand = false;
        for markup in self.items.iter().flat_map(|item| &item.markup) {
            if let Some(viewer) = markup.window.viewer() {
                viewer.release_hand();
            }
        }
    }

    /// Syncs shared markup color picker preferences into this window and any open image markup.
    pub fn set_color_prefs(&mut self, prefs: pdf_window::ColorPrefs) {
        self.color_prefs = prefs.clone();
        for markup in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            markup.window.set_color_prefs(prefs.clone());
        }
    }

    pub fn markup_tools(&self) -> prev_store::settings::MarkupTools {
        self.markup_tools
    }

    /// The setting, for photos in Markup now and later.
    pub fn set_live_text_enabled(&mut self, enabled: bool) -> Task<Message> {
        self.live_text_enabled = enabled;
        let items = self.items.iter_mut().enumerate();
        Task::batch(items.filter_map(|(index, item)| {
            let markup = item.markup.as_mut()?;
            Some(
                markup
                    .window
                    .set_live_text_enabled(enabled)
                    .map(wrap(index)),
            )
        }))
    }

    /// Syncs shared markup tool settings into this window and any open image markup.
    pub fn set_markup_tools(&mut self, tools: prev_store::settings::MarkupTools) {
        self.markup_tools = tools;
        for markup in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            markup.window.set_markup_tools(tools);
        }
    }

    /// Hands the device scale and pointer to every markup window.
    pub(super) fn markup_device_scale(&mut self, scale: f32) -> Task<Message> {
        Task::batch(
            self.items
                .iter_mut()
                .enumerate()
                .filter_map(|(index, item)| {
                    let markup = item.markup.as_mut()?;
                    Some(markup.window.set_device_scale(scale).map(wrap(index)))
                })
                .collect::<Vec<_>>(),
        )
    }

    pub(super) fn markup_pointer(&mut self, inside: bool) {
        for markup in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            markup.window.set_pointer_inside(inside);
        }
    }

    /// Zooms the markup view to `zoom` image pixels per view pixel.
    pub(super) fn markup_zoom_to(&mut self, zoom: f32) -> Option<Task<Message>> {
        // PDF zooms count points at 96 dpi.
        self.with_markup(|window, scale| window.zoom_to(zoom * scale / zoom_to_scale(1.0)))
    }

    /// Exports the current image with its markup drawn in.
    pub(super) fn export_marked(
        &mut self,
        pending: Option<PendingExport>,
        frame: LatestFrame,
        generation: Option<u64>,
    ) -> Option<Task<Message>> {
        let index = self.current;
        // Commit any live typed text into the markup layer before capturing
        // its edit count and queueing the annotation-layer render on the same
        // FIFO document worker.
        let (commit, queued) = self.items[index]
            .markup
            .as_mut()?
            .window
            .commit_markup_typing();
        let commit = commit.map(wrap(index));
        let markup = self.items[index].markup.as_mut()?;
        markup.exporting += 1;
        let marks = MarksExported {
            markup: markup.id,
            edits: markup.window.edits() + queued,
            sent: markup.edits_sent(),
        };
        // Waited for even if this markup is gone before the file is written.
        self.exports_running += 1;
        let marked = self.marked_frame(index, frame, crate::fl!("export-stopped"));
        let original = self.items[index].path.clone();
        let revision = self.shown().and_then(|shown| shown.image.revision.clone());
        let export = Task::perform(
            async move {
                let burned = marked.await?;
                spawn(move || {
                    let Some(pending) = pending else {
                        return super::export::save_marked_png(&original, &burned);
                    };
                    let PendingExport {
                        path,
                        format,
                        svg_background,
                        ..
                    } = pending;
                    if let Some(bg) = svg_background {
                        editor::export_with_matte(
                            &burned,
                            &path,
                            format,
                            bg.rgb().unwrap_or([255; 3]),
                        )?;
                    } else {
                        editor::export_revision(
                            &original,
                            &burned,
                            &path,
                            format,
                            revision.as_ref(),
                        )?;
                    }
                    Ok(path.into_path())
                })
                .await
                .unwrap_or_else(|_| Err(crate::fl!("export-stopped")))
            },
            move |result| Message::MarkupExported(index, marks, generation, result),
        );
        Some(Task::batch([commit, export]))
    }

    /// `frame`, drawn off the interface's thread, with image `index`'s
    /// markup drawn over it if it has any, once the markup is drawn;
    /// `stopped` says so if the drawing stops.
    pub(super) fn marked_frame(
        &self,
        index: usize,
        frame: LatestFrame,
        stopped: String,
    ) -> impl Future<Output = Result<Frame, String>> + Send + 'static {
        let layer = self.items[index]
            .markup
            .as_ref()
            .filter(|markup| {
                markup.window.has_annotations() || markup.window.has_unsaved_in_flight_edits()
            })
            .and_then(|markup| Some((markup.window.document()?.annotation_layer(0), markup.scale)));
        async move {
            let layer = match layer {
                Some((layer, scale)) => Some((
                    flatten(layer.await).map_err(|error| error.describe())?,
                    scale,
                )),
                None => None,
            };
            spawn(move || {
                let svg_size = match &frame {
                    LatestFrame::Svg { svg, .. } => Some(svg.size()),
                    _ => None,
                };
                let frame = frame.draw()?;
                let Some((display, mut scale)) = layer else {
                    return Ok(Arc::unwrap_or_clone(frame));
                };
                // Match render_exact's centred, aspect-preserving transform, including custom sizes.
                let (x, y) = if let Some((w, h)) = svg_size {
                    let fit = (frame.width as f32 / w).min(frame.height as f32 / h);
                    scale *= fit;
                    (
                        ((w * fit - frame.width as f32) * 0.5).round() as i32,
                        ((h * fit - frame.height as f32) * 0.5).round() as i32,
                    )
                } else {
                    (0, 0)
                };
                let area = PixelRect {
                    x,
                    y,
                    width: frame.width,
                    height: frame.height,
                };
                let layer = display
                    .render(scale, area)
                    .map_err(|error| error.describe())?;
                Ok(editor::burn_in(Arc::unwrap_or_clone(frame), &layer.pixels))
            })
            .await
            .unwrap_or(Err(stopped))
        }
    }

    pub(super) fn markup_exported(
        &mut self,
        index: usize,
        marks: MarksExported,
        generation: Option<u64>,
        result: Result<PathBuf, String>,
    ) -> Task<Message> {
        self.exports_running = self.exports_running.saturating_sub(1);
        if let Some(markup) = self
            .items
            .get_mut(index)
            .and_then(|item| item.markup.as_mut())
            .filter(|markup| markup.id == marks.markup)
        {
            markup.exporting = markup.exporting.saturating_sub(1);
            if result.is_ok() {
                // An edit that failed was promised but never counts, and a
                // later mark must not fill its place.
                let later = markup.edits_sent().saturating_sub(marks.sent);
                let held = markup.window.edits().saturating_sub(later);
                markup.exported = markup.exported.max(marks.edits.min(held));
            }
        }
        self.exported(index, generation, result);
        Task::none()
    }

    pub fn confirm_quit_discard(&mut self) {
        self.closes_without = self.arriving();
        for m in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            if m.at_risk() {
                m.discarded_for_quit = Some((m.edits_sent(), m.window.is_typing()));
            }
        }
    }

    pub fn reset_quit_discard(&mut self) {
        self.closes_without = false;
        self.discarded.clear();
        for markup in self.items.iter_mut().flat_map(|item| &mut item.markup) {
            markup.discarded_for_quit = None;
        }
    }

    /// Wait for running exports, then ask only about markup still at risk.
    pub fn request_quit(&mut self) -> bool {
        let mut markups = self.items.iter().flat_map(|item| &item.markup);
        self.close_prompt = markups.any(|m| {
            m.at_risk() && m.discarded_for_quit != Some((m.edits_sent(), m.window.is_typing()))
        });
        if self.close_prompt {
            self.dismiss_sheets();
        }
        !self.close_prompt
    }

    pub fn has_unexported_markup(&self) -> bool {
        let mut markups = self.items.iter().flat_map(|item| &item.markup);
        markups.any(Markup::unexported)
    }

    pub fn folder_blocked(&self) -> bool {
        self.chrome.rename_target.is_some() || self.sheet_open() || self.cropping
    }

    /// Whether the window can close now. If markup would be lost, it asks
    /// first and the answer comes as `Message::Close`.
    pub fn request_close(&mut self) -> bool {
        self.closes_without = false;
        self.late_asked = None;
        if self.marks_at_risk() {
            self.dismiss_sheets();
            self.close_prompt = true;
            return false;
        }
        true
    }

    /// Whether the user chose to close; the app closes the window.
    pub fn take_closing(&mut self) -> bool {
        std::mem::take(&mut self.closing)
    }

    pub(super) fn close_choice(&mut self, choice: CloseChoice) -> Task<Message> {
        if !self.close_prompt
            || (choice == CloseChoice::Discard && self.late_question() == Some(false))
        {
            return Task::none();
        }
        self.close_prompt = false;
        let late = self.late_asked.take().is_some();
        match choice {
            CloseChoice::Cancel => Task::none(),
            CloseChoice::Discard => {
                // The question about marks did not name what is on its way.
                self.closing = late || !self.ask_late();
                Task::none()
            }
            CloseChoice::Export => {
                let Some(index) = self
                    .items
                    .iter()
                    .position(|item| item.markup.as_ref().is_some_and(Markup::at_risk))
                else {
                    return Task::none();
                };
                let select = self.select(index);
                if self.current != index {
                    return select;
                }
                let export = if self.is_svg() {
                    self.save_svg_copy()
                } else {
                    self.export()
                };
                Task::batch([select, export])
            }
        }
    }

    pub(super) fn close_prompt_view<'a>(
        &'a self,
        page: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let markups = self.items.iter().flat_map(|item| &item.markup);
        let marked = markups.filter(|markup| markup.at_risk());
        let cancel = ui::button(Kind::Text, crate::fl!("common-cancel"))
            .on_press(Message::Close(CloseChoice::Cancel));
        let discard = ui::button(Kind::Text, crate::fl!("image-close-anyway"))
            .on_press(Message::Close(CloseChoice::Discard));
        if self.names_late() {
            return component::late_question(page, crate::fl!("image-close-anyway"), |go_on| {
                Message::Close(if go_on {
                    CloseChoice::Discard
                } else {
                    CloseChoice::Cancel
                })
            });
        }
        let notes = marked.clone().any(Markup::may_have_notes);
        let body = if notes {
            crate::fl!("image-export-notes")
        } else {
            crate::fl!("image-close-body", count = marked.count())
        };
        let mut items = self.items.iter();
        let svg = items
            .find(|item| item.markup.as_ref().is_some_and(Markup::at_risk))
            .is_some_and(|item| item.source == Source::Svg);
        let (title, body) = if svg {
            (
                crate::fl!("image-svg-save-title"),
                if notes {
                    body
                } else {
                    crate::fl!("image-svg-save-body")
                },
            )
        } else {
            (crate::fl!("image-close-title"), body)
        };
        component::dialog(
            page,
            Some(Icon::Warning),
            title,
            body,
            vec![
                cancel.into(),
                discard.into(),
                ui::button(
                    Kind::Filled,
                    if svg {
                        "Save Copy".to_owned()
                    } else {
                        crate::fl!("export-choose")
                    },
                )
                .on_press(Message::Close(CloseChoice::Export))
                .into(),
            ],
        )
    }

    /// The markup canvas, bar and dialogs for the current image.
    pub(super) fn markup_parts(&self) -> Option<pdf_window::MarkupParts<'_>> {
        let room = self.folder.notice_room(self.markup_shown());
        self.markup()?.window.markup_parts(room)
    }
}

/// Keeps an image with markup in memory.
pub(super) fn keeps(item: &super::Item) -> bool {
    item.markup.is_some() && matches!(item.state, ItemState::Loaded(_))
}
