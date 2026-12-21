use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::{
    Id, button, container, mouse_area, operation, row, scrollable, space, stack, text, text_input,
};
use iced::{Center, Element, Fill, Task, Theme};

use super::{Action, MarkdownWindow, Message, position, step_size};
use crate::ui::reading::controls::{self, Control, Panel as Group};
use crate::ui::reading::rename::RenameController;
use crate::ui::reading::search_pill::{self, SearchPillSpec, StatusAttach};
use crate::ui::reading::{self as bar, Glyph, document as doc, laser, popover, reading_scroll};
use crate::ui::{self, Icon};

mod editor;
pub use editor::tips_sheet;
mod outline;
mod selection;
mod toolbar;

const OUTLINE_WIDTH: f32 = 232.;
const OUTLINE_MIN: f32 = 640.;
/// The contents list's 10-point padding on each side, the gutter its rows
/// leave for the scroll bar, and the row's 1-point right padding.
const OUTLINE_ROW_CHROME: f32 = 10. * 2. + OUTLINE_BAR_GUTTER + 1.;
/// The rows' tint (selected or hovered) stops this far from the list's right
/// edge. The sidebar scroll bar is 7 points wide when widened, 4.5 points in
/// from the edge, plus a dark-mode outline of at most 1 point: 12.5 points.
/// 17 leaves at least 4.5 points of paper between the tint and the bar.
/// The text keeps the same room as before (the row's right padding shrank
/// by as much as the gutter grew), so no heading moves or shortens.
pub(super) const OUTLINE_BAR_GUTTER: f32 = 17.;

/// The text a contents row shows: the heading itself, cut at the end with one
/// "…" when it does not fit the row's width after its indent. Headings are not
/// file names, so the file-name shortener (which keeps the part after the last
/// dot and cuts in the middle) must not be used: on "1. Cellular …" it took
/// everything after "1." for an extension and showed a bare "…".
pub(super) fn outline_label(
    heading: &str,
    indent: f32,
    font: iced::Font,
    sidebar_width: f32,
) -> String {
    let room = sidebar_width - OUTLINE_ROW_CHROME - indent;
    fit_end(heading, |s| doc::measure(s, 13., font) <= room)
}

