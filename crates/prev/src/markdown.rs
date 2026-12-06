//! A window rendering a Markdown file, reloading when the file changes,
//! with a toolbar for the text size, search and the inspector like the
//! other windows have.

mod code;
mod find;
mod links;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::futures::channel::{mpsc, oneshot};
use iced::widget::image::Handle;
use iced::widget::{
    Id, column, container, image, markdown, operation, rich_text, scrollable, text, text_input,
};
use iced::{Center, Element, Fill, Padding, Task, Theme, padding};

use crate::filetype::{self, FileKind};
use crate::info;
use crate::shortcuts::Action;
use crate::ui::resize::{Drag, Width};
use crate::ui::{self, Icon, Type, button, component, style};
use crate::{dialog, portal, print};

const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Widest the text runs at the normal size; it grows with the text.
const MAX_WIDTH: f32 = 860.0;
/// Text sizes to step through; `NORMAL_SIZE` is 100%.
const SIZES: &[f32] = &[10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 40.0];
const NORMAL_SIZE: usize = 3;
const SEARCH_WIDTH: f32 = 240.0;
/// Sizes a document exports at, as (choice id, pixels per point).
const PICTURE_SIZES: &[(&str, f32)] = &[("1", 1.0), ("2", 2.0)];
/// The longest side a picture may have; WebP allows no more.
const PICTURE_SIDE: f32 = 16383.0;
/// The id of the document's pictures, by which a printout finds them,
/// so as not to cut one across two pages.
const PICTURE: Id = Id::new("markdown-picture");

#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Result<String, String>),
    FileChanged,
    LinkClicked(String),
    ImageLoaded(String, Option<Picture>),
    UriOpened(Result<(), String>),
    DismissNotice,
    ZoomIn,
    ZoomOut,
    ActualSize,
    /// Lets the text fill the window instead of keeping to its reading
    /// width, or back.
    ToggleFullWidth,
    SearchChanged(String),
    NextMatch,
    PreviousMatch,
    /// How far to scroll to show the current match, if it is out of view.
    Reveal(Option<f32>),
    ToggleInspector,
    InspectorResized(Drag),
    /// Handled by the app, as in the other windows.
    ToggleFloatingBars,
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
    /// Exporting the document as a picture: the dialog and its choices,
    /// the save dialog, and the result.
    Export,
    ExportFormat(&'static str),
    ExportQuality(&'static str),
    ExportSize(&'static str),
    ExportCancel,
    ExportChoose,
    ExportTarget(Result<Option<PathBuf>, String>),
    Exported(Result<PathBuf, String>),
    /// Opens or closes the export button's menu.
    ExportMenu(bool),
    /// Prints the document, and the result.
    Print,
    PrintFinished(Result<(), String>),
}

/// The export choices, kept for the next export from the window.
#[derive(Debug, Clone)]
struct ExportChoice {
    format: String,
    quality: String,
    size: String,
    open: bool,
}

/// Changes the app applies on the window's behalf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    OpenPath(PathBuf),
}

pub struct MarkdownWindow {
    path: PathBuf,
    items: Vec<markdown::Item>,
    /// Words and lines in the file, for the inspector.
    counts: (usize, usize),
    error: Option<String>,
    images: HashMap<String, Picture>,
    images_requested: std::collections::HashSet<String>,
    notice: Option<String>,
    effects: Vec<Effect>,
    watching: Arc<AtomicBool>,
    size: usize,
    query: String,
    current: Option<usize>,
    /// Matches found when the document was last drawn.
    found: Cell<usize>,
    highlights: code::Highlights,
    inspector: bool,
    inspector_width: Width,
    /// The text fills the window rather than keeping to `MAX_WIDTH`.
    full_width: bool,
    /// Whether the app shows its assistant panel beside this window.
    assistant_shown: bool,
    /// Whether the window is full screen, for the toolbar's button.
    fullscreen: bool,
    pointer_inside: bool,
    scroll_id: Id,
    search_id: Id,
    export: Option<ExportChoice>,
    export_menu: bool,
    /// The document's height at the normal text size, measured when the
    /// export dialog opens, for the size it shows.
    export_height: f32,
    /// The theme the window was last drawn in, which pictures are drawn in.
    theme: RefCell<Option<Theme>>,
    /// Matches counted while drawing a picture, which has none marked.
    picture_found: Cell<usize>,
}

impl Drop for MarkdownWindow {
    fn drop(&mut self) {
        self.watching.store(false, Ordering::Relaxed);
    }
}

fn read(path: PathBuf) -> oneshot::Receiver<Result<String, String>> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(std::fs::read_to_string(&path).map_err(|error| error.to_string()));
    });
    receiver
}

