//! Cove’s welcome desk and searchable recent files.

pub mod preview;
pub mod visuals;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::SystemTime;

use iced::widget::{operation, scrollable};
use prev::ui;
use prev_store::settings::StartView;
use preview::Previews;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use super::*;

#[derive(Debug, Clone)]
pub struct RecentFile {
    pub path: PathBuf,
    /// Where `path` leads, asked of the disk as the file is listed, so that
    /// drawing its row never has to.
    pub resolved: PathBuf,
    pub preview: Option<preview::Key>,
    pub modified: Option<SystemTime>,
}

impl RecentFile {
    pub fn new(path: PathBuf, metadata: &std::fs::Metadata, previews: bool) -> Self {
        Self {
            modified: metadata.modified().ok(),
            preview: previews
                .then(|| preview::Key::of(&path, metadata))
                .flatten(),
            resolved: prev_store::paths::canonical(&path),
            path,
        }
    }

    /// The files a look at the disk found.
    pub fn list(files: Vec<(PathBuf, std::fs::Metadata)>) -> Vec<Self> {
        files
            .into_iter()
            .map(|(path, metadata)| Self::new(path, &metadata, true))
            .collect()
    }

    /// A file as Start lists it before anything is known of it.
    #[cfg(headless)]
    pub fn at(path: PathBuf) -> Self {
        Self {
            resolved: path.clone(),
            path,
            preview: None,
            modified: None,
        }
    }

    /// Whether the file is among `open`, under this name or another.
    pub(super) fn is_in(&self, open: &HashSet<PathBuf>) -> bool {
        open.contains(&self.path) || open.contains(&self.resolved)
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn folder(&self) -> String {
        let Some(parent) = self.path.parent() else {
            return String::new();
        };
        let parent = prev_store::paths::abbreviate_home(parent);
        let parts: Vec<_> = parent
            .components()
            .filter_map(|part| match part {
                std::path::Component::Normal(name) => Some(name.to_string_lossy()),
                _ => None,
            })
            .collect();
        if self.path.starts_with("/Volumes") && parts.len() == 2 {
            return parts[1].to_string();
        }
        if let [home, folder] = parts.as_slice()
            && home == "~"
        {
            return folder.to_string();
        }
        if self
            .path
            .ancestors()
            .any(|path| path.ends_with("com~apple~CloudDocs"))
        {
            let tail = parts.last().map(|name| name.as_ref()).unwrap_or_default();
            return if tail == "com~apple~CloudDocs" {
                "iCloud Drive".into()
            } else {
                format!("iCloud Drive › {tail}")
            };
        }
        parts[parts.len().saturating_sub(2)..].join(" › ")
    }

    fn date(&self) -> String {
        use chrono::{DateTime, Datelike, Local};
        use prev::info;
        let Some(at) = self.modified else {
            return String::new();
        };
        let date = DateTime::<Local>::from(at);
        let today = Local::now().date_naive();
        let age = (today - date.date_naive()).num_days();
        match age {
            0 => info::written(at, info::TIME),
            1 => prev::fl!("app-start-yesterday"),
            2..=6 => info::written(at, info::WEEKDAY),
            _ if date.year() == today.year() => info::written(at, info::DAY),
            _ => info::written(at, info::DAY_AND_YEAR),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    All,
    Pdf,
    Photo,
    Markdown,
    Other,
}

impl Kind {
    pub fn of(path: &Path) -> Self {
        let extension = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Self::Pdf,
            ext if filetype::MARKDOWN_EXTENSIONS.contains(&ext) => Self::Markdown,
            ext if filetype::EXTENSIONS.contains(&ext) => Self::Photo,
            _ => Self::Other,
        }
    }

    /// The type a recent file's card or row names: "SVG" for a drawing,
    /// which the filter still counts with Photos.
    pub fn name_of(self, path: &Path) -> String {
        if is_svg(path) {
            prev::fl!("app-start-type-svg")
        } else {
            self.name()
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Pdf => prev::fl!("app-start-type-pdf"),
            Self::Photo => prev::fl!("app-start-type-photo"),
            Self::Markdown => prev::fl!("app-start-type-markdown"),
            Self::All | Self::Other => prev::fl!("app-start-type-other"),
        }
    }
}

/// Whether `path` is an SVG drawing (plain or compressed).
pub fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "svg" | "svgz"))
}

