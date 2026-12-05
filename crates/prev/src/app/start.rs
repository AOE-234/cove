//! The start window, shown when prev opens without a file: the app's
//! mark and Open, and on macOS the recent files, the newest five in a card
//! or all of them with a search. Each row leads with a tile in its file
//! type's colors, or a small preview of the file once one is made.

pub(super) mod preview;

use std::cell::RefCell;
use std::collections::HashMap;

use iced::widget::{image, responsive, rule, text_input};
use iced::{Padding, border};
use prev::column;
use prev::ui::{Scheme, shape, state_layer};
use preview::Previews;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use super::*;

/// The most recent files the start window shows before "Show All".
pub(super) const COMPACT_ROWS: usize = 5;
/// The width of the recent files' card, when the window has room.
const CARD_WIDTH: f32 = 460.0;
/// The least room beside the card.
const SIDE_ROOM: f32 = 24.0;
const ROW_HEIGHT: f32 = 56.0;
/// The size of the tile or preview a row leads with, in points.
const SLOT_WIDTH: f32 = 36.0;
const SLOT_HEIGHT: f32 = 44.0;
/// A preview's border, inside the slot.
const PREVIEW_BORDER: f32 = 1.0;
/// The type symbol on a tile.
const TILE_SYMBOL: f32 = 20.0;
/// The room before a row's tile and after its text.
const ROW_PADDING: f32 = 16.0;
const SLOT_GAP: f32 = 12.0;
/// Where a row's text starts, which its divider lines up with.
const TEXT_START: f32 = ROW_PADDING + SLOT_WIDTH + SLOT_GAP;
const DIVIDER: f32 = 1.0;
/// The gaps between the symbol, the name, the hint and Open.
const TOP_SPACING: f32 = 12.0;
/// The height of the symbol, the name, the hint and Open, and the gaps
/// between them.
const TOP_HEIGHT: f32 = 64.0 + 44.0 + 24.0 + 56.0 + 3.0 * TOP_SPACING;
const SECTION_GAP: f32 = 32.0;
/// The "Recent" heading's row, as tall as its Show All button.
const HEADING_HEIGHT: f32 = 32.0;
const HEADING_GAP: f32 = 4.0;
/// The width of a small icon button, such as Back.
const BACK_SIZE: f32 = 40.0;
/// The room an extra-small text button keeps around its label.
const SHOW_ALL_PADDING: f32 = 12.0;
const HINTS_GAP: f32 = 28.0;
const HINTS_HEIGHT: f32 = 16.0;
/// The least room above and below the content.
const MARGIN: f32 = 32.0;
/// Room for the macOS title bar, which the window's content sits under.
const TITLE_BAR: f32 = 32.0;

/// A recent file, with the key of its preview if one may be made.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct RecentFile {
    pub path: PathBuf,
    pub preview: Option<preview::Key>,
}

impl RecentFile {
    fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn folder(&self) -> String {
        self.path.parent().map(shown_path).unwrap_or_default()
    }
}

/// What a start window shows: its compact view, or all recent files with
/// the search typed so far.
#[derive(Debug)]
pub(super) struct Start {
    pub all: bool,
    pub query: String,
    pub search: iced::widget::Id,
    /// How far the full list is scrolled down, as it last said.
    pub scrolled: f32,
    /// Height of the laid-out scroll widget, excluding the search and header.
    pub viewport: f32,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            all: false,
            query: String::new(),
            search: iced::widget::Id::unique(),
            scrolled: 0.0,
            viewport: 0.0,
        }
    }
}

impl Start {
    /// Shows the full list, its search emptied and given the keyboard, or
    /// goes back to the compact view.
    pub(super) fn show_all(&mut self, all: bool) -> Task<Message> {
        self.all = all;
        self.query.clear();
        self.scrolled = 0.0;
        self.viewport = 0.0;
        if all {
            iced::widget::operation::focus(self.search.clone())
        } else {
            Task::none()
        }
    }
}

/// The recent files whose name or folder holds every word of `query`.
pub(super) fn found<'a>(
    recent: &'a [RecentFile],
    query: &'a str,
) -> impl Iterator<Item = &'a RecentFile> {
    recent
        .iter()
        .filter(move |file| matches(query, &file.name(), &file.folder()))
}

/// Which rows a start window shows, as far as that changes without the
/// list changing: its view, search, how far it is scrolled, and how many
/// rows fit.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) struct Rows {
    pub window: window::Id,
    all: bool,
    query: String,
    offset: f32,
    viewport: f32,
    count: usize,
}

/// The rows of the start window `window` showing `start`, `height` tall
/// below its title bar, with `listed` recent files: the compact view's
/// rows that fit, or, in the full list, those from where it is scrolled
/// to, intersecting the measured scroll viewport.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn rows_of(window: window::Id, start: &Start, height: f32, listed: usize) -> Rows {
    Rows {
        window,
        all: start.all,
        query: start.query.clone(),
        offset: start.scrolled,
        viewport: start.viewport,
        count: compact_rows(listed, height),
    }
}

/// The recent files the rows `rows` show, in list order: in the full list,
/// those its search finds that are scrolled into view, or may be.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn shown_files<'a>(recent: &'a [RecentFile], rows: &'a Rows) -> Vec<&'a RecentFile> {
    if rows.all {
        let found: Vec<&RecentFile> = found(recent, &rows.query).collect();
        // Scrolled past the end of a shorter list: its last rows show.
        if rows.viewport <= 0.0 {
            return Vec::new();
        }
        let pitch = ROW_HEIGHT + DIVIDER;
        let bottom = card_height(found.len());
        let top = rows.offset.clamp(0.0, (bottom - rows.viewport).max(0.0));
        let first = ((top + DIVIDER) / pitch).floor() as usize;
        let end = ((top + rows.viewport) / pitch).ceil() as usize;
        found
            .into_iter()
            .skip(first)
            .take(end.saturating_sub(first))
            .collect()
    } else {
        recent.iter().take(rows.count).collect()
    }
}

/// Gives the recent files at `keys`' paths their keys as found now, and
/// gives whether any changed. A row whose file changed no longer finds its
/// old preview, and shows its tile until a new one is made.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn update_keys(
    recent: &mut [RecentFile],
    keys: Vec<(PathBuf, Option<preview::Key>)>,
) -> bool {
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

/// Whether a look at the files, `keys`, found the file of `key` still to
/// be the one its preview was made from.
#[cfg(test)]
pub(super) fn still_the_same(key: &preview::Key, keys: &[(PathBuf, Option<preview::Key>)]) -> bool {
    keys.iter()
        .any(|(path, now)| *path == key.path && now.as_ref() == Some(key))
}

/// The previews the start window showing `rows` wants, in list order: of
/// the rows it shows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn wanted_previews(recent: &[RecentFile], rows: &Rows) -> Vec<preview::Key> {
    shown_files(recent, rows)
        .into_iter()
        .filter_map(|file| file.preview.clone())
        .collect()
}

/// Whether each word of `query` is in `name` or `folder`, whatever the
/// case, and whether accents are stored as one character or a letter and
/// a combining mark, as macOS stores file names.
fn matches(query: &str, name: &str, folder: &str) -> bool {
    let (name, folder) = (searchable(name), searchable(folder));
    query.split_whitespace().all(|word| {
        let word = searchable(word);
        name.contains(&word) || folder.contains(&word)
    })
}