fn file_signature(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

/// Polls the file on a thread and yields when it changes, until `watching`
/// is cleared.
fn watch(path: PathBuf, watching: Arc<AtomicBool>) -> mpsc::UnboundedReceiver<()> {
    let (sender, receiver) = mpsc::unbounded();
    std::thread::Builder::new()
        .name("prev-markdown-watch".into())
        .spawn(move || {
            let mut last = file_signature(&path);
            while watching.load(Ordering::Relaxed) {
                std::thread::sleep(POLL_INTERVAL);
                let current = file_signature(&path);
                if current != last {
                    last = current;
                    if sender.unbounded_send(()).is_err() {
                        break;
                    }
                }
            }
        })
        .expect("spawn markdown watcher");
    receiver
}

/// Image URLs anywhere in the document.
fn image_urls(items: &[markdown::Item], urls: &mut Vec<String>) {
    for item in items {
        match item {
            markdown::Item::Image { url, .. } => urls.push(url.clone()),
            markdown::Item::Quote(children) => image_urls(children, urls),
            markdown::Item::List { bullets, .. } => {
                for bullet in bullets {
                    let (markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. }) =
                        bullet;
                    image_urls(items, urls);
                }
            }
            _ => {}
        }
    }
}

/// Resolves a link or image reference against the document's folder.
/// Web and other scheme URLs return `None`.
fn local_target(document: &Path, reference: &str) -> Option<PathBuf> {
    let reference = reference.split('#').next()?;
    if reference.is_empty() {
        return None;
    }
    if let Some(path) = reference.strip_prefix("file://") {
        return Some(PathBuf::from(path));
    }
    if reference.contains("://") || reference.starts_with("mailto:") {
        return None;
    }
    let base = document.parent().unwrap_or(Path::new("."));
    Some(base.join(reference))
}

/// A picture in the document and the width it is drawn at, in pixels at
/// the normal text size.
#[derive(Debug, Clone)]
pub struct Picture {
    handle: Handle,
    width: f32,
}