/// Keeps as much of the start of `content` as fits, ending with one "…".
/// Never returns a bare "…": at least the first character stays.
pub(super) fn fit_end(content: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let content = content.trim();
    if fits(content) {
        return content.to_owned();
    }
    let ends: Vec<usize> = content
        .grapheme_indices(true)
        .map(|(start, g)| start + g.len())
        .collect();
    let cut = |n: usize| format!("{}…", content[..ends[n - 1]].trim_end());
    // Longest prefix (in characters) that still fits with its "…".
    let (mut low, mut high) = (1, ends.len().saturating_sub(1).max(1));
    while low < high {
        let middle = (low + high).div_ceil(2);
        if fits(&cut(middle)) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    cut(low)
}
const STEPPER: f32 = 96.;
const POINTER_SLOT: f32 = 76.;

#[derive(Debug, Clone)]
pub struct Selection {
    pub block: usize,
    pub range: std::ops::Range<usize>,
    pub text: String,
}

pub(super) fn highlight_selection(
    spans: super::find::Spans,
    selected: &std::ops::Range<usize>,
    color: iced::Color,
) -> super::find::Spans {
    let mut from = 0;
    let mut output = Vec::new();
    for span in spans {
        let to = from + span.text.len();
        let start = selected.start.clamp(from, to) - from;
        let end = selected.end.clamp(from, to) - from;
        if start < end && span.text.is_char_boundary(start) && span.text.is_char_boundary(end) {
            for (range, selected) in [
                (0..start, false),
                (start..end, true),
                (end..span.text.len(), false),
            ] {
                if range.is_empty() {
                    continue;
                }
                let mut part = span.clone();
                part.text = span.text[range].to_owned().into();
                if selected {
                    part.highlight = Some(iced::advanced::text::Highlight {
                        background: color.into(),
                        border: iced::border::rounded(3),
                    });
                }
                output.push(part);
            }
        } else {
            output.push(span);
        }
        from = to;
    }
    output
}

pub struct State {
    pub font_draft: Option<String>,
    font_id: Id,
    pub search: bool,
    /// Whether the search field has keyboard focus; only then does its
    /// frame show the 2 pt accent ring.
    pub search_focused: bool,
    pub(super) outline: bool,
    pub(super) outline_dirty: bool,
    pub outline_overlay: bool,
    pub(super) narrow: std::cell::Cell<bool>,
    pub name: Option<RenameController>,
    name_id: Id,
    pub hover_code: Option<usize>,
    pub copied_code: bool,
    copy_ticket: u64,
    pub context: Option<iced::Point>,
    /// Whether the right-click menu shows its View, Share and Print submenu.
    pub context_drill: bool,
    context_link: Option<String>,
    context_code: Option<String>,
    pub context_rich: Option<(String, super::rich::RichKind, Option<usize>)>,
    pub context_word: bool,
    pending_word_context: bool,
    pending_block_context: bool,
    context_block_hit: bool,
    context_revision: u64,
    context_cleared_selection: Option<Selection>,
    pub selection: Option<Selection>,
    pub hovered_link: Option<(usize, String)>,
    pub pan_mode: bool,
    pub modifiers: Modifiers,
    pub history_menu: Option<bool>,
    pub pill_dismissed: bool,
    pub pill_copied: bool,
    pub pill_copy_ticket: u64,
    pub pill_pointer: std::cell::Cell<Option<iced::Point>>,
    /// Window-space anchor recorded when a selection completes or a word is
    /// right-clicked, so Look Up from the floating margin pill stays on the word.
    pub lookup_window_point: std::cell::Cell<Option<(f64, f64)>>,
    pub selecting: std::cell::Cell<bool>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            font_draft: None,
            font_id: Id::unique(),
            search: false,
            search_focused: false,
            outline: false,
            outline_dirty: false,
            outline_overlay: false,
            narrow: std::cell::Cell::new(false),
            name: None,
            name_id: Id::unique(),
            hover_code: None,
            copied_code: false,
            copy_ticket: 0,
            context: None,
            context_drill: false,
            context_link: None,
            context_code: None,
            context_rich: None,
            context_word: false,
            pending_word_context: false,
            pending_block_context: false,
            context_block_hit: false,
            context_revision: 0,
            context_cleared_selection: None,
            selection: None,
            hovered_link: None,
            pan_mode: false,
            modifiers: Modifiers::empty(),
            history_menu: None,
            pill_dismissed: false,
            pill_copied: false,
            pill_copy_ticket: 0,
            pill_pointer: std::cell::Cell::new(None),
            lookup_window_point: std::cell::Cell::new(None),
            selecting: std::cell::Cell::new(false),
        }
    }
}

impl State {
    pub fn valid_size(&self, old: u8) -> u8 {
        self.font_draft
            .as_deref()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or(old, |size| size.clamp(10, 40))
    }
}

const BACK_BTN: f32 = 32.;

/// The Search pill's width in its drop-down, empty.
const SEARCH_OPEN: f32 = 262.;
/// The Search pill's width once a search is typed, room
/// allowing: the word, a four-digit match count, the arrows and Clear.
const SEARCH_TYPED: f32 = 320.;
/// A pill holding the word, Clear, both step arrows and a
/// match count of up to "8888 of 8888" beside it.
fn search_with_count() -> f32 {
    let count = crate::fl!("markdown-match", current = 8888usize, total = 8888usize);
    search_pill::widths(doc::SCALE, &count).1
}

#[derive(Debug, PartialEq)]
struct Layout {
    search_width: f32,
    stepper: bool,
    pan_inline: bool,
    laser_inline: bool,
    assistant_inline: bool,
    /// Back and Forward, on the bar together or both in `…`.
    forward_inline: bool,
    share_inline: bool,
    /// The outline button before Back (or, without Back, before the name).
    outline: bool,
    name_width: f32,
    /// Everything on the bar but the name, Search and the spaces around
    /// them, with the old six points before the name.
    fixed: f32,
    width: f32,
}

/// What the window is showing that decides which tools the bar has room for.
#[derive(Debug, Clone, Copy)]
struct Bar {
    outline: bool,
    active_search: bool,
    editing: bool,
    laser_active: bool,
    /// Full screen has no window buttons to leave room for.
    fullscreen: bool,
}