/// `text` in lower case and composed (NFC), for search.
fn searchable(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

/// Whether Return in the full list of `start`, given while it showed
/// `query` with `path` first, should still open `path`: the window shows
/// the full list with that search, and `path` is still its first file.
pub(super) fn still_first(recent: &[RecentFile], start: &Start, query: &str, path: &Path) -> bool {
    start.all
        && start.query == query
        && found(recent, query)
            .next()
            .is_some_and(|first| first.path == path)
}

/// How many recent files the compact view shows, in a window `height`
/// tall below its title bar: up to [`COMPACT_ROWS`], as many as fit, at
/// least one.
fn compact_rows(count: usize, height: f32) -> usize {
    // Each row adds its height and a divider to the content without any.
    let room = height - 2.0 * MARGIN - content_height(0);
    let fit = (room / (ROW_HEIGHT + DIVIDER)).floor().max(1.0) as usize;
    count.min(COMPACT_ROWS).min(fit)
}

/// Whether the compact view leaves files out, for its Show All.
fn more_than_shown(count: usize, shown: usize) -> bool {
    count > shown
}

/// The height of the compact view's content with `rows` files.
fn content_height(rows: usize) -> f32 {
    TOP_HEIGHT
        + SECTION_GAP
        + HEADING_HEIGHT
        + HEADING_GAP
        + card_height(rows)
        + HINTS_GAP
        + HINTS_HEIGHT
}

fn card_height(rows: usize) -> f32 {
    rows as f32 * (ROW_HEIGHT + DIVIDER) - DIVIDER
}

/// The size a start window opens at with `count` recent files: as before
/// without any, otherwise tall enough for up to five of them.
pub(super) fn window_size(count: usize) -> Size {
    if count == 0 {
        return Size::new(640.0, 480.0);
    }
    let rows = count.min(COMPACT_ROWS);
    Size::new(640.0, TITLE_BAR + 2.0 * MARGIN + content_height(rows))
}

/// The smallest a start window with `count` recent files gets: room for
/// the card at its narrowest and two of its rows, or its one row. None
/// without recent files, as before there were any.
pub(super) fn min_size(count: usize) -> Option<Size> {
    (count > 0).then(|| {
        Size::new(
            2.0 * SIDE_ROOM + 400.0,
            TITLE_BAR + 2.0 * MARGIN + content_height(count.min(2)),
        )
    })
}

impl Prev {
    pub(super) fn start_view<'a>(
        &'a self,
        id: window::Id,
        start: &'a Start,
    ) -> Element<'a, Message> {
        page(id, self.recent(), self.pictures(), start)
    }

    /// What the start windows' rows may show.
    pub(super) fn pictures(&self) -> Pictures<'_> {
        Pictures::new(&self.previews, &self.windows, self.previews_on())
    }

    /// The recent files the start window lists; none off macOS.
    pub(super) fn recent(&self) -> &[RecentFile] {
        #[cfg(target_os = "macos")]
        return &self.recent_files;
        #[cfg(not(target_os = "macos"))]
        return &[];
    }
}

/// The previews the rows may show: those made, while previews are on, for
/// rows whose file no document window shows. A window showing the file
/// may show it as it was when it opened, and a row's click brings that
/// window forward, so its row keeps its tile.
#[derive(Clone, Copy)]
pub(super) struct Pictures<'a> {
    previews: &'a Previews,
    windows: &'a BTreeMap<window::Id, Window>,
    on: bool,
}

impl<'a> Pictures<'a> {
    pub(super) fn new(
        previews: &'a Previews,
        windows: &'a BTreeMap<window::Id, Window>,
        on: bool,
    ) -> Self {
        Self {
            previews,
            windows,
            on,
        }
    }

    /// The preview `file`'s row shows, with the key it was made for.
    pub(super) fn of(
        self,
        file: &'a RecentFile,
    ) -> Option<(&'a preview::Key, &'a preview::Picture)> {
        if !self.on || showing(self.windows, &file.path).is_some() {
            return None;
        }
        let key = file.preview.as_ref().filter(|key| key.path == file.path)?;
        Some((key, self.previews.get(key)?))
    }
}

/// A start window's content.
fn page<'a>(
    id: window::Id,
    recent: &'a [RecentFile],
    previews: Pictures<'a>,
    start: &'a Start,
) -> Element<'a, Message> {
    if recent.is_empty() {
        return plain_page(id);
    }
    responsive(move |size| {
        let width = (size.width - 2.0 * SIDE_ROOM).clamp(0.0, CARD_WIDTH);
        if start.all {
            full_list(id, recent, previews, start, width)
        } else {
            compact(id, recent, previews, width, size.height)
        }
    })
    .into()
}

/// The symbol, the app's name, the hint and Open.
fn top<'a>(id: window::Id) -> iced::widget::Column<'a, Message> {
    column![
        icon::filled(Icon::Draft, 64).style(style::soft_mark),
        ui::styled("Cove", Type::DisplaySmall),
        ui::styled(prev::fl!("app-start-hint"), Type::BodyLarge).style(style::on_surface_variant),
        ui::with_icon(Kind::Filled, Icon::FolderOpen, prev::fl!("app-start-open"))
            .size(button::Size::Medium)
            .on_press(Message::Perform(id, Action::Open)),
    ]
}

/// The shortcuts for Open and Settings, in `name` and `key` styles.
fn hints<'a>(
    name: (Type, fn(&Theme) -> text::Style),
    key: (Type, fn(&Theme) -> text::Style),
    gap: f32,
) -> impl Iterator<Item = Element<'a, Message>> {
    [Action::Open, Action::Settings]
        .into_iter()
        .filter_map(|action| Some((action, shortcuts::label(action)?)))
        .map(move |(action, label)| {
            row![
                ui::styled(action_name(action), name.0).style(name.1),
                ui::styled(label, key.0).style(key.1),
            ]
            .spacing(gap)
            .into()
        })
}

/// The start window without recent files.
fn plain_page<'a>(id: window::Id) -> Element<'a, Message> {
    let hints = hints(
        (Type::BodyMedium, style::on_surface_variant),
        (Type::LabelLarge, |_| text::Style::default()),
        8.0,
    );
    container(
        top(id)
            .push(row(hints).spacing(24))
            .spacing(16)
            .align_x(Center),
    )
    .center(Fill)
    .style(style::surface)
    .into()
}

/// The start window with its newest recent files in a card under Open,
/// the shortcuts quietly below.
fn compact<'a>(
    id: window::Id,
    recent: &'a [RecentFile],
    previews: Pictures<'a>,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let shown = compact_rows(recent.len(), height);
    let heading = {
        let label = ui::styled(prev::fl!("app-start-recent"), Type::LabelLarge)
            .style(style::on_surface_variant);
        let mut heading = prev::line![
            container(label).padding(ui::dir::padding(0.0, 0.0, 0.0, ROW_PADDING)),
            space().width(Fill),
        ];
        if more_than_shown(recent.len(), shown) {
            heading = heading.push(
                ui::button(Kind::Text, prev::fl!("app-start-show-all"))
                    .size(button::Size::ExtraSmall)
                    .on_press(Message::StartAll(id, true)),
            );
        }
        // Show All's label ends where the rows' text does.
        heading
            .height(HEADING_HEIGHT)
            .padding(ui::dir::padding(
                0.0,
                ROW_PADDING - SHOW_ALL_PADDING,
                0.0,
                0.0,
            ))
            .align_y(Center)
    };
    let section = column![
        heading,
        card(rows(&recent[..shown], previews, width)).width(Fill)
    ]
    .spacing(HEADING_GAP)
    .width(width);
    let hints = hints(
        (Type::BodySmall, style::on_surface_variant),
        (Type::LabelMedium, style::on_surface_variant),
        6.0,
    );
    let footer: Element<'_, Message> = if previews.on
        && recent[..shown]
            .iter()
            .any(|f| previews.previews.tile_revealed(&f.path))
    {
        ui::styled(prev::fl!("app-preview-stale"), Type::BodySmall)
            .width(width)
            .into()
    } else {
        row(hints)
            .spacing(20)
            .height(HINTS_HEIGHT)
            .align_y(Center)
            .into()
    };
    container(
        column![
            top(id).spacing(TOP_SPACING).align_x(Center),
            space().height(SECTION_GAP),
            section,
            space().height(HINTS_GAP),
            footer,
        ]
        .align_x(Center),
    )
    .center(Fill)
    .style(style::surface)
    .into()
}