#[derive(Clone, Copy, Debug)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: PathBuf,
    pub picture: Option<iced::advanced::image::Id>,
}

impl Target {
    pub fn new(file: &RecentFile, picture: Option<(&preview::Key, &preview::Picture)>) -> Self {
        Self {
            path: file.path.clone(),
            picture: picture.map(|(_, picture)| picture.handle.id()),
        }
    }

    pub(super) fn open(self, id: window::Id) -> Message {
        Message::StartOpen(id, self.path)
    }
}

/// How a ⌘-click or ⇧-click on a recent file changes the files picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// ⌘-click: adds the file, or takes it out if it was picked.
    Toggle,
    /// ⇧-click: picks every file from the selected one to this one.
    Extend,
    /// The selection circle, or a plain click while files are picked
    ///: as ⌘-click, except that a file reached with the arrow
    /// keys, whose circle shows empty, isn't counted as picked.
    Circle,
}

#[derive(Debug)]
pub struct Start {
    pub query: String,
    pub kind: Kind,
    /// The file the arrow keys and Return act on: the anchor ⇧-click
    /// picks from.
    pub selected: Option<PathBuf>,
    /// The files picked with ⌘-click, ⇧-click, ⌘A or the arrow keys, in
    /// list order: what Move to Trash acts on. Empty until the
    /// person picks one, so the first file being selected by default never
    /// puts it at risk.
    pub picked: Vec<PathBuf>,
    /// Whether `picked` holds only the file the arrow keys moved to, which
    /// shows no selection circles.
    pub by_arrow: bool,
    pub cleared_here: bool,
    pub hovered: Option<PathBuf>,
    pub pressed: Option<PathBuf>,
    /// A native drag may take the release away from the pressed button.
    pub drag_generation: u64,
    pub search: iced::widget::Id,
    /// Whether the filter field has keyboard focus.
    pub search_focused: bool,
    /// Whether the person has clicked into the filter, typed or pressed ⌘F
    /// since it last gained focus. Start focuses the filter by itself
    /// whenever the window is active, so typing filters at once; the 2 pt
    /// ring waits for this, and that automatic focus keeps the 1 pt outline.
    pub search_engaged: bool,
    pub scroll: iced::widget::Id,
    pub scrolled: f32,
    pub viewport: f32,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            query: String::new(),
            kind: Kind::All,
            selected: None,
            picked: Vec::new(),
            by_arrow: false,
            cleared_here: false,
            hovered: None,
            pressed: None,
            drag_generation: 0,
            search: iced::widget::Id::unique(),
            search_focused: false,
            search_engaged: false,
            scroll: iced::widget::Id::unique(),
            scrolled: 0.0,
            viewport: 0.0,
        }
    }
}

