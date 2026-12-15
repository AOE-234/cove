use iced::keyboard::{Key, Modifiers, key::Named};
use iced::widget::{
    Id, button, column, container, mouse_area, operation, row, scrollable, space, stack, text,
    text_input,
};
use iced::{Center, Element, Fill, Task, Theme};

use super::{Action, MarkdownWindow, Message, position, step_size};
use crate::ui::reading::controls::{self, Control, Panel as Group};
use crate::ui::reading::{self as bar, Glyph, document as doc, popover};
use crate::ui::{self, Icon};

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
/// Space between the parts of the search field.
const FIND_SPACING: f32 = 7.;
/// The search field's height.
const FIND_HEIGHT: f32 = 37.8;
const POINTER_SLOT: f32 = 76.;

#[derive(Debug, Clone)]
pub struct Name {
    #[cfg(target_os = "macos")]
    draft: String,
    #[cfg(target_os = "macos")]
    stamp: Option<prev_pdf::worker::FileStamp>,
    #[cfg(target_os = "macos")]
    saving: bool,
}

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
    pub more: bool,
    pub search: bool,
    /// Whether the search field has keyboard focus; only then does its
    /// frame show the 2 pt accent ring.
    pub search_focused: bool,
    pub(super) outline: bool,
    pub(super) outline_dirty: bool,
    pub outline_overlay: bool,
    narrow: std::cell::Cell<bool>,
    pub name: Option<Name>,
    name_id: Id,
    pub hover_code: Option<usize>,
    pub copied_code: bool,
    copy_ticket: u64,
    pub context: Option<iced::Point>,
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
    pub tips: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            font_draft: None,
            font_id: Id::unique(),
            more: false,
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
            tips: false,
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
/// Wish #188 & #211: the Search pill's width once a search is typed, room
/// allowing: the word, a four-digit match count, the arrows and Clear.
const SEARCH_TYPED: f32 = 340.;
/// The word a Search pill keeps room for: twelve letters.
const SEARCH_WORD: &str = "glycogenesis";
const SEARCH_SIZE: f32 = 15.5;
/// The pill's side padding and the spacing after the magnifier's place.
const SEARCH_PAD: f32 = 22. + 7.;
/// Clear's width with the spacing before it.
const SEARCH_CLEAR: f32 = 20. + 7.;

/// Wish #188: the match count, in a row attached under a Search pill too
/// narrow to show it beside the typed word.
fn search_count_row<'a>(count: String, width: f32) -> Element<'a, Message> {
    container(
        text(count)
            .size(13.5)
            .wrapping(text::Wrapping::None)
            .style(|t| text::Style {
                color: Some(bar::ink(t)),
            }),
    )
    .width(width)
    .height(30)
    .align_y(Center)
    .padding([0, 11])
    .style(|t| {
        doc::field(t).border(iced::Border {
            color: bar::search_outline(t),
            width: 1.,
            radius: iced::border::Radius {
                top_left: 0.,
                top_right: 0.,
                bottom_right: 11.,
                bottom_left: 11.,
            },
        })
    })
    .into()
}

/// Wish #195 & #211: a pill holding the word, Clear, both step arrows and a
/// match count of up to "8888 of 8888" beside it.
fn search_with_count() -> f32 {
    let count = crate::fl!("markdown-match", current = 8888usize, total = 8888usize);
    let arrows = 2. * (doc::SCALE.points(21.) + 7.);
    SEARCH_PAD
        + search_text_room()
        + SEARCH_CLEAR
        + arrows
        + doc::measure(&count, 13.5, ui::font::TEXT).ceil()
        + 7.
}