/// Every recent file, with a search over their names and folders.
fn full_list<'a>(
    id: window::Id,
    recent: &'a [RecentFile],
    previews: Pictures<'a>,
    start: &'a Start,
    width: f32,
) -> Element<'a, Message> {
    let back = component::tip(
        ui::icon_button(Icon::ArrowBack).on_press(Message::StartAll(id, false)),
        prev::fl!("menu-back"),
    );
    // The back button over the rows' tiles, the title where their names
    // start.
    let back_start = ROW_PADDING + SLOT_WIDTH / 2.0 - BACK_SIZE / 2.0;
    let found: Vec<&RecentFile> = found(recent, &start.query).collect();
    // A row whose picture was out of date has dropped back to its tile.
    // Say so in the heading, which keeps its height: a line added above
    // the list would move the rows under the pointer and start the list
    // again from its top, and the second click would open another file.
    let stale = previews.on
        && found
            .iter()
            .any(|f| previews.previews.tile_revealed(&f.path));
    let heading = if stale {
        ui::styled(prev::fl!("app-preview-stale"), Type::BodySmall)
    } else {
        ui::styled(prev::fl!("app-start-recent-files"), Type::TitleLarge)
    };
    let header = row![back, heading]
        .height(BACK_SIZE)
        .spacing(TEXT_START - back_start - BACK_SIZE)
        .padding(ui::dir::padding(0.0, 0.0, 0.0, back_start))
        .align_y(Center);
    // Return opens the first file shown, if the window still shows it
    // first by the time Return is handled.
    let mut input = text_input(&prev::fl!("app-start-search"), &start.query)
        .align_x(ui::dir::input_align(&start.query))
        .id(start.search.clone())
        .on_input(move |query| Message::StartQuery(id, query));
    if let Some(first) = found.first() {
        let shown = previews.of(first).map(|(key, pic)| (key.clone(), pic.hash));
        input = input.on_submit(Message::StartOpenFirst(
            id,
            start.query.clone(),
            first.path.clone(),
            shown,
        ));
    }
    let search = component::search_bar(input, Vec::new(), Fill);
    // Outlined, as the search bar's fill is close to the page's color.
    let search = container(search)
        .padding(1)
        .style(|theme: &Theme| container::Style {
            border: border::Border {
                color: ui::faded(Scheme::of(theme).on_surface, DIVIDER_OPACITY),
                width: 1.0,
                radius: shape::FULL.into(),
            },
            ..container::Style::default()
        });
    let list: Element<'a, Message> = if found.is_empty() {
        container(
            column![
                icon::icon(Icon::Search, 32).style(style::on_surface_variant),
                ui::styled(prev::fl!("app-start-no-matches"), Type::TitleMedium)
                    .style(style::on_surface_variant),
            ]
            .spacing(8)
            .align_x(Center),
        )
        .center_x(Fill)
        .padding([48, 0])
        .into()
    } else {
        let scroll = component::scroll(rows(found, previews, width))
            .on_scroll(move |viewport| Message::StartScrolled(id, viewport.absolute_offset().y));
        if previews.on {
            let viewport = iced::widget::sensor(scroll)
                .on_resize(move |size| Message::StartViewport(id, size.height));
            card(viewport).width(Fill).into()
        } else {
            card(scroll).width(Fill).into()
        }
    };
    container(column![header, search, list].spacing(16).width(width))
        .center_x(Fill)
        .height(Fill)
        .padding(Padding {
            top: 20.0,
            bottom: SIDE_ROOM,
            ..Padding::ZERO
        })
        .style(style::surface)
        .into()
}

/// `content` in a rounded card a step off the window's background.
fn card<'a>(content: impl Into<Element<'a, Message>>) -> container::Container<'a, Message> {
    container(content).style(|theme: &Theme| {
        let scheme = Scheme::of(theme);
        container::Style {
            background: Some(card_color(&scheme).into()),
            border: border::rounded(shape::MEDIUM),
            text_color: Some(scheme.on_surface),
            ..container::Style::default()
        }
    })
}

fn card_color(scheme: &Scheme) -> Color {
    scheme.surface_container
}

/// The lines between a card's rows: the text color, faint, so they take
/// the card's own hue.
fn divider(theme: &Theme) -> rule::Style {
    rule::Style {
        color: ui::faded(Scheme::of(theme).on_surface, DIVIDER_OPACITY),
        ..style::divider(theme)
    }
}

const DIVIDER_OPACITY: f32 = 0.1;

/// The rows for `files` in a card `width` wide, with dividers between
/// them from where their text starts.
fn rows<'a>(
    files: impl IntoIterator<Item = &'a RecentFile>,
    previews: Pictures<'a>,
    width: f32,
) -> iced::widget::Column<'a, Message> {
    let files: Vec<&RecentFile> = files.into_iter().collect();
    let last = files.len().saturating_sub(1);
    let text_width = (width - TEXT_START - ROW_PADDING - 1.0).max(0.0);
    let mut list = column![];
    for (index, file) in files.into_iter().enumerate() {
        if index > 0 {
            list = list.push(
                container(rule::horizontal(DIVIDER).style(divider))
                    .padding(ui::dir::padding(0.0, 0.0, 0.0, TEXT_START)),
            );
        }
        let preview = previews.of(file);
        list = list.push(recent_row(
            file,
            preview,
            text_width,
            index == 0,
            index == last,
        ));
    }
    list.width(Fill)
}

/// A recent file's row: its tile or `preview`, then its name over its
/// folder, each shortened to `text_width` where needed. Its highlight
/// follows the card's corners when it is the `first` or `last` row.
fn recent_row<'a>(
    file: &'a RecentFile,
    preview: Option<(&preview::Key, &preview::Picture)>,
    text_width: f32,
    first: bool,
    last: bool,
) -> Element<'a, Message> {
    let name = fitted(file.name(), text_width, Type::TitleSmall, Cut::Middle);
    let folder = fitted(file.folder(), text_width, Type::BodySmall, Cut::Start);
    let glyph = match preview {
        Some((_, pic)) => preview_slot(&pic.handle),
        None => tile(Tile::of(&file.path)),
    };
    // Keep the clicked picture’s fingerprint even if the cache changes before dispatch.
    let activate = match preview {
        Some((key, pic)) => Message::StartOpenShown(key.clone(), pic.hash),
        None => Message::External(External::OpenPaths(vec![file.path.clone()])),
    };
    let labels = column![
        ui::aligned(
            ui::styled(name, Type::TitleSmall)
                .wrapping(text::Wrapping::None)
                .style(|theme: &Theme| text::Style {
                    color: Some(theme.palette().text)
                })
        ),
        ui::aligned(
            ui::styled(folder, Type::BodySmall)
                .wrapping(text::Wrapping::None)
                .style(style::on_surface_variant)
        ),
    ];
    let content = container(row![glyph, labels].spacing(SLOT_GAP).align_y(Center))
        .padding([0.0, ROW_PADDING])
        .height(Fill)
        .align_y(Center);
    let radius = |round: bool| if round { shape::MEDIUM } else { 0.0 };
    let corners = border::Radius {
        top_left: radius(first),
        top_right: radius(first),
        bottom_right: radius(last),
        bottom_left: radius(last),
    };
    let row = iced::widget::button(content)
        .padding(0)
        .width(Fill)
        .height(ROW_HEIGHT)
        .style(move |theme: &Theme, status| {
            let scheme = Scheme::of(theme);
            let layer = match status {
                iced::widget::button::Status::Hovered => state_layer::HOVERED,
                iced::widget::button::Status::Pressed => state_layer::PRESSED,
                _ => 0.0,
            };
            iced::widget::button::Style {
                background: (layer > 0.0).then(|| ui::faded(scheme.on_surface, layer).into()),
                text_color: scheme.on_surface,
                border: border::Border {
                    radius: corners,
                    ..border::Border::default()
                },
                ..iced::widget::button::Style::default()
            }
        })
        .on_press(activate);
    // Iced retains button press state across redraws. Give pictured input a
    // distinct widget tree: a release after a recheck or switch change
    // must never activate the ordinary tile that replaced the picture.
    let row: Element<'a, Message> = if preview.is_some() {
        column![row].width(Fill).into()
    } else {
        row.into()
    };
    // The list can change while the mouse is down: a late read of the
    // recent files can drop the row above or swap two. A press belongs to
    // the file and the picture it was made on; over anything else the
    // release opens nothing.
    let target = (
        file.path.clone(),
        preview.map(|(key, pic)| (key.clone(), pic.hash)),
    );
    let row = ui::bound::Bound::new(target, row);
    component::tip(row, file.path.to_string_lossy())
}

