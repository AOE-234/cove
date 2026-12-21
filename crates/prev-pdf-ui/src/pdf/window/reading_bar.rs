//! Mac PDF reading controls. All document actions go through the window's
//! existing messages. Only opening the existing native Share menu is new.

mod layout;
mod page_tools;
#[path = "reading_bar/bar.rs"]
mod toolbar;

use layout::progressive_fit;

pub(super) mod arranging;
pub(crate) mod customize;
mod fullscreen;
use crate::ui::text_field as page_field;

use super::*;
use crate::ui::reading::controls::{self, Panel};
use crate::ui::reading::{self as bar, BarScale, Glyph, document as doc};
use bar::more::menu_row;
use bar::search_pill::{self, SEARCH_BASIS, SearchPillSpec, StatusAttach};
use customize::{BarLayout, Customize, Item, Layout, TargetBar, place_zones};
use doc::measure;
use iced::widget::{button, text as label};

const POPOVER_GAP: f32 = 6.; // standard gap below reading bar anchor (matches popover.rs)
/// Search's narrowest width, still showing the word "Search".
const SEARCH_MIN: f32 = 90.;
const SEARCH_CAP: f32 = 160.;

/// The widths the Search field takes in the ordinary bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SearchSizes {
    /// Narrowest, when tools have gone into the `…` menu.
    pub min: f32,
    /// What it takes before the name grows.
    pub basis: f32,
    /// Widest, once the name has its room.
    pub cap: f32,
}

impl SearchSizes {
    /// An empty field: the word "Search" and its ⌘F hint.
    pub const IDLE: Self = Self {
        min: SEARCH_MIN,
        basis: SEARCH_BASIS,
        cap: SEARCH_CAP,
    };

    /// A field holding a search keeps at least `min` room for
    /// the typed word (about twelve letters and the caret), a four-digit match
    /// count, and Clear (so narrow bars like 480 pt stay inline without dropping
    /// the count onto the tab row), and immediately expands up to `basis`/`cap`
    /// ahead of extra tools so the clickable Previous/Next arrows and magnifier
    /// stay visible whenever room exists.
    pub fn searching(scale: BarScale) -> Self {
        let line = crate::fl!("pdf-search-match", current = 8888, total = 8888);
        let (min, full) = search_pill::widths(scale, &line);
        Self {
            min,
            basis: full,
            cap: full.max(SEARCH_CAP),
        }
    }
}

/// The right edge of the green window button in AppKit's unified toolbar:
/// origin 65, diameter 14.
const GREEN_BUTTON_EDGE: f32 = 79.;
const NAME_FIRST: f32 = 100.;
const NAME_CAP: f32 = 240.;
const WIDE_NAME_CAP: f32 = 520.;
/// Room between the name and the Search icon ink or pill.
const NAME_SPACE: f32 = 16.;
/// The name's width before Back and Forward, then the pill, return: enough
/// for a shortened name to start with more than one letter.
const NAME_READS: f32 = 112.;
/// Tools kept ahead of the Search pill: the sidebar, then Back and Forward.
const KEPT: usize = 3;
/// The zoom pair appears only while each of the four equal
/// spaces around it, the name and Search keeps at least this much, ink to
/// ink, so the bar never looks crowded for it.
const ZOOM_SPACE: f32 = 40.;
#[cfg(test)]
const HIDE_FIRST: [Glyph; 11] = [
    Glyph::Split,
    Glyph::Assistant,
    Glyph::Share,
    Glyph::Info,
    Glyph::Page,
    Glyph::Rotate,
    Glyph::Width,
    Glyph::Pen,
    Glyph::Back,
    Glyph::Forward,
    Glyph::Sidebar,
];
const RIGHT: [Glyph; 8] = [
    Glyph::Assistant,
    Glyph::Width,
    Glyph::Page,
    Glyph::Rotate,
    Glyph::Pen,
    Glyph::Info,
    Glyph::Share,
    Glyph::More,
];
const LEFT: [Glyph; 3] = [Glyph::Sidebar, Glyph::Back, Glyph::Forward];

/// Both toolbar densities use the same column width and native window inset.
/// A full-screen window can still have a narrow reading column.
#[derive(Clone, Copy)]
struct BarRoom {
    width: f32,
    fullscreen: bool,
    scale: BarScale,
    natural: f32,
    title_floor: f32,
}

impl BarRoom {
    fn new(width: f32, fullscreen: bool, scale: BarScale, natural: f32, title_floor: f32) -> Self {
        Self {
            width,
            fullscreen,
            scale,
            natural,
            title_floor,
        }
    }