fn load_image(path: PathBuf) -> Option<Picture> {
    match filetype::detect_path(&path).ok()?? {
        FileKind::Image(format) => {
            let decoded = prev_image::decode::decode_file(&path, format).ok()?;
            let frame = decoded.frames.into_iter().next()?;
            Some(Picture {
                width: frame.width as f32,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        FileKind::Svg => {
            // Drawn twice as sharp as its own size, for high density screens.
            let svg = prev_image::svg::Svg::parse_file(&path).ok()?;
            let frame = svg.render(2.0).ok()?;
            Some(Picture {
                width: svg.size().0,
                handle: Handle::from_rgba(frame.width, frame.height, frame.pixels),
            })
        }
        _ => None,
    }
}

impl MarkdownWindow {
    /// The notice showing, if any.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Clears the notice if it is still `text`.
    pub fn dismiss_notice(&mut self, text: &str) {
        if self.notice.as_deref() == Some(text) {
            self.notice = None;
        }
    }

    /// Shows the assistant button pressed, or not.
    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.inspector
    }

    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the
        // inspector's place.
        if shown {
            self.inspector = false;
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector
    }

    /// The words and lines in the file.
    pub fn counts(&self) -> (usize, usize) {
        self.counts
    }

    pub fn open(path: PathBuf) -> (Self, Task<Message>) {
        let watching = Arc::new(AtomicBool::new(true));
        let window = Self {
            path: path.clone(),
            items: Vec::new(),
            counts: (0, 0),
            error: None,
            images: HashMap::new(),
            images_requested: Default::default(),
            notice: None,
            effects: Vec::new(),
            watching: Arc::clone(&watching),
            size: NORMAL_SIZE,
            query: String::new(),
            current: None,
            found: Cell::new(0),
            highlights: code::Highlights::default(),
            inspector: false,
            inspector_width: component::SIDE_SHEET_RESIZE,
            full_width: false,
            assistant_shown: false,
            fullscreen: false,
            pointer_inside: true,
            scroll_id: Id::unique(),
            search_id: Id::unique(),
            export: None,
            export_menu: false,
            export_height: 0.0,
            theme: RefCell::new(None),
            picture_found: Cell::new(0),
        };
        let load = Task::perform(read(path.clone()), |result| {
            Message::Loaded(result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))))
        });
        let changes = Task::run(watch(path, watching), |()| Message::FileChanged);
        (window, Task::batch([load, changes]))
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
    }

    fn zoom(&self) -> f32 {
        SIZES[self.size] / SIZES[NORMAL_SIZE]
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            #[cfg(target_os = "macos")]
            Message::OpenReadingAssistant => Task::none(),
            Message::Loaded(Ok(source)) => {
                self.items = markdown::parse(&source).collect();
                self.counts = (source.split_whitespace().count(), source.lines().count());
                self.error = None;
                self.highlights.clear();
                let mut urls = Vec::new();
                image_urls(&self.items, &mut urls);
                // A reload may change images, so load them all again.
                self.images_requested.clear();
                Task::batch(urls.into_iter().map(|url| self.request_image(url)))
            }
            Message::Loaded(Err(error)) => {
                self.error = Some(error);
                Task::none()
            }
            Message::FileChanged => Task::perform(read(self.path.clone()), |result| {
                Message::Loaded(
                    result.unwrap_or_else(|_| Err(crate::fl!("markdown-reading-stopped"))),
                )
            }),
            Message::ImageLoaded(url, picture) => {
                match picture {
                    Some(picture) => {
                        self.images.insert(url, picture);
                    }
                    None => {
                        self.images.remove(&url);
                    }
                }
                Task::none()
            }
            Message::LinkClicked(url) => match local_target(&self.path, &url) {
                Some(path) => {
                    self.effects.push(Effect::OpenPath(path));
                    Task::none()
                }
                None if url.starts_with('#') => Task::none(),
                None => Task::perform(portal::open_uri(url), Message::UriOpened),
            },
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::UriOpened(result) => {
                self.notice = result.err();
                Task::none()
            }
            Message::ZoomIn => {
                self.size = (self.size + 1).min(SIZES.len() - 1);
                self.reveal()
            }
            Message::ZoomOut => {
                self.size = self.size.saturating_sub(1);
                self.reveal()
            }
            Message::ToggleFullWidth => {
                self.full_width = !self.full_width;
                Task::none()
            }
            Message::ActualSize => {
                self.size = NORMAL_SIZE;
                self.reveal()
            }
            Message::SearchChanged(query) => {
                self.current = (!query.trim().is_empty()).then_some(0);
                self.query = query;
                self.reveal()
            }
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::Reveal(Some(y)) => operation::scroll_to(
                self.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: 0.0, y },
            ),
            Message::Reveal(None) => Task::none(),
            Message::ToggleInspector => {
                self.inspector = !self.inspector;
                Task::none()
            }
            Message::InspectorResized(drag) => {
                self.inspector_width.drag_left_edge(drag);
                Task::none()
            }
            Message::ToggleFloatingBars
            | Message::OpenSettings
            | Message::Open
            | Message::ToggleFullscreen
            | Message::CloseWindow
            | Message::ToggleAssistant
            | Message::Side(_) => Task::none(),
            Message::Export => {
                if self.items.is_empty() {
                    return Task::none();
                }
                self.export_height = self.measure().unwrap_or(0.0);
                let choice = self.export.get_or_insert_with(|| ExportChoice {
                    format: "png".to_owned(),
                    quality: crate::image::editor::DEFAULT_QUALITY_CHOICE.to_owned(),
                    size: PICTURE_SIZES[1].0.to_owned(),
                    open: false,
                });
                choice.open = true;
                Task::none()
            }
            Message::ExportFormat(format) => {
                if let Some(choice) = &mut self.export {
                    choice.format = format.to_owned();
                }
                Task::none()
            }
            Message::ExportQuality(quality) => {
                if let Some(choice) = &mut self.export {
                    choice.quality = quality.to_owned();
                }
                Task::none()
            }
            Message::ExportSize(size) => {
                if let Some(choice) = &mut self.export {
                    choice.size = size.to_owned();
                }
                Task::none()
            }
            Message::ExportCancel => {
                if let Some(choice) = &mut self.export {
                    choice.open = false;
                }
                Task::none()
            }
            Message::ExportChoose => {
                let Some(choice) = &mut self.export else {
                    return Task::none();
                };
                choice.open = false;
                let name = crate::image::editor::export_name(&self.path, &choice.format);
                Task::perform(
                    dialog::save_file(crate::fl!("export-title"), name),
                    Message::ExportTarget,
                )
            }
            Message::ExportTarget(Ok(Some(target))) => self.export_to(target),
            Message::ExportTarget(Ok(None)) => Task::none(),
            Message::ExportTarget(Err(error)) => {
                self.notice = Some(crate::fl!(
                    "export-dialog-failed",
                    error = error.to_string()
                ));
                Task::none()
            }
            Message::Exported(result) => {
                self.notice = Some(match result {
                    Ok(path) => crate::fl!("export-done", path = path.display().to_string()),
                    Err(error) => error,
                });
                Task::none()
            }
            Message::ExportMenu(open) => {
                self.export_menu = open;
                Task::none()
            }
            Message::Print => self.print(),
            Message::PrintFinished(result) => {
                if let Err(error) = result {
                    self.notice = Some(error);
                }
                Task::none()
            }
        }
    }

    /// Moves to the next or previous match, going round at the ends.
    fn step_match(&mut self, step: isize) -> Task<Message> {
        let found = self.found.get();
        if found == 0 {
            return Task::none();
        }
        let current = self.current.unwrap_or(0) as isize;
        self.current = Some((current + step).rem_euclid(found as isize) as usize);
        self.reveal()
    }

    /// Scrolls the current match into view, once the document is laid out
    /// with it marked.
    fn reveal(&self) -> Task<Message> {
        if self.current.is_none() {
            return Task::none();
        }
        iced::advanced::widget::operate(find::Reveal::new(self.scroll_id.clone()))
            .map(Message::Reveal)
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            // The search so far chosen, so typing replaces it.
            Action::Find => Task::batch([
                operation::focus(self.search_id.clone()),
                operation::select_all(self.search_id.clone()),
            ]),
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::Inspector => self.update(Message::ToggleInspector),
            Action::Export => self.update(Message::Export),
            Action::Print => self.update(Message::Print),
            Action::Escape if self.export_open() => self.update(Message::ExportCancel),
            Action::Escape if self.inspector => {
                self.inspector = false;
                Task::none()
            }
            Action::Escape if !self.query.is_empty() => {
                self.update(Message::SearchChanged(String::new()))
            }
            _ => return None,
        };
        Some(task)
    }

    fn request_image(&mut self, url: String) -> Task<Message> {
        if !self.images_requested.insert(url.clone()) {
            return Task::none();
        }
        let Some(path) = local_target(&self.path, &url) else {
            return Task::none();
        };
        let (sender, receiver) = oneshot::channel();
        std::thread::spawn(move || {
            let _ = sender.send(load_image(path));
        });
        Task::perform(receiver, move |picture| {
            Message::ImageLoaded(url, picture.ok().flatten())
        })
    }

    pub fn tab_strip_visible(&self) -> bool {
        !component::floating_bars_enabled() || self.bars_shown()
    }

    fn bars_shown(&self) -> bool {
        self.pointer_inside || self.export_open() || self.export_menu
    }

    pub fn view(&self, theme: &Theme) -> Element<'_, Message> {
        self.view_with(theme, None, None)
    }

    /// The window, with `side` in the place of a panel on the right: the
    /// window's whole height, beside the bars, as the inspector is.
    pub fn view_with<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let body: Element<'_, Message> = match &self.error {
            Some(error) => container(component::empty_state(
                Icon::Error,
                crate::fl!("markdown-read-failed"),
                error.as_str(),
            ))
            .width(Fill)
            .height(Fill)
            .style(style::surface)
            .into(),
            None => self.document(theme),
        };
        // The toolbar is made after the document, which counts the matches.
        let bars = component::window_bars(
            iced::widget::column![
                self.toolbar(),
                strip.unwrap_or_else(|| iced::widget::space().into())
            ]
            .into(),
            None,
            body,
            self.bars_shown(),
        );
        // The panels on the right run the window's whole height, and the
        // bars end where they begin. They keep their side in every language.
        let mut window = iced::widget::row![bars].height(Fill);
        if self.inspector {
            window = window.push(component::side_sheet_resizable(
                crate::fl!("markdown-inspector"),
                Message::ToggleInspector,
                self.inspector_view(),
                self.inspector_width.value,
                Message::InspectorResized,
            ));
        }
        if let Some(side) = side {
            window = window.push(side);
        }
        let page = container(window)
            .width(Fill)
            .height(Fill)
            .style(style::surface);
        let page: Element<'_, Message> = match &self.notice {
            Some(notice) => component::snackbar(page, notice, Message::DismissNotice),
            None => page.into(),
        };
        match self.export.as_ref().filter(|choice| choice.open) {
            Some(choice) => self.export_dialog(page, choice),
            None => page,
        }
    }

    fn export_open(&self) -> bool {
        self.export.as_ref().is_some_and(|choice| choice.open)
    }

    fn export_dialog<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let (width, height) = self.picture_size(picture_scale(&choice.size));
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                sizes: Some(ui::export::Sizes {
                    options: PICTURE_SIZES,
                    chosen: &choice.size,
                    note: crate::fl!(
                        "markdown-export-size",
                        width = (width as u32),
                        height = (height as u32)
                    ),
                }),
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    /// The picture's size in pixels at `scale`, scaled down to the longest
    /// side a picture may have.
    fn picture_size(&self, scale: f32) -> (f32, f32) {
        let scale = fitting_scale(self.export_height, scale);
        (
            (MAX_WIDTH * self.zoom() * scale).round(),
            (self.export_height * scale).round(),
        )
    }

    /// The document as the picture draws it: the page at its full width
    /// on the page color, without matches marked.
    fn picture_page(&self, theme: &Theme) -> Element<'_, Message> {
        container(self.rendered(theme, "", &self.picture_found))
            .width(MAX_WIDTH * self.zoom())
            .padding([32, 40])
            .style(style::surface)
            .into()
    }

    /// How tall the picture is, in points.
    fn measure(&self) -> Option<f32> {
        let theme = self.theme.borrow().clone()?;
        let renderer = picture_renderer()?;
        let mut page = self.picture_page(&theme);
        Some(laid_out_height(
            &mut page,
            &renderer,
            MAX_WIDTH * self.zoom(),
        ))
    }

    /// Prints the document, drawn on pages of paper.
    fn print(&mut self) -> Task<Message> {
        if self.items.is_empty() {
            return Task::none();
        }
        match self.printout() {
            Ok((printout, title)) => Task::perform(printout.print(title), Message::PrintFinished),
            Err(error) => {
                self.notice = Some(error);
                Task::none()
            }
        }
    }

    /// The document drawn on pages of paper, with the name the print
    /// queue shows.
    pub fn printout(&self) -> Result<(print::Printout, String), String> {
        let title = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok((self.draw_printout()?, title))
    }

    /// The document as printed: `width` pixels wide on the paper's white,
    /// without matches marked.
    fn print_page(&self, theme: &Theme, width: f32) -> Element<'_, Message> {
        container(self.rendered(theme, "", &self.picture_found))
            .width(width)
            .into()
    }

    /// The document drawn on pages within the paper's margins, a page at
    /// a time, each ending between lines. It is drawn light, in the
    /// window's accent, whatever the window's theme.
    fn draw_printout(&self) -> Result<print::Printout, String> {
        use iced::advanced::Renderer as _;
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let scheme = ui::Scheme::of(&theme);
        let theme = if scheme.dark {
            ui::scheme::theme("prev".to_owned(), scheme.primary, false, true)
        } else {
            theme
        };
        let scheme = ui::Scheme::of(&theme);
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let paper = print::paper();
        let width = (paper.width - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL;
        let height = laid_out_height(&mut self.print_page(&theme, width), &renderer, width);
        let scale = print::DOTS_PER_PIXEL;
        let dots_wide = (width * scale).round() as u32;
        let row_bytes = dots_wide as usize * 4;
        let total = (height * scale).ceil() as usize;
        let page_rows = ((paper.height - 2.0 * print::MARGIN) / print::POINTS_PER_PIXEL * scale)
            .floor() as usize;
        // How far down a page's top may start, past blank rows.
        let lead_room = page_rows / 8;
        // Pages end at gaps two pixels tall or more, as between lines.
        let gap = (2.0 * scale).round() as usize;
        let mut ui = iced_runtime::UserInterface::build(
            self.print_page(&theme, width),
            iced::Size::new(width, height),
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let style = iced::advanced::renderer::Style {
            text_color: scheme.on_surface,
        };
        let mut found = Pictures(Vec::new());
        ui.operate(&renderer, &mut found);
        // In rows of dots; one taller than a page is cut wherever it must.
        let pictures: Vec<std::ops::Range<usize>> = found
            .0
            .iter()
            .map(|&(above, below)| {
                (above * scale).floor() as usize..(below * scale).ceil() as usize
            })
            .filter(|picture| picture.len() <= page_rows)
            .collect();
        let printout = print::Printout::new();
        let mut top = 0;
        while top < total {
            let rows = (page_rows + lead_room).min(total - top);
            // A page starts past blank rows, up to a picture's top.
            let to_picture = pictures
                .iter()
                .filter(|picture| picture.end > top)
                .map(|picture| picture.start.saturating_sub(top))
                .min()
                .unwrap_or(rows);
            renderer.with_translation(iced::Vector::new(0.0, -(top as f32) / scale), |renderer| {
                ui.draw(renderer, &theme, &style, iced::mouse::Cursor::Unavailable);
            });
            let pixels = renderer.screenshot(
                iced::Size::new(dots_wide, rows as u32),
                scale,
                iced::Color::WHITE,
            );
            let lead = print::plain_rows(
                &pixels,
                dots_wide as usize,
                lead_room.min(rows).min(to_picture),
            );
            let left = total - top - lead;
            if left == 0 {
                break;
            }
            let end = if left <= page_rows {
                left
            } else {
                let start = top + lead;
                let on_page: Vec<std::ops::Range<usize>> = pictures
                    .iter()
                    .filter(|picture| picture.end > start && picture.start < start + page_rows)
                    .map(|picture| picture.start.saturating_sub(start)..picture.end - start)
                    .collect();
                print::page_end(
                    &pixels[lead * row_bytes..],
                    dots_wide as usize,
                    page_rows,
                    gap,
                    &on_page,
                )
            };
            let picture = prev_pdf::engine::Bitmap {
                width: dots_wide,
                height: end as u32,
                pixels: pixels[lead * row_bytes..(lead + end) * row_bytes].to_vec(),
            };
            let page_top = paper.height - print::MARGIN;
            let tall = end as f32 / scale * print::POINTS_PER_PIXEL;
            printout.add(print::Page {
                picture,
                size: paper,
                place: prev_pdf::geometry::Rect::new(
                    print::MARGIN,
                    page_top - tall,
                    paper.width - print::MARGIN,
                    page_top,
                ),
            });
            top += lead + end;
        }
        // Text is drawn from paragraphs the interface owns, so it lives
        // until the last page is taken.
        drop(ui);
        Ok(printout)
    }

    /// Draws the document into a picture and saves it at `target`.
    fn export_to(&mut self, target: PathBuf) -> Task<Message> {
        let Some(choice) = self.export.clone() else {
            return Task::none();
        };
        let Some(format) = crate::image::editor::format_for_choice(&choice.format, &choice.quality)
        else {
            return Task::none();
        };
        let frame = match self.draw_picture(picture_scale(&choice.size)) {
            Ok(frame) => frame,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let original = self.path.clone();
        Task::perform(
            crate::image::editor::spawn(move || {
                crate::image::editor::export(&original, &frame, &target, format).map(|()| target)
            }),
            |result| {
                Message::Exported(result.unwrap_or_else(|_| Err(crate::fl!("export-stopped"))))
            },
        )
    }

    fn draw_picture(&self, scale: f32) -> Result<prev_image::decode::Frame, String> {
        use iced::advanced::renderer::Headless;
        let failed = || crate::fl!("markdown-draw-failed");
        let theme = self.theme.borrow().clone().ok_or_else(failed)?;
        let mut renderer = picture_renderer().ok_or_else(failed)?;
        let height = self.measure().ok_or_else(failed)?;
        let width = MAX_WIDTH * self.zoom();
        let scale = fitting_scale(height, scale);
        let bounds = iced::Size::new(width, height);
        let mut ui = iced_runtime::UserInterface::build(
            self.picture_page(&theme),
            bounds,
            iced_runtime::user_interface::Cache::default(),
            &mut renderer,
        );
        let scheme = ui::Scheme::of(&theme);
        ui.draw(
            &mut renderer,
            &theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            iced::mouse::Cursor::Unavailable,
        );
        let size = iced::Size::new(
            (width * scale).round() as u32,
            (height * scale).round() as u32,
        );
        // Text is drawn from paragraphs the interface owns, so it must still
        // be alive when the picture is taken.
        let pixels = renderer.screenshot(size, scale, scheme.surface);
        drop(ui);
        Ok(prev_image::decode::Frame {
            width: size.width,
            height: size.height,
            pixels,
            delay: Duration::ZERO,
        })
    }

    /// The rendered document, with the matches of `query` marked.
    fn rendered<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a Cell<usize>,
    ) -> Element<'a, Message> {
        let scheme = ui::Scheme::of(theme);
        let viewer = Viewer {
            images: &self.images,
            finder: find::Finder::new(
                query,
                self.current,
                found,
                ui::faded(scheme.tertiary, 0.35),
                ui::faded(scheme.primary, 0.6),
            ),
            highlights: &self.highlights,
            dark: scheme.dark,
            zoom: self.zoom(),
        };
        markdown::view_with(&self.items, settings(theme, SIZES[self.size]), &viewer)
    }

    fn document(&self, theme: &Theme) -> Element<'_, Message> {
        *self.theme.borrow_mut() = Some(theme.clone());
        let zoom = self.zoom();
        let document = links::pointing(self.rendered(theme, &self.query, &self.found));
        let top = 32.0 + component::floating_room(true);
        let width = if self.full_width {
            f32::INFINITY
        } else {
            MAX_WIDTH * zoom
        };
        let page = container(document).max_width(width).padding(Padding {
            top,
            right: 40.0,
            bottom: 32.0,
            left: 40.0,
        });
        container(
            component::scroll(container(page).center_x(Fill))
                .id(self.scroll_id.clone())
                .width(Fill)
                .height(Fill),
        )
        .style(style::surface)
        .into()
    }

    fn toolbar(&self) -> Element<'_, Message> {
        let _fixed = crate::ui::dir::fixed();
        let found = self.found.get();
        let matches = if self.query.trim().is_empty() {
            String::new()
        } else if found == 0 {
            crate::fl!("markdown-not-found")
        } else {
            crate::fl!(
                "markdown-match",
                current = (self.current.map_or(0, |current| current.min(found - 1) + 1)),
                total = found
            )
        };
        let has_matches = found > 0;
        let search = ui::reading::document_search(
            text_input(&crate::fl!("markdown-search"), &self.query)
                .align_x(crate::ui::dir::input_align(&self.query))
                .id(self.search_id.clone())
                .on_input(Message::SearchChanged)
                .on_submit(Message::NextMatch),
            vec![
                ui::styled(matches, Type::LabelMedium)
                    .style(|theme| {
                        #[cfg(target_os = "macos")]
                        {
                            text::Style {
                                color: Some(ui::reading::field_hint(theme)),
                            }
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            style::on_surface_variant(theme)
                        }
                    })
                    .wrapping(text::Wrapping::None)
                    .into(),
                ui::icon_button(Icon::KeyboardArrowUp)
                    .size(button::Size::ExtraSmall)
                    .on_press_maybe(has_matches.then_some(Message::PreviousMatch))
                    .into(),
                ui::icon_button(Icon::KeyboardArrowDown)
                    .size(button::Size::ExtraSmall)
                    .on_press_maybe(has_matches.then_some(Message::NextMatch))
                    .into(),
            ],
            SEARCH_WIDTH,
            self.query.trim().is_empty(),
        );
        let zoom = self.zoom();
        let bar = crate::row![
            ui::open_file(Message::Open),
            component::toolbar_divider(),
            component::group([
                component::tool(
                    Icon::ZoomOut,
                    crate::fl!("markdown-smaller-text"),
                    (self.size > 0).then_some(Message::ZoomOut),
                ),
                ui::styled(
                    crate::fl!("markdown-zoom", percent = ((zoom * 100.0).round() as i64)),
                    Type::LabelLarge
                )
                .width(48)
                .align_x(Center)
                .into(),
                component::tool(
                    Icon::ZoomIn,
                    crate::fl!("markdown-larger-text"),
                    (self.size + 1 < SIZES.len()).then_some(Message::ZoomIn),
                ),
            ]),
            component::group([
                // Lit while the text keeps to its reading width, as it
                // does at first. The icon stays filled, a column with
                // margins; its outline reads as three columns.
                component::tip(
                    ui::icon_button(Icon::WidthNormal)
                        .always_filled()
                        .selected(!self.full_width)
                        .on_press(Message::ToggleFullWidth),
                    crate::fl!("markdown-limit-width"),
                ),
                component::toggle_tool(
                    Icon::OneToOne,
                    crate::fl!("markdown-actual-size"),
                    self.size == NORMAL_SIZE,
                    Message::ActualSize,
                ),
            ]),
            iced::widget::space::horizontal(),
            search,
            component::toolbar_divider(),
            // The assistant sits beside the inspector, as in PDF and image
            // windows, where it comes before the markup button.
            component::group([
                ui::reading::document_tool(
                    Icon::Info,
                    crate::fl!("markdown-inspector"),
                    self.inspector,
                    Some(Message::ToggleInspector),
                ),
                ui::reading::document_tool(
                    Icon::SmartToy,
                    crate::fl!("assistant-title"),
                    self.assistant_shown,
                    Some({
                        #[cfg(target_os = "macos")]
                        {
                            Message::OpenReadingAssistant
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            Message::ToggleAssistant
                        }
                    }),
                ),
            ]),
            ui::export::menu(
                crate::fl!("markdown-export"),
                (!self.items.is_empty()).then_some(Message::Export),
                (!self.items.is_empty()).then_some(Message::Print),
                self.export_menu,
                Message::ExportMenu,
            ),
            component::group([
                component::floating_bars_toggle(Message::ToggleFloatingBars),
                component::tool(
                    Icon::Settings,
                    crate::fl!("markdown-settings"),
                    Some(Message::OpenSettings)
                ),
            ]),
        ]
        .push(ui::window_buttons(
            self.fullscreen,
            Message::ToggleFullscreen,
            Message::CloseWindow,
        ))
        .spacing(8)
        .align_y(Center);
        ui::reading::document_toolbar(bar)
    }

    fn inspector_view(&self) -> Element<'_, Message> {
        let (words, lines) = self.counts;
        info::sections_view(vec![
            (crate::fl!("markdown-file"), info::file_facts(&self.path)),
            (
                crate::fl!("markdown-document"),
                vec![
                    (crate::fl!("markdown-words"), words.to_string()),
                    (crate::fl!("markdown-lines"), lines.to_string()),
                    (
                        crate::fl!("markdown-pictures"),
                        self.images_requested.len().to_string(),
                    ),
                ],
            ),
        ])
    }
}