/// The kinds of file a tile shows, by extension, so tiles show at once
/// without reading the files, which can live in cloud storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tile {
    Pdf,
    Image,
    Text,
    Other,
}

impl Tile {
    fn of(path: &Path) -> Self {
        let extension = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Self::Pdf,
            ext if filetype::MARKDOWN_EXTENSIONS.contains(&ext) => Self::Text,
            ext if filetype::EXTENSIONS.contains(&ext) => Self::Image,
            _ => Self::Other,
        }
    }

    fn symbol(self) -> Icon {
        match self {
            Self::Pdf => Icon::PictureAsPdf,
            Self::Image => Icon::Image,
            Self::Text => Icon::StickyNote,
            Self::Other => Icon::Draft,
        }
    }

    /// The tile's fill and its symbol's color, from the theme's solid
    /// roles, so the three kinds read as three clear colors in light and
    /// dark: PDFs the tertiary container (orange), images the secondary
    /// (blue), Markdown the success color (green), each with the color
    /// made for text on it; anything else the highest surface, which is
    /// close to the card's color and so takes an outline.
    fn colors(self, theme: &Theme) -> (Color, Color, Option<Color>) {
        let scheme = Scheme::of(theme);
        match self {
            Self::Pdf => (
                scheme.tertiary_container,
                scheme.on_tertiary_container,
                None,
            ),
            Self::Image => (scheme.secondary, scheme.on_secondary, None),
            Self::Text => {
                let success = theme.extended_palette().success.base;
                (success.color, success.text, None)
            }
            Self::Other => (
                scheme.surface_container_highest,
                scheme.on_surface_variant,
                Some(scheme.outline_variant),
            ),
        }
    }
}

/// A tile filling a row's slot, in `kind`'s colors with its symbol, filled
/// and centered, its corners a little rounded.
fn tile<'a>(kind: Tile) -> Element<'a, Message> {
    container(
        icon::filled(kind.symbol(), TILE_SYMBOL).style(move |theme: &Theme| text::Style {
            color: Some(kind.colors(theme).1),
        }),
    )
    .center_x(SLOT_WIDTH)
    .center_y(SLOT_HEIGHT)
    .style(move |theme: &Theme| {
        let (fill, _, edge) = kind.colors(theme);
        container::Style {
            background: Some(fill.into()),
            border: border::Border {
                color: edge.unwrap_or(Color::TRANSPARENT),
                width: if edge.is_some() { PREVIEW_BORDER } else { 0.0 },
                radius: shape::EXTRA_SMALL.into(),
            },
            ..container::Style::default()
        }
    })
    .into()
}

/// The size a preview `width` by `height` pixels shows at: as large as
/// fits in the slot inside its border, keeping its shape.
fn preview_size(width: u32, height: u32) -> Size {
    let (most_wide, most_high) = (
        SLOT_WIDTH - 2.0 * PREVIEW_BORDER,
        SLOT_HEIGHT - 2.0 * PREVIEW_BORDER,
    );
    let (width, height) = (width.max(1) as f32, height.max(1) as f32);
    let scale = (most_wide / width).min(most_high / height);
    Size::new((width * scale).round(), (height * scale).round())
}

/// A preview in a row's slot, centered, with a thin border so a white
/// page shows its edge on light and dark cards.
fn preview_slot<'a>(handle: &image::Handle) -> Element<'a, Message> {
    let (width, height) = match handle {
        image::Handle::Rgba { width, height, .. } => (*width, *height),
        _ => (preview::MOST_WIDE, preview::MOST_HIGH),
    };
    let size = preview_size(width, height);
    let radius = shape::EXTRA_SMALL;
    let picture = image(handle.clone())
        .width(size.width)
        .height(size.height)
        .content_fit(iced::ContentFit::Fill)
        .border_radius(radius - PREVIEW_BORDER);
    let framed = container(picture)
        .padding(PREVIEW_BORDER)
        .style(move |theme: &Theme| container::Style {
            border: border::Border {
                color: Scheme::of(theme).outline_variant,
                width: PREVIEW_BORDER,
                radius: radius.into(),
            },
            ..container::Style::default()
        });
    container(framed)
        .center_x(SLOT_WIDTH)
        .center_y(SLOT_HEIGHT)
        .into()
}

/// Where text too wide for its place loses characters.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Cut {
    /// From the middle of a file's name, keeping its extension.
    Middle,
    /// From the start of a folder's path, keeping its last folders.
    Start,
}

const ELLIPSIS: &str = "…";

/// How much of the shortening already done to keep: plenty for a window's
/// rows at a few widths.
const FITTED_KEPT: usize = 512;

thread_local! {
    /// Text already shortened, by text, width and cut, so views made again
    /// do not measure it again.
    static FITTED: RefCell<HashMap<(String, u32, u8, Cut), String>> = RefCell::new(HashMap::new());
}

/// `content` shortened to `width` in `style`, remembered.
fn fitted(content: String, width: f32, style: Type, cut: Cut) -> String {
    let key = (content, width.to_bits(), style as u8, cut);
    if let Some(done) = FITTED.with_borrow(|fitted| fitted.get(&key).cloned()) {
        return done;
    }
    let done = match cut {
        Cut::Middle => middle_ellipsis(&key.0, width, style),
        Cut::Start => leading_ellipsis(&key.0, width, style),
    };
    FITTED.with_borrow_mut(|fitted| {
        if fitted.len() >= FITTED_KEPT {
            fitted.clear();
        }
        fitted.insert(key, done.clone());
    });
    done
}

/// Whether `content` fits in `width` in `style`.
fn fits(content: &str, width: f32, style: Type) -> bool {
    ui::font::measure(content, style) <= width
}