/// The stepper's room besides its own width: the clear room its
/// four equal spaces keep beside the ink of Back or Forward, the stepper's
/// outline, the name and Search.
const STEPPER_MARGINS: f32 = 12.;

/// The bar's layout for a name `name` points wide at most. The
/// text size stepper, Markdown's zoom, sits before the name only while its
/// four equal spaces each keep `doc::ZOOM_SPACE` with the name at its full
/// width (up to `doc::NAME_CAP`); otherwise it waits in the `…` menu.
///
/// With a second row under the bar (the tab row, or the edit
/// row), a match count hanging under Search would cover it, so while a
/// search is typed the Cursor and Hand pill steps into `…` when that is
/// what gives the field room for the count beside the word.
fn layout(width: f32, bar: Bar, name: f32, second_row: bool) -> Layout {
    let active_search = bar.active_search;
    let pick = |pan: bool| {
        if width >= 860. {
            let with = layout_with(width, bar, true, pan);
            let room = with.stepper_room();
            if room >= name.min(doc::NAME_CAP) {
                // A wide desktop field can use spare room after the actual
                // filename fits. Reserve the existing four clear spaces and
                // leave the active search's larger results budget intact.
                let growth = if !active_search && with.search_width >= 216. {
                    ((room - name) * 0.5).clamp(0., 320. - with.search_width)
                } else {
                    0.
                };
                return Layout {
                    name_width: with.name_width.min(room) - growth,
                    search_width: with.search_width + growth,
                    ..with
                };
            }
        }
        layout_with(width, bar, false, pan)
    };
    let first = pick(true);
    if active_search
        && second_row
        && first.pan_inline
        && first.search_width > doc::PITCH
        && first.search_width < search_with_count()
    {
        let roomier = pick(false);
        if roomier.search_width > first.search_width {
            return roomier;
        }
    }
    first
}

impl Layout {
    /// The widest the name may be while the stepper's four spaces keep
    /// `doc::ZOOM_SPACE`. The stepper's own six points of padding on each
    /// side, counted in `fixed`, join the spaces.
    fn stepper_room(&self) -> f32 {
        self.free_width() + 12. + STEPPER_MARGINS - 4. * doc::ZOOM_SPACE
    }

    fn free_width(&self) -> f32 {
        self.width - self.fixed + 6. - self.search_width
    }
}

fn layout_with(width: f32, bar: Bar, stepper: bool, pan_allowed: bool) -> Layout {
    let Bar {
        outline,
        active_search,
        editing,
        laser_active,
        fullscreen,
    } = bar;
    // Follows design spec §4.1 exact responsive collapse breakpoints (down to 420 pt).
    let pan_inline = pan_allowed && width >= 700.;
    // Laser stays in the `…` menu by default and only appears on the bar while active.
    let laser_inline = laser_active && !editing;
    // Let a typed search keep both step arrows and a four-digit count.
    let assistant_inline = width >= 660. && (!active_search || width >= 820.);
    let forward_inline = width >= 560.;
    let share_inline = width >= 480.;

    let lead = if outline { doc::LEADING } else { 0. };
    // Back and Forward move as a pair, as on the PDF bar: never Back alone.
    // The six points are the old room before the name, counted in `fixed`.
    let history_w = if forward_inline { 2. * BACK_BTN } else { 0. } + 6.;
    let right_tools = (if pan_inline { POINTER_SLOT } else { 0. })
        + (if laser_inline { doc::PITCH } else { 0. })
        + doc::PITCH // Pen
        + (if assistant_inline { doc::PITCH } else { 0. })
        + (if share_inline { doc::PITCH } else { 0. })
        + doc::PITCH; // More always stays on the bar
    let stepper_w = if stepper { STEPPER + 12. } else { 0. };
    let fixed =
        doc::leading_room(fullscreen) + lead + history_w + right_tools + stepper_w + doc::END + 8.;
    let room = (width - fixed - doc::NAME_FIRST - doc::NAME_GAP).max(0.);

    let idle = if width < 760. {
        doc::PITCH
    } else if width >= 1120. && room >= 216. {
        216.
    } else if width >= 1000. && room >= 184. {
        184.
    } else if room >= 122. {
        room.min(184.)
    } else {
        doc::PITCH
    };
    // A typed search widens the pill, the name giving way down
    // to its 80-point floor, so the word shows whole. A bar with only the
    // Search button keeps it: the word shows in its drop-down.
    let search_width = if active_search && idle > doc::PITCH {
        idle.max((room + doc::NAME_FIRST - 80.).min(SEARCH_TYPED))
    } else {
        idle
    };
    let after_name = (width - fixed - search_width).max(0.);
    let name_width =
        (after_name - doc::NAME_GAP.min((after_name - doc::NAME_FIRST).max(0.))).max(80.);
    // Only an active Split exit can reduce the available width below 420.
    let name_width = if width < 420. {
        (name_width - 12.).max(72.)
    } else {
        name_width
    };
    Layout {
        search_width,
        stepper,
        pan_inline,
        laser_inline,
        assistant_inline,
        forward_inline,
        share_inline,
        outline,
        name_width,
        fixed,
        width,
    }
}