/// Markdown in the M3 type and color roles, at `size`.
fn settings(theme: &Theme, size: f32) -> markdown::Settings {
    let scheme = ui::Scheme::of(theme);
    let style = markdown::Style {
        font: ui::font::TEXT,
        inline_code_highlight: iced::advanced::text::Highlight {
            background: scheme.surface_container_highest.into(),
            border: iced::border::rounded(ui::shape::EXTRA_SMALL),
        },
        inline_code_color: scheme.on_surface,
        link_color: scheme.primary,
        ..markdown::Style::from(theme)
    };
    markdown::Settings::with_text_size(size, style)
}

fn picture_scale(choice: &str) -> f32 {
    PICTURE_SIZES
        .iter()
        .find(|(id, ..)| *id == choice)
        .map_or(1.0, |(.., scale)| *scale)
}

/// `scale`, or less, so a picture `height` points tall fits the longest
/// side a picture may have.
fn fitting_scale(height: f32, scale: f32) -> f32 {
    if height * scale > PICTURE_SIDE {
        PICTURE_SIDE / height
    } else {
        scale
    }
}

/// Where the document's pictures are, as their tops and bottoms.
struct Pictures(Vec<(f32, f32)>);

impl iced::advanced::widget::Operation for Pictures {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: iced::Rectangle) {
        if id == Some(&PICTURE) {
            self.0.push((bounds.y, bounds.y + bounds.height));
        }
    }
}

