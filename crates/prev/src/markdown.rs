//! A window rendering a Markdown file, reloading when the file changes,
//! with a toolbar for the text size, search and the inspector like the
//! other windows have.

mod chrome;
mod code;
mod find;
mod links;
mod position;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::futures::channel::{mpsc, oneshot};
use iced::widget::image::Handle;
use iced::widget::{
    Id, column, container, image, markdown, operation, rich_text, scrollable, text,
};
use iced::{Element, Fill, Padding, Task, Theme, padding};

use crate::filetype::{self, FileKind};
use crate::info;
use crate::shortcuts::Action;
use crate::ui::reading::{self as bar, document as chrome_style};
use crate::ui::resize::{Drag, Width};
use crate::ui::{self, Icon, component, style};
use crate::{dialog, portal, print};

const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Widest the text runs at the normal size; it grows with the text.
const MAX_WIDTH: f32 = 680.0;
const SIZES: &[u8] = &[10, 12, 13, 14, 15, 16, 18, 20, 24, 28, 32, 40];
const NORMAL_SIZE: u8 = 16;

fn step_size(size: u8, larger: bool) -> u8 {
    if larger {
        SIZES.iter().copied().find(|&step| step > size)
    } else {
        SIZES.iter().rev().copied().find(|&step| step < size)
    }
    .unwrap_or(size)
}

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
    TextSizeBegin,
    TextSizeInput(String),
    TextSizeCommit,
    TextSizeCancel,
    More(bool),
    Outline,
    JumpTo(usize),
    Scrolled(scrollable::Viewport),
    Measured(position::Geometry),
    Restore(position::Geometry, position::Anchor),
    FocusSearch,
    DismissSearch,
    Name(bool),
    #[cfg(target_os = "macos")]
    RenameInput(String),
    #[cfg(target_os = "macos")]
    Rename,
    #[cfg(target_os = "macos")]
    Renamed(prev_pdf::worker::RenameMove),
    #[cfg(target_os = "macos")]
    RevealFile,
    #[cfg(target_os = "macos")]
    Share,
    #[cfg(target_os = "macos")]
    BarPressed,
    CopySource,
    CopyBlock(String),
    HoverCode(Option<usize>),
    Copied(u64),
    Context(Option<iced::Point>),
    LinkContext(String),
    CodeContext(String),
    LinkHovered(usize, Option<String>),
    CopyLink(String),
    TextSelected(Option<chrome::Selection>),
    CopySelected,
    #[cfg(target_os = "macos")]
    LookUpSelected,
    #[cfg(target_os = "macos")]
    LookUpWord(String),
    Tips(bool),
    /// Lets the text fill the window instead of keeping to its reading
    /// width, or back.
    ToggleFullWidth,
    SearchChanged(String),
    NextMatch,
    PreviousMatch,
    SearchReturn {
        previous: bool,
    },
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
    font_size: u8,
    source: String,
    chrome: chrome::State,
    blocks: Vec<Id>,
    geometry: position::Geometry,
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