impl Start {
    pub(super) fn reset_selection(&mut self) -> Task<Message> {
        self.selected = None;
        self.picked.clear();
        self.scrolled = 0.0;
        self.hovered = None;
        self.pressed = None;
        operation::scroll_to(
            self.scroll.clone(),
            scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    /// The pointer came onto (`hovering`) or left the recent file `path`.
    pub(super) fn hover(&mut self, path: PathBuf, hovering: bool) {
        if hovering {
            self.hovered = Some(path);
        } else if self.hovered.as_ref() == Some(&path) {
            self.hovered = None;
        }
    }

    /// The pointer moved over the recent file `path`. The coral
    /// ring, and with it the file Return opens, follows the pointer onto
    /// each card or row, as the arrow keys move it, and stays on the last
    /// one when the pointer leaves the files. Only a move of the pointer
    /// itself counts, never a list scrolled or filtered under a resting
    /// pointer, so the keys and the filter keep the ring where they put
    /// it until the pointer moves. While files are picked with ⌘ or ⇧,
    /// their rings show instead and the pointer moves nothing, keeping the
    /// ⇧-click anchor where it was. A file the arrow keys picked is let go
    /// once the pointer comes onto another.
    pub(super) fn pointed(&mut self, path: PathBuf) {
        if self.picking() || self.selected.as_ref() == Some(&path) {
            return;
        }
        self.picked.clear();
        self.selected = Some(path);
    }

    /// Picks one file alone, as in Finder, without the selection circles.
    pub(super) fn pick_one(&mut self, path: PathBuf) {
        self.picked = vec![path.clone()];
        self.by_arrow = true;
        self.selected = Some(path);
    }

    /// Whether files are picked by click or ⌘A: every card then
    /// shows its selection circle and a plain click picks instead of
    /// opening. One file reached with the arrow keys doesn't count.
    pub fn picking(&self) -> bool {
        !self.picked.is_empty() && !self.by_arrow
    }

    /// Escape or a click on empty space: lets go of the files picked.
    pub(super) fn let_go(&mut self) {
        if self.picking() {
            self.picked.clear();
        }
    }

    pub(super) fn focus(&self) -> Task<Message> {
        operation::focus(self.search.clone())
    }

    fn selection<'a>(&self, files: &[&'a RecentFile]) -> Option<&'a RecentFile> {
        let first = *files.first()?;
        self.selected
            .as_ref()
            .and_then(|path| files.iter().find(|file| file.path == *path).copied())
            .or(Some(first))
    }

    /// The picked files the list shows now, in list order: those a filter
    /// hides are left out, so Move to Trash only takes files in view.
    pub fn picked_shown(&self, recent: &[RecentFile]) -> Vec<PathBuf> {
        if self.picked.is_empty() {
            return Vec::new();
        }
        found(recent, &self.query, self.kind)
            .filter(|file| self.picked.contains(&file.path))
            .map(|file| file.path.clone())
            .collect()
    }

    /// Changes the picked files for a ⌘-click or ⇧-click on `path`.
    pub fn pick(&mut self, recent: &[RecentFile], path: &Path, how: Pick) {
        let files: Vec<&RecentFile> = found(recent, &self.query, self.kind).collect();
        let Some(at) = files.iter().position(|file| file.path == path) else {
            return;
        };
        if how == Pick::Circle && self.by_arrow {
            self.picked.clear();
        }
        self.by_arrow = false;
        // A plain click on a card shows it pressed; picking opens nothing.
        self.pressed = None;
        match how {
            Pick::Toggle | Pick::Circle => {
                if let Some(index) = self.picked.iter().position(|picked| picked == path) {
                    self.picked.remove(index);
                    // Return opens the file with the ring: the last one
                    // still picked, or this one when none are.
                    self.selected = Some(
                        self.picked
                            .last()
                            .cloned()
                            .unwrap_or_else(|| path.to_path_buf()),
                    );
                } else {
                    self.picked.push(path.to_path_buf());
                    self.selected = Some(path.to_path_buf());
                }
            }
            Pick::Extend => {
                let anchor = self
                    .selected
                    .as_ref()
                    .filter(|_| !self.picked.is_empty())
                    .and_then(|selected| files.iter().position(|file| file.path == *selected))
                    .unwrap_or(at);
                let (from, to) = (anchor.min(at), anchor.max(at));
                self.picked = files[from..=to]
                    .iter()
                    .map(|file| file.path.clone())
                    .collect();
                if anchor == at {
                    self.selected = Some(path.to_path_buf());
                }
            }
        }
        // In list order, whatever order they were clicked in.
        self.picked = files
            .iter()
            .filter(|file| self.picked.contains(&file.path))
            .map(|file| file.path.clone())
            .collect();
    }

    /// ⌘A: picks every file the list shows.
    pub(super) fn pick_all(&mut self, recent: &[RecentFile]) {
        self.picked = found(recent, &self.query, self.kind)
            .map(|file| file.path.clone())
            .collect();
        self.by_arrow = false;
        if self.selected.is_none() {
            self.selected = self.picked.first().cloned();
        }
    }

    pub fn movement(
        &self,
        recent: &[RecentFile],
        view: StartView,
        width: f32,
        direction: Move,
    ) -> Option<(PathBuf, f32)> {
        let files: Vec<_> = found(recent, &self.query, self.kind).collect();
        let current = self.selection(&files)?;
        let row = files.iter().position(|file| file.path == current.path)?;
        let layout = Layout::new(view, width);
        let next = match direction {
            Move::Up => row.saturating_sub(layout.columns),
            Move::Down => (row + layout.columns).min(files.len() - 1),
            Move::Left if view == StartView::Grid && self.query.is_empty() => row.saturating_sub(1),
            Move::Right if view == StartView::Grid && self.query.is_empty() => {
                (row + 1).min(files.len() - 1)
            }
            _ => return None,
        };
        Some((files[next].path.clone(), self.reveal(layout, next)))
    }

    pub(super) fn selected_offset(
        &self,
        recent: &[RecentFile],
        view: StartView,
        width: f32,
    ) -> f32 {
        let files: Vec<_> = found(recent, &self.query, self.kind).collect();
        let index = self
            .selection(&files)
            .and_then(|chosen| files.iter().position(|file| file.path == chosen.path));
        index
            .map(|index| self.reveal(Layout::new(view, width), index))
            .unwrap_or(0.0)
    }

    fn reveal(&self, layout: Layout, index: usize) -> f32 {
        let top = layout.pitch() * (index / layout.columns) as f32;
        let bottom = top + layout.height + SCROLL_TOP + 5.0;
        self.scrolled.max(bottom - self.viewport).min(top).max(0.0)
    }
}