/// How tall `page` is, laid out `width` wide.
fn laid_out_height(page: &mut Element<'_, Message>, renderer: &iced::Renderer, width: f32) -> f32 {
    let mut tree = iced::advanced::widget::Tree::new(&*page);
    let node = page.as_widget_mut().layout(
        &mut tree,
        renderer,
        &iced::advanced::layout::Limits::new(
            iced::Size::ZERO,
            iced::Size::new(width, f32::INFINITY),
        ),
    );
    node.size().height.ceil()
}

/// A renderer that draws on the CPU, into pictures rather than a window.
fn picture_renderer() -> Option<iced::Renderer> {
    use iced::advanced::renderer::Headless;
    iced::futures::executor::block_on(iced::Renderer::new(
        ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
}

struct Viewer<'a> {
    images: &'a HashMap<String, Picture>,
    finder: find::Finder<'a>,
    highlights: &'a code::Highlights,
    dark: bool,
    zoom: f32,
}

impl Viewer<'_> {
    /// Text with its matches marked, wrapped so the current match can be
    /// scrolled to.
    fn text<'b>(
        &self,
        spans: &[text::Span<'static, markdown::Uri>],
        size: iced::Pixels,
    ) -> Element<'b, Message> {
        let (spans, current) = self.finder.mark(spans);
        let text = rich_text(spans)
            .size(size)
            .on_link_click(Message::LinkClicked);
        if current {
            find::current(text)
        } else {
            text.into()
        }
    }
}