fn file_signature(path: &Path) -> Option<prev_store::atomic::FileIdentity> {
    prev_store::atomic::FileIdentity::of_path(path).ok()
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
            font_size: NORMAL_SIZE,
            source: String::new(),
            chrome: chrome::State::default(),
            blocks: Vec::new(),
            geometry: position::Geometry::default(),
            query: String::new(),
            current: None,
            found: Cell::new(0),
            highlights: code::Highlights::default(),
            inspector: false,
            inspector_width: component::SIDE_SHEET_RESIZE,
            full_width: false,
            assistant_shown: false,
            fullscreen: false,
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

    pub fn set_pointer_inside(&mut self, _inside: bool) {}

    pub fn set_reading_preferences(&mut self, size: u8, full: bool) {
        self.font_size = size.clamp(10, 40);
        self.full_width = full;
    }

    pub fn reading_preferences(&self) -> (u8, bool) {
        (self.font_size, self.full_width)
    }

    pub fn leave_tab(&mut self) -> Task<Message> {
        self.chrome.more = false;
        self.chrome.name = None;
        self.chrome.search = false;
        self.chrome.outline_overlay = false;
        self.set_font(self.chrome.valid_size(self.font_size))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn zoom(&self) -> f32 {
        f32::from(self.font_size) / f32::from(NORMAL_SIZE)
    }

    fn set_font(&mut self, size: u8) -> Task<Message> {
        self.chrome.font_draft = None;
        if self.font_size == size {
            return Task::none();
        }
        let anchor = self.geometry.anchor();
        self.font_size = size;
        self.restore(anchor)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            #[cfg(target_os = "macos")]
            Message::OpenReadingAssistant => Task::none(),
            Message::Loaded(Ok(source)) => {
                let anchor = self.geometry.anchor();
                let old = anchor.block.and_then(|(index, _)| self.item_key(index));
                self.items = markdown::parse(&source).collect();
                self.blocks.resize_with(self.items.len(), Id::unique);
                self.source = source;
                self.chrome.selection = None;
                self.chrome.hovered_link = None;
                let anchor = anchor.after_reload(old.as_deref(), |i| self.item_key(i));
                self.counts = (
                    self.source.split_whitespace().count(),
                    self.source.lines().count(),
                );
                self.error = None;
                self.highlights.clear();
                let mut urls = Vec::new();
                image_urls(&self.items, &mut urls);
                // A reload may change images, so load them all again.
                self.images_requested.clear();
                let restore = self.restore(anchor);
                Task::batch(
                    urls.into_iter()
                        .map(|url| self.request_image(url))
                        .chain([restore]),
                )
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
            Message::LinkClicked(url) => {
                self.chrome.context = None;
                match local_target(&self.path, &url) {
                    Some(path) => {
                        self.effects.push(Effect::OpenPath(path));
                        Task::none()
                    }
                    None if url.starts_with('#') => Task::none(),
                    None => Task::perform(portal::open_uri(url), Message::UriOpened),
                }
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::UriOpened(result) => {
                self.notice = result.err();
                Task::none()
            }
            Message::ZoomIn => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, true))
            }
            Message::ZoomOut => {
                self.chrome.context = None;
                self.set_font(step_size(self.font_size, false))
            }
            Message::ToggleFullWidth => {
                let anchor = self.geometry.anchor();
                self.full_width = !self.full_width;
                self.restore(anchor)
            }
            Message::ActualSize => {
                self.chrome.context = None;
                self.set_font(NORMAL_SIZE)
            }
            Message::TextSizeBegin
            | Message::TextSizeInput(_)
            | Message::TextSizeCommit
            | Message::TextSizeCancel
            | Message::More(_)
            | Message::Outline
            | Message::JumpTo(_)
            | Message::Scrolled(_)
            | Message::Measured(_)
            | Message::Restore(_, _)
            | Message::FocusSearch
            | Message::DismissSearch
            | Message::Name(_)
            | Message::CopySource
            | Message::CopyBlock(_)
            | Message::HoverCode(_)
            | Message::Copied(_)
            | Message::Context(_)
            | Message::LinkContext(_)
            | Message::CodeContext(_)
            | Message::LinkHovered(_, _)
            | Message::CopyLink(_)
            | Message::TextSelected(_)
            | Message::CopySelected
            | Message::Tips(_) => self.update_chrome(message),
            #[cfg(target_os = "macos")]
            Message::LookUpSelected => self.look_up_selected(),
            #[cfg(target_os = "macos")]
            Message::LookUpWord(word) => self.look_up_word(&word),
            #[cfg(target_os = "macos")]
            Message::RenameInput(_)
            | Message::Rename
            | Message::Renamed(_)
            | Message::RevealFile => self.update_name(message),
            #[cfg(target_os = "macos")]
            Message::Share => {
                self.chrome.context = None;
                self.chrome.more = false;
                Task::none()
            }
            #[cfg(target_os = "macos")]
            Message::BarPressed => Task::none(),
            Message::SearchChanged(query) => {
                self.current = (!query.trim().is_empty()).then_some(0);
                self.query = query;
                self.reveal()
            }
            Message::NextMatch => self.step_match(1),
            Message::PreviousMatch => self.step_match(-1),
            Message::SearchReturn { previous } => {
                if self.search_accepts_return() {
                    self.step_match(if previous { -1 } else { 1 })
                } else {
                    Task::none()
                }
            }
            Message::Reveal(Some(y)) => operation::scroll_to(
                self.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: 0.0, y },
            ),
            Message::Reveal(None) => Task::none(),
            Message::ToggleInspector => {
                self.chrome.more = false;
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
                self.chrome.more = false;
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
            Message::Print => {
                self.chrome.more = false;
                self.chrome.context = None;
                self.print()
            }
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

    pub fn dismiss_overflow(&mut self) {
        self.chrome.more = false;
        self.chrome.context = None;
    }

    pub fn context_open(&self) -> bool {
        self.chrome.context.is_some()
    }

    pub fn tips_open(&self) -> bool {
        self.chrome.tips
    }

    pub fn has_headings(&self) -> bool {
        self.headings().next().is_some()
    }

    pub fn has_content(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn shortcut(&mut self, action: Action) -> Option<Task<Message>> {
        let task = match action {
            Action::ZoomIn => self.update(Message::ZoomIn),
            Action::ZoomOut => self.update(Message::ZoomOut),
            Action::ActualSize | Action::ZoomToFit => self.update(Message::ActualSize),
            // The search so far chosen, so typing replaces it.
            Action::Find => self.update(Message::FocusSearch),
            Action::Copy if self.chrome.selection.is_some() => self.update(Message::CopySelected),
            Action::FindNext => self.update(Message::NextMatch),
            Action::FindPrevious => self.update(Message::PreviousMatch),
            Action::HideSidebar => self.hide_outline(),
            Action::Contents if self.has_headings() => self.update(Message::Outline),
            Action::Inspector => self.update(Message::ToggleInspector),
            #[cfg(target_os = "macos")]
            Action::Rename => self.update(Message::Name(true)),
            #[cfg(target_os = "macos")]
            Action::RevealInFinder => self.update(Message::RevealFile),
            Action::Tips => self.update(Message::Tips(true)),
            Action::Export => self.update(Message::Export),
            Action::Print => self.update(Message::Print),
            Action::Escape if self.chrome.tips => self.update(Message::Tips(false)),
            Action::Escape if self.export_open() => self.update(Message::ExportCancel),
            Action::Escape if self.inspector => {
                self.inspector = false;
                Task::none()
            }
            Action::Escape if self.chrome.font_draft.is_some() => {
                self.update(Message::TextSizeCancel)
            }
            Action::Escape if self.chrome.outline_overlay => self.update(Message::Outline),
            Action::Escape if self.chrome.search || !self.query.is_empty() => {
                self.update(Message::DismissSearch)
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
        true
    }

    pub fn view(&self, theme: &Theme) -> Element<'_, Message> {
        self.view_with(theme, None, None, 1040.)
    }

    pub fn view_with<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        let inspector_width = self.inspector_width.value.min(width * 0.55);
        let body_width = if self.inspector {
            width - inspector_width
        } else {
            width
        };
        let body: Element<'_, Message> = match &self.error {
            Some(error) => container(component::empty_state(
                Icon::Error,
                crate::fl!("markdown-read-failed"),
                error.as_str(),
            ))
            .width(Fill)
            .height(Fill)
            .style(bar::paper)
            .into(),
            None => self.document(theme, body_width),
        };
        let body = self.with_outline(body, body_width);
        let mut contents = iced::widget::row![body].height(Fill);
        if self.inspector {
            contents = contents.push(chrome_style::sheet(
                crate::fl!("markdown-inspector"),
                self.inspector_view(),
                inspector_width,
                Message::ToggleInspector,
                Message::InspectorResized,
            ));
        }
        if let Some(side) = side {
            contents = contents.push(side);
        }
        let bar = self.toolbar(width, strip.is_some());
        let mut window = iced::widget::column![bar];
        if let Some(strip) = strip {
            window = window.push(strip);
        }
        let page = container(window.push(contents))
            .width(Fill)
            .height(Fill)
            .style(bar::paper);
        let page: Element<'_, Message> = match &self.notice {
            Some(notice) => component::snackbar(page, notice, Message::DismissNotice),
            None => page.into(),
        };
        let page = self.with_tips(page);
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
        container(self.rendered(
            theme,
            "",
            &self.picture_found,
            MAX_WIDTH * self.zoom() - 80.,
        ))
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
        container(self.rendered(theme, "", &self.picture_found, width))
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
        width: f32,
    ) -> Element<'a, Message> {
        let scheme = ui::Scheme::of(theme);
        let interactive = std::ptr::eq(found, &self.found);
        let viewer = Viewer {
            images: &self.images,
            finder: find::Finder::new(
                query,
                self.current,
                found,
                bar::search_match(theme, false),
                bar::search_match(theme, true),
            ),
            highlights: &self.highlights,
            dark: scheme.dark,
            zoom: self.zoom(),
            foreground: reading_text(theme),
            title: bar::title(theme),
            table_width: width,
            table_header: false,
            match_ink: bar::search_match_ink(theme),
            code_hover: interactive.then_some(self.chrome.hover_code).flatten(),
            copied: interactive && self.chrome.copied_code,
            code_index: std::rc::Rc::new(Cell::new(0)),
            text_index: std::rc::Rc::new(Cell::new(0)),
            selected: interactive
                .then_some(self.chrome.selection.as_ref())
                .flatten(),
            hovered_link: interactive
                .then_some(self.chrome.hovered_link.as_ref())
                .flatten(),
            selection_fill: bar::selection_fill(theme),
            interactive,
        };
        let preferences = settings(theme, f32::from(self.font_size));
        if std::ptr::eq(found, &self.found) {
            column(
                self.items
                    .iter()
                    .zip(&self.blocks)
                    .enumerate()
                    .map(|(i, (item, id))| {
                        container(markdown::item(&viewer, preferences, item, i))
                            .id(id.clone())
                            .width(Fill)
                            .into()
                    }),
            )
            .spacing(preferences.spacing.0)
            .into()
        } else {
            markdown::view_with(&self.items, preferences, &viewer)
        }
    }

    fn document(&self, theme: &Theme, viewport_width: f32) -> Element<'_, Message> {
        *self.theme.borrow_mut() = Some(theme.clone());
        let zoom = self.zoom();
        let side = if viewport_width < 600. { 24. } else { 40. };
        let available = (self.reading_page_width(viewport_width) - 2. * side).max(160.);
        let width = if self.full_width {
            available
        } else {
            available.min(MAX_WIDTH * zoom)
        };
        let document = self.rendered(theme, &self.query, &self.found, width);
        let page = container(container(document).max_width(width).width(Fill)).padding(Padding {
            top: 28.,
            right: side,
            bottom: 32.,
            left: side,
        });
        let article = container(
            component::scroll(container(page).center_x(Fill))
                .id(self.scroll_id.clone())
                .on_scroll(Message::Scrolled)
                .width(Fill)
                .height(Fill),
        )
        .style(|t| bar::reading_page(t).color(reading_text(t)));
        self.with_context(article.into())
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
                        crate::fl!("reading-characters"),
                        self.source.chars().count().to_string(),
                    ),
                    (
                        crate::fl!("reading-headings"),
                        self.items
                            .iter()
                            .filter(|item| matches!(item, markdown::Item::Heading(..)))
                            .count()
                            .to_string(),
                    ),
                    (
                        crate::fl!("markdown-pictures"),
                        self.images_requested.len().to_string(),
                    ),
                ],
            ),
        ])
    }
}