pub(super) fn kind_present(recent: &[RecentFile], kind: Kind) -> bool {
    kind == Kind::All || recent.iter().any(|file| Kind::of(&file.path) == kind)
}

/// Each word can match the name or the folder. Normalize accents once
/// per word, even when many files are shown.
pub fn found<'a>(
    recent: &'a [RecentFile],
    query: &str,
    kind: Kind,
) -> impl Iterator<Item = &'a RecentFile> {
    let words: Vec<_> = query.split_whitespace().map(searchable).collect();
    recent.iter().filter(move |file| {
        if kind != Kind::All && Kind::of(&file.path) != kind {
            return false;
        }
        if words.is_empty() {
            return true;
        }
        let name = searchable(&file.name());
        let folder = std::cell::LazyCell::new(|| {
            searchable(&shown_path(file.path.parent().unwrap_or(Path::new(""))))
        });
        words
            .iter()
            .all(|word| name.contains(word) || folder.contains(word))
    })
}

impl Prev {
    pub(super) fn start_open_selected(&mut self, id: window::Id) -> Task<Message> {
        let Some(Content::Start(start)) = self
            .windows
            .get(&id)
            .map(|window| &window.active_tab().content)
        else {
            return Task::none();
        };
        if start.picked_shown(self.recent()).len() > 1 {
            return self.start_open_several(id, None);
        }
        let files: Vec<_> = found(self.recent(), &start.query, start.kind).collect();
        let Some(file) = start.selection(&files) else {
            return Task::none();
        };
        let target = Target::new(file, self.pictures().of(file));
        self.update_inner(Message::StartOpenSelected(
            id,
            start.query.clone(),
            start.kind,
            target,
        ))
    }
}

impl Prev {
    /// The recent files picked on Start `id` that it shows, when there
    /// are two or more: what Open Both (Open 3, …) opens.
    pub(super) fn start_several(&self, id: window::Id) -> Option<Vec<PathBuf>> {
        let window = self
            .windows
            .get(&id)
            .filter(|window| !window.settings_open)?;
        let Content::Start(start) = &window.active_tab().content else {
            return None;
        };
        Some(start.picked_shown(self.recent())).filter(|picked| picked.len() > 1)
    }

    /// Opens the files picked on Start together, the saved way when `how`
    /// is `None`.
    pub(super) fn start_open_several(
        &mut self,
        id: window::Id,
        how: Option<settings::OpenSeveral>,
    ) -> Task<Message> {
        let Some(paths) = self.start_several(id) else {
            return Task::none();
        };
        if let Some(window) = self.windows.get_mut(&id) {
            window.menu = None;
        }
        let how = how.unwrap_or(self.settings.open_several);
        self.open_several(paths, id, how, filetype::detect_path)
    }