fn search_text_room() -> f32 {
    doc::measure(SEARCH_WORD, SEARCH_SIZE, ui::font::TEXT).ceil() + 2.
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

/// Wish #187: the stepper's room besides its own width: the clear room its
/// four equal spaces keep beside the ink of Back or Forward, the stepper's
/// outline, the name and Search.
const STEPPER_MARGINS: f32 = 12.;

/// The bar's layout for a name `name` points wide at most. Wish #187: the
/// text size stepper, Markdown's zoom, sits before the name only while its
/// four equal spaces each keep `doc::ZOOM_SPACE` with the name at its full
/// width (up to `doc::NAME_CAP`); otherwise it waits in the `…` menu.
///
/// Wish #195: with a second row under the bar (the tab row, or the edit
/// row), a match count hanging under Search would cover it, so while a
/// search is typed the Cursor and Hand pill steps into `…` when that is
/// what gives the field room for the count beside the word.
fn layout(
    width: f32,
    outline: bool,
    active_search: bool,
    editing: bool,
    laser_active: bool,
    name: f32,
    second_row: bool,
) -> Layout {
    let pick = |pan: bool| {
        if width >= 860. {
            let with = layout_with(
                width,
                outline,
                active_search,
                editing,
                laser_active,
                true,
                pan,
            );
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
        layout_with(
            width,
            outline,
            active_search,
            editing,
            laser_active,
            false,
            pan,
        )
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

fn layout_with(
    width: f32,
    outline: bool,
    active_search: bool,
    editing: bool,
    laser_active: bool,
    stepper: bool,
    pan_allowed: bool,
) -> Layout {
    // Follows Opus Spec §4.1 exact responsive collapse breakpoints (down to 420 pt).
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
        doc::TRAFFIC_LIGHT_ROOM + lead + history_w + right_tools + stepper_w + doc::END + 8.;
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
    // Wish #188: a typed search widens the pill, the name giving way down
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
    pub fn blocks_shortcut_input(&self) -> bool {
        self.export_open() || self.edit.active || self.edit.conflict_sheet
            || self.edit.pending_leave.is_some() || self.chrome.name.is_some()
            || self.chrome.tips || self.chrome.search || self.chrome.search_focused
            || self.chrome.font_draft.is_some() || self.chrome.more
            || self.chrome.context.is_some() || self.chrome.history_menu.is_some()
            || self.laser.options_open || self.reading.split_options
    }

    pub fn scroll_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<Task<Message>> {
        #[cfg(target_os = "macos")]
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
            || self.chrome.tips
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
                if self.chrome.more && self.reading.open_panel() == Some(Group::Layout) {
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
                self.chrome.more = open;
                self.open_menu.close();
                self.chrome.name = None;
                self.chrome.context = None;
                if open {
                    Task::none()
                } else {
                    self.update(Message::TextSizeCommit)
                }
            }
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
                self.chrome.more = false;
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
                self.current = None;
                unfocus()
            }
            Message::Name(open) => {
                self.chrome.more = false;
                self.chrome.name = open.then(|| Name {
                    #[cfg(target_os = "macos")]
                    draft: self.filename().to_owned(),
                    #[cfg(target_os = "macos")]
                    stamp: prev_pdf::worker::FileStamp::of_path(&self.path).ok(),
                    #[cfg(target_os = "macos")]
                    saving: false,
                });
                if open {
                    doc::focus_name_stem(self.chrome.name_id.clone(), self.filename())
                } else {
                    Task::none()
                }
            }
            Message::CopySource => {
                self.chrome.context = None;
                let text = if self.edit.is_dirty() || self.edit.active {
                    self.edit.current_text()
                } else {
                    self.source.clone()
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
                        crate::image::editor::delay(std::time::Duration::from_millis(1200)),
                        move |_| Message::Copied(ticket),
                    ),
                ])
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
                        self.query = query;
                        self.current = Some(0);
                        return self.reveal();
                    }
                }
                Task::none()
            }
            Message::TogglePan => {
                self.laser.deactivate();
                self.chrome.pan_mode = !self.chrome.pan_mode;
                if self.chrome.pan_mode {
                    self.chrome.selection = None;
                }
                Task::none()
            }
            Message::SetPanMode(pan) => {
                self.laser.deactivate();
                self.chrome.pan_mode = pan;
                if pan {
                    self.chrome.selection = None;
                }
                Task::none()
            }
            Message::PanBy(_, _) if self.reading.locks.vertical => self.update(Message::Reading(
                crate::ui::reading::controls::Control::Blocked,
            )),
            Message::PanBy(dx, dy) => operation::scroll_by(
                self.scroll_id.clone(),
                scrollable::AbsoluteOffset { x: dx, y: dy },
            ),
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
                        crate::image::editor::delay(std::time::Duration::from_millis(600)),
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
                self.chrome.tips = open;
                self.chrome.more = false;
                Task::none()
            }
            _ => unreachable!(),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn update_name(&mut self, message: Message) -> Task<Message> {
        use prev_pdf::worker::RenameMove;
        match message {
            Message::RenameInput(draft) => {
                if let Some(name) = &mut self.chrome.name
                    && !name.saving
                {
                    name.draft = draft;
                }
            }
            Message::RevealFile => {
                crate::recents_macos::reveal(&self.path);
                self.chrome.name = None;
            }
            Message::Rename => {
                if self.file_edits.shared() {
                    self.notice = Some("Close the other tabs for this file before renaming it.".into());
                    return Task::none();
                }
                let Some(name) = self.chrome.name.as_ref().filter(|name| !name.saving) else {
                    return Task::none();
                };
                match crate::rename::validate_name(&name.draft, self.filename()) {
                    Ok(crate::rename::NameChoice::Unchanged) => self.chrome.name = None,
                    Ok(crate::rename::NameChoice::Rename(new)) => {
                        let from = self.path.clone();
                        let to = from.with_file_name(new);
                        let stamp = name.stamp;
                        let requested = from.clone();
                        if let Some(name) = &mut self.chrome.name {
                            name.saving = true;
                        }
                        return Task::perform(
                            crate::image::editor::spawn(move || {
                                crate::rename_macos::rename_file(&from, &to, stamp)
                            }),
                            move |result| {
                                Message::Renamed(
                                    requested,
                                    result.unwrap_or_else(|_| {
                                        RenameMove::Refused(crate::fl!("rename-failed"))
                                    }),
                                )
                            },
                        );
                    }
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
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    fn name_panel(&self) -> Option<Element<'_, Message>> {
        let name = self.chrome.name.as_ref()?;
        #[cfg(target_os = "macos")]
        {
            Some(doc::name_popover_card(
                &self.path,
                self.chrome.name_id.clone(),
                &name.draft,
                name.saving,
                Message::RenameInput,
                Message::Rename,
                Message::RevealFile,
            ))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = name;
            let (folder, _) = crate::rename::folder_labels(&self.path);
            Some(
                container(
                    column![
                        text(self.filename()).size(15).font(bar::name_font()),
                        text(folder).size(11),
                    ]
                    .spacing(6),
                )
                .padding(12)
                .width(Fill)
                .style(bar::menu_surface)
                .into(),
            )
        }
    }

    pub(super) fn toolbar(&self, width: f32, tabs: bool) -> Element<'_, Message> {
        let has_headings = self.headings().next().is_some();
        let subtitle_text = if self.edit.is_dirty() {
            crate::fl!("markdown-edited")
        } else {
            word_count(self.counts.0)
        };
        let natural = doc::heading_fit(
            self.filename(),
            f32::INFINITY,
            doc::second_line(&[&subtitle_text]),
        )
        .width;
        let split = self.active_split().is_some();
        let available = if split { width - doc::PITCH } else { width };
        let layout = layout(
            available,
            has_headings,
            !self.query.is_empty(),
            self.edit.active,
            self.laser.active,
            natural,
            tabs || self.edit.active,
        );
        let narrow = width < OUTLINE_MIN;
        self.chrome.narrow.set(narrow);
        let leading = has_headings.then(|| {
            doc::tool(
                Glyph::Sidebar,
                crate::fl!("reading-outline"),
                Some(Message::Outline),
                if narrow {
                    self.chrome.outline_overlay
                } else {
                    self.chrome.outline
                },
                doc::LEADING,
            )
        });
        let fit = doc::heading_fit(
            self.filename(),
            layout.name_width,
            doc::second_line(&[&subtitle_text]),
        );
        let name = doc::heading(
            self.filename(),
            doc::subtitle(subtitle_text),
            &fit,
            Message::Name(self.chrome.name.is_none()),
            Some(Message::DragTitle),
            self.chrome.name.is_some(),
        );
        let spaces = self.name_spaces(available, &layout, &fit);
        let name: Element<'_, Message> = if self.edit.is_dirty() {
            let dot = container(space()).width(6).height(6).style(|theme| {
                container::Style::default()
                    .background(ui::Scheme::of(theme).primary)
                    .border(iced::border::rounded(3))
            });
            row![dot, name].spacing(6).align_y(Center).into()
        } else {
            name
        };
        let name = popover::anchored_popover_escape(
            name,
            self.name_panel(),
            popover::Placement::Name {
                bar_bottom: doc::HEIGHT,
            },
            true,
            Message::Name(false),
            Message::EscapeDismiss(Box::new(Message::Name(false))),
        );
        let can_back = self.can_go_back();
        let can_forward = !self.forward.is_empty();
        let back_tip = crate::shortcuts::hint(crate::fl!("reading-back"), Action::Back);
        let forward_tip = crate::shortcuts::hint(crate::fl!("reading-forward"), Action::Forward);
        let history_btn = |sf: &'static str,
                           fallback: Icon,
                           enabled: bool,
                           tip: String,
                           on_click: Message,
                           is_back: bool| {
            let tint = if enabled {
                bar::SymbolTint::Ink
            } else {
                bar::SymbolTint::Disabled
            };
            let glyph = bar::sf_symbol(sf, fallback, 13.5, 16, true, tint);
            let btn = button(container(glyph).center_x(BACK_BTN).center_y(30))
                .width(BACK_BTN)
                .height(30)
                .padding(0)
                .on_press_maybe(enabled.then_some(on_click))
                .style(move |theme, status| {
                    if enabled {
                        bar::choice_style(theme, status, false)
                    } else {
                        button::Style::default()
                    }
                });
            let btn: Element<'_, Message> = if !enabled {
                btn.into()
            } else if is_back && self.back.is_empty() {
                // The beginning is a fallback, not a list of visited files.
                bar::hover(btn, tip)
            } else {
                mouse_area(bar::hover(btn, tip))
                    .on_right_press(Message::HistoryMenu(Some(is_back)))
                    .into()
            };
            let btn = ui::drag_region::no_drag(iced::widget::opaque(btn));
            popover::anchored_popover_escape(
                btn,
                (self.chrome.history_menu == Some(is_back)).then(|| self.history_popover(is_back)),
                popover::Placement::Name {
                    bar_bottom: doc::HEIGHT,
                },
                true,
                Message::HistoryMenu(None),
                Message::EscapeDismiss(Box::new(Message::HistoryMenu(None))),
            )
        };
        let history = layout.forward_inline.then(|| {
            [
                history_btn(
                    "chevron.left",
                    Icon::ChevronLeft,
                    can_back,
                    back_tip,
                    Message::Back,
                    true,
                ),
                history_btn(
                    "chevron.right",
                    Icon::ChevronRight,
                    can_forward,
                    forward_tip,
                    Message::Forward,
                    false,
                ),
            ]
        });
        let compact = layout.search_width == doc::PITCH;
        self.search_drop_down.set(compact);
        let search = if compact {
            let tool = doc::tool(
                Glyph::SearchTool,
                crate::fl!("markdown-search"),
                Some(if self.chrome.search {
                    Message::DismissSearch
                } else {
                    Message::FocusSearch
                }),
                self.chrome.search,
                doc::PITCH,
            );
            popover::anchored_popover_escape(
                tool,
                self.chrome.search.then(|| {
                    container(self.search_pill(if self.query.is_empty() {
                        SEARCH_OPEN
                    } else {
                        SEARCH_TYPED
                    }))
                        .padding(5)
                        .style(|t| bar::search_drop_surface(t, doc::SCALE))
                        .into()
                }),
                // Wish #201: under the tab row when one shows, so the
                // shown tab's name and close button stay in sight.
                popover::Placement::Search {
                    top: 58. + if tabs { bar::TAB_ROW_HEIGHT } else { 0. },
                },
                true,
                Message::DismissSearch,
                Message::EscapeDismiss(Box::new(Message::DismissSearch)),
            )
        } else {
            self.search_pill(layout.search_width)
        };
        let more = doc::tool(
            Glyph::More,
            crate::fl!("reading-more"),
            Some(Message::More(!self.chrome.more)),
            self.chrome.more,
            doc::PITCH,
        );
        let more = popover::anchored_popover_escape(
            more,
            self.chrome.more.then(|| self.more(&layout)),
            popover::Placement::DocumentMore,
            true,
            Message::More(false),
            Message::EscapeDismiss(Box::new(Message::More(false))),
        );
        let split_button = split.then(|| {
            let button = doc::tool(
                Glyph::Split,
                bar::split::tip(true),
                Some(Message::Reading(controls::Control::SplitOptions(true))),
                true,
                doc::PITCH,
            );
            self.reading.split_options_card(button, Message::Reading, || self.more_panel(Group::Split))
        });
        let mut controls = doc::leading(leading, split_button);
        for button in history.into_iter().flatten() {
            controls = controls.push(button);
        }
        if layout.stepper {
            // Wish #187: Markdown's zoom is its text size, so the text size
            // stepper is the zoom control just before the name.
            controls = controls
                .push(space().width(spaces[0]))
                .push(ui::drag_region::no_drag(iced::widget::opaque(
                    self.stepper(false),
                )));
        }
        controls = controls
            .push(space().width(spaces[1]))
            .push(name)
            .push(space().width(spaces[2]))
            .push(search)
            .push(space().width(Fill));
        #[cfg(target_os = "macos")]
        let (assistant, share, drag) = (
            Message::OpenReadingAssistant,
            Some(Message::Share),
            (!self.fullscreen).then_some(Message::BarPressed),
        );
        #[cfg(not(target_os = "macos"))]
        let (assistant, share, drag) = (Message::ToggleAssistant, None, None);
        if layout.pan_inline {
            let seg_btn = |glyph: Glyph, tip: String, chosen: bool, target: bool| {
                let face = container(glyph.image_at(doc::SCALE))
                    .center_x(34)
                    .center_y(26);
                bar::hover(
                    button(face)
                        .width(34)
                        .height(26)
                        .padding(0)
                        .on_press(Message::SetPanMode(target))
                        .style(move |t, status| {
                            let mut s = bar::segment_style(t, status, chosen);
                            s.border.radius = 7.0.into();
                            s
                        }),
                    tip,
                )
            };
            let pointer_pill = container(bar::pill::track(
                row![
                    seg_btn(
                        Glyph::Select,
                        crate::shortcuts::hint(crate::fl!("markup-tool-select"), Action::Pointer(false)),
                        !self.chrome.pan_mode,
                        false
                    ),
                    seg_btn(
                        Glyph::Hand,
                        crate::shortcuts::hint(crate::fl!("reading-move-page"), Action::Pointer(true)),
                        self.chrome.pan_mode,
                        true
                    ),
                ]
                .align_y(Center),
                2,
                Some(usize::from(self.chrome.pan_mode)),
            ))
            .padding(1)
            .height(28)
            .align_y(Center)
            .style(|t| {
                doc::field(t).border(
                    iced::border::rounded(8.)
                        .width(1.)
                        .color(bar::search_outline(t)),
                )
            });
            controls = controls
                .push(space().width(3))
                .push(ui::drag_region::no_drag(iced::widget::opaque(pointer_pill)))
                .push(space().width(3));
        }
        if layout.laser_inline {
            let laser_tip = if self.laser.active {
                crate::fl!("laser-options")
            } else {
                crate::shortcuts::hint(crate::fl!("laser-pointer"), Action::LaserPointer)
            };
            let laser_btn = doc::tool(
                Glyph::Laser,
                laser_tip,
                Some(Message::Laser(crate::pdf::window::laser::Event::Button)),
                self.laser.active,
                doc::PITCH,
            );
            let laser_control = popover::anchored_popover_escape(
                laser_btn,
                self.laser.options_open.then(|| {
                    crate::pdf::window::laser::options_card(&self.laser).map(Message::Laser)
                }),
                popover::Placement::AnchoredCenter { width: 236. },
                true,
                Message::Laser(crate::pdf::window::laser::Event::CloseOptions),
                Message::EscapeDismiss(Box::new(Message::Laser(
                    crate::pdf::window::laser::Event::CloseOptions,
                ))),
            );
            controls = controls.push(laser_control);
        }
        controls = controls.push(doc::tool(
            Glyph::Pen,
            crate::shortcuts::hint(crate::fl!("markdown-edit"), Action::EditMarkdown),
            Some(Message::ToggleEdit),
            self.edit.active,
            doc::PITCH,
        ));
        if layout.assistant_inline {
            controls = controls.push(doc::tool(
                Glyph::Assistant,
                crate::fl!("assistant-title"),
                Some(assistant),
                self.assistant_shown,
                doc::PITCH,
            ));
        }
        if layout.share_inline {
            controls = controls.push(doc::tool(
                Glyph::Share,
                crate::fl!("menu-share"),
                share,
                false,
                doc::PITCH,
            ));
        }
        controls = controls.push(more);
        doc::bar(controls, drag, self.geometry.y > 0. && !tabs)
    }

    /// Wish #145: the clear space from Back or Forward to the name, from the
    /// name to Search, and from Search to the next control is equal, ink to
    /// ink. The last space fills what is left. Wish #187: with the text size
    /// stepper before the name, the space from Back or Forward to the
    /// stepper's outline is a fourth equal space (the first returned; 0
    /// without the stepper).
    fn name_spaces(&self, width: f32, layout: &Layout, fit: &doc::HeadingFit) -> [f32; 4] {
        // The edited dot and its six points of spacing come before the name.
        let dot = if self.edit.is_dirty() { 12. } else { 0. };
        let ink_left = if dot > 0. { 0. } else { fit.ink.left };
        let group = dot + fit.width;
        // The clear room after the last ink before the name: Forward's
        // chevron, or with Back and Forward in `…`, the outline button or
        // the window buttons.
        let before = if !layout.forward_inline && !layout.outline && self.active_split().is_some() {
            doc::tool_margin(Glyph::Split) + 8.
        } else if layout.forward_inline {
            let (_, chevron_right) = bar::sf_symbol_ink("chevron.right", 13.5, 16, true);
            BACK_BTN - (BACK_BTN - 16.) / 2. - chevron_right
        } else if layout.outline {
            (doc::LEADING - Glyph::Sidebar.width_at(doc::SCALE)) / 2. + 8.
        } else {
            doc::TRAFFIC_LIGHT_ROOM - doc::WINDOW_BUTTONS_INK + 8.
        } + ink_left;
        let search = if layout.search_width == doc::PITCH {
            doc::tool_margin(Glyph::SearchTool)
        } else {
            0.
        };
        let next = if layout.pan_inline {
            3.
        } else if layout.laser_inline {
            doc::tool_margin(Glyph::Laser)
        } else {
            doc::tool_margin(Glyph::Pen)
        };
        let free = width - layout.fixed + 6. - layout.search_width - group;
        let to_search = group - (dot + fit.ink.right) + search;
        if layout.stepper {
            // The stepper's outline is ink at its edges; its six points of
            // padding on each side join the spaces.
            doc::even_spaces(
                free + 12.,
                [before - ink_left, ink_left, to_search, search + next],
            )
        } else {
            let [a, b, c] = doc::even_spaces(free, [before, to_search, search + next]);
            [0., a, b, c]
        }
    }

    fn history_popover(&self, is_back: bool) -> Element<'_, Message> {
        let stack = if is_back { &self.back } else { &self.forward };
        let mut items = column![];
        for (idx, entry) in stack.iter().rev().take(10).enumerate() {
            let actual_index = stack.len() - 1 - idx;
            let file = entry.path.file_name().and_then(|n| n.to_str()).unwrap_or("Markdown");
            // The 236 pt menu row includes two insets, an icon and three gaps.
            let (label, shortened) = bar::file_label(file, entry.heading.as_deref(), 12., 186.);
            let row = doc::menu_row(
                if is_back {
                    Icon::ChevronLeft
                } else {
                    Icon::ChevronRight
                },
                label,
                "",
                Some(Message::JumpHistory(is_back, actual_index)),
            );
            items = items.push(if shortened {
                bar::file_reveal(row, file.to_owned(), entry.heading.clone(), bar::FilePlacement::Menu)
            } else {
                row
            });
        }
        doc::menu(items)
    }

    pub(super) fn search_accepts_return(&self) -> bool {
        self.chrome.search
            && self.chrome.font_draft.is_none()
            && self.chrome.name.is_none()
            && !self.chrome.more
            && !self.chrome.outline_overlay
            && self.chrome.context.is_none()
            && !self.chrome.tips
            && !self.export_open()
    }

    fn search_pill(&self, width: f32) -> Element<'_, Message> {
        let empty = self.query.trim().is_empty();
        let open = self.chrome.search;
        let focused = open && self.chrome.search_focused;
        let count = self.found.get();
        let input: Element<'_, Message> = if open {
            let input = text_input(&crate::fl!("markdown-search"), &self.query)
                .size(15.5)
                .padding(0)
                .width(Fill)
                .id(self.search_id.clone())
                .style(bar::search_input_style);
            ui::text_field::search(
                input,
                !self.query.is_empty(),
                Message::SearchChanged,
                Some((self.chrome.search_focused, Message::SearchFocusChanged)),
                ui::text_field::SearchKeys {
                    next: Message::SearchReturn { previous: false },
                    previous: Message::SearchReturn { previous: true },
                    dismiss: None,
                    enabled: self.search_accepts_return(),
                },
            )
        } else {
            // Wish #202: a search still on (after its tab was left and
            // shown again) keeps its word in the field, not "Search".
            let typed = !self.query.is_empty();
            let label = if typed {
                self.query.clone()
            } else {
                crate::fl!("markdown-search")
            };
            button(text(label).size(15.5).wrapping(text::Wrapping::None))
                .width(Fill)
                .padding(0)
                .on_press(Message::FocusSearch)
                .style(move |t, _| button::Style {
                    text_color: if typed {
                        bar::search_input_style(t, iced::widget::text_input::Status::Active).value
                    } else {
                        bar::field_hint(t)
                    },
                    ..Default::default()
                })
                .into()
        };
        let count_label = (!empty).then(|| {
            if count == 0 {
                crate::fl!("reading-no-matches")
            } else {
                crate::fl!(
                    "markdown-match",
                    current = (self.current.unwrap_or_default().min(count - 1) + 1usize),
                    total = count
                )
            }
        });
        // Wish #188 & #211: the typed word comes first; next come the match
        // count and clickable previous/next arrows, ahead of the decorative
        // magnifier, so the magnifier steps aside first on tight bars.
        let (show_glyph, show_count, show_arrows) = match &count_label {
            None => (true, false, false),
            Some(label) => {
                let glyph = Glyph::Search.width_at(doc::SCALE);
                let count_w = doc::measure(label, 13.5, ui::font::TEXT).ceil() + 7.;
                let arrows_w = if count > 0 {
                    2. * (doc::SCALE.points(21.) + 7.)
                } else {
                    0.
                };
                let query_w = (doc::measure(&self.query, SEARCH_SIZE, ui::font::TEXT).ceil() + 2.)
                    .clamp(36.0_f32.min(search_text_room()), search_text_room());
                let base = SEARCH_PAD + query_w + SEARCH_CLEAR;
                let show_count = width >= base + count_w;
                let with_count = base + if show_count { count_w } else { 0. };
                let show_arrows = count > 0 && width >= with_count + arrows_w;
                let with_arrows = with_count + if show_arrows { arrows_w } else { 0. };
                let show_glyph = width >= with_arrows + glyph;
                (show_glyph, show_count, show_arrows)
            }
        };
        // The magnifier's place stays when it steps aside, so the field
        // keeps its spot in the row and with it the keyboard.
        let glyph: Element<'_, Message> = if show_glyph {
            Glyph::Search.image_at(doc::SCALE)
        } else {
            iced::widget::Space::new().width(0.).into()
        };
        let mut parts = row![glyph, input].spacing(FIND_SPACING).align_y(Center);
        let mut below = None;
        if empty && width >= 216. {
            parts = parts
                .push(text(crate::shortcuts::label(Action::Find).unwrap_or_default()).size(14));
        } else if let Some(count_label) = count_label {
            if show_count {
                parts = parts.push(text(count_label).size(13.5).wrapping(text::Wrapping::None));
            } else {
                // No room beside the word: the count hangs under the
                // field, as in a PDF, so a search always says what happened.
                below = Some(search_count_row(count_label, width));
            }
            if show_arrows {
                // Each answers over the field's whole height and halfway to
                // its neighbours, not only on its small symbol.
                let reach = |arrow| ui::reach::reach(arrow, FIND_SPACING / 2., FIND_HEIGHT);
                parts = parts
                    .push(reach(bar::find_arrow(
                        ui::icon(Icon::KeyboardArrowUp, 18).into(),
                        (count > 0).then_some(Message::PreviousMatch),
                        doc::SCALE,
                    )))
                    .push(reach(bar::find_arrow(
                        ui::icon(Icon::KeyboardArrowDown, 18).into(),
                        (count > 0).then_some(Message::NextMatch),
                        doc::SCALE,
                    )));
            }
            parts = parts.push(doc::tool(
                Glyph::ClearSearch,
                crate::fl!("reading-clear-search"),
                Some(Message::DismissSearch),
                false,
                20.,
            ));
        }
        let pill = ui::drag_region::no_drag(iced::widget::opaque(
            container(parts)
                .width(width)
                .height(FIND_HEIGHT)
                .align_y(Center)
                .padding([0, 11])
                .clip(true)
                .style(move |t| {
                    doc::field(t).color(bar::field_hint(t)).border(
                        iced::border::rounded(11)
                            .width(if focused { 2. } else { 1. })
                            .color(if focused {
                                bar::search_focus_ring(t)
                            } else {
                                bar::search_outline(t)
                            }),
                    )
                }),
        ));
        match below {
            Some(row) => popover::attached_below(pill, Some(row), 1.),
            None => pill,
        }
    }

    fn stepper(&self, menu: bool) -> Element<'_, Message> {
        let editing = self.chrome.font_draft.is_some();
        let digit_font = iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        };
        let size = if menu { 13. } else { 12.5 };
        let edit: Element<'_, Message> = if let Some(draft) = &self.chrome.font_draft {
            text_input("", draft)
                .id(self.chrome.font_id.clone())
                .width(22)
                .align_x(Center)
                .size(size)
                .font(digit_font)
                .padding(0)
                .on_input(Message::TextSizeInput)
                .on_submit(Message::TextSizeCommit)
                .style(|t, status| text_input::Style {
                    selection: bar::selection_fill(t),
                    ..bar::search_input_style(t, status)
                })
                .into()
        } else {
            button(text(self.font_size.to_string()).size(size).font(digit_font))
                .on_press(Message::TextSizeBegin)
                .padding(0)
                .style(|t, _| button::Style {
                    text_color: bar::title(t),
                    ..Default::default()
                })
                .into()
        };
        let value = bar::hover(
            container(
                row![
                    edit,
                    container(
                        text(crate::fl!("reading-point-unit"))
                            .size(if menu { 11. } else { 10.5 })
                            .style(|t| text::Style {
                                color: Some(bar::field_hint(t))
                            })
                    )
                    .padding(iced::Padding::default().top(1.))
                ]
                .spacing(3)
                .align_y(Center),
            )
            .center_x(42),
            crate::fl!("reading-text-size-tip"),
        );
        let step = |higher| {
            let message = if higher {
                Message::ZoomIn
            } else {
                Message::ZoomOut
            };
            let tip = if higher {
                crate::fl!("reading-larger-text-tip")
            } else {
                crate::fl!("reading-smaller-text-tip")
            };
            let face = container(text(if higher { "+" } else { "−" }).size(13))
                .center_x(Fill)
                .center_y(Fill);
            bar::hover(
                button(face)
                    .width(if menu { 28 } else { 24 })
                    .height(if menu { 26 } else { 24 })
                    .on_press_maybe(
                        (step_size(self.font_size, higher) != self.font_size).then_some(message),
                    )
                    .padding(0)
                    .style(|t, status| bar::menu_row_style(t, status, false)),
                tip,
            )
        };
        let mut row = row![step(false)].align_y(Center);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(value);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(step(true));
        let stepper = container(row)
            .height(30)
            .align_y(Center)
            .padding([0, 3])
            .style(move |t| {
                doc::field(t).border(
                    iced::border::rounded(if menu { 9. } else { 8. })
                        .width(if editing {
                            1.5
                        } else if menu {
                            0.
                        } else {
                            1.
                        })
                        .color(if editing {
                            bar::search_focus_ring(t)
                        } else {
                            bar::search_outline(t)
                        }),
                )
            });
        let stepper = if menu {
            stepper.width(Fill)
        } else {
            stepper.width(STEPPER)
        };
        if editing {
            doc::commit_on_outside(
                stepper.into(),
                Message::TextSizeCommit,
                Message::TextSizeCancel,
            )
        } else {
            stepper.into()
        }
    }

    fn more(&self, layout: &Layout) -> Element<'_, Message> {
        let commands = self.reading.commands(self.open_menu.is_open());
        let group = |panel, value: &str, enabled| {
            self.reading
                .flyout(panel, value, enabled, Message::Reading, |p| {
                    self.more_panel(p)
                })
        };
        // Back to Start in one step, first in the menu.
        let mut items = column![
            commands.row(
                Icon::GridView,
                crate::fl!("menu-start-screen"),
                "",
                Some(Message::StartScreen),
                "View recent documents and choose a file to open.",
            ),
            doc::divider(),
        ];
        if !layout.forward_inline {
            // Back and Forward wait here together on a narrow bar.
            items = items
                .push(commands.row(
                    Icon::ChevronLeft,
                    crate::fl!("reading-back"),
                    "",
                    self.can_go_back().then_some(Message::Back),
                    "Return to the previous reading position.",
                ))
                .push(commands.row(
                    Icon::ChevronRight,
                    crate::fl!("reading-forward"),
                    "",
                    (!self.forward.is_empty()).then_some(Message::Forward),
                    "Go forward to the place you just left.",
                ))
                .push(doc::divider());
        }
        if !layout.assistant_inline || !layout.share_inline {
            if !layout.assistant_inline {
                #[cfg(target_os = "macos")]
                let assistant_msg = Message::OpenReadingAssistant;
                #[cfg(not(target_os = "macos"))]
                let assistant_msg = Message::ToggleAssistant;
                items = items.push(commands.row(
                    Icon::ChatBubble,
                    crate::fl!("assistant-title"),
                    "",
                    Some(assistant_msg),
                    "Open or choose your reading assistant.",
                ));
            }
            if !layout.share_inline {
                #[cfg(target_os = "macos")]
                let share_msg = Some(Message::Share);
                #[cfg(not(target_os = "macos"))]
                let share_msg = None;
                items = items.push(commands.row(
                    Icon::Upload,
                    crate::fl!("reading-share"),
                    "",
                    share_msg,
                    "Choose how to share this document.",
                ));
            }
            items = items.push(doc::divider());
        }
        let has_text = self.has_content();
        let inspector_key = crate::shortcuts::label(Action::Inspector).unwrap_or_default();
        let export_key = crate::shortcuts::label(Action::Export).unwrap_or_default();
        let print_key = crate::shortcuts::label(Action::Print).unwrap_or_default();
        let width = if self.full_width {
            crate::fl!("reading-width-full")
        } else {
            crate::fl!("reading-width-focused")
        };
        let laser_active = self.laser.active && !self.edit.active;
        let laser_enabled = !self.edit.active;
        let laser_row = button(
            row![
                container(bar::laser_icon(
                    15,
                    if laser_active {
                        bar::SymbolTint::Active
                    } else {
                        bar::SymbolTint::Ink
                    },
                ))
                .width(15)
                .center_x(15)
                .center_y(15),
                text(crate::fl!("laser-pointer"))
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .style(move |t| text::Style {
                        color: Some(if laser_active {
                            bar::accent(t)
                        } else {
                            bar::ink(t)
                        }),
                    }),
                space().width(Fill),
                text(crate::shortcuts::label(crate::shortcuts::Action::LaserPointer).unwrap_or_default()).size(bar::MENU_SHORTCUT_SIZE).style(move |t| text::Style {
                    color: Some(doc::row_hint(t, laser_enabled)),
                }),
            ]
            .spacing(7)
            .height(Fill)
            .align_y(Center),
        )
        .width(Fill)
        .height(26)
        .padding([0, 7])
        .style(move |t, status| bar::menu_row_style(t, status, laser_active))
        .on_press_maybe(
            (!self.edit.active)
                .then_some(Message::Laser(crate::pdf::window::laser::Event::Toggle)),
        );
        doc::menu(
            items
                .push(group(Group::Layout, &width, true))
                .push(group(Group::Paper, &controls::paper_name(self.paper), true))
                .push(group(
                    Group::Split,
                    if self.active_split().is_some() {
                        "On"
                    } else {
                        ""
                    },
                    true,
                ))
                .push(self.reading.locks_row(Message::Reading, false))
                .push(doc::divider())
                .push(commands.laser(laser_row, laser_active))
                .push(bar::open_menu::open_file_row(
                    &self.open_menu,
                    &self.recent_files,
                    9.,
                    Message::OpenMenu,
                ))
                .push(doc::divider())
                .push(commands.row(
                    Icon::Info,
                    crate::fl!("markdown-inspector"),
                    &inspector_key,
                    Some(Message::ToggleInspector),
                    "Show or hide information about this document.",
                ))
                .push(commands.row(
                    Icon::ContentCopy,
                    crate::fl!("reading-copy-markdown"),
                    "",
                    Some(Message::CopySource),
                    "Copy the full text with its Markdown formatting.",
                ))
                .push(doc::divider())
                .push(commands.row(
                    Icon::FileExport,
                    crate::fl!("reading-export-image"),
                    &export_key,
                    has_text.then_some(Message::Export),
                    "Save the formatted document as an image.",
                ))
                .push(commands.row(
                    Icon::Print,
                    crate::fl!("menu-print"),
                    &print_key,
                    has_text.then_some(Message::Print),
                    "Choose a printer and review the print settings.",
                ))
                .push(doc::divider())
                .push(commands.footer(Message::Tips(true), Message::OpenSettings)),
        )
    }

    /// Whether the second pane shows: the editor's split while editing.
    pub fn split_on(&self) -> bool {
        if self.edit.active {
            self.edit.pane == super::edit::EditPane::Split
        } else {
            self.split_active
        }
    }

    /// A group beside the Markdown menu.
    fn more_panel(&self, panel: Group) -> Element<'_, Message> {
        // Pressing the choice already in effect keeps the group open.
        let stay = Message::Reading(Control::Show(panel));
        let rows = match panel {
            Group::Layout => {
                let width = container(bar::pill::track(row![
                    controls::explain(
                        doc::segment(
                            text(crate::fl!("reading-width-focused")).size(bar::MENU_OPTION_SIZE),
                            !self.full_width,
                            if self.full_width {
                                Message::ToggleFullWidth
                            } else {
                                stay.clone()
                            }
                        ),
                        "Keep lines short and centered for easier reading."
                    ),
                    controls::explain(
                        doc::segment(
                            text(crate::fl!("reading-width-full")).size(bar::MENU_OPTION_SIZE),
                            self.full_width,
                            if self.full_width {
                                stay.clone()
                            } else {
                                Message::ToggleFullWidth
                            }
                        ),
                        "Use the full window width for the text."
                    ),
                ], 2, Some(usize::from(self.full_width))))
                .padding(2)
                .style(doc::field);
                let cursor_tint = if self.chrome.pan_mode {
                    bar::SymbolTint::Ink
                } else {
                    bar::SymbolTint::Active
                };
                let hand_tint = if self.chrome.pan_mode {
                    bar::SymbolTint::Active
                } else {
                    bar::SymbolTint::Ink
                };
                let pointer = container(bar::pill::track(row![
                    controls::explain(
                        doc::segment(
                            row![
                                bar::sf_symbol(
                                    "cursorarrow",
                                    Icon::ArrowSelector,
                                    12.0,
                                    14,
                                    false,
                                    cursor_tint
                                ),
                                text(crate::fl!("reading-pointer-cursor"))
                                    .size(bar::MENU_OPTION_SIZE)
                            ]
                            .spacing(5)
                            .align_y(Center),
                            !self.chrome.pan_mode,
                            Message::SetPanMode(false),
                        ),
                        "Drag over words to select text."
                    ),
                    controls::explain(
                        doc::segment(
                            row![
                                bar::sf_symbol(
                                    "hand.raised",
                                    Icon::Resize,
                                    12.0,
                                    14,
                                    false,
                                    hand_tint
                                ),
                                text(crate::fl!("reading-pointer-hand"))
                                    .size(bar::MENU_OPTION_SIZE)
                            ]
                            .spacing(5)
                            .align_y(Center),
                            self.chrome.pan_mode,
                            Message::SetPanMode(true),
                        ),
                        "Drag the page to move through the document."
                    ),
                ], 2, Some(usize::from(self.chrome.pan_mode))))
                .padding(2)
                .style(doc::field);
                column![
                    doc::menu_label(crate::fl!("reading-text-size")),
                    controls::explain(
                        self.stepper(true),
                        "Type a text size or use the buttons to adjust it."
                    ),
                    space().height(6),
                    doc::menu_label(crate::fl!("reading-width-label")),
                    width,
                    space().height(6),
                    doc::menu_label(crate::fl!("reading-pointer")),
                    pointer,
                    space().height(6),
                    self.reading.speed_section(Message::Reading),
                ]
            }
            Group::Paper => controls::paper_rows(self.paper, Message::Paper),
            Group::Split => self.reading.split_rows(
                controls::SplitActions {
                    active: self.active_split(),
                    orient: Message::ToggleSplitOrientation,
                    swap: (!self.edit.active)
                        .then_some(Message::Side(crate::ui::Outside::new(Action::SwapSides))),
                    link: (!self.edit.active).then_some(Message::LinkScrolling),
                },
                Message::Reading,
            ),
            Group::Locks => unreachable!("shared reading controls own these rows"),
            Group::Backdrop | Group::Display | Group::Tools => column![],
        };
        controls::panel(panel, rows)
    }

    pub(super) fn reading_page_width(&self, window: f32) -> f32 {
        if window >= OUTLINE_MIN && self.chrome.outline && self.headings().next().is_some() {
            window - OUTLINE_WIDTH
        } else {
            window
        }
    }

    /// The page with the contents list beside it, or over it in a narrow
    /// window. The list and the page keep their places in the widget tree
    /// whether or not it shows, so it can slide and the page move over.
    pub(super) fn with_outline<'a>(
        &self,
        page: Element<'a, Message>,
        width: f32,
        panels: u8,
    ) -> Element<'a, Message> {
        use ui::fade::{Look, slot};
        let paper = self.paper;
        let list = self.outline_list(width);
        let wide = width >= OUTLINE_MIN;
        let over = !wide && list.is_some();
        let (beside, above) = if wide { (list, None) } else { (None, list) };
        let panels = panels | u8::from(beside.is_some());
        let page = row![
            slot(beside, Look::FROM_LEFT).settled(),
            ui::follow::follow(page, panels).backdrop(move |theme| super::paper_style(paper, theme))
        ]
        .height(Fill);
        let page = mouse_area(page);
        stack![
            if over { page.on_press(Message::Outline) } else { page },
            slot(above, Look::FROM_LEFT).settled()
        ]
        .into()
    }

    fn outline_list<'a>(&self, width: f32) -> Option<Element<'a, Message>> {
        if (width >= OUTLINE_MIN && !self.chrome.outline)
            || (width < OUTLINE_MIN && !self.chrome.outline_overlay)
        {
            return None;
        }
        let current = self.geometry.y + self.geometry.viewport * 0.25;
        let headings: Vec<_> = self.headings().collect();
        if headings.is_empty() {
            return None;
        }
        let selected = headings
            .iter()
            .rev()
            .find(|(i, _, _)| {
                self.geometry
                    .blocks
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|(top, _)| top <= current)
            })
            .or_else(|| headings.first())
            .map(|(i, _, _)| *i);
        let entries = column(headings.into_iter().map(|(i, level, label)| {
            container(iced::widget::lazy(
                (
                    i,
                    level,
                    label,
                    selected == Some(i),
                    ui::component::tooltips_suppressed(),
                ),
                move |(_, _, label, _, suppress)| -> Element<'static, Message> {
                    let label = label.clone();
                    let active = selected == Some(i);
                    let indent = f32::from(level - 1) * 14. + 10.;
                    let font = if active {
                        bar::name_font()
                    } else {
                        ui::font::TEXT
                    };
                    let full = label;
                    let label = outline_label(&full, indent, font, OUTLINE_WIDTH);
                    let shortened = label != full;
                    let entry = button(
                        container(
                            text(label)
                                .size(13)
                                .font(font)
                                .wrapping(text::Wrapping::None),
                        )
                        .height(Fill)
                        .align_y(Center),
                    )
                    .on_press(Message::JumpTo(i))
                    .width(Fill)
                    .height(30)
                    .padding(iced::Padding::default().left(indent).right(1))
                    .style(move |t, status| {
                        let mut style = bar::sidebar_row_style(t, status, false);
                        if active {
                            (style.background, style.border) = bar::picked_row(t);
                        }
                        style.text_color = if active || level == 1 {
                            bar::title(t)
                        } else {
                            bar::ink(t)
                        };
                        style
                    });
                    // Like the file name in the reading bar, a shortened heading
                    // shows its full text on hover; one that fits needs no tip.
                    if shortened && !suppress {
                        bar::hover(entry, full)
                    } else {
                        entry.into()
                    }
                },
            ))
            .width(Fill)
            .height(30)
            .into()
        }));
        // The contents list is a sidebar: same 22-point zone and bar as the
        // PDF sidebar's (menus keep their own 9-point one).
        // The rows end OUTLINE_BAR_GUTTER before the list's edge, so the
        // widened scroll bar never covers the selected row's tint.
        let entries = entries.padding(iced::Padding::default().right(OUTLINE_BAR_GUTTER));
        let sidebar = container(crate::pdf::window::reading_scroll::decorate(
            scrollable(entries)
                .direction(iced::widget::scrollable::Direction::Vertical(
                    crate::pdf::window::reading_scroll::Kind::Sidebar.native(),
                ))
                .height(Fill)
                .style(|theme, status| {
                    let mut st = ui::style::scrollbar(theme, status);
                    crate::pdf::window::reading_scroll::transparent(&mut st);
                    st
                }),
            crate::pdf::window::reading_scroll::Kind::Sidebar,
        ))
        .width(OUTLINE_WIDTH)
        .height(Fill)
        .padding(10);
        Some(if width >= OUTLINE_MIN {
            sidebar.style(bar::paper).into()
        } else {
            sidebar.style(bar::menu_surface).into()
        })
    }

    pub(super) fn selection_pill_visible(&self) -> bool {
        self.selection_pill_enabled
            && !self.chrome.selecting.get()
            && !self.chrome.pill_dismissed
            && self.chrome.context.is_none()
            && self.chrome.name.is_none()
            && !self.chrome.more
            && !self.chrome.tips
            && !self.export_open()
            && self
                .chrome
                .selection
                .as_ref()
                .is_some_and(|s| !s.text.trim().is_empty())
    }

    pub(super) fn markdown_pill_overlay<'a>(
        &'a self,
        viewport_width: f32,
        side_pad: f32,
        column_width: f32,
    ) -> Option<Element<'a, Message>> {
        use crate::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};
        if !self.selection_pill_visible() {
            return None;
        }
        let sel = self.chrome.selection.as_ref()?;
        let mut actions = vec![PillAction {
            glyph: if self.chrome.pill_copied {
                PillGlyph::CopiedCheck
            } else {
                PillGlyph::Icon(Icon::ContentCopy)
            },
            tip: "Copy ⌘C".to_owned(),
            on_press: Message::PillCopy,
        }];
        #[cfg(target_os = "macos")]
        actions.push(PillAction {
            glyph: PillGlyph::Icon(Icon::Search),
            tip: "Look Up ⌃⌘D".to_owned(),
            on_press: Message::LookUpSelected,
        });
        if let Some(url) = selection_pill::single_bare_url(&sel.text) {
            actions.push(PillAction {
                glyph: PillGlyph::Icon(Icon::OpenInNew),
                tip: "Open Link".to_owned(),
                on_press: Message::LinkClicked(url),
            });
        }
        let vp_h = self.geometry.viewport.max(320.0);
        let pointer = self.chrome.pill_pointer.get();
        // Markdown lays out `container(document).max_width(width).width(Fill)` inside
        // `page` padded by `side_pad`, so the text column starts at `side_pad` and
        // ends at `side_pad + column_width` (leaving real right-margin room whenever
        // `viewport_width > side_pad + column_width + 40`).
        let col_left = side_pad.max(16.0);
        let col_right = (col_left + column_width).min(viewport_width - 16.0);
        let anchor_y = pointer
            .map(|p| p.y.clamp(24.0, (vp_h - 48.0).max(24.0)))
            .unwrap_or(120.0);
        let anchor_x = pointer
            .map(|p| p.x.clamp(col_left, col_right))
            .unwrap_or((col_left + col_right) * 0.5);
        let line = iced::Rectangle::new(
            iced::Point::new(col_left, (anchor_y - 10.0).max(8.0)),
            iced::Size::new((anchor_x - col_left).clamp(40.0, column_width), 20.0),
        );
        let placement = selection_pill::place(PlacementInput {
            first_line: line,
            last_line: line,
            viewport: iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(viewport_width, vp_h),
            ),
            column_right: col_right,
            margin_edge: viewport_width,
            button_count: actions.len(),
            pointer,
        });
        let right_at = pointer.unwrap_or(iced::Point::new(placement.bounds.x, placement.bounds.y));
        Some(selection_pill::overlay(
            placement,
            actions,
            self.chrome.modifiers.shift(),
            Some(Message::Context(Some(right_at))),
        ))
    }

    pub(super) fn with_context<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        let page = Element::new(ui::bound::Bound::new((), page).observe(
            move |event, cursor, bounds| {
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Left
                    ))
                ) && cursor.is_over(bounds)
                {
                    self.chrome.selecting.set(true);
                }
                if let Some(pos) = cursor.position_in(bounds)
                    && matches!(
                        event,
                        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                            iced::mouse::Button::Left
                        ))
                    )
                {
                    self.chrome.selecting.set(false);
                    self.chrome.pill_pointer.set(Some(pos));
                    self.chrome.lookup_window_point.set(Some((
                        f64::from(bounds.x + pos.x),
                        f64::from(bounds.y + pos.y),
                    )));
                } else if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                        iced::mouse::Button::Left
                    ))
                ) {
                    self.chrome.selecting.set(false);
                }
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Left
                    ))
                ) && self.chrome.selection.is_some()
                {
                    return Some((Message::TextSelected(None), false));
                }
                #[cfg(target_os = "macos")]
                if matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Other(winit::platform::force_click::BUTTON)
                    ))
                ) && self.chrome.selection.is_some()
                {
                    return Some((Message::LookUpSelected, true));
                }
                None
            },
        ));
        // The same live shortcuts the menu bar and the PDF menus show.
        let key = |action| crate::shortcuts::label(action).unwrap_or_default();
        doc::with_context(
            page,
            self.chrome.context,
            move || {
                let mut items = column![];
                #[cfg(target_os = "macos")]
                if self.ask_source().is_some() {
                    items = items.push(doc::menu_row(
                        Icon::SmartToy,
                        self.ask_destination.label(),
                        "",
                        Some(Message::Ask(self.ask_destination.clone(), self.content_revision)),
                    ));
                }
                if let Some(selection) = &self.chrome.selection {
                    let excerpt: String = selection.text.chars().take(20).collect();
                    let excerpt = if selection.text.chars().count() > 20 {
                        format!("{excerpt}…")
                    } else {
                        excerpt
                    };
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy"),
                        &key(crate::shortcuts::Action::Copy),
                        Some(Message::CopySelected),
                    ));
                    #[cfg(target_os = "macos")]
                    {
                        items = items.push(doc::menu_row(
                            Icon::AutoStories,
                            crate::fl!("pdf-look-up", text = excerpt.clone()),
                            "⌃⌘D",
                            Some(Message::LookUpSelected),
                        ));
                    }
                    items = items.push(doc::menu_row(
                        Icon::Language,
                        crate::fl!("pdf-search-web"),
                        "",
                        Some(Message::SearchWebSelected),
                    ));
                    items = items.push(doc::menu_row(
                        Icon::Search,
                        format!("Search “{excerpt}”"),
                        "",
                        Some(Message::SearchSelected),
                    ));
                    // Right-clicking directly on a word shows the focused word menu only.
                    if self.chrome.context_word && self.chrome.context_link.is_none() {
                        return doc::menu(items);
                    }
                }
                if let Some(link) = &self.chrome.context_link {
                    items = items
                        .push(doc::menu_row(
                            Icon::Link,
                            crate::fl!("reading-open-link"),
                            "",
                            Some(Message::LinkClicked(link.clone())),
                        ))
                        .push(doc::menu_row(
                            Icon::ContentCopy,
                            crate::fl!("reading-copy-link"),
                            "",
                            Some(Message::CopyLink(link.clone())),
                        ))
                        .push(doc::divider());
                }
                if let Some((source, kind, code_index)) = &self.chrome.context_rich {
                    match kind {
                        super::rich::RichKind::Mermaid => {
                            items = items.push(doc::menu_row(
                                Icon::ContentCopy,
                                "Copy Diagram Source",
                                "",
                                Some(Message::CopyBlock(source.clone())),
                            ));
                            if let Some(index) = *code_index {
                                let label = if self.rich_show_source.contains(&index) {
                                    "Show Diagram"
                                } else {
                                    "Show Source"
                                };
                                items = items.push(doc::menu_row(
                                    Icon::Edit,
                                    label,
                                    "",
                                    Some(Message::ToggleMermaidSource(index)),
                                ));
                            }
                        }
                        super::rich::RichKind::Math => {
                            items = items.push(doc::menu_row(
                                Icon::ContentCopy,
                                "Copy LaTeX",
                                "",
                                Some(Message::CopyBlock(source.clone())),
                            ));
                        }
                    }
                } else if let Some(code) = &self.chrome.context_code {
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy-code"),
                        "",
                        Some(Message::CopyBlock(code.clone())),
                    ));
                }
                #[cfg(target_os = "macos")]
                let share = Some(Message::Share);
                #[cfg(not(target_os = "macos"))]
                let share = None;
                let has_text = self.has_content();
                if self.chrome.selection.is_none() {
                    items = items.push(doc::menu_row(
                        Icon::ContentCopy,
                        crate::fl!("reading-copy-all-markdown"),
                        "",
                        Some(Message::CopySource),
                    ));
                }
                doc::menu(
                    items
                        .push(doc::divider())
                        .push(doc::menu_row(
                            Icon::ZoomIn,
                            crate::fl!("reading-larger-text"),
                            &key(crate::shortcuts::Action::ZoomIn),
                            Some(Message::ZoomIn),
                        ))
                        .push(doc::menu_row(
                            Icon::ZoomOut,
                            crate::fl!("reading-smaller-text"),
                            &key(crate::shortcuts::Action::ZoomOut),
                            Some(Message::ZoomOut),
                        ))
                        .push(doc::menu_row(
                            Icon::OneToOne,
                            crate::fl!("reading-actual-size"),
                            &key(crate::shortcuts::Action::ActualSize),
                            Some(Message::ActualSize),
                        ))
                        .push(doc::divider())
                        .push(doc::menu_row(
                            Icon::Upload,
                            crate::fl!("reading-share"),
                            "",
                            share,
                        ))
                        .push(doc::menu_row(
                            Icon::Print,
                            crate::fl!("reading-print"),
                            &key(crate::shortcuts::Action::Print),
                            has_text.then_some(Message::Print),
                        )),
                )
            },
            Message::Context,
        )
    }

    #[cfg(target_os = "macos")]
    pub(super) fn look_up_selected(&mut self) -> Task<Message> {
        self.chrome.pill_dismissed = true;
        let position = self
            .chrome
            .context
            .take()
            .map(|point| (f64::from(point.x), f64::from(point.y)))
            .or_else(|| self.chrome.lookup_window_point.get())
            .or_else(crate::lookup_macos::pointer_in_key_window);
        if let Some((text, position)) = self.chrome.selection.as_ref().zip(position) {
            crate::lookup_macos::show(&text.text, position, f64::from(self.font_size));
        }
        Task::none()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn look_up_word(&mut self, word: &str) -> Task<Message> {
        if let Some(at) = crate::lookup_macos::pointer_in_key_window() {
            crate::lookup_macos::show(word, at, f64::from(self.font_size));
        }
        Task::none()
    }

    pub(super) fn edit_strip(&self, width: f32) -> Element<'_, Message> {
        use super::edit::EditPane;
        let dirty = self.edit.is_dirty();
        let status_label = if self.edit.saving {
            crate::fl!("markdown-saving")
        } else if dirty {
            crate::fl!("markdown-edited")
        } else {
            crate::fl!("markdown-saved")
        };
        let left = row![
            text(crate::fl!("markdown-editing"))
                .size(12)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .style(|t| text::Style {
                    color: Some(bar::ink(t)),
                }),
            text(status_label).size(12).style(|t| text::Style {
                color: Some(bar::paper_hint(t)),
            }),
        ]
        .spacing(8)
        .align_y(Center);

        let allow_split = width >= 900.0
            || self.split_orientation == prev_store::settings::SplitOrientation::Horizontal;
        let effective_pane = if !allow_split && self.edit.pane == EditPane::Split {
            EditPane::Source
        } else {
            self.edit.pane
        };
        let mut segs = row![].spacing(2).align_y(Center);
        let seg = |label: String, pane: EditPane| {
            let active = effective_pane == pane;
            button(container(text(label).size(11.5)).center_x(64).center_y(24))
                .width(64)
                .height(24)
                .padding(0)
                .on_press(Message::SetEditPane(pane))
                .style(move |t, status| bar::segment_style(t, status, active))
        };
        segs = segs.push(seg(crate::fl!("markdown-source"), EditPane::Source));
        if allow_split {
            segs = segs.push(seg(crate::fl!("markdown-split"), EditPane::Split));
        }
        segs = segs.push(seg(crate::fl!("markdown-preview"), EditPane::Preview));
        let panes: &[EditPane] = if allow_split {
            &[EditPane::Source, EditPane::Split, EditPane::Preview]
        } else {
            &[EditPane::Source, EditPane::Preview]
        };
        let chosen = panes.iter().position(|&pane| pane == effective_pane);
        let switcher_box = container(bar::pill::track(segs, panes.len(), chosen)).padding(2).style(|t| {
            let s = ui::Scheme::of(t);
            container::Style::default()
                .background(s.tab_well)
                .border(iced::border::rounded(8))
        });
        let switcher: Element<'_, Message> = if effective_pane == EditPane::Split {
            let next = self.split_orientation.toggled();
            let (sym, tip) = match self.split_orientation {
                prev_store::settings::SplitOrientation::Vertical => (
                    "rectangle.split.1x2",
                    "Switch to Top & Bottom Split",
                ),
                prev_store::settings::SplitOrientation::Horizontal => (
                    "rectangle.split.2x1",
                    "Switch to Side by Side Split",
                ),
            };
            let flip = bar::hover(
                button(
                    container(bar::sf_symbol(
                        sym,
                        Icon::TwoPager,
                        12.0,
                        14,
                        false,
                        bar::SymbolTint::Ink,
                    ))
                    .center(24),
                )
                .width(26)
                .height(26)
                .padding(0)
                .on_press(Message::SetSplitOrientation(next))
                .style(|t, status| bar::menu_row_style(t, status, false)),
                tip.to_owned(),
            );
            row![switcher_box, flip].spacing(6).align_y(Center).into()
        } else {
            switcher_box.into()
        };

        let done_btn = button(container(text(crate::fl!("reading-done")).size(12)).center_y(24))
            .height(24)
            .padding([0, 10])
            .on_press(Message::ToggleEdit)
            .style(|t, status| bar::menu_row_style(t, status, false));

        let can_save = dirty && !self.edit.saving;
        let save_btn = bar::hover(
            button(
                container(text(crate::fl!("menu-save")).size(12).font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }))
                .center_y(24),
            )
            .height(24)
            .padding([0, 12])
            .on_press_maybe(can_save.then_some(Message::SaveEdit))
            .style(move |t, status| {
                let s = ui::Scheme::of(t);
                let (bg, fg) = if !can_save {
                    (s.tool_sel, s.disabled)
                } else {
                    match status {
                        button::Status::Hovered => (s.filled_hover, s.on_filled),
                        button::Status::Pressed => (s.filled_pressed, s.on_filled),
                        _ => (s.filled, s.on_filled),
                    }
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    border: iced::border::rounded(7),
                    ..button::Style::default()
                }
            }),
            format!(
                "{}  {}",
                crate::fl!("menu-save"),
                crate::shortcuts::label(Action::Save).unwrap_or_else(|| "⌘S".to_owned())
            ),
        );

        let right = row![done_btn, save_btn].spacing(6).align_y(Center);
        let strip = container(
            row![
                left,
                space().width(Fill),
                switcher,
                space().width(Fill),
                right
            ]
            .align_y(Center),
        )
        .width(Fill)
        .height(36)
        .padding([0, 14])
        .align_y(Center)
        .style(|t| {
            let s = ui::Scheme::of(t);
            container::Style::default()
                .background(s.chrome)
                .border(iced::Border {
                    color: s.outline_variant,
                    width: 0.0,
                    radius: 0.0.into(),
                })
        });
        column![
            strip,
            container(space()).width(Fill).height(1).style(
                |t| container::Style::default().background(ui::Scheme::of(t).outline_variant)
            )
        ]
        .into()
    }

    pub(super) fn external_change_banner(&self) -> Element<'_, Message> {
        let banner_text = crate::fl!("file-changed-banner", file = self.filename());
        let show_theirs =
            button(container(text(crate::fl!("file-show-theirs")).size(12)).center_y(24))
                .height(24)
                .padding([0, 10])
                .on_press(Message::ShowTheirVersion(false))
                .style(|t, status| bar::choice_style(t, status, false));
        let keep = button(container(text(crate::fl!("file-keep-editing")).size(12)).center_y(24))
            .height(24)
            .padding([0, 10])
            .on_press(Message::KeepEditing)
            .style(|t, status| bar::choice_style(t, status, false));
        container(
            row![
                text(banner_text).size(12.5).style(|t| text::Style {
                    color: Some(ui::Scheme::of(t).on_surface),
                }),
                space().width(Fill),
                show_theirs,
                keep,
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill)
        .height(38)
        .padding([0, 14])
        .align_y(Center)
        .style(|t| {
            let s = ui::Scheme::of(t);
            container::Style::default()
                .background(s.secondary_container)
                .border(iced::Border {
                    color: s.outline_variant,
                    width: 1.0,
                    radius: 0.0.into(),
                })
        })
        .into()
    }

    pub(super) fn edit_body<'a>(&'a self, theme: &Theme, width: f32) -> Element<'a, Message> {
        use super::edit::{EditPane, HighlightSettings, MarkdownHighlighter, format_token};
        let pane = if width < 900.0
            && self.edit.pane == EditPane::Split
            && self.split_orientation == prev_store::settings::SplitOrientation::Vertical
        {
            EditPane::Source
        } else {
            self.edit.pane
        };
        if pane == EditPane::Preview {
            return self.document(theme, width);
        }
        let editor_font_size = (f32::from(self.font_size) * 0.875).clamp(11.0, 28.0);
        let hl_settings = HighlightSettings::from_theme(theme);
        let editor = iced::widget::text_editor(&self.edit.content)
            .id(self.edit.editor_id.clone())
            .font(iced::Font::MONOSPACE)
            .size(editor_font_size)
            .line_height(iced::widget::text::LineHeight::Relative(1.55))
            .height(Fill)
            .padding(iced::Padding {
                top: 24.0,
                right: 32.0,
                bottom: 32.0,
                left: 32.0,
            })
            .on_action(Message::EditAction)
            .highlight_with::<MarkdownHighlighter>(hl_settings, format_token)
            .style(|t, _| {
                let s = ui::Scheme::of(t);
                iced::widget::text_editor::Style {
                    background: s.surface_container_low.into(),
                    border: iced::Border::default(),
                    placeholder: s.hint,
                    value: s.on_surface,
                    selection: s.selection,
                }
            });
        let source_col = if self.full_width || pane == EditPane::Split {
            container(editor).width(Fill).height(Fill).style(|t| {
                container::Style::default().background(ui::Scheme::of(t).surface_container_low)
            })
        } else {
            let max_w = (super::MAX_WIDTH * self.zoom() + 64.0).min(width);
            container(container(editor).max_width(max_w).width(Fill).height(Fill))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .style(|t| {
                    container::Style::default().background(ui::Scheme::of(t).surface_container_low)
                })
        };
        if pane == EditPane::Split {
            match self.split_orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    let half = ((width - 1.0) * 0.5).max(240.0);
                    let divider = container(space()).width(1).height(Fill).style(|t| {
                        container::Style::default().background(ui::Scheme::of(t).outline_variant)
                    });
                    row![
                        container(source_col)
                            .width(iced::Length::FillPortion(1))
                            .height(Fill),
                        divider,
                        container(self.document(theme, half))
                            .width(iced::Length::FillPortion(1))
                            .height(Fill),
                    ]
                    .height(Fill)
                    .into()
                }
                prev_store::settings::SplitOrientation::Horizontal => {
                    let divider = container(space()).width(Fill).height(1).style(|t| {
                        container::Style::default().background(ui::Scheme::of(t).outline_variant)
                    });
                    column![
                        container(source_col)
                            .width(Fill)
                            .height(iced::Length::FillPortion(1)),
                        divider,
                        container(self.document(theme, width))
                            .width(Fill)
                            .height(iced::Length::FillPortion(1)),
                    ]
                    .width(Fill)
                    .height(Fill)
                    .into()
                }
            }
        } else {
            source_col.into()
        }
    }

    pub(super) fn with_edit_sheets<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(scope) = self.edit_sheet_id() else {
            return base;
        };
        let base = ui::bound::Bound::new((), base).block_keyboard(true);
        let sheet_card = |title: String, detail: String, actions: Element<'a, Message>| {
            let card = container(
                column![
                    text(title)
                        .size(16)
                        .font(iced::Font {
                            weight: iced::font::Weight::Semibold,
                            ..ui::font::TEXT
                        })
                        .style(|t| text::Style {
                            color: Some(ui::Scheme::of(t).on_surface),
                        }),
                    text(detail).size(13).style(|t| text::Style {
                        color: Some(ui::Scheme::of(t).on_surface_variant),
                    }),
                    space().height(8),
                    actions,
                ]
                .spacing(8),
            )
            .width(420)
            .padding(20)
            .style(|t| {
                let s = ui::Scheme::of(t);
                container::Style::default()
                    .background(s.menu)
                    .border(iced::border::rounded(14).width(1).color(s.outline_variant))
                    .shadow(iced::Shadow {
                        color: iced::Color::from_rgba8(0, 0, 0, if s.dark { 0.45 } else { 0.22 }),
                        offset: iced::Vector::new(0.0, 12.0),
                        blur_radius: 32.0,
                    })
            });
            let backdrop = container(iced::widget::opaque(card))
                .id(scope.clone())
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill)
                .style(|t| {
                    let dark = ui::Scheme::of(t).dark;
                    container::Style::default().background(iced::Color::from_rgba8(
                        0,
                        0,
                        0,
                        if dark { 0.45 } else { 0.25 },
                    ))
                });
            iced::widget::opaque(backdrop)
        };

        let filled_btn = |label: String, msg: Message| {
            let face = button(
                container(text(label).size(13).font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }))
                .center_y(30),
            )
            .height(30)
            .padding([0, 14])
            .on_press(msg.clone())
            .style(|t, status| {
                let s = ui::Scheme::of(t);
                let bg = match status {
                    button::Status::Hovered => s.filled_hover,
                    button::Status::Pressed => s.filled_pressed,
                    _ => s.filled,
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: s.on_filled,
                    border: iced::border::rounded(8),
                    ..button::Style::default()
                }
            });
            ui::key_button::button(face, msg)
        };

        let plain_btn = |label: String, msg: Message| {
            let face = button(container(text(label).size(13)).center_y(30))
                .height(30)
                .padding([0, 12])
                .on_press(msg.clone())
                .style(|t, status| {
                    let s = ui::Scheme::of(t);
                    let bg = match status {
                        button::Status::Hovered => s.hover,
                        button::Status::Pressed => s.pressed,
                        _ => iced::Color::TRANSPARENT,
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: s.on_surface,
                        border: iced::border::rounded(8).width(1).color(s.outline),
                        ..button::Style::default()
                    }
                });
            ui::key_button::button(face, msg)
        };

        if self.edit.confirm_show_theirs {
            let sheet = sheet_card(
                format!("Discard your changes to “{}”?", self.filename()),
                "Loading the version from disk will discard the edits you haven’t saved yet."
                    .to_owned(),
                row![
                    space().width(Fill),
                    plain_btn(crate::fl!("common-cancel"), Message::DismissConflict),
                    filled_btn(
                        crate::fl!("file-show-theirs"),
                        Message::ShowTheirVersion(true),
                    ),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return stack![base, sheet].into();
        }
        if self.edit.conflict_sheet {
            let sheet = sheet_card(
                crate::fl!("file-changed-elsewhere", file = self.filename()),
                "Cove kept that file untouched so nothing is lost. You can save your version as a copy or view their version."
                    .to_owned(),
                row![
                    plain_btn(crate::fl!("common-cancel"), Message::DismissConflict),
                    space().width(Fill),
                    plain_btn(
                        crate::fl!("file-show-theirs"),
                        Message::ShowTheirVersion(false),
                    ),
                    filled_btn(crate::fl!("file-save-copy"), Message::SaveAsCopy),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return stack![base, sheet].into();
        }
        if self.edit.pending_leave.is_some() {
            let sheet = sheet_card(
                format!(
                    "Do you want to save the changes you made to “{}”?",
                    self.filename()
                ),
                "Your changes will be lost if you don’t save them.".to_owned(),
                row![
                    plain_btn(
                        "Don’t Save".to_owned(),
                        Message::LeaveDecision(super::LeaveChoice::DontSave),
                    ),
                    space().width(Fill),
                    plain_btn(
                        crate::fl!("common-cancel"),
                        Message::LeaveDecision(super::LeaveChoice::Cancel),
                    ),
                    filled_btn(
                        crate::fl!("menu-save"),
                        Message::LeaveDecision(super::LeaveChoice::Save),
                    ),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return stack![base, sheet].into();
        }
        base.into()
    }

    pub(super) fn with_tips<'a>(&self, base: Element<'a, Message>) -> Element<'a, Message> {
        if self.chrome.tips {
            let scrim = mouse_area(container(space()).width(Fill).height(Fill).style(
                |t: &iced::Theme| {
                    container::Style::default().background(if t.extended_palette().is_dark {
                        iced::Color::BLACK.scale_alpha(0.48)
                    } else {
                        iced::Color::BLACK.scale_alpha(0.28)
                    })
                },
            ))
            .on_press(Message::Tips(false));
            let badge = container(ui::icon(Icon::Lightbulb, 18).style(|t| text::Style {
                color: Some(bar::accent(t)),
            }))
            .center_x(30)
            .center_y(30)
            .style(|t| {
                container::Style::default()
                    .background(bar::document::selected(t))
                    .border(iced::border::rounded(15))
            });
            let done = button(
                container(
                    text(crate::fl!("reading-done"))
                        .size(13)
                        .font(bar::name_font()),
                )
                .center_y(28.),
            )
            .height(28)
            .padding([0, 18])
            .style(|t, status| button::Style {
                background: Some(bar::cta_fill(t, status).into()),
                text_color: bar::cta_ink(t),
                border: iced::border::rounded(8),
                ..Default::default()
            })
            .on_press(Message::Tips(false));
            let card = container(
                column![
                    row![
                        badge,
                        column![
                            text(crate::fl!("reading-cove-tips"))
                                .size(17)
                                .font(bar::name_font())
                                .style(|t| text::Style {
                                    color: Some(bar::title(t)),
                                }),
                            text(crate::fl!("tips-subtitle"))
                                .size(12)
                                .style(|t| text::Style {
                                    color: Some(bar::paper_hint(t)),
                                }),
                        ]
                        .spacing(1),
                    ]
                    .spacing(12)
                    .align_y(Center),
                    crate::pdf::window::reading_scroll::decorate(
                        scrollable(
                            container(
                                text(crate::fl!("reading-markdown-tips"))
                                    .size(13)
                                    .line_height(1.55)
                                    .style(|t| text::Style {
                                        color: Some(bar::ink(t)),
                                    }),
                            )
                            .width(Fill)
                            .padding([12, 14])
                            .style(|t| {
                                container::Style::default()
                                    .background(ui::Scheme::of(t).chrome)
                                    .border(iced::border::rounded(10))
                            }),
                        )
                        .direction(iced::widget::scrollable::Direction::Vertical(
                            iced::widget::scrollable::Scrollbar::new()
                                .width(3)
                                .scroller_width(3)
                                .margin(3),
                        ))
                        .height(iced::Length::Shrink)
                        .style(|theme, status| {
                            let mut st = ui::style::scrollbar(theme, status);
                            crate::pdf::window::reading_scroll::transparent(&mut st);
                            st
                        }),
                        crate::pdf::window::reading_scroll::Kind::Menu,
                    ),
                    container(done).align_right(Fill),
                ]
                .spacing(14),
            )
            .width(560)
            .max_height(640)
            .padding([18, 22])
            .style(|t| {
                let surface = bar::menu_surface(t);
                container::Style {
                    border: iced::border::rounded(14)
                        .width(1)
                        .color(surface.border.color),
                    shadow: iced::Shadow {
                        color: iced::Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                            0.48
                        } else {
                            0.20
                        }),
                        offset: iced::Vector::new(0., 12.),
                        blur_radius: 32.,
                    },
                    ..surface
                }
            });
            stack![
                base,
                iced::widget::opaque(stack![
                    scrim,
                    container(iced::widget::opaque(card)).center(Fill)
                ])
            ]
            .into()
        } else {
            base
        }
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

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
pub(super) fn word_at(text: &str, offset: usize) -> &str {
    word_range_at(text, offset).map_or("", |r| &text[r])
}

#[cfg(test)]
mod outline_label_tests {
    use super::*;

    fn load_fonts() {
        static FONTS: std::sync::Once = std::sync::Once::new();
        FONTS.call_once(|| {
            let mut system = iced::advanced::graphics::text::font_system()
                .write()
                .unwrap();
            for file in ui::font::files().chain(bar::fonts()) {
                system.load_font(file);
            }
        });
    }

    const HEADINGS: [(&str, u8); 6] = [
        ("Coastal Watershed Survey Lab Notes", 1),
        ("1. Sediment Transport & Shoreline Dynamics", 2),
        ("1.1 Longshore Current Measurement", 3),
        ("2.1 Salt Marsh Accretion and the Sediment Budgets", 3),
        ("3. Groundwater Seepage", 2),
        ("3.1 Beach Cusp Formations", 3),
    ];

    /// Numbered headings keep their own text at every sidebar width: cut only
    /// at the end with one "…", never in the middle, never a bare "…", and
    /// always at least the first word. The cut text fits the row's width.
    #[test]
    fn contents_rows_show_heading_text_cut_only_at_the_end() {
        load_fonts();
        for width in [200., 232., 280.] {
            for (heading, level) in HEADINGS {
                let indent = f32::from(level - 1) * 14. + 10.;
                for font in [ui::font::TEXT, bar::name_font()] {
                    let shown = outline_label(heading, indent, font, width);
                    let first_word = heading.split_whitespace().next().unwrap();
                    assert!(
                        shown.starts_with(first_word),
                        "{width} pt: {heading:?} showed {shown:?}, without its first word"
                    );
                    assert_ne!(shown, "…");
                    assert!(!shown.contains("..."), "{shown:?}");
                    match shown.strip_suffix('…') {
                        None => assert_eq!(shown, heading),
                        Some(head) => {
                            assert!(!head.contains('…'), "{shown:?} cut twice");
                            assert!(
                                heading.starts_with(head),
                                "{width} pt: {shown:?} is not the start of {heading:?}"
                            );
                            let room = width - OUTLINE_ROW_CHROME - indent;
                            assert!(doc::measure(&shown, 13., font) <= room, "{shown:?}");
                        }
                    }
                }
            }
        }
        // A wide list shows the short headings whole.
        let indent = 2. * 14. + 10.;
        assert_eq!(
            outline_label("3.1 Beach Cusp Formations", indent, ui::font::TEXT, 280.),
            "3.1 Beach Cusp Formations"
        );
    }

    #[test]
    fn end_cut_keeps_at_least_one_character() {
        assert_eq!(fit_end("Glycolysis", |s| s.chars().count() <= 1), "G…");
        assert_eq!(fit_end("Glycolysis", |s| s.chars().count() <= 5), "Glyc…");
        assert_eq!(fit_end("  Glycolysis  ", |_| true), "Glycolysis");
        assert_eq!(fit_end("1. Cell Energy", |s| s.chars().count() <= 4), "1.…");
    }
}

#[cfg(target_os = "macos")]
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
        self.chrome.context_rich.as_ref()
            .map(|(source, _, _)| source.as_str())
            .or(self.chrome.context_code.as_deref())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn take_ask_draft(&mut self, revision: u64) -> Option<crate::ask::Draft> {
        let draft = self.ask_source()
            .filter(|_| revision == self.content_revision)
            .map(|text| crate::ask::Draft::text(text.to_owned()));
        let _ = self.update_chrome(Message::Context(None));
        draft
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn ask_follows_the_highlight_after_either_order_of_markdown_right_click_events() {
    let (mut doc, _) = MarkdownWindow::open("draft.md".into());
    doc.items = iced::widget::markdown::parse("# A\n\nVisible paragraph\n\n# B\n\nPrivate tail").collect();
    doc.geometry.blocks = (0..4).map(|i| Some((i as f32 * 100.,80.))).collect();
    doc.geometry.viewport = 185.;
    for word_first in [true, false] {
        for (block, offset, expected) in [(0, 3, "αβ\n心 🧪"), (1, 0, "different"), (1, 11, "word")] {
            doc.chrome.selection = Some(Selection { block: 0, range: 0..12, text: "αβ\n心 🧪".into() });
            let word = Message::RightClickWord { block, offset, plain: "different word".into() };
            let click = Message::Context(Some(iced::Point::ORIGIN));
            let events = if word_first { [word, click] } else { [click, word] };
            for message in events { let _ = doc.update(message); }
            assert_eq!(doc.selected_text(), Some(expected));
            assert_eq!(doc.take_ask_draft(doc.content_revision).unwrap().text, expected);
            assert!(doc.take_ask_draft(doc.content_revision).is_none());
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn ask_never_falls_back_to_the_markdown_viewport() {
    let (mut doc, _) = MarkdownWindow::open("draft.md".into());
    doc.items = iced::widget::markdown::parse("Unselected grades").collect();
    doc.geometry.blocks = vec![Some((0., 100.))];
    doc.geometry.viewport = 185.;
    let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
    assert!(doc.take_ask_draft(doc.content_revision).is_none());
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn ask_uses_only_the_right_clicked_code_or_diagram_in_either_event_order() {
    for inner_first in [true,false] {
        for (source, hit) in [
            ("  if x < 0 { return; }\n", Message::CodeContext("  if x < 0 { return; }\n".into())),
            ("graph LR\nA --> B", Message::RichContext { source:"graph LR\nA --> B".into(), kind: super::rich::RichKind::Mermaid, code_index: Some(5) }),
        ] {
            let (mut doc, _) = MarkdownWindow::open("draft.md".into());
            let click = Message::Context(Some(iced::Point::ORIGIN));
            for message in if inner_first { [hit,click] } else { [click,hit] } {
                let _ = doc.update(message);
            }
            assert_eq!(doc.take_ask_draft(doc.content_revision).unwrap().text, source);
            let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
            assert!(doc.take_ask_draft(doc.content_revision).is_none());
            let _ = doc.update(Message::Context(Some(iced::Point::ORIGIN)));
            let _ = doc.update(Message::CodeContext("stale".into()));
            assert!(doc.take_ask_draft(doc.content_revision + 1).is_none());
        }
    }
}