/// Crisp reading text balanced for long sessions on both Light and Dark paper.
fn reading_text(theme: &Theme) -> iced::Color {
    bar::tone(theme, 0x2e3238, 0xe1e3e8)
}

/// Reading background for code examples, inline and fenced.
fn code_fill(theme: &Theme) -> iced::Color {
    bar::tone(theme, 0xeceef0, 0x2b2d31)
}

/// Text in code without a language-specific highlight.
fn code_text(theme: &Theme) -> iced::Color {
    bar::tone(theme, 0x2e3238, 0xe1e3e8)
}

fn settings(theme: &Theme, size: f32) -> markdown::Settings {
    let style = markdown::Style {
        font: ui::font::TEXT,
        inline_code_highlight: iced::advanced::text::Highlight {
            background: code_fill(theme).into(),
            border: iced::border::rounded(4),
        },
        inline_code_color: code_text(theme),
        link_color: chrome_style::link(theme),
        ..markdown::Style::from(theme)
    };
    let zoom = size / 16.;
    let base = iced::Pixels(size);
    markdown::Settings {
        text_size: base,
        h1_size: iced::Pixels(30. * zoom),
        h2_size: iced::Pixels(22. * zoom),
        h3_size: iced::Pixels(17. * zoom),
        h4_size: base,
        h5_size: base,
        h6_size: base,
        code_size: iced::Pixels(13.5 * zoom),
        spacing: iced::Pixels(12. * zoom),
        style,
    }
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
    foreground: iced::Color,
    title: iced::Color,
    table_width: f32,
    table_header: bool,
    match_ink: iced::Color,
    code_index: std::rc::Rc<Cell<usize>>,
    text_index: std::rc::Rc<Cell<usize>>,
    selected: Option<&'a chrome::Selection>,
    hovered_link: Option<&'a (usize, String)>,
    selection_fill: iced::Color,
    code_hover: Option<usize>,
    copied: bool,
    interactive: bool,
}