    /// The ▾ beside Open Both: its three ways, as a menu at `at`.
    pub(super) fn start_open_choices(&mut self, id: window::Id, at: iced::Point) -> Task<Message> {
        if self.start_several(id).is_some() {
            self.windows.get_mut(&id).unwrap().menu = Some(WindowMenu {
                at,
                target: WindowMenuTarget::StartSeveral,
            });
        }
        Task::none()
    }
}

pub fn still_selected(
    recent: &[RecentFile],
    start: &Start,
    query: &str,
    kind: Kind,
    path: &Path,
) -> bool {
    if start.query != query || start.kind != kind {
        return false;
    }
    // A delayed Return for a removed selection cannot open its replacement.
    let files: Vec<_> = found(recent, query, kind).collect();
    start
        .selection(&files)
        .is_some_and(|file| file.path == path)
}

const SIDE: f32 = 36.0;
const SCROLL_TOP: f32 = 6.0;
const SCROLL_BOTTOM: f32 = 12.0;
const LIST_HEIGHT: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub columns: usize,
    pub width: f32,
    tray: f32,
    height: f32,
    gap: f32,
}

impl Layout {
    pub fn new(view: StartView, window_width: f32) -> Self {
        let width = (window_width - 2.0 * SIDE).max(0.0);
        if view == StartView::List {
            return Self {
                columns: 1,
                width,
                tray: 0.0,
                height: LIST_HEIGHT,
                gap: 2.0,
            };
        }
        let columns = (((width + 24.0) / 212.0).floor() as usize).clamp(2, 5);
        let width = (width - 24.0 * (columns - 1) as f32).max(0.0) / columns as f32;
        let tray = (0.71 * width).round();
        Self {
            columns,
            width,
            tray,
            height: tray + visuals::GRID_CAPTION,
            // Rows keep the distance they have always had, 84 points and
            // the picture.
            gap: 84.0 - visuals::GRID_CAPTION,
        }
    }

    fn pitch(self) -> f32 {
        self.height + self.gap
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    pub window: window::Id,
    kind: Kind,
    query: String,
    offset: f32,
    viewport: f32,
    layout: Layout,
}

pub fn rows_of(window: window::Id, start: &Start, width: f32, view: StartView) -> Rows {
    Rows {
        window,
        kind: start.kind,
        query: start.query.clone(),
        offset: start.scrolled,
        viewport: start.viewport,
        layout: Layout::new(view, width),
    }
}

pub(super) fn shown_files<'a>(recent: &'a [RecentFile], rows: &'a Rows) -> Vec<&'a RecentFile> {
    let files: Vec<_> = found(recent, &rows.query, rows.kind).collect();
    if rows.viewport <= 0.0 || files.is_empty() {
        return Vec::new();
    }
    let layout = rows.layout;
    let pitch = layout.pitch();
    let count = files.len().div_ceil(layout.columns);
    let content = SCROLL_TOP + count as f32 * pitch - layout.gap + SCROLL_BOTTOM;
    let top = rows.offset.clamp(0.0, (content - rows.viewport).max(0.0));
    let first = ((top - SCROLL_TOP + layout.gap).max(0.0) / pitch).floor() as usize;
    let end = ((top + rows.viewport - SCROLL_TOP).max(0.0) / pitch).ceil() as usize;
    files
        .into_iter()
        .skip(first * layout.columns)
        .take(end.saturating_sub(first) * layout.columns)
        .collect()
}

/// The size a new Start window opens at: 1100 by 760 points, made smaller
/// when the window opens on a screen where that is more than 80% of it (see
/// `Message::MonitorSize`), and centred.
pub const WINDOW_SIZE: Size = Size::new(1100.0, 760.0);

pub fn min_size(count: usize) -> Size {
    if count == 0 {
        Size::new(540.0, 460.0)
    } else {
        Size::new(600.0, 500.0)
    }
}

impl Prev {
    pub fn start_view<'a>(&'a self, id: window::Id, start: &'a Start) -> Element<'a, Message> {
        visuals::page(
            id,
            self.recent(),
            self.pictures(),
            start,
            self.settings.start_view,
            visuals::Around {
                fullscreen: self.windows[&id].fullscreen,
                settings_open: self.windows[&id].settings_open,
            },
            self.windows[&id].modifiers,
        )
    }