impl<'a> markdown::Viewer<'a, Message> for Viewer<'a> {
    fn on_link_click(url: markdown::Uri) -> Message {
        Message::LinkClicked(url)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        text: &'a markdown::Text,
        index: usize,
    ) -> Element<'a, Message> {
        use markdown::HeadingLevel::{H1, H2, H3, H4, H5, H6};
        let size = match level {
            H1 => settings.h1_size,
            H2 => settings.h2_size,
            H3 => settings.h3_size,
            H4 => settings.h4_size,
            H5 => settings.h5_size,
            H6 => settings.h6_size,
        };
        let top = if index > 0 {
            settings.text_size.0 / 2.0
        } else {
            0.0
        };
        container(self.text(&text.spans(settings.style), size))
            .padding(padding::top(top))
            .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        text: &markdown::Text,
    ) -> Element<'a, Message> {
        self.text(&text.spans(settings.style), settings.text_size)
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let font = settings.style.code_block_font;
        let lines = self.highlights.lines(language, code, self.dark);
        // The document's own lines, never mirrored.
        let lines = column(lines.iter().map(|line| {
            let (spans, current) = self.finder.mark(line);
            let text = rich_text(spans)
                .font(font)
                .size(settings.code_size)
                .on_link_click(Message::LinkClicked);
            if current {
                find::current(text)
            } else {
                text.into()
            }
        }));
        container(
            scrollable(container(lines).padding(settings.code_size)).direction(
                scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default()
                        .width(settings.code_size / 2)
                        .scroller_width(settings.code_size / 2),
                ),
            ),
        )
        .width(Fill)
        .padding(settings.code_size / 4)
        .style(style::code_block)
        .into()
    }

    fn image(
        &self,
        settings: markdown::Settings,
        url: &'a markdown::Uri,
        _title: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, Message> {
        match self.images.get(url) {
            // At its own size, grown with the text, and no wider than the
            // page.
            Some(picture) => container(
                image(picture.handle.clone())
                    .content_fit(iced::ContentFit::ScaleDown)
                    .width(Fill),
            )
            .id(PICTURE)
            .max_width(picture.width * self.zoom)
            .into(),
            None => {
                container(rich_text(alt.spans(settings.style)).on_link_click(Message::LinkClicked))
                    .padding(settings.spacing.0)
                    .into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{Key, Modifiers};

    #[test]
    fn local_targets_resolve_against_the_document() {
        let document = Path::new("/notes/readme.md");
        assert_eq!(
            local_target(document, "images/a.png"),
            Some(PathBuf::from("/notes/images/a.png"))
        );
        assert_eq!(
            local_target(document, "other.md#section"),
            Some(PathBuf::from("/notes/other.md"))
        );
        assert_eq!(
            local_target(document, "file:///tmp/x.md"),
            Some(PathBuf::from("/tmp/x.md"))
        );
        assert_eq!(local_target(document, "https://example.org/a.png"), None);
        assert_eq!(local_target(document, "mailto:someone@example.org"), None);
        assert_eq!(local_target(document, "#heading"), None);
    }

    #[test]
    fn tall_pictures_scale_down_to_fit() {
        assert_eq!(fitting_scale(1000.0, 2.0), 2.0);
        assert_eq!(fitting_scale(16383.0, 2.0), 1.0);
        assert!(fitting_scale(40000.0, 1.0) * 40000.0 <= PICTURE_SIDE);
    }

    #[test]
    fn finds_nested_images() {
        let source = "![one](a.png)\n\n> ![two](b.png)\n\n- item\n\n  ![three](c.svg)\n";
        let items: Vec<markdown::Item> = markdown::parse(source).collect();
        let mut urls = Vec::new();
        image_urls(&items, &mut urls);
        assert_eq!(urls, ["a.png", "b.png", "c.svg"]);
    }

    #[test]
    fn links_show_the_pointing_hand() {
        use iced::advanced::clipboard;
        use iced::{Event, Point, Size, mouse};
        use iced_runtime::user_interface::{self, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("links.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok(
            "[a link to somewhere](https://example.org) and plain text after it\n".into(),
        )));
        let mut renderer = picture_renderer().unwrap();
        let theme = Theme::Light;
        let size = Size::new(800.0, 400.0);
        let mut ui = UserInterface::build(
            window.document(&theme),
            size,
            user_interface::Cache::default(),
            &mut renderer,
        );
        // The pointer sweeps over the top of the page, where the text is.
        let mut seen = Vec::new();
        for y in (0..240).step_by(3) {
            for x in (0..800).step_by(10) {
                let position = Point::new(x as f32, y as f32);
                let (state, _) = ui.update(
                    &[Event::Mouse(mouse::Event::CursorMoved { position })],
                    mouse::Cursor::Available(position),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut Vec::new(),
                );
                if let user_interface::State::Updated {
                    mouse_interaction, ..
                } = state
                {
                    seen.push(mouse_interaction);
                }
            }
        }
        assert!(seen.contains(&mouse::Interaction::Alias), "{seen:?}");
        assert!(
            seen.contains(&mouse::Interaction::Text) || seen.contains(&mouse::Interaction::None)
        );
        assert!(!seen.contains(&mouse::Interaction::Pointer));
    }

    #[test]
    fn find_chooses_the_search_so_far() {
        use iced::advanced::clipboard;
        use iced::futures::{StreamExt, executor::block_on};
        use iced::keyboard::{self, key};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{self, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok("Some notes about insulin.\n".into())));
        let _ = window.update(Message::SearchChanged("glucose".into()));
        let mut renderer = picture_renderer().unwrap();
        let theme = Theme::Light;
        let task = window.shortcut(Action::Find).unwrap();
        let mut ui = UserInterface::build(
            window.view(&theme),
            Size::new(900.0, 600.0),
            user_interface::Cache::default(),
            &mut renderer,
        );
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Widget(mut operation) = action {
                ui.operate(&renderer, operation.as_mut());
                let _ = operation.finish();
            }
        }
        let typed = Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("x".into()),
            modified_key: Key::Character("x".into()),
            physical_key: key::Physical::Code(key::Code::KeyX),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: Some("x".into()),
            repeat: false,
        });
        let mut messages = Vec::new();
        let _ = ui.update(
            &[typed],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::SearchChanged(query) if query == "x")),
            "{messages:?}"
        );
    }
}