impl MarkdownWindow {
    pub fn folder_blocked(&self) -> bool {
        self.export_open()
            || self
                .chrome
                .name
                .as_ref()
                .is_some_and(|n| n.phase != bar::rename::RenamePhase::Editing)
    }

    pub fn blocks_shortcut_input(&self) -> bool {
        self.export_open()
            || self.edit.active
            || self.edit.conflict_sheet
            || self.edit.pending_leave.is_some()
            || self.chrome.name.is_some()
            || self.tips
            || self.chrome.search
            || self.chrome.search_focused
            || self.chrome.font_draft.is_some()
            || self.overflow
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.laser.options_open
            || self.reading.split_options
    }

    pub fn scroll_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        if modifiers.control()
            && modifiers.logo()
            && matches!(key.as_ref(), Key::Character("d" | "D"))
            && self.chrome.selection.is_some()
        {
            return Some(Task::done(Message::LookUpSelected));
        }
        if modifiers.intersects(Modifiers::COMMAND | Modifiers::CTRL | Modifiers::ALT)
            || self.export_open()
            || self.edit.active
            || self.edit.conflict_sheet
            || self.edit.pending_leave.is_some()
            || self.chrome.name.is_some()
            || self.tips
        {
            return None;
        }
        if self.reading.locks.vertical
            && matches!(
                key,
                Key::Named(
                    Named::ArrowUp
                        | Named::ArrowDown
                        | Named::PageUp
                        | Named::PageDown
                        | Named::Space
                        | Named::Home
                        | Named::End
                )
            )
        {
            return Some(self.update(Message::Reading(
                crate::ui::reading::controls::Control::Blocked,
            )));
        }
        let page = (self.geometry.viewport - 32.).max(160.);
        let by = match key {
            Key::Named(Named::ArrowUp) => -40.,
            Key::Named(Named::ArrowDown) => 40.,
            Key::Named(Named::PageUp) => -page,
            Key::Named(Named::PageDown) => page,
            Key::Named(Named::Space) => {
                if modifiers.shift() {
                    -page
                } else {
                    page
                }
            }
            Key::Named(Named::Home) => return Some(self.to_y(0.)),
            Key::Named(Named::End) => return Some(self.to_y(f32::MAX)),
            _ => return None,
        };
        Some(operation::scroll_by(
            self.scroll_id.clone(),
            scrollable::AbsoluteOffset { x: 0., y: by },
        ))
    }

    pub(super) fn to_y(&self, y: f32) -> Task<Message> {
        operation::scroll_to(
            self.scroll_id.clone(),
            scrollable::AbsoluteOffset { x: 0., y },
        )
    }

    fn measure_geometry(&self) -> Task<position::Geometry> {
        iced::advanced::widget::operate(position::Measure::new(
            self.scroll_id.clone(),
            &self.blocks,
        ))
    }

    pub(super) fn restore(&self, anchor: position::Anchor) -> Task<Message> {
        if self.blocks.is_empty() {
            return Task::none();
        }
        self.measure_geometry()
            .map(move |geometry| Message::Restore(geometry, anchor))
    }

    /// The originating link already recorded the previous page. Measure
    /// the new note without adding its beginning as another history stop.
    pub(super) fn show_linked_heading(&self, block: usize) -> Task<Message> {
        self.measure_geometry().map(move |mut geometry| {
            geometry.y = geometry.heading_y(block).unwrap_or(0.);
            let anchor = geometry.anchor();
            Message::Restore(geometry, anchor)
        })
    }

    pub(super) fn item_key(&self, index: usize) -> Option<String> {
        let preferences = super::settings(&Theme::Light, 16.);
        let item = self.items.get(index)?;
        let key: String = match item {
            iced::widget::markdown::Item::Heading(_, text)
            | iced::widget::markdown::Item::Paragraph(text) => text
                .spans(preferences.style)
                .iter()
                .flat_map(|span| span.text.chars())
                .take(40)
                .collect(),
            iced::widget::markdown::Item::CodeBlock { code, .. } => code.chars().take(40).collect(),
            iced::widget::markdown::Item::Image { url, .. } => url.chars().take(40).collect(),
            _ => format!("{item:?}").chars().take(40).collect(),
        };
        Some(key)
    }

    pub(super) fn headings(&self) -> impl Iterator<Item = (usize, u8, String)> + '_ {
        use iced::widget::markdown::{HeadingLevel, Item};
        let preferences = super::settings(&Theme::Light, 16.);
        self.items.iter().enumerate().filter_map(move |(i, item)| {
            let Item::Heading(level, text) = item else {
                return None;
            };
            let level = match level {
                HeadingLevel::H1 => 1,
                HeadingLevel::H2 => 2,
                HeadingLevel::H3 => 3,
                _ => return None,
            };
            let title = text
                .spans(preferences.style)
                .iter()
                .map(|fragment| fragment.text.as_ref())
                .collect();
            Some((i, level, title))
        })
    }

    pub(super) fn hide_outline(&mut self) -> Task<Message> {
        if self.chrome.outline_overlay {
            self.chrome.outline_overlay = false;
            return Task::none();
        }
        if self.chrome.outline {
            let anchor = self.geometry.anchor();
            self.chrome.outline = false;
            self.chrome.outline_dirty = true;
            return self.restore(anchor);
        }
        Task::none()
    }

    fn hovered_code_source(&self) -> Option<String> {
        let wanted = self.chrome.hover_code?;
        self.items
            .iter()
            .filter_map(|item| match item {
                iced::widget::markdown::Item::CodeBlock { code, .. } => Some(code.as_str()),
                _ => None,
            })
            .nth(wanted)
            .map(str::to_owned)
    }

    pub(super) fn update_chrome(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::TextSizeBegin => {
                if self.overflow && self.reading.open_panel() == Some(Group::Layout) {
                    let _ = self.reading.update(Control::Show(Group::Layout));
                }
                self.chrome.font_draft = Some(self.font_size.to_string());
                let id = self.chrome.font_id.clone();
                Task::batch([operation::focus(id.clone()), operation::select_all(id)])
            }
            Message::TextSizeInput(input) => {
                if input.len() <= 2 && input.bytes().all(|b| b.is_ascii_digit()) {
                    self.chrome.font_draft = Some(input);
                }
                Task::none()
            }
            Message::TextSizeCommit => self.set_font(self.chrome.valid_size(self.font_size)),
            Message::TextSizeCancel => {
                self.chrome.font_draft = None;
                unfocus()
            }
            Message::More(open) => {
                self.reading.close_panel();
                self.overflow = open;
                self.open_menu.close();
                self.chrome.name = None;
                self.chrome.context = None;
                if open {
                    Task::none()
                } else {
                    self.update(Message::TextSizeCommit)
                }
            }
            Message::Outline if self.results.open => self.update(Message::CloseResults),
            Message::Outline => {
                if self.chrome.narrow.get() {
                    self.chrome.outline_overlay = !self.chrome.outline_overlay;
                    Task::none()
                } else {
                    let anchor = self.geometry.anchor();
                    self.chrome.outline = !self.chrome.outline;
                    self.chrome.outline_dirty = true;
                    self.chrome.outline_overlay = false;
                    self.restore(anchor)
                }
            }
            Message::JumpTo(i) => {
                self.chrome.outline_overlay = false;
                if let Some(target) = self.geometry.heading_y(i) {
                    if (target - self.geometry.y).abs() < 0.5 {
                        return Task::none();
                    }
                    self.push_history();
                    self.to_y(target)
                } else {
                    Task::none()
                }
            }
            Message::Scrolled(viewport) => {
                self.chrome.pill_dismissed = true;
                self.geometry.y = viewport.absolute_offset().y;
                self.geometry.viewport = viewport.bounds().height;
                self.geometry.extent =
                    (viewport.content_bounds().height - viewport.bounds().height).max(0.);
                Task::batch([
                    self.follow_split(0, viewport),
                    self.measure_geometry().map(Message::Measured),
                ])
            }
            Message::Measured(geometry) => {
                self.geometry = geometry;
                Task::none()
            }
            Message::Restore(geometry, anchor) => {
                let y = geometry.restore(anchor);
                self.geometry = geometry;
                self.geometry.y = y;
                self.to_y(y)
            }
            Message::FocusSearch => {
                self.chrome.search = true;
                self.chrome.name = None;
                self.overflow = false;
                Task::batch([
                    operation::focus(self.search_id.clone()),
                    operation::select_all(self.search_id.clone()),
                ])
            }
            Message::SearchFocusChanged(focused) => {
                self.chrome.search_focused = focused;
                Task::none()
            }
            Message::DismissSearch => {
                self.chrome.search = false;
                self.chrome.search_focused = false;
                self.query.clear();
                self.results.open = false;
                Task::batch([unfocus(), self.refresh_find(false)])
            }
            Message::Name(open) => {
                self.overflow = false;
                // A Folder Options pop-up never reopens with the menu.
                self.folder.choosing = None;
                RenameController::toggle(
                    &mut self.chrome.name,
                    open,
                    || &self.path,
                    self.chrome.name_id.clone(),
                )
            }
            Message::CopySource => {
                self.chrome.context = None;
                let text = if self.edit.is_dirty() || self.edit.active {
                    self.edit.current_text()
                } else {
                    self.source.as_ref().clone()
                };
                iced::clipboard::write(text)
            }
            Message::HoverCode(index) => {
                if self.chrome.hover_code != index {
                    self.chrome.hover_code = index;
                    self.chrome.copied_code = false;
                    self.chrome.copy_ticket = self.chrome.copy_ticket.wrapping_add(1);
                }
                Task::none()
            }
            Message::CopyBlock(code) => {
                self.chrome.context = None;
                self.chrome.copied_code = true;
                self.chrome.copy_ticket = self.chrome.copy_ticket.wrapping_add(1);
                let ticket = self.chrome.copy_ticket;
                Task::batch([
                    iced::clipboard::write(code),
                    Task::perform(
                        crate::bg::delay(std::time::Duration::from_millis(1200)),
                        move |_| Message::Copied(ticket),
                    ),
                ])
            }
            Message::ContextDrill(open) => {
                self.chrome.context_drill = open && self.chrome.context.is_some();
                Task::none()
            }
            Message::Copied(ticket) => {
                if self.chrome.copy_ticket == ticket {
                    self.chrome.copied_code = false;
                }
                Task::none()
            }
            Message::Context(point) => {
                if point.is_some() {
                    self.chrome.context_revision = self.content_revision;
                    self.chrome.pill_dismissed = true;
                    if self.chrome.pending_word_context {
                        self.chrome.pending_word_context = false;
                        self.chrome.context_word = true;
                        self.chrome.context_cleared_selection = None;
                    } else {
                        self.chrome.context_word = false;
                        // Hold any cleared selection briefly so a paired
                        // `RightClickWord` emitted by the inner text widget on
                        // the same right-click can restore it when the click
                        // landed inside that highlighted phrase.
                        self.chrome.context_cleared_selection = self.chrome.selection.take();
                    }
                } else {
                    self.chrome.context_word = false;
                    self.chrome.pending_word_context = false;
                    self.chrome.context_cleared_selection = None;
                }
                self.chrome.context = point;
                self.chrome.context_drill = false;
                self.chrome.context_link = None;
                // The inner block and the outer reader can report the same
                // press in either order. Hover alone isn't a block click.
                let pending = std::mem::take(&mut self.chrome.pending_block_context);
                self.chrome.context_block_hit = point.is_some() && pending;
                if !self.chrome.context_block_hit {
                    self.chrome.context_rich = None;
                    self.chrome.context_code = point.and_then(|_| self.hovered_code_source());
                }
                Task::none()
            }
            Message::RightClickWord {
                block,
                offset,
                plain,
            } => {
                let prior = self.chrome.selection.take().or_else(|| {
                    self.chrome
                        .context
                        .is_some()
                        .then(|| self.chrome.context_cleared_selection.take())
                        .flatten()
                });
                self.chrome.context_cleared_selection = None;
                if let Some(existing) = prior
                    && existing.block == block
                    && (existing.range.contains(&offset)
                        || (offset == existing.range.end && offset > existing.range.start))
                {
                    self.chrome.selection = Some(existing);
                    if self.chrome.context.is_some() {
                        self.chrome.context_word = true;
                    } else {
                        self.chrome.pending_word_context = true;
                    }
                    return Task::none();
                }
                if let Some(range) = word_range_at(&plain, offset)
                    && let Some(word) = plain.get(range.clone())
                    && !word.trim().is_empty()
                {
                    self.chrome.selection = Some(Selection {
                        block,
                        range,
                        text: word.to_owned(),
                    });
                    if self.chrome.context.is_some() {
                        self.chrome.context_word = true;
                    } else {
                        self.chrome.pending_word_context = true;
                    }
                }
                Task::none()
            }
            Message::SearchSelected => {
                self.chrome.context = None;
                if let Some(sel) = self.chrome.selection.as_ref() {
                    let query = sel.text.trim().to_owned();
                    if !query.is_empty() {
                        self.chrome.search = true;
                        return self.update(Message::SearchChanged(query));
                    }
                }
                Task::none()
            }
            Message::TogglePan => self.update_chrome(Message::SetPanMode(!self.chrome.pan_mode)),
            Message::SetPanMode(pan) => {
                self.laser.deactivate();
                self.chrome.pan_mode = pan;
                if pan {
                    self.chrome.selection = None;
                }
                Task::none()
            }
            Message::HistoryMenu(menu) => {
                self.chrome.history_menu = menu;
                Task::none()
            }
            Message::LinkHovered(block, link) => {
                if let Some(url) = link {
                    self.chrome.hovered_link = Some((block, url));
                } else if self
                    .chrome
                    .hovered_link
                    .as_ref()
                    .is_some_and(|(hovered, _)| *hovered == block)
                {
                    self.chrome.hovered_link = None;
                }
                Task::none()
            }
            Message::LinkContext(url) => {
                self.chrome.context_link = Some(url);
                Task::none()
            }
            Message::CodeContext(code) => {
                self.chrome.pending_block_context = self.chrome.context.is_none();
                self.chrome.context_block_hit = self.chrome.context.is_some();
                self.chrome.context_code = Some(code);
                self.chrome.context_rich = None;
                Task::none()
            }
            Message::RichContext {
                source,
                kind,
                code_index,
            } => {
                self.chrome.pending_block_context = self.chrome.context.is_none();
                self.chrome.context_block_hit = self.chrome.context.is_some();
                self.chrome.context_rich = Some((source, kind, code_index));
                self.chrome.context_code = None;
                Task::none()
            }
            Message::TextSelected(selection) => {
                self.chrome.selection = selection;
                self.chrome.context_cleared_selection = None;
                self.chrome.pill_dismissed = false;
                self.chrome.pill_copied = false;
                Task::none()
            }
            Message::PillCopy => {
                let Some(sel) = self.chrome.selection.as_ref() else {
                    return Task::none();
                };
                self.chrome.pill_copied = true;
                self.chrome.pill_copy_ticket = self.chrome.pill_copy_ticket.wrapping_add(1);
                let ticket = self.chrome.pill_copy_ticket;
                let text = sel.text.clone();
                Task::batch([
                    iced::clipboard::write(text),
                    Task::perform(
                        crate::bg::delay(std::time::Duration::from_millis(600)),
                        move |_| Message::PillCopiedDone(ticket),
                    ),
                ])
            }
            Message::PillCopiedDone(ticket) => {
                if self.chrome.pill_copy_ticket == ticket {
                    self.chrome.pill_copied = false;
                    self.chrome.pill_dismissed = true;
                }
                Task::none()
            }
            Message::CopySelected => {
                self.chrome.context = None;
                self.chrome
                    .selection
                    .as_ref()
                    .map_or_else(Task::none, |selection| {
                        iced::clipboard::write(selection.text.clone())
                    })
            }
            Message::CopyLink(url) => {
                self.chrome.context = None;
                iced::clipboard::write(url)
            }
            Message::Tips(open) => {
                self.tips = open;
                self.tips_more = false;
                self.overflow = false;
                Task::none()
            }
            Message::MoreTips(more) => {
                self.tips_more = more;
                Task::none()
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn update_name(&mut self, message: Message) -> Task<Message> {
        use prev_chrome::rename_macos::RenameMove;
        match message {
            Message::RenameInput(value) => RenameController::input(&mut self.chrome.name, value),
            Message::RevealFile => {
                RenameController::reveal(&mut self.chrome.name, &self.path);
            }
            Message::Rename => {
                if self.file_edits.shared() {
                    self.notice =
                        Some("Close the other tabs for this file before renaming it.".into());
                    return Task::none();
                }
                match RenameController::submit(&mut self.chrome.name, &self.path, Message::Renamed)
                {
                    Ok(Some(task)) => return task,
                    Ok(None) => {}
                    Err(error) => self.notice = Some(error),
                }
            }
            Message::Renamed(from, RenameMove::Moved { path, .. }) => {
                for stop in self.back.iter_mut().chain(&mut self.forward) {
                    if stop.path == from {
                        stop.path.clone_from(&path);
                    }
                }
                // A link can change the document in this same tab while
                // the file coordinator is still finishing the move.
                if self.path != from {
                    return Task::none();
                }
                use std::sync::{
                    Arc,
                    atomic::{AtomicBool, Ordering},
                };
                self.watching.store(false, Ordering::Relaxed);
                self.watching = Arc::new(AtomicBool::new(true));
                self.path = path.clone();
                self.chrome.name = None;
                return Task::run(super::watch(path, Arc::clone(&self.watching)), |()| {
                    Message::FileChanged
                });
            }
            Message::Renamed(from, RenameMove::Stopped(error) | RenameMove::Refused(error)) => {
                if self.path != from {
                    return Task::none();
                }
                self.notice = Some(error);
                self.chrome.name = None;
            }
            _ => unreachable!(),
        }
        Task::none()
    }

    fn filename(&self) -> &str {
        bar::rename::filename(&self.path)
    }
}

fn unfocus() -> Task<Message> {
    iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
}

fn word_count(words: usize) -> String {
    if words == 1 {
        crate::fl!("reading-one-word")
    } else {
        crate::fl!("reading-word-count", count = doc::grouped_number(words))
    }
}

pub(super) fn lookup_event(event: &iced::Event) -> bool {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            modifiers.control()
                && modifiers.logo()
                && matches!(key.as_ref(), Key::Character("d" | "D"))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Middle
            | iced::mouse::Button::Other(winit::platform::force_click::BUTTON),
        )) => true,
        _ => false,
    }
}