    pub fn pictures(&self) -> Pictures<'_> {
        Pictures::new(&self.previews, self.open_files(), self.previews_on())
    }

    pub fn recent(&self) -> &[RecentFile] {
        &self.recent_files
    }
}

pub use visuals::{drop_ring, inside_drop_ring};

/// Gives the recent files at `keys`' paths their keys as found now, and
/// gives whether any changed. A row whose file changed no longer finds its
/// old preview, and shows its tile until a new one is made.
pub fn update_keys(recent: &mut [RecentFile], keys: Vec<(PathBuf, Option<preview::Key>)>) -> bool {
    let mut changed = false;
    for (path, key) in keys {
        for file in recent.iter_mut().filter(|file| file.path == path) {
            if file.preview != key {
                file.preview = key.clone();
                changed = true;
            }
        }
    }
    changed
}

/// The previews the start window showing `rows` wants, in list order: of
/// the rows it shows. A file that is `open` in a window keeps its tile.
pub fn wanted_previews(
    recent: &[RecentFile],
    rows: &Rows,
    open: &HashSet<PathBuf>,
) -> Vec<preview::Key> {
    shown_files(recent, rows)
        .into_iter()
        .filter(|file| !file.is_in(open))
        .filter_map(|file| file.preview.clone())
        .collect()
}

/// `text` in lower case and composed (NFC), for search.
fn searchable(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

/// The previews the rows may show: those made, while previews are on, for
/// rows whose file no document window shows. A window showing the file
/// may show it as it was when it opened, and a row's click brings that
/// window forward, so its row keeps its tile.
#[derive(Clone, Copy)]
pub struct Pictures<'a> {
    previews: &'a Previews,
    open: &'a HashSet<PathBuf>,
    on: bool,
}

impl<'a> Pictures<'a> {
    pub fn new(previews: &'a Previews, open: &'a HashSet<PathBuf>, on: bool) -> Self {
        Self { previews, open, on }
    }

    /// The preview `file`'s row shows, with the key it was made for.
    pub fn of(self, file: &'a RecentFile) -> Option<(&'a preview::Key, &'a preview::Picture)> {
        if !self.on || file.is_in(self.open) {
            return None;
        }
        let key = file.preview.as_ref().filter(|key| key.path == file.path)?;
        Some((key, self.previews.get(key)?))
    }
}

/// Where text too wide for its place loses characters.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cut {
    /// From the middle of a file's name, keeping its extension.
    Middle,
    /// The grid allows a second line, with word wrapping.
    Grid,
    /// From the start of a folder's path, keeping its last folders.
    Start,
}

pub const ELLIPSIS: &str = "…";

/// How much of the shortening already done to keep: plenty for a window's
/// rows at a few widths.
const FITTED_KEPT: usize = 512;

type FitKey = (String, u32, u8, Cut);

#[derive(Default)]
struct Labels {
    text: HashMap<FitKey, String>,
    order: VecDeque<FitKey>,
}

thread_local! {
    /// Text already shortened, by text, width and cut, so views made again
    /// do not measure it again.
    static FITTED: RefCell<Labels> = RefCell::default();
}

/// Shorten once. Report whether the hover label has anything left to show.
pub fn fitted(content: String, width: f32, style: Type, cut: Cut) -> (String, bool) {
    let width = if width == 0.0 { 0.0 } else { width };
    let key = (content, width.to_bits(), style as u8, cut);
    if let Some(done) = FITTED.with_borrow(|fitted| fitted.text.get(&key).cloned()) {
        let hidden = done != key.0;
        return (done, hidden);
    }
    let done = match cut {
        Cut::Middle => middle_ellipsis(&key.0, width, style),
        Cut::Grid => shorten_name(&key.0, |s| visuals::grid_name_fits(s, width)),
        Cut::Start => leading_ellipsis(&key.0, width, style),
    };
    let hidden = done != key.0;
    FITTED.with_borrow_mut(|fitted| {
        if fitted.order.len() >= FITTED_KEPT
            && let Some(oldest) = fitted.order.pop_front()
        {
            fitted.text.remove(&oldest);
        }
        fitted.order.push_back(key.clone());
        fitted.text.insert(key, done.clone());
    });
    (done, hidden)
}