    fn can_expand(self) -> bool {
        let usable = self.width - fullscreen::native_inset(self.fullscreen);
        fullscreen::can_expand(usable, self.natural, self.scale)
    }
}

/// Whether a PDF bar `width` wide naming `name` would show its wide
/// arrangement, which adds Rotate Left beside Rotate Right: where a photo's
/// bar adds its second arrow too.
pub fn wide_bar_fits(width: f32, fullscreen: bool, name: &str) -> bool {
    let scale = BarScale::Windowed;
    let natural = name_width(name, name_size(scale)).ceil();
    fullscreen || BarRoom::new(width, fullscreen, scale, natural, 0.).can_expand()
}

pub(super) type MoreTools = doc::MoreTools<MoreBar, Item>;

#[derive(PartialEq)]
pub(super) struct MoreBar {
    width: f32,
    fullscreen: bool,
    expanded: bool,
    markup: bool,
}

struct OrdinaryBar {
    leading: f32,
    trailing: f32,
    gap: f32,
    tail: f32,
    hidden: Vec<Item>,
    /// The space from the last left-hand tool to Zoom Out, when
    /// the zoom pair is shown before the name.
    before_zoom: f32,
    /// The zoom pair's width (Zoom Out and Zoom In at the tool pitch), or 0
    /// when the window is too narrow for it.
    zoom: f32,
    left_to_title: f32,
    title_width: f32,
    search_width: f32,
    between: f32,
    remaining: f32,
    after_search: f32,
    compact: bool,
}

fn named(name: String, action: Option<Action>) -> String {
    match action.and_then(crate::shortcuts::label) {
        Some(key) => format!("{name}  {key}"),
        None => name,
    }
}
fn tip(glyph: Glyph) -> String {
    let (name, action) = match glyph {
        Glyph::Sidebar => (crate::fl!("pdf-sidebar"), None),
        Glyph::Back => (crate::fl!("menu-back"), Some(Action::Back)),
        Glyph::Forward => (crate::fl!("menu-forward"), Some(Action::Forward)),
        Glyph::OneColumn => (crate::fl!("reading-one-page"), None),
        Glyph::Split => return bar::split::tip(false),
        Glyph::TwoPages => (crate::fl!("reading-two-pages"), None),
        Glyph::Bookmark => (crate::fl!("reading-bookmark"), Some(Action::ToggleBookmark)),
        Glyph::Bookmarked => (
            crate::fl!("reading-remove-bookmark"),
            Some(Action::ToggleBookmark),
        ),
        Glyph::AddNote => (
            crate::fl!("reading-add-note"),
            Some(Action::Tool(crate::shortcuts::ToolKey::Note)),
        ),
        Glyph::Undo => (crate::fl!("pdf-undo"), Some(Action::Undo)),
        Glyph::Redo => (crate::fl!("pdf-redo"), Some(Action::Redo)),
        Glyph::Select => (
            crate::fl!("markup-tool-select"),
            Some(Action::Pointer(false)),
        ),
        Glyph::Hand => (crate::fl!("reading-move-page"), Some(Action::Pointer(true))),
        Glyph::ZoomOut => return doc::zoom_tip(Action::ZoomOut),
        Glyph::ZoomIn => return doc::zoom_tip(Action::ZoomIn),
        Glyph::RotateLeft => (crate::fl!("pdf-rotate-left"), Some(Action::RotateLeft)),
        Glyph::Search | Glyph::SearchTool => (crate::fl!("pdf-search"), Some(Action::Find)),
        Glyph::ClearSearch => (crate::fl!("reading-search-clear"), None),
        Glyph::Assistant => (crate::fl!("assistant-title"), None),
        Glyph::Width => (crate::fl!("pdf-fit-width"), Some(Action::FitWidth)),
        Glyph::Page => (crate::fl!("pdf-fit-page"), Some(Action::ZoomToFit)),
        Glyph::Rotate => (crate::fl!("pdf-rotate-right"), Some(Action::RotateRight)),
        Glyph::Pen => (crate::fl!("pdf-markup"), Some(Action::ShowMarkup)),
        Glyph::Info => (crate::fl!("pdf-inspector"), Some(Action::Inspector)),
        Glyph::Share => (crate::fl!("menu-share"), None),
        Glyph::Laser => (crate::fl!("laser-pointer"), Some(Action::LaserPointer)),
        Glyph::More => (ui::labels::get().more.to_string(), None),
        // Markdown's alone; a PDF bar never shows it.
        Glyph::Edit => (crate::fl!("markdown-edit"), Some(Action::EditMarkdown)),
    };
    named(name, action)
}
/// The file name's face: the interface family at the bundled weight 600.
pub(super) fn semibold() -> iced::Font {
    bar::name_font()
}
/// Five points of visible paper on each side of the editable page number.
#[derive(Clone, Copy)]
struct PageLine {
    gap_before: f32,
    number_width: f32,
    after_x: f32,
    width: f32,
    pill_left: f32,
    pill_right: f32,
    /// The line's ink, from its left edge.
    ink: (f32, f32),
}