/// The largest count up to `most` for which `fits` holds, given that it
/// holds for fewer whenever it holds for more; `None` if not even for
/// zero.
fn most_that_fit(most: usize, fits: impl Fn(usize) -> bool) -> Option<usize> {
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
fn middle_ellipsis(name: &str, width: f32, style: Type) -> String {
    if fits(name, width, style) {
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
    match most_that_fit(graphemes.len(), |count| fits(&kept(count), width, style)) {
        Some(count) => kept(count),
        None => trailing_ellipsis(name, width, style),
    }
}

/// `content`'s start that fits in `width`, then an ellipsis.
fn trailing_ellipsis(content: &str, width: f32, style: Type) -> String {
    let graphemes: Vec<&str> = content.graphemes(true).collect();
    let kept = |count: usize| format!("{}{ELLIPSIS}", graphemes[..count].concat().trim_end());
    kept(most_that_fit(graphemes.len(), |count| fits(&kept(count), width, style)).unwrap_or(0))
}

/// A name's stem and its extension, dot included; no extension for names
/// such as ".profile" or extensions too long to be one.
fn split_extension(name: &str) -> (&str, &str) {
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
fn leading_ellipsis(path: &str, width: f32, style: Type) -> String {
    if fits(path, width, style) {
        return path.to_owned();
    }
    let separator = std::path::MAIN_SEPARATOR_STR;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Measures with the interface's own fonts.
    fn load_fonts() {
        use std::sync::Once;
        static FONTS: Once = Once::new();
        FONTS.call_once(|| {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .unwrap();
            for font in ui::font::files() {
                system.load_font(font);
            }
        });
    }

    #[test]
    fn recent_labels_use_the_home_folder_and_file_type() {
        let home = prev_store::paths::home().unwrap();
        assert_eq!(shown_path(&home.join("Documents")), "~/Documents");
        assert_eq!(shown_path(Path::new("/Volumes/Files")), "/Volumes/Files");
    }

    #[test]
    fn tiles_follow_the_file_type() {
        for (name, tile, symbol) in [
            ("paper.PDF", Tile::Pdf, Icon::PictureAsPdf),
            ("scan.HEIC", Tile::Image, Icon::Image),
            ("photo.jpeg", Tile::Image, Icon::Image),
            ("drawing.svg", Tile::Image, Icon::Image),
            ("notes.MKDN", Tile::Text, Icon::StickyNote),
            ("README.md", Tile::Text, Icon::StickyNote),
            ("untitled", Tile::Other, Icon::Draft),
            ("archive.zip", Tile::Other, Icon::Draft),
        ] {
            assert_eq!(Tile::of(Path::new(name)), tile, "{name}");
            assert_eq!(tile.symbol(), symbol, "{name}");
        }
        // In the light and dark themes, the three kinds are three clear
        // colors apart, each standing out from the card, with its symbol
        // clear on it; anything else is a quiet neutral with an outline.
        for dark in [false, true] {
            let theme = test_theme(dark);
            let card = card_color(&Scheme::of(&theme));
            let kinds = [Tile::Pdf, Tile::Image, Tile::Text];
            for kind in kinds {
                let (fill, glyph, edge) = kind.colors(&theme);
                assert!(edge.is_none(), "{kind:?} {dark}");
                assert!(
                    contrast(fill, card) >= 1.8,
                    "{kind:?} on the card, dark {dark}"
                );
                assert!(contrast(glyph, fill) >= 3.0, "{kind:?} symbol, dark {dark}");
                assert!(saturation(fill) >= 0.3, "{kind:?} colorful, dark {dark}");
            }
            for (index, first) in kinds.iter().enumerate() {
                for second in &kinds[index + 1..] {
                    let apart = hue_apart(first.colors(&theme).0, second.colors(&theme).0);
                    assert!(apart >= 60.0, "{first:?} {second:?} dark {dark}: {apart}");
                }
            }
            let (fill, glyph, edge) = Tile::Other.colors(&theme);
            assert!(saturation(fill) < 0.3 && edge.is_some());
            assert!(contrast(glyph, fill) >= 3.0);
        }
    }

    /// Uses the system appearance and accent with the app's theme selection.
    fn test_theme(dark: bool) -> Theme {
        let settings = Settings {
            appearance: Appearance::System,
            system_accent: true,
            ..Settings::default()
        };
        let accent = iced::futures::executor::block_on(prev::portal::accent_color())
            .map(|(red, green, blue)| Color::from_rgb8(red, green, blue));
        let (seed, dark) = theme_choice(&settings, None, accent, dark);
        ui::scheme::theme("prev".into(), seed, dark)
    }

    fn luminance(color: Color) -> f32 {
        let linear = |c: f32| {
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    /// The WCAG contrast ratio of two colors.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn hue_and_saturation(color: Color) -> (f32, f32) {
        let (r, g, b) = (color.r, color.g, color.b);
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = most - least;
        let saturation = if most == 0.0 { 0.0 } else { chroma / most };
        if chroma == 0.0 {
            return (0.0, saturation);
        }
        let hue = if most == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if most == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
        (hue * 60.0, saturation)
    }

    fn saturation(color: Color) -> f32 {
        hue_and_saturation(color).1
    }

    /// How far apart two colors' hues are, in degrees.
    fn hue_apart(a: Color, b: Color) -> f32 {
        let apart = (hue_and_saturation(a).0 - hue_and_saturation(b).0).abs();
        apart.min(360.0 - apart)
    }

    #[test]
    fn previews_fit_the_slot_keeping_their_shape() {
        // A letter page, at the most pixels.
        assert_eq!(preview_size(56, 84), Size::new(28.0, 42.0));
        // A wide photo, and a tiny square shown as large as fits.
        assert_eq!(preview_size(68, 51), Size::new(34.0, 26.0));
        assert_eq!(preview_size(4, 4), Size::new(34.0, 34.0));
    }

    #[test]
    fn names_that_fit_stay_whole() {
        load_fonts();
        for name in ["Field Notes.pdf", "notes", "Café crème.md"] {
            assert_eq!(middle_ellipsis(name, 400.0, Type::TitleSmall), name);
            assert_eq!(leading_ellipsis(name, 400.0, Type::BodySmall), name);
        }
    }

    #[test]
    fn long_names_lose_their_middle_and_keep_their_extension() {
        load_fonts();
        let name = "Biodiversity, Land Use, and Long-Term Trends in Coastal Vegetation.pdf";
        for width in [360.0, 240.0, 120.0] {
            let short = middle_ellipsis(name, width, Type::TitleSmall);
            assert!(
                ui::font::measure(&short, Type::TitleSmall) <= width,
                "{short}"
            );
            assert!(short.starts_with("Bio"), "{short}");
            assert!(short.ends_with("tion.pdf"), "{short}");
            assert_eq!(short.matches(ELLIPSIS).count(), 1, "{short}");
            // Spaces next to the ellipsis go.
            assert!(!short.contains(" …") && !short.contains("… "), "{short}");
        }
        // With no room for the extension, the name's start is kept.
        let short = middle_ellipsis(name, 30.0, Type::TitleSmall);
        assert!(short.ends_with(ELLIPSIS), "{short}");
        assert!(
            ui::font::measure(&short, Type::TitleSmall) <= 30.0,
            "{short}"
        );
    }

    #[test]
    fn long_folders_keep_their_last_folders() {
        load_fonts();
        let folder = "~/Documents/Sample Archive/Printed Guides and Reference Materials/Reference Files/Field Notes";
        let short = leading_ellipsis(folder, 260.0, Type::BodySmall);
        assert!(
            ui::font::measure(&short, Type::BodySmall) <= 260.0,
            "{short}"
        );
        assert!(short.starts_with("…/"), "{short}");
        assert!(short.ends_with("/Reference Files/Field Notes"), "{short}");
        // A last folder too wide alone keeps its end.
        let short = leading_ellipsis("~/A very long folder name indeed", 80.0, Type::BodySmall);
        assert!(
            short.starts_with(ELLIPSIS) && short.ends_with("indeed"),
            "{short}"
        );
        assert!(
            ui::font::measure(&short, Type::BodySmall) <= 80.0,
            "{short}"
        );
    }

    #[test]
    fn shortening_keeps_characters_whole() {
        load_fonts();
        // "é" as e and a combining accent, a flag of two code points, and
        // CJK, cut at every width.
        let name = "Re\u{301}sume\u{301} 🇨🇦 日本語のファイル名がとても長い.pdf";
        let graphemes: Vec<&str> = name.graphemes(true).collect();
        for width in (20..200).step_by(7) {
            let width = width as f32;
            let short = middle_ellipsis(name, width, Type::TitleSmall);
            for piece in short.split(ELLIPSIS) {
                for grapheme in piece.graphemes(true) {
                    assert!(graphemes.contains(&grapheme), "{short}: {grapheme:?}");
                }
            }
            let folder = leading_ellipsis(&format!("~/{name}"), width, Type::BodySmall);
            for grapheme in folder.trim_start_matches(ELLIPSIS).graphemes(true) {
                assert!(
                    grapheme == "/" || grapheme == "~" || graphemes.contains(&grapheme),
                    "{folder}: {grapheme:?}"
                );
            }
        }
    }

    #[test]
    fn extensions_are_short_and_after_a_name() {
        assert_eq!(split_extension("paper.pdf"), ("paper", ".pdf"));
        assert_eq!(split_extension("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split_extension(".profile"), (".profile", ""));
        assert_eq!(
            split_extension("Notes v2. Final draft"),
            ("Notes v2. Final draft", "")
        );
        assert_eq!(split_extension("untitled"), ("untitled", ""));
    }

    #[test]
    fn search_needs_every_word_in_the_name_or_folder() {
        let (name, folder) = ("Field Survey Guide.pdf", "~/Documents/Field Research");
        assert!(matches("", name, folder));
        assert!(matches("survey", name, folder));
        assert!(matches("SURVEY guide", name, folder));
        assert!(matches("  survey   research ", name, folder));
        assert!(!matches("survey geology", name, folder));
        assert!(matches("ÉTÉ", "été.png", "~"));
        let recent: Vec<RecentFile> = ["/a/Exam.pdf", "/b/Notes.md", "/exam/photo.png"]
            .into_iter()
            .map(|path| RecentFile {
                path: PathBuf::from(path),
                preview: None,
            })
            .collect();
        let names = |query| {
            found(&recent, query)
                .map(|file| file.name())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("exam"), ["Exam.pdf", "photo.png"]);
        assert_eq!(names("md"), ["Notes.md"]);
        assert!(names("zebra").is_empty());
    }

    #[test]
    fn the_compact_view_shows_five_and_offers_the_rest() {
        let tall = window_size(12).height - TITLE_BAR;
        for (count, shown, more) in [(1, 1, false), (5, 5, false), (6, 5, true), (12, 5, true)] {
            assert_eq!(compact_rows(count, tall), shown, "{count}");
            assert_eq!(more_than_shown(count, compact_rows(count, tall)), more);
        }
        // A shorter window shows fewer rows, and Show All for the rest.
        let short = min_size(5).unwrap().height - TITLE_BAR;
        assert_eq!(compact_rows(5, short), 2);
        assert!(more_than_shown(5, compact_rows(5, short)));
        assert_eq!(compact_rows(5, 10.0), 1);
    }

    /// A page or picture for the render test's files: white, a colored
    /// band across its top, and gray lines of "text" below.
    fn sample_picture(width: u32, height: u32, band: [u8; 3]) -> ::image::RgbaImage {
        let mut picture = ::image::RgbaImage::from_pixel(width, height, ::image::Rgba([255; 4]));
        let margin = width / 10;
        let step = (height / 40).max(1);
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            let row = y / step;
            if y < height / 6 {
                *pixel = ::image::Rgba([band[0], band[1], band[2], 255]);
            } else if y > height / 4 && y < height - margin && row.is_multiple_of(2) {
                // Lines of differing length, as paragraphs end.
                let end = width - margin - (row * 37 % 5) * (width / 12);
                if x >= margin && x < end {
                    *pixel = ::image::Rgba([150, 150, 150, 255]);
                }
            }
        }
        picture
    }

    /// Draws start windows in prev's theme, light and dark, as PNG files
    /// in the folder `PREV_START_RENDERS` names: without recent files,
    /// with 2, 5 (one row under the pointer) and 12, at the smallest
    /// size, and the full list with a search that finds files and one
    /// that finds none. Rows show previews of small sample files made as
    /// the app makes them, except a PDF whose preview is still being made,
    /// and files without previews, which show their tiles; one picture
    /// shows the tiles alone.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "draws pictures to look at"]
    fn draw_start_windows() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let Some(out) = std::env::var_os("PREV_START_RENDERS") else {
            return;
        };
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        load_fonts();
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(ui::font::DEFAULT_SIZE),
            Some("tiny-skia"),
        ))
        .unwrap();
        let home = prev_store::paths::home().unwrap();
        let samples = tempfile::tempdir().unwrap();
        let files = [
            (
                "Documents/Sample Archive/Printed Guides and Reference Materials/Reference Files/Field Notes",
                "Biodiversity, Land Use, and Long-Term Trends in Coastal Vegetation.pdf",
            ),
            (
                "Documents/Field Research/Field Notes",
                "Field Survey Guide.pdf",
            ),
            ("Pictures/Screenshots", "Sample capture.png"),
            ("Documents/Notes", "Week 12 notes.md"),
            ("Downloads", "Lab report — final draft (graded).pdf"),
            ("Documents/Sample Projects", "Case study 3.pdf"),
            ("Pictures", "photo.heic"),
            ("Documents", "Résumé.pdf"),
            ("Desktop", "diagram.svg"),
            ("Documents/Receipts", "receipt.jpg"),
            ("Downloads", "syllabus.pdf"),
            ("Documents", "README.md"),
        ];
        // Sample contents: PDF pages, portrait and landscape, a screenshot
        // and a receipt; the rest stay empty, as no preview is made of them.
        let contents: HashMap<&str, ::image::RgbaImage> = HashMap::from([
            (files[0].1, sample_picture(612, 792, [40, 90, 160])),
            (files[1].1, sample_picture(612, 792, [180, 60, 50])),
            (files[2].1, sample_picture(1440, 900, [60, 60, 70])),
            (files[4].1, sample_picture(612, 792, [30, 130, 90])),
            (files[5].1, sample_picture(792, 612, [200, 140, 40])),
            (files[7].1, sample_picture(612, 792, [90, 90, 90])),
            (files[9].1, sample_picture(500, 1100, [230, 230, 230])),
            (files[10].1, sample_picture(612, 792, [120, 70, 160])),
        ]);
        // The second file's preview is still being made.
        let loading = files[1].1;
        let mut previews = Previews::default();
        let no_windows = BTreeMap::new();
        let recent: Vec<RecentFile> = files
            .iter()
            .map(|(folder, name)| {
                let sample = samples.path().join(name);
                let path = home.join(folder).join(name);
                match contents.get(name) {
                    Some(picture) if name.ends_with(".pdf") => {
                        let bitmap = prev_pdf::engine::Bitmap {
                            width: picture.width(),
                            height: picture.height(),
                            pixels: picture.as_raw().clone(),
                        };
                        let size = prev_pdf::geometry::Size::new(
                            picture.width() as f32,
                            picture.height() as f32,
                        );
                        std::fs::write(
                            &sample,
                            prev_pdf::image_page_document(&bitmap, size).unwrap(),
                        )
                        .unwrap();
                    }
                    Some(picture) => ::image::DynamicImage::ImageRgba8(picture.clone())
                        .into_rgb8()
                        .save(&sample)
                        .unwrap(),
                    None => std::fs::write(&sample, []).unwrap(),
                }
                let key = preview::Key::at(&path);
                if *name != loading {
                    let made = preview::render_here(&sample);
                    assert_eq!(
                        matches!(made, preview::Made::Picture(..)),
                        contents.contains_key(name),
                        "{name}"
                    );
                    let _ = previews.want([key.clone()]);
                    let _ = previews.made(key.clone(), None, made, true);
                }
                RecentFile {
                    path,
                    preview: Some(key),
                }
            })
            .collect();
        let tiles_only = Previews::default();
        // One of each kind of tile, in one list.
        let mixed: Vec<RecentFile> = [
            "Documents/Field Research/Field Notes/Field Survey Guide.pdf",
            "Pictures/Lab photos/IMG_2041.HEIC",
            "Documents/Notes/Week 12 notes.md",
            "Documents/Grades/Spring roster.xlsx",
        ]
        .iter()
        .map(|path| RecentFile {
            path: home.join(path),
            preview: None,
        })
        .collect();
        let id = window::Id::unique();
        let search = |all: bool, query: &str| Start {
            all,
            query: query.to_owned(),
            ..Start::default()
        };
        let cases: Vec<(&str, usize, Start, Size, Option<iced::Point>)> = vec![
            ("0-recents", 0, Start::default(), window_size(0), None),
            ("2-recents", 2, Start::default(), window_size(2), None),
            ("5-recents", 5, Start::default(), window_size(5), None),
            ("5-recents-tiles", 5, Start::default(), window_size(5), None),
            ("4-kinds-tiles", 4, Start::default(), window_size(4), None),
            (
                "5-recents-hover",
                5,
                Start::default(),
                window_size(5),
                Some(iced::Point::new(
                    320.0,
                    TITLE_BAR
                        + MARGIN
                        + TOP_HEIGHT
                        + SECTION_GAP
                        + HEADING_HEIGHT
                        + HEADING_GAP
                        + ROW_HEIGHT
                        + DIVIDER
                        + ROW_HEIGHT / 2.0,
                )),
            ),
            ("12-recents", 12, Start::default(), window_size(12), None),
            (
                "12-recents-smallest",
                12,
                Start::default(),
                min_size(12).unwrap(),
                None,
            ),
            (
                "full-list-query",
                12,
                search(true, "exam"),
                window_size(12),
                None,
            ),
            ("full-list-all", 12, search(true, ""), window_size(12), None),
            (
                "full-list-no-matches",
                12,
                search(true, "zebra"),
                window_size(12),
                None,
            ),
        ];
        for dark in [false, true] {
            let theme = test_theme(dark);
            for (name, count, start, size, pointer) in &cases {
                let content = iced::widget::column![
                    container(space())
                        .width(Fill)
                        .height(TITLE_BAR)
                        .style(style::chrome),
                    page(
                        id,
                        if name.starts_with("4-kinds") {
                            &mixed[..]
                        } else {
                            &recent[..*count]
                        },
                        Pictures::new(
                            if name.ends_with("tiles") {
                                &tiles_only
                            } else {
                                &previews
                            },
                            &no_windows,
                            true,
                        ),
                        start,
                    ),
                ];
                let mut interface =
                    UserInterface::build(content, *size, Cache::default(), &mut renderer);
                let cursor = pointer.map_or(iced::mouse::Cursor::Unavailable, |at| {
                    iced::mouse::Cursor::Available(at)
                });
                let mut messages = Vec::new();
                let _ = interface.update(
                    &[
                        iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                            position: pointer.unwrap_or_default(),
                        }),
                        iced::Event::Window(window::Event::RedrawRequested(
                            std::time::Instant::now(),
                        )),
                    ],
                    cursor,
                    &mut renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut messages,
                );
                interface.draw(
                    &mut renderer,
                    &theme,
                    &iced::advanced::renderer::Style {
                        text_color: theme.palette().text,
                    },
                    cursor,
                );
                let scale = 2.0;
                let pixels =
                    iced::Size::new((size.width * scale) as u32, (size.height * scale) as u32);
                let rgba = renderer.screenshot(pixels, scale, theme.palette().background);
                let mode = if dark { "dark" } else { "light" };
                ::image::RgbaImage::from_raw(pixels.width, pixels.height, rgba)
                    .unwrap()
                    .save(out.join(format!("{name}-{mode}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_real_row_press_uses_the_pictured_message_only_while_a_picture_is_shown() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let path = PathBuf::from("/fixture/student.pdf");
        let key = preview::Key::at(&path);
        let recent = [RecentFile {
            path: path.clone(),
            preview: Some(key.clone()),
        }];
        let mut previews = Previews::default();
        let _ = previews.want([key.clone()]);
        let _ = previews.made(
            key.clone(),
            Some(key.clone()),
            preview::Made::Picture(image::Handle::from_rgba(1, 1, vec![11, 0, 0, 255]), None),
            true,
        );
        let windows = BTreeMap::new();
        for (on, revealed) in [(false, false), (true, false), (true, true)] {
            if revealed {
                previews.reveal_tile(path.clone());
            }
            let row = rows(&recent, Pictures::new(&previews, &windows, on), CARD_WIDTH);
            let mut ui = UserInterface::build(
                row,
                Size::new(CARD_WIDTH, ROW_HEIGHT),
                Cache::default(),
                &mut renderer,
            );
            let button = iced::mouse::Button::Left;
            let mut messages = Vec::new();
            let _ = ui.update(
                &[
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)),
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(button)),
                ],
                iced::mouse::Cursor::Available(iced::Point::new(20.0, 20.0)),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            if on && !revealed {
                assert!(matches!(&messages[..], [Message::StartOpenShown(k,_)] if k == &key));
            } else {
                assert!(
                    matches!(&messages[..], [Message::External(External::OpenPaths(p))] if p == std::slice::from_ref(&path))
                );
            }
        }
    }

    #[test]
    fn releasing_a_picture_press_after_it_becomes_a_tile_never_opens_the_tile() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let path = PathBuf::from("/fixture/student.pdf");
        let key = preview::Key::at(&path);
        let recent = [RecentFile {
            path,
            preview: Some(key.clone()),
        }];
        let mut previews = Previews::default();
        let _ = previews.want([key.clone()]);
        let _ = previews.made(
            key.clone(),
            Some(key),
            preview::Made::Picture(image::Handle::from_rgba(1, 1, vec![11, 0, 0, 255]), None),
            true,
        );
        let empty = Previews::default();
        let windows = BTreeMap::new();
        let mut cache = Cache::default();
        let mut messages = Vec::new();
        let left = iced::mouse::Button::Left;
        for (previews, event) in [
            (&previews, iced::mouse::Event::ButtonPressed(left)),
            (&empty, iced::mouse::Event::ButtonReleased(left)),
        ] {
            let view = rows(&recent, Pictures::new(previews, &windows, true), CARD_WIDTH);
            let mut ui = UserInterface::build(
                view,
                Size::new(CARD_WIDTH, ROW_HEIGHT),
                cache,
                &mut renderer,
            );
            let _ = ui.update(
                &[iced::Event::Mouse(event)],
                iced::mouse::Cursor::Available(iced::Point::new(20.0, 20.0)),
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            cache = ui.into_cache();
        }
        assert!(
            messages.is_empty(),
            "a press begun on a picture activated the replacement tile"
        );
    }

    #[test]
    fn full_list_measures_the_scroll_widget_only_with_previews_on() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let size = Size::new(640.0, 400.0);
        let recent: Vec<_> = (0..30)
            .map(|n| RecentFile {
                path: format!("/{n}.pdf").into(),
                preview: None,
            })
            .collect();
        let start = Start {
            all: true,
            ..Start::default()
        };
        let no_windows = BTreeMap::new();
        let previews = Previews::default();
        let id = window::Id::unique();
        for on in [false, true] {
            let page = full_list(
                id,
                &recent,
                Pictures::new(&previews, &no_windows, on),
                &start,
                460.0,
            );
            let mut interface = UserInterface::build(page, size, Cache::default(), &mut renderer);
            let mut messages = Vec::new();
            let _ = interface.update(
                &[iced::Event::Window(window::Event::RedrawRequested(
                    std::time::Instant::now(),
                ))],
                iced::mouse::Cursor::Unavailable,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            let viewport = messages.iter().find_map(|m| match m {
                Message::StartViewport(window, height) if *window == id => Some(*height),
                _ => None,
            });
            if on {
                let height = viewport.expect("scroll widget reported its size");
                assert!(
                    (height - (size.height - 20.0 - SIDE_ROOM - BACK_SIZE - 42.0 - 32.0)).abs()
                        <= 1.0,
                    "{height}"
                );
            } else {
                assert!(viewport.is_none());
            }
        }
    }

    /// The heights the window opens at are those the compact view lays
    /// out to.
    #[test]
    fn the_compact_view_is_as_tall_as_the_window_allows_for() {
        use iced::advanced::layout::Limits;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        load_fonts();
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(ui::font::DEFAULT_SIZE),
            Some("tiny-skia"),
        ))
        .unwrap();
        let recent: Vec<RecentFile> = (0..12)
            .map(|index| RecentFile {
                path: PathBuf::from(format!("/files/{index}.pdf")),
                preview: None,
            })
            .collect();
        for count in [1, 2, 5, 12] {
            let size = window_size(count);
            let height = size.height - TITLE_BAR;
            let previews = Previews::default();
            let no_windows = BTreeMap::new();
            let mut view = compact(
                window::Id::unique(),
                &recent[..count],
                Pictures::new(&previews, &no_windows, true),
                CARD_WIDTH,
                height,
            );
            let mut tree = Tree::new(&view);
            let node = view.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(Size::ZERO, Size::new(size.width, height)),
            );
            let content = node.children()[0].bounds();
            let rows = count.min(COMPACT_ROWS);
            assert!(
                (content.height - content_height(rows)).abs() < 0.5,
                "{count}: laid out {} for {}",
                content.height,
                content_height(rows)
            );
            assert!((content.y - MARGIN).abs() < 0.5, "{count}: {}", content.y);
        }
    }

    #[test]
    fn the_window_opens_as_before_without_recent_files() {
        assert_eq!(window_size(0), Size::new(640.0, 480.0));
        assert!(window_size(1).height < window_size(5).height);
        assert_eq!(window_size(5), window_size(12));
    }

    /// The window opens no smaller than its smallest size, whatever the
    /// count, and without recent files it has no smallest size.
    #[test]
    fn the_smallest_size_follows_the_count() {
        assert_eq!(min_size(0), None);
        for count in 1..=60 {
            let (open, min) = (window_size(count), min_size(count).unwrap());
            assert!(
                min.width <= open.width && min.height <= open.height,
                "{count}"
            );
            // The compact view lays out all its rows, or two, at the
            // smallest size.
            assert_eq!(
                compact_rows(count, min.height - TITLE_BAR),
                count.min(2),
                "{count}"
            );
        }
        // One file: the smallest size is the size it opens at.
        assert_eq!(min_size(1).unwrap().height, window_size(1).height);
        assert_eq!(min_size(2), min_size(50));
    }

    fn recent_at(paths: &[&str]) -> Vec<RecentFile> {
        paths
            .iter()
            .map(|path| RecentFile {
                path: PathBuf::from(path),
                preview: None,
            })
            .collect()
    }

    /// Return opens the file the full list showed first, and nothing if
    /// the list, the search or the view changed before it was handled.
    #[test]
    fn return_opens_only_the_file_shown_first() {
        let (a, b) = ("/class/A grade.md", "/class/B grade.md");
        let shown = recent_at(&[a, b]);
        let start = Start {
            all: true,
            query: "grade".into(),
            ..Start::default()
        };
        let first = found(&shown, &start.query).next().unwrap().path.clone();
        assert_eq!(first, Path::new(a));
        assert!(still_first(&shown, &start, "grade", &first));
        // The list refreshed with B first.
        assert!(!still_first(&recent_at(&[b, a]), &start, "grade", &first));
        // The search changed.
        let typed = Start {
            query: "grade A".into(),
            ..Start::default()
        };
        assert!(!still_first(
            &shown,
            &Start { all: true, ..typed },
            "grade",
            &first
        ));
        // Back to the compact view.
        let back = Start {
            all: false,
            query: "grade".into(),
            ..Start::default()
        };
        assert!(!still_first(&shown, &back, "grade", &first));
        // The list cleared.
        assert!(!still_first(&[], &start, "grade", &first));
    }

    /// Previews are asked for only for the rows shown, in order: the
    /// compact view's that fit, or the full list's rows that its search
    /// finds and that are scrolled into view.
    #[test]
    fn previews_are_wanted_for_shown_rows_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let files: Vec<RecentFile> = (0..12)
            .map(|i| {
                let path = root.join(format!("row{i}.pdf"));
                std::fs::write(&path, "%PDF").unwrap();
                let metadata = std::fs::metadata(&path).unwrap();
                RecentFile {
                    preview: preview::Key::of(&path, &metadata),
                    path,
                }
            })
            .collect();
        let row = ROW_HEIGHT + DIVIDER;
        let shown = |all, query: &str, scrolled_rows: f32, height: f32| {
            let start = Start {
                all,
                query: query.to_owned(),
                scrolled: scrolled_rows * row,
                viewport: height,
                ..Start::default()
            };
            let rows = rows_of(window::Id::unique(), &start, height, files.len());
            wanted_previews(&files, &rows)
                .into_iter()
                .map(|key| key.path)
                .collect::<Vec<_>>()
        };
        assert!(shown(true, "", 0.0, 0.0).is_empty());
        let paths = |all, query: &str| shown(all, query, 0.0, 2000.0);
        let all: Vec<PathBuf> = files.iter().map(|file| file.path.clone()).collect();
        assert_eq!(paths(false, ""), all[..COMPACT_ROWS]);
        assert_eq!(paths(true, ""), all);
        // A short window: the compact rows that fit; in the full list, the
        // rows scrolled into view and one more.
        let short = window_size(12).height - TITLE_BAR - 2.0 * row;
        assert_eq!(shown(false, "", 0.0, short), all[..COMPACT_ROWS - 2]);
        assert_eq!(shown(true, "", 3.0, 3.5 * row), all[3..7]);
        assert_eq!(shown(true, "", 3.5, 3.5 * row), all[3..7]);
        // Scrolled further than a shorter list goes: its last rows.
        assert_eq!(shown(true, "", 40.0, 3.5 * row), all[8..]);
        // A search shows, and so wants, only the rows it finds.
        assert_eq!(paths(true, "row11"), [all[11].clone()]);
        assert_eq!(
            paths(true, "row1"),
            [all[1].clone(), all[10].clone(), all[11].clone()]
        );
        assert!(paths(true, "nothing like it").is_empty());
    }

    #[test]
    fn search_finds_accents_however_they_are_stored() {
        // "Résumé" with é as one character, and as e and a combining mark.
        let composed = "R\u{e9}sum\u{e9}";
        let decomposed = "Re\u{301}sume\u{301}";
        assert!(matches(composed, &format!("{decomposed}.pdf"), "~"));
        assert!(matches(decomposed, &format!("{composed}.pdf"), "~"));
        assert!(matches("caf\u{e9}", "notes.md", "~/Cafe\u{301} cr\u{e8}me"));
        assert!(matches(
            "R\u{c9}SUM\u{c9}",
            &format!("{decomposed}.pdf"),
            "~"
        ));
        assert!(!matches("resume", &format!("{composed}.pdf"), "~"));
    }

    /// The folder shortening as it was, one more folder at a time, to
    /// check that the faster one gives the same.
    fn leading_ellipsis_one_by_one(path: &str, width: f32, style: Type) -> String {
        if fits(path, width, style) {
            return path.to_owned();
        }
        let separator = std::path::MAIN_SEPARATOR_STR;
        let parts: Vec<&str> = path.split(separator).collect();
        for start in 1..parts.len() {
            let shortened = format!("{ELLIPSIS}{separator}{}", parts[start..].join(separator));
            if fits(&shortened, width, style) {
                return shortened;
            }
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
    fn folder_shortening_matches_one_folder_at_a_time() {
        load_fonts();
        let home = "~/Documents/Sample Archive/Printed Guides and Reference Materials/Reference Files/Field Notes";
        for path in [
            home,
            "/Volumes/Files/Shared/Teaching/2026/Fall/Section 3/Grades",
            "~/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p",
            "~/Documents",
            "~/A very long folder name indeed",
        ] {
            for width in (20..400).step_by(13) {
                let width = width as f32;
                assert_eq!(
                    leading_ellipsis(path, width, Type::BodySmall),
                    leading_ellipsis_one_by_one(path, width, Type::BodySmall),
                    "{path} at {width}"
                );
            }
        }
    }

    /// A folder 400 deep, which took work growing with the square of its
    /// depth, shortens quickly to its last folders that fit.
    #[test]
    fn deep_folders_shorten_quickly() {
        load_fonts();
        let mut path = vec!["a"; 400].join("/");
        path.push_str("/Final folder");
        // Warm the font system.
        let _ = leading_ellipsis("~/x/y", 10.0, Type::BodySmall);
        let started = std::time::Instant::now();
        let short = leading_ellipsis(&path, 260.0, Type::BodySmall);
        let took = started.elapsed();
        assert!(
            short.starts_with("…/a/") && short.ends_with("/a/Final folder"),
            "{short}"
        );
        assert!(
            ui::font::measure(&short, Type::BodySmall) <= 260.0,
            "{short}"
        );
        assert_eq!(
            short,
            leading_ellipsis_one_by_one(&path, 260.0, Type::BodySmall)
        );
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
    }
}