/// Whether `content` fits in `width` in `style`.
pub fn fits(content: &str, width: f32, style: Type) -> bool {
    ui::font::measure(content, style) <= width
}

/// The largest count up to `most` for which `fits` holds, given that it
/// holds for fewer whenever it holds for more; `None` if not even for
/// zero.
pub fn most_that_fit(most: usize, fits: impl Fn(usize) -> bool) -> Option<usize> {
    if !fits(0) {
        return None;
    }
    let (mut low, mut high) = (0, most);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(middle) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Some(low)
}

/// A file's `name` as it fits in `width`: whole, or with characters from
/// the middle of its name replaced by an ellipsis, its extension kept.
/// Characters are whole graphemes, so accents stay on their letters.
pub fn middle_ellipsis(name: &str, width: f32, style: Type) -> String {
    shorten_name(name, |s| fits(s, width, style))
}

fn shorten_name(name: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(name) {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    let graphemes: Vec<&str> = stem.graphemes(true).collect();
    let kept = |count: usize| {
        let head = graphemes[..count.div_ceil(2)].concat();
        let tail = graphemes[graphemes.len() - count / 2..].concat();
        format!(
            "{}{ELLIPSIS}{}{extension}",
            head.trim_end(),
            tail.trim_start()
        )
    };
    match most_that_fit(graphemes.len(), |count| fits(&kept(count))) {
        Some(count) => kept(count),
        None => {
            let letters: Vec<&str> = name.graphemes(true).collect();
            let prefix = |n: usize| format!("{}{ELLIPSIS}", letters[..n].concat().trim_end());
            prefix(most_that_fit(letters.len(), |n| fits(&prefix(n))).unwrap_or(0))
        }
    }
}

/// A name's stem and its extension, dot included; no extension for names
/// such as ".profile" or extensions too long to be one.
pub fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name[dot..].chars().count() <= 8 && !name[dot..].contains(' ') => {
            name.split_at(dot)
        }
        _ => (name, ""),
    }
}

/// A folder's `path` as it fits in `width`: whole, or its last folders
/// after an ellipsis, as many as fit; with only the end of the last
/// folder if even that one is too wide.
pub fn leading_ellipsis(path: &str, width: f32, style: Type) -> String {
    if fits(path, width, style) {
        return path.to_owned();
    }
    let separator = if path.contains(" › ") { " › " } else { "/" };
    let parts: Vec<&str> = path.split(separator).collect();
    // The most last folders that fit, found by halving: a path's folders
    // after an ellipsis are wider the more of them there are.
    let last = |count: usize| {
        format!(
            "{ELLIPSIS}{separator}{}",
            parts[parts.len() - count..].join(separator)
        )
    };
    let most = parts.len().saturating_sub(1);
    if let Some(count) = most_that_fit(most, |count| count == 0 || fits(&last(count), width, style))
        .filter(|count| *count > 0)
    {
        return last(count);
    }
    let graphemes: Vec<&str> = parts
        .last()
        .copied()
        .unwrap_or(path)
        .graphemes(true)
        .collect();
    let kept = |count: usize| {
        format!(
            "{ELLIPSIS}{}",
            graphemes[graphemes.len() - count..].concat().trim_start()
        )
    };
    kept(most_that_fit(graphemes.len(), |count| fits(&kept(count), width, style)).unwrap_or(0))
}

#[test]
fn shortening_keeps_recent_labels_across_capacity_and_shares_zero_widths() {
    let fit = |i: usize, width| fitted(i.to_string(), width, Type::BodySmall, Cut::Middle);
    fit(0, -0.);
    fit(0, 0.);
    assert_eq!(FITTED.with_borrow(|cache| cache.text.len()), 1);
    for i in 1..=FITTED_KEPT {
        fit(i, 0.);
    }
    FITTED.with_borrow(|cache| {
        let cache = &cache.text;
        assert_eq!(cache.len(), FITTED_KEPT);
        assert!(cache.contains_key(&("1".into(), 0, Type::BodySmall as u8, Cut::Middle)));
        assert!(!cache.contains_key(&("0".into(), 0, Type::BodySmall as u8, Cut::Middle)));
    });
}