impl PageLine {
    fn new(before: &str, number: &str, after: &str, scale: BarScale) -> Self {
        type Measured = (
            String,
            String,
            String,
            BarScale,
            iced::advanced::graphics::text::Version,
            PageLine,
        );
        thread_local! { static LAST: std::cell::RefCell<Option<Measured>> = const { std::cell::RefCell::new(None) }; }
        let version = iced::advanced::graphics::text::font_system()
            .read()
            .expect("font version")
            .version();
        LAST.with_borrow_mut(|cached| {
            if let Some((a, b, c, s, v, line)) = cached
                && (*s, *v) == (scale, version)
                && a == before
                && b == number
                && c == after
            {
                return *line;
            }
            let line = Self::measure(before, number, after, scale);
            *cached = Some((
                before.into(),
                number.into(),
                after.into(),
                scale,
                version,
                line,
            ));
            line
        })
    }

    fn measure(before: &str, number: &str, after: &str, scale: BarScale) -> Self {
        let size = page_size(scale);
        let font = ui::font::TEXT;
        let space = 5.;
        let before_advance = measure(before, size, font);
        let before_ink = ink(before, size, font).map_or(before_advance, |(_, right)| right);
        let advance = measure(number, size, font);
        let (number_left, number_right, pill_left, pill_right) = if number.is_empty() {
            (0., 0., -3.5, 3.5)
        } else {
            let (left, right) = ink(number, size, font).unwrap_or((0., advance));
            let p_left = (left - 2.5).min(-2.0);
            let p_right = (advance + 2.0).max(right + 2.5).min(right + 3.5);
            (left, right, p_left, p_right)
        };
        let after_left = ink(after, size, font).map_or(0., |(left, _)| left);
        let gap_before = (space - (before_advance - before_ink) - number_left).max(0.);
        let number_x = before_advance + gap_before;
        let number_width = page_number_width(number, scale);
        let after_x = number_x + number_right + space - after_left;
        let first = ink(before, size, font).map_or(0., |(left, _)| left);
        let last =
            ink(after, size, font).map_or(number_x + number_right, |(_, right)| after_x + right);
        Self {
            gap_before,
            number_width,
            after_x,
            width: (after_x + measure(after, size, font)).max(number_x + number_width),
            pill_left,
            pill_right,
            ink: (first, last),
        }
    }
}

/// The horizontal extent of the text's ink from its layout origin, read
/// from the glyph outlines.
fn ink(s: &str, px: f32, font: iced::Font) -> Option<(f32, f32)> {
    bar::text_ink(s, px, font)
}

/// The file name: 15 points in the PDF window and full screen (smaller than
/// the straight 1.35 scale), semibold.
fn name_size(scale: BarScale) -> f32 {
    match scale {
        BarScale::Standard => 12.5,
        BarScale::Windowed => 15.,
    }
}

/// The page line and its editable number: 12.5 points, regular.
fn page_size(scale: BarScale) -> f32 {
    match scale {
        BarScale::Standard => 10.5,
        BarScale::Windowed => 12.5,
    }
}

fn page_number_width(current: &str, scale: BarScale) -> f32 {
    // iced scrolls the text as the caret comes within five points of the
    // right edge. Keep that room inside the field so editing cannot move
    // the digits away from their measured position between the two labels.
    (measure(current, page_size(scale), ui::font::TEXT) + 5.)
        .ceil()
        .clamp(scale.points(5.), scale.points(70.))
}

fn name_width(name: &str, size: f32) -> f32 {
    let advance = measure(name, size, semibold());
    // Advances position the next character. The ink can reach farther, and
    // the final antialiased edge can cover one more Retina pixel.
    ink(name, size, semibold()).map_or(advance, |(_, right)| advance.max(right + 0.5))
}

/// Keep both ends of the filename, including its PDF extension. Break only
/// between displayed characters, so a combining mark or emoji stays intact.
pub(super) fn fit_text(content: &str, px: f32, room: f32) -> String {
    bar::fit_name(content, |text| name_width(text, px) <= room)
}

#[cfg(test)]
#[path = "reading_bar/tests.rs"]
mod layout_tests;