impl<'a> Viewer<'a> {
    fn nested(&self) -> Viewer<'a> {
        Viewer {
            images: self.images,
            finder: self.finder.clone(),
            highlights: self.highlights,
            dark: self.dark,
            zoom: self.zoom,
            foreground: self.foreground,
            title: self.title,
            table_width: self.table_width,
            table_header: self.table_header,
            match_ink: self.match_ink,
            code_index: self.code_index.clone(),
            text_index: self.text_index.clone(),
            selected: self.selected,
            hovered_link: self.hovered_link,
            selection_fill: self.selection_fill,
            code_hover: self.code_hover,
            copied: self.copied,
            interactive: self.interactive,
        }
    }

    /// Text with its matches marked, wrapped so the current match can be
    /// scrolled to.
    fn text<'b>(
        &self,
        spans: &[text::Span<'static, markdown::Uri>],
        size: iced::Pixels,
        weight: Option<iced::font::Weight>,
    ) -> Element<'b, Message> {
        let (mut spans, current) = self.finder.mark(spans);
        let block = self.text_index.get();
        self.text_index.set(block + 1);
        for span in &mut spans {
            if self.finder.current_highlight(span) {
                span.color = Some(self.match_ink);
            } else if span.color.is_none() {
                span.color = Some(self.foreground);
            }
            if let Some(weight) = weight {
                let font = span.font.unwrap_or(ui::font::TEXT);
                span.font = Some(iced::Font { weight, ..font });
            }
        }
        let plain: String = if self.interactive {
            spans.iter().map(|span| span.text.as_ref()).collect()
        } else {
            String::new()
        };
        if let Some(selected) = self.selected.filter(|selected| selected.block == block) {
            spans = chrome::highlight_selection(spans, &selected.range, self.selection_fill);
        }
        let text = rich_text(spans)
            .size(size)
            .line_height(text::LineHeight::Relative(1.6))
            .on_link_click(Message::LinkClicked);
        let hovered = self.hovered_link.filter(|(i, _)| *i == block);
        let text = if self.interactive {
            let text = text
                .on_link_context(Message::LinkContext)
                .on_link_hover(hovered.is_some(), move |link| {
                    Message::LinkHovered(block, link)
                });
            #[cfg(target_os = "macos")]
            let text = if self.selected.is_none() && !plain.contains(char::from(10)) {
                let word_at = plain.clone();
                text.on_text_hit(chrome::lookup_event, move |offset| {
                    Message::LookUpWord(chrome::word_at(&word_at, offset).to_owned())
                })
            } else {
                text
            };
            if plain.contains(char::from(10)) {
                text
            } else {
                text.on_selection(move |range| {
                    Message::TextSelected(
                        plain
                            .get(range.clone())
                            .filter(|text| !text.is_empty())
                            .map(|text| chrome::Selection {
                                block,
                                range,
                                text: text.to_owned(),
                            }),
                    )
                })
            }
        } else {
            text
        };
        let text = links::pointing(text);
        let text = if let Some((_, url)) = hovered {
            bar::hover(text, url.clone())
        } else {
            text
        };
        if current { find::current(text) } else { text }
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
        let (top, bottom, weight) = match level {
            H1 => (0., 12., iced::font::Weight::Bold),
            H2 => (22., 8., iced::font::Weight::Semibold),
            _ => (18., 6., iced::font::Weight::Semibold),
        };
        let top = if index == 0 {
            0.
        } else {
            (top * self.zoom - settings.spacing.0).max(0.)
        };
        let heading = Self {
            foreground: self.title,
            ..self.nested()
        };
        container(heading.text(&text.spans(settings.style), size, Some(weight)))
            .padding(
                iced::Padding::default()
                    .top(top)
                    .bottom((bottom * self.zoom - settings.spacing.0).max(0.)),
            )
            .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        text: &markdown::Text,
    ) -> Element<'a, Message> {
        self.text(
            &text.spans(settings.style),
            settings.text_size,
            self.table_header.then_some(iced::font::Weight::Semibold),
        )
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        use iced::widget::{button, mouse_area, row, space, stack};
        let font = settings.style.code_block_font;
        let index = self.code_index.get();
        self.code_index.set(index + 1);
        let lines = self.highlights.lines(language, code, self.dark);
        let lines = column(lines.iter().map(|line| {
            let (mut spans, current) = self.finder.mark(line);
            for span in &mut spans {
                if self.finder.current_highlight(span) {
                    span.color = Some(self.match_ink);
                }
            }
            let text = rich_text(spans)
                .font(font)
                .size(settings.code_size)
                .line_height(text::LineHeight::Relative(1.6))
                .style(|theme| iced::widget::text::Style {
                    color: Some(code_text(theme)),
                })
                .on_link_click(Message::LinkClicked);
            if current {
                find::current(text)
            } else {
                text.into()
            }
        }));
        let content = container(scrollable(container(lines).padding([13, 16])).direction(
            scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default().width(6).scroller_width(6),
            ),
        ))
        .width(Fill)
        .style(|theme| {
            container::Style::default()
                .background(code_fill(theme))
                .border(
                    iced::border::rounded(10)
                        .width(1)
                        .color(chrome_style::content_rule(theme)),
                )
        });
        if !self.interactive {
            return content.into();
        }
        let copy: Element<'a, Message> = if self.code_hover == Some(index) {
            let label = if self.copied {
                crate::fl!("reading-copied")
            } else {
                crate::fl!("reading-copy")
            };
            let copy = button(
                row![ui::icon(Icon::ContentCopy, 13), text(label).size(11.5)]
                    .align_y(iced::Center)
                    .spacing(4),
            )
            .height(24)
            .padding([0, 9])
            .on_press(Message::CopyBlock(code.to_owned()))
            .style(|theme, status| {
                let menu = bar::menu_surface(theme);
                button::Style {
                    background: menu.background,
                    border: iced::border::rounded(7).width(1).color(menu.border.color),
                    text_color: bar::ink(theme),
                    ..bar::menu_row_style(theme, status, false)
                }
            });
            row![space().width(Fill), copy, space().width(8)]
                .padding(padding::top(8))
                .into()
        } else {
            space().into()
        };
        mouse_area(stack![content, copy])
            .on_enter(Message::HoverCode(Some(index)))
            .on_exit(Message::HoverCode(None))
            .on_right_press(Message::CodeContext(code.to_owned()))
            .into()
    }

    fn quote(
        &self,
        settings: markdown::Settings,
        contents: &'a [markdown::Item],
    ) -> Element<'a, Message> {
        let quote = Self {
            foreground: bar::ink(if self.dark {
                &Theme::Dark
            } else {
                &Theme::Light
            }),
            ..self.nested()
        };
        iced::widget::stack![
            container(markdown::items(&quote, settings, contents)).padding(padding::left(19)),
            container(iced::widget::space().height(Fill))
                .width(3)
                .style(|theme| container::Style::default()
                    .background(bar::accent(theme))
                    .border(iced::border::rounded(1.5))),
        ]
        .into()
    }

    fn unordered_list(
        &self,
        settings: markdown::Settings,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, Message> {
        column(bullets.iter().map(|bullet| {
            let marker: Element<'a, Message> = match bullet {
                markdown::Bullet::Point { .. } => text("•").size(settings.text_size).into(),
                markdown::Bullet::Task { done, .. } => {
                    let done = *done;
                    let mark: Element<'a, Message> = if done {
                        ui::icon(Icon::Check, 12).into()
                    } else {
                        iced::widget::space().into()
                    };
                    container(container(mark).center(16).style(move |theme| {
                        let style = container::Style::default().border(iced::border::rounded(4.5));
                        if done {
                            style
                                .background(bar::accent(theme))
                                .color(chrome_style::on_accent(theme))
                        } else {
                            style.border(
                                style
                                    .border
                                    .width(1.5)
                                    .color(bar::ink(theme).scale_alpha(0.6)),
                            )
                        }
                    }))
                    .padding(padding::top(5. * self.zoom))
                    .into()
                }
            };
            let (markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. }) = bullet;
            iced::widget::row![marker, markdown::items(self, settings, items)]
                .spacing(10)
                .into()
        }))
        .spacing(5. * self.zoom)
        .into()
    }

    fn rule(&self, _: markdown::Settings) -> Element<'a, Message> {
        container(chrome_style::divider()).padding([12, 0]).into()
    }

    fn table(
        &self,
        settings: markdown::Settings,
        columns: &'a [markdown::Column],
        rows: &'a [markdown::Row],
    ) -> Element<'a, Message> {
        use iced::widget::table;
        let settings = markdown::Settings {
            text_size: iced::Pixels(15. * self.zoom),
            ..settings
        };
        let table = table(
            columns.iter().enumerate().map(|(i, column)| {
                let headings = Self {
                    foreground: self.title,
                    table_header: true,
                    ..self.nested()
                };
                let header = markdown::items(&headings, settings, &column.header);
                let viewer = self.nested();
                table::column(header, move |row: &'a markdown::Row| {
                    row.cells().get(i).map_or_else(
                        || text("").into(),
                        |cells| markdown::items(&viewer, settings, cells),
                    )
                })
                .width(if column.alignment == markdown::Alignment::Right {
                    iced::Length::Shrink
                } else if i == 0 {
                    iced::Length::FillPortion(3)
                } else {
                    iced::Length::FillPortion(4)
                })
                .align_x(match column.alignment {
                    markdown::Alignment::Center => iced::alignment::Horizontal::Center,
                    markdown::Alignment::Right => iced::alignment::Horizontal::Right,
                    _ => iced::alignment::Horizontal::Left,
                })
            }),
            rows,
        )
        .width(Fill)
        .padding_x(12)
        .padding_y(7)
        .separator_x(0)
        .separator_y(1)
        .style(|theme| table::Style {
            header: Some(bar::field(theme).into()),
            separator_x: iced::Color::TRANSPARENT.into(),
            separator_y: chrome_style::content_rule(theme).into(),
        });
        let width = self.table_width.max(columns.len() as f32 * 86.);
        scrollable(container(table).width(width))
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default(),
            ))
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
            window.document(&theme, 800.),
            size,
            user_interface::Cache::default(),
            &mut renderer,
        );
        // The pointer sweeps over the top of the page, where the text is.
        let mut seen = Vec::new();
        let mut messages = Vec::new();
        for y in (0..240).step_by(3) {
            for x in (0..800).step_by(10) {
                let position = Point::new(x as f32, y as f32);
                let (state, _) = ui.update(
                    &[Event::Mouse(mouse::Event::CursorMoved { position })],
                    mouse::Cursor::Available(position),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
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
        assert!(messages.iter().any(|message| {
            matches!(message, Message::LinkHovered(_, Some(url)) if url == "https://example.org")
        }));
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::LinkHovered(_, None)))
        );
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
    #[test]
    fn markdown_shift_return_uses_the_focused_search_field_in_both_directions() {
        use iced::advanced::clipboard;
        use iced::futures::{StreamExt, executor::block_on};
        use iced::keyboard::{self, key};
        use iced::{Event, Size, mouse};
        use iced_runtime::user_interface::{Cache, UserInterface};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        std::fs::write(&path, "").unwrap();
        let (mut window, _) = MarkdownWindow::open(path);
        let _ = window.update(Message::Loaded(Ok("Alpha here.\n\nAlpha there.\n".into())));
        let _ = window.update(Message::SearchChanged("alpha".into()));
        let focus = window.shortcut(Action::Find).unwrap();
        let mut renderer = picture_renderer().unwrap();
        let mut ui = UserInterface::build(
            window.view(&Theme::Light),
            Size::new(900., 600.),
            Cache::default(),
            &mut renderer,
        );
        let mut stream = iced_runtime::task::into_stream(focus).unwrap();
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Widget(mut operation) = action {
                ui.operate(&renderer, operation.as_mut());
                let _ = operation.finish();
            }
        }
        let enter = |modifiers| {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key::Named::Enter),
                modified_key: Key::Named(key::Named::Enter),
                physical_key: key::Physical::Code(key::Code::Enter),
                location: keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            })
        };
        let mut messages = Vec::new();
        let _ = ui.update(
            &[
                enter(Modifiers::SHIFT),
                enter(Modifiers::SHIFT | Modifiers::ALT),
                enter(Modifiers::empty()),
            ],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        assert!(
            matches!(
                messages.as_slice(),
                [
                    Message::SearchReturn { previous: true },
                    Message::SearchReturn { previous: false },
                    Message::SearchReturn { previous: false }
                ]
            ),
            "{messages:?}"
        );
        drop(ui);
        assert_eq!(window.found.get(), 2);
        let _ = window.update(messages.remove(0));
        assert_eq!(window.current, Some(1));
        let _ = window.update(messages.remove(0));
        assert_eq!(window.current, Some(0));
    }
}