pub(super) fn word_range_at(text: &str, offset: usize) -> Option<std::ops::Range<usize>> {
    let boundary = |c: char| !c.is_alphanumeric() && c != '’' && c != '\'' && c != '-';
    let (before, after) = text.split_at_checked(offset)?;
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| boundary(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = offset + after.find(boundary).unwrap_or(after.len());
    (start < end).then_some(start..end)
}

pub(super) fn word_at(text: &str, offset: usize) -> &str {
    word_range_at(text, offset).map_or("", |r| &text[r])
}

impl MarkdownWindow {
    fn ask_source(&self) -> Option<&str> {
        self.chrome.context?;
        if self.chrome.context_revision != self.content_revision {
            return None;
        }
        if self.chrome.context_word {
            return self.selected_text().filter(|s| !s.trim().is_empty());
        }
        if !self.chrome.context_block_hit {
            return None;
        }
        self.chrome
            .context_rich
            .as_ref()
            .map(|(source, _, _)| source.as_str())
            .or(self.chrome.context_code.as_deref())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn take_ask_draft(&mut self, revision: u64) -> Option<crate::ask::Draft> {
        let draft = self
            .ask_source()
            .filter(|_| revision == self.content_revision)
            .map(|text| crate::ask::Draft::text(text.to_owned()));
        let _ = self.update_chrome(Message::Context(None));
        draft
    }
}

#[cfg(test)]
mod chrome_tests;
